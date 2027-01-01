//! The parameters of a tree: of a conifer, a broadleaf or a shrub. The same parameters
//! and the same seed always grow the same tree.

use crate::ecs::id::MaterialId;

/// The height range of a tree, in metres, as for the trees placed on the map.
pub const MIN_HEIGHT_M: f32 = 3.0;
pub const MAX_HEIGHT_M: f32 = 60.0;
pub const MAX_WHORLS: u32 = 40;
pub const MAX_BRANCHES: u32 = 12;
pub const MAX_SPRAYS: u32 = 14;
pub const MAX_LIMBS: u32 = 48;
pub const MAX_SIDE_BRANCHES: u32 = 20;
pub const MAX_TWIGS: u32 = 8;
pub const MAX_STEMS: u32 = 4;
/// The height range of a shrub, in metres.
pub const MIN_SHRUB_HEIGHT_M: f32 = 0.2;
pub const MAX_SHRUB_HEIGHT_M: f32 = 6.0;
pub const MAX_SHRUB_STEMS: u32 = 60;
pub const MAX_SHRUB_BRANCHES: u32 = 16;
/// The foliage of a shrub, as its `leaf_shape` numbers it.
pub const SHRUB_LEAVES: [&str; 6] = ["Needles", "Willow", "Dogwood", "Blueberry", "Rose", "Sumac"];
pub const NEEDLE_FOLIAGE: u32 = 0;
pub const WILLOW_LEAF: u32 = 1;
pub const DOGWOOD_LEAF: u32 = 2;
pub const BLUEBERRY_LEAF: u32 = 3;
pub const ROSE_LEAF: u32 = 4;
pub const SUMAC_LEAF: u32 = 5;
/// The flowers of a shrub, as `flower_shape` numbers them.
pub const FLOWER_SHAPES: [&str; 3] = ["Cluster", "Rose", "Catkin"];
pub const CLUSTER_FLOWER: u32 = 0;
pub const ROSE_FLOWER: u32 = 1;
pub const CATKIN_FLOWER: u32 = 2;
/// The fruits of a shrub, as `fruit_shape` numbers them.
pub const FRUIT_SHAPES: [&str; 4] = ["Blue berries", "White berries", "Red hips", "Red cone"];
pub const BLUE_BERRIES: u32 = 0;
pub const WHITE_BERRIES: u32 = 1;
pub const RED_HIPS: u32 = 2;
pub const RED_CONE: u32 = 3;
/// The shapes of a leaf, as `leaf_shape` numbers them.
pub const LEAF_SHAPES: [&str; 2] = ["Birch", "Maple"];
pub const BIRCH_LEAF: u32 = 0;
pub const MAPLE_LEAF: u32 = 1;

/// A conifer: a straight trunk with whorls of drooping branches, each branch
/// carrying sprays of needles.
#[derive(Clone, Copy, PartialEq, Debug)]
pub struct ConiferParams {
    /// Decides every random choice.
    pub seed: u32,
    /// Height of the trunk, in metres.
    pub height_m: f32,
    /// Radius of the trunk just above the root flare, in metres.
    pub base_radius_m: f32,
    /// How much of the radius the trunk has lost at its tip, 0 to 1.
    pub taper: f32,
    /// How much the trunk widens at its foot, 0 to 1.
    pub flare: f32,
    /// How far the tip of the trunk leans away from its foot, as a fraction of
    /// the height.
    pub lean: f32,
    /// The fraction of the height that is bare under the first whorl.
    pub crown_start: f32,
    /// The levels of branches along the trunk.
    pub whorls: u32,
    /// The branches of one whorl.
    pub branches_per_whorl: u32,
    /// The angle between a branch and the trunk where they meet, in degrees:
    /// 90 is level.
    pub branch_angle_deg: f32,
    /// The longest branch, as a fraction of the height of the tree.
    pub branch_length: f32,
    /// How the branches shorten toward the top: 1 makes a cone, less a rounder
    /// crown, more a narrow spire.
    pub crown_shape: f32,
    /// How much the branches bend down, 0 to 1.
    pub droop: f32,
    /// How irregular the branches are, 0 to 1.
    pub gnarl: f32,
    /// The sprays of needles along one branch, on each side.
    pub sprays: u32,
    /// The width of a spray, as a multiple of its natural width.
    pub spray_width: f32,
    /// How full the foliage is, 0 to 1.
    pub density: f32,
    /// The colour of the needles, from dark blue-green (0) to light yellow-green (1).
    pub tone: f32,
    /// The colour of the bark, from grey (0) to reddish brown (1).
    pub bark_tone: f32,
    /// How deep the furrows of the bark are, 0 to 1.
    pub bark_furrows: f32,
    /// The material of the library that the trunk wears. Without one, its bark is the one
    /// that `bark_tone` and `bark_furrows` draw. The materials are not numbers of
    /// `visit`: a tree file names them on their own.
    pub trunk_material: Option<MaterialId>,
    /// The same for the wood of the branches.
    pub branch_material: Option<MaterialId>,
}

/// One parameter, with the range that the generator handles.
pub enum Field<'a> {
    Number(&'a mut f32, f32, f32),
    Count(&'a mut u32, u32, u32),
}

impl Field<'_> {
    /// Brings the value into its range.
    pub fn clamp(self) {
        match self {
            Field::Number(value, min, max) => *value = value.clamp(min, max),
            Field::Count(value, min, max) => *value = (*value).clamp(min, max),
        }
    }
}

/// A broadleaf tree: a trunk that carries on or forks into limbs, the limbs carrying
/// branches, the branches twigs, and the twigs bunches of leaves. The limbs grow until
/// they meet the outline of the crown.
#[derive(Clone, Copy, PartialEq, Debug)]
pub struct BroadleafParams {
    /// Decides every random choice.
    pub seed: u32,
    /// Height of the tree, in metres.
    pub height_m: f32,
    /// Radius of the trunk just above the root flare, in metres.
    pub base_radius_m: f32,
    /// How much of the radius the trunk would lose by the top of the tree, 0 to 1.
    pub taper: f32,
    /// How much the trunk widens at its foot, 0 to 1.
    pub flare: f32,
    /// How far the top leans away from the foot, as a fraction of the height.
    pub lean: f32,
    /// How much the trunk winds on its way up, 0 to 1.
    pub sinuosity: f32,
    /// How far up the crown the trunk carries on as one: 1 to near the top, 0 forks into
    /// limbs where the crown starts.
    pub leader: f32,
    /// The trunks that rise from one foot.
    pub stems: u32,
    /// The fraction of the height that is bare under the first limb.
    pub crown_start: f32,
    /// The diameter of the crown, as a fraction of the height.
    pub crown_width: f32,
    /// How high in the crown it is widest: 0 at its foot, 1 at its top.
    pub crown_widest: f32,
    /// The limbs that leave the trunks.
    pub limbs: u32,
    /// The angle between a limb low in the crown and the trunk, in degrees: 90 is level.
    pub limb_angle_deg: f32,
    /// How much the limbs turn upward as they grow, 0 to 1.
    pub upward: f32,
    /// 1 when branches and leaves stand in opposite pairs, 0 when they alternate.
    pub opposite: u32,
    /// The branches along one limb.
    pub side_branches: u32,
    /// The twigs along one branch.
    pub twigs: u32,
    /// How much the twigs hang, 0 to 1.
    pub droop: f32,
    /// How irregular the branches are, 0 to 1.
    pub gnarl: f32,
    /// The shape of a leaf (`LEAF_SHAPES`).
    pub leaf_shape: u32,
    /// The length of a leaf, in centimetres.
    pub leaf_size_cm: f32,
    /// How full the foliage is, 0 to 1.
    pub density: f32,
    /// How much the leaves hang: 0 spread flat, 1 hanging.
    pub leaf_hang: f32,
    /// The green of the leaves, from dark (0) to light yellow-green (1).
    pub tone: f32,
    /// How far the leaves have turned to their colour of autumn, 0 to 1.
    pub autumn: f32,
    /// The bark that the program grows: from grey (0) to white marked with black (1).
    pub bark_white: f32,
    /// How deep the furrows of that bark are, 0 to 1.
    pub bark_furrows: f32,
    /// The materials of the library that the trunk and the branches wear, as for a
    /// conifer.
    pub trunk_material: Option<MaterialId>,
    pub branch_material: Option<MaterialId>,
}

/// A shrub: stems that rise together from one foot and bend, carrying branches, the
/// branches twigs, and the twigs cards of leaves, flowers and fruits. Everything grows
/// until it meets the outline of the shrub.
#[derive(Clone, Copy, PartialEq, Debug)]
pub struct ShrubParams {
    /// Decides every random choice.
    pub seed: u32,
    /// Height of the shrub, in metres.
    pub height_m: f32,
    /// The diameter of the shrub, as a multiple of its height.
    pub spread: f32,
    /// How high the shrub is widest: 0 at the ground, 1 at its top.
    pub widest: f32,
    /// The stems that rise from the foot.
    pub stems: u32,
    /// The radius of the patch of ground that the stems rise from, in metres.
    pub foot_radius_m: f32,
    /// Radius of a stem at its foot, in metres.
    pub stem_radius_m: f32,
    /// The angle between an outer stem and the vertical where it leaves the ground, in
    /// degrees.
    pub stem_angle_deg: f32,
    /// How much the stems bend over under their weight, 0 to 1.
    pub arch: f32,
    /// How irregular the stems and branches are, 0 to 1.
    pub gnarl: f32,
    /// The branches along one stem.
    pub side_branches: u32,
    /// The twigs along one branch.
    pub twigs: u32,
    /// The foliage (`SHRUB_LEAVES`).
    pub leaf_shape: u32,
    /// The length of a leaf, of a whole compound leaf or of a needle, in centimetres.
    pub leaf_size_cm: f32,
    /// How full the foliage is, 0 to 1.
    pub density: f32,
    /// How much the leaves and twigs hang: 0 spread toward the light, 1 hanging.
    pub leaf_hang: f32,
    /// The green of the leaves, from dark (0) to light (1).
    pub tone: f32,
    /// How far the leaves have turned to their colour of autumn, 0 to 1.
    pub autumn: f32,
    /// The flowers (`FLOWER_SHAPES`) and how many twigs bear them, 0 to 1.
    pub flower_shape: u32,
    pub flowers: f32,
    /// The fruits (`FRUIT_SHAPES`) and how many twigs bear them, 0 to 1.
    pub fruit_shape: u32,
    pub fruits: f32,
    /// The colour of the grown bark, from grey brown (0) to red (1).
    pub bark_tone: f32,
    /// How deep the furrows of that bark are, 0 to 1.
    pub bark_furrows: f32,
    /// The materials of the library that the stems and the branches wear, as for a
    /// conifer.
    pub trunk_material: Option<MaterialId>,
    pub branch_material: Option<MaterialId>,
}

impl ShrubParams {
    /// A common juniper: low and spreading, its stems nearly lying before they turn up.
    pub const JUNIPER: Self = Self {
        seed: 4,
        height_m: 0.8,
        spread: 3.0,
        widest: 0.35,
        stems: 20,
        foot_radius_m: 0.15,
        stem_radius_m: 0.025,
        stem_angle_deg: 84.0,
        arch: 0.05,
        gnarl: 0.5,
        side_branches: 8,
        twigs: 3,
        leaf_shape: NEEDLE_FOLIAGE,
        leaf_size_cm: 1.2,
        density: 0.85,
        leaf_hang: 0.0,
        tone: 0.35,
        autumn: 0.0,
        flower_shape: CLUSTER_FLOWER,
        flowers: 0.0,
        fruit_shape: BLUE_BERRIES,
        fruits: 0.25,
        bark_tone: 0.3,
        bark_furrows: 0.6,
        trunk_material: None,
        branch_material: None,
    };
    /// A shrub willow: a sheaf of many straight stems with narrow leaves.
    pub const WILLOW: Self = Self {
        seed: 9,
        height_m: 3.0,
        spread: 1.05,
        widest: 0.62,
        stems: 26,
        foot_radius_m: 0.35,
        stem_radius_m: 0.03,
        stem_angle_deg: 42.0,
        arch: 0.18,
        gnarl: 0.3,
        side_branches: 5,
        twigs: 3,
        leaf_shape: WILLOW_LEAF,
        leaf_size_cm: 9.0,
        density: 0.75,
        leaf_hang: 0.35,
        tone: 0.6,
        autumn: 0.0,
        flower_shape: CATKIN_FLOWER,
        flowers: 0.12,
        fruit_shape: BLUE_BERRIES,
        fruits: 0.0,
        bark_tone: 0.25,
        bark_furrows: 0.3,
        trunk_material: None,
        branch_material: None,
    };
    /// A red osier dogwood: arched red stems, white flowers and fruits.
    pub const DOGWOOD: Self = Self {
        seed: 6,
        height_m: 2.0,
        spread: 1.3,
        widest: 0.55,
        stems: 22,
        foot_radius_m: 0.35,
        stem_radius_m: 0.018,
        stem_angle_deg: 48.0,
        arch: 0.35,
        gnarl: 0.35,
        side_branches: 4,
        twigs: 3,
        leaf_shape: DOGWOOD_LEAF,
        leaf_size_cm: 9.0,
        density: 0.5,
        leaf_hang: 0.2,
        tone: 0.45,
        autumn: 0.0,
        flower_shape: CLUSTER_FLOWER,
        flowers: 0.3,
        fruit_shape: WHITE_BERRIES,
        fruits: 0.08,
        bark_tone: 1.0,
        bark_furrows: 0.12,
        trunk_material: None,
        branch_material: None,
    };
    /// A lowbush blueberry: a small dense cushion of fine twigs.
    pub const BLUEBERRY: Self = Self {
        seed: 2,
        height_m: 0.35,
        spread: 2.3,
        widest: 0.55,
        stems: 34,
        foot_radius_m: 0.25,
        stem_radius_m: 0.005,
        stem_angle_deg: 55.0,
        arch: 0.1,
        gnarl: 0.6,
        side_branches: 3,
        twigs: 2,
        leaf_shape: BLUEBERRY_LEAF,
        leaf_size_cm: 2.2,
        density: 0.8,
        leaf_hang: 0.1,
        tone: 0.4,
        autumn: 0.0,
        flower_shape: CLUSTER_FLOWER,
        flowers: 0.0,
        fruit_shape: BLUE_BERRIES,
        fruits: 0.35,
        bark_tone: 0.65,
        bark_furrows: 0.1,
        trunk_material: None,
        branch_material: None,
    };
    /// A wild rose: arching canes with pink flowers and red hips.
    pub const ROSE: Self = Self {
        seed: 8,
        height_m: 1.2,
        spread: 1.25,
        widest: 0.6,
        stems: 18,
        foot_radius_m: 0.25,
        stem_radius_m: 0.009,
        stem_angle_deg: 36.0,
        arch: 0.4,
        gnarl: 0.3,
        side_branches: 4,
        twigs: 3,
        leaf_shape: ROSE_LEAF,
        leaf_size_cm: 9.0,
        density: 0.65,
        leaf_hang: 0.15,
        tone: 0.4,
        autumn: 0.0,
        flower_shape: ROSE_FLOWER,
        flowers: 0.3,
        fruit_shape: RED_HIPS,
        fruits: 0.08,
        bark_tone: 0.6,
        bark_furrows: 0.15,
        trunk_material: None,
        branch_material: None,
    };
    /// A staghorn sumac: a few thick forking stems, long compound leaves and red cones.
    pub const SUMAC: Self = Self {
        seed: 15,
        height_m: 3.5,
        spread: 1.0,
        widest: 0.75,
        stems: 7,
        foot_radius_m: 0.45,
        stem_radius_m: 0.07,
        stem_angle_deg: 35.0,
        arch: 0.1,
        gnarl: 0.55,
        side_branches: 4,
        twigs: 4,
        leaf_shape: SUMAC_LEAF,
        leaf_size_cm: 45.0,
        density: 0.85,
        leaf_hang: 0.25,
        tone: 0.45,
        autumn: 0.0,
        flower_shape: CLUSTER_FLOWER,
        flowers: 0.0,
        fruit_shape: RED_CONE,
        fruits: 0.3,
        bark_tone: 0.45,
        bark_furrows: 0.2,
        trunk_material: None,
        branch_material: None,
    };

    /// Every parameter, by the name that a tree file gives it, with its range. It is
    /// the only list of them.
    pub fn visit(&mut self, v: &mut dyn FnMut(&'static str, Field)) {
        use Field::{Count, Number};
        v("seed", Count(&mut self.seed, 0, u32::MAX));
        v(
            "height_m",
            Number(&mut self.height_m, MIN_SHRUB_HEIGHT_M, MAX_SHRUB_HEIGHT_M),
        );
        v("spread", Number(&mut self.spread, 0.4, 5.0));
        v("widest", Number(&mut self.widest, 0.1, 0.9));
        v("stems", Count(&mut self.stems, 1, MAX_SHRUB_STEMS));
        v("foot_radius_m", Number(&mut self.foot_radius_m, 0.0, 2.0));
        v("stem_radius_m", Number(&mut self.stem_radius_m, 0.003, 0.2));
        v(
            "stem_angle_deg",
            Number(&mut self.stem_angle_deg, 0.0, 85.0),
        );
        v("arch", Number(&mut self.arch, 0.0, 1.0));
        v("gnarl", Number(&mut self.gnarl, 0.0, 1.0));
        v(
            "side_branches",
            Count(&mut self.side_branches, 0, MAX_SHRUB_BRANCHES),
        );
        v("twigs", Count(&mut self.twigs, 1, MAX_TWIGS));
        v(
            "leaf_shape",
            Count(&mut self.leaf_shape, 0, SHRUB_LEAVES.len() as u32 - 1),
        );
        v("leaf_size_cm", Number(&mut self.leaf_size_cm, 0.5, 60.0));
        v("density", Number(&mut self.density, 0.1, 1.0));
        v("leaf_hang", Number(&mut self.leaf_hang, 0.0, 1.0));
        v("tone", Number(&mut self.tone, 0.0, 1.0));
        v("autumn", Number(&mut self.autumn, 0.0, 1.0));
        v(
            "flower_shape",
            Count(&mut self.flower_shape, 0, FLOWER_SHAPES.len() as u32 - 1),
        );
        v("flowers", Number(&mut self.flowers, 0.0, 1.0));
        v(
            "fruit_shape",
            Count(&mut self.fruit_shape, 0, FRUIT_SHAPES.len() as u32 - 1),
        );
        v("fruits", Number(&mut self.fruits, 0.0, 1.0));
        v("bark_tone", Number(&mut self.bark_tone, 0.0, 1.0));
        v("bark_furrows", Number(&mut self.bark_furrows, 0.0, 1.0));
    }

    /// Brings every value back into the range that the generator handles.
    pub fn clamped(mut self) -> Self {
        self.visit(&mut |_, field| field.clamp());
        self
    }
}

/// The parameters of a tree of any kind.
#[derive(Clone, Copy, PartialEq, Debug)]
pub enum TreeParams {
    Conifer(ConiferParams),
    Broadleaf(BroadleafParams),
    Shrub(ShrubParams),
}

pub const PRESETS: [(&str, TreeParams); 12] = [
    ("Pine", TreeParams::Conifer(ConiferParams::PINE)),
    ("Spruce", TreeParams::Conifer(ConiferParams::SPRUCE)),
    ("Fir", TreeParams::Conifer(ConiferParams::FIR)),
    ("Larch", TreeParams::Conifer(ConiferParams::LARCH)),
    ("Birch", TreeParams::Broadleaf(BroadleafParams::BIRCH)),
    ("Maple", TreeParams::Broadleaf(BroadleafParams::MAPLE)),
    ("Juniper", TreeParams::Shrub(ShrubParams::JUNIPER)),
    ("Willow", TreeParams::Shrub(ShrubParams::WILLOW)),
    ("Dogwood", TreeParams::Shrub(ShrubParams::DOGWOOD)),
    ("Blueberry", TreeParams::Shrub(ShrubParams::BLUEBERRY)),
    ("Rose", TreeParams::Shrub(ShrubParams::ROSE)),
    ("Sumac", TreeParams::Shrub(ShrubParams::SUMAC)),
];
/// Where the shrubs start in `PRESETS`: there are as many of them as there are trees.
pub const FIRST_SHRUB_PRESET: usize = 6;

impl ConiferParams {
    pub const PINE: Self = Self {
        seed: 42,
        height_m: 17.8,
        base_radius_m: 0.3,
        taper: 0.55,
        flare: 0.35,
        lean: 0.08,
        crown_start: 0.36,
        whorls: 11,
        branches_per_whorl: 5,
        branch_angle_deg: 84.0,
        branch_length: 0.3,
        crown_shape: 0.55,
        droop: 0.15,
        gnarl: 0.55,
        sprays: 6,
        spray_width: 1.1,
        density: 0.85,
        tone: 0.45,
        bark_tone: 0.75,
        bark_furrows: 0.7,
        trunk_material: None,
        branch_material: None,
    };
    pub const SPRUCE: Self = Self {
        seed: 7,
        height_m: 24.0,
        base_radius_m: 0.4,
        taper: 0.85,
        flare: 0.3,
        lean: 0.02,
        crown_start: 0.08,
        whorls: 22,
        branches_per_whorl: 7,
        branch_angle_deg: 82.0,
        branch_length: 0.2,
        crown_shape: 1.0,
        droop: 0.55,
        gnarl: 0.1,
        sprays: 7,
        spray_width: 1.0,
        density: 0.9,
        tone: 0.3,
        bark_tone: 0.4,
        bark_furrows: 0.45,
        trunk_material: None,
        branch_material: None,
    };
    pub const FIR: Self = Self {
        seed: 11,
        height_m: 21.0,
        base_radius_m: 0.35,
        taper: 0.8,
        flare: 0.25,
        lean: 0.0,
        crown_start: 0.1,
        whorls: 18,
        branches_per_whorl: 8,
        branch_angle_deg: 70.0,
        branch_length: 0.17,
        crown_shape: 1.2,
        droop: 0.2,
        gnarl: 0.08,
        sprays: 6,
        spray_width: 0.9,
        density: 0.85,
        tone: 0.22,
        bark_tone: 0.15,
        bark_furrows: 0.25,
        trunk_material: None,
        branch_material: None,
    };
    pub const LARCH: Self = Self {
        seed: 3,
        height_m: 26.0,
        base_radius_m: 0.38,
        taper: 0.75,
        flare: 0.3,
        lean: 0.06,
        crown_start: 0.25,
        whorls: 12,
        branches_per_whorl: 6,
        branch_angle_deg: 72.0,
        branch_length: 0.22,
        crown_shape: 0.9,
        droop: 0.25,
        gnarl: 0.3,
        sprays: 5,
        spray_width: 1.2,
        density: 0.6,
        tone: 0.72,
        bark_tone: 0.65,
        bark_furrows: 0.6,
        trunk_material: None,
        branch_material: None,
    };

    /// Every parameter, by the name that a tree file gives it, with its
    /// range. It is the only list of them.
    pub fn visit(&mut self, v: &mut dyn FnMut(&'static str, Field)) {
        use Field::{Count, Number};
        v("seed", Count(&mut self.seed, 0, u32::MAX));
        v(
            "height_m",
            Number(&mut self.height_m, MIN_HEIGHT_M, MAX_HEIGHT_M),
        );
        v("base_radius_m", Number(&mut self.base_radius_m, 0.03, 2.0));
        v("taper", Number(&mut self.taper, 0.0, 0.95));
        v("flare", Number(&mut self.flare, 0.0, 1.0));
        v("lean", Number(&mut self.lean, 0.0, 0.4));
        v("crown_start", Number(&mut self.crown_start, 0.0, 0.8));
        v("whorls", Count(&mut self.whorls, 3, MAX_WHORLS));
        v(
            "branches_per_whorl",
            Count(&mut self.branches_per_whorl, 2, MAX_BRANCHES),
        );
        v(
            "branch_angle_deg",
            Number(&mut self.branch_angle_deg, 20.0, 100.0),
        );
        v("branch_length", Number(&mut self.branch_length, 0.05, 0.6));
        v("crown_shape", Number(&mut self.crown_shape, 0.3, 3.0));
        v("droop", Number(&mut self.droop, 0.0, 1.0));
        v("gnarl", Number(&mut self.gnarl, 0.0, 1.0));
        v("sprays", Count(&mut self.sprays, 1, MAX_SPRAYS));
        v("spray_width", Number(&mut self.spray_width, 0.3, 2.5));
        v("density", Number(&mut self.density, 0.1, 1.0));
        v("tone", Number(&mut self.tone, 0.0, 1.0));
        v("bark_tone", Number(&mut self.bark_tone, 0.0, 1.0));
        v("bark_furrows", Number(&mut self.bark_furrows, 0.0, 1.0));
    }

    /// Brings every value back into the range that the generator handles.
    pub fn clamped(mut self) -> Self {
        self.visit(&mut |_, field| field.clamp());
        self
    }
}
impl Default for ConiferParams {
    fn default() -> Self {
        Self::PINE
    }
}

impl BroadleafParams {
    /// A silver birch in the open.
    pub const BIRCH: Self = Self {
        seed: 5,
        height_m: 15.0,
        base_radius_m: 0.21,
        taper: 0.8,
        flare: 0.25,
        lean: 0.04,
        sinuosity: 0.35,
        leader: 0.92,
        stems: 1,
        crown_start: 0.25,
        crown_width: 0.46,
        crown_widest: 0.38,
        limbs: 24,
        limb_angle_deg: 50.0,
        upward: 0.45,
        opposite: 0,
        side_branches: 10,
        twigs: 4,
        droop: 0.9,
        gnarl: 0.4,
        leaf_shape: BIRCH_LEAF,
        leaf_size_cm: 6.0,
        density: 0.8,
        leaf_hang: 0.75,
        tone: 0.45,
        autumn: 0.0,
        bark_white: 1.0,
        bark_furrows: 0.25,
        trunk_material: None,
        branch_material: None,
    };
    /// A sugar maple in the open.
    pub const MAPLE: Self = Self {
        seed: 12,
        height_m: 19.0,
        base_radius_m: 0.48,
        taper: 0.55,
        flare: 0.35,
        lean: 0.02,
        sinuosity: 0.25,
        leader: 0.35,
        stems: 1,
        crown_start: 0.26,
        crown_width: 0.82,
        crown_widest: 0.45,
        limbs: 13,
        limb_angle_deg: 62.0,
        upward: 0.5,
        opposite: 1,
        side_branches: 12,
        twigs: 4,
        droop: 0.1,
        gnarl: 0.35,
        leaf_shape: MAPLE_LEAF,
        leaf_size_cm: 13.0,
        density: 1.0,
        leaf_hang: 0.25,
        tone: 0.4,
        autumn: 0.0,
        bark_white: 0.0,
        bark_furrows: 0.7,
        trunk_material: None,
        branch_material: None,
    };

    /// Every parameter, by the name that a tree file gives it, with its range. It is
    /// the only list of them.
    pub fn visit(&mut self, v: &mut dyn FnMut(&'static str, Field)) {
        use Field::{Count, Number};
        v("seed", Count(&mut self.seed, 0, u32::MAX));
        v(
            "height_m",
            Number(&mut self.height_m, MIN_HEIGHT_M, MAX_HEIGHT_M),
        );
        v("base_radius_m", Number(&mut self.base_radius_m, 0.03, 2.0));
        v("taper", Number(&mut self.taper, 0.0, 0.95));
        v("flare", Number(&mut self.flare, 0.0, 1.0));
        v("lean", Number(&mut self.lean, 0.0, 0.4));
        v("sinuosity", Number(&mut self.sinuosity, 0.0, 1.0));
        v("leader", Number(&mut self.leader, 0.0, 1.0));
        v("stems", Count(&mut self.stems, 1, MAX_STEMS));
        v("crown_start", Number(&mut self.crown_start, 0.05, 0.8));
        v("crown_width", Number(&mut self.crown_width, 0.2, 1.3));
        v("crown_widest", Number(&mut self.crown_widest, 0.1, 0.9));
        v("limbs", Count(&mut self.limbs, 3, MAX_LIMBS));
        v(
            "limb_angle_deg",
            Number(&mut self.limb_angle_deg, 15.0, 100.0),
        );
        v("upward", Number(&mut self.upward, 0.0, 1.0));
        v("opposite", Count(&mut self.opposite, 0, 1));
        v(
            "side_branches",
            Count(&mut self.side_branches, 2, MAX_SIDE_BRANCHES),
        );
        v("twigs", Count(&mut self.twigs, 1, MAX_TWIGS));
        v("droop", Number(&mut self.droop, 0.0, 1.0));
        v("gnarl", Number(&mut self.gnarl, 0.0, 1.0));
        v(
            "leaf_shape",
            Count(&mut self.leaf_shape, 0, LEAF_SHAPES.len() as u32 - 1),
        );
        v("leaf_size_cm", Number(&mut self.leaf_size_cm, 3.0, 25.0));
        v("density", Number(&mut self.density, 0.1, 1.0));
        v("leaf_hang", Number(&mut self.leaf_hang, 0.0, 1.0));
        v("tone", Number(&mut self.tone, 0.0, 1.0));
        v("autumn", Number(&mut self.autumn, 0.0, 1.0));
        v("bark_white", Number(&mut self.bark_white, 0.0, 1.0));
        v("bark_furrows", Number(&mut self.bark_furrows, 0.0, 1.0));
    }

    /// Brings every value back into the range that the generator handles.
    pub fn clamped(mut self) -> Self {
        self.visit(&mut |_, field| field.clamp());
        self
    }
}

impl TreeParams {
    /// Every parameter of the kind of the tree, by name, with its range.
    pub fn visit(&mut self, v: &mut dyn FnMut(&'static str, Field)) {
        match self {
            Self::Conifer(tree) => tree.visit(v),
            Self::Broadleaf(tree) => tree.visit(v),
            Self::Shrub(tree) => tree.visit(v),
        }
    }

    /// Brings every value back into the range that the generator handles.
    pub fn clamped(mut self) -> Self {
        self.visit(&mut |_, field| field.clamp());
        self
    }

    pub fn height_m(&self) -> f32 {
        match self {
            Self::Conifer(tree) => tree.height_m,
            Self::Broadleaf(tree) => tree.height_m,
            Self::Shrub(tree) => tree.height_m,
        }
    }

    /// About how wide the tree is, where that can pass its height: of a shrub. Zero for
    /// the others, which their height frames.
    pub fn width_m(&self) -> f32 {
        match self {
            Self::Shrub(tree) => tree.spread * tree.height_m,
            Self::Conifer(_) | Self::Broadleaf(_) => 0.0,
        }
    }

    pub fn seed_mut(&mut self) -> &mut u32 {
        match self {
            Self::Conifer(tree) => &mut tree.seed,
            Self::Broadleaf(tree) => &mut tree.seed,
            Self::Shrub(tree) => &mut tree.seed,
        }
    }

    pub fn seed(mut self) -> u32 {
        *self.seed_mut()
    }

    /// The places of the materials of the trunk and of the branches.
    pub fn materials_mut(&mut self) -> [&mut Option<MaterialId>; 2] {
        match self {
            Self::Conifer(tree) => [&mut tree.trunk_material, &mut tree.branch_material],
            Self::Broadleaf(tree) => [&mut tree.trunk_material, &mut tree.branch_material],
            Self::Shrub(tree) => [&mut tree.trunk_material, &mut tree.branch_material],
        }
    }

    /// The materials of the trunk and of the branches.
    pub fn materials(mut self) -> [Option<MaterialId>; 2] {
        self.materials_mut().map(|worn| *worn)
    }

    /// The same tree with the materials of `other`.
    pub fn wearing(mut self, other: &Self) -> Self {
        for (worn, material) in self.materials_mut().into_iter().zip(other.materials()) {
            *worn = material;
        }
        self
    }

    /// The name of the preset that these parameters are, if they are one, whatever
    /// materials they wear.
    pub fn preset_name(&self) -> Option<&'static str> {
        PRESETS
            .iter()
            .find(|(_, preset)| preset.wearing(self) == *self)
            .map(|(name, _)| *name)
    }
}

impl Default for TreeParams {
    fn default() -> Self {
        Self::Conifer(ConiferParams::default())
    }
}
