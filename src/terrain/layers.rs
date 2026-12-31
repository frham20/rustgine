//! The relief of a map in layers. What the brushes, the undo history and the files work on
//! is the natural relief. The channels of the rivers are dug from it, then the roads are
//! carved over that, and `TerrainMap::heights` is the ground that everyone sees. Each of the
//! two lower layers is kept only while there is something above it, as a copy of the
//! heights.
//!
//! The water follows the relief with the rivers and without the roads (`bedded`): a road
//! neither dams a river nor drains a lake.

use super::map::{DirtyRect, TerrainMap};
use crate::{
    rivers::{self, network::RiverNetwork},
    roads::{self, network::RoadNetwork},
    splines::tiles::Tiles,
};
use glam::Vec2;
use rayon::prelude::*;
use std::sync::Arc;

impl TerrainMap {
    /// The relief as it is without rivers and roads.
    pub fn natural(&self) -> &[f32] {
        self.natural_shared()
    }

    /// `natural`, for a thread that keeps it while the map is edited.
    pub fn natural_shared(&self) -> &Arc<Vec<f32>> {
        if self.courses.natural.is_empty() {
            self.bedded_shared()
        } else {
            &self.courses.natural
        }
    }

    /// The relief with the channels of the rivers and without the roads.
    pub fn bedded_shared(&self) -> &Arc<Vec<f32>> {
        if self.roads.natural.is_empty() {
            &self.heights
        } else {
            &self.roads.natural
        }
    }

    /// The height that the ground has at a place without rivers and roads.
    pub fn natural_at(&self, at: Vec2) -> f32 {
        self.bilinear(self.natural(), at)
    }

    /// Changes the natural relief: `edit` finds it in `heights`, and returns the samples
    /// that it wrote. The rivers and the roads are then laid over it. Returns the samples to
    /// refresh, which can be more: a river or a road that rests on the ground follows it all
    /// the way to its next points.
    pub fn edit_natural(&mut self, edit: impl FnOnce(&mut Self) -> DirtyRect) -> DirtyRect {
        if !self.courses.network.is_empty() {
            std::mem::swap(&mut self.heights, &mut self.courses.natural);
            let edited = edit(self);
            std::mem::swap(&mut self.heights, &mut self.courses.natural);
            let (tiles, changed) = self.lay_rivers(edited);
            return if self.roads.network.is_empty() {
                changed
            } else {
                changed.union(self.lay_roads(tiles))
            };
        }
        if self.roads.network.is_empty() {
            return edit(self);
        }
        std::mem::swap(&mut self.heights, &mut self.roads.natural);
        let edited = edit(self);
        std::mem::swap(&mut self.heights, &mut self.roads.natural);
        let mut tiles = Tiles::new(self);
        tiles.mark_rect(edited);
        self.lay_roads(tiles)
    }

    /// Gives the map other rivers and returns the samples to refresh.
    pub fn set_rivers(&mut self, network: RiverNetwork) -> DirtyRect {
        if self.courses.natural.is_empty() {
            if network.is_empty() {
                self.courses.network = network;
                return DirtyRect::EMPTY;
            }
            // The channels are dug into a copy, made here on all the threads.
            let natural = Arc::clone(self.bedded_shared());
            let copy = Arc::new(natural.par_iter().copied().collect());
            if self.roads.natural.is_empty() {
                self.heights = copy;
            } else {
                self.roads.natural = copy;
            }
            self.courses.natural = natural;
        }
        self.courses.network = network;
        let (tiles, mut changed) = self.lay_rivers(DirtyRect::EMPTY);
        if self.courses.network.is_empty() {
            // The ground is the natural one again.
            self.courses.natural = Arc::default();
        }
        if !self.roads.network.is_empty() {
            changed = changed.union(self.lay_roads(tiles));
        }
        changed
    }

    /// Gives the map other roads and returns the samples to refresh.
    pub fn set_roads(&mut self, network: RoadNetwork) -> DirtyRect {
        if self.roads.natural.is_empty() {
            if network.is_empty() {
                self.roads.network = network;
                return DirtyRect::EMPTY;
            }
            // The roads are carved into a copy, made here on all the threads.
            self.roads.natural = Arc::clone(&self.heights);
            self.heights = Arc::new(self.heights.par_iter().copied().collect());
        }
        self.roads.network = network;
        let tiles = Tiles::new(self);
        let changed = self.lay_roads(tiles);
        if self.roads.network.is_empty() {
            // The ground is that of the rivers again.
            self.roads.natural = Arc::default();
        }
        changed
    }

    /// Digs the rivers into the relief under the roads where they changed, and within
    /// `edited`, where the natural relief did. Returns the tiles that were written, and the
    /// box that holds them.
    fn lay_rivers(&mut self, edited: DirtyRect) -> (Tiles, DirtyRect) {
        let natural = std::mem::take(&mut self.courses.natural);
        let mut tiles = Tiles::new(self);
        tiles.mark_rect(edited);
        let shape = rivers::shape::Shape::new(&self.courses.network, self.water_level, |at| {
            self.bilinear(&natural, at)
        });
        rivers::carve::mark_changes(&mut tiles, self, &self.courses.shape, &shape);
        let under_roads_are_heights = self.roads.natural.is_empty();
        let mut under_roads = std::mem::take(if under_roads_are_heights {
            &mut self.heights
        } else {
            &mut self.roads.natural
        });
        let heights: &mut Vec<f32> = Arc::make_mut(&mut under_roads);
        let changed = rivers::carve::carve(self, heights, &natural, &shape, &tiles);
        if under_roads_are_heights {
            self.heights = under_roads;
        } else {
            self.roads.natural = under_roads;
        }
        self.courses.shape = Arc::new(shape);
        self.courses.natural = natural;
        (tiles, changed)
    }

    /// Lays the roads where they changed, and in the `tiles` where the relief under them did.
    fn lay_roads(&mut self, mut tiles: Tiles) -> DirtyRect {
        let bedded = std::mem::take(&mut self.roads.natural);
        // The points of the roads rest on the ground as it is without rivers too: a road
        // does not dip into a channel that it crosses.
        let ground = if self.courses.natural.is_empty() {
            &bedded
        } else {
            &self.courses.natural
        };
        let mut shape = roads::shape::Shape::new(&self.roads.network, self.water_level, |at| {
            self.bilinear(ground, at)
        });
        roads::carve::mark_changes(&mut tiles, self, &self.roads.shape, &shape);
        let changed = roads::carve::carve(self, &bedded, &shape, &tiles);
        shape.reach_ground(|at| self.height_at(at));
        self.roads.shape = Arc::new(shape);
        self.roads.natural = bedded;
        changed
    }
}
