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
        let bounds = WindowBounds::Windowed(Bounds::centered(
            None,
            size(px(1280.0), px(900.0)),
            cx,
        ));
        cx.open_window(
            WindowOptions {
                window_bounds: Some(bounds),
                focus: true,
                ..Default::default()
            },
            |_, cx| cx.new(|cx| app::DreamScreenshotApp::new(cx)),
        )
        .expect("failed to open DreamScreenshot window");
        cx.activate(true);
    });
}
