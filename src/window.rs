//! The window of the application, shared by the runtime and the editor.

use crate::{
    window_input::{WindowInput, IDLE_TITLE},
    AppResult,
};
use std::time::{Duration, Instant};
use windows::{
    core::{w, Error},
    Win32::{
        Foundation::*,
        System::LibraryLoader::GetModuleHandleW,
        UI::{
            HiDpi::{SetProcessDpiAwarenessContext, DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2},
            WindowsAndMessaging::*,
        },
    },
};

unsafe extern "system" fn window_proc(hwnd: HWND, message: u32, w: WPARAM, l: LPARAM) -> LRESULT {
    if message == WM_NCCREATE {
        let create = &*(l.0 as *const CREATESTRUCTW);
        SetWindowLongPtrW(hwnd, GWLP_USERDATA, create.lpCreateParams as isize);
    }
    // OwnedWindow keeps this allocation alive until DestroyWindow completes.
    let input = (GetWindowLongPtrW(hwnd, GWLP_USERDATA) as *const WindowInput).as_ref();
    if let Some(result) = input.and_then(|input| input.handle_message(hwnd, message, w, l)) {
        return result;
    }
    match message {
        WM_DESTROY => {
            PostQuitMessage(0);
            LRESULT(0)
        }
        WM_ERASEBKGND => LRESULT(1),
        WM_NCDESTROY => {
            SetWindowLongPtrW(hwnd, GWLP_USERDATA, 0);
            DefWindowProcW(hwnd, message, w, l)
        }
        WM_DPICHANGED => {
            let r = &*(l.0 as *const RECT);
            let _ = SetWindowPos(
                hwnd,
                None,
                r.left,
                r.top,
                r.right - r.left,
                r.bottom - r.top,
                SWP_NOZORDER | SWP_NOACTIVATE,
            );
            LRESULT(0)
        }
        _ => DefWindowProcW(hwnd, message, w, l),
    }
}

pub struct OwnedWindow {
    pub handle: HWND,
    pub input: Box<WindowInput>,
}

impl Drop for OwnedWindow {
    fn drop(&mut self) {
        unsafe {
            if IsWindow(self.handle).as_bool() {
                let _ = DestroyWindow(self.handle);
            }
        }
    }
}

impl OwnedWindow {
    /// Registers the window class and opens the window, hidden until the
    /// renderer is ready. `mouse_look` is false while capturing a frame. `client`
    /// is the size to draw in, in pixels, which gives way to what fits on the
    /// screen.
    pub unsafe fn create(mouse_look: bool, client: [i32; 2]) -> AppResult<Self> {
        let _ = SetProcessDpiAwarenessContext(DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2);
        let instance: HINSTANCE = GetModuleHandleW(None)?.into();
        let name = w!("RustgineD3D12Window");
        let cursor = LoadCursorW(None, IDC_ARROW)?;
        let wc = WNDCLASSW {
            lpfnWndProc: Some(window_proc),
            hInstance: instance,
            lpszClassName: name,
            hCursor: cursor,
            ..Default::default()
        };
        if RegisterClassW(&wc) == 0 {
            return Err(Error::from_win32().into());
        }
        let mut rect = RECT {
            left: 0,
            top: 0,
            right: client[0],
            bottom: client[1],
        };
        AdjustWindowRectEx(
            &mut rect,
            WS_OVERLAPPEDWINDOW,
            false,
            WINDOW_EX_STYLE::default(),
        )?;
        // Keep the window within the desktop, centred, and still resizable.
        let mut work = RECT::default();
        SystemParametersInfoW(
            SPI_GETWORKAREA,
            0,
            Some(std::ptr::from_mut(&mut work).cast()),
            SYSTEM_PARAMETERS_INFO_UPDATE_FLAGS(0),
        )?;
        let width = (rect.right - rect.left).min(work.right - work.left);
        let height = (rect.bottom - rect.top).min(work.bottom - work.top);
        let x = work.left + (work.right - work.left - width) / 2;
        let y = work.top + (work.bottom - work.top - height) / 2;
        let input = Box::new(WindowInput::new(mouse_look, cursor));
        let hwnd = CreateWindowExW(
            WINDOW_EX_STYLE::default(),
            name,
            IDLE_TITLE,
            WS_OVERLAPPEDWINDOW,
            x,
            y,
            width,
            height,
            None,
            None,
            instance,
            Some(std::ptr::from_ref(input.as_ref()).cast()),
        )?;
        let window = OwnedWindow {
            handle: hwnd,
            input,
        };
        window.input.register_mouse(hwnd)?;
        Ok(window)
    }

    /// The size of the area to draw in, in physical pixels.
    pub unsafe fn client_size(&self) -> AppResult<[u32; 2]> {
        let mut rect = RECT::default();
        GetClientRect(self.handle, &mut rect)?;
        Ok([rect.right as u32, rect.bottom as u32])
    }
}

/// The size of the area to draw in, or `None` after waiting for a message while
/// the window is minimised.
pub unsafe fn visible_size(hwnd: HWND) -> AppResult<Option<[u32; 2]>> {
    let mut rect = RECT::default();
    GetClientRect(hwnd, &mut rect)?;
    if IsIconic(hwnd).as_bool() || rect.right == 0 || rect.bottom == 0 {
        WaitMessage()?;
        return Ok(None);
    }
    Ok(Some([rect.right as u32, rect.bottom as u32]))
}

/// Tells once a second that the display of the window should be looked at again.
pub struct DisplayCheck(Instant);

impl DisplayCheck {
    pub fn new() -> Self {
        Self(Instant::now())
    }

    pub fn due(&mut self, now: Instant) -> bool {
        let due = now.duration_since(self.0) >= Duration::from_secs(1);
        if due {
            self.0 = now;
        }
        due
    }
}
