//! The noise of the relief.

use super::math::hash2;
use glam::{IVec2, Vec2};

fn smooth(t: f32) -> f32 {
    t * t * (3.0 - 2.0 * t)
}

fn lattice(x: i32, y: i32, seed: u32) -> f32 {
    (hash2(x, y, seed) >> 8) as f32 / 16_777_215.0
}

pub(super) fn noise(p: Vec2, seed: u32) -> f32 {
    let cell = p.floor();
    let IVec2 { x, y } = cell.as_ivec2();
    let t = p - cell;
    let (u, v) = (smooth(t.x), smooth(t.y));
    let [a, b, c, d] =
        [(x, y), (x + 1, y), (x, y + 1), (x + 1, y + 1)].map(|(i, j)| lattice(i, j, seed));
    let lo = a + (b - a) * u;
    let hi = c + (d - c) * u;
    lo + (hi - lo) * v
}

pub(super) fn fractal(mut p: Vec2, seed: u32) -> f32 {
    let mut elevation = 0.0;
    let mut weight = 0.54;
    for octave in 0..5 {
        elevation += weight * noise(p, seed + 137 * octave);
        p = Vec2::new(1.7 * p.x - 1.1 * p.y, 1.1 * p.x + 1.7 * p.y);
        weight *= 0.48;
    }
    elevation
}
