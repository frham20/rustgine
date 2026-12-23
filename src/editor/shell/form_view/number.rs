//! A number: a bar that the mouse drags, and that Ctrl and a click, or a double click,
//! turn into a field.

use super::{FormView, Kind, Sent, ROW};
use crate::editor::ui::form::{Action, Id, Number, Scale};
use component::{input::Input, ActiveTheme as _, Sizable as _, StyledExt as _};
use gpui_kit::{prelude::FluentBuilder as _, *};

/// The number that the mouse holds.
pub struct NumberDrag {
    id: Id,
    number: Number,
    bar: Bounds<Pixels>,
    /// Where the mouse was last, and the value there before it was rounded.
    x: Pixels,
    exact: f64,
}

impl FormView {
    pub fn number(
        &mut self,
        id: Id,
        number: &Number,
        enabled: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        if self.fields.contains_key(&id) {
            let input = self.field(id, Kind::Live, "", "", window, cx);
            return div()
                .on_key_down(self.on_escape(id, cx))
                .child(Input::new(&input).small())
                .into_any_element();
        }
        let dragged = self.drag.as_ref().is_some_and(|drag| drag.id == id);
        // The forms come back a little later.
        let sent = self.numbers.get(&id).copied();
        let value = match sent {
            Some(sent) if dragged || !self.has_seen(sent.count) => sent.value,
            _ => number.value,
        };
        let filled = !matches!(number.scale, Scale::Drag(_));
        let grab = self.grab(id, number.clone(), cx);
        div()
            .relative()
            .h(px(ROW))
            .min_w(px(48.0))
            .overflow_hidden()
            .rounded(cx.theme().radius)
            .bg(cx.theme().secondary)
            .when(enabled && !dragged, |div| {
                div.hover(|style| style.bg(cx.theme().secondary_hover))
            })
            .when(filled, |bar| {
                bar.child(
                    div()
                        .absolute()
                        .left_0()
                        .top_0()
                        .h_full()
                        .w(relative(number.fraction(value) as f32))
                        .bg(cx.theme().primary.opacity(0.35)),
                )
            })
            .child(
                div()
                    .absolute()
                    .size_full()
                    .h_flex()
                    .justify_center()
                    .whitespace_nowrap()
                    .child(number.text(value)),
            )
            .when(enabled, |bar| bar.child(grab))
            .into_any_element()
    }

    /// What takes the mouse over the whole bar, and everywhere while it is held.
    fn grab(&self, id: Id, number: Number, cx: &mut Context<Self>) -> impl IntoElement {
        let this = cx.weak_entity();
        canvas(
            |bounds, window, _| window.insert_hitbox(bounds, HitboxBehavior::Normal),
            move |bar, hitbox, window, _| {
                window.set_cursor_style(CursorStyle::ResizeLeftRight, &hitbox);
                window.on_mouse_event({
                    let this = this.clone();
                    move |event: &MouseDownEvent, phase, window, cx| {
                        let ours = phase == DispatchPhase::Bubble
                            && event.button == MouseButton::Left
                            && hitbox.is_hovered(window);
                        if ours {
                            cx.stop_propagation();
                            let _ = this.update(cx, |this, cx| {
                                this.press_number(id, &number, bar, event, window, cx);
                            });
                        }
                    }
                });
                window.on_mouse_event({
                    let this = this.clone();
                    move |event: &MouseMoveEvent, phase, _, cx| {
                        if phase == DispatchPhase::Capture {
                            let _ = this.update(cx, |this, cx| this.drag_number(id, event, cx));
                        }
                    }
                });
                window.on_mouse_event(move |_: &MouseUpEvent, phase, _, cx| {
                    if phase == DispatchPhase::Capture {
                        let _ = this.update(cx, |this, cx| this.release_number(id, cx));
                    }
                });
            },
        )
        .absolute()
        .size_full()
    }

    fn press_number(
        &mut self,
        id: Id,
        number: &Number,
        bar: Bounds<Pixels>,
        event: &MouseDownEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        window.focus(&self.focus, cx);
        cx.notify();
        if event.modifiers.control || event.click_count == 2 {
            self.drag = None;
            let value = self
                .numbers
                .get(&id)
                .filter(|sent| !self.has_seen(sent.count))
                .map_or(number.value, |sent| sent.value);
            let kind = Kind::Number(number.clone());
            self.field(id, kind, &number.digits(value), "", window, cx);
            return;
        }
        self.hold(Some(id));
        self.drag = Some(NumberDrag {
            id,
            number: number.clone(),
            bar,
            x: event.position.x,
            exact: number.value,
        });
        if matches!(number.scale, Scale::Drag(_)) {
            let (value, count) = (number.value, 0);
            self.numbers.insert(id, Sent { value, count });
        } else {
            self.set_from(event.position.x);
        }
    }

    fn drag_number(&mut self, id: Id, event: &MouseMoveEvent, cx: &mut Context<Self>) {
        let Some(drag) = self.drag.as_mut().filter(|drag| drag.id == id) else {
            return;
        };
        // The button may have come up outside the window.
        if event.pressed_button != Some(MouseButton::Left) {
            self.release_number(id, cx);
            return;
        }
        if let Scale::Drag(step) = drag.number.scale {
            let speed = match (event.modifiers.shift, event.modifiers.alt) {
                (true, _) => 10.0,
                (_, true) => 0.1,
                _ => 1.0,
            };
            let moved = f64::from(f32::from(event.position.x - drag.x));
            drag.x = event.position.x;
            drag.exact =
                (drag.exact + moved * step * speed).clamp(drag.number.min, drag.number.max);
            let value = drag.number.nearest(drag.exact);
            self.set_number(id, value);
        } else {
            self.set_from(event.position.x);
        }
        cx.notify();
    }

    fn release_number(&mut self, id: Id, cx: &mut Context<Self>) {
        if self.drag.take_if(|drag| drag.id == id).is_some() {
            self.hold(None);
            cx.notify();
        }
    }

    /// Gives the number that is held the value under the mouse.
    fn set_from(&mut self, x: Pixels) {
        if let Some(drag) = &self.drag {
            let fraction = (x - drag.bar.left()) / drag.bar.size.width.max(px(1.0));
            let value = drag.number.at(f64::from(fraction));
            self.set_number(drag.id, value);
        }
    }

    fn set_number(&mut self, id: Id, value: f64) {
        if self.numbers.get(&id).is_none_or(|sent| sent.value != value) {
            let count = self.send(id, Action::Number(value));
            self.numbers.insert(id, Sent { value, count });
        }
    }
}
