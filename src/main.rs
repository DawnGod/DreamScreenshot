mod app;
mod annotation;
mod capture;
mod clipboard;
mod ocr;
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
