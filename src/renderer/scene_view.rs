//! Frames with the scene rendered off screen, at the size of its panel in the
//! interface, and shown in the place of that panel. The editor draws its frames this
//! way.

use super::{
    layout::{SAMPLE_STATE, VIEW_RTV},
    preview::Preview,
    shared::Shared,
    world::World,
    Guide, RenderMode, Renderer, RoadMark,
};
use crate::{
    camera::Camera,
    capture::{Readback, SceneTimer},
    gpu::transition,
    interface::{Glyphs, Picture, Texture},
    scene::{Animation, ModelInstance, SceneLight},
    AppResult,
};
use std::{path::Path, time::Instant};
use windows::{
    core::Result,
    Win32::{Foundation::RECT, Graphics::Direct3D12::*},
};

// Display-referred sRGB.
const BACKGROUND: f32 = 0.08;

/// What the view panel shows in one frame.
pub struct SceneView<'a> {
    /// Size of the image in pixels.
    pub size: [u32; 2],
    pub camera: &'a Camera,
    pub animation: Animation,
    pub mode: RenderMode,
    /// Every light of the scene's entities; the frame takes those that matter.
    pub lights: &'a [SceneLight],
    /// Every copy of a model that the scene's entities show.
    pub models: &'a [ModelInstance],
    /// Lines that the editor draws into the picture, hidden by what is in front.
    pub guides: &'a [Guide],
    /// The marks of the road tools, faint behind the land.
    pub road_marks: &'a [RoadMark],
}

/// What the windows of the editor show in one frame.
#[derive(Default)]
pub struct EditorFrame<'a> {
    /// What goes over the views of the main window, unless it is hidden.
    pub main: Option<&'a Picture>,
    /// The same in the window of the Asset Library.
    pub library: Option<&'a Picture>,
    /// The scene, which `Texture::View` shows.
    pub view: Option<SceneView<'a>>,
    /// The test patch of the biome editor, which `Texture::Patch` shows.
    pub patch: Option<SceneView<'a>>,
    /// The tree or the model that `Texture::Preview` shows.
    pub preview: Option<Preview<'a>>,
    /// Where to save a picture of the main window.
    pub capture: Option<&'a Path>,
}

impl World {
    /// Records the image of the view. Returns whether it is still changing.
    unsafe fn record_view(
        &mut self,
        gpu: &Shared,
        i: usize,
        display: super::presenter::Display,
        view: &SceneView<'_>,
        timer: Option<&SceneTimer>,
    ) -> AppResult<bool> {
        self.keeps_ground = !view.road_marks.is_empty();
        if self.keeps_ground {
            let targets = self.targets.as_mut().unwrap();
            targets.need_ground_depth(&gpu.device, &self.srv)?;
        }
        let refining = self.record_scene(
            gpu,
            i,
            display,
            view.camera,
            view.animation,
            0.0,
            view.mode,
            [0; 4],
            view.lights,
            view.models,
            timer,
        )?;
        let color = self.view.as_ref().unwrap().color.clone();
        let color = &color;
        transition(
            &gpu.list,
            color,
            SAMPLE_STATE,
            D3D12_RESOURCE_STATE_RENDER_TARGET,
        );
        self.record_output(gpu, display.hdr, self.rtv.cpu(VIEW_RTV));
        let targets = self.targets.as_ref().unwrap();
        self.record_guides(gpu, i, display, targets, view.size, view.guides)?;
        self.record_road_marks(gpu, i, display, view.road_marks)?;
        if let Some(timer) = timer {
            timer.finish(&gpu.list);
        }
        transition(
            &gpu.list,
            color,
            D3D12_RESOURCE_STATE_RENDER_TARGET,
            SAMPLE_STATE,
        );
        Ok(refining)
    }
}

impl Renderer {
    /// Draws a frame of the editor's windows, each with its own letters. Returns whether
    /// a view is still changing, or a model of the scene or of the preview
    /// is still being loaded.
    pub unsafe fn draw_editor(
        &mut self,
        frame: EditorFrame<'_>,
        [main_glyphs, library_glyphs]: [&mut Glyphs; 2],
    ) -> AppResult<bool> {
        let started = Instant::now();
        let EditorFrame {
            view,
            patch,
            preview,
            capture,
            ..
        } = frame;
        let main_display = self.window.display(self.hdr);
        let library_display = self
            .library
            .as_ref()
            .unwrap_or(&self.window)
            .display(self.hdr);
        // The heap of the map also holds what the interface shows.
        if let Some(view) = &view {
            let color = self.map.fit_view(&mut self.gpu, view.size, main_display)?;
            if let Some(color) = color.cloned() {
                let heap = &self.map.srv;
                self.overlay
                    .set_texture(&self.gpu.device, heap, Texture::View, &color);
            }
        }
        if let (Some(view), Some(world)) = (&patch, &mut self.patch) {
            let color = world.fit_view(&mut self.gpu, view.size, library_display)?;
            if let Some(color) = color {
                let heap = &self.map.srv;
                self.overlay
                    .set_texture(&self.gpu.device, heap, Texture::Patch, color);
            }
        }
        if let Some(preview) = &preview {
            self.fit_preview(preview)?;
        }
        let i = self.begin_frame()?;
        let models = &mut self.map.scene.models;
        models.receive(&self.gpu.device, &self.gpu.queue, &self.map.srv, i)?;
        let mut refining = matches!(preview, Some(Preview::Model(_))) && models.loading();
        if let Some(preview) = &preview {
            self.record_preview(i, preview)?;
        }
        let timer = |drawn: bool| -> Result<Option<SceneTimer>> {
            (self.measuring && drawn)
                .then(|| SceneTimer::new(&self.gpu.device))
                .transpose()
        };
        let timers = [timer(view.is_some())?, timer(patch.is_some())?];
        if let Some(view) = &view {
            refining |=
                self.map
                    .record_view(&self.gpu, i, main_display, view, timers[0].as_ref())?;
        }
        if let (Some(view), Some(world)) = (&patch, &mut self.patch) {
            // How far the grass is drawn is the same everywhere.
            if let (Some(grass), Some(like)) = (&mut world.scene.grass, &self.map.scene.grass) {
                grass.settings = like.settings.with_look(grass.settings.look);
            }
            refining |=
                world.record_view(&self.gpu, i, library_display, view, timers[1].as_ref())?;
        }
        let mut readback = None;
        if let Some(picture) = frame.main {
            readback = self.compose(i, false, picture, main_glyphs, capture.is_some())?;
        }
        if let Some(picture) = frame.library {
            self.compose(i, true, picture, library_glyphs, false)?;
        }
        self.submit_frame()?;
        if frame.main.is_some() {
            self.window.present()?;
        }
        if let Some(library) = self.library.as_ref().filter(|_| frame.library.is_some()) {
            library.present()?;
        }
        self.end_frame(i)?;
        if timers.iter().any(Option::is_some) {
            self.last_record_ms = started.elapsed().as_secs_f64() * 1000.0;
            self.gpu.timeline.wait(self.gpu.slots[i].fence_value)?;
            let frequency = self.gpu.queue.GetTimestampFrequency()?;
            let [view, patch] = timers;
            if let Some(timer) = view {
                self.last_gpu_ms = timer.detail_milliseconds(frequency)?;
            }
            self.last_patch_ms = match patch {
                Some(timer) => timer.detail_milliseconds(frequency)?.iter().sum(),
                None => 0.0,
            };
        }
        if let (Some(path), Some(readback)) = (capture, readback) {
            self.gpu.timeline.wait(self.gpu.slots[i].fence_value)?;
            readback.write_ppm(path)?;
            println!("Saved {}.", path.display());
            if view.is_some() {
                let triangles = self.map.scene.terrain.triangles();
                println!("Terrain: {triangles} triangles.");
                let drawn = self.map.scene.models.drawn();
                println!(
                    "Models: {} copies, {} draws, {} triangles.",
                    drawn.copies, drawn.draws, drawn.triangles
                );
            }
        }
        self.check_debug()?;
        Ok(refining)
    }

    /// Draws `picture` into the next back buffer of a window, that of the Asset Library if
    /// `library` is set, and leaves it ready to be presented. Copies it out for a capture.
    unsafe fn compose(
        &mut self,
        i: usize,
        library: bool,
        picture: &Picture,
        glyphs: &mut Glyphs,
        capture: bool,
    ) -> AppResult<Option<Readback>> {
        let window = match &self.library {
            Some(window) if library => window,
            None if library => return Ok(None),
            _ => &self.window,
        };
        let (device, list) = (&self.gpu.device, &self.gpu.list);
        let (back, target) = window.back();
        transition(
            list,
            back,
            D3D12_RESOURCE_STATE_PRESENT,
            D3D12_RESOURCE_STATE_RENDER_TARGET,
        );
        list.OMSetRenderTargets(1, Some(&target), false, None);
        // scRGB is linear, with the same white level as the interface shader.
        let gain = window.display(self.hdr).interface_gain();
        let gray = if window.output.hdr {
            gain * ((BACKGROUND + 0.055) / 1.055).powf(2.4)
        } else {
            BACKGROUND
        };
        list.ClearRenderTargetView(target, &[gray, gray, gray, 1.0], None);
        list.SetDescriptorHeaps(&[Some(self.map.srv.heap.clone())]);
        let slot = &mut self.gpu.slots[i];
        self.overlay.draw(
            device,
            list,
            &self.map.srv,
            &mut slot.meshes[usize::from(library)],
            &mut slot.staging,
            usize::from(library),
            picture,
            glyphs,
            window.size,
            gain,
        )?;
        // The calibration patches go over the interface, at their own nits.
        let patches = if window.output.hdr && !library {
            self.calibration.as_slice()
        } else {
            &[]
        };
        for patch in patches {
            let level = patch.nits / 80.0;
            let [left, top, right, bottom] = patch.rect;
            list.ClearRenderTargetView(
                target,
                &[level, level, level, 1.0],
                Some(&[RECT {
                    left,
                    top,
                    right,
                    bottom,
                }]),
            );
        }
        let mut state = D3D12_RESOURCE_STATE_RENDER_TARGET;
        let mut readback = None;
        if capture {
            let source = D3D12_RESOURCE_STATE_COPY_SOURCE;
            transition(list, back, state, source);
            state = source;
            readback = Some(Readback::record(device, list, back)?);
        }
        transition(list, back, state, D3D12_RESOURCE_STATE_PRESENT);
        Ok(readback)
    }
}
