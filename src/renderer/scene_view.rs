//! Frames with the scene rendered off screen, at the size of its panel in the
//! interface, and shown in the place of that panel. The editor draws its frames this
//! way.

use super::{
    layout::{SAMPLE_STATE, VIEW_RTV},
    preview::Preview,
    shared::Shared,
    timing::Section,
    world::World,
    EffectFrame, Guide, RenderMode, Renderer, RoadMark, TreePreview, SIDE_WINDOWS,
};
use crate::{
    camera::Camera,
    capture::Readback,
    gpu::transition,
    interface::{Glyphs, Picture, Texture},
    profiler,
    scene::{Animation, ModelInstance, SceneLight},
    AppResult,
};
use std::{path::Path, time::Instant};
use windows::Win32::{Foundation::RECT, Graphics::Direct3D12::*};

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
    /// The effects that the scene's entities play.
    pub effects: EffectFrame<'a>,
    /// Lines that the editor draws into the picture, hidden by what is in front.
    pub guides: &'a [Guide],
    /// The marks of the road tools, faint behind the land.
    pub road_marks: &'a [RoadMark],
    /// The layer of the ground to light up, by its slot.
    pub ground_highlight: Option<u8>,
}

/// What the windows of the editor show in one frame.
#[derive(Default)]
pub struct EditorFrame<'a> {
    /// What goes over the views of the main window, unless it is hidden.
    pub main: Option<&'a Picture>,
    /// The same in the windows of the Asset Library and of the Tree Editor.
    pub sides: [Option<&'a Picture>; SIDE_WINDOWS],
    /// The scene, which `Texture::View` shows.
    pub view: Option<SceneView<'a>>,
    /// The test patch of the biome editor, which `Texture::Patch` shows.
    pub patch: Option<SceneView<'a>>,
    /// The model, material or texture that `Texture::Preview` shows.
    pub preview: Option<Preview<'a>>,
    /// The tree that `Texture::TreePreview` shows.
    pub tree: Option<TreePreview<'a>>,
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
        zone: &'static str,
    ) -> AppResult<bool> {
        let _zone = gpu.timing.zone(&gpu.list, zone);
        self.ground_highlight = view.ground_highlight;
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
            view.effects,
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
        gpu.timing.stop(&gpu.list, Section::Picture);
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
        [main_glyphs, library_glyphs, tree_glyphs]: [&mut Glyphs; 1 + SIDE_WINDOWS],
    ) -> AppResult<bool> {
        let started = Instant::now();
        let EditorFrame {
            view,
            patch,
            preview,
            tree,
            capture,
            ..
        } = frame;
        let main_display = self.window.display(self.hdr);
        // The Asset Library is the first of the windows beside the scene.
        let library_display = self.sides[0]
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
        let previews = [preview, tree.map(Preview::Tree)];
        for preview in previews.iter().flatten() {
            self.fit_preview(preview)?;
        }
        let i = self.begin_frame(false)?;
        let receiving = profiler::zone("Models that were loaded");
        let models = &mut self.map.scene.models;
        models.receive(&self.gpu.device, &self.gpu.queue, &self.map.srv, i)?;
        if let Some(world) = &mut self.patch {
            let models = &mut world.scene.models;
            models.receive(&self.gpu.device, &self.gpu.queue, &world.srv, i)?;
        }
        let mut refining = matches!(previews[0], Some(Preview::Model(_) | Preview::Texture(_)))
            && models.loading();
        drop(receiving);
        for preview in previews.iter().flatten() {
            let _zone = profiler::zone("Preview");
            let _gpu = self.gpu.timing.zone(&self.gpu.list, "Preview");
            self.record_preview(i, preview)?;
        }
        if let Some(view) = &view {
            let _zone = profiler::zone("View");
            refining |= self
                .map
                .record_view(&self.gpu, i, main_display, view, "View")?;
        }
        if let (Some(view), Some(world)) = (&patch, &mut self.patch) {
            // How far the grass is drawn is the same everywhere.
            if let (Some(grass), Some(like)) = (&mut world.scene.grass, &self.map.scene.grass) {
                grass.settings = like.settings.with_looks(grass.settings.looks);
            }
            let _zone = profiler::zone("Test patch");
            refining |= world.record_view(&self.gpu, i, library_display, view, "Test patch")?;
        }
        let interface = profiler::zone("Interface over the views");
        let interface_gpu = self.gpu.timing.zone(&self.gpu.list, "Interface");
        let mut readback = None;
        if let Some(picture) = frame.main {
            readback = self.compose(i, None, picture, main_glyphs, capture.is_some())?;
        }
        let glyphs = [library_glyphs, tree_glyphs];
        for (side, (picture, glyphs)) in frame.sides.into_iter().zip(glyphs).enumerate() {
            if let Some(picture) = picture {
                self.compose(i, Some(side), picture, glyphs, false)?;
            }
        }
        drop(interface_gpu);
        drop(interface);
        self.submit_frame()?;
        {
            let _present = profiler::wait("Present");
            if frame.main.is_some() {
                self.window.present()?;
            }
            for (window, picture) in self.sides.iter().zip(frame.sides) {
                if let Some(window) = window.as_ref().filter(|_| picture.is_some()) {
                    window.present()?;
                }
            }
        }
        self.end_frame(i)?;
        if self.measuring && (view.is_some() || patch.is_some()) {
            self.last_record_ms = started.elapsed().as_secs_f64() * 1000.0;
            self.gpu.timeline.wait(self.gpu.slots[i].fence_value)?;
            let [main, test_patch] = self.collect_sections(i)?;
            if view.is_some() {
                self.last_gpu_ms = main;
            }
            self.last_patch_ms = test_patch.iter().sum();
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

    /// Draws `picture` into the next back buffer of a window, that of the scene or the one
    /// at `side` beside it, and leaves it ready to be presented. Copies it out for a
    /// capture.
    unsafe fn compose(
        &mut self,
        i: usize,
        side: Option<usize>,
        picture: &Picture,
        glyphs: &mut Glyphs,
        capture: bool,
    ) -> AppResult<Option<Readback>> {
        let window = match side {
            None => &self.window,
            Some(side) => match &self.sides[side] {
                Some(window) => window,
                None => return Ok(None),
            },
        };
        // The number of the window among those that are drawn: that of the scene is 0.
        let number = side.map_or(0, |side| 1 + side);
        let (device, list) = (&self.gpu.device, &self.gpu.list);
        let target = window.begin(list);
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
            &mut slot.meshes[number],
            &mut slot.staging,
            number,
            picture,
            glyphs,
            window.size,
            gain,
        )?;
        // The calibration patches go over the interface, at their own nits.
        let patches = if window.output.hdr && side.is_none() {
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
        Ok(window.finish(device, list, capture)?)
    }
}
