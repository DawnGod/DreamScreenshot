//! One thread owns the system clipboard: it serves writes and records changes.
//! Keeping a single long-lived handle also keeps copied data alive on Linux.

use std::borrow::Cow;
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering::SeqCst};
use std::sync::{mpsc, Arc};
use std::time::Duration;

use arboard::{Clipboard, ImageData};
use image::RgbaImage;

use crate::privacy::Filter;
use crate::store::{hash, NewEntry, Store};

const MAX_TEXT: usize = 2 * 1024 * 1024;
const MAX_IMAGE: usize = 100 * 1024 * 1024;

pub enum Content {
    Text(String),
    /// HTML plus its plain-text alternative.
    Html(String, String),
    Image(RgbaImage),
    Files(Vec<PathBuf>),
}

#[derive(Default)]
pub struct Shared {
    pub paused: AtomicBool,
    pub skip_sensitive: AtomicBool,
    /// Bumped whenever history or notices change.
    pub revision: AtomicU64,
}

enum Cmd {
    Set(Content),
    GetImage(mpsc::Sender<Option<RgbaImage>>),
}

#[derive(Clone)]
pub struct ClipboardHandle {
    tx: mpsc::Sender<Cmd>,
    pub shared: Arc<Shared>,
}

impl ClipboardHandle {
    pub fn set(&self, content: Content) {
        let _ = self.tx.send(Cmd::Set(content));
    }

    pub fn image(&self) -> Option<RgbaImage> {
        let (tx, rx) = mpsc::channel();
        self.tx.send(Cmd::GetImage(tx)).ok()?;
        rx.recv_timeout(Duration::from_secs(2)).ok()?
    }

    pub fn touch(&self) {
        self.shared.revision.fetch_add(1, SeqCst);
    }
}

pub fn start(db: PathBuf, filter: Filter, max: usize, shared: Arc<Shared>) -> ClipboardHandle {
    let (tx, rx) = mpsc::channel();
    let handle = ClipboardHandle { tx, shared: shared.clone() };
    std::thread::spawn(move || {
        let (mut clip, store) = match (Clipboard::new(), Store::open(&db)) {
            (Ok(c), Ok(s)) => (c, s),
            (c, s) => {
                eprintln!("clipboard history disabled: {:?} {:?}", c.err(), s.err());
                return;
            }
        };
        let mut last_token = None;
        let mut last_hash = String::new();
        // The first read after start or resume is remembered but never stored.
        let mut baseline = true;
        loop {
            match rx.recv_timeout(Duration::from_millis(500)) {
                Ok(Cmd::Set(content)) => {
                    if let Err(e) = write(&mut clip, content) {
                        eprintln!("clipboard write failed: {e}");
                    }
                    // Our own writes are recorded by the caller, not here.
                    if let Some(content) = read(&mut clip) {
                        last_hash = fingerprint(&content);
                    }
                    last_token = platform::change_token();
                }
                Ok(Cmd::GetImage(reply)) => {
                    let _ = reply.send(read_image(&mut clip));
                }
                Err(mpsc::RecvTimeoutError::Timeout) => {}
                Err(mpsc::RecvTimeoutError::Disconnected) => break,
            }
            if shared.paused.load(SeqCst) {
                baseline = true;
                last_token = None;
                continue;
            }
            let token = platform::change_token();
            if token.is_some() && token == last_token {
                continue;
            }
            let content = read(&mut clip);
            let first = std::mem::replace(&mut baseline, false);
            let Some(content) = content else { continue };
            last_token = token;
            // Compare before encoding: PNG conversion is too costly to repeat every poll.
            let print = fingerprint(&content);
            if print == last_hash {
                continue;
            }
            last_hash = print;
            if first || platform::marked_private() {
                continue;
            }
            let secret = match &content {
                Content::Text(t) | Content::Html(_, t) => filter.is_sensitive(t),
                _ => false,
            };
            if secret && shared.skip_sensitive.load(SeqCst) {
                continue;
            }
            let Some(entry) = to_entry(content) else { continue };
            match store.add(entry, max) {
                Ok(()) => {
                    shared.revision.fetch_add(1, SeqCst);
                }
                Err(e) => eprintln!("could not save clipboard entry: {e}"),
            }
        }
    });
    handle
}

fn fingerprint(content: &Content) -> String {
    match content {
        Content::Text(t) => hash(&[b"text", t.as_bytes()]),
        Content::Html(h, t) => hash(&[b"html", t.as_bytes(), h.as_bytes()]),
        Content::Image(i) => hash(&[&i.width().to_le_bytes(), &i.height().to_le_bytes(), i.as_raw()]),
        Content::Files(files) => {
            let joined: Vec<_> = files.iter().map(|p| p.to_string_lossy()).collect();
            hash(&[b"files", joined.join("\n").as_bytes()])
        }
    }
}

fn read_image(clip: &mut Clipboard) -> Option<RgbaImage> {
    let img = clip.get_image().ok()?;
    if img.bytes.len() > MAX_IMAGE {
        return None;
    }
    RgbaImage::from_raw(img.width as u32, img.height as u32, img.bytes.into_owned())
}

fn read(clip: &mut Clipboard) -> Option<Content> {
    if let Ok(files) = clip.get().file_list() {
        if !files.is_empty() {
            return Some(Content::Files(files));
        }
    }
    if let Ok(text) = clip.get_text() {
        if !text.is_empty() {
            if text.len() > MAX_TEXT {
                return None;
            }
            return Some(match clip.get().html() {
                Ok(html) if !html.is_empty() && html.len() <= MAX_TEXT => Content::Html(html, text),
                _ => Content::Text(text),
            });
        }
    }
    read_image(clip).map(Content::Image)
}

fn write(clip: &mut Clipboard, content: Content) -> Result<(), arboard::Error> {
    match content {
        Content::Text(text) => clip.set_text(text),
        Content::Html(html, text) => clip.set_html(html, Some(text)),
        Content::Image(img) => clip.set_image(ImageData {
            width: img.width() as usize,
            height: img.height() as usize,
            bytes: Cow::Owned(img.into_raw()),
        }),
        Content::Files(files) => clip.set().file_list(&files),
    }
}

fn to_entry(content: Content) -> Option<NewEntry> {
    match content {
        Content::Text(t) => Some(NewEntry::text("text", t, None)),
        Content::Html(h, t) => Some(NewEntry::text("html", t, Some(h))),
        Content::Image(img) => NewEntry::image(&img).ok(),
        Content::Files(files) => Some(NewEntry::files(
            files.iter().map(|p| p.to_string_lossy().into_owned()).collect(),
        )),
    }
}

/// Change counters and the "do not record" markers set by password managers.
#[cfg(windows)]
mod platform {
    use clipboard_win::raw;

    pub fn change_token() -> Option<i64> {
        raw::seq_num().map(|n| n.get() as i64)
    }

    pub fn marked_private() -> bool {
        ["ExcludeClipboardContentFromMonitorProcessing", "Clipboard Viewer Ignore"]
            .iter()
            .any(|name| raw::register_format(name).is_some_and(|f| raw::is_format_avail(f.get())))
    }
}

#[cfg(target_os = "macos")]
#[allow(unused_unsafe)]
mod platform {
    use objc2_app_kit::NSPasteboard;

    pub fn change_token() -> Option<i64> {
        let board = unsafe { NSPasteboard::generalPasteboard() };
        Some(unsafe { board.changeCount() } as i64)
    }

    pub fn marked_private() -> bool {
        let board = unsafe { NSPasteboard::generalPasteboard() };
        let Some(types) = (unsafe { board.types() }) else {
            return false;
        };
        let found = types.iter().any(|t| {
            let t = t.to_string();
            t == "org.nspasteboard.ConcealedType" || t == "org.nspasteboard.TransientType"
        });
        found
    }
}

#[cfg(not(any(windows, target_os = "macos")))]
mod platform {
    use std::process::Command;

    pub fn change_token() -> Option<i64> {
        None
    }

    /// Needs `wl-paste` or `xclip`; without them only the text filter applies.
    pub fn marked_private() -> bool {
        let (program, args): (&str, &[&str]) = if std::env::var_os("WAYLAND_DISPLAY").is_some() {
            ("wl-paste", &["--list-types"])
        } else {
            ("xclip", &["-selection", "clipboard", "-o", "-t", "TARGETS"])
        };
        Command::new(program)
            .args(args)
            .output()
            .is_ok_and(|o| String::from_utf8_lossy(&o.stdout).contains("x-kde-passwordManagerHint"))
    }
}
