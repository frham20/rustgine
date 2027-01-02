//! The open sea: its settings, which a map saves, and the spectrum of its waves. CPU only,
//! no Direct3D; `renderer/ocean.rs` turns the spectrum into waves on the GPU.
//!
//! The waves are a sum of sines drawn from a JONSWAP spectrum with the directional
//! spreading of Hasselmann, over three squares of sea (the cascades) that repeat, each
//! with its own band of wavelengths.

use glam::{Vec2, Vec3};
use rayon::prelude::*;
use std::f32::consts::{PI, TAU};

/// Cascades of waves, as `OCEAN_CASCADES` in `ocean.hlsli`.
pub const CASCADES: usize = 3;
/// Waves along a side of a cascade, as `OCEAN_SIZE` in `ocean_sim.hlsl`.
pub const SIZE: usize = 256;
/// Side of each cascade in metres. Their ratios are not whole numbers, so that their
/// repetitions do not line up.
pub const PATCH_M: [f32; CASCADES] = [1237.0, 181.0, 31.0];
/// A cascade takes the waves shorter than one this many times into its side, and leaves
/// the longer ones to the cascade before it.
const BAND_WAVES: f32 = 6.0;
/// The waves repeat after this many seconds, so that the clock of the sea never loses
/// precision. The frequencies are whole multiples of `2π / PERIOD_S`.
pub const PERIOD_S: f64 = 600.0;
const GRAVITY: f32 = 9.81;
/// How far the wind has blown over the sea, in metres.
const FETCH_M: f32 = 100_000.0;
/// How much the peak of JONSWAP raises the waves, as a factor of their variance.
const PEAK_ENHANCEMENT: f32 = 3.3;
const PEAK_VARIANCE: f32 = 1.52;

/// Where the waves of each cascade break: the sea foams where the area of its surface,
/// as a share of its area at rest, falls under `from`, fully once it is `1 / gain` under.
#[derive(Clone, Copy, Debug)]
pub struct Breaking {
    pub from: [f32; CASCADES],
    pub gain: [f32; CASCADES],
}

impl Breaking {
    /// For a sea whose cascades hold `slope_variances`. The area of the surface of a
    /// cascade spreads around 1 as the sum of both its slopes does, times the
    /// choppiness; the stronger the wind, the more of it lies under the threshold, as
    /// the share of the sea that Monahan measured under foam grows with the wind.
    pub fn new(settings: &OceanSettings, slope_variances: [f32; CASCADES]) -> Self {
        // How many deviations under its mean the area of a breaking wave lies.
        let rare = (3.2 - 0.09 * (settings.wind_speed - 6.5)).clamp(1.5, 3.6);
        let deviation = slope_variances
            .map(|variance| (settings.choppiness * (2.0 * variance).sqrt()).max(0.05));
        Self {
            from: deviation.map(|deviation| 1.0 - rare * deviation),
            gain: deviation.map(|deviation| 2.0 / deviation),
        }
    }
}

/// The state of the open sea.
#[derive(Clone, Copy, PartialEq, Debug)]
pub struct OceanSettings {
    /// Whether the sea of the Water vista has waves.
    pub enabled: bool,
    /// Speed of the wind that raises the waves, in m/s.
    pub wind_speed: f32,
    /// Where it blows to in degrees, from +x toward +z, as the other winds.
    pub wind_direction: f32,
    /// How much of the waves are long and regular, from 0 to 1.
    pub swell: f32,
    /// How sharp the crests are: 0 round sines.
    pub choppiness: f32,
}

impl Default for OceanSettings {
    fn default() -> Self {
        Self {
            enabled: true,
            wind_speed: 6.5,
            wind_direction: 250.0,
            swell: 0.3,
            choppiness: 1.0,
        }
    }
}

impl OceanSettings {
    pub const MIN_WIND: f32 = 1.0;
    pub const MAX_WIND: f32 = 28.0;
    pub const MAX_CHOPPINESS: f32 = 1.5;

    /// The height of the highest third of the waves in metres, crest to trough, in deep
    /// water.
    pub fn significant_height(&self) -> f32 {
        let Spectrum { alpha, peak, .. } = Spectrum::new(self, 1_000.0);
        4.0 * (PEAK_VARIANCE * alpha * GRAVITY * GRAVITY / (5.0 * peak.powi(4))).sqrt()
    }
}

/// Cells along a side of a square of the surface, as `CELLS` in `ocean_surface.hlsl`.
pub const CELLS: u32 = 32;
/// A square is cut in four while the camera is nearer than half this many of its sides,
/// as `SQUARE_REACH` in `ocean_surface.hlsl`. Under 6, the squares of two levels would
/// not meet.
const SQUARE_REACH: f32 = 6.0;
/// The side of the finest squares, in metres.
const FINEST_M: f32 = 16.0;
/// The side of the square that holds the whole sea, `FINEST_M` times a power of two.
const SEA_M: f32 = 524_288.0;
/// The sea is drawn no farther than this from the camera, in metres.
const SEA_REACH_M: f32 = 170_000.0;

/// The squares of the surface that are drawn for a camera at `eye` over a sea at `level`:
/// fine ones near it, ever coarser farther out, up to the horizon of the round Earth
/// that drops by `curvature` for each metre squared of distance. `amplitude` is how far
/// from rest the waves go, and `sees` tells whether a box may be in view. Each square is
/// its corner (x, z), its side, then zero.
pub fn squares(
    eye: Vec3,
    level: f32,
    curvature: f32,
    amplitude: f32,
    sees: &dyn Fn(Vec3, Vec3) -> bool,
    out: &mut Vec<[f32; 4]>,
) {
    let height = (eye.y - level).abs();
    // Past this distance the water is behind the horizon, crests included.
    let horizon = if curvature > 0.0 {
        (height.max(1.0) / curvature).sqrt() + (2.0 * amplitude / curvature).sqrt()
    } else {
        f32::INFINITY
    };
    let view = View {
        eye: Vec2::new(eye.x, eye.z),
        height,
        level,
        curvature,
        amplitude,
        reach: horizon.min(SEA_REACH_M),
        sees,
    };
    out.clear();
    view.cover(Vec2::splat(-0.5 * SEA_M), SEA_M, out);
}

struct View<'a> {
    eye: Vec2,
    height: f32,
    level: f32,
    curvature: f32,
    amplitude: f32,
    reach: f32,
    sees: &'a dyn Fn(Vec3, Vec3) -> bool,
}

impl View<'_> {
    fn cover(&self, corner: Vec2, side: f32, out: &mut Vec<[f32; 4]>) {
        let far_corner = corner + side;
        let near = (corner - self.eye)
            .max(self.eye - far_corner)
            .max(Vec2::ZERO)
            .length();
        if near > self.reach {
            return;
        }
        let far = (self.eye - corner)
            .abs()
            .max((self.eye - far_corner).abs())
            .length();
        // The waves move the water sideways as well as up and down.
        let margin = Vec2::splat(self.amplitude);
        let (low, high) = (corner - margin, far_corner + margin);
        let drop = |distance: f32| self.curvature * distance * distance;
        let bottom = self.level - self.amplitude - drop(far);
        let top = self.level + self.amplitude - drop(near);
        if !(self.sees)(
            Vec3::new(low.x, bottom, low.y),
            Vec3::new(high.x, top, high.y),
        ) {
            return;
        }
        if side > FINEST_M && near.hypot(self.height) < 0.5 * SQUARE_REACH * side {
            let half = 0.5 * side;
            for (x, z) in [(0.0, 0.0), (1.0, 0.0), (0.0, 1.0), (1.0, 1.0)] {
                self.cover(corner + Vec2::new(x, z) * half, half, out);
            }
            return;
        }
        out.push([corner.x, corner.y, side, 0.0]);
    }
}

/// The band of wavenumbers, in radians per metre, of a cascade.
fn band(cascade: usize) -> [f32; 2] {
    let split = |next: usize| TAU * BAND_WAVES / PATCH_M[next];
    let low = if cascade == 0 { 0.0 } else { split(cascade) };
    let high = if cascade + 1 < CASCADES {
        split(cascade + 1)
    } else {
        f32::INFINITY
    };
    [low, high]
}

/// The spectrum of a sea: the energy of its waves by their wavenumber.
struct Spectrum {
    alpha: f32,
    peak: f32,
    wind: f32,
    /// Where the wind blows to, in radians from +x toward +z.
    direction: f32,
    swell: f32,
    /// Depth of the water that bounds the long waves, in metres.
    depth: f32,
}

impl Spectrum {
    fn new(settings: &OceanSettings, depth_m: f32) -> Self {
        let wind = settings.wind_speed.max(OceanSettings::MIN_WIND);
        Self {
            alpha: 0.076 * (wind * wind / (FETCH_M * GRAVITY)).powf(0.22),
            // A light wind has the time to raise all the waves it can: their peak does
            // not go below that of a fully grown sea.
            peak: (22.0 * (GRAVITY * GRAVITY / (wind * FETCH_M)).cbrt())
                .max(0.877 * GRAVITY / wind),
            wind,
            direction: settings.wind_direction.to_radians(),
            swell: settings.swell,
            depth: depth_m.max(1.0),
        }
    }

    /// The variance of the height that the waves of wavenumber `k` hold, per unit of
    /// area of the plane of wavenumbers, in m⁴.
    fn density(&self, k: glam::Vec2) -> f32 {
        let length = k.length();
        let shallow = (length * self.depth).min(20.0).tanh();
        let omega = (GRAVITY * length * shallow).sqrt();
        // How fast the frequency grows with the wavenumber.
        let sech = 1.0 / (length * self.depth).min(20.0).cosh();
        let speed = GRAVITY * (shallow + length * self.depth * sech * sech) / (2.0 * omega);
        let peak = self.peak;
        let width = if omega <= peak { 0.07 } else { 0.09 };
        let r = (-(omega - peak).powi(2) / (2.0 * (width * peak).powi(2))).exp();
        let jonswap = self.alpha * GRAVITY * GRAVITY / omega.powi(5)
            * (-1.25 * (peak / omega).powi(4)).exp()
            * PEAK_ENHANCEMENT.powf(r);
        // The long waves feel the bed of a shallow sea (Kitaigorodskii).
        let h = omega * (self.depth / GRAVITY).sqrt();
        let bed = if h < 1.0 {
            0.5 * h * h
        } else if h < 2.0 {
            1.0 - 0.5 * (2.0 - h).powi(2)
        } else {
            1.0
        };
        // How the waves spread around the wind: narrow at the peak, wide far from it,
        // and narrow again for a swell.
        let ratio = omega / peak;
        let spread = if ratio <= 1.0 {
            6.97 * ratio.powf(4.06)
        } else {
            9.77 * ratio.powf(-2.33 - 1.45 * (self.wind * peak / GRAVITY - 1.17))
        };
        let spread = spread + 16.0 * (1.0 / ratio).tanh() * self.swell * self.swell;
        let half = 0.5 * (k.y.atan2(k.x) - self.direction);
        // The integral of cos^2s over a turn, by an approximation that holds well
        // enough over the whole range of s.
        let share =
            (spread + 0.25).sqrt() / (2.0 * PI.sqrt()) * half.cos().abs().powf(2.0 * spread);
        jonswap * bed * share * speed / length
    }
}

/// Two numbers of a normal law, the same for the same wave whatever the wind.
fn gaussians(cascade: usize, x: i32, z: i32) -> [f32; 2] {
    let mut state = (x as u32)
        .wrapping_mul(0x9e37_79b1)
        .wrapping_add((z as u32).wrapping_mul(0x85eb_ca77))
        .wrapping_add((cascade as u32 + 1).wrapping_mul(0xc2b2_ae3d));
    let mut uniform = || {
        state = state.wrapping_mul(747_796_405).wrapping_add(2_891_336_453);
        let word = ((state >> ((state >> 28) + 4)) ^ state).wrapping_mul(277_803_737);
        (((word >> 22) ^ word) >> 8) as f32 / (1u32 << 24) as f32
    };
    let radius = (-2.0 * (1.0 - uniform()).ln()).sqrt();
    let (sin, cos) = (TAU * uniform()).sin_cos();
    [radius * cos, radius * sin]
}

/// The waves of a sea at the start of its clock, as the GPU takes them.
pub struct Waves {
    /// For each cascade, then each row of `SIZE` wavenumbers along z: the amplitude of
    /// the wave of this wavenumber, then that of the opposite one, each real then
    /// imaginary. Index `i` along a side is the wavenumber `2π i / PATCH_M`, or
    /// `2π (i - SIZE) / PATCH_M` for the second half.
    pub amplitudes: Vec<[f32; 4]>,
    /// The variance of the slope of the waves that each cascade holds, along one axis.
    pub slope_variances: [f32; CASCADES],
}

impl Waves {
    pub fn new(settings: &OceanSettings, depth_m: f32) -> Self {
        let spectrum = Spectrum::new(settings, depth_m);
        let half = SIZE as i32 / 2;
        let signed = |i: usize| {
            let i = i as i32;
            if i >= half {
                i - SIZE as i32
            } else {
                i
            }
        };
        // The wave of the wavenumber (x, z), in units of 2π over the side of the cascade,
        // and the slope variance that it brings.
        let wave = |cascade: usize, x: i32, z: i32| -> ([f32; 2], f32) {
            let step = TAU / PATCH_M[cascade];
            let k = glam::Vec2::new(x as f32, z as f32) * step;
            let length = k.length();
            let [low, high] = band(cascade);
            // The row and the column of half the size have no opposite: without them the
            // sea is real.
            if length <= low || length > high || length == 0.0 || x == -half || z == -half {
                return ([0.0; 2], 0.0);
            }
            let variance = spectrum.density(k) * step * step;
            let amplitude = 0.5 * variance.max(0.0).sqrt();
            let [a, b] = gaussians(cascade, x, z);
            ([a * amplitude, b * amplitude], length * length * variance)
        };
        let rows: Vec<(Vec<[f32; 4]>, f32)> = (0..CASCADES * SIZE)
            .into_par_iter()
            .map(|row| {
                let (cascade, z) = (row / SIZE, signed(row % SIZE));
                let mut slopes = 0.0;
                let row = (0..SIZE)
                    .map(|column| {
                        let x = signed(column);
                        let (here, slope) = wave(cascade, x, z);
                        let (opposite, _) = wave(cascade, -x, -z);
                        slopes += slope;
                        [here[0], here[1], opposite[0], opposite[1]]
                    })
                    .collect();
                (row, slopes)
            })
            .collect();
        // Half of the variance of the slope goes to each axis.
        let slope_variances = std::array::from_fn(|cascade| {
            let rows = &rows[cascade * SIZE..][..SIZE];
            0.5 * rows.iter().map(|(_, slopes)| slopes).sum::<f32>()
        });
        Self {
            amplitudes: rows.into_iter().flat_map(|(row, _)| row).collect(),
            slope_variances,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The waves that the cascades hold are as high as the spectrum says, for a light wind
    /// as for a storm.
    #[test]
    fn the_waves_are_as_high_as_the_wind_makes_them() {
        for wind in [3.0, 6.5, 12.0, 25.0] {
            let settings = OceanSettings {
                wind_speed: wind,
                ..Default::default()
            };
            let waves = Waves::new(&settings, 1000.0);
            // A wave and its opposite both add to the height at a place.
            let variance: f32 = (waves.amplitudes.iter())
                .map(|[a, b, c, d]| a * a + b * b + c * c + d * d)
                .sum();
            let height = 4.0 * variance.sqrt();
            let expected = settings.significant_height();
            assert!(
                (0.8..1.2).contains(&(height / expected)),
                "{wind} m/s: {height} m for {expected} m"
            );
        }
    }

    /// The squares of the surface cover the water around the camera once, and squares
    /// that touch differ by one level at most, which is what lets them meet.
    #[test]
    fn the_squares_of_the_sea_meet() {
        let mut out = Vec::new();
        for eye in [Vec3::new(3.0, 2.0, -7.0), Vec3::new(811.0, 300.0, 64.0)] {
            squares(eye, 0.0, 1e-7, 2.0, &|_, _| true, &mut out);
            assert!(out.len() < 2_000, "{}", out.len());
            let at = |p: Vec2| {
                let mut holders = out.iter().filter(|&&[x, z, side, _]| {
                    p.x >= x && p.x < x + side && p.y >= z && p.y < z + side
                });
                let holder = holders.next().map(|square| square[2]);
                assert!(holders.next().is_none(), "two squares at {p}");
                holder
            };
            let near = Vec2::new(eye.x, eye.z);
            for &[x, z, side, _] in &out {
                let corner = Vec2::new(x, z);
                if corner.distance(near) > 5_000.0 {
                    continue;
                }
                // Just beyond the middle of each side.
                for step in [
                    Vec2::new(0.5, -0.001),
                    Vec2::new(0.5, 1.001),
                    Vec2::new(-0.001, 0.5),
                    Vec2::new(1.001, 0.5),
                ] {
                    let beside = at(corner + step * side).expect("a square beside");
                    assert!(
                        (0.5..=2.0).contains(&(beside / side)),
                        "{side} m beside {beside} m"
                    );
                }
            }
        }
    }
}
