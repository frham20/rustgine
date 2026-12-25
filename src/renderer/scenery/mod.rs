//! The scenery of the map: the lakes and the ranges around it, and the
//! forest, which the GPU culls and draws.

mod forest;
mod grove;
mod meshes;

use self::forest::{forest_grid, scatter_tile, tiles_under, Tile, TileTrees};
use self::grove::Grove;
use self::meshes::{
    inland_mesh, lake_mesh, on_edge, outer_ranges, water_changed, water_spills, GpuMesh,
};
use super::{
    models::{Models, Scattered},
    sampled_texture::upload_mips,
};
use crate::{
    biomes::biome::{Biome, TreeKind, MAX_TREES},
    cache,
    ecs::id::ModelId,
    gpu::{texture, transition, uav_barrier, Descriptors},
    models::model::Distances,
    pipeline::{
        SceneryPipelines, SurfacePass, FOREST_CONSTANTS, INDEXED_INSTANCE_STRIDE, TREE_LIST_ROOT,
        TREE_PICTURES_ROOT,
    },
    scene::{Frame, SHADOW_CASCADES},
    terrain::{
        map::TerrainMap, surroundings::Surroundings, trees::Area, water::Water, Changes,
        Projection, Terrain,
    },
    trees::{
        lod::LodDistances,
        map_mesh::{MapMesh, MapTrees, LEVELS},
        params::ConiferParams,
        texture::{needle_albedo, Texture},
    },
};
use rayon::prelude::*;
use std::{collections::BTreeSet, sync::Arc};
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

// View order and the layout of the commands match forest_cull.hlsl.
const CAMERA_VIEW: usize = 0;
const FIRST_SHADOW_VIEW: usize = 1;
const FOREST_VIEW_COUNT: usize = FIRST_SHADOW_VIEW + SHADOW_CASCADES;
const LODS_PER_VIEW: usize = LEVELS;

// Past its distance a tree is drawn as a single triangle. Its crown is then a few
// pixels wide on screen, or a few texels wide in a shadow map: in shadows the cards
// end at this distance if the tree's own are farther.
const CARDS_SHADOW_END_M: f32 = 700.0;
/// How deep the foot of a conifer goes into the ground, which hides where its trunk ends.
/// A model stands on its origin, as an entity does.
const CONIFER_SINK_M: f32 = 0.35;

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
    /// The trees of the forest, a grove for each tree of the biome.
    groves: Vec<Grove>,
}

/// Sows the whole forest, a list of tiles for each tree of the biome.
fn sow(map: &TerrainMap, water_level: f32, water: Option<&Water>) -> Vec<Vec<Tile>> {
    let (tiles, _) = forest_grid(map);
    let by_hand = TileTrees::new(map);
    let sown: Vec<Vec<Tile>> = (0..tiles * tiles)
        .into_par_iter()
        .map(|tile| scatter_tile(map, water_level, water, &by_hand, tile))
        .collect();
    let mut forests: Vec<Vec<Tile>> = map
        .biome
        .trees
        .iter()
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
        .zip(&map.biome.trees)
        .map(|(forest, tree)| {
            let model = tree.model_id().is_some();
            Grove::new(device, list, staging, map, forest, model)
        })
        .collect()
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
        let groves = upload_groves(device, list, staging, map, water_level, water)?;
        Ok(Self {
            lake: upload_lake(device, list, staging, map, around, water_level)?,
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

    /// Sows the forest again from the biome of the terrain. Replaced buffers move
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
            staging.extend(old.part_commands);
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
    levels: &[MapMesh; LEVELS],
) -> Result<[GpuMesh; LEVELS]> {
    let meshes = levels
        .iter()
        .map(|mesh| GpuMesh::upload_tree(mesh, device, list, staging));
    // `try_map` is not stable.
    let mut done = Vec::with_capacity(LEVELS);
    for mesh in meshes {
        done.push(mesh?);
    }
    Ok(done.try_into().unwrap_or_else(|_| unreachable!()))
}

/// The descriptors of the two pictures of a tree of the forest: the CPU views
/// that they are written to, and the table that binds both.
pub(super) type PictureSlot = (
    [D3D12_CPU_DESCRIPTOR_HANDLE; 2],
    D3D12_GPU_DESCRIPTOR_HANDLE,
);

/// A tree of the biome as the GPU has it, and the parameters that it grew from.
struct TreeSet {
    params: ConiferParams,
    meshes: [GpuMesh; LEVELS],
    /// The pictures that its cards wear: a spray of needles, and the tree seen
    /// from the side.
    pictures: [ID3D12Resource; 2],
}

impl TreeSet {
    /// Releases the resources to `staging`, where frames in flight may still read
    /// them.
    fn retire(self, staging: &mut Vec<ID3D12Resource>) {
        for mesh in self.meshes {
            staging.extend([mesh.vertices, mesh.indices]);
        }
        staging.extend(self.pictures);
    }
}

/// A tree of the biome, ready to be shown.
pub(super) enum Grown {
    Conifer(ConiferParams, Arc<MapTrees>),
    /// The models are loaded on their own, see `Models`.
    Model(ModelId),
}

/// A tree of the biome as the forest has it.
enum Species {
    Conifer(Box<TreeSet>),
    Model(ModelId),
}

/// What culling needs to know of the trees of a grove, besides where they are.
struct Cull {
    /// Where each level gives way to the next.
    ends: [f32; 4],
    /// The indices of the levels of the meshes.
    indices: [u32; LEVELS],
    /// As `ForestCull` in forest_cull.hlsl.
    half_width: f32,
    center_height: f32,
    half_height: f32,
    cards_shadow_end: f32,
    stand_reach: f32,
}

impl Cull {
    /// A conifer is as wide as it is tall, at most.
    fn conifer(set: &TreeSet, distances: LodDistances) -> Self {
        Self {
            ends: distances.ends_m,
            indices: set.meshes.each_ref().map(|mesh| mesh.count),
            half_width: 0.5,
            center_height: 0.5,
            half_height: 0.5,
            cards_shadow_end: CARDS_SHADOW_END_M,
            stand_reach: 0.0,
        }
    }

    /// The copies of a model, the largest at `largest` times its size. Their draws are
    /// filled from the parts of the model, not from these indices.
    fn model(model: &Scattered, largest: f32) -> Self {
        Self {
            ends: model.distances.level_ends(model.levels),
            indices: [0; LEVELS],
            half_width: model.half_width,
            center_height: model.center_height,
            half_height: model.half_height,
            cards_shadow_end: f32::MAX,
            stand_reach: model.reach * largest,
        }
    }

    fn constants(&self, stands: u32, trees: u32) -> [u32; FOREST_CONSTANTS as usize] {
        let mut params = [0; FOREST_CONSTANTS as usize];
        params[..2].copy_from_slice(&[stands, trees]);
        params[2..6].copy_from_slice(&self.ends.map(f32::to_bits));
        params[6..8].copy_from_slice(&self.indices[LEVELS - 2..]);
        params[8..11].copy_from_slice(&self.indices[..LEVELS - 2]);
        let space = [
            self.half_width,
            self.center_height,
            self.half_height,
            self.cards_shadow_end,
            self.stand_reach,
        ];
        params[11..].copy_from_slice(&space.map(f32::to_bits));
        params
    }
}

pub(super) struct Landscape {
    pipes: SceneryPipelines,
    /// The trees of the biome, which the groves of the forest are in the order of.
    sets: Vec<Species>,
    /// What the culling knew of each tree that is a model when it last ran.
    model_states: Vec<Option<(u64, Distances)>>,
    /// How far each of them is drawn at each level, in the same order.
    distances: Vec<LodDistances>,
    /// Where the pictures of each tree live, for as many trees as a biome has.
    slots: [PictureSlot; MAX_TREES],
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
        slots: [PictureSlot; MAX_TREES],
    ) -> Result<Self> {
        let cooked = cache::root();
        let grown: Vec<_> = terrain
            .map()
            .biome
            .trees
            .iter()
            .map(|tree| match tree.kind {
                TreeKind::Conifer { params, .. } => {
                    let (trees, _) = cache::conifer(&params, cooked.as_deref());
                    Grown::Conifer(params, Arc::new(trees))
                }
                TreeKind::Model { id, .. } => Grown::Model(id),
            })
            .collect();
        let mut landscape = Self {
            scenery: Scenery::new(device, list, staging, terrain, around, None)?,
            sets: Vec::new(),
            model_states: Vec::new(),
            distances: terrain
                .map()
                .biome
                .trees
                .iter()
                .map(|tree| tree.lod())
                .collect(),
            slots,
            pipes,
            last_view: None,
            water_visible: false,
        };
        landscape.set_trees(device, list, staging, &grown)?;
        Ok(landscape)
    }

    /// Whether the trees on screen are those of `biome`: the conifers grown from its
    /// parameters, and its models.
    pub(super) fn shows(&self, biome: &Biome) -> bool {
        self.sets.len() == biome.trees.len()
            && self
                .sets
                .iter()
                .zip(&biome.trees)
                .all(|(set, tree)| match (set, &tree.kind) {
                    (Species::Conifer(set), TreeKind::Conifer { params, .. }) => {
                        set.params == *params
                    }
                    (Species::Model(shown), TreeKind::Model { id, .. }) => shown == id,
                    _ => false,
                })
    }

    /// Shows `grown` as the trees of the forest, one for each tree of the biome.
    /// The meshes that the frames in flight draw stay alive until the commands
    /// end. The pictures are replaced under their descriptors, so the GPU must be
    /// idle. The forest has to be sown again if the trees are not as many as
    /// before: see `resow`.
    pub(super) unsafe fn set_trees(
        &mut self,
        device: &ID3D12Device,
        list: &ID3D12GraphicsCommandList,
        staging: &mut Vec<ID3D12Resource>,
        grown: &[Grown],
    ) -> Result<()> {
        let mut sets = Vec::with_capacity(grown.len());
        for (grown, (views, _)) in grown.iter().zip(&self.slots) {
            sets.push(match grown {
                Grown::Conifer(params, trees) => Species::Conifer(Box::new(TreeSet {
                    params: *params,
                    meshes: upload_levels(device, list, staging, &trees.levels)?,
                    pictures: upload_pictures(
                        device,
                        list,
                        staging,
                        *views,
                        params.tone,
                        &trees.billboard_picture,
                    )?,
                })),
                Grown::Model(id) => Species::Model(*id),
            });
        }
        for old in std::mem::replace(&mut self.sets, sets) {
            if let Species::Conifer(set) = old {
                set.retire(staging);
            }
        }
        // The commands that cull the forest hold the index counts of the meshes.
        self.last_view = None;
        Ok(())
    }

    /// Draws each tree as far as its own distances say, from the next frame. They
    /// are cheap to change: nothing is uploaded, only the culling is recorded again.
    pub(super) fn set_distances(&mut self, distances: impl Iterator<Item = LodDistances>) {
        let distances: Vec<_> = distances.collect();
        if distances != self.distances {
            self.distances = distances;
            self.last_view = None;
        }
    }

    /// Sows the forest again from the biome of the terrain.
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
        self.scenery
            .groves
            .iter()
            .fold((0, 0), |(trees, stands), grove| {
                (trees + grove.tree_count, stands + grove.stand_count)
            })
    }

    pub(super) unsafe fn prepare_forest_draws(
        &mut self,
        list: &ID3D12GraphicsCommandList,
        constants: u64,
        frame: &Frame,
        models: &Models,
    ) -> bool {
        // A model that came, changed or went changes what is culled of it.
        let states: Vec<_> = (self.sets.iter())
            .map(|set| match set {
                Species::Model(id) => {
                    let model = models.scattered(*id)?;
                    Some((model.stamp, model.distances))
                }
                Species::Conifer(_) => None,
            })
            .collect();
        if states != self.model_states {
            self.model_states = states;
            self.last_view = None;
        }
        let view = ForestView {
            camera: frame.view_projection,
            lights: frame.light_projection,
            eye: frame.camera,
        };
        if self.last_view.as_ref() == Some(&view) {
            return false;
        }
        let indirect = D3D12_RESOURCE_STATE_INDIRECT_ARGUMENT;
        let read = D3D12_RESOURCE_STATE_NON_PIXEL_SHADER_RESOURCE;
        let uav = D3D12_RESOURCE_STATE_UNORDERED_ACCESS;
        list.SetComputeRootSignature(&self.pipes.cull_root);
        list.SetComputeRootConstantBufferView(0, constants);
        let groves = self.scenery.groves.iter_mut().zip(&self.sets);
        for (i, (grove, set)) in groves.enumerate().filter(|(_, (g, _))| g.stand_count != 0) {
            let (cull, model) = match set {
                Species::Conifer(set) => {
                    let distances = self.distances.get(i).copied().unwrap_or_default();
                    (Cull::conifer(set, distances), None)
                }
                Species::Model(id) => {
                    // Its forest shows once it is loaded.
                    let Some(model) = models.scattered(*id) else {
                        continue;
                    };
                    (Cull::model(&model, grove.largest), Some(model))
                }
            };
            let (lists_before, commands_before) = if grove.culled {
                (read, indirect)
            } else {
                (D3D12_RESOURCE_STATE_COMMON, D3D12_RESOURCE_STATE_COMMON)
            };
            transition(list, &grove.lists, lists_before, uav);
            transition(list, &grove.commands, commands_before, uav);
            list.SetComputeRootShaderResourceView(1, grove.stands.GetGPUVirtualAddress());
            list.SetComputeRootShaderResourceView(2, grove.instances.GetGPUVirtualAddress());
            list.SetComputeRootUnorderedAccessView(3, grove.counts.GetGPUVirtualAddress());
            list.SetComputeRootUnorderedAccessView(4, grove.lists.GetGPUVirtualAddress());
            list.SetComputeRootUnorderedAccessView(5, grove.commands.GetGPUVirtualAddress());
            let params = cull.constants(grove.stand_count, grove.tree_count);
            list.SetComputeRoot32BitConstants(6, params.len() as u32, params.as_ptr().cast(), 0);
            let (stands, views, levels) = (
                grove.stand_count,
                FOREST_VIEW_COUNT as u32,
                LODS_PER_VIEW as u32,
            );
            list.SetPipelineState(&self.pipes.count_forest);
            list.Dispatch(stands, views, 1);
            uav_barrier(list);
            list.SetPipelineState(&self.pipes.scan_forest);
            list.Dispatch(views, levels, 1);
            uav_barrier(list);
            list.SetPipelineState(&self.pipes.scatter_forest);
            list.Dispatch(stands, views, 1);
            transition(list, &grove.lists, uav, read);
            transition(list, &grove.commands, uav, indirect);
            if let (Some(model), Some(commands)) = (model, &grove.part_commands) {
                // The buffer is left as `commands` is.
                transition(list, commands, commands_before, uav);
                list.SetComputeRootUnorderedAccessView(5, commands.GetGPUVirtualAddress());
                list.SetComputeRootShaderResourceView(7, model.part_table);
                list.SetPipelineState(&self.pipes.parts_forest);
                list.Dispatch(model.part_count, views, 1);
                transition(list, commands, uav, indirect);
            }
            grove.culled = true;
        }
        self.last_view = Some(view);
        true
    }

    pub(super) unsafe fn anchor_trees(
        &self,
        list: &ID3D12GraphicsCommandList,
        frame: u64,
        terrain: &Terrain,
    ) {
        let srv = D3D12_RESOURCE_STATE_NON_PIXEL_SHADER_RESOURCE;
        let uav = D3D12_RESOURCE_STATE_UNORDERED_ACCESS;
        let groves = self.scenery.groves.iter().zip(&self.sets);
        for (grove, set) in groves.filter(|(g, _)| g.tree_count != 0) {
            let sink = match set {
                Species::Conifer(_) => CONIFER_SINK_M,
                Species::Model(_) => 0.0,
            };
            transition(list, &grove.instances, srv, uav);
            list.SetComputeRootSignature(&self.pipes.forest_root);
            list.SetComputeRootConstantBufferView(0, frame);
            terrain.bind_compute(list, 1);
            list.SetComputeRootUnorderedAccessView(2, grove.instances.GetGPUVirtualAddress());
            list.SetComputeRoot32BitConstant(3, grove.tree_count, 0);
            list.SetComputeRoot32BitConstant(3, sink.to_bits(), 1);
            list.SetPipelineState(&self.pipes.anchor_trees);
            // A dispatch has at most 65535 groups.
            list.Dispatch(grove.tree_count.div_ceil(64).min(65_535), 1, 1);
            transition(list, &grove.instances, uav, srv);
        }
    }

    unsafe fn draw_trees(
        &self,
        list: &ID3D12GraphicsCommandList,
        view: usize,
        pass: Option<SurfacePass>,
        (models, heap): (&Models, &Descriptors),
    ) {
        let projection = match pass {
            Some(_) => Projection::Camera,
            None => Projection::Shadow,
        };
        for ((grove, set), (_, pictures)) in self
            .scenery
            .groves
            .iter()
            .zip(&self.sets)
            .zip(&self.slots)
            // The grove of a model that is still loading has not been culled.
            .filter(|((grove, _), _)| grove.stand_count != 0 && grove.culled)
        {
            list.SetGraphicsRootShaderResourceView(4, grove.instances.GetGPUVirtualAddress());
            list.SetGraphicsRootShaderResourceView(
                TREE_LIST_ROOT,
                grove.lists.GetGPUVirtualAddress(),
            );
            let set = match set {
                Species::Conifer(set) => set,
                Species::Model(id) => {
                    if let Some(commands) = &grove.part_commands {
                        models.draw_scattered(
                            list,
                            heap,
                            *id,
                            &self.pipes.forest_draw,
                            commands,
                            (view, FOREST_VIEW_COUNT),
                            pass,
                        );
                    }
                    continue;
                }
            };
            // A grove of a model before this one left its own pipeline.
            list.SetPipelineState(match pass {
                Some(pass) => self.pipes.forest.get(pass),
                None => &self.pipes.forest_shadow,
            });
            list.SetGraphicsRootDescriptorTable(TREE_PICTURES_ROOT, *pictures);
            for (lod, mesh) in set.meshes.iter().enumerate() {
                mesh.bind(list);
                list.SetGraphicsRoot32BitConstant(1, projection as u32 | ((lod as u32) << 2), 0);
                // One draw of all the trees that the view has at this level.
                let command =
                    (LODS_PER_VIEW * view + lod) as u64 * u64::from(INDEXED_INSTANCE_STRIDE);
                list.ExecuteIndirect(
                    &self.pipes.forest_draw,
                    1,
                    &grove.commands,
                    command,
                    None,
                    0,
                );
            }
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

    pub(super) unsafe fn surfaces(
        &self,
        list: &ID3D12GraphicsCommandList,
        pass: SurfacePass,
        models: &Models,
        heap: &Descriptors,
    ) {
        list.SetGraphicsRoot32BitConstant(1, 0, 0);
        list.SetPipelineState(self.pipes.land.get(pass));
        self.scenery.ranges.draw(list);
        // The geometry pass draws the water apart, over the scene that it lets through.
        if !matches!(pass, SurfacePass::Geometry) {
            self.water(list, pass);
        }
        self.draw_trees(list, CAMERA_VIEW, Some(pass), (models, heap));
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
        self.draw_trees(list, FIRST_SHADOW_VIEW + cascade, None, (models, heap));
    }
}
