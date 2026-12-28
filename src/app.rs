//! Application state, window management and global hotkeys.

use std::path::PathBuf;
use std::sync::{Arc, Mutex};
use std::time::Duration;

use global_hotkey::hotkey::{Code, HotKey, Modifiers};
use global_hotkey::{GlobalHotKeyEvent, GlobalHotKeyManager, HotKeyState};
use gpui::{
    App, Bounds, DisplayId, EntityId, Global, Pixels, Point, Render, TitlebarOptions, Window,
    WindowBounds, WindowHandle, WindowKind, WindowOptions, point, prelude::*, px, size,
};
use image::RgbaImage;

use crate::annotation::{Annotation, flatten};
use crate::capture::{Shot, capture_all};
use crate::clipboard::{self, ClipHandle, Command, SharedStore, Snapshot, lock};
use crate::i18n::{self, tr};
use crate::imaging;
use crate::store::{Kind, NewItem, Store};
use crate::ui::capture::{CaptureView, TOOLBAR};
use crate::ui::history::HistoryView;
use crate::ui::pin::{PinContent, PinView};
use crate::ui::results::OcrView;
use crate::ui::toast;

pub struct AppState {
    pub store: SharedStore,
    pub clip: ClipHandle,
    /// Shortcuts that could not be registered, shown in the main window.
    pub hotkey_errors: Vec<&'static str>,
    overlays: Vec<WindowHandle<CaptureView>>,
    capturing: bool,
    history: Option<WindowHandle<HistoryView>>,
}

impl Global for AppState {}

/// A spot on screen, in the terms a new window is given.
#[derive(Clone, Copy)]
pub struct Placement {
    pub origin: Point<Pixels>,
    pub display: Option<DisplayId>,
}

pub fn run() {
    gpui_platform::application().run(|cx: &mut App| {
        let database = dirs::data_dir()
            .unwrap_or_else(|| PathBuf::from("."))
            .join("DreamScreenshot")
            .join("history.db");
        let store = match Store::open(&database) {
            Ok(store) => Arc::new(Mutex::new(store)),
            Err(error) => {
                log::error!("cannot open {}: {error}", database.display());
                cx.quit();
                return;
            }
        };
        i18n::init(lock(&store).setting("language").as_deref());
        let clip = clipboard::start(store.clone());
        cx.set_global(AppState {
            store,
            clip,
            hotkey_errors: Vec::new(),
            overlays: Vec::new(),
            capturing: false,
            history: None,
        });
        cx.on_window_closed(|cx, _| {
            if cx.windows().is_empty() {
                cx.quit();
            }
        })
        .detach();
        register_hotkeys(cx);
        show_history(cx);
        cx.activate(true);
    });
}

fn register_hotkeys(cx: &mut App) {
    let manager = match GlobalHotKeyManager::new() {
        Ok(manager) => manager,
        Err(error) => {
            log::warn!("global hotkeys unavailable: {error}");
            cx.global_mut::<AppState>().hotkey_errors = vec!["F1", "F3", "Ctrl+Shift+H"];
            return;
        }
    };
    let capture = HotKey::new(None, Code::F1);
    let pin = HotKey::new(None, Code::F3);
    let history = HotKey::new(Some(Modifiers::CONTROL | Modifiers::SHIFT), Code::KeyH);
    for (key, name) in [(capture, "F1"), (pin, "F3"), (history, "Ctrl+Shift+H")] {
        if let Err(error) = manager.register(key) {
            log::warn!("could not register {name}: {error}");
            cx.global_mut::<AppState>().hotkey_errors.push(name);
        }
    }
    cx.spawn(async move |cx| {
        let _manager = manager; // dropping it would unregister the keys
        loop {
            cx.background_executor().timer(Duration::from_millis(60)).await;
            while let Ok(event) = GlobalHotKeyEvent::receiver().try_recv() {
                if event.state != HotKeyState::Pressed {
                    continue;
                }
                cx.update(|cx| {
                    if event.id == capture.id() {
                        start_capture(Duration::ZERO, cx);
                    } else if event.id == pin.id() {
                        if !pin_selection(cx) {
                            pin_clipboard(cx);
                        }
                    } else if event.id == history.id() {
                        show_history(cx);
                    }
                });
            }
        }
    })
    .detach();
}

/// Open a window, then hand its handle to `then`.
pub(crate) fn open<V: Render + 'static>(
    cx: &mut App,
    options: WindowOptions,
    build: impl FnOnce(&mut Window, &mut App) -> gpui::Entity<V> + 'static,
    then: impl FnOnce(WindowHandle<V>, &mut App) + 'static,
) {
    let opening = cx.open_window(options, build);
    cx.spawn(async move |cx| {
        let handle = opening.await?;
        cx.update(|cx| then(handle, cx));
        anyhow::Ok(())
    })
    .detach_and_log_err(cx);
}

fn titled(title: &'static str, width: f32, height: f32, cx: &mut App) -> WindowOptions {
    let bounds = Bounds::centered(None, size(px(width), px(height)), cx);
    WindowOptions {
        window_bounds: Some(WindowBounds::Windowed(bounds)),
        titlebar: Some(TitlebarOptions { title: Some(title.into()), ..Default::default() }),
        ..Default::default()
    }
}

pub fn show_history(cx: &mut App) {
    open_history(false, cx);
}

/// The main window with its settings panel open.
pub fn show_settings(cx: &mut App) {
    open_history(true, cx);
}

fn open_history(settings: bool, cx: &mut App) {
    if let Some(handle) = cx.global::<AppState>().history
        && handle
            .update(cx, |view, window, cx| {
                view.activate(window, cx);
                if settings {
                    view.open_settings(cx);
                }
            })
            .is_ok()
    {
        return;
    }
    let options = titled("DreamScreenshot", 760.0, 640.0, cx);
    open(
        cx,
        options,
        |window, cx| cx.new(|cx| HistoryView::new(window, cx)),
        move |handle, cx| {
            cx.global_mut::<AppState>().history = Some(handle);
            if settings {
                let _ = handle.update(cx, |view, _, cx| view.open_settings(cx));
            }
        },
    );
}

/// Freeze every monitor, then cover each with a selection overlay.
pub fn start_capture(delay: Duration, cx: &mut App) {
    let state = cx.global_mut::<AppState>();
    if state.capturing {
        return;
    }
    state.capturing = true;
    cx.spawn(async move |cx| {
        cx.background_executor().timer(delay).await;
        let shots = cx.background_executor().spawn(async { capture_all() }).await;
        cx.update(|cx| match shots {
            Ok(shots) => open_overlays(shots, cx),
            Err(error) => {
                log::error!("screen capture failed: {error}");
                cx.global_mut::<AppState>().capturing = false;
                show_history(cx);
                let message = format!("{}: {error}", tr("Screen capture failed", "截图失败"));
                toast::show(message, None, cx);
            }
        });
    })
    .detach();
}

fn open_overlays(shots: Vec<Shot>, cx: &mut App) {
    let displays = cx.displays();
    for (index, shot) in shots.into_iter().enumerate() {
        // Capture APIs report logical or physical origins depending on the OS.
        let near = |bounds: Bounds<Pixels>, scale: f32| {
            (f32::from(bounds.origin.x) - shot.x as f32 / scale).abs() < 2.0
                && (f32::from(bounds.origin.y) - shot.y as f32 / scale).abs() < 2.0
        };
        let display = displays
            .iter()
            .find(|d| near(d.bounds(), 1.0))
            .or_else(|| displays.iter().find(|d| near(d.bounds(), shot.scale)))
            .or_else(|| displays.get(index));
        let bounds = display.map(|d| d.bounds()).unwrap_or_else(|| Bounds {
            origin: point(px(shot.x as f32), px(shot.y as f32)),
            size: size(
                px(shot.image.width() as f32 / shot.scale),
                px(shot.image.height() as f32 / shot.scale),
            ),
        });
        let display_id = display.map(|d| d.id());
        let place = Placement { origin: bounds.origin, display: display_id };
        let options = WindowOptions {
            window_bounds: Some(if cfg!(target_os = "linux") {
                WindowBounds::Fullscreen(bounds)
            } else {
                WindowBounds::Windowed(bounds)
            }),
            display_id,
            titlebar: None,
            kind: WindowKind::PopUp,
            focus: true,
            is_movable: false,
            is_resizable: false,
            ..Default::default()
        };
        open(
            cx,
            options,
            move |window, cx| {
                let view = cx.new(|cx| CaptureView::new(shot.image, Vec::new(), Some(place), cx));
                let focus = view.read(cx).focus.clone();
                window.focus(&focus, cx);
                view
            },
            |handle, cx| cx.global_mut::<AppState>().overlays.push(handle),
        );
    }
    cx.activate(true);
}

pub fn close_overlays(cx: &mut App) {
    let state = cx.global_mut::<AppState>();
    state.capturing = false;
    for handle in std::mem::take(&mut state.overlays) {
        let _ = handle.update(cx, |_, window, _| window.remove_window());
    }
}

/// Only one monitor holds the selection: drop it everywhere except `owner`.
pub fn claim_selection(owner: EntityId, cx: &mut App) {
    for handle in cx.global::<AppState>().overlays.clone() {
        let _ = handle.update(cx, |view, window, cx| {
            if cx.entity_id() != owner {
                view.deselect(window, cx);
            }
        });
    }
}

/// F3 during a capture floats the selection. False when not capturing.
fn pin_selection(cx: &mut App) -> bool {
    let state = cx.global::<AppState>();
    if !state.capturing {
        return false;
    }
    for handle in state.overlays.clone() {
        if matches!(handle.update(cx, |view, window, cx| view.pin(window, cx)), Ok(true)) {
            break;
        }
    }
    true
}

/// Re-open a stored or dropped image for annotation.
pub fn open_editor(image: RgbaImage, annotations: Vec<Annotation>, cx: &mut App) {
    let width = (image.width() as f32).clamp(640.0, 1200.0);
    let height = (image.height() as f32 + TOOLBAR).clamp(360.0, 800.0);
    let options = WindowOptions {
        // Any smaller and the toolbar would not fit.
        window_min_size: Some(size(px(640.0), px(360.0))),
        ..titled(tr("Annotate", "标注"), width, height, cx)
    };
    open(
        cx,
        options,
        move |window, cx| {
            let view = cx.new(|cx| CaptureView::new(image, annotations, None, cx));
            let focus = view.read(cx).focus.clone();
            window.focus(&focus, cx);
            view
        },
        |_, _| {},
    );
}

/// Float an image or text above other windows: at `at` if given, else centred.
pub fn open_pin(content: PinContent, scale: f32, at: Option<Placement>, cx: &mut App) {
    let (width, height) = match &content {
        PinContent::Image(img) => (
            (img.width() as f32 / scale).max(40.0),
            (img.height() as f32 / scale).max(40.0),
        ),
        PinContent::Text(_) => (420.0, 260.0),
    };
    // One more pixel all round for the border, so the picture stays 1:1.
    let framed = size(px(width + 2.0), px(height + 2.0));
    let (bounds, display_id) = match at {
        Some(at) => {
            let origin = point(at.origin.x - px(1.0), at.origin.y - px(1.0));
            (Bounds { origin, size: framed }, at.display)
        }
        None => (Bounds::centered(None, framed, cx), None),
    };
    let options = WindowOptions {
        window_bounds: Some(WindowBounds::Windowed(bounds)),
        display_id,
        titlebar: None,
        kind: WindowKind::PopUp,
        focus: true,
        ..Default::default()
    };
    open(
        cx,
        options,
        move |window, cx| {
            let view = cx.new(|cx| PinView::new(content, width, height, cx));
            let focus = view.read(cx).focus.clone();
            window.focus(&focus, cx);
            view
        },
        |_, _| {},
    );
}

/// F3: pin whatever is on the clipboard.
pub fn pin_clipboard(cx: &mut App) {
    let (sender, receiver) = std::sync::mpsc::channel();
    cx.global::<AppState>().clip.send(Command::Read(sender));
    cx.spawn(async move |cx| {
        let snapshot = cx
            .background_executor()
            .spawn(async move { receiver.recv_timeout(Duration::from_secs(2)).ok().flatten() })
            .await;
        let content = match snapshot {
            Some(Snapshot::Image(img)) => PinContent::Image(img),
            Some(Snapshot::Text { text, .. }) => PinContent::Text(text),
            Some(Snapshot::Files(files)) => PinContent::Text(
                files.iter().map(|f| f.display().to_string()).collect::<Vec<_>>().join("\n"),
            ),
            None => {
                cx.update(|cx| {
                    let message = tr("Nothing on the clipboard to float", "剪贴板中没有可贴图的内容");
                    toast::show(message.to_string(), None, cx);
                });
                return;
            }
        };
        cx.update(|cx| open_pin(content, 1.0, None, cx));
    })
    .detach();
}

/// Run OCR on `image`; attach the text to history item `id` if given.
pub fn open_ocr(image: RgbaImage, id: Option<i64>, cx: &mut App) {
    let options = titled(tr("Recognized text", "识别结果"), 620.0, 480.0, cx);
    open(
        cx,
        options,
        move |window, cx| {
            let view = cx.new(|cx| OcrView::new(image, id, cx));
            let focus = view.read(cx).focus.clone();
            window.focus(&focus, cx);
            view
        },
        |_, _| {},
    );
}

/// Save a screenshot to history. The caller passes a base with redactions
/// already baked in, so the hidden pixels are never written to disk.
pub fn record_screenshot(base: &RgbaImage, annotations: Vec<Annotation>, cx: &mut App) -> Option<i64> {
    let state = cx.global::<AppState>();
    if state.clip.is_paused() {
        return None;
    }
    let result = (|| -> anyhow::Result<i64> {
        let mut item = NewItem::new(Kind::Screenshot);
        item.meta.width = base.width();
        item.meta.height = base.height();
        item.thumb = Some(imaging::thumbnail(&flatten(base, &annotations))?);
        item.blob = Some(imaging::encode_png(base)?);
        item.meta.annotations = annotations;
        lock(&state.store).add(item)
    })();
    state.clip.changed();
    result.map_err(|e| log::error!("could not save screenshot: {e}")).ok()
}
