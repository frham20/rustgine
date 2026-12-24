//! The rain: drops that follow the slope, cut gullies and build fans.

use super::{soften, Field, Random, Rock, Tracker};
use rayon::prelude::*;

/// Raindrops start in one tile and may wander `REACH` samples around it, so
/// tiles two apart never touch the same sample.
const TILE: usize = 96;
const LIFE: usize = 36;
const REACH: usize = LIFE + 4;
const ROUNDS: u32 = 4;

/// Hydraulic erosion by raindrops that pick up rock where they speed up and drop
/// it where they slow down. Returns `false` once cancelled.
pub(super) fn rain(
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
