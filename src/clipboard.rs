//! One thread owns the system clipboard: it serves writes and watches for
//! changes. (On Linux the owner must stay alive for copied data to persist.)

use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::mpsc::{self, RecvTimeoutError, Sender};
use std::sync::{Arc, Mutex, MutexGuard};
use std::time::Duration;

use anyhow::Result;
use arboard::{Clipboard, ImageData};
use image::RgbaImage;
use sha2::{Digest, Sha256};

use crate::imaging;
use crate::privacy::sensitive_reason;
use crate::store::{Kind, NewItem, Store};

const MAX_TEXT: usize = 1 << 20;

pub enum Snapshot {
    Files(Vec<PathBuf>),
    Text { text: String, html: Option<String> },
    Image(RgbaImage),
}

pub enum Command {
    Write(Snapshot),
    Read(Sender<Option<Snapshot>>),
}

pub type SharedStore = Arc<Mutex<Store>>;

pub fn lock(store: &SharedStore) -> MutexGuard<'_, Store> {
    store.lock().unwrap_or_else(|e| e.into_inner())
}

#[derive(Clone)]
pub struct ClipHandle {
    sender: Sender<Command>,
    pub paused: Arc<AtomicBool>,
    /// Bumped whenever the history changes, so the UI knows to reload.
    pub version: Arc<AtomicU64>,
}

impl ClipHandle {
    pub fn send(&self, command: Command) {
        if self.sender.send(command).is_err() {
            log::error!("clipboard service is not running");
        }
    }

    pub fn changed(&self) {
        self.version.fetch_add(1, Ordering::SeqCst);
    }

    pub fn is_paused(&self) -> bool {
        self.paused.load(Ordering::SeqCst)
    }
}

pub fn start(store: SharedStore) -> ClipHandle {
    let (sender, receiver) = mpsc::channel();
    let paused = lock(&store).setting("paused").as_deref() == Some("true");
    let handle = ClipHandle {
        sender,
        paused: Arc::new(AtomicBool::new(paused)),
        version: Arc::default(),
    };
    let service = handle.clone();
    std::thread::spawn(move || {
        let mut clipboard = match Clipboard::new() {
            Ok(c) => c,
            Err(error) => return log::error!("clipboard unavailable: {error}"),
        };
        let mut last: Option<String> = None;
        let mut last_token = None;
        // "Priming" remembers the current content without storing it, so that
        // nothing copied before launch or during a pause is ever recorded.
        let mut prime = true;
        loop {
            match receiver.recv_timeout(Duration::from_millis(500)) {
                Ok(Command::Write(snapshot)) => {
                    if let Err(error) = write(&mut clipboard, snapshot) {
                        log::error!("clipboard write failed: {error}");
                    }
                    prime = true;
                    continue;
                }
                Ok(Command::Read(reply)) => {
                    let _ = reply.send(read(&mut clipboard));
                    continue;
                }
                Err(RecvTimeoutError::Disconnected) => break,
                Err(RecvTimeoutError::Timeout) => {}
            }
            if service.is_paused() {
                prime = true;
                continue;
            }
            let token = platform::change_token();
            if !prime && token.is_some() && token == last_token {
                continue;
            }
            last_token = token;
            // Check the password-manager marker before reading any content.
            if platform::is_concealed() {
                prime = false;
                continue;
            }
            let snapshot = read(&mut clipboard);
            let signature = snapshot.as_ref().map(signature);
            if prime || signature == last {
                prime = false;
                last = signature;
                continue;
            }
            last = signature;
            if let Some(snapshot) = snapshot {
                match record(&store, snapshot) {
                    Ok(true) => service.changed(),
                    Ok(false) => {}
                    Err(error) => log::error!("could not record clipboard: {error}"),
                }
            }
        }
    });
    handle
}

fn read(clipboard: &mut Clipboard) -> Option<Snapshot> {
    if let Ok(files) = clipboard.get().file_list()
        && !files.is_empty()
    {
        return Some(Snapshot::Files(files));
    }
    if let Ok(text) = clipboard.get_text()
        && !text.is_empty()
    {
        let html = clipboard.get().html().ok();
        return Some(Snapshot::Text { text, html });
    }
    let data = clipboard.get_image().ok()?;
    RgbaImage::from_raw(data.width as u32, data.height as u32, data.bytes.into_owned()).map(Snapshot::Image)
}

fn write(clipboard: &mut Clipboard, snapshot: Snapshot) -> Result<()> {
    match snapshot {
        Snapshot::Files(files) => clipboard.set().file_list(&files)?,
        Snapshot::Text { text, html: Some(html) } => clipboard.set().html(html, Some(text))?,
        Snapshot::Text { text, html: None } => clipboard.set_text(text)?,
        Snapshot::Image(img) => clipboard.set_image(ImageData {
            width: img.width() as usize,
            height: img.height() as usize,
            bytes: img.into_raw().into(),
        })?,
    }
    Ok(())
}

fn signature(snapshot: &Snapshot) -> String {
    let mut hasher = Sha256::new();
    match snapshot {
        Snapshot::Files(files) => {
            for f in files {
                hasher.update(f.as_os_str().as_encoded_bytes());
                hasher.update([0]);
            }
        }
        Snapshot::Text { text, .. } => hasher.update(text),
        Snapshot::Image(img) => {
            hasher.update(img.width().to_le_bytes());
            hasher.update(img.as_raw());
        }
    }
    hasher.finalize().iter().map(|b| format!("{b:02x}")).collect()
}

/// Store a snapshot unless a privacy rule rejects it.
pub fn record(store: &SharedStore, snapshot: Snapshot) -> Result<bool> {
    let exclusions = lock(store).exclusions();
    let item = match snapshot {
        Snapshot::Text { text, html } => {
            if text.trim().is_empty() || text.len() > MAX_TEXT {
                return Ok(false);
            }
            if let Some(reason) = sensitive_reason(&text, &exclusions) {
                log::info!("skipped clipboard text: {reason}");
                return Ok(false);
            }
            let html = html.filter(|h| h.len() <= MAX_TEXT && sensitive_reason(h, &exclusions).is_none());
            NewItem { text, html, ..NewItem::new(Kind::Text) }
        }
        Snapshot::Files(files) => {
            let names: Vec<String> = files.iter().map(|f| f.display().to_string()).collect();
            let text = names.join("\n");
            if sensitive_reason(&text, &exclusions) == Some("exclusion rule") {
                return Ok(false);
            }
            let mut item = NewItem { text, ..NewItem::new(Kind::Files) };
            item.meta.files = files;
            item
        }
        Snapshot::Image(img) => {
            let mut item = NewItem::new(Kind::Image);
            item.meta.width = img.width();
            item.meta.height = img.height();
            item.thumb = Some(imaging::thumbnail(&img)?);
            item.blob = Some(imaging::encode_png(&img)?);
            item
        }
    };
    lock(store).add(item)?;
    Ok(true)
}

#[cfg(target_os = "windows")]
mod platform {
    pub fn change_token() -> Option<u64> {
        clipboard_win::raw::seq_num().map(|n| n.get() as u64)
    }

    pub fn is_concealed() -> bool {
        clipboard_win::register_format("ExcludeClipboardContentFromMonitorProcessing")
            .is_some_and(|format| clipboard_win::raw::is_format_avail(format.get()))
    }
}

#[cfg(target_os = "macos")]
mod platform {
    use objc2_app_kit::NSPasteboard;

    pub fn change_token() -> Option<u64> {
        Some(NSPasteboard::generalPasteboard().changeCount() as u64)
    }

    pub fn is_concealed() -> bool {
        NSPasteboard::generalPasteboard().types().is_some_and(|types| {
            types.iter().any(|t| {
                let name = t.to_string();
                name == "org.nspasteboard.ConcealedType" || name == "org.nspasteboard.TransientType"
            })
        })
    }
}

#[cfg(not(any(target_os = "windows", target_os = "macos")))]
mod platform {
    pub fn change_token() -> Option<u64> {
        None
    }

    /// Best effort: needs `wl-paste` or `xclip` to list clipboard types.
    pub fn is_concealed() -> bool {
        let (program, args): (&str, &[&str]) = if std::env::var_os("WAYLAND_DISPLAY").is_some() {
            ("wl-paste", &["--list-types"])
        } else {
            ("xclip", &["-selection", "clipboard", "-t", "TARGETS", "-o"])
        };
        std::process::Command::new(program)
            .args(args)
            .output()
            .is_ok_and(|o| String::from_utf8_lossy(&o.stdout).contains("x-kde-passwordManagerHint"))
    }
}
