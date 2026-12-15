use crate::gpu::{SCENE_FORMAT, SDR_FORMAT};
use windows::{
    core::{Error, Interface, Result},
    Win32::{
        Devices::Display::*,
        Foundation::{BOOL, E_FAIL, HWND, WIN32_ERROR},
        Graphics::{
            Direct3D::D3D_FEATURE_LEVEL_11_0,
            Direct3D12::*,
            Dxgi::{Common::*, *},
            Gdi::{GetMonitorInfoW, MonitorFromWindow, MONITORINFOEXW, MONITOR_DEFAULTTONEAREST},
        },
    },
};

pub unsafe fn supports_tearing(factory: &IDXGIFactory4) -> bool {
    let Ok(factory) = factory.cast::<IDXGIFactory5>() else {
        return false;
    };
    let mut supported = BOOL(0);
    factory
        .CheckFeatureSupport(
            DXGI_FEATURE_PRESENT_ALLOW_TEARING,
            std::ptr::from_mut(&mut supported).cast(),
            size_of::<BOOL>() as u32,
        )
        .is_ok()
        && supported.as_bool()
}

pub unsafe fn supports_mesh_shaders(device: &ID3D12Device) -> bool {
    let mut options = D3D12_FEATURE_DATA_D3D12_OPTIONS7::default();
    let mut model = D3D12_FEATURE_DATA_SHADER_MODEL {
        HighestShaderModel: D3D_SHADER_MODEL_6_5,
    };
    device
        .CheckFeatureSupport(
            D3D12_FEATURE_D3D12_OPTIONS7,
            std::ptr::from_mut(&mut options).cast(),
            std::mem::size_of_val(&options) as u32,
        )
        .is_ok()
        && options.MeshShaderTier == D3D12_MESH_SHADER_TIER_1
        && device
            .CheckFeatureSupport(
                D3D12_FEATURE_SHADER_MODEL,
                std::ptr::from_mut(&mut model).cast(),
                std::mem::size_of_val(&model) as u32,
            )
            .is_ok()
        && model.HighestShaderModel.0 >= D3D_SHADER_MODEL_6_5.0
}

unsafe fn device_for(adapter: &IDXGIAdapter1) -> Result<ID3D12Device> {
    let mut device = None;
    D3D12CreateDevice(adapter, D3D_FEATURE_LEVEL_11_0, &mut device)?;
    let device: ID3D12Device = device.unwrap();
    let mut sm = D3D12_FEATURE_DATA_SHADER_MODEL {
        HighestShaderModel: D3D_SHADER_MODEL_6_0,
    };
    device.CheckFeatureSupport(
        D3D12_FEATURE_SHADER_MODEL,
        (&mut sm as *mut D3D12_FEATURE_DATA_SHADER_MODEL).cast(),
        std::mem::size_of_val(&sm) as u32,
    )?;
    if sm.HighestShaderModel.0 < D3D_SHADER_MODEL_6_0.0 {
        return Err(Error::new(E_FAIL, "The renderer requires Shader Model 6.0"));
    }
    let description = adapter.GetDesc1()?.Description;
    let len = description
        .iter()
        .position(|&c| c == 0)
        .unwrap_or(description.len());
    println!("Adapter: {}", String::from_utf16_lossy(&description[..len]));
    Ok(device)
}

pub unsafe fn choose_device(factory: &IDXGIFactory4, warp: bool) -> Result<ID3D12Device> {
    if !warp {
        let preferred = factory.cast::<IDXGIFactory6>().ok();
        for i in 0.. {
            let adapter: Result<IDXGIAdapter1> = match &preferred {
                Some(f) => f.EnumAdapterByGpuPreference(i, DXGI_GPU_PREFERENCE_HIGH_PERFORMANCE),
                None => factory.EnumAdapters1(i),
            };
            let adapter = match adapter {
                Ok(a) => a,
                Err(e) if e.code() == DXGI_ERROR_NOT_FOUND => break,
                Err(e) => return Err(e),
            };
            if adapter.GetDesc1()?.Flags & DXGI_ADAPTER_FLAG_SOFTWARE.0 as u32 == 0 {
                if let Ok(device) = device_for(&adapter) {
                    return Ok(device);
                }
            }
        }
        eprintln!("No suitable hardware adapter. Trying WARP.");
    }
    device_for(&factory.EnumWarpAdapter()?)
}

/// The white of the interface and of the scene, in nits, before the user sets
/// another one: the level that the runtime has always used.
pub const DEFAULT_WHITE_NITS: f32 = 160.0;
/// The white that Windows gives to SDR content when it cannot be read.
pub const FALLBACK_WHITE_NITS: f32 = 203.0;
pub const MIN_WHITE_NITS: f32 = 80.0;
pub const MAX_WHITE_NITS: f32 = 480.0;
pub const MIN_PEAK_NITS: f32 = 200.0;
pub const MAX_PEAK_NITS: f32 = 10_000.0;
/// What a display reports when it does not say its peak.
const UNKNOWN_PEAK_NITS: f32 = 600.0;

/// What the user changed in the calibration of the HDR output. `None` keeps the
/// value of the display, which follows it when the window changes screen.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct HdrSettings {
    pub interface_white: Option<f32>,
    pub scene_white: Option<f32>,
    pub peak: Option<f32>,
}

/// The levels, in nits, that the HDR output uses.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct HdrLevels {
    pub interface_white: f32,
    pub scene_white: f32,
    pub peak: f32,
}

impl HdrSettings {
    /// `white` is the level of the display for both whites, and `peak` the one
    /// that the display reports.
    pub fn levels(self, white: f32, peak: f32) -> HdrLevels {
        HdrLevels {
            interface_white: self.interface_white.unwrap_or(white),
            scene_white: self.scene_white.unwrap_or(white),
            peak: self.peak.unwrap_or(peak),
        }
    }
}

impl HdrLevels {
    /// What scales the interface colours in the scRGB of the swap chain, which
    /// counts 80 nits as 1.
    pub fn interface_gain(self) -> f32 {
        self.interface_white / 80.0
    }
}

/// The white that Windows gives to SDR content on the screen of `hwnd`, the
/// "SDR content brightness" of its HDR settings, in nits.
pub unsafe fn windows_white_nits(hwnd: HWND) -> Option<f32> {
    let mut info = MONITORINFOEXW::default();
    info.monitorInfo.cbSize = size_of::<MONITORINFOEXW>() as u32;
    let monitor = MonitorFromWindow(hwnd, MONITOR_DEFAULTTONEAREST);
    if !GetMonitorInfoW(monitor, std::ptr::from_mut(&mut info).cast()).as_bool() {
        return None;
    }
    let (mut paths, mut modes) = (0u32, 0u32);
    if GetDisplayConfigBufferSizes(QDC_ONLY_ACTIVE_PATHS, &mut paths, &mut modes) != WIN32_ERROR(0)
    {
        return None;
    }
    let mut path_list = vec![DISPLAYCONFIG_PATH_INFO::default(); paths as usize];
    let mut mode_list = vec![DISPLAYCONFIG_MODE_INFO::default(); modes as usize];
    if QueryDisplayConfig(
        QDC_ONLY_ACTIVE_PATHS,
        &mut paths,
        path_list.as_mut_ptr(),
        &mut modes,
        mode_list.as_mut_ptr(),
        None,
    ) != WIN32_ERROR(0)
    {
        return None;
    }
    for path in &path_list[..paths as usize] {
        let mut source = DISPLAYCONFIG_SOURCE_DEVICE_NAME {
            header: DISPLAYCONFIG_DEVICE_INFO_HEADER {
                r#type: DISPLAYCONFIG_DEVICE_INFO_GET_SOURCE_NAME,
                size: size_of::<DISPLAYCONFIG_SOURCE_DEVICE_NAME>() as u32,
                adapterId: path.sourceInfo.adapterId,
                id: path.sourceInfo.id,
            },
            ..Default::default()
        };
        if DisplayConfigGetDeviceInfo(&mut source.header) != 0
            || source.viewGdiDeviceName != info.szDevice
        {
            continue;
        }
        let mut white = DISPLAYCONFIG_SDR_WHITE_LEVEL {
            header: DISPLAYCONFIG_DEVICE_INFO_HEADER {
                r#type: DISPLAYCONFIG_DEVICE_INFO_GET_SDR_WHITE_LEVEL,
                size: size_of::<DISPLAYCONFIG_SDR_WHITE_LEVEL>() as u32,
                adapterId: path.targetInfo.adapterId,
                id: path.targetInfo.id,
            },
            ..Default::default()
        };
        if DisplayConfigGetDeviceInfo(&mut white.header) != 0 || white.SDRWhiteLevel == 0 {
            return None;
        }
        // 1000 stands for 80 nits.
        return Some(white.SDRWhiteLevel as f32 * 80.0 / 1000.0);
    }
    None
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Output {
    pub hdr: bool,
    pub peak_nits: f32,
}

impl Output {
    pub const SDR: Self = Self {
        hdr: false,
        peak_nits: 80.0,
    };

    pub fn format(self) -> DXGI_FORMAT {
        if self.hdr {
            SCENE_FORMAT
        } else {
            SDR_FORMAT
        }
    }

    pub unsafe fn detect(factory: &IDXGIFactory4, hwnd: HWND) -> Self {
        let monitor = MonitorFromWindow(hwnd, MONITOR_DEFAULTTONEAREST);
        for a in 0.. {
            let Ok(adapter) = factory.EnumAdapters1(a) else {
                break;
            };
            for o in 0.. {
                let Ok(output) = adapter.EnumOutputs(o) else {
                    break;
                };
                let Ok(desc) = output
                    .cast::<IDXGIOutput6>()
                    .and_then(|output| output.GetDesc1())
                else {
                    continue;
                };
                if desc.Monitor == monitor {
                    if desc.ColorSpace == DXGI_COLOR_SPACE_RGB_FULL_G2084_NONE_P2020 {
                        let peak = if desc.MaxLuminance.is_finite() && desc.MaxLuminance >= 200.0 {
                            desc.MaxLuminance
                        } else {
                            UNKNOWN_PEAK_NITS
                        };
                        return Self {
                            hdr: true,
                            peak_nits: peak,
                        };
                    }
                    return Self::SDR;
                }
            }
        }
        Self::SDR
    }

    pub unsafe fn apply(self, swap: &IDXGISwapChain3) -> Result<()> {
        let space = if self.hdr {
            DXGI_COLOR_SPACE_RGB_FULL_G10_NONE_P709
        } else {
            DXGI_COLOR_SPACE_RGB_FULL_G22_NONE_P709
        };
        if swap.CheckColorSpaceSupport(space)?
            & DXGI_SWAP_CHAIN_COLOR_SPACE_SUPPORT_FLAG_PRESENT.0 as u32
            == 0
        {
            return Err(Error::new(
                E_FAIL,
                "The swap chain cannot present the requested color space",
            ));
        }
        swap.SetColorSpace1(space)
    }
}
