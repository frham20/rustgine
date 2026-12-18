//! The terrain editor, which is the default mode.

mod app;
mod biome_editor;
mod biome_library;
mod map_file;
mod measure;
mod persist;
mod tools;
mod tree_editor;
mod tree_library;
mod ui;

pub use app::run;

use crate::ecs::world::World;
use crate::terrain::{
    generator::GeneratorParams,
    map::{DirtyRect, TerrainMap},
    trees::Area,
};
use glam::{Mat4, Vec3};
use std::path::PathBuf;
use tools::{brush::Brush, history::History, tree_tool::TreeTool};

/// What the renderer has to refresh after the current frame.
#[derive(Clone, Copy, Default, PartialEq, Eq)]
pub enum MapChange {
    #[default]
    None,
    /// Samples of the map on screen were edited.
    Region(DirtyRect),
    /// Another map, or too much of it changed to refresh by area.
    Replaced,
}

/// The 3D view as it was last drawn. The view panel writes it every frame and
/// the tools read it.
#[derive(Clone, Copy)]
pub struct ViewState {
    /// World to clip space of the camera that drew the view.
    pub view_projection: Mat4,
    /// Metres that the view lowers a point per square metre of its distance, for
    /// the curve of the Earth.
    pub curve: f32,
    /// The image, in interface coordinates.
    pub position: [f32; 2],
    pub size: [f32; 2],
    /// Origin and direction of the world ray under the mouse, while the mouse is
    /// over the view and the camera is not flying.
    pub ray: Option<(Vec3, Vec3)>,
    /// The left button went down over the view and is still held.
    pub pressed: bool,
}

/// Everything the editor owns. Panels and menus read and change it.
pub struct EditorState {
    pub map: TerrainMap,
    /// The entities of the scene. They are saved with the map but are not part
    /// of it: generating a map leaves them where they are.
    pub entities: World,
    pub history: History,
    /// The active tool and its settings.
    pub brush: Brush,
    /// The settings of the generation panel.
    pub generator: GeneratorParams,
    /// The file that the map was loaded from or saved to.
    pub path: Option<PathBuf>,
    /// `None` while the view panel is hidden.
    pub view: Option<ViewState>,
    /// The settings of the tree brush and eraser.
    pub trees: TreeTool,
    /// The tree that the Trees workspace edits.
    pub tree_editor: tree_editor::TreeEditor,
    /// The biome that the Biomes workspace edits.
    pub biomes: biome_editor::BiomeEditor,
    /// Taken by the frame loop after each frame.
    pub change: MapChange,
    /// Where the trees placed by hand changed, taken after each frame like
    /// `change`.
    pub tree_change: Option<Area>,
    /// The map has changed since it was last loaded or saved.
    pub unsaved: bool,
    /// The state of the File menu.
    files: ui::file_menu::FileMenu,
    /// The state of the generation panel.
    generation: ui::generator_panel::Generation,
}

impl EditorState {
    pub fn new() -> Self {
        let map = TerrainMap::default();
        Self {
            // The vista panel shows the vista of the map that is open.
            generator: GeneratorParams {
                vista: map.vista,
                ..GeneratorParams::default()
            },
            map,
            entities: World::default(),
            history: History::default(),
            brush: Brush::default(),
            path: None,
            view: None,
            trees: Default::default(),
            tree_editor: tree_editor::TreeEditor::new(),
            biomes: biome_editor::BiomeEditor::new(),
            change: MapChange::None,
            tree_change: None,
            unsaved: false,
            files: Default::default(),
            generation: Default::default(),
        }
    }

    /// Asks for `rect` to be refreshed on screen.
    pub fn mark_region(&mut self, rect: DirtyRect) {
        self.unsaved |= !rect.is_empty();
        self.change = match self.change {
            _ if rect.is_empty() => self.change,
            MapChange::None => MapChange::Region(rect),
            MapChange::Region(other) => MapChange::Region(other.union(rect)),
            MapChange::Replaced => MapChange::Replaced,
        };
    }

    /// The entities, for a change that is one undo step. Call it before the change.
    /// The step ends when no field is being edited any more.
    pub fn edit_entities(&mut self) -> &mut World {
        self.history.touch_entities(&self.entities);
        self.unsaved = true;
        &mut self.entities
    }

    /// Asks for the forest to be scattered again under `area`, where trees were
    /// placed or erased.
    pub fn mark_trees(&mut self, area: Area) {
        self.unsaved = true;
        self.tree_change = Some(self.tree_change.map_or(area, |old| old.union(area)));
    }

    /// Whether a tool that edits the terrain is selected.
    pub fn tool_active(&self) -> bool {
        self.brush.enabled || self.trees.is_active()
    }

    /// Whether the map is being generated, which keeps the game from starting.
    pub fn generation_running(&self) -> bool {
        self.generation.is_running()
    }

    /// Leaves the tool in use, so that no tool is selected.
    pub fn deselect_tool(&mut self) {
        self.brush.enabled = false;
        self.trees.settings.mode = tools::tree_tool::Mode::Off;
    }

    /// Asks for the whole map to be shown again, for example after New or Open.
    pub fn mark_replaced(&mut self) {
        // The panel shows the vista of the map that is open.
        self.generator.vista = self.map.vista;
        self.unsaved = true;
        self.change = MapChange::Replaced;
    }
}
