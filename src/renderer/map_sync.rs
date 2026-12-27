//! Sends the editor's map to the GPU. An edit only uploads what it changed; what
//! derives from the relief, the landform maps, the water, the forest and the
//! surroundings, follows after a pause.

use super::{
    scene::{LandformMaps, RenderScene},
    scenery::{lake_mesh, on_edge, water_changed, water_spills, Follow, Grown, WaterMeshes},
    world::{Stage, World},
};
use crate::{
    biomes::biome::{Biome, BiomeTree, TreeKind, MAX_TREES},
    cache, content,
    gpu::{buffer, transition, upload, Descriptors},
    models::model::Model,
    roads::shape::Shape,
    terrain::{
        ground::Ground,
        landforms::{LandformPatch, Landforms},
        map::{DirtyRect, TerrainMap},
        paint::Paint,
        surroundings::Surroundings,
        trees::{Area, TreeLayer},
        vista::VistaParams,
        water::{patches::Patches, Relief, Water},
        Changes,
    },
    trees::params::{ConiferParams, Field},
};
use glam::Vec2;
use rayon::prelude::*;
use std::{
    collections::HashMap,
    mem::ManuallyDrop,
    sync::Arc,
    thread::{self, JoinHandle},
    time::{Duration, Instant},
};
use windows::{
    core::{Interface, Result},
    Win32::Graphics::{Direct3D12::*, Dxgi::Common::DXGI_FORMAT_R8G8B8A8_UNORM},
};

/// How long the map has to stay unchanged before the scenery follows it.
const PAUSE: Duration = Duration::from_millis(250);

// One update outside the frames, with what its commands read.
struct Upload {
    allocator: ID3D12CommandAllocator,
    fence_value: u64,
    staging: Vec<ID3D12Resource>,
}

/// The water of a map being worked out on another thread, with what follows it on the
/// CPU: that takes longer on large maps than a frame.
struct WaterJob {
    worker: JoinHandle<Followed>,
}

/// What the scenery follows the map with once its water is worked out.
struct Followed {
    water: Water,
    /// The areas of the relief that changed, and those and where the water did.
    changes: Changes,
    scenery: Changes,
    meshes: WaterMeshes,
    landforms: Landforms,
    patches: Vec<LandformPatch>,
    /// `RenderScene::rebuilds` when the job started.
    rebuilds: u64,
}

/// The trees that are kept grown, with those of the biome on screen.
const MAX_KEPT: usize = 2 * MAX_TREES;

/// What a tree is grown from: the bits of its parameters.
type TreeKey = Vec<u32>;

fn tree_key(params: &ConiferParams) -> TreeKey {
    let mut params = *params;
    let mut key = Vec::new();
    params.visit(&mut |_, field| match field {
        Field::Number(value, ..) => key.push(value.to_bits()),
        Field::Count(value, ..) => key.push(*value),
    });
    for material in params.materials() {
        let bits = material.map_or(0, |material| material.bits());
        key.extend([bits as u32, (bits >> 32) as u32]);
    }
    key
}

/// Whether the bark of a tree wears a material of the library, from the key of the tree.
fn wears_materials(key: &TreeKey) -> bool {
    key[key.len() - 4..].iter().any(|&word| word != 0)
}

/// The parameters of the conifers of a biome.
fn conifers(biome: &Biome) -> impl Iterator<Item = ConiferParams> + '_ {
    biome.trees.iter().filter_map(|tree| match tree.kind {
        TreeKind::Conifer { params, .. } => Some(params),
        TreeKind::Model { .. } => None,
    })
}

/// The trees of the biomes that were on screen, grown from their parameters.
/// Growing a tree takes about as long as a second, so a job does it on other
/// threads while the frames go on.
#[derive(Default)]
pub(super) struct Growth {
    grown: HashMap<TreeKey, Arc<Model>>,
    job: Option<JoinHandle<Vec<(TreeKey, Model)>>>,
}

impl Growth {
    /// Takes in the trees of a job that has finished.
    fn collect(&mut self) {
        if self.job.as_ref().is_some_and(|job| job.is_finished()) {
            self.finish();
        }
    }

    fn finish(&mut self) {
        if let Some(job) = self.job.take() {
            let trees = job.join().expect("the trees could not be grown");
            self.grown
                .extend(trees.into_iter().map(|(key, trees)| (key, Arc::new(trees))));
        }
    }

    /// Whether every tree of `biome` is grown. If not, and `wait` is false, a job
    /// grows the missing ones, unless one is already at it. With `wait`, they
    /// are grown before this returns.
    fn ready(&mut self, biome: &Biome, wait: bool) -> bool {
        self.collect();
        let missing = |growth: &Self| -> Vec<(TreeKey, ConiferParams)> {
            let mut missing: Vec<(TreeKey, ConiferParams)> = Vec::new();
            for params in conifers(biome) {
                let key = tree_key(&params);
                if !growth.grown.contains_key(&key) && !missing.iter().any(|(k, _)| *k == key) {
                    missing.push((key, params));
                }
            }
            missing
        };
        if wait {
            self.finish();
        }
        let missing = missing(self);
        if missing.is_empty() {
            return true;
        }
        let grow = move || {
            let (content, cooked) = (content::root(), cache::root());
            let (content, cooked) = (content.as_deref(), cooked.as_deref());
            missing
                .into_par_iter()
                .map(|(key, params)| (key, cache::conifer(&params, content, cooked).0))
                .collect::<Vec<_>>()
        };
        if wait {
            self.grown.extend(
                grow()
                    .into_iter()
                    .map(|(key, trees)| (key, Arc::new(trees))),
            );
            return true;
        }
        if self.job.is_none() {
            self.job = Some(thread::spawn(grow));
        }
        false
    }

    /// The trees of `biome`, once `ready` said that they are grown.
    fn trees_of(&self, biome: &Biome) -> Vec<Grown> {
        biome
            .trees
            .iter()
            .filter_map(|tree| match tree.kind {
                TreeKind::Conifer { params, .. } => {
                    let grown = self.grown.get(&tree_key(&params))?;
                    Some(Grown::Conifer(params, Arc::clone(grown)))
                }
                TreeKind::Model { id, .. } => Some(Grown::Model(id)),
            })
            .collect()
    }

    /// Forgets the trees that wear materials of the library, to grow them again with
    /// what those are now. A job that is at them is left to finish by itself.
    fn forget_materials(&mut self) {
        self.grown.retain(|key, _| !wears_materials(key));
        self.job = None;
    }

    /// Forgets the trees that `biome` does not have, once more than a few are
    /// kept: those of the map and of the biome editor are worth keeping, to come
    /// back to them without growing them again.
    fn keep_only(&mut self, biome: &Biome) {
        if self.grown.len() <= MAX_KEPT {
            return;
        }
        let keys: Vec<TreeKey> = conifers(biome).map(|params| tree_key(&params)).collect();
        self.grown.retain(|key, _| keys.contains(key));
    }
}

pub(super) struct MapSync {
    // Two, so that an update does not wait for the one just before it.
    uploads: [Upload; 2],
    next: usize,
    /// The areas that the scenery does not follow yet.
    changes: Changes,
    edited: Instant,
    water: Option<WaterJob>,
}

impl MapSync {
    pub(super) unsafe fn new(device: &ID3D12Device) -> Result<Self> {
        let new = || -> Result<Upload> {
            Ok(Upload {
                allocator: device.CreateCommandAllocator(D3D12_COMMAND_LIST_TYPE_DIRECT)?,
                fence_value: 0,
                staging: Vec::new(),
            })
        };
        Ok(Self {
            uploads: [new()?, new()?],
            next: 0,
            changes: Changes::default(),
            edited: Instant::now(),
            water: None,
        })
    }
}

impl Stage<'_> {
    /// Shows another map, which may have another size.
    pub unsafe fn load_map(&mut self, map: &TerrainMap) -> Result<()> {
        self.show_grass(&map.biome);
        // The editor's first map is usually the one that was built at startup.
        if self.world.scene.terrain.shows(map) {
            return self.show_trees(&map.biome, true).map(drop);
        }
        // The trees come before the map, which sows its forest from them.
        self.show_species(&map.biome)?;
        self.world.map_sync.changes = Changes::default();
        // A job for the previous map is left to finish by itself.
        self.world.map_sync.water = None;
        self.record_now(|device, list, staging, scene, _| {
            scene.load_map(device, list, staging, map)
        })?;
        self.start_water(Changes::default(), Some(map.natural_shared()));
        Ok(())
    }

    /// Works out the water of the map on screen, for the scenery to follow with
    /// `changes` once it is ready. A road neither dams a river nor drains a lake: the water
    /// follows `natural`, the relief without the roads, where there are any.
    fn start_water(&mut self, changes: Changes, natural: Option<&Arc<Vec<f32>>>) {
        let scene = &self.world.scene;
        let Some(rivers) = scene.terrain.map().rivers else {
            return;
        };
        // The thread keeps the map of this moment: an edit copies the heights that it
        // still reads.
        let map = scene.terrain.map().clone();
        let water_level = scene.terrain.constants().water_level;
        let relief = Relief::new(&map, natural.unwrap_or(&map.heights).clone());
        let before = scene.water.clone();
        let mut landforms = scene.landforms.source.clone();
        let spilled = scene.scenery.lake_spills();
        let rebuilds = scene.rebuilds;
        let worker = thread::spawn(move || {
            let started = Instant::now();
            let water = Water::new(relief, &rivers);
            // The water follows the whole relief: a stroke can move a river far from
            // where it was made, and the trees and grass there with it.
            let mut followed = changes.clone();
            followed.mark_blocks(&map, |rect| water.differs(before.as_deref(), rect));
            let around = Surroundings::new(&map);
            let edge = changes.iter().any(|change| on_edge(&map, change.rect));
            let rects: Vec<DirtyRect> = followed.iter().map(|change| change.rect).collect();
            let patches = landforms.update(&map, &around, Some(&water), &rects, edge);
            let lake = water_changed(&map, water_level, spilled, &changes).then(|| {
                (
                    lake_mesh(&map, &around, water_level),
                    water_spills(&map, water_level),
                )
            });
            let meshes = WaterMeshes {
                inland: Patches::new(&water, &map),
                lake,
            };
            println!(
                "WATER_JOB ms={:.0}",
                started.elapsed().as_secs_f64() * 1000.0
            );
            Followed {
                water,
                changes,
                scenery: followed,
                meshes,
                landforms,
                patches,
                rebuilds,
            }
        });
        self.world.map_sync.water = Some(WaterJob { worker });
    }

    /// Refreshes the edited area of the map that is on screen.
    pub unsafe fn update_map_region(&mut self, map: &TerrainMap, rect: DirtyRect) -> Result<()> {
        if rect.is_empty() {
            return Ok(());
        }
        let shown = self.world.scene.terrain.map();
        if (shown.cells, shown.step_m, shown.water_level)
            != (map.cells, map.step_m, map.water_level)
            || shown.rivers != map.rivers
        {
            return self.load_map(map);
        }
        let mut changes = std::mem::take(&mut self.world.map_sync.changes);
        let mut changed = false;
        self.submit(|device, list, staging, scene| {
            changed =
                scene
                    .terrain
                    .update_region(device, list, staging, map, rect, &mut changes)?;
            Ok(())
        })?;
        self.world.map_sync.changes = changes;
        if changed {
            self.world.map_sync.edited = Instant::now();
        }
        Ok(())
    }

    /// Shows the roads of the map. This is cheap while they are those on screen: call it
    /// every frame, after the ground that is dug under them.
    pub unsafe fn update_roads(&mut self, shape: &Arc<Shape>) -> Result<()> {
        if self.world.scene.roads.shows(shape) {
            return Ok(());
        }
        self.submit(|device, list, staging, scene| {
            let terrain = &mut scene.terrain;
            scene.roads.follow(device, list, staging, terrain, shape)
        })?;
        let terrain = &mut self.world.scene.terrain;
        let shown = Arc::clone(terrain.map().roads.shape());
        // A map that was just loaded came with its roads.
        if !Arc::ptr_eq(&shown, shape) {
            terrain.set_roads(shape);
            let sync = &mut self.world.map_sync;
            let map = terrain.map();
            let boxes = shown.cover.changes(&shape.cover);
            // Most blocks of a map are far from all of them.
            let around = (boxes.iter().copied())
                .reduce(|(min, max), (low, high)| (min.min(low), max.max(high)));
            sync.changes.mark_blocks(map, |rect| {
                let low = map.position(rect.min.x, rect.min.y);
                let high = low + (rect.max - rect.min).as_vec2() * map.step_m;
                let meets =
                    |(min, max): &(Vec2, Vec2)| low.cmple(*max).all() && high.cmpge(*min).all();
                around.as_ref().is_some_and(meets) && boxes.iter().any(meets)
            });
            sync.edited = Instant::now();
        }
        Ok(())
    }

    /// Shows another vista around the map on screen, without touching its
    /// samples: the ground and the water beyond the edge, and the landform maps
    /// that reach past it.
    pub unsafe fn update_vista(&mut self, vista: VistaParams) -> Result<()> {
        if self.world.scene.terrain.map().vista == vista {
            return Ok(());
        }
        self.submit(|device, list, staging, scene| scene.update_vista(device, list, staging, vista))
    }

    /// Shows the trees placed by hand and the erased areas of the map on screen,
    /// which changed within `area`.
    pub unsafe fn update_trees(&mut self, trees: &TreeLayer, area: Area) -> Result<()> {
        self.world.scene.terrain.set_trees(trees);
        self.submit(|device, list, staging, scene| scene.update_trees(device, list, staging, area))
    }

    /// Gives the ground on screen the layers of the map. This is cheap while they are
    /// those on screen: call it every frame.
    pub unsafe fn update_ground(&mut self, ground: &Ground) -> Result<()> {
        if self.world.scene.terrain.map().ground == *ground {
            return Ok(());
        }
        // Where the paint keeps the forest off changes with the trees of its layers.
        if self.world.scene.terrain.set_ground(ground) {
            let side = self.world.scene.terrain.map().side_m();
            self.resow(Area::around(Vec2::ZERO, side))?;
            let all = DirtyRect::all(self.world.scene.terrain.map());
            self.submit(|device, list, staging, scene| {
                scene.update_canopy(device, list, staging, all)
            })?;
        }
        Ok(())
    }

    /// Shows an edit of the paint of the ground, within `rect` in its texels.
    pub unsafe fn update_paint(&mut self, paint: &Paint, rect: DirtyRect) -> Result<()> {
        if rect.is_empty() {
            return Ok(());
        }
        self.world.scene.terrain.set_paint(paint, rect);
        if self.world.scene.ground.holds(paint) {
            self.submit(|device, list, staging, scene| {
                let paint = &scene.terrain.map().paint;
                scene
                    .ground
                    .update_paint(device, list, staging, paint, rect)
            })?;
        } else {
            // The first paint of a map: its texture is made with the GPU idle.
            self.record_now(|device, list, staging, scene, _| {
                scene.load_paint(device, list, staging)
            })?;
        }
        // The forest and its canopy keep off the painted ground.
        let map = self.world.scene.terrain.map();
        if !map.forest {
            return Ok(());
        }
        let texel = map.side_m() / paint.side() as f32;
        let corner = Vec2::splat(-0.5 * map.side_m());
        let (low, high) = (
            corner + rect.min.as_vec2() * texel,
            corner + rect.max.as_vec2() * texel,
        );
        let last = glam::UVec2::splat(map.samples());
        let sample = |p: Vec2| ((p - corner) / map.step_m).max(Vec2::ZERO);
        let samples = DirtyRect {
            min: sample(low).floor().as_uvec2().min(last),
            max: (sample(high).ceil().as_uvec2() + 1).min(last),
        };
        let reach = 0.5 * (high - low).max_element();
        self.resow(Area::around(0.5 * (low + high), reach))?;
        self.submit(|device, list, staging, scene| {
            scene.update_canopy(device, list, staging, samples)
        })
    }

    /// Sows the forest again within `area`.
    unsafe fn resow(&mut self, area: Area) -> Result<()> {
        self.submit(|device, list, staging, scene| scene.update_trees(device, list, staging, area))
    }

    /// Draws the forest and the grass as the biome of the map has them. This is
    /// cheap while the biome is the one on screen: call it every frame. Trees that
    /// are new to the forest are grown on other threads, and the forest shows
    /// the biome once they are. Returns whether they are still growing, or have just come.
    pub unsafe fn update_biome(&mut self, biome: &Biome) -> Result<bool> {
        self.show_grass(biome);
        self.show_trees(biome, false)
    }

    fn show_grass(&mut self, biome: &Biome) {
        if let Some(grass) = &mut self.world.scene.grass {
            grass.settings.look = biome.grass;
        }
    }

    /// Takes note that a material of the library that a tree may wear has changed, or a
    /// texture of one: the next `update_biome` grows those trees again, and the forest keeps
    /// what it shows until they are there.
    pub fn tree_materials_changed(&mut self) {
        self.gpu.growth.forget_materials();
        self.world.scene.scenery.materials_changed();
    }

    /// Whether the meshes on screen are those of the trees of `biome`.
    fn shows_species(&self, biome: &Biome) -> bool {
        self.world.scene.scenery.shows(biome)
    }

    /// Shows the trees of `biome` as they grow, but does not sow the forest
    /// from them: the map that follows does. Waits for the trees.
    unsafe fn show_species(&mut self, biome: &Biome) -> Result<()> {
        if self.shows_species(biome) {
            return Ok(());
        }
        self.gpu.growth.ready(biome, true);
        let grown = self.gpu.growth.trees_of(biome);
        self.record_now(|device, list, staging, scene, heap| {
            let models = &mut scene.models;
            scene
                .scenery
                .set_trees(device, list, staging, &grown, models, heap)
        })?;
        self.world
            .scene
            .scenery
            .set_distances(biome.trees.iter().map(BiomeTree::lod));
        self.gpu.growth.keep_only(biome);
        Ok(())
    }

    /// Shows the trees of `biome` on the map that is on screen, where it sows
    /// them. With `wait`, the trees are grown before this returns. Returns whether they
    /// are still growing, or have just come.
    unsafe fn show_trees(&mut self, biome: &Biome, wait: bool) -> Result<bool> {
        if self.shows_species(biome) {
            // How far each tree is drawn follows the biome at once, whatever the trees.
            self.world
                .scene
                .scenery
                .set_distances(biome.trees.iter().map(BiomeTree::lod));
            // The canopy of the ground goes with the first conifer and the last.
            let terrain = &mut self.world.scene.terrain;
            let canopy_changes = terrain.map().biome.has_conifer() != biome.has_conifer();
            // The forest is sown again when the biome changes how it is sown.
            let resown = terrain.set_biome(biome);
            if canopy_changes && terrain.map().forest {
                self.record_now(|device, list, staging, scene, _| {
                    scene.refresh_landforms(device, list, staging)
                })?;
            }
            if resown {
                let area = Area::around(Vec2::ZERO, self.world.scene.terrain.map().side_m());
                self.submit(|device, list, staging, scene| {
                    scene.update_trees(device, list, staging, area)
                })?;
            }
            return Ok(resown);
        }
        if !self.gpu.growth.ready(biome, wait) {
            return Ok(true);
        }
        let grown = self.gpu.growth.trees_of(biome);
        // The buffers of the forest and the landform maps are replaced, so the GPU has to be
        // idle.
        self.record_now(|device, list, staging, scene, heap| {
            let models = &mut scene.models;
            scene
                .scenery
                .set_trees(device, list, staging, &grown, models, heap)?;
            scene
                .scenery
                .set_distances(biome.trees.iter().map(BiomeTree::lod));
            // The canopy of the ground goes with the first conifer and the last.
            let canopy_changes = scene.terrain.map().biome.has_conifer() != biome.has_conifer();
            scene.terrain.set_biome(biome);
            if canopy_changes && scene.terrain.map().forest {
                scene.refresh_landforms(device, list, staging)?;
            }
            scene.scenery.resow(
                device,
                list,
                staging,
                &scene.terrain,
                scene.water.as_deref(),
            )?;
            // Anchors the trees and redraws the shadows.
            scene.terrain.restart();
            Ok(())
        })?;
        self.gpu.growth.keep_only(biome);
        Ok(true)
    }

    /// Brings the scenery up to date once the edits have paused. Returns whether
    /// it was still behind. `natural` is the relief without the roads, for a map that can
    /// have some.
    pub unsafe fn settle_map(&mut self, natural: Option<&Arc<Vec<f32>>>) -> Result<bool> {
        if self
            .world
            .map_sync
            .water
            .as_ref()
            .is_some_and(|job| job.worker.is_finished())
        {
            let job = self.world.map_sync.water.take().expect("a job was found");
            let done = job.worker.join().expect("the water could not be built");
            self.submit(|device, list, staging, scene| {
                scene.follow_water(device, list, staging, done)
            })?;
        }
        let sync = &self.world.map_sync;
        if sync.water.is_none() && !sync.changes.is_empty() && sync.edited.elapsed() >= PAUSE {
            let changes = std::mem::take(&mut self.world.map_sync.changes);
            if self.world.scene.terrain.map().rivers.is_some() {
                self.start_water(changes, natural);
            } else {
                self.submit(|device, list, staging, scene| {
                    scene.update_scenery(device, list, staging, &changes)
                })?;
            }
        }
        Ok(self.world.map_sync.water.is_some() || !self.world.map_sync.changes.is_empty())
    }

    /// Submits commands between frames without waiting for them. The queue runs
    /// them after the frames before and ahead of the frames after. What they
    /// read or replace goes into the staging list, which lives until they end.
    unsafe fn submit(
        &mut self,
        record: impl FnOnce(
            &ID3D12Device,
            &ID3D12GraphicsCommandList,
            &mut Vec<ID3D12Resource>,
            &mut RenderScene,
        ) -> Result<()>,
    ) -> Result<()> {
        let slot = &mut self.world.map_sync.uploads[self.world.map_sync.next];
        self.world.scene.terrain.upload_slot = self.world.map_sync.next;
        self.world.map_sync.next ^= 1;
        self.gpu.timeline.wait(slot.fence_value)?;
        slot.staging.clear();
        slot.allocator.Reset()?;
        self.gpu.list.Reset(&slot.allocator, None)?;
        let result = record(
            &self.gpu.device,
            &self.gpu.list,
            &mut slot.staging,
            &mut self.world.scene,
        );
        self.gpu.list.Close()?;
        result?;
        self.gpu
            .queue
            .ExecuteCommandLists(&[Some(self.gpu.list.cast()?)]);
        slot.fence_value = self.gpu.timeline.signal(&self.gpu.queue)?;
        Ok(())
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
            &Descriptors,
        ) -> Result<()>,
    ) -> Result<()> {
        let World { scene, srv, .. } = &mut *self.world;
        self.gpu
            .run_now(|gpu, staging| record(&gpu.device, &gpu.list, staging, scene, srv))?;
        self.world.shadows.redraw();
        Ok(())
    }
}

impl RenderScene {
    /// Records the refresh of what lies beyond the edge of the map, after its
    /// vista changed.
    unsafe fn update_vista(
        &mut self,
        device: &ID3D12Device,
        list: &ID3D12GraphicsCommandList,
        staging: &mut Vec<ID3D12Resource>,
        vista: VistaParams,
    ) -> Result<()> {
        self.rebuilds += 1;
        self.terrain.set_vista(vista);
        let map = self.terrain.map();
        let around = Surroundings::new(map);
        self.scenery
            .update_vista(device, list, staging, &self.terrain, &around)?;
        // The landform maps follow the ground beyond the edge. Their inner map
        // only reads it near the boundary.
        let (samples, band) = (map.samples(), 64.min(map.samples()));
        let strip = |min: [u32; 2], max: [u32; 2]| DirtyRect {
            min: min.into(),
            max: max.into(),
        };
        let rects = [
            strip([0, 0], [samples, band]),
            strip([0, samples - band], [samples, samples]),
            strip([0, 0], [band, samples]),
            strip([samples - band, 0], [samples, samples]),
        ];
        let patches =
            self.landforms
                .source
                .update(map, &around, self.water.as_deref(), &rects, true);
        patch_landforms(device, list, staging, &mut self.landforms, &patches)?;
        self.terrain.restart();
        Ok(())
    }

    /// Records the refresh of the forest under `area` after its trees changed.
    unsafe fn update_trees(
        &mut self,
        device: &ID3D12Device,
        list: &ID3D12GraphicsCommandList,
        staging: &mut Vec<ID3D12Resource>,
        area: Area,
    ) -> Result<()> {
        self.scenery.update_trees(
            device,
            list,
            staging,
            &self.terrain,
            self.water.as_deref(),
            area,
        )?;
        // Anchors the trees and redraws the shadows.
        self.terrain.restart();
        Ok(())
    }

    /// Records the refresh of the canopy of the landform maps under `rect`, in samples
    /// of the map.
    unsafe fn update_canopy(
        &mut self,
        device: &ID3D12Device,
        list: &ID3D12GraphicsCommandList,
        staging: &mut Vec<ID3D12Resource>,
        rect: DirtyRect,
    ) -> Result<()> {
        self.rebuilds += 1;
        let map = self.terrain.map();
        let around = Surroundings::new(map);
        let patches =
            self.landforms
                .source
                .update(map, &around, self.water.as_deref(), &[rect], false);
        patch_landforms(device, list, staging, &mut self.landforms, &patches)
    }

    /// Records what a thread has worked out of the scenery, with the water.
    unsafe fn follow_water(
        &mut self,
        device: &ID3D12Device,
        list: &ID3D12GraphicsCommandList,
        staging: &mut Vec<ID3D12Resource>,
        done: Followed,
    ) -> Result<()> {
        let map = self.terrain.map();
        let around = Surroundings::new(map);
        let water = Arc::new(done.water);
        let mut meshes = done.meshes;
        let patches = if done.rebuilds == self.rebuilds {
            self.landforms.source = done.landforms;
            done.patches
        } else {
            // The paint, the biome or the vista have changed since the thread started:
            // what it built of them is built again.
            if meshes.lake.is_some() {
                let water_level = self.terrain.constants().water_level;
                meshes.lake = Some((
                    lake_mesh(map, &around, water_level),
                    water_spills(map, water_level),
                ));
            }
            let rects: Vec<DirtyRect> = done.scenery.iter().map(|change| change.rect).collect();
            let edge = done.changes.iter().any(|change| on_edge(map, change.rect));
            self.landforms
                .source
                .update(map, &around, Some(&water), &rects, edge)
        };
        self.water = Some(water);
        let follow = Follow {
            water: self.water.as_deref(),
            changes: &done.changes,
            scenery: &done.scenery,
            meshes: Some(meshes),
        };
        self.scenery
            .update(device, list, staging, &self.terrain, &around, follow)?;
        patch_landforms(device, list, staging, &mut self.landforms, &patches)?;
        // Anchors the trees again and redraws the shadows.
        self.terrain.restart();
        Ok(())
    }

    /// Records the refresh of what derives from the areas of `changes`.
    unsafe fn update_scenery(
        &mut self,
        device: &ID3D12Device,
        list: &ID3D12GraphicsCommandList,
        staging: &mut Vec<ID3D12Resource>,
        changes: &Changes,
    ) -> Result<()> {
        let map = self.terrain.map();
        let around = Surroundings::new(map);
        let edge = changes.iter().any(|change| {
            change.rect.min.min_element() == 0 || change.rect.max.max_element() == map.samples()
        });
        let water = self.water.as_deref();
        let follow = Follow {
            water,
            changes,
            scenery: changes,
            meshes: None,
        };
        self.scenery
            .update(device, list, staging, &self.terrain, &around, follow)?;
        let rects: Vec<DirtyRect> = changes.iter().map(|change| change.rect).collect();
        let patches = self
            .landforms
            .source
            .update(map, &around, water, &rects, edge);
        patch_landforms(device, list, staging, &mut self.landforms, &patches)?;
        // Anchors the trees again and redraws the shadows.
        self.terrain.restart();
        Ok(())
    }
}

// Halves a rectangle of texels for the next mip.
fn halve(rect: DirtyRect) -> DirtyRect {
    DirtyRect {
        min: rect.min / 2,
        max: (rect.max + 1) / 2,
    }
}

// Writes `patches` into the landform maps and every mip above them.
unsafe fn patch_landforms(
    device: &ID3D12Device,
    list: &ID3D12GraphicsCommandList,
    staging: &mut Vec<ID3D12Resource>,
    maps: &mut LandformMaps,
    patches: &[LandformPatch],
) -> Result<()> {
    let side = maps.source.side as usize;
    let mip_count = maps.source.side.ilog2() as usize + 1;
    // Where each mip starts in the data of its map.
    let starts: Vec<usize> = (0..mip_count)
        .scan(0, |start, mip| {
            let this = *start;
            *start += 4 * (side >> mip).pow(2);
            Some(this)
        })
        .collect();
    // The changed rectangles as (map, mip, texels). The data is brought up to
    // date first, so that overlapping copies agree.
    let mut dirty = Vec::new();
    for patch in patches {
        let rect = patch.texels;
        if rect.is_empty() {
            continue;
        }
        let width = 4 * (rect.max.x - rect.min.x) as usize;
        for (z, row) in (rect.min.y..).zip(patch.rgba.chunks_exact(width)) {
            let start = 4 * (z as usize * side + rect.min.x as usize);
            maps.mips[patch.layer][start..start + width].copy_from_slice(row);
        }
        dirty.push((patch.layer, 0, rect));
    }
    for i in 0..dirty.len() {
        let (layer, _, mut rect) = dirty[i];
        let data = &mut maps.mips[layer];
        // The box filter of `sampled_texture::rgba_mips`.
        for mip in 1..mip_count {
            rect = halve(rect);
            let (below, size) = (side >> (mip - 1), side >> mip);
            for z in rect.min.y as usize..rect.max.y as usize {
                for x in rect.min.x as usize..rect.max.x as usize {
                    let from = starts[mip - 1] + 4 * (2 * z * below + 2 * x);
                    for c in 0..4 {
                        let sum: u16 = [0, 4, 4 * below, 4 * below + 4]
                            .map(|offset| u16::from(data[from + offset + c]))
                            .iter()
                            .sum();
                        data[starts[mip] + 4 * (z * size + x) + c] = ((sum + 2) / 4) as u8;
                    }
                }
            }
            dirty.push((layer, mip, rect));
        }
    }
    if dirty.is_empty() {
        return Ok(());
    }

    // Pack every rectangle into one buffer with the alignment that copies need.
    let mut bytes = Vec::new();
    let mut footprints = Vec::with_capacity(dirty.len());
    for &(layer, mip, rect) in &dirty {
        let offset = bytes
            .len()
            .next_multiple_of(D3D12_TEXTURE_DATA_PLACEMENT_ALIGNMENT as usize);
        let (width, height) = (rect.max.x - rect.min.x, rect.max.y - rect.min.y);
        let row_pitch = (4 * width).next_multiple_of(D3D12_TEXTURE_DATA_PITCH_ALIGNMENT);
        bytes.resize(offset + (row_pitch * height) as usize, 0);
        for (row, z) in (rect.min.y..rect.max.y).enumerate() {
            let from = starts[mip] + 4 * (z as usize * (side >> mip) + rect.min.x as usize);
            let to = offset + row * row_pitch as usize;
            bytes[to..to + 4 * width as usize]
                .copy_from_slice(&maps.mips[layer][from..from + 4 * width as usize]);
        }
        footprints.push(D3D12_PLACED_SUBRESOURCE_FOOTPRINT {
            Offset: offset as u64,
            Footprint: D3D12_SUBRESOURCE_FOOTPRINT {
                Format: DXGI_FORMAT_R8G8B8A8_UNORM,
                Width: width,
                Height: height,
                Depth: 1,
                RowPitch: row_pitch,
            },
        });
    }
    let source = buffer(
        device,
        bytes.len() as u64,
        D3D12_HEAP_TYPE_UPLOAD,
        D3D12_RESOURCE_STATE_GENERIC_READ,
    )?;
    upload(&source, &bytes)?;

    let read =
        D3D12_RESOURCE_STATE_PIXEL_SHADER_RESOURCE | D3D12_RESOURCE_STATE_NON_PIXEL_SHADER_RESOURCE;
    transition(list, &maps.texture, read, D3D12_RESOURCE_STATE_COPY_DEST);
    for (&(layer, mip, rect), footprint) in dirty.iter().zip(footprints) {
        let mut from = D3D12_TEXTURE_COPY_LOCATION {
            pResource: ManuallyDrop::new(Some(source.clone())),
            Type: D3D12_TEXTURE_COPY_TYPE_PLACED_FOOTPRINT,
            Anonymous: D3D12_TEXTURE_COPY_LOCATION_0 {
                PlacedFootprint: footprint,
            },
        };
        let mut to = D3D12_TEXTURE_COPY_LOCATION {
            pResource: ManuallyDrop::new(Some(maps.texture.clone())),
            Type: D3D12_TEXTURE_COPY_TYPE_SUBRESOURCE_INDEX,
            Anonymous: D3D12_TEXTURE_COPY_LOCATION_0 {
                SubresourceIndex: (layer * mip_count + mip) as u32,
            },
        };
        list.CopyTextureRegion(&to, rect.min.x, rect.min.y, 0, &from, None);
        ManuallyDrop::drop(&mut from.pResource);
        ManuallyDrop::drop(&mut to.pResource);
    }
    transition(list, &maps.texture, D3D12_RESOURCE_STATE_COPY_DEST, read);
    staging.push(source);
    Ok(())
}
