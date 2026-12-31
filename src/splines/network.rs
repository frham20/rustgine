//! Paths as data: points on the map plane, and paths that go from point to point. Two
//! paths are connected where they share a point, so that their ends cannot drift apart.
//! Roads and rivers are both made of these.

use glam::Vec2;
use std::{collections::BTreeMap, fmt::Debug};

/// What all the paths of a network are: roads or rivers, each with its style.
pub trait Style: Copy + PartialEq + Debug + Default {
    /// What one is called, as in "Road 1".
    const NOUN: &'static str;
    /// The most paths and points of a map, which bound what a file can ask for.
    const MAX_PATHS: usize;
    const MAX_POINTS: usize;
    /// Half the width that a path takes on the ground.
    fn reach(&self) -> f32;
}

/// The elevations that a point can be given.
pub const HEIGHT_M: (f32, f32) = (-1_000.0, 5_000.0);
pub const MAX_NAME_BYTES: usize = 64;
/// How many times wider or deeper than its path a point can make it.
pub const FACTOR: (f32, f32) = (0.05, 8.0);

#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Debug)]
pub struct PointId(pub u32);

#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Debug)]
pub struct PathId(pub u32);

/// How high a point is.
#[derive(Clone, Copy, PartialEq, Debug)]
pub enum Height {
    /// On the ground as it is without roads and rivers.
    Auto,
    /// At this elevation, whatever the ground.
    Fixed(f32),
}

#[derive(Clone, Copy, PartialEq, Debug)]
pub struct Point {
    pub position: Vec2,
    pub height: Height,
    /// The width and the depth of its paths here, as shares of those of their style. A
    /// road keeps both at 1.
    pub width: f32,
    pub depth: f32,
}

impl Point {
    /// A point as wide and as deep as its paths.
    pub fn new(position: Vec2, height: Height) -> Self {
        Self {
            position,
            height,
            width: 1.0,
            depth: 1.0,
        }
    }
}

/// Where a path can go: a place on the ground, or something to connect to.
#[derive(Clone, Copy, PartialEq, Debug)]
pub enum Place {
    Ground(Vec2),
    Point(PointId),
    /// On a path, between the point `span` of the path and the next one, `s` metres from its
    /// start and at the height `y`.
    Curve {
        path: PathId,
        span: usize,
        s: f32,
        position: Vec2,
        y: f32,
    },
}

#[derive(Clone, PartialEq, Debug)]
pub struct Path<S> {
    pub id: PathId,
    pub name: String,
    pub style: S,
    /// From one end to the other. The same point at both ends closes it.
    pub points: Vec<PointId>,
}

/// The paths of a map and their points. Every point belongs to at least one path, and no
/// path has the same point twice in a row.
#[derive(Clone, PartialEq, Debug)]
pub struct Network<S> {
    points: BTreeMap<PointId, Point>,
    paths: Vec<Path<S>>,
    /// The number of the next point or path, which no other one has had.
    next: u32,
}

impl<S> Default for Network<S> {
    fn default() -> Self {
        Self {
            points: BTreeMap::new(),
            paths: Vec::new(),
            next: 0,
        }
    }
}

impl<S: Style> Network<S> {
    pub fn is_empty(&self) -> bool {
        self.paths.is_empty()
    }

    pub fn paths(&self) -> &[Path<S>] {
        &self.paths
    }

    pub fn points(&self) -> &BTreeMap<PointId, Point> {
        &self.points
    }

    pub fn path(&self, id: PathId) -> Option<&Path<S>> {
        self.paths.iter().find(|path| path.id == id)
    }

    /// The bytes that a copy of the network takes, more or less.
    pub fn bytes(&self) -> usize {
        self.points.len() * (size_of::<(PointId, Point)>() + 8)
            + self
                .paths
                .iter()
                .map(|path| size_of::<Path<S>>() + size_of_val(&path.points[..]) + path.name.len())
                .sum::<usize>()
    }

    fn take_number(&mut self) -> u32 {
        self.next += 1;
        self.next
    }

    /// Adds a path through these places.
    pub fn add(&mut self, name: &str, style: S, places: &[Place]) -> PathId {
        // Two places can be on one path: the one further along it goes in first, so that the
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
        let id = PathId(self.take_number());
        self.paths.push(Path {
            id,
            name: name.to_owned(),
            style,
            points,
        });
        self.tidy();
        id
    }

    /// Makes a path longer, from its start or from its end.
    pub fn extend(&mut self, id: PathId, from_start: bool, place: Place) {
        let point = self.point_at(place);
        if let Some(path) = self.path_mut(id) {
            let at = if from_start { 0 } else { path.points.len() };
            path.points.insert(at, point);
        }
        self.tidy();
    }

    /// The point at a place, which is added there if there is none.
    pub fn point_at(&mut self, place: Place) -> PointId {
        let (point, on) = match place {
            Place::Point(id) if self.points.contains_key(&id) => return id,
            // It is gone, which nothing that was just seen is.
            Place::Point(_) => (Point::new(Vec2::ZERO, Height::Auto), None),
            Place::Ground(position) => (Point::new(position, Height::Auto), None),
            Place::Curve {
                path,
                span,
                position,
                y,
                ..
            } => {
                let ends = self
                    .path(path)
                    .and_then(|path| path.points.get(span..span + 2))
                    .map(|ends| [ends[0], ends[1]].map(|end| self.points[&end]));
                // Between two points on the ground it can only follow it better.
                let rests =
                    ends.is_none_or(|ends| ends.iter().all(|end| end.height == Height::Auto));
                let height = if rests {
                    Height::Auto
                } else {
                    Height::Fixed(y)
                };
                let mut point = Point::new(position, height);
                if let Some([a, b]) = ends {
                    let (near, far) =
                        (position.distance(a.position), position.distance(b.position));
                    let t = near / (near + far).max(1e-3);
                    point.width = a.width + (b.width - a.width) * t;
                    point.depth = a.depth + (b.depth - a.depth) * t;
                }
                (point, ends.is_some().then_some((path, span)))
            }
        };
        let id = PointId(self.take_number());
        self.points.insert(id, point);
        if let Some((path, span)) = on {
            if let Some(path) = self.path_mut(path) {
                path.points.insert(span + 1, id);
            }
        }
        id
    }

    pub fn path_mut(&mut self, id: PathId) -> Option<&mut Path<S>> {
        self.paths.iter_mut().find(|path| path.id == id)
    }

    pub fn point_mut(&mut self, id: PointId) -> Option<&mut Point> {
        self.points.get_mut(&id)
    }

    pub fn remove(&mut self, id: PathId) {
        self.paths.retain(|path| path.id != id);
        self.tidy();
    }

    /// Adds a path like another one, `offset` away from it and connected to nothing.
    pub fn duplicate(&mut self, id: PathId, name: &str, offset: Vec2) -> Option<PathId> {
        let Path { style, points, .. } = self.path(id)?.clone();
        let copies: BTreeMap<PointId, PointId> = points
            .iter()
            .map(|&point| {
                let mut moved = self.points[&point];
                moved.position += offset;
                let copy = PointId(self.take_number());
                self.points.insert(copy, moved);
                (point, copy)
            })
            .collect();
        let id = PathId(self.take_number());
        self.paths.push(Path {
            id,
            name: name.to_owned(),
            style,
            points: points.iter().map(|point| copies[point]).collect(),
        });
        self.tidy();
        Some(id)
    }

    /// A name for a path that is added: the first number that no path has.
    pub fn free_name(&self) -> String {
        (1..)
            .map(|number| format!("{} {number}", S::NOUN))
            .find(|name| self.paths.iter().all(|path| path.name != *name))
            .expect("there are fewer paths than numbers")
    }

    /// Whether there is room for another path, and for the points that it takes.
    pub fn has_room(&self, points: usize) -> bool {
        self.paths.len() < S::MAX_PATHS && self.points.len() + points <= S::MAX_POINTS
    }

    /// Removes a point from every path that has it.
    pub fn remove_point(&mut self, id: PointId) {
        self.points.remove(&id);
        self.tidy();
    }

    /// Connects the paths of a point with what is at a place.
    pub fn connect(&mut self, id: PointId, place: Place) -> PointId {
        let into = self.point_at(place);
        for point in self.paths.iter_mut().flat_map(|path| &mut path.points) {
            if *point == id {
                *point = into;
            }
        }
        self.tidy();
        into
    }

    /// Gives each path at a point a point of its own. The path that goes through keeps its
    /// place, and those that end there draw back until they are beside it.
    pub fn disconnect(&mut self, id: PointId) {
        let Some(&point) = self.points.get(&id) else {
            return;
        };
        let mut uses = self.uses().remove(&id).unwrap_or_default();
        let is_end = |paths: &[Path<S>], (path, at): (usize, usize)| {
            at == 0 || at + 1 == paths[path].points.len()
        };
        uses.sort_by_key(|&place| is_end(&self.paths, place));
        let Some((&(kept, _), others)) = uses.split_first() else {
            return;
        };
        for &(path, at) in others {
            let reach = |path: usize| self.paths[path].style.reach();
            let points = &self.paths[path].points;
            let mut position = point.position;
            if is_end(&self.paths, (path, at)) {
                let next = self.points[&points[if at == 0 { 1 } else { at - 1 }]].position;
                // Past the edge of the path that stays, but not past the middle of the way.
                let way = next - position;
                let clear = 2.0 * reach(kept) + reach(path);
                position += way.normalize_or_zero() * clear.min(0.5 * way.length());
            }
            let own = PointId(self.take_number());
            self.points.insert(own, Point { position, ..point });
            self.paths[path].points[at] = own;
        }
    }

    /// A network as it was saved, if it is one that the editor can make.
    pub fn from_parts(points: Vec<(PointId, Point)>, paths: Vec<Path<S>>) -> Result<Self, String> {
        let count = points.len();
        let next = (points.iter().map(|(id, _)| id.0))
            .chain(paths.iter().map(|path| path.id.0))
            .max()
            .unwrap_or(0);
        let network = Self {
            points: points.into_iter().collect(),
            paths,
            next,
        };
        let numbers: std::collections::BTreeSet<PathId> =
            network.paths.iter().map(|path| path.id).collect();
        if network.points.len() != count || numbers.len() != network.paths.len() {
            return Err("two of them have the same number".into());
        }
        // Room for the numbers of the points and the paths to come.
        if next > u32::MAX / 2 {
            return Err("a number is too great".into());
        }
        let known = |path: &Path<S>| path.points.iter().all(|id| network.points.contains_key(id));
        if !network.paths.iter().all(known) {
            return Err("a path goes through a point that is not there".into());
        }
        let mut tidied = network.clone();
        tidied.tidy();
        if tidied != network {
            return Err("a path has no length or a point has no path".into());
        }
        Ok(network)
    }

    /// Where each point is used: the places of the path and of the point in it.
    pub fn uses(&self) -> BTreeMap<PointId, Vec<(usize, usize)>> {
        let mut uses: BTreeMap<_, Vec<_>> = BTreeMap::new();
        for (path, of) in self.paths.iter().enumerate() {
            for (at, &point) in of.points.iter().enumerate() {
                uses.entry(point).or_default().push((path, at));
            }
        }
        uses
    }

    /// Lets the paths rest on another relief, on a square map of `side_m`: the points off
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
    /// row, paths without a length, and points without a path.
    fn tidy(&mut self) {
        for path in &mut self.paths {
            path.points.retain(|point| self.points.contains_key(point));
            path.points.dedup();
        }
        self.paths.retain(|path| path.points.len() > 1);
        let used: std::collections::BTreeSet<PointId> =
            (self.paths.iter().flat_map(|path| &path.points))
                .copied()
                .collect();
        self.points.retain(|id, _| used.contains(id));
    }
}
