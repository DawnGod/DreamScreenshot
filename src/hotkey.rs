//! System-wide F1/F3/F4 hotkeys on Windows.
//!
//! F1 captures the virtual desktop, F3 pins the last edited document, and F4
//! toggles click-through for the most recently created pinned window.

use anyhow::Result;
use async_channel::Sender;

#[derive(Debug, Clone, Copy)]
pub enum GlobalHotkey {
    Capture,
    PinLatest,
}

#[cfg(target_os = "windows")]
pub fn start_global_hotkeys(sender: Sender<GlobalHotkey>) -> Result<()> {
    use std::{thread, time::Duration};
    use windows_sys::Win32::UI::{
        Input::KeyboardAndMouse::{VK_F1, VK_F3, VK_F4},
        WindowsAndMessaging::{
            GetMessageW, MOD_NOREPEAT, MSG, RegisterHotKey, UnregisterHotKey, WM_HOTKEY,
        },
    };

    thread::Builder::new()
        .name("dream-screenshot-hotkeys".into())
        .spawn(move || unsafe {
            const HOTKEY_CAPTURE: i32 = 1;
            const HOTKEY_PIN: i32 = 2;
            const HOTKEY_PASSTHROUGH: i32 = 3;

            let f1 = RegisterHotKey(
                core::ptr::null_mut(),
                HOTKEY_CAPTURE,
                MOD_NOREPEAT,
                VK_F1 as u32,
            ) != 0;
            let f3 = RegisterHotKey(
                core::ptr::null_mut(),
                HOTKEY_PIN,
                MOD_NOREPEAT,
                VK_F3 as u32,
            ) != 0;
            let f4 = RegisterHotKey(
                core::ptr::null_mut(),
                HOTKEY_PASSTHROUGH,
                MOD_NOREPEAT,
                VK_F4 as u32,
            ) != 0;

            if !f1 {
                eprintln!("DreamScreenshot: unable to register global F1 hotkey (already in use?)");
            }
            if !f3 {
                eprintln!("DreamScreenshot: unable to register global F3 hotkey (already in use?)");
            }
            if !f4 {
                eprintln!("DreamScreenshot: unable to register global F4 hotkey (already in use?)");
            }

            let mut message: MSG = core::mem::zeroed();
            loop {
                let result = GetMessageW(&mut message, core::ptr::null_mut(), 0, 0);
                if result <= 0 {
                    break;
                }

                if message.message != WM_HOTKEY {
                    continue;
                }

                match message.wParam as i32 {
                    HOTKEY_CAPTURE => {
                        if sender.send_blocking(GlobalHotkey::Capture).is_err() {
                            break;
                        }
                    }
                    HOTKEY_PIN => {
                        if sender.send_blocking(GlobalHotkey::PinLatest).is_err() {
                            break;
                        }
                    }
                    HOTKEY_PASSTHROUGH => {
                        if let Err(error) = crate::overlay::toggle_registered_mouse_passthrough() {
                            eprintln!("DreamScreenshot: F4 click-through toggle failed: {error:#}");
                        }
                    }
                    _ => {}
                }
            }

            if f1 {
                UnregisterHotKey(core::ptr::null_mut(), HOTKEY_CAPTURE);
            }
            if f3 {
                UnregisterHotKey(core::ptr::null_mut(), HOTKEY_PIN);
            }
            if f4 {
                UnregisterHotKey(core::ptr::null_mut(), HOTKEY_PASSTHROUGH);
            }
        })?;

    Ok(())
}

#[cfg(not(target_os = "windows"))]
pub fn start_global_hotkeys(_sender: Sender<GlobalHotkey>) -> Result<()> {
    anyhow::bail!("global F1/F3/F4 hotkeys are currently supported on Windows only")
}
