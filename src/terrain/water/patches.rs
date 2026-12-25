//! The water as the patches of the quadtree draw it: a level for each vertex of
//! the squares that hold some, at the samples where the ground has its vertices,
//! so that the two meet on the same triangles.

use super::{Water, DRY, LAKE};
use crate::terrain::{
    map::TerrainMap,
    quadtree::{square_key, PATCH_CELLS},
};
use glam::{IVec2, UVec2};
use rayon::prelude::*;
use std::{collections::HashMap, f32::consts::SQRT_2};

/// Vertices along each side of a patch.
const SIDE: u32 = PATCH_CELLS + 1;
/// The vertices of a patch.
pub const VERTICES: usize = (SIDE * SIDE) as usize;
/// A vertex beside the water goes at least this far under its ground.
const UNDER_M: f32 = 0.05;

/// A square of the quadtree that has water, or that covers one which has.
pub struct Square {
    /// The lowest and the highest level of the water in it, at every level.
    pub range: [f32; 2],
    /// Where its `VERTICES` start, if a patch of its own level draws water.
    pub first: Option<u32>,
}

pub struct Patches {
    /// By `square_key`.
    pub squares: HashMap<u32, Square>,
    /// The level, or `DRY` for a vertex without water, then what the water
    /// looks like: 1 for a lake, 2 to 3 for a river and its foam.
    pub vertices: Vec<[f32; 2]>,
}

/// The vertices of a square, and the levels of those that are in the water.
type Built = Option<(Vec<[f32; 2]>, [f32; 2])>;

impl Patches {
    pub fn new(water: &Water, map: &TerrainMap) -> Self {
        let mut patches = Self {
            squares: HashMap::new(),
            vertices: Vec::new(),
        };
        let mut side = map.cells / PATCH_CELLS;
        // A sample on a border belongs to the squares on both sides.
        let mut squares: Vec<(u32, u32)> = water
            .wet_tiles()
            .flat_map(|tile| {
                [UVec2::ZERO, UVec2::X, UVec2::Y, UVec2::ONE].map(|back| tile.saturating_sub(back))
            })
            .filter(|square| square.max_element() < side)
            .map(|square| (square.y, square.x))
            .collect();
        for level in 0.. {
            squares.sort_unstable();
            squares.dedup();
            let built: Vec<Built> = squares
                .par_iter()
                .map(|&(z, x)| build(water, map, level, UVec2::new(x, z)))
                .collect();
            for (&(z, x), built) in squares.iter().zip(built) {
                let mut range = [f32::MAX, f32::MIN];
                let mut join = |other: [f32; 2]| {
                    range = [range[0].min(other[0]), range[1].max(other[1])];
                };
                let first = built.map(|(vertices, own)| {
                    let first = patches.vertices.len() as u32;
                    patches.vertices.extend(vertices);
                    join(own);
                    first
                });
                if level > 0 {
                    for (i, j) in [(0, 0), (1, 0), (0, 1), (1, 1)] {
                        let below = square_key(level - 1, 2 * x + i, 2 * z + j);
                        if let Some(below) = patches.squares.get(&below) {
                            join(below.range);
                        }
                    }
                }
                if range[0] <= range[1] {
                    let square = Square { range, first };
                    patches.squares.insert(square_key(level, x, z), square);
                }
            }
            if side <= 1 {
                break;
            }
            side = side.div_ceil(2);
            for square in &mut squares {
                *square = (square.0 / 2, square.1 / 2);
            }
        }
        patches
    }
}

/// The vertices of the patch of a square, if any of them is in the water.
fn build(water: &Water, map: &TerrainMap, level: u32, square: UVec2) -> Built {
    let spacing = 1i32 << level;
    let roads = &map.roads.shape().cover;
    // No triangle that a road touches has a wet corner, or its water would lie
    // on the deck.
    let margin = SQRT_2 * map.step_m * spacing as f32;
    let at = |p: IVec2| -> Option<(f32, u8)> {
        if p.min_element() < 0 || p.max_element() > map.cells as i32 {
            return None;
        }
        let (x, z) = (p.x as u32, p.y as u32);
        water
            .at(x, z)
            .filter(|_| !roads.is_near(map.position(x, z), margin))
    };
    let origin = (square * PATCH_CELLS).as_ivec2();
    let place = |i: u32| (origin + IVec2::new((i % SIDE) as i32, (i / SIDE) as i32)) * spacing;
    // Those in the water, then those beside it.
    let own: Vec<Option<(f32, u8)>> = (0..VERTICES as u32).map(|i| at(place(i))).collect();
    let mut range = [f32::MAX, f32::MIN];
    for &(level, _) in own.iter().flatten() {
        range = [range[0].min(level), range[1].max(level)];
    }
    if range[0] > range[1] {
        return None;
    }
    let body = |kind: u8| match kind {
        LAKE => 1.0,
        _ => 2.0 + f32::from(kind - LAKE - 1) / 253.0,
    };
    let vertices = own
        .into_iter()
        .enumerate()
        .map(|(i, wet)| {
            if let Some((level, kind)) = wet {
                return [level, body(kind)];
            }
            let p = place(i as u32);
            let beside = (-1..=1)
                .flat_map(|z| (-1..=1).map(move |x| p + IVec2::new(x, z) * spacing))
                .filter_map(at)
                .max_by(|a, b| a.0.total_cmp(&b.0));
            match beside {
                // The surface goes on into the bank, which hides it. Where the
                // ground of a coarse level falls away, it goes down with it.
                Some((level, kind)) => {
                    let p = p.clamp(IVec2::ZERO, IVec2::splat(map.cells as i32));
                    let ground = map.height(p.x as u32, p.y as u32);
                    [level.min(ground - UNDER_M), body(kind)]
                }
                None => [DRY, 0.0],
            }
        })
        .collect();
    Some((vertices, range))
}
