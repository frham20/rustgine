//! The preview of the tree editor, drawn by the GPU into a picture that the
//! interface shows like an icon. It is a small pass of its own and does not use
//! the scene or the map: a sky and ground from the camera's rays, the tree as
//! two draws (bark and needle cards), its triangle edges, or its skeleton. It
//! draws into 4x multisampled targets of display colours and resolves into the
//! texture that the interface samples, so the interface treats the picture as
//! it treats the icons, in the colours of the style, and HDR needs no special
//! case.

use super::{
    icon_atlas::with_mips,
    imgui::{user_texture_id, PREVIEW_SLOT},
    layout::{PREVIEW_DSV, PREVIEW_RTV, PREVIEW_SRV, SAMPLE_STATE},
    sampled_texture::upload_mips,
    Renderer,
};
use crate::{
    gpu::{
        buffer, depth_clear, resource, texture, transition, upload, upload_to_gpu, DEPTH_FORMAT,
    },
    pipeline::{root_descriptor, serialize_signature, shader},
    trees::{
        model::{TreeMesh, Vertex},
        texture::needle_spray,
        view::{OrbitCamera, ViewMode, ViewSettings, FOV_Y},
    },
};
use dear_imgui_rs::TextureId;
use glam::Vec3;
use std::mem::{size_of, ManuallyDrop};
use windows::{
    core::{s, Result},
    Win32::{
        Foundation::RECT,
        Graphics::{
            Direct3D::{D3D_PRIMITIVE_TOPOLOGY_LINELIST, D3D_PRIMITIVE_TOPOLOGY_TRIANGLELIST},
            Direct3D12::*,
            Dxgi::Common::*,
        },
    },
};

/// The format of the picture and of the target that it is resolved from.
const FORMAT: DXGI_FORMAT = DXGI_FORMAT_R8G8B8A8_UNORM;
const SAMPLES: DXGI_SAMPLE_DESC = DXGI_SAMPLE_DESC {
    Count: 4,
    Quality: 0,
};
/// The levels of the picture of a spray, down to one texel across.
const SPRAY_MIPS: usize = 8;

/// What the editor asks the preview to draw in one frame.
pub struct TreePreviewFrame<'a> {
    /// The size of the picture in pixels.
    pub size: [u32; 2],
    pub mesh: &'a TreeMesh,
    /// Changes with the mesh, so that the buffers are filled again.
    pub mesh_serial: u64,
    pub camera: OrbitCamera,
    pub view: ViewSettings,
    /// The tint of the needles, 0 to 1.
    pub tone: f32,
}

/// The texture that the interface draws to show the preview.
pub fn preview_texture() -> TextureId {
    user_texture_id(PREVIEW_SLOT)
}

/// The constants of the shaders, as `Preview` in `tree_preview.hlsl`.
#[repr(C)]
struct Constants {
    view_projection: [f32; 16],
    eye_tone: [f32; 4],
    sun_ground: [f32; 4],
    forward_tan: [f32; 4],
    right_aspect: [f32; 4],
    up: [f32; 4],
    scene_info: [f32; 4],
    modes: [f32; 4],
}

// A root constant buffer view wants its data on a 256 byte boundary.
const CONSTANT_BYTES: u64 = size_of::<Constants>()
    .next_multiple_of(D3D12_CONSTANT_BUFFER_DATA_PLACEMENT_ALIGNMENT as usize)
    as u64;

const ROOT_CONSTANTS: u32 = 0;
const ROOT_MATERIAL: u32 = 1;
const ROOT_SPRAY: u32 = 2;
const MATERIAL_BARK: u32 = 0;
const MATERIAL_NEEDLES: u32 = 1;
const MATERIAL_TRUNK_LINE: u32 = 2;
const MATERIAL_BRANCH_LINE: u32 = 3;

/// The pipelines of the pass and the texture of a spray of needles.
pub(super) struct TreePreviewGpu {
    root: ID3D12RootSignature,
    background: ID3D12PipelineState,
    surface: ID3D12PipelineState,
    wire: ID3D12PipelineState,
    lines: ID3D12PipelineState,
    _spray: ID3D12Resource,
    targets: Option<Targets>,
    mesh: Option<MeshBuffers>,
}

/// The multisampled targets and the picture that they resolve into.
struct Targets {
    color: ID3D12Resource,
    _depth: ID3D12Resource,
    picture: ID3D12Resource,
    size: [u32; 2],
}

struct MeshBuffers {
    vertices: ID3D12Resource,
    indices: ID3D12Resource,
    /// The skeleton as pairs of points; the trunk's come first.
    lines: ID3D12Resource,
    serial: u64,
    index_count: u32,
    needle_start: u32,
    line_count: u32,
    trunk_line_count: u32,
}

/// The pass's pipeline states differ in these.
struct State<'a> {
    vertex: D3D12_SHADER_BYTECODE,
    pixel: D3D12_SHADER_BYTECODE,
    layout: &'a [D3D12_INPUT_ELEMENT_DESC],
    topology: D3D12_PRIMITIVE_TOPOLOGY_TYPE,
    fill: D3D12_FILL_MODE,
    depth_test: bool,
    depth_write: bool,
    depth_func: D3D12_COMPARISON_FUNC,
    bias: i32,
}

unsafe fn pipeline(
    device: &ID3D12Device,
    root: &ID3D12RootSignature,
    state: &State,
) -> Result<ID3D12PipelineState> {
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
    let mut desc = D3D12_GRAPHICS_PIPELINE_STATE_DESC {
        pRootSignature: ManuallyDrop::new(Some(root.clone())),
        VS: state.vertex,
        PS: state.pixel,
        BlendState: D3D12_BLEND_DESC {
            RenderTarget: [blend; 8],
            ..Default::default()
        },
        SampleMask: u32::MAX,
        RasterizerState: D3D12_RASTERIZER_DESC {
            FillMode: state.fill,
            CullMode: D3D12_CULL_MODE_NONE,
            DepthClipEnable: true.into(),
            DepthBias: state.bias,
            SlopeScaledDepthBias: if state.bias < 0 { -2.0 } else { 0.0 },
            ..Default::default()
        },
        DepthStencilState: D3D12_DEPTH_STENCIL_DESC {
            DepthEnable: state.depth_test.into(),
            DepthWriteMask: if state.depth_write {
                D3D12_DEPTH_WRITE_MASK_ALL
            } else {
                D3D12_DEPTH_WRITE_MASK_ZERO
            },
            DepthFunc: state.depth_func,
            FrontFace: stencil,
            BackFace: stencil,
            ..Default::default()
        },
        InputLayout: D3D12_INPUT_LAYOUT_DESC {
            pInputElementDescs: state.layout.as_ptr(),
            NumElements: state.layout.len() as u32,
        },
        PrimitiveTopologyType: state.topology,
        NumRenderTargets: 1,
        DSVFormat: DEPTH_FORMAT,
        SampleDesc: SAMPLES,
        ..Default::default()
    };
    desc.RTVFormats[0] = FORMAT;
    let result = device.CreateGraphicsPipelineState(&desc);
    ManuallyDrop::drop(&mut desc.pRootSignature);
    result
}

fn element(
    name: windows::core::PCSTR,
    format: DXGI_FORMAT,
    offset: usize,
) -> D3D12_INPUT_ELEMENT_DESC {
    D3D12_INPUT_ELEMENT_DESC {
        SemanticName: name,
        Format: format,
        AlignedByteOffset: offset as u32,
        InputSlotClass: D3D12_INPUT_CLASSIFICATION_PER_VERTEX_DATA,
        ..Default::default()
    }
}

impl TreePreviewGpu {
    pub(super) unsafe fn new(
        device: &ID3D12Device,
        list: &ID3D12GraphicsCommandList,
        spray_srv: D3D12_CPU_DESCRIPTOR_HANDLE,
        staging: &mut Vec<ID3D12Resource>,
    ) -> Result<Self> {
        let spray_range = D3D12_DESCRIPTOR_RANGE {
            RangeType: D3D12_DESCRIPTOR_RANGE_TYPE_SRV,
            NumDescriptors: 1,
            ..Default::default()
        };
        let params = [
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
            D3D12_ROOT_PARAMETER {
                ParameterType: D3D12_ROOT_PARAMETER_TYPE_DESCRIPTOR_TABLE,
                ShaderVisibility: D3D12_SHADER_VISIBILITY_PIXEL,
                Anonymous: D3D12_ROOT_PARAMETER_0 {
                    DescriptorTable: D3D12_ROOT_DESCRIPTOR_TABLE {
                        NumDescriptorRanges: 1,
                        pDescriptorRanges: &spray_range,
                    },
                },
            },
        ];
        let sampler = D3D12_STATIC_SAMPLER_DESC {
            Filter: D3D12_FILTER_ANISOTROPIC,
            AddressU: D3D12_TEXTURE_ADDRESS_MODE_CLAMP,
            AddressV: D3D12_TEXTURE_ADDRESS_MODE_CLAMP,
            AddressW: D3D12_TEXTURE_ADDRESS_MODE_CLAMP,
            MaxAnisotropy: 8,
            ComparisonFunc: D3D12_COMPARISON_FUNC_ALWAYS,
            MaxLOD: f32::MAX,
            ShaderVisibility: D3D12_SHADER_VISIBILITY_PIXEL,
            ..Default::default()
        };
        let root = serialize_signature(
            device,
            &D3D12_ROOT_SIGNATURE_DESC {
                NumParameters: params.len() as u32,
                pParameters: params.as_ptr(),
                NumStaticSamplers: 1,
                pStaticSamplers: &sampler,
                Flags: D3D12_ROOT_SIGNATURE_FLAG_ALLOW_INPUT_ASSEMBLER_INPUT_LAYOUT,
            },
        )?;
        let tree_layout = [
            element(s!("POSITION"), DXGI_FORMAT_R32G32B32_FLOAT, 0),
            element(s!("NORMAL"), DXGI_FORMAT_R32G32B32_FLOAT, 12),
            element(s!("TEXCOORD"), DXGI_FORMAT_R32G32_FLOAT, 24),
            element(s!("OCCLUSION"), DXGI_FORMAT_R32_FLOAT, 32),
        ];
        let line_layout = [element(s!("POSITION"), DXGI_FORMAT_R32G32B32_FLOAT, 0)];
        let triangles = D3D12_PRIMITIVE_TOPOLOGY_TYPE_TRIANGLE;
        let background = pipeline(
            device,
            &root,
            &State {
                vertex: shader!("output_vs"),
                pixel: shader!("tree_background_ps"),
                layout: &[],
                topology: triangles,
                fill: D3D12_FILL_MODE_SOLID,
                depth_test: false,
                depth_write: false,
                depth_func: D3D12_COMPARISON_FUNC_ALWAYS,
                bias: 0,
            },
        )?;
        let surface = pipeline(
            device,
            &root,
            &State {
                vertex: shader!("tree_vs"),
                pixel: shader!("tree_ps"),
                layout: &tree_layout,
                topology: triangles,
                fill: D3D12_FILL_MODE_SOLID,
                depth_test: true,
                depth_write: true,
                depth_func: D3D12_COMPARISON_FUNC_LESS,
                bias: 0,
            },
        )?;
        let wire = pipeline(
            device,
            &root,
            &State {
                vertex: shader!("tree_vs"),
                pixel: shader!("tree_wire_ps"),
                layout: &tree_layout,
                topology: triangles,
                fill: D3D12_FILL_MODE_WIREFRAME,
                depth_test: true,
                depth_write: false,
                depth_func: D3D12_COMPARISON_FUNC_LESS_EQUAL,
                bias: -2000,
            },
        )?;
        let lines = pipeline(
            device,
            &root,
            &State {
                vertex: shader!("tree_line_vs"),
                pixel: shader!("tree_line_ps"),
                layout: &line_layout,
                topology: D3D12_PRIMITIVE_TOPOLOGY_TYPE_LINE,
                fill: D3D12_FILL_MODE_SOLID,
                depth_test: false,
                depth_write: false,
                depth_func: D3D12_COMPARISON_FUNC_ALWAYS,
                bias: 0,
            },
        )?;
        let picture = needle_spray();
        let mut desc = texture(
            picture.size[0],
            picture.size[1],
            DXGI_FORMAT_R8G8B8A8_UNORM,
            D3D12_RESOURCE_FLAG_NONE,
        );
        desc.MipLevels = SPRAY_MIPS as u16;
        let data = with_mips(picture.rgba, picture.size, SPRAY_MIPS);
        let spray = upload_mips(device, list, spray_srv, staging, &desc, &[&data])?;
        Ok(Self {
            root,
            background,
            surface,
            wire,
            lines,
            _spray: spray,
            targets: None,
            mesh: None,
        })
    }
}

/// The skeleton as pairs of points, and how many of them belong to the trunk.
fn skeleton_lines(mesh: &TreeMesh) -> (Vec<[f32; 3]>, u32) {
    let mut points = Vec::new();
    let mut trunk = 0;
    for (index, line) in mesh.skeleton.iter().enumerate() {
        for pair in line.windows(2) {
            points.push(pair[0].to_array());
            points.push(pair[1].to_array());
        }
        if index == 0 {
            trunk = points.len() as u32;
        }
    }
    (points, trunk)
}

impl Renderer {
    /// Makes the targets of the preview match `size`. Call before the frame's
    /// commands are recorded.
    pub(super) unsafe fn fit_tree_preview(&mut self, size: [u32; 2]) -> Result<()> {
        if self
            .tree_preview
            .targets
            .as_ref()
            .is_some_and(|targets| targets.size == size)
        {
            return Ok(());
        }
        // The old targets may still be in use by the GPU.
        self.idle()?;
        let mut color_desc = texture(
            size[0],
            size[1],
            FORMAT,
            D3D12_RESOURCE_FLAG_ALLOW_RENDER_TARGET,
        );
        color_desc.SampleDesc = SAMPLES;
        let color = resource(
            &self.device,
            D3D12_HEAP_TYPE_DEFAULT,
            &color_desc,
            D3D12_RESOURCE_STATE_RENDER_TARGET,
            Some(&D3D12_CLEAR_VALUE {
                Format: FORMAT,
                Anonymous: D3D12_CLEAR_VALUE_0 { Color: [0.0; 4] },
            }),
        )?;
        let mut depth_desc = texture(
            size[0],
            size[1],
            DEPTH_FORMAT,
            D3D12_RESOURCE_FLAG_ALLOW_DEPTH_STENCIL,
        );
        depth_desc.SampleDesc = SAMPLES;
        let depth = resource(
            &self.device,
            D3D12_HEAP_TYPE_DEFAULT,
            &depth_desc,
            D3D12_RESOURCE_STATE_DEPTH_WRITE,
            Some(&depth_clear(1.0)),
        )?;
        let picture = resource(
            &self.device,
            D3D12_HEAP_TYPE_DEFAULT,
            &texture(size[0], size[1], FORMAT, D3D12_RESOURCE_FLAG_NONE),
            SAMPLE_STATE,
            None,
        )?;
        self.device
            .CreateRenderTargetView(&color, None, self.rtv.cpu(PREVIEW_RTV));
        self.device
            .CreateDepthStencilView(&depth, None, self.dsv.cpu(PREVIEW_DSV));
        self.overlay
            .set_user_texture(&self.device, &self.srv, PREVIEW_SLOT, &picture);
        self.tree_preview.targets = Some(Targets {
            color,
            _depth: depth,
            picture,
            size,
        });
        Ok(())
    }

    /// Records the pass that draws the preview in the frame slot `i`, after
    /// `fit_tree_preview`.
    pub(super) unsafe fn record_tree_preview(
        &mut self,
        i: usize,
        frame: &TreePreviewFrame<'_>,
    ) -> Result<()> {
        let list = &self.list;
        let gpu = &mut self.tree_preview;
        let slot = &mut self.slots[i];

        // The buffers of the mesh, replaced when it changed. The old ones may
        // still be read by a frame in flight, so they wait in the slot's list.
        if gpu
            .mesh
            .as_ref()
            .is_none_or(|mesh| mesh.serial != frame.mesh_serial)
        {
            let staging = &mut slot.overlay_staging;
            let (points, trunk_line_count) = skeleton_lines(frame.mesh);
            let buffers = MeshBuffers {
                vertices: upload_to_gpu(
                    &self.device,
                    list,
                    &frame.mesh.vertices,
                    D3D12_RESOURCE_STATE_VERTEX_AND_CONSTANT_BUFFER,
                    staging,
                )?,
                indices: upload_to_gpu(
                    &self.device,
                    list,
                    &frame.mesh.indices,
                    D3D12_RESOURCE_STATE_INDEX_BUFFER,
                    staging,
                )?,
                lines: upload_to_gpu(
                    &self.device,
                    list,
                    &points,
                    D3D12_RESOURCE_STATE_VERTEX_AND_CONSTANT_BUFFER,
                    staging,
                )?,
                serial: frame.mesh_serial,
                index_count: frame.mesh.indices.len() as u32,
                needle_start: frame.mesh.needle_start as u32,
                line_count: points.len() as u32,
                trunk_line_count,
            };
            if let Some(old) = gpu.mesh.replace(buffers) {
                staging.extend([old.vertices, old.indices, old.lines]);
            }
        }
        let (Some(targets), Some(mesh)) = (gpu.targets.as_ref(), gpu.mesh.as_ref()) else {
            return Ok(());
        };

        // The constants, in the buffer of this frame slot.
        if slot.preview_constants.is_none() {
            slot.preview_constants = Some(buffer(
                &self.device,
                CONSTANT_BYTES,
                D3D12_HEAP_TYPE_UPLOAD,
                D3D12_RESOURCE_STATE_GENERIC_READ,
            )?);
        }
        let constants_buffer = slot.preview_constants.as_ref().unwrap();
        let [width, height] = frame.size.map(|side| side as f32);
        let aspect = width / height;
        let (forward, right, up) = frame.camera.basis();
        let eye = frame.camera.eye();
        let sun = frame.view.sun();
        let widen = |v: Vec3, w: f32| [v.x, v.y, v.z, w];
        let constants = Constants {
            view_projection: frame.camera.view_projection(aspect).to_cols_array(),
            eye_tone: widen(eye, frame.tone),
            sun_ground: widen(sun, f32::from(u8::from(frame.view.ground))),
            forward_tan: widen(forward, (FOV_Y * 0.5).tan()),
            right_aspect: widen(right, aspect),
            up: widen(up, 0.0),
            scene_info: [
                frame.mesh.crown_diameter() * 0.5,
                frame.mesh.max.y,
                width,
                height,
            ],
            modes: [
                match frame.view.mode {
                    ViewMode::Lit => 0.0,
                    ViewMode::Wireframe => 1.0,
                    ViewMode::Skeleton => 2.0,
                },
                0.0,
                0.0,
                0.0,
            ],
        };
        upload(constants_buffer, std::slice::from_ref(&constants))?;

        list.SetDescriptorHeaps(&[Some(self.srv.heap.clone())]);
        list.SetGraphicsRootSignature(&gpu.root);
        list.SetGraphicsRootConstantBufferView(
            ROOT_CONSTANTS,
            constants_buffer.GetGPUVirtualAddress(),
        );
        list.SetGraphicsRootDescriptorTable(ROOT_SPRAY, self.srv.gpu(PREVIEW_SRV));
        let target = self.rtv.cpu(PREVIEW_RTV);
        let depth = self.dsv.cpu(PREVIEW_DSV);
        list.OMSetRenderTargets(1, Some(&target), false, Some(&depth));
        list.ClearRenderTargetView(target, &[0.0; 4], None);
        list.ClearDepthStencilView(depth, D3D12_CLEAR_FLAG_DEPTH, 1.0, 0, &[]);
        list.RSSetViewports(&[D3D12_VIEWPORT {
            Width: width,
            Height: height,
            MaxDepth: 1.0,
            ..Default::default()
        }]);
        list.RSSetScissorRects(&[RECT {
            left: 0,
            top: 0,
            right: frame.size[0] as i32,
            bottom: frame.size[1] as i32,
        }]);
        list.IASetPrimitiveTopology(D3D_PRIMITIVE_TOPOLOGY_TRIANGLELIST);

        list.SetPipelineState(&gpu.background);
        list.DrawInstanced(3, 1, 0, 0);

        if frame.view.mode == ViewMode::Skeleton {
            list.SetPipelineState(&gpu.lines);
            list.IASetPrimitiveTopology(D3D_PRIMITIVE_TOPOLOGY_LINELIST);
            list.IASetVertexBuffers(
                0,
                Some(&[D3D12_VERTEX_BUFFER_VIEW {
                    BufferLocation: mesh.lines.GetGPUVirtualAddress(),
                    SizeInBytes: mesh.line_count * size_of::<[f32; 3]>() as u32,
                    StrideInBytes: size_of::<[f32; 3]>() as u32,
                }]),
            );
            list.SetGraphicsRoot32BitConstant(ROOT_MATERIAL, MATERIAL_TRUNK_LINE, 0);
            list.DrawInstanced(mesh.trunk_line_count, 1, 0, 0);
            list.SetGraphicsRoot32BitConstant(ROOT_MATERIAL, MATERIAL_BRANCH_LINE, 0);
            list.DrawInstanced(
                mesh.line_count - mesh.trunk_line_count,
                1,
                mesh.trunk_line_count,
                0,
            );
        } else {
            list.IASetVertexBuffers(
                0,
                Some(&[D3D12_VERTEX_BUFFER_VIEW {
                    BufferLocation: mesh.vertices.GetGPUVirtualAddress(),
                    SizeInBytes: (frame.mesh.vertices.len() * size_of::<Vertex>()) as u32,
                    StrideInBytes: size_of::<Vertex>() as u32,
                }]),
            );
            list.IASetIndexBuffer(Some(&D3D12_INDEX_BUFFER_VIEW {
                BufferLocation: mesh.indices.GetGPUVirtualAddress(),
                SizeInBytes: mesh.index_count * 4,
                Format: DXGI_FORMAT_R32_UINT,
            }));
            list.SetPipelineState(&gpu.surface);
            list.SetGraphicsRoot32BitConstant(ROOT_MATERIAL, MATERIAL_BARK, 0);
            list.DrawIndexedInstanced(mesh.needle_start, 1, 0, 0, 0);
            list.SetGraphicsRoot32BitConstant(ROOT_MATERIAL, MATERIAL_NEEDLES, 0);
            list.DrawIndexedInstanced(
                mesh.index_count - mesh.needle_start,
                1,
                mesh.needle_start,
                0,
                0,
            );
            if frame.view.mode == ViewMode::Wireframe {
                list.SetPipelineState(&gpu.wire);
                list.DrawIndexedInstanced(mesh.index_count, 1, 0, 0, 0);
            }
        }

        // Resolves the samples into the picture, which goes back to the state in
        // which the interface samples it.
        transition(
            list,
            &targets.color,
            D3D12_RESOURCE_STATE_RENDER_TARGET,
            D3D12_RESOURCE_STATE_RESOLVE_SOURCE,
        );
        transition(
            list,
            &targets.picture,
            SAMPLE_STATE,
            D3D12_RESOURCE_STATE_RESOLVE_DEST,
        );
        list.ResolveSubresource(&targets.picture, 0, &targets.color, 0, FORMAT);
        transition(
            list,
            &targets.picture,
            D3D12_RESOURCE_STATE_RESOLVE_DEST,
            SAMPLE_STATE,
        );
        transition(
            list,
            &targets.color,
            D3D12_RESOURCE_STATE_RESOLVE_SOURCE,
            D3D12_RESOURCE_STATE_RENDER_TARGET,
        );
        Ok(())
    }
}
