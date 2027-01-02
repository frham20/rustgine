//! Reads the models from their files and brings them to the GPU, on a thread of its
//! own: the frames only submit the commands that it recorded.

use super::textures::{GpuTexture, TextureCache, TextureUpload};
use crate::profiler::memory::Category;
use crate::profiler::{
    self,
    heap::{self, Tag},
};
use crate::{
    ecs::id::{MaterialId, ModelId, TextureId},
    gpu::{self, buffer, label, texture, upload_to_gpu, Descriptors},
    materials::{self, Params, Pbr, SLOTS},
    models::{
        hit::Solid,
        model::{
            Bone, Distances, Level, Material, Model, Part, Picture, Skin, Vertex, MAX_LEVELS,
            MAX_MATERIALS,
        },
        picture::{level_count, with_levels, Content},
        settings,
        solid::{self, Collision, Found, Solids},
    },
    renderer::{layout::PICTURES_PER_MATERIAL, sampled_texture::upload_mips},
    textures::TextureFiles,
};
use glam::Vec3;
use rayon::prelude::*;
use std::{
    path::PathBuf,
    sync::{
        mpsc::{channel, Receiver, Sender},
        Arc,
    },
    thread,
};
use windows::{
    core::Result,
    Win32::Graphics::{Direct3D12::*, Dxgi::Common::*},
};

/// The most parts of a model, in all its levels: each level has at most one for each
/// material.
pub(in crate::renderer) const MAX_PARTS: usize = MAX_LEVELS * MAX_MATERIALS;
/// The pictures of a model that are made at once: they wait in memory for the upload.
const PICTURES_AT_ONCE: usize = 8;

pub(super) struct GpuLevel {
    pub vertices: ID3D12Resource,
    pub vertex_bytes: u32,
    /// What moves the vertices, if the model has bones.
    pub skins: Option<ID3D12Resource>,
    pub skin_bytes: u32,
    pub indices: ID3D12Resource,
    pub index_count: u32,
    pub parts: Vec<Part>,
}

/// A model on the GPU.
pub(super) struct GpuModel {
    pub min: Vec3,
    pub max: Vec3,
    pub center: Vec3,
    pub radius: f32,
    pub distances: Distances,
    pub bones: Vec<Bone>,
    /// For the clicks in the editor's view.
    pub solid: Solid,
    /// What is found solid in the mesh, what the model says of it, and what a copy in
    /// the forest has of it.
    pub found: Found,
    pub collision: Collision,
    pub solids: Solids,
    pub levels: Vec<GpuLevel>,
    /// For each part of each level, in order, its level and its run of indices, as the
    /// culling of the forest reads them.
    pub part_table: ID3D12Resource,
    pub part_count: u32,
    pub materials: Vec<Material>,
    /// Kept for their views.
    pub _pictures: Vec<ID3D12Resource>,
    /// A view of each picture, which the shaders cannot see.
    pub views: Descriptors,
}

/// Recorded commands that fill a model, with all that they read.
pub(super) struct Upload {
    pub model: GpuModel,
    pub list: ID3D12GraphicsCommandList,
    pub allocator: ID3D12CommandAllocator,
    pub staging: Vec<ID3D12Resource>,
}

/// A material that was read, with its textures.
pub(super) struct MaterialUpload {
    pub params: Params,
    /// The colour, the normals, the roughness and the metal.
    pub textures: [Option<Arc<GpuTexture>>; PICTURES_PER_MATERIAL],
    /// The channels that the roughness and the metal are read from.
    pub channels: [u8; 2],
    /// The textures that it refers to, with the revision of each.
    pub used: Vec<(TextureId, Option<u64>)>,
}

struct Request {
    ticket: u64,
    source: Source,
}

/// What to load, and where it comes from.
pub(super) enum Source {
    File(ModelId, PathBuf),
    /// The program made it.
    Made(Box<Model>),
    /// A material, and where the textures that it refers to are.
    Material(MaterialId, PathBuf, Arc<TextureFiles>),
    Texture(TextureId, Arc<TextureFiles>),
}

pub(super) enum Loaded {
    /// Boxed, as it is far larger than the others.
    Model(ModelId, std::result::Result<Box<Upload>, String>),
    Material(MaterialId, std::result::Result<MaterialUpload, String>),
    Texture(std::result::Result<Arc<GpuTexture>, String>),
}

pub(super) struct Answer {
    /// The one that the request was given.
    pub ticket: u64,
    pub loaded: Loaded,
    /// The textures that were made for it.
    pub textures: Vec<TextureUpload>,
}

/// The thread that loads the models, the materials and their textures, one after the
/// other. It ends with this.
pub(super) struct Loader {
    requests: Sender<Request>,
    answers: Receiver<Answer>,
}

impl Loader {
    pub fn new(device: &ID3D12Device) -> Self {
        let (requests, work) = channel::<Request>();
        let (done, answers) = channel();
        let device = device.clone();
        let work_through = move || {
            let cooked = crate::cache::root();
            let mut cache = TextureCache::new(cooked.clone());
            for Request { ticket, source } in work {
                let (kind, tag) = match &source {
                    Source::File(..) | Source::Made(_) => ("Load a model", Tag::Models),
                    Source::Material(..) => ("Load a material", Tag::Textures),
                    Source::Texture(..) => ("Load a texture", Tag::Textures),
                };
                let _tag = heap::tagged(tag);
                let _zone = profiler::zone(kind);
                let of_model = |model: std::result::Result<Model, String>, collision: Collision| {
                    model.and_then(|model| {
                        unsafe { upload(&device, model, collision) }
                            .map_err(|error| error.to_string())
                    })
                };
                let mut textures = Vec::new();
                let loaded = match source {
                    Source::File(id, path) => {
                        let loaded = settings::load(&path).and_then(|settings| {
                            let built = crate::cache::build(&path, &settings, cooked.as_deref())?;
                            of_model(Ok(built.model), settings.collision)
                        });
                        Loaded::Model(id, loaded.map(Box::new))
                    }
                    Source::Made(model) => {
                        let id = model.id;
                        let loaded = of_model(Ok(*model), Collision::default());
                        Loaded::Model(id, loaded.map(Box::new))
                    }
                    Source::Material(id, path, files) => Loaded::Material(
                        id,
                        materials::file::load(&path).map(|(_, material)| unsafe {
                            read_material(&device, &mut cache, &files, &material, &mut textures)
                        }),
                    ),
                    Source::Texture(id, files) => {
                        Loaded::Texture(unsafe { cache.fetch(&device, &files, id, &mut textures) })
                    }
                };
                let answer = Answer {
                    ticket,
                    loaded,
                    textures,
                };
                if done.send(answer).is_err() {
                    return;
                }
            }
        };
        thread::Builder::new()
            .name("Model loading".into())
            .spawn(work_through)
            .expect("a thread for the models");
        Self { requests, answers }
    }

    pub fn ask(&self, ticket: u64, source: Source) {
        // The thread only ends with the loader, or with a failure of its own, after
        // which nothing more is loaded.
        let _ = self.requests.send(Request { ticket, source });
    }

    pub fn answers(&self) -> impl Iterator<Item = Answer> + '_ {
        self.answers.try_iter()
    }
}

/// The textures of a material, made if nothing holds them yet. One that cannot be is
/// left out, and the material is drawn without it.
unsafe fn read_material(
    device: &ID3D12Device,
    cache: &mut TextureCache,
    files: &TextureFiles,
    material: &Pbr,
    uploads: &mut Vec<TextureUpload>,
) -> MaterialUpload {
    let mut used = Vec::new();
    let textures = SLOTS.map(|slot| {
        let id = material.map(slot)?.texture;
        used.push((id, files.get(&id).map(|file| file.revision)));
        cache
            .fetch(device, files, id, uploads)
            .map_err(|error| eprintln!("A texture is left out: {error}"))
            .ok()
    });
    let channel = |slot| material.map(slot).map_or(0, |map| map.channel);
    MaterialUpload {
        params: material.params,
        textures,
        channels: [channel(SLOTS[2]), channel(SLOTS[3])],
        used,
    }
}

unsafe fn upload(device: &ID3D12Device, model: Model, collision: Collision) -> Result<Upload> {
    let allocator: ID3D12CommandAllocator =
        device.CreateCommandAllocator(D3D12_COMMAND_LIST_TYPE_DIRECT)?;
    let list: ID3D12GraphicsCommandList =
        device.CreateCommandList(0, D3D12_COMMAND_LIST_TYPE_DIRECT, &allocator, None)?;
    let mut staging = Vec::new();
    let model = record(device, &list, &mut staging, model, collision)?;
    list.Close()?;
    Ok(Upload {
        model,
        list,
        allocator,
        staging,
    })
}

/// Records on `list` the commands that fill a model, which read what goes to `staging`.
unsafe fn record(
    device: &ID3D12Device,
    list: &ID3D12GraphicsCommandList,
    staging: &mut Vec<ID3D12Resource>,
    model: Model,
    collision: Collision,
) -> Result<GpuModel> {
    let solid = Solid::new(&model.levels);
    let found = (model.levels.first())
        .map(|level| solid::find(level, model.max.y))
        .unwrap_or_default();
    let solids = found.solids(&collision);
    let mut parts: Vec<[u32; 3]> = (0..)
        .zip(&model.levels)
        .flat_map(|(at, level)| {
            level
                .parts
                .iter()
                .map(move |part| [at, part.first, part.count])
        })
        .take(MAX_PARTS)
        .collect();
    let part_count = parts.len() as u32;
    // A buffer cannot be empty.
    parts.resize(parts.len().max(1), [0; 3]);
    let part_table = buffer(
        device,
        size_of_val(parts.as_slice()) as u64,
        D3D12_HEAP_TYPE_UPLOAD,
        D3D12_RESOURCE_STATE_GENERIC_READ,
    )?;
    gpu::upload(&part_table, &parts)?;
    let levels = model
        .levels
        .into_iter()
        .map(|level| upload_level(device, list, staging, level))
        .collect::<Result<_>>()?;
    let views = Descriptors::waiting(device, model.pictures.len().max(1) as u32)?;
    let mut pictures = Vec::with_capacity(model.pictures.len());
    // A few at a time, not to hold the levels of all the pictures of a large model.
    for some in model.pictures.chunks(PICTURES_AT_ONCE) {
        let first = pictures.len();
        let ready: Vec<Vec<u8>> = some
            .par_iter()
            .enumerate()
            .map(|(i, picture)| with_levels(picture, content(first + i, &model.materials)))
            .collect();
        for (picture, levels) in some.iter().zip(ready) {
            let desc = description(picture, content(pictures.len(), &model.materials));
            let view = views.cpu(pictures.len());
            let uploaded = upload_mips(device, list, view, staging, &desc, &[&levels])?;
            label(&uploaded, "Picture of a model", Category::Models);
            pictures.push(uploaded);
        }
    }
    Ok(GpuModel {
        min: model.min,
        max: model.max,
        center: (model.min + model.max) * 0.5,
        radius: (model.max - model.min).length() * 0.5,
        distances: model.distances,
        bones: model.bones,
        found,
        collision,
        solids,
        solid,
        levels,
        part_table,
        part_count,
        materials: model.materials,
        _pictures: pictures,
        views,
    })
}

unsafe fn upload_level(
    device: &ID3D12Device,
    list: &ID3D12GraphicsCommandList,
    staging: &mut Vec<ID3D12Resource>,
    mut level: Level,
) -> Result<GpuLevel> {
    // A level may have nothing to draw, and a buffer cannot be empty.
    if level.indices.is_empty() {
        level.indices.push(0);
        level.vertices.push(Vertex {
            position: [0.0; 3],
            normal: [0.0; 3],
            uv: [0.0; 2],
        });
    }
    let level = GpuLevel {
        vertices: upload_to_gpu(
            device,
            list,
            &level.vertices,
            D3D12_RESOURCE_STATE_VERTEX_AND_CONSTANT_BUFFER,
            staging,
        )?,
        vertex_bytes: (level.vertices.len() * size_of::<Vertex>()) as u32,
        skin_bytes: (level.skins.len() * size_of::<Skin>()) as u32,
        skins: if level.skins.is_empty() {
            None
        } else {
            Some(upload_to_gpu(
                device,
                list,
                &level.skins,
                D3D12_RESOURCE_STATE_VERTEX_AND_CONSTANT_BUFFER,
                staging,
            )?)
        },
        indices: upload_to_gpu(
            device,
            list,
            &level.indices,
            D3D12_RESOURCE_STATE_INDEX_BUFFER,
            staging,
        )?,
        index_count: level.indices.len() as u32,
        parts: level.parts,
    };
    label(&level.vertices, "Model: vertices", Category::Models);
    label(&level.indices, "Model: indices", Category::Models);
    Ok(level)
}

/// What a picture holds, which the materials that wear it say.
fn content(picture: usize, materials: &[Material]) -> Content {
    let worn = materials
        .iter()
        .find(|material| material.color_map == Some(picture as u32));
    match worn {
        Some(material) if material.cutoff > 0.0 => Content::Cutout(material.cutoff),
        Some(_) => Content::Color,
        None => Content::Data,
    }
}

fn description(picture: &Picture, content: Content) -> D3D12_RESOURCE_DESC {
    let format = match content {
        Content::Data => DXGI_FORMAT_R8G8B8A8_UNORM,
        Content::Color | Content::Cutout(_) => DXGI_FORMAT_R8G8B8A8_UNORM_SRGB,
    };
    let [width, height] = picture.size;
    let mut desc = texture(width, height, format, D3D12_RESOURCE_FLAG_NONE);
    desc.MipLevels = level_count(picture) as u16;
    desc
}
