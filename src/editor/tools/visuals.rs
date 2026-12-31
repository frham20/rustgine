//! What the selected entity's components look like in the view: how far a light
//! reaches, where a spot points, what a camera sees and the box of a model. They are lines of the
//! world that the renderer draws into the picture of the view, hidden by whatever
//! is in front of them, so they are seen in the editor only.

use super::transform_gizmo::unit_at;
use crate::ecs::{
    component::{Camera, Light, LightKind, Model},
    id::EntityId,
};
use crate::editor::{EditorState, ViewState};
use crate::renderer::{Guide, Models};
use glam::{Mat4, Quat, Vec3};
use std::f32::consts::TAU;

const SEGMENTS: usize = 64;
/// How far a camera's frustum is drawn, in the gizmo's units.
const FRUSTUM_DEPTH: f32 = 1.2;
const MODEL_COLOR: [f32; 3] = [1.0, 0.78, 0.25];
const CAMERA_COLOR: [f32; 3] = [0.65, 0.85, 1.0];
/// How wide a line is in pixels, not counting its halo.
const WIDTH: f32 = 1.5;

/// Adds to `lines` those of the range of the light, of the frustum of the camera and of
/// the box of the model of the selected entity, if it has them.
pub fn guides(
    state: &EditorState,
    models: &Models,
    selected: Option<EntityId>,
    lines: &mut Vec<Guide>,
) {
    let (Some(view), Some(id)) = (state.view, selected) else {
        return;
    };
    let world = &state.entities;
    let (Some(matrix), Some(rotation)) = (world.world_matrix(id), world.world_rotation(id)) else {
        return;
    };
    let origin = matrix.w_axis.truncate();
    let mut pen = Pen { lines };
    if let Some(light) = world.get::<Light>(id) {
        pen.light(&light, origin, rotation);
    }
    if let (Some(camera), Some(unit)) = (world.get::<Camera>(id), unit_at(&view, origin)) {
        pen.camera(&view, &camera, origin, rotation, unit * FRUSTUM_DEPTH);
    }
    let model = world.get::<Model>(id).and_then(|model| model.model);
    if let Some((min, max)) = model.and_then(|model| models.bounds(model)) {
        pen.frame(&matrix, min, max);
    }
}

struct Pen<'a> {
    lines: &'a mut Vec<Guide>,
}

impl Pen<'_> {
    /// A segment between two points of the world.
    fn line(&mut self, from: Vec3, to: Vec3, color: [f32; 3]) {
        self.lines.push(Guide {
            from,
            to,
            color: [color[0], color[1], color[2], 0.95],
            width: WIDTH,
        });
    }

    /// The edges of a box in the space of `matrix`.
    fn frame(&mut self, matrix: &Mat4, min: Vec3, max: Vec3) {
        // Bit `axis` of a corner says on which side of the box it is.
        let corner = |bits: usize| {
            let side = |axis: usize| if bits >> axis & 1 == 0 { min } else { max }[axis];
            matrix.transform_point3(Vec3::new(side(0), side(1), side(2)))
        };
        for axis in 0..3 {
            for bits in (0..8).filter(|bits| bits >> axis & 1 == 0) {
                self.line(corner(bits), corner(bits | 1 << axis), MODEL_COLOR);
            }
        }
    }

    /// A circle about `center`, in the plane spanned by `u` and `v`.
    fn circle(&mut self, center: Vec3, u: Vec3, v: Vec3, radius: f32, color: [f32; 3]) {
        let point = |step: usize| {
            let angle = TAU * step as f32 / SEGMENTS as f32;
            center + (u * angle.cos() + v * angle.sin()) * radius
        };
        for step in 0..SEGMENTS {
            self.line(point(step), point(step + 1), color);
        }
    }

    fn light(&mut self, light: &Light, origin: Vec3, rotation: Quat) {
        // The colour brightened toward white, so that a dark light shows.
        let color = light
            .color
            .map(|channel| 0.4 + 0.6 * channel.clamp(0.0, 1.0));
        match light.kind {
            LightKind::Point => {
                for (u, v) in [(Vec3::X, Vec3::Y), (Vec3::Y, Vec3::Z), (Vec3::Z, Vec3::X)] {
                    self.circle(origin, u, v, light.range_m, color);
                }
            }
            LightKind::Spot => {
                let (forward, right, up) = (
                    rotation * Vec3::NEG_Z,
                    rotation * Vec3::X,
                    rotation * Vec3::Y,
                );
                let half = (0.5 * light.spot_angle_deg).to_radians();
                // The cone is `range_m` long along its side.
                let base = origin + forward * (light.range_m * half.cos());
                let radius = light.range_m * half.sin();
                self.circle(base, right, up, radius, color);
                self.line(origin, base, color);
                for side in [right, -right, up, -up] {
                    self.line(origin, base + side * radius, color);
                }
            }
        }
    }

    /// The frustum of a camera as a pyramid `depth` metres deep, with a mark over
    /// its top edge, in the shape of the view that shows it.
    fn camera(
        &mut self,
        view: &ViewState,
        camera: &Camera,
        origin: Vec3,
        rotation: Quat,
        depth: f32,
    ) {
        let [width, height] = view.size;
        let half_height = depth * (0.5 * camera.fov_deg.to_radians()).tan();
        let half_width = half_height * width / height;
        let (forward, right, up) = (
            rotation * Vec3::NEG_Z,
            rotation * Vec3::X,
            rotation * Vec3::Y,
        );
        let center = origin + forward * depth;
        let corner = |x: f32, y: f32| center + right * (half_width * x) + up * (half_height * y);
        let corners = [
            corner(-1.0, -1.0),
            corner(1.0, -1.0),
            corner(1.0, 1.0),
            corner(-1.0, 1.0),
        ];
        for i in 0..4 {
            self.line(origin, corners[i], CAMERA_COLOR);
            self.line(corners[i], corners[(i + 1) % 4], CAMERA_COLOR);
        }
        // A triangle over the top edge shows which way is up.
        let (a, b, tip) = (corner(-0.3, 1.0), corner(0.3, 1.0), corner(0.0, 1.45));
        self.line(a, tip, CAMERA_COLOR);
        self.line(b, tip, CAMERA_COLOR);
        self.line(a, b, CAMERA_COLOR);
    }
}
