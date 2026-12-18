#[cfg(windows)]
#[link(name = "user32")]
unsafe extern "system" {
    fn GetClipboardSequenceNumber() -> u32;
}

#[cfg(windows)]
fn clipboard_sequence_number() -> Option<u32> {
    let sequence = unsafe { GetClipboardSequenceNumber() };
    (sequence != 0).then_some(sequence)
}

#[cfg(not(windows))]
fn clipboard_sequence_number() -> Option<u32> {
    None
}

use async_channel::{Receiver, unbounded};
use std::{
    sync::{
        Arc,
        atomic::{AtomicBool, Ordering},
    },
    thread,
    time::Duration,
};

use anyhow::{Context, Result};

use crate::{
    clipboard::{ClipboardPayload, ClipboardReader},
    storage::{Store, default_database_path},
};

#[derive(Debug, Clone)]
pub enum ClipboardWatchEvent {
    HistoryChanged,
    Error(String),
}

/// Owns a polling worker for the lifetime of the app. Dropping the watcher
/// requests shutdown; the worker releases its clipboard and SQLite handles.
pub struct ClipboardWatcher {
    stop: Arc<AtomicBool>,
    receiver: Receiver<ClipboardWatchEvent>,
}

impl ClipboardWatcher {
    pub fn start() -> Result<Self> {
        let database_path = default_database_path()?;
        let (sender, receiver) = unbounded();
        let stop = Arc::new(AtomicBool::new(false));
        let worker_stop = Arc::clone(&stop);

        thread::Builder::new()
            .name("dream-screenshot-clipboard".to_owned())
            .spawn(move || {
                let mut clipboard = match ClipboardReader::new() {
                    Ok(clipboard) => clipboard,
                    Err(error) => {
                        let _ = sender.try_send(ClipboardWatchEvent::Error(format!(
                            "无法启动剪贴板监听：{error:#}"
                        )));
                        return;
                    }
                };
                let store = match Store::open(&database_path) {
                    Ok(store) => store,
                    Err(error) => {
                        let _ = sender.try_send(ClipboardWatchEvent::Error(format!(
                            "无法打开剪贴板历史数据库：{error:#}"
                        )));
                        return;
                    }
                };

                let mut last_error: Option<String> = None;
                let mut last_sequence: Option<u32> = None;
                while !worker_stop.load(Ordering::Acquire) {
                    let sequence = clipboard_sequence_number();
                    let should_read = match (sequence, last_sequence) {
                        (Some(current), Some(previous)) => current != previous,
                        (Some(_), None) | (None, _) => true,
                    };

                    if let Some(current) = sequence {
                        last_sequence = Some(current);
                    }

                    if should_read {
                        match clipboard.read() {
                        Ok(Some(payload)) => {
                            let inserted = match payload {
                                ClipboardPayload::Text { text } => store.insert_text(&text),
                                ClipboardPayload::Image { png, .. } => store.insert_image(&png),
                            };

                            match inserted {
                                Ok(true) => {
                                    last_error = None;
                                    let _ = store.prune_unpinned(100);
                                    if sender.try_send(ClipboardWatchEvent::HistoryChanged).is_err() {
                                        break;
                                    }
                                }
                                Ok(false) => last_error = None,
                                Err(error) => {
                                    let message = format!("保存剪贴板历史失败：{error:#}");
                                    if last_error.as_deref() != Some(&message) {
                                        let _ = sender.try_send(ClipboardWatchEvent::Error(message.clone()));
                                        last_error = Some(message);
                                    }
                                }
                            }
                        }
                        Ok(None) => last_error = None,
                        Err(error) => {
                            let message = format!("读取系统剪贴板失败：{error:#}");
                            if last_error.as_deref() != Some(&message) {
                                let _ = sender.try_send(ClipboardWatchEvent::Error(message.clone()));
                                last_error = Some(message);
                            }
                        }
                        }
                    }

                    // Split the sleep so app shutdown does not wait for a whole polling interval.
                    for _ in 0..10 {
                        if worker_stop.load(Ordering::Acquire) {
                            break;
                        }
                        thread::sleep(Duration::from_millis(100));
                    }
                }
            })
            .context("starting clipboard watcher thread")?;

        Ok(Self { stop, receiver })
    }

    pub fn receiver(&self) -> Receiver<ClipboardWatchEvent> {
        self.receiver.clone()
    }
}

impl Drop for ClipboardWatcher {
    fn drop(&mut self) {
        self.stop.store(true, Ordering::Release);
    }
}
