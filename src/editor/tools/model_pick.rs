//! Finds the model under the mouse, for a click in the view.

use super::pick::pick;
use crate::{
    ecs::{component::Model, id::EntityId},
    editor::{EditorState, ViewState},
    renderer::Models,
};
use glam::{Mat4, Vec3};

/// The entity whose model is the first thing that the ray of the view meets, if the
/// ground does not hide it.
pub fn under(
    state: &EditorState,
    models: &Models,
    view: &ViewState,
    (origin, direction): (Vec3, Vec3),
) -> Option<EntityId> {
    let world = &state.entities;
    let (id, distance) = world
        .components::<Model>()
        .filter_map(|(id, model)| {
            let place = world.world_matrix(id)?;
            // The view draws it lower, for the curve of the Earth.
            let at = place.w_axis.truncate();
            let seen = Mat4::from_translation(view.lowered(at) - at) * place;
            Some((id, models.hit(model.model?, &seen, origin, direction)?))
        })
        .min_by(|a, b| a.1.total_cmp(&b.1))?;
    let ground = pick(&state.map, origin, direction, view.curve)
        .map_or(f32::INFINITY, |hit| view.lowered(hit).distance(origin));
    (distance <= ground).then_some(id)
}
