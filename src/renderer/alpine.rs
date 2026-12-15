use crate::{
    gpu::{buffer, buffer_with_flags, transition, upload, upload_to_gpu, upload_to_gpu_with_flags},
    pipeline::{AlpinePipelines, SurfacePass, INDEXED_INSTANCE_STRIDE},
    scene::{Frame, Vertex, SHADOW_CASCADES},
    terrain::{
        alpine::{self, Surroundings},
        map::{DirtyRect, TerrainMap},
        trees::{Area, ErasedDisc, PlacedTree},
        water::{Water, DRY, LAKE},
        Changes, Projection, Terrain,
    },
};
use glam::{UVec2, Vec2, Vec3};
use rayon::prelude::*;
use std::{collections::BTreeSet, f32::consts::TAU};
use windows::{
    core::Result,
    Win32::Graphics::{Direct3D12::*, Dxgi::Common::DXGI_FORMAT_R32_UINT},
};

#[derive(Default)]
struct Mesh {
    vertices: Vec<Vertex>,
    indices: Vec<u32>,
}

impl Mesh {
    fn vertex(&mut self, p: Vec3, n: Vec3) -> u32 {
        let id = self.vertices.len() as u32;
        self.vertices.push(Vertex {
            position: p.to_array(),
            normal: n.to_array(),
        });
        id
    }

    fn quad(&mut self, a: u32, b: u32, c: u32, d: u32) {
        self.indices.extend([a, b, c, a, c, d]);
    }
}

struct GpuMesh {
    vertices: ID3D12Resource,
    indices: ID3D12Resource,
    vertex_bytes: u32,
    count: u32,
}

impl GpuMesh {
    unsafe fn upload(
        mesh: Mesh,
        device: &ID3D12Device,
        list: &ID3D12GraphicsCommandList,
        staging: &mut Vec<ID3D12Resource>,
    ) -> Result<Self> {
        Ok(Self {
            vertices: upload_to_gpu(
                device,
                list,
                &mesh.vertices,
                D3D12_RESOURCE_STATE_VERTEX_AND_CONSTANT_BUFFER,
                staging,
            )?,
            indices: upload_to_gpu(
                device,
                list,
                &mesh.indices,
                D3D12_RESOURCE_STATE_INDEX_BUFFER,
                staging,
            )?,
            vertex_bytes: size_of_val(mesh.vertices.as_slice()) as u32,
            count: mesh.indices.len() as u32,
        })
    }

    unsafe fn bind(&self, list: &ID3D12GraphicsCommandList) {
        list.IASetVertexBuffers(
            0,
            Some(&[D3D12_VERTEX_BUFFER_VIEW {
                BufferLocation: self.vertices.GetGPUVirtualAddress(),
                SizeInBytes: self.vertex_bytes,
                StrideInBytes: size_of::<Vertex>() as u32,
            }]),
        );
        list.IASetIndexBuffer(Some(&D3D12_INDEX_BUFFER_VIEW {
            BufferLocation: self.indices.GetGPUVirtualAddress(),
            SizeInBytes: self.count * 4,
            Format: DXGI_FORMAT_R32_UINT,
        }));
    }

    unsafe fn draw(&self, list: &ID3D12GraphicsCommandList) {
        self.bind(list);
        list.DrawIndexedInstanced(self.count, 1, 0, 0, 0);
    }
}

fn ground_vertex(p: Vec2, spacing: f32, height: impl Fn(Vec2) -> f32) -> Vertex {
    let dx = Vec2::X * spacing;
    let dz = Vec2::Y * spacing;
    let n = Vec3::new(
        height(p - dx) - height(p + dx),
        2.0 * spacing,
        height(p - dz) - height(p + dz),
    );
    Vertex {
        position: Vec3::new(p.x, height(p), p.y).to_array(),
        normal: n.normalize().to_array(),
    }
}

// Water that reaches the edge of a map continues this far into its surroundings.
const WATER_MARGIN: f32 = 2_000.0;
// Spacing of the water mesh, which larger maps than the preset keep.
const WATER_CELL: f32 = 5_000.0 / 192.0;
// The mesh keeps ground this far above the water around its shores.
const WATER_DRY_MARGIN: f32 = 25.0;

// Whether water reaches the boundary of the map.
fn water_spills(map: &TerrainMap, water_level: f32) -> bool {
    (0..4 * map.cells).any(|i| {
        let (x, z) = Surroundings::edge_sample(map, i);
        map.height(x, z) < water_level
    })
}

fn on_edge(map: &TerrainMap, rect: DirtyRect) -> bool {
    rect.min.min_element() == 0 || rect.max.max_element() == map.samples()
}

// Whether `changes` can move any part of the water mesh. It only depends on the
// ground near its cells, and on the edge of the map if the water goes past it.
fn water_changed(map: &TerrainMap, water_level: f32, spills: bool, changes: &Changes) -> bool {
    let near = water_level + WATER_DRY_MARGIN;
    // Samples within two cells of the mesh of a changed one.
    let reach = (2.0 * WATER_CELL / map.step_m).ceil() as u32 + 1;
    changes.iter().any(|change| {
        let rect = change.rect;
        let min = rect.min.saturating_sub(UVec2::splat(reach));
        let max = (rect.max + reach).min(UVec2::splat(map.samples()));
        change.low <= near
            || (spills && on_edge(map, rect))
            || (min.y..max.y).any(|z| (min.x..max.x).any(|x| map.height(x, z) <= near))
    })
}

// The water mesh stores signed bed depth in the first auxiliary vertex channel.
fn lake_mesh(map: &TerrainMap, around: &Surroundings, water_level: f32) -> Mesh {
    let side = map.side_m();
    let spills = water_spills(map, water_level);
    let span = side + if spills { 2.0 * WATER_MARGIN } else { 0.0 };
    let cells = ((span / WATER_CELL).round() as u32).max(192);
    let step = span / cells as f32;
    let position = |x: u32, z: u32| Vec2::new(x as f32, z as f32) * step - span * 0.5;
    let inside = |p: Vec2| p.abs().max_element() <= side * 0.5;
    let mut lake = Mesh {
        vertices: (0..(cells + 1) * (cells + 1))
            .into_par_iter()
            .map(|i| {
                let p = position(i % (cells + 1), i / (cells + 1));
                let ground = if inside(p) {
                    map.height_at(p)
                } else {
                    around.height(p)
                };
                Vertex {
                    position: Vec3::new(p.x, water_level, p.y).to_array(),
                    normal: (Vec3::X * (water_level - ground)).to_array(),
                }
            })
            .collect(),
        indices: Vec::new(),
    };
    // A narrow channel can run between the corners of a cell.
    let wet_inside = |x: u32, z: u32| {
        let (lo, hi) = (position(x, z), position(x + 1, z + 1));
        let sample = |v: f32| (v + side * 0.5) / map.step_m;
        let columns = sample(lo.x).ceil() as u32..=sample(hi.x) as u32;
        inside(lo)
            && inside(hi)
            && (sample(lo.y).ceil() as u32..=sample(hi.y) as u32).any(|j| {
                columns
                    .clone()
                    .any(|i| map.height(i.min(map.cells), j.min(map.cells)) < water_level)
            })
    };
    for z in 1..=cells {
        for x in 1..=cells {
            let i = z * (cells + 1) + x;
            let a = i - cells - 2;
            let b = i - cells - 1;
            // Allow dry margin for the active terrain LOD to define the shoreline.
            if [a, b, i - 1, i]
                .iter()
                .any(|&j| lake.vertices[j as usize].normal[0] > -WATER_DRY_MARGIN)
                || wet_inside(x - 1, z - 1)
            {
                lake.quad(a, i - 1, i, b);
            }
        }
    }
    lake
}

// The lakes above the water level and the rivers, over the samples that carry
// water. Each vertex stores the depth of the bed, 1 for a lake or 2 to 3 for a
// river and its foam.
fn inland_mesh(map: &TerrainMap, water: &Water) -> Mesh {
    let n = map.samples() as usize;
    let z = &map.heights;
    let wet = |i: usize| water.level[i] > z[i].max(map.water_level) + 0.02;
    let cells: Vec<usize> = (0..n - 1)
        .into_par_iter()
        .flat_map_iter(|row| {
            (row * n..row * n + n - 1)
                .filter(move |&i| [i, i + 1, i + n, i + n + 1].into_iter().any(wet))
        })
        .collect();
    // A dry corner takes the level of the water beside it, which its bank hides,
    // and stays under the ground where the bank is lower.
    let vertex = |i: usize| {
        let (x, row) = (i % n, i / n);
        let source = if wet(i) {
            Some(i)
        } else {
            (row.saturating_sub(1)..=(row + 1).min(n - 1))
                .flat_map(|j| (x.saturating_sub(1)..=(x + 1).min(n - 1)).map(move |x| j * n + x))
                .filter(|&j| wet(j))
                .max_by(|&a, &b| water.level[a].total_cmp(&water.level[b]))
        };
        let (mut y, mut kind) = source.map_or((DRY, 0), |j| (water.level[j], water.kind[j]));
        if !wet(i) {
            y = y.min(z[i] - 0.3);
        }
        kind = kind.max(LAKE);
        let body = if kind == LAKE {
            1.0
        } else {
            2.0 + f32::from(kind - LAKE - 1) / 253.0
        };
        let p = map.position(x as u32, row as u32);
        Vertex {
            position: [p.x, y, p.y],
            normal: [y - z[i], body, 0.0],
        }
    };
    let mut mesh = Mesh::default();
    let mut ids = vec![u32::MAX; z.len()];
    let mut samples = Vec::new();
    for i in cells {
        let [a, b, c, d] = [i, i + n, i + n + 1, i + 1].map(|i| {
            if ids[i] == u32::MAX {
                ids[i] = samples.len() as u32;
                samples.push(i);
            }
            ids[i]
        });
        mesh.quad(a, b, c, d);
    }
    mesh.vertices = samples.into_par_iter().map(vertex).collect();
    mesh
}

// Rings around the map, from just inside its edge to the horizon. The second
// ring lies on the edge itself.
fn outer_ranges(map: &TerrainMap, around: &Surroundings) -> Mesh {
    const SIDE: u32 = 128;
    const RINGS: u32 = 74;
    // Unless the preset's formula still matches, the two rings at the edge follow
    // every sample of it, so that nothing shows between them and the terrain.
    let ring_side = |ring: u32| {
        if ring < 2 && !around.pristine() {
            map.cells
        } else {
            SIDE
        }
    };
    let mut radius = map.side_m() * 0.5 - 30.0;
    let mut radii = Vec::new();
    for ring in 0..RINGS {
        radii.push(radius);
        radius += 30.0 + ring as f32 * 4.1;
    }
    let vertices = (0..RINGS)
        .into_par_iter()
        .flat_map_iter(|ring| (0..4 * ring_side(ring)).map(move |i| (ring, i)))
        .map(|(ring, i)| {
            let n = ring_side(ring);
            let t = 2.0 * (i % n) as f32 / n as f32 - 1.0;
            let edge = match i / n {
                0 => Vec2::new(t, -1.0),
                1 => Vec2::new(1.0, t),
                2 => Vec2::new(-t, 1.0),
                _ => Vec2::new(-1.0, -t),
            };
            let height = |p| around.height(p);
            if ring == 1 && !around.pristine() {
                let (x, z) = Surroundings::edge_sample(map, i);
                let mut vertex = ground_vertex(map.position(x, z), 18.0, height);
                vertex.position[1] = map.height(x, z);
                return vertex;
            }
            let mut vertex = ground_vertex(edge * radii[ring as usize], 18.0, height);
            if ring == 0 {
                vertex.position[1] -= 55.0;
            }
            vertex
        })
        .collect();
    let mut mesh = Mesh {
        vertices,
        indices: Vec::new(),
    };
    let mut inner = 0;
    for ring in 1..RINGS {
        let (m, n) = (ring_side(ring - 1), ring_side(ring));
        let outer = inner + 4 * m;
        for side in 0..4 {
            let below = |i| inner + (side * m + i) % (4 * m);
            let above = |j| outer + (side * n + j) % (4 * n);
            if m == n {
                for i in 0..n {
                    mesh.quad(below(i), below(i + 1), above(i + 1), above(i));
                }
                continue;
            }
            // Zip two rings with different vertex counts, advancing whichever
            // comes first along the side.
            let (mut i, mut j) = (0, 0);
            while i < m || j < n {
                if j == n || (i < m && (i + 1) * n <= (j + 1) * m) {
                    mesh.indices.extend([below(i), below(i + 1), above(j)]);
                    i += 1;
                } else {
                    mesh.indices.extend([below(i), above(j + 1), above(j)]);
                    j += 1;
                }
            }
        }
        inner = outer;
    }
    mesh
}

// A shared mesh with overlapping, ragged whorls. The normal length tags bark.
fn pine_mesh() -> Mesh {
    let mut mesh = Mesh::default();
    for i in 0..7 {
        let angle = TAU * i as f32 / 7.0;
        let (s, c) = angle.sin_cos();
        let n = Vec3::new(c, 0.0, s);
        mesh.vertex(n * 0.021, n * 2.0);
        mesh.vertex(n * 0.009 + Vec3::Y * 0.73, n * 2.0);
        let next = (i + 1) % 7 * 2;
        mesh.quad(i * 2, i * 2 + 1, next + 1, next);
    }
    for tier in 0..8 {
        let t = tier as f32 / 8.0;
        let y = 0.12 + 0.78 * t;
        let radius = 0.19 * (1.0 - 0.86 * t);
        let crown = mesh.vertex(Vec3::Y * (y + (0.33 - 0.16 * t)).min(1.0), Vec3::Y);
        let start = crown + 1;
        for i in 0..26 {
            let a = TAU * i as f32 / 26.0 + tier as f32 * 1.71;
            let (s, c) = a.sin_cos();
            let tip = i % 2 == 0;
            let uneven = (a * 7.0 + t * 13.0).sin();
            let r = radius * if tip { 0.88 + 0.14 * uneven } else { 0.55 };
            let h = y + if tip {
                0.018 * uneven
            } else {
                0.065 * (1.0 - t)
            };
            mesh.vertex(
                Vec3::new(c * r, h, s * r),
                Vec3::new(c, if tip { 0.38 } else { 0.72 }, s).normalize(),
            );
            mesh.indices
                .extend([crown, start + i, start + (i + 1) % 26]);
        }
        // Distinct sprays break up the cone silhouette on nearby trees. Each
        // bough has a raised spine and two drooping fans of needles.
        for branch in 0..9 {
            let angle = branch as f32 * TAU / 9.0 + 2.18 * tier as f32;
            let (s, c) = angle.sin_cos();
            let out = Vec3::new(c, 0.0, s);
            let side = Vec3::new(-s, 0.0, c);
            let reach = radius * (1.0 + 0.22 * (3.7 * angle).sin());
            let root = Vec3::Y * (y + 0.10 * (1.0 - t));
            let keel = root + out * reach * 0.57;
            let end = root + out * reach - Vec3::Y * reach * 0.51;
            let wing = keel - Vec3::Y * reach * 0.35;
            let a = mesh.vertex(root, (out + Vec3::Y).normalize());
            let b = mesh.vertex(wing - side * reach * 0.27, (out - side * 0.8).normalize());
            let mid = mesh.vertex(keel, (out + Vec3::Y).normalize());
            let tip = mesh.vertex(end, out);
            let d = mesh.vertex(wing + side * reach * 0.27, (out + side * 0.8).normalize());
            mesh.indices
                .extend([a, b, mid, mid, b, tip, a, mid, d, mid, tip, d]);
        }
    }
    mesh
}

// A camera-facing silhouette. Its stepped outline retains individual boughs
// until the whole tree is only a few pixels wide.
fn pine_billboard() -> Mesh {
    let mut mesh = Mesh::default();
    for (row, (y, r)) in [
        (0.0, 0.014),
        (0.14, 0.014),
        (0.14, 0.183),
        (0.33, 0.10),
        (0.32, 0.16),
        (0.50, 0.077),
        (0.49, 0.13),
        (0.68, 0.05),
        (0.67, 0.092),
        (0.82, 0.028),
        (0.81, 0.057),
        (1.0, 0.0),
    ]
    .into_iter()
    .enumerate()
    {
        for side in [-1.0, 0.0, 1.0] {
            let n = Vec3::new(side * 0.75, 0.48, 0.7).normalize();
            mesh.vertex(
                Vec3::new(side * r, y, 0.0),
                if row < 2 { n * 2.0 } else { n },
            );
        }
        if row > 0 {
            let i = row as u32 * 3;
            mesh.quad(i - 3, i, i + 1, i - 2);
            mesh.quad(i - 2, i + 1, i + 2, i - 1);
        }
    }
    mesh
}

#[repr(C)]
struct Stand {
    center: [f32; 3],
    first: u32,
    extent: [f32; 3],
    count: u32,
}

fn hash(mut h: u32) -> u32 {
    h = (h ^ (h >> 16)).wrapping_mul(0x7feb352d);
    h = (h ^ (h >> 15)).wrapping_mul(0x846ca68b);
    h ^ (h >> 16)
}

// Trees and stands on square tiles of about 125 m, each sown on a grid.
const TILE_CELLS: u32 = 16;

// Tiles per side of the forest and their size.
fn forest_grid(map: &TerrainMap) -> (u32, f32) {
    let side = map.side_m();
    // More tiles could give the anchoring pass too many trees for one dispatch.
    let tiles = ((side / 125.0).round() as u32).clamp(1, 127);
    (tiles, side / tiles as f32)
}

/// The trees of one tile and the elevations that they span.
struct Tile {
    trees: Vec<[f32; 4]>,
    lo: f32,
    hi: f32,
}

/// The tile that holds the coordinate `v` of the map plane.
fn tile_of(map: &TerrainMap, v: f32) -> u32 {
    let (tiles, tile_size) = forest_grid(map);
    (((v + map.side_m() * 0.5) / tile_size).max(0.0) as u32).min(tiles - 1)
}

/// The trees placed by hand and the erased discs, sorted by the tiles that they
/// touch. Both are empty for a map with none.
#[derive(Default)]
struct TileTrees {
    placed: Vec<Vec<PlacedTree>>,
    erased: Vec<Vec<ErasedDisc>>,
}

impl TileTrees {
    fn new(map: &TerrainMap) -> Self {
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

fn scatter_tile(
    map: &TerrainMap,
    water_level: f32,
    clearing: Option<Vec2>,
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
    for z in 0..TILE_CELLS {
        for x in 0..TILE_CELLS {
            let seed = hash((tz * TILE_CELLS + z) * (tiles * TILE_CELLS) + tx * TILE_CELLS + x);
            let rand = |salt| (hash(seed ^ salt) >> 8) as f32 / 16_777_216.0;
            let p =
                origin + (Vec2::new(x as f32, z as f32) + Vec2::new(rand(3), rand(5))) * spacing;
            if erased.iter().any(|disc| disc.covers(p)) {
                continue;
            }
            let y = map.height_at(p);
            let dx = map.height_at(p + Vec2::X * 4.0) - y;
            let dz = map.height_at(p + Vec2::Y * 4.0) - y;
            let slope = dx.hypot(dz) * 0.25;
            let mut density = alpine::forest_density(p, y, slope, water_level, clearing);
            // Keeps the crowns clear of the water and of its gravel banks.
            if let Some(water) = water {
                density *= (1.0 - 2.5 * water.cover_at(map, p, 8.0)).max(0.0);
            }
            if rand(7) >= density {
                continue;
            }
            let h = (11.0 + 15.0 * rand(11)) * (0.58 + 0.42 * density);
            trees.push([p.x, y - 0.8, p.y, h]);
            lo = lo.min(y - 1.0);
            hi = hi.max(y + h);
        }
    }
    // The placed trees come last, and stand on the ground as it is now.
    for tree in placed {
        let y = map.height_at(tree.position);
        trees.push([tree.position.x, y - 0.8, tree.position.y, tree.height]);
        lo = lo.min(y - 1.0);
        hi = hi.max(y + tree.height);
    }
    Tile { trees, lo, hi }
}

/// The tiles that a rectangle of the map plane touches.
fn tiles_under(map: &TerrainMap, lo: Vec2, hi: Vec2) -> impl Iterator<Item = u32> {
    let (tiles, _) = forest_grid(map);
    let (x, z) = (
        tile_of(map, lo.x)..=tile_of(map, hi.x),
        tile_of(map, lo.y)..=tile_of(map, hi.y),
    );
    z.flat_map(move |z| x.clone().map(move |x| z * tiles + x))
}

// One stand for each tile with trees, which follow each other in the instance
// buffer.
fn stands_of(map: &TerrainMap, forest: &[Tile]) -> Vec<Stand> {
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
unsafe fn stand_buffers(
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

#[derive(PartialEq)]
struct ForestView {
    camera: [f32; 16],
    lights: [[f32; 16]; SHADOW_CASCADES],
    eye: [f32; 4],
}

// View order and stream layout match forest_cull.hlsl.
const CAMERA_VIEW: usize = 0;
const REFLECTION_VIEW: usize = 1;
const FIRST_SHADOW_VIEW: usize = 2;
/// Beyond this many trees, the farthest shadow cascade leaves them out.
const MAX_FAR_SHADOW_TREES: u32 = 400_000;
const FOREST_VIEW_COUNT: usize = FIRST_SHADOW_VIEW + SHADOW_CASCADES;
const LODS_PER_VIEW: usize = 2;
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
        let clearing = terrain.clearing();
        let (tiles, _) = forest_grid(map);
        let by_hand = TileTrees::new(map);
        let forest: Vec<Tile> = (0..tiles * tiles)
            .into_par_iter()
            .map(|tile| scatter_tile(map, water_level, clearing, water, &by_hand, tile))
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
        let clearing = terrain.clearing();
        let by_hand = TileTrees::new(map);
        let touched: Vec<u32> = touched.into_iter().collect();
        let scattered: Vec<(usize, Tile)> = touched
            .into_par_iter()
            .map(|i| {
                (
                    i as usize,
                    scatter_tile(map, water_level, clearing, water, &by_hand, i),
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

pub(super) struct AlpineScene {
    pipes: AlpinePipelines,
    pine: GpuMesh,
    billboard: GpuMesh,
    scenery: Scenery,
    last_view: Option<ForestView>,
}

impl AlpineScene {
    pub(super) fn sky_reflection(&self) -> &ID3D12PipelineState {
        &self.pipes.sky_reflection
    }
    pub(super) fn cloud_shadow(&self) -> &ID3D12PipelineState {
        &self.pipes.cloud_shadow
    }
    pub(super) unsafe fn new(
        device: &ID3D12Device,
        list: &ID3D12GraphicsCommandList,
        staging: &mut Vec<ID3D12Resource>,
        terrain: &Terrain,
        around: &Surroundings,
        pipes: AlpinePipelines,
    ) -> Result<Self> {
        Ok(Self {
            scenery: Scenery::new(device, list, staging, terrain, around, None)?,
            pine: GpuMesh::upload(pine_mesh(), device, list, staging)?,
            billboard: GpuMesh::upload(pine_billboard(), device, list, staging)?,
            pipes,
            last_view: None,
        })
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
        let params = [
            self.scenery.stand_count,
            self.pine.count,
            self.billboard.count,
        ];
        list.SetComputeRoot32BitConstants(4, 3, params.as_ptr().cast(), 0);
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
        for (lod, mesh) in [&self.pine, &self.billboard].into_iter().enumerate() {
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

    pub(super) unsafe fn surfaces(&self, list: &ID3D12GraphicsCommandList, pass: SurfacePass) {
        list.SetGraphicsRoot32BitConstant(1, 0, 0);
        list.SetPipelineState(self.pipes.land.get(pass));
        self.scenery.ranges.draw(list);
        for water in [&self.scenery.lake, &self.scenery.inland]
            .into_iter()
            .flatten()
        {
            list.SetPipelineState(self.pipes.lake.get(pass));
            water.draw(list);
        }
        list.SetPipelineState(self.pipes.pine.get(pass));
        self.draw_trees(list, CAMERA_VIEW, Projection::Camera);
    }

    pub(super) unsafe fn shadows(&self, list: &ID3D12GraphicsCommandList, cascade: usize) {
        list.SetGraphicsRoot32BitConstant(1, Projection::Shadow as u32, 0);
        list.SetPipelineState(&self.pipes.range_shadow);
        self.scenery.ranges.draw(list);
        // On a very large map the trees of the farthest cascade cost about half
        // of the frame and change almost nothing on screen.
        if cascade + 1 == SHADOW_CASCADES && self.scenery.tree_count > MAX_FAR_SHADOW_TREES {
            return;
        }
        list.SetPipelineState(&self.pipes.pine_shadow);
        self.draw_trees(list, FIRST_SHADOW_VIEW + cascade, Projection::Shadow);
    }

    pub(super) unsafe fn reflection(&self, list: &ID3D12GraphicsCommandList, terrain: &Terrain) {
        terrain.draw(list, &self.pipes.terrain_reflection, Projection::Reflection);
        list.SetPipelineState(&self.pipes.land_reflection);
        self.scenery.ranges.draw(list);
        list.SetPipelineState(&self.pipes.pine_reflection);
        self.draw_trees(list, REFLECTION_VIEW, Projection::Reflection);
    }
}
