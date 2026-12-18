//! What the selected entity's components look like in the view: how far a light
//! reaches, where a spot points and what a camera sees. Lines drawn by the
//! interface over the image, so they are seen in the editor only.

use super::transform_gizmo::unit_at;
use crate::ecs::{
    component::{Camera, Light, LightKind},
    id::EntityId,
};
use crate::editor::{EditorState, ViewState};
use dear_imgui_rs::{DrawListMut, Ui};
use glam::{Quat, Vec3};
use std::f32::consts::TAU;

const SEGMENTS: usize = 64;
/// How far a camera's frustum is drawn, in the gizmo's units.
const FRUSTUM_DEPTH: f32 = 1.2;
const CAMERA_COLOR: [f32; 3] = [0.65, 0.85, 1.0];
const DARK: [f32; 4] = [0.0, 0.0, 0.0, 0.55];

/// Draws the range of the light and the frustum of the camera of the selected
/// entity, if it has them.
pub fn draw(ui: &Ui, state: &EditorState, selected: Option<EntityId>) {
    let (Some(view), Some(id)) = (state.view, selected) else {
        return;
    };
    let world = &state.entities;
    let (Some(matrix), Some(rotation)) = (world.world_matrix(id), world.world_rotation(id)) else {
        return;
    };
    let origin = matrix.w_axis.truncate();
    let (light, camera) = (world.get::<Light>(id), world.get::<Camera>(id));
    if light.is_none() && camera.is_none() {
        return;
    }
    let list = ui.get_foreground_draw_list();
    let [left, top] = view.position;
    let [width, height] = view.size;
    list.with_clip_rect([left, top], [left + width, top + height], || {
        let pen = Pen {
            view: &view,
            list: &list,
        };
        if let Some(light) = light {
            pen.light(&light, origin, rotation);
        }
        if let (Some(camera), Some(unit)) = (camera, unit_at(&view, origin)) {
            pen.camera(&camera, origin, rotation, unit * FRUSTUM_DEPTH);
        }
    });
}

struct Pen<'a, 'ui> {
    view: &'a ViewState,
    list: &'a DrawListMut<'ui>,
}

impl Pen<'_, '_> {
    /// A segment between two points of the world, unless one is behind the camera.
    fn line(&self, a: Vec3, b: Vec3, color: [f32; 3]) {
        if let (Some((a, _)), Some((b, _))) = (self.view.project(a), self.view.project(b)) {
            self.list.add_line(a, b, DARK).thickness(3.5).build();
            self.list
                .add_line(a, b, [color[0], color[1], color[2], 0.95])
                .thickness(1.5)
                .build();
        }
    }

    /// A circle about `center`, in the plane spanned by `u` and `v`.
    fn circle(&self, center: Vec3, u: Vec3, v: Vec3, radius: f32, color: [f32; 3]) {
        let point = |step: usize| {
            let angle = TAU * step as f32 / SEGMENTS as f32;
            center + (u * angle.cos() + v * angle.sin()) * radius
        };
        for step in 0..SEGMENTS {
            self.line(point(step), point(step + 1), color);
        }
    }

    fn light(&self, light: &Light, origin: Vec3, rotation: Quat) {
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
    fn camera(&self, camera: &Camera, origin: Vec3, rotation: Quat, depth: f32) {
        let [width, height] = self.view.size;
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
