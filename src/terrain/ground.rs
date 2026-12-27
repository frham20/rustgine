//! What the ground of a map is made of: a stack of layers, all with the same properties,
//! each with what it looks like, the biome that grows on it and the rules that place it.
//! A layer higher in the stack covers those under it where its rules say so. Where a
//! layer is painted is in `paint`, and what grows at a place in `cover`.
//!
//! The biomes of a map are those of its layers: each layer names one of `Ground::biomes`,
//! or none, and nothing grows on it then.

use super::trees::{PlacedTree, ANY_SPECIES};
use crate::{
    biomes::biome::{clean_name, Biome, BiomeTree, TreeKind, MAX_TREES},
    ecs::id::{MaterialId, ModelId},
};

/// The most layers that a map has. A layer keeps a slot from 0 up to this, by which
/// the paint and the shaders know it wherever it is in the stack.
pub const LAYERS: usize = 16;
/// The most biomes that a map holds: one for each layer.
pub const MAX_BIOMES: usize = LAYERS;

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

/// Where a layer comes and where it goes, for one of the `RULES`: none of it below the
/// first number, all of it from the second to the third, none of it past the fourth. A
/// bound at the end of the range of the rule bounds nothing.
pub fn edges(band: Option<Band>, rule: &Rule) -> [f32; 4] {
    // Far past anything that a rule knows.
    const BELOW: [f32; 2] = [-2e5, -1e5];
    const ABOVE: [f32; 2] = [1e5, 2e5];
    let [least, most] = rule.range;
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
    /// The biome of `Ground::biomes` whose grass and trees grow on the layer, by its
    /// name. None: nothing grows.
    pub biome: Option<String>,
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
    /// The biomes that the layers name, at most `MAX_BIOMES`, each with its own name.
    /// A tree placed by hand refers to them by their places (`species_at`), so a biome
    /// only leaves from the end.
    pub biomes: Vec<Biome>,
}

/// What a tree placed by hand is known by: the place of its biome in `Ground::biomes`
/// and that of the tree in it. The trees of the first biome are their own places, as
/// those of the only biome that older maps had.
pub fn species_at(biome: usize, tree: usize) -> u8 {
    u8::try_from(biome * MAX_TREES + tree).unwrap_or(u8::MAX)
}

/// The trees of the biomes of a map, each once however many biomes have it.
pub struct Kinds<'a> {
    pub trees: Vec<&'a BiomeTree>,
    /// Of each tree of each biome, its place in `trees`.
    of: Vec<[usize; MAX_TREES]>,
}

impl Kinds<'_> {
    pub fn of(&self, biome: usize, tree: usize) -> usize {
        self.of[biome][tree]
    }
}

/// Whether two trees of biomes are drawn as one: the same conifer at the same distances,
/// or the same model.
fn same_kind(a: &BiomeTree, b: &BiomeTree) -> bool {
    match (&a.kind, &b.kind) {
        (
            TreeKind::Conifer {
                params: one, lod, ..
            },
            TreeKind::Conifer {
                params: other,
                lod: far,
                ..
            },
        ) => one == other && lod == far && a.is_missing() == b.is_missing(),
        (TreeKind::Model { id, .. }, TreeKind::Model { id: other, .. }) => id == other,
        _ => false,
    }
}

impl Default for Ground {
    /// The stack of a new map.
    fn default() -> Self {
        let layer = Layer::built_in;
        let biome = Biome::default();
        let meadow = Layer {
            biome: Some(biome.name.clone()),
            ..layer(MEADOW_SLOT, 0)
        };
        let forest_floor = layer(FOREST_FLOOR_SLOT, 1)
            .band(MOISTURE, 0.76, 1.0, 0.14)
            .patched(38.0, 0.8);
        let earth = layer(EARTH_SLOT, 2)
            .band(SLOPE, 27.0, 90.0, 9.0)
            .patched(38.0, 0.85);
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
            .band(ALTITUDE, 610.0, 3000.0, 130.0)
            .band(SLOPE, 0.0, 45.0, 10.0)
            .band(RELIEF, 0.54, 1.0, 0.12)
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
            biomes: vec![biome],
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

    /// The place in `biomes` of the biome of this name.
    pub fn biome_named(&self, name: &str) -> Option<usize> {
        self.biomes.iter().position(|biome| biome.name == name)
    }

    /// The place in `biomes` of the biome that grows on `layer`.
    pub fn biome_of(&self, layer: &Layer) -> Option<usize> {
        self.biome_named(layer.biome.as_deref()?)
    }

    /// The biome that grows on the layer of `slot`, with its place.
    pub fn biome_on(&self, slot: u8) -> Option<(usize, &Biome)> {
        let index = self.biome_of(self.layer(slot)?)?;
        Some((index, &self.biomes[index]))
    }

    /// The biomes that some layer names, with their places: those that grow by
    /// themselves. The others only have the trees placed by hand.
    pub fn grown(&self) -> impl Iterator<Item = (usize, &Biome)> {
        self.biomes.iter().enumerate().filter(|(_, biome)| {
            self.layers
                .iter()
                .any(|layer| layer.biome.as_deref() == Some(&biome.name))
        })
    }

    /// Takes `biome` in for the map, in place of the one of its name. Fails when the map
    /// has all the biomes that it can hold, of which `planted` keeps some.
    pub fn take_biome(&mut self, biome: Biome, planted: &[PlacedTree]) -> Result<(), String> {
        if let Some(at) = self.biome_named(&biome.name) {
            self.biomes[at] = biome;
            return Ok(());
        }
        if self.biomes.len() >= MAX_BIOMES {
            self.trim(planted);
        }
        if self.biomes.len() >= MAX_BIOMES {
            return Err(format!("A map has at most {MAX_BIOMES} biomes."));
        }
        self.biomes.push(biome);
        Ok(())
    }

    /// Takes `biome` in for the map, in place of the one of its name, and gives it to the
    /// layer of `slot`.
    pub fn grow(&mut self, slot: u8, biome: Biome, planted: &[PlacedTree]) -> Result<(), String> {
        let name = biome.name.clone();
        self.take_biome(biome, planted)?;
        if let Some(layer) = self.layer_mut(slot) {
            layer.biome = Some(name);
        }
        Ok(())
    }

    /// Lets go of the last biomes while no layer names them and no tree of `planted` is
    /// theirs.
    pub fn trim(&mut self, planted: &[PlacedTree]) {
        let held = planted
            .iter()
            .filter(|tree| tree.species != ANY_SPECIES)
            .map(|tree| usize::from(tree.species) / MAX_TREES + 1)
            .max()
            .unwrap_or(0);
        while self.biomes.len() > held {
            let last = &self.biomes[self.biomes.len() - 1].name;
            if self
                .layers
                .iter()
                .any(|layer| layer.biome.as_ref() == Some(last))
            {
                break;
            }
            self.biomes.pop();
        }
    }

    /// The tree that a placed tree of this species is, with the places of its biome and
    /// of it in the biome.
    pub fn tree(&self, species: u8) -> Option<(usize, usize, &BiomeTree)> {
        let (biome, tree) = (
            usize::from(species) / MAX_TREES,
            usize::from(species) % MAX_TREES,
        );
        let kind = self.biomes.get(biome)?.trees.get(tree)?;
        Some((biome, tree, kind))
    }

    /// A biome without grass, under a name that no biome of the map has: for trees that
    /// come to a layer where nothing grew.
    pub fn bare_biome(&self) -> Biome {
        let mut names = (1..).map(|at| match at {
            1 => "Trees".to_owned(),
            _ => format!("Trees {at}"),
        });
        let mut biome = Biome::default();
        biome.grass.density_percent = 0;
        if let Some(name) = names.find(|name| self.biome_named(name).is_none()) {
            biome.name = name;
        }
        biome
    }

    /// Every tree of every biome of the map, with the species that a placed tree of it has.
    pub fn planted_choices(&self) -> impl Iterator<Item = (u8, &Biome, &BiomeTree)> {
        self.biomes.iter().enumerate().flat_map(|(at, biome)| {
            let trees = biome.trees.iter().enumerate();
            trees.map(move |(tree, kind)| (species_at(at, tree), biome, kind))
        })
    }

    /// Whether some biome of the map has a tree or a model.
    pub fn has_trees(&self) -> bool {
        self.biomes.iter().any(|biome| !biome.trees.is_empty())
    }

    /// The trees of the biomes, each once.
    pub fn kinds(&self) -> Kinds<'_> {
        let mut trees: Vec<&BiomeTree> = Vec::new();
        let of = self
            .biomes
            .iter()
            .map(|biome| {
                let mut of = [0; MAX_TREES];
                for (tree, of) in biome.trees.iter().zip(&mut of) {
                    *of = trees
                        .iter()
                        .position(|kept| same_kind(kept, tree))
                        .unwrap_or_else(|| {
                            trees.push(tree);
                            trees.len() - 1
                        });
                }
                of
            })
            .collect();
        Kinds { trees, of }
    }

    /// The models that the biomes sow.
    pub fn models(&self) -> impl Iterator<Item = ModelId> + '_ {
        self.biomes.iter().flat_map(Biome::models)
    }

    /// The materials that the grass and the plants of the biomes wear.
    pub fn grass_materials(&self) -> impl Iterator<Item = MaterialId> + '_ {
        self.biomes.iter().flat_map(|biome| biome.grass.materials())
    }

    /// Whether the forest is sown on `other` as on this ground: the layers lie at the
    /// same places, and grow biomes that sow alike. What the layers and the trees look
    /// like, and the grass, do not move a tree.
    pub fn sows_like(&self, other: &Self) -> bool {
        let lies = |layer: &Layer| {
            (
                layer.slot,
                layer.automatic,
                layer.amount,
                layer.rules,
                layer.patches,
            )
        };
        self.layers.len() == other.layers.len()
            && self.biomes.len() == other.biomes.len()
            && self
                .layers
                .iter()
                .zip(&other.layers)
                .all(|(a, b)| lies(a) == lies(b) && self.biome_of(a) == other.biome_of(b))
            && self
                .biomes
                .iter()
                .zip(&other.biomes)
                .all(|(a, b)| a.sows_like(b))
    }

    /// Spreads the biome that an older map had for all of its ground over the layers,
    /// by whether grass grew on each and whether the automatic forest did: `growth`
    /// gives the two by slot. A layer that had only one of them gets a copy of the biome
    /// without the other.
    pub fn adopt(&mut self, biome: Biome, growth: impl Fn(u8) -> (bool, bool)) {
        let sows = biome.forest_density > 0.0 && !biome.trees.is_empty();
        let variant = |what: &str| {
            let name = format!("{} {what}", biome.name);
            Biome {
                name: clean_name(&name),
                ..biome.clone()
            }
        };
        let mut grass_only = variant("grass");
        grass_only.trees.clear();
        let mut trees_only = variant("trees");
        trees_only.grass.density_percent = 0;
        // The first one is the biome itself, which the planted trees refer to.
        let mut biomes = vec![biome.clone()];
        for layer in &mut self.layers {
            let grown = match growth(layer.slot) {
                (true, true) => Some(&biome),
                (true, false) if sows => Some(&grass_only),
                (true, false) => Some(&biome),
                (false, true) if sows => Some(&trees_only),
                (false, _) => None,
            };
            layer.biome = grown.map(|grown| grown.name.clone());
            if let Some(grown) = grown {
                if biomes.iter().all(|kept| kept.name != grown.name) {
                    biomes.push(grown.clone());
                }
            }
        }
        self.biomes = biomes;
    }
}

/// Whether grass and the automatic forest grew on the layer that a new map had at `slot`,
/// while a map had one biome for all of its ground.
pub fn older_growth(slot: u8) -> (bool, bool) {
    match slot {
        MEADOW_SLOT => (true, true),
        FOREST_FLOOR_SLOT | EARTH_SLOT => (false, true),
        _ => (false, false),
    }
}
