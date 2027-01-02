//! The pictures that a tree wears: the spray of needles, the bunch of leaves or the atlas
//! of a shrub (`leaf.rs`) of every card of foliage, and the bark of the trunk and branches, with their normal and
//! roughness maps.
//! The program draws them from the parameters of the tree, so that they need no
//! file and a tree exports with the very pictures that its preview shows.
//!
//! In every picture row 0 is at `v = 0`: the base of a spray, and the lower end
//! of the bark along its branch.

use super::{bark::Bark, leaf, params::TreeParams};
use crate::ecs::id::MaterialId;

/// The size of the pictures of a spray, in pixels.
pub const SPRAY_SIZE: [u32; 2] = [128, 256];
/// The size of the pictures of a bunch of leaves, in pixels.
pub const BUNCH_SIZE: [u32; 2] = [256, 256];
/// The side of the pictures of the bark, which repeat in both directions.
pub const BARK_SIDE: u32 = 512;
/// The length of a branch that one picture of the bark covers, in metres.
pub const BARK_TILE_M: f32 = 1.5;

/// Straight RGBA, 8 bits a channel.
#[derive(Clone)]
pub struct Texture {
    pub size: [u32; 2],
    pub rgba: Vec<u8>,
}

impl Texture {
    pub fn new(size: [u32; 2]) -> Self {
        let pixels = size[0] as usize * size[1] as usize;
        Self {
            size,
            rgba: vec![0; 4 * pixels],
        }
    }

    /// Gives the clear texels the mean colour of the others, so that filtering
    /// does not darken the edges of what is drawn.
    pub fn bleed(&mut self) {
        let mut sum = [0u64; 3];
        let mut weight = 0;
        for texel in self.rgba.as_chunks::<4>().0 {
            let alpha = u64::from(texel[3]);
            for (total, &channel) in sum.iter_mut().zip(&texel[..3]) {
                *total += u64::from(channel) * alpha;
            }
            weight += alpha;
        }
        let mean = sum.map(|total| (total / weight.max(1)) as u8);
        for texel in self.rgba.as_chunks_mut::<4>().0 {
            if texel[3] == 0 {
                texel[..3].copy_from_slice(&mean);
            }
        }
    }
}

/// Scales the alpha of the texels, up at most, until about `share` of them pass a
/// cut at `cut` (of 255).
pub fn keep_coverage(level: &mut [u8], share: f32, cut: f32) {
    let wanted = share * (level.len() / 4) as f32;
    let (mut low, mut high) = (1.0f32, 16.0f32);
    for _ in 0..12 {
        let scale = (low + high) * 0.5;
        let passing = level
            .as_chunks::<4>()
            .0
            .iter()
            .filter(|t| f32::from(t[3]) * scale >= cut)
            .count() as f32;
        if passing < wanted {
            low = scale;
        } else {
            high = scale;
        }
    }
    for texel in level.as_chunks_mut::<4>().0 {
        texel[3] = (f32::from(texel[3]) * high).min(255.0) as u8;
    }
}

/// The pictures of one material.
#[derive(Clone)]
pub struct Maps {
    /// sRGB, with the coverage in the alpha.
    pub color: Texture,
    /// Tangent space: red along `u`, green along `v`.
    pub normal: Texture,
}

/// The share of the whiteness of a birch trunk that its limbs and twigs keep: the young
/// wood of a birch is darker than its trunk.
const BRANCH_WHITE: f32 = 0.4;

/// The plates of a grown bark: how many cells of them lie across the picture and along
/// it, the share of the ridge that its furrows take, and how much they darken it.
type Plates = ([u32; 2], f32, f32);
const CONIFER_PLATES: Plates = ([14, 4], 0.38, 0.7);
/// Narrow and long, as on an old maple, with sharp furrows.
const BROADLEAF_PLATES: Plates = ([18, 2], 0.3, 1.15);

/// The materials of a tree.
pub struct Materials {
    pub foliage: Maps,
    /// Of the trunk and of the branches, as `bark::TRUNK` and `bark::BRANCHES`.
    pub bark: [Bark; 2],
}

/// What decides the pictures of a tree: two trees with the same key wear the same.
#[derive(Clone, Copy, PartialEq, Debug)]
pub struct Key {
    /// Of a conifer, a broadleaf or a shrub.
    kind: u8,
    numbers: [f32; 7],
    materials: [Option<MaterialId>; 2],
}

impl Materials {
    pub fn key(params: &TreeParams) -> Key {
        let (kind, numbers) = match params {
            TreeParams::Conifer(p) => {
                (0, [p.tone, p.bark_tone, p.bark_furrows, 0.0, 0.0, 0.0, 0.0])
            }
            TreeParams::Broadleaf(p) => (
                1,
                [
                    p.tone,
                    p.autumn,
                    p.leaf_shape as f32,
                    p.bark_white,
                    p.bark_furrows,
                    0.0,
                    0.0,
                ],
            ),
            TreeParams::Shrub(p) => (
                2,
                [
                    p.tone,
                    p.autumn,
                    p.leaf_shape as f32,
                    p.flower_shape as f32,
                    p.fruit_shape as f32,
                    p.bark_tone,
                    p.bark_furrows,
                ],
            ),
        };
        Key {
            kind,
            numbers,
            materials: params.materials(),
        }
    }

    /// The pictures of a tree. `assigned` are those of the materials of the library that
    /// its trunk and its branches wear; the program draws the bark where there is none.
    pub fn new(params: &TreeParams, assigned: [Option<Bark>; 2]) -> Self {
        let params = params.clamped();
        let (foliage, base, white, furrows, plates) = match params {
            TreeParams::Conifer(p) => (
                needle_spray(p.tone),
                mix(GREY_BARK, RED_BARK, p.bark_tone),
                0.0,
                p.bark_furrows,
                CONIFER_PLATES,
            ),
            TreeParams::Broadleaf(p) => (
                leaf::bunch(p.leaf_shape, p.tone, p.autumn),
                mix(GREY_BARK, RED_BARK, 0.2),
                p.bark_white,
                p.bark_furrows,
                BROADLEAF_PLATES,
            ),
            TreeParams::Shrub(p) => (
                leaf::shrub(
                    p.leaf_shape,
                    p.tone,
                    p.autumn,
                    p.flower_shape,
                    p.fruit_shape,
                ),
                // The red comes in late: most barks are browns.
                mix(BROWN_BARK, CRIMSON_BARK, p.bark_tone * p.bark_tone),
                0.0,
                p.bark_furrows,
                BROADLEAF_PLATES,
            ),
        };
        let drawn = |white: f32| {
            let (maps, roughness) = bark(base, white, furrows, plates);
            Bark {
                maps,
                roughness,
                tiling: [1.0; 2],
            }
        };
        let [trunk, branches] = assigned;
        Self {
            foliage,
            bark: [
                trunk.unwrap_or_else(|| drawn(white)),
                branches.unwrap_or_else(|| drawn(white * BRANCH_WHITE)),
            ],
        }
    }

    /// How many times the pictures of the bark repeat across the coordinates of the mesh.
    pub fn tiling(&self) -> [[f32; 2]; 2] {
        self.bark.each_ref().map(|bark| bark.tiling)
    }
}

/// A linear value as a byte of an sRGB picture.
pub fn srgb_byte(value: f32) -> u8 {
    let v = value.clamp(0.0, 1.0);
    let encoded = if v <= 0.003_130_8 {
        v * 12.92
    } else {
        1.055 * v.powf(1.0 / 2.4) - 0.055
    };
    unit_byte(encoded)
}

/// The linear value of a byte of an sRGB picture.
pub fn srgb_linear(byte: u8) -> f32 {
    let v = f32::from(byte) / 255.0;
    if v <= 0.040_45 {
        v / 12.92
    } else {
        ((v + 0.055) / 1.055).powf(2.4)
    }
}

pub(super) fn unit_byte(value: f32) -> u8 {
    (value.clamp(0.0, 1.0) * 255.0 + 0.5) as u8
}

/// The normal map of a relief given as heights in texels, row by row. With
/// `wrap` the relief repeats at its edges.
pub(super) fn normal_map(heights: &[f32], size: [u32; 2], wrap: bool) -> Texture {
    let [width, height] = size.map(|side| side as usize);
    let at = |x: isize, y: isize| {
        let (x, y) = if wrap {
            (x.rem_euclid(width as isize), y.rem_euclid(height as isize))
        } else {
            (
                x.clamp(0, width as isize - 1),
                y.clamp(0, height as isize - 1),
            )
        };
        heights[y as usize * width + x as usize]
    };
    let mut map = Texture::new(size);
    for (i, texel) in map.rgba.as_chunks_mut::<4>().0.iter_mut().enumerate() {
        let (x, y) = ((i % width) as isize, (i / width) as isize);
        let dx = (at(x + 1, y) - at(x - 1, y)) * 0.5;
        let dy = (at(x, y + 1) - at(x, y - 1)) * 0.5;
        let length = (dx * dx + dy * dy + 1.0).sqrt();
        *texel = [
            unit_byte(-dx / length * 0.5 + 0.5),
            unit_byte(-dy / length * 0.5 + 0.5),
            unit_byte(1.0 / length * 0.5 + 0.5),
            255,
        ];
    }
    map
}

/// A small generator of numbers in `0..1`, the same on every machine.
pub struct Random(u64);

impl Random {
    pub fn new(seed: u32) -> Self {
        let mut random = Self(u64::from(seed) ^ 0x9E37_79B9_7F4A_7C15);
        random.next();
        random.next();
        random
    }

    pub fn next(&mut self) -> f32 {
        // splitmix64.
        self.0 = self.0.wrapping_add(0x9E37_79B9_7F4A_7C15);
        let mut z = self.0;
        z = (z ^ (z >> 30)).wrapping_mul(0xBF58_476D_1CE4_E5B9);
        z = (z ^ (z >> 27)).wrapping_mul(0x94D0_49BB_1331_11EB);
        z ^= z >> 31;
        (z >> 40) as f32 / (1u64 << 24) as f32
    }

    /// A number in `-1..1`.
    pub fn signed(&mut self) -> f32 {
        self.next() * 2.0 - 1.0
    }
}

/// The distance from a point to a segment.
pub(super) fn distance_to_segment(p: [f32; 2], a: [f32; 2], b: [f32; 2]) -> f32 {
    let ab = [b[0] - a[0], b[1] - a[1]];
    let ap = [p[0] - a[0], p[1] - a[1]];
    let length2 = (ab[0] * ab[0] + ab[1] * ab[1]).max(1e-6);
    let t = ((ap[0] * ab[0] + ap[1] * ab[1]) / length2).clamp(0.0, 1.0);
    let d = [ap[0] - ab[0] * t, ap[1] - ab[1] * t];
    (d[0] * d[0] + d[1] * d[1]).sqrt()
}

struct Stroke {
    from: [f32; 2],
    to: [f32; 2],
    radius: f32,
    /// Before the tint, with gamma 2.2.
    color: [f32; 3],
}

/// The stem and the needles of a spray: pairs of needles that sweep toward the
/// tip, longest near the base.
fn strokes() -> Vec<Stroke> {
    let [width, height] = SPRAY_SIZE.map(|side| side as f32);
    let mut random = Random::new(1);
    let mut strokes = Vec::new();
    let middle = width / 2.0;
    strokes.push(Stroke {
        from: [middle, 2.0],
        to: [middle, height - 4.0],
        radius: 1.6,
        color: [0.30, 0.22, 0.14],
    });
    const STEPS: usize = 22;
    for step in 0..STEPS {
        let v = 0.05 + 0.93 * step as f32 / (STEPS - 1) as f32;
        // Needles are short at the base, longest a little way up, and shorten
        // to the tip.
        let envelope = (v / 0.18).min(1.0) * (1.0 - 0.8 * v * v);
        for side in [-1.0f32, 1.0] {
            for _ in 0..3 {
                let y = v * height + random.signed() * 3.0;
                let length = 60.0 * envelope * (0.8 + 0.3 * random.next());
                let sweep = (58.0 + 14.0 * random.signed()).to_radians();
                let shade = 0.75 + 0.5 * random.next();
                strokes.push(Stroke {
                    from: [middle, y],
                    to: [
                        middle + side * length * sweep.sin(),
                        y + length * sweep.cos(),
                    ],
                    radius: 1.15 + 0.3 * random.next(),
                    color: [0.17 * shade, 0.36 * shade, 0.20 * shade],
                });
            }
        }
    }
    strokes
}

/// The spray of needles, its colour tinted from dark blue-green (`tone` 0) to
/// light yellow-green (1).
pub(super) fn needle_spray(tone: f32) -> Maps {
    let [width, height] = SPRAY_SIZE.map(|side| side as usize);
    let mut color = Texture::new(SPRAY_SIZE);
    // The needles are round: the height of their surface, in texels.
    let mut heights = vec![0.0f32; width * height];
    let (cold, warm) = ([0.7, 1.0, 1.15], [1.5, 1.3, 0.6]);
    let tint: [f32; 3] = std::array::from_fn(|i| cold[i] + (warm[i] - cold[i]) * tone);
    for stroke in &strokes() {
        let reach = stroke.radius + 1.0;
        let low = |a: f32, b: f32| (a.min(b) - reach).floor().max(0.0) as usize;
        let high = |a: f32, b: f32, side: usize| ((a.max(b) + reach).ceil() as usize).min(side - 1);
        let (x_range, y_range) = (
            low(stroke.from[0], stroke.to[0])..=high(stroke.from[0], stroke.to[0], width),
            low(stroke.from[1], stroke.to[1])..=high(stroke.from[1], stroke.to[1], height),
        );
        // The stored colour is the albedo of the foliage: the stroke's colour
        // brought back to linear light, tinted and dimmed.
        let albedo: [u8; 3] = std::array::from_fn(|i| {
            let encoded = stroke.color[i].powf(1.0 / 2.2);
            srgb_byte(encoded * encoded * tint[i] * 0.3)
        });
        for y in y_range {
            for x in x_range.clone() {
                let d =
                    distance_to_segment([x as f32 + 0.5, y as f32 + 0.5], stroke.from, stroke.to);
                let coverage = (stroke.radius + 0.5 - d).clamp(0.0, 1.0);
                let i = y * width + x;
                if coverage > f32::from(color.rgba[4 * i + 3]) / 255.0 {
                    color.rgba[4 * i..4 * i + 3].copy_from_slice(&albedo);
                    color.rgba[4 * i + 3] = unit_byte(coverage);
                }
                let across = (d / stroke.radius).min(1.0);
                heights[i] = heights[i].max(stroke.radius * (1.0 - across * across).sqrt());
            }
        }
    }
    color.bleed();
    Maps {
        color,
        normal: normal_map(&heights, SPRAY_SIZE, false),
    }
}

/// Value noise that repeats every `period` cells, in `0..1`.
fn noise(x: f32, y: f32, period: [u32; 2], seed: u32) -> f32 {
    let corner = |ix: i32, iy: i32| {
        let ix = ix.rem_euclid(period[0] as i32) as u32;
        let iy = iy.rem_euclid(period[1] as i32) as u32;
        let mut h = ix.wrapping_mul(0x8DA6_B343) ^ iy.wrapping_mul(0xD816_3841) ^ seed;
        h = (h ^ (h >> 15)).wrapping_mul(0x2C1B_3C6D);
        h = (h ^ (h >> 12)).wrapping_mul(0x297A_2D39);
        ((h ^ (h >> 15)) >> 8) as f32 / (1u32 << 24) as f32
    };
    let (x0, y0) = (x.floor(), y.floor());
    let smooth = |t: f32| t * t * (3.0 - 2.0 * t);
    let (tx, ty) = (smooth(x - x0), smooth(y - y0));
    let (ix, iy) = (x0 as i32, y0 as i32);
    let low = corner(ix, iy) + (corner(ix + 1, iy) - corner(ix, iy)) * tx;
    let high = corner(ix, iy + 1) + (corner(ix + 1, iy + 1) - corner(ix, iy + 1)) * tx;
    low + (high - low) * ty
}

/// Several octaves of noise over the whole picture, `u` and `v` in `0..1`, with
/// `cells` of the largest one across and along.
fn fractal(u: f32, v: f32, cells: [u32; 2], seed: u32) -> f32 {
    let mut sum = 0.0;
    let mut weight = 0.5;
    for octave in 0..4 {
        let period = cells.map(|side| side << octave);
        sum += weight
            * noise(
                u * period[0] as f32,
                v * period[1] as f32,
                period,
                seed + octave,
            );
        weight *= 0.5;
    }
    sum / 0.9375
}

fn mix(a: [f32; 3], b: [f32; 3], t: f32) -> [f32; 3] {
    std::array::from_fn(|i| a[i] + (b[i] - a[i]) * t)
}

/// The colours that the bark of a tree goes between, and those of a shrub.
const GREY_BARK: [f32; 3] = [0.098, 0.090, 0.082];
const RED_BARK: [f32; 3] = [0.150, 0.082, 0.046];
const BROWN_BARK: [f32; 3] = [0.090, 0.074, 0.056];
const CRIMSON_BARK: [f32; 3] = [0.330, 0.030, 0.022];

/// Bark: plates separated by furrows that run along the branch. `white` turns it into the
/// bark of a birch, pale, with dashes across and black patches. Returns its colour and
/// normals, and its roughness. `base` is its colour, in linear light.
fn bark(
    base: [f32; 3],
    white: f32,
    furrows: f32,
    (cells, groove_width, darkening): Plates,
) -> (Maps, Texture) {
    let size = [BARK_SIDE; 2];
    let side = BARK_SIDE as usize;
    let mut color = Texture::new(size);
    let mut roughness = Texture::new(size);
    let mut heights = vec![0.0f32; side * side];
    for (i, height) in heights.iter_mut().enumerate() {
        let u = (i % side) as f32 / side as f32;
        let v = (i / side) as f32 / side as f32;
        // The furrows wander where the noise crosses its middle.
        let bend = (fractal(u, v, [4, 4], 11) - 0.5) * 0.12;
        let field = fractal(u + bend, v, cells, 23);
        let ridge = 1.0 - (field * 2.0 - 1.0).abs();
        let groove = ((ridge - (1.0 - groove_width)) / groove_width).clamp(0.0, 1.0);
        let grain = fractal(u, v, [64, 24], 37);
        *height = (grain * 3.0 - groove * 11.0) * furrows;
        let shade = (1.0 - darkening * furrows * groove).max(0.1) * (0.7 + 0.6 * grain);
        let mut albedo = base.map(|value| value * shade);
        let mut rough = 0.75 + 0.2 * furrows * groove;
        if white > 0.0 {
            // Dashes lie across the branch, patches gather where the bark broke.
            let dash = ((fractal(u, v, [5, 48], 41) - 0.6) / 0.08).clamp(0.0, 1.0);
            let patch = fractal(u + bend, v, [4, 6], 53) + (grain - 0.5) * 0.25;
            let patch = ((patch - 0.66) / 0.05).clamp(0.0, 1.0);
            let mark = dash.max(patch);
            let paper = 0.85 + 0.3 * fractal(u, v, [3, 16], 61);
            let pale = [0.55, 0.53, 0.48];
            for (value, pale) in albedo.iter_mut().zip(pale) {
                let birch = pale * paper * (0.92 + 0.16 * grain) * (1.0 - 0.9 * mark) + 0.012;
                *value += (birch - *value) * white;
            }
            let birch = (grain - dash * 1.5 - patch * 5.0 * furrows) * 0.8;
            *height += (birch - *height) * white;
            rough += (0.6 + 0.3 * mark - rough) * white;
        }
        let texel = &mut color.rgba[4 * i..4 * i + 4];
        for (channel, value) in texel.iter_mut().zip(albedo) {
            *channel = srgb_byte(value);
        }
        texel[3] = 255;
        let rough = unit_byte(rough);
        roughness.rgba[4 * i..4 * i + 4].copy_from_slice(&[rough, rough, rough, 255]);
    }
    let normal = normal_map(&heights, size, true);
    (Maps { color, normal }, roughness)
}
