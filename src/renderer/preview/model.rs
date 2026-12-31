//! The preview of a model: a model of the library at one of its levels
//! of detail, as the scene has it on the GPU.

use super::{element, pipeline, Constants, Depth, DRAW_ROOT, TEXTURES_ROOT};
use crate::{
    ecs::id::{MaterialId, ModelId},
    gpu::Descriptors,
    pipeline::{shader, ModelFaces},
    renderer::Models,
    trees::view::{OrbitCamera, ViewMode, ViewSettings},
};
use glam::Vec3;
use windows::{
    core::{s, Result},
    Win32::Graphics::{Direct3D12::*, Dxgi::Common::*},
};

/// The model that the preview shows in one frame. Until it is loaded, there is only
/// the ground.
pub struct ModelPreview {
    /// Size of the picture in pixels.
    pub size: [u32; 2],
    pub model: ModelId,
    pub level: usize,
    /// A material of the library that the whole model wears in place of its own.
    pub wears: Option<MaterialId>,
    pub camera: OrbitCamera,
    pub view: ViewSettings,
    /// The point of the model that goes to the middle of the ground.
    pub origin: Vec3,
    /// What the sizes of the model are multiplied by, so that the camera, the ground
    /// and the haze suit a bolt as they suit a tower.
    pub fit: f32,
    /// The height and the radius on the ground of the model, multiplied.
    pub height: f32,
    pub foot_radius: f32,
}

impl ModelPreview {
    pub(super) fn constants(&self) -> Constants {
        Constants {
            foot_radius: self.foot_radius,
            height: self.height,
            origin: self.origin,
            fit: self.fit,
            ..Constants::new(self.size, &self.camera, &self.view)
        }
    }
}

pub(super) struct ModelPipes {
    /// Seen from outside only, as in the scene.
    front: ID3D12PipelineState,
    both_sides: ID3D12PipelineState,
    wireframe: ID3D12PipelineState,
    billboard: ID3D12PipelineState,
    billboard_wireframe: ID3D12PipelineState,
    /// Both sides of the box of a level of voxels, so that the camera can be inside.
    voxels: ID3D12PipelineState,
    /// The transparent surfaces, blended over the others, which hide them: the faces
    /// turned away from the camera, then those turned to it.
    glass_back: ID3D12PipelineState,
    glass_front: ID3D12PipelineState,
}

impl ModelPipes {
    pub(super) unsafe fn new(device: &ID3D12Device, root: &ID3D12RootSignature) -> Result<Self> {
        let vertex = D3D12_INPUT_CLASSIFICATION_PER_VERTEX_DATA;
        // As `Vertex` in `models/model.rs`.
        let layout = [
            element(s!("POSITION"), DXGI_FORMAT_R32G32B32_FLOAT, 0, vertex),
            element(s!("NORMAL"), DXGI_FORMAT_R32G32B32_FLOAT, 12, vertex),
            element(s!("TEXCOORD"), DXGI_FORMAT_R32G32_FLOAT, 24, vertex),
        ];
        let lit = |cull| {
            pipeline(
                device,
                root,
                shader!("model_preview_vs"),
                shader!("model_preview_ps"),
                &layout,
                Depth::Written,
                cull,
            )
        };
        let turned = |pixel, depth| {
            pipeline(
                device,
                root,
                shader!("model_preview_billboard_vs"),
                pixel,
                &layout,
                depth,
                D3D12_CULL_MODE_NONE,
            )
        };
        let glass = |cull| {
            pipeline(
                device,
                root,
                shader!("model_preview_vs"),
                shader!("model_preview_glass_ps"),
                &layout,
                Depth::Blended,
                cull,
            )
        };
        Ok(Self {
            glass_back: glass(D3D12_CULL_MODE_FRONT)?,
            glass_front: glass(D3D12_CULL_MODE_BACK)?,
            voxels: pipeline(
                device,
                root,
                shader!("model_preview_voxel_vs"),
                shader!("model_preview_voxel_ps"),
                &layout,
                Depth::Written,
                D3D12_CULL_MODE_NONE,
            )?,
            billboard: turned(shader!("model_preview_billboard_ps"), Depth::Written)?,
            billboard_wireframe: turned(shader!("model_preview_wire_ps"), Depth::Wireframe)?,
            front: lit(D3D12_CULL_MODE_BACK)?,
            both_sides: lit(D3D12_CULL_MODE_NONE)?,
            wireframe: pipeline(
                device,
                root,
                shader!("model_preview_vs"),
                shader!("model_preview_wire_ps"),
                &layout,
                Depth::Wireframe,
                D3D12_CULL_MODE_NONE,
            )?,
        })
    }

    pub(super) unsafe fn draw(
        &self,
        list: &ID3D12GraphicsCommandList,
        heap: &Descriptors,
        models: &Models,
        preview: &ModelPreview,
    ) {
        let roots = [TEXTURES_ROOT, DRAW_ROOT];
        let (model, level) = (preview.model, preview.level);
        let what = (model, level, preview.wears);
        models.draw_alone(list, heap, what, roots, |faces, transparent| {
            (!transparent).then_some(match faces {
                ModelFaces::Front => &self.front,
                ModelFaces::TwoSided | ModelFaces::Cutout => &self.both_sides,
                ModelFaces::Billboard => &self.billboard,
                ModelFaces::Voxels => &self.voxels,
            })
        });
        // Then what is seen through, in the order of the mesh: of the surfaces that have
        // two sides, the far one first, so that a closed shape such as the sphere of a
        // material is right.
        models.draw_alone(list, heap, what, roots, |faces, transparent| {
            (transparent && faces != ModelFaces::Front).then_some(&self.glass_back)
        });
        models.draw_alone(list, heap, what, roots, |_, transparent| {
            transparent.then_some(&self.glass_front)
        });
        if preview.view.mode == ViewMode::Wireframe {
            models.draw_alone(list, heap, what, roots, |faces, _| {
                Some(match faces {
                    ModelFaces::Billboard => &self.billboard_wireframe,
                    _ => &self.wireframe,
                })
            });
        }
    }
}
