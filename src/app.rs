use gpui::{
    canvas, point, prelude::*, div, img, px, rgb, rgba, Bounds, ClickEvent, Context,
    DispatchPhase, FontWeight, Hitbox, MouseButton, MouseDownEvent, MouseMoveEvent,
    MouseUpEvent, ObjectFit, PathBuilder, Pixels, Point as UiPoint, TextAlign, TextRun,
    Window, WindowBounds, WindowKind, WindowOptions, hsla,
};
use std::{
    path::PathBuf,
    sync::{
        Arc,
        atomic::{AtomicBool, Ordering},
    },
};

use uuid::Uuid;

use crate::{
    annotation::{Annotation, AnnotationKind, Point as AnnotationPoint},
    text_entry::AnnotationTextEntry,
    capture,
    capture::MonitorInfo,
    image_document::{ImageDocument, ImageOrigin},
    selection::{ImageViewport, PixelRect, Point as ImagePoint, Rect, SelectionRect},
    ocr::{self, OcrResult},
    pin_window,
    capture_overlay::CaptureOverlay,
    clipboard_watcher::{ClipboardWatchEvent, ClipboardWatcher},
    storage::{self, HistoryItem, Store},
};

use std::time::Duration;

gpui::actions!(image_actions, [CopyImage, SaveImage, PinImage, PasteImage, StartCapture]);

enum PinnedClipboardContent {
    Image(ImageDocument),
    Text(String),
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
enum AnnotationTool {
    #[default]
    Select,
    Rectangle,
    Ellipse,
    Arrow,
    Freehand,
    Text,
}

impl AnnotationTool {
    fn label(self) -> &'static str {
        match self {
            Self::Select => "选择",
            Self::Rectangle => "矩形",
            Self::Ellipse => "椭圆",
            Self::Arrow => "箭头",
            Self::Freehand => "画笔",
            Self::Text => "文字",
        }
    }
}

#[derive(Clone)]
struct AnnotationMoveState {
    id: Uuid,
    start: ImagePoint,
    original: Annotation,
    history_before: Vec<Annotation>,
    changed: bool,
}

#[derive(Default)]
pub struct DreamScreenshotApp {
    selected_tab: usize,
    clipboard_items: Vec<HistoryItem>,
    clipboard_history_status: String,
    _clipboard_watcher: Option<ClipboardWatcher>,
    monitors: Vec<MonitorInfo>,
    selected_monitor: Option<usize>,
    active_document: Option<ImageDocument>,
    status: String,
    drag_start: Option<ImagePoint>,
    drag_current: Option<ImagePoint>,
    selection: Option<SelectionRect>,
    ocr_result: Option<OcrResult>,
    ocr_languages: Vec<String>,
    ocr_language: String,
    selected_ocr_word: Option<usize>,
    ocr_generation: u64,
    annotation_tool: AnnotationTool,
    annotations: Vec<Annotation>,
    annotation_history: Vec<Vec<Annotation>>,
    annotation_color: String,
    annotation_stroke_width: f32,
    annotation_start: Option<ImagePoint>,
    annotation_current: Option<ImagePoint>,
    annotation_freehand_points: Vec<AnnotationPoint>,
    selected_annotation: Option<Uuid>,
    annotation_move: Option<AnnotationMoveState>,
    annotation_text_entry: Option<gpui::Entity<AnnotationTextEntry>>,
    canvas_size: Option<(f64, f64)>,
    capture_overlay_active: Arc<AtomicBool>,
}

impl DreamScreenshotApp {
    pub fn with_text_entry(
        entry: gpui::Entity<AnnotationTextEntry>,
        cx: &mut Context<Self>,
    ) -> Self {
        let receiver = crate::global_hotkey::start();
        cx.spawn(async move |this, cx| {
            while let Ok(event) = receiver.recv().await {
                let _ = this.update(cx, |this, cx| {
                    match event {
                        crate::global_hotkey::GlobalHotkeyEvent::Capture => {
                            this.start_region_capture_inner(cx);
                        }
                        crate::global_hotkey::GlobalHotkeyEvent::PasteImage => {
                            if !this.capture_overlay_active.load(Ordering::Acquire) {
                                this.paste_clipboard_content(cx);
                            }
                        }
                        crate::global_hotkey::GlobalHotkeyEvent::Status(message) => {
                            this.status = message;
                            cx.notify();
                        }
                    }
                });
            }
        })
        .detach();

        let watcher = match ClipboardWatcher::start() {
            Ok(watcher) => Some(watcher),
            Err(error) => {
                eprintln!("Clipboard history watcher could not start: {error:#}");
                None
            }
        };

        let mut app = Self {
            annotation_text_entry: Some(entry),
            _clipboard_watcher: watcher,
            clipboard_history_status: "剪贴板历史保存在本机用户数据目录。".to_owned(),
            ..Self::default()
        };

        if let Some(watcher) = app._clipboard_watcher.as_ref() {
            let receiver = watcher.receiver();
            cx.spawn(async move |this, cx| {
                while let Ok(event) = receiver.recv().await {
                    let _ = this.update(cx, |this, cx| {
                        match event {
                            ClipboardWatchEvent::HistoryChanged => {
                                this.refresh_clipboard_history(cx);
                            }
                            ClipboardWatchEvent::Error(message) => {
                                this.clipboard_history_status = message;
                                cx.notify();
                            }
                        }
                    });
                }
            })
            .detach();
        } else {
            app.clipboard_history_status =
                "剪贴板监听未启动。请检查系统剪贴板权限和用户数据目录权限。".to_owned();
        }

        app.refresh_clipboard_history(cx);
        app
    }

    fn refresh_clipboard_history(&mut self, cx: &mut Context<Self>) {
        let database_path = match storage::default_database_path() {
            Ok(path) => path,
            Err(error) => {
                self.clipboard_history_status = format!("无法定位本地历史数据库：{error:#}");
                cx.notify();
                return;
            }
        };

        cx.spawn(async move |this, cx| {
            let result = cx
                .background_spawn(async move {
                    let store = Store::open(&database_path)?;
                    store.list_recent(150)
                })
                .await;

            let _ = this.update(cx, |this, cx| {
                match result {
                    Ok(items) => {
                        this.clipboard_items = items;
                        this.clipboard_history_status =
                            format!("最近 {} 条 · 自动去重 · 仅保存在本机", this.clipboard_items.len());
                    }
                    Err(error) => {
                        this.clipboard_history_status = format!("读取剪贴板历史失败：{error:#}");
                    }
                }
                cx.notify();
            });
        })
        .detach();
    }

    fn copy_history_item(&mut self, id: String, cx: &mut Context<Self>) {
        let database_path = match storage::default_database_path() {
            Ok(path) => path,
            Err(error) => {
                self.status = format!("无法定位剪贴板历史：{error:#}");
                cx.notify();
                return;
            }
        };

        cx.spawn(async move |this, cx| {
            let result = cx
                .background_spawn(async move {
                    let store = Store::open(&database_path)?;
                    store.get(&id)
                })
                .await;

            let _ = this.update(cx, |this, cx| {
                this.status = match result {
                    Ok(Some(item)) => match item.kind.as_str() {
                        "text" => crate::clipboard::write_text(
                            item.text_content.as_deref().unwrap_or_default(),
                        )
                        .map(|()| "已复制历史文本。".to_owned())
                        .unwrap_or_else(|error| format!("复制历史文本失败：{error:#}")),
                        "image" => match item
                            .binary_content
                            .as_deref()
                            .and_then(|bytes| image::load_from_memory(bytes).ok())
                        {
                            Some(image) => crate::clipboard::write_image(&image)
                                .map(|()| "已复制历史图像。".to_owned())
                                .unwrap_or_else(|error| format!("复制历史图像失败：{error:#}")),
                            None => "历史图像数据无效或已损坏。".to_owned(),
                        },
                        _ => "暂不支持复制这种剪贴板格式。".to_owned(),
                    },
                    Ok(None) => "这条剪贴板历史已不存在。".to_owned(),
                    Err(error) => format!("读取历史项目失败：{error:#}"),
                };
                cx.notify();
            });
        })
        .detach();
    }

    fn pin_history_item(&mut self, id: String, cx: &mut Context<Self>) {
        let database_path = match storage::default_database_path() {
            Ok(path) => path,
            Err(error) => {
                self.status = format!("无法定位剪贴板历史：{error:#}");
                cx.notify();
                return;
            }
        };

        cx.spawn(async move |this, cx| {
            let result: anyhow::Result<Option<PinnedClipboardContent>> = cx
                .background_spawn(async move {
                    let store = Store::open(&database_path)?;
                    let Some(item) = store.get(&id)? else {
                        return Ok(None);
                    };
                    match item.kind.as_str() {
                        "text" => Ok(Some(PinnedClipboardContent::Text(
                            item.text_content.unwrap_or_default(),
                        ))),
                        "image" => {
                            let Some(bytes) = item.binary_content else {
                                anyhow::bail!("历史图像没有二进制内容");
                            };
                            let image = image::load_from_memory(&bytes)?;
                            Ok(Some(PinnedClipboardContent::Image(
                                ImageDocument::from_clipboard(image)?,
                            )))
                        }
                        _ => anyhow::bail!("不支持贴出此剪贴板格式"),
                    }
                })
                .await;

            let _ = this.update(cx, |this, cx| {
                this.status = match result {
                    Ok(Some(PinnedClipboardContent::Image(document))) => {
                        pin_window::open(document, cx)
                            .map(|()| "已从剪贴板历史创建图像贴图。".to_owned())
                            .unwrap_or_else(|error| format!("贴出历史图像失败：{error:#}"))
                    }
                    Ok(Some(PinnedClipboardContent::Text(text))) => {
                        pin_window::open_text(text, cx)
                            .map(|()| "已从剪贴板历史创建文本贴图。".to_owned())
                            .unwrap_or_else(|error| format!("贴出历史文本失败：{error:#}"))
                    }
                    Ok(None) => "这条剪贴板历史已不存在。".to_owned(),
                    Err(error) => format!("读取历史项目失败：{error:#}"),
                };
                cx.notify();
            });
        })
        .detach();
    }

    fn toggle_history_pin(&mut self, id: String, pinned: bool, cx: &mut Context<Self>) {
        let database_path = match storage::default_database_path() {
            Ok(path) => path,
            Err(error) => {
                self.clipboard_history_status = format!("无法定位剪贴板历史：{error:#}");
                cx.notify();
                return;
            }
        };

        cx.spawn(async move |this, cx| {
            let result = cx.background_spawn(async move {
                let store = Store::open(&database_path)?;
                store.set_pinned(&id, !pinned)
            }).await;
            let _ = this.update(cx, |this, cx| {
                match result {
                    Ok(()) => this.refresh_clipboard_history(cx),
                    Err(error) => {
                        this.clipboard_history_status = format!("更新置顶状态失败：{error:#}");
                        cx.notify();
                    }
                }
            });
        })
        .detach();
    }

    fn delete_history_item(&mut self, id: String, cx: &mut Context<Self>) {
        let database_path = match storage::default_database_path() {
            Ok(path) => path,
            Err(error) => {
                self.clipboard_history_status = format!("无法定位剪贴板历史：{error:#}");
                cx.notify();
                return;
            }
        };

        cx.spawn(async move |this, cx| {
            let result = cx.background_spawn(async move {
                let store = Store::open(&database_path)?;
                store.delete(&id)
            }).await;
            let _ = this.update(cx, |this, cx| {
                match result {
                    Ok(_) => this.refresh_clipboard_history(cx),
                    Err(error) => {
                        this.clipboard_history_status = format!("删除历史项目失败：{error:#}");
                        cx.notify();
                    }
                }
            });
        })
        .detach();
    }

    fn clear_unpinned_history(&mut self, _: &ClickEvent, _: &mut Window, cx: &mut Context<Self>) {
        let database_path = match storage::default_database_path() {
            Ok(path) => path,
            Err(error) => {
                self.clipboard_history_status = format!("无法定位剪贴板历史：{error:#}");
                cx.notify();
                return;
            }
        };

        cx.spawn(async move |this, cx| {
            let result = cx.background_spawn(async move {
                let store = Store::open(&database_path)?;
                store.clear_unpinned()
            }).await;
            let _ = this.update(cx, |this, cx| {
                match result {
                    Ok(count) => {
                        this.clipboard_history_status = format!("已清理 {count} 条未置顶记录。");
                        this.refresh_clipboard_history(cx);
                    }
                    Err(error) => {
                        this.clipboard_history_status = format!("清理剪贴板历史失败：{error:#}");
                        cx.notify();
                    }
                }
            });
        })
        .detach();
    }

    fn render_clipboard_history(&self, cx: &mut Context<Self>) -> impl IntoElement {
        let items = self.clipboard_items.clone();
        div()
            .w_full()
            .flex()
            .flex_col()
            .gap(px(12.0))
            .child(
                div()
                    .w_full()
                    .flex()
                    .items_center()
                    .justify_between()
                    .child(
                        div()
                            .flex()
                            .flex_col()
                            .gap(px(3.0))
                            .child(
                                div()
                                    .text_size(px(16.0))
                                    .font_weight(FontWeight::BOLD)
                                    .child("本地剪贴板历史"),
                            )
                            .child(
                                div()
                                    .text_size(px(12.0))
                                    .text_color(rgb(0x9aa5b5))
                                    .child(self.clipboard_history_status.clone()),
                            ),
                    )
                    .child(
                        div()
                            .flex()
                            .gap(px(8.0))
                            .child(
                                div()
                                    .id("refresh-clipboard-history")
                                    .px(px(11.0))
                                    .py(px(7.0))
                                    .rounded(px(7.0))
                                    .bg(rgb(0x303640))
                                    .cursor_pointer()
                                    .on_click(cx.listener(|this, _, _, cx| {
                                        this.refresh_clipboard_history(cx);
                                    }))
                                    .child("刷新"),
                            )
                            .child(
                                div()
                                    .id("clear-unpinned-clipboard-history")
                                    .px(px(11.0))
                                    .py(px(7.0))
                                    .rounded(px(7.0))
                                    .bg(rgb(0x70404a))
                                    .cursor_pointer()
                                    .on_click(cx.listener(Self::clear_unpinned_history))
                                    .child("清理未置顶"),
                            ),
                    ),
            )
            .when(items.is_empty(), |panel| {
                panel.child(
                    div()
                        .w_full()
                        .p(px(24.0))
                        .rounded(px(10.0))
                        .bg(rgb(0x202630))
                        .text_color(rgb(0x9aa5b5))
                        .child("复制文本或图像后，内容会自动出现在这里。"),
                )
            })
            .children(items.iter().enumerate().map(|(index, item)| {
                let id_copy = item.id.clone();
                let id_pin = item.id.clone();
                let id_toggle = item.id.clone();
                let id_delete = item.id.clone();
                let preview = if item.kind == "image" {
                    "图像内容".to_owned()
                } else {
                    let text = item.text_content.as_deref().unwrap_or_default();
                    let flattened = text.replace('\n', " ↵ ").replace('\r', "");
                    let snippet = flattened.chars().take(160).collect::<String>();
                    if snippet.is_empty() { "空文本".to_owned() } else { snippet }
                };
                let kind_label = if item.kind == "image" { "图像" } else { "文本" };
                let timestamp = item
                    .created_at
                    .with_timezone(&chrono::Local)
                    .format("%Y-%m-%d %H:%M:%S")
                    .to_string();
                let pinned = item.pinned;

                div()
                    .id(("clipboard-history-row", index as u32))
                    .w_full()
                    .p(px(10.0))
                    .rounded(px(9.0))
                    .border_1()
                    .border_color(if pinned { rgb(0x806b36) } else { rgb(0x343b48) })
                    .bg(rgb(0x202630))
                    .flex()
                    .items_center()
                    .gap(px(10.0))
                    .child(
                        div()
                            .flex_1()
                            .min_w(px(0.0))
                            .flex()
                            .flex_col()
                            .gap(px(4.0))
                            .child(
                                div()
                                    .text_size(px(12.0))
                                    .text_color(rgb(0x55d6be))
                                    .child(format!("{kind_label} · {timestamp}{}", if pinned { " · 已置顶" } else { "" })),
                            )
                            .child(
                                div()
                                    .text_color(rgb(0xe8eaf0))
                                    .child(preview),
                            ),
                    )
                    .child(
                        div()
                            .id(("history-copy", index as u32))
                            .px(px(8.0))
                            .py(px(6.0))
                            .rounded(px(6.0))
                            .bg(rgb(0x276749))
                            .cursor_pointer()
                            .on_click(cx.listener(move |this, _, _, cx| {
                                this.copy_history_item(id_copy.clone(), cx);
                            }))
                            .child("复制"),
                    )
                    .child(
                        div()
                            .id(("history-pin", index as u32))
                            .px(px(8.0))
                            .py(px(6.0))
                            .rounded(px(6.0))
                            .bg(rgb(0x354b70))
                            .cursor_pointer()
                            .on_click(cx.listener(move |this, _, _, cx| {
                                this.pin_history_item(id_pin.clone(), cx);
                            }))
                            .child("贴出"),
                    )
                    .child(
                        div()
                            .id(("history-toggle-pin", index as u32))
                            .px(px(8.0))
                            .py(px(6.0))
                            .rounded(px(6.0))
                            .bg(rgb(0x806b36))
                            .cursor_pointer()
                            .on_click(cx.listener(move |this, _, _, cx| {
                                this.toggle_history_pin(id_toggle.clone(), pinned, cx);
                            }))
                            .child(if pinned { "取消置顶" } else { "置顶" }),
                    )
                    .child(
                        div()
                            .id(("history-delete", index as u32))
                            .px(px(8.0))
                            .py(px(6.0))
                            .rounded(px(6.0))
                            .bg(rgb(0x70404a))
                            .cursor_pointer()
                            .on_click(cx.listener(move |this, _, _, cx| {
                                this.delete_history_item(id_delete.clone(), cx);
                            }))
                            .child("删除"),
                    )
            }))
    }

    fn render_settings(&self) -> impl IntoElement {
        div()
            .w_full()
            .flex()
            .flex_col()
            .gap(px(10.0))
            .child(
                div()
                    .text_size(px(16.0))
                    .font_weight(FontWeight::BOLD)
                    .child("Windows 使用说明"),
            )
            .child("F1：全局截图。F3：将剪贴板中的图像或文本贴到桌面。")
            .child("贴图窗口：滚轮缩放，Ctrl + 滚轮调整透明度，1/2 旋转，3/4 翻转。")
            .child("剪贴板历史默认保留最近 100 条未置顶内容；置顶内容不会被自动清理。")
            .child("历史数据库位于当前 Windows 用户的 %LOCALAPPDATA%\\DreamScreenshot\\clipboard-history.sqlite3。")
            .child("OCR 需要单独安装 Tesseract 及对应语言数据。")
    }

    fn clear_ocr_result(&mut self) {
        self.ocr_generation = self.ocr_generation.wrapping_add(1);
        self.ocr_result = None;
        self.selected_ocr_word = None;
    }

    fn current_annotation_color(&self) -> &str {
        if self.annotation_color.is_empty() {
            "ff595e"
        } else {
            self.annotation_color.trim_start_matches('#')
        }
    }

    fn push_annotation_undo_snapshot(&mut self, snapshot: Vec<Annotation>) {
        if self.annotation_history.len() == 50 {
            self.annotation_history.remove(0);
        }
        self.annotation_history.push(snapshot);
    }

    fn record_annotation_undo(&mut self) {
        self.push_annotation_undo_snapshot(self.annotations.clone());
    }

    fn add_annotation(&mut self, annotation: Annotation) {
        if self.annotations.len() >= 500 {
            self.status = "单张图片最多保留 500 个标注，请先撤销或清空部分标注。".into();
            return;
        }
        self.record_annotation_undo();
        self.selected_annotation = Some(annotation.id);
        self.annotations.push(annotation);
        self.status = format!("已添加标注 · 当前 {} 个", self.annotations.len());
    }

    fn choose_annotation_tool(
        &mut self,
        tool: AnnotationTool,
        _: &ClickEvent,
        _: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if tool == AnnotationTool::Text {
            let selected_text = self.selected_annotation.and_then(|id| {
                self.annotations.iter().find_map(|annotation| {
                    if annotation.id != id {
                        return None;
                    }
                    match &annotation.kind {
                        AnnotationKind::Text { text, .. } => Some(text.clone()),
                        _ => None,
                    }
                })
            });
            if let Some(entry) = self.annotation_text_entry.as_ref() {
                if let Some(text) = selected_text {
                    entry.update(cx, |entry, cx| entry.set_value(text, cx));
                } else if self.selected_annotation.is_some() {
                    entry.update(cx, |entry, cx| entry.set_value("", cx));
                }
            }
        }
        self.annotation_tool = tool;
        self.annotation_start = None;
        self.annotation_current = None;
        self.annotation_freehand_points.clear();
        self.annotation_move = None;
        self.drag_start = None;
        self.drag_current = None;
        self.status = match tool {
            AnnotationTool::Select => "选择工具：点击并拖动标注可移动；拖动空白区域可框选 OCR 选区。".into(),
            AnnotationTool::Rectangle => "矩形工具：在图片上拖动以绘制矩形。".into(),
            AnnotationTool::Ellipse => "椭圆工具：在图片上拖动以绘制椭圆。".into(),
            AnnotationTool::Arrow => "箭头工具：从起点拖到终点以绘制箭头。".into(),
            AnnotationTool::Freehand => "画笔工具：按住鼠标左键自由绘制。".into(),
            AnnotationTool::Text => "文字工具：先编辑文字内容，再点击图片放置标注。".into(),
        };
        cx.notify();
    }

    fn choose_annotation_color(
        &mut self,
        color: &'static str,
        _: &ClickEvent,
        _: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.annotation_color = color.to_owned();
        if let Some(index) = self
            .selected_annotation
            .and_then(|id| self.annotations.iter().position(|item| item.id == id))
        {
            if self.annotations[index].color != color {
                self.record_annotation_undo();
                self.annotations[index].color = color.to_owned();
                self.status = "已更新所选标注颜色。".into();
            }
        }
        cx.notify();
    }

    fn choose_annotation_stroke_width(
        &mut self,
        width: f32,
        _: &ClickEvent,
        _: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.annotation_stroke_width = width;
        if let Some(index) = self
            .selected_annotation
            .and_then(|id| self.annotations.iter().position(|item| item.id == id))
        {
            if (self.annotations[index].stroke_width - width).abs() > f32::EPSILON {
                self.record_annotation_undo();
                self.annotations[index].stroke_width = width;
                self.status = format!("已更新所选标注线宽为 {width:.0}px。");
            }
        }
        cx.notify();
    }

    fn update_selected_text_annotation(
        &mut self,
        _: &ClickEvent,
        _: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(selected) = self.selected_annotation else {
            return;
        };
        let text = self
            .annotation_text_entry
            .as_ref()
            .map(|entry| entry.read(cx).value().trim().to_owned())
            .unwrap_or_default();
        if text.is_empty() {
            self.status = "文字内容不能为空。".into();
            cx.notify();
            return;
        }
        let Some(index) = self.annotations.iter().position(|item| item.id == selected) else {
            return;
        };
        let is_text = matches!(&self.annotations[index].kind, AnnotationKind::Text { .. });
        if !is_text {
            return;
        }
        let same_text = matches!(
            &self.annotations[index].kind,
            AnnotationKind::Text { text: current, .. } if current == &text
        );
        if !same_text {
            self.record_annotation_undo();
            if let AnnotationKind::Text { text: current, .. } = &mut self.annotations[index].kind {
                *current = text;
            }
        }
        self.status = "已更新所选文字标注。".into();
        cx.notify();
    }

    fn undo_annotation(&mut self, _: &ClickEvent, _: &mut Window, cx: &mut Context<Self>) {
        if let Some(previous) = self.annotation_history.pop() {
            self.annotations = previous;
            self.selected_annotation = None;
            self.status = format!("已撤销 · 当前 {} 个标注", self.annotations.len());
            cx.notify();
        }
    }

    fn clear_annotations(&mut self, _: &ClickEvent, _: &mut Window, cx: &mut Context<Self>) {
        if self.annotations.is_empty() {
            return;
        }
        self.record_annotation_undo();
        self.annotations.clear();
        self.selected_annotation = None;
        self.status = "已清空所有标注，可以撤销恢复。".into();
        cx.notify();
    }

    fn delete_selected_annotation(
        &mut self,
        _: &ClickEvent,
        _: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(selected) = self.selected_annotation else {
            return;
        };
        let Some(index) = self.annotations.iter().position(|annotation| annotation.id == selected)
        else {
            self.selected_annotation = None;
            return;
        };
        self.record_annotation_undo();
        self.annotations.remove(index);
        self.selected_annotation = None;
        self.status = format!("已删除标注 · 剩余 {} 个", self.annotations.len());
        cx.notify();
    }


    fn start_region_capture(
        &mut self,
        _: &StartCapture,
        _window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.start_region_capture_inner(cx);
    }

    fn start_region_capture_inner(&mut self, cx: &mut Context<Self>) {
        if self.capture_overlay_active.swap(true, Ordering::AcqRel) {
            return;
        }
        self.status = "正在准备全屏截图…".into();
        cx.notify();

        // Hide all application windows before capture so the editor itself is
        // not included in the screenshot. Capture is performed off the UI thread.
        cx.hide();

        cx.spawn(async move |this, cx| {
            let result: anyhow::Result<(ImageDocument, Vec<capture::WindowRegion>)> =
                cx.background_spawn(async move {
                std::thread::sleep(Duration::from_millis(140));
                let captured = capture::capture_primary_monitor()?;
                let window_regions =
                    capture::list_window_regions(&captured.info).unwrap_or_default();
                let document = ImageDocument::from_capture(captured.image, captured.info.name)?;
                Ok((document, window_regions))
            }).await;

            let _ = this.update(cx, |this, cx| {
                match result {
                    Ok((document, window_regions)) => {
                        let bounds = cx
                            .primary_display()
                            .map(|display| display.bounds())
                            .unwrap_or_else(|| Bounds::maximized(None, cx));
                        let options = WindowOptions {
                            window_bounds: Some(WindowBounds::Fullscreen(bounds)),
                            titlebar: None,
                            kind: WindowKind::PopUp,
                            is_movable: false,
                            is_resizable: false,
                            ..Default::default()
                        };

                        let capture_active = Arc::clone(&this.capture_overlay_active);
                        match cx.open_window(options, move |_, cx| {
                            cx.new(|_| {
                                CaptureOverlay::new(document, capture_active, window_regions)
                            })
                        }) {
                            Ok(_handle) => cx.activate(true),
                            Err(error) => {
                                this.capture_overlay_active.store(false, Ordering::Release);
                                this.status = format!("无法打开截图选区层：{error:#}");
                                cx.activate(true);
                            }
                        }
                    }
                    Err(error) => {
                        this.capture_overlay_active.store(false, Ordering::Release);
                        this.status = format!("截图失败：{error:#}");
                        cx.activate(true);
                        cx.notify();
                    }
                }
            });
        }).detach();
    }

    fn refresh_monitors(&mut self, _: &ClickEvent, _: &mut Window, cx: &mut Context<Self>) {
        self.status = "正在枚举显示器…".into();
        cx.notify();

        cx.spawn(async move |this, cx| {
            let result = cx.background_spawn(async move { capture::list_monitors() }).await;
            let _ = this.update(cx, |this, cx| {
                match result {
                    Ok(monitors) => {
                        let previous = this.selected_monitor;
                        this.selected_monitor = previous
                            .filter(|index| monitors.iter().any(|monitor| monitor.index == *index))
                            .or_else(|| monitors.iter().find(|monitor| monitor.is_primary).map(|monitor| monitor.index))
                            .or_else(|| monitors.first().map(|monitor| monitor.index));
                        this.status = if monitors.is_empty() {
                            "没有检测到显示器。".into()
                        } else {
                            format!("已检测到 {} 台显示器。", monitors.len())
                        };
                        this.monitors = monitors;
                    }
                    Err(error) => {
                        this.status = format!("枚举显示器失败：{error:#}");
                    }
                }
                cx.notify();
            });
        })
        .detach();
    }

    fn select_monitor(
        &mut self,
        index: usize,
        _: &ClickEvent,
        _: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.monitors.iter().any(|monitor| monitor.index == index) {
            self.selected_monitor = Some(index);
            cx.notify();
        }
    }

    fn capture_selected_monitor(
        &mut self,
        _: &ClickEvent,
        _: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(index) = self.selected_monitor else {
            self.status = "请先刷新并选择显示器。".into();
            cx.notify();
            return;
        };

        self.status = "正在捕获所选显示器…".into();
        cx.notify();

        cx.spawn(async move |this, cx| {
            let result = cx.background_spawn(async move {
                let captured = capture::capture_monitor(index)?;
                ImageDocument::from_capture(captured.image, captured.info.name)
            }).await;

            let _ = this.update(cx, |this, cx| {
                this.set_document_result(result, "显示器截图完成");
                cx.notify();
            });
        })
        .detach();
    }

    fn capture_screen(&mut self, _: &ClickEvent, _: &mut Window, cx: &mut Context<Self>) {
        self.status = "正在捕获主显示器…".into();
        cx.notify();

        cx.spawn(async move |this, cx| {
            let result = cx
                .background_spawn(async move {
                    let captured = capture::capture_primary_monitor()?;
                    ImageDocument::from_capture(captured.image, captured.info.name)
                })
                .await;

            let _ = this.update(cx, |this, cx| {
                this.set_document_result(result, "截图完成");
                cx.notify();
            });
        })
        .detach();
    }

    fn choose_image(&mut self, _: &ClickEvent, _: &mut Window, cx: &mut Context<Self>) {
        let receiver = cx.prompt_for_paths(gpui::PathPromptOptions {
            files: true,
            directories: false,
            multiple: false,
            prompt: Some("选择图片".into()),
        });

        self.status = "等待选择图片…".into();
        cx.notify();

        cx.spawn(async move |this, cx| {
            let result = match receiver.await {
                Ok(Ok(Some(mut paths))) => {
                    if paths.is_empty() {
                        return;
                    }
                    let path: PathBuf = paths.remove(0);
                    cx.background_spawn(async move { ImageDocument::open(path) })
                        .await
                }
                Ok(Ok(None)) => return,
                Ok(Err(error)) => Err(error.into()),
                Err(_) => return,
            };

            let _ = this.update(cx, |this, cx| {
                this.set_document_result(result, "图片已导入");
                cx.notify();
            });
        })
        .detach();
    }

    fn set_document_result(&mut self, result: anyhow::Result<ImageDocument>, success: &str) {
        match result {
            Ok(document) => {
                self.status = format!("{success} · {} × {}", document.width(), document.height());
                self.active_document = Some(document);
                self.drag_start = None;
                self.drag_current = None;
                self.selection = None;
                self.clear_ocr_result();
                self.annotation_start = None;
                self.annotation_current = None;
                self.annotation_freehand_points.clear();
                self.annotations.clear();
                self.annotation_history.clear();
                self.selected_annotation = None;
                self.annotation_move = None;
                self.canvas_size = None;
            }
            Err(error) => {
                self.status = format!("操作失败：{error:#}");
            }
        }
    }

    fn begin_selection(
        &mut self,
        event: &MouseDownEvent,
        phase: DispatchPhase,
        hitbox: &Hitbox,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if phase != DispatchPhase::Bubble
            || event.button != MouseButton::Left
            || !hitbox.is_hovered(window)
        {
            return;
        }

        let Some(document) = self.active_document.as_ref() else {
            return;
        };
        let bounds = hitbox.bounds.clone();
        self.canvas_size = Some((
            f64::from(bounds.size.width),
            f64::from(bounds.size.height),
        ));

        let Some(image_point) = image_point_at(
            event.position,
            bounds,
            document.width(),
            document.height(),
            false,
        ) else {
            return;
        };

        match self.annotation_tool {
            AnnotationTool::Rectangle | AnnotationTool::Ellipse | AnnotationTool::Arrow | AnnotationTool::Freehand => {
                self.annotation_start = Some(image_point);
                self.annotation_current = Some(image_point);
                self.annotation_freehand_points.clear();
                if self.annotation_tool == AnnotationTool::Freehand {
                    self.annotation_freehand_points.push(AnnotationPoint {
                        x: image_point.x as f32,
                        y: image_point.y as f32,
                    });
                }
                self.status = format!("正在绘制{}…", self.annotation_tool.label());
                cx.notify();
                return;
            }
            AnnotationTool::Text => {
                let text = self
                    .annotation_text_entry
                    .as_ref()
                    .map(|entry| entry.read(cx).value().trim().to_owned())
                    .unwrap_or_default();
                if text.is_empty() {
                    self.status = "请先在文字输入框中填写标注内容。".into();
                } else if let Some(index) = self.selected_annotation.and_then(|selected| {
                    self.annotations.iter().position(|annotation| annotation.id == selected)
                }).filter(|index| {
                    matches!(&self.annotations[*index].kind, AnnotationKind::Text { .. })
                }) {
                    let same_text = matches!(
                        &self.annotations[index].kind,
                        AnnotationKind::Text { text: current, .. } if current == &text
                    );
                    if !same_text {
                        self.record_annotation_undo();
                        if let AnnotationKind::Text { text: current, .. } =
                            &mut self.annotations[index].kind
                        {
                            *current = text;
                        }
                    }
                    self.status = "已更新所选文字标注。".into();
                } else {
                    let text_width = estimated_text_width(&text, 24.0);
                    let max_x = (f64::from(document.width()) - f64::from(text_width)).max(0.0);
                    let max_y = (f64::from(document.height()) - 36.0).max(0.0);
                    let annotation = Annotation::new(
                        AnnotationKind::Text {
                            x: image_point.x.min(max_x) as f32,
                            y: image_point.y.min(max_y) as f32,
                            text,
                            font_size: 24.0,
                        },
                        self.current_annotation_color(),
                        self.annotation_stroke_width.max(2.0),
                    );
                    self.add_annotation(annotation);
                }
                cx.notify();
                return;
            }
            AnnotationTool::Select => {}
        }

        // A click inside an existing annotation selects it before OCR boxes
        // or an image-region drag can consume the pointer event.
        if let Some(annotation) = self
            .annotations
            .iter()
            .rev()
            .find(|annotation| annotation_hit_test(annotation, image_point))
        {
            self.selected_annotation = Some(annotation.id);
            self.annotation_color = annotation.color.clone();
            self.annotation_stroke_width = annotation.stroke_width;
            self.annotation_move = Some(AnnotationMoveState {
                id: annotation.id,
                start: image_point,
                original: annotation.clone(),
                history_before: self.annotations.clone(),
                changed: false,
            });
            self.status = "已选中标注，拖动可移动；颜色和线宽可直接调整。".into();
            cx.notify();
            return;
        }
        self.selected_annotation = None;
        self.annotation_move = None;

        // Prefer an OCR word hit over starting a drag selection.
        let local_point = ImagePoint {
            x: f64::from(event.position.x - bounds.origin.x),
            y: f64::from(event.position.y - bounds.origin.y),
        };
        let word_hit = ImageViewport::contain(
            Rect {
                x: 0.0,
                y: 0.0,
                width: f64::from(bounds.size.width),
                height: f64::from(bounds.size.height),
            },
            document.width(),
            document.height(),
        )
        .and_then(|viewport| viewport.to_image_point(local_point))
        .and_then(|point| {
            self.ocr_result.as_ref().and_then(|result| {
                result.words.iter().position(|word| {
                    point.x >= f64::from(word.left)
                        && point.y >= f64::from(word.top)
                        && point.x < f64::from(word.left) + f64::from(word.width)
                        && point.y < f64::from(word.top) + f64::from(word.height)
                })
            })
        });

        if let Some(index) = word_hit {
            self.selected_ocr_word = Some(index);
            self.status = "已选中 OCR 文字块，可以复制文字。".into();
            cx.notify();
            return;
        }

        if let Some(point) = image_point_at(
            event.position,
            bounds,
            document.width(),
            document.height(),
            false,
        ) {
            self.drag_start = Some(point);
            self.drag_current = Some(point);
            self.selection = None;
            self.clear_ocr_result();
            cx.notify();
        }
    }

    fn update_selection_drag(
        &mut self,
        event: &MouseMoveEvent,
        phase: DispatchPhase,
        hitbox: &Hitbox,
        cx: &mut Context<Self>,
    ) {
        if phase != DispatchPhase::Bubble {
            return;
        }

        let bounds = hitbox.bounds;
        self.canvas_size = Some((
            f64::from(bounds.size.width),
            f64::from(bounds.size.height),
        ));
        let Some(document) = self.active_document.as_ref() else {
            return;
        };

        if let Some(moving) = self.annotation_move.as_ref() {
            let move_data = (
                moving.id,
                moving.start,
                moving.original.clone(),
            );
            if let Some(pointer) = image_point_at(
                event.position,
                bounds,
                document.width(),
                document.height(),
                true,
            ) {
                let requested_dx = (pointer.x - move_data.1.x) as f32;
                let requested_dy = (pointer.y - move_data.1.y) as f32;
                let (dx, dy) = constrained_annotation_delta(
                    &move_data.2,
                    requested_dx,
                    requested_dy,
                    document.width(),
                    document.height(),
                );
                let changed = dx.abs() > 0.25 || dy.abs() > 0.25;
                let replacement = translate_annotation(&move_data.2, dx, dy);
                if let Some(annotation) = self
                    .annotations
                    .iter_mut()
                    .find(|annotation| annotation.id == move_data.0)
                {
                    *annotation = replacement;
                }
                if let Some(moving) = self.annotation_move.as_mut() {
                    moving.changed = changed;
                }
                cx.notify();
            }
            return;
        }

        if self.annotation_start.is_some() {
            if let Some(point) = image_point_at(
                event.position,
                bounds,
                document.width(),
                document.height(),
                true,
            ) {
                self.annotation_current = Some(point);
                if self.annotation_tool == AnnotationTool::Freehand {
                    let next = AnnotationPoint {
                        x: point.x as f32,
                        y: point.y as f32,
                    };
                    let append = self.annotation_freehand_points.last().is_none_or(|last| {
                        let dx = next.x - last.x;
                        let dy = next.y - last.y;
                        dx * dx + dy * dy >= 2.25
                    });
                    if append {
                        self.annotation_freehand_points.push(next);
                    }
                }
                cx.notify();
            }
            return;
        }

        if self.drag_start.is_none() {
            return;
        }

        if let Some(point) = image_point_at(
            event.position,
            bounds,
            document.width(),
            document.height(),
            true,
        ) {
            self.drag_current = Some(point);
            cx.notify();
        }
    }

    fn finish_selection_drag(
        &mut self,
        event: &MouseUpEvent,
        phase: DispatchPhase,
        hitbox: &Hitbox,
        cx: &mut Context<Self>,
    ) {
        if phase != DispatchPhase::Bubble || event.button != MouseButton::Left {
            return;
        }

        let bounds = hitbox.bounds;
        if let Some(moving) = self.annotation_move.take() {
            if moving.changed {
                self.push_annotation_undo_snapshot(moving.history_before);
                self.status = "已移动标注，可以撤销。".into();
            }
            cx.notify();
            return;
        }
        if let Some(start) = self.annotation_start.take() {
            let Some(document) = self.active_document.as_ref() else {
                self.annotation_current = None;
                self.annotation_freehand_points.clear();
                return;
            };
            let end = image_point_at(
                event.position,
                bounds,
                document.width(),
                document.height(),
                true,
            )
            .or(self.annotation_current);
            self.annotation_current = None;

            let color = self.current_annotation_color().to_owned();
            let stroke_width = self.annotation_stroke_width.max(2.0);
            let annotation_kind = match (self.annotation_tool, end) {
                (AnnotationTool::Rectangle, Some(end)) => {
                    let left = start.x.min(end.x);
                    let top = start.y.min(end.y);
                    let width = (start.x - end.x).abs();
                    let height = (start.y - end.y).abs();
                    (width >= 1.0 && height >= 1.0).then_some(AnnotationKind::Rectangle {
                        x: left as f32,
                        y: top as f32,
                        width: width as f32,
                        height: height as f32,
                    })
                }
                (AnnotationTool::Ellipse, Some(end)) => {
                    let left = start.x.min(end.x);
                    let top = start.y.min(end.y);
                    let width = (start.x - end.x).abs();
                    let height = (start.y - end.y).abs();
                    (width >= 1.0 && height >= 1.0).then_some(AnnotationKind::Ellipse {
                        x: left as f32,
                        y: top as f32,
                        width: width as f32,
                        height: height as f32,
                    })
                }
                (AnnotationTool::Arrow, Some(end)) => {
                    let distance = ((start.x - end.x).powi(2) + (start.y - end.y).powi(2)).sqrt();
                    (distance >= 2.0).then_some(AnnotationKind::Arrow {
                        from_x: start.x as f32,
                        from_y: start.y as f32,
                        to_x: end.x as f32,
                        to_y: end.y as f32,
                    })
                }
                (AnnotationTool::Freehand, Some(end)) => {
                    self.annotation_freehand_points.push(AnnotationPoint {
                        x: end.x as f32,
                        y: end.y as f32,
                    });
                    let points = self.annotation_freehand_points.clone();
                    (polyline_length(&points) >= 2.0)
                        .then_some(AnnotationKind::Freehand { points })
                }
                _ => None,
            };
            self.annotation_freehand_points.clear();
            if let Some(kind) = annotation_kind {
                self.add_annotation(Annotation::new(kind, color, stroke_width));
            } else {
                self.status = "标注范围太小，未创建标注。".into();
            }
            cx.notify();
            return;
        }

        let Some(start) = self.drag_start.take() else {
            return;
        };
        let Some(document) = self.active_document.as_ref() else {
            self.drag_current = None;
            return;
        };
        self.canvas_size = Some((
            f64::from(bounds.size.width),
            f64::from(bounds.size.height),
        ));
        let end = image_point_at(
            event.position,
            bounds,
            document.width(),
            document.height(),
            true,
        )
        .or(self.drag_current);

        self.drag_current = None;
        self.selection = end.and_then(|end| {
            SelectionRect::from_points(start, end, document.width(), document.height())
        });
        self.clear_ocr_result();
        self.status = if self.selection.is_some() {
            "已选择区域，可以裁剪或重新拖动。".into()
        } else {
            "选区太小，请拖动更大的区域。".into()
        };
        cx.notify();
    }

    fn cancel_selection(&mut self, _: &ClickEvent, _: &mut Window, cx: &mut Context<Self>) {
        self.drag_start = None;
        self.drag_current = None;
        self.selection = None;
        self.clear_ocr_result();
        self.status = "已取消选区。".into();
        cx.notify();
    }

    fn select_ocr_language(
        &mut self,
        language: String,
        _: &ClickEvent,
        _: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.ocr_languages.iter().any(|installed| installed == &language) {
            self.ocr_language = language;
            self.clear_ocr_result();
            self.status = format!("OCR 语言已切换为 {}。", self.ocr_language);
            cx.notify();
        }
    }

    fn copy_selected_ocr_word(
        &mut self,
        _: &ClickEvent,
        _: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(text) = self
            .selected_ocr_word
            .and_then(|index| self.ocr_result.as_ref()?.words.get(index))
            .map(|word| word.text.clone())
        else {
            return;
        };

        match crate::clipboard::write_text(&text) {
            Ok(()) => self.status = "已将所选 OCR 文字复制到剪贴板。".into(),
            Err(error) => self.status = format!("复制文字失败：{error:#}"),
        }
        cx.notify();
    }

    fn recognize_text(&mut self, _: &ClickEvent, _: &mut Window, cx: &mut Context<Self>) {
        let Some(document) = self.active_document.clone() else {
            return;
        };
        let selection = self.selection;
        let requested_language = self.ocr_language.clone();
        self.clear_ocr_result();
        let request_generation = self.ocr_generation;
        self.status = if selection.is_some() {
            "正在识别选区文字…".into()
        } else {
            "正在识别整张图片…".into()
        };
        cx.notify();

        cx.spawn(async move |this, cx| {
            let result = cx
                .background_spawn(async move {
                    let languages = ocr::available_languages()?;
                    anyhow::ensure!(
                        !languages.is_empty(),
                        "没有检测到 Tesseract 语言包，请安装 eng、chi_sim 或 chi_tra"
                    );
                    let language = if languages.contains(&requested_language) {
                        requested_language
                    } else if languages.iter().any(|item| item == "eng") {
                        "eng".to_owned()
                    } else {
                        languages[0].clone()
                    };

                    let image_width = document.width();
                    let image_height = document.height();
                    let (target, offset_x, offset_y) = match selection {
                        Some(selection) => {
                            let crop = selection
                                .to_pixels(image_width, image_height)
                                .ok_or_else(|| anyhow::anyhow!("选区不包含有效的图像区域"))?;
                            let target = document.crop_pixels(crop)?;
                            (target, crop.x, crop.y)
                        }
                        None => (document, 0, 0),
                    };

                    let Some(path) = target.preview_path() else {
                        anyhow::bail!("图像没有可供 OCR 使用的预览文件");
                    };
                    let recognized = ocr::recognize(path, &language)?;
                    let recognized = recognized.translate_and_clip(
                        offset_x,
                        offset_y,
                        image_width,
                        image_height,
                    );
                    Ok::<_, anyhow::Error>((recognized, languages, language))
                })
                .await;

            let _ = this.update(cx, |this, cx| {
                if this.ocr_generation != request_generation {
                    return;
                }
                match result {
                    Ok((result, languages, language)) => {
                        this.status = format!(
                            "OCR 完成 · 语言 {} · {} 个文字块",
                            language,
                            result.words.len()
                        );
                        this.ocr_languages = languages;
                        this.ocr_language = language;
                        this.ocr_result = Some(result);
                    }
                    Err(error) => {
                        this.status = format!("OCR 失败：{error:#}");
                        this.ocr_result = None;
                    }
                }
                cx.notify();
            });
        })
        .detach();
    }


    fn output_document(&self) -> anyhow::Result<ImageDocument> {
        let document = self
            .active_document
            .as_ref()
            .ok_or_else(|| anyhow::anyhow!("请先截图或导入图片"))?;

        // Flatten vector annotations before cropping so the exported selection
        // keeps the same source-image coordinate system as the editor canvas.
        let output = if self.annotations.is_empty() {
            document.clone()
        } else {
            let mut image = document.image().to_rgba8();
            crate::annotation_render::draw_annotations(&mut image, &self.annotations);
            ImageDocument::from_capture(
                image::DynamicImage::ImageRgba8(image),
                "Annotated image",
            )?
        };

        match self.selection {
            Some(selection) => output.crop(selection),
            None => Ok(output),
        }
    }

    fn has_unflattened_text_annotations(&self) -> bool {
        self.annotations.iter().any(|annotation| {
            matches!(&annotation.kind, AnnotationKind::Text { .. })
        })
    }

    fn copy_current_image(&mut self, cx: &mut Context<Self>) {
        let text_annotations_pending = self.has_unflattened_text_annotations();
        let result = self
            .output_document()
            .and_then(|document| {
                crate::clipboard::write_image(document.image())?;
                Ok((document.width(), document.height()))
            });

        self.status = match result {
            Ok((width, height)) => format!(
                "已复制图像到系统剪贴板 · {width} × {height} px{}",
                if text_annotations_pending {
                    "（文字标注尚未合成到图片）"
                } else {
                    ""
                }
            ),
            Err(error) => format!("复制图像失败：{error:#}"),
        };
        cx.notify();
    }

    fn save_current_image(&mut self, cx: &mut Context<Self>) {
        let document = match self.output_document() {
            Ok(document) => document,
            Err(error) => {
                self.status = format!("无法保存图像：{error:#}");
                cx.notify();
                return;
            }
        };

        let text_annotations_pending = self.has_unflattened_text_annotations();
        let directory = std::env::current_dir().unwrap_or_else(|_| PathBuf::from("."));
        let receiver = cx.prompt_for_new_path(&directory, Some("Screenshot.png"));
        self.status = "请选择 PNG 保存位置…".into();
        cx.notify();

        cx.spawn(async move |this, cx| {
            let result = match receiver.await {
                Ok(Ok(Some(mut path))) => {
                    let is_png = path
                        .extension()
                        .is_some_and(|extension| extension.to_string_lossy().eq_ignore_ascii_case("png"));
                    if !is_png {
                        path.set_extension("png");
                    }

                    cx.background_spawn(async move {
                        document.save_png(&path).map(|()| path)
                    })
                    .await
                    .map(|path| format!(
                        "PNG 已保存：{}{}",
                        path.display(),
                        if text_annotations_pending {
                            "（文字标注尚未合成到图片）"
                        } else {
                            ""
                        }
                    ))
                }
                Ok(Ok(None)) => return,
                Ok(Err(error)) => Err(error.into()),
                Err(_) => return,
            };

            let _ = this.update(cx, |this, cx| {
                this.status = match result {
                    Ok(message) => message,
                    Err(error) => format!("保存 PNG 失败：{error:#}"),
                };
                cx.notify();
            });
        })
        .detach();
    }

    fn paste_clipboard_content(&mut self, cx: &mut Context<Self>) {
        self.status = "正在读取系统剪贴板…".into();
        cx.notify();

        cx.spawn(async move |this, cx| {
            let result: anyhow::Result<Option<PinnedClipboardContent>> = cx
                .background_spawn(async move {
                    match crate::clipboard::read_for_pinning()? {
                        Some(crate::clipboard::ClipboardPayload::Image { png, .. }) => {
                            let image = image::load_from_memory(&png)?;
                            Ok(Some(PinnedClipboardContent::Image(
                                ImageDocument::from_clipboard(image)?,
                            )))
                        }
                        Some(crate::clipboard::ClipboardPayload::Text { text }) => {
                            Ok(Some(PinnedClipboardContent::Text(text)))
                        }
                        None => Ok(None),
                    }
                })
                .await;

            let _ = this.update(cx, |this, cx| {
                match result {
                    Ok(Some(PinnedClipboardContent::Image(document))) => {
                        match pin_window::open(document, cx) {
                            Ok(()) => this.status =
                                "已贴出剪贴板图像。滚轮缩放，Ctrl+滚轮调整透明度，1/2 旋转，3/4 翻转。".into(),
                            Err(error) => this.status = format!("创建图像贴图失败：{error:#}"),
                        }
                    }
                    Ok(Some(PinnedClipboardContent::Text(text))) => {
                        match pin_window::open_text(text, cx) {
                            Ok(()) => this.status =
                                "已将剪贴板文本/颜色信息贴到屏幕。滚轮缩放，Ctrl+滚轮调整透明度。".into(),
                            Err(error) => this.status = format!("创建文本贴图失败：{error:#}"),
                        }
                    }
                    Ok(None) => this.status = "系统剪贴板中没有可贴出的图像或文本。".into(),
                    Err(error) => this.status = format!("读取剪贴板失败：{error:#}"),
                }
                cx.notify();
            });
        })
        .detach();
    }

    fn pin_current_image(&mut self, cx: &mut Context<Self>) {
        let text_annotations_pending = self.has_unflattened_text_annotations();
        match self.output_document() {
            Ok(document) => match pin_window::open(document, cx) {
                Ok(()) => {
                    self.status = format!(
                        "已创建置顶贴图窗口；可拖动移动、拖动边缘调整大小。{}",
                        if text_annotations_pending {
                            "文字标注尚未合成到贴图。"
                        } else {
                            ""
                        }
                    );
                }
                Err(error) => {
                    self.status = format!("创建置顶贴图失败：{error:#}");
                }
            },
            Err(error) => {
                self.status = format!("无法贴图：{error:#}");
            }
        }
        cx.notify();
    }

    fn crop_selection(&mut self, _: &ClickEvent, _: &mut Window, cx: &mut Context<Self>) {
        let (Some(document), Some(selection)) =
            (self.active_document.clone(), self.selection)
        else {
            return;
        };

        self.status = "正在裁剪图片…".into();
        cx.notify();

        cx.spawn(async move |this, cx| {
            let result = cx
                .background_spawn(async move { document.crop(selection) })
                .await;

            let _ = this.update(cx, |this, cx| {
                this.set_document_result(result, "裁剪完成");
                cx.notify();
            });
        })
        .detach();
    }
}

fn image_point_at(
    position: UiPoint<Pixels>,
    bounds: Bounds<Pixels>,
    image_width: u32,
    image_height: u32,
    clamp_to_image: bool,
) -> Option<ImagePoint> {
    let width = f64::from(bounds.size.width);
    let height = f64::from(bounds.size.height);
    let viewport = ImageViewport::contain(
        Rect {
            x: 0.0,
            y: 0.0,
            width,
            height,
        },
        image_width,
        image_height,
    )?;

    let mut local = ImagePoint {
        x: f64::from(position.x - bounds.origin.x),
        y: f64::from(position.y - bounds.origin.y),
    };

    if clamp_to_image {
        local.x = local.x.clamp(viewport.content.x, viewport.content.right());
        local.y = local.y.clamp(viewport.content.y, viewport.content.bottom());
    }

    viewport.to_image_point(local)
}


fn polyline_length(points: &[AnnotationPoint]) -> f32 {
    points
        .windows(2)
        .map(|segment| {
            let dx = segment[1].x - segment[0].x;
            let dy = segment[1].y - segment[0].y;
            dx.hypot(dy)
        })
        .sum()
}

fn estimated_text_width(text: &str, font_size: f32) -> f32 {
    text.chars()
        .map(|character| if character.is_ascii() { font_size * 0.65 } else { font_size })
        .sum()
}

fn annotation_bounds(annotation: &Annotation) -> (f32, f32, f32, f32) {
    match &annotation.kind {
        AnnotationKind::Rectangle { x, y, width, height }
        | AnnotationKind::Ellipse { x, y, width, height } => {
            (*x, *y, *x + *width, *y + *height)
        }
        AnnotationKind::Arrow { from_x, from_y, to_x, to_y } => (
            from_x.min(*to_x),
            from_y.min(*to_y),
            from_x.max(*to_x),
            from_y.max(*to_y),
        ),
        AnnotationKind::Text { x, y, text, font_size } => {
            let width = estimated_text_width(text, *font_size);
            (*x, *y, *x + width, *y + *font_size * 1.5)
        }
        AnnotationKind::Freehand { points } => {
            let mut min_x = f32::INFINITY;
            let mut min_y = f32::INFINITY;
            let mut max_x = f32::NEG_INFINITY;
            let mut max_y = f32::NEG_INFINITY;
            for point in points {
                min_x = min_x.min(point.x);
                min_y = min_y.min(point.y);
                max_x = max_x.max(point.x);
                max_y = max_y.max(point.y);
            }
            (min_x, min_y, max_x, max_y)
        }
    }
}

fn constrained_annotation_delta(
    annotation: &Annotation,
    dx: f32,
    dy: f32,
    image_width: u32,
    image_height: u32,
) -> (f32, f32) {
    let (left, top, right, bottom) = annotation_bounds(annotation);
    let max_dx = image_width as f32 - right;
    let max_dy = image_height as f32 - bottom;
    (
        dx.clamp(-left, max_dx.max(-left)),
        dy.clamp(-top, max_dy.max(-top)),
    )
}

fn translate_annotation(annotation: &Annotation, dx: f32, dy: f32) -> Annotation {
    let kind = match &annotation.kind {
        AnnotationKind::Rectangle { x, y, width, height } => AnnotationKind::Rectangle {
            x: *x + dx,
            y: *y + dy,
            width: *width,
            height: *height,
        },
        AnnotationKind::Ellipse { x, y, width, height } => AnnotationKind::Ellipse {
            x: *x + dx,
            y: *y + dy,
            width: *width,
            height: *height,
        },
        AnnotationKind::Arrow { from_x, from_y, to_x, to_y } => AnnotationKind::Arrow {
            from_x: *from_x + dx,
            from_y: *from_y + dy,
            to_x: *to_x + dx,
            to_y: *to_y + dy,
        },
        AnnotationKind::Text { x, y, text, font_size } => AnnotationKind::Text {
            x: *x + dx,
            y: *y + dy,
            text: text.clone(),
            font_size: *font_size,
        },
        AnnotationKind::Freehand { points } => AnnotationKind::Freehand {
            points: points.iter().map(|point| AnnotationPoint {
                x: point.x + dx,
                y: point.y + dy,
            }).collect(),
        },
    };
    Annotation {
        id: annotation.id,
        kind,
        color: annotation.color.clone(),
        stroke_width: annotation.stroke_width,
    }
}

fn annotation_color(color: &str) -> u32 {
    let color = color.trim().trim_start_matches('#');
    u32::from_str_radix(color, 16).unwrap_or(0xff595e) & 0x00ff_ffff
}

fn color_to_hsla(color: u32) -> gpui::Hsla {
    let red = ((color >> 16) & 0xff) as f32 / 255.0;
    let green = ((color >> 8) & 0xff) as f32 / 255.0;
    let blue = (color & 0xff) as f32 / 255.0;
    let max = red.max(green).max(blue);
    let min = red.min(green).min(blue);
    let delta = max - min;
    let lightness = (max + min) * 0.5;
    let saturation = if delta == 0.0 { 0.0 } else {
        delta / (1.0 - (2.0 * lightness - 1.0).abs())
    };
    let hue = if delta == 0.0 { 0.0 } else if max == red {
        ((green - blue) / delta).rem_euclid(6.0) / 6.0
    } else if max == green {
        ((blue - red) / delta + 2.0) / 6.0
    } else {
        ((red - green) / delta + 4.0) / 6.0
    };
    hsla(hue, saturation, lightness, 1.0)
}

fn image_to_ui_point(
    viewport: ImageViewport,
    bounds: Bounds<Pixels>,
    x: f32,
    y: f32,
) -> UiPoint<Pixels> {
    point(
        bounds.origin.x + px((viewport.content.x + f64::from(x) * viewport.scale) as f32),
        bounds.origin.y + px((viewport.content.y + f64::from(y) * viewport.scale) as f32),
    )
}

pub(crate) fn paint_annotations(
    bounds: Bounds<Pixels>,
    viewport: Option<ImageViewport>,
    annotations: &[Annotation],
    selected: Option<Uuid>,
    window: &mut Window,
    cx: &mut gpui::App,
) {
    let Some(viewport) = viewport else {
        return;
    };

    for annotation in annotations {
        let is_selected = selected == Some(annotation.id);
        let color = if is_selected {
            0xf6c85f
        } else {
            annotation_color(&annotation.color)
        };
        let stroke_width = px(
            (annotation.stroke_width.max(1.0) * viewport.scale as f32).max(1.0),
        );

        match &annotation.kind {
            AnnotationKind::Rectangle {
                x,
                y,
                width,
                height,
            } => {
                if *width <= 0.0 || *height <= 0.0 {
                    continue;
                }
                let left = *x;
                let top = *y;
                let right = *x + *width;
                let bottom = *y + *height;
                let mut path = PathBuilder::stroke(stroke_width);
                path.move_to(image_to_ui_point(viewport, bounds, left, top));
                path.line_to(image_to_ui_point(viewport, bounds, right, top));
                path.line_to(image_to_ui_point(viewport, bounds, right, bottom));
                path.line_to(image_to_ui_point(viewport, bounds, left, bottom));
                path.close();
                if let Ok(path) = path.build() {
                    window.paint_path(path, rgb(color));
                }
            }
            AnnotationKind::Ellipse {
                x,
                y,
                width,
                height,
            } => {
                if *width <= 0.0 || *height <= 0.0 {
                    continue;
                }

                let center_x = *x + *width * 0.5;
                let center_y = *y + *height * 0.5;
                let radius_x = *width * 0.5;
                let radius_y = *height * 0.5;
                let segments = 64;
                let mut path = PathBuilder::stroke(stroke_width);

                for index in 0..=segments {
                    let angle = std::f32::consts::TAU * index as f32 / segments as f32;
                    let px_x = center_x + radius_x * angle.cos();
                    let px_y = center_y + radius_y * angle.sin();
                    let ui_point = image_to_ui_point(viewport, bounds, px_x, px_y);
                    if index == 0 {
                        path.move_to(ui_point);
                    } else {
                        path.line_to(ui_point);
                    }
                }

                if let Ok(path) = path.build() {
                    window.paint_path(path, rgb(color));
                }
            }
            AnnotationKind::Arrow {
                from_x,
                from_y,
                to_x,
                to_y,
            } => {
                let from = image_to_ui_point(viewport, bounds, *from_x, *from_y);
                let to = image_to_ui_point(viewport, bounds, *to_x, *to_y);
                let dx = f32::from(to.x - from.x);
                let dy = f32::from(to.y - from.y);
                let length = (dx * dx + dy * dy).sqrt();
                if length < 1.0 {
                    continue;
                }

                let ux = dx / length;
                let uy = dy / length;
                let head_length = (10.0 + f32::from(stroke_width) * 2.0).clamp(8.0, 22.0);
                let head_angle = 0.48_f32;
                let cos = head_angle.cos();
                let sin = head_angle.sin();
                let left_x = -ux * cos - (-uy) * sin;
                let left_y = -uy * cos + (-ux) * sin;
                let right_x = -ux * cos + (-uy) * sin;
                let right_y = -uy * cos - (-ux) * sin;

                let mut path = PathBuilder::stroke(stroke_width);
                path.move_to(from);
                path.line_to(to);
                path.move_to(to);
                path.line_to(point(
                    to.x - px(left_x * head_length),
                    to.y - px(left_y * head_length),
                ));
                path.move_to(to);
                path.line_to(point(
                    to.x - px(right_x * head_length),
                    to.y - px(right_y * head_length),
                ));
                if let Ok(path) = path.build() {
                    window.paint_path(path, rgb(color));
                }
            }
            AnnotationKind::Freehand { points } => {
                if points.len() < 2 {
                    continue;
                }
                let mut path = PathBuilder::stroke(stroke_width);
                path.move_to(image_to_ui_point(
                    viewport,
                    bounds,
                    points[0].x,
                    points[0].y,
                ));
                for item in points.iter().skip(1) {
                    path.line_to(image_to_ui_point(
                        viewport,
                        bounds,
                        item.x,
                        item.y,
                    ));
                }
                if let Ok(path) = path.build() {
                    window.paint_path(path, rgb(color));
                }
            }
            AnnotationKind::Text {
                x,
                y,
                text,
                font_size,
            } => {
                if text.is_empty() {
                    continue;
                }
                let origin = image_to_ui_point(viewport, bounds, *x, *y);
                let font_size = px((*font_size * viewport.scale as f32).clamp(8.0, 96.0));
                let text_style = window.text_style();
                let run = TextRun {
                    len: text.len(),
                    font: text_style.font(),
                    color: color_to_hsla(color),
                    ..Default::default()
                };
                let line = window
                    .text_system()
                    .shape_line(text.clone().into(), font_size, &[run]);
                let text_height = px((f32::from(font_size) * 1.25).max(12.0));
                let _ = line.paint(
                    origin,
                    text_height,
                    TextAlign::Left,
                    None,
                    window,
                    cx,
                );
                if is_selected {
                    let width = px(estimated_text_width(text, f32::from(font_size)).max(8.0));
                    let height = text_height;
                    let mut highlight = PathBuilder::stroke(px(1.0));
                    highlight.move_to(origin);
                    highlight.line_to(point(origin.x + width, origin.y));
                    highlight.line_to(point(origin.x + width, origin.y + height));
                    highlight.line_to(point(origin.x, origin.y + height));
                    highlight.close();
                    if let Ok(path) = highlight.build() {
                        window.paint_path(path, rgb(0xf6c85f));
                    }
                }
            }
        }
    }
}

fn point_segment_distance(point: ImagePoint, a: ImagePoint, b: ImagePoint) -> f64 {
    let dx = b.x - a.x;
    let dy = b.y - a.y;
    let length_squared = dx * dx + dy * dy;
    if length_squared <= f64::EPSILON {
        return ((point.x - a.x).powi(2) + (point.y - a.y).powi(2)).sqrt();
    }
    let t = (((point.x - a.x) * dx + (point.y - a.y) * dy) / length_squared)
        .clamp(0.0, 1.0);
    let closest_x = a.x + t * dx;
    let closest_y = a.y + t * dy;
    ((point.x - closest_x).powi(2) + (point.y - closest_y).powi(2)).sqrt()
}

fn annotation_hit_test(annotation: &Annotation, point: ImagePoint) -> bool {
    let tolerance = f64::from(annotation.stroke_width.max(2.0)) * 2.0 + 6.0;
    match &annotation.kind {
        AnnotationKind::Rectangle {
            x,
            y,
            width,
            height,
        } => {
            let left = f64::from(*x) - tolerance;
            let top = f64::from(*y) - tolerance;
            let right = f64::from(*x + *width) + tolerance;
            let bottom = f64::from(*y + *height) + tolerance;
            point.x >= left && point.x <= right && point.y >= top && point.y <= bottom
        }
        AnnotationKind::Ellipse {
            x,
            y,
            width,
            height,
        } => {
            if *width <= 0.0 || *height <= 0.0 {
                false
            } else {
                let radius_x = f64::from(*width) * 0.5;
                let radius_y = f64::from(*height) * 0.5;
                let center_x = f64::from(*x) + radius_x;
                let center_y = f64::from(*y) + radius_y;
                let normalized = (((point.x - center_x) / radius_x).powi(2)
                    + ((point.y - center_y) / radius_y).powi(2))
                .sqrt();
                normalized <= 1.0 + tolerance / radius_x.min(radius_y).max(1.0)
            }
        }
        AnnotationKind::Arrow {
            from_x,
            from_y,
            to_x,
            to_y,
        } => {
            point_segment_distance(
                point,
                ImagePoint {
                    x: f64::from(*from_x),
                    y: f64::from(*from_y),
                },
                ImagePoint {
                    x: f64::from(*to_x),
                    y: f64::from(*to_y),
                },
            ) <= tolerance
        }
        AnnotationKind::Text {
            x,
            y,
            text,
            font_size,
        } => {
            let left = f64::from(*x) - tolerance;
            let top = f64::from(*y) - tolerance;
            let right = f64::from(*x)
                + f64::from(estimated_text_width(text, *font_size))
                + tolerance;
            let bottom = f64::from(*y) + f64::from(*font_size) * 1.5 + tolerance;
            point.x >= left && point.x <= right && point.y >= top && point.y <= bottom
        }
        AnnotationKind::Freehand { points } => points.windows(2).any(|segment| {
            point_segment_distance(
                point,
                ImagePoint {
                    x: f64::from(segment[0].x),
                    y: f64::from(segment[0].y),
                },
                ImagePoint {
                    x: f64::from(segment[1].x),
                    y: f64::from(segment[1].y),
                },
            ) <= tolerance
        }),
    }
}

#[cfg(test)]
mod annotation_tests {
    use super::*;

    #[test]
    fn annotation_hit_test_handles_rectangle_arrow_text_and_freehand() {
        let rectangle = Annotation::new(
            AnnotationKind::Rectangle {
                x: 10.0,
                y: 10.0,
                width: 80.0,
                height: 40.0,
            },
            "ff595e",
            2.0,
        );
        assert!(annotation_hit_test(
            &rectangle,
            ImagePoint { x: 12.0, y: 12.0 }
        ));
        assert!(!annotation_hit_test(
            &rectangle,
            ImagePoint { x: 150.0, y: 150.0 }
        ));

        let ellipse = Annotation::new(
            AnnotationKind::Ellipse {
                x: 20.0,
                y: 20.0,
                width: 80.0,
                height: 40.0,
            },
            "8ac926",
            2.0,
        );
        assert!(annotation_hit_test(
            &ellipse,
            ImagePoint { x: 60.0, y: 20.0 }
        ));
        assert!(!annotation_hit_test(
            &ellipse,
            ImagePoint { x: 10.0, y: 10.0 }
        ));

        let arrow = Annotation::new(
            AnnotationKind::Arrow {
                from_x: 0.0,
                from_y: 0.0,
                to_x: 100.0,
                to_y: 100.0,
            },
            "1982c4",
            2.0,
        );
        assert!(annotation_hit_test(
            &arrow,
            ImagePoint { x: 50.0, y: 51.0 }
        ));

        let text = Annotation::new(
            AnnotationKind::Text {
                x: 20.0,
                y: 20.0,
                text: "标注".into(),
                font_size: 24.0,
            },
            "ffffff",
            2.0,
        );
        assert!(annotation_hit_test(
            &text,
            ImagePoint { x: 22.0, y: 22.0 }
        ));

        let freehand = Annotation::new(
            AnnotationKind::Freehand {
                points: vec![
                    AnnotationPoint { x: 0.0, y: 0.0 },
                    AnnotationPoint { x: 100.0, y: 0.0 },
                    AnnotationPoint { x: 100.0, y: 100.0 },
                ],
            },
            "8ac926",
            2.0,
        );
        assert!(annotation_hit_test(
            &freehand,
            ImagePoint { x: 50.0, y: 2.0 }
        ));
        assert!(!annotation_hit_test(
            &freehand,
            ImagePoint { x: 50.0, y: 30.0 }
        ));
    }
}

impl Render for DreamScreenshotApp {
    fn render(&mut self, _window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let tabs = ["截图与 OCR", "剪贴板历史", "设置"];
        let document = self.active_document.clone();
        let preview = document
            .as_ref()
            .and_then(|document| document.preview_path().map(|path| path.to_path_buf()));
        let dimensions = document
            .as_ref()
            .map(|document| format!("{} × {} px", document.width(), document.height()));
        let origin = document
            .as_ref()
            .map(|document| match &document.origin {
                ImageOrigin::File { path } => format!("文件：{}", path.display()),
                ImageOrigin::ScreenCapture { monitor_name, .. } => {
                    format!("屏幕捕获：{monitor_name}")
                }
                ImageOrigin::Clipboard { .. } => "系统剪贴板图像".to_owned(),
                ImageOrigin::Derived { parent_id } => format!("裁剪结果 · 来源 {parent_id}"),
            });

        let active_selection = self.selection.or_else(|| {
            let (Some(start), Some(end), Some(document)) = (
                self.drag_start,
                self.drag_current,
                document.as_ref(),
            ) else {
                return None;
            };
            SelectionRect::from_points(start, end, document.width(), document.height())
        });

        let selection_overlay = match (
            active_selection,
            document.as_ref(),
            self.canvas_size,
        ) {
            (Some(selection), Some(document), Some((width, height))) => {
                ImageViewport::contain(
                    Rect { x: 0.0, y: 0.0, width, height },
                    document.width(),
                    document.height(),
                )
                .map(|viewport| {
                    let rect = selection.rect;
                    (
                        viewport.content.x + rect.x * viewport.scale,
                        viewport.content.y + rect.y * viewport.scale,
                        rect.width * viewport.scale,
                        rect.height * viewport.scale,
                    )
                })
            }
            _ => None,
        };

        let ocr_word_overlays = match (
            self.ocr_result.as_ref(),
            document.as_ref(),
            self.canvas_size,
        ) {
            (Some(result), Some(document), Some((width, height))) => {
                ImageViewport::contain(
                    Rect {
                        x: 0.0,
                        y: 0.0,
                        width,
                        height,
                    },
                    document.width(),
                    document.height(),
                )
                .map(|viewport| {
                    result
                        .words
                        .iter()
                        .filter_map(|word| {
                            viewport.to_ui_rect(PixelRect {
                                x: word.left,
                                y: word.top,
                                width: word.width,
                                height: word.height,
                            })
                        })
                        .collect::<Vec<_>>()
                })
                .unwrap_or_default()
            }
            _ => Vec::new(),
        };

        let selection_text = active_selection
            .and_then(|selection| selection.to_pixels(
                document.as_ref()?.width(),
                document.as_ref()?.height(),
            ))
            .map(|rect| format!(
                "选区：X {} · Y {} · {} × {} px",
                rect.x, rect.y, rect.width, rect.height
            ));

        let mut annotations_to_paint = self.annotations.clone();
        if let (Some(start), Some(end)) = (self.annotation_start, self.annotation_current) {
            let kind = match self.annotation_tool {
                AnnotationTool::Rectangle => {
                    let left = start.x.min(end.x);
                    let top = start.y.min(end.y);
                    Some(AnnotationKind::Rectangle {
                        x: left as f32,
                        y: top as f32,
                        width: (start.x - end.x).abs() as f32,
                        height: (start.y - end.y).abs() as f32,
                    })
                }
                AnnotationTool::Ellipse => {
                    let left = start.x.min(end.x);
                    let top = start.y.min(end.y);
                    let width = (start.x - end.x).abs();
                    let height = (start.y - end.y).abs();
                    (width >= 1.0 && height >= 1.0).then_some(AnnotationKind::Ellipse {
                        x: left as f32,
                        y: top as f32,
                        width: width as f32,
                        height: height as f32,
                    })
                }
                AnnotationTool::Arrow => Some(AnnotationKind::Arrow {
                    from_x: start.x as f32,
                    from_y: start.y as f32,
                    to_x: end.x as f32,
                    to_y: end.y as f32,
                }),
                AnnotationTool::Freehand => {
                    let mut points = self.annotation_freehand_points.clone();
                    points.push(AnnotationPoint {
                        x: end.x as f32,
                        y: end.y as f32,
                    });
                    (points.len() >= 2).then_some(AnnotationKind::Freehand { points })
                }
                _ => None,
            };
            if let Some(kind) = kind {
                annotations_to_paint.push(Annotation {
                    id: Uuid::nil(),
                    kind,
                    color: self.current_annotation_color().to_owned(),
                    stroke_width: self.annotation_stroke_width.max(2.0),
                });
            }
        }
        let selected_annotation = self.selected_annotation;
        let image_dimensions = document
            .as_ref()
            .map(|document| (document.width(), document.height()));

        div()
            .flex()
            .flex_col()
            .size_full()
            .key_context("DreamScreenshot")
            .on_action(cx.listener(|this, action: &StartCapture, window, cx| {
                this.start_region_capture(action, window, cx);
            }))
            .on_action(cx.listener(|this, _: &CopyImage, _window, cx| {
                this.copy_current_image(cx);
            }))
            .on_action(cx.listener(|this, _: &SaveImage, _window, cx| {
                this.save_current_image(cx);
            }))
            .on_action(cx.listener(|this, _: &PinImage, _window, cx| {
                this.pin_current_image(cx);
            }))
            .on_action(cx.listener(|this, _: &PasteImage, _window, cx| {
                this.paste_clipboard_content(cx);
            }))
            .bg(rgb(0x17191f))
            .text_color(rgb(0xe8eaf0))
            .child(
                div()
                    .h(px(56.))
                    .px(px(20.))
                    .flex()
                    .items_center()
                    .justify_between()
                    .border_b_1()
                    .border_color(rgb(0x30343d))
                    .child(
                        div()
                            .text_size(px(18.))
                            .font_weight(FontWeight::BOLD)
                            .child("DreamScreenshot"),
                    )
                    .child(
                        div()
                            .flex()
                            .gap(px(8.))
                            .children(tabs.iter().enumerate().map(|(index, title)| {
                                div()
                                    .px(px(12.))
                                    .py(px(7.))
                                    .rounded(px(7.))
                                    .bg(if self.selected_tab == index {
                                        rgb(0x343b4a)
                                    } else {
                                        rgb(0x22262e)
                                    })
                                    .cursor_pointer()
                                    .on_click(cx.listener(move |this, _, _, cx| {
                                        this.selected_tab = index;
                                        if index == 1 {
                                            this.refresh_clipboard_history(cx);
                                        }
                                        cx.notify();
                                    }))
                                    .child(*title)
                            })),
                    ),
            )
            .child(
                div()
                    .id("main-content-scroll")
                    .flex_1()
                    .p(px(24.))
                    .gap(px(16.))
                    .overflow_y_scroll()
                    .child(
                        div()
                            .text_size(px(24.))
                            .font_weight(FontWeight::BOLD)
                            .child(match self.selected_tab {
                                1 => "本地剪贴板历史",
                                2 => "应用设置",
                                _ => "截图与图片输入",
                            }),
                    )
                    .child(
                        div()
                            .text_color(rgb(0xaeb5c2))
                            .child(match self.selected_tab {
                                1 => "本机剪贴板内容自动去重并保存，可复制、贴出、置顶或删除。",
                                2 => "快捷键、贴图操作与本地数据位置。",
                                _ => "选择工具用于框选/OCR；矩形、箭头和画笔支持拖动绘制，文字工具可输入后点击放置。所有标注均使用原图像素坐标。",
                            }),
                    )
                    .when(self.selected_tab == 0, |panel| {
                        panel
                    .child(
                        div()
                            .flex()
                            .flex_wrap()
                            .items_center()
                            .gap(px(8.))
                            .child(
                                div()
                                    .text_color(rgb(0xaeb5c2))
                                    .child("标注工具"),
                            )
                            .children([
                                AnnotationTool::Select,
                                AnnotationTool::Rectangle,
                                AnnotationTool::Ellipse,
                                AnnotationTool::Arrow,
                                AnnotationTool::Freehand,
                                AnnotationTool::Text,
                            ].iter().enumerate().map(|(index, tool)| {
                                let tool = *tool;
                                div()
                                    .id(("annotation-tool", index as u32))
                                    .px(px(11.))
                                    .py(px(7.))
                                    .rounded(px(7.))
                                    .bg(if self.annotation_tool == tool {
                                        rgb(0x354b70)
                                    } else {
                                        rgb(0x292e38)
                                    })
                                    .border_1()
                                    .border_color(if self.annotation_tool == tool {
                                        rgb(0x6e9bd8)
                                    } else {
                                        rgb(0x3a414d)
                                    })
                                    .cursor_pointer()
                                    .on_click(cx.listener(move |this, event, window, cx| {
                                        this.choose_annotation_tool(tool, event, window, cx);
                                    }))
                                    .child(tool.label())
                            }))
                            .child(div().text_color(rgb(0xaeb5c2)).child("颜色"))
                            .children([
                                ("ff595e", 0xff595e_u32),
                                ("ffca3a", 0xffca3a_u32),
                                ("8ac926", 0x8ac926_u32),
                                ("1982c4", 0x1982c4_u32),
                                ("ffffff", 0xffffff_u32),
                            ].iter().enumerate().map(|(index, (code, color))| {
                                let code = *code;
                                div()
                                    .id(("annotation-color", index as u32))
                                    .size(px(22.))
                                    .rounded(px(11.))
                                    .bg(rgb(*color))
                                    .border_2()
                                    .border_color(if self.current_annotation_color() == code {
                                        rgb(0x55d6be)
                                    } else {
                                        rgb(0x596273)
                                    })
                                    .cursor_pointer()
                                    .on_click(cx.listener(move |this, event, window, cx| {
                                        this.choose_annotation_color(code, event, window, cx);
                                    }))
                            }))
                            .child(div().text_color(rgb(0xaeb5c2)).child("线宽"))
                            .children([2.0_f32, 4.0, 8.0].iter().enumerate().map(|(index, width)| {
                                let width = *width;
                                div()
                                    .id(("annotation-stroke-width", index as u32))
                                    .px(px(9.))
                                    .py(px(5.))
                                    .rounded(px(6.))
                                    .bg(if (self.annotation_stroke_width.max(2.0) - width).abs() < f32::EPSILON {
                                        rgb(0x354b70)
                                    } else {
                                        rgb(0x292e38)
                                    })
                                    .border_1()
                                    .border_color(rgb(0x3a414d))
                                    .cursor_pointer()
                                    .child(format!("{width:.0}"))
                                    .on_click(cx.listener(move |this, event, window, cx| {
                                        this.choose_annotation_stroke_width(width, event, window, cx);
                                    }))
                            })),
                    )
                    .when(self.annotation_tool == AnnotationTool::Text, |panel| {
                        panel.child(
                            div()
                                .flex()
                                .items_center()
                                .gap(px(10.))
                                .child(div().text_color(rgb(0xaeb5c2)).child("文字内容"))
                                .when_some(self.annotation_text_entry.clone(), |row, entry| {
                                    row.child(entry)
                                })
                                .child(
                                    div()
                                        .text_color(rgb(0x7f8999))
                                        .text_size(px(12.))
                                        .child("编辑后点击图片放置文字；选中文本标注时会更新它"),
                                )
                                .when(
                                    self.selected_annotation.and_then(|id| {
                                        self.annotations.iter().find(|annotation| annotation.id == id)
                                    }).is_some_and(|annotation| {
                                        matches!(&annotation.kind, AnnotationKind::Text { .. })
                                    }),
                                    |row| row.child(
                                        div()
                                            .id("update-selected-text-annotation")
                                            .px(px(11.))
                                            .py(px(7.))
                                            .rounded(px(7.))
                                            .bg(rgb(0x354b70))
                                            .cursor_pointer()
                                            .on_click(cx.listener(Self::update_selected_text_annotation))
                                            .child("更新所选文字"),
                                    ),
                                ),
                        )
                    })
                    .child(
                        div()
                            .flex()
                            .flex_wrap()
                            .items_center()
                            .gap(px(8.))
                            .child(
                                div()
                                    .text_color(rgb(0xaeb5c2))
                                    .child(format!("标注 {}", self.annotations.len())),
                            )
                            .when(!self.annotation_history.is_empty(), |row| {
                                row.child(
                                    div()
                                        .id("undo-annotation")
                                        .px(px(11.))
                                        .py(px(7.))
                                        .rounded(px(7.))
                                        .bg(rgb(0x303640))
                                        .cursor_pointer()
                                        .on_click(cx.listener(Self::undo_annotation))
                                        .child("撤销"),
                                )
                            })
                            .when(self.selected_annotation.is_some(), |row| {
                                row.child(
                                    div()
                                        .id("delete-selected-annotation")
                                        .px(px(11.))
                                        .py(px(7.))
                                        .rounded(px(7.))
                                        .bg(rgb(0x70404a))
                                        .cursor_pointer()
                                        .on_click(cx.listener(Self::delete_selected_annotation))
                                        .child("删除选中"),
                                )
                            })
                            .when(!self.annotations.is_empty(), |row| {
                                row.child(
                                    div()
                                        .id("clear-annotations")
                                        .px(px(11.))
                                        .py(px(7.))
                                        .rounded(px(7.))
                                        .bg(rgb(0x70404a))
                                        .cursor_pointer()
                                        .on_click(cx.listener(Self::clear_annotations))
                                        .child("清空标注"),
                                )
                            }),
                    )
                    .child(
                        div()
                            .flex()
                            .gap(px(10.))
                            .child(
                                div()
                                    .id("capture-primary-display")
                                    .px(px(14.))
                                    .py(px(9.))
                                    .rounded(px(8.))
                                    .bg(rgb(0x354b70))
                                    .text_color(rgb(0xffffff))
                                    .cursor_pointer()
                                    .on_click(cx.listener(Self::capture_screen))
                                    .child("截取主显示器"),
                            )
                            .child(
                                div()
                                    .id("refresh-monitors")
                                    .px(px(14.))
                                    .py(px(9.))
                                    .rounded(px(8.))
                                    .bg(rgb(0x303640))
                                    .text_color(rgb(0xffffff))
                                    .cursor_pointer()
                                    .on_click(cx.listener(Self::refresh_monitors))
                                    .child("刷新显示器"),
                            )
                            .child(
                                div()
                                    .id("capture-selected-display")
                                    .px(px(14.))
                                    .py(px(9.))
                                    .rounded(px(8.))
                                    .bg(rgb(0x354b70))
                                    .text_color(rgb(0xffffff))
                                    .cursor_pointer()
                                    .on_click(cx.listener(Self::capture_selected_monitor))
                                    .child("截取所选显示器"),
                            )
                            .when(self.active_document.is_some(), |row| {
                                row.child(
                                    div()
                                        .id("copy-current-image")
                                        .px(px(14.))
                                        .py(px(9.))
                                        .rounded(px(8.))
                                        .bg(rgb(0x276749))
                                        .text_color(rgb(0xffffff))
                                        .cursor_pointer()
                                        .on_click(cx.listener(|this, _, _, cx| this.copy_current_image(cx)))
                                        .child(if self.selection.is_some() { "复制选区" } else { "复制图像" }),
                                )
                                .child(
                                    div()
                                        .id("save-current-image")
                                        .px(px(14.))
                                        .py(px(9.))
                                        .rounded(px(8.))
                                        .bg(rgb(0x303640))
                                        .text_color(rgb(0xffffff))
                                        .cursor_pointer()
                                        .on_click(cx.listener(|this, _, _, cx| this.save_current_image(cx)))
                                        .child(if self.selection.is_some() { "保存选区 PNG" } else { "保存 PNG" }),
                                )
                                .child(
                                    div()
                                        .id("pin-current-image")
                                        .px(px(14.))
                                        .py(px(9.))
                                        .rounded(px(8.))
                                        .bg(rgb(0x8a6d2f))
                                        .text_color(rgb(0xffffff))
                                        .cursor_pointer()
                                        .on_click(cx.listener(|this, _, _, cx| this.pin_current_image(cx)))
                                        .child("贴图置顶"),
                                )
                            })
                            .child(
                                div()
                                    .id("recognize-text")
                                    .px(px(14.))
                                    .py(px(9.))
                                    .rounded(px(8.))
                                    .bg(rgb(0x276749))
                                    .text_color(rgb(0xffffff))
                                    .cursor_pointer()
                                    .on_click(cx.listener(Self::recognize_text))
                                    .child(if self.selection.is_some() { "识别选区文字" } else { "识别整张图片" }),
                            )
                            .when(self.selected_ocr_word.is_some(), |row| {
                                row.child(
                                    div()
                                        .id("copy-selected-ocr-word")
                                        .px(px(14.))
                                        .py(px(9.))
                                        .rounded(px(8.))
                                        .bg(rgb(0x8a6d2f))
                                        .text_color(rgb(0xffffff))
                                        .cursor_pointer()
                                        .on_click(cx.listener(Self::copy_selected_ocr_word))
                                        .child("复制所选文字"),
                                )
                            })
                            .child(
                                div()
                                    .id("paste-clipboard-image")
                                    .px(px(14.))
                                    .py(px(9.))
                                    .rounded(px(8.))
                                    .bg(rgb(0x8a6d2f))
                                    .text_color(rgb(0xffffff))
                                    .cursor_pointer()
                                    .on_click(cx.listener(|this, _, _, cx| this.paste_clipboard_content(cx)))
                                    .child("F3 贴出剪贴板内容"),
                            )
                            .child(
                                div()
                                    .id("import-image")
                                    .px(px(14.))
                                    .py(px(9.))
                                    .rounded(px(8.))
                                    .bg(rgb(0x303640))
                                    .text_color(rgb(0xffffff))
                                    .cursor_pointer()
                                    .on_click(cx.listener(Self::choose_image))
                                    .child("导入图片"),
                            )
                            .when(self.selection.is_some(), |row| {
                                row.child(
                                    div()
                                        .id("crop-selection")
                                        .px(px(14.))
                                        .py(px(9.))
                                        .rounded(px(8.))
                                        .bg(rgb(0x276749))
                                        .text_color(rgb(0xffffff))
                                        .cursor_pointer()
                                        .on_click(cx.listener(Self::crop_selection))
                                        .child("裁剪选区"),
                                )
                                .child(
                                    div()
                                        .id("cancel-selection")
                                        .px(px(14.))
                                        .py(px(9.))
                                        .rounded(px(8.))
                                        .bg(rgb(0x303640))
                                        .text_color(rgb(0xffffff))
                                        .cursor_pointer()
                                        .on_click(cx.listener(Self::cancel_selection))
                                        .child("取消选区"),
                                )
                            }),
                    )
                    .when(!self.ocr_languages.is_empty(), |panel| {
                        panel.child(
                            div()
                                .flex()
                                .flex_wrap()
                                .items_center()
                                .gap(px(8.))
                                .child(div().text_color(rgb(0xaeb5c2)).child("OCR 语言"))
                                .children(self.ocr_languages.iter().enumerate().map(|(index, language)| {
                                    let code = language.clone();
                                    let label = match language.as_str() {
                                        "eng" => "English",
                                        "chi_sim" => "简体中文",
                                        "chi_tra" => "繁體中文",
                                        _ => language.as_str(),
                                    }.to_owned();
                                    div()
                                        .id(("ocr-language", index as u32))
                                        .px(px(10.))
                                        .py(px(6.))
                                        .rounded(px(6.))
                                        .bg(if self.ocr_language == code {
                                            rgb(0x276749)
                                        } else {
                                            rgb(0x292e38)
                                        })
                                        .border_1()
                                        .border_color(if self.ocr_language == code {
                                            rgb(0x55d6be)
                                        } else {
                                            rgb(0x3a414d)
                                        })
                                        .cursor_pointer()
                                        .on_click(cx.listener(move |this, event, window, cx| {
                                            this.select_ocr_language(code.clone(), event, window, cx);
                                        }))
                                        .child(label)
                                })),
                        )
                    })
                    .child(
                        div()
                            .flex()
                            .flex_wrap()
                            .gap(px(8.))
                            .children(self.monitors.iter().map(|monitor| {
                                let index = monitor.index;
                                let label = format!(
                                    "{} · {} × {}{}",
                                    monitor.name,
                                    monitor.width,
                                    monitor.height,
                                    if monitor.is_primary { " · 主显示器" } else { "" }
                                );
                                div()
                                    .id(("monitor-choice", index))
                                    .px(px(10.))
                                    .py(px(7.))
                                    .rounded(px(7.))
                                    .bg(if self.selected_monitor == Some(index) {
                                        rgb(0x276749)
                                    } else {
                                        rgb(0x292e38)
                                    })
                                    .border_1()
                                    .border_color(if self.selected_monitor == Some(index) {
                                        rgb(0x55d6be)
                                    } else {
                                        rgb(0x3a414d)
                                    })
                                    .cursor_pointer()
                                    .on_click(cx.listener(move |this, event, window, cx| {
                                        this.select_monitor(index, event, window, cx);
                                    }))
                                    .child(label)
                            })),
                    )
                    .child(
                        div()
                            .relative()
                            .flex_1()
                            .w_full()
                            .min_h(px(280.))
                            .rounded(px(12.))
                            .border_1()
                            .border_color(rgb(0x3a414d))
                            .bg(rgb(0x1d2028))
                            .flex()
                            .items_center()
                            .justify_center()
                            .when_some(preview, |container, path| {
                                container.child(
                                    img(path)
                                        .size_full()
                                        .object_fit(ObjectFit::Contain),
                                )
                            })
                            .when(self.active_document.is_none(), |container| {
                                container.child(
                                    div()
                                        .text_color(rgb(0x7f8999))
                                        .child("尚未打开图片"),
                                )
                            })
                            .when_some(selection_overlay, |container, (x, y, width, height)| {
                                container.child(
                                    div()
                                        .absolute()
                                        .left(px(x as f32))
                                        .top(px(y as f32))
                                        .w(px(width as f32))
                                        .h(px(height as f32))
                                        .border_2()
                                        .border_color(rgb(0x55d6be))
                                        .bg(rgba(0x55d6be18)),
                                )
                            })
                            .children(ocr_word_overlays.iter().enumerate().map(|(index, rect)| {
                                let selected = self.selected_ocr_word == Some(index);
                                div()
                                    .id(("ocr-word-box", index as u32))
                                    .absolute()
                                    .left(px(rect.x as f32))
                                    .top(px(rect.y as f32))
                                    .w(px(rect.width as f32))
                                    .h(px(rect.height as f32))
                                    .border_1()
                                    .when(selected, |overlay| overlay.border_2())
                                    .border_color(if selected {
                                        rgb(0xf6c85f)
                                    } else {
                                        rgb(0x55d6be)
                                    })
                                    .bg(if selected {
                                        rgba(0xf6c85f30)
                                    } else {
                                        rgba(0x55d6be18)
                                    })
                            }))
                            .when_some(image_dimensions, |container, (image_width, image_height)| {
                                let annotations = annotations_to_paint.clone();
                                container.child(
                                    canvas(
                                        move |bounds, _window, _cx| {
                                            ImageViewport::contain(
                                                Rect {
                                                    x: 0.0,
                                                    y: 0.0,
                                                    width: f64::from(bounds.size.width),
                                                    height: f64::from(bounds.size.height),
                                                },
                                                image_width,
                                                image_height,
                                            )
                                        },
                                        move |bounds, viewport, window, cx| {
                                            paint_annotations(
                                                bounds,
                                                viewport,
                                                &annotations,
                                                selected_annotation,
                                                window,
                                                cx,
                                            );
                                        },
                                    )
                                    .absolute()
                                    .left(px(0.))
                                    .top(px(0.))
                                    .size_full(),
                                )
                            })
                            .on_mouse_down_all({
                                let view = cx.weak_entity();
                                move |event, phase, hitbox, window, app| {
                                    let _ = view.update_in(app, |this, _window, cx| {
                                        this.begin_selection(event, phase, hitbox, window, cx);
                                    });
                                }
                            })
                            .on_mouse_move_all({
                                let view = cx.weak_entity();
                                move |event, phase, hitbox, window, app| {
                                    let _ = view.update_in(app, |this, _window, cx| {
                                        this.update_selection_drag(event, phase, hitbox, cx);
                                    });
                                }
                            })
                            .on_mouse_up_all({
                                let view = cx.weak_entity();
                                move |event, phase, hitbox, window, app| {
                                    let _ = view.update_in(app, |this, _window, cx| {
                                        this.finish_selection_drag(event, phase, hitbox, cx);
                                    });
                                }
                            }),
                    )
                    .when_some(self.ocr_result.as_ref(), |panel, result| {
                        panel.child(
                            div()
                                .w_full()
                                .p(px(12.))
                                .rounded(px(8.))
                                .bg(rgb(0x222831))
                                .border_1()
                                .border_color(rgb(0x3a414d))
                                .flex()
                                .flex_col()
                                .gap(px(6.))
                                .child(
                                    div()
                                        .text_color(rgb(0x55d6be))
                                        .child(format!("OCR 识别结果 · {} 个文字块", result.words.len())),
                                )
                                .child(
                                    div()
                                        .text_color(rgb(0xe8eaf0))
                                        .child(if result.text.is_empty() {
                                            "未识别到文字".to_owned()
                                        } else {
                                            result.text.clone()
                                        }),
                                ),
                        )
                    })
                    .child(
                        div()
                            .flex()
                            .flex_col()
                            .gap(px(4.))
                            .child(
                                div()
                                    .text_color(rgb(0xb9c3d2))
                                    .child(dimensions.unwrap_or_else(|| "未加载图像".into())),
                            )
                            .when_some(selection_text, |row, text| {
                                row.child(div().text_color(rgb(0x55d6be)).child(text))
                            })
                            .child(
                                div()
                                    .text_size(px(12.))
                                    .text_color(rgb(0x7f8999))
                                    .child(origin.unwrap_or_default()),
                            )
                            .child(
                                div()
                                    .text_size(px(12.))
                                    .text_color(rgb(0x9aa5b5))
                                    .child(self.status.clone()),
                            ),
                    )
                    })
                    .when(self.selected_tab == 1, |panel| {
                        panel.child(self.render_clipboard_history(cx))
                    })
                    .when(self.selected_tab == 2, |panel| {
                        panel.child(self.render_settings())
                    })
            )
    }
}


#[cfg(test)]
mod tests {
    use super::*;
    use gpui::{point, px, size};

    fn canvas_bounds() -> Bounds<Pixels> {
        Bounds::new(
            point(px(10.), px(20.)),
            size(px(400.), px(400.)),
        )
    }

    #[test]
    fn pointer_maps_through_letterboxed_image_viewport() {
        // An 800x400 image is displayed at 400x200, centered vertically.
        let mapped = image_point_at(
            point(px(210.), px(220.)),
            canvas_bounds(),
            800,
            400,
            false,
        ).unwrap();

        assert!((mapped.x - 400.0).abs() < 0.01);
        assert!((mapped.y - 200.0).abs() < 0.01);
    }

    #[test]
    fn pointer_down_in_letterbox_is_rejected() {
        // Local y=50 is in the top letterbox band (the image begins at y=100).
        assert!(image_point_at(
            point(px(210.), px(70.)),
            canvas_bounds(),
            800,
            400,
            false,
        ).is_none());
    }

    #[test]
    fn active_drag_clamps_pointer_to_image_edge() {
        let mapped = image_point_at(
            point(px(900.), px(900.)),
            canvas_bounds(),
            800,
            400,
            true,
        ).unwrap();

        assert!((mapped.x - 800.0).abs() < 0.01);
        assert!((mapped.y - 400.0).abs() < 0.01);
    }
}

#[cfg(test)]
mod annotation_move_tests {
    use super::*;

    #[test]
    fn annotation_translation_keeps_shape_and_style_and_clamps_to_image() {
        let original = Annotation::new(
            AnnotationKind::Rectangle {
                x: 20.0,
                y: 30.0,
                width: 40.0,
                height: 50.0,
            },
            "ff595e",
            3.0,
        );
        let (dx, dy) = constrained_annotation_delta(&original, 90.0, -80.0, 100, 100);
        assert_eq!((dx, dy), (40.0, -30.0));

        let moved = translate_annotation(&original, dx, dy);
        assert_eq!(moved.id, original.id);
        assert_eq!(moved.color, "ff595e");
        assert_eq!(moved.stroke_width, 3.0);
        match moved.kind {
            AnnotationKind::Rectangle { x, y, width, height } => {
                assert_eq!((x, y, width, height), (60.0, 0.0, 40.0, 50.0));
            }
            _ => panic!("expected rectangle annotation"),
        }
    }

    #[test]
    fn ellipse_translation_preserves_geometry_and_stays_within_image() {
        let ellipse = Annotation::new(
            AnnotationKind::Ellipse {
                x: 20.0,
                y: 30.0,
                width: 40.0,
                height: 20.0,
            },
            "ffca3a",
            3.0,
        );
        let (dx, dy) = constrained_annotation_delta(&ellipse, 80.0, -60.0, 100, 100);
        assert_eq!((dx, dy), (40.0, -30.0));

        let moved = translate_annotation(&ellipse, dx, dy);
        match moved.kind {
            AnnotationKind::Ellipse { x, y, width, height } => {
                assert_eq!((x, y, width, height), (60.0, 0.0, 40.0, 20.0));
            }
            _ => panic!("expected ellipse annotation"),
        }
    }

    #[test]
    fn zero_length_freehand_stroke_is_rejected_by_length_rule() {
        let point = AnnotationPoint { x: 12.0, y: 18.0 };
        assert_eq!(polyline_length(&[point, point]), 0.0);
        assert!(polyline_length(&[
            point,
            AnnotationPoint { x: 13.0, y: 18.0 },
        ]) < 2.0);
        assert!(polyline_length(&[
            point,
            AnnotationPoint { x: 14.0, y: 18.0 },
        ]) >= 2.0);
    }

    #[test]
    fn cjk_text_width_estimate_uses_full_em_width() {
        assert_eq!(estimated_text_width("中文", 24.0), 48.0);
        assert!((estimated_text_width("AB", 20.0) - 26.0).abs() < 0.001);
    }

    #[test]
    fn freehand_annotation_moves_all_points_by_same_delta() {
        let original = Annotation::new(
            AnnotationKind::Freehand {
                points: vec![
                    AnnotationPoint { x: 1.0, y: 2.0 },
                    AnnotationPoint { x: 4.0, y: 6.0 },
                ],
            },
            "1982c4",
            2.0,
        );
        let moved = translate_annotation(&original, 5.0, 7.0);
        match moved.kind {
            AnnotationKind::Freehand { points } => {
                assert_eq!(points[0].x, 6.0);
                assert_eq!(points[0].y, 9.0);
                assert_eq!(points[1].x, 9.0);
                assert_eq!(points[1].y, 13.0);
            }
            _ => panic!("expected freehand annotation"),
        }
    }
}

