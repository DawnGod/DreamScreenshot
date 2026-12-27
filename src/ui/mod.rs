mod editor;
mod history;
mod ocr_view;
mod pin;

use std::path::PathBuf;
use std::sync::atomic::Ordering::SeqCst;
use std::sync::Arc;
use std::time::Duration;

use ab_glyph::FontVec;
use global_hotkey::hotkey::HotKey;
use global_hotkey::{GlobalHotKeyEvent, GlobalHotKeyManager, HotKeyState};
use gpui::prelude::*;
use gpui::*;

use crate::annotation::Annotation;
use crate::capture::{self, Shot};
use crate::clipboard::ClipboardHandle;
use crate::config::Config;
use crate::store::{NewEntry, Store};

pub use editor::Editor;
pub use ocr_view::open_ocr;
pub use pin::open_pin;

pub struct AppState {
    pub config: Config,
    pub config_path: PathBuf,
    pub store: Store,
    pub clip: ClipboardHandle,
    pub font: Option<Arc<FontVec>>,
    pub overlays: Vec<AnyWindowHandle>,
    pub capturing: bool,
    pub notice: String,
}

impl Global for AppState {}

pub fn run(cx: &mut App, state: AppState) {
    cx.set_global(state);
    let bounds = Bounds::centered(None, size(px(760.), px(640.)), cx);
    let main = cx
        .open_window(
            WindowOptions {
                window_bounds: Some(WindowBounds::Windowed(bounds)),
                titlebar: Some(TitlebarOptions {
                    title: Some("DreamScreenshot".into()),
                    ..Default::default()
                }),
                ..Default::default()
            },
            |window, cx| cx.new(|cx| history::History::new(window, cx)),
        )
        .expect("could not open the main window");
    let main_id = main.window_id();
    cx.on_window_closed(move |cx, id| {
        cx.global_mut::<AppState>().overlays.retain(|h| h.window_id() != id);
        if id == main_id {
            cx.quit();
        }
    })
    .detach();
    register_hotkeys(cx);
    cx.activate(true);
}

pub fn notify_user(message: String, cx: &mut App) {
    eprintln!("{message}");
    let state = cx.global_mut::<AppState>();
    state.notice = message;
    state.clip.touch();
}

/// Records something the app produced, unless monitoring is paused.
pub fn remember(entry: anyhow::Result<NewEntry>, cx: &mut App) {
    let state = cx.global::<AppState>();
    if state.clip.shared.paused.load(SeqCst) {
        return;
    }
    match entry.and_then(|e| state.store.add(e, state.config.max_history)) {
        Ok(()) => state.clip.touch(),
        Err(e) => notify_user(format!("Could not save history: {e}"), cx),
    }
}

fn register_hotkeys(cx: &mut App) {
    let manager = match GlobalHotKeyManager::new() {
        Ok(m) => m,
        Err(e) => return notify_user(format!("Global hotkeys unavailable: {e}"), cx),
    };
    let config = &cx.global::<AppState>().config;
    let keys = [config.capture_hotkey.clone(), config.pin_hotkey.clone()];
    let mut ids = [None, None];
    for (slot, key) in ids.iter_mut().zip(keys) {
        match key.parse::<HotKey>() {
            Ok(hotkey) if manager.register(hotkey).is_ok() => *slot = Some(hotkey.id()),
            _ => notify_user(format!("Could not register hotkey {key}"), cx),
        }
    }
    cx.spawn(async move |cx| {
        let _manager = manager; // dropping it would unregister the keys
        loop {
            cx.background_executor().timer(Duration::from_millis(50)).await;
            while let Ok(event) = GlobalHotKeyEvent::receiver().try_recv() {
                if event.state != HotKeyState::Pressed {
                    continue;
                }
                let id = Some(event.id);
                let _ = cx.update(|cx| {
                    if id == ids[0] {
                        start_capture(cx);
                    } else if id == ids[1] {
                        pin_clipboard(cx);
                    }
                });
            }
        }
    })
    .detach();
}

pub fn start_capture(cx: &mut App) {
    let state = cx.global_mut::<AppState>();
    if state.capturing || !state.overlays.is_empty() {
        return;
    }
    state.capturing = true;
    cx.spawn(async move |cx| {
        // Give a minimizing window time to leave the screen.
        cx.background_executor().timer(Duration::from_millis(250)).await;
        let shots = cx
            .background_executor()
            .spawn(async { capture::capture_all() })
            .await;
        let _ = cx.update(|cx| {
            cx.global_mut::<AppState>().capturing = false;
            match shots {
                Ok(shots) => open_overlays(shots, cx),
                Err(e) => notify_user(format!("Screen capture failed: {e}"), cx),
            }
        });
    })
    .detach();
}

/// One frozen-screen window per monitor. If GPUI and the capture library
/// disagree on the monitor count, show one stitched desktop instead.
fn open_overlays(shots: Vec<Shot>, cx: &mut App) {
    let mut displays: Vec<(DisplayId, Bounds<Pixels>)> =
        cx.displays().iter().map(|d| (d.id(), d.bounds())).collect();
    displays.sort_by_key(|(_, b)| (f32::from(b.origin.x) as i32, f32::from(b.origin.y) as i32));
    if displays.len() == shots.len() {
        for ((id, bounds), shot) in displays.into_iter().zip(shots) {
            open_overlay(shot.image, id, bounds, cx);
        }
    } else if let Some(display) = cx.primary_display() {
        open_overlay(capture::stitch(&shots), display.id(), display.bounds(), cx);
    }
    cx.activate(true);
}

fn open_overlay(image: ::image::RgbaImage, id: DisplayId, bounds: Bounds<Pixels>, cx: &mut App) {
    let options = WindowOptions {
        window_bounds: Some(if cfg!(target_os = "macos") {
            WindowBounds::Windowed(bounds)
        } else {
            WindowBounds::Fullscreen(bounds)
        }),
        display_id: Some(id),
        titlebar: None,
        kind: WindowKind::PopUp,
        ..Default::default()
    };
    let opened = cx.open_window(options, |window, cx| {
        cx.new(|cx| Editor::new(image, Vec::new(), true, window, cx))
    });
    match opened {
        Ok(handle) => cx.global_mut::<AppState>().overlays.push(handle.into()),
        Err(e) => notify_user(format!("Could not open capture window: {e}"), cx),
    }
}

pub fn close_overlays(window: &mut Window, cx: &mut App) {
    let me = window.window_handle();
    for other in std::mem::take(&mut cx.global_mut::<AppState>().overlays) {
        if other != me {
            let _ = other.update(cx, |_, window, _| window.remove_window());
        }
    }
    window.remove_window();
}

/// A normal window for annotating an existing image.
pub fn open_editor(image: ::image::RgbaImage, items: Vec<Annotation>, cx: &mut App) {
    let w = (image.width() as f32).clamp(720., 1200.);
    let h = (image.height() as f32 + 100.).clamp(420., 800.);
    let options = WindowOptions {
        window_bounds: Some(WindowBounds::Windowed(Bounds::centered(None, size(px(w), px(h)), cx))),
        ..Default::default()
    };
    if let Err(e) = cx.open_window(options, |window, cx| {
        cx.new(|cx| Editor::new(image, items, false, window, cx))
    }) {
        notify_user(format!("Could not open editor: {e}"), cx);
    }
}

pub fn pin_clipboard(cx: &mut App) {
    let clip = cx.global::<AppState>().clip.clone();
    cx.spawn(async move |cx| {
        let image = cx.background_executor().spawn(async move { clip.image() }).await;
        let _ = cx.update(|cx| match image {
            Some(image) => {
                let dims = size(px(image.width() as f32), px(image.height() as f32));
                open_pin(image, Bounds::centered(None, dims, cx), cx);
            }
            None => notify_user("The clipboard has no image to pin".into(), cx),
        });
    })
    .detach();
}

/// GPUI textures are BGRA.
pub fn render_image(image: &::image::RgbaImage) -> Arc<RenderImage> {
    let mut bgra = image.clone();
    for pixel in bgra.pixels_mut() {
        pixel.0.swap(0, 2);
    }
    Arc::new(RenderImage::new(vec![::image::Frame::new(bgra)]))
}

pub fn button(id: impl Into<ElementId>, label: impl Into<SharedString>, active: bool) -> Stateful<Div> {
    let label: SharedString = label.into();
    div()
        .id(id)
        .px_2()
        .py_1()
        .rounded_md()
        .text_sm()
        .cursor_pointer()
        .bg(rgb(if active { 0x2563eb } else { 0x313244 }))
        .hover(|s| s.bg(rgb(0x45475a)))
        .child(label)
}
