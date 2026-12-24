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

use super::{
    hydrology::{drainage, Drainage, NEIGHBOURS},
    Progress,
};
use crate::terrain::map::TerrainMap;
use rayon::prelude::*;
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
pub(in crate::terrain) const LAKE_AREA_M2: f32 = 20_000.0;
/// The deepest gorge that rivers cut through the rim of a basin.
const MAX_BREACH_M: f32 = 30.0;
/// The slope of the banks along those cuts, where the rock is not a cliff.
const BANK_SLOPE: f32 = 0.3;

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
    let mut base = vec![map.heights.clone()];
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

    map.heights = field.z;
    field.sediment
}

/// What the rivers do in one step.
struct River {
    erodibility: f32,
    deposition: f32,
    /// The deepest gorge that they have had the time to cut.
    breach: f32,
    water: f32,
}

/// A sample as the rivers cut it.
#[derive(Clone, Copy)]
struct Bed {
    receiver: u32,
    /// How fast it goes down to the height below it. 0 where no river cuts.
    factor: f32,
    height: f32,
}

/// A sample as the rivers carry rock over it.
#[derive(Clone, Copy)]
struct Stream {
    receiver: u32,
    area: f32,
    eroded: f32,
    /// What comes from upstream.
    load: f32,
}

impl Stream {
    fn dropped(&self, river: &River) -> f32 {
        (self.load * river.deposition / self.area).min(self.load)
    }
}

/// One implicit step of the stream power law with deposition: each sample moves
/// towards the one that it drains into, faster where more water passes, and the
/// removed rock travels downstream until the river drops it.
fn carve(field: &mut Field, rock: &Rock, river: &River) {
    let n = field.n;
    let mut flow = drainage(&field.z, n as u32);
    // Noise leaves closed basins everywhere, and talus can dam a gorge again.
    breach(field, &mut flow, rock, river);
    let area = flow.accumulate();
    let before = field.z.clone();
    let z = &mut field.z;

    // Downstream first, so that each sample sees the new height below it. The passes jump all
    // over the map, so what they need of a sample is kept together.
    let mut beds: Vec<Bed> = (z.par_iter().zip(&flow.receiver).enumerate())
        .map(|(c, (&height, &receiver))| {
            let r = receiver as usize;
            let factor = if r == c || flow.filled[c] > height {
                0.0
            } else {
                let diagonal = r.abs_diff(c) != 1 && r.abs_diff(c) != n;
                let distance = if diagonal { SQRT_2 } else { 1.0 };
                river.erodibility * rock.erodibility[c] * area[c].sqrt() / distance
            };
            Bed {
                receiver,
                factor,
                height,
            }
        })
        .collect();
    for &c in &flow.order {
        let bed = beds[c as usize];
        let below = beds[bed.receiver as usize].height;
        if bed.factor == 0.0 || bed.height <= below {
            continue;
        }
        let lowered = (bed.height + bed.factor * below) / (1.0 + bed.factor);
        // Rivers stop cutting under the water of a lake.
        beds[c as usize].height = lowered.max(bed.height.min(river.water - 3.0));
    }

    // Upstream first, to carry the sediment down. A river drops part of its
    // load on the way; a hollow keeps all that reaches it.
    let hollows = Hollows::find(&flow, &before, n);
    let mut trapped = vec![0.0f32; hollows.count()];
    let mut streams: Vec<Stream> = (beds.par_iter().enumerate())
        .map(|(c, bed)| Stream {
            receiver: bed.receiver,
            area: area[c],
            eroded: before[c] - bed.height,
            load: 0.0,
        })
        .collect();
    for &c in flow.order.iter().rev() {
        let stream = streams[c as usize];
        if let Some(hollow) = hollows.of(c as usize) {
            trapped[hollow] += stream.load;
            continue;
        }
        let dropped = stream.dropped(river);
        if stream.receiver != c {
            streams[stream.receiver as usize].load += stream.load + stream.eroded - dropped;
        }
    }
    (z.par_iter_mut().zip(&mut field.sediment))
        .zip(beds.par_iter().zip(&streams))
        .enumerate()
        .for_each(|(c, ((z, sediment), (bed, stream)))| {
            *z = bed.height;
            if hollows.of(c).is_none() {
                let dropped = stream.dropped(river);
                *z += dropped;
                Field::settle(sediment, dropped - stream.eroded);
            }
        });
    // What a hollow traps settles flat in its deepest part.
    let mut beds = Vec::new();
    for (hollow, volume) in trapped.into_iter().enumerate() {
        let members = hollows.members(hollow);
        beds.clear();
        beds.extend(members.iter().map(|&i| z[i]));
        beds.sort_unstable_by(f32::total_cmp);
        let level = fill_level(&beds, volume).min(flow.filled[members[0]]);
        for &i in members {
            let raise = (level - z[i]).max(0.0);
            z[i] += raise;
            field.sediment[i] += raise;
        }
    }

    // The edges are the outlets. They follow the ground inside them down, so
    // that the map does not end in a rim.
    for i in 1..n - 1 {
        for (edge, inner) in [
            (i, n + i),
            ((n - 1) * n + i, (n - 2) * n + i),
            (i * n, i * n + 1),
            (i * n + n - 1, i * n + n - 2),
        ] {
            z[edge] = z[edge].min(z[inner]);
        }
    }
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

/// Raindrops start in one tile and may wander `REACH` samples around it, so
/// tiles two apart never touch the same sample.
const TILE: usize = 96;
const LIFE: usize = 36;
const REACH: usize = LIFE + 4;
const ROUNDS: u32 = 4;

/// Hydraulic erosion by raindrops that pick up rock where they speed up and drop
/// it where they slow down. Returns `false` once cancelled.
fn rain(
    field: &mut Field,
    rock: &Rock,
    per_sample: f32,
    seed: u32,
    water: f32,
    tracker: &mut Tracker,
) -> bool {
    const _: () = assert!(TILE > 2 * REACH);
    let (n, cell) = (field.n, field.cell);
    let per_round = per_sample.clamp(0.0, 4.0) / ROUNDS as f32;
    if per_round == 0.0 {
        return true;
    }
    let before = field.z.clone();
    for round in 0..ROUNDS {
        // Tile borders move from round to round, so that they leave no trace.
        let shift = (round as usize * TILE) / ROUNDS as usize;
        let tiles = (n + shift).div_ceil(TILE);
        for colour in 0..4 {
            let windows: Vec<Window> = (0..tiles * tiles)
                .into_par_iter()
                .filter(|&t| (t % tiles) % 2 + 2 * ((t / tiles) % 2) == colour)
                .map(|t| {
                    let start = |i: usize| (i * TILE).saturating_sub(shift);
                    let end = |i: usize| ((i + 1) * TILE - shift).min(n);
                    let (tx, tz) = (t % tiles, t / tiles);
                    let mut window =
                        Window::copy(field, rock, [start(tx), start(tz)], [end(tx), end(tz)]);
                    let mut random =
                        Random::new((u64::from(seed) << 32) ^ (u64::from(round) << 24) ^ t as u64);
                    let core = (end(tx) - start(tx)) * (end(tz) - start(tz));
                    for _ in 0..(core as f32 * per_round) as usize {
                        let x = start(tx) as f32 + random.unit() * (end(tx) - start(tx)) as f32;
                        let z = start(tz) as f32 + random.unit() * (end(tz) - start(tz)) as f32;
                        window.drop_of_rain(x, z, water / cell);
                    }
                    window
                })
                .collect();
            for window in windows {
                window.paste(field);
            }
        }
        if !tracker.advance((n * n) as f32 * per_round * 3.0) {
            return false;
        }
    }
    for _ in 0..2 {
        soften(&mut field.z, &before, n);
    }
    true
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

/// A private copy of part of the map. Heights and sediment are in sample
/// spacings, so that slopes need no scale.
struct Window {
    origin: [usize; 2],
    size: [usize; 2],
    z: Vec<f32>,
    sediment: Vec<f32>,
    softness: Vec<f32>,
}

impl Window {
    fn copy(field: &Field, rock: &Rock, start: [usize; 2], end: [usize; 2]) -> Self {
        let n = field.n;
        let origin = [
            start[0].saturating_sub(REACH),
            start[1].saturating_sub(REACH),
        ];
        let size = [
            (end[0] + REACH).min(n) - origin[0],
            (end[1] + REACH).min(n) - origin[1],
        ];
        let scale = 1.0 / field.cell;
        let take = |source: &[f32], scale: f32| {
            let mut copy = Vec::with_capacity(size[0] * size[1]);
            for z in origin[1]..origin[1] + size[1] {
                let row = z * n + origin[0];
                copy.extend(source[row..row + size[0]].iter().map(|v| v * scale));
            }
            copy
        };
        Self {
            origin,
            size,
            z: take(&field.z, scale),
            sediment: take(&field.sediment, scale),
            softness: take(&rock.softness, 1.0),
        }
    }

    fn paste(&self, field: &mut Field) {
        let (n, cell) = (field.n, field.cell);
        for row in 0..self.size[1] {
            let to = (self.origin[1] + row) * n + self.origin[0];
            let from = row * self.size[0];
            for x in 0..self.size[0] {
                field.z[to + x] = self.z[from + x] * cell;
                field.sediment[to + x] = self.sediment[from + x] * cell;
            }
        }
    }

    /// Height and gradient at a point, bilinear.
    fn sample(&self, x: f32, z: f32) -> (f32, f32, f32) {
        let (ix, iz) = (x as usize, z as usize);
        let (u, v) = (x - ix as f32, z - iz as f32);
        let i = iz * self.size[0] + ix;
        let (a, b) = (self.z[i], self.z[i + 1]);
        let (c, d) = (self.z[i + self.size[0]], self.z[i + self.size[0] + 1]);
        let near = a + u * (b - a);
        let far = c + u * (d - c);
        (
            near + v * (far - near),
            (b - a) * (1.0 - v) + (d - c) * v,
            far - near,
        )
    }

    /// Adds or removes `amount` over a small disc, so that gullies and fans stay
    /// wider than one sample and single drops leave no pits or bumps.
    fn spread(&mut self, x: f32, z: f32, amount: f32) {
        const RADIUS: f32 = 2.0;
        let (ix, iz) = (x as usize, z as usize);
        let (u, v) = (x - ix as f32, z - iz as f32);
        let mut weights = [0.0f32; 16];
        let mut sum = 0.0;
        for (k, weight) in weights.iter_mut().enumerate() {
            let (dx, dz) = ((k % 4) as f32 - 1.0 - u, (k / 4) as f32 - 1.0 - v);
            *weight = (RADIUS - (dx * dx + dz * dz).sqrt()).max(0.0);
            sum += *weight;
        }
        let share = amount / sum;
        for (k, weight) in weights.into_iter().enumerate() {
            if weight > 0.0 {
                let i = (iz + k / 4 - 1) * self.size[0] + ix + k % 4 - 1;
                let change = weight * share;
                self.z[i] += change;
                Field::settle(&mut self.sediment[i], change);
            }
        }
    }

    /// Follows one drop. `x` and `z` are map positions in samples.
    fn drop_of_rain(&mut self, x: f32, z: f32, water_level: f32) {
        const INERTIA: f32 = 0.35;
        const CAPACITY: f32 = 1.6;
        const MIN_SLOPE: f32 = 0.02;
        const PICK_UP: f32 = 0.1;
        const DROP: f32 = 0.2;
        const EVAPORATION: f32 = 0.025;

        let mut x = x - self.origin[0] as f32;
        let mut z = z - self.origin[1] as f32;
        let right = self.size[0] as f32 - 2.001;
        let bottom = self.size[1] as f32 - 2.001;
        let inside = |x: f32, z: f32| x >= 1.0 && z >= 1.0 && x < right && z < bottom;
        if !inside(x, z) {
            return;
        }
        let (mut direction_x, mut direction_z) = (0.0f32, 0.0f32);
        let (mut speed, mut volume, mut carried) = (1.0f32, 1.0f32, 0.0f32);
        let (mut height, mut slope_x, mut slope_z) = self.sample(x, z);
        for _ in 0..LIFE {
            direction_x = direction_x * INERTIA - slope_x * (1.0 - INERTIA);
            direction_z = direction_z * INERTIA - slope_z * (1.0 - INERTIA);
            let length = (direction_x * direction_x + direction_z * direction_z).sqrt();
            if length < 1e-6 {
                break;
            }
            let (next_x, next_z) = (x + direction_x / length, z + direction_z / length);
            if !inside(next_x, next_z) {
                return;
            }
            let (next_height, next_slope_x, next_slope_z) = self.sample(next_x, next_z);
            let fall = height - next_height;
            // A cliff gives a drop no more than a steep slope does.
            let capacity = fall.clamp(MIN_SLOPE, 1.0) * speed * volume * CAPACITY;
            if fall < 0.0 || carried > capacity {
                // Fill the dip behind, or shed the excess.
                let amount = if fall < 0.0 {
                    (-fall).min(carried)
                } else {
                    (carried - capacity) * DROP
                };
                carried -= amount;
                self.spread(x, z, amount);
            } else {
                let softness = self.softness[z as usize * self.size[0] + x as usize];
                let amount = ((capacity - carried) * PICK_UP).min(fall) * softness;
                carried += amount;
                self.spread(x, z, -amount);
            }
            speed = (speed * speed + fall * 3.0).clamp(0.0, 9.0).sqrt();
            volume *= 1.0 - EVAPORATION;
            (x, z) = (next_x, next_z);
            (height, slope_x, slope_z) = (next_height, next_slope_x, next_slope_z);
            // The drop reaches a lake and leaves its load on the shore.
            if height < water_level {
                break;
            }
        }
        self.spread(x, z, carried.min(0.05));
    }
}

/// Connected areas that water has to fill before it can leave.
pub(in crate::terrain) struct Hollows {
    label: Vec<u32>,
    cells: Vec<usize>,
    /// Where each hollow starts in `cells`, and the end of the last one.
    starts: Vec<usize>,
}

impl Hollows {
    const NONE: u32 = u32::MAX;

    pub(in crate::terrain) fn find(flow: &Drainage, z: &[f32], n: usize) -> Self {
        // Films of less than a centimetre do not count as water.
        let under = |i: usize| flow.filled[i] > z[i] + 0.01;
        let mut label = vec![Self::NONE; z.len()];
        let mut cells = Vec::new();
        let mut starts = vec![0];
        for first in 0..z.len() {
            if label[first] != Self::NONE || !under(first) {
                continue;
            }
            let hollow = starts.len() as u32 - 1;
            let mut visited = cells.len();
            label[first] = hollow;
            cells.push(first);
            while visited < cells.len() {
                let i = cells[visited];
                visited += 1;
                // A hollow never touches the edge, so every neighbour exists.
                for (dx, dz) in NEIGHBOURS {
                    let j = (i as isize + dz * n as isize + dx) as usize;
                    if label[j] == Self::NONE && under(j) {
                        label[j] = hollow;
                        cells.push(j);
                    }
                }
            }
            starts.push(cells.len());
        }
        Self {
            label,
            cells,
            starts,
        }
    }

    pub(in crate::terrain) fn count(&self) -> usize {
        self.starts.len() - 1
    }

    fn of(&self, i: usize) -> Option<usize> {
        (self.label[i] != Self::NONE).then_some(self.label[i] as usize)
    }

    pub(in crate::terrain) fn members(&self, hollow: usize) -> &[usize] {
        &self.cells[self.starts[hollow]..self.starts[hollow + 1]]
    }
}

/// The level up to which `volume` fills the sorted `beds`.
fn fill_level(beds: &[f32], volume: f32) -> f32 {
    let mut below = 0.0f64;
    for (count, &bed) in beds.iter().enumerate() {
        below += f64::from(bed);
        let level = (below + f64::from(volume)) / (count + 1) as f64;
        if beds
            .get(count + 1)
            .is_none_or(|&next| level <= f64::from(next))
        {
            return level as f32;
        }
    }
    f32::MIN
}

/// Cuts a falling channel from the bottom of each pit to lower ground, with
/// gentle banks except through cliffs. A basin that needs a deeper cut than the
/// river allows stays. `flow` stays valid, since channels follow its paths.
fn breach(field: &mut Field, flow: &mut Drainage, rock: &Rock, river: &River) {
    const FALL: f32 = 0.001;
    let (n, cell) = (field.n, field.cell);
    let z = &field.z;
    // A pit is inside the map and has no lower neighbour.
    let is_pit = |z: &[f32], i: usize| {
        NEIGHBOURS
            .iter()
            .all(|&(dx, dz)| z[(i as isize + dz * n as isize + dx) as usize] >= z[i])
    };
    // Basins near the outlets come first, so that the others drain into their
    // channels.
    let pits: Vec<usize> = flow
        .order
        .par_iter()
        .map(|&i| i as usize)
        .filter(|&i| flow.receiver[i] as usize != i && is_pit(z, i))
        .collect();
    let z = &mut field.z;
    let mut path = Vec::new();
    let mut channel = Vec::new();
    for pit in pits {
        if !is_pit(z, pit) {
            continue;
        }
        // Under the water level there is nothing to drain.
        let mut level = z[pit].max(river.water - 2.0);
        let mut c = pit;
        path.clear();
        while flow.receiver[c] as usize != c {
            c = flow.receiver[c] as usize;
            level -= FALL * cell;
            if z[c] <= level {
                break;
            }
            if z[c] - level > river.breach {
                path.clear();
                break;
            }
            path.push((c, level));
        }
        for &(c, level) in &path {
            let cut = z[c] - level;
            if cut > 0.0 {
                Field::settle(&mut field.sediment[c], -cut);
                z[c] = level;
                channel.push((c, cut));
            }
        }
    }
    if channel.is_empty() {
        return;
    }
    // Lay the banks back, without lowering any ground by more than the channel
    // beside it was cut.
    let before = z.clone();
    let mut next = 0;
    while next < channel.len() {
        let (c, cut) = channel[next];
        next += 1;
        let (x, row) = ((c % n) as isize, (c / n) as isize);
        for (k, (dx, dz)) in NEIGHBOURS.into_iter().enumerate() {
            let (nx, nz) = (x + dx, row + dz);
            if nx < 0 || nz < 0 || nx >= n as isize || nz >= n as isize {
                continue;
            }
            let i = nz as usize * n + nx as usize;
            let distance = if k < 4 { cell } else { cell * SQRT_2 };
            // Narrow slots would only show the grid. Cliffs keep theirs.
            let slope = if rock.softness[i] < 0.5 {
                rock.talus[i]
            } else {
                rock.talus[i].min(BANK_SLOPE)
            };
            let wall = (z[c] + slope * distance).max(before[i] - cut);
            // The margin ends the spreading over ground that is only just steep.
            if z[i] > wall + 0.05 {
                Field::settle(&mut field.sediment[i], wall - z[i]);
                z[i] = wall;
                channel.push((i, cut));
            }
        }
    }
    for &c in &flow.order {
        let c = c as usize;
        let r = flow.receiver[c] as usize;
        flow.filled[c] = if r == c {
            z[c]
        } else {
            z[c].max(flow.filled[r])
        };
    }
}

/// Fills the hollows that are too small to be lakes, with a slight fall towards
/// their outlet, so that water never stops outside a lake.
fn fill_pits(field: &mut Field, rock: &Rock, river: &River, lake_depth: f32) {
    const FALL: f32 = 0.001;
    let n = field.n;
    let mut flow = drainage(&field.z, n as u32);
    breach(field, &mut flow, rock, river);
    let hollows = Hollows::find(&flow, &field.z, n);
    let mut lake = vec![false; field.z.len()];
    for hollow in 0..hollows.count() {
        let members = hollows.members(hollow);
        let depth = members
            .iter()
            .fold(0.0f32, |depth, &i| depth.max(flow.filled[i] - field.z[i]));
        let area = members.len() as f32 * field.cell * field.cell;
        if depth >= lake_depth && area >= LAKE_AREA_M2 {
            for &i in members {
                lake[i] = true;
            }
        }
    }

    for &c in &flow.order {
        let c = c as usize;
        let r = flow.receiver[c] as usize;
        if r == c || lake[c] || field.z[c] < river.water {
            continue;
        }
        // Uneven falls, so that rivers do not cross the flats in straight lines.
        let unevenness = (Random::new(c as u64).next() >> 40) as f32 / (1 << 24) as f32;
        let floor = field.z[r] + FALL * (0.2 + 1.6 * unevenness);
        if field.z[c] < floor {
            field.sediment[c] += floor - field.z[c];
            field.z[c] = floor;
        }
    }
}

/// Halves the resolution of a grid of `n` samples per side.
fn restrict(fine: &[f32], n: usize) -> Vec<f32> {
    let m = n / 2 + 1;
    (0..m * m)
        .into_par_iter()
        .map(|i| {
            let (x, z) = (2 * (i % m) as isize, 2 * (i / m) as isize);
            let at = |x: isize, z: isize| {
                let clamp = |v: isize| v.clamp(0, n as isize - 1) as usize;
                fine[clamp(z) * n + clamp(x)]
            };
            let row = |z: isize| 0.25 * at(x - 1, z) + 0.5 * at(x, z) + 0.25 * at(x + 1, z);
            0.25 * row(z - 1) + 0.5 * row(z) + 0.25 * row(z + 1)
        })
        .collect()
}

/// Doubles the resolution of a grid of `m` samples per side, with cubic
/// interpolation.
fn prolong(coarse: &[f32], m: usize) -> Vec<f32> {
    let n = 2 * m - 1;
    // Value halfway between `at(i)` and `at(i + 1)`.
    let between = |i: usize, at: &dyn Fn(usize) -> f32| {
        let (before, after) = (i.saturating_sub(1), (i + 2).min(m - 1));
        0.5625 * (at(i) + at(i + 1)) - 0.0625 * (at(before) + at(after))
    };
    let mut wide = vec![0.0f32; n * m];
    wide.par_chunks_mut(n)
        .zip(coarse.par_chunks(m))
        .for_each(|(wide, coarse)| {
            for (x, value) in wide.iter_mut().enumerate() {
                *value = if x % 2 == 0 {
                    coarse[x / 2]
                } else {
                    between(x / 2, &|i| coarse[i])
                };
            }
        });
    let mut fine = vec![0.0f32; n * n];
    fine.par_chunks_mut(n).enumerate().for_each(|(z, fine)| {
        for (x, value) in fine.iter_mut().enumerate() {
            *value = if z % 2 == 0 {
                wide[z / 2 * n + x]
            } else {
                between(z / 2, &|i| wide[i * n + x])
            };
        }
    });
    fine
}

/// Moves the eroded field to the next finer grid and puts back the detail that
/// the base relief has there, except where sediment buried it.
fn refine(field: &mut Field, base: &[f32], coarser_base: &[f32]) {
    let smooth_base = prolong(coarser_base, field.n);
    let mut z = prolong(&field.z, field.n);
    let mut sediment = prolong(&field.sediment, field.n);
    z.par_iter_mut()
        .zip(&mut sediment)
        .enumerate()
        .for_each(|(i, (z, sediment))| {
            *sediment = sediment.max(0.0);
            *z += (base[i] - smooth_base[i]) / (1.0 + *sediment);
        });
    field.n = 2 * field.n - 1;
    field.cell *= 0.5;
    field.z = z;
    field.sediment = sediment;
}
