//! The trees that the owner places by hand, and the areas where the automatic
//! forest is erased. Both live on the map plane, in world metres, so the trees
//! follow the ground when it is sculpted and keep their place when the map is
//! swapped by undo and redo. Nothing here touches Direct3D.
//!
//! Erasing is a list of discs rather than a mask: the list does not depend on the
//! size or the spacing of the map, it is small and exact to save and to undo, and
//! the forest scatterer only has to test the discs that touch a tile.

use glam::Vec2;

/// The most trees that can be placed. The instance buffer, the culling and the
/// undo history all grow with this.
pub const MAX_PLACED: usize = 200_000;
/// The most erased discs. The eraser merges what it can, so a long stroke stays
/// well below this.
pub const MAX_ERASED: usize = 4_096;
/// The range of heights of a placed tree, in metres.
pub const MIN_HEIGHT_M: f32 = 3.0;
pub const MAX_HEIGHT_M: f32 = 60.0;

/// `scenery.hlsl` derives the turn, the width and the shade of a tree from
/// `frac(height * SEED_SCALE)`.
const SEED_SCALE: f32 = 13.198;

/// The `species` of a tree that the biome picks, by its densities, from where the
/// tree stands. It is also what a tree reads as when its species is no longer in
/// the biome.
pub const ANY_SPECIES: u8 = u8::MAX;

/// A tree: where it stands on the map plane, and its height in metres. The
/// fraction of the height that the shader reads as a seed, see `with_seed`, gives
/// its turn and its look.
#[derive(Clone, Copy, PartialEq, Debug)]
pub struct PlacedTree {
    pub position: Vec2,
    pub height: f32,
    /// Its tree: the slot of its biome times `MAX_TREES`, plus its place in that biome, or
    /// `ANY_SPECIES`.
    pub species: u8,
}

impl PlacedTree {
    /// A tree of about `height` metres whose turn and look are those of `seed`,
    /// in `0..1`. The height moves by less than 8 cm.
    pub fn with_seed(position: Vec2, height: f32, seed: f32, species: u8) -> Self {
        let height = height.clamp(MIN_HEIGHT_M, MAX_HEIGHT_M);
        let height = ((height * SEED_SCALE).floor() + seed.clamp(0.0, 0.999)) / SEED_SCALE;
        Self {
            position,
            height,
            species,
        }
    }
}

/// A disc where the automatic forest does not grow.
#[derive(Clone, Copy, PartialEq, Debug)]
pub struct ErasedDisc {
    pub center: Vec2,
    pub radius: f32,
}

impl ErasedDisc {
    pub fn covers(self, p: Vec2) -> bool {
        self.center.distance_squared(p) <= self.radius * self.radius
    }
}

/// A rectangle of the map plane, in world metres.
#[derive(Clone, Copy, PartialEq, Debug)]
pub struct Area {
    pub min: Vec2,
    pub max: Vec2,
}

impl Area {
    pub fn around(center: Vec2, radius: f32) -> Self {
        Self {
            min: center - Vec2::splat(radius),
            max: center + Vec2::splat(radius),
        }
    }

    pub fn union(self, other: Self) -> Self {
        Self {
            min: self.min.min(other.min),
            max: self.max.max(other.max),
        }
    }
}

/// Every placed tree and every erased disc of a map.
#[derive(Clone, Default, PartialEq, Debug)]
pub struct TreeLayer {
    pub placed: Vec<PlacedTree>,
    pub erased: Vec<ErasedDisc>,
}

impl TreeLayer {
    pub fn is_empty(&self) -> bool {
        self.placed.is_empty() && self.erased.is_empty()
    }

    /// The bytes that a copy of the layer takes.
    pub fn bytes(&self) -> usize {
        size_of_val(&self.placed[..]) + size_of_val(&self.erased[..])
    }

    /// Deletes the placed trees under a disc and hides the automatic forest
    /// there. `hide` is false for the steps of a stroke between two discs. Returns
    /// whether anything changed.
    pub fn erase(&mut self, center: Vec2, radius: f32, hide: bool) -> bool {
        let before = self.placed.len();
        let r2 = radius * radius;
        self.placed
            .retain(|tree| tree.position.distance_squared(center) > r2);
        let mut changed = self.placed.len() != before;
        let inside = |d: &ErasedDisc| d.center.distance(center) + radius <= d.radius + 0.01;
        if hide && !self.erased.iter().any(inside) {
            // Discs that the new one swallows are no longer needed.
            let count = self.erased.len();
            self.erased
                .retain(|d| center.distance(d.center) + d.radius > radius);
            changed |= self.erased.len() != count;
            if self.erased.len() < MAX_ERASED {
                self.erased.push(ErasedDisc { center, radius });
                changed = true;
            }
        }
        changed
    }
}
