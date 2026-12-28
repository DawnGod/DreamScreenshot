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
use crate::i18n::{self, tr};
use crate::imaging;
use crate::store::{Filter, Item, Kind};

/// Filter, English label, Chinese label.
const FILTERS: [(Filter, &str, &str); 5] = [
    (Filter::All, "All", "全部"),
    (Filter::Text, "Text", "文本"),
    (Filter::Images, "Images", "图片"),
    (Filter::Files, "Files", "文件"),
    (Filter::Pinned, "Kept", "已收藏"),
];

fn kind_label(kind: Kind) -> &'static str {
    match kind {
        Kind::Text => tr("text", "文本"),
        Kind::Image => tr("image", "图片"),
        Kind::Files => tr("files", "文件"),
        Kind::Screenshot => tr("screenshot", "截图"),
    }
}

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
        let search = cx.new(|cx| {
            TextField::new(|| tr("Search history (Enter copies the first result)", "搜索历史（回车复制第一条结果）"), cx)
        });
        let exclude = cx.new(|cx| {
            TextField::new(|| tr("Never record text matching… (Enter)", "不记录匹配此内容的文本…（回车添加）"), cx)
        });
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
        let mut meta = format!("{} · {when}", kind_label(item.kind));
        if is_image {
            meta.push_str(&format!(" · {}×{}", item.meta.width, item.meta.height));
        }
        if self.copied == Some(id) {
            meta.push_str(tr(" · ✓ Copied", " · ✓ 已复制"));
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
        let keep = if item.pinned { tr("Unkeep", "取消收藏") } else { tr("Keep", "收藏") };
        let mut buttons = div()
            .flex()
            .gap_1()
            .child(action("copy", tr("Copy", "复制"), ItemAction::Copy, cx))
            .child(action("keep", keep, ItemAction::Keep, cx))
            .child(action("float", tr("Float", "贴图"), ItemAction::Float, cx));
        if is_image {
            buttons = buttons
                .child(action("ocr", tr("OCR", "识别文字"), ItemAction::Ocr, cx))
                .child(action("edit", tr("Annotate", "标注"), ItemAction::Edit, cx));
        }
        buttons = buttons.child(action("delete", tr("Delete", "删除"), ItemAction::Delete, cx));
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
        let format = format!("{}{}", tr("Save as ", "保存格式："), self.format);
        let actions = div()
            .flex()
            .flex_wrap()
            .gap_1()
            .child(button("format", format, false).on_click(cx.listener(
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
                    if armed == Some(true) {
                        tr("Confirm: clear unkept", "确认：清除未收藏")
                    } else {
                        tr("Clear history", "清除历史")
                    },
                    armed == Some(true),
                )
                .on_click(cx.listener(|this, _, _, cx| this.clear(true, cx))),
            )
            .child(
                button(
                    "clear-all",
                    if armed == Some(false) {
                        tr("Confirm: delete everything", "确认：全部删除")
                    } else {
                        tr("Clear all", "全部清除")
                    },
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
        let pause_label = if paused {
            tr("Resume monitoring", "恢复监听")
        } else {
            tr("Pause monitoring", "暂停监听")
        };
        let header = div()
            .flex()
            .flex_wrap()
            .gap_1()
            .child(button("capture", tr("Capture (F1)", "截图 (F1)"), true).on_click(cx.listener(
                |_, _, window, cx| {
                    window.minimize_window();
                    cx.defer(|cx| app::start_capture(Duration::from_millis(350), cx));
                },
            )))
            .child(button("pause", pause_label, paused).on_click(cx.listener(move |this, _, _, cx| {
                cx.global::<AppState>().clip.paused.store(!paused, Ordering::SeqCst);
                this.set_setting("paused", if paused { "false" } else { "true" }, cx);
                cx.notify();
            })))
            .child(button("settings", tr("Settings", "设置"), self.show_settings).on_click(cx.listener(
                |this, _, _, cx| {
                    this.show_settings = !this.show_settings;
                    this.confirm_clear = None;
                    cx.notify();
                },
            )))
            // Labelled in the other language, so its readers can find it.
            .child(button("language", tr("中文", "English"), false).on_click(cx.listener(
                |this, _, _, cx| {
                    i18n::set_chinese(!i18n::is_chinese());
                    this.set_setting("language", tr("en", "zh-CN"), cx);
                    cx.refresh_windows();
                },
            )))
            .child(button("quit", tr("Quit", "退出"), false).on_click(cx.listener(|_, _, _, cx| cx.quit())));
        let mut filters = div().flex().gap_1();
        for (i, (filter, english, chinese)) in FILTERS.into_iter().enumerate() {
            let label = tr(english, chinese);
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
            list = list.child(div().text_color(rgb(MUTED)).child(tr(
                "Nothing here yet. Copy something or press F1.",
                "还没有内容。复制一些内容，或按 F1 截图。",
            )));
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
