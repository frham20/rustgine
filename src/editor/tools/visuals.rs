//! What the selected entity's components look like in the view: how far a light
//! reaches, where a spot points, what a camera sees, the box of a model and where the
//! particles of an effect are born. They are lines of the world that the renderer draws into the picture of the view, hidden by whatever
//! is in front of them, so they are seen in the editor only.

use super::transform_gizmo::unit_at;
use crate::ecs::{
    component::{Camera, Effect, ForceField, Light, LightKind, Model},
    id::EntityId,
};
use crate::editor::{EditorState, ViewState};
use crate::renderer::{Guide, Models};
use crate::vfx::{Emitter, FieldKind, ShapeKind};
use glam::{Mat4, Quat, Vec3};
use std::f32::consts::TAU;

const SEGMENTS: usize = 64;
/// How far a camera's frustum is drawn, in the gizmo's units.
const FRUSTUM_DEPTH: f32 = 1.2;
const MODEL_COLOR: [f32; 3] = [1.0, 0.78, 0.25];
const CAMERA_COLOR: [f32; 3] = [0.65, 0.85, 1.0];
const EMITTER_COLOR: [f32; 3] = [1.0, 0.55, 0.2];
const FIELD_COLOR: [f32; 3] = [0.45, 0.85, 1.0];
/// How long the lines that show which way particles leave are, in metres.
const THROW_M: f32 = 0.6;
/// How wide a line is in pixels, not counting its halo.
const WIDTH: f32 = 1.5;

/// Adds to `lines` those of the range of the light, of the frustum of the camera, of
/// the box of the model, of the shapes of the effect and of the reach of the force field
/// of the selected entity, if it has them.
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
    if let Some(field) = world.get::<ForceField>(id) {
        pen.field(&field, origin, rotation);
    }
    if let Some(light) = world.get::<Light>(id) {
        pen.light(&light, origin, rotation);
    }
    if let (Some(camera), Some(unit)) = (world.get::<Camera>(id), unit_at(&view, origin)) {
        pen.camera(&view, &camera, origin, rotation, unit * FRUSTUM_DEPTH);
    }
    let model = world.get::<Model>(id).and_then(|model| model.model);
    if let Some((min, max)) = model.and_then(|model| models.bounds(model)) {
        pen.frame(&matrix, min, max, MODEL_COLOR);
    }
    let effect = world.get::<Effect>(id).and_then(|effect| effect.effect);
    if let Some(entry) = effect.and_then(|effect| state.effects.get(effect)) {
        for emitter in &entry.effect.emitters {
            pen.emitter(&matrix, rotation, emitter);
        }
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

    /// Where the particles of an emitter are born, and which way they leave.
    fn emitter(&mut self, matrix: &Mat4, rotation: Quat, emitter: &Emitter) {
        let offset = Vec3::from(emitter.offset);
        let origin = matrix.transform_point3(offset);
        let scale = matrix.x_axis.truncate().length();
        let (right, up, back) = (rotation * Vec3::X, rotation * Vec3::Y, rotation * Vec3::Z);
        let radius = emitter.shape.radius * scale;
        let color = EMITTER_COLOR;
        match emitter.shape.kind {
            ShapeKind::Point => {
                for axis in [right, up, back] {
                    self.line(origin - axis * 0.15, origin + axis * 0.15, color);
                }
            }
            ShapeKind::Sphere => {
                for (u, v) in [(right, up), (up, back), (back, right)] {
                    self.circle(origin, u, v, radius, color);
                }
                return;
            }
            ShapeKind::Box => {
                let half = 0.5 * Vec3::from(emitter.shape.size);
                self.frame(matrix, offset - half, offset + half, color);
            }
            ShapeKind::Disc | ShapeKind::Cone => self.circle(origin, right, back, radius, color),
        }
        // Lines that open by the spread, from the middle or the rim of the shape.
        let spread = emitter.spread_deg.to_radians();
        let (sin, cos) = spread.sin_cos();
        let rim = match emitter.shape.kind {
            ShapeKind::Disc | ShapeKind::Cone => radius,
            _ => 0.0,
        };
        for side in [right, -right, back, -back] {
            let from = origin + side * rim;
            self.line(from, from + (up * cos + side * sin) * THROW_M, color);
        }
    }

    /// The edges of a box in the space of `matrix`.
    fn frame(&mut self, matrix: &Mat4, min: Vec3, max: Vec3, color: [f32; 3]) {
        // Bit `axis` of a corner says on which side of the box it is.
        let corner = |bits: usize| {
            let side = |axis: usize| if bits >> axis & 1 == 0 { min } else { max }[axis];
            matrix.transform_point3(Vec3::new(side(0), side(1), side(2)))
        };
        for axis in 0..3 {
            for bits in (0..8).filter(|bits| bits >> axis & 1 == 0) {
                self.line(corner(bits), corner(bits | 1 << axis), color);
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

    /// A line with a head at `to`.
    fn arrow(&mut self, from: Vec3, to: Vec3, color: [f32; 3]) {
        self.line(from, to, color);
        let along = to - from;
        let side = along.any_orthonormal_vector() * along.length();
        for side in [side, -side] {
            self.line(to, to - along * 0.25 + side * 0.12, color);
        }
    }

    /// The reach of a force field, and arrows of what it does.
    fn field(&mut self, field: &ForceField, origin: Vec3, rotation: Quat) {
        let (right, up, back) = (rotation * Vec3::X, rotation * Vec3::Y, rotation * Vec3::Z);
        let radius = field.radius_m;
        for (u, v) in [(right, up), (up, back), (back, right)] {
            self.circle(origin, u, v, radius, FIELD_COLOR);
        }
        let way = field.strength.signum();
        match field.kind {
            FieldKind::Wind => {
                let along = -back * (0.3 * radius * way);
                for side in [Vec3::ZERO, right, -right, up, -up] {
                    let middle = origin + side * (0.4 * radius);
                    self.arrow(middle - along, middle + along, FIELD_COLOR);
                }
            }
            FieldKind::Vortex => {
                let half = 0.5 * radius;
                self.circle(origin, right, back, half, FIELD_COLOR);
                for side in [right, -back, -right, back] {
                    let from = origin + side * half;
                    // Counterclockwise seen from above, as a turn about +Y goes.
                    let along = up.cross(side) * (0.25 * radius * way);
                    self.arrow(from, from + along, FIELD_COLOR);
                }
            }
            FieldKind::Pull => {
                for side in [right, -right, up, -up, back, -back] {
                    let (near, far) = (origin + side * (0.25 * radius), origin + side * radius);
                    if way > 0.0 {
                        self.arrow(far, near, FIELD_COLOR);
                    } else {
                        self.arrow(near, far, FIELD_COLOR);
                    }
                }
            }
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
