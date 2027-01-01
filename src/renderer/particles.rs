//! The particles of the effects on the GPU (`shaders/particles.hlsl`). All of them share
//! one buffer. Each emitter of each effect that is near enough has a ring of slots of its
//! own in it, which a dispatch gives birth to and moves, and which is drawn as quads: in
//! one draw from the far ones to the near ones while some of them cover what is behind,
//! else in one draw for each emitter. The CPU counts the births and says where the
//! emitters are; it never reads a particle back. What an effect is comes from
//! `crate::vfx`.

mod pictures;

use self::pictures::Pictures;
use super::layout::{
    CLOUD_SHADOW_SRV, DEPTH_SRV, HORIZON_SRV, PARTICLE_PICTURES, PARTICLE_SHADOW_FORMAT, SHADOW_SRV,
};
use crate::{
    gpu::{
        buffer, buffer_with_flags, drew, label, transition, uav_barrier, upload, Descriptors,
        DEPTH_FORMAT, SAMPLE, SCENE_FORMAT, SRV, UAV,
    },
    pipeline::{
        root_descriptor, serialize_signature, shader, terrain_surface_table, REACTIVE_FORMAT,
    },
    profiler::memory::Category,
    scene::Frame,
    terrain::Terrain,
    textures::TextureFiles,
    vfx::{
        self, Blend, Clock, Collision, Effect, Emitter, Facing, Field, FieldKind, ShapeKind, Space,
        Sprite, Tuning, CURVE_SAMPLES, MAX_FIELDS,
    },
};
use glam::{Mat4, Vec2, Vec3};
use std::{collections::HashMap, mem::ManuallyDrop, sync::Arc};
use windows::{
    core::Result,
    Win32::Graphics::{
        Direct3D::{D3D_PRIMITIVE_TOPOLOGY_TRIANGLELIST, D3D_PRIMITIVE_TOPOLOGY_TRIANGLESTRIP},
        Direct3D12::*,
        Dxgi::Common::DXGI_FORMAT_UNKNOWN,
    },
};

/// The particles that the buffer holds for all the emitters together.
const BUDGET: u32 = 1 << 20;
/// The emitters of all the effects that are moved and drawn in one frame.
const MAX_LIVE_EMITTERS: usize = 256;
/// The bytes of a `Particle` of the shader.
const PARTICLE_BYTES: u64 = 48;
/// The threads of a group of `particle_simulate`, `particle_keys`, `particle_pad` and
/// `particle_sort_pass`.
const GROUP: u32 = 64;
/// The most particles that are sorted. With more of them drawn, each emitter is drawn
/// apart, the far effects first.
const SORT_LIMIT: u32 = 1 << 17;
/// The entries that a group sorts in its own memory, as `BLOCK` of the shader.
const BLOCK: u32 = 1024;
/// The bytes of an `Entry` of the shader.
const ENTRY_BYTES: u64 = 8;
/// The bytes of a `Field` of the shader.
const FIELD_BYTES: u64 = size_of::<FieldData>() as u64;

// The parameters of the root signature.
const FRAME_ROOT: u32 = 0;
const EMITTER_ROOT: u32 = 1;
const GIVEN_ROOT: u32 = 2;
const PARTICLES_ROOT: u32 = 3;
const SLOTS_ROOT: u32 = 4;
const KEYS_ROOT: u32 = 5;
const EMITTERS_ROOT: u32 = 6;
const ORDER_ROOT: u32 = 7;
const SHADOWS_ROOT: u32 = 8;
const CLOUD_SHADOW_ROOT: u32 = 9;
const HORIZON_ROOT: u32 = 10;
const DEPTH_ROOT: u32 = 11;
const GROUND_ROOT: u32 = 12;
const PICTURES_ROOT: u32 = 13;
const FIELDS_ROOT: u32 = 14;
const PARENT_ROOT: u32 = 15;

/// An effect that an entity plays, in one frame.
#[derive(Clone)]
pub struct EffectInstance {
    /// Tells it from the others, for its particles to stay from one frame to the next.
    pub key: u64,
    pub effect: Arc<Effect>,
    pub transform: Mat4,
    pub seed: u32,
    /// A change of it starts the effect over.
    pub restarts: u32,
    pub paused: bool,
    /// Whether it is run ahead by the warm-up of its effect when it starts.
    pub warm: bool,
    /// What the entity makes of the settings that the effect exposes.
    pub tuning: Tuning,
}

/// What a frame shows of the effects.
#[derive(Clone, Copy, Default)]
pub struct EffectFrame<'a> {
    pub instances: &'a [EffectInstance],
    /// How far the particles move in this frame.
    pub seconds: f32,
    /// The ground wind of the map, in metres per second along x and z.
    pub wind: [f32; 2],
    /// What moves the particles around, of which the first `MAX_FIELDS` count.
    pub fields: &'a [Field],
    /// Where the textures that emitters name are.
    pub textures: Option<&'a TextureFiles>,
}

/// What of a world the particles of a frame are moved and drawn with.
pub(super) struct Surroundings<'a> {
    pub frame: &'a Frame,
    /// Where the constants of the frame are.
    pub constants: u64,
    pub heap: &'a Descriptors,
    pub terrain: &'a Terrain,
    /// The view projection of the frame whose depth `DEPTH_SRV` holds, readable by
    /// compute shaders, if it holds one: what particles collide with.
    pub seen: Option<[f32; 16]>,
}

/// As the cbuffer `Emitter` of the shader.
#[repr(C, align(256))]
#[derive(Clone, Copy, Default)]
struct EmitterConstants {
    world: [[f32; 4]; 3],
    births: [u32; 4],
    kind: [u32; 4],
    timing: [f32; 4],
    shape: [f32; 4],
    direction: [f32; 4],
    ranges: [f32; 4],
    sizes: [f32; 4],
    motion: [f32; 4],
    look: [f32; 4],
    picture: [u32; 4],
    flipbook: [f32; 4],
    colors: [[f32; 4]; CURVE_SAMPLES],
    growth: [[f32; 4]; CURVE_SAMPLES / 4],
    moved: [[f32; 4]; 3],
    path: [f32; 4],
    carried: [f32; 4],
    spins: [[f32; 4]; CURVE_SAMPLES / 4],
    spare: [[f32; 4]; 5],
    /// The camera of the depth that particles collide with, and its inverse.
    seen: [f32; 16],
    unseen: [f32; 16],
    room: [[f32; 4]; 8],
}

/// As `Field` of the shader.
#[repr(C)]
#[derive(Clone, Copy)]
struct FieldData {
    /// Where it is, then its radius.
    place: [f32; 4],
    /// Its axis, then its strength.
    axis: [f32; 4],
    kind: [u32; 4],
}

impl FieldData {
    fn of(field: &Field) -> Self {
        let [x, y, z] = field.at.to_array();
        let [across, up, along] = field.axis.to_array();
        let kind = match field.kind {
            FieldKind::Wind => 0,
            FieldKind::Vortex => 1,
            FieldKind::Pull => 2,
        };
        Self {
            place: [x, y, z, field.radius_m.max(0.01)],
            axis: [across, up, along, field.strength],
            kind: [kind, 0, 0, 0],
        }
    }
}

const CONSTANTS_BYTES: u64 = size_of::<EmitterConstants>() as u64;
const _: () = assert!(CONSTANTS_BYTES == 1024);

/// What an emitter of an entity keeps from one frame to the next.
struct Live {
    /// Its slots in the buffer.
    base: u32,
    capacity: u32,
    /// The slot of its next birth, and the number of that birth.
    head: u32,
    born: u32,
    clock: Clock,
    restarts: u32,
    /// Where the entity was in the last frame.
    transform: Mat4,
    /// How fast it has been going, which says how far behind it particles may be.
    speed: f32,
}

/// The farthest that an entity goes in one frame without it being a jump, in metres.
const JUMP_M: f32 = 30.0;

/// How an entity moved since the last frame, as an emitter of it sees it.
struct Movement {
    /// From where the emitter is to where it was.
    back: Vec3,
    /// What takes a point that moved with the entity from then to now.
    delta: Mat4,
}

impl Movement {
    fn between(before: Mat4, now: Mat4, offset: Vec3) -> Self {
        let back = before.transform_point3(offset) - now.transform_point3(offset);
        let delta = if before == now {
            Mat4::IDENTITY
        } else {
            now * before.inverse()
        };
        Self { back, delta }
    }
}

/// What one emitter does in the frame that is being recorded.
struct Work {
    base: u32,
    capacity: u32,
    simulate: bool,
    draw: bool,
    /// Whether its particles cover what is behind them, so that their order shows.
    covers: bool,
    /// Whether they are rocks, which `draw_solid` draws and `draw` does not.
    solid: bool,
    /// Whether `draw_shadows` draws them.
    shades: bool,
    /// For one born from the deaths of another: the key of that one, and its first slot
    /// once every emitter has its own.
    parent: Option<(u64, usize)>,
    parent_base: u32,
}

/// The first of `size` free slots between those that are `taken`.
fn room(taken: &mut [(u32, u32)], size: u32, budget: u32) -> Option<u32> {
    taken.sort_unstable();
    let mut at = 0;
    for &(base, count) in taken.iter() {
        if base - at >= size {
            break;
        }
        at = base + count;
    }
    (budget - at >= size).then_some(at)
}

struct Pipelines {
    simulate: ID3D12PipelineState,
    keys: ID3D12PipelineState,
    pad: ID3D12PipelineState,
    sort_block: ID3D12PipelineState,
    sort_merge: ID3D12PipelineState,
    sort_pass: ID3D12PipelineState,
    draw: ID3D12PipelineState,
    /// That of the emitters of `Facing::Solid`.
    debris: ID3D12PipelineState,
    /// The particles seen from the Sun, into the map of their shadows.
    shadow: ID3D12PipelineState,
}

/// A buffer of the GPU that compute shaders write and the draw reads, made when it is
/// first needed.
type Written = Option<ID3D12Resource>;

pub(super) struct Particles {
    root: ID3D12RootSignature,
    pipelines: Pipelines,
    /// The constants of the emitters of each frame slot.
    constants: Vec<ID3D12Resource>,
    /// The force fields of each frame slot.
    fields: Vec<ID3D12Resource>,
    /// The slots of all the particles.
    slots: Written,
    /// The order of the draw.
    order: Written,
    /// The entries of the order that the frame draws; 0 while it draws none by it.
    sorted: u32,
    /// By the key of the instance and the place of the emitter in its effect.
    live: HashMap<(u64, usize), Live>,
    work: Vec<Work>,
    pictures: Pictures,
}

unsafe fn signature(device: &ID3D12Device) -> Result<ID3D12RootSignature> {
    let range = |register: u32, space: u32, count: u32, offset: u32| D3D12_DESCRIPTOR_RANGE {
        RangeType: D3D12_DESCRIPTOR_RANGE_TYPE_SRV,
        NumDescriptors: count,
        BaseShaderRegister: register,
        RegisterSpace: space,
        OffsetInDescriptorsFromTableStart: offset,
    };
    // The shadow cascades, then the shadow map of what moves.
    let shadows = [range(1, 0, 1, 0), range(20, 0, 1, 1)];
    let cloud_shadow = [range(15, 0, 1, 0)];
    let horizon = [range(21, 0, 1, 0)];
    let depth = [range(2, 2, 1, 0)];
    let pictures = [range(0, 1, PARTICLE_PICTURES as u32, 0)];
    let table = |ranges: &[D3D12_DESCRIPTOR_RANGE], visibility| D3D12_ROOT_PARAMETER {
        ParameterType: D3D12_ROOT_PARAMETER_TYPE_DESCRIPTOR_TABLE,
        ShaderVisibility: visibility,
        Anonymous: D3D12_ROOT_PARAMETER_0 {
            DescriptorTable: D3D12_ROOT_DESCRIPTOR_TABLE {
                NumDescriptorRanges: ranges.len() as u32,
                pDescriptorRanges: ranges.as_ptr(),
            },
        },
    };
    let in_space = |kind, register, space| D3D12_ROOT_PARAMETER {
        Anonymous: D3D12_ROOT_PARAMETER_0 {
            Descriptor: D3D12_ROOT_DESCRIPTOR {
                ShaderRegister: register,
                RegisterSpace: space,
            },
        },
        ..root_descriptor(kind, register)
    };
    let given = D3D12_ROOT_PARAMETER {
        ParameterType: D3D12_ROOT_PARAMETER_TYPE_32BIT_CONSTANTS,
        ShaderVisibility: D3D12_SHADER_VISIBILITY_ALL,
        Anonymous: D3D12_ROOT_PARAMETER_0 {
            Constants: D3D12_ROOT_CONSTANTS {
                ShaderRegister: 2,
                RegisterSpace: 0,
                Num32BitValues: 4,
            },
        },
    };
    let all = D3D12_SHADER_VISIBILITY_ALL;
    let pixel = D3D12_SHADER_VISIBILITY_PIXEL;
    // In the order of the `_ROOT` constants.
    let params = [
        root_descriptor(D3D12_ROOT_PARAMETER_TYPE_CBV, 0),
        root_descriptor(D3D12_ROOT_PARAMETER_TYPE_CBV, 1),
        given,
        in_space(D3D12_ROOT_PARAMETER_TYPE_SRV, 0, 2),
        root_descriptor(D3D12_ROOT_PARAMETER_TYPE_UAV, 0),
        root_descriptor(D3D12_ROOT_PARAMETER_TYPE_UAV, 1),
        in_space(D3D12_ROOT_PARAMETER_TYPE_SRV, 1, 2),
        in_space(D3D12_ROOT_PARAMETER_TYPE_SRV, 3, 2),
        table(&shadows, all),
        table(&cloud_shadow, all),
        table(&horizon, all),
        table(&depth, all),
        terrain_surface_table(),
        table(&pictures, pixel),
        in_space(D3D12_ROOT_PARAMETER_TYPE_SRV, 4, 2),
        root_descriptor(D3D12_ROOT_PARAMETER_TYPE_UAV, 2),
    ];
    // Those that the lighting and the ground take, as the root signature of the scene
    // has them, then that of the textures of the particles.
    let shadow_sampler = D3D12_STATIC_SAMPLER_DESC {
        Filter: D3D12_FILTER_COMPARISON_MIN_MAG_LINEAR_MIP_POINT,
        AddressU: D3D12_TEXTURE_ADDRESS_MODE_BORDER,
        AddressV: D3D12_TEXTURE_ADDRESS_MODE_BORDER,
        AddressW: D3D12_TEXTURE_ADDRESS_MODE_BORDER,
        BorderColor: D3D12_STATIC_BORDER_COLOR_OPAQUE_WHITE,
        ComparisonFunc: D3D12_COMPARISON_FUNC_LESS_EQUAL,
        MaxAnisotropy: 1,
        ShaderVisibility: all,
        ..Default::default()
    };
    let cloud_sampler = D3D12_STATIC_SAMPLER_DESC {
        Filter: D3D12_FILTER_MIN_MAG_MIP_LINEAR,
        AddressU: D3D12_TEXTURE_ADDRESS_MODE_WRAP,
        AddressV: D3D12_TEXTURE_ADDRESS_MODE_WRAP,
        AddressW: D3D12_TEXTURE_ADDRESS_MODE_WRAP,
        ComparisonFunc: D3D12_COMPARISON_FUNC_ALWAYS,
        MaxAnisotropy: 1,
        MaxLOD: f32::MAX,
        ShaderRegister: 2,
        ShaderVisibility: all,
        ..Default::default()
    };
    let ground_sampler = D3D12_STATIC_SAMPLER_DESC {
        Filter: D3D12_FILTER_ANISOTROPIC,
        AddressU: D3D12_TEXTURE_ADDRESS_MODE_CLAMP,
        AddressV: D3D12_TEXTURE_ADDRESS_MODE_CLAMP,
        AddressW: D3D12_TEXTURE_ADDRESS_MODE_CLAMP,
        MaxAnisotropy: D3D12_MAX_MAXANISOTROPY,
        ShaderRegister: 3,
        ..cloud_sampler
    };
    let picture_sampler = D3D12_STATIC_SAMPLER_DESC {
        Filter: D3D12_FILTER_MIN_MAG_MIP_LINEAR,
        MaxAnisotropy: 1,
        ShaderRegister: 0,
        RegisterSpace: 1,
        ShaderVisibility: pixel,
        ..ground_sampler
    };
    let samplers = [
        shadow_sampler,
        cloud_sampler,
        ground_sampler,
        picture_sampler,
    ];
    serialize_signature(
        device,
        &D3D12_ROOT_SIGNATURE_DESC {
            NumParameters: params.len() as u32,
            pParameters: params.as_ptr(),
            NumStaticSamplers: samplers.len() as u32,
            pStaticSamplers: samplers.as_ptr(),
            ..Default::default()
        },
    )
}

unsafe fn pipelines(device: &ID3D12Device, root: &ID3D12RootSignature) -> Result<Pipelines> {
    let compute = |code: D3D12_SHADER_BYTECODE| {
        let mut desc = D3D12_COMPUTE_PIPELINE_STATE_DESC {
            pRootSignature: ManuallyDrop::new(Some(root.clone())),
            CS: code,
            ..Default::default()
        };
        let made: Result<ID3D12PipelineState> = device.CreateComputePipelineState(&desc);
        ManuallyDrop::drop(&mut desc.pRootSignature);
        made
    };

    // The colour is premultiplied by what it covers, so that one blend draws both what
    // adds its light and what covers.
    let color = D3D12_RENDER_TARGET_BLEND_DESC {
        BlendEnable: true.into(),
        SrcBlend: D3D12_BLEND_ONE,
        DestBlend: D3D12_BLEND_INV_SRC_ALPHA,
        BlendOp: D3D12_BLEND_OP_ADD,
        SrcBlendAlpha: D3D12_BLEND_ONE,
        DestBlendAlpha: D3D12_BLEND_INV_SRC_ALPHA,
        BlendOpAlpha: D3D12_BLEND_OP_ADD,
        LogicOp: D3D12_LOGIC_OP_NOOP,
        RenderTargetWriteMask: D3D12_COLOR_WRITE_ENABLE_ALL.0 as u8,
        ..Default::default()
    };
    // The mask of the upscaling keeps the largest of what is written to it.
    let reactive = D3D12_RENDER_TARGET_BLEND_DESC {
        DestBlend: D3D12_BLEND_ONE,
        BlendOp: D3D12_BLEND_OP_MAX,
        DestBlendAlpha: D3D12_BLEND_ONE,
        BlendOpAlpha: D3D12_BLEND_OP_MAX,
        ..color
    };
    let mut blends = [color; 8];
    blends[1] = reactive;
    let stencil = D3D12_DEPTH_STENCILOP_DESC {
        StencilFailOp: D3D12_STENCIL_OP_KEEP,
        StencilDepthFailOp: D3D12_STENCIL_OP_KEEP,
        StencilPassOp: D3D12_STENCIL_OP_KEEP,
        StencilFunc: D3D12_COMPARISON_FUNC_ALWAYS,
    };
    let mut desc = D3D12_GRAPHICS_PIPELINE_STATE_DESC {
        pRootSignature: ManuallyDrop::new(Some(root.clone())),
        VS: shader!("particle_vs"),
        PS: shader!("particle_ps"),
        BlendState: D3D12_BLEND_DESC {
            IndependentBlendEnable: true.into(),
            RenderTarget: blends,
            ..Default::default()
        },
        RasterizerState: D3D12_RASTERIZER_DESC {
            FillMode: D3D12_FILL_MODE_SOLID,
            CullMode: D3D12_CULL_MODE_NONE,
            DepthClipEnable: true.into(),
            ..Default::default()
        },
        // What stands in front hides a particle, which hides nothing itself.
        DepthStencilState: D3D12_DEPTH_STENCIL_DESC {
            DepthEnable: true.into(),
            DepthWriteMask: D3D12_DEPTH_WRITE_MASK_ZERO,
            DepthFunc: D3D12_COMPARISON_FUNC_GREATER_EQUAL,
            FrontFace: stencil,
            BackFace: stencil,
            ..Default::default()
        },
        SampleMask: u32::MAX,
        PrimitiveTopologyType: D3D12_PRIMITIVE_TOPOLOGY_TYPE_TRIANGLE,
        NumRenderTargets: 2,
        DSVFormat: DEPTH_FORMAT,
        SampleDesc: SAMPLE,
        ..Default::default()
    };
    desc.RTVFormats[0] = SCENE_FORMAT;
    desc.RTVFormats[1] = REACTIVE_FORMAT;
    let draw = device.CreateGraphicsPipelineState(&desc);
    // Rocks hide what is behind them, each other too.
    desc.VS = shader!("debris_vs");
    desc.PS = shader!("debris_ps");
    desc.DepthStencilState.DepthWriteMask = D3D12_DEPTH_WRITE_MASK_ALL;
    let debris = device.CreateGraphicsPipelineState(&desc);
    // The map of the shadows multiplies what each particle lets through, and keeps in its
    // alpha the depth that is the nearest to the Sun, whatever their order.
    let cast = D3D12_RENDER_TARGET_BLEND_DESC {
        SrcBlend: D3D12_BLEND_ZERO,
        DestBlend: D3D12_BLEND_SRC_COLOR,
        DestBlendAlpha: D3D12_BLEND_ONE,
        BlendOpAlpha: D3D12_BLEND_OP_MIN,
        ..color
    };
    desc.VS = shader!("particle_shadow_vs");
    desc.PS = shader!("particle_shadow_ps");
    desc.BlendState = D3D12_BLEND_DESC {
        RenderTarget: [cast; 8],
        ..Default::default()
    };
    desc.DepthStencilState = D3D12_DEPTH_STENCIL_DESC::default();
    desc.DSVFormat = DXGI_FORMAT_UNKNOWN;
    desc.NumRenderTargets = 1;
    desc.RTVFormats = Default::default();
    desc.RTVFormats[0] = PARTICLE_SHADOW_FORMAT;
    let shadow = device.CreateGraphicsPipelineState(&desc);
    ManuallyDrop::drop(&mut desc.pRootSignature);
    Ok(Pipelines {
        simulate: compute(shader!("particle_simulate"))?,
        keys: compute(shader!("particle_keys"))?,
        pad: compute(shader!("particle_pad"))?,
        sort_block: compute(shader!("particle_sort_block"))?,
        sort_merge: compute(shader!("particle_sort_merge"))?,
        sort_pass: compute(shader!("particle_sort_pass"))?,
        draw: draw?,
        debris: debris?,
        shadow: shadow?,
    })
}

/// The buffer of `written`, made of `bytes` if it is not yet, in the state to be written.
unsafe fn writable(
    device: &ID3D12Device,
    list: &ID3D12GraphicsCommandList,
    written: &mut Written,
    bytes: u64,
    name: &str,
) -> Result<ID3D12Resource> {
    let (resource, before) = match written {
        Some(resource) => (resource.clone(), SRV),
        None => {
            let made = buffer_with_flags(
                device,
                bytes,
                D3D12_HEAP_TYPE_DEFAULT,
                D3D12_RESOURCE_STATE_COMMON,
                D3D12_RESOURCE_FLAG_ALLOW_UNORDERED_ACCESS,
            )?;
            label(&made, name, Category::Other);
            (written.insert(made).clone(), D3D12_RESOURCE_STATE_COMMON)
        }
    };
    transition(list, &resource, before, UAV);
    Ok(resource)
}

/// The constants of an emitter, but for its births.
fn constants(
    emitter: &Emitter,
    instance: &EffectInstance,
    matrix: Mat4,
    time_s: f32,
) -> EmitterConstants {
    let offset = matrix.transform_point3(Vec3::from(emitter.offset));
    let rows = matrix.transpose();
    let mut world = [rows.x_axis, rows.y_axis, rows.z_axis].map(|row| row.to_array());
    for (row, place) in world.iter_mut().zip(offset.to_array()) {
        row[3] = place;
    }
    let shape = match emitter.shape.kind {
        ShapeKind::Point => 0,
        ShapeKind::Sphere => 1,
        ShapeKind::Box => 2,
        ShapeKind::Disc => 3,
        ShapeKind::Cone => 4,
    };
    let tuning = instance.tuning;
    let sprite = match emitter.sprite {
        Sprite::Soft => 0,
        Sprite::Puff => 1,
        Sprite::Disc => 2,
    };
    let colors = std::array::from_fn(|at| {
        let time = vfx::sample_time(at);
        let channel = |channel| vfx::curve(&emitter.color_over_life, channel, time);
        let opacity = vfx::curve(&emitter.opacity_over_life, 1, time);
        let [red, green, blue] = tuning.color;
        [
            channel(1) * red,
            channel(2) * green,
            channel(3) * blue,
            opacity,
        ]
    });
    let fours = |keys: &[[f32; 2]]| {
        std::array::from_fn(|four| {
            std::array::from_fn(|at| vfx::curve(keys, 1, vfx::sample_time(four * 4 + at)))
        })
    };
    let [width, height, depth] = emitter.shape.size;
    let turn = |degrees: f32| degrees.to_radians();
    EmitterConstants {
        world,
        births: [0; 4],
        kind: [shape, 0, 0, sprite],
        timing: [
            0.0,
            time_s,
            emitter.drag,
            emitter.buoyancy - emitter.gravity,
        ],
        shape: [emitter.shape.radius, width, height, depth],
        direction: [turn(emitter.spread_deg).cos(), 0.0, 0.0, emitter.bounce],
        ranges: [
            emitter.lifetime_s[0],
            emitter.lifetime_s[1],
            emitter.speed[0],
            emitter.speed[1],
        ],
        sizes: [
            emitter.size_m[0] * tuning.size,
            emitter.size_m[1] * tuning.size,
            turn(emitter.spin_deg[0]),
            turn(emitter.spin_deg[1]),
        ],
        motion: [
            emitter.turbulence.strength,
            1.0 / emitter.turbulence.scale_m,
            emitter.stretch_s,
            emitter.intensity * tuning.intensity,
        ],
        look: [
            f32::from(u8::from(emitter.lit)),
            f32::from(u8::from(emitter.blend == Blend::Additive)),
            scale_of(&matrix),
            0.0,
        ],
        picture: [
            0,
            emitter.flipbook.columns,
            emitter.flipbook.rows,
            match emitter.collision {
                Collision::None => 0,
                Collision::Bounce => 1,
                Collision::Slide => 2,
                Collision::Die => 3,
            },
        ],
        flipbook: [
            emitter.flipbook.cycles,
            f32::from(u8::from(emitter.facing == Facing::Flat)),
            f32::from(u8::from(emitter.facing == Facing::Ribbon)),
            0.0,
        ],
        colors,
        growth: fours(&emitter.size_over_life),
        moved: [[0.0; 4]; 3],
        path: [0.0, 0.0, 0.0, emitter.vortex_deg.to_radians()],
        carried: [
            0.0,
            0.0,
            0.0,
            f32::from(u8::from(emitter.space == Space::Entity)),
        ],
        spins: fours(&emitter.spin_over_life),
        spare: [[0.0; 4]; 5],
        seen: [0.0; 16],
        unseen: [0.0; 16],
        room: [[0.0; 4]; 8],
    }
}

/// Where an emitter of an entity is: at the entity, or for one of `Space::Camera` at
/// the camera.
fn placed(emitter: &Emitter, instance: &EffectInstance, eye: Vec3) -> Mat4 {
    match emitter.space {
        Space::Camera => Mat4::from_translation(eye),
        Space::World | Space::Entity => instance.transform,
    }
}

/// The mean length of the axes of a matrix.
fn scale_of(matrix: &Mat4) -> f32 {
    let axes = [matrix.x_axis, matrix.y_axis, matrix.z_axis];
    axes.iter()
        .map(|axis| axis.truncate().length())
        .sum::<f32>()
        / 3.0
}

impl Particles {
    pub unsafe fn new(device: &ID3D12Device, frame_count: usize) -> Result<Self> {
        let root = signature(device)?;
        let pipelines = pipelines(device, &root)?;
        let constants = (0..frame_count)
            .map(|_| {
                let constants = buffer(
                    device,
                    MAX_LIVE_EMITTERS as u64 * CONSTANTS_BYTES,
                    D3D12_HEAP_TYPE_UPLOAD,
                    D3D12_RESOURCE_STATE_GENERIC_READ,
                )?;
                label(&constants, "Particles: emitters", Category::System);
                Ok(constants)
            })
            .collect::<Result<Vec<_>>>()?;
        let fields = (0..frame_count)
            .map(|_| {
                let fields = buffer(
                    device,
                    MAX_FIELDS as u64 * FIELD_BYTES,
                    D3D12_HEAP_TYPE_UPLOAD,
                    D3D12_RESOURCE_STATE_GENERIC_READ,
                )?;
                label(&fields, "Particles: force fields", Category::System);
                Ok(fields)
            })
            .collect::<Result<Vec<_>>>()?;
        Ok(Self {
            root,
            pipelines,
            constants,
            fields,
            slots: None,
            order: None,
            sorted: 0,
            live: HashMap::new(),
            work: Vec::new(),
            pictures: Pictures::new(device, frame_count)?,
        })
    }

    /// Whether a texture that an effect in view wears is still being read.
    pub fn loading(&self) -> bool {
        self.pictures.loading()
    }

    /// Counts the births of the frame, moves the particles and sorts them, on the compute
    /// queue of `list`, which has the heap of the world. Returns whether there is
    /// something to draw.
    pub unsafe fn simulate(
        &mut self,
        device: &ID3D12Device,
        list: &ID3D12GraphicsCommandList,
        frame_index: usize,
        around: Surroundings<'_>,
        effects: EffectFrame<'_>,
    ) -> Result<bool> {
        self.work.clear();
        self.sorted = 0;
        self.pictures.begin(frame_index);
        let eye = Vec3::from_slice(&around.frame.camera[..3]);
        let wind_ms = Vec2::from(effects.wind).length();
        // The far ones first: the order of the draws when the particles are not sorted.
        let mut order: Vec<&EffectInstance> = effects.instances.iter().collect();
        let away =
            |instance: &EffectInstance| instance.transform.w_axis.truncate().distance_squared(eye);
        order.sort_by(|a, b| away(b).total_cmp(&away(a)));

        // The emitters that are near enough, with the place and the size of each.
        let mut near = Vec::new();
        for instance in order {
            let effect = &instance.effect;
            for (place, emitter) in effect.emitters.iter().enumerate() {
                // One born from another is where that one is, and one that names none
                // that there is emits nothing.
                let parent = effect.parent_of(place);
                if !emitter.born_from.is_empty() && (parent.is_none() || emitter.burst == 0) {
                    continue;
                }
                let source = parent.map_or(emitter, |parent| &effect.emitters[parent]);
                let matrix = placed(source, instance, eye);
                let scale = scale_of(&matrix);
                let centre = matrix.transform_point3(Vec3::from(source.offset));
                let grown = scale.max(1.0) * instance.tuning.size.max(1.0);
                let mut reach = emitter.reach_m(wind_ms) * grown;
                if parent.is_some() {
                    reach += source.reach_m(wind_ms) * grown;
                }
                // What an entity that moves has left behind it.
                if emitter.space == Space::World {
                    let live = self.live.get(&(instance.key, place));
                    reach += live.map_or(0.0, |live| live.speed * emitter.lifetime_s[1]);
                }
                if centre.distance(eye) - reach <= source.distance_m.min(emitter.distance_m)
                    && near.len() < MAX_LIVE_EMITTERS
                {
                    near.push((instance, place, emitter, centre, reach));
                }
            }
        }
        // Those that are gone, far or of another size give their slots back.
        let keys: HashMap<(u64, usize), (u32, u32)> = near
            .iter()
            .map(|&(instance, place, ..)| {
                let wanted = (instance.effect.capacity_of(place), instance.restarts);
                ((instance.key, place), wanted)
            })
            .collect();
        self.live
            .retain(|key, live| keys.get(key) == Some(&(live.capacity, live.restarts)));

        let fields = &effects.fields[..effects.fields.len().min(MAX_FIELDS)];
        let mut constants_of = Vec::with_capacity(near.len());
        for (instance, place, emitter, centre, mut reach) in near {
            let key = (instance.key, place);
            let mut fresh = false;
            if !self.live.contains_key(&key) {
                let mut taken: Vec<(u32, u32)> = self
                    .live
                    .values()
                    .map(|live| (live.base, live.capacity))
                    .collect();
                let capacity = instance.effect.capacity_of(place);
                let Some(base) = room(&mut taken, capacity, BUDGET) else {
                    continue;
                };
                fresh = true;
                self.live.insert(
                    key,
                    Live {
                        base,
                        capacity,
                        head: 0,
                        born: 0,
                        clock: Clock::default(),
                        restarts: instance.restarts,
                        transform: instance.transform,
                        speed: 0.0,
                    },
                );
            }
            let Some(live) = self.live.get_mut(&key) else {
                continue;
            };
            let mut seconds = if instance.paused {
                0.0
            } else {
                effects.seconds
            };
            // One that starts is run ahead, of which only what can still be alive is
            // given birth to.
            let warmup = if instance.warm {
                instance.effect.warmup_s
            } else {
                0.0
            };
            let rate = instance.tuning.rate;
            if fresh && warmup > 0.0 {
                seconds = warmup.min(emitter.lifetime_s[1]);
                live.clock.advance(emitter, warmup - seconds, 0.0, rate);
            }
            let offset = Vec3::from(emitter.offset);
            let matrix = placed(emitter, instance, eye);
            // The camera leaves no trail.
            if emitter.space == Space::Camera {
                live.transform = matrix;
            }
            let movement = Movement::between(live.transform, matrix, offset);
            live.transform = matrix;
            // A jump leaves no trail and gives no speed.
            let gone = movement.back.length();
            let (back, gone) = if gone < JUMP_M && seconds > 0.0 {
                (movement.back, gone)
            } else {
                (Vec3::ZERO, 0.0)
            };
            if seconds > 0.0 {
                let fading = live.speed * (1.0 - (seconds / emitter.lifetime_s[1]).min(1.0));
                live.speed = fading.max(gone / seconds);
            }
            let parent = instance.effect.parent_of(place);
            let mut births = live.clock.advance(emitter, seconds, gone, rate);
            if parent.is_some() {
                // The GPU finds them, in the slots of the other.
                births = 0;
            }
            let mut values = constants(emitter, instance, matrix, live.clock.time_s());
            values.births = [live.capacity, live.head, births, live.born];
            values.kind[1] = u32::from(fresh);
            // Two emitters, and two entities of one seed, draw numbers of their own.
            let entity = (instance.key ^ (instance.key >> 32)) as u32;
            values.kind[2] = instance
                .seed
                .wrapping_mul(0x9E37_79B9)
                .wrapping_add(entity)
                .wrapping_add((place as u32).wrapping_mul(0x85EB_CA6B));
            values.timing[0] = seconds;
            let rows = movement.delta.transpose();
            values.moved = [rows.x_axis, rows.y_axis, rows.z_axis].map(|row| row.to_array());
            if emitter.space == Space::World && !fresh && seconds > 0.0 {
                let carried = (-back / seconds * emitter.inherit).clamp_length_max(200.0);
                values.path[..3].copy_from_slice(&back.to_array());
                values.carried[..3].copy_from_slice(&carried.to_array());
            }
            values.direction[1] = effects.wind[0] * emitter.wind;
            values.direction[2] = effects.wind[1] * emitter.wind;
            // The fields whose reach meets that of the emitter, a bit each.
            let mut mask = 0_u32;
            let mut farther = 0.0_f32;
            for (bit, field) in fields.iter().enumerate() {
                if centre.distance(field.at) <= reach + field.radius_m {
                    mask |= 1 << bit;
                    farther = farther.max(field.radius_m);
                }
            }
            // They may blow its particles that far.
            reach += farther;
            values.look[3] = mask as f32;
            let on_objects = emitter.on_objects
                && emitter.collision != Collision::None
                && emitter.facing != Facing::Solid;
            if let Some(seen) = around.seen.filter(|_| on_objects) {
                values.spare[2][0] = 1.0;
                values.seen = seen;
                values.unseen = Mat4::from_cols_array(&seen).inverse().to_cols_array();
            }
            if parent.is_some() {
                values.spare[0] = [
                    emitter.burst as f32,
                    f32::from(u8::from(emitter.on_hit)),
                    emitter.inherit,
                    0.0,
                ];
            }
            if let (Some(id), Some(files)) = (emitter.texture, effects.textures) {
                let place = self.pictures.place(device, list, files, id);
                values.picture[0] = place.map_or(0, |place| place + 1);
            }
            live.head = (live.head + births) % live.capacity;
            // Where a ribbon ends: its slots, and that of the next birth after these.
            values.spare[1] = [
                live.base as f32,
                live.capacity as f32,
                live.head as f32,
                0.0,
            ];
            live.born = live.born.wrapping_add(births);
            self.work.push(Work {
                base: live.base,
                capacity: live.capacity,
                // Those that follow an entity are moved even while their time stands.
                simulate: fresh
                    || seconds > 0.0
                    || (emitter.space == Space::Entity && movement.delta != Mat4::IDENTITY),
                draw: around.frame.sees_ball(centre, reach),
                covers: emitter.blend == Blend::Alpha && emitter.facing != Facing::Solid,
                solid: emitter.facing == Facing::Solid,
                // A ribbon is too thin to shade anything.
                shades: emitter.casts_shadow
                    && emitter.facing != Facing::Ribbon
                    && around.frame.in_particle_shadow(centre, reach),
                parent: parent.map(|parent| (instance.key, parent)),
                parent_base: 0,
            });
            constants_of.push(values);
        }
        if self.work.is_empty() {
            return Ok(false);
        }
        for work in &mut self.work {
            if let Some(key) = work.parent {
                match self.live.get(&key) {
                    Some(parent) => work.parent_base = parent.base,
                    // It has no slots, so there is no death to be born from.
                    None => (work.simulate, work.draw, work.shades) = (false, false, false),
                }
            }
        }
        upload(&self.constants[frame_index], &constants_of)?;
        let fields: Vec<FieldData> = fields.iter().map(FieldData::of).collect();
        upload(&self.fields[frame_index], &fields)?;
        self.pictures.show(device, around.heap);

        let drawn = || self.work.iter().filter(|work| work.draw && !work.solid);
        let total: u32 = drawn().map(|work| work.capacity).sum();
        if drawn().any(|work| work.covers) && total <= SORT_LIMIT {
            self.sorted = total;
        }
        if self.sorted > 0 || self.work.iter().any(|work| work.simulate) {
            let bytes = u64::from(BUDGET) * PARTICLE_BYTES;
            let slots = writable(device, list, &mut self.slots, bytes, "Particles")?;
            list.SetComputeRootSignature(&self.root);
            list.SetComputeRootConstantBufferView(FRAME_ROOT, around.constants);
            around.terrain.bind_compute(list, GROUND_ROOT);
            let fields = self.fields[frame_index].GetGPUVirtualAddress();
            list.SetComputeRootShaderResourceView(FIELDS_ROOT, fields);
            list.SetComputeRootDescriptorTable(DEPTH_ROOT, around.heap.gpu(DEPTH_SRV));
            list.SetPipelineState(&self.pipelines.simulate);
            // Those born from others after them, which see who just died.
            for born in [false, true] {
                if born && self.work.iter().any(|work| work.parent.is_some()) {
                    uav_barrier(list);
                }
                for (at, work) in self.work.iter().enumerate() {
                    if !work.simulate || work.parent.is_some() != born {
                        continue;
                    }
                    self.bind_emitter(list, frame_index, at, &slots);
                    let parents = u64::from(work.parent_base) * PARTICLE_BYTES;
                    list.SetComputeRootUnorderedAccessView(
                        PARENT_ROOT,
                        slots.GetGPUVirtualAddress() + parents,
                    );
                    drew();
                    list.Dispatch(work.capacity.div_ceil(GROUP), 1, 1);
                }
            }
            if self.sorted > 0 {
                uav_barrier(list);
                self.sort(device, list, frame_index, &slots)?;
            }
            transition(list, &slots, UAV, SRV);
        }
        Ok(self.work.iter().any(|work| work.draw))
    }

    /// Gives a compute shader the emitter at `at` of the frame and its slots.
    unsafe fn bind_emitter(
        &self,
        list: &ID3D12GraphicsCommandList,
        frame_index: usize,
        at: usize,
        slots: &ID3D12Resource,
    ) {
        let constants = self.constants[frame_index].GetGPUVirtualAddress();
        list.SetComputeRootConstantBufferView(
            EMITTER_ROOT,
            constants + at as u64 * CONSTANTS_BYTES,
        );
        let base = u64::from(self.work[at].base) * PARTICLE_BYTES;
        list.SetComputeRootUnorderedAccessView(SLOTS_ROOT, slots.GetGPUVirtualAddress() + base);
    }

    /// Writes the order of the `sorted` slots that are drawn: the live particles from the
    /// farthest to the nearest, then the rest.
    unsafe fn sort(
        &mut self,
        device: &ID3D12Device,
        list: &ID3D12GraphicsCommandList,
        frame_index: usize,
        slots: &ID3D12Resource,
    ) -> Result<()> {
        let bytes = u64::from(SORT_LIMIT) * ENTRY_BYTES;
        let order = writable(device, list, &mut self.order, bytes, "Particles: order")?;
        list.SetComputeRootUnorderedAccessView(KEYS_ROOT, order.GetGPUVirtualAddress());
        let given = |values: [u32; 4]| {
            list.SetComputeRoot32BitConstants(GIVEN_ROOT, 4, values.as_ptr().cast(), 0);
        };
        let dispatch = |groups: u32| {
            drew();
            list.Dispatch(groups, 1, 1);
        };
        list.SetPipelineState(&self.pipelines.keys);
        let mut total = 0;
        for (at, work) in self.work.iter().enumerate() {
            if !work.draw || work.solid {
                continue;
            }
            self.bind_emitter(list, frame_index, at, slots);
            given([total, work.base, at as u32, 0]);
            dispatch(work.capacity.div_ceil(GROUP));
            total += work.capacity;
        }
        // The sort takes a power of two, and a block at least.
        let count = total.next_power_of_two().max(BLOCK);
        if count > total {
            list.SetPipelineState(&self.pipelines.pad);
            given([total, count - total, 0, 0]);
            dispatch((count - total).div_ceil(GROUP));
        }
        uav_barrier(list);
        list.SetPipelineState(&self.pipelines.sort_block);
        dispatch(count / BLOCK);
        let pass = |height: u32, halves: bool| {
            uav_barrier(list);
            list.SetPipelineState(&self.pipelines.sort_pass);
            given([0, height, u32::from(halves), 0]);
            dispatch((count / 2).div_ceil(GROUP));
        };
        let mut height = 2 * BLOCK;
        while height <= count {
            pass(height, false);
            let mut smaller = height / 2;
            while smaller > BLOCK {
                pass(smaller, true);
                smaller /= 2;
            }
            uav_barrier(list);
            list.SetPipelineState(&self.pipelines.sort_merge);
            dispatch(count / BLOCK);
            height *= 2;
        }
        transition(list, &order, UAV, SRV);
        Ok(())
    }

    /// Draws what `simulate` moved into the targets that are bound: the colour of the
    /// scene and the mask of the upscaling, under the depth of the scene, which the
    /// shaders read too. The shadow maps and the table of the horizon must be readable by
    /// the vertex shader. The root signature and what was bound to it are lost.
    pub unsafe fn draw(
        &self,
        list: &ID3D12GraphicsCommandList,
        frame_index: usize,
        constants: u64,
        heap: &Descriptors,
    ) {
        let Some(slots) = &self.slots else {
            return;
        };
        self.bind_draw(list, frame_index, constants, heap, slots);
        list.SetGraphicsRootDescriptorTable(DEPTH_ROOT, heap.gpu(DEPTH_SRV));
        let pictures = heap.gpu(pictures::table(frame_index));
        list.SetGraphicsRootDescriptorTable(PICTURES_ROOT, pictures);
        // Without an order, the shader does not read it; something must still be bound.
        let order = self.order.as_ref().unwrap_or(slots);
        list.SetGraphicsRootShaderResourceView(ORDER_ROOT, order.GetGPUVirtualAddress());
        list.SetPipelineState(&self.pipelines.draw);
        list.IASetPrimitiveTopology(D3D_PRIMITIVE_TOPOLOGY_TRIANGLESTRIP);
        let quads = |given: [u32; 4], instances: u32| {
            list.SetGraphicsRoot32BitConstants(GIVEN_ROOT, 4, given.as_ptr().cast(), 0);
            drew();
            list.DrawInstanced(4, instances, 0, 0);
        };
        if self.sorted > 0 {
            quads([0, 0, 1, 0], self.sorted);
            return;
        }
        for (at, work) in self.work.iter().enumerate() {
            if work.draw && !work.solid {
                quads([work.base, at as u32, 0, 0], work.capacity);
            }
        }
    }

    /// Draws the rocks of what `simulate` moved, into the same targets as `draw` but
    /// writing the depth, which therefore cannot be read at the same time. The root
    /// signature and what was bound to it are lost.
    pub unsafe fn draw_solid(
        &self,
        list: &ID3D12GraphicsCommandList,
        frame_index: usize,
        constants: u64,
        heap: &Descriptors,
    ) {
        let solid = || {
            self.work
                .iter()
                .enumerate()
                .filter(|(_, w)| w.draw && w.solid)
        };
        let (Some(slots), true) = (&self.slots, solid().next().is_some()) else {
            return;
        };
        self.bind_draw(list, frame_index, constants, heap, slots);
        list.SetPipelineState(&self.pipelines.debris);
        list.IASetPrimitiveTopology(D3D_PRIMITIVE_TOPOLOGY_TRIANGLELIST);
        for (at, work) in solid() {
            let given = [work.base, at as u32, 0, 0];
            list.SetGraphicsRoot32BitConstants(GIVEN_ROOT, 4, given.as_ptr().cast(), 0);
            drew();
            // The 20 faces of a rock.
            list.DrawInstanced(60, work.capacity, 0, 0);
        }
    }

    /// Draws what `simulate` moved that casts shadows into the map of them, which is bound
    /// and cleared, seen from the Sun. The shadow maps must be as the draws find them.
    /// The root signature and what was bound to it are lost.
    pub unsafe fn draw_shadows(
        &self,
        list: &ID3D12GraphicsCommandList,
        frame_index: usize,
        constants: u64,
        heap: &Descriptors,
    ) {
        let casters = || self.work.iter().enumerate().filter(|(_, w)| w.shades);
        let (Some(slots), true) = (&self.slots, casters().next().is_some()) else {
            return;
        };
        self.bind_draw(list, frame_index, constants, heap, slots);
        list.SetPipelineState(&self.pipelines.shadow);
        list.IASetPrimitiveTopology(D3D_PRIMITIVE_TOPOLOGY_TRIANGLESTRIP);
        for (at, work) in casters() {
            let given = [work.base, at as u32, u32::from(work.solid), 0];
            list.SetGraphicsRoot32BitConstants(GIVEN_ROOT, 4, given.as_ptr().cast(), 0);
            drew();
            list.DrawInstanced(4, work.capacity, 0, 0);
        }
    }

    /// What the draws read, but for the depth of the scene.
    unsafe fn bind_draw(
        &self,
        list: &ID3D12GraphicsCommandList,
        frame_index: usize,
        constants: u64,
        heap: &Descriptors,
        slots: &ID3D12Resource,
    ) {
        list.SetGraphicsRootSignature(&self.root);
        list.SetGraphicsRootConstantBufferView(FRAME_ROOT, constants);
        for (root, slot) in [
            (SHADOWS_ROOT, SHADOW_SRV),
            (CLOUD_SHADOW_ROOT, CLOUD_SHADOW_SRV),
            (HORIZON_ROOT, HORIZON_SRV),
        ] {
            list.SetGraphicsRootDescriptorTable(root, heap.gpu(slot));
        }
        let emitters = self.constants[frame_index].GetGPUVirtualAddress();
        list.SetGraphicsRootShaderResourceView(EMITTERS_ROOT, emitters);
        list.SetGraphicsRootShaderResourceView(PARTICLES_ROOT, slots.GetGPUVirtualAddress());
    }
}

#[cfg(test)]
mod tests {
    use super::room;

    #[test]
    fn slots_go_into_the_first_gap_that_holds_them() {
        assert_eq!(room(&mut [], 10, 100), Some(0));
        assert_eq!(room(&mut [(30, 10), (0, 10)], 20, 100), Some(10));
        assert_eq!(room(&mut [(30, 10), (0, 10)], 30, 100), Some(40));
        assert_eq!(room(&mut [(0, 90)], 20, 100), None);
    }
}
