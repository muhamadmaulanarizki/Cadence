use crate::gui::app::StabilApp;
use crate::gui::theme::{card_frame, pill_badge, Palette};
use eframe::egui::{self, Color32, CornerRadius, Stroke, Vec2};
use stabil::win::presentmon::RELEASES_URL;

pub fn show(ui: &mut egui::Ui, app: &mut StabilApp, pal: Palette) {
    let is_recording = app.record_worker.is_some();
    let pm_exists = app.presentmon_path.is_file();

    // 1. Recorder Control Card
    card_frame(pal).show(ui, |ui| {
        let left_w = (ui.available_width() - 160.0).max(220.0);
        ui.horizontal(|ui| {
            ui.allocate_ui_with_layout(
                Vec2::new(left_w, 0.0),
                egui::Layout::top_down(egui::Align::LEFT),
                |ui| {
                    ui.label(
                        egui::RichText::new("Frame-Time Recorder")
                            .size(15.0)
                            .strong()
                            .color(pal.text_primary),
                    );
                    ui.add_space(2.0);
                    ui.add(
                        egui::Label::new(
                            egui::RichText::new(
                                "Captures PresentMon frame times + CPU/GPU telemetry to diagnose stutter causes.",
                            )
                            .size(12.0)
                            .color(pal.text_secondary),
                        )
                        .wrap(),
                    );
                },
            );
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                let btn_label = if is_recording {
                    let secs = app
                        .record_worker
                        .as_ref()
                        .map(|w| w.elapsed_secs())
                        .unwrap_or(0);
                    format!("Stop ({:02}:{:02})", secs / 60, secs % 60)
                } else {
                    "Start Recording".to_string()
                };
                let fill = if is_recording { pal.danger } else { pal.accent };
                let can_start = app.is_admin && pm_exists;
                if ui
                    .add_enabled(
                        is_recording || can_start,
                        egui::Button::new(
                            egui::RichText::new(btn_label)
                                .size(13.0)
                                .strong()
                                .color(Color32::WHITE),
                        )
                        .fill(fill)
                        .stroke(Stroke::NONE)
                        .corner_radius(CornerRadius::same(8))
                        .min_size(Vec2::new(136.0, 34.0)),
                    )
                    .clicked()
                {
                    if is_recording {
                        app.stop_recording();
                    } else {
                        app.start_recording();
                    }
                }
            });
        });

        ui.add_space(10.0);
        ui.separator();
        ui.add_space(8.0);

        ui.horizontal_wrapped(|ui| {
            ui.label(egui::RichText::new("Process:").size(12.5).color(pal.text_secondary));
            ui.add_enabled(
                !is_recording,
                egui::TextEdit::singleline(&mut app.record_process).desired_width(210.0),
            );
            ui.add_space(8.0);
            ui.label(egui::RichText::new("Target FPS:").size(12.5).color(pal.text_secondary));
            ui.add_enabled(
                !is_recording,
                egui::TextEdit::singleline(&mut app.record_target_fps).desired_width(56.0),
            );
            ui.add_space(8.0);
            if pm_exists {
                pill_badge(ui, "PresentMon Ready", pal.success, pal.success_bg);
            } else {
                pill_badge(ui, "PresentMon Missing", pal.warning, pal.warning_bg);
                if ui
                    .add(
                        egui::Button::new(egui::RichText::new("Download").size(11.5))
                            .corner_radius(CornerRadius::same(6)),
                    )
                    .on_hover_text("Download PresentMon console exe and rename to PresentMon.exe next to Cadence.exe")
                    .clicked()
                {
                    stabil::win::system::open_path_or_url(RELEASES_URL);
                }
            }
        });
    });

    ui.add_space(10.0);

    // 2. Sessions List & Diagnostics Card
    card_frame(pal).show(ui, |ui| {
        ui.horizontal(|ui| {
            ui.label(
                egui::RichText::new("Recorded Sessions")
                    .size(14.0)
                    .strong()
                    .color(pal.text_primary),
            );
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                if ui
                    .add(
                        egui::Button::new(egui::RichText::new("Refresh").size(11.5))
                            .corner_radius(CornerRadius::same(6)),
                    )
                    .clicked()
                {
                    app.refresh_sessions();
                }
            });
        });

        ui.add_space(8.0);

        if app.sessions.is_empty() {
            ui.label(
                egui::RichText::new(
                    "No sessions recorded yet. Place PresentMon.exe next to Cadence.exe and click Start Recording.",
                )
                .size(12.5)
                .color(pal.text_muted),
            );
            return;
        }

        ui.horizontal(|ui| {
            let current_name = app
                .selected_session
                .as_ref()
                .and_then(|p| p.file_name())
                .and_then(|n| n.to_str())
                .unwrap_or("Select a session...")
                .to_string();

            let mut newly_selected = None;
            egui::ComboBox::from_id_salt("session_picker")
                .selected_text(current_name)
                .width(240.0)
                .show_ui(ui, |ui| {
                    for path in &app.sessions {
                        let name = path
                            .file_name()
                            .and_then(|n| n.to_str())
                            .unwrap_or("session");
                        let selected = app.selected_session.as_ref() == Some(path);
                        if ui.selectable_label(selected, name).clicked() {
                            newly_selected = Some(path.clone());
                        }
                    }
                });

            if let Some(p) = newly_selected {
                app.load_session_report(p);
            }

            if let Some(dir) = &app.selected_session {
                if ui
                    .add(
                        egui::Button::new(egui::RichText::new("Open HTML Report").size(12.0))
                            .corner_radius(CornerRadius::same(7)),
                    )
                    .clicked()
                {
                    app.open_html_report(dir.clone());
                }
            }
        });

        if let Some(report) = &app.loaded_report {
            ui.add_space(12.0);
            if let Some(sum) = &report.summary {
                ui.columns(4, |cols| {
                    metric_tile(&mut cols[0], pal, "Avg FPS", &format!("{:.1}", sum.avg_fps), pal.text_primary);
                    metric_tile(&mut cols[1], pal, "1% Low", &format!("{:.1}", sum.low1_fps), pal.accent);
                    metric_tile(&mut cols[2], pal, "0.1% Low", &format!("{:.1}", sum.low01_fps), pal.text_primary);
                    let st_color = if sum.stutters_per_min > 5.0 { pal.danger } else { pal.success };
                    metric_tile(
                        &mut cols[3],
                        pal,
                        "Stutters / min",
                        &format!("{:.1}", sum.stutters_per_min),
                        st_color,
                    );
                });

                ui.add_space(10.0);
                ui.label(
                    egui::RichText::new(format!(
                        "Process: {}  •  Duration: {:.0}s  •  Total Stutters: {}",
                        report.meta.process, sum.duration_s, report.events.len()
                    ))
                    .size(11.5)
                    .color(pal.text_muted),
                );
            } else {
                ui.label(
                    egui::RichText::new("Not enough frame data in this session.")
                        .size(12.5)
                        .color(pal.warning),
                );
            }

            if !report.cause_counts.is_empty() {
                ui.add_space(10.0);
                ui.label(
                    egui::RichText::new("Top Likely Stutter Causes")
                        .size(12.5)
                        .strong()
                        .color(pal.text_secondary),
                );
                ui.add_space(4.0);
                ui.horizontal_wrapped(|ui| {
                    for (label, count) in report.cause_counts.iter().take(6) {
                        pill_badge(
                            ui,
                            &format!("{label} ({count})"),
                            pal.warning,
                            pal.warning_bg,
                        );
                    }
                });
            }
        }
    });
}

fn metric_tile(ui: &mut egui::Ui, pal: Palette, label: &str, value: &str, val_color: Color32) {
    egui::Frame::new()
        .fill(pal.card_bg_subtle)
        .stroke(Stroke::new(1.0_f32, pal.border_subtle))
        .corner_radius(CornerRadius::same(8))
        .inner_margin(egui::Margin::symmetric(12, 10))
        .show(ui, |ui| {
            ui.vertical(|ui| {
                ui.label(egui::RichText::new(label).size(11.5).color(pal.text_muted));
                ui.add_space(2.0);
                ui.label(egui::RichText::new(value).size(20.0).strong().color(val_color));
            });
        });
}
