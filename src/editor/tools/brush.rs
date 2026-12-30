//! Sculpting tools. Every tool weighs its effect by the distance to the brush
//! centre.

use crate::terrain::{
    map::{DirtyRect, TerrainMap},
    math::hash2,
};
use glam::{UVec2, Vec2};
use rayon::prelude::*;

/// Below this many samples, one thread is faster than several.
const PARALLEL_SAMPLES: usize = 16 * 1024;
/// Widest half window of Smooth, in samples.
const MAX_SMOOTH_REACH: u32 = 512;
/// Rows that one thread averages in a row for Smooth. The first one of each band
/// costs a whole window, so bands are about as tall as the widest.
const BAND_ROWS: usize = 512;

#[derive(Clone, Copy, Default, PartialEq, Eq, Debug)]
pub enum BrushTool {
    #[default]
    Raise,
    Lower,
    Smooth,
    Flatten,
    Noise,
}

impl BrushTool {
    /// What this tool does while Shift is held: Raise digs, the others smooth.
    pub fn with_shift(self) -> Self {
        match self {
            Self::Raise => Self::Lower,
            _ => Self::Smooth,
        }
    }

    /// What the strength of this tool is measured in.
    pub fn strength_unit(self) -> &'static str {
        match self {
            // These blend toward a goal; the others move the ground.
            Self::Smooth | Self::Flatten => "/s",
            _ => "m/s",
        }
    }
}

#[derive(Clone, Copy)]
pub struct Brush {
    /// Whether the sculpting tool is the one in use. The editor starts with no
    /// tool, so that a click in the view changes nothing.
    pub enabled: bool,
    pub tool: BrushTool,
    pub radius_m: f32,
    /// Metres per second at the centre for Raise, Lower and Noise; blend rate per
    /// second for Smooth and Flatten.
    pub strength: f32,
    /// 0 gives a hard edge, 1 fades out from the centre.
    pub falloff: f32,
    /// Elevation that Flatten works toward, taken where the stroke starts.
    pub target_height: f32,
    /// Seed of the Noise pattern.
    pub seed: u32,
}

impl Default for Brush {
    fn default() -> Self {
        Self {
            enabled: false,
            tool: BrushTool::default(),
            radius_m: 100.0,
            strength: 20.0,
            falloff: 0.5,
            target_height: 0.0,
            seed: 1,
        }
    }
}

/// The radius that the brush covers: at least one sample spacing, so that a very
/// small brush still has an effect.
pub fn radius(map: &TerrainMap, brush: &Brush) -> f32 {
    brush.radius_m.max(map.step_m)
}

/// The samples that one application at `center_m` may modify. History saves this
/// area before `apply` writes it.
pub fn footprint(map: &TerrainMap, brush: &Brush, center_m: Vec2) -> DirtyRect {
    if !center_m.is_finite() {
        return DirtyRect::EMPTY;
    }
    let center = (center_m - map.position(0, 0)) / map.step_m;
    let reach = radius(map, brush) / map.step_m;
    let limit = Vec2::splat(map.samples() as f32);
    let rect = DirtyRect {
        min: (center - reach).ceil().clamp(Vec2::ZERO, limit).as_uvec2(),
        max: ((center + reach).floor() + 1.0)
            .clamp(Vec2::ZERO, limit)
            .as_uvec2(),
    };
    if rect.is_empty() {
        DirtyRect::EMPTY
    } else {
        rect
    }
}

/// Applies the brush for `dt` seconds and returns the modified samples. The
/// result depends only on the arguments.
pub fn apply(map: &mut TerrainMap, brush: &Brush, center_m: Vec2, dt: f32) -> DirtyRect {
    let rect = footprint(map, brush, center_m);
    let amount = brush.strength * dt;
    if rect.is_empty() || !amount.is_finite() || amount <= 0.0 {
        return DirtyRect::EMPTY;
    }
    let stamp = Stamp {
        rect,
        center: center_m,
        radius: radius(map, brush),
        falloff: brush.falloff.clamp(0.0, 1.0),
    };
    match brush.tool {
        BrushTool::Raise => stamp.run(map, |_, _, weight, height| *height += amount * weight),
        BrushTool::Lower => stamp.run(map, |_, _, weight, height| *height -= amount * weight),
        BrushTool::Flatten => {
            let target = brush.target_height;
            stamp.run(map, |_, _, weight, height| {
                *height += (target - *height) * blend(amount * weight);
            });
        }
        BrushTool::Noise => {
            // The pattern is fixed in the world, so that holding the brush grows
            // the same bumps. Their size follows the brush.
            let wavelength = (stamp.radius * 0.5).max(map.step_m * 4.0);
            let shortest = map.step_m * 2.0;
            let seed = brush.seed;
            stamp.run(map, |_, position, weight, height| {
                *height += amount * weight * noise(position, wavelength, shortest, seed);
            });
        }
        BrushTool::Smooth => {
            // A wider window for a larger brush, so that it removes larger bumps.
            let reach =
                ((stamp.radius / map.step_m / 6.0).round() as u32).clamp(1, MAX_SMOOTH_REACH);
            let mean = averages(map, rect, reach);
            let width = (rect.max.x - rect.min.x) as usize;
            stamp.run(map, |sample, _, weight, height| {
                let local = sample - rect.min;
                let target = mean[local.y as usize * width + local.x as usize];
                *height += (target - *height) * blend(amount * weight);
            });
        }
    }
    rect
}

/// The fraction of the way to a target covered after `rate` units of time. It
/// never overshoots and does not depend on the frame rate.
fn blend(rate: f32) -> f32 {
    -(-rate).exp_m1()
}

/// The strength of a brush with this `falloff` at `distance`, given as a fraction
/// of its radius: full up to where the falloff starts, then fading to nothing at
/// the radius. The gizmo draws the same curve.
pub fn falloff_weight(distance: f32, falloff: f32) -> f32 {
    if distance > 1.0 {
        return 0.0;
    }
    let inner = 1.0 - falloff;
    if distance <= inner {
        return 1.0;
    }
    let t = (distance - inner) / falloff;
    1.0 - t * t * (3.0 - 2.0 * t)
}

/// One application of the brush.
struct Stamp {
    rect: DirtyRect,
    center: Vec2,
    radius: f32,
    falloff: f32,
}

impl Stamp {
    /// The strength of the brush at `distance`, given as a fraction of the radius.
    fn weight(&self, distance: f32) -> f32 {
        falloff_weight(distance, self.falloff)
    }

    /// Calls `edit` on every sample that the brush reaches, with the sample's
    /// column and row, its world position, its weight and its height.
    fn run(&self, map: &mut TerrainMap, edit: impl Fn(UVec2, Vec2, f32, &mut f32) + Sync) {
        let (rect, step, origin) = (self.rect, map.step_m, map.position(0, 0));
        let samples = map.samples() as usize;
        let rows = &mut std::sync::Arc::make_mut(&mut map.heights)
            [rect.min.y as usize * samples..rect.max.y as usize * samples];
        let edit_row = |(row, heights): (usize, &mut [f32])| {
            let z = rect.min.y + row as u32;
            for x in rect.min.x..rect.max.x {
                let position = origin + Vec2::new(x as f32, z as f32) * step;
                let weight = self.weight(position.distance(self.center) / self.radius);
                if weight > 0.0 {
                    edit(UVec2::new(x, z), position, weight, &mut heights[x as usize]);
                }
            }
        };
        let size = rect.max - rect.min;
        if (size.x as usize) * (size.y as usize) < PARALLEL_SAMPLES {
            rows.chunks_mut(samples).enumerate().for_each(edit_row);
        } else {
            rows.par_chunks_mut(samples).enumerate().for_each(edit_row);
        }
    }
}

/// The mean height around each sample of `rect`, in rows as wide as the rect. The
/// window shrinks evenly near the map edges, so that a plane stays unchanged
/// everywhere.
fn averages(map: &TerrainMap, rect: DirtyRect, reach: u32) -> Vec<f32> {
    let samples = map.samples();
    let width = (rect.max.x - rect.min.x) as usize;
    let x0 = rect.min.x.saturating_sub(reach);
    let x1 = (rect.max.x + reach).min(samples);
    let z0 = rect.min.y.saturating_sub(reach);
    let z1 = (rect.max.y + reach).min(samples);
    let half = |i: u32| reach.min(i).min(samples - 1 - i);

    // Along X, for every row that the second pass reads.
    let mut along_x = vec![0.0f32; width * (z1 - z0) as usize];
    along_x.par_chunks_mut(width).enumerate().for_each_init(
        Vec::new,
        |sums: &mut Vec<f64>, (row, out)| {
            let start = map.index(x0, z0 + row as u32);
            let mut sum = 0.0;
            sums.clear();
            sums.push(sum);
            for &height in &map.heights[start..start + (x1 - x0) as usize] {
                sum += f64::from(height);
                sums.push(sum);
            }
            for (x, mean) in (rect.min.x..).zip(out) {
                let half = half(x);
                let total = sums[(x + half + 1 - x0) as usize] - sums[(x - half - x0) as usize];
                *mean = (total / f64::from(2 * half + 1)) as f32;
            }
        },
    );

    // Along Z, with a window of rows that slides down each band. Its two ends
    // only ever move down.
    let row = |z: u32| &along_x[(z - z0) as usize * width..][..width];
    let mut result = vec![0.0f32; width * (rect.max.y - rect.min.y) as usize];
    result
        .par_chunks_mut(width * BAND_ROWS)
        .enumerate()
        .for_each(|(band, rows)| {
            let first = rect.min.y + (band * BAND_ROWS) as u32;
            let mut sums = vec![0.0f64; width];
            let mut top = first - half(first);
            let mut bottom = top;
            for (z, out) in (first..).zip(rows.chunks_mut(width)) {
                let half = half(z);
                for added in bottom..z + half + 1 {
                    for (sum, &value) in sums.iter_mut().zip(row(added)) {
                        *sum += f64::from(value);
                    }
                }
                for dropped in top..z - half {
                    for (sum, &value) in sums.iter_mut().zip(row(dropped)) {
                        *sum -= f64::from(value);
                    }
                }
                (top, bottom) = (z - half, z + half + 1);
                for (mean, &sum) in out.iter_mut().zip(&sums) {
                    *mean = (sum / f64::from(2 * half + 1)) as f32;
                }
            }
        });
    result
}

/// Fractal value noise within -1..=1. Octaves shorter than `shortest` are left
/// out, since the samples could not show them.
fn noise(position: Vec2, wavelength: f32, shortest: f32, seed: u32) -> f32 {
    let (mut sum, mut total, mut amplitude, mut length) = (0.0, 0.0, 1.0, wavelength);
    for octave in 0..3u32 {
        if length < shortest {
            break;
        }
        let p = position / length;
        let cell = p.floor();
        let corner = cell.as_ivec2();
        let t = p - cell;
        let t = t * t * (Vec2::splat(3.0) - 2.0 * t);
        let octave_seed = seed.wrapping_add(octave).wrapping_mul(0x9e37_79b9);
        let value = |x, z| lattice(corner.x + x, corner.y + z, octave_seed);
        let near = value(0, 0) + (value(1, 0) - value(0, 0)) * t.x;
        let far = value(0, 1) + (value(1, 1) - value(0, 1)) * t.x;
        sum += amplitude * (near + (far - near) * t.y);
        total += amplitude;
        amplitude *= 0.5;
        length *= 0.5;
    }
    sum / total
}

/// A pseudo-random value within -1..=1 for a point of the noise grid.
fn lattice(x: i32, z: i32, seed: u32) -> f32 {
    (hash2(x, z, seed) >> 8) as f32 / 8_388_607.5 - 1.0
}
