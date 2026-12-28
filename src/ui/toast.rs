//! A short-lived notice at the bottom of the screen, so that an action which
//! closes its window can still say what happened.

use std::path::PathBuf;
use std::time::Duration;

use gpui::{
    App, Bounds, Context, Window, WindowBounds, WindowKind, WindowOptions, div, point, prelude::*,
    px, rgb, size,
};
use image::RgbaImage;

use super::{ACCENT, BACKGROUND, TEXT};
use crate::app::{self, AppState};
use crate::clipboard::lock;
use crate::i18n::tr;
use crate::imaging;

const LIFETIME: Duration = Duration::from_millis(2600);

struct Toast {
    message: String,
    /// Clicking the notice shows this file in its folder.
    path: Option<PathBuf>,
}

impl Render for Toast {
    fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        let path = self.path.clone();
        div()
            .id("toast")
            .size_full()
            .flex()
            .items_center()
            .justify_center()
            .px_3()
            .rounded_md()
            .border_1()
            .border_color(rgb(ACCENT))
            .bg(rgb(BACKGROUND))
            .text_sm()
            .text_color(rgb(TEXT))
            .cursor_pointer()
            .on_click(move |_, window, cx| {
                if let Some(path) = &path {
                    cx.reveal_path(path);
                }
                window.remove_window();
            })
            .child(self.message.clone())
    }
}

pub fn show(message: String, path: Option<PathBuf>, cx: &mut App) {
    let window_size = size(px(480.0), px(44.0));
    let bounds = cx
        .displays()
        .first()
        .map(|display| {
            let screen = display.bounds();
            Bounds {
                origin: point(
                    screen.origin.x + (screen.size.width - window_size.width) / 2.0,
                    screen.origin.y + screen.size.height - px(120.0),
                ),
                size: window_size,
            }
        })
        .unwrap_or_else(|| Bounds::centered(None, window_size, cx));
    let options = WindowOptions {
        window_bounds: Some(WindowBounds::Windowed(bounds)),
        titlebar: None,
        kind: WindowKind::PopUp,
        // Never take the keyboard away from what the person is doing.
        focus: false,
        is_movable: false,
        is_resizable: false,
        ..Default::default()
    };
    app::open(
        cx,
        options,
        move |_, cx| cx.new(|_| Toast { message, path }),
        |handle, cx| {
            cx.spawn(async move |cx| {
                cx.background_executor().timer(LIFETIME).await;
                let _ = handle.update(cx, |_, window, _| window.remove_window());
            })
            .detach();
        },
    );
}

/// Save to the pictures folder in the chosen format, and say where it went.
pub fn save_image(image: &RgbaImage, cx: &mut App) {
    let format = lock(&cx.global::<AppState>().store)
        .setting("format")
        .unwrap_or_else(|| "png".into());
    let folder = dirs::picture_dir()
        .or_else(dirs::home_dir)
        .unwrap_or_default()
        .join("DreamScreenshot");
    let (message, path) = match imaging::save(image, &folder, &format) {
        Ok(path) => {
            log::info!("saved {}", path.display());
            let name = path.file_name().unwrap_or_default().to_string_lossy().into_owned();
            (format!("{} {name}", tr("Saved, click to show:", "已保存，点击查看：")), Some(path))
        }
        Err(error) => {
            log::error!("save failed: {error}");
            (format!("{}: {error}", tr("Save failed", "保存失败")), None)
        }
    };
    cx.defer(move |cx| show(message, path, cx));
}
