//! The ground around a map: it starts at the elevation of the map's edge and
//! rises to ranges in the distance.

use super::{
    heightfield::fractal,
    map::TerrainMap,
    math::smoothstep,
    vista::{VistaKind, VistaParams},
};
use glam::Vec2;

/// The elevation that the far ranges take at their foot, which a map's water
/// level replaces.
const FAR_BASE_M: f32 = 165.0;

// The far ranges around a map. Each belt has its own crest and saddles, so
// the near and far silhouettes separate as the camera moves. `amp` scales the
// relief above the foot.
fn far_height(k: Vec2, radius: f32, amp: f32) -> f32 {
    let warp = (fractal(k * 0.33, 87) - 0.5) * 2.0;
    let rugged = fractal(k * 0.92, 519);
    let crest = |distance: f32, width: f32| (-((radius + warp - distance) / width).powi(2)).exp();
    175.0
        + 160.0 * rugged * amp
        + crest(4.7, 0.85) * (260.0 + 900.0 * rugged) * amp
        + crest(8.0, 1.1) * (650.0 + 1800.0 * rugged) * amp
        + crest(12.8, 1.35) * (1060.0 + 2350.0 * rugged) * amp
        + farther_belts(&crest, rugged, amp)
}

// The belts beyond the third, each farther, broader and lower than the one
// before, so that the ranges go on to the horizon instead of ending.
fn farther_belts(crest: &impl Fn(f32, f32) -> f32, rugged: f32, amp: f32) -> f32 {
    let (mut distance, mut width, mut low, mut high) = (12.8, 1.35, 1060.0, 2350.0);
    let mut sum = 0.0;
    for _ in 0..6 {
        distance *= 1.45;
        width *= 1.45;
        low *= 0.82;
        high *= 0.82;
        sum += crest(distance, width) * (low + high * rugged) * amp;
    }
    sum
}

/// How much deeper the floor of the Water vista lies, in metres, once it is
/// this far from the map, in metres. It sinks gently from the edge on.
const SEA_FLOOR_SINKING_M: f32 = 3_000.0;
const SEA_FLOOR_SINKING_RANGE_M: f32 = 9_000.0;

/// The ground around a map, which starts at the elevation of its edge.
pub struct Surroundings<'a> {
    pub(super) map: &'a TerrainMap,
    pub(super) water_level: f32,
    /// Elevations along the boundary in the order of `edge_sample`.
    edge: Vec<f32>,
    /// Running integral of `edge`, one entry longer.
    integral: Vec<f64>,
    /// Mean elevation of the edge, and its mean departure from that.
    edge_mean: f32,
    edge_spread: f32,
    vista: VistaParams,
}

impl<'a> Surroundings<'a> {
    pub fn new(map: &'a TerrainMap) -> Self {
        let edge: Vec<f32> = (0..4 * map.cells)
            .map(|i| {
                let (x, z) = Self::edge_sample(map, i);
                map.height(x, z)
            })
            .collect();
        let mut sum = 0.0;
        let mut integral = vec![0.0];
        for i in 0..edge.len() {
            sum += 0.5 * f64::from(edge[i] + edge[(i + 1) % edge.len()]);
            integral.push(sum);
        }
        let count = edge.len() as f32;
        let edge_mean = edge.iter().sum::<f32>() / count;
        let edge_spread = edge.iter().map(|h| (h - edge_mean).abs()).sum::<f32>() / count;
        Self {
            map,
            water_level: map.water_level,
            edge,
            integral,
            edge_mean,
            edge_spread,
            vista: map.vista,
        }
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
        let v = self.vista;
        // The noise of the vista, moved and stretched by its settings.
        let q = p + v.offset();
        let at = |frequency: f32| q * (frequency / v.scale);
        let lift =
            (self.edge_mean - water - 90.0).max(0.0) * (1.0 - smoothstep(1500.0, 6000.0, beyond));
        let rolls = (fractal(at(0.0011), 61) - 0.5)
            * 2.5
            * self.edge_spread
            * (1.0 - smoothstep(3000.0, 8000.0, beyond));
        let target = match v.kind {
            VistaKind::Mountains => {
                let far = far_height(at(0.001), range * 0.001 + 2.5, v.height) + water - FAR_BASE_M;
                (far + lift + rolls).max(water + v.foot_m)
            }
            VistaKind::Hills => {
                let k = at(0.001);
                let low = 130.0 * fractal(k * 0.55, 611) + 60.0 * fractal(k * 1.6, 613);
                (water + v.foot_m + v.height * low + lift + rolls).max(water + v.foot_m)
            }
            VistaKind::Flat => self.edge_mean + v.height * 20.0 * (fractal(at(0.0013), 617) - 0.5),
            VistaKind::Water => {
                // The sea floor sinks ever deeper away from the map, until no
                // light reaches it and it need not be drawn at all.
                let sinking =
                    SEA_FLOOR_SINKING_M * (beyond / SEA_FLOOR_SINKING_RANGE_M).min(1.0).powf(1.5);
                water - v.depth_m - sinking + v.roughness * 8.0 * (fractal(at(0.002), 619) - 0.5)
            }
        };
        // The noise keeps shores and slopes from following the outline of the map.
        let wander = (fractal(at(0.003), 133) - 0.5) * 900.0 * smoothstep(0.0, 400.0, beyond);
        let reach = (2.0 * (edge - target).abs()).clamp(680.0, 2000.0) * v.blend;
        let blend = smoothstep(0.0, reach, beyond + wander);
        let detail = (fractal(at(0.006), 211) - 0.5)
            * (0.4 * self.edge_spread).max(60.0)
            * v.roughness
            * smoothstep(0.0, 200.0, beyond);
        edge + (target - edge) * blend + detail
    }
}
