# Cadence

**Cadence** is a lightweight, native Rust desktop application (GUI + CLI) for Windows designed to **measure, diagnose, and stabilize game frame-time pacing** — focused on raising **1% Low / 0.1% Low FPS** and eliminating micro-stutters with verifiable data instead of placebo registry tweaks.

Built with pure Rust (`eframe`/`egui` + Win32 APIs), **Cadence** uses minimal memory (~20–35 MB RAM, zero Electron/WebView2 overhead) and features a clean, borderless macOS-inspired interface.

---

## Screenshots

### Record & Diagnose View
![Cadence — Record & Diagnose](assets/cadence-record.png)

---

## Key Features

- **Clean macOS-Inspired Desktop GUI (`Cadence.exe`):**
  - Borderless window with custom draggable titlebar, traffic-light window controls, 1px hairline borders, Dark / Light theme toggle, persistent GUI preferences (`settings.json`), optional **Start with Windows (`--minimized`)**, and native **System Tray** support (live status, quick actions, and automatic `TaskbarCreated` recovery).
  - One-click **Run as Admin** elevation directly from the titlebar.
  - Three streamlined workspaces: **Stabilize**, **Record & Diagnose**, and **Compare**.
- **Safe Frame-Time Stabilization (`Stabilize`):**
  - Dynamically moves distracting background apps (e.g., Discord, browsers, updaters, indexers) into Windows **Efficiency Mode (`EcoQoS`)** + `Below Normal` priority, plus best-effort **Low Memory Priority**, **Very Low I/O Priority**, and **Hybrid E-Core Affinity** on hybrid CPUs — keeping P-Cores, RAM cache, and disk bandwidth dedicated to your game.
  - **Multi-Game Profiles, Batch Generator & Auto-Detect Games:** Switch between `profiles/*.toml`, create new game profiles in one click, or run **Detect Game** to automatically discover installed games (Steam, Epic, Riot, Xbox/Game Pass, GOG, Uninstall Registry, custom folders, and running games) and generate `.toml` profiles for all detected games at once.
  - **Auto-Stabilize & Auto-Record:** Watches all saved profiles in the background, activates stabilization automatically when any configured game launches, optionally **Auto-Records** a timed benchmark after a configurable warmup delay (to skip lobby/loading spikes), or lets you toggle recording anytime in-game with **`Ctrl+Shift+R`**, and reverts cleanly on exit.
  - **Pre-Flight System Health & Live Hardware Strip:** Checks AC charger status, free physical RAM, Windows Game Mode (with 1-click **Enable Game Mode**), active Power Plan, **Trim Background RAM**, plus live CPU P-Core clock, GPU temp/power/load, and RAM usage.
  - **Smart Auto Scan:** Scans currently running background apps in a background thread, ranks them by CPU & RAM usage, filters out protected game/anti-cheat/Windows system/driver processes, and lets you add them with one click.
  - Temporarily switches to your chosen Windows Power Plan (auto-discovers installed plans via `powercfg /list`, including custom plans like ReviOS *Ultra Performance*).
  - **Journaled Auto-Revert (`state.json`) & Live Activity Feed (`stabilize.log`):** Every change is recorded before being applied, dead PIDs are pruned automatically, and recent entries from `stabilize.log` appear right inside the Stabilize tab.
- **Evidence-Based Recording & Diagnostics (`Record & Diagnose`):**
  - Integrates with **Intel PresentMon** (console, launched windowless, with one-click **Auto-Install** inside the GUI) + Windows PDH / NVML telemetry (including Disk Queue I/O and GPU 3D fallback for non-NVIDIA GPUs) to capture frame-times alongside CPU, GPU, power, memory, and grouped background process spikes.
  - Optional recording **Timer** (`Unlimited`, `2 min`, `3 min`, `5 min`) for balanced A/B benchmarking, plus **Session Labels**, **Delete**, and **Copy Summary (Markdown)**.
  - Calculates **Average FPS**, **1% Low**, **0.1% Low**, **Consistency %**, **P99**, **Stutters/min**, and **Hardware Summary** (CPU P-Core MHz, Peak GPU Temp, Avg GPU Power, Peak RAM), with in-app **Frame-Time & CPU/GPU Correlation Charts**, actionable per-cause recommendations, one-click **`+ Demote`** fixes, and a standalone interactive **`report.html`**.
- **Before vs. After Comparison (`Compare`):**
  - Side-by-side comparison of baseline vs. stabilized sessions with percentage delta cards, Pacing Consistency, **Stabilizer / Power Plan context**, **Hardware Telemetry diff** (CPU P-Core MHz, GPU Temp/Power, Peak RAM), **Stutter Causes Breakdown** table, validity warnings, auto-selection of the two latest sessions, **Copy Comparison**, and **Export HTML** (`compare_report.html`).
- **Full CLI Included (`stabil.exe`):**
  - The original headless CLI binary is preserved and shares the exact same Rust core (`src/lib.rs`).

---

## Safety Guarantees (What Cadence Does NOT Do)

Cadence is designed with strict guardrails for competitive games (such as Valorant):

- **Never touches game or anti-cheat processes:** Does not open game memory, inject DLLs, hook APIs, or modify priority/affinity of the target game, Riot Vanguard (`vgc.exe`, `vgk*`, `vgtray.exe`), Riot Client (`riot*`), or critical Windows processes (`dwm.exe`, `audiodg.exe`, `csrss.exe`, etc. — enforced by `PROTECTED` in `src/profile.rs`).
- **No kernel drivers:** Does not install WinRing0 or any third-party kernel driver. All telemetry uses standard Windows APIs (PDH, `CallNtPowerInformation`) and NVIDIA NVML.
- **No permanent registry modifications & no forced process kills:** Background apps are never terminated, and all runtime changes are reverted cleanly on exit.

> **Disclaimer:** While Cadence never interacts with game memory or anti-cheat processes, neither Riot nor other publishers officially endorse third-party frame-time tools or PresentMon. Use at your own discretion.

---

## Getting Started

### Prerequisites
- **Windows 10 / 11 (64-bit)**
- **Rust toolchain (MSVC)** — to build from source (`rustup.rs`)
- **PresentMon Console** *(optional — only needed for the **Record & Diagnose** tab)*:
  1. Download the console executable (`PresentMon-x.y.z-x64.exe`, not the GUI installer) from [GameTechDev/PresentMon Releases](https://github.com/GameTechDev/PresentMon/releases).
  2. Rename it to **`PresentMon.exe`** and place it next to `Cadence.exe`.

### Build from Source

```powershell
git clone https://github.com/muhamadmaulanarizki/Cadence.git
cd Cadence
cargo build --release --bins
```

Compiled binaries will be created in `target\release\`:
- `target\release\Cadence.exe` — Desktop GUI
- `target\release\stabil.exe` — Command-Line Interface

---

## Usage

### Desktop GUI (`Cadence.exe`)
1. Launch **`Cadence.exe`**.
2. Click **Run as Admin** in the top-right titlebar (required by Windows to adjust other processes' priority/EcoQoS, switch power plans, and run PresentMon ETW sessions).
3. In the **Stabilize** tab:
   - Verify your protected game executable (default: `VALORANT-Win64-Shipping.exe`).
   - Select your desired **Power Plan** and customize the **Background Apps (EcoQoS)** list (manually or via **Auto Scan**), then click **Save Profile**. Your edits are saved to `profiles/user.toml` (gitignored), which the GUI loads instead of the default `profiles/valorant.toml` when it exists.
   - Click **Start Stabilizing** and minimize Cadence while playing.
   - Click **Stop & Revert** (or close Cadence) when finished to restore all priorities and your original power plan.
4. *(Optional)* In **Record & Diagnose**, click **Start Recording** during a match, then inspect your metrics, stutter causes, and **Open HTML Report**, or compare two sessions in the **Compare** tab.

### CLI (`stabil.exe`)

Run from an **Administrator** terminal:

```powershell
# Apply optimization profile until Ctrl+C (auto-reverts on exit)
.\target\release\stabil.exe apply --profile profiles\valorant.toml

# Revert any leftover changes after a crash
.\target\release\stabil.exe revert

# Record a baseline or post-optimization session (requires PresentMon.exe)
.\target\release\stabil.exe record --process VALORANT-Win64-Shipping.exe --target-fps 144

# Generate terminal summary + report.html
.\target\release\stabil.exe report sessions\<session-folder>

# Compare Baseline (A) vs. After (B)
.\target\release\stabil.exe compare sessions\<baseline> sessions\<after>
```

---

## Stutter Cause Labels

| Label | Meaning | Suggested Action |
|---|---|---|
| `CPU_THERMAL` | P-Core clock throttled below 95% max or Windows Performance Limit < 95% | Improve laptop cooling / clean fans / switch to Performance thermal mode |
| `GPU_THERMAL` | NVIDIA NVML reported thermal slowdown | Improve cooling / clean fans |
| `GPU_POWER` | GPU hit power limit | Plug in AC charger and enable Performance mode |
| `ON_BATTERY` | Laptop running on battery power | Plug in AC charger |
| `BACKGROUND_PROC <exe>` | Another process used ≥10% CPU (Discord ≥5%) during stutter | Add process to `demote` list or disable its overlay / hardware acceleration |
| `MEMORY_PRESSURE` | High hard page faults (`\Memory\Pages Input/sec` ≥100/s) or RAM usage ≥92% | Close heavy background apps (browsers/IDEs) before gaming |
| `DISK_IO` | High disk queue length (≥2.0) during stutter | Pause downloads/updates/backups or demote sync apps |
| `CPU_BOUND` / `GPU_BOUND` | Frame workload exceeded hardware budget with no external bottleneck | Lower in-game graphics settings or close heavy RAM/CPU apps |
| `UNKNOWN` | No telemetry signal matched | Possible EC/firmware throttling, network spike, or shader compilation |

---

## Profile Format (`profiles/valorant.toml`)

```toml
game = "VALORANT-Win64-Shipping.exe"

demote = [
  "discord.exe",
  "chrome.exe",
  "msedge.exe",
  "msedgewebview2.exe",
  "steamwebhelper.exe",
  "onedrive.exe",
  "searchindexer.exe",
]

# Optional: "high_performance", "ultimate", or any GUID from `powercfg /list`
# power_plan = "6a93ec26-284d-4943-9fc4-c9616def55c6"

reapply_interval_s = 2
```

---

## Development & Testing

```powershell
cargo test --lib
cargo build --release --bins
```

## License

MIT
