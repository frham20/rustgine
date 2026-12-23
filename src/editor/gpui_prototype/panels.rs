//! The interface: the menu bar, the panels that dock around the view, and the status
//! bar.

use super::{
    link::{Command, Link, Snapshot},
    view::{self, Viewport},
};
use crate::{
    ecs::id::EntityId,
    editor::{
        tools::brush::BrushTool,
        ui::panels::{MAX_RADIUS_M, MAX_STRENGTH, MIN_RADIUS_M, MIN_STRENGTH},
    },
    fps::{DEFAULT_FPS_LIMIT, MAX_FPS_LIMIT},
    renderer::RenderMode,
};
use component::{
    button::Button,
    dock::{self, DockArea, DockAreaRenderer, DockLayout, DockSkin, TabGroupRenderer},
    input::{Input, InputEvent, InputState},
    menu::{DropdownMenu as _, PopupMenuItem},
    slider::{Slider, SliderEvent, SliderState, ValueMapping},
    status_bar::StatusBar,
    ActiveTheme as _, Selectable as _, Sizable as _, StyledExt as _, WindowExt as _,
};
use gpui_kit::{prelude::FluentBuilder as _, *};
use std::{
    rc::Rc,
    sync::Arc,
    time::{Duration, Instant},
};

/// Between two looks at the state of the engine.
const POLL_PERIOD: Duration = Duration::from_millis(100);
/// For how long a slider that the user moved ignores what the engine says.
const ECHO_PAUSE: Duration = Duration::from_millis(400);
const PANEL_WIDTH: f32 = 300.0;
const VIEW_WIDTH: f32 = 1000.0;
const MINUTES_PER_DAY: f32 = 1440.0;

const TOOLS: [(BrushTool, &str); 5] = [
    (BrushTool::Raise, "Raise"),
    (BrushTool::Lower, "Lower"),
    (BrushTool::Smooth, "Smooth"),
    (BrushTool::Flatten, "Flatten"),
    (BrushTool::Noise, "Noise"),
];
const MODES: [(RenderMode, &str); 3] = [
    (RenderMode::Normal, "Standard"),
    (RenderMode::WireframeOverlay, "Wireframe"),
    (RenderMode::WireframeOnly, "Wireframe only"),
];

/// The state of the engine as the panels last saw it.
struct Seen(Snapshot);

pub struct Editor {
    link: Arc<Link>,
    seen: Entity<Seen>,
    dock: Entity<DockArea>,
    panels: Panels,
    _poll: Task<()>,
}

#[derive(Clone)]
struct Panels {
    view: Entity<Viewport>,
    scene: Entity<ScenePanel>,
    tools: Entity<ToolsPanel>,
}

impl Panels {
    fn layout(&self, cx: &App) -> DockLayout {
        let tabs = |panel| DockLayout::tabs().panel_view(panel, cx);
        let width = Some(px(PANEL_WIDTH));
        DockLayout::h_split()
            .child(tabs(dock::panel_handle(self.scene.clone())), width)
            .child(
                tabs(dock::panel_handle(self.view.clone())),
                Some(px(VIEW_WIDTH)),
            )
            .child(tabs(dock::panel_handle(self.tools.clone())), width)
    }
}

impl Editor {
    pub fn new(link: Arc<Link>, window: &mut Window, cx: &mut Context<Self>) -> Self {
        let seen = cx.new(|_| Seen(link.snapshot()));
        cx.observe(&seen, |_, _, cx| cx.notify()).detach();
        let panels = Panels {
            view: cx.new(|cx| Viewport::new(link.clone(), window, cx)),
            scene: cx.new(|cx| ScenePanel::new(link.clone(), seen.clone(), window, cx)),
            tools: cx.new(|cx| ToolsPanel::new(link.clone(), seen.clone(), window, cx)),
        };
        let layout = panels.layout(cx);
        let dock = cx.new(|cx| {
            let skin = Rc::new(ViewSkin(DockSkin::new(cx)));
            DockArea::new("editor", None, window, cx).with_renderer(skin)
        });
        dock.update(cx, |dock, cx| dock.set_center(layout, window, cx));
        let poll = cx.spawn(async move |this, cx| loop {
            cx.background_executor().timer(POLL_PERIOD).await;
            if this.update(cx, |this, cx| this.poll(cx)).is_err() {
                return;
            }
        });
        Self {
            link,
            seen,
            dock,
            panels,
            _poll: poll,
        }
    }

    fn poll(&self, cx: &mut Context<Self>) {
        let now = self.link.snapshot();
        if now != self.seen.read(cx).0 {
            self.seen.update(cx, |seen, cx| {
                seen.0 = now;
                cx.notify();
            });
        }
    }

    /// Undo and redo from the keyboard. A text field that has the focus takes them
    /// first, for its own text.
    fn shortcuts(&mut self, event: &KeyDownEvent, _: &mut Window, cx: &mut Context<Self>) {
        let key = &event.keystroke;
        if !key.modifiers.control || key.modifiers.alt {
            return;
        }
        let command = match (key.key.as_str(), key.modifiers.shift) {
            ("z", false) => Command::Undo,
            ("z", true) | ("y", false) => Command::Redo,
            _ => return,
        };
        self.link.send(command);
        // The view would otherwise take the keys as well.
        cx.stop_propagation();
    }

    fn menu_bar(&self, cx: &mut Context<Self>) -> impl IntoElement {
        let seen = &self.seen.read(cx).0;
        let item = |label: &str, command: fn() -> Command| {
            let link = self.link.clone();
            let label = SharedString::from(label.to_owned());
            move || {
                let link = link.clone();
                PopupMenuItem::new(label.clone()).on_click(move |_, _, _| link.send(command()))
            }
        };
        let (undo, redo) = (
            item("Undo    Ctrl+Z", || Command::Undo),
            item("Redo    Ctrl+Y", || Command::Redo),
        );
        let add_light = item("Add a light", || Command::AddLight);
        let (can_undo, can_redo) = (seen.can_undo, seen.can_redo);
        let (mode, limited) = (seen.mode, seen.max_fps == DEFAULT_FPS_LIMIT);
        let link = self.link.clone();
        let (dock, panels) = (self.dock.clone(), self.panels.clone());
        div()
            .h_flex()
            .flex_none()
            .px_1()
            .gap_1()
            .bg(cx.theme().title_bar)
            .border_b_1()
            .border_color(cx.theme().border)
            .child(menu_button("File").dropdown_menu(|menu, _, _| {
                menu.item(
                    PopupMenuItem::new("Quit")
                        .on_click(|_, window, _| super::window::close(window)),
                )
            }))
            .child(menu_button("Edit").dropdown_menu(move |menu, _, _| {
                menu.item(undo().disabled(!can_undo))
                    .item(redo().disabled(!can_redo))
                    .separator()
                    .item(add_light())
            }))
            .child(menu_button("View").dropdown_menu(move |menu, _, _| {
                let menu = MODES.into_iter().fold(menu, |menu, (choice, name)| {
                    let link = link.clone();
                    menu.item(
                        PopupMenuItem::new(name)
                            .checked(choice == mode)
                            .on_click(move |_, _, _| link.send(Command::Mode(choice))),
                    )
                });
                let link = link.clone();
                let limit = if limited {
                    MAX_FPS_LIMIT
                } else {
                    DEFAULT_FPS_LIMIT
                };
                let (dock, panels) = (dock.clone(), panels.clone());
                menu.separator()
                    .item(
                        PopupMenuItem::new(format!("Limit to {DEFAULT_FPS_LIMIT} FPS"))
                            .checked(limited)
                            .on_click(move |_, _, _| link.send(Command::MaxFps(limit))),
                    )
                    .item(
                        PopupMenuItem::new("Reset layout").on_click(move |_, window, cx| {
                            let layout = panels.layout(cx);
                            dock.update(cx, |dock, cx| dock.set_center(layout, window, cx));
                        }),
                    )
            }))
            .child(menu_button("Help").dropdown_menu(|menu, _, _| {
                menu.item(PopupMenuItem::new("About").on_click(|_, window, cx| {
                    window.open_alert_dialog(cx, |dialog, _, _| {
                        dialog
                            .title("Rustgine, GPUI prototype")
                            .description("The scene keeps moving behind this dialog.")
                    });
                }))
            }))
    }

    fn status_bar(&self, cx: &App) -> impl IntoElement {
        let seen = &self.seen.read(cx).0;
        let [width, height] = seen.view_size;
        let left = match (&seen.error, seen.running) {
            (Some(error), _) => error.clone(),
            (None, false) => "Starting the engine...".to_owned(),
            (None, true) => {
                "Right button: fly with WASD, Q and E. Wheel: speed or brush size.".to_owned()
            }
        };
        let output = if seen.hdr { "HDR" } else { "SDR" };
        StatusBar::new().left(left).right(format!(
            "{width} x {height}   {output}   {:.0} km/h   {} FPS",
            seen.speed_kmh, seen.fps
        ))
    }
}

fn menu_button(name: &'static str) -> Button {
    use component::button::ButtonVariants as _;
    Button::new(name).label(name).ghost().small()
}

impl Render for Editor {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        div()
            .v_flex()
            .size_full()
            .on_key_down(cx.listener(Self::shortcuts))
            .child(self.menu_bar(cx))
            .child(div().flex_1().min_h_0().child(self.dock.clone()))
            .child(self.status_bar(cx))
    }
}

/// The look of GPUI Kit, except that nothing is painted behind the view.
struct ViewSkin(Rc<DockSkin>);

impl DockAreaRenderer for ViewSkin {
    fn frame(&self, window: &mut Window, cx: &mut App) -> Stateful<Div> {
        self.0.frame(window, cx)
    }

    fn split_frame(
        &self,
        node: dock::NodeId,
        axis: Axis,
        window: &mut Window,
        cx: &mut App,
    ) -> Stateful<Div> {
        self.0
            .split_frame(node, axis, window, cx)
            .bg(transparent_black())
    }

    fn center_frame(&self, window: &mut Window, cx: &mut App) -> Stateful<Div> {
        self.0.center_frame(window, cx)
    }

    fn render_split_handle(
        &self,
        handle: &base::ResizeHandleContext,
        window: &mut Window,
        cx: &mut App,
    ) -> Option<AnyElement> {
        self.0.render_split_handle(handle, window, cx)
    }

    fn render_dock(
        &self,
        dock: &dock::DockContext,
        content: AnyElement,
        window: &mut Window,
        cx: &mut App,
    ) -> AnyElement {
        self.0.render_dock(dock, content, window, cx)
    }

    fn tab_group_renderer(&self) -> Rc<dyn TabGroupRenderer> {
        Rc::new(ViewTabs(self.0.tab_group_renderer()))
    }
}

/// The tabs of `ViewSkin`.
struct ViewTabs(Rc<dyn TabGroupRenderer>);

impl TabGroupRenderer for ViewTabs {
    fn frame(
        &self,
        group: &dock::TabGroupContext,
        window: &mut Window,
        cx: &mut App,
    ) -> Stateful<Div> {
        let shows_scene = group
            .active_panel()
            .is_some_and(|panel| panel.panel_name(cx) == view::NAME);
        self.0
            .frame(group, window, cx)
            .when(shows_scene, |frame| frame.bg(transparent_black()))
    }

    fn content_frame(
        &self,
        group: &dock::TabGroupContext,
        window: &mut Window,
        cx: &mut App,
    ) -> Stateful<Div> {
        self.0.content_frame(group, window, cx)
    }

    fn render_tab_bar(
        &self,
        group: &dock::TabGroupContext,
        window: &mut Window,
        cx: &mut App,
    ) -> AnyElement {
        let bar = self.0.render_tab_bar(group, window, cx);
        div()
            .flex_none()
            .bg(cx.theme().tab_bar)
            .child(bar)
            .into_any_element()
    }

    fn render_active_panel(
        &self,
        panel: AnyView,
        group: &dock::TabGroupContext,
        window: &mut Window,
        cx: &mut App,
    ) -> AnyElement {
        self.0.render_active_panel(panel, group, window, cx)
    }

    fn render_drop_indicator(
        &self,
        indicator: dock::DropIndicator,
        window: &mut Window,
        cx: &mut App,
    ) -> Option<AnyElement> {
        self.0.render_drop_indicator(indicator, window, cx)
    }

    fn render_empty(
        &self,
        group: &dock::TabGroupContext,
        window: &mut Window,
        cx: &mut App,
    ) -> Option<AnyElement> {
        self.0.render_empty(group, window, cx)
    }
}

/// The entities of the scene, and the name of the one that is selected.
struct ScenePanel {
    link: Arc<Link>,
    seen: Entity<Seen>,
    focus: FocusHandle,
    name: Entity<InputState>,
    /// The entity and the name that the field was last filled with.
    shown: Option<(EntityId, String)>,
}

impl ScenePanel {
    fn new(
        link: Arc<Link>,
        seen: Entity<Seen>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        let name = cx.new(|cx| InputState::new(window, cx).placeholder("Name"));
        cx.observe_in(&seen, window, Self::follow).detach();
        cx.subscribe(&name, |this, _, event: &InputEvent, cx| {
            if matches!(event, InputEvent::PressEnter { .. } | InputEvent::Blur) {
                this.rename(cx);
            }
        })
        .detach();
        Self {
            link,
            seen,
            focus: cx.focus_handle(),
            name,
            shown: None,
        }
    }

    /// Fills the field when another entity is selected, or when its name changed.
    fn follow(&mut self, seen: Entity<Seen>, window: &mut Window, cx: &mut Context<Self>) {
        let seen = &seen.read(cx).0;
        let selected = seen
            .selected
            .and_then(|id| seen.entities.iter().find(|entity| entity.0 == id))
            .cloned();
        if selected != self.shown {
            let text = selected.as_ref().map_or("", |entity| &entity.1).to_owned();
            self.name
                .update(cx, |name, cx| name.set_value(text, window, cx));
            self.shown = selected;
        }
        cx.notify();
    }

    fn rename(&mut self, cx: &mut Context<Self>) {
        let name = self.name.read(cx).value().trim().to_owned();
        if let Some((id, shown)) = &self.shown {
            if !name.is_empty() && name != *shown {
                self.link.send(Command::Rename(*id, name));
            }
        }
    }
}

impl Render for ScenePanel {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let seen = &self.seen.read(cx).0;
        let rows = seen.entities.iter().map(|(id, name)| {
            let (link, id) = (self.link.clone(), *id);
            Button::new(("entity", id.bits()))
                .label(name.clone())
                .small()
                .selected(seen.selected == Some(id))
                .on_click(move |_, _, _| link.send(Command::Select(id)))
        });
        let link = self.link.clone();
        body(cx)
            .child(
                Button::new("add-light")
                    .label("Add a light")
                    .small()
                    .on_click(move |_, _, _| link.send(Command::AddLight)),
            )
            .children(rows)
            .when(seen.selected.is_some(), |panel| {
                panel
                    .child(caption("Name of the selected entity", cx))
                    .child(Input::new(&self.name))
            })
    }
}

/// The brush and the time of day.
struct ToolsPanel {
    link: Arc<Link>,
    seen: Entity<Seen>,
    focus: FocusHandle,
    sliders: [Setting; 4],
}

/// A slider over one number of the engine.
struct Setting {
    name: &'static str,
    slider: Entity<SliderState>,
    value: fn(&Snapshot) -> f32,
    text: fn(f32) -> String,
    moved: Option<Instant>,
}

impl ToolsPanel {
    fn new(
        link: Arc<Link>,
        seen: Entity<Seen>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        cx.observe_in(&seen, window, Self::follow).detach();
        let logarithmic = |min: f32, max: f32| {
            SliderState::new()
                .max(max)
                .min(min)
                .step(0.1)
                .mapping(ValueMapping::Logarithmic)
        };
        let mut index = 0;
        let mut setting = |name, state: SliderState, value, text, command: fn(f32) -> Command| {
            let slider = cx.new(|_| state);
            let at = index;
            index += 1;
            cx.subscribe(
                &slider,
                move |this: &mut Self, _, event: &SliderEvent, cx| {
                    let (SliderEvent::Change(value) | SliderEvent::Release(value)) = event;
                    this.sliders[at].moved = Some(Instant::now());
                    this.link.send(command(value.end()));
                    cx.notify();
                },
            )
            .detach();
            Setting {
                name,
                slider,
                value,
                text,
                moved: None,
            }
        };
        let sliders = [
            setting(
                "Radius",
                logarithmic(MIN_RADIUS_M, MAX_RADIUS_M),
                |seen| seen.radius_m,
                |radius| format!("{radius:.0} m"),
                Command::Radius,
            ),
            setting(
                "Strength",
                logarithmic(MIN_STRENGTH, MAX_STRENGTH),
                |seen| seen.strength,
                |strength| format!("{strength:.1}"),
                Command::Strength,
            ),
            setting(
                "Falloff",
                SliderState::new().max(1.0).step(0.01),
                |seen| seen.falloff,
                |falloff| format!("{falloff:.2}"),
                Command::Falloff,
            ),
            setting(
                "Time of day",
                SliderState::new().max(MINUTES_PER_DAY - 1.0).step(1.0),
                |seen| seen.day_minutes,
                |minutes| {
                    let minutes = minutes as u32;
                    format!("{:02}:{:02}", minutes / 60, minutes % 60)
                },
                Command::Time,
            ),
        ];
        Self {
            link,
            seen,
            focus: cx.focus_handle(),
            sliders,
        }
    }

    /// Moves the sliders to what the engine has, such as after the wheel resized the
    /// brush.
    fn follow(&mut self, seen: Entity<Seen>, window: &mut Window, cx: &mut Context<Self>) {
        for setting in &self.sliders {
            let value = (setting.value)(&seen.read(cx).0);
            let held = setting
                .moved
                .is_some_and(|moved| moved.elapsed() < ECHO_PAUSE);
            if !held && setting.slider.read(cx).value().end() != value {
                setting
                    .slider
                    .update(cx, |slider, cx| slider.set_value(value, window, cx));
            }
        }
        cx.notify();
    }
}

impl Render for ToolsPanel {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let active = self.seen.read(cx).0.tool;
        let tools = TOOLS.map(|(tool, name)| {
            let link = self.link.clone();
            let used = active == Some(tool);
            Button::new(name)
                .label(name)
                .small()
                .selected(used)
                // The tool in use is put down.
                .on_click(move |_, _, _| link.send(Command::Tool((!used).then_some(tool))))
        });
        let sliders = self.sliders.iter().map(|setting| {
            let value = setting.slider.read(cx).value().end();
            div()
                .v_flex()
                .gap_1()
                .child(
                    div()
                        .h_flex()
                        .justify_between()
                        .child(caption(setting.name, cx))
                        .child((setting.text)(value)),
                )
                .child(Slider::new(&setting.slider))
        });
        body(cx)
            .child(div().h_flex().flex_wrap().gap_1().children(tools))
            .children(sliders)
    }
}

/// What the panels beside the view are drawn on.
fn body(cx: &App) -> Div {
    div()
        .v_flex()
        .size_full()
        .p_2()
        .gap_2()
        .text_sm()
        .bg(cx.theme().background)
        .text_color(cx.theme().foreground)
}

fn caption(text: &'static str, cx: &App) -> Div {
    div().text_color(cx.theme().muted_foreground).child(text)
}

/// A panel that can be moved but not closed.
macro_rules! panel {
    ($panel:ty, $name:literal) => {
        impl Focusable for $panel {
            fn focus_handle(&self, _: &App) -> FocusHandle {
                self.focus.clone()
            }
        }

        impl EventEmitter<dock::PanelEvent> for $panel {}

        impl dock::BasePanel for $panel {
            fn panel_name(&self) -> &'static str {
                $name
            }

            fn closable(&self, _: &App) -> bool {
                false
            }
        }

        impl dock::Panel for $panel {
            fn title(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
                $name
            }

            fn inner_padding(&self, _: &App) -> bool {
                false
            }
        }
    };
}

panel!(ScenePanel, "Scene");
panel!(ToolsPanel, "Tools");
