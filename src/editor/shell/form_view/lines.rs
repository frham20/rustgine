//! The lists and the trees. A long one only has elements for the lines that show.

use super::{arrow, help, icons, Dragged, FormView, Kind, ROW};
use crate::editor::ui::form::{Action, Drag, Event, Id, Line};
use component::{input::Input, ActiveTheme as _, Icon as Symbol, Sizable as _, StyledExt as _};
use gpui_kit::{prelude::FluentBuilder as _, *};
use std::ops::Range;

/// The lines from which only a part of the list is built.
const LONG: usize = 80;
/// The lines that are built over and under those that show.
const SPARE: usize = 16;
const INDENT: f32 = 14.0;

impl FormView {
    /// `row` is the place of the list in the form.
    pub fn lines(
        &mut self,
        row: usize,
        lines: &[Line],
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let shown = self.shown_lines(row, lines.len());
        let (above, below) = (shown.start, lines.len() - shown.end);
        let gap = |lines: usize| div().flex_none().h(px(ROW * lines as f32));
        let elements: Vec<AnyElement> = lines[shown]
            .iter()
            .map(|line| self.line(line, window, cx))
            .collect();
        let list = div()
            .relative()
            .v_flex()
            .w_full()
            .flex_none()
            .child(gap(above))
            .children(elements)
            .child(gap(below));
        if lines.len() < LONG {
            return list.into_any_element();
        }
        // The next frame needs to know where the list is.
        let (lists, scroll) = (self.lists.clone(), self.scroll.clone());
        list.child(
            canvas(
                move |bounds, window, _| {
                    let top = f32::from(bounds.top() - scroll.bounds().top() - scroll.offset().y);
                    let before = lists.borrow_mut().insert(row, top);
                    if before.is_none_or(|before| (before - top).abs() > ROW) {
                        window.on_next_frame(|window, _| window.refresh());
                    }
                },
                |_, _, _, _| {},
            )
            .absolute()
            .top_0()
            .w_full()
            .h(px(1.0)),
        )
        .into_any_element()
    }

    fn shown_lines(&self, row: usize, count: usize) -> Range<usize> {
        if count < LONG {
            return 0..count;
        }
        let top = self.lists.borrow().get(&row).copied().unwrap_or(0.0);
        let hidden = -f32::from(self.scroll.offset().y) - top;
        let height = f32::from(self.scroll.bounds().size.height);
        let first = ((hidden / ROW).max(0.0) as usize).saturating_sub(SPARE);
        let last = ((hidden + height) / ROW).max(0.0) as usize + SPARE;
        first.min(count)..last.clamp(first, count)
    }

    fn line(&mut self, line: &Line, window: &mut Window, cx: &mut Context<Self>) -> AnyElement {
        let id = line.id;
        let indent = INDENT * f32::from(line.depth);
        if line.renaming {
            let input = self.field(id, Kind::Rename, &line.name, "", window, cx);
            return div()
                .flex_none()
                .h(px(ROW))
                .pl(px(indent + INDENT))
                .on_key_down(self.on_escape(id, cx))
                .child(Input::new(&input).xsmall())
                .into_any_element();
        }
        // Every row of a tree leaves room for the arrow.
        let toggle = line.open.map(|open| {
            div()
                .id("toggle")
                .flex_none()
                .size(px(INDENT))
                .child(arrow(open))
                .on_click(self.sender(id, |_: &ClickEvent| Action::Toggle))
        });
        let tree = line.open.is_some() || line.depth > 0 || line.takes_entities;
        let link = self.shared.link.clone();
        let hover = cx.theme().list_hover;
        let picture = line.picture.map(|picture| {
            Symbol::empty()
                .path(icons::path(picture))
                .small()
                .flex_none()
                .text_color(cx.theme().muted_foreground)
        });
        let row = div()
            .id(("line", id))
            .h_flex()
            .flex_none()
            .h(px(ROW))
            .w_full()
            .pl(px(indent + 4.0))
            .pr_1p5()
            .gap_1()
            .rounded(cx.theme().radius)
            .when(line.selected, |div| div.bg(cx.theme().list_active))
            .when(!line.selected, |div| div.hover(|style| style.bg(hover)))
            .when(tree, |row| {
                row.child(
                    toggle.unwrap_or_else(|| div().id("no toggle").flex_none().size(px(INDENT))),
                )
            })
            .children(picture)
            .child(div().flex_1().min_w_0().truncate().child(line.name.clone()))
            .child(
                div()
                    .flex_none()
                    .text_xs()
                    .text_color(cx.theme().muted_foreground)
                    .child(line.detail.clone()),
            )
            .on_click(move |event: &ClickEvent, _, _| {
                let action = if event.click_count() == 2 {
                    Action::DoubleClick
                } else {
                    Action::Press
                };
                link.event(Event { id, action });
            })
            .when(!line.help.is_empty(), |div| {
                div.tooltip(help(line.help.clone()))
            })
            .when_some(line.drag, |div, drag| {
                let name = SharedString::from(line.name.clone());
                div.on_drag(drag, move |_, _, _, cx| {
                    cx.stop_propagation();
                    cx.new(|_| Dragged(name.clone()))
                })
            });
        if line.takes_entities {
            self.takes_entities(id, row, cx).into_any_element()
        } else {
            row.into_any_element()
        }
    }

    /// The height that is left under the rows, where entities can be dropped.
    pub fn drop_room(&self, id: Id, cx: &App) -> AnyElement {
        let room = div()
            .id(("room", id))
            .flex_1()
            .w_full()
            .min_h(px(2.0 * ROW))
            .rounded(cx.theme().radius);
        self.takes_entities(id, room, cx).into_any_element()
    }

    /// Lets entities be dropped on `element`, for the control `id`.
    fn takes_entities(&self, id: Id, element: Stateful<Div>, cx: &App) -> Stateful<Div> {
        let link = self.shared.link.clone();
        let drop_target = cx.theme().drop_target;
        element
            .can_drop(|dragged, _, _| {
                matches!(dragged.downcast_ref::<Drag>(), Some(Drag::Entity(_)))
            })
            .drag_over::<Drag>(move |style, _, _, _| style.bg(drop_target))
            .on_drop(move |drag: &Drag, _, _| {
                link.event(Event {
                    id,
                    action: Action::Drop(*drag),
                });
            })
    }
}
