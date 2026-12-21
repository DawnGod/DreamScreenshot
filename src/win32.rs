//! Windows-specific display and DPI helpers.
use windows_sys::Win32::UI::{
    HiDpi::{SetProcessDpiAwarenessContext, DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2},
    WindowsAndMessaging::{
        GetSystemMetrics, SM_CXVIRTUALSCREEN, SM_CYVIRTUALSCREEN,
        SM_XVIRTUALSCREEN, SM_YVIRTUALSCREEN,
    },
};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct VirtualScreenRect {
    pub left: i32,
    pub top: i32,
    pub width: i32,
    pub height: i32,
}

/// Request Per-Monitor DPI Awareness V2 before creating any windows.
/// Windows refuses late changes if another component has already fixed the process DPI mode;
/// in that case the caller continues with the host's existing awareness context.
pub fn initialize_process_dpi_awareness() -> bool {
    unsafe { SetProcessDpiAwarenessContext(DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2) != 0 }
}

/// Read the Win32 virtual-screen rectangle in physical desktop coordinates.
pub fn virtual_screen_rect() -> Option<VirtualScreenRect> {
    let rect = unsafe {
        VirtualScreenRect {
            left: GetSystemMetrics(SM_XVIRTUALSCREEN),
            top: GetSystemMetrics(SM_YVIRTUALSCREEN),
            width: GetSystemMetrics(SM_CXVIRTUALSCREEN),
            height: GetSystemMetrics(SM_CYVIRTUALSCREEN),
        }
    };
    (rect.width > 0 && rect.height > 0).then_some(rect)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn virtual_screen_metrics_are_non_empty_on_ci_runner() {
        let rect = virtual_screen_rect().expect("Windows runner should expose a virtual screen");
        assert!(rect.width > 0);
        assert!(rect.height > 0);
    }
}
