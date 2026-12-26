//! Base relief: ridged multifractal noise, domain warping, uplift mask and
//! presets.
//!
//! The massifs, main valleys and crests are noise. Spurs and ravines are then
//! laid along their slopes, so that erosion starts from ground that already
//! drains. Every position depends only on the seed, the preset and the side of
//! the map, never on the sample spacing or the thread count.

use super::{GeneratorParams, Preset, Progress};
use crate::terrain::{
    map::TerrainMap,
    math::{hash2, smoothstep},
    noise::fractal,
    vista::{VistaKind, VistaParams},
};
use glam::Vec2;
use rayon::prelude::*;
use std::sync::atomic::{AtomicUsize, Ordering};

/// This stage reports progress from 0 to this share of the whole generation.
pub const PROGRESS_SHARE: f32 = 0.1;

/// Finest spur period. It does not follow the sample spacing, so that a position
/// has the same height at every resolution; erosion adds finer detail.
const MIN_PERIOD_M: f32 = 60.0;
/// Spacing of the grid that measures the slope of the massifs.
const SLOPE_SPACING_M: f32 = 32.0;

const GRADIENTS: [(f32, f32); 16] = [
    (0.981, 0.195),
    (0.831, 0.556),
    (0.556, 0.831),
    (0.195, 0.981),
    (-0.195, 0.981),
    (-0.556, 0.831),
    (-0.831, 0.556),
    (-0.981, 0.195),
    (-0.981, -0.195),
    (-0.831, -0.556),
    (-0.556, -0.831),
    (-0.195, -0.981),
    (0.195, -0.981),
    (0.556, -0.831),
    (0.831, -0.556),
    (0.981, -0.195),
];

fn hash(x: i32, y: i32, seed: u32) -> u32 {
    hash2(x, y, seed.wrapping_mul(0xcb1a_b31f))
}

/// Gradient noise, about -1 to 1.
fn noise(p: Vec2, seed: u32) -> f32 {
    let cell = p.floor();
    let t = p - cell;
    let (x, y) = (cell.x as i32, cell.y as i32);
    let corner = |dx: i32, dy: i32| {
        let h = hash(x.wrapping_add(dx), y.wrapping_add(dy), seed);
        let (gx, gy) = GRADIENTS[(h >> 28) as usize];
        gx * (t.x - dx as f32) + gy * (t.y - dy as f32)
    };
    let u = t * t * t * (t * (t * 6.0 - 15.0) + 10.0);
    let near = corner(0, 0) + u.x * (corner(1, 0) - corner(0, 0));
    let far = corner(0, 1) + u.x * (corner(1, 1) - corner(0, 1));
    (near + u.y * (far - near)) * std::f32::consts::SQRT_2
}

/// The next octave: twice as fine, turned so that the lattices do not line up.
fn octave(p: Vec2) -> Vec2 {
    Vec2::new(1.6 * p.x - 1.22 * p.y, 1.22 * p.x + 1.6 * p.y) + Vec2::new(19.1, 7.3)
}

fn fbm(mut p: Vec2, seed: u32, octaves: u32) -> f32 {
    let (mut sum, mut amplitude) = (0.0, 1.0);
    for i in 0..octaves {
        sum += amplitude * noise(p, seed.wrapping_add(i * 101));
        p = octave(p);
        amplitude *= 0.5;
    }
    sum
}

/// Ridged multifractal, about 0 to 1. Creases are sharp crests; each octave is
/// weighted by the one above it, so that detail gathers on the ridges and the
/// hollows stay smooth.
fn ridged(p: Vec2, seed: u32, wavelength: f32, octaves: u32, round: f32) -> f32 {
    let mut q = p / wavelength;
    let (mut sum, mut total, mut amplitude, mut weight) = (0.0, 0.0, 1.0, 1.0);
    for i in 0..octaves {
        let n = noise(q, seed.wrapping_add(i * 131));
        let crease = (n * n + round).sqrt() - round.sqrt();
        let signal = (1.0 - 1.3 * crease).max(0.0).powi(2);
        sum += amplitude * signal * weight;
        total += amplitude;
        weight = (signal * 1.6).clamp(0.05, 1.0);
        amplitude *= 0.42;
        q = octave(q);
    }
    sum / total
}

/// Stripes that run down a slope, about -1 to 1, with their derivative. `across`
/// is the unit vector along the contour line, and `p` is in stripe periods.
fn stripes(p: Vec2, across: Vec2, seed: u32) -> (f32, Vec2) {
    let cell = p.floor();
    let (x, y) = (cell.x as i32, cell.y as i32);
    let t = p - cell;
    let (mut cos, mut sin, mut total) = (0.0, 0.0, 0.0);
    for dy in -1..=2 {
        for dx in -1..=2 {
            let h = hash(x.wrapping_add(dx), y.wrapping_add(dy), seed);
            let jitter = Vec2::new((h >> 16) as f32, (h & 0xffff) as f32) / 65535.0;
            let d = t - Vec2::new(dx as f32, dy as f32) - (jitter * 0.6 + 0.2);
            let near = 1.44 - d.length_squared();
            if near > 0.0 {
                let weight = near * near * near;
                let (s, c) = (std::f32::consts::TAU * d.dot(across)).sin_cos();
                cos += weight * c;
                sin += weight * s;
                total += weight;
            }
        }
    }
    // Restore part of the contrast that averaging unrelated phases removes.
    let length = (cos * cos + sin * sin).sqrt().max(0.5 * total);
    (
        cos / length,
        across * (-std::f32::consts::TAU * sin / length),
    )
}

fn warp(p: Vec2, seed: u32, wavelength: f32, strength: f32) -> Vec2 {
    let q = p / wavelength;
    p + Vec2::new(fbm(q, seed, 3), fbm(q + 5.2, seed ^ 0x5bd1, 3)) * strength
}

impl Preset {
    /// A `relief_m` at which the preset looks like what its name says.
    pub fn typical_relief_m(self) -> f32 {
        match self {
            Preset::HighMountains => 900.0,
            Preset::Hills => 320.0,
            Preset::Plateau => 450.0,
        }
    }
}

/// The seeded relief as a function of the world position in metres, in arbitrary
/// height units.
struct Relief {
    seed: u32,
    preset: Preset,
    /// Turns world axes into (along, across) the mountain belts.
    strike: Vec2,
    side: f32,
}

impl Relief {
    fn new(seed: u32, preset: Preset, side: f32) -> Self {
        let mut hash = seed.wrapping_mul(0x9e37_79b9) ^ 0x85eb_ca6b;
        hash = (hash ^ (hash >> 15)).wrapping_mul(0x2c1b_3c6d);
        let angle = (hash >> 8) as f32 / 16_777_216.0 * std::f32::consts::PI;
        Self {
            seed,
            preset,
            strike: Vec2::from_angle(angle),
            side,
        }
    }

    fn salt(&self, n: u32) -> u32 {
        self.seed.wrapping_mul(0x0100_0193).wrapping_add(n * 7919)
    }

    /// The land without its spurs. `slope` is that of this same surface, or zero
    /// when it is not known yet.
    fn height(&self, p: Vec2, slope: Vec2) -> f32 {
        let land = match self.preset {
            Preset::HighMountains => self.high_mountains(p),
            Preset::Hills => self.hills(p),
            Preset::Plateau => self.plateau(p, slope),
        };
        // A broad swell, highest at the centre, so that the valleys drain towards
        // the edges instead of closing into one great basin.
        let from_centre = (p / (0.5 * self.side)).length_squared();
        land + self.side * 1.6e-5 * (1.0 - 0.6 * from_centre)
    }

    /// Adds spurs and ravines that follow the slope of the massifs, in metres.
    /// Each size turns with the slope left by the larger ones, so they branch.
    fn carve(&self, p: Vec2, mut slope: Vec2) -> f32 {
        // Depth over period, and the period of the largest ravines.
        let (strength, largest) = match self.preset {
            Preset::HighMountains => (0.065, 700.0),
            Preset::Hills => (0.045, 500.0),
            // Its cliffs are fluted by `plateau` itself.
            Preset::Plateau => return 0.0,
        };
        let mut height = 0.0;
        let mut period: f32 = largest;
        let mut i = 0;
        while period >= MIN_PERIOD_M {
            let steep = slope.length();
            let across = slope.perp() / steep.max(1e-6);
            let (value, derivative) = stripes(p / period, across, self.salt(20 + i));
            let depth =
                strength * period * (period / largest).powf(0.25) * smoothstep(0.1, 0.7, steep);
            height += depth * value;
            slope += derivative * (0.5 * depth / period);
            period *= 0.5;
            i += 1;
        }
        height
    }

    /// Tectonic uplift from 0 (basin) to 1 (massif), in belts that follow the
    /// strike.
    fn uplift(&self, p: Vec2) -> f32 {
        let turned = Vec2::new(self.strike.dot(p), self.strike.perp_dot(p));
        let belt = turned / Vec2::new(6500.0, 3200.0);
        smoothstep(-0.45, 0.5, fbm(belt, self.salt(1), 3))
    }

    /// 0 on the floor of the main valleys, 1 away from them. They follow the
    /// zero lines of a noise, so they are long and connected, which closed
    /// hollows are not.
    fn valleys(&self, p: Vec2, salt: u32, wavelength: f32, half_width: f32) -> f32 {
        let n = fbm(p / wavelength, self.salt(salt), 2);
        let distance = (n * n + 0.005).sqrt() - 0.005_f32.sqrt();
        (distance / half_width).clamp(0.0, 1.0)
    }

    fn high_mountains(&self, p: Vec2) -> f32 {
        let q = warp(p, self.salt(3), 3200.0, 260.0);
        let q = warp(q, self.salt(4), 700.0, 45.0);
        let uplift = self.uplift(q);
        let valley = self.valleys(q, 2, 3800.0, 0.36);
        // A flat floor, then walls that ease towards the crests.
        let flank = valley * valley * (3.0 - 2.0 * valley) * 0.4 + valley * (2.0 - valley) * 0.6;
        let ridges = ridged(q, self.salt(5), 2000.0, 3, 0.008);
        let foothills = ridged(q, self.salt(6), 900.0, 2, 0.02);
        let summits = fbm(q / 1700.0, self.salt(7), 2);
        let mass = 0.3 + 0.7 * uplift;
        0.03 * uplift
            + flank * mass * (0.16 + 0.82 * ridges + 0.15 * summits)
            + flank * 0.16 * foothills * foothills
            + (0.004 + 0.022 * valley) * fbm(q / 900.0, self.salt(8), 4)
    }

    fn hills(&self, p: Vec2) -> f32 {
        let q = warp(p, self.salt(3), 2800.0, 380.0);
        let q = warp(q, self.salt(4), 700.0, 80.0);
        let uplift = self.uplift(q);
        let valley = self.valleys(q, 2, 2600.0, 0.24);
        let flank = smoothstep(0.0, 1.0, valley) * 0.5 + valley * 0.5;
        // Small dales that branch off the main valleys.
        let dales = 0.6 + 0.4 * self.valleys(q, 10, 1000.0, 0.45);
        // Saturated, so that no knoll towers over the others.
        let k = 2.6 * fbm(q / 750.0, self.salt(5), 3);
        let knolls = 0.5 + 0.5 * k / (1.0 + k * k).sqrt();
        let spurs = ridged(q, self.salt(6), 900.0, 3, 0.05);
        0.04 * uplift
            + flank * dales * (0.05 + 0.6 * knolls + 0.25 * spurs) * (0.75 + 0.25 * uplift)
            + (0.006 + 0.035 * valley) * fbm(q / 330.0, self.salt(8), 3)
    }

    /// Buttresses and alcoves: stripes down the slope that move the cliff line
    /// in and out and leave the tableland flat.
    fn flutes(&self, p: Vec2, slope: Vec2) -> f32 {
        let steep = slope.length();
        let across = slope.perp() / steep.max(1e-6);
        let fade = smoothstep(0.05, 0.4, steep);
        let (broad, _) = stripes(p / 280.0, across, self.salt(20));
        let (fine, _) = stripes(p / 120.0, across, self.salt(21));
        fade * (0.05 * broad + 0.022 * fine)
    }

    fn plateau(&self, p: Vec2, slope: Vec2) -> f32 {
        let q = warp(p, self.salt(3), 3200.0, 550.0);
        let q = warp(q, self.salt(4), 800.0, 150.0);
        let q = warp(q, self.salt(9), 260.0, 35.0);
        let uplift = self.uplift(q);
        let valley = self.valleys(q, 2, 3600.0, 0.6);
        let side_canyons = self.valleys(q, 10, 1500.0, 0.3);
        let mask = fbm(q / 2400.0, self.salt(5), 4) + 0.9 * (uplift - 0.5) + 0.9 * (valley - 0.3)
            - 0.45 * (1.0 - side_canyons)
            + self.flutes(p, slope);
        // Talus, a main cliff and, further in, an upper bench.
        let step = |edge: f32, width: f32| smoothstep(edge - width, edge + width, mask);
        let talus = smoothstep(-0.55, 0.0, mask);
        let top = 0.22 * talus * talus
            + 0.5 * step(0.05, 0.085)
            + 0.18 * step(0.55, 0.07)
            + 0.05 * smoothstep(0.0, 1.0, mask);
        top + 0.12 * valley
            + 0.05 * uplift
            + (0.008 + 0.035 * valley) * fbm(q / 900.0, self.salt(8), 4)
    }
}

/// The height of a point of the map where the water of the vista lets it fall
/// under the surface: unchanged inside the band, a sunken floor at the edge. The
/// shore wanders with noise and the corners of the map are rounded, so that the
/// land is an island and not a square.
fn sink_into_water(p: Vec2, height: f32, side: f32, water: f32, vista: &VistaParams) -> f32 {
    let half = 0.5 * side;
    // The band cannot reach past the middle of the map.
    let band = vista.shore_m.min(0.45 * side);
    // Signed distance inwards from a square whose corners have the band's radius.
    let corner = (p.abs() - (half - band)).max(Vec2::ZERO).length();
    let straight = (p.abs() - (half - band)).max_element().min(0.0);
    let inward = band - (corner + straight);
    let offset = vista.offset();
    let wander = (fractal((p + offset) * (0.0021 / vista.scale), 701) - 0.5) * 0.9 * band;
    let t = smoothstep(0.0, band, inward + wander);
    // The edge sinks to half the depth of the outer water, which the vista
    // carries on to its full depth.
    let floor = 0.5 * vista.depth_m;
    water - floor * (1.0 - t) + (height - water) * if height > water { t * t } else { t }
}

/// Writes `map.heights`, spanning about `relief_m` (less on a map too small to
/// hold it) with the lowest ground under `water_level`.
pub fn shape(map: &mut TerrainMap, params: &GeneratorParams, progress: &Progress) {
    if progress.is_cancelled() {
        return;
    }
    let side = map.side_m();
    let relief = Relief::new(params.seed, params.preset, side);
    let vista = params.vista.clamped();

    // A coarse grid that depends on the side only, so that what is derived from
    // it is the same at every resolution. It fits the noise to the requested
    // heights and gives the slope that the spurs follow.
    let cells = (side / SLOPE_SPACING_M).ceil();
    let spacing = side / cells;
    let width = cells as usize + 1;
    let coarse: Vec<f32> = (0..width * width)
        .into_par_iter()
        .map(|i| {
            let node = Vec2::new((i % width) as f32, (i / width) as f32);
            relief.height(node * spacing - 0.5 * side, Vec2::ZERO)
        })
        .collect();
    let mut ordered = coarse.clone();
    ordered.par_sort_unstable_by(f32::total_cmp);
    let quantile = |f: f32| ordered[((ordered.len() - 1) as f32 * f) as usize];
    let flooded = match params.preset {
        Preset::HighMountains => 0.07,
        Preset::Hills => 0.06,
        Preset::Plateau => 0.08,
    };
    let (low, shore, high) = (quantile(0.0), quantile(flooded), quantile(1.0));
    // A small map cannot hold a whole mountain without turning into cliffs.
    let span = params.relief_m.min(0.6 * side);
    let scale = span / (high - low).max(1e-3);

    let gradients: Vec<Vec2> = (0..width * width)
        .into_par_iter()
        .map(|i| {
            let (x, z) = (i % width, i / width);
            let (west, east) = (x.saturating_sub(1), (x + 1).min(width - 1));
            let (north, south) = (z.saturating_sub(1), (z + 1).min(width - 1));
            let dx = coarse[z * width + east] - coarse[z * width + west];
            let dz = coarse[south * width + x] - coarse[north * width + x];
            Vec2::new(dx / (east - west) as f32, dz / (south - north) as f32) * (scale / spacing)
        })
        .collect();
    // Cubic B-spline: a slope with creases would print the grid on the spurs.
    let slope_at = |p: Vec2| {
        let g = (p + 0.5 * side) / spacing;
        let t = g - g.floor();
        let weights = |t: f32| {
            let r = 1.0 - t;
            [
                r * r * r / 6.0,
                (3.0 * t * t * t - 6.0 * t * t + 4.0) / 6.0,
                (3.0 * r * r * r - 6.0 * r * r + 4.0) / 6.0,
                t * t * t / 6.0,
            ]
        };
        let node = |g: f32, i: usize| (g as usize + i).saturating_sub(1).min(width - 1);
        let mut slope = Vec2::ZERO;
        for (j, wz) in weights(t.y).into_iter().enumerate() {
            let row = node(g.y, j) * width;
            for (i, wx) in weights(t.x).into_iter().enumerate() {
                slope += gradients[row + node(g.x, i)] * (wx * wz);
            }
        }
        slope
    };

    let samples = map.samples();
    let (step_m, origin) = (map.step_m, -0.5 * side);
    let rows = AtomicUsize::new(0);
    std::sync::Arc::make_mut(&mut map.heights)
        .par_chunks_mut(samples as usize)
        .enumerate()
        .for_each(|(z, row)| {
            if progress.is_cancelled() {
                return;
            }
            for (x, height) in row.iter_mut().enumerate() {
                let p = Vec2::new(x as f32, z as f32) * step_m + origin;
                let slope = slope_at(p);
                *height = params.water_level
                    + (relief.height(p, slope) - shore) * scale
                    + relief.carve(p, slope);
                if vista.kind == VistaKind::Water {
                    *height = sink_into_water(p, *height, side, params.water_level, &vista);
                }
            }
            let done = rows.fetch_add(1, Ordering::Relaxed) + 1;
            progress.set(PROGRESS_SHARE * done as f32 / samples as f32);
        });
}
