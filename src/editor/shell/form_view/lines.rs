//! The lists and the trees. A long one only has elements for the lines that show.

use super::{arrow, help, icons, thumbnails, Dragged, FormView, Kind, ROW};
use crate::editor::{
    shell::menus::fill_context_menu,
    ui::form::{Action, ContextMenu, Drag, Event, Id, Line, LineButton, Takes},
};
use component::{
    button::{Button, ButtonVariants as _},
    input::Input,
    menu::ContextMenuExt as _,
    ActiveTheme as _, Disableable as _, Icon as Symbol, Selectable as _, Sizable as _,
    StyledExt as _,
};
use gpui_kit::{prelude::FluentBuilder as _, *};
use std::ops::Range;

/// The lines from which only a part of the list is built.
const LONG: usize = 80;
/// The lines that are built over and under those that show.
const SPARE: usize = 16;
const INDENT: f32 = 14.0;
/// The side of the square of colour of a line.
const SWATCH: f32 = 12.0;
/// The side of the picture of what a line refers to.
const THUMBNAIL: f32 = 20.0;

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
        let tree = line.open.is_some()
            || line.depth > 0
            || matches!(line.takes, Takes::Entities | Takes::Assets);
        let link = self.shared.link.clone();
        let hover = cx.theme().list_hover;
        let picture = line.picture.map(|picture| {
            Symbol::empty()
                .path(icons::path(picture))
                .small()
                .flex_none()
                .text_color(cx.theme().muted_foreground)
        });
        let swatch = line.swatch.map(|[r, g, b]| {
            div()
                .flex_none()
                .size(px(SWATCH))
                .rounded(px(3.0))
                .border_1()
                .border_color(cx.theme().border)
                .bg(Rgba { r, g, b, a: 1.0 })
        });
        let thumbnail = line
            .thumbnail
            .as_ref()
            .map(|thumbnail| thumbnails::thumbnail(thumbnail, THUMBNAIL, window, cx));
        let buttons: Vec<AnyElement> = line
            .buttons
            .iter()
            .map(|button| self.line_button(id, button))
            .collect();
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
            .children(swatch)
            .children(thumbnail)
            .child(div().flex_1().min_w_0().truncate().child(line.name.clone()))
            .child(
                div()
                    .flex_none()
                    .text_xs()
                    .text_color(cx.theme().muted_foreground)
                    .child(line.detail.clone()),
            )
            .children(buttons)
            .on_click(move |event: &ClickEvent, _, _| {
                let action = if event.click_count() == 2 {
                    Action::DoubleClick
                } else {
                    Action::Press
                };
                link.event(Event { id, action });
            })
            .when(
                !line.help.is_empty() && self.context_menu.is_none(),
                |div| div.tooltip(help(line.help.clone())),
            )
            .when_some(line.drag.clone(), |div, drag| {
                let name = SharedString::from(line.name.clone());
                div.on_drag(drag, move |_, _, window, cx| {
                    cx.stop_propagation();
                    let source = window.window_handle();
                    cx.new(|_| Dragged {
                        name: name.clone(),
                        source,
                    })
                })
            });
        let row = if line.takes != Takes::Nothing {
            self.takes(id, line.takes, row, cx)
        } else {
            row
        };
        match &line.menu {
            Some(menu) => {
                // The line that the menu is about stands out.
                let press = self.sender(id, |_: &MouseDownEvent| Action::Press);
                let row = row.on_mouse_down(MouseButton::Right, press);
                self.with_menu(id, menu, row, cx)
            }
            None => row.into_any_element(),
        }
    }

    /// A button of the line `id`, which does not press the line.
    fn line_button(&self, id: Id, button: &LineButton) -> AnyElement {
        let link = self.shared.link.clone();
        let choice = button.choice;
        let element = Button::new(("line button", choice))
            .ghost()
            .xsmall()
            .icon(Symbol::empty().path(icons::path(button.picture)))
            .accessibility_label(button.help.clone())
            .selected(button.active)
            .disabled(!button.enabled)
            .on_click(move |_: &ClickEvent, _, cx| {
                cx.stop_propagation();
                link.event(Event {
                    id,
                    action: Action::Index(choice),
                });
            });
        div()
            .id(("line button room", choice))
            .flex_none()
            // A click on a button that cannot be used is not one on the line either.
            .on_click(|_, _, cx| cx.stop_propagation())
            .when(self.context_menu.is_none(), |div| {
                div.tooltip(help(button.help.clone()))
            })
            .child(element)
            .into_any_element()
    }

    /// Lets the right button open `menu` on `element`, for the control `id`.
    fn with_menu(
        &self,
        id: Id,
        menu: &ContextMenu,
        element: Stateful<Div>,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let (link, menu) = (self.shared.link.clone(), menu.clone());
        let form = cx.weak_entity();
        element
            .context_menu(move |popup, window, cx| {
                let opened = cx.entity_id();
                let _ = form.update(cx, |form, cx| {
                    form.context_menu = Some(opened);
                    cx.notify();
                });
                let form = form.clone();
                cx.subscribe_self(move |_, _: &DismissEvent, cx| {
                    let _ = form.update(cx, |form, cx| {
                        // Another one may have opened in its place.
                        if form.context_menu == Some(opened) {
                            form.context_menu = None;
                            cx.notify();
                        }
                    });
                })
                .detach();
                fill_context_menu(popup, id, &menu, &link, window, cx)
            })
            .into_any_element()
    }

    /// The height that is left under the rows, where something can be dropped.
    pub fn drop_room(
        &self,
        id: Id,
        takes: Takes,
        menu: Option<&ContextMenu>,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let room = div()
            .id(("room", id))
            .flex_1()
            .w_full()
            .min_h(px(2.0 * ROW))
            .rounded(cx.theme().radius);
        let room = self.takes(id, takes, room, cx);
        match menu {
            Some(menu) => self.with_menu(id, menu, room, cx),
            None => room.into_any_element(),
        }
    }

    /// Lets what `takes` accepts be dropped on `element`, for the control `id`.
    fn takes(&self, id: Id, takes: Takes, element: Stateful<Div>, cx: &App) -> Stateful<Div> {
        let link = self.shared.link.clone();
        let drop_target = cx.theme().drop_target;
        element
            .can_drop(move |dragged, _, _| {
                let drag = dragged.downcast_ref::<Drag>();
                drag.is_some_and(|drag| takes.accepts(drag))
            })
            .drag_over::<Drag>(move |style, _, _, _| style.bg(drop_target))
            .on_drop(move |drag: &Drag, _, _| {
                link.event(Event {
                    id,
                    action: Action::Drop(drag.clone()),
                });
            })
    }
}
