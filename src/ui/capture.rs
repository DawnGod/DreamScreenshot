//! Region selection and annotation, used both as the full-screen capture
//! overlay and as the windowed editor.

use std::sync::Arc;

use gpui::{
    Context, Div, Entity, FocusHandle, KeyDownEvent, MouseButton, MouseDownEvent, MouseMoveEvent,
    MouseUpEvent, RenderImage, ScrollEvent, Stateful, Subscription, Window, div, img, point,
    prelude::*, px, rgb, rgba,
};
use image::RgbaImage;

use super::input::{FieldEvent, TextField};
use super::pin::PinContent;
use super::selection::{self, Grip};
use super::{ACCENT, BACKGROUND, TEXT, button, tip, toast};
use crate::annotation::{Annotation, Tool, apply, draft_layer, flatten};
use crate::app::{self, AppState, Placement};
use crate::clipboard::{Command, Snapshot, lock};
use crate::i18n::tr;
use crate::imaging;

/// Height kept free for the two rows of the toolbar.
pub const TOOLBAR: f32 = 80.0;
/// Room the toolbar is laid out in; both rows fit in either language.
const TOOLBAR_WIDTH: f32 = 640.0;
/// How close, in logical pixels, a click must be to grab a resize handle.
const HANDLE_REACH: f32 = 8.0;
/// Magnifier: image pixels shown across and down, and the size of each.
const LOUPE_COLUMNS: i64 = 15;
const LOUPE_ROWS: i64 = 11;
const LOUPE_CELL: f32 = 10.0;
/// Magnifier panel width and height.
const LOUPE_PANEL: [f32; 2] = [166.0, 170.0];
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
    /// The pointer, in image pixels, for the magnifier.
    cursor: Option<[f32; 2]>,
    /// The color just copied from under the pointer.
    copied: Option<String>,
    draft: Option<Annotation>,
    draft_image: Option<(u32, u32, u32, u32, Arc<RenderImage>)>,
    text: Option<(Entity<TextField>, [f32; 2], Subscription)>,
    tool: Option<Tool>,
    color: usize,
    width: f32,
    editor: bool,
    /// Where the overlay is on screen; `None` in the editor.
    place: Option<Placement>,
    /// Logical pixels per image pixel, updated on every render.
    zoom: f32,
}

impl CaptureView {
    /// `place` is where a capture overlay sits; without one this is the editor.
    pub fn new(
        base: RgbaImage,
        annotations: Vec<Annotation>,
        place: Option<Placement>,
        cx: &mut Context<Self>,
    ) -> Self {
        let editor = place.is_none();
        let painted = flatten(&base, &annotations);
        let preview = imaging::render_image(&painted);
        let selection = editor.then(|| [0.0, 0.0, base.width() as f32, base.height() as f32]);
        // The color and thickness used last time.
        let (color, width) = {
            let store = lock(&cx.global::<AppState>().store);
            (
                store.setting("color").and_then(|s| s.parse::<usize>().ok()),
                store.setting("width").and_then(|s| s.parse::<f32>().ok()),
            )
        };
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
            cursor: None,
            copied: None,
            draft: None,
            draft_image: None,
            text: None,
            // The editor is opened to mark something up, so a drag draws at once.
            tool: editor.then_some(Tool::Rect),
            color: color.filter(|i| *i < COLORS.len()).unwrap_or(0),
            width: width.unwrap_or(4.0).clamp(1.0, 24.0),
            editor,
            place,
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
        // A tool only draws inside a selection, so without one a drag selects.
        let Some(tool) = self.tool.filter(|_| self.selection.is_some()) else {
            if !self.editor {
                self.anchor = Some(at);
                self.selection = None;
                // Only one monitor holds the selection.
                let owner = cx.entity_id();
                cx.defer(move |cx| app::claim_selection(owner, cx));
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
        let at = self.point(event.position);
        if !self.editor && self.cursor != Some(at) {
            self.cursor = Some(at);
            self.copied = None;
            if self.magnifying() {
                cx.notify();
            }
        }
        if event.pressed_button != Some(MouseButton::Left) {
            return;
        }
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

    /// The wheel changes the stroke width while a tool is active.
    fn scroll(&mut self, event: &ScrollEvent, _: &mut Window, cx: &mut Context<Self>) {
        let delta = f32::from(event.delta.pixel_delta(px(20.0)).y);
        if self.tool.is_none() || delta == 0.0 {
            return;
        }
        self.width = (self.width + delta.signum()).clamp(1.0, 24.0);
        self.remember_style(cx);
        cx.notify();
    }

    /// Keep the color and thickness for the next capture.
    fn remember_style(&self, cx: &mut Context<Self>) {
        let store = lock(&cx.global::<AppState>().store);
        for (key, value) in [("color", self.color.to_string()), ("width", self.width.to_string())] {
            if let Err(error) = store.set_setting(key, &value) {
                log::warn!("could not save the drawing {key}: {error}");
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

    /// F3 during a capture: float the selection, if this overlay has one.
    pub fn pin(&mut self, window: &mut Window, cx: &mut Context<Self>) -> bool {
        let selected = self.selection.is_some();
        if selected {
            self.finish(Action::Pin, window, cx);
        }
        selected
    }

    /// Another monitor took the selection over. Finished marks stay.
    pub fn deselect(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.selection.is_none() {
            return;
        }
        self.commit_text(window, cx);
        self.selection = None;
        self.anchor = None;
        self.grab = None;
        cx.notify();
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
        // A capture floats right where it was taken.
        let at = self.place.map(|place| Placement {
            origin: point(place.origin.x + px(x * self.zoom), place.origin.y + px(y * self.zoom)),
            ..place
        });
        let id = app::record_screenshot(&base, shapes, cx);
        match action {
            Action::Copy => cx.global::<AppState>().clip.send(Command::Write(Snapshot::Image(rendered))),
            Action::Save => toast::save_image(&rendered, cx),
            Action::Pin => cx.defer(move |cx| app::open_pin(PinContent::Image(rendered), scale, at, cx)),
            Action::Ocr => cx.defer(move |cx| app::open_ocr(base, id, cx)),
        }
        // The editor holds a picture being worked on: copying or saving keeps it open.
        if self.editor && matches!(action, Action::Copy | Action::Save) {
            if matches!(action, Action::Copy) {
                let message = tr("Copied to clipboard", "已复制到剪贴板").to_string();
                cx.defer(move |cx| toast::show(message, None, cx));
            }
            return;
        }
        self.close(window, cx);
    }

    /// Shown while choosing or adjusting the area.
    fn magnifying(&self) -> bool {
        !self.editor
            && self.text.is_none()
            && (self.selection.is_none() || self.anchor.is_some() || self.grab.is_some())
    }

    /// The image pixel under a point, kept inside the image.
    fn pixel(&self, at: [f32; 2]) -> (u32, u32) {
        (
            (at[0] as u32).min(self.base.width().saturating_sub(1)),
            (at[1] as u32).min(self.base.height().saturating_sub(1)),
        )
    }

    fn copy_color(&mut self, as_rgb: bool, cx: &mut Context<Self>) {
        let Some(at) = self.cursor else {
            return;
        };
        let (x, y) = self.pixel(at);
        let [r, g, b, _] = self.base.get_pixel(x, y).0;
        let text = if as_rgb {
            format!("rgb({r}, {g}, {b})")
        } else {
            format!("#{r:02X}{g:02X}{b:02X}")
        };
        cx.global::<AppState>()
            .clip
            .send(Command::Write(Snapshot::Text { text: text.clone(), html: None }));
        self.copied = Some(text);
        cx.notify();
    }

    /// Enlarged pixels around the pointer, with its position and color.
    fn magnifier(&self, at: [f32; 2], view: [f32; 2]) -> Div {
        let (width, height) = (self.base.width() as i64, self.base.height() as i64);
        let (x, y) = self.pixel(at);
        let mut grid = div()
            .relative()
            .w(px(LOUPE_COLUMNS as f32 * LOUPE_CELL))
            .h(px(LOUPE_ROWS as f32 * LOUPE_CELL));
        for row in 0..LOUPE_ROWS {
            for column in 0..LOUPE_COLUMNS {
                let sx = i64::from(x) + column - LOUPE_COLUMNS / 2;
                let sy = i64::from(y) + row - LOUPE_ROWS / 2;
                let color = if (0..width).contains(&sx) && (0..height).contains(&sy) {
                    let [r, g, b, _] = self.base.get_pixel(sx as u32, sy as u32).0;
                    u32::from_be_bytes([0, r, g, b])
                } else {
                    0
                };
                let (left, top) = (column as f32 * LOUPE_CELL, row as f32 * LOUPE_CELL);
                grid = grid.child(block(left, top, LOUPE_CELL, LOUPE_CELL).bg(rgb(color)));
            }
        }
        let middle = [(LOUPE_COLUMNS / 2) as f32 * LOUPE_CELL, (LOUPE_ROWS / 2) as f32 * LOUPE_CELL];
        grid = grid.child(
            block(middle[0], middle[1], LOUPE_CELL, LOUPE_CELL)
                .border_1()
                .border_color(rgb(ACCENT)),
        );
        let [r, g, b, _] = self.base.get_pixel(x, y).0;
        let hint = match &self.copied {
            Some(text) => format!("✓ {text}"),
            None => tr("C copies · Shift+C as RGB", "C 复制颜色 · Shift+C RGB").to_string(),
        };
        // Beside the pointer, flipping over near the right and bottom edges.
        let place = |pointer: f32, size: f32, limit: f32| {
            if pointer + 20.0 + size < limit {
                pointer + 20.0
            } else {
                (pointer - 20.0 - size).max(0.0)
            }
        };
        div()
            .absolute()
            .left(px(place(at[0] * self.zoom, LOUPE_PANEL[0], view[0])))
            .top(px(place(at[1] * self.zoom, LOUPE_PANEL[1], view[1])))
            .w(px(LOUPE_PANEL[0]))
            .flex()
            .flex_col()
            .items_center()
            .gap_1()
            .p_1()
            .rounded_md()
            .border_1()
            .border_color(rgb(ACCENT))
            .bg(rgb(BACKGROUND))
            .text_xs()
            .text_color(rgb(TEXT))
            .child(grid)
            .child(format!("({x}, {y})  #{r:02X}{g:02X}{b:02X}"))
            .child(hint)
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
            "c" if self.magnifying() => self.copy_color(modifiers.shift, cx),
            "s" if modifiers.secondary(cx) => self.finish(Action::Save, window, cx),
            "t" if modifiers.secondary(cx) => self.finish(Action::Pin, window, cx),
            "o" if modifiers.secondary(cx) => self.finish(Action::Ocr, window, cx),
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

    /// Tools above and actions below, so that the toolbar has a known height
    /// and fits the narrowest editor window.
    fn toolbar(&self, cx: &mut Context<Self>) -> Div {
        let primary = if cfg!(target_os = "macos") { "⌘" } else { "Ctrl+" };
        let row = || div().flex().flex_wrap().items_center().gap_1();
        let mut tools = row();
        for (i, (tool, english, chinese)) in TOOLS.into_iter().enumerate() {
            let label = tr(english, chinese);
            let hint = format!("{label} ({})", i + 1);
            tools = tools.child(
                button(("tool", i), label, self.tool == Some(tool))
                    .tooltip(tip(hint.into()))
                    .on_click(cx.listener(move |this, _, window, cx| this.toggle_tool(tool, window, cx))),
            );
        }
        let mut actions = row();
        for (i, color) in COLORS.into_iter().enumerate() {
            // A ring around the chosen color stands out against every swatch.
            actions = actions.child(
                div()
                    .id(("color", i))
                    .size_6()
                    .flex()
                    .items_center()
                    .justify_center()
                    .rounded_full()
                    .border_2()
                    .border_color(if i == self.color { rgb(TEXT) } else { rgba(0) })
                    .cursor_pointer()
                    .child(
                        div()
                            .size_4()
                            .rounded_full()
                            .border_1()
                            .border_color(rgb(0x666666))
                            .bg(rgb(color)),
                    )
                    .on_click(cx.listener(move |this, _, _, cx| {
                        this.color = i;
                        this.remember_style(cx);
                        cx.notify();
                    })),
            );
        }
        let width = format!("{}px", self.width as u32);
        let width_hint = tr("Thickness: mouse wheel", "粗细：滚轮调节").to_string();
        actions = actions
            .child(hinted("width", &width, width_hint, false).on_click(cx.listener(|this, _, _, cx| {
                this.width = if this.width >= 8.0 { 2.0 } else { this.width + 2.0 };
                this.remember_style(cx);
                cx.notify();
            })))
            .child(
                hinted("undo", tr("Undo", "撤销"), format!("{primary}Z"), false)
                    .on_click(cx.listener(|t, _, w, cx| t.undo(w, cx))),
            )
            .child(
                hinted("redo", tr("Redo", "重做"), format!("{primary}Shift+Z"), false)
                    .on_click(cx.listener(|t, _, w, cx| t.redo(w, cx))),
            )
            .child(
                hinted("ocr", tr("OCR", "识别文字"), format!("{primary}O"), false)
                    .on_click(cx.listener(|t, _, w, cx| t.finish(Action::Ocr, w, cx))),
            )
            .child(
                hinted("pin", tr("Pin", "贴图"), format!("{primary}T / F3"), false)
                    .on_click(cx.listener(|t, _, w, cx| t.finish(Action::Pin, w, cx))),
            )
            .child(
                hinted("save", tr("Save", "保存"), format!("{primary}S"), false)
                    .on_click(cx.listener(|t, _, w, cx| t.finish(Action::Save, w, cx))),
            )
            .child(
                hinted("copy", tr("Copy", "复制"), "Enter".to_string(), true)
                    .on_click(cx.listener(|t, _, w, cx| t.finish(Action::Copy, w, cx))),
            )
            .child(
                hinted("cancel", "✕", "Esc".to_string(), false)
                    .on_click(cx.listener(|t, _, w, cx| t.close(w, cx))),
            );
        div()
            .flex()
            .flex_col()
            .gap_1()
            .p_1()
            .rounded_md()
            .bg(rgb(BACKGROUND))
            .occlude()
            .child(tools)
            .child(actions)
    }
}

/// A toolbar button that names its shortcut on hover.
fn hinted(id: &'static str, label: &str, hint: String, active: bool) -> Stateful<Div> {
    button(id, label.to_string(), active).tooltip(tip(hint.into()))
}

fn block(x: f32, y: f32, w: f32, h: f32) -> Div {
    div().absolute().left(px(x)).top(px(y)).w(px(w.max(0.0))).h(px(h.max(0.0)))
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
        let mut root = div()
            .id("capture")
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
            // A drag let go outside the window, or over the toolbar, still ends.
            .on_mouse_up_out(MouseButton::Left, cx.listener(Self::mouse_up))
            .on_scroll(cx.listener(Self::scroll))
            // Only the monitor under the pointer shows a magnifier.
            .on_hover(cx.listener(|this, hovered: &bool, _, cx| {
                if !*hovered {
                    this.cursor = None;
                    cx.notify();
                }
            }))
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
                        block(((view_w - 640.0) / 2.0).max(0.0), 24.0, 640.0, 30.0)
                            .px_3()
                            .py_1()
                            .rounded_md()
                            .bg(rgb(BACKGROUND))
                            .text_sm()
                            .text_color(rgb(TEXT))
                            .child(tr(
                                "Drag to select · click for full screen · C copies a color · right-click to cancel",
                                "拖动选择区域 · 单击截取全屏 · 按 C 复制颜色 · 右键取消",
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
                        // The size, on its own backing so it reads over any picture.
                        .child(
                            div()
                                .absolute()
                                .left(px(x0))
                                .top(px((y0 - 22.0).max(0.0)))
                                .px_1()
                                .rounded_sm()
                                .bg(rgb(BACKGROUND))
                                .text_xs()
                                .text_color(rgb(TEXT))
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
                    // Below the selection, else above its size label, else inside it.
                    let top = if self.editor {
                        view_h - TOOLBAR
                    } else if y1 + TOOLBAR <= view_h {
                        y1 + 4.0
                    } else if y0 >= TOOLBAR + 22.0 {
                        y0 - TOOLBAR - 22.0
                    } else {
                        (y1 - TOOLBAR).max(0.0)
                    };
                    // Flush with the selection's right edge where there is room,
                    // otherwise with its left edge.
                    let width = view_w.min(TOOLBAR_WIDTH);
                    let from_right = x1 >= width;
                    let left = if from_right { x1 - width } else { x0 };
                    let holder = div()
                        .absolute()
                        .left(px(left.clamp(0.0, (view_w - width).max(0.0))))
                        .top(px(top))
                        .w(px(width))
                        .flex()
                        .flex_col();
                    let holder = if from_right { holder.items_end() } else { holder.items_start() };
                    root = root.child(holder.child(self.toolbar(cx)));
                }
            }
        }
        if self.magnifying()
            && let Some(at) = self.cursor
        {
            root = root.child(self.magnifier(at, [view_w, view_h]));
        }
        if let Some((field, at, _)) = &self.text {
            root = root.child(
                div().absolute().left(px(at[0] * k)).top(px(at[1] * k)).w(px(260.0)).occlude().child(field.clone()),
            );
        }
        root
    }
}
