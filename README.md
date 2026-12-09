# stabil

Tool CLI (Rust, Windows) buat bikin **frame-time game lebih stabil**, dengan cara yang bisa dibuktikan:

1. **`record`**: rekam frame-time (lewat PresentMon) + telemetri CPU/GPU/proses selama main.
2. **`report`**: hitung FPS rata-rata, **1% low**, **0.1% low**, stutter per menit, dan beri label **penyebab yang paling mungkin** untuk tiap stutter.
3. **`apply`**: turunkan prioritas proses latar (Discord, browser, dll.) dan pindah power plan selama main. Semua dikembalikan otomatis saat berhenti.
4. **`compare`**: bandingkan sesi sebelum dan sesudah, pakai angka.

Ukuran sukses: **1% low naik dan stutter/menit turun**. FPS rata-rata bukan ukuran utamanya.

## Apa yang TIDAK dilakukan tool ini

- Tidak membuka proses game selain untuk *query* nama, tidak membaca atau menulis memorinya, tidak inject DLL, tidak hook.
- Tidak mengubah priority/affinity proses game, Vanguard (`vgc`, `vgk`, `vgtray`), proses Riot, atau proses sistem. Daftar lengkapnya ada di `src/profile.rs` (`PROTECTED`). Profil yang mencantumkan proses-proses itu akan ditolak.
- Tidak memasang driver kernel (WinRing0 dan sejenisnya diblokir Vanguard). Data sensor diambil dari API Windows (PDH, `CallNtPowerInformation`) dan NVML.
- Tidak menutup proses apa pun dan tidak menulis registry.

> **Catatan jujur:** belum ada jaminan resmi dari Riot bahwa PresentMon atau Efficiency Mode di proses lain itu aman. Tidak ditemukan laporan ban dari keduanya, tapi itu belum terbukti. Gunakan dengan risiko sendiri.

## Build

Butuh Rust (toolchain MSVC) di Windows:

```
cargo build --release
```

Hasilnya di `target\release\stabil.exe`. Kalau repo ini di-push ke GitHub, workflow `.github/workflows/windows.yml` akan build, test, dan menyediakan `stabil.exe` sebagai artifact.

## Setup PresentMon

1. Unduh **PresentMon console** dari https://github.com/GameTechDev/PresentMon/releases (file `PresentMon-x.y.z-x64.exe`, bukan installer GUI).
2. Ganti namanya jadi `PresentMon.exe`, taruh di folder yang sama dengan `stabil.exe`.
3. Cek dengan `PresentMon.exe --help`. stabil memakai flag `--process_name`, `--output_file`, `--qpc_time`, `--session_name`, `--stop_existing_session`, `--terminate_on_proc_exit`, `--no_console_stats`, `--terminate_existing_session`.

## Cara pakai (Valorant)

Semua perintah `record`, `apply`, dan `revert` harus dijalankan dari terminal **Run as administrator**. Masuk dulu ke folder stabil (`cd C:\path\ke\stabil`) supaya path profil di bawah ini cocok. Rekaman selalu disimpan di folder `sessions` di sebelah `stabil.exe`.

**1. Rekam baseline** (1 match Deathmatch, kondisi seperti biasa, Discord terbuka):

```
stabil record --process VALORANT-Win64-Shipping.exe --target-fps 144
```

Jalankan sebelum atau sesudah game dibuka (tool akan menunggu). Berhenti dengan Ctrl+C, atau otomatis saat game ditutup.

**2. Lihat laporannya:**

```
stabil report sessions\20261209-210000
```

Laporan muncul di terminal dan di `report.html` (grafik frame-time, garis merah = stutter).

**3. Coba optimasi.** Di terminal admin kedua:

```
stabil apply --profile profiles\valorant.toml
```

Biarkan jalan, lalu rekam lagi 1 match Deathmatch di terminal pertama. Setelah selesai, tekan Ctrl+C di terminal `apply`; semua perubahan dikembalikan.

**4. Bandingkan:**

```
stabil compare sessions\<baseline> sessions\<sesudah>
```

Lakukan minimal 3 sesi per kondisi sebelum menarik kesimpulan. Satu match saja hasilnya bisa kebetulan.

Kalau `apply` sempat crash atau laptop mati, jalankan `stabil revert`. Perubahan yang tertinggal juga otomatis dikembalikan saat `apply` dijalankan lagi.

## Arti label penyebab

| Label | Artinya | Yang bisa dicoba |
|---|---|---|
| `CPU_THERMAL` | Clock P-core dibatasi di bawah 95% maksimum, atau Windows melaporkan Performance Limit < 95% | Dinginkan laptop (cooling pad, bersihkan kipas), mode performa di aplikasi bawaan laptop. Software tidak bisa mengatasi ini. |
| `GPU_THERMAL` | NVIDIA melaporkan thermal slowdown | Sama seperti di atas |
| `GPU_POWER` | GPU dibatasi power limit | Mode performa/turbo di aplikasi laptop, pastikan dicolok charger |
| `ON_BATTERY` | Laptop tidak dicolok | Colok charger |
| `BACKGROUND_PROC x.exe` | Proses lain memakai ≥10% CPU (Discord ≥5%) di sekitar stutter | Tambahkan ke `demote` di profil, atau matikan overlay/hardware acceleration di aplikasinya |
| `CPU_BOUND` / `GPU_BOUND` | Tidak ada penyebab eksternal; frame-nya memang berat di CPU/GPU | Turunkan setting grafis yang relevan |
| `UNKNOWN` | Tidak ada sinyal yang cocok | Bisa throttling firmware/EC laptop yang tidak terlihat Windows, network, atau shader compile |

RAM 12+8 GB (mode flex) sebagian berjalan single-channel. Itu batasan hardware yang tidak bisa diukur langsung oleh tool ini; solusinya pasangan RAM dengan kapasitas sama.

## Profil

`profiles\valorant.toml`:

- `game`: exe game (selalu dilindungi).
- `demote`: proses yang diberi **Efficiency Mode** (EcoQoS + prioritas Below Normal, sama seperti fitur di Task Manager). Kalau voice Discord jadi patah-patah, hapus `discord.exe` dari daftar.
- `power_plan`: `high_performance`, `ultimate`, atau GUID dari `powercfg /list`. Dikembalikan saat selesai. ReviOS punya power plan sendiri; kalau sudah memakainya, hapus baris ini.
- `timer_resolution_ms`: opsional, default mati (lihat di bawah).
- `reapply_interval_s`: seberapa sering proses baru/restart dicek (default 2 detik).

### Timer resolution

Sejak Windows 10 2004, request timer resolution hanya berlaku untuk proses yang memintanya. stabil tidak menulis registry, jadi `timer_resolution_ms` **tidak berefek ke game** kecuali kamu sendiri sudah menyalakan `GlobalTimerResolutionRequests` di Windows 11. Nyalakan hanya kalau `compare` menunjukkan perbedaan.

## Pengembangan

```
cargo test
cargo clippy --all-targets -- -D warnings
```

Logika (parsing, statistik, deteksi stutter, label penyebab, jurnal revert, compare) dites lintas platform. Kode Windows ada di `src/win/` dan hanya dikompilasi di Windows (`--features wincheck` dipakai untuk type-check dari host lain).

Desain dan rencana: `docs/superpowers/specs/` dan `docs/superpowers/plans/`.
