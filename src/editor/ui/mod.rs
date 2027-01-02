//! What the editor shows and answers to, on the thread of the engine: the panels as
//! forms (`form`), and the views, which the engine draws itself (`interface::Sketch`).
//! Where the panels are in the window is up to `editor/shell`.

pub mod atmosphere_group;
pub mod biome_group;
pub mod biome_panel;
pub mod biome_preview;
pub mod camera_mode;
pub mod drop_asset;
pub mod effect_panel;
mod effect_preview;
pub mod entity_panel;
pub mod file_menu;
pub mod form;
pub mod generator_panel;
pub mod ground_panel;
pub mod hdr_panel;
pub mod icons;
pub mod library;
pub mod material_panel;
pub mod material_preview;
pub mod model_panel;
pub mod model_preview;
pub mod orbit;
pub mod panels;
pub mod play;
pub mod properties_panel;
pub mod scene_panel;
pub mod settings_panel;
pub mod spline_panel;
pub mod texture_panel;
mod texture_preview;
mod thumbnails;
mod toolbar;
pub mod tree_panel;
pub mod tree_preview;
pub mod view_panel;
mod visits;

use super::{
    assets::Asset,
    tools::{
        markers::{self, Click},
        model_pick, sculpt, spline_tool, transform_tool, visuals,
    },
    EditorState,
};
use crate::editor::effect_playback::EffectPlayback;
use crate::{
    camera::Camera,
    ecs::{component::Camera as EntityCamera, id::EntityId, world::World},
    interface::{Sketch, VK_ESCAPE, VK_HOME},
    logic::Session,
    renderer::{Guide, RenderMode, Renderer, RoadMark},
    rivers, roads,
    scene::{Animation, ModelInstance},
};
use camera_mode::{CameraMode, Orbit};
use drop_asset::HeldAsset;
use form::Ui;
use library::Library;
use view_panel::{Pane, ViewInput};

/// A set of panels around a view, with a layout of its own. The main window has that of the
/// scene, and the Asset Library that of the kind of the asset that is open in it.
#[derive(Clone, Copy, PartialEq, Eq, Default, Debug)]
pub enum Workspace {
    /// The scene: its sky, its terrain, its biomes and its entities, with the tools that
    /// edit them.
    #[default]
    Scene,
    /// The trees: their parameters and their preview.
    Trees,
    /// The biomes: the trees and the grass of a map, seen on a test patch.
    Biomes,
    /// The models: the preview of one, its facts and its distances.
    Models,
    /// The materials: the preview of one on a sphere, its textures and its numbers.
    Materials,
    /// The textures: the mip levels of one, what it holds and its compression.
    Textures,
    /// The particle effects: the preview of one on the test patch, and its emitters.
    Effects,
}

pub const WORKSPACES: [Workspace; 7] = [
    Workspace::Scene,
    Workspace::Trees,
    Workspace::Biomes,
    Workspace::Models,
    Workspace::Materials,
    Workspace::Textures,
    Workspace::Effects,
];

impl Workspace {
    pub fn name(self) -> &'static str {
        match self {
            Self::Scene => "Scene",
            Self::Trees => "Trees",
            Self::Biomes => "Biomes",
            Self::Models => "Models",
            Self::Materials => "Materials",
            Self::Textures => "Textures",
            Self::Effects => "Effects",
        }
    }
}

/// A window beside that of the scene, which edits assets: the Asset Library, and the Tree
/// Editor, which has the trees to itself.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Side {
    Library = 0,
    Trees = 1,
}

impl Side {
    /// In the order of their numbers.
    pub const ALL: [Self; 2] = [Self::Library, Self::Trees];

    /// The window that lists and edits the assets of a kind.
    pub fn of(workspace: Workspace) -> Self {
        match workspace {
            Workspace::Trees => Self::Trees,
            _ => Self::Library,
        }
    }

    pub fn name(self) -> &'static str {
        match self {
            Self::Library => "Asset Library",
            Self::Trees => "Tree Editor",
        }
    }
}

/// An element of the scene, as the Scene panel lists it: the one that is selected
/// is what the Properties panel shows.
#[derive(Clone, Copy, PartialEq, Eq, Default, Debug)]
pub enum SceneItem {
    /// The Sun, the air, the clouds and the lens.
    Atmosphere = 0,
    /// The ground: the sculpting tools, the generation and the facts of the map.
    #[default]
    Terrain = 1,
    /// One of the entities, which `Shell::entity` says.
    Entity = 3,
    /// Nothing: a click in the view on nothing that can be selected leaves this.
    None = 4,
    /// The roads of the map, a child of the terrain: all of them, or the one that
    /// `EditorState::roads` has selected.
    Roads = 5,
    /// The layers of the ground and their paint, a child of the terrain.
    Ground = 6,
    /// The rivers of the map, a child of the terrain: all of them, or the one that
    /// `EditorState::rivers` has selected.
    Rivers = 7,
}

/// The state of the window around the map: its panels and the camera.
pub struct Shell {
    pub camera: Camera,
    pub animation: Animation,
    /// How the mouse and the keys move the camera.
    pub camera_mode: CameraMode,
    pub orbit: Orbit,
    /// How the view draws the scene.
    pub render_mode: RenderMode,
    /// Whether the status bar is shown.
    pub status_bar: bool,
    /// What the window of the Asset Library shows.
    pub library: Library,
    /// The same for the window of the Tree Editor.
    pub tree_editor: Library,
    /// The element of the scene whose properties are shown.
    pub selection: SceneItem,
    /// The entity that `SceneItem::Entity` is.
    pub entity: Option<EntityId>,
    /// What the panels of the entities remember between frames.
    pub entity_ui: scene_panel::EntityUi,
    pub road_ui: spline_panel::PathUi,
    pub river_ui: spline_panel::PathUi,
    /// The asset that is dragged from the library over the window.
    pub held: Option<HeldAsset>,
    /// The model that is held over the view, at the place where it would go.
    pub dropping: Option<ModelInstance>,
    /// The effects that the entities play.
    pub effects: EffectPlayback,
    /// Text for the clipboard, which the interface takes.
    pub copy: Option<String>,
    pub settings: settings_panel::SettingsState,
    /// The view of the scene in its window.
    pub pane: Pane,
    pub fps: u32,
    /// Set by the View menu: every setting goes back to its default.
    pub reset_settings: bool,
    /// The logics of the scene, while the game plays.
    pub playing: Option<Session>,
    /// The camera entity that the view shows the scene through, in place of the
    /// editor's camera, which it leaves as it was.
    pub through: Option<EntityId>,
    /// Escape was pressed in the game, which ends it after this frame.
    pub stop_play: bool,
    /// How many lights that mattered the last frame left out, for want of room.
    pub lights_skipped: usize,
    /// The lines that the view draws for the selected entity's components.
    pub guides: Vec<Guide>,
    /// The lines and the dots that the view draws for the tools of the roads and rivers.
    pub road_marks: Vec<RoadMark>,
    /// The lists of the markers of the entities over the view.
    pub markers: markers::Markers,
    /// The layer of the ground that the view lights up, by its slot.
    pub ground_highlight: Option<u8>,
    /// How many times the layout of the panels was reset, for the interface to follow.
    pub layout_resets: u32,
    /// How many times the window of the profiler was asked for.
    pub profiler_requests: u32,
}

impl Shell {
    pub fn new(camera: Camera, animation: Animation) -> Self {
        Self {
            camera,
            animation,
            camera_mode: CameraMode::default(),
            orbit: Orbit::default(),
            render_mode: RenderMode::default(),
            status_bar: true,
            library: Library::new(Side::Library),
            tree_editor: Library::new(Side::Trees),
            selection: SceneItem::default(),
            entity: None,
            entity_ui: Default::default(),
            road_ui: Default::default(),
            river_ui: Default::default(),
            held: None,
            dropping: None,
            effects: Default::default(),
            copy: None,
            settings: Default::default(),
            pane: Pane::default(),
            fps: 0,
            layout_resets: 0,
            profiler_requests: 0,
            reset_settings: false,
            playing: None,
            through: None,
            stop_play: false,
            lights_skipped: 0,
            guides: Vec::new(),
            road_marks: Vec::new(),
            markers: Default::default(),
            ground_highlight: None,
        }
    }

    /// What one of the windows beside the scene shows.
    pub fn side(&self, side: Side) -> &Library {
        match side {
            Side::Library => &self.library,
            Side::Trees => &self.tree_editor,
        }
    }

    pub fn side_mut(&mut self, side: Side) -> &mut Library {
        match side {
            Side::Library => &mut self.library,
            Side::Trees => &mut self.tree_editor,
        }
    }

    /// Asks for the window that edits the asset, with the asset open in it.
    pub fn show_asset(&mut self, state: &mut EditorState, asset: Asset) {
        let window = self.side_mut(Side::of(asset.workspace()));
        window.show_asset(state, asset);
    }

    /// Puts the panels back where the editor opens them.
    pub fn reset_layout(&mut self) {
        self.status_bar = true;
        self.layout_resets += 1;
    }

    /// The camera that the view of the scene is drawn with: the editor's, or that of
    /// the camera entity that the view looks through.
    pub fn view_camera(&self, world: &World) -> Camera {
        self.through
            .and_then(|id| self.camera.through(world, id))
            .unwrap_or(self.camera)
    }

    /// Looks over the whole map.
    pub fn frame_map(&mut self, state: &EditorState) {
        self.camera.frame(state.map.side_m(), state.map.water_level);
    }
}

/// The panels, the menus and the dialogs of the main window, which may change anything.
pub fn panels(ui: &Ui, state: &mut EditorState, shell: &mut Shell, renderer: &mut Renderer) {
    toolbar::draw(ui, state, shell);
    scene_panels(ui, state, shell, renderer);
    menus(ui, state, shell);
    if shell.status_bar {
        scene_status(ui, state, shell);
    }
    // The game holds the mouse, so a dialog waits for its end.
    if shell.playing.is_none() {
        file_menu::dialogs(ui, state);
        generator_panel::running_dialog(ui, state);
    }
}

/// The view of the scene, its tools and the keys, once per frame.
pub fn views(sketch: &Sketch, state: &mut EditorState, shell: &mut Shell, renderer: &mut Renderer) {
    shell.guides.clear();
    shell.road_marks.clear();
    shell.ground_highlight = None;
    shell.dropping = None;
    if shell.stop_play {
        play::stop(state, shell);
    }
    if shell.playing.is_some() {
        let (models, forest, water) = renderer.models_forest_and_water();
        play::frame(sketch, state, shell, models, forest, water);
        return;
    }
    file_menu::shortcuts(sketch, state);
    if sketch.is_key_pressed(VK_HOME) {
        shell.frame_map(state);
    }
    state.view = None;
    shell.pane.size = None;
    scene_view(sketch, state, shell, renderer);
    if shell.pane.size.is_none() {
        shell.pane.input = ViewInput::default();
    }
}

/// Lets go of what is no longer in the scene: an undo took it away, or a file replaced
/// it.
fn forget_missing(state: &EditorState, shell: &mut Shell) {
    if shell.selection == SceneItem::Entity && scene_panel::selected_entity(state, shell).is_none()
    {
        shell.selection = SceneItem::Terrain;
        shell.entity = None;
    }
    // A camera may also be no camera any more.
    if shell.through.is_some_and(|id| {
        !state.entities.contains(id) || state.entities.get::<EntityCamera>(id).is_none()
    }) {
        shell.through = None;
    }
}

/// The panels of the scene: its elements and what they are made of, and the settings.
fn scene_panels(ui: &Ui, state: &mut EditorState, shell: &mut Shell, renderer: &mut Renderer) {
    forget_missing(state, shell);
    scene_panel::draw(ui, state, shell);
    properties_panel::draw(ui, state, shell);
    settings_panel::draw(ui, shell, renderer);
    view_panel::scene_toolbar(ui, state, shell, renderer.models());
}

/// The view of the scene, and the tools at work in it.
fn scene_view(
    sketch: &Sketch,
    state: &mut EditorState,
    shell: &mut Shell,
    renderer: &mut Renderer,
) {
    forget_missing(state, shell);
    let shown = shell.selection == SceneItem::Ground && state.ground.shown;
    shell.ground_highlight = shown.then_some(state.ground.layer);
    // Before the view, so that all of this frame sees the camera where it goes.
    view_panel::frame_key(sketch, state, shell, renderer.models());
    let curve = renderer.look().drop_per_square_metre();
    view_panel::draw(sketch, state, shell, renderer.models(), curve);
    if shell.through.is_some() {
        if sketch.is_key_pressed(VK_ESCAPE) {
            shell.through = None;
        }
    } else {
        entity_tools(sketch, state, shell, renderer);
        match shell.selection {
            SceneItem::Roads => {
                shell.road_marks = spline_tool::update::<roads::network::Style>(sketch, state);
            }
            SceneItem::Rivers => {
                shell.road_marks = spline_tool::update::<rivers::network::Style>(sketch, state);
            }
            _ => {}
        }
    }
    scene_panel::shortcuts(sketch, state, shell);
    spline_panel::shortcuts::<roads::network::Style>(sketch, state, shell);
    spline_panel::shortcuts::<rivers::network::Style>(sketch, state, shell);
    // After the view, so that it sees the one of this frame.
    sculpt::update(sketch, state);
}

/// The tools of the entities, and their markers, over the view of this frame.
fn entity_tools(
    sketch: &Sketch,
    state: &mut EditorState,
    shell: &mut Shell,
    renderer: &mut Renderer,
) {
    // A folder has no place in the view: no handles and no marker.
    let selected =
        scene_panel::selected_entity(state, shell).filter(|&id| !state.entities.is_folder(id));
    let moving = shell.pane.input.flying;
    // Hidden by what is in front of them, unlike the handles drawn next.
    visuals::guides(state, renderer.models(), selected, &mut shell.guides);
    let taken = transform_tool::update(sketch, state, selected, moving);
    let models = renderer.models();
    match markers::update(sketch, state, models, selected, taken, &mut shell.markers) {
        Some(Click::Marker(id)) => scene_panel::select_in_view(state, shell, id),
        Some(Click::Scene(view, ray)) => {
            match model_pick::under(state, renderer.models(), &view, ray) {
                Some(id) => scene_panel::select_in_view(state, shell, id),
                None => scene_panel::clear_selection(shell),
            }
        }
        None => {}
    }
}

/// The menu bar. The interface adds what shows and hides the panels to the View menu.
fn menus(ui: &Ui, state: &mut EditorState, shell: &mut Shell) {
    ui.menu("File", || file_menu::items(ui, state));
    ui.menu("Edit", || sculpt::edit_menu(ui, state));
    ui.menu("View", || {
        ui.menu_toggle("Status bar", &mut shell.status_bar);
        if ui.menu_item("Profiler", "", true) {
            shell.profiler_requests += 1;
        }
        ui.menu_separator();
        if ui.menu_item("Frame the map", "Home", true) {
            shell.frame_map(state);
        }
        if ui.menu_item("Reset layout", "", true) {
            shell.reset_layout();
        }
        if ui.menu_item("Reset all settings", "", true) {
            shell.reset_settings = true;
        }
    });
}

/// The facts of the map on the left of the status bar, and the controls on the right.
fn scene_status(ui: &Ui, state: &EditorState, shell: &Shell) {
    let map = &state.map;
    let side_km = map.side_m() / 1000.0;
    let mut description = format!(
        "{side_km:.2} x {side_km:.2} km   |   {samples} x {samples} samples   |   \
         {step:.2} m spacing",
        samples = map.samples(),
        step = map.step_m,
    );
    // The game moves the camera, and nothing that it does is shown here.
    if shell.playing.is_none() {
        let eye = shell.camera.eye;
        description += &format!("   |   Camera {:.0}, {:.0}, {:.0} m", eye.x, eye.y, eye.z);
    }
    if shell.lights_skipped > 0 {
        description += &format!(
            "   |   {} lights not drawn (the strongest {} are)",
            shell.lights_skipped,
            crate::scene::MAX_LIGHTS
        );
    }
    let speed = shell.camera.speed_kmh;
    let controls = match shell.camera_mode {
        _ if shell.playing.is_some() => format!("Esc leaves Play   |   {} FPS", shell.fps),
        CameraMode::Fly if shell.pane.input.flying => {
            format!("WASD, Q/E fly  Shift faster  Wheel {speed:.0} km/h")
        }
        CameraMode::Fly => format!(
            "Wheel brush size   Hold the right button to fly   |   {} FPS",
            shell.fps
        ),
        CameraMode::Orbit => {
            let mouse = if scene_panel::selected_entity(state, shell).is_some() {
                "Middle button orbit   Shift + middle button slide   Wheel closer"
            } else if state.tool_active() {
                "Middle button look   Shift + middle button slide   Wheel brush size"
            } else {
                "Middle button look   Shift + middle button slide   Wheel move"
            };
            format!("{mouse}   |   {} FPS", shell.fps)
        }
    };
    ui.status(description, controls);
}
