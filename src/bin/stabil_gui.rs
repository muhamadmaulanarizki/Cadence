#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

#[path = "../gui/mod.rs"]
mod gui;

use eframe::egui;

fn main() -> eframe::Result<()> {
    let options = eframe::NativeOptions {
        viewport: egui::ViewportBuilder::default()
            .with_title("Cadence")
            .with_inner_size([840.0, 580.0])
            .with_min_inner_size([720.0, 500.0])
            .with_decorations(false)
            .with_transparent(true),
        ..Default::default()
    };

    eframe::run_native(
        "Cadence",
        options,
        Box::new(|_cc| Ok(Box::new(gui::app::StabilApp::new()))),
    )
}
