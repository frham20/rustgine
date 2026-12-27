//! The tree brush and the tree eraser. A stroke sows trees until the brush
//! disc holds as many as the density asks for, so that holding the brush still
//! adds nothing more, and never closer than the minimum spacing. The eraser
//! deletes the placed trees under the disc and hides the automatic forest there.

use super::gizmo;
use crate::editor::{
    ui::{
        form::{Scale, Ui},
        icons::Icon,
        panels::{label, logarithmic, toggle, value_column},
    },
    EditorState, ViewState,
};
use crate::interface::Sketch;
use crate::terrain::ground::Ground;
use crate::terrain::trees::{
    Area, PlacedTree, TreeLayer, ANY_SPECIES, MAX_HEIGHT_M, MAX_PLACED, MIN_HEIGHT_M,
};
use glam::Vec2;
use std::{collections::HashMap, f32::consts::TAU};

pub(in crate::editor) const MIN_RADIUS_M: f32 = 5.0;
pub(in crate::editor) const MAX_RADIUS_M: f32 = 500.0;
const MIN_DENSITY: f32 = 0.2;
const MAX_DENSITY: f32 = 8.0;
const MIN_SPACING_M: f32 = 1.0;
const MAX_SPACING_M: f32 = 30.0;
/// The most trees that one frame of a stroke adds, so that a large brush fills
/// its disc over a moment instead of in one step.
const MAX_PER_FRAME: usize = 150;
/// The eraser hides the forest with a new disc once the brush has moved this
/// fraction of its radius from the last one.
const DISC_STEP: f32 = 0.2;
/// The look shared by every tree when they do not turn at random.
const FIXED_SEED: f32 = 0.55;
/// Side of the cells of the index of the trees that a stroke works with.
const CELL_M: f32 = 16.0;

#[derive(Clone, Copy, PartialEq, Eq, Default)]
pub enum Mode {
    /// The sculpting brush is active.
    #[default]
    Off,
    Plant,
    Erase,
}

impl Mode {
    pub fn is_tree(self) -> bool {
        self != Self::Off
    }
}

#[derive(Clone, Copy)]
pub struct Settings {
    pub mode: Mode,
    pub radius_m: f32,
    /// Trees per 100 m² of the brush disc.
    pub density: f32,
    pub spacing_m: f32,
    pub min_height_m: f32,
    pub max_height_m: f32,
    pub random_rotation: bool,
    /// The tree of a biome that is planted, or `ANY_SPECIES` for the mix of the biome
    /// of each place.
    pub species: u8,
}

impl Default for Settings {
    fn default() -> Self {
        Self {
            mode: Mode::Off,
            radius_m: 40.0,
            density: 1.5,
            spacing_m: 4.0,
            min_height_m: 12.0,
            max_height_m: 24.0,
            random_rotation: true,
            species: ANY_SPECIES,
        }
    }
}

/// What the stroke in progress remembers.
#[derive(Default)]
struct Stroke {
    /// The trees already placed, to keep the spacing and to count the disc.
    index: Option<Index>,
    /// The centre of the last disc that the eraser hid the forest with.
    last_disc: Option<Vec2>,
    /// The brush moved on without a disc: where, and how large.
    tail: Option<(Vec2, f32)>,
}

pub struct TreeTool {
    pub settings: Settings,
    stroke: Stroke,
    rng: u32,
}

impl Default for TreeTool {
    fn default() -> Self {
        Self {
            settings: Settings::default(),
            stroke: Stroke::default(),
            rng: 0x9e37_79b9,
        }
    }
}

impl TreeTool {
    pub fn is_active(&self) -> bool {
        self.settings.mode.is_tree()
    }

    /// A number in `0..1`.
    pub fn random(&mut self) -> f32 {
        self.rng ^= self.rng << 13;
        self.rng ^= self.rng >> 17;
        self.rng ^= self.rng << 5;
        (self.rng >> 8) as f32 / 16_777_216.0
    }
}

/// The positions of the placed trees by cell.
struct Index(HashMap<(i32, i32), Vec<Vec2>>);

fn cell(p: Vec2) -> (i32, i32) {
    ((p.x / CELL_M).floor() as i32, (p.y / CELL_M).floor() as i32)
}

impl Index {
    fn new(layer: &TreeLayer) -> Self {
        let mut index = Self(HashMap::new());
        for tree in &layer.placed {
            index.insert(tree.position);
        }
        index
    }

    fn insert(&mut self, p: Vec2) {
        self.0.entry(cell(p)).or_default().push(p);
    }

    /// Calls `visit` with the trees within `radius` of `center` until it says
    /// to stop. Returns whether it did.
    fn visit(&self, center: Vec2, radius: f32, mut visit: impl FnMut(Vec2) -> bool) -> bool {
        let (lo, hi) = (cell(center - radius), cell(center + radius));
        let r2 = radius * radius;
        for z in lo.1..=hi.1 {
            for x in lo.0..=hi.0 {
                let Some(trees) = self.0.get(&(x, z)) else {
                    continue;
                };
                for &p in trees {
                    if p.distance_squared(center) < r2 && visit(p) {
                        return true;
                    }
                }
            }
        }
        false
    }

    fn count_within(&self, center: Vec2, radius: f32) -> usize {
        let mut count = 0;
        self.visit(center, radius, |_| {
            count += 1;
            false
        });
        count
    }

    fn any_within(&self, center: Vec2, radius: f32) -> bool {
        self.visit(center, radius, |_| true)
    }
}

/// Runs once per frame while a tree tool is active, with the point of the
/// terrain under the mouse.
pub fn update(sketch: &Sketch, state: &mut EditorState, view: &ViewState, center: Vec2) {
    let settings = state.trees.settings;
    if view.pressed {
        let erase = settings.mode == Mode::Erase || sketch.input.shift();
        if erase {
            erase_at(state, center);
        } else {
            plant_at(state, center);
        }
    }
    gizmo::trees(
        sketch,
        view,
        &state.map,
        &settings,
        sketch.input.shift(),
        center,
    );
}

/// Ends the stroke: the eraser hides the forest under its last position too.
pub fn finish_stroke(state: &mut EditorState) {
    let stroke = std::mem::take(&mut state.trees.stroke);
    if let Some((center, radius)) = stroke.tail {
        let area = Area::around(center, radius);
        state.history.touch_trees(&state.map, area);
        if state.map.trees.erase(center, radius, true) {
            state.mark_trees(area);
        }
    }
}

pub(in crate::editor) fn plant_at(state: &mut EditorState, center: Vec2) {
    // A map with no tree in its biomes has nothing to plant.
    if !state.map.ground.has_trees() {
        return;
    }
    let settings = state.trees.settings;
    let area = Area::around(center, settings.radius_m);
    state.history.touch_trees(&state.map, area);
    let mut index =
        (state.trees.stroke.index.take()).unwrap_or_else(|| Index::new(&state.map.trees));
    let disc = std::f32::consts::PI * settings.radius_m * settings.radius_m;
    let target = (settings.density * disc / 100.0).round().max(1.0) as usize;
    let room = MAX_PLACED.saturating_sub(state.map.trees.placed.len());
    let wanted = target
        .saturating_sub(index.count_within(center, settings.radius_m))
        .min(MAX_PER_FRAME)
        .min(room);
    let half = state.map.side_m() * 0.5;
    let mut added = false;
    for _ in 0..wanted {
        let tool = &mut state.trees;
        let angle = tool.random() * TAU;
        let distance = settings.radius_m * tool.random().sqrt();
        let height = settings.min_height_m
            + (settings.max_height_m - settings.min_height_m).max(0.0) * tool.random();
        let seed = if settings.random_rotation {
            tool.random()
        } else {
            FIXED_SEED
        };
        let p = center + distance * Vec2::from_angle(angle);
        // Nothing grows on the map's border plane outside it, or in the water.
        if p.abs().max_element() > half
            || state.map.height_at(p) < state.map.water_level
            || index.any_within(p, settings.spacing_m)
        {
            continue;
        }
        state
            .map
            .trees
            .placed
            .push(PlacedTree::with_seed(p, height, seed, settings.species));
        index.insert(p);
        added = true;
    }
    state.trees.stroke.index = Some(index);
    if added {
        state.mark_trees(area);
    }
}

fn erase_at(state: &mut EditorState, center: Vec2) {
    let radius = state.trees.settings.radius_m;
    let area = Area::around(center, radius);
    state.history.touch_trees(&state.map, area);
    let stroke = &mut state.trees.stroke;
    stroke.index = None;
    let hide = stroke
        .last_disc
        .is_none_or(|last| last.distance(center) >= DISC_STEP * radius);
    if hide {
        stroke.last_disc = Some(center);
        stroke.tail = None;
    } else {
        stroke.tail = Some((center, radius));
    }
    if state.map.trees.erase(center, radius, hide) {
        state.mark_trees(area);
    }
}

/// The tree tools, with the icon, name and description of their buttons.
pub(in crate::editor) const TOOLS: [(Mode, Icon, &str, &str); 2] = [
    (
        Mode::Plant,
        Icon::Plant,
        "Plant",
        "Sow trees under the brush. Hold Shift to erase instead.",
    ),
    (
        Mode::Erase,
        Icon::Erase,
        "Erase",
        "Delete the placed trees under the brush and clear the forest there.",
    ),
];

/// The settings of the active tree tool, in place of those of the sculpting brush.
pub fn settings(ui: &Ui, state: &mut EditorState) {
    let column = value_column(ui, &["Spacing", "Max size", "Random turn"]);
    let settings = &mut state.trees.settings;
    label(ui, column, "Tree");
    species_menu(ui, &state.map.ground, &mut settings.species);
    label(ui, column, "Radius");
    logarithmic(
        ui,
        "##tree_radius",
        MIN_RADIUS_M,
        MAX_RADIUS_M,
        "%.0f m",
        &mut settings.radius_m,
    );
    label(ui, column, "Density");
    logarithmic(
        ui,
        "##tree_density",
        MIN_DENSITY,
        MAX_DENSITY,
        "%.1f",
        &mut settings.density,
    );
    ui.tooltip("Trees per 100 square metres. Holding the brush still adds no more.");
    label(ui, column, "Spacing");
    logarithmic(
        ui,
        "##tree_spacing",
        MIN_SPACING_M,
        MAX_SPACING_M,
        "%.1f m",
        &mut settings.spacing_m,
    );
    ui.tooltip("The closest that two placed trees can stand.");
    label(ui, column, "Min size");
    height_slider(ui, "##tree_min", &mut settings.min_height_m);
    label(ui, column, "Max size");
    height_slider(ui, "##tree_max", &mut settings.max_height_m);
    ui.tooltip("Tree heights in metres, drawn at random between min and max.");
    settings.max_height_m = settings.max_height_m.max(settings.min_height_m);
    toggle(
        ui,
        column,
        "Random turn",
        "##random_turn",
        &mut settings.random_rotation,
    );
    ui.tooltip("Off gives every tree the same turn and shade.");
}

fn height_slider(ui: &Ui, id: &str, value: &mut f32) {
    ui.slider(
        id,
        [MIN_HEIGHT_M.max(4.0), MAX_HEIGHT_M.min(40.0)],
        Scale::Linear,
        "%.0f m",
        value,
    );
}

/// The trees of the biomes of the map, and the mix of the biome of each place, to plant
/// from.
fn species_menu(ui: &Ui, ground: &Ground, species: &mut u8) {
    if !ground.has_trees() {
        ui.text_dim("Add a tree to a biome first");
        ui.tooltip(
            "No biome of the map has a tree. Drag one from the Asset Library into the view, \
             or a biome that has trees.",
        );
        return;
    }
    let trees: Vec<(u8, String)> = ground
        .planted_choices()
        .map(|(species, biome, tree)| (species, format!("{} ({})", tree.name, biome.name)))
        .collect();
    let mut names = vec!["Mix of the biome there"];
    names.extend(trees.iter().map(|(_, name)| name.as_str()));
    // A tree that its biome no longer has is the mix.
    let found = trees.iter().position(|(other, _)| other == species);
    let mut choice = found.map_or(0, |at| at + 1);
    if ui.combo("##tree_species", &mut choice, &names) {
        let picked = choice.checked_sub(1).and_then(|at| trees.get(at));
        *species = picked.map_or(ANY_SPECIES, |&(species, _)| species);
    }
    ui.tooltip(
        "The tree or the model to plant: one of a biome of the map, or one picked from the \
         biome of the layer of each place. A model takes its scale from the biome, whatever \
         the heights set here.",
    );
}
