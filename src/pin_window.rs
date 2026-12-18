use anyhow::{Context as _, Result};
use gpui::{
    div, img, point, prelude::*, px, rgb, size, Bounds, Context, ObjectFit, Render, ScrollWheelEvent, Window,
    WindowBounds, WindowKind, WindowOptions,
};
use std::path::PathBuf;

use crate::image_document::ImageDocument;

gpui::actions!(pin_window_actions, [ClosePinnedImage]);

struct PinnedImageWindow {
    // Keep the document alive so generated preview files are not deleted.
    _document: ImageDocument,
    preview_path: PathBuf,
    scale: f32,
    opacity: f32,
}

impl PinnedImageWindow {
    fn close(&mut self, _: &ClosePinnedImage, window: &mut Window, _cx: &mut Context<Self>) {
        window.remove_window();
    }

    fn change_opacity(&mut self, delta: f32, cx: &mut Context<Self>) {
        self.opacity = (self.opacity + delta).clamp(0.15, 1.0);
        cx.notify();
    }
}

impl Render for PinnedImageWindow {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let preview = self.preview_path.clone();
        let scale = self.scale;
        let opacity = self.opacity;
        let viewport = window.viewport_size();
        let image_width = px(f32::from(viewport.width) * scale);
        let image_height = px(f32::from(viewport.height) * scale);

        div()
            .size_full()
            .relative()
            .key_context("DreamScreenshotPinnedImage")
            .on_action(cx.listener(|this, action: &ClosePinnedImage, window, cx| {
                this.close(action, window, cx);
            }))
            .bg(rgb(0x111318))
            .child(
                div()
                    .size_full()
                    .flex()
                    .items_center()
                    .justify_center()
                    .overflow_hidden()
                    .on_scroll_wheel(cx.listener(|this, event: &ScrollWheelEvent, _window, cx| {
                        let delta = event.delta.pixel_delta(px(16.0)).y;
                        if event.modifiers.control {
                            if delta < px(0.0) {
                                this.change_opacity(-0.08, cx);
                            } else if delta > px(0.0) {
                                this.change_opacity(0.08, cx);
                            }
                        } else {
                            if delta < px(0.0) {
                                this.scale = (this.scale * 1.12).min(5.0);
                            } else if delta > px(0.0) {
                                this.scale = (this.scale / 1.12).max(0.25);
                            }
                            cx.notify();
                        }
                    }))
                    .child(
                        div()
                            .w(image_width)
                            .h(image_height)
                            .flex()
                            .items_center()
                            .justify_center()
                            .child(
                                img(preview)
                                    .size_full()
                                    .object_fit(ObjectFit::Contain)
                                    .opacity(opacity),
                            ),
                    ),
            )
            .child(
                div()
                    .absolute()
                    .left(px(8.0))
                    .right(px(8.0))
                    .bottom(px(8.0))
                    .h(px(38.0))
                    .px(px(8.0))
                    .flex()
                    .items_center()
                    .justify_between()
                    .rounded(px(7.0))
                    .bg(gpui::rgba(0x17191fe8))
                    .text_color(rgb(0xffffff))
                    .child(
                        div()
                            .flex()
                            .gap(px(6.0))
                            .child(
                                div()
                                    .id("pin-zoom-out")
                                    .px(px(8.0))
                                    .py(px(5.0))
                                    .rounded(px(5.0))
                                    .bg(rgb(0x343b48))
                                    .cursor_pointer()
                                    .on_click(cx.listener(|this, _, _, cx| {
                                        this.scale = (this.scale / 1.12).max(0.25);
                                        cx.notify();
                                    }))
                                    .child("−"),
                            )
                            .child(
                                div()
                                    .id("pin-zoom-in")
                                    .px(px(8.0))
                                    .py(px(5.0))
                                    .rounded(px(5.0))
                                    .bg(rgb(0x343b48))
                                    .cursor_pointer()
                                    .on_click(cx.listener(|this, _, _, cx| {
                                        this.scale = (this.scale * 1.12).min(5.0);
                                        cx.notify();
                                    }))
                                    .child("+"),
                            )
                            .child(
                                div()
                                    .id("pin-zoom-reset")
                                    .px(px(8.0))
                                    .py(px(5.0))
                                    .rounded(px(5.0))
                                    .bg(rgb(0x343b48))
                                    .cursor_pointer()
                                    .on_click(cx.listener(|this, _, _, cx| {
                                        this.scale = 1.0;
                                        cx.notify();
                                    }))
                                    .child("重置"),
                            ),
                    )
                    .child(
                        div()
                            .flex()
                            .gap(px(6.0))
                            .child(
                                div()
                                    .id("pin-opacity-down")
                                    .px(px(8.0))
                                    .py(px(5.0))
                                    .rounded(px(5.0))
                                    .bg(rgb(0x343b48))
                                    .cursor_pointer()
                                    .on_click(cx.listener(|this, _, _, cx| {
                                        this.change_opacity(-0.1, cx);
                                    }))
                                    .child("透明 −"),
                            )
                            .child(
                                div()
                                    .text_size(px(11.0))
                                    .child(format!("{:.0}%", opacity * 100.0)),
                            )
                            .child(
                                div()
                                    .id("pin-opacity-up")
                                    .px(px(8.0))
                                    .py(px(5.0))
                                    .rounded(px(5.0))
                                    .bg(rgb(0x343b48))
                                    .cursor_pointer()
                                    .on_click(cx.listener(|this, _, _, cx| {
                                        this.change_opacity(0.1, cx);
                                    }))
                                    .child("透明 +"),
                            )
                            .child(
                                div()
                                    .id("pin-close")
                                    .px(px(8.0))
                                    .py(px(5.0))
                                    .rounded(px(5.0))
                                    .bg(rgb(0x633b43))
                                    .cursor_pointer()
                                    .on_click(cx.listener(|this, _, window, cx| {
                                        this.close(&ClosePinnedImage, window, cx);
                                    }))
                                    .child("关闭"),
                            ),
                    ),
            )
    }
}

/// Opens an independent popup window for the selected image. GPUI's PopUp
/// window kind stays above ordinary application windows, which is the key
/// interaction expected from a desktop pin.
pub fn open<T: 'static>(document: ImageDocument, cx: &mut Context<T>) -> Result<()> {
    let preview_path = document
        .preview_path()
        .context("the image document has no preview path")?
        .to_path_buf();

    let source_width = document.width() as f32;
    let source_height = document.height() as f32;
    let scale = (720.0 / source_width)
        .min(560.0 / source_height)
        .min(1.0);
    let window_width = (source_width * scale).max(240.0);
    let window_height = (source_height * scale).max(160.0);

    let bounds = Bounds::new(
        point(px(120.0), px(120.0)),
        size(px(window_width), px(window_height)),
    );

    let _window = cx.open_window(
        WindowOptions::default()
            .window_bounds(WindowBounds::Windowed(bounds))
            .kind(WindowKind::PopUp),
        move |_, cx| {
            cx.new(|_| PinnedImageWindow {
                _document: document,
                preview_path,
                scale: 1.0,
                opacity: 1.0,
            })
        },
    )?;

    Ok(())
}
