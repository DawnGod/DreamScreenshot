mod app;
mod clipboard;
mod db;
mod desktop;
mod models;
mod ocr;
mod screenshot;
mod selection;

use anyhow::Result;
use gpui::{AppContext, Application, Bounds, WindowBounds, WindowOptions, px, size};

fn main() -> Result<()> {
    Application::new().run(|cx: &mut gpui::App| {
        let bounds = WindowBounds::Windowed(Bounds::centered(None, size(px(980.0), px(900.0)), cx));
        cx.open_window(WindowOptions { window_bounds: Some(bounds), ..Default::default() }, |_window, cx| {
            cx.new(|_cx| app::DreamScreenshot::default())
        })?;
        Ok(())
    });
    Ok(())
}
