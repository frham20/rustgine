//! The triangles of the roads. The deck is at the height of the stations; the shoulders go
//! down to the ground that is dug under it, and on below, so that what one sees as the edge
//! of a road is the line where it meets the ground, wherever the ground is.

use super::{
    carve::UNDER_M,
    network::Surface,
    shape::{Line, Station},
};
use glam::Vec3;
use std::ops::Range;

/// The apron around the shoulders, which goes on under the ground: on a wide grid the
/// ground can lie lower than it should.
const APRON_M: f32 = 0.75;
const APRON_DEPTH_M: f32 = 1.6;
/// Stations of a road whose triangles are drawn or not as a whole.
const PART: usize = 64;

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
}

/// How far a place across the road is from the middle, how far under the deck, and `inside`.
type Rib = [(f32, f32, f32); 7];

fn rib(station: &Station) -> Rib {
    let half = station.section.half;
    let foot = half + station.section.shoulder;
    let apron = foot + APRON_M;
    [
        (-apron, UNDER_M + APRON_DEPTH_M, -1.5),
        (-foot, UNDER_M, -1.0),
        (-half, 0.0, 0.0),
        (0.0, 0.0, half),
        (half, 0.0, 0.0),
        (foot, UNDER_M, -1.0),
        (apron, UNDER_M + APRON_DEPTH_M, -1.5),
    ]
}

impl RoadMesh {
    pub fn of_line(line: &Line) -> Self {
        let mut mesh = Self::default();
        let stations = &line.stations;
        let last = stations.len() - 1;
        let look = look(line.surface);
        let normals: Vec<Vec3> = (0..=last)
            .map(|i| {
                let (a, b) = (&stations[i.max(1) - 1], &stations[(i + 1).min(last)]);
                let climb = (b.y - a.y) / (b.s - a.s).max(1e-3);
                let run = stations[i].direction * climb;
                Vec3::new(-run.x, 1.0, -run.y).normalize()
            })
            .collect();
        // Beyond an end that no other road goes on from, the deck goes down like its sides.
        if !line.shared[0] {
            for (beyond, under) in end_ribs(&stations[0]) {
                mesh.rib(&stations[0], -beyond, under, normals[0], look);
            }
        }
        for (station, &normal) in stations.iter().zip(&normals) {
            mesh.rib(station, 0.0, 0.0, normal, look);
        }
        if !line.shared[1] {
            for (beyond, under) in end_ribs(&stations[last]).into_iter().rev() {
                mesh.rib(&stations[last], beyond, under, normals[last], look);
            }
        }
        mesh.join_ribs();
        mesh
    }

    /// Adds the vertices across the road at a station, or `beyond` it and `under` its deck.
    fn rib(&mut self, station: &Station, beyond: f32, under: f32, normal: Vec3, look: [f32; 2]) {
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
            });
        }
    }

    /// The triangles between each rib and the next one.
    fn join_ribs(&mut self) {
        const WIDE: usize = size_of::<Rib>() / size_of::<(f32, f32, f32)>();
        let ribs = self.vertices.len() / WIDE;
        for first in (0..ribs - 1).step_by(PART) {
            let end = (first + PART).min(ribs - 1);
            let from = self.indices.len() as u32;
            for row in first..end {
                for k in 0..WIDE - 1 {
                    let a = (row * WIDE + k) as u32;
                    let c = a + WIDE as u32;
                    self.indices.extend([a, a + 1, c + 1, a, c + 1, c]);
                }
            }
            let corners = self.vertices[first * WIDE..(end + 1) * WIDE].iter();
            let (low, high) = corners
                .map(|v| Vec3::from_array(v.position))
                .fold((Vec3::INFINITY, Vec3::NEG_INFINITY), |(low, high), p| {
                    (low.min(p), high.max(p))
                });
            self.parts.push(Part {
                indices: from..self.indices.len() as u32,
                low,
                high,
            });
        }
    }
}

/// How far beyond a free end, and how far under the deck, its ribs are, from the outside in.
fn end_ribs(end: &Station) -> [(f32, f32); 2] {
    let foot = end.section.shoulder;
    [(foot + APRON_M, UNDER_M + APRON_DEPTH_M), (foot, UNDER_M)]
}

/// The share of gravel and of dirt.
fn look(surface: Surface) -> [f32; 2] {
    match surface {
        Surface::Asphalt => [0.0, 0.0],
        Surface::Gravel => [1.0, 0.0],
        Surface::Dirt => [0.0, 1.0],
    }
}
