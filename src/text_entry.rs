use std::ops::Range;

use gpui::{
    div, fill, point, px, relative, rgb, hsla, App, Bounds, ClipboardItem, Context,
    Element, ElementInputHandler, Entity, EntityInputHandler, FocusHandle, Focusable,
    GlobalElementId, IntoElement, LayoutId, PaintQuad, Pixels, ShapedText, SharedString,
    Style, TextAlign, TextRun, UTF16Selection, Window, prelude::*,
};

pub mod key_actions {
    use gpui::actions;

    actions!(
        annotation_text_entry,
        [Backspace, Delete, Left, Right, SelectLeft, SelectRight, SelectAll, Paste, Copy, Cut]
    );

}

pub struct AnnotationTextEntry {
    focus_handle: FocusHandle,
    value: SharedString,
    selected_range: Range<usize>,
    selection_reversed: bool,
    marked_range: Option<Range<usize>>,
    last_layout: Option<ShapedText>,
    last_bounds: Option<Bounds<Pixels>>,
    is_selecting: bool,
}

fn utf16_to_utf8_offset(text: &str, offset: usize) -> usize {
    let mut consumed_utf16 = 0;
    for (utf8_offset, character) in text.char_indices() {
        if consumed_utf16 >= offset {
            return utf8_offset;
        }
        consumed_utf16 += character.len_utf16();
    }
    text.len()
}

fn utf8_to_utf16_offset(text: &str, offset: usize) -> usize {
    text.char_indices()
        .take_while(|(index, _)| *index < offset)
        .map(|(_, character)| character.len_utf16())
        .sum()
}

impl AnnotationTextEntry {
    pub fn new(cx: &mut Context<Self>) -> Self {
        Self {
            focus_handle: cx.focus_handle(),
            value: "".into(),
            selected_range: 0..0,
            selection_reversed: false,
            marked_range: None,
            last_layout: None,
            last_bounds: None,
            is_selecting: false,
        }
    }

    pub fn value(&self) -> &str {
        &self.value
    }

    pub fn set_value(&mut self, value: impl Into<String>, cx: &mut Context<Self>) {
        let value: String = value.into();
        self.value = value.into();
        let cursor = self.value.len();
        self.selected_range = cursor..cursor;
        self.selection_reversed = false;
        self.marked_range = None;
        cx.notify();
    }

    fn cursor_offset(&self) -> usize {
        if self.selection_reversed {
            self.selected_range.start
        } else {
            self.selected_range.end
        }
    }

    fn offset_from_utf16(&self, offset: usize) -> usize {
        utf16_to_utf8_offset(&self.value, offset)
    }

    fn offset_to_utf16(&self, offset: usize) -> usize {
        utf8_to_utf16_offset(&self.value, offset)
    }

    fn range_from_utf16(&self, range: &Range<usize>) -> Range<usize> {
        self.offset_from_utf16(range.start)..self.offset_from_utf16(range.end)
    }

    fn range_to_utf16(&self, range: &Range<usize>) -> Range<usize> {
        self.offset_to_utf16(range.start)..self.offset_to_utf16(range.end)
    }

    fn previous_boundary(&self, offset: usize) -> usize {
        self.value
            .char_indices()
            .map(|(index, _)| index)
            .take_while(|index| *index < offset)
            .last()
            .unwrap_or(0)
    }

    fn next_boundary(&self, offset: usize) -> usize {
        self.value
            .char_indices()
            .map(|(index, _)| index)
            .find(|index| *index > offset)
            .unwrap_or(self.value.len())
    }

    fn replace_range(&mut self, range: Range<usize>, text: &str, cx: &mut Context<Self>) {
        let start = range.start.min(self.value.len());
        let end = range.end.min(self.value.len()).max(start);
        let mut value = self.value.to_string();
        value.replace_range(start..end, text);
        self.value = value.into();
        let cursor = start + text.len();
        self.selected_range = cursor..cursor;
        self.selection_reversed = false;
        self.marked_range = None;
        cx.notify();
    }

    fn move_to(&mut self, offset: usize, cx: &mut Context<Self>) {
        let offset = offset.min(self.value.len());
        self.selected_range = offset..offset;
        self.selection_reversed = false;
        cx.notify();
    }

    fn select_to(&mut self, offset: usize, cx: &mut Context<Self>) {
        let offset = offset.min(self.value.len());
        if self.selection_reversed {
            self.selected_range.start = offset;
        } else {
            self.selected_range.end = offset;
        }
        if self.selected_range.end < self.selected_range.start {
            self.selection_reversed = !self.selection_reversed;
            self.selected_range = self.selected_range.end..self.selected_range.start;
        }
        cx.notify();
    }

    fn backspace(
        &mut self,
        _: &key_actions::Backspace,
        _: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.selected_range.is_empty() {
            let cursor = self.cursor_offset();
            if cursor == 0 {
                return;
            }
            let previous = self.previous_boundary(cursor);
            self.replace_range(previous..cursor, "", cx);
        } else {
            self.replace_range(self.selected_range.clone(), "", cx);
        }
    }

    fn delete(
        &mut self,
        _: &key_actions::Delete,
        _: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.selected_range.is_empty() {
            let cursor = self.cursor_offset();
            if cursor >= self.value.len() {
                return;
            }
            let next = self.next_boundary(cursor);
            self.replace_range(cursor..next, "", cx);
        } else {
            self.replace_range(self.selected_range.clone(), "", cx);
        }
    }

    fn left(&mut self, _: &key_actions::Left, _: &mut Window, cx: &mut Context<Self>) {
        let next = if self.selected_range.is_empty() {
            self.previous_boundary(self.cursor_offset())
        } else {
            self.selected_range.start
        };
        self.move_to(next, cx);
    }

    fn right(&mut self, _: &key_actions::Right, _: &mut Window, cx: &mut Context<Self>) {
        let next = if self.selected_range.is_empty() {
            self.next_boundary(self.cursor_offset())
        } else {
            self.selected_range.end
        };
        self.move_to(next, cx);
    }

    fn select_left(
        &mut self,
        _: &key_actions::SelectLeft,
        _: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.select_to(self.previous_boundary(self.cursor_offset()), cx);
    }

    fn select_right(
        &mut self,
        _: &key_actions::SelectRight,
        _: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.select_to(self.next_boundary(self.cursor_offset()), cx);
    }

    fn select_all(
        &mut self,
        _: &key_actions::SelectAll,
        _: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.selected_range = 0..self.value.len();
        self.selection_reversed = false;
        cx.notify();
    }

    fn paste(&mut self, _: &key_actions::Paste, _: &mut Window, cx: &mut Context<Self>) {
        if let Some(text) = cx.read_from_clipboard().and_then(|item| item.text()) {
            self.replace_range(
                self.selected_range.clone(),
                &text.replace(['\r', '\n'], " "),
                cx,
            );
        }
    }

    fn copy(&mut self, _: &key_actions::Copy, _: &mut Window, cx: &mut Context<Self>) {
        if !self.selected_range.is_empty() {
            cx.write_to_clipboard(ClipboardItem::new_string(
                self.value[self.selected_range.clone()].to_string(),
            ));
        }
    }

    fn cut(&mut self, _: &key_actions::Cut, _: &mut Window, cx: &mut Context<Self>) {
        if !self.selected_range.is_empty() {
            cx.write_to_clipboard(ClipboardItem::new_string(
                self.value[self.selected_range.clone()].to_string(),
            ));
            self.replace_range(self.selected_range.clone(), "", cx);
        }
    }

    fn on_mouse_down(
        &mut self,
        event: &gpui::MouseDownEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        window.focus(&self.focus_handle, cx);
        let offset = self.index_for_mouse_position(event.position, window);
        self.is_selecting = true;
        if event.modifiers.shift {
            self.select_to(offset, cx);
        } else {
            self.move_to(offset, cx);
        }
    }

    fn on_mouse_up(&mut self, _: &gpui::MouseUpEvent, _: &mut Window, _: &mut Context<Self>) {
        self.is_selecting = false;
    }

    fn on_mouse_move(
        &mut self,
        event: &gpui::MouseMoveEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.is_selecting {
            let offset = self.index_for_mouse_position(event.position, window);
            self.select_to(offset, cx);
        }
    }

    fn index_for_mouse_position(
        &self,
        position: gpui::Point<Pixels>,
        window: &Window,
    ) -> usize {
        let (Some(bounds), Some(line)) = (&self.last_bounds, &self.last_layout) else {
            return self.value.len();
        };
        if position.y < bounds.top() {
            return 0;
        }
        if position.y > bounds.bottom() {
            return self.value.len();
        }
        let local = point(position.x - bounds.left(), position.y - bounds.top());
        line.closest_byte_index_for_pixel_point(local, window.line_height())
            .unwrap_or_else(|edge| edge)
    }
}

impl EntityInputHandler for AnnotationTextEntry {
    fn text_for_range(
        &mut self,
        range_utf16: Range<usize>,
        actual_range: &mut Option<Range<usize>>,
        _: &mut Window,
        _: &mut Context<Self>,
    ) -> Option<String> {
        let range = self.range_from_utf16(&range_utf16);
        actual_range.replace(self.range_to_utf16(&range));
        Some(self.value[range].to_string())
    }

    fn selected_text_range(
        &mut self,
        _: bool,
        _: &mut Window,
        _: &mut Context<Self>,
    ) -> Option<UTF16Selection> {
        Some(UTF16Selection {
            range: self.range_to_utf16(&self.selected_range),
            reversed: self.selection_reversed,
        })
    }

    fn marked_text_range(
        &self,
        _: &mut Window,
        _: &mut Context<Self>,
    ) -> Option<Range<usize>> {
        self.marked_range
            .as_ref()
            .map(|range| self.range_to_utf16(range))
    }

    fn unmark_text(&mut self, _: &mut Window, _: &mut Context<Self>) {
        self.marked_range = None;
    }

    fn replace_text_in_range(
        &mut self,
        range_utf16: Option<Range<usize>>,
        new_text: &str,
        _: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let range = range_utf16
            .as_ref()
            .map(|range| self.range_from_utf16(range))
            .or(self.marked_range.clone())
            .unwrap_or(self.selected_range.clone());
        self.replace_range(range, new_text, cx);
    }

    fn replace_and_mark_text_in_range(
        &mut self,
        range_utf16: Option<Range<usize>>,
        new_text: &str,
        new_selected_range_utf16: Option<Range<usize>>,
        _: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let range = range_utf16
            .as_ref()
            .map(|range| self.range_from_utf16(range))
            .or(self.marked_range.clone())
            .unwrap_or(self.selected_range.clone());
        let start = range.start;
        let selected_range = new_selected_range_utf16
            .as_ref()
            .map(|range| {
                let selection_start = utf16_to_utf8_offset(new_text, range.start);
                let selection_end = utf16_to_utf8_offset(new_text, range.end);
                start + selection_start..start + selection_end
            })
            .unwrap_or_else(|| start + new_text.len()..start + new_text.len());

        self.replace_range(range, new_text, cx);
        self.marked_range = if new_text.is_empty() {
            None
        } else {
            Some(start..start + new_text.len())
        };
        self.selected_range = selected_range;
        cx.notify();
    }

    fn bounds_for_range(
        &mut self,
        range_utf16: Range<usize>,
        bounds: Bounds<Pixels>,
        window: &mut Window,
        _: &mut Context<Self>,
    ) -> Option<Bounds<Pixels>> {
        let line = self.last_layout.as_ref()?;
        let range = self.range_from_utf16(&range_utf16);
        let start = line.visual_position_for_byte_index(range.start, window.line_height())?;
        let end = line.visual_position_for_byte_index(range.end, window.line_height())?;
        let left = start.x.min(end.x);
        let right = start.x.max(end.x);
        Some(Bounds::new(
            point(bounds.left() + left, bounds.top() + start.y),
            gpui::size(right - left, window.line_height()),
        ))
    }

    fn set_selected_text_range(
        &mut self,
        range_utf16: Range<usize>,
        _: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.selected_range = self.range_from_utf16(&range_utf16);
        self.selection_reversed = false;
        cx.notify();
    }

    fn text_length_utf16(
        &mut self,
        _: &mut Window,
        _: &mut Context<Self>,
    ) -> Option<usize> {
        Some(self.value.encode_utf16().count())
    }

    fn character_index_for_point(
        &mut self,
        position: gpui::Point<Pixels>,
        window: &mut Window,
        _: &mut Context<Self>,
    ) -> Option<usize> {
        let bounds = self.last_bounds?;
        let line = self.last_layout.as_ref()?;
        let local = point(position.x - bounds.left(), position.y - bounds.top());
        let offset = line
            .closest_byte_index_for_pixel_point(local, window.line_height())
            .unwrap_or_else(|edge| edge);
        Some(self.offset_to_utf16(offset))
    }
}

impl Focusable for AnnotationTextEntry {
    fn focus_handle(&self, _: &App) -> FocusHandle {
        self.focus_handle.clone()
    }
}

struct TextElement {
    input: Entity<AnnotationTextEntry>,
}

struct TextPrepaint {
    line: Option<ShapedText>,
    cursor: Option<PaintQuad>,
    selection: Option<PaintQuad>,
}

impl IntoElement for TextElement {
    type Element = Self;

    fn into_element(self) -> Self::Element {
        self
    }
}

impl Element for TextElement {
    type RequestLayoutState = ();
    type PrepaintState = TextPrepaint;

    fn id(&self) -> Option<gpui::ElementId> {
        None
    }

    fn source_location(&self) -> Option<&'static std::panic::Location<'static>> {
        None
    }

    fn request_layout(
        &mut self,
        _: Option<&GlobalElementId>,
        _: Option<&gpui::InspectorElementId>,
        window: &mut Window,
        cx: &mut App,
    ) -> (LayoutId, Self::RequestLayoutState) {
        let mut style = Style::default();
        style.size.width = relative(1.).into();
        style.size.height = window.line_height().into();
        (window.request_layout(style, [], cx), ())
    }

    fn prepaint(
        &mut self,
        _: Option<&GlobalElementId>,
        _: Option<&gpui::InspectorElementId>,
        bounds: Bounds<Pixels>,
        _: &mut Self::RequestLayoutState,
        window: &mut Window,
        cx: &mut App,
    ) -> Self::PrepaintState {
        let input = self.input.read(cx);
        let value = input.value.clone();
        let selected_range = input.selected_range.clone();
        let cursor_offset = input.cursor_offset();
        let text_style = window.text_style();
        let empty = value.is_empty();
        let display_text: SharedString = if empty {
            "输入标注文字…".into()
        } else {
            value
        };
        let run = TextRun {
            len: display_text.len(),
            font: text_style.font(),
            color: if empty { hsla(0.0, 0.0, 0.52, 1.0) } else { text_style.color },
            ..Default::default()
        };
        let font_size = text_style.font_size.to_pixels(window.rem_size());
        let line_height = window.line_height();
        let line = window
            .text_system()
            .shape_text(
                display_text,
                font_size,
                &[run],
                Some(bounds.size.width),
                Some(1),
            )
            .expect("failed to shape annotation text input");
        let cursor_position = line
            .visual_position_for_byte_index(cursor_offset, line_height)
            .unwrap_or(point(px(0.), px(0.)));
        let (selection, cursor) = if selected_range.is_empty() {
            (
                None,
                Some(fill(
                    Bounds::new(
                        point(
                            bounds.left() + cursor_position.x,
                            bounds.top() + cursor_position.y,
                        ),
                        gpui::size(px(1.5), line_height),
                    ),
                    rgb(0x55d6be),
                )),
            )
        } else {
            let start = line
                .visual_position_for_byte_index(selected_range.start, line_height)
                .unwrap_or(point(px(0.), px(0.)));
            let end = line
                .visual_position_for_byte_index(selected_range.end, line_height)
                .unwrap_or(start);
            let left = start.x.min(end.x);
            let right = start.x.max(end.x);
            (
                Some(fill(
                    Bounds::new(
                        point(bounds.left() + left, bounds.top() + start.y),
                        gpui::size(right - left, line_height),
                    ),
                    gpui::rgba(0x3355d6be),
                )),
                None,
            )
        };
        TextPrepaint {
            line: Some(line),
            cursor,
            selection,
        }
    }

    fn paint(
        &mut self,
        _: Option<&GlobalElementId>,
        _: Option<&gpui::InspectorElementId>,
        bounds: Bounds<Pixels>,
        _: &mut Self::RequestLayoutState,
        prepaint: &mut Self::PrepaintState,
        window: &mut Window,
        cx: &mut App,
    ) {
        let focus_handle = self.input.read(cx).focus_handle.clone();
        window.handle_input(
            &focus_handle,
            ElementInputHandler::new(bounds, self.input.clone()),
            cx,
        );

        if let Some(selection) = prepaint.selection.take() {
            window.paint_quad(selection);
        }
        let Some(line) = prepaint.line.take() else {
            return;
        };
        let _ = line.paint(
            bounds.origin,
            window.line_height(),
            TextAlign::Left,
            None,
            window,
            cx,
        );
        if focus_handle.is_focused(window) {
            if let Some(cursor) = prepaint.cursor.take() {
                window.paint_quad(cursor);
            }
        }
        self.input.update(cx, |input, _| {
            input.last_layout = Some(line);
            input.last_bounds = Some(bounds);
        });
    }
}

impl Render for AnnotationTextEntry {
    fn render(&mut self, _window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        div()
            .key_context("DreamScreenshotAnnotationText")
            .track_focus(&self.focus_handle)
            .on_action(cx.listener(Self::backspace))
            .on_action(cx.listener(Self::delete))
            .on_action(cx.listener(Self::left))
            .on_action(cx.listener(Self::right))
            .on_action(cx.listener(Self::select_left))
            .on_action(cx.listener(Self::select_right))
            .on_action(cx.listener(Self::select_all))
            .on_action(cx.listener(Self::paste))
            .on_action(cx.listener(Self::copy))
            .on_action(cx.listener(Self::cut))
            .on_mouse_down(gpui::MouseButton::Left, cx.listener(Self::on_mouse_down))
            .on_mouse_up(gpui::MouseButton::Left, cx.listener(Self::on_mouse_up))
            .on_mouse_up_out(gpui::MouseButton::Left, cx.listener(Self::on_mouse_up))
            .on_mouse_move(cx.listener(Self::on_mouse_move))
            .w(px(280.))
            .h(px(38.))
            .px(px(8.))
            .bg(rgb(0x242a33))
            .border_1()
            .border_color(rgb(0x414a58))
            .rounded(px(6.))
            .child(TextElement {
                input: cx.entity(),
            })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn utf16_offsets_round_trip_cjk_and_surrogate_pairs() {
        let text = "A😀日本";
        let cases = [(0, 0), (1, 1), (5, 3), (8, 4), (11, 5)];

        for (utf8, utf16) in cases {
            assert_eq!(utf8_to_utf16_offset(text, utf8), utf16);
            assert_eq!(utf16_to_utf8_offset(text, utf16), utf8);
        }

        // An offset inside a surrogate pair snaps to the end of the scalar.
        assert_eq!(utf16_to_utf8_offset(text, 2), 5);
    }
}
