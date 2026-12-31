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

/// The camera, the shadow cascades, then the layer of what moves.
const VIEWS: usize = 2 + SHADOW_CASCADES;

/// What a model is to the culling.
#[derive(Clone, Copy)]
pub(super) struct Shape {
    /// The ball around the finest level.
    pub center: Vec3,
    pub radius: f32,
    pub distances: Distances,
    pub levels: usize,
    pub bones: usize,
}

/// The rows of the matrix that takes a model, or what a bone of it moves, to its place, as
/// `Placement` in `model.hlsl`.
pub(super) type Placement = [[f32; 4]; 3];

/// Copies of a model at a level of detail that a view draws at once.
#[derive(Clone, PartialEq, Debug)]
pub(super) struct Batch {
    pub model: ModelId,
    pub level: usize,
    /// Their bones move them.
    pub posed: bool,
    /// Their run of the list.
    pub run: Range<u32>,
}

/// A copy that is near enough to be drawn.
struct Placed {
    /// Its place among the instances.
    instance: u32,
    /// Where its placements start.
    first: u32,
    model: ModelId,
    /// The one that the camera sees.
    level: usize,
    /// The one that casts its shadow.
    shadow_level: usize,
    center: Vec3,
    radius: f32,
    cast_shadows: bool,
    moving: bool,
    world: Mat4,
    /// Its bones move it.
    posed: bool,
}

#[derive(Default)]
pub(super) struct Batches {
    pub placements: Vec<Placement>,
    /// The index in `placements` of the first of each copy, in runs: one for each batch.
    pub list: Vec<u32>,
    views: [Vec<Batch>; VIEWS],
    /// Those of the frame, kept like the rest from one frame to the next for their room.
    copies: Vec<Placed>,
}

impl Batches {
    /// Makes these the batches of the frame. `shape` gives what is known of a model,
    /// nothing if it cannot be drawn. Only the cascades of `drawn` get theirs, and they
    /// get the copies that stand still; the layer of what moves gets the others.
    pub fn fill(
        &mut self,
        instances: &[ModelInstance],
        shape: impl Fn(ModelId) -> Option<Shape>,
        frame: &Frame,
        shadow_size: u32,
        drawn: [bool; SHADOW_CASCADES],
    ) {
        self.placements.clear();
        self.list.clear();
        self.views.iter_mut().for_each(Vec::clear);
        let eye = Vec3::from_slice(&frame.camera);
        // Copies of a model often follow each other.
        let mut last = None;
        let mut copies = std::mem::take(&mut self.copies);
        copies.clear();
        copies.extend(instances.iter().zip(0..).filter_map(|(instance, at)| {
            let id = instance.model;
            if last.is_none_or(|(known, _)| known != id) {
                last = Some((id, shape(id)));
            }
            place(instance, at, &last?.1?, eye)
        }));
        // In the order of the instances among those of a batch. An unstable sort asks
        // the heap for nothing.
        copies.sort_unstable_by_key(|copy| (copy.batch(), copy.instance));

        // Before the copies are listed, as the list says where the first of each is.
        for copy in &mut copies {
            copy.first = self.placements.len() as u32;
            let rows = |place: Mat4| [0, 1, 2].map(|row| place.row(row).to_array());
            let pose = instances[copy.instance as usize].pose.as_deref();
            match pose.filter(|_| copy.posed) {
                Some(pose) => {
                    let places = pose.iter().map(|&moved| rows(copy.world * moved));
                    self.placements.extend(places);
                }
                None => self.placements.push(rows(copy.world)),
            }
        }
        self.gather(0, &copies, |copy| frame.sees_ball(copy.center, copy.radius));
        for cascade in (0..SHADOW_CASCADES).filter(|&cascade| drawn[cascade]) {
            let light = Mat4::from_cols_array(&frame.light_projection[cascade]);
            let planes = frustum_planes(light);
            // A caster under a texel wide would come and go in the shadow map.
            let texel = 2.0 / light.row(0).truncate().length() / shadow_size as f32;
            self.gather(1 + cascade, &copies, |copy| {
                copy.cast_shadows
                    && !copy.moving
                    && 2.0 * copy.radius >= texel
                    && planes
                        .iter()
                        .all(|plane| plane.dot(copy.center.extend(1.0)) >= -copy.radius)
            });
        }
        // Its box was fitted to them.
        self.gather(1 + SHADOW_CASCADES, &copies, |copy| {
            copy.cast_shadows && copy.moving
        });
        self.copies = copies;
    }

    /// Lists the copies that a view sees, at the level of the camera or at the one of
    /// the shadows. They are in the order of the batches of the camera, which keeps those
    /// of a batch of shadows together, but for the posed ones among the rest.
    fn gather(&mut self, view: usize, copies: &[Placed], sees: impl Fn(&Placed) -> bool) {
        let batches = &mut self.views[view];
        for copy in copies.iter().filter(|copy| sees(copy)) {
            let at = self.list.len() as u32;
            self.list.push(copy.first);
            let (model, mut level, posed) = copy.batch();
            if view != 0 {
                level = copy.shadow_level;
            }
            match batches.last_mut() {
                Some(last) if (last.model, last.level, last.posed) == (model, level, posed) => {
                    last.run.end = at + 1;
                }
                _ => batches.push(Batch {
                    model,
                    level,
                    posed,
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
    fn batch(&self) -> (ModelId, usize, bool) {
        (self.model, self.level, self.posed)
    }
}

/// The ball around a copy of a model, in the world.
pub(super) fn ball(instance: &ModelInstance, shape: &Shape) -> (Vec3, f32) {
    let world = instance.world;
    let axes = [world.x_axis, world.y_axis, world.z_axis].map(|axis| axis.truncate());
    // No direction is stretched more than this, and by the longest axis alone when they
    // are square to each other.
    let stretch = axes
        .iter()
        .map(|a| axes.iter().map(|b| a.dot(*b).abs()).sum::<f32>())
        .fold(0.0, f32::max)
        .sqrt();
    (world.transform_point3(shape.center), shape.radius * stretch)
}

/// The copy of an instance, at the level of its distance; `None` past the last one.
fn place(instance: &ModelInstance, at: u32, shape: &Shape, eye: Vec3) -> Option<Placed> {
    let (center, radius) = ball(instance, shape);
    let level = shape
        .distances
        .level_at(center.distance(eye), shape.levels)?;
    Some(Placed {
        instance: at,
        first: 0,
        model: instance.model,
        level,
        shadow_level: shape.distances.shadow_level(level, shape.levels),
        center,
        radius,
        cast_shadows: instance.cast_shadows && shape.distances.cast_shadows,
        moving: instance.moving,
        world: instance.world,
        // A pose made for the bones that the file had before cannot be used.
        posed: (instance.pose.as_deref())
            .is_some_and(|pose| shape.bones > 0 && pose.len() == shape.bones + 1),
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{camera::Camera, scene::Animation};

    fn batches_of(
        instances: &[ModelInstance],
        shape: impl Fn(ModelId) -> Option<Shape>,
        frame: &Frame,
        drawn: [bool; SHADOW_CASCADES],
    ) -> Batches {
        let mut batches = Batches::default();
        batches.fill(instances, shape, frame, 2048, drawn);
        batches
    }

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
                    ends_m: [100.0, 200.0, 300.0, 400.0, 500.0, 600.0, 700.0],
                    hide_m: Some(1000.0),
                    // The third model casts no shadow, whatever its copies ask; the second
                    // one casts it two levels coarser.
                    cast_shadows: model != id(3),
                    shadow_lod_bias: if model == id(2) { 2 } else { 0 },
                },
                levels: 3,
                bones: 0,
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
        frame.configure_scenery(2048);
        let ahead = |distance: f32| camera.eye + camera.forward() * distance;
        let at = |bits, distance: f32| ModelInstance {
            model: id(bits),
            world: Mat4::from_translation(ahead(distance)),
            cast_shadows: bits != 2,
            pose: None,
            moving: false,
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
        let batches = batches_of(&instances, shape, &frame, [true, false, false, false]);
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
        // The nearest cascade holds the one behind the camera too, and not the model that
        // casts nothing.
        assert_eq!(batches.shadow(0)[0].run.len(), 3);
        assert!(batches.shadow(0).iter().all(|b| b.model == id(1)));
        assert!(batches.shadow(1).is_empty());

        // The shadows take the coarser level, up to the last, and the camera does not. The
        // second cascade reaches them all.
        let instances = [at(2, 50.0), at(2, 60.0), at(2, 150.0)].map(|instance| ModelInstance {
            cast_shadows: true,
            ..instance
        });
        let batches = batches_of(&instances, shape, &frame, [false, true, false, false]);
        let levels = |batches: &[Batch]| -> Vec<(usize, usize)> {
            batches.iter().map(|b| (b.level, b.run.len())).collect()
        };
        assert_eq!(levels(batches.camera()), [(0, 2), (1, 1)]);
        assert_eq!(levels(batches.shadow(1)), [(2, 3)]);

        // A model that casts none is seen, without a shadow.
        let instances = [ModelInstance {
            cast_shadows: true,
            ..at(3, 50.0)
        }];
        let batches = batches_of(&instances, shape, &frame, [false, true, false, false]);
        assert_eq!(batches.camera().len(), 1);
        assert!(batches.shadow(1).is_empty());
    }
}
