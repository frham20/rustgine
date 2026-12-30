//! What GPUI does not give of the window: its handle, the raw keys for the view, and
//! the mouse look.

use super::{
    link::Link,
    view::{MIDDLE, RIGHT},
};
use crate::editor::ui::form::{Action, Event, MOUSE_BACK, MOUSE_FORWARD};
use glam::{IVec2, Vec2};
use gpui_kit::App;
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
        Graphics::Gdi::ScreenToClient,
        UI::{
            Input::{
                GetRawInputData,
                KeyboardAndMouse::{GetAsyncKeyState, VK_ESCAPE},
                RegisterRawInputDevices, HRAWINPUT, MOUSE_MOVE_ABSOLUTE, MOUSE_VIRTUAL_DESKTOP,
                RAWINPUT, RAWINPUTDEVICE, RAWINPUTHEADER, RAWMOUSE, RID_INPUT, RIM_TYPEMOUSE,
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
    take_raw_mouse(hwnd)
}

/// Has Windows send the movements of the mouse to this window: a process has only one that
/// gets them.
unsafe fn take_raw_mouse(hwnd: HWND) -> Result<()> {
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
        WM_RBUTTONUP | WM_MBUTTONUP if !link.playing.load(Relaxed) => {
            let button = if message == WM_RBUTTONUP {
                RIGHT
            } else {
                MIDDLE
            };
            if link.look_button.load(Relaxed) == button {
                end_look(link);
            }
        }
        // The game covers the view, which then hears of no button going down: the middle
        // and right ones, which it uses, are taken here. Their release reaches the view
        // if the game ends while they are held.
        WM_MBUTTONDOWN | WM_MBUTTONDBLCLK if link.playing.load(Relaxed) => {
            link.buttons.fetch_or(MIDDLE, Relaxed);
            link.input(WM_MBUTTONDOWN, 0, l.0);
        }
        WM_RBUTTONDOWN | WM_RBUTTONDBLCLK if link.playing.load(Relaxed) => {
            link.buttons.fetch_or(RIGHT, Relaxed);
            link.input(WM_RBUTTONDOWN, 0, l.0);
        }
        WM_MBUTTONUP | WM_RBUTTONUP if link.playing.load(Relaxed) => {
            let button = if message == WM_RBUTTONUP {
                RIGHT
            } else {
                MIDDLE
            };
            if link.buttons.fetch_and(!button, Relaxed) & button != 0 {
                link.input(message, 0, l.0);
            }
        }
        // The window loses the mouse or the keys: nothing stays held.
        // The side buttons, for Back and Forward in the Asset Library; nothing else
        // answers to them. The first one, which a browser takes for Back, goes forward
        // here, as the owner asked. A second quick press comes as a double click.
        WM_XBUTTONDOWN | WM_XBUTTONDBLCLK => {
            let id = match (w.0 >> 16) as u16 {
                XBUTTON1 => MOUSE_FORWARD,
                _ => MOUSE_BACK,
            };
            link.event(Event {
                id,
                action: Action::Press,
            });
        }
        WM_KILLFOCUS | WM_CANCELMODE => {
            end_look(link);
            if link.buttons.swap(0, Relaxed) != 0 {
                link.input(WM_CAPTURECHANGED, 0, 0);
            }
            link.input(WM_KILLFOCUS, 0, 0);
        }
        WM_SETFOCUS => {
            let _ = take_raw_mouse(hwnd);
            link.input(message, 0, 0);
        }
        WM_KEYDOWN | WM_SYSKEYDOWN if !link.typing.load(Relaxed) => {
            link.input(message, w.0, l.0);
        }
        // A key that went down for the engine may come up in a field.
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

/// Hides the cursor and holds it where it is, until the button in `Link::look_button` is
/// released or the window loses the focus. While the game plays, it stays held.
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

pub fn end_look(link: &Link) {
    if link.looking.swap(false, Relaxed) {
        unsafe {
            let _ = ClipCursor(None);
            ShowCursor(true);
        }
    }
}

/// Where the mouse is in the client area of `hwnd`, in pixels, if no other window is over it
/// there.
pub fn mouse_in(hwnd: HWND) -> Option<Vec2> {
    let mut point = POINT::default();
    unsafe {
        GetCursorPos(&mut point).ok()?;
        let under = GetAncestor(WindowFromPoint(point), GA_ROOT);
        if under != hwnd || !ScreenToClient(hwnd, &mut point).as_bool() {
            return None;
        }
    }
    Some(IVec2::new(point.x, point.y).as_vec2())
}

pub fn is_escape_down() -> bool {
    // The top bit says that the key is down.
    unsafe { GetAsyncKeyState(i32::from(VK_ESCAPE.0)) < 0 }
}

/// Brings a window to the front, with the keys. Windows calls the window at once for this,
/// so it waits until GPUI is not in the middle of an update.
pub fn raise(hwnd: HWND, cx: &App) {
    cx.spawn(async move |_| unsafe {
        if IsIconic(hwnd).as_bool() {
            let _ = ShowWindow(hwnd, SW_RESTORE);
        }
        let _ = SetForegroundWindow(hwnd);
    })
    .detach();
}

/// Whether two windows are over each other.
pub fn overlap(a: HWND, b: HWND) -> bool {
    let place = |hwnd| {
        let mut rect = RECT::default();
        unsafe { GetWindowRect(hwnd, &mut rect) }
            .ok()
            .map(|()| rect)
    };
    let (Some(a), Some(b)) = (place(a), place(b)) else {
        return false;
    };
    a.left < b.right && b.left < a.right && a.top < b.bottom && b.top < a.bottom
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
    let pixels = (at.as_vec2() * Vec2::new(width, height) / ABSOLUTE_RANGE).as_ivec2();
    ABSOLUTE
        .replace(Some(pixels))
        .map_or(IVec2::ZERO, |last| pixels - last)
}
