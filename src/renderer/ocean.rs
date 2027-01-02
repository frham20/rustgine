//! The waves of the open sea on the GPU: their spectrum, made on the CPU when the settings
//! change, and each frame the passes of `ocean_sim.hlsl` that give the displacement and the
//! slopes of the surface at that time.

use super::layout::{OCEAN_SRV, OCEAN_UAV};
use crate::{
    gpu::*,
    ocean::{OceanSettings, Waves, CASCADES, PATCH_M, PERIOD_S, SIZE},
    pipeline::{OceanPipelines, OCEAN_CONSTANTS},
    profiler::memory::Category,
};
use windows::{
    core::Result,
    Win32::Graphics::{Direct3D12::*, Dxgi::Common::*},
};

/// Levels of the displacement and of the slopes, down to one texel.
const LEVELS: u32 = SIZE.ilog2() + 1;
/// The UAVs of the sim: what is transformed, then each level of the displacement, then
/// each level of the slopes.
pub(super) const OCEAN_UAVS: usize = 1 + 2 * LEVELS as usize;
const FORMAT: DXGI_FORMAT = DXGI_FORMAT_R16G16B16A16_FLOAT;
/// The state in which the textures are between two sims: every stage reads them.
const SAMPLED: D3D12_RESOURCE_STATES = D3D12_RESOURCE_STATE_ALL_SHADER_RESOURCE;
/// The time in seconds over which foam fades to a third.
const FOAM_FADE_S: f32 = 3.0;
/// When the clock jumps, as at the first frame, the foam of the last seconds is made again
/// in steps of this many seconds.
/// An even number, so that a frame always changes which slices it writes.
const WARM_STEPS: u32 = 12;
const WARM_STEP_S: f32 = 0.25;

/// The 32-bit constants of `cbuffer Ocean` in `ocean_sim.hlsl`.
#[repr(C)]
#[derive(Clone, Copy)]
struct Constants {
    patches: [f32; 4],
    time: f32,
    period: f32,
    choppiness: f32,
    foam_fade: f32,
    foam_from: f32,
    foam_gain: f32,
    current: u32,
    previous: u32,
    level: u32,
}

const _: () = assert!(size_of::<Constants>() == 4 * OCEAN_CONSTANTS as usize);

/// What the shaders that draw the sea are told, in the frame constants.
#[derive(Clone, Copy)]
pub(super) struct SeaState {
    /// First slice of the displacement that this frame wrote, 0 or `CASCADES`.
    pub current: u32,
    /// The variance of the slope, along one axis, of the waves shorter than those that
    /// the textures hold.
    pub fine_variance: f32,
}

struct Spectrum {
    settings: OceanSettings,
    depth_m: f32,
    slope_variance: f32,
}

/// What the passes of the next frame make.
struct Pending {
    time: f64,
    /// Seconds since the last sim, none if the foam is made again.
    since: Option<f64>,
    /// The upload buffer that holds a new spectrum.
    upload: Option<usize>,
}

pub(super) struct Ocean {
    amplitudes: ID3D12Resource,
    uploads: Vec<ID3D12Resource>,
    /// What is transformed, which only its views name.
    _transform: ID3D12Resource,
    displacement: ID3D12Resource,
    slopes: ID3D12Resource,
    spectrum: Option<Spectrum>,
    pending: Option<Pending>,
    /// The time of the last sim, on the clock of the sea.
    time: Option<f64>,
    current: u32,
}

/// A view of `levels` of an array of `slices`, from `first`.
fn array_srv(format: DXGI_FORMAT, levels: u32, slices: u32) -> D3D12_SHADER_RESOURCE_VIEW_DESC {
    D3D12_SHADER_RESOURCE_VIEW_DESC {
        Format: format,
        ViewDimension: D3D12_SRV_DIMENSION_TEXTURE2DARRAY,
        Shader4ComponentMapping: D3D12_DEFAULT_SHADER_4_COMPONENT_MAPPING,
        Anonymous: D3D12_SHADER_RESOURCE_VIEW_DESC_0 {
            Texture2DArray: D3D12_TEX2D_ARRAY_SRV {
                MipLevels: levels,
                ArraySize: slices,
                ..Default::default()
            },
        },
    }
}

fn array_uav(format: DXGI_FORMAT, level: u32, slices: u32) -> D3D12_UNORDERED_ACCESS_VIEW_DESC {
    D3D12_UNORDERED_ACCESS_VIEW_DESC {
        Format: format,
        ViewDimension: D3D12_UAV_DIMENSION_TEXTURE2DARRAY,
        Anonymous: D3D12_UNORDERED_ACCESS_VIEW_DESC_0 {
            Texture2DArray: D3D12_TEX2D_ARRAY_UAV {
                MipSlice: level,
                ArraySize: slices,
                ..Default::default()
            },
        },
    }
}

unsafe fn array(
    device: &ID3D12Device,
    format: DXGI_FORMAT,
    levels: u32,
    slices: u32,
    state: D3D12_RESOURCE_STATES,
    name: &str,
) -> Result<ID3D12Resource> {
    let mut desc = texture(
        SIZE as u32,
        SIZE as u32,
        format,
        D3D12_RESOURCE_FLAG_ALLOW_UNORDERED_ACCESS,
    );
    desc.MipLevels = levels as u16;
    desc.DepthOrArraySize = slices as u16;
    let array = resource(device, D3D12_HEAP_TYPE_DEFAULT, &desc, state, None)?;
    label(&array, name, Category::Water);
    Ok(array)
}

impl Ocean {
    /// Fills the views of a heap whose world has no sea yet, which the draws bind anyway.
    pub(super) unsafe fn clear_views(device: &ID3D12Device, srv: &Descriptors) {
        for at in 0..2 {
            device.CreateShaderResourceView(
                None,
                Some(&array_srv(FORMAT, 1, 1)),
                srv.cpu(OCEAN_SRV + at),
            );
        }
    }

    /// Makes the buffers and the textures, and their views in `srv`.
    pub(super) unsafe fn new(
        device: &ID3D12Device,
        srv: &Descriptors,
        frames: usize,
    ) -> Result<Self> {
        let bytes = (CASCADES * SIZE * SIZE * size_of::<[f32; 4]>()) as u64;
        let amplitudes = buffer(
            device,
            bytes,
            D3D12_HEAP_TYPE_DEFAULT,
            D3D12_RESOURCE_STATE_COMMON,
        )?;
        label(&amplitudes, "Spectrum of the sea", Category::Water);
        let uploads = (0..frames)
            .map(|_| {
                buffer(
                    device,
                    bytes,
                    D3D12_HEAP_TYPE_UPLOAD,
                    D3D12_RESOURCE_STATE_GENERIC_READ,
                )
            })
            .collect::<Result<_>>()?;
        let cascades = CASCADES as u32;
        let waves = array(
            device,
            DXGI_FORMAT_R32G32B32A32_FLOAT,
            1,
            2 * cascades,
            D3D12_RESOURCE_STATE_UNORDERED_ACCESS,
            "Transform of the sea",
        )?;
        let displacement = array(
            device,
            FORMAT,
            LEVELS,
            2 * cascades,
            SAMPLED,
            "Waves of the sea",
        )?;
        let slopes = array(
            device,
            FORMAT,
            LEVELS,
            cascades,
            SAMPLED,
            "Slopes of the sea",
        )?;
        device.CreateShaderResourceView(
            &displacement,
            Some(&array_srv(FORMAT, LEVELS, 2 * cascades)),
            srv.cpu(OCEAN_SRV),
        );
        device.CreateShaderResourceView(
            &slopes,
            Some(&array_srv(FORMAT, LEVELS, cascades)),
            srv.cpu(OCEAN_SRV + 1),
        );
        device.CreateUnorderedAccessView(
            &waves,
            None,
            Some(&array_uav(DXGI_FORMAT_R32G32B32A32_FLOAT, 0, 2 * cascades)),
            srv.cpu(OCEAN_UAV),
        );
        for level in 0..LEVELS {
            device.CreateUnorderedAccessView(
                &displacement,
                None,
                Some(&array_uav(FORMAT, level, 2 * cascades)),
                srv.cpu(OCEAN_UAV + 1 + level as usize),
            );
            device.CreateUnorderedAccessView(
                &slopes,
                None,
                Some(&array_uav(FORMAT, level, cascades)),
                srv.cpu(OCEAN_UAV + 1 + LEVELS as usize + level as usize),
            );
        }
        Ok(Self {
            amplitudes,
            uploads,
            _transform: waves,
            displacement,
            slopes,
            spectrum: None,
            pending: None,
            time: None,
            current: 0,
        })
    }

    /// Takes the sea of the next frame, at `time` on its clock, and tells what it will
    /// hold. `slot` is that of the frame, whose last use the GPU has finished.
    pub(super) unsafe fn prepare(
        &mut self,
        slot: usize,
        settings: &OceanSettings,
        depth_m: f32,
        time: f64,
    ) -> Result<SeaState> {
        let stale = (self.spectrum.as_ref())
            .is_none_or(|made| made.settings != *settings || made.depth_m != depth_m);
        if stale {
            let waves = Waves::new(settings, depth_m);
            upload_runs(&self.uploads[slot], [bytes_of(&waves.amplitudes)])?;
            self.spectrum = Some(Spectrum {
                settings: *settings,
                depth_m,
                slope_variance: waves.slope_variance,
            });
        }
        // Seconds since the last sim; without one, or after too many, the foam is made
        // again.
        let since = self.time.map(|last| (time - last).rem_euclid(PERIOD_S));
        self.time = Some(time);
        self.pending = Some(Pending {
            time,
            since: since.filter(|&since| !stale && since <= 1.0),
            upload: stale.then_some(slot),
        });
        let spectrum = self.spectrum.as_ref().expect("made above");
        // What Cox and Munk measured on the sea, less what the textures hold.
        let measured = 0.5 * (0.003 + 0.00512 * settings.wind_speed);
        Ok(SeaState {
            // An odd number of steps is recorded, each of which takes the other slices.
            current: CASCADES as u32 - self.current,
            fine_variance: (measured - spectrum.slope_variance).max(0.001),
        })
    }

    /// Records the passes of what `prepare` took. The heap of `srv` is bound.
    pub(super) unsafe fn record(
        &mut self,
        list: &ID3D12GraphicsCommandList,
        pipes: &OceanPipelines,
        srv: &Descriptors,
    ) {
        let (Some(pending), Some(spectrum)) = (self.pending.take(), self.spectrum.as_ref()) else {
            return;
        };
        let settings = spectrum.settings;
        let depth_m = spectrum.depth_m;
        if let Some(slot) = pending.upload {
            transition(
                list,
                &self.amplitudes,
                D3D12_RESOURCE_STATE_COMMON,
                D3D12_RESOURCE_STATE_COPY_DEST,
            );
            list.CopyResource(&self.amplitudes, &self.uploads[slot]);
            transition(
                list,
                &self.amplitudes,
                D3D12_RESOURCE_STATE_COPY_DEST,
                D3D12_RESOURCE_STATE_COMMON,
            );
        }
        transition(
            list,
            &self.amplitudes,
            D3D12_RESOURCE_STATE_COMMON,
            D3D12_RESOURCE_STATE_NON_PIXEL_SHADER_RESOURCE,
        );
        for texture in [&self.displacement, &self.slopes] {
            transition(list, texture, SAMPLED, D3D12_RESOURCE_STATE_UNORDERED_ACCESS);
        }
        list.SetComputeRootSignature(&pipes.root);
        list.SetComputeRootShaderResourceView(1, self.amplitudes.GetGPUVirtualAddress());
        list.SetComputeRootDescriptorTable(2, srv.gpu(OCEAN_UAV));
        let time = pending.time;
        if pending.since.is_none() {
            for step in (1..=WARM_STEPS).rev() {
                let before = (time - f64::from(step as f32 * WARM_STEP_S)).rem_euclid(PERIOD_S);
                let fade = if step == WARM_STEPS {
                    0.0
                } else {
                    (-WARM_STEP_S / FOAM_FADE_S).exp()
                };
                self.step(list, pipes, srv, (&settings, depth_m), before, fade, false);
            }
        }
        let since = pending.since.map_or(WARM_STEP_S, |since| since as f32);
        let fade = (-since / FOAM_FADE_S).exp();
        self.step(list, pipes, srv, (&settings, depth_m), time, fade, true);
        for texture in [&self.displacement, &self.slopes] {
            transition(list, texture, D3D12_RESOURCE_STATE_UNORDERED_ACCESS, SAMPLED);
        }
        transition(
            list,
            &self.amplitudes,
            D3D12_RESOURCE_STATE_NON_PIXEL_SHADER_RESOURCE,
            D3D12_RESOURCE_STATE_COMMON,
        );
    }

    /// One time of the sea: the spectrum, its transform, what it gives, and the smaller
    /// levels of that if the sea is drawn with it.
    #[allow(clippy::too_many_arguments)]
    unsafe fn step(
        &mut self,
        list: &ID3D12GraphicsCommandList,
        pipes: &OceanPipelines,
        srv: &Descriptors,
        (settings, depth_m): (&OceanSettings, f32),
        time: f64,
        foam_fade: f32,
        drawn: bool,
    ) {
        let previous = self.current;
        self.current = CASCADES as u32 - previous;
        let size = SIZE as u32;
        let cascades = CASCADES as u32;
        let mut constants = Constants {
            patches: [PATCH_M[0], PATCH_M[1], PATCH_M[2], 0.0],
            time: time as f32,
            period: PERIOD_S as f32,
            choppiness: settings.choppiness,
            foam_fade,
            foam_from: 0.35,
            foam_gain: 2.0,
            current: self.current,
            previous,
            level: 0,
        };
        constants.patches[3] = depth_m;
        let set = |list: &ID3D12GraphicsCommandList, constants: &Constants| {
            list.SetComputeRoot32BitConstants(
                0,
                OCEAN_CONSTANTS,
                std::ptr::from_ref(constants).cast(),
                0,
            );
        };
        set(list, &constants);
        let groups = size / 8;
        let pass = |pipeline: &ID3D12PipelineState, x: u32, y: u32, z: u32| {
            list.SetPipelineState(pipeline);
            drew();
            list.Dispatch(x, y, z);
        };
        // The transform and the mips read what the pass before them wrote.
        let settle = |list: &ID3D12GraphicsCommandList| uav_barrier(list);
        list.SetComputeRootDescriptorTable(3, srv.gpu(OCEAN_UAV + 1));
        list.SetComputeRootDescriptorTable(4, srv.gpu(OCEAN_UAV + 1 + LEVELS as usize));
        list.SetComputeRootDescriptorTable(5, srv.gpu(OCEAN_UAV + 2));
        list.SetComputeRootDescriptorTable(6, srv.gpu(OCEAN_UAV + 2 + LEVELS as usize));
        pass(&pipes.spectrum, groups, groups, cascades);
        settle(list);
        pass(&pipes.rows, size, 2 * cascades, 1);
        settle(list);
        pass(&pipes.columns, size, 2 * cascades, 1);
        settle(list);
        pass(&pipes.assemble, groups, groups, cascades);
        settle(list);
        if !drawn {
            return;
        }
        for level in 0..LEVELS - 1 {
            constants.level = level;
            set(list, &constants);
            let at = level as usize;
            list.SetComputeRootDescriptorTable(3, srv.gpu(OCEAN_UAV + 1 + at));
            list.SetComputeRootDescriptorTable(4, srv.gpu(OCEAN_UAV + 1 + LEVELS as usize + at));
            list.SetComputeRootDescriptorTable(5, srv.gpu(OCEAN_UAV + 2 + at));
            list.SetComputeRootDescriptorTable(6, srv.gpu(OCEAN_UAV + 2 + LEVELS as usize + at));
            let groups = (size >> (level + 1)).div_ceil(8);
            pass(&pipes.downsample, groups, groups, cascades);
            settle(list);
        }
    }
}
