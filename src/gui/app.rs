use crate::gui::theme::{apply_theme, Palette, ThemeMode};
use crate::gui::titlebar::draw_titlebar;
use crate::gui::views;
use crate::gui::worker::{
    revert_leftovers, spawn_compare, spawn_detect_games, spawn_health_check,
    spawn_install_presentmon, spawn_load_report, spawn_scan_custom_folder, spawn_trim_ram,
    ApplyEvent, ApplyWorker, GameWatcher, LiveHwWorker, RecordEvent, RecordWorker,
};
use eframe::egui::{self, Color32, CornerRadius, Margin, Stroke, Vec2};
use stabil::{applylog, compare, game_detect, profile, record, report, session, settings, win};
use std::collections::HashMap;
use std::path::PathBuf;
use std::sync::mpsc;

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum Tab {
    Stabilize,
    Record,
    Compare,
}

/// File the GUI saves to, next to the shipped `valorant.toml` (which it never overwrites).
const USER_PROFILE_FILE: &str = "user.toml";

pub struct StabilApp {
    pub theme: ThemeMode,
    pub tab: Tab,
    pub is_admin: bool,

    // Paths
    pub profiles_dir: PathBuf,
    pub available_profiles: Vec<PathBuf>,
    pub new_profile_input: String,
    pub profile_path: PathBuf,
    pub state_path: PathBuf,
    pub settings_path: PathBuf,
    pub sessions_root: PathBuf,
    pub presentmon_path: PathBuf,

    // Profile editor state
    pub game_exe: String,
    pub demote_list: Vec<String>,
    pub new_demote_input: String,
    pub power_plans: Vec<(String, String, bool)>,
    pub selected_power_plan: Option<String>,
    pub timer_resolution_ms: Option<f32>,
    pub reapply_interval_s: u64,

    // Apply worker & Auto-Stabilize state
    pub apply_worker: Option<ApplyWorker>,
    pub demoted_count: usize,
    pub demoted_names: Vec<String>,
    pub game_running: bool,
    pub auto_stabilize: bool,
    pub auto_record: bool,
    pub auto_record_delay_secs: u64,
    pub auto_started: bool,
    pub auto_seen_game: bool,
    pub auto_recorded_this_run: bool,
    pub game_seen_since: Option<std::time::Instant>,
    pub minimize_to_tray: bool,
    pub start_with_windows: bool,
    pub pending_start_minimized: bool,
    pub main_hwnd: isize,
    pub watcher: Option<GameWatcher>,
    pub tray: Option<win::tray::TrayIcon>,
    pub single_instance: Option<win::tray::SingleInstance>,
    pub activity_lines: Vec<String>,
    pub presentmon_install_rx: Option<mpsc::Receiver<anyhow::Result<()>>>,

    // Pre-Flight Health Check & Live Hardware
    pub health: Option<win::system::HealthSnapshot>,
    pub health_rx: Option<mpsc::Receiver<win::system::HealthSnapshot>>,
    pub live_hw: Option<win::system::LiveHwSnapshot>,
    pub live_hw_worker: Option<LiveHwWorker>,
    pub trim_ram_rx: Option<mpsc::Receiver<usize>>,

    // Record & sessions state
    pub record_process: String,
    pub record_target_fps: String,
    pub record_duration_mins: u64,
    pub record_worker: Option<RecordWorker>,
    pub record_state: Option<record::RecordState>,
    pub sessions: Vec<PathBuf>,
    pub session_labels: HashMap<PathBuf, String>,
    pub selected_session: Option<PathBuf>,
    pub session_label_input: String,
    pub confirm_delete_session: bool,
    pub loaded_report: Option<report::ReportData>,
    pub report_rx: Option<mpsc::Receiver<(PathBuf, anyhow::Result<report::ReportData>)>>,

    // Compare state
    pub compare_a: Option<PathBuf>,
    pub compare_b: Option<PathBuf>,
    pub comparison: Option<compare::Comparison>,
    pub compare_rx: Option<mpsc::Receiver<anyhow::Result<compare::Comparison>>>,

    // Auto scan state
    pub scanned_apps: Vec<profile::ScannedApp>,
    pub show_scan_panel: bool,
    pub scan_rx: Option<mpsc::Receiver<Vec<profile::ScannedApp>>>,

    // Auto game detect state
    pub detected_games: Vec<game_detect::DetectedGame>,
    pub show_game_detect_panel: bool,
    pub game_detect_rx: Option<mpsc::Receiver<Vec<game_detect::DetectedGame>>>,
    pub game_filter_input: String,
    pub custom_game_dir: String,

    // Toast / Banner
    pub banner: Option<(String, bool)>,
}

impl StabilApp {
    pub fn new(
        ctx: &egui::Context,
        single_instance: Option<win::tray::SingleInstance>,
        start_minimized: bool,
    ) -> Self {
        let exe = std::env::current_exe().unwrap_or_else(|_| PathBuf::from("Cadence.exe"));
        let exe_dir = exe.parent().unwrap_or(std::path::Path::new(".")).to_path_buf();
        let state_path = exe_dir.join("state.json");
        let settings_path = exe_dir.join("settings.json");
        let sessions_root = session::default_sessions_dir(&exe);
        let presentmon_path = exe_dir.join("PresentMon.exe");
        let gui_cfg = settings::GuiSettings::load_or_default(&settings_path);

        let default_profile = [
            exe_dir.join("profiles").join("valorant.toml"),
            exe_dir.join("..").join("..").join("profiles").join("valorant.toml"),
            PathBuf::from("profiles").join("valorant.toml"),
        ]
        .into_iter()
        .find(|p| p.is_file())
        .unwrap_or_else(|| exe_dir.join("profiles").join("valorant.toml"));
        let profiles_dir = default_profile
            .parent()
            .unwrap_or(std::path::Path::new("profiles"))
            .to_path_buf();
        // The user's edits live in a sibling user.toml (gitignored); valorant.toml stays the shipped default.
        let user_profile = default_profile.with_file_name(USER_PROFILE_FILE);
        let mut profile_path = if user_profile.is_file() {
            user_profile
        } else {
            default_profile
        };
        if let Some(last) = &gui_cfg.last_profile {
            let candidate = profiles_dir.join(last);
            if candidate.is_file() {
                profile_path = candidate;
            }
        }

        let power_plans = win::system::list_power_plans();
        let wake_ctx = ctx.clone();
        let tray = win::tray::TrayIcon::start(move || {
            wake_ctx.request_repaint();
        });

        let mut app = Self {
            theme: if gui_cfg.dark_theme { ThemeMode::Dark } else { ThemeMode::Light },
            tab: Tab::Stabilize,
            is_admin: win::system::is_elevated(),
            profiles_dir,
            available_profiles: Vec::new(),
            new_profile_input: String::new(),
            profile_path,
            state_path,
            settings_path,
            sessions_root,
            presentmon_path,
            game_exe: "VALORANT-Win64-Shipping.exe".to_string(),
            demote_list: vec![
                "discord.exe".into(),
                "chrome.exe".into(),
                "msedge.exe".into(),
                "msedgewebview2.exe".into(),
                "steamwebhelper.exe".into(),
                "onedrive.exe".into(),
                "searchindexer.exe".into(),
            ],
            new_demote_input: String::new(),
            power_plans,
            selected_power_plan: None,
            timer_resolution_ms: None,
            reapply_interval_s: 2,
            apply_worker: None,
            demoted_count: 0,
            demoted_names: Vec::new(),
            game_running: false,
            auto_stabilize: gui_cfg.auto_stabilize,
            auto_record: gui_cfg.auto_record,
            auto_record_delay_secs: gui_cfg.auto_record_delay_secs,
            auto_started: false,
            auto_seen_game: false,
            auto_recorded_this_run: false,
            game_seen_since: None,
            minimize_to_tray: gui_cfg.minimize_to_tray,
            start_with_windows: win::system::is_autostart_enabled(),
            pending_start_minimized: start_minimized && tray.is_some(),
            main_hwnd: 0,
            watcher: None,
            tray,
            single_instance,
            activity_lines: Vec::new(),
            presentmon_install_rx: None,
            health: None,
            health_rx: None,
            live_hw: None,
            live_hw_worker: None,
            trim_ram_rx: None,
            record_process: "VALORANT-Win64-Shipping.exe".to_string(),
            record_target_fps: "144".to_string(),
            record_duration_mins: gui_cfg.record_duration_mins,
            record_worker: None,
            record_state: None,
            sessions: Vec::new(),
            session_labels: HashMap::new(),
            selected_session: None,
            session_label_input: String::new(),
            confirm_delete_session: false,
            loaded_report: None,
            report_rx: None,
            compare_a: None,
            compare_b: None,
            comparison: None,
            compare_rx: None,
            scanned_apps: Vec::new(),
            show_scan_panel: false,
            scan_rx: None,
            detected_games: Vec::new(),
            show_game_detect_panel: false,
            game_detect_rx: None,
            game_filter_input: String::new(),
            custom_game_dir: gui_cfg.custom_game_dir,
            banner: None,
        };

        app.refresh_profiles();
        app.load_profile_from_disk();
        app.refresh_sessions();
        app.refresh_health();
        app.refresh_activity_log();
        app.sync_watcher();
        app.sync_tray_status();
        app
    }

    pub fn save_settings(&self) {
        let cfg = settings::GuiSettings {
            dark_theme: self.theme == ThemeMode::Dark,
            auto_stabilize: self.auto_stabilize,
            auto_record: self.auto_record,
            auto_record_delay_secs: self.auto_record_delay_secs,
            minimize_to_tray: self.minimize_to_tray,
            last_profile: self
                .profile_path
                .file_name()
                .and_then(|n| n.to_str())
                .map(ToString::to_string),
            custom_game_dir: self.custom_game_dir.clone(),
            record_duration_mins: self.record_duration_mins,
        };
        cfg.save(&self.settings_path);
    }

    pub fn toggle_autostart(&mut self, enable: bool) {
        match win::system::set_autostart(enable) {
            Ok(_) => {
                self.start_with_windows = enable;
                let msg = if enable {
                    "Added Cadence (--minimized) to Windows startup."
                } else {
                    "Removed Cadence from Windows startup."
                };
                self.set_banner(msg.into(), false);
            }
            Err(e) => {
                self.start_with_windows = win::system::is_autostart_enabled();
                self.set_banner(format!("Startup setting failed: {e:#}"), true);
            }
        }
    }

    pub fn start_install_presentmon(&mut self) {
        if self.presentmon_install_rx.is_some() {
            return;
        }
        self.banner = None;
        self.presentmon_install_rx = Some(spawn_install_presentmon(self.presentmon_path.clone()));
    }

    pub fn sync_tray_status(&self) {
        let Some(tray) = &self.tray else { return };
        let is_stabilizing = self.apply_worker.is_some();
        let is_recording = self.record_worker.is_some();
        let (tooltip, status_line) = if is_stabilizing && is_recording {
            (
                format!("Cadence — Active + Recording ({})", self.game_exe),
                format!("Status: Stabilizing & Recording ({})", self.game_exe),
            )
        } else if is_stabilizing {
            let tip = format!("Cadence — Active ({}, {} demoted)", self.game_exe, self.demoted_count);
            let line = format!("Status: Active ({})", self.game_exe);
            (tip, line)
        } else if is_recording {
            (
                "Cadence — Recording frame times".to_string(),
                "Status: Recording".to_string(),
            )
        } else if self.watcher.is_some() {
            (
                "Cadence — Watching profiles".to_string(),
                "Status: Watching profiles".to_string(),
            )
        } else {
            ("Cadence — Idle".to_string(), "Status: Idle".to_string())
        };
        tray.set_status(win::tray::TrayStatus {
            tooltip,
            status_line,
            is_stabilizing,
            is_recording,
            auto_stabilize: self.auto_stabilize,
        });
    }

    pub fn refresh_profiles(&mut self) {
        let mut profiles = Vec::new();
        if let Ok(rd) = std::fs::read_dir(&self.profiles_dir) {
            for entry in rd.flatten() {
                let p = entry.path();
                if p.is_file() && p.extension().and_then(|e| e.to_str()) == Some("toml") {
                    profiles.push(p);
                }
            }
        }
        profiles.sort();
        self.available_profiles = profiles;
    }

    pub fn switch_profile(&mut self, path: PathBuf) {
        self.profile_path = path;
        self.selected_power_plan = None;
        self.timer_resolution_ms = None;
        self.load_profile_from_disk();
        self.save_settings();
        if self.auto_stabilize && self.apply_worker.is_none() {
            self.watcher = Some(GameWatcher::start(self.collect_watch_targets()));
        }
    }

    pub fn collect_watch_targets(&self) -> Vec<(PathBuf, String)> {
        let mut out = Vec::new();
        let cur = self.game_exe.trim().to_ascii_lowercase();
        if !cur.is_empty() {
            out.push((self.profile_path.clone(), cur));
        }
        // Prefer user-edited / custom profiles over the shipped valorant.toml fallback.
        let mut ordered = self.available_profiles.clone();
        ordered.sort_by_key(|p| {
            p.file_name()
                .and_then(|n| n.to_str())
                .is_some_and(|n| n.eq_ignore_ascii_case("valorant.toml"))
        });
        for p in ordered {
            if let Ok(text) = std::fs::read_to_string(&p) {
                if let Ok(prof) = profile::load_profile(&text) {
                    let g = prof.game.trim().to_ascii_lowercase();
                    if !g.is_empty() && !out.iter().any(|(_, existing)| existing == &g) {
                        out.push((p, g));
                    }
                }
            }
        }
        out
    }

    pub fn create_profile(&mut self, raw_name: &str) {
        let clean: String = raw_name
            .trim()
            .trim_end_matches(".toml")
            .chars()
            .filter(|c| c.is_ascii_alphanumeric() || *c == '-' || *c == '_')
            .collect();
        if clean.is_empty() {
            self.set_banner("Enter a valid profile name (letters, digits, - or _).".into(), true);
            return;
        }
        let target = self.profiles_dir.join(format!("{clean}.toml"));
        if target.exists() {
            self.switch_profile(target);
            self.new_profile_input.clear();
            return;
        }
        let prof = profile::Profile {
            game: self.game_exe.trim().to_string(),
            demote: self.demote_list.clone(),
            power_plan: self.selected_power_plan.clone(),
            timer_resolution_ms: self.timer_resolution_ms,
            reapply_interval_s: self.reapply_interval_s.max(1),
        };
        let Ok(out) = profile::serialize_profile(&prof) else {
            self.set_banner("Current profile settings are invalid.".into(), true);
            return;
        };
        let _ = std::fs::create_dir_all(&self.profiles_dir);
        match std::fs::write(&target, out) {
            Ok(_) => {
                self.profile_path = target;
                self.new_profile_input.clear();
                self.refresh_profiles();
                self.set_banner(format!("Created profile '{clean}.toml'."), false);
            }
            Err(e) => self.set_banner(format!("Failed to create profile: {e}"), true),
        }
    }

    pub fn refresh_health(&mut self) {
        if self.health_rx.is_none() {
            self.health_rx = Some(spawn_health_check());
        }
    }

    pub fn refresh_activity_log(&mut self) {
        let log_path = applylog::default_path(&self.state_path);
        self.activity_lines = applylog::tail_lines(&log_path, 8);
    }

    pub fn sync_watcher(&mut self) {
        if self.auto_stabilize && self.is_admin && self.apply_worker.is_none() {
            self.watcher = Some(GameWatcher::start(self.collect_watch_targets()));
        } else {
            self.watcher = None;
        }
    }

    fn load_profile_from_disk(&mut self) {
        if let Ok(text) = std::fs::read_to_string(&self.profile_path) {
            if let Ok(p) = profile::load_profile(&text) {
                self.game_exe = p.game.clone();
                self.record_process = p.game;
                self.demote_list = p.demote;
                self.timer_resolution_ms = p.timer_resolution_ms;
                self.reapply_interval_s = p.reapply_interval_s;
                // Only select power plan if it exists in installed Windows power plans
                if let Some(plan) = p.power_plan {
                    if let Ok(guid) = stabil::apply::resolve_plan(&plan) {
                        if self.power_plans.iter().any(|(g, _, _)| g.eq_ignore_ascii_case(&guid)) {
                            self.selected_power_plan = Some(guid);
                        }
                    }
                }
            }
        }
    }

    pub fn save_profile(&mut self) {
        let prof = profile::Profile {
            game: self.game_exe.trim().to_string(),
            demote: self.demote_list.clone(),
            power_plan: self.selected_power_plan.clone(),
            timer_resolution_ms: self.timer_resolution_ms,
            reapply_interval_s: self.reapply_interval_s.max(1),
        };
        let out = match profile::serialize_profile(&prof) {
            Ok(s) => s,
            Err(e) => {
                self.set_banner(format!("Invalid profile: {e:#}"), true);
                return;
            }
        };

        // Never overwrite the shipped default valorant.toml; save edits to user.toml instead,
        // while custom named profiles save directly to their own file.
        let is_shipped_default = self
            .profile_path
            .file_name()
            .and_then(|n| n.to_str())
            .is_some_and(|n| n.eq_ignore_ascii_case("valorant.toml"));
        let target = if is_shipped_default {
            self.profile_path.with_file_name(USER_PROFILE_FILE)
        } else {
            self.profile_path.clone()
        };
        if let Some(parent) = target.parent() {
            let _ = std::fs::create_dir_all(parent);
        }
        match std::fs::write(&target, out) {
            Ok(_) => {
                self.profile_path = target;
                self.refresh_profiles();
                self.set_banner("Profile saved successfully.".into(), false)
            }
            Err(e) => self.set_banner(format!("Failed to save profile: {e}"), true),
        }
    }

    pub fn set_banner(&mut self, msg: String, is_error: bool) {
        self.banner = Some((msg, is_error));
    }

    pub fn start_auto_scan(&mut self) {
        if self.scan_rx.is_some() {
            return;
        }
        let (tx, rx) = std::sync::mpsc::channel();
        let game = self.game_exe.clone();
        let demoted = self.demote_list.clone();
        std::thread::spawn(move || {
            let procs = win::scan::snapshot_processes();
            let ranked = profile::rank_scan_candidates(&procs, &game, &demoted);
            let _ = tx.send(ranked);
        });
        self.show_scan_panel = true;
        self.scan_rx = Some(rx);
    }

    pub fn start_game_detect(&mut self) {
        self.show_game_detect_panel = true;
        if self.game_detect_rx.is_some() {
            return;
        }
        self.game_detect_rx = Some(spawn_detect_games());
    }

    pub fn start_custom_folder_scan(&mut self) {
        let dir = PathBuf::from(self.custom_game_dir.trim());
        if !dir.is_dir() {
            self.set_banner("Enter an existing folder path (e.g. D:\\Games).".into(), true);
            return;
        }
        self.show_game_detect_panel = true;
        if self.game_detect_rx.is_some() {
            return;
        }
        self.game_detect_rx = Some(spawn_scan_custom_folder(dir));
    }

    pub fn select_detected_game(&mut self, display_name: &str, exe_name: &str, create_profile: bool) {
        self.game_exe = exe_name.trim().to_string();
        self.record_process = self.game_exe.clone();
        self.show_game_detect_panel = false;
        self.sync_watcher();
        if create_profile {
            let slug: String = display_name
                .chars()
                .map(|c| if c.is_ascii_alphanumeric() { c.to_ascii_lowercase() } else { '-' })
                .collect();
            let slug = slug.trim_matches('-').to_string();
            let base = if slug.is_empty() {
                exe_name.trim_end_matches(".exe").to_ascii_lowercase()
            } else {
                slug
            };
            self.create_profile(&base);
        } else {
            self.set_banner(format!("Selected game: {display_name} ({exe_name})."), false);
        }
    }

    pub fn enable_game_mode(&mut self) {
        match win::system::set_game_mode(true) {
            Ok(_) => {
                self.refresh_health();
                self.set_banner("Windows Game Mode enabled.".into(), false);
            }
            Err(e) => self.set_banner(format!("Failed to enable Game Mode: {e:#}"), true),
        }
    }

    pub fn start_trim_ram(&mut self) {
        if self.trim_ram_rx.is_some() {
            return;
        }
        self.trim_ram_rx = Some(spawn_trim_ram(self.demote_list.clone(), self.game_exe.clone()));
    }

    pub fn add_common_hogs(&mut self) {
        const COMMON: &[&str] = &[
            "steamwebhelper.exe",
            "epicgameslauncher.exe",
            "battle.net.exe",
            "eaapp.exe",
            "ubisoftconnect.exe",
            "onedrive.exe",
            "discord.exe",
            "chrome.exe",
            "msedge.exe",
            "searchindexer.exe",
        ];
        let mut added = 0usize;
        for name in COMMON {
            if self.try_add_demote(name) {
                added += 1;
            }
        }
        if added > 0 {
            self.set_banner(
                format!("Added {added} common background app(s) to Demote List (save profile to persist)."),
                false,
            );
        } else {
            self.set_banner("All common background apps are already in your Demote List.".into(), false);
        }
    }

    pub fn create_profiles_for_all_detected(&mut self) {
        if self.detected_games.is_empty() {
            return;
        }
        let _ = std::fs::create_dir_all(&self.profiles_dir);
        let mut existing_exes: Vec<String> = Vec::new();
        for p in &self.available_profiles {
            if let Ok(txt) = std::fs::read_to_string(p) {
                if let Ok(prof) = profile::load_profile(&txt) {
                    existing_exes.push(prof.game.trim().to_ascii_lowercase());
                }
            }
        }
        let mut created = 0usize;
        for g in &self.detected_games {
            let exe_lower = g.exe_name.trim().to_ascii_lowercase();
            if exe_lower.is_empty() || existing_exes.contains(&exe_lower) {
                continue;
            }
            let slug: String = g
                .display_name
                .chars()
                .map(|c| if c.is_ascii_alphanumeric() { c.to_ascii_lowercase() } else { '-' })
                .collect();
            let base = slug.trim_matches('-');
            let base = if base.is_empty() {
                exe_lower.trim_end_matches(".exe")
            } else {
                base
            };
            let mut candidate = self.profiles_dir.join(format!("{base}.toml"));
            if candidate.exists() {
                candidate = self
                    .profiles_dir
                    .join(format!("{}-{}.toml", base, exe_lower.trim_end_matches(".exe")));
            }
            if candidate.exists() {
                continue;
            }
            let prof = profile::Profile {
                game: g.exe_name.trim().to_string(),
                demote: self.demote_list.clone(),
                power_plan: self.selected_power_plan.clone(),
                timer_resolution_ms: self.timer_resolution_ms,
                reapply_interval_s: self.reapply_interval_s.max(1),
            };
            if let Ok(out) = profile::serialize_profile(&prof) {
                if std::fs::write(&candidate, out).is_ok() {
                    existing_exes.push(exe_lower);
                    created += 1;
                }
            }
        }
        self.refresh_profiles();
        self.sync_watcher();
        if created > 0 {
            self.set_banner(format!("Created {created} new game profile(s) in profiles\\."), false);
        } else {
            self.set_banner("All detected games already have matching profiles.".into(), false);
        }
    }

    pub fn try_add_demote(&mut self, name: &str) -> bool {
        let clean = name.trim().to_ascii_lowercase();
        if clean.is_empty() {
            return false;
        }
        if profile::is_protected(&clean, &self.game_exe) {
            self.set_banner(
                format!("'{clean}' is a protected system/game/anti-cheat process and cannot be demoted."),
                true,
            );
            return false;
        }
        if self.demote_list.contains(&clean) {
            return false;
        }
        self.demote_list.push(clean.clone());
        self.scanned_apps.retain(|a| a.name != clean);
        true
    }

    pub fn relaunch_as_admin(&mut self) {
        self.single_instance = None;
        if win::system::relaunch_as_admin() {
            self.shutdown_workers();
            std::process::exit(0);
        } else {
            self.single_instance = win::tray::acquire_single_instance(false);
            self.set_banner("Elevation cancelled or failed.".into(), true);
        }
    }

    pub fn start_stabilizing(&mut self) {
        self.start_stabilizing_inner(false);
    }

    fn start_stabilizing_inner(&mut self, auto_started: bool) {
        let prof = profile::Profile {
            game: self.game_exe.trim().to_string(),
            demote: self.demote_list.clone(),
            power_plan: self.selected_power_plan.clone(),
            timer_resolution_ms: self.timer_resolution_ms,
            reapply_interval_s: self.reapply_interval_s.max(1),
        };
        self.watcher = None;
        self.demoted_count = 0;
        self.demoted_names.clear();
        self.game_running = auto_started;
        self.auto_started = auto_started;
        self.auto_seen_game = auto_started;
        self.game_seen_since = auto_started.then(std::time::Instant::now);
        self.banner = None;
        self.apply_worker = Some(ApplyWorker::start(prof, self.state_path.clone()));
        self.sync_tray_status();
    }

    pub fn stop_stabilizing(&mut self) {
        if let Some(mut w) = self.apply_worker.take() {
            let events = w.stop_and_wait();
            self.handle_apply_events(events);
        }
        self.demoted_count = 0;
        self.demoted_names.clear();
        self.game_running = false;
        self.auto_started = false;
        self.auto_seen_game = false;
        self.auto_recorded_this_run = false;
        self.game_seen_since = None;
        self.refresh_activity_log();
        self.refresh_health();
        self.sync_watcher();
        self.sync_tray_status();
    }

    pub fn revert_leftovers(&mut self) {
        match revert_leftovers(&self.state_path) {
            Ok((0, _)) => self.set_banner("No leftover changes to revert.".into(), false),
            Ok((n, errs)) if errs.is_empty() => {
                self.set_banner(format!("Reverted {n} leftover change(s)."), false)
            }
            Ok((_, errs)) => self.set_banner(
                format!("{} change(s) failed to revert: {}", errs.len(), errs.join("; ")),
                true,
            ),
            Err(e) => self.set_banner(format!("Revert failed: {e:#}"), true),
        }
    }

    pub fn start_recording(&mut self) {
        let target_fps = self.record_target_fps.trim().parse::<u32>().ok();
        let duration_secs = if self.record_duration_mins > 0 {
            Some(self.record_duration_mins * 60)
        } else {
            None
        };
        self.banner = None;
        self.record_state = Some(record::RecordState::WaitingForTarget);
        let proc_name = if self.record_process.trim().is_empty() {
            self.game_exe.trim().to_string()
        } else {
            self.record_process.trim().to_string()
        };
        self.record_worker = Some(RecordWorker::start(
            proc_name,
            target_fps,
            duration_secs,
            self.sessions_root.clone(),
            self.presentmon_path.clone(),
            self.apply_worker.is_some(),
        ));
    }

    pub fn stop_recording(&mut self) {
        if let Some(w) = &self.record_worker {
            w.stop();
        }
    }

    pub fn refresh_sessions(&mut self) {
        let mut dirs = Vec::new();
        let mut labels = HashMap::new();
        if let Ok(rd) = std::fs::read_dir(&self.sessions_root) {
            for entry in rd.flatten() {
                let p = entry.path();
                if p.is_dir() && p.join("meta.json").is_file() {
                    if let Ok(s) = session::SessionDir::open(&p) {
                        if let Ok(m) = s.read_meta() {
                            if let Some(lbl) = m.label.filter(|l| !l.trim().is_empty()) {
                                labels.insert(p.clone(), lbl);
                            }
                        }
                    }
                    dirs.push(p);
                }
            }
        }
        dirs.sort();
        dirs.reverse();
        self.sessions = dirs;
        self.session_labels = labels;
        if let Some(sel) = &self.selected_session {
            if !self.sessions.contains(sel) {
                self.selected_session = None;
                self.loaded_report = None;
            }
        }
        if self.selected_session.is_none() {
            if let Some(first) = self.sessions.first().cloned() {
                self.load_session_report(first);
            }
        }
        if self.compare_a.as_ref().is_some_and(|a| !self.sessions.contains(a)) {
            self.compare_a = None;
            self.comparison = None;
        }
        if self.compare_b.as_ref().is_some_and(|b| !self.sessions.contains(b)) {
            self.compare_b = None;
            self.comparison = None;
        }
        if self.sessions.len() >= 2 && self.compare_a.is_none() && self.compare_b.is_none() {
            self.compare_a = Some(self.sessions[1].clone());
            self.compare_b = Some(self.sessions[0].clone());
        }
    }

    pub fn session_display_name(&self, dir: &std::path::Path) -> String {
        let base = dir
            .file_name()
            .and_then(|n| n.to_str())
            .unwrap_or("session");
        match self.session_labels.get(dir) {
            Some(lbl) => format!("{base} [{lbl}]"),
            None => base.to_string(),
        }
    }

    pub fn save_session_label(&mut self) {
        let Some(dir) = self.selected_session.clone() else { return };
        let clean = self.session_label_input.trim().to_string();
        let new_label = if clean.is_empty() { None } else { Some(clean) };
        match session::SessionDir::open(&dir).and_then(|s| {
            let mut m = s.read_meta()?;
            m.label = new_label.clone();
            s.write_meta(&m)?;
            Ok(())
        }) {
            Ok(_) => {
                if let Some(lbl) = &new_label {
                    self.session_labels.insert(dir.clone(), lbl.clone());
                } else {
                    self.session_labels.remove(&dir);
                }
                if let Some(rep) = &mut self.loaded_report {
                    rep.meta.label = new_label;
                }
                self.set_banner("Session label updated.".into(), false);
            }
            Err(e) => self.set_banner(format!("Failed to update session label: {e:#}"), true),
        }
    }

    pub fn delete_selected_session(&mut self) {
        let Some(dir) = self.selected_session.clone() else { return };
        self.confirm_delete_session = false;
        match std::fs::remove_dir_all(&dir) {
            Ok(_) => {
                if self.compare_a.as_ref() == Some(&dir) {
                    self.compare_a = None;
                    self.comparison = None;
                }
                if self.compare_b.as_ref() == Some(&dir) {
                    self.compare_b = None;
                    self.comparison = None;
                }
                self.selected_session = None;
                self.loaded_report = None;
                self.session_label_input.clear();
                self.refresh_sessions();
                self.set_banner("Session deleted.".into(), false);
            }
            Err(e) => self.set_banner(format!("Failed to delete session: {e}"), true),
        }
    }

    pub fn load_session_report(&mut self, dir: PathBuf) {
        self.selected_session = Some(dir.clone());
        self.confirm_delete_session = false;
        self.session_label_input = self.session_labels.get(&dir).cloned().unwrap_or_default();
        self.loaded_report = None;
        self.report_rx = Some(spawn_load_report(dir));
    }

    pub fn open_html_report(&mut self, dir: PathBuf) {
        let res = if let Some(data) = &self.loaded_report {
            if self.selected_session.as_ref() == Some(&dir) {
                session::SessionDir::open(&dir).and_then(|s| {
                    std::fs::write(s.report_html(), report::render_html(data))?;
                    Ok(s.report_html())
                })
            } else {
                session::SessionDir::open(&dir).and_then(|s| {
                    let data = report::build(&s)?;
                    std::fs::write(s.report_html(), report::render_html(&data))?;
                    Ok(s.report_html())
                })
            }
        } else {
            session::SessionDir::open(&dir).and_then(|s| {
                let data = report::build(&s)?;
                std::fs::write(s.report_html(), report::render_html(&data))?;
                Ok(s.report_html())
            })
        };
        match res {
            Ok(html_path) => win::system::open_path_or_url(&html_path.display().to_string()),
            Err(e) => self.set_banner(format!("Failed to generate HTML report: {e:#}"), true),
        }
    }

    pub fn run_compare(&mut self) {
        let (Some(a), Some(b)) = (&self.compare_a, &self.compare_b) else {
            self.set_banner("Please select both Session A and Session B.".into(), true);
            return;
        };
        self.comparison = None;
        self.banner = None;
        self.compare_rx = Some(spawn_compare(a.clone(), b.clone()));
    }

    pub fn export_compare_html(&mut self) {
        let Some(cmp) = &self.comparison else { return };
        let label_a = self
            .compare_a
            .as_ref()
            .map(|p| self.session_display_name(p))
            .unwrap_or_else(|| "Baseline (A)".to_string());
        let label_b = self
            .compare_b
            .as_ref()
            .map(|p| self.session_display_name(p))
            .unwrap_or_else(|| "After (B)".to_string());
        let html = compare::render_compare_html(cmp, &label_a, &label_b);
        let _ = std::fs::create_dir_all(&self.sessions_root);
        let out = self.sessions_root.join("compare_report.html");
        match std::fs::write(&out, html) {
            Ok(_) => win::system::open_path_or_url(&out.display().to_string()),
            Err(e) => self.set_banner(format!("Failed to export comparison HTML: {e}"), true),
        }
    }

    fn handle_apply_events(&mut self, events: Vec<ApplyEvent>) {
        for ev in events {
            match ev {
                ApplyEvent::Started { game } => {
                    self.set_banner(format!("Stabilizer active for {game}."), false);
                }
                ApplyEvent::Updated {
                    demoted_count,
                    demoted_names,
                    game_running,
                } => {
                    self.demoted_count = demoted_count;
                    self.demoted_names = demoted_names;
                    self.game_running = game_running;
                    if game_running {
                        self.auto_seen_game = true;
                        self.game_seen_since.get_or_insert_with(std::time::Instant::now);
                    } else {
                        self.game_seen_since = None;
                    }
                    self.refresh_activity_log();
                }
                ApplyEvent::Warning(w) => self.set_banner(format!("Warning: {w}"), true),
                ApplyEvent::Stopped { revert_errors } => {
                    if revert_errors.is_empty() {
                        self.set_banner("Stopped. All changes reverted cleanly.".into(), false);
                    } else {
                        self.set_banner(
                            format!("Stopped with {} revert warning(s).", revert_errors.len()),
                            true,
                        );
                    }
                }
                ApplyEvent::Error(e) => {
                    self.set_banner(e, true);
                    self.apply_worker = None;
                }
            }
        }
    }

    fn poll_workers(&mut self) {
        if let Some(w) = &self.apply_worker {
            let events = w.poll();
            let finished = w.is_finished();
            self.handle_apply_events(events);
            if finished {
                self.apply_worker = None;
                self.refresh_activity_log();
            } else if self.auto_started && self.auto_seen_game && !self.game_running {
                self.stop_stabilizing();
                self.set_banner("Auto-Stabilize: game exited, changes reverted cleanly.".into(), false);
            }
            if self.apply_worker.is_some()
                && self.game_running
                && !self.auto_recorded_this_run
                && self.auto_record
                && self.is_admin
                && self.presentmon_path.is_file()
                && self.record_worker.is_none()
                && self.game_seen_since.is_some_and(|t| t.elapsed().as_secs() >= self.auto_record_delay_secs)
            {
                let game = self.game_exe.trim().to_string();
                if !game.is_empty() {
                    self.auto_recorded_this_run = true;
                    let target_fps = self.record_target_fps.trim().parse::<u32>().ok();
                    let dur_secs = self.record_duration_mins.max(3) * 60;
                    self.record_process = game.clone();
                    self.record_state = Some(record::RecordState::WaitingForTarget);
                    self.record_worker = Some(RecordWorker::start(
                        game,
                        target_fps,
                        Some(dur_secs),
                        self.sessions_root.clone(),
                        self.presentmon_path.clone(),
                        true,
                    ));
                }
            }
        } else if let Some(w) = &self.watcher {
            if let Some(Some((matched_profile, matched_game))) = w.poll_latest() {
                if matched_profile != self.profile_path {
                    self.switch_profile(matched_profile.clone());
                }
                self.start_stabilizing_inner(true);
                let prof_name = matched_profile
                    .file_name()
                    .and_then(|n| n.to_str())
                    .unwrap_or("profile");
                self.set_banner(
                    format!("Auto-Stabilize: {matched_game} detected ({prof_name}), stabilizer active."),
                    false,
                );
            }
        }

        if let Some(w) = &self.record_worker {
            let events = w.poll();
            let mut done_dir = None;
            let mut err_msg = None;
            for ev in events {
                match ev {
                    RecordEvent::State(st) => {
                        self.record_state = Some(st);
                    }
                    RecordEvent::Finished { session_dir, reason } => {
                        done_dir = Some((session_dir, reason));
                    }
                    RecordEvent::Error(e) => {
                        err_msg = Some(e);
                    }
                }
            }
            if let Some((dir, reason)) = done_dir {
                self.record_worker = None;
                self.record_state = None;
                self.refresh_sessions();
                self.load_session_report(dir);
                self.set_banner(format!("Recording finished ({reason})."), false);
            } else if let Some(e) = err_msg {
                self.record_worker = None;
                self.record_state = None;
                self.set_banner(format!("Recording error: {e}"), true);
            }
        }

        if let Some(rx) = &self.scan_rx {
            match rx.try_recv() {
                Ok(apps) => {
                    self.scanned_apps = apps;
                    self.scan_rx = None;
                }
                Err(mpsc::TryRecvError::Disconnected) => {
                    self.scan_rx = None;
                    self.set_banner("Auto scan failed.".into(), true);
                }
                Err(mpsc::TryRecvError::Empty) => {}
            }
        }

        if let Some(rx) = &self.game_detect_rx {
            match rx.try_recv() {
                Ok(games) => {
                    self.detected_games = games;
                    self.game_detect_rx = None;
                }
                Err(mpsc::TryRecvError::Disconnected) => {
                    self.game_detect_rx = None;
                    self.set_banner("Game detection failed.".into(), true);
                }
                Err(mpsc::TryRecvError::Empty) => {}
            }
        }

        if let Some(rx) = &self.health_rx {
            match rx.try_recv() {
                Ok(h) => {
                    self.health = Some(h);
                    self.health_rx = None;
                }
                Err(mpsc::TryRecvError::Disconnected) => {
                    self.health_rx = None;
                }
                Err(mpsc::TryRecvError::Empty) => {}
            }
        }

        if let Some(rx) = &self.report_rx {
            match rx.try_recv() {
                Ok((dir, Ok(data))) => {
                    self.report_rx = None;
                    if self.selected_session.as_ref() == Some(&dir) {
                        self.session_label_input = data.meta.label.clone().unwrap_or_default();
                        self.loaded_report = Some(data);
                    }
                }
                Ok((_, Err(e))) => {
                    self.report_rx = None;
                    self.loaded_report = None;
                    self.set_banner(format!("Failed to load report: {e:#}"), true);
                }
                Err(mpsc::TryRecvError::Disconnected) => {
                    self.report_rx = None;
                    self.set_banner("Failed to load report.".into(), true);
                }
                Err(mpsc::TryRecvError::Empty) => {}
            }
        }

        if let Some(rx) = &self.presentmon_install_rx {
            match rx.try_recv() {
                Ok(Ok(())) => {
                    self.presentmon_install_rx = None;
                    self.set_banner("PresentMon.exe downloaded and installed.".into(), false);
                }
                Ok(Err(e)) => {
                    self.presentmon_install_rx = None;
                    self.set_banner(format!("{e:#}"), true);
                }
                Err(mpsc::TryRecvError::Disconnected) => {
                    self.presentmon_install_rx = None;
                    self.set_banner("PresentMon download failed.".into(), true);
                }
                Err(mpsc::TryRecvError::Empty) => {}
            }
        }

        if let Some(rx) = &self.trim_ram_rx {
            match rx.try_recv() {
                Ok(n) => {
                    self.trim_ram_rx = None;
                    self.refresh_health();
                    self.set_banner(
                        format!("Trimmed unused RAM from {n} background process(es)."),
                        false,
                    );
                }
                Err(mpsc::TryRecvError::Disconnected) => {
                    self.trim_ram_rx = None;
                }
                Err(mpsc::TryRecvError::Empty) => {}
            }
        }

        if let Some(lw) = &self.live_hw_worker {
            if let Some(snap) = lw.poll_latest() {
                self.live_hw = Some(snap);
            }
        }

        if let Some(rx) = &self.compare_rx {
            match rx.try_recv() {
                Ok(Ok(c)) => {
                    self.compare_rx = None;
                    self.comparison = Some(c);
                }
                Ok(Err(e)) => {
                    self.compare_rx = None;
                    self.comparison = None;
                    self.set_banner(format!("Compare failed: {e:#}"), true);
                }
                Err(mpsc::TryRecvError::Disconnected) => {
                    self.compare_rx = None;
                    self.set_banner("Compare failed.".into(), true);
                }
                Err(mpsc::TryRecvError::Empty) => {}
            }
        }
    }

    fn shutdown_workers(&mut self) {
        self.save_settings();
        self.watcher = None;
        if let Some(mut w) = self.apply_worker.take() {
            let _ = w.stop_and_wait();
        }
        if let Some(mut w) = self.record_worker.take() {
            let _ = w.stop_and_wait();
        }
        self.live_hw_worker = None;
        self.tray = None;
    }
}

impl eframe::App for StabilApp {
    fn clear_color(&self, _visuals: &egui::Visuals) -> [f32; 4] {
        [0.0, 0.0, 0.0, 0.0]
    }

    fn on_exit(&mut self, _gl: Option<&eframe::glow::Context>) {
        self.shutdown_workers();
    }

    fn update(&mut self, ctx: &egui::Context, _frame: &mut eframe::Frame) {
        if self.main_hwnd == 0 {
            let hwnd = win::tray::find_current_thread_window("Cadence");
            if hwnd != 0 {
                self.main_hwnd = hwnd;
                if let Some(tray) = &self.tray {
                    tray.set_app_hwnd(hwnd);
                }
            }
        }
        if self.pending_start_minimized {
            if self.main_hwnd != 0 && win::tray::is_window_visible(self.main_hwnd) {
                self.pending_start_minimized = false;
                win::tray::hide_window(self.main_hwnd);
            } else {
                ctx.request_repaint();
            }
        }
        self.poll_workers();
        if let Some(tray) = &self.tray {
            for cmd in tray.poll() {
                match cmd {
                    win::tray::TrayCommand::Show => {
                        win::tray::show_window(self.main_hwnd);
                        ctx.send_viewport_cmd(egui::ViewportCommand::Visible(true));
                        ctx.send_viewport_cmd(egui::ViewportCommand::Focus);
                    }
                    win::tray::TrayCommand::ToggleAuto => {
                        if self.is_admin {
                            self.auto_stabilize = !self.auto_stabilize;
                            self.sync_watcher();
                            self.save_settings();
                        }
                    }
                    win::tray::TrayCommand::StopStabilize => {
                        self.stop_stabilizing();
                        win::tray::show_window(self.main_hwnd);
                    }
                    win::tray::TrayCommand::ToggleRecord => {
                        if self.record_worker.is_some() {
                            self.stop_recording();
                        } else if self.is_admin && self.presentmon_path.is_file() {
                            self.start_recording();
                        } else {
                            self.set_banner(
                                "Cannot record: requires Admin privileges and PresentMon.exe.".into(),
                                true,
                            );
                            win::tray::show_window(self.main_hwnd);
                        }
                    }
                    win::tray::TrayCommand::Quit => {
                        self.shutdown_workers();
                        ctx.send_viewport_cmd(egui::ViewportCommand::Close);
                        return;
                    }
                }
            }
        }
        self.sync_tray_status();
        let win_visible = !self.pending_start_minimized
            && (self.main_hwnd == 0 || win::tray::is_window_visible(self.main_hwnd));
        if self.tab == Tab::Stabilize && win_visible {
            if self.live_hw_worker.is_none() {
                self.live_hw_worker = Some(LiveHwWorker::start());
            }
        } else {
            self.live_hw_worker = None;
        }
        let has_active_worker = self.apply_worker.is_some()
            || self.watcher.is_some()
            || self.record_worker.is_some()
            || self.scan_rx.is_some()
            || self.game_detect_rx.is_some()
            || self.presentmon_install_rx.is_some()
            || self.report_rx.is_some()
            || self.compare_rx.is_some()
            || self.health_rx.is_some()
            || self.trim_ram_rx.is_some();
        if has_active_worker {
            // While hidden in tray, poll at 1s instead of 250ms to avoid unnecessary OpenGL/CPU wakeups.
            let interval_ms = if win_visible { 250 } else { 1000 };
            ctx.request_repaint_after(std::time::Duration::from_millis(interval_ms));
        } else if self.live_hw_worker.is_some() {
            ctx.request_repaint_after(std::time::Duration::from_millis(1000));
        }

        let pal: Palette = apply_theme(ctx, self.theme);

        let (status_label, status_fg, status_bg) = if self.apply_worker.is_some() {
            ("Active", pal.success, pal.success_bg)
        } else if self.record_worker.is_some() {
            ("Recording", pal.danger, pal.danger_bg)
        } else {
            ("Idle", pal.text_secondary, pal.card_bg_subtle)
        };

        // Outer macOS-style rounded frame with 1px hairline border
        let outer_frame = egui::Frame::new()
            .fill(pal.window_bg)
            .stroke(Stroke::new(1.0_f32, pal.border))
            .corner_radius(CornerRadius::same(12))
            .inner_margin(Margin::same(0));

        egui::CentralPanel::default()
            .frame(outer_frame)
            .show(ctx, |ui| {
                // 1. Custom macOS Titlebar
                let tb = draw_titlebar(
                    ui,
                    ctx,
                    pal,
                    self.theme,
                    self.is_admin,
                    self.tray.is_some(),
                    status_label,
                    status_fg,
                    status_bg,
                );
                if tb.toggle_theme {
                    self.theme = match self.theme {
                        ThemeMode::Dark => ThemeMode::Light,
                        ThemeMode::Light => ThemeMode::Dark,
                    };
                    self.save_settings();
                }
                if tb.relaunch_admin {
                    self.relaunch_as_admin();
                }
                if tb.hide_to_tray {
                    if self.main_hwnd != 0 {
                        win::tray::hide_window(self.main_hwnd);
                    } else {
                        ctx.send_viewport_cmd(egui::ViewportCommand::Visible(false));
                    }
                }
                if tb.close_requested {
                    if self.minimize_to_tray && self.tray.is_some() {
                        if self.main_hwnd != 0 {
                            win::tray::hide_window(self.main_hwnd);
                        } else {
                            ctx.send_viewport_cmd(egui::ViewportCommand::Visible(false));
                        }
                    } else {
                        self.shutdown_workers();
                        ctx.send_viewport_cmd(egui::ViewportCommand::Close);
                    }
                }

                // 2. Main Content Container
                egui::Frame::new()
                    .inner_margin(Margin::symmetric(20, 14))
                    .show(ui, |ui| {
                        // macOS-style Segmented Control Navigation
                        ui.horizontal(|ui| {
                            egui::Frame::new()
                                .fill(pal.segment_bg)
                                .stroke(Stroke::new(1.0_f32, pal.border_subtle))
                                .corner_radius(CornerRadius::same(9))
                                .inner_margin(Margin::same(3))
                                .show(ui, |ui| {
                                    ui.horizontal(|ui| {
                                        ui.spacing_mut().item_spacing.x = 4.0;
                                        for (tab, label) in [
                                            (Tab::Stabilize, "Stabilize"),
                                            (Tab::Record, "Record & Diagnose"),
                                            (Tab::Compare, "Compare"),
                                        ] {
                                            let active = self.tab == tab;
                                            let fill = if active {
                                                pal.segment_active
                                            } else {
                                                Color32::TRANSPARENT
                                            };
                                            let txt_col = if active {
                                                pal.text_primary
                                            } else {
                                                pal.text_secondary
                                            };
                                            if ui
                                                .add(
                                                    egui::Button::new(
                                                        egui::RichText::new(label)
                                                            .size(12.5)
                                                            .strong()
                                                            .color(txt_col),
                                                    )
                                                    .fill(fill)
                                                    .stroke(Stroke::NONE)
                                                    .corner_radius(CornerRadius::same(7))
                                                    .min_size(Vec2::new(112.0, 26.0)),
                                                )
                                                .clicked()
                                            {
                                                if self.tab != tab && matches!(tab, Tab::Record | Tab::Compare) {
                                                    self.refresh_sessions();
                                                }
                                                self.tab = tab;
                                            }
                                        }
                                    });
                                });
                        });

                        // Status / feedback banner
                        if let Some((msg, is_err)) = self.banner.clone() {
                            ui.add_space(10.0);
                            let (fg, bg) = if is_err {
                                (pal.danger, pal.danger_bg)
                            } else {
                                (pal.success, pal.success_bg)
                            };
                            egui::Frame::new()
                                .fill(bg)
                                .stroke(Stroke::new(1.0_f32, fg))
                                .corner_radius(CornerRadius::same(8))
                                .inner_margin(Margin::symmetric(12, 7))
                                .show(ui, |ui| {
                                    ui.horizontal(|ui| {
                                        ui.label(egui::RichText::new(msg).size(12.0).color(fg));
                                        ui.with_layout(
                                            egui::Layout::right_to_left(egui::Align::Center),
                                            |ui| {
                                                if ui
                                                    .add(
                                                        egui::Button::new(
                                                            egui::RichText::new("Dismiss")
                                                                .size(11.0)
                                                                .color(fg),
                                                        )
                                                        .frame(false),
                                                    )
                                                    .clicked()
                                                {
                                                    self.banner = None;
                                                }
                                            },
                                        );
                                    });
                                });
                        }

                        ui.add_space(12.0);

                        egui::ScrollArea::vertical()
                            .auto_shrink([false, false])
                            .show(ui, |ui| match self.tab {
                                Tab::Stabilize => views::stabilize::show(ui, self, pal),
                                Tab::Record => views::record::show(ui, self, pal),
                                Tab::Compare => views::compare::show(ui, self, pal),
                            });
                    });
            });
    }
}
