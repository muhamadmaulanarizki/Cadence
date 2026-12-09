# stabil Fase 1 (record + report) Implementation Plan

> **For agentic workers:** REQUIRED SUB-SKILL: Use superpowers:subagent-driven-development (recommended) or superpowers:executing-plans to implement this plan task-by-task. Steps use checkbox (`- [ ]`) syntax for tracking.

**Goal:** CLI Rust `stabil` yang merekam frame-time game dan telemetri sistem, lalu membuat laporan yang menandai tiap stutter dengan penyebab yang paling mungkin.

**Architecture:** Logika murni (parsing CSV, statistik, deteksi stutter, pelabelan penyebab, render laporan) ada di modul lintas platform dan dites di Linux. Pengambilan data Windows (PresentMon subprocess, PDH, `CallNtPowerInformation`, NVML) diisolasi di modul `#[cfg(windows)]` di balik trait `Sampler`. Frame dan telemetri disinkronkan lewat jam QPC (`--qpc_time` di PresentMon dan `QueryPerformanceCounter` di sampler).

**Tech Stack:** Rust stable (edisi 2021), `clap` 4 (derive), `csv` + `serde`, `serde_json`, `anyhow`, `ctrlc`, `sysinfo`, `windows` (Win32_System_Performance, Win32_System_Power, Win32_System_SystemInformation, Win32_System_Threading, Win32_Foundation, Win32_Security), `nvml-wrapper`.

**Spec:** `docs/superpowers/specs/2026-12-09-fps-stabilizer-design.md` (bagian 5.1, 5.2, 6, 7)

## Global Constraints

- Tidak ada driver kernel, tidak ada `ReadProcessMemory`/`WriteProcessMemory`, tidak ada injeksi. Handle ke proses game hanya `PROCESS_QUERY_LIMITED_INFORMATION`.
- Fase 1 tidak mengubah setting sistem atau proses apa pun (read-only).
- Interval sampling telemetri: 250 ms.
- Stutter: frame time > 2× median bergulir dengan jendela 2 detik, ATAU FPS sesaat < `--target-fps` (kalau diberikan).
- Jendela korelasi penyebab: ±1 detik di sekitar event stutter.
- Output sesi: `sessions/<YYYYMMDD-HHMMSS>/frames.csv`, `telemetry.csv`, `meta.json`; laporan: `report.html` di folder yang sama.
- PresentMon console (rilis resmi GameTechDev, MIT) diletakkan di sebelah `stabil.exe` dengan nama `PresentMon.exe`.
- Butuh hak admin. Tanpa admin, keluar dengan pesan jelas dan exit code 2.
- Teks yang dilihat user: Bahasa Indonesia.

## Review Focus

1. **Game belum jalan saat `record` dimulai atau ditutup di tengah sesi**: tunggu proses muncul (cek tiap 1 s, tampilkan "menunggu <nama>…"). Saat game keluar, rekaman berhenti normal dan file tetap utuh. → test di Task 8 (`stop_when_target_exits`).
2. **`report` pada sesi dengan frame sangat sedikit (<100) atau kosong**: tidak panic, mencetak "data tidak cukup". → test di Task 2 (`stats_empty_and_tiny`) dan Task 6 (`report_insufficient_data`).
3. **NVML tidak tersedia** (driver tanpa `nvml.dll`, GPU non-NVIDIA): kolom GPU kosong, rekaman tetap jalan, laporan tidak memakai label GPU. → test di Task 5 (`gpu_missing_yields_no_gpu_cause`) + penanganan di Task 7.
4. **CSV PresentMon berisi lebih dari satu swapchain/proses** (launcher, overlay): hanya swapchain dengan frame terbanyak dari proses target yang dianalisis. → test di Task 3 (`picks_dominant_swapchain`).
5. **Ctrl+C di tengah rekaman**: proses anak PresentMon dihentikan, file di-flush, `meta.json` ditulis dengan `ended_by: "ctrl_c"`. → test di Task 8 (`ctrl_c_finalizes_session`).

---

## File Structure

```
Cargo.toml
src/main.rs              CLI (clap): record, report
src/model.rs             Frame, TelemetrySample, StutterEvent, Cause, SessionMeta
src/stats.rs             statistik FPS (avg, 1% low, 0.1% low, stutter/menit)
src/presentmon_csv.rs    parsing CSV PresentMon -> Vec<Frame>
src/stutter.rs           deteksi stutter -> Vec<StutterEvent>
src/telemetry_io.rs      tulis/baca telemetry.csv
src/causes.rs            pelabelan penyebab per event
src/report.rs            ringkasan teks + report.html (SVG inline)
src/session.rs           layout folder sesi, meta.json
src/record.rs            orkestrasi rekaman (lintas platform, pakai trait)
src/win/mod.rs           #[cfg(windows)] implementasi Sampler + FrameSource
src/win/cpu.rs           topologi P/E, beban, MHz, MhzLimit, % Performance Limit
src/win/gpu.rs           NVML
src/win/system.rs        AC, power plan, RAM, page fault, top proses, QPC, cek admin
src/win/presentmon.rs    spawn PresentMon, stream stdout
tests/fixtures/pm_v2_sample.csv
```

---

### Task 1: Scaffold crate dan model data

**Files:**
- Create: `Cargo.toml`, `src/main.rs`, `src/model.rs`, `.gitignore`

**Interfaces:**
- Produces:
  - `pub struct Frame { pub t_s: f64, pub frame_ms: f64, pub cpu_busy_ms: Option<f64>, pub gpu_busy_ms: Option<f64>, pub swapchain: String, pub process: String }` (`t_s` = detik QPC absolut)
  - `pub struct TelemetrySample { pub t_s: f64, pub cpu_p_load_pct: f32, pub cpu_e_load_pct: f32, pub cpu_p_mhz_avg: u32, pub cpu_p_limit_mhz_min: u32, pub cpu_max_mhz: u32, pub cpu_perf_limit_pct: Option<f32>, pub gpu_clock_mhz: Option<u32>, pub gpu_temp_c: Option<u32>, pub gpu_power_w: Option<f32>, pub gpu_util_pct: Option<u32>, pub gpu_throttle_bits: Option<u64>, pub ac_online: Option<bool>, pub power_plan: String, pub ram_used_mb: u64, pub page_faults_ps: f32, pub top_procs: String }` (derive `Serialize, Deserialize, Clone, Debug, PartialEq`); format `top_procs` = `"nama.exe:12.5;nama2.exe:3.1"`, persen dari total CPU sistem
  - `pub struct StutterEvent { pub start_s: f64, pub end_s: f64, pub worst_frame_ms: f64, pub frame_count: usize }`
  - `pub enum Cause { CpuThermal, GpuThermal, GpuPower, OnBattery, BackgroundProc(String), CpuBound, GpuBound, Unknown }` dengan `fn label(&self) -> String` (`"CPU_THERMAL"`, `"GPU_THERMAL"`, `"GPU_POWER"`, `"ON_BATTERY"`, `"BACKGROUND_PROC discord.exe"`, `"CPU_BOUND"`, `"GPU_BOUND"`, `"UNKNOWN"`)
  - `pub struct SessionMeta { pub process: String, pub target_fps: Option<u32>, pub started: String, pub ended_by: String, pub cpu_name: String, pub p_cores: usize, pub e_cores: usize, pub gpu_name: Option<String>, pub ram_total_mb: u64, pub qpc_freq: f64 }`

- [ ] **Step 1:** `cargo init --name stabil`, tambahkan dependensi lintas platform di `[dependencies]`, `windows` dan `nvml-wrapper` di `[target.'cfg(windows)'.dependencies]`. `.gitignore` berisi `target/` dan `sessions/`.
- [ ] **Step 2: Tulis test** `cause_labels` di `src/model.rs`:
```rust
assert_eq!(Cause::BackgroundProc("discord.exe".into()).label(), "BACKGROUND_PROC discord.exe");
assert_eq!(Cause::CpuThermal.label(), "CPU_THERMAL");
```
- [ ] **Step 3:** `cargo test model::` → FAIL; implementasi; → PASS.
- [ ] **Step 4:** `rustup target add x86_64-pc-windows-gnu && cargo check --target x86_64-pc-windows-gnu` → sukses.
- [ ] **Step 5: Commit** `feat: scaffold stabil crate and data model`

---

### Task 2: Statistik FPS

**Files:** Create `src/stats.rs`

**Interfaces:**
- Consumes: `Frame`
- Produces: `pub struct Summary { pub frames: usize, pub duration_s: f64, pub avg_fps: f64, pub low1_fps: f64, pub low01_fps: f64, pub stutters_per_min: f64 }` dan `pub fn summarize(frames: &[Frame], stutter_count: usize) -> Option<Summary>` (None kalau frame < 100)

Definisi (keputusan plan): `avg_fps` = jumlah frame / durasi. `low1_fps` = 1000 / rata-rata 1% frame time terburuk (minimal 1 frame). `low01_fps` sama untuk 0.1%. Durasi = `t_s` terakhir − pertama.

- [ ] **Step 1: Tulis test**
  - `stats_constant_frames`: 1000 frame @ 5.0 ms dengan jarak 0.005 s → `avg_fps ≈ 200 ±0.5`, `low1_fps ≈ 200`.
  - `stats_with_spikes`: 990 frame 5 ms + 10 frame 20 ms → `low1_fps ≈ 50 ±0.5`.
  - `stats_empty_and_tiny`: `summarize(&[], 0)` → None; 99 frame → None.
- [ ] **Step 2:** `cargo test stats::` → FAIL; implementasi; → PASS.
- [ ] **Step 3: Commit** `feat: fps summary statistics`

---

### Task 3: Parser CSV PresentMon

**Files:** Create `src/presentmon_csv.rs`, `tests/fixtures/pm_v2_sample.csv`

**Interfaces:**
- Produces: `pub fn parse_frames<R: std::io::Read>(r: R, qpc_freq: f64, target_process: &str) -> anyhow::Result<Vec<Frame>>`

Kolom dicari berdasarkan nama header (case-insensitive), bukan posisi:
- proses: `Application`; swapchain: `SwapChainAddress`
- waktu: `CPUStartQPC` (dibagi `qpc_freq`) → fallback `CPUStartTime` (detik) → fallback v1 `TimeInSeconds`
- frame: `FrameTime` → fallback v1 `MsBetweenPresents`
- `CPUBusy`, `GPUBusy` opsional
- Baris dengan nilai `NA`/kosong dilewati. Pilih swapchain dengan baris terbanyak milik `target_process` (case-insensitive).

- [ ] **Step 1:** Buat fixture 12 baris berisi dua swapchain `VALORANT-Win64-Shipping.exe` (9 dan 2 baris) + 1 baris `RiotClientServices.exe`, header gaya v2 dengan `CPUStartQPC`, satu baris `FrameTime=NA`. **Implementer: sebelum finalisasi, cocokkan nama header dengan output asli `PresentMon.exe --help` / satu rekaman nyata di Windows dan update fixture kalau beda.**
- [ ] **Step 2: Tulis test**
  - `parses_v2_qpc`: freq 10_000_000 → 8 frame (9 dikurangi baris NA), `t_s` naik monoton, `frame_ms` sesuai fixture.
  - `picks_dominant_swapchain`: semua frame hasil punya swapchain yang sama (yang 9 baris).
  - `v1_fallback`: CSV in-test dengan header `Application,SwapChainAddress,TimeInSeconds,MsBetweenPresents` → 3 frame, `cpu_busy_ms == None`.
  - `missing_time_column_errors`: CSV tanpa kolom waktu → `Err` yang pesannya memuat `"kolom waktu"`.
- [ ] **Step 3:** `cargo test presentmon_csv::` → FAIL; implementasi; → PASS.
- [ ] **Step 4: Commit** `feat: parse PresentMon CSV v1/v2`

---

### Task 4: Deteksi stutter

**Files:** Create `src/stutter.rs`

**Interfaces:**
- Produces: `pub fn detect(frames: &[Frame], target_fps: Option<u32>) -> Vec<StutterEvent>`

Algoritma: untuk tiap frame i, median `frame_ms` dari frame dengan `t_s` di [t_i − 2.0, t_i) (lewati frame selama jendela belum berisi ≥ 30 frame). Frame stutter kalau `frame_ms > 2.0 × median` atau (target ada dan `1000/frame_ms < target`). Frame stutter yang berjarak ≤ 0.25 s digabung jadi satu event.

- [ ] **Step 1: Tulis test**
  - `no_stutter_on_flat`: 2000 frame 5 ms → 0 event.
  - `single_spike`: 2000 frame 5 ms, frame ke-1000 = 15 ms → 1 event, `worst_frame_ms == 15.0`.
  - `merges_close_spikes`: spike 15 ms di frame 1000 dan 1010 (selisih 0.05 s) → 1 event, `frame_count == 2`.
  - `target_fps_rule`: 2000 frame 9 ms (≈111 fps), target 144 → semua frame setelah warm-up jadi satu event panjang.
- [ ] **Step 2:** `cargo test stutter::` → FAIL; implementasi; → PASS. (Median bergulir boleh naif O(n·w); sesi 30 menit @300 fps ≈ 540k frame × ~600 → cukup cepat. Ukur di Step 3.)
- [ ] **Step 3:** test `perf_large_session` (`#[ignore]`): 540_000 frame selesai < 5 s di `cargo test --release -- --ignored`.
- [ ] **Step 4: Commit** `feat: stutter detection`

---

### Task 5: I/O telemetri dan pelabelan penyebab

**Files:** Create `src/telemetry_io.rs`, `src/causes.rs`

**Interfaces:**
- Produces:
  - `pub struct TelemetryWriter` dengan `fn create(path: &Path) -> Result<Self>`, `fn write(&mut self, s: &TelemetrySample) -> Result<()>` (flush tiap tulis), `pub fn read_telemetry(path: &Path) -> Result<Vec<TelemetrySample>>`
  - `pub fn classify(ev: &StutterEvent, frames: &[Frame], telem: &[TelemetrySample], game_process: &str) -> Vec<Cause>`

Aturan `classify` (sampel dengan `t_s` di [start−1, end+1]); urutan output sesuai urutan aturan:
1. `CpuThermal`: ada sampel dengan `cpu_p_limit_mhz_min < 0.95 × cpu_max_mhz` atau `cpu_perf_limit_pct < 95`.
2. `GpuThermal`: bit `0x20` (SwThermalSlowdown) atau `0x40` (HwThermalSlowdown) di `gpu_throttle_bits`.
3. `GpuPower`: bit `0x04` (SwPowerCap) atau `0x80` (HwPowerBrakeSlowdown).
4. `OnBattery`: ada sampel `ac_online == Some(false)`.
5. `BackgroundProc(nama)`: proses di `top_procs` selain `game_process` dengan persen ≥ 10.0, atau `discord.exe` ≥ 5.0. Satu label per nama, tanpa duplikat.
6. Hanya kalau belum ada label 1–5: dari frame event yang `gpu_busy_ms` ≥ 0.9 × `frame_ms` → `GpuBound`; selain itu kalau `cpu_busy_ms` ≥ 0.9 × `frame_ms` → `CpuBound`.
7. Kosong → `[Unknown]`.

- [ ] **Step 1: Tulis test** (`telemetry_io`): `roundtrip` (tulis 3 sampel, baca lagi, `assert_eq!`), termasuk sampel dengan semua field GPU `None`.
- [ ] **Step 2: Tulis test** (`causes`), dengan helper `sample(t, |s| ...)` yang membuat sampel netral (limit = max, perf 100, AC true, tanpa GPU throttle):
  - `thermal_cpu`: limit 3000 vs max 4900 → `[CpuThermal]`.
  - `gpu_power_bit`: bits `0x04` → `[GpuPower]`.
  - `discord_threshold`: `top_procs = "Discord.exe:6.0;chrome.exe:4.0"` → `[BackgroundProc("discord.exe")]` (nama di-lowercase).
  - `game_not_background`: `top_procs = "VALORANT-Win64-Shipping.exe:40"`, game = nama itu → bukan BackgroundProc.
  - `gpu_missing_yields_no_gpu_cause`: semua field GPU None, frame tanpa busy → `[Unknown]`.
  - `outside_window_ignored`: sampel thermal di t = end+1.5 → `[Unknown]`.
- [ ] **Step 3:** `cargo test telemetry_io:: causes::` → FAIL; implementasi; → PASS.
- [ ] **Step 4: Commit** `feat: telemetry io and cause classification`

---

### Task 6: Laporan (teks + HTML) dan perintah `report`

**Files:** Create `src/report.rs`, `src/session.rs`; Modify `src/main.rs`

**Interfaces:**
- Consumes: `parse_frames`, `detect`, `classify`, `summarize`, `read_telemetry`
- Produces:
  - `session.rs`: `pub struct SessionDir { pub root: PathBuf }` dengan `fn new_timestamped(base: &Path) -> Result<Self>`, `fn open(path: &Path) -> Result<Self>`, `fn frames_csv()`, `fn telemetry_csv()`, `fn meta_json()`, `fn report_html() -> PathBuf`; `pub fn write_meta(&self, &SessionMeta)`, `pub fn read_meta(&self) -> Result<SessionMeta>`
  - `report.rs`: `pub fn build(dir: &SessionDir) -> Result<ReportData>`, `pub fn render_text(r: &ReportData) -> String`, `pub fn render_html(r: &ReportData) -> String`; `ReportData { summary: Option<Summary>, events: Vec<(StutterEvent, Vec<Cause>)>, cause_counts: Vec<(String, usize)>, meta: SessionMeta, frame_series: Vec<(f64, f64)> }`
  - CLI: `stabil report <folder-sesi>` → cetak teks, tulis `report.html`.

`frames.csv` di folder sesi = output mentah PresentMon (Task 8), jadi `build` memanggil `parse_frames` dengan `qpc_freq` dari `meta.json`. Teks laporan memuat: durasi, avg / 1% low / 0.1% low, stutter per menit, tabel jumlah per penyebab (urut terbanyak), 10 stutter terburuk (waktu relatif mm:ss, frame ms, penyebab). HTML: satu file mandiri tanpa JS eksternal, SVG polyline frame-time (downsample ke maks 4000 titik dengan mengambil maks per bucket agar spike tetap terlihat), garis vertikal merah di tiap event, tabel yang sama dengan teks.

- [ ] **Step 1: Tulis test**
  - `report_text_contains_metrics`: folder sesi sementara berisi fixture + telemetri sintetis yang memicu 1 `CpuThermal` → teks memuat `"1% low"`, `"CPU_THERMAL"`, `"Stutter/menit"`.
  - `report_insufficient_data`: frames.csv dengan 50 frame → teks memuat `"data tidak cukup"`, tidak panic, html tetap ditulis.
  - `html_downsample_keeps_spike`: 100_000 frame 5 ms + satu 40 ms → `frame_series.len() <= 4000` dan maks nilai == 40.0.
- [ ] **Step 2:** `cargo test report::` → FAIL; implementasi; → PASS.
- [ ] **Step 3:** `cargo run -- report <folder-fixture>` → teks tercetak, `report.html` terbuka benar di browser (cek manual sekali).
- [ ] **Step 4: Commit** `feat: report command with text and html output`

---

### Task 7: Sampler Windows

**Files:** Create `src/win/mod.rs`, `src/win/cpu.rs`, `src/win/gpu.rs`, `src/win/system.rs`; Modify `src/record.rs` (trait)

**Interfaces:**
- Produces (di `src/record.rs`, lintas platform):
  - `pub trait Sampler { fn sample(&mut self) -> TelemetrySample; fn meta_info(&self) -> (String /*cpu*/, usize /*p*/, usize /*e*/, Option<String> /*gpu*/, u64 /*ram mb*/); }`
  - `pub trait Clock { fn now_s(&self) -> f64; fn qpc_freq(&self) -> f64; }`
- Produces (Windows): `pub struct WinSampler`, `pub fn WinSampler::new(game_process: &str) -> anyhow::Result<WinSampler>`, `pub struct QpcClock`, `pub fn is_elevated() -> bool`

Sumber per field (pakai API terdokumentasi saja, sesuai Global Constraints):
- P/E: `GetLogicalProcessorInformationEx(RelationProcessorCore)`; `EfficiencyClass` tertinggi = P-core. Kalau semua sama → semua dihitung P, `e_cores = 0`.
- Beban per logical CPU: PDH `\Processor Information(*)\% Processor Utility` (fallback `% Processor Time`), rata-rata per grup P/E.
- MHz dan limit: `CallNtPowerInformation(ProcessorInformation)` → `PROCESSOR_POWER_INFORMATION[]`; `cpu_p_mhz_avg` = rata-rata `CurrentMhz` P-core, `cpu_p_limit_mhz_min` = min `MhzLimit` P-core, `cpu_max_mhz` = maks `MaxMhz`.
- `cpu_perf_limit_pct`: PDH `\Processor Information(_Total)\% Performance Limit`; None kalau counter tidak ada.
- GPU: `nvml_wrapper::Nvml::init()`; gagal → semua field GPU None selamanya (log sekali). Field: clock graphics, suhu, `power_usage()/1000`, utilisasi gpu, `current_throttle_reasons().bits()`.
- `ac_online`: `GetSystemPowerStatus` (`ACLineStatus` 0 → false, 1 → true, 255 → None).
- `power_plan`: `PowerGetActiveScheme` + `PowerReadFriendlyName`.
- RAM: `GlobalMemoryStatusEx`; page fault: PDH `\Memory\Page Faults/sec`.
- `top_procs`: `sysinfo` refresh proses, 5 teratas `cpu_usage() / jumlah_logical_cpu`, nama di-lowercase.

- [ ] **Step 1:** Definisikan trait + `FakeSampler`/`FakeClock` di `src/record.rs` (`#[cfg(test)]`) untuk Task 8.
- [ ] **Step 2:** Implementasi modul `win/*`. Tes unit untuk logika murni yang bisa dipisah: `split_pe(classes: &[u8]) -> (Vec<usize>, Vec<usize>)` dengan test `pe_split_hybrid` (`[1,1,0,0,0]` → P `[0,1]`, E `[2,3,4]`) dan `pe_split_uniform` (`[0,0]` → P `[0,1]`, E kosong) — letakkan `split_pe` di `src/win/cpu.rs` tapi tanpa `cfg(windows)` agar bisa dites di Linux.
- [ ] **Step 3:** `cargo test win::cpu::` → PASS; `cargo check --target x86_64-pc-windows-gnu` → sukses.
- [ ] **Step 4: Commit** `feat: windows telemetry sampler`

---

### Task 8: Orkestrasi `record` + PresentMon

**Files:** Create `src/win/presentmon.rs`; Modify `src/record.rs`, `src/main.rs`

**Interfaces:**
- Consumes: `Sampler`, `Clock`, `SessionDir`, `TelemetryWriter`, `is_elevated`
- Produces:
  - `pub trait FrameSource { fn start(&mut self, process: &str, out_csv: &Path) -> Result<()>; fn is_running(&mut self) -> bool; fn stop(&mut self) -> Result<()>; }`
  - `pub trait ProcessProbe { fn is_running(&self, process: &str) -> bool; }`
  - `pub enum EndReason { CtrlC, TargetExited, SourceDied }` (serial ke `ended_by`: `"ctrl_c"`, `"target_exited"`, `"presentmon_died"`)
  - `pub fn run_record(process: &str, target_fps: Option<u32>, dir: &SessionDir, src: &mut dyn FrameSource, sampler: &mut dyn Sampler, clock: &dyn Clock, probe: &dyn ProcessProbe, stop: &AtomicBool, tick: Duration) -> Result<EndReason>`
  - CLI: `stabil record --process <nama.exe> [--target-fps N] [--out sessions]`

Alur `run_record`: tunggu `probe.is_running` (cek tiap `tick*4`, cetak "menunggu <proses>…" sekali; berhenti kalau `stop` diset) → `src.start` → loop tiap `tick`: tulis sampel; berhenti kalau `stop` (CtrlC), proses target hilang (TargetExited), atau `!src.is_running()` (SourceDied) → `src.stop()` → tulis `meta.json` dengan `ended_by` dan `qpc_freq`. `main` memasang `ctrlc` handler yang men-set `stop`, cek `is_elevated()` (gagal → pesan "Jalankan sebagai Administrator" + exit code 2), cek `PresentMon.exe` ada di folder exe (gagal → pesan berisi URL rilis GameTechDev + exit 2), `tick` = 250 ms.

`WinPresentMon::start`: spawn `PresentMon.exe --process_name <p> --output_file <out_csv> --qpc_time --session_name stabil --stop_existing_session --terminate_on_proc_exit --no_console_stats` (**implementer: verifikasi tiap flag dengan `PresentMon.exe --help` di Windows; sesuaikan nama flag kalau versi rilis berbeda, dan catat versinya di README**). `stop`: kill child, tunggu exit.

- [ ] **Step 1: Tulis test** di `src/record.rs` dengan fake (`tick` = 1 ms):
  - `stop_when_target_exits`: probe true selama 5 panggilan lalu false → `EndReason::TargetExited`, `telemetry.csv` punya ≥1 baris, `meta.json` `ended_by == "target_exited"`, `src.stop` dipanggil.
  - `ctrl_c_finalizes_session`: `stop` diset dari thread lain setelah 20 ms → `CtrlC`, meta ditulis, `src.stop` dipanggil.
  - `waits_for_target`: probe false 3× lalu true → `src.start` baru dipanggil setelah probe true.
  - `source_died`: `src.is_running` false → `SourceDied`, `ended_by == "presentmon_died"`.
- [ ] **Step 2:** `cargo test record::` → FAIL; implementasi; → PASS.
- [ ] **Step 3:** `cargo check --target x86_64-pc-windows-gnu` → sukses; `cargo clippy -- -D warnings` → bersih.
- [ ] **Step 4: Commit** `feat: record command with PresentMon frame source`

---

### Task 9: README + uji lapangan di laptop user

**Files:** Create `README.md`

- [ ] **Step 1:** README (Bahasa Indonesia): build (`cargo build --release` di Windows dengan toolchain MSVC), letak `PresentMon.exe`, contoh `stabil record --process VALORANT-Win64-Shipping.exe --target-fps 144`, lalu `stabil report sessions\<folder>`, plus bagian "Apa yang TIDAK dilakukan tool ini" (salin daftar larangan dari spec 5.3).
- [ ] **Step 2: Uji lapangan (user, Windows):** rekam 1 match Deathmatch dengan Discord terbuka → `report` jalan, `report.html` tampil, minimal satu stutter terdeteksi kalau drop terjadi, tidak ada notifikasi Vanguard. Hasilnya dibawa balik untuk menentukan scope plan fase 2.
- [ ] **Step 3: Commit** `docs: README and field test notes`

---

# Lanjutan: Fase 2 (apply/revert) dan Fase 3 (compare)

Ditambahkan 2026-12-09 atas permintaan user ("buat untuk semua fase hingga selesai"). Spec: bagian 5.3, 5.4, 7.

**Constraints tambahan:**
- `apply` hanya menyentuh proses yang ada di daftar profil dan **tidak pernah** menyentuh proses di daftar larangan: nama game dari `--game`, `vgc.exe`, `vgtray.exe`, `vgk*`, `riot*`, `valorant*`, `csrss.exe`, `lsass.exe`, `wininit.exe`, `winlogon.exe`, `services.exe`, `smss.exe`, `system`, `audiodg.exe`, `dwm.exe`, `stabil.exe`, `presentmon.exe`.
- Setiap perubahan ditulis ke `state.json` (di folder exe) **sebelum** diterapkan; revert berjalan dengan urutan terbalik.
- Tidak menutup proses dan tidak menulis registry.

### Task 10: Profil, daftar larangan, jurnal state

**Files:** Create `src/profile.rs`, `src/apply.rs`, `profiles/valorant.toml`

**Interfaces:**
- `pub struct Profile { pub game: String, pub demote: Vec<String>, pub power_plan: Option<String>, pub timer_resolution_ms: Option<f32>, pub reapply_interval_s: u64 }` + `pub fn load_profile(text: &str) -> Result<Profile>` (TOML; `demote` di-lowercase; `power_plan` = `"high_performance"`, `"ultimate"`, atau GUID string; `reapply_interval_s` default 2).
- `pub fn is_protected(name: &str, game: &str) -> bool`
- `pub enum Change { Priority { pid: u32, name: String, old_class: u32 }, EcoQos { pid: u32, name: String }, PowerPlan { old_guid: String }, TimerResolution }` (serde, tag `"kind"`).
- `pub trait SystemControl { fn list_processes(&self) -> Vec<(u32, String)>; fn get_priority(&self, pid: u32) -> Result<u32>; fn set_priority(&mut self, pid: u32, class: u32) -> Result<()>; fn set_ecoqos(&mut self, pid: u32, on: bool) -> Result<()>; fn active_plan(&self) -> Result<String>; fn set_plan(&mut self, guid: &str) -> Result<()>; fn set_timer(&mut self, ms: Option<f32>) -> Result<()>; }`
- `pub struct Journal { path: PathBuf, pub changes: Vec<Change> }` dengan `load_or_new(path)`, `record(&mut self, c: Change) -> Result<()>` (tulis file), `revert_all(&mut self, sys: &mut dyn SystemControl) -> Vec<String>` (urutan terbalik, lanjut walau ada error, kembalikan daftar error; proses yang sudah mati diabaikan; hapus file kalau sukses).
- `pub fn apply_once(p: &Profile, sys: &mut dyn SystemControl, j: &mut Journal) -> Result<usize>` — menerapkan ke PID yang belum ada di jurnal; kembalikan jumlah perubahan baru. Plan & timer hanya sekali.
- Konstanta: `BELOW_NORMAL = 0x4000`.

Tests: `profile_parses_defaults`, `protected_names` (`VALORANT-Win64-Shipping.exe`, `vgc.exe`, `RiotClientServices.exe`, `audiodg.exe` → true; `discord.exe` → false), `profile_rejects_protected_in_demote` (load error berisi "dilindungi"), `apply_records_before_change` (fake sys gagal set_priority → jurnal tetap memuat Change dan error dikembalikan), `apply_skips_already_applied_pid`, `revert_reverse_order_and_restores_priority`, `revert_ignores_dead_process`, `reapply_new_pid_after_restart`.

Commit: `feat: apply profile, protected list and revert journal`

### Task 11: Implementasi Windows `SystemControl` + perintah `apply`/`revert`

**Files:** Create `src/win/control.rs`; Modify `src/main.rs`

- `GetPriorityClass`/`SetPriorityClass` dengan `OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION | PROCESS_SET_INFORMATION)`; EcoQoS via `SetProcessInformation(ProcessPowerThrottling)` (on: control+state `EXECUTION_SPEED`; off: control 0 = dikelola sistem); plan via `PowerGetActiveScheme`/`PowerSetActiveScheme` (`high_performance` = `8c5e7fda-e8bf-4a96-9a85-a6e23a8c635c`, `ultimate` = `e9a42b02-d5df-448d-aa00-03f14749eb61`); timer via `NtSetTimerResolution` (ntdll) dengan unit 100 ns.
- CLI `stabil apply --profile <file>`: cek admin, sisa `state.json` dari sesi crash → revert dulu dan beri tahu; loop `apply_once` tiap `reapply_interval_s` sampai Ctrl+C; lalu `revert_all`. `stabil revert`: revert `state.json` yang ada.
- Test logika murni: `plan_alias_resolves` (`resolve_plan("ultimate")` → GUID di atas; GUID mentah diteruskan; alias tak dikenal → Err).

Commit: `feat: windows system control, apply and revert commands`

### Task 12: `compare`

**Files:** Create `src/compare.rs`; Modify `src/main.rs`, `README.md`

- `pub struct Comparison { pub a: Summary, pub b: Summary, pub causes_a: Vec<(String, usize)>, pub causes_b: Vec<(String, usize)>, pub warnings: Vec<String> }`
- `pub fn compare(a: &ReportData, b: &ReportData) -> Result<Comparison>` — Err kalau salah satu `summary` None ("data tidak cukup"). Peringatan: durasi berbeda > 25%; proses berbeda; status AC (mayoritas sampel) berbeda.
- `pub fn render_compare(c: &Comparison) -> String`: tabel avg / 1% low / 0.1% low / stutter/menit dengan kolom A, B, selisih (%).
- CLI `stabil compare <sesiA> <sesiB>`.
- `ReportData` ditambah `ac_majority: Option<bool>` (dari telemetri).
- Tests: `compare_deltas`, `compare_warns_duration`, `compare_warns_ac`, `compare_insufficient_errors`.

Commit: `feat: compare command`
