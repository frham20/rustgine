//! What a vehicle can run into besides the ground: the trees and the rocks of the forest.

use crate::{
    collision::{self, Obstacles},
    renderer::{Forest, Models},
    terrain::floor::Floor,
};
use glam::{Vec2, Vec3};

/// Trees whose foot is this far from an aircraft can meet it, with what it flies in a
/// frame.
pub const AIRCRAFT_REACH_M: f32 = 35.0;

/// The farthest that a rock goes from its origin.
const ROCK_RADIUS_M: f32 = 20.0;

/// Puts into `found` what is solid of the copies that are within `reach` of `at` on the
/// map plane: the trees whose foot is, and the rocks that reach in. A copy of a model in
/// which nothing is found solid, or that is not loaded yet, is not there, and neither is
/// a bush of the undergrowth unless it is a rock.
pub fn near(
    models: &Models,
    forest: Forest,
    floor: &Floor,
    at: Vec3,
    reach: f32,
    found: &mut Obstacles,
) {
    found.trunks.clear();
    found.canopies.clear();
    found.rocks.clear();
    let at = Vec2::new(at.x, at.z);
    forest.near(at, reach + ROCK_RADIUS_M, |model, foot, scale, bush| {
        let away = foot.distance(at);
        // A copy is drawn with its origin on the ground.
        let origin = Vec3::new(foot.x, floor.drawn(foot), foot.y);
        if let Some(rock) = models.rock(model) {
            let boulder = collision::forest_boulder(rock, origin, scale);
            if away < reach + boulder.radius() {
                found.rocks.push(boulder);
            }
        }
        let Some(tree) = models.tree(model).filter(|_| !bush && away <= reach) else {
            return;
        };
        found.trunks.extend(
            (tree.trunks.iter()).map(|&trunk| collision::forest_trunk(trunk, origin, scale)),
        );
        found
            .canopies
            .extend((tree.crown).map(|crown| collision::forest_canopy(crown, origin, scale)));
    });
}
