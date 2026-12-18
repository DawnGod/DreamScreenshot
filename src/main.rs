mod annotation;
mod annotation_render;
mod app;
mod capture;
mod capture_overlay;
mod clipboard;
mod clipboard_watcher;
mod image_document;
mod global_hotkey;
mod ocr;
mod pin_window;
mod selection;
mod storage;
mod text_entry;

use gpui::{App, AppContext, Global, KeyBinding, MenuItem, QuitMode, WindowOptions};
use gpui_tray::{Icon, Tray};
use gpui_platform::application;
use text_entry::key_actions;

gpui::actions!(tray_actions, [ShowMainWindow, QuitApplication]);

struct DreamScreenshotTray(Tray);

impl Global for DreamScreenshotTray {}

#[cfg(windows)]
fn setup_tray(cx: &mut App) -> gpui_tray::Result<()> {
    let icon = dream_screenshot_icon()?;
    let tray = Tray::builder()
        .icon(icon)
        .title("DreamScreenshot")
        .tooltip("DreamScreenshot · F1 截图 · F3 贴图")
        .menu(|_| {
            vec![
                MenuItem::action("打开主窗口", ShowMainWindow),
                MenuItem::separator(),
                MenuItem::action("退出 DreamScreenshot", QuitApplication),
            ]
        })
        .on_activate(ShowMainWindow)
        .build(cx)?;

    cx.set_global(DreamScreenshotTray(tray));
    cx.on_action(show_main_window).on_action(quit_application);
    Ok(())
}

#[cfg(windows)]
fn show_main_window(_: &ShowMainWindow, cx: &mut App) {
    cx.activate(true);
}

#[cfg(windows)]
fn quit_application(_: &QuitApplication, cx: &mut App) {
    let tray = cx.global::<DreamScreenshotTray>().0.clone();
    if let Err(error) = tray.close(cx) {
        eprintln!("Failed to remove DreamScreenshot tray icon: {error}");
    }
    cx.quit();
}

#[cfg(windows)]
fn dream_screenshot_icon() -> gpui_tray::Result<Icon> {
    const SIZE: u32 = 32;
    let mut rgba = vec![0_u8; (SIZE * SIZE * 4) as usize];

    for y in 0..SIZE {
        for x in 0..SIZE {
            let offset = ((y * SIZE + x) * 4) as usize;
            let in_outer = (4..28).contains(&x) && (4..28).contains(&y);
            let in_inner = (9..23).contains(&x) && (9..23).contains(&y);
            let in_corner_cutout =
                ((x < 10 || x >= 22) && (y < 10 || y >= 22));

            if in_outer && !(in_inner && in_corner_cutout) {
                rgba[offset..offset + 4].copy_from_slice(&[36, 190, 170, 255]);
            }
            if (13..19).contains(&x) && (7..25).contains(&y)
                || (7..25).contains(&x) && (13..19).contains(&y)
            {
                rgba[offset..offset + 4].copy_from_slice(&[245, 248, 250, 255]);
            }
        }
    }

    Icon::from_rgba(rgba, SIZE, SIZE).build()
}

fn main() {
    application()
        .with_quit_mode(QuitMode::Explicit)
        .run(|cx: &mut App| {
            #[cfg(windows)]
            let tray_installed = match setup_tray(cx) {
                Ok(()) => true,
                Err(error) => {
                    eprintln!("Failed to create DreamScreenshot system tray icon: {error}");
                    false
                }
            };
            #[cfg(not(windows))]
            let tray_installed = false;

            if !tray_installed {
                // Without a working tray entry point, closing the last window
                // must still terminate the process instead of leaving it hidden.
                cx.set_quit_mode(QuitMode::LastWindowClosed);
            }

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
                KeyBinding::new("ctrl-c", capture_overlay::CopyCapture, Some("DreamScreenshotCaptureOverlay")),
                KeyBinding::new("ctrl-s", capture_overlay::SaveCapture, Some("DreamScreenshotCaptureOverlay")),
                KeyBinding::new("ctrl-t", capture_overlay::PinCapture, Some("DreamScreenshotCaptureOverlay")),
                KeyBinding::new("ctrl-a", capture_overlay::SelectAllCapture, Some("DreamScreenshotCaptureOverlay")),
                KeyBinding::new("ctrl-z", capture_overlay::UndoCapture, Some("DreamScreenshotCaptureOverlay")),
                KeyBinding::new("escape", pin_window::ClosePinnedImage, Some("DreamScreenshotPinnedImage")),
                KeyBinding::new("1", pin_window::RotatePinnedClockwise, Some("DreamScreenshotPinnedImage")),
                KeyBinding::new("2", pin_window::RotatePinnedCounterClockwise, Some("DreamScreenshotPinnedImage")),
                KeyBinding::new("3", pin_window::FlipPinnedHorizontal, Some("DreamScreenshotPinnedImage")),
                KeyBinding::new("4", pin_window::FlipPinnedVertical, Some("DreamScreenshotPinnedImage")),
            ]);

            cx.open_window(WindowOptions::default(), |window, cx| {
                // Closing the editor hides the app into the tray. The process
                // remains resident until the tray menu's explicit Exit action.
                window.on_window_should_close(cx, move |_, cx| {
                    if tray_installed {
                        cx.hide();
                        false
                    } else {
                        true
                    }
                });

                let text_entry = cx.new(|cx| text_entry::AnnotationTextEntry::new(cx));
                cx.new(|cx| app::DreamScreenshotApp::with_text_entry(text_entry, cx))
            })
            .expect("failed to open DreamScreenshot window");
        });
}
