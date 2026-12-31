//! AMD FSR, through the DLLs of the FidelityFX SDK 2.4. They are loaded from the folder of
//! the program when they are there (`tools/fetch_fsr.ps1`), and the upscaler picks the
//! version of FSR that the graphics card can run. The structures are those of
//! `ffx_api.h`, `ffx_api_types.h`, `ffx_api_dx12.h` and `ffx_upscale.h`.

use std::{
    ffi::{c_char, c_void, CStr},
    mem::{size_of, transmute},
    os::windows::ffi::OsStrExt,
    ptr,
    rc::Rc,
};
use windows::{
    core::{s, Interface, PCSTR, PCWSTR},
    Win32::{
        Foundation::HANDLE,
        Graphics::Direct3D12::{ID3D12Device, ID3D12GraphicsCommandList, ID3D12Resource},
        System::LibraryLoader::{GetProcAddress, LoadLibraryExW, LOAD_WITH_ALTERED_SEARCH_PATH},
    },
};

/// The library that the program loads; it loads the upscaler that stands beside it.
const LOADER: &str = "amd_fidelityfx_loader_dx12.dll";
const UPSCALER: &str = "amd_fidelityfx_upscaler_dx12.dll";

// Descriptor types.
const CREATE_UPSCALE: u64 = 0x0001_0000;
const DISPATCH_UPSCALE: u64 = 0x0001_0001;
const CREATE_UPSCALE_VERSION: u64 = 0x0001_000b;
const CREATE_BACKEND_DX12: u64 = 0x0000_0002;
const QUERY_PROVIDER_VERSION: u64 = 6;
/// `FFX_UPSCALER_VERSION`: the API that these structures follow, 4.1.2.
const API_VERSION: u32 = (4 << 22) | (1 << 12) | 2;

// `FfxApiCreateContextUpscaleFlags`.
const HIGH_DYNAMIC_RANGE: u32 = 1 << 0;
const DEPTH_INVERTED: u32 = 1 << 3;
const DEPTH_INFINITE: u32 = 1 << 4;
const AUTO_EXPOSURE: u32 = 1 << 5;
const DEBUG_CHECKING: u32 = 1 << 7;

#[repr(C)]
struct Header {
    kind: u64,
    next: *mut Header,
}

impl Header {
    fn new(kind: u64) -> Self {
        Self {
            kind,
            next: ptr::null_mut(),
        }
    }
}

#[repr(C)]
#[derive(Clone, Copy)]
struct Size {
    width: u32,
    height: u32,
}

impl From<[u32; 2]> for Size {
    fn from([width, height]: [u32; 2]) -> Self {
        Self { width, height }
    }
}

type Message = unsafe extern "C" fn(kind: u32, message: *const u16);

#[repr(C)]
struct CreateUpscale {
    header: Header,
    flags: u32,
    max_render_size: Size,
    max_upscale_size: Size,
    message: Option<Message>,
}

#[repr(C)]
struct CreateBackend {
    header: Header,
    device: *mut c_void,
}

#[repr(C)]
struct CreateVersion {
    header: Header,
    version: u32,
}

#[repr(C)]
struct ProviderVersion {
    header: Header,
    id: u64,
    name: *const c_char,
}

/// What a resource is to FSR, from `FfxApiSurfaceFormat` and `FfxApiResourceUsage`.
#[derive(Clone, Copy)]
pub(super) enum Role {
    /// The scene, `R16G16B16A16_FLOAT`, readable.
    Color,
    /// The depth of the scene, readable.
    Depth,
    /// The motion, `R16G16_FLOAT`, readable.
    Motion,
    /// Where the new frame counts for more than what was accumulated.
    Reactive,
    /// The upscaled scene, `R16G16B16A16_FLOAT`, writable.
    Output,
}

#[repr(C)]
#[derive(Clone, Copy)]
struct Resource {
    resource: *mut c_void,
    kind: u32,
    format: u32,
    width: u32,
    height: u32,
    depth: u32,
    mip_count: u32,
    flags: u32,
    usage: u32,
    state: u32,
}

impl Resource {
    const NONE: Self = Self {
        resource: ptr::null_mut(),
        kind: 0,
        format: 0,
        width: 0,
        height: 0,
        depth: 0,
        mip_count: 0,
        flags: 0,
        usage: 0,
        state: 0,
    };

    /// A texture that is read while it is a pixel shader resource, or written while it is
    /// an unordered access target.
    fn new(resource: &ID3D12Resource, role: Role, [width, height]: [u32; 2]) -> Self {
        const TEXTURE_2D: u32 = 2;
        const UAV_USAGE: u32 = 1 << 1;
        const DEPTH_USAGE: u32 = 1 << 2;
        const UNORDERED_ACCESS: u32 = 1 << 1;
        const PIXEL_READ: u32 = 1 << 3;
        let (format, usage, state) = match role {
            Role::Color => (4, 0, PIXEL_READ),
            Role::Depth => (28, DEPTH_USAGE, PIXEL_READ),
            Role::Motion => (18, 0, PIXEL_READ),
            Role::Reactive => (25, 0, PIXEL_READ),
            Role::Output => (4, UAV_USAGE, UNORDERED_ACCESS),
        };
        Self {
            resource: resource.as_raw(),
            kind: TEXTURE_2D,
            format,
            width,
            height,
            depth: 1,
            mip_count: 1,
            flags: 0,
            usage,
            state,
        }
    }
}

#[repr(C)]
struct DispatchUpscale {
    header: Header,
    command_list: *mut c_void,
    color: Resource,
    depth: Resource,
    motion_vectors: Resource,
    exposure: Resource,
    reactive: Resource,
    transparency_and_composition: Resource,
    output: Resource,
    jitter_offset: [f32; 2],
    motion_vector_scale: [f32; 2],
    render_size: Size,
    upscale_size: Size,
    enable_sharpening: bool,
    sharpness: f32,
    frame_time_delta: f32,
    pre_exposure: f32,
    reset: bool,
    camera_near: f32,
    camera_far: f32,
    camera_fov_angle_vertical: f32,
    view_space_to_meters: f32,
    flags: u32,
}

const _: () = assert!(size_of::<Resource>() == 48);
const _: () = assert!(size_of::<DispatchUpscale>() == 432);

type CreateContext = unsafe extern "C" fn(*mut *mut c_void, *mut Header, *const c_void) -> u32;
type DestroyContext = unsafe extern "C" fn(*mut *mut c_void, *const c_void) -> u32;
type Query = unsafe extern "C" fn(*mut *mut c_void, *mut Header) -> u32;
type Dispatch = unsafe extern "C" fn(*mut *mut c_void, *const Header) -> u32;

/// The functions of the library.
pub(super) struct Fsr {
    create: CreateContext,
    destroy: DestroyContext,
    query: Query,
    dispatch: Dispatch,
}

impl Fsr {
    /// Loads the library from the folder of the program. It stays loaded.
    pub(super) unsafe fn load() -> Result<Rc<Self>, String> {
        let folder = std::env::current_exe()
            .ok()
            .and_then(|exe| exe.parent().map(ToOwned::to_owned))
            .ok_or("the folder of the program is unknown")?;
        for name in [LOADER, UPSCALER] {
            if !folder.join(name).is_file() {
                return Err(format!(
                    "{name} is not beside the program: run tools/fetch_fsr.ps1 and build again"
                ));
            }
        }
        let path: Vec<u16> = folder
            .join(LOADER)
            .as_os_str()
            .encode_wide()
            .chain([0])
            .collect();
        let module = LoadLibraryExW(
            PCWSTR(path.as_ptr()),
            HANDLE::default(),
            LOAD_WITH_ALTERED_SEARCH_PATH,
        )
        .map_err(|error| format!("{LOADER} did not load: {error}"))?;
        let function = |name: PCSTR| {
            GetProcAddress(module, name).ok_or_else(|| format!("{LOADER} lacks a function"))
        };
        Ok(Rc::new(Self {
            create: transmute::<unsafe extern "system" fn() -> isize, CreateContext>(function(
                s!("ffxCreateContext"),
            )?),
            destroy: transmute::<unsafe extern "system" fn() -> isize, DestroyContext>(function(
                s!("ffxDestroyContext"),
            )?),
            query: transmute::<unsafe extern "system" fn() -> isize, Query>(function(s!(
                "ffxQuery"
            ))?),
            dispatch: transmute::<unsafe extern "system" fn() -> isize, Dispatch>(function(s!(
                "ffxDispatch"
            ))?),
        }))
    }
}

unsafe extern "C" fn message(kind: u32, message: *const u16) {
    if message.is_null() {
        return;
    }
    let length = (0..).take_while(|&i| *message.add(i) != 0).count();
    let text = String::from_utf16_lossy(std::slice::from_raw_parts(message, length));
    let kind = if kind == 0 { "error" } else { "warning" };
    eprintln!("FSR {kind}: {text}");
}

/// What one dispatch reads besides its resources.
pub(super) struct Inputs {
    pub jitter: [f32; 2],
    pub sharpness: f32,
    pub frame_ms: f32,
    /// Whether what was accumulated is of no use: the camera jumped.
    pub reset: bool,
    pub near_m: f32,
    pub fov_radians: f32,
}

/// The upscaler for a scene drawn at one size into a picture of another. It keeps what it
/// accumulates from frame to frame.
pub(super) struct Context {
    fsr: Rc<Fsr>,
    handle: *mut c_void,
    render: [u32; 2],
    output: [u32; 2],
    /// The version of FSR that the graphics card runs, such as "3.1.6".
    pub(super) version: String,
}

impl Context {
    /// The GPU must have nothing to do with a previous context of the same device.
    pub(super) unsafe fn new(
        fsr: Rc<Fsr>,
        device: &ID3D12Device,
        render: [u32; 2],
        output: [u32; 2],
    ) -> Result<Self, String> {
        let mut version = CreateVersion {
            header: Header::new(CREATE_UPSCALE_VERSION),
            version: API_VERSION,
        };
        let mut backend = CreateBackend {
            header: Header::new(CREATE_BACKEND_DX12),
            device: device.as_raw(),
        };
        backend.header.next = &mut version.header;
        let debug = cfg!(debug_assertions);
        let mut upscale = CreateUpscale {
            header: Header::new(CREATE_UPSCALE),
            flags: HIGH_DYNAMIC_RANGE
                | DEPTH_INVERTED
                | DEPTH_INFINITE
                | AUTO_EXPOSURE
                | if debug { DEBUG_CHECKING } else { 0 },
            max_render_size: render.into(),
            max_upscale_size: output.into(),
            message: debug.then_some(message as Message),
        };
        upscale.header.next = &mut backend.header;
        let mut handle = ptr::null_mut();
        let code = (fsr.create)(&mut handle, &mut upscale.header, ptr::null());
        if code != 0 {
            return Err(format!("FSR could not start (error {code})"));
        }
        let mut query = ProviderVersion {
            header: Header::new(QUERY_PROVIDER_VERSION),
            id: 0,
            name: ptr::null(),
        };
        let code = (fsr.query)(&mut handle, &mut query.header);
        let version = if code == 0 && !query.name.is_null() {
            CStr::from_ptr(query.name).to_string_lossy().into_owned()
        } else {
            "?".into()
        };
        Ok(Self {
            fsr,
            handle,
            render,
            output,
            version,
        })
    }

    /// Records the upscaling of `color` into `output`. The inputs are pixel shader
    /// resources and the output is an unordered access target; they stay so. The
    /// descriptor heaps, the root signatures and the pipeline of the list are lost.
    pub(super) unsafe fn dispatch(
        &mut self,
        list: &ID3D12GraphicsCommandList,
        [color, depth, motion, output]: [&ID3D12Resource; 4],
        reactive: Option<&ID3D12Resource>,
        inputs: Inputs,
    ) -> Result<(), String> {
        let [width, height] = self.render;
        let desc = DispatchUpscale {
            header: Header::new(DISPATCH_UPSCALE),
            command_list: list.as_raw(),
            color: Resource::new(color, Role::Color, self.render),
            depth: Resource::new(depth, Role::Depth, self.render),
            motion_vectors: Resource::new(motion, Role::Motion, self.render),
            exposure: Resource::NONE,
            reactive: reactive.map_or(Resource::NONE, |mask| {
                Resource::new(mask, Role::Reactive, self.render)
            }),
            transparency_and_composition: Resource::NONE,
            output: Resource::new(output, Role::Output, self.output),
            jitter_offset: inputs.jitter,
            // The motion is in coordinates of the picture, from 0 to 1.
            motion_vector_scale: [width as f32, height as f32],
            render_size: self.render.into(),
            upscale_size: self.output.into(),
            enable_sharpening: inputs.sharpness > 0.0,
            sharpness: inputs.sharpness,
            frame_time_delta: inputs.frame_ms,
            pre_exposure: 1.0,
            reset: inputs.reset,
            camera_near: inputs.near_m,
            camera_far: f32::MAX,
            camera_fov_angle_vertical: inputs.fov_radians,
            view_space_to_meters: 1.0,
            flags: 0,
        };
        match (self.fsr.dispatch)(&mut self.handle, &desc.header) {
            0 => Ok(()),
            code => Err(format!("FSR could not upscale (error {code})")),
        }
    }
}

impl Drop for Context {
    /// The GPU must have nothing left to do with it.
    fn drop(&mut self) {
        unsafe {
            (self.fsr.destroy)(&mut self.handle, ptr::null());
        }
    }
}
