//! What the user chooses for the depth of field (no Direct3D; `renderer/dof.rs` draws
//! it).

/// The least and the most of the near and of the far distance, in metres.
pub const MIN_DISTANCE_M: f32 = 0.3;
pub const MAX_DISTANCE_M: f32 = 20_000.0;
/// The longest transition from sharp to the full blur, in percent.
pub const MAX_TRANSITION: f32 = 400.0;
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
    /// What is nearer than this along the view is out of focus, in metres.
    pub near_distance: f32,
    /// What is farther than this is out of focus too. All between the two is sharp.
    pub far_distance: f32,
    /// How slowly the blur comes in outside the two distances, in percent: it is full
    /// at the near one divided by one and this share, and at the far one times it.
    pub transition: f32,
    /// The radius of the full blur, in percent of the height of the picture.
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
            near_distance: 5.0,
            far_distance: 100.0,
            transition: 100.0,
            blur: 1.2,
            aperture: Aperture::Six,
            rotation: 0.0,
            quality: DofQuality::Medium,
        }
    }
}

impl DofSettings {
    /// The defaults, unless `RG_DOF` turns the effect on: `on`, or the near and the far
    /// distance in metres, then the transition and the blur in percent if they are
    /// given (`5,100,100,1.2`).
    pub fn from_env() -> Self {
        std::env::var("RG_DOF")
            .ok()
            .map_or_else(Self::default, |value| Self::asked(&value))
    }

    fn asked(value: &str) -> Self {
        let mut settings = Self::default();
        let numbers: Vec<Option<f32>> = value
            .split(',')
            .map(|word| word.trim().parse().ok())
            .collect();
        let number = |at: usize| numbers.get(at).copied().flatten();
        let distance = |metres: f32| metres.clamp(MIN_DISTANCE_M, MAX_DISTANCE_M);
        if value.trim() == "on" {
            settings.enabled = true;
        } else if let (Some(near), Some(far)) = (number(0), number(1)) {
            settings.enabled = true;
            settings.near_distance = distance(near);
            settings.far_distance = distance(far);
        }
        if let Some(transition) = number(2) {
            settings.transition = transition.clamp(0.0, MAX_TRANSITION);
        }
        if let Some(blur) = number(3) {
            settings.blur = blur.clamp(MIN_BLUR, MAX_BLUR);
        }
        settings
    }
}
