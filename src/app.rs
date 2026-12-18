use gpui::prelude::*;
use gpui::*;
use image::DynamicImage;
use std::{path::PathBuf, time::Duration};
use uuid::Uuid;

use crate::{
    annotation::{Annotation, AnnotationKind, Point as AnnotationPoint},
    capture,
    document::ImageDocument,
    hotkey::{self, GlobalHotkey},
    overlay, selector,
    text_range::{utf8_to_utf16_offset, utf16_to_utf8_offset},
};

const PAGE_PADDING: f32 = 18.0;
const PREVIEW_TOP: f32 = 246.0;
const PREVIEW_BOTTOM: f32 = 18.0;

actions!(
    dream_screenshot,
    [
        CopyImage,
        DeleteAnnotationCharacter,
        InsertAnnotationNewline
    ]
);

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum EditorTool {
    None,
    Crop,
    Rectangle,
    Arrow,
    Freehand,
    Text,
}

pub struct DreamScreenshotApp {
    document: Option<ImageDocument>,
    preview_path: Option<PathBuf>,
    status: String,
    capture_in_progress: bool,
    active_tool: EditorTool,
    drag_start: Option<(f32, f32)>,
    drag_end: Option<(f32, f32)>,
    freehand_points: Vec<AnnotationPoint>,
    annotation_text: String,
    text_selection: std::ops::Range<usize>,
    marked_text_range: Option<std::ops::Range<usize>>,
    text_focus: FocusHandle,
}

impl DreamScreenshotApp {
    pub fn new(window: &mut Window, cx: &mut Context<Self>) -> Self {
        window.set_window_title("DreamScreenshot-Main");
        if let Err(error) = overlay::register_main_window("DreamScreenshot-Main") {
            eprintln!("DreamScreenshot: unable to register main editor HWND: {error:#}");
        }
        let (sender, receiver) = async_channel::unbounded();
        cx.bind_keys([
            KeyBinding::new("ctrl-c", CopyImage, Some("DreamScreenshot")),
            KeyBinding::new(
                "backspace",
                DeleteAnnotationCharacter,
                Some("DreamScreenshot"),
            ),
            KeyBinding::new("enter", InsertAnnotationNewline, Some("DreamScreenshot")),
        ]);

        if let Err(error) = hotkey::start_global_hotkeys(sender) {
            eprintln!("DreamScreenshot: unable to start global hotkeys: {error:#}");
        }

        cx.spawn_in(window, async move |this, cx| {
            while let Ok(hotkey) = receiver.recv().await {
                if this
                    .update_in(cx, |view, window, cx| {
                        view.handle_hotkey(hotkey, window, cx)
                    })
                    .is_err()
                {
                    break;
                }
            }
        })
        .detach();

        Self {
            document: None,
            preview_path: None,
            status: "F1 全屏截图选区 · Ctrl+C 复制 · F3 贴图 · F4 鼠标穿透".into(),
            capture_in_progress: false,
            active_tool: EditorTool::None,
            drag_start: None,
            drag_end: None,
            freehand_points: Vec::new(),
            annotation_text: "标注文字".into(),
            text_selection: "标注文字".len().."标注文字".len(),
            marked_text_range: None,
            text_focus: cx.focus_handle(),
        }
    }

    fn copy_action(&mut self, _: &CopyImage, _window: &mut Window, cx: &mut Context<Self>) {
        self.copy_image(cx);
    }

    fn delete_annotation_character(
        &mut self,
        _: &DeleteAnnotationCharacter,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if !self.text_focus.is_focused(window) {
            return;
        }

        let range = if self.text_selection.is_empty() {
            let end = self.text_selection.end;
            let start = self.annotation_text[..end]
                .char_indices()
                .last()
                .map(|(index, _)| index)
                .unwrap_or(end);
            start..end
        } else {
            self.text_selection.clone()
        };

        if range.is_empty() {
            return;
        }

        let utf16_range = utf8_to_utf16_offset(&self.annotation_text, range.start)
            ..utf8_to_utf16_offset(&self.annotation_text, range.end);
        EntityInputHandler::replace_text_in_range(self, Some(utf16_range), "", window, cx);
    }

    fn insert_annotation_newline(
        &mut self,
        _: &InsertAnnotationNewline,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.text_focus.is_focused(window) {
            EntityInputHandler::replace_text_in_range(self, None, "\n", window, cx);
        }
    }

    fn handle_hotkey(&mut self, hotkey: GlobalHotkey, window: &mut Window, cx: &mut Context<Self>) {
        match hotkey {
            GlobalHotkey::Capture => self.begin_capture(window, cx),
            GlobalHotkey::PinLatest => self.pin_latest(cx),
        }
    }

    /// Hide the editor, capture the virtual desktop, and enter a native
    /// full-screen region selector. The editor is restored after selection or
    /// cancellation, rather than asking the user to crop inside the preview.
    fn begin_capture(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.capture_in_progress {
            return;
        }

        if let Err(error) = overlay::set_main_window_visible(false) {
            self.status = format!("无法隐藏主窗口，已取消截图：{error:#}");
            cx.notify();
            return;
        }

        self.capture_in_progress = true;
        self.status = "正在捕获桌面…".into();
        cx.notify();

        cx.spawn_in(window, async move |this, cx| {
            cx.background_executor()
                .timer(Duration::from_millis(180))
                .await;

            let _ = this.update_in(cx, |view, window, cx| {
                view.capture_desktop(window, cx);
            });
        })
        .detach();
    }

    fn capture_desktop(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let desktop = match capture::capture_virtual_desktop() {
            Ok(desktop) => desktop,
            Err(error) => {
                let _ = overlay::set_main_window_visible(true);
                cx.activate(true);
                self.capture_in_progress = false;
                self.status = format!("截图失败：{error:#}");
                cx.notify();
                return;
            }
        };

        let origin_x = desktop.origin_x;
        let origin_y = desktop.origin_y;
        let selection = match selector::start_region_selection(desktop.image, origin_x, origin_y) {
            Ok(selection) => selection,
            Err(error) => {
                let _ = overlay::set_main_window_visible(true);
                cx.activate(true);
                self.capture_in_progress = false;
                self.status = format!("无法启动全屏选区：{error:#}");
                cx.notify();
                return;
            }
        };

        self.status = "请在桌面上按住鼠标左键拖动选区，松开完成；按 Esc 取消。".into();
        cx.notify();

        cx.spawn_in(window, async move |this, cx| {
            let selected = match selection.recv().await {
                Ok(result) => result,
                Err(_) => Err(anyhow::anyhow!("全屏选区窗口意外退出")),
            };

            let _ = this.update_in(cx, |view, _window, cx| {
                let _ = overlay::set_main_window_visible(true);
                cx.activate(true);
                view.capture_in_progress = false;

                match selected {
                    Ok(Some(image)) => match ImageDocument::new(image) {
                        Ok(document) => {
                            view.set_document(document);
                            view.status =
                                "已完成全屏选区。可继续添加标注、复制、保存或贴图。".into();
                        }
                        Err(error) => {
                            view.status = format!("处理选区图像失败：{error:#}");
                        }
                    },
                    Ok(None) => {
                        view.status = "已取消本次截图，原有图片未更改。".into();
                    }
                    Err(error) => {
                        view.status = format!("全屏选区失败：{error:#}");
                    }
                }
                cx.notify();
            });
        })
        .detach();
    }

    fn set_document(&mut self, document: ImageDocument) {
        match persist_preview(&document) {
            Ok(path) => {
                self.preview_path = Some(path);
                self.document = Some(document);
                self.active_tool = EditorTool::None;
                self.drag_start = None;
                self.drag_end = None;
                self.freehand_points.clear();
            }
            Err(error) => {
                self.status = format!("生成图片预览失败：{error:#}");
            }
        }
    }

    fn select_tool(&mut self, tool: EditorTool, cx: &mut Context<Self>) {
        if self.document.is_none() {
            self.status = "请先按 F1 截图。".into();
            cx.notify();
            return;
        }

        self.active_tool = if self.active_tool == tool {
            EditorTool::None
        } else {
            tool
        };
        self.drag_start = None;
        self.drag_end = None;
        self.freehand_points.clear();
        self.status = match self.active_tool {
            EditorTool::None => "已退出标注工具。".into(),
            EditorTool::Crop => "裁剪工具：在图片上按住鼠标左键拖动，松开后应用裁剪。".into(),
            EditorTool::Rectangle => "矩形工具：在图片上拖动绘制矩形。".into(),
            EditorTool::Arrow => "箭头工具：从起点拖到终点绘制箭头。".into(),
            EditorTool::Freehand => "画笔工具：按住鼠标左键自由绘制。".into(),
            EditorTool::Text => "文字工具：先编辑文字内容，再点击图片放置文字。".into(),
        };
        cx.notify();
    }

    fn add_text_at(&mut self, position: (f32, f32), cx: &mut Context<Self>) {
        let text = self.annotation_text.trim().to_owned();
        if text.is_empty() {
            self.status = "文字内容不能为空。".into();
            cx.notify();
            return;
        }

        let Some(document) = &mut self.document else {
            self.status = "请先按 F1 截图。".into();
            cx.notify();
            return;
        };

        let min_dimension = document
            .base_image()
            .width()
            .min(document.base_image().height()) as f32;
        document.add_annotation(Annotation::new(
            AnnotationKind::Text {
                x: position.0,
                y: position.1,
                text: text.clone(),
                font_size: (min_dimension / 24.0).clamp(18.0, 64.0),
            },
            "#ff3b30",
            1.0,
        ));
        self.refresh_preview();
        self.status = format!(
            "已在 ({:.0}, {:.0}) 放置文字：{text}",
            position.0, position.1
        );
        cx.notify();
    }

    fn begin_pointer_edit(
        &mut self,
        position: gpui::Point<Pixels>,
        window: &Window,
        cx: &mut Context<Self>,
    ) {
        let Some(image_point) = self.pointer_to_image(position, window, false) else {
            return;
        };

        match self.active_tool {
            EditorTool::Text => self.add_text_at(image_point, cx),
            EditorTool::Crop | EditorTool::Rectangle | EditorTool::Arrow | EditorTool::Freehand => {
                self.drag_start = Some(image_point);
                self.drag_end = Some(image_point);
                self.freehand_points.clear();
                if self.active_tool == EditorTool::Freehand {
                    self.freehand_points.push(AnnotationPoint {
                        x: image_point.0,
                        y: image_point.1,
                    });
                }
                cx.notify();
            }
            EditorTool::None => {}
        }
    }

    fn update_pointer_edit(
        &mut self,
        position: gpui::Point<Pixels>,
        window: &Window,
        cx: &mut Context<Self>,
    ) {
        if self.drag_start.is_none() {
            return;
        }
        let Some(image_point) = self.pointer_to_image(position, window, true) else {
            return;
        };
        self.drag_end = Some(image_point);

        if self.active_tool == EditorTool::Freehand {
            let should_add = self.freehand_points.last().is_none_or(|last| {
                let dx = last.x - image_point.0;
                let dy = last.y - image_point.1;
                dx.hypot(dy) >= 2.0
            });
            if should_add {
                self.freehand_points.push(AnnotationPoint {
                    x: image_point.0,
                    y: image_point.1,
                });
            }
        }
        cx.notify();
    }

    fn finish_pointer_edit(
        &mut self,
        position: gpui::Point<Pixels>,
        window: &Window,
        cx: &mut Context<Self>,
    ) {
        let Some(start) = self.drag_start.take() else {
            return;
        };
        let end = self
            .pointer_to_image(position, window, true)
            .or(self.drag_end.take())
            .unwrap_or(start);
        self.drag_end = None;

        match self.active_tool {
            EditorTool::Crop => self.apply_crop(start, end, cx),
            EditorTool::Rectangle => self.add_rectangle(start, end, cx),
            EditorTool::Arrow => self.add_arrow(start, end, cx),
            EditorTool::Freehand => self.add_freehand(end, cx),
            EditorTool::Text | EditorTool::None => {}
        }
        self.freehand_points.clear();
        cx.notify();
    }

    fn add_rectangle(&mut self, start: (f32, f32), end: (f32, f32), cx: &mut Context<Self>) {
        let x = start.0.min(end.0);
        let y = start.1.min(end.1);
        let width = (start.0 - end.0).abs();
        let height = (start.1 - end.1).abs();
        if width < 2.0 || height < 2.0 {
            self.status = "矩形区域太小，已取消。".into();
            cx.notify();
            return;
        }

        if let Some(document) = &mut self.document {
            let stroke = (document
                .base_image()
                .width()
                .min(document.base_image().height()) as f32
                / 600.0)
                .max(2.0);
            document.add_annotation(Annotation::new(
                AnnotationKind::Rectangle {
                    x,
                    y,
                    width,
                    height,
                },
                "#ff3b30",
                stroke,
            ));
            self.refresh_preview();
            self.status = format!("已添加矩形：{width:.0} × {height:.0}。");
        }
        cx.notify();
    }

    fn add_arrow(&mut self, start: (f32, f32), end: (f32, f32), cx: &mut Context<Self>) {
        if (start.0 - end.0).hypot(start.1 - end.1) < 3.0 {
            self.status = "箭头长度太短，已取消。".into();
            cx.notify();
            return;
        }

        if let Some(document) = &mut self.document {
            let stroke = (document
                .base_image()
                .width()
                .min(document.base_image().height()) as f32
                / 600.0)
                .max(2.0);
            document.add_annotation(Annotation::new(
                AnnotationKind::Arrow {
                    from_x: start.0,
                    from_y: start.1,
                    to_x: end.0,
                    to_y: end.1,
                },
                "#ffcc00",
                stroke,
            ));
            self.refresh_preview();
            self.status = "已添加箭头标注。".into();
        }
        cx.notify();
    }

    fn add_freehand(&mut self, end: (f32, f32), cx: &mut Context<Self>) {
        if self.freehand_points.is_empty() {
            self.freehand_points
                .push(AnnotationPoint { x: end.0, y: end.1 });
        } else if self
            .freehand_points
            .last()
            .is_none_or(|last| (last.x - end.0).hypot(last.y - end.1) > 0.5)
        {
            self.freehand_points
                .push(AnnotationPoint { x: end.0, y: end.1 });
        }

        if let Some(document) = &mut self.document {
            let stroke = (document
                .base_image()
                .width()
                .min(document.base_image().height()) as f32
                / 700.0)
                .max(2.0);
            document.add_annotation(Annotation::new(
                AnnotationKind::Freehand {
                    points: self.freehand_points.clone(),
                },
                "#00d084",
                stroke,
            ));
            self.refresh_preview();
            self.status = format!(
                "已绘制画笔笔迹（{} 个采样点）。",
                self.freehand_points.len()
            );
        }
        cx.notify();
    }

    fn apply_crop(&mut self, start: (f32, f32), end: (f32, f32), cx: &mut Context<Self>) {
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

        // Cropping after rendering preserves all annotations in the selected area.
        let result = document
            .rendered_image()
            .and_then(|image| crop_image(image, left, top, width, height))
            .and_then(ImageDocument::new);

        match result {
            Ok(document) => {
                self.set_document(document);
                self.status = format!("已裁剪为 {width} × {height} 像素；原有标注已合成保留。");
            }
            Err(error) => self.status = format!("裁剪失败：{error:#}"),
        }
        cx.notify();
    }

    fn pointer_to_image(
        &self,
        position: gpui::Point<Pixels>,
        window: &Window,
        clamp_to_image: bool,
    ) -> Option<(f32, f32)> {
        let document = self.document.as_ref()?;
        let image_width = document.base_image().width() as f32;
        let image_height = document.base_image().height() as f32;
        let window_size = window.viewport_size();
        let panel_width = window_size.width.as_f32() - PAGE_PADDING * 2.0;
        let panel_height = window_size.height.as_f32() - PREVIEW_TOP - PREVIEW_BOTTOM;
        if panel_width <= 0.0 || panel_height <= 0.0 {
            return None;
        }

        let mut local_x = position.x.as_f32() - PAGE_PADDING;
        let mut local_y = position.y.as_f32() - PREVIEW_TOP;
        if clamp_to_image {
            local_x = local_x.clamp(0.0, panel_width);
            local_y = local_y.clamp(0.0, panel_height);
        } else if local_x < 0.0 || local_y < 0.0 || local_x > panel_width || local_y > panel_height
        {
            return None;
        }

        let scale = (panel_width / image_width).min(panel_height / image_height);
        if !scale.is_finite() || scale <= 0.0 {
            return None;
        }
        let offset_x = (panel_width - image_width * scale) / 2.0;
        let offset_y = (panel_height - image_height * scale) / 2.0;
        let image_x = (local_x - offset_x) / scale;
        let image_y = (local_y - offset_y) / scale;

        if !clamp_to_image
            && (image_x < 0.0 || image_y < 0.0 || image_x >= image_width || image_y >= image_height)
        {
            return None;
        }

        Some((
            image_x.clamp(0.0, (image_width - 1.0).max(0.0)),
            image_y.clamp(0.0, (image_height - 1.0).max(0.0)),
        ))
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
            Ok(()) => self.status = "已复制最终合成图片（含全部标注）到剪贴板。".into(),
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
            chrono::Local::now().format("%Y%m%d-%H%M%S-%3f")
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

        let pin_title = format!("DreamScreenshot-Pin-{}", Uuid::new_v4());
        let bounds = WindowBounds::Windowed(Bounds::centered(None, size(px(720.0), px(480.0)), cx));
        cx.open_window(
            WindowOptions {
                window_bounds: Some(bounds),
                kind: WindowKind::Floating,
                ..Default::default()
            },
            move |window, cx| {
                window.set_window_title(&pin_title);
                if let Err(error) = overlay::register_pinned_window(&pin_title) {
                    eprintln!("DreamScreenshot: unable to register pinned window: {error:#}");
                }
                cx.new(|_| PinnedImageView { image_path: path })
            },
        )
        .detach_and_log_err(cx);

        self.status = "已请求创建置顶贴图窗口。F4 可切换鼠标穿透；再次按 F4 恢复交互。".into();
        cx.notify();
    }

    fn undo_annotation(&mut self, cx: &mut Context<Self>) {
        let removed = if let Some(document) = &mut self.document {
            document
                .annotations()
                .last()
                .map(|annotation| annotation.id)
                .is_some_and(|id| document.remove_annotation(id))
        } else {
            false
        };

        if removed {
            self.refresh_preview();
            self.status = "已撤销最后一条标注。".into();
        } else {
            self.status = "没有可撤销的标注。".into();
        }
        cx.notify();
    }

    fn clear_annotations(&mut self, cx: &mut Context<Self>) {
        if let Some(document) = &mut self.document {
            document.clear_annotations();
            self.refresh_preview();
            self.status = "已清除全部标注。".into();
        } else {
            self.status = "请先按 F1 截图。".into();
        }
        cx.notify();
    }
}

impl Render for DreamScreenshotApp {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let preview = self.preview_path.clone();
        let has_image = self.document.is_some();
        let active_tool = self.active_tool;
        let input_entity = cx.entity();
        let input_focus = self.text_focus.clone();

        let selection_overlay: Option<AnyElement> =
            self.drag_start.zip(self.drag_end).and_then(|(start, end)| {
                let document = self.document.as_ref()?;
                let panel_width = window.viewport_size().width.as_f32() - PAGE_PADDING * 2.0;
                let panel_height =
                    window.viewport_size().height.as_f32() - PREVIEW_TOP - PREVIEW_BOTTOM;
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

        let mut preview_area = div()
            .id("image-preview-area")
            .relative()
            .flex_1()
            .w_full()
            .min_h(px(260.0))
            .rounded(px(12.0))
            .border_1()
            .border_color(if active_tool == EditorTool::None {
                rgb(0x3a414d)
            } else {
                rgb(0x69a7ff)
            })
            .bg(rgb(0x11151c))
            .overflow_hidden()
            .child(image_content);

        if let Some(overlay) = selection_overlay {
            preview_area = preview_area.child(overlay);
        }

        preview_area = preview_area
            .on_mouse_down(
                MouseButton::Left,
                cx.listener(|this, event: &MouseDownEvent, window, cx| {
                    this.begin_pointer_edit(event.position, window, cx);
                }),
            )
            .on_mouse_move(cx.listener(|this, event: &MouseMoveEvent, window, cx| {
                this.update_pointer_edit(event.position, window, cx);
            }))
            .on_mouse_up(
                MouseButton::Left,
                cx.listener(|this, event: &MouseUpEvent, window, cx| {
                    this.finish_pointer_edit(event.position, window, cx);
                }),
            );

        div()
            .key_context("DreamScreenshot")
            .on_action(cx.listener(Self::copy_action))
            .on_action(cx.listener(Self::delete_annotation_character))
            .on_action(cx.listener(Self::insert_annotation_newline))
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
                    .child(tool_button(
                        "截图 F1",
                        false,
                        cx.listener(|this, _, window, cx| this.begin_capture(window, cx)),
                    ))
                    .child(tool_button(
                        "裁剪",
                        active_tool == EditorTool::Crop,
                        cx.listener(|this, _, _, cx| this.select_tool(EditorTool::Crop, cx)),
                    ))
                    .child(tool_button(
                        "复制 Ctrl+C",
                        false,
                        cx.listener(|this, _, _, cx| this.copy_image(cx)),
                    ))
                    .child(tool_button(
                        "保存 PNG",
                        false,
                        cx.listener(|this, _, _, cx| this.save_image(cx)),
                    ))
                    .child(tool_button(
                        "贴图 F3",
                        false,
                        cx.listener(|this, _, _, cx| this.pin_latest(cx)),
                    )),
            )
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap(px(8.0))
                    .child(tool_button(
                        "矩形",
                        active_tool == EditorTool::Rectangle,
                        cx.listener(|this, _, _, cx| this.select_tool(EditorTool::Rectangle, cx)),
                    ))
                    .child(tool_button(
                        "箭头",
                        active_tool == EditorTool::Arrow,
                        cx.listener(|this, _, _, cx| this.select_tool(EditorTool::Arrow, cx)),
                    ))
                    .child(tool_button(
                        "画笔",
                        active_tool == EditorTool::Freehand,
                        cx.listener(|this, _, _, cx| this.select_tool(EditorTool::Freehand, cx)),
                    ))
                    .child(tool_button(
                        "文字",
                        active_tool == EditorTool::Text,
                        cx.listener(|this, _, _, cx| this.select_tool(EditorTool::Text, cx)),
                    ))
                    .child(tool_button(
                        "撤销",
                        false,
                        cx.listener(|this, _, _, cx| this.undo_annotation(cx)),
                    ))
                    .child(tool_button(
                        "清除",
                        false,
                        cx.listener(|this, _, _, cx| this.clear_annotations(cx)),
                    )),
            )
            .child(
                div()
                    .id("annotation-text-input")
                    .relative()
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
                    .child(if self.annotation_text.is_empty() {
                        "输入文字标注…".to_owned()
                    } else {
                        self.annotation_text.clone()
                    })
                    .child(
                        canvas(
                            |_, _, _| {},
                            move |bounds, _, window, cx| {
                                window.handle_input(
                                    &input_focus,
                                    ElementInputHandler::new(bounds, input_entity.clone()),
                                    cx,
                                );
                            },
                        )
                        .absolute()
                        .top(px(0.0))
                        .left(px(0.0))
                        .w_full()
                        .h_full(),
                    )
                    .on_mouse_down(
                        MouseButton::Left,
                        cx.listener(|this, _, window, cx| {
                            window.focus(&this.text_focus, cx);
                        }),
                    ),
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

impl EntityInputHandler for DreamScreenshotApp {
    fn text_for_range(
        &mut self,
        range: std::ops::Range<usize>,
        adjusted_range: &mut Option<std::ops::Range<usize>>,
        _window: &mut Window,
        _cx: &mut Context<Self>,
    ) -> Option<String> {
        let start = utf16_to_utf8_offset(&self.annotation_text, range.start);
        let end = utf16_to_utf8_offset(&self.annotation_text, range.end);
        let actual = start..end;
        *adjusted_range = Some(
            utf8_to_utf16_offset(&self.annotation_text, actual.start)
                ..utf8_to_utf16_offset(&self.annotation_text, actual.end),
        );
        Some(self.annotation_text[actual].to_owned())
    }

    fn selected_text_range(
        &mut self,
        _ignore_disabled_input: bool,
        _window: &mut Window,
        _cx: &mut Context<Self>,
    ) -> Option<UTF16Selection> {
        Some(UTF16Selection {
            range: utf8_to_utf16_offset(&self.annotation_text, self.text_selection.start)
                ..utf8_to_utf16_offset(&self.annotation_text, self.text_selection.end),
            reversed: false,
        })
    }

    fn marked_text_range(
        &self,
        _window: &mut Window,
        _cx: &mut Context<Self>,
    ) -> Option<std::ops::Range<usize>> {
        self.marked_text_range.as_ref().map(|range| {
            utf8_to_utf16_offset(&self.annotation_text, range.start)
                ..utf8_to_utf16_offset(&self.annotation_text, range.end)
        })
    }

    fn unmark_text(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.marked_text_range.take().is_some() {
            window.notify_text_input_changed(&self.text_focus);
            cx.notify();
        }
    }

    fn replace_text_in_range(
        &mut self,
        range: Option<std::ops::Range<usize>>,
        text: &str,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let target = range
            .map(|range| {
                utf16_to_utf8_offset(&self.annotation_text, range.start)
                    ..utf16_to_utf8_offset(&self.annotation_text, range.end)
            })
            .or_else(|| self.marked_text_range.take())
            .unwrap_or_else(|| self.text_selection.clone());
        self.annotation_text.replace_range(target.clone(), text);
        let caret = target.start + text.len();
        self.text_selection = caret..caret;
        self.marked_text_range = None;
        window.notify_text_input_changed(&self.text_focus);
        window.notify_text_selection_changed(&self.text_focus);
        cx.notify();
    }

    fn replace_and_mark_text_in_range(
        &mut self,
        range: Option<std::ops::Range<usize>>,
        new_text: &str,
        new_selected_range: Option<std::ops::Range<usize>>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let target = range
            .map(|range| {
                utf16_to_utf8_offset(&self.annotation_text, range.start)
                    ..utf16_to_utf8_offset(&self.annotation_text, range.end)
            })
            .or_else(|| self.marked_text_range.take())
            .unwrap_or_else(|| self.text_selection.clone());
        let insertion_start = target.start;
        self.annotation_text.replace_range(target, new_text);
        let insertion_end = insertion_start + new_text.len();
        self.marked_text_range = (!new_text.is_empty()).then_some(insertion_start..insertion_end);

        self.text_selection = if let Some(selected) = new_selected_range {
            let start = utf16_to_utf8_offset(
                new_text,
                selected.start.min(new_text.encode_utf16().count()),
            );
            let end =
                utf16_to_utf8_offset(new_text, selected.end.min(new_text.encode_utf16().count()));
            insertion_start + start..insertion_start + end
        } else {
            insertion_end..insertion_end
        };

        window.notify_text_input_changed(&self.text_focus);
        window.notify_text_selection_changed(&self.text_focus);
        cx.notify();
    }

    fn bounds_for_range(
        &mut self,
        _range_utf16: std::ops::Range<usize>,
        element_bounds: Bounds<Pixels>,
        _window: &mut Window,
        _cx: &mut Context<Self>,
    ) -> Option<Bounds<Pixels>> {
        // Keep the IME candidate/marked-text UI anchored to the input field.
        Some(element_bounds)
    }

    fn character_index_for_point(
        &mut self,
        _point: gpui::Point<Pixels>,
        _window: &mut Window,
        _cx: &mut Context<Self>,
    ) -> Option<usize> {
        Some(utf8_to_utf16_offset(
            &self.annotation_text,
            self.text_selection.end,
        ))
    }

    fn set_selected_text_range(
        &mut self,
        range_utf16: std::ops::Range<usize>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.text_selection = utf16_to_utf8_offset(&self.annotation_text, range_utf16.start)
            ..utf16_to_utf8_offset(&self.annotation_text, range_utf16.end);
        window.notify_text_selection_changed(&self.text_focus);
        cx.notify();
    }

    fn text_length_utf16(
        &mut self,
        _window: &mut Window,
        _cx: &mut Context<Self>,
    ) -> Option<usize> {
        Some(self.annotation_text.encode_utf16().count())
    }
}

fn tool_button(
    label: &'static str,
    active: bool,
    click: impl Fn(&ClickEvent, &mut Window, &mut App) + 'static,
) -> impl IntoElement {
    div()
        .id(label)
        .px(px(13.0))
        .py(px(9.0))
        .rounded(px(7.0))
        .bg(if active { rgb(0x49699a) } else { rgb(0x354b70) })
        .text_color(rgb(0xffffff))
        .text_size(px(14.0))
        .line_height(px(18.0))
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

fn crop_image(
    image: DynamicImage,
    x: u32,
    y: u32,
    width: u32,
    height: u32,
) -> anyhow::Result<DynamicImage> {
    let right = x
        .checked_add(width)
        .ok_or_else(|| anyhow::anyhow!("crop x overflow"))?;
    let bottom = y
        .checked_add(height)
        .ok_or_else(|| anyhow::anyhow!("crop y overflow"))?;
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
        div().size_full().bg(rgb(0x11151c)).child(
            img(self.image_path.clone())
                .size_full()
                .object_fit(ObjectFit::Contain),
        )
    }
}
