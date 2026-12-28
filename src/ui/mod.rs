pub mod capture;
pub mod history;
pub mod input;
pub mod pin;
pub mod results;
pub mod selection;
pub mod toast;

use gpui::{
    AnyView, App, Context, Div, ElementId, SharedString, Stateful, Window, div, prelude::*, rgb,
};

pub const BACKGROUND: u32 = 0x1e1f22;
pub const PANEL: u32 = 0x2b2d31;
pub const HOVER: u32 = 0x3a3d43;
pub const ACCENT: u32 = 0x3b82f6;
pub const TEXT: u32 = 0xe6e6e6;
pub const MUTED: u32 = 0x9aa0a6;

pub fn button(id: impl Into<ElementId>, label: impl Into<SharedString>, active: bool) -> Stateful<Div> {
    div()
        .id(id)
        .px_2()
        .py_1()
        .rounded_md()
        .text_sm()
        .cursor_pointer()
        .text_color(rgb(TEXT))
        .bg(rgb(if active { ACCENT } else { PANEL }))
        .hover(move |s| s.bg(rgb(if active { ACCENT } else { HOVER })))
        .child(label.into())
}

struct Tooltip(SharedString);

impl Render for Tooltip {
    fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        div()
            .px_2()
            .py_1()
            .rounded_md()
            .border_1()
            .border_color(rgb(HOVER))
            .bg(rgb(BACKGROUND))
            .text_xs()
            .text_color(rgb(TEXT))
            .child(self.0.clone())
    }
}

/// A hover hint, for `.tooltip(..)`.
pub fn tip(text: SharedString) -> impl Fn(&mut Window, &mut App) -> AnyView + 'static {
    move |_, cx| cx.new(|_| Tooltip(text.clone())).into()
}
