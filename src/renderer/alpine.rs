use crate::{
    gpu::{buffer_with_flags, transition, upload_to_gpu, upload_to_gpu_with_flags},
    pipeline::{AlpinePipelines, SurfacePass, INDEXED_INSTANCE_STRIDE},
    scene::{Frame, Vertex, SHADOW_CASCADES},
    terrain::{
        alpine::{self, Surroundings},
        map::TerrainMap,
        Projection, Terrain,
    },
};
use glam::{Vec2, Vec3};
use rayon::prelude::*;
use std::f32::consts::TAU;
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

// The water mesh stores signed bed depth in the first auxiliary vertex channel.
fn lake_mesh(map: &TerrainMap, around: &Surroundings, water_level: f32) -> Mesh {
    let side = map.side_m();
    let spills = (0..4 * map.cells).any(|i| {
        let (x, z) = Surroundings::edge_sample(map, i);
        map.height(x, z) < water_level
    });
    let span = side + if spills { 2.0 * WATER_MARGIN } else { 0.0 };
    let cells = ((span / (5_000.0 / 192.0)).round() as u32).max(192);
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
                .any(|&j| lake.vertices[j as usize].normal[0] > -25.0)
                || wet_inside(x - 1, z - 1)
            {
                lake.quad(a, i - 1, i, b);
            }
        }
    }
    lake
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

// Trees and stands on square tiles of about 125 m.
fn scatter(map: &TerrainMap, water_level: f32) -> (Vec<[f32; 4]>, Vec<Stand>) {
    const CELLS: u32 = 16;
    let side = map.side_m();
    // More tiles could give the anchoring pass too many trees for one dispatch.
    let tiles = ((side / 125.0).round() as u32).clamp(1, 127);
    let tile_size = side / tiles as f32;
    let spacing = tile_size / CELLS as f32;
    let clearing = alpine::clearing(map);
    let scattered: Vec<_> = (0..tiles * tiles)
        .into_par_iter()
        .map(|tile| {
            let (tx, tz) = (tile % tiles, tile / tiles);
            let origin = Vec2::new(tx as f32, tz as f32) * tile_size - side * 0.5;
            let (mut lo, mut hi) = (f32::MAX, f32::MIN);
            let mut trees = Vec::new();
            for z in 0..CELLS {
                for x in 0..CELLS {
                    let seed = hash((tz * CELLS + z) * (tiles * CELLS) + tx * CELLS + x);
                    let rand = |salt| (hash(seed ^ salt) >> 8) as f32 / 16_777_216.0;
                    let p = origin
                        + (Vec2::new(x as f32, z as f32) + Vec2::new(rand(3), rand(5))) * spacing;
                    let y = map.height_at(p);
                    let dx = map.height_at(p + Vec2::X * 4.0) - y;
                    let dz = map.height_at(p + Vec2::Y * 4.0) - y;
                    let slope = dx.hypot(dz) * 0.25;
                    let density = alpine::forest_density(p, y, slope, water_level, clearing);
                    if rand(7) >= density {
                        continue;
                    }
                    let h = (11.0 + 15.0 * rand(11)) * (0.58 + 0.42 * density);
                    trees.push([p.x, y - 0.8, p.y, h]);
                    lo = lo.min(y - 1.0);
                    hi = hi.max(y + h);
                }
            }
            (trees, origin + tile_size * 0.5, lo, hi)
        })
        .collect();
    let mut trees = Vec::new();
    let mut stands = Vec::new();
    for (tile_trees, mid, lo, hi) in scattered {
        if tile_trees.is_empty() {
            continue;
        }
        stands.push(Stand {
            first: trees.len() as u32,
            count: tile_trees.len() as u32,
            center: [mid.x, (lo + hi) * 0.5, mid.y],
            extent: [
                tile_size * 0.5 + 9.0,
                (hi - lo) * 0.5 + 28.0, // Allow for grounding on coarser terrain triangles.
                tile_size * 0.5 + 9.0,
            ],
        });
        trees.extend(tile_trees);
    }
    (trees, stands)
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
const FOREST_VIEW_COUNT: usize = FIRST_SHADOW_VIEW + SHADOW_CASCADES;
const LODS_PER_VIEW: usize = 2;
const COMMAND_COUNT_BYTES: u64 = size_of::<u32>() as u64;

// Each stream starts with its ExecuteIndirect count, followed by indexed commands.
fn stream_size(stands: u32) -> u64 {
    COMMAND_COUNT_BYTES + u64::from(stands) * u64::from(INDEXED_INSTANCE_STRIDE)
}

/// The parts of the scenery that follow the map.
struct Scenery {
    lake: Option<GpuMesh>,
    ranges: GpuMesh,
    instances: ID3D12Resource,
    tree_count: u32,
    stands: ID3D12Resource,
    stand_count: u32,
    commands: ID3D12Resource,
}

impl Scenery {
    unsafe fn new(
        device: &ID3D12Device,
        list: &ID3D12GraphicsCommandList,
        staging: &mut Vec<ID3D12Resource>,
        terrain: &Terrain,
        around: &Surroundings,
    ) -> Result<Self> {
        let map = terrain.map();
        let water_level = terrain.constants().water_level;
        let (mut trees, mut stands) = scatter(map, water_level);
        let tree_count = trees.len() as u32;
        let stand_count = stands.len() as u32;
        // A map may have no forest, and a buffer cannot be empty.
        if trees.is_empty() {
            trees.push([0.0; 4]);
            stands.push(Stand {
                center: [0.0; 3],
                first: 0,
                extent: [0.0; 3],
                count: 0,
            });
        }
        let instances = upload_to_gpu_with_flags(
            device,
            list,
            &trees,
            D3D12_RESOURCE_STATE_NON_PIXEL_SHADER_RESOURCE,
            D3D12_RESOURCE_FLAG_ALLOW_UNORDERED_ACCESS,
            staging,
        )?;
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
        let lake = lake_mesh(map, around, water_level);
        let lake = (!lake.indices.is_empty())
            .then(|| GpuMesh::upload(lake, device, list, staging))
            .transpose()?;
        Ok(Self {
            lake,
            ranges: GpuMesh::upload(outer_ranges(map, around), device, list, staging)?,
            instances,
            tree_count,
            stands,
            stand_count,
            commands,
        })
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
            scenery: Scenery::new(device, list, staging, terrain, around)?,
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
    ) -> Result<()> {
        self.scenery = Scenery::new(device, list, staging, terrain, around)?;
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
        list.Dispatch(self.scenery.tree_count.div_ceil(64), 1, 1);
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
        if let Some(lake) = &self.scenery.lake {
            list.SetPipelineState(self.pipes.lake.get(pass));
            lake.draw(list);
        }
        list.SetPipelineState(self.pipes.pine.get(pass));
        self.draw_trees(list, CAMERA_VIEW, Projection::Camera);
    }

    pub(super) unsafe fn shadows(&self, list: &ID3D12GraphicsCommandList, cascade: usize) {
        list.SetGraphicsRoot32BitConstant(1, Projection::Shadow as u32, 0);
        list.SetPipelineState(&self.pipes.range_shadow);
        self.scenery.ranges.draw(list);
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
