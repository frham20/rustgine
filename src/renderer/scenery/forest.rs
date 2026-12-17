//! The forest: trees sown on tiles of the map, grouped into stands that the GPU
//! culls and draws.

use super::{stream_size, FOREST_VIEW_COUNT, LODS_PER_VIEW};
use crate::terrain::math::mix;
use crate::{
    gpu::{buffer_with_flags, upload_to_gpu},
    terrain::{
        landforms::forest_density,
        map::TerrainMap,
        trees::{ErasedDisc, PlacedTree},
        water::Water,
    },
};
use glam::Vec2;
use windows::{core::Result, Win32::Graphics::Direct3D12::*};

#[repr(C)]
pub(super) struct Stand {
    center: [f32; 3],
    first: u32,
    extent: [f32; 3],
    count: u32,
}

// Trees and stands on square tiles of about 125 m, each sown on a grid.
const TILE_CELLS: u32 = 16;

// Tiles per side of the forest and their size.
pub(super) fn forest_grid(map: &TerrainMap) -> (u32, f32) {
    let side = map.side_m();
    // More tiles could give the anchoring pass too many trees for one dispatch.
    let tiles = ((side / 125.0).round() as u32).clamp(1, 127);
    (tiles, side / tiles as f32)
}

/// The trees of one tile and the elevations that they span.
pub(super) struct Tile {
    pub(super) trees: Vec<[f32; 4]>,
    pub(super) lo: f32,
    pub(super) hi: f32,
}

/// The tile that holds the coordinate `v` of the map plane.
fn tile_of(map: &TerrainMap, v: f32) -> u32 {
    let (tiles, tile_size) = forest_grid(map);
    (((v + map.side_m() * 0.5) / tile_size).max(0.0) as u32).min(tiles - 1)
}

/// The trees placed by hand and the erased discs, sorted by the tiles that they
/// touch. Both are empty for a map with none.
#[derive(Default)]
pub(super) struct TileTrees {
    placed: Vec<Vec<PlacedTree>>,
    erased: Vec<Vec<ErasedDisc>>,
}

impl TileTrees {
    pub(super) fn new(map: &TerrainMap) -> Self {
        let layer = &map.trees;
        if layer.is_empty() {
            return Self::default();
        }
        let (tiles, _) = forest_grid(map);
        let count = (tiles * tiles) as usize;
        let mut sorted = Self {
            placed: vec![Vec::new(); count],
            erased: vec![Vec::new(); count],
        };
        for tree in &layer.placed {
            let (x, z) = (tile_of(map, tree.position.x), tile_of(map, tree.position.y));
            sorted.placed[(z * tiles + x) as usize].push(*tree);
        }
        for disc in &layer.erased {
            let (lo, hi) = (disc.center - disc.radius, disc.center + disc.radius);
            for z in tile_of(map, lo.y)..=tile_of(map, hi.y) {
                for x in tile_of(map, lo.x)..=tile_of(map, hi.x) {
                    sorted.erased[(z * tiles + x) as usize].push(*disc);
                }
            }
        }
        sorted
    }

    fn of(&self, tile: u32) -> (&[PlacedTree], &[ErasedDisc]) {
        let tile = tile as usize;
        (
            self.placed.get(tile).map_or(&[], Vec::as_slice),
            self.erased.get(tile).map_or(&[], Vec::as_slice),
        )
    }
}

pub(super) fn scatter_tile(
    map: &TerrainMap,
    water_level: f32,
    water: Option<&Water>,
    by_hand: &TileTrees,
    tile: u32,
) -> Tile {
    let (placed, erased) = by_hand.of(tile);
    let (tiles, tile_size) = forest_grid(map);
    let spacing = tile_size / TILE_CELLS as f32;
    let (tx, tz) = (tile % tiles, tile / tiles);
    let origin = Vec2::new(tx as f32, tz as f32) * tile_size - map.side_m() * 0.5;
    let (mut lo, mut hi) = (f32::MAX, f32::MIN);
    let mut trees = Vec::new();
    // A map without automatic forest, or a biome without trees, only has the
    // trees placed by hand.
    let tree = map.biome.first_tree();
    let cells = if map.forest && tree.is_some() {
        TILE_CELLS
    } else {
        0
    };
    let (height_min, height_max) = tree.map_or((0.0, 0.0), |t| (t.height_min_m, t.height_max_m));
    for z in 0..cells {
        for x in 0..cells {
            let seed = mix((tz * TILE_CELLS + z) * (tiles * TILE_CELLS) + tx * TILE_CELLS + x);
            let rand = |salt| (mix(seed ^ salt) >> 8) as f32 / 16_777_216.0;
            let p =
                origin + (Vec2::new(x as f32, z as f32) + Vec2::new(rand(3), rand(5))) * spacing;
            if erased.iter().any(|disc| disc.covers(p)) {
                continue;
            }
            let y = map.height_at(p);
            let dx = map.height_at(p + Vec2::X * 4.0) - y;
            let dz = map.height_at(p + Vec2::Y * 4.0) - y;
            let slope = dx.hypot(dz) * 0.25;
            let mut density = forest_density(p, y, slope, water_level) * map.biome.forest_density;
            // Keeps the crowns clear of the water and of its gravel banks.
            if let Some(water) = water {
                density *= (1.0 - 2.5 * water.cover_at(map, p, 8.0)).max(0.0);
            }
            if rand(7) >= density {
                continue;
            }
            let h = (height_min + (height_max - height_min) * rand(11))
                * (0.58 + 0.42 * density.min(1.0));
            trees.push([p.x, y - 0.8, p.y, h]);
            lo = lo.min(y - 1.0);
            hi = hi.max(y + h);
        }
    }
    // The placed trees come last, and stand on the ground as it is now.
    for tree in placed {
        let y = map.height_at(tree.position);
        // A tree stands on dry ground, as the tree tool plants it. One that the
        // ground fell away under stays in the map, out of sight, and comes back
        // if the ground rises.
        if y < water_level {
            continue;
        }
        trees.push([tree.position.x, y - 0.8, tree.position.y, tree.height]);
        lo = lo.min(y - 1.0);
        hi = hi.max(y + tree.height);
    }
    Tile { trees, lo, hi }
}

/// The tiles that a rectangle of the map plane touches.
pub(super) fn tiles_under(map: &TerrainMap, lo: Vec2, hi: Vec2) -> impl Iterator<Item = u32> {
    let (tiles, _) = forest_grid(map);
    let (x, z) = (
        tile_of(map, lo.x)..=tile_of(map, hi.x),
        tile_of(map, lo.y)..=tile_of(map, hi.y),
    );
    z.flat_map(move |z| x.clone().map(move |x| z * tiles + x))
}

// One stand for each tile with trees, which follow each other in the instance
// buffer.
pub(super) fn stands_of(map: &TerrainMap, forest: &[Tile]) -> Vec<Stand> {
    let (tiles, tile_size) = forest_grid(map);
    let mut first = 0;
    let mut stands = Vec::new();
    for (i, tile) in (0..).zip(forest) {
        if tile.trees.is_empty() {
            continue;
        }
        let at = Vec2::new((i % tiles) as f32, (i / tiles) as f32);
        let mid = at * tile_size - map.side_m() * 0.5 + tile_size * 0.5;
        let count = tile.trees.len() as u32;
        stands.push(Stand {
            first,
            count,
            center: [mid.x, (tile.lo + tile.hi) * 0.5, mid.y],
            extent: [
                tile_size * 0.5 + 9.0,
                (tile.hi - tile.lo) * 0.5 + 28.0, // Allow for grounding on coarser terrain triangles.
                tile_size * 0.5 + 9.0,
            ],
        });
        first += count;
    }
    stands
}

// The stand list and the draw streams that culling fills from it. A map may
// have no forest, and a buffer cannot be empty.
pub(super) unsafe fn stand_buffers(
    device: &ID3D12Device,
    list: &ID3D12GraphicsCommandList,
    staging: &mut Vec<ID3D12Resource>,
    mut stands: Vec<Stand>,
) -> Result<(ID3D12Resource, ID3D12Resource)> {
    if stands.is_empty() {
        stands.push(Stand {
            center: [0.0; 3],
            first: 0,
            extent: [0.0; 3],
            count: 0,
        });
    }
    let commands = buffer_with_flags(
        device,
        (FOREST_VIEW_COUNT * LODS_PER_VIEW) as u64 * stream_size(stands.len() as u32),
        D3D12_HEAP_TYPE_DEFAULT,
        D3D12_RESOURCE_STATE_COMMON,
        D3D12_RESOURCE_FLAG_ALLOW_UNORDERED_ACCESS,
    )?;
    let stands = upload_to_gpu(
        device,
        list,
        &stands,
        D3D12_RESOURCE_STATE_NON_PIXEL_SHADER_RESOURCE,
        staging,
    )?;
    Ok((stands, commands))
}
