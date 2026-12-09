use eframe::egui::{self, Color32, CornerRadius, Margin, Stroke, Style, Visuals};

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum ThemeMode {
    Dark,
    Light,
}

#[derive(Clone, Copy)]
pub struct Palette {
    pub window_bg: Color32,
    pub titlebar_bg: Color32,
    pub card_bg: Color32,
    pub card_bg_subtle: Color32,
    pub border: Color32,
    pub border_subtle: Color32,
    pub text_primary: Color32,
    pub text_secondary: Color32,
    pub text_muted: Color32,
    pub accent: Color32,
    pub accent_hover: Color32,
    pub success: Color32,
    pub success_bg: Color32,
    pub warning: Color32,
    pub warning_bg: Color32,
    pub danger: Color32,
    pub danger_bg: Color32,
    pub segment_bg: Color32,
    pub segment_active: Color32,
}

impl Palette {
    pub fn for_mode(mode: ThemeMode) -> Self {
        match mode {
            ThemeMode::Dark => Self {
                window_bg: Color32::from_rgb(24, 24, 27),
                titlebar_bg: Color32::from_rgb(30, 30, 34),
                card_bg: Color32::from_rgb(33, 33, 38),
                card_bg_subtle: Color32::from_rgb(28, 28, 32),
                border: Color32::from_rgba_unmultiplied(255, 255, 255, 28),
                border_subtle: Color32::from_rgba_unmultiplied(255, 255, 255, 16),
                text_primary: Color32::from_rgb(244, 244, 247),
                text_secondary: Color32::from_rgb(174, 174, 184),
                text_muted: Color32::from_rgb(122, 122, 134),
                accent: Color32::from_rgb(10, 132, 255),
                accent_hover: Color32::from_rgb(48, 152, 255),
                success: Color32::from_rgb(48, 209, 88),
                success_bg: Color32::from_rgba_unmultiplied(48, 209, 88, 28),
                warning: Color32::from_rgb(255, 214, 10),
                warning_bg: Color32::from_rgba_unmultiplied(255, 214, 10, 26),
                danger: Color32::from_rgb(255, 69, 58),
                danger_bg: Color32::from_rgba_unmultiplied(255, 69, 58, 28),
                segment_bg: Color32::from_rgb(20, 20, 23),
                segment_active: Color32::from_rgb(52, 52, 60),
            },
            ThemeMode::Light => Self {
                window_bg: Color32::from_rgb(245, 245, 247),
                titlebar_bg: Color32::from_rgb(236, 236, 240),
                card_bg: Color32::from_rgb(255, 255, 255),
                card_bg_subtle: Color32::from_rgb(248, 248, 250),
                border: Color32::from_rgba_unmultiplied(0, 0, 0, 26),
                border_subtle: Color32::from_rgba_unmultiplied(0, 0, 0, 15),
                text_primary: Color32::from_rgb(28, 28, 30),
                text_secondary: Color32::from_rgb(99, 99, 102),
                text_muted: Color32::from_rgb(142, 142, 147),
                accent: Color32::from_rgb(0, 122, 255),
                accent_hover: Color32::from_rgb(0, 102, 224),
                success: Color32::from_rgb(36, 161, 72),
                success_bg: Color32::from_rgba_unmultiplied(36, 161, 72, 24),
                warning: Color32::from_rgb(198, 134, 0),
                warning_bg: Color32::from_rgba_unmultiplied(255, 196, 0, 32),
                danger: Color32::from_rgb(220, 38, 38),
                danger_bg: Color32::from_rgba_unmultiplied(220, 38, 38, 22),
                segment_bg: Color32::from_rgb(228, 228, 232),
                segment_active: Color32::from_rgb(255, 255, 255),
            },
        }
    }
}

pub fn apply_theme(ctx: &egui::Context, mode: ThemeMode) -> Palette {
    let pal = Palette::for_mode(mode);
    let mut style = Style::default();
    let mut visuals = match mode {
        ThemeMode::Dark => Visuals::dark(),
        ThemeMode::Light => Visuals::light(),
    };
    visuals.window_fill = pal.window_bg;
    visuals.panel_fill = pal.window_bg;
    visuals.faint_bg_color = pal.card_bg_subtle;
    visuals.extreme_bg_color = pal.segment_bg;
    visuals.window_corner_radius = CornerRadius::same(12);
    visuals.window_stroke = Stroke::new(1.0, pal.border);

    visuals.widgets.noninteractive.bg_fill = pal.card_bg;
    visuals.widgets.noninteractive.bg_stroke = Stroke::new(1.0, pal.border_subtle);
    visuals.widgets.noninteractive.fg_stroke = Stroke::new(1.0, pal.text_primary);
    visuals.widgets.noninteractive.corner_radius = CornerRadius::same(8);

    visuals.widgets.inactive.bg_fill = pal.card_bg_subtle;
    visuals.widgets.inactive.weak_bg_fill = pal.card_bg_subtle;
    visuals.widgets.inactive.bg_stroke = Stroke::new(1.0, pal.border);
    visuals.widgets.inactive.fg_stroke = Stroke::new(1.0, pal.text_primary);
    visuals.widgets.inactive.corner_radius = CornerRadius::same(7);

    visuals.widgets.hovered.bg_fill = pal.segment_active;
    visuals.widgets.hovered.weak_bg_fill = pal.segment_active;
    visuals.widgets.hovered.bg_stroke = Stroke::new(1.0, pal.accent);
    visuals.widgets.hovered.fg_stroke = Stroke::new(1.0, pal.text_primary);
    visuals.widgets.hovered.corner_radius = CornerRadius::same(7);

    visuals.widgets.active.bg_fill = pal.accent;
    visuals.widgets.active.weak_bg_fill = pal.accent;
    visuals.widgets.active.bg_stroke = Stroke::new(1.0, pal.accent);
    visuals.widgets.active.fg_stroke = Stroke::new(1.0, Color32::WHITE);
    visuals.widgets.active.corner_radius = CornerRadius::same(7);

    visuals.selection.bg_fill = pal.accent;
    visuals.selection.stroke = Stroke::new(1.0, Color32::WHITE);

    style.visuals = visuals;
    style.spacing.item_spacing = egui::vec2(10.0, 8.0);
    style.spacing.button_padding = egui::vec2(12.0, 6.0);
    style.spacing.window_margin = Margin::same(0);
    ctx.set_style(style);
    pal
}

pub fn card_frame(pal: Palette) -> egui::Frame {
    egui::Frame::new()
        .fill(pal.card_bg)
        .stroke(Stroke::new(1.0, pal.border_subtle))
        .corner_radius(CornerRadius::same(10))
        .inner_margin(Margin::symmetric(16, 14))
}

pub fn pill_badge(ui: &mut egui::Ui, text: &str, fg: Color32, bg: Color32) {
    egui::Frame::new()
        .fill(bg)
        .corner_radius(CornerRadius::same(12))
        .inner_margin(Margin::symmetric(9, 3))
        .show(ui, |ui| {
            ui.label(egui::RichText::new(text).size(11.5).strong().color(fg));
        });
}
