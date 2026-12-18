mod annotation;
mod app;
mod capture;
mod clipboard;
mod document;
mod hotkey;
mod ocr;
mod overlay;
mod selector;
mod storage;
mod text_range;

use gpui::prelude::*;
use gpui::{App, Bounds, WindowBounds, WindowOptions, px, size};
use gpui_platform::application;

fn main() {
    application().run(|cx: &mut App| {
        let bounds =
            WindowBounds::Windowed(Bounds::centered(None, size(px(1280.0), px(900.0)), cx));
        cx.open_window(
            WindowOptions {
                window_bounds: Some(bounds),
                focus: true,
                ..Default::default()
            },
            |window, cx| cx.new(|cx| app::DreamScreenshotApp::new(window, cx)),
        )
        .detach_and_log_err(cx);
        cx.activate(true);
    });
}
