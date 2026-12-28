//! Region selection and annotation, used both as the full-screen capture
//! overlay and as the windowed editor.

use std::sync::Arc;

use gpui::{
    Context, Entity, FocusHandle, KeyDownEvent, MouseButton, MouseDownEvent, MouseMoveEvent,
    MouseUpEvent, RenderImage, Subscription, Window, div, img, prelude::*, px, rgb, rgba,
};
use image::RgbaImage;

use super::input::{FieldEvent, TextField};
use super::pin::PinContent;
use super::selection::{self, Grip};
use super::{ACCENT, BACKGROUND, TEXT, button};
use crate::annotation::{Annotation, Tool, apply, draft_layer, flatten};
use crate::app::{self, AppState};
use crate::clipboard::{Command, Snapshot};
use crate::i18n::tr;
use crate::{imaging, store};

const TOOLBAR: f32 = 56.0;
/// How close, in logical pixels, a click must be to grab a resize handle.
const HANDLE_REACH: f32 = 8.0;
/// Tool, English label, Chinese label.
const TOOLS: [(Tool, &str, &str); 9] = [
    (Tool::Rect, "Rect", "矩形"),
    (Tool::Ellipse, "Oval", "椭圆"),
    (Tool::Arrow, "Arrow", "箭头"),
    (Tool::Line, "Line", "直线"),
    (Tool::Pen, "Pen", "画笔"),
    (Tool::Marker, "Marker", "荧光笔"),
    (Tool::Mosaic, "Mosaic", "马赛克"),
    (Tool::Text, "Text", "文字"),
    (Tool::Number, "1–2–3", "序号"),
];
const COLORS: [u32; 6] = [0xef4444, 0xf59e0b, 0x22c55e, 0x3b82f6, 0x000000, 0xffffff];

#[derive(Clone, Copy)]
enum Action {
    Copy,
    Save,
    Pin,
    Ocr,
}

pub struct CaptureView {
    pub focus: FocusHandle,
    base: RgbaImage,
    painted: RgbaImage,
    preview: Arc<RenderImage>,
    annotations: Vec<Annotation>,
    redo: Vec<Annotation>,
    /// Selection in image pixels: x0, y0, x1, y1.
    selection: Option<[f32; 4]>,
    anchor: Option<[f32; 2]>,
    /// A move or resize in progress: what, where it began, the selection then.
    grab: Option<(Grip, [f32; 2], [f32; 4])>,
    draft: Option<Annotation>,
    draft_image: Option<(u32, u32, u32, u32, Arc<RenderImage>)>,
    text: Option<(Entity<TextField>, [f32; 2], Subscription)>,
    tool: Option<Tool>,
    color: usize,
    width: f32,
    editor: bool,
    /// Logical pixels per image pixel, updated on every render.
    zoom: f32,
}

impl CaptureView {
    pub fn new(base: RgbaImage, annotations: Vec<Annotation>, editor: bool, cx: &mut Context<Self>) -> Self {
        let painted = flatten(&base, &annotations);
        let preview = imaging::render_image(&painted);
        let selection = editor.then(|| [0.0, 0.0, base.width() as f32, base.height() as f32]);
        Self {
            focus: cx.focus_handle(),
            base,
            painted,
            preview,
            annotations,
            redo: Vec::new(),
            selection,
            anchor: None,
            grab: None,
            draft: None,
            draft_image: None,
            text: None,
            tool: None,
            color: 0,
            width: 4.0,
            editor,
            zoom: 1.0,
        }
    }

    fn repaint(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.painted = flatten(&self.base, &self.annotations);
        let old = std::mem::replace(&mut self.preview, imaging::render_image(&self.painted));
        let _ = window.drop_image(old);
        cx.notify();
    }

    fn set_draft(&mut self, draft: Option<Annotation>, window: &mut Window, cx: &mut Context<Self>) {
        let layer = draft.as_ref().and_then(|a| draft_layer(&self.painted, a));
        let next = layer.map(|(x, y, l)| (x, y, l.width(), l.height(), imaging::render_image(&l)));
        if let Some(old) = std::mem::replace(&mut self.draft_image, next) {
            let _ = window.drop_image(old.4);
        }
        self.draft = draft;
        cx.notify();
    }

    fn add(&mut self, annotation: Annotation, window: &mut Window, cx: &mut Context<Self>) {
        self.annotations.push(annotation);
        self.redo.clear();
        self.repaint(window, cx);
    }

    fn annotation(&self, tool: Tool, at: [f32; 2]) -> Annotation {
        let c = COLORS[self.color];
        Annotation {
            tool,
            points: vec![at],
            color: [(c >> 16) as u8, (c >> 8) as u8, c as u8, 255],
            // Scale strokes with the display density.
            width: self.width * self.zoom.recip().max(1.0),
            text: String::new(),
        }
    }

    fn extent(&self) -> [f32; 2] {
        [self.base.width() as f32, self.base.height() as f32]
    }

    fn point(&self, position: gpui::Point<gpui::Pixels>) -> [f32; 2] {
        [
            (f32::from(position.x) / self.zoom).clamp(0.0, self.base.width() as f32),
            (f32::from(position.y) / self.zoom).clamp(0.0, self.base.height() as f32),
        ]
    }

    fn commit_text(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some((field, at, _)) = self.text.take() else {
            return;
        };
        let value = field.read(cx).text.clone();
        window.focus(&self.focus, cx);
        if !value.trim().is_empty() {
            let mut annotation = self.annotation(Tool::Text, at);
            annotation.text = value;
            self.add(annotation, window, cx);
        }
        cx.notify();
    }

    fn mouse_down(&mut self, event: &MouseDownEvent, window: &mut Window, cx: &mut Context<Self>) {
        self.commit_text(window, cx);
        window.focus(&self.focus, cx);
        let at = self.point(event.position);
        // Handles resize at any time; dragging inside moves when no tool is active.
        if !self.editor
            && let Some(s) = self.selection
        {
            match selection::hit(s, at, HANDLE_REACH / self.zoom) {
                Some(Grip::Move) if self.tool.is_none() && event.click_count >= 2 => {
                    return self.finish(Action::Copy, window, cx);
                }
                Some(grip) if grip != Grip::Move || self.tool.is_none() => {
                    self.grab = Some((grip, at, s));
                    cx.notify();
                    return;
                }
                _ => {}
            }
        }
        let Some(tool) = self.tool else {
            if !self.editor {
                self.anchor = Some(at);
                self.selection = None;
                cx.notify();
            }
            return;
        };
        let inside = self
            .selection
            .is_some_and(|s| at[0] >= s[0] && at[1] >= s[1] && at[0] <= s[2] && at[1] <= s[3]);
        if !inside {
            return;
        }
        match tool {
            Tool::Text => {
                let field = cx.new(|cx| {
                    TextField::new(|| tr("Type, then press Enter", "输入文字后按回车"), cx)
                });
                let subscription = cx.subscribe_in(&field, window, |this, _, event: &FieldEvent, window, cx| {
                    if matches!(event, FieldEvent::Submitted) {
                        this.commit_text(window, cx);
                    }
                });
                let focus = field.read(cx).focus.clone();
                window.focus(&focus, cx);
                self.text = Some((field, at, subscription));
                cx.notify();
            }
            Tool::Number => {
                let next = self.annotations.iter().filter(|a| a.tool == Tool::Number).count() + 1;
                let mut annotation = self.annotation(tool, at);
                annotation.text = next.to_string();
                self.add(annotation, window, cx);
            }
            _ => {
                let draft = self.annotation(tool, at);
                self.set_draft(Some(draft), window, cx);
            }
        }
    }

    fn mouse_move(&mut self, event: &MouseMoveEvent, window: &mut Window, cx: &mut Context<Self>) {
        if event.pressed_button != Some(MouseButton::Left) {
            return;
        }
        let at = self.point(event.position);
        if let Some((grip, from, start)) = self.grab {
            self.selection = Some(selection::drag(start, grip, at[0] - from[0], at[1] - from[1], self.extent()));
            cx.notify();
        } else if let Some(a) = self.anchor {
            self.selection = Some([a[0].min(at[0]), a[1].min(at[1]), a[0].max(at[0]), a[1].max(at[1])]);
            cx.notify();
        } else if let Some(mut draft) = self.draft.clone() {
            if matches!(draft.tool, Tool::Pen | Tool::Marker) {
                draft.points.push(at);
            } else {
                draft.points.truncate(1);
                draft.points.push(at);
            }
            self.set_draft(Some(draft), window, cx);
        }
    }

    fn mouse_up(&mut self, _: &MouseUpEvent, window: &mut Window, cx: &mut Context<Self>) {
        if self.grab.take().is_some() {
            cx.notify();
        }
        if self.anchor.take().is_some() {
            // A plain click selects the whole screen.
            if self.selection.is_none_or(|s| s[2] - s[0] < 3.0 || s[3] - s[1] < 3.0) {
                self.selection = Some([0.0, 0.0, self.base.width() as f32, self.base.height() as f32]);
            }
            cx.notify();
        }
        if let Some(draft) = self.draft.clone() {
            self.set_draft(None, window, cx);
            if draft.points.len() > 1 {
                self.add(draft, window, cx);
            }
        }
    }

    /// Right-click steps back: drop the text box, then the selection, then close.
    fn right_click(&mut self, _: &MouseDownEvent, window: &mut Window, cx: &mut Context<Self>) {
        if self.text.take().is_some() {
            window.focus(&self.focus, cx);
        } else if !self.editor {
            if self.selection.take().is_none() {
                return self.close(window, cx);
            }
            self.tool = None;
            self.anchor = None;
            self.grab = None;
        }
        cx.notify();
    }

    /// Arrow keys move the selection by one pixel; with Shift they resize it.
    fn nudge(&mut self, key: &str, resize: bool, cx: &mut Context<Self>) {
        let Some(s) = self.selection.filter(|_| !self.editor) else {
            return;
        };
        let (dx, dy) = match key {
            "left" => (-1.0, 0.0),
            "right" => (1.0, 0.0),
            "up" => (0.0, -1.0),
            _ => (0.0, 1.0),
        };
        let grip = if resize { Grip::Edge(1, 1) } else { Grip::Move };
        self.selection = Some(selection::drag(s, grip, dx, dy, self.extent()));
        cx.notify();
    }

    fn toggle_tool(&mut self, tool: Tool, window: &mut Window, cx: &mut Context<Self>) {
        self.commit_text(window, cx);
        self.tool = (self.tool != Some(tool)).then_some(tool);
        cx.notify();
    }

    fn undo(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if let Some(last) = self.annotations.pop() {
            self.redo.push(last);
            self.repaint(window, cx);
        }
    }

    fn redo(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if let Some(next) = self.redo.pop() {
            self.annotations.push(next);
            self.repaint(window, cx);
        }
    }

    fn close(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.editor {
            window.remove_window();
        } else {
            cx.defer(app::close_overlays);
        }
    }

    fn finish(&mut self, action: Action, window: &mut Window, cx: &mut Context<Self>) {
        self.commit_text(window, cx);
        let Some(s) = self.selection else {
            return;
        };
        let (x, y) = (s[0].floor(), s[1].floor());
        let (w, h) = ((s[2] - x).ceil() as u32, (s[3] - y).ceil() as u32);
        let mut base = imaging::crop(&self.base, x as u32, y as u32, w, h);
        // Bake redactions into the pixels before anything leaves this view.
        let mut shapes = Vec::new();
        for annotation in &self.annotations {
            let moved = annotation.translated(-x, -y);
            if moved.tool == Tool::Mosaic {
                apply(&mut base, &moved);
            } else {
                shapes.push(moved);
            }
        }
        let rendered = flatten(&base, &shapes);
        let scale = if self.editor { 1.0 } else { self.zoom.recip().max(1.0) };
        let id = app::record_screenshot(&base, shapes, cx);
        match action {
            Action::Copy => cx.global::<AppState>().clip.send(Command::Write(Snapshot::Image(rendered))),
            Action::Save => {
                let format = store_format(cx);
                let dir = dirs::picture_dir()
                    .or_else(dirs::home_dir)
                    .unwrap_or_default()
                    .join("DreamScreenshot");
                match imaging::save(&rendered, &dir, &format) {
                    Ok(path) => log::info!("saved {}", path.display()),
                    Err(error) => log::error!("save failed: {error}"),
                }
            }
            Action::Pin => cx.defer(move |cx| app::open_pin(PinContent::Image(rendered), scale, cx)),
            Action::Ocr => cx.defer(move |cx| app::open_ocr(base, id, cx)),
        }
        self.close(window, cx);
    }

    fn key(&mut self, event: &KeyDownEvent, window: &mut Window, cx: &mut Context<Self>) {
        let key = event.keystroke.key.as_str();
        let modifiers = event.keystroke.modifiers;
        if self.text.is_some() {
            match key {
                "escape" => {
                    self.text = None;
                    window.focus(&self.focus, cx);
                    cx.notify();
                }
                "enter" => self.commit_text(window, cx),
                _ => {}
            }
            return;
        }
        match key {
            "escape" => self.close(window, cx),
            "enter" => self.finish(Action::Copy, window, cx),
            "c" if modifiers.secondary(cx) => self.finish(Action::Copy, window, cx),
            "s" if modifiers.secondary(cx) => self.finish(Action::Save, window, cx),
            "z" if modifiers.secondary(cx) && modifiers.shift => self.redo(window, cx),
            "z" if modifiers.secondary(cx) => self.undo(window, cx),
            "y" if modifiers.secondary(cx) => self.redo(window, cx),
            "left" | "right" | "up" | "down" => self.nudge(key, modifiers.shift, cx),
            // 1 to 9 pick a tool, in toolbar order.
            _ => {
                if let Some((tool, ..)) = key.parse::<usize>().ok().and_then(|n| TOOLS.get(n.checked_sub(1)?)) {
                    self.toggle_tool(*tool, window, cx);
                }
            }
        }
    }

    fn toolbar(&self, cx: &mut Context<Self>) -> gpui::Div {
        let mut bar = div().flex().flex_wrap().items_center().gap_1().p_1().rounded_md().bg(rgb(BACKGROUND));
        for (i, (tool, english, chinese)) in TOOLS.into_iter().enumerate() {
            let label = tr(english, chinese);
            bar = bar.child(button(("tool", i), label, self.tool == Some(tool)).on_click(
                cx.listener(move |this, _, window, cx| this.toggle_tool(tool, window, cx)),
            ));
        }
        for (i, color) in COLORS.into_iter().enumerate() {
            bar = bar.child(
                div()
                    .id(("color", i))
                    .size_5()
                    .rounded_full()
                    .cursor_pointer()
                    .bg(rgb(color))
                    .border_2()
                    .border_color(rgb(if i == self.color { ACCENT } else { 0x666666 }))
                    .on_click(cx.listener(move |this, _, _, cx| {
                        this.color = i;
                        cx.notify();
                    })),
            );
        }
        bar.child(button("width", format!("{}px", self.width as u32), false).on_click(cx.listener(
            |this, _, _, cx| {
                this.width = if this.width >= 8.0 { 2.0 } else { this.width + 2.0 };
                cx.notify();
            },
        )))
        .child(button("undo", tr("Undo", "撤销"), false).on_click(cx.listener(|t, _, w, cx| t.undo(w, cx))))
        .child(button("redo", tr("Redo", "重做"), false).on_click(cx.listener(|t, _, w, cx| t.redo(w, cx))))
        .child(button("ocr", tr("OCR", "识别文字"), false).on_click(cx.listener(|t, _, w, cx| t.finish(Action::Ocr, w, cx))))
        .child(button("pin", tr("Pin", "贴图"), false).on_click(cx.listener(|t, _, w, cx| t.finish(Action::Pin, w, cx))))
        .child(button("save", tr("Save", "保存"), false).on_click(cx.listener(|t, _, w, cx| t.finish(Action::Save, w, cx))))
        .child(button("copy", tr("Copy", "复制"), true).on_click(cx.listener(|t, _, w, cx| t.finish(Action::Copy, w, cx))))
        .child(button("cancel", "✕", false).on_click(cx.listener(|t, _, w, cx| t.close(w, cx))))
    }
}

fn store_format(cx: &gpui::App) -> String {
    let state = cx.global::<AppState>();
    let store: std::sync::MutexGuard<'_, store::Store> = crate::clipboard::lock(&state.store);
    store.setting("format").unwrap_or_else(|| "png".to_string())
}

impl Render for CaptureView {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let viewport = window.viewport_size();
        let (view_w, view_h) = (f32::from(viewport.width), f32::from(viewport.height));
        let (image_w, image_h) = (self.base.width() as f32, self.base.height() as f32);
        self.zoom = if self.editor {
            (view_w / image_w).min((view_h - TOOLBAR).max(1.0) / image_h)
        } else {
            view_w / image_w
        };
        let k = self.zoom;
        let block = |x: f32, y: f32, w: f32, h: f32| {
            div().absolute().left(px(x)).top(px(y)).w(px(w.max(0.0))).h(px(h.max(0.0)))
        };
        let mut root = div()
            .size_full()
            .relative()
            .cursor_crosshair()
            .bg(rgb(BACKGROUND))
            .track_focus(&self.focus)
            .on_key_down(cx.listener(Self::key))
            .on_mouse_down(MouseButton::Left, cx.listener(Self::mouse_down))
            .on_mouse_down(MouseButton::Right, cx.listener(Self::right_click))
            .on_mouse_move(cx.listener(Self::mouse_move))
            .on_mouse_up(MouseButton::Left, cx.listener(Self::mouse_up))
            .child(block(0.0, 0.0, image_w * k, image_h * k).child(img(self.preview.clone()).size_full()));
        if let Some((x, y, w, h, layer)) = &self.draft_image {
            root = root.child(
                block(*x as f32 * k, *y as f32 * k, *w as f32 * k, *h as f32 * k)
                    .child(img(layer.clone()).size_full()),
            );
        }
        let dim = rgba(0x00000080);
        match self.selection {
            None => {
                root = root.child(block(0.0, 0.0, view_w, view_h).bg(rgba(0x00000040)));
                if self.anchor.is_none() {
                    root = root.child(
                        block(((view_w - 460.0) / 2.0).max(0.0), 24.0, 460.0, 30.0)
                            .px_3()
                            .py_1()
                            .rounded_md()
                            .bg(rgb(BACKGROUND))
                            .text_sm()
                            .text_color(rgb(TEXT))
                            .child(tr(
                                "Drag to select · click for full screen · right-click to cancel",
                                "拖动选择区域 · 单击截取全屏 · 右键取消",
                            )),
                    );
                }
            }
            Some(s) => {
                let [x0, y0, x1, y1] = s.map(|v| v * k);
                if !self.editor {
                    let mut frame = block(x0, y0, x1 - x0, y1 - y0).border_1().border_color(rgb(ACCENT));
                    if self.tool.is_none() {
                        frame = frame.cursor_move();
                    }
                    root = root
                        .child(block(0.0, 0.0, view_w, y0).bg(dim))
                        .child(block(0.0, y1, view_w, view_h - y1).bg(dim))
                        .child(block(0.0, y0, x0, y1 - y0).bg(dim))
                        .child(block(x1, y0, view_w - x1, y1 - y0).bg(dim))
                        .child(frame)
                        .child(
                            block(x0, (y0 - 22.0).max(0.0), 100.0, 20.0)
                                .text_xs()
                                .text_color(rgb(0xffffff))
                                .child(format!("{:.0} × {:.0}", s[2] - s[0], s[3] - s[1])),
                        );
                    for (h, v) in selection::HANDLES {
                        let [hx, hy] = selection::handle_point([x0, y0, x1, y1], (h, v));
                        let handle = block(hx - 4.0, hy - 4.0, 8.0, 8.0)
                            .bg(rgb(0xffffff))
                            .border_1()
                            .border_color(rgb(ACCENT));
                        root = root.child(match (h, v) {
                            (0, _) => handle.cursor_ns_resize(),
                            (_, 0) => handle.cursor_ew_resize(),
                            _ if h == v => handle.cursor_nwse_resize(),
                            _ => handle.cursor_nesw_resize(),
                        });
                    }
                }
                if self.anchor.is_none() && self.grab.is_none() {
                    let width = view_w.min(760.0);
                    let top = if self.editor {
                        view_h - TOOLBAR
                    } else if y1 + TOOLBAR * 2.0 < view_h {
                        y1 + 8.0
                    } else {
                        (y1 - TOOLBAR * 2.0).max(0.0)
                    };
                    let left = (x1 - width).clamp(0.0, (view_w - width).max(0.0));
                    let toolbar = self.toolbar(cx);
                    root = root.child(
                        div().absolute().left(px(left)).top(px(top)).w(px(width)).occlude().child(toolbar),
                    );
                }
            }
        }
        if let Some((field, at, _)) = &self.text {
            root = root.child(
                div().absolute().left(px(at[0] * k)).top(px(at[1] * k)).w(px(260.0)).occlude().child(field.clone()),
            );
        }
        root
    }
}
