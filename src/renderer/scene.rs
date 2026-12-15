use super::{alpine::AlpineScene, sampled_texture};
use crate::{
    gpu::texture,
    grass::Grass,
    pipeline::{ScenePipelines, SurfacePass, TerrainGraphics},
    scene::SceneOptions,
    terrain::{
        self,
        alpine::{landform_maps, Surroundings},
        map::TerrainMap,
        Terrain,
    },
};
use windows::{
    core::Result,
    Win32::Graphics::{Direct3D12::*, Dxgi::Common::DXGI_FORMAT_R8G8B8A8_UNORM},
};

// Writes the two landform maps of the terrain into the descriptor `srv`.
unsafe fn upload_landforms(
    device: &ID3D12Device,
    list: &ID3D12GraphicsCommandList,
    staging: &mut Vec<ID3D12Resource>,
    terrain: &Terrain,
    around: &Surroundings,
    srv: D3D12_CPU_DESCRIPTOR_HANDLE,
) -> Result<ID3D12Resource> {
    let water_level = terrain.constants().water_level;
    let (side, maps) = landform_maps(terrain.map(), around, water_level);
    let layers = maps.map(|rgba| sampled_texture::rgba_mips(rgba, side, false));
    let mut desc = texture(
        side as u32,
        side as u32,
        DXGI_FORMAT_R8G8B8A8_UNORM,
        D3D12_RESOURCE_FLAG_NONE,
    );
    desc.DepthOrArraySize = layers.len() as u16;
    desc.MipLevels = (side.ilog2() + 1) as u16;
    sampled_texture::upload_mips(
        device,
        list,
        srv,
        staging,
        &desc,
        &layers.each_ref().map(Vec::as_slice),
    )
}

pub(super) struct RenderScene {
    pub(super) terrain: Terrain,
    pub(super) grass: Option<Grass>,
    pub(super) alpine: AlpineScene,
    terrain_graphics: TerrainGraphics,
    landforms: ID3D12Resource,
    landform_srv: D3D12_CPU_DESCRIPTOR_HANDLE,
}

impl RenderScene {
    // Construction passes the renderer's device objects straight through.
    #[allow(clippy::too_many_arguments)]
    pub(super) unsafe fn new(
        device: &ID3D12Device,
        list: &ID3D12GraphicsCommandList,
        graphics_root: &ID3D12RootSignature,
        pipelines: ScenePipelines,
        frame_count: usize,
        options: SceneOptions,
        landform_srv: D3D12_CPU_DESCRIPTOR_HANDLE,
        staging: &mut Vec<ID3D12Resource>,
    ) -> Result<Self> {
        let terrain = Terrain::new(device, list, staging)?;
        let around = Surroundings::new(terrain.map(), terrain.constants().water_level);
        let alpine = AlpineScene::new(device, list, staging, &terrain, &around, pipelines.alpine)?;
        let landforms = upload_landforms(device, list, staging, &terrain, &around, landform_srv)?;
        let (trees, stands) = alpine.forest_size();
        println!("Alpine basin: {trees} conifers in {stands} stands.");
        let side = terrain.map().side_m();
        let samples = terrain.map().samples();
        println!("Terrain: {side} m x {side} m, {samples} x {samples} height samples.");
        let grass = pipelines
            .grass
            .map(|pso| {
                Grass::new(
                    device,
                    graphics_root,
                    pso,
                    frame_count,
                    options.grass_full_density,
                )
            })
            .transpose()?;
        Ok(Self {
            alpine,
            terrain,
            grass,
            terrain_graphics: pipelines.terrain,
            landforms,
            landform_srv,
        })
    }

    /// Records the replacement of everything that follows the map. The GPU must
    /// be idle, since buffers and descriptors are replaced.
    pub(super) unsafe fn load_map(
        &mut self,
        device: &ID3D12Device,
        list: &ID3D12GraphicsCommandList,
        staging: &mut Vec<ID3D12Resource>,
        map: &TerrainMap,
    ) -> Result<()> {
        self.terrain.rebuild(device, list, staging, map)?;
        let around = Surroundings::new(self.terrain.map(), self.terrain.constants().water_level);
        self.alpine
            .rebuild(device, list, staging, &self.terrain, &around)?;
        self.landforms = upload_landforms(
            device,
            list,
            staging,
            &self.terrain,
            &around,
            self.landform_srv,
        )?;
        Ok(())
    }

    pub(super) unsafe fn draw_shadow(&self, list: &ID3D12GraphicsCommandList, cascade: usize) {
        self.terrain.draw(
            list,
            &self.terrain_graphics.shadow,
            terrain::Projection::Shadow,
        );
        self.alpine.shadows(list, cascade);
    }

    pub(super) unsafe fn draw_surfaces(&self, list: &ID3D12GraphicsCommandList, pass: SurfacePass) {
        self.terrain.draw(
            list,
            self.terrain_graphics.surface.get(pass),
            terrain::Projection::Camera,
        );
        self.alpine.surfaces(list, pass);
    }
}
