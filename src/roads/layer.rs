//! The roads of a map, with the relief as it is without them. `TerrainMap::heights` is the
//! ground that everyone sees, roads included; the natural relief is kept beside it only
//! while there are roads. The brushes, the undo history and the files work on the natural
//! one, and the roads are laid over it again.

use super::{
    carve::{carve, Tiles},
    network::RoadNetwork,
    shape::Shape,
};
use crate::terrain::map::{DirtyRect, TerrainMap};
use glam::Vec2;
use std::sync::Arc;

#[derive(Clone, Default)]
pub struct RoadLayer {
    network: RoadNetwork,
    /// The relief without the roads, as long as `TerrainMap::heights`, or empty while there
    /// are none.
    natural: Vec<f32>,
    shape: Arc<Shape>,
}

impl RoadLayer {
    pub fn network(&self) -> &RoadNetwork {
        &self.network
    }

    /// The roads in space, over the current ground.
    pub fn shape(&self) -> &Arc<Shape> {
        &self.shape
    }

    /// Only what the roads are in space, for a map that is shown and not edited.
    pub fn shown(shape: &Arc<Shape>) -> Self {
        Self {
            shape: Arc::clone(shape),
            ..Self::default()
        }
    }

    /// The bytes that the relief without roads takes.
    pub fn bytes(&self) -> usize {
        size_of_val(&self.natural[..])
    }
}

impl TerrainMap {
    /// The relief as it is without roads.
    pub fn natural(&self) -> &[f32] {
        if self.roads.natural.is_empty() {
            &self.heights
        } else {
            &self.roads.natural
        }
    }

    /// The height that the ground has at a place without roads.
    pub fn natural_at(&self, at: Vec2) -> f32 {
        self.bilinear(self.natural(), at)
    }

    /// Changes the relief without the roads: `edit` finds it in `heights`, and returns the
    /// samples that it wrote. The roads are then laid over it. Returns the samples to
    /// refresh, which can be more: a road that rests on the ground follows it all the way
    /// to its next points.
    pub fn edit_natural(&mut self, edit: impl FnOnce(&mut Self) -> DirtyRect) -> DirtyRect {
        if self.roads.network.is_empty() {
            return edit(self);
        }
        std::mem::swap(&mut self.heights, &mut self.roads.natural);
        let edited = edit(self);
        std::mem::swap(&mut self.heights, &mut self.roads.natural);
        self.lay_roads(edited)
    }

    /// Gives the map other roads and returns the samples to refresh.
    pub fn set_roads(&mut self, network: RoadNetwork) -> DirtyRect {
        if self.roads.natural.is_empty() {
            if network.is_empty() {
                self.roads.network = network;
                return DirtyRect::EMPTY;
            }
            self.roads.natural.clone_from(&self.heights);
        }
        self.roads.network = network;
        let changed = self.lay_roads(DirtyRect::EMPTY);
        if self.roads.network.is_empty() {
            // The ground is the natural one again.
            self.roads.natural = Vec::new();
        }
        changed
    }

    /// Lays the roads over the natural relief where they changed, and within `edited`,
    /// where the relief did.
    fn lay_roads(&mut self, edited: DirtyRect) -> DirtyRect {
        let natural = std::mem::take(&mut self.roads.natural);
        let mut tiles = Tiles::new(self);
        tiles.mark_rect(edited);
        let mut shape = Shape::new(&self.roads.network, self.water_level, |at| {
            self.bilinear(&natural, at)
        });
        tiles.mark_changes(self, &self.roads.shape, &shape);
        let changed = carve(self, &natural, &shape, &tiles);
        shape.reach_ground(|at| self.height_at(at));
        self.roads.shape = Arc::new(shape);
        self.roads.natural = natural;
        changed
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{
        roads::{
            network::{Place, Style},
            shape::nearest,
        },
        terrain::{floor::Floor, map::MIN_STEP_M},
    };

    /// Hills with slopes of up to about 40 %.
    fn hills(step_m: f32) -> TerrainMap {
        let height =
            |p: Vec2| 200.0 + 25.0 * (p.x * 0.015).sin() + 20.0 * (p.y * 0.017 + p.x * 0.004).cos();
        let mut map = TerrainMap::from_fn(1_000.0, step_m, 0.0, height);
        // A finer grid than a new map can have yet.
        if step_m < MIN_STEP_M {
            (map.cells, map.step_m) = ((1_000.0 / step_m) as u32, step_m);
            let samples = map.samples();
            map.heights = (0..samples * samples)
                .map(|i| height(map.position(i % samples, i / samples)))
                .collect();
        }
        map
    }

    fn roads() -> RoadNetwork {
        let mut network = RoadNetwork::default();
        let wide = Style {
            width_m: 9.0,
            ..Style::default()
        };
        let places = [
            (-350.0, -200.0),
            (-90.0, -60.0),
            (120.0, -90.0),
            (330.0, 140.0),
        ];
        let main = network.add_road("Main", wide, &places.map(|at| Place::Ground(at.into())));
        let middle = network.road(main).expect("it was added").points[1];
        let places = [Place::Point(middle), Place::Ground((-60.0, 120.0).into())];
        network.add_road("Side", Style::default(), &places);
        let places = [(-300.0, 300.0), (-160.0, 210.0), (40.0, 260.0)];
        network.add_road(
            "Other",
            Style::default(),
            &places.map(|at| Place::Ground(at.into())),
        );
        network
    }

    /// The deck is level from edge to edge, no ground stands on it, and the ground beside it
    /// is near enough for the shoulders to reach it.
    #[test]
    fn a_road_is_level_and_lies_on_the_ground() {
        for step_m in [0.5, 1.0, 4.0, 10.0, 16.0] {
            let mut map = hills(step_m);
            map.set_roads(roads());
            let shape = map.roads.shape();
            let node = (shape.nodes.iter()).find(|node| node.is_intersection());
            let node = node.expect("a road joins another one");
            for rim in &node.rim {
                for at in [rim.at, rim.at.lerp(node.at, 0.5)] {
                    let ground = map.height_at(at);
                    assert!(ground <= node.y - 0.04, "{ground} over {}", node.y);
                    assert!(ground > node.y - 1.5, "{ground} under {}", node.y);
                }
            }
            for line in &shape.lines {
                for station in &line.stations {
                    let across = |x: f32| map.height_at(station.at + station.side() * x);
                    let half = station.section.half;
                    let stood_on = Floor::new(&map).ground(station.at);
                    assert!(
                        (stood_on - station.y).abs() < 0.05,
                        "{stood_on} on {}",
                        station.y
                    );
                    assert!(shape.cover.is_near(station.at, 0.0));
                    for i in -4..=4 {
                        let ground = across(half * i as f32 / 4.0);
                        assert!(ground <= station.y - 0.04, "{ground} over {}", station.y);
                        assert!(ground > station.y - 1.5, "{ground} under {}", station.y);
                    }
                }
            }
        }
    }

    /// Whatever was done with the roads, the relief without them is the one from before, to
    /// the bit, and the ground does not depend on the way that led to it.
    #[test]
    fn the_natural_relief_comes_back() {
        let plain = hills(4.0);
        let mut map = plain.clone();
        map.set_roads(roads());
        assert!(map.heights != plain.heights);
        assert!(map.natural() == plain.heights);
        // An edit under a road, then the same relief and roads from nothing.
        let dig = |map: &mut TerrainMap| {
            let rect = DirtyRect {
                min: glam::UVec2::new(90, 90),
                max: glam::UVec2::new(130, 125),
            };
            for z in rect.min.y..rect.max.y {
                for x in rect.min.x..rect.max.x {
                    let i = map.index(x, z);
                    map.heights[i] -= 6.0;
                }
            }
            rect
        };
        map.edit_natural(dig);
        let mut fresh = plain.clone();
        dig(&mut fresh);
        let dug = fresh.heights.clone();
        fresh.set_roads(roads());
        assert!(map.heights == fresh.heights);
        map.set_roads(RoadNetwork::default());
        assert!(map.heights == dug);
    }

    /// Far from every road the ground is the natural one.
    #[test]
    fn a_road_changes_the_ground_beside_it_only() {
        let plain = hills(4.0);
        let mut map = plain.clone();
        map.set_roads(roads());
        let lines = &map.roads.shape().lines;
        for z in (0..map.samples()).step_by(3) {
            for x in (0..map.samples()).step_by(3) {
                let p = map.position(x, z);
                let distance = (lines.iter())
                    .flat_map(|line| line.stations.windows(2))
                    .map(|pair| nearest(pair[0].at, pair[1].at, p).1)
                    .fold(f32::MAX, f32::min);
                if distance > 140.0 {
                    assert_eq!(map.height(x, z), plain.height(x, z));
                }
            }
        }
    }
}
