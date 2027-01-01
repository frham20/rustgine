//! What is solid in the world beside the ground: the trunks, the crowns and the rocks of
//! the forest, and the shapes that stand for the body of a vehicle. Whether the two meet, where and
//! how deep. No Direct3D.

use crate::models::{
    rock::Rock,
    solid::{Collision, Found, Mode, Shape},
    tree::{Crown, Trunk, SLICES},
};
use glam::{Mat4, Quat, Vec2, Vec3};
use std::{f32::consts::TAU, sync::Arc};

/// The places over a part that a crown is tried against are at most this far apart, and
/// those over a box that a rock is.
const SPACING_M: f32 = 1.0;
const ROCK_SPACING_M: f32 = 0.5;
/// The steps by which the way out of a rock is looked for, and the distance over which
/// the slope of its top is measured.
const STEP_OUT_M: f32 = 0.05;
const SLOPE_M: f32 = 0.5;
/// An aircraft is struck by a rock that a part of it is this far under the top of.
const ROCK_DEPTH_M: f32 = 0.3;
/// The halvings that find the place of a capsule that is the deepest in a box.
const SEARCH: usize = 24;
/// A face whose normal is closer than this cosine to the axis of a capsule is not one of
/// its sides: a trunk pushes a vehicle aside, not up or down.
const ALONG: f32 = 0.7;

/// A segment with a radius around it.
#[derive(Clone, Copy, Debug)]
pub struct Capsule {
    pub from: Vec3,
    pub to: Vec3,
    pub radius: f32,
}

/// A piece of the body of a vehicle, in its space.
#[derive(Clone, Copy)]
pub enum Part {
    /// A segment with a radius around it: a boom, a skid.
    Rod { from: Vec3, to: Vec3, radius: f32 },
    /// A box along the axes of the body: a cabin, a wing.
    Box(Cuboid),
    /// A flat round: what a rotor or a propeller sweeps.
    Disc {
        center: Vec3,
        normal: Vec3,
        radius: f32,
    },
}

/// The parts that the shapes set by hand on the model of a vehicle give its body, which
/// `fit` takes the space of the model to: a box is the one along the axes of the body
/// that holds it, a capsule a rod. `None` without any, for the vehicle to keep its own.
pub fn body_parts(collision: &Collision, fit: Mat4) -> Option<Vec<Part>> {
    if collision.mode != Mode::Manual {
        return None;
    }
    let grows = fit.x_axis.truncate().length();
    let parts: Vec<Part> = (collision.shapes.iter())
        .filter_map(|shape| match shape.within_limits() {
            Shape::Capsule {
                at,
                bottom,
                top,
                radius,
            } => {
                let end = |height| fit.transform_point3(Vec3::new(at.x, height, at.y));
                Some(Part::Rod {
                    from: end(bottom),
                    to: end(top),
                    radius: radius * grows,
                })
            }
            Shape::Box {
                center,
                size,
                turn_deg,
            } => {
                let turn = Quat::from_rotation_y(turn_deg.to_radians());
                let (mut low, mut high) = (Vec3::MAX, Vec3::MIN);
                for bits in 0..8 {
                    let side = |axis: usize| if bits >> axis & 1 == 0 { -0.5 } else { 0.5 };
                    let corner = size * Vec3::new(side(0), side(1), side(2));
                    let at = fit.transform_point3(center + turn * corner);
                    (low, high) = (low.min(at), high.max(at));
                }
                Some(Part::Box(Cuboid {
                    center: 0.5 * (low + high),
                    half: 0.5 * (high - low),
                }))
            }
            // The mesh of a vehicle is no rock.
            Shape::Relief { .. } => None,
        })
        .collect();
    (!parts.is_empty()).then_some(parts)
}

/// A box in the space of a body.
#[derive(Clone, Copy)]
pub struct Cuboid {
    pub center: Vec3,
    /// Half of its size along each axis.
    pub half: Vec3,
}

/// Where a capsule meets a box, in the world.
#[derive(Clone, Copy, Debug)]
pub struct Contact {
    /// On the surface of the box.
    pub at: Vec3,
    /// The way that takes the box out of the capsule.
    pub normal: Vec3,
    pub depth: f32,
}

/// The distance from a point to the surface of a box centered on the origin, negative
/// inside.
fn distance_to(half: Vec3, point: Vec3) -> f32 {
    let out = point.abs() - half;
    out.max(Vec3::ZERO).length() + out.max_element().min(0.0)
}

/// The parameter, from 0 to 1, where a convex `distance` along a segment is the lowest.
fn lowest(distance: impl Fn(f32) -> f32) -> f32 {
    let (mut low, mut high) = (0.0_f32, 1.0_f32);
    for _ in 0..SEARCH {
        let third = (high - low) / 3.0;
        let (a, b) = (low + third, high - third);
        if distance(a) < distance(b) {
            high = b;
        } else {
            low = a;
        }
    }
    0.5 * (low + high)
}

impl Part {
    /// The box along the axes of the body that holds it.
    pub fn bounds(&self) -> Cuboid {
        match *self {
            Self::Box(cuboid) => cuboid,
            Self::Rod { from, to, radius } => Cuboid {
                center: 0.5 * (from + to),
                half: 0.5 * (to - from).abs() + Vec3::splat(radius),
            },
            Self::Disc {
                center,
                normal,
                radius,
            } => Cuboid {
                center,
                half: radius * (Vec3::ONE - normal.abs()).max(Vec3::ZERO),
            },
        }
    }

    /// Whether it, of a body at `position` turned by `rotation`, meets `capsule`.
    pub fn strikes(&self, position: Vec3, rotation: Quat, capsule: &Capsule) -> bool {
        let inverse = rotation.inverse();
        let from = inverse * (capsule.from - position);
        let along = inverse * (capsule.to - position) - from;
        // The distance to a segment and to a disc is convex, as that to a box.
        let reaches = |distance: &dyn Fn(Vec3) -> f32, within: f32| {
            distance(from + along * lowest(|t| distance(from + along * t))) < within
        };
        match *self {
            Self::Rod {
                from: a,
                to: b,
                radius,
            } => {
                let rod = b - a;
                let to_rod = |point: Vec3| {
                    let t = (point - a).dot(rod) / rod.length_squared().max(1e-8);
                    point.distance(a + rod * t.clamp(0.0, 1.0))
                };
                reaches(&to_rod, radius + capsule.radius)
            }
            Self::Box(ref cuboid) => meet(position, rotation, cuboid, capsule).is_some(),
            Self::Disc {
                center,
                normal,
                radius,
            } => {
                let to_disc = |point: Vec3| {
                    let from_center = point - center;
                    let off = from_center.dot(normal);
                    let out = (from_center - normal * off).length() - radius;
                    Vec2::new(off, out.max(0.0)).length()
                };
                reaches(&to_disc, capsule.radius)
            }
        }
    }

    /// Tells `each` places over it, and how far around each it reaches.
    fn sample(&self, each: &mut impl FnMut(Vec3, f32)) {
        let steps = |length: f32| (length / SPACING_M).ceil().max(1.0) as usize;
        match *self {
            Self::Rod { from, to, radius } => {
                let count = steps(from.distance(to));
                for i in 0..=count {
                    each(from.lerp(to, i as f32 / count as f32), radius);
                }
            }
            Self::Box(ref cuboid) => cuboid.sample(SPACING_M, &mut |at| each(at, 0.0)),
            Self::Disc {
                center,
                normal,
                radius,
            } => {
                let (right, up) = normal.any_orthonormal_pair();
                each(center, 0.0);
                for (part, count) in [(1.0 / 3.0, 12), (2.0 / 3.0, 24), (1.0, 36)] {
                    for i in 0..count {
                        let (sin, cos) = (TAU * i as f32 / count as f32).sin_cos();
                        each(center + (right * cos + up * sin) * (radius * part), 0.0);
                    }
                }
            }
        }
    }

    /// How far from the origin of the body it goes.
    fn extent(&self) -> f32 {
        match *self {
            Self::Rod { from, to, radius } => from.length().max(to.length()) + radius,
            Self::Box(ref cuboid) => cuboid.reach(),
            Self::Disc { center, radius, .. } => center.length() + radius,
        }
    }
}

impl Cuboid {
    /// How far from the origin of the body it goes.
    fn reach(&self) -> f32 {
        (self.center.abs() + self.half).length()
    }

    /// Tells `each` places over it, at most `spacing` apart.
    fn sample(&self, spacing: f32, each: &mut impl FnMut(Vec3)) {
        let half = self.half;
        let count = half
            .to_array()
            .map(|half| (2.0 * half / spacing).ceil().max(1.0) as usize);
        let place =
            |i: usize, axis: usize| half[axis] * (2.0 * i as f32 / count[axis] as f32 - 1.0);
        for x in 0..=count[0] {
            for y in 0..=count[1] {
                for z in 0..=count[2] {
                    each(self.center + Vec3::new(place(x, 0), place(y, 1), place(z, 2)));
                }
            }
        }
    }
}

/// A rock of the forest.
#[derive(Clone, Debug)]
pub struct Boulder {
    /// The origin of the copy.
    pub origin: Vec3,
    /// The sine and the cosine of its turn about the vertical.
    turn: (f32, f32),
    scale: f32,
    /// That of its model.
    rock: Arc<Rock>,
}

impl Boulder {
    /// How far it goes from the vertical through its origin.
    pub fn radius(&self) -> f32 {
        self.rock.radius * self.scale
    }

    /// The height of its highest point.
    fn highest(&self) -> f32 {
        self.origin.y + self.rock.highest * self.scale
    }

    /// The height of its top over a place of the map plane, if it is there.
    pub fn top(&self, at: Vec2) -> Option<f32> {
        let from = at - Vec2::new(self.origin.x, self.origin.z);
        if from.length_squared() > self.radius() * self.radius() {
            return None;
        }
        let (sin, cos) = self.turn;
        let local = Vec2::new(cos * from.x - sin * from.y, sin * from.x + cos * from.y);
        let top = self.rock.top(local / self.scale)?;
        Some(self.origin.y + top * self.scale)
    }

    /// How far `point` is under its top.
    fn under_top(&self, point: Vec3) -> f32 {
        self.top(Vec2::new(point.x, point.z))
            .map_or(f32::MIN, |top| top - point.y)
    }

    /// For a point inside it, the way out along the map plane, down the slope of the top
    /// or else away from the middle: its direction and how far.
    fn way_out(&self, point: Vec3) -> (Vec3, f32) {
        let height = |x: f32, z: f32| {
            let at = Vec2::new(point.x + x, point.z + z);
            self.top(at).unwrap_or(self.origin.y)
        };
        let half = 0.5 * SLOPE_M;
        let down = Vec3::new(
            height(-half, 0.0) - height(half, 0.0),
            0.0,
            height(0.0, -half) - height(0.0, half),
        );
        let away = (point - self.origin) * Vec3::new(1.0, 0.0, 1.0);
        let way = (down.try_normalize())
            .filter(|_| down.length() > 0.1)
            .or_else(|| away.try_normalize())
            .unwrap_or(Vec3::X);
        let steps = (2.0 * self.radius() / STEP_OUT_M) as usize;
        let depth = (1..=steps)
            .map(|step| step as f32 * STEP_OUT_M)
            .find(|&far| self.under_top(point + way * far) <= 0.0);
        (way, depth.unwrap_or(STEP_OUT_M))
    }

    /// Where the box `part` of a body at `position`, turned by `rotation`, is the deepest
    /// in it, where it stands higher than `climbed`: lower, it is ground. The contact is
    /// level with the middle of the body, so that the push turns it without rolling it
    /// over.
    pub fn meet(
        &self,
        position: Vec3,
        rotation: Quat,
        part: &Cuboid,
        climbed: f32,
    ) -> Option<Contact> {
        let flat = |at: Vec3| Vec2::new(at.x, at.z);
        if flat(position).distance(flat(self.origin)) > self.radius() + part.reach() {
            return None;
        }
        let mut deepest: Option<(Vec3, f32)> = None;
        part.sample(ROCK_SPACING_M, &mut |at| {
            let at = position + rotation * at;
            let under = self.under_top(at);
            if under > 0.0
                && under + at.y > climbed
                && deepest.is_none_or(|(_, other)| under > other)
            {
                deepest = Some((at, under));
            }
        });
        let (at, _) = deepest?;
        let (normal, depth) = self.way_out(at);
        let at = Vec3::new(at.x, position.y, at.z);
        Some(Contact { at, normal, depth })
    }
}

/// The rock of a copy of the forest, whose origin is at `origin` and that is `scale` times
/// the size of its model.
pub fn forest_boulder(rock: Arc<Rock>, origin: Vec3, scale: f32) -> Boulder {
    Boulder {
        origin,
        turn: forest_turn(Vec2::new(origin.x, origin.z)).sin_cos(),
        scale,
        rock,
    }
}

/// The height of the ground at a place where it is `ground`, with the rocks on it that
/// stand no higher than `climbed`.
pub fn ground_with(rocks: &[Boulder], at: Vec2, ground: f32, climbed: f32) -> f32 {
    (rocks.iter())
        .filter_map(|rock| rock.top(at))
        .filter(|&top| top <= climbed)
        .fold(ground, f32::max)
}

/// The foliage of a copy: around an upright axis, a radius for each slice of its height.
#[derive(Clone, Copy, Debug)]
pub struct Canopy {
    /// The foot of the axis.
    pub base: Vec3,
    /// The height of a slice.
    pub step: f32,
    pub radii: [f32; SLICES],
}

impl Canopy {
    pub fn top(&self) -> f32 {
        self.base.y + self.step * SLICES as f32
    }

    fn widest(&self) -> f32 {
        self.radii.into_iter().fold(0.0, f32::max)
    }

    /// Whether a ball of `radius` around `point` is in it.
    fn holds(&self, point: Vec3, radius: f32) -> bool {
        let slice = (point.y - self.base.y) / self.step;
        if !(0.0..SLICES as f32).contains(&slice) {
            return false;
        }
        let around = self.radii[slice as usize];
        around > 0.0
            && Vec2::new(point.x - self.base.x, point.z - self.base.z).length() < around + radius
    }
}

/// The solid things around a body.
#[derive(Default)]
pub struct Obstacles {
    pub trunks: Vec<Capsule>,
    pub canopies: Vec<Canopy>,
    /// The rocks are met as ground, and by their sides.
    pub rocks: Vec<Boulder>,
}

impl Obstacles {
    /// The height of the highest of them.
    pub fn top(&self) -> f32 {
        let trunks = self.trunks.iter().map(|trunk| trunk.to.y);
        trunks
            .chain(self.canopies.iter().map(Canopy::top))
            .chain(self.rocks.iter().map(Boulder::highest))
            .fold(f32::MIN, f32::max)
    }

    /// Adds the shapes of what is near `at` to `lines`, the nearest first and as many as
    /// the view can draw; the crowns only with `crowns`.
    pub fn outline(&self, at: Vec3, crowns: bool, lines: &mut Vec<[Vec3; 2]>) {
        const NEAR_M: f32 = 25.0;
        const MOST_LINES: usize = 7_000;
        let away = |tree: Vec3| Vec2::new(tree.x - at.x, tree.z - at.z).length();
        enum Shape<'a> {
            Trunk(&'a Capsule),
            Crown(&'a Canopy),
            Rock(&'a Boulder),
        }
        let trunks = self.trunks.iter().map(|t| (away(t.from), Shape::Trunk(t)));
        let canopies =
            (self.canopies.iter().filter(|_| crowns)).map(|c| (away(c.base), Shape::Crown(c)));
        let rocks = (self.rocks.iter()).map(|r| {
            // A large rock is near long before its middle is.
            (away(r.origin) - r.radius(), Shape::Rock(r))
        });
        let mut near: Vec<_> = (trunks.chain(canopies).chain(rocks))
            .filter(|&(distance, _)| distance < NEAR_M)
            .collect();
        near.sort_by(|a, b| a.0.total_cmp(&b.0));
        for (_, shape) in near {
            if lines.len() >= MOST_LINES {
                break;
            }
            match shape {
                Shape::Trunk(trunk) => outline_trunk(trunk, lines),
                Shape::Crown(canopy) => outline_canopy(canopy, lines),
                Shape::Rock(rock) => outline_boulder(rock, lines),
            }
        }
    }

    /// The first of `parts`, of a body at `position` turned by `rotation`, that is in a
    /// trunk, or else in a crown or a rock.
    pub fn struck<'a>(
        &self,
        position: Vec3,
        rotation: Quat,
        parts: &'a [Part],
    ) -> Option<&'a Part> {
        let extent = parts.iter().map(Part::extent).fold(0.0, f32::max);
        let flat = |at: Vec3| Vec2::new(at.x, at.z);
        for trunk in &self.trunks {
            let lean = flat(trunk.to).distance(flat(trunk.from));
            if flat(position).distance(flat(trunk.from)) > extent + trunk.radius + lean
                || position.y - extent > trunk.to.y + trunk.radius
            {
                continue;
            }
            let hit = parts
                .iter()
                .find(|part| part.strikes(position, rotation, trunk));
            if hit.is_some() {
                return hit;
            }
        }
        for canopy in &self.canopies {
            if flat(position).distance(flat(canopy.base)) > extent + canopy.widest()
                || position.y - extent > canopy.top()
            {
                continue;
            }
            let hit = parts.iter().find(|part| {
                let mut inside = false;
                part.sample(&mut |at, radius| {
                    inside |= canopy.holds(position + rotation * at, radius);
                });
                inside
            });
            if hit.is_some() {
                return hit;
            }
        }
        for rock in &self.rocks {
            if flat(position).distance(flat(rock.origin)) > extent + rock.radius()
                || position.y - extent > rock.highest()
            {
                continue;
            }
            let hit = parts.iter().find(|part| {
                let mut inside = false;
                part.sample(&mut |at, _| {
                    inside |= rock.under_top(position + rotation * at) > ROCK_DEPTH_M;
                });
                inside
            });
            if hit.is_some() {
                return hit;
            }
        }
        None
    }
}

/// Where the box `part` of a body at `position`, turned by `rotation`, meets `capsule`.
pub fn meet(position: Vec3, rotation: Quat, part: &Cuboid, capsule: &Capsule) -> Option<Contact> {
    let inverse = rotation.inverse();
    let local = |at: Vec3| inverse * (at - position) - part.center;
    let (from, to) = (local(capsule.from), local(capsule.to));
    let along = to - from;
    let half = part.half;
    // The distance to a box is convex, so that along a segment it has one lowest place.
    let mut point = from + along * lowest(|t| distance_to(half, from + along * t));
    let mut distance = distance_to(half, point);
    if distance >= capsule.radius {
        return None;
    }
    // Where many places are as deep, the one level with the middle of the box, so that the
    // push has the height of what is hit.
    let level =
        from + along * (-from.dot(along) / along.length_squared().max(1e-8)).clamp(0.0, 1.0);
    if distance_to(half, level) <= distance + 0.01 {
        point = level;
        distance = distance_to(half, point);
    }
    let axis = along.normalize_or_zero();
    let across = |way: Vec3| (way - axis * way.dot(axis)).try_normalize();
    // `toward` is the way from the box to the capsule.
    let (surface, toward, depth) = if distance > 1e-4 {
        let surface = point.clamp(-half, half);
        let toward = (point - surface).normalize();
        (
            surface,
            across(toward).unwrap_or(toward),
            capsule.radius - distance,
        )
    } else {
        // The axis is inside: out by the nearest side.
        let (side, deep) = (0..3)
            .filter(|&i| axis[i].abs() < ALONG)
            .map(|i| (i, half[i] - point[i].abs()))
            .min_by(|a, b| a.1.total_cmp(&b.1))?;
        let mut toward = Vec3::ZERO;
        toward[side] = 1.0_f32.copysign(point[side]);
        let mut surface = point;
        surface[side] = half[side] * toward[side];
        (
            surface,
            across(toward).unwrap_or(toward),
            capsule.radius + deep,
        )
    };
    Some(Contact {
        at: position + rotation * (part.center + surface),
        normal: -(rotation * toward),
        depth,
    })
}

/// The turn about the vertical of the copy that the forest has at `foot` on the map plane,
/// in radians. Shared with `scatteredPlacement` of model.hlsl.
fn forest_turn(foot: Vec2) -> f32 {
    let hash =
        foot.x.to_bits().wrapping_mul(0x9e37_79b1) ^ foot.y.to_bits().wrapping_mul(0x85eb_ca6b);
    let hash = (hash ^ (hash >> 16)).wrapping_mul(0x7feb_352d);
    (hash >> 8) as f32 / 16_777_216.0 * TAU
}

/// The trunk of a copy of the forest, whose origin is at `origin` and that is `scale`
/// times the size of its model.
pub fn forest_trunk(trunk: Trunk, origin: Vec3, scale: f32) -> Capsule {
    let (sin, cos) = forest_turn(Vec2::new(origin.x, origin.z)).sin_cos();
    let turned = |at: Vec2| Vec3::new(cos * at.x + sin * at.y, 0.0, cos * at.y - sin * at.x);
    let foot = origin + turned(trunk.foot * scale);
    let axis = turned(trunk.lean) + Vec3::Y;
    Capsule {
        from: foot + axis * (trunk.base * scale),
        to: foot + axis * (trunk.height * scale),
        radius: trunk.radius * scale,
    }
}

/// The crown of such a copy.
pub fn forest_canopy(crown: Crown, origin: Vec3, scale: f32) -> Canopy {
    Canopy {
        base: origin,
        step: crown.height * scale / SLICES as f32,
        radii: crown.radii.map(|radius| radius * scale),
    }
}

/// Adds the edges of the box `part` of a body to `lines`.
pub fn outline_box(position: Vec3, rotation: Quat, part: &Cuboid, lines: &mut Vec<[Vec3; 2]>) {
    // Bit `axis` of a corner says on which side of the box it is.
    let corner = |bits: usize| {
        let side = |axis: usize| if bits >> axis & 1 == 0 { -1.0 } else { 1.0 };
        position + rotation * (part.center + part.half * Vec3::new(side(0), side(1), side(2)))
    };
    for axis in 0..3 {
        for bits in (0..8).filter(|bits| bits >> axis & 1 == 0) {
            lines.push([corner(bits), corner(bits | 1 << axis)]);
        }
    }
}

/// Adds to `lines` what is solid of a model as `collision` has it, in the space of the
/// model: a copy that is neither turned nor scaled.
pub fn outline_model(found: &Found, collision: &Collision, lines: &mut Vec<[Vec3; 2]>) {
    let solids = found.solids(collision);
    for trunk in &solids.trunks {
        let axis = Vec3::new(trunk.lean.x, 1.0, trunk.lean.y);
        let foot = Vec3::new(trunk.foot.x, 0.0, trunk.foot.y);
        let [low, high] = [trunk.base, trunk.height].map(|height| foot + axis * height);
        for at in [low, low.lerp(high, 0.5), high] {
            outline_ring(at, [Vec3::X, Vec3::Z], trunk.radius, 16, lines);
        }
        for side in [Vec3::X, Vec3::Z, Vec3::NEG_X, Vec3::NEG_Z] {
            lines.push([low + side * trunk.radius, high + side * trunk.radius]);
        }
    }
    if let Some(crown) = solids.crown {
        let canopy = Canopy {
            base: Vec3::ZERO,
            step: crown.height / SLICES as f32,
            radii: crown.radii,
        };
        outline_canopy(&canopy, lines);
    }
    // A box is shown by its edges, the other rocks by a net over them.
    let boxes = (collision.shapes.iter()).filter(|_| collision.mode == Mode::Manual);
    let mut rocks = solids.rocks.into_iter();
    for &shape in boxes {
        match shape.within_limits() {
            Shape::Capsule { .. } => {}
            Shape::Box {
                center,
                size,
                turn_deg,
            } => {
                let cuboid = Cuboid {
                    center: Vec3::ZERO,
                    half: size * 0.5,
                };
                let turn = Quat::from_rotation_y(turn_deg.to_radians());
                outline_box(center, turn, &cuboid, lines);
                rocks.next();
            }
            Shape::Relief { .. } => {
                if let Some(rock) = rocks.next() {
                    outline_boulder(&unturned(rock), lines);
                }
            }
        }
    }
    for rock in rocks {
        outline_boulder(&unturned(rock), lines);
    }
}

/// A rock as its model has it.
fn unturned(rock: Arc<Rock>) -> Boulder {
    Boulder {
        origin: Vec3::ZERO,
        turn: (0.0, 1.0),
        scale: 1.0,
        rock,
    }
}

/// Adds a ring of `sides` and of `radius` around `middle`, in the plane of the two ways,
/// to `lines`.
fn outline_ring(
    middle: Vec3,
    [right, up]: [Vec3; 2],
    radius: f32,
    sides: usize,
    lines: &mut Vec<[Vec3; 2]>,
) {
    let around = |i: usize| {
        let (sin, cos) = (TAU * i as f32 / sides as f32).sin_cos();
        middle + (right * cos + up * sin) * radius
    };
    lines.extend((0..sides).map(|i| [around(i), around(i + 1)]));
}

/// Adds the foot of the capsule of a trunk to `lines`, as high as a Jeep reaches: rings a
/// little outside it, so that the bark does not hide them.
pub fn outline_trunk(capsule: &Capsule, lines: &mut Vec<[Vec3; 2]>) {
    const HEIGHTS: [f32; 3] = [0.3, 1.2, 2.4];
    let axis = capsule.to - capsule.from;
    let on_axis = |above: f32| capsule.from + axis * (above / axis.y.max(1e-3));
    let radius = capsule.radius + 0.04;
    for height in HEIGHTS {
        outline_ring(on_axis(height), [Vec3::X, Vec3::Z], radius, 8, lines);
    }
    for side in [Vec3::X, Vec3::Z, Vec3::NEG_X, Vec3::NEG_Z] {
        let [low, high] = [0.0, HEIGHTS[2]].map(|height| on_axis(height) + side * radius);
        lines.push([low, high]);
    }
}

/// Adds the shape of a crown to `lines`: a ring for every other slice, and four profiles.
pub fn outline_canopy(canopy: &Canopy, lines: &mut Vec<[Vec3; 2]>) {
    let middle = |i: usize| canopy.base + Vec3::Y * (canopy.step * (i as f32 + 0.5));
    for (i, &radius) in canopy.radii.iter().enumerate().step_by(2) {
        outline_ring(middle(i), [Vec3::X, Vec3::Z], radius, 12, lines);
    }
    for side in [Vec3::X, Vec3::Z, Vec3::NEG_X, Vec3::NEG_Z] {
        for i in 1..SLICES {
            let at = |i: usize| middle(i) + side * canopy.radii[i];
            lines.push([at(i - 1), at(i)]);
        }
    }
}

/// Adds the top of a rock to `lines`, as a net a little over it, so that the rock does
/// not hide it.
pub fn outline_boulder(rock: &Boulder, lines: &mut Vec<[Vec3; 2]>) {
    const STRANDS: usize = 6;
    const PLACES: usize = 16;
    const OVER_M: f32 = 0.08;
    let radius = rock.radius();
    let flat = Vec2::new(rock.origin.x, rock.origin.z);
    let across = |i: usize, count: usize| radius * (2.0 * i as f32 / count as f32 - 1.0);
    for strand in 1..STRANDS {
        for along_x in [true, false] {
            let place = |i: usize| {
                let (a, b) = (across(i, PLACES), across(strand, STRANDS));
                let at = flat
                    + if along_x {
                        Vec2::new(a, b)
                    } else {
                        Vec2::new(b, a)
                    };
                rock.top(at).map(|top| Vec3::new(at.x, top + OVER_M, at.y))
            };
            lines.extend((0..PLACES).filter_map(|i| Some([place(i)?, place(i + 1)?])));
        }
    }
}

/// Adds the edges of the parts of a body to `lines`.
pub fn outline_parts(position: Vec3, rotation: Quat, parts: &[Part], lines: &mut Vec<[Vec3; 2]>) {
    let placed = |at: Vec3| position + rotation * at;
    for part in parts {
        match *part {
            Part::Box(ref cuboid) => outline_box(position, rotation, cuboid, lines),
            Part::Rod { from, to, radius } => {
                let axis = (to - from).try_normalize().unwrap_or(Vec3::Y);
                let (right, up) = axis.any_orthonormal_pair();
                let ring = [rotation * right, rotation * up];
                outline_ring(placed(from), ring, radius, 8, lines);
                outline_ring(placed(to), ring, radius, 8, lines);
                for side in [right, up, -right, -up] {
                    lines.push([placed(from + side * radius), placed(to + side * radius)]);
                }
            }
            Part::Disc {
                center,
                normal,
                radius,
            } => {
                let (right, up) = normal.any_orthonormal_pair();
                let ring = [rotation * right, rotation * up];
                outline_ring(placed(center), ring, radius, 24, lines);
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const PART: Cuboid = Cuboid {
        center: Vec3::ZERO,
        half: Vec3::new(1.0, 0.5, 2.0),
    };

    fn post(x: f32, z: f32) -> Capsule {
        Capsule {
            from: Vec3::new(x, -1.0, z),
            to: Vec3::new(x, 10.0, z),
            radius: 0.25,
        }
    }

    /// An upright post pushes a box aside by its nearest side, whether its axis is outside
    /// or inside, and never up or down.
    #[test]
    fn a_post_pushes_a_box_aside() {
        let meet = |x, z| meet(Vec3::ZERO, Quat::IDENTITY, &PART, &post(x, z));
        assert!(meet(1.3, 0.0).is_none() && meet(0.0, -2.3).is_none());
        let front = meet(0.2, -2.2).unwrap();
        assert!(front.normal.abs_diff_eq(Vec3::Z, 1e-3));
        assert!((front.depth - 0.05).abs() < 1e-3 && (front.at.y).abs() < 1e-3);
        let inside = meet(0.8, 0.0).unwrap();
        assert!(inside.normal.abs_diff_eq(Vec3::NEG_X, 1e-3));
        assert!((inside.depth - 0.45).abs() < 1e-3);
        let corner = meet(1.1, -2.1).unwrap();
        assert!(corner.normal.y.abs() < 1e-3 && corner.normal.x < 0.0 && corner.normal.z > 0.0);
    }

    /// A trunk is struck by what of a body is in it, thin as it is against a disc, and a
    /// crown only as far as its slice reaches.
    #[test]
    fn a_tree_strikes_what_is_in_it() {
        let disc = Part::Disc {
            center: Vec3::Y * 2.0,
            normal: Vec3::Y,
            radius: 7.0,
        };
        let wing = Part::Box(Cuboid {
            center: Vec3::ZERO,
            half: Vec3::new(5.0, 0.1, 0.8),
        });
        let parts = [wing, disc];
        let mut trees = Obstacles {
            trunks: vec![post(6.5, 3.0)],
            ..Default::default()
        };
        let struck = |trees: &Obstacles, at| trees.struck(at, Quat::IDENTITY, &parts);
        assert!(matches!(
            struck(&trees, Vec3::ZERO),
            Some(Part::Disc { .. })
        ));
        assert!(struck(&trees, Vec3::new(-2.0, 0.0, 0.0)).is_none());
        // Over its top.
        assert!(struck(&trees, Vec3::Y * 9.0).is_none());
        let mut radii = [0.0; SLICES];
        radii[2] = 3.0;
        trees = Obstacles {
            canopies: vec![Canopy {
                base: Vec3::new(7.9, -2.5, 0.0),
                step: 1.0,
                radii,
            }],
            ..Default::default()
        };
        assert!(matches!(struck(&trees, Vec3::ZERO), Some(Part::Box(_))));
        assert!(struck(&trees, Vec3::new(-1.0, 0.0, 0.0)).is_none());
        assert!(struck(&trees, Vec3::Y * 2.0).is_none());
    }
}
