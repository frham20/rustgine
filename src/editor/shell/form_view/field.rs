//! The fields in which text is typed: the names, and the numbers and the lines that
//! turn into a field.

use super::{FormView, Sent};
use crate::editor::ui::form::{Action, Id, Number};
use component::input::{InputEvent, InputState};
use gpui_kit::*;

/// What becomes of the text.
pub enum Kind {
    /// The engine follows it as it is typed.
    Live,
    /// A search, which the engine follows as it is typed. Enter presses it.
    Search,
    /// The new name of a line.
    Rename,
    /// The value of a number.
    Number(Number),
}

pub struct Field {
    pub input: Entity<InputState>,
    kind: Kind,
    /// The text that the field was last given or gave.
    known: String,
    sent: u64,
    /// Escape was typed.
    cancelled: bool,
    _changes: Subscription,
}

impl FormView {
    /// The field of a control, which holds `text` unless the user is typing in it. The
    /// name of a line, a number and a search take the keys as soon as they show.
    pub fn field(
        &mut self,
        id: Id,
        kind: Kind,
        text: &str,
        hint: &str,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Entity<InputState> {
        if let Some(field) = self.fields.get(&id) {
            let input = field.input.clone();
            let theirs = field.known != text && self.has_seen(field.sent);
            let live = matches!(field.kind, Kind::Live);
            // A text that the engine emptied, like a filter that was cleared, shows at once.
            if live && theirs && (text.is_empty() || !input.focus_handle(cx).is_focused(window)) {
                if let Some(field) = self.fields.get_mut(&id) {
                    text.clone_into(&mut field.known);
                }
                input.update(cx, |input, cx| input.set_value(text.to_owned(), window, cx));
            }
            return input;
        }
        let input = cx.new(|cx| {
            InputState::new(window, cx)
                .placeholder(hint.to_owned())
                .default_value(text.to_owned())
        });
        let changes = cx.subscribe_in(&input, window, move |this, _, event, window, cx| {
            this.follow(id, event, window, cx);
        });
        if !matches!(kind, Kind::Live) {
            // Once it is in the window.
            let input = input.clone();
            window.on_next_frame(move |window, cx| {
                input.update(cx, |input, cx| {
                    input.focus(window, cx);
                    input.select_all(window, cx);
                });
            });
        }
        self.fields.insert(
            id,
            Field {
                input: input.clone(),
                kind,
                known: text.to_owned(),
                sent: 0,
                cancelled: false,
                _changes: changes,
            },
        );
        input
    }

    fn follow(&mut self, id: Id, event: &InputEvent, window: &mut Window, cx: &mut Context<Self>) {
        let Some(field) = self.fields.get(&id) else {
            return;
        };
        let text = field.input.read(cx).value().to_string();
        match event {
            // A search changes nothing that would have to wait for its end.
            InputEvent::Focus if matches!(field.kind, Kind::Search) => {}
            InputEvent::Focus => self.hold(Some(id)),
            InputEvent::Change => {
                if matches!(field.kind, Kind::Live | Kind::Search) && field.known != text {
                    let sent = self.send(id, Action::Text(text.clone()));
                    if let Some(field) = self.fields.get_mut(&id) {
                        (field.known, field.sent) = (text, sent);
                    }
                }
            }
            // The rest follows from the loss of the keys.
            InputEvent::PressEnter { .. } if matches!(field.kind, Kind::Search) => {
                self.send(id, Action::Press);
            }
            InputEvent::PressEnter { .. } => window.focus(&self.focus, cx),
            InputEvent::Blur => {
                self.leave(id, text);
                self.hold(None);
                cx.notify();
            }
        }
    }

    fn leave(&mut self, id: Id, text: String) {
        let Some(field) = self.fields.get_mut(&id) else {
            return;
        };
        let cancelled = std::mem::take(&mut field.cancelled);
        match &field.kind {
            Kind::Search => {}
            Kind::Live => {
                let action = if cancelled {
                    Action::Cancel
                } else {
                    Action::Leave
                };
                let sent = self.send(id, action);
                if let Some(field) = self.fields.get_mut(&id) {
                    field.sent = sent;
                }
            }
            Kind::Rename => {
                let action = if cancelled {
                    Action::Cancel
                } else {
                    Action::Text(text)
                };
                self.send(id, action);
            }
            Kind::Number(number) => {
                let typed = text.trim().replace(',', ".").parse::<f64>().ok();
                let value = typed
                    .filter(|value| value.is_finite() && !cancelled)
                    .map(|value| value.clamp(number.min, number.max));
                self.fields.remove(&id);
                if let Some(value) = value {
                    let count = self.send(id, Action::Number(value));
                    self.numbers.insert(id, Sent { value, count });
                }
            }
        }
    }

    /// What ends the edit of a field without keeping it.
    pub fn on_escape(
        &self,
        id: Id,
        cx: &mut Context<Self>,
    ) -> impl Fn(&KeyDownEvent, &mut Window, &mut App) + 'static {
        let this = cx.weak_entity();
        move |event, window, cx| {
            if event.keystroke.key != "escape" {
                return;
            }
            cx.stop_propagation();
            let _ = this.update(cx, |this, cx| {
                if let Some(field) = this.fields.get_mut(&id) {
                    field.cancelled = true;
                    window.focus(&this.focus, cx);
                }
            });
        }
    }
}
