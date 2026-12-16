//! The clouds of the sky: two layers, each with its shape and height, the wind
//! that carries them and the way they take the light. `shaders/clouds.hlsli`
//! draws them.

/// What a layer is made of. The order is that of the shader.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Shape {
    /// Cumulus: a flat base and domed, lumpy tops.
    Heaps,
    /// Cumulonimbus: separate towers that spread into an anvil.
    Towers,
    /// Stratus and stratocumulus: a wide and nearly even layer.
    Sheet,
    /// Altocumulus and cirrocumulus: many small puffs.
    Puffs,
    /// Cirrus and cirrostratus: thin filaments drawn out by the wind.
    Streaks,
}

impl Shape {
    pub const ALL: [Self; 5] = [
        Self::Heaps,
        Self::Towers,
        Self::Sheet,
        Self::Puffs,
        Self::Streaks,
    ];
    pub const NAMES: [&'static str; 5] = ["Heaps", "Towers", "Sheet", "Puffs", "Streaks"];
}

#[derive(Clone, Copy, PartialEq)]
pub struct CloudLayer {
    pub enabled: bool,
    pub shape: Shape,
    /// Altitude of the base above sea level, in metres.
    pub base_m: f32,
    pub thickness_m: f32,
    /// Share of the sky that the clouds take, from 0 to 1.5.
    pub cover: f32,
    pub density: f32,
    /// Width of the pattern that repeats, in kilometres. For towers, the
    /// distance between them.
    pub size_km: f32,
    /// How much the finer noise eats into the shapes.
    pub detail: f32,
}

impl CloudLayer {
    pub const MIN_BASE_M: f32 = 200.0;
    pub const MAX_BASE_M: f32 = 12_000.0;
    pub const MIN_THICKNESS_M: f32 = 100.0;
    pub const MAX_THICKNESS_M: f32 = 12_000.0;
    pub const MAX_COVER: f32 = 1.5;
    pub const MIN_DENSITY: f32 = 0.1;
    pub const MAX_DENSITY: f32 = 3.0;
    pub const MIN_SIZE_KM: f32 = 1.0;
    pub const MAX_SIZE_KM: f32 = 60.0;
    pub const MAX_DETAIL: f32 = 2.0;

    #[allow(clippy::too_many_arguments)]
    const fn new(
        shape: Shape,
        base_m: f32,
        thickness_m: f32,
        cover: f32,
        density: f32,
        size_km: f32,
        detail: f32,
    ) -> Self {
        Self {
            enabled: true,
            shape,
            base_m,
            thickness_m,
            cover,
            density,
            size_km,
            detail,
        }
    }

    const fn off(mut self) -> Self {
        self.enabled = false;
        self
    }

    pub fn top_m(&self) -> f32 {
        self.base_m + self.thickness_m
    }
}

const CUMULUS: CloudLayer = CloudLayer::new(Shape::Heaps, 1500.0, 1800.0, 0.65, 1.0, 12.0, 1.0);
const CIRRUS: CloudLayer = CloudLayer::new(Shape::Streaks, 8500.0, 900.0, 0.7, 1.0, 12.0, 1.0);

/// A kind of sky to start from: the two layers that make it.
pub struct Preset {
    pub name: &'static str,
    pub layers: [CloudLayer; 2],
}

/// The first one is the default.
pub const PRESETS: [Preset; 10] = [
    Preset {
        name: "Fair cumulus",
        layers: [CUMULUS, CIRRUS.off()],
    },
    Preset {
        name: "Tall cumulus",
        layers: [
            CloudLayer::new(Shape::Heaps, 1200.0, 3800.0, 0.72, 1.4, 10.0, 1.2),
            CIRRUS.off(),
        ],
    },
    Preset {
        name: "Cumulonimbus",
        layers: [
            CloudLayer::new(Shape::Towers, 1000.0, 10_000.0, 0.7, 1.5, 24.0, 1.0),
            CIRRUS.off(),
        ],
    },
    Preset {
        name: "Stratus",
        layers: [
            CloudLayer::new(Shape::Sheet, 1100.0, 600.0, 1.1, 0.8, 10.0, 0.5),
            CIRRUS.off(),
        ],
    },
    Preset {
        name: "Stratocumulus",
        layers: [
            CloudLayer::new(Shape::Sheet, 1200.0, 700.0, 0.72, 1.0, 7.0, 1.4),
            CIRRUS.off(),
        ],
    },
    Preset {
        name: "Altocumulus",
        layers: [
            CloudLayer::new(Shape::Puffs, 4000.0, 500.0, 0.7, 0.9, 4.0, 1.0),
            CIRRUS.off(),
        ],
    },
    Preset {
        name: "Cirrocumulus",
        layers: [
            CloudLayer::new(Shape::Puffs, 7500.0, 300.0, 0.65, 0.6, 2.0, 1.0),
            CIRRUS.off(),
        ],
    },
    Preset {
        name: "Cirrus",
        layers: [CIRRUS, CIRRUS.off()],
    },
    Preset {
        name: "Cirrostratus",
        layers: [
            CloudLayer::new(Shape::Streaks, 7000.0, 1200.0, 1.05, 0.4, 20.0, 0.3),
            CIRRUS.off(),
        ],
    },
    Preset {
        name: "Mixed sky",
        layers: [CUMULUS, CIRRUS],
    },
];

/// The name that the settings give to layers that no preset has.
pub const CUSTOM: &str = "Custom";

#[derive(Clone, Copy, PartialEq)]
pub struct CloudSettings {
    pub layers: [CloudLayer; 2],
    /// Speed of the drift, in metres per second.
    pub wind_speed: f32,
    /// Where the clouds drift to, in degrees from +x toward +z.
    pub wind_direction: f32,
    /// Picks another sky of the same kind.
    pub seed: u32,
    /// Strength of the bright rim of clouds against the Sun.
    pub silver_lining: f32,
    /// Strength of the light that reaches clouds from the rest of the sky.
    pub ambient: f32,
    /// How much darker the base is than the top, beside what the Sun does.
    pub base_darkening: f32,
    /// How narrowly droplets send the light of the Sun on ahead.
    pub forward_scatter: f32,
}

impl Default for CloudSettings {
    fn default() -> Self {
        Self {
            layers: PRESETS[0].layers,
            wind_speed: DEFAULT_WIND_SPEED,
            wind_direction: 0.0,
            seed: 0,
            silver_lining: 1.0,
            ambient: 1.0,
            base_darkening: 0.0,
            forward_scatter: 0.55,
        }
    }
}

const DEFAULT_WIND_SPEED: f32 = 12.0;

impl CloudSettings {
    pub const MAX_WIND_SPEED: f32 = 80.0;
    pub const MAX_SEED: u32 = 999_999;
    pub const MAX_SILVER_LINING: f32 = 3.0;
    pub const MAX_AMBIENT: f32 = 2.0;
    pub const MAX_FORWARD_SCATTER: f32 = 0.85;

    pub fn preset_name(&self) -> &'static str {
        PRESETS
            .iter()
            .find(|preset| preset.layers == self.layers)
            .map_or(CUSTOM, |preset| preset.name)
    }

    /// The constants of the shader: three vectors for each layer, then three
    /// for the whole sky. `drift_km` is how far the wind has carried the clouds.
    pub fn constants(&self, drift_km: [f64; 2]) -> [[f32; 4]; 9] {
        let mut constants = [[0.0; 4]; 9];
        // Another seed looks at another part of the same endless sky.
        let shift = [0x9e37_79b9_u32, 0x7f4a_7c15].map(|step| {
            f64::from(self.seed.wrapping_mul(step) >> 8) / f64::from(1_u32 << 24) * 64.0
        });
        for (layer, out) in self.layers.iter().zip(constants.as_chunks_mut::<3>().0) {
            let size = f64::from(layer.size_km);
            let offset: [f64; 2] = std::array::from_fn(|i| drift_km[i] + shift[i]);
            let shape = if layer.enabled {
                layer.shape as i32 as f32
            } else {
                -1.0
            };
            let top_km = layer.top_m() / 1000.0;
            out[0] = [layer.base_m / 1000.0, top_km, layer.cover, layer.density];
            // Higher clouds stay above the horizon from farther away.
            out[1] = [
                1.0 / layer.size_km,
                layer.detail,
                (10.0 * top_km).max(64.0),
                shape,
            ];
            out[2] = [
                // The noise repeats every two widths.
                (offset[0] / size).rem_euclid(2.0) as f32,
                (offset[1] / size).rem_euclid(2.0) as f32,
                offset[0] as f32,
                offset[1] as f32,
            ];
        }
        let [wind_x, wind_z] = self.wind();
        constants[6] = [wind_x, wind_z, self.silver_lining, self.ambient];
        // The shade on the ground fades out for what stands within the lowest layer.
        let (below, top) = self
            .layers
            .iter()
            .filter(|layer| layer.enabled)
            .min_by(|a, b| a.base_m.total_cmp(&b.base_m))
            .map_or((0.0, 1.0), |layer| (layer.base_m, layer.top_m()));
        constants[7] = [self.base_darkening, self.forward_scatter, below, top];
        constants[8] = [self.seed as f32, 0.0, 0.0, 0.0];
        constants
    }

    /// The direction of the wind, along x and z.
    fn wind(&self) -> [f32; 2] {
        let (sin, cos) = self.wind_direction.to_radians().sin_cos();
        [cos, sin]
    }
}

/// How far the wind has carried the clouds. It is added up frame by frame, so
/// that a change of the wind does not move the sky at once.
#[derive(Default)]
pub struct Drift {
    last: f64,
    km: [f64; 2],
}

impl Drift {
    /// `clock` is the cloud clock of the animation, which wraps at 2 and runs a
    /// thousandth per second.
    pub fn advance(&mut self, clock: f64, settings: &CloudSettings) -> [f64; 2] {
        let mut step = clock - self.last;
        self.last = clock;
        if step < -1.0 {
            step += 2.0;
        } else if step > 1.0 {
            step -= 2.0;
        }
        // A thousandth of the clock is a second, and as many km as the speed in m/s.
        let distance = step * f64::from(settings.wind_speed);
        let [x, z] = settings.wind();
        self.km[0] += distance * f64::from(x);
        self.km[1] += distance * f64::from(z);
        self.km
    }
}
