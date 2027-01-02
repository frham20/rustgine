//! The forest: trees sown on tiles of the map, grouped into stands that the GPU
//! culls and draws. Its undergrowth is sown on the same tiles, but only on those
//! around the camera.

use super::{pool::Pool, FOREST_VIEW_COUNT, LODS_PER_VIEW};
use crate::profiler::memory::Category;
use crate::terrain::math::mix;
use crate::{
    biomes::biome::{BiomeTree, MAX_TREES},
    gpu::{label, transition},
    terrain::{
        ground::MAX_BIOMES,
        ground_sample::Place,
        landforms::shore_room,
        map::TerrainMap,
        trees::{ErasedDisc, PlacedTree},
        water::Water,
    },
};
use glam::{IVec2, Vec2, Vec3};
use std::collections::BTreeSet;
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

/// Past this distance from the camera no bush of the undergrowth is drawn.
pub(super) const UNDERGROWTH_REACH_M: f32 = 120.0;
/// The distance between two spots of the undergrowth.
const BUSH_SPACING_M: f32 = 2.0;
/// The size of the colonies that the undergrowth grows in.
const COLONY_M: f32 = 12.0;
/// The share of the spots of a colony that a bush takes.
const COLONY_FILL: f32 = 0.8;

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

impl Tile {
    pub(super) fn empty() -> Self {
        Self {
            trees: Vec::new(),
            lo: f32::MAX,
            hi: f32::MIN,
        }
    }

    /// Adds a copy that stands at `p` on a ground of elevation `y`.
    fn grow(&mut self, p: Vec2, y: f32, size: f32) {
        self.trees.push([p.x, y - 0.8, p.y, size]);
        self.lo = self.lo.min(y - 1.0);
        self.hi = self.hi.max(y + size);
    }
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
        Some(biome) => shares[i] * biome.density(),
        None => 0.0,
    })
}

/// The tree that a roll of `chance`, in `0..1`, picks where the biomes grow as much of
/// the forest as `grown` says: its place among the trees of the biomes, the biome and the
/// tree of that biome. `None` when no tree has a density there.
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
    if let Some((at, _)) = map.ground.tree(tree.species) {
        return Some(at);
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
/// number of each is its scale: the scattering does not know how tall a model is.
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
    let mut groves: Vec<Tile> = kinds.iter().map(|_| Tile::empty()).collect();
    // The most forest that a place can grow, whatever the layers there.
    let densest = (map.ground.biomes.iter().flatten())
        .map(crate::biomes::biome::Biome::density)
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
            // Keeps the crowns clear of the water and of its gravel banks.
            let open = open_ground(map, water_level, water, p, y, 8.0);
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
            groves[species].grow(p, y, low + (high - low) * rand(11));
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
        let [low, high] = kinds[species].size_range();
        let size = low + (high - low) * ((mix(seed_of(tree) ^ 29) >> 8) as f32 / 16_777_216.0);
        groves[species].grow(tree.position, y, size);
    }
    groves
}

/// How much of what can grow at `p`, at the elevation `y`, the water leaves room for,
/// keeping `margin` metres from it.
fn open_ground(
    map: &TerrainMap,
    water_level: f32,
    water: Option<&Water>,
    p: Vec2,
    y: f32,
    margin: f32,
) -> f32 {
    let open = shore_room(y, water_level);
    match water {
        Some(water) => open * (1.0 - 2.5 * water.cover_at(map, p, margin)).max(0.0),
        None => open,
    }
}

/// The colony that holds `p`: that of the nearest of the points scattered one to each
/// square of `COLONY_M`, as a number drawn for it.
fn colony_of(p: Vec2) -> u32 {
    let square = (p / COLONY_M).floor().as_ivec2();
    let mut nearest = (f32::MAX, 0);
    for z in -1..=1 {
        for x in -1..=1 {
            let at = square + IVec2::new(x, z);
            let seed = mix(mix(at.x as u32 ^ 0x5bd1_e995).wrapping_add(at.y as u32));
            let rand = |salt| (mix(seed ^ salt) >> 8) as f32 / 16_777_216.0;
            let point = (at.as_vec2() + Vec2::new(rand(3), rand(5))) * COLONY_M;
            let distance = point.distance_squared(p);
            if distance < nearest.0 {
                nearest = (distance, seed);
            }
        }
    }
    nearest.1
}

/// The undergrowth of a tile, one `Tile` for each of its models in the biomes of the
/// map. Each colony grows one model, or nothing, by lot: the colonies of a model cover
/// about its share of the ground of its biome.
pub(super) fn scatter_undergrowth(
    map: &TerrainMap,
    water_level: f32,
    water: Option<&Water>,
    by_hand: &TileTrees,
    tile: u32,
) -> Vec<Tile> {
    let (_, erased) = by_hand.of(tile);
    let ground = &map.ground;
    let kinds: Vec<&BiomeTree> = ground.undergrowth().collect();
    let mut groves: Vec<Tile> = kinds.iter().map(|_| Tile::empty()).collect();
    // The most that a place can be covered, whatever the layers there.
    let most = (ground.biomes.iter().flatten())
        .map(crate::biomes::biome::Biome::undergrowth_cover)
        .fold(0.0, f32::max);
    if most <= 0.0 {
        return groves;
    }
    let (tiles, tile_size) = forest_grid(map);
    let cells = (tile_size / BUSH_SPACING_M).round() as u32;
    let spacing = tile_size / cells as f32;
    let (tx, tz) = (tile % tiles, tile / tiles);
    let origin = Vec2::new(tx as f32, tz as f32) * tile_size - map.side_m() * 0.5;
    for z in 0..cells {
        for x in 0..cells {
            let spot = (tz * cells + z) * (tiles * cells) + tx * cells + x;
            let seed = mix(spot ^ 0x2c1b_3c6d);
            let rand = |salt| (mix(seed ^ salt) >> 8) as f32 / 16_777_216.0;
            if rand(7) >= COLONY_FILL {
                continue;
            }
            let p =
                origin + (Vec2::new(x as f32, z as f32) + Vec2::new(rand(3), rand(5))) * spacing;
            // Looked up a little off the spot, so that the edges of the colonies are
            // ragged.
            let stray = (Vec2::new(rand(17), rand(19)) - 0.5) * 0.35 * COLONY_M;
            let colony = colony_of(p + stray);
            let chance = (mix(colony ^ 23) >> 8) as f32 / 16_777_216.0;
            if chance >= most || erased.iter().any(|disc| disc.covers(p)) {
                continue;
            }
            let y = map.height_at(p);
            let open = open_ground(map, water_level, water, p, y, 2.0);
            if chance >= open * most || map.roads.shape().cover.clears(p) {
                continue;
            }
            let shares = ground.forest_shares(map, &Place::of_map(map, p, water_level));
            // What each biome covers here.
            let covers: [f32; MAX_BIOMES] = std::array::from_fn(|i| {
                let biome = ground.biomes[i].as_ref();
                biome.map_or(0.0, |biome| shares[i] * biome.undergrowth_cover())
            });
            if chance >= open * covers.iter().sum::<f32>() {
                continue;
            }
            // Which model the colony grows, by the part that each has of that cover.
            let models = (ground.biomes.iter().enumerate())
                .filter_map(|(slot, biome)| Some((shares[slot], biome.as_ref()?)))
                .flat_map(|(share, biome)| {
                    // What its density and the bound of all the ground make of the covers.
                    let part = share * biome.undergrowth_cover() / biome.bush_covers().max(1e-6);
                    (biome.undergrowth.iter()).map(move |bush| part * bush.density.max(0.0))
                });
            let mut left = (mix(colony ^ 31) >> 8) as f32 / 16_777_216.0;
            left *= models.clone().sum::<f32>();
            let picked = models.enumerate().find(|&(_, part)| {
                let found = left < part;
                left -= part;
                found
            });
            let Some((species, _)) = picked else {
                continue;
            };
            let [low, high] = kinds[species].size_range();
            groves[species].grow(p, y, low + (high - low) * rand(11));
        }
    }
    groves
}

/// The tiles whose undergrowth is sown for a camera at `eye`, which had those of
/// `sown`: those within its reach, and those of `sown` until they are well out of it,
/// so that a camera that goes back and forth sows nothing again.
pub(super) fn undergrowth_window<'a>(
    map: &'a TerrainMap,
    eye: Vec3,
    sown: &'a BTreeSet<u32>,
) -> impl Iterator<Item = u32> + 'a {
    let at = Vec2::new(eye.x, eye.z);
    // From high above, no bush is within reach.
    let low_enough = eye.y - map.height_at(at) <= UNDERGROWTH_REACH_M + 30.0;
    let (near, far) = (UNDERGROWTH_REACH_M + 10.0, UNDERGROWTH_REACH_M + 40.0);
    // In the order of the tiles, as a `BTreeSet` holds them.
    tiles_under(map, at - far, at + far).filter(move |&tile| {
        let distance = distance_to_tile(map, at, tile);
        low_enough && (distance < near || (distance < far && sown.contains(&tile)))
    })
}

/// How far `at`, on the map plane, is from the square of a tile.
pub(super) fn distance_to_tile(map: &TerrainMap, at: Vec2, tile: u32) -> f32 {
    let (tiles, tile_size) = forest_grid(map);
    let cell = Vec2::new((tile % tiles) as f32, (tile / tiles) as f32);
    let low = cell * tile_size - map.side_m() * 0.5;
    at.clamp(low, low + tile_size).distance(at)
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
    pool: &mut Pool,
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
    let counts = pool.take(
        device,
        (stand_count + 1) * (FOREST_VIEW_COUNT * LODS_PER_VIEW) as u64 * u32_bytes,
        D3D12_HEAP_TYPE_DEFAULT,
        uav,
    )?;
    // A list for each view, with room for every tree.
    let lists = pool.take(
        device,
        FOREST_VIEW_COUNT as u64 * u64::from(tree_count.max(1)) * u32_bytes,
        D3D12_HEAP_TYPE_DEFAULT,
        uav,
    )?;
    let source = pool.filled(device, &stands)?;
    let bytes = size_of_val(stands.as_slice()) as u64;
    let stands = pool.take(
        device,
        bytes,
        D3D12_HEAP_TYPE_DEFAULT,
        D3D12_RESOURCE_FLAG_NONE,
    )?;
    list.CopyBufferRegion(&stands, 0, &source, 0, bytes);
    transition(
        list,
        &stands,
        D3D12_RESOURCE_STATE_COPY_DEST,
        D3D12_RESOURCE_STATE_NON_PIXEL_SHADER_RESOURCE,
    );
    pool.retire(source);
    label(
        &counts,
        "Forest: counts of the trees in view",
        Category::Vegetation,
    );
    label(
        &lists,
        "Forest: lists of the trees in view",
        Category::Vegetation,
    );
    label(&stands, "Forest: stands", Category::Vegetation);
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
    use crate::biomes::biome::Biome;
    use crate::ecs::id::ModelId;
    use crate::terrain::ground::Ground;

    /// The trees that the forest sows for each tree of `biome`, on a plain.
    fn sown(biome: Biome) -> Vec<usize> {
        let mut map = TerrainMap::flat(2048.0, 16.0);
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
        ground.wear_on_base(biome);
        ground
    }

    fn tree(density: f32) -> BiomeTree {
        BiomeTree {
            density,
            ..BiomeTree::new("Tree", ModelId::from_bits(1).unwrap())
        }
    }

    /// A model is sown, and stands where it was planted, at a scale of its range.
    #[test]
    fn a_model_is_sown_at_its_scales() {
        let rock = BiomeTree {
            scale_min: 0.5,
            scale_max: 2.0,
            ..tree(1.0)
        };
        let mut map = TerrainMap::flat(2048.0, 16.0);
        map.water_level = map.heights[0] - 50.0;
        map.ground = meadow_of(Biome {
            trees: vec![rock],
            ..Biome::default()
        });
        map.trees.placed.push(PlacedTree::new(Vec2::ZERO, 0));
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

    /// The densities of the trees add up: those that make 1 together grow the forest of a
    /// single tree of density 1, and only who stands where moves.
    #[test]
    fn the_trees_share_the_same_forest() {
        let alone = sown(Biome {
            trees: vec![tree(1.0)],
            ..Biome::default()
        })[0];
        assert!(alone > 100, "the plain grows no forest: {alone} trees");
        let shared = sown(Biome {
            trees: vec![tree(0.7), tree(0.3), tree(0.0)],
            ..Biome::default()
        });
        assert_eq!(shared.iter().sum::<usize>(), alone);
        assert_eq!(shared[2], 0);
        let first = shared[0] as f32 / alone as f32;
        assert!((0.6..0.8).contains(&first), "the first tree has {first}");
        let sparse = sown(Biome {
            trees: vec![tree(0.25)],
            ..Biome::default()
        })[0];
        let part = sparse as f32 / alone as f32;
        assert!((0.18..0.32).contains(&part), "a quarter grows {part}");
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
