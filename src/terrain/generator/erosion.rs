//! Thermal and hydraulic erosion with sediment transport, and stream-power
//! valley carving. Flow comes from `hydrology::drainage`.
//!
//! The rivers carve on a grid of at most `COARSE_CELLS` cells per side, where
//! it is cheap to route water many times. Larger maps are then refined level by
//! level, with the detail of the base relief put back: cutting single-sample
//! channels there would only draw the grid on the ground. Rain and talus work
//! on the full grid. Every parallel step reads one buffer and writes another, or
//! writes tiles that cannot overlap, so the result does not depend on the number
//! of threads.

mod levels;
mod rain;
mod rivers;

pub(in crate::terrain) use rivers::{Hollows, LAKE_AREA_M2};

use super::{hydrology::NEIGHBOURS, Progress};
use crate::terrain::map::TerrainMap;
use levels::{refine, restrict};
use rain::rain;
use rayon::prelude::*;
use rivers::{carve, fill_pits, River, MAX_BREACH_M};
use std::f32::consts::SQRT_2;

/// The settings that the generation panel exposes.
#[derive(Clone)]
pub struct ErosionParams {
    /// Strength of the valley carving by rivers. 0 turns it off; up to 3.
    pub carving: f32,
    /// How readily rivers drop what they carry, which builds flat valley floors.
    /// 0 to 2.
    pub deposition: f32,
    /// Raindrops per height sample, which cut gullies and build fans. 0 to 2.
    pub rain: f32,
    /// Steepest slope that loose rock keeps, in degrees. 25 to 60.
    pub talus_deg: f32,
    /// Talus passes over the finished relief. 0 to 100.
    pub talus_passes: u32,
    /// How well the cliffs and rock faces of the base relief stand. Ground that
    /// is already steeper than `talus_deg` counts as hard rock: at 1 it keeps
    /// its slope, at 0 it crumbles like the rest. 0 to 1.
    pub cliffs: f32,
    /// Variation of rock hardness, which breaks up even slopes. 0 to 1.
    pub rock_variation: f32,
    /// Rivers cut through the rims of shallow basins. Of the hollows that they
    /// leave, those at least this deep and two hectares wide stay, as lake
    /// beds; the others are filled.
    pub lake_depth_m: f32,
}

impl Default for ErosionParams {
    fn default() -> Self {
        Self {
            carving: 1.0,
            deposition: 1.0,
            rain: 0.6,
            talus_deg: 40.0,
            talus_passes: 12,
            cliffs: 1.0,
            rock_variation: 0.5,
            lake_depth_m: 4.0,
        }
    }
}

/// The largest grid on which the rivers carve.
const COARSE_CELLS: u32 = 1024;
/// River carving steps on that grid.
const COARSE_STEPS: u32 = 40;
/// Total erodibility of those steps: `K·t` of the stream power law.
const ERODIBILITY: f32 = 0.2;

struct Field {
    /// Samples per side.
    n: usize,
    /// Distance between samples.
    cell: f32,
    z: Vec<f32>,
    sediment: Vec<f32>,
}

impl Field {
    /// Records a change of height in the sediment layer.
    fn settle(sediment: &mut f32, change: f32) {
        *sediment = (*sediment + change).max(0.0);
    }
}

/// Reports the stages of the erosion within its share of the progress bar.
struct Tracker<'a> {
    progress: &'a Progress,
    start: f32,
    total: f32,
    done: f32,
}

impl Tracker<'_> {
    /// Counts finished work, and returns `false` once cancelled.
    fn advance(&mut self, work: f32) -> bool {
        const END: f32 = 0.9;
        self.done += work;
        let part = (self.done / self.total).min(1.0);
        self.progress.set(self.start + (END - self.start) * part);
        !self.progress.is_cancelled()
    }
}

/// Modifies `map.heights` and returns the depth of the sediment on each sample, or nothing
/// once cancelled.
pub fn erode(
    map: &mut TerrainMap,
    params: &ErosionParams,
    seed: u32,
    progress: &Progress,
) -> Vec<f32> {
    if progress.is_cancelled() {
        return Vec::new();
    }
    let mut levels = 0;
    while map.cells >> levels > COARSE_CELLS {
        levels += 1;
    }

    // The base relief at every resolution, finest first.
    let mut base = vec![map.heights.to_vec()];
    for level in 0..levels {
        let n = (map.cells >> level) as usize + 1;
        base.push(restrict(&base[level as usize], n));
    }

    let samples = |level: u32| ((map.cells >> level) as f32 + 1.0).powi(2);
    let mut total = COARSE_STEPS as f32 * samples(levels);
    total += samples(0) * (params.rain * 3.0 + params.talus_passes as f32 * 0.05 + 3.0);
    let mut tracker = Tracker {
        progress,
        start: progress.fraction().min(0.5),
        total,
        done: 0.0,
    };

    let mut field = Field {
        n: (map.cells >> levels) as usize + 1,
        cell: map.step_m * (1 << levels) as f32,
        z: base[levels as usize].clone(),
        sediment: vec![0.0; base[levels as usize].len()],
    };
    let water = map.water_level;
    let river = River {
        erodibility: ERODIBILITY * params.carving.max(0.0) / COARSE_STEPS as f32,
        deposition: params.deposition,
        breach: MAX_BREACH_M * params.carving.clamp(0.0, 2.0),
        water,
    };

    let mut clock = super::StageClock::new();
    let rock = Rock::new(&field, &base[levels as usize], params, seed);
    for _ in 0..COARSE_STEPS {
        if river.erodibility > 0.0 {
            carve(&mut field, &rock, &river);
        }
        thermal(&mut field, &rock.talus, 1);
        if !tracker.advance(samples(levels)) {
            return Vec::new();
        }
    }

    // Rounds off the steps that eight flow directions leave in the river beds.
    clock.stage("erosion coarse");
    soften(&mut field.z, &base[levels as usize], field.n);

    for level in (0..levels).rev() {
        refine(&mut field, &base[level as usize], &base[level as usize + 1]);
        let rock = Rock::new(&field, &base[level as usize], params, seed);
        thermal(&mut field, &rock.talus, 4);
        if progress.is_cancelled() {
            return Vec::new();
        }
    }
    clock.stage("erosion refine");
    let rock = Rock::new(&field, &base[0], params, seed);
    drop(base);
    if !rain(&mut field, &rock, params.rain, seed, water, &mut tracker) {
        return Vec::new();
    }
    clock.stage("erosion rain");
    thermal(&mut field, &rock.talus, params.talus_passes);
    clock.stage("erosion talus");
    if !tracker.advance(samples(0) * params.talus_passes as f32 * 0.05) {
        return Vec::new();
    }
    // Rivers clear the channels again where the rain and the talus blocked them.
    if levels == 0 && river.erodibility > 0.0 {
        carve(&mut field, &rock, &river);
    }
    if !tracker.advance(samples(0)) {
        return Vec::new();
    }
    clock.stage("erosion carve");
    fill_pits(&mut field, &rock, &river, params.lake_depth_m);
    clock.stage("erosion fill_pits");
    tracker.advance(samples(0) * 2.0);

    map.heights = std::sync::Arc::new(field.z);
    field.sediment
}

/// Moves rock from slopes steeper than the talus angle to the samples below.
fn thermal(field: &mut Field, talus: &[f32], passes: u32) {
    // Share of the excess that moves to one neighbour in one pass.
    const RATE: f32 = 0.08;
    let (n, cell) = (field.n, field.cell);
    let mut next = vec![0.0f32; field.z.len()];
    for _ in 0..passes {
        let z = &field.z;
        next.par_chunks_mut(n)
            .zip(field.sediment.par_chunks_mut(n))
            .enumerate()
            .for_each(|(row, (next, sediment))| {
                for x in 0..n {
                    let i = row * n + x;
                    let height = z[i];
                    let mut change = 0.0;
                    for (k, (dx, dz)) in NEIGHBOURS.into_iter().enumerate() {
                        let (nx, nz) = (x as isize + dx, row as isize + dz);
                        if nx < 0 || nz < 0 || nx >= n as isize || nz >= n as isize {
                            continue;
                        }
                        let j = nz as usize * n + nx as usize;
                        let distance = if k < 4 { cell } else { cell * SQRT_2 };
                        let limit = 0.5 * (talus[i] + talus[j]) * distance;
                        let difference = z[j] - height;
                        // What one side gains the other loses.
                        change +=
                            RATE * ((difference - limit).max(0.0) + (difference + limit).min(0.0));
                    }
                    next[x] = height + change;
                    Field::settle(&mut sediment[x], change);
                }
            });
        std::mem::swap(&mut field.z, &mut next);
    }
}

/// Rock properties of every sample, from the base relief, world positions and
/// the seed.
struct Rock {
    /// Multiplier of the river erosion.
    erodibility: Vec<f32>,
    /// Tangent of the steepest slope that stands.
    talus: Vec<f32>,
    /// Share of the rain erosion that the rock lets happen, `0..=1`.
    softness: Vec<f32>,
}

impl Rock {
    /// `base` is the relief before erosion on the grid of `field`.
    fn new(field: &Field, base: &[f32], params: &ErosionParams, seed: u32) -> Self {
        let (n, cell) = (field.n, field.cell);
        let variation = params.rock_variation.clamp(0.0, 1.0);
        let cliffs = params.cliffs.clamp(0.0, 1.0);
        let slope = params.talus_deg.clamp(5.0, 75.0).to_radians().tan();
        let mut rock = Self {
            erodibility: vec![0.0; n * n],
            talus: vec![0.0; n * n],
            softness: vec![0.0; n * n],
        };
        rock.erodibility
            .par_iter_mut()
            .zip(&mut rock.talus)
            .zip(&mut rock.softness)
            .enumerate()
            .for_each(|(i, ((erodibility, talus), softness))| {
                let (column, row) = (i % n, i / n);
                let (x, z) = (column as f32 * cell, row as f32 * cell);
                let broad = 0.65 * noise(x / 650.0, z / 650.0, seed ^ 0x51)
                    + 0.35 * noise(x / 210.0, z / 210.0, seed ^ 0xA7);
                let fine = 0.6 * noise(x / 130.0, z / 130.0, seed ^ 0x3D)
                    + 0.4 * noise(x / 47.0, z / 47.0, seed ^ 0xE9);
                // The steepest drop or rise of the base relief here.
                let mut steepest = 0.0f32;
                for (k, (dx, dz)) in NEIGHBOURS.into_iter().enumerate() {
                    let (nx, nz) = (column as isize + dx, row as isize + dz);
                    if nx >= 0 && nz >= 0 && nx < n as isize && nz < n as isize {
                        let distance = if k < 4 { cell } else { cell * SQRT_2 };
                        let j = nz as usize * n + nx as usize;
                        steepest = steepest.max((base[j] - base[i]).abs() / distance);
                    }
                }
                *softness = 1.0 / (1.0 + 4.0 * cliffs * (steepest - slope).max(0.0));
                *erodibility = (variation * 3.0 * (broad - 0.5)).exp() * *softness;
                let loose = slope * (1.0 + variation * 0.9 * (fine - 0.5));
                *talus = loose.max(cliffs * steepest);
            });
        rock
    }
}

/// Value noise in `0..1`.
pub(super) fn noise(x: f32, z: f32, seed: u32) -> f32 {
    let (ix, iz) = (x.floor(), z.floor());
    let (u, v) = (x - ix, z - iz);
    let (u, v) = (u * u * (3.0 - 2.0 * u), v * v * (3.0 - 2.0 * v));
    let at = |dx: i32, dz: i32| {
        let key = (ix as i32 + dx) as u32 as u64 | (((iz as i32 + dz) as u32 as u64) << 32);
        (Random::new(key ^ (u64::from(seed) << 17)).next() >> 40) as f32 / (1 << 24) as f32
    };
    let near = at(0, 0) + u * (at(1, 0) - at(0, 0));
    let far = at(0, 1) + u * (at(1, 1) - at(0, 1));
    near + v * (far - near)
}

/// SplitMix64.
struct Random(u64);

impl Random {
    fn new(seed: u64) -> Self {
        Self(seed)
    }

    fn next(&mut self) -> u64 {
        self.0 = self.0.wrapping_add(0x9E37_79B9_7F4A_7C15);
        let mut x = self.0;
        x = (x ^ (x >> 30)).wrapping_mul(0xBF58_476D_1CE4_E5B9);
        x = (x ^ (x >> 27)).wrapping_mul(0x94D0_49BB_1331_11EB);
        x ^ (x >> 31)
    }

    /// A number in `0..1`.
    fn unit(&mut self) -> f32 {
        (self.next() >> 40) as f32 / (1 << 24) as f32
    }
}

/// Low-passes what has changed since `before`, and so removes sample-sized
/// patterns without blurring the relief below. Drops of rain, which steer by
/// slopes that cannot see a checkerboard, would otherwise grow one.
fn soften(z: &mut [f32], before: &[f32], n: usize) {
    let change: Vec<f32> = z.par_iter().zip(before).map(|(a, b)| a - b).collect();
    z.par_chunks_mut(n).enumerate().for_each(|(row, z)| {
        let rows = [row.saturating_sub(1), row, row, (row + 1).min(n - 1)];
        for (x, value) in z.iter_mut().enumerate() {
            let columns = [x.saturating_sub(1), x, x, (x + 1).min(n - 1)];
            let mut sum = 0.0;
            for r in rows {
                for c in columns {
                    sum += change[r * n + c];
                }
            }
            *value = before[row * n + x] + sum / 16.0;
        }
    });
}
