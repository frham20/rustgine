//! The materials of the library on the GPU. The models refer to them by their identity,
//! and wear what the model itself holds until one is there, or if there is none.

use super::{loading::MaterialUpload, Look, Models, Source};
use crate::{
    ecs::id::MaterialId,
    materials::Params,
    renderer::layout::{MODEL_PICTURES_SRV, PICTURES_PER_MATERIAL},
};
use std::path::PathBuf;
use windows::{
    core::{Interface, Result},
    Win32::Graphics::Direct3D12::*,
};

/// A material that can be drawn.
pub(super) struct ReadyMaterial {
    pub look: Look,
    /// Kept for their views.
    _pictures: Vec<ID3D12Resource>,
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
        self.loader.ask(entry.ticket, Source::Material(id, path));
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

    /// Submits the commands that fill a material, and gives it its table.
    pub(super) unsafe fn take_in_material(
        &mut self,
        device: &ID3D12Device,
        queue: &ID3D12CommandQueue,
        heap: &crate::gpu::Descriptors,
        i: usize,
        id: MaterialId,
        upload: MaterialUpload,
    ) -> Result<()> {
        let MaterialUpload {
            params,
            pictures,
            textures,
            views,
            list,
            allocator,
            staging,
        } = upload;
        queue.ExecuteCommandLists(&[Some(list.cast()?)]);
        self.retired[i].commands.push((list, allocator));
        self.retired[i].resources.extend(staging);
        let slot = if pictures.iter().all(Option::is_none) {
            0
        } else if let Some(slot) = self.free.pop() {
            for (place, picture) in pictures.into_iter().enumerate() {
                let view = heap.cpu(MODEL_PICTURES_SRV + PICTURES_PER_MATERIAL * slot + place);
                match picture {
                    Some(picture) => device.CopyDescriptorsSimple(
                        1,
                        view,
                        views.cpu(picture),
                        D3D12_DESCRIPTOR_HEAP_TYPE_CBV_SRV_UAV,
                    ),
                    None => super::write_nothing(device, view),
                }
            }
            slot
        } else {
            eprintln!("Too many materials with pictures: one is drawn without its own.");
            0
        };
        let entry = self.materials.entry(id).or_default();
        entry.waiting = false;
        let numbers = entry.params.unwrap_or(params);
        let ready = ReadyMaterial {
            look: Look::of_library(&numbers, pictures.map(|p| p.is_some()), slot),
            _pictures: textures,
        };
        let old = entry.ready.replace(ready);
        self.retired[i].materials.extend(old);
        self.changed = true;
        Ok(())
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
