//! Native Win32 styles for the screenshot editor and pinned image windows.
//!
//! GPUI deliberately keeps its platform window private. We give the main and
//! pinned windows unique titles and resolve their HWNDs through FindWindowW,
//! keeping the unsafe Win32 boundary isolated in this module.

use anyhow::Result;

#[cfg(target_os = "windows")]
mod windows {
    use anyhow::{Context, bail};
    use std::sync::atomic::{AtomicBool, AtomicIsize, Ordering};
    use windows_sys::Win32::{
        Foundation::{GetLastError, HWND, SetLastError},
        UI::WindowsAndMessaging::{
            FindWindowW, GWL_EXSTYLE, GetWindowLongPtrW, HWND_NOTOPMOST, HWND_TOPMOST, IsWindow,
            SW_HIDE, SW_SHOW, SWP_NOACTIVATE, SWP_NOMOVE, SWP_NOSIZE, SetWindowLongPtrW,
            SetWindowPos, ShowWindow, WS_EX_LAYERED, WS_EX_TRANSPARENT,
        },
    };

    static MAIN_HWND: AtomicIsize = AtomicIsize::new(0);
    static PINNED_HWND: AtomicIsize = AtomicIsize::new(0);
    static CLICK_THROUGH: AtomicBool = AtomicBool::new(false);

    fn find_window(title: &str) -> anyhow::Result<HWND> {
        let wide: Vec<u16> = title.encode_utf16().chain(std::iter::once(0)).collect();
        let handle = unsafe { FindWindowW(core::ptr::null(), wide.as_ptr()) };
        if handle.is_null() {
            bail!("could not find native window with title '{title}'");
        }
        Ok(handle)
    }

    fn resolve_stored_window(raw: isize, description: &str) -> anyhow::Result<HWND> {
        if raw == 0 {
            bail!("{description} window has not been registered");
        }
        let handle = raw as HWND;
        unsafe {
            if IsWindow(handle) == 0 {
                bail!("{description} window no longer exists");
            }
        }
        Ok(handle)
    }

    pub(super) fn register_main_window(title: &str) -> anyhow::Result<()> {
        let handle = find_window(title).context("registering main editor HWND")?;
        MAIN_HWND.store(handle as isize, Ordering::Release);
        Ok(())
    }

    pub(super) fn register_pinned_window(title: &str) -> anyhow::Result<()> {
        let handle = find_window(title).context("registering pinned image HWND")?;
        apply_always_on_top(handle, true)?;
        PINNED_HWND.store(handle as isize, Ordering::Release);
        CLICK_THROUGH.store(false, Ordering::Release);
        Ok(())
    }

    fn apply_mouse_passthrough(handle: HWND, enabled: bool) -> anyhow::Result<()> {
        unsafe {
            if IsWindow(handle) == 0 {
                bail!("pinned window no longer exists");
            }

            let current = GetWindowLongPtrW(handle, GWL_EXSTYLE);
            let updated = if enabled {
                current | WS_EX_TRANSPARENT as isize | WS_EX_LAYERED as isize
            } else {
                // Preserve WS_EX_LAYERED because GPUI may use per-pixel alpha.
                current & !(WS_EX_TRANSPARENT as isize)
            };

            if current == updated {
                return Ok(());
            }

            SetLastError(0);
            let previous = SetWindowLongPtrW(handle, GWL_EXSTYLE, updated);
            if previous == 0 {
                let error = GetLastError();
                if error != 0 {
                    bail!("SetWindowLongPtrW failed with Windows error {error}");
                }
            }

            if SetWindowPos(
                handle,
                core::ptr::null_mut(),
                0,
                0,
                0,
                0,
                SWP_NOMOVE | SWP_NOSIZE | SWP_NOACTIVATE,
            ) == 0
            {
                let error = GetLastError();
                bail!("SetWindowPos failed while applying click-through (Windows error {error})");
            }
        }
        Ok(())
    }

    fn apply_always_on_top(handle: HWND, enabled: bool) -> anyhow::Result<()> {
        let insert_after = if enabled {
            HWND_TOPMOST
        } else {
            HWND_NOTOPMOST
        };
        unsafe {
            if SetWindowPos(
                handle,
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

    pub(super) fn set_main_window_visible(visible: bool) -> anyhow::Result<()> {
        let handle = resolve_stored_window(MAIN_HWND.load(Ordering::Acquire), "main editor")?;
        unsafe {
            ShowWindow(handle, if visible { SW_SHOW } else { SW_HIDE });
        }
        Ok(())
    }

    pub(super) fn toggle_registered_mouse_passthrough() -> anyhow::Result<()> {
        let handle = resolve_stored_window(PINNED_HWND.load(Ordering::Acquire), "pinned image")?;
        let enabled = !CLICK_THROUGH.load(Ordering::Acquire);
        apply_mouse_passthrough(handle, enabled)?;
        CLICK_THROUGH.store(enabled, Ordering::Release);
        Ok(())
    }
}

#[cfg(target_os = "windows")]
pub fn register_main_window(title: &str) -> Result<()> {
    windows::register_main_window(title)
}

#[cfg(not(target_os = "windows"))]
pub fn register_main_window(_title: &str) -> Result<()> {
    Ok(())
}

#[cfg(target_os = "windows")]
pub fn register_pinned_window(title: &str) -> Result<()> {
    windows::register_pinned_window(title)
}

#[cfg(not(target_os = "windows"))]
pub fn register_pinned_window(_title: &str) -> Result<()> {
    anyhow::bail!("native pinned windows are currently implemented only for Windows")
}

#[cfg(target_os = "windows")]
pub fn set_main_window_visible(visible: bool) -> Result<()> {
    windows::set_main_window_visible(visible)
}

#[cfg(not(target_os = "windows"))]
pub fn set_main_window_visible(_visible: bool) -> Result<()> {
    Ok(())
}

#[cfg(target_os = "windows")]
pub fn toggle_registered_mouse_passthrough() -> Result<()> {
    windows::toggle_registered_mouse_passthrough()
}

#[cfg(not(target_os = "windows"))]
pub fn toggle_registered_mouse_passthrough() -> Result<()> {
    anyhow::bail!("mouse pass-through is currently implemented only for Windows")
}
