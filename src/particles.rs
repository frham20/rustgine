//! The particles of the effects on the GPU (`shaders/particles.hlsl`). All of them share
//! one buffer. Each emitter of each effect that is near enough has a ring of slots of its
//! own in it, which a dispatch gives birth to and moves, and which one draw turns into
//! quads. The CPU counts the births and says where the emitters are; it never reads a
//! particle back. What an effect is comes from `crate::vfx`.

use crate::{
    gpu::{
        buffer, buffer_with_flags, drew, label, transition, upload, DEPTH_FORMAT, SAMPLE,
        SCENE_FORMAT, SRV, UAV,
    },
    pipeline::{root_descriptor, serialize_signature, shader, REACTIVE_FORMAT},
    profiler::memory::Category,
    scene::Frame,
    vfx::{self, Blend, Clock, Effect, Emitter, ShapeKind, Sprite, CURVE_SAMPLES},
};
use glam::{Mat4, Vec3};
use std::{collections::HashMap, mem::ManuallyDrop, sync::Arc};
use windows::{
    core::Result,
    Win32::Graphics::{Direct3D::D3D_PRIMITIVE_TOPOLOGY_TRIANGLELIST, Direct3D12::*},
};

/// The particles that the buffer holds for all the emitters together.
const BUDGET: u32 = 1 << 20;
/// The emitters of all the effects that are moved and drawn in one frame.
const MAX_LIVE_EMITTERS: usize = 256;
/// The bytes of a `Particle` of the shader.
const PARTICLE_BYTES: u64 = 48;
/// The threads of a group of `particle_simulate`.
const GROUP: u32 = 64;
const BUFFER_ROOT: u32 = 2;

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
}

/// What a frame shows of the effects.
#[derive(Clone, Copy, Default)]
pub struct EffectFrame<'a> {
    pub instances: &'a [EffectInstance],
    /// How far the particles move in this frame.
    pub seconds: f32,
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
    colors: [[f32; 4]; CURVE_SAMPLES],
    growth: [[f32; 4]; CURVE_SAMPLES / 4],
}

const CONSTANTS_BYTES: u64 = size_of::<EmitterConstants>() as u64;
const _: () = assert!(CONSTANTS_BYTES == 512);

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
}

/// What one emitter does in the frame that is being recorded.
struct Work {
    base: u32,
    capacity: u32,
    simulate: bool,
    draw: bool,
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

pub struct Particles {
    root: ID3D12RootSignature,
    simulate: ID3D12PipelineState,
    draw: ID3D12PipelineState,
    /// The constants of the emitters of each frame slot.
    constants: Vec<ID3D12Resource>,
    /// The slots of all the particles, made when an emitter first needs it, and whether
    /// it has been in use.
    slots: Option<(ID3D12Resource, bool)>,
    /// By the key of the instance and the place of the emitter in its effect.
    live: HashMap<(u64, usize), Live>,
    work: Vec<Work>,
}

unsafe fn pipelines(
    device: &ID3D12Device,
    root: &ID3D12RootSignature,
) -> Result<(ID3D12PipelineState, ID3D12PipelineState)> {
    let mut compute = D3D12_COMPUTE_PIPELINE_STATE_DESC {
        pRootSignature: ManuallyDrop::new(Some(root.clone())),
        CS: shader!("particle_simulate"),
        ..Default::default()
    };
    let simulate = device.CreateComputePipelineState(&compute);
    ManuallyDrop::drop(&mut compute.pRootSignature);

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
    ManuallyDrop::drop(&mut desc.pRootSignature);
    Ok((simulate?, draw?))
}

/// The constants of an emitter, but for its births.
fn constants(emitter: &Emitter, instance: &EffectInstance, time_s: f32) -> EmitterConstants {
    let matrix = instance.transform;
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
    };
    let sprite = match emitter.sprite {
        Sprite::Soft => 0,
        Sprite::Puff => 1,
        Sprite::Disc => 2,
    };
    let colors = std::array::from_fn(|at| {
        let time = vfx::sample_time(at);
        let channel = |channel| vfx::curve(&emitter.color_over_life, channel, time);
        let opacity = vfx::curve(&emitter.opacity_over_life, 1, time);
        [channel(1), channel(2), channel(3), opacity]
    });
    let growth = std::array::from_fn(|four| {
        std::array::from_fn(|at| {
            vfx::curve(&emitter.size_over_life, 1, vfx::sample_time(four * 4 + at))
        })
    });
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
        direction: [turn(emitter.spread_deg).cos(), 0.0, 0.0, 0.0],
        ranges: [
            emitter.lifetime_s[0],
            emitter.lifetime_s[1],
            emitter.speed[0],
            emitter.speed[1],
        ],
        sizes: [
            emitter.size_m[0],
            emitter.size_m[1],
            turn(emitter.spin_deg[0]),
            turn(emitter.spin_deg[1]),
        ],
        motion: [
            emitter.turbulence.strength,
            1.0 / emitter.turbulence.scale_m,
            emitter.stretch_s,
            emitter.intensity,
        ],
        look: [
            f32::from(u8::from(emitter.lit)),
            f32::from(u8::from(emitter.blend == Blend::Additive)),
            scale_of(&matrix),
            0.0,
        ],
        colors,
        growth,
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
        let params = [
            root_descriptor(D3D12_ROOT_PARAMETER_TYPE_CBV, 0),
            root_descriptor(D3D12_ROOT_PARAMETER_TYPE_CBV, 1),
            root_descriptor(D3D12_ROOT_PARAMETER_TYPE_SRV, 0),
            root_descriptor(D3D12_ROOT_PARAMETER_TYPE_UAV, 0),
        ];
        let root = serialize_signature(
            device,
            &D3D12_ROOT_SIGNATURE_DESC {
                NumParameters: params.len() as u32,
                pParameters: params.as_ptr(),
                ..Default::default()
            },
        )?;
        let (simulate, draw) = pipelines(device, &root)?;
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
        Ok(Self {
            root,
            simulate,
            draw,
            constants,
            slots: None,
            live: HashMap::new(),
            work: Vec::new(),
        })
    }

    /// Counts the births of the frame and moves the particles, on the compute queue of
    /// `list`. Returns whether there is something to draw.
    pub unsafe fn simulate(
        &mut self,
        device: &ID3D12Device,
        list: &ID3D12GraphicsCommandList,
        frame_index: usize,
        frame: &Frame,
        effects: EffectFrame<'_>,
    ) -> Result<bool> {
        self.work.clear();
        let eye = Vec3::from_slice(&frame.camera[..3]);
        // The far ones first, for those that cover to be drawn over what is behind them.
        let mut order: Vec<&EffectInstance> = effects.instances.iter().collect();
        let away =
            |instance: &EffectInstance| instance.transform.w_axis.truncate().distance_squared(eye);
        order.sort_by(|a, b| away(b).total_cmp(&away(a)));

        // The emitters that are near enough, with the place and the size of each.
        let mut near = Vec::new();
        for instance in order {
            let scale = scale_of(&instance.transform);
            for (place, emitter) in instance.effect.emitters.iter().enumerate() {
                let centre = instance
                    .transform
                    .transform_point3(Vec3::from(emitter.offset));
                let reach = emitter.reach_m() * scale.max(1.0);
                if centre.distance(eye) - reach <= emitter.distance_m
                    && near.len() < MAX_LIVE_EMITTERS
                {
                    near.push((instance, place, emitter, centre, reach));
                }
            }
        }
        // Those that are gone, far or of another size give their slots back.
        let keys: HashMap<(u64, usize), (u32, u32)> = near
            .iter()
            .map(|&(instance, place, emitter, ..)| {
                let wanted = (emitter.max_particles, instance.restarts);
                ((instance.key, place), wanted)
            })
            .collect();
        self.live
            .retain(|key, live| keys.get(key) == Some(&(live.capacity, live.restarts)));

        let mut constants_of = Vec::with_capacity(near.len());
        for (instance, place, emitter, centre, reach) in near {
            let key = (instance.key, place);
            let mut fresh = false;
            if !self.live.contains_key(&key) {
                let mut taken: Vec<(u32, u32)> = self
                    .live
                    .values()
                    .map(|live| (live.base, live.capacity))
                    .collect();
                let Some(base) = room(&mut taken, emitter.max_particles, BUDGET) else {
                    continue;
                };
                fresh = true;
                self.live.insert(
                    key,
                    Live {
                        base,
                        capacity: emitter.max_particles,
                        head: 0,
                        born: 0,
                        clock: Clock::default(),
                        restarts: instance.restarts,
                    },
                );
            }
            let Some(live) = self.live.get_mut(&key) else {
                continue;
            };
            let seconds = if instance.paused {
                0.0
            } else {
                effects.seconds
            };
            let births = live.clock.advance(emitter, seconds);
            let mut values = constants(emitter, instance, live.clock.time_s());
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
            live.head = (live.head + births) % live.capacity;
            live.born = live.born.wrapping_add(births);
            self.work.push(Work {
                base: live.base,
                capacity: live.capacity,
                simulate: fresh || seconds > 0.0,
                draw: frame.sees_ball(centre, reach),
            });
            constants_of.push(values);
        }
        if self.work.is_empty() {
            return Ok(false);
        }
        upload(&self.constants[frame_index], &constants_of)?;
        if self.slots.is_none() {
            let slots = buffer_with_flags(
                device,
                u64::from(BUDGET) * PARTICLE_BYTES,
                D3D12_HEAP_TYPE_DEFAULT,
                D3D12_RESOURCE_STATE_COMMON,
                D3D12_RESOURCE_FLAG_ALLOW_UNORDERED_ACCESS,
            )?;
            label(&slots, "Particles", Category::Other);
            self.slots = Some((slots, false));
        }
        let Some((slots, used)) = &mut self.slots else {
            return Ok(false);
        };
        if self.work.iter().any(|work| work.simulate) {
            let before = if *used {
                SRV
            } else {
                D3D12_RESOURCE_STATE_COMMON
            };
            transition(list, slots, before, UAV);
            list.SetComputeRootSignature(&self.root);
            list.SetPipelineState(&self.simulate);
            let constants = self.constants[frame_index].GetGPUVirtualAddress();
            for (at, work) in self.work.iter().enumerate() {
                if !work.simulate {
                    continue;
                }
                list.SetComputeRootConstantBufferView(1, constants + at as u64 * CONSTANTS_BYTES);
                list.SetComputeRootUnorderedAccessView(
                    BUFFER_ROOT + 1,
                    slots.GetGPUVirtualAddress() + u64::from(work.base) * PARTICLE_BYTES,
                );
                drew();
                list.Dispatch(work.capacity.div_ceil(GROUP), 1, 1);
            }
            transition(list, slots, UAV, SRV);
            *used = true;
        }
        Ok(*used && self.work.iter().any(|work| work.draw))
    }

    /// Draws what `simulate` moved into the targets that are bound: the colour of the
    /// scene and the mask of the upscaling, under the depth of the scene. The root
    /// signature and what was bound to it are lost.
    pub unsafe fn draw(
        &self,
        list: &ID3D12GraphicsCommandList,
        frame_index: usize,
        frame_constants: u64,
    ) {
        let Some((slots, _)) = &self.slots else {
            return;
        };
        list.SetGraphicsRootSignature(&self.root);
        list.SetGraphicsRootConstantBufferView(0, frame_constants);
        list.SetPipelineState(&self.draw);
        list.IASetPrimitiveTopology(D3D_PRIMITIVE_TOPOLOGY_TRIANGLELIST);
        let constants = self.constants[frame_index].GetGPUVirtualAddress();
        for (at, work) in self.work.iter().enumerate() {
            if !work.draw {
                continue;
            }
            list.SetGraphicsRootConstantBufferView(1, constants + at as u64 * CONSTANTS_BYTES);
            list.SetGraphicsRootShaderResourceView(
                BUFFER_ROOT,
                slots.GetGPUVirtualAddress() + u64::from(work.base) * PARTICLE_BYTES,
            );
            drew();
            list.DrawInstanced(6, work.capacity, 0, 0);
        }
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
