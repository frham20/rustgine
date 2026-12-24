//! The roads on the GPU: a mesh for each, uploaded again only when it changes.

use crate::{
    gpu::{buffer, upload_to_gpu},
    pipeline::{SurfacePass, SurfacePipelines, ROAD_SECTIONS_ROOT},
    roads::{
        mesh::{Part, RoadMesh, RoadVertex, Source},
        shape::Shape,
    },
    scene::Sight,
};
use glam::Vec3;
use rayon::prelude::*;
use std::{collections::BTreeMap, ops::Range, sync::Arc};
use windows::{
    core::Result,
    Win32::Graphics::{Direct3D12::*, Dxgi::Common::DXGI_FORMAT_R32_UINT},
};

/// The mesh of a road or of an intersection.
struct Piece {
    vertices: ID3D12Resource,
    indices: ID3D12Resource,
    /// `RoadMesh::sections`.
    sections: ID3D12Resource,
    vertex_bytes: u32,
    index_bytes: u32,
    parts: Vec<Part>,
    /// The triangles that the frame being recorded can see.
    seen: Vec<Range<u32>>,
}

impl Piece {
    unsafe fn upload(
        mesh: RoadMesh,
        device: &ID3D12Device,
        list: &ID3D12GraphicsCommandList,
        staging: &mut Vec<ID3D12Resource>,
    ) -> Result<Self> {
        Ok(Self {
            vertices: upload_to_gpu(
                device,
                list,
                &mesh.vertices,
                D3D12_RESOURCE_STATE_VERTEX_AND_CONSTANT_BUFFER,
                staging,
            )?,
            indices: upload_to_gpu(
                device,
                list,
                &mesh.indices,
                D3D12_RESOURCE_STATE_INDEX_BUFFER,
                staging,
            )?,
            sections: upload_to_gpu(
                device,
                list,
                &mesh.sections,
                D3D12_RESOURCE_STATE_NON_PIXEL_SHADER_RESOURCE,
                staging,
            )?,
            vertex_bytes: size_of_val(&mesh.vertices[..]) as u32,
            index_bytes: size_of_val(&mesh.indices[..]) as u32,
            parts: mesh.parts,
            seen: Vec::new(),
        })
    }
}

pub(super) struct Roads {
    pipes: SurfacePipelines,
    /// What the pieces were made from, one for each `Source`.
    shape: Arc<Shape>,
    pieces: Vec<Piece>,
    /// The squares and the pieces of `Shape::cover`, for the grass.
    cover: [ID3D12Resource; 2],
}

impl Roads {
    pub(super) unsafe fn new(device: &ID3D12Device, pipes: SurfacePipelines) -> Result<Self> {
        // New buffers are zero, which stands for no square at all.
        let empty = || {
            buffer(
                device,
                256,
                D3D12_HEAP_TYPE_UPLOAD,
                D3D12_RESOURCE_STATE_GENERIC_READ,
            )
        };
        Ok(Self {
            pipes,
            shape: Default::default(),
            pieces: Vec::new(),
            cover: [empty()?, empty()?],
        })
    }

    pub(super) fn cover(&self) -> &[ID3D12Resource; 2] {
        &self.cover
    }

    pub(super) fn shows(&self, shape: &Arc<Shape>) -> bool {
        Arc::ptr_eq(&self.shape, shape)
    }

    /// Records the upload of the roads of `shape` that differ from those on screen. The
    /// buffers that they replace go to `staging`, since frames in flight may read them.
    pub(super) unsafe fn follow(
        &mut self,
        device: &ID3D12Device,
        list: &ID3D12GraphicsCommandList,
        staging: &mut Vec<ID3D12Resource>,
        shape: &Arc<Shape>,
    ) -> Result<()> {
        let mut old: Vec<Option<Piece>> = self.pieces.drain(..).map(Some).collect();
        let (before, sources) = (Source::all(&self.shape), Source::all(shape));
        let known: BTreeMap<_, _> = (before.iter().enumerate())
            .map(|(i, source)| (source.id(), i))
            .collect();
        let kept: Vec<Option<usize>> = (sources.iter())
            .map(|source| {
                let i = *known.get(&source.id())?;
                (before[i] == *source).then_some(i)
            })
            .collect();
        let fresh: Vec<Option<RoadMesh>> = (sources.par_iter().zip(&kept))
            .map(|(source, kept)| kept.is_none().then(|| source.mesh()))
            .collect();
        for (mesh, kept) in fresh.into_iter().zip(kept) {
            let piece = match (mesh, kept.and_then(|i| old[i].take())) {
                (Some(mesh), _) => Piece::upload(mesh, device, list, staging)?,
                (None, piece) => piece.expect("each source has a piece of its own"),
            };
            self.pieces.push(piece);
        }
        for piece in old.into_iter().flatten() {
            staging.extend([piece.vertices, piece.indices, piece.sections]);
        }
        let read = D3D12_RESOURCE_STATE_NON_PIXEL_SHADER_RESOURCE;
        let table = upload_to_gpu(device, list, &shape.cover.table(), read, staging)?;
        // A buffer cannot be empty; without a square nothing reads this one.
        let pieces = match shape.cover.pieces() {
            [] => upload_to_gpu(device, list, &[0u32; 16], read, staging)?,
            pieces => upload_to_gpu(device, list, pieces, read, staging)?,
        };
        staging.extend(std::mem::replace(&mut self.cover, [table, pieces]));
        self.shape = Arc::clone(shape);
        Ok(())
    }

    /// Decides what the frame that is recorded draws.
    pub(super) fn see(&mut self, sight: &Sight, eye: Vec3) {
        // The share of its distance by which road.hlsl may move a road up or down: that of the
        // widest cell drawn there with `Lod::MIN_DETAIL`, twice over for the steepest ground.
        const LIFT: f32 = 1.0 / 64.0;
        let sees = |part: &Part| {
            let farthest = (part.low - eye).abs().max((part.high - eye).abs());
            let lift = Vec3::Y * farthest.length() * LIFT;
            sight.sees_box(part.low - lift, part.high + lift)
        };
        for piece in &mut self.pieces {
            piece.seen.clear();
            for part in piece.parts.iter().filter(|part| sees(part)) {
                match piece.seen.last_mut() {
                    Some(last) if last.end == part.indices.start => last.end = part.indices.end,
                    _ => piece.seen.push(part.indices.clone()),
                }
            }
        }
    }

    pub(super) unsafe fn draw(&self, list: &ID3D12GraphicsCommandList, pass: SurfacePass) {
        list.SetPipelineState(self.pipes.get(pass));
        for piece in self.pieces.iter().filter(|piece| !piece.seen.is_empty()) {
            list.IASetVertexBuffers(
                0,
                Some(&[D3D12_VERTEX_BUFFER_VIEW {
                    BufferLocation: piece.vertices.GetGPUVirtualAddress(),
                    SizeInBytes: piece.vertex_bytes,
                    StrideInBytes: size_of::<RoadVertex>() as u32,
                }]),
            );
            list.SetGraphicsRootShaderResourceView(
                ROAD_SECTIONS_ROOT,
                piece.sections.GetGPUVirtualAddress(),
            );
            list.IASetIndexBuffer(Some(&D3D12_INDEX_BUFFER_VIEW {
                BufferLocation: piece.indices.GetGPUVirtualAddress(),
                SizeInBytes: piece.index_bytes,
                Format: DXGI_FORMAT_R32_UINT,
            }));
            for seen in &piece.seen {
                list.DrawIndexedInstanced(seen.end - seen.start, 1, seen.start, 0, 0);
            }
        }
    }
}
