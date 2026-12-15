//! The hand-shaped "Lac alpin" preset, and the scenery derived from any map:
//! the ranges beyond its edges, its forest density and its landform maps.

use super::{
    heightfield::{fractal, noise},
    map::{TerrainMap, DEFAULT_SIDE_M},
};
use glam::Vec2;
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
    pub fn new(map: &'a TerrainMap, water_level: f32) -> Self {
        let preset = has_own_ranges(map);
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

// Texel centers cover the basin and the outer ranges independently. Channels
// record shelter, uphill scree sources and the density used to scatter trees.
// Returns the texels per side of both maps, then their data.
pub fn landform_maps(
    map: &TerrainMap,
    around: &Surroundings,
    water_level: f32,
) -> (usize, [Vec<u8>; 2]) {
    let side_m = map.side_m();
    let side = ((side_m / INNER_TEXEL_M) as u32)
        .next_power_of_two()
        .clamp(256, 1024) as i32;
    let clearing = clearing(map);
    let layers = [(side_m, true), (outer_span(side_m), false)].map(|(span, inner)| {
        let step = span / side as f32;
        // Sample offsets in texels that keep their reach in metres.
        let (near_m, far_m) = if inner {
            (3.0 * INNER_TEXEL_M, 8.0 * INNER_TEXEL_M)
        } else {
            (125.0, 375.0)
        };
        let near = ((near_m / step).round() as i32).max(1);
        let far = ((far_m / step).round() as i32).max(near + 1);
        let world = |x, z| (Vec2::new(x as f32, z as f32) + 0.5) * step - span * 0.5;
        let heights: Vec<f32> = (0..side * side)
            .into_par_iter()
            .map(|i| {
                let p = world(i % side, i / side);
                if p.abs().max_element() <= side_m * 0.5 {
                    map.height_at(p)
                } else {
                    around.height(p)
                }
            })
            .collect();
        let height =
            |x: i32, z: i32| heights[(z.clamp(0, side - 1) * side + x.clamp(0, side - 1)) as usize];
        (0..side * side)
            .into_par_iter()
            .flat_map_iter(|i| {
                let (x, z) = (i % side, i / side);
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
                let canopy = if inner || !around.preset {
                    let dx = height(x + 1, z) - height(x - 1, z);
                    let dz = height(x, z + 1) - height(x, z - 1);
                    let slope = dx.hypot(dz) / (2.0 * step);
                    forest_density(world(x, z), center, slope, water_level, clearing)
                } else {
                    0.0
                };
                [shelter, source, canopy, 0.0].map(|v| (255.0 * v).round() as u8)
            })
            .collect()
    });
    (side as usize, layers)
}
