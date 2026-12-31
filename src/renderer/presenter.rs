//! What puts the frames of the renderer in a window: its swap chain, and how its display
//! wants them.

use super::{layer::Layer, layout::BUFFER_COUNT, Surface};
use crate::{
    capture::Readback,
    display::{
        supports_tearing, windows_white_nits, HdrLevels, HdrSettings, Output, DEFAULT_WHITE_NITS,
        FALLBACK_WHITE_NITS,
    },
    gpu::*,
};
use windows::{
    core::{Interface, Result},
    Win32::{
        Foundation::HWND,
        Graphics::{
            Direct3D12::*,
            Dxgi::{Common::*, *},
        },
    },
};

/// How a window shows what is drawn for it.
#[derive(Clone, Copy)]
pub(super) struct Display {
    pub(super) hdr: bool,
    pub(super) levels: HdrLevels,
}

impl Display {
    pub(super) fn format(self) -> DXGI_FORMAT {
        if self.hdr {
            SCENE_FORMAT
        } else {
            SDR_FORMAT
        }
    }

    /// The white of the interface in units of 80 nits, or zero in SDR.
    pub(super) fn interface_gain(self) -> f32 {
        if self.hdr {
            self.levels.interface_gain()
        } else {
            0.0
        }
    }
}

/// What is known of the displays of the computer.
pub(super) struct Displays {
    factory: IDXGIFactory4,
    force_sdr: bool,
    /// Whether the white is the one that Windows gives to SDR content.
    pub(super) follow_white: bool,
}

impl Displays {
    pub(super) fn new(factory: IDXGIFactory4, force_sdr: bool) -> Self {
        Self {
            factory,
            force_sdr,
            follow_white: false,
        }
    }

    pub(super) fn factory(&self) -> &IDXGIFactory4 {
        &self.factory
    }

    unsafe fn output(&mut self, hwnd: HWND) -> Result<Output> {
        if self.force_sdr {
            return Ok(Output::SDR);
        }
        if !self.factory.IsCurrent().as_bool() {
            self.factory = CreateDXGIFactory2(DXGI_CREATE_FACTORY_FLAGS(0))?;
        }
        Ok(Output::detect(&self.factory, hwnd))
    }

    /// The white that the HDR output uses until the user sets another.
    unsafe fn white(&self, hwnd: HWND) -> f32 {
        if self.follow_white {
            windows_white_nits(hwnd).unwrap_or(FALLBACK_WHITE_NITS)
        } else {
            DEFAULT_WHITE_NITS
        }
    }
}

pub(super) struct Presenter {
    hwnd: HWND,
    swap: IDXGISwapChain3,
    flags: DXGI_SWAP_CHAIN_FLAG,
    /// Keeps the swap chain on screen for `Surface::UnderInterface`.
    _layer: Option<Layer>,
    rtv: Descriptors,
    back: Vec<ID3D12Resource>,
    pub(super) size: [u32; 2],
    pub(super) output: Output,
    requested: Output,
    white: f32,
}

impl Presenter {
    pub(super) unsafe fn new(
        device: &ID3D12Device,
        queue: &ID3D12CommandQueue,
        displays: &mut Displays,
        hwnd: HWND,
        [width, height]: [u32; 2],
        surface: Surface,
    ) -> Result<Self> {
        let factory = displays.factory();
        // A composed layer takes the flag as well. Without it, presentation waits for the
        // refresh of the screen.
        let flags = if supports_tearing(factory) {
            DXGI_SWAP_CHAIN_FLAG_ALLOW_TEARING
        } else {
            DXGI_SWAP_CHAIN_FLAG(0)
        };
        let desc = DXGI_SWAP_CHAIN_DESC1 {
            Width: width,
            Height: height,
            Format: SDR_FORMAT,
            SampleDesc: SAMPLE,
            BufferUsage: DXGI_USAGE_RENDER_TARGET_OUTPUT,
            BufferCount: BUFFER_COUNT as u32,
            SwapEffect: DXGI_SWAP_EFFECT_FLIP_DISCARD,
            Scaling: DXGI_SCALING_STRETCH,
            AlphaMode: DXGI_ALPHA_MODE_IGNORE,
            Flags: flags.0 as u32,
            ..Default::default()
        };
        let (swap, layer) = match surface {
            Surface::Window => {
                let swap = factory.CreateSwapChainForHwnd(queue, hwnd, &desc, None, None)?;
                factory.MakeWindowAssociation(hwnd, DXGI_MWA_NO_ALT_ENTER)?;
                (swap, None)
            }
            Surface::UnderInterface => {
                let swap = factory.CreateSwapChainForComposition(queue, &desc, None)?;
                let layer = Layer::new(hwnd, &swap)?;
                (swap, Some(layer))
            }
        };
        let mut presenter = Self {
            hwnd,
            swap: swap.cast()?,
            flags,
            _layer: layer,
            rtv: Descriptors::new(device, D3D12_DESCRIPTOR_HEAP_TYPE_RTV, BUFFER_COUNT as u32)?,
            back: Vec::new(),
            size: [0; 2],
            output: Output::SDR,
            requested: Output::SDR,
            white: displays.white(hwnd),
        };
        let requested = displays.output(hwnd)?;
        presenter.configure(device, [width, height], requested)?;
        Ok(presenter)
    }

    /// Looks at the display of the window again.
    pub(super) unsafe fn look(&mut self, displays: &mut Displays) -> Result<Output> {
        self.white = displays.white(self.hwnd);
        displays.output(self.hwnd)
    }

    /// What `look` last said.
    pub(super) fn requested(&self) -> Output {
        self.requested
    }

    /// Makes the back buffers match the window and its display. The GPU must be idle.
    pub(super) unsafe fn configure(
        &mut self,
        device: &ID3D12Device,
        [width, height]: [u32; 2],
        requested: Output,
    ) -> Result<()> {
        self.back.clear(); // Release every GetBuffer reference before ResizeBuffers.
        let configure_swap = |mode: Output| -> Result<()> {
            self.swap.ResizeBuffers(
                BUFFER_COUNT as u32,
                width,
                height,
                mode.format(),
                self.flags,
            )?;
            mode.apply(&self.swap)
        };
        let mut output = requested;
        if let Err(e) = configure_swap(requested) {
            if !requested.hdr {
                return Err(e);
            }
            eprintln!("scRGB presentation unavailable ({e}). Selecting SDR.");
            output = Output::SDR;
            configure_swap(output)?;
        }
        for i in 0..BUFFER_COUNT {
            let buffer: ID3D12Resource = self.swap.GetBuffer(i as u32)?;
            device.CreateRenderTargetView(&buffer, None, self.rtv.cpu(i));
            self.back.push(buffer);
        }
        if self.size == [0; 2] || self.output != output {
            println!(
                "Presentation: {} ({} nits)",
                if output.hdr { "HDR scRGB" } else { "SDR sRGB" },
                output.peak_nits
            );
        }
        (self.size, self.output, self.requested) = ([width, height], output, requested);
        Ok(())
    }

    /// The levels in use with these settings.
    pub(super) fn levels(&self, hdr: HdrSettings) -> HdrLevels {
        hdr.levels(self.white, self.output.peak_nits)
    }

    pub(super) fn display(&self, hdr: HdrSettings) -> Display {
        Display {
            hdr: self.output.hdr,
            levels: self.levels(hdr),
        }
    }

    /// The buffer that the next frame of the window goes to, and the view to draw in it.
    unsafe fn back(&self) -> (&ID3D12Resource, D3D12_CPU_DESCRIPTOR_HANDLE) {
        let i = self.swap.GetCurrentBackBufferIndex() as usize;
        (&self.back[i], self.rtv.cpu(i))
    }

    /// Records the start of the drawing into the next back buffer. Returns the view to draw in.
    pub(super) unsafe fn begin(
        &self,
        list: &ID3D12GraphicsCommandList,
    ) -> D3D12_CPU_DESCRIPTOR_HANDLE {
        let (back, target) = self.back();
        transition(
            list,
            back,
            D3D12_RESOURCE_STATE_PRESENT,
            D3D12_RESOURCE_STATE_RENDER_TARGET,
        );
        target
    }

    /// Leaves that buffer ready to be presented. Copies it out for a capture.
    pub(super) unsafe fn finish(
        &self,
        device: &ID3D12Device,
        list: &ID3D12GraphicsCommandList,
        capture: bool,
    ) -> Result<Option<Readback>> {
        let (back, _) = self.back();
        let mut state = D3D12_RESOURCE_STATE_RENDER_TARGET;
        let mut readback = None;
        if capture {
            let source = D3D12_RESOURCE_STATE_COPY_SOURCE;
            transition(list, back, state, source);
            state = source;
            readback = Some(Readback::record(device, list, back)?);
        }
        transition(list, back, state, D3D12_RESOURCE_STATE_PRESENT);
        Ok(readback)
    }

    pub(super) unsafe fn present(&self) -> Result<()> {
        let flags = if self.flags.contains(DXGI_SWAP_CHAIN_FLAG_ALLOW_TEARING) {
            DXGI_PRESENT_ALLOW_TEARING
        } else {
            DXGI_PRESENT(0)
        };
        self.swap.Present(0, flags).ok()
    }
}
