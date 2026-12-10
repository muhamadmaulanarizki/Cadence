use crate::gui::theme::{pill_badge, Palette, ThemeMode};
use eframe::egui::{self, Color32, CornerRadius, Pos2, Rect, Sense, Stroke, Vec2};

pub struct TitlebarActions {
    pub close_requested: bool,
    pub hide_to_tray: bool,
    pub toggle_theme: bool,
    pub relaunch_admin: bool,
}

#[allow(clippy::too_many_arguments)]
pub fn draw_titlebar(
    ui: &mut egui::Ui,
    ctx: &egui::Context,
    pal: Palette,
    theme: ThemeMode,
    is_admin: bool,
    has_tray: bool,
    status_label: &str,
    status_fg: Color32,
    status_bg: Color32,
) -> TitlebarActions {
    let mut actions = TitlebarActions {
        close_requested: false,
        hide_to_tray: false,
        toggle_theme: false,
        relaunch_admin: false,
    };

    let height = 40.0;
    let (rect, drag_resp) = ui.allocate_exact_size(
        Vec2::new(ui.available_width(), height),
        Sense::click_and_drag(),
    );

    let painter = ui.painter();
    painter.rect_filled(
        rect,
        CornerRadius {
            nw: 12,
            ne: 12,
            sw: 0,
            se: 0,
        },
        pal.titlebar_bg,
    );
    // Subtle 1px bottom hairline divider
    painter.line_segment(
        [
            Pos2::new(rect.left(), rect.bottom()),
            Pos2::new(rect.right(), rect.bottom()),
        ],
        Stroke::new(1.0_f32, pal.border_subtle),
    );

    // macOS traffic-light buttons on the left
    let cy = rect.center().y;
    let base_x = rect.left() + 18.0;
    let gap = 20.0;
    let radius = 6.0;

    let close_rect = Rect::from_center_size(Pos2::new(base_x, cy), Vec2::splat(14.0));
    let min_rect = Rect::from_center_size(Pos2::new(base_x + gap, cy), Vec2::splat(14.0));
    let max_rect = Rect::from_center_size(Pos2::new(base_x + gap * 2.0, cy), Vec2::splat(14.0));

    let group_rect = Rect::from_min_max(
        Pos2::new(base_x - 8.0, cy - 8.0),
        Pos2::new(base_x + gap * 2.0 + 8.0, cy + 8.0),
    );
    let group_hovered = ui.rect_contains_pointer(group_rect);

    let close_resp = ui.interact(close_rect, ui.id().with("tb_close"), Sense::click());
    let min_resp = ui.interact(min_rect, ui.id().with("tb_min"), Sense::click());
    let max_resp = ui.interact(max_rect, ui.id().with("tb_max"), Sense::click());

    draw_traffic_dot(
        painter,
        close_rect.center(),
        radius,
        Color32::from_rgb(255, 95, 87),
        Color32::from_rgb(130, 20, 16),
        group_hovered,
        'x',
    );
    draw_traffic_dot(
        painter,
        min_rect.center(),
        radius,
        Color32::from_rgb(254, 188, 46),
        Color32::from_rgb(138, 92, 0),
        group_hovered,
        '-',
    );
    draw_traffic_dot(
        painter,
        max_rect.center(),
        radius,
        Color32::from_rgb(40, 200, 64),
        Color32::from_rgb(12, 100, 24),
        group_hovered,
        '+',
    );

    if close_resp.clicked() {
        actions.close_requested = true;
    }
    if min_resp.clicked() {
        ctx.send_viewport_cmd(egui::ViewportCommand::Minimized(true));
    }
    if max_resp.clicked() {
        let is_max = ctx.input(|i| i.viewport().maximized.unwrap_or(false));
        ctx.send_viewport_cmd(egui::ViewportCommand::Maximized(!is_max));
    }

    // Center title + status pill (cleanly centered)
    let center_rect = Rect::from_center_size(rect.center(), Vec2::new(220.0, height));
    ui.allocate_new_ui(egui::UiBuilder::new().max_rect(center_rect), |ui| {
        ui.centered_and_justified(|ui| {
            ui.horizontal(|ui| {
                ui.spacing_mut().item_spacing.x = 8.0;
                ui.label(
                    egui::RichText::new("Cadence")
                        .size(13.5)
                        .strong()
                        .color(pal.text_primary),
                );
                pill_badge(ui, status_label, status_fg, status_bg);
            });
        });
    });

    // Right controls: Admin badge / Relaunch + Theme toggle + Tray
    let right_rect = Rect::from_min_max(
        Pos2::new(rect.right() - 270.0, rect.top()),
        Pos2::new(rect.right() - 14.0, rect.bottom()),
    );
    ui.allocate_new_ui(egui::UiBuilder::new().max_rect(right_rect), |ui| {
        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
            if has_tray
                && ui
                    .add(
                        egui::Button::new(egui::RichText::new("Tray").size(11.5))
                            .corner_radius(CornerRadius::same(6)),
                    )
                    .on_hover_text("Hide Cadence to the Windows System Tray")
                    .clicked()
            {
                actions.hide_to_tray = true;
            }
            let theme_lbl = match theme {
                ThemeMode::Dark => "Light",
                ThemeMode::Light => "Dark",
            };
            if ui
                .add(
                    egui::Button::new(egui::RichText::new(theme_lbl).size(11.5))
                        .corner_radius(CornerRadius::same(6)),
                )
                .clicked()
            {
                actions.toggle_theme = true;
            }

            if is_admin {
                pill_badge(ui, "Admin", pal.success, pal.success_bg);
            } else if ui
                .add(
                    egui::Button::new(
                        egui::RichText::new("Run as Admin")
                            .size(11.5)
                            .color(pal.warning),
                    )
                    .fill(pal.warning_bg)
                    .stroke(Stroke::new(1.0_f32, pal.warning))
                    .corner_radius(CornerRadius::same(6)),
                )
                .clicked()
            {
                actions.relaunch_admin = true;
            }
        });
    });

    // Drag window when dragging empty titlebar area
    if drag_resp.drag_started() && !group_hovered && !ui.rect_contains_pointer(right_rect) {
        ctx.send_viewport_cmd(egui::ViewportCommand::StartDrag);
    }
    if drag_resp.double_clicked() && !group_hovered && !ui.rect_contains_pointer(right_rect) {
        let is_max = ctx.input(|i| i.viewport().maximized.unwrap_or(false));
        ctx.send_viewport_cmd(egui::ViewportCommand::Maximized(!is_max));
    }

    actions
}

fn draw_traffic_dot(
    painter: &egui::Painter,
    center: Pos2,
    radius: f32,
    fill: Color32,
    glyph_color: Color32,
    hovered: bool,
    glyph: char,
) {
    painter.circle_filled(center, radius, fill);
    painter.circle_stroke(
        center,
        radius,
        Stroke::new(0.6_f32, Color32::from_rgba_unmultiplied(0, 0, 0, 45)),
    );
    if hovered {
        let s = 2.6;
        let stroke = Stroke::new(1.3_f32, glyph_color);
        match glyph {
            'x' => {
                painter.line_segment(
                    [Pos2::new(center.x - s, center.y - s), Pos2::new(center.x + s, center.y + s)],
                    stroke,
                );
                painter.line_segment(
                    [Pos2::new(center.x + s, center.y - s), Pos2::new(center.x - s, center.y + s)],
                    stroke,
                );
            }
            '-' => {
                painter.line_segment(
                    [Pos2::new(center.x - s, center.y), Pos2::new(center.x + s, center.y)],
                    stroke,
                );
            }
            '+' => {
                painter.line_segment(
                    [Pos2::new(center.x - s, center.y), Pos2::new(center.x + s, center.y)],
                    stroke,
                );
                painter.line_segment(
                    [Pos2::new(center.x, center.y - s), Pos2::new(center.x, center.y + s)],
                    stroke,
                );
            }
            _ => {}
        }
    }
}
