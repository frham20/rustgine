//! A whole window, that of the scene, of the Asset Library or of the Tree Editor: the menu
//! bar, the toolbar, the panels, the status bar, and what goes over them.

use super::{
    docks::{DockSet, Docks},
    form_view::FormView,
    link::Layouts,
    menus::fill_menu,
    open_profiler, open_side, profiler,
    splash::{self, Splash},
    window, Command, Link, Places, Shared,
};
use crate::editor::{
    assets::Asset,
    ui::{
        drop_asset::HeldAsset,
        form::{Action, Drag, Event, Panel, DISMISS},
        Side,
    },
};
use component::{
    button::{Button, ButtonVariants as _},
    menu::{DropdownMenu as _, PopupMenuItem},
    status_bar::StatusBar,
    ActiveTheme as _, Sizable as _, StyledExt as _,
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
/// What takes the keys from the engine while it has the focus.
const TYPING: [&str; 4] = ["Input", "PopupMenu", "PopoverContent", DIALOG];
const DIALOG: &str = "EditorDialog";

/// What the main window has for the interface alone.
#[derive(Clone)]
pub struct MainWindow {
    pub hwnd: HWND,
    pub link: Arc<Link>,
    /// Each window writes its part of them.
    pub layouts: Rc<RefCell<Layouts>>,
    /// The windows beside that of the scene, by `Side`, which may have been closed.
    pub sides: Rc<RefCell<[Option<SideWindow>; 2]>>,
}

/// A window beside that of the scene, as the main one knows it.
pub struct SideWindow {
    pub hwnd: HWND,
    pub link: Arc<Link>,
}

/// Which window it is.
pub enum Role {
    Main {
        engine: Option<JoinHandle<()>>,
        /// Over the window, until it is built.
        splash: Option<Splash>,
        /// Each window beside this one, by `Side`, is being opened.
        opening: [bool; 2],
        /// How many times each was asked for, as far as this has followed.
        requests: [u32; 2],
        /// The window of the profiler, which may have been closed.
        profiler: Option<WindowHandle<component::Root>>,
        /// The same as `requests` for it.
        profiler_requests: u32,
    },
    /// The Asset Library, from which assets are dragged into the scene.
    Library(Box<LibraryRole>),
    /// The Tree Editor.
    Trees,
}

impl Role {
    pub fn main(engine: Option<JoinHandle<()>>, splash: Option<Splash>) -> Self {
        Self::Main {
            engine,
            splash,
            opening: [false; 2],
            requests: [0; 2],
            profiler: None,
            profiler_requests: 0,
        }
    }
}

pub struct LibraryRole {
    hwnd: HWND,
    /// The asset that is dragged.
    carried: Option<Asset>,
    /// The main window was last told that it is over it.
    over: bool,
}

pub struct Editor {
    shared: Rc<Shared>,
    main: MainWindow,
    role: Role,
    docks: Docks,
    toolbar: Entity<FormView>,
    dialog: Entity<FormView>,
    calibration: Entity<FormView>,
    dialog_focus: FocusHandle,
    /// Where the corner of the calibration is, and where the mouse holds it.
    calibration_at: Point<Pixels>,
    calibration_grip: Option<Point<Pixels>>,
    /// What was last published, and what was seen of it.
    version: u64,
    title: String,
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
        splash: Option<Splash>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        super::form_view::init(cx);
        let shared = Shared::new(main.link.clone());
        let role = Role::main(engine, splash);
        let mut editor = Self::with_role(role, DockSet::Scene, main, shared, window, cx);
        // `RG_PROFILER=overview` opens the profiler with the editor.
        let asked = std::env::var("RG_PROFILER").ok();
        if let Some(tab) = asked.and_then(|name| profiler::Tab::named(&name)) {
            editor.show_profiler(tab, cx);
        }
        editor
    }

    /// The window of the Asset Library or of the Tree Editor.
    pub fn side(
        side: Side,
        main: MainWindow,
        hwnd: HWND,
        link: Arc<Link>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        let shared = Shared::new(link);
        let (role, docks) = match side {
            Side::Library => {
                let role = LibraryRole {
                    hwnd,
                    carried: None,
                    over: false,
                };
                (Role::Library(Box::new(role)), DockSet::Library)
            }
            Side::Trees => (Role::Trees, DockSet::Trees),
        };
        Self::with_role(role, docks, main, shared, window, cx)
    }

    fn with_role(
        role: Role,
        set: DockSet,
        main: MainWindow,
        shared: Rc<Shared>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        let width = window.viewport_size().width;
        let saved = main.layouts.borrow().panels[set as usize].clone();
        let docks = Docks::new(set, saved.as_deref(), width, &shared, window, cx);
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
            dialog_focus: cx.focus_handle(),
            calibration_at: point(px(420.0), px(140.0)),
            calibration_grip: None,
            version: 0,
            title: String::new(),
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
            if let Role::Main { engine, splash, .. } = &mut self.role {
                // It would hide the message of an error.
                *splash = None;
                if let Some(engine) = engine.take() {
                    let _ = engine.join();
                }
            }
            window.remove_window();
            return;
        }
        if link.is_ready() {
            self.reveal();
        }
        if self.playing {
            // The keys are the game's, but Tab still gives them to a control of the panels.
            self.docks.focus_view(window, cx);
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
            self.docks.show_kind(published.workspace, cx);
            self.docks.follow(&before, &published, cx);
            self.follow(window, cx);
            for side in Side::ALL {
                self.follow_side(side, published.side_requests[side as usize], cx);
            }
            self.follow_profiler(published.profiler_requests, cx);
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

    /// Shows the main window, now that it is built, and fades the splash screen.
    fn reveal(&mut self) {
        let Role::Main { splash, .. } = &mut self.role else {
            return;
        };
        if let Some(splash) = splash.take() {
            unsafe { splash::cloak(self.main.hwnd, false) };
            splash.fade();
        }
    }

    fn follow(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let published = self.shared.published();
        let link = &self.shared.link;
        if published.title != self.title {
            self.title.clone_from(&published.title);
            window.set_window_title(&self.title);
        }
        if published.playing != self.playing {
            self.playing = published.playing;
            link.playing.store(self.playing, Relaxed);
            if self.playing {
                self.docks.show_view(window, cx);
            } else {
                window::end_look(link);
                self.docks.focus_view(window, cx);
            }
        }
        let dialog = published.forms.dialog.is_some();
        if dialog != self.dialog_open {
            self.dialog_open = dialog;
            if dialog {
                window.focus(&self.dialog_focus, cx);
            } else {
                self.docks.focus_view(window, cx);
            }
        }
        if published.layout_resets != self.layout_resets {
            self.layout_resets = published.layout_resets;
            let width = window.viewport_size().width;
            self.docks.reset(width, window, cx);
        }
    }

    /// Opens a window beside that of the scene each time that it is asked for, or brings
    /// it to the front.
    fn follow_side(&mut self, side: Side, asked: u32, cx: &mut Context<Self>) {
        let at = side as usize;
        let Role::Main {
            opening, requests, ..
        } = &mut self.role
        else {
            return;
        };
        if requests[at] == asked || opening[at] {
            return;
        }
        requests[at] = asked;
        if let Some(open) = &self.main.sides.borrow()[at] {
            if !open.link.is_finished() {
                window::raise(open.hwnd, cx);
                return;
            }
        }
        opening[at] = true;
        let opened = open_side(side, self.main.clone(), cx);
        cx.spawn(async move |this, cx| {
            if let Err(error) = opened.await {
                eprintln!("The {} could not open: {error}", side.name());
            }
            let _ = this.update(cx, |this, _| {
                if let Role::Main { opening, .. } = &mut this.role {
                    opening[at] = false;
                }
            });
        })
        .detach();
    }

    /// Shows the window of the profiler each time that it is asked for.
    fn follow_profiler(&mut self, asked: u32, cx: &mut Context<Self>) {
        let Role::Main {
            profiler_requests, ..
        } = &mut self.role
        else {
            return;
        };
        if *profiler_requests != asked {
            *profiler_requests = asked;
            self.show_profiler(profiler::Tab::Overview, cx);
        }
    }

    /// Brings the window of the profiler to the front, or opens it.
    fn show_profiler(&mut self, tab: profiler::Tab, cx: &mut Context<Self>) {
        let Role::Main { profiler, .. } = &self.role else {
            return;
        };
        // A window that was closed does not answer.
        let open = profiler.is_some_and(|window| {
            let raise = window.update(cx, |_, window, _| window.activate_window());
            raise.is_ok()
        });
        if open {
            return;
        }
        let opened = open_profiler(tab, cx);
        cx.spawn(async move |this, cx| match opened.await {
            Ok(window) => {
                let _ = this.update(cx, |this, _| {
                    if let Role::Main { profiler, .. } = &mut this.role {
                        *profiler = Some(window);
                    }
                });
            }
            Err(error) => eprintln!("The profiler could not open: {error}"),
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

    fn view_place(&self, cx: &App) -> Option<[f32; 4]> {
        self.docks.view_place(cx)
    }

    /// Hands the layouts to the engine, which keeps the settings file.
    fn save_layouts(&mut self, cx: &App) {
        let state = serde_json::to_string(&self.docks.state(cx)).ok();
        let mut layouts = self.main.layouts.borrow_mut();
        let before = layouts.clone();
        layouts.panels[self.docks.set as usize] = state;
        if *layouts != before {
            self.shared.link.send(Command::Layouts(layouts.clone()));
        }
    }

    fn menu_bar(&self, cx: &mut Context<Self>) -> impl IntoElement {
        let published = self.shared.published();
        let mut panels = self.docks.panels.clone();
        panels.retain(|panel| panel.read(cx).is_current());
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

impl Render for Editor {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        // This frame says again where the patches are.
        *self.shared.places.borrow_mut() = Places::default();
        let published = self.shared.published();
        let body = self.docks.area.clone();
        let toolbar = published.forms.panels.contains_key(&Panel::Toolbar);
        let border = cx.theme().border;
        let content = div()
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
            // The game has the mouse: its clicks reach nothing of the interface.
            .when(self.playing, |div| {
                div.child(gpui_kit::div().id("game").absolute().inset_0().occlude())
            });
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
