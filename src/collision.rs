//! What is solid in the world beside the ground: the trunks of the forest, and the boxes
//! that stand for the body of a vehicle. Where the two meet, and how deep. No Direct3D.

use crate::models::trunk::Trunk;
use glam::{Quat, Vec2, Vec3};
use std::f32::consts::TAU;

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

/// Where the box `part` of a body at `position`, turned by `rotation`, meets `capsule`.
pub fn meet(position: Vec3, rotation: Quat, part: &Cuboid, capsule: &Capsule) -> Option<Contact> {
    let inverse = rotation.inverse();
    let local = |at: Vec3| inverse * (at - position) - part.center;
    let (from, to) = (local(capsule.from), local(capsule.to));
    let along = to - from;
    let half = part.half;
    // The distance to a box is convex, so that along a segment it has one lowest place.
    let (mut low, mut high) = (0.0_f32, 1.0_f32);
    for _ in 0..SEARCH {
        let third = (high - low) / 3.0;
        let (a, b) = (low + third, high - third);
        if distance_to(half, from + along * a) < distance_to(half, from + along * b) {
            high = b;
        } else {
            low = a;
        }
    }
    let mut point = from + along * (0.5 * (low + high));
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

/// The trunk of a copy of the forest, which stands at `foot` on ground of height `ground`
/// at `scale` times the size of its model.
pub fn forest_trunk(trunk: Trunk, foot: Vec2, ground: f32, scale: f32) -> Capsule {
    let (sin, cos) = forest_turn(foot).sin_cos();
    let turned = |at: Vec2| Vec3::new(cos * at.x + sin * at.y, 0.0, cos * at.y - sin * at.x);
    let base = Vec3::new(foot.x, ground, foot.y) + turned(trunk.foot * scale);
    Capsule {
        from: base,
        to: base + (turned(trunk.lean) + Vec3::Y) * (trunk.height * scale),
        radius: trunk.radius * scale,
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

/// Adds the foot of the capsule of a trunk to `lines`, as high as a vehicle reaches:
/// rings a little outside it, so that the bark does not hide them.
pub fn outline_trunk(capsule: &Capsule, lines: &mut Vec<[Vec3; 2]>) {
    const SIDES: usize = 12;
    const HEIGHTS: [f32; 3] = [0.3, 1.2, 2.4];
    let radius = capsule.radius + 0.04;
    let around = |i: usize, height: f32| {
        let (sin, cos) = (TAU * i as f32 / SIDES as f32).sin_cos();
        let axis = capsule.to - capsule.from;
        let on_axis = capsule.from + axis * (height / axis.y.max(1e-3));
        on_axis + Vec3::new(cos * radius, 0.0, sin * radius)
    };
    for i in 0..SIDES {
        for height in HEIGHTS {
            lines.push([around(i, height), around(i + 1, height)]);
        }
        if i % 3 == 0 {
            lines.push([around(i, 0.0), around(i, HEIGHTS[2])]);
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
}
