//! The picture of the tree preview. The editor renders it on the CPU, and the
//! interface draws it like the icons, in the colours of the style, so that it
//! follows the display in HDR as the rest of the interface does.

use super::{
    imgui::{user_texture_id, PREVIEW_SLOT},
    layout::SAMPLE_STATE,
    Renderer,
};
use crate::gpu::{buffer, resource, texture, transition, upload};
use dear_imgui_rs::TextureId;
use std::mem::ManuallyDrop;
use windows::{
    core::Result,
    Win32::Graphics::{Direct3D12::*, Dxgi::Common::DXGI_FORMAT_R8G8B8A8_UNORM},
};

/// A picture that the editor made for the preview panel: straight RGBA bytes in
/// sRGB, rows from the top. `serial` changes with the pixels.
pub struct PreviewPicture<'a> {
    pub size: [u32; 2],
    pub rgba: &'a [u8],
    pub serial: u64,
}

/// The texture that the interface draws to show the preview.
pub fn preview_texture() -> TextureId {
    user_texture_id(PREVIEW_SLOT)
}

pub(super) struct PreviewTexture {
    texture: ID3D12Resource,
    size: [u32; 2],
    /// The picture that the texture holds, once it has been copied.
    serial: Option<u64>,
}

impl Renderer {
    /// Makes the texture of the preview match the size of its picture. Call
    /// before the frame's commands are recorded.
    pub(super) unsafe fn fit_preview(&mut self, size: [u32; 2]) -> Result<()> {
        if self
            .preview
            .as_ref()
            .is_some_and(|preview| preview.size == size)
        {
            return Ok(());
        }
        // The old texture may still be in use by the GPU.
        self.idle()?;
        let texture = resource(
            &self.device,
            D3D12_HEAP_TYPE_DEFAULT,
            &texture(
                size[0],
                size[1],
                DXGI_FORMAT_R8G8B8A8_UNORM,
                D3D12_RESOURCE_FLAG_NONE,
            ),
            SAMPLE_STATE,
            None,
        )?;
        self.overlay
            .set_user_texture(&self.device, &self.srv, PREVIEW_SLOT, &texture);
        self.preview = Some(PreviewTexture {
            texture,
            size,
            serial: None,
        });
        Ok(())
    }

    /// Records the copy of a new picture into the texture, in the frame slot
    /// `i`. The picture must be of the size given to `fit_preview`.
    pub(super) unsafe fn record_preview(
        &mut self,
        i: usize,
        picture: &PreviewPicture<'_>,
    ) -> Result<()> {
        let Some(preview) = self.preview.as_mut() else {
            return Ok(());
        };
        if preview.serial == Some(picture.serial) {
            return Ok(());
        }
        let desc = preview.texture.GetDesc();
        let mut layout = D3D12_PLACED_SUBRESOURCE_FOOTPRINT::default();
        let mut total = 0;
        self.device.GetCopyableFootprints(
            &desc,
            0,
            1,
            0,
            Some(&mut layout),
            None,
            None,
            Some(&mut total),
        );
        let pitch = layout.Footprint.RowPitch as usize;
        let row = picture.size[0] as usize * 4;
        let mut bytes = vec![0u8; total as usize];
        for (y, line) in picture.rgba.chunks_exact(row).enumerate() {
            bytes[y * pitch..y * pitch + row].copy_from_slice(line);
        }
        // This slot's fence has completed, so the CPU can write its buffer.
        let slot = &mut self.slots[i];
        if slot
            .preview_upload
            .as_ref()
            .is_none_or(|buffer| buffer.GetDesc().Width < total)
        {
            slot.preview_upload = Some(buffer(
                &self.device,
                total,
                D3D12_HEAP_TYPE_UPLOAD,
                D3D12_RESOURCE_STATE_GENERIC_READ,
            )?);
        }
        let staging = slot.preview_upload.as_ref().unwrap();
        upload(staging, &bytes)?;
        transition(
            &self.list,
            &preview.texture,
            SAMPLE_STATE,
            D3D12_RESOURCE_STATE_COPY_DEST,
        );
        let mut from = D3D12_TEXTURE_COPY_LOCATION {
            pResource: ManuallyDrop::new(Some(staging.clone())),
            Type: D3D12_TEXTURE_COPY_TYPE_PLACED_FOOTPRINT,
            Anonymous: D3D12_TEXTURE_COPY_LOCATION_0 {
                PlacedFootprint: layout,
            },
        };
        let mut to = D3D12_TEXTURE_COPY_LOCATION {
            pResource: ManuallyDrop::new(Some(preview.texture.clone())),
            Type: D3D12_TEXTURE_COPY_TYPE_SUBRESOURCE_INDEX,
            Anonymous: D3D12_TEXTURE_COPY_LOCATION_0 {
                SubresourceIndex: 0,
            },
        };
        self.list.CopyTextureRegion(&to, 0, 0, 0, &from, None);
        ManuallyDrop::drop(&mut from.pResource);
        ManuallyDrop::drop(&mut to.pResource);
        transition(
            &self.list,
            &preview.texture,
            D3D12_RESOURCE_STATE_COPY_DEST,
            SAMPLE_STATE,
        );
        preview.serial = Some(picture.serial);
        Ok(())
    }
}
