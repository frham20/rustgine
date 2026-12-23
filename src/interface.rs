//! The bridge between the window's messages and Dear ImGui: the input that the
//! editor's interface takes, and the context that draws it.

use crate::renderer::Renderer;
use dear_imgui_rs::{render::PendingFrame, ConfigFlags, Context, Key, MouseButton, Ui};
use std::cell::{Cell, RefCell};
use windows::Win32::{
    Foundation::{HWND, LPARAM, LRESULT, POINT, WPARAM},
    UI::{Input::KeyboardAndMouse::*, WindowsAndMessaging::*},
};

#[derive(Default)]
pub struct InterfaceInput {
    open: Cell<bool>,
    events: RefCell<Vec<(u32, WPARAM, LPARAM)>>,
    /// The mouse buttons that are down, one bit each.
    buttons: Cell<u8>,
}

// The `windows` crate keeps this with the common controls.
const WM_MOUSELEAVE: u32 = 0x02A3;

const MOUSE_BUTTONS: [MouseButton; 3] =
    [MouseButton::Left, MouseButton::Right, MouseButton::Middle];

/// Asks for `WM_MOUSELEAVE`, if the cursor is over the window. It is not for a
/// posted mouse message, and the request would then be answered at once.
unsafe fn track_leave(hwnd: HWND) {
    let mut cursor = POINT::default();
    if GetCursorPos(&mut cursor).is_ok() && WindowFromPoint(cursor) == hwnd {
        let _ = TrackMouseEvent(&mut TRACKMOUSEEVENT {
            cbSize: size_of::<TRACKMOUSEEVENT>() as u32,
            dwFlags: TME_LEAVE,
            hwndTrack: hwnd,
            dwHoverTime: 0,
        });
    }
}

/// The button of a mouse message, and whether it went down.
fn button_message(message: u32) -> Option<(usize, bool)> {
    Some(match message {
        WM_LBUTTONDOWN | WM_LBUTTONDBLCLK => (0, true),
        WM_LBUTTONUP => (0, false),
        WM_RBUTTONDOWN | WM_RBUTTONDBLCLK => (1, true),
        WM_RBUTTONUP => (1, false),
        WM_MBUTTONDOWN | WM_MBUTTONDBLCLK => (2, true),
        WM_MBUTTONUP => (2, false),
        _ => return None,
    })
}

impl InterfaceInput {
    pub fn is_open(&self) -> bool {
        self.open.get()
    }

    pub unsafe fn set_open(&self, hwnd: HWND, open: bool) {
        self.open.set(open);
        if !open {
            self.buttons.set(0);
            if GetCapture() == hwnd {
                let _ = ReleaseCapture();
            }
            self.events.borrow_mut().clear();
            self.events
                .borrow_mut()
                .push((WM_KILLFOCUS, WPARAM(0), LPARAM(0)));
        }
    }

    pub unsafe fn handle_message(
        &self,
        hwnd: HWND,
        message: u32,
        w: WPARAM,
        l: LPARAM,
    ) -> Option<LRESULT> {
        match message {
            WM_CANCELMODE | WM_KILLFOCUS => {
                self.buttons.set(0);
                if GetCapture() == hwnd {
                    let _ = ReleaseCapture();
                }
            }
            // Without this, the last position stays hovered after the mouse
            // has left the window.
            WM_MOUSEMOVE => track_leave(hwnd),
            // A drag keeps its position until the buttons are released.
            WM_MOUSELEAVE if self.buttons.get() != 0 => return Some(LRESULT(0)),
            // Alt combinations arrive as system keys. The ones that the
            // interface does not take, such as Alt+F4, keep their meaning.
            WM_SYSKEYDOWN | WM_SYSKEYUP if panel_key(VIRTUAL_KEY(w.0 as u16)).is_none() => {
                return None;
            }
            // Alt with a character would otherwise beep. Alt+Space still opens
            // the window menu.
            WM_SYSCHAR if w.0 != usize::from(b' ') => return Some(LRESULT(0)),
            WM_MOUSELEAVE | WM_MOUSEWHEEL | WM_MOUSEHWHEEL | WM_CAPTURECHANGED | WM_SETFOCUS
            | WM_KEYDOWN | WM_KEYUP | WM_SYSKEYDOWN | WM_SYSKEYUP | WM_CHAR => {}
            _ => {
                // The capture lasts while any button is down, so that a drag
                // ends even outside the window.
                let (button, down) = button_message(message)?;
                let bit = 1 << button;
                if down {
                    self.buttons.set(self.buttons.get() | bit);
                    if GetCapture() != hwnd {
                        SetCapture(hwnd);
                    }
                } else {
                    self.buttons.set(self.buttons.get() & !bit);
                    if self.buttons.get() == 0 && GetCapture() == hwnd {
                        let _ = ReleaseCapture();
                    }
                }
            }
        }
        self.events.borrow_mut().push((message, w, l));
        match message {
            WM_SETFOCUS | WM_KILLFOCUS | WM_CANCELMODE | WM_CAPTURECHANGED => None,
            _ => Some(LRESULT(0)),
        }
    }

    /// Adds a message that another window procedure, or another thread, received.
    pub fn push(&self, message: u32, w: WPARAM, l: LPARAM) {
        self.events.borrow_mut().push((message, w, l));
    }

    fn feed(&self, context: &mut Context, dpi_scale: f32) -> bool {
        let mut events = self.events.borrow_mut();
        let had_events = !events.is_empty();
        let io = context.io_mut();
        for (message, w, l) in events.drain(..) {
            let button = button_message(message);
            if message == WM_MOUSEMOVE || button.is_some() {
                let x = l.0 as i16;
                let y = (l.0 >> 16) as i16;
                io.add_mouse_pos_event([f32::from(x) / dpi_scale, f32::from(y) / dpi_scale]);
                if let Some((button, down)) = button {
                    io.add_mouse_button_event(MOUSE_BUTTONS[button], down);
                }
                continue;
            }
            match message {
                WM_MOUSELEAVE => io.add_mouse_pos_event([-f32::MAX, -f32::MAX]),
                WM_MOUSEWHEEL | WM_MOUSEHWHEEL => {
                    let delta = f32::from((w.0 >> 16) as i16) / 120.0;
                    io.add_mouse_wheel_event(if message == WM_MOUSEWHEEL {
                        [0.0, delta]
                    } else {
                        [delta, 0.0]
                    });
                }
                WM_CAPTURECHANGED => {
                    for button in MOUSE_BUTTONS {
                        io.add_mouse_button_event(button, false);
                    }
                }
                WM_KEYDOWN | WM_KEYUP | WM_SYSKEYDOWN | WM_SYSKEYUP => {
                    if let Some(key) = panel_key(VIRTUAL_KEY(w.0 as u16)) {
                        let down = message == WM_KEYDOWN || message == WM_SYSKEYDOWN;
                        io.add_key_event(key, down);
                    }
                }
                WM_CHAR if w.0 >= 32 => io.add_input_character_utf16(w.0 as u16),
                WM_KILLFOCUS | WM_SETFOCUS | WM_CANCELMODE => {
                    io.add_focus_event(message == WM_SETFOCUS);
                }
                _ => {}
            }
        }
        had_events
    }
}

const DIGIT_KEYS: [Key; 10] = [
    Key::Key0,
    Key::Key1,
    Key::Key2,
    Key::Key3,
    Key::Key4,
    Key::Key5,
    Key::Key6,
    Key::Key7,
    Key::Key8,
    Key::Key9,
];

const LETTER_KEYS: [Key; 26] = [
    Key::A,
    Key::B,
    Key::C,
    Key::D,
    Key::E,
    Key::F,
    Key::G,
    Key::H,
    Key::I,
    Key::J,
    Key::K,
    Key::L,
    Key::M,
    Key::N,
    Key::O,
    Key::P,
    Key::Q,
    Key::R,
    Key::S,
    Key::T,
    Key::U,
    Key::V,
    Key::W,
    Key::X,
    Key::Y,
    Key::Z,
];

fn panel_key(key: VIRTUAL_KEY) -> Option<Key> {
    // Digits and letters have the codes of their characters.
    let code = u8::try_from(key.0).unwrap_or_default();
    if code.is_ascii_digit() {
        return Some(DIGIT_KEYS[usize::from(code - b'0')]);
    }
    if code.is_ascii_uppercase() {
        return Some(LETTER_KEYS[usize::from(code - b'A')]);
    }
    Some(match key {
        VK_TAB => Key::Tab,
        VK_LEFT => Key::LeftArrow,
        VK_RIGHT => Key::RightArrow,
        VK_UP => Key::UpArrow,
        VK_DOWN => Key::DownArrow,
        VK_HOME => Key::Home,
        VK_END => Key::End,
        VK_DELETE => Key::Delete,
        VK_BACK => Key::Backspace,
        VK_SPACE => Key::Space,
        VK_RETURN => Key::Enter,
        VK_ESCAPE => Key::Escape,
        VK_F1 => Key::F1,
        VK_SHIFT => Key::ModShift,
        VK_CONTROL => Key::ModCtrl,
        VK_MENU => Key::ModAlt,
        _ => return None,
    })
}

/// The Dear ImGui context, with the style that every interface of the engine
/// starts from.
pub struct Interface {
    pub context: Context,
}

impl Interface {
    pub fn new() -> Self {
        let mut context = Context::create();
        context
            .set_ini_filename(None::<String>)
            .expect("clearing the settings file cannot fail");
        let flags = context.io().config_flags() | ConfigFlags::NAV_ENABLE_KEYBOARD;
        context.io_mut().set_config_flags(flags);
        let style = context.style_mut();
        style.set_window_rounding(6.0);
        style.set_frame_rounding(3.0);
        style.set_window_padding([12.0, 12.0]);
        style.set_item_spacing([8.0, 8.0]);
        Self { context }
    }

    /// Builds one frame of an interface that is always shown. `build` may change
    /// the renderer, for the settings that it holds.
    pub fn frame(
        &mut self,
        input: &InterfaceInput,
        display: [f32; 3],
        seconds: f32,
        renderer: &mut Renderer,
        build: impl FnOnce(&Ui, &mut Renderer),
    ) -> PendingFrame<'_> {
        input.feed(&mut self.context, display[2]);
        let [width, height, scale] = display;
        let io = self.context.io_mut();
        io.set_display_size([width / scale, height / scale]);
        io.set_display_framebuffer_scale([scale; 2]);
        io.set_delta_time(seconds.max(0.000001));
        build(self.context.frame(), renderer);
        self.context.render(renderer.overlay_consumer())
    }
}
