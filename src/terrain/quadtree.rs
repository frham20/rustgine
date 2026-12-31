//! The quadtree of the ground: which patches a frame draws, and at which level.
//!
//! A patch is a square of `PATCH_CELLS` quads. At level 0 they are the cells of the
//! map, and each level doubles their size. The tree is a square that may go past the
//! edge of a map whose size is not a power of two: the shader clips the rest.

use super::map::{DirtyRect, TerrainMap, CELL_BLOCK};
use glam::{Mat4, UVec2, Vec2, Vec3, Vec4};
use rayon::prelude::*;

/// Quads along each side of a patch. `terrain_surface.hlsli` has the same value.
pub const PATCH_CELLS: u32 = 32;
const _: () = assert!(CELL_BLOCK.is_multiple_of(PATCH_CELLS));
pub const PATCH_TRIANGLES: u32 = 2 * PATCH_CELLS * PATCH_CELLS;

/// The lowest and the highest height of the squares of each level, up to the one that
/// covers the whole map.
pub struct Pyramid {
    levels: Vec<Extents>,
}

/// The extents of the squares of one level, row by row.
struct Extents {
    side: u32,
    ranges: Vec<[f32; 2]>,
}

fn join(a: [f32; 2], b: [f32; 2]) -> [f32; 2] {
    [a[0].min(b[0]), a[1].max(b[1])]
}

const NOTHING: [f32; 2] = [f32::MAX, f32::MIN];

/// What a patch as `terrain_vs` reads it keeps of its square, without its sides.
const SQUARE_BITS: u32 = 0x00ff_ffff;

/// A square of the tree: its column and row among those of its level.
pub fn square_key(level: u32, x: u32, z: u32) -> u32 {
    x | z << 10 | level << 20
}

/// The square of a patch.
pub fn square_of(patch: u32) -> u32 {
    patch & SQUARE_BITS
}

/// The heights under a square of level 0, borders included.
fn leaf(map: &TerrainMap, x: u32, z: u32) -> [f32; 2] {
    let (x, z) = (x * PATCH_CELLS, z * PATCH_CELLS);
    // Four at a time: a stroke or a road goes over millions of samples.
    let (mut low, mut high) = (Vec4::MAX, Vec4::MIN);
    for z in z..=z + PATCH_CELLS {
        let row = &map.heights[map.index(x, z)..=map.index(x + PATCH_CELLS, z)];
        let (fours, rest) = row.as_chunks::<4>();
        let fours = fours.iter().map(|&four| Vec4::from_array(four));
        for heights in fours.chain(rest.iter().map(|&h| Vec4::splat(h))) {
            low = low.min(heights);
            high = high.max(heights);
        }
    }
    [low.min_element(), high.max_element()]
}

impl Extents {
    /// The range of the four squares below a square of the next level.
    fn joined(&self, x: u32, z: u32) -> [f32; 2] {
        [(0, 0), (1, 0), (0, 1), (1, 1)]
            .into_iter()
            .map(|(i, j)| (2 * x + i, 2 * z + j))
            .filter(|&(x, z)| x < self.side && z < self.side)
            .map(|(x, z)| self.ranges[(z * self.side + x) as usize])
            .fold(NOTHING, join)
    }
}

impl Pyramid {
    pub fn new(map: &TerrainMap) -> Self {
        let side = map.cells / PATCH_CELLS;
        let mut levels = vec![Extents {
            side,
            ranges: (0..side * side)
                .into_par_iter()
                .map(|i| leaf(map, i % side, i / side))
                .collect(),
        }];
        while let Some(below) = levels.last().filter(|below| below.side > 1) {
            let side = below.side.div_ceil(2);
            let ranges = (0..side * side)
                .map(|i| below.joined(i % side, i / side))
                .collect();
            levels.push(Extents { side, ranges });
        }
        Self { levels }
    }

    /// Follows an edit of the samples of `rect`.
    pub fn update(&mut self, map: &TerrainMap, rect: DirtyRect) {
        // A sample on a border belongs to the squares on both sides.
        let mut min = rect.min.saturating_sub(UVec2::ONE) / PATCH_CELLS;
        let mut max = ((rect.max - 1) / PATCH_CELLS).min(UVec2::splat(self.levels[0].side - 1));
        for level in 0..self.levels.len() {
            let (below, rest) = self.levels.split_at_mut(level);
            let Extents { side, ranges } = &mut rest[0];
            ranges
                .par_chunks_mut(*side as usize)
                .enumerate()
                .skip(min.y as usize)
                .take((max.y - min.y + 1) as usize)
                .for_each(|(z, row)| {
                    for x in min.x..=max.x {
                        row[x as usize] = match below.last() {
                            Some(below) => below.joined(x, z as u32),
                            None => leaf(map, x, z as u32),
                        };
                    }
                });
            (min, max) = (min / 2, max / 2);
        }
    }

    /// The coarsest level, whose only square covers the map.
    pub fn top(&self) -> u32 {
        self.levels.len() as u32 - 1
    }

    fn range(&self, level: u32, x: u32, z: u32) -> [f32; 2] {
        let extents = &self.levels[level as usize];
        extents.ranges[(z * extents.side + x) as usize]
    }

    /// The distance from `eye` to the nearest box around the ground under a square of
    /// level 0. It is never more than the distance to the ground, and it changes no
    /// faster than `eye` moves.
    pub fn distance(&self, map: &TerrainMap, eye: Vec3) -> f32 {
        let mut nearest = f32::MAX;
        self.approach(map, eye, [self.top(), 0, 0], &mut nearest);
        nearest.sqrt()
    }

    fn approach(&self, map: &TerrainMap, eye: Vec3, square: [u32; 3], nearest: &mut f32) {
        let [level, x, z] = square;
        let Some(below) = level.checked_sub(1) else {
            *nearest = nearest.min(self.away(map, eye, square));
            return;
        };
        let side = self.levels[below as usize].side;
        let mut squares = [(0, 0), (1, 0), (0, 1), (1, 1)]
            .map(|(i, j)| [below, 2 * x + i, 2 * z + j])
            .map(|square| {
                let away = if square[1] < side && square[2] < side {
                    self.away(map, eye, square)
                } else {
                    f32::MAX
                };
                (away, square)
            });
        squares.sort_by(|a, b| a.0.total_cmp(&b.0));
        for (away, square) in squares {
            if away < *nearest {
                self.approach(map, eye, square, nearest);
            }
        }
    }

    /// The squared distance from `eye` to the box of a square.
    fn away(&self, map: &TerrainMap, eye: Vec3, [level, x, z]: [u32; 3]) -> f32 {
        let size = PATCH_CELLS << level;
        let end = |i: u32| ((i + 1) * size).min(map.cells);
        let [low, high] = self.range(level, x, z);
        let lo = map.position(x * size, z * size);
        let hi = map.position(end(x), end(z));
        let (lo, hi) = (Vec3::new(lo.x, low, lo.y), Vec3::new(hi.x, high, hi.y));
        eye.distance_squared(eye.clamp(lo, hi))
    }
}

/// What decides the level of the ground at each place.
#[derive(Clone, Copy, PartialEq, Debug)]
pub struct Lod {
    cells: u32,
    step_m: f32,
    /// The coarsest level.
    pub top: u32,
    /// The camera, seen from above.
    eye: Vec2,
    /// The distance up to which patches of level 0 are drawn. The reach of each level is
    /// twice that of the one below.
    pub reach_m: f32,
    /// The least distance from the camera to any of the ground: from high up, nothing is
    /// drawn in more detail than that asks for.
    pub near_m: f32,
}

impl Lod {
    /// Whether the two differ only by where the camera is.
    pub fn same_setup(&self, other: &Self) -> bool {
        (self.cells, self.step_m, self.top, self.reach_m)
            == (other.cells, other.step_m, other.top, other.reach_m)
    }

    /// The least reach of a level, in quads of its own.
    ///
    /// Two patches that touch are then at most a level apart, and their common edge is
    /// the same. Take a patch of level `l`, of 32 quads, with a reach of `r` quads. Its
    /// parent splits, so the nearest place of the parent is within `r`, and the farthest
    /// one within `r` plus the diagonal, 64 √2 = 91 quads of level `l`. What is next to it
    /// at level `l + 1` has a reach of `2 r` and must not have begun to turn into level
    /// `l + 2` there, at 0.7 × 2 `r`: `r + 91 < 1.4 r` holds from 228 on. And it does not
    /// split, so it is beyond `r`, where level `l` has fully turned into level `l + 1`.
    pub const MIN_DETAIL: u32 = 256;
    pub const DEFAULT_DETAIL: u32 = 256;
    pub const MAX_DETAIL: u32 = 768;

    /// The levels of `map` seen from `eye`, when a level reaches `detail` of its own quads.
    pub fn new(map: &TerrainMap, pyramid: &Pyramid, detail: u32, eye: Vec3) -> Self {
        Self {
            cells: map.cells,
            step_m: map.step_m,
            top: pyramid.top(),
            eye: Vec2::new(eye.x, eye.z),
            reach_m: detail.max(Self::MIN_DETAIL) as f32 * map.step_m,
            near_m: pyramid.distance(map, eye),
        }
    }

    /// The corners of a square, seen from above.
    fn corners(&self, level: u32, x: u32, z: u32) -> [Vec2; 2] {
        let cells = (PATCH_CELLS << level) as f32;
        let lo = (UVec2::new(x, z).as_vec2() * cells - 0.5 * self.cells as f32) * self.step_m;
        [lo, lo + cells * self.step_m]
    }

    /// Whether the patches of a square are of a finer level than its own. Only the place
    /// seen from above counts, so that the shader can tell it too, in `groundLevel`.
    fn splits(&self, level: u32, x: u32, z: u32) -> bool {
        let Some(below) = level.checked_sub(1) else {
            return false;
        };
        let [lo, hi] = self.corners(level, x, z);
        let away = (lo - self.eye).max(self.eye - hi).max(Vec2::ZERO).length();
        away.max(self.near_m) < self.reach_m * (1u32 << below) as f32
    }

    /// Whether the square of the same level next to a patch is part of a coarser one.
    fn is_coarser(&self, level: u32, x: Option<u32>, z: Option<u32>) -> bool {
        let (Some(x), Some(z)) = (x, z) else {
            return false;
        };
        let size = PATCH_CELLS << level;
        level < self.top
            && x * size < self.cells
            && z * size < self.cells
            && !self.splits(level + 1, x / 2, z / 2)
    }

    /// A patch as `terrain_vs` reads it.
    fn pack(&self, level: u32, x: u32, z: u32) -> u32 {
        let sides = [
            self.is_coarser(level, x.checked_sub(1), Some(z)),
            self.is_coarser(level, Some(x + 1), Some(z)),
            self.is_coarser(level, Some(x), z.checked_sub(1)),
            self.is_coarser(level, Some(x), Some(z + 1)),
        ];
        let coarser = (0..4).map(|side| u32::from(sides[side]) << side);
        square_key(level, x, z) | coarser.sum::<u32>() << 24
    }
}

/// What a camera or a shadow cascade sees.
pub struct View {
    planes: [Vec4; 6],
    /// Where the round Earth lowers the ground from, and by how much per square metre.
    drop: (Vec2, f32),
}

impl View {
    pub fn new(projection: &[f32; 16], eye: Vec3, drop_per_square_metre: f32) -> Self {
        Self {
            planes: crate::camera::frustum_planes(Mat4::from_cols_array(projection)),
            drop: (Vec2::new(eye.x, eye.z), drop_per_square_metre),
        }
    }

    /// Whether something of a box may be in view.
    fn sees(&self, [lo, hi]: [Vec2; 2], [low, high]: [f32; 2]) -> bool {
        let (eye, drop) = self.drop;
        let near = (lo - eye).max(eye - hi).max(Vec2::ZERO);
        let far = (eye - lo).abs().max((hi - eye).abs());
        let lo = Vec3::new(lo.x, low - drop * far.length_squared(), lo.y);
        let hi = Vec3::new(hi.x, high - drop * near.length_squared(), hi.y);
        self.planes.iter().all(|plane| {
            let normal = plane.truncate();
            let farthest = Vec3::select(normal.cmpgt(Vec3::ZERO), hi, lo);
            normal.dot(farthest) + plane.w >= 0.0
        })
    }
}

/// Puts into `patches` those that each view draws, as `terrain_vs` reads them, in place
/// of what they held, whose room they keep.
pub fn select<const N: usize>(
    pyramid: &Pyramid,
    lod: &Lod,
    views: &[Option<View>; N],
    patches: &mut [Vec<u32>; N],
) {
    patches.iter_mut().for_each(Vec::clear);
    let all = (0..N).filter(|&view| views[view].is_some());
    let all = all.fold(0, |all, view| all | 1 << view);
    visit(pyramid, lod, views, [pyramid.top(), 0, 0], all, patches);
}

/// The patches that a view draws of what only lies on some squares, as the water:
/// those of the ground, with the same levels, where `range` gives the lowest and
/// highest of it in a square and what the square covers. It is what `select` does
/// with other heights.
pub fn select_within(
    lod: &Lod,
    view: &View,
    range: &impl Fn(u32) -> Option<[f32; 2]>,
    patches: &mut impl FnMut(u32),
) {
    within(lod, view, [lod.top, 0, 0], range, patches);
}

fn within(
    lod: &Lod,
    view: &View,
    [level, x, z]: [u32; 3],
    range: &impl Fn(u32) -> Option<[f32; 2]>,
    patches: &mut impl FnMut(u32),
) {
    let size = PATCH_CELLS << level;
    if x * size >= lod.cells || z * size >= lod.cells {
        return;
    }
    let Some(heights) = range(square_key(level, x, z)) else {
        return;
    };
    if !view.sees(lod.corners(level, x, z), heights) {
        return;
    }
    if lod.splits(level, x, z) {
        for (i, j) in [(0, 0), (1, 0), (0, 1), (1, 1)] {
            let square = [level - 1, 2 * x + i, 2 * z + j];
            within(lod, view, square, range, patches);
        }
        return;
    }
    patches(lod.pack(level, x, z));
}

/// Adds the patches of a square for the views of the bit field `seen`, which are those
/// that see the square around it.
fn visit<const N: usize>(
    pyramid: &Pyramid,
    lod: &Lod,
    views: &[Option<View>; N],
    [level, x, z]: [u32; 3],
    seen: u32,
    patches: &mut [Vec<u32>; N],
) {
    let size = PATCH_CELLS << level;
    if x * size >= lod.cells || z * size >= lod.cells {
        return;
    }
    let corners = lod.corners(level, x, z);
    let range = pyramid.range(level, x, z);
    let mut seeing = 0;
    for (i, view) in views.iter().enumerate() {
        let looks = view.as_ref().filter(|_| seen >> i & 1 != 0);
        if looks.is_some_and(|view| view.sees(corners, range)) {
            seeing |= 1 << i;
        }
    }
    if seeing == 0 {
        return;
    }
    if lod.splits(level, x, z) {
        for (i, j) in [(0, 0), (1, 0), (0, 1), (1, 1)] {
            let square = [level - 1, 2 * x + i, 2 * z + j];
            visit(pyramid, lod, views, square, seeing, patches);
        }
        return;
    }
    let patch = lod.pack(level, x, z);
    for (i, patches) in patches.iter_mut().enumerate() {
        if seeing >> i & 1 != 0 {
            patches.push(patch);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::HashMap;

    /// As `MORPH_START` in `terrain_surface.hlsli`.
    const MORPH_START: f32 = 0.7;

    /// The height of a vertex of a patch, as `drawnHeight` in `terrain_surface.hlsli`.
    fn drawn(map: &TerrainMap, lod: &Lod, p: [u32; 2], level: u32) -> f32 {
        let sample = |x: u32, z: u32| map.height(x.min(map.cells), z.min(map.cells));
        let own = sample(p[0], p[1]);
        let odd = p.map(|c| (c >> level & 1) << level);
        if level >= lod.top || odd == [0, 0] {
            return own;
        }
        let place = (UVec2::from(p).as_vec2() - 0.5 * map.cells as f32) * map.step_m;
        let away = place.distance(lod.eye).max(lod.near_m);
        let reach = lod.reach_m * (1u32 << level) as f32;
        let slide = ((away / reach - MORPH_START) / (1.0 - MORPH_START)).clamp(0.0, 1.0);
        let parent =
            0.5 * (sample(p[0] - odd[0], p[1] - odd[1]) + sample(p[0] + odd[0], p[1] + odd[1]));
        own + (parent - own) * slide
    }

    /// From many places, the patches cover the map once, those that touch are at most a
    /// level apart, and they have the same vertices at the same heights along the edge
    /// that they share. A crack in the ground is one of those that fails.
    #[test]
    fn patches_that_touch_share_their_edge() {
        // The second one is no power of two, as the older maps.
        for (cells, step_m) in [(1024, 1.0), (1344, 0.75)] {
            let side = cells as f32 * step_m;
            let mut map = TerrainMap::flat(1000.0, 4.0);
            (map.cells, map.step_m) = (cells, step_m);
            let heights = (0..map.samples().pow(2))
                .map(|i| {
                    let p = UVec2::new(i % map.samples(), i / map.samples()).as_vec2();
                    300.0 + 90.0 * (p.x * 0.013).sin() * (p.y * 0.017).cos() + (p.x * p.y) % 7.0
                })
                .collect();
            map.heights = std::sync::Arc::new(heights);
            let pyramid = Pyramid::new(&map);
            (0..48usize).into_par_iter().for_each(|place| {
                let turn = place as f32 * 2.399_963;
                let out = side * 0.8 * (place as f32 / 48.0).sqrt();
                let over = [2.0, 60.0, 400.0, 1500.0][place % 4];
                let xz = out * Vec2::from_angle(turn);
                let eye = Vec3::new(xz.x, map.height_at(xz) + over, xz.y);
                let detail = [Lod::MIN_DETAIL, 400][place / 4 % 2];
                let lod = Lod::new(&map, &pyramid, detail, eye);
                let true_distance =
                    map.heights
                        .iter()
                        .enumerate()
                        .fold(f32::MAX, |least, (i, &h)| {
                            let p =
                                map.position(i as u32 % map.samples(), i as u32 / map.samples());
                            least.min(eye.distance(Vec3::new(p.x, h, p.y)))
                        });
                assert!(lod.near_m <= true_distance + 1e-2);

                // Everything is in view of an unbounded view.
                let everything = View {
                    planes: [Vec4::W; 6],
                    drop: (Vec2::ZERO, 0.0),
                };
                let mut selected = [Vec::new()];
                select(&pyramid, &lod, &[Some(everything)], &mut selected);
                let [patches] = selected;
                // The patch over each square of level 0.
                let tiles = cells / PATCH_CELLS;
                let mut over = HashMap::new();
                for &patch in &patches {
                    let (level, side) = (patch >> 20 & 15, 1 << (patch >> 20 & 15));
                    let (x, z) = ((patch & 1023) * side, (patch >> 10 & 1023) * side);
                    for z in z..(z + side).min(tiles) {
                        for x in x..(x + side).min(tiles) {
                            assert!(over.insert((x, z), (patch, level)).is_none());
                        }
                    }
                }
                assert_eq!(over.len() as u32, tiles * tiles);

                // The vertices of a patch along one of its edges, within one square.
                let edge = |patch: u32, level: u32, side: usize, line: u32, from: u32| {
                    let step = 1 << (level + (patch >> (24 + side) & 1));
                    (from..=from + PATCH_CELLS)
                        .filter(|along| along % step == 0)
                        .map(|along| {
                            let p = if side < 2 {
                                [line, along]
                            } else {
                                [along, line]
                            };
                            (p, drawn(&map, &lod, p, level).to_bits())
                        })
                        .collect::<Vec<_>>()
                };
                for (&(x, z), &(patch, level)) in &over {
                    for (next, side) in [((x + 1, z), 1), ((x, z + 1), 3)] {
                        let Some(&(other, level_of_other)) = over.get(&next) else {
                            continue;
                        };
                        if other == patch {
                            continue;
                        }
                        assert!(level.abs_diff(level_of_other) <= 1);
                        let (line, from) = if side == 1 { (next.0, z) } else { (next.1, x) };
                        let (line, from) = (line * PATCH_CELLS, from * PATCH_CELLS);
                        assert_eq!(
                            edge(patch, level, side, line, from),
                            edge(other, level_of_other, side - 1, line, from)
                        );
                    }
                }
            });
        }
    }
}
