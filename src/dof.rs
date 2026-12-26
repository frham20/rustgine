//! What the user chooses for the depth of field (no Direct3D; `renderer/dof.rs` draws
//! it).

/// The least and the most distance in metres that the lens can be set to.
pub const MIN_FOCUS_M: f32 = 0.3;
pub const MAX_FOCUS_M: f32 = 5_000.0;
/// The widest band around the focus that can stay sharp, in percent of its distance.
pub const MAX_SHARP_ZONE: f32 = 80.0;
/// The least and the most radius of the blur, in percent of the height of the picture.
pub const MIN_BLUR: f32 = 0.2;
pub const MAX_BLUR: f32 = 4.0;
/// The farthest turn of the aperture, in degrees: past it the fewest blades repeat.
pub const MAX_ROTATION: f32 = 72.0;

/// The shape of the hole of the lens, which every out of focus point takes.
#[derive(Clone, Copy, Default, PartialEq, Eq, Debug)]
pub enum Aperture {
    #[default]
    Round,
    Five,
    Six,
    Seven,
    Eight,
}

impl Aperture {
    pub const ALL: [Self; 5] = [Self::Round, Self::Five, Self::Six, Self::Seven, Self::Eight];

    pub fn label(self) -> &'static str {
        match self {
            Self::Round => "Round",
            Self::Five => "5 blades",
            Self::Six => "6 blades",
            Self::Seven => "7 blades",
            Self::Eight => "8 blades",
        }
    }

    /// How many straight edges the hole has, zero for a disk.
    pub fn blades(self) -> u32 {
        match self {
            Self::Round => 0,
            Self::Five => 5,
            Self::Six => 6,
            Self::Seven => 7,
            Self::Eight => 8,
        }
    }
}

/// How many samples make the disk of each out of focus point.
#[derive(Clone, Copy, Default, PartialEq, Eq, Debug)]
pub enum DofQuality {
    Low,
    #[default]
    Medium,
    High,
}

impl DofQuality {
    pub const ALL: [Self; 3] = [Self::Low, Self::Medium, Self::High];

    pub fn label(self) -> &'static str {
        match self {
            Self::Low => "Low (43 samples)",
            Self::Medium => "Medium (71 samples)",
            Self::High => "High (106 samples)",
        }
    }

    /// The rings of samples around the middle one; ring `i` holds `7 i` of them.
    pub fn rings(self) -> u32 {
        match self {
            Self::Low => 3,
            Self::Medium => 4,
            Self::High => 5,
        }
    }
}

#[derive(Clone, Copy, PartialEq, Debug)]
pub struct DofSettings {
    pub enabled: bool,
    /// The lens focuses on what is in the middle of the view.
    pub autofocus: bool,
    /// Where it focuses otherwise, in metres along the view.
    pub focus_distance: f32,
    /// The band around the focus that stays sharp, in percent of its distance.
    pub sharp_zone: f32,
    /// The radius of the blur of what is infinitely far, and the most of any blur, in
    /// percent of the height of the picture.
    pub blur: f32,
    pub aperture: Aperture,
    /// The turn of the blades, in degrees.
    pub rotation: f32,
    pub quality: DofQuality,
}

impl Default for DofSettings {
    fn default() -> Self {
        Self {
            enabled: false,
            autofocus: true,
            focus_distance: 20.0,
            sharp_zone: 10.0,
            blur: 1.2,
            aperture: Aperture::Six,
            rotation: 0.0,
            quality: DofQuality::Medium,
        }
    }
}

impl DofSettings {
    /// The defaults, unless `RG_DOF` turns the effect on: `auto` or the focus distance
    /// in metres, then the blur in percent if it is given (`12.5,2`).
    pub fn from_env() -> Self {
        std::env::var("RG_DOF")
            .ok()
            .map_or_else(Self::default, |value| Self::asked(&value))
    }

    fn asked(value: &str) -> Self {
        let mut settings = Self::default();
        let mut words = value.split(',').map(str::trim);
        match words.next() {
            Some("auto") => settings.enabled = true,
            Some(word) => {
                if let Ok(metres) = word.parse::<f32>() {
                    settings.enabled = true;
                    settings.autofocus = false;
                    settings.focus_distance = metres.clamp(MIN_FOCUS_M, MAX_FOCUS_M);
                }
            }
            None => {}
        }
        if let Some(blur) = words.next().and_then(|word| word.parse::<f32>().ok()) {
            settings.blur = blur.clamp(MIN_BLUR, MAX_BLUR);
        }
        settings
    }
}
