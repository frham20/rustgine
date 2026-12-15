pub mod alpine;
pub mod brush;
pub mod file;
pub mod floor;
pub mod generator;
mod heightfield;
pub mod history;
pub mod map;
pub mod pick;
pub mod trees;
mod update;
pub mod water;

pub use update::Changes;

use crate::{
    gpu::{buffer, buffer_with_flags, readback_u32, transition, uav_barrier},
    pipeline::{root_descriptor, serialize_signature, shader},
    scene::TerrainLodView,
};
use generator::hydrology::RiverParams;
use glam::Vec2;
use heightfield::{
    root_count, write_node_errors, write_vertices, ERRORS_PER_ROOT, NODES_PER_ROOT, ROOT_CELLS,
};
use map::TerrainMap;
use std::{mem::ManuallyDrop, ptr, slice};
use windows::{
    core::Result,
    Win32::Graphics::{
        Direct3D::D3D_PRIMITIVE_TOPOLOGY_TRIANGLELIST, Direct3D12::*,
        Dxgi::Common::DXGI_FORMAT_R32_UINT,
    },
};

pub use heightfield::MAX_DEPTH;

const UPDATE_THREADS: u32 = 128;
const REDUCE_THREADS: u32 = 64;
// The occupancy bitmap is reduced in blocks, then their totals in one group.
// `ROOT_THREADS` in terrain_lod.hlsl is the number of blocks.
const ROOT_THREADS: u32 = 256;
const BITMAP_WORDS: u32 = REDUCE_THREADS * ROOT_THREADS;
const POOL_CAPACITY: u32 = 32 * BITMAP_WORDS;
// Large maps have more nodes than one row of dispatched groups can initialise.
const INIT_ROW_GROUPS: u32 = 32_768;
const SEAM_CLEAR_THREADS: u32 = 8;
const SEAM_STRIDE_PARAM: u32 = 13;
const INDEX_BYTES: u32 = POOL_CAPACITY * 3 * size_of::<u32>() as u32;
const INDEX: D3D12_RESOURCE_STATES = D3D12_RESOURCE_STATE_INDEX_BUFFER;
const DRAW_OFFSET: u64 = size_of::<D3D12_DISPATCH_ARGUMENTS>() as u64;
const STABLE_OFFSET: u64 = DRAW_OFFSET + size_of::<D3D12_DRAW_INDEXED_ARGUMENTS>() as u64;
const UAV: D3D12_RESOURCE_STATES = D3D12_RESOURCE_STATE_UNORDERED_ACCESS;
const SRV: D3D12_RESOURCE_STATES = D3D12_RESOURCE_STATE_NON_PIXEL_SHADER_RESOURCE;
const INDIRECT: D3D12_RESOURCE_STATES = D3D12_RESOURCE_STATE_INDIRECT_ARGUMENT;
const COPY_SOURCE: D3D12_RESOURCE_STATES = D3D12_RESOURCE_STATE_COPY_SOURCE;

/// What the frame constants need to know about the terrain on screen.
#[derive(Clone, Copy)]
pub struct TerrainConstants {
    pub step_m: f32,
    /// Cells per side, root count, nodes per root and pool capacity.
    pub grid: [u32; 4],
    /// The elevation that the lake, the haze and the material bands start from.
    pub water_level: f32,
    /// UV per metre of the inner and outer landform maps, then the band that
    /// blends them. Reciprocals, as the shader compiler uses for constants.
    pub landforms: [f32; 4],
    /// Centre of the meadow that stays clear of trees, far away if there is none.
    pub clearing: [f32; 2],
    /// The ranges around the map have no look of their own and take after it.
    pub ranges_follow_map: bool,
}

#[derive(Clone, Copy)]
#[repr(u32)]
pub enum Projection {
    Camera,
    Shadow,
}

/// The river settings of `map`, if it has water of its own above the water level.
pub fn hydrology(map: &TerrainMap) -> Option<RiverParams> {
    map.flow.is_some().then_some(map.rivers)
}

// The meadow and the ranges of the preset are recognised here, when a map is
// loaded, and kept while it is edited.
fn constants(map: &TerrainMap, clearing: Option<Vec2>, own_ranges: bool) -> TerrainConstants {
    let half = map.side_m() * 0.5;
    TerrainConstants {
        step_m: map.step_m,
        grid: [
            map.cells,
            root_count(map.cells),
            NODES_PER_ROOT,
            POOL_CAPACITY,
        ],
        water_level: map.water_level,
        landforms: [
            1.0 / map.side_m(),
            1.0 / alpine::outer_span(map.side_m()),
            half - half / 10.0,
            half,
        ],
        clearing: clearing.map_or([1.0e7; 2], |center| center.to_array()),
        ranges_follow_map: !own_ranges,
    }
}

// One per frame slot. The renderer waits for the slot's existing fence before reuse.
pub struct LodFeedback {
    readback: ID3D12Resource,
    generation: Option<u64>,
}

impl LodFeedback {
    pub unsafe fn new(device: &ID3D12Device) -> Result<Self> {
        Ok(Self {
            readback: buffer(
                device,
                4,
                D3D12_HEAP_TYPE_READBACK,
                D3D12_RESOURCE_STATE_COPY_DEST,
            )?,
            generation: None,
        })
    }
}

struct LodPipeline {
    root: ID3D12RootSignature,
    init: ID3D12PipelineState,
    evaluate: ID3D12PipelineState,
    split_offsets: ID3D12PipelineState,
    apply: ID3D12PipelineState,
    reduce_blocks: ID3D12PipelineState,
    reduce_root: ID3D12PipelineState,
    clear_seams: ID3D12PipelineState,
    mark_seams: ID3D12PipelineState,
    resolve_vertices: ID3D12PipelineState,
    dispatch: ID3D12CommandSignature,
    draw: ID3D12CommandSignature,
}

impl LodPipeline {
    unsafe fn new(device: &ID3D12Device) -> Result<Self> {
        let mut params = vec![root_descriptor(D3D12_ROOT_PARAMETER_TYPE_CBV, 0)];
        params.extend(
            [3, 4, 6].map(|register| root_descriptor(D3D12_ROOT_PARAMETER_TYPE_SRV, register)),
        );
        params.extend(
            (0..9).map(|register| root_descriptor(D3D12_ROOT_PARAMETER_TYPE_UAV, register)),
        );
        debug_assert_eq!(params.len(), SEAM_STRIDE_PARAM as usize);
        params.push(D3D12_ROOT_PARAMETER {
            ParameterType: D3D12_ROOT_PARAMETER_TYPE_32BIT_CONSTANTS,
            ShaderVisibility: D3D12_SHADER_VISIBILITY_ALL,
            Anonymous: D3D12_ROOT_PARAMETER_0 {
                Constants: D3D12_ROOT_CONSTANTS {
                    ShaderRegister: 1,
                    RegisterSpace: 0,
                    Num32BitValues: 1,
                },
            },
        });
        let root = serialize_signature(
            device,
            &D3D12_ROOT_SIGNATURE_DESC {
                NumParameters: params.len() as u32,
                pParameters: params.as_ptr(),
                ..Default::default()
            },
        )?;
        let compute = |cs| {
            let mut desc = D3D12_COMPUTE_PIPELINE_STATE_DESC {
                pRootSignature: ManuallyDrop::new(Some(root.clone())),
                CS: cs,
                ..Default::default()
            };
            let result = device.CreateComputePipelineState(&desc);
            ManuallyDrop::drop(&mut desc.pRootSignature);
            result
        };
        let signature = |kind, stride| -> Result<ID3D12CommandSignature> {
            let argument = D3D12_INDIRECT_ARGUMENT_DESC {
                Type: kind,
                ..Default::default()
            };
            let mut signature = None;
            device.CreateCommandSignature(
                &D3D12_COMMAND_SIGNATURE_DESC {
                    ByteStride: stride,
                    NumArgumentDescs: 1,
                    pArgumentDescs: &argument,
                    NodeMask: 0,
                },
                None,
                &mut signature,
            )?;
            Ok(signature.unwrap())
        };
        let init = compute(shader!("terrain_init"))?;
        let evaluate = compute(shader!("terrain_evaluate"))?;
        let split_offsets = compute(shader!("terrain_split_offsets"))?;
        let apply = compute(shader!("terrain_apply"))?;
        let reduce_blocks = compute(shader!("terrain_reduce_blocks"))?;
        let reduce_root = compute(shader!("terrain_reduce_root"))?;
        let clear_seams = compute(shader!("terrain_seam_clear"))?;
        let mark_seams = compute(shader!("terrain_seam_mark"))?;
        let resolve_vertices = compute(shader!("terrain_seam_resolve"))?;
        Ok(Self {
            root,
            init,
            evaluate,
            split_offsets,
            apply,
            reduce_blocks,
            reduce_root,
            clear_seams,
            mark_seams,
            resolve_vertices,
            dispatch: signature(
                D3D12_INDIRECT_ARGUMENT_TYPE_DISPATCH,
                size_of::<D3D12_DISPATCH_ARGUMENTS>() as u32,
            )?,
            draw: signature(
                D3D12_INDIRECT_ARGUMENT_TYPE_DRAW_INDEXED,
                size_of::<D3D12_DRAW_INDEXED_ARGUMENTS>() as u32,
            )?,
        })
    }
}

/// The buffers whose size follows the number of cells.
struct Relief {
    cells: u32,
    node_errors: ID3D12Resource,
    base_vertices: ID3D12Resource,
    edge_constraints: ID3D12Resource,
    resolved_vertices: ID3D12Resource,
    leaf_slots: ID3D12Resource,
}

unsafe fn storage(device: &ID3D12Device, bytes: u64) -> Result<ID3D12Resource> {
    buffer_with_flags(
        device,
        bytes,
        D3D12_HEAP_TYPE_DEFAULT,
        D3D12_RESOURCE_STATE_COMMON,
        D3D12_RESOURCE_FLAG_ALLOW_UNORDERED_ACCESS,
    )
}

impl Relief {
    unsafe fn new(device: &ID3D12Device, cells: u32) -> Result<Self> {
        let samples = u64::from(cells + 1).pow(2);
        let roots = u64::from(root_count(cells));
        Ok(Self {
            cells,
            node_errors: storage(device, roots * u64::from(ERRORS_PER_ROOT) * 4)?,
            base_vertices: storage(device, samples * 16)?,
            edge_constraints: storage(device, samples * 4)?,
            resolved_vertices: storage(device, samples * 16)?,
            leaf_slots: storage(device, roots * u64::from(NODES_PER_ROOT) * 4)?,
        })
    }
}

// Fills a staging buffer in place, so that large maps are not copied twice.
// `target` is in the common state, either new or decayed after its last use.
unsafe fn upload_filled<T>(
    device: &ID3D12Device,
    list: &ID3D12GraphicsCommandList,
    target: &ID3D12Resource,
    len: usize,
    staging: &mut Vec<ID3D12Resource>,
    fill: impl FnOnce(&mut [T]),
) -> Result<()> {
    let bytes = (len * size_of::<T>()) as u64;
    let source = buffer(
        device,
        bytes,
        D3D12_HEAP_TYPE_UPLOAD,
        D3D12_RESOURCE_STATE_GENERIC_READ,
    )?;
    let mut mapped = ptr::null_mut();
    source.Map(0, Some(&D3D12_RANGE::default()), Some(&mut mapped))?;
    // New committed resources are zeroed, so every element is a valid value.
    fill(slice::from_raw_parts_mut(mapped.cast::<T>(), len));
    source.Unmap(0, None);
    list.CopyBufferRegion(target, 0, &source, 0, bytes);
    transition(list, target, D3D12_RESOURCE_STATE_COPY_DEST, SRV);
    staging.push(source);
    Ok(())
}

pub struct Terrain {
    pipeline: LodPipeline,
    relief: Relief,
    indices: ID3D12Resource,
    pool: ID3D12Resource,
    commands: ID3D12Resource,
    occupancy: ID3D12Resource,
    tree: ID3D12Resource,
    arguments: ID3D12Resource,
    /// The map on screen, without the layers that only the tools read.
    map: TerrainMap,
    constants: TerrainConstants,
    /// The meadow that stays clear of trees.
    clearing: Option<Vec2>,
    /// The ranges around the map have a look of their own.
    own_ranges: bool,
    /// The river settings of a map whose hydrology was generated.
    hydrology: Option<RiverParams>,
    initialized: bool,
    /// The relief was edited: refine all the way in the next frame.
    catch_up: bool,
    lod_view: Option<TerrainLodView>,
    generation: u64,
    settled: bool,
}

impl Terrain {
    pub unsafe fn new(
        device: &ID3D12Device,
        list: &ID3D12GraphicsCommandList,
        staging: &mut Vec<ID3D12Resource>,
    ) -> Result<Self> {
        let map = TerrainMap::alpine_lake();
        let mut terrain = Self {
            pipeline: LodPipeline::new(device)?,
            relief: Relief::new(device, map.cells)?,
            indices: storage(device, u64::from(INDEX_BYTES))?,
            // Node IDs by slot, followed by the compact list of occupied slots.
            pool: storage(device, u64::from(POOL_CAPACITY) * 2 * 4)?,
            commands: storage(device, u64::from(POOL_CAPACITY) * 16)?,
            occupancy: storage(
                device,
                u64::from(BITMAP_WORDS + POOL_CAPACITY.div_ceil(UPDATE_THREADS) + 1) * 4,
            )?,
            tree: storage(device, u64::from(3 * BITMAP_WORDS) * 4)?,
            arguments: storage(device, STABLE_OFFSET + 4)?,
            constants: constants(&map, None, false),
            clearing: None,
            own_ranges: false,
            hydrology: None,
            map: TerrainMap {
                heights: Vec::new(),
                flow: None,
                sediment: None,
                trees: Default::default(),
                ..map
            },
            initialized: false,
            catch_up: false,
            lod_view: None,
            generation: 0,
            settled: false,
        };
        terrain.rebuild(device, list, staging, &map)?;
        Ok(terrain)
    }

    /// Replaces the whole terrain with `map`, which may have another size. The
    /// GPU must be idle. Buffers are kept when the number of cells is unchanged.
    pub unsafe fn rebuild(
        &mut self,
        device: &ID3D12Device,
        list: &ID3D12GraphicsCommandList,
        staging: &mut Vec<ID3D12Resource>,
        map: &TerrainMap,
    ) -> Result<()> {
        if self.relief.cells != map.cells {
            self.relief = Relief::new(device, map.cells)?;
        }
        upload_filled(
            device,
            list,
            &self.relief.base_vertices,
            (map.samples() as usize).pow(2),
            staging,
            |vertices| write_vertices(map, vertices),
        )?;
        upload_filled(
            device,
            list,
            &self.relief.node_errors,
            (root_count(map.cells) * ERRORS_PER_ROOT) as usize,
            staging,
            |errors| write_node_errors(map, errors),
        )?;
        self.map.cells = map.cells;
        self.map.step_m = map.step_m;
        self.map.water_level = map.water_level;
        self.map.heights.clone_from(&map.heights);
        self.map.trees.clone_from(&map.trees);
        self.hydrology = hydrology(map);
        self.clearing = alpine::clearing(map);
        self.own_ranges = alpine::has_own_ranges(map);
        self.constants = constants(map, self.clearing, self.own_ranges);
        // Start again from the roots; feedback about the previous map is stale.
        self.initialized = false;
        self.catch_up = false;
        self.restart();
        Ok(())
    }

    /// Goes back to refining, from the mesh on screen, after what it was built
    /// from has changed.
    pub fn restart(&mut self) {
        self.lod_view = None;
        self.settled = false;
    }

    /// Whether `map` has the size, water and relief that are on screen.
    pub fn shows(&self, map: &TerrainMap) -> bool {
        self.map.cells == map.cells
            && self.map.step_m == map.step_m
            && self.map.water_level == map.water_level
            && self.hydrology == hydrology(map)
            && self.map.heights == map.heights
            && self.map.trees == map.trees
    }

    /// Follows an edit of the trees placed by hand. The scenery has to scatter
    /// the forest again where they changed.
    pub fn set_trees(&mut self, trees: &trees::TreeLayer) {
        self.map.trees.clone_from(trees);
    }

    /// The map on screen.
    pub fn map(&self) -> &TerrainMap {
        &self.map
    }

    pub fn constants(&self) -> TerrainConstants {
        self.constants
    }

    pub fn clearing(&self) -> Option<Vec2> {
        self.clearing
    }

    pub fn own_ranges(&self) -> bool {
        self.own_ranges
    }

    pub fn hydrology(&self) -> Option<RiverParams> {
        self.hydrology
    }

    // The scenery samples the map itself, from several threads.
    #[allow(dead_code)]
    pub fn approximate_height(&self, xz: Vec2) -> f32 {
        self.map.height_at(xz)
    }

    pub unsafe fn bind_base_samples(&self, list: &ID3D12GraphicsCommandList, root: u32) {
        list.SetComputeRootShaderResourceView(
            root,
            self.relief.base_vertices.GetGPUVirtualAddress(),
        );
    }

    pub unsafe fn bind_active_surface(
        &self,
        list: &ID3D12GraphicsCommandList,
        leaves: u32,
        vertices: u32,
    ) {
        list.SetComputeRootShaderResourceView(
            leaves,
            self.relief.leaf_slots.GetGPUVirtualAddress(),
        );
        list.SetComputeRootShaderResourceView(
            vertices,
            self.relief.resolved_vertices.GetGPUVirtualAddress(),
        );
    }

    // A single ordered direct queue owns the persistent pool and its reduction tree.
    pub unsafe fn prepare(
        &mut self,
        list: &ID3D12GraphicsCommandList,
        frame: u64,
        view: TerrainLodView,
        feedback: &mut LodFeedback,
    ) -> Result<bool> {
        let same_view = self.lod_view == Some(view);
        if !same_view {
            self.lod_view = Some(view);
            self.generation += 1;
            self.settled = false;
        }
        if feedback.generation.take() == Some(self.generation) && !self.settled {
            self.settled = readback_u32(&feedback.readback)? != 0;
        }
        if !self.settled {
            self.update_mesh(list, frame);
            if same_view {
                transition(list, &self.arguments, INDIRECT, COPY_SOURCE);
                list.CopyBufferRegion(&feedback.readback, 0, &self.arguments, STABLE_OFFSET, 4);
                transition(list, &self.arguments, COPY_SOURCE, INDIRECT);
                feedback.generation = Some(self.generation);
            }
        }
        Ok(!self.settled)
    }

    unsafe fn update_mesh(&mut self, list: &ID3D12GraphicsCommandList, frame: u64) {
        if self.initialized {
            transition(list, &self.indices, INDEX, UAV);
            transition(list, &self.relief.leaf_slots, SRV, UAV);
            transition(list, &self.relief.resolved_vertices, SRV, UAV);
        }
        self.update_lod(list, frame);
        // One pass splits or merges one level. After an edit, run a pass per
        // level so that the new relief shows in this frame.
        if std::mem::take(&mut self.catch_up) {
            for _ in 1..MAX_DEPTH {
                // Each pass reads the slots that marking the seams lists. Only
                // the last mesh needs its edges.
                self.mark_seams(list, false);
                self.update_lod(list, frame);
            }
        }
        self.resolve_vertices(list);
        transition(list, &self.indices, UAV, INDEX);
        transition(list, &self.relief.leaf_slots, UAV, SRV);
        transition(list, &self.relief.resolved_vertices, UAV, SRV);
    }

    unsafe fn update_lod(&mut self, list: &ID3D12GraphicsCommandList, frame: u64) {
        list.SetComputeRootSignature(&self.pipeline.root);
        list.SetComputeRootConstantBufferView(0, frame);
        for (index, resource) in [
            &self.relief.node_errors,
            &self.relief.base_vertices,
            &self.tree,
        ]
        .into_iter()
        .enumerate()
        {
            list.SetComputeRootShaderResourceView(
                index as u32 + 1,
                resource.GetGPUVirtualAddress(),
            );
        }
        for (index, resource) in [
            &self.pool,
            &self.relief.leaf_slots,
            &self.commands,
            &self.occupancy,
            &self.tree,
            &self.arguments,
            &self.relief.edge_constraints,
            &self.relief.resolved_vertices,
            &self.indices,
        ]
        .into_iter()
        .enumerate()
        {
            list.SetComputeRootUnorderedAccessView(
                index as u32 + 4,
                resource.GetGPUVirtualAddress(),
            );
        }
        if !self.initialized {
            list.SetPipelineState(&self.pipeline.init);
            // One thread per node, and at least one per word of the bitmap.
            let nodes = self.constants.grid[1] * NODES_PER_ROOT;
            let groups = nodes.max(BITMAP_WORDS).div_ceil(UPDATE_THREADS);
            list.Dispatch(
                groups.min(INIT_ROW_GROUPS),
                groups.div_ceil(INIT_ROW_GROUPS),
                1,
            );
            uav_barrier(list);
            self.reduce(list);
            self.initialized = true;
        }
        list.SetPipelineState(&self.pipeline.evaluate);
        list.ExecuteIndirect(&self.pipeline.dispatch, 1, &self.arguments, 0, None, 0);
        uav_barrier(list);
        list.SetPipelineState(&self.pipeline.split_offsets);
        list.Dispatch(1, 1, 1);
        uav_barrier(list);
        list.SetPipelineState(&self.pipeline.apply);
        list.ExecuteIndirect(&self.pipeline.dispatch, 1, &self.arguments, 0, None, 0);
        uav_barrier(list);
        transition(list, &self.tree, SRV, UAV);
        transition(list, &self.arguments, INDIRECT, UAV);
        self.reduce(list);
    }

    unsafe fn resolve_vertices(&self, list: &ID3D12GraphicsCommandList) {
        list.SetPipelineState(&self.pipeline.clear_seams);
        let cells = self.relief.cells;
        let groups = (cells + 1).div_ceil(SEAM_CLEAR_THREADS);
        list.Dispatch(groups, groups, 1);
        uav_barrier(list);
        self.mark_seams(list, true);

        list.SetPipelineState(&self.pipeline.resolve_vertices);
        let mut stride = ROOT_CELLS;
        while stride != 0 {
            let groups = (cells / stride + 1).div_ceil(8);
            list.SetComputeRoot32BitConstant(SEAM_STRIDE_PARAM, stride, 0);
            list.Dispatch(groups, groups, 1);
            stride /= 2;
            if stride != 0 {
                uav_barrier(list);
            }
        }
    }

    unsafe fn mark_seams(&self, list: &ID3D12GraphicsCommandList, edges: bool) {
        list.SetPipelineState(&self.pipeline.mark_seams);
        list.SetComputeRoot32BitConstant(SEAM_STRIDE_PARAM, u32::from(edges), 0);
        list.ExecuteIndirect(&self.pipeline.dispatch, 1, &self.arguments, 0, None, 0);
        uav_barrier(list);
    }

    unsafe fn reduce(&self, list: &ID3D12GraphicsCommandList) {
        list.SetPipelineState(&self.pipeline.reduce_blocks);
        list.Dispatch(BITMAP_WORDS / REDUCE_THREADS, 1, 1);
        uav_barrier(list);
        list.SetPipelineState(&self.pipeline.reduce_root);
        list.Dispatch(1, 1, 1);
        uav_barrier(list);
        transition(list, &self.tree, UAV, SRV);
        transition(list, &self.arguments, UAV, INDIRECT);
    }

    pub unsafe fn draw(
        &self,
        list: &ID3D12GraphicsCommandList,
        pipeline: &ID3D12PipelineState,
        projection: Projection,
    ) {
        list.SetPipelineState(pipeline);
        list.SetGraphicsRoot32BitConstant(1, projection as u32, 0);
        for (index, resource) in [&self.relief.leaf_slots, &self.relief.resolved_vertices]
            .into_iter()
            .enumerate()
        {
            list.SetGraphicsRootShaderResourceView(
                index as u32 + 5,
                resource.GetGPUVirtualAddress(),
            );
        }
        list.IASetPrimitiveTopology(D3D_PRIMITIVE_TOPOLOGY_TRIANGLELIST);
        list.IASetIndexBuffer(Some(&D3D12_INDEX_BUFFER_VIEW {
            BufferLocation: self.indices.GetGPUVirtualAddress(),
            SizeInBytes: INDEX_BYTES,
            Format: DXGI_FORMAT_R32_UINT,
        }));
        list.ExecuteIndirect(
            &self.pipeline.draw,
            1,
            &self.arguments,
            DRAW_OFFSET,
            None,
            0,
        );
    }

    pub unsafe fn capture_count(
        &self,
        device: &ID3D12Device,
        list: &ID3D12GraphicsCommandList,
    ) -> Result<ID3D12Resource> {
        let readback = buffer(
            device,
            4,
            D3D12_HEAP_TYPE_READBACK,
            D3D12_RESOURCE_STATE_COPY_DEST,
        )?;
        transition(list, &self.tree, SRV, COPY_SOURCE);
        list.CopyBufferRegion(&readback, 0, &self.tree, 4, 4);
        transition(list, &self.tree, COPY_SOURCE, SRV);
        Ok(readback)
    }
}
