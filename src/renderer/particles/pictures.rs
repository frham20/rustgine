//! The textures of the library that particles wear. Each is read on a thread of its own,
//! as it may have to be compressed first, and is uploaded by the frame that finds it
//! read; until then the emitter shows its built-in sprite.

use crate::{
    cache,
    ecs::id::TextureId,
    gpu::{label, texture, Descriptors},
    profiler::memory::Category,
    renderer::{
        layout::{PARTICLE_PICTURES, PARTICLE_PICTURES_SRV},
        sampled_texture::{dxgi, upload_mips},
    },
    textures::{cook::Cooked, TextureFiles},
};
use std::{
    collections::HashMap,
    sync::mpsc::{self, Receiver, TryRecvError},
    thread,
};
use windows::{
    core::Result,
    Win32::Graphics::{Direct3D12::*, Dxgi::Common::DXGI_FORMAT_R8G8B8A8_UNORM},
};

enum State {
    Loading(Receiver<std::result::Result<Cooked, String>>),
    Ready(ID3D12Resource),
    /// Said once; the built-in sprite stays.
    Failed,
}

struct Picture {
    /// That of the file that was read.
    revision: u64,
    /// Where its view is, in the table.
    place: usize,
    /// Whether an emitter of this frame wears it.
    worn: bool,
    state: State,
}

pub(super) struct Pictures {
    held: HashMap<TextureId, Picture>,
    /// The views, which are copied into the table of the frame slot that is recorded.
    views: Descriptors,
    /// What the commands of each frame slot read, kept until it comes round again.
    retired: Vec<Vec<ID3D12Resource>>,
    slot: usize,
}

/// The view of no texture, which reads as transparent.
unsafe fn empty(device: &ID3D12Device, at: D3D12_CPU_DESCRIPTOR_HANDLE) {
    let view = D3D12_SHADER_RESOURCE_VIEW_DESC {
        Format: DXGI_FORMAT_R8G8B8A8_UNORM,
        ViewDimension: D3D12_SRV_DIMENSION_TEXTURE2D,
        Shader4ComponentMapping: D3D12_DEFAULT_SHADER_4_COMPONENT_MAPPING,
        Anonymous: D3D12_SHADER_RESOURCE_VIEW_DESC_0 {
            Texture2D: D3D12_TEX2D_SRV {
                MipLevels: 1,
                ..Default::default()
            },
        },
    };
    device.CreateShaderResourceView(None, Some(&view), at);
}

impl Pictures {
    pub unsafe fn new(device: &ID3D12Device, frame_count: usize) -> Result<Self> {
        let views = Descriptors::waiting(device, PARTICLE_PICTURES as u32)?;
        for place in 0..PARTICLE_PICTURES {
            empty(device, views.cpu(place));
        }
        Ok(Self {
            held: HashMap::new(),
            views,
            retired: (0..frame_count).map(|_| Vec::new()).collect(),
            slot: 0,
        })
    }

    /// Starts the frame of `slot`, whose last commands the GPU has finished.
    pub fn begin(&mut self, slot: usize) {
        self.slot = slot;
        self.retired[slot].clear();
        for picture in self.held.values_mut() {
            picture.worn = false;
        }
    }

    /// The place in the table of the texture `id`, or `None` while it cannot be drawn.
    /// The first call for a texture, and one after its file changed, starts to read it.
    pub unsafe fn place(
        &mut self,
        device: &ID3D12Device,
        list: &ID3D12GraphicsCommandList,
        files: &TextureFiles,
        id: TextureId,
    ) -> Option<u32> {
        let file = files.get(&id)?;
        if self
            .held
            .get(&id)
            .is_some_and(|picture| picture.revision != file.revision)
        {
            self.forget(device, id);
        }
        if !self.held.contains_key(&id) {
            let place = self.free_place(device)?;
            let (sender, receiver) = mpsc::channel();
            let path = file.path.clone();
            thread::spawn(move || {
                let cooked = cache::texture(&path, cache::root().as_deref())
                    .map(|(cooked, _)| cooked)
                    .map_err(|error| format!("{}: {error}", path.display()));
                // Nobody waits for it once the particles are gone.
                let _ = sender.send(cooked);
            });
            self.held.insert(
                id,
                Picture {
                    revision: file.revision,
                    place,
                    worn: true,
                    state: State::Loading(receiver),
                },
            );
        }
        let picture = self.held.get_mut(&id)?;
        picture.worn = true;
        if let State::Loading(receiver) = &picture.state {
            picture.state = match receiver.try_recv() {
                Err(TryRecvError::Empty) => return None,
                Ok(Ok(cooked)) => {
                    let view = self.views.cpu(picture.place);
                    let staging = &mut self.retired[self.slot];
                    match upload(device, list, view, staging, &cooked) {
                        Ok(resource) => State::Ready(resource),
                        Err(error) => {
                            eprintln!("A texture of particles was not uploaded: {error}");
                            State::Failed
                        }
                    }
                }
                Ok(Err(error)) => {
                    eprintln!("A texture of particles was not read: {error}");
                    State::Failed
                }
                Err(TryRecvError::Disconnected) => State::Failed,
            };
        }
        matches!(picture.state, State::Ready(_)).then_some(picture.place as u32)
    }

    /// The first place that no texture has, once one that is not worn gave up its own.
    unsafe fn free_place(&mut self, device: &ID3D12Device) -> Option<usize> {
        if self.held.len() >= PARTICLE_PICTURES {
            let unworn = self.held.iter().find(|(_, picture)| !picture.worn);
            let id = *unworn?.0;
            self.forget(device, id);
        }
        (0..PARTICLE_PICTURES).find(|&place| self.held.values().all(|held| held.place != place))
    }

    unsafe fn forget(&mut self, device: &ID3D12Device, id: TextureId) {
        let Some(picture) = self.held.remove(&id) else {
            return;
        };
        empty(device, self.views.cpu(picture.place));
        // The commands of the frames in flight may still read it.
        if let State::Ready(resource) = picture.state {
            self.retired[self.slot].push(resource);
        }
    }

    /// Whether a texture that is worn is still being read.
    pub fn loading(&self) -> bool {
        self.held
            .values()
            .any(|picture| picture.worn && matches!(picture.state, State::Loading(_)))
    }

    /// Writes the table of the frame slot into `heap`, the heap that the shaders see.
    pub unsafe fn show(&self, device: &ID3D12Device, heap: &Descriptors) {
        device.CopyDescriptorsSimple(
            PARTICLE_PICTURES as u32,
            heap.cpu(table(self.slot)),
            self.views.cpu(0),
            D3D12_DESCRIPTOR_HEAP_TYPE_CBV_SRV_UAV,
        );
    }
}

/// Where the table of a frame slot starts in the heap of a world.
pub(super) fn table(slot: usize) -> usize {
    PARTICLE_PICTURES_SRV + slot * PARTICLE_PICTURES
}

unsafe fn upload(
    device: &ID3D12Device,
    list: &ID3D12GraphicsCommandList,
    view: D3D12_CPU_DESCRIPTOR_HANDLE,
    staging: &mut Vec<ID3D12Resource>,
    cooked: &Cooked,
) -> Result<ID3D12Resource> {
    let [width, height] = cooked.size;
    let mut desc = texture(
        width,
        height,
        dxgi(cooked.format, cooked.srgb),
        D3D12_RESOURCE_FLAG_NONE,
    );
    desc.MipLevels = cooked.levels as u16;
    let resource = upload_mips(device, list, view, staging, &desc, &[&cooked.data])?;
    label(&resource, "Texture of particles", Category::Textures);
    Ok(resource)
}
