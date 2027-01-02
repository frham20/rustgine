//! The upscaling of a world: the scene is drawn small and a little aside at each frame,
//! then FSR gathers those frames into a picture of full size, from the depth of the scene
//! and the motion of what it shows.

use super::{
    fsr::{self, Fsr},
    layout::{DEPTH_SRV, MOTION_RTV, PICTURE_DSV, SAMPLE_STATE, UPSCALED_SRV, WATER_SRV},
    shared::Shared,
    targets::Targets,
    world::World,
};
use crate::profiler::memory::Category;
use crate::{
    camera::Camera,
    gpu::*,
    pipeline::{root_descriptor, serialize_signature, shader},
    scene::Frame,
    upscale,
};
use glam::{DMat4, Mat4, Vec3};
use std::{mem::ManuallyDrop, rc::Rc, time::Instant};
use windows::{
    core::{s, Result},
    Win32::Graphics::{
        Direct3D::D3D_PRIMITIVE_TOPOLOGY_TRIANGLELIST, Direct3D12::*, Dxgi::Common::*,
    },
};

const MOTION_FORMAT: DXGI_FORMAT = DXGI_FORMAT_R16G16_FLOAT;
/// The root parameters of `motion.hlsl`, after the frame constants.
const CONSTANTS_ROOT: u32 = 1;
const DEPTH_ROOT: u32 = 2;
const WATER_ROOT: u32 = 3;
pub(super) const PLACES_ROOT: u32 = 4;
pub(super) const MOVER_ROOT: u32 = 5;
/// A matrix, then the jitter and the size of the picture.
const CONSTANTS: u32 = 20;
/// After this many frames a still view no longer gets finer.
const SETTLED_AFTER: u32 = 48;

/// What the upscaling of every world shares.
pub(super) struct Upscaler {
    pub(super) fsr: Rc<Fsr>,
    pipes: MotionPipes,
}

struct MotionPipes {
    root: ID3D12RootSignature,
    camera: ID3D12PipelineState,
    /// Draws the models that moved: those that stand by a matrix, then those that bones
    /// move.
    movers: [ID3D12PipelineState; 2],
    picture_depth: ID3D12PipelineState,
}

impl Upscaler {
    /// Loads FSR; `Err` says why there is no upscaling.
    pub(super) unsafe fn new(device: &ID3D12Device) -> std::result::Result<Self, String> {
        let fsr = Fsr::load()?;
        let pipes = MotionPipes::new(device)
            .map_err(|error| format!("the upscaling could not be set up: {error}"))?;
        Ok(Self { fsr, pipes })
    }
}

fn table(range: &D3D12_DESCRIPTOR_RANGE) -> D3D12_ROOT_PARAMETER {
    D3D12_ROOT_PARAMETER {
        ParameterType: D3D12_ROOT_PARAMETER_TYPE_DESCRIPTOR_TABLE,
        ShaderVisibility: D3D12_SHADER_VISIBILITY_PIXEL,
        Anonymous: D3D12_ROOT_PARAMETER_0 {
            DescriptorTable: D3D12_ROOT_DESCRIPTOR_TABLE {
                NumDescriptorRanges: 1,
                pDescriptorRanges: range,
            },
        },
    }
}

fn constants(register: u32, count: u32) -> D3D12_ROOT_PARAMETER {
    D3D12_ROOT_PARAMETER {
        ParameterType: D3D12_ROOT_PARAMETER_TYPE_32BIT_CONSTANTS,
        ShaderVisibility: D3D12_SHADER_VISIBILITY_ALL,
        Anonymous: D3D12_ROOT_PARAMETER_0 {
            Constants: D3D12_ROOT_CONSTANTS {
                ShaderRegister: register,
                RegisterSpace: 0,
                Num32BitValues: count,
            },
        },
    }
}

impl MotionPipes {
    unsafe fn new(device: &ID3D12Device) -> Result<Self> {
        // The depth, then the water surface with what the sea wrote beside it.
        let ranges = [(30, 1), (31, 2)].map(|(register, count)| D3D12_DESCRIPTOR_RANGE {
            RangeType: D3D12_DESCRIPTOR_RANGE_TYPE_SRV,
            NumDescriptors: count,
            BaseShaderRegister: register,
            ..Default::default()
        });
        let params = [
            root_descriptor(D3D12_ROOT_PARAMETER_TYPE_CBV, 0),
            constants(1, CONSTANTS),
            table(&ranges[0]),
            table(&ranges[1]),
            root_descriptor(D3D12_ROOT_PARAMETER_TYPE_SRV, 2),
            constants(2, 2),
        ];
        let root = serialize_signature(
            device,
            &D3D12_ROOT_SIGNATURE_DESC {
                NumParameters: params.len() as u32,
                pParameters: params.as_ptr(),
                Flags: D3D12_ROOT_SIGNATURE_FLAG_ALLOW_INPUT_ASSEMBLER_INPUT_LAYOUT,
                ..Default::default()
            },
        )?;
        let element = |semantic, format, slot, offset| D3D12_INPUT_ELEMENT_DESC {
            SemanticName: semantic,
            Format: format,
            InputSlot: slot,
            AlignedByteOffset: offset,
            InputSlotClass: D3D12_INPUT_CLASSIFICATION_PER_VERTEX_DATA,
            ..Default::default()
        };
        // The position of a model's vertex, then the bones that move it.
        let layout = [
            element(s!("POSITION"), DXGI_FORMAT_R32G32B32_FLOAT, 0, 0),
            element(s!("BONES"), DXGI_FORMAT_R8G8B8A8_UINT, 1, 0),
            element(s!("WEIGHTS"), DXGI_FORMAT_R8G8B8A8_UNORM, 1, 4),
        ];
        let build = |vertex,
                     pixel,
                     format: Option<DXGI_FORMAT>,
                     depth: Option<(D3D12_COMPARISON_FUNC, bool)>,
                     elements: &[D3D12_INPUT_ELEMENT_DESC]| {
            let mut desc = D3D12_GRAPHICS_PIPELINE_STATE_DESC {
                pRootSignature: ManuallyDrop::new(Some(root.clone())),
                VS: vertex,
                PS: pixel,
                RasterizerState: D3D12_RASTERIZER_DESC {
                    FillMode: D3D12_FILL_MODE_SOLID,
                    CullMode: D3D12_CULL_MODE_NONE,
                    DepthClipEnable: true.into(),
                    // A model drawn again must pass against its own depth.
                    DepthBias: if elements.is_empty() { 0 } else { 8 },
                    SlopeScaledDepthBias: if elements.is_empty() { 0.0 } else { 0.5 },
                    ..Default::default()
                },
                InputLayout: D3D12_INPUT_LAYOUT_DESC {
                    pInputElementDescs: elements.as_ptr(),
                    NumElements: elements.len() as u32,
                },
                SampleMask: u32::MAX,
                PrimitiveTopologyType: D3D12_PRIMITIVE_TOPOLOGY_TYPE_TRIANGLE,
                SampleDesc: SAMPLE,
                ..Default::default()
            };
            desc.BlendState.RenderTarget[0].RenderTargetWriteMask =
                D3D12_COLOR_WRITE_ENABLE_ALL.0 as u8;
            if let Some(format) = format {
                desc.NumRenderTargets = 1;
                desc.RTVFormats[0] = format;
            }
            if let Some((test, write)) = depth {
                desc.DSVFormat = DEPTH_FORMAT;
                desc.DepthStencilState.DepthEnable = true.into();
                desc.DepthStencilState.DepthFunc = test;
                desc.DepthStencilState.DepthWriteMask = if write {
                    D3D12_DEPTH_WRITE_MASK_ALL
                } else {
                    D3D12_DEPTH_WRITE_MASK_ZERO
                };
            }
            let result = device.CreateGraphicsPipelineState::<ID3D12PipelineState>(&desc);
            ManuallyDrop::drop(&mut desc.pRootSignature);
            result
        };
        let camera = build(
            shader!("output_vs"),
            shader!("motion_camera_ps"),
            Some(MOTION_FORMAT),
            None,
            &[],
        )?;
        let over_itself = Some((D3D12_COMPARISON_FUNC_GREATER_EQUAL, false));
        let movers = [
            build(
                shader!("motion_model_vs"),
                shader!("motion_model_ps"),
                Some(MOTION_FORMAT),
                over_itself,
                &layout[..1],
            )?,
            build(
                shader!("motion_posed_vs"),
                shader!("motion_model_ps"),
                Some(MOTION_FORMAT),
                over_itself,
                &layout,
            )?,
        ];
        let picture_depth = build(
            shader!("output_vs"),
            shader!("picture_depth_ps"),
            None,
            Some((D3D12_COMPARISON_FUNC_ALWAYS, true)),
            &[],
        )?;
        Ok(Self {
            root,
            camera,
            movers,
            picture_depth,
        })
    }
}

/// What the last frame saw.
struct Last {
    view_projection: DMat4,
    eye: Vec3,
    forward: Vec3,
    time: Instant,
}

/// The upscaling of one world, for one size of the scene and of the picture.
pub(super) struct Upscaling {
    context: fsr::Context,
    motion: ID3D12Resource,
    /// The scene at the size of the picture, which the bloom and the output read.
    pub(super) output: ID3D12Resource,
    /// The depth at the size of the picture, for the guides, which `PICTURE_DSV` views.
    _depth: ID3D12Resource,
    pub(super) render: [u32; 2],
    pub(super) picture: [u32; 2],
    /// The frames drawn, which the jitter follows.
    frames: u64,
    accumulated: u32,
    /// The jitter of the frame being recorded, in pixels of the scene.
    pub(super) jitter: [f32; 2],
    last: Option<Last>,
}

impl Upscaling {
    /// The GPU must be idle.
    pub(super) unsafe fn new(
        upscaler: &Upscaler,
        world_rtv: &Descriptors,
        world_dsv: &Descriptors,
        srv: &Descriptors,
        device: &ID3D12Device,
        render: [u32; 2],
        picture: [u32; 2],
    ) -> std::result::Result<Self, String> {
        let context = fsr::Context::new(upscaler.fsr.clone(), device, render, picture)?;
        let failed = |error| format!("the targets of the upscaling could not be made: {error}");
        let motion = resource(
            device,
            D3D12_HEAP_TYPE_DEFAULT,
            &texture(
                render[0],
                render[1],
                MOTION_FORMAT,
                D3D12_RESOURCE_FLAG_ALLOW_RENDER_TARGET,
            ),
            SAMPLE_STATE,
            None,
        )
        .map_err(failed)?;
        label(&motion, "FSR motion vectors", Category::Targets);
        device.CreateRenderTargetView(&motion, None, world_rtv.cpu(MOTION_RTV));
        let output = resource(
            device,
            D3D12_HEAP_TYPE_DEFAULT,
            &texture(
                picture[0],
                picture[1],
                SCENE_FORMAT,
                // The depth of field draws over what FSR writes.
                D3D12_RESOURCE_FLAG_ALLOW_UNORDERED_ACCESS
                    | D3D12_RESOURCE_FLAG_ALLOW_RENDER_TARGET,
            ),
            SAMPLE_STATE,
            None,
        )
        .map_err(failed)?;
        label(&output, "FSR output", Category::Targets);
        device.CreateShaderResourceView(&output, None, srv.cpu(UPSCALED_SRV));
        let depth = resource(
            device,
            D3D12_HEAP_TYPE_DEFAULT,
            &texture(
                picture[0],
                picture[1],
                DEPTH_FORMAT,
                D3D12_RESOURCE_FLAG_ALLOW_DEPTH_STENCIL,
            ),
            D3D12_RESOURCE_STATE_DEPTH_WRITE,
            Some(&depth_clear(CAMERA_DEPTH_CLEAR)),
        )
        .map_err(failed)?;
        label(&depth, "Depth at the picture's size", Category::Targets);
        device.CreateDepthStencilView(&depth, None, world_dsv.cpu(PICTURE_DSV));
        Ok(Self {
            context,
            motion,
            output,
            _depth: depth,
            render,
            picture,
            frames: 0,
            accumulated: 0,
            jitter: [0.0; 2],
            last: None,
        })
    }

    /// The version of FSR that runs.
    pub(super) fn version(&self) -> &str {
        &self.context.version
    }

    /// Whether a view that stands still has become as fine as it will.
    pub(super) fn settled(&self) -> bool {
        self.accumulated >= SETTLED_AFTER
    }

    /// Shifts the camera of the next frame.
    pub(super) fn jitter(&mut self, frame: &mut Frame) {
        self.jitter = upscale::jitter(self.frames, self.render[0], self.picture[0]);
        self.frames += 1;
        frame.jitter(self.jitter, self.picture);
    }

    /// The jitter of the frame in device coordinates.
    fn jitter_ndc(&self) -> [f32; 2] {
        [
            2.0 * self.jitter[0] / self.render[0] as f32,
            -2.0 * self.jitter[1] / self.render[1] as f32,
        ]
    }

    fn constants(&self, matrix: Mat4) -> [f32; CONSTANTS as usize] {
        let mut values = [0.0; CONSTANTS as usize];
        values[..16].copy_from_slice(&matrix.to_cols_array());
        values[16..18].copy_from_slice(&self.jitter_ndc());
        values[18..].copy_from_slice(&self.picture.map(|side| side as f32));
        values
    }
}

impl World {
    /// Records the motion of the scene of `frame`, then its upscaling, once the scene is
    /// drawn and its depth written. The descriptor heaps, the root signature and the
    /// pipeline of the list are others afterwards.
    pub(super) unsafe fn upscale(
        &mut self,
        gpu: &Shared,
        i: usize,
        frame: &Frame,
        camera: &Camera,
        reactive: bool,
        sharpness: f32,
    ) -> crate::AppResult<()> {
        let (Some(upscaler), Some(upscaling), Some(targets)) =
            (&gpu.upscaler, &mut self.upscaling, &self.targets)
        else {
            return Ok(());
        };
        let list = &gpu.list;
        let now = Instant::now();
        let steady = Mat4::from_cols_array(&frame.steady_view_projection).as_dmat4();
        let (eye, forward) = (camera.eye, camera.forward());
        let last = upscaling.last.replace(Last {
            view_projection: steady,
            eye,
            forward,
            time: now,
        });
        // What was accumulated is of no use after a jump.
        let reset = last
            .as_ref()
            .is_none_or(|last| last.eye.distance(eye) > 100.0 || last.forward.dot(forward) < 0.85);
        upscaling.accumulated = match &last {
            Some(last) if !reset && last.view_projection == steady => {
                upscaling.accumulated.saturating_add(1)
            }
            _ => 0,
        };
        let frame_ms = last.as_ref().map_or(16.7, |last| {
            (now.duration_since(last.time).as_secs_f32() * 1000.0).clamp(1.0, 100.0)
        });
        let before = last.map_or(steady, |last| last.view_projection);
        let jittered = Mat4::from_cols_array(&frame.view_projection).as_dmat4();

        // The motion of what stands still, from the depth.
        transition(
            list,
            &targets.depth,
            D3D12_RESOURCE_STATE_DEPTH_WRITE,
            SAMPLE_STATE,
        );
        transition(
            list,
            &upscaling.motion,
            SAMPLE_STATE,
            D3D12_RESOURCE_STATE_RENDER_TARGET,
        );
        let motion_target = self.rtv.cpu(MOTION_RTV);
        list.SetGraphicsRootSignature(&upscaler.pipes.root);
        list.SetDescriptorHeaps(&[Some(self.srv.heap.clone())]);
        list.SetGraphicsRootConstantBufferView(0, self.slots[i].constants.GetGPUVirtualAddress());
        list.SetGraphicsRootDescriptorTable(DEPTH_ROOT, self.srv.gpu(DEPTH_SRV));
        list.SetGraphicsRootDescriptorTable(WATER_ROOT, self.srv.gpu(WATER_SRV));
        let values = upscaling.constants((before * jittered.inverse()).as_mat4());
        list.SetGraphicsRoot32BitConstants(CONSTANTS_ROOT, CONSTANTS, values.as_ptr().cast(), 0);
        gpu.viewport(upscaling.render[0], upscaling.render[1]);
        list.OMSetRenderTargets(1, Some(&motion_target), false, None);
        list.SetPipelineState(&upscaler.pipes.camera);
        list.IASetPrimitiveTopology(D3D_PRIMITIVE_TOPOLOGY_TRIANGLELIST);
        drew();
        list.DrawInstanced(3, 1, 0, 0);
        transition(
            list,
            &targets.depth,
            SAMPLE_STATE,
            D3D12_RESOURCE_STATE_DEPTH_WRITE,
        );

        // Then that of the models that moved, over it.
        let values = upscaling.constants(before.as_mat4());
        list.SetGraphicsRoot32BitConstants(CONSTANTS_ROOT, CONSTANTS, values.as_ptr().cast(), 0);
        list.OMSetRenderTargets(
            1,
            Some(&motion_target),
            false,
            Some(&self.dsv.cpu(super::layout::DEPTH_DSV)),
        );
        let [rigid, posed] = &upscaler.pipes.movers;
        self.scene
            .models
            .draw_motion(&gpu.device, list, i, eye, [rigid, posed])?;
        transition(
            list,
            &upscaling.motion,
            D3D12_RESOURCE_STATE_RENDER_TARGET,
            SAMPLE_STATE,
        );

        transition(
            list,
            &targets.depth,
            D3D12_RESOURCE_STATE_DEPTH_WRITE,
            SAMPLE_STATE,
        );
        transition(list, &upscaling.output, SAMPLE_STATE, UAV);
        let result = upscaling.context.dispatch(
            list,
            [
                &targets.color,
                &targets.depth,
                &upscaling.motion,
                &upscaling.output,
            ],
            // Where transparent surfaces or particles were laid over the scene this frame.
            targets.reactive.as_ref().filter(|_| reactive),
            fsr::Inputs {
                jitter: upscaling.jitter,
                sharpness,
                frame_ms,
                reset,
                near_m: camera.lens.near_m,
                fov_radians: camera.lens.fov_deg.to_radians(),
            },
        );
        transition(list, &upscaling.output, UAV, SAMPLE_STATE);
        transition(
            list,
            &targets.depth,
            SAMPLE_STATE,
            D3D12_RESOURCE_STATE_DEPTH_WRITE,
        );
        Ok(result?)
    }

    /// Writes the depth of the scene at the size of the picture, and returns where, for
    /// what is drawn over the upscaled picture. The main root signature is bound again
    /// afterwards, with the constants at `constants`.
    pub(super) unsafe fn picture_depth(
        &self,
        gpu: &Shared,
        targets: &Targets,
        constants: u64,
    ) -> Option<D3D12_CPU_DESCRIPTOR_HANDLE> {
        let (upscaler, upscaling) = (gpu.upscaler.as_ref()?, self.upscaling.as_ref()?);
        let list = &gpu.list;
        let target = self.dsv.cpu(PICTURE_DSV);
        transition(
            list,
            &targets.depth,
            D3D12_RESOURCE_STATE_DEPTH_WRITE,
            SAMPLE_STATE,
        );
        list.SetGraphicsRootSignature(&upscaler.pipes.root);
        list.SetGraphicsRootConstantBufferView(0, constants);
        list.SetGraphicsRootDescriptorTable(DEPTH_ROOT, self.srv.gpu(DEPTH_SRV));
        let values = upscaling.constants(Mat4::IDENTITY);
        list.SetGraphicsRoot32BitConstants(CONSTANTS_ROOT, CONSTANTS, values.as_ptr().cast(), 0);
        gpu.viewport(upscaling.picture[0], upscaling.picture[1]);
        list.OMSetRenderTargets(0, None, false, Some(&target));
        list.SetPipelineState(&upscaler.pipes.picture_depth);
        list.IASetPrimitiveTopology(D3D_PRIMITIVE_TOPOLOGY_TRIANGLELIST);
        drew();
        list.DrawInstanced(3, 1, 0, 0);
        transition(
            list,
            &targets.depth,
            SAMPLE_STATE,
            D3D12_RESOURCE_STATE_DEPTH_WRITE,
        );
        list.SetGraphicsRootSignature(&gpu.pipes.root);
        list.SetGraphicsRootConstantBufferView(0, constants);
        Some(target)
    }
}
