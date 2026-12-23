//! The whole window: the menu bar, the toolbar, the panels of the workspace, the status
//! bar, and what goes over them.

use super::{
    docks::Docks, form_view::FormView, link::Layouts, view::Viewport, window, Command, Link,
    Places, Shared,
};
use crate::editor::ui::{
    form::{Action, Event, Id, Menu, MenuEntry, Panel, DISMISS},
    Workspace, WORKSPACES,
};
use component::{
    button::{Button, ButtonVariants as _},
    menu::{DropdownMenu as _, PopupMenu, PopupMenuItem},
    status_bar::StatusBar,
    ActiveTheme as _, Sizable as _, StyledExt as _,
};
use gpui_kit::{prelude::FluentBuilder as _, *};
use std::{
    rc::Rc,
    sync::{atomic::Ordering::Relaxed, Arc},
    thread::JoinHandle,
    time::Duration,
};

/// Between two looks at what the engine published.
const POLL_PERIOD: Duration = Duration::from_millis(15);
/// The layouts are looked at once in this many of them.
const LAYOUT_POLLS: u32 = 64;
const DIALOG_WIDTH: f32 = 420.0;
const CALIBRATION_WIDTH: f32 = 440.0;
/// What takes the keys from the engine while it has the focus.
const TYPING: [&str; 4] = ["Input", "PopupMenu", "PopoverContent", DIALOG];
const DIALOG: &str = "EditorDialog";

pub struct Editor {
    shared: Rc<Shared>,
    engine: Option<JoinHandle<()>>,
    docks: Vec<Docks>,
    toolbar: Entity<FormView>,
    dialog: Entity<FormView>,
    calibration: Entity<FormView>,
    /// The view of the game, over the whole window.
    game: Entity<Viewport>,
    dialog_focus: FocusHandle,
    /// Where the corner of the calibration is, and where the mouse holds it.
    calibration_at: Point<Pixels>,
    calibration_grip: Option<Point<Pixels>>,
    /// What was last published, and what was seen of it.
    version: u64,
    playing: bool,
    dialog_open: bool,
    dragging: bool,
    layout_resets: u32,
    layouts: Layouts,
    polls: u32,
    _poll: Task<()>,
}

impl Editor {
    pub fn new(
        link: Arc<Link>,
        engine: Option<JoinHandle<()>>,
        layouts: Layouts,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        super::form_view::init(cx);
        let shared = Shared::new(link);
        let docks = WORKSPACES
            .into_iter()
            .zip(&layouts)
            .map(|(workspace, saved)| Docks::new(workspace, saved.as_deref(), &shared, window, cx))
            .collect();
        let poll = cx.spawn_in(window, async move |this, cx| loop {
            cx.background_executor().timer(POLL_PERIOD).await;
            if this
                .update_in(cx, |this, window, cx| this.poll(window, cx))
                .is_err()
            {
                return;
            }
        });
        let form = |panel, cx: &mut Context<Self>| {
            let shared = shared.clone();
            cx.new(|cx| FormView::new(panel, shared, cx))
        };
        Self {
            engine,
            docks,
            toolbar: cx.new(|cx| FormView::bar(Panel::Toolbar, shared.clone(), cx)),
            dialog: form(Panel::Dialog, cx),
            calibration: form(Panel::Calibration, cx),
            game: cx.new(|cx| Viewport::new(shared.clone(), cx)),
            dialog_focus: cx.focus_handle(),
            calibration_at: point(px(420.0), px(140.0)),
            calibration_grip: None,
            version: 0,
            playing: false,
            dialog_open: false,
            dragging: false,
            layout_resets: 0,
            layouts,
            polls: 0,
            shared,
            _poll: poll,
        }
    }

    /// Follows the engine.
    fn poll(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let link = self.shared.link.clone();
        if link.is_finished() {
            if let Some(engine) = self.engine.take() {
                let _ = engine.join();
            }
            window.remove_window();
            return;
        }
        let typing = window
            .context_stack()
            .iter()
            .any(|context| TYPING.iter().any(|name| context.contains(name)));
        link.typing.store(typing, Relaxed);
        if let Some(text) = link.take_copied() {
            cx.write_to_clipboard(ClipboardItem::new_string(text));
        }
        // A drag that ended elsewhere leaves the view.
        let dragging = cx.has_active_drag();
        if self.dragging && !dragging {
            link.send(Command::HoldModel(None));
        }
        self.dragging = dragging;
        let version = link.version();
        if version != self.version {
            self.version = version;
            let published = link.published();
            let before = self.shared.published.replace(published.clone());
            self.docks_of(published.workspace)
                .follow(&before, &published, cx);
            self.follow(window, cx);
            cx.notify();
        }
        if self.playing && window.is_window_active() {
            // Again when the window comes back to the front.
            window::begin_look(&link);
        }
        self.polls += 1;
        if self.polls.is_multiple_of(LAYOUT_POLLS) {
            self.save_layouts(cx);
        }
    }

    fn follow(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let published = self.shared.published();
        let link = &self.shared.link;
        if published.playing != self.playing {
            self.playing = published.playing;
            link.playing.store(self.playing, Relaxed);
            if self.playing {
                self.game.focus_handle(cx).focus(window, cx);
            } else {
                window::end_look(link);
                self.docks_of(published.workspace).focus_view(window, cx);
            }
        }
        let dialog = published.forms.dialog.is_some();
        if dialog != self.dialog_open {
            self.dialog_open = dialog;
            if dialog {
                window.focus(&self.dialog_focus, cx);
            } else {
                self.docks_of(published.workspace).focus_view(window, cx);
            }
        }
        if published.layout_resets != self.layout_resets {
            self.layout_resets = published.layout_resets;
            self.docks_of(published.workspace).reset(window, cx);
        }
    }

    fn docks_of(&self, workspace: Workspace) -> &Docks {
        &self.docks[workspace as usize]
    }

    fn view_place(&self, cx: &App) -> Option<[f32; 4]> {
        if self.playing {
            self.game.read(cx).place()
        } else {
            let workspace = self.shared.published.borrow().workspace;
            self.docks_of(workspace).view_place(cx)
        }
    }

    /// Hands the layouts to the engine, which keeps the settings file.
    fn save_layouts(&mut self, cx: &App) {
        // The panels that were never shown have no sizes yet.
        let shown = self.shared.published().workspace as usize;
        let state = serde_json::to_string(&self.docks[shown].state(cx)).ok();
        if self.layouts[shown] != state {
            self.layouts[shown] = state;
            let layouts = self.layouts.clone();
            self.shared.link.send(Command::Layouts(layouts));
        }
    }

    fn menu_bar(&self, cx: &mut Context<Self>) -> impl IntoElement {
        let published = self.shared.published();
        let panels = self.docks_of(published.workspace).panels.clone();
        let buttons = published.forms.menus.iter().map(|menu| {
            let (link, menu) = (self.shared.link.clone(), menu.clone());
            // The interface knows best which panels show.
            let panels = if menu.name == "View" {
                panels.clone()
            } else {
                Vec::new()
            };
            Button::new(menu.name)
                .label(menu.name)
                .ghost()
                .small()
                .dropdown_menu(move |popup, _, cx| {
                    let popup = panels.iter().fold(popup, |popup, panel| {
                        let (title, visible) =
                            panel.read_with(cx, |panel, _| (panel.title(), panel.is_visible()));
                        let panel = panel.clone();
                        popup.item(PopupMenuItem::new(title).checked(visible).on_click(
                            move |_, _, cx| {
                                panel.update(cx, |panel, cx| panel.set_visible(!visible, cx));
                            },
                        ))
                    });
                    fill_menu(popup, &menu, &link)
                })
        });
        div()
            .h_flex()
            .flex_none()
            .px_1()
            .gap_0p5()
            .bg(cx.theme().title_bar)
            .children(buttons)
    }

    fn status_bar(&self) -> Option<impl IntoElement> {
        let published = self.shared.published();
        let [left, right] = published.forms.status.clone()?;
        Some(StatusBar::new().left(left).right(right))
    }

    /// The dialog that blocks everything under it.
    fn dialog(&self, title: &'static str, cx: &mut Context<Self>) -> impl IntoElement {
        let link = self.shared.link.clone();
        div()
            .id("dialog")
            .absolute()
            .inset_0()
            .occlude()
            .bg(cx.theme().overlay)
            .v_flex()
            .items_center()
            .justify_center()
            .key_context(DIALOG)
            .track_focus(&self.dialog_focus)
            .on_key_down(move |event, _, cx| {
                if event.keystroke.key == "escape" {
                    link.event(Event {
                        id: DISMISS,
                        action: Action::Press,
                    });
                    cx.stop_propagation();
                }
            })
            .child(
                boxed(cx)
                    .w(px(DIALOG_WIDTH))
                    .max_h(relative(0.9))
                    .bg(cx.theme().popover)
                    .child(div().px_2().pt_3().font_semibold().child(title))
                    .child(self.dialog.clone()),
            )
    }

    /// The patterns of the calibration. The engine draws the patches under the window,
    /// so the box is painted around them.
    fn calibration(&self, cx: &mut Context<Self>) -> impl IntoElement {
        let ground = cx.theme().popover;
        let shared = self.shared.clone();
        let title = div()
            .id("calibration title")
            .flex_none()
            .px_2()
            .py_1p5()
            .cursor_move()
            .font_semibold()
            .child("HDR calibration")
            .on_mouse_down(
                MouseButton::Left,
                cx.listener(|this, event: &MouseDownEvent, _, _| {
                    this.calibration_grip = Some(event.position - this.calibration_at);
                }),
            );
        boxed(cx)
            .id("calibration")
            .absolute()
            .left(self.calibration_at.x)
            .top(self.calibration_at.y)
            .w(px(CALIBRATION_WIDTH))
            .occlude()
            // The box hides the mouse from what is under it, the window included.
            .on_mouse_move(cx.listener(Self::move_calibration))
            .child(
                canvas(
                    |_, _, _| {},
                    move |bounds, _, window, _| {
                        let scale = window.scale_factor();
                        let places = shared.places.borrow();
                        let holes: Vec<Bounds<Pixels>> = places
                            .patches
                            .values()
                            .map(|rect| {
                                let [left, top, right, bottom] = rect.map(|edge| px(edge / scale));
                                Bounds::from_corners(point(left, top), point(right, bottom))
                            })
                            .collect();
                        for piece in around(bounds, &holes) {
                            window.paint_quad(fill(piece, ground));
                        }
                    },
                )
                .absolute()
                .size_full(),
            )
            .child(title)
            .child(self.calibration.clone())
    }

    fn move_calibration(
        &mut self,
        event: &MouseMoveEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(grip) = self.calibration_grip else {
            return;
        };
        if event.pressed_button != Some(MouseButton::Left) {
            self.calibration_grip = None;
            return;
        }
        let (at, room) = (event.position - grip, window.viewport_size());
        let margin = px(40.0);
        self.calibration_at = point(
            at.x.clamp(px(0.0), (room.width - margin).max(px(0.0))),
            at.y.clamp(px(0.0), (room.height - margin).max(px(0.0))),
        );
        cx.notify();
    }
}

fn boxed(cx: &App) -> Div {
    div()
        .v_flex()
        .rounded(cx.theme().radius)
        .border_1()
        .border_color(cx.theme().border)
        .text_color(cx.theme().popover_foreground)
        .text_sm()
}

/// The parts of `whole` that none of `holes` covers. The holes do not overlap.
fn around(whole: Bounds<Pixels>, holes: &[Bounds<Pixels>]) -> Vec<Bounds<Pixels>> {
    let mut edges = vec![whole.top(), whole.bottom()];
    edges.extend(holes.iter().flat_map(|hole| [hole.top(), hole.bottom()]));
    edges.retain(|&edge| edge >= whole.top() && edge <= whole.bottom());
    edges.sort_by(|a, b| f32::from(*a).total_cmp(&f32::from(*b)));
    edges.dedup();
    let mut pieces = Vec::new();
    for band in edges.windows(2) {
        let (top, bottom) = (band[0], band[1]);
        let mut across: Vec<_> = holes
            .iter()
            .filter(|hole| hole.top() <= top && hole.bottom() >= bottom)
            .map(|hole| (hole.left(), hole.right()))
            .collect();
        across.push((whole.right(), whole.right()));
        across.sort_by(|a, b| f32::from(a.0).total_cmp(&f32::from(b.0)));
        let mut left = whole.left();
        for (start, end) in across {
            if start > left {
                pieces.push(Bounds::from_corners(point(left, top), point(start, bottom)));
            }
            left = left.max(end);
        }
    }
    pieces
}

/// Adds the entries of the engine to a menu.
fn fill_menu(popup: PopupMenu, menu: &Menu, link: &Arc<Link>) -> PopupMenu {
    menu.entries.iter().fold(popup, |popup, entry| match entry {
        MenuEntry::Separator => popup.separator(),
        MenuEntry::Item {
            id,
            name,
            shortcut,
            enabled,
            checked,
        } => {
            let (id, link): (Id, _) = (*id, link.clone());
            let (name, shortcut) = (SharedString::from(name.clone()), *shortcut);
            let item = PopupMenuItem::element(move |_, cx| {
                div()
                    .h_flex()
                    .w_full()
                    .gap_6()
                    .justify_between()
                    .child(name.clone())
                    .child(
                        div()
                            .text_xs()
                            .text_color(cx.theme().muted_foreground)
                            .child(shortcut),
                    )
            });
            popup.item(
                item.checked(*checked)
                    .disabled(!*enabled)
                    .on_click(move |_, _, _| {
                        link.event(Event {
                            id,
                            action: Action::Press,
                        });
                    }),
            )
        }
    })
}

impl Render for Editor {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        // This frame says again where the patches are.
        *self.shared.places.borrow_mut() = Places::default();
        let published = self.shared.published();
        let content = if self.playing {
            div().size_full().child(self.game.clone())
        } else {
            let docks = self.docks_of(published.workspace).area.clone();
            let border = cx.theme().border;
            div()
                .v_flex()
                .size_full()
                .child(self.menu_bar(cx))
                .child(
                    div()
                        .flex_none()
                        .w_full()
                        .overflow_hidden()
                        .bg(cx.theme().title_bar)
                        .border_b_1()
                        .border_color(border)
                        .child(self.toolbar.clone()),
                )
                .child(div().flex_1().min_h_0().w_full().child(docks))
                .children(self.status_bar())
                .when(
                    published.forms.panels.contains_key(&Panel::Calibration),
                    |div| div.child(self.calibration(cx)),
                )
                .when_some(published.forms.dialog, |div, title| {
                    div.child(self.dialog(title, cx))
                })
        };
        let (shared, editor) = (self.shared.clone(), cx.weak_entity());
        content
            .relative()
            .on_mouse_move(cx.listener(Self::move_calibration))
            // Goes last, once the views have their places.
            .child(
                canvas(
                    move |_, _, cx| {
                        let mut places = shared.places.borrow().clone();
                        places.view = editor
                            .read_with(cx, |editor, cx| editor.view_place(cx))
                            .ok()
                            .flatten();
                        shared.link.set_places(places);
                    },
                    |_, _, _, _| {},
                )
                .absolute()
                .size_0(),
            )
    }
}
