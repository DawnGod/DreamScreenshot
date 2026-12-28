//! Main window: clipboard history, search and privacy controls.

use std::collections::{HashMap, HashSet};
use std::sync::Arc;
use std::sync::atomic::Ordering;
use std::time::{Duration, Instant};

use chrono::{DateTime, Local};
use gpui::{
    Context, Entity, ExternalPaths, KeyDownEvent, MouseButton, MouseDownEvent, ObjectFit, Pixels,
    Point, RenderImage, ScrollHandle, SharedString, Subscription, Window, div, img, prelude::*, px,
    rgb,
};

use super::input::{FieldEvent, TextField};
use super::pin::PinContent;
use super::{ACCENT, BACKGROUND, HOVER, MUTED, PANEL, TEXT, button, tip, toast};
use crate::annotation::flatten;
use crate::app::{self, AppState};
use crate::clipboard::{Command, Snapshot, lock};
use crate::i18n::{self, is_chinese, tr};
use crate::imaging;
use crate::models;
use crate::ocr;
use crate::store::{Filter, Item, Kind, Removed};

const MENU_WIDTH: f32 = 160.0;
/// Tall enough for all six entries of an image's menu.
const MENU_HEIGHT: f32 = 220.0;
/// How long a deleted entry can be brought back.
const UNDO_WINDOW: Duration = Duration::from_secs(10);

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

/// "just now", "5 min ago", "yesterday 14:03", or the date.
fn ago(then: DateTime<Local>, now: DateTime<Local>) -> String {
    let minutes = (now - then).num_minutes();
    let time = then.format("%H:%M");
    if minutes < 1 {
        tr("just now", "刚刚").to_string()
    } else if minutes < 60 {
        if is_chinese() {
            format!("{minutes} 分钟前")
        } else {
            format!("{minutes} min ago")
        }
    } else if then.date_naive() == now.date_naive() {
        format!("{} {time}", tr("today", "今天"))
    } else if now.date_naive().pred_opt() == Some(then.date_naive()) {
        format!("{} {time}", tr("yesterday", "昨天"))
    } else {
        then.format("%Y-%m-%d %H:%M").to_string()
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
    /// The entry chosen with the keyboard or mouse; the first one if `None`.
    selected: Option<i64>,
    /// The entry deleted last, and when, for undo.
    removed: Option<(Removed, Instant)>,
    scroll: ScrollHandle,
    /// Open context menu: the item and where it was clicked.
    menu: Option<(i64, Point<Pixels>)>,
    downloading: HashSet<&'static str>,
    model_error: Option<String>,
    seen: u64,
    _subscriptions: [Subscription; 2],
}

impl HistoryView {
    pub fn new(window: &mut Window, cx: &mut Context<Self>) -> Self {
        let search = cx.new(|cx| {
            TextField::new(|| tr("Search history · ↑↓ to choose · Enter to copy", "搜索历史 · ↑↓ 选择 · 回车复制"), cx)
        });
        let exclude = cx.new(|cx| {
            TextField::new(|| tr("Never record text matching… (Enter)", "不记录匹配此内容的文本…（回车添加）"), cx)
        });
        let subscriptions = [
            cx.subscribe_in(&search, window, |this, _, event: &FieldEvent, window, cx| match event {
                FieldEvent::Changed => {
                    this.selected = None;
                    this.scroll.scroll_to_item(0);
                    this.reload(cx);
                }
                // Copy and get out of the way, ready to paste.
                FieldEvent::Submitted => {
                    if let Some(id) = this.selected_id() {
                        this.act(id, ItemAction::Copy, cx);
                        window.minimize_window();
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
            let mut ticks = 0u32;
            loop {
                cx.background_executor().timer(Duration::from_millis(400)).await;
                ticks = ticks.wrapping_add(1);
                let alive = this.update(cx, |this, cx| {
                    if this.removed.as_ref().is_some_and(|(_, at)| at.elapsed() >= UNDO_WINDOW) {
                        this.removed = None;
                        cx.notify();
                    }
                    let version = cx.global::<AppState>().clip.version.load(Ordering::SeqCst);
                    if version != this.seen {
                        this.reload(cx);
                    } else if ticks % 150 == 0 {
                        // Once a minute, so that "5 min ago" stays true.
                        cx.notify();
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
            selected: None,
            removed: None,
            scroll: ScrollHandle::new(),
            menu: None,
            downloading: HashSet::new(),
            model_error: None,
            seen: 0,
            _subscriptions: subscriptions,
        };
        this.reload(cx);
        this
    }

    /// Bring the window forward, ready for a fresh search.
    pub fn activate(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        window.activate_window();
        self.search.update(cx, |field, cx| field.clear(cx));
        self.selected = None;
        self.menu = None;
        self.confirm_clear = None;
        self.scroll.scroll_to_item(0);
        let focus = self.search.read(cx).focus.clone();
        window.focus(&focus, cx);
        self.reload(cx);
    }

    /// Show the settings panel, e.g. from the OCR window.
    pub fn open_settings(&mut self, cx: &mut Context<Self>) {
        self.show_settings = true;
        cx.notify();
    }

    fn selected_index(&self) -> usize {
        self.selected
            .and_then(|id| self.items.iter().position(|i| i.id == id))
            .unwrap_or(0)
    }

    fn selected_id(&self) -> Option<i64> {
        self.items.get(self.selected_index()).map(|i| i.id)
    }

    fn step(&mut self, by: isize, cx: &mut Context<Self>) {
        let last = self.items.len().saturating_sub(1);
        let next = self.selected_index().saturating_add_signed(by).min(last);
        if let Some(item) = self.items.get(next) {
            self.selected = Some(item.id);
            self.scroll.scroll_to_item(next);
            cx.notify();
        }
    }

    fn delete_selected(&mut self, cx: &mut Context<Self>) {
        let index = self.selected_index();
        let Some(id) = self.items.get(index).map(|i| i.id) else {
            return;
        };
        // The highlight moves to the neighbour, so Delete can be repeated.
        let neighbour = self
            .items
            .get(index + 1)
            .or_else(|| index.checked_sub(1).and_then(|i| self.items.get(i)));
        self.selected = neighbour.map(|i| i.id);
        self.act(id, ItemAction::Delete, cx);
    }

    /// Put back the entry deleted last, while it is still held.
    fn undo_delete(&mut self, cx: &mut Context<Self>) {
        let Some((removed, _)) = self.removed.take() else {
            return;
        };
        if let Err(error) = lock(&cx.global::<AppState>().store).restore(&removed) {
            log::error!("could not restore: {error}");
        }
        self.selected = Some(removed.id);
        self.reload(cx);
        self.scroll.scroll_to_item(self.selected_index());
    }

    fn key(&mut self, event: &KeyDownEvent, window: &mut Window, cx: &mut Context<Self>) {
        // Keys typed into the other fields must not touch the history.
        let searching = self.search.read(cx).focus.is_focused(window);
        match event.keystroke.key.as_str() {
            "up" if searching => self.step(-1, cx),
            "down" if searching => self.step(1, cx),
            "delete" if searching => self.delete_selected(cx),
            "z" if searching && event.keystroke.modifiers.secondary(cx) => self.undo_delete(cx),
            // Escape closes the menu, then clears the search, then minimizes.
            "escape" => {
                if self.menu.is_some() {
                    self.close_menu(cx);
                } else if !self.search.read(cx).text.is_empty() {
                    self.search.update(cx, |field, cx| field.clear(cx));
                    self.selected = None;
                    self.reload(cx);
                } else {
                    window.minimize_window();
                }
            }
            _ => {}
        }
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
        // Clearing must not leave anything that can be brought back.
        self.removed = None;
        if let Err(error) = lock(&cx.global::<AppState>().store).clear(keep_pinned) {
            log::error!("could not clear history: {error}");
        }
        self.reload(cx);
    }

    fn toggle_model(&mut self, index: usize, cx: &mut Context<Self>) {
        let model = &models::MODELS[index];
        if self.downloading.contains(model.code) {
            return;
        }
        self.model_error = None;
        let folder = match models::app_dir() {
            Ok(dir) => dir.join(models::FOLDER),
            Err(error) => {
                self.model_error = Some(format!("{error:#}"));
                return cx.notify();
            }
        };
        if models::installed(&folder).contains(&model.code) {
            if let Err(error) = models::uninstall(model, &folder) {
                self.model_error = Some(format!("{error:#}"));
            }
            return cx.notify();
        }
        self.downloading.insert(model.code);
        let task = cx
            .background_executor()
            .spawn(async move { models::install(model, &folder).map_err(|e| format!("{e:#}")) });
        cx.spawn(async move |this, cx| {
            let result = task.await;
            this.update(cx, |this, cx| {
                this.downloading.remove(model.code);
                this.model_error = result.err();
                cx.notify();
            })
        })
        .detach();
        cx.notify();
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
                let removed = lock(&state.store).remove(id);
                match removed {
                    Ok(removed) => self.removed = removed.map(|entry| (entry, Instant::now())),
                    Err(error) => log::error!("could not delete: {error}"),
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
                self.selected = Some(id);
            }
            ItemAction::Float => {
                let pinned = match image {
                    Some(image) => PinContent::Image(flatten(&image, &annotations)),
                    None => PinContent::Text(item.text),
                };
                cx.defer(move |cx| app::open_pin(pinned, 1.0, None, cx));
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

    fn row(&self, item: &Item, selected: bool, cx: &mut Context<Self>) -> gpui::Div {
        let id = item.id;
        let is_image = matches!(item.kind, Kind::Image | Kind::Screenshot);
        let when = DateTime::from_timestamp_millis(item.created_at)
            .map(|t| ago(t.with_timezone(&Local), Local::now()))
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
        // Buttons appear on the chosen and the hovered entry, to keep the list calm.
        let group = SharedString::from(format!("row-{id}"));
        if !selected {
            buttons = buttons.invisible().group_hover(group.clone(), |s| s.visible());
        }
        let mut row = div()
            .group(group)
            .flex()
            .gap_2()
            .p_2()
            .rounded_md()
            .border_1()
            .border_color(rgb(if selected { ACCENT } else { PANEL }))
            .bg(rgb(PANEL))
            .on_mouse_down(
                MouseButton::Right,
                cx.listener(move |this, event: &MouseDownEvent, _, cx| {
                    this.selected = Some(id);
                    this.menu = Some((id, event.position));
                    cx.stop_propagation();
                    cx.notify();
                }),
            );
        if let Some(thumb) = self.thumbs.get(&id) {
            // No left-button handler on purpose: only a right click does anything.
            let thumbnail = div()
                .flex_none()
                .child(img(thumb.clone()).w(px(120.0)).h(px(70.0)).object_fit(ObjectFit::Contain));
            row = row.child(thumbnail);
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

    fn close_menu(&mut self, cx: &mut Context<Self>) {
        self.menu = None;
        cx.notify();
    }

    fn context_menu(&self, id: i64, at: Point<Pixels>, window: &Window, cx: &mut Context<Self>) -> gpui::Div {
        let view = window.viewport_size();
        let x = f32::from(at.x).min(f32::from(view.width) - MENU_WIDTH).max(0.0);
        let y = f32::from(at.y).min(f32::from(view.height) - MENU_HEIGHT).max(0.0);
        let pinned = self.items.iter().any(|i| i.id == id && i.pinned);
        let is_image = self
            .items
            .iter()
            .any(|i| i.id == id && matches!(i.kind, Kind::Image | Kind::Screenshot));
        let keep = if pinned { tr("Unkeep", "取消收藏") } else { tr("Keep", "收藏") };
        let entries = [
            ("menu-copy", tr("Copy", "复制"), ItemAction::Copy),
            ("menu-keep", keep, ItemAction::Keep),
            ("menu-float", tr("Float", "贴图"), ItemAction::Float),
            ("menu-ocr", tr("OCR", "识别文字"), ItemAction::Ocr),
            ("menu-edit", tr("Annotate", "标注"), ItemAction::Edit),
            ("menu-delete", tr("Delete", "删除"), ItemAction::Delete),
        ];
        let mut menu = div()
            .absolute()
            .left(px(x))
            .top(px(y))
            .w(px(MENU_WIDTH))
            .flex()
            .flex_col()
            .gap_1()
            .p_1()
            .rounded_md()
            .border_1()
            .border_color(rgb(HOVER))
            .bg(rgb(BACKGROUND))
            .occlude();
        for (name, label, action) in entries {
            if !is_image && matches!(action, ItemAction::Ocr | ItemAction::Edit) {
                continue;
            }
            menu = menu.child(button((name, id as usize), label, false).on_click(cx.listener(
                move |this, _, _, cx| {
                    this.close_menu(cx);
                    this.act(id, action, cx);
                },
            )));
        }
        menu
    }

    fn model_settings(&self, cx: &mut Context<Self>) -> gpui::Div {
        let folder = models::app_dir().map(|d| d.join(models::FOLDER));
        let installed = folder.as_ref().map(|f| models::installed(f)).unwrap_or_default();
        let mut section = div()
            .flex()
            .flex_col()
            .gap_1()
            .child(div().text_sm().child(tr("OCR language models", "OCR 语言模型")));
        if let Ok(folder) = &folder {
            section = section
                .child(div().text_xs().text_color(rgb(MUTED)).child(folder.display().to_string()));
        }
        if ocr::engine().is_none() {
            section = section.child(div().text_xs().child(tr(
                "Tesseract engine not found. Install it, or put it in a \"tesseract\" folder beside the app.",
                "未找到 Tesseract 引擎。请安装，或放入程序目录下的 tesseract 文件夹。",
            )));
        }
        for (i, model) in models::MODELS.iter().enumerate() {
            let present = installed.contains(&model.code);
            let busy = self.downloading.contains(model.code);
            let label = if busy {
                tr("Downloading…", "下载中…")
            } else if present {
                tr("Uninstall", "卸载")
            } else {
                tr("Install", "安装")
            };
            let description = format!(
                "{} · {:.1} MB{}",
                tr(model.english, model.chinese),
                model.bytes as f64 / 1e6,
                if present { tr(" · installed", " · 已安装") } else { "" },
            );
            section = section.child(
                div()
                    .flex()
                    .items_center()
                    .justify_between()
                    .gap_2()
                    .child(div().text_sm().child(description))
                    .child(
                        button(("model", i), label, busy)
                            .on_click(cx.listener(move |this, _, _, cx| this.toggle_model(i, cx))),
                    ),
            );
        }
        if let Some(error) = &self.model_error {
            section = section.child(div().text_xs().child(error.clone()));
        }
        section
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
        div()
            .flex()
            .flex_col()
            .gap_1()
            .child(actions)
            .child(self.exclude.clone())
            .child(rules)
            .child(self.model_settings(cx))
    }
}

impl Render for HistoryView {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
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
                |this, _, window, cx| {
                    this.show_settings = !this.show_settings;
                    this.confirm_clear = None;
                    if !this.show_settings {
                        // The field holding the keyboard may just have gone.
                        let focus = this.search.read(cx).focus.clone();
                        window.focus(&focus, cx);
                    }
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
                    this.selected = None;
                    this.scroll.scroll_to_item(0);
                    this.reload(cx);
                },
            )));
        }
        let mut list = div()
            .id("list")
            .flex_1()
            .min_h_0()
            .overflow_y_scroll()
            .track_scroll(&self.scroll)
            .flex()
            .flex_col()
            .gap_2();
        let selected = self.selected_index();
        for (i, item) in self.items.iter().enumerate() {
            list = list.child(self.row(item, i == selected, cx));
        }
        if self.items.is_empty() {
            let narrowed = self.filter != Filter::All || !self.search.read(cx).text.is_empty();
            let message = if narrowed {
                tr("No matches. Press Esc to clear the search.", "没有匹配的内容。按 Esc 清除搜索。")
            } else {
                tr("Nothing here yet. Copy something or press F1.", "还没有内容。复制一些内容，或按 F1 截图。")
            };
            list = list.child(div().text_color(rgb(MUTED)).child(message));
        }
        let unavailable = cx.global::<AppState>().hotkey_errors.join(", ");
        let mut root = div()
            .size_full()
            .relative()
            .flex()
            .flex_col()
            .gap_2()
            .p_3()
            .bg(rgb(BACKGROUND))
            .text_color(rgb(TEXT))
            .on_key_down(cx.listener(Self::key))
            // Drop an image file to annotate or OCR it.
            .on_drop(cx.listener(|_, paths: &ExternalPaths, _, cx| {
                if let Some(path) = paths.paths().first() {
                    match image::open(path) {
                        Ok(image) => {
                            let image = image.to_rgba8();
                            cx.defer(move |cx| app::open_editor(image, Vec::new(), cx));
                        }
                        Err(error) => {
                            log::error!("cannot open {}: {error}", path.display());
                            let name = path.file_name().unwrap_or_default().to_string_lossy();
                            let message = format!(
                                "{}: {name}",
                                tr("Could not open as an image", "无法作为图片打开"),
                            );
                            cx.defer(move |cx| toast::show(message, None, cx));
                        }
                    }
                }
            }))
            .child(header);
        if !unavailable.is_empty() {
            let warning = format!(
                "{}: {unavailable}",
                tr("Shortcuts unavailable, another app may be using them", "快捷键不可用，可能被其他程序占用"),
            );
            root = root.child(div().text_xs().text_color(rgb(0xf59e0b)).child(warning));
        }
        if self.show_settings {
            root = root.child(self.settings(cx));
        }
        let keys = tr(
            "F1 capture · F3 float · Ctrl+Shift+H history · ↑↓ choose · Enter copy · Del delete",
            "F1 截图 · F3 贴图 · Ctrl+Shift+H 历史 · ↑↓ 选择 · 回车复制 · Del 删除",
        );
        root = root.child(self.search.clone()).child(filters).child(list);
        if self.removed.is_some() {
            let shortcut = if cfg!(target_os = "macos") { "⌘Z" } else { "Ctrl+Z" };
            root = root.child(
                div()
                    .flex()
                    .items_center()
                    .justify_between()
                    .gap_2()
                    .child(div().text_sm().child(tr("Entry deleted", "已删除一条记录")))
                    .child(
                        button("undo", tr("Undo", "撤销"), true)
                            .tooltip(tip(shortcut.into()))
                            .on_click(cx.listener(|this, _, _, cx| this.undo_delete(cx))),
                    ),
            );
        }
        root = root.child(div().text_xs().text_color(rgb(MUTED)).child(keys));
        if let Some((id, at)) = self.menu {
            // A click anywhere outside the menu closes it.
            let backdrop = div()
                .absolute()
                .top_0()
                .left_0()
                .size_full()
                .occlude()
                .on_mouse_down(MouseButton::Left, cx.listener(|this, _, _, cx| this.close_menu(cx)))
                .on_mouse_down(MouseButton::Right, cx.listener(|this, _, _, cx| this.close_menu(cx)));
            root = root.child(backdrop).child(self.context_menu(id, at, window, cx));
        }
        root
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use chrono::TimeZone;

    #[test]
    fn times_read_naturally() {
        let now = Local.with_ymd_and_hms(2026, 6, 15, 12, 0, 0).unwrap();
        let back = |minutes: i64| ago(now - chrono::TimeDelta::minutes(minutes), now);
        assert_eq!(back(0), "just now");
        assert_eq!(back(5), "5 min ago");
        assert_eq!(back(180), "today 09:00");
        assert_eq!(back(24 * 60), "yesterday 12:00");
        assert_eq!(back(72 * 60), "2026-06-12 12:00");
    }
}
