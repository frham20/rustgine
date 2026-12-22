//! Frames with the scene rendered off screen, at the size of a panel of the
//! interface, and the interface drawn around it. The editor draws its frames
//! this way.

use super::{
    imgui::user_texture_id,
    layout::{SAMPLE_STATE, VIEW_RTV},
    preview::Preview,
    Guide, RenderMode, Renderer,
};
use crate::{
    camera::Camera,
    capture::Readback,
    gpu::{readback_u32, resource, texture, transition},
    scene::{Animation, ModelInstance, SceneLight},
    AppResult,
};
use dear_imgui_rs::{render::PendingFrame, TextureId};
use std::path::Path;
use windows::{
    core::Result,
    Win32::{Foundation::RECT, Graphics::Direct3D12::*},
};

// Display-referred sRGB.
const BACKGROUND: f32 = 0.08;
// The user texture of the interface that holds the view.
const VIEW_SLOT: usize = 0;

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
}

/// The tone mapped image of the scene, in the encoding of the swap chain.
pub(super) struct ViewTarget {
    color: ID3D12Resource,
    pub(super) size: [u32; 2],
    hdr: bool,
}

/// The texture that the interface draws to show the view.
pub fn view_texture() -> TextureId {
    user_texture_id(VIEW_SLOT)
}

impl Renderer {
    /// Draws the interface, with the scene in its view panel if it shows one, and
    /// the preview of a workspace drawn into its picture if the interface shows one.
    /// Returns whether the terrain mesh of that view is still changing, or a model of the
    /// view or of the preview is still being loaded.
    pub unsafe fn draw_editor(
        &mut self,
        interface: PendingFrame<'_>,
        view: Option<SceneView<'_>>,
        preview: Option<Preview<'_>>,
        capture: Option<&Path>,
    ) -> AppResult<bool> {
        let started = std::time::Instant::now();
        let measure = self.measuring;
        if self.overlay.retires_textures(&interface) {
            self.idle()?;
        }
        if let Some(view) = &view {
            self.fit_view(view.size)?;
        }
        if let Some(preview) = &preview {
            self.fit_preview(preview)?;
        }
        let i = self.swap.GetCurrentBackBufferIndex() as usize;
        let slot = &mut self.slots[i];
        self.timeline.wait(slot.fence_value)?;
        slot.overlay_staging.clear();
        slot.allocator.Reset()?;
        self.list.Reset(&slot.allocator, None)?;
        let models = &mut self.scene.models;
        models.receive(&self.device, &self.queue, &self.srv, i)?;
        let mut refining = matches!(preview, Some(Preview::Model(_))) && models.loading();
        if let Some(preview) = &preview {
            self.record_preview(i, preview)?;
        }
        let timer = if measure {
            Some(crate::capture::SceneTimer::new(&self.device)?)
        } else {
            None
        };
        let mut triangles = None;
        if let Some(view) = &view {
            refining = self.record_scene(
                i,
                view.camera,
                view.animation,
                0.0,
                view.mode,
                [0; 4],
                view.lights,
                view.models,
                timer.as_ref(),
            )?;
            let color = &self.view.as_ref().unwrap().color;
            transition(
                &self.list,
                color,
                SAMPLE_STATE,
                D3D12_RESOURCE_STATE_RENDER_TARGET,
            );
            self.record_output(self.rtv.cpu(VIEW_RTV));
            self.record_guides(i, self.targets.as_ref().unwrap(), view.size, view.guides)?;
            if let Some(timer) = &timer {
                timer.finish(&self.list);
            }
            transition(
                &self.list,
                color,
                D3D12_RESOURCE_STATE_RENDER_TARGET,
                SAMPLE_STATE,
            );
            if capture.is_some() {
                triangles = Some(self.scene.terrain.capture_count(&self.device, &self.list)?);
            }
        }
        let list = &self.list;
        let back = &self.targets.as_ref().unwrap().back[i];
        transition(
            list,
            back,
            D3D12_RESOURCE_STATE_PRESENT,
            D3D12_RESOURCE_STATE_RENDER_TARGET,
        );
        let target = self.rtv.cpu(i);
        list.OMSetRenderTargets(1, Some(&target), false, None);
        // scRGB is linear, with the same white level as the interface shader.
        let (levels, _) = self.hdr_levels();
        let gain = if self.output.hdr {
            levels.interface_gain()
        } else {
            0.0
        };
        let gray = if self.output.hdr {
            gain * ((BACKGROUND + 0.055) / 1.055).powf(2.4)
        } else {
            BACKGROUND
        };
        list.ClearRenderTargetView(target, &[gray, gray, gray, 1.0], None);
        list.SetDescriptorHeaps(&[Some(self.srv.heap.clone())]);
        let slot = &mut self.slots[i];
        self.overlay.draw(
            &self.device,
            list,
            &self.srv,
            &mut slot.overlay_mesh,
            &mut slot.overlay_staging,
            interface,
            gain,
        )?;
        // The calibration patches go over the interface, at their own nits.
        for patch in std::mem::take(&mut self.calibration) {
            if self.output.hdr {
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
        }
        let readback = if capture.is_some() {
            transition(
                list,
                back,
                D3D12_RESOURCE_STATE_RENDER_TARGET,
                D3D12_RESOURCE_STATE_COPY_SOURCE,
            );
            Some(Readback::record(&self.device, list, back)?)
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
        if let Some(timer) = &timer {
            self.last_record_ms = started.elapsed().as_secs_f64() * 1000.0;
            self.timeline.wait(self.slots[i].fence_value)?;
            self.last_gpu_ms = timer.detail_milliseconds(self.queue.GetTimestampFrequency()?)?;
        }
        if let (Some(path), Some(readback)) = (capture, readback) {
            self.timeline.wait(self.slots[i].fence_value)?;
            readback.write_ppm(path)?;
            println!("Saved {}.", path.display());
            if let Some(triangles) = triangles {
                let count = readback_u32(&triangles)?;
                println!("Terrain: {count} active triangles.");
                let drawn = self.scene.models.drawn();
                println!(
                    "Models: {} copies, {} draws, {} triangles.",
                    drawn.copies, drawn.draws, drawn.triangles
                );
            }
        }
        self.check_debug()?;
        Ok(refining)
    }

    /// Makes the view image and the scene targets match `size` and the display.
    unsafe fn fit_view(&mut self, size: [u32; 2]) -> Result<()> {
        let hdr = self.output.hdr;
        if self
            .view
            .as_ref()
            .is_some_and(|view| view.size == size && view.hdr == hdr)
        {
            return Ok(());
        }
        // The old image and targets may still be in use by the GPU.
        self.idle()?;
        let color = resource(
            &self.device,
            D3D12_HEAP_TYPE_DEFAULT,
            &texture(
                size[0],
                size[1],
                self.output.format(),
                D3D12_RESOURCE_FLAG_ALLOW_RENDER_TARGET,
            ),
            SAMPLE_STATE,
            None,
        )?;
        self.device
            .CreateRenderTargetView(&color, None, self.rtv.cpu(VIEW_RTV));
        self.overlay
            .set_user_texture(&self.device, &self.srv, VIEW_SLOT, &color);
        self.view = Some(ViewTarget { color, size, hdr });
        self.create_targets([self.width, self.height])
    }
}
