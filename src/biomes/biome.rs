//! The biome of a map and the numbers that describe it.

use crate::trees::params::{ConiferParams, Field, MAX_HEIGHT_M, MIN_HEIGHT_M};

/// The most trees that a biome holds.
pub const MAX_TREES: usize = 8;
/// The longest name, in bytes, of a biome or of a tree in it.
pub const MAX_NAME_BYTES: usize = 64;
/// A share is relative: the chance of a tree is its share over the sum of all.
pub const MAX_SHARE: f32 = 100.0;
/// The forest of a biome is the forest that the ground allows, times this.
pub const MAX_FOREST_DENSITY: f32 = 2.0;
pub const MAX_DENSITY_PERCENT: u32 = 500;
pub const MIN_HEIGHT_PERCENT: u32 = 10;
pub const MAX_HEIGHT_PERCENT: u32 = 300;
/// The colour that the grass shader is written for.
pub const DEFAULT_GRASS_COLOR: [f32; 3] = [0.28, 0.38, 0.18];

/// How the grass looks. How far it is drawn is a quality setting of the
/// renderer, not part of a biome.
#[derive(Clone, Copy, PartialEq, Debug)]
pub struct GrassLook {
    pub density_percent: u32,
    pub height_percent: u32,
    pub color: [f32; 3],
}

impl Default for GrassLook {
    fn default() -> Self {
        Self {
            density_percent: 100,
            height_percent: 100,
            color: DEFAULT_GRASS_COLOR,
        }
    }
}

/// A tree of a biome. The parameters are a copy of the saved tree, so that a
/// biome does not depend on the library that it was made from.
#[derive(Clone, PartialEq, Debug)]
pub struct BiomeTree {
    /// The name that the tree had in the library.
    pub name: String,
    pub params: ConiferParams,
    /// The share of the forest, relative to the other trees.
    pub share: f32,
    /// The range of heights of the trees that the forest sows, in metres.
    pub height_min_m: f32,
    pub height_max_m: f32,
}

impl Default for BiomeTree {
    /// The Pine, with the heights that the forest has always sown.
    fn default() -> Self {
        Self {
            name: "Pine".into(),
            params: ConiferParams::default(),
            share: 100.0,
            height_min_m: 11.0,
            height_max_m: 26.0,
        }
    }
}

/// The flora of a map.
#[derive(Clone, PartialEq, Debug)]
pub struct Biome {
    pub name: String,
    /// What the ground allows of forest, times this. 1 is the forest of the
    /// maps that had no biome.
    pub forest_density: f32,
    /// At most `MAX_TREES`. With none, the forest sows nothing.
    pub trees: Vec<BiomeTree>,
    pub grass: GrassLook,
}

impl Default for Biome {
    /// The look that the maps had before biomes: the Pine and the default grass.
    fn default() -> Self {
        Self {
            name: "Default".into(),
            forest_density: 1.0,
            trees: vec![BiomeTree::default()],
            grass: GrassLook::default(),
        }
    }
}

impl Biome {
    /// The tree that the forest draws until it can draw several.
    pub fn first_tree(&self) -> Option<&BiomeTree> {
        self.trees.first()
    }

    /// Every number of the biome, by the key that a file gives it, with its
    /// range: the forest and the grass first, then each tree (`tree.N.` and the
    /// key of the parameter). It is the only list of them. Names are not numbers
    /// and are handled by the files.
    pub fn visit(&mut self, v: &mut dyn FnMut(&str, Field)) {
        use Field::{Count, Number};
        v(
            "forest_density",
            Number(&mut self.forest_density, 0.0, MAX_FOREST_DENSITY),
        );
        let grass = &mut self.grass;
        v(
            "grass_density",
            Count(&mut grass.density_percent, 0, MAX_DENSITY_PERCENT),
        );
        v(
            "grass_height",
            Count(
                &mut grass.height_percent,
                MIN_HEIGHT_PERCENT,
                MAX_HEIGHT_PERCENT,
            ),
        );
        let [red, green, blue] = &mut grass.color;
        v("grass_red", Number(red, 0.0, 1.0));
        v("grass_green", Number(green, 0.0, 1.0));
        v("grass_blue", Number(blue, 0.0, 1.0));
        for (i, tree) in self.trees.iter_mut().enumerate() {
            v(
                &format!("tree.{i}.share"),
                Number(&mut tree.share, 0.0, MAX_SHARE),
            );
            v(
                &format!("tree.{i}.height_min"),
                Number(&mut tree.height_min_m, MIN_HEIGHT_M, MAX_HEIGHT_M),
            );
            v(
                &format!("tree.{i}.height_max"),
                Number(&mut tree.height_max_m, MIN_HEIGHT_M, MAX_HEIGHT_M),
            );
            tree.params
                .visit(&mut |key, field| v(&format!("tree.{i}.{key}"), field));
        }
    }

    /// Brings every value back into its range, drops the trees beyond
    /// `MAX_TREES` and cleans the names.
    pub fn clamped(mut self) -> Self {
        self.trees.truncate(MAX_TREES);
        self.visit(&mut |_, field| match field {
            Field::Number(value, min, max) => *value = value.clamp(min, max),
            Field::Count(value, min, max) => *value = (*value).clamp(min, max),
        });
        self.name = clean_name(&self.name);
        for tree in &mut self.trees {
            tree.name = clean_name(&tree.name);
            tree.height_max_m = tree.height_max_m.max(tree.height_min_m);
        }
        self
    }
}

/// A name that fits in a file: no control characters, no spaces at the ends, at
/// most `MAX_NAME_BYTES` bytes.
pub fn clean_name(name: &str) -> String {
    let mut clean: String = name.chars().filter(|c| !c.is_control()).collect();
    clean = clean.trim().to_string();
    while clean.len() > MAX_NAME_BYTES {
        clean.pop();
    }
    clean
}
