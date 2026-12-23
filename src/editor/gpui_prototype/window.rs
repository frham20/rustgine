//! What GPUI does not give of the window: its handle, the raw keys for the view, and
//! the mouse look.

use super::link::Link;
use glam::IVec2;
use raw_window_handle::{HasWindowHandle, RawWindowHandle};
use std::{
    cell::Cell,
    mem::size_of,
    sync::{atomic::Ordering::Relaxed, Arc},
};
use windows::{
    core::{Error, Result},
    Win32::{
        Foundation::{E_FAIL, HWND, LPARAM, LRESULT, POINT, RECT, WPARAM},
        UI::{
            Input::{
                GetRawInputData, RegisterRawInputDevices, HRAWINPUT, MOUSE_MOVE_ABSOLUTE,
                MOUSE_VIRTUAL_DESKTOP, RAWINPUT, RAWINPUTDEVICE, RAWINPUTHEADER, RAWMOUSE,
                RID_INPUT, RIM_TYPEMOUSE,
            },
            Shell::{DefSubclassProc, RemoveWindowSubclass, SetWindowSubclass},
            WindowsAndMessaging::*,
        },
    },
};

const HOOK_ID: usize = 1;
/// The range of an absolute pointer over the screen.
const ABSOLUTE_RANGE: f32 = 65_535.0;

thread_local! {
    /// Where an absolute pointer (a remote desktop, a tablet) was last, in pixels.
    static ABSOLUTE: Cell<Option<IVec2>> = const { Cell::new(None) };
}

pub fn handle(window: &gpui_kit::Window) -> Option<HWND> {
    match HasWindowHandle::window_handle(window).ok()?.as_raw() {
        RawWindowHandle::Win32(handle) => Some(HWND(handle.hwnd.get() as *mut _)),
        _ => None,
    }
}

/// Sees the messages of the window before GPUI, until the window is destroyed.
pub unsafe fn hook(hwnd: HWND, link: Arc<Link>) -> Result<()> {
    let data = Arc::into_raw(link);
    if !SetWindowSubclass(hwnd, Some(hooked), HOOK_ID, data as usize).as_bool() {
        drop(Arc::from_raw(data));
        return Err(Error::new(E_FAIL, "The window refused the input hook"));
    }
    RegisterRawInputDevices(
        &[RAWINPUTDEVICE {
            usUsagePage: 1,
            usUsage: 2,
            hwndTarget: hwnd,
            ..Default::default()
        }],
        size_of::<RAWINPUTDEVICE>() as u32,
    )
}

unsafe extern "system" fn hooked(
    hwnd: HWND,
    message: u32,
    w: WPARAM,
    l: LPARAM,
    _: usize,
    data: usize,
) -> LRESULT {
    // `hook` gave this window a reference, which WM_NCDESTROY takes back.
    let link = &*(data as *const Link);
    match message {
        WM_INPUT if link.looking.load(Relaxed) => {
            if let Some(mouse) = raw_mouse(l) {
                link.add_look(movement(&mouse));
            }
        }
        WM_RBUTTONUP => end_look(link),
        // The window loses the mouse or the keys: nothing stays held.
        WM_KILLFOCUS | WM_CANCELMODE => {
            end_look(link);
            if link.buttons.swap(0, Relaxed) != 0 {
                link.input(WM_CAPTURECHANGED, 0, 0);
            }
            link.input(WM_KILLFOCUS, 0, 0);
        }
        WM_SETFOCUS => link.input(message, 0, 0),
        WM_KEYDOWN | WM_SYSKEYDOWN if link.view_focused.load(Relaxed) => {
            link.input(message, w.0, l.0);
        }
        // A key that went down in the view may come up elsewhere.
        WM_KEYUP | WM_SYSKEYUP => link.input(message, w.0, l.0),
        WM_NCDESTROY => {
            end_look(link);
            let _ = RemoveWindowSubclass(hwnd, Some(hooked), HOOK_ID);
            drop(Arc::from_raw(data as *const Link));
        }
        _ => {}
    }
    DefSubclassProc(hwnd, message, w, l)
}

/// Hides the cursor and holds it where it is, until the right button is released or
/// the window loses the focus.
pub fn begin_look(link: &Link) {
    if link.looking.load(Relaxed) {
        return;
    }
    let mut point = POINT::default();
    unsafe {
        if GetCursorPos(&mut point).is_err() {
            return;
        }
        let held = RECT {
            left: point.x,
            top: point.y,
            right: point.x + 1,
            bottom: point.y + 1,
        };
        if ClipCursor(Some(&held)).is_err() {
            return;
        }
        ShowCursor(false);
    }
    ABSOLUTE.set(None);
    link.looking.store(true, Relaxed);
}

fn end_look(link: &Link) {
    if link.looking.swap(false, Relaxed) {
        unsafe {
            let _ = ClipCursor(None);
            ShowCursor(true);
        }
    }
}

/// The lines that one notch of the wheel scrolls, which GPUI multiplies its
/// movement by.
pub fn lines_per_notch() -> f32 {
    const USUAL: u32 = 3;
    let mut lines = USUAL;
    let read = unsafe {
        SystemParametersInfoW(
            SPI_GETWHEELSCROLLLINES,
            0,
            Some(std::ptr::from_mut(&mut lines).cast()),
            SYSTEM_PARAMETERS_INFO_UPDATE_FLAGS(0),
        )
    };
    // All bits set stands for a whole page.
    match lines {
        0 | u32::MAX => USUAL as f32,
        _ if read.is_err() => USUAL as f32,
        lines => lines as f32,
    }
}

unsafe fn raw_mouse(l: LPARAM) -> Option<RAWMOUSE> {
    let mut raw = RAWINPUT::default();
    let mut size = size_of::<RAWINPUT>() as u32;
    let read = GetRawInputData(
        HRAWINPUT(l.0 as *mut _),
        RID_INPUT,
        Some(std::ptr::from_mut(&mut raw).cast()),
        &mut size,
        size_of::<RAWINPUTHEADER>() as u32,
    );
    (read != u32::MAX && raw.header.dwType == RIM_TYPEMOUSE.0).then_some(raw.data.mouse)
}

fn movement(mouse: &RAWMOUSE) -> IVec2 {
    let at = IVec2::new(mouse.lLastX, mouse.lLastY);
    if mouse.usFlags.0 & MOUSE_MOVE_ABSOLUTE.0 == 0 {
        return at;
    }
    let screen = if mouse.usFlags.0 & MOUSE_VIRTUAL_DESKTOP.0 == 0 {
        [SM_CXSCREEN, SM_CYSCREEN]
    } else {
        [SM_CXVIRTUALSCREEN, SM_CYVIRTUALSCREEN]
    };
    let [width, height] = screen.map(|metric| unsafe { GetSystemMetrics(metric) } as f32);
    let pixels = (at.as_vec2() * glam::Vec2::new(width, height) / ABSOLUTE_RANGE).as_ivec2();
    ABSOLUTE
        .replace(Some(pixels))
        .map_or(IVec2::ZERO, |last| pixels - last)
}

/// Asks the window to close, as its button does.
pub fn close(window: &gpui_kit::Window) {
    if let Some(hwnd) = handle(window) {
        let _ = unsafe { PostMessageW(hwnd, WM_CLOSE, WPARAM(0), LPARAM(0)) };
    }
}
