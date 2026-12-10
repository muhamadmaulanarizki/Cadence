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
                    egui::RichText::new("Active EcoQoS:")
                        .size(11.5)
                        .color(pal.text_muted),
                );
                for name in &app.demoted_names {
                    pill_badge(ui, name, pal.success, pal.success_bg);
                }
            });
        }
    });

    ui.add_space(10.0);

    // 2. Profile Configuration Card
    card_frame(pal).show(ui, |ui| {
        ui.horizontal(|ui| {
            ui.label(
                egui::RichText::new("Profile Settings")
                    .size(14.0)
                    .strong()
                    .color(pal.text_primary),
            );
            ui.label(
                egui::RichText::new(format!("({})", app.profile_path.file_name().and_then(|n| n.to_str()).unwrap_or("valorant.toml")))
                    .size(12.0)
                    .color(pal.text_muted),
            );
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
                            .desired_width(230.0)
                            .hint_text("VALORANT-Win64-Shipping.exe"),
                    );
                    pill_badge(ui, "Game & Vanguard Never Touched", pal.success, pal.success_bg);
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
}
