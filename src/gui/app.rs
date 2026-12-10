use crate::gui::theme::{apply_theme, Palette, ThemeMode};
use crate::gui::titlebar::draw_titlebar;
use crate::gui::views;
use crate::gui::worker::{
    revert_leftovers, spawn_compare, spawn_load_report, ApplyEvent, ApplyWorker, RecordEvent, RecordWorker,
};
use eframe::egui::{self, Color32, CornerRadius, Margin, Stroke, Vec2};
use stabil::{compare, profile, record, report, session, win};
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
    pub profile_path: PathBuf,
    pub state_path: PathBuf,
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

    // Apply worker state
    pub apply_worker: Option<ApplyWorker>,
    pub demoted_count: usize,
    pub demoted_names: Vec<String>,
    pub game_running: bool,

    // Record & sessions state
    pub record_process: String,
    pub record_target_fps: String,
    pub record_worker: Option<RecordWorker>,
    pub record_state: Option<record::RecordState>,
    pub sessions: Vec<PathBuf>,
    pub selected_session: Option<PathBuf>,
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

    // Toast / Banner
    pub banner: Option<(String, bool)>,
}

impl StabilApp {
    pub fn new() -> Self {
        let exe = std::env::current_exe().unwrap_or_else(|_| PathBuf::from("Cadence.exe"));
        let exe_dir = exe.parent().unwrap_or(std::path::Path::new(".")).to_path_buf();
        let state_path = exe_dir.join("state.json");
        let sessions_root = session::default_sessions_dir(&exe);
        let presentmon_path = exe_dir.join("PresentMon.exe");

        // Locate profiles/valorant.toml either next to exe or in workspace root (two levels up from target/release)
        let profile_path = [
            exe_dir.join("profiles").join("valorant.toml"),
            exe_dir.join("..").join("..").join("profiles").join("valorant.toml"),
            PathBuf::from("profiles").join("valorant.toml"),
        ]
        .into_iter()
        .find(|p| p.is_file())
        .unwrap_or_else(|| exe_dir.join("profiles").join("valorant.toml"));
        // The user's edits live in a sibling user.toml (gitignored); valorant.toml stays the shipped default.
        let user_profile = profile_path.with_file_name(USER_PROFILE_FILE);
        let profile_path = if user_profile.is_file() { user_profile } else { profile_path };

        let power_plans = win::system::list_power_plans();

        let mut app = Self {
            theme: ThemeMode::Dark,
            tab: Tab::Stabilize,
            is_admin: win::system::is_elevated(),
            profile_path,
            state_path,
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
            record_process: "VALORANT-Win64-Shipping.exe".to_string(),
            record_target_fps: "144".to_string(),
            record_worker: None,
            record_state: None,
            sessions: Vec::new(),
            selected_session: None,
            loaded_report: None,
            report_rx: None,
            compare_a: None,
            compare_b: None,
            comparison: None,
            compare_rx: None,
            scanned_apps: Vec::new(),
            show_scan_panel: false,
            scan_rx: None,
            banner: None,
        };

        app.load_profile_from_disk();
        app.refresh_sessions();
        app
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

        // Never overwrite the shipped default profile; always save to user.toml next to it.
        let target = self.profile_path.with_file_name(USER_PROFILE_FILE);
        if let Some(parent) = target.parent() {
            let _ = std::fs::create_dir_all(parent);
        }
        match std::fs::write(&target, out) {
            Ok(_) => {
                self.profile_path = target;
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
        if win::system::relaunch_as_admin() {
            std::process::exit(0);
        } else {
            self.set_banner("Elevation cancelled or failed.".into(), true);
        }
    }

    pub fn start_stabilizing(&mut self) {
        let prof = profile::Profile {
            game: self.game_exe.trim().to_string(),
            demote: self.demote_list.clone(),
            power_plan: self.selected_power_plan.clone(),
            timer_resolution_ms: self.timer_resolution_ms,
            reapply_interval_s: self.reapply_interval_s.max(1),
        };
        self.demoted_count = 0;
        self.demoted_names.clear();
        self.game_running = false;
        self.banner = None;
        self.apply_worker = Some(ApplyWorker::start(prof, self.state_path.clone()));
    }

    pub fn stop_stabilizing(&mut self) {
        if let Some(mut w) = self.apply_worker.take() {
            let events = w.stop_and_wait();
            self.handle_apply_events(events);
        }
        self.demoted_count = 0;
        self.demoted_names.clear();
        self.game_running = false;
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
        self.banner = None;
        self.record_state = Some(record::RecordState::WaitingForTarget);
        self.record_worker = Some(RecordWorker::start(
            self.record_process.trim().to_string(),
            target_fps,
            self.sessions_root.clone(),
            self.presentmon_path.clone(),
        ));
    }

    pub fn stop_recording(&mut self) {
        if let Some(w) = &self.record_worker {
            w.stop();
        }
    }

    pub fn refresh_sessions(&mut self) {
        let mut dirs = Vec::new();
        if let Ok(rd) = std::fs::read_dir(&self.sessions_root) {
            for entry in rd.flatten() {
                let p = entry.path();
                if p.is_dir() && p.join("meta.json").is_file() {
                    dirs.push(p);
                }
            }
        }
        dirs.sort();
        dirs.reverse();
        self.sessions = dirs;
        if self.selected_session.is_none() {
            if let Some(first) = self.sessions.first().cloned() {
                self.load_session_report(first);
            }
        }
    }

    pub fn load_session_report(&mut self, dir: PathBuf) {
        self.selected_session = Some(dir.clone());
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

        if let Some(rx) = &self.report_rx {
            match rx.try_recv() {
                Ok((dir, Ok(data))) => {
                    self.report_rx = None;
                    if self.selected_session.as_ref() == Some(&dir) {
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
        if let Some(mut w) = self.apply_worker.take() {
            let _ = w.stop_and_wait();
        }
        if let Some(mut w) = self.record_worker.take() {
            let _ = w.stop_and_wait();
        }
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
        self.poll_workers();
        if self.apply_worker.is_some()
            || self.record_worker.is_some()
            || self.scan_rx.is_some()
            || self.report_rx.is_some()
            || self.compare_rx.is_some()
        {
            ctx.request_repaint_after(std::time::Duration::from_millis(250));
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
                    status_label,
                    status_fg,
                    status_bg,
                );
                if tb.toggle_theme {
                    self.theme = match self.theme {
                        ThemeMode::Dark => ThemeMode::Light,
                        ThemeMode::Light => ThemeMode::Dark,
                    };
                }
                if tb.relaunch_admin {
                    self.relaunch_as_admin();
                }
                if tb.close_requested {
                    self.shutdown_workers();
                    ctx.send_viewport_cmd(egui::ViewportCommand::Close);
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
