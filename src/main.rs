mod app;
mod clipboard;
mod db;
mod models;
mod ocr;
mod screenshot;
mod selection;

use anyhow::Result;
use gpui::{AppContext, Application, WindowOptions};

fn main() -> Result<()> {
    Application::new().run(|cx: &mut gpui::App| {
        cx.open_window(WindowOptions::default(), |_window, cx| {
            cx.new(|_cx| app::DreamScreenshot::default())
        })?;
        Ok(())
    });
    Ok(())
}
