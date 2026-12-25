//! Where the brush has painted layers over the ground. A square grid over the map holds,
//! for each texel, one layer and how much of the ground it covers there. Rows go along
//! +Z, each along +X, as the heights. CPU only.

use super::map::DirtyRect;
use glam::Vec2;

/// A texel covers a metre, or more on a map wider than `MAX_SIDE` metres.
const TEXEL_M: f32 = 1.0;
/// The most texels per side: 32 MB of texels.
pub const MAX_SIDE: u32 = 4096;

/// A layer by its place among all of them, then how much of the ground it covers, out
/// of 255.
pub type Texel = [u8; 2];

/// The texels per side of the paint of a map of `map_side_m` metres.
pub fn side_for(map_side_m: f32) -> u32 {
    ((map_side_m / TEXEL_M).ceil() as u32).clamp(1, MAX_SIDE)
}

#[derive(Clone, Default, PartialEq)]
pub struct Paint {
    side: u32,
    /// `side²` of them, or none while nothing was ever painted.
    texels: Vec<Texel>,
}

impl Paint {
    /// The paint of `texels`, if there are `side²` of them.
    pub fn new(side: u32, texels: Vec<Texel>) -> Option<Self> {
        let fits = (1..=MAX_SIDE).contains(&side) && texels.len() == (side as usize).pow(2);
        fits.then_some(Self { side, texels })
    }

    /// Unpainted texels over a map of `map_side_m` metres.
    pub fn blank(map_side_m: f32) -> Self {
        let side = side_for(map_side_m);
        Self {
            side,
            texels: vec![[0; 2]; (side as usize).pow(2)],
        }
    }

    pub fn is_empty(&self) -> bool {
        self.texels.is_empty()
    }

    /// Whether some of the ground is covered.
    pub fn covers_ground(&self) -> bool {
        self.texels.iter().any(|texel| texel[1] > 0)
    }

    pub fn side(&self) -> u32 {
        self.side
    }

    pub fn texels(&self) -> &[Texel] {
        &self.texels
    }

    pub fn bytes(&self) -> usize {
        self.texels.len() * size_of::<Texel>()
    }

    pub fn row_mut(&mut self, z: u32) -> &mut [Texel] {
        let side = self.side as usize;
        &mut self.texels[z as usize * side..][..side]
    }

    /// The texel that holds a place of a map of `map_side_m` metres.
    pub fn at(&self, map_side_m: f32, p: Vec2) -> Texel {
        if self.is_empty() {
            return [0; 2];
        }
        let place = (p / map_side_m + 0.5) * self.side as f32;
        let last = self.side as i64 - 1;
        let [x, z] = [place.x, place.y].map(|v| (v.floor() as i64).clamp(0, last) as usize);
        self.texels[z * self.side as usize + x]
    }

    /// Whether the automatic forest is kept off a place: it is painted mostly with a
    /// layer of `treeless`, which holds a bit for each such layer.
    pub fn keeps_trees_off(&self, map_side_m: f32, treeless: u32, p: Vec2) -> bool {
        let [layer, cover] = self.at(map_side_m, p);
        cover >= 128 && treeless & (1 << layer) != 0
    }

    /// The texels of `rect`, row by row.
    pub fn read(&self, rect: DirtyRect) -> Vec<Texel> {
        let width = (rect.max.x - rect.min.x) as usize;
        let mut texels = Vec::with_capacity(width * (rect.max.y - rect.min.y) as usize);
        for z in rect.min.y..rect.max.y {
            let start = z as usize * self.side as usize + rect.min.x as usize;
            texels.extend_from_slice(&self.texels[start..start + width]);
        }
        texels
    }

    /// Writes what `read` gave.
    pub fn write(&mut self, rect: DirtyRect, texels: &[Texel]) {
        let width = (rect.max.x - rect.min.x) as usize;
        for (z, row) in (rect.min.y..).zip(texels.chunks_exact(width)) {
            let start = z as usize * self.side as usize + rect.min.x as usize;
            self.texels[start..start + width].copy_from_slice(row);
        }
    }

    /// Follows the texels of `rect` of `other`, which may have others in all.
    pub fn follow(&mut self, other: &Self, rect: DirtyRect) {
        if self.side != other.side || self.texels.len() != other.texels.len() {
            self.clone_from(other);
        } else {
            self.write(rect, &other.read(rect));
        }
    }

    /// Takes the paint of a layer away, everywhere.
    pub fn clear_layer(&mut self, layer: usize) {
        for texel in &mut self.texels {
            if usize::from(texel[0]) == layer {
                *texel = [0; 2];
            }
        }
    }
}
