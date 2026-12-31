//! The rivers of a map, with the relief as it is without them: see `terrain::layers`, which
//! lays them and the roads over it.

use super::{network::RiverNetwork, shape::Shape};
use std::sync::Arc;

#[derive(Clone, Default)]
pub struct RiverLayer {
    pub(crate) network: RiverNetwork,
    /// The relief without the rivers and the roads, or empty while there are no rivers.
    pub(crate) natural: Arc<Vec<f32>>,
    pub(crate) shape: Arc<Shape>,
}

impl RiverLayer {
    pub fn network(&self) -> &RiverNetwork {
        &self.network
    }

    /// The rivers in space, over the natural relief.
    pub fn shape(&self) -> &Arc<Shape> {
        &self.shape
    }

    /// Only what the rivers are in space, for a map that is shown and not edited.
    pub fn shown(shape: &Arc<Shape>) -> Self {
        Self {
            shape: Arc::clone(shape),
            ..Self::default()
        }
    }

    /// The bytes that the relief without rivers takes.
    pub fn bytes(&self) -> usize {
        size_of_val(&self.natural[..])
    }
}

#[cfg(test)]
mod tests {
    use crate::{
        rivers::network::{Height, RiverNetwork, Style},
        roads::network::RoadNetwork,
        splines::network::Place,
        terrain::map::{DirtyRect, TerrainMap},
    };
    use glam::{UVec2, Vec2};
    use std::sync::Arc;

    fn line(network: &mut RiverNetwork, from: (f32, f32), to: (f32, f32)) {
        let ends = [from, to].map(|at| Place::Ground(Vec2::from(at)));
        network.add("River", Style::default(), &ends);
    }

    /// Whatever was done with the rivers and the roads over them, the relief without them is
    /// the one from before, and the ground does not depend on the way that led to it.
    #[test]
    fn rivers_leave_the_natural_relief() {
        let plain = TerrainMap::from_fn(1_000.0, 4.0, 0.0, |p| {
            200.0 + 15.0 * (p.x * 0.015).sin() + 0.05 * p.y
        });
        let mut rivers = RiverNetwork::default();
        line(&mut rivers, (-200.0, -350.0), (40.0, 300.0));
        let mut roads = RoadNetwork::default();
        let ends = [(-300.0, 0.0), (300.0, 40.0)].map(|at| Place::Ground(Vec2::from(at)));
        roads.add("Road", Default::default(), &ends);
        let mut map = plain.clone();
        map.set_roads(roads.clone());
        map.set_rivers(rivers.clone());
        assert!(map.natural() == &plain.heights[..]);
        assert!(map.bedded_shared() != &plain.heights);
        // An edit of the natural relief under the river, then the same from nothing.
        let dig = |map: &mut TerrainMap| {
            let rect = DirtyRect {
                min: UVec2::new(90, 120),
                max: UVec2::new(130, 140),
            };
            for z in rect.min.y..rect.max.y {
                for x in rect.min.x..rect.max.x {
                    let i = map.index(x, z);
                    Arc::make_mut(&mut map.heights)[i] += 6.0;
                }
            }
            rect
        };
        map.edit_natural(dig);
        let mut fresh = plain.clone();
        dig(&mut fresh);
        let dug = fresh.heights.clone();
        fresh.set_rivers(rivers);
        fresh.set_roads(roads);
        assert!(map.heights == fresh.heights);
        map.set_rivers(RiverNetwork::default());
        map.set_roads(RoadNetwork::default());
        assert!(map.heights == dug);
    }

    /// A river opens a hill that it goes through, and leaves the walls of a gorge that it
    /// lies in.
    #[test]
    fn a_river_cuts_what_is_in_its_way_only() {
        // A gorge along z whose walls rise at 1.2.
        let gorge = |p: Vec2| 100.0 + 1.2 * (p.x.abs() - 12.0).max(0.0) - 0.01 * p.y;
        let mut map = TerrainMap::from_fn(1_000.0, 2.0, 0.0, gorge);
        let mut rivers = RiverNetwork::default();
        line(&mut rivers, (0.0, -300.0), (0.0, 300.0));
        map.set_rivers(rivers);
        for x in [-35.0, -25.0, 25.0, 35.0] {
            let at = Vec2::new(x, 0.0);
            let cut = map.natural_at(at) - map.height_at(at);
            assert!(cut < 1.5, "the wall at {x} lost {cut}");
        }
        // A ridge across the way of a river whose level is set at both ends.
        let ridge = |p: Vec2| 100.0 + (30.0 - 0.3 * p.y.abs()).max(0.0);
        let mut map = TerrainMap::from_fn(1_000.0, 2.0, 0.0, ridge);
        let mut rivers = RiverNetwork::default();
        line(&mut rivers, (0.0, -300.0), (0.0, 300.0));
        let ends: Vec<_> = rivers.paths()[0].points.clone();
        for (point, level) in ends.into_iter().zip([99.0, 98.0]) {
            rivers.point_mut(point).expect("it is there").height = Height::Fixed(level);
        }
        map.set_rivers(rivers);
        assert!(map.height_at(Vec2::ZERO) < 99.0);
        // The sides of the cut slope up to the ridge.
        let side = map.height_at(Vec2::new(20.0, 0.0));
        assert!(side < map.natural_at(Vec2::ZERO) - 10.0, "{side}");
    }
}
