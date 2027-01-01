//! What broadleaves and shrubs grow with: stems that follow a course and stay within an
//! outline, their tubes, and the cards that they carry.

use super::{
    model::{any_perpendicular, thinned, tube, Part, Vertex},
    texture::Random,
};
use glam::{Vec2, Vec3};
use std::f32::consts::{FRAC_PI_2, PI};

/// The turn from one branch to the next one along its parent when they alternate.
pub(super) const GOLDEN_ANGLE: f32 = 2.399_963;

/// A trunk, limb, branch or twig: a line and the radius at each of its points.
pub(super) struct Stem {
    pub(super) points: Vec<Vec3>,
    pub(super) radii: Vec<f32>,
}

impl Stem {
    /// Where the fraction `f` of the stem is, the way it goes there and its radius.
    pub(super) fn at(&self, f: f32) -> (Vec3, Vec3, f32) {
        let position = f.clamp(0.0, 1.0) * (self.points.len() - 1) as f32;
        let i = (position as usize).min(self.points.len() - 2);
        let t = position - i as f32;
        (
            self.points[i].lerp(self.points[i + 1], t),
            (self.points[i + 1] - self.points[i]).normalize_or(Vec3::Y),
            self.radii[i] + (self.radii[i + 1] - self.radii[i]) * t,
        )
    }
}

/// A card from `base` along `axis`, `length` long and `width` times that across.
pub(super) struct Bunch {
    pub(super) base: Vec3,
    pub(super) axis: Vec3,
    pub(super) across: Vec3,
    pub(super) length: f32,
    pub(super) width: f32,
}

/// The outline of the crown: two halves of ellipses that meet where it is widest.
pub(super) struct Crown {
    pub(super) foot: f32,
    pub(super) widest: f32,
    pub(super) top: f32,
    pub(super) radius: f32,
    /// How far the top of the tree leans, along the ground.
    pub(super) lean: Vec3,
    pub(super) height: f32,
}

impl Crown {
    /// Where the middle of the crown is at the height `y`.
    pub(super) fn axis(&self, y: f32) -> Vec3 {
        let t = y / self.height;
        self.lean * t * t + Vec3::Y * y
    }

    pub(super) fn radius_at(&self, y: f32) -> f32 {
        let half = |reach: f32, span: f32| (1.0 - (reach / span.max(0.01)).powi(2)).max(0.0).sqrt();
        if y > self.widest {
            self.radius * half(y - self.widest, self.top - self.widest)
        } else {
            self.radius * (0.4 + 0.6 * half(self.widest - y, self.widest - self.foot))
        }
    }

    pub(super) fn holds(&self, point: Vec3) -> bool {
        let out = point - self.axis(point.y);
        point.y <= self.top
            && point.y >= self.foot * 0.6
            && out.x.hypot(out.z) <= self.radius_at(point.y)
    }

    /// How deep a point is in the crown: 0 at its heart, 1 on its outline or beyond.
    pub(super) fn depth(&self, point: Vec3) -> f32 {
        let out = point - self.axis(point.y);
        let across = out.x.hypot(out.z) / self.radius.max(0.01);
        let span = if point.y > self.widest {
            self.top - self.widest
        } else {
            self.widest - self.foot
        };
        across.hypot((point.y - self.widest) / span.max(0.01))
    }

    /// The direction out of the crown at a point.
    pub(super) fn outward(&self, point: Vec3) -> Vec3 {
        (point - self.axis(self.widest.min(point.y))).normalize_or(Vec3::Y)
    }
}

/// The course of a stem of length 1 from its foot: it starts along `direction`, is pulled
/// up (or down, `rise` below zero) as it grows, and wanders by `gnarl`.
pub(super) fn course(
    random: &mut Random,
    direction: Vec3,
    steps: usize,
    rise: f32,
    gnarl: f32,
) -> Vec<Vec3> {
    let mut direction = direction.normalize_or(Vec3::Y);
    let mut position = Vec3::ZERO;
    let mut points = vec![position];
    for _ in 0..steps {
        let wander = Vec3::new(random.signed(), random.signed(), random.signed());
        direction = (direction + (Vec3::Y * rise + wander * gnarl * 0.9) / steps as f32)
            .normalize_or(direction);
        position += direction / steps as f32;
        points.push(position);
    }
    points
}

/// The longest that a course from `start` may be for its tip to stay in the crown,
/// `longest` at most.
pub(super) fn reach(crown: &Crown, start: Vec3, course: &[Vec3], longest: f32) -> f32 {
    let tip = course[course.len() - 1];
    let (mut low, mut high) = (0.0, longest);
    if crown.holds(start + tip * high) {
        return high;
    }
    for _ in 0..14 {
        let middle = (low + high) * 0.5;
        // A limb that leaves from under the crown first has to come into it.
        let point = start + tip * middle;
        if crown.holds(point) || point.y < crown.foot {
            low = middle;
        } else {
            high = middle;
        }
    }
    low
}

/// A stem along a course, from `start`, `length` long, thinning from `radius`.
pub(super) fn stem(
    start: Vec3,
    course: &[Vec3],
    length: f32,
    radius: f32,
    tip_radius: f32,
) -> Stem {
    let steps = (course.len() - 1) as f32;
    Stem {
        points: course.iter().map(|&point| start + point * length).collect(),
        radii: (0..course.len())
            .map(|i| radius + (tip_radius.min(radius) - radius) * (i as f32 / steps))
            .collect(),
    }
}

/// The direction of a child that leaves a parent going `along` at `angle`, turned `turn`
/// round it.
pub(super) fn leaving(along: Vec3, angle: f32, turn: f32) -> Vec3 {
    let side = any_perpendicular(along);
    let other = along.cross(side);
    let out = side * turn.cos() + other * turn.sin();
    along * angle.cos() + out * angle.sin()
}

/// The turn round its parent and the place along it, 0 to 1, of the child `index` of
/// `count`: in opposite pairs that cross, or one after the other in a spiral.
pub(super) fn arrangement(opposite: bool, index: u32, count: u32) -> (f32, f32) {
    if opposite {
        let pairs = count.div_ceil(2);
        let pair = index / 2;
        let turn = pair as f32 * FRAC_PI_2 + (index % 2) as f32 * PI;
        (turn, (pair as f32 + 0.5) / pairs as f32)
    } else {
        (
            index as f32 * GOLDEN_ANGLE,
            (index as f32 + 0.5) / count as f32,
        )
    }
}

pub(super) fn tubes(part: &mut Part, stems: &[Stem], sides: usize, stride: usize, crown: &Crown) {
    if sides == 0 {
        return;
    }
    for stem in stems {
        let points = thinned(&stem.points, stride);
        let shade: Vec<f32> = points
            .iter()
            .map(|&point| occlusion(crown, point))
            .collect();
        let last = (shade.len() - 1) as f32;
        tube(part, &points, &thinned(&stem.radii, stride), sides, |f| {
            shade[(f * last).round() as usize]
        });
    }
}

/// How much light reaches a point of the crown.
pub(super) fn occlusion(crown: &Crown, point: Vec3) -> f32 {
    // Under the crown, the wood is in the open.
    let under = ((crown.foot - point.y) / (0.15 * crown.height)).clamp(0.0, 1.0);
    let inside = 0.45 + 0.55 * ((crown.depth(point) - 0.2) / 0.75).clamp(0.0, 1.0);
    inside + (1.0 - inside) * under
}

/// A bunch of leaves, flowers or fruits as one card, which shows the part of the
/// picture from `low` to `high`. Its normal follows the outline of the crown, not the
/// flat card, so that the foliage is lit as a mass.
pub(super) fn card(
    part: &mut Part,
    bunch: &Bunch,
    growth: f32,
    crown: &Crown,
    [low, high]: [Vec2; 2],
) {
    let length = bunch.length * growth;
    let along = bunch.axis * length;
    let mut across = bunch.across * length * bunch.width * 0.5;
    let middle = bunch.base + along * 0.5;
    let mass = crown.outward(middle) * 0.8 + Vec3::Y * 0.4;
    // The front of the card is on the side of its normal: the renderer of the models
    // turns the normal round on the back, which would leave a card wound the other way
    // dark from outside.
    let mut face = bunch.across.cross(bunch.axis).normalize_or(Vec3::Y);
    if face.dot(mass) < 0.0 {
        face = -face;
        across = -across;
    }
    let normal = (mass + face * 0.3).normalize_or(Vec3::Y);
    let shade = occlusion(crown, middle);
    let corners = [
        (bunch.base - across, Vec2::new(low.x, low.y)),
        (bunch.base + across, Vec2::new(high.x, low.y)),
        (bunch.base + along + across, Vec2::new(high.x, high.y)),
        (bunch.base + along - across, Vec2::new(low.x, high.y)),
    ];
    let ids = corners.map(|(position, uv)| {
        part.vertex(Vertex {
            position,
            normal,
            uv,
            occlusion: shade,
        })
    });
    part.indices
        .extend([ids[0], ids[1], ids[2], ids[0], ids[2], ids[3]]);
}
