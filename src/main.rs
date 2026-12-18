mod app;
mod annotation;
mod capture;
mod clipboard;
mod document;
mod ocr;
mod overlay;
mod storage;

use gpui::*;

fn main() {
    Application::new().run(|cx| {
        cx.open_window(WindowOptions::default(), |_, cx| {
            cx.new(|_| app::DreamScreenshotApp::default())
        })
        .expect("failed to open DreamScreenshot window");
    });
}
