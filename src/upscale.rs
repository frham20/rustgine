//! What the user chooses for the upscaling, and the numbers that follow from it
//! (no Direct3D; `renderer/upscaler.rs` draws it).

/// The most that FSR sharpens.
pub const MAX_SHARPNESS: f32 = 1.0;

/// How much smaller than the picture the scene is drawn.
#[derive(Clone, Copy, Default, PartialEq, Eq, Debug)]
pub enum UpscaleMode {
    /// The scene is drawn at the size of the picture, without FSR.
    #[default]
    Off,
    /// The same size, with FSR for the anti-aliasing alone.
    NativeAa,
    Quality,
    Balanced,
    Performance,
    UltraPerformance,
}

impl UpscaleMode {
    pub const ALL: [Self; 6] = [
        Self::Off,
        Self::NativeAa,
        Self::Quality,
        Self::Balanced,
        Self::Performance,
        Self::UltraPerformance,
    ];

    pub fn label(self) -> &'static str {
        match self {
            Self::Off => "Off",
            Self::NativeAa => "Native AA (1x)",
            Self::Quality => "Quality (1.5x)",
            Self::Balanced => "Balanced (1.7x)",
            Self::Performance => "Performance (2x)",
            Self::UltraPerformance => "Ultra performance (3x)",
        }
    }

    /// The name that `RG_UPSCALE` takes.
    pub fn name(self) -> &'static str {
        match self {
            Self::Off => "off",
            Self::NativeAa => "native",
            Self::Quality => "quality",
            Self::Balanced => "balanced",
            Self::Performance => "performance",
            Self::UltraPerformance => "ultra",
        }
    }

    pub fn named(name: &str) -> Option<Self> {
        Self::ALL.into_iter().find(|mode| mode.name() == name)
    }

    /// The size of the picture over that of the scene, along each side.
    pub fn ratio(self) -> f32 {
        match self {
            Self::Off | Self::NativeAa => 1.0,
            Self::Quality => 1.5,
            Self::Balanced => 1.7,
            Self::Performance => 2.0,
            Self::UltraPerformance => 3.0,
        }
    }

    /// The size at which the scene of a picture of `output` pixels is drawn.
    pub fn render_size(self, output: [u32; 2]) -> [u32; 2] {
        output.map(|side| ((side as f32 / self.ratio()) as u32).max(1))
    }
}

#[derive(Clone, Copy, PartialEq)]
pub struct UpscaleSettings {
    pub mode: UpscaleMode,
    /// How much FSR sharpens the picture, from 0 (not at all) to `MAX_SHARPNESS`.
    pub sharpness: f32,
}

impl Default for UpscaleSettings {
    fn default() -> Self {
        Self {
            mode: UpscaleMode::Off,
            sharpness: 0.5,
        }
    }
}

impl UpscaleSettings {
    /// What `RG_UPSCALE` and `RG_SHARPNESS` ask for, over the defaults.
    pub fn from_env() -> Self {
        let mut settings = Self::default();
        if let Some(mode) = std::env::var("RG_UPSCALE")
            .ok()
            .and_then(|name| UpscaleMode::named(&name))
        {
            settings.mode = mode;
        }
        if let Some(sharpness) = std::env::var("RG_SHARPNESS")
            .ok()
            .and_then(|value| value.parse::<f32>().ok())
        {
            settings.sharpness = sharpness.clamp(0.0, MAX_SHARPNESS);
        }
        settings
    }
}

/// The offset of frame `index` from the middle of its pixel, in pixels of the scene, as
/// FSR asks for it: a Halton sequence of bases 2 and 3, long enough to cover a pixel of
/// the picture.
pub fn jitter(index: u64, render_width: u32, output_width: u32) -> [f32; 2] {
    let ratio = output_width as f32 / render_width.max(1) as f32;
    let phases = (8.0 * ratio * ratio).ceil() as u64;
    let at = (index % phases.max(1)) as u32 + 1;
    [halton(at, 2) - 0.5, halton(at, 3) - 0.5]
}

fn halton(mut index: u32, base: u32) -> f32 {
    let (mut fraction, mut sum) = (1.0f32, 0.0f32);
    while index > 0 {
        fraction /= base as f32;
        sum += fraction * (index % base) as f32;
        index /= base;
    }
    sum
}

/// How the textures of the scene are sampled when it is drawn at `render` pixels for a
/// picture of `output` pixels: the scale of their derivatives, then the bias of their
/// mip level, as FSR recommends.
pub fn texture_detail(render: [u32; 2], output: [u32; 2]) -> [f32; 2] {
    let bias = (render[0] as f32 / output[0].max(1) as f32).log2() - 1.0;
    [bias.exp2(), bias]
}
