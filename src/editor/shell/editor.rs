//! A whole window, that of the scene or that of the Asset Library: the menu bar, the
//! toolbar, the panels, the status bar, and what goes over them.

use super::{
    docks::Docks, form_view::FormView, link::Layouts, open_library, view::Viewport, window,
    Command, Link, Places, Shared,
};
use crate::editor::{
    assets::Asset,
    ui::{
        drop_asset::HeldAsset,
        form::{Action, Drag, Event, Id, Menu, MenuEntry, Panel, DISMISS},
        Workspace,
    },
};
use component::{
    button::{Button, ButtonVariants as _},
    h_resizable,
    menu::{DropdownMenu as _, PopupMenu, PopupMenuItem},
    resizable_panel,
    status_bar::StatusBar,
    ActiveTheme as _, ResizableState, Sizable as _, StyledExt as _,
};
use gpui_kit::{prelude::FluentBuilder as _, *};
use std::{
    cell::RefCell,
    rc::Rc,
    sync::{atomic::Ordering::Relaxed, Arc},
    thread::JoinHandle,
    time::Duration,
};
use windows::Win32::Foundation::HWND;

/// Between two looks at what the engine published.
const POLL_PERIOD: Duration = Duration::from_millis(15);
/// The layouts are looked at once in this many of them.
const LAYOUT_POLLS: u32 = 64;
const DIALOG_WIDTH: f32 = 420.0;
const CALIBRATION_WIDTH: f32 = 440.0;
/// The width of the tree of the assets, as it opens at first, and its ends.
const ASSETS_WIDTH: f32 = 280.0;
const ASSETS_WIDTHS: [f32; 2] = [200.0, 700.0];
/// What takes the keys from the engine while it has the focus.
const TYPING: [&str; 4] = ["Input", "PopupMenu", "PopoverContent", DIALOG];
const DIALOG: &str = "EditorDialog";

/// What the main window has for the interface alone.
#[derive(Clone)]
pub struct MainWindow {
    pub hwnd: HWND,
    pub link: Arc<Link>,
    /// Both windows write their part of them.
    pub layouts: Rc<RefCell<Layouts>>,
    /// The window of the Asset Library, which may have been closed.
    pub library: Rc<RefCell<Option<LibraryWindow>>>,
}

/// The window of the Asset Library, as the main one knows it.
pub struct LibraryWindow {
    pub hwnd: HWND,
    pub link: Arc<Link>,
}

/// Which window it is.
pub enum Role {
    Main {
        engine: Option<JoinHandle<()>>,
        /// The Asset Library is being opened.
        opening: bool,
        /// How many times it was asked for, as far as this has followed.
        requests: u32,
    },
    Library(Box<LibraryRole>),
}

impl Role {
    pub fn main(engine: Option<JoinHandle<()>>) -> Self {
        Self::Main {
            engine,
            opening: false,
            requests: 0,
        }
    }
}

pub struct LibraryRole {
    hwnd: HWND,
    assets: Entity<FormView>,
    /// The tree of the assets and the rest, side by side.
    columns: Entity<ResizableState>,
    /// The asset that is dragged.
    carried: Option<Asset>,
    /// The main window was last told that it is over it.
    over: bool,
}

pub struct Editor {
    shared: Rc<Shared>,
    main: MainWindow,
    role: Role,
    /// One for each workspace of the window.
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
    layout_resets: u32,
    polls: u32,
    _poll: Task<()>,
}

impl Editor {
    /// The window of the scene.
    pub fn new(
        main: MainWindow,
        engine: Option<JoinHandle<()>>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        super::form_view::init(cx);
        let shared = Shared::new(main.link.clone());
        let role = Role::main(engine);
        Self::with_role(role, &[Workspace::Scene], main, shared, window, cx)
    }

    /// The window of the Asset Library.
    pub fn library(
        main: MainWindow,
        hwnd: HWND,
        link: Arc<Link>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        let shared = Shared::new(link);
        let role = Role::Library(Box::new(LibraryRole {
            hwnd,
            assets: cx.new(|cx| FormView::new(Panel::Assets, shared.clone(), cx)),
            columns: cx.new(|_| ResizableState::default()),
            carried: None,
            over: false,
        }));
        let kinds = [Workspace::Trees, Workspace::Biomes, Workspace::Models];
        Self::with_role(role, &kinds, main, shared, window, cx)
    }

    fn with_role(
        role: Role,
        workspaces: &[Workspace],
        main: MainWindow,
        shared: Rc<Shared>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        let width = docks_width(&role, &main, window);
        let layouts = main.layouts.borrow().clone();
        let docks = workspaces
            .iter()
            .map(|&workspace| {
                let saved = layouts.panels[workspace as usize].as_deref();
                Docks::new(workspace, saved, width, &shared, window, cx)
            })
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
            main,
            role,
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
            layout_resets: 0,
            polls: 0,
            shared,
            _poll: poll,
        }
    }

    /// Follows the engine.
    fn poll(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let link = self.shared.link.clone();
        if link.is_finished() {
            if let Role::Main { engine, .. } = &mut self.role {
                if let Some(engine) = engine.take() {
                    let _ = engine.join();
                }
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
        self.follow_drag(window, cx);
        let version = link.version();
        if version != self.version {
            self.version = version;
            let published = link.published();
            let before = self.shared.published.replace(published.clone());
            self.docks_of(published.workspace)
                .follow(&before, &published, cx);
            if let Role::Library(library) = &self.role {
                let same = before.forms.panels.get(&Panel::Assets)
                    == published.forms.panels.get(&Panel::Assets);
                if !same || before.seen != published.seen {
                    library.assets.update(cx, |_, cx| cx.notify());
                }
            }
            self.follow(window, cx);
            self.follow_library(published.library_requests, cx);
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
            let width = docks_width(&self.role, &self.main, window);
            self.docks_of(published.workspace).reset(width, window, cx);
        }
    }

    /// Opens the window of the Asset Library each time that it is asked for, or brings it to
    /// the front.
    fn follow_library(&mut self, asked: u32, cx: &mut Context<Self>) {
        let Role::Main {
            opening, requests, ..
        } = &mut self.role
        else {
            return;
        };
        if *requests == asked || *opening {
            return;
        }
        *requests = asked;
        if let Some(library) = &*self.main.library.borrow() {
            if !library.link.is_finished() {
                window::raise(library.hwnd, cx);
                return;
            }
        }
        *opening = true;
        let opened = open_library(self.main.clone(), cx);
        cx.spawn(async move |this, cx| {
            if let Err(error) = opened.await {
                eprintln!("The Asset Library could not open: {error}");
            }
            let _ = this.update(cx, |this, _| {
                if let Role::Main { opening, .. } = &mut this.role {
                    *opening = false;
                }
            });
        })
        .detach();
    }

    /// Tells the engine where the asset that is dragged out of the library is over the main
    /// window, which gets no message of the mouse meanwhile.
    fn carry(&mut self, dropped: bool, cx: &App) {
        let Role::Library(library) = &mut self.role else {
            return;
        };
        let main = self.main.link.published();
        let blocked = main.playing || main.forms.dialog.is_some();
        let held = library
            .carried
            .clone()
            .zip(window::mouse_in(self.main.hwnd).filter(|_| !blocked))
            .map(|(asset, at)| HeldAsset { asset, at, dropped });
        let over = held.is_some();
        if over || library.over {
            self.main.link.send(Command::HoldAsset(held));
        }
        library.over = over && !dropped;
        if dropped {
            library.carried = None;
            // The keys go to the scene, for Undo, unless this would hide the library.
            if over && !window::overlap(library.hwnd, self.main.hwnd) {
                window::raise(self.main.hwnd, cx);
            }
        }
    }

    fn drop_carried(&mut self, cx: &App) {
        if matches!(&self.role, Role::Library(library) if library.carried.is_some()) {
            self.carry(true, cx);
        }
    }

    /// Ends the drag of an asset that Escape cancels, or that ended elsewhere.
    fn follow_drag(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Role::Library(library) = &mut self.role else {
            return;
        };
        if library.carried.is_none() {
            return;
        }
        if window::is_escape_down() {
            cx.stop_active_drag(window);
        }
        if !cx.has_active_drag() {
            library.carried = None;
            self.carry(false, cx);
        }
    }

    fn docks_of(&self, workspace: Workspace) -> &Docks {
        // The engine has not said yet which one it is when the window opens.
        self.docks
            .iter()
            .find(|docks| docks.workspace == workspace)
            .unwrap_or(&self.docks[0])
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
        let docks = self.docks_of(self.shared.published().workspace);
        let state = serde_json::to_string(&docks.state(cx)).ok();
        let mut layouts = self.main.layouts.borrow_mut();
        let before = layouts.clone();
        layouts.panels[docks.workspace as usize] = state;
        if let Role::Library(library) = &self.role {
            let width = library.columns.read(cx).sizes().first().copied();
            layouts.assets_width = width.map(f32::from).or(layouts.assets_width);
        }
        if *layouts != before {
            self.shared.link.send(Command::Layouts(layouts.clone()));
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

fn assets_width(main: &MainWindow) -> f32 {
    let [least, most] = ASSETS_WIDTHS;
    let saved = main.layouts.borrow().assets_width;
    saved.unwrap_or(ASSETS_WIDTH).clamp(least, most)
}

/// The width that is left for the docks.
fn docks_width(role: &Role, main: &MainWindow, window: &Window) -> Pixels {
    let whole = window.viewport_size().width;
    match role {
        Role::Main { .. } => whole,
        Role::Library(_) => whole - px(assets_width(main)),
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
            let body = match &self.role {
                Role::Main { .. } => docks.into_any_element(),
                Role::Library(library) => {
                    let [least, most] = ASSETS_WIDTHS.map(px);
                    let assets = div()
                        .v_flex()
                        .size_full()
                        .bg(cx.theme().background)
                        .child(
                            div()
                                .flex_none()
                                .px_2()
                                .py_1p5()
                                .text_sm()
                                .font_semibold()
                                .child("Assets"),
                        )
                        .child(div().flex_1().min_h_0().child(library.assets.clone()));
                    h_resizable("library")
                        .with_state(&library.columns)
                        .child(
                            resizable_panel()
                                .size(px(assets_width(&self.main)))
                                .size_range(least..most)
                                .child(assets),
                        )
                        .child(resizable_panel().child(docks))
                        .into_any_element()
                }
            };
            let toolbar = published.forms.panels.contains_key(&Panel::Toolbar);
            let border = cx.theme().border;
            div()
                .v_flex()
                .size_full()
                .child(self.menu_bar(cx))
                .when(toolbar, |div| {
                    div.child(
                        gpui_kit::div()
                            .flex_none()
                            .w_full()
                            .overflow_hidden()
                            .bg(cx.theme().title_bar)
                            .border_b_1()
                            .border_color(border)
                            .child(self.toolbar.clone()),
                    )
                })
                .child(div().flex_1().min_h_0().w_full().child(body))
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
        let dropping = editor.clone();
        content
            .relative()
            .on_mouse_move(cx.listener(Self::move_calibration))
            .on_drag_move(cx.listener(|this, event: &DragMoveEvent<Drag>, _, cx| {
                if let (Role::Library(library), Drag::Asset(asset)) =
                    (&mut this.role, event.drag(cx))
                {
                    library.carried = Some(asset.clone());
                    this.carry(false, cx);
                }
            }))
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
                    // An asset can be let go outside the window, where no element is.
                    move |_, _, window, _| {
                        window.on_mouse_event(move |event: &MouseUpEvent, phase, _, cx| {
                            let ends = phase == DispatchPhase::Capture
                                && event.button == MouseButton::Left
                                && cx.has_active_drag();
                            if ends {
                                let _ = dropping.update(cx, |this, cx| this.drop_carried(cx));
                            }
                        });
                    },
                )
                .absolute()
                .size_0(),
            )
    }
}
