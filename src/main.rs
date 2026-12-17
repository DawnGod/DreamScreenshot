mod annotation;
mod app;
mod capture;
mod capture_overlay;
mod clipboard;
mod image_document;
mod global_hotkey;
mod ocr;
mod pin_window;
mod selection;
mod storage;
mod text_entry;

use gpui::{App, AppContext, KeyBinding, QuitMode, WindowOptions};
use gpui_platform::application;
use text_entry::key_actions;

fn main() {
    application()
        .with_quit_mode(QuitMode::LastWindowClosed)
        .run(|cx: &mut App| {
            cx.bind_keys([
                KeyBinding::new("backspace", key_actions::Backspace, Some("DreamScreenshotAnnotationText")),
                KeyBinding::new("delete", key_actions::Delete, Some("DreamScreenshotAnnotationText")),
                KeyBinding::new("left", key_actions::Left, Some("DreamScreenshotAnnotationText")),
                KeyBinding::new("right", key_actions::Right, Some("DreamScreenshotAnnotationText")),
                KeyBinding::new("shift-left", key_actions::SelectLeft, Some("DreamScreenshotAnnotationText")),
                KeyBinding::new("shift-right", key_actions::SelectRight, Some("DreamScreenshotAnnotationText")),
                KeyBinding::new("ctrl-a", key_actions::SelectAll, Some("DreamScreenshotAnnotationText")),
                KeyBinding::new("ctrl-v", key_actions::Paste, Some("DreamScreenshotAnnotationText")),
                KeyBinding::new("ctrl-c", key_actions::Copy, Some("DreamScreenshotAnnotationText")),
                KeyBinding::new("ctrl-x", key_actions::Cut, Some("DreamScreenshotAnnotationText")),
                KeyBinding::new("ctrl-c", app::CopyImage, Some("DreamScreenshot")),
                KeyBinding::new("ctrl-s", app::SaveImage, Some("DreamScreenshot")),
                KeyBinding::new("ctrl-t", app::PinImage, Some("DreamScreenshot")),
                #[cfg(not(windows))]
                KeyBinding::new("f3", app::PasteImage, Some("DreamScreenshot")),
                #[cfg(not(windows))]
                KeyBinding::new("f1", app::StartCapture, Some("DreamScreenshot")),
                KeyBinding::new("escape", capture_overlay::CancelCapture, Some("DreamScreenshotCaptureOverlay")),
                KeyBinding::new("enter", capture_overlay::ConfirmCapture, Some("DreamScreenshotCaptureOverlay")),
            ]);

            cx.open_window(WindowOptions::default(), |_, cx| {
                let text_entry = cx.new(|cx| text_entry::AnnotationTextEntry::new(cx));
                cx.new(|cx| app::DreamScreenshotApp::with_text_entry(text_entry, cx))
            })
            .expect("failed to open DreamScreenshot window");
        });
}
