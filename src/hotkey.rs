//! Global screenshot hotkey (Ctrl+Shift+S) backed by the Win32 message queue.
use anyhow::{anyhow, Result};
use eframe::egui::Context;
use std::{
    ptr::null_mut,
    sync::mpsc::{self, Receiver, TryRecvError},
    thread::{self, JoinHandle},
    time::Duration,
};
use windows_sys::Win32::{
    Foundation::GetLastError,
    System::Threading::GetCurrentThreadId,
    UI::{
        Input::KeyboardAndMouse::{MOD_CONTROL, MOD_SHIFT, VK_S},
        WindowsAndMessaging::{
            GetMessageW, PostThreadMessageW, RegisterHotKey, UnregisterHotKey,
            MSG, WM_HOTKEY, WM_QUIT,
        },
    },
};

const HOTKEY_ID: i32 = 0x4453;

pub struct GlobalHotkey {
    thread_id: u32,
    events: Receiver<()>,
    worker: Option<JoinHandle<()>>,
}

impl GlobalHotkey {
    pub fn start(ctx: Context) -> Result<Self> {
        let (ready_tx, ready_rx) = mpsc::sync_channel::<std::result::Result<u32, u32>>(1);
        let (event_tx, events) = mpsc::channel();
        let worker = thread::Builder::new()
            .name("dream-screenshot-hotkey".into())
            .spawn(move || unsafe {
                let thread_id = GetCurrentThreadId();
                if RegisterHotKey(null_mut(), HOTKEY_ID, MOD_CONTROL | MOD_SHIFT, VK_S as u32) == 0 {
                    let _ = ready_tx.send(Err(GetLastError()));
                    return;
                }
                let _ = ready_tx.send(Ok(thread_id));
                let mut message: MSG = std::mem::zeroed();
                loop {
                    let result = GetMessageW(&mut message, null_mut(), 0, 0);
                    if result <= 0 { break; }
                    if message.message == WM_HOTKEY {
                        let _ = event_tx.send(());
                        ctx.request_repaint();
                    }
                }
                UnregisterHotKey(null_mut(), HOTKEY_ID);
            })?;

        let thread_id = match ready_rx.recv_timeout(Duration::from_secs(3)) {
            Ok(Ok(id)) => id,
            Ok(Err(code)) => {
                let _ = worker.join();
                return Err(anyhow!("RegisterHotKey failed with Win32 error {code}"));
            }
            Err(error) => {
                let _ = worker.join();
                return Err(anyhow!("Global hotkey thread did not initialize: {error}"));
            }
        };

        Ok(Self { thread_id, events, worker: Some(worker) })
    }

    pub fn poll(&self) -> bool {
        match self.events.try_recv() {
            Ok(()) => true,
            Err(TryRecvError::Empty | TryRecvError::Disconnected) => false,
        }
    }
}

impl Drop for GlobalHotkey {
    fn drop(&mut self) {
        unsafe { PostThreadMessageW(self.thread_id, WM_QUIT, 0, 0); }
        if let Some(worker) = self.worker.take() {
            let _ = worker.join();
        }
    }
}
