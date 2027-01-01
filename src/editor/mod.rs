//! The terrain editor, which is the default mode.

mod app;
mod asset_folder;
mod asset_tree;
mod assets;
mod biome_editor;
mod effect_library;
mod effect_playback;
mod effect_view;
mod file_name;
mod heights;
mod import_names;
mod map_file;
mod map_text;
mod material_library;
mod mcp;
mod measure;
mod model_adopt;
mod model_library;
mod model_view;
mod paint_file;
mod persist;
mod references;
mod shell;
mod texture_library;
mod texture_view;
mod tools;
mod tree_editor;
mod ui;
mod watch;

pub use shell::{capture, run};

use crate::biomes::biome::Biome;
use crate::camera::view_ray;
use crate::content;
use crate::ecs::world::World;
use crate::rivers::{self, network::RiverNetwork};
use crate::roads::{self, network::RoadNetwork};
use crate::terrain::{
    generator::GeneratorParams,
    ground::Ground,
    map::{DirtyRect, TerrainMap},
    trees::Area,
};
use glam::{Mat4, Vec2, Vec3, Vec4};
use std::path::PathBuf;
use tools::{
    brush::Brush, history::History, spline_tool, spline_tool::SplineTool,
    transform_tool::TransformTool, tree_tool::TreeTool,
};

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
    /// Where the camera that drew the view is.
    pub eye: Vec3,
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

/// Nearest distance in front of the camera, in metres, at which anything is
/// drawn over the view.
const NEAR_CLIP: f32 = 0.1;

impl ViewState {
    /// A point of the world as the view draws it: lowered by the curve of the
    /// Earth, by its horizontal distance from the camera.
    pub fn lowered(&self, point: Vec3) -> Vec3 {
        let away = Vec2::new(point.x - self.eye.x, point.z - self.eye.z);
        point - Vec3::Y * (self.curve * away.length_squared())
    }

    /// The point of the world that `lowered` made this point from.
    pub fn raised(&self, point: Vec3) -> Vec3 {
        let away = Vec2::new(point.x - self.eye.x, point.z - self.eye.z);
        point + Vec3::Y * (self.curve * away.length_squared())
    }

    /// Where a point of the world is in the interface, and how far in front of the
    /// camera it is, if it is in front.
    pub fn project(&self, point: Vec3) -> Option<([f32; 2], f32)> {
        let clip: Vec4 = self.view_projection * self.lowered(point).extend(1.0);
        if clip.w < NEAR_CLIP {
            return None;
        }
        let [left, top] = self.position;
        let [width, height] = self.size;
        Some((
            [
                left + (0.5 + 0.5 * clip.x / clip.w) * width,
                top + (0.5 - 0.5 * clip.y / clip.w) * height,
            ],
            clip.w,
        ))
    }

    /// The ray of the view through a point of the interface: its origin, and its
    /// direction, in the world as `lowered` draws it.
    pub fn ray_through(&self, point: Vec2) -> (Vec3, Vec3) {
        let ndc = (point - Vec2::from(self.position)) / Vec2::from(self.size)
            * Vec2::new(2.0, -2.0)
            + Vec2::new(-1.0, 1.0);
        (self.eye, view_ray(self.view_projection, ndc))
    }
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
    /// The settings of the brushes of the ground paint.
    pub ground: tools::paint_tool::Settings,
    /// The settings of the tree brush and eraser.
    pub trees: TreeTool,
    /// The tools of the roads and the road that is selected.
    pub roads: SplineTool<roads::network::Style>,
    /// The same for the rivers.
    pub rivers: SplineTool<rivers::network::Style>,
    /// The Move, Rotate and Scale tools.
    pub transform: TransformTool,
    /// The tree that the Asset Library edits.
    pub tree_editor: tree_editor::TreeEditor,
    /// The biome that the Asset Library edits.
    pub biomes: biome_editor::BiomeEditor,
    /// The models that the entities can show, and their import.
    pub models: model_library::ModelLibrary,
    /// How the Asset Library looks at the chosen model.
    pub model_view: model_view::ModelView,
    /// The materials that the models refer to.
    pub materials: material_library::MaterialLibrary,
    /// The textures that the materials refer to.
    pub textures: texture_library::TextureLibrary,
    pub effects: effect_library::EffectLibrary,
    /// How the Asset Library looks at the chosen texture.
    pub texture_view: texture_view::TextureView,
    /// Where the texture that is being imported goes, if not at the top of the library.
    pub texture_into: Option<asset_tree::FolderId>,
    /// The folders of the Asset Library.
    pub folders: asset_tree::AssetTree,
    /// What could not be done to the content folder at start, and why.
    pub content_problems: Vec<String>,
    /// Tells when another program has changed the content folder.
    pub watch: watch::Watch,
    /// Where the model that is being imported goes, if not at the top of the library.
    pub import_into: Option<asset_tree::FolderId>,
    /// How the Asset Library looks at the chosen material, on its sphere.
    pub material_view: model_view::ModelView,
    pub effect_view: effect_view::EffectView,
    /// Taken by the frame loop after each frame.
    pub change: MapChange,
    /// Where the trees placed by hand changed, taken after each frame like
    /// `change`.
    pub tree_change: Option<Area>,
    /// Where the paint of the ground changed, in its texels, until the renderer has
    /// taken it.
    pub paint_change: Option<DirtyRect>,
    /// The map has changed since it was last loaded or saved.
    pub unsaved: bool,
    /// Another map took the place of the one that was open, and the Scene panel has not
    /// folded its tree for it yet.
    pub map_opened: bool,
    /// The state of the File menu.
    files: ui::file_menu::FileMenu,
    /// The state of the generation panel.
    generation: ui::generator_panel::Generation,
    /// The spacing that is being chosen for the open map, if it is not the one it has.
    spacing_m: Option<f32>,
}

impl EditorState {
    pub fn new() -> Self {
        let map = TerrainMap::default();
        let root = content::root();
        let content_problems = root.as_deref().map_or_else(Vec::new, |root| {
            let mut problems = Vec::new();
            if let Err(error) = std::fs::create_dir_all(root) {
                problems.push(format!("{}: {error}", root.display()));
            }
            let origins = model_library::origins();
            problems.extend(model_adopt::adopt_models(root, origins.as_deref()));
            problems
        });
        for problem in &content_problems {
            eprintln!("Content folder: {problem}");
        }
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
            ground: Default::default(),
            path: None,
            view: None,
            trees: Default::default(),
            roads: Default::default(),
            rivers: Default::default(),
            transform: Default::default(),
            tree_editor: tree_editor::TreeEditor::new(root.clone()),
            biomes: biome_editor::BiomeEditor::new(root.clone()),
            models: model_library::ModelLibrary::open(root.clone()),
            model_view: Default::default(),
            materials: material_library::MaterialLibrary::open(root.clone()),
            textures: texture_library::TextureLibrary::open(root.clone()),
            effects: effect_library::EffectLibrary::open(root.clone()),
            texture_view: Default::default(),
            texture_into: None,
            watch: watch::Watch::new(root.clone()),
            folders: asset_tree::AssetTree::open(root),
            content_problems,
            import_into: None,
            material_view: Default::default(),
            effect_view: Default::default(),
            change: MapChange::None,
            tree_change: None,
            paint_change: None,
            unsaved: false,
            map_opened: false,
            files: Default::default(),
            generation: Default::default(),
            spacing_m: None,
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

    /// Asks for the paint of the ground to be shown again within `rect`, in its texels.
    pub fn mark_paint(&mut self, rect: DirtyRect) {
        if !rect.is_empty() {
            self.unsaved = true;
            self.paint_change = Some(self.paint_change.map_or(rect, |old| old.union(rect)));
        }
    }

    /// Changes the layers of the ground, as a part of one undo step that ends when
    /// nothing is held any more.
    pub fn edit_ground(&mut self, ground: Ground) {
        if ground != self.map.ground {
            self.history.touch_ground(&self.map);
            self.map.ground = ground;
            self.unsaved = true;
        }
    }

    /// Gives the layer of `slot` of the ground a biome, or none, as a part of the undo
    /// step of `edit_ground`.
    pub fn set_layer_biome(&mut self, slot: u8, biome: Option<Biome>) -> Result<(), String> {
        let mut ground = self.map.ground.clone();
        ground.set_biome(slot, biome, &self.map.trees.placed)?;
        self.edit_ground(ground);
        Ok(())
    }

    /// Whether a tool that edits the terrain is selected.
    pub fn tool_active(&self) -> bool {
        self.brush.enabled
            || self.trees.is_active()
            || self.ground.mode != tools::paint_tool::Mode::Off
    }

    /// Whether the map is being generated, which keeps the game from starting.
    pub fn generation_running(&self) -> bool {
        self.generation.is_running()
    }

    /// Whether a tool is selected, of the terrain, of the roads, of the rivers or of the
    /// entities.
    pub fn any_tool_active(&self) -> bool {
        self.tool_active()
            || self.roads.is_active()
            || self.rivers.is_active()
            || self.transform.tool.is_some()
    }

    /// Changes the roads and the ground under them, as a part of one undo step that ends
    /// when nothing is held any more.
    pub fn edit_roads<T>(&mut self, edit: impl FnOnce(&mut RoadNetwork) -> T) -> T {
        let mut network = self.map.roads.network().clone();
        let result = edit(&mut network);
        if network != *self.map.roads.network() {
            self.history.touch_roads(&self.map);
            let changed = self.map.set_roads(network);
            self.mark_region(changed);
            self.unsaved = true;
        }
        result
    }

    /// Changes the rivers and the ground under them, as a part of one undo step that ends
    /// when nothing is held any more.
    pub fn edit_rivers<T>(&mut self, edit: impl FnOnce(&mut RiverNetwork) -> T) -> T {
        let mut network = self.map.courses.network().clone();
        let result = edit(&mut network);
        if network != *self.map.courses.network() {
            self.history.touch_rivers(&self.map);
            let changed = self.map.set_rivers(network);
            self.mark_region(changed);
            self.unsaved = true;
        }
        result
    }

    /// Puts the brushes and the tools of the roads and of the rivers down, and leaves the
    /// tools of the entities as they are.
    pub fn deselect_brushes(&mut self) {
        self.brush.enabled = false;
        self.ground.mode = tools::paint_tool::Mode::Off;
        self.trees.settings.mode = tools::tree_tool::Mode::Off;
        self.roads.set_mode(spline_tool::Mode::Off);
        self.rivers.set_mode(spline_tool::Mode::Off);
    }

    /// Leaves the tool in use, so that no tool is selected.
    pub fn deselect_tool(&mut self) {
        self.deselect_brushes();
        self.transform.tool = None;
    }

    /// Asks for the whole map to be shown again, for example after New or Open.
    pub fn mark_replaced(&mut self) {
        // The panel shows the vista of the map that is open.
        self.generator.vista = self.map.vista;
        self.spacing_m = None;
        self.unsaved = true;
        self.change = MapChange::Replaced;
    }
}
