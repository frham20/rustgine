//! Order-independent transparency: the targets and the pass of the transparent surfaces of
//! the models, which are drawn over the lit scene in any order and put together pixel by
//! pixel (`shaders/transparency.hlsli`).

use super::{
    layout::{
        COLOR_RTV, DEPTH_DSV, FRAGMENTS_UAV, REACTIVE_RTV, SAMPLE_STATE, WEIGHTED_RTV, WEIGHTED_SRV,
    },
    shared::Shared,
    targets::Targets,
    world::World,
};
use crate::profiler::memory::Category;
use crate::{
    gpu::*,
    pipeline::{FRAGMENTS_ROOT, REACTIVE_FORMAT, WEIGHTED_FORMATS},
    scene::TransparencyQuality,
};
use std::slice;
use windows::{
    core::Result,
    Win32::Graphics::{
        Direct3D::D3D_PRIMITIVE_TOPOLOGY_TRIANGLELIST, Direct3D12::*, Dxgi::Common::*,
    },
};

/// The bytes of a `Fragment` of `transparency.hlsli`.
const FRAGMENT_BYTES: u32 = 16;

/// The lists of the fragments: the first of each pixel, the pool and its count. They are
/// empty between frames, as the pass that reads them empties them.
struct Lists {
    heads: ID3D12Resource,
    pool: ID3D12Resource,
    count: ID3D12Resource,
}

pub(super) struct GlassTargets {
    sum: ID3D12Resource,
    cover: ID3D12Resource,
    /// What the upscaling takes from the new frame.
    pub(super) reactive: ID3D12Resource,
    /// None for the weighted blend.
    lists: Option<Lists>,
}

unsafe fn target(
    device: &ID3D12Device,
    [width, height]: [u32; 2],
    format: DXGI_FORMAT,
    clear: [f32; 4],
) -> Result<ID3D12Resource> {
    resource(
        device,
        D3D12_HEAP_TYPE_DEFAULT,
        &texture(
            width,
            height,
            format,
            D3D12_RESOURCE_FLAG_ALLOW_RENDER_TARGET,
        ),
        SAMPLE_STATE,
        Some(&D3D12_CLEAR_VALUE {
            Format: format,
            Anonymous: D3D12_CLEAR_VALUE_0 { Color: clear },
        }),
    )
}

const NOTHING: [f32; 4] = [0.0; 4];
/// Of the share that goes through: all of it.
const ALL: [f32; 4] = [1.0; 4];

impl GlassTargets {
    /// Targets for a scene of `size`, whose views go to the heaps of its world. The GPU
    /// must not be reading those of targets that these replace.
    pub(super) unsafe fn new(
        device: &ID3D12Device,
        rtv: &Descriptors,
        srv: &Descriptors,
        size: [u32; 2],
        quality: TransparencyQuality,
    ) -> Result<Self> {
        let [sum_format, cover_format] = WEIGHTED_FORMATS;
        let sum = target(device, size, sum_format, NOTHING)?;
        let cover = target(device, size, cover_format, ALL)?;
        let reactive = target(device, size, REACTIVE_FORMAT, NOTHING)?;
        for (i, weighted) in [&sum, &cover].into_iter().enumerate() {
            device.CreateRenderTargetView(weighted, None, rtv.cpu(WEIGHTED_RTV + i));
            device.CreateShaderResourceView(weighted, None, srv.cpu(WEIGHTED_SRV + i));
        }
        label(&sum, "Transparency: weighted colours", Category::Targets);
        label(
            &cover,
            "Transparency: share that goes through",
            Category::Targets,
        );
        label(
            &reactive,
            "Transparency: what FSR follows",
            Category::Targets,
        );
        device.CreateRenderTargetView(&reactive, None, rtv.cpu(REACTIVE_RTV));
        let lists = if quality.layers() > 0 {
            Some(Lists::new(device, srv, size, quality.room(size))?)
        } else {
            None
        };
        Ok(Self {
            sum,
            cover,
            reactive,
            lists,
        })
    }
}

impl Lists {
    unsafe fn new(
        device: &ID3D12Device,
        srv: &Descriptors,
        [width, height]: [u32; 2],
        room: u32,
    ) -> Result<Self> {
        // A resource starts zeroed, which is an empty list and a count of none.
        let heads = resource(
            device,
            D3D12_HEAP_TYPE_DEFAULT,
            &texture(
                width,
                height,
                DXGI_FORMAT_R32_UINT,
                D3D12_RESOURCE_FLAG_ALLOW_UNORDERED_ACCESS,
            ),
            UAV,
            None,
        )?;
        let storage = |bytes: u64| {
            buffer_with_flags(
                device,
                bytes,
                D3D12_HEAP_TYPE_DEFAULT,
                D3D12_RESOURCE_STATE_COMMON,
                D3D12_RESOURCE_FLAG_ALLOW_UNORDERED_ACCESS,
            )
        };
        let pool = storage(u64::from(room) * u64::from(FRAGMENT_BYTES))?;
        let count = storage(4)?;
        label(
            &heads,
            "Transparency: heads of the lists",
            Category::Targets,
        );
        label(&pool, "Transparency: fragments", Category::Targets);
        device.CreateUnorderedAccessView(&heads, None, None, srv.cpu(FRAGMENTS_UAV));
        let view = |format, elements, stride, flags| D3D12_UNORDERED_ACCESS_VIEW_DESC {
            Format: format,
            ViewDimension: D3D12_UAV_DIMENSION_BUFFER,
            Anonymous: D3D12_UNORDERED_ACCESS_VIEW_DESC_0 {
                Buffer: D3D12_BUFFER_UAV {
                    NumElements: elements,
                    StructureByteStride: stride,
                    Flags: flags,
                    ..Default::default()
                },
            },
        };
        let fragments = view(
            DXGI_FORMAT_UNKNOWN,
            room,
            FRAGMENT_BYTES,
            D3D12_BUFFER_UAV_FLAG_NONE,
        );
        device.CreateUnorderedAccessView(&pool, None, Some(&fragments), srv.cpu(FRAGMENTS_UAV + 1));
        let raw = view(DXGI_FORMAT_R32_TYPELESS, 1, 0, D3D12_BUFFER_UAV_FLAG_RAW);
        device.CreateUnorderedAccessView(&count, None, Some(&raw), srv.cpu(FRAGMENTS_UAV + 2));
        Ok(Self { heads, pool, count })
    }

    /// Lets what comes next see all that was written in the lists.
    unsafe fn barrier(&self, list: &ID3D12GraphicsCommandList) {
        for resource in [&self.heads, &self.pool, &self.count] {
            uav_barrier_of(list, resource);
        }
    }
}

unsafe fn uav_barrier_of(list: &ID3D12GraphicsCommandList, resource: &ID3D12Resource) {
    use std::mem::ManuallyDrop;
    let mut barrier = D3D12_RESOURCE_BARRIER {
        Type: D3D12_RESOURCE_BARRIER_TYPE_UAV,
        Flags: D3D12_RESOURCE_BARRIER_FLAG_NONE,
        Anonymous: D3D12_RESOURCE_BARRIER_0 {
            UAV: ManuallyDrop::new(D3D12_RESOURCE_UAV_BARRIER {
                pResource: ManuallyDrop::new(Some(resource.clone())),
            }),
        },
    };
    list.ResourceBarrier(slice::from_ref(&barrier));
    ManuallyDrop::drop(&mut (*barrier.Anonymous.UAV).pResource);
}

impl World {
    /// Draws the transparent surfaces over the lit scene, whose colour is a render target
    /// and whose depth is written: both are left so. The bindings of the lighting pass are
    /// still there; the root signature, and what it had, are lost.
    pub(super) unsafe fn glass_pass(&self, gpu: &Shared, targets: &Targets) {
        let Some(glass) = &targets.glass else {
            return;
        };
        let list = &gpu.list;
        let [width, height] = targets.size;
        gpu.viewport(width, height);
        let weighted = [&glass.sum, &glass.cover];
        for target in weighted {
            transition(
                list,
                target,
                SAMPLE_STATE,
                D3D12_RESOURCE_STATE_RENDER_TARGET,
            );
        }
        let views = [self.rtv.cpu(WEIGHTED_RTV), self.rtv.cpu(WEIGHTED_RTV + 1)];
        list.ClearRenderTargetView(views[0], &NOTHING, None);
        list.ClearRenderTargetView(views[1], &ALL, None);
        let depth = self.dsv.cpu(DEPTH_DSV);
        list.OMSetRenderTargets(2, Some(views.as_ptr()), false, Some(&depth));
        if glass.lists.is_some() {
            list.SetGraphicsRootDescriptorTable(FRAGMENTS_ROOT, self.srv.gpu(FRAGMENTS_UAV));
        }
        let layered = glass.lists.is_some();
        self.scene
            .scenery
            .glass(list, layered, (&self.scene.models, &self.srv));
        self.scene.models.glass(list, &self.srv, layered);
        for target in weighted {
            transition(
                list,
                target,
                D3D12_RESOURCE_STATE_RENDER_TARGET,
                SAMPLE_STATE,
            );
        }
        if let Some(lists) = &glass.lists {
            lists.barrier(list);
        }

        // Then each pixel puts together what it got.
        transition(
            list,
            &glass.reactive,
            SAMPLE_STATE,
            D3D12_RESOURCE_STATE_RENDER_TARGET,
        );
        let views = [self.rtv.cpu(COLOR_RTV), self.rtv.cpu(REACTIVE_RTV)];
        // Nothing is taken from the new frame where nothing is seen through.
        list.ClearRenderTargetView(views[1], &NOTHING, None);
        list.OMSetRenderTargets(2, Some(views.as_ptr()), false, None);
        let resolve = &gpu.pipes.resolve;
        list.SetGraphicsRootSignature(&resolve.root);
        list.SetGraphicsRoot32BitConstant(0, gpu.transparency.quality.layers(), 0);
        list.SetGraphicsRootDescriptorTable(1, self.srv.gpu(WEIGHTED_SRV));
        list.IASetPrimitiveTopology(D3D_PRIMITIVE_TOPOLOGY_TRIANGLELIST);
        if let Some(lists) = &glass.lists {
            list.SetGraphicsRootDescriptorTable(2, self.srv.gpu(FRAGMENTS_UAV));
            list.SetPipelineState(&resolve.layered);
            drew();
            list.DrawInstanced(3, 1, 0, 0);
            lists.barrier(list);
        } else {
            list.SetPipelineState(&resolve.weighted);
            drew();
            list.DrawInstanced(3, 1, 0, 0);
        }
        transition(
            list,
            &glass.reactive,
            D3D12_RESOURCE_STATE_RENDER_TARGET,
            SAMPLE_STATE,
        );
    }
}
