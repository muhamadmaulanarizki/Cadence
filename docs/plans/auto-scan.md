# Implementation Plan: Auto Scan for Background Apps (Cadence)

> Self-contained brief for an AI coding agent. Read the whole document before editing anything.

## 0. Project context

- Repo: Rust workspace `fps-stabilizer`. Library crate is `stabil` (`src/lib.rs`); the GUI binary is **`Cadence`** (`src/bin/stabil_gui.rs`, eframe/egui 0.31), and it imports the library as `stabil::...`.
- Purpose: a Windows FPS stabilizer. In the **Stabilize** tab the user keeps a `demote_list` of background `.exe` names. While "stabilizing", a worker thread applies **EcoQoS (Efficiency Mode) + lower priority** to those processes. EcoQoS affects **CPU scheduling only** (E-cores, lower clocks), not RAM.
- Relevant existing code (verify before editing):
  - `src/profile.rs`: `pub const PROTECTED: &[&str]` (patterns ending in `*` are prefixes; otherwise case-insensitive exact match) and `pub fn is_protected(name: &str, game: &str) -> bool`. Unit tests live in `#[cfg(test)] mod tests` in this file.
  - `src/win/mod.rs`: Windows-only modules are gated with `#[cfg(any(windows, feature = "wincheck"))]`.
  - `src/win/control.rs`: existing `sysinfo` 0.32 usage pattern (`System::new()`, `refresh_processes_specifics(ProcessesToUpdate::All, true, ProcessRefreshKind::new())`, `p.name().to_string_lossy().to_ascii_lowercase()`).
  - `src/gui/app.rs`: `pub struct StabilApp` has `game_exe: String`, `demote_list: Vec<String>` (always lowercase), `new_demote_input: String`, `apply_worker: Option<ApplyWorker>`, `banner`, `fn set_banner(&mut self, msg: String, is_error: bool)`, and `fn poll_workers(&mut self)` (called every frame from `update`).
  - `src/gui/views/stabilize.rs`: `let is_running = app.apply_worker.is_some();` near the top. The section titled `"Background Apps to Demote (Efficiency Mode / EcoQoS)"` (around line 234) renders the chip list, then a manual-add row wrapped in `ui.add_enabled_ui(!is_running, ...)` (around lines 300-327) that runs: trim + lowercase → `is_protected` check (error banner) → dedupe → push.
  - `src/gui/theme.rs`: has `card_frame(pal)` and `pill_badge`, which you can reuse for styling.
- **Important:** the apply worker receives a *clone* of `demote_list` when it starts. Any edits made while it runs are NOT applied, which is why adding is disabled while `is_running`.

## 1. Goal

Add an **Auto Scan** button to the "Background Apps to Demote" section. It finds user apps that are currently **using CPU**, shows up to 8 of them in an inline panel, and lets the user add each one to `demote_list` with **+ Add**.

## 2. Hard rules

1. Touch only the files listed in section 4. Do not rename or refactor unrelated code.
2. Never suggest a process for which `profile::is_protected(name, game_exe)` is true.
3. Do not add an "Add All" button (demoting OBS or voice chat by accident hurts the user).
4. All adds must be disabled while `is_running`.
5. The scan must not block the UI thread. It sleeps about 1 s for CPU sampling, so run it on a background thread.
6. No new dependencies. `sysinfo = "0.32"` is already in `Cargo.toml`.
7. `cargo clippy --all-targets -- -D warnings` must pass with zero warnings.

## 3. Selection rules

A process is a candidate only if all of these hold:

1. `!is_protected(name, game)`.
2. Its exe is **not** located under `%SystemRoot%` (default `C:\Windows`, compared case-insensitively). If `exe()` is `None` (unreadable, usually a SYSTEM process), treat it as a system process and **skip** it.
3. It does not match `SCAN_EXCLUSIONS` (same `*`-prefix semantics as `PROTECTED`). These are critical processes that live outside `C:\Windows`:
   ```
   "msmpeng.exe", "nissrv.exe", "mpdefendercoreservice.exe", "securityhealthservice.exe",
   "nvcontainer.exe", "nvdisplay.container.exe",
   "amdfendrsr.exe", "atieclxx.exe", "radeonsoftware.exe",
   "igfx*",
   "memory compression", "registry", "secure system", "system idle process",
   ```
4. It is not already in `demote_list`.

Then, after filtering:

- **Group** by lowercase name: sum RAM and CPU, and count instances.
- **Drop** groups with `cpu_pct < 0.5` **and** `ram_mb < 30`.
- **Normalize CPU:** sysinfo's `cpu_usage()` is per-core (it can exceed 100), so divide by the number of logical CPUs. The result is a percentage of the whole machine.
- **Sort** by `cpu_pct` descending, then `ram_mb` descending, and keep the **top 8**.

## 4. Code changes

### 4.1 `src/profile.rs`: pure logic (no Windows APIs, fully unit-testable)

Add:

```rust
pub const SCAN_EXCLUSIONS: &[&str] = &[ /* list from section 3 */ ];

/// One raw process sample (before grouping).
#[derive(Debug, Clone)]
pub struct RawProc {
    pub name: String,        // any case; normalized inside
    pub ram_mb: u64,
    pub cpu_pct: f32,        // already normalized to % of whole machine
    pub in_system_dir: bool, // exe under %SystemRoot% OR exe path unknown
}

#[derive(Debug, Clone, PartialEq)]
pub struct ScannedApp {
    pub name: String,     // lowercase, e.g. "discord.exe"
    pub instances: usize,
    pub ram_mb: u64,
    pub cpu_pct: f32,
}

pub fn is_scan_excluded(name: &str, game: &str) -> bool; // is_protected || matches SCAN_EXCLUSIONS
pub fn rank_scan_candidates(procs: &[RawProc], game: &str, demoted: &[String]) -> Vec<ScannedApp>;
```

You may extract the existing `*`-pattern matching inside `is_protected` into a private helper (`fn matches_pattern(list: &[&str], n: &str) -> bool`) so both functions share it. `is_protected` must keep its exact signature and behavior.

### 4.2 `src/win/scan.rs` (new file) plus one line in `src/win/mod.rs`

Register it in `src/win/mod.rs`:

```rust
#[cfg(any(windows, feature = "wincheck"))]
pub mod scan;
```

Then implement:

```rust
pub fn snapshot_processes() -> Vec<crate::profile::RawProc>
```

- Build the refresh kind: `ProcessRefreshKind::new().with_cpu().with_memory().with_exe(UpdateKind::OnlyIfNotSet)`.
- Refresh, sleep `max(sysinfo::MINIMUM_CPU_UPDATE_INTERVAL, 1s)`, then refresh again.
- Get the logical CPU count with `std::thread::available_parallelism()` (fallback 1).
- Read the system root from `std::env::var("SystemRoot")`, falling back to `C:\Windows`.
- For each process:
  - `name` = `p.name().to_string_lossy()`
  - `ram_mb` = `p.memory() / 1_048_576` (bytes in sysinfo 0.32)
  - `cpu_pct` = `p.cpu_usage() / n_cpus`
  - `in_system_dir` = `exe` is `None`, or the exe path lowercased starts with the system root lowercased
- Do not modify `control.rs` or `system.rs`.

### 4.3 `src/gui/app.rs`

1. Add fields (initialize them in `new()`):
   - `pub scanned_apps: Vec<stabil::profile::ScannedApp>` (use whatever path the file already uses for `profile`)
   - `pub show_scan_panel: bool`
   - `pub scan_rx: Option<std::sync::mpsc::Receiver<Vec<ScannedApp>>>`
2. Add `pub fn start_auto_scan(&mut self)`. If a scan is already running, return immediately. Otherwise:
   - create an mpsc channel;
   - clone `game_exe` and `demote_list`;
   - `std::thread::spawn` a closure that calls `snapshot_processes()`, then `rank_scan_candidates(...)`, then `tx.send(...)`;
   - set `show_scan_panel = true` and store the receiver in `scan_rx`.
3. In `poll_workers()`, when `scan_rx` is `Some`, call `try_recv()`:
   - `Ok(v)`: set `scanned_apps = v` and `scan_rx = None`.
   - `Disconnected`: set `scan_rx = None` and show an error banner.
4. While `scan_rx.is_some()`, call `ctx.request_repaint()` in `update`, following the same pattern already used for running workers.
5. Add `pub fn try_add_demote(&mut self, name: &str) -> bool`, the single place where adding happens:
   - Normalize: trim + `to_ascii_lowercase`. If the result is empty, return false.
   - If `is_protected(&clean, &self.game_exe)`, show the same error banner text used today and return false.
   - If it is already in `demote_list`, return false.
   - Otherwise push it, `scanned_apps.retain(|a| a.name != clean)`, and return true.

### 4.4 `src/gui/views/stabilize.rs`

1. Replace the plain section label with a `ui.horizontal` row:
   - The existing label text on the left.
   - On the right, using `ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), ...)`, an **`Auto Scan`** button. While `app.scan_rx.is_some()` it shows **`Scanning…`** and is disabled. It is also disabled when `is_running`. Clicking it calls `app.start_auto_scan()`.
2. Refactor the manual-add row to call `app.try_add_demote(&input)` and clear `new_demote_input` when it returns true. The behavior must stay identical.
3. When `app.show_scan_panel` is true, render a subtle card (`pal.card_bg_subtle` fill, `pal.border` stroke, rounded corners, matching the existing chip style) directly below the chip list:
   - **Header:** `Detected Background Apps` on the left and a `Close` button on the right. Close sets `show_scan_panel = false` and clears `scanned_apps`.
   - **While scanning:** a spinner plus `Scanning running apps…`.
   - **Rows:** `name (instances)` (omit `(n)` when it is 1) · badge `{cpu:.1}% CPU` · badge `{ram} MB` · `+ Add` button. Wrap all `+ Add` buttons in `ui.add_enabled_ui(!is_running, ...)`. Collect the clicked name into a local `Option<String>` and call `try_add_demote` after the loop, so you never mutate while iterating.
   - **Empty result:** `No heavy background apps detected right now.`
   - **Footer hint** (muted, small): `Tip: recording or voice apps (OBS, Discord) may stutter when demoted.`

## 5. Unit tests (in `src/profile.rs` → `mod tests`)

Write these tests:

1. `scan_excludes_system_and_protected`: candidates with high CPU should be filtered out:
   - `svchost.exe` (`in_system_dir: true`)
   - `explorer.exe` (`in_system_dir: true`)
   - `MsMpEng.exe`
   - `vgc.exe`
   - `Memory Compression`
   - `VALORANT-Win64-Shipping.exe` (pass it as `game`, in different case)
2. `scan_allows_user_apps`: `discord.exe`, `chrome.exe`, and `mysqld.exe` (`in_system_dir: false`) all appear.
3. `scan_groups_by_lowercase_name`: three `Chrome.exe` entries become one `chrome.exe` with `instances == 3`, summed RAM and summed CPU.
4. `scan_skips_already_demoted_and_tiny`: a name already in `demoted` is skipped, and a 0.1% CPU / 10 MB process is skipped.
5. `scan_sorts_by_cpu_and_caps_at_8`: 10 valid apps go in, 8 come out, sorted by CPU descending.

Also make sure all existing tests in `profile.rs` still pass unchanged.

## 6. Verification

```powershell
cargo test
cargo clippy --all-targets -- -D warnings
cargo build --release --bin Cadence
```

Manual checks in `target\release\Cadence.exe`:

- [ ] Click **Auto Scan** while idle. The UI stays responsive (about 1 s), and active user apps such as browsers, Discord and IDEs appear. `svchost`, `explorer`, Defender and GPU driver processes do not.
- [ ] Click **+ Add**. The app appears as a chip and disappears from the panel.
- [ ] Type a protected name, such as `vgc.exe`, into the manual input. You get the same error banner as before.
- [ ] Start stabilizing. **Auto Scan** and **+ Add** are both disabled.
- [ ] **Close** hides the panel.

## 7. Out of scope

Periodic or automatic scanning, an "Add All" button, auto-flagging risky apps beyond the hint text, and persisting scan results.
