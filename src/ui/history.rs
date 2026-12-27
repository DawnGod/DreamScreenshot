use std::sync::atomic::Ordering::SeqCst;
use std::sync::Arc;
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use gpui::prelude::*;
use gpui::*;

use super::{button, notify_user, open_editor, open_ocr, open_pin, start_capture, AppState};
use crate::clipboard::Content;
use crate::store::Full;

struct Row {
    id: i64,
    kind: String,
    text: String,
    thumb: Option<Arc<Image>>,
    pinned: bool,
    used_at: i64,
}

#[derive(Clone, Copy)]
enum Op {
    Copy,
    Pin(bool),
    Delete,
    Edit,
    Ocr,
    Float,
}

pub struct History {
    focus: FocusHandle,
    query: String,
    rows: Vec<Row>,
    revision: u64,
    /// Pending clear confirmation; the value is "keep pinned".
    confirm: Option<bool>,
}

fn age(ms: i64) -> String {
    let now = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_millis() as i64)
        .unwrap_or(ms);
    match (now - ms).max(0) / 1000 {
        s if s < 60 => "just now".into(),
        s if s < 3600 => format!("{} min ago", s / 60),
        s if s < 86400 => format!("{} h ago", s / 3600),
        s => format!("{} d ago", s / 86400),
    }
}

impl History {
    pub fn new(window: &mut Window, cx: &mut Context<Self>) -> Self {
        let focus = cx.focus_handle();
        window.focus(&focus, cx);
        cx.spawn(async move |this, cx| loop {
            cx.background_executor().timer(Duration::from_millis(400)).await;
            let alive = this.update(cx, |this: &mut History, cx| {
                let revision = cx.global::<AppState>().clip.shared.revision.load(SeqCst);
                if revision != this.revision {
                    this.reload(cx);
                }
            });
            if alive.is_err() {
                break;
            }
        })
        .detach();
        let mut this = Self { focus, query: String::new(), rows: Vec::new(), revision: 0, confirm: None };
        this.reload(cx);
        this
    }

    fn reload(&mut self, cx: &mut Context<Self>) {
        let state = cx.global::<AppState>();
        self.revision = state.clip.shared.revision.load(SeqCst);
        match state.store.list(&self.query, 100) {
            Ok(entries) => {
                self.rows = entries
                    .into_iter()
                    .map(|e| Row {
                        id: e.id,
                        kind: e.kind,
                        text: e.text.split_whitespace().collect::<Vec<_>>().join(" "),
                        thumb: e
                            .thumb
                            .map(|b| Arc::new(Image::from_bytes(gpui::ImageFormat::Png, b))),
                        pinned: e.pinned,
                        used_at: e.used_at,
                    })
                    .collect();
            }
            Err(e) => eprintln!("could not read history: {e}"),
        }
        cx.notify();
    }

    fn run(&mut self, id: i64, op: Op, cx: &mut Context<Self>) {
        let state = cx.global::<AppState>();
        let result = match op {
            Op::Pin(pinned) => state.store.set_pinned(id, pinned).map(|_| None),
            Op::Delete => state.store.delete(id).map(|_| None),
            _ => state.store.get(id),
        };
        match result {
            Ok(Some(entry)) => {
                if let Err(e) = use_entry(entry, op, cx) {
                    notify_user(format!("Could not use entry: {e}"), cx);
                }
            }
            Ok(None) => {}
            Err(e) => notify_user(format!("History error: {e}"), cx),
        }
        self.reload(cx);
    }

    fn key_down(&mut self, ev: &KeyDownEvent, _: &mut Window, cx: &mut Context<Self>) {
        let key = &ev.keystroke;
        if key.modifiers.control || key.modifiers.platform {
            if key.key != "v" {
                return;
            }
            if let Some(text) = cx.read_from_clipboard().and_then(|c| c.text()) {
                self.query.push_str(text.trim());
            }
        } else if key.key == "backspace" {
            self.query.pop();
        } else if key.key == "escape" {
            self.query.clear();
        } else if let Some(c) = &key.key_char {
            self.query.extend(c.chars().filter(|c| !c.is_control()));
        }
        self.reload(cx);
    }

    fn open_file(&mut self, cx: &mut Context<Self>) {
        let paths = cx.prompt_for_paths(PathPromptOptions {
            files: true,
            directories: false,
            multiple: false,
            prompt: None,
        });
        cx.spawn(async move |_, cx| {
            let Ok(Ok(Some(paths))) = paths.await else { return };
            let Some(path) = paths.into_iter().next() else { return };
            let _ = cx.update(|cx| match ::image::open(&path) {
                Ok(image) => open_editor(image.to_rgba8(), Vec::new(), cx),
                Err(e) => notify_user(format!("Could not open image: {e}"), cx),
            });
        })
        .detach();
    }

    fn clear(&mut self, keep_pinned: bool, cx: &mut Context<Self>) {
        if self.confirm != Some(keep_pinned) {
            self.confirm = Some(keep_pinned);
            return cx.notify();
        }
        self.confirm = None;
        if let Err(e) = cx.global::<AppState>().store.clear(keep_pinned) {
            notify_user(format!("Could not clear history: {e}"), cx);
        }
        self.reload(cx);
    }

    fn toggle(&mut self, pause: bool, cx: &mut Context<Self>) {
        let state = cx.global_mut::<AppState>();
        let flag = if pause {
            &state.clip.shared.paused
        } else {
            &state.clip.shared.skip_sensitive
        };
        let on = !flag.load(SeqCst);
        flag.store(on, SeqCst);
        if pause {
            state.config.monitoring_paused = on;
        } else {
            state.config.skip_sensitive = on;
        }
        if let Err(e) = state.config.save(&state.config_path) {
            notify_user(format!("Could not save settings: {e}"), cx);
        }
        cx.notify();
    }
}

fn use_entry(entry: Full, op: Op, cx: &mut App) -> anyhow::Result<()> {
    let decode = |bytes: &[u8]| ::image::load_from_memory(bytes).map(|i| i.to_rgba8());
    let image = entry.image.as_deref().map(decode).transpose()?;
    match (op, image) {
        (Op::Copy, image) => {
            let content = match (entry.kind.as_str(), image) {
                (_, Some(image)) => Content::Image(image),
                ("files", _) => Content::Files(entry.meta.files.iter().map(Into::into).collect()),
                ("html", _) => Content::Html(entry.html.unwrap_or_default(), entry.text),
                _ => Content::Text(entry.text),
            };
            cx.global::<AppState>().clip.set(content);
        }
        (Op::Edit, Some(image)) => match entry.source {
            Some(source) => open_editor(decode(&source)?, entry.meta.annotations, cx),
            None => open_editor(image, Vec::new(), cx),
        },
        (Op::Ocr, Some(image)) => open_ocr(image, cx),
        (Op::Float, Some(image)) => {
            let dims = size(px(image.width() as f32), px(image.height() as f32));
            open_pin(image, Bounds::centered(None, dims, cx), cx);
        }
        _ => {}
    }
    Ok(())
}

impl Render for History {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let state = cx.global::<AppState>();
        let paused = state.clip.shared.paused.load(SeqCst);
        let filtering = state.clip.shared.skip_sensitive.load(SeqCst);
        let notice = state.notice.clone();
        let capture = format!("Capture ({})", state.config.capture_hotkey);

        let header = div()
            .flex()
            .flex_wrap()
            .gap_2()
            .child(button("capture", capture, true).on_click(cx.listener(
                |_, _: &ClickEvent, window, cx| {
                    window.minimize_window();
                    start_capture(cx);
                },
            )))
            .child(button("open", "Open image", false).on_click(
                cx.listener(|this, _: &ClickEvent, _, cx| this.open_file(cx)),
            ))
            .child(button("grab", "Edit clipboard image", false).on_click(cx.listener(
                |_, _: &ClickEvent, _, cx| match cx.global::<AppState>().clip.image() {
                    Some(image) => open_editor(image, Vec::new(), cx),
                    None => notify_user("The clipboard has no image".into(), cx),
                },
            )))
            .child(
                button("pause", if paused { "Resume monitoring" } else { "Pause monitoring" }, paused)
                    .on_click(cx.listener(|this, _: &ClickEvent, _, cx| this.toggle(true, cx))),
            )
            .child(
                button("filter", if filtering { "Secret filter: on" } else { "Secret filter: off" }, false)
                    .on_click(cx.listener(|this, _: &ClickEvent, _, cx| this.toggle(false, cx))),
            )
            .child(
                button("clear", if self.confirm == Some(true) { "Confirm clear" } else { "Clear unpinned" }, false)
                    .on_click(cx.listener(|this, _: &ClickEvent, _, cx| this.clear(true, cx))),
            )
            .child(
                button("wipe", if self.confirm == Some(false) { "Confirm: delete all" } else { "Clear all" }, false)
                    .on_click(cx.listener(|this, _: &ClickEvent, _, cx| this.clear(false, cx))),
            );

        let mut list = div()
            .id("list")
            .flex_1()
            .min_h_0()
            .overflow_y_scroll()
            .flex()
            .flex_col()
            .gap_1();
        for row in &self.rows {
            let id = row.id;
            let n = id as usize;
            let mut ops = vec![
                (("copy", n), "Copy", Op::Copy),
                (("keep", n), if row.pinned { "Unpin" } else { "Pin" }, Op::Pin(!row.pinned)),
                (("delete", n), "Delete", Op::Delete),
            ];
            if row.kind == "image" {
                ops.extend([
                    (("edit", n), "Edit", Op::Edit),
                    (("ocr", n), "OCR", Op::Ocr),
                    (("float", n), "Float", Op::Float),
                ]);
            }
            let mut actions = div().flex().gap_1();
            for (key, label, op) in ops {
                actions = actions.child(button(key, label, false).on_click(
                    cx.listener(move |this, _: &ClickEvent, _, cx| this.run(id, op, cx)),
                ));
            }
            let meta = format!(
                "{}{} \u{b7} {}",
                if row.pinned { "pinned \u{b7} " } else { "" },
                row.kind,
                age(row.used_at)
            );
            list = list.child(
                div()
                    .flex()
                    .flex_shrink_0()
                    .items_center()
                    .gap_2()
                    .p_2()
                    .rounded_md()
                    .bg(rgb(if row.pinned { 0x2a2a40 } else { 0x1e1e2e }))
                    .children(row.thumb.clone().map(|t| img(t).max_w(px(96.)).h(px(40.))))
                    .child(
                        div()
                            .flex_1()
                            .min_w_0()
                            .child(div().truncate().text_sm().child(row.text.clone()))
                            .child(div().text_xs().text_color(rgb(0x7f849c)).child(meta)),
                    )
                    .child(actions),
            );
        }
        if self.rows.is_empty() {
            list = list.child(div().p_4().text_color(rgb(0x7f849c)).child("Nothing here yet."));
        }

        let search = if self.query.is_empty() {
            "Type to search history".to_string()
        } else {
            format!("Search: {}", self.query)
        };
        div()
            .size_full()
            .flex()
            .flex_col()
            .gap_2()
            .p_3()
            .bg(rgb(0x11111b))
            .text_color(rgb(0xcdd6f4))
            .track_focus(&self.focus)
            .on_key_down(cx.listener(Self::key_down))
            .child(header)
            .child(div().px_2().py_1().rounded_md().bg(rgb(0x1e1e2e)).text_sm().child(search))
            .children((!notice.is_empty()).then(|| div().text_xs().text_color(rgb(0xf9e2af)).child(notice)))
            .child(list)
    }
}
