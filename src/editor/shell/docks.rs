//! The panels around the view of each workspace, which the user moves, hides and
//! shows, and their layout in the settings file.

use super::{form_view::FormView, view::Viewport, Published, Shared};
use crate::editor::ui::{form::Panel, Workspace, WORKSPACES};
use component::{
    button::{Button, ButtonVariants as _},
    dock::{
        self, BasePanelView, DockArea, DockAreaRenderer, DockAreaState, DockLayout, DockSkin,
        PanelInfo, PanelState, TabGroup, TabGroupRenderer,
    },
    ActiveTheme as _, Icon, Sizable as _, StyledExt as _,
};
use gpui_kit::{prelude::FluentBuilder as _, *};
use std::{rc::Rc, sync::Arc};

/// A panel of a workspace: the name of its place in the settings file, its title, and
/// what is in it, which is the view if it has no form.
type Entry = (&'static str, &'static str, Option<Panel>);

/// The columns of a workspace as it opens at first, from left to right: the part of the
/// width of the window, and the panels. Those of `Stack` are one above the other.
type Column = (f32, Group);

enum Group {
    Tabs(&'static [Entry]),
    Stack(&'static [Entry]),
}

fn columns(workspace: Workspace) -> [Column; 3] {
    use Group::{Stack, Tabs};
    match workspace {
        Workspace::Scene => [
            (
                0.16,
                Stack(&[
                    ("scene", "Scene", Some(Panel::Scene)),
                    ("scene_models", "Models", Some(Panel::SceneModels)),
                ]),
            ),
            (0.62, Tabs(&[("viewport", "Viewport", None)])),
            (
                0.22,
                Tabs(&[
                    ("properties", "Properties", Some(Panel::Properties)),
                    ("settings", "Settings", Some(Panel::Settings)),
                ]),
            ),
        ],
        Workspace::Trees => [
            (0.22, Tabs(&[("tree", "Tree", Some(Panel::Tree))])),
            (0.56, Tabs(&[("tree_preview", "Preview", None)])),
            (
                0.22,
                Tabs(&[("tree_library", "Library", Some(Panel::TreeLibrary))]),
            ),
        ],
        Workspace::Biomes => [
            (0.24, Tabs(&[("biome", "Biome", Some(Panel::Biome))])),
            (0.54, Tabs(&[("biome_preview", "Biome preview", None)])),
            (
                0.22,
                Tabs(&[("biome_library", "Biome library", Some(Panel::BiomeLibrary))]),
            ),
        ],
        Workspace::Models => [
            (
                0.2,
                Tabs(&[("model_library", "Model library", Some(Panel::ModelLibrary))]),
            ),
            (0.5, Tabs(&[("model_preview", "Model preview", None)])),
            (0.3, Tabs(&[("model", "Model", Some(Panel::Model))])),
        ],
    }
}

/// A panel, which the View menu hides and shows at its place.
pub struct DockPanel {
    name: &'static str,
    title: &'static str,
    content: Content,
    visible: bool,
    /// The tabs that it is one of.
    group: Option<WeakEntity<TabGroup>>,
}

enum Content {
    Form(Entity<FormView>),
    View {
        bar: Entity<FormView>,
        view: Entity<Viewport>,
    },
}

impl DockPanel {
    fn new((name, title, panel): Entry, shared: &Rc<Shared>, cx: &mut Context<Self>) -> Self {
        let content = match panel {
            Some(panel) => Content::Form(cx.new(|cx| FormView::new(panel, shared.clone(), cx))),
            None => Content::View {
                bar: cx.new(|cx| FormView::bar(Panel::ViewBar, shared.clone(), cx)),
                view: cx.new(|cx| Viewport::new(shared.clone(), cx)),
            },
        };
        Self {
            name,
            title,
            content,
            visible: true,
            group: None,
        }
    }

    pub fn title(&self) -> &'static str {
        self.title
    }

    pub fn is_visible(&self) -> bool {
        self.visible
    }

    pub fn set_visible(&mut self, visible: bool, cx: &mut Context<Self>) {
        self.visible = visible;
        cx.emit(dock::PanelEvent::LayoutChanged);
        cx.notify();
    }
}

impl Render for DockPanel {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let theme = cx.theme();
        match &self.content {
            Content::Form(form) => div().size_full().bg(theme.background).child(form.clone()),
            Content::View { bar, view } => div()
                .v_flex()
                .size_full()
                .child(
                    div()
                        .flex_none()
                        .w_full()
                        .overflow_hidden()
                        .bg(theme.background)
                        .child(bar.clone()),
                )
                .child(div().flex_1().min_h_0().w_full().child(view.clone())),
        }
    }
}

impl Focusable for DockPanel {
    fn focus_handle(&self, cx: &App) -> FocusHandle {
        match &self.content {
            Content::Form(form) => form.focus_handle(cx),
            Content::View { view, .. } => view.focus_handle(cx),
        }
    }
}

impl EventEmitter<dock::PanelEvent> for DockPanel {}

impl dock::BasePanel for DockPanel {
    fn panel_name(&self) -> &'static str {
        self.name
    }

    fn visible(&self, _: &App) -> bool {
        self.visible
    }

    /// It is hidden instead, so that it comes back to its place.
    fn closable(&self, _: &App) -> bool {
        false
    }

    fn zoomable(&self, _: &App) -> bool {
        false
    }

    fn on_added_to(&mut self, group: WeakEntity<TabGroup>, _: &mut Window, _: &mut Context<Self>) {
        self.group = Some(group);
    }

    fn dump(&self, _: &App) -> PanelState {
        PanelState {
            info: PanelInfo::panel(self.visible.into()),
            ..PanelState::new(self.name)
        }
    }
}

impl dock::Panel for DockPanel {
    fn title(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        self.title
    }

    fn title_suffix(&mut self, _: &mut Window, cx: &mut Context<Self>) -> Option<impl IntoElement> {
        Some(
            Button::new("hide")
                .icon(Icon::empty().path("icons/close.svg"))
                .accessibility_label("Hide")
                .tooltip("Hide. The View menu shows it again.")
                .ghost()
                .xsmall()
                .on_click(cx.listener(|this, _, _, cx| this.set_visible(false, cx))),
        )
    }

    fn inner_padding(&self, _: &App) -> bool {
        false
    }
}

/// The panels of a workspace, and where they are.
pub struct Docks {
    workspace: Workspace,
    pub area: Entity<DockArea>,
    pub panels: Vec<Entity<DockPanel>>,
}

impl Docks {
    pub fn new(
        workspace: Workspace,
        saved: Option<&str>,
        shared: &Rc<Shared>,
        window: &mut Window,
        cx: &mut App,
    ) -> Self {
        let mut panels = Vec::new();
        for (_, Group::Tabs(entries) | Group::Stack(entries)) in columns(workspace) {
            for &entry in entries {
                let panel = cx.new(|cx| DockPanel::new(entry, shared, cx));
                panels.push(panel.clone());
                dock::register_panel(cx, entry.0, move |context, _, cx| {
                    if let PanelInfo::Panel(visible) = context.info() {
                        let visible = visible.as_bool().unwrap_or(true);
                        panel.update(cx, |panel, _| panel.visible = visible);
                    }
                    dock::panel_handle(panel.clone())
                });
            }
        }
        let area = cx.new(|cx| {
            let skin = Rc::new(ViewSkin(DockSkin::new(cx)));
            DockArea::new(workspace.name(), None, window, cx).with_renderer(skin)
        });
        let docks = Self {
            workspace,
            area,
            panels,
        };
        if !docks.load(saved, window, cx) {
            docks.reset(window, cx);
        }
        docks
    }

    /// Puts the panels where the settings file has them, if it has them all.
    fn load(&self, saved: Option<&str>, window: &mut Window, cx: &mut App) -> bool {
        let Some(state) = saved.and_then(|saved| serde_json::from_str(saved).ok()) else {
            return false;
        };
        self.area.update(cx, |area, cx| {
            area.load(state, window, cx).is_ok()
                && self
                    .panels
                    .iter()
                    .all(|panel| area.panel(panel.entity_id().into()).is_some())
        })
    }

    pub fn state(&self, cx: &App) -> DockAreaState {
        self.area.read(cx).dump(cx)
    }

    /// Shows every panel at its first place.
    pub fn reset(&self, window: &mut Window, cx: &mut App) {
        for panel in &self.panels {
            panel.update(cx, |panel, _| panel.visible = true);
        }
        let size = window.viewport_size();
        let handle = |entry: &Entry, cx: &App| -> Option<Arc<dyn BasePanelView>> {
            let panel = self
                .panels
                .iter()
                .find(|panel| panel.read(cx).name == entry.0)?;
            Some(dock::panel_handle(panel.clone()))
        };
        let tabs = |entries: &[Entry], cx: &App| {
            entries
                .iter()
                .filter_map(|entry| handle(entry, cx))
                .fold(DockLayout::tabs(), |tabs, panel| tabs.panel_view(panel, cx))
        };
        let layout = columns(self.workspace).into_iter().fold(
            DockLayout::h_split(),
            |layout, (part, group)| {
                let column = match group {
                    Group::Tabs(entries) => tabs(entries, cx),
                    Group::Stack(entries) => {
                        let height = Some(size.height * (0.8 / entries.len() as f32));
                        entries.iter().fold(DockLayout::v_split(), |stack, entry| {
                            stack.child(tabs(std::slice::from_ref(entry), cx), height)
                        })
                    }
                };
                layout.child(column, Some(size.width * part))
            },
        );
        self.area
            .update(cx, |area, cx| area.set_center(layout, window, cx));
    }

    /// Where the view is, unless it is hidden or behind another tab. The panels are not
    /// laid out again at every frame, so the last place that the view had counts.
    pub fn view_place(&self, cx: &App) -> Option<[f32; 4]> {
        self.panels.iter().find_map(|entity| {
            let panel = entity.read(cx);
            let Content::View { view, .. } = &panel.content else {
                return None;
            };
            let group = panel.group.as_ref()?.upgrade()?;
            let shown = group.read(cx).active_panel(cx)?.panel_id(cx);
            let place = view.read(cx).place();
            place.filter(|_| panel.visible && shown == entity.entity_id().into())
        })
    }

    /// Draws again the panels that do not show `now` yet. GPUI keeps the others as they
    /// are.
    pub fn follow(&self, before: &Published, now: &Published, cx: &mut App) {
        for panel in &self.panels {
            let (panel, form) = match &panel.read(cx).content {
                Content::Form(form) => (form.read(cx).panel(), form.clone()),
                Content::View { bar, .. } => (Panel::ViewBar, bar.clone()),
            };
            let same = before.forms.panels.get(&panel) == now.forms.panels.get(&panel);
            // A control may wait for the engine, even if nothing else changes.
            if !same || before.seen != now.seen {
                form.update(cx, |_, cx| cx.notify());
            }
        }
    }

    /// Gives the keys to the view, if it shows.
    pub fn focus_view(&self, window: &mut Window, cx: &mut App) {
        for panel in &self.panels {
            if let Content::View { view, .. } = &panel.read(cx).content {
                view.focus_handle(cx).focus(window, cx);
                return;
            }
        }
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
        let shows_view = group
            .active_panel()
            .is_some_and(|panel| is_view(panel.panel_name(cx)));
        self.0
            .frame(group, window, cx)
            .when(shows_view, |frame| frame.bg(transparent_black()))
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

/// Whether the panel of that name is a view, which the engine draws.
fn is_view(name: &str) -> bool {
    WORKSPACES.into_iter().flat_map(columns).any(|(_, group)| {
        let (Group::Tabs(entries) | Group::Stack(entries)) = group;
        entries
            .iter()
            .any(|&(entry, _, form)| entry == name && form.is_none())
    })
}
