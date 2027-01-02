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

/// The slot of the one layer of a new map.
pub const BASE_SLOT: u8 = 0;

/// What files and tools call `Look::Checker` and `Look::Color`.
pub const CHECKER_LOOK: &str = "checker";
pub const PLAIN_LOOK: &str = "color";
/// The keys of the looks of earlier versions, which the program no longer draws.
pub const REMOVED_LOOKS: [&str; 6] = ["meadow", "forest_floor", "earth", "rock", "scree", "snow"];

/// What the ground of a layer is for the game, whatever it looks like: what a tire or
/// the wash of a rotor meets there.
#[derive(Clone, Copy, PartialEq, Eq, Default, Debug)]
pub enum TerrainType {
    #[default]
    Dirt,
    Grass,
    Rocks,
    Snow,
    Ice,
    Asphalt,
    Water,
}

/// The types, with the keys that files and tools call them and their names, in the order
/// of `TerrainType`.
pub const TERRAIN_TYPES: [(TerrainType, &str, &str); 7] = [
    (TerrainType::Dirt, "dirt", "Dirt"),
    (TerrainType::Grass, "grass", "Grass"),
    (TerrainType::Rocks, "rocks", "Rocks"),
    (TerrainType::Snow, "snow", "Snow"),
    (TerrainType::Ice, "ice", "Ice"),
    (TerrainType::Asphalt, "asphalt", "Asphalt"),
    (TerrainType::Water, "water", "Water"),
];

impl TerrainType {
    /// What files and tools call it.
    pub fn key(self) -> &'static str {
        TERRAIN_TYPES[self as usize].1
    }

    pub fn from_key(key: &str) -> Option<Self> {
        let found = TERRAIN_TYPES.iter().find(|(_, known, _)| *known == key);
        found.map(|&(terrain, ..)| terrain)
    }
}

/// What a layer looks like.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Look {
    /// White and grey squares of one metre under the tint of the layer. The look of
    /// every layer until another is chosen, and of one whose material the library
    /// lacks.
    Checker,
    /// Its plain tint.
    Color,
    /// A material of the library, times the tint.
    Material(MaterialId),
}

impl Look {
    /// Whether the layer shows its tint as its colour, and not pictures that the tint
    /// multiplies.
    pub fn is_bare(self) -> bool {
        matches!(self, Self::Checker | Self::Color)
    }
}

/// The metres that one repeat of a look covers until another is chosen: two squares of
/// the checker, or one picture of a material.
pub const REPEAT_M: f32 = 2.0;
/// The least and the most metres that one repeat of a look covers.
pub const REPEAT_RANGE: [f32; 2] = [0.25, 64.0];
/// The tint of a new layer: dry sand.
const NEW_TINT: [f32; 3] = [0.42, 0.34, 0.21];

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

/// The rules that every layer has, in the order of `Layer::rules`.
pub const RULES: [Rule; 2] = [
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
];

impl Rule {
    /// Where a layer with `band` for this rule comes, then where it goes, as
    /// `band_edges` says. Without a band, it is everywhere.
    pub fn edges(&self, band: Option<Band>) -> [f32; 4] {
        let [least, most] = self.range;
        let all = Band {
            from: least,
            to: most,
            fade: 0.0,
        };
        band_edges(self.range, band.unwrap_or(all))
    }
}

/// Where what `band` bounds comes, from nothing to all of it, then where it goes: the
/// two edges of each. A bound at an end of `range` bounds nothing.
fn band_edges([least, most]: [f32; 2], Band { from, to, fade }: Band) -> [f32; 4] {
    // Far past anything that a band bounds.
    const BELOW: [f32; 2] = [-2e5, -1e5];
    const ABOVE: [f32; 2] = [1e5, 2e5];
    let from = if from > least {
        [from - fade, from + fade]
    } else {
        BELOW
    };
    let to = if to < most {
        [to - fade, to + fade]
    } else {
        ABOVE
    };
    [from[0], from[1], to[0], to[1]]
}

/// How the repeats of a material are hidden.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum TilingMethod {
    /// Two copies, each shifted by another amount every few repeats, that go into each
    /// other.
    Shifted,
    /// Hexagonal tiles, each shifted and turned by its own amount, that go into each
    /// other at their borders.
    Hex,
}

/// The methods, with the keys that files and tools call them and their names.
pub const TILING_METHODS: [(TilingMethod, &str, &str); 2] = [
    (TilingMethod::Shifted, "shifted", "Shifted copies"),
    (TilingMethod::Hex, "hex", "Hex tiles"),
];
/// The repeats of the material that a hex tile spans, at the least and at the most.
pub const PATCH_RANGE: [f32; 2] = [0.25, 8.0];
/// The most degrees by which a hex tile is turned either way.
pub const TILE_ROTATION_RANGE: [f32; 2] = [0.0, 180.0];

/// How a layer hides that its material repeats. All but `method` is for the hex tiles.
#[derive(Clone, Copy, PartialEq, Debug)]
pub struct Tiling {
    pub method: TilingMethod,
    /// The repeats of the material between the centres of two tiles.
    pub patch: f32,
    /// Each tile is turned by up to this either way.
    pub rotation_deg: f32,
    /// The share of a repeat by which each tile is shifted at most.
    pub offset: f32,
    /// How sharply the tiles give way to each other, 0 to 1.
    pub sharpness: f32,
}

impl Default for Tiling {
    fn default() -> Self {
        Self {
            method: TilingMethod::Shifted,
            patch: 1.0,
            rotation_deg: 180.0,
            offset: 1.0,
            sharpness: 0.5,
        }
    }
}

/// A material laid over that of a layer at a scale of its own, within some distances of
/// the camera. Its pictures change the relief, the colour and the roughness of the layer
/// around what they are on average.
#[derive(Clone, Copy, PartialEq, Debug)]
pub struct Detail {
    pub enabled: bool,
    pub material: Option<MaterialId>,
    /// The metres that one repeat covers.
    pub repeat_m: f32,
    pub rotation_deg: f32,
    /// Multiplies the relief of the normal map.
    pub relief: f32,
    /// How much the colour of the layer varies as that of the material does.
    pub color: f32,
    /// How much the roughness varies as that of the material does.
    pub roughness: f32,
    /// The distances from the camera between which the detail shows, in metres.
    pub distance: Band,
    /// Whether it is cut into hex tiles where its layer is. Without it, it is one
    /// plain copy, which costs less.
    pub hex: bool,
}

/// The numbers of the details, and their ranges.
pub const DETAIL_ROTATION_RANGE: [f32; 2] = [0.0, 360.0];
pub const DETAIL_RELIEF_RANGE: [f32; 2] = [0.0, 4.0];
/// A bound at an end of this range bounds nothing.
pub const DETAIL_DISTANCE_RANGE: [f32; 2] = [1.0, 20_000.0];
pub const DETAIL_FADE_RANGE: [f32; 2] = [0.5, 500.0];

/// One of the details that every layer has.
pub struct DetailKind {
    /// What files and tools call it.
    pub key: &'static str,
    pub name: &'static str,
    pub help: &'static str,
    pub repeat_range: [f32; 2],
    /// The detail of a new layer.
    pub new: Detail,
}

pub const NEAR: usize = 0;
pub const FAR: usize = 1;

/// The details that every layer has, in the order of `Layer::details`.
pub const DETAILS: [DetailKind; 2] = [
    DetailKind {
        key: "near_detail",
        name: "Near detail",
        help: "A material at a small scale, for the grain of the ground close by.",
        repeat_range: [0.05, 4.0],
        new: Detail {
            enabled: false,
            material: None,
            repeat_m: 0.4,
            rotation_deg: 0.0,
            relief: 1.0,
            color: 0.0,
            roughness: 0.0,
            distance: Band {
                from: DETAIL_DISTANCE_RANGE[0],
                to: 40.0,
                fade: 15.0,
            },
            hex: true,
        },
    },
    DetailKind {
        key: "far_detail",
        name: "Far detail",
        help: "A material at a large scale, for shapes that still show far off and break the \
               repeats seen from above.",
        repeat_range: [4.0, 512.0],
        new: Detail {
            enabled: false,
            material: None,
            repeat_m: 48.0,
            rotation_deg: 0.0,
            relief: 1.0,
            color: 0.5,
            roughness: 0.0,
            distance: Band {
                from: 60.0,
                to: DETAIL_DISTANCE_RANGE[1],
                fade: 30.0,
            },
            hex: true,
        },
    },
];

impl Detail {
    /// The material that the detail lays over its layer, if it is on.
    pub fn shown(&self) -> Option<MaterialId> {
        self.material.filter(|_| self.enabled)
    }

    /// Where the detail comes with the distance to the camera, then where it goes.
    pub fn edges(&self) -> [f32; 4] {
        band_edges(DETAIL_DISTANCE_RANGE, self.distance)
    }
}

/// The most biomes that the layers of a map have between them.
pub const MAX_BIOMES: usize = 8;
/// The grass of each biome of a map, by its place.
pub type GrassLooks = [Option<GrassLook>; MAX_BIOMES];

/// One layer of the stack.
#[derive(Clone, PartialEq, Debug)]
pub struct Layer {
    pub slot: u8,
    pub name: String,
    pub terrain: TerrainType,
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
    /// How the repeats of the material are hidden.
    pub tiling: Tiling,
    /// By `DETAILS`. A checker has none.
    pub details: [Detail; DETAILS.len()],
}

impl Layer {
    /// A layer of a new map: the checker under its tint, placed by its rules.
    fn of_new_map(slot: u8, name: &str, tint: [f32; 3]) -> Self {
        Self {
            slot,
            name: name.to_owned(),
            terrain: TerrainType::Dirt,
            look: Look::Checker,
            repeat_m: REPEAT_M,
            tint,
            biome: None,
            automatic: true,
            amount: 1.0,
            rules: [None; RULES.len()],
            tiling: Tiling::default(),
            details: [DETAILS[NEAR].new, DETAILS[FAR].new],
        }
    }

    /// The tint that the layer of this name has on a new map, or else that of a new
    /// layer.
    pub fn default_tint(&self) -> [f32; 3] {
        let mut layers = Ground::default().layers.into_iter();
        let found = layers.find(|new| new.name.eq_ignore_ascii_case(&self.name));
        found.map_or(NEW_TINT, |new| new.tint)
    }

    /// A layer as it is added: only the brush places it.
    pub fn new(slot: u8, name: String) -> Self {
        Self {
            slot,
            name,
            automatic: false,
            ..Self::of_new_map(slot, "", NEW_TINT)
        }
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
        let tiling = &mut self.tiling;
        tiling.patch = clamp(tiling.patch, PATCH_RANGE);
        tiling.rotation_deg = clamp(tiling.rotation_deg, TILE_ROTATION_RANGE);
        tiling.offset = clamp(tiling.offset, [0.0, 1.0]);
        tiling.sharpness = clamp(tiling.sharpness, [0.0, 1.0]);
        for (detail, kind) in self.details.iter_mut().zip(&DETAILS) {
            detail.repeat_m = clamp(detail.repeat_m, kind.repeat_range);
            detail.rotation_deg = clamp(detail.rotation_deg, DETAIL_ROTATION_RANGE);
            detail.relief = clamp(detail.relief, DETAIL_RELIEF_RANGE);
            detail.color = clamp(detail.color, [0.0, 1.0]);
            detail.roughness = clamp(detail.roughness, [0.0, 1.0]);
            let distance = &mut detail.distance;
            distance.from = clamp(distance.from, DETAIL_DISTANCE_RANGE);
            distance.to = clamp(distance.to, DETAIL_DISTANCE_RANGE);
            distance.fade = clamp(distance.fade, DETAIL_FADE_RANGE);
        }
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
    /// The stack of a new map: one layer, with no biome. The only biomes are those of the
    /// Asset Library.
    fn default() -> Self {
        Self {
            layers: vec![Layer::of_new_map(BASE_SLOT, "Base", [0.25, 0.25, 0.25])],
            biomes: Default::default(),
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

    /// The materials that the layers wear and those of their details, on or not.
    pub fn materials(&self) -> impl Iterator<Item = MaterialId> + '_ {
        self.layers.iter().flat_map(|layer| {
            let look = match layer.look {
                Look::Material(id) => Some(id),
                _ => None,
            };
            let details = layer.details.iter().filter_map(|detail| detail.material);
            look.into_iter().chain(details)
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

    /// The models of the undergrowth of the biomes, in the order of the forest: biome
    /// by biome.
    pub fn undergrowth(&self) -> impl Iterator<Item = &BiomeTree> {
        (self.biomes.iter().flatten()).flat_map(|biome| &biome.undergrowth)
    }

    /// Whether a biome grows anything of its own: trees or undergrowth.
    pub fn has_flora(&self) -> bool {
        self.has_trees() || self.undergrowth().next().is_some()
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

    /// Puts `biome` on the base layer of a ground that has no biome yet.
    pub fn wear_on_base(&mut self, biome: Biome) {
        self.biomes[0] = Some(biome);
        if let Some(base) = self.layer_mut(BASE_SLOT) {
            base.biome = Some(0);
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
        if !self.has_flora() && !other.has_flora() {
            return true;
        }
        let lies = |layer: &Layer| {
            (
                layer.slot,
                layer.automatic,
                layer.amount,
                layer.rules,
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
