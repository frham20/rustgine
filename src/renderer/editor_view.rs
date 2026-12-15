//! Frames of the editor. For now they hold the interface only; chantier B adds
//! the 3D view, rendered off screen and shown in a panel.

use super::Renderer;
use crate::{capture::Readback, gpu::transition, AppResult};
use dear_imgui_rs::render::PendingFrame;
use std::path::Path;
use windows::{
    core::Interface,
    Win32::Graphics::{Direct3D12::*, Dxgi::*},
};

// Display-referred sRGB.
const BACKGROUND: f32 = 0.08;

impl Renderer {
    pub unsafe fn draw_editor(
        &mut self,
        interface: PendingFrame<'_>,
        capture: Option<&Path>,
    ) -> AppResult<()> {
        if self.overlay.retires_textures(&interface) {
            self.idle()?;
        }
        let i = self.swap.GetCurrentBackBufferIndex() as usize;
        let slot = &mut self.slots[i];
        self.timeline.wait(slot.fence_value)?;
        slot.overlay_staging.clear();
        slot.allocator.Reset()?;
        let list = &self.list;
        list.Reset(&slot.allocator, None)?;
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
        let gray = if self.output.hdr {
            2.0 * ((BACKGROUND + 0.055) / 1.055).powf(2.4)
        } else {
            BACKGROUND
        };
        list.ClearRenderTargetView(target, &[gray, gray, gray, 1.0], None);
        list.SetDescriptorHeaps(&[Some(self.srv.heap.clone())]);
        self.overlay.draw(
            &self.device,
            list,
            &self.srv,
            &mut slot.overlay_mesh,
            &mut slot.overlay_staging,
            interface,
            self.output.hdr,
        )?;
        let readback = if capture.is_some() {
            transition(
                list,
                back,
                D3D12_RESOURCE_STATE_RENDER_TARGET,
                D3D12_RESOURCE_STATE_COPY_SOURCE,
            );
            let readback = Readback::record(&self.device, list, back)?;
            transition(
                list,
                back,
                D3D12_RESOURCE_STATE_COPY_SOURCE,
                D3D12_RESOURCE_STATE_PRESENT,
            );
            Some(readback)
        } else {
            transition(
                list,
                back,
                D3D12_RESOURCE_STATE_RENDER_TARGET,
                D3D12_RESOURCE_STATE_PRESENT,
            );
            None
        };
        list.Close()?;
        self.queue.ExecuteCommandLists(&[Some(list.cast()?)]);
        let present_flags = if self.swap_flags.contains(DXGI_SWAP_CHAIN_FLAG_ALLOW_TEARING) {
            DXGI_PRESENT_ALLOW_TEARING
        } else {
            DXGI_PRESENT(0)
        };
        self.swap.Present(0, present_flags).ok()?;
        self.slots[i].fence_value = self.timeline.signal(&self.queue)?;
        if let (Some(path), Some(readback)) = (capture, readback) {
            self.timeline.wait(self.slots[i].fence_value)?;
            readback.write_ppm(path)?;
            println!("Saved {}.", path.display());
        }
        self.check_debug()?;
        Ok(())
    }
}
