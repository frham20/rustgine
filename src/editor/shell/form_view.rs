//! Shows a form of the engine (`ui::form`) with the controls of GPUI, and sends back
//! what the user does to them.

mod chart;
mod field;
mod gallery;
mod icons;
mod lines;
mod number;
mod thumbnails;

/// Makes room for the pictures of the forms. Goes before the first form shows.
pub fn init(cx: &mut App) {
    icons::init(cx);
    thumbnails::init(cx);
}

use super::{
    help::{help, Dragged},
    pixel_rect, Command, Link, Shared,
};
use crate::editor::ui::form::{
    Action, Candidate, Choice, Control, Event, Form, Id, Item, Panel, Row, Tone, Tool,
};
use chart::{Chart, ChartDrag};
use component::{
    button::Button,
    checkbox::Checkbox,
    color_picker::{ColorPicker, ColorPickerEvent, ColorPickerState},
    input::Input,
    menu::{DropdownMenu as _, PopupMenuItem},
    scroll::{Scrollbar, ScrollbarMode},
    ActiveTheme as _, Disableable as _, Icon as Symbol, Selectable as _, Sizable as _,
    StyledExt as _,
};
use field::{Field, Kind};
use gpui_kit::{prelude::FluentBuilder as _, *};
use number::NumberDrag;
use std::{collections::HashMap, rc::Rc, sync::Arc, time::Duration};

/// The height of a control and of a line of a list.
const ROW: f32 = 24.0;
/// The side of the picture of what a control refers to.
const THUMBNAIL: f32 = 32.0;
/// A colour counts as one edit until it has stood this long.
const COLOR_PAUSE: Duration = Duration::from_millis(700);

/// An entry of the menu of a button, which sends its place among the choices.
fn choice_item(id: Id, index: usize, choice: &Choice, link: &Arc<Link>) -> PopupMenuItem {
    let (link, choice) = (link.clone(), choice.clone());
    let item = PopupMenuItem::element(move |_, cx| {
        div().v_flex().child(choice.name.clone()).child(
            div()
                .text_xs()
                .text_color(cx.theme().muted_foreground)
                .child(choice.help.clone()),
        )
    });
    item.on_click(move |_, _, _| {
        link.event(Event {
            id,
            action: Action::Index(index),
        });
    })
}

/// A value that the user set and that the forms may not show yet.
#[derive(Clone, Copy)]
struct Sent<T> {
    value: T,
    /// The number of the event.
    count: u64,
}

struct Swatch {
    state: Entity<ColorPickerState>,
    sent: Option<u64>,
    /// The colour that the picker was last given or gave.
    known: [f32; 3],
    release: Task<()>,
    _changes: Subscription,
}

impl Swatch {
    fn new(id: Id, color: [f32; 3], window: &mut Window, cx: &mut Context<FormView>) -> Self {
        let state = cx.new(|cx| ColorPickerState::new(window, cx).default_value(hsla_of(color)));
        let changes = cx.subscribe(&state, move |this, _, event, cx| {
            if let ColorPickerEvent::Change(Some(color)) = event {
                this.pick(id, rgb_of(*color), cx);
            }
        });
        Self {
            state,
            sent: None,
            known: color,
            release: Task::ready(()),
            _changes: changes,
        }
    }
}

pub struct FormView {
    panel: Panel,
    shared: Rc<Shared>,
    /// The controls go side by side, as in a toolbar.
    bar: bool,
    focus: FocusHandle,
    scroll: ScrollHandle,
    fields: HashMap<Id, Field>,
    swatches: HashMap<Id, Swatch>,
    numbers: HashMap<Id, Sent<f64>>,
    drag: Option<NumberDrag>,
    /// The curves and gradients that the mouse changed, and the key that it holds.
    charts: HashMap<Id, Sent<Chart>>,
    chart_drag: Option<ChartDrag>,
    /// The scroll of the list to choose from, and its control.
    gallery: Option<(Id, UniformListScrollHandle)>,
    /// The lists that are long enough to show only a part, by their row: where the top
    /// of each is under the top of the form.
    lists: Rc<std::cell::RefCell<HashMap<usize, f32>>>,
    /// The control whose menu is open. Its help would cover the menu.
    unfolded: Option<Id>,
    /// The menu of the right button that is open. No help shows meanwhile: it would cover
    /// the menu.
    context_menu: Option<EntityId>,
}

impl FormView {
    pub fn new(panel: Panel, shared: Rc<Shared>, cx: &mut Context<Self>) -> Self {
        Self {
            panel,
            shared,
            bar: false,
            focus: cx.focus_handle(),
            scroll: ScrollHandle::new(),
            fields: HashMap::new(),
            swatches: HashMap::new(),
            numbers: HashMap::new(),
            drag: None,
            charts: HashMap::new(),
            chart_drag: None,
            gallery: None,
            lists: Rc::default(),
            unfolded: None,
            context_menu: None,
        }
    }

    pub fn bar(panel: Panel, shared: Rc<Shared>, cx: &mut Context<Self>) -> Self {
        Self {
            bar: true,
            ..Self::new(panel, shared, cx)
        }
    }

    pub fn panel(&self) -> Panel {
        self.panel
    }

    fn form(&self) -> Option<Arc<Form>> {
        let published = self.shared.published();
        published.forms.panels.get(&self.panel).cloned()
    }

    fn send(&self, id: Id, action: Action) -> u64 {
        self.shared.link.event(Event { id, action })
    }

    /// Whether the forms answer to that event.
    fn has_seen(&self, count: u64) -> bool {
        self.shared.published.borrow().seen >= count
    }

    fn hold(&self, id: Option<Id>) {
        self.shared.link.send(Command::Hold(id));
    }

    /// What sends `action` for `id`, for the handlers of the controls.
    fn sender<E: 'static>(
        &self,
        id: Id,
        action: impl Fn(&E) -> Action + 'static,
    ) -> impl Fn(&E, &mut Window, &mut App) + 'static {
        let link = self.shared.link.clone();
        move |event, _, _| {
            link.event(Event {
                id,
                action: action(event),
            });
        }
    }

    fn row(
        &mut self,
        index: usize,
        row: &Row,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        if let [Item {
            control: Control::Lines(lines),
            ..
        }] = &row.items[..]
        {
            return self.lines(index, lines, window, cx);
        }
        if let [Item {
            id,
            control: Control::DropRoom { takes, menu },
            ..
        }] = &row.items[..]
        {
            return self.drop_room(*id, *takes, menu.as_ref(), cx);
        }
        let label = row.label.as_ref().map(|label| {
            div()
                .flex_none()
                .w(px(row.column))
                .truncate()
                .child(label.clone())
        });
        let mut line = div().h_flex().gap_1p5().min_h(px(ROW)).children(label);
        // A form that is too long scrolls: its rows keep their height.
        line = line.flex_none().when(!self.bar, |line| line.w_full());
        for (at, item) in row.items.iter().enumerate() {
            let control = self.control((index, at), item, window, cx);
            line = line.child(control);
        }
        line.into_any_element()
    }

    /// A control, with its help. `place` is its row and its place in it.
    fn control(
        &mut self,
        place: (usize, usize),
        item: &Item,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let (id, enabled) = (item.id, item.enabled);
        // The control takes the width that is left.
        let mut wide = !self.bar;
        let element = match &item.control {
            Control::Text {
                text,
                tone,
                wrapped,
            } => {
                wide &= *wrapped;
                div()
                    .when(!*wrapped, |div| div.whitespace_nowrap())
                    .text_color(match tone {
                        Tone::Plain => cx.theme().foreground,
                        Tone::Dim => cx.theme().muted_foreground,
                        Tone::Warning => cx.theme().warning,
                    })
                    .child(text.clone())
                    .into_any_element()
            }
            Control::Separator(title) => {
                let line = || div().flex_1().h(px(1.0)).bg(cx.theme().border);
                div()
                    .h_flex()
                    .gap_2()
                    .when(!title.is_empty(), |div| {
                        div.child(line().flex_none().w_2()).child(title.clone())
                    })
                    .child(line())
                    .into_any_element()
            }
            Control::Space => {
                wide = false;
                div().w_3().into_any_element()
            }
            Control::Section { title, open } => self.section(id, title, *open, cx),
            Control::Button {
                name,
                wide: whole,
                active,
                picture,
            } => {
                wide &= *whole;
                let button = Button::new(("button", id))
                    .small()
                    .selected(*active)
                    .when(*active, |button| button.border_color(cx.theme().primary))
                    .disabled(!enabled)
                    .on_click(self.sender(id, |_: &ClickEvent| Action::Press));
                match picture {
                    Some(picture) => button
                        .icon(Symbol::empty().path(icons::path(*picture)))
                        .accessibility_label(name.clone()),
                    None => button.label(name.clone()),
                }
                .when(*whole, |button| button.w_full())
                .into_any_element()
            }
            Control::Check(on) => {
                // A box is as wide as it looks: what shares its row has the rest.
                wide = false;
                Checkbox::new(("check", id))
                    .checked(*on)
                    .disabled(!enabled)
                    .on_click(self.sender(id, |_: &bool| Action::Press))
                    .into_any_element()
            }
            Control::Number(number) => self.number(id, number, enabled, window, cx),
            Control::Field { text, hint } => {
                let input = self.field(id, Kind::Live, text, hint, window, cx);
                Input::new(&input)
                    .small()
                    .disabled(!enabled)
                    .into_any_element()
            }
            Control::Choice { names, current } => self.choice(id, names, *current, enabled, cx),
            Control::Reference(shown) => self.reference(id, shown, enabled, window, cx),
            Control::Search(text) => {
                let input = self.field(id, Kind::Search, text, "Filter", window, cx);
                Input::new(&input).small().into_any_element()
            }
            Control::Gallery {
                items,
                current,
                total,
                tall,
            } => self.gallery(id, items, *current, *total, *tall, cx),
            Control::Color(color) => self.color(id, *color, window, cx),
            Control::Curve { keys, top, most } => self.curve(id, keys, [*top, *most], enabled, cx),
            Control::Gradient { keys, picked } => self.gradient(id, keys, *picked, enabled, cx),
            Control::Tools { tools, side } => self.tools(id, tools, *side, enabled, cx),
            Control::Menu { name, choices } => {
                wide = false;
                self.menu(id, name, choices, enabled, cx)
            }
            Control::Progress(fraction) => div()
                .h_1p5()
                .rounded_full()
                .bg(cx.theme().muted)
                .child(
                    div()
                        .h_full()
                        .w(relative(fraction.clamp(0.0, 1.0)))
                        .rounded_full()
                        .bg(cx.theme().primary),
                )
                .into_any_element(),
            // A list that shares its row with something else.
            Control::Lines(lines) => self.lines(place.0, lines, window, cx),
            Control::DropRoom { takes, menu } => self.drop_room(id, *takes, menu.as_ref(), cx),
            Control::Patch(room) => {
                wide = false;
                self.patch(id, *room)
            }
            Control::ScrollStart => div().into_any_element(),
        };
        div()
            .id(("item", place.0 * 64 + place.1))
            .when(wide, |div| div.flex_1().min_w_0())
            .when(!wide, |div| div.flex_none())
            .when(!enabled, |div| div.opacity(0.5))
            .when(
                !item.help.is_empty() && self.unfolded != Some(id) && self.context_menu.is_none(),
                |div| div.tooltip(help(item.help.clone())),
            )
            .child(element)
            .into_any_element()
    }

    fn section(&self, id: Id, title: &str, open: bool, cx: &App) -> AnyElement {
        div()
            .id(("section", id))
            .h_flex()
            .gap_1()
            .h(px(ROW))
            .mt_1()
            .px_1()
            .rounded(cx.theme().radius)
            .bg(cx.theme().secondary)
            .hover(|style| style.bg(cx.theme().secondary_hover))
            .on_click(self.sender(id, |_: &ClickEvent| Action::Toggle))
            .child(arrow(open))
            .child(title.to_owned())
            .into_any_element()
    }

    fn choice(
        &self,
        id: Id,
        names: &[String],
        current: usize,
        enabled: bool,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let shown = names.get(current).cloned().unwrap_or_default();
        let names: Rc<[SharedString]> = names.iter().cloned().map(SharedString::from).collect();
        let link = self.shared.link.clone();
        let button = Button::new(("choice", id))
            .small()
            .outline()
            .disabled(!enabled)
            .child(
                div()
                    .h_flex()
                    .flex_1()
                    .min_w_0()
                    .gap_1()
                    .justify_between()
                    .child(div().truncate().child(shown))
                    .child(
                        Symbol::empty()
                            .path("icons/chevron-down.svg")
                            .xsmall()
                            .text_color(cx.theme().muted_foreground),
                    ),
            )
            .when(!self.bar, |button| button.w_full());
        button
            .dropdown_menu(move |menu, _, _| {
                names
                    .iter()
                    .enumerate()
                    .fold(menu.scrollable(true), |menu, (index, name)| {
                        let link = link.clone();
                        menu.item(
                            PopupMenuItem::new(name.clone())
                                .checked(index == current)
                                .on_click(move |_, _, _| {
                                    link.event(Event {
                                        id,
                                        action: Action::Index(index),
                                    });
                                }),
                        )
                    })
            })
            .on_open_change(self.unfold(id, cx))
            .into_any_element()
    }

    /// What a control refers to, and the button with three dots that changes it.
    fn reference(
        &self,
        id: Id,
        shown: &Candidate,
        enabled: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let thumbnail = shown
            .thumbnail
            .as_ref()
            .map(|thumbnail| thumbnails::thumbnail(thumbnail, THUMBNAIL, window, cx));
        let picture = shown.picture.map(|picture| {
            Symbol::empty()
                .path(icons::path(picture))
                .small()
                .flex_none()
                .text_color(cx.theme().muted_foreground)
        });
        let name = div()
            .h_flex()
            .flex_1()
            .min_w_0()
            .h(px(ROW))
            .gap_1()
            .px_2()
            .rounded(cx.theme().radius)
            .border_1()
            .border_color(cx.theme().border)
            .children(picture)
            .child(div().truncate().child(shown.name.clone()));
        let choose = Button::new(("reference", id))
            .small()
            .outline()
            .icon(Symbol::empty().path("icons/ellipsis.svg"))
            .accessibility_label("Choose")
            .disabled(!enabled)
            .on_click(self.sender(id, |_: &ClickEvent| Action::Press));
        div()
            .h_flex()
            .gap_1()
            .children(thumbnail)
            .child(name)
            .child(choose)
            .into_any_element()
    }

    fn menu(
        &self,
        id: Id,
        name: &str,
        choices: &[Choice],
        enabled: bool,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let link = self.shared.link.clone();
        let choices: Rc<[Choice]> = choices.into();
        Button::new(("menu", id))
            .small()
            .label(name.to_owned())
            .dropdown_caret(true)
            .disabled(!enabled)
            .dropdown_menu(move |menu, window, cx| {
                let mut menu = menu;
                let mut start = 0;
                for run in choices.chunk_by(|a, b| !a.group.is_empty() && a.group == b.group) {
                    let group = run[0].group;
                    if group.is_empty() {
                        menu = menu.item(choice_item(id, start, &run[0], &link));
                    } else {
                        let (run, link) = (run.to_vec(), link.clone());
                        menu = menu.submenu(group, window, cx, move |menu, _, _| {
                            (run.iter().enumerate()).fold(menu, |menu, (at, choice)| {
                                menu.item(choice_item(id, start + at, choice, &link))
                            })
                        });
                    }
                    start += run.len();
                }
                menu
            })
            .on_open_change(self.unfold(id, cx))
            .into_any_element()
    }

    /// Notes whether the menu of `id` is open.
    fn unfold(
        &self,
        id: Id,
        cx: &mut Context<Self>,
    ) -> impl Fn(&bool, &mut Window, &mut App) + 'static {
        let form = cx.weak_entity();
        move |open, _, cx| {
            let _ = form.update(cx, |form, cx| {
                if *open {
                    form.unfolded = Some(id);
                } else if form.unfolded == Some(id) {
                    form.unfolded = None;
                }
                cx.notify();
            });
        }
    }

    /// Buttons that share the width, on as many rows as they need.
    fn tools(&self, id: Id, tools: &[Tool], side: f32, enabled: bool, cx: &App) -> AnyElement {
        // A low button has its name beside its icon, or no name at all in a bar.
        let tall = side >= 2.0 * ROW;
        let picture = if tall { side - 28.0 } else { side - 10.0 };
        let buttons = tools.iter().enumerate().map(|(index, tool)| {
            let icon = tool
                .icon
                .and_then(|icon| icons::image(icon, cx))
                .map(|image| img(image).flex_none().size(px(picture)));
            let named = !self.bar || icon.is_none();
            let button = div()
                .id((ElementId::from(("tool", id)), index.to_string()))
                .h(px(side))
                .px_2()
                .gap_1()
                .map(|div| if tall { div.v_flex() } else { div.h_flex() })
                .items_center()
                .justify_center()
                .rounded(cx.theme().radius)
                .border_1()
                .border_color(if tool.active {
                    cx.theme().primary
                } else {
                    cx.theme().border
                })
                .bg(if tool.active {
                    cx.theme().secondary_active
                } else {
                    cx.theme().secondary
                })
                .text_xs()
                .whitespace_nowrap()
                .children(icon)
                .when(named, |div| div.child(tool.name.clone()))
                .when(enabled, |div| {
                    div.hover(|style| style.bg(cx.theme().secondary_hover))
                        .on_click(self.sender(id, move |_: &ClickEvent| Action::Index(index)))
                })
                .when(!tool.help.is_empty(), |div| {
                    div.tooltip(help(tool.help.clone()))
                });
            if self.bar {
                button.flex_none()
            } else {
                // Never narrower than its name.
                let button = if tall {
                    button.flex_1()
                } else {
                    button.flex_auto()
                };
                button.px_1().min_w(px(side.min(54.0)))
            }
        });
        div()
            .h_flex()
            .flex_wrap()
            .gap_1()
            .children(buttons)
            .into_any_element()
    }

    fn color(
        &mut self,
        id: Id,
        color: [f32; 3],
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let seen = self.shared.published.borrow().seen;
        let swatch = self
            .swatches
            .entry(id)
            .or_insert_with(|| Swatch::new(id, color, window, cx));
        let state = swatch.state.clone();
        if swatch.known != color && swatch.sent.is_none_or(|count| seen >= count) {
            swatch.known = color;
            state.update(cx, |state, cx| state.set_value(hsla_of(color), window, cx));
        }
        ColorPicker::new(&state).small().into_any_element()
    }

    fn pick(&mut self, id: Id, color: [f32; 3], cx: &mut Context<Self>) {
        let Some(swatch) = self.swatches.get_mut(&id) else {
            return;
        };
        // The picker also tells of the colour that it was given.
        let near = |(a, b): (f32, f32)| (a - b).abs() < 0.5 / 255.0;
        if swatch.known.into_iter().zip(color).all(near) {
            return;
        }
        swatch.known = color;
        self.hold(Some(id));
        let count = self.send(id, Action::Color(color));
        let release = cx.spawn(async move |this, cx| {
            cx.background_executor().timer(COLOR_PAUSE).await;
            let _ = this.update(cx, |this, _| this.hold(None));
        });
        if let Some(swatch) = self.swatches.get_mut(&id) {
            swatch.sent = Some(count);
            swatch.release = release;
        }
    }

    /// Room that shows what the engine draws under the interface.
    fn patch(&self, id: Id, [width, height]: [f32; 2]) -> AnyElement {
        let shared = self.shared.clone();
        canvas(
            move |bounds, window, _| {
                let rect = pixel_rect(bounds, window);
                shared.places.borrow_mut().patches.insert(id, rect);
            },
            |_, _, _, _| {},
        )
        .w(px(width))
        .h(px(height))
        .into_any_element()
    }
}

/// The arrow of what opens and closes.
fn arrow(open: bool) -> Symbol {
    Symbol::empty()
        .path(if open {
            "icons/chevron-down.svg"
        } else {
            "icons/chevron-right.svg"
        })
        .xsmall()
}

fn hsla_of([r, g, b]: [f32; 3]) -> Hsla {
    Rgba { r, g, b, a: 1.0 }.into()
}

fn rgb_of(color: Hsla) -> [f32; 3] {
    let Rgba { r, g, b, .. } = color.into();
    [r, g, b]
}

impl Render for FormView {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let form = self.form().unwrap_or_default();
        self.forget(&form);
        let mut rows: Vec<AnyElement> = form
            .iter()
            .enumerate()
            .map(|(index, row)| self.row(index, row, window, cx))
            .collect();
        let pinned = form.iter().position(|row| {
            let mut controls = row.items.iter().map(|item| &item.control);
            controls.any(|control| *control == Control::ScrollStart)
        });
        let base = div()
            .id("form")
            .track_focus(&self.focus)
            .text_sm()
            .text_color(cx.theme().foreground);
        if self.bar {
            return base.h_flex().px_1p5().gap_1p5().py_1().children(rows);
        }
        let Some(pinned) = pinned else {
            return base
                .v_flex()
                .size_full()
                .overflow_y_scroll()
                .track_scroll(&self.scroll)
                .p_2()
                .gap_1()
                .children(rows);
        };
        let below = rows.split_off(pinned + 1);
        // The mark itself takes no room.
        rows.pop();
        let scrolled = div()
            .id("scrolled")
            .v_flex()
            .size_full()
            .overflow_y_scroll()
            .track_scroll(&self.scroll)
            .px_2()
            .pb_2()
            // The scrollbar is over the right edge.
            .pr(Scrollbar::width())
            .gap_1()
            .children(below);
        // It shows at all times, whatever the system says of scrollbars.
        let scrollbar = Scrollbar::vertical(&self.scroll)
            .mode(ScrollbarMode::Always)
            .viewport_from_layout();
        base.v_flex()
            .size_full()
            .child(
                div()
                    .v_flex()
                    .flex_none()
                    .p_2()
                    .pb_1()
                    .gap_1()
                    .children(rows),
            )
            .child(
                div()
                    .relative()
                    .flex_1()
                    .min_h_0()
                    .child(scrolled)
                    .child(div().absolute().inset_0().child(scrollbar)),
            )
    }
}

impl FormView {
    /// Drops what was kept for the controls that are no longer in the form.
    fn forget(&mut self, form: &Form) {
        if self.fields.is_empty() && self.swatches.is_empty() && self.numbers.is_empty() {
            return;
        }
        let mut shown = std::collections::HashSet::new();
        for item in form.iter().flat_map(|row| &row.items) {
            shown.insert(item.id);
            if let Control::Lines(lines) = &item.control {
                shown.extend(
                    lines
                        .iter()
                        .filter(|line| line.renaming)
                        .map(|line| line.id),
                );
            }
        }
        let gone = self.fields.keys().any(|id| !shown.contains(id));
        self.fields.retain(|id, _| shown.contains(id));
        self.swatches.retain(|id, _| shown.contains(id));
        self.numbers.retain(|id, _| shown.contains(id));
        if gone {
            // Nothing tells that a field lost the keys if it went with them.
            self.hold(None);
        }
    }
}

impl Focusable for FormView {
    fn focus_handle(&self, _: &App) -> FocusHandle {
        self.focus.clone()
    }
}
