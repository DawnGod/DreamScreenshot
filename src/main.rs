mod app;
mod annotation;
mod capture;
mod clipboard;
mod document;
mod hotkey;
mod ocr;
mod overlay;
mod storage;

use gpui::*;

fn main() {
    Application::new().run(|cx| {
        cx.open_window(WindowOptions::default(), |_, cx| {
            cx.new(|cx| app::DreamScreenshotApp::new(cx))
        })
        .expect("failed to open DreamScreenshot window");
        cx.activate(true);
    });
}
