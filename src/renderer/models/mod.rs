//! The models of the entities and of the forest: loads them from their files, and draws
//! the copies that the scene has of each, one batch for each level of detail and
//! material, or those that the forest scatters and culls on the GPU.

mod batches;
mod loading;
mod materials;
mod motion;
mod moving;
mod textures;

pub use self::moving::MovingShadow;
use self::{
    batches::{Batch, Batches, Placement, Shape},
    loading::{Answer, GpuModel, Loaded, Loader, Source, Upload},
    materials::{MaterialEntry, ReadyMaterial, ShownEntry},
    textures::GpuTexture,
};
pub(super) use self::{
    loading::MAX_PARTS,
    materials::{GroundMaterial, ShownTexture},
};
use super::layout::{BUFFER_COUNT, MODEL_MATERIALS, MODEL_PICTURES_SRV, PICTURES_PER_MATERIAL};
use crate::{
    ecs::id::{MaterialId, ModelId},
    gpu::{buffer, bytes_of, drew, transition, upload_runs, Descriptors, SRV},
    materials::Params,
    models::{
        model::{Bone, Distances, Material, Model, Part, Shading, Skin, Vertex},
        solid::{Collision, Solids},
    },
    pipeline::{
        ModelFaces, ModelMotion, ModelPipelines, SurfacePass, INDEXED_INSTANCE_STRIDE,
        INSTANCE_BASE_ROOT, MODEL_CONSTANTS, MODEL_MATERIAL_ROOT, MODEL_PICTURES_ROOT,
        PASS_CONSTANT_ROOT, TREE_LIST_ROOT,
    },
    scene::{Frame, ModelInstance, SHADOW_CASCADES},
    terrain::Projection,
    textures::TextureFiles,
};
use glam::{Mat4, Vec3};
use std::{collections::HashMap, mem::size_of, path::PathBuf, sync::Arc};
use windows::{
    core::{Interface, Result},
    Win32::Graphics::{Direct3D12::*, Dxgi::Common::*},
};

// The bits of the material in `model.hlsl`.
const HAS_COLOR: u32 = 1;
const HAS_NORMAL: u32 = 2;
const HAS_ROUGHNESS: u32 = 4;
const HAS_METAL: u32 = 8;
const GREEN_DOWN: u32 = 16;
/// Where the two bits of the channel that each is read from start.
const ROUGHNESS_CHANNEL: u32 = 8;
const METAL_CHANNEL: u32 = 10;

/// What the draws of the models are part of.
#[derive(Clone, Copy)]
pub(super) enum Drawing {
    Shadow,
    Surfaces(SurfacePass),
    /// The transparent surfaces, drawn over the lit scene into their weighted blend, or
    /// with `layered` into the lists of the pixels.
    Glass {
        layered: bool,
    },
}

/// The root parameter of the placements, `t2`.
const PLACEMENTS_ROOT: u32 = 4;
/// The least that the buffer of the placements holds.
const MIN_FRAME_BYTES: u64 = 64 << 10;

/// `ModelMaterial` of `model.hlsl`.
#[repr(C)]
struct MaterialConstants {
    color: [f32; 3],
    metal: f32,
    roughness: f32,
    cutoff: f32,
    bits: u32,
    normal_strength: f32,
    tiling: [f32; 2],
    opacity: f32,
    specular: f32,
}
const _: () = assert!(size_of::<MaterialConstants>() == 4 * MODEL_CONSTANTS as usize);

/// What a material is to the draws.
struct Look {
    /// The pictures of the material, by the place of their table in the heap.
    slot: usize,
    faces: ModelFaces,
    /// Drawn with the transparent surfaces, while they are drawn apart.
    transparent: bool,
    constants: MaterialConstants,
}

/// A model that can be drawn.
struct Ready {
    gpu: GpuModel,
    looks: Vec<Look>,
    /// The request that it answers: another one says that the model was loaded again.
    ticket: u64,
}

/// What the forest of a biome needs to know of a model, to cull and draw the copies
/// that it scatters.
pub(super) struct Scattered {
    /// Changes when the model is loaded again.
    pub stamp: u64,
    pub distances: Distances,
    pub levels: usize,
    /// The space that it takes, at scale 1: how far it reaches around its origin seen
    /// from above, its middle above it, half its height, and how far it reaches in all.
    pub half_width: f32,
    pub center_height: f32,
    pub half_height: f32,
    pub reach: f32,
    /// The level and the run of indices of each of its parts.
    pub part_table: u64,
    pub part_count: u32,
}

#[derive(Default)]
struct Entry {
    /// The last request for this model: the answers to the others are left out.
    ticket: u64,
    waiting: bool,
    /// The program made it: no file could give it back, so it stays.
    made: bool,
    ready: Option<Ready>,
    /// Why its file could not be loaded, the last time.
    failure: Option<String>,
}

/// What a frame has stopped using, until the GPU has done with the frames before.
#[derive(Default)]
struct Retired {
    models: Vec<Ready>,
    materials: Vec<ReadyMaterial>,
    commands: Vec<(ID3D12GraphicsCommandList, ID3D12CommandAllocator)>,
    resources: Vec<ID3D12Resource>,
    textures: Vec<Arc<GpuTexture>>,
}

/// What was drawn of the models in the last frame, without the shadows.
#[derive(Clone, Copy, Default)]
pub struct ModelsDrawn {
    pub copies: usize,
    pub draws: usize,
    pub triangles: u64,
}

/// What `Models::show` found.
pub(super) struct Shown {
    /// Copies that stand still, or models, came, changed or went: the cascades have
    /// to be drawn again.
    pub standing: bool,
    /// The same for the copies of the layer of what moves.
    pub moved: bool,
    /// That layer, if anything moves and casts a shadow.
    pub layer: Option<MovingShadow>,
}

pub struct Models {
    pipes: ModelPipelines,
    loader: Loader,
    entries: HashMap<ModelId, Entry>,
    /// The materials of the library that are on the GPU or on their way.
    materials: HashMap<MaterialId, MaterialEntry>,
    /// Where the textures of the library are.
    textures: Arc<TextureFiles>,
    shown: ShownEntry,
    next_ticket: u64,
    /// The tables of the heap that no material has.
    free: Vec<usize>,
    /// Models that were let go since the last frame.
    dropped: Vec<Ready>,
    dropped_materials: Vec<ReadyMaterial>,
    /// By frame slot.
    retired: [Retired; BUFFER_COUNT],
    /// What the frames were given, to tell when the shadows change.
    instances: Vec<ModelInstance>,
    /// Scratch of `show`, kept for its room: the instances that move and cast a shadow,
    /// and those of them that their layer leaves out.
    movers: Vec<(usize, Vec3, f32)>,
    left_out: Vec<usize>,
    changed: bool,
    batches: Batches,
    /// The placements and the list of the frame: the copy that each frame slot writes,
    /// and the one that the shaders read.
    written: [Option<ID3D12Resource>; BUFFER_COUNT],
    read: Option<ID3D12Resource>,
    /// The copies as the upscaling last saw them, and the places of those that moved
    /// since, a buffer for each frame in flight.
    motion: motion::History,
    /// Whether transparent materials are seen through; else they are drawn opaque.
    see_through: bool,
}

fn capacity(buffer: &Option<ID3D12Resource>) -> u64 {
    buffer
        .as_ref()
        .map_or(0, |buffer| unsafe { buffer.GetDesc() }.Width)
}

impl Models {
    pub(super) unsafe fn new(
        device: &ID3D12Device,
        heap: &Descriptors,
        pipes: ModelPipelines,
    ) -> Self {
        // Slot 0 holds nothing, for the materials without pictures.
        for picture in 0..PICTURES_PER_MATERIAL {
            write_nothing(device, heap.cpu(MODEL_PICTURES_SRV + picture));
        }
        Self {
            pipes,
            loader: Loader::new(device),
            entries: HashMap::new(),
            materials: HashMap::new(),
            textures: Arc::default(),
            shown: ShownEntry::default(),
            next_ticket: 0,
            free: (1..MODEL_MATERIALS).rev().collect(),
            dropped: Vec::new(),
            dropped_materials: Vec::new(),
            retired: Default::default(),
            instances: Vec::new(),
            movers: Vec::new(),
            left_out: Vec::new(),
            changed: false,
            batches: Batches::default(),
            written: Default::default(),
            motion: Default::default(),
            read: None,
            see_through: true,
        }
    }

    /// Whether this model was asked for, whatever became of it.
    pub fn knows(&self, id: ModelId) -> bool {
        self.entries.contains_key(&id)
    }

    /// Loads a model, or loads it again if its file changed: the old one is drawn until
    /// the new one is there.
    pub fn load(&mut self, id: ModelId, path: PathBuf) {
        self.ask(id, Source::File(id, path));
    }

    /// Takes in a model that no file has. It stays until the end.
    pub fn add(&mut self, model: Model) {
        self.ask(model.id, Source::Made(Box::new(model)));
    }

    fn ask(&mut self, id: ModelId, source: Source) {
        self.next_ticket += 1;
        let entry = self.entries.entry(id).or_default();
        entry.ticket = self.next_ticket;
        entry.waiting = true;
        entry.made = matches!(source, Source::Made(_));
        self.loader.ask(entry.ticket, source);
    }

    /// Lets go of the models of the files that `wanted` refuses.
    pub fn keep(&mut self, wanted: impl Fn(ModelId) -> bool) {
        let gone: Vec<ModelId> = self
            .entries
            .iter()
            .filter(|&(&id, entry)| !entry.made && !wanted(id))
            .map(|(&id, _)| id)
            .collect();
        for id in gone {
            let ready = self.entries.remove(&id).and_then(|entry| entry.ready);
            self.changed |= ready.is_some();
            self.dropped.extend(ready);
        }
    }

    /// Why a model could not be loaded.
    pub fn failure(&self, id: ModelId) -> Option<&str> {
        self.entries.get(&id)?.failure.as_deref()
    }

    /// Whether a model or a material is still being loaded, or about to be.
    pub fn loading(&self) -> bool {
        self.entries.values().any(|entry| entry.waiting)
            || self.materials.values().any(|entry| entry.waiting)
            || self.shown.waiting
            || self
                .linked_materials()
                .any(|id| !self.materials.contains_key(&id))
    }

    pub fn drawn(&self) -> ModelsDrawn {
        let mut drawn = ModelsDrawn::default();
        for batch in self.batches.camera() {
            let Some(ready) = self.ready(batch.model) else {
                continue;
            };
            let level = &ready.gpu.levels[batch.level];
            drawn.copies += batch.run.len();
            drawn.draws += level.parts.len();
            drawn.triangles += batch.run.len() as u64 * u64::from(level.index_count / 3);
        }
        drawn
    }

    fn ready(&self, id: ModelId) -> Option<&Ready> {
        self.entries.get(&id)?.ready.as_ref()
    }

    /// Takes in the models that were loaded. Call it once a frame, when the GPU has done
    /// with frame slot `i`.
    pub(super) unsafe fn receive(
        &mut self,
        device: &ID3D12Device,
        queue: &ID3D12CommandQueue,
        heap: &Descriptors,
        i: usize,
    ) -> Result<()> {
        let done = std::mem::take(&mut self.retired[i]);
        let of_models = done.models.iter().flat_map(|model| model.looks.iter());
        let of_materials = done.materials.iter().map(|material| &material.look);
        let slots = of_models.chain(of_materials).map(|look| look.slot);
        self.free.extend(slots.filter(|&slot| slot != 0));
        self.retired[i].models.append(&mut self.dropped);
        self.retired[i]
            .materials
            .append(&mut self.dropped_materials);
        let answers: Vec<Answer> = self.loader.answers().collect();
        for Answer {
            ticket,
            loaded,
            textures,
        } in answers
        {
            for upload in textures {
                self.take_in_texture(queue, i, upload)?;
            }
            let (id, upload) = match loaded {
                Loaded::Model(id, upload) => (id, upload),
                Loaded::Material(id, upload) => {
                    if self.awaits_material(id, ticket) {
                        match upload {
                            Ok(upload) => {
                                self.take_in_material(device, heap, i, id, upload);
                            }
                            Err(error) => self.fail_material(i, id, &error),
                        }
                    }
                    continue;
                }
                Loaded::Texture(loaded) => {
                    self.take_in_shown(device, heap, i, ticket, loaded);
                    continue;
                }
            };
            if self
                .entries
                .get(&id)
                .is_none_or(|entry| entry.ticket != ticket)
            {
                continue;
            }
            // The model that the file had is gone from it: it goes from the screen too.
            let (ready, failure) = match upload {
                Ok(upload) => (
                    Some(self.take_in(device, queue, heap, i, ticket, *upload)?),
                    None,
                ),
                Err(error) => {
                    eprintln!("A model could not be loaded: {error}");
                    (None, Some(error))
                }
            };
            let entry = self.entries.entry(id).or_default();
            entry.waiting = false;
            entry.failure = failure;
            let old = std::mem::replace(&mut entry.ready, ready);
            self.retired[i].models.extend(old);
            self.changed = true;
        }
        Ok(())
    }

    /// Takes the copies that the scene has now, and fits the layer of the shadows of
    /// those that move, as `frame` sees them. Returns what of the shadows has changed.
    pub(super) fn show(&mut self, instances: &[ModelInstance], frame: &Frame) -> Shown {
        // Those that move and cast a shadow, the nearest to the camera first.
        let eye = Vec3::from_slice(&frame.camera[..3]);
        let mut movers = std::mem::take(&mut self.movers);
        movers.clear();
        let casting = instances
            .iter()
            .enumerate()
            .filter(|(_, instance)| instance.moving && instance.cast_shadows)
            .filter_map(|(at, instance)| {
                let shape = self.shape(instance.model)?;
                if !shape.distances.cast_shadows {
                    return None;
                }
                let (center, radius) = batches::ball(instance, &shape);
                let level = shape.distances.level_at(center.distance(eye), shape.levels);
                level.map(|_| (at, center, radius))
            });
        movers.extend(casting);
        movers.sort_unstable_by(|a, b| {
            let nearer = a.1.distance(eye).total_cmp(&b.1.distance(eye));
            nearer.then(a.0.cmp(&b.0))
        });
        let mut left_out = std::mem::take(&mut self.left_out);
        left_out.clear();
        let balls = movers.iter().map(|&(_, center, radius)| (center, radius));
        let layer = moving::fit(frame, balls, &mut left_out);
        // What does not fit goes with what stands still.
        left_out.iter_mut().for_each(|at| *at = movers[*at].0);
        let moves =
            |at: usize, instance: &ModelInstance| instance.moving && !left_out.contains(&at);
        fn drawn(instance: &ModelInstance) -> impl PartialEq + '_ {
            let pose = instance.pose.as_ref();
            (instance.model, instance.world, instance.cast_shadows, pose)
        }
        let same = |moving: bool| {
            let before = self.instances.iter().filter(|i| i.moving == moving);
            let now = (instances.iter().enumerate()).filter(|&(at, i)| moves(at, i) == moving);
            before
                .map(drawn)
                .eq(now.map(|(_, instance)| drawn(instance)))
        };
        // What became of the models may change either.
        let loaded = std::mem::take(&mut self.changed);
        let standing = loaded || !same(false);
        let moved = loaded || !same(true);
        if standing || moved {
            self.instances.clear();
            self.instances.extend_from_slice(instances);
            for &at in &left_out {
                self.instances[at].moving = false;
            }
        }
        self.movers = movers;
        self.left_out = left_out;
        Shown {
            standing,
            moved,
            layer,
        }
    }

    /// What the culling needs of a model, once it is there.
    fn shape(&self, id: ModelId) -> Option<Shape> {
        let model = &self.ready(id)?.gpu;
        Some(Shape {
            center: model.center,
            radius: model.radius,
            distances: model.distances,
            levels: model.levels.len(),
            bones: model.bones.len(),
        })
    }

    /// Which load of its file the model on screen comes from: it changes when the model
    /// does.
    pub fn stamp(&self, id: ModelId) -> Option<u64> {
        Some(self.ready(id)?.ticket)
    }

    /// Whether a model is there to be drawn.
    pub fn drawable(&self, id: ModelId) -> bool {
        self.ready(id).is_some()
    }

    /// What the forest needs of a model, once it is there.
    pub(super) fn scattered(&self, id: ModelId) -> Option<Scattered> {
        let ready = self.ready(id)?;
        let model = &ready.gpu;
        // The copies turn around the origin, which need not be in the middle.
        let aside = model.min.abs().max(model.max.abs());
        let half_width = aside.x.hypot(aside.z);
        Some(Scattered {
            stamp: ready.ticket,
            distances: model.distances,
            levels: model.levels.len(),
            half_width,
            center_height: model.center.y,
            half_height: 0.5 * (model.max.y - model.min.y),
            reach: half_width.hypot(aside.y),
            part_table: unsafe { model.part_table.GetGPUVirtualAddress() },
            part_count: model.part_count,
        })
    }

    /// Draws the copies of a model that the forest scatters and culled for `view`: a draw
    /// for each part of each level, from `commands`. The copies and their list are bound.
    #[allow(clippy::too_many_arguments)]
    pub(super) unsafe fn draw_scattered(
        &self,
        list: &ID3D12GraphicsCommandList,
        heap: &Descriptors,
        id: ModelId,
        signature: &ID3D12CommandSignature,
        commands: &ID3D12Resource,
        (view, views): (usize, usize),
        drawing: Drawing,
    ) {
        let Some(ready) = self.ready(id) else {
            return;
        };
        if matches!(drawing, Drawing::Shadow) && !ready.gpu.distances.cast_shadows {
            return;
        }
        let projection = match drawing {
            Drawing::Shadow => Projection::Shadow,
            Drawing::Surfaces(_) | Drawing::Glass { .. } => Projection::Camera,
        };
        list.SetGraphicsRoot32BitConstant(PASS_CONSTANT_ROOT, projection as u32, 0);
        let mut set = None;
        let mut part = 0;
        for level in 0..ready.gpu.levels.len() {
            ready.draw(
                list,
                heap,
                |material| self.worn(ready, material, None),
                (level, ModelMotion::Scattered),
                [MODEL_PICTURES_ROOT, MODEL_MATERIAL_ROOT],
                &|look, motion| self.pipeline(look, motion, drawing),
                |faces| needs_material(faces, drawing),
                &mut set,
                |_, drawn| {
                    if drawn && part < ready.gpu.part_count as usize {
                        let at = (part * views + view) as u64 * u64::from(INDEXED_INSTANCE_STRIDE);
                        drew();
                        list.ExecuteIndirect(signature, 1, commands, at, None, 0);
                    }
                    part += 1;
                },
            );
        }
    }

    /// The pipeline that draws a part that wears `look`, or none if `drawing` leaves it
    /// out.
    fn pipeline(
        &self,
        look: &Look,
        motion: ModelMotion,
        drawing: Drawing,
    ) -> Option<&ID3D12PipelineState> {
        let apart = look.transparent && self.see_through;
        match drawing {
            Drawing::Shadow => (!apart).then(|| self.pipes.shadow(look.faces, motion)),
            // The edges of what is seen through show with the others.
            Drawing::Surfaces(pass @ SurfacePass::Wireframe) => {
                Some(self.pipes.surface(look.faces, motion, pass))
            }
            Drawing::Surfaces(pass) => {
                (!apart).then(|| self.pipes.surface(look.faces, motion, pass))
            }
            Drawing::Glass { layered } => apart.then(|| {
                let two_sided = look.faces != ModelFaces::Front;
                self.pipes.glass(motion, layered, two_sided)
            }),
        }
    }

    /// Takes whether transparent materials are seen through, which their shadows follow.
    pub(super) fn set_see_through(&mut self, see_through: bool) {
        self.changed |= see_through != self.see_through;
        self.see_through = see_through;
    }

    /// Whether a model wears a material that is seen through.
    pub(super) fn has_glass(&self, id: ModelId) -> bool {
        self.see_through
            && self.ready(id).is_some_and(|ready| {
                (0..ready.looks.len()).any(|at| self.worn(ready, at, None).transparent)
            })
    }

    /// Whether the camera sees a copy that does, among those that are not scattered.
    pub(super) fn glass_in_view(&self) -> bool {
        (self.batches.camera().iter()).any(|batch| self.has_glass(batch.model))
    }

    /// The box of a model, if it is there.
    pub fn bounds(&self, id: ModelId) -> Option<(Vec3, Vec3)> {
        let model = &self.ready(id)?.gpu;
        Some((model.min, model.max))
    }

    /// The bones of a model, once it is there.
    pub fn bones(&self, id: ModelId) -> Option<&[Bone]> {
        Some(&self.ready(id)?.gpu.bones)
    }

    /// What is solid of a model, if it is there.
    pub fn solids(&self, id: ModelId) -> Option<&Solids> {
        Some(&self.ready(id)?.gpu.solids)
    }

    /// What the file of a model says of what is solid in it, if it is there.
    pub fn collision(&self, id: ModelId) -> Option<&Collision> {
        Some(&self.ready(id)?.gpu.collision)
    }

    /// Says what is solid of a model, in place of what its file said.
    pub fn set_collision(&mut self, id: ModelId, collision: &Collision) {
        let ready = self.entries.get_mut(&id).and_then(|e| e.ready.as_mut());
        if let Some(ready) = ready.filter(|ready| ready.gpu.collision != *collision) {
            ready.gpu.solids = ready.gpu.found.solids(collision);
            ready.gpu.collision = collision.clone();
        }
    }

    /// Sets how far a model is drawn, in place of what its file said.
    pub fn set_distances(&mut self, id: ModelId, distances: Distances) {
        let ready = self.entries.get_mut(&id).and_then(|e| e.ready.as_mut());
        if let Some(ready) = ready.filter(|ready| ready.gpu.distances != distances) {
            ready.gpu.distances = distances;
            self.changed = true;
        }
    }

    /// How far along a ray, in lengths of `direction`, a copy of a model is met. A copy
    /// too far from `origin` to be drawn is not.
    pub fn hit(&self, id: ModelId, world: &Mat4, origin: Vec3, direction: Vec3) -> Option<f32> {
        let model = &self.ready(id)?.gpu;
        let distance = world.transform_point3(model.center).distance(origin);
        model.distances.level_at(distance, model.levels.len())?;
        // A length along the ray is the same in the space of the model.
        let to_model = world.inverse();
        model.solid.hit(
            to_model.transform_point3(origin),
            to_model.transform_vector3(direction),
        )
    }

    /// Submits the commands that fill a model, and gives its materials their tables.
    unsafe fn take_in(
        &mut self,
        device: &ID3D12Device,
        queue: &ID3D12CommandQueue,
        heap: &Descriptors,
        i: usize,
        ticket: u64,
        upload: Upload,
    ) -> Result<Ready> {
        let Upload {
            model,
            list,
            allocator,
            staging,
        } = upload;
        queue.ExecuteCommandLists(&[Some(list.cast()?)]);
        self.retired[i].commands.push((list, allocator));
        self.retired[i].resources.extend(staging);
        Ok(self.make_ready(device, heap, ticket, model))
    }

    /// Gives the materials of a model their tables.
    unsafe fn make_ready(
        &mut self,
        device: &ID3D12Device,
        heap: &Descriptors,
        ticket: u64,
        model: GpuModel,
    ) -> Ready {
        let mut looks = Vec::with_capacity(model.materials.len());
        for material in &model.materials {
            // The surface is both the roughness and the metal.
            let pictures = [
                material.color_map,
                material.normal_map,
                material.surface_map,
                material.surface_map,
            ];
            let slot = if pictures.iter().all(Option::is_none) {
                0
            } else if let Some(slot) = self.free.pop() {
                for (place, picture) in pictures.into_iter().enumerate() {
                    let view = heap.cpu(MODEL_PICTURES_SRV + PICTURES_PER_MATERIAL * slot + place);
                    match picture {
                        Some(picture) => device.CopyDescriptorsSimple(
                            1,
                            view,
                            model.views.cpu(picture as usize),
                            D3D12_DESCRIPTOR_HEAP_TYPE_CBV_SRV_UAV,
                        ),
                        None => write_nothing(device, view),
                    }
                }
                slot
            } else {
                eprintln!(
                    "More than {} materials with pictures: {} is drawn without its own.",
                    MODEL_MATERIALS - 1,
                    material.name
                );
                0
            };
            looks.push(Look::new(material, slot));
        }
        Ready {
            gpu: model,
            looks,
            ticket,
        }
    }

    /// Chooses what the frame draws of each model, and records the upload of the
    /// places. `shadow_cascades` are the cascades that are drawn if the shadows are.
    pub(super) unsafe fn prepare(
        &mut self,
        device: &ID3D12Device,
        list: &ID3D12GraphicsCommandList,
        i: usize,
        frame: &Frame,
        shadow_size: u32,
        shadow_cascades: [bool; SHADOW_CASCADES],
    ) -> Result<()> {
        let mut batches = std::mem::take(&mut self.batches);
        let shape = |id| self.shape(id);
        batches.fill(&self.instances, shape, frame, shadow_size, shadow_cascades);
        self.batches = batches;
        if self.batches.list.is_empty() {
            return Ok(());
        }
        let list_at = size_of_val(self.batches.placements.as_slice());
        let bytes = (list_at + size_of_val(self.batches.list.as_slice())) as u64;
        let room = bytes.next_power_of_two().max(MIN_FRAME_BYTES);
        if capacity(&self.written[i]) < bytes {
            // The GPU has done with the last frame that read it.
            self.written[i] = Some(buffer(
                device,
                room,
                D3D12_HEAP_TYPE_UPLOAD,
                D3D12_RESOURCE_STATE_GENERIC_READ,
            )?);
        }
        if capacity(&self.read) < bytes {
            let grown = buffer(
                device,
                room,
                D3D12_HEAP_TYPE_DEFAULT,
                D3D12_RESOURCE_STATE_COMMON,
            )?;
            self.retired[i].resources.extend(self.read.replace(grown));
        }
        if let (Some(written), Some(read)) = (&self.written[i], &self.read) {
            // One buffer holds both, the list after the placements.
            let placements = bytes_of(&self.batches.placements);
            upload_runs(written, [placements, bytes_of(&self.batches.list)])?;
            // A buffer comes back to the common state at the end of a frame.
            list.CopyBufferRegion(read, 0, written, 0, bytes);
            transition(list, read, D3D12_RESOURCE_STATE_COPY_DEST, SRV);
        }
        Ok(())
    }

    unsafe fn draw_batches(
        &self,
        list: &ID3D12GraphicsCommandList,
        heap: &Descriptors,
        batches: &[Batch],
        drawing: Drawing,
    ) {
        let (Some(places), false) = (&self.read, batches.is_empty()) else {
            return;
        };
        let projection = match drawing {
            Drawing::Shadow => Projection::Shadow,
            Drawing::Surfaces(_) | Drawing::Glass { .. } => Projection::Camera,
        };
        let address = places.GetGPUVirtualAddress();
        let list_at = (self.batches.placements.len() * size_of::<Placement>()) as u64;
        list.SetGraphicsRootShaderResourceView(PLACEMENTS_ROOT, address);
        list.SetGraphicsRootShaderResourceView(TREE_LIST_ROOT, address + list_at);
        list.SetGraphicsRoot32BitConstant(PASS_CONSTANT_ROOT, projection as u32, 0);
        let mut set = None;
        for batch in batches {
            let Some(ready) = self.ready(batch.model) else {
                continue;
            };
            list.SetGraphicsRoot32BitConstant(INSTANCE_BASE_ROOT, batch.run.start, 0);
            let motion = if batch.posed {
                ModelMotion::Posed
            } else {
                ModelMotion::Rest
            };
            let copies = batch.run.len() as u32;
            ready.draw(
                list,
                heap,
                |material| self.worn(ready, material, None),
                (batch.level, motion),
                [MODEL_PICTURES_ROOT, MODEL_MATERIAL_ROOT],
                &|look, motion| self.pipeline(look, motion, drawing),
                |faces| needs_material(faces, drawing),
                &mut set,
                |part, drawn| {
                    if drawn {
                        drew();
                        list.DrawIndexedInstanced(part.count, copies, part.first, 0, 0);
                    }
                },
            );
        }
    }

    /// What the material at `index` of a model looks like: the material of the library
    /// that it refers to, or `instead`, once it is there, and else what the model holds.
    fn worn<'a>(&'a self, ready: &'a Ready, index: usize, instead: Option<MaterialId>) -> &'a Look {
        // A billboard keeps its atlas, whatever the model wears.
        instead
            .filter(|_| ready.gpu.materials[index].shading == Shading::Surface)
            .or(ready.gpu.materials[index].link)
            .and_then(|id| self.materials.get(&id)?.ready.as_ref())
            .map_or(&ready.looks[index], |material| &material.look)
    }

    /// Draws one copy of a level of a model with the pipelines of someone else, whose
    /// root parameters for the pictures and for the material are `roots`. With
    /// `instead`, all of it wears that material of the library. `pipeline` is told the
    /// faces of each part and whether it is transparent, and leaves it out with none.
    pub(super) unsafe fn draw_alone<'a>(
        &self,
        list: &ID3D12GraphicsCommandList,
        heap: &Descriptors,
        (id, level, instead): (ModelId, usize, Option<MaterialId>),
        roots: [u32; 2],
        pipeline: impl Fn(ModelFaces, bool) -> Option<&'a ID3D12PipelineState>,
    ) {
        let ready = self.ready(id);
        if let Some(ready) = ready.filter(|ready| level < ready.gpu.levels.len()) {
            ready.draw(
                list,
                heap,
                |material| self.worn(ready, material, instead),
                (level, ModelMotion::Rest),
                roots,
                &|look, _| pipeline(look.faces, look.transparent),
                |_| true,
                &mut None,
                |part, drawn| {
                    if drawn {
                        drew();
                        list.DrawIndexedInstanced(part.count, 1, part.first, 0, 0);
                    }
                },
            );
        }
    }

    pub(super) unsafe fn surfaces(
        &self,
        list: &ID3D12GraphicsCommandList,
        heap: &Descriptors,
        pass: SurfacePass,
    ) {
        let batches = self.batches.camera();
        self.draw_batches(list, heap, batches, Drawing::Surfaces(pass));
    }

    /// Draws what the camera sees of the transparent surfaces, as `Drawing::Glass`.
    pub(super) unsafe fn glass(
        &self,
        list: &ID3D12GraphicsCommandList,
        heap: &Descriptors,
        layered: bool,
    ) {
        let batches = self.batches.camera();
        self.draw_batches(list, heap, batches, Drawing::Glass { layered });
    }

    /// Draws into the shadow map of a cascade the copies that stand still, or with
    /// `SHADOW_CASCADES` into the layer of what moves those that do.
    pub(super) unsafe fn shadows(
        &self,
        list: &ID3D12GraphicsCommandList,
        heap: &Descriptors,
        cascade: usize,
    ) {
        let batches = self.batches.shadow(cascade);
        self.draw_batches(list, heap, batches, Drawing::Shadow);
    }
}

/// Whether the pixels of such faces read their material: the shadow of what is not cut out
/// has no pixel shader.
fn needs_material(faces: ModelFaces, drawing: Drawing) -> bool {
    !matches!(drawing, Drawing::Shadow)
        || matches!(
            faces,
            ModelFaces::Cutout | ModelFaces::Billboard | ModelFaces::Voxels
        )
}

impl Ready {
    /// Draws copies of a level, a draw for each of its materials, which `issue` records:
    /// it is told of every part, and whether to draw it, as `pipeline` leaves out some.
    /// `looks` says which faces need their material, and `set` holds those whose pipeline
    /// is set.
    #[allow(clippy::too_many_arguments)]
    unsafe fn draw<'a, 'b>(
        &'b self,
        list: &ID3D12GraphicsCommandList,
        heap: &Descriptors,
        worn: impl Fn(usize) -> &'b Look,
        (level, motion): (usize, ModelMotion),
        [pictures_root, material_root]: [u32; 2],
        pipeline: &impl Fn(&Look, ModelMotion) -> Option<&'a ID3D12PipelineState>,
        looks: impl Fn(ModelFaces) -> bool,
        set: &mut Option<(ModelFaces, ModelMotion)>,
        mut issue: impl FnMut(&Part, bool),
    ) {
        let level = &self.gpu.levels[level];
        list.IASetVertexBuffers(
            0,
            Some(&[D3D12_VERTEX_BUFFER_VIEW {
                BufferLocation: level.vertices.GetGPUVirtualAddress(),
                SizeInBytes: level.vertex_bytes,
                StrideInBytes: size_of::<Vertex>() as u32,
            }]),
        );
        if let Some(skins) = level
            .skins
            .as_ref()
            .filter(|_| motion == ModelMotion::Posed)
        {
            list.IASetVertexBuffers(
                1,
                Some(&[D3D12_VERTEX_BUFFER_VIEW {
                    BufferLocation: skins.GetGPUVirtualAddress(),
                    SizeInBytes: level.skin_bytes,
                    StrideInBytes: size_of::<Skin>() as u32,
                }]),
            );
        }
        list.IASetIndexBuffer(Some(&D3D12_INDEX_BUFFER_VIEW {
            BufferLocation: level.indices.GetGPUVirtualAddress(),
            SizeInBytes: level.index_count * 4,
            Format: DXGI_FORMAT_R32_UINT,
        }));
        for part in &level.parts {
            let look = worn(part.material as usize);
            let Some(state) = pipeline(look, motion) else {
                issue(part, false);
                continue;
            };
            if *set != Some((look.faces, motion)) {
                list.SetPipelineState(state);
                *set = Some((look.faces, motion));
            }
            if looks(look.faces) {
                list.SetGraphicsRootDescriptorTable(
                    pictures_root,
                    heap.gpu(MODEL_PICTURES_SRV + PICTURES_PER_MATERIAL * look.slot),
                );
                list.SetGraphicsRoot32BitConstants(
                    material_root,
                    MODEL_CONSTANTS,
                    std::ptr::from_ref(&look.constants).cast(),
                    0,
                );
            }
            issue(part, true);
        }
    }
}

impl Look {
    /// Of a material that a model holds itself.
    fn new(material: &Material, slot: usize) -> Self {
        let worn = [
            material.color_map,
            material.normal_map,
            material.surface_map,
            material.surface_map,
        ]
        .map(|map| map.map(|_| false));
        let params = Params {
            color: material.color,
            metal: material.metal,
            roughness: material.roughness,
            cutoff: material.cutoff,
            double_sided: material.double_sided,
            transparent: material.transparent,
            opacity: material.opacity,
            ..Params::default()
        };
        // Its surface has the roughness in the green and the metal in the blue.
        let mut look = Self::of_library(&params, worn, [1, 2], slot);
        // The pictures of voxels are the boxes of their grid, which shaders of their own
        // walk.
        match material.shading {
            Shading::Voxels => look.faces = ModelFaces::Voxels,
            Shading::Billboard => look.faces = ModelFaces::Billboard,
            Shading::Surface => {}
        }
        look.transparent &= material.shading == Shading::Surface;
        look
    }

    /// Of numbers, with the colour, normal, roughness and metal textures of the table
    /// `slot`. `worn` says which ones are there, and whether each keeps the red alone;
    /// `channels` which channels the roughness and the metal are read from. The table 0
    /// holds none.
    fn of_library(
        params: &Params,
        worn: [Option<bool>; 4],
        channels: [u8; 2],
        slot: usize,
    ) -> Self {
        let present = worn
            .into_iter()
            .zip([HAS_COLOR, HAS_NORMAL, HAS_ROUGHNESS, HAS_METAL])
            .filter(|&(worn, _)| worn.is_some() && slot != 0)
            .fold(0, |bits, (_, bit)| bits | bit);
        let channel = |at: usize| match worn[2 + at] {
            Some(false) => u32::from(channels[at].min(3)),
            _ => 0,
        };
        let bits = present | channel(0) << ROUGHNESS_CHANNEL | channel(1) << METAL_CHANNEL;
        let mut look = Self {
            slot,
            faces: ModelFaces::Front,
            transparent: false,
            constants: MaterialConstants {
                color: [0.0; 3],
                metal: 0.0,
                roughness: 0.0,
                cutoff: 0.0,
                bits,
                normal_strength: 0.0,
                tiling: [1.0; 2],
                opacity: 1.0,
                specular: 1.0,
            },
        };
        look.apply(params);
        look
    }

    /// Takes these numbers, with the pictures that it has.
    fn apply(&mut self, params: &Params) {
        let bits = self.constants.bits & !GREEN_DOWN;
        self.faces = if params.cutoff > 0.0 && bits & HAS_COLOR != 0 {
            ModelFaces::Cutout
        } else if params.double_sided {
            ModelFaces::TwoSided
        } else {
            ModelFaces::Front
        };
        self.transparent = params.transparent;
        self.constants = MaterialConstants {
            color: params.color,
            metal: params.metal,
            roughness: params.roughness,
            cutoff: params.cutoff,
            bits: bits | if params.flip_green { GREEN_DOWN } else { 0 },
            normal_strength: params.normal_strength,
            tiling: params.tiling,
            opacity: params.opacity,
            specular: params.specular,
        };
    }
}

/// A view of no picture, which reads as zero.
unsafe fn write_nothing(device: &ID3D12Device, view: D3D12_CPU_DESCRIPTOR_HANDLE) {
    device.CreateShaderResourceView(
        None,
        Some(&D3D12_SHADER_RESOURCE_VIEW_DESC {
            Format: DXGI_FORMAT_R8G8B8A8_UNORM,
            ViewDimension: D3D12_SRV_DIMENSION_TEXTURE2D,
            Shader4ComponentMapping: D3D12_DEFAULT_SHADER_4_COMPONENT_MAPPING,
            Anonymous: D3D12_SHADER_RESOURCE_VIEW_DESC_0 {
                Texture2D: D3D12_TEX2D_SRV {
                    MipLevels: 1,
                    ..Default::default()
                },
            },
        }),
        view,
    );
}
