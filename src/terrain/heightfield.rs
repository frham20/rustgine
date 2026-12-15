//! Noise, and the data that the level of detail derives from a map.

use super::map::{TerrainMap, CELL_BLOCK};
use glam::{IVec2, Vec2, Vec3};
use rayon::prelude::*;

/// Cells along each side of the square that one pair of level-of-detail roots
/// covers. Every map is a whole number of these, so the depth of the roots stays
/// the same and only their number follows the size of the map.
/// `ROOT_CELLS` in terrain_common.hlsli has the same value.
pub const ROOT_CELLS: u32 = CELL_BLOCK;
/// Bisections from a root down to a triangle of one cell.
pub const MAX_DEPTH: u32 = 2 * ROOT_CELLS.ilog2();
/// Node IDs of one root: a binary heap that starts at 1.
pub const NODES_PER_ROOT: u32 = 2 << MAX_DEPTH;
/// Only the nodes above the finest level have an error to store. The finest ones
/// are exact, and the shaders derive the corners of any node from its ID.
pub const ERRORS_PER_ROOT: u32 = 1 << MAX_DEPTH;

pub fn root_count(cells: u32) -> u32 {
    2 * (cells / ROOT_CELLS).pow(2)
}

fn smooth(t: f32) -> f32 {
    t * t * (3.0 - 2.0 * t)
}

fn lattice(x: i32, y: i32, seed: u32) -> f32 {
    let mut h = (x as u32).wrapping_mul(0x8da6_b343) ^ (y as u32).wrapping_mul(0xd816_3841) ^ seed;
    h = (h ^ (h >> 16)).wrapping_mul(0x7feb_352d);
    h = (h ^ (h >> 15)).wrapping_mul(0x846c_a68b);
    ((h ^ (h >> 16)) >> 8) as f32 / 16_777_215.0
}

pub(super) fn noise(p: Vec2, seed: u32) -> f32 {
    let cell = p.floor();
    let IVec2 { x, y } = cell.as_ivec2();
    let t = p - cell;
    let (u, v) = (smooth(t.x), smooth(t.y));
    let [a, b, c, d] =
        [(x, y), (x + 1, y), (x, y + 1), (x + 1, y + 1)].map(|(i, j)| lattice(i, j, seed));
    let lo = a + (b - a) * u;
    let hi = c + (d - c) * u;
    lo + (hi - lo) * v
}

pub(super) fn fractal(mut p: Vec2, seed: u32) -> f32 {
    let mut elevation = 0.0;
    let mut weight = 0.54;
    for octave in 0..5 {
        elevation += weight * noise(p, seed + 137 * octave);
        p = Vec2::new(1.7 * p.x - 1.1 * p.y, 1.1 * p.x + 1.7 * p.y);
        weight *= 0.48;
    }
    elevation
}

/// Height and normal of one sample.
pub(super) fn vertex(map: &TerrainMap, x: u32, z: u32) -> [f32; 4] {
    let p = IVec2::new(x as i32, z as i32);
    let lo = (p - IVec2::ONE).max(IVec2::ZERO);
    let hi = (p + IVec2::ONE).min(IVec2::splat(map.cells as i32));
    let sample = |x: i32, z: i32| map.height(x as u32, z as u32);
    let dx = sample(hi.x, p.y) - sample(lo.x, p.y);
    let dz = sample(p.x, hi.y) - sample(p.x, lo.y);
    let normal = Vec3::new(
        -dx / (hi.x - lo.x) as f32,
        map.step_m,
        -dz / (hi.y - lo.y) as f32,
    )
    .normalize();
    [sample(p.x, p.y), normal.x, normal.y, normal.z]
}

/// Writes the vertex of every sample, in the order of `map.heights`. `vertices`
/// is only written, so it may be write-combined memory.
pub(super) fn write_vertices(map: &TerrainMap, vertices: &mut [[f32; 4]]) {
    vertices
        .par_chunks_mut(map.samples() as usize)
        .enumerate()
        .for_each(|(z, row)| {
            for (x, out) in row.iter_mut().enumerate() {
                *out = vertex(map, x as u32, z as u32);
            }
        });
}

/// Writes the world-space error of every node of one root that can split, indexed
/// by the node's place in the root's heap. Like the vertices, `errors` is only
/// written. The first entry is not a node.
pub(super) fn write_root_errors(map: &TerrainMap, root: u32, errors: &mut [f32]) {
    let tiles = map.cells / ROOT_CELLS;
    let span = ROOT_CELLS as i32;
    let tile = root / 2;
    let nw = IVec2::new((tile % tiles) as i32, (tile / tiles) as i32) * span;
    let se = nw + IVec2::splat(span);
    let corners = if root.is_multiple_of(2) {
        [nw, nw + IVec2::new(0, span), se]
    } else {
        [se, nw + IVec2::new(span, 0), nw]
    };
    node_error(map, errors, 1, corners);
}

/// Writes the node errors of every root, `ERRORS_PER_ROOT` entries each.
pub(super) fn write_node_errors(map: &TerrainMap, errors: &mut [f32]) {
    errors
        .par_chunks_mut(ERRORS_PER_ROOT as usize)
        .enumerate()
        .for_each(|(root, errors)| write_root_errors(map, root as u32, errors));
}

fn node_error(map: &TerrainMap, errors: &mut [f32], index: usize, [a, b, c]: [IVec2; 3]) -> f32 {
    if index >= errors.len() {
        return 0.0;
    }
    let sample = |p: IVec2| map.height(p.x as u32, p.y as u32);
    let m = (a + c) / 2;
    let left = node_error(map, errors, index * 2, [b, m, a]);
    let right = node_error(map, errors, index * 2 + 1, [c, m, b]);
    // A split only moves the new midpoint away from the parent's plane.
    let error = left.max(right) + (sample(m) - 0.5 * (sample(a) + sample(c))).abs();
    errors[index] = error;
    error
}
