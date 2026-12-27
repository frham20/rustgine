mod compute;

use self::compute::{GrassCompute, GrassWork, ARGUMENT_OFFSET};
use crate::{
    biomes::biome::{GrassLook, DEFAULT_GRASS_COLOR},
    gpu::{buffer, upload},
    pipeline::{SurfacePass, SurfacePipelines, GRASS_PATCHES_ROOT, GRASS_STATS_ROOT},
    terrain::{ground::Ground, Terrain},
};
use std::fmt;
use windows::{
    core::{Error, Result},
    Win32::{
        Foundation::E_INVALIDARG,
        Graphics::{Direct3D12::*, Dxgi::Common::DXGI_FORMAT_R16_UINT},
    },
};

const CELL_SPACING: f32 = 0.56;
pub const MIN_DRAW_DISTANCE: f32 = 5.0;
pub const MAX_DRAW_DISTANCE: f32 = 1_000.0;
const DISTANCES: [f32; 24] = [
    MIN_DRAW_DISTANCE,
    9.0,
    13.0,
    17.0,
    21.0,
    25.0,
    29.0,
    33.0,
    37.0,
    41.0,
    45.0,
    60.0,
    80.0,
    100.0,
    125.0,
    150.0,
    200.0,
    250.0,
    320.0,
    400.0,
    500.0,
    630.0,
    800.0,
    MAX_DRAW_DISTANCE,
];
struct GrassLod {
    spacing: f32,
    default_end: f32,
    maximum_end: f32,
    transition_width: f32,
}

const LOD_COUNT: usize = 4;
const MIN_LOD_SPAN: f32 = 1.0;
const LODS: [GrassLod; LOD_COUNT] = [
    GrassLod {
        spacing: CELL_SPACING,
        default_end: 96.0,
        // Bound the size of the finest grids even at their maximum slider values.
        maximum_end: 192.0,
        transition_width: 40.0,
    },
    GrassLod {
        spacing: CELL_SPACING * 4.0,
        default_end: 224.0,
        maximum_end: 448.0,
        transition_width: 24.0,
    },
    GrassLod {
        spacing: CELL_SPACING * 16.0,
        default_end: 640.0,
        maximum_end: MAX_DRAW_DISTANCE - MIN_LOD_SPAN,
        transition_width: 80.0,
    },
    GrassLod {
        spacing: CELL_SPACING * 32.0,
        default_end: MAX_DRAW_DISTANCE,
        maximum_end: MAX_DRAW_DISTANCE,
        transition_width: 3.0,
    },
];
#[derive(Clone, Copy, Default)]
pub enum GrassPath {
    #[default]
    Auto,
    Mesh,
    Instanced,
    Off,
}

impl GrassPath {
    pub fn resolve(self, mesh_supported: bool) -> Result<Self> {
        match self {
            Self::Auto if mesh_supported => Ok(Self::Mesh),
            Self::Auto => Ok(Self::Instanced),
            Self::Mesh if !mesh_supported => Err(Error::new(
                E_INVALIDARG,
                "Mesh grass requires Direct3D 12 mesh shader tier 1 and Shader Model 6.5",
            )),
            _ => Ok(self),
        }
    }
}

impl fmt::Display for GrassPath {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(match self {
            Self::Auto => "auto",
            Self::Mesh => "mesh",
            Self::Instanced => "instanced",
            Self::Off => "off",
        })
    }
}

const MAX_BLADES: u32 = 32;
/// The blades of one mesh shader group (`MESH_BLADES` in `grass_common.hlsli`).
const MESH_BLADES: u32 = 8;
const VERTICES_PER_BLADE: u16 = 8;
const INDICES_PER_BLADE: u32 = 18;

#[derive(Clone)]
pub enum GrassPipeline {
    Mesh(GrassShading),
    Instanced(GrassShading),
}

/// The pipelines of the grass, by what its look needs of the pixel shader.
#[derive(Clone)]
pub struct GrassShading {
    /// For a look with neither plants nor material, see `GrassLook::is_plain`.
    pub plain: SurfacePipelines,
    pub full: SurfacePipelines,
}

struct IndexedGrass {
    _indices: ID3D12Resource,
    view: D3D12_INDEX_BUFFER_VIEW,
}

pub struct Grass {
    compute: GrassCompute,
    commands: ID3D12CommandSignature,
    shading: GrassShading,
    indexed: Option<IndexedGrass>,
    full_density: bool,
    /// Whether no grass on screen has plants or material, which a smaller shader draws.
    plain: bool,
    pub settings: GrassSettings,
}

#[derive(Clone, Copy)]
pub struct GrassSettings {
    /// Off, no blade is generated or drawn.
    pub enabled: bool,
    pub draw_distance: f32,
    lod_ends: [f32; LOD_COUNT],
}

impl Default for GrassSettings {
    fn default() -> Self {
        Self {
            enabled: true,
            draw_distance: MAX_DRAW_DISTANCE,
            lod_ends: LODS.map(|lod| lod.default_end),
        }
    }
}

impl GrassSettings {
    pub fn lod_ends(&self) -> [f32; LOD_COUNT] {
        self.lod_ends
    }

    pub fn lod_end_bounds(&self, level: usize) -> [f32; 2] {
        let min = if level == 0 {
            MIN_DRAW_DISTANCE
        } else {
            self.lod_ends[level - 1] + MIN_LOD_SPAN
        };
        let mut max = LODS[level].maximum_end;
        if let Some(next) = self.lod_ends.get(level + 1) {
            max = max.min(next - MIN_LOD_SPAN);
        }
        [min, max]
    }

    pub fn set_lod_end(&mut self, level: usize, end: f32) {
        let [min, max] = self.lod_end_bounds(level);
        self.lod_ends[level] = end.clamp(min, max);
    }
}

/// What the colour of the grass of a look multiplies the colours of the grass shader
/// and of the meadows by.
pub fn color_scale(look: &GrassLook) -> [f32; 3] {
    std::array::from_fn(|i| linear(look.color[i]) / linear(DEFAULT_GRASS_COLOR[i]))
}

/// The looks of the grass that grows on the ground: those of the biomes that a layer
/// names, with some density.
pub fn grown(ground: &Ground) -> impl Iterator<Item = &GrassLook> {
    ground
        .grown()
        .map(|(_, biome)| &biome.grass)
        .filter(|look| look.density_percent > 0)
}

/// The largest density and height of the grass that grows on the ground, in percent.
/// The blades are made for those, and each biome keeps its share of them and shortens
/// them to its own.
pub fn largest(ground: &Ground) -> [u32; 2] {
    grown(ground).fold([0, 0], |[density, height], look| {
        [
            density.max(look.density_percent),
            height.max(look.height_percent),
        ]
    })
}

/// A channel of an sRGB colour as linear light.
pub fn linear(s: f32) -> f32 {
    if s <= 0.04045 {
        s / 12.92
    } else {
        ((s + 0.055) / 1.055).powf(2.4)
    }
}

/// What the grass grows on, and the roads that it keeps off.
pub struct GrassGround<'a> {
    pub terrain: &'a Terrain,
    /// The buffers of `road_cover.hlsli`.
    pub roads: &'a [ID3D12Resource; 2],
}

impl Grass {
    pub unsafe fn new(
        device: &ID3D12Device,
        root: &ID3D12RootSignature,
        pipeline: GrassPipeline,
        frame_count: usize,
        full_density: bool,
    ) -> Result<Self> {
        let (shading, indexed) = match pipeline {
            GrassPipeline::Mesh(shading) => (shading, None),
            GrassPipeline::Instanced(shading) => {
                let mut indices = Vec::with_capacity((MAX_BLADES * INDICES_PER_BLADE) as usize);
                for blade in 0..MAX_BLADES as u16 {
                    for row in 0..3 {
                        let i = blade * VERTICES_PER_BLADE + row * 2;
                        indices.extend([i, i + 1, i + 2, i + 2, i + 1, i + 3]);
                    }
                }
                let bytes = size_of_val(indices.as_slice()) as u32;
                let resource = buffer(
                    device,
                    bytes.into(),
                    D3D12_HEAP_TYPE_UPLOAD,
                    D3D12_RESOURCE_STATE_GENERIC_READ,
                )?;
                upload(&resource, &indices)?;
                let view = D3D12_INDEX_BUFFER_VIEW {
                    BufferLocation: resource.GetGPUVirtualAddress(),
                    SizeInBytes: bytes,
                    Format: DXGI_FORMAT_R16_UINT,
                };
                (
                    shading,
                    Some(IndexedGrass {
                        _indices: resource,
                        view,
                    }),
                )
            }
        };

        let commands = crate::pipeline::instance_commands(device, root, indexed.is_none())?;

        Ok(Self {
            compute: GrassCompute::new(device, frame_count)?,
            commands,
            shading,
            indexed,
            full_density,
            plain: true,
            settings: GrassSettings::default(),
        })
    }

    pub fn adjust_distance(&mut self, increase: bool) {
        let distance = self.draw_distance();
        let index = if increase {
            DISTANCES
                .partition_point(|&step| step <= distance)
                .min(DISTANCES.len() - 1)
        } else {
            DISTANCES
                .partition_point(|&step| step < distance)
                .saturating_sub(1)
        };
        self.settings.draw_distance = DISTANCES[index];
    }

    pub fn draw_distance(&self) -> f32 {
        self.settings.draw_distance
    }

    pub unsafe fn prepare(
        &mut self,
        device: &ID3D12Device,
        list: &ID3D12GraphicsCommandList,
        frame_index: usize,
        constants: u64,
        ground: GrassGround,
    ) -> Result<()> {
        let grass = &ground.terrain.map().ground;
        self.plain = grown(grass).all(GrassLook::is_plain);
        let mesh = self.indexed.is_none();
        let work = GrassWork::new(&self.settings, grass, self.full_density, mesh);
        self.compute
            .record(device, list, frame_index, constants, ground, &work)
    }

    pub unsafe fn draw(
        &self,
        list: &ID3D12GraphicsCommandList,
        frame_index: usize,
        pass: SurfacePass,
    ) {
        let Some(output) = self.compute.output(frame_index) else {
            return;
        };
        let pipelines = if self.plain {
            &self.shading.plain
        } else {
            &self.shading.full
        };
        list.SetPipelineState(pipelines.get(pass));
        list.SetGraphicsRootShaderResourceView(
            GRASS_PATCHES_ROOT,
            output.patches.GetGPUVirtualAddress(),
        );
        list.SetGraphicsRootShaderResourceView(
            GRASS_STATS_ROOT,
            output.draw_data.GetGPUVirtualAddress(),
        );
        if let Some(indexed) = &self.indexed {
            list.IASetIndexBuffer(Some(&indexed.view));
            list.ExecuteIndirect(
                &self.commands,
                MAX_BLADES,
                &output.draw_data,
                ARGUMENT_OFFSET,
                None,
                0,
            );
            list.IASetIndexBuffer(None);
        } else {
            list.ExecuteIndirect(
                &self.commands,
                1,
                &output.draw_data,
                ARGUMENT_OFFSET,
                None,
                0,
            );
        }
    }

    pub unsafe fn capture_counts(
        &self,
        device: &ID3D12Device,
        list: &ID3D12GraphicsCommandList,
        frame_index: usize,
    ) -> Result<Option<ID3D12Resource>> {
        self.compute.capture_counts(device, list, frame_index)
    }

    pub unsafe fn read_counts(readback: &ID3D12Resource) -> Result<(u32, u32)> {
        let mut mapped = std::ptr::null_mut();
        readback.Map(
            0,
            Some(&D3D12_RANGE { Begin: 0, End: 8 }),
            Some(&mut mapped),
        )?;
        let [patches, blades] = mapped.cast::<[u32; 2]>().read();
        readback.Unmap(0, Some(&D3D12_RANGE::default()));
        Ok((patches, blades * (INDICES_PER_BLADE / 3)))
    }
}
