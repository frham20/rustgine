//! What the editor shows and answers to, on the thread of the engine: the panels as
//! forms (`form`), and the views, which the engine draws itself (`interface::Sketch`).
//! Where the panels are in the window is up to `editor/shell`.

pub mod atmosphere_group;
pub mod biome_group;
pub mod biome_library;
pub mod biome_panel;
pub mod biome_preview;
pub mod entity_panel;
pub mod file_menu;
pub mod form;
pub mod generator_panel;
pub mod hdr_panel;
pub mod icons;
pub mod model_panel;
pub mod model_preview;
pub mod orbit;
pub mod panels;
pub mod play;
pub mod properties_panel;
pub mod scene_panel;
pub mod settings_panel;
pub mod toolbar;
pub mod tree_library;
pub mod tree_panel;
pub mod tree_preview;
pub mod view_panel;

use super::{
    tools::{
        markers::{self, Click},
        model_pick, sculpt, transform_tool, visuals,
    },
    EditorState,
};
use crate::{
    camera::Camera,
    ecs::{
        component::Camera as EntityCamera,
        id::{EntityId, ModelId},
        world::World,
    },
    interface::{Sketch, VK_ESCAPE, VK_HOME},
    player::Player,
    renderer::{Guide, RenderMode, Renderer},
    scene::{Animation, ModelInstance},
};
use form::Ui;
use glam::Vec2;
use view_panel::ViewInput;

/// What the window is for: each has its own panels and its own layout.
#[derive(Clone, Copy, PartialEq, Eq, Default, Debug)]
pub enum Workspace {
    /// The scene: its sky, its terrain and its biomes, with the tools that edit
    /// them.
    #[default]
    Scene,
    /// The trees: their parameters and their preview.
    Trees,
    /// The biomes: the trees and the grass of a map, seen on a test patch.
    Biomes,
    /// The models: the library, the import, the preview and the distances of a model.
    Models,
}

pub const WORKSPACES: [Workspace; 4] = [
    Workspace::Scene,
    Workspace::Trees,
    Workspace::Biomes,
    Workspace::Models,
];

impl Workspace {
    pub fn name(self) -> &'static str {
        match self {
            Self::Scene => "Scene",
            Self::Trees => "Trees",
            Self::Biomes => "Biomes",
            Self::Models => "Models",
        }
    }

    /// Whether the right button flies over the view, rather than turn what it shows.
    pub fn flies(self) -> bool {
        matches!(self, Self::Scene | Self::Biomes)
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
    /// The forest and the grass of the map, a child of the terrain.
    Biomes = 2,
    /// One of the entities, which `Shell::entity` says.
    Entity = 3,
    /// Nothing: a click in the view on nothing that can be selected leaves this.
    None = 4,
}

/// A model that is dragged from the library over the view.
#[derive(Clone, Copy)]
pub struct HeldModel {
    pub model: ModelId,
    /// Where the mouse is, in pixels.
    pub at: Vec2,
    /// It was let go there.
    pub dropped: bool,
}

/// The state of the window around the map: its panels and the camera.
pub struct Shell {
    pub camera: Camera,
    pub animation: Animation,
    /// How the view draws the scene.
    pub render_mode: RenderMode,
    /// Whether the status bar is shown.
    pub status_bar: bool,
    pub workspace: Workspace,
    /// The element of the scene whose properties are shown.
    pub selection: SceneItem,
    /// The entity that `SceneItem::Entity` is.
    pub entity: Option<EntityId>,
    /// What the panels of the entities remember between frames.
    pub entity_ui: scene_panel::EntityUi,
    /// What the lists of models remember between frames.
    pub model_ui: model_panel::ModelUi,
    pub held_model: Option<HeldModel>,
    /// The model that is held over the view, at the place where it would go.
    pub dropping: Option<ModelInstance>,
    /// Text for the clipboard, which the interface takes.
    pub copy: Option<String>,
    pub settings: settings_panel::SettingsState,
    pub view_input: ViewInput,
    /// Physical pixels per interface unit.
    pub scale: f32,
    /// Mouse movement in pixels while the cursor is held for mouse look.
    pub look: Option<Vec2>,
    /// The size in pixels of the view that this frame shows, if it shows one.
    pub scene_size: Option<[u32; 2]>,
    /// The place of the view of the workspace in the window, in physical pixels: left,
    /// top, right, bottom. `None` while the interface shows none.
    pub view_rect: Option<[f32; 4]>,
    pub fps: u32,
    /// Set by the View menu: every setting goes back to its default.
    pub reset_settings: bool,
    /// The person that the camera is while the game plays.
    pub playing: Option<Player>,
    /// The camera entity that the view shows the scene through, in place of the
    /// editor's camera, which it leaves as it was.
    pub through: Option<EntityId>,
    /// Escape was pressed in the game, which ends it after this frame.
    pub stop_play: bool,
    /// How many lights that mattered the last frame left out, for want of room.
    pub lights_skipped: usize,
    /// The lines that the view draws for the selected entity's components.
    pub guides: Vec<Guide>,
    /// How many times the layout of the panels was reset, for the interface to follow.
    pub layout_resets: u32,
}

impl Shell {
    pub fn new(camera: Camera, animation: Animation) -> Self {
        Self {
            camera,
            animation,
            render_mode: RenderMode::default(),
            status_bar: true,
            workspace: Workspace::default(),
            selection: SceneItem::default(),
            entity: None,
            entity_ui: Default::default(),
            model_ui: Default::default(),
            held_model: None,
            dropping: None,
            copy: None,
            settings: Default::default(),
            view_input: ViewInput::default(),
            scale: 1.0,
            look: None,
            scene_size: None,
            view_rect: None,
            fps: 0,
            layout_resets: 0,
            reset_settings: false,
            playing: None,
            through: None,
            stop_play: false,
            lights_skipped: 0,
            guides: Vec::new(),
        }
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

/// The panels, the menus and the dialogs, which may change anything.
pub fn panels(ui: &Ui, state: &mut EditorState, shell: &mut Shell, renderer: &mut Renderer) {
    toolbar::draw(ui, state, shell);
    // The rest is still that of the workspace that is on screen, or of the next one.
    match shell.workspace {
        Workspace::Scene => scene_panels(ui, state, shell, renderer),
        Workspace::Trees => trees_panels(ui, state),
        Workspace::Biomes => {
            view_panel::toolbar(ui, shell);
            biome_panel::draw(ui, state);
            biome_library::draw(ui, state);
        }
        Workspace::Models => models_panels(ui, state, shell),
    }
    menus(ui, state, shell);
    if shell.status_bar {
        status_bar(ui, state, shell);
    }
    file_menu::dialogs(ui, state);
    generator_panel::running_dialog(ui, state);
}

/// The view of the workspace, its tools and the keys, once per frame.
pub fn views(sketch: &Sketch, state: &mut EditorState, shell: &mut Shell, renderer: &mut Renderer) {
    shell.guides.clear();
    shell.dropping = None;
    if shell.stop_play {
        play::stop(shell);
    }
    if shell.playing.is_some() {
        play::frame(sketch, state, shell);
        return;
    }
    file_menu::shortcuts(sketch, state);
    if sketch.is_key_pressed(VK_HOME) {
        frame(state, shell);
    }
    state.view = None;
    shell.scene_size = None;
    if shell.workspace == Workspace::Scene {
        scene_view(sketch, state, shell, renderer);
    } else {
        shell.through = None;
        match shell.workspace {
            Workspace::Trees => tree_preview::draw(sketch, &mut state.tree_editor, shell),
            Workspace::Models => model_preview::draw(sketch, state, renderer.models(), shell),
            _ => biome_preview::draw(sketch, state, shell),
        }
    }
    if shell.scene_size.is_none() {
        shell.view_input = ViewInput::default();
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
    let added = model_panel::beside_scene(ui, &mut state.models, &mut shell.model_ui);
    if let Some(model) = added {
        scene_panel::add_model(state, shell, model, None);
    }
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
    // Before the view, so that all of this frame sees the camera where it goes.
    view_panel::frame_key(sketch, state, shell, renderer.models());
    let curve = renderer.look().drop_per_square_metre();
    view_panel::draw(sketch, state, shell, curve);
    if shell.through.is_some() {
        if sketch.is_key_pressed(VK_ESCAPE) {
            shell.through = None;
        }
    } else {
        entity_tools(sketch, state, shell, renderer);
    }
    scene_panel::shortcuts(sketch, state, shell);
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
    let flying = shell.view_input.flying;
    // Hidden by what is in front of them, unlike the handles drawn next.
    shell.guides = visuals::guides(state, renderer.models(), selected);
    let taken = transform_tool::update(sketch, state, selected, flying);
    match markers::update(sketch, state, renderer.models(), selected, taken) {
        Some(Click::Marker(id)) => scene_panel::select(state, shell, id),
        Some(Click::Scene(view, ray)) => {
            match model_pick::under(state, renderer.models(), &view, ray) {
                Some(id) => scene_panel::select(state, shell, id),
                None => scene_panel::clear_selection(shell),
            }
        }
        None => {}
    }
}

/// The panels of the trees.
fn trees_panels(ui: &Ui, state: &mut EditorState) {
    let before = state.map.biome.clone();
    if tree_panel::parameters(ui, &mut state.tree_editor, &mut state.map.biome) {
        // Taking the tree for the map is one step that Undo takes back.
        let after = std::mem::replace(&mut state.map.biome, before);
        state.history.replace_biome(&mut state.map, after);
        state.unsaved = true;
    }
    let error = state.files.error_mut();
    tree_library::draw(ui, &mut state.tree_editor, error);
    tree_preview::toolbar(ui, &mut state.tree_editor);
}

/// The panels of the models.
fn models_panels(ui: &Ui, state: &mut EditorState, shell: &mut Shell) {
    let library = &mut state.models;
    let added = model_panel::library(
        ui,
        library,
        &mut shell.model_ui,
        &state.entities,
        state.files.error_mut(),
    );
    model_panel::facts(ui, library);
    model_preview::toolbar(ui, library, &mut state.model_view);
    if let Some(model) = added {
        scene_panel::add_model(state, shell, model, None);
        shell.workspace = Workspace::Scene;
    }
}

/// The menu bar. The interface adds what shows and hides the panels to the View menu.
fn menus(ui: &Ui, state: &mut EditorState, shell: &mut Shell) {
    ui.menu("File", || file_menu::items(ui, state));
    ui.menu("Edit", || sculpt::edit_menu(ui, state));
    ui.menu("View", || {
        ui.menu_toggle("Status bar", &mut shell.status_bar);
        ui.menu_separator();
        if ui.menu_item("Frame the map", "Home", true) {
            frame(state, shell);
        }
        if ui.menu_item("Reset layout", "", true) {
            shell.reset_layout();
        }
        if ui.menu_item("Reset all settings", "", true) {
            shell.reset_settings = true;
        }
    });
}

/// Puts the camera of the workspace back: over the map, or at the forest of the
/// preview.
fn frame(state: &mut EditorState, shell: &mut Shell) {
    if shell.workspace == Workspace::Biomes {
        state.biomes.reset_camera();
    } else {
        shell.frame_map(state);
    }
}

/// The facts of the workspace on the left, and the controls on the right.
fn status_bar(ui: &Ui, state: &EditorState, shell: &Shell) {
    let fps = shell.fps;
    let (left, right) = match shell.workspace {
        Workspace::Biomes => {
            let biome = &state.biomes.edited;
            (
                format!(
                    "Biome {}   |   {} trees   |   Forest density {:.2}   |   Grass {} %",
                    biome.name,
                    biome.trees.len(),
                    biome.forest_density,
                    biome.grass.density_percent,
                ),
                format!("Hold the right button to fly   |   {fps} FPS"),
            )
        }
        Workspace::Models => (
            match state.models.entries().len() {
                1 => "1 model".to_owned(),
                count => format!("{count} models"),
            },
            format!("{fps} FPS"),
        ),
        Workspace::Trees => {
            let mesh = state.tree_editor.mesh();
            (
                format!(
                    "Tree   |   {:.1} m high, {:.1} m wide   |   {} triangles   |   Seed {}",
                    mesh.max.y,
                    mesh.crown_diameter(),
                    mesh.triangle_count(),
                    state.tree_editor.params.seed,
                ),
                format!("Drag to turn   Wheel to zoom   |   {fps} FPS"),
            )
        }
        Workspace::Scene => (
            scene_status(state, shell),
            if shell.view_input.flying {
                format!(
                    "WASD, Q/E fly  Shift faster  Wheel {:.0} km/h",
                    shell.camera.speed_kmh
                )
            } else {
                format!("Wheel brush size   Hold the right button to fly   |   {fps} FPS")
            },
        ),
    };
    ui.status(left, right);
}

fn scene_status(state: &EditorState, shell: &Shell) -> String {
    let map = &state.map;
    let side_km = map.side_m() / 1000.0;
    let eye = shell.camera.eye;
    let mut description = format!(
        "{side_km:.2} x {side_km:.2} km   |   {samples} x {samples} samples   |   \
         {step:.2} m spacing   |   Camera {x:.0}, {y:.0}, {z:.0} m",
        samples = map.samples(),
        step = map.step_m,
        x = eye.x,
        y = eye.y,
        z = eye.z,
    );
    if shell.lights_skipped > 0 {
        description += &format!(
            "   |   {} lights not drawn (the strongest {} are)",
            shell.lights_skipped,
            crate::scene::MAX_LIGHTS
        );
    }
    description
}
