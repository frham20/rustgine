//! What the engine draws itself over the views of the editor, such as the brush and
//! the handles of the tools, and the mouse and the keys that go to those views. The
//! panels around them are GPUI's (`editor/shell`).

mod glyphs;
mod sketch;

pub use glyphs::{Glyphs, ATLAS_SIDE, LINE_HEIGHT};
pub use sketch::{Picture, Sketch, Texture, Vertex};

use glam::Vec2;
pub use windows::Win32::UI::Input::KeyboardAndMouse::*;
use windows::Win32::{
    Foundation::{LPARAM, WPARAM},
    UI::WindowsAndMessaging::*,
};

// The `windows` crate keeps this with the common controls.
pub const WM_MOUSELEAVE: u32 = 0x02A3;
/// One notch of the wheel, in a message.
pub const WHEEL_NOTCH: f32 = 120.0;
/// In the `lparam` of a key message: the key was already down.
const REPEATED: isize = 1 << 30;

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum MouseButton {
    Left,
    Right,
    Middle,
}

/// The mouse and the keys as the frame that is being built sees them.
pub struct Input {
    /// In physical pixels of the window, while the mouse is over a view.
    mouse: Option<Vec2>,
    moved: Vec2,
    /// Notches since the last frame.
    wheel: f32,
    down: [bool; 3],
    clicked: [bool; 3],
    keys: [bool; 256],
    /// The keys that went down since the last frame, and those that repeated.
    pressed: [bool; 256],
    repeated: [bool; 256],
}

impl Default for Input {
    fn default() -> Self {
        Self {
            mouse: None,
            moved: Vec2::ZERO,
            wheel: 0.0,
            down: [false; 3],
            clicked: [false; 3],
            keys: [false; 256],
            pressed: [false; 256],
            repeated: [false; 256],
        }
    }
}

impl Input {
    /// Takes a message of the window.
    pub fn push(&mut self, message: u32, w: WPARAM, l: LPARAM) {
        match message {
            WM_MOUSEMOVE => self.move_to(l),
            WM_LBUTTONDOWN => self.press(0, l),
            WM_RBUTTONDOWN => self.press(1, l),
            WM_MBUTTONDOWN => self.press(2, l),
            WM_LBUTTONUP => self.down[0] = false,
            WM_RBUTTONUP => self.down[1] = false,
            WM_MBUTTONUP => self.down[2] = false,
            WM_MOUSELEAVE => self.mouse = None,
            WM_MOUSEWHEEL => self.wheel += f32::from((w.0 >> 16) as i16) / WHEEL_NOTCH,
            WM_KEYDOWN | WM_SYSKEYDOWN => {
                let key = w.0 & 0xFF;
                self.keys[key] = true;
                if l.0 & REPEATED == 0 {
                    self.pressed[key] = true;
                } else {
                    self.repeated[key] = true;
                }
            }
            WM_KEYUP | WM_SYSKEYUP => self.keys[w.0 & 0xFF] = false,
            WM_KILLFOCUS => {
                self.keys = [false; 256];
                self.down = [false; 3];
            }
            _ => {}
        }
    }

    fn move_to(&mut self, l: LPARAM) {
        let at = Vec2::new(f32::from(l.0 as i16), f32::from((l.0 >> 16) as i16));
        if let Some(before) = self.mouse.replace(at) {
            self.moved += at - before;
        }
    }

    fn press(&mut self, button: usize, l: LPARAM) {
        self.move_to(l);
        self.down[button] = true;
        self.clicked[button] = true;
    }

    /// Forgets what only the last frame was to see.
    pub fn next_frame(&mut self) {
        self.moved = Vec2::ZERO;
        self.wheel = 0.0;
        self.clicked = [false; 3];
        self.pressed = [false; 256];
        self.repeated = [false; 256];
    }

    pub fn is_key_down(&self, key: VIRTUAL_KEY) -> bool {
        self.keys[usize::from(key.0 & 0xFF)]
    }

    /// Whether the key went down, once however long it is held.
    pub fn is_key_pressed(&self, key: VIRTUAL_KEY) -> bool {
        self.pressed[usize::from(key.0 & 0xFF)]
    }

    /// Whether the key went down or repeated.
    pub fn is_key_typed(&self, key: VIRTUAL_KEY) -> bool {
        self.is_key_pressed(key) || self.repeated[usize::from(key.0 & 0xFF)]
    }

    pub fn ctrl(&self) -> bool {
        self.is_key_down(VK_CONTROL)
    }

    pub fn shift(&self) -> bool {
        self.is_key_down(VK_SHIFT)
    }

    pub fn alt(&self) -> bool {
        self.is_key_down(VK_MENU)
    }

    pub fn is_mouse_down(&self, button: MouseButton) -> bool {
        self.down[button as usize]
    }

    pub fn is_mouse_clicked(&self, button: MouseButton) -> bool {
        self.clicked[button as usize]
    }

    pub fn wheel(&self) -> f32 {
        self.wheel
    }

    /// In physical pixels.
    pub fn mouse_delta(&self) -> Vec2 {
        self.moved
    }

    fn mouse(&self) -> Option<Vec2> {
        self.mouse
    }
}
