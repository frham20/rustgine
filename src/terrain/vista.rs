//! The vista: what lies beyond the edge of a map. It is part of the map, kept in
//! its file, and read by the surroundings that the renderer draws.

use glam::Vec2;

#[derive(Clone, Copy, Default, PartialEq, Eq, Debug)]
pub enum VistaKind {
    /// Ranges that rise from the edge to peaks in the distance. What a file
    /// without a vista has, as every map had before the sea was the default.
    Mountains,
    /// Low rolling ground.
    Hills,
    /// A plain at the mean elevation of the edge, almost level.
    Flat,
    /// A sheet of water. The generator lets the map fall under it near its edge.
    #[default]
    Water,
}

impl VistaKind {
    pub const ALL: [(Self, &'static str); 4] = [
        (Self::Mountains, "Mountains"),
        (Self::Hills, "Hills"),
        (Self::Flat, "Flat"),
        (Self::Water, "Water"),
    ];

    #[cfg(test)]
    pub fn to_bits(self) -> u32 {
        self as u32
    }

    pub fn from_bits(bits: u32) -> Option<Self> {
        Self::ALL.get(bits as usize).map(|&(kind, _)| kind)
    }
}

/// Settings of the vista. The defaults are the ranges that maps always had.
#[derive(Clone, Copy, PartialEq, Debug)]
pub struct VistaParams {
    pub kind: VistaKind,
    /// Moves the noise: another landscape of the same kind. 0 is the original.
    pub seed: u32,
    /// Multiplies the relief, from nearly flat to twice the usual.
    pub height: f32,
    /// Multiplies the size of the features.
    pub scale: f32,
    /// Multiplies the small irregularities of the ground.
    pub roughness: f32,
    /// Multiplies the distance over which the edge of the map joins the vista.
    pub blend: f32,
    /// Elevation of the lowest ground of the land vistas above the water level.
    pub foot_m: f32,
    /// Depth of the outer water under the water level.
    pub depth_m: f32,
    /// Width of the band where the map itself falls under the water, which the
    /// generator applies.
    pub shore_m: f32,
}

impl VistaParams {
    pub const HEIGHT: (f32, f32) = (0.1, 2.5);
    pub const SCALE: (f32, f32) = (0.4, 3.0);
    pub const ROUGHNESS: (f32, f32) = (0.0, 2.0);
    pub const BLEND: (f32, f32) = (0.4, 4.0);
    pub const FOOT_M: (f32, f32) = (0.0, 200.0);
    pub const DEPTH_M: (f32, f32) = (10.0, 400.0);
    pub const SHORE_M: (f32, f32) = (100.0, 3_000.0);

    /// The same settings with every value inside its range, for what a file or
    /// a script may hold.
    pub fn clamped(mut self) -> Self {
        let fit = |v: f32, (lo, hi): (f32, f32), default: f32| {
            if v.is_finite() {
                v.clamp(lo, hi)
            } else {
                default
            }
        };
        let d = Self::default();
        self.height = fit(self.height, Self::HEIGHT, d.height);
        self.scale = fit(self.scale, Self::SCALE, d.scale);
        self.roughness = fit(self.roughness, Self::ROUGHNESS, d.roughness);
        self.blend = fit(self.blend, Self::BLEND, d.blend);
        self.foot_m = fit(self.foot_m, Self::FOOT_M, d.foot_m);
        self.depth_m = fit(self.depth_m, Self::DEPTH_M, d.depth_m);
        self.shore_m = fit(self.shore_m, Self::SHORE_M, d.shore_m);
        self
    }

    /// Where the noise of this vista is shifted to, in metres. The original
    /// landscape, seed 0, is not shifted.
    pub fn offset(&self) -> Vec2 {
        if self.seed == 0 {
            return Vec2::ZERO;
        }
        let h = super::math::mix(self.seed ^ 0x51ed_270b);
        let g = super::math::mix(h ^ 0x9e37_79b9);
        Vec2::new((h >> 8) as f32, (g >> 8) as f32) / 16_777_216.0 * 400_000.0
    }
}

impl VistaParams {
    /// The vista that maps had before the sea became the default: a file that
    /// holds none has this one.
    pub fn mountains() -> Self {
        Self {
            kind: VistaKind::Mountains,
            ..Self::default()
        }
    }
}

impl Default for VistaParams {
    fn default() -> Self {
        Self {
            kind: VistaKind::Water,
            seed: 0,
            height: 1.0,
            scale: 1.0,
            roughness: 1.0,
            blend: 1.0,
            foot_m: 10.0,
            depth_m: 60.0,
            shore_m: 700.0,
        }
    }
}
