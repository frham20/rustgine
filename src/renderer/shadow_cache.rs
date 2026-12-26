//! Which shadow cascades are drawn again in a frame.
//!
//! A cascade is a box around the camera, a little wider than what it covers.
//! What casts a shadow in it stands still, so its picture stays good while the
//! camera stays inside that margin: the cascade keeps it, with the matrix that
//! drew it, and is drawn again once the camera has moved by `MAX_DRIFT` of its
//! radius, one cascade a frame. Once the camera has stopped, those that were
//! drawn from elsewhere are drawn again, one a frame, so that a still view
//! looks as if all had been drawn from it. An edit, another Sun or a jump of
//! the camera draws all that it reaches at once.
//!
//! While the camera moves, the box of a cascade is drawn ahead of it, where it
//! goes, by most of the margin: the camera then has almost twice the margin to
//! cross before the next drawing, so half as many frames pay for one.
//!
//! The picture and its matrix stay together, so the shadow that is looked up is
//! always one that was drawn. What may lag is the detail of the casters, which
//! follows the place of the camera.

use crate::scene::{Frame, SHADOW_BOX, SHADOW_CASCADES};
use glam::{Mat4, Vec2, Vec3, Vec3Swizzles};
use std::array::from_fn;

/// How far the camera may move from where a cascade was drawn, in radii of the
/// cascade: the margin of its box.
const MAX_DRIFT: f32 = 0.02;
/// This many times that far, a cascade does not wait for its turn.
const JUMP: f32 = 2.0;
/// The most that a box is drawn ahead of a camera that moves, in margins. Short
/// of one, so that a camera that turns back does not force a drawing at once.
const LEAD: f32 = 0.8;
/// The box leads by the way of this many frames, so that a camera that barely
/// moves is left in its middle.
const LEAD_FRAMES: f32 = 30.0;
/// The frames that the view stands still before what lags is drawn again. A
/// hand that moves the camera does not move it in every frame.
const STILL_FRAMES: u32 = 6;

/// What a cascade holds.
#[derive(Clone, Copy)]
struct Held {
    matrix: [f32; 16],
    /// The middle of its box in the space of the light, and the camera in the world.
    center: Vec3,
    eye: [f32; 4],
}

pub(super) struct Plan {
    /// The cascades to draw, if the shadows are drawn at all.
    pub draw: [bool; SHADOW_CASCADES],
    /// Whether a cascade still lags, so that the next frame may differ even if
    /// the view looks the same.
    pub behind: bool,
}

pub(super) struct ShadowCache {
    /// Every cascade is drawn at every frame.
    always: bool,
    held: [Held; SHADOW_CASCADES],
    held_sun: [f32; 3],
    last_view: Option<([f32; 16], [f32; 4])>,
    /// Frames since the view last changed.
    still: u32,
    /// The camera in the space of the light at the last frame.
    last_center: Option<Vec3>,
    redraw: bool,
}

impl ShadowCache {
    /// `RG_SHADOWS_EVERY_FRAME` keeps nothing.
    pub fn new() -> Self {
        let none = Held {
            matrix: [0.0; 16],
            center: Vec3::ZERO,
            eye: [0.0; 4],
        };
        Self {
            always: std::env::var_os("RG_SHADOWS_EVERY_FRAME").is_some(),
            held: [none; SHADOW_CASCADES],
            held_sun: [0.0; 3],
            last_view: None,
            still: 0,
            last_center: None,
            redraw: true,
        }
    }

    /// Draws every cascade at the next frame: what casts the shadows, or the
    /// shadow map, changed.
    pub fn redraw(&mut self) {
        self.redraw = true;
    }

    /// Decides for the frame, whose cascades `frame` holds, for shadow maps of
    /// `size` texels a side. It gives back to the cascades that are not drawn the
    /// matrices of their last drawing, and moves ahead those that are drawn while
    /// the camera moves.
    pub fn plan(&mut self, frame: &mut Frame, size: u32) -> Plan {
        // Without the jitter of the upscaling, which moves nothing.
        let view = (frame.steady_view_projection, frame.camera);
        self.still = if self.last_view.replace(view) == Some(view) {
            self.still.saturating_add(1)
        } else {
            0
        };
        let sun = [frame.sun[0], frame.sun[1], frame.sun[2]];
        let all = self.always
            || std::mem::take(&mut self.redraw)
            || sun
                .iter()
                .zip(self.held_sun)
                .any(|(now, held)| (now - held).abs() > 1e-5);
        let (center, radii) = (frame.light_center(), frame.shadow_ranges());
        let eye = frame.camera;
        let motion = center.xy() - self.last_center.replace(center).unwrap_or(center).xy();
        // How far the camera is from where each was drawn, in what it may be.
        let late: [f32; SHADOW_CASCADES] = from_fn(|i| {
            (center - self.held[i].center).abs().max_element() / (MAX_DRIFT * radii[i])
        });
        let mut draw: [bool; SHADOW_CASCADES] = from_fn(|i| all || late[i] >= JUMP);
        if !draw.contains(&true) {
            let next = (0..SHADOW_CASCADES)
                .filter(|&i| late[i] > 1.0)
                .max_by(|&a, &b| late[a].total_cmp(&late[b]))
                .or_else(|| {
                    (0..SHADOW_CASCADES)
                        .find(|&i| self.still >= STILL_FRAMES && self.held[i].eye != eye)
                });
            if let Some(next) = next {
                draw[next] = true;
            }
        }
        for (i, held) in self.held.iter_mut().enumerate() {
            if draw[i] {
                let lead = if self.always {
                    Vec2::ZERO
                } else {
                    (motion * LEAD_FRAMES).clamp_length_max(LEAD * MAX_DRIFT * radii[i])
                };
                // By whole texels, so that they stay where they are on the ground.
                let extent = SHADOW_BOX * radii[i];
                let texel = 2.0 * extent / size as f32;
                let lead = (lead / texel).round() * texel;
                let ahead = Mat4::from_translation((-lead / extent).extend(0.0));
                let light = ahead * Mat4::from_cols_array(&frame.light_projection[i]);
                frame.light_projection[i] = light.to_cols_array();
                *held = Held {
                    matrix: frame.light_projection[i],
                    center: center + lead.extend(0.0),
                    eye,
                };
            } else {
                frame.light_projection[i] = held.matrix;
            }
        }
        if all {
            self.held_sun = sun;
        }
        Plan {
            draw,
            behind: self.held.iter().any(|held| held.eye != eye),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{camera::Camera, scene::Animation};

    /// A cascade is kept while the camera stays in its margin, is drawn again
    /// past it, and a view that has stopped catches up.
    #[test]
    fn a_cascade_is_kept_until_the_camera_leaves_its_margin() {
        let mut cache = ShadowCache::new();
        let mut camera = Camera::start(8_000.0, 100.0);
        let mut plan = |camera: &Camera| {
            let mut frame = Frame::new(
                [1280, 720],
                camera,
                Animation::new(0.0),
                0.0,
                false,
                80.0,
                80.0,
            );
            frame.configure_scenery(4096);
            cache.plan(&mut frame, 4096)
        };
        assert_eq!(plan(&camera).draw, [true; 4]);
        // Turning moves no cascade, and neither does half a metre.
        camera.yaw += 1.0;
        assert_eq!(plan(&camera).draw, [false; 4]);
        camera.eye.x += 0.5;
        assert_eq!(plan(&camera).draw, [false; 4]);
        // Past the margin of the first, 2.4 m, and only of it.
        camera.eye.x += 3.0;
        assert_eq!(plan(&camera).draw, [true, false, false, false]);
        // Its box is ahead of the camera, which goes on for more than the margin.
        camera.eye.x += 3.5;
        assert_eq!(plan(&camera).draw, [false; 4]);
        // Far enough, all of them at once.
        camera.eye.x += 2_000.0;
        assert_eq!(plan(&camera).draw, [true; 4]);
        // A little farther, then still: those that lag are drawn one a frame.
        camera.eye.x += 0.5;
        let drawn: usize = (0..20)
            .map(|_| plan(&camera).draw.iter().filter(|&&d| d).count())
            .sum();
        assert_eq!(drawn, 4);
        assert!(!plan(&camera).behind);
    }
}
