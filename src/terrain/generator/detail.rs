//! The fine relief of a dense map. Rivers and rain shape the ground on a grid of a few
//! metres, where water is cheap to follow; a denser map takes that ground over, and gets
//! the unevenness of rock and soil between its samples.

use crate::{
    rivers::{network::RiverNetwork, shape::Shape},
    terrain::{
        map::TerrainMap,
        math::smoothstep,
        noise::noise,
        resample::resample,
        water::{Relief, Water},
    },
};
use glam::Vec2;
use rayon::prelude::*;

/// Height of the bumps, on each side of the ground, as a share of their length.
const HEIGHT: f32 = 0.05;
/// What is left of them on level ground.
const SOIL: f32 = 0.12;

/// Gives `map` a grid `factor` times as fine. `sediment` is what the erosion laid on each
/// sample, which is smooth.
pub fn refine(
    map: &mut TerrainMap,
    sediment: &[f32],
    factor: u32,
    seed: u32,
    rivers: &RiverNetwork,
) {
    let n = map.samples() as usize;
    let rough = roughness(map, sediment, rivers);
    let coarse_step = map.step_m;
    map.heights = std::sync::Arc::new(resample(&map.heights, n, (n - 1) * factor as usize + 1));
    map.cells *= factor;
    map.step_m /= factor as f32;

    let (samples, step_m) = (map.samples() as usize, map.step_m);
    let half = Vec2::splat(0.5 * map.side_m());
    std::sync::Arc::make_mut(&mut map.heights)
        .par_chunks_mut(samples)
        .enumerate()
        .for_each(|(z, row)| {
            for (x, height) in row.iter_mut().enumerate() {
                let (cx, cz) = (x / factor as usize, z / factor as usize);
                let (cx, cz) = (cx.min(n - 2), cz.min(n - 2));
                let u = (x - cx * factor as usize) as f32 / factor as f32;
                let v = (z - cz * factor as usize) as f32 / factor as f32;
                let at = |i: usize, j: usize| rough[(cz + j) * n + cx + i];
                let near = at(0, 0) + u * (at(1, 0) - at(0, 0));
                let far = at(0, 1) + u * (at(1, 1) - at(0, 1));
                let share = near + v * (far - near);
                if share > 0.0 {
                    let p = Vec2::new(x as f32, z as f32) * step_m - half;
                    *height += share * bumps(p, 3.0 * coarse_step, 2.5 * step_m, seed);
                }
            }
        });
}

/// How uneven the ground is around each sample, 0 to a little over 1: rock on slopes, less
/// under sediment, and nothing in the water and on its banks.
fn roughness(map: &TerrainMap, sediment: &[f32], rivers: &RiverNetwork) -> Vec<f32> {
    let n = map.samples() as usize;
    let z = &map.heights;
    let courses = Shape::new(rivers, map.water_level, |at| map.height_at(at));
    let water = map
        .rivers
        .map(|params| Water::new(Relief::new(map, z.clone()), Some(&params), &courses));
    (0..z.len())
        .into_par_iter()
        .map(|i| {
            let (x, row) = (i % n, i / n);
            let across = z[row * n + (x + 1).min(n - 1)] - z[row * n + x.saturating_sub(1)];
            let along = z[(row + 1).min(n - 1) * n + x] - z[row.saturating_sub(1) * n + x];
            let slope = across.hypot(along) / (2.0 * map.step_m);
            let wet = (water.as_ref()).map_or(0.0, |water| f32::from(water.cover[i]) / 255.0);
            let dry = (1.0 - 2.0 * wet).max(0.0)
                * smoothstep(map.water_level + 0.5, map.water_level + 4.0, z[i]);
            dry * (SOIL + smoothstep(0.35, 0.9, slope)) / (1.0 + sediment[i])
        })
        .collect()
}

/// Bumps from `longest` metres down to `shortest`.
fn bumps(mut p: Vec2, longest: f32, shortest: f32, seed: u32) -> f32 {
    let (mut length, mut octave, mut sum) = (longest, 0, 0.0);
    while length >= shortest {
        let value = noise(p / length, seed.wrapping_add(4_001 + octave));
        sum += HEIGHT * length * (2.0 * value - 1.0);
        // Turned, so that the lattices do not line up.
        p = Vec2::new(0.8 * p.x - 0.6 * p.y, 0.6 * p.x + 0.8 * p.y);
        length *= 0.5;
        octave += 1;
    }
    sum
}
