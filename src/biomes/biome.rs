//! The biome of a map and the numbers that describe it.

use crate::trees::{
    lod::LodDistances,
    params::{ConiferParams, Field, MAX_HEIGHT_M, MIN_HEIGHT_M},
};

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
    /// How far each level of the tree is drawn. It does not change the tree.
    pub lod: LodDistances,
    /// The share of the forest, relative to the other trees.
    pub share: f32,
    /// The range of heights of the trees that the forest sows, in metres.
    pub height_min_m: f32,
    pub height_max_m: f32,
}

impl BiomeTree {
    /// A tree that comes from the tree editor or the library, sown at the heights
    /// that the forest has always had, with the default distances.
    pub fn new(name: &str, params: ConiferParams) -> Self {
        Self {
            name: name.into(),
            params,
            lod: LodDistances::DEFAULT,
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
    /// What the ground allows of forest, times this. 1 is the forest that maps
    /// had before biomes.
    pub forest_density: f32,
    /// At most `MAX_TREES`. With none, the forest sows nothing.
    pub trees: Vec<BiomeTree>,
    pub grass: GrassLook,
}

impl Default for Biome {
    /// A biome with no tree, and so no forest, and the default grass. The only
    /// trees that exist are those that the tree editor makes.
    fn default() -> Self {
        Self {
            name: "Default".into(),
            forest_density: 1.0,
            trees: Vec::new(),
            grass: GrassLook::default(),
        }
    }
}

impl Biome {
    /// The first tree, which the Tree panel takes the place of when it puts a
    /// tree on the map.
    pub fn first_tree(&self) -> Option<&BiomeTree> {
        self.trees.first()
    }

    /// The index of the tree that a roll of `chance`, in `0..1`, picks: the
    /// chance of a tree is its share over the sum of all. `None` when no tree
    /// has a share.
    pub fn pick(&self, chance: f32) -> Option<usize> {
        let total: f32 = self.trees.iter().map(|tree| tree.share).sum();
        let mut left = chance * total;
        let mut picked = None;
        for (i, tree) in self.trees.iter().enumerate() {
            if tree.share <= 0.0 {
                continue;
            }
            picked = Some(i);
            if left < tree.share {
                break;
            }
            left -= tree.share;
        }
        picked
    }

    /// Whether the forest of `other` is sown as the forest of this biome: the
    /// same density, and the same shares and heights for the same trees. What the
    /// trees look like and the names do not change where they stand.
    pub fn sows_like(&self, other: &Self) -> bool {
        let sowing = |tree: &BiomeTree| (tree.share, tree.height_min_m, tree.height_max_m);
        self.forest_density == other.forest_density
            && self.trees.len() == other.trees.len()
            && self
                .trees
                .iter()
                .zip(&other.trees)
                .all(|(a, b)| sowing(a) == sowing(b))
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

    /// The distances of each tree, by the key that a file gives them (`tree.N.`
    /// and the key of the distance). They are kept apart from `visit`, whose
    /// numbers the binary file holds as they are: see `biomes::binary`.
    pub fn visit_lod(&mut self, v: &mut dyn FnMut(&str, Field)) {
        for (i, tree) in self.trees.iter_mut().enumerate() {
            tree.lod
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
            tree.lod = tree.lod.clamped();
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

#[cfg(test)]
mod tests {
    use super::*;

    fn with_shares(shares: &[f32]) -> Biome {
        Biome {
            trees: shares
                .iter()
                .map(|&share| BiomeTree {
                    share,
                    ..BiomeTree::new("Tree", ConiferParams::default())
                })
                .collect(),
            ..Biome::default()
        }
    }

    /// The chance of a tree is its share over the sum, and a tree without a
    /// share is never picked.
    #[test]
    fn trees_are_picked_by_their_shares() {
        let biome = with_shares(&[30.0, 0.0, 70.0]);
        assert_eq!(biome.pick(0.0), Some(0));
        assert_eq!(biome.pick(0.29), Some(0));
        assert_eq!(biome.pick(0.31), Some(2));
        assert_eq!(biome.pick(0.999_999), Some(2));
        assert_eq!(with_shares(&[0.0, 0.0]).pick(0.5), None);
        assert_eq!(with_shares(&[]).pick(0.5), None);
        // The default biome has no tree to pick.
        assert_eq!(Biome::default().pick(0.5), None);
    }

    #[test]
    fn the_look_and_the_names_do_not_change_the_sowing() {
        let a = with_shares(&[100.0]);
        let mut b = a.clone();
        b.trees[0].params = ConiferParams::SPRUCE;
        b.trees[0].name = "Other".into();
        assert!(a.sows_like(&b));
        b.trees[0].share = 50.0;
        assert!(!a.sows_like(&b));
    }
}
