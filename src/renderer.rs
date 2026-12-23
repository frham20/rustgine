mod cloud_noise;
mod far_shadows;
mod guides;
mod icon_atlas;
mod imgui;
mod layer;
mod layout;
mod map_sync;
mod models;
mod passes;
mod preview;
mod sampled_texture;
mod scene;
mod scene_view;
mod scenery;
mod targets;
mod terrain_textures;

pub use self::guides::{layout as guide_layout, Guide};
pub use self::icon_atlas::{icon_texture, SIZE as ICON_ATLAS_SIZE};
pub use self::models::Models;
pub use self::preview::{preview_texture, ModelPreview, Preview, TreePreview};
pub use self::scene_view::{view_texture, SceneView};
use self::{
    imgui::Overlay,
    layer::Layer,
    layout::{
        BUFFER_COUNT, CLOUD_NOISE_SRV, CLOUD_SHADOW_RTV, CLOUD_SHADOW_SIZE, CLOUD_SHADOW_SRV,
        DETAIL_SLOPES_SRV, IMGUI_SRV, PREVIEW_DSV, PREVIEW_RTV, SAMPLE_STATE, TERRAIN_TEXTURES_SRV,
        UNUSED_SRV,
    },
    map_sync::MapSync,
    preview::Previewer,
    scene::RenderScene,
    scene_view::ViewTarget,
    targets::{create_cloud_target, create_shadow, Targets},
};
use crate::{
    atmosphere::Atmosphere,
    camera::Camera,
    capture::{Readback, SceneTimer},
    clouds::{CloudSettings, Drift},
    display::{
        choose_device, supports_mesh_shaders, supports_tearing, windows_white_nits, HdrLevels,
        HdrSettings, Output, DEFAULT_WHITE_NITS, FALLBACK_WHITE_NITS,
    },
    gpu::*,
    grass::{Grass, GrassSettings},
    pipeline::Pipelines,
    scene::{
        Animation, CloudQuality, Effects, Frame, GodRaySettings, LookSettings, SceneOptions,
        WaterSettings, SHADOW_CASCADES,
    },
    terrain::LodFeedback,
    AppResult,
};
use dear_imgui_rs::{render::SynchronousRendererConsumer, Context};
use std::{mem::size_of, path::Path, slice};
use windows::{
    core::{Error, Interface, Result},
    Win32::{
        Foundation::{E_FAIL, HWND},
        Graphics::{
            Direct3D12::*,
            Dxgi::{Common::*, *},
        },
    },
};

/// A rectangle of pixels, `[left, top, right, bottom]`, at a luminance.
#[derive(Clone, Copy)]
pub struct CalibrationPatch {
    pub rect: [i32; 4],
    pub nits: f32,
}

pub const SHADOW_MAP_SIZES: [(u32, &str); 4] = [
    (512, "512 x 512"),
    (1024, "1024 x 1024"),
    (2048, "2048 x 2048"),
    (4096, "4096 x 4096"),
];
const DEFAULT_SHADOW_SIZE: u32 = SHADOW_MAP_SIZES[2].0;
const WIREFRAME_BACKGROUND: [f32; 4] = [0.006, 0.01, 0.016, 1.0];

#[derive(Clone, Copy, Default, PartialEq, Eq)]
pub enum RenderMode {
    #[default]
    Normal,
    WireframeOverlay,
    WireframeOnly,
}

impl RenderMode {
    pub fn next(self) -> Self {
        match self {
            Self::Normal => Self::WireframeOverlay,
            Self::WireframeOverlay => Self::WireframeOnly,
            Self::WireframeOnly => Self::Normal,
        }
    }
}

/// What the window shows of the frames.
#[derive(Clone, Copy, PartialEq, Eq)]
pub enum Surface {
    /// The frames are all that the window shows.
    Window,
    /// The frames are a layer under the interface of another renderer.
    UnderInterface,
}

struct FrameSlot {
    allocator: ID3D12CommandAllocator,
    constants: ID3D12Resource,
    lod_feedback: LodFeedback,
    fence_value: u64,
    overlay_mesh: Option<ID3D12Resource>,
    overlay_staging: Vec<ID3D12Resource>,
    /// The lines of the editor's guides, as the view draws them.
    guides: ID3D12Resource,
}

pub struct Renderer {
    factory: IDXGIFactory4,
    device: ID3D12Device,
    queue: ID3D12CommandQueue,
    swap: IDXGISwapChain3,
    swap_flags: DXGI_SWAP_CHAIN_FLAG,
    /// Keeps the swap chain on screen for `Surface::UnderInterface`.
    _layer: Option<Layer>,
    list: ID3D12GraphicsCommandList,
    timeline: Timeline,
    slots: Vec<FrameSlot>,
    rtv: Descriptors,
    dsv: Descriptors,
    srv: Descriptors,
    targets: Option<Targets>,
    shadow: ID3D12Resource,
    cloud_shadow: ID3D12Resource,
    cloud_quality: CloudQuality,
    god_rays: GodRaySettings,
    effects: Effects,
    /// How many lights that mattered the last frame left out.
    lights_skipped: usize,
    clouds: CloudSettings,
    cloud_drift: Drift,
    water: WaterSettings,
    look: LookSettings,
    shadow_size: u32,
    scenery_shadows_valid: bool,
    far_shadows: far_shadows::FarShadows,
    pub last_gpu_ms: [f64; 10],
    pub last_record_ms: f64,
    /// Whether `RG_MEASURE` is set: the frames are timed, and wait for the GPU.
    measuring: bool,
    map_sync: MapSync,
    overlay: Overlay,
    _terrain_textures: ID3D12Resource,
    _detail_slopes: ID3D12Resource,
    _cloud_noise: ID3D12Resource,
    _icons: ID3D12Resource,
    pipes: Pipelines,
    scene: RenderScene,
    /// The image of the scene that the editor shows in a panel.
    view: Option<ViewTarget>,
    /// What draws the previews of the Trees and Models workspaces.
    preview: Previewer,
    width: u32,
    height: u32,
    output: Output,
    requested_output: Output,
    force_sdr: bool,
    /// What the user set in the HDR calibration.
    hdr: HdrSettings,
    /// The white that the HDR output uses until the user sets another.
    white_default: f32,
    /// Whether that white is the one that Windows gives to SDR content.
    follow_windows_white: bool,
    /// The patches of the calibration, drawn over the interface in nits, for
    /// the next frame only.
    calibration: Vec<CalibrationPatch>,
    debug_queue: Option<ID3D12InfoQueue>,
}

impl Renderer {
    pub unsafe fn new(
        hwnd: HWND,
        [width, height]: [u32; 2],
        warp: bool,
        force_sdr: bool,
        options: SceneOptions,
        surface: Surface,
        imgui: &mut Context,
    ) -> Result<Self> {
        let mut debug: Option<ID3D12Debug> = None;
        if cfg!(debug_assertions) {
            if D3D12GetDebugInterface(&mut debug).is_ok() {
                debug.as_ref().unwrap().EnableDebugLayer();
                println!("D3D12 debug layer enabled");
            } else {
                eprintln!("D3D12 debug layer unavailable (Windows Graphics Tools)");
            }
        }
        let factory: IDXGIFactory4 = CreateDXGIFactory2(DXGI_CREATE_FACTORY_FLAGS(0))?;
        let device = choose_device(&factory, warp)?;
        let map_sync = MapSync::new(&device)?;
        let grass_path = options.grass_path.resolve(supports_mesh_shaders(&device))?;
        let queue: ID3D12CommandQueue =
            device.CreateCommandQueue(&D3D12_COMMAND_QUEUE_DESC::default())?;
        // A composed layer cannot tear.
        let swap_flags = if surface == Surface::Window && supports_tearing(&factory) {
            DXGI_SWAP_CHAIN_FLAG_ALLOW_TEARING
        } else {
            DXGI_SWAP_CHAIN_FLAG(0)
        };
        let desc = DXGI_SWAP_CHAIN_DESC1 {
            Width: width,
            Height: height,
            Format: SDR_FORMAT,
            SampleDesc: SAMPLE,
            BufferUsage: DXGI_USAGE_RENDER_TARGET_OUTPUT,
            BufferCount: BUFFER_COUNT as u32,
            SwapEffect: DXGI_SWAP_EFFECT_FLIP_DISCARD,
            Scaling: DXGI_SCALING_STRETCH,
            AlphaMode: DXGI_ALPHA_MODE_IGNORE,
            Flags: swap_flags.0 as u32,
            ..Default::default()
        };
        let (swap, layer) = match surface {
            Surface::Window => {
                let swap = factory.CreateSwapChainForHwnd(&queue, hwnd, &desc, None, None)?;
                factory.MakeWindowAssociation(hwnd, DXGI_MWA_NO_ALT_ENTER)?;
                (swap, None)
            }
            Surface::UnderInterface => {
                let swap = factory.CreateSwapChainForComposition(&queue, &desc, None)?;
                let layer = Layer::new(hwnd, &swap)?;
                (swap, Some(layer))
            }
        };
        let swap = swap.cast()?;
        let rtv = Descriptors::new(
            &device,
            D3D12_DESCRIPTOR_HEAP_TYPE_RTV,
            PREVIEW_RTV as u32 + 1,
        )?;
        let dsv = Descriptors::new(
            &device,
            D3D12_DESCRIPTOR_HEAP_TYPE_DSV,
            PREVIEW_DSV as u32 + 1,
        )?;
        let srv = Descriptors::new(
            &device,
            D3D12_DESCRIPTOR_HEAP_TYPE_CBV_SRV_UAV,
            (IMGUI_SRV + imgui::TEXTURE_SLOTS) as u32,
        )?;
        let mut slots = Vec::new();
        let bytes = size_of::<Frame>()
            .next_multiple_of(D3D12_CONSTANT_BUFFER_DATA_PLACEMENT_ALIGNMENT as usize);
        for _ in 0..BUFFER_COUNT {
            slots.push(FrameSlot {
                lod_feedback: LodFeedback::new(&device)?,
                allocator: device.CreateCommandAllocator(D3D12_COMMAND_LIST_TYPE_DIRECT)?,
                constants: buffer(
                    &device,
                    bytes as u64,
                    D3D12_HEAP_TYPE_UPLOAD,
                    D3D12_RESOURCE_STATE_GENERIC_READ,
                )?,
                fence_value: 0,
                overlay_mesh: None,
                overlay_staging: Vec::new(),
                guides: guides::vertex_buffer(&device)?,
            });
        }
        let list: ID3D12GraphicsCommandList = device.CreateCommandList(
            0,
            D3D12_COMMAND_LIST_TYPE_DIRECT,
            &slots[0].allocator,
            None,
        )?;
        let (pipes, scene_pipelines) = Pipelines::new(&device, grass_path)?;
        let mut staging = Vec::new();
        let noise = cloud_noise::load(&device, &list, srv.cpu(CLOUD_NOISE_SRV), &mut staging)?;
        let terrain_textures = terrain_textures::load(
            &device,
            &list,
            srv.cpu(TERRAIN_TEXTURES_SRV),
            &mut staging,
            terrain_textures::ALBEDO,
        )?;
        let detail_slopes = terrain_textures::load(
            &device,
            &list,
            srv.cpu(DETAIL_SLOPES_SRV),
            &mut staging,
            terrain_textures::DETAIL_SLOPES,
        )?;
        let scene = RenderScene::new(
            &device,
            &list,
            &pipes.root,
            scene_pipelines,
            slots.len(),
            options,
            &srv,
            &mut staging,
        )?;
        println!("Grass path: {grass_path}");
        let shadow = create_shadow(&device, &dsv, &srv, DEFAULT_SHADOW_SIZE, SHADOW_CASCADES)?;
        let cloud_shadow = resource(
            &device,
            D3D12_HEAP_TYPE_DEFAULT,
            &texture(
                CLOUD_SHADOW_SIZE,
                CLOUD_SHADOW_SIZE,
                DXGI_FORMAT_R8_UNORM,
                D3D12_RESOURCE_FLAG_ALLOW_RENDER_TARGET,
            ),
            SAMPLE_STATE,
            None,
        )?;
        device.CreateRenderTargetView(&cloud_shadow, None, rtv.cpu(CLOUD_SHADOW_RTV));
        device.CreateShaderResourceView(&cloud_shadow, None, srv.cpu(CLOUD_SHADOW_SRV));
        device.CreateShaderResourceView(
            None,
            Some(&D3D12_SHADER_RESOURCE_VIEW_DESC {
                Format: DXGI_FORMAT_R8G8B8A8_UNORM,
                ViewDimension: D3D12_SRV_DIMENSION_TEXTURE2D,
                Shader4ComponentMapping: D3D12_DEFAULT_SHADER_4_COMPONENT_MAPPING,
                Anonymous: D3D12_SHADER_RESOURCE_VIEW_DESC_0 {
                    Texture2D: D3D12_TEX2D_SRV {
                        MipLevels: 1,
                        ..Default::default()
                    },
                },
            }),
            srv.cpu(UNUSED_SRV),
        );
        let overlay = Overlay::new(&device, imgui, IMGUI_SRV)?;
        let icons = icon_atlas::load(
            &device,
            &list,
            overlay.user_descriptor(&srv, imgui::ICON_SLOT),
            &mut staging,
        )?;
        let preview = Previewer::new(&device)?;
        list.Close()?;
        let mut timeline = Timeline::new(&device)?;
        queue.ExecuteCommandLists(&[Some(list.cast()?)]);
        let upload_done = timeline.signal(&queue)?;
        timeline.wait(upload_done)?;
        drop(staging);
        let debug_queue = if debug.is_some() {
            device.cast().ok()
        } else {
            None
        };
        let mut renderer = Self {
            device,
            factory,
            queue,
            swap,
            swap_flags,
            _layer: layer,
            list,
            timeline,
            slots,
            rtv,
            dsv,
            srv,
            targets: None,
            shadow,
            cloud_shadow,
            cloud_quality: CloudQuality::default(),
            god_rays: GodRaySettings::default(),
            effects: Effects::default(),
            lights_skipped: 0,
            clouds: CloudSettings::default(),
            cloud_drift: Drift::default(),
            water: WaterSettings::default(),
            look: LookSettings::default(),
            shadow_size: DEFAULT_SHADOW_SIZE,
            scenery_shadows_valid: false,
            far_shadows: far_shadows::FarShadows::new(),
            last_gpu_ms: [0.0; 10],
            last_record_ms: 0.0,
            measuring: std::env::var_os("RG_MEASURE").is_some(),
            map_sync,
            overlay,
            _terrain_textures: terrain_textures,
            _detail_slopes: detail_slopes,
            _cloud_noise: noise,
            _icons: icons,
            pipes,
            scene,
            view: None,
            preview,
            width: 0,
            height: 0,
            force_sdr,
            requested_output: Output::SDR,
            output: Output::SDR,
            hdr: HdrSettings::default(),
            white_default: DEFAULT_WHITE_NITS,
            follow_windows_white: false,
            calibration: Vec::new(),
            debug_queue,
        };
        let requested = renderer.display_for(hwnd)?;
        renderer.configure(width, height, requested)?;
        Ok(renderer)
    }

    unsafe fn display_for(&mut self, hwnd: HWND) -> Result<Output> {
        if self.force_sdr {
            return Ok(Output::SDR);
        }
        if !self.factory.IsCurrent().as_bool() {
            self.factory = CreateDXGIFactory2(DXGI_CREATE_FACTORY_FLAGS(0))?;
        }
        Ok(Output::detect(&self.factory, hwnd))
    }

    pub unsafe fn refresh(
        &mut self,
        hwnd: HWND,
        width: u32,
        height: u32,
        check_display: bool,
    ) -> Result<()> {
        let requested = if check_display {
            if self.follow_windows_white {
                self.white_default = windows_white_nits(hwnd).unwrap_or(FALLBACK_WHITE_NITS);
            }
            self.display_for(hwnd)?
        } else {
            self.requested_output
        };
        if (width, height, requested) != (self.width, self.height, self.requested_output) {
            self.configure(width, height, requested)?;
        }
        Ok(())
    }

    unsafe fn configure(&mut self, width: u32, height: u32, requested: Output) -> Result<()> {
        self.idle()?;
        self.targets.take(); // Release every GetBuffer reference before ResizeBuffers.
        let configure_swap = |mode: Output| -> Result<()> {
            self.swap.ResizeBuffers(
                BUFFER_COUNT as u32,
                width,
                height,
                mode.format(),
                self.swap_flags,
            )?;
            mode.apply(&self.swap)
        };
        let mut output = requested;
        if let Err(e) = configure_swap(requested) {
            if !requested.hdr {
                return Err(e);
            }
            eprintln!("scRGB presentation unavailable ({e}). Selecting SDR.");
            output = Output::SDR;
            configure_swap(output)?;
        }
        self.create_targets([width, height])?;
        if self.width == 0 || self.output != output {
            println!(
                "Presentation: {} ({} nits)",
                if output.hdr { "HDR scRGB" } else { "SDR sRGB" },
                output.peak_nits
            );
        }
        (self.width, self.height, self.output, self.requested_output) =
            (width, height, output, requested);
        Ok(())
    }

    /// Creates the targets for a swap chain of the `window` size. The GPU must
    /// be idle.
    unsafe fn create_targets(&mut self, window: [u32; 2]) -> Result<()> {
        self.targets.take();
        self.targets = Some(Targets::new(
            &self.device,
            &self.swap,
            &self.rtv,
            &self.dsv,
            &self.srv,
            self.view.as_ref().map_or(window, |view| view.size),
            self.cloud_quality.resolution_divisor,
        )?);
        Ok(())
    }

    pub fn adjust_grass_distance(&mut self, increase: bool) {
        if let Some(grass) = &mut self.scene.grass {
            grass.adjust_distance(increase);
        }
    }

    pub fn grass_settings(&mut self) -> Option<&mut GrassSettings> {
        self.scene.grass.as_mut().map(|grass| &mut grass.settings)
    }

    /// The models of the entities: which are loaded, and what was drawn of them.
    pub fn models(&mut self) -> &mut Models {
        &mut self.scene.models
    }

    pub fn lights_skipped(&self) -> usize {
        self.lights_skipped
    }

    pub fn effects(&mut self) -> &mut Effects {
        &mut self.effects
    }

    pub fn clouds(&mut self) -> &mut CloudSettings {
        &mut self.clouds
    }

    pub fn water(&mut self) -> &mut WaterSettings {
        &mut self.water
    }

    pub fn look(&mut self) -> &mut LookSettings {
        &mut self.look
    }

    /// Takes the sky of a scene: its look, clouds and god rays. The time of day is
    /// the animation's.
    pub fn set_atmosphere(&mut self, atmosphere: &Atmosphere) {
        self.look = atmosphere.look;
        self.clouds = atmosphere.clouds;
        self.god_rays = atmosphere.god_rays;
        self.effects.clouds = atmosphere.clouds_enabled;
        self.effects.god_rays = atmosphere.god_rays_enabled;
    }

    pub fn cloud_quality(&self) -> CloudQuality {
        self.cloud_quality
    }

    pub unsafe fn set_cloud_quality(&mut self, quality: CloudQuality) -> Result<()> {
        if quality.resolution_divisor != self.cloud_quality.resolution_divisor {
            // The descriptors and old target may still be in use by the GPU.
            self.idle()?;
            let targets = self.targets.as_mut().unwrap();
            targets.clouds = create_cloud_target(
                &self.device,
                &self.rtv,
                &self.srv,
                targets.size,
                quality.resolution_divisor,
            )?;
        }
        self.cloud_quality = quality;
        Ok(())
    }

    pub fn shadow_size(&self) -> u32 {
        self.shadow_size
    }

    pub unsafe fn set_shadow_size(&mut self, size: u32) -> Result<()> {
        if size != self.shadow_size {
            // Both descriptors may be referenced by submitted command lists.
            self.idle()?;
            let layers = SHADOW_CASCADES;
            self.shadow = create_shadow(&self.device, &self.dsv, &self.srv, size, layers)?;
            self.shadow_size = size;
            self.scenery_shadows_valid = false;
            self.far_shadows.redraw();
            println!("Shadow map: {size} x {size}.");
        }
        Ok(())
    }

    /// The editor uses the white that Windows gives to SDR content, as the
    /// desktop does, instead of the fixed one of the runtime.
    pub unsafe fn follow_windows_white(&mut self, hwnd: HWND) {
        self.follow_windows_white = true;
        self.white_default = windows_white_nits(hwnd).unwrap_or(FALLBACK_WHITE_NITS);
    }

    /// How the window is presented now.
    pub fn output(&self) -> Output {
        self.output
    }

    /// What the user set in the HDR calibration.
    pub fn hdr_settings(&mut self) -> &mut HdrSettings {
        &mut self.hdr
    }

    /// The levels in use, and the ones of the display, in that order.
    pub fn hdr_levels(&self) -> (HdrLevels, HdrLevels) {
        let display = HdrSettings::default();
        (
            self.hdr.levels(self.white_default, self.output.peak_nits),
            display.levels(self.white_default, self.output.peak_nits),
        )
    }

    /// Asks for rectangles of pixels at given nits, drawn over the interface of
    /// the next frame, which the interface cannot show, since its colours stop at
    /// the white of the paper.
    pub fn show_calibration(&mut self, patches: Vec<CalibrationPatch>) {
        self.calibration = patches;
    }

    pub fn overlay_consumer(&self) -> &SynchronousRendererConsumer {
        self.overlay.consumer()
    }

    pub unsafe fn draw(
        &mut self,
        camera: &Camera,
        animation: Animation,
        exposure: f32,
        mode: RenderMode,
        capture: Option<&Path>,
        fps_hud: [u32; 4],
    ) -> AppResult<()> {
        let i = self.swap.GetCurrentBackBufferIndex() as usize;
        let slot = &mut self.slots[i];
        self.timeline.wait(slot.fence_value)?;
        slot.overlay_staging.clear();
        let timer = capture.map(|_| SceneTimer::new(&self.device)).transpose()?;
        slot.allocator.Reset()?;
        self.list.Reset(&slot.allocator, None)?;
        self.record_scene(
            i,
            camera,
            animation,
            exposure,
            mode,
            fps_hud,
            &[],
            &[],
            timer.as_ref(),
        )?;
        let list = &self.list;
        let targets = self.targets.as_ref().unwrap();
        let back = &targets.back[i];
        transition(
            list,
            back,
            D3D12_RESOURCE_STATE_PRESENT,
            D3D12_RESOURCE_STATE_RENDER_TARGET,
        );
        self.record_output(self.rtv.cpu(i));
        if let Some(timer) = &timer {
            timer.finish(list);
        }
        let readbacks = if capture.is_some() {
            transition(
                list,
                back,
                D3D12_RESOURCE_STATE_RENDER_TARGET,
                D3D12_RESOURCE_STATE_COPY_SOURCE,
            );
            transition(
                list,
                &targets.color,
                SAMPLE_STATE,
                D3D12_RESOURCE_STATE_COPY_SOURCE,
            );
            let scene = Readback::record(&self.device, list, &targets.color)?;
            let display = Readback::record(&self.device, list, back)?;
            let terrain_count = self.scene.terrain.capture_count(&self.device, list)?;
            let grass_counts = self
                .scene
                .grass
                .as_ref()
                .map(|grass| grass.capture_counts(&self.device, list, i))
                .transpose()?
                .flatten();
            transition(
                list,
                &targets.color,
                D3D12_RESOURCE_STATE_COPY_SOURCE,
                SAMPLE_STATE,
            );
            Some((scene, display, terrain_count, grass_counts))
        } else {
            None
        };
        self.present_frame(
            i,
            if capture.is_some() {
                D3D12_RESOURCE_STATE_COPY_SOURCE
            } else {
                D3D12_RESOURCE_STATE_RENDER_TARGET
            },
        )?;
        if let (Some(path), Some((scene, display, terrain_count, grass_counts))) =
            (capture, readbacks)
        {
            self.timeline.wait(self.slots[i].fence_value)?;
            let (peak, count) = scene.scene_peak()?;
            display.write_ppm(path)?;
            println!(
                "Saved {}. Scene-linear RGB peak {peak:.3}, {count} pixels above 1.0.",
                path.display()
            );
            if let Some(timer) = timer {
                let [lod, forest, anchor, grass_generate, shadows, surfaces, grass_ms, clouds, resolve, output] =
                    timer.detail_milliseconds(self.queue.GetTimestampFrequency()?)?;
                let prepare = lod + forest + anchor;
                let scene_ms =
                    prepare + grass_generate + shadows + surfaces + grass_ms + clouds + resolve;
                let triangles = readback_u32(&terrain_count)?;
                println!("Terrain: {triangles} active triangles.");
                let (patches, blades_triangles) = grass_counts
                    .as_ref()
                    .map(|readback| Grass::read_counts(readback))
                    .transpose()?
                    .unwrap_or_default();
                if let Some(grass) = &self.scene.grass {
                    println!("Grass distance: {} m.", grass.draw_distance());
                }
                print!("Grass: {patches} visible patches, {blades_triangles} candidate triangles. GPU: {scene_ms:.3} ms scene");
                let resolve_label = match mode {
                    RenderMode::Normal => "lighting",
                    RenderMode::WireframeOverlay => "lighting + wireframe",
                    RenderMode::WireframeOnly => "wireframe",
                };
                println!(", {grass_ms:.3} ms grass geometry.");
                println!("GPU passes (ms): terrain {prepare:.3}, grass generation {grass_generate:.3}, shadows {shadows:.3}, surfaces {surfaces:.3}, grass {grass_ms:.3}, clouds {clouds:.3}, {resolve_label} {resolve:.3}, output {output:.3}, total {:.3}.", scene_ms + output);
            }
        }
        self.check_debug()?;
        Ok(())
    }

    /// Ends a frame: hands back buffer `i`, left in `state`, to the swap chain,
    /// submits the command list, presents, and records the fence value that the
    /// slot waits for before it is reused.
    unsafe fn present_frame(&mut self, i: usize, state: D3D12_RESOURCE_STATES) -> Result<()> {
        let back = &self.targets.as_ref().unwrap().back[i];
        transition(&self.list, back, state, D3D12_RESOURCE_STATE_PRESENT);
        self.list.Close()?;
        self.queue.ExecuteCommandLists(&[Some(self.list.cast()?)]);
        let present_flags = if self.swap_flags.contains(DXGI_SWAP_CHAIN_FLAG_ALLOW_TEARING) {
            DXGI_PRESENT_ALLOW_TEARING
        } else {
            DXGI_PRESENT(0)
        };
        self.swap.Present(0, present_flags).ok()?;
        self.slots[i].fence_value = self.timeline.signal(&self.queue)?;
        Ok(())
    }

    unsafe fn check_debug(&self) -> Result<()> {
        let Some(info) = &self.debug_queue else {
            return Ok(());
        };
        let mut error = false;
        for i in 0..info.GetNumStoredMessagesAllowedByRetrievalFilter() {
            let mut bytes = 0;
            info.GetMessage(i, None, &mut bytes)?;
            let mut storage = vec![0usize; bytes.div_ceil(size_of::<usize>())];
            let message = storage.as_mut_ptr().cast::<D3D12_MESSAGE>();
            info.GetMessage(i, Some(message), &mut bytes)?;
            let m = &*message;
            if m.Severity.0 <= D3D12_MESSAGE_SEVERITY_WARNING.0 {
                let desc = slice::from_raw_parts(m.pDescription, m.DescriptionByteLength);
                eprintln!(
                    "D3D12 {:?}: {}",
                    m.Severity,
                    String::from_utf8_lossy(desc).trim_end_matches('\0')
                );
                error |= m.Severity.0 <= D3D12_MESSAGE_SEVERITY_ERROR.0;
            }
        }
        info.ClearStoredMessages();
        if error {
            return Err(Error::new(
                E_FAIL,
                "D3D12 validation error (see diagnostic output)",
            ));
        }
        Ok(())
    }

    /// The map on screen.
    pub fn terrain_map(&self) -> &crate::terrain::map::TerrainMap {
        self.scene.terrain.map()
    }

    pub fn forest_size(&self) -> (u32, u32) {
        self.scene.scenery.forest_size()
    }

    pub unsafe fn video_memory(&self) -> Result<(u64, u64)> {
        let luid = self.device.GetAdapterLuid();
        let adapter: IDXGIAdapter3 = self.factory.EnumAdapterByLuid(luid)?;
        let mut info = DXGI_QUERY_VIDEO_MEMORY_INFO::default();
        adapter.QueryVideoMemoryInfo(0, DXGI_MEMORY_SEGMENT_GROUP_LOCAL, &mut info)?;
        Ok((info.CurrentUsage, info.Budget))
    }

    unsafe fn idle(&mut self) -> Result<()> {
        let value = self.timeline.signal(&self.queue)?;
        self.timeline.wait(value)
    }
}

impl Drop for Renderer {
    fn drop(&mut self) {
        unsafe {
            let _ = self.idle();
        }
    }
}
