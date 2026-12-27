//! What an asset of the library does over the scene: it shows where it would go while it
//! is dragged, and goes there once it is dropped, as one step that Undo takes back.

use super::{scene_panel, Shell};
use crate::{
    biomes::biome::{Biome, TreeKind, MAX_TREES},
    editor::{
        assets::{tree_for, Asset},
        tools::{gizmo, pick::pick},
        EditorState, ViewState,
    },
    interface::Sketch,
    scene::ModelInstance,
    terrain::{
        ground::MAX_BIOMES,
        trees::{Area as TreeArea, PlacedTree, MAX_PLACED},
    },
};
use glam::{Mat4, Vec2};

/// The least radius of the circle where a tree would stand, in metres, to be seen from
/// afar.
const MIN_CIRCLE_M: f32 = 2.0;
/// The radius of the forest that is sown again around a planted tree, in metres.
const PLANTED_M: f32 = 1.0;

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
            let (eye, direction) = view.ray_through(mouse);
            let half = 0.5 * state.map.side_m();
            let hit = pick(&state.map, eye, direction, view.curve);
            let at = hit
                .map(|hit| Vec2::new(hit.x, hit.z))
                .filter(|at| at.abs().max_element() <= half);
            match at {
                Some(at) if held.dropped => use_biome(state, name, at),
                Some(at) => {
                    layer_under(sketch, view, state, at, name);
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

/// Plants a tree of the library at `at`. A biome of the map takes it in if none has it,
/// without a share of the forest: the one of the layer there if it has room.
fn plant(state: &mut EditorState, name: &str, at: Vec2) -> Result<(), String> {
    if state.map.trees.placed.len() >= MAX_PLACED {
        return Err(format!("A map has at most {MAX_PLACED} planted trees."));
    }
    let (id, tree) = state.saved_tree(name)?;
    let height = tree.params.clamped().height_m;
    let mut ground = state.map.ground.clone();
    let known = ground.species().find(|(_, kept)| {
        matches!(kept.kind, TreeKind::Conifer { source, .. } if source.id() == Some(id))
    });
    let (species, added) = match known.map(|(species, _)| species) {
        Some(species) => (species, false),
        None => {
            let room = |slot: &usize| {
                let biome = ground.biomes[*slot].as_ref();
                biome.is_some_and(|biome| biome.trees.len() < MAX_TREES)
            };
            let there = ground.layer_at(&state.map, at).biome.map(usize::from);
            let slot = match there.filter(room).or_else(|| (0..MAX_BIOMES).find(room)) {
                Some(slot) => slot,
                None => {
                    // A biome of no layer, which the planted tree keeps.
                    const NAME: &str = "Planted trees";
                    let full = (ground.biomes.iter().flatten()).any(|biome| biome.name == NAME);
                    let holder = Biome {
                        name: NAME.to_owned(),
                        ..Biome::default()
                    };
                    let slot = (!full).then(|| ground.keep_biome(holder)).flatten();
                    usize::from(slot.ok_or("The biomes of the map have no room for a tree.")?)
                }
            };
            let Some(biome) = &mut ground.biomes[slot] else {
                return Err("The biome is missing.".into());
            };
            biome.trees.push(tree_for(biome, name, (id, tree), 0.0)?);
            ((slot * MAX_TREES + biome.trees.len() - 1) as u8, true)
        }
    };
    let placed = PlacedTree::with_seed(at, height, state.trees.random(), species);
    let area = TreeArea::around(at, PLANTED_M);
    state
        .history
        .plant(&mut state.map, area, placed, added.then_some(ground));
    state.mark_trees(area);
    Ok(())
}

/// Gives the layer of the ground at `at` a biome of the library.
fn use_biome(state: &mut EditorState, name: &str, at: Vec2) -> Result<(), String> {
    let biome = state.current_biome(name)?;
    let slot = state.map.ground.layer_at(&state.map, at).slot;
    state.set_layer_biome(slot, Some(biome))
}

/// The ring and the label that show which layer a biome goes to.
fn layer_under(sketch: &Sketch, view: &ViewState, state: &EditorState, at: Vec2, name: &str) {
    let layer = state.map.ground.layer_at(&state.map, at);
    let label = format!("{name}: the biome of {}", layer.name);
    gizmo::tree_place(sketch, view, &state.map, at, MIN_CIRCLE_M, &label);
}
