use crate::gui::app::StabilApp;
use crate::gui::theme::{card_frame, pill_badge, Palette};
use eframe::egui::{self, Color32, CornerRadius, Stroke};

pub fn show(ui: &mut egui::Ui, app: &mut StabilApp, pal: Palette) {
    card_frame(pal).show(ui, |ui| {
        ui.horizontal(|ui| {
            ui.vertical(|ui| {
                ui.label(
                    egui::RichText::new("Compare Sessions (Before vs. After)")
                        .size(15.0)
                        .strong()
                        .color(pal.text_primary),
                );
                ui.label(
                    egui::RichText::new(
                        "Compare baseline vs. stabilized sessions. Higher 1% Low and lower Stutters/min mean smoother gameplay.",
                    )
                    .size(12.0)
                    .color(pal.text_secondary),
                );
            });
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
                if ui
                    .add(
                        egui::Button::new(egui::RichText::new("Open Folder").size(11.5))
                            .corner_radius(CornerRadius::same(6)),
                    )
                    .on_hover_text("Open the sessions directory in Explorer")
                    .clicked()
                {
                    let _ = std::fs::create_dir_all(&app.sessions_root);
                    stabil::win::system::open_path_or_url(&app.sessions_root.display().to_string());
                }
            });
        });

        ui.add_space(12.0);

        if app.sessions.len() < 2 {
            pill_badge(
                ui,
                &format!("Sessions Found: {} / 2", app.sessions.len()),
                pal.warning,
                pal.warning_bg,
            );
            ui.add_space(8.0);
            ui.label(
                egui::RichText::new(
                    "Stabilizing alone does not automatically save FPS sessions. Record at least two sessions (Baseline + After Stabilizing) in 'Record & Diagnose', or enable 'Auto-record FPS' in Stabilize.",
                )
                .size(12.5)
                .color(pal.text_secondary),
            );
            ui.add_space(4.0);
            ui.label(
                egui::RichText::new(format!("Looking in: {}", app.sessions_root.display()))
                    .size(11.5)
                    .color(pal.text_muted),
            );
            ui.add_space(10.0);
            if ui
                .add(
                    egui::Button::new(
                        egui::RichText::new("Go to Record & Diagnose")
                            .size(12.5)
                            .strong()
                            .color(Color32::WHITE),
                    )
                    .fill(pal.accent)
                    .stroke(Stroke::NONE)
                    .corner_radius(CornerRadius::same(7)),
                )
                .clicked()
            {
                app.tab = crate::gui::app::Tab::Record;
            }
            return;
        }

        ui.horizontal_wrapped(|ui| {
            ui.label(egui::RichText::new("Baseline (A):").size(12.5).color(pal.text_secondary));
            let name_a = app
                .compare_a
                .as_ref()
                .map(|p| app.session_display_name(p))
                .unwrap_or_else(|| "Select A...".to_string());
            egui::ComboBox::from_id_salt("compare_a")
                .selected_text(name_a)
                .width(195.0)
                .show_ui(ui, |ui| {
                    for p in &app.sessions {
                        let lbl = app.session_display_name(p);
                        ui.selectable_value(&mut app.compare_a, Some(p.clone()), lbl);
                    }
                });

            ui.add_space(8.0);
            ui.label(egui::RichText::new("After (B):").size(12.5).color(pal.text_secondary));
            let name_b = app
                .compare_b
                .as_ref()
                .map(|p| app.session_display_name(p))
                .unwrap_or_else(|| "Select B...".to_string());
            egui::ComboBox::from_id_salt("compare_b")
                .selected_text(name_b)
                .width(195.0)
                .show_ui(ui, |ui| {
                    for p in &app.sessions {
                        let lbl = app.session_display_name(p);
                        ui.selectable_value(&mut app.compare_b, Some(p.clone()), lbl);
                    }
                });

            ui.add_space(8.0);
            let is_comparing = app.compare_rx.is_some();
            if ui
                .add_enabled(
                    !is_comparing,
                    egui::Button::new(
                        egui::RichText::new(if is_comparing { "Comparing…" } else { "Compare" })
                            .size(12.5)
                            .strong()
                            .color(Color32::WHITE),
                    )
                    .fill(pal.accent)
                    .stroke(Stroke::NONE)
                    .corner_radius(CornerRadius::same(7)),
                )
                .clicked()
            {
                app.run_compare();
            }
        });

        if app.compare_rx.is_some() {
            ui.add_space(14.0);
            ui.horizontal(|ui| {
                ui.spinner();
                ui.label(
                    egui::RichText::new("Comparing sessions…")
                        .size(12.5)
                        .color(pal.text_secondary),
                );
            });
        } else if let Some(cmp) = &app.comparison {
            let mut copy_text: Option<String> = None;
            let mut export_html = false;
            ui.add_space(14.0);
            ui.columns(4, |cols| {
                delta_card(&mut cols[0], pal, "Avg FPS", cmp.a.avg_fps, cmp.b.avg_fps, true);
                delta_card(&mut cols[1], pal, "1% Low", cmp.a.low1_fps, cmp.b.low1_fps, true);
                delta_card(&mut cols[2], pal, "0.1% Low", cmp.a.low01_fps, cmp.b.low01_fps, true);
                delta_card(
                    &mut cols[3],
                    pal,
                    "Stutters / min",
                    cmp.a.stutters_per_min,
                    cmp.b.stutters_per_min,
                    false,
                );
            });

            ui.add_space(8.0);
            ui.horizontal_wrapped(|ui| {
                ui.label(
                    egui::RichText::new(format!(
                        "Pacing Consistency (1% Low / Avg): {:.0}% → {:.0}%",
                        cmp.a.consistency_pct(),
                        cmp.b.consistency_pct()
                    ))
                    .size(12.0)
                    .color(pal.text_secondary),
                );
                if let (Some(sa), Some(sb)) = (cmp.stabilized_a, cmp.stabilized_b) {
                    let lbl = |v: bool| if v { "On" } else { "Off" };
                    pill_badge(
                        ui,
                        &format!("Stabilizer: {} -> {}", lbl(sa), lbl(sb)),
                        pal.accent,
                        pal.card_bg_subtle,
                    );
                }
                if let (Some(pa), Some(pb)) = (&cmp.power_plan_a, &cmp.power_plan_b) {
                    let txt = if pa == pb {
                        format!("Plan: {pb}")
                    } else {
                        format!("Plan: {pa} -> {pb}")
                    };
                    pill_badge(ui, &txt, pal.text_secondary, pal.card_bg_subtle);
                }
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    if ui
                        .add(
                            egui::Button::new(egui::RichText::new("Export HTML").size(11.5))
                                .corner_radius(CornerRadius::same(6)),
                        )
                        .clicked()
                    {
                        export_html = true;
                    }
                    if ui
                        .add(
                            egui::Button::new(egui::RichText::new("Copy Comparison").size(11.5))
                                .corner_radius(CornerRadius::same(6)),
                        )
                        .clicked()
                    {
                        copy_text = Some(stabil::compare::render_compare(cmp));
                    }
                });
            });

            if let (Some(ta), Some(tb)) = (&cmp.telem_a, &cmp.telem_b) {
                ui.add_space(6.0);
                ui.horizontal_wrapped(|ui| {
                    pill_badge(
                        ui,
                        &format!("CPU P-Core: {} -> {} MHz", ta.avg_cpu_p_mhz, tb.avg_cpu_p_mhz),
                        pal.text_secondary,
                        pal.card_bg_subtle,
                    );
                    if let (Some(ga), Some(gb)) = (ta.peak_gpu_temp_c, tb.peak_gpu_temp_c) {
                        pill_badge(
                            ui,
                            &format!("Peak GPU Temp: {ga}°C -> {gb}°C"),
                            pal.text_secondary,
                            pal.card_bg_subtle,
                        );
                    }
                    if let (Some(pa), Some(pb)) = (ta.avg_gpu_power_w, tb.avg_gpu_power_w) {
                        pill_badge(
                            ui,
                            &format!("Avg GPU Power: {pa:.1}W -> {pb:.1}W"),
                            pal.text_secondary,
                            pal.card_bg_subtle,
                        );
                    }
                    pill_badge(
                        ui,
                        &format!("Peak RAM: {} -> {} MB", ta.peak_ram_mb, tb.peak_ram_mb),
                        pal.text_secondary,
                        pal.card_bg_subtle,
                    );
                });
            }

            let mut labels: Vec<&String> = cmp.causes_a.iter().chain(&cmp.causes_b).map(|(l, _)| l).collect();
            labels.sort();
            labels.dedup();
            if !labels.is_empty() {
                ui.add_space(14.0);
                ui.label(
                    egui::RichText::new("Stutter Causes Breakdown")
                        .size(12.5)
                        .strong()
                        .color(pal.text_secondary),
                );
                ui.add_space(6.0);
                let count_of = |list: &[(String, usize)], lbl: &str| {
                    list.iter().find(|(x, _)| x == lbl).map(|(_, n)| *n).unwrap_or(0)
                };
                egui::Frame::new()
                    .fill(pal.card_bg_subtle)
                    .stroke(Stroke::new(1.0_f32, pal.border_subtle))
                    .corner_radius(CornerRadius::same(8))
                    .inner_margin(egui::Margin::symmetric(12, 10))
                    .show(ui, |ui| {
                        egui::Grid::new("compare_causes_grid")
                            .num_columns(4)
                            .spacing([24.0, 6.0])
                            .show(ui, |ui| {
                                ui.label(egui::RichText::new("Cause").size(11.5).strong().color(pal.text_muted));
                                ui.label(egui::RichText::new("Baseline (A)").size(11.5).strong().color(pal.text_muted));
                                ui.label(egui::RichText::new("After (B)").size(11.5).strong().color(pal.text_muted));
                                ui.label(egui::RichText::new("Delta").size(11.5).strong().color(pal.text_muted));
                                ui.end_row();

                                for lbl in labels {
                                    let ca = count_of(&cmp.causes_a, lbl);
                                    let cb = count_of(&cmp.causes_b, lbl);
                                    let diff = cb as isize - ca as isize;
                                    let (d_fg, d_bg) = if diff == 0 {
                                        (pal.text_secondary, pal.card_bg)
                                    } else if diff < 0 {
                                        (pal.success, pal.success_bg)
                                    } else {
                                        (pal.danger, pal.danger_bg)
                                    };
                                    ui.label(egui::RichText::new(lbl).size(12.0).color(pal.text_primary));
                                    ui.label(egui::RichText::new(ca.to_string()).size(12.0).color(pal.text_secondary));
                                    ui.label(egui::RichText::new(cb.to_string()).size(12.0).color(pal.text_primary));
                                    pill_badge(ui, &format!("{diff:+}"), d_fg, d_bg);
                                    ui.end_row();
                                }
                            });
                    });
            }

            if !cmp.warnings.is_empty() {
                ui.add_space(12.0);
                for w in &cmp.warnings {
                    ui.label(egui::RichText::new(format!("Note: {w}")).size(12.0).color(pal.warning));
                }
            }
            if let Some(txt) = copy_text {
                ui.ctx().copy_text(txt);
                app.set_banner("Comparison report copied to clipboard.".into(), false);
            }
            if export_html {
                app.export_compare_html();
            }
        }
    });
}

fn delta_card(
    ui: &mut egui::Ui,
    pal: Palette,
    label: &str,
    a: f64,
    b: f64,
    higher_is_better: bool,
) {
    let pct = if a.abs() < 1e-9 {
        0.0
    } else {
        (b - a) / a * 100.0
    };
    let improved = if higher_is_better { b >= a } else { b <= a };
    let (fg, bg) = if (b - a).abs() < 0.05 {
        (pal.text_secondary, pal.card_bg_subtle)
    } else if improved {
        (pal.success, pal.success_bg)
    } else {
        (pal.danger, pal.danger_bg)
    };

    egui::Frame::new()
        .fill(pal.card_bg_subtle)
        .stroke(Stroke::new(1.0_f32, pal.border_subtle))
        .corner_radius(CornerRadius::same(8))
        .inner_margin(egui::Margin::symmetric(12, 10))
        .show(ui, |ui| {
            ui.vertical(|ui| {
                ui.label(egui::RichText::new(label).size(11.5).color(pal.text_muted));
                ui.add_space(4.0);
                ui.label(
                    egui::RichText::new(format!("{b:.1}"))
                        .size(19.0)
                        .strong()
                        .color(pal.text_primary),
                );
                ui.label(
                    egui::RichText::new(format!("from {a:.1}"))
                        .size(11.0)
                        .color(pal.text_muted),
                );
                ui.add_space(4.0);
                pill_badge(ui, &format!("{pct:+.1}%"), fg, bg);
            });
        });
}
