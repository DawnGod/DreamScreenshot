mod app;\nmod annotation;
mod clipboard;
mod db;
mod desktop;
mod models;
#[cfg(windows)]
mod native_overlay;
mod ocr;
mod screenshot;
mod selection;
#[cfg(windows)]
mod win32;

use gpui::{AppContext, Application, Bounds, WindowBounds, WindowOptions, px, size};

fn main() {
    #[cfg(windows)]
    win32::initialize_process_dpi_awareness();

    Application::new().run(|cx: &mut gpui::App| {
        let bounds = WindowBounds::Windowed(Bounds::centered(None, size(px(980.0), px(900.0)), cx));
        cx.open_window(WindowOptions { window_bounds: Some(bounds), ..Default::default() }, |_window, cx| {
            cx.new(|_cx| app::DreamScreenshot::default())
        }).expect("failed to open DreamScreenshot main window");
    });
}
