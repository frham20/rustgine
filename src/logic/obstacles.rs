//! What a vehicle can run into besides the ground: the trunks of the copies of the forest.

use crate::{
    collision::{self, Capsule},
    renderer::{Forest, Models},
    terrain::floor::Floor,
};
use glam::Vec2;

/// Puts into `found` the trunks of the copies whose origin is within `reach` of `at` on
/// the map plane, standing on the ground that is drawn. A copy of a model in which no
/// trunk is found, or that is not loaded yet, is not solid.
pub fn trunks(
    models: &Models,
    forest: Forest,
    floor: &Floor,
    at: Vec2,
    reach: f32,
    found: &mut Vec<Capsule>,
) {
    found.clear();
    forest.near(at, reach, |model, foot, scale| {
        let ground = floor.drawn(foot);
        found.extend(
            (models.trunks(model).iter())
                .map(|&trunk| collision::forest_trunk(trunk, foot, ground, scale)),
        );
    });
}
