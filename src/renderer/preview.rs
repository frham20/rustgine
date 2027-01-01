//! The previews of the editor: a tree, a model or a texture alone, drawn by the GPU
//! into a picture that the interface shows, with four samples a pixel, then resolved.
//! The picture holds display colours, so the interface draws it like the icons,
//! in the colours of the style, and it follows the display in HDR as the rest
//! of the interface does.

mod model;
mod texture;
mod tree;

pub use self::{
    model::ModelPreview,
    texture::{Channels, TexturePreview},
    tree::TreePreview,
};

pub(super) use self::tree::{DESCRIPTOR_COUNT as TREE_DESCRIPTOR_COUNT, TEXTURE_COUNT};
use self::{model::ModelPipes, texture::TexturePipe, tree::TreePreviewer};
use super::{
    layout::{PICTURES_PER_MATERIAL, PREVIEWS, PREVIEW_DSV, PREVIEW_RTV, SAMPLE_STATE},
    Renderer,
};
use crate::profiler::memory::Category;
use crate::{
    gpu::*,
    interface::Texture,
    pipeline::{serialize_signature, shader, MODEL_CONSTANTS},
    trees::view::{OrbitCamera, ViewMode, ViewSettings, FOV_Y},
};
use glam::Vec3;
use std::mem::{size_of, size_of_val, ManuallyDrop};
use windows::{
    core::{Result, PCSTR},
    Win32::{
        Foundation::RECT,
        Graphics::{Direct3D::D3D_PRIMITIVE_TOPOLOGY_TRIANGLELIST, Direct3D12::*, Dxgi::Common::*},
    },
};

const SAMPLES: u32 = 4;
// The root parameters of the previews.
const CONSTANTS_ROOT: u32 = 0;
/// `b1`: whether needles are drawn, or the material of a model.
const DRAW_ROOT: u32 = 1;
const TEXTURES_ROOT: u32 = 2;

/// What the preview panel of a workspace shows in one frame.
pub enum Preview<'a> {
    Tree(TreePreview<'a>),
    Model(ModelPreview),
    Texture(TexturePreview),
}

/// The `Preview` block of `shaders/preview.hlsli`.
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
    /// How wide what stands on the ground is, for its shadow.
    foot_radius: f32,
    size: [f32; 2],
    height: f32,
    _pad: f32,
    /// The point of a model that goes to the middle of the ground, and what its
    /// sizes are multiplied by.
    origin: Vec3,
    fit: f32,
}

impl Constants {
    fn new(size: [u32; 2], camera: &OrbitCamera, view: &ViewSettings) -> Self {
        let [width, height] = size.map(|side| side as f32);
        let (forward, right, up) = camera.basis();
        Self {
            eye: camera.eye(),
            tan_half_fov: (FOV_Y * 0.5).tan(),
            forward,
            aspect: width / height,
            right,
            mode: match view.mode {
                ViewMode::Lit => 0,
                ViewMode::Wireframe => 1,
                ViewMode::Skeleton => 2,
            },
            up,
            ground: u32::from(view.ground),
            sun: view.sun(),
            foot_radius: 0.0,
            size: [width, height],
            height: 0.0,
            _pad: 0.0,
            origin: Vec3::ZERO,
            fit: 1.0,
        }
    }
}

/// The targets of one size of the picture.
struct PreviewTargets {
    size: [u32; 2],
    color: ID3D12Resource,
    _depth: ID3D12Resource,
    /// The resolved picture that the interface draws.
    picture: ID3D12Resource,
}

/// Which of the two pictures of the previews: each has its size and its window.
#[derive(Clone, Copy)]
pub(super) enum Slot {
    /// A model, a material or a texture.
    Asset = 0,
    Tree = 1,
}

impl Preview<'_> {
    fn slot(&self) -> Slot {
        match self {
            Self::Tree(_) => Slot::Tree,
            Self::Model(_) | Self::Texture(_) => Slot::Asset,
        }
    }
}

pub(super) struct Previewer {
    root: ID3D12RootSignature,
    sky: ID3D12PipelineState,
    tree: TreePreviewer,
    models: ModelPipes,
    textures: TexturePipe,
    targets: [Option<PreviewTargets>; PREVIEWS],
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
        // The pictures of a tree or of a material.
        NumDescriptors: TEXTURE_COUNT.max(PICTURES_PER_MATERIAL) as u32,
        ..Default::default()
    };
    let params = [
        constants(0, size_of::<Constants>() as u32 / 4),
        constants(1, MODEL_CONSTANTS),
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
    // The cards stop at their edges; the bark and the pictures of the models repeat.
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
    /// A transparent surface: hidden by what was written, and blended over it as
    /// `color + behind * (1 - alpha)`.
    Blended,
}

unsafe fn pipeline(
    device: &ID3D12Device,
    root: &ID3D12RootSignature,
    vs: D3D12_SHADER_BYTECODE,
    ps: D3D12_SHADER_BYTECODE,
    layout: &[D3D12_INPUT_ELEMENT_DESC],
    depth: Depth,
    cull: D3D12_CULL_MODE,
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
    let blend = if matches!(depth, Depth::Blended) {
        D3D12_RENDER_TARGET_BLEND_DESC {
            BlendEnable: true.into(),
            DestBlend: D3D12_BLEND_INV_SRC_ALPHA,
            // The picture stays opaque.
            SrcBlendAlpha: D3D12_BLEND_ZERO,
            DestBlendAlpha: D3D12_BLEND_ONE,
            ..blend
        }
    } else {
        blend
    };
    let stencil = D3D12_DEPTH_STENCILOP_DESC {
        StencilFailOp: D3D12_STENCIL_OP_KEEP,
        StencilDepthFailOp: D3D12_STENCIL_OP_KEEP,
        StencilPassOp: D3D12_STENCIL_OP_KEEP,
        StencilFunc: D3D12_COMPARISON_FUNC_ALWAYS,
    };
    let mut rasterizer = D3D12_RASTERIZER_DESC {
        FillMode: D3D12_FILL_MODE_SOLID,
        CullMode: cull,
        // The triangles of the models turn this way seen from outside.
        FrontCounterClockwise: true.into(),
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

impl Previewer {
    /// The picture that was drawn last in `slot`, if there is one.
    pub(super) fn picture(&self, slot: Slot) -> Option<ID3D12Resource> {
        let targets = self.targets[slot as usize].as_ref();
        targets.map(|targets| targets.picture.clone())
    }

    /// Makes the pipelines. A tree and its pictures are uploaded when it is
    /// first drawn.
    pub(super) unsafe fn new(device: &ID3D12Device) -> Result<Self> {
        let root = signature(device)?;
        let sky = pipeline(
            device,
            &root,
            shader!("preview_sky_vs"),
            shader!("preview_sky_ps"),
            &[],
            Depth::Ignored,
            D3D12_CULL_MODE_NONE,
        )?;
        Ok(Self {
            tree: TreePreviewer::new(device, &root)?,
            models: ModelPipes::new(device, &root)?,
            textures: TexturePipe::new(device, &root)?,
            root,
            sky,
            targets: Default::default(),
        })
    }
}

impl Renderer {
    /// Makes the targets of the preview match its size, and lets go of a tree
    /// that has changed. Call before the frame's commands are recorded.
    pub(super) unsafe fn fit_preview(&mut self, preview: &Preview<'_>) -> Result<()> {
        let size = match preview {
            Preview::Tree(tree) => {
                if self.preview.tree.is_stale(tree) {
                    // The old buffers may still be in use by the GPU.
                    self.gpu.idle()?;
                    self.preview.tree.forget();
                }
                tree.size
            }
            Preview::Model(model) => model.size,
            Preview::Texture(texture) => texture.size,
        };
        let slot = preview.slot();
        let at = slot as usize;
        if self.preview.targets[at]
            .as_ref()
            .is_some_and(|targets| targets.size == size)
        {
            return Ok(());
        }
        self.gpu.idle()?;
        self.preview.targets[at] = None;
        let [width, height] = size;
        let multisampled = |format, flags| {
            let mut desc = texture(width, height, format, flags);
            desc.SampleDesc.Count = SAMPLES;
            desc
        };
        let color = resource(
            &self.gpu.device,
            D3D12_HEAP_TYPE_DEFAULT,
            &multisampled(SDR_FORMAT, D3D12_RESOURCE_FLAG_ALLOW_RENDER_TARGET),
            D3D12_RESOURCE_STATE_RENDER_TARGET,
            None,
        )?;
        let depth = resource(
            &self.gpu.device,
            D3D12_HEAP_TYPE_DEFAULT,
            &multisampled(DEPTH_FORMAT, D3D12_RESOURCE_FLAG_ALLOW_DEPTH_STENCIL),
            D3D12_RESOURCE_STATE_DEPTH_WRITE,
            Some(&depth_clear(CAMERA_DEPTH_CLEAR)),
        )?;
        let picture = resource(
            &self.gpu.device,
            D3D12_HEAP_TYPE_DEFAULT,
            &texture(width, height, SDR_FORMAT, D3D12_RESOURCE_FLAG_NONE),
            SAMPLE_STATE,
            None,
        )?;
        label(&color, "Preview of an asset", Category::Targets);
        label(&depth, "Preview of an asset: depth", Category::Targets);
        label(&picture, "Preview of an asset: picture", Category::Targets);
        self.gpu
            .device
            .CreateRenderTargetView(&color, None, self.map.rtv.cpu(PREVIEW_RTV + at));
        self.gpu
            .device
            .CreateDepthStencilView(&depth, None, self.map.dsv.cpu(PREVIEW_DSV + at));
        let shown = match slot {
            Slot::Asset => Texture::Preview,
            Slot::Tree => Texture::TreePreview,
        };
        self.overlay
            .set_texture(&self.gpu.device, &self.map.srv, shown, &picture);
        self.preview.targets[at] = Some(PreviewTargets {
            size,
            color,
            _depth: depth,
            picture,
        });
        Ok(())
    }

    /// Records the drawing of the preview into its picture, in the frame slot
    /// `i`, after `fit_preview`.
    pub(super) unsafe fn record_preview(&mut self, i: usize, preview: &Preview<'_>) -> Result<()> {
        if let Preview::Tree(tree) = preview {
            // The slot keeps the staging buffers until its commands have run.
            let staging = &mut self.gpu.slots[i].staging;
            self.preview.tree.take_in(
                &self.gpu.device,
                &self.gpu.list,
                &self.map.srv,
                tree,
                staging,
            )?;
        }
        let previewer = &self.preview;
        let at = preview.slot() as usize;
        let Some(targets) = &previewer.targets[at] else {
            return Ok(());
        };
        let list = &self.gpu.list;
        let constants = match preview {
            Preview::Tree(tree) => tree.constants(),
            Preview::Model(model) => model.constants(),
            // Only the size of the picture is read.
            Preview::Texture(texture) => Constants::new(
                texture.size,
                &OrbitCamera::framing(1.0, 0.0),
                &ViewSettings::default(),
            ),
        };
        let [width, height] = targets.size;
        let target = self.map.rtv.cpu(PREVIEW_RTV + at);
        let depth = self.map.dsv.cpu(PREVIEW_DSV + at);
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
        list.SetDescriptorHeaps(&[Some(self.map.srv.heap.clone())]);
        list.SetGraphicsRootSignature(&previewer.root);
        list.SetGraphicsRoot32BitConstants(
            CONSTANTS_ROOT,
            size_of_val(&constants) as u32 / 4,
            (&raw const constants).cast(),
            0,
        );
        list.IASetPrimitiveTopology(D3D_PRIMITIVE_TOPOLOGY_TRIANGLELIST);
        // A texture covers the picture with a background of its own.
        if !matches!(preview, Preview::Texture(_)) {
            list.SetPipelineState(&previewer.sky);
            drew();
            list.DrawInstanced(3, 1, 0, 0);
        }
        match preview {
            Preview::Tree(tree) => previewer.tree.draw(list, &self.map.srv, tree),
            Preview::Model(model) => {
                previewer
                    .models
                    .draw(list, &self.map.srv, &self.map.scene.models, model);
            }
            Preview::Texture(texture) => {
                let shown = self.map.scene.models.shown_texture();
                previewer.textures.draw(list, &self.map.srv, shown, texture);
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
