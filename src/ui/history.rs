//! Main window: clipboard history, search and privacy controls.

use std::collections::HashMap;
use std::sync::Arc;
use std::sync::atomic::Ordering;
use std::time::Duration;

use gpui::{
    Context, Entity, ExternalPaths, KeyDownEvent, ObjectFit, RenderImage, Subscription, Window, div,
    img, prelude::*, px, rgb,
};

use super::input::{FieldEvent, TextField};
use super::pin::PinContent;
use super::{BACKGROUND, MUTED, PANEL, TEXT, button};
use crate::annotation::flatten;
use crate::app::{self, AppState};
use crate::clipboard::{Command, Snapshot, lock};
use crate::imaging;
use crate::store::{Filter, Item, Kind};

const FILTERS: [(Filter, &str); 5] = [
    (Filter::All, "All"),
    (Filter::Text, "Text"),
    (Filter::Images, "Images"),
    (Filter::Files, "Files"),
    (Filter::Pinned, "Kept"),
];

#[derive(Clone, Copy)]
enum ItemAction {
    Copy,
    Keep,
    Float,
    Ocr,
    Edit,
    Delete,
}

pub struct HistoryView {
    search: Entity<TextField>,
    exclude: Entity<TextField>,
    items: Vec<Item>,
    thumbs: HashMap<i64, Arc<RenderImage>>,
    exclusions: Vec<String>,
    filter: Filter,
    format: String,
    confirm_clear: Option<bool>,
    show_settings: bool,
    /// The item last copied from this window, marked in the list.
    copied: Option<i64>,
    seen: u64,
    _subscriptions: [Subscription; 2],
}

impl HistoryView {
    pub fn new(window: &mut Window, cx: &mut Context<Self>) -> Self {
        let search = cx.new(|cx| TextField::new("Search history (Enter copies the first result)", cx));
        let exclude = cx.new(|cx| TextField::new("Never record text matching… (Enter)", cx));
        let subscriptions = [
            cx.subscribe(&search, |this, _, event: &FieldEvent, cx| match event {
                FieldEvent::Changed => this.reload(cx),
                FieldEvent::Submitted => {
                    if let Some(id) = this.items.first().map(|i| i.id) {
                        this.act(id, ItemAction::Copy, cx);
                    }
                }
            }),
            cx.subscribe(&exclude, |this, field, event, cx| {
                if matches!(event, FieldEvent::Submitted) {
                    let pattern = field.read(cx).text.trim().to_string();
                    if !pattern.is_empty() {
                        this.exclusions.push(pattern);
                        this.save_exclusions(cx);
                        field.update(cx, |f, cx| f.clear(cx));
                    }
                }
            }),
        ];
        // Closing would quit and drop the global hotkeys, so minimize instead.
        window.on_window_should_close(cx, |window, _| {
            window.minimize_window();
            false
        });
        let focus = search.read(cx).focus.clone();
        window.focus(&focus, cx);
        // Pick up entries recorded by the clipboard thread.
        cx.spawn(async move |this, cx| {
            loop {
                cx.background_executor().timer(Duration::from_millis(400)).await;
                let alive = this.update(cx, |this, cx| {
                    let version = cx.global::<AppState>().clip.version.load(Ordering::SeqCst);
                    if version != this.seen {
                        this.reload(cx);
                    }
                });
                if alive.is_err() {
                    break;
                }
            }
        })
        .detach();
        let (exclusions, format) = {
            let store = lock(&cx.global::<AppState>().store);
            (store.exclusions(), store.setting("format").unwrap_or_else(|| "png".into()))
        };
        let mut this = Self {
            search,
            exclude,
            items: Vec::new(),
            thumbs: HashMap::new(),
            exclusions,
            filter: Filter::All,
            format,
            confirm_clear: None,
            show_settings: false,
            copied: None,
            seen: 0,
            _subscriptions: subscriptions,
        };
        this.reload(cx);
        this
    }

    fn reload(&mut self, cx: &mut Context<Self>) {
        let query = self.search.read(cx).text.clone();
        let state = cx.global::<AppState>();
        self.seen = state.clip.version.load(Ordering::SeqCst);
        match lock(&state.store).list(&query, self.filter) {
            Ok(items) => self.items = items,
            Err(error) => log::error!("could not load history: {error}"),
        }
        self.thumbs.retain(|id, _| self.items.iter().any(|i| i.id == *id));
        for item in &self.items {
            if let Some(bytes) = &item.thumb
                && !self.thumbs.contains_key(&item.id)
                && let Ok(image) = imaging::decode(bytes)
            {
                self.thumbs.insert(item.id, imaging::render_image(&image));
            }
        }
        cx.notify();
    }

    fn save_exclusions(&mut self, cx: &mut Context<Self>) {
        if let Err(error) = lock(&cx.global::<AppState>().store).set_exclusions(&self.exclusions) {
            log::error!("could not save exclusions: {error}");
        }
        cx.notify();
    }

    fn set_setting(&self, key: &str, value: &str, cx: &mut Context<Self>) {
        if let Err(error) = lock(&cx.global::<AppState>().store).set_setting(key, value) {
            log::error!("could not save setting: {error}");
        }
    }

    /// The first click arms the button, the second one deletes.
    fn clear(&mut self, keep_pinned: bool, cx: &mut Context<Self>) {
        if self.confirm_clear != Some(keep_pinned) {
            self.confirm_clear = Some(keep_pinned);
            return cx.notify();
        }
        self.confirm_clear = None;
        if let Err(error) = lock(&cx.global::<AppState>().store).clear(keep_pinned) {
            log::error!("could not clear history: {error}");
        }
        self.reload(cx);
    }

    fn act(&mut self, id: i64, action: ItemAction, cx: &mut Context<Self>) {
        let state = cx.global::<AppState>();
        let found = lock(&state.store).get(id);
        let Ok(Some((item, content))) = found else {
            return;
        };
        let image = content.blob.as_deref().and_then(|b| imaging::decode(b).ok());
        let annotations = item.meta.annotations.clone();
        match action {
            ItemAction::Keep => {
                if let Err(error) = lock(&state.store).set_pinned(id, !item.pinned) {
                    log::error!("could not pin: {error}");
                }
            }
            ItemAction::Delete => {
                if let Err(error) = lock(&state.store).delete(id) {
                    log::error!("could not delete: {error}");
                }
            }
            ItemAction::Copy => {
                let snapshot = match item.kind {
                    Kind::Text => Snapshot::Text { text: item.text, html: content.html },
                    Kind::Files => Snapshot::Files(item.meta.files),
                    Kind::Image | Kind::Screenshot => {
                        let Some(image) = image else { return };
                        Snapshot::Image(flatten(&image, &annotations))
                    }
                };
                state.clip.send(Command::Write(snapshot));
                if let Err(error) = lock(&state.store).touch(id) {
                    log::error!("could not update history: {error}");
                }
                self.copied = Some(id);
            }
            ItemAction::Float => {
                let pinned = match image {
                    Some(image) => PinContent::Image(flatten(&image, &annotations)),
                    None => PinContent::Text(item.text),
                };
                cx.defer(move |cx| app::open_pin(pinned, 1.0, cx));
            }
            ItemAction::Ocr => {
                if let Some(image) = image {
                    cx.defer(move |cx| app::open_ocr(image, Some(id), cx));
                }
            }
            ItemAction::Edit => {
                if let Some(image) = image {
                    cx.defer(move |cx| app::open_editor(image, annotations, cx));
                }
            }
        }
        self.reload(cx);
    }

    fn row(&self, item: &Item, cx: &mut Context<Self>) -> gpui::Div {
        let id = item.id;
        let is_image = matches!(item.kind, Kind::Image | Kind::Screenshot);
        let when = chrono::DateTime::from_timestamp_millis(item.created_at)
            .map(|t| t.with_timezone(&chrono::Local).format("%m-%d %H:%M").to_string())
            .unwrap_or_default();
        let mut meta = format!("{} · {when}", item.kind.as_str());
        if is_image {
            meta.push_str(&format!(" · {}×{}", item.meta.width, item.meta.height));
        }
        if self.copied == Some(id) {
            meta.push_str(" · ✓ Copied");
        }
        let preview = if is_image {
            item.meta.ocr_text.clone().unwrap_or_default()
        } else {
            item.text.clone()
        };
        let preview: String = preview.chars().take(160).collect();
        let action = |name: &'static str, label: &'static str, kind: ItemAction, cx: &mut Context<Self>| {
            button((name, id as usize), label, false)
                .on_click(cx.listener(move |this, _, _, cx| this.act(id, kind, cx)))
        };
        let mut buttons = div()
            .flex()
            .gap_1()
            .child(action("copy", "Copy", ItemAction::Copy, cx))
            .child(action("keep", if item.pinned { "Unkeep" } else { "Keep" }, ItemAction::Keep, cx))
            .child(action("float", "Float", ItemAction::Float, cx));
        if is_image {
            buttons = buttons
                .child(action("ocr", "OCR", ItemAction::Ocr, cx))
                .child(action("edit", "Annotate", ItemAction::Edit, cx));
        }
        buttons = buttons.child(action("delete", "Delete", ItemAction::Delete, cx));
        let mut row = div().flex().gap_2().p_2().rounded_md().bg(rgb(PANEL));
        if let Some(thumb) = self.thumbs.get(&id) {
            row = row.child(img(thumb.clone()).w(px(120.0)).h(px(70.0)).object_fit(ObjectFit::Contain));
        }
        // Clicking the text of an entry copies it.
        let summary = div()
            .id(("pick", id as usize))
            .cursor_pointer()
            .on_click(cx.listener(move |this, _, _, cx| this.act(id, ItemAction::Copy, cx)))
            .child(div().text_xs().text_color(rgb(MUTED)).child(meta))
            .child(div().text_sm().max_h(px(40.0)).overflow_hidden().child(preview));
        row.child(div().flex_1().min_w_0().flex().flex_col().gap_1().child(summary).child(buttons))
    }

    fn settings(&self, cx: &mut Context<Self>) -> gpui::Div {
        let armed = self.confirm_clear;
        let actions = div()
            .flex()
            .flex_wrap()
            .gap_1()
            .child(button("format", format!("Save as {}", self.format), false).on_click(cx.listener(
                |this, _, _, cx| {
                    this.format = match this.format.as_str() {
                        "png" => "jpg",
                        "jpg" => "webp",
                        "webp" => "bmp",
                        _ => "png",
                    }
                    .to_string();
                    this.set_setting("format", &this.format, cx);
                    cx.notify();
                },
            )))
            .child(
                button(
                    "clear",
                    if armed == Some(true) { "Confirm: clear unkept" } else { "Clear history" },
                    armed == Some(true),
                )
                .on_click(cx.listener(|this, _, _, cx| this.clear(true, cx))),
            )
            .child(
                button(
                    "clear-all",
                    if armed == Some(false) { "Confirm: delete everything" } else { "Clear all" },
                    armed == Some(false),
                )
                .on_click(cx.listener(|this, _, _, cx| this.clear(false, cx))),
            );
        let mut rules = div().flex().flex_wrap().gap_1();
        for (i, pattern) in self.exclusions.iter().enumerate() {
            rules = rules.child(button(("rule", i), format!("{pattern}  ✕"), false).on_click(cx.listener(
                move |this, _, _, cx| {
                    if i < this.exclusions.len() {
                        this.exclusions.remove(i);
                        this.save_exclusions(cx);
                    }
                },
            )));
        }
        div().flex().flex_col().gap_1().child(actions).child(self.exclude.clone()).child(rules)
    }
}

impl Render for HistoryView {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let paused = cx.global::<AppState>().clip.is_paused();
        let header = div()
            .flex()
            .flex_wrap()
            .gap_1()
            .child(button("capture", "Capture (F1)", true).on_click(cx.listener(|_, _, window, cx| {
                window.minimize_window();
                cx.defer(|cx| app::start_capture(Duration::from_millis(350), cx));
            })))
            .child(button("pause", if paused { "Resume monitoring" } else { "Pause monitoring" }, paused).on_click(
                cx.listener(move |this, _, _, cx| {
                    cx.global::<AppState>().clip.paused.store(!paused, Ordering::SeqCst);
                    this.set_setting("paused", if paused { "false" } else { "true" }, cx);
                    cx.notify();
                }),
            ))
            .child(button("settings", "Settings", self.show_settings).on_click(cx.listener(|this, _, _, cx| {
                this.show_settings = !this.show_settings;
                this.confirm_clear = None;
                cx.notify();
            })))
            .child(button("quit", "Quit", false).on_click(cx.listener(|_, _, _, cx| cx.quit())));
        let mut filters = div().flex().gap_1();
        for (i, (filter, label)) in FILTERS.into_iter().enumerate() {
            filters = filters.child(button(("filter", i), label, self.filter == filter).on_click(cx.listener(
                move |this, _, _, cx| {
                    this.filter = filter;
                    this.reload(cx);
                },
            )));
        }
        let mut list = div().id("list").flex_1().min_h_0().overflow_y_scroll().flex().flex_col().gap_2();
        for item in &self.items {
            list = list.child(self.row(item, cx));
        }
        if self.items.is_empty() {
            list = list.child(div().text_color(rgb(MUTED)).child("Nothing here yet. Copy something or press F1."));
        }
        let mut root = div()
            .size_full()
            .flex()
            .flex_col()
            .gap_2()
            .p_3()
            .bg(rgb(BACKGROUND))
            .text_color(rgb(TEXT))
            .on_key_down(cx.listener(|_, event: &KeyDownEvent, window, _| {
                if event.keystroke.key == "escape" {
                    window.minimize_window();
                }
            }))
            // Drop an image file to annotate or OCR it.
            .on_drop(cx.listener(|_, paths: &ExternalPaths, _, cx| {
                if let Some(path) = paths.paths().first() {
                    match image::open(path) {
                        Ok(image) => {
                            let image = image.to_rgba8();
                            cx.defer(move |cx| app::open_editor(image, Vec::new(), cx));
                        }
                        Err(error) => log::error!("cannot open {}: {error}", path.display()),
                    }
                }
            }))
            .child(header);
        if self.show_settings {
            root = root.child(self.settings(cx));
        }
        root.child(self.search.clone()).child(filters).child(list)
    }
}
