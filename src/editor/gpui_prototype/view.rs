//! The panel of the 3D view: a hole in the interface, through which the scene shows,
//! that hands the mouse and the keys to the engine.

use super::{
    link::{Link, ViewRect},
    window,
};
use component::dock;
use gpui_kit::*;
use std::sync::{atomic::Ordering::Relaxed, Arc};
use windows::Win32::UI::WindowsAndMessaging::{
    WM_KILLFOCUS, WM_LBUTTONDOWN, WM_LBUTTONUP, WM_MBUTTONDOWN, WM_MBUTTONUP, WM_MOUSEMOVE,
    WM_MOUSEWHEEL, WM_RBUTTONDOWN, WM_RBUTTONUP, WM_SETFOCUS,
};

pub const NAME: &str = "Viewport";
/// The message that the mouse has left, which the `windows` crate keeps with the
/// common controls.
const WM_MOUSELEAVE: u32 = 0x02A3;
/// One notch of the wheel, in a message.
const WHEEL_NOTCH: f32 = 120.0;
const RIGHT: u8 = 2;

pub struct Viewport {
    link: Arc<Link>,
    focus: FocusHandle,
    _focus_changes: [Subscription; 2],
}

/// The bit of a button in `Link::buttons`, and its messages.
fn button_messages(button: MouseButton) -> Option<(u8, u32, u32)> {
    Some(match button {
        MouseButton::Left => (1, WM_LBUTTONDOWN, WM_LBUTTONUP),
        MouseButton::Right => (RIGHT, WM_RBUTTONDOWN, WM_RBUTTONUP),
        MouseButton::Middle => (4, WM_MBUTTONDOWN, WM_MBUTTONUP),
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
    pub fn new(link: Arc<Link>, window: &mut Window, cx: &mut Context<Self>) -> Self {
        let focus = cx.focus_handle();
        let gained = cx.on_focus(&focus, window, |this, _, _| {
            this.link.view_focused.store(true, Relaxed);
            this.link.input(WM_SETFOCUS, 0, 0);
        });
        let lost = cx.on_blur(&focus, window, |this, _, _| {
            this.link.view_focused.store(false, Relaxed);
            this.link.input(WM_KILLFOCUS, 0, 0);
        });
        Self {
            link,
            focus,
            _focus_changes: [gained, lost],
        }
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
            link.view_focused.store(true, Relaxed);
            link.buttons.fetch_or(bit, Relaxed);
            if bit == RIGHT {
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
            if phase != DispatchPhase::Bubble || !hitbox.is_hovered(window) {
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

impl Render for Viewport {
    fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        let (placed, link, focus) = (self.link.clone(), self.link.clone(), self.focus.clone());
        div().size_full().track_focus(&self.focus).child(
            canvas(
                move |bounds, window, _| {
                    let scale = window.scale_factor();
                    let rect: ViewRect =
                        [bounds.left(), bounds.top(), bounds.right(), bounds.bottom()]
                            .map(|edge| f32::from(edge) * scale);
                    placed.set_view(rect);
                    window.insert_hitbox(bounds, HitboxBehavior::Normal)
                },
                move |_, hitbox, window, _| forward_mouse(&link, &focus, &hitbox, window),
            )
            .size_full(),
        )
    }
}

impl Focusable for Viewport {
    fn focus_handle(&self, _: &App) -> FocusHandle {
        self.focus.clone()
    }
}

impl EventEmitter<dock::PanelEvent> for Viewport {}

impl dock::BasePanel for Viewport {
    fn panel_name(&self) -> &'static str {
        NAME
    }

    fn closable(&self, _: &App) -> bool {
        false
    }

    /// Another tab covers the view, or uncovers it.
    fn set_active(&mut self, active: bool, _: &mut Window, cx: &mut Context<Self>) {
        if !active {
            self.link.set_view(ViewRect::default());
        }
        cx.notify();
    }
}

impl dock::Panel for Viewport {
    fn title(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        NAME
    }

    fn inner_padding(&self, _: &App) -> bool {
        false
    }
}
