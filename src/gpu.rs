use crate::profiler::memory::{self, Category};
use std::{
    cell::Cell,
    ffi::c_void,
    mem::{size_of_val, ManuallyDrop},
    panic::Location,
    ptr,
};
use windows::{
    core::{Error, Interface, Result},
    Win32::{
        Foundation::{CloseHandle, HANDLE, WAIT_FAILED, WAIT_OBJECT_0},
        Graphics::{Direct3D::ID3DDestructionNotifier, Direct3D12::*, Dxgi::Common::*},
        System::Threading::{CreateEventW, WaitForSingleObject, INFINITE},
    },
};

pub const SCENE_FORMAT: DXGI_FORMAT = DXGI_FORMAT_R16G16B16A16_FLOAT;
/// Of how far the march of each texel of the clouds went.
pub const CLOUD_LIMIT_FORMAT: DXGI_FORMAT = DXGI_FORMAT_R32_FLOAT;
/// Of how far what the marched texels see lies, in km.
pub const CLOUD_DISTANCE_FORMAT: DXGI_FORMAT = DXGI_FORMAT_R16_FLOAT;
pub const GBUFFER_FORMATS: [DXGI_FORMAT; 2] = [
    DXGI_FORMAT_R8G8B8A8_UNORM_SRGB,
    DXGI_FORMAT_R16G16B16A16_FLOAT,
];
/// What the water pass of the scene writes: the normal, the distance and the kind of the water surface.
pub const WATER_FORMAT: DXGI_FORMAT = DXGI_FORMAT_R32G32B32A32_FLOAT;
/// What the waves of the sea moved and how rough they are, beside the water surface.
pub const SEA_FORMAT: DXGI_FORMAT = DXGI_FORMAT_R16G16B16A16_FLOAT;
pub const SDR_FORMAT: DXGI_FORMAT = DXGI_FORMAT_R8G8B8A8_UNORM;
pub const DEPTH_FORMAT: DXGI_FORMAT = DXGI_FORMAT_D32_FLOAT;
/// The states that a resource is in while the GPU writes it with a compute
/// shader, reads it in one, and copies from it.
pub const UAV: D3D12_RESOURCE_STATES = D3D12_RESOURCE_STATE_UNORDERED_ACCESS;
pub const SRV: D3D12_RESOURCE_STATES = D3D12_RESOURCE_STATE_NON_PIXEL_SHADER_RESOURCE;
pub const COPY_SOURCE: D3D12_RESOURCE_STATES = D3D12_RESOURCE_STATE_COPY_SOURCE;
pub const CAMERA_DEPTH_CLEAR: f32 = 0.0;
pub const SHADOW_DEPTH_CLEAR: f32 = 1.0;
pub const SAMPLE: DXGI_SAMPLE_DESC = DXGI_SAMPLE_DESC {
    Count: 1,
    Quality: 0,
};

pub struct Descriptors {
    pub heap: ID3D12DescriptorHeap,
    stride: u32,
}

impl Descriptors {
    pub unsafe fn new(
        device: &ID3D12Device,
        kind: D3D12_DESCRIPTOR_HEAP_TYPE,
        count: u32,
    ) -> Result<Self> {
        Self::create(
            device,
            kind,
            count,
            kind == D3D12_DESCRIPTOR_HEAP_TYPE_CBV_SRV_UAV,
        )
    }

    /// Views of resources that wait to be copied into the heap that the shaders see.
    pub unsafe fn waiting(device: &ID3D12Device, count: u32) -> Result<Self> {
        Self::create(device, D3D12_DESCRIPTOR_HEAP_TYPE_CBV_SRV_UAV, count, false)
    }

    unsafe fn create(
        device: &ID3D12Device,
        kind: D3D12_DESCRIPTOR_HEAP_TYPE,
        count: u32,
        visible: bool,
    ) -> Result<Self> {
        Ok(Self {
            heap: device.CreateDescriptorHeap(&D3D12_DESCRIPTOR_HEAP_DESC {
                Type: kind,
                NumDescriptors: count,
                Flags: if visible {
                    D3D12_DESCRIPTOR_HEAP_FLAG_SHADER_VISIBLE
                } else {
                    D3D12_DESCRIPTOR_HEAP_FLAG_NONE
                },
                NodeMask: 0,
            })?,
            stride: device.GetDescriptorHandleIncrementSize(kind),
        })
    }

    pub unsafe fn cpu(&self, i: usize) -> D3D12_CPU_DESCRIPTOR_HANDLE {
        let mut h = self.heap.GetCPUDescriptorHandleForHeapStart();
        h.ptr += i * self.stride as usize;
        h
    }

    pub unsafe fn gpu(&self, i: usize) -> D3D12_GPU_DESCRIPTOR_HANDLE {
        let mut h = self.heap.GetGPUDescriptorHandleForHeapStart();
        h.ptr += i as u64 * self.stride as u64;
        h
    }
}

pub struct Timeline {
    fence: ID3D12Fence,
    event: HANDLE,
    next: u64,
}

impl Timeline {
    pub unsafe fn new(device: &ID3D12Device) -> Result<Self> {
        Ok(Self {
            fence: device.CreateFence(0, D3D12_FENCE_FLAG_NONE)?,
            event: CreateEventW(None, false, false, None)?,
            next: 1,
        })
    }

    pub unsafe fn signal(&mut self, queue: &ID3D12CommandQueue) -> Result<u64> {
        let value = self.next;
        queue.Signal(&self.fence, value)?;
        self.next += 1;
        Ok(value)
    }

    pub unsafe fn wait(&self, value: u64) -> Result<()> {
        if self.fence.GetCompletedValue() < value {
            self.fence.SetEventOnCompletion(value, self.event)?;
            let result = WaitForSingleObject(self.event, INFINITE);
            if result == WAIT_FAILED {
                return Err(Error::from_win32());
            }
            debug_assert_eq!(result, WAIT_OBJECT_0);
        }
        Ok(())
    }
}

impl Drop for Timeline {
    fn drop(&mut self) {
        unsafe {
            let _ = CloseHandle(self.event);
        }
    }
}

#[track_caller]
pub unsafe fn resource(
    device: &ID3D12Device,
    heap: D3D12_HEAP_TYPE,
    desc: &D3D12_RESOURCE_DESC,
    state: D3D12_RESOURCE_STATES,
    clear: Option<&D3D12_CLEAR_VALUE>,
) -> Result<ID3D12Resource> {
    let props = D3D12_HEAP_PROPERTIES {
        Type: heap,
        CreationNodeMask: 1,
        VisibleNodeMask: 1,
        ..Default::default()
    };
    let mut res = None;
    device.CreateCommittedResource(
        &props,
        D3D12_HEAP_FLAG_NONE,
        desc,
        state,
        clear.map(ptr::from_ref),
        &mut res,
    )?;
    let res = res.unwrap();
    track(device, &res, heap, desc, Location::caller());
    Ok(res)
}

thread_local! {
    static DRAWS: Cell<u32> = const { Cell::new(0) };
}

/// Counts a draw or a dispatch that this thread records, for the profiler.
pub fn drew() {
    DRAWS.set(DRAWS.get().wrapping_add(1));
}

/// The draws and dispatches that this thread has recorded so far.
pub fn draws() -> u32 {
    DRAWS.get()
}

/// What the resources made in a source file are for.
fn category_of(file: &str) -> Category {
    let is = |part: &str| file.contains(part);
    if is("terrain_textures") || is("sampled_texture") || is("ground.rs") {
        Category::Textures
    } else if is("terrain") {
        Category::Terrain
    } else if is("models") {
        Category::Models
    } else if is("forest") || is("grove") || is("grass") {
        Category::Vegetation
    } else if is("inland") || is("map_sync") || is("meshes") || is("ocean") {
        Category::Water
    } else if is("cloud") {
        Category::Sky
    } else if is("targets") || is("upscaler") || is("dof") || is("transparency") {
        Category::Targets
    } else if is("overlay") || is("guides") || is("road_marks") || is("icon_atlas") {
        Category::Interface
    } else {
        Category::Other
    }
}

/// The size and the format of a resource, in words.
fn words(desc: &D3D12_RESOURCE_DESC) -> String {
    if desc.Dimension == D3D12_RESOURCE_DIMENSION_BUFFER {
        return "buffer".into();
    }
    let format = match desc.Format {
        DXGI_FORMAT_R8G8B8A8_UNORM => "RGBA8",
        DXGI_FORMAT_R8G8B8A8_UNORM_SRGB | DXGI_FORMAT_R8G8B8A8_TYPELESS => "RGBA8 sRGB",
        DXGI_FORMAT_R16G16B16A16_FLOAT => "RGBA16F",
        DXGI_FORMAT_R32G32B32A32_FLOAT => "RGBA32F",
        DXGI_FORMAT_R16G16_FLOAT => "RG16F",
        DXGI_FORMAT_R16G16_SNORM => "RG16",
        DXGI_FORMAT_R32_FLOAT => "R32F",
        DXGI_FORMAT_R32_TYPELESS | DXGI_FORMAT_D32_FLOAT => "D32",
        DXGI_FORMAT_R32_UINT => "R32",
        DXGI_FORMAT_R16_FLOAT => "R16F",
        DXGI_FORMAT_R16_UNORM => "R16",
        DXGI_FORMAT_R8_UNORM => "R8",
        DXGI_FORMAT_BC1_UNORM | DXGI_FORMAT_BC1_UNORM_SRGB => "BC1",
        DXGI_FORMAT_BC3_UNORM | DXGI_FORMAT_BC3_UNORM_SRGB => "BC3",
        DXGI_FORMAT_BC4_UNORM => "BC4",
        DXGI_FORMAT_BC5_UNORM => "BC5",
        DXGI_FORMAT_BC7_UNORM | DXGI_FORMAT_BC7_UNORM_SRGB => "BC7",
        _ => "other format",
    };
    let mut words = format!("{} x {}", desc.Width, desc.Height);
    if desc.DepthOrArraySize > 1 {
        words += &format!(" x {}", desc.DepthOrArraySize);
    }
    words += &format!(", {format}");
    if desc.MipLevels > 1 {
        words += &format!(", {} mips", desc.MipLevels);
    }
    words
}

/// Called by Direct3D once a resource is released.
unsafe extern "system" fn released(resource: *mut c_void) {
    memory::remove_resource(resource as usize);
}

/// Tells the profiler of a resource that was made, until it is released.
unsafe fn track(
    device: &ID3D12Device,
    resource: &ID3D12Resource,
    heap: D3D12_HEAP_TYPE,
    desc: &D3D12_RESOURCE_DESC,
    made_at: &Location,
) {
    let Ok(notifier) = resource.cast::<ID3DDestructionNotifier>() else {
        return;
    };
    let address = resource.as_raw() as usize;
    if notifier
        .RegisterDestructionCallback(Some(released), address as *const c_void)
        .is_err()
    {
        return;
    }
    let file = made_at.file().replace('\\', "/");
    let category = if heap == D3D12_HEAP_TYPE_DEFAULT {
        category_of(&file)
    } else {
        Category::System
    };
    let file = file.strip_prefix("src/").unwrap_or(&file);
    memory::add_resource(
        address,
        memory::Resource {
            name: format!("{file}:{}", made_at.line()),
            category,
            bytes: device
                .GetResourceAllocationInfo(0, std::slice::from_ref(desc))
                .SizeInBytes,
            detail: words(desc),
        },
    );
}

/// Gives a resource the name and the category under which the profiler lists it.
pub fn label(resource: &ID3D12Resource, name: &str, category: Category) {
    memory::label(resource.as_raw() as usize, name, category);
}

#[track_caller]
pub unsafe fn buffer(
    device: &ID3D12Device,
    bytes: u64,
    heap: D3D12_HEAP_TYPE,
    state: D3D12_RESOURCE_STATES,
) -> Result<ID3D12Resource> {
    buffer_with_flags(device, bytes, heap, state, D3D12_RESOURCE_FLAG_NONE)
}

#[track_caller]
pub unsafe fn buffer_with_flags(
    device: &ID3D12Device,
    bytes: u64,
    heap: D3D12_HEAP_TYPE,
    state: D3D12_RESOURCE_STATES,
    flags: D3D12_RESOURCE_FLAGS,
) -> Result<ID3D12Resource> {
    resource(
        device,
        heap,
        &D3D12_RESOURCE_DESC {
            Dimension: D3D12_RESOURCE_DIMENSION_BUFFER,
            Width: bytes,
            Height: 1,
            DepthOrArraySize: 1,
            MipLevels: 1,
            SampleDesc: SAMPLE,
            Layout: D3D12_TEXTURE_LAYOUT_ROW_MAJOR,
            Flags: flags,
            ..Default::default()
        },
        state,
        None,
    )
}

pub unsafe fn uav_barrier(list: &ID3D12GraphicsCommandList) {
    list.ResourceBarrier(&[D3D12_RESOURCE_BARRIER {
        Type: D3D12_RESOURCE_BARRIER_TYPE_UAV,
        Anonymous: D3D12_RESOURCE_BARRIER_0 {
            UAV: ManuallyDrop::new(D3D12_RESOURCE_UAV_BARRIER::default()),
        },
        ..Default::default()
    }]);
}

pub fn texture(
    width: u32,
    height: u32,
    format: DXGI_FORMAT,
    flags: D3D12_RESOURCE_FLAGS,
) -> D3D12_RESOURCE_DESC {
    D3D12_RESOURCE_DESC {
        Dimension: D3D12_RESOURCE_DIMENSION_TEXTURE2D,
        Width: width.into(),
        Height: height,
        DepthOrArraySize: 1,
        MipLevels: 1,
        Format: format,
        SampleDesc: SAMPLE,
        Flags: flags,
        ..Default::default()
    }
}

pub fn depth_clear(depth: f32) -> D3D12_CLEAR_VALUE {
    D3D12_CLEAR_VALUE {
        Format: DEPTH_FORMAT,
        Anonymous: D3D12_CLEAR_VALUE_0 {
            DepthStencil: D3D12_DEPTH_STENCIL_VALUE {
                Depth: depth,
                Stencil: 0,
            },
        },
    }
}

// The caller supplies plain repr(C) data and owns a fence-safe upload allocation.
pub unsafe fn upload<T>(buffer: &ID3D12Resource, values: &[T]) -> Result<()> {
    upload_runs(buffer, [bytes_of(values)])
}

/// The memory of `values`, which must have no padding.
pub unsafe fn bytes_of<T>(values: &[T]) -> &[u8] {
    std::slice::from_raw_parts(values.as_ptr().cast(), size_of_val(values))
}

/// Writes runs of bytes one after the other into an upload buffer, so that what is
/// held apart does not have to be joined first.
pub unsafe fn upload_runs<'a>(
    buffer: &ID3D12Resource,
    runs: impl IntoIterator<Item = &'a [u8]>,
) -> Result<()> {
    let mut mapped = ptr::null_mut();
    buffer.Map(0, Some(&D3D12_RANGE::default()), Some(&mut mapped))?;
    let room = buffer.GetDesc().Width as usize;
    let mut written = 0;
    for run in runs {
        debug_assert!(written + run.len() <= room);
        ptr::copy_nonoverlapping(run.as_ptr(), mapped.cast::<u8>().add(written), run.len());
        written += run.len();
    }
    buffer.Unmap(
        0,
        Some(&D3D12_RANGE {
            Begin: 0,
            End: written,
        }),
    );
    Ok(())
}

/// Keep the staging allocation alive until the upload commands finish.
#[track_caller]
pub unsafe fn upload_to_gpu<T>(
    device: &ID3D12Device,
    list: &ID3D12GraphicsCommandList,
    values: &[T],
    final_state: D3D12_RESOURCE_STATES,
    staging_buffers: &mut Vec<ID3D12Resource>,
) -> Result<ID3D12Resource> {
    upload_to_gpu_with_flags(
        device,
        list,
        values,
        final_state,
        D3D12_RESOURCE_FLAG_NONE,
        staging_buffers,
    )
}

#[track_caller]
pub unsafe fn upload_to_gpu_with_flags<T>(
    device: &ID3D12Device,
    list: &ID3D12GraphicsCommandList,
    values: &[T],
    final_state: D3D12_RESOURCE_STATES,
    flags: D3D12_RESOURCE_FLAGS,
    staging_buffers: &mut Vec<ID3D12Resource>,
) -> Result<ID3D12Resource> {
    let bytes = size_of_val(values) as u64;
    let staging = buffer(
        device,
        bytes,
        D3D12_HEAP_TYPE_UPLOAD,
        D3D12_RESOURCE_STATE_GENERIC_READ,
    )?;
    upload(&staging, values)?;
    let gpu = buffer_with_flags(
        device,
        bytes,
        D3D12_HEAP_TYPE_DEFAULT,
        D3D12_RESOURCE_STATE_COMMON,
        flags,
    )?;
    list.CopyBufferRegion(&gpu, 0, &staging, 0, bytes);
    transition(list, &gpu, D3D12_RESOURCE_STATE_COPY_DEST, final_state);
    staging_buffers.push(staging);
    Ok(gpu)
}

pub unsafe fn transition(
    list: &ID3D12GraphicsCommandList,
    res: &ID3D12Resource,
    before: D3D12_RESOURCE_STATES,
    after: D3D12_RESOURCE_STATES,
) {
    transition_level(
        list,
        res,
        D3D12_RESOURCE_BARRIER_ALL_SUBRESOURCES,
        before,
        after,
    );
}

/// The same as `transition`, for one level of a texture with several.
pub unsafe fn transition_level(
    list: &ID3D12GraphicsCommandList,
    res: &ID3D12Resource,
    level: u32,
    before: D3D12_RESOURCE_STATES,
    after: D3D12_RESOURCE_STATES,
) {
    let mut barrier = D3D12_RESOURCE_BARRIER {
        Type: D3D12_RESOURCE_BARRIER_TYPE_TRANSITION,
        Flags: D3D12_RESOURCE_BARRIER_FLAG_NONE,
        Anonymous: D3D12_RESOURCE_BARRIER_0 {
            Transition: ManuallyDrop::new(D3D12_RESOURCE_TRANSITION_BARRIER {
                pResource: ManuallyDrop::new(Some(res.clone())),
                Subresource: level,
                StateBefore: before,
                StateAfter: after,
            }),
        },
    };
    list.ResourceBarrier(std::slice::from_ref(&barrier));
    let transition = &mut *barrier.Anonymous.Transition;
    ManuallyDrop::drop(&mut transition.pResource);
}
