//! The hand-shaped "Lac alpin" preset, and the scenery derived from any map:
//! the ranges beyond its edges, its forest density and its landform maps.

use super::{
    heightfield::{fractal, noise},
    map::{DirtyRect, TerrainMap, DEFAULT_SIDE_M},
    water::Water,
};
use glam::{UVec2, Vec2};
use rayon::prelude::*;

pub const LAKE_LEVEL: f32 = 165.0;
pub const OVERLOOK: Vec2 = Vec2::new(1020.0, 1520.0);

fn smooth(a: f32, b: f32, x: f32) -> f32 {
    let t = ((x - a) / (b - a)).clamp(0.0, 1.0);
    t * t * (3.0 - 2.0 * t)
}

// Cross-sections of a single closed glacial trough. The staggered spurs on the
// two banks narrow the water without cutting the lake into separate pools.
pub fn height(p: Vec2) -> f32 {
    let k = p * 0.001;
    let z = k.y;
    let center = -0.13 + 0.33 * (2.35 * z - 0.50).sin() + 0.13 * (4.1 * z + 0.5).sin();
    let end = ((z + 0.06) / 2.28).abs();
    let width = (0.62 + 0.12 * (2.9 * z + 1.1).cos()) * (1.0 - end.powi(4)).max(0.0).sqrt();
    let edge = (k.x - center).abs() - width
        + (end - 1.0).max(0.0) * 2.3
        + (noise(k * 7.0, 31) - 0.5) * 0.045;
    if edge < 0.0 {
        return LAKE_LEVEL - 72.0 * (1.0 - (edge * 6.0).exp());
    }
    let east = smooth(-0.15, 0.15, k.x - center);
    let bank = (0.43 + 0.12 * (z * 3.0 + east).cos()) * 1000.0 * edge;
    let crest = 1.15 + 0.26 * (2.5 * z + east * 2.0).sin();
    let ridge = (-((edge - crest) / 0.46).powi(2)).exp();
    let summits = 180.0
        + 340.0 * fractal(k * 2.0, 741)
        + 140.0 * (1.0 - (2.0 * noise(k * 5.0, 113) - 1.0).abs());
    let relief = smooth(0.02, 0.65, edge);
    let folds = (fractal(k * 7.5, 215) - 0.5) * (62.0 + ridge * 125.0);
    let bank_height = 450.0 * (1.0 - (-bank / 450.0).exp()) + relief * (ridge * summits + folds);
    // Keep a low saddle at the head of the lake, opening a view of the outer ranges.
    let saddle = smooth(0.75, 2.35, -z) * (1.0 - smooth(0.25, 1.65, k.x.abs()));
    let land = bank_height * (1.0 - 0.74 * saddle);
    // A glacial bench on the east bank falls away toward the distant water.
    // Blend back into the natural shoreline before the bench reaches the lake.
    let offset = k - OVERLOOK * 0.001;
    let bench = (1.0 - smooth(0.4, 1.18, (offset / Vec2::new(0.83, 1.25)).length()))
        * smooth(0.03, 0.25, edge);
    let meadow = (352.0
        + 460.0 * offset.x
        + 195.0 * offset.y
        + 18.0 * (3.2 * offset.y + 0.8).sin() * (4.0 * offset.x).sin()
        + 7.0 * (fractal(k * 11.0, 940) - 0.5))
        .max(5.0);
    LAKE_LEVEL + land + bench * (meadow - land)
}

/// Whether `map` is the preset, edited or not: most probes still match it.
pub fn is_preset(map: &TerrainMap) -> bool {
    let matching = (0..25)
        .filter(|i| {
            let x = (2 * (i % 5) + 1) * map.cells / 10;
            let z = (2 * (i / 5) + 1) * map.cells / 10;
            (map.height(x, z) - height(map.position(x, z))).abs() < 0.01
        })
        .count();
    matching >= 17
}

/// The meadow that the preset keeps clear of trees around its start view.
pub fn clearing(map: &TerrainMap) -> Option<Vec2> {
    is_preset(map).then_some(OVERLOOK)
}

/// The preset at its own size has ranges with a formula that continues beyond
/// its edge, and a look of their own.
pub fn has_own_ranges(map: &TerrainMap) -> bool {
    map.side_m() == DEFAULT_SIDE_M && is_preset(map)
}

// The far ranges around the preset. Each belt has its own crest and saddles, so
// the near and far silhouettes separate as the camera moves.
fn far_height(k: Vec2, radius: f32) -> f32 {
    let warp = (fractal(k * 0.33, 87) - 0.5) * 2.0;
    let rugged = fractal(k * 0.92, 519);
    let crest = |distance: f32, width: f32| (-((radius + warp - distance) / width).powi(2)).exp();
    175.0
        + 160.0 * rugged
        + crest(4.7, 0.85) * (260.0 + 900.0 * rugged)
        + crest(8.0, 1.1) * (650.0 + 1800.0 * rugged)
        + crest(12.8, 1.35) * (1060.0 + 2350.0 * rugged)
}

// World-space elevation beyond the preset's heightfield.
fn outer_height(p: Vec2) -> f32 {
    let k = p * 0.001;
    let radius = k.abs().max_element();
    let blend = smooth(2.50, 3.18, radius);
    let far = far_height(k, radius);
    if blend == 1.0 {
        return far;
    }
    height(p) * (1.0 - blend) + far * blend
}

/// The ground around a map, which starts at the elevation of its edge.
pub struct Surroundings<'a> {
    map: &'a TerrainMap,
    water_level: f32,
    /// See `has_own_ranges`.
    preset: bool,
    /// Elevations along the boundary in the order of `edge_sample`. For the
    /// preset, their differences from the formula.
    edge: Vec<f32>,
    /// Running integral of `edge`, one entry longer.
    integral: Vec<f64>,
    /// The formula alone still meets the edge of the preset.
    pristine: bool,
    /// Mean elevation of the edge, and its mean departure from that.
    edge_mean: f32,
    edge_spread: f32,
}

impl<'a> Surroundings<'a> {
    /// `preset` is `has_own_ranges`, as recognised when the map was loaded.
    pub fn new(map: &'a TerrainMap, water_level: f32, preset: bool) -> Self {
        let edge: Vec<f32> = (0..4 * map.cells)
            .map(|i| {
                let (x, z) = Self::edge_sample(map, i);
                map.height(x, z)
                    - if preset {
                        height(map.position(x, z))
                    } else {
                        0.0
                    }
            })
            .collect();
        let mut sum = 0.0;
        let mut integral = vec![0.0];
        for i in 0..edge.len() {
            sum += 0.5 * f64::from(edge[i] + edge[(i + 1) % edge.len()]);
            integral.push(sum);
        }
        let pristine = preset && edge.iter().all(|&difference| difference == 0.0);
        let count = edge.len() as f32;
        let edge_mean = edge.iter().sum::<f32>() / count;
        let edge_spread = edge.iter().map(|h| (h - edge_mean).abs()).sum::<f32>() / count;
        Self {
            map,
            water_level,
            preset,
            edge,
            integral,
            pristine,
            edge_mean,
            edge_spread,
        }
    }

    pub fn pristine(&self) -> bool {
        self.pristine
    }

    /// The sample at boundary position `i` of `4 * cells`, going around from the
    /// (-x, -z) corner towards +x first.
    pub fn edge_sample(map: &TerrainMap, i: u32) -> (u32, u32) {
        let c = map.cells;
        let j = i % c;
        match i / c {
            0 => (j, 0),
            1 => (c, j),
            2 => (c - j, c),
            _ => (0, c - j),
        }
    }

    // The boundary position nearest to `p`.
    fn edge_position(&self, p: Vec2) -> f32 {
        let c = self.map.cells as f32;
        let half = self.map.side_m() * 0.5;
        let samples = |v: f32| (v.clamp(-half, half) + half) / self.map.step_m;
        if p.x.abs() >= p.y.abs() {
            if p.x >= 0.0 {
                c + samples(p.y)
            } else {
                3.0 * c + (c - samples(p.y))
            }
        } else if p.y < 0.0 {
            samples(p.x)
        } else {
            2.0 * c + (c - samples(p.x))
        }
    }

    // The edge profile at `at`, averaged over `window` samples on each side.
    fn edge_at(&self, at: f32, window: f32) -> f32 {
        let n = self.edge.len();
        // The profile is linear between samples, so its integral is quadratic.
        let integral = |s: f64| {
            let laps = (s / n as f64).floor();
            let s = s - laps * n as f64;
            let i = (s as usize).min(n - 1);
            let t = s - i as f64;
            let (a, b) = (f64::from(self.edge[i]), f64::from(self.edge[(i + 1) % n]));
            laps * self.integral[n] + self.integral[i] + t * (a + 0.5 * t * (b - a))
        };
        if window < 0.01 {
            let i = (at as usize).min(n - 1);
            let t = at - i as f32;
            return self.edge[i] + t * (self.edge[(i + 1) % n] - self.edge[i]);
        }
        let (at, window) = (f64::from(at), f64::from(window));
        ((integral(at + window) - integral(at - window)) / (2.0 * window)) as f32
    }

    /// Elevation at `p`, outside the map or on its boundary.
    pub fn height(&self, p: Vec2) -> f32 {
        let half = self.map.side_m() * 0.5;
        if self.preset {
            let base = outer_height(p);
            if self.pristine {
                return base;
            }
            let fade = 1.0 - smooth(0.0, 680.0, p.abs().max_element() - half);
            return base + fade * self.edge_at(self.edge_position(p), 0.0);
        }
        // Distance to the square of the map, which rounds its corners.
        let beyond = (p.abs() - half).max(Vec2::ZERO).length();
        if beyond <= 0.0 {
            return self.map.height_at(p);
        }
        // Widen the average with distance, so that the edge profile does not
        // extend outwards as parallel ridges.
        let window = (0.6 * beyond).min(half * 0.5) / self.map.step_m;
        let edge = self.edge_at(self.edge_position(p), window);
        // Foothills as high and as rough as the edge lead to the far ranges.
        let range = p.abs().max_element() - half;
        let water = self.water_level;
        let lift =
            (self.edge_mean - water - 90.0).max(0.0) * (1.0 - smooth(1500.0, 6000.0, beyond));
        let hills = (fractal(p * 0.0011, 61) - 0.5)
            * 2.5
            * self.edge_spread
            * (1.0 - smooth(3000.0, 8000.0, beyond));
        let far = far_height(p * 0.001, range * 0.001 + 2.5) + water - LAKE_LEVEL;
        let target = (far + lift + hills).max(water + 10.0);
        // The noise keeps shores and slopes from following the outline of the map.
        let wander = (fractal(p * 0.003, 133) - 0.5) * 900.0 * smooth(0.0, 400.0, beyond);
        let reach = (2.0 * (edge - target).abs()).clamp(680.0, 2000.0);
        let blend = smooth(0.0, reach, beyond + wander);
        let detail = (fractal(p * 0.006, 211) - 0.5)
            * (0.4 * self.edge_spread).max(60.0)
            * smooth(0.0, 200.0, beyond);
        edge + (target - edge) * blend + detail
    }
}

pub fn forest_density(
    p: Vec2,
    altitude: f32,
    slope: f32,
    water_level: f32,
    clearing: Option<Vec2>,
) -> f32 {
    let stand = 0.65 * noise(p * 0.0036, 811) + 0.35 * noise(p * 0.012, 207);
    let timberline = water_level + 410.0 + 145.0 * stand;
    let clearing = clearing.map_or(1.0, |center| {
        let offset = p - center;
        smooth(
            100.0,
            355.0,
            (offset / Vec2::new(1.55, 1.0)).length() - 0.33 * offset.x + 95.0 * (stand - 0.5),
        )
    });
    smooth(water_level + 2.0, water_level + 13.0, altitude)
        * (1.0 - smooth(timberline - 95.0, timberline, altitude))
        * (1.0 - smooth(0.68, 1.05, slope))
        * smooth(0.17, 0.55, stand)
        * clearing
}

// Metres per texel of the inner landform map of a 5 km terrain.
const INNER_TEXEL_M: f32 = DEFAULT_SIDE_M / 256.0;

/// Side of the area that the outer landform map covers.
pub fn outer_span(side_m: f32) -> f32 {
    side_m + 27_000.0
}

/// The CPU side of the two landform maps, kept so that an edit only computes the
/// texels that it can change. Texel centers cover the basin and the outer ranges
/// independently. Channels record shelter, uphill scree sources, the density
/// used to scatter trees and the share of water and its banks.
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
        clearing: Option<Vec2>,
        water: Option<&Water>,
        texels: DirtyRect,
    ) -> Vec<u8> {
        let (side, step, near, far) = (self.side, self.step, self.near, self.far);
        let height =
            |x: i32, z: i32| heights[(z.clamp(0, side - 1) * side + x.clamp(0, side - 1)) as usize];
        let (min, size) = (texels.min.as_ivec2(), (texels.max - texels.min).as_ivec2());
        (0..size.x * size.y)
            .into_par_iter()
            .flat_map_iter(|i| {
                let (x, z) = (min.x + i % size.x, min.y + i / size.x);
                let center = height(x, z);
                let mut hollow = 0.0;
                let mut cliff = 0.0_f32;
                for (dx, dz) in [
                    (1, 0),
                    (-1, 0),
                    (0, 1),
                    (0, -1),
                    (1, 1),
                    (1, -1),
                    (-1, 1),
                    (-1, -1),
                ] {
                    let scale = step * (dx as f32).hypot(dz as f32);
                    let mid = height(x + near * dx, z + near * dz);
                    let high = height(x + far * dx, z + far * dz);
                    hollow += 0.55 * (mid - center) / (scale * near as f32)
                        + 0.45 * (high - center) / (scale * far as f32);
                    if mid > center {
                        cliff = cliff.max((high - mid) / (scale * (far - near) as f32));
                    }
                }
                let shelter = smooth(-0.04, 0.20, hollow / 8.0);
                let source = smooth(0.47, 1.02, cliff);
                // The preset's outer ranges are drawn without forest.
                let canopy = if self.inner || !around.preset {
                    let dx = height(x + 1, z) - height(x - 1, z);
                    let dz = height(x, z + 1) - height(x, z - 1);
                    let slope = dx.hypot(dz) / (2.0 * step);
                    let water_level = around.water_level;
                    forest_density(self.world(x, z), center, slope, water_level, clearing)
                } else {
                    0.0
                };
                let wet = water.map_or(0.0, |water| {
                    water.cover_at(around.map, self.world(x, z), step)
                });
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
        clearing: Option<Vec2>,
        water: Option<&Water>,
    ) -> (Self, [Vec<u8>; 2]) {
        let side = ((map.side_m() / INNER_TEXEL_M) as u32)
            .next_power_of_two()
            .clamp(256, 1024);
        let mut heights = [(); 2].map(|_| vec![0.0; (side * side) as usize]);
        let layers = [0, 1].map(|layer| {
            let grid = Grid::new(map, side, layer);
            grid.sample(&mut heights[layer], map, around, grid.all());
            grid.analyse(&heights[layer], around, clearing, water, grid.all())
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
        clearing: Option<Vec2>,
        water: Option<&Water>,
        rects: &[DirtyRect],
        edge: bool,
    ) -> Vec<LandformPatch> {
        let mut patches = Vec::new();
        for (layer, heights) in self.heights.iter_mut().enumerate() {
            let grid = Grid::new(map, self.side, layer);
            let changed: Vec<DirtyRect> = if edge && !grid.inner {
                vec![grid.all()]
            } else {
                rects
                    .iter()
                    .map(|&rect| grid.texels_under(map, rect))
                    .collect()
            };
            // Every elevation first: the analysis of one area reads its neighbours.
            for &texels in &changed {
                grid.sample(heights, map, around, texels);
            }
            patches.extend(changed.into_iter().map(|texels| {
                let texels = grid.analysis_of(texels);
                let rgba = grid.analyse(heights, around, clearing, water, texels);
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
