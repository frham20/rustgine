//! The landform maps of a map and of its surroundings: shelter, scree sources,
//! forest density and water, which the terrain shader reads for its materials.

use super::{
    cover::{self, Place, Rules},
    ground::LAYERS,
    map::{DirtyRect, TerrainMap},
    math::smoothstep,
    noise::noise,
    surroundings::Surroundings,
    water::Water,
};
use glam::{UVec2, Vec2};
use rayon::prelude::*;

pub fn forest_density(p: Vec2, altitude: f32, slope: f32, water_level: f32) -> f32 {
    let stand = 0.65 * noise(p * 0.0036, 811) + 0.35 * noise(p * 0.012, 207);
    let timberline = water_level + 410.0 + 145.0 * stand;
    open_density(altitude, slope, water_level)
        * (1.0 - smoothstep(timberline - 95.0, timberline, altitude))
        * smoothstep(0.17, 0.55, stand)
}

/// The forest where a layer was painted: all of it, up to any height, but not in the
/// water nor on a wall.
pub fn open_density(altitude: f32, slope: f32, water_level: f32) -> f32 {
    smoothstep(water_level + 2.0, water_level + 13.0, altitude)
        * (1.0 - smoothstep(0.68, 1.05, slope))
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

/// The CPU side of the two landform maps, kept so that an edit only computes the
/// texels that it can change. Texel centers cover the basin and the outer ranges
/// independently. Channels record shelter, uphill scree sources, the density
/// used to scatter trees and the share of water and its banks.
#[derive(Clone)]
pub struct Landforms {
    /// Texels per side of both maps.
    pub side: u32,
    /// Elevation at each texel center of the inner and outer maps.
    heights: [Vec<f32>; 2],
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
    // Sample offsets in texels that keep their reach in metres.
    near: i32,
    far: i32,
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
        let (near_m, far_m) = if inner {
            (3.0 * INNER_TEXEL_M, 8.0 * INNER_TEXEL_M)
        } else {
            (125.0, 375.0)
        };
        let near = ((near_m / step).round() as i32).max(1);
        let far = ((far_m / step).round() as i32).max(near + 1);
        Self {
            side: side as i32,
            span,
            step,
            inner,
            near,
            far,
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

    // The texels whose analysis reads an elevation of `texels`.
    fn analysis_of(&self, texels: DirtyRect) -> DirtyRect {
        DirtyRect {
            min: texels.min.saturating_sub(UVec2::splat(self.far as u32)),
            max: (texels.max + self.far as u32).min(UVec2::splat(self.side as u32)),
        }
    }

    fn sample(
        &self,
        heights: &mut [f32],
        map: &TerrainMap,
        around: &Surroundings,
        texels: DirtyRect,
    ) {
        let side = self.side as usize;
        let half = map.side_m() * 0.5;
        heights[texels.min.y as usize * side..texels.max.y as usize * side]
            .par_chunks_mut(side)
            .enumerate()
            .for_each(|(row, heights)| {
                let z = texels.min.y as i32 + row as i32;
                for x in texels.min.x..texels.max.x {
                    let p = self.world(x as i32, z);
                    heights[x as usize] = if p.abs().max_element() <= half {
                        map.height_at(p)
                    } else {
                        around.height(p)
                    };
                }
            });
    }

    fn analyse(
        &self,
        heights: &[f32],
        around: &Surroundings,
        water: Option<&Water>,
        texels: DirtyRect,
    ) -> Vec<u8> {
        let (side, step, near, far) = (self.side, self.step, self.near, self.far);
        let height =
            |x: i32, z: i32| heights[(z.clamp(0, side - 1) * side + x.clamp(0, side - 1)) as usize];
        let (min, size) = (texels.min.as_ivec2(), (texels.max - texels.min).as_ivec2());
        let map = around.map;
        // The canopy is where the forest grows: on the layers whose biome has conifers.
        let ground = &map.ground;
        let mut conifers = [false; LAYERS];
        for layer in &ground.layers {
            if let Some((_, biome)) = ground.biome_on(layer.slot) {
                conifers[usize::from(layer.slot)] =
                    biome.forest_density > 0.0 && biome.has_conifer();
            }
        }
        let forest = map.forest && conifers.contains(&true);
        let rules = Rules::new(ground);
        (0..size.x * size.y)
            .into_par_iter()
            .flat_map_iter(|i| {
                let (x, z) = (min.x + i % size.x, min.y + i / size.x);
                let center = height(x, z);
                let (near_m, far_m) = (step * near as f32, step * far as f32);
                let (shelter, source) = cover::relief(
                    center,
                    (near_m, far_m),
                    |dx, dz| height(x + near * dx, z + near * dz),
                    |dx, dz| height(x + far * dx, z + far * dz),
                );
                let wet = water.map_or(0.0, |water| {
                    water.cover_at(around.map, self.world(x, z), step)
                });
                let canopy = if forest {
                    let dx = height(x + 1, z) - height(x - 1, z);
                    let dz = height(x, z + 1) - height(x, z - 1);
                    let gradient = Vec2::new(dx, dz) / (2.0 * step);
                    let slope = gradient.length();
                    let water_level = around.water_level;
                    let p = self.world(x, z);
                    let relief = (shelter, source);
                    let place = Place::new(p, center, gradient, water_level, wet, relief);
                    let shares = rules.shares(&place);
                    let under: f32 = (shares.iter().zip(&conifers))
                        .filter_map(|(share, &conifer)| conifer.then_some(*share))
                        .sum();
                    let natural = forest_density(p, center, slope, water_level);
                    let [layer, cover] = map.paint.at(map.side_m(), p);
                    let painted = f32::from(cover) / 255.0;
                    let on_paint = match conifers.get(usize::from(layer)) {
                        Some(true) => painted * open_density(center, slope, water_level),
                        _ => 0.0,
                    };
                    (1.0 - painted) * under * natural + on_paint
                } else {
                    0.0
                };
                [shelter, source, canopy * (1.0 - wet), wet].map(|v| (255.0 * v).round() as u8)
            })
            .collect()
    }
}

impl Landforms {
    /// Builds both maps and returns the data of each.
    pub fn new(
        map: &TerrainMap,
        around: &Surroundings,
        water: Option<&Water>,
    ) -> (Self, [Vec<u8>; 2]) {
        let side = ((map.side_m() / INNER_TEXEL_M) as u32)
            .next_power_of_two()
            .clamp(256, 1024);
        let mut heights = [(); 2].map(|_| vec![0.0; (side * side) as usize]);
        let layers = [0, 1].map(|layer| {
            let grid = Grid::new(map, side, layer);
            grid.sample(&mut heights[layer], map, around, grid.all());
            grid.analyse(&heights[layer], around, water, grid.all())
        });
        (Self { side, heights }, layers)
    }

    /// Returns the texels to replace after the samples of `rects` changed, which
    /// gives the same data as building the maps again. `edge` says that samples
    /// on the boundary changed, and with them the surroundings of the map.
    pub fn update(
        &mut self,
        map: &TerrainMap,
        around: &Surroundings,
        water: Option<&Water>,
        rects: &[DirtyRect],
        edge: bool,
    ) -> Vec<LandformPatch> {
        let mut patches = Vec::new();
        for (layer, heights) in self.heights.iter_mut().enumerate() {
            let grid = Grid::new(map, self.side, layer);
            let all = edge && !grid.inner;
            // The areas of many changes overlap: each texel is computed once.
            let changed = if all {
                vec![grid.all()]
            } else {
                union(
                    self.side,
                    rects.iter().map(|&rect| grid.texels_under(map, rect)),
                )
            };
            // Every elevation first: the analysis of one area reads its neighbours.
            for &texels in &changed {
                grid.sample(heights, map, around, texels);
            }
            let analysed = if all {
                changed
            } else {
                union(
                    self.side,
                    changed.iter().map(|&texels| grid.analysis_of(texels)),
                )
            };
            patches.extend(analysed.into_iter().map(|texels| {
                let rgba = grid.analyse(heights, around, water, texels);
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
