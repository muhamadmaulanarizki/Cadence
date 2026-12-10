use crate::gui::app::StabilApp;
use crate::gui::theme::{card_frame, pill_badge, Palette};
use eframe::egui::{self, Color32, CornerRadius, Pos2, Rect, Sense, Stroke, Vec2};
use stabil::causes::recommendation;
use stabil::record::RecordState;
use stabil::report::{render_markdown, ReportData};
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
                egui::TextEdit::singleline(&mut app.record_process).desired_width(200.0),
            );
            if !app.game_exe.trim().is_empty()
                && !app.record_process.trim().eq_ignore_ascii_case(app.game_exe.trim())
                && ui
                    .add_enabled(
                        !is_recording,
                        egui::Button::new(egui::RichText::new("Use Profile").size(11.0))
                            .corner_radius(CornerRadius::same(6)),
                    )
                    .clicked()
            {
                app.record_process = app.game_exe.trim().to_string();
            }
            if !app.detected_games.is_empty() {
                ui.add_enabled_ui(!is_recording, |ui| {
                    egui::ComboBox::from_id_salt("record_detected_picker")
                        .selected_text("Detected…")
                        .width(110.0)
                        .show_ui(ui, |ui| {
                            for g in &app.detected_games {
                                let label = if g.is_running {
                                    format!("{} [Running]", g.display_name)
                                } else {
                                    g.display_name.clone()
                                };
                                if ui
                                    .selectable_label(app.record_process.eq_ignore_ascii_case(&g.exe_name), label)
                                    .clicked()
                                {
                                    app.record_process = g.exe_name.clone();
                                }
                            }
                        });
                });
            } else {
                let detecting = app.game_detect_rx.is_some();
                if ui
                    .add_enabled(
                        !is_recording && !detecting,
                        egui::Button::new(egui::RichText::new(if detecting { "Scanning…" } else { "Detect" }).size(11.0))
                            .corner_radius(CornerRadius::same(6)),
                    )
                    .clicked()
                {
                    app.game_detect_rx = Some(crate::gui::worker::spawn_detect_games());
                }
            }
            ui.add_space(6.0);
            ui.label(egui::RichText::new("Target FPS:").size(12.5).color(pal.text_secondary));
            ui.add_enabled(
                !is_recording,
                egui::TextEdit::singleline(&mut app.record_target_fps).desired_width(52.0),
            );
            ui.add_space(6.0);
            ui.label(egui::RichText::new("Timer:").size(12.5).color(pal.text_secondary));
            let dur_label = match app.record_duration_mins {
                0 => "Unlimited".to_string(),
                m => format!("{m} min"),
            };
            ui.add_enabled_ui(!is_recording, |ui| {
                egui::ComboBox::from_id_salt("record_dur_picker")
                    .selected_text(dur_label)
                    .width(90.0)
                    .show_ui(ui, |ui| {
                        ui.selectable_value(&mut app.record_duration_mins, 0, "Unlimited");
                        ui.selectable_value(&mut app.record_duration_mins, 2, "2 min");
                        ui.selectable_value(&mut app.record_duration_mins, 3, "3 min");
                        ui.selectable_value(&mut app.record_duration_mins, 5, "5 min");
                    });
            });
            ui.add_space(8.0);
            if pm_exists {
                pill_badge(ui, "PresentMon Ready", pal.success, pal.success_bg);
            } else {
                pill_badge(ui, "PresentMon Missing", pal.warning, pal.warning_bg);
                let installing = app.presentmon_install_rx.is_some();
                if ui
                    .add_enabled(
                        !installing,
                        egui::Button::new(
                            egui::RichText::new(if installing { "Installing…" } else { "Auto-Install" })
                                .size(11.5),
                        )
                        .corner_radius(CornerRadius::same(6)),
                    )
                    .on_hover_text("Automatically download official PresentMon x64 console binary next to Cadence.exe")
                    .clicked()
                {
                    app.start_install_presentmon();
                }
                if installing {
                    ui.spinner();
                }
                if ui
                    .add(
                        egui::Button::new(egui::RichText::new("Manual").size(11.5))
                            .corner_radius(CornerRadius::same(6)),
                    )
                    .on_hover_text("Open GitHub Releases page to download PresentMon.exe manually")
                    .clicked()
                {
                    stabil::win::system::open_path_or_url(RELEASES_URL);
                }
            }
            if is_recording {
                match app.record_state {
                    Some(RecordState::WaitingForTarget) => {
                        pill_badge(ui, "Waiting for game…", pal.warning, pal.warning_bg);
                    }
                    Some(RecordState::Recording) => {
                        pill_badge(ui, "Capturing frames", pal.success, pal.success_bg);
                    }
                    None => {}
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

        ui.horizontal_wrapped(|ui| {
            let current_name = app
                .selected_session
                .as_ref()
                .map(|p| app.session_display_name(p))
                .unwrap_or_else(|| "Select a session...".to_string());

            let mut newly_selected = None;
            egui::ComboBox::from_id_salt("session_picker")
                .selected_text(current_name)
                .width(240.0)
                .show_ui(ui, |ui| {
                    for path in &app.sessions {
                        let name = app.session_display_name(path);
                        let selected = app.selected_session.as_ref() == Some(path);
                        if ui.selectable_label(selected, name).clicked() {
                            newly_selected = Some(path.clone());
                        }
                    }
                });

            if let Some(p) = newly_selected {
                app.load_session_report(p);
            }

            if let Some(dir) = app.selected_session.clone() {
                if ui
                    .add(
                        egui::Button::new(egui::RichText::new("Open HTML Report").size(12.0))
                            .corner_radius(CornerRadius::same(7)),
                    )
                    .clicked()
                {
                    app.open_html_report(dir);
                }
                if let Some(rep) = &app.loaded_report {
                    if ui
                        .add(
                            egui::Button::new(egui::RichText::new("Copy Summary").size(12.0))
                                .corner_radius(CornerRadius::same(7)),
                        )
                        .clicked()
                    {
                        ui.ctx().copy_text(render_markdown(rep));
                        app.set_banner("Session summary copied to clipboard.".into(), false);
                    }
                }
                if app.confirm_delete_session {
                    if ui
                        .add(
                            egui::Button::new(egui::RichText::new("Confirm Delete").size(12.0).color(Color32::WHITE))
                                .fill(pal.danger)
                                .stroke(Stroke::NONE)
                                .corner_radius(CornerRadius::same(7)),
                        )
                        .clicked()
                    {
                        app.delete_selected_session();
                    }
                    if ui
                        .add(egui::Button::new(egui::RichText::new("Cancel").size(11.5)).corner_radius(CornerRadius::same(7)))
                        .clicked()
                    {
                        app.confirm_delete_session = false;
                    }
                } else if ui
                    .add(
                        egui::Button::new(egui::RichText::new("Delete").size(12.0).color(pal.danger))
                            .corner_radius(CornerRadius::same(7)),
                    )
                    .clicked()
                {
                    app.confirm_delete_session = true;
                }
            }
        });

        if app.selected_session.is_some() {
            ui.add_space(8.0);
            ui.horizontal(|ui| {
                ui.label(egui::RichText::new("Label:").size(12.0).color(pal.text_secondary));
                let resp = ui.add(
                    egui::TextEdit::singleline(&mut app.session_label_input)
                        .desired_width(180.0)
                        .hint_text("e.g. Baseline / After EcoQoS"),
                );
                let clicked = ui
                    .add(egui::Button::new(egui::RichText::new("Save Label").size(11.5)).corner_radius(CornerRadius::same(6)))
                    .clicked();
                let enter = resp.lost_focus() && ui.input(|i| i.key_pressed(egui::Key::Enter));
                if clicked || enter {
                    app.save_session_label();
                }
            });
        }

        if app.report_rx.is_some() {
            ui.add_space(12.0);
            ui.horizontal(|ui| {
                ui.spinner();
                ui.label(
                    egui::RichText::new("Analyzing session frames & telemetry…")
                        .size(12.5)
                        .color(pal.text_secondary),
                );
            });
        } else if let Some(report) = &app.loaded_report {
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
                        "Process: {}  •  Duration: {:.0}s  •  Consistency: {:.0}%  •  P99: {:.1} ms  •  Worst: {:.1} ms  •  Stutters: {}",
                        report.meta.process,
                        sum.duration_s,
                        sum.consistency_pct(),
                        report.p99_frame_ms,
                        report.worst_frame_ms,
                        report.events.len()
                    ))
                    .size(11.5)
                    .color(pal.text_muted),
                );
                if let Some(ts) = &report.telem_summary {
                    let temp = ts.peak_gpu_temp_c.map_or_else(|| "-".into(), |t| format!("{t}°C"));
                    let pwr = ts.avg_gpu_power_w.map_or_else(|| "-".into(), |w| format!("{w:.1}W"));
                    ui.label(
                        egui::RichText::new(format!(
                            "Hardware: CPU P-Core avg {} MHz  •  Peak GPU Temp: {temp}  •  Avg GPU Power: {pwr}  •  Peak RAM: {} MB",
                            ts.avg_cpu_p_mhz, ts.peak_ram_mb
                        ))
                        .size(11.5)
                        .color(pal.text_muted),
                    );
                }

                if !report.frame_series.is_empty() {
                    ui.add_space(10.0);
                    frame_time_chart(ui, pal, report);
                }
                if !report.cpu_series.is_empty() || !report.gpu_series.is_empty() {
                    ui.add_space(8.0);
                    telemetry_chart(ui, pal, report);
                }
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
                    egui::RichText::new("Top Likely Stutter Causes & Recommendations")
                        .size(12.5)
                        .strong()
                        .color(pal.text_secondary),
                );
                ui.add_space(4.0);
                let mut quick_demote: Option<String> = None;
                for (label, count) in report.cause_counts.iter().take(5) {
                    ui.horizontal_wrapped(|ui| {
                        pill_badge(
                            ui,
                            &format!("{label} ({count})"),
                            pal.warning,
                            pal.warning_bg,
                        );
                        if let Some(proc_name) = label.strip_prefix("BACKGROUND_PROC ") {
                            let clean = proc_name.trim().to_ascii_lowercase();
                            if !app.demote_list.contains(&clean)
                                && !stabil::profile::is_protected(&clean, &app.game_exe)
                                && ui
                                    .add(
                                        egui::Button::new(egui::RichText::new(format!("+ Demote {clean}")).size(11.0))
                                            .corner_radius(CornerRadius::same(6)),
                                    )
                                    .clicked()
                            {
                                quick_demote = Some(clean);
                            }
                        }
                        ui.label(
                            egui::RichText::new(recommendation(label))
                                .size(11.5)
                                .color(pal.text_secondary),
                        );
                    });
                }
                if let Some(proc_name) = quick_demote {
                    if app.try_add_demote(&proc_name) {
                        app.set_banner(
                            format!("Added '{proc_name}' to Demote List (click Save Profile in Stabilize to persist)."),
                            false,
                        );
                    }
                }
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

fn frame_time_chart(ui: &mut egui::Ui, pal: Palette, report: &ReportData) {
    egui::Frame::new()
        .fill(pal.card_bg_subtle)
        .stroke(Stroke::new(1.0_f32, pal.border_subtle))
        .corner_radius(CornerRadius::same(8))
        .inner_margin(egui::Margin::symmetric(10, 8))
        .show(ui, |ui| {
            ui.horizontal(|ui| {
                ui.label(
                    egui::RichText::new("Frame-Time Timeline (ms)")
                        .size(11.5)
                        .strong()
                        .color(pal.text_secondary),
                );
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    ui.label(
                        egui::RichText::new("Green = Frame ms  •  Red = Stutter")
                            .size(10.5)
                            .color(pal.text_muted),
                    );
                });
            });
            ui.add_space(4.0);

            let desired = Vec2::new(ui.available_width(), 120.0);
            let (rect, resp) = ui.allocate_exact_size(desired, Sense::hover());
            let painter = ui.painter_at(rect);

            let dur = report.frame_series.last().map(|p| p.0).unwrap_or(1.0).max(1.0);
            let ymax = (report.frame_series.iter().map(|p| p.1).fold(16.7, f64::max) * 1.1).max(10.0);
            let pad_l = 34.0_f32;
            let plot = Rect::from_min_max(
                Pos2::new(rect.left() + pad_l, rect.top() + 4.0),
                Pos2::new(rect.right() - 4.0, rect.bottom() - 4.0),
            );
            let to_x = |t: f64| plot.left() + ((t / dur) as f32).clamp(0.0, 1.0) * plot.width();
            let to_y = |ms: f64| plot.bottom() - ((ms / ymax) as f32).clamp(0.0, 1.0) * plot.height();

            // Grid lines + Y labels
            for frac in [0.5_f64, 1.0_f64] {
                let ms_v = ymax * frac;
                let py = to_y(ms_v);
                painter.line_segment(
                    [Pos2::new(plot.left(), py), Pos2::new(plot.right(), py)],
                    Stroke::new(1.0_f32, pal.border_subtle),
                );
                painter.text(
                    Pos2::new(rect.left() + 2.0, py),
                    egui::Align2::LEFT_CENTER,
                    format!("{ms_v:.0}"),
                    egui::FontId::proportional(10.0),
                    pal.text_muted,
                );
            }

            // Target FPS line
            let ref_fps = report.meta.target_fps.filter(|&f| f > 0).unwrap_or(144);
            let ref_ms = 1000.0 / ref_fps as f64;
            if ref_ms < ymax {
                let ry = to_y(ref_ms);
                painter.line_segment(
                    [Pos2::new(plot.left(), ry), Pos2::new(plot.right(), ry)],
                    Stroke::new(1.0_f32, Color32::from_rgba_unmultiplied(10, 132, 255, 110)),
                );
            }

            // Stutter markers
            let stutter_col = Color32::from_rgba_unmultiplied(255, 69, 58, 120);
            for (ev, _) in &report.events {
                let ex = to_x(ev.start_s - report.t0);
                painter.line_segment(
                    [Pos2::new(ex, plot.top()), Pos2::new(ex, plot.bottom())],
                    Stroke::new(1.2_f32, stutter_col),
                );
            }

            // Frame series polyline (downsample to pixel width for crisp rendering)
            let max_pts = (plot.width() as usize).max(120);
            let step = (report.frame_series.len() / max_pts).max(1);
            let pts: Vec<Pos2> = report
                .frame_series
                .chunks(step)
                .filter_map(|c| {
                    let peak = c.iter().max_by(|a, b| a.1.total_cmp(&b.1))?;
                    Some(Pos2::new(to_x(peak.0), to_y(peak.1)))
                })
                .collect();
            if pts.len() >= 2 {
                painter.add(egui::Shape::line(pts, Stroke::new(1.2_f32, pal.success)));
            }

            if let Some(pos) = resp.hover_pos() {
                if plot.contains(pos) {
                    let frac = ((pos.x - plot.left()) / plot.width()).clamp(0.0, 1.0) as f64;
                    let t_hover = frac * dur;
                    let idx = report.frame_series.partition_point(|p| p.0 < t_hover);
                    let pt = report
                        .frame_series
                        .get(idx.min(report.frame_series.len().saturating_sub(1)));
                    if let Some(&(t, ms)) = pt {
                        let fps = if ms > 0.0 { 1000.0 / ms } else { 0.0 };
                        let s = t.round() as u64;
                        painter.line_segment(
                            [Pos2::new(pos.x, plot.top()), Pos2::new(pos.x, plot.bottom())],
                            Stroke::new(1.0_f32, pal.text_muted),
                        );
                        resp.on_hover_text(format!("{:02}:{:02}  •  {ms:.1} ms ({fps:.0} FPS)", s / 60, s % 60));
                    }
                }
            }
        });
}

fn telemetry_chart(ui: &mut egui::Ui, pal: Palette, report: &ReportData) {
    egui::Frame::new()
        .fill(pal.card_bg_subtle)
        .stroke(Stroke::new(1.0_f32, pal.border_subtle))
        .corner_radius(CornerRadius::same(8))
        .inner_margin(egui::Margin::symmetric(10, 8))
        .show(ui, |ui| {
            ui.horizontal(|ui| {
                ui.label(
                    egui::RichText::new("CPU & GPU Load (%)")
                        .size(11.5)
                        .strong()
                        .color(pal.text_secondary),
                );
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    ui.label(
                        egui::RichText::new("Blue = CPU P-Core %  •  Yellow = GPU %")
                            .size(10.5)
                            .color(pal.text_muted),
                    );
                });
            });
            ui.add_space(4.0);

            let desired = Vec2::new(ui.available_width(), 74.0);
            let (rect, _) = ui.allocate_exact_size(desired, Sense::hover());
            let painter = ui.painter_at(rect);
            let dur = report.frame_series.last().map(|p| p.0).unwrap_or(1.0).max(1.0);
            let pad_l = 34.0_f32;
            let plot = Rect::from_min_max(
                Pos2::new(rect.left() + pad_l, rect.top() + 4.0),
                Pos2::new(rect.right() - 4.0, rect.bottom() - 4.0),
            );
            let to_x = |t: f64| plot.left() + ((t / dur) as f32).clamp(0.0, 1.0) * plot.width();
            let to_y = |pct: f64| plot.bottom() - ((pct / 100.0) as f32).clamp(0.0, 1.0) * plot.height();

            for pct in [50.0_f64, 100.0_f64] {
                let py = to_y(pct);
                painter.line_segment(
                    [Pos2::new(plot.left(), py), Pos2::new(plot.right(), py)],
                    Stroke::new(1.0_f32, pal.border_subtle),
                );
                painter.text(
                    Pos2::new(rect.left() + 2.0, py),
                    egui::Align2::LEFT_CENTER,
                    format!("{pct:.0}%"),
                    egui::FontId::proportional(10.0),
                    pal.text_muted,
                );
            }
            if report.cpu_series.len() >= 2 {
                let pts: Vec<Pos2> = report.cpu_series.iter().map(|&(t, v)| Pos2::new(to_x(t), to_y(v))).collect();
                painter.add(egui::Shape::line(pts, Stroke::new(1.3_f32, pal.accent)));
            }
            if report.gpu_series.len() >= 2 {
                let pts: Vec<Pos2> = report.gpu_series.iter().map(|&(t, v)| Pos2::new(to_x(t), to_y(v))).collect();
                painter.add(egui::Shape::line(pts, Stroke::new(1.3_f32, pal.warning)));
            }
        });
}
