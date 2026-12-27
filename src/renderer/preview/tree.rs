//! The preview of the tree editor: the tree that was just grown, its triangles or
//! its skeleton.

use super::{element, pipeline, Constants, Depth, DRAW_ROOT, TEXTURES_ROOT};
use crate::{
    gpu::*,
    models::{
        model::Picture,
        picture::{level_count, with_levels, Content},
    },
    pipeline::shader,
    renderer::{layout::TREE_SRV, sampled_texture::upload_mips},
    trees::{
        bark::{Bark, BRANCHES, TRUNK},
        model::{TreeMesh, Vertex},
        texture::Texture,
        view::{OrbitCamera, ViewMode, ViewSettings},
    },
};
use glam::Vec3;
use std::mem::{size_of, size_of_val};
use windows::{
    core::{s, Result},
    Win32::Graphics::{Direct3D12::*, Dxgi::Common::*},
};

// The pictures of the tree, `t0` to `t2`: the cards, then the colour and the
// normals of the bark, or for a billboard the sides and the light of its atlas.
pub(in crate::renderer) const TEXTURE_COUNT: usize = 3;
/// The descriptors of the preview: a table of `TEXTURE_COUNT` for the trunk, and one for
/// the branches, whose bark may be another.
pub(in crate::renderer) const DESCRIPTOR_COUNT: usize = 2 * TEXTURE_COUNT;

/// The tree that the preview shows in one frame.
pub struct TreePreview<'a> {
    /// Size of the picture in pixels.
    pub size: [u32; 2],
    pub mesh: &'a TreeMesh,
    /// Changes with the mesh.
    pub serial: u64,
    /// The picture on the cards of the foliage: the spray of needles, or the
    /// atlas of a billboard.
    pub cards: &'a Texture,
    /// The other pictures of the atlas, how its texels take the light and its sides, if
    /// the mesh is the billboard of the tree, which turns to the camera.
    pub atlas: Option<[&'a Texture; 2]>,
    /// Of the trunk and of the branches.
    pub bark: &'a [Bark; 2],
    pub camera: OrbitCamera,
    pub view: ViewSettings,
}

/// A segment of the skeleton, as the line vertex shader reads it.
#[repr(C)]
struct Segment {
    from: Vec3,
    to: Vec3,
    trunk: f32,
}

const _: () = assert!(size_of::<Vertex>() == 36 && size_of::<Segment>() == 28);

/// The tree on the GPU.
struct GpuMesh {
    serial: u64,
    /// The buffers that the views below point into.
    _buffers: [ID3D12Resource; 3],
    /// The pictures behind the descriptors of the preview.
    _textures: [ID3D12Resource; DESCRIPTOR_COUNT - 1],
    vertex_view: D3D12_VERTEX_BUFFER_VIEW,
    index_view: D3D12_INDEX_BUFFER_VIEW,
    segment_view: D3D12_VERTEX_BUFFER_VIEW,
    /// Indices of the trunk, of the branches, then of the needles.
    trunk: u32,
    branches: u32,
    needles: u32,
    segment_count: u32,
    billboard: bool,
}

pub(super) struct TreePreviewer {
    tree: ID3D12PipelineState,
    wireframe: ID3D12PipelineState,
    billboard: ID3D12PipelineState,
    billboard_wireframe: ID3D12PipelineState,
    lines: ID3D12PipelineState,
    mesh: Option<GpuMesh>,
}

impl TreePreviewer {
    /// Makes the pipelines. A tree and its pictures are uploaded when it is
    /// first drawn.
    pub(super) unsafe fn new(device: &ID3D12Device, root: &ID3D12RootSignature) -> Result<Self> {
        let vertex = D3D12_INPUT_CLASSIFICATION_PER_VERTEX_DATA;
        let instance = D3D12_INPUT_CLASSIFICATION_PER_INSTANCE_DATA;
        let tree_layout = [
            element(s!("POSITION"), DXGI_FORMAT_R32G32B32_FLOAT, 0, vertex),
            element(s!("NORMAL"), DXGI_FORMAT_R32G32B32_FLOAT, 12, vertex),
            element(s!("TEXCOORD"), DXGI_FORMAT_R32G32_FLOAT, 24, vertex),
            element(s!("OCCLUSION"), DXGI_FORMAT_R32_FLOAT, 32, vertex),
        ];
        let line_layout = [
            element(s!("START"), DXGI_FORMAT_R32G32B32_FLOAT, 0, instance),
            element(s!("END"), DXGI_FORMAT_R32G32B32_FLOAT, 12, instance),
            element(s!("TRUNK"), DXGI_FORMAT_R32_FLOAT, 24, instance),
        ];
        let tree = pipeline(
            device,
            root,
            shader!("tree_vs"),
            shader!("tree_ps"),
            &tree_layout,
            Depth::Written,
            D3D12_CULL_MODE_NONE,
        )?;
        let wireframe = pipeline(
            device,
            root,
            shader!("tree_vs"),
            shader!("tree_wire_ps"),
            &tree_layout,
            Depth::Wireframe,
            D3D12_CULL_MODE_NONE,
        )?;
        let billboard = pipeline(
            device,
            root,
            shader!("tree_billboard_vs"),
            shader!("tree_billboard_ps"),
            &tree_layout,
            Depth::Written,
            D3D12_CULL_MODE_NONE,
        )?;
        let billboard_wireframe = pipeline(
            device,
            root,
            shader!("tree_billboard_vs"),
            shader!("tree_wire_ps"),
            &tree_layout,
            Depth::Wireframe,
            D3D12_CULL_MODE_NONE,
        )?;
        let lines = pipeline(
            device,
            root,
            shader!("tree_line_vs"),
            shader!("tree_line_ps"),
            &line_layout,
            Depth::Ignored,
            D3D12_CULL_MODE_NONE,
        )?;
        Ok(Self {
            tree,
            wireframe,
            billboard,
            billboard_wireframe,
            lines,
            mesh: None,
        })
    }

    /// Whether the tree changed since the one on the GPU.
    pub(super) fn is_stale(&self, preview: &TreePreview<'_>) -> bool {
        self.mesh
            .as_ref()
            .is_some_and(|mesh| mesh.serial != preview.serial)
    }

    /// Lets go of the tree on the GPU, which must have done with it.
    pub(super) fn forget(&mut self) {
        self.mesh = None;
    }

    /// Records the upload of the tree if the GPU does not have it.
    pub(super) unsafe fn take_in(
        &mut self,
        device: &ID3D12Device,
        list: &ID3D12GraphicsCommandList,
        heap: &Descriptors,
        preview: &TreePreview<'_>,
        staging: &mut Vec<ID3D12Resource>,
    ) -> Result<()> {
        if self.mesh.is_none() {
            let views = std::array::from_fn(|slot| heap.cpu(TREE_SRV + slot));
            self.mesh = Some(upload_tree(device, list, preview, views, staging)?);
        }
        Ok(())
    }

    pub(super) unsafe fn draw(
        &self,
        list: &ID3D12GraphicsCommandList,
        heap: &Descriptors,
        preview: &TreePreview<'_>,
    ) {
        let Some(mesh) = &self.mesh else {
            return;
        };
        list.SetGraphicsRootDescriptorTable(TEXTURES_ROOT, heap.gpu(TREE_SRV));
        if preview.view.mode == ViewMode::Skeleton {
            list.SetPipelineState(&self.lines);
            list.IASetVertexBuffers(0, Some(&[mesh.segment_view]));
            list.DrawInstanced(6, mesh.segment_count, 0, 0);
            return;
        }
        list.IASetVertexBuffers(0, Some(&[mesh.vertex_view]));
        list.IASetIndexBuffer(Some(&mesh.index_view));
        let [lit, edges] = if mesh.billboard {
            [&self.billboard, &self.billboard_wireframe]
        } else {
            [&self.tree, &self.wireframe]
        };
        let wireframe = (preview.view.mode == ViewMode::Wireframe).then_some(edges);
        for pipeline in [Some(lit), wireframe].into_iter().flatten() {
            list.SetPipelineState(pipeline);
            list.SetGraphicsRoot32BitConstant(DRAW_ROOT, 0, 0);
            list.DrawIndexedInstanced(mesh.trunk, 1, 0, 0, 0);
            let branches = heap.gpu(TREE_SRV + TEXTURE_COUNT);
            list.SetGraphicsRootDescriptorTable(TEXTURES_ROOT, branches);
            list.DrawIndexedInstanced(mesh.branches, 1, mesh.trunk, 0, 0);
            list.SetGraphicsRootDescriptorTable(TEXTURES_ROOT, heap.gpu(TREE_SRV));
            list.SetGraphicsRoot32BitConstant(DRAW_ROOT, 1, 0);
            let needles = mesh.trunk + mesh.branches;
            list.DrawIndexedInstanced(mesh.needles, 1, needles, 0, 0);
        }
    }
}

impl TreePreview<'_> {
    pub(super) fn constants(&self) -> Constants {
        Constants {
            foot_radius: self.mesh.crown_diameter() * 0.5,
            height: self.mesh.max.y,
            ..Constants::new(self.size, &self.camera, &self.view)
        }
    }
}

/// Records the upload of a picture, whose view goes to `view`. With `content`, the
/// smaller levels are made for it.
unsafe fn upload_picture(
    device: &ID3D12Device,
    list: &ID3D12GraphicsCommandList,
    picture: &Texture,
    format: DXGI_FORMAT,
    content: Option<Content>,
    view: D3D12_CPU_DESCRIPTOR_HANDLE,
    staging: &mut Vec<ID3D12Resource>,
) -> Result<ID3D12Resource> {
    let [width, height] = picture.size;
    let mut desc = texture(width, height, format, D3D12_RESOURCE_FLAG_NONE);
    let data = match content {
        Some(content) => {
            let picture = Picture {
                size: picture.size,
                rgba: picture.rgba.clone(),
            };
            desc.MipLevels = level_count(&picture) as u16;
            with_levels(&picture, content)
        }
        None => picture.rgba.clone(),
    };
    upload_mips(device, list, view, staging, &desc, &[&data])
}

/// Records the upload of a tree and its pictures into resources of their own.
unsafe fn upload_tree(
    device: &ID3D12Device,
    list: &ID3D12GraphicsCommandList,
    preview: &TreePreview<'_>,
    views: [D3D12_CPU_DESCRIPTOR_HANDLE; DESCRIPTOR_COUNT],
    staging: &mut Vec<ID3D12Resource>,
) -> Result<GpuMesh> {
    let mesh = preview.mesh;
    let srgb = DXGI_FORMAT_R8G8B8A8_UNORM_SRGB;
    let cards = upload_picture(device, list, preview.cards, srgb, None, views[0], staging)?;
    // The table of the branches has the cards too, so that none of it is left unset.
    device.CreateShaderResourceView(&cards, None, views[TEXTURE_COUNT]);
    let mut bark = Vec::new();
    for (at, table) in [(TRUNK, 0), (BRANCHES, TEXTURE_COUNT)] {
        let maps = &preview.bark[at].maps;
        // A billboard has no bark: the sides of its atlas take the place of its colour, and
        // the light that of its normals.
        let format = DXGI_FORMAT_R8G8B8A8_UNORM;
        let (color, color_format, content) = match preview.atlas {
            Some([_, sides]) => (sides, format, None),
            None => (&maps.color, srgb, Some(Content::Color)),
        };
        let view = views[table + 1];
        bark.push(upload_picture(
            device,
            list,
            color,
            color_format,
            content,
            view,
            staging,
        )?);
        let normal = preview.atlas.map_or(&maps.normal, |[light, _]| light);
        let content = preview.atlas.is_none().then_some(Content::Data);
        let view = views[table + 2];
        bark.push(upload_picture(
            device, list, normal, format, content, view, staging,
        )?);
    }
    let mut pictures = bark.into_iter();
    let textures = std::array::from_fn(|i| match i {
        0 => cards.clone(),
        _ => pictures.next().expect("four pictures of bark"),
    });
    let segments: Vec<Segment> = mesh
        .skeleton
        .iter()
        .enumerate()
        .flat_map(|(index, line)| {
            // The first line is the trunk.
            let trunk = if index == 0 { 1.0 } else { 0.0 };
            line.windows(2).map(move |pair| Segment {
                from: pair[0],
                to: pair[1],
                trunk,
            })
        })
        .collect();
    let vertex_state = D3D12_RESOURCE_STATE_VERTEX_AND_CONSTANT_BUFFER;
    let vertices = upload_to_gpu(device, list, &mesh.vertices, vertex_state, staging)?;
    let indices = upload_to_gpu(
        device,
        list,
        &mesh.indices,
        D3D12_RESOURCE_STATE_INDEX_BUFFER,
        staging,
    )?;
    let segment_buffer = upload_to_gpu(device, list, &segments, vertex_state, staging)?;
    let view = |buffer: &ID3D12Resource, bytes: usize, stride: usize| D3D12_VERTEX_BUFFER_VIEW {
        BufferLocation: buffer.GetGPUVirtualAddress(),
        SizeInBytes: bytes as u32,
        StrideInBytes: stride as u32,
    };
    Ok(GpuMesh {
        serial: preview.serial,
        _textures: textures,
        vertex_view: view(
            &vertices,
            size_of_val(mesh.vertices.as_slice()),
            size_of::<Vertex>(),
        ),
        index_view: D3D12_INDEX_BUFFER_VIEW {
            BufferLocation: indices.GetGPUVirtualAddress(),
            SizeInBytes: size_of_val(mesh.indices.as_slice()) as u32,
            Format: DXGI_FORMAT_R32_UINT,
        },
        segment_view: view(
            &segment_buffer,
            size_of_val(segments.as_slice()),
            size_of::<Segment>(),
        ),
        trunk: mesh.branch_start as u32,
        branches: (mesh.needle_start - mesh.branch_start) as u32,
        needles: (mesh.indices.len() - mesh.needle_start) as u32,
        segment_count: segments.len() as u32,
        billboard: preview.atlas.is_some(),
        _buffers: [vertices, indices, segment_buffer],
    })
}
