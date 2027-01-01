//! What an asset of the library does over the scene: it shows where it would go while it
//! is dragged, and goes there once it is dropped, as one step that Undo takes back.

use super::{scene_panel, Shell};
use crate::{
    editor::{
        assets::Asset,
        tools::{gizmo, pick::pick},
        EditorState, ViewState,
    },
    interface::Sketch,
    scene::ModelInstance,
};
use glam::{Mat4, Vec2};

/// The radius of the ring that shows where a biome goes, in metres, to be seen from afar.
const RING_M: f32 = 2.0;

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
                scene_panel::add_model(state, shell, *model, at);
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
        Asset::Effect(effect) => {
            let (eye, direction) = view.ray_through(mouse);
            let at = scene_panel::placement_along(state, eye, direction);
            if held.dropped {
                scene_panel::add_effect(state, shell, *effect, at);
            }
            Ok(())
        }
        // A material goes on a model, and a texture in a material, in the library. A tree of
        // the tree editor is only a file to export from there.
        Asset::Tree(_) | Asset::Material(_) | Asset::Texture(_) => Ok(()),
    };
    if let Err(error) = result {
        state.files.report(error);
    }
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
    gizmo::drop_ring(sketch, view, &state.map, at, RING_M, &label);
}
