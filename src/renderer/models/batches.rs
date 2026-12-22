//! What is drawn of the models of the scene in a frame: for each view, the camera and
//! the shadow cascades, the copies that it sees, gathered by model and level of
//! detail so that each group is one batch of draws.

use crate::{
    camera::frustum_planes,
    ecs::id::ModelId,
    models::model::Distances,
    scene::{Frame, ModelInstance, SHADOW_CASCADES},
};
use glam::{Mat4, Vec3};
use std::ops::Range;

/// The camera, then the shadow cascades.
const VIEWS: usize = 1 + SHADOW_CASCADES;

/// What a model is to the culling.
#[derive(Clone, Copy)]
pub(super) struct Shape {
    /// The ball around the finest level.
    pub center: Vec3,
    pub radius: f32,
    pub distances: Distances,
    pub levels: usize,
}

/// The rows of the matrix that takes a model to its place, as `Placement` in
/// `model.hlsl`.
pub(super) type Placement = [[f32; 4]; 3];

/// Copies of a model at a level of detail that a view draws at once.
#[derive(Clone, PartialEq, Debug)]
pub(super) struct Batch {
    pub model: ModelId,
    pub level: usize,
    /// Their run of the list.
    pub run: Range<u32>,
}

/// A copy that is near enough to be drawn.
struct Placed {
    model: ModelId,
    level: usize,
    center: Vec3,
    radius: f32,
    cast_shadows: bool,
    placement: Placement,
}

#[derive(Default)]
pub(super) struct Batches {
    pub placements: Vec<Placement>,
    /// Indices of `placements`, in runs: one for each batch.
    pub list: Vec<u32>,
    views: [Vec<Batch>; VIEWS],
}

impl Batches {
    /// The batches of the frame. `shape` gives what is known of a model, nothing if it
    /// cannot be drawn. Only the cascades of `drawn` get theirs.
    pub fn new(
        instances: &[ModelInstance],
        shape: impl Fn(ModelId) -> Option<Shape>,
        frame: &Frame,
        shadow_size: u32,
        drawn: [bool; SHADOW_CASCADES],
    ) -> Self {
        let eye = Vec3::from_slice(&frame.camera);
        // Copies of a model often follow each other.
        let mut last = None;
        let mut copies: Vec<Placed> = instances
            .iter()
            .filter_map(|instance| {
                let id = instance.model;
                if last.is_none_or(|(known, _)| known != id) {
                    last = Some((id, shape(id)));
                }
                place(instance, &last?.1?, eye)
            })
            .collect();
        copies.sort_by_key(Placed::batch);

        let mut batches = Self::default();
        batches.gather(0, &copies, |copy| frame.sees_ball(copy.center, copy.radius));
        for cascade in (0..SHADOW_CASCADES).filter(|&cascade| drawn[cascade]) {
            let light = Mat4::from_cols_array(&frame.light_projection[cascade]);
            let planes = frustum_planes(light);
            // A caster under a texel wide would come and go in the shadow map.
            let texel = 2.0 / light.row(0).truncate().length() / shadow_size as f32;
            batches.gather(1 + cascade, &copies, |copy| {
                copy.cast_shadows
                    && 2.0 * copy.radius >= texel
                    && planes
                        .iter()
                        .all(|plane| plane.dot(copy.center.extend(1.0)) >= -copy.radius)
            });
        }
        batches.placements = copies.into_iter().map(|copy| copy.placement).collect();
        batches
    }

    /// Lists the copies that a view sees. They are in the order of the batches.
    fn gather(&mut self, view: usize, copies: &[Placed], sees: impl Fn(&Placed) -> bool) {
        let batches = &mut self.views[view];
        for (index, copy) in copies.iter().enumerate().filter(|(_, copy)| sees(copy)) {
            let at = self.list.len() as u32;
            self.list.push(index as u32);
            match batches.last_mut() {
                Some(last) if (last.model, last.level) == copy.batch() => {
                    last.run.end = at + 1;
                }
                _ => batches.push(Batch {
                    model: copy.model,
                    level: copy.level,
                    run: at..at + 1,
                }),
            }
        }
    }

    pub fn camera(&self) -> &[Batch] {
        &self.views[0]
    }

    pub fn shadow(&self, cascade: usize) -> &[Batch] {
        &self.views[1 + cascade]
    }
}

impl Placed {
    fn batch(&self) -> (ModelId, usize) {
        (self.model, self.level)
    }
}

/// The copy of an instance, at the level of its distance; `None` past the last one.
fn place(instance: &ModelInstance, shape: &Shape, eye: Vec3) -> Option<Placed> {
    let world = instance.world;
    let center = world.transform_point3(shape.center);
    let level = shape
        .distances
        .level_at(center.distance(eye), shape.levels)?;
    let axes = [world.x_axis, world.y_axis, world.z_axis].map(|axis| axis.truncate());
    // No direction is stretched more than this, and by the longest axis alone when they
    // are square to each other.
    let stretch = axes
        .iter()
        .map(|a| axes.iter().map(|b| a.dot(*b).abs()).sum::<f32>())
        .fold(0.0, f32::max)
        .sqrt();
    Some(Placed {
        model: instance.model,
        level,
        center,
        radius: shape.radius * stretch,
        cast_shadows: instance.cast_shadows,
        placement: [0, 1, 2].map(|row| world.row(row).to_array()),
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{camera::Camera, scene::Animation};

    /// Copies go to the view that sees them, at the level of their distance, and those
    /// of a model at a level make one batch.
    #[test]
    fn copies_are_gathered_by_model_and_level() {
        let id = |bits| ModelId::from_bits(bits).unwrap();
        let shape = |model: ModelId| {
            (model != id(9)).then_some(Shape {
                center: Vec3::ZERO,
                radius: 2.0,
                distances: Distances {
                    ends_m: [100.0, 200.0, 300.0],
                    hide_m: Some(1000.0),
                },
                levels: 3,
            })
        };
        let camera = Camera::start(1000.0, 0.0);
        let mut frame = Frame::new(
            [1280, 720],
            &camera,
            Animation::new(0.0),
            0.0,
            false,
            80.0,
            80.0,
        );
        frame.configure_scenery(&camera, 2048);
        let ahead = |distance: f32| camera.eye + camera.forward() * distance;
        let at = |bits, distance: f32| ModelInstance {
            model: id(bits),
            world: Mat4::from_translation(ahead(distance)),
            cast_shadows: bits != 2,
        };
        let instances = [
            at(1, 50.0),
            at(2, 50.0),
            at(1, 150.0),
            at(1, 60.0),
            // The levels end at the last that there is.
            at(1, 900.0),
            // Hidden, behind the camera, unknown.
            at(1, 1001.0),
            at(1, -50.0),
            at(9, 50.0),
        ];
        let batches = Batches::new(&instances, shape, &frame, 2048, [true, false, false, false]);
        let seen: Vec<_> = batches
            .camera()
            .iter()
            .map(|b| (b.model.bits(), b.level, b.run.len()))
            .collect();
        assert_eq!(seen, [(1, 0, 2), (1, 1, 1), (1, 2, 1), (2, 0, 1),]);
        for batch in batches.camera() {
            for &index in &batches.list[batch.run.start as usize..batch.run.end as usize] {
                let [x, y, z] = batches.placements[index as usize].map(|row| row[3]);
                let distance = Vec3::new(x, y, z).distance(camera.eye);
                assert_eq!(
                    shape(batch.model).unwrap().distances.level_at(distance, 3),
                    Some(batch.level)
                );
            }
        }
        // The nearest cascade holds the one behind the camera, and not the model that
        // casts nothing.
        let casters: usize = batches.shadow(0).iter().map(|b| b.run.len()).sum();
        assert_eq!(casters, 3);
        assert!(batches.shadow(0).iter().all(|b| b.model == id(1)));
        assert!(batches.shadow(1).is_empty());
    }
}
