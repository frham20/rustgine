//! The preview of the tree editor, drawn by the GPU into a picture that the
//! interface shows. The tree is drawn with four samples a pixel, then resolved.
//! The picture holds display colours, so the interface draws it like the icons,
//! in the colours of the style, and it follows the display in HDR as the rest
//! of the interface does.

use super::{
    imgui::{user_texture_id, PREVIEW_SLOT},
    layout::{PREVIEW_DSV, PREVIEW_RTV, SAMPLE_STATE, TREE_SRV},
    sampled_texture::{rgba_mips, upload_mips},
    Renderer,
};
use crate::{
    gpu::*,
    pipeline::{serialize_signature, shader},
    trees::{
        model::{TreeMesh, Vertex},
        texture::{Maps, Texture},
        view::{OrbitCamera, ViewMode, ViewSettings, FOV_Y},
    },
};
use dear_imgui_rs::TextureId;
use glam::Vec3;
use std::mem::{size_of, size_of_val, ManuallyDrop};
use windows::{
    core::{s, Result, PCSTR},
    Win32::{
        Foundation::RECT,
        Graphics::{Direct3D::D3D_PRIMITIVE_TOPOLOGY_TRIANGLELIST, Direct3D12::*, Dxgi::Common::*},
    },
};

const SAMPLES: u32 = 4;
// The root parameters of the preview.
const CONSTANTS_ROOT: u32 = 0;
const NEEDLES_ROOT: u32 = 1;
const TEXTURES_ROOT: u32 = 2;
// The pictures of the tree, `t0` to `t2`: the cards, then the colour and the
// normals of the bark.
pub(super) const TEXTURE_COUNT: usize = 3;

/// What the preview panel shows in one frame.
pub struct TreePreview<'a> {
    /// Size of the picture in pixels.
    pub size: [u32; 2],
    pub mesh: &'a TreeMesh,
    /// Changes with the mesh.
    pub serial: u64,
    /// The picture on the cards of the foliage: the spray of needles, or the
    /// two views of a billboard.
    pub cards: &'a Texture,
    pub bark: &'a Maps,
    pub camera: OrbitCamera,
    pub view: ViewSettings,
}

/// The texture that the interface draws to show the preview.
pub fn preview_texture() -> TextureId {
    user_texture_id(PREVIEW_SLOT)
}

/// The `Preview` block of `shaders/tree_preview.hlsl`.
#[repr(C)]
struct Constants {
    eye: Vec3,
    tan_half_fov: f32,
    forward: Vec3,
    aspect: f32,
    right: Vec3,
    mode: u32,
    up: Vec3,
    ground: u32,
    sun: Vec3,
    crown_radius: f32,
    size: [f32; 2],
    tree_height: f32,
}

/// A segment of the skeleton, as the line vertex shader reads it.
#[repr(C)]
struct Segment {
    from: Vec3,
    to: Vec3,
    trunk: f32,
}

const _: () = assert!(size_of::<Vertex>() == 36 && size_of::<Segment>() == 28);

/// The targets of one size of the picture.
struct PreviewTargets {
    size: [u32; 2],
    color: ID3D12Resource,
    _depth: ID3D12Resource,
    /// The resolved picture that the interface draws.
    picture: ID3D12Resource,
}

/// The tree on the GPU.
struct GpuMesh {
    serial: u64,
    /// The buffers that the views below point into.
    _buffers: [ID3D12Resource; 3],
    /// The pictures behind the descriptors of the preview.
    _textures: [ID3D12Resource; TEXTURE_COUNT],
    vertex_view: D3D12_VERTEX_BUFFER_VIEW,
    index_view: D3D12_INDEX_BUFFER_VIEW,
    segment_view: D3D12_VERTEX_BUFFER_VIEW,
    /// Indices of the bark, then of the needles.
    bark: u32,
    needles: u32,
    segment_count: u32,
}

pub(super) struct TreePreviewer {
    root: ID3D12RootSignature,
    sky: ID3D12PipelineState,
    tree: ID3D12PipelineState,
    wireframe: ID3D12PipelineState,
    lines: ID3D12PipelineState,
    targets: Option<PreviewTargets>,
    mesh: Option<GpuMesh>,
}

unsafe fn signature(device: &ID3D12Device) -> Result<ID3D12RootSignature> {
    let constants = |register, count| D3D12_ROOT_PARAMETER {
        ParameterType: D3D12_ROOT_PARAMETER_TYPE_32BIT_CONSTANTS,
        ShaderVisibility: D3D12_SHADER_VISIBILITY_ALL,
        Anonymous: D3D12_ROOT_PARAMETER_0 {
            Constants: D3D12_ROOT_CONSTANTS {
                ShaderRegister: register,
                RegisterSpace: 0,
                Num32BitValues: count,
            },
        },
    };
    let range = D3D12_DESCRIPTOR_RANGE {
        RangeType: D3D12_DESCRIPTOR_RANGE_TYPE_SRV,
        NumDescriptors: TEXTURE_COUNT as u32,
        ..Default::default()
    };
    let params = [
        constants(0, size_of::<Constants>() as u32 / 4),
        constants(1, 1),
        D3D12_ROOT_PARAMETER {
            ParameterType: D3D12_ROOT_PARAMETER_TYPE_DESCRIPTOR_TABLE,
            ShaderVisibility: D3D12_SHADER_VISIBILITY_PIXEL,
            Anonymous: D3D12_ROOT_PARAMETER_0 {
                DescriptorTable: D3D12_ROOT_DESCRIPTOR_TABLE {
                    NumDescriptorRanges: 1,
                    pDescriptorRanges: &range,
                },
            },
        },
    ];
    // The cards stop at their edges; the bark repeats.
    let sampler = |register, filter, address| D3D12_STATIC_SAMPLER_DESC {
        Filter: filter,
        AddressU: address,
        AddressV: address,
        AddressW: address,
        MaxAnisotropy: 8,
        ComparisonFunc: D3D12_COMPARISON_FUNC_ALWAYS,
        MaxLOD: f32::MAX,
        ShaderRegister: register,
        ShaderVisibility: D3D12_SHADER_VISIBILITY_PIXEL,
        ..Default::default()
    };
    let samplers = [
        sampler(
            0,
            D3D12_FILTER_MIN_MAG_MIP_LINEAR,
            D3D12_TEXTURE_ADDRESS_MODE_CLAMP,
        ),
        sampler(1, D3D12_FILTER_ANISOTROPIC, D3D12_TEXTURE_ADDRESS_MODE_WRAP),
    ];
    serialize_signature(
        device,
        &D3D12_ROOT_SIGNATURE_DESC {
            NumParameters: params.len() as u32,
            pParameters: params.as_ptr(),
            NumStaticSamplers: samplers.len() as u32,
            pStaticSamplers: samplers.as_ptr(),
            Flags: D3D12_ROOT_SIGNATURE_FLAG_ALLOW_INPUT_ASSEMBLER_INPUT_LAYOUT,
        },
    )
}

/// How a pipeline of the preview meets the depth buffer.
#[derive(Clone, Copy)]
enum Depth {
    /// Drawn over what is there: the sky and the skeleton.
    Ignored,
    Written,
    /// The edges of the triangles, over the triangles themselves.
    Wireframe,
}

unsafe fn pipeline(
    device: &ID3D12Device,
    root: &ID3D12RootSignature,
    vs: D3D12_SHADER_BYTECODE,
    ps: D3D12_SHADER_BYTECODE,
    layout: &[D3D12_INPUT_ELEMENT_DESC],
    depth: Depth,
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
    let mut rasterizer = D3D12_RASTERIZER_DESC {
        FillMode: D3D12_FILL_MODE_SOLID,
        CullMode: D3D12_CULL_MODE_NONE,
        DepthClipEnable: true.into(),
        MultisampleEnable: true.into(),
        ..Default::default()
    };
    if matches!(depth, Depth::Wireframe) {
        rasterizer.FillMode = D3D12_FILL_MODE_WIREFRAME;
        // Bias the lines slightly toward the camera so they pass against
        // their own surfaces.
        rasterizer.DepthBias = 2;
        rasterizer.SlopeScaledDepthBias = 1.0;
        rasterizer.DepthBiasClamp = 0.000002;
    }
    let mut desc = D3D12_GRAPHICS_PIPELINE_STATE_DESC {
        pRootSignature: ManuallyDrop::new(Some(root.clone())),
        VS: vs,
        PS: ps,
        BlendState: D3D12_BLEND_DESC {
            RenderTarget: [blend; 8],
            ..Default::default()
        },
        SampleMask: u32::MAX,
        RasterizerState: rasterizer,
        DepthStencilState: D3D12_DEPTH_STENCIL_DESC {
            DepthEnable: (!matches!(depth, Depth::Ignored)).into(),
            DepthWriteMask: if matches!(depth, Depth::Written) {
                D3D12_DEPTH_WRITE_MASK_ALL
            } else {
                D3D12_DEPTH_WRITE_MASK_ZERO
            },
            // The depth is reversed: nearer is greater.
            DepthFunc: D3D12_COMPARISON_FUNC_GREATER_EQUAL,
            FrontFace: stencil,
            BackFace: stencil,
            ..Default::default()
        },
        InputLayout: D3D12_INPUT_LAYOUT_DESC {
            pInputElementDescs: layout.as_ptr(),
            NumElements: layout.len() as u32,
        },
        PrimitiveTopologyType: D3D12_PRIMITIVE_TOPOLOGY_TYPE_TRIANGLE,
        NumRenderTargets: 1,
        DSVFormat: DEPTH_FORMAT,
        SampleDesc: DXGI_SAMPLE_DESC {
            Count: SAMPLES,
            Quality: 0,
        },
        ..Default::default()
    };
    desc.RTVFormats[0] = SDR_FORMAT;
    let state = device.CreateGraphicsPipelineState(&desc);
    ManuallyDrop::drop(&mut desc.pRootSignature);
    state
}

fn element(
    semantic: PCSTR,
    format: DXGI_FORMAT,
    offset: u32,
    class: D3D12_INPUT_CLASSIFICATION,
) -> D3D12_INPUT_ELEMENT_DESC {
    D3D12_INPUT_ELEMENT_DESC {
        SemanticName: semantic,
        Format: format,
        AlignedByteOffset: offset,
        InputSlotClass: class,
        InstanceDataStepRate: u32::from(class == D3D12_INPUT_CLASSIFICATION_PER_INSTANCE_DATA),
        ..Default::default()
    }
}

impl TreePreviewer {
    /// Makes the pipelines. A tree and its pictures are uploaded when it is
    /// first drawn.
    pub(super) unsafe fn new(device: &ID3D12Device) -> Result<Self> {
        let root = signature(device)?;
        let vertex = D3D12_INPUT_CLASSIFICATION_PER_VERTEX_DATA;
        let instance = D3D12_INPUT_CLASSIFICATION_PER_INSTANCE_DATA;
        let tree_layout = [
            element(s!("POSITION"), DXGI_FORMAT_R32G32B32_FLOAT, 0, vertex),
            element(s!("NORMAL"), DXGI_FORMAT_R32G32B32_FLOAT, 12, vertex),
            element(s!("TEXCOORD"), DXGI_FORMAT_R32G32_FLOAT, 24, vertex),
            element(s!("OCCLUSION"), DXGI_FORMAT_R32_FLOAT, 32, vertex),
        ];
        let line_layout = [
            element(s!("START"), DXGI_FORMAT_R32G32B32_FLOAT, 0, instance),
            element(s!("END"), DXGI_FORMAT_R32G32B32_FLOAT, 12, instance),
            element(s!("TRUNK"), DXGI_FORMAT_R32_FLOAT, 24, instance),
        ];
        let sky = pipeline(
            device,
            &root,
            shader!("tree_sky_vs"),
            shader!("tree_sky_ps"),
            &[],
            Depth::Ignored,
        )?;
        let tree = pipeline(
            device,
            &root,
            shader!("tree_vs"),
            shader!("tree_ps"),
            &tree_layout,
            Depth::Written,
        )?;
        let wireframe = pipeline(
            device,
            &root,
            shader!("tree_vs"),
            shader!("tree_wire_ps"),
            &tree_layout,
            Depth::Wireframe,
        )?;
        let lines = pipeline(
            device,
            &root,
            shader!("tree_line_vs"),
            shader!("tree_line_ps"),
            &line_layout,
            Depth::Ignored,
        )?;
        Ok(Self {
            root,
            sky,
            tree,
            wireframe,
            lines,
            targets: None,
            mesh: None,
        })
    }
}

impl Renderer {
    /// Makes the targets of the preview match its size, and lets go of a tree
    /// that has changed. Call before the frame's commands are recorded.
    pub(super) unsafe fn fit_preview(&mut self, preview: &TreePreview<'_>) -> Result<()> {
        if self
            .preview
            .mesh
            .as_ref()
            .is_some_and(|mesh| mesh.serial != preview.serial)
        {
            // The old buffers may still be in use by the GPU.
            self.idle()?;
            self.preview.mesh = None;
        }
        if self
            .preview
            .targets
            .as_ref()
            .is_some_and(|targets| targets.size == preview.size)
        {
            return Ok(());
        }
        self.idle()?;
        self.preview.targets = None;
        let [width, height] = preview.size;
        let multisampled = |format, flags| {
            let mut desc = texture(width, height, format, flags);
            desc.SampleDesc.Count = SAMPLES;
            desc
        };
        let color = resource(
            &self.device,
            D3D12_HEAP_TYPE_DEFAULT,
            &multisampled(SDR_FORMAT, D3D12_RESOURCE_FLAG_ALLOW_RENDER_TARGET),
            D3D12_RESOURCE_STATE_RENDER_TARGET,
            None,
        )?;
        let depth = resource(
            &self.device,
            D3D12_HEAP_TYPE_DEFAULT,
            &multisampled(DEPTH_FORMAT, D3D12_RESOURCE_FLAG_ALLOW_DEPTH_STENCIL),
            D3D12_RESOURCE_STATE_DEPTH_WRITE,
            Some(&depth_clear(CAMERA_DEPTH_CLEAR)),
        )?;
        let picture = resource(
            &self.device,
            D3D12_HEAP_TYPE_DEFAULT,
            &texture(width, height, SDR_FORMAT, D3D12_RESOURCE_FLAG_NONE),
            SAMPLE_STATE,
            None,
        )?;
        self.device
            .CreateRenderTargetView(&color, None, self.rtv.cpu(PREVIEW_RTV));
        self.device
            .CreateDepthStencilView(&depth, None, self.dsv.cpu(PREVIEW_DSV));
        self.overlay
            .set_user_texture(&self.device, &self.srv, PREVIEW_SLOT, &picture);
        self.preview.targets = Some(PreviewTargets {
            size: preview.size,
            color,
            _depth: depth,
            picture,
        });
        Ok(())
    }

    /// Records the drawing of the preview into its picture, in the frame slot
    /// `i`, after `fit_preview`.
    pub(super) unsafe fn record_preview(
        &mut self,
        i: usize,
        preview: &TreePreview<'_>,
    ) -> Result<()> {
        if self.preview.mesh.is_none() {
            // The slot keeps the staging buffers until its commands have run.
            let staging = &mut self.slots[i].overlay_staging;
            let views = std::array::from_fn(|slot| self.srv.cpu(TREE_SRV + slot));
            self.preview.mesh = Some(upload_tree(
                &self.device,
                &self.list,
                preview,
                views,
                staging,
            )?);
        }
        let previewer = &self.preview;
        let (Some(targets), Some(mesh)) = (&previewer.targets, &previewer.mesh) else {
            return Ok(());
        };
        let list = &self.list;
        let [width, height] = targets.size;
        let (forward, right, up) = preview.camera.basis();
        let constants = Constants {
            eye: preview.camera.eye(),
            tan_half_fov: (FOV_Y * 0.5).tan(),
            forward,
            aspect: width as f32 / height as f32,
            right,
            mode: match preview.view.mode {
                ViewMode::Lit => 0,
                ViewMode::Wireframe => 1,
                ViewMode::Skeleton => 2,
            },
            up,
            ground: u32::from(preview.view.ground),
            sun: preview.view.sun(),
            crown_radius: preview.mesh.crown_diameter() * 0.5,
            size: [width as f32, height as f32],
            tree_height: preview.mesh.max.y,
        };
        let target = self.rtv.cpu(PREVIEW_RTV);
        let depth = self.dsv.cpu(PREVIEW_DSV);
        list.OMSetRenderTargets(1, Some(&target), false, Some(&depth));
        list.ClearDepthStencilView(depth, D3D12_CLEAR_FLAG_DEPTH, CAMERA_DEPTH_CLEAR, 0, &[]);
        list.RSSetViewports(&[D3D12_VIEWPORT {
            Width: width as f32,
            Height: height as f32,
            MaxDepth: 1.0,
            ..Default::default()
        }]);
        list.RSSetScissorRects(&[RECT {
            left: 0,
            top: 0,
            right: width as i32,
            bottom: height as i32,
        }]);
        list.SetDescriptorHeaps(&[Some(self.srv.heap.clone())]);
        list.SetGraphicsRootSignature(&previewer.root);
        list.SetGraphicsRoot32BitConstants(
            CONSTANTS_ROOT,
            size_of_val(&constants) as u32 / 4,
            (&raw const constants).cast(),
            0,
        );
        list.SetGraphicsRootDescriptorTable(TEXTURES_ROOT, self.srv.gpu(TREE_SRV));
        list.IASetPrimitiveTopology(D3D_PRIMITIVE_TOPOLOGY_TRIANGLELIST);
        list.SetPipelineState(&previewer.sky);
        list.DrawInstanced(3, 1, 0, 0);
        if preview.view.mode == ViewMode::Skeleton {
            list.SetPipelineState(&previewer.lines);
            list.IASetVertexBuffers(0, Some(&[mesh.segment_view]));
            list.DrawInstanced(6, mesh.segment_count, 0, 0);
        } else {
            list.IASetVertexBuffers(0, Some(&[mesh.vertex_view]));
            list.IASetIndexBuffer(Some(&mesh.index_view));
            let wireframe =
                (preview.view.mode == ViewMode::Wireframe).then_some(&previewer.wireframe);
            for pipeline in [Some(&previewer.tree), wireframe].into_iter().flatten() {
                list.SetPipelineState(pipeline);
                list.SetGraphicsRoot32BitConstant(NEEDLES_ROOT, 0, 0);
                list.DrawIndexedInstanced(mesh.bark, 1, 0, 0, 0);
                list.SetGraphicsRoot32BitConstant(NEEDLES_ROOT, 1, 0);
                list.DrawIndexedInstanced(mesh.needles, 1, mesh.bark, 0, 0);
            }
        }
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
        list.ResolveSubresource(&targets.picture, 0, &targets.color, 0, SDR_FORMAT);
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

/// Records the upload of a picture, with `mips` levels, whose view goes to
/// `view`.
unsafe fn upload_picture(
    device: &ID3D12Device,
    list: &ID3D12GraphicsCommandList,
    picture: &Texture,
    format: DXGI_FORMAT,
    mips: bool,
    view: D3D12_CPU_DESCRIPTOR_HANDLE,
    staging: &mut Vec<ID3D12Resource>,
) -> Result<ID3D12Resource> {
    let [width, height] = picture.size;
    let mut desc = texture(width, height, format, D3D12_RESOURCE_FLAG_NONE);
    // Only the square pictures, those of the bark, have smaller levels.
    let data = if mips {
        desc.MipLevels = (width.ilog2() + 1) as u16;
        rgba_mips(picture.rgba.clone(), width as usize, false)
    } else {
        picture.rgba.clone()
    };
    upload_mips(device, list, view, staging, &desc, &[&data])
}

/// Records the upload of a tree and its pictures into resources of their own.
unsafe fn upload_tree(
    device: &ID3D12Device,
    list: &ID3D12GraphicsCommandList,
    preview: &TreePreview<'_>,
    views: [D3D12_CPU_DESCRIPTOR_HANDLE; TEXTURE_COUNT],
    staging: &mut Vec<ID3D12Resource>,
) -> Result<GpuMesh> {
    let mesh = preview.mesh;
    let srgb = DXGI_FORMAT_R8G8B8A8_UNORM_SRGB;
    let cards = upload_picture(device, list, preview.cards, srgb, false, views[0], staging)?;
    let color = &preview.bark.color;
    let bark_color = upload_picture(device, list, color, srgb, true, views[1], staging)?;
    let normal = &preview.bark.normal;
    let format = DXGI_FORMAT_R8G8B8A8_UNORM;
    let bark_normal = upload_picture(device, list, normal, format, true, views[2], staging)?;
    let segments: Vec<Segment> = mesh
        .skeleton
        .iter()
        .enumerate()
        .flat_map(|(index, line)| {
            // The first line is the trunk.
            let trunk = if index == 0 { 1.0 } else { 0.0 };
            line.windows(2).map(move |pair| Segment {
                from: pair[0],
                to: pair[1],
                trunk,
            })
        })
        .collect();
    let vertex_state = D3D12_RESOURCE_STATE_VERTEX_AND_CONSTANT_BUFFER;
    let vertices = upload_to_gpu(device, list, &mesh.vertices, vertex_state, staging)?;
    let indices = upload_to_gpu(
        device,
        list,
        &mesh.indices,
        D3D12_RESOURCE_STATE_INDEX_BUFFER,
        staging,
    )?;
    let segment_buffer = upload_to_gpu(device, list, &segments, vertex_state, staging)?;
    let view = |buffer: &ID3D12Resource, bytes: usize, stride: usize| D3D12_VERTEX_BUFFER_VIEW {
        BufferLocation: buffer.GetGPUVirtualAddress(),
        SizeInBytes: bytes as u32,
        StrideInBytes: stride as u32,
    };
    Ok(GpuMesh {
        serial: preview.serial,
        _textures: [cards, bark_color, bark_normal],
        vertex_view: view(
            &vertices,
            size_of_val(mesh.vertices.as_slice()),
            size_of::<Vertex>(),
        ),
        index_view: D3D12_INDEX_BUFFER_VIEW {
            BufferLocation: indices.GetGPUVirtualAddress(),
            SizeInBytes: size_of_val(mesh.indices.as_slice()) as u32,
            Format: DXGI_FORMAT_R32_UINT,
        },
        segment_view: view(
            &segment_buffer,
            size_of_val(segments.as_slice()),
            size_of::<Segment>(),
        ),
        bark: mesh.needle_start as u32,
        needles: (mesh.indices.len() - mesh.needle_start) as u32,
        segment_count: segments.len() as u32,
        _buffers: [vertices, indices, segment_buffer],
    })
}
