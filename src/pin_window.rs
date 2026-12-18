use anyhow::{Context as _, Result};
use gpui::{
    div, img, point, prelude::*, px, rgb, size, Bounds, Context, ObjectFit, Render, ScrollWheelEvent, Window,
    WindowBounds, WindowKind, WindowOptions,
};
use std::path::PathBuf;

use crate::image_document::ImageDocument;

gpui::actions!(pin_window_actions, [
    ClosePinnedImage,
    RotatePinnedClockwise,
    RotatePinnedCounterClockwise,
    FlipPinnedHorizontal,
    FlipPinnedVertical,
]);

#[derive(Debug, Clone, Copy)]
enum ImageTransform {
    RotateClockwise,
    RotateCounterClockwise,
    FlipHorizontal,
    FlipVertical,
}

struct PinnedImageWindow {
    // Keep the document alive so generated preview files are not deleted.
    _document: ImageDocument,
    preview_path: PathBuf,
    scale: f32,
    opacity: f32,
    status: Option<String>,
}

impl PinnedImageWindow {
    fn transform(&mut self, operation: ImageTransform, cx: &mut Context<Self>) {
        let source = self._document.image();
        let transformed = match operation {
            ImageTransform::RotateClockwise => source.rotate90(),
            ImageTransform::RotateCounterClockwise => source.rotate270(),
            ImageTransform::FlipHorizontal => source.fliph(),
            ImageTransform::FlipVertical => source.flipv(),
        };

        match ImageDocument::from_derived(transformed, self._document.id) {
            Ok(document) => {
                if let Some(path) = document.preview_path() {
                    self.preview_path = path.to_path_buf();
                    self._document = document;
                    self.status = None;
                } else {
                    self.status = Some("无法生成贴图预览。".to_owned());
                }
            }
            Err(error) => {
                self.status = Some(format!("图像变换失败：{error:#}"));
            }
        }
        cx.notify();
    }

    fn rotate_clockwise(&mut self, _: &RotatePinnedClockwise, _window: &mut Window, cx: &mut Context<Self>) {
        self.transform(ImageTransform::RotateClockwise, cx);
    }

    fn rotate_counter_clockwise(&mut self, _: &RotatePinnedCounterClockwise, _window: &mut Window, cx: &mut Context<Self>) {
        self.transform(ImageTransform::RotateCounterClockwise, cx);
    }

    fn flip_horizontal(&mut self, _: &FlipPinnedHorizontal, _window: &mut Window, cx: &mut Context<Self>) {
        self.transform(ImageTransform::FlipHorizontal, cx);
    }

    fn flip_vertical(&mut self, _: &FlipPinnedVertical, _window: &mut Window, cx: &mut Context<Self>) {
        self.transform(ImageTransform::FlipVertical, cx);
    }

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
            .on_action(cx.listener(|this, _: &RotatePinnedClockwise, window, cx| {
                this.rotate_clockwise(&RotatePinnedClockwise, window, cx);
            }))
            .on_action(cx.listener(|this, _: &RotatePinnedCounterClockwise, window, cx| {
                this.rotate_counter_clockwise(&RotatePinnedCounterClockwise, window, cx);
            }))
            .on_action(cx.listener(|this, _: &FlipPinnedHorizontal, window, cx| {
                this.flip_horizontal(&FlipPinnedHorizontal, window, cx);
            }))
            .on_action(cx.listener(|this, _: &FlipPinnedVertical, window, cx| {
                this.flip_vertical(&FlipPinnedVertical, window, cx);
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
                                    .id("pin-rotate-left")
                                    .px(px(8.0))
                                    .py(px(5.0))
                                    .rounded(px(5.0))
                                    .bg(rgb(0x343b48))
                                    .cursor_pointer()
                                    .on_click(cx.listener(|this, _, _, cx| {
                                        this.transform(ImageTransform::RotateCounterClockwise, cx);
                                    }))
                                    .child("↶"),
                            )
                            .child(
                                div()
                                    .id("pin-rotate-right")
                                    .px(px(8.0))
                                    .py(px(5.0))
                                    .rounded(px(5.0))
                                    .bg(rgb(0x343b48))
                                    .cursor_pointer()
                                    .on_click(cx.listener(|this, _, _, cx| {
                                        this.transform(ImageTransform::RotateClockwise, cx);
                                    }))
                                    .child("↷"),
                            )
                            .child(
                                div()
                                    .id("pin-flip-horizontal")
                                    .px(px(8.0))
                                    .py(px(5.0))
                                    .rounded(px(5.0))
                                    .bg(rgb(0x343b48))
                                    .cursor_pointer()
                                    .on_click(cx.listener(|this, _, _, cx| {
                                        this.transform(ImageTransform::FlipHorizontal, cx);
                                    }))
                                    .child("↔"),
                            )
                            .child(
                                div()
                                    .id("pin-flip-vertical")
                                    .px(px(8.0))
                                    .py(px(5.0))
                                    .rounded(px(5.0))
                                    .bg(rgb(0x343b48))
                                    .cursor_pointer()
                                    .on_click(cx.listener(|this, _, _, cx| {
                                        this.transform(ImageTransform::FlipVertical, cx);
                                    }))
                                    .child("↕"),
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
            .when_some(self.status.clone(), |root, status| {
                root.child(
                    div()
                        .absolute()
                        .left(px(8.0))
                        .top(px(8.0))
                        .px(px(10.0))
                        .py(px(6.0))
                        .rounded(px(6.0))
                        .bg(gpui::rgba(0x5b2d35e8))
                        .text_color(rgb(0xffffff))
                        .child(status),
                )
            })
    }
}

struct PinnedTextWindow {
    text: String,
    scale: f32,
    opacity: f32,
    color: Option<u32>,
}

impl PinnedTextWindow {
    fn close(&mut self, _: &ClosePinnedImage, window: &mut Window, _cx: &mut Context<Self>) {
        window.remove_window();
    }

    fn parse_color(text: &str) -> Option<u32> {
        let value = text.trim();
        let hex = value.strip_prefix('#').unwrap_or(value);
        if hex.len() == 6 && hex.bytes().all(|byte| byte.is_ascii_hexdigit()) {
            return u32::from_str_radix(hex, 16).ok();
        }

        let inner = value.strip_prefix("rgb(")?.strip_suffix(')')?;
        let mut channels = inner.split(',').map(str::trim);
        let red = channels.next()?.parse::<u8>().ok()?;
        let green = channels.next()?.parse::<u8>().ok()?;
        let blue = channels.next()?.parse::<u8>().ok()?;
        if channels.next().is_some() {
            return None;
        }
        Some((u32::from(red) << 16) | (u32::from(green) << 8) | u32::from(blue))
    }
}

impl Render for PinnedTextWindow {
    fn render(&mut self, _window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let text = self.text.clone();
        let scale = self.scale;
        let opacity = self.opacity;
        let color = self.color;
        let background = color.map(rgb).unwrap_or(rgb(0x202631));
        let foreground = color.map(|value| {
            let red = (value >> 16) & 0xff;
            let green = (value >> 8) & 0xff;
            let blue = value & 0xff;
            if red * 299 + green * 587 + blue * 114 > 140_000 {
                rgb(0x17191f)
            } else {
                rgb(0xffffff)
            }
        }).unwrap_or(rgb(0xf0f2f6));

        div()
            .size_full()
            .relative()
            .key_context("DreamScreenshotPinnedImage")
            .on_action(cx.listener(|this, action: &ClosePinnedImage, window, cx| {
                this.close(action, window, cx);
            }))
            .bg(background)
            .child(
                div()
                    .size_full()
                    .p(px(18.0))
                    .overflow_hidden()
                    .text_size(px(18.0 * scale))
                    .text_color(foreground)
                    .opacity(opacity)
                    .on_scroll_wheel(cx.listener(|this, event: &ScrollWheelEvent, _window, cx| {
                        let delta = event.delta.pixel_delta(px(16.0)).y;
                        if event.modifiers.control {
                            if delta < px(0.0) {
                                this.opacity = (this.opacity - 0.08).max(0.15);
                            } else if delta > px(0.0) {
                                this.opacity = (this.opacity + 0.08).min(1.0);
                            }
                        } else if delta < px(0.0) {
                            this.scale = (this.scale * 1.1).min(4.0);
                        } else if delta > px(0.0) {
                            this.scale = (this.scale / 1.1).max(0.5);
                        }
                        cx.notify();
                    }))
                    .child(text),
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
                            .child(div().text_size(px(11.0)).child(format!("{:.0}%", opacity * 100.0)))
                            .child(
                                div()
                                    .id("pin-text-copy")
                                    .px(px(8.0))
                                    .py(px(5.0))
                                    .rounded(px(5.0))
                                    .bg(rgb(0x343b48))
                                    .cursor_pointer()
                                    .on_click(cx.listener(|this, _, _, cx| {
                                        if let Err(error) = crate::clipboard::write_text(&this.text) {
                                            eprintln!("Failed to copy pinned text: {error:#}");
                                        }
                                        cx.notify();
                                    }))
                                    .child("复制文本"),
                            ),
                    )
                    .child(
                        div()
                            .id("pin-text-close")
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
            )
    }
}

pub fn open_text<T: 'static>(text: String, cx: &mut Context<T>) -> Result<()> {
    anyhow::ensure!(!text.trim().is_empty(), "clipboard text is empty");
    let color = PinnedTextWindow::parse_color(&text);
    let line_count = text.lines().count().max(1) as f32;
    let longest_line = text.lines().map(|line| line.chars().count()).max().unwrap_or(1) as f32;
    let width = (longest_line * 9.0 + 56.0).clamp(320.0, 760.0);
    let height = (line_count * 24.0 + 92.0).clamp(160.0, 640.0);
    let bounds = Bounds::new(point(px(140.0), px(140.0)), size(px(width), px(height)));

    let _window = cx.open_window(
        WindowOptions::default()
            .window_bounds(WindowBounds::Windowed(bounds))
            .kind(WindowKind::PopUp),
        move |_, cx| {
            cx.new(|_| PinnedTextWindow {
                text,
                scale: 1.0,
                opacity: 1.0,
                color,
            })
        },
    )?;
    Ok(())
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
                status: None,
            })
        },
    )?;

    Ok(())
}
