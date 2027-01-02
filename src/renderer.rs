mod cloud_noise;
mod cloud_noise_data;
mod dof;
mod fsr;
mod grab;
mod grass_looks;
mod ground;
mod guides;
mod icon_atlas;
mod layer;
mod layout;
mod map_sync;
mod models;
mod ocean;
mod overlay;
mod particles;
mod passes;
mod presenter;
mod preview;
mod road_marks;
mod roads;
mod sampled_texture;
mod scene;
mod scene_view;
mod scenery;
mod shadow_cache;
mod shared;
mod targets;
mod terrain_textures;
mod timing;
mod transparency;
mod upscaler;
mod world;

pub use self::grab::{Grabbed, Pixels};
pub use self::guides::{layout as guide_layout, Guide};
pub use self::icon_atlas::{decode as icon_pixels, SIZE as ICON_ATLAS_SIZE};
pub use self::models::{Models, MovingShadow};
pub use self::particles::{EffectFrame, EffectInstance};
pub use self::preview::{Channels, ModelPreview, Preview, TexturePreview, TreePreview};
pub use self::road_marks::{DeckPoint, RoadMark, Stroke};
pub use self::scene_view::{EditorFrame, SceneView};
pub use self::scenery::Forest;
pub use self::world::Stage;
use self::{
    layout::{OVERLAY_SRV, SAMPLE_STATE},
    overlay::Overlay,
    presenter::{Displays, Presenter},
    preview::Previewer,
    shared::Shared,
    timing::{section_milliseconds, Section},
    world::World,
};
use crate::{
    atmosphere::Atmosphere,
    camera::Camera,
    capture::Readback,
    clouds::CloudSettings,
    display::{choose_device, supports_mesh_shaders, HdrLevels, HdrSettings, Output},
    dof::DofSettings,
    gpu::*,
    grass::{Grass, GrassSettings},
    interface::Texture,
    ocean::OceanSettings,
    pipeline::Pipelines,
    profiler,
    scene::{
        Animation, CloudQuality, Effects, LookSettings, SceneOptions, TransparencySettings,
        WaterSettings,
    },
    terrain::{map::TerrainMap, water::Water},
    upscale::UpscaleSettings,
    AppResult,
};
use std::{mem::size_of, path::Path, slice};
use windows::{
    core::{Error, Interface, Result},
    Win32::{
        Foundation::{E_FAIL, HWND},
        Graphics::{Direct3D12::*, Dxgi::*},
    },
};

/// A rectangle of pixels, `[left, top, right, bottom]`, at a luminance.
#[derive(Clone, Copy)]
pub struct CalibrationPatch {
    pub rect: [i32; 4],
    pub nits: f32,
}

/// The windows of the editor beside that of the scene, which the renderer draws in.
pub const SIDE_WINDOWS: usize = 2;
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

/// The copies of a frame of the runtime that is captured, besides the one of the window.
struct SceneCapture {
    /// The scene before it is tone mapped.
    color: Readback,
    grass_counts: Option<ID3D12Resource>,
}

pub struct Renderer {
    displays: Displays,
    gpu: Shared,
    /// The frame slot of the next frame.
    slot: usize,
    /// The map of the scene, whose heaps also hold what the previews and the interface use.
    map: World,
    /// The test patch of the biome editor, while it is shown.
    patch: Option<World>,
    window: Presenter,
    /// The windows of the editor beside that of the scene, while they are open: the Asset
    /// Library, then the Tree Editor.
    sides: [Option<Presenter>; SIDE_WINDOWS],
    /// What the user set in the HDR calibration.
    hdr: HdrSettings,
    /// The patches of the calibration, drawn over the interface in nits, for
    /// the next frame only.
    calibration: Vec<CalibrationPatch>,
    overlay: Overlay,
    _icons: ID3D12Resource,
    /// What draws the previews of the trees and of the models.
    preview: Previewer,
    pub last_gpu_ms: [f64; 10],
    /// The whole of the test patch in the last frame, if it was drawn.
    pub last_patch_ms: f64,
    pub last_record_ms: f64,
    /// Whether `RG_MEASURE` is set: the frames are timed, and wait for the GPU.
    measuring: bool,
    debug_queue: Option<ID3D12InfoQueue>,
}

impl Renderer {
    pub unsafe fn new(
        hwnd: HWND,
        size: [u32; 2],
        warp: bool,
        force_sdr: bool,
        options: SceneOptions,
        surface: Surface,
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
        let grass_path = options.grass_path.resolve(supports_mesh_shaders(&device))?;
        let queue: ID3D12CommandQueue =
            device.CreateCommandQueue(&D3D12_COMMAND_QUEUE_DESC::default())?;
        let mut displays = Displays::new(factory, force_sdr);
        let window = Presenter::new(&device, &queue, &mut displays, hwnd, size, surface)?;
        let debug_queue = if debug.is_some() {
            device.cast().ok()
        } else {
            None
        };
        let srv = world::texture_heap(&device)?;
        let pipes = Pipelines::new(&device, grass_path)?;
        let mut gpu = Shared::new(device, queue, pipes, options, &srv)?;
        let overlay = Overlay::new(&gpu.device, &srv, OVERLAY_SRV)?;
        let icons = gpu.run_now(|gpu, staging| {
            let view = overlay.descriptor(&srv, Texture::Icons);
            icon_atlas::load(&gpu.device, &gpu.list, view, staging)
        })?;
        let preview = Previewer::new(&gpu.device)?;
        let mut map = World::new(&mut gpu, srv, &TerrainMap::default())?;
        map.depth_of_field = true;
        println!("Grass path: {grass_path}");
        Ok(Self {
            displays,
            gpu,
            slot: 0,
            map,
            patch: None,
            window,
            sides: Default::default(),
            hdr: HdrSettings::default(),
            calibration: Vec::new(),
            overlay,
            _icons: icons,
            preview,
            last_gpu_ms: [0.0; 10],
            last_patch_ms: 0.0,
            last_record_ms: 0.0,
            measuring: std::env::var_os("RG_MEASURE").is_some(),
            debug_queue,
        })
    }

    /// Makes the frames of the main window match its size, and its display if
    /// `check_display` is set.
    pub unsafe fn refresh(&mut self, size: [u32; 2], check_display: bool) -> Result<()> {
        Self::follow(
            &mut self.displays,
            &mut self.gpu,
            &mut self.window,
            size,
            check_display,
        )
    }

    /// The same for a window beside that of the scene, if it is open.
    pub unsafe fn refresh_side(
        &mut self,
        side: usize,
        size: [u32; 2],
        check_display: bool,
    ) -> Result<()> {
        let Some(window) = &mut self.sides[side] else {
            return Ok(());
        };
        Self::follow(
            &mut self.displays,
            &mut self.gpu,
            window,
            size,
            check_display,
        )
    }

    unsafe fn follow(
        displays: &mut Displays,
        gpu: &mut Shared,
        window: &mut Presenter,
        size: [u32; 2],
        check_display: bool,
    ) -> Result<()> {
        let requested = if check_display {
            window.look(displays)?
        } else {
            window.requested()
        };
        if (size, requested) != (window.size, window.requested()) {
            gpu.idle()?;
            window.configure(&gpu.device, size, requested)?;
        }
        Ok(())
    }

    /// Starts to draw in a window beside that of the scene, under its interface.
    pub unsafe fn open_side(&mut self, side: usize, hwnd: HWND, size: [u32; 2]) -> Result<()> {
        self.close_side(side)?;
        self.sides[side] = Some(Presenter::new(
            &self.gpu.device,
            &self.gpu.queue,
            &mut self.displays,
            hwnd,
            size,
            Surface::UnderInterface,
        )?);
        Ok(())
    }

    /// Lets go of that window.
    pub unsafe fn close_side(&mut self, side: usize) -> Result<()> {
        if self.sides[side].is_some() {
            self.gpu.idle()?;
            self.sides[side] = None;
        }
        Ok(())
    }

    /// The map of the scene, to change it.
    pub fn map(&mut self) -> Stage<'_> {
        Stage {
            gpu: &mut self.gpu,
            world: &mut self.map,
        }
    }

    /// The test patch of the biome editor, to change it, while there is one.
    pub fn patch(&mut self) -> Option<Stage<'_>> {
        let world = self.patch.as_mut()?;
        Some(Stage {
            gpu: &mut self.gpu,
            world,
        })
    }

    /// Makes the world of the test patch. Its trees come with the first `update_ground`.
    pub unsafe fn open_patch(&mut self, map: &TerrainMap) -> Result<()> {
        let mut bare = map.clone();
        for biome in bare.ground.biomes.iter_mut().flatten() {
            biome.trees.clear();
            biome.undergrowth.clear();
        }
        let heap = world::texture_heap(&self.gpu.device)?;
        self.patch = Some(World::new(&mut self.gpu, heap, &bare)?);
        Ok(())
    }

    /// Frees that world.
    pub unsafe fn close_patch(&mut self) -> Result<()> {
        if self.patch.is_some() {
            self.gpu.idle()?;
            self.patch = None;
        }
        Ok(())
    }

    pub fn adjust_grass_distance(&mut self, increase: bool) {
        if let Some(grass) = &mut self.map.scene.grass {
            grass.adjust_distance(increase);
        }
    }

    pub fn grass_settings(&mut self) -> Option<&mut GrassSettings> {
        self.map
            .scene
            .grass
            .as_mut()
            .map(|grass| &mut grass.settings)
    }

    /// The models of the entities: which are loaded, and what was drawn of them.
    pub fn models(&mut self) -> &mut Models {
        &mut self.map.scene.models
    }

    /// The models of the entities, the copies of the forest of the scene and the water of
    /// its lakes and rivers, which Play looks at together.
    pub fn models_forest_and_water(&mut self) -> (&mut Models, Forest<'_>, Option<&Water>) {
        let scene = &mut self.map.scene;
        let forest = Forest {
            landscape: &scene.scenery,
            map: scene.terrain.map(),
        };
        (&mut scene.models, forest, scene.water.as_deref())
    }

    /// The models of the map and, while there is one, those of the test patch: each has
    /// its own.
    pub fn models_of_worlds(&mut self) -> (&mut Models, Option<&mut Models>) {
        let patch = self.patch.as_mut().map(|world| &mut world.scene.models);
        (&mut self.map.scene.models, patch)
    }

    pub fn lights_skipped(&self) -> usize {
        self.map.lights_skipped
    }

    pub fn effects(&mut self) -> &mut Effects {
        &mut self.gpu.effects
    }

    pub fn clouds(&mut self) -> &mut CloudSettings {
        &mut self.gpu.clouds
    }

    pub fn water(&mut self) -> &mut WaterSettings {
        &mut self.gpu.water
    }

    pub fn transparency(&self) -> TransparencySettings {
        self.gpu.transparency
    }

    pub unsafe fn set_transparency(&mut self, settings: TransparencySettings) -> Result<()> {
        if settings != self.gpu.transparency {
            // The targets are dropped, and made again by the next frame that needs them,
            // once the GPU has done with them.
            self.gpu.idle()?;
            for world in [Some(&mut self.map), self.patch.as_mut()]
                .into_iter()
                .flatten()
            {
                if let Some(targets) = &mut world.targets {
                    targets.glass = None;
                }
            }
        }
        self.gpu.transparency = settings;
        Ok(())
    }

    pub fn look(&mut self) -> &mut LookSettings {
        &mut self.gpu.look
    }

    /// The waves of the open sea.
    pub fn ocean(&mut self) -> &mut OceanSettings {
        &mut self.gpu.ocean
    }

    /// The depth of field of the view of the map.
    pub fn dof(&mut self) -> &mut DofSettings {
        &mut self.gpu.dof
    }

    /// Takes the sky of a scene: the place of the Sun, its look, clouds and
    /// god rays.
    pub fn set_atmosphere(&mut self, atmosphere: &Atmosphere) {
        self.gpu.look = atmosphere.look;
        self.gpu.clouds = atmosphere.clouds;
        self.gpu.god_rays = atmosphere.god_rays;
        self.gpu.effects.clouds = atmosphere.clouds_enabled;
        self.gpu.effects.god_rays = atmosphere.god_rays_enabled;
        self.gpu.ocean = atmosphere.ocean;
    }

    pub fn cloud_quality(&self) -> CloudQuality {
        self.gpu.cloud_quality
    }

    pub unsafe fn set_cloud_quality(&mut self, quality: CloudQuality) -> Result<()> {
        let divisor = quality.resolution_divisor;
        if divisor != self.gpu.cloud_quality.resolution_divisor {
            // The descriptors and old target may still be in use by the GPU.
            self.gpu.idle()?;
            for world in [Some(&mut self.map), self.patch.as_mut()]
                .into_iter()
                .flatten()
            {
                world.resize_clouds(&self.gpu, divisor)?;
            }
        }
        self.gpu.cloud_quality = quality;
        Ok(())
    }

    /// How many of its own quads each level of the ground reaches from the camera. The
    /// least is `Lod::MIN_DETAIL`.
    pub fn terrain_detail(&mut self) -> &mut u32 {
        &mut self.gpu.terrain_detail
    }

    /// The upscaling that the next frames ask for.
    pub fn upscaling(&mut self) -> &mut UpscaleSettings {
        &mut self.gpu.upscale
    }

    /// Why there is no upscaling to be had, if so.
    pub fn upscaling_missing(&self) -> Option<&str> {
        (self.gpu.upscaler.is_none()).then_some(self.gpu.upscaler_missing.as_str())
    }

    /// The version of FSR that upscales the scene and the size at which it is drawn, while
    /// it is upscaled.
    pub fn upscaled(&self) -> Option<(&str, [u32; 2])> {
        let upscaling = self.map.upscaling.as_ref()?;
        Some((upscaling.version(), upscaling.render))
    }

    pub fn shadow_size(&self) -> u32 {
        self.gpu.shadow_size
    }

    pub unsafe fn set_shadow_size(&mut self, size: u32) -> Result<()> {
        if size != self.gpu.shadow_size {
            // Both descriptors may be referenced by submitted command lists.
            self.gpu.idle()?;
            for world in [Some(&mut self.map), self.patch.as_mut()]
                .into_iter()
                .flatten()
            {
                world.resize_shadow(&self.gpu, size)?;
            }
            self.gpu.shadow_size = size;
            println!("Shadow map: {size} x {size}.");
        }
        Ok(())
    }

    /// The editor uses the white that Windows gives to SDR content, as the
    /// desktop does, instead of the fixed one of the runtime.
    pub unsafe fn follow_windows_white(&mut self) -> Result<()> {
        self.displays.follow_white = true;
        self.window.look(&mut self.displays).map(drop)
    }

    /// How the main window is presented now.
    pub fn output(&self) -> Output {
        self.window.output
    }

    /// What the user set in the HDR calibration.
    pub fn hdr_settings(&mut self) -> &mut HdrSettings {
        &mut self.hdr
    }

    /// The levels in use in the main window, and the ones of its display, in that order.
    pub fn hdr_levels(&self) -> (HdrLevels, HdrLevels) {
        (
            self.window.levels(self.hdr),
            self.window.levels(HdrSettings::default()),
        )
    }

    /// Asks for rectangles of pixels at given nits, drawn until this is called again,
    /// which the interface cannot show, since its colours stop at the white of the
    /// paper.
    pub fn show_calibration(&mut self, patches: Vec<CalibrationPatch>) {
        self.calibration = patches;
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
        self.map.fit_targets(&mut self.gpu, self.window.size)?;
        let i = self.begin_frame(capture.is_some())?;
        let display = self.window.display(self.hdr);
        let view_zone = self.gpu.timing.zone(&self.gpu.list, "View");
        self.map.record_scene(
            &self.gpu,
            i,
            display,
            camera,
            animation,
            exposure,
            mode,
            fps_hud,
            &[],
            &[],
            Default::default(),
        )?;
        let (device, list) = (&self.gpu.device, &self.gpu.list);
        let target = self.window.begin(list);
        self.map.record_output(&self.gpu, display.hdr, target);
        self.gpu.timing.stop(list, Section::Picture);
        drop(view_zone);
        let scene = match capture {
            Some(_) => Some(self.record_scene_capture(i)?),
            None => None,
        };
        let shown = self.window.finish(device, list, capture.is_some())?;
        self.submit_frame()?;
        self.window.present()?;
        self.end_frame(i)?;
        if let (Some(path), Some(scene), Some(shown)) = (capture, scene, shown) {
            self.gpu.timeline.wait(self.gpu.slots[i].fence_value)?;
            let (peak, count) = scene.color.scene_peak()?;
            shown.write_ppm(path)?;
            println!(
                "Saved {}. Scene-linear RGB peak {peak:.3}, {count} pixels above 1.0.",
                path.display()
            );
            let times = self.collect_sections(i)?[0];
            self.report(times, scene.grass_counts.as_ref(), mode)?;
        }
        self.check_debug()?;
        Ok(())
    }

    /// Records the copies of the scene that a capture reports on.
    unsafe fn record_scene_capture(&self, i: usize) -> Result<SceneCapture> {
        let (device, list) = (&self.gpu.device, &self.gpu.list);
        let color = &self.map.targets.as_ref().unwrap().color;
        let source = D3D12_RESOURCE_STATE_COPY_SOURCE;
        transition(list, color, SAMPLE_STATE, source);
        let copy = Readback::record(device, list, color)?;
        transition(list, color, source, SAMPLE_STATE);
        let grass = self.map.scene.grass.as_ref();
        let grass_counts = grass
            .map(|grass| grass.capture_counts(device, list, i))
            .transpose()?
            .flatten();
        Ok(SceneCapture {
            color: copy,
            grass_counts,
        })
    }

    /// Prints what a captured frame drew and how long its passes took.
    unsafe fn report(
        &self,
        times: [f64; 10],
        grass_counts: Option<&ID3D12Resource>,
        mode: RenderMode,
    ) -> Result<()> {
        let [forest, anchor, grass_generate, shadows, surfaces, grass_ms, ground, clouds, resolve, output] =
            times;
        let prepare = forest + anchor;
        let scene_ms =
            prepare + grass_generate + shadows + surfaces + grass_ms + ground + clouds + resolve;
        let triangles = self.map.scene.terrain.triangles();
        println!("Terrain: {triangles} triangles.");
        let (patches, blades_triangles) = grass_counts
            .map(|readback| Grass::read_counts(readback))
            .transpose()?
            .unwrap_or_default();
        if let Some(grass) = &self.map.scene.grass {
            println!("Grass distance: {} m.", grass.draw_distance());
        }
        print!("Grass: {patches} visible patches, {blades_triangles} candidate triangles. GPU: {scene_ms:.3} ms scene");
        let resolve_label = match mode {
            RenderMode::Normal => "lighting",
            RenderMode::WireframeOverlay => "lighting + wireframe",
            RenderMode::WireframeOnly => "wireframe",
        };
        println!(", {grass_ms:.3} ms grass geometry.");
        println!("GPU passes (ms): forest {prepare:.3}, grass generation {grass_generate:.3}, shadows {shadows:.3}, surfaces {surfaces:.3}, grass {grass_ms:.3}, ground {ground:.3}, clouds {clouds:.3}, {resolve_label} {resolve:.3}, output {output:.3}, total {:.3}.", scene_ms + output);
        Ok(())
    }

    /// Opens the command list of the next frame slot, once the GPU has done with the frame
    /// that used it last. Returns the slot.
    unsafe fn begin_frame(&mut self, captured: bool) -> Result<usize> {
        let i = self.slot;
        let slot = &mut self.gpu.slots[i];
        {
            let _wait = profiler::wait("Wait for the GPU");
            self.gpu.timeline.wait(slot.fence_value)?;
        }
        // What the GPU did in the frame that last used the slot.
        if let Some((frame, spans)) = self.gpu.timing.take(i, &self.gpu.queue)? {
            profiler::gpu_results(frame, spans);
        }
        let slot = &mut self.gpu.slots[i];
        slot.staging.clear();
        slot.allocator.Reset()?;
        self.gpu.list.Reset(&slot.allocator, None)?;
        let measured = profiler::recording() || self.measuring || captured;
        self.gpu.timing.open(i, measured);
        Ok(i)
    }

    /// The time of each section of the views of the frame of slot `i`, that of the map
    /// then that of the test patch. Its fence must have passed.
    unsafe fn collect_sections(&mut self, i: usize) -> Result<[[f64; 10]; 2]> {
        let Some((frame, spans)) = self.gpu.timing.take(i, &self.gpu.queue)? else {
            return Ok([[0.0; 10]; 2]);
        };
        let times = ["View", "Test patch"].map(|view| section_milliseconds(&spans, view));
        profiler::gpu_results(frame, spans);
        Ok(times)
    }

    /// Submits the command list of the frame, whose back buffers are ready to be
    /// presented.
    unsafe fn submit_frame(&mut self) -> Result<()> {
        let _zone = profiler::zone("Submit");
        self.gpu.timing.finish(&self.gpu.list);
        self.gpu.list.Close()?;
        self.gpu
            .queue
            .ExecuteCommandLists(&[Some(self.gpu.list.cast()?)]);
        Ok(())
    }

    /// Ends a frame that was presented: records the fence value that its slot waits for
    /// before it is used again.
    unsafe fn end_frame(&mut self, i: usize) -> Result<()> {
        self.gpu.slots[i].fence_value = self.gpu.timeline.signal(&self.gpu.queue)?;
        self.slot = (i + 1) % self.gpu.slots.len();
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
    pub fn terrain_map(&self) -> &TerrainMap {
        self.map.scene.terrain.map()
    }

    pub fn forest_size(&self) -> (u32, u32) {
        self.map.scene.scenery.forest_size()
    }

    pub unsafe fn video_memory(&self) -> Result<(u64, u64)> {
        let luid = self.gpu.device.GetAdapterLuid();
        let adapter: IDXGIAdapter3 = self.displays.factory().EnumAdapterByLuid(luid)?;
        let mut info = DXGI_QUERY_VIDEO_MEMORY_INFO::default();
        adapter.QueryVideoMemoryInfo(0, DXGI_MEMORY_SEGMENT_GROUP_LOCAL, &mut info)?;
        Ok((info.CurrentUsage, info.Budget))
    }
}

impl Drop for Renderer {
    fn drop(&mut self) {
        unsafe {
            let _ = self.gpu.idle();
        }
    }
}
