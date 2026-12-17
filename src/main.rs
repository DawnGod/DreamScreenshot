mod annotation;
mod app;
mod capture;
mod clipboard;
mod image_document;
mod ocr;
mod selection;
mod storage;

use gpui::{App, AppContext, QuitMode, WindowOptions};
use gpui_platform::application;

fn main() {
    application()
        .with_quit_mode(QuitMode::LastWindowClosed)
        .run(|cx: &mut App| {
            cx.open_window(WindowOptions::default(), |_, cx| {
                cx.new(|_| app::DreamScreenshotApp::default())
            })
            .expect("failed to open DreamScreenshot window");
        });
}
