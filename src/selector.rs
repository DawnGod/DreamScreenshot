//! Native full-screen region selection for Windows.
//!
//! A borderless, topmost Win32 window is placed over the captured virtual
//! desktop. It paints a dimmed snapshot, then redraws the live selection at
//! full brightness. The selected pixels are returned as a new image.

use anyhow::Result;
use async_channel::Receiver;
use image::DynamicImage;

#[cfg(target_os = "windows")]
pub fn start_region_selection(
    image: DynamicImage,
    origin_x: i32,
    origin_y: i32,
) -> Result<Receiver<anyhow::Result<Option<DynamicImage>>>> {
    use anyhow::Context;

    let (sender, receiver) = async_channel::bounded(1);
    std::thread::Builder::new()
        .name("dream-screenshot-region-selector".into())
        .spawn(move || {
            let result = windows::run(image, origin_x, origin_y);
            let _ = sender.send_blocking(result);
        })
        .context("starting the full-screen selector thread")?;

    Ok(receiver)
}

#[cfg(not(target_os = "windows"))]
pub fn start_region_selection(
    _image: DynamicImage,
    _origin_x: i32,
    _origin_y: i32,
) -> Result<Receiver<anyhow::Result<Option<DynamicImage>>>> {
    anyhow::bail!("the native full-screen selector is currently implemented only for Windows")
}

fn normalize_selection(
    start: (i32, i32),
    end: (i32, i32),
    image_width: u32,
    image_height: u32,
) -> Option<SelectionRect> {
    let left = start
        .0
        .min(end.0)
        .clamp(0, image_width.saturating_sub(1) as i32) as u32;
    let top = start
        .1
        .min(end.1)
        .clamp(0, image_height.saturating_sub(1) as i32) as u32;
    let right = start.0.max(end.0).clamp(0, image_width as i32) as u32;
    let bottom = start.1.max(end.1).clamp(0, image_height as i32) as u32;
    let width = right.saturating_sub(left);
    let height = bottom.saturating_sub(top);

    (width >= 2 && height >= 2).then_some(SelectionRect {
        left,
        top,
        width,
        height,
    })
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct SelectionRect {
    left: u32,
    top: u32,
    width: u32,
    height: u32,
}

#[cfg(target_os = "windows")]
mod windows {
    use super::{SelectionRect, normalize_selection};
    use anyhow::{Context, Result, bail};
    use image::{DynamicImage, RgbaImage};
    use std::{
        ffi::c_void,
        mem::{size_of, zeroed},
        ptr::{null, null_mut},
    };
    use windows_sys::Win32::{
        Foundation::{GetLastError, HWND, LPARAM, LRESULT, POINT, WPARAM},
        Graphics::Gdi::{
            BI_RGB, BITMAPINFO, BITMAPINFOHEADER, BeginPaint, CreatePen, DIB_RGB_COLORS,
            DeleteObject, EndPaint, GetStockObject, IntersectClipRect, InvalidateRect, NULL_BRUSH,
            PAINTSTRUCT, PS_SOLID, RGBQUAD, Rectangle, RestoreDC, SRCCOPY, SaveDC, SelectObject,
            StretchDIBits,
        },
        System::LibraryLoader::GetModuleHandleW,
        UI::{
            HiDpi::SetThreadDpiAwarenessContext,
            Input::KeyboardAndMouse::{ReleaseCapture, SetCapture, SetFocus, VK_ESCAPE, VK_RETURN},
            WindowsAndMessaging::{
                CREATESTRUCTW, CS_HREDRAW, CS_VREDRAW, CreateWindowExW, DefWindowProcW,
                DestroyWindow, DispatchMessageW, GWLP_USERDATA, GetCursorPos, GetMessageW,
                GetWindowLongPtrW, HWND_TOPMOST, IDC_CROSS, LoadCursorW, MSG,
                PostQuitMessage, RegisterClassW, SW_SHOW, SWP_SHOWWINDOW, SetCursor,
                SetForegroundWindow, SetWindowLongPtrW, SetWindowPos, ShowWindow, TranslateMessage,
                UnregisterClassW, WM_DESTROY, WM_ERASEBKGND, WM_KEYDOWN, WM_LBUTTONDOWN,
                WM_LBUTTONUP, WM_MOUSEMOVE, WM_NCCREATE, WM_PAINT, WM_RBUTTONDOWN, WM_SETCURSOR,
                WNDCLASSW, WS_EX_TOOLWINDOW, WS_EX_TOPMOST, WS_POPUP,
            },
        },
    };

    struct SelectorState {
        original: RgbaImage,
        original_bgra: Vec<u8>,
        dimmed_bgra: Vec<u8>,
        width: i32,
        height: i32,
        origin_x: i32,
        origin_y: i32,
        start: Option<(i32, i32)>,
        current: (i32, i32),
        dragging: bool,
        completed: bool,
    }

    impl SelectorState {
        fn selection(&self) -> Option<SelectionRect> {
            normalize_selection(
                self.start?,
                self.current,
                self.width as u32,
                self.height as u32,
            )
        }

        fn cursor_position(&self) -> (i32, i32) {
            let mut point = POINT { x: 0, y: 0 };
            if unsafe { GetCursorPos(&mut point) } == 0 {
                return self.current;
            }

            (
                (point.x - self.origin_x).clamp(0, self.width - 1),
                (point.y - self.origin_y).clamp(0, self.height - 1),
            )
        }
    }

    pub(super) fn run(
        image: DynamicImage,
        origin_x: i32,
        origin_y: i32,
    ) -> Result<Option<DynamicImage>> {
        let original = image.to_rgba8();
        let width =
            i32::try_from(original.width()).context("desktop image width exceeds Win32 limits")?;
        let height = i32::try_from(original.height())
            .context("desktop image height exceeds Win32 limits")?;
        if width <= 0 || height <= 0 {
            bail!("captured desktop image has invalid dimensions");
        }

        // The capture API returns physical pixels. Create the selector window
        // in a per-monitor-aware thread so its Win32 bounds use the same units.
        unsafe {
            SetThreadDpiAwarenessContext((-4isize) as *mut c_void);
        }

        let original_bgra = rgba_to_bgra(&original, 1.0);
        let dimmed_bgra = rgba_to_bgra(&original, 0.52);
        let mut state = Box::new(SelectorState {
            original,
            original_bgra,
            dimmed_bgra,
            width,
            height,
            origin_x,
            origin_y,
            start: None,
            current: (0, 0),
            dragging: false,
            completed: false,
        });

        let class_name: Vec<u16> = "DreamScreenshot.FullScreenSelector"
            .encode_utf16()
            .chain(std::iter::once(0))
            .collect();
        let window_title: Vec<u16> = "DreamScreenshot Region Selector"
            .encode_utf16()
            .chain(std::iter::once(0))
            .collect();
        let instance = unsafe { GetModuleHandleW(null()) };
        if instance.is_null() {
            bail!("GetModuleHandleW failed with Windows error {}", unsafe {
                GetLastError()
            });
        }

        let window_class = WNDCLASSW {
            style: (CS_HREDRAW | CS_VREDRAW) as u32,
            lpfnWndProc: Some(selector_window_proc),
            cbClsExtra: 0,
            cbWndExtra: 0,
            hInstance: instance,
            hIcon: null_mut(),
            hCursor: unsafe { LoadCursorW(null_mut(), IDC_CROSS) },
            hbrBackground: null_mut(),
            lpszMenuName: null(),
            lpszClassName: class_name.as_ptr(),
        };
        if unsafe { RegisterClassW(&window_class) } == 0 {
            bail!("RegisterClassW failed with Windows error {}", unsafe {
                GetLastError()
            });
        }

        let state_ptr = (&mut *state) as *mut SelectorState as *const c_void;
        let hwnd = unsafe {
            CreateWindowExW(
                (WS_EX_TOPMOST | WS_EX_TOOLWINDOW) as u32,
                class_name.as_ptr(),
                window_title.as_ptr(),
                WS_POPUP,
                origin_x,
                origin_y,
                width,
                height,
                null_mut(),
                null_mut(),
                instance,
                state_ptr,
            )
        };
        if hwnd.is_null() {
            let error = unsafe { GetLastError() };
            unsafe {
                UnregisterClassW(class_name.as_ptr(), instance);
            }
            bail!("CreateWindowExW failed with Windows error {error}");
        }

        unsafe {
            ShowWindow(hwnd, SW_SHOW);
            if SetWindowPos(
                hwnd,
                HWND_TOPMOST,
                origin_x,
                origin_y,
                width,
                height,
                SWP_SHOWWINDOW,
            ) == 0
            {
                let error = GetLastError();
                DestroyWindow(hwnd);
                UnregisterClassW(class_name.as_ptr(), instance);
                bail!("SetWindowPos failed with Windows error {error}");
            }
            SetForegroundWindow(hwnd);
            SetFocus(hwnd);
        }

        let mut message: MSG = unsafe { zeroed() };
        loop {
            let result = unsafe { GetMessageW(&mut message, null_mut(), 0, 0) };
            if result == 0 {
                break;
            }
            if result == -1 {
                let error = unsafe { GetLastError() };
                unsafe {
                    DestroyWindow(hwnd);
                    UnregisterClassW(class_name.as_ptr(), instance);
                }
                bail!("GetMessageW failed with Windows error {error}");
            }

            unsafe {
                TranslateMessage(&message);
                DispatchMessageW(&message);
            }
        }

        unsafe {
            DestroyWindow(hwnd);
            UnregisterClassW(class_name.as_ptr(), instance);
        }

        let Some(rect) = state.completed.then(|| state.selection()).flatten() else {
            return Ok(None);
        };
        let selected = image::imageops::crop_imm(
            &state.original,
            rect.left,
            rect.top,
            rect.width,
            rect.height,
        )
        .to_image();
        Ok(Some(DynamicImage::ImageRgba8(selected)))
    }

    fn rgba_to_bgra(image: &RgbaImage, brightness: f32) -> Vec<u8> {
        let mut pixels = Vec::with_capacity(image.width() as usize * image.height() as usize * 4);
        for pixel in image.pixels() {
            pixels.push((f32::from(pixel[2]) * brightness) as u8);
            pixels.push((f32::from(pixel[1]) * brightness) as u8);
            pixels.push((f32::from(pixel[0]) * brightness) as u8);
            pixels.push(0);
        }
        pixels
    }

    unsafe fn paint_dib(
        hdc: windows_sys::Win32::Graphics::Gdi::HDC,
        state: &SelectorState,
        pixels: &[u8],
    ) {
        let mut info = BITMAPINFO {
            bmiHeader: BITMAPINFOHEADER {
                biSize: size_of::<BITMAPINFOHEADER>() as u32,
                biWidth: state.width,
                biHeight: -state.height,
                biPlanes: 1,
                biBitCount: 32,
                biCompression: BI_RGB,
                biSizeImage: (state.width as u32) * (state.height as u32) * 4,
                biXPelsPerMeter: 0,
                biYPelsPerMeter: 0,
                biClrUsed: 0,
                biClrImportant: 0,
            },
            bmiColors: [RGBQUAD {
                rgbBlue: 0,
                rgbGreen: 0,
                rgbRed: 0,
                rgbReserved: 0,
            }],
        };

        unsafe {
            StretchDIBits(
                hdc,
                0,
                0,
                state.width,
                state.height,
                0,
                0,
                state.width,
                state.height,
                pixels.as_ptr() as *const c_void,
                &mut info,
                DIB_RGB_COLORS,
                SRCCOPY,
            );
        }
    }

    unsafe extern "system" fn selector_window_proc(
        hwnd: HWND,
        message: u32,
        wparam: WPARAM,
        lparam: LPARAM,
    ) -> LRESULT {
        if message == WM_NCCREATE {
            let create = &*(lparam as *const CREATESTRUCTW);
            SetWindowLongPtrW(hwnd, GWLP_USERDATA, create.lpCreateParams as isize);
            return 1;
        }

        let state_ptr = GetWindowLongPtrW(hwnd, GWLP_USERDATA) as *mut SelectorState;
        if state_ptr.is_null() {
            return DefWindowProcW(hwnd, message, wparam, lparam);
        }
        let state = &mut *state_ptr;

        match message {
            WM_PAINT => {
                let mut paint: PAINTSTRUCT = zeroed();
                let hdc = BeginPaint(hwnd, &mut paint);
                if !hdc.is_null() {
                    paint_dib(hdc, state, &state.dimmed_bgra);

                    if let Some(rect) = state.selection() {
                        let saved = SaveDC(hdc);
                        IntersectClipRect(
                            hdc,
                            rect.left as i32,
                            rect.top as i32,
                            (rect.left + rect.width) as i32,
                            (rect.top + rect.height) as i32,
                        );
                        paint_dib(hdc, state, &state.original_bgra);
                        if saved != 0 {
                            RestoreDC(hdc, saved);
                        }

                        let pen = CreatePen(PS_SOLID, 2, 0x00FF_FFFF);
                        if !pen.is_null() {
                            let previous_pen = SelectObject(hdc, pen);
                            let null_brush = GetStockObject(NULL_BRUSH);
                            let previous_brush = SelectObject(hdc, null_brush);
                            Rectangle(
                                hdc,
                                rect.left as i32,
                                rect.top as i32,
                                (rect.left + rect.width) as i32,
                                (rect.top + rect.height) as i32,
                            );
                            SelectObject(hdc, previous_brush);
                            SelectObject(hdc, previous_pen);
                            DeleteObject(pen);
                        }
                    }
                }
                EndPaint(hwnd, &paint);
                0
            }
            WM_ERASEBKGND => 1,
            WM_SETCURSOR => {
                SetCursor(LoadCursorW(null_mut(), IDC_CROSS));
                1
            }
            WM_LBUTTONDOWN => {
                state.start = Some(state.cursor_position());
                state.current = state.start.unwrap();
                state.dragging = true;
                SetCapture(hwnd);
                InvalidateRect(hwnd, null(), 0);
                0
            }
            WM_MOUSEMOVE => {
                if state.dragging {
                    state.current = state.cursor_position();
                    InvalidateRect(hwnd, null(), 0);
                }
                0
            }
            WM_LBUTTONUP => {
                if state.dragging {
                    state.current = state.cursor_position();
                    state.dragging = false;
                    ReleaseCapture();
                    if state.selection().is_some() {
                        state.completed = true;
                        PostQuitMessage(0);
                    } else {
                        state.start = None;
                        InvalidateRect(hwnd, null(), 0);
                    }
                }
                0
            }
            WM_RBUTTONDOWN => {
                state.completed = false;
                PostQuitMessage(0);
                0
            }
            WM_KEYDOWN if wparam == VK_ESCAPE as usize => {
                state.completed = false;
                PostQuitMessage(0);
                0
            }
            WM_KEYDOWN if wparam == VK_RETURN as usize => {
                if state.selection().is_some() {
                    state.completed = true;
                    PostQuitMessage(0);
                }
                0
            }
            WM_DESTROY => {
                PostQuitMessage(0);
                0
            }
            _ => DefWindowProcW(hwnd, message, wparam, lparam),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn normalizes_reverse_drag_direction() {
        let selection = normalize_selection((80, 60), (10, 20), 100, 100).unwrap();
        assert_eq!(
            selection,
            SelectionRect {
                left: 10,
                top: 20,
                width: 70,
                height: 40,
            }
        );
    }

    #[test]
    fn clamps_selection_to_captured_desktop_bounds() {
        let selection = normalize_selection((-10, -20), (200, 150), 100, 80).unwrap();
        assert_eq!(
            selection,
            SelectionRect {
                left: 0,
                top: 0,
                width: 100,
                height: 80,
            }
        );
    }

    #[test]
    fn rejects_tiny_selection() {
        assert!(normalize_selection((10, 10), (11, 40), 100, 100).is_none());
        assert!(normalize_selection((10, 10), (10, 10), 100, 100).is_none());
    }
}
