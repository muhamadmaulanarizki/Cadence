# Desain: `stabil`, Tool Stabilisasi Frame-Time (Rust, Windows)

Tanggal: 2026-12-09 · Status: draft, menunggu persetujuan

## 1. Intent dan alasan

User main Valorant di laptop (i7-13650HX, RTX 4050 Laptop, RAM 20GB 12+8 mode flex, layar 144Hz / monitor eksternal 240Hz, ReviOS). Masalah yang dilaporkan: dengan cuma Discord dan Valorant yang terbuka, FPS beberapa kali **drop sampai sekitar 100**. Tujuannya **FPS stabil**, bukan FPS rata-rata yang lebih tinggi.

Penyebab drop belum diketahui. Karena itu tool ini **mengukur dulu, baru mengubah**, lalu **mengukur lagi** buat buktiin hasilnya. Harus bisa dipakai buat game apa pun, bukan cuma Valorant.

## 2. Temuan riset yang membentuk desain

| # | Temuan | Dampak ke desain |
|---|---|---|
| R1 | Riot menyatakan tool eksternal yang membaca memori game tidak diizinkan. | Tool tidak pernah membaca atau menulis memori game, tidak inject, tidak hook. |
| R2 | Ada laporan (forum Bitsum, Maret 2026) Vanguard berhenti jalan setelah Process Lasso memasang affinity pada `VALORANT-Win64-Shipping.exe` dan proses Riot. | **Tool tidak menyentuh proses game sama sekali** (tidak ubah priority/affinity). Semua optimasi diarahkan ke proses *lain* dan setting sistem. |
| R3 | Vanguard memblokir driver WinRing0, yang dipakai LibreHardwareMonitor, MSI Afterburner, dan ThrottleStop. Defender juga menandainya sebagai rentan (CVE-2020-14979). | Tidak pakai driver kernel apa pun. Data CPU diambil dari API Windows saja: `CallNtPowerInformation` (`MhzLimit` = batas throttle termal) dan PDH "Processor Information". GPU lewat NVML. |
| R4 | PresentMon mengukur frame-time dari event ETW (DX9–12, OpenGL, Vulkan), tanpa menyentuh proses game. | Frame-time diambil dengan cara yang sama. |
| R5 | `ferrisetw` (Rust ETW) masih WIP; pembuatnya menyarankan KrabsETW untuk produksi. | v1 menjalankan **PresentMon console resmi (MIT) sebagai subprocess** dan membaca CSV-nya. Port native ke `ferrisetw` ditunda. |
| R6 | Discord (overlay, hardware acceleration, encode/decode video) adalah penyebab drop yang sering dilaporkan. Efficiency Mode di Task Manager menurunkan priority dan memasang EcoQoS agar proses latar tidak mengganggu foreground. | Mitigasi utama: EcoQoS + priority rendah untuk Discord dan proses latar (API resmi `SetProcessInformation` / `ProcessPowerThrottling`). |
| R7 | Di CPU hybrid Intel ada laporan micro-stutter (contoh: CS2), tapi satu user Valorant hanya dapat sekitar 1–3% dari mematikan E-core. | Tidak memaksa affinity. EcoQoS di proses latar sudah mendorong proses itu ke E-core sehingga P-core lebih lega. Logger mencatat beban P vs E supaya ini bisa dibuktikan. |
| R8 | Sejak Win10 2004, timer resolution berlaku per-proses. Win11 punya registry `GlobalTimerResolutionRequests` untuk mengembalikan perilaku global. | Fitur opsional, default **mati**, hanya diaktifkan setelah A/B test menunjukkan efek. |
| R9 | RAM flex 12+8: 16GB berjalan dual-channel, 4GB sisanya single-channel. Ini tidak bisa diatur dari software. | Di luar jangkauan tool. Dicatat di laporan sebagai faktor hardware. |

## 3. Goals, non-goals, anti-goals

**Goals**
- Merekam sesi main: frame-time per frame + telemetri sistem, lalu mendeteksi momen stutter dan **mengaitkannya dengan penyebab yang paling mungkin**.
- Menerapkan profil optimasi yang aman, dan **mengembalikan semuanya** saat keluar.
- Membandingkan dua sesi (sebelum/sesudah) dengan angka.

**Non-goals (v1)**
- Overlay di dalam game, GUI, overclock/undervolt, kontrol kipas, tweak registry ala "debloat" (ReviOS sudah melakukannya).

**Anti-goals (gagal walaupun teknisnya jalan)**
- Apa pun yang berisiko ban atau mengganggu Vanguard.
- Perubahan sistem yang tidak di-revert, atau yang tetap tertinggal kalau tool crash.
- Klaim "boost" tanpa bukti dari pengukuran.
- Menutup paksa proses milik user (Discord tetap jalan, voice chat tetap jalan).

## 4. Pendekatan yang dipertimbangkan

**Arsitektur keseluruhan**
- A. Logger diagnostik saja: tidak memperbaiki apa pun.
- B. Optimizer saja: cepat jadi, tapi tidak bisa membuktikan efeknya. Berisiko placebo.
- **C. Logger → optimizer → verifikasi (dipilih).** Logger menunjukkan penyebab, optimizer hanya menerapkan fix yang relevan, logger yang sama mengukur hasilnya. *Ini keputusan gue, karena lu menyerahkan "cara"-nya ke gue.*

**Cara mengambil frame-time**
- **PresentMon console sebagai subprocess (dipilih):** sudah teruji luas, lisensi MIT, risiko rendah. Kekurangannya: ada satu exe tambahan.
- `ferrisetw` native: satu binary saja, tapi crate masih WIP dan parsing event DxgKrnl/DXGI harus ditulis ulang.
- NVIDIA FrameView: cuma untuk NVIDIA dan susah diotomasi.

## 5. Desain

Satu CLI `stabil.exe` (Rust stable, crate `windows`), dengan `PresentMon.exe` di folder yang sama. Butuh hak admin, karena PresentMon/ETW membutuhkannya.

### 5.1 `stabil record --process <nama.exe> [--target-fps N]`
- Menjalankan PresentMon dengan filter proses target, lalu stream CSV per frame (frame time, CPU busy, GPU busy, display latency).
- Sampler telemetri tiap 250 ms:
  - CPU: % beban per core yang dikelompokkan **P-core vs E-core** (`GetLogicalProcessorInformationEx`, `EfficiencyClass`); MHz saat ini dan `MhzLimit` per core (`CallNtPowerInformation`); PDH `% Processor Performance` dan `% Performance Limit`.
  - GPU (NVML): clock, suhu, daya, utilisasi, **bitmask alasan throttle** (thermal / power cap / dsb).
  - Sistem: status AC/baterai (`GetSystemPowerStatus`), power plan aktif, RAM terpakai, page fault/s.
  - Proses: 5 proses teratas berdasarkan delta waktu CPU per sampel (Discord ditandai khusus).
- Output: `sessions/<tanggal-jam>/frames.csv`, `telemetry.csv`, `meta.json` (spek, profil aktif).

### 5.2 `stabil report <sesi>`
- Statistik: FPS rata-rata, 1% low, 0.1% low, jumlah stutter per menit.
- **Stutter** = frame time > 2× median bergulir (jendela 2 detik), atau FPS turun di bawah target.
- Untuk tiap stutter, telemetri ±1 detik di sekitarnya diperiksa, lalu diberi label penyebab berdasarkan aturan, misalnya:
  - `CPU_THERMAL`: `MhzLimit` turun atau `% Performance Limit` < 100
  - `GPU_POWER` / `GPU_THERMAL`: bit NVML terkait aktif
  - `BACKGROUND_PROC <nama>`: proses lain melonjak CPU-nya
  - `ON_BATTERY`: tidak dicolok
  - `CPU_BOUND` vs `GPU_BOUND`: dari CPU busy vs GPU busy milik PresentMon
  - `UNKNOWN`
- Output: ringkasan teks di terminal + `report.html` (grafik frame-time dengan stutter ditandai).

### 5.3 `stabil apply --profile <file.toml>` (jalan sampai Ctrl+C)
- Profil berisi daftar proses "pengganggu" (default: Discord, browser, updater) dan aksi sistem.
- Aksi yang diizinkan:
  1. EcoQoS + `BELOW_NORMAL_PRIORITY_CLASS` untuk proses pengganggu, dipasang ulang kalau proses tersebut restart.
  2. Pindah ke power plan performa tinggi, lalu dikembalikan ke plan semula.
  3. *(opsional, default mati)* `GlobalTimerResolutionRequests` + request timer 1 ms selama game di foreground.
- Setiap perubahan dicatat di `state.json` **sebelum** diterapkan. Saat keluar (termasuk Ctrl+C), semua di-revert. `stabil revert` membereskan sisa kalau tool sempat crash.
- **Daftar larangan keras (dicek di kode):** tidak membuka handle ke proses game selain `PROCESS_QUERY_LIMITED_INFORMATION`; tidak `ReadProcessMemory`/`WriteProcessMemory`; tidak inject DLL; tidak memasang driver; tidak menutup proses.

### 5.4 `stabil compare <sesiA> <sesiB>`
- Tabel selisih avg / 1% low / 0.1% low / stutter per menit + distribusi label penyebab. Peringatan kalau sesinya tidak sebanding (beda map/durasi, satu dicolok dan satu tidak).

### 5.5 Urutan pengerjaan
1. `record` + `report` (fase diagnosa), dipakai dulu di beberapa sesi Valorant.
2. `apply` + `revert`, cuma untuk aksi yang relevan dengan penyebab yang ditemukan.
3. `compare`.

## 6. Kriteria sukses
- Di sesi Valorant yang sebanding: **1% low naik dan stutter per menit turun** secara konsisten (≥3 sesi per kondisi). Rata-rata FPS bukan metrik utama.
- Kalau `report` menunjukkan penyebabnya hardware (thermal, power limit, RAM), tool dianggap sukses kalau **menunjukkannya dengan jelas**, walaupun tidak bisa memperbaikinya.

## 7. Batasan dan risiko
- Tidak ada jaminan resmi dari Riot bahwa PresentMon atau EcoQoS di proses lain aman. Riset tidak menemukan laporan ban dari keduanya, tapi ini belum terverifikasi. Mitigasi: hanya pakai API Windows yang terdokumentasi, dan tidak menyentuh proses game.
- EcoQoS di Discord berpotensi bikin voice patah-patah. Harus dites, dan bisa dikecualikan di profil.
- Laptop OEM bisa throttle lewat firmware/EC tanpa terlihat oleh Windows. Dalam kasus itu label `UNKNOWN` bisa muncul.

## 8. Diserahkan ke builder
Skema CSV final, pilihan crate PDH/HTML chart, ambang stutter yang tepat (mulai dari 2× median dan dikalibrasi dari data nyata), format TOML profil, struktur modul.
