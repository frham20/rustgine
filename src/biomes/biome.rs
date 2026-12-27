//! The biome of a map and the numbers that describe it.

use crate::{
    ecs::id::{MaterialId, ModelId, TreeId},
    trees::{
        file::Tree,
        lod::LodDistances,
        params::{ConiferParams, Field, MAX_HEIGHT_M, MIN_HEIGHT_M},
    },
};

/// The most trees and models that a biome holds.
pub const MAX_TREES: usize = 8;
/// The longest name, in bytes, of a biome or of a tree in it.
pub const MAX_NAME_BYTES: usize = 64;
/// The density of a tree that alone grows on every place of the forest, about every 8 m.
pub const MAX_TREE_DENSITY: f32 = 1.0;
/// That of a tree or a model that joins a biome: one about every 16 m.
pub const DEFAULT_TREE_DENSITY: f32 = 0.25;
/// The densities of the trees of a biome add up, times a factor of at most this.
pub const MAX_FOREST_DENSITY: f32 = 2.0;
pub const MAX_DENSITY_PERCENT: u32 = 500;
pub const MIN_HEIGHT_PERCENT: u32 = 10;
pub const MAX_HEIGHT_PERCENT: u32 = 300;
/// The range of the scale of a model of a biome, next to the size that it has.
pub const MIN_SCALE: f32 = 0.05;
pub const MAX_SCALE: f32 = 20.0;
/// The most kinds of plants that grow among the blades of grass.
pub const MAX_PLANTS: usize = 4;
/// The most columns or rows of pictures in the atlas of a material of the grass.
pub const MAX_ATLAS_CELLS: u32 = 8;
/// The size of the patches that a plant grows in, in metres.
pub const MIN_PATCH_M: f32 = 0.5;
pub const MAX_PATCH_M: f32 = 30.0;
/// The height of a plant, in metres.
pub const MIN_PLANT_HEIGHT_M: f32 = 0.03;
pub const MAX_PLANT_HEIGHT_M: f32 = 1.5;
/// The width of a blade or of a leaf, or the diameter of the head of a flower.
pub const MIN_PLANT_WIDTH_M: f32 = 0.005;
pub const MAX_PLANT_WIDTH_M: f32 = 0.6;
/// The colour that the grass shader is written for.
pub const DEFAULT_GRASS_COLOR: [f32; 3] = [0.28, 0.38, 0.18];

/// The material that the blades or a plant wear. Its picture can be an atlas: a grid of
/// variants, of which each blade takes one.
#[derive(Clone, Copy, PartialEq, Debug)]
pub struct Skin {
    /// A material of the library, or none for a plain colour.
    pub material: Option<MaterialId>,
    pub columns: u32,
    pub rows: u32,
}

impl Skin {
    pub const PLAIN: Self = Self {
        material: None,
        columns: 1,
        rows: 1,
    };

    fn clamped(mut self) -> Self {
        self.columns = self.columns.clamp(1, MAX_ATLAS_CELLS);
        self.rows = self.rows.clamp(1, MAX_ATLAS_CELLS);
        self
    }
}

/// The simple shape that the grass shader makes a plant with.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum PlantShape {
    /// An upright ribbon, as the grass, or a card when it wears a picture.
    Blade,
    /// A broad leaf that leaves the ground sideways.
    Leaf,
    /// A thin stem with a flat head.
    Flower,
}

impl PlantShape {
    pub const ALL: [Self; 3] = [Self::Blade, Self::Leaf, Self::Flower];

    /// What files and tools call it.
    pub fn key(self) -> &'static str {
        match self {
            Self::Blade => "blade",
            Self::Leaf => "leaf",
            Self::Flower => "flower",
        }
    }

    pub fn from_key(key: &str) -> Option<Self> {
        Self::ALL.into_iter().find(|shape| shape.key() == key)
    }
}

/// A plant that grows among the blades of grass, in patches, in place of some of them.
#[derive(Clone, Copy, PartialEq, Debug)]
pub struct Plant {
    pub shape: PlantShape,
    /// The share of the blades that it takes within its patches.
    pub share_percent: u32,
    /// About how much of the ground its patches cover.
    pub cover_percent: u32,
    pub patch_m: f32,
    pub height_m: f32,
    pub width_m: f32,
    /// Without a material. sRGB, as the colour of the grass.
    pub color: [f32; 3],
    /// The middle of the head of a flower without a material.
    pub heart: [f32; 3],
    /// What the plant wears; of a flower, its head.
    pub skin: Skin,
}

impl Plant {
    /// A plant of this shape, as the editor adds it.
    pub fn new(shape: PlantShape) -> Self {
        let (share_percent, cover_percent, patch_m, height_m, width_m, color) = match shape {
            PlantShape::Blade => (60, 35, 6.0, 0.65, 0.025, [0.42, 0.47, 0.22]),
            PlantShape::Leaf => (40, 30, 3.0, 0.08, 0.09, [0.24, 0.42, 0.16]),
            PlantShape::Flower => (12, 30, 4.0, 0.42, 0.075, [0.95, 0.94, 0.88]),
        };
        Self {
            shape,
            share_percent,
            cover_percent,
            patch_m,
            height_m,
            width_m,
            color,
            heart: [0.93, 0.68, 0.08],
            skin: Skin::PLAIN,
        }
    }

    pub fn clamped(mut self) -> Self {
        self.share_percent = self.share_percent.min(100);
        self.cover_percent = self.cover_percent.min(100);
        self.patch_m = self.patch_m.clamp(MIN_PATCH_M, MAX_PATCH_M);
        self.height_m = self.height_m.clamp(MIN_PLANT_HEIGHT_M, MAX_PLANT_HEIGHT_M);
        self.width_m = self.width_m.clamp(MIN_PLANT_WIDTH_M, MAX_PLANT_WIDTH_M);
        self.color = self.color.map(|c| c.clamp(0.0, 1.0));
        self.heart = self.heart.map(|c| c.clamp(0.0, 1.0));
        self.skin = self.skin.clamped();
        self
    }
}

/// How the grass looks. How far it is drawn is a quality setting of the
/// renderer, not part of a biome.
#[derive(Clone, Copy, PartialEq, Debug)]
pub struct GrassLook {
    pub density_percent: u32,
    pub height_percent: u32,
    pub color: [f32; 3],
    /// What the blades of grass wear.
    pub skin: Skin,
    /// The plants among the blades; an empty place grows none.
    pub plants: [Option<Plant>; MAX_PLANTS],
}

impl GrassLook {
    /// Whether there are only the blades of grass, in their plain colours.
    pub fn is_plain(&self) -> bool {
        self.skin.material.is_none() && self.plants.iter().all(Option::is_none)
    }

    /// The materials that the blades and the plants wear.
    pub fn materials(&self) -> impl Iterator<Item = MaterialId> + '_ {
        let plants = self.plants.iter().flatten().map(|plant| plant.skin);
        std::iter::once(self.skin)
            .chain(plants)
            .filter_map(|skin| skin.material)
    }
}

impl Default for GrassLook {
    fn default() -> Self {
        Self {
            density_percent: 100,
            height_percent: 100,
            color: DEFAULT_GRASS_COLOR,
            skin: Skin::PLAIN,
            plants: [None; MAX_PLANTS],
        }
    }
}

/// A tree of a biome: what the forest sows and the Plant tool plants. It is a conifer
/// of the tree editor or any model of the library; the forest treats them alike.
#[derive(Clone, PartialEq, Debug)]
pub struct BiomeTree {
    /// The name that the tree or the model had in the library.
    pub name: String,
    pub kind: TreeKind,
    /// How much of the forest it grows: 1 is one about every 8 m. Those of the trees of
    /// a biome add up, and their proportions are the chances of each.
    pub density: f32,
}

/// Where the shape and the distances of a conifer come from.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Source {
    /// The biome holds them itself: one made in memory, or read from a file of before
    /// the trees had identities, until it is saved.
    Own,
    /// The saved tree of the library with this identity: see `Biome::resolve`.
    Library(TreeId),
    /// The library has no tree with this identity: the forest grows nothing of it.
    Missing(TreeId),
}

impl Source {
    /// The tree of the library that it names.
    pub fn id(self) -> Option<TreeId> {
        match self {
            Self::Own => None,
            Self::Library(id) | Self::Missing(id) => Some(id),
        }
    }
}

#[derive(Clone, PartialEq, Debug)]
pub enum TreeKind {
    /// A tree of the tree editor. The files of a biome only name it: `params` and `lod`
    /// are what it is in the library.
    Conifer {
        source: Source,
        params: ConiferParams,
        /// How far each level of the tree is drawn. It does not change the tree.
        lod: LodDistances,
        /// The range of heights of the trees that the forest sows, in metres.
        height_min_m: f32,
        height_max_m: f32,
    },
    /// A model of the library, which the biome only names: it looks and is drawn as
    /// the library has it, and grows nothing where the library lacks it.
    Model {
        id: ModelId,
        /// The range of scales of the copies, next to the size of the model.
        scale_min: f32,
        scale_max: f32,
    },
}

impl BiomeTree {
    /// A tree that comes from the tree editor or the library, sown at the heights
    /// that the forest has always had, with the default distances.
    pub fn new(name: &str, params: ConiferParams) -> Self {
        Self {
            name: name.into(),
            kind: TreeKind::Conifer {
                source: Source::Own,
                params,
                lod: LodDistances::DEFAULT,
                height_min_m: 11.0,
                height_max_m: 26.0,
            },
            density: DEFAULT_TREE_DENSITY,
        }
    }

    /// A model of the library, sown at about the size that it has.
    pub fn model(name: &str, id: ModelId) -> Self {
        Self {
            name: name.into(),
            kind: TreeKind::Model {
                id,
                scale_min: 0.8,
                scale_max: 1.2,
            },
            density: DEFAULT_TREE_DENSITY,
        }
    }

    /// Whether it is a tree that the library no longer has.
    pub fn is_missing(&self) -> bool {
        matches!(
            self.kind,
            TreeKind::Conifer {
                source: Source::Missing(_),
                ..
            }
        )
    }

    /// The density that it is sown at: none for a missing tree.
    fn sown_density(&self) -> f32 {
        if self.is_missing() {
            0.0
        } else {
            self.density.max(0.0)
        }
    }

    /// The model that it is, if it is one.
    pub fn model_id(&self) -> Option<ModelId> {
        match self.kind {
            TreeKind::Model { id, .. } => Some(id),
            TreeKind::Conifer { .. } => None,
        }
    }

    /// The range that the forest sows: heights in metres for a conifer, scales for a
    /// model.
    pub fn size_range(&self) -> [f32; 2] {
        match self.kind {
            TreeKind::Conifer {
                height_min_m,
                height_max_m,
                ..
            } => [height_min_m, height_max_m],
            TreeKind::Model {
                scale_min,
                scale_max,
                ..
            } => [scale_min, scale_max],
        }
    }

    /// The distances of a conifer. A model has its own, in the library.
    pub fn lod(&self) -> LodDistances {
        match self.kind {
            TreeKind::Conifer { lod, .. } => lod,
            TreeKind::Model { .. } => LodDistances::DEFAULT,
        }
    }
}

/// The flora of a map.
#[derive(Clone, PartialEq, Debug)]
pub struct Biome {
    pub name: String,
    /// A factor on the densities of all the trees.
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
    /// Whether the forest has trees of the tree editor, which the ground under it
    /// takes the colour of from afar.
    pub fn has_conifer(&self) -> bool {
        self.trees
            .iter()
            .any(|tree| tree.model_id().is_none() && !tree.is_missing())
    }

    /// Gives each conifer that names a tree of the library what `saved` says that the
    /// tree is, and marks those that it does not have. One that has a shape of its own,
    /// which is that of a tree of the library, takes its name in: `same` finds it.
    /// Returns the names of those that have just gone missing.
    pub fn resolve(
        &mut self,
        saved: impl Fn(TreeId) -> Option<Tree>,
        same: impl Fn(&ConiferParams) -> Option<TreeId>,
    ) -> Vec<String> {
        let mut gone = Vec::new();
        for tree in &mut self.trees {
            let TreeKind::Conifer {
                source,
                params,
                lod,
                ..
            } = &mut tree.kind
            else {
                continue;
            };
            let Some(id) = source.id().or_else(|| same(params)) else {
                continue;
            };
            if let Some(found) = saved(id) {
                *source = Source::Library(id);
                *params = found.params;
                *lod = found.lod;
            } else if *source != Source::Missing(id) {
                *source = Source::Missing(id);
                gone.push(tree.name.clone());
            }
        }
        gone
    }

    /// The models that the biome sows.
    pub fn models(&self) -> impl Iterator<Item = ModelId> + '_ {
        self.trees.iter().filter_map(BiomeTree::model_id)
    }

    /// How much of the forest that the ground allows the biome grows: the densities of
    /// its trees together, times its own, up to a full forest.
    pub fn density(&self) -> f32 {
        let trees: f32 = self.trees.iter().map(BiomeTree::sown_density).sum();
        (self.forest_density * trees).min(1.0)
    }

    /// Gives the trees the densities that stand for `shares`, one for each, as biomes
    /// had them before each tree had a density: its part of the whole, which sows the
    /// same forest.
    pub fn set_shares(&mut self, shares: &[f32]) {
        let total: f32 = shares.iter().map(|share| share.max(0.0)).sum();
        for (tree, share) in self.trees.iter_mut().zip(shares) {
            tree.density = if total > 0.0 {
                share.max(0.0) / total
            } else {
                0.0
            };
        }
    }

    /// The index of the tree that a roll of `chance`, in `0..1`, picks: the
    /// chance of a tree is its density over the sum of all. `None` when no tree
    /// has a density.
    pub fn pick(&self, chance: f32) -> Option<usize> {
        let total: f32 = self.trees.iter().map(BiomeTree::sown_density).sum();
        let mut left = chance * total;
        let mut picked = None;
        for (i, tree) in self.trees.iter().enumerate() {
            let density = tree.sown_density();
            if density <= 0.0 {
                continue;
            }
            picked = Some(i);
            if left < density {
                break;
            }
            left -= density;
        }
        picked
    }

    /// Whether the forest of `other` is sown as the forest of this biome: the
    /// same densities, and the same sizes for the same trees. What the
    /// trees look like and the names do not change where they stand.
    pub fn sows_like(&self, other: &Self) -> bool {
        let sowing = |tree: &BiomeTree| {
            (
                tree.density,
                tree.is_missing(),
                tree.model_id().is_some(),
                tree.size_range(),
            )
        };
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
                &format!("tree.{i}.forest_density"),
                Number(&mut tree.density, 0.0, MAX_TREE_DENSITY),
            );
            match &mut tree.kind {
                TreeKind::Conifer {
                    params,
                    height_min_m,
                    height_max_m,
                    ..
                } => {
                    v(
                        &format!("tree.{i}.height_min"),
                        Number(height_min_m, MIN_HEIGHT_M, MAX_HEIGHT_M),
                    );
                    v(
                        &format!("tree.{i}.height_max"),
                        Number(height_max_m, MIN_HEIGHT_M, MAX_HEIGHT_M),
                    );
                    params.visit(&mut |key, field| v(&format!("tree.{i}.{key}"), field));
                }
                TreeKind::Model {
                    scale_min,
                    scale_max,
                    ..
                } => {
                    v(
                        &format!("tree.{i}.scale_min"),
                        Number(scale_min, MIN_SCALE, MAX_SCALE),
                    );
                    v(
                        &format!("tree.{i}.scale_max"),
                        Number(scale_max, MIN_SCALE, MAX_SCALE),
                    );
                }
            }
        }
    }

    /// The distances of each conifer, by the key that a file gives them (`tree.N.`
    /// and the key of the distance). They are kept apart from `visit`, whose
    /// numbers the binary file holds as they are: see `biomes::binary`.
    pub fn visit_lod(&mut self, v: &mut dyn FnMut(&str, Field)) {
        for (i, tree) in self.trees.iter_mut().enumerate() {
            if let TreeKind::Conifer { lod, .. } = &mut tree.kind {
                lod.visit(&mut |key, field| v(&format!("tree.{i}.{key}"), field));
            }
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
        self.grass.skin = self.grass.skin.clamped();
        for plant in self.grass.plants.iter_mut() {
            *plant = plant.map(Plant::clamped);
        }
        self.name = clean_name(&self.name);
        for tree in &mut self.trees {
            tree.name = clean_name(&tree.name);
            match &mut tree.kind {
                TreeKind::Conifer {
                    lod,
                    height_min_m,
                    height_max_m,
                    ..
                } => {
                    *height_max_m = height_max_m.max(*height_min_m);
                    *lod = lod.clamped();
                }
                TreeKind::Model {
                    scale_min,
                    scale_max,
                    ..
                } => *scale_max = scale_max.max(*scale_min),
            }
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

    fn with_densities(densities: &[f32]) -> Biome {
        Biome {
            trees: densities
                .iter()
                .map(|&density| BiomeTree {
                    density,
                    ..BiomeTree::new("Tree", ConiferParams::default())
                })
                .collect(),
            ..Biome::default()
        }
    }

    /// The chance of a tree is its density over the sum, and a tree without a
    /// density is never picked.
    #[test]
    fn trees_are_picked_by_their_densities() {
        let biome = with_densities(&[0.3, 0.0, 0.7]);
        assert_eq!(biome.pick(0.0), Some(0));
        assert_eq!(biome.pick(0.29), Some(0));
        assert_eq!(biome.pick(0.31), Some(2));
        assert_eq!(biome.pick(0.999_999), Some(2));
        assert_eq!(with_densities(&[0.0, 0.0]).pick(0.5), None);
        assert_eq!(with_densities(&[]).pick(0.5), None);
        // The default biome has no tree to pick.
        assert_eq!(Biome::default().pick(0.5), None);
    }

    /// The densities of the trees add up, times that of the biome, up to a full forest.
    #[test]
    fn the_densities_of_the_trees_add_up() {
        let mut biome = with_densities(&[0.25, 0.125]);
        assert_eq!(biome.density(), 0.375);
        biome.forest_density = 2.0;
        assert_eq!(biome.density(), 0.75);
        assert_eq!(with_densities(&[0.75, 0.5]).density(), 1.0);
        assert_eq!(Biome::default().density(), 0.0);
    }

    /// A file holds the numbers of a tree in one table with those of its shape: no two
    /// may have the same key.
    #[test]
    fn no_two_numbers_of_a_biome_have_the_same_key() {
        let mut biome = with_densities(&[0.5]);
        let mut keys = Vec::new();
        biome.visit(&mut |key, _| keys.push(key.to_owned()));
        biome.visit_lod(&mut |key, _| keys.push(key.to_owned()));
        let count = keys.len();
        keys.sort();
        keys.dedup();
        assert_eq!(keys.len(), count);
    }

    #[test]
    fn the_look_and_the_names_do_not_change_the_sowing() {
        let a = with_densities(&[DEFAULT_TREE_DENSITY]);
        let mut b = a.clone();
        b.trees[0] = BiomeTree::new("Other", ConiferParams::SPRUCE);
        assert!(a.sows_like(&b));
        b.trees[0].density = 0.5;
        assert!(!a.sows_like(&b));
    }

    /// A conifer is what its tree is in the library. One that the library lacks grows
    /// nothing, and comes back with it.
    #[test]
    fn a_conifer_follows_its_tree_of_the_library() {
        let id = TreeId::random();
        let spruce = Tree {
            params: ConiferParams::SPRUCE,
            ..Tree::default()
        };
        let mut biome = with_densities(&[1.0]);
        let library = |found: TreeId| (found == id).then_some(spruce);
        // A shape of its own that the library has takes the tree in.
        biome.trees[0] = BiomeTree::new("Spruce", ConiferParams::SPRUCE);
        assert!(biome.resolve(library, |_| Some(id)).is_empty());
        let followed = biome.clone();
        assert!(matches!(
            followed.trees[0].kind,
            TreeKind::Conifer { source, .. } if source == Source::Library(id)
        ));
        assert_eq!(biome.resolve(|_| None, |_| None), ["Spruce"]);
        assert_eq!(biome.pick(0.5), None);
        assert!(!biome.has_conifer());
        assert!(!biome.sows_like(&followed));
        assert!(biome.resolve(|_| None, |_| None).is_empty());
        biome.resolve(library, |_| None);
        assert_eq!(biome, followed);
    }
}
