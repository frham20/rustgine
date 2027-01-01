//! A 3D view: a hole in the interface, through which the picture of the engine shows,
//! that hands it the mouse.

use super::{pixel_rect, window, Link, Shared};
use crate::{
    editor::ui::{camera_mode::CameraMode, Workspace},
    interface::{WHEEL_NOTCH, WM_MOUSELEAVE},
};
use gpui_kit::*;
use std::{
    cell::Cell,
    rc::Rc,
    sync::{atomic::Ordering::Relaxed, Arc},
};
use windows::Win32::UI::WindowsAndMessaging::{
    WM_LBUTTONDOWN, WM_LBUTTONUP, WM_MBUTTONDOWN, WM_MBUTTONUP, WM_MOUSEMOVE, WM_MOUSEWHEEL,
    WM_RBUTTONDOWN, WM_RBUTTONUP,
};

pub(super) const RIGHT: u8 = 2;
pub(super) const MIDDLE: u8 = 4;

pub struct Viewport {
    shared: Rc<Shared>,
    focus: FocusHandle,
    /// Where it was last laid out, in physical pixels.
    place: Rc<Cell<Option<[f32; 4]>>>,
}

/// The bit of a button in `Link::buttons`, and its messages.
fn button_messages(button: MouseButton) -> Option<(u8, u32, u32)> {
    Some(match button {
        MouseButton::Left => (1, WM_LBUTTONDOWN, WM_LBUTTONUP),
        MouseButton::Right => (RIGHT, WM_RBUTTONDOWN, WM_RBUTTONUP),
        MouseButton::Middle => (MIDDLE, WM_MBUTTONDOWN, WM_MBUTTONUP),
        MouseButton::Navigate(_) => return None,
    })
}

/// A place in the window as a mouse message holds it: physical pixels, 16 bits each.
fn packed(at: Point<Pixels>, window: &Window) -> isize {
    let scale = window.scale_factor();
    let pixel = |value: Pixels| (f32::from(value) * scale).round() as i16 as u16 as u32;
    (pixel(at.x) | pixel(at.y) << 16) as i32 as isize
}

impl Viewport {
    pub fn new(shared: Rc<Shared>, cx: &mut Context<Self>) -> Self {
        Self {
            shared,
            focus: cx.focus_handle(),
            place: Rc::default(),
        }
    }

    pub fn place(&self) -> Option<[f32; 4]> {
        self.place.get()
    }
}

/// Takes the mouse over `hitbox`, and everywhere while a button that went down there
/// is held.
fn forward_mouse(link: &Arc<Link>, focus: &FocusHandle, hitbox: &Hitbox, window: &mut Window) {
    window.on_mouse_event({
        let (link, focus, hitbox) = (link.clone(), focus.clone(), hitbox.clone());
        move |event: &MouseDownEvent, phase, window, cx| {
            // A menu or a dialog over the view keeps its clicks.
            if phase != DispatchPhase::Bubble || !hitbox.is_hovered(window) {
                return;
            }
            let Some((bit, down, _)) = button_messages(event.button) else {
                return;
            };
            window.focus(&focus, cx);
            link.buttons.fetch_or(bit, Relaxed);
            let published = link.published();
            let moves_camera = match (published.workspace, published.camera_mode) {
                (Workspace::Scene, CameraMode::Fly) => bit == RIGHT,
                (Workspace::Scene, CameraMode::Orbit) => bit == MIDDLE,
                (Workspace::Biomes | Workspace::Effects, _) => bit == RIGHT || bit == MIDDLE,
                (
                    Workspace::Trees
                    | Workspace::Models
                    | Workspace::Materials
                    | Workspace::Textures,
                    _,
                ) => bit == MIDDLE,
            };
            if moves_camera && !link.looking.load(Relaxed) {
                link.look_button.store(bit, Relaxed);
                window::begin_look(&link);
            }
            link.input(down, 0, packed(event.position, window));
        }
    });
    window.on_mouse_event({
        let link = link.clone();
        move |event: &MouseUpEvent, phase, window, _| {
            let Some((bit, _, up)) = button_messages(event.button) else {
                return;
            };
            if phase == DispatchPhase::Capture && link.buttons.fetch_and(!bit, Relaxed) & bit != 0 {
                link.input(up, 0, packed(event.position, window));
            }
        }
    });
    window.on_mouse_event({
        let (link, hitbox) = (link.clone(), hitbox.clone());
        move |event: &MouseMoveEvent, phase, window, _| {
            if phase != DispatchPhase::Capture {
                return;
            }
            let over = hitbox.is_hovered(window) || link.buttons.load(Relaxed) != 0;
            if over {
                link.input(WM_MOUSEMOVE, 0, packed(event.position, window));
            }
            if link.mouse_over.swap(over, Relaxed) && !over {
                link.input(WM_MOUSELEAVE, 0, 0);
            }
        }
    });
    window.on_mouse_event({
        let (link, hitbox) = (link.clone(), hitbox.clone());
        move |event: &ScrollEvent, phase, window, _| {
            // Not `is_hovered`, which says no from a key press to the next mouse move: the
            // wheel sets the speed of the camera while the keys fly it.
            let over = hitbox.should_handle_scroll(window) || link.buttons.load(Relaxed) != 0;
            if phase != DispatchPhase::Bubble || !over {
                return;
            }
            let lines = match event.delta {
                // Shift turns the wheel sideways, but the camera takes both alike.
                ScrollDelta::Lines(lines) => lines.y + lines.x,
                ScrollDelta::Pixels(pixels) => {
                    f32::from(pixels.y) / f32::from(window.line_height())
                }
            };
            let notches = lines / window::lines_per_notch();
            let turned = (notches * WHEEL_NOTCH).round() as i16 as u16;
            link.input(
                WM_MOUSEWHEEL,
                usize::from(turned) << 16,
                packed(event.position, window),
            );
        }
    });
}

impl Focusable for Viewport {
    fn focus_handle(&self, _: &App) -> FocusHandle {
        self.focus.clone()
    }
}

impl Render for Viewport {
    fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        let place = self.place.clone();
        let (link, focus) = (self.shared.link.clone(), self.focus.clone());
        div().id("view").size_full().track_focus(&self.focus).child(
            canvas(
                move |bounds, window, _| {
                    place.set(Some(pixel_rect(bounds, window)));
                    window.insert_hitbox(bounds, HitboxBehavior::Normal)
                },
                move |_, hitbox, window, _| forward_mouse(&link, &focus, &hitbox, window),
            )
            .size_full(),
        )
    }
}
