//! A floating, draggable, zoomable reference image or note.

use std::sync::Arc;

use gpui::{
    Context, FocusHandle, KeyDownEvent, MouseButton, RenderImage, ScrollEvent, Window,
    WindowControlArea, div, img, prelude::*, px, rgb, size,
};
use image::{RgbaImage, imageops};

use super::{ACCENT, BACKGROUND, TEXT, toast};
use crate::app::AppState;
use crate::clipboard::{Command, Snapshot};
use crate::imaging;

pub enum PinContent {
    Image(RgbaImage),
    Text(String),
}

pub struct PinView {
    pub focus: FocusHandle,
    content: PinContent,
    rendered: Option<Arc<RenderImage>>,
    base: (f32, f32),
    zoom: f32,
}

impl PinView {
    pub fn new(content: PinContent, width: f32, height: f32, cx: &mut Context<Self>) -> Self {
        let rendered = match &content {
            PinContent::Image(image) => Some(imaging::render_image(image)),
            PinContent::Text(_) => None,
        };
        Self { focus: cx.focus_handle(), content, rendered, base: (width, height), zoom: 1.0 }
    }

    fn resize(&self, window: &mut Window) {
        // The one-pixel border goes around the picture, not over it.
        let side = |length: f32| px(length * self.zoom + 2.0);
        window.resize(size(side(self.base.0), side(self.base.1)));
    }

    /// Rotate or flip a floating image. `turns` swaps its width and height.
    fn transform(
        &mut self,
        operation: fn(&RgbaImage) -> RgbaImage,
        turns: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let PinContent::Image(image) = &mut self.content else {
            return;
        };
        let next = operation(image);
        *image = next;
        if let Some(old) = self.rendered.replace(imaging::render_image(image)) {
            let _ = window.drop_image(old);
        }
        if turns {
            self.base = (self.base.1, self.base.0);
            self.resize(window);
        }
        cx.notify();
    }

    fn key(&mut self, event: &KeyDownEvent, window: &mut Window, cx: &mut Context<Self>) {
        let modifiers = event.keystroke.modifiers;
        match event.keystroke.key.as_str() {
            "escape" => window.remove_window(),
            "c" if modifiers.secondary(cx) => {
                let snapshot = match &self.content {
                    PinContent::Image(image) => Snapshot::Image(image.clone()),
                    PinContent::Text(text) => Snapshot::Text { text: text.clone(), html: None },
                };
                cx.global::<AppState>().clip.send(Command::Write(snapshot));
            }
            "s" if modifiers.secondary(cx) => {
                if let PinContent::Image(image) = &self.content {
                    toast::save_image(image, cx);
                }
            }
            "r" if modifiers.shift => self.transform(imageops::rotate270, true, window, cx),
            "r" => self.transform(imageops::rotate90, true, window, cx),
            "h" => self.transform(imageops::flip_horizontal, false, window, cx),
            "0" => {
                self.zoom = 1.0;
                self.resize(window);
                cx.notify();
            }
            _ => {}
        }
    }

    fn scroll(&mut self, event: &ScrollEvent, window: &mut Window, cx: &mut Context<Self>) {
        // In a note the wheel scrolls the text, so zooming takes Ctrl (Cmd on macOS).
        if matches!(self.content, PinContent::Text(_)) && !event.modifiers.secondary(cx) {
            return;
        }
        let delta = f32::from(event.delta.pixel_delta(px(20.0)).y);
        if delta == 0.0 {
            return;
        }
        self.zoom = (self.zoom * if delta > 0.0 { 1.1 } else { 0.9 }).clamp(0.2, 5.0);
        self.resize(window);
        cx.notify();
    }
}

impl Render for PinView {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let root = div()
            .id("pin")
            .size_full()
            .border_1()
            .border_color(rgb(ACCENT))
            .track_focus(&self.focus)
            .on_key_down(cx.listener(Self::key))
            .on_scroll(cx.listener(Self::scroll))
            // Windows ignores `start_window_move`; it drags areas marked like this.
            .window_control_area(WindowControlArea::Drag)
            .on_mouse_down(
                MouseButton::Left,
                cx.listener(|this, event: &gpui::MouseDownEvent, window, cx| {
                    window.focus(&this.focus, cx);
                    if event.click_count >= 2 {
                        window.remove_window();
                        // Keep Windows from treating this as a title bar double-click.
                        cx.stop_propagation();
                    } else {
                        window.start_window_move();
                    }
                }),
            );
        match (&self.content, &self.rendered) {
            (_, Some(image)) => root.child(img(image.clone()).size_full()),
            (PinContent::Text(text), None) => root
                .overflow_y_scroll()
                .p_3()
                .bg(rgb(BACKGROUND))
                .text_color(rgb(TEXT))
                .text_sm()
                .child(text.chars().take(5000).collect::<String>()),
            _ => root,
        }
    }
}
