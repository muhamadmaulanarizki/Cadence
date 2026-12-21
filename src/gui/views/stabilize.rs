use crate::gui::app::StabilApp;
use crate::gui::theme::{card_frame, pill_badge, Palette};
use eframe::egui::{self, Color32, CornerRadius, Stroke, Vec2};

pub fn show(ui: &mut egui::Ui, app: &mut StabilApp, pal: Palette) {
    let is_running = app.apply_worker.is_some();

    // 1. Hero Status & Action Card
    card_frame(pal).show(ui, |ui| {
        let total_w = ui.available_width();
        let right_reserved = if is_running { 156.0 } else { 276.0 };
        let left_w = (total_w - right_reserved).max(220.0);

        ui.horizontal(|ui| {
            ui.allocate_ui_with_layout(
                Vec2::new(left_w, 0.0),
                egui::Layout::top_down(egui::Align::LEFT),
                |ui| {
                    ui.horizontal_wrapped(|ui| {
                        let heading = if is_running {
                            "Frame-Time Stabilization Active"
                        } else {
                            "Ready to Stabilize"
                        };
                        ui.label(
                            egui::RichText::new(heading)
                                .size(16.0)
                                .strong()
                                .color(pal.text_primary),
                        );
                        if is_running {
                            if app.game_running {
                                pill_badge(ui, "Game Running", pal.success, pal.success_bg);
                            } else {
                                pill_badge(ui, "Waiting for Game", pal.warning, pal.warning_bg);
                            }
                        }
                    });
                    ui.add_space(3.0);
                    let sub = if is_running {
                        format!(
                            "Protecting {} — {} background process(es) in Efficiency Mode.",
                            app.game_exe, app.demoted_count
                        )
                    } else {
                        "Moves background apps to Efficiency Mode (EcoQoS) and switches Power Plan while gaming."
                            .to_string()
                    };
                    ui.add(
                        egui::Label::new(
                            egui::RichText::new(sub).size(12.5).color(pal.text_secondary),
                        )
                        .wrap(),
                    );
                },
            );

            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                let btn_text = if is_running {
                    "Stop & Revert"
                } else {
                    "Start Stabilizing"
                };
                let btn_fill = if is_running { pal.danger } else { pal.accent };
                let btn = egui::Button::new(
                    egui::RichText::new(btn_text)
                        .size(13.0)
                        .strong()
                        .color(Color32::WHITE),
                )
                .fill(btn_fill)
                .stroke(Stroke::NONE)
                .corner_radius(CornerRadius::same(8))
                .min_size(Vec2::new(136.0, 34.0));

                if ui.add_enabled(app.is_admin || is_running, btn).clicked() {
                    if is_running {
                        app.stop_stabilizing();
                    } else {
                        app.start_stabilizing();
                    }
                }

                if !is_running
                    && ui
                        .add_enabled(
                            app.is_admin,
                            egui::Button::new(egui::RichText::new("Revert Leftovers").size(12.0))
                                .corner_radius(CornerRadius::same(8))
                                .min_size(Vec2::new(118.0, 34.0)),
                        )
                        .on_hover_text("Restore any leftover priority or power plan changes from a previous crash")
                        .clicked()
                {
                    app.revert_leftovers();
                }
            });
        });

        if !app.is_admin {
            ui.add_space(10.0);
            egui::Frame::new()
                .fill(pal.warning_bg)
                .stroke(Stroke::new(1.0_f32, pal.warning))
                .corner_radius(CornerRadius::same(8))
                .inner_margin(egui::Margin::symmetric(12, 8))
                .show(ui, |ui| {
                    let warn_w = (ui.available_width() - 140.0).max(200.0);
                    ui.horizontal(|ui| {
                        ui.allocate_ui_with_layout(
                            Vec2::new(warn_w, 0.0),
                            egui::Layout::top_down(egui::Align::LEFT),
                            |ui| {
                                ui.add(
                                    egui::Label::new(
                                        egui::RichText::new(
                                            "Administrator privileges are required to adjust process priorities and Windows power plans.",
                                        )
                                        .size(12.0)
                                        .color(pal.warning),
                                    )
                                    .wrap(),
                                );
                            },
                        );
                        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                            if ui
                                .add(
                                    egui::Button::new(egui::RichText::new("Relaunch as Admin").size(11.5))
                                        .corner_radius(CornerRadius::same(6))
                                        .min_size(Vec2::new(124.0, 26.0)),
                                )
                                .clicked()
                            {
                                app.relaunch_as_admin();
                            }
                        });
                    });
                });
        }

        if is_running && !app.demoted_names.is_empty() {
            ui.add_space(10.0);
            ui.horizontal_wrapped(|ui| {
                ui.label(
                    egui::RichText::new("Active EcoQoS + Low I/O:")
                        .size(11.5)
                        .color(pal.text_muted),
                );
                for name in &app.demoted_names {
                    pill_badge(ui, name, pal.success, pal.success_bg);
                }
            });
        }

        ui.add_space(8.0);
        ui.separator();
        ui.add_space(6.0);
        ui.horizontal_wrapped(|ui| {
            let mut auto = app.auto_stabilize;
            if ui
                .add_enabled(
                    app.is_admin,
                    egui::Checkbox::new(&mut auto, "Auto-Stabilize (watches all profiles, auto-reverts on exit)"),
                )
                .changed()
            {
                app.auto_stabilize = auto;
                app.sync_watcher();
                app.save_settings();
            }
            if app.tray.is_some() && ui.checkbox(&mut app.minimize_to_tray, "Minimize to tray on close").changed() {
                app.save_settings();
            }
            let can_auto_rec = app.is_admin && app.presentmon_path.is_file();
            if ui
                .add_enabled(
                    can_auto_rec,
                    egui::Checkbox::new(&mut app.auto_record, "Auto-record FPS on game launch"),
                )
                .on_hover_text(
                    "Automatically records a timed FPS + telemetry session into sessions\\ whenever stabilizing detects the game (or press Ctrl+Shift+R anytime)",
                )
                .changed()
            {
                app.save_settings();
            }
            if app.auto_record {
                let delay_lbl = match app.auto_record_delay_secs {
                    0 => "Delay: 0s".to_string(),
                    s => format!("Delay: {s}s"),
                };
                egui::ComboBox::from_id_salt("auto_record_delay_picker")
                    .selected_text(delay_lbl)
                    .width(92.0)
                    .show_ui(ui, |ui| {
                        for secs in [0_u64, 30, 45, 60] {
                            let lbl = if secs == 0 { "0s (instant)".to_string() } else { format!("{secs}s (skip menu)") };
                            if ui.selectable_value(&mut app.auto_record_delay_secs, secs, lbl).clicked() {
                                app.save_settings();
                            }
                        }
                    });
            }
            let mut startup = app.start_with_windows;
            if ui
                .add_enabled(
                    app.is_admin,
                    egui::Checkbox::new(&mut startup, "Start with Windows (minimized)"),
                )
                .on_hover_text("Registers an elevated Task Scheduler entry to launch Cadence in the tray at logon")
                .changed()
            {
                app.toggle_autostart(startup);
            }
            if app.watcher.is_some() && !is_running {
                pill_badge(ui, "Watching profiles…", pal.accent, pal.card_bg_subtle);
            }
        });
    });

    ui.add_space(10.0);

    // Pre-Flight Gaming Health & Live Hardware Card
    card_frame(pal).show(ui, |ui| {
        ui.horizontal(|ui| {
            ui.label(
                egui::RichText::new("Pre-Flight Health & Live Hardware")
                    .size(13.5)
                    .strong()
                    .color(pal.text_primary),
            );
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                let checking = app.health_rx.is_some();
                if ui
                    .add_enabled(
                        !checking,
                        egui::Button::new(egui::RichText::new(if checking { "Checking…" } else { "Refresh" }).size(11.5))
                            .corner_radius(CornerRadius::same(6)),
                    )
                    .clicked()
                {
                    app.refresh_health();
                }
                let trimming = app.trim_ram_rx.is_some();
                if ui
                    .add_enabled(
                        !trimming && app.is_admin,
                        egui::Button::new(egui::RichText::new(if trimming { "Trimming…" } else { "Trim Background RAM" }).size(11.5))
                            .corner_radius(CornerRadius::same(6)),
                    )
                    .on_hover_text("Safely trims unused RAM working sets from apps in your Demote List (game & system never touched)")
                    .clicked()
                {
                    app.start_trim_ram();
                }
            });
        });
        ui.add_space(6.0);
        if let Some(h) = &app.health {
            let mut enable_gm = false;
            ui.horizontal_wrapped(|ui| {
                match h.ac_online {
                    Some(true) => pill_badge(ui, "AC Power: Plugged In", pal.success, pal.success_bg),
                    Some(false) => pill_badge(ui, "On Battery (Plug in charger!)", pal.danger, pal.danger_bg),
                    None => pill_badge(ui, "AC Power: Unknown", pal.text_secondary, pal.card_bg_subtle),
                }
                let ram_low = h.ram_avail_mb < 3072;
                pill_badge(
                    ui,
                    &format!("Free RAM: {} MB / {} MB", h.ram_avail_mb, h.ram_total_mb),
                    if ram_low { pal.warning } else { pal.text_secondary },
                    if ram_low { pal.warning_bg } else { pal.card_bg_subtle },
                );
                match h.game_mode_enabled {
                    Some(false) => {
                        pill_badge(ui, "Game Mode: Off", pal.warning, pal.warning_bg);
                        if ui
                            .add(
                                egui::Button::new(egui::RichText::new("Enable Game Mode").size(11.0))
                                    .corner_radius(CornerRadius::same(6)),
                            )
                            .clicked()
                        {
                            enable_gm = true;
                        }
                    }
                    _ => pill_badge(ui, "Game Mode: On", pal.success, pal.success_bg),
                }
                pill_badge(
                    ui,
                    &format!("Plan: {}", h.active_plan_name),
                    pal.text_secondary,
                    pal.card_bg_subtle,
                );
            });
            if enable_gm {
                app.enable_game_mode();
            }
        } else {
            ui.label(egui::RichText::new("Checking system health…").size(12.0).color(pal.text_muted));
        }
        if let Some(lw) = &app.live_hw {
            ui.add_space(6.0);
            ui.horizontal_wrapped(|ui| {
                if lw.cpu_p_mhz > 0 {
                    pill_badge(
                        ui,
                        &format!("CPU P-Core: {} MHz", lw.cpu_p_mhz),
                        pal.accent,
                        pal.card_bg_subtle,
                    );
                }
                if let Some(t) = lw.gpu_temp_c {
                    let temp_hot = t >= 85;
                    let gpu_lbl = match (lw.gpu_util_pct, lw.gpu_power_w) {
                        (Some(u), Some(w)) => format!("GPU: {u}% • {t}°C • {w:.0}W"),
                        (None, Some(w)) => format!("GPU: {t}°C • {w:.0}W"),
                        (Some(u), None) => format!("GPU: {u}% • {t}°C"),
                        (None, None) => format!("GPU: {t}°C"),
                    };
                    pill_badge(
                        ui,
                        &gpu_lbl,
                        if temp_hot { pal.danger } else { pal.text_secondary },
                        if temp_hot { pal.danger_bg } else { pal.card_bg_subtle },
                    );
                }
                if lw.ram_total_mb > 0 {
                    let pct = (lw.ram_used_mb as f64 / lw.ram_total_mb as f64) * 100.0;
                    pill_badge(
                        ui,
                        &format!("RAM Used: {:.1} / {:.1} GB ({pct:.0}%)", lw.ram_used_mb as f64 / 1024.0, lw.ram_total_mb as f64 / 1024.0),
                        pal.text_secondary,
                        pal.card_bg_subtle,
                    );
                }
            });
        }
    });

    ui.add_space(10.0);

    // 2. Profile Configuration Card
    card_frame(pal).show(ui, |ui| {
        ui.horizontal_wrapped(|ui| {
            ui.label(
                egui::RichText::new("Profile Settings")
                    .size(14.0)
                    .strong()
                    .color(pal.text_primary),
            );
            let current_profile_name = app
                .profile_path
                .file_name()
                .and_then(|n| n.to_str())
                .unwrap_or("valorant.toml")
                .to_string();
            let mut switch_to = None;
            ui.add_enabled_ui(!is_running, |ui| {
                egui::ComboBox::from_id_salt("profile_picker")
                    .selected_text(&current_profile_name)
                    .width(150.0)
                    .show_ui(ui, |ui| {
                        for p in &app.available_profiles {
                            let lbl = p.file_name().and_then(|n| n.to_str()).unwrap_or("profile.toml");
                            let selected = app.profile_path == *p;
                            if ui.selectable_label(selected, lbl).clicked() {
                                switch_to = Some(p.clone());
                            }
                        }
                    });
            });
            if let Some(p) = switch_to {
                app.switch_profile(p);
            }

            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                if ui
                    .add_enabled(
                        !is_running,
                        egui::Button::new(egui::RichText::new("Save Profile").size(12.0))
                            .corner_radius(CornerRadius::same(7)),
                    )
                    .clicked()
                {
                    app.save_profile();
                }
                if ui
                    .add_enabled(
                        !is_running,
                        egui::Button::new(egui::RichText::new("+ New").size(11.5))
                            .corner_radius(CornerRadius::same(7)),
                    )
                    .clicked()
                {
                    let name = app.new_profile_input.clone();
                    app.create_profile(&name);
                }
                ui.add_enabled(
                    !is_running,
                    egui::TextEdit::singleline(&mut app.new_profile_input)
                        .desired_width(96.0)
                        .hint_text("new profile"),
                );
            });
        });

        ui.add_space(8.0);
        ui.separator();
        ui.add_space(8.0);

        // Game process & Power plan row
        egui::Grid::new("profile_grid")
            .num_columns(2)
            .spacing([18.0, 10.0])
            .show(ui, |ui| {
                ui.label(egui::RichText::new("Protected Game").size(12.5).color(pal.text_secondary));
                ui.horizontal_wrapped(|ui| {
                    ui.add_enabled(
                        !is_running,
                        egui::TextEdit::singleline(&mut app.game_exe)
                            .desired_width(210.0)
                            .hint_text("VALORANT-Win64-Shipping.exe"),
                    );
                    let detecting = app.game_detect_rx.is_some();
                    if ui
                        .add_enabled(
                            !is_running && !detecting,
                            egui::Button::new(
                                egui::RichText::new(if detecting { "Detecting…" } else { "Detect Game" }).size(11.5),
                            )
                            .corner_radius(CornerRadius::same(7)),
                        )
                        .on_hover_text("Scan Steam, Epic, Riot, Xbox, GOG, Registry, and running games")
                        .clicked()
                    {
                        app.start_game_detect();
                    }
                    pill_badge(ui, "Game & Anti-Cheat Never Touched", pal.success, pal.success_bg);
                });
                ui.end_row();

                ui.label(egui::RichText::new("Power Plan").size(12.5).color(pal.text_secondary));
                ui.add_enabled_ui(!is_running, |ui| {
                    let selected_label = match &app.selected_power_plan {
                        None => "Keep Current Plan".to_string(),
                        Some(guid) => app
                            .power_plans
                            .iter()
                            .find(|(g, _, _)| g.eq_ignore_ascii_case(guid))
                            .map(|(_, name, _)| name.clone())
                            .unwrap_or_else(|| guid.clone()),
                    };
                    egui::ComboBox::from_id_salt("power_plan_combo")
                        .selected_text(selected_label)
                        .width(260.0)
                        .show_ui(ui, |ui| {
                            ui.selectable_value(&mut app.selected_power_plan, None, "Keep Current Plan");
                            for (guid, name, active) in &app.power_plans {
                                let label = if *active {
                                    format!("{name} (Active)")
                                } else {
                                    name.clone()
                                };
                                ui.selectable_value(
                                    &mut app.selected_power_plan,
                                    Some(guid.clone()),
                                    label,
                                );
                            }
                        });
                });
                ui.end_row();

                ui.label(egui::RichText::new("Reapply Interval").size(12.5).color(pal.text_secondary));
                ui.horizontal_wrapped(|ui| {
                    ui.add_enabled(
                        !is_running,
                        egui::DragValue::new(&mut app.reapply_interval_s)
                            .range(1..=60)
                            .suffix(" s"),
                    );
                    if let Some(ms) = app.timer_resolution_ms {
                        pill_badge(
                            ui,
                            &format!("Timer: {ms:.2} ms"),
                            pal.accent,
                            pal.card_bg_subtle,
                        );
                    }
                });
                ui.end_row();
            });

        if app.show_game_detect_panel {
            ui.add_space(8.0);
            egui::Frame::new()
                .fill(pal.card_bg_subtle)
                .stroke(Stroke::new(1.0_f32, pal.border))
                .corner_radius(CornerRadius::same(8))
                .inner_margin(egui::Margin::symmetric(12, 10))
                .show(ui, |ui| {
                    ui.horizontal(|ui| {
                        ui.label(
                            egui::RichText::new("Detected Games")
                                .size(12.5)
                                .strong()
                                .color(pal.text_primary),
                        );
                        ui.add(
                            egui::TextEdit::singleline(&mut app.game_filter_input)
                                .desired_width(150.0)
                                .hint_text("Filter games…"),
                        );
                        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                            if ui
                                .add(egui::Button::new(egui::RichText::new("Close").size(11.5)).corner_radius(CornerRadius::same(6)))
                                .clicked()
                            {
                                app.show_game_detect_panel = false;
                            }
                            let detecting = app.game_detect_rx.is_some();
                            if ui
                                .add_enabled(
                                    !detecting,
                                    egui::Button::new(egui::RichText::new("Rescan").size(11.5))
                                        .corner_radius(CornerRadius::same(6)),
                                )
                                .clicked()
                            {
                                app.start_game_detect();
                            }
                            if !is_running
                                && !app.detected_games.is_empty()
                                && ui
                                    .add(
                                        egui::Button::new(egui::RichText::new("+ Profiles for All").size(11.5))
                                            .corner_radius(CornerRadius::same(6)),
                                    )
                                    .on_hover_text("Create .toml profiles for all detected games so Auto-Stabilize recognizes them automatically")
                                    .clicked()
                            {
                                app.create_profiles_for_all_detected();
                            }
                        });
                    });

                    ui.add_space(6.0);
                    if app.game_detect_rx.is_some() {
                        ui.horizontal(|ui| {
                            ui.spinner();
                            ui.label(
                                egui::RichText::new("Scanning installed launchers & running games…")
                                    .size(12.0)
                                    .color(pal.text_secondary),
                            );
                        });
                    } else if app.detected_games.is_empty() {
                        ui.label(
                            egui::RichText::new("No games detected automatically. Try launching the game first or enter its .exe manually.")
                                .size(12.0)
                                .color(pal.text_muted),
                        );
                    } else {
                        let filter = app.game_filter_input.trim().to_ascii_lowercase();
                        let mut chosen: Option<(String, String, bool)> = None;
                        egui::ScrollArea::vertical()
                            .id_salt("detected_games_scroll")
                            .max_height(190.0)
                            .show(ui, |ui| {
                                ui.spacing_mut().item_spacing.y = 5.0;
                                for g in &app.detected_games {
                                    if !filter.is_empty()
                                        && !g.display_name.to_ascii_lowercase().contains(&filter)
                                        && !g.exe_name.to_ascii_lowercase().contains(&filter)
                                    {
                                        continue;
                                    }
                                    ui.horizontal(|ui| {
                                        ui.label(
                                            egui::RichText::new(&g.display_name)
                                                .size(12.0)
                                                .strong()
                                                .color(pal.text_primary),
                                        );
                                        ui.label(
                                            egui::RichText::new(format!("({})", g.exe_name))
                                                .size(11.0)
                                                .color(pal.text_muted),
                                        );
                                        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                                            ui.add_enabled_ui(!is_running, |ui| {
                                                if ui
                                                    .add(
                                                        egui::Button::new(egui::RichText::new("+ Profile").size(11.0))
                                                            .corner_radius(CornerRadius::same(6)),
                                                    )
                                                    .on_hover_text("Create a dedicated .toml profile for this game")
                                                    .clicked()
                                                {
                                                    chosen = Some((g.display_name.clone(), g.exe_name.clone(), true));
                                                }
                                                if ui
                                                    .add(
                                                        egui::Button::new(egui::RichText::new("Select").size(11.0))
                                                            .corner_radius(CornerRadius::same(6)),
                                                    )
                                                    .clicked()
                                                {
                                                    chosen = Some((g.display_name.clone(), g.exe_name.clone(), false));
                                                }
                                            });
                                            if g.is_running {
                                                pill_badge(ui, "Running", pal.success, pal.success_bg);
                                            }
                                            if g.source != stabil::game_detect::GameSource::Running {
                                                pill_badge(
                                                    ui,
                                                    g.source.label(),
                                                    pal.text_secondary,
                                                    pal.card_bg,
                                                );
                                            }
                                        });
                                    });
                                }
                            });
                        if let Some((dname, exe, mk_prof)) = chosen {
                            app.select_detected_game(&dname, &exe, mk_prof);
                        }
                    }
                    if app.game_detect_rx.is_none() {
                        ui.add_space(6.0);
                        ui.horizontal(|ui| {
                            ui.label(egui::RichText::new("Custom Folder:").size(11.5).color(pal.text_secondary));
                            ui.add(
                                egui::TextEdit::singleline(&mut app.custom_game_dir)
                                    .desired_width(210.0)
                                    .hint_text(r"e.g. D:\Games"),
                            );
                            if ui
                                .add(
                                    egui::Button::new(egui::RichText::new("Scan Folder").size(11.5))
                                        .corner_radius(CornerRadius::same(6)),
                                )
                                .clicked()
                            {
                                app.start_custom_folder_scan();
                            }
                        });
                    }
                });
        }

        ui.add_space(12.0);
        let is_scanning = app.scan_rx.is_some();
        ui.horizontal(|ui| {
            ui.label(
                egui::RichText::new("Background Apps to Demote (Efficiency Mode / EcoQoS)")
                    .size(12.5)
                    .color(pal.text_secondary),
            );
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                let scan_label = if is_scanning { "Scanning…" } else { "Auto Scan" };
                if ui
                    .add_enabled(
                        !is_running && !is_scanning,
                        egui::Button::new(egui::RichText::new(scan_label).size(11.5))
                            .corner_radius(CornerRadius::same(7)),
                    )
                    .clicked()
                {
                    app.start_auto_scan();
                }
                if ui
                    .add_enabled(
                        !is_running,
                        egui::Button::new(egui::RichText::new("+ Common Hogs").size(11.5))
                            .corner_radius(CornerRadius::same(7)),
                    )
                    .on_hover_text("Add common launchers, browsers, and updaters (Steam, Epic, Battle.net, OneDrive, Discord, Chrome, Edge)")
                    .clicked()
                {
                    app.add_common_hogs();
                }
            });
        });
        ui.add_space(4.0);

        let mut remove_idx: Option<usize> = None;
        let max_row_w = (ui.available_width() - 8.0).max(320.0);
        let mut rows: Vec<Vec<(usize, String)>> = vec![Vec::new()];
        let mut cur_w = 0.0_f32;
        for (idx, proc_name) in app.demote_list.iter().enumerate() {
            // Conservative pill width estimate (text + padding + remove button + spacing)
            let est_w = (proc_name.len() as f32) * 7.2 + if is_running { 28.0 } else { 46.0 };
            if !rows.last().unwrap().is_empty() && cur_w + est_w > max_row_w {
                rows.push(Vec::new());
                cur_w = 0.0;
            }
            cur_w += est_w + 8.0;
            rows.last_mut().unwrap().push((idx, proc_name.clone()));
        }

        ui.vertical(|ui| {
            ui.spacing_mut().item_spacing.y = 6.0;
            for row in rows {
                ui.horizontal(|ui| {
                    ui.spacing_mut().item_spacing.x = 6.0;
                    for (idx, proc_name) in row {
                        egui::Frame::new()
                            .fill(pal.card_bg_subtle)
                            .stroke(Stroke::new(1.0_f32, pal.border))
                            .corner_radius(CornerRadius::same(14))
                            .inner_margin(egui::Margin::symmetric(10, 4))
                            .show(ui, |ui| {
                                ui.horizontal(|ui| {
                                    ui.spacing_mut().item_spacing.x = 6.0;
                                    ui.label(
                                        egui::RichText::new(&proc_name)
                                            .size(12.0)
                                            .color(pal.text_primary),
                                    );
                                    if !is_running
                                        && ui
                                            .add(
                                                egui::Button::new(
                                                    egui::RichText::new("x")
                                                        .size(11.0)
                                                        .color(pal.text_muted),
                                                )
                                                .frame(false),
                                            )
                                            .clicked()
                                    {
                                        remove_idx = Some(idx);
                                    }
                                });
                            });
                    }
                });
            }
        });
        if let Some(i) = remove_idx {
            app.demote_list.remove(i);
        }

        if app.show_scan_panel {
            ui.add_space(8.0);
            egui::Frame::new()
                .fill(pal.card_bg_subtle)
                .stroke(Stroke::new(1.0_f32, pal.border))
                .corner_radius(CornerRadius::same(8))
                .inner_margin(egui::Margin::symmetric(12, 10))
                .show(ui, |ui| {
                    ui.horizontal(|ui| {
                        ui.label(
                            egui::RichText::new("Detected Background Apps")
                                .size(12.5)
                                .strong()
                                .color(pal.text_primary),
                        );
                        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                            if ui
                                .add(
                                    egui::Button::new(egui::RichText::new("Close").size(11.5))
                                        .corner_radius(CornerRadius::same(6)),
                                )
                                .clicked()
                            {
                                app.show_scan_panel = false;
                                app.scanned_apps.clear();
                            }
                        });
                    });

                    ui.add_space(6.0);

                    if is_scanning {
                        ui.horizontal(|ui| {
                            ui.spinner();
                            ui.label(
                                egui::RichText::new("Scanning running apps…")
                                    .size(12.0)
                                    .color(pal.text_secondary),
                            );
                        });
                    } else if app.scanned_apps.is_empty() {
                        ui.label(
                            egui::RichText::new("No heavy background apps detected right now.")
                                .size(12.0)
                                .color(pal.text_muted),
                        );
                    } else {
                        let mut add_name: Option<String> = None;
                        ui.vertical(|ui| {
                            ui.spacing_mut().item_spacing.y = 5.0;
                            for cand in &app.scanned_apps {
                                let label = if cand.instances > 1 {
                                    format!("{} ({})", cand.name, cand.instances)
                                } else {
                                    cand.name.clone()
                                };
                                ui.horizontal(|ui| {
                                    ui.label(
                                        egui::RichText::new(label)
                                            .size(12.0)
                                            .color(pal.text_primary),
                                    );
                                    ui.with_layout(
                                        egui::Layout::right_to_left(egui::Align::Center),
                                        |ui| {
                                            ui.add_enabled_ui(!is_running, |ui| {
                                                if ui
                                                    .add(
                                                        egui::Button::new(
                                                            egui::RichText::new("+ Add").size(11.5),
                                                        )
                                                        .corner_radius(CornerRadius::same(6)),
                                                    )
                                                    .clicked()
                                                {
                                                    add_name = Some(cand.name.clone());
                                                }
                                            });
                                            pill_badge(
                                                ui,
                                                &format!("{} MB", cand.ram_mb),
                                                pal.text_secondary,
                                                pal.card_bg,
                                            );
                                            pill_badge(
                                                ui,
                                                &format!("{:.1}% CPU", cand.cpu_pct),
                                                pal.accent,
                                                pal.card_bg,
                                            );
                                        },
                                    );
                                });
                            }
                        });
                        if let Some(name) = add_name {
                            app.try_add_demote(&name);
                        }
                    }

                    ui.add_space(6.0);
                    ui.label(
                        egui::RichText::new(
                            "Tip: recording or voice apps (OBS, Discord) may stutter when demoted.",
                        )
                        .size(11.0)
                        .color(pal.text_muted),
                    );
                });
        }

        ui.add_space(8.0);
        ui.add_enabled_ui(!is_running, |ui| {
            ui.horizontal(|ui| {
                let resp = ui.add(
                    egui::TextEdit::singleline(&mut app.new_demote_input)
                        .desired_width(210.0)
                        .hint_text("e.g. obs64.exe"),
                );
                let add_clicked = ui
                    .add(
                        egui::Button::new(egui::RichText::new("+ Add Process").size(12.0))
                            .corner_radius(CornerRadius::same(7)),
                    )
                    .clicked();
                let enter_pressed = resp.lost_focus() && ui.input(|i| i.key_pressed(egui::Key::Enter));
                if add_clicked || enter_pressed {
                    let input = app.new_demote_input.clone();
                    if app.try_add_demote(&input) {
                        app.new_demote_input.clear();
                    }
                }
            });
        });
    });

    if !app.activity_lines.is_empty() {
        ui.add_space(10.0);
        card_frame(pal).show(ui, |ui| {
            ui.horizontal(|ui| {
                ui.label(
                    egui::RichText::new("Recent Activity (stabilize.log)")
                        .size(13.0)
                        .strong()
                        .color(pal.text_primary),
                );
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    if ui
                        .add(egui::Button::new(egui::RichText::new("Refresh").size(11.0)).corner_radius(CornerRadius::same(6)))
                        .clicked()
                    {
                        app.refresh_activity_log();
                    }
                });
            });
            ui.add_space(6.0);
            for line in &app.activity_lines {
                ui.label(egui::RichText::new(line).size(11.0).monospace().color(pal.text_secondary));
            }
        });
    }
}
