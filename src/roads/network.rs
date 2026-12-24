//! The roads as data: points on the map plane, and roads that go from point to
//! point. Two roads are connected where they share a point, so that their ends
//! cannot drift apart.

use glam::Vec2;
use std::collections::BTreeMap;

/// The width of the deck, in metres.
pub const WIDTH_M: (f32, f32) = (3.0, 30.0);
/// The strip on each side of the deck, which goes down into the ground.
pub const SHOULDER_M: (f32, f32) = (0.5, 5.0);
/// The rise over the run of the ground that is cut or filled beside a road.
pub const SLOPE: (f32, f32) = (0.2, 2.0);
/// The elevations that a point can be given.
pub const HEIGHT_M: (f32, f32) = (-1_000.0, 5_000.0);
/// The most points and roads of a map, which bound what a file can ask for.
pub const MAX_POINTS: usize = 20_000;
pub const MAX_ROADS: usize = 2_000;
pub const MAX_NAME_BYTES: usize = 64;

#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Debug)]
pub struct PointId(pub u32);

#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Debug)]
pub struct RoadId(pub u32);

/// How high a point of a road is.
#[derive(Clone, Copy, PartialEq, Debug)]
pub enum Height {
    /// On the ground as it is without roads, and out of the water.
    Auto,
    /// At this elevation, whatever the ground.
    Fixed(f32),
}

#[derive(Clone, Copy, PartialEq, Debug)]
pub struct Point {
    pub position: Vec2,
    pub height: Height,
}

/// Where a road can go: a place on the ground, or something to connect to.
#[derive(Clone, Copy, PartialEq, Debug)]
pub enum Place {
    Ground(Vec2),
    Point(PointId),
    /// On a road, between the point `span` of the road and the next one, `s` metres from its
    /// start and at the height `y`.
    Curve {
        road: RoadId,
        span: usize,
        s: f32,
        position: Vec2,
        y: f32,
    },
}

#[derive(Clone, Copy, PartialEq, Eq, Default, Debug)]
pub enum Surface {
    #[default]
    Asphalt = 0,
    Gravel = 1,
    Dirt = 2,
}

impl Surface {
    pub const ALL: [(Self, &'static str); 3] = [
        (Self::Asphalt, "Asphalt"),
        (Self::Gravel, "Gravel"),
        (Self::Dirt, "Dirt"),
    ];
}

/// What a road looks like from one end to the other.
#[derive(Clone, Copy, PartialEq, Debug)]
pub struct Style {
    pub width_m: f32,
    pub shoulder_m: f32,
    pub slope: f32,
    pub surface: Surface,
}

impl Default for Style {
    fn default() -> Self {
        Self {
            width_m: 6.0,
            shoulder_m: 1.0,
            slope: 0.6,
            surface: Surface::default(),
        }
    }
}

impl Style {
    pub fn clamped(self) -> Self {
        let within = |value: f32, (min, max): (f32, f32)| value.clamp(min, max);
        Self {
            width_m: within(self.width_m, WIDTH_M),
            shoulder_m: within(self.shoulder_m, SHOULDER_M),
            slope: within(self.slope, SLOPE),
            surface: self.surface,
        }
    }
}

#[derive(Clone, PartialEq, Debug)]
pub struct Road {
    pub id: RoadId,
    pub name: String,
    pub style: Style,
    /// From one end to the other. The same point at both ends closes the road.
    pub points: Vec<PointId>,
}

/// The roads of a map and their points. Every point belongs to at least one road,
/// and no road has the same point twice in a row.
#[derive(Clone, PartialEq, Default, Debug)]
pub struct RoadNetwork {
    points: BTreeMap<PointId, Point>,
    roads: Vec<Road>,
    /// The number of the next point or road, which no other one has had.
    next: u32,
}

impl RoadNetwork {
    pub fn is_empty(&self) -> bool {
        self.roads.is_empty()
    }

    pub fn roads(&self) -> &[Road] {
        &self.roads
    }

    pub fn points(&self) -> &BTreeMap<PointId, Point> {
        &self.points
    }

    pub fn road(&self, id: RoadId) -> Option<&Road> {
        self.roads.iter().find(|road| road.id == id)
    }

    /// The bytes that a copy of the network takes, more or less.
    pub fn bytes(&self) -> usize {
        self.points.len() * (size_of::<(PointId, Point)>() + 8)
            + self
                .roads
                .iter()
                .map(|road| size_of::<Road>() + size_of_val(&road.points[..]) + road.name.len())
                .sum::<usize>()
    }

    fn take_number(&mut self) -> u32 {
        self.next += 1;
        self.next
    }

    /// Adds a road through these places.
    pub fn add_road(&mut self, name: &str, style: Style, places: &[Place]) -> RoadId {
        // Two places can be on one road: the one further along it goes in first, so that the
        // other keeps its span.
        let along = |place: &Place| match place {
            Place::Curve { s, .. } => *s,
            _ => 0.0,
        };
        let mut order: Vec<usize> = (0..places.len()).collect();
        order.sort_by(|&a, &b| along(&places[b]).total_cmp(&along(&places[a])));
        let mut points = vec![PointId(0); places.len()];
        for at in order {
            points[at] = self.point_at(places[at]);
        }
        let id = RoadId(self.take_number());
        self.roads.push(Road {
            id,
            name: name.to_owned(),
            style,
            points,
        });
        self.tidy();
        id
    }

    /// Makes a road longer, from its start or from its end.
    pub fn extend(&mut self, id: RoadId, from_start: bool, place: Place) {
        let point = self.point_at(place);
        if let Some(road) = self.road_mut(id) {
            let at = if from_start { 0 } else { road.points.len() };
            road.points.insert(at, point);
        }
        self.tidy();
    }

    /// The point at a place, which is added there if there is none.
    pub fn point_at(&mut self, place: Place) -> PointId {
        let (position, height, on) = match place {
            Place::Point(id) if self.points.contains_key(&id) => return id,
            // It is gone, which nothing that was just seen is.
            Place::Point(_) => (Vec2::ZERO, Height::Auto, None),
            Place::Ground(position) => (position, Height::Auto, None),
            Place::Curve {
                road,
                span,
                position,
                y,
                ..
            } => {
                let ends = self
                    .road(road)
                    .and_then(|road| road.points.get(span..span + 2));
                // Between two points on the ground the road can only follow it better.
                let rests = ends.is_none_or(|ends| {
                    (ends.iter()).all(|end| self.points[end].height == Height::Auto)
                });
                let height = if rests {
                    Height::Auto
                } else {
                    Height::Fixed(y)
                };
                (position, height, ends.is_some().then_some((road, span)))
            }
        };
        let id = PointId(self.take_number());
        self.points.insert(id, Point { position, height });
        if let Some((road, span)) = on {
            if let Some(road) = self.road_mut(road) {
                road.points.insert(span + 1, id);
            }
        }
        id
    }

    pub fn road_mut(&mut self, id: RoadId) -> Option<&mut Road> {
        self.roads.iter_mut().find(|road| road.id == id)
    }

    pub fn point_mut(&mut self, id: PointId) -> Option<&mut Point> {
        self.points.get_mut(&id)
    }

    pub fn remove_road(&mut self, id: RoadId) {
        self.roads.retain(|road| road.id != id);
        self.tidy();
    }

    /// Adds a road like another one, `offset` away from it and connected to nothing.
    pub fn duplicate(&mut self, id: RoadId, name: &str, offset: Vec2) -> Option<RoadId> {
        let Road { style, points, .. } = self.road(id)?.clone();
        let copies: BTreeMap<PointId, PointId> = points
            .iter()
            .map(|&point| {
                let Point { position, height } = self.points[&point];
                let copy = PointId(self.take_number());
                let position = position + offset;
                self.points.insert(copy, Point { position, height });
                (point, copy)
            })
            .collect();
        let id = RoadId(self.take_number());
        self.roads.push(Road {
            id,
            name: name.to_owned(),
            style,
            points: points.iter().map(|point| copies[point]).collect(),
        });
        self.tidy();
        Some(id)
    }

    /// A name for a road that is added: the first number that no road has.
    pub fn free_name(&self) -> String {
        (1..)
            .map(|number| format!("Road {number}"))
            .find(|name| self.roads.iter().all(|road| road.name != *name))
            .expect("there are fewer roads than numbers")
    }

    /// Whether there is room for another road, and for the points that it takes.
    pub fn has_room(&self, points: usize) -> bool {
        self.roads.len() < MAX_ROADS && self.points.len() + points <= MAX_POINTS
    }

    /// Removes a point from every road that has it.
    pub fn remove_point(&mut self, id: PointId) {
        self.points.remove(&id);
        self.tidy();
    }

    /// Connects the roads of a point with what is at a place.
    pub fn connect(&mut self, id: PointId, place: Place) -> PointId {
        let into = self.point_at(place);
        for point in self.roads.iter_mut().flat_map(|road| &mut road.points) {
            if *point == id {
                *point = into;
            }
        }
        self.tidy();
        into
    }

    /// Gives each road at a point a point of its own. The road that goes through keeps its
    /// place, and those that end there draw back until they are beside it.
    pub fn disconnect(&mut self, id: PointId) {
        let Some(&point) = self.points.get(&id) else {
            return;
        };
        let mut uses = self.uses().remove(&id).unwrap_or_default();
        let is_end = |roads: &[Road], (road, at): (usize, usize)| {
            at == 0 || at + 1 == roads[road].points.len()
        };
        uses.sort_by_key(|&place| is_end(&self.roads, place));
        let Some((&(kept, _), others)) = uses.split_first() else {
            return;
        };
        for &(road, at) in others {
            let reach = |road: usize| {
                let style = &self.roads[road].style;
                0.5 * style.width_m + style.shoulder_m
            };
            let points = &self.roads[road].points;
            let mut position = point.position;
            if is_end(&self.roads, (road, at)) {
                let next = self.points[&points[if at == 0 { 1 } else { at - 1 }]].position;
                // Past the edge of the road that stays, but not past the middle of the way.
                let way = next - position;
                let clear = 2.0 * reach(kept) + reach(road);
                position += way.normalize_or_zero() * clear.min(0.5 * way.length());
            }
            let own = PointId(self.take_number());
            self.points.insert(own, Point { position, ..point });
            self.roads[road].points[at] = own;
        }
    }

    /// A network as it was saved, if it is one that the editor can make.
    pub fn from_parts(points: Vec<(PointId, Point)>, roads: Vec<Road>) -> Result<Self, String> {
        let count = points.len();
        let next = (points.iter().map(|(id, _)| id.0))
            .chain(roads.iter().map(|road| road.id.0))
            .max()
            .unwrap_or(0);
        let network = Self {
            points: points.into_iter().collect(),
            roads,
            next,
        };
        let numbers: std::collections::BTreeSet<RoadId> =
            network.roads.iter().map(|road| road.id).collect();
        if network.points.len() != count || numbers.len() != network.roads.len() {
            return Err("two of them have the same number".into());
        }
        // Room for the numbers of the points and the roads to come.
        if next > u32::MAX / 2 {
            return Err("a number is too great".into());
        }
        let known = |road: &Road| road.points.iter().all(|id| network.points.contains_key(id));
        if !network.roads.iter().all(known) {
            return Err("a road goes through a point that is not there".into());
        }
        let mut tidied = network.clone();
        tidied.tidy();
        if tidied != network {
            return Err("a road has no length or a point has no road".into());
        }
        Ok(network)
    }

    /// Where each point is used: the places of the road and of the point in it.
    pub fn uses(&self) -> BTreeMap<PointId, Vec<(usize, usize)>> {
        let mut uses: BTreeMap<_, Vec<_>> = BTreeMap::new();
        for (road, of) in self.roads.iter().enumerate() {
            for (at, &point) in of.points.iter().enumerate() {
                uses.entry(point).or_default().push((road, at));
            }
        }
        uses
    }

    /// Lets the roads rest on another relief, on a square map of `side_m`: the points off
    /// the map go, and the heights that were set for the old ground with them.
    pub fn settle_on(&mut self, side_m: f32) {
        let half = 0.5 * side_m;
        self.points
            .retain(|_, point| point.position.abs().max_element() <= half);
        for point in self.points.values_mut() {
            point.height = Height::Auto;
        }
        self.tidy();
    }

    /// Drops what an edit left without meaning: points that are gone, one twice in a
    /// row, roads without a length, and points without a road.
    fn tidy(&mut self) {
        for road in &mut self.roads {
            road.points.retain(|point| self.points.contains_key(point));
            road.points.dedup();
        }
        self.roads.retain(|road| road.points.len() > 1);
        let used: std::collections::BTreeSet<PointId> =
            (self.roads.iter().flat_map(|road| &road.points))
                .copied()
                .collect();
        self.points.retain(|id, _| used.contains(id));
    }
}
