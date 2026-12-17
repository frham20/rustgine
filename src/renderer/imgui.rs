use crate::{
    gpu::{
        buffer, resource, texture, transition, upload, Descriptors, SAMPLE, SCENE_FORMAT,
        SDR_FORMAT,
    },
    pipeline::{serialize_signature, shader},
};
use dear_imgui_rs::{
    render::{
        DrawCmd, DrawData, DrawIdx, DrawVert, PendingFrame, SnapshotTextureId,
        SynchronousRendererConsumer, TextureFeedback, TextureOp, TextureRequest,
        TextureRequestKind, TextureUploadIdentity,
    },
    texture::TextureFormat,
    BackendFlags, Context, TextureId,
};
use std::{collections::HashMap, mem::ManuallyDrop, ptr};
use windows::{
    core::{s, Error, Result},
    Win32::{
        Foundation::{E_FAIL, RECT},
        Graphics::{Direct3D::D3D_PRIMITIVE_TOPOLOGY_TRIANGLELIST, Direct3D12::*, Dxgi::Common::*},
    },
};

const CONSTANT_COUNT: u32 = 6;
// The constants before this one hold for a whole frame, and it for one command.
const USER_CONSTANT: u32 = CONSTANT_COUNT - 1;
// Dear ImGui keeps one font atlas and briefly a second one while the atlas grows.
const MANAGED_SLOTS: usize = 8;
// Images that the application renders itself, such as the editor's view.
const USER_SLOTS: usize = 4;
pub(super) const TEXTURE_SLOTS: usize = MANAGED_SLOTS + USER_SLOTS;
/// The user slot of a picture that belongs to the interface, the editor's icons.
/// Like the font, it is drawn with the tint and the transparency of what shows
/// it, and in the colours of the style. The other user slots hold images that
/// are already finished.
pub(super) const ICON_SLOT: usize = 1;
/// The user slot of the picture of the tree preview, which the editor renders on
/// the CPU in sRGB. It is drawn like the icons.
pub(super) const PREVIEW_SLOT: usize = 2;

/// The id under which the interface draws the user texture of `slot`.
pub(super) fn user_texture_id(slot: usize) -> TextureId {
    assert!(slot < USER_SLOTS);
    // Id zero means no texture.
    TextureId::new((MANAGED_SLOTS + slot) as u64 + 1)
}

struct Texture {
    resource: ID3D12Resource,
    slot: usize,
    upload: TextureUploadIdentity,
}

pub(super) struct Overlay {
    root: ID3D12RootSignature,
    sdr: ID3D12PipelineState,
    hdr: ID3D12PipelineState,
    consumer: SynchronousRendererConsumer,
    textures: HashMap<SnapshotTextureId, Texture>,
    first_srv: usize,
}

impl Overlay {
    pub(super) unsafe fn new(
        device: &ID3D12Device,
        context: &mut Context,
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
            // Images with smaller levels, such as the icons, use them.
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
        context
            .set_renderer_name(Some("rustgine-d3d12"))
            .map_err(|error| Error::new(E_FAIL, error.to_string()))?;
        let flags = context.io().backend_flags()
            | BackendFlags::RENDERER_HAS_TEXTURES
            | BackendFlags::RENDERER_HAS_VTX_OFFSET;
        context.io_mut().set_backend_flags(flags);
        let consumer = context
            .create_synchronous_renderer_consumer()
            .map_err(|error| Error::new(E_FAIL, error.to_string()))?;
        Ok(Self {
            root,
            sdr,
            hdr,
            consumer,
            textures: HashMap::new(),
            first_srv,
        })
    }

    pub(super) fn consumer(&self) -> &SynchronousRendererConsumer {
        &self.consumer
    }

    /// Where the descriptor of the user texture of `slot` is, for a loader that
    /// creates the view of its texture itself.
    pub(super) unsafe fn user_descriptor(
        &self,
        srv: &Descriptors,
        slot: usize,
    ) -> D3D12_CPU_DESCRIPTOR_HANDLE {
        assert!(slot < USER_SLOTS);
        srv.cpu(self.first_srv + MANAGED_SLOTS + slot)
    }

    /// Makes `resource` the user texture of `slot`. Its values are drawn as
    /// they are, so they must already be in the encoding of the swap chain. The
    /// caller keeps the resource, and the GPU must not be using the previous
    /// one.
    pub(super) unsafe fn set_user_texture(
        &self,
        device: &ID3D12Device,
        srv: &Descriptors,
        slot: usize,
        resource: &ID3D12Resource,
    ) {
        assert!(slot < USER_SLOTS);
        let descriptor = srv.cpu(self.first_srv + MANAGED_SLOTS + slot);
        device.CreateShaderResourceView(resource, None, descriptor);
    }

    /// The GPU must be idle before a frame that drops or replaces a texture is drawn.
    pub(super) fn retires_textures(&self, frame: &PendingFrame<'_>) -> bool {
        frame.texture_requests().iter().any(|request| {
            request.kind() != TextureRequestKind::Update
                && self.textures.contains_key(&request.texture())
        })
    }

    #[allow(clippy::too_many_arguments)]
    pub(super) unsafe fn draw(
        &mut self,
        device: &ID3D12Device,
        list: &ID3D12GraphicsCommandList,
        srv: &Descriptors,
        mesh: &mut Option<ID3D12Resource>,
        staging: &mut Vec<ID3D12Resource>,
        frame: PendingFrame<'_>,
        gain: f32,
    ) -> Result<()> {
        let mut feedback = Vec::with_capacity(frame.texture_requests().len());
        for request in frame.texture_requests() {
            feedback.push(self.apply(device, list, srv, staging, request)?);
        }
        let frame = frame
            .reconcile_texture_feedback(feedback)
            .map_err(|error| Error::new(E_FAIL, error.to_string()))?;
        self.record(device, list, srv, mesh, frame.draw_data(), gain)
    }

    unsafe fn apply(
        &mut self,
        device: &ID3D12Device,
        list: &ID3D12GraphicsCommandList,
        srv: &Descriptors,
        staging: &mut Vec<ID3D12Resource>,
        request: &TextureRequest,
    ) -> Result<TextureFeedback> {
        let failed = |message: &str| Error::new(E_FAIL, message);
        let id = request.texture();
        let uploaded = |slot: usize| {
            request
                .uploaded(TextureId::new(slot as u64 + 1))
                .map_err(|error| Error::new(E_FAIL, error.to_string()))
        };
        match request.operation() {
            TextureOp::Create {
                format,
                width,
                height,
                row_pitch,
                pixels,
            } => {
                let upload = request
                    .upload_identity()
                    .ok_or_else(|| failed("texture creation has no identity"))?;
                if let Some(existing) = self.textures.get(&id) {
                    if existing.upload == upload {
                        return uploaded(existing.slot);
                    }
                }
                if *format != TextureFormat::RGBA32 {
                    return Err(failed("Dear ImGui requested a texture that is not RGBA32"));
                }
                let slot = match self.textures.get(&id) {
                    Some(existing) => existing.slot,
                    None => (0..MANAGED_SLOTS)
                        .find(|slot| self.textures.values().all(|t| t.slot != *slot))
                        .ok_or_else(|| failed("Dear ImGui ran out of texture slots"))?,
                };
                let resource = resource(
                    device,
                    D3D12_HEAP_TYPE_DEFAULT,
                    &texture(
                        *width,
                        *height,
                        DXGI_FORMAT_R8G8B8A8_UNORM,
                        D3D12_RESOURCE_FLAG_NONE,
                    ),
                    D3D12_RESOURCE_STATE_COPY_DEST,
                    None,
                )?;
                copy_pixels(
                    device,
                    list,
                    &resource,
                    [0, 0, *width, *height],
                    *row_pitch,
                    pixels,
                    staging,
                )?;
                transition(
                    list,
                    &resource,
                    D3D12_RESOURCE_STATE_COPY_DEST,
                    D3D12_RESOURCE_STATE_PIXEL_SHADER_RESOURCE,
                );
                device.CreateShaderResourceView(&resource, None, srv.cpu(self.first_srv + slot));
                self.textures.insert(
                    id,
                    Texture {
                        resource,
                        slot,
                        upload,
                    },
                );
                uploaded(slot)
            }
            TextureOp::Update { rects, .. } => {
                let upload = request
                    .upload_identity()
                    .ok_or_else(|| failed("texture update has no identity"))?;
                let Some(existing) = self.textures.get_mut(&id) else {
                    return Ok(request.retry());
                };
                if existing.upload != upload {
                    transition(
                        list,
                        &existing.resource,
                        D3D12_RESOURCE_STATE_PIXEL_SHADER_RESOURCE,
                        D3D12_RESOURCE_STATE_COPY_DEST,
                    );
                    for update in rects {
                        let r = update.rect;
                        copy_pixels(
                            device,
                            list,
                            &existing.resource,
                            [r.x.into(), r.y.into(), r.w.into(), r.h.into()],
                            update.row_pitch,
                            &update.data,
                            staging,
                        )?;
                    }
                    transition(
                        list,
                        &existing.resource,
                        D3D12_RESOURCE_STATE_COPY_DEST,
                        D3D12_RESOURCE_STATE_PIXEL_SHADER_RESOURCE,
                    );
                    existing.upload = upload;
                }
                uploaded(existing.slot)
            }
            TextureOp::Destroy => {
                self.textures.remove(&id);
                request
                    .destroyed()
                    .map_err(|error| Error::new(E_FAIL, error.to_string()))
            }
        }
    }

    unsafe fn record(
        &self,
        device: &ID3D12Device,
        list: &ID3D12GraphicsCommandList,
        srv: &Descriptors,
        mesh: &mut Option<ID3D12Resource>,
        data: &DrawData,
        gain: f32,
    ) -> Result<()> {
        let hdr = gain > 0.0;
        if data.total_idx_count() == 0 || data.total_vtx_count() == 0 {
            return Ok(());
        }
        let vertex_bytes = data.total_vtx_count() * size_of::<DrawVert>();
        let index_bytes = data.total_idx_count() * size_of::<DrawIdx>();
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
        let mut vertices = mapped.cast::<DrawVert>();
        let mut indices = mapped.cast::<u8>().add(vertex_bytes).cast::<DrawIdx>();
        for draw_list in data.draw_lists() {
            let vtx = draw_list.vtx_buffer();
            let idx = draw_list.idx_buffer();
            ptr::copy_nonoverlapping(vtx.as_ptr(), vertices, vtx.len());
            ptr::copy_nonoverlapping(idx.as_ptr(), indices, idx.len());
            vertices = vertices.add(vtx.len());
            indices = indices.add(idx.len());
        }
        mesh.Unmap(
            0,
            Some(&D3D12_RANGE {
                Begin: 0,
                End: bytes as usize,
            }),
        );

        let [x, y] = data.display_pos();
        let [width, height] = data.display_size();
        let [dpi_x, dpi_y] = data.framebuffer_scale();
        let viewport = [width * dpi_x, height * dpi_y];
        let constants = [
            2.0 / width,
            -2.0 / height,
            -1.0 - x * 2.0 / width,
            1.0 + y * 2.0 / height,
            gain,
        ];
        list.SetGraphicsRootSignature(&self.root);
        list.SetPipelineState(if hdr { &self.hdr } else { &self.sdr });
        list.SetGraphicsRoot32BitConstants(0, USER_CONSTANT, constants.as_ptr().cast(), 0);
        list.RSSetViewports(&[D3D12_VIEWPORT {
            Width: viewport[0],
            Height: viewport[1],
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
                StrideInBytes: size_of::<DrawVert>() as u32,
            }]),
        );
        list.IASetIndexBuffer(Some(&D3D12_INDEX_BUFFER_VIEW {
            BufferLocation: address + vertex_bytes as u64,
            SizeInBytes: index_bytes as u32,
            Format: if size_of::<DrawIdx>() == 2 {
                DXGI_FORMAT_R16_UINT
            } else {
                DXGI_FORMAT_R32_UINT
            },
        }));
        let mut base_vertex = 0;
        let mut base_index = 0;
        for draw_list in data.draw_lists() {
            for cmd in draw_list.commands() {
                // The UI submits no callbacks, and every sampler request is linear.
                let DrawCmd::Elements { count, cmd_params } = cmd else {
                    continue;
                };
                let slot = cmd_params.texture_id.id() as usize - 1;
                let [left, top, right, bottom] = cmd_params.clip_rect;
                let clip = RECT {
                    left: ((left - x) * dpi_x).clamp(0.0, viewport[0]) as i32,
                    top: ((top - y) * dpi_y).clamp(0.0, viewport[1]) as i32,
                    right: ((right - x) * dpi_x).clamp(0.0, viewport[0]) as i32,
                    bottom: ((bottom - y) * dpi_y).clamp(0.0, viewport[1]) as i32,
                };
                if clip.right > clip.left && clip.bottom > clip.top {
                    list.RSSetScissorRects(&[clip]);
                    list.SetGraphicsRootDescriptorTable(1, srv.gpu(self.first_srv + slot));
                    let user = u32::from(
                        slot >= MANAGED_SLOTS
                            && slot != MANAGED_SLOTS + ICON_SLOT
                            && slot != MANAGED_SLOTS + PREVIEW_SLOT,
                    );
                    list.SetGraphicsRoot32BitConstant(0, user, USER_CONSTANT);
                    list.DrawIndexedInstanced(
                        count as u32,
                        1,
                        base_index + cmd_params.idx_offset as u32,
                        base_vertex + cmd_params.vtx_offset as i32,
                        0,
                    );
                }
            }
            base_vertex += draw_list.vtx_buffer().len() as i32;
            base_index += draw_list.idx_buffer().len() as u32;
        }
        Ok(())
    }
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
            std::mem::offset_of!(DrawVert, pos),
        ),
        (
            s!("TEXCOORD"),
            DXGI_FORMAT_R32G32_FLOAT,
            std::mem::offset_of!(DrawVert, uv),
        ),
        (
            s!("COLOR"),
            DXGI_FORMAT_R8G8B8A8_UNORM,
            std::mem::offset_of!(DrawVert, col),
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
        VS: shader!("imgui_vs"),
        PS: shader!("imgui_ps"),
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

// Each copy keeps its staging buffer until the frame slot's fence completes.
unsafe fn copy_pixels(
    device: &ID3D12Device,
    list: &ID3D12GraphicsCommandList,
    dest: &ID3D12Resource,
    [x, y, width, height]: [u32; 4],
    source_pitch: usize,
    pixels: &[u8],
    staging: &mut Vec<ID3D12Resource>,
) -> Result<()> {
    let row = width as usize * 4;
    let pitch = (width * 4).next_multiple_of(D3D12_TEXTURE_DATA_PITCH_ALIGNMENT);
    let mut bytes = vec![0; (pitch * height) as usize];
    for (from, to) in pixels
        .chunks(source_pitch)
        .zip(bytes.chunks_exact_mut(pitch as usize))
    {
        to[..row].copy_from_slice(&from[..row]);
    }
    let upload_buffer = buffer(
        device,
        bytes.len() as u64,
        D3D12_HEAP_TYPE_UPLOAD,
        D3D12_RESOURCE_STATE_GENERIC_READ,
    )?;
    upload(&upload_buffer, &bytes)?;
    let mut from = D3D12_TEXTURE_COPY_LOCATION {
        pResource: ManuallyDrop::new(Some(upload_buffer.clone())),
        Type: D3D12_TEXTURE_COPY_TYPE_PLACED_FOOTPRINT,
        Anonymous: D3D12_TEXTURE_COPY_LOCATION_0 {
            PlacedFootprint: D3D12_PLACED_SUBRESOURCE_FOOTPRINT {
                Offset: 0,
                Footprint: D3D12_SUBRESOURCE_FOOTPRINT {
                    Format: DXGI_FORMAT_R8G8B8A8_UNORM,
                    Width: width,
                    Height: height,
                    Depth: 1,
                    RowPitch: pitch,
                },
            },
        },
    };
    let mut to = D3D12_TEXTURE_COPY_LOCATION {
        pResource: ManuallyDrop::new(Some(dest.clone())),
        Type: D3D12_TEXTURE_COPY_TYPE_SUBRESOURCE_INDEX,
        ..Default::default()
    };
    list.CopyTextureRegion(&to, x, y, 0, &from, None);
    ManuallyDrop::drop(&mut from.pResource);
    ManuallyDrop::drop(&mut to.pResource);
    staging.push(upload_buffer);
    Ok(())
}
