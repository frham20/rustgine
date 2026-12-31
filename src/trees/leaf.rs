//! The picture of a bunch of leaves: a sprig with its stems and leaves, drawn on the card
//! that a broadleaf tree puts along its twigs. Row 0 is the foot of the sprig.

use super::{
    params::MAPLE_LEAF,
    texture::{
        distance_to_segment, normal_map, srgb_byte, unit_byte, Maps, Random, Texture, BUNCH_SIZE,
    },
};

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
    let green = mix([0.035, 0.085, 0.018], [0.17, 0.27, 0.035], tone);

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

#[cfg(test)]
mod tests {
    use super::*;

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
