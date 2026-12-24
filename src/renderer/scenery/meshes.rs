//! The meshes of the scenery: the lake, the inland water, the ranges around
//! the map and the trees.

use crate::{
    gpu::upload_to_gpu,
    scene::Vertex,
    terrain::{
        map::{DirtyRect, TerrainMap},
        surroundings::Surroundings,
        vista::VistaKind,
        water::{Water, DRY, LAKE},
        Changes,
    },
    trees::map_mesh::{MapMesh, MapVertex},
};
use glam::{UVec2, Vec2, Vec3};
use rayon::prelude::*;
use std::f32::consts::SQRT_2;
use windows::{
    core::Result,
    Win32::Graphics::{Direct3D12::*, Dxgi::Common::DXGI_FORMAT_R32_UINT},
};

#[derive(Default)]
pub(super) struct Mesh {
    vertices: Vec<Vertex>,
    pub(super) indices: Vec<u32>,
}

impl Mesh {
    /// Boxes around the triangles, one per cell of a grid of `BOUND_CELLS` over
    /// the mesh, in which a triangle belongs to the cell of its middle.
    fn bounds(&self) -> Vec<(Vec3, Vec3)> {
        const BOUND_CELLS: usize = 16;
        let corner = |i: u32| Vec3::from_array(self.vertices[i as usize].position);
        let all = self.indices.iter().fold(
            (Vec3::splat(f32::MAX), Vec3::splat(f32::MIN)),
            |(lo, hi), &i| (lo.min(corner(i)), hi.max(corner(i))),
        );
        let size = (all.1 - all.0).max(Vec3::splat(1e-3));
        let mut cells =
            vec![(Vec3::splat(f32::MAX), Vec3::splat(f32::MIN)); BOUND_CELLS * BOUND_CELLS];
        for triangle in self.indices.as_chunks::<3>().0 {
            let points = [
                corner(triangle[0]),
                corner(triangle[1]),
                corner(triangle[2]),
            ];
            let lo = points[0].min(points[1]).min(points[2]);
            let hi = points[0].max(points[1]).max(points[2]);
            let middle = (points[0] + points[1] + points[2]) / 3.0 - all.0;
            let cell = |axis: f32, extent: f32| {
                ((axis / extent * BOUND_CELLS as f32) as usize).min(BOUND_CELLS - 1)
            };
            let cell = &mut cells[cell(middle.z, size.z) * BOUND_CELLS + cell(middle.x, size.x)];
            *cell = (cell.0.min(lo), cell.1.max(hi));
        }
        cells.retain(|cell| cell.0.x <= cell.1.x);
        cells
    }

    fn quad(&mut self, a: u32, b: u32, c: u32, d: u32) {
        self.indices.extend([a, b, c, a, c, d]);
    }
}

pub(super) struct GpuMesh {
    pub(super) vertices: ID3D12Resource,
    pub(super) indices: ID3D12Resource,
    vertex_bytes: u32,
    stride: u32,
    pub(super) count: u32,
    /// Boxes that hold all the triangles, one per cell of a grid over the mesh.
    pub(super) bounds: Vec<(Vec3, Vec3)>,
}

impl GpuMesh {
    pub(super) unsafe fn upload(
        mesh: Mesh,
        device: &ID3D12Device,
        list: &ID3D12GraphicsCommandList,
        staging: &mut Vec<ID3D12Resource>,
    ) -> Result<Self> {
        let bounds = mesh.bounds();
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
            stride: size_of::<Vertex>() as u32,
            count: mesh.indices.len() as u32,
            bounds,
        })
    }

    /// A tree of the forest, whose vertices carry a picture's coordinates.
    pub(super) unsafe fn upload_tree(
        mesh: &MapMesh,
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
            stride: size_of::<MapVertex>() as u32,
            count: mesh.indices.len() as u32,
            bounds: Vec::new(),
        })
    }

    pub(super) unsafe fn bind(&self, list: &ID3D12GraphicsCommandList) {
        list.IASetVertexBuffers(
            0,
            Some(&[D3D12_VERTEX_BUFFER_VIEW {
                BufferLocation: self.vertices.GetGPUVirtualAddress(),
                SizeInBytes: self.vertex_bytes,
                StrideInBytes: self.stride,
            }]),
        );
        list.IASetIndexBuffer(Some(&D3D12_INDEX_BUFFER_VIEW {
            BufferLocation: self.indices.GetGPUVirtualAddress(),
            SizeInBytes: self.count * 4,
            Format: DXGI_FORMAT_R32_UINT,
        }));
    }

    pub(super) unsafe fn draw(&self, list: &ID3D12GraphicsCommandList) {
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

// Whether water reaches the boundary of the map, or is all there is beyond it.
pub(super) fn water_spills(map: &TerrainMap, water_level: f32) -> bool {
    map.vista.kind == VistaKind::Water
        || (0..4 * map.cells).any(|i| {
            let (x, z) = Surroundings::edge_sample(map, i);
            map.height(x, z) < water_level
        })
}

// The sea around a map reaches this far from its edge, in metres.
const OPEN_WATER_REACH: f32 = 150_000.0;
// Each ring of the open water is this much wider than the one before it, and
// the first is this wide, in metres.
const OPEN_WATER_GROWTH: f32 = 1.25;
const OPEN_WATER_FIRST_M: f32 = 60.0;
// Past this distance from the edge of the map, the rings have few vertices.
const COARSE_WATER_FROM_M: f32 = 4_000.0;
// Under this much water the bed is out of sight, even in the clearest water the
// settings allow: the light that it sends back is below one thousandth.
const SEA_FLOOR_HIDDEN_M: f32 = 1_200.0;

pub(super) fn on_edge(map: &TerrainMap, rect: DirtyRect) -> bool {
    rect.min.min_element() == 0 || rect.max.max_element() == map.samples()
}

// Whether `changes` can move any part of the water mesh. It only depends on the
// ground near its cells, and on the edge of the map if the water goes past it.
pub(super) fn water_changed(
    map: &TerrainMap,
    water_level: f32,
    spills: bool,
    changes: &Changes,
) -> bool {
    let near = water_level + WATER_DRY_MARGIN;
    // Samples within two cells of the mesh of a changed one.
    let reach = (2.0 * WATER_CELL / map.step_m).ceil() as u32 + 1;
    // The samples of a dense map tell the same a few metres apart.
    let stride = (4.0 / map.step_m).max(1.0) as usize;
    changes.iter().any(|change| {
        let rect = change.rect;
        let min = rect.min.saturating_sub(UVec2::splat(reach));
        let max = (rect.max + reach).min(UVec2::splat(map.samples()));
        change.low <= near
            || (spills && on_edge(map, rect))
            || (min.y..max.y).step_by(stride).any(|z| {
                (min.x..max.x)
                    .step_by(stride)
                    .any(|x| map.height(x, z) <= near)
            })
    })
}

// The water mesh stores signed bed depth in the first auxiliary vertex channel.
pub(super) fn lake_mesh(map: &TerrainMap, around: &Surroundings, water_level: f32) -> Mesh {
    let side = map.side_m();
    let spills = water_spills(map, water_level);
    // A sea around the map is not a grid: rings that widen to the horizon
    // follow the one that holds the map.
    let open = map.vista.kind == VistaKind::Water;
    let span = side
        + if spills && !open {
            2.0 * WATER_MARGIN
        } else {
            0.0
        };
    let cells = ((span / WATER_CELL).round() as u32).max(192);
    let step = span / cells as f32;
    let lines = cells + 1;
    let position = |x: u32, z: u32| Vec2::new(x as f32, z as f32) * step - span * 0.5;
    let inside = |p: Vec2| p.abs().max_element() <= side * 0.5;
    let mut lake = Mesh {
        vertices: (0..lines * lines)
            .into_par_iter()
            .map(|i| {
                let p = position(i % lines, i / lines);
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
    for z in 1..lines {
        for x in 1..lines {
            let i = z * lines + x;
            let a = i - lines - 1;
            let b = i - lines;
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
    if open {
        add_open_water(&mut lake, around, water_level, side, cells);
    }
    lake
}

// Rings of water around the grid that holds the map, from the vertices on the
// edge of the grid out to the horizon, each wider than the one before.
fn add_open_water(lake: &mut Mesh, around: &Surroundings, water_level: f32, side: f32, cells: u32) {
    let lines = cells + 1;
    // The vertex of the grid at each place along its edge, in the order of the
    // rings: south, east, north, then west.
    let edge_vertex = |k: u32| {
        let (side, i) = (k / cells, k % cells);
        match side {
            0 => i,
            1 => i * lines + cells,
            2 => cells * lines + cells - i,
            _ => (cells - i) * lines,
        }
    };
    let half = side * 0.5;
    let mut radius = half;
    let mut width = OPEN_WATER_FIRST_M;
    let mut inner: Option<(u32, u32)> = None;
    while radius < half + OPEN_WATER_REACH {
        radius += width;
        width *= OPEN_WATER_GROWTH;
        // Far from the map the water is a plane that nothing shows through, and
        // its waves come from the pixels: a few vertices are enough.
        let sides = if radius - half < COARSE_WATER_FROM_M {
            128
        } else {
            16
        };
        let start = lake.vertices.len() as u32;
        for k in 0..4 * sides {
            let (s, i) = (k / sides, k % sides);
            let t = 2.0 * i as f32 / sides as f32 - 1.0;
            let edge = match s {
                0 => Vec2::new(t, -1.0),
                1 => Vec2::new(1.0, t),
                2 => Vec2::new(-t, 1.0),
                _ => Vec2::new(-1.0, -t),
            };
            let p = edge * radius;
            lake.vertices.push(Vertex {
                position: Vec3::new(p.x, water_level, p.y).to_array(),
                normal: (Vec3::X * (water_level - around.height(p))).to_array(),
            });
        }
        match inner {
            None => stitch_rings(lake, cells, sides, edge_vertex, |k| start + k),
            Some((previous, count)) => {
                stitch_rings(lake, count, sides, |k| previous + k, |k| start + k)
            }
        }
        inner = Some((start, sides));
    }
}

// The lakes above the water level and the rivers, over the samples of the water that
// carry some. Each vertex stores the depth of the bed, 1 for a lake or 2 to 3 for a
// river and its foam.
pub(super) fn inland_mesh(map: &TerrainMap, water: &Water) -> Mesh {
    let n = water.samples;
    let sample = |i: usize| [i % n, i / n].map(|v| v as u32 * water.factor);
    let ground = |i: usize| {
        let [x, z] = sample(i);
        map.height(x, z)
    };
    // No cell that a road touches has a wet corner, or its water would lie on the deck.
    let roads = &map.roads.shape().cover;
    let on_road = |i: usize| {
        let [x, z] = sample(i);
        roads.is_near(
            map.position(x, z),
            SQRT_2 * map.step_m * water.factor as f32,
        )
    };
    let wet = |i: usize| water.level[i] > ground(i).max(map.water_level) + 0.02 && !on_road(i);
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
            y = y.min(ground(i) - 0.3);
        }
        kind = kind.max(LAKE);
        let body = if kind == LAKE {
            1.0
        } else {
            2.0 + f32::from(kind - LAKE - 1) / 253.0
        };
        let [x, z] = sample(i);
        let p = map.position(x, z);
        Vertex {
            position: [p.x, y, p.y],
            normal: [y - ground(i), body, 0.0],
        }
    };
    let mut mesh = Mesh::default();
    let mut ids = vec![u32::MAX; n * n];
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
pub(super) fn outer_ranges(map: &TerrainMap, around: &Surroundings) -> Mesh {
    const SIDE: u32 = 128;
    // The first rings grow by a few metres each, then by a share of their
    // width, out to where the haze has hidden everything.
    const FINE_RINGS: u32 = 74;
    const REACH_M: f32 = 140_000.0;
    const GROWTH: f32 = 1.06;
    // The two rings at the edge follow every sample of it, so that nothing shows
    // between them and the terrain.
    let ring_side = |ring: u32| if ring < 2 { map.cells } else { SIDE };
    let mut radius = map.side_m() * 0.5 - 30.0;
    let mut radii = Vec::new();
    let mut step = 0.0;
    for ring in 0.. {
        radii.push(radius);
        step = if ring < FINE_RINGS {
            30.0 + ring as f32 * 4.1
        } else {
            step * GROWTH
        };
        radius += step;
        if ring >= FINE_RINGS && radius > map.side_m() * 0.5 + REACH_M {
            break;
        }
        // The floor of a sea that is deep enough shows nothing: stop there.
        if map.vista.kind == VistaKind::Water && ring >= 2 {
            let shallowest = (0..64)
                .map(|i| {
                    let t = 2.0 * (i % 16) as f32 / 16.0 - 1.0;
                    let edge = match i / 16 {
                        0 => Vec2::new(t, -1.0),
                        1 => Vec2::new(1.0, t),
                        2 => Vec2::new(-t, 1.0),
                        _ => Vec2::new(-1.0, -t),
                    };
                    around.height(edge * radius)
                })
                .fold(f32::MIN, f32::max);
            if map.water_level - shallowest >= SEA_FLOOR_HIDDEN_M {
                radii.push(radius);
                break;
            }
        }
    }
    let rings = radii.len() as u32;
    let vertices = (0..rings)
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
            if ring == 1 {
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
    for ring in 1..rings {
        let (m, n) = (ring_side(ring - 1), ring_side(ring));
        let outer = inner + 4 * m;
        stitch_rings(&mut mesh, m, n, |k| inner + k, |k| outer + k);
        inner = outer;
    }
    mesh
}

// Joins two rings of vertices around the map, `m` and `n` per side, given the
// vertex of each position along them, with triangles that zip them together.
fn stitch_rings(
    mesh: &mut Mesh,
    m: u32,
    n: u32,
    inner: impl Fn(u32) -> u32,
    outer: impl Fn(u32) -> u32,
) {
    for side in 0..4 {
        let below = |i| inner((side * m + i) % (4 * m));
        let above = |j| outer((side * n + j) % (4 * n));
        if m == n {
            for i in 0..n {
                mesh.quad(below(i), below(i + 1), above(i + 1), above(i));
            }
            continue;
        }
        // Advance whichever ring comes first along the side.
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
}
