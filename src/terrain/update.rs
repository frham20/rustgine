//! Refreshes part of the terrain after an edit (chantier D): node errors and
//! height samples of the area, a partial upload, and a restart of the refinement.

use super::{
    map::{DirtyRect, TerrainMap},
    Terrain,
};
use windows::{
    core::Result,
    Win32::Graphics::Direct3D12::{ID3D12Device, ID3D12GraphicsCommandList, ID3D12Resource},
};

impl Terrain {
    /// Records the refresh of `rect`, for a map of the same size as the current
    /// one. The skeleton does nothing: the previous relief stays on screen.
    pub unsafe fn update_region(
        &mut self,
        _device: &ID3D12Device,
        _list: &ID3D12GraphicsCommandList,
        _staging: &mut Vec<ID3D12Resource>,
        _map: &TerrainMap,
        _rect: DirtyRect,
    ) -> Result<()> {
        Ok(())
    }
}
