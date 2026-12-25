//! What the ground of a map is made of: its layers, each with what it looks like, and the
//! rules that place those that the ground places by itself. Where a layer is painted is
//! in `paint`.

use crate::ecs::id::MaterialId;

/// The layers that the ground places by itself, by their place among all layers. As
/// `LAYER_...` in ground.hlsli.
pub const MEADOW: usize = 0;
pub const FOREST_FLOOR: usize = 1;
pub const EARTH: usize = 2;
pub const ROCK: usize = 3;
pub const SCREE: usize = 4;
pub const SNOW: usize = 5;
pub const AUTOMATIC_LAYERS: usize = 6;
/// The layers that only the brush places.
pub const PAINT_LAYERS: usize = 10;
pub const LAYERS: usize = AUTOMATIC_LAYERS + PAINT_LAYERS;

/// What an automatic layer is called, in the interface and in a file, and the size in
/// metres of one repeat of its material until another is chosen.
pub struct Automatic {
    pub name: &'static str,
    pub key: &'static str,
    repeat_m: f32,
}

pub const AUTOMATIC: [Automatic; AUTOMATIC_LAYERS] = [
    Automatic {
        name: "Meadow",
        key: "meadow",
        repeat_m: 2.0,
    },
    Automatic {
        name: "Forest floor",
        key: "forest_floor",
        repeat_m: 1.7,
    },
    Automatic {
        name: "Earth and gravel",
        key: "earth",
        repeat_m: 1.35,
    },
    Automatic {
        name: "Rock",
        key: "rock",
        repeat_m: 3.6,
    },
    Automatic {
        name: "Scree and pebbles",
        key: "scree",
        repeat_m: 3.2,
    },
    Automatic {
        name: "Snow",
        key: "snow",
        repeat_m: 4.0,
    },
];

/// The least and the most metres that one repeat of a material covers.
pub const REPEAT_RANGE: [f32; 2] = [0.25, 64.0];
/// The colour of a new paint layer: dry sand.
const PAINT_COLOR: [f32; 3] = [0.42, 0.34, 0.21];

/// What one layer looks like and what grows on it.
#[derive(Clone, Copy, PartialEq, Debug)]
pub struct Layer {
    /// Without one, an automatic layer keeps the look that the program gives it, and
    /// a paint layer is its plain `tint`.
    pub material: Option<MaterialId>,
    /// The metres that one repeat of the material covers.
    pub repeat_m: f32,
    /// Linear. Multiplies the material.
    pub tint: [f32; 3],
    /// Whether the grass of the biome grows where the layer is painted; for the
    /// meadow, also where the ground places it.
    pub grass: bool,
    /// Whether the automatic forest grows where the layer is painted.
    pub trees: bool,
}

impl Layer {
    /// The layer at `index` as a new map has it.
    pub fn automatic(index: usize) -> Self {
        Self {
            material: None,
            repeat_m: AUTOMATIC[index].repeat_m,
            tint: [1.0; 3],
            grass: index == MEADOW,
            trees: matches!(index, MEADOW | FOREST_FLOOR),
        }
    }

    fn paint() -> Self {
        Self {
            material: None,
            repeat_m: 2.0,
            tint: PAINT_COLOR,
            grass: false,
            trees: false,
        }
    }

    pub fn clamped(mut self) -> Self {
        let [least, most] = REPEAT_RANGE;
        self.repeat_m = self.repeat_m.clamp(least, most);
        self.tint = self.tint.map(|value| value.clamp(0.0, 1.0));
        self
    }
}

#[derive(Clone, PartialEq, Debug)]
pub struct PaintLayer {
    pub name: String,
    pub look: Layer,
}

impl PaintLayer {
    pub fn new(name: String) -> Self {
        Self {
            name,
            look: Layer::paint(),
        }
    }
}

/// A number that places an automatic layer.
pub struct Rule {
    pub key: &'static str,
    pub name: &'static str,
    pub help: &'static str,
    /// The layer whose properties show it.
    pub layer: usize,
    pub range: [f32; 2],
    pub default: f32,
    pub format: &'static str,
}

const MEADOW_AMOUNT: usize = 0;
const FOREST_AMOUNT: usize = 1;
const FOREST_MOISTURE: usize = 2;
const EARTH_SLOPE: usize = 3;
const SHORE_WIDTH: usize = 4;
const CLIFF_SLOPE: usize = 5;
const SCREE_ALTITUDE: usize = 6;
const SCREE_SLOPE: usize = 7;
const SNOW_ALTITUDE: usize = 8;
const SNOW_SLOPE: usize = 9;

/// Their defaults are the numbers of terrain_materials.hlsli, so that the ground of a
/// map that changes none of them is placed as those numbers say.
pub const RULES: [Rule; 10] = [
    Rule {
        key: "meadow_amount",
        name: "Amount",
        help: "Below 1, bare earth takes part of the meadow; above 1, the meadow takes \
               part of the forest floor and of the earth.",
        layer: MEADOW,
        range: [0.0, 2.0],
        default: 1.0,
        format: "%.2f",
    },
    Rule {
        key: "forest_amount",
        name: "Amount",
        help: "How much of the moist ground turns to forest floor rather than meadow.",
        layer: FOREST_FLOOR,
        range: [0.0, 3.0],
        default: 1.0,
        format: "%.2f",
    },
    Rule {
        key: "forest_moisture",
        name: "Moisture",
        help: "How moist the ground has to be.",
        layer: FOREST_FLOOR,
        range: [0.0, 1.0],
        default: 0.62,
        format: "%.2f",
    },
    Rule {
        key: "earth_slope_deg",
        name: "Start slope",
        help: "The slope from which earth and gravel show through.",
        layer: EARTH,
        range: [10.0, 70.0],
        default: 30.0,
        format: "%.0f deg",
    },
    Rule {
        key: "shore_width_m",
        name: "Shore height",
        help: "How high above the water the sand and pebbles of its banks go.",
        layer: EARTH,
        range: [0.5, 30.0],
        default: 4.5,
        format: "%.1f m",
    },
    Rule {
        key: "cliff_slope_deg",
        name: "Cliff slope",
        help: "The slope from which the ground is bare rock.",
        layer: ROCK,
        range: [10.0, 70.0],
        default: 35.0,
        format: "%.0f deg",
    },
    Rule {
        key: "scree_altitude_m",
        name: "Altitude",
        help: "The height above the water from which loose stones gather under the cliffs.",
        layer: SCREE,
        range: [0.0, 3000.0],
        default: 220.0,
        format: "%.0f m",
    },
    Rule {
        key: "scree_slope_deg",
        name: "Steepest slope",
        help: "Steeper than this, loose stones do not stay.",
        layer: SCREE,
        range: [20.0, 70.0],
        default: 47.0,
        format: "%.0f deg",
    },
    Rule {
        key: "snow_altitude_m",
        name: "Altitude",
        help: "The height above the water from which snow lingers.",
        layer: SNOW,
        range: [0.0, 3000.0],
        default: 430.0,
        format: "%.0f m",
    },
    Rule {
        key: "snow_slope_deg",
        name: "Steepest slope",
        help: "Steeper than this, snow does not stay.",
        layer: SNOW,
        range: [20.0, 70.0],
        default: 46.0,
        format: "%.0f deg",
    },
];

/// The value of each of the `RULES`.
#[derive(Clone, Copy, PartialEq, Debug)]
pub struct Rules(pub [f32; RULES.len()]);

impl Default for Rules {
    fn default() -> Self {
        Self(std::array::from_fn(|rule| RULES[rule].default))
    }
}

impl Rules {
    pub fn clamped(mut self) -> Self {
        for (value, rule) in self.0.iter_mut().zip(&RULES) {
            *value = value.clamp(rule.range[0], rule.range[1]);
        }
        self
    }

    /// `groundRules` of lighting.hlsli. A rule left as it is gives exactly the number
    /// that changes nothing: 1 for a scale, 0 for a shift.
    pub fn constants(&self) -> [[f32; 4]; 3] {
        let sine = |degrees: f32| degrees.to_radians().sin();
        // Slopes are multiplied, so that a threshold that was at the default slope is
        // at the chosen one.
        let scale = |rule: usize| sine(RULES[rule].default) / sine(self.0[rule]);
        let shift = |rule: usize| self.0[rule] - RULES[rule].default;
        let sine_shift = |rule: usize| sine(self.0[rule]) - sine(RULES[rule].default);
        [
            [
                self.0[MEADOW_AMOUNT],
                self.0[FOREST_AMOUNT],
                shift(FOREST_MOISTURE),
                scale(EARTH_SLOPE),
            ],
            [
                self.0[SHORE_WIDTH],
                scale(CLIFF_SLOPE),
                shift(SCREE_ALTITUDE),
                sine_shift(SCREE_SLOPE),
            ],
            [shift(SNOW_ALTITUDE), sine_shift(SNOW_SLOPE), 0.0, 0.0],
        ]
    }
}

#[derive(Clone, PartialEq, Debug)]
pub struct Ground {
    pub automatic: [Layer; AUTOMATIC_LAYERS],
    /// By slot: the paint refers to a layer by it, so one that is removed leaves its
    /// place empty.
    pub painted: [Option<PaintLayer>; PAINT_LAYERS],
    pub rules: Rules,
}

impl Default for Ground {
    fn default() -> Self {
        Self {
            automatic: std::array::from_fn(Layer::automatic),
            painted: Default::default(),
            rules: Rules::default(),
        }
    }
}

impl Ground {
    /// The layer at `index` among all of them, if there is one there.
    pub fn layer(&self, index: usize) -> Option<&Layer> {
        match index.checked_sub(AUTOMATIC_LAYERS) {
            None => Some(&self.automatic[index]),
            Some(slot) => Some(&self.painted.get(slot)?.as_ref()?.look),
        }
    }

    pub fn layer_mut(&mut self, index: usize) -> Option<&mut Layer> {
        match index.checked_sub(AUTOMATIC_LAYERS) {
            None => Some(&mut self.automatic[index]),
            Some(slot) => Some(&mut self.painted.get_mut(slot)?.as_mut()?.look),
        }
    }

    pub fn name(&self, index: usize) -> Option<&str> {
        match index.checked_sub(AUTOMATIC_LAYERS) {
            None => Some(AUTOMATIC[index].name),
            Some(slot) => Some(&self.painted.get(slot)?.as_ref()?.name),
        }
    }

    /// The materials that the layers wear.
    pub fn materials(&self) -> impl Iterator<Item = MaterialId> + '_ {
        (0..LAYERS).filter_map(|index| self.layer(index)?.material)
    }

    /// Which layers the automatic forest does not grow on where they are painted, as
    /// bits by their places. A layer that is not there keeps nothing off.
    pub fn treeless(&self) -> u32 {
        (0..LAYERS)
            .filter(|&index| self.layer(index).is_some_and(|layer| !layer.trees))
            .fold(0, |bits, index| bits | 1 << index)
    }
}
