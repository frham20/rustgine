//! The materials of the library on the GPU. The models refer to them by their identity,
//! and wear what the model itself holds until one is there, or if there is none. A
//! material wears textures of the library (`textures`), one of which can also be
//! loaded for its preview.

use super::{
    loading::MaterialUpload,
    textures::{GpuTexture, TextureUpload},
    Look, Models, Source,
};
use crate::{
    ecs::id::{MaterialId, TextureId},
    gpu::Descriptors,
    materials::Params,
    renderer::layout::{MODEL_PICTURES_SRV, PICTURES_PER_MATERIAL},
    textures::{Format, TextureFiles},
};
use std::{path::PathBuf, sync::Arc};
use windows::{
    core::{Interface, Result},
    Win32::Graphics::Direct3D12::*,
};

/// The textures of a material or of a preview, and their table in the heap.
pub(super) struct ReadyMaterial {
    pub look: Look,
    /// By their place in the table. Kept for their views.
    textures: [Option<Arc<GpuTexture>>; PICTURES_PER_MATERIAL],
    /// The textures that were asked for, with the revision that each one had.
    used: Vec<(TextureId, Option<u64>)>,
}

impl ReadyMaterial {
    /// Whether the library has other textures than the ones that this wears.
    fn outdated(&self, files: &TextureFiles) -> bool {
        self.used
            .iter()
            .any(|(id, revision)| files.get(id).map(|file| file.revision) != *revision)
    }
}

#[derive(Default)]
pub(super) struct MaterialEntry {
    /// The last request for this material: the answers to the others are left out.
    ticket: u64,
    pub waiting: bool,
    /// The library did not have it.
    missing: bool,
    pub ready: Option<ReadyMaterial>,
    /// The numbers that are being changed, which win over those of the file.
    params: Option<Params>,
}

/// The texture that the preview of the library shows.
#[derive(Default)]
pub(super) struct ShownEntry {
    ticket: u64,
    id: Option<TextureId>,
    /// The revision of the file that was last asked for.
    revision: u64,
    pub waiting: bool,
    ready: Option<ReadyMaterial>,
}

/// What a material gives to a layer of the ground.
pub(in crate::renderer) struct GroundMaterial {
    /// The views of its colour, normals and roughness, which the shaders cannot see.
    pub views: [Option<D3D12_CPU_DESCRIPTOR_HANDLE>; 3],
    pub color: [f32; 3],
    pub roughness: f32,
    pub specular: f32,
    pub normal_strength: f32,
    pub tiling: [f32; 2],
    /// The flags of `ModelMaterial` for those three pictures.
    pub bits: u32,
    /// The alpha under which the colour is cut out.
    pub cutoff: f32,
}

/// What the preview needs to draw the texture that it shows.
pub(in crate::renderer) struct ShownTexture {
    /// Where its table is in the heap; the texture is first in it.
    pub view: usize,
    pub size: [u32; 2],
    pub levels: u32,
    pub format: Format,
    pub srgb: bool,
}

impl Models {
    /// The materials of the library that the models refer to.
    pub fn linked_materials(&self) -> impl Iterator<Item = MaterialId> + '_ {
        self.entries
            .values()
            .filter_map(|entry| entry.ready.as_ref())
            .flat_map(|ready| ready.gpu.materials.iter())
            .filter_map(|material| material.link)
    }

    /// Whether this material was asked for, whatever became of it.
    pub fn knows_material(&self, id: MaterialId) -> bool {
        self.materials.contains_key(&id)
    }

    /// Whether this material was not in the library when it was last asked for.
    pub fn lacks_material(&self, id: MaterialId) -> bool {
        self.materials.get(&id).is_some_and(|entry| entry.missing)
    }

    /// Where the textures of the library are, as the materials that are loaded from
    /// now on find them.
    pub fn use_textures(&mut self, files: &Arc<TextureFiles>) {
        self.textures.clone_from(files);
    }

    /// Whether a texture that this material wears has changed since it was loaded.
    pub fn material_outdated(&self, id: MaterialId) -> bool {
        self.materials.get(&id).is_some_and(|entry| {
            !entry.waiting
                && (entry.ready.as_ref()).is_some_and(|ready| ready.outdated(&self.textures))
        })
    }

    /// Loads a material, or loads it again if its file changed: the old one is drawn
    /// until the new one is there.
    pub fn load_material(&mut self, id: MaterialId, path: PathBuf) {
        self.next_ticket += 1;
        let entry = self.materials.entry(id).or_default();
        entry.ticket = self.next_ticket;
        entry.waiting = true;
        entry.missing = false;
        // The file says them again; `set_params` puts back those that are being changed.
        entry.params = None;
        let source = Source::Material(id, path, self.textures.clone());
        self.loader.ask(entry.ticket, source);
    }

    /// Takes note that the library does not have a material.
    pub fn miss_material(&mut self, id: MaterialId) {
        self.next_ticket += 1;
        let entry = self.materials.entry(id).or_default();
        let old = entry.ready.take();
        *entry = MaterialEntry {
            ticket: self.next_ticket,
            missing: true,
            ..Default::default()
        };
        self.changed |= old.is_some();
        self.dropped_materials.extend(old);
    }

    /// Lets go of the materials that `wanted` refuses.
    pub fn keep_materials(&mut self, wanted: impl Fn(MaterialId) -> bool) {
        let gone: Vec<MaterialId> = self
            .materials
            .keys()
            .copied()
            .filter(|&id| !wanted(id))
            .collect();
        for id in gone {
            let ready = self.materials.remove(&id).and_then(|entry| entry.ready);
            self.dropped_materials.extend(ready);
        }
    }

    /// Whether a material is there to be drawn.
    pub fn material_drawable(&self, id: MaterialId) -> bool {
        self.materials
            .get(&id)
            .is_some_and(|entry| entry.ready.is_some())
    }

    /// A material as a layer of the ground wears it, once it is there.
    pub(in crate::renderer) fn ground_material(&self, id: MaterialId) -> Option<GroundMaterial> {
        let ready = self.materials.get(&id)?.ready.as_ref()?;
        let constants = &ready.look.constants;
        Some(GroundMaterial {
            views: std::array::from_fn(|picture| {
                let texture = ready.textures[picture].as_ref()?;
                Some(unsafe { texture.view.cpu(0) })
            }),
            color: constants.color,
            roughness: constants.roughness,
            specular: constants.specular,
            normal_strength: constants.normal_strength,
            tiling: constants.tiling,
            // Without a table, the flags of its pictures are not set.
            bits: constants.bits,
            cutoff: constants.cutoff,
        })
    }

    /// Whether a material is still being loaded.
    pub fn material_loading(&self, id: MaterialId) -> bool {
        self.materials.get(&id).is_none_or(|entry| entry.waiting)
    }

    /// Sets the numbers of a material, in place of what its file said.
    pub fn set_params(&mut self, id: MaterialId, params: Params) {
        let Some(entry) = self.materials.get_mut(&id) else {
            return;
        };
        if entry.params == Some(params) {
            return;
        }
        entry.params = Some(params);
        if let Some(ready) = &mut entry.ready {
            ready.look.apply(&params);
            // What is cut out has its shape in the shadows.
            self.changed = true;
        }
    }

    /// Loads the texture that the preview shows, and loads it again when its file
    /// changes; lets go of the one before it.
    pub fn show_texture(&mut self, id: Option<TextureId>) {
        let file = id.and_then(|id| Some((id, self.textures.get(&id)?.revision)));
        let asked = file.map(|(id, _)| id);
        let revision = file.map_or(0, |(_, revision)| revision);
        if (self.shown.id, self.shown.revision) == (asked, revision) {
            return;
        }
        // Another one is not to be shown in the meantime.
        if self.shown.id != asked {
            self.dropped_materials.extend(self.shown.ready.take());
        }
        self.next_ticket += 1;
        self.shown.ticket = self.next_ticket;
        self.shown.id = asked;
        self.shown.revision = revision;
        self.shown.waiting = asked.is_some();
        if let Some(id) = asked {
            let source = Source::Texture(id, self.textures.clone());
            self.loader.ask(self.next_ticket, source);
        }
    }

    /// Whether the texture of the preview is still being loaded.
    pub fn texture_loading(&self) -> bool {
        self.shown.waiting
    }

    pub(in crate::renderer) fn shown_texture(&self) -> Option<ShownTexture> {
        let ready = self.shown.ready.as_ref()?;
        let texture = ready.textures[0].as_ref()?;
        Some(ShownTexture {
            view: MODEL_PICTURES_SRV + PICTURES_PER_MATERIAL * ready.look.slot,
            size: texture.size,
            levels: texture.levels,
            format: texture.format,
            srgb: texture.srgb,
        })
    }

    /// Submits the commands that fill a texture.
    pub(super) unsafe fn take_in_texture(
        &mut self,
        queue: &ID3D12CommandQueue,
        i: usize,
        upload: TextureUpload,
    ) -> Result<()> {
        let TextureUpload {
            list,
            allocator,
            staging,
            texture,
        } = upload;
        queue.ExecuteCommandLists(&[Some(list.cast()?)]);
        self.retired[i].commands.push((list, allocator));
        self.retired[i].resources.extend(staging);
        self.retired[i].textures.push(texture);
        Ok(())
    }

    /// A free table of the heap with the views of `textures`, or the one that holds
    /// nothing if there are none, or no table left.
    unsafe fn table(
        &mut self,
        device: &ID3D12Device,
        heap: &Descriptors,
        textures: &[Option<Arc<GpuTexture>>; PICTURES_PER_MATERIAL],
    ) -> usize {
        if textures.iter().all(Option::is_none) {
            return 0;
        }
        let Some(slot) = self.free.pop() else {
            eprintln!("Too many materials with pictures: one is drawn without its own.");
            return 0;
        };
        for (place, texture) in textures.iter().enumerate() {
            let view = heap.cpu(MODEL_PICTURES_SRV + PICTURES_PER_MATERIAL * slot + place);
            match texture {
                Some(texture) => device.CopyDescriptorsSimple(
                    1,
                    view,
                    texture.view.cpu(0),
                    D3D12_DESCRIPTOR_HEAP_TYPE_CBV_SRV_UAV,
                ),
                None => super::write_nothing(device, view),
            }
        }
        slot
    }

    /// Gives a material its table and takes it in.
    pub(super) unsafe fn take_in_material(
        &mut self,
        device: &ID3D12Device,
        heap: &Descriptors,
        i: usize,
        id: MaterialId,
        upload: MaterialUpload,
    ) {
        let MaterialUpload {
            params,
            textures,
            channels,
            used,
        } = upload;
        let slot = self.table(device, heap, &textures);
        let entry = self.materials.entry(id).or_default();
        entry.waiting = false;
        let numbers = entry.params.unwrap_or(params);
        let worn = textures
            .each_ref()
            .map(|texture| texture.as_ref().map(|texture| texture.format.is_single()));
        let ready = ReadyMaterial {
            look: Look::of_library(&numbers, worn, channels, slot),
            textures,
            used,
        };
        let old = entry.ready.replace(ready);
        self.retired[i].materials.extend(old);
        self.changed = true;
    }

    /// Takes in the texture of the preview, if it is still the one that is asked for.
    pub(super) unsafe fn take_in_shown(
        &mut self,
        device: &ID3D12Device,
        heap: &Descriptors,
        i: usize,
        ticket: u64,
        loaded: std::result::Result<Arc<GpuTexture>, String>,
    ) {
        if self.shown.ticket != ticket {
            return;
        }
        self.shown.waiting = false;
        let textures = match loaded {
            Ok(texture) => [Some(texture), None, None, None],
            Err(error) => {
                eprintln!("A texture could not be loaded: {error}");
                Default::default()
            }
        };
        let slot = self.table(device, heap, &textures);
        let ready = ReadyMaterial {
            look: Look::of_library(&Params::default(), [None; 4], [0; 2], slot),
            textures,
            used: Vec::new(),
        };
        let old = self.shown.ready.replace(ready);
        self.retired[i].materials.extend(old);
    }

    /// Takes in a material that could not be loaded.
    pub(super) fn fail_material(&mut self, i: usize, id: MaterialId, error: &str) {
        eprintln!("A material could not be loaded: {error}");
        let entry = self.materials.entry(id).or_default();
        entry.waiting = false;
        let old = entry.ready.take();
        self.changed |= old.is_some();
        self.retired[i].materials.extend(old);
    }

    /// Whether the answer to the request `ticket` still matters.
    pub(super) fn awaits_material(&self, id: MaterialId, ticket: u64) -> bool {
        self.materials
            .get(&id)
            .is_some_and(|entry| entry.ticket == ticket)
    }
}
