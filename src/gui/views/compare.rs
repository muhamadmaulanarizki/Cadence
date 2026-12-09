use crate::gui::app::StabilApp;
use crate::gui::theme::{card_frame, pill_badge, Palette};
use eframe::egui::{self, Color32, CornerRadius, Stroke};

pub fn show(ui: &mut egui::Ui, app: &mut StabilApp, pal: Palette) {
    card_frame(pal).show(ui, |ui| {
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

        ui.add_space(12.0);

        if app.sessions.len() < 2 {
            ui.label(
                egui::RichText::new(
                    "Record at least two sessions (e.g., Baseline and After Stabilizing) to compare them here.",
                )
                .size(12.5)
                .color(pal.text_muted),
            );
            return;
        }

        ui.horizontal_wrapped(|ui| {
            ui.label(egui::RichText::new("Baseline (A):").size(12.5).color(pal.text_secondary));
            let name_a = app
                .compare_a
                .as_ref()
                .and_then(|p| p.file_name())
                .and_then(|n| n.to_str())
                .unwrap_or("Select A...")
                .to_string();
            egui::ComboBox::from_id_salt("compare_a")
                .selected_text(name_a)
                .width(175.0)
                .show_ui(ui, |ui| {
                    for p in &app.sessions {
                        let lbl = p.file_name().and_then(|n| n.to_str()).unwrap_or("session");
                        ui.selectable_value(&mut app.compare_a, Some(p.clone()), lbl);
                    }
                });

            ui.add_space(8.0);
            ui.label(egui::RichText::new("After (B):").size(12.5).color(pal.text_secondary));
            let name_b = app
                .compare_b
                .as_ref()
                .and_then(|p| p.file_name())
                .and_then(|n| n.to_str())
                .unwrap_or("Select B...")
                .to_string();
            egui::ComboBox::from_id_salt("compare_b")
                .selected_text(name_b)
                .width(175.0)
                .show_ui(ui, |ui| {
                    for p in &app.sessions {
                        let lbl = p.file_name().and_then(|n| n.to_str()).unwrap_or("session");
                        ui.selectable_value(&mut app.compare_b, Some(p.clone()), lbl);
                    }
                });

            ui.add_space(8.0);
            if ui
                .add(
                    egui::Button::new(
                        egui::RichText::new("Compare")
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

        if let Some(cmp) = &app.comparison {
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

            if !cmp.warnings.is_empty() {
                ui.add_space(12.0);
                for w in &cmp.warnings {
                    ui.label(egui::RichText::new(format!("Note: {w}")).size(12.0).color(pal.warning));
                }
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
