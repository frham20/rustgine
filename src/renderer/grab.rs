//! Copies of the pictures that the editor shows, read back for the program itself.

use super::{layout::SAMPLE_STATE, preview::Slot, Renderer};
use crate::{capture::Readback, gpu::transition};
use windows::{core::Result, Win32::Graphics::Direct3D12::*};

/// A picture of the last frame that drew it.
#[derive(Clone, Copy)]
pub enum Grabbed {
    /// The view of the scene.
    Scene,
    /// The test patch of the biome editor.
    Patch,
    /// The preview of a model, a material or a texture.
    Preview,
    /// The preview of a tree.
    Tree,
}

/// A picture in display colours, three bytes a pixel, row after row from the top.
pub struct Pixels {
    pub size: [u32; 2],
    pub rgb: Vec<u8>,
}

impl Renderer {
    /// The picture, or `None` if no frame has drawn it.
    pub unsafe fn grab(&mut self, what: Grabbed) -> Result<Option<Pixels>> {
        let library = self.sides[0].as_ref().unwrap_or(&self.window);
        let (color, white) = match what {
            Grabbed::Scene => {
                let white = self.window.display(self.hdr).interface_gain();
                (self.map.view.as_ref().map(|view| view.color.clone()), white)
            }
            Grabbed::Patch => {
                let white = library.display(self.hdr).interface_gain();
                let view = self.patch.as_ref().and_then(|world| world.view.as_ref());
                (view.map(|view| view.color.clone()), white)
            }
            Grabbed::Preview => (self.preview.picture(Slot::Asset), 0.0),
            Grabbed::Tree => (self.preview.picture(Slot::Tree), 0.0),
        };
        let Some(color) = color else {
            return Ok(None);
        };
        let readback = self.gpu.run_now(|gpu, _| {
            transition(
                &gpu.list,
                &color,
                SAMPLE_STATE,
                D3D12_RESOURCE_STATE_COPY_SOURCE,
            );
            let readback = Readback::record(&gpu.device, &gpu.list, &color);
            transition(
                &gpu.list,
                &color,
                D3D12_RESOURCE_STATE_COPY_SOURCE,
                SAMPLE_STATE,
            );
            readback
        })?;
        // The white of a picture of an HDR window is above zero.
        Ok(Some(Pixels {
            size: readback.size(),
            rgb: readback.rgb((white > 0.0).then_some(white))?,
        }))
    }
}
