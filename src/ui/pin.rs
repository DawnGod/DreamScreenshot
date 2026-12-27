use std::sync::Arc;

use gpui::prelude::*;
use gpui::*;

use super::{notify_user, render_image, AppState};
use crate::clipboard::Content;

/// A screenshot floating above other windows.
pub struct PinView {
    focus: FocusHandle,
    image: ::image::RgbaImage,
    shown: Arc<RenderImage>,
}

pub fn open_pin(image: ::image::RgbaImage, bounds: Bounds<Pixels>, cx: &mut App) {
    let options = WindowOptions {
        window_bounds: Some(WindowBounds::Windowed(bounds)),
        titlebar: None,
        kind: WindowKind::PopUp,
        ..Default::default()
    };
    let opened = cx.open_window(options, |window, cx| {
        cx.new(|cx| {
            let focus = cx.focus_handle();
            window.focus(&focus, cx);
            let shown = render_image(&image);
            PinView { focus, image, shown }
        })
    });
    if let Err(e) = opened {
        notify_user(format!("Could not pin image: {e}"), cx);
    }
}

impl Render for PinView {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        div()
            .size_full()
            .border_1()
            .border_color(rgb(0x3b82f6))
            .track_focus(&self.focus)
            .on_key_down(cx.listener(|this, ev: &KeyDownEvent, window, cx| {
                let key = &ev.keystroke;
                if key.key == "escape" {
                    window.remove_window();
                } else if key.key == "c" && (key.modifiers.control || key.modifiers.platform) {
                    let image = this.image.clone();
                    cx.global::<AppState>().clip.set(Content::Image(image));
                }
            }))
            .on_mouse_down(MouseButton::Left, |ev, window, _| {
                if ev.click_count >= 2 {
                    window.remove_window();
                } else {
                    window.start_window_move();
                }
            })
            .child(img(self.shown.clone()).size_full().object_fit(ObjectFit::Contain))
    }
}
