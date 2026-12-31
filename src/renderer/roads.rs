//! The roads on the GPU: a mesh for each, uploaded again only when it changes.

use crate::{
    gpu::{buffer, drew, transition},
    pipeline::{SurfacePass, SurfacePipelines, ROAD_SECTIONS_ROOT},
    roads::{
        mesh::{Part, RoadMesh, RoadVertex, Source},
        shape::Shape,
    },
    scene::Sight,
    terrain::Terrain,
};
use glam::Vec3;
use rayon::prelude::*;
use std::{collections::BTreeMap, ops::Range, ptr, sync::Arc};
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
    /// Records the copy of `mesh` into the buffers of `old`, or into new ones.
    unsafe fn upload(mesh: RoadMesh, old: Option<Self>, batch: &mut Batch) -> Result<Self> {
        let [vertices, indices, sections] = match old {
            Some(old) => [old.vertices, old.indices, old.sections].map(Some),
            None => [None, None, None],
        };
        Ok(Self {
            vertices: batch.fill(
                vertices,
                &mesh.vertices,
                D3D12_RESOURCE_STATE_VERTEX_AND_CONSTANT_BUFFER,
            )?,
            indices: batch.fill(indices, &mesh.indices, D3D12_RESOURCE_STATE_INDEX_BUFFER)?,
            sections: batch.fill(
                sections,
                &mesh.sections,
                D3D12_RESOURCE_STATE_NON_PIXEL_SHADER_RESOURCE,
            )?,
            vertex_bytes: size_of_val(&mesh.vertices[..]) as u32,
            index_bytes: size_of_val(&mesh.indices[..]) as u32,
            parts: mesh.parts,
            seen: Vec::new(),
        })
    }

    fn bytes(mesh: &RoadMesh) -> u64 {
        Batch::room(&mesh.vertices) + Batch::room(&mesh.indices) + Batch::room(&mesh.sections)
    }
}

/// Copies of one submission, all out of one upload buffer. Making a buffer costs more than
/// filling it, and a road that is dragged changes at every frame, so those on the GPU are
/// filled again while they are large enough. The queue does that after the frames that read
/// them, and before those that follow.
struct Batch<'a> {
    device: &'a ID3D12Device,
    list: &'a ID3D12GraphicsCommandList,
    /// Takes the buffers that are too small, since frames in flight may read them.
    staging: &'a mut Vec<ID3D12Resource>,
    source: ID3D12Resource,
    mapped: *mut u8,
    used: u64,
}

impl<'a> Batch<'a> {
    /// The least size of a buffer on the GPU, and the alignment of its memory.
    const BLOCK: u64 = D3D12_DEFAULT_RESOURCE_PLACEMENT_ALIGNMENT as u64;

    /// What `values` take in the upload buffer.
    fn room<T>(values: &[T]) -> u64 {
        (size_of_val(values) as u64).next_multiple_of(16)
    }

    unsafe fn new(
        device: &'a ID3D12Device,
        list: &'a ID3D12GraphicsCommandList,
        staging: &'a mut Vec<ID3D12Resource>,
        source: ID3D12Resource,
    ) -> Result<Self> {
        let mut mapped = ptr::null_mut();
        source.Map(0, Some(&D3D12_RANGE::default()), Some(&mut mapped))?;
        Ok(Self {
            device,
            list,
            staging,
            source,
            mapped: mapped.cast(),
            used: 0,
        })
    }

    /// Records the copy of `values` into `old`, or into a new buffer if it is too small. The
    /// sum of the `room` of all of them must fit in the upload buffer.
    unsafe fn fill<T>(
        &mut self,
        old: Option<ID3D12Resource>,
        values: &[T],
        state: D3D12_RESOURCE_STATES,
    ) -> Result<ID3D12Resource> {
        let bytes = size_of_val(values);
        debug_assert!(self.used + bytes as u64 <= self.source.GetDesc().Width);
        let to = match old {
            Some(old) if old.GetDesc().Width >= bytes as u64 => old,
            old => {
                self.staging.extend(old);
                // With room to grow as the road is dragged.
                let size = (bytes as u64 + bytes as u64 / 4).next_multiple_of(Self::BLOCK);
                buffer(
                    self.device,
                    size.max(Self::BLOCK),
                    D3D12_HEAP_TYPE_DEFAULT,
                    D3D12_RESOURCE_STATE_COMMON,
                )?
            }
        };
        if bytes == 0 {
            return Ok(to);
        }
        ptr::copy_nonoverlapping(
            values.as_ptr().cast::<u8>(),
            self.mapped.add(self.used as usize),
            bytes,
        );
        // A buffer is back in the common state after each submission, which a copy accepts.
        self.list
            .CopyBufferRegion(&to, 0, &self.source, self.used, bytes as u64);
        transition(self.list, &to, D3D12_RESOURCE_STATE_COPY_DEST, state);
        self.used += Self::room(values);
        Ok(to)
    }
}

impl Drop for Batch<'_> {
    fn drop(&mut self) {
        unsafe { self.source.Unmap(0, None) }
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
                D3D12_HEAP_TYPE_DEFAULT,
                D3D12_RESOURCE_STATE_COMMON,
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
    /// buffers that nothing uses any more go to `staging`, since frames in flight may read
    /// them. It takes the upload buffer of `terrain` for this submission.
    pub(super) unsafe fn follow(
        &mut self,
        device: &ID3D12Device,
        list: &ID3D12GraphicsCommandList,
        staging: &mut Vec<ID3D12Resource>,
        terrain: &mut Terrain,
        shape: &Arc<Shape>,
    ) -> Result<()> {
        let mut old: Vec<Option<Piece>> = self.pieces.drain(..).map(Some).collect();
        let (before, sources) = (Source::all(&self.shape), Source::all(shape));
        let known: BTreeMap<_, _> = (before.iter().enumerate())
            .map(|(i, source)| (source.id(), i))
            .collect();
        // The piece on screen of each source, if it had one.
        let last: Vec<Option<usize>> = (sources.iter())
            .map(|source| known.get(&source.id()).copied())
            .collect();
        let fresh: Vec<Option<RoadMesh>> = (sources.par_iter().zip(&last))
            .map(|(source, last)| {
                let kept = last.is_some_and(|i| before[i] == *source);
                (!kept).then(|| source.mesh())
            })
            .collect();
        let table = shape.cover.table();
        let squares = shape.cover.pieces();
        let room = fresh.iter().flatten().map(Piece::bytes).sum::<u64>()
            + Batch::room(&table)
            + Batch::room(squares);
        let source = terrain.upload_buffer(device, staging, room)?;
        let mut batch = Batch::new(device, list, staging, source)?;
        for (mesh, last) in fresh.into_iter().zip(last) {
            let old = last.and_then(|i| old[i].take());
            let piece = match mesh {
                Some(mesh) => Piece::upload(mesh, old, &mut batch)?,
                None => old.expect("each source has a piece of its own"),
            };
            self.pieces.push(piece);
        }
        let read = D3D12_RESOURCE_STATE_NON_PIXEL_SHADER_RESOURCE;
        let [old_table, old_squares] = self.cover.clone().map(Some);
        self.cover[0] = batch.fill(old_table, &table, read)?;
        // Without a square nothing reads them.
        if !squares.is_empty() {
            self.cover[1] = batch.fill(old_squares, squares, read)?;
        }
        drop(batch);
        for piece in old.into_iter().flatten() {
            staging.extend([piece.vertices, piece.indices, piece.sections]);
        }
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
                drew();
                list.DrawIndexedInstanced(seen.end - seen.start, 1, seen.start, 0, 0);
            }
        }
    }
}
