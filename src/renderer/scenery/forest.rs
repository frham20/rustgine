//! The forest: trees sown on tiles of the map, grouped into stands that the GPU
//! culls and draws.

use super::{FOREST_VIEW_COUNT, LODS_PER_VIEW};
use crate::terrain::math::mix;
use crate::{
    biomes::biome::{BiomeTree, MAX_TREES},
    gpu::{buffer_with_flags, upload_to_gpu},
    terrain::{
        ground::MAX_BIOMES,
        ground_sample::Place,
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

/// A number of where a placed tree stands, for what is drawn by lot for it.
fn seed_of(tree: &PlacedTree) -> u32 {
    mix(tree.position.x.to_bits() ^ mix(tree.position.y.to_bits()))
}

/// What the biomes of the layers make of the forest at a place: of each, how much of
/// the forest that the ground can take it grows there.
fn grown_at(map: &TerrainMap, p: Vec2, water_level: f32) -> [f32; MAX_BIOMES] {
    let ground = &map.ground;
    let shares = ground.forest_shares(map, &Place::of_map(map, p, water_level));
    std::array::from_fn(|i| match &ground.biomes[i] {
        Some(biome) if !biome.trees.is_empty() => shares[i] * biome.forest_density,
        _ => 0.0,
    })
}

/// The tree that a roll of `chance`, in `0..1`, picks where the biomes grow as much of
/// the forest as `grown` says: its place among the trees of the biomes, the biome and the
/// tree of that biome. `None` when no tree has a share there.
fn pick(map: &TerrainMap, grown: &[f32; MAX_BIOMES], chance: f32) -> Option<(usize, u8)> {
    let mut left = chance * grown.iter().sum::<f32>();
    let mut picked = None;
    for (slot, (biome, &weight)) in map.ground.biomes.iter().zip(grown).enumerate() {
        let Some(biome) = biome.as_ref().filter(|_| weight > 0.0) else {
            continue;
        };
        if let Some(tree) = biome.pick((left / weight).clamp(0.0, 0.999_999)) {
            picked = Some((slot, tree));
            if left < weight {
                break;
            }
        }
        left -= weight;
    }
    let (slot, tree) = picked?;
    let id = (slot * MAX_TREES + tree) as u8;
    let (at, _) = map.ground.tree(id)?;
    Some((at, id))
}

/// The tree of the biomes that a tree placed by hand is, as its place among them. One
/// whose species no biome has is picked from where it stands: among the trees of the
/// biomes there, or of all of them where none grows.
fn species_of(map: &TerrainMap, water_level: f32, tree: &PlacedTree) -> Option<usize> {
    if let Some((at, kind)) = map.ground.tree(tree.species) {
        return (!kind.is_missing()).then_some(at);
    }
    let chance = (mix(seed_of(tree) ^ 17) >> 8) as f32 / 16_777_216.0;
    let here = grown_at(map, tree.position, water_level);
    let anywhere = || {
        let biomes = &map.ground.biomes;
        std::array::from_fn(|i| f32::from(biomes[i].is_some()))
    };
    pick(map, &here, chance)
        .or_else(|| pick(map, &anywhere(), chance))
        .map(|(at, _)| at)
}

/// The trees of a tile, one `Tile` for each tree of the biomes of the map. The last
/// number of each is its height in metres, or its scale if the tree is a model,
/// whose height the scattering does not know.
pub(super) fn scatter_tile(
    map: &TerrainMap,
    water_level: f32,
    water: Option<&Water>,
    by_hand: &TileTrees,
    tile: u32,
) -> Vec<Tile> {
    let (placed, erased) = by_hand.of(tile);
    let (tiles, tile_size) = forest_grid(map);
    let spacing = tile_size / TILE_CELLS as f32;
    let (tx, tz) = (tile % tiles, tile / tiles);
    let origin = Vec2::new(tx as f32, tz as f32) * tile_size - map.side_m() * 0.5;
    let kinds: Vec<&BiomeTree> = map.ground.trees().collect();
    let mut groves: Vec<Tile> = kinds
        .iter()
        .map(|_| Tile {
            trees: Vec::new(),
            lo: f32::MAX,
            hi: f32::MIN,
        })
        .collect();
    // The most forest that a place can grow, whatever the layers there.
    let densest = (map.ground.biomes.iter().flatten())
        .filter(|biome| !biome.trees.is_empty())
        .map(|biome| biome.forest_density)
        .fold(0.0, f32::max);
    // A map without automatic forest, or without trees in its biomes, only has the
    // trees placed by hand.
    let cells = if map.forest && densest > 0.0 {
        TILE_CELLS
    } else {
        0
    };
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
            let mut open = forest_density(p, y, water_level);
            // Keeps the crowns clear of the water and of its gravel banks.
            if let Some(water) = water {
                open *= (1.0 - 2.5 * water.cover_at(map, p, 8.0)).max(0.0);
            }
            // Most places are told apart before what their layers are is worked out.
            let roll = rand(7);
            if roll >= open * densest || map.roads.shape().cover.clears(p) {
                continue;
            }
            let grown = grown_at(map, p, water_level);
            let density = open * grown.iter().sum::<f32>();
            if roll >= density {
                continue;
            }
            let Some((species, _)) = pick(map, &grown, rand(13)) else {
                continue;
            };
            let kind = &kinds[species];
            let [low, high] = kind.size_range();
            let mut h = low + (high - low) * rand(11);
            // Conifers are smaller where the forest thins out. A model keeps the scales
            // that were asked for.
            if kind.model_id().is_none() {
                h *= 0.58 + 0.42 * density.min(1.0);
            }
            let grove = &mut groves[species];
            grove.trees.push([p.x, y - 0.8, p.y, h]);
            grove.lo = grove.lo.min(y - 1.0);
            grove.hi = grove.hi.max(y + h);
        }
    }
    // The placed trees come last, and stand on the ground as it is now.
    for tree in placed {
        let y = map.height_at(tree.position);
        // A tree stands on dry ground, as the tree tool plants it. One that the
        // ground fell away under, or that a road covers, stays in the map, out of sight, and comes back
        // if the ground rises or the road goes.
        let on_road = map.roads.shape().cover.is_near(tree.position, 0.0);
        if y < water_level || on_road {
            continue;
        }
        let Some(species) = species_of(map, water_level, tree) else {
            continue;
        };
        // The height of a planted tree is that of a conifer. A model takes a scale of
        // its range instead.
        let kind = kinds[species];
        let size = if kind.model_id().is_some() {
            let [low, high] = kind.size_range();
            low + (high - low) * ((mix(seed_of(tree) ^ 29) >> 8) as f32 / 16_777_216.0)
        } else {
            tree.height
        };
        let grove = &mut groves[species];
        grove
            .trees
            .push([tree.position.x, y - 0.8, tree.position.y, size]);
        grove.lo = grove.lo.min(y - 1.0);
        grove.hi = grove.hi.max(y + size);
    }
    groves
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

// The stand list, and the buffers that culling fills from it: the counts of each stand and the lists
// of the trees to draw. A map may have no forest, and a buffer cannot be empty.
pub(super) unsafe fn stand_buffers(
    device: &ID3D12Device,
    list: &ID3D12GraphicsCommandList,
    staging: &mut Vec<ID3D12Resource>,
    mut stands: Vec<Stand>,
    tree_count: u32,
) -> Result<CullBuffers> {
    let stand_count = stands.len() as u64;
    if stands.is_empty() {
        stands.push(Stand {
            center: [0.0; 3],
            first: 0,
            extent: [0.0; 3],
            count: 0,
        });
    }
    let uav = D3D12_RESOURCE_FLAG_ALLOW_UNORDERED_ACCESS;
    let u32_bytes = size_of::<u32>() as u64;
    // The counts of each stand in each level of each view, then the sum of each level of each view. It
    // is only ever used as a UAV, which a buffer in the common state is promoted to.
    let counts = buffer_with_flags(
        device,
        (stand_count + 1) * (FOREST_VIEW_COUNT * LODS_PER_VIEW) as u64 * u32_bytes,
        D3D12_HEAP_TYPE_DEFAULT,
        D3D12_RESOURCE_STATE_COMMON,
        uav,
    )?;
    // A list for each view, with room for every tree.
    let lists = buffer_with_flags(
        device,
        FOREST_VIEW_COUNT as u64 * u64::from(tree_count.max(1)) * u32_bytes,
        D3D12_HEAP_TYPE_DEFAULT,
        D3D12_RESOURCE_STATE_COMMON,
        uav,
    )?;
    let stands = upload_to_gpu(
        device,
        list,
        &stands,
        D3D12_RESOURCE_STATE_NON_PIXEL_SHADER_RESOURCE,
        staging,
    )?;
    Ok(CullBuffers {
        stands,
        counts,
        lists,
    })
}

/// What culling reads and writes for the trees of a grove.
pub(super) struct CullBuffers {
    pub(super) stands: ID3D12Resource,
    pub(super) counts: ID3D12Resource,
    pub(super) lists: ID3D12Resource,
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::biomes::biome::{Biome, TreeKind};
    use crate::ecs::id::ModelId;
    use crate::terrain::ground::Ground;
    use crate::trees::params::ConiferParams;

    /// The trees that the forest sows for each tree of `biome`, on a plain.
    fn sown(biome: Biome) -> Vec<usize> {
        let mut map = TerrainMap::flat(2048.0, 16.0);
        map.forest = true;
        // The plain stands 50 m above the water, where the forest grows.
        map.water_level = map.heights[0] - 50.0;
        map.ground = meadow_of(biome);
        let by_hand = TileTrees::new(&map);
        let (tiles, _) = forest_grid(&map);
        let mut counts = vec![0; map.ground.trees().count()];
        for tile in 0..tiles * tiles {
            let groves = scatter_tile(&map, map.water_level, None, &by_hand, tile);
            for (count, grove) in counts.iter_mut().zip(groves) {
                *count += grove.trees.len();
            }
        }
        counts
    }

    /// A ground of one meadow that grows `biome`.
    fn meadow_of(biome: Biome) -> Ground {
        let mut ground = Ground::default();
        ground.layers.truncate(1);
        ground.biomes = Default::default();
        ground.biomes[0] = Some(biome);
        ground
    }

    fn tree(share: f32) -> BiomeTree {
        BiomeTree {
            share,
            ..BiomeTree::new("Tree", ConiferParams::default())
        }
    }

    /// A model is sown where a tree would be, at a scale of its range.
    #[test]
    fn a_model_is_sown_at_its_scales() {
        let rock = BiomeTree {
            kind: TreeKind::Model {
                id: ModelId::from_bits(1).unwrap(),
                scale_min: 0.5,
                scale_max: 2.0,
            },
            ..tree(100.0)
        };
        let mut map = TerrainMap::flat(2048.0, 16.0);
        map.forest = true;
        map.water_level = map.heights[0] - 50.0;
        map.ground = meadow_of(Biome {
            trees: vec![rock],
            ..Biome::default()
        });
        map.trees
            .placed
            .push(PlacedTree::with_seed(Vec2::ZERO, 20.0, 0.5, 0));
        let by_hand = TileTrees::new(&map);
        let (tiles, _) = forest_grid(&map);
        let sizes: Vec<f32> = (0..tiles * tiles)
            .flat_map(|tile| scatter_tile(&map, map.water_level, None, &by_hand, tile))
            .flat_map(|grove| grove.trees)
            .map(|tree| tree[3])
            .collect();
        assert!(sizes.len() > 100);
        assert!(sizes.iter().all(|size| (0.5..=2.0).contains(size)));
    }

    /// Trees share the forest that the ground allows by their shares, and the
    /// forest is the same one as with a single tree: only who stands where moves.
    #[test]
    fn the_trees_share_the_same_forest() {
        let alone = sown(Biome {
            trees: vec![tree(100.0)],
            ..Biome::default()
        })[0];
        assert!(alone > 100, "the plain grows no forest: {alone} trees");
        let shared = sown(Biome {
            trees: vec![tree(70.0), tree(30.0), tree(0.0)],
            ..Biome::default()
        });
        assert_eq!(shared.iter().sum::<usize>(), alone);
        assert_eq!(shared[2], 0);
        let first = shared[0] as f32 / alone as f32;
        assert!((0.6..0.8).contains(&first), "the first tree has {first}");
    }

    #[test]
    fn a_biome_without_trees_sows_nothing() {
        assert!(sown(Biome {
            trees: Vec::new(),
            ..Biome::default()
        })
        .is_empty());
    }
}
