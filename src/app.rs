use gpui::*;
use image::DynamicImage;
use std::path::PathBuf;
use uuid::Uuid;

use crate::{
    annotation::{Annotation, AnnotationKind, Point as AnnotationPoint},
    capture,
    document::ImageDocument,
    hotkey::{self, GlobalHotkey},
    overlay,
};

const PAGE_PADDING: f32 = 18.0;
const PREVIEW_TOP: f32 = 242.0;
const PREVIEW_BOTTOM: f32 = 18.0;

actions!(dream_screenshot, [CopyImage]);

pub struct DreamScreenshotApp {
    selected_tab: usize,
    document: Option<ImageDocument>,
    preview_path: Option<PathBuf>,
    status: String,
    crop_mode: bool,
    selection_start: Option<(f32, f32)>,
    selection_end: Option<(f32, f32)>,
    annotation_text: String,
    text_focus: FocusHandle,
}

impl DreamScreenshotApp {
    pub fn new(cx: &mut Context<Self>) -> Self {
        let (sender, receiver) = async_channel::unbounded();
        cx.bind_keys([KeyBinding::new("ctrl-c", CopyImage, Some("DreamScreenshot"))]);
        if let Err(error) = hotkey::start_global_hotkeys(sender) {
            eprintln!("DreamScreenshot: unable to start global hotkeys: {error:#}");
        }

        cx.spawn(async move |this, cx| {
            while let Ok(hotkey) = receiver.recv().await {
                if this
                    .update(cx, |view, window, cx| view.handle_hotkey(hotkey, window, cx))
                    .is_err()
                {
                    break;
                }
            }
        })
        .detach();

        Self {
            selected_tab: 0,
            document: None,
            preview_path: None,
            status: "按 F1 截取整个虚拟桌面，拖动图片可裁剪；F3 贴图，F4 切换鼠标穿透。".into(),
            crop_mode: false,
            selection_start: None,
            selection_end: None,
            annotation_text: "标注文字".into(),
            text_focus: cx.focus_handle(),
        }
    }

    fn copy_action(&mut self, _: &CopyImage, _window: &mut Window, cx: &mut Context<Self>) {
        self.copy_image(cx);
    }

    fn handle_hotkey(
        &mut self,
        hotkey: GlobalHotkey,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        match hotkey {
            GlobalHotkey::Capture => self.capture_desktop(cx),
            GlobalHotkey::PinLatest => self.pin_latest(cx),
        }
        let _ = window;
    }

    fn capture_desktop(&mut self, cx: &mut Context<Self>) {
        match capture::capture_virtual_desktop()
            .and_then(|desktop| ImageDocument::new(desktop.image))
        {
            Ok(document) => {
                self.set_document(document);
                self.status = "截图完成。拖动图片区域裁剪，或添加标注后复制、保存、贴图。".into();
            }
            Err(error) => self.status = format!("截图失败：{error:#}"),
        }
        cx.notify();
    }

    fn set_document(&mut self, document: ImageDocument) {
        match persist_preview(&document) {
            Ok(path) => {
                self.preview_path = Some(path);
                self.document = Some(document);
                self.crop_mode = false;
                self.selection_start = None;
                self.selection_end = None;
            }
            Err(error) => {
                self.status = format!("生成图片预览失败：{error:#}");
            }
        }
    }

    fn add_rectangle(&mut self, cx: &mut Context<Self>) {
        let Some(document) = &mut self.document else {
            self.status = "请先按 F1 截图。".into();
            cx.notify();
            return;
        };
        let width = document.base_image().width() as f32;
        let height = document.base_image().height() as f32;
        document.add_annotation(Annotation::new(
            AnnotationKind::Rectangle {
                x: width * 0.12,
                y: height * 0.12,
                width: width * 0.45,
                height: height * 0.34,
            },
            "#ff3b30",
            (width.min(height) / 500.0).max(2.0),
        ));
        self.refresh_preview();
        self.status = "已添加矩形标注。".into();
        cx.notify();
    }

    fn add_arrow(&mut self, cx: &mut Context<Self>) {
        let Some(document) = &mut self.document else {
            self.status = "请先按 F1 截图。".into();
            cx.notify();
            return;
        };
        let width = document.base_image().width() as f32;
        let height = document.base_image().height() as f32;
        document.add_annotation(Annotation::new(
            AnnotationKind::Arrow {
                from_x: width * 0.18,
                from_y: height * 0.78,
                to_x: width * 0.72,
                to_y: height * 0.28,
            },
            "#ffcc00",
            (width.min(height) / 500.0).max(3.0),
        ));
        self.refresh_preview();
        self.status = "已添加箭头标注。".into();
        cx.notify();
    }

    fn add_text(&mut self, cx: &mut Context<Self>) {
        let annotation_text = self.annotation_text.trim().to_owned();
        if annotation_text.is_empty() {
            self.status = "请先输入标注文字。".into();
            cx.notify();
            return;
        }
        let Some(document) = &mut self.document else {
            self.status = "请先按 F1 截图。".into();
            cx.notify();
            return;
        };
        let width = document.base_image().width() as f32;
        let height = document.base_image().height() as f32;
        document.add_annotation(Annotation::new(
            AnnotationKind::Text {
                x: width * 0.12,
                y: height * 0.55,
                text: annotation_text.clone(),
                font_size: (width.min(height) / 24.0).clamp(18.0, 64.0),
            },
            "#ff3b30",
            1.0,
        ));
        self.refresh_preview();
        self.status = format!("已添加文字标注：{annotation_text}");
        cx.notify();
    }

    fn add_freehand(&mut self, cx: &mut Context<Self>) {
        let Some(document) = &mut self.document else {
            self.status = "请先按 F1 截图。".into();
            cx.notify();
            return;
        };
        let width = document.base_image().width() as f32;
        let height = document.base_image().height() as f32;
        document.add_annotation(Annotation::new(
            AnnotationKind::Freehand {
                points: vec![
                    AnnotationPoint { x: width * 0.12, y: height * 0.72 },
                    AnnotationPoint { x: width * 0.20, y: height * 0.62 },
                    AnnotationPoint { x: width * 0.28, y: height * 0.69 },
                    AnnotationPoint { x: width * 0.36, y: height * 0.54 },
                    AnnotationPoint { x: width * 0.44, y: height * 0.60 },
                ],
            },
            "#00d084",
            (width.min(height) / 500.0).max(3.0),
        ));
        self.refresh_preview();
        self.status = "已添加画笔笔迹。".into();
        cx.notify();
    }

    fn clear_annotations(&mut self, cx: &mut Context<Self>) {
        if let Some(document) = &mut self.document {
            document.clear_annotations();
            self.refresh_preview();
            self.status = "已清除所有标注。".into();
        } else {
            self.status = "请先按 F1 截图。".into();
        }
        cx.notify();
    }

    fn refresh_preview(&mut self) {
        if let Some(document) = &self.document {
            match persist_preview(document) {
                Ok(path) => self.preview_path = Some(path),
                Err(error) => self.status = format!("刷新预览失败：{error:#}"),
            }
        }
    }

    fn copy_image(&mut self, cx: &mut Context<Self>) {
        let Some(document) = &self.document else {
            self.status = "请先按 F1 截图。".into();
            cx.notify();
            return;
        };
        match document.copy_to_clipboard() {
            Ok(()) => self.status = "已复制最终合成图片（包含全部标注）到剪贴板。".into(),
            Err(error) => self.status = format!("复制失败：{error:#}"),
        }
        cx.notify();
    }

    fn save_image(&mut self, cx: &mut Context<Self>) {
        let Some(document) = &self.document else {
            self.status = "请先按 F1 截图。".into();
            cx.notify();
            return;
        };

        let base = dirs::picture_dir()
            .or_else(dirs::document_dir)
            .unwrap_or_else(std::env::temp_dir)
            .join("DreamScreenshot");
        let file_name = format!(
            "Screenshot-{}.png",
            chrono::Local::now().format("%Y%m%d-%H%M%S")
        );
        let path = base.join(file_name);

        match document.save_png(&path) {
            Ok(()) => self.status = format!("已保存最终合成图片：{}", path.display()),
            Err(error) => self.status = format!("保存失败：{error:#}"),
        }
        cx.notify();
    }

    fn pin_latest(&mut self, cx: &mut Context<Self>) {
        let Some(document) = &self.document else {
            self.status = "没有可贴图的截图。请先按 F1。".into();
            cx.notify();
            return;
        };
        let path = match persist_preview(document) {
            Ok(path) => path,
            Err(error) => {
                self.status = format!("生成贴图图片失败：{error:#}");
                cx.notify();
                return;
            }
        };

        let bounds = WindowBounds::Windowed(Bounds::centered(
            None,
            size(px(720.0), px(480.0)),
            cx,
        ));
        let result = cx.open_window(
            WindowOptions {
                window_bounds: Some(bounds),
                kind: WindowKind::Floating,
                ..Default::default()
            },
            |window, cx| {
                if let Err(error) = overlay::register_pinned_window(window) {
                    eprintln!("DreamScreenshot: unable to register pinned window: {error:#}");
                }
                cx.new(|_| PinnedImageView { image_path: path })
            },
        );

        match result {
            Ok(_) => self.status = "已创建置顶贴图窗口。F4 可切换鼠标穿透。".into(),
            Err(error) => self.status = format!("创建贴图窗口失败：{error:#}"),
        }
        cx.notify();
    }

    fn toggle_crop_mode(&mut self, cx: &mut Context<Self>) {
        if self.document.is_none() {
            self.status = "请先按 F1 截图。".into();
        } else {
            self.crop_mode = !self.crop_mode;
            self.selection_start = None;
            self.selection_end = None;
            self.status = if self.crop_mode {
                "裁剪模式已开启：在图片上按住鼠标左键拖动选区，松开后裁剪。".into()
            } else {
                "裁剪模式已关闭。".into()
            };
        }
        cx.notify();
    }

    fn pointer_to_image(&self, position: gpui::Point<Pixels>, window: &Window) -> Option<(f32, f32)> {
        let document = self.document.as_ref()?;
        let image_width = document.base_image().width() as f32;
        let image_height = document.base_image().height() as f32;

        let window_size = window.bounds().size;
        let panel_width = window_size.width.0 - PAGE_PADDING * 2.0;
        let panel_height = window_size.height.0 - PREVIEW_TOP - PREVIEW_BOTTOM;
        if panel_width <= 0.0 || panel_height <= 0.0 {
            return None;
        }

        let local_x = position.x.0 - PAGE_PADDING;
        let local_y = position.y.0 - PREVIEW_TOP;
        if local_x < 0.0 || local_y < 0.0 || local_x > panel_width || local_y > panel_height {
            return None;
        }

        let scale = (panel_width / image_width).min(panel_height / image_height);
        if !scale.is_finite() || scale <= 0.0 {
            return None;
        }

        let rendered_width = image_width * scale;
        let rendered_height = image_height * scale;
        let offset_x = (panel_width - rendered_width) / 2.0;
        let offset_y = (panel_height - rendered_height) / 2.0;
        let image_x = (local_x - offset_x) / scale;
        let image_y = (local_y - offset_y) / scale;

        if image_x < 0.0 || image_y < 0.0 || image_x >= image_width || image_y >= image_height {
            return None;
        }
        Some((image_x, image_y))
    }

    fn begin_crop(&mut self, position: gpui::Point<Pixels>, window: &Window, cx: &mut Context<Self>) {
        if !self.crop_mode {
            return;
        }
        self.selection_start = self.pointer_to_image(position, window);
        self.selection_end = self.selection_start;
        cx.notify();
    }

    fn update_crop(&mut self, position: gpui::Point<Pixels>, window: &Window, cx: &mut Context<Self>) {
        if self.crop_mode && self.selection_start.is_some() {
            self.selection_end = self.pointer_to_image(position, window);
            cx.notify();
        }
    }

    fn finish_crop(&mut self, position: Point<Pixels>, window: &Window, cx: &mut Context<Self>) {
        if !self.crop_mode {
            return;
        }
        let Some(start) = self.selection_start.take() else {
            return;
        };
        let end = self.pointer_to_image(position, window).or(self.selection_end.take());
        self.selection_end = None;
        let Some(end) = end else {
            self.status = "裁剪选区无效，请在图片内容区域内拖动。".into();
            cx.notify();
            return;
        };

        let left = start.0.min(end.0).floor().max(0.0) as u32;
        let top = start.1.min(end.1).floor().max(0.0) as u32;
        let right = start.0.max(end.0).ceil() as u32;
        let bottom = start.1.max(end.1).ceil() as u32;
        let width = right.saturating_sub(left);
        let height = bottom.saturating_sub(top);

        if width < 2 || height < 2 {
            self.status = "裁剪区域太小，已取消。".into();
            cx.notify();
            return;
        }

        let Some(document) = &self.document else {
            return;
        };
        match document
            .rendered_image()
            .and_then(|image| crop_image(image, left, top, width, height))
            .and_then(ImageDocument::new)
        {
            Ok(document) => {
                self.set_document(document);
                self.status = format!("已裁剪为 {width} × {height} 像素。当前标注已合成到裁剪结果。");
            }
            Err(error) => self.status = format!("裁剪失败：{error:#}"),
        }
        cx.notify();
    }
}

impl Render for DreamScreenshotApp {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let preview = self.preview_path.clone();
        let has_image = self.document.is_some();
        let crop_mode = self.crop_mode;
        let selection_overlay: Option<AnyElement> = self
            .selection_start
            .zip(self.selection_end)
            .and_then(|(start, end)| {
                let document = self.document.as_ref()?;
                let panel_width = window.bounds().size.width.0 - PAGE_PADDING * 2.0;
                let panel_height = window.bounds().size.height.0 - PREVIEW_TOP - PREVIEW_BOTTOM;
                let image_width = document.base_image().width() as f32;
                let image_height = document.base_image().height() as f32;
                let scale = (panel_width / image_width).min(panel_height / image_height);
                if !scale.is_finite() || scale <= 0.0 {
                    return None;
                }
                let offset_x = (panel_width - image_width * scale) / 2.0;
                let offset_y = (panel_height - image_height * scale) / 2.0;
                let left = offset_x + start.0.min(end.0) * scale;
                let top = offset_y + start.1.min(end.1) * scale;
                let width = (end.0 - start.0).abs() * scale;
                let height = (end.1 - start.1).abs() * scale;
                Some(
                    div()
                        .absolute()
                        .left(px(left))
                        .top(px(top))
                        .w(px(width.max(1.0)))
                        .h(px(height.max(1.0)))
                        .border_2()
                        .border_color(rgb(0x69a7ff))
                        .into_any_element(),
                )
            });

        let image_content: AnyElement = if let Some(path) = preview {
            img(path)
                .size_full()
                .object_fit(ObjectFit::Contain)
                .into_any_element()
        } else {
            div()
                .flex()
                .flex_col()
                .items_center()
                .justify_center()
                .gap(px(12.0))
                .text_color(rgb(0x798397))
                .child(div().text_size(px(22.0)).child("DreamScreenshot"))
                .child("按 F1 或点击“截图”开始。支持多显示器虚拟桌面截图。")
                .into_any_element()
        };

        let preview_area = div()
            .id("image-preview-area")
            .relative()
            .flex_1()
            .w_full()
            .min_h(px(260.0))
            .rounded(px(12.0))
            .border_1()
            .border_color(if crop_mode { rgb(0x69a7ff) } else { rgb(0x3a414d) })
            .bg(rgb(0x11151c))
            .overflow_hidden()
            .child(image_content)
            .when_some(selection_overlay, |element, overlay| element.child(overlay))
            .on_mouse_down(
                MouseButton::Left,
                cx.listener(|this, event: &MouseDownEvent, window, cx| {
                    this.begin_crop(event.position, window, cx);
                }),
            )
            .on_mouse_move(cx.listener(|this, event: &MouseMoveEvent, window, cx| {
                this.update_crop(event.position, window, cx);
            }))
            .on_mouse_up(
                MouseButton::Left,
                cx.listener(|this, event: &MouseUpEvent, window, cx| {
                    this.finish_crop(event.position, window, cx);
                }),
            );

        div()
            .key_context("DreamScreenshot")
            .on_action(cx.listener(Self::copy_action))
            .flex()
            .flex_col()
            .size_full()
            .p(px(PAGE_PADDING))
            .gap(px(8.0))
            .bg(rgb(0x17191f))
            .text_color(rgb(0xe8eaf0))
            .child(
                div()
                    .h(px(56.0))
                    .flex()
                    .items_center()
                    .justify_between()
                    .border_b_1()
                    .border_color(rgb(0x30343d))
                    .child(
                        div()
                            .text_size(px(20.0))
                            .font_weight(FontWeight::BOLD)
                            .child("DreamScreenshot"),
                    )
                    .child(
                        div()
                            .text_color(rgb(0x8f9bad))
                            .text_size(px(12.0))
                            .child("F1 截图  ·  Ctrl+C 复制  ·  F3 贴图  ·  F4 穿透"),
                    ),
            )
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap(px(8.0))
                    .child(tool_button("截图 F1", has_image, cx.listener(|this, _, _, cx| this.capture_desktop(cx))))
                    .child(tool_button("裁剪", crop_mode, cx.listener(|this, _, _, cx| this.toggle_crop_mode(cx))))
                    .child(tool_button("复制 Ctrl+C", has_image, cx.listener(|this, _, _, cx| this.copy_image(cx))))
                    .child(tool_button("保存 PNG", has_image, cx.listener(|this, _, _, cx| this.save_image(cx))))
                    .child(tool_button("贴图 F3", has_image, cx.listener(|this, _, _, cx| this.pin_latest(cx)))),
            )
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap(px(8.0))
                    .child(tool_button("矩形", has_image, cx.listener(|this, _, _, cx| this.add_rectangle(cx))))
                    .child(tool_button("箭头", has_image, cx.listener(|this, _, _, cx| this.add_arrow(cx))))
                    .child(tool_button("文字", has_image, cx.listener(|this, _, _, cx| this.add_text(cx))))
                    .child(tool_button("画笔", has_image, cx.listener(|this, _, _, cx| this.add_freehand(cx))))
                    .child(tool_button("清除标注", has_image, cx.listener(|this, _, _, cx| this.clear_annotations(cx)))),
            )
            .child(
                div()
                    .id("annotation-text-input")
                    .key_context("AnnotationText")
                    .track_focus(&self.text_focus)
                    .w_full()
                    .h(px(36.0))
                    .px(px(10.0))
                    .flex()
                    .items_center()
                    .rounded(px(7.0))
                    .border_1()
                    .border_color(rgb(0x3a414d))
                    .bg(rgb(0x1d2028))
                    .text_color(rgb(0xe8eaf0))
                    .child(if self.annotation_text.is_empty() { "输入文字标注…".to_owned() } else { self.annotation_text.clone() })
                    .on_mouse_down(MouseButton::Left, cx.listener(|this, _, window, cx| {
                        window.focus(&this.text_focus, cx);
                    }))
                    .on_key_down(cx.listener(|this, event: &KeyDownEvent, window, cx| {
                        if !this.text_focus.is_focused(window) {
                            return;
                        }
                        match event.keystroke.key.as_str() {
                            "backspace" => { this.annotation_text.pop(); }
                            "enter" => { this.annotation_text.push('\\n'); }
                            _ => {
                                if !event.keystroke.modifiers.control {
                                    if let Some(text) = &event.keystroke.key_char {
                                        this.annotation_text.push_str(text);
                                    }
                                }
                            }
                        }
                        cx.notify();
                    })),
            )
            .child(
                div()
                    .h(px(24.0))
                    .text_size(px(12.0))
                    .text_color(rgb(0xaeb5c2))
                    .child(self.status.clone()),
            )
            .child(preview_area)
    }
}

fn tool_button(
    label: &'static str,
    enabled: bool,
    click: impl Fn(&ClickEvent, &mut Window, &mut App) + 'static,
) -> impl IntoElement {
    div()
        .id(label)
        .px(px(13.0))
        .py(px(9.0))
        .rounded(px(7.0))
        .bg(if enabled { rgb(0x354b70) } else { rgb(0x282d36) })
        .text_color(if enabled { rgb(0xffffff) } else { rgb(0x727b89) })
        .cursor_pointer()
        .on_click(click)
        .child(label)
}

fn persist_preview(document: &ImageDocument) -> anyhow::Result<PathBuf> {
    let path = std::env::temp_dir()
        .join("DreamScreenshot")
        .join(format!("preview-{}.png", Uuid::new_v4()));
    document.save_png(&path)?;
    Ok(path)
}

fn crop_image(image: DynamicImage, x: u32, y: u32, width: u32, height: u32) -> anyhow::Result<DynamicImage> {
    let right = x.checked_add(width).ok_or_else(|| anyhow::anyhow!("crop x overflow"))?;
    let bottom = y.checked_add(height).ok_or_else(|| anyhow::anyhow!("crop y overflow"))?;
    if right > image.width() || bottom > image.height() {
        anyhow::bail!("crop rectangle is outside image bounds");
    }
    Ok(image.crop_imm(x, y, width, height))
}

struct PinnedImageView {
    image_path: PathBuf,
}

impl Render for PinnedImageView {
    fn render(&mut self, _window: &mut Window, _cx: &mut Context<Self>) -> impl IntoElement {
        div()
            .size_full()
            .bg(rgb(0x11151c))
            .child(img(self.image_path.clone()).size_full().object_fit(ObjectFit::Contain))
    }
}
