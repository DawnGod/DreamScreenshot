//! Native, single-primary-display region selection overlay for Windows 10/11.
use anyhow::{Context, Result};
use std::{cell::RefCell, mem::zeroed, ptr::null_mut};
use windows_sys::Win32::{
    Foundation::{HWND, LPARAM, LRESULT, WPARAM},
    Graphics::Gdi::{
        BeginPaint, CreatePen, CreateSolidBrush, DeleteObject, EndPaint, FillRect, GetStockObject,
        Rectangle, SelectObject, HOLLOW_BRUSH, PAINTSTRUCT, PS_SOLID,
    },
    System::LibraryLoader::GetModuleHandleW,
    UI::Input::KeyboardAndMouse::{VK_ESCAPE, VK_RETURN},
    UI::WindowsAndMessaging::{
        CreateWindowExW, DefWindowProcW, DispatchMessageW, GetMessageW, InvalidateRect,
        PostQuitMessage, RegisterClassW, ReleaseCapture, SetCapture, SetLayeredWindowAttributes,
        SetForegroundWindow, ShowWindow, TranslateMessage, CS_HREDRAW, CS_VREDRAW, MSG, SW_SHOW, WM_DESTROY,
        WM_KEYDOWN, WM_LBUTTONDOWN, WM_LBUTTONUP, WM_MOUSEMOVE, WM_PAINT, WM_ERASEBKGND,
        WNDCLASSW, WS_EX_LAYERED, WS_EX_TOOLWINDOW, WS_EX_TOPMOST, WS_POPUP,
        LWA_ALPHA,
    },
};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ScreenRect {
    pub x: u32, pub y: u32, pub width: u32, pub height: u32,
}

#[derive(Default)]
struct OverlayState {
    hwnd: HWND,
    anchor: Option<(i32, i32)>,
    current: Option<(i32, i32)>,
    result: Option<ScreenRect>,
    cancelled: bool,
}
thread_local! {
    static STATE: RefCell<OverlayState> = RefCell::new(OverlayState::default());
}

fn word_x(lparam: LPARAM) -> i32 { (lparam as u16 as i16) as i32 }
fn word_y(lparam: LPARAM) -> i32 { ((lparam >> 16) as u16 as i16) as i32 }

unsafe extern "system" fn overlay_proc(hwnd: HWND, msg: u32, wparam: WPARAM, lparam: LPARAM) -> LRESULT {
    match msg {
        WM_ERASEBKGND => 1,
        WM_LBUTTONDOWN => {
            let (x,y) = (word_x(lparam), word_y(lparam));
            STATE.with(|s| {
                let mut s=s.borrow_mut();
                s.anchor=Some((x,y)); s.current=Some((x,y)); s.hwnd=hwnd;
            });
            SetCapture(hwnd);
            InvalidateRect(hwnd, null_mut(), 0);
            0
        }
        WM_MOUSEMOVE => {
            STATE.with(|s| {
                let mut s=s.borrow_mut();
                if s.anchor.is_some() { s.current=Some((word_x(lparam),word_y(lparam))); }
            });
            InvalidateRect(hwnd, null_mut(), 0);
            0
        }
        WM_LBUTTONUP => {
            STATE.with(|s| {
                let mut s=s.borrow_mut();
                if let Some((ax,ay))=s.anchor {
                    let (bx,by)=(word_x(lparam),word_y(lparam));
                    let left=ax.min(bx).max(0);
                    let top=ay.min(by).max(0);
                    let right=ax.max(bx);
                    let bottom=ay.max(by);
                    if right-left>=3 && bottom-top>=3 {
                        s.result=Some(ScreenRect{x:left as u32,y:top as u32,width:(right-left) as u32,height:(bottom-top) as u32});
                    }
                }
                s.anchor=None;
            });
            ReleaseCapture();
            windows_sys::Win32::UI::WindowsAndMessaging::DestroyWindow(hwnd);
            0
        }
        WM_KEYDOWN if wparam as u32 == VK_ESCAPE => {
            STATE.with(|s| s.borrow_mut().cancelled=true);
            windows_sys::Win32::UI::WindowsAndMessaging::DestroyWindow(hwnd);
            0
        }
        WM_KEYDOWN if wparam as u32 == VK_RETURN => {
            STATE.with(|s| {
                let mut s=s.borrow_mut();
                if let (Some((ax,ay)),Some((bx,by)))=(s.anchor,s.current) {
                    let left=ax.min(bx).max(0); let top=ay.min(by).max(0);
                    let right=ax.max(bx); let bottom=ay.max(by);
                    if right-left>=3 && bottom-top>=3 {
                        s.result=Some(ScreenRect{x:left as u32,y:top as u32,width:(right-left) as u32,height:(bottom-top) as u32});
                    }
                }
            });
            windows_sys::Win32::UI::WindowsAndMessaging::DestroyWindow(hwnd);
            0
        }
        WM_PAINT => {
            let mut ps: PAINTSTRUCT = zeroed();
            let hdc=BeginPaint(hwnd,&mut ps);
            // Paint an opaque black surface; the layered-window alpha turns it into a dim scrim.
            let mut client: windows_sys::Win32::Foundation::RECT = zeroed();
            windows_sys::Win32::UI::WindowsAndMessaging::GetClientRect(hwnd, &mut client);
            let scrim = CreateSolidBrush(0x00000000);
            FillRect(hdc, &client, scrim);
            DeleteObject(scrim);
            // Draw a crisp cyan outline around the active selection.
            STATE.with(|s| {
                if let (Some((ax,ay)),Some((bx,by)))=(s.borrow().anchor,s.borrow().current) {
                    let pen=CreatePen(PS_SOLID,2,0x00FFD742);
                    let old=SelectObject(hdc,pen);
                    let hollow=GetStockObject(HOLLOW_BRUSH as i32);
                    let brush=SelectObject(hdc,hollow);
                    Rectangle(hdc,ax.min(bx),ay.min(by),ax.max(bx),ay.max(by));
                    SelectObject(hdc,old);
                    SelectObject(hdc,brush);
                    DeleteObject(pen);
                }
            });
            EndPaint(hwnd,&ps);
            0
        }
        WM_DESTROY => { PostQuitMessage(0); 0 }
        _ => DefWindowProcW(hwnd,msg,wparam,lparam),
    }
}

/// Shows a dimmed, topmost overlay over the primary display and returns a selected pixel rect.
/// ESC closes the overlay without a selection. Enter confirms the current drag rectangle.
pub fn select_primary_display_region(screen_width: i32, screen_height: i32) -> Result<Option<ScreenRect>> {
    anyhow::ensure!(screen_width>0 && screen_height>0,"Invalid primary display dimensions");
    STATE.with(|s| *s.borrow_mut()=OverlayState::default());
    unsafe {
        let instance=GetModuleHandleW(null_mut());
        let class_name: Vec<u16>="DreamScreenshotRegionOverlay\0".encode_utf16().collect();
        let wc=WNDCLASSW {
            style: CS_HREDRAW|CS_VREDRAW,
            lpfnWndProc: Some(overlay_proc),
            hInstance: instance,
            lpszClassName: class_name.as_ptr(),
            ..zeroed()
        };
        RegisterClassW(&wc);
        let hwnd=CreateWindowExW(
            WS_EX_TOPMOST|WS_EX_LAYERED|WS_EX_TOOLWINDOW,
            class_name.as_ptr(),
            class_name.as_ptr(),
            WS_POPUP,
            0,0,screen_width,screen_height,
            null_mut(),null_mut(),instance,null_mut()
        );
        anyhow::ensure!(!hwnd.is_null(),"Unable to create screenshot overlay window");
        STATE.with(|s| s.borrow_mut().hwnd=hwnd);
        SetLayeredWindowAttributes(hwnd,0,145,LWA_ALPHA);
        ShowWindow(hwnd,SW_SHOW);
        SetForegroundWindow(hwnd);
        let mut message: MSG=zeroed();
        while GetMessageW(&mut message,null_mut(),0,0)>0 {
            TranslateMessage(&message);
            DispatchMessageW(&message);
        }
        Ok(STATE.with(|s| {
            let mut s=s.borrow_mut();
            if s.cancelled { None } else { s.result.take() }
        }))
    }
}
