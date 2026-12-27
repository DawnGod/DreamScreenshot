//! OCR results: recognized lines, extracted links and e-mail addresses.

use gpui::{Context, Window, div, prelude::*, rgb};
use image::RgbaImage;

use super::{BACKGROUND, MUTED, TEXT, button};
use crate::app::AppState;
use crate::clipboard::{Command, Snapshot, lock, record};
use crate::ocr::{OcrResult, recognize};
use crate::privacy::sensitive_reason;

pub struct OcrView {
    result: Option<Result<OcrResult, String>>,
}

impl OcrView {
    pub fn new(image: RgbaImage, id: Option<i64>, cx: &mut Context<Self>) -> Self {
        let task = cx
            .background_executor()
            .spawn(async move { recognize(&image).map_err(|e| format!("{e:#}")) });
        cx.spawn(async move |this, cx| {
            let result = task.await;
            this.update(cx, |this, cx| {
                if let (Ok(found), Some(id)) = (&result, id) {
                    let state = cx.global::<AppState>();
                    let store = lock(&state.store);
                    let text = found.text();
                    // Never index text that looks like a secret.
                    if sensitive_reason(&text, &store.exclusions()).is_none() {
                        if let Err(error) = store.set_ocr(id, &text) {
                            log::error!("could not store OCR text: {error}");
                        }
                        state.clip.changed();
                    }
                }
                this.result = Some(result);
                cx.notify();
            })
        })
        .detach();
        Self { result: None }
    }
}

/// Copy to the clipboard and, unless paused or sensitive, keep in history.
fn copy(text: String, cx: &mut gpui::App) {
    let state = cx.global::<AppState>();
    let snapshot = Snapshot::Text { text: text.clone(), html: None };
    if !state.clip.is_paused() && matches!(record(&state.store, snapshot), Ok(true)) {
        state.clip.changed();
    }
    state.clip.send(Command::Write(Snapshot::Text { text, html: None }));
}

impl Render for OcrView {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let root = div()
            .id("ocr")
            .size_full()
            .overflow_y_scroll()
            .flex()
            .flex_col()
            .gap_1()
            .p_3()
            .bg(rgb(BACKGROUND))
            .text_color(rgb(TEXT));
        let result = match &self.result {
            None => return root.child("Recognizing on this computer…"),
            Some(Err(error)) => return root.child(error.clone()),
            Some(Ok(result)) => result,
        };
        if result.lines.is_empty() {
            return root.child("No text found.");
        }
        let average = result.lines.iter().map(|l| l.confidence).sum::<f32>() / result.lines.len() as f32;
        let all = result.text();
        let mut root = root
            .child(
                div()
                    .flex()
                    .justify_between()
                    .items_center()
                    .child(div().text_xs().text_color(rgb(MUTED)).child(format!(
                        "{} · {average:.0}% confidence · click a line to copy it",
                        result.languages
                    )))
                    .child(button("all", "Copy all", true).on_click(move |_, _, cx| copy(all.clone(), cx))),
            );
        let extracted = result.links.iter().chain(&result.emails);
        for (i, value) in extracted.enumerate() {
            let value = value.clone();
            root = root.child(
                button(("found", i), format!("Copy {value}"), false)
                    .on_click(move |_, _, cx| copy(value.clone(), cx)),
            );
        }
        for (i, line) in result.lines.iter().enumerate() {
            let value = line.text.clone();
            root = root.child(
                button(("line", i), line.text.clone(), false).on_click(move |_, _, cx| copy(value.clone(), cx)),
            );
        }
        root
    }
}
