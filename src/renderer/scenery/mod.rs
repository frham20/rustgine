//! The scenery of the map: the lakes and the ranges around it, and the
//! forest, which the GPU culls and draws.

mod forest;
mod grove;
mod inland;
mod meshes;

use self::forest::{forest_grid, scatter_tile, tiles_under, Tile, TileTrees};
use self::grove::Grove;
use self::inland::{Inland, InlandPatches};
pub(super) use self::meshes::{lake_mesh, on_edge, water_changed, water_spills, Mesh};
use self::meshes::{outer_ranges, GpuMesh};
use super::models::{Drawing, Models, Scattered};
use crate::{
    ecs::id::ModelId,
    gpu::{drew, transition, uav_barrier, Descriptors},
    models::model::{Distances, MAX_LEVELS},
    pipeline::{SceneryPipelines, SurfacePass, FOREST_CONSTANTS, TREE_LIST_ROOT},
    scene::{Frame, SHADOW_CASCADES},
    terrain::{
        ground::Ground,
        map::TerrainMap,
        quadtree::{Lod, View},
        surroundings::Surroundings,
        trees::Area,
        water::{patches::Patches, Water},
        Changes, Projection, Terrain,
    },
};
use glam::Vec2;
use rayon::prelude::*;
use std::collections::BTreeSet;
use windows::{core::Result, Win32::Graphics::Direct3D12::*};

#[derive(PartialEq)]
struct ForestView {
    camera: [f32; 16],
    lights: [[f32; 16]; SHADOW_CASCADES],
    eye: [f32; 4],
}

// View order and the layout of the commands match forest_cull.hlsl.
const CAMERA_VIEW: usize = 0;
const FIRST_SHADOW_VIEW: usize = 1;
const FOREST_VIEW_COUNT: usize = FIRST_SHADOW_VIEW + SHADOW_CASCADES;
const LODS_PER_VIEW: usize = MAX_LEVELS;

/// What the scenery follows after an edit.
pub(super) struct Follow<'a> {
    /// The lakes and rivers that the map has now.
    pub water: Option<&'a Water>,
    /// The areas of the relief that changed.
    pub changes: &'a Changes,
    /// Those and the areas where the water or its banks changed.
    pub scenery: &'a Changes,
    /// The meshes of the water, where another thread built them.
    pub meshes: Option<WaterMeshes>,
}

/// The meshes of the water of a map, as the CPU builds them.
pub(super) struct WaterMeshes {
    pub inland: Patches,
    /// The sea, where the changes can have moved it, and whether water spills over
    /// the edge of the map.
    pub lake: Option<(Mesh, bool)>,
}

/// The parts of the scenery that follow the map.
struct Scenery {
    lake: Option<GpuMesh>,
    /// The water goes on past the edge of the map.
    lake_spills: bool,
    /// The lakes and rivers above the water level.
    inland: Option<Inland>,
    ranges: GpuMesh,
    /// The trees of the forest, a grove for each tree of the biomes of the ground.
    groves: Vec<Grove>,
}

/// Sows the whole forest, a list of tiles for each tree of the biomes.
fn sow(map: &TerrainMap, water_level: f32, water: Option<&Water>) -> Vec<Vec<Tile>> {
    let (tiles, _) = forest_grid(map);
    let by_hand = TileTrees::new(map);
    let sown: Vec<Vec<Tile>> = (0..tiles * tiles)
        .into_par_iter()
        .map(|tile| scatter_tile(map, water_level, water, &by_hand, tile))
        .collect();
    let mut forests: Vec<Vec<Tile>> = (map.ground.trees())
        .map(|_| Vec::with_capacity(sown.len()))
        .collect();
    for tile in sown {
        for (forest, tile) in forests.iter_mut().zip(tile) {
            forest.push(tile);
        }
    }
    forests
}

unsafe fn upload_groves(
    device: &ID3D12Device,
    list: &ID3D12GraphicsCommandList,
    staging: &mut Vec<ID3D12Resource>,
    map: &TerrainMap,
    water_level: f32,
    water: Option<&Water>,
) -> Result<Vec<Grove>> {
    sow(map, water_level, water)
        .into_iter()
        .map(|forest| Grove::new(device, list, staging, map, forest))
        .collect()
}

unsafe fn upload_lake(
    device: &ID3D12Device,
    list: &ID3D12GraphicsCommandList,
    staging: &mut Vec<ID3D12Resource>,
    lake: Mesh,
) -> Result<Option<GpuMesh>> {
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
) -> Result<Option<Inland>> {
    match water {
        Some(water) => Inland::upload(device, list, staging, Patches::new(water, map)),
        None => Ok(None),
    }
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
        let groves = upload_groves(device, list, staging, map, water_level, water)?;
        Ok(Self {
            lake: upload_lake(device, list, staging, lake_mesh(map, around, water_level))?,
            lake_spills: water_spills(map, water_level),
            inland: upload_inland(device, list, staging, map, water)?,
            ranges: GpuMesh::upload(outer_ranges(map, around), device, list, staging)?,
            groves,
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
        follow: Follow,
    ) -> Result<()> {
        let Follow {
            water,
            changes,
            scenery,
            meshes,
        } = follow;
        let map = terrain.map();
        let water_level = terrain.constants().water_level;
        self.update_forest(device, list, staging, terrain, water, scenery)?;
        let (inland, lake) = match meshes {
            Some(meshes) => (
                Some(Inland::upload(device, list, staging, meshes.inland)?),
                meshes.lake,
            ),
            None => (
                water
                    .map(|water| upload_inland(device, list, staging, map, Some(water)))
                    .transpose()?,
                water_changed(map, water_level, self.lake_spills, changes).then(|| {
                    (
                        lake_mesh(map, around, water_level),
                        water_spills(map, water_level),
                    )
                }),
            ),
        };
        if let Some(inland) = inland {
            if let Some(old) = std::mem::replace(&mut self.inland, inland) {
                staging.push(old.vertices);
            }
        }
        if let Some((mesh, spills)) = lake {
            let lake = upload_lake(device, list, staging, mesh)?;
            if let Some(old) = std::mem::replace(&mut self.lake, lake) {
                staging.extend([old.vertices, old.indices]);
            }
            self.lake_spills = spills;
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
        let lake = upload_lake(device, list, staging, lake_mesh(map, around, water_level))?;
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
        let scattered: Vec<(usize, Vec<Tile>)> = touched
            .into_par_iter()
            .map(|i| {
                (
                    i as usize,
                    scatter_tile(map, water_level, water, &by_hand, i),
                )
            })
            .collect();
        // What each grove gets: the tiles whose trees are not those that it has.
        let mut fresh: Vec<Vec<(usize, Tile)>> = self.groves.iter().map(|_| Vec::new()).collect();
        for (i, tiles) in scattered {
            for ((grove, list), tile) in self.groves.iter().zip(&mut fresh).zip(tiles) {
                if tile.trees != grove.forest[i].trees {
                    list.push((i, tile));
                }
            }
        }
        for (grove, scattered) in self.groves.iter_mut().zip(fresh) {
            if !scattered.is_empty() {
                grove.replace_tiles(device, list, staging, map, scattered)?;
            }
        }
        Ok(())
    }

    /// Sows the forest again from the ground of the terrain. Replaced buffers move
    /// to `staging`.
    unsafe fn resow(
        &mut self,
        device: &ID3D12Device,
        list: &ID3D12GraphicsCommandList,
        staging: &mut Vec<ID3D12Resource>,
        terrain: &Terrain,
        water: Option<&Water>,
    ) -> Result<()> {
        let water_level = terrain.constants().water_level;
        let groves = upload_groves(device, list, staging, terrain.map(), water_level, water)?;
        for old in std::mem::replace(&mut self.groves, groves) {
            staging.extend([
                old.instances,
                old.stands,
                old.counts,
                old.lists,
                old.commands,
            ]);
        }
        Ok(())
    }
}

/// What culling needs to know of the copies of a grove, besides where they are.
struct Cull {
    /// Where each level gives way to the next.
    ends: [f32; MAX_LEVELS],
    /// As `ForestCull` in forest_cull.hlsl.
    half_width: f32,
    center_height: f32,
    half_height: f32,
    stand_reach: f32,
    shadow_lod_bias: u32,
    last_level: u32,
}

impl Cull {
    /// The copies of a model, the largest at `largest` times its size.
    fn new(model: &Scattered, largest: f32) -> Self {
        Self {
            ends: model.distances.level_ends(model.levels),
            half_width: model.half_width,
            center_height: model.center_height,
            half_height: model.half_height,
            stand_reach: model.reach * largest,
            shadow_lod_bias: model.distances.shadow_lod_bias,
            last_level: model.levels as u32 - 1,
        }
    }

    fn constants(&self, stands: u32, trees: u32) -> [u32; FOREST_CONSTANTS as usize] {
        let mut params = [0; FOREST_CONSTANTS as usize];
        params[..MAX_LEVELS].copy_from_slice(&self.ends.map(f32::to_bits));
        params[MAX_LEVELS..MAX_LEVELS + 2].copy_from_slice(&[stands, trees]);
        let space = [
            self.half_width,
            self.center_height,
            self.half_height,
            self.stand_reach,
        ];
        params[MAX_LEVELS + 2..MAX_LEVELS + 6].copy_from_slice(&space.map(f32::to_bits));
        params[MAX_LEVELS + 6..].copy_from_slice(&[self.shadow_lod_bias, self.last_level]);
        params
    }
}

/// The copies that the forest of the scene has sown, for what runs into them.
#[derive(Clone, Copy)]
pub struct Forest<'a> {
    pub(in crate::renderer) landscape: &'a Landscape,
    pub(in crate::renderer) map: &'a TerrainMap,
}

impl Forest<'_> {
    /// Tells `each` the copies whose origin is within `reach` of `at` on the map plane:
    /// their model, their origin and their scale.
    pub fn near(&self, at: Vec2, reach: f32, each: impl FnMut(ModelId, Vec2, f32)) {
        self.landscape.copies_near(self.map, at, reach, each);
    }
}

pub(in crate::renderer) struct Landscape {
    pipes: SceneryPipelines,
    /// The models that the biomes sow, which the groves of the forest are in the order
    /// of. `Models` draws them.
    sets: Vec<ModelId>,
    /// What the culling knew of each of those models when it last ran.
    model_states: Vec<Option<(u64, Distances)>>,
    scenery: Scenery,
    last_view: Option<ForestView>,
    /// Whether any water may be on screen in the frame that is recorded.
    water_visible: bool,
    /// The patches of lakes and rivers that it draws.
    inland_patches: InlandPatches,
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
    ) -> Result<Self> {
        let mut landscape = Self {
            scenery: Scenery::new(device, list, staging, terrain, around, None)?,
            sets: Vec::new(),
            model_states: Vec::new(),
            pipes,
            last_view: None,
            water_visible: false,
            inland_patches: InlandPatches::default(),
        };
        landscape.set_models(&terrain.map().ground);
        Ok(landscape)
    }

    /// Whether the models of the forest are those of `ground`.
    pub(super) fn shows(&self, ground: &Ground) -> bool {
        self.sets
            .iter()
            .copied()
            .eq(ground.trees().map(|tree| tree.model))
    }

    /// Takes the models of the biomes of `ground` as those of the forest. It has to be
    /// sown again if they are not as many as before: see `resow`.
    pub(super) fn set_models(&mut self, ground: &Ground) {
        self.sets = ground.trees().map(|tree| tree.model).collect();
        // The commands that cull the forest hold the parts of the models.
        self.last_view = None;
    }

    /// Sows the forest again from the ground of the terrain.
    pub(super) unsafe fn resow(
        &mut self,
        device: &ID3D12Device,
        list: &ID3D12GraphicsCommandList,
        staging: &mut Vec<ID3D12Resource>,
        terrain: &Terrain,
        water: Option<&Water>,
    ) -> Result<()> {
        self.scenery.resow(device, list, staging, terrain, water)?;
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
    /// trees settle on the ground in the next frame.
    pub(super) unsafe fn update(
        &mut self,
        device: &ID3D12Device,
        list: &ID3D12GraphicsCommandList,
        staging: &mut Vec<ID3D12Resource>,
        terrain: &Terrain,
        around: &Surroundings,
        follow: Follow,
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

    /// Whether water spills over the edge of the map, as its sea was last drawn.
    pub(super) fn lake_spills(&self) -> bool {
        self.scenery.lake_spills
    }

    /// Tells `each` the copies of the forest of `map` whose origin is within `reach` of
    /// `at` on the map plane: their model, their origin and their scale.
    pub(super) fn copies_near(
        &self,
        map: &TerrainMap,
        at: Vec2,
        reach: f32,
        mut each: impl FnMut(ModelId, Vec2, f32),
    ) {
        for tile in tiles_under(map, at - reach, at + reach) {
            for (grove, &model) in self.scenery.groves.iter().zip(&self.sets) {
                let Some(tile) = grove.forest.get(tile as usize) else {
                    continue;
                };
                for &[x, _, z, scale] in &tile.trees {
                    let foot = Vec2::new(x, z);
                    if foot.distance_squared(at) <= reach * reach {
                        each(model, foot, scale);
                    }
                }
            }
        }
    }

    /// Trees and stands of the forest, for the startup report.
    pub(super) fn forest_size(&self) -> (u32, u32) {
        self.scenery
            .groves
            .iter()
            .fold((0, 0), |(trees, stands), grove| {
                (trees + grove.tree_count, stands + grove.stand_count)
            })
    }

    /// Whether the forest changed in more than what the view sees of it, since the last
    /// culling: it was sown or edited, or what it draws came, changed or went. Call it
    /// before `prepare_forest_draws`.
    pub(super) fn forest_renewed(&mut self, models: &Models) -> bool {
        // A model that came, changed or went changes what is culled of it.
        let states = self.sets.iter().map(|set| {
            let model = models.scattered(*set)?;
            Some((model.stamp, model.distances))
        });
        if !states.clone().eq(self.model_states.iter().copied()) {
            self.model_states.clear();
            self.model_states.extend(states);
            self.last_view = None;
        }
        self.last_view.is_none()
    }

    /// Culls the forest for the camera and the cascades of the frame, unless it was
    /// done for the same view.
    pub(super) unsafe fn prepare_forest_draws(
        &mut self,
        list: &ID3D12GraphicsCommandList,
        constants: u64,
        frame: &Frame,
        models: &Models,
    ) {
        let view = ForestView {
            camera: frame.steady_view_projection,
            lights: frame.light_projection,
            eye: frame.camera,
        };
        if self.last_view.as_ref() == Some(&view) {
            return;
        }
        let indirect = D3D12_RESOURCE_STATE_INDIRECT_ARGUMENT;
        let read = D3D12_RESOURCE_STATE_NON_PIXEL_SHADER_RESOURCE;
        let uav = D3D12_RESOURCE_STATE_UNORDERED_ACCESS;
        list.SetComputeRootSignature(&self.pipes.cull_root);
        list.SetComputeRootConstantBufferView(0, constants);
        let groves = self.scenery.groves.iter_mut().zip(&self.sets);
        for (grove, &set) in groves.filter(|(grove, _)| grove.stand_count != 0) {
            // The forest of a model of the library shows once it is loaded.
            let Some(model) = models.scattered(set) else {
                continue;
            };
            let cull = Cull::new(&model, grove.largest);
            let (lists_before, commands_before) = if grove.culled {
                (read, indirect)
            } else {
                (D3D12_RESOURCE_STATE_COMMON, D3D12_RESOURCE_STATE_COMMON)
            };
            transition(list, &grove.lists, lists_before, uav);
            list.SetComputeRootShaderResourceView(1, grove.stands.GetGPUVirtualAddress());
            list.SetComputeRootShaderResourceView(2, grove.instances.GetGPUVirtualAddress());
            list.SetComputeRootUnorderedAccessView(3, grove.counts.GetGPUVirtualAddress());
            list.SetComputeRootUnorderedAccessView(4, grove.lists.GetGPUVirtualAddress());
            let params = cull.constants(grove.stand_count, grove.tree_count);
            list.SetComputeRoot32BitConstants(6, params.len() as u32, params.as_ptr().cast(), 0);
            let (stands, views, levels) = (
                grove.stand_count,
                FOREST_VIEW_COUNT as u32,
                LODS_PER_VIEW as u32,
            );
            list.SetPipelineState(&self.pipes.count_forest);
            drew();
            list.Dispatch(stands, views, 1);
            uav_barrier(list);
            list.SetPipelineState(&self.pipes.scan_forest);
            drew();
            list.Dispatch(views, levels, 1);
            uav_barrier(list);
            list.SetPipelineState(&self.pipes.scatter_forest);
            drew();
            list.Dispatch(stands, views, 1);
            transition(list, &grove.lists, uav, read);
            transition(list, &grove.commands, commands_before, uav);
            list.SetComputeRootUnorderedAccessView(5, grove.commands.GetGPUVirtualAddress());
            list.SetComputeRootShaderResourceView(7, model.part_table);
            list.SetPipelineState(&self.pipes.parts_forest);
            drew();
            list.Dispatch(model.part_count, views, 1);
            transition(list, &grove.commands, uav, indirect);
            grove.culled = true;
        }
        self.last_view = Some(view);
    }

    pub(super) unsafe fn anchor_trees(
        &self,
        list: &ID3D12GraphicsCommandList,
        frame: u64,
        terrain: &Terrain,
    ) {
        let srv = D3D12_RESOURCE_STATE_NON_PIXEL_SHADER_RESOURCE;
        let uav = D3D12_RESOURCE_STATE_UNORDERED_ACCESS;
        for grove in self.scenery.groves.iter().filter(|g| g.tree_count != 0) {
            transition(list, &grove.instances, srv, uav);
            list.SetComputeRootSignature(&self.pipes.forest_root);
            list.SetComputeRootConstantBufferView(0, frame);
            terrain.bind_compute(list, 1);
            list.SetComputeRootUnorderedAccessView(2, grove.instances.GetGPUVirtualAddress());
            list.SetComputeRoot32BitConstant(3, grove.tree_count, 0);
            list.SetPipelineState(&self.pipes.anchor_trees);
            // A dispatch has at most 65535 groups.
            drew();
            list.Dispatch(grove.tree_count.div_ceil(64).min(65_535), 1, 1);
            transition(list, &grove.instances, uav, srv);
        }
    }

    unsafe fn draw_trees(
        &self,
        list: &ID3D12GraphicsCommandList,
        view: usize,
        drawing: Drawing,
        (models, heap): (&Models, &Descriptors),
    ) {
        for (grove, &set) in self
            .scenery
            .groves
            .iter()
            .zip(&self.sets)
            // The grove of a model that is still loading has not been culled.
            .filter(|(grove, _)| grove.stand_count != 0 && grove.culled)
        {
            list.SetGraphicsRootShaderResourceView(4, grove.instances.GetGPUVirtualAddress());
            list.SetGraphicsRootShaderResourceView(
                TREE_LIST_ROOT,
                grove.lists.GetGPUVirtualAddress(),
            );
            models.draw_scattered(
                list,
                heap,
                set,
                &self.pipes.forest_draw,
                &grove.commands,
                (view, FOREST_VIEW_COUNT),
                drawing,
            );
        }
    }

    /// Whether any lake or river may be on screen, which is when the water
    /// passes have work: the last `see_water` said so.
    pub(super) fn has_water(&self) -> bool {
        self.water_visible
    }

    /// Decides for the frame that is recorded whether the water passes run, and
    /// chooses the patches of its lakes and rivers, with the levels of the ground.
    /// `open` is a sea to the horizon, which is always in view. Otherwise the sea
    /// is in view if a box around a part of it touches the view, as `sees_box`
    /// tells.
    pub(super) unsafe fn see_water(
        &mut self,
        device: &ID3D12Device,
        slot: usize,
        open: bool,
        sight: &crate::scene::Sight,
        (lod, view): (&Lod, &View),
    ) -> Result<()> {
        self.inland_patches
            .show(device, slot, self.scenery.inland.as_ref(), lod, view)?;
        let sea = self.scenery.lake.as_ref();
        self.water_visible = !self.inland_patches.is_empty()
            || sea.is_some_and(|sea| {
                open || sea.bounds.iter().any(|&(lo, hi)| sight.sees_box(lo, hi))
            });
        Ok(())
    }

    /// Draws what is seen through of the trees of the camera, as `Drawing::Glass`.
    pub(super) unsafe fn glass(
        &self,
        list: &ID3D12GraphicsCommandList,
        layered: bool,
        (models, heap): (&Models, &Descriptors),
    ) {
        let drawing = Drawing::Glass { layered };
        self.draw_trees(list, CAMERA_VIEW, drawing, (models, heap));
    }

    /// Whether a model of the trees that are drawn has a material that is seen through.
    pub(super) fn has_glass(&self, models: &Models) -> bool {
        (self.scenery.groves.iter())
            .zip(&self.sets)
            .any(|(grove, &set)| grove.stand_count != 0 && grove.culled && models.has_glass(set))
    }

    pub(super) unsafe fn surfaces(
        &self,
        list: &ID3D12GraphicsCommandList,
        pass: SurfacePass,
        (models, heap): (&Models, &Descriptors),
        terrain: &Terrain,
    ) {
        list.SetGraphicsRoot32BitConstant(1, 0, 0);
        list.SetPipelineState(self.pipes.land.get(pass));
        self.scenery.ranges.draw(list);
        // The geometry pass draws the water apart, over the scene that it lets through.
        if !matches!(pass, SurfacePass::Geometry) {
            self.water(list, pass, terrain);
        }
        self.draw_trees(list, CAMERA_VIEW, Drawing::Surfaces(pass), (models, heap));
    }

    /// Draws the sea, then the lakes and the rivers.
    pub(super) unsafe fn water(
        &self,
        list: &ID3D12GraphicsCommandList,
        pass: SurfacePass,
        terrain: &Terrain,
    ) {
        list.SetGraphicsRoot32BitConstant(1, 0, 0);
        if let Some(sea) = &self.scenery.lake {
            list.SetPipelineState(self.pipes.lake.get(pass));
            sea.draw(list);
        }
        if let Some(inland) = &self.scenery.inland {
            list.SetPipelineState(self.pipes.inland.get(pass));
            self.inland_patches.draw(list, inland, terrain);
        }
    }

    pub(super) unsafe fn shadows(
        &self,
        list: &ID3D12GraphicsCommandList,
        cascade: usize,
        models: &Models,
        heap: &Descriptors,
    ) {
        list.SetGraphicsRoot32BitConstant(1, Projection::Shadow as u32, 0);
        list.SetPipelineState(&self.pipes.range_shadow);
        self.scenery.ranges.draw(list);
        self.draw_trees(
            list,
            FIRST_SHADOW_VIEW + cascade,
            Drawing::Shadow,
            (models, heap),
        );
    }
}
