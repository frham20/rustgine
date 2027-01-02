use crate::{
    gpu::{
        CLOUD_DISTANCE_FORMAT, CLOUD_LIMIT_FORMAT, DEPTH_FORMAT, GBUFFER_FORMATS, SAMPLE,
        SCENE_FORMAT, SDR_FORMAT, SEA_FORMAT, WATER_FORMAT,
    },
    grass::{GrassPath, GrassPipeline, GrassShading},
};
use std::{
    ffi::c_void,
    mem::{size_of_val, ManuallyDrop},
    ptr, slice,
};
use windows::{
    core::{s, Interface, Result},
    Win32::Graphics::{Direct3D12::*, Dxgi::Common::*},
};

macro_rules! shader {
    ($name:literal) => {{
        let bytes = include_bytes!(concat!(env!("OUT_DIR"), "/", $name, ".dxil"));
        D3D12_SHADER_BYTECODE {
            pShaderBytecode: bytes.as_ptr().cast(),
            BytecodeLength: bytes.len(),
        }
    }};
}
pub(crate) use shader;
/// The patches of the ground of the draw, `t7`.
pub const TERRAIN_PATCHES_ROOT: u32 = 5;
/// The heights of the ground (`t3`) and its normals (`t4`), for every stage.
pub const TERRAIN_SURFACE_ROOT: u32 = 6;
pub const TERRAIN_TEXTURES_ROOT: u32 = 8;
pub const ROAD_SECTIONS_ROOT: u32 = 4;
pub const GRASS_PATCHES_ROOT: u32 = 4;
/// The vertices of the lakes and rivers, `t2`.
pub const WATER_VERTICES_ROOT: u32 = 4;
pub const INSTANCE_BASE_ROOT: u32 = 9;
pub const GRASS_STATS_ROOT: u32 = 10;
pub const CASCADE_ROOT: u32 = 11;
pub const CLOUD_SHADOW_ROOT: u32 = 12;
pub const LANDFORMS_ROOT: u32 = 13;
pub const WATER_SURFACE_ROOT: u32 = 14;
/// The sky's clouds, for the water that is seen through them.
pub const WATER_CLOUDS_ROOT: u32 = 15;
/// The indices of the trees that the culling kept for the draw, `t14`.
pub const TREE_LIST_ROOT: u32 = 16;
/// The pictures of the material of a model: its colour (`t22`), its normals (`t23`),
/// its roughness (`t24`) and its metal (`t25`).
pub const MODEL_PICTURES_ROOT: u32 = 17;
/// The rest of the material of a model, `b4`: `MODEL_CONSTANTS` numbers.
pub const MODEL_MATERIAL_ROOT: u32 = 18;
pub const MODEL_CONSTANTS: u32 = 12;
/// The pictures of the materials of the layers of the ground (`t201`): their colours,
/// their normals and their roughness, 16 of each, then the same for the materials of
/// their near details and of their far ones.
pub const GROUND_PICTURES_ROOT: u32 = 19;
/// The paint of the ground (`t80`), for the pixels and for the blades of grass.
pub const GROUND_PAINT_ROOT: u32 = 20;
/// The pictures of the materials of the blades of grass and of the plants among them:
/// their colours (`t81`), their normals (`t121`) and their roughness (`t161`), 5 of
/// each for each biome.
pub const GRASS_PICTURES_ROOT: u32 = 21;
/// What lets a frame reuse the clouds of the last one: theirs, how far their march
/// went, then the texels that this frame marched and how far what they see lies.
pub const CLOUD_HISTORY_ROOT: u32 = 22;
/// The table of the air at the horizon, which the lighting, the water and the clouds read.
pub const HORIZON_ROOT: u32 = 23;
/// The lists of the fragments of the transparent surfaces: their first one for each
/// pixel (`u2`), the pool (`u3`) and how much of it is taken (`u4`).
pub const FRAGMENTS_ROOT: u32 = 24;
/// The table of the waves of the sea, `t350` and up.
pub const OCEAN_ROOT: u32 = 25;
/// The targets of the weighted blend of the transparent surfaces: the sum, then the share
/// that goes through.
pub const WEIGHTED_FORMATS: [DXGI_FORMAT; 2] =
    [DXGI_FORMAT_R16G16B16A16_FLOAT, DXGI_FORMAT_R16_FLOAT];
/// The mask of what the upscaling takes from the new frame, which the transparent
/// surfaces write when they are laid over the scene.
pub const REACTIVE_FORMAT: DXGI_FORMAT = DXGI_FORMAT_R8_UNORM;
/// The root constant of the passes that have no cascade to name: the size of a
/// bloom level, or the number of levels that the output adds.
pub const PASS_CONSTANT_ROOT: u32 = 1;
/// The root constants of the forest's culling: the distances at which the levels of a tree
/// end, the number of stands and of trees, the space that a tree takes and how the levels
/// of its shadows are chosen, as `ForestCull` in `forest_cull.hlsl`.
pub const FOREST_CONSTANTS: u32 = 16;

pub const INDEXED_INSTANCE_STRIDE: u32 =
    (size_of::<u32>() + size_of::<D3D12_DRAW_INDEXED_ARGUMENTS>()) as u32;

pub unsafe fn instance_commands(
    device: &ID3D12Device,
    root: &ID3D12RootSignature,
    mesh: bool,
) -> Result<ID3D12CommandSignature> {
    let mesh_args = [D3D12_INDIRECT_ARGUMENT_DESC {
        Type: D3D12_INDIRECT_ARGUMENT_TYPE_DISPATCH_MESH,
        ..Default::default()
    }];
    let indexed_args = [
        D3D12_INDIRECT_ARGUMENT_DESC {
            Type: D3D12_INDIRECT_ARGUMENT_TYPE_CONSTANT,
            Anonymous: D3D12_INDIRECT_ARGUMENT_DESC_0 {
                Constant: D3D12_INDIRECT_ARGUMENT_DESC_0_1 {
                    RootParameterIndex: INSTANCE_BASE_ROOT,
                    DestOffsetIn32BitValues: 0,
                    Num32BitValuesToSet: 1,
                },
            },
        },
        D3D12_INDIRECT_ARGUMENT_DESC {
            Type: D3D12_INDIRECT_ARGUMENT_TYPE_DRAW_INDEXED,
            ..Default::default()
        },
    ];
    let (arguments, byte_stride): (&[_], usize) = if mesh {
        (&mesh_args, size_of::<D3D12_DISPATCH_MESH_ARGUMENTS>())
    } else {
        (&indexed_args, INDEXED_INSTANCE_STRIDE as usize)
    };
    let mut commands = None;
    device.CreateCommandSignature(
        &D3D12_COMMAND_SIGNATURE_DESC {
            ByteStride: byte_stride as u32,
            NumArgumentDescs: arguments.len() as u32,
            pArgumentDescs: arguments.as_ptr(),
            NodeMask: 0,
        },
        (!mesh).then_some(root),
        &mut commands,
    )?;

    Ok(commands.unwrap())
}

pub fn root_descriptor(kind: D3D12_ROOT_PARAMETER_TYPE, register: u32) -> D3D12_ROOT_PARAMETER {
    D3D12_ROOT_PARAMETER {
        ParameterType: kind,
        ShaderVisibility: D3D12_SHADER_VISIBILITY_ALL,
        Anonymous: D3D12_ROOT_PARAMETER_0 {
            Descriptor: D3D12_ROOT_DESCRIPTOR {
                ShaderRegister: register,
                RegisterSpace: 0,
            },
        },
    }
}

/// The heights and the normals of the ground, as `terrain_surface.hlsli` declares them.
static TERRAIN_SURFACE_RANGE: D3D12_DESCRIPTOR_RANGE = D3D12_DESCRIPTOR_RANGE {
    RangeType: D3D12_DESCRIPTOR_RANGE_TYPE_SRV,
    NumDescriptors: 2,
    BaseShaderRegister: 3,
    RegisterSpace: 0,
    OffsetInDescriptorsFromTableStart: 0,
};

/// The table of a shader that includes `terrain_surface.hlsli`, for `Terrain::bind` or
/// `Terrain::bind_compute`.
pub fn terrain_surface_table() -> D3D12_ROOT_PARAMETER {
    D3D12_ROOT_PARAMETER {
        ParameterType: D3D12_ROOT_PARAMETER_TYPE_DESCRIPTOR_TABLE,
        ShaderVisibility: D3D12_SHADER_VISIBILITY_ALL,
        Anonymous: D3D12_ROOT_PARAMETER_0 {
            DescriptorTable: D3D12_ROOT_DESCRIPTOR_TABLE {
                NumDescriptorRanges: 1,
                pDescriptorRanges: &TERRAIN_SURFACE_RANGE,
            },
        },
    }
}

pub unsafe fn serialize_signature(
    device: &ID3D12Device,
    desc: &D3D12_ROOT_SIGNATURE_DESC,
) -> Result<ID3D12RootSignature> {
    let mut blob = None;
    D3D12SerializeRootSignature(desc, D3D_ROOT_SIGNATURE_VERSION_1, &mut blob, None)?;
    let blob = blob.unwrap();
    device.CreateRootSignature(
        0,
        slice::from_raw_parts(blob.GetBufferPointer().cast(), blob.GetBufferSize()),
    )
}

unsafe fn signature(device: &ID3D12Device) -> Result<ID3D12RootSignature> {
    let ranges = [
        (0, 1),
        (9, 3),
        (12, 1),
        (15, 1),
        (16, 1),
        (18, 1),
        (19, 1),
        (22, 4),
        (201, 144),
        (80, 1),
        (81, 120),
        (26, 4),
        (21, 1),
        (350, 3),
    ]
    .map(|(register, count)| D3D12_DESCRIPTOR_RANGE {
        RangeType: D3D12_DESCRIPTOR_RANGE_TYPE_SRV,
        NumDescriptors: count,
        BaseShaderRegister: register,
        ..Default::default()
    });
    let table = |index: usize| D3D12_ROOT_PARAMETER {
        ParameterType: D3D12_ROOT_PARAMETER_TYPE_DESCRIPTOR_TABLE,
        ShaderVisibility: D3D12_SHADER_VISIBILITY_PIXEL,
        Anonymous: D3D12_ROOT_PARAMETER_0 {
            DescriptorTable: D3D12_ROOT_DESCRIPTOR_TABLE {
                NumDescriptorRanges: 1,
                pDescriptorRanges: &ranges[index],
            },
        },
    };
    // The shadow cascades, the shadow map of what moves, then that of the particles.
    let shadows = [(1, 0), (20, 1), (17, 2)].map(|(register, offset)| D3D12_DESCRIPTOR_RANGE {
        RangeType: D3D12_DESCRIPTOR_RANGE_TYPE_SRV,
        NumDescriptors: 1,
        BaseShaderRegister: register,
        OffsetInDescriptorsFromTableStart: offset,
        ..Default::default()
    });
    let shadow_table = D3D12_ROOT_PARAMETER {
        Anonymous: D3D12_ROOT_PARAMETER_0 {
            DescriptorTable: D3D12_ROOT_DESCRIPTOR_TABLE {
                NumDescriptorRanges: shadows.len() as u32,
                pDescriptorRanges: shadows.as_ptr(),
            },
        },
        ..table(0)
    };
    let mut params = vec![
        root_descriptor(D3D12_ROOT_PARAMETER_TYPE_CBV, 0),
        D3D12_ROOT_PARAMETER {
            ParameterType: D3D12_ROOT_PARAMETER_TYPE_32BIT_CONSTANTS,
            ShaderVisibility: D3D12_SHADER_VISIBILITY_ALL,
            Anonymous: D3D12_ROOT_PARAMETER_0 {
                Constants: D3D12_ROOT_CONSTANTS {
                    ShaderRegister: 1,
                    RegisterSpace: 0,
                    Num32BitValues: 1,
                },
            },
        },
        table(0),
        shadow_table,
        root_descriptor(D3D12_ROOT_PARAMETER_TYPE_SRV, 2),
    ];
    params.push(root_descriptor(D3D12_ROOT_PARAMETER_TYPE_SRV, 7));
    params.push(terrain_surface_table());
    debug_assert_eq!(params.len() as u32, TERRAIN_SURFACE_ROOT + 1);
    params.push(table(1));
    debug_assert_eq!(params.len() as u32, TERRAIN_TEXTURES_ROOT);
    params.push(table(2));
    debug_assert_eq!(params.len() as u32, INSTANCE_BASE_ROOT);
    params.push(D3D12_ROOT_PARAMETER {
        ParameterType: D3D12_ROOT_PARAMETER_TYPE_32BIT_CONSTANTS,
        ShaderVisibility: D3D12_SHADER_VISIBILITY_VERTEX,
        Anonymous: D3D12_ROOT_PARAMETER_0 {
            Constants: D3D12_ROOT_CONSTANTS {
                ShaderRegister: 2,
                RegisterSpace: 0,
                Num32BitValues: 1,
            },
        },
    });
    debug_assert_eq!(params.len() as u32, GRASS_STATS_ROOT);
    params.push(root_descriptor(D3D12_ROOT_PARAMETER_TYPE_SRV, 13));
    params.push(D3D12_ROOT_PARAMETER {
        ParameterType: D3D12_ROOT_PARAMETER_TYPE_32BIT_CONSTANTS,
        ShaderVisibility: D3D12_SHADER_VISIBILITY_VERTEX,
        Anonymous: D3D12_ROOT_PARAMETER_0 {
            Constants: D3D12_ROOT_CONSTANTS {
                ShaderRegister: 3,
                RegisterSpace: 0,
                Num32BitValues: 1,
            },
        },
    });
    params.push(table(3));
    params.push(D3D12_ROOT_PARAMETER {
        ShaderVisibility: D3D12_SHADER_VISIBILITY_ALL,
        ..table(4)
    });
    // The water surface, then what the sea wrote beside it.
    let water = [(18, 0), (353, 1)].map(|(register, offset)| D3D12_DESCRIPTOR_RANGE {
        RangeType: D3D12_DESCRIPTOR_RANGE_TYPE_SRV,
        NumDescriptors: 1,
        BaseShaderRegister: register,
        OffsetInDescriptorsFromTableStart: offset,
        ..Default::default()
    });
    params.push(D3D12_ROOT_PARAMETER {
        Anonymous: D3D12_ROOT_PARAMETER_0 {
            DescriptorTable: D3D12_ROOT_DESCRIPTOR_TABLE {
                NumDescriptorRanges: water.len() as u32,
                pDescriptorRanges: water.as_ptr(),
            },
        },
        ..table(0)
    });
    params.push(table(6));
    debug_assert_eq!(params.len() as u32, WATER_CLOUDS_ROOT + 1);
    params.push(root_descriptor(D3D12_ROOT_PARAMETER_TYPE_SRV, 14));
    debug_assert_eq!(params.len() as u32, TREE_LIST_ROOT + 1);
    params.push(table(7));
    debug_assert_eq!(params.len() as u32, MODEL_PICTURES_ROOT + 1);
    params.push(D3D12_ROOT_PARAMETER {
        ParameterType: D3D12_ROOT_PARAMETER_TYPE_32BIT_CONSTANTS,
        ShaderVisibility: D3D12_SHADER_VISIBILITY_ALL,
        Anonymous: D3D12_ROOT_PARAMETER_0 {
            Constants: D3D12_ROOT_CONSTANTS {
                ShaderRegister: 4,
                RegisterSpace: 0,
                Num32BitValues: MODEL_CONSTANTS,
            },
        },
    });
    debug_assert_eq!(params.len() as u32, MODEL_MATERIAL_ROOT + 1);
    params.push(table(8));
    debug_assert_eq!(params.len() as u32, GROUND_PICTURES_ROOT + 1);
    params.push(D3D12_ROOT_PARAMETER {
        ShaderVisibility: D3D12_SHADER_VISIBILITY_ALL,
        ..table(9)
    });
    debug_assert_eq!(params.len() as u32, GROUND_PAINT_ROOT + 1);
    params.push(table(10));
    debug_assert_eq!(params.len() as u32, GRASS_PICTURES_ROOT + 1);
    params.push(table(11));
    debug_assert_eq!(params.len() as u32, CLOUD_HISTORY_ROOT + 1);
    params.push(table(12));
    debug_assert_eq!(params.len() as u32, HORIZON_ROOT + 1);
    params.push(fragments_table());
    debug_assert_eq!(params.len() as u32, FRAGMENTS_ROOT + 1);
    params.push(D3D12_ROOT_PARAMETER {
        ShaderVisibility: D3D12_SHADER_VISIBILITY_ALL,
        ..table(13)
    });
    debug_assert_eq!(params.len() as u32, OCEAN_ROOT + 1);
    let shadow_sampler = D3D12_STATIC_SAMPLER_DESC {
        Filter: D3D12_FILTER_COMPARISON_MIN_MAG_LINEAR_MIP_POINT,
        AddressU: D3D12_TEXTURE_ADDRESS_MODE_BORDER,
        AddressV: D3D12_TEXTURE_ADDRESS_MODE_BORDER,
        AddressW: D3D12_TEXTURE_ADDRESS_MODE_BORDER,
        BorderColor: D3D12_STATIC_BORDER_COLOR_OPAQUE_WHITE,
        ComparisonFunc: D3D12_COMPARISON_FUNC_LESS_EQUAL,
        MaxAnisotropy: 1,
        ShaderVisibility: D3D12_SHADER_VISIBILITY_PIXEL,
        ..Default::default()
    };
    let terrain_sampler = D3D12_STATIC_SAMPLER_DESC {
        Filter: D3D12_FILTER_ANISOTROPIC,
        AddressU: D3D12_TEXTURE_ADDRESS_MODE_WRAP,
        AddressV: D3D12_TEXTURE_ADDRESS_MODE_WRAP,
        AddressW: D3D12_TEXTURE_ADDRESS_MODE_WRAP,
        MaxAnisotropy: D3D12_MAX_MAXANISOTROPY,
        ComparisonFunc: D3D12_COMPARISON_FUNC_ALWAYS,
        MaxLOD: f32::MAX,
        ShaderRegister: 1,
        ShaderVisibility: D3D12_SHADER_VISIBILITY_PIXEL,
        ..Default::default()
    };
    let cloud_sampler = D3D12_STATIC_SAMPLER_DESC {
        Filter: D3D12_FILTER_MIN_MAG_MIP_LINEAR,
        ShaderRegister: 2,
        MaxAnisotropy: 1,
        ..terrain_sampler
    };
    let landform_sampler = D3D12_STATIC_SAMPLER_DESC {
        AddressU: D3D12_TEXTURE_ADDRESS_MODE_CLAMP,
        AddressV: D3D12_TEXTURE_ADDRESS_MODE_CLAMP,
        AddressW: D3D12_TEXTURE_ADDRESS_MODE_CLAMP,
        ShaderRegister: 3,
        ShaderVisibility: D3D12_SHADER_VISIBILITY_ALL,
        ..terrain_sampler
    };
    // The waves of the sea, which the vertices read too.
    let sea_sampler = D3D12_STATIC_SAMPLER_DESC {
        ShaderRegister: 4,
        ShaderVisibility: D3D12_SHADER_VISIBILITY_ALL,
        ..cloud_sampler
    };
    let sea_slope_sampler = D3D12_STATIC_SAMPLER_DESC {
        ShaderRegister: 5,
        ShaderVisibility: D3D12_SHADER_VISIBILITY_ALL,
        ..terrain_sampler
    };
    let samplers = [
        shadow_sampler,
        terrain_sampler,
        cloud_sampler,
        landform_sampler,
        sea_sampler,
        sea_slope_sampler,
    ];
    let desc = D3D12_ROOT_SIGNATURE_DESC {
        NumParameters: params.len() as u32,
        pParameters: params.as_ptr(),
        NumStaticSamplers: samplers.len() as u32,
        pStaticSamplers: samplers.as_ptr(),
        Flags: D3D12_ROOT_SIGNATURE_FLAG_ALLOW_INPUT_ASSEMBLER_INPUT_LAYOUT,
    };
    serialize_signature(device, &desc)
}

/// The heads of the lists, the pool and its count, as `transparency.hlsli` declares them.
static FRAGMENTS_RANGE: D3D12_DESCRIPTOR_RANGE = D3D12_DESCRIPTOR_RANGE {
    RangeType: D3D12_DESCRIPTOR_RANGE_TYPE_UAV,
    NumDescriptors: 3,
    BaseShaderRegister: 2,
    RegisterSpace: 0,
    OffsetInDescriptorsFromTableStart: 0,
};

fn fragments_table() -> D3D12_ROOT_PARAMETER {
    D3D12_ROOT_PARAMETER {
        ParameterType: D3D12_ROOT_PARAMETER_TYPE_DESCRIPTOR_TABLE,
        ShaderVisibility: D3D12_SHADER_VISIBILITY_PIXEL,
        Anonymous: D3D12_ROOT_PARAMETER_0 {
            DescriptorTable: D3D12_ROOT_DESCRIPTOR_TABLE {
                NumDescriptorRanges: 1,
                pDescriptorRanges: &FRAGMENTS_RANGE,
            },
        },
    }
}

/// The pass that lays the transparent surfaces over the scene, with a root signature of
/// its own: the number of layers that are sorted, the weighted blend as one table and the
/// lists as another.
pub struct ResolvePipelines {
    pub root: ID3D12RootSignature,
    pub weighted: ID3D12PipelineState,
    pub layered: ID3D12PipelineState,
}

unsafe fn resolve_signature(device: &ID3D12Device) -> Result<ID3D12RootSignature> {
    let sum_and_cover = D3D12_DESCRIPTOR_RANGE {
        RangeType: D3D12_DESCRIPTOR_RANGE_TYPE_SRV,
        NumDescriptors: 2,
        ..Default::default()
    };
    let constants = D3D12_ROOT_PARAMETER {
        ParameterType: D3D12_ROOT_PARAMETER_TYPE_32BIT_CONSTANTS,
        ShaderVisibility: D3D12_SHADER_VISIBILITY_PIXEL,
        Anonymous: D3D12_ROOT_PARAMETER_0 {
            Constants: D3D12_ROOT_CONSTANTS {
                ShaderRegister: 0,
                RegisterSpace: 0,
                Num32BitValues: 1,
            },
        },
    };
    let weighted = D3D12_ROOT_PARAMETER {
        ParameterType: D3D12_ROOT_PARAMETER_TYPE_DESCRIPTOR_TABLE,
        ShaderVisibility: D3D12_SHADER_VISIBILITY_PIXEL,
        Anonymous: D3D12_ROOT_PARAMETER_0 {
            DescriptorTable: D3D12_ROOT_DESCRIPTOR_TABLE {
                NumDescriptorRanges: 1,
                pDescriptorRanges: &sum_and_cover,
            },
        },
    };
    let params = [constants, weighted, fragments_table()];
    serialize_signature(
        device,
        &D3D12_ROOT_SIGNATURE_DESC {
            NumParameters: params.len() as u32,
            pParameters: params.as_ptr(),
            ..Default::default()
        },
    )
}

// D3D12 reads a native stream of tagged, pointer-aligned subobjects on x64.
#[repr(C, align(8))]
struct Subobject<T>(D3D12_PIPELINE_STATE_SUBOBJECT_TYPE, T);

#[repr(C)]
struct MeshPipelineStream {
    root: Subobject<*mut c_void>,
    mesh: Subobject<D3D12_SHADER_BYTECODE>,
    pixel: Subobject<D3D12_SHADER_BYTECODE>,
    blend: Subobject<D3D12_BLEND_DESC>,
    rasterizer: Subobject<D3D12_RASTERIZER_DESC>,
    depth: Subobject<D3D12_DEPTH_STENCIL_DESC>,
    color_format: Subobject<D3D12_RT_FORMAT_ARRAY>,
    depth_format: Subobject<DXGI_FORMAT>,
    sample: Subobject<DXGI_SAMPLE_DESC>,
    sample_mask: Subobject<u32>,
}

unsafe fn mesh_pipeline(
    device: &ID3D12Device,
    root: &ID3D12RootSignature,
    states: &D3D12_GRAPHICS_PIPELINE_STATE_DESC,
    pixel: D3D12_SHADER_BYTECODE,
) -> Result<ID3D12PipelineState> {
    let stream = MeshPipelineStream {
        root: Subobject(
            D3D12_PIPELINE_STATE_SUBOBJECT_TYPE_ROOT_SIGNATURE,
            root.as_raw(),
        ),
        mesh: Subobject(D3D12_PIPELINE_STATE_SUBOBJECT_TYPE_MS, shader!("grass_ms")),
        pixel: Subobject(D3D12_PIPELINE_STATE_SUBOBJECT_TYPE_PS, pixel),
        blend: Subobject(D3D12_PIPELINE_STATE_SUBOBJECT_TYPE_BLEND, states.BlendState),
        rasterizer: Subobject(
            D3D12_PIPELINE_STATE_SUBOBJECT_TYPE_RASTERIZER,
            states.RasterizerState,
        ),
        depth: Subobject(
            D3D12_PIPELINE_STATE_SUBOBJECT_TYPE_DEPTH_STENCIL,
            states.DepthStencilState,
        ),
        color_format: Subobject(
            D3D12_PIPELINE_STATE_SUBOBJECT_TYPE_RENDER_TARGET_FORMATS,
            D3D12_RT_FORMAT_ARRAY {
                RTFormats: states.RTVFormats,
                NumRenderTargets: states.NumRenderTargets,
            },
        ),
        depth_format: Subobject(
            D3D12_PIPELINE_STATE_SUBOBJECT_TYPE_DEPTH_STENCIL_FORMAT,
            states.DSVFormat,
        ),
        sample: Subobject(
            D3D12_PIPELINE_STATE_SUBOBJECT_TYPE_SAMPLE_DESC,
            states.SampleDesc,
        ),
        sample_mask: Subobject(
            D3D12_PIPELINE_STATE_SUBOBJECT_TYPE_SAMPLE_MASK,
            states.SampleMask,
        ),
    };
    device
        .cast::<ID3D12Device2>()?
        .CreatePipelineState(&D3D12_PIPELINE_STATE_STREAM_DESC {
            SizeInBytes: size_of_val(&stream),
            pPipelineStateSubobjectStream: ptr::from_ref(&stream).cast_mut().cast(),
        })
}

pub struct Pipelines {
    pub root: ID3D12RootSignature,

    pub sdr: ID3D12PipelineState,
    pub hdr: ID3D12PipelineState,
    pub lighting: ID3D12PipelineState,
    /// The clouds with every texel marched, then what reuses those of the last frame:
    /// the march of one texel in four, and the picture made of it.
    pub clouds: ID3D12PipelineState,
    pub clouds_fresh: ID3D12PipelineState,
    pub clouds_reuse: ID3D12PipelineState,
    /// Marches the air at the horizon into its table.
    pub horizon_table: ID3D12PipelineState,
    /// Marches the air for the beams of sunlight.
    pub god_rays_march: ID3D12PipelineState,
    /// Lays the beams over the lit scene, which they light or darken.
    pub god_rays: ID3D12PipelineState,
    /// Adds the reflection to the water pixels of the lit scene.
    pub water_pass: ID3D12PipelineState,
    /// Halves the picture into the next level of the bloom.
    pub bloom_down: ID3D12PipelineState,
    /// Adds a blurred level of the bloom onto the larger one above it.
    pub bloom_up: ID3D12PipelineState,
    /// The passes of the depth of field.
    pub dof: DofPipelines,
    pub resolve: ResolvePipelines,
    /// The waves of the open sea.
    pub ocean: OceanPipelines,
    /// The lines of the editor's guides, drawn over the picture of the view in the
    /// format of an SDR display or of an HDR one.
    pub guides_sdr: ID3D12PipelineState,
    pub guides_hdr: ID3D12PipelineState,
    /// The marks of the road tools, drawn after them.
    pub road_marks_sdr: ID3D12PipelineState,
    pub road_marks_hdr: ID3D12PipelineState,
}

/// The 32-bit constants of the waves of the sea, as `cbuffer Ocean` in `ocean_sim.hlsl`.
pub const OCEAN_CONSTANTS: u32 = 17;

/// The compute passes of the waves of the sea, with a root signature of their own: the
/// constants, the spectrum, then a table of one UAV for each of `u0` to `u4`.
pub struct OceanPipelines {
    pub root: ID3D12RootSignature,
    pub spectrum: ID3D12PipelineState,
    pub rows: ID3D12PipelineState,
    pub columns: ID3D12PipelineState,
    pub assemble: ID3D12PipelineState,
    pub downsample: ID3D12PipelineState,
}

impl OceanPipelines {
    unsafe fn new(device: &ID3D12Device) -> Result<Self> {
        let ranges: [D3D12_DESCRIPTOR_RANGE; 5] =
            std::array::from_fn(|register| D3D12_DESCRIPTOR_RANGE {
                RangeType: D3D12_DESCRIPTOR_RANGE_TYPE_UAV,
                NumDescriptors: 1,
                BaseShaderRegister: register as u32,
                ..Default::default()
            });
        let mut params = vec![
            D3D12_ROOT_PARAMETER {
                ParameterType: D3D12_ROOT_PARAMETER_TYPE_32BIT_CONSTANTS,
                Anonymous: D3D12_ROOT_PARAMETER_0 {
                    Constants: D3D12_ROOT_CONSTANTS {
                        ShaderRegister: 0,
                        RegisterSpace: 0,
                        Num32BitValues: OCEAN_CONSTANTS,
                    },
                },
                ..Default::default()
            },
            root_descriptor(D3D12_ROOT_PARAMETER_TYPE_SRV, 0),
        ];
        params.extend(ranges.iter().map(|range| D3D12_ROOT_PARAMETER {
            ParameterType: D3D12_ROOT_PARAMETER_TYPE_DESCRIPTOR_TABLE,
            Anonymous: D3D12_ROOT_PARAMETER_0 {
                DescriptorTable: D3D12_ROOT_DESCRIPTOR_TABLE {
                    NumDescriptorRanges: 1,
                    pDescriptorRanges: range,
                },
            },
            ..Default::default()
        }));
        let root = serialize_signature(
            device,
            &D3D12_ROOT_SIGNATURE_DESC {
                NumParameters: params.len() as u32,
                pParameters: params.as_ptr(),
                ..Default::default()
            },
        )?;
        let compute = |entry| {
            let mut desc = D3D12_COMPUTE_PIPELINE_STATE_DESC {
                pRootSignature: ManuallyDrop::new(Some(root.clone())),
                CS: entry,
                ..Default::default()
            };
            let state = device.CreateComputePipelineState(&desc);
            ManuallyDrop::drop(&mut desc.pRootSignature);
            state
        };
        Ok(Self {
            spectrum: compute(shader!("ocean_spectrum"))?,
            rows: compute(shader!("ocean_rows"))?,
            columns: compute(shader!("ocean_columns"))?,
            assemble: compute(shader!("ocean_assemble"))?,
            downsample: compute(shader!("ocean_downsample"))?,
            root,
        })
    }
}

/// The 32-bit constants of the depth of field, as `Dof` in `dof.hlsl`.
pub const DOF_CONSTANTS: u32 = 15;

/// The passes of the depth of field, with a root signature of their own: the constants,
/// then the views of the scene, of its depth and of the water as one table, and the
/// picture at half its size as another.
pub struct DofPipelines {
    pub root: ID3D12RootSignature,
    /// Halves the scene, with the circle of confusion of its pixels.
    pub prefilter: ID3D12PipelineState,
    pub gather: ID3D12PipelineState,
    /// Smooths what was gathered.
    pub tent: ID3D12PipelineState,
    /// Lays the blurred picture over the scene.
    pub composite: ID3D12PipelineState,
}

unsafe fn dof_signature(device: &ID3D12Device) -> Result<ID3D12RootSignature> {
    let ranges = [(0, 3), (3, 1)].map(|(register, count)| D3D12_DESCRIPTOR_RANGE {
        RangeType: D3D12_DESCRIPTOR_RANGE_TYPE_SRV,
        NumDescriptors: count,
        BaseShaderRegister: register,
        ..Default::default()
    });
    let constants = D3D12_ROOT_PARAMETER {
        ParameterType: D3D12_ROOT_PARAMETER_TYPE_32BIT_CONSTANTS,
        ShaderVisibility: D3D12_SHADER_VISIBILITY_PIXEL,
        Anonymous: D3D12_ROOT_PARAMETER_0 {
            Constants: D3D12_ROOT_CONSTANTS {
                ShaderRegister: 0,
                RegisterSpace: 0,
                Num32BitValues: DOF_CONSTANTS,
            },
        },
    };
    let table = |range: &D3D12_DESCRIPTOR_RANGE| D3D12_ROOT_PARAMETER {
        ParameterType: D3D12_ROOT_PARAMETER_TYPE_DESCRIPTOR_TABLE,
        ShaderVisibility: D3D12_SHADER_VISIBILITY_PIXEL,
        Anonymous: D3D12_ROOT_PARAMETER_0 {
            DescriptorTable: D3D12_ROOT_DESCRIPTOR_TABLE {
                NumDescriptorRanges: 1,
                pDescriptorRanges: range,
            },
        },
    };
    let params = [constants, table(&ranges[0]), table(&ranges[1])];
    let sampler = D3D12_STATIC_SAMPLER_DESC {
        Filter: D3D12_FILTER_MIN_MAG_MIP_LINEAR,
        AddressU: D3D12_TEXTURE_ADDRESS_MODE_CLAMP,
        AddressV: D3D12_TEXTURE_ADDRESS_MODE_CLAMP,
        AddressW: D3D12_TEXTURE_ADDRESS_MODE_CLAMP,
        ComparisonFunc: D3D12_COMPARISON_FUNC_ALWAYS,
        MaxAnisotropy: 1,
        MaxLOD: f32::MAX,
        ShaderVisibility: D3D12_SHADER_VISIBILITY_PIXEL,
        ..Default::default()
    };
    let desc = D3D12_ROOT_SIGNATURE_DESC {
        NumParameters: params.len() as u32,
        pParameters: params.as_ptr(),
        NumStaticSamplers: 1,
        pStaticSamplers: &sampler,
        ..Default::default()
    };
    serialize_signature(device, &desc)
}

#[derive(Clone)]
pub struct ScenePipelines {
    pub grass: Option<GrassPipeline>,
    pub terrain: TerrainGraphics,
    pub scenery: SceneryPipelines,
    pub roads: SurfacePipelines,
    pub models: ModelPipelines,
}

/// How the triangles of a material of a model are drawn.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum ModelFaces {
    /// Seen from outside only.
    Front,
    TwoSided,
    /// Two-sided, and cut out by the alpha of the picture of the colour.
    Cutout,
    /// The billboard of a model: its quad turns to the camera, or in shadows to
    /// the Sun, and is cut out by the alpha of its atlas.
    Billboard,
    /// The box of a level of voxels, whose pixel shader finds them in it.
    Voxels,
}

impl ModelFaces {
    const ALL: [Self; 3] = [Self::Front, Self::TwoSided, Self::Cutout];
}

/// What moves the copies of a model, which is what their vertex shader reads.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum ModelMotion {
    /// Each copy has its matrix.
    Rest,
    /// Each copy has a matrix for itself and one for each bone.
    Posed,
    /// The forest of a biome scatters the copies.
    Scattered,
}

#[derive(Clone)]
struct ModelPipeline {
    surface: SurfacePipelines,
    shadow: ID3D12PipelineState,
}

/// The pipelines of the models.
#[derive(Clone)]
pub struct ModelPipelines {
    /// In the order of `ModelFaces::ALL`, for each `ModelMotion`.
    surfaces: [Vec<ModelPipeline>; 3],
    /// That of `ModelFaces::Billboard`: for copies that stand by their matrix, then for
    /// those that the forest scatters. Bones do not move a billboard.
    billboards: [ModelPipeline; 2],
    /// That of `ModelFaces::Voxels`, likewise. Bones do not move voxels.
    voxels: [ModelPipeline; 2],
    /// The transparent surfaces, for each `ModelMotion`: the weighted blend then the
    /// lists, each from outside then two-sided.
    glass: [[ID3D12PipelineState; 4]; 3],
}

impl ModelPipelines {
    pub fn surface(
        &self,
        faces: ModelFaces,
        motion: ModelMotion,
        pass: SurfacePass,
    ) -> &ID3D12PipelineState {
        self.get(faces, motion).surface.get(pass)
    }

    pub fn shadow(&self, faces: ModelFaces, motion: ModelMotion) -> &ID3D12PipelineState {
        &self.get(faces, motion).shadow
    }

    /// What draws a transparent surface, over the lit scene.
    pub fn glass(
        &self,
        motion: ModelMotion,
        layered: bool,
        two_sided: bool,
    ) -> &ID3D12PipelineState {
        &self.glass[motion as usize][2 * usize::from(layered) + usize::from(two_sided)]
    }

    fn get(&self, faces: ModelFaces, motion: ModelMotion) -> &ModelPipeline {
        match faces {
            ModelFaces::Billboard => {
                &self.billboards[usize::from(motion == ModelMotion::Scattered)]
            }
            ModelFaces::Voxels => &self.voxels[usize::from(motion == ModelMotion::Scattered)],
            _ => &self.surfaces[motion as usize][faces as usize],
        }
    }
}

#[derive(Clone)]
pub struct SceneryPipelines {
    /// Settles the trees on the ground.
    pub forest_root: ID3D12RootSignature,
    pub anchor_trees: ID3D12PipelineState,
    /// Culls the forest: counts the trees of each level, places the stands in the lists of the levels,
    /// then fills the lists.
    pub cull_root: ID3D12RootSignature,
    pub count_forest: ID3D12PipelineState,
    pub scan_forest: ID3D12PipelineState,
    pub scatter_forest: ID3D12PipelineState,
    /// Fills the draw commands of the materials of the model of a grove.
    pub parts_forest: ID3D12PipelineState,
    pub forest_draw: ID3D12CommandSignature,
    pub land: SurfacePipelines,
    pub lake: SurfacePipelines,
    /// The sea with its waves, which hides itself and writes what they moved.
    pub sea: ID3D12PipelineState,
    /// The lakes and rivers above the water level, shaded as the sea.
    pub inland: SurfacePipelines,
    pub range_shadow: ID3D12PipelineState,
    pub cloud_shadow: ID3D12PipelineState,
}

#[derive(Clone)]
pub struct TerrainGraphics {
    pub surface: SurfacePipelines,
    pub shadow: ID3D12PipelineState,
}

enum RasterFaces {
    TwoSided,
    Front,
}

#[derive(Clone, Copy)]
pub enum SurfacePass {
    Geometry,
    Depth,
    Wireframe,
}

/// Where the geometry variant of a surface writes.
#[derive(Clone, Copy, PartialEq)]
pub enum SurfaceTarget {
    GBuffer,
    /// The surface of the water, which is drawn over the scene without hiding it.
    Water,
}

#[derive(Clone)]
pub struct SurfacePipelines {
    geometry: ID3D12PipelineState,
    depth: ID3D12PipelineState,
    wireframe: ID3D12PipelineState,
}

impl SurfacePipelines {
    fn new(
        surface: D3D12_GRAPHICS_PIPELINE_STATE_DESC,
        target: SurfaceTarget,
        pixel: D3D12_SHADER_BYTECODE,
        create: impl Fn(
            D3D12_GRAPHICS_PIPELINE_STATE_DESC,
            D3D12_SHADER_BYTECODE,
        ) -> Result<ID3D12PipelineState>,
    ) -> Result<Self> {
        let mut depth = surface.clone();
        depth.NumRenderTargets = 0;
        depth.RTVFormats[0] = DXGI_FORMAT_UNKNOWN;

        let mut wireframe = surface.clone();
        wireframe.RasterizerState.FillMode = D3D12_FILL_MODE_WIREFRAME;
        // Bias the lines slightly toward the camera so they pass against their own surfaces.
        wireframe.RasterizerState.DepthBias = 2;
        wireframe.RasterizerState.SlopeScaledDepthBias = 1.0;
        wireframe.RasterizerState.DepthBiasClamp = 0.000025;
        wireframe.DepthStencilState.DepthWriteMask = D3D12_DEPTH_WRITE_MASK_ZERO;
        let blend = &mut wireframe.BlendState.RenderTarget[0];
        blend.BlendEnable = true.into();
        blend.SrcBlend = D3D12_BLEND_SRC_ALPHA;
        blend.DestBlend = D3D12_BLEND_INV_SRC_ALPHA;

        let mut geometry = surface;
        let formats = match target {
            SurfaceTarget::GBuffer => &GBUFFER_FORMATS[..],
            SurfaceTarget::Water => {
                geometry.DepthStencilState.DepthWriteMask = D3D12_DEPTH_WRITE_MASK_ZERO;
                &[WATER_FORMAT][..]
            }
        };
        geometry.NumRenderTargets = formats.len() as u32;
        geometry.RTVFormats[..formats.len()].copy_from_slice(formats);
        Ok(Self {
            geometry: create(geometry, pixel)?,
            depth: create(depth, Default::default())?,
            wireframe: create(wireframe, shader!("wireframe_ps"))?,
        })
    }

    pub fn get(&self, pass: SurfacePass) -> &ID3D12PipelineState {
        match pass {
            SurfacePass::Geometry => &self.geometry,
            SurfacePass::Depth => &self.depth,
            SurfacePass::Wireframe => &self.wireframe,
        }
    }
}

impl Pipelines {
    pub unsafe fn new(
        device: &ID3D12Device,
        grass_path: GrassPath,
    ) -> Result<(Self, ScenePipelines)> {
        let root = signature(device)?;
        let layout = [(s!("POSITION"), 0), (s!("NORMAL"), 12)].map(|(semantic, offset)| {
            D3D12_INPUT_ELEMENT_DESC {
                SemanticName: semantic,
                Format: DXGI_FORMAT_R32G32B32_FLOAT,
                AlignedByteOffset: offset,
                InputSlotClass: D3D12_INPUT_CLASSIFICATION_PER_VERTEX_DATA,
                ..Default::default()
            }
        });
        // The vertex of a model: the normal and the coordinates of a picture follow the
        // position.
        let model_layout = [
            (s!("POSITION"), 0, DXGI_FORMAT_R32G32B32_FLOAT),
            (s!("NORMAL"), 12, DXGI_FORMAT_R32G32B32_FLOAT),
            (s!("TEXCOORD"), 24, DXGI_FORMAT_R32G32_FLOAT),
        ]
        .map(|(semantic, offset, format)| D3D12_INPUT_ELEMENT_DESC {
            SemanticName: semantic,
            Format: format,
            AlignedByteOffset: offset,
            InputSlotClass: D3D12_INPUT_CLASSIFICATION_PER_VERTEX_DATA,
            ..Default::default()
        });
        let blend = D3D12_RENDER_TARGET_BLEND_DESC {
            SrcBlend: D3D12_BLEND_ONE,
            DestBlend: D3D12_BLEND_ZERO,
            BlendOp: D3D12_BLEND_OP_ADD,
            SrcBlendAlpha: D3D12_BLEND_ONE,
            DestBlendAlpha: D3D12_BLEND_ZERO,
            BlendOpAlpha: D3D12_BLEND_OP_ADD,
            LogicOp: D3D12_LOGIC_OP_NOOP,
            RenderTargetWriteMask: D3D12_COLOR_WRITE_ENABLE_ALL.0 as u8,
            ..Default::default()
        };
        let stencil = D3D12_DEPTH_STENCILOP_DESC {
            StencilFailOp: D3D12_STENCIL_OP_KEEP,
            StencilDepthFailOp: D3D12_STENCIL_OP_KEEP,
            StencilPassOp: D3D12_STENCIL_OP_KEEP,
            StencilFunc: D3D12_COMPARISON_FUNC_ALWAYS,
        };
        let states = |depth: bool, shadow: bool, format, faces| {
            let (cull_mode, front_counter_clockwise) = match faces {
                RasterFaces::TwoSided => (D3D12_CULL_MODE_NONE, false),
                RasterFaces::Front => (D3D12_CULL_MODE_BACK, true),
            };
            let mut desc = D3D12_GRAPHICS_PIPELINE_STATE_DESC {
                BlendState: D3D12_BLEND_DESC {
                    RenderTarget: [blend; 8],
                    ..Default::default()
                },
                RasterizerState: D3D12_RASTERIZER_DESC {
                    FillMode: D3D12_FILL_MODE_SOLID,
                    CullMode: cull_mode,
                    FrontCounterClockwise: front_counter_clockwise.into(),
                    DepthClipEnable: true.into(),
                    DepthBias: if shadow { 100 } else { 0 },
                    SlopeScaledDepthBias: if shadow { 1.25 } else { 0.0 },
                    ..Default::default()
                },
                DepthStencilState: D3D12_DEPTH_STENCIL_DESC {
                    DepthEnable: depth.into(),
                    DepthWriteMask: if depth {
                        D3D12_DEPTH_WRITE_MASK_ALL
                    } else {
                        D3D12_DEPTH_WRITE_MASK_ZERO
                    },
                    DepthFunc: if shadow {
                        D3D12_COMPARISON_FUNC_LESS_EQUAL
                    } else {
                        D3D12_COMPARISON_FUNC_GREATER_EQUAL
                    },
                    FrontFace: stencil,
                    BackFace: stencil,
                    ..Default::default()
                },
                SampleMask: u32::MAX,
                PrimitiveTopologyType: D3D12_PRIMITIVE_TOPOLOGY_TYPE_TRIANGLE,
                NumRenderTargets: (!shadow) as u32,
                DSVFormat: if depth {
                    DEPTH_FORMAT
                } else {
                    DXGI_FORMAT_UNKNOWN
                },
                SampleDesc: SAMPLE,
                ..Default::default()
            };
            desc.RTVFormats[0] = format;
            desc
        };
        let with_layout = |mut desc: D3D12_GRAPHICS_PIPELINE_STATE_DESC,
                           vs,
                           ps,
                           elements: &[D3D12_INPUT_ELEMENT_DESC]| {
            desc.pRootSignature = ManuallyDrop::new(Some(root.clone()));
            desc.VS = vs;
            desc.PS = ps;
            if !elements.is_empty() {
                desc.InputLayout = D3D12_INPUT_LAYOUT_DESC {
                    pInputElementDescs: elements.as_ptr(),
                    NumElements: elements.len() as u32,
                };
            }
            let result = device.CreateGraphicsPipelineState(&desc);
            ManuallyDrop::drop(&mut desc.pRootSignature);
            result
        };
        let graphics = |desc, vs, ps, vertex_buffer: bool| {
            with_layout(desc, vs, ps, if vertex_buffer { &layout[..] } else { &[] })
        };
        let sdr = graphics(
            states(false, false, SDR_FORMAT, RasterFaces::TwoSided),
            shader!("output_vs"),
            shader!("output_ps"),
            false,
        )?;
        let hdr = graphics(
            states(false, false, SCENE_FORMAT, RasterFaces::TwoSided),
            shader!("output_vs"),
            shader!("output_ps"),
            false,
        )?;
        let terrain = {
            let terrain_pipeline =
                |desc, pixel| graphics(desc, shader!("terrain_vs"), pixel, false);
            TerrainGraphics {
                surface: SurfacePipelines::new(
                    states(true, false, SCENE_FORMAT, RasterFaces::Front),
                    SurfaceTarget::GBuffer,
                    shader!("terrain_ps"),
                    terrain_pipeline,
                )?,
                shadow: terrain_pipeline(
                    states(true, true, DXGI_FORMAT_UNKNOWN, RasterFaces::Front),
                    Default::default(),
                )?,
            }
        };
        let grass = {
            let pipelines = |pixel, mesh: bool| {
                SurfacePipelines::new(
                    states(true, false, SCENE_FORMAT, RasterFaces::TwoSided),
                    SurfaceTarget::GBuffer,
                    pixel,
                    |desc, pixel| {
                        if mesh {
                            mesh_pipeline(device, &root, &desc, pixel)
                        } else {
                            graphics(desc, shader!("grass_vs"), pixel, false)
                        }
                    },
                )
            };
            let shading = |mesh| -> Result<GrassShading> {
                Ok(GrassShading {
                    plain: pipelines(shader!("grass_plain_ps"), mesh)?,
                    full: pipelines(shader!("grass_ps"), mesh)?,
                })
            };
            match grass_path {
                GrassPath::Mesh => Some(GrassPipeline::Mesh(shading(true)?)),
                GrassPath::Instanced => Some(GrassPipeline::Instanced(shading(false)?)),
                GrassPath::Auto | GrassPath::Off => None,
            }
        };
        let scenery = {
            let constants = |count| D3D12_ROOT_PARAMETER {
                ParameterType: D3D12_ROOT_PARAMETER_TYPE_32BIT_CONSTANTS,
                Anonymous: D3D12_ROOT_PARAMETER_0 {
                    Constants: D3D12_ROOT_CONSTANTS {
                        ShaderRegister: 1,
                        RegisterSpace: 0,
                        Num32BitValues: count,
                    },
                },
                ..Default::default()
            };
            let signature = |params: &[D3D12_ROOT_PARAMETER]| {
                serialize_signature(
                    device,
                    &D3D12_ROOT_SIGNATURE_DESC {
                        NumParameters: params.len() as u32,
                        pParameters: params.as_ptr(),
                        ..Default::default()
                    },
                )
            };
            // The anchoring reads the ground and moves the trees; its constants are the number
            // of trees and how deep they go into the ground.
            let forest_root = signature(&[
                root_descriptor(D3D12_ROOT_PARAMETER_TYPE_CBV, 0),
                terrain_surface_table(),
                root_descriptor(D3D12_ROOT_PARAMETER_TYPE_UAV, 0),
                constants(1),
            ])?;
            // The culling reads the stands, the trees and the materials of a model, and writes the
            // counts, the lists and the draw commands.
            let cull_root = signature(&[
                root_descriptor(D3D12_ROOT_PARAMETER_TYPE_CBV, 0),
                root_descriptor(D3D12_ROOT_PARAMETER_TYPE_SRV, 7),
                root_descriptor(D3D12_ROOT_PARAMETER_TYPE_SRV, 8),
                root_descriptor(D3D12_ROOT_PARAMETER_TYPE_UAV, 0),
                root_descriptor(D3D12_ROOT_PARAMETER_TYPE_UAV, 1),
                root_descriptor(D3D12_ROOT_PARAMETER_TYPE_UAV, 2),
                constants(FOREST_CONSTANTS),
                root_descriptor(D3D12_ROOT_PARAMETER_TYPE_SRV, 9),
            ])?;
            let compute = |root: &ID3D12RootSignature, entry| {
                let mut desc = D3D12_COMPUTE_PIPELINE_STATE_DESC {
                    pRootSignature: ManuallyDrop::new(Some(root.clone())),
                    CS: entry,
                    ..Default::default()
                };
                let state = device.CreateComputePipelineState(&desc);
                ManuallyDrop::drop(&mut desc.pRootSignature);
                state
            };
            let anchor_trees = compute(&forest_root, shader!("anchor_trees"));
            let count_forest = compute(&cull_root, shader!("count_forest"));
            let scan_forest = compute(&cull_root, shader!("scan_forest"));
            let scatter_forest = compute(&cull_root, shader!("scatter_forest"));
            let parts_forest = compute(&cull_root, shader!("parts_forest"));
            let surface = |vs, ps, faces, target| {
                SurfacePipelines::new(
                    states(true, false, SCENE_FORMAT, faces),
                    target,
                    ps,
                    |desc, pixel| graphics(desc, vs, pixel, true),
                )
            };
            SceneryPipelines {
                forest_root,
                anchor_trees: anchor_trees?,
                cull_root,
                count_forest: count_forest?,
                scan_forest: scan_forest?,
                scatter_forest: scatter_forest?,
                parts_forest: parts_forest?,
                forest_draw: instance_commands(device, &root, false)?,
                land: surface(
                    shader!("land_vs"),
                    shader!("land_ps"),
                    RasterFaces::Front,
                    SurfaceTarget::GBuffer,
                )?,
                lake: surface(
                    shader!("lake_vs"),
                    shader!("lake_ps"),
                    RasterFaces::Front,
                    SurfaceTarget::Water,
                )?,
                sea: {
                    let mut desc = states(true, false, WATER_FORMAT, RasterFaces::TwoSided);
                    desc.NumRenderTargets = 2;
                    desc.RTVFormats[1] = SEA_FORMAT;
                    // One square of the sea for each instance.
                    let square = D3D12_INPUT_ELEMENT_DESC {
                        SemanticName: s!("SQUARE"),
                        Format: DXGI_FORMAT_R32G32B32A32_FLOAT,
                        InputSlotClass: D3D12_INPUT_CLASSIFICATION_PER_INSTANCE_DATA,
                        InstanceDataStepRate: 1,
                        ..Default::default()
                    };
                    with_layout(desc, shader!("sea_vs"), shader!("sea_ps"), &[square])?
                },
                inland: SurfacePipelines::new(
                    states(true, false, SCENE_FORMAT, RasterFaces::Front),
                    SurfaceTarget::Water,
                    shader!("lake_ps"),
                    |desc, pixel| graphics(desc, shader!("inland_vs"), pixel, false),
                )?,
                range_shadow: graphics(
                    states(true, true, DXGI_FORMAT_UNKNOWN, RasterFaces::Front),
                    shader!("land_vs"),
                    Default::default(),
                    true,
                )?,
                cloud_shadow: graphics(
                    states(false, false, DXGI_FORMAT_R8_UNORM, RasterFaces::TwoSided),
                    shader!("output_vs"),
                    shader!("cloud_shadow_ps"),
                    false,
                )?,
            }
        };
        // The roads carry what their surface is instead of the coordinates of a picture, then
        // the section that they are lifted with.
        let road_layout = [
            model_layout[0],
            model_layout[1],
            D3D12_INPUT_ELEMENT_DESC {
                Format: DXGI_FORMAT_R32G32B32_FLOAT,
                ..model_layout[2]
            },
            D3D12_INPUT_ELEMENT_DESC {
                SemanticName: s!("SECTION"),
                Format: DXGI_FORMAT_R32_UINT,
                AlignedByteOffset: 36,
                ..model_layout[0]
            },
        ];
        let roads = SurfacePipelines::new(
            states(true, false, SCENE_FORMAT, RasterFaces::Front),
            SurfaceTarget::GBuffer,
            shader!("road_ps"),
            |desc, pixel| with_layout(desc, shader!("road_vs"), pixel, &road_layout),
        )?;
        let models = {
            // What moves the vertices comes from a buffer of its own.
            let second = |semantic, offset, format| D3D12_INPUT_ELEMENT_DESC {
                SemanticName: semantic,
                Format: format,
                InputSlot: 1,
                AlignedByteOffset: offset,
                ..model_layout[0]
            };
            let layout = [
                model_layout[0],
                model_layout[1],
                model_layout[2],
                second(s!("BONES"), 0, DXGI_FORMAT_R8G8B8A8_UINT),
                second(s!("WEIGHTS"), 4, DXGI_FORMAT_R8G8B8A8_UNORM),
            ];
            let states = |shadow: bool, faces: ModelFaces| {
                let format = if shadow {
                    DXGI_FORMAT_UNKNOWN
                } else {
                    SCENE_FORMAT
                };
                let mut desc = states(true, shadow, format, RasterFaces::Front);
                if !matches!(faces, ModelFaces::Front | ModelFaces::Voxels) {
                    // The pixel shader still tells the outside from the inside.
                    desc.RasterizerState.CullMode = D3D12_CULL_MODE_NONE;
                }
                desc
            };
            let build = |faces, vertex, (pixel, shadow_pixel), layout: &[_]| {
                Ok::<_, windows::core::Error>(ModelPipeline {
                    surface: SurfacePipelines::new(
                        states(false, faces),
                        SurfaceTarget::GBuffer,
                        pixel,
                        |desc, pixel| with_layout(desc, vertex, pixel, layout),
                    )?,
                    shadow: with_layout(states(true, faces), vertex, shadow_pixel, layout)?,
                })
            };
            let pipeline = |faces, motion| {
                let (vertex, layout) = match motion {
                    ModelMotion::Rest => (shader!("model_vs"), &layout[..3]),
                    ModelMotion::Posed => (shader!("model_posed_vs"), &layout[..]),
                    ModelMotion::Scattered => (shader!("model_scattered_vs"), &layout[..3]),
                };
                let pixels = if faces == ModelFaces::Cutout {
                    (shader!("model_cutout_ps"), shader!("model_shadow_ps"))
                } else {
                    (shader!("model_ps"), Default::default())
                };
                build(faces, vertex, pixels, layout)
            };
            let all = |motion| -> Result<Vec<_>> {
                (ModelFaces::ALL.into_iter())
                    .map(|faces| pipeline(faces, motion))
                    .collect()
            };
            let billboard = |vertex| {
                build(
                    ModelFaces::Billboard,
                    vertex,
                    (shader!("model_billboard_ps"), shader!("model_shadow_ps")),
                    &layout[..3],
                )
            };
            let voxels = |vertex| {
                build(
                    ModelFaces::Voxels,
                    vertex,
                    (shader!("model_voxel_ps"), shader!("model_voxel_shadow_ps")),
                    &layout[..3],
                )
            };
            // Hidden by the scene, whose depth they leave, and blended into both targets
            // at once: a sum, and the share that each leaves of what is behind it.
            let glass = |motion, pixel, two_sided| {
                let (vertex, layout) = match motion {
                    ModelMotion::Rest => (shader!("model_vs"), &layout[..3]),
                    ModelMotion::Posed => (shader!("model_posed_vs"), &layout[..]),
                    ModelMotion::Scattered => (shader!("model_scattered_vs"), &layout[..3]),
                };
                let faces = if two_sided {
                    ModelFaces::TwoSided
                } else {
                    ModelFaces::Front
                };
                let mut desc = states(false, faces);
                desc.DepthStencilState.DepthWriteMask = D3D12_DEPTH_WRITE_MASK_ZERO;
                desc.NumRenderTargets = WEIGHTED_FORMATS.len() as u32;
                desc.RTVFormats[..WEIGHTED_FORMATS.len()].copy_from_slice(&WEIGHTED_FORMATS);
                desc.BlendState.IndependentBlendEnable = true.into();
                let [sum, cover, ..] = &mut desc.BlendState.RenderTarget;
                sum.BlendEnable = true.into();
                sum.DestBlend = D3D12_BLEND_ONE;
                sum.DestBlendAlpha = D3D12_BLEND_ONE;
                cover.BlendEnable = true.into();
                cover.SrcBlend = D3D12_BLEND_ZERO;
                cover.DestBlend = D3D12_BLEND_INV_SRC_COLOR;
                cover.SrcBlendAlpha = D3D12_BLEND_ZERO;
                cover.DestBlendAlpha = D3D12_BLEND_ONE;
                with_layout(desc, vertex, pixel, layout)
            };
            let all_glass = |motion| -> Result<[ID3D12PipelineState; 4]> {
                Ok([
                    glass(motion, shader!("model_glass_ps"), false)?,
                    glass(motion, shader!("model_glass_ps"), true)?,
                    glass(motion, shader!("model_glass_layered_ps"), false)?,
                    glass(motion, shader!("model_glass_layered_ps"), true)?,
                ])
            };
            ModelPipelines {
                glass: [
                    all_glass(ModelMotion::Rest)?,
                    all_glass(ModelMotion::Posed)?,
                    all_glass(ModelMotion::Scattered)?,
                ],
                voxels: [
                    voxels(shader!("model_voxel_vs"))?,
                    voxels(shader!("model_voxel_scattered_vs"))?,
                ],
                billboards: [
                    billboard(shader!("model_billboard_vs"))?,
                    billboard(shader!("model_billboard_scattered_vs"))?,
                ],
                surfaces: [
                    all(ModelMotion::Rest)?,
                    all(ModelMotion::Posed)?,
                    all(ModelMotion::Scattered)?,
                ],
            }
        };
        let scene_pipelines = ScenePipelines {
            models,
            grass,
            terrain,
            scenery,
            roads,
        };
        let lighting = graphics(
            states(false, false, SCENE_FORMAT, RasterFaces::TwoSided),
            shader!("output_vs"),
            shader!("deferred_ps"),
            false,
        )?;
        let horizon_table = graphics(
            states(false, false, SCENE_FORMAT, RasterFaces::TwoSided),
            shader!("output_vs"),
            shader!("horizon_table_ps"),
            false,
        )?;
        // The clouds and how far the march of each texel went.
        let mut picture = states(false, false, SCENE_FORMAT, RasterFaces::TwoSided);
        picture.NumRenderTargets = 2;
        picture.RTVFormats[1] = CLOUD_LIMIT_FORMAT;
        let clouds = graphics(
            picture.clone(),
            shader!("output_vs"),
            shader!("clouds_ps"),
            false,
        )?;
        let clouds_reuse = graphics(
            picture,
            shader!("output_vs"),
            shader!("clouds_reuse_ps"),
            false,
        )?;
        let mut marched = states(false, false, SCENE_FORMAT, RasterFaces::TwoSided);
        marched.NumRenderTargets = 2;
        marched.RTVFormats[1] = CLOUD_DISTANCE_FORMAT;
        let clouds_fresh = graphics(
            marched,
            shader!("output_vs"),
            shader!("clouds_fresh_ps"),
            false,
        )?;
        let god_rays_march = graphics(
            states(false, false, SCENE_FORMAT, RasterFaces::TwoSided),
            shader!("output_vs"),
            shader!("god_rays_march_ps"),
            false,
        )?;
        // The scene is scaled by the alpha that the pass writes, then its light added.
        let mut over = states(false, false, SCENE_FORMAT, RasterFaces::TwoSided);
        let target = &mut over.BlendState.RenderTarget[0];
        target.BlendEnable = true.into();
        target.DestBlend = D3D12_BLEND_SRC_ALPHA;
        target.SrcBlendAlpha = D3D12_BLEND_ZERO;
        target.DestBlendAlpha = D3D12_BLEND_ONE;
        let god_rays = graphics(over, shader!("output_vs"), shader!("god_rays_ps"), false)?;
        let bloom_down = graphics(
            states(false, false, SCENE_FORMAT, RasterFaces::TwoSided),
            shader!("output_vs"),
            shader!("bloom_down_ps"),
            false,
        )?;
        let mut added = states(false, false, SCENE_FORMAT, RasterFaces::TwoSided);
        added.BlendState.RenderTarget[0].BlendEnable = true.into();
        added.BlendState.RenderTarget[0].DestBlend = D3D12_BLEND_ONE;
        added.BlendState.RenderTarget[0].DestBlendAlpha = D3D12_BLEND_ONE;
        let bloom_up = graphics(added, shader!("output_vs"), shader!("bloom_up_ps"), false)?;
        // The water pass writes the whole colour of the water pixels it covers.
        let water_pass = graphics(
            states(false, false, SCENE_FORMAT, RasterFaces::TwoSided),
            shader!("output_vs"),
            shader!("water_ps"),
            false,
        )?;
        let dof_root = dof_signature(device)?;
        // A pass of the depth of field, laid over its target by its alpha if `over`.
        let dof_pass = |pixel, format, over: bool| -> Result<ID3D12PipelineState> {
            let mut desc = states(false, false, format, RasterFaces::TwoSided);
            if over {
                let target = &mut desc.BlendState.RenderTarget[0];
                target.BlendEnable = true.into();
                target.SrcBlend = D3D12_BLEND_SRC_ALPHA;
                target.DestBlend = D3D12_BLEND_INV_SRC_ALPHA;
                target.SrcBlendAlpha = D3D12_BLEND_ZERO;
                target.DestBlendAlpha = D3D12_BLEND_ONE;
            }
            desc.pRootSignature = ManuallyDrop::new(Some(dof_root.clone()));
            desc.VS = shader!("output_vs");
            desc.PS = pixel;
            let result = device.CreateGraphicsPipelineState(&desc);
            ManuallyDrop::drop(&mut desc.pRootSignature);
            result
        };
        let prefilter = dof_pass(shader!("dof_prefilter_ps"), SCENE_FORMAT, false)?;
        let gather = dof_pass(shader!("dof_gather_ps"), SCENE_FORMAT, false)?;
        let tent = dof_pass(shader!("dof_tent_ps"), SCENE_FORMAT, false)?;
        let composite = dof_pass(shader!("dof_composite_ps"), SCENE_FORMAT, true)?;
        let dof = DofPipelines {
            root: dof_root,
            prefilter,
            gather,
            tent,
            composite,
        };
        // The transparent surfaces over the scene, `color + scene * alpha`, and the mask of
        // the upscaling.
        let ocean = OceanPipelines::new(device)?;
        let resolve_root = resolve_signature(device)?;
        let resolve_pass = |pixel| -> Result<ID3D12PipelineState> {
            let mut desc = states(false, false, SCENE_FORMAT, RasterFaces::TwoSided);
            desc.NumRenderTargets = 2;
            desc.RTVFormats[1] = REACTIVE_FORMAT;
            desc.BlendState.IndependentBlendEnable = true.into();
            let target = &mut desc.BlendState.RenderTarget[0];
            target.BlendEnable = true.into();
            target.DestBlend = D3D12_BLEND_SRC_ALPHA;
            target.SrcBlendAlpha = D3D12_BLEND_ZERO;
            target.DestBlendAlpha = D3D12_BLEND_ONE;
            desc.pRootSignature = ManuallyDrop::new(Some(resolve_root.clone()));
            desc.VS = shader!("output_vs");
            desc.PS = pixel;
            let result = device.CreateGraphicsPipelineState(&desc);
            ManuallyDrop::drop(&mut desc.pRootSignature);
            result
        };
        let weighted = resolve_pass(shader!("transparency_weighted_ps"))?;
        let layered = resolve_pass(shader!("transparency_layered_ps"))?;
        let resolve = ResolvePipelines {
            root: resolve_root,
            weighted,
            layered,
        };
        // Lines of the editor's guides: alpha blended, and tested against the depth of
        // the scene, which they write.
        let blended = |depth, format| {
            let mut desc = states(depth, false, format, RasterFaces::TwoSided);
            let target = &mut desc.BlendState.RenderTarget[0];
            target.BlendEnable = true.into();
            target.SrcBlend = D3D12_BLEND_SRC_ALPHA;
            target.DestBlend = D3D12_BLEND_INV_SRC_ALPHA;
            desc
        };
        let guides = |format| {
            with_layout(
                blended(true, format),
                shader!("guide_vs"),
                shader!("guide_ps"),
                &crate::renderer::guide_layout(),
            )
        };
        let guides_sdr = guides(SDR_FORMAT)?;
        let guides_hdr = guides(SCENE_FORMAT)?;
        // Their shader compares them with the depth of the ground alone.
        let road_marks = |format| {
            graphics(
                blended(false, format),
                shader!("guide_road_vs"),
                shader!("guide_road_ps"),
                false,
            )
        };
        let road_marks_sdr = road_marks(SDR_FORMAT)?;
        let road_marks_hdr = road_marks(SCENE_FORMAT)?;
        Ok((
            Self {
                root,
                guides_sdr,
                guides_hdr,
                road_marks_sdr,
                road_marks_hdr,
                sdr,
                hdr,
                lighting,
                clouds,
                clouds_fresh,
                clouds_reuse,
                horizon_table,
                god_rays_march,
                god_rays,
                water_pass,
                bloom_down,
                bloom_up,
                dof,
                resolve,
                ocean,
            },
            scene_pipelines,
        ))
    }
}
