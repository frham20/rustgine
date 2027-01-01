//! What a vehicle can run into besides the ground: the trees of the forest.

use crate::{
    collision::{self, Obstacles},
    renderer::{Forest, Models},
};
use glam::{Vec2, Vec3};

/// Trees whose foot is this far from an aircraft can meet it, with what it flies in a
/// frame.
pub const AIRCRAFT_REACH_M: f32 = 35.0;

/// Puts into `found` what is solid of the copies whose origin is within `reach` of `at` on
/// the map plane. A copy of a model in which nothing is found solid, or that is not loaded
/// yet, is not there.
pub fn trees(models: &Models, forest: Forest, at: Vec3, reach: f32, found: &mut Obstacles) {
    found.trunks.clear();
    found.canopies.clear();
    forest.near(Vec2::new(at.x, at.z), reach, |model, origin, scale| {
        let Some(tree) = models.tree(model) else {
            return;
        };
        found.trunks.extend(
            (tree.trunks.iter()).map(|&trunk| collision::forest_trunk(trunk, origin, scale)),
        );
        found.canopies.extend(
            tree.crown
                .map(|crown| collision::forest_canopy(crown, origin, scale)),
        );
    });
}
