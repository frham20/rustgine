//! The test patch that the biome editor shows a biome on: a gently rolling plain
//! with a round forest of trees placed by hand, picked from the biome by their
//! shares. The real forest only grows where the ground of a map allows it, which
//! on a small piece of ground may be nowhere; here every tree of the biome is
//! seen, with the grass and the sky of the editor.

use super::biome::Biome;
use crate::terrain::{
    ground::{Ground, MEADOW_SLOT},
    map::{TerrainMap, FLAT_HEIGHT_M, FLAT_WATER_M},
    math::mix,
    trees::{PlacedTree, TreeLayer},
    vista::VistaParams,
};
use glam::Vec2;

/// The smallest map there is: its side, in metres, and the spacing of its samples.
const SIDE_M: f32 = 1_000.0;
const STEP_M: f32 = 8.0;
/// The radius of the forest.
pub const FOREST_RADIUS_M: f32 = 220.0;
/// Where the camera of the preview starts, and the radius around it where no tree
/// grows, so that it does not start inside the crown of one.
pub const START: Vec2 = Vec2::new(0.0, FOREST_RADIUS_M - 90.0);
const CLEARING_M: f32 = 16.0;
/// The distance between two trees of a forest of density 1.
const SPACING_M: f32 = 8.0;
/// The densities of the forest that the patch tells apart.
const MIN_DENSITY: f32 = 0.05;

/// The patch with the forest of `biome` on it.
pub fn patch(biome: &Biome) -> TerrainMap {
    let mut map = TerrainMap::from_fn(SIDE_M, STEP_M, FLAT_WATER_M, elevation);
    // The forest of the patch is made of placed trees.
    map.forest = false;
    // Mountains in the distance, as the patch always had.
    map.vista = VistaParams::mountains();
    map.trees = forest(biome);
    map.ground = ground(biome);
    map
}

/// The ground of the patch: that of a new map, with `biome` as its one biome, on the
/// meadow that covers the plain.
pub fn ground(biome: &Biome) -> Ground {
    let mut ground = Ground {
        biomes: vec![biome.clone()],
        ..Ground::default()
    };
    if let Some(meadow) = ground.layer_mut(MEADOW_SLOT) {
        meadow.biome = Some(biome.name.clone());
    }
    ground
}

/// The elevation of the plain at `p`.
fn elevation(p: Vec2) -> f32 {
    FLAT_HEIGHT_M
        + 4.0 * (p.x * 0.012).sin() * (p.y * 0.009).cos()
        + 2.0 * ((p.x + p.y) * 0.03).sin()
}

/// The elevation at the middle of the patch, where the forest stands.
pub fn middle_m() -> f32 {
    elevation(Vec2::ZERO)
}

/// The trees of the forest of `biome`: the same ones for the same shares, heights
/// and density, so that editing something else leaves them where they are.
pub fn forest(biome: &Biome) -> TreeLayer {
    let mut layer = TreeLayer::default();
    if biome.trees.is_empty() || biome.forest_density <= 0.0 {
        return layer;
    }
    let spacing = SPACING_M / biome.forest_density.max(MIN_DENSITY).sqrt();
    let cells = (2.0 * FOREST_RADIUS_M / spacing).ceil() as i32;
    for z in 0..cells {
        for x in 0..cells {
            let seed = mix((z as u32).wrapping_mul(0x9e37_79b1) ^ (x as u32));
            let rand = |salt: u32| (mix(seed ^ salt) >> 8) as f32 / 16_777_216.0;
            let at = Vec2::new(x as f32 + rand(3), z as f32 + rand(5)) * spacing
                - Vec2::splat(FOREST_RADIUS_M);
            // A soft edge, not a ring.
            if at.length() > FOREST_RADIUS_M * (0.8 + 0.2 * rand(7))
                || at.distance(START) < CLEARING_M
            {
                continue;
            }
            let Some(species) = biome.pick(rand(13)) else {
                return layer;
            };
            let kind = &biome.trees[species];
            // A model takes its scale from where it stands, whatever this height.
            let [low, high] = kind.size_range();
            let height = low + (high - low) * rand(11);
            layer
                .placed
                .push(PlacedTree::with_seed(at, height, rand(17), species as u8));
        }
    }
    layer
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::biomes::biome::BiomeTree;
    use crate::trees::params::ConiferParams;

    #[test]
    fn every_tree_of_the_biome_is_in_the_forest() {
        let tree = || BiomeTree::new("Tree", ConiferParams::default());
        let biome = Biome {
            trees: vec![
                tree(),
                tree(),
                BiomeTree {
                    share: 0.0,
                    ..tree()
                },
            ],
            ..Biome::default()
        };
        let layer = forest(&biome);
        let count = |species| layer.placed.iter().filter(|t| t.species == species).count();
        assert!(
            count(0) > 100 && count(1) > 100,
            "{} {}",
            count(0),
            count(1)
        );
        assert_eq!(count(2), 0);
        assert!(layer
            .placed
            .iter()
            .all(|tree| tree.position.length() < FOREST_RADIUS_M));
        // Nothing grows where the camera starts.
        assert!(layer
            .placed
            .iter()
            .all(|tree| tree.position.distance(START) >= CLEARING_M));
    }

    #[test]
    fn the_forest_follows_the_density_and_stays_when_the_look_changes() {
        let mut biome = Biome {
            trees: vec![BiomeTree::new("Tree", ConiferParams::default())],
            ..Biome::default()
        };
        let one = forest(&biome);
        biome.trees[0] = BiomeTree::new("Tree", crate::trees::params::ConiferParams::SPRUCE);
        biome.grass.density_percent = 300;
        assert_eq!(forest(&biome), one);
        biome.forest_density = 2.0;
        assert!(forest(&biome).placed.len() > one.placed.len() * 3 / 2);
        biome.forest_density = 0.0;
        assert!(forest(&biome).placed.is_empty());
    }
}
