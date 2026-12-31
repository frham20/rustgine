//! The heightfield of the world. The generator, the brushes and the file format
//! write it; the renderer and the derived maps read it. Nothing here touches
//! Direct3D.

use super::{
    generator::hydrology::RiverParams, ground::Ground, paint::Paint, trees::TreeLayer,
    vista::VistaParams,
};
use crate::{
    atmosphere::Atmosphere,
    profiler::heap::{self, Tag},
    rivers::layer::RiverLayer,
    roads::layer::RoadLayer,
};
use glam::{UVec2, Vec2};
use rayon::prelude::*;
use std::sync::Arc;

pub const MIN_SIDE_M: f32 = 1_000.0;
pub const MAX_SIDE_M: f32 = 16_000.0;
pub const MIN_STEP_M: f32 = 0.5;
pub const MAX_STEP_M: f32 = 16.0;
/// The most cells per side: 4 km at 0.5 m, 8 km at 1 m or 16 km at 2 m.
pub const MAX_CELLS: u32 = 8192;
/// The map that the editor and the runtime start with: flat, 1 024 cells of
/// 0.98 m, in the sea.
pub const DEFAULT_SIDE_M: f32 = MIN_SIDE_M;
pub const DEFAULT_STEP_M: f32 = 1.0;
/// The elevation of a flat map, and the water level that leaves it dry.
pub const FLAT_HEIGHT_M: f32 = 200.0;
pub const FLAT_WATER_M: f32 = 165.0;
/// The number of cells per side is a multiple of this, so that the renderer can
/// cover any map with whole patches.
pub const CELL_BLOCK: u32 = 64;
/// Water is followed over at most this many cells per side, of at least this size.
const FLOW_CELLS: u32 = 2048;
const FLOW_STEP_M: f32 = 3.0;

#[derive(Clone)]
pub struct TerrainMap {
    /// Cells per side.
    pub cells: u32,
    /// Distance between neighbouring height samples.
    pub step_m: f32,
    /// `(cells + 1)²` elevations in metres, row by row along +Z, each row along +X. The
    /// rivers and the roads are dug into them: `edit_natural` changes the relief under them.
    /// Shared, so that a thread can keep those of one moment while the map is edited: a
    /// write copies them first if one still does (`Arc::make_mut`).
    pub heights: Arc<Vec<f32>>,
    pub water_level: f32,
    /// The forest of the biomes is sown by itself. Off only on the test patch of the
    /// biome editor, whose trees are all placed by hand; no map file keeps it.
    pub forest: bool,
    /// The settings of a generated map with water above its water level. It then has lakes
    /// in its hollows. None for a map without, as a flat one; its rivers, if it has some,
    /// are in `courses` either way.
    pub rivers: Option<RiverParams>,
    /// The rivers, and the relief as it is without them.
    pub courses: RiverLayer,
    /// The trees placed by hand and the areas where the automatic forest is erased.
    pub trees: TreeLayer,
    /// What lies beyond the edge of the map.
    pub vista: VistaParams,
    /// The Sun, the sky and the lens of the scene. The renderer does not
    /// read it from the map: the editor gives it to the renderer.
    pub atmosphere: Atmosphere,
    /// The roads, and the relief as it is without them.
    pub roads: RoadLayer,
    /// The layers of the ground: what each looks like and where the ground places it.
    pub ground: Ground,
    /// Where layers were painted over the ground.
    pub paint: Paint,
}

/// Returns the cell count and sample spacing for a requested size. The side is
/// kept; the spacing moves slightly so that the cell count is a whole number of
/// blocks, and further where there would be more than `MAX_CELLS`.
pub fn grid_for(side_m: f32, step_m: f32) -> (u32, f32) {
    let side = side_m.clamp(MIN_SIDE_M, MAX_SIDE_M);
    let step = step_m.clamp(MIN_STEP_M, MAX_STEP_M);
    let blocks = (side / step / CELL_BLOCK as f32).round() as u32;
    let cells = (blocks.max(1) * CELL_BLOCK).min(MAX_CELLS);
    (cells, side / cells as f32)
}

/// How many cells of a map make one cell of the grid on which its water is followed: that
/// work is sequential, and rivers are wider than the cells of a dense map. Always divides
/// the number of cells.
pub(super) fn flow_factor(cells: u32, step_m: f32) -> u32 {
    let mut factor = 1;
    while factor < CELL_BLOCK
        && (cells / factor > FLOW_CELLS || step_m * (factor as f32) < FLOW_STEP_M)
    {
        factor *= 2;
    }
    factor
}

impl TerrainMap {
    /// Fills a map from a function of the world position. The map is centred on
    /// the origin.
    pub fn from_fn(
        side_m: f32,
        step_m: f32,
        water_level: f32,
        height: impl Fn(Vec2) -> f32 + Sync,
    ) -> Self {
        let (cells, step_m) = grid_for(side_m, step_m);
        Self::on_grid(cells, step_m, water_level, height)
    }

    /// The same for a grid that is already chosen.
    pub(super) fn on_grid(
        cells: u32,
        step_m: f32,
        water_level: f32,
        height: impl Fn(Vec2) -> f32 + Sync,
    ) -> Self {
        let mut map = Self {
            cells,
            step_m,
            heights: Arc::default(),
            water_level,
            forest: true,
            rivers: None,
            courses: RiverLayer::default(),
            trees: TreeLayer::default(),
            vista: VistaParams::default(),
            atmosphere: Atmosphere::default(),
            roads: RoadLayer::default(),
            ground: Ground::default(),
            paint: Paint::default(),
        };
        let samples = map.samples();
        let _tag = heap::tagged(Tag::Terrain);
        let heights = (0..samples * samples)
            .into_par_iter()
            .map(|i| height(map.position(i % samples, i / samples)))
            .collect();
        map.heights = Arc::new(heights);
        map
    }

    /// A level plain above its water level.
    pub fn flat(side_m: f32, step_m: f32) -> Self {
        Self::from_fn(side_m, step_m, FLAT_WATER_M, |_| FLAT_HEIGHT_M)
    }

    /// Height samples per side.
    pub fn samples(&self) -> u32 {
        self.cells + 1
    }

    pub fn side_m(&self) -> f32 {
        self.cells as f32 * self.step_m
    }

    /// Index of a sample in `heights`.
    pub fn index(&self, x: u32, z: u32) -> usize {
        (z * self.samples() + x) as usize
    }

    /// World XZ position of a sample.
    pub fn position(&self, x: u32, z: u32) -> Vec2 {
        Vec2::new(x as f32, z as f32) * self.step_m - Vec2::splat(self.side_m() * 0.5)
    }

    pub fn height(&self, x: u32, z: u32) -> f32 {
        self.heights[self.index(x, z)]
    }

    /// Bilinear elevation at a world position, clamped to the map.
    pub fn height_at(&self, xz: Vec2) -> f32 {
        self.bilinear(&self.heights, xz)
    }

    /// The same in another layer of elevations of this map.
    pub fn bilinear(&self, heights: &[f32], xz: Vec2) -> f32 {
        let height = |x: u32, z: u32| heights[self.index(x, z)];
        let p = (xz / self.step_m + Vec2::splat(self.cells as f32 * 0.5))
            .clamp(Vec2::ZERO, Vec2::splat(self.cells as f32));
        let x = (p.x as u32).min(self.cells - 1);
        let z = (p.y as u32).min(self.cells - 1);
        let (u, v) = (p.x - x as f32, p.y - z as f32);
        let near = height(x, z) + u * (height(x + 1, z) - height(x, z));
        let far = height(x, z + 1) + u * (height(x + 1, z + 1) - height(x, z + 1));
        near + v * (far - near)
    }
}

/// A rectangle of modified height samples: `min` is included, `max` is not.
/// Every operation that writes a map returns one, and readers refresh only that
/// area. A map whose `cells` or `step_m` changed must be rebuilt instead.
#[derive(Clone, Copy, Default, PartialEq, Eq, Debug)]
pub struct DirtyRect {
    pub min: UVec2,
    pub max: UVec2,
}

impl DirtyRect {
    pub const EMPTY: Self = Self {
        min: UVec2::ZERO,
        max: UVec2::ZERO,
    };

    /// Every sample of the map.
    pub fn all(map: &TerrainMap) -> Self {
        Self {
            min: UVec2::ZERO,
            max: UVec2::splat(map.samples()),
        }
    }

    pub fn is_empty(self) -> bool {
        self.min.x >= self.max.x || self.min.y >= self.max.y
    }

    pub fn union(self, other: Self) -> Self {
        match (self.is_empty(), other.is_empty()) {
            (true, _) => other,
            (_, true) => self,
            _ => Self {
                min: self.min.min(other.min),
                max: self.max.max(other.max),
            },
        }
    }
}

impl Default for TerrainMap {
    fn default() -> Self {
        Self::flat(DEFAULT_SIDE_M, DEFAULT_STEP_M)
    }
}
