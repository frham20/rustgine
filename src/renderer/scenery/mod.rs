//! The scenery of the map: the lakes and the ranges around it, and the
//! forest, which the GPU culls and draws.

mod forest;
mod meshes;

use self::forest::{
    forest_grid, scatter_tile, stand_buffers, stands_of, tiles_under, Tile, TileTrees,
};
use self::meshes::{
    inland_mesh, lake_mesh, on_edge, outer_ranges, water_changed, water_spills, GpuMesh,
};
use super::sampled_texture::upload_mips;
use crate::{
    gpu::{buffer, buffer_with_flags, texture, transition, upload, upload_to_gpu_with_flags},
    pipeline::{SceneryPipelines, SurfacePass, INDEXED_INSTANCE_STRIDE, TREE_PICTURES_ROOT},
    scene::{Frame, SHADOW_CASCADES},
    terrain::{
        map::TerrainMap, surroundings::Surroundings, trees::Area, water::Water, Changes,
        Projection, Terrain,
    },
    trees::{
        map_mesh::{map_trees, MapMesh, LEVELS},
        params::ConiferParams,
        texture::{needle_albedo, Texture},
    },
};
use rayon::prelude::*;
use std::collections::BTreeSet;
use windows::{
    core::Result,
    Win32::Graphics::{Direct3D12::*, Dxgi::Common::DXGI_FORMAT_R8G8B8A8_UNORM_SRGB},
};

#[derive(PartialEq)]
struct ForestView {
    camera: [f32; 16],
    lights: [[f32; 16]; SHADOW_CASCADES],
    eye: [f32; 4],
}

// View order and stream layout match forest_cull.hlsl.
const CAMERA_VIEW: usize = 0;
const FIRST_SHADOW_VIEW: usize = 1;
const FOREST_VIEW_COUNT: usize = FIRST_SHADOW_VIEW + SHADOW_CASCADES;
const LODS_PER_VIEW: usize = LEVELS;
const COMMAND_COUNT_BYTES: u64 = size_of::<u32>() as u64;

// Each stream starts with its ExecuteIndirect count, followed by indexed commands.
fn stream_size(stands: u32) -> u64 {
    COMMAND_COUNT_BYTES + u64::from(stands) * u64::from(INDEXED_INSTANCE_STRIDE)
}

/// What the scenery follows after an edit.
pub(super) struct Follow<'a> {
    /// The lakes and rivers that the map has now.
    pub water: Option<&'a Water>,
    /// The areas of the relief that changed.
    pub changes: &'a Changes,
    /// Those and the areas where the water or its banks changed.
    pub scenery: &'a Changes,
}

/// The parts of the scenery that follow the map.
struct Scenery {
    lake: Option<GpuMesh>,
    /// The water goes on past the edge of the map.
    lake_spills: bool,
    /// The lakes and rivers above the water level.
    inland: Option<GpuMesh>,
    ranges: GpuMesh,
    /// Every tile of the map, whose trees the instance buffer holds in order.
    forest: Vec<Tile>,
    instances: ID3D12Resource,
    tree_count: u32,
    stands: ID3D12Resource,
    stand_count: u32,
    commands: ID3D12Resource,
}

unsafe fn upload_lake(
    device: &ID3D12Device,
    list: &ID3D12GraphicsCommandList,
    staging: &mut Vec<ID3D12Resource>,
    map: &TerrainMap,
    around: &Surroundings,
    water_level: f32,
) -> Result<Option<GpuMesh>> {
    let lake = lake_mesh(map, around, water_level);
    (!lake.indices.is_empty())
        .then(|| GpuMesh::upload(lake, device, list, staging))
        .transpose()
}

unsafe fn upload_inland(
    device: &ID3D12Device,
    list: &ID3D12GraphicsCommandList,
    staging: &mut Vec<ID3D12Resource>,
    map: &TerrainMap,
    water: Option<&Water>,
) -> Result<Option<GpuMesh>> {
    water
        .map(|water| inland_mesh(map, water))
        .filter(|mesh| !mesh.indices.is_empty())
        .map(|mesh| GpuMesh::upload(mesh, device, list, staging))
        .transpose()
}

impl Scenery {
    unsafe fn new(
        device: &ID3D12Device,
        list: &ID3D12GraphicsCommandList,
        staging: &mut Vec<ID3D12Resource>,
        terrain: &Terrain,
        around: &Surroundings,
        water: Option<&Water>,
    ) -> Result<Self> {
        let map = terrain.map();
        let water_level = terrain.constants().water_level;
        let (tiles, _) = forest_grid(map);
        let by_hand = TileTrees::new(map);
        let forest: Vec<Tile> = (0..tiles * tiles)
            .into_par_iter()
            .map(|tile| scatter_tile(map, water_level, water, &by_hand, tile))
            .collect();
        let mut trees: Vec<[f32; 4]> = forest
            .iter()
            .flat_map(|tile| &tile.trees)
            .copied()
            .collect();
        let tree_count = trees.len() as u32;
        let stands = stands_of(map, &forest);
        let stand_count = stands.len() as u32;
        if trees.is_empty() {
            trees.push([0.0; 4]);
        }
        let instances = upload_to_gpu_with_flags(
            device,
            list,
            &trees,
            D3D12_RESOURCE_STATE_NON_PIXEL_SHADER_RESOURCE,
            D3D12_RESOURCE_FLAG_ALLOW_UNORDERED_ACCESS,
            staging,
        )?;
        let (stands, commands) = stand_buffers(device, list, staging, stands)?;
        Ok(Self {
            lake: upload_lake(device, list, staging, map, around, water_level)?,
            lake_spills: water_spills(map, water_level),
            inland: upload_inland(device, list, staging, map, water)?,
            ranges: GpuMesh::upload(outer_ranges(map, around), device, list, staging)?,
            forest,
            instances,
            tree_count,
            stands,
            stand_count,
            commands,
        })
    }

    /// Follows an edit of the relief and of the water. Replaced buffers move to
    /// `staging`, since frames in flight may still read them.
    unsafe fn update(
        &mut self,
        device: &ID3D12Device,
        list: &ID3D12GraphicsCommandList,
        staging: &mut Vec<ID3D12Resource>,
        terrain: &Terrain,
        around: &Surroundings,
        follow: &Follow,
    ) -> Result<()> {
        let Follow {
            water,
            changes,
            scenery,
        } = *follow;
        let map = terrain.map();
        let water_level = terrain.constants().water_level;
        self.update_forest(device, list, staging, terrain, water, scenery)?;
        if water.is_some() {
            let inland = upload_inland(device, list, staging, map, water)?;
            if let Some(old) = std::mem::replace(&mut self.inland, inland) {
                staging.extend([old.vertices, old.indices]);
            }
        }
        if water_changed(map, water_level, self.lake_spills, changes) {
            let lake = upload_lake(device, list, staging, map, around, water_level)?;
            if let Some(old) = std::mem::replace(&mut self.lake, lake) {
                staging.extend([old.vertices, old.indices]);
            }
            self.lake_spills = water_spills(map, water_level);
        }
        // The surroundings only depend on the boundary of the map.
        if changes.iter().any(|change| on_edge(map, change.rect)) {
            let ranges = GpuMesh::upload(outer_ranges(map, around), device, list, staging)?;
            let old = std::mem::replace(&mut self.ranges, ranges);
            staging.extend([old.vertices, old.indices]);
        }
        Ok(())
    }

    // Draws the ground and the water beyond the map again, after its vista
    // changed. Replaced buffers move to `staging`.
    unsafe fn follow_vista(
        &mut self,
        device: &ID3D12Device,
        list: &ID3D12GraphicsCommandList,
        staging: &mut Vec<ID3D12Resource>,
        terrain: &Terrain,
        around: &Surroundings,
    ) -> Result<()> {
        let map = terrain.map();
        let water_level = terrain.constants().water_level;
        let lake = upload_lake(device, list, staging, map, around, water_level)?;
        if let Some(old) = std::mem::replace(&mut self.lake, lake) {
            staging.extend([old.vertices, old.indices]);
        }
        self.lake_spills = water_spills(map, water_level);
        let ranges = GpuMesh::upload(outer_ranges(map, around), device, list, staging)?;
        let old = std::mem::replace(&mut self.ranges, ranges);
        staging.extend([old.vertices, old.indices]);
        Ok(())
    }

    // Scatters the tiles under `changes` again. The trees of the others are
    // copied from the old instance buffer on the GPU.
    unsafe fn update_forest(
        &mut self,
        device: &ID3D12Device,
        list: &ID3D12GraphicsCommandList,
        staging: &mut Vec<ID3D12Resource>,
        terrain: &Terrain,
        water: Option<&Water>,
        changes: &Changes,
    ) -> Result<()> {
        let map = terrain.map();
        let mut touched = BTreeSet::new();
        for change in changes.iter() {
            // A tree also reads the ground 4 m further along each axis.
            let lo = map.position(change.rect.min.x, change.rect.min.y) - map.step_m - 4.0;
            let hi = map.position(change.rect.max.x - 1, change.rect.max.y - 1) + map.step_m;
            touched.extend(tiles_under(map, lo, hi));
        }
        self.scatter_again(device, list, staging, terrain, water, touched)
    }

    // Scatters the tiles under `area` again, after the trees placed by hand or
    // the erased discs changed there.
    unsafe fn update_trees(
        &mut self,
        device: &ID3D12Device,
        list: &ID3D12GraphicsCommandList,
        staging: &mut Vec<ID3D12Resource>,
        terrain: &Terrain,
        water: Option<&Water>,
        area: Area,
    ) -> Result<()> {
        let touched = tiles_under(terrain.map(), area.min, area.max).collect();
        self.scatter_again(device, list, staging, terrain, water, touched)
    }

    unsafe fn scatter_again(
        &mut self,
        device: &ID3D12Device,
        list: &ID3D12GraphicsCommandList,
        staging: &mut Vec<ID3D12Resource>,
        terrain: &Terrain,
        water: Option<&Water>,
        touched: BTreeSet<u32>,
    ) -> Result<()> {
        let map = terrain.map();
        let water_level = terrain.constants().water_level;
        let by_hand = TileTrees::new(map);
        let touched: Vec<u32> = touched.into_iter().collect();
        let scattered: Vec<(usize, Tile)> = touched
            .into_par_iter()
            .map(|i| {
                (
                    i as usize,
                    scatter_tile(map, water_level, water, &by_hand, i),
                )
            })
            .filter(|(i, tile)| tile.trees != self.forest[*i].trees)
            .collect();
        if scattered.is_empty() {
            return Ok(());
        }

        let old_counts: Vec<u64> = self
            .forest
            .iter()
            .map(|tile| tile.trees.len() as u64)
            .collect();
        let mut fresh = Vec::new();
        let mut changed = vec![false; self.forest.len()];
        for (i, tile) in scattered {
            fresh.extend_from_slice(&tile.trees);
            changed[i] = true;
            self.forest[i] = tile;
        }
        let tree_count: usize = self.forest.iter().map(|tile| tile.trees.len()).sum();
        let instances = buffer_with_flags(
            device,
            tree_count.max(1) as u64 * 16,
            D3D12_HEAP_TYPE_DEFAULT,
            D3D12_RESOURCE_STATE_COMMON,
            D3D12_RESOURCE_FLAG_ALLOW_UNORDERED_ACCESS,
        )?;
        let source = buffer(
            device,
            fresh.len().max(1) as u64 * 16,
            D3D12_HEAP_TYPE_UPLOAD,
            D3D12_RESOURCE_STATE_GENERIC_READ,
        )?;
        upload(&source, &fresh)?;
        // Ranges of the new buffer, in trees: whether they are fresh, where they
        // come from, where they go and their length. Neighbours are joined.
        let mut copies: Vec<(bool, u64, u64, u64)> = Vec::new();
        let (mut old, mut new, mut staged) = (0, 0, 0);
        for ((tile, &old_count), &changed) in self.forest.iter().zip(&old_counts).zip(&changed) {
            let count = tile.trees.len() as u64;
            let from = if changed { staged } else { old };
            match copies.last_mut() {
                Some(last) if last.0 == changed && last.1 + last.3 == from => last.3 += count,
                _ if count > 0 => copies.push((changed, from, new, count)),
                _ => {}
            }
            old += old_count;
            new += count;
            if changed {
                staged += count;
            }
        }
        for &(fresh, from, to, count) in &copies {
            let from_buffer = if fresh { &source } else { &self.instances };
            list.CopyBufferRegion(&instances, to * 16, from_buffer, from * 16, count * 16);
        }
        // With no tree left, nothing was copied and nothing reads the buffer.
        if !copies.is_empty() {
            transition(
                list,
                &instances,
                D3D12_RESOURCE_STATE_COPY_DEST,
                D3D12_RESOURCE_STATE_NON_PIXEL_SHADER_RESOURCE,
            );
        }
        staging.push(source);
        staging.push(std::mem::replace(&mut self.instances, instances));
        let stands = stands_of(map, &self.forest);
        self.tree_count = tree_count as u32;
        self.stand_count = stands.len() as u32;
        let (stands, commands) = stand_buffers(device, list, staging, stands)?;
        staging.push(std::mem::replace(&mut self.stands, stands));
        staging.push(std::mem::replace(&mut self.commands, commands));
        Ok(())
    }
}

/// Records the upload of a picture that cards are cut out of, with all its
/// levels, and writes its view into `view`.
unsafe fn upload_cutout(
    device: &ID3D12Device,
    list: &ID3D12GraphicsCommandList,
    staging: &mut Vec<ID3D12Resource>,
    view: D3D12_CPU_DESCRIPTOR_HANDLE,
    picture: &Texture,
) -> Result<ID3D12Resource> {
    let [width, height] = picture.size;
    let levels = width.min(height).ilog2() as usize + 1;
    let mut desc = texture(
        width,
        height,
        DXGI_FORMAT_R8G8B8A8_UNORM_SRGB,
        D3D12_RESOURCE_FLAG_NONE,
    );
    desc.MipLevels = levels as u16;
    upload_mips(
        device,
        list,
        view,
        staging,
        &desc,
        &[&picture.cutout_mips(levels)],
    )
}

/// The pictures of the trees: the spray of needles of the tone of a species, and
/// the crossed cards.
unsafe fn upload_pictures(
    device: &ID3D12Device,
    list: &ID3D12GraphicsCommandList,
    staging: &mut Vec<ID3D12Resource>,
    views: [D3D12_CPU_DESCRIPTOR_HANDLE; 2],
    tone: f32,
    billboard: &Texture,
) -> Result<[ID3D12Resource; 2]> {
    Ok([
        upload_cutout(device, list, staging, views[0], &needle_albedo(tone))?,
        upload_cutout(device, list, staging, views[1], billboard)?,
    ])
}

unsafe fn upload_levels(
    device: &ID3D12Device,
    list: &ID3D12GraphicsCommandList,
    staging: &mut Vec<ID3D12Resource>,
    levels: [MapMesh; LEVELS],
) -> Result<[GpuMesh; LEVELS]> {
    let meshes = levels.map(|mesh| GpuMesh::upload_tree(mesh, device, list, staging));
    // `try_map` is not stable.
    let mut done = Vec::with_capacity(LEVELS);
    for mesh in meshes {
        done.push(mesh?);
    }
    Ok(done.try_into().unwrap_or_else(|_| unreachable!()))
}

pub(super) struct Landscape {
    pipes: SceneryPipelines,
    /// The tree of the forest, and the species that these meshes grew from.
    meshes: [GpuMesh; LEVELS],
    species: ConiferParams,
    /// The pictures that the cards of the trees wear: a spray of needles, and the
    /// tree seen from the side. Their descriptors, and the table that binds both.
    pictures: [ID3D12Resource; 2],
    picture_views: [D3D12_CPU_DESCRIPTOR_HANDLE; 2],
    pictures_table: D3D12_GPU_DESCRIPTOR_HANDLE,
    scenery: Scenery,
    last_view: Option<ForestView>,
    /// Whether any water may be on screen in the frame that is recorded.
    water_visible: bool,
}

impl Landscape {
    pub(super) fn cloud_shadow(&self) -> &ID3D12PipelineState {
        &self.pipes.cloud_shadow
    }
    pub(super) unsafe fn new(
        device: &ID3D12Device,
        list: &ID3D12GraphicsCommandList,
        staging: &mut Vec<ID3D12Resource>,
        terrain: &Terrain,
        around: &Surroundings,
        pipes: SceneryPipelines,
        (picture_views, pictures_table): (
            [D3D12_CPU_DESCRIPTOR_HANDLE; 2],
            D3D12_GPU_DESCRIPTOR_HANDLE,
        ),
    ) -> Result<Self> {
        let species = ConiferParams::default();
        let trees = map_trees(&species);
        Ok(Self {
            scenery: Scenery::new(device, list, staging, terrain, around, None)?,
            meshes: upload_levels(device, list, staging, trees.levels)?,
            species,
            pictures: upload_pictures(
                device,
                list,
                staging,
                picture_views,
                species.tone,
                &trees.billboard_picture,
            )?,
            picture_views,
            pictures_table,
            pipes,
            last_view: None,
            water_visible: false,
        })
    }

    pub(super) fn species(&self) -> &ConiferParams {
        &self.species
    }

    /// Grows the trees of the forest again from `species`. The meshes that the
    /// frames in flight draw stay alive until the commands end.
    pub(super) unsafe fn set_species(
        &mut self,
        device: &ID3D12Device,
        list: &ID3D12GraphicsCommandList,
        staging: &mut Vec<ID3D12Resource>,
        species: &ConiferParams,
    ) -> Result<()> {
        let trees = map_trees(species);
        let meshes = upload_levels(device, list, staging, trees.levels)?;
        for old in std::mem::replace(&mut self.meshes, meshes) {
            staging.extend([old.vertices, old.indices]);
        }
        let pictures = upload_pictures(
            device,
            list,
            staging,
            self.picture_views,
            species.tone,
            &trees.billboard_picture,
        )?;
        staging.extend(std::mem::replace(&mut self.pictures, pictures));
        self.species = *species;
        // The commands that cull the forest hold the index counts of the meshes.
        self.last_view = None;
        Ok(())
    }

    /// Follows another terrain. The GPU must be idle.
    pub(super) unsafe fn rebuild(
        &mut self,
        device: &ID3D12Device,
        list: &ID3D12GraphicsCommandList,
        staging: &mut Vec<ID3D12Resource>,
        terrain: &Terrain,
        around: &Surroundings,
        water: Option<&Water>,
    ) -> Result<()> {
        self.scenery = Scenery::new(device, list, staging, terrain, around, water)?;
        self.last_view = None;
        Ok(())
    }

    /// Follows an edit of the areas of `changes` of the terrain on screen. The
    /// trees settle on the ground with the next refinement of the terrain.
    pub(super) unsafe fn update(
        &mut self,
        device: &ID3D12Device,
        list: &ID3D12GraphicsCommandList,
        staging: &mut Vec<ID3D12Resource>,
        terrain: &Terrain,
        around: &Surroundings,
        follow: &Follow,
    ) -> Result<()> {
        self.scenery
            .update(device, list, staging, terrain, around, follow)?;
        self.last_view = None;
        Ok(())
    }

    /// Follows a change of the vista of the terrain on screen.
    pub(super) unsafe fn update_vista(
        &mut self,
        device: &ID3D12Device,
        list: &ID3D12GraphicsCommandList,
        staging: &mut Vec<ID3D12Resource>,
        terrain: &Terrain,
        around: &Surroundings,
    ) -> Result<()> {
        self.scenery
            .follow_vista(device, list, staging, terrain, around)?;
        self.last_view = None;
        Ok(())
    }

    /// Follows an edit of the trees placed by hand, in the tiles under `area`.
    pub(super) unsafe fn update_trees(
        &mut self,
        device: &ID3D12Device,
        list: &ID3D12GraphicsCommandList,
        staging: &mut Vec<ID3D12Resource>,
        terrain: &Terrain,
        water: Option<&Water>,
        area: Area,
    ) -> Result<()> {
        self.scenery
            .update_trees(device, list, staging, terrain, water, area)?;
        self.last_view = None;
        Ok(())
    }

    /// Trees and stands of the forest, for the startup report.
    pub(super) fn forest_size(&self) -> (u32, u32) {
        (self.scenery.tree_count, self.scenery.stand_count)
    }

    pub(super) unsafe fn prepare_forest_draws(
        &mut self,
        list: &ID3D12GraphicsCommandList,
        constants: u64,
        frame: &Frame,
    ) -> bool {
        let view = ForestView {
            camera: frame.view_projection,
            lights: frame.light_projection,
            eye: frame.camera,
        };
        if self.last_view.as_ref() == Some(&view) {
            return false;
        }
        let indirect = D3D12_RESOURCE_STATE_INDIRECT_ARGUMENT;
        let uav = D3D12_RESOURCE_STATE_UNORDERED_ACCESS;
        let previous = if self.last_view.is_some() {
            indirect
        } else {
            D3D12_RESOURCE_STATE_COMMON
        };
        transition(list, &self.scenery.commands, previous, uav);
        list.SetComputeRootSignature(&self.pipes.forest_root);
        list.SetComputeRootConstantBufferView(0, constants);
        list.SetComputeRootShaderResourceView(1, self.scenery.stands.GetGPUVirtualAddress());
        list.SetComputeRootUnorderedAccessView(3, self.scenery.commands.GetGPUVirtualAddress());
        let mut params = [self.scenery.stand_count; LEVELS + 1];
        for (param, mesh) in params[1..].iter_mut().zip(&self.meshes) {
            *param = mesh.count;
        }
        list.SetComputeRoot32BitConstants(4, params.len() as u32, params.as_ptr().cast(), 0);
        list.SetPipelineState(&self.pipes.cull_forest);
        list.Dispatch(FOREST_VIEW_COUNT as u32, 1, 1);
        transition(list, &self.scenery.commands, uav, indirect);
        self.last_view = Some(view);
        true
    }

    pub(super) unsafe fn anchor_trees(
        &self,
        list: &ID3D12GraphicsCommandList,
        frame: u64,
        terrain: &Terrain,
    ) {
        if self.scenery.tree_count == 0 {
            return;
        }
        let srv = D3D12_RESOURCE_STATE_NON_PIXEL_SHADER_RESOURCE;
        let uav = D3D12_RESOURCE_STATE_UNORDERED_ACCESS;
        transition(list, &self.scenery.instances, srv, uav);
        list.SetComputeRootSignature(&self.pipes.forest_root);
        list.SetComputeRootConstantBufferView(0, frame);
        terrain.bind_active_surface(list, 1, 2);
        list.SetComputeRootUnorderedAccessView(3, self.scenery.instances.GetGPUVirtualAddress());
        list.SetComputeRoot32BitConstant(4, self.scenery.tree_count, 0);
        list.SetPipelineState(&self.pipes.anchor_trees);
        // A dispatch has at most 65535 groups.
        list.Dispatch(self.scenery.tree_count.div_ceil(64).min(65_535), 1, 1);
        transition(list, &self.scenery.instances, uav, srv);
    }

    unsafe fn draw_trees(
        &self,
        list: &ID3D12GraphicsCommandList,
        view: usize,
        projection: Projection,
    ) {
        if self.scenery.stand_count == 0 {
            return;
        }
        list.SetGraphicsRootShaderResourceView(4, self.scenery.instances.GetGPUVirtualAddress());
        for (lod, mesh) in self.meshes.iter().enumerate() {
            mesh.bind(list);
            list.SetGraphicsRoot32BitConstant(1, projection as u32 | ((lod as u32) << 2), 0);
            let count_offset =
                (LODS_PER_VIEW * view + lod) as u64 * stream_size(self.scenery.stand_count);
            list.ExecuteIndirect(
                &self.pipes.forest_draw,
                self.scenery.stand_count,
                &self.scenery.commands,
                count_offset + COMMAND_COUNT_BYTES,
                Some(&self.scenery.commands),
                count_offset,
            );
        }
    }

    /// Whether any lake or river may be on screen, which is when the water
    /// passes have work: the last `see_water` said so.
    pub(super) fn has_water(&self) -> bool {
        self.water_visible
    }

    /// Decides for the frame that is recorded whether the water passes run.
    /// `open` is a sea to the horizon, which is always in view. Otherwise the
    /// water is in view if a box around a part of a lake or the rivers
    /// touches the view, as `sees_box` tells.
    pub(super) fn see_water(&mut self, open: bool, sight: &crate::scene::Sight) {
        self.water_visible = [&self.scenery.lake, &self.scenery.inland]
            .into_iter()
            .flatten()
            .any(|water| open || water.bounds.iter().any(|&(lo, hi)| sight.sees_box(lo, hi)));
    }

    pub(super) unsafe fn surfaces(&self, list: &ID3D12GraphicsCommandList, pass: SurfacePass) {
        list.SetGraphicsRoot32BitConstant(1, 0, 0);
        list.SetPipelineState(self.pipes.land.get(pass));
        self.scenery.ranges.draw(list);
        // The geometry pass draws the water apart, over the scene that it lets through.
        if !matches!(pass, SurfacePass::Geometry) {
            self.water(list, pass);
        }
        list.SetPipelineState(self.pipes.pine.get(pass));
        list.SetGraphicsRootDescriptorTable(TREE_PICTURES_ROOT, self.pictures_table);
        self.draw_trees(list, CAMERA_VIEW, Projection::Camera);
    }

    /// Draws the lakes and the rivers.
    pub(super) unsafe fn water(&self, list: &ID3D12GraphicsCommandList, pass: SurfacePass) {
        list.SetGraphicsRoot32BitConstant(1, 0, 0);
        for water in [&self.scenery.lake, &self.scenery.inland]
            .into_iter()
            .flatten()
        {
            list.SetPipelineState(self.pipes.lake.get(pass));
            water.draw(list);
        }
    }

    pub(super) unsafe fn shadows(&self, list: &ID3D12GraphicsCommandList, cascade: usize) {
        list.SetGraphicsRoot32BitConstant(1, Projection::Shadow as u32, 0);
        list.SetPipelineState(&self.pipes.range_shadow);
        self.scenery.ranges.draw(list);
        list.SetPipelineState(&self.pipes.pine_shadow);
        list.SetGraphicsRootDescriptorTable(TREE_PICTURES_ROOT, self.pictures_table);
        self.draw_trees(list, FIRST_SHADOW_VIEW + cascade, Projection::Shadow);
    }
}
