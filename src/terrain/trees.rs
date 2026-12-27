//! The trees that the owner places by hand, and the areas where the automatic
//! forest is erased. Both live on the map plane, in world metres, so the trees
//! follow the ground when it is sculpted and keep their place when the map is
//! swapped by undo and redo. Nothing here touches Direct3D.
//!
//! Erasing is a list of discs rather than a mask: the list does not depend on the
//! size or the spacing of the map, it is small and exact to save and to undo, and
//! the forest scatterer only has to test the discs that touch a tile.

use crate::biomes::biome::MAX_TREES;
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

/// The `species` of a tree that the biome picks, by its densities, from where the
/// tree stands. It is also what a tree reads as when its species is no longer in
/// the biome.
pub const ANY_SPECIES: u8 = u8::MAX;

/// The height that a tree planted now is given. Nothing draws by it: a model takes a
/// scale of its range. The files of a map still hold a height for each placed tree.
const PLANTED_HEIGHT_M: f32 = 16.0;

/// A tree: where it stands on the map plane, and which of the biomes' it is.
#[derive(Clone, Copy, PartialEq, Debug)]
pub struct PlacedTree {
    pub position: Vec2,
    /// What the files of a map hold, see `PLANTED_HEIGHT_M`.
    pub height: f32,
    /// Its tree: the slot of its biome times `MAX_TREES`, plus its place in that biome, or
    /// `ANY_SPECIES`.
    pub species: u8,
}

impl PlacedTree {
    pub fn new(position: Vec2, species: u8) -> Self {
        Self {
            position,
            height: PLANTED_HEIGHT_M,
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

    /// Follows entries that a map's biomes no longer read: `left_out` has a bit for each
    /// of them, by the slot of the biome. Their placed trees go, and those of the entries
    /// after them keep their model.
    pub fn leave_out(&mut self, left_out: &[u8]) {
        self.placed.retain_mut(|tree| {
            if tree.species == ANY_SPECIES {
                return true;
            }
            let slot = usize::from(tree.species) / MAX_TREES;
            let at = tree.species % MAX_TREES as u8;
            let Some(&gone) = left_out.get(slot) else {
                return true;
            };
            if gone & (1 << at) != 0 {
                return false;
            }
            tree.species -= (gone & ((1 << at) - 1)).count_ones() as u8;
            true
        });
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

#[cfg(test)]
mod tests {
    use super::*;

    /// The placed trees of an entry that was left out go with it, and those of the
    /// entries after it move down to their model.
    #[test]
    fn placed_trees_follow_the_entries_left_out() {
        let slot = MAX_TREES as u8;
        let mut layer = TreeLayer {
            placed: [0, 1, 2, ANY_SPECIES, slot, slot + 2]
                .map(|species| PlacedTree::new(Vec2::ZERO, species))
                .to_vec(),
            erased: Vec::new(),
        };
        layer.leave_out(&[0b010, 0b001]);
        let kept: Vec<u8> = layer.placed.iter().map(|tree| tree.species).collect();
        assert_eq!(kept, [0, 1, ANY_SPECIES, slot + 1]);
    }
}
