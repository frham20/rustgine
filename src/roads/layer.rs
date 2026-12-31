//! The roads of a map, with the relief as it is without them: see `terrain::layers`, which
//! lays them over it.

use super::{network::RoadNetwork, shape::Shape};
use std::sync::Arc;

#[derive(Clone, Default)]
pub struct RoadLayer {
    pub(crate) network: RoadNetwork,
    /// The relief without the roads, rivers dug, as long as `TerrainMap::heights`, or empty
    /// while there are none.
    pub(crate) natural: Arc<Vec<f32>>,
    pub(crate) shape: Arc<Shape>,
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

#[cfg(test)]
mod tests {
    use crate::{
        roads::network::RoadNetwork,
        terrain::map::{DirtyRect, TerrainMap},
    };
    use crate::{
        roads::{
            network::{Place, Style},
            shape::nearest,
        },
        terrain::floor::Floor,
    };
    use glam::Vec2;
    use std::sync::Arc;

    /// Hills with slopes of up to about 40 %.
    fn hills(step_m: f32) -> TerrainMap {
        let height =
            |p: Vec2| 200.0 + 25.0 * (p.x * 0.015).sin() + 20.0 * (p.y * 0.017 + p.x * 0.004).cos();
        TerrainMap::from_fn(1_000.0, step_m, 0.0, height)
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
        let main = network.add("Main", wide, &places.map(|at| Place::Ground(at.into())));
        let middle = network.path(main).expect("it was added").points[1];
        let places = [Place::Point(middle), Place::Ground((-60.0, 120.0).into())];
        network.add("Side", Style::default(), &places);
        let places = [(-300.0, 300.0), (-160.0, 210.0), (40.0, 260.0)];
        network.add(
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
        assert!(map.natural() == &plain.heights[..]);
        // An edit under a road, then the same relief and roads from nothing.
        let dig = |map: &mut TerrainMap| {
            let rect = DirtyRect {
                min: glam::UVec2::new(90, 90),
                max: glam::UVec2::new(130, 125),
            };
            for z in rect.min.y..rect.max.y {
                for x in rect.min.x..rect.max.x {
                    let i = map.index(x, z);
                    Arc::make_mut(&mut map.heights)[i] -= 6.0;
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
