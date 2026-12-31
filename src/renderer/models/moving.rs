//! The layer of the shadows of what moves: a small map of its own, fitted around
//! the models that Play moves, so that they are drawn again at each frame while
//! the cascades keep what stands still. A light casts along straight lines, so a
//! box that holds the casters across the light holds all of their shadows.

use crate::scene::{Frame, MOVING_SHADOW_SIZE};
use glam::{Mat4, Vec3};

/// The half widths that the box may have, in metres: it keeps one while what it
/// holds does not outgrow it, so that the edges of its shadows do not swim.
const HALVES_M: [f32; 8] = [4.0, 6.0, 8.0, 12.0, 16.0, 24.0, 32.0, 48.0];
/// The texels kept free around the casters, for the filter.
const BORDER_TEXELS: f32 = 4.0;
/// Room in depth before and after the casters.
const DEPTH_ROOM_M: f32 = 1.0;
/// How far behind a caster, along the light, a receiver is shaded.
const BIAS_M: f32 = 0.02;

/// The box of the layer in a frame.
#[derive(Clone, Copy, PartialEq, Debug)]
pub struct MovingShadow {
    pub projection: Mat4,
    /// The width of a texel, in metres.
    pub texel_m: f32,
    /// `BIAS_M` in the depth of the map.
    pub bias: f32,
}

/// The box around the casters `balls`, their centers and radii in the world, in the
/// order in which they should be taken. Those that would make it too wide for its
/// texels are left out: `left_out` gets their places in `balls`.
pub fn fit(
    frame: &Frame,
    balls: impl IntoIterator<Item = (Vec3, f32)>,
    left_out: &mut Vec<usize>,
) -> Option<MovingShadow> {
    let basis = frame.light_basis();
    let room = 1.0 - 2.0 * BORDER_TEXELS / MOVING_SHADOW_SIZE as f32;
    let widest = HALVES_M[HALVES_M.len() - 1] * room;
    let mut held: Option<(Vec3, Vec3)> = None;
    for (place, (center, radius)) in balls.into_iter().enumerate() {
        let center = basis.transform_point3(center);
        let (low, high) = (center - Vec3::splat(radius), center + Vec3::splat(radius));
        let (low, high) = match held {
            Some((min, max)) => (low.min(min), high.max(max)),
            None => (low, high),
        };
        if 0.5 * (high - low).truncate().max_element() <= widest {
            held = Some((low, high));
        } else {
            left_out.push(place);
        }
    }
    let (low, high) = held?;
    let needed = 0.5 * (high - low).truncate().max_element() / room;
    let half = HALVES_M.into_iter().find(|&half| half >= needed)?;
    let texel_m = 2.0 * half / MOVING_SHADOW_SIZE as f32;
    let middle = 0.5 * (low + high);
    let x = (middle.x / texel_m).round() * texel_m;
    let y = (middle.y / texel_m).round() * texel_m;
    // The light looks along -Z of its space.
    let (near, far) = (-high.z - DEPTH_ROOM_M, -low.z + DEPTH_ROOM_M);
    let projection = Mat4::orthographic_rh(x - half, x + half, y - half, y + half, near, far);
    Some(MovingShadow {
        projection: projection * basis,
        texel_m,
        bias: BIAS_M / (far - near),
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{camera::Camera, scene::Animation};

    /// The box holds what is near the first caster, and leaves what is far to the
    /// cascades.
    #[test]
    fn the_box_holds_what_is_near_and_leaves_what_is_far() {
        let camera = Camera::start(8_000.0, 100.0);
        let frame = Frame::new(
            [1280, 720],
            &camera,
            Animation::new(0.0),
            0.0,
            false,
            80.0,
            80.0,
        );
        let at = Vec3::new(720.0, 336.0, 1.0);
        let balls = [
            (at, 3.0),
            (at + Vec3::X * 2.0, 3.0),
            (at + Vec3::X * 500.0, 3.0),
        ];
        let mut left_out = Vec::new();
        let shadow = fit(&frame, balls, &mut left_out).unwrap();
        assert_eq!(left_out, [2]);
        assert!(shadow.texel_m <= 16.0 / MOVING_SHADOW_SIZE as f32);
        for (center, radius) in &balls[..2] {
            for side in [Vec3::X, Vec3::Y, Vec3::Z, -Vec3::X, -Vec3::Y, -Vec3::Z] {
                let p = shadow.projection.project_point3(*center + side * *radius);
                assert!(p.x.abs() < 1.0 && p.y.abs() < 1.0 && p.z > 0.0 && p.z < 1.0);
            }
        }
    }
}
