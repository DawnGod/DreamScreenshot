//! Native window controls for Snipaste-like pinned image windows.
//!
//! The caller supplies a GPUI window; its HWND is obtained through
//! raw-window-handle rather than depending on GPUI's private internals.

use anyhow::Result;
use gpui::Window;

#[cfg(target_os = "windows")]
mod windows {
    use anyhow::{Context, bail};
    use gpui::Window;
    use raw_window_handle::{HasWindowHandle, RawWindowHandle};
    use std::sync::atomic::{AtomicBool, AtomicIsize, Ordering};
    use windows_sys::Win32::{
        Foundation::{GetLastError, IsWindow, SetLastError},
        UI::WindowsAndMessaging::{
            GWL_EXSTYLE, GetWindowLongPtrW, HWND_NOTOPMOST, HWND_TOPMOST, SW_HIDE, SW_SHOW,
            SWP_NOACTIVATE, SWP_NOMOVE, SWP_NOSIZE, SetWindowLongPtrW, SetWindowPos, ShowWindow,
            WS_EX_LAYERED, WS_EX_TRANSPARENT,
        },
    };

    static PINNED_HWND: AtomicIsize = AtomicIsize::new(0);
    static CLICK_THROUGH: AtomicBool = AtomicBool::new(false);

    fn hwnd(window: &Window) -> anyhow::Result<windows_sys::Win32::Foundation::HWND> {
        let handle = window
            .window_handle()
            .context("getting native GPUI window handle")?;
        match handle.as_raw() {
            RawWindowHandle::Win32(handle) => Ok(handle.hwnd.get() as _),
            _ => bail!("the supplied GPUI window is not backed by a Win32 HWND"),
        }
    }

    fn apply_mouse_passthrough(
        hwnd: windows_sys::Win32::Foundation::HWND,
        enabled: bool,
    ) -> anyhow::Result<()> {
        unsafe {
            if IsWindow(hwnd) == 0 {
                bail!("the pinned window no longer exists");
            }

            let current = GetWindowLongPtrW(hwnd, GWL_EXSTYLE);
            let updated = if enabled {
                current | WS_EX_TRANSPARENT as isize | WS_EX_LAYERED as isize
            } else {
                // Keep WS_EX_LAYERED: the window may use per-pixel alpha.
                current & !(WS_EX_TRANSPARENT as isize)
            };

            if current != updated {
                // A zero return from SetWindowLongPtrW is only an error if
                // GetLastError is non-zero after clearing it first.
                SetLastError(0);
                let previous = SetWindowLongPtrW(hwnd, GWL_EXSTYLE, updated);
                if previous == 0 {
                    let error = GetLastError();
                    if error != 0 {
                        bail!("SetWindowLongPtrW failed with Windows error {error}");
                    }
                }

                if SetWindowPos(
                    hwnd,
                    core::ptr::null_mut(),
                    0,
                    0,
                    0,
                    0,
                    SWP_NOMOVE | SWP_NOSIZE | SWP_NOACTIVATE,
                ) == 0
                {
                    let error = GetLastError();
                    bail!(
                        "SetWindowPos failed while applying overlay style (Windows error {error})"
                    );
                }
            }
        }
        Ok(())
    }

    pub(super) fn register_pinned_window(window: &Window) -> anyhow::Result<()> {
        let handle = hwnd(window)?;
        PINNED_HWND.store(handle as isize, Ordering::Release);
        CLICK_THROUGH.store(false, Ordering::Release);
        set_always_on_top(window, true)?;
        Ok(())
    }

    pub(super) fn set_mouse_passthrough(window: &Window, enabled: bool) -> anyhow::Result<()> {
        let handle = hwnd(window)?;
        apply_mouse_passthrough(handle, enabled)?;
        if PINNED_HWND.load(Ordering::Acquire) == handle as isize {
            CLICK_THROUGH.store(enabled, Ordering::Release);
        }
        Ok(())
    }

    pub(super) fn toggle_registered_mouse_passthrough() -> anyhow::Result<()> {
        let raw = PINNED_HWND.load(Ordering::Acquire);
        if raw == 0 {
            bail!("no pinned image window is available");
        }

        let enabled = !CLICK_THROUGH.load(Ordering::Acquire);
        apply_mouse_passthrough(raw as _, enabled)?;
        CLICK_THROUGH.store(enabled, Ordering::Release);
        Ok(())
    }

    pub(super) fn set_window_visible(window: &Window, visible: bool) -> anyhow::Result<()> {
        let handle = hwnd(window)?;
        unsafe {
            ShowWindow(handle, if visible { SW_SHOW } else { SW_HIDE });
        }
        Ok(())
    }

    pub(super) fn set_always_on_top(window: &Window, enabled: bool) -> anyhow::Result<()> {
        let hwnd = hwnd(window)?;
        let insert_after = if enabled {
            HWND_TOPMOST
        } else {
            HWND_NOTOPMOST
        };
        unsafe {
            if SetWindowPos(
                hwnd,
                insert_after,
                0,
                0,
                0,
                0,
                SWP_NOMOVE | SWP_NOSIZE | SWP_NOACTIVATE,
            ) == 0
            {
                let error = GetLastError();
                bail!("SetWindowPos failed to change topmost state (Windows error {error})");
            }
        }
        Ok(())
    }
}

#[cfg(target_os = "windows")]
pub fn register_pinned_window(window: &Window) -> Result<()> {
    windows::register_pinned_window(window)
}

#[cfg(not(target_os = "windows"))]
pub fn register_pinned_window(_window: &Window) -> Result<()> {
    anyhow::bail!("native pinned windows are currently implemented only for Windows")
}

#[cfg(target_os = "windows")]
pub fn set_mouse_passthrough(window: &Window, enabled: bool) -> Result<()> {
    windows::set_mouse_passthrough(window, enabled)
}

#[cfg(not(target_os = "windows"))]
pub fn set_mouse_passthrough(_window: &Window, _enabled: bool) -> Result<()> {
    anyhow::bail!("mouse pass-through is currently implemented only for Windows")
}

#[cfg(target_os = "windows")]
pub fn toggle_registered_mouse_passthrough() -> Result<()> {
    windows::toggle_registered_mouse_passthrough()
}

#[cfg(not(target_os = "windows"))]
pub fn toggle_registered_mouse_passthrough() -> Result<()> {
    anyhow::bail!("mouse pass-through is currently implemented only for Windows")
}

#[cfg(target_os = "windows")]
pub fn set_window_visible(window: &Window, visible: bool) -> Result<()> {
    windows::set_window_visible(window, visible)
}

#[cfg(not(target_os = "windows"))]
pub fn set_window_visible(_window: &Window, _visible: bool) -> Result<()> {
    Ok(())
}

#[cfg(target_os = "windows")]
pub fn set_always_on_top(window: &Window, enabled: bool) -> Result<()> {
    windows::set_always_on_top(window, enabled)
}

#[cfg(not(target_os = "windows"))]
pub fn set_always_on_top(_window: &Window, _enabled: bool) -> Result<()> {
    anyhow::bail!("native always-on-top control is currently implemented only for Windows")
}
