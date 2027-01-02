//! Draws what the engine shows over the back buffer in the editor: the images of the
//! views, and the lines, shapes and letters over them (`interface::Sketch`).

use super::{layout::SAMPLE_STATE, SIDE_WINDOWS};
use crate::{
    gpu::{
        buffer, drew, resource, texture, transition, upload, Descriptors, SAMPLE, SCENE_FORMAT,
        SDR_FORMAT,
    },
    interface::{Glyphs, Picture, Texture, Vertex, ATLAS_SIDE},
    pipeline::{serialize_signature, shader},
};
use std::{mem::ManuallyDrop, ptr};
use windows::{
    core::{s, Result},
    Win32::{
        Foundation::RECT,
        Graphics::{Direct3D::D3D_PRIMITIVE_TOPOLOGY_TRIANGLELIST, Direct3D12::*, Dxgi::Common::*},
    },
};

const CONSTANT_COUNT: u32 = 6;
// The constants before this one hold for a whole frame, and it for one command.
const USER_CONSTANT: u32 = CONSTANT_COUNT - 1;
/// How many `interface::Texture` there are.
const TEXTURES: usize = Texture::TreePreview as usize + 1;
/// One descriptor for each `interface::Texture`, and one for the letters of each window
/// beside that of the scene.
pub(super) const TEXTURE_SLOTS: usize = TEXTURES + SIDE_WINDOWS;
/// The descriptors of the letters of each window, which may have another scale.
const GLYPH_SLOTS: [usize; 1 + SIDE_WINDOWS] = [Texture::Glyphs as usize, TEXTURES, TEXTURES + 1];

pub(super) struct Overlay {
    root: ID3D12RootSignature,
    sdr: ID3D12PipelineState,
    hdr: ID3D12PipelineState,
    /// The letters of each window. A frame that needs new ones takes the whole picture
    /// again.
    glyphs: Vec<ID3D12Resource>,
    first_srv: usize,
}

impl Overlay {
    pub(super) unsafe fn new(
        device: &ID3D12Device,
        srv: &Descriptors,
        first_srv: usize,
    ) -> Result<Self> {
        let texture_range = D3D12_DESCRIPTOR_RANGE {
            RangeType: D3D12_DESCRIPTOR_RANGE_TYPE_SRV,
            NumDescriptors: 1,
            ..Default::default()
        };
        let params = [
            D3D12_ROOT_PARAMETER {
                ParameterType: D3D12_ROOT_PARAMETER_TYPE_32BIT_CONSTANTS,
                ShaderVisibility: D3D12_SHADER_VISIBILITY_ALL,
                Anonymous: D3D12_ROOT_PARAMETER_0 {
                    Constants: D3D12_ROOT_CONSTANTS {
                        Num32BitValues: CONSTANT_COUNT,
                        ..Default::default()
                    },
                },
            },
            D3D12_ROOT_PARAMETER {
                ParameterType: D3D12_ROOT_PARAMETER_TYPE_DESCRIPTOR_TABLE,
                ShaderVisibility: D3D12_SHADER_VISIBILITY_PIXEL,
                Anonymous: D3D12_ROOT_PARAMETER_0 {
                    DescriptorTable: D3D12_ROOT_DESCRIPTOR_TABLE {
                        NumDescriptorRanges: 1,
                        pDescriptorRanges: &texture_range,
                    },
                },
            },
        ];
        let sampler = D3D12_STATIC_SAMPLER_DESC {
            Filter: D3D12_FILTER_MIN_MAG_MIP_LINEAR,
            AddressU: D3D12_TEXTURE_ADDRESS_MODE_CLAMP,
            AddressV: D3D12_TEXTURE_ADDRESS_MODE_CLAMP,
            AddressW: D3D12_TEXTURE_ADDRESS_MODE_CLAMP,
            MaxAnisotropy: 1,
            ComparisonFunc: D3D12_COMPARISON_FUNC_ALWAYS,
            // The icons have smaller levels.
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
        let sdr = create_pipeline(device, &root, SDR_FORMAT)?;
        let hdr = create_pipeline(device, &root, SCENE_FORMAT)?;
        // White, as opaque as the letter.
        let one = D3D12_SHADER_COMPONENT_MAPPING_FORCE_VALUE_1.0 as u32;
        let red = D3D12_SHADER_COMPONENT_MAPPING_FROM_MEMORY_COMPONENT_0.0 as u32;
        let mapping = one | one << 3 | one << 6 | red << 9 | 1 << 12;
        let view = D3D12_SHADER_RESOURCE_VIEW_DESC {
            Format: DXGI_FORMAT_R8_UNORM,
            ViewDimension: D3D12_SRV_DIMENSION_TEXTURE2D,
            Shader4ComponentMapping: mapping,
            Anonymous: D3D12_SHADER_RESOURCE_VIEW_DESC_0 {
                Texture2D: D3D12_TEX2D_SRV {
                    MipLevels: 1,
                    ..Default::default()
                },
            },
        };
        let mut glyphs = Vec::new();
        for slot in GLYPH_SLOTS {
            let letters = resource(
                device,
                D3D12_HEAP_TYPE_DEFAULT,
                &texture(
                    ATLAS_SIDE,
                    ATLAS_SIDE,
                    DXGI_FORMAT_R8_UNORM,
                    D3D12_RESOURCE_FLAG_NONE,
                ),
                SAMPLE_STATE,
                None,
            )?;
            device.CreateShaderResourceView(&letters, Some(&view), srv.cpu(first_srv + slot));
            glyphs.push(letters);
        }
        Ok(Self {
            root,
            sdr,
            hdr,
            glyphs,
            first_srv,
        })
    }

    /// Where the descriptor of `texture` is, for a loader that creates the view of its
    /// texture itself.
    pub(super) unsafe fn descriptor(
        &self,
        srv: &Descriptors,
        texture: Texture,
    ) -> D3D12_CPU_DESCRIPTOR_HANDLE {
        srv.cpu(self.first_srv + texture as usize)
    }

    /// Makes `resource` the image of `texture`. The caller keeps the resource, and the
    /// GPU must not be using the previous one.
    pub(super) unsafe fn set_texture(
        &self,
        device: &ID3D12Device,
        srv: &Descriptors,
        texture: Texture,
        resource: &ID3D12Resource,
    ) {
        device.CreateShaderResourceView(resource, None, self.descriptor(srv, texture));
    }

    /// Draws `picture` over a back buffer of `size` pixels, with the letters of the window
    /// of that number. `gain` is the white of the
    /// interface in units of 80 nits, or zero in SDR.
    #[allow(clippy::too_many_arguments)]
    pub(super) unsafe fn draw(
        &self,
        device: &ID3D12Device,
        list: &ID3D12GraphicsCommandList,
        srv: &Descriptors,
        mesh: &mut Option<ID3D12Resource>,
        staging: &mut Vec<ID3D12Resource>,
        window: usize,
        picture: &Picture,
        glyphs: &mut Glyphs,
        size: [u32; 2],
        gain: f32,
    ) -> Result<()> {
        if std::mem::take(&mut glyphs.changed) {
            staging.push(upload_glyphs(
                device,
                list,
                &self.glyphs[window],
                &glyphs.pixels,
            )?);
        }
        if picture.indices.is_empty() {
            return Ok(());
        }
        let vertex_bytes = size_of_val(picture.vertices.as_slice());
        let index_bytes = size_of_val(picture.indices.as_slice());
        let bytes = (vertex_bytes + index_bytes) as u64;
        if mesh
            .as_ref()
            .is_none_or(|buffer| buffer.GetDesc().Width < bytes)
        {
            *mesh = Some(buffer(
                device,
                bytes.next_power_of_two(),
                D3D12_HEAP_TYPE_UPLOAD,
                D3D12_RESOURCE_STATE_GENERIC_READ,
            )?);
        }
        // This frame slot's fence has completed, so the CPU can write its upload buffer.
        let mesh = mesh.as_ref().unwrap();
        let mut mapped = ptr::null_mut();
        mesh.Map(0, Some(&D3D12_RANGE::default()), Some(&mut mapped))?;
        let mapped = mapped.cast::<u8>();
        ptr::copy_nonoverlapping(picture.vertices.as_ptr().cast(), mapped, vertex_bytes);
        ptr::copy_nonoverlapping(
            picture.indices.as_ptr().cast(),
            mapped.add(vertex_bytes),
            index_bytes,
        );
        mesh.Unmap(
            0,
            Some(&D3D12_RANGE {
                Begin: 0,
                End: bytes as usize,
            }),
        );

        let [width, height] = size.map(|side| side as f32);
        let constants = [2.0 / width, -2.0 / height, -1.0, 1.0, gain];
        list.SetGraphicsRootSignature(&self.root);
        list.SetPipelineState(if gain > 0.0 { &self.hdr } else { &self.sdr });
        list.SetGraphicsRoot32BitConstants(0, USER_CONSTANT, constants.as_ptr().cast(), 0);
        list.RSSetViewports(&[D3D12_VIEWPORT {
            Width: width,
            Height: height,
            MaxDepth: 1.0,
            ..Default::default()
        }]);
        list.IASetPrimitiveTopology(D3D_PRIMITIVE_TOPOLOGY_TRIANGLELIST);
        let address = mesh.GetGPUVirtualAddress();
        list.IASetVertexBuffers(
            0,
            Some(&[D3D12_VERTEX_BUFFER_VIEW {
                BufferLocation: address,
                SizeInBytes: vertex_bytes as u32,
                StrideInBytes: size_of::<Vertex>() as u32,
            }]),
        );
        list.IASetIndexBuffer(Some(&D3D12_INDEX_BUFFER_VIEW {
            BufferLocation: address + vertex_bytes as u64,
            SizeInBytes: index_bytes as u32,
            Format: DXGI_FORMAT_R32_UINT,
        }));
        for command in &picture.commands {
            let [left, top, right, bottom] = command.clip;
            let clip = RECT {
                left: left.clamp(0.0, width) as i32,
                top: top.clamp(0.0, height) as i32,
                right: right.clamp(0.0, width) as i32,
                bottom: bottom.clamp(0.0, height) as i32,
            };
            if clip.right <= clip.left || clip.bottom <= clip.top {
                continue;
            }
            list.RSSetScissorRects(&[clip]);
            let slot = self.first_srv
                + match command.texture {
                    Texture::Glyphs => GLYPH_SLOTS[window],
                    texture => texture as usize,
                };
            list.SetGraphicsRootDescriptorTable(1, srv.gpu(slot));
            let finished = u32::from(matches!(command.texture, Texture::View | Texture::Patch));
            list.SetGraphicsRoot32BitConstant(0, finished, USER_CONSTANT);
            let indices = &command.indices;
            drew();
            list.DrawIndexedInstanced(indices.end - indices.start, 1, indices.start, 0, 0);
        }
        Ok(())
    }
}

/// Records the copy of the letters. What this returns has to live until the frame
/// has been drawn.
unsafe fn upload_glyphs(
    device: &ID3D12Device,
    list: &ID3D12GraphicsCommandList,
    glyphs: &ID3D12Resource,
    pixels: &[u8],
) -> Result<ID3D12Resource> {
    // A row is a multiple of the alignment of the copy already.
    const { assert!(ATLAS_SIDE.is_multiple_of(D3D12_TEXTURE_DATA_PITCH_ALIGNMENT)) };
    let staging = buffer(
        device,
        pixels.len() as u64,
        D3D12_HEAP_TYPE_UPLOAD,
        D3D12_RESOURCE_STATE_GENERIC_READ,
    )?;
    upload(&staging, pixels)?;
    let mut from = D3D12_TEXTURE_COPY_LOCATION {
        pResource: ManuallyDrop::new(Some(staging.clone())),
        Type: D3D12_TEXTURE_COPY_TYPE_PLACED_FOOTPRINT,
        Anonymous: D3D12_TEXTURE_COPY_LOCATION_0 {
            PlacedFootprint: D3D12_PLACED_SUBRESOURCE_FOOTPRINT {
                Offset: 0,
                Footprint: D3D12_SUBRESOURCE_FOOTPRINT {
                    Format: DXGI_FORMAT_R8_UNORM,
                    Width: ATLAS_SIDE,
                    Height: ATLAS_SIDE,
                    Depth: 1,
                    RowPitch: ATLAS_SIDE,
                },
            },
        },
    };
    let mut to = D3D12_TEXTURE_COPY_LOCATION {
        pResource: ManuallyDrop::new(Some(glyphs.clone())),
        Type: D3D12_TEXTURE_COPY_TYPE_SUBRESOURCE_INDEX,
        ..Default::default()
    };
    let write = D3D12_RESOURCE_STATE_COPY_DEST;
    transition(list, glyphs, SAMPLE_STATE, write);
    list.CopyTextureRegion(&to, 0, 0, 0, &from, None);
    transition(list, glyphs, write, SAMPLE_STATE);
    ManuallyDrop::drop(&mut from.pResource);
    ManuallyDrop::drop(&mut to.pResource);
    Ok(staging)
}

unsafe fn create_pipeline(
    device: &ID3D12Device,
    root: &ID3D12RootSignature,
    format: DXGI_FORMAT,
) -> Result<ID3D12PipelineState> {
    let layout = [
        (
            s!("POSITION"),
            DXGI_FORMAT_R32G32_FLOAT,
            std::mem::offset_of!(Vertex, position),
        ),
        (
            s!("TEXCOORD"),
            DXGI_FORMAT_R32G32_FLOAT,
            std::mem::offset_of!(Vertex, uv),
        ),
        (
            s!("COLOR"),
            DXGI_FORMAT_R8G8B8A8_UNORM,
            std::mem::offset_of!(Vertex, color),
        ),
    ]
    .map(|(name, format, offset)| D3D12_INPUT_ELEMENT_DESC {
        SemanticName: name,
        Format: format,
        AlignedByteOffset: offset as u32,
        ..Default::default()
    });
    let mut desc = D3D12_GRAPHICS_PIPELINE_STATE_DESC {
        pRootSignature: ManuallyDrop::new(Some(root.clone())),
        VS: shader!("overlay_vs"),
        PS: shader!("overlay_ps"),
        InputLayout: D3D12_INPUT_LAYOUT_DESC {
            pInputElementDescs: layout.as_ptr(),
            NumElements: layout.len() as u32,
        },
        BlendState: D3D12_BLEND_DESC {
            RenderTarget: [D3D12_RENDER_TARGET_BLEND_DESC {
                BlendEnable: true.into(),
                SrcBlend: D3D12_BLEND_SRC_ALPHA,
                DestBlend: D3D12_BLEND_INV_SRC_ALPHA,
                BlendOp: D3D12_BLEND_OP_ADD,
                SrcBlendAlpha: D3D12_BLEND_ONE,
                DestBlendAlpha: D3D12_BLEND_INV_SRC_ALPHA,
                BlendOpAlpha: D3D12_BLEND_OP_ADD,
                LogicOp: D3D12_LOGIC_OP_NOOP,
                RenderTargetWriteMask: D3D12_COLOR_WRITE_ENABLE_ALL.0 as u8,
                ..Default::default()
            }; 8],
            ..Default::default()
        },
        RasterizerState: D3D12_RASTERIZER_DESC {
            FillMode: D3D12_FILL_MODE_SOLID,
            CullMode: D3D12_CULL_MODE_NONE,
            DepthClipEnable: true.into(),
            ..Default::default()
        },
        SampleMask: u32::MAX,
        PrimitiveTopologyType: D3D12_PRIMITIVE_TOPOLOGY_TYPE_TRIANGLE,
        NumRenderTargets: 1,
        SampleDesc: SAMPLE,
        ..Default::default()
    };
    desc.RTVFormats[0] = format;
    let result = device.CreateGraphicsPipelineState(&desc);
    ManuallyDrop::drop(&mut desc.pRootSignature);
    result
}
