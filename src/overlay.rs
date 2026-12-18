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
    use windows_sys::Win32::{
        Foundation::{GetLastError, SetLastError},
        UI::WindowsAndMessaging::{
            GetWindowLongPtrW, SetWindowLongPtrW, SetWindowPos, GWL_EXSTYLE, HWND_NOTOPMOST,
            HWND_TOPMOST, SWP_NOACTIVATE, SWP_NOMOVE, SWP_NOSIZE, WS_EX_LAYERED,
            WS_EX_TRANSPARENT,
        },
    };

    fn hwnd(window: &Window) -> anyhow::Result<windows_sys::Win32::Foundation::HWND> {
        let handle = window.window_handle().context("getting native GPUI window handle")?;
        match handle.as_raw() {
            RawWindowHandle::Win32(handle) => Ok(handle.hwnd.get() as _),
            _ => bail!("the supplied GPUI window is not backed by a Win32 HWND"),
        }
    }

    fn update_extended_style(
        window: &Window,
        update: impl FnOnce(isize) -> isize,
    ) -> anyhow::Result<()> {
        let hwnd = hwnd(window)?;
        unsafe {
            let current = GetWindowLongPtrW(hwnd, GWL_EXSTYLE);
            let updated = update(current);
            if current == updated {
                return Ok(());
            }

            // SetWindowLongPtrW returning zero is ambiguous unless last-error
            // was cleared before the call.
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
                bail!("SetWindowPos failed while applying overlay style (Windows error {error})");
            }
        }
        Ok(())
    }

    pub(super) fn set_mouse_passthrough(window: &Window, enabled: bool) -> anyhow::Result<()> {
        update_extended_style(window, |style| {
            if enabled {
                style | WS_EX_TRANSPARENT as isize | WS_EX_LAYERED as isize
            } else {
                // Keep WS_EX_LAYERED: the window may use per-pixel alpha.
                style & !(WS_EX_TRANSPARENT as isize)
            }
        })
    }

    pub(super) fn set_always_on_top(window: &Window, enabled: bool) -> anyhow::Result<()> {
        let hwnd = hwnd(window)?;
        let insert_after = if enabled { HWND_TOPMOST } else { HWND_NOTOPMOST };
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
pub fn set_mouse_passthrough(window: &Window, enabled: bool) -> Result<()> {
    windows::set_mouse_passthrough(window, enabled)
}

#[cfg(not(target_os = "windows"))]
pub fn set_mouse_passthrough(_window: &Window, _enabled: bool) -> Result<()> {
    anyhow::bail!("mouse pass-through is currently implemented only for Windows")
}

#[cfg(target_os = "windows")]
pub fn set_always_on_top(window: &Window, enabled: bool) -> Result<()> {
    windows::set_always_on_top(window, enabled)
}

#[cfg(not(target_os = "windows"))]
pub fn set_always_on_top(_window: &Window, _enabled: bool) -> Result<()> {
    anyhow::bail!("native always-on-top control is currently implemented only for Windows")
}
