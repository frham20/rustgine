//! What an asset of the library does over the scene: it shows where it would go while it
//! is dragged, and goes there once it is dropped, as one step that Undo takes back.

use super::{scene_panel, view_panel::Area, Shell};
use crate::{
    biomes::biome::{BiomeTree, TreeKind},
    editor::{
        assets::{tree_for, Asset},
        tools::{gizmo, pick::pick},
        EditorState, ViewState,
    },
    interface::{Sketch, LINE_HEIGHT},
    scene::ModelInstance,
    terrain::{
        cover,
        ground::species_at,
        trees::{Area as TreeArea, PlacedTree, MAX_PLACED},
    },
};
use glam::{Mat4, Vec2};

/// The least radius of the circle where a tree would stand, in metres, to be seen from
/// afar.
const MIN_CIRCLE_M: f32 = 2.0;
/// The radius of the forest that is sown again around a planted tree, in metres.
const PLANTED_M: f32 = 1.0;
const FRAME: [f32; 4] = [0.45, 0.9, 0.35, 1.0];

/// An asset that is dragged from the library over the main window.
#[derive(Clone)]
pub struct HeldAsset {
    pub asset: Asset,
    /// Where the mouse is, in pixels.
    pub at: Vec2,
    /// It was let go there.
    pub dropped: bool,
}

/// Shows or drops `held`, with the mouse at `mouse` over the view, in interface units.
pub fn over(
    sketch: &Sketch,
    state: &mut EditorState,
    shell: &mut Shell,
    area: &Area,
    view: &ViewState,
    held: HeldAsset,
    mouse: Vec2,
) {
    let result = match &held.asset {
        Asset::Model(model) => {
            let (eye, direction) = view.ray_through(mouse);
            let at = scene_panel::placement_along(state, eye, direction);
            if held.dropped {
                scene_panel::add_model(state, shell, *model, Some(at));
            } else {
                // The view shows it where it would go.
                shell.dropping = Some(ModelInstance {
                    model: *model,
                    world: Mat4::from_translation(at),
                    cast_shadows: true,
                    pose: None,
                    // It follows the mouse.
                    moving: true,
                });
            }
            Ok(())
        }
        Asset::Tree(name) => {
            let (eye, direction) = view.ray_through(mouse);
            let hit = pick(&state.map, eye, direction, view.curve);
            let at = hit
                .map(|hit| Vec2::new(hit.x, hit.z))
                .filter(|at| grows(state, *at));
            match at {
                Some(at) if held.dropped => plant(state, name, at),
                Some(at) => {
                    // Its file is not read at every frame.
                    gizmo::tree_place(sketch, view, &state.map, at, MIN_CIRCLE_M, name);
                    Ok(())
                }
                None => Ok(()),
            }
        }
        Asset::Biome(name) => {
            // It goes on the layer of the ground that lies under the mouse.
            let (eye, direction) = view.ray_through(mouse);
            let hit = pick(&state.map, eye, direction, view.curve);
            let slot = hit.map(|hit| cover::layer_at(&state.map, Vec2::new(hit.x, hit.z)));
            match slot {
                Some(slot) if held.dropped => use_biome(state, name, slot),
                Some(slot) => {
                    if let Some(layer) = state.map.ground.layer(slot) {
                        onto_layer(sketch, area, name, &layer.name);
                    }
                    Ok(())
                }
                None => Ok(()),
            }
        }
        // A material goes on a model, and a texture in a material, in the library.
        Asset::Material(_) | Asset::Texture(_) => Ok(()),
    };
    if let Err(error) = result {
        state.files.report(error);
    }
}

/// Whether a tree can stand there: on the map, and not in the water.
fn grows(state: &EditorState, at: Vec2) -> bool {
    let map = &state.map;
    at.abs().max_element() <= 0.5 * map.side_m() && map.height_at(at) >= map.water_level
}

/// Plants a tree of the library at `at`. A map that lacks it takes it in the biome of
/// the layer there, or else in its first one, without a share of the forest.
fn plant(state: &mut EditorState, name: &str, at: Vec2) -> Result<(), String> {
    if state.map.trees.placed.len() >= MAX_PLACED {
        return Err(format!("A map has at most {MAX_PLACED} planted trees."));
    }
    let (id, tree) = state.saved_tree(name)?;
    let height = tree.params.clamped().height_m;
    let mut ground = state.map.ground.clone();
    let of_it = |kept: &BiomeTree| matches!(kept.kind, TreeKind::Conifer { source, .. } if source.id() == Some(id));
    let known = ground
        .planted_choices()
        .find(|(_, _, kept)| of_it(kept))
        .map(|(species, ..)| species);
    let species = match known {
        Some(species) => species,
        None => {
            let slot = cover::layer_at(&state.map, at);
            let there = ground.biome_on(slot).map(|(at, _)| at);
            let taker = there.or_else(|| (!ground.biomes.is_empty()).then_some(0));
            let taker = match taker {
                Some(taker) => taker,
                // A map without any biome takes one for the layer there.
                None => {
                    let biome = ground.bare_biome();
                    ground.grow(slot, biome, &state.map.trees.placed)?;
                    0
                }
            };
            let entry = tree_for(&ground.biomes[taker], name, (id, tree), 0.0)?;
            ground.biomes[taker].trees.push(entry);
            species_at(taker, ground.biomes[taker].trees.len() - 1)
        }
    };
    let placed = PlacedTree::with_seed(at, height, state.trees.random(), species);
    let area = TreeArea::around(at, PLANTED_M);
    let ground = known.is_none().then_some(ground);
    state.history.plant(&mut state.map, area, placed, ground);
    state.unsaved = true;
    state.mark_trees(area);
    Ok(())
}

/// Gives the layer of `slot` of the ground a biome of the library.
fn use_biome(state: &mut EditorState, name: &str, slot: u8) -> Result<(), String> {
    let biome = state.current_biome(name)?;
    let mut ground = state.map.ground.clone();
    ground.grow(slot, biome, &state.map.trees.placed)?;
    state.replace_ground(ground);
    Ok(())
}

/// The frame and the label that show which layer a biome goes to.
fn onto_layer(sketch: &Sketch, area: &Area, name: &str, layer: &str) {
    let inset = Vec2::splat(1.5);
    let (min, max) = (area.min + inset, area.max() - inset);
    sketch.rect(min.to_array(), max.to_array(), FRAME, 3.0);
    let label = format!("{name}: the biome of the layer {layer}");
    let padding = Vec2::new(12.0, 8.0);
    let size = Vec2::new(sketch.text_size(&label).x, LINE_HEIGHT) + 2.0 * padding;
    let corner = area.min + 0.5 * (area.size - size);
    let ground = [0.06, 0.06, 0.07, 0.85];
    sketch.rect_filled(corner.to_array(), (corner + size).to_array(), ground, 4.0);
    sketch.text((corner + padding).to_array(), FRAME, &label);
}
