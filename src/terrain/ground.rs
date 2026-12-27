//! What the ground of a map is made of: a stack of layers, all with the same properties,
//! each with what it looks like, what grows on it and the rules that place it. A layer
//! higher in the stack covers those under it where its rules say so. Where a layer is
//! painted is in `paint`.

use crate::ecs::id::MaterialId;

/// The most layers that a map has. A layer keeps a slot from 0 up to this, by which
/// the paint and the shaders know it wherever it is in the stack.
pub const LAYERS: usize = 16;

/// The slots of the layers of a new map. The first six are those of the looks of the
/// program, and are what the paint of an older map refers to.
pub const MEADOW_SLOT: u8 = 0;
pub const FOREST_FLOOR_SLOT: u8 = 1;
pub const EARTH_SLOT: u8 = 2;
pub const ROCK_SLOT: u8 = 3;
pub const SCREE_SLOT: u8 = 4;
pub const SNOW_SLOT: u8 = 5;
const HIGH_ROCK_SLOT: u8 = 14;
pub const SHORE_SLOT: u8 = 15;

/// A look that the program draws by itself.
pub struct BuiltIn {
    pub name: &'static str,
    pub key: &'static str,
    /// The size of one repeat of its pictures, in metres.
    pub repeat_m: f32,
}

/// The looks of the program, by their numbers in ground_layers.hlsli.
/// What files and tools call `Look::Color`, as they call the others by their keys.
pub const PLAIN_LOOK: &str = "color";
pub const BUILT_IN: [BuiltIn; 6] = [
    BuiltIn {
        name: "Meadow",
        key: "meadow",
        repeat_m: 2.0,
    },
    BuiltIn {
        name: "Forest floor",
        key: "forest_floor",
        repeat_m: 1.7,
    },
    BuiltIn {
        name: "Earth and gravel",
        key: "earth",
        repeat_m: 1.35,
    },
    BuiltIn {
        name: "Rock",
        key: "rock",
        repeat_m: 3.6,
    },
    BuiltIn {
        name: "Scree and pebbles",
        key: "scree",
        repeat_m: 3.2,
    },
    BuiltIn {
        name: "Snow",
        key: "snow",
        repeat_m: 4.0,
    },
];

/// What a layer looks like.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Look {
    /// One of `BUILT_IN`.
    BuiltIn(usize),
    /// Its plain tint.
    Color,
    /// A material of the library, times the tint.
    Material(MaterialId),
}

impl Look {
    /// The look of the program that the layer of `slot` takes while it has a material
    /// that the library lacks: that of the layer which a new map has at the slot.
    pub fn fallback(slot: u8) -> Self {
        match slot {
            0..=SNOW_SLOT => Self::BuiltIn(usize::from(slot)),
            HIGH_ROCK_SLOT => Self::BuiltIn(usize::from(ROCK_SLOT)),
            SHORE_SLOT => Self::BuiltIn(usize::from(EARTH_SLOT)),
            _ => Self::Color,
        }
    }

    /// The size of one repeat until another is chosen, in metres.
    pub fn repeat_m(self) -> f32 {
        match self {
            Self::BuiltIn(look) => BUILT_IN[look].repeat_m,
            Self::Color | Self::Material(_) => 2.0,
        }
    }
}

/// The least and the most metres that one repeat of a look covers.
pub const REPEAT_RANGE: [f32; 2] = [0.25, 64.0];
/// The colour of a new layer: dry sand.
const NEW_COLOR: [f32; 3] = [0.42, 0.34, 0.21];

/// The part of the values of a rule where a layer lies: all of it between `from` and
/// `to`, none of it `fade` beyond them. A bound at the end of the range of the rule
/// bounds nothing.
#[derive(Clone, Copy, PartialEq, Debug)]
pub struct Band {
    pub from: f32,
    pub to: f32,
    /// Half of the width over which the layer comes and goes at each bound.
    pub fade: f32,
}

/// Something of a place of the ground that a layer is placed by.
pub struct Rule {
    pub key: &'static str,
    pub name: &'static str,
    pub help: &'static str,
    pub range: [f32; 2],
    pub fade_range: [f32; 2],
    pub format: &'static str,
    /// The band that the rule starts with when it is turned on.
    pub start: Band,
}

pub const ALTITUDE: usize = 0;
pub const SLOPE: usize = 1;
pub const MOISTURE: usize = 2;
pub const RELIEF: usize = 3;

/// The rules that every layer has, in the order of `Layer::rules`.
pub const RULES: [Rule; 4] = [
    Rule {
        key: "altitude",
        name: "Altitude",
        help: "The height above the water, in metres. The banks of the rivers are at 0.",
        range: [-50.0, 3000.0],
        fade_range: [0.5, 500.0],
        format: "%.0f m",
        start: Band {
            from: 200.0,
            to: 3000.0,
            fade: 100.0,
        },
    },
    Rule {
        key: "slope",
        name: "Slope",
        help: "The slope of the ground: 0 is flat, 90 a wall.",
        range: [0.0, 90.0],
        fade_range: [0.5, 30.0],
        format: "%.0f deg",
        start: Band {
            from: 30.0,
            to: 90.0,
            fade: 6.0,
        },
    },
    Rule {
        key: "moisture",
        name: "Moisture",
        help: "0 is dry: high, steep, facing the Sun. 1 is moist: low, flat, in the shade.",
        range: [0.0, 1.0],
        fade_range: [0.01, 0.5],
        format: "%.2f",
        start: Band {
            from: 0.7,
            to: 1.0,
            fade: 0.15,
        },
    },
    Rule {
        key: "relief",
        name: "Relief",
        help: "0 is a crest or open ground, up to 0.7 a hollow, above that the foot of a \
               cliff.",
        range: [0.0, 1.0],
        fade_range: [0.01, 0.5],
        format: "%.2f",
        start: Band {
            from: 0.45,
            to: 1.0,
            fade: 0.15,
        },
    },
];

/// Breaks a layer into patches.
#[derive(Clone, Copy, PartialEq, Debug)]
pub struct Patches {
    /// About how far apart the patches are, in metres.
    pub size_m: f32,
    /// 0 leaves the layer whole, 1 leaves only the patches.
    pub strength: f32,
}

pub const PATCH_SIZE_RANGE: [f32; 2] = [2.0, 500.0];

/// One layer of the stack.
#[derive(Clone, PartialEq, Debug)]
pub struct Layer {
    pub slot: u8,
    pub name: String,
    pub look: Look,
    /// The metres that one repeat of the look covers.
    pub repeat_m: f32,
    /// Linear. Multiplies the look.
    pub tint: [f32; 3],
    /// Whether the grass of the biome grows on the layer.
    pub grass: bool,
    /// Whether the automatic forest grows where the layer is painted.
    pub trees: bool,
    /// Whether the rules place the layer. Without it, only the brush does. The layer
    /// at the bottom of the stack is everywhere that no other is.
    pub automatic: bool,
    /// The share of the ground that the layer takes where all its rules hold.
    pub amount: f32,
    /// By `RULES`. Without a band, the rule holds everywhere.
    pub rules: [Option<Band>; RULES.len()],
    pub patches: Patches,
}

impl Layer {
    fn built_in(slot: u8, look: usize) -> Self {
        Self {
            slot,
            name: BUILT_IN[look].name.to_owned(),
            look: Look::BuiltIn(look),
            repeat_m: BUILT_IN[look].repeat_m,
            tint: [1.0; 3],
            grass: false,
            trees: true,
            automatic: true,
            amount: 1.0,
            rules: [None; RULES.len()],
            patches: Patches {
                size_m: 40.0,
                strength: 0.0,
            },
        }
    }

    /// A layer as it is added: only the brush places it.
    pub fn new(slot: u8, name: String) -> Self {
        Self {
            slot,
            name,
            look: Look::Color,
            repeat_m: Look::Color.repeat_m(),
            tint: NEW_COLOR,
            grass: false,
            trees: false,
            automatic: false,
            ..Self::built_in(slot, 0)
        }
    }

    fn band(mut self, rule: usize, from: f32, to: f32, fade: f32) -> Self {
        self.rules[rule] = Some(Band { from, to, fade });
        self
    }

    fn patched(mut self, size_m: f32, strength: f32) -> Self {
        self.patches = Patches { size_m, strength };
        self
    }

    /// Every number within its range.
    pub fn clamped(mut self) -> Self {
        let clamp = |value: f32, [least, most]: [f32; 2]| value.clamp(least, most);
        self.repeat_m = clamp(self.repeat_m, REPEAT_RANGE);
        self.tint = self.tint.map(|value| value.clamp(0.0, 1.0));
        self.amount = self.amount.clamp(0.0, 1.0);
        for (band, rule) in self.rules.iter_mut().zip(&RULES) {
            if let Some(band) = band {
                band.from = clamp(band.from, rule.range);
                band.to = clamp(band.to, rule.range);
                band.fade = clamp(band.fade, rule.fade_range);
            }
        }
        self.patches.size_m = clamp(self.patches.size_m, PATCH_SIZE_RANGE);
        self.patches.strength = self.patches.strength.clamp(0.0, 1.0);
        self
    }
}

#[derive(Clone, PartialEq, Debug)]
pub struct Ground {
    /// From the bottom of the stack to the top, at most `LAYERS`, each with its own
    /// slot, and never none.
    pub layers: Vec<Layer>,
}

impl Default for Ground {
    /// The stack of a new map.
    fn default() -> Self {
        let layer = Layer::built_in;
        let meadow = Layer {
            grass: true,
            ..layer(MEADOW_SLOT, 0)
        };
        let forest_floor = layer(FOREST_FLOOR_SLOT, 1)
            .band(MOISTURE, 0.76, 1.0, 0.14)
            .patched(38.0, 0.8);
        let earth = layer(EARTH_SLOT, 2)
            .band(SLOPE, 34.0, 90.0, 8.0)
            .patched(38.0, 0.5);
        let shore = Layer {
            name: "Shore".to_owned(),
            trees: false,
            ..layer(SHORE_SLOT, 2)
        }
        .band(ALTITUDE, -50.0, 2.4, 2.1);
        let rock = Layer {
            trees: false,
            ..layer(ROCK_SLOT, 3)
        }
        .band(SLOPE, 38.0, 90.0, 6.0)
        .patched(38.0, 0.2);
        let high_rock = Layer {
            name: "High rock".to_owned(),
            trees: false,
            ..layer(HIGH_ROCK_SLOT, 3)
        }
        .band(ALTITUDE, 460.0, 3000.0, 150.0)
        .band(SLOPE, 24.0, 90.0, 7.0)
        .patched(60.0, 0.3);
        let scree = Layer {
            trees: false,
            ..layer(SCREE_SLOT, 4)
        }
        .band(ALTITUDE, 365.0, 3000.0, 145.0)
        .band(SLOPE, 12.0, 42.0, 6.0)
        .band(RELIEF, 0.8, 1.0, 0.15)
        .patched(21.0, 0.5);
        let snow = Layer {
            trees: false,
            ..layer(SNOW_SLOT, 5)
        }
        .band(ALTITUDE, 570.0, 3000.0, 140.0)
        .band(SLOPE, 0.0, 47.0, 10.0)
        .band(RELIEF, 0.42, 1.0, 0.15)
        .patched(90.0, 0.6);
        Self {
            layers: vec![
                meadow,
                forest_floor,
                earth,
                shore,
                rock,
                high_rock,
                scree,
                snow,
            ],
        }
    }
}

impl Ground {
    /// The layer of `slot`, if there is one.
    pub fn layer(&self, slot: u8) -> Option<&Layer> {
        self.layers.iter().find(|layer| layer.slot == slot)
    }

    pub fn layer_mut(&mut self, slot: u8) -> Option<&mut Layer> {
        self.layers.iter_mut().find(|layer| layer.slot == slot)
    }

    /// A slot that no layer has, the lowest, if the stack is not full.
    pub fn free_slot(&self) -> Option<u8> {
        (0..LAYERS as u8).find(|&slot| self.layer(slot).is_none())
    }

    /// The materials that the layers wear.
    pub fn materials(&self) -> impl Iterator<Item = MaterialId> + '_ {
        self.layers.iter().filter_map(|layer| match layer.look {
            Look::Material(id) => Some(id),
            _ => None,
        })
    }

    /// Which layers the automatic forest does not grow on where they are painted, as
    /// bits by their slots. A layer that is not there keeps nothing off.
    pub fn treeless(&self) -> u32 {
        self.layers
            .iter()
            .filter(|layer| !layer.trees)
            .fold(0, |bits, layer| bits | 1 << layer.slot)
    }
}
