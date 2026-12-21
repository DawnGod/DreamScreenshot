#![cfg_attr(target_os = "windows", windows_subsystem = "windows")]
mod app;
mod annotation;
mod clipboard;
mod db;
mod editor;
mod models;
#[cfg(windows)]
mod native_overlay;
#[cfg(windows)]
mod hotkey;
mod ocr;
mod screenshot;
mod selection;
#[cfg(windows)]
mod win32;

fn main() -> eframe::Result<()> {
    #[cfg(windows)]
    win32::initialize_process_dpi_awareness();

    let options = eframe::NativeOptions {
        viewport: eframe::egui::ViewportBuilder::default()
            .with_inner_size([1280.0, 820.0])
            .with_min_inner_size([960.0, 640.0]),
        ..Default::default()
    };
    eframe::run_native(
        "DreamScreenshot",
        options,
        Box::new(|cc| Ok(Box::new(app::DreamScreenshot::new(cc)))),
    )
}
