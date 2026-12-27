use std::sync::Arc;
use std::time::{SystemTime, UNIX_EPOCH};

use gpui::prelude::*;
use gpui::*;

use super::{button, close_overlays, notify_user, open_ocr, open_pin, remember, render_image, AppState};
use crate::annotation::{self, Annotation, Tool};
use crate::clipboard::Content;
use crate::geometry::{Fit, RectF};
use crate::store::{self, NewEntry};

const COLORS: [u32; 6] = [0xef4444, 0xf59e0b, 0x22c55e, 0x3b82f6, 0x000000, 0xffffff];
/// Height reserved below the image in the windowed editor.
const DOCK: f32 = 96.;

#[derive(Clone, Copy)]
enum Action {
    Undo,
    Redo,
    Copy,
    Save,
    Pin,
    Ocr,
    Close,
}

/// Used both as the full-screen capture overlay and as the image editor.
pub struct Editor {
    focus: FocusHandle,
    base: ::image::RgbaImage,
    shown: Arc<RenderImage>,
    overlay: bool,
    selection: Option<RectF>,
    items: Vec<Annotation>,
    undone: Vec<Annotation>,
    draft: Option<Annotation>,
    anchor: Option<(f32, f32)>,
    cursor: (f32, f32),
    tool: Option<Tool>,
    color: usize,
    width: f32,
    typing: bool,
}

fn block(r: RectF) -> Div {
    div()
        .absolute()
        .left(px(r.x))
        .top(px(r.y))
        .w(px(r.w.max(0.)))
        .h(px(r.h.max(0.)))
}

impl Editor {
    pub fn new(
        base: ::image::RgbaImage,
        items: Vec<Annotation>,
        overlay: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        let focus = cx.focus_handle();
        window.focus(&focus, cx);
        let font = cx.global::<AppState>().font.clone();
        let shown = render_image(&annotation::render(&base, &items, font.as_deref()));
        let full = RectF { x: 0., y: 0., w: base.width() as f32, h: base.height() as f32 };
        Self {
            focus,
            selection: (!overlay).then_some(full),
            base,
            shown,
            overlay,
            items,
            undone: Vec::new(),
            draft: None,
            anchor: None,
            cursor: (0., 0.),
            tool: None,
            color: 0,
            width: 3.,
            typing: false,
        }
    }

    fn fit(&self, window: &Window) -> Fit {
        let view = window.viewport_size();
        let dock = if self.overlay { 0. } else { DOCK };
        Fit::new(
            (f32::from(view.width), f32::from(view.height) - dock),
            self.base.dimensions(),
            self.overlay,
        )
    }

    fn image_point(&self, p: Point<Pixels>, window: &Window) -> (f32, f32) {
        let (x, y) = self.fit(window).to_image((f32::from(p.x), f32::from(p.y)));
        (
            x.clamp(0., self.base.width() as f32),
            y.clamp(0., self.base.height() as f32),
        )
    }

    fn compose(&self, cx: &App) -> ::image::RgbaImage {
        let mut items = self.items.clone();
        items.extend(self.draft.clone());
        annotation::render(&self.base, &items, cx.global::<AppState>().font.as_deref())
    }

    fn refresh(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let next = render_image(&self.compose(cx));
        let old = std::mem::replace(&mut self.shown, next);
        let _ = window.drop_image(old);
        cx.notify();
    }

    fn commit(&mut self) {
        self.typing = false;
        if let Some(item) = self.draft.take() {
            if item.tool != Tool::Text || !item.text.is_empty() {
                self.items.push(item);
                self.undone.clear();
            }
        }
    }

    fn new_item(&self, tool: Tool, points: Vec<(f32, f32)>) -> Annotation {
        let [_, r, g, b] = COLORS[self.color].to_be_bytes();
        Annotation { tool, points, color: [r, g, b, 255], width: self.width, text: String::new() }
    }

    fn mouse_down(&mut self, ev: &MouseDownEvent, window: &mut Window, cx: &mut Context<Self>) {
        self.commit();
        let p = self.image_point(ev.position, window);
        match self.tool.filter(|_| self.selection.is_some()) {
            None => {
                self.anchor = Some(p);
                self.selection = None;
            }
            Some(Tool::Text) => {
                self.draft = Some(self.new_item(Tool::Text, vec![p]));
                self.typing = true;
            }
            Some(Tool::Step) => {
                let mut item = self.new_item(Tool::Step, vec![p]);
                let n = self.items.iter().filter(|a| a.tool == Tool::Step).count() + 1;
                item.text = n.to_string();
                self.draft = Some(item);
                self.commit();
            }
            Some(tool) => {
                self.anchor = Some(p);
                self.draft = Some(self.new_item(tool, vec![p, p]));
            }
        }
        self.refresh(window, cx);
    }

    fn mouse_move(&mut self, ev: &MouseMoveEvent, window: &mut Window, cx: &mut Context<Self>) {
        self.cursor = self.image_point(ev.position, window);
        let Some(anchor) = self.anchor else { return };
        let p = self.cursor;
        if let Some(item) = &mut self.draft {
            if item.tool == Tool::Pen {
                item.points.push(p);
            } else if let Some(last) = item.points.last_mut() {
                *last = p;
            }
            self.refresh(window, cx);
        } else {
            self.selection = Some(RectF::from_corners(anchor, p));
            cx.notify();
        }
    }

    fn mouse_up(&mut self, _: &MouseUpEvent, window: &mut Window, cx: &mut Context<Self>) {
        if self.anchor.take().is_none() {
            return;
        }
        if self.draft.is_some() {
            self.commit();
        } else if self.selection.is_none_or(|s| s.w < 3. || s.h < 3.) {
            // A click without a drag selects the whole image.
            let (w, h) = self.base.dimensions();
            self.selection = Some(RectF { x: 0., y: 0., w: w as f32, h: h as f32 });
        }
        self.refresh(window, cx);
    }

    fn key_down(&mut self, ev: &KeyDownEvent, window: &mut Window, cx: &mut Context<Self>) {
        let key = &ev.keystroke;
        let command = key.modifiers.control || key.modifiers.platform;
        if self.typing {
            let pasted = (command && key.key == "v")
                .then(|| cx.read_from_clipboard().and_then(|c| c.text()))
                .flatten();
            match key.key.as_str() {
                "escape" => {
                    self.draft = None;
                    self.typing = false;
                }
                "enter" => self.commit(),
                name => {
                    if let Some(item) = &mut self.draft {
                        if name == "backspace" {
                            item.text.pop();
                        } else if let Some(text) = pasted {
                            item.text.push_str(&text.replace(['\r', '\n'], " "));
                        } else if let Some(c) = key.key_char.as_ref().filter(|_| !command) {
                            item.text.push_str(c);
                        }
                    }
                }
            }
            return self.refresh(window, cx);
        }
        let step = if key.modifiers.shift { 10. } else { 1. };
        let action = match (command, key.key.as_str()) {
            (true, "z") if key.modifiers.shift => Action::Redo,
            (true, "z") => Action::Undo,
            (true, "y") => Action::Redo,
            (true, "c") | (false, "enter") => Action::Copy,
            (true, "s") => Action::Save,
            (true, "t") => Action::Pin,
            (true, "o") => Action::Ocr,
            (false, "escape") => Action::Close,
            (false, "c") => {
                // Colour picker: copy the pixel under the pointer.
                let x = (self.cursor.0 as u32).min(self.base.width() - 1);
                let y = (self.cursor.1 as u32).min(self.base.height() - 1);
                let [r, g, b, _] = self.base.get_pixel(x, y).0;
                let hex = format!("#{r:02X}{g:02X}{b:02X}");
                cx.global::<AppState>().clip.set(Content::Text(hex));
                return;
            }
            (false, arrow) => {
                if let Some(s) = &mut self.selection {
                    match arrow {
                        "left" => s.x -= step,
                        "right" => s.x += step,
                        "up" => s.y -= step,
                        "down" => s.y += step,
                        _ => return,
                    }
                    cx.notify();
                }
                return;
            }
            _ => return,
        };
        self.perform(action, window, cx);
    }

    fn close(&self, window: &mut Window, cx: &mut Context<Self>) {
        if self.overlay {
            close_overlays(window, cx);
        } else {
            window.remove_window();
        }
    }

    fn perform(&mut self, action: Action, window: &mut Window, cx: &mut Context<Self>) {
        self.commit();
        match action {
            Action::Undo => {
                self.undone.extend(self.items.pop());
                return self.refresh(window, cx);
            }
            Action::Redo => {
                self.items.extend(self.undone.pop());
                return self.refresh(window, cx);
            }
            Action::Close => return self.close(window, cx),
            _ => {}
        }
        let (w, h) = self.base.dimensions();
        let Some(area) = self.selection else { return };
        let Some((x, y, cw, ch)) = area.to_pixels(w, h) else { return };
        let crop = |img: &::image::RgbaImage| ::image::imageops::crop_imm(img, x, y, cw, ch).to_image();
        let output = crop(&self.compose(cx));

        // Keep an editable original only when nothing was deliberately hidden.
        let entry = NewEntry::image(&output).and_then(|mut entry| {
            if !self.items.is_empty() && !self.items.iter().any(|a| a.tool.conceals()) {
                entry.source = Some(store::png(&crop(&self.base))?);
                entry.meta.annotations = self
                    .items
                    .iter()
                    .map(|a| a.translated(-(x as f32), -(y as f32)))
                    .collect();
            }
            Ok(entry)
        });

        match action {
            Action::Copy => cx.global::<AppState>().clip.set(Content::Image(output)),
            Action::Save => {
                let dir = cx.global::<AppState>().config.save_dir.clone().unwrap_or_else(|| {
                    dirs::picture_dir().unwrap_or_default().join("DreamScreenshot")
                });
                let stamp = SystemTime::now()
                    .duration_since(UNIX_EPOCH)
                    .map(|d| d.as_millis())
                    .unwrap_or(0);
                let path = dir.join(format!("DreamScreenshot-{stamp}.png"));
                let saved = std::fs::create_dir_all(&dir)
                    .map_err(anyhow::Error::from)
                    .and_then(|_| Ok(output.save(&path)?));
                if let Err(e) = saved {
                    // Keep the editor open so the work is not lost.
                    return notify_user(format!("Save failed: {e}"), cx);
                }
                notify_user(format!("Saved {}", path.display()), cx);
            }
            Action::Pin => {
                let view = self.fit(window).to_view(area);
                let origin = window.bounds().origin + point(px(view.x), px(view.y));
                open_pin(output, Bounds::new(origin, size(px(view.w), px(view.h))), cx);
            }
            Action::Ocr => open_ocr(output, cx),
            Action::Undo | Action::Redo | Action::Close => {}
        }
        remember(entry, cx);
        self.close(window, cx);
    }

    fn toolbar(&self, at: (f32, f32), cx: &mut Context<Self>) -> Div {
        let mut bar = div()
            .absolute()
            .left(px(at.0))
            .top(px(at.1))
            .w(px(660.))
            .flex()
            .flex_wrap()
            .items_center()
            .gap_1()
            .p_2()
            .rounded_lg()
            .bg(rgb(0x1e1e2e))
            .occlude()
            .cursor(CursorStyle::Arrow)
            .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
            .on_mouse_down(MouseButton::Right, |_, _, cx| cx.stop_propagation())
            .child(button("select", "Select", self.tool.is_none()).on_click(cx.listener(
                |this, _: &ClickEvent, _, cx| {
                    this.commit();
                    this.tool = None;
                    cx.notify();
                },
            )));
        for (i, (tool, label)) in Tool::ALL.into_iter().enumerate() {
            bar = bar.child(button(("tool", i), label, self.tool == Some(tool)).on_click(
                cx.listener(move |this, _: &ClickEvent, window, cx| {
                    this.commit();
                    this.tool = Some(tool);
                    this.refresh(window, cx);
                }),
            ));
        }
        for (i, color) in COLORS.into_iter().enumerate() {
            bar = bar.child(
                div()
                    .id(("color", i))
                    .size(px(18.))
                    .rounded_full()
                    .bg(rgb(color))
                    .border_2()
                    .border_color(rgb(if i == self.color { 0x89b4fa } else { 0x585b70 }))
                    .on_click(cx.listener(move |this, _: &ClickEvent, _, cx| {
                        this.color = i;
                        cx.notify();
                    })),
            );
        }
        for (id, label, delta) in [("thinner", "\u{2212}", -1.0f32), ("thicker", "+", 1.0)] {
            bar = bar.child(button(id, label, false).on_click(cx.listener(
                move |this, _: &ClickEvent, _, cx| {
                    this.width = (this.width + delta).clamp(1., 20.);
                    cx.notify();
                },
            )));
        }
        bar = bar.child(div().text_xs().child(format!("{}px", self.width)));
        let actions = [
            ("undo", "Undo", Action::Undo),
            ("redo", "Redo", Action::Redo),
            ("copy", "Copy", Action::Copy),
            ("save", "Save", Action::Save),
            ("pin", "Pin", Action::Pin),
            ("ocr", "OCR", Action::Ocr),
            ("close", "Close", Action::Close),
        ];
        for (id, label, action) in actions {
            bar = bar.child(button(id, label, false).on_click(cx.listener(
                move |this, _: &ClickEvent, window, cx| this.perform(action, window, cx),
            )));
        }
        bar
    }
}

impl Render for Editor {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let view = window.viewport_size();
        let (vw, vh) = (f32::from(view.width), f32::from(view.height));
        let fit = self.fit(window);
        let (w, h) = self.base.dimensions();
        let image = fit.to_view(RectF { x: 0., y: 0., w: w as f32, h: h as f32 });

        let mut root = div()
            .size_full()
            .relative()
            .overflow_hidden()
            .bg(rgb(0x11111b))
            .text_color(rgb(0xcdd6f4))
            .cursor(CursorStyle::Crosshair)
            .track_focus(&self.focus)
            .on_key_down(cx.listener(Self::key_down))
            .on_mouse_down(MouseButton::Left, cx.listener(Self::mouse_down))
            .on_mouse_move(cx.listener(Self::mouse_move))
            .on_mouse_up(MouseButton::Left, cx.listener(Self::mouse_up))
            .on_mouse_down(
                MouseButton::Right,
                cx.listener(|this, _: &MouseDownEvent, window, cx| {
                    if this.overlay && this.selection.is_some() {
                        this.selection = None;
                        this.tool = None;
                        cx.notify();
                    } else {
                        this.close(window, cx);
                    }
                }),
            )
            .child(
                img(self.shown.clone())
                    .absolute()
                    .left(px(image.x))
                    .top(px(image.y))
                    .w(px(image.w))
                    .h(px(image.h)),
            );

        let Some(selection) = self.selection else {
            return root
                .child(block(RectF { x: 0., y: 0., w: vw, h: vh }).bg(rgba(0x00000066)))
                .child(div().absolute().left_4().top_4().p_2().rounded_md().bg(rgb(0x1e1e2e)).child(
                    "Drag to select, click for everything. C copies the colour, Esc cancels.",
                ));
        };
        let s = fit.to_view(selection);
        let shade = [
            RectF { x: 0., y: 0., w: vw, h: s.y },
            RectF { x: 0., y: s.y + s.h, w: vw, h: vh - s.y - s.h },
            RectF { x: 0., y: s.y, w: s.x, h: s.h },
            RectF { x: s.x + s.w, y: s.y, w: vw - s.x - s.w, h: s.h },
        ];
        for r in shade {
            root = root.child(block(r).bg(rgba(0x00000066)));
        }
        root = root
            .child(block(s).border_1().border_color(rgb(0x3b82f6)))
            .child(
                div()
                    .absolute()
                    .left(px(s.x))
                    .top(px((s.y - 22.).max(2.)))
                    .px_1()
                    .text_xs()
                    .bg(rgb(0x1e1e2e))
                    .child(format!("{:.0} \u{d7} {:.0}", selection.w, selection.h)),
            );
        if self.anchor.is_some() && self.draft.is_none() {
            return root;
        }
        // Under the selection if it fits, otherwise above it.
        let below = s.y + s.h + 8.;
        let y = if !self.overlay {
            vh - DOCK + 8.
        } else if below + 90. < vh {
            below
        } else {
            (s.y - 112.).max(8.)
        };
        let x = s.x.min(vw - 668.).max(8.);
        root.child(self.toolbar((x, y), cx))
    }
}
