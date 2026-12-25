//! The skeletons of a file: their joints become the bones of the model, and the points
//! of the meshes that they move learn which ones move them.

use super::{Outcome, Warnings};
use crate::models::model::{Bone, Skin, MAX_BONES};
use glam::DMat4;
use openusd::{
    gf,
    usd::{self, SchemaBase},
};
use openusd_schemas::{
    geom::XformCache,
    skel::{Cache, Root, SkeletonQuery, SkinningQuery},
};
use std::collections::HashMap;

/// A mesh that a skeleton moves.
struct Held {
    query: SkinningQuery,
    /// From the space of the skeleton to the model's.
    to_model: DMat4,
    /// Where the bones of the skeleton begin among those of the model.
    first: usize,
    joints: usize,
}

#[derive(Default)]
pub(super) struct Skeletons {
    bones: Vec<Bone>,
    /// By the path of the mesh.
    held: HashMap<String, Held>,
}

fn matrix(transform: &gf::Mat4d) -> DMat4 {
    // USD multiplies rows, glam columns: the numbers are in the same order.
    DMat4::from_cols_array(&transform.0)
}

impl Skeletons {
    /// Takes in the skeletons under a `SkelRoot`, and the meshes that each moves.
    pub fn bind(
        &mut self,
        root: &usd::Prim,
        to_model: DMat4,
        time: usd::TimeCode,
        warnings: &mut Warnings,
    ) -> Outcome<()> {
        let root = Root::from_prim_unchecked(root.clone());
        let predicate = usd::PrimPredicate::DEFAULT_PROXIES;
        let mut cache = Cache::new();
        cache.populate(&root, predicate)?;
        let mut transforms = XformCache::new(time);
        for binding in cache.skel_bindings(&root, predicate)? {
            let skeleton = binding.skeleton();
            let Some(query) = cache.skel_query(skeleton)? else {
                continue;
            };
            if query.anim_query().is_some() {
                warnings.add("The animation of a skeleton is left out: its bones are kept.");
            }
            let world = transforms.local_to_world_transform(skeleton.prim())?;
            let to_model = to_model * matrix(&world);
            let Some(first) = self.add(&query, to_model, warnings) else {
                continue;
            };
            for target in binding.skinning_targets() {
                let held = Held {
                    query: target.clone(),
                    to_model,
                    first,
                    joints: query.joint_order().len(),
                };
                let path = target.prim().path().as_str().to_owned();
                self.held.insert(path, held);
            }
        }
        Ok(())
    }

    /// Adds the bones of a skeleton, unless they are known. Returns where they begin.
    fn add(
        &mut self,
        query: &SkeletonQuery,
        to_model: DMat4,
        warnings: &mut Warnings,
    ) -> Option<usize> {
        let Some(binds) = query.bind_transforms() else {
            warnings.add("A skeleton without its pose at rest is left out.");
            return None;
        };
        let known = self.bones.len();
        let bone = |first: usize, index: usize| Bone {
            name: {
                let path = &query.joint_order()[index];
                path.rsplit('/').next().unwrap_or(path).to_owned()
            },
            parent: (query.topology().parent(index)).map(|parent| (first + parent) as u32),
            rest: (to_model * matrix(&binds[index])).as_mat4(),
        };
        // Each level of detail may have a copy of the same skeleton.
        let same = |first: &usize| {
            (0..binds.len()).all(|index| {
                let (old, new) = (&self.bones[first + index], bone(*first, index));
                old.name == new.name
                    && old.parent == new.parent
                    && old.rest.abs_diff_eq(new.rest, 1.0e-4)
            })
        };
        if let Some(first) = (0..(known + 1).saturating_sub(binds.len())).find(same) {
            return Some(first);
        }
        if known + binds.len() > MAX_BONES {
            warnings.add(format!(
                "A skeleton is left out: a model has at most {MAX_BONES} bones."
            ));
            return None;
        }
        let bones: Vec<Bone> = (0..binds.len()).map(|index| bone(known, index)).collect();
        if !bones.iter().all(|bone| bone.rest.is_finite()) {
            warnings.add("A skeleton whose pose is not valid is left out.");
            return None;
        }
        self.bones.extend(bones);
        Some(known)
    }

    /// For a mesh that a skeleton moves, what takes its points to the model at rest, and
    /// what moves each of its `count` points.
    pub fn hold(
        &self,
        mesh: &usd::Prim,
        count: usize,
        time: usd::TimeCode,
        warnings: &mut Warnings,
    ) -> Outcome<Option<(DMat4, Vec<Skin>)>> {
        let Some(held) = self.held.get(mesh.path().as_str()) else {
            return Ok(None);
        };
        let query = &held.query;
        if query.has_blend_shapes() {
            warnings.add("Blend shapes are left out.");
        }
        if !query.has_joint_influences() {
            return Ok(None);
        }
        let Some((joints, weights)) = query.varying_joint_influences(count, time)? else {
            warnings.add(format!(
                "What moves the mesh {} is not valid: it stays still.",
                mesh.path().as_str()
            ));
            return Ok(None);
        };
        // A mesh may number the joints in an order of its own.
        let bone = |joint: i32| {
            let joint = usize::try_from(joint).ok()?;
            let joint = match query.joint_mapper() {
                Some(mapper) => (joint < mapper.target_len())
                    .then(|| mapper.source_index(joint))
                    .flatten()?,
                None => joint,
            };
            (joint < held.joints).then(|| (held.first + joint + 1) as u8)
        };
        let each = query.influences_per_component();
        let skins = (joints.chunks(each).zip(weights.chunks(each)))
            .map(|(joints, weights)| {
                let known = joints.iter().zip(weights);
                skin(known.filter_map(|(&joint, &weight)| Some((bone(joint)?, weight))))
            })
            .collect();
        let transform = held.to_model * matrix(&query.geom_bind_transform(time)?);
        Ok(Some((transform, skins)))
    }

    pub fn finish(&mut self) -> Vec<Bone> {
        self.held.clear();
        std::mem::take(&mut self.bones)
    }
}

/// The four bones that count the most for a point.
fn skin(bones: impl Iterator<Item = (u8, f32)>) -> Skin {
    let mut bones: Vec<(u8, f32)> = bones
        .filter(|(_, weight)| weight.is_finite() && *weight > 0.0)
        .collect();
    bones.sort_by(|(_, a), (_, b)| b.total_cmp(a));
    bones.truncate(4);
    let sum: f32 = bones.iter().map(|(_, weight)| weight).sum();
    if sum <= 0.0 {
        return Skin::NONE;
    }
    let mut skin = Skin {
        bones: [0; 4],
        weights: [0; 4],
    };
    let mut left = 255;
    for (slot, (bone, weight)) in bones.into_iter().enumerate() {
        let weight = ((weight / sum * 255.0).round() as u8).min(left);
        left -= weight;
        skin.bones[slot] = bone;
        skin.weights[slot] = weight;
    }
    // They add up to a whole, whatever the rounding.
    skin.weights[0] += left;
    skin
}

#[cfg(test)]
mod tests {
    use crate::{
        ecs::id::ModelId,
        models::{file, model::Skin, usd::import},
    };
    use glam::Vec3;

    /// A flag in centimetres with `z` up, held by the second of two joints, but for a
    /// corner that both hold: the mesh numbers them the other way around. It comes to the
    /// place where it was bound, not to the one of its own transform, and the saved model
    /// reads back the same.
    #[test]
    fn a_mesh_comes_with_the_bones_that_move_it() {
        let text = r#"#usda 1.0
(
    metersPerUnit = 0.01
    upAxis = "Z"
)
def SkelRoot "Root" {
    def Skeleton "Rig" {
        uniform token[] joints = ["pole", "pole/arm"]
        uniform matrix4d[] bindTransforms = [
            ((1,0,0,0), (0,1,0,0), (0,0,1,0), (0,0,0,1)),
            ((1,0,0,0), (0,1,0,0), (0,0,1,0), (0,0,200,1))]
        uniform matrix4d[] restTransforms = [
            ((1,0,0,0), (0,1,0,0), (0,0,1,0), (0,0,0,1)),
            ((1,0,0,0), (0,1,0,0), (0,0,1,0), (0,0,200,1))]
    }
    def Mesh "Flag" (prepend apiSchemas = ["SkelBindingAPI"]) {
        point3f[] points = [(0,0,0), (100,0,0), (0,0,100)]
        int[] faceVertexCounts = [3]
        int[] faceVertexIndices = [0, 1, 2]
        double3 xformOp:translate = (7, 7, 7)
        uniform token[] xformOpOrder = ["xformOp:translate"]
        rel skel:skeleton = </Root/Rig>
        uniform token[] skel:joints = ["pole/arm", "pole"]
        matrix4d primvars:skel:geomBindTransform = ((1,0,0,0), (0,1,0,0), (0,0,1,0), (0,0,200,1))
        int[] primvars:skel:jointIndices = [0, 1, 0, 1, 0, 1] (
            elementSize = 2
            interpolation = "vertex"
        )
        float[] primvars:skel:jointWeights = [1, 0, 1, 0, 0.2, 0.6] (
            elementSize = 2
            interpolation = "vertex"
        )
    }
}
"#;
        let base = std::env::temp_dir().join(format!("rustgine-bones-{}", std::process::id()));
        let (source, saved) = (base.with_extension("usda"), base.with_extension("rgmodel"));
        std::fs::write(&source, text).unwrap();
        let (model, _) = import(&source, ModelId::random(), Vec::new()).unwrap();
        file::save(&model, &saved).unwrap();
        let back = file::load(&saved);
        let _ = std::fs::remove_file(&source);
        let _ = std::fs::remove_file(&saved);
        assert_eq!(back, Ok(model.clone()));
        assert!(model.warnings.is_empty(), "{:?}", model.warnings);
        let bones: Vec<_> = (model.bones.iter())
            .map(|bone| (bone.name.as_str(), bone.parent))
            .collect();
        assert_eq!(bones, [("pole", None), ("arm", Some(0))]);
        let arm = model.bones[1].rest.w_axis.truncate();
        assert!(arm.abs_diff_eq(Vec3::Y * 2.0, 1.0e-5));
        assert!(model.min.abs_diff_eq(Vec3::Y * 2.0, 1.0e-5));
        assert!(model.max.abs_diff_eq(Vec3::new(1.0, 3.0, 0.0), 1.0e-5));
        let skin = |bones, weights| Skin { bones, weights };
        let held = skin([2, 0, 0, 0], [255, 0, 0, 0]);
        let shared = skin([1, 2, 0, 0], [191, 64, 0, 0]);
        assert_eq!(model.levels[0].skins, [held, held, shared]);
    }
}
