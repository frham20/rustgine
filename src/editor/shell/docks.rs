//! The panels of each window, which the user moves, hides and shows, and their layout
//! in the settings file. The Asset Library has one layout for the tree of the assets and
//! the panels of every kind of asset, of which those of the open one show. The Tree
//! Editor has one of its own, laid out alike, for the list of the trees, their preview and
//! their parameters.

use super::{form_view::FormView, view::Viewport, Published, Shared};
use crate::editor::ui::{form::Panel, Workspace};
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

/// The columns of the window of the scene as it opens at first, from left to right: the
/// part of the width that they share, and the panels, one behind the other.
const SCENE: [(f32, &[Entry]); 3] = [
    (0.16, &[("scene", "Scene", Some(Panel::Scene))]),
    (0.62, &[("viewport", "Viewport", None)]),
    (
        0.22,
        &[
            ("properties", "Properties", Some(Panel::Properties)),
            ("settings", "Settings", Some(Panel::Settings)),
        ],
    ),
];

/// The tree of the assets, on the left of the library whatever is open.
const ASSETS: Entry = ("assets", "Assets", Some(Panel::Assets));
/// Its width as the library opens at first.
const ASSETS_WIDTH: f32 = 280.0;
/// The part of the rest that the views take, and the forms after them.
const VIEW_PART: f32 = 0.7;

/// The panels of the Tree Editor: the list, the view and the form. Their names are not
/// those that the Asset Library had for the trees: a panel is registered under its name for
/// the whole program.
const TREES: [Entry; 3] = [
    ("tree_list", "Trees", Some(Panel::Assets)),
    ("tree_editor_preview", "Preview", None),
    ("tree_editor_form", "Tree", Some(Panel::Tree)),
];

/// The view and the form of each kind of asset, which share the two columns beside the
/// tree.
const KINDS: [(Workspace, Entry, Entry); 5] = [
    (
        Workspace::Biomes,
        ("biome_preview", "Biome preview", None),
        ("biome", "Biome", Some(Panel::Biome)),
    ),
    (
        Workspace::Models,
        ("model_preview", "Model preview", None),
        ("model", "Model", Some(Panel::Model)),
    ),
    (
        Workspace::Materials,
        ("material_preview", "Material preview", None),
        ("material", "Material", Some(Panel::Material)),
    ),
    (
        Workspace::Textures,
        ("texture_preview", "Texture preview", None),
        ("texture", "Texture", Some(Panel::Texture)),
    ),
    (
        Workspace::Effects,
        ("effect_preview", "Effect preview", None),
        ("effect", "Effect", Some(Panel::Effect)),
    ),
];

/// Which window the panels are those of. Also the place of its layout in
/// `Layouts::panels`.
#[derive(Clone, Copy, PartialEq, Eq)]
pub enum DockSet {
    Scene,
    Library,
    Trees,
}

impl DockSet {
    /// Its panels, each with the kind of asset that it is of, if it shows with that kind
    /// alone.
    fn entries(self) -> Vec<(Entry, Option<Workspace>)> {
        match self {
            Self::Scene => SCENE
                .iter()
                .flat_map(|(_, entries)| entries.iter())
                .map(|&entry| (entry, None))
                .collect(),
            Self::Library => std::iter::once((ASSETS, None))
                .chain(
                    KINDS
                        .iter()
                        .flat_map(|&(kind, view, form)| [(view, Some(kind)), (form, Some(kind))]),
                )
                .collect(),
            Self::Trees => TREES.iter().map(|&entry| (entry, None)).collect(),
        }
    }
}

/// A panel, which the View menu hides and shows at its place.
pub struct DockPanel {
    name: &'static str,
    title: &'static str,
    content: Content,
    /// The user has not hidden it.
    visible: bool,
    /// The kind of asset that it is of, if it shows with that kind alone.
    kind: Option<Workspace>,
    /// The open asset is of that kind.
    current: bool,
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
    fn new(
        (name, title, panel): Entry,
        kind: Option<Workspace>,
        shared: &Rc<Shared>,
        cx: &mut Context<Self>,
    ) -> Self {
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
            kind,
            // The library opens on the biomes until the engine says otherwise.
            current: kind.is_none_or(|kind| kind == Workspace::Biomes),
            group: None,
        }
    }

    pub fn title(&self) -> &'static str {
        self.title
    }

    pub fn is_visible(&self) -> bool {
        self.visible
    }

    /// Whether the View menu has it for what is open.
    pub fn is_current(&self) -> bool {
        self.current
    }

    fn shows(&self) -> bool {
        self.visible && self.current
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
        self.shows()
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

/// The panels of a window, and where they are.
pub struct Docks {
    pub set: DockSet,
    pub area: Entity<DockArea>,
    pub panels: Vec<Entity<DockPanel>>,
}

impl Docks {
    pub fn new(
        set: DockSet,
        saved: Option<&str>,
        width: Pixels,
        shared: &Rc<Shared>,
        window: &mut Window,
        cx: &mut App,
    ) -> Self {
        let mut panels = Vec::new();
        for (entry, kind) in set.entries() {
            let panel = cx.new(|cx| DockPanel::new(entry, kind, shared, cx));
            panels.push(panel.clone());
            dock::register_panel(cx, entry.0, move |context, _, cx| {
                if let PanelInfo::Panel(visible) = context.info() {
                    let visible = visible.as_bool().unwrap_or(true);
                    panel.update(cx, |panel, _| panel.visible = visible);
                }
                dock::panel_handle(panel.clone())
            });
        }
        let area = cx.new(|cx| {
            let skin = Rc::new(ViewSkin(DockSkin::new(cx)));
            let name = match set {
                DockSet::Scene => "Scene",
                DockSet::Library => "Library",
                DockSet::Trees => "Trees",
            };
            DockArea::new(name, None, window, cx).with_renderer(skin)
        });
        let docks = Self { set, area, panels };
        if !docks.load(saved, window, cx) {
            docks.reset(width, window, cx);
        }
        docks
    }

    /// Shows the panels of the kind of asset that is open, in place of those of the other
    /// kinds.
    pub fn show_kind(&self, kind: Workspace, cx: &mut App) {
        // The engine has not said yet which one it is when the window opens.
        if kind == Workspace::Scene {
            return;
        }
        for panel in &self.panels {
            panel.update(cx, |panel, cx| {
                let current = panel.kind.is_none_or(|of| of == kind);
                if panel.current != current {
                    panel.current = current;
                    cx.emit(dock::PanelEvent::LayoutChanged);
                    cx.notify();
                }
            });
        }
    }

    /// Whether every panel of a saved layout is one of these. That of an earlier build can
    /// name panels which have since left the window.
    fn knows(&self, node: &PanelState, cx: &App) -> bool {
        match node.info {
            PanelInfo::Panel(_) => {
                (self.panels.iter()).any(|panel| panel.read(cx).name == node.panel_name.as_str())
            }
            _ => node.children.iter().all(|child| self.knows(child, cx)),
        }
    }

    /// Puts the panels where the settings file has them, if it has them all and no other.
    fn load(&self, saved: Option<&str>, window: &mut Window, cx: &mut App) -> bool {
        let state = saved.and_then(|saved| serde_json::from_str::<DockAreaState>(saved).ok());
        let Some(state) = state.filter(|state| self.knows(&state.center, cx)) else {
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

    /// Shows every panel at its first place, in `width`.
    pub fn reset(&self, width: Pixels, window: &mut Window, cx: &mut App) {
        for panel in &self.panels {
            panel.update(cx, |panel, _| panel.visible = true);
        }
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
        let layout = match self.set {
            DockSet::Scene => SCENE
                .iter()
                .fold(DockLayout::h_split(), |layout, &(part, entries)| {
                    layout.child(tabs(entries, cx), Some(width * part))
                }),
            DockSet::Library => {
                let rest = (width - px(ASSETS_WIDTH)).max(px(0.0));
                let views = KINDS.map(|(_, view, _)| view);
                let forms = KINDS.map(|(_, _, form)| form);
                DockLayout::h_split()
                    .child(tabs(&[ASSETS], cx), Some(px(ASSETS_WIDTH)))
                    .child(tabs(&views, cx), Some(rest * VIEW_PART))
                    .child(tabs(&forms, cx), Some(rest * (1.0 - VIEW_PART)))
            }
            DockSet::Trees => {
                let rest = (width - px(ASSETS_WIDTH)).max(px(0.0));
                let [list, view, form] = TREES;
                DockLayout::h_split()
                    .child(tabs(&[list], cx), Some(px(ASSETS_WIDTH)))
                    .child(tabs(&[view], cx), Some(rest * VIEW_PART))
                    .child(tabs(&[form], cx), Some(rest * (1.0 - VIEW_PART)))
            }
        };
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
            place.filter(|_| panel.shows() && shown == entity.entity_id().into())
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

    /// Shows the view, wherever it was hidden, and gives it the keys.
    pub fn show_view(&self, window: &mut Window, cx: &mut App) {
        for panel in &self.panels {
            let other = !panel.read(cx).current;
            if other || !matches!(panel.read(cx).content, Content::View { .. }) {
                continue;
            }
            if !panel.read(cx).visible {
                panel.update(cx, |panel, cx| panel.set_visible(true, cx));
            }
            let id = panel.entity_id().into();
            self.area
                .update(cx, |area, cx| area.select_panel(id, window, cx));
        }
        self.focus_view(window, cx);
    }

    /// Gives the keys to the view, if it shows.
    pub fn focus_view(&self, window: &mut Window, cx: &mut App) {
        for panel in &self.panels {
            let panel = panel.read(cx);
            if let Content::View { view, .. } = &panel.content {
                if panel.current {
                    view.focus_handle(cx).focus(window, cx);
                    return;
                }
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
    [DockSet::Scene, DockSet::Library, DockSet::Trees]
        .into_iter()
        .flat_map(DockSet::entries)
        .any(|((entry, _, form), _)| entry == name && form.is_none())
}
