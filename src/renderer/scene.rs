use super::{
    grass_looks,
    ground::GroundLayers,
    layout::{GROUND_PAINT_SRV, LANDFORMS_SRV, TERRAIN_SURFACE_SRV},
    models::Models,
    roads::Roads,
    sampled_texture,
    scenery::Landscape,
};
use crate::{
    gpu::{texture, Descriptors},
    grass::Grass,
    pipeline::{ScenePipelines, SurfacePass, TerrainGraphics},
    scene::SceneOptions,
    terrain::{
        landforms::Landforms, map::TerrainMap, surroundings::Surroundings, water::Water,
        SurfaceViews, Terrain,
    },
};
use std::sync::Arc;
use windows::{
    core::Result,
    Win32::Graphics::{Direct3D12::*, Dxgi::Common::DXGI_FORMAT_R8G8B8A8_UNORM},
};

/// The two landform maps of the terrain, and what an edit needs to change them.
pub(super) struct LandformMaps {
    pub(super) texture: ID3D12Resource,
    pub(super) source: Landforms,
    /// The data of each map with its mips, as in the texture.
    pub(super) mips: [Vec<u8>; 2],
}

// Writes the two landform maps of the terrain into the descriptor `srv`.
unsafe fn upload_landforms(
    device: &ID3D12Device,
    list: &ID3D12GraphicsCommandList,
    staging: &mut Vec<ID3D12Resource>,
    terrain: &Terrain,
    around: &Surroundings,
    water: Option<&Water>,
    srv: D3D12_CPU_DESCRIPTOR_HANDLE,
) -> Result<LandformMaps> {
    let (source, maps) = Landforms::new(terrain.map(), around, water);
    let side = source.side;
    let mips = maps.map(|rgba| sampled_texture::rgba_mips(rgba, side as usize, false));
    let mut desc = texture(
        side,
        side,
        DXGI_FORMAT_R8G8B8A8_UNORM,
        D3D12_RESOURCE_FLAG_NONE,
    );
    desc.DepthOrArraySize = mips.len() as u16;
    desc.MipLevels = (side.ilog2() + 1) as u16;
    let texture = sampled_texture::upload_mips(
        device,
        list,
        srv,
        staging,
        &desc,
        &mips.each_ref().map(Vec::as_slice),
    )?;
    Ok(LandformMaps {
        texture,
        source,
        mips,
    })
}

pub(super) struct RenderScene {
    pub(super) terrain: Terrain,
    pub(super) grass: Option<Grass>,
    pub(super) scenery: Landscape,
    pub(super) roads: Roads,
    /// The models of the entities.
    pub(super) models: Models,
    /// The pictures of the materials of the ground, and its paint.
    pub(super) ground: GroundLayers,
    /// The view of the paint.
    paint_srv: D3D12_CPU_DESCRIPTOR_HANDLE,
    /// The lakes and rivers of the terrain, if it has any.
    pub(super) water: Option<Arc<Water>>,
    /// Counts the times that the meshes of the water or the landform maps were made
    /// again outside an update that follows the water, which then starts over.
    pub(super) rebuilds: u64,
    terrain_graphics: TerrainGraphics,
    pub(super) landforms: LandformMaps,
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
        heap: &Descriptors,
        staging: &mut Vec<ID3D12Resource>,
        map: &TerrainMap,
    ) -> Result<Self> {
        let terrain = Terrain::new(
            device,
            list,
            staging,
            SurfaceViews {
                heights: heap.cpu(TERRAIN_SURFACE_SRV),
                normals: heap.cpu(TERRAIN_SURFACE_SRV + 1),
                table: heap.gpu(TERRAIN_SURFACE_SRV),
            },
            map,
        )?;
        let paint_srv = heap.cpu(GROUND_PAINT_SRV);
        grass_looks::clear(device, heap);
        let mut ground = GroundLayers::new(device, heap);
        ground.load_paint(device, list, staging, paint_srv, &terrain.map().paint)?;
        let around = Surroundings::new(terrain.map());
        let landform_srv = heap.cpu(LANDFORMS_SRV);
        let mut models = Models::new(device, heap, pipelines.models);
        // Its water, if it has any, comes once it has been worked out.
        let scenery = Landscape::new(
            device,
            list,
            staging,
            &terrain,
            &around,
            pipelines.scenery,
            &mut models,
            heap,
        )?;
        let landforms =
            upload_landforms(device, list, staging, &terrain, &around, None, landform_srv)?;
        let (trees, stands) = scenery.forest_size();
        println!("Forest: {trees} trees in {stands} stands.");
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
            scenery,
            roads: Roads::new(device, pipelines.roads)?,
            models,
            ground,
            paint_srv,
            water: None,
            rebuilds: 0,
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
        self.load_paint(device, list, staging)?;
        // Its water comes once it has been worked out, see `settle_map`.
        self.water = None;
        let water = None;
        let around = Surroundings::new(self.terrain.map());
        self.scenery
            .rebuild(device, list, staging, &self.terrain, &around, water)?;
        self.landforms = upload_landforms(
            device,
            list,
            staging,
            &self.terrain,
            &around,
            water,
            self.landform_srv,
        )?;
        Ok(())
    }

    /// Records the paint of the map on screen as a texture. The GPU must be idle.
    pub(super) unsafe fn load_paint(
        &mut self,
        device: &ID3D12Device,
        list: &ID3D12GraphicsCommandList,
        staging: &mut Vec<ID3D12Resource>,
    ) -> Result<()> {
        let paint = &self.terrain.map().paint;
        self.ground
            .load_paint(device, list, staging, self.paint_srv, paint)
    }

    /// Records the landform maps again, for a map whose biome has gained its first tree or lost
    /// its last, which is when the canopy of the ground comes or goes. The GPU must be idle.
    pub(super) unsafe fn refresh_landforms(
        &mut self,
        device: &ID3D12Device,
        list: &ID3D12GraphicsCommandList,
        staging: &mut Vec<ID3D12Resource>,
    ) -> Result<()> {
        self.rebuilds += 1;
        let around = Surroundings::new(self.terrain.map());
        self.landforms = upload_landforms(
            device,
            list,
            staging,
            &self.terrain,
            &around,
            self.water.as_deref(),
            self.landform_srv,
        )?;
        Ok(())
    }

    pub(super) unsafe fn draw_shadow(
        &self,
        list: &ID3D12GraphicsCommandList,
        heap: &Descriptors,
        cascade: usize,
    ) {
        self.terrain
            .draw(list, &self.terrain_graphics.shadow, Some(cascade));
        self.scenery.shadows(list, cascade, &self.models, heap);
        self.models.shadows(list, heap, cascade);
    }

    /// The land and the roads.
    pub(super) unsafe fn draw_ground(&self, list: &ID3D12GraphicsCommandList, pass: SurfacePass) {
        self.terrain
            .draw(list, self.terrain_graphics.surface.get(pass), None);
        self.roads.draw(list, pass);
    }

    /// What stands on them, without the grass.
    pub(super) unsafe fn draw_objects(
        &self,
        list: &ID3D12GraphicsCommandList,
        heap: &Descriptors,
        pass: SurfacePass,
    ) {
        self.scenery
            .surfaces(list, pass, (&self.models, heap), &self.terrain);
        self.models.surfaces(list, heap, pass);
    }

    pub(super) unsafe fn draw_water(&self, list: &ID3D12GraphicsCommandList) {
        self.scenery
            .water(list, SurfacePass::Geometry, &self.terrain);
    }
}
