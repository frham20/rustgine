//! How the Asset Library looks at the open model. The renderer draws the preview
//! from this.

use crate::{
    ecs::id::ModelId,
    renderer::ModelPreview,
    trees::view::{OrbitCamera, ViewSettings, FOV_Y},
};
use glam::{Vec2, Vec3};

/// The radius, in the space of the preview, that every model is brought to: the camera,
/// the ground and the haze are made for things of the size of a tree.
const RADIUS: f32 = 5.0;

pub struct ModelView {
    pub view: ViewSettings,
    pub camera: OrbitCamera,
    /// Whether the model turns on its own.
    pub turntable: bool,
    /// The level of detail that is shown.
    pub level: usize,
    /// The model that the camera was put in front of, with its box.
    framed: Option<(ModelId, Vec3, Vec3)>,
    /// The size of the preview in pixels, once it has been shown.
    size: Option<[u32; 2]>,
}

impl Default for ModelView {
    fn default() -> Self {
        Self {
            view: ViewSettings::default(),
            camera: OrbitCamera::framing(2.0 * RADIUS, 0.0),
            turntable: false,
            level: 0,
            framed: None,
            size: None,
        }
    }
}

/// What the sizes of a model are multiplied by in the preview.
fn fit(min: Vec3, max: Vec3) -> f32 {
    RADIUS / (0.5 * (max - min).length()).max(1e-6)
}

impl ModelView {
    /// Puts the camera back to see the whole model, from the side that it looks at.
    pub fn frame(&mut self) {
        let Some((_, min, max)) = self.framed else {
            return;
        };
        let turn = self.camera.yaw;
        let half = 0.5 * fit(min, max) * (max - min);
        let around = Vec2::new(half.x, half.z);
        // Its height at the near side of the model, or its width from corner to corner.
        let tall = half.y / (FOV_Y * 0.5).tan() + around.max_element();
        let wide = around.length() / (FOV_Y * 0.5).sin();
        self.camera = OrbitCamera {
            distance: tall.max(wide),
            target: Vec3::Y * half.y,
            ..OrbitCamera::framing(1.0, 0.0)
        };
        self.camera.yaw = turn;
    }

    /// Brings the camera and the level up to date for a preview of `size` pixels of
    /// this model, which is in this box and has this many levels. `seconds` is the time
    /// since the last frame.
    pub fn refresh(
        &mut self,
        size: [u32; 2],
        seconds: f32,
        id: ModelId,
        [min, max]: [Vec3; 2],
        levels: usize,
    ) {
        if self.turntable {
            self.camera.yaw += seconds.min(0.1) * 0.5;
        }
        let seen = Some((id, min, max));
        if self.framed != seen {
            self.framed = seen;
            self.level = 0;
            self.frame();
        }
        self.level = self.level.min(levels - 1);
        self.size = Some(size);
    }

    /// Where the point `at` of the space of the model is in the preview, from its top
    /// left corner, in parts of its size. `None` behind the camera.
    pub fn project(&self, at: Vec3) -> Option<Vec2> {
        let (_, min, max) = self.framed?;
        let [width, height] = self.size?.map(|side| side as f32);
        let origin = Vec3::new(0.5 * (min.x + max.x), min.y, 0.5 * (min.z + max.z));
        let from = (at - origin) * fit(min, max) - self.camera.eye();
        let (forward, right, up) = self.camera.basis();
        let depth = from.dot(forward);
        if depth < 0.1 {
            return None;
        }
        let half = depth * (FOV_Y * 0.5).tan();
        let across = from.dot(right) / (half * width / height);
        Some(Vec2::new(
            0.5 + 0.5 * across,
            0.5 - 0.5 * from.dot(up) / half,
        ))
    }

    /// What the renderer draws in the preview.
    pub fn preview(&self, id: ModelId) -> Option<ModelPreview> {
        let (_, min, max) = self.framed.filter(|(framed, ..)| *framed == id)?;
        let fit = fit(min, max);
        let sides = max - min;
        Some(ModelPreview {
            size: self.size?,
            model: id,
            level: self.level,
            wears: None,
            camera: self.camera,
            view: self.view,
            origin: Vec3::new(0.5 * (min.x + max.x), min.y, 0.5 * (min.z + max.z)),
            fit,
            height: sides.y * fit,
            foot_radius: 0.5 * Vec2::new(sides.x, sides.z).max_element() * fit,
        })
    }
}
