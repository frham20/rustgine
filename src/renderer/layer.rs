//! The layer of a window that shows a swap chain under an interface that another
//! renderer draws.

use windows::{
    core::Result,
    Win32::{
        Foundation::HWND,
        Graphics::{DirectComposition::*, Dxgi::IDXGISwapChain1},
    },
};

/// The swap chain is on screen for as long as this lives.
pub struct Layer {
    _device: IDCompositionDevice,
    _target: IDCompositionTarget,
    _visual: IDCompositionVisual,
}

impl Layer {
    /// A window has two targets, one above the other. This takes the lower one: the
    /// interface has to be on the topmost one.
    pub unsafe fn new(hwnd: HWND, swap: &IDXGISwapChain1) -> Result<Self> {
        let device: IDCompositionDevice = DCompositionCreateDevice(None)?;
        let target = device.CreateTargetForHwnd(hwnd, false)?;
        let visual = device.CreateVisual()?;
        visual.SetContent(swap)?;
        target.SetRoot(&visual)?;
        device.Commit()?;
        Ok(Self {
            _device: device,
            _target: target,
            _visual: visual,
        })
    }
}
