pub mod floor;
pub mod footing;
pub mod generator;
pub mod ground;
pub mod ground_sample;
pub mod landforms;
mod layers;
pub mod map;
pub mod math;
mod noise;
pub mod paint;
pub mod quadtree;
mod resample;
mod surface;
pub mod surroundings;
pub mod trees;
mod update;
pub mod vista;
pub mod water;

pub use surface::SurfaceViews;
pub use update::Changes;

use crate::{
    gpu::buffer,
    pipeline::{TERRAIN_PATCHES_ROOT, TERRAIN_SURFACE_ROOT},
    rivers::{self, layer::RiverLayer},
    roads::{layer::RoadLayer, shape::Shape},
    scene::{Frame, SHADOW_CASCADES},
};
use glam::Vec3;
use ground::Ground;
use map::{DirtyRect, TerrainMap};
use paint::Paint;
use quadtree::{Lod, Pyramid, PATCH_TRIANGLES};
use rayon::prelude::*;
use std::sync::Arc;
use surface::{row_pitch, Surface};
use windows::{
    core::Result,
    Win32::Graphics::{Direct3D::D3D_PRIMITIVE_TOPOLOGY_TRIANGLELIST, Direct3D12::*},
};

/// Those that select patches of the ground: the camera and the shadow cascades.
const VIEWS: usize = 1 + SHADOW_CASCADES;

/// What the frame constants need to know about the terrain on screen.
#[derive(Clone, Copy)]
pub struct TerrainConstants {
    pub step_m: f32,
    /// Cells per side.
    pub cells: u32,
    /// The elevation that the lake, the haze and the material bands start from.
    pub water_level: f32,
    /// UV per metre of the inner and outer landform maps, then the band that
    /// blends them. Reciprocals, as the shader compiler uses for constants.
    pub landforms: [f32; 4],
}

/// `projectionPass` of the shaders of the ground and of the scenery.
#[derive(Clone, Copy)]
#[repr(u32)]
pub enum Projection {
    Camera,
    Shadow,
}

fn constants(map: &TerrainMap) -> TerrainConstants {
    let half = map.side_m() * 0.5;
    TerrainConstants {
        step_m: map.step_m,
        cells: map.cells,
        water_level: map.water_level,
        landforms: [
            1.0 / map.side_m(),
            1.0 / landforms::outer_span(map.side_m()),
            half - half / 10.0,
            half,
        ],
    }
}

pub struct Terrain {
    surface: Surface,
    /// The map on screen, without the layers that only the tools read.
    map: TerrainMap,
    pyramid: Pyramid,
    constants: TerrainConstants,
    /// The levels of the last frame, until what stands on the ground has to follow it
    /// again.
    shown: Option<Lod>,
    /// The patches that each view draws, kept from one frame to the next for their room.
    patches: [Vec<u32>; VIEWS],
    /// The upload buffers that the updates between frames reuse, by slot.
    uploads: [Option<ID3D12Resource>; 2],
    /// The slot of the submission that records the next update.
    pub upload_slot: usize,
}

impl Terrain {
    pub unsafe fn new(
        device: &ID3D12Device,
        list: &ID3D12GraphicsCommandList,
        staging: &mut Vec<ID3D12Resource>,
        views: SurfaceViews,
        map: &TerrainMap,
    ) -> Result<Self> {
        let mut terrain = Self {
            surface: Surface::new(device, list, staging, map.cells, views)?,
            pyramid: Pyramid::new(map),
            constants: constants(map),
            map: TerrainMap {
                heights: Default::default(),
                trees: Default::default(),
                roads: RoadLayer::shown(map.roads.shape()),
                courses: RiverLayer::shown(map.courses.shape()),
                ground: map.ground.clone(),
                paint: Default::default(),
                ..*map
            },
            shown: None,
            patches: Default::default(),
            uploads: [None, None],
            upload_slot: 0,
        };
        terrain.rebuild(device, list, staging, map)?;
        Ok(terrain)
    }

    /// Replaces the whole terrain with `map`, which may have another size. The
    /// GPU must be idle. Buffers are kept when the number of cells is unchanged.
    pub unsafe fn rebuild(
        &mut self,
        device: &ID3D12Device,
        list: &ID3D12GraphicsCommandList,
        staging: &mut Vec<ID3D12Resource>,
        map: &TerrainMap,
    ) -> Result<()> {
        self.surface.fit(device, map.cells)?;
        let all = DirtyRect::all(map);
        let source = buffer(
            device,
            u64::from(row_pitch(map.samples())) * u64::from(map.samples()),
            D3D12_HEAP_TYPE_UPLOAD,
            D3D12_RESOURCE_STATE_GENERIC_READ,
        )?;
        self.surface.write(list, &source, map, all)?;
        staging.push(source);
        self.pyramid = Pyramid::new(map);
        self.map.cells = map.cells;
        self.map.step_m = map.step_m;
        self.map.water_level = map.water_level;
        self.map.forest = map.forest;
        self.map.vista = map.vista;
        // A copy of its own: were they shared, the first stroke of the brush would
        // copy them all over again.
        self.map.heights = Arc::new(map.heights.par_iter().copied().collect());
        self.map.trees.clone_from(&map.trees);
        self.set_roads(map.roads.shape());
        self.set_rivers(map.courses.shape());
        self.map.rivers = map.rivers;
        self.map.ground.clone_from(&map.ground);
        self.map.paint.clone_from(&map.paint);
        self.constants = constants(map);
        self.restart();
        Ok(())
    }

    /// Has the next frame settle the trees on the ground and draw the shadows again,
    /// after one of them has changed.
    pub fn restart(&mut self) {
        self.shown = None;
    }

    /// Whether the next frame, at the levels of `lod`, has a ground that is not the one
    /// of the last in more than its levels having moved with the camera.
    pub fn renewed(&self, lod: &Lod) -> bool {
        self.shown.is_none_or(|shown| !shown.same_setup(lod))
    }

    /// Whether `map` has the size, water and relief that are on screen.
    pub fn shows(&self, map: &TerrainMap) -> bool {
        self.map.cells == map.cells
            && self.map.step_m == map.step_m
            && self.map.water_level == map.water_level
            && self.map.forest == map.forest
            && self.map.vista == map.vista
            && self.map.rivers == map.rivers
            && self.map.courses.shape() == map.courses.shape()
            && self.map.heights == map.heights
            && self.map.trees == map.trees
            && self.map.ground == map.ground
            && self.map.paint == map.paint
    }

    /// Follows an edit of the trees placed by hand. The scenery has to scatter
    /// the forest again where they changed.
    pub fn set_trees(&mut self, trees: &trees::TreeLayer) {
        self.map.trees.clone_from(trees);
    }

    /// Follows a change of the roads. The scenery keeps off them.
    pub fn set_roads(&mut self, shape: &Arc<Shape>) {
        self.map.roads = RoadLayer::shown(shape);
    }

    /// Follows a change of the rivers. Their water follows.
    pub fn set_rivers(&mut self, shape: &Arc<rivers::shape::Shape>) {
        self.map.courses = RiverLayer::shown(shape);
    }

    /// Follows a change of the layers of the ground and of their biomes. Returns whether
    /// the forest has to be sown again.
    pub fn set_ground(&mut self, ground: &Ground) -> bool {
        let changed = !self.map.ground.sows_like(ground);
        self.map.ground.clone_from(ground);
        changed
    }

    /// Follows an edit of the paint within `rect`, in its texels.
    pub fn set_paint(&mut self, paint: &Paint, rect: DirtyRect) {
        self.map.paint.follow(paint, rect);
    }

    /// Follows a change of the vista, which does not touch the samples.
    pub fn set_vista(&mut self, vista: vista::VistaParams) {
        self.map.vista = vista;
    }

    /// The map on screen.
    pub fn map(&self) -> &TerrainMap {
        &self.map
    }

    pub fn constants(&self) -> TerrainConstants {
        self.constants
    }

    /// The levels of the ground seen from `eye`, for `Frame::set_terrain` and `prepare`.
    pub fn lod(&self, eye: Vec3, detail: u32) -> Lod {
        Lod::new(&self.map, &self.pyramid, detail, eye)
    }

    /// The table of the heights and the normals, for the root parameter of a compute
    /// shader that includes `terrain_surface.hlsli`. The heap of the world must be set.
    pub unsafe fn bind_compute(&self, list: &ID3D12GraphicsCommandList, root: u32) {
        list.SetComputeRootDescriptorTable(root, self.surface.table());
    }

    /// The same for the graphics pipelines, where it stays bound for all that is drawn.
    pub unsafe fn bind(&self, list: &ID3D12GraphicsCommandList) {
        list.SetGraphicsRootDescriptorTable(TERRAIN_SURFACE_ROOT, self.surface.table());
    }

    /// Selects the patches of a frame, for the camera and for the shadow cascades that
    /// `cascades` picks. All take their levels from the camera, or the ground would
    /// shade itself. Returns whether the ground is not the one of the last frame: it was
    /// edited, or its levels moved with the camera.
    pub unsafe fn prepare(
        &mut self,
        device: &ID3D12Device,
        slot: usize,
        frame: &Frame,
        lod: &Lod,
        cascades: [bool; SHADOW_CASCADES],
    ) -> Result<bool> {
        let views = frame.ground_views(cascades);
        quadtree::select(&self.pyramid, lod, &views, &mut self.patches);
        self.surface.show(device, slot, &self.patches)?;
        Ok(self.shown.replace(*lod) != Some(*lod))
    }

    /// Draws the ground for the camera, or for a shadow cascade.
    pub unsafe fn draw(
        &self,
        list: &ID3D12GraphicsCommandList,
        pipeline: &ID3D12PipelineState,
        cascade: Option<usize>,
    ) {
        let projection = match cascade {
            Some(_) => Projection::Shadow,
            None => Projection::Camera,
        };
        list.SetPipelineState(pipeline);
        list.SetGraphicsRoot32BitConstant(1, projection as u32, 0);
        list.IASetPrimitiveTopology(D3D_PRIMITIVE_TOPOLOGY_TRIANGLELIST);
        let view = cascade.map_or(0, |cascade| 1 + cascade);
        self.surface.draw(list, view, TERRAIN_PATCHES_ROOT);
    }

    /// Draws `count` instances of the triangles of a patch, for what lies on the
    /// squares of the ground and takes its levels: the water.
    pub unsafe fn draw_instances(&self, list: &ID3D12GraphicsCommandList, count: u32) {
        self.surface.draw_instances(list, count);
    }

    /// How many triangles the camera has of the ground in the last frame.
    pub fn triangles(&self) -> u32 {
        self.surface.patch_count(0) * PATCH_TRIANGLES
    }
}
