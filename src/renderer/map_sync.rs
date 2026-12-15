//! Sends the editor's map to the GPU (chantiers A and D). Anything else that
//! depends on the relief, such as the landform maps, the lake and the forest, is
//! refreshed from here too.

use super::{scene::RenderScene, Renderer};
use crate::terrain::map::{DirtyRect, TerrainMap};
use windows::{
    core::{Interface, Result},
    Win32::Graphics::Direct3D12::*,
};

impl Renderer {
    /// Shows another map, which may have another size.
    pub unsafe fn load_map(&mut self, map: &TerrainMap) -> Result<()> {
        // The editor's first map is usually the one that was built at startup.
        if self.scene.terrain.shows(map) {
            return Ok(());
        }
        self.record_now(|device, list, staging, scene| scene.load_map(device, list, staging, map))
    }

    /// Refreshes the edited area of the map that is on screen.
    pub unsafe fn update_map_region(&mut self, map: &TerrainMap, rect: DirtyRect) -> Result<()> {
        if rect.is_empty() {
            return Ok(());
        }
        self.record_now(|device, list, staging, scene| {
            scene
                .terrain
                .update_region(device, list, staging, map, rect)
        })
    }

    /// Records commands outside a frame, then submits them and waits for the GPU,
    /// so that `record` may replace resources and drop its staging buffers.
    unsafe fn record_now(
        &mut self,
        record: impl FnOnce(
            &ID3D12Device,
            &ID3D12GraphicsCommandList,
            &mut Vec<ID3D12Resource>,
            &mut RenderScene,
        ) -> Result<()>,
    ) -> Result<()> {
        self.idle()?;
        let allocator = &self.slots[0].allocator;
        allocator.Reset()?;
        self.list.Reset(allocator, None)?;
        let mut staging = Vec::new();
        let result = record(&self.device, &self.list, &mut staging, &mut self.scene);
        self.list.Close()?;
        result?;
        self.queue.ExecuteCommandLists(&[Some(self.list.cast()?)]);
        let done = self.timeline.signal(&self.queue)?;
        self.timeline.wait(done)?;
        self.alpine_shadows_valid = false;
        Ok(())
    }
}
