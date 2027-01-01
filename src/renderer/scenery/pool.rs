//! The buffers of the forest that were replaced, kept to be written again. Following the
//! camera replaces them at every new tile of undergrowth, and making and freeing that
//! many committed resources costs tens of milliseconds.

use crate::gpu::{buffer_with_flags, upload};
use windows::{core::Result, Win32::Graphics::Direct3D12::*};

/// The smallest buffer that is made: a committed buffer takes that much anyway.
const SMALLEST: u64 = 64 * 1024;
/// The most buffers that wait to be used again.
const MOST_FREE: usize = 96;

#[derive(Default)]
pub(super) struct Pool {
    /// What was replaced while recording for each upload slot: the GPU may read it until
    /// that slot comes back.
    retired: [Vec<ID3D12Resource>; 2],
    free: Vec<ID3D12Resource>,
    slot: usize,
}

impl Pool {
    /// Call before recording for the upload slot `slot`, once the GPU is done with
    /// what was last recorded for it.
    pub(super) fn turn(&mut self, slot: usize) {
        self.slot = slot;
        self.free.append(&mut self.retired[slot]);
        let extra = self.free.len().saturating_sub(MOST_FREE);
        self.free.drain(..extra);
    }

    /// Takes back a buffer that the commands being recorded, or those before, use.
    pub(super) fn retire(&mut self, buffer: ID3D12Resource) {
        self.retired[self.slot].push(buffer);
    }

    /// A buffer of at least `bytes` that the GPU does not use: an upload buffer, or
    /// one of the default heap, in the common state, with `flags`.
    pub(super) unsafe fn take(
        &mut self,
        device: &ID3D12Device,
        bytes: u64,
        heap: D3D12_HEAP_TYPE,
        flags: D3D12_RESOURCE_FLAGS,
    ) -> Result<ID3D12Resource> {
        let size = bytes.max(SMALLEST).next_power_of_two();
        let fits = |buffer: &ID3D12Resource| {
            let desc = buffer.GetDesc();
            let mut held = D3D12_HEAP_PROPERTIES::default();
            desc.Width == size
                && desc.Flags == flags
                && buffer.GetHeapProperties(Some(&mut held), None).is_ok()
                && held.Type == heap
        };
        if let Some(at) = self.free.iter().position(fits) {
            return Ok(self.free.swap_remove(at));
        }
        let state = if heap == D3D12_HEAP_TYPE_UPLOAD {
            D3D12_RESOURCE_STATE_GENERIC_READ
        } else {
            D3D12_RESOURCE_STATE_COMMON
        };
        buffer_with_flags(device, size, heap, state, flags)
    }

    /// An upload buffer that holds `values`.
    pub(super) unsafe fn filled<T>(
        &mut self,
        device: &ID3D12Device,
        values: &[T],
    ) -> Result<ID3D12Resource> {
        let buffer = self.take(
            device,
            size_of_val(values) as u64,
            D3D12_HEAP_TYPE_UPLOAD,
            D3D12_RESOURCE_FLAG_NONE,
        )?;
        upload(&buffer, values)?;
        Ok(buffer)
    }
}
