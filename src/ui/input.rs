//! Single-line text field with IME support (needed for Chinese and Japanese).

use std::ops::Range;

use gpui::{
    App, Bounds, Context, ElementInputHandler, EntityInputHandler, EventEmitter, FocusHandle,
    Focusable, KeyDownEvent, MouseButton, Pixels, Point, UTF16Selection, Window, canvas, div,
    prelude::*, rgb,
};

use super::{MUTED, PANEL, TEXT};

pub enum FieldEvent {
    Changed,
    Submitted,
}

pub struct TextField {
    pub text: String,
    pub focus: FocusHandle,
    /// A function, so that it follows a change of interface language.
    placeholder: fn() -> &'static str,
    /// Byte length of the IME composition at the end of `text`.
    marked: usize,
}

impl EventEmitter<FieldEvent> for TextField {}

impl TextField {
    pub fn new(placeholder: fn() -> &'static str, cx: &mut Context<Self>) -> Self {
        Self { text: String::new(), focus: cx.focus_handle(), placeholder, marked: 0 }
    }

    pub fn clear(&mut self, cx: &mut Context<Self>) {
        self.text.clear();
        self.marked = 0;
        cx.notify();
    }

    fn changed(&mut self, cx: &mut Context<Self>) {
        cx.emit(FieldEvent::Changed);
        cx.notify();
    }

    fn key(&mut self, event: &KeyDownEvent, _: &mut Window, cx: &mut Context<Self>) {
        let key = event.keystroke.key.as_str();
        match key {
            "backspace" => {
                self.text.pop();
                self.changed(cx);
            }
            "enter" => cx.emit(FieldEvent::Submitted),
            "v" if event.keystroke.modifiers.secondary(cx) => {
                if let Some(pasted) = cx.read_from_clipboard().and_then(|i| i.text()) {
                    self.text.push_str(&pasted.replace(['\r', '\n'], " "));
                    self.changed(cx);
                }
            }
            _ => return,
        }
        cx.stop_propagation();
    }

    fn utf16_len(&self) -> usize {
        self.text.encode_utf16().count()
    }

    fn byte_offset(&self, utf16: usize) -> usize {
        let mut seen = 0;
        for (index, c) in self.text.char_indices() {
            if seen >= utf16 {
                return index;
            }
            seen += c.len_utf16();
        }
        self.text.len()
    }

    fn replace(&mut self, range: Option<Range<usize>>, new_text: &str) {
        let range = match range {
            Some(r) => self.byte_offset(r.start)..self.byte_offset(r.end),
            None => self.text.len() - self.marked..self.text.len(),
        };
        self.text.replace_range(range, new_text);
        self.marked = 0;
    }
}

impl EntityInputHandler for TextField {
    fn text_for_range(
        &mut self,
        range: Range<usize>,
        actual: &mut Option<Range<usize>>,
        _: &mut Window,
        _: &mut Context<Self>,
    ) -> Option<String> {
        let bytes = self.byte_offset(range.start)..self.byte_offset(range.end);
        actual.replace(range);
        self.text.get(bytes).map(str::to_string)
    }

    fn selected_text_range(&mut self, _: bool, _: &mut Window, _: &mut Context<Self>) -> Option<UTF16Selection> {
        let end = self.utf16_len();
        Some(UTF16Selection { range: end..end, reversed: false })
    }

    // The caret always stays at the end of this field.
    fn set_selected_text_range(&mut self, _: Range<usize>, _: &mut Window, _: &mut Context<Self>) {}

    fn text_length_utf16(&mut self, _: &mut Window, _: &mut Context<Self>) -> Option<usize> {
        Some(self.utf16_len())
    }

    fn marked_text_range(&self, _: &mut Window, _: &mut Context<Self>) -> Option<Range<usize>> {
        let end = self.utf16_len();
        let marked = self.text[self.text.len() - self.marked..].encode_utf16().count();
        (marked > 0).then(|| end - marked..end)
    }

    fn unmark_text(&mut self, _: &mut Window, _: &mut Context<Self>) {
        self.marked = 0;
    }

    fn replace_text_in_range(
        &mut self,
        range: Option<Range<usize>>,
        new_text: &str,
        _: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.replace(range, new_text);
        self.changed(cx);
    }

    fn replace_and_mark_text_in_range(
        &mut self,
        range: Option<Range<usize>>,
        new_text: &str,
        _: Option<Range<usize>>,
        _: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.replace(range, new_text);
        self.marked = new_text.len();
        self.changed(cx);
    }

    fn bounds_for_range(
        &mut self,
        _: Range<usize>,
        bounds: Bounds<Pixels>,
        _: &mut Window,
        _: &mut Context<Self>,
    ) -> Option<Bounds<Pixels>> {
        Some(bounds)
    }

    fn selection_bounds_for_range(
        &mut self,
        _: Range<usize>,
        bounds: Bounds<Pixels>,
        _: &mut Window,
        _: &mut Context<Self>,
    ) -> Vec<Bounds<Pixels>> {
        vec![bounds]
    }

    fn character_index_for_point(
        &mut self,
        _: Point<Pixels>,
        _: &mut Window,
        _: &mut Context<Self>,
    ) -> Option<usize> {
        None
    }
}

impl Focusable for TextField {
    fn focus_handle(&self, _: &App) -> FocusHandle {
        self.focus.clone()
    }
}

impl Render for TextField {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let focused = self.focus.is_focused(window);
        let empty = self.text.is_empty();
        let mut shown = if empty { (self.placeholder)().to_string() } else { self.text.clone() };
        if focused && !empty {
            shown.push('|');
        }
        let focus = self.focus.clone();
        let entity = cx.entity();
        div()
            .track_focus(&self.focus)
            .on_key_down(cx.listener(Self::key))
            .on_mouse_down(
                MouseButton::Left,
                cx.listener(|this, _, window, cx| {
                    window.focus(&this.focus, cx);
                    cx.stop_propagation();
                    cx.notify();
                }),
            )
            .relative()
            .w_full()
            .min_w_40()
            .px_2()
            .py_1()
            .rounded_md()
            .border_1()
            .border_color(rgb(if focused { super::ACCENT } else { super::HOVER }))
            .bg(rgb(PANEL))
            .text_sm()
            .text_color(rgb(if empty { MUTED } else { TEXT }))
            .child(shown)
            .child(
                canvas(
                    |_, _, _| {},
                    move |bounds, _, window, cx| {
                        window.handle_input(&focus, ElementInputHandler::new(bounds, entity.clone()), cx);
                    },
                )
                .absolute()
                .top_0()
                .left_0()
                .size_full(),
            )
    }
}
