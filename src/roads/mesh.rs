//! The triangles of the roads. The deck is at the height of the stations; the shoulders go
//! down to the ground that is dug under it, and on below, so that what one sees as the edge
//! of a road is the line where it meets the ground, wherever the ground is.

use super::{
    carve::UNDER_M,
    network::{PointId, RoadId, Surface},
    shape::{Line, Node, Shape, Station, APRON_M},
};
use glam::{Vec2, Vec3};
use std::ops::Range;

/// A road takes this long to go from the surface of another one to its own.
const BLEND_M: f32 = 3.0;
/// Stations of a road whose triangles are drawn or not as a whole.
const PART: usize = 64;
/// An intersection that is lifted over the simplified ground of the distance lifts the roads
/// that leave it over this length, less and less.
const LIFT_BLEND_M: f32 = 40.0;
/// The most lines from the middle of an intersection to its edge along which the ground
/// under it is looked up.
const SPOKES: usize = 16;

/// `Vertex` in road.hlsl.
#[repr(C)]
#[derive(Clone, Copy)]
pub struct RoadVertex {
    position: [f32; 3],
    normal: [f32; 3],
    /// How far inside the edge of the deck it is, in metres. On the shoulder, minus the
    /// share of it that lies between: -1 where it ends.
    inside: f32,
    gravel: f32,
    dirt: f32,
    /// What it is lifted with, in `RoadMesh::sections`.
    section: u32,
}

/// `Section` in road.hlsl: a level line across a deck. All that belongs to it is lifted by
/// one height over the ground that is drawn, so that the road stays level across.
#[repr(C)]
#[derive(Clone, Copy)]
pub struct LiftSection {
    middle: [f32; 3],
    /// How much it follows the intersection below: 1 for the intersection itself and the
    /// ends of the roads that touch it, which then stay joined.
    share: f32,
    /// From the middle to the edge of the deck.
    across: [f32; 2],
    /// The first of the sections that cover the deck of that intersection, and their count.
    pad: [u32; 2],
}

/// Triangles that are drawn together, and a box around them.
pub struct Part {
    pub indices: Range<u32>,
    pub low: Vec3,
    pub high: Vec3,
}

#[derive(Default)]
pub struct RoadMesh {
    pub vertices: Vec<RoadVertex>,
    pub indices: Vec<u32>,
    pub parts: Vec<Part>,
    pub sections: Vec<LiftSection>,
}

/// How far a place across the road is from the middle, how far under the deck, and `inside`.
type Rib = [(f32, f32, f32); 7];

fn rib(station: &Station) -> Rib {
    let half = station.section.half;
    let foot = half + station.section.shoulder;
    let apron = foot + APRON_M;
    [
        (-apron, station.depth[0], -1.5),
        (-foot, UNDER_M, -1.0),
        (-half, 0.0, 0.0),
        (0.0, 0.0, half),
        (half, 0.0, 0.0),
        (foot, UNDER_M, -1.0),
        (apron, station.depth[1], -1.5),
    ]
}

/// A part of a road between two intersections, or up to its ends.
#[derive(Clone, Copy, PartialEq)]
pub struct Stretch<'a> {
    /// Where it begins and ends along the road.
    ends: [f32; 2],
    /// The surface that it goes on from at each end, and how much of it there is there.
    from: [Option<(Surface, f32)>; 2],
    /// The intersection at each end.
    pads: [Option<&'a Node>; 2],
}

impl Stretch<'_> {
    /// The share of gravel and of dirt at `s`.
    fn look(&self, own: Surface, s: f32) -> [f32; 2] {
        let mut mixed = look(own);
        for (end, from) in self.ends.iter().zip(&self.from) {
            let Some((other, most)) = *from else {
                continue;
            };
            let share = most * (1.0 - (s - end).abs() / BLEND_M).max(0.0);
            let other = look(other);
            mixed = [0, 1].map(|i| mixed[i] + (other[i] - mixed[i]) * share);
        }
        mixed
    }
}

/// What one mesh is made from: a road without its intersections, or an intersection. Two
/// that are equal give the same mesh.
#[derive(PartialEq)]
pub enum Source<'a> {
    Road(&'a Line, Vec<Stretch<'a>>),
    Pad(&'a Node),
}

#[derive(PartialEq, Eq, PartialOrd, Ord)]
pub enum SourceId {
    Road(RoadId),
    Pad(PointId),
}

impl<'a> Source<'a> {
    /// All the meshes of the roads of `shape`.
    pub fn all(shape: &'a Shape) -> Vec<Self> {
        let mut cuts: Vec<Vec<(f32, f32, &'a Node)>> = vec![Vec::new(); shape.lines.len()];
        let mut joins = vec![[None; 2]; shape.lines.len()];
        for node in &shape.nodes {
            for mouth in &node.mouths {
                if node.is_intersection() {
                    let (a, b) = (mouth.node_s, mouth.edge_s);
                    cuts[mouth.line].push((a.min(b), a.max(b), node));
                } else {
                    let end = usize::from(mouth.node_s > 0.0);
                    let other = node.mouths.iter().find(|other| *other != mouth);
                    joins[mouth.line][end] =
                        other.map(|other| (shape.lines[other.line].surface, 0.5));
                }
            }
        }
        let roads = (shape.lines.iter().zip(cuts).zip(joins)).map(|((line, mut cuts), joins)| {
            cuts.sort_by(|a, b| a.0.total_cmp(&b.0));
            let mut stretches = Vec::new();
            let (mut from, mut other, mut pad) = (0.0, joins[0], None);
            for (low, high, node) in cuts {
                let surface = Some((node.surface, 1.0));
                stretches.push(Stretch {
                    ends: [from, low],
                    from: [other, surface],
                    pads: [pad, Some(node)],
                });
                (from, other, pad) = (high, surface, Some(node));
            }
            stretches.push(Stretch {
                ends: [from, line.length()],
                from: [other, joins[1]],
                pads: [pad, None],
            });
            // Nothing is left of what lies between the two halves of an intersection.
            stretches.retain(|stretch| stretch.ends[1] - stretch.ends[0] > 0.01);
            Self::Road(line, stretches)
        });
        let pads = (shape.nodes.iter())
            .filter(|node| node.is_intersection())
            .map(Self::Pad);
        roads.chain(pads).collect()
    }

    pub fn id(&self) -> SourceId {
        match self {
            Self::Road(line, _) => SourceId::Road(line.id),
            Self::Pad(node) => SourceId::Pad(node.point),
        }
    }

    pub fn mesh(&self) -> RoadMesh {
        let mut mesh = RoadMesh::default();
        match self {
            Self::Road(line, stretches) => {
                for stretch in stretches {
                    mesh.add_stretch(line, stretch);
                }
            }
            Self::Pad(node) => mesh.add_pad(node),
        }
        mesh
    }
}

impl RoadMesh {
    fn add_stretch(&mut self, line: &Line, stretch: &Stretch) {
        let first = self.vertices.len();
        let [from, to] = stretch.ends;
        let between = (line.stations.iter()).filter(|station| {
            // Not so near an end that the triangles have no length.
            station.s > from + 0.05 && station.s < to - 0.05
        });
        let stations: Vec<Station> = (std::iter::once(line.at(from)))
            .chain(between.copied())
            .chain([line.at(to)])
            .collect();
        let last = stations.len() - 1;
        let normals: Vec<Vec3> = (0..=last)
            .map(|i| {
                let (a, b) = (&stations[i.max(1) - 1], &stations[(i + 1).min(last)]);
                let climb = (b.y - a.y) / (b.s - a.s).max(1e-3);
                let run = stations[i].direction * climb;
                Vec3::new(-run.x, 1.0, -run.y).normalize()
            })
            .collect();
        let look = |station: &Station| stretch.look(line.surface, station.s);
        let pads = stretch
            .pads
            .map(|pad| pad.map(|node| self.add_spokes(node)));
        let blend = LIFT_BLEND_M.min(0.5 * (to - from));
        let first_section = self.sections.len() as u32;
        for station in &stations {
            let near = if station.s - from < to - station.s {
                0
            } else {
                1
            };
            let away = (station.s - stretch.ends[near]).abs();
            self.sections.push(LiftSection {
                middle: [station.at.x, station.y, station.at.y],
                share: pads[near].map_or(0.0, |_| (1.0 - away / blend).max(0.0)),
                across: (station.side() * station.section.half).to_array(),
                pad: pads[near].unwrap_or_default(),
            });
        }
        let last_section = first_section + last as u32;
        // Beyond an end that no other road goes on from, the deck goes down like its sides.
        if from == 0.0 && !line.shared[0] {
            let end = &stations[0];
            for (beyond, under) in end_ribs(end) {
                self.rib(end, -beyond, under, normals[0], look(end), first_section);
            }
        }
        for ((station, &normal), section) in stations.iter().zip(&normals).zip(first_section..) {
            self.rib(station, 0.0, 0.0, normal, look(station), section);
        }
        if to == line.length() && !line.shared[1] {
            let end = &stations[last];
            for (beyond, under) in end_ribs(end).into_iter().rev() {
                self.rib(end, beyond, under, normals[last], look(end), last_section);
            }
        }
        self.join_ribs(first);
    }

    /// Adds sections that cover the deck of an intersection, each from its middle to its edge.
    /// Returns which they are.
    fn add_spokes(&mut self, node: &Node) -> [u32; 2] {
        let first = self.sections.len();
        let step = node.rim.len().div_ceil(SPOKES).max(1);
        for rim in node.rim.iter().step_by(step) {
            let middle = 0.5 * (node.at + rim.at);
            self.sections.push(LiftSection {
                middle: [middle.x, node.y, middle.y],
                share: 0.0,
                across: (rim.at - middle).to_array(),
                pad: [0; 2],
            });
        }
        [first, self.sections.len() - first].map(|i| i as u32)
    }

    /// The level deck of an intersection, as a fan around its point, and its shoulders.
    fn add_pad(&mut self, node: &Node) {
        let [gravel, dirt] = look(node.surface);
        let pad = self.add_spokes(node);
        let section = self.sections.len() as u32;
        self.sections.push(LiftSection {
            middle: [node.at.x, node.y, node.at.y],
            share: 1.0,
            across: [0.0; 2],
            pad,
        });
        let mut add = |at: Vec2, under: f32, inside: f32| {
            self.vertices.push(RoadVertex {
                position: [at.x, node.y - under, at.y],
                normal: [0.0, 1.0, 0.0],
                inside,
                gravel,
                dirt,
                section,
            });
        };
        add(node.at, 0.0, node.section.half);
        for rim in &node.rim {
            let foot = rim.at + rim.out * rim.shoulder;
            add(rim.at, 0.0, rim.inside);
            add(foot, UNDER_M, -1.0);
            add(foot + rim.out * APRON_M, rim.depth, -1.5);
        }
        let count = node.rim.len();
        for (i, rim) in node.rim.iter().enumerate() {
            let next = (i + 1) % count;
            let (a, b) = (1 + 3 * i as u32, 1 + 3 * next as u32);
            self.indices.extend([0, b, a]);
            if rim.out != Vec2::ZERO && node.rim[next].out != Vec2::ZERO {
                for k in 0..2 {
                    let (a, b) = (a + k, b + k);
                    self.indices.extend([a, b, b + 1, a, b + 1, a + 1]);
                }
            }
        }
        self.end_part(0, 0..self.vertices.len());
    }

    /// Closes the part that begins at the index `from` and has these vertices.
    fn end_part(&mut self, from: usize, vertices: Range<usize>) {
        let corners = self.vertices[vertices].iter();
        let (low, high) = corners
            .map(|v| Vec3::from_array(v.position))
            .fold((Vec3::INFINITY, Vec3::NEG_INFINITY), |(low, high), p| {
                (low.min(p), high.max(p))
            });
        self.parts.push(Part {
            indices: from as u32..self.indices.len() as u32,
            low,
            high,
        });
    }

    /// Adds the vertices across the road at a station, or `beyond` it and `under` its deck.
    fn rib(
        &mut self,
        station: &Station,
        beyond: f32,
        under: f32,
        normal: Vec3,
        look: [f32; 2],
        section: u32,
    ) {
        for (across, down, inside) in rib(station) {
            let at = station.at + station.side() * across + station.direction * beyond;
            let inside = match under {
                0.0 => inside,
                UNDER_M => inside.min(-1.0),
                _ => -1.5,
            };
            self.vertices.push(RoadVertex {
                position: [at.x, station.y - down.max(under), at.y],
                normal: normal.to_array(),
                inside,
                gravel: look[0],
                dirt: look[1],
                section,
            });
        }
    }

    /// The triangles between each rib and the next one, from the vertex `start`.
    fn join_ribs(&mut self, start: usize) {
        const WIDE: usize = size_of::<Rib>() / size_of::<(f32, f32, f32)>();
        let ribs = (self.vertices.len() - start) / WIDE;
        for first in (0..ribs - 1).step_by(PART) {
            let end = (first + PART).min(ribs - 1);
            let from = self.indices.len();
            for row in first..end {
                for k in 0..WIDE - 1 {
                    let a = (start + row * WIDE + k) as u32;
                    let c = a + WIDE as u32;
                    self.indices.extend([a, a + 1, c + 1, a, c + 1, c]);
                }
            }
            self.end_part(from, start + first * WIDE..start + (end + 1) * WIDE);
        }
    }
}

/// How far beyond a free end, and how far under the deck, its ribs are, from the outside in.
fn end_ribs(end: &Station) -> [(f32, f32); 2] {
    let foot = end.section.shoulder;
    let [a, b] = end.depth;
    [(foot + APRON_M, a.max(b)), (foot, UNDER_M)]
}

/// The share of gravel and of dirt.
fn look(surface: Surface) -> [f32; 2] {
    match surface {
        Surface::Asphalt => [0.0, 0.0],
        Surface::Gravel => [1.0, 0.0],
        Surface::Dirt => [0.0, 1.0],
    }
}
