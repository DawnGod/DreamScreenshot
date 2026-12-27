use gpui::prelude::*;
use gpui::*;

use super::{button, notify_user, remember, AppState};
use crate::clipboard::Content;
use crate::ocr::{self, OcrResult};
use crate::store::NewEntry;

pub struct OcrView {
    state: Option<Result<OcrResult, String>>,
}

pub fn open_ocr(image: ::image::RgbaImage, cx: &mut App) {
    let bounds = Bounds::centered(None, size(px(560.), px(480.)), cx);
    let options = WindowOptions {
        window_bounds: Some(WindowBounds::Windowed(bounds)),
        ..Default::default()
    };
    let opened = cx.open_window(options, |_, cx| {
        let config = &cx.global::<AppState>().config;
        let (program, languages) = (config.tesseract_path.clone(), config.ocr_languages.clone());
        cx.new(|cx: &mut Context<OcrView>| {
            cx.spawn(async move |this, cx| {
                let result = cx
                    .background_executor()
                    .spawn(async move { ocr::recognize(&image, &program, &languages) })
                    .await
                    .map_err(|e| e.to_string());
                let _ = this.update(cx, |this: &mut OcrView, cx| {
                    if let Ok(r) = &result {
                        if !r.text.is_empty() {
                            remember(Ok(NewEntry::text("ocr", r.text.clone(), None)), cx);
                        }
                    }
                    this.state = Some(result);
                    cx.notify();
                });
            })
            .detach();
            OcrView { state: None }
        })
    });
    if let Err(e) = opened {
        notify_user(format!("Could not open OCR window: {e}"), cx);
    }
}

/// Joins wrapped lines, adding a space only after Latin text.
fn single_line(text: &str) -> String {
    let mut out = String::new();
    for line in text.lines().map(str::trim).filter(|l| !l.is_empty()) {
        if out.chars().last().is_some_and(|c| c.is_ascii()) {
            out.push(' ');
        }
        out.push_str(line);
    }
    out
}

fn copy_button(id: impl Into<ElementId>, label: impl Into<SharedString>, text: String) -> Stateful<Div> {
    button(id, label, false).on_click(move |_, _, cx| {
        cx.global::<AppState>().clip.set(Content::Text(text.clone()));
    })
}

impl Render for OcrView {
    fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        let root = div()
            .size_full()
            .flex()
            .flex_col()
            .gap_2()
            .p_3()
            .bg(rgb(0x11111b))
            .text_color(rgb(0xcdd6f4));
        match &self.state {
            None => root.child("Recognizing on this device\u{2026}"),
            Some(Err(e)) => root.child(format!("OCR failed: {e}")),
            Some(Ok(r)) => {
                let mut note = format!("Confidence {:.0}%", r.confidence);
                if !r.missing_languages.is_empty() {
                    note = format!("{note}. Not installed: {}", r.missing_languages.join(", "));
                }
                let mut body = div().id("text").flex_1().min_h_0().overflow_y_scroll();
                for line in r.text.lines() {
                    body = body.child(div().min_h(px(20.)).child(line.to_string()));
                }
                let mut actions = div()
                    .flex()
                    .flex_wrap()
                    .gap_2()
                    .child(copy_button("all", "Copy text", r.text.clone()))
                    .child(copy_button("line", "Copy as one line", single_line(&r.text)));
                for (i, link) in r.links.iter().enumerate() {
                    actions = actions.child(copy_button(("link", i), format!("Copy {link}"), link.clone()));
                }
                root.child(div().text_xs().child(note)).child(actions).child(body)
            }
        }
    }
}
