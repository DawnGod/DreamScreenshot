use async_channel::Receiver;

#[derive(Debug)]
pub enum GlobalHotkeyEvent {
    Capture,
    PasteImage,
    Status(String),
}

pub fn start() -> Receiver<GlobalHotkeyEvent> {
    let (sender, receiver) = async_channel::unbounded();

    #[cfg(windows)]
    {
        let worker_sender = sender.clone();
        let spawn_result = std::thread::Builder::new()
            .name("dream-screenshot-hotkeys".into())
            .spawn(move || unsafe {
                use std::ptr::null_mut;
                use windows_sys::Win32::UI::{
                    Input::KeyboardAndMouse::{
                        RegisterHotKey, UnregisterHotKey, MOD_NOREPEAT, VK_F1, VK_F3,
                    },
                    WindowsAndMessaging::{GetMessageW, MSG, WM_HOTKEY},
                };

                const CAPTURE_ID: i32 = 1;
                const PASTE_ID: i32 = 2;

                // A null HWND associates the registrations with this thread's
                // message queue, which is serviced by GetMessageW below.
                let capture_registered = RegisterHotKey(
                    null_mut(),
                    CAPTURE_ID,
                    MOD_NOREPEAT,
                    VK_F1 as u32,
                ) != 0;
                let paste_registered = RegisterHotKey(
                    null_mut(),
                    PASTE_ID,
                    MOD_NOREPEAT,
                    VK_F3 as u32,
                ) != 0;

                let status = match (capture_registered, paste_registered) {
                    (true, true) => "系统级热键已启用：F1 截图，F3 剪贴板贴图。".to_owned(),
                    (false, true) => "F3 全局贴图已启用；F1 注册失败，可能已被其他程序占用。".to_owned(),
                    (true, false) => "F1 全局截图已启用；F3 注册失败，可能已被其他程序占用。".to_owned(),
                    (false, false) => "F1/F3 全局热键注册失败，可能已被其他程序占用。".to_owned(),
                };
                let _ = worker_sender.try_send(GlobalHotkeyEvent::Status(status));

                let mut message: MSG = std::mem::zeroed();
                loop {
                    let result = GetMessageW(&mut message, null_mut(), 0, 0);
                    if result <= 0 {
                        break;
                    }

                    if message.message == WM_HOTKEY {
                        match message.wParam as i32 {
                            CAPTURE_ID if capture_registered => {
                                let _ = worker_sender.try_send(GlobalHotkeyEvent::Capture);
                            }
                            PASTE_ID if paste_registered => {
                                let _ = worker_sender.try_send(GlobalHotkeyEvent::PasteImage);
                            }
                            _ => {}
                        }
                    }
                }

                if capture_registered {
                    UnregisterHotKey(null_mut(), CAPTURE_ID);
                }
                if paste_registered {
                    UnregisterHotKey(null_mut(), PASTE_ID);
                }
            });

        if let Err(error) = spawn_result {
            let _ = sender.try_send(GlobalHotkeyEvent::Status(format!(
                "无法启动全局热键监听线程：{error}"
            )));
        }
    }

    #[cfg(not(windows))]
    {
        drop(sender);
    }

    receiver
}
