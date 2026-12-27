//! What the ground of a map is made of: a stack of layers, all with the same properties,
//! each with what it looks like, what grows on it and the rules that place it. A layer
//! higher in the stack covers those under it where its rules say so. Where a layer is
//! painted is in `paint`.

use super::trees::{PlacedTree, ANY_SPECIES};
use crate::{
    biomes::biome::{Biome, BiomeTree, GrassLook, MAX_TREES},
    ecs::id::MaterialId,
};

/// The most layers that a map has. A layer keeps a slot from 0 up to this, by which
/// the paint and the shaders know it wherever it is in the stack.
pub const LAYERS: usize = 16;

/// The slots of the layers of a new map. The first six are those of the looks of the
/// program.
pub const MEADOW_SLOT: u8 = 0;
pub const FOREST_FLOOR_SLOT: u8 = 1;
pub const EARTH_SLOT: u8 = 2;
pub const ROCK_SLOT: u8 = 3;
pub const SCREE_SLOT: u8 = 4;
pub const SNOW_SLOT: u8 = 5;
const ALPINE_SLOT: u8 = 13;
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

impl Rule {
    /// Where a layer with `band` for this rule comes, from nothing to all of it, then
    /// where it goes: the two edges of each. A bound at an end of the range of the rule
    /// bounds nothing, as no band does.
    pub fn edges(&self, band: Option<Band>) -> [f32; 4] {
        // Far past anything that a rule knows.
        const BELOW: [f32; 2] = [-2e5, -1e5];
        const ABOVE: [f32; 2] = [1e5, 2e5];
        let [least, most] = self.range;
        let [from, to] = match band {
            Some(Band { from, to, fade }) => [
                if from > least {
                    [from - fade, from + fade]
                } else {
                    BELOW
                },
                if to < most {
                    [to - fade, to + fade]
                } else {
                    ABOVE
                },
            ],
            None => [BELOW, ABOVE],
        };
        [from[0], from[1], to[0], to[1]]
    }
}

/// Breaks a layer into patches.
#[derive(Clone, Copy, PartialEq, Debug)]
pub struct Patches {
    /// About how far apart the patches are, in metres.
    pub size_m: f32,
    /// 0 leaves the layer whole, 1 leaves only the patches.
    pub strength: f32,
}

pub const PATCH_SIZE_RANGE: [f32; 2] = [2.0, 500.0];

/// The most biomes that the layers of a map have between them.
pub const MAX_BIOMES: usize = 8;
/// The grass of each biome of a map, by its place.
pub type GrassLooks = [Option<GrassLook>; MAX_BIOMES];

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
    /// The biome of `Ground::biomes` whose grass and trees grow on the layer, if any.
    pub biome: Option<u8>,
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
            biome: None,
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
    /// The copies that the map keeps of the biomes of its layers, each of its own name.
    /// The place of a biome stays while a layer or a tree placed by hand refers to it.
    pub biomes: [Option<Biome>; MAX_BIOMES],
}

impl Default for Ground {
    /// The stack of a new map.
    fn default() -> Self {
        let layer = Layer::built_in;
        let meadow = Layer {
            biome: Some(0),
            ..layer(MEADOW_SLOT, 0)
        };
        // Only the brush places it on a new map: flat ground is moist nearly everywhere, and
        // the patches that its rules would make there stand out on the meadow.
        let forest_floor = Layer {
            automatic: false,
            ..layer(FOREST_FLOOR_SLOT, 1)
        }
        .band(MOISTURE, 0.76, 1.0, 0.14)
        .patched(38.0, 0.8);
        // Above the line where the forest of the meadow ends.
        let alpine = Layer {
            name: "Alpine meadow".to_owned(),
            biome: Some(1),
            ..layer(ALPINE_SLOT, 0)
        }
        .band(ALTITUDE, 500.0, 3000.0, 110.0);
        let earth = layer(EARTH_SLOT, 2)
            .band(SLOPE, 34.0, 90.0, 8.0)
            .patched(38.0, 0.5);
        let shore = Layer {
            name: "Shore".to_owned(),
            ..layer(SHORE_SLOT, 2)
        }
        .band(ALTITUDE, -50.0, 2.4, 2.1);
        let rock = layer(ROCK_SLOT, 3)
            .band(SLOPE, 38.0, 90.0, 6.0)
            .patched(38.0, 0.2);
        let high_rock = Layer {
            name: "High rock".to_owned(),
            ..layer(HIGH_ROCK_SLOT, 3)
        }
        .band(ALTITUDE, 460.0, 3000.0, 150.0)
        .band(SLOPE, 24.0, 90.0, 7.0)
        .patched(60.0, 0.3);
        let scree = layer(SCREE_SLOT, 4)
            .band(ALTITUDE, 365.0, 3000.0, 145.0)
            .band(SLOPE, 12.0, 42.0, 6.0)
            .band(RELIEF, 0.8, 1.0, 0.15)
            .patched(21.0, 0.5);
        let snow = layer(SNOW_SLOT, 5)
            .band(ALTITUDE, 570.0, 3000.0, 140.0)
            .band(SLOPE, 0.0, 47.0, 10.0)
            .band(RELIEF, 0.42, 1.0, 0.15)
            .patched(90.0, 0.6);
        Self {
            layers: vec![
                meadow,
                forest_floor,
                alpine,
                earth,
                shore,
                rock,
                high_rock,
                scree,
                snow,
            ],
            biomes: std::array::from_fn(|slot| {
                let name = *["Meadow", "Alpine"].get(slot)?;
                Some(Biome {
                    name: name.to_owned(),
                    ..Biome::default()
                })
            }),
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

    /// The biome of a layer, if it has one.
    pub fn biome_of(&self, layer: &Layer) -> Option<&Biome> {
        self.biomes.get(usize::from(layer.biome?))?.as_ref()
    }

    /// Every tree of the biomes, in the order of the forest, by the number that a tree
    /// placed by hand says which it is: `MAX_TREES` for each place of a biome, then
    /// its place in that biome.
    pub fn species(&self) -> impl Iterator<Item = (u8, &BiomeTree)> {
        (self.biomes.iter().enumerate()).flat_map(|(slot, biome)| {
            let trees = biome.as_ref().map_or(&[][..], |biome| &biome.trees);
            (trees.iter().enumerate())
                .map(move |(tree, kind)| ((slot * MAX_TREES + tree) as u8, kind))
        })
    }

    /// The trees of `species`, without their numbers.
    pub fn trees(&self) -> impl Iterator<Item = &BiomeTree> {
        self.species().map(|(_, tree)| tree)
    }

    /// The tree of a number of `species`, and its place in that order.
    pub fn tree(&self, species: u8) -> Option<(usize, &BiomeTree)> {
        self.species()
            .enumerate()
            .find(|(_, (id, _))| *id == species)
            .map(|(at, (_, tree))| (at, tree))
    }

    pub fn has_trees(&self) -> bool {
        self.trees().next().is_some()
    }

    /// Whether a biome has a tree of the tree editor, whose forest the ground takes
    /// the colour of from afar.
    pub fn has_conifer(&self) -> bool {
        self.biomes.iter().flatten().any(Biome::has_conifer)
    }

    /// The bits of the slots of the layers that grass grows on.
    pub fn grassy(&self) -> u32 {
        self.layers
            .iter()
            .filter(|layer| {
                let biome = self.biome_of(layer);
                biome.is_some_and(|biome| biome.grass.density_percent > 0)
            })
            .fold(0, |bits, layer| bits | 1 << layer.slot)
    }

    /// What the grass of each biome that a layer has looks like, by its place.
    pub fn grass_looks(&self) -> GrassLooks {
        std::array::from_fn(|slot| {
            let used = (self.layers.iter()).any(|layer| layer.biome == Some(slot as u8));
            let biome = self.biomes[slot].as_ref().filter(|_| used)?;
            Some(biome.grass)
        })
    }

    /// Frees the places of the biomes that neither a layer nor a tree of `placed` has.
    pub fn drop_unused_biomes(&mut self, placed: &[PlacedTree]) {
        for (slot, biome) in self.biomes.iter_mut().enumerate() {
            let used = (self.layers.iter()).any(|layer| layer.biome == Some(slot as u8))
                || placed.iter().any(|tree| {
                    tree.species != ANY_SPECIES && usize::from(tree.species) / MAX_TREES == slot
                });
            if !used {
                *biome = None;
            }
        }
    }

    /// Keeps `biome` on the map, over its copy of that name if it has one, and returns
    /// its place; `None` when there is no place left.
    pub fn keep_biome(&mut self, biome: Biome) -> Option<u8> {
        let named = |kept: &Option<Biome>| {
            kept.as_ref()
                .is_some_and(|kept| kept.name.eq_ignore_ascii_case(&biome.name))
        };
        let slot = (self.biomes.iter().position(named))
            .or_else(|| self.biomes.iter().position(Option::is_none))?;
        self.biomes[slot] = Some(biome);
        Some(slot as u8)
    }

    /// Gives the layer of `slot` a biome, which the map keeps a copy of, or takes its
    /// biome away. `placed` are the trees placed by hand, whose biomes stay.
    pub fn set_biome(
        &mut self,
        slot: u8,
        biome: Option<Biome>,
        placed: &[PlacedTree],
    ) -> Result<(), String> {
        let mut new = self.clone();
        if let Some(layer) = new.layer_mut(slot) {
            layer.biome = None;
        }
        new.drop_unused_biomes(placed);
        if let Some(biome) = biome {
            let kept = new.keep_biome(biome).ok_or_else(|| {
                format!("The layers of a map have at most {MAX_BIOMES} biomes between them.")
            })?;
            if let Some(layer) = new.layer_mut(slot) {
                layer.biome = Some(kept);
            }
        }
        *self = new;
        Ok(())
    }

    /// Whether the forest of `other` is sown as that of this ground: the layers lie
    /// alike and their biomes sow alike. What the layers look like changes nothing.
    pub fn sows_like(&self, other: &Self) -> bool {
        if !self.has_trees() && !other.has_trees() {
            return true;
        }
        let lies = |layer: &Layer| {
            (
                layer.slot,
                layer.automatic,
                layer.amount,
                layer.rules,
                layer.patches,
                layer.biome,
            )
        };
        self.layers.len() == other.layers.len()
            && (self.layers.iter().zip(&other.layers)).all(|(a, b)| lies(a) == lies(b))
            && (self.biomes.iter().zip(&other.biomes)).all(|pair| match pair {
                (Some(a), Some(b)) => a.sows_like(b),
                (None, None) => true,
                _ => false,
            })
    }
}
