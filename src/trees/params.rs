//! The parameters of a conifer. The same parameters and the same seed always
//! grow the same tree.

use crate::ecs::id::MaterialId;

/// The height range of a tree, in metres, as for the trees placed on the map.
pub const MIN_HEIGHT_M: f32 = 3.0;
pub const MAX_HEIGHT_M: f32 = 60.0;
pub const MAX_WHORLS: u32 = 40;
pub const MAX_BRANCHES: u32 = 12;
pub const MAX_SPRAYS: u32 = 14;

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

pub const PRESETS: [(&str, ConiferParams); 4] = [
    ("Pine", ConiferParams::PINE),
    ("Spruce", ConiferParams::SPRUCE),
    ("Fir", ConiferParams::FIR),
    ("Larch", ConiferParams::LARCH),
];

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

    /// The materials of the trunk and of the branches.
    pub fn materials(&self) -> [Option<MaterialId>; 2] {
        [self.trunk_material, self.branch_material]
    }

    /// The same tree with the materials of `other`.
    pub fn wearing(mut self, other: &Self) -> Self {
        [self.trunk_material, self.branch_material] = other.materials();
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

    /// Brings every value back into the range that the generator handles.
    pub fn clamped(mut self) -> Self {
        self.visit(&mut |_, field| match field {
            Field::Number(value, min, max) => *value = value.clamp(min, max),
            Field::Count(value, min, max) => *value = (*value).clamp(min, max),
        });
        self
    }
}
impl Default for ConiferParams {
    fn default() -> Self {
        Self::PINE
    }
}
