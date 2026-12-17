//! The parameters of a conifer. The same parameters and the same seed always
//! grow the same tree.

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
    };

    /// Brings every value back into the range that the generator handles.
    pub fn clamped(mut self) -> Self {
        self.height_m = self.height_m.clamp(MIN_HEIGHT_M, MAX_HEIGHT_M);
        self.base_radius_m = self.base_radius_m.clamp(0.03, 2.0);
        self.taper = self.taper.clamp(0.0, 0.95);
        self.flare = self.flare.clamp(0.0, 1.0);
        self.lean = self.lean.clamp(0.0, 0.4);
        self.crown_start = self.crown_start.clamp(0.0, 0.8);
        self.whorls = self.whorls.clamp(3, MAX_WHORLS);
        self.branches_per_whorl = self.branches_per_whorl.clamp(2, MAX_BRANCHES);
        self.branch_angle_deg = self.branch_angle_deg.clamp(20.0, 100.0);
        self.branch_length = self.branch_length.clamp(0.05, 0.6);
        self.crown_shape = self.crown_shape.clamp(0.3, 3.0);
        self.droop = self.droop.clamp(0.0, 1.0);
        self.gnarl = self.gnarl.clamp(0.0, 1.0);
        self.sprays = self.sprays.clamp(1, MAX_SPRAYS);
        self.spray_width = self.spray_width.clamp(0.3, 2.5);
        self.density = self.density.clamp(0.1, 1.0);
        self.tone = self.tone.clamp(0.0, 1.0);
        self
    }
}

impl Default for ConiferParams {
    fn default() -> Self {
        Self::PINE
    }
}
