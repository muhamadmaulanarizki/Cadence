#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

#[path = "../gui/mod.rs"]
mod gui;

use eframe::egui;

fn main() -> eframe::Result<()> {
    let is_relaunch = std::env::args().any(|a| a == "--relaunch");
    let start_minimized = std::env::args().any(|a| a == "--minimized");
    let Some(single_instance) = stabil::win::tray::acquire_single_instance(is_relaunch) else {
        stabil::win::tray::signal_existing_instance();
        return Ok(());
    };

    let icon = eframe::icon_data::from_png_bytes(include_bytes!("../../assets/cadence.png"))
        .expect("Failed to load embedded Cadence icon");

    let options = eframe::NativeOptions {
        viewport: egui::ViewportBuilder::default()
            .with_title("Cadence")
            .with_icon(icon)
            .with_inner_size([840.0, 580.0])
            .with_min_inner_size([720.0, 500.0])
            .with_decorations(false)
            .with_transparent(true),
        ..Default::default()
    };

    let mut guard = Some(single_instance);
    eframe::run_native(
        "Cadence",
        options,
        Box::new(move |cc| {
            Ok(Box::new(gui::app::StabilApp::new(
                &cc.egui_ctx,
                guard.take(),
                start_minimized,
            )))
        }),
    )
}
