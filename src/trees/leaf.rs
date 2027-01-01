//! The picture of a bunch of leaves: a sprig with its stems and leaves, drawn on the card
//! that a broadleaf tree puts along its twigs. A shrub wears an atlas of four such
//! pictures: its foliage, its flower and its fruit. Row 0 is the foot of the sprig.

use super::{
    params::{
        BLUEBERRY_LEAF, BLUE_BERRIES, CLUSTER_FLOWER, DOGWOOD_LEAF, MAPLE_LEAF, NEEDLE_FOLIAGE,
        RED_CONE, RED_HIPS, ROSE_FLOWER, ROSE_LEAF, SUMAC_LEAF, WHITE_BERRIES, WILLOW_LEAF,
    },
    texture::{
        distance_to_segment, needle_spray, normal_map, srgb_byte, unit_byte, Maps, Random, Texture,
        BUNCH_SIZE, SPRAY_SIZE,
    },
};
use glam::Vec2;

/// The length of a leaf in the picture, in pixels.
const LEAF_PX: f32 = 54.0;

/// Half of the outline of a leaf of sugar maple, from its stalk to its tip, in lengths of
/// the leaf: across, then along. Five lobes.
const MAPLE_HALF: [[f32; 2]; 15] = [
    [0.00, 0.14],
    [0.17, 0.06],
    [0.36, 0.09],
    [0.31, 0.20],
    [0.55, 0.38],
    [0.44, 0.42],
    [0.52, 0.58],
    [0.37, 0.57],
    [0.33, 0.66],
    [0.16, 0.53],
    [0.19, 0.73],
    [0.26, 0.77],
    [0.12, 0.79],
    [0.07, 0.90],
    [0.00, 1.00],
];
/// Where the veins of the maple go from the foot of the blade.
const MAPLE_VEINS: [[f32; 2]; 5] = [
    [0.00, 0.95],
    [0.47, 0.56],
    [-0.47, 0.56],
    [0.32, 0.12],
    [-0.32, 0.12],
];

/// The outline of a leaf of silver birch: a triangle with a broad foot, a long tip and
/// teeth along its edges.
fn birch_half() -> Vec<[f32; 2]> {
    const POINTS: usize = 30;
    (0..=POINTS)
        .map(|i| {
            let t = i as f32 / POINTS as f32;
            let width = if t < 0.3 {
                0.40 * (1.0 - ((0.3 - t) / 0.34).powi(2)).sqrt()
            } else {
                0.40 * ((1.0 - t) / 0.7).powf(1.15)
            };
            let tooth = if i % 2 == 0 { 1.07 } else { 0.95 };
            [width * tooth, 0.08 + 0.92 * t]
        })
        .collect()
}

/// The whole outline from one half of it, which is mirrored.
fn outline(half: &[[f32; 2]]) -> Vec<[f32; 2]> {
    let left = half.iter().rev().map(|&[x, y]| [-x, y]);
    half.iter().copied().chain(left).collect()
}

/// How far a point is inside an outline, negative when outside.
fn inside(outline: &[[f32; 2]], p: [f32; 2]) -> f32 {
    let mut within = false;
    let mut nearest = f32::MAX;
    let mut a = outline[outline.len() - 1];
    for &b in outline {
        nearest = nearest.min(distance_to_segment(p, a, b));
        if (a[1] > p[1]) != (b[1] > p[1])
            && p[0] < (b[0] - a[0]) * (p[1] - a[1]) / (b[1] - a[1]) + a[0]
        {
            within = !within;
        }
        a = b;
    }
    if within {
        nearest
    } else {
        -nearest
    }
}

/// The picture being drawn, its colour in linear light.
struct Canvas {
    color: Vec<[f32; 4]>,
    heights: Vec<f32>,
}

impl Canvas {
    fn new() -> Self {
        let pixels = BUNCH_SIZE[0] as usize * BUNCH_SIZE[1] as usize;
        Self {
            color: vec![[0.0; 4]; pixels],
            heights: vec![0.0; pixels],
        }
    }

    /// Runs `paint` on every pixel of a box, clipped to the picture. It gives the
    /// colour, how much of the pixel it covers and the height there, or nothing.
    fn paint(
        &mut self,
        low: [f32; 2],
        high: [f32; 2],
        mut paint: impl FnMut([f32; 2]) -> Option<([f32; 3], f32, f32)>,
    ) {
        let [width, height] = BUNCH_SIZE.map(|side| side as usize);
        let first = low.map(|v| v.floor().max(0.0) as usize);
        let last = [
            (high[0].ceil().max(0.0) as usize).min(width - 1),
            (high[1].ceil().max(0.0) as usize).min(height - 1),
        ];
        for y in first[1]..=last[1] {
            for x in first[0]..=last[0] {
                let Some((color, coverage, relief)) = paint([x as f32 + 0.5, y as f32 + 0.5])
                else {
                    continue;
                };
                let i = y * width + x;
                let under = &mut self.color[i];
                let alpha = coverage + under[3] * (1.0 - coverage);
                for (old, new) in under.iter_mut().zip(color) {
                    *old = (new * coverage + *old * (alpha - coverage)) / alpha;
                }
                under[3] = alpha;
                self.heights[i] += (relief - self.heights[i]) * coverage;
            }
        }
    }

    fn stem(&mut self, from: [f32; 2], to: [f32; 2], radius: f32) {
        let reach = radius + 1.0;
        let low = [from[0].min(to[0]) - reach, from[1].min(to[1]) - reach];
        let high = [from[0].max(to[0]) + reach, from[1].max(to[1]) + reach];
        self.paint(low, high, |p| {
            let d = distance_to_segment(p, from, to);
            let coverage = (radius + 0.5 - d).clamp(0.0, 1.0);
            (coverage > 0.0).then_some(([0.055, 0.035, 0.018], coverage, radius))
        });
    }

    /// A filled ellipse of half sides `radii`, turned by `angle` as a leaf is, darker
    /// toward its edge.
    fn spot(&mut self, [x, y]: [f32; 2], radii: [f32; 2], angle: f32, color: [f32; 3]) {
        let (sin, cos) = angle.sin_cos();
        let reach = radii[0].max(radii[1]) + 1.0;
        let smallest = radii[0].min(radii[1]);
        self.paint([x - reach, y - reach], [x + reach, y + reach], |p| {
            let (dx, dy) = (p[0] - x, p[1] - y);
            let across = (dx * cos - dy * sin) / radii[0];
            let along = (dx * sin + dy * cos) / radii[1];
            let out = across.hypot(along);
            let coverage = ((1.0 - out) * smallest + 0.5).clamp(0.0, 1.0);
            let round = (1.0 - out * out).max(0.0).sqrt();
            let shade = 0.75 + 0.25 * round;
            (coverage > 0.0).then_some((color.map(|c| c * shade), coverage, round * smallest * 0.4))
        });
    }

    fn maps(self) -> Maps {
        let mut color = Texture::new(BUNCH_SIZE);
        for (texel, [r, g, b, a]) in color.rgba.as_chunks_mut::<4>().0.iter_mut().zip(self.color) {
            if a > 0.0 {
                *texel = [srgb_byte(r), srgb_byte(g), srgb_byte(b), unit_byte(a)];
            }
        }
        color.bleed();
        Maps {
            color,
            normal: normal_map(&self.heights, BUNCH_SIZE, false),
        }
    }
}

fn mix(a: [f32; 3], b: [f32; 3], t: f32) -> [f32; 3] {
    std::array::from_fn(|i| a[i] + (b[i] - a[i]) * t)
}

/// A leaf whose stalk leaves at `foot` and points along `angle` (0 toward the tip of
/// the sprig).
struct Leaf {
    foot: [f32; 2],
    angle: f32,
    length: f32,
    color: [f32; 3],
}

impl Leaf {
    fn draw(&self, canvas: &mut Canvas, outline: &[[f32; 2]], veins: &[[[f32; 2]; 2]]) {
        let (sin, cos) = self.angle.sin_cos();
        let length = self.length;
        // From the leaf, `x` across and `y` along, to the picture.
        let place = |[x, y]: [f32; 2]| {
            [
                self.foot[0] + (x * cos + y * sin) * length,
                self.foot[1] + (y * cos - x * sin) * length,
            ]
        };
        let base = outline[0][1];
        canvas.stem(self.foot, place([0.0, base]), 1.0);
        let corners = [[-0.62, 0.0], [0.62, 0.0], [-0.62, 1.05], [0.62, 1.05]].map(place);
        let low = corners
            .into_iter()
            .fold([f32::MAX; 2], |low, p| [low[0].min(p[0]), low[1].min(p[1])]);
        let high = corners.into_iter().fold([f32::MIN; 2], |high, p| {
            [high[0].max(p[0]), high[1].max(p[1])]
        });
        canvas.paint(low, high, |p| {
            let d = [p[0] - self.foot[0], p[1] - self.foot[1]];
            let local = [
                (d[0] * cos - d[1] * sin) / length,
                (d[0] * sin + d[1] * cos) / length,
            ];
            let depth = inside(outline, local) * length;
            let coverage = (depth + 0.5).clamp(0.0, 1.0);
            if coverage <= 0.0 {
                return None;
            }
            let vein = veins
                .iter()
                .map(|&[a, b]| distance_to_segment(local, a, b) * length)
                .fold(f32::MAX, f32::min);
            let vein = (1.4 - vein).clamp(0.0, 1.0);
            // A blade a little folded along its middle, its veins pressed in.
            let shade =
                1.0 + 0.45 * vein + 0.25 * (local[1] - 0.5) - 0.1 * f32::from(local[0] < 0.0);
            let relief = (depth.min(5.0) * 0.5) - vein * 1.2 + local[0].abs() * 4.0;
            Some((self.color.map(|c| c * shade), coverage, relief))
        });
    }
}

/// The veins of a birch: its middle one and pairs that go off toward the teeth.
fn birch_veins() -> Vec<[[f32; 2]; 2]> {
    let mut veins = vec![[[0.0, 0.08], [0.0, 0.97]]];
    for i in 0..5 {
        let y = 0.14 + 0.13 * i as f32;
        let reach = 0.33 * (1.0 - 0.14 * i as f32);
        for side in [-1.0, 1.0] {
            veins.push([[0.0, y], [side * reach, y + 0.16]]);
        }
    }
    veins
}

/// The bunch of leaves of `shape`, its green from dark (`tone` 0) to light (1), turned
/// toward its colour of autumn by `autumn`.
pub fn bunch(shape: u32, tone: f32, autumn: f32) -> Maps {
    let maple = shape == MAPLE_LEAF;
    let (outline, veins) = if maple {
        let veins = MAPLE_VEINS.map(|tip| [[0.0, 0.16], tip]).to_vec();
        (outline(&MAPLE_HALF), veins)
    } else {
        (outline(&birch_half()), birch_veins())
    };
    let [width, height] = BUNCH_SIZE.map(|side| side as f32);
    let middle = width * 0.5;
    let mut random = Random::new(3);
    let mut canvas = Canvas::new();
    let green = mix([0.03, 0.075, 0.018], [0.13, 0.20, 0.035], tone);

    // The stems of the sprig: the middle one and side ones that alternate or pair.
    let mut stems = vec![([middle, 0.0], [middle, height * 0.72], 2.2)];
    let sides: [(f32, f32); 4] = if maple {
        [(0.16, -1.0), (0.16, 1.0), (0.44, -1.0), (0.44, 1.0)]
    } else {
        [(0.12, -1.0), (0.24, 1.0), (0.42, -1.0), (0.52, 1.0)]
    };
    for (at, side) in sides {
        let from = [middle, at * height];
        let to = [
            middle + side * width * (0.27 - 0.08 * at),
            from[1] + height * 0.2,
        ];
        stems.push((from, to, 1.4));
    }
    for &(from, to, radius) in &stems {
        canvas.stem(from, to, radius);
    }

    // Leaves along every stem, the ones at the ends last so that they lie on top.
    let mut spots = Vec::new();
    for (index, &(from, to, _)) in stems.iter().enumerate() {
        let along = [to[0] - from[0], to[1] - from[1]];
        let heading = along[0].atan2(along[1]);
        let steps: &[f32] = if index == 0 {
            &[0.2, 0.38, 0.56, 0.74, 0.9]
        } else {
            &[0.5, 0.88]
        };
        for (step, &f) in steps.iter().enumerate() {
            let at = [from[0] + along[0] * f, from[1] + along[1] * f];
            let sides: &[f32] = if maple || step % 2 == 0 {
                &[-1.0, 1.0]
            } else {
                &[1.0]
            };
            for &side in sides {
                spots.push((at, heading + side * (0.95 + 0.35 * random.signed())));
            }
        }
        spots.push((to, heading + 0.25 * random.signed()));
    }
    for (at, angle) in spots {
        let length = LEAF_PX * (0.82 + 0.32 * random.next());
        let stalk = if maple { 9.0 } else { 6.0 };
        // Stays on the card: a leaf that would cross an edge is brought back.
        let (sin, cos) = angle.sin_cos();
        let reach = stalk + length * 0.62;
        let margin = length * 0.55 + 1.0;
        // And within a disc, so that the bunch is not square.
        let out = [
            at[0] + sin * reach - middle,
            at[1] + cos * reach - height * 0.52,
        ];
        let far = out[0].hypot(out[1]);
        let inward = (middle - margin) / far.max(middle - margin);
        let center = [
            (middle + out[0] * inward).clamp(margin, width - margin),
            (height * 0.52 + out[1] * inward).clamp(margin, height - margin),
        ];
        let foot = [
            center[0] - sin * length * 0.55,
            center[1] - cos * length * 0.55,
        ];
        canvas.stem(at, foot, 0.9);

        let shade = 0.7 + 0.6 * random.next();
        // Each leaf turns at its own time.
        let turned = (autumn * 1.7 - 0.7 * random.next()).clamp(0.0, 1.0);
        let fall = if maple {
            mix([0.55, 0.22, 0.01], [0.36, 0.028, 0.008], random.next())
        } else {
            mix([0.62, 0.40, 0.02], [0.45, 0.24, 0.015], random.next())
        };
        let leaf = Leaf {
            foot,
            angle,
            length,
            color: mix(green, fall, turned).map(|c| c * shade),
        };
        leaf.draw(&mut canvas, &outline, &veins);
    }
    canvas.maps()
}

/// The side of the atlas of a shrub, in pixels: two pictures of `BUNCH_SIZE` each way.
const ATLAS_SIDE: u32 = 2 * BUNCH_SIZE[0];

/// The corners of the picture of the atlas at `column` and `row`, less half a pixel all
/// round so that its neighbours do not show.
const fn cell(column: u32, row: u32) -> [Vec2; 2] {
    let texel = 0.5 / ATLAS_SIDE as f32;
    let (x, y) = (column as f32 * 0.5, row as f32 * 0.5);
    [
        Vec2::new(x + texel, y + texel),
        Vec2::new(x + 0.5 - texel, y + 0.5 - texel),
    ]
}

/// The part of the atlas that a card of flowers shows, and one of fruits.
pub const FLOWER_CELL: [Vec2; 2] = cell(1, 0);
pub const FRUIT_CELL: [Vec2; 2] = cell(0, 1);

/// The part of the atlas that a card of foliage of `shape` shows. The spray of needles is
/// half as wide as long, and stands in the middle of its picture.
pub fn shrub_leaves(shape: u32) -> [Vec2; 2] {
    let [low, high] = cell(0, 0);
    if shape == NEEDLE_FOLIAGE {
        [Vec2::new(0.125, low.y), Vec2::new(0.375, high.y)]
    } else {
        [low, high]
    }
}

/// The spray of needles in the middle of a picture of the size of a bunch.
fn needles(tone: f32) -> Maps {
    let spray = needle_spray(tone);
    let mut color = Texture::new(BUNCH_SIZE);
    let mut normal = flat_normal(BUNCH_SIZE);
    let left = (BUNCH_SIZE[0] - SPRAY_SIZE[0]) / 2;
    place(&mut color, &spray.color, [left, 0]);
    place(&mut normal, &spray.normal, [left, 0]);
    Maps { color, normal }
}

fn flat_normal(size: [u32; 2]) -> Texture {
    let mut normal = Texture::new(size);
    for texel in normal.rgba.as_chunks_mut::<4>().0 {
        *texel = [128, 128, 255, 255];
    }
    normal
}

/// Copies `part` into `whole` with its first pixel at `at`.
fn place(whole: &mut Texture, part: &Texture, [left, top]: [u32; 2]) {
    let row = 4 * part.size[0] as usize;
    for (y, line) in part.rgba.chunks_exact(row).enumerate() {
        let start = 4 * ((top as usize + y) * whole.size[0] as usize + left as usize);
        whole.rgba[start..start + row].copy_from_slice(line);
    }
}

/// The atlas of a shrub: its foliage, then its flower beside it and its fruit below.
pub fn shrub(shape: u32, tone: f32, autumn: f32, flower: u32, fruit: u32) -> Maps {
    let foliage = if shape == NEEDLE_FOLIAGE {
        needles(tone)
    } else {
        sprig(shape, tone, autumn)
    };
    let mut color = Texture::new([ATLAS_SIDE; 2]);
    let mut normal = flat_normal([ATLAS_SIDE; 2]);
    let side = BUNCH_SIZE[0];
    let pictures = [
        (foliage, [0, 0]),
        (blossom(flower), [side, 0]),
        (berries(fruit), [0, side]),
    ];
    for (maps, at) in pictures {
        place(&mut color, &maps.color, at);
        place(&mut normal, &maps.normal, at);
    }
    Maps { color, normal }
}

/// Half of the outline of a pointed leaf, from its stalk to its tip: `width` across at
/// most, widest at `widest` of its length, with teeth of `tooth` of its width.
fn pointed_half(width: f32, widest: f32, tooth: f32) -> Vec<[f32; 2]> {
    const POINTS: usize = 24;
    (0..=POINTS)
        .map(|i| {
            let t = i as f32 / POINTS as f32;
            let reach = if t < widest {
                (1.0 - ((widest - t) / widest).powi(2)).sqrt()
            } else {
                ((1.0 - t) / (1.0 - widest)).powf(0.8) * (1.0 + (t - widest) * 0.3)
            };
            let bite = if i % 2 == 0 { 1.0 + tooth } else { 1.0 - tooth };
            [width * reach * bite, 0.06 + 0.94 * t]
        })
        .collect()
}

/// A middle vein and pairs that leave it and bend toward the tip.
fn bent_veins(pairs: usize, reach: f32) -> Vec<[[f32; 2]; 2]> {
    let mut veins = vec![[[0.0, 0.06], [0.0, 0.97]]];
    for i in 0..pairs {
        let y = 0.14 + 0.56 * i as f32 / pairs as f32;
        for side in [-1.0, 1.0] {
            let bend = [side * reach * 0.75, y + 0.12];
            veins.push([[0.0, y], bend]);
            veins.push([bend, [side * reach * 0.9, y + 0.27]]);
        }
    }
    veins
}

/// What a leaf of a shrub is shaped like.
struct Blade {
    outline: Vec<[f32; 2]>,
    veins: Vec<[[f32; 2]; 2]>,
}

/// The sprig of a shrub, or for the compound leaves of roses and sumacs, whole leaves
/// of several leaflets.
fn sprig(shape: u32, tone: f32, autumn: f32) -> Maps {
    // The dark and light greens, and what the leaves turn to in autumn.
    let (dark, light, fall) = match shape {
        WILLOW_LEAF => (
            [0.060, 0.105, 0.060],
            [0.170, 0.235, 0.110],
            [[0.55, 0.42, 0.04], [0.36, 0.30, 0.03]],
        ),
        DOGWOOD_LEAF => (
            [0.028, 0.080, 0.022],
            [0.115, 0.205, 0.045],
            [[0.22, 0.020, 0.030], [0.33, 0.055, 0.018]],
        ),
        BLUEBERRY_LEAF => (
            [0.026, 0.078, 0.030],
            [0.105, 0.200, 0.060],
            [[0.48, 0.022, 0.014], [0.25, 0.012, 0.030]],
        ),
        ROSE_LEAF => (
            [0.030, 0.078, 0.028],
            [0.110, 0.190, 0.050],
            [[0.52, 0.26, 0.015], [0.40, 0.060, 0.012]],
        ),
        _ => (
            [0.030, 0.085, 0.022],
            [0.120, 0.215, 0.040],
            [[0.62, 0.075, 0.006], [0.52, 0.190, 0.008]],
        ),
    };
    let green = mix(dark, light, tone);
    let blade = match shape {
        WILLOW_LEAF => Blade {
            outline: outline(&pointed_half(0.11, 0.45, 0.0)),
            veins: vec![[[0.0, 0.06], [0.0, 0.97]]],
        },
        DOGWOOD_LEAF => Blade {
            outline: outline(&pointed_half(0.30, 0.45, 0.0)),
            veins: bent_veins(4, 0.24),
        },
        BLUEBERRY_LEAF => Blade {
            outline: outline(&pointed_half(0.25, 0.5, 0.0)),
            veins: bent_veins(3, 0.18),
        },
        ROSE_LEAF => Blade {
            outline: outline(&pointed_half(0.31, 0.45, 0.06)),
            veins: bent_veins(4, 0.24),
        },
        _ => Blade {
            outline: outline(&pointed_half(0.17, 0.3, 0.07)),
            veins: bent_veins(5, 0.10),
        },
    };
    let [width, height] = BUNCH_SIZE.map(|side| side as f32);
    let middle = width * 0.5;
    let mut random = Random::new(5);
    let mut canvas = Canvas::new();
    let mut leaves: Vec<Leaf> = Vec::new();
    // A leaf from `at` along `angle`, about `length` pixels long.
    let mut leaf = |leaves: &mut Vec<Leaf>, at: [f32; 2], angle: f32, length: f32| {
        let shade = 0.72 + 0.56 * random.next();
        let turned = (autumn * 1.7 - 0.7 * random.next()).clamp(0.0, 1.0);
        let fallen = mix(fall[0], fall[1], random.next());
        leaves.push(Leaf {
            foot: at,
            angle: angle + 0.2 * random.signed(),
            length: length * (0.85 + 0.25 * random.next()),
            color: mix(green, fallen, turned).map(|c| c * shade),
        });
    };
    // A leaf made of leaflets in pairs along a stalk, with one at its end.
    let mut compound = |canvas: &mut Canvas,
                        leaves: &mut Vec<Leaf>,
                        from: [f32; 2],
                        angle: f32,
                        length: f32,
                        pairs: usize,
                        leaflet: f32| {
        let (sin, cos) = angle.sin_cos();
        let along = |f: f32| [from[0] + sin * length * f, from[1] + cos * length * f];
        canvas.stem(from, along(1.0), 1.4);
        for pair in 0..pairs {
            let f = 0.16 + 0.8 * pair as f32 / pairs as f32;
            for side in [-1.0, 1.0] {
                leaf(leaves, along(f), angle + side * 1.15, leaflet);
            }
        }
        leaf(leaves, along(1.0), angle, leaflet);
    };
    match shape {
        ROSE_LEAF => {
            canvas.stem([middle, 0.0], [middle, height * 0.5], 2.0);
            let leaves_at = [(0.12, -0.85, 0.46), (0.28, 0.85, 0.46), (0.50, 0.0, 0.40)];
            for (at, angle, length) in leaves_at {
                let from = [middle, height * at];
                compound(
                    &mut canvas,
                    &mut leaves,
                    from,
                    angle,
                    height * length,
                    3,
                    40.0,
                );
            }
        }
        SUMAC_LEAF => {
            compound(
                &mut canvas,
                &mut leaves,
                [middle, 2.0],
                0.0,
                height * 0.70,
                7,
                76.0,
            );
        }
        _ => {
            // The stems of the sprig: the middle one and side ones.
            let stems = [
                ([middle, 0.0], [middle, height * 0.76]),
                (
                    [middle, height * 0.14],
                    [middle - width * 0.24, height * 0.52],
                ),
                (
                    [middle, height * 0.30],
                    [middle + width * 0.24, height * 0.66],
                ),
            ];
            let (length, steps, spread) = match shape {
                WILLOW_LEAF => (88.0, 5, 0.55),
                BLUEBERRY_LEAF => (40.0, 7, 0.95),
                _ => (70.0, 4, 1.0),
            };
            for (index, &(from, to)) in stems.iter().enumerate() {
                canvas.stem(from, to, if index == 0 { 2.0 } else { 1.3 });
                let heading = (to[0] - from[0]).atan2(to[1] - from[1]);
                for step in 0..steps {
                    let f = (step as f32 + 0.6) / steps as f32;
                    let at = [
                        from[0] + (to[0] - from[0]) * f,
                        from[1] + (to[1] - from[1]) * f,
                    ];
                    // Opposite pairs on a dogwood, one after the other on the rest.
                    let sides: &[f32] = if shape == DOGWOOD_LEAF {
                        &[-1.0, 1.0]
                    } else if step % 2 == 0 {
                        &[-1.0]
                    } else {
                        &[1.0]
                    };
                    for &side in sides {
                        leaf(&mut leaves, at, heading + side * spread, length);
                    }
                }
                leaf(&mut leaves, to, heading, length);
            }
        }
    }
    for mut leaf in leaves {
        // Stays on the card: a leaf that would cross an edge is shortened.
        let (sin, cos) = leaf.angle.sin_cos();
        let room = |from: f32, way: f32, side: f32| {
            if way > 1e-3 {
                (side - 3.0 - from) / way
            } else if way < -1e-3 {
                (from - 3.0) / -way
            } else {
                f32::MAX
            }
        };
        let fits = room(leaf.foot[0], sin, width).min(room(leaf.foot[1], cos, height));
        leaf.length = leaf.length.min(fits.max(8.0));
        leaf.draw(&mut canvas, &blade.outline, &blade.veins);
    }
    canvas.maps()
}

/// A flower, or a head of flowers, as its card shows it.
fn blossom(shape: u32) -> Maps {
    let mut canvas = Canvas::new();
    let mut random = Random::new(9);
    let [width, height] = BUNCH_SIZE.map(|side| side as f32);
    let middle = [width * 0.5, height * 0.5];
    let around = |angle: f32, radius: f32| {
        [
            middle[0] + angle.sin() * radius,
            middle[1] + angle.cos() * radius,
        ]
    };
    match shape {
        CLUSTER_FLOWER => {
            // Many small flowers of four petals on stalks that leave one point.
            let mut heads = Vec::new();
            for i in 0..46 {
                let out = ((i as f32 + 0.5) / 46.0).sqrt();
                heads.push(around(i as f32 * 2.4, out * 104.0));
            }
            for &head in &heads {
                canvas.stem(middle, head, 1.2);
            }
            for head in heads {
                let turn = random.next() * 1.5;
                let shade = 0.85 + 0.25 * random.next();
                for petal in 0..4 {
                    let angle = turn + petal as f32 * std::f32::consts::FRAC_PI_2;
                    let at = [head[0] + angle.sin() * 7.0, head[1] + angle.cos() * 7.0];
                    canvas.spot(at, [5.5, 8.0], angle, [0.80, 0.80, 0.68].map(|c| c * shade));
                }
                canvas.spot(head, [3.5, 3.5], 0.0, [0.55, 0.45, 0.06]);
            }
        }
        ROSE_FLOWER => {
            // Five broad petals round a yellow middle.
            for petal in 0..5 {
                let angle = petal as f32 * std::f32::consts::TAU / 5.0;
                canvas.spot(around(angle, 62.0), [52.0, 58.0], angle, [0.72, 0.16, 0.34]);
                canvas.spot(around(angle, 46.0), [30.0, 40.0], angle, [0.80, 0.30, 0.47]);
            }
            canvas.spot(middle, [30.0, 30.0], 0.0, [0.82, 0.55, 0.20]);
            for i in 0..34 {
                let out = ((i as f32 + 0.5) / 34.0).sqrt() * 28.0;
                let at = around(i as f32 * 2.4, out);
                canvas.spot(at, [4.0, 4.0], 0.0, [0.85, 0.48, 0.02]);
            }
        }
        _ => {
            // Catkins: soft silver tails with yellow pollen, standing on a short twig.
            canvas.stem([middle[0], 0.0], [middle[0], height * 0.75], 3.0);
            let tails = [
                (0.10, -0.75_f32),
                (0.26, 0.70),
                (0.46, -0.55),
                (0.60, 0.50),
                (0.76, 0.0),
            ];
            for (at, angle) in tails {
                let from = [middle[0], height * at];
                let (sin, cos) = angle.sin_cos();
                let center = [from[0] + sin * 34.0, from[1] + cos * 34.0];
                canvas.spot(center, [15.0, 32.0], angle, [0.30, 0.33, 0.25]);
                for _ in 0..60 {
                    let (x, y) = (random.signed() * 12.0, random.signed() * 28.0);
                    let p = [center[0] + x * cos + y * sin, center[1] + y * cos - x * sin];
                    let color = if random.next() < 0.4 {
                        [0.80, 0.66, 0.08]
                    } else {
                        [0.62, 0.64, 0.56]
                    };
                    canvas.spot(p, [2.6, 2.6], 0.0, color);
                }
            }
        }
    }
    canvas.maps()
}

/// A bunch of fruits, as its card shows it.
fn berries(shape: u32) -> Maps {
    let mut canvas = Canvas::new();
    let mut random = Random::new(13);
    let [width, height] = BUNCH_SIZE.map(|side| side as f32);
    let middle = width * 0.5;
    match shape {
        RED_CONE => {
            // A dense upright cone of small hairy fruits, wide at its foot.
            canvas.stem([middle, 0.0], [middle, height * 0.5], 7.0);
            for i in 0..620 {
                let t = (i as f32 + 0.5) / 620.0;
                let half = width * 0.23 * (1.0 - t).powf(0.6) * (t * 6.0).min(1.0) + 5.0;
                let at = [
                    middle + random.signed() * half,
                    height * (0.06 + 0.88 * t) + random.signed() * 7.0,
                ];
                let shade = 0.5 + 0.9 * random.next();
                let radius = 5.0 + 4.0 * random.next();
                canvas.spot(
                    at,
                    [radius, radius],
                    0.0,
                    [0.20, 0.012, 0.012].map(|c| c * shade),
                );
            }
        }
        RED_HIPS => {
            for (x, y) in [(-52.0, 130.0), (46.0, 160.0), (4.0, 92.0)] {
                let at = [middle + x, y];
                canvas.stem([middle, 0.0], at, 2.5);
                // The dried sepals at the end of a hip.
                for angle in [-0.9f32, -0.3, 0.3, 0.9] {
                    let end = [at[0] + angle.sin() * 56.0, at[1] + angle.cos() * 56.0];
                    canvas.stem(at, end, 1.6);
                }
                canvas.spot(at, [31.0, 40.0], 0.0, [0.45, 0.018, 0.008]);
                canvas.spot(
                    [at[0] - 10.0, at[1] + 12.0],
                    [8.0, 11.0],
                    0.5,
                    [0.75, 0.16, 0.06],
                );
            }
        }
        _ => {
            let (skin, shine, stalk) = if shape == WHITE_BERRIES {
                ([0.62, 0.66, 0.60], [0.90, 0.92, 0.88], 2.5)
            } else if shape == BLUE_BERRIES {
                ([0.030, 0.052, 0.17], [0.10, 0.15, 0.34], 2.0)
            } else {
                ([0.30, 0.02, 0.02], [0.60, 0.20, 0.10], 2.0)
            };
            let mut places = Vec::new();
            for i in 0..11 {
                let out = ((i as f32 + 0.5) / 11.0).sqrt() * 82.0;
                let angle = i as f32 * 2.4;
                places.push([
                    middle + angle.sin() * out,
                    height * 0.54 + angle.cos() * out,
                ]);
            }
            for &at in &places {
                canvas.stem([middle, height * 0.08], at, stalk);
            }
            for at in places {
                let radius = 25.0 + 6.0 * random.next();
                let shade = 0.8 + 0.35 * random.next();
                canvas.spot(at, [radius, radius], 0.0, skin.map(|c| c * shade));
                let glint = [at[0] - radius * 0.3, at[1] + radius * 0.3];
                canvas.spot(glint, [radius * 0.2, radius * 0.17], 0.0, shine);
            }
        }
    }
    canvas.maps()
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Every picture of the atlas of a shrub draws something and leaves some of its card
    /// cut out.
    #[test]
    fn the_atlas_of_a_shrub_is_drawn() {
        for shape in 0..6 {
            let maps = shrub(shape, 0.5, 0.5, shape % 3, shape % 4);
            let side = ATLAS_SIDE as usize;
            let half = side / 2;
            for (left, top) in [(0, 0), (half, 0), (0, half)] {
                let covered = (top..top + half)
                    .flat_map(|y| (left..left + half).map(move |x| 4 * (y * side + x) + 3))
                    .filter(|&i| maps.color.rgba[i] >= 128)
                    .count();
                let share = covered as f32 / (half * half) as f32;
                assert!(share > 0.08 && share < 0.85, "{shape} {left} {top} {share}");
            }
        }
    }

    /// A bunch covers enough of its card to read as foliage, and leaves it cut out
    /// around.
    #[test]
    fn a_bunch_covers_part_of_its_card() {
        for shape in [0, MAPLE_LEAF] {
            let maps = bunch(shape, 0.5, 0.0);
            let texels = maps.color.rgba.as_chunks::<4>().0;
            let covered = texels.iter().filter(|texel| texel[3] >= 128).count();
            let share = covered as f32 / texels.len() as f32;
            assert!(share > 0.3 && share < 0.8, "{share}");
        }
    }
}
