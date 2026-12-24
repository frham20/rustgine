//! What the roads are in space: the curve of each on the map plane, its height
//! along the way and its width, as stations a couple of metres apart. The ground,
//! the picture and the tools all read the same stations, so they agree.
//!
//! A road has one height across its whole width, which is what keeps it from
//! leaning. Where three stretches or more meet, all of them have the height of the
//! intersection until they are clear of each other: a side road would otherwise
//! meet a road that climbs with one edge higher than the other.

use super::{
    cover::Cover,
    network::{Height, PointId, RoadId, RoadNetwork, Style, Surface},
};
use crate::terrain::math::smoothstep;
use glam::Vec2;
use rayon::prelude::*;
use std::{collections::BTreeMap, ops::Range};

/// About how far apart the stations are, in metres.
const STATION_M: f32 = 2.0;
/// Steeper than this, rise over run, a road is said to be too steep.
pub const MAX_GRADE: f32 = 0.15;
/// How far above the water a point that follows the ground stays.
const ABOVE_WATER_M: f32 = 1.0;
/// What an intersection adds to each road beyond the place where it is clear of the
/// others, for the corners to be round.
const CORNER_M: f32 = 4.0;
/// About how far apart the points around the corners of an intersection are.
const RIM_M: f32 = 0.7;
/// How far the height of an intersection goes on beyond its edge: more than one
/// station, so that the road is still level right at the edge.
const LEVEL_M: f32 = 2.0 * STATION_M;
/// The part of the way to the next point that an intersection may take.
const MOST_OF_SPAN: f32 = 0.45;
/// A road becomes wider or narrower by one metre over this many.
const TAPER: f32 = 10.0;
/// How far the sides of a road go on out from its shoulders, how far under the deck they
/// go at least, and how far into the ground: when it is simplified it can lie lower.
pub const APRON_M: f32 = 0.75;
const LEAST_DEPTH_M: f32 = 1.75;
const INTO_GROUND_M: f32 = 1.25;
/// The depth of the sides changes by steps, for a road not to change with each stroke of
/// a brush beside it.
const DEPTH_STEP_M: f32 = 0.5;
/// The roads that leave an intersection are looked at this far from it.
const APART_M: f32 = 150.0;

/// What the road is like across its length at a station.
#[derive(Clone, Copy, PartialEq, Debug)]
pub struct Section {
    /// Half the width of the deck.
    pub half: f32,
    pub shoulder: f32,
    pub slope: f32,
}

impl Section {
    fn of(style: &Style) -> Self {
        Self {
            half: 0.5 * style.width_m,
            shoulder: style.shoulder_m,
            slope: style.slope,
        }
    }

    pub fn lerp(self, other: Self, t: f32) -> Self {
        let mix = |a: f32, b: f32| a + (b - a) * t;
        Self {
            half: mix(self.half, other.half),
            shoulder: mix(self.shoulder, other.shoulder),
            slope: mix(self.slope, other.slope),
        }
    }
}

/// A place along a road.
#[derive(Clone, Copy, PartialEq, Debug)]
pub struct Station {
    pub at: Vec2,
    /// Along the road, of length 1.
    pub direction: Vec2,
    pub y: f32,
    /// How far it is from the start of the road.
    pub s: f32,
    pub section: Section,
    /// How far under the deck its sides go, against `side` and toward it, for them to end
    /// in the ground. See `Shape::reach_ground`.
    pub depth: [f32; 2],
}

impl Station {
    /// To the left or the right of the road, level.
    pub fn side(&self) -> Vec2 {
        self.direction.perp()
    }

    fn lerp(&self, other: &Self, t: f32) -> Self {
        let mix = |a: f32, b: f32| a + (b - a) * t;
        Self {
            at: self.at.lerp(other.at, t),
            direction: (self.direction.lerp(other.direction, t)).normalize_or(self.direction),
            y: mix(self.y, other.y),
            s: mix(self.s, other.s),
            section: self.section.lerp(other.section, t),
            depth: [0, 1].map(|i| mix(self.depth[i], other.depth[i])),
        }
    }
}

/// A road from one end to the other.
#[derive(Clone, PartialEq, Debug)]
pub struct Line {
    pub id: RoadId,
    pub surface: Surface,
    pub stations: Vec<Station>,
    /// The station of each point of the road.
    pub knots: Vec<usize>,
    /// Whether another stretch of road goes on from its start and from its end.
    pub shared: [bool; 2],
}

impl Line {
    pub fn length(&self) -> f32 {
        self.stations.last().map_or(0.0, |last| last.s)
    }

    /// The road at `s` metres from its start.
    pub fn at(&self, s: f32) -> Station {
        let next = (self.stations.partition_point(|station| station.s < s))
            .clamp(1, self.stations.len() - 1);
        let (a, b) = (&self.stations[next - 1], &self.stations[next]);
        a.lerp(b, ((s - a.s) / (b.s - a.s)).clamp(0.0, 1.0))
    }
}

/// A stretch of road that leaves a node.
#[derive(Clone, Copy, PartialEq, Debug)]
pub struct Mouth {
    /// The place of its road in `Shape::lines`.
    pub line: usize,
    /// Where on the road the node is, and where the intersection ends.
    pub node_s: f32,
    pub edge_s: f32,
    /// Away from the node.
    pub direction: Vec2,
}

/// A point where the end of a road meets another stretch.
#[derive(Clone, PartialEq, Debug)]
pub struct Node {
    pub point: PointId,
    pub at: Vec2,
    pub y: f32,
    /// The widest of what meets there.
    pub section: Section,
    pub mouths: Vec<Mouth>,
    /// The surface of the road that goes on through it, or else of the widest one.
    pub surface: Surface,
    /// The edge of the deck of an intersection, all around it; empty where only two ends
    /// meet. The roads begin where it ends.
    pub rim: Vec<Rim>,
}

/// A point of the edge of an intersection. They go around with the X axis toward the Z axis.
#[derive(Clone, Copy, PartialEq, Debug)]
pub struct Rim {
    pub at: Vec2,
    /// Away from the deck, of length 1. Zero in the middle of the end of a road, where the
    /// deck goes on.
    pub out: Vec2,
    pub shoulder: f32,
    /// How far it is from the sides of the road that ends there.
    pub inside: f32,
    /// As that of a station.
    pub depth: f32,
}

impl Node {
    /// Whether it is more than two ends that go on into each other.
    pub fn is_intersection(&self) -> bool {
        self.mouths.len() > 2
    }
}

impl Fault {
    pub fn what(self) -> &'static str {
        match self {
            Self::Steep => "Too steep: more than 15 % up or down.",
            Self::Tight => "Too tight: the curve turns inside the width of the road.",
            Self::Crossing => "Crosses a road without being connected to it.",
            Self::Crowded => "Two points are too close for the intersection between them.",
        }
    }
}

/// What is wrong with a stretch of road.
#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Debug)]
pub enum Fault {
    Steep,
    /// The curve turns inside the width of the road.
    Tight,
    /// It crosses another road, or itself, without being connected.
    Crossing,
    /// Two points are too close for the intersection between them.
    Crowded,
}

/// The roads of a map in space.
#[derive(Clone, PartialEq, Default, Debug)]
pub struct Shape {
    pub lines: Vec<Line>,
    pub nodes: Vec<Node>,
    /// The stretches that cannot be driven, by line and stations.
    pub faults: Vec<(Fault, usize, Range<usize>)>,
    /// Where the roads are, to look a place up.
    pub cover: Cover,
}

/// A knot of the profile: how far along the road, and how high.
type Knot = (f32, f32);

impl Shape {
    /// Works out the roads of `network` over `ground`, the relief as it is without roads.
    pub fn new(network: &RoadNetwork, water_level: f32, ground: impl Fn(Vec2) -> f32) -> Self {
        let uses = network.uses();
        let roads = network.roads();
        let place = |id: PointId| network.points()[&id].position;
        // The road that goes on from an end, if just one does by its own end.
        let next_end = |road: usize, end: usize| -> Option<(usize, usize)> {
            let last = |road: usize| roads[road].points.len() - 1;
            let at = if end == 0 { 0 } else { last(road) };
            let [a, b] = uses[&roads[road].points[at]][..] else {
                return None;
            };
            let (road, at) = if a == (road, at) { b } else { a };
            if at == 0 {
                Some((road, 0))
            } else {
                (at == last(road)).then_some((road, 1))
            }
        };

        let mut lines: Vec<Line> = roads
            .iter()
            .enumerate()
            .map(|(index, road)| {
                let mut places: Vec<Vec2> = road.points.iter().map(|&id| place(id)).collect();
                let beyond = [0, 1].map(|end| {
                    next_end(index, end).map(|(other, end)| {
                        let points = &roads[other].points;
                        place(points[if end == 0 { 1 } else { points.len() - 2 }])
                    })
                });
                let last = places.len() - 1;
                let before = beyond[0].unwrap_or(2.0 * places[0] - places[1]);
                let after = beyond[1].unwrap_or(2.0 * places[last] - places[last - 1]);
                places.insert(0, before);
                places.push(after);
                let (stations, knots) = trace(&places, Section::of(&road.style));
                Line {
                    id: road.id,
                    surface: road.style.surface,
                    stations,
                    knots,
                    shared: [0, last].map(|at| uses[&road.points[at]].len() > 1),
                }
            })
            .collect();

        let mut faults = Vec::new();
        let height = |id: PointId| {
            let point = &network.points()[&id];
            match point.height {
                Height::Auto => ground(point.position).max(water_level + ABOVE_WATER_M),
                Height::Fixed(y) => y,
            }
        };
        let mut nodes: Vec<Node> = uses
            .iter()
            .filter(|(_, uses)| uses.len() > 1)
            .map(|(&point, uses)| node(&lines, point, uses, height(point), &mut faults))
            .collect();
        nodes.retain(|node| node.mouths.len() > 1);

        let mut knots = profile_knots(network, &lines, &nodes, height);
        // The next knot on the other side of a join, for the slope to go on through it.
        let beyond: Vec<[Option<Knot>; 2]> = (0..lines.len())
            .map(|line| {
                [0, 1].map(|end| {
                    let (other, end) = next_end(line, end)?;
                    let (length, of) = (lines[other].length(), &knots[other]);
                    Some(if end == 0 {
                        of[1]
                    } else {
                        let (s, y) = of[of.len() - 2];
                        (length - s, y)
                    })
                })
            })
            .collect();
        for (line, (knots, beyond)) in lines.iter_mut().zip(knots.iter_mut().zip(beyond)) {
            set_heights(line, knots, beyond);
        }
        for line in 0..lines.len() {
            for end in 0..2 {
                if let Some((other, _)) = next_end(line, end) {
                    taper(&mut lines, roads.iter().map(|r| &r.style), line, end, other);
                }
            }
        }
        for node in nodes.iter_mut().filter(|node| node.is_intersection()) {
            node.rim = rim(&lines, node);
        }
        find_faults(&lines, &nodes, &mut faults);
        Self {
            cover: Cover::new(&lines, &nodes),
            lines,
            nodes,
            faults,
        }
    }
}

impl Shape {
    /// Makes the sides of the roads go down into `ground`, the relief with the roads. It can
    /// lie far under a deck where another road runs lower beside it.
    pub(super) fn reach_ground(&mut self, ground: impl Fn(Vec2) -> f32 + Sync) {
        let depth = |y: f32, foot: Vec2, out: Vec2| {
            let low = [0.0, 0.5, 1.0]
                .map(|share| ground(foot + out * (share * APRON_M)))
                .into_iter()
                .fold(f32::MAX, f32::min);
            let depth = (y - low + INTO_GROUND_M - LEAST_DEPTH_M).max(0.0);
            LEAST_DEPTH_M + (depth / DEPTH_STEP_M).ceil() * DEPTH_STEP_M
        };
        self.lines.par_iter_mut().for_each(|line| {
            for station in &mut line.stations {
                let foot = station.section.half + station.section.shoulder;
                station.depth = [-1.0, 1.0].map(|sign| {
                    let out = station.side() * sign;
                    depth(station.y, station.at + out * foot, out)
                });
            }
            // An end goes down to the ground beyond it too.
            let last = line.stations.len() - 1;
            for (at, sign) in [(0, -1.0), (last, 1.0)] {
                let station = &mut line.stations[at];
                let out = station.direction * sign;
                for across in [-1.0, 0.0, 1.0] {
                    let edge = station.at + station.side() * (across * station.section.half);
                    let deep = depth(station.y, edge + out * station.section.shoulder, out);
                    station.depth = station.depth.map(|depth| depth.max(deep));
                }
            }
        });
        for node in &mut self.nodes {
            for rim in &mut node.rim {
                rim.depth = depth(node.y, rim.at + rim.out * rim.shoulder, rim.out);
            }
        }
    }
}

/// The curve that a road through `places` follows, for one that is being drawn.
pub fn curve(places: &[Vec2]) -> Vec<Vec2> {
    let [first, second, ..] = places[..] else {
        return places.to_vec();
    };
    let last = places.len() - 1;
    let mut around = places.to_vec();
    around.insert(0, 2.0 * first - second);
    around.push(2.0 * places[last] - places[last - 1]);
    let (stations, _) = trace(&around, Section::of(&Style::default()));
    stations.iter().map(|station| station.at).collect()
}

/// The stations of a centripetal Catmull-Rom curve through `places`, whose first and last
/// only give the direction at the ends, and the station of each of the others.
fn trace(places: &[Vec2], section: Section) -> (Vec<Station>, Vec<usize>) {
    let mut stations: Vec<Station> = Vec::new();
    let mut knots = vec![0];
    for four in places.windows(4) {
        let [p0, p1, p2, p3] = [four[0], four[1], four[2], four[3]];
        let gap = |a: Vec2, b: Vec2| a.distance(b).sqrt().max(1e-3);
        let (d0, d1, d2) = (gap(p0, p1), gap(p1, p2), gap(p2, p3));
        let m1 = d1 * ((p1 - p0) / d0 - (p2 - p0) / (d0 + d1) + (p2 - p1) / d1);
        let m2 = d1 * ((p2 - p1) / d1 - (p3 - p1) / (d1 + d2) + (p3 - p2) / d2);
        let point = |t: f32| {
            let (t2, t3) = (t * t, t * t * t);
            p1 * (2.0 * t3 - 3.0 * t2 + 1.0)
                + m1 * (t3 - 2.0 * t2 + t)
                + p2 * (3.0 * t2 - 2.0 * t3)
                + m2 * (t3 - t2)
        };
        let slope = |t: f32| {
            let t2 = t * t;
            (p1 - p2) * (6.0 * (t2 - t))
                + m1 * (3.0 * t2 - 4.0 * t + 1.0)
                + m2 * (3.0 * t2 - 2.0 * t)
        };
        let chord = (p2 - p1).normalize_or(Vec2::X);
        const ROUGH: usize = 16;
        let rough: f32 = (0..ROUGH)
            .map(|i| point(i as f32 / ROUGH as f32).distance(point((i + 1) as f32 / ROUGH as f32)))
            .sum();
        let count = (rough / STATION_M).ceil().max(1.0) as usize;
        for i in usize::from(!stations.is_empty())..=count {
            let t = i as f32 / count as f32;
            // Exactly on the points, for the roads that share them.
            let at = match i {
                0 => p1,
                _ if i == count => p2,
                _ => point(t),
            };
            let s = stations
                .last()
                .map_or(0.0, |last| last.s + last.at.distance(at).max(1e-3));
            stations.push(Station {
                at,
                direction: slope(t).normalize_or(chord),
                y: 0.0,
                s,
                section,
                depth: [LEAST_DEPTH_M; 2],
            });
        }
        knots.push(stations.len() - 1);
    }
    (stations, knots)
}

/// What meets at a point that `uses` more than once, and how far from it each road is
/// clear of the others.
fn node(
    lines: &[Line],
    point: PointId,
    uses: &[(usize, usize)],
    y: f32,
    faults: &mut Vec<(Fault, usize, Range<usize>)>,
) -> Node {
    let mut mouths = Vec::new();
    // The stations of each stretch, from the node to the next point.
    let mut stretches = Vec::new();
    for &(index, at) in uses {
        let line = &lines[index];
        let here = line.knots[at];
        let mut add = |sign: f32, next: usize| {
            mouths.push(Mouth {
                line: index,
                node_s: line.stations[here].s,
                edge_s: line.stations[here].s,
                direction: line.stations[here].direction * sign,
            });
            stretches.push((here, next));
        };
        if at > 0 {
            add(-1.0, line.knots[at - 1]);
        }
        if let Some(&next) = line.knots.get(at + 1) {
            add(1.0, next);
        }
    }
    let widest = uses
        .iter()
        .map(|&(index, at)| lines[index].stations[lines[index].knots[at]])
        .reduce(|a, b| {
            let section = Section {
                half: a.section.half.max(b.section.half),
                shoulder: a.section.shoulder.max(b.section.shoulder),
                slope: a.section.slope.max(b.section.slope),
            };
            Station { section, ..a }
        })
        .expect("a node is used");
    if mouths.len() > 2 {
        let edges: Vec<(f32, bool)> = (0..mouths.len())
            .map(|i| edge_of(lines, &mouths, &stretches, i))
            .collect();
        for ((mouth, &(here, next)), (away, crowded)) in
            mouths.iter_mut().zip(&stretches).zip(edges)
        {
            mouth.edge_s += if next > here { away } else { -away };
            if crowded {
                faults.push((Fault::Crowded, mouth.line, here.min(next)..here.max(next)));
            }
        }
    }
    let through = |line: usize| {
        uses.iter()
            .any(|&(index, at)| index == line && at > 0 && at + 1 < lines[index].knots.len())
    };
    let main = (mouths.iter().map(|mouth| mouth.line)).max_by(|&a, &b| {
        let width = |line: usize| lines[line].stations[0].section.half;
        (through(a).cmp(&through(b)))
            .then(width(a).total_cmp(&width(b)))
            .then(b.cmp(&a))
    });
    Node {
        point,
        at: widest.at,
        y,
        section: widest.section,
        surface: main.map(|line| lines[line].surface).unwrap_or_default(),
        mouths,
        rim: Vec::new(),
    }
}

/// How far from its node the stretch `i` is clear of all the others, with room for a round
/// corner, and whether there was too little room for that.
fn edge_of(
    lines: &[Line],
    mouths: &[Mouth],
    stretches: &[(usize, usize)],
    i: usize,
) -> (f32, bool) {
    let stations = |i: usize| {
        let (here, next) = stretches[i];
        let line = &lines[mouths[i].line];
        let count = here.abs_diff(next);
        (0..=count).map(move |k| {
            let at = if next > here { here + k } else { here - k };
            line.stations[at]
        })
    };
    let start = mouths[i].node_s;
    let (here, next) = stretches[i];
    let span = &lines[mouths[i].line].stations;
    let room = MOST_OF_SPAN * (span[next].s - span[here].s).abs();
    let others: Vec<Vec<Station>> = (0..mouths.len())
        .filter(|&j| j != i)
        .map(|j| {
            stations(j)
                .take_while(|other| (other.s - mouths[j].node_s).abs() < APART_M)
                .collect()
        })
        .collect();
    let clear = stations(i).find(|station| {
        [-1.0, 1.0].iter().all(|side| {
            let edge = station.at + station.side() * (side * station.section.half);
            others.iter().all(|other| {
                other.windows(2).all(|pair| {
                    let (_, distance) = nearest(pair[0].at, pair[1].at, edge);
                    distance > pair[0].section.half
                })
            })
        })
    });
    let shoulder = (mouths.iter())
        .map(|mouth| lines[mouth.line].stations[0].section.shoulder)
        .fold(0.0, f32::max);
    let corner = CORNER_M + shoulder;
    let away = clear.map_or(f32::MAX, |station| (station.s - start).abs() + corner);
    (away.min(room), away > room)
}

/// The edge of an intersection: the ends of its roads, and round corners between them.
fn rim(lines: &[Line], node: &Node) -> Vec<Rim> {
    // The end of each road, its direction away from the node.
    let mut ends: Vec<Station> = (node.mouths.iter())
        .map(|mouth| {
            let end = lines[mouth.line].at(mouth.edge_s);
            let sign = (mouth.edge_s - mouth.node_s).signum();
            Station {
                direction: end.direction * sign,
                ..end
            }
        })
        .collect();
    ends.sort_by(|a, b| {
        let angle = |end: &Station| (end.at - node.at).to_angle();
        angle(a).total_cmp(&angle(b))
    });
    let mut rim = Vec::new();
    for (i, end) in ends.iter().enumerate() {
        let next = &ends[(i + 1) % ends.len()];
        let half = end.section.half;
        let (from, to) = (
            end.at + end.side() * half,
            next.at - next.side() * next.section.half,
        );
        rim.push(Rim {
            at: end.at - end.side() * half,
            out: -end.side(),
            shoulder: end.section.shoulder,
            inside: 0.0,
            depth: LEAST_DEPTH_M,
        });
        rim.push(Rim {
            at: end.at,
            out: Vec2::ZERO,
            shoulder: 0.0,
            inside: half,
            depth: LEAST_DEPTH_M,
        });
        // From the left side of this road to the right side of the next one, along both:
        // toward the place where the two sides would meet, if they do.
        let (back, on) = (-end.direction, -next.direction);
        let gap = from.distance(to);
        let across = back.perp_dot(on);
        let handles = if across.abs() > 0.1 {
            let a = (to - from).perp_dot(on) / across;
            let b = (to - from).perp_dot(back) / across;
            let most = 1.5 * gap.max(1.0);
            (a > 0.0 && b > 0.0).then(|| [a.min(most), b.min(most)])
        } else {
            None
        };
        let [a, b] = handles.unwrap_or([0.5 * gap; 2]).map(|h| h * 2.0 / 3.0);
        let bend = [from, from + back * a, to + on * b, to];
        let around: f32 = bend.windows(2).map(|pair| pair[0].distance(pair[1])).sum();
        let count = ((around / RIM_M).ceil() as usize).clamp(2, 40);
        for i in 0..count {
            let t = i as f32 / count as f32;
            let u = 1.0 - t;
            let at = bend[0] * (u * u * u)
                + bend[1] * (3.0 * u * u * t)
                + bend[2] * (3.0 * u * t * t)
                + bend[3] * (t * t * t);
            let along = (bend[1] - bend[0]) * (u * u)
                + (bend[2] - bend[1]) * (2.0 * u * t)
                + (bend[3] - bend[2]) * (t * t);
            rim.push(Rim {
                at,
                out: -along.normalize_or(back).perp(),
                shoulder: end.section.shoulder * u + next.section.shoulder * t,
                inside: 0.0,
                depth: LEAST_DEPTH_M,
            });
        }
    }
    rim
}

/// The nearest point of a segment to `p`, as a fraction of it, and how far it is.
pub fn nearest(a: Vec2, b: Vec2, p: Vec2) -> (f32, f32) {
    let along = b - a;
    let t = ((p - a).dot(along) / along.length_squared().max(1e-12)).clamp(0.0, 1.0);
    (t, p.distance(a + along * t))
}

/// The knots of the profile of each line: its points, and level stretches where it goes
/// through an intersection.
fn profile_knots(
    network: &RoadNetwork,
    lines: &[Line],
    nodes: &[Node],
    height: impl Fn(PointId) -> f32,
) -> Vec<Vec<Knot>> {
    let mut level: BTreeMap<(usize, usize), [f32; 2]> = BTreeMap::new();
    for node in nodes.iter().filter(|node| node.is_intersection()) {
        for mouth in &node.mouths {
            let line = &lines[mouth.line];
            let at = line
                .knots
                .iter()
                .position(|&knot| line.stations[knot].s == mouth.node_s)
                .expect("a mouth is at a point of its road");
            let back = mouth.edge_s < mouth.node_s;
            let reach = (mouth.edge_s - mouth.node_s).abs() + LEVEL_M;
            level.entry((mouth.line, at)).or_default()[usize::from(!back)] = reach;
        }
    }
    (network.roads().iter().zip(lines).enumerate())
        .map(|(index, (road, line))| {
            let s = |at: usize| line.stations[line.knots[at]].s;
            let last = road.points.len() - 1;
            let mut knots = Vec::new();
            for (at, &point) in road.points.iter().enumerate() {
                let (here, y) = (s(at), height(point));
                let [back, on] = level.get(&(index, at)).copied().unwrap_or_default();
                if at > 0 && back > 0.0 {
                    // Never past the middle, where that of the next point can begin.
                    knots.push((here - back.min(0.49 * (here - s(at - 1))), y));
                }
                knots.push((here, y));
                if at < last && on > 0.0 {
                    knots.push((here + on.min(0.49 * (s(at + 1) - here)), y));
                }
            }
            knots
        })
        .collect()
}

/// Gives the stations the height of a monotone cubic through the knots, which never goes
/// higher or lower than the two knots that it is between.
fn set_heights(line: &mut Line, knots: &[Knot], beyond: [Option<Knot>; 2]) {
    let secant = |a: Knot, b: Knot| (b.1 - a.1) / (b.0 - a.0).max(1e-3);
    let last = knots.len() - 1;
    let length = knots[last].0;
    let before = beyond[0].map(|(s, y)| (-s, y));
    let after = beyond[1].map(|(s, y)| (length + s, y));
    let slopes: Vec<f32> = (0..=last)
        .map(|i| {
            let previous = if i > 0 { Some(knots[i - 1]) } else { before };
            let next = if i < last { Some(knots[i + 1]) } else { after };
            match (previous, next) {
                (Some(a), Some(b)) => {
                    let (d0, d1) = (secant(a, knots[i]), secant(knots[i], b));
                    if d0 * d1 <= 0.0 {
                        return 0.0;
                    }
                    let (h0, h1) = (knots[i].0 - a.0, b.0 - knots[i].0);
                    let (w0, w1) = (2.0 * h1 + h0, h1 + 2.0 * h0);
                    (w0 + w1) / (w0 / d0 + w1 / d1)
                }
                (Some(a), None) => secant(a, knots[i]),
                (None, Some(b)) => secant(knots[i], b),
                (None, None) => 0.0,
            }
        })
        .collect();
    let mut i = 0;
    for station in &mut line.stations {
        while i + 1 < last && station.s > knots[i + 1].0 {
            i += 1;
        }
        let ((s0, y0), (s1, y1)) = (knots[i], knots[i + 1]);
        let h = (s1 - s0).max(1e-3);
        let t = ((station.s - s0) / h).clamp(0.0, 1.0);
        let (t2, t3) = (t * t, t * t * t);
        // Written from `y0`, so that a level stretch is level to the last bit.
        station.y = y0
            + (y1 - y0) * (3.0 * t2 - 2.0 * t3)
            + h * (slopes[i] * (t3 - 2.0 * t2 + t) + slopes[i + 1] * (t3 - t2));
    }
}

/// Lets a road take, toward one end, half of the difference with the one that goes on.
fn taper<'a>(
    lines: &mut [Line],
    styles: impl Iterator<Item = &'a Style>,
    line: usize,
    end: usize,
    other: usize,
) {
    let sections: Vec<Section> = styles.map(Section::of).collect();
    let (own, theirs) = (sections[line], sections[other]);
    if own == theirs {
        return;
    }
    let middle = own.lerp(theirs, 0.5);
    let widening = 2.0 * (own.half - theirs.half).abs();
    let reach = (0.5 * TAPER * widening.max(1.0))
        .min(0.5 * lines[line].length())
        .min(0.5 * lines[other].length());
    let length = lines[line].length();
    for station in &mut lines[line].stations {
        let from_end = if end == 0 {
            station.s
        } else {
            length - station.s
        };
        if from_end < reach {
            station.section = middle.lerp(own, smoothstep(0.0, reach, from_end));
        }
    }
}

/// Finds the stretches that are too steep or too tight, and those that cross.
fn find_faults(lines: &[Line], nodes: &[Node], faults: &mut Vec<(Fault, usize, Range<usize>)>) {
    for (index, line) in lines.iter().enumerate() {
        for (i, pair) in line.stations.windows(2).enumerate() {
            let [a, b] = [&pair[0], &pair[1]];
            let run = b.s - a.s;
            if (b.y - a.y).abs() > MAX_GRADE * run {
                note(faults, Fault::Steep, index, i);
            }
            let turn = a.direction.angle_to(b.direction).abs();
            if turn * (a.section.half + a.section.shoulder) > run {
                note(faults, Fault::Tight, index, i);
            }
        }
    }
    // Boxes of a few stations tell apart most of the roads that do not cross.
    const BOX: usize = 16;
    let mut boxes = Vec::new();
    for (index, line) in lines.iter().enumerate() {
        for from in (0..line.stations.len() - 1).step_by(BOX) {
            let to = (from + BOX).min(line.stations.len() - 1);
            let (mut min, mut max) = (Vec2::INFINITY, Vec2::NEG_INFINITY);
            for station in &line.stations[from..=to] {
                min = min.min(station.at);
                max = max.max(station.at);
            }
            boxes.push((index, from..to, min, max));
        }
    }
    let joined = |at: Vec2| {
        (nodes.iter()).any(|node| {
            let reach = (node.mouths.iter())
                .map(|mouth| (mouth.edge_s - mouth.node_s).abs())
                .fold(1.0, f32::max);
            node.at.distance(at) <= reach
        })
    };
    let crossings = |i: usize| {
        let (line, range, min, max) = &boxes[i];
        let mut found = Vec::new();
        for (other, others, low, high) in &boxes[i..] {
            if min.cmpgt(*high).any() || low.cmpgt(*max).any() {
                continue;
            }
            for a in range.clone() {
                for b in others.clone() {
                    // Neighbours along a road touch.
                    if line == other && b <= a + 1 {
                        continue;
                    }
                    let (p, q) = (&lines[*line].stations, &lines[*other].stations);
                    let crossing = cross(p[a].at, p[a + 1].at, q[b].at, q[b + 1].at);
                    if crossing.is_some_and(|at| !joined(at)) {
                        found.extend([(*line, a), (*other, b)]);
                    }
                }
            }
        }
        found
    };
    let crossings: Vec<_> = (0..boxes.len())
        .into_par_iter()
        .flat_map_iter(crossings)
        .collect();
    for (line, at) in crossings {
        note(faults, Fault::Crossing, line, at);
    }
}

/// Adds a stretch between two stations to the faults, or to the last one if it follows it.
fn note(faults: &mut Vec<(Fault, usize, Range<usize>)>, fault: Fault, line: usize, at: usize) {
    let same = (faults.iter_mut().rev())
        .find(|(kind, index, range)| (*kind, *index) == (fault, line) && range.end == at);
    match same {
        Some((.., range)) => range.end = at + 1,
        None => faults.push((fault, line, at..at + 1)),
    }
}

/// Where two segments cross.
fn cross(a: Vec2, b: Vec2, c: Vec2, d: Vec2) -> Option<Vec2> {
    let (r, s) = (b - a, d - c);
    let across = r.perp_dot(s);
    if across.abs() < 1e-9 {
        return None;
    }
    let (t, u) = ((c - a).perp_dot(s) / across, (c - a).perp_dot(r) / across);
    let within = 0.0..=1.0;
    (within.contains(&t) && within.contains(&u)).then(|| a + r * t)
}
