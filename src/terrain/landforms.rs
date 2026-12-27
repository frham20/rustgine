//! The landform maps of a map and of its surroundings: where the water and its banks
//! are, which the shaders of the ground read.

use super::{
    map::{DirtyRect, TerrainMap},
    math::smoothstep,
    water::Water,
};
use glam::{UVec2, Vec2};
use rayon::prelude::*;

/// The share of its forest that a place keeps for the water: none at its level, all from
/// 13 m above it.
pub fn shore_room(altitude: f32, water_level: f32) -> f32 {
    smoothstep(water_level + 2.0, water_level + 13.0, altitude)
}

/// The texels of `rects`, on a map of `side` texels a side, as rectangles that do not
/// overlap: the runs of each row, joined with those of the row before that they repeat.
fn union(side: u32, rects: impl Iterator<Item = DirtyRect>) -> Vec<DirtyRect> {
    let side = side as usize;
    let mut covered = vec![false; side * side];
    for rect in rects {
        for z in rect.min.y as usize..rect.max.y as usize {
            covered[z * side + rect.min.x as usize..z * side + rect.max.x as usize].fill(true);
        }
    }
    let mut joined: Vec<DirtyRect> = Vec::new();
    // Those that reach the row before.
    let mut open: Vec<usize> = Vec::new();
    for (z, row) in (0..).zip(covered.chunks_exact(side)) {
        let mut reached = Vec::new();
        let mut x = 0;
        while x < side {
            if !row[x] {
                x += 1;
                continue;
            }
            let min = x as u32;
            while x < side && row[x] {
                x += 1;
            }
            let max = x as u32;
            let above =
                (open.iter().copied()).find(|&i| joined[i].min.x == min && joined[i].max.x == max);
            let i = above.unwrap_or_else(|| {
                joined.push(DirtyRect {
                    min: UVec2::new(min, z),
                    max: UVec2::new(max, z),
                });
                joined.len() - 1
            });
            joined[i].max.y = z + 1;
            reached.push(i);
        }
        open = reached;
    }
    joined
}

// Metres per texel of the inner landform map of a 5 km terrain.
const INNER_TEXEL_M: f32 = 5_000.0 / 256.0;
/// Side of the area that the outer landform map covers.
pub fn outer_span(side_m: f32) -> f32 {
    side_m + 27_000.0
}

/// The CPU side of the two landform maps, which lets an edit only compute the
/// texels that it can change. Texel centers cover the basin and the outer ranges
/// independently. The share of water and its banks is in the last channel; the
/// others are unused.
#[derive(Clone, Copy)]
pub struct Landforms {
    /// Texels per side of both maps.
    pub side: u32,
}

/// Texels of one map and their data, row by row.
pub struct LandformPatch {
    /// 0 for the inner map, 1 for the outer one.
    pub layer: usize,
    pub texels: DirtyRect,
    pub rgba: Vec<u8>,
}

// Where the texels of one map are, and how far their analysis reaches.
struct Grid {
    side: i32,
    span: f32,
    step: f32,
    inner: bool,
}

impl Grid {
    fn new(map: &TerrainMap, side: u32, layer: usize) -> Self {
        let inner = layer == 0;
        let span = if inner {
            map.side_m()
        } else {
            outer_span(map.side_m())
        };
        let step = span / side as f32;
        Self {
            side: side as i32,
            span,
            step,
            inner,
        }
    }

    fn world(&self, x: i32, z: i32) -> Vec2 {
        (Vec2::new(x as f32, z as f32) + 0.5) * self.step - self.span * 0.5
    }

    fn all(&self) -> DirtyRect {
        DirtyRect {
            min: UVec2::ZERO,
            max: UVec2::splat(self.side as u32),
        }
    }

    // The texels whose elevation can depend on the samples of `rect`.
    fn texels_under(&self, map: &TerrainMap, rect: DirtyRect) -> DirtyRect {
        let lo = map.position(rect.min.x, rect.min.y) - map.step_m;
        let hi = map.position(rect.max.x - 1, rect.max.y - 1) + map.step_m;
        let texel = |p: Vec2| (p + self.span * 0.5) / self.step - 0.5;
        let limit = Vec2::splat(self.side as f32);
        DirtyRect {
            min: texel(lo).floor().clamp(Vec2::ZERO, limit).as_uvec2(),
            max: (texel(hi).ceil() + 1.0).clamp(Vec2::ZERO, limit).as_uvec2(),
        }
    }

    // The texels whose water can depend on an elevation of `texels`: those beside
    // them too.
    fn analysis_of(&self, texels: DirtyRect) -> DirtyRect {
        DirtyRect {
            min: texels.min.saturating_sub(UVec2::ONE),
            max: (texels.max + 1).min(UVec2::splat(self.side as u32)),
        }
    }

    fn analyse(&self, map: &TerrainMap, water: Option<&Water>, texels: DirtyRect) -> Vec<u8> {
        let (min, size) = (texels.min.as_ivec2(), (texels.max - texels.min).as_ivec2());
        (0..size.x * size.y)
            .into_par_iter()
            .flat_map_iter(|i| {
                let p = self.world(min.x + i % size.x, min.y + i / size.x);
                let wet = water.map_or(0.0, |water| water.cover_at(map, p, self.step));
                [0, 0, 0, (255.0 * wet).round() as u8]
            })
            .collect()
    }
}

impl Landforms {
    /// Builds both maps and returns the data of each.
    pub fn new(map: &TerrainMap, water: Option<&Water>) -> (Self, [Vec<u8>; 2]) {
        let side = ((map.side_m() / INNER_TEXEL_M) as u32)
            .next_power_of_two()
            .clamp(256, 1024);
        let layers = [0, 1].map(|layer| {
            let grid = Grid::new(map, side, layer);
            grid.analyse(map, water, grid.all())
        });
        (Self { side }, layers)
    }

    /// Returns the texels to replace after the samples of `rects` changed, which
    /// gives the same data as building the maps again. `edge` says that samples
    /// on the boundary changed, and with them the surroundings of the map.
    pub fn update(
        self,
        map: &TerrainMap,
        water: Option<&Water>,
        rects: &[DirtyRect],
        edge: bool,
    ) -> Vec<LandformPatch> {
        let mut patches = Vec::new();
        for layer in 0..2 {
            let grid = Grid::new(map, self.side, layer);
            // The areas of many changes overlap: each texel is computed once.
            let analysed = if edge && !grid.inner {
                vec![grid.all()]
            } else {
                union(
                    self.side,
                    rects
                        .iter()
                        .map(|&rect| grid.analysis_of(grid.texels_under(map, rect))),
                )
            };
            patches.extend(analysed.into_iter().map(|texels| {
                let rgba = grid.analyse(map, water, texels);
                LandformPatch {
                    layer,
                    texels,
                    rgba,
                }
            }));
        }
        patches
    }
}
