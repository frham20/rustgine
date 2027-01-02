//! What the roads cover, by square of the map plane, to know at once whether a place is on
//! a road: for the trees and the grass that keep off it, the water that does not flow over
//! it, and the feet of who walks there. The grass asks the same buffers on the GPU, see
//! `road_cover.hlsli`.

use super::{
    carve::UNDER_M,
    network::Surface,
    shape::{Line, Node},
};
use glam::{IVec2, UVec2, Vec2};
use std::collections::HashSet;

/// How far the trunks of the forest stay from the shoulders, for the crowns to end beside
/// the road.
const TREES_OFF_M: f32 = 3.5;
/// The least side of a square, in metres.
const TILE_M: f32 = 16.0;
/// The most squares along a side of the box around all the roads.
const MOST_TILES: f32 = 256.0;
/// How far a piece goes on beyond its ends, for no gap to open on the outside of a curve.
const OVERLAP_M: f32 = 1.0;

/// A stretch of road between two stations, or a triangle of the deck of an intersection.
/// Matches `RoadPiece` in the shader.
#[repr(C)]
#[derive(Clone, Copy, PartialEq, Debug)]
pub struct Piece {
    from: Vec2,
    to: Vec2,
    /// The third corner of a triangle, whose first side is the edge of the deck; the start
    /// again for a road.
    corner: Vec2,
    /// Half the width of the deck at both ends, 0 for a triangle.
    halves: [f32; 2],
    heights: [f32; 2],
    shoulder: f32,
}

impl Piece {
    /// How far `p` is from the deck, 0 or less on it, how far beyond the ends of this piece,
    /// and how high the deck is there.
    fn deck(&self, p: Vec2) -> (f32, f32, f32) {
        let along = self.to - self.from;
        let length = along.length().max(1e-4);
        let along = along / length;
        let s = (p - self.from).dot(along);
        let t = (s / length).clamp(0.0, 1.0);
        let mix = |[a, b]: [f32; 2]| a + (b - a) * t;
        let aside = (p - self.from).perp_dot(along).abs() - mix(self.halves);
        let beyond = (-s).max(s - length);
        let distance = if self.holds(p) {
            0.0
        } else {
            aside.max(beyond - OVERLAP_M)
        };
        (distance, beyond, mix(self.heights))
    }

    fn bits(&self) -> [u32; 11] {
        let [a, b] = self.halves;
        let [low, high] = self.heights;
        let (from, to, corner) = (self.from, self.to, self.corner);
        [
            from.x,
            from.y,
            to.x,
            to.y,
            corner.x,
            corner.y,
            a,
            b,
            low,
            high,
            self.shoulder,
        ]
        .map(f32::to_bits)
    }

    fn holds(&self, p: Vec2) -> bool {
        let corners = [self.from, self.to, self.corner];
        let sides = [0, 1, 2].map(|i| {
            let (a, b) = (corners[i], corners[(i + 1) % 3]);
            (b - a).perp_dot(p - a)
        });
        self.corner != self.from
            && (sides.iter().all(|&side| side >= 0.0) || sides.iter().all(|&side| side <= 0.0))
    }

    /// The box that it covers with its shoulders.
    fn extent(&self) -> (Vec2, Vec2) {
        let reach = self.halves[0].max(self.halves[1]).max(OVERLAP_M) + self.shoulder;
        (
            self.from.min(self.to).min(self.corner) - reach,
            self.from.max(self.to).max(self.corner) + reach,
        )
    }
}

/// The pieces of all the roads, by square.
#[derive(Clone, PartialEq, Default, Debug)]
pub struct Cover {
    origin: Vec2,
    tile_m: f32,
    tiles: UVec2,
    /// Where the pieces of each square start, and the end of the last ones.
    starts: Vec<u32>,
    pieces: Vec<Piece>,
    /// What each of `pieces` is made of, which the shader has no use for.
    surfaces: Vec<Surface>,
}

impl Cover {
    pub(super) fn new(lines: &[Line], nodes: &[Node]) -> Self {
        let mut all: Vec<Piece> = Vec::new();
        let mut made_of: Vec<Surface> = Vec::new();
        for line in lines {
            made_of.extend(line.stations.windows(2).map(|_| line.surface));
            all.extend(line.stations.windows(2).map(|pair| Piece {
                from: pair[0].at,
                to: pair[1].at,
                corner: pair[0].at,
                halves: [pair[0].section.half, pair[1].section.half],
                heights: [pair[0].y, pair[1].y],
                shoulder: pair[0].section.shoulder.max(pair[1].section.shoulder),
            }));
        }
        for node in nodes {
            made_of.extend(std::iter::repeat_n(node.surface, node.rim.len()));
            all.extend((0..node.rim.len()).map(|i| {
                let (a, b) = (&node.rim[i], &node.rim[(i + 1) % node.rim.len()]);
                Piece {
                    from: a.at,
                    to: b.at,
                    corner: node.at,
                    halves: [0.0; 2],
                    heights: [node.y; 2],
                    shoulder: a.shoulder.min(b.shoulder),
                }
            }));
        }
        if all.is_empty() {
            return Self::default();
        }
        let (low, high) = (all.iter().map(Piece::extent))
            .reduce(|a, b| (a.0.min(b.0), a.1.max(b.1)))
            .expect("there are pieces");
        let tile_m = ((high - low).max_element() / MOST_TILES).max(TILE_M);
        let mut cover = Self {
            origin: low,
            tile_m,
            tiles: ((high - low) / tile_m).as_uvec2() + 1,
            ..Self::default()
        };
        let mut placed: Vec<(u32, u32)> = Vec::new();
        let mut starts = vec![0u32; cover.tiles.element_product() as usize + 1];
        for (i, piece) in (0..).zip(&all) {
            let (low, high) = piece.extent();
            for tile in cover.tiles_of(low, high) {
                placed.push((tile, i));
                starts[tile as usize + 1] += 1;
            }
        }
        for tile in 1..starts.len() {
            starts[tile] += starts[tile - 1];
        }
        // The pieces of a square stay in the order of the roads.
        let mut next = starts.clone();
        cover.pieces = vec![all[0]; placed.len()];
        cover.surfaces = vec![made_of[0]; placed.len()];
        for (tile, i) in placed {
            let to = &mut next[tile as usize];
            cover.pieces[*to as usize] = all[i as usize];
            cover.surfaces[*to as usize] = made_of[i as usize];
            *to += 1;
        }
        cover.starts = starts;
        cover
    }

    /// The squares that a box touches.
    fn tiles_of(&self, low: Vec2, high: Vec2) -> impl Iterator<Item = u32> {
        let tile = |at: Vec2| ((at - self.origin) / self.tile_m).floor().as_ivec2();
        let wide = self.tiles.as_ivec2();
        let (low, high) = (tile(low).max(IVec2::ZERO), tile(high).min(wide - 1));
        (low.y..=high.y).flat_map(move |z| (low.x..=high.x).map(move |x| (z * wide.x + x) as u32))
    }

    fn near(&self, p: Vec2, reach: f32) -> impl Iterator<Item = &Piece> {
        let tiles = (!self.pieces.is_empty()).then(|| self.tiles_of(p - reach, p + reach));
        (tiles.into_iter().flatten()).flat_map(|tile| self.square(tile as usize))
    }

    /// The pieces that touch a square.
    fn square(&self, tile: usize) -> &[Piece] {
        &self.pieces[self.starts[tile] as usize..self.starts[tile + 1] as usize]
    }

    /// Whether a road, with its shoulders, is less than `reach` metres from `p`.
    pub fn is_near(&self, p: Vec2, reach: f32) -> bool {
        self.near(p, reach)
            .any(|piece| piece.deck(p).0 - piece.shoulder < reach)
    }

    /// Whether the forest keeps off `p`.
    pub fn clears(&self, p: Vec2) -> bool {
        self.is_near(p, TREES_OFF_M)
    }

    /// Boxes around what grows or flows otherwise with `other` in the place of these roads.
    pub fn changes(&self, other: &Self) -> Vec<(Vec2, Vec2)> {
        let layout = |cover: &Self| (cover.origin, cover.tile_m, cover.tiles);
        let mut changed: Vec<&Piece> = Vec::new();
        if layout(self) == layout(other) {
            // A piece is then in the same squares of both.
            for tile in 0..self.tiles.element_product() as usize {
                let (old, new) = (self.square(tile), other.square(tile));
                if old != new {
                    changed.extend(old.iter().filter(|piece| !new.contains(piece)));
                    changed.extend(new.iter().filter(|piece| !old.contains(piece)));
                }
            }
        } else {
            let known =
                |cover: &Self| -> HashSet<_> { cover.pieces.iter().map(Piece::bits).collect() };
            let (old, new) = (known(self), known(other));
            changed.extend((self.pieces.iter()).filter(|piece| !new.contains(&piece.bits())));
            changed.extend((other.pieces.iter()).filter(|piece| !old.contains(&piece.bits())));
        }
        (changed.into_iter())
            .map(|piece| {
                let (low, high) = piece.extent();
                (low - TREES_OFF_M, high + TREES_OFF_M)
            })
            .collect()
    }

    /// How high the road stands at `p`, on its deck or on its shoulders, which go down to
    /// the ground.
    pub fn height(&self, p: Vec2) -> Option<f32> {
        self.near(p, 0.0)
            .map(|piece| (piece.deck(p), piece.shoulder))
            .filter(|&((distance, ..), shoulder)| distance <= 0.0 || distance < shoulder)
            // A piece goes on a little beyond its ends, but there the next one knows better.
            .min_by(|(a, _), (b, _)| a.0.max(a.1).total_cmp(&b.0.max(b.1)))
            .map(|((distance, _, y), shoulder)| {
                y - UNDER_M * distance.max(0.0) / shoulder.max(1e-3)
            })
    }

    /// What the deck at `p` is made of, if `p` is on one. The shoulders, which look like
    /// the ground around them, are not part of it.
    pub fn surface(&self, p: Vec2) -> Option<Surface> {
        if self.pieces.is_empty() {
            return None;
        }
        (self.tiles_of(p, p))
            .flat_map(|tile| {
                let tile = tile as usize;
                self.starts[tile] as usize..self.starts[tile + 1] as usize
            })
            .map(|i| (self.pieces[i].deck(p), self.surfaces[i]))
            .filter(|&((distance, ..), _)| distance <= 0.0)
            .min_by(|(a, _), (b, _)| a.1.total_cmp(&b.1))
            .map(|(_, surface)| surface)
    }

    /// The squares as the shader reads them: the origin, the side of a square, how many
    /// there are along X and Z, then `starts`.
    pub fn table(&self) -> Vec<u32> {
        let mut table = vec![
            self.origin.x.to_bits(),
            self.origin.y.to_bits(),
            self.tile_m.to_bits(),
            self.tiles.x,
            self.tiles.y,
        ];
        table.extend_from_slice(&self.starts);
        table
    }

    pub fn pieces(&self) -> &[Piece] {
        &self.pieces
    }
}
