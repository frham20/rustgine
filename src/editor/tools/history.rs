//! Undo and redo. An edit keeps the old and new heights of the tiles that it
//! changed, on the relief without the rivers and the roads, or the old and new paint of the
//! ground; a replaced map is kept whole, and so are the entities, the rivers, the roads
//! and the layers of the ground.

use crate::ecs::world::World;
use crate::profiler::heap::{self, Tag};
use crate::rivers::network::RiverNetwork;
use crate::roads::network::RoadNetwork;
use crate::terrain::{
    ground::Ground,
    map::{DirtyRect, TerrainMap},
    paint::{Paint, Texel},
    trees::{Area, TreeLayer},
};
use glam::UVec2;
use std::{
    collections::{BTreeMap, VecDeque},
    mem::size_of_val,
};

struct PaintTile {
    rect: DirtyRect,
    before: Vec<Texel>,
    after: Vec<Texel>,
}

/// Samples per tile side, and texels of the paint.
const TILE: u32 = 64;
/// The oldest steps are forgotten beyond this. The latest one is always kept.
const MEMORY_LIMIT: usize = 512 * 1024 * 1024;

struct Tile {
    rect: DirtyRect,
    before: Vec<f32>,
    after: Vec<f32>,
}

enum Step {
    Edit {
        cells: u32,
        step_m: f32,
        tiles: Vec<Tile>,
    },
    /// The map on the other side of this step, swapped with the current one.
    Map(Box<TerrainMap>),
    /// The placed trees and erased discs on the other side of this step, swapped
    /// with the current ones, and the part of the map plane that they changed.
    Trees { other: TreeLayer, area: Area },
    /// The entities on the other side of this step, swapped with the current ones.
    Entities(Box<World>),
    /// The rivers on the other side of this step, swapped with the current ones.
    Rivers(Box<RiverNetwork>),
    /// The roads on the other side of this step, swapped with the current ones.
    Roads(Box<RoadNetwork>),
    /// The layers of the ground on the other side of this step, swapped with the current
    /// ones, and the paint if the step changed all of it.
    Ground {
        other: Box<Ground>,
        paint: Option<Box<Paint>>,
    },
    /// The tiles of the paint that a stroke changed.
    Paint { side: u32, tiles: Vec<PaintTile> },
}

impl Step {
    fn bytes(&self) -> usize {
        match self {
            Self::Edit { tiles, .. } => tiles
                .iter()
                .map(|tile| size_of_val(&tile.before[..]) + size_of_val(&tile.after[..]))
                .sum(),
            Self::Map(map) => {
                size_of_val(&map.heights[..])
                    + map.trees.bytes()
                    + map.courses.bytes()
                    + map.roads.bytes()
            }
            Self::Trees { other, .. } => other.bytes(),
            Self::Entities(world) => world.bytes(),
            Self::Rivers(network) => network.bytes(),
            Self::Roads(network) => network.bytes(),
            Self::Ground { paint, .. } => {
                size_of::<Ground>() + paint.as_ref().map_or(0, |paint| paint.bytes())
            }
            Self::Paint { tiles, .. } => tiles
                .iter()
                .map(|tile| size_of_val(&tile.before[..]) + size_of_val(&tile.after[..]))
                .sum(),
        }
    }

    /// The part of the map plane where the step changes trees.
    fn tree_area(&self) -> Option<Area> {
        match self {
            Self::Trees { area, .. } => Some(*area),
            _ => None,
        }
    }

    /// The texels of the paint that the step changes, on a map with `paint`.
    fn paint_area(&self, paint: &Paint) -> Option<DirtyRect> {
        let all = DirtyRect {
            min: UVec2::ZERO,
            max: UVec2::splat(paint.side()),
        };
        match self {
            Self::Paint { tiles, .. } => Some(
                tiles
                    .iter()
                    .fold(DirtyRect::EMPTY, |area, tile| area.union(tile.rect)),
            ),
            Self::Ground { paint: Some(_), .. } => Some(all),
            _ => None,
        }
    }

    fn changes_ground(&self) -> bool {
        matches!(self, Self::Ground { .. })
    }

    /// Writes the old or the new side of the step into `map`. Returns `None` when
    /// `map` does not have the grid that the step was made on.
    fn apply(&mut self, map: &mut TerrainMap, world: &mut World, old: bool) -> Option<DirtyRect> {
        match self {
            Self::Edit {
                cells,
                step_m,
                tiles,
            } => {
                if (*cells, *step_m) != (map.cells, map.step_m) {
                    return None;
                }
                Some(map.edit_natural(|map| {
                    let mut changed = DirtyRect::EMPTY;
                    for tile in tiles {
                        let values = if old { &tile.before } else { &tile.after };
                        write(map, tile.rect, values);
                        changed = changed.union(tile.rect);
                    }
                    changed
                }))
            }
            Self::Map(other) => {
                std::mem::swap(map, other);
                // The sky is not part of the relief: it stays as it is.
                std::mem::swap(&mut map.atmosphere, &mut other.atmosphere);
                Some(DirtyRect::all(map))
            }
            Self::Trees { other, .. } => {
                std::mem::swap(&mut map.trees, other);
                Some(DirtyRect::EMPTY)
            }
            Self::Entities(other) => {
                std::mem::swap(world, other);
                Some(DirtyRect::EMPTY)
            }
            Self::Rivers(other) => {
                let rivers = std::mem::replace(&mut **other, map.courses.network().clone());
                Some(map.set_rivers(rivers))
            }
            Self::Roads(other) => {
                let roads = std::mem::replace(&mut **other, map.roads.network().clone());
                Some(map.set_roads(roads))
            }
            Self::Ground { other, paint } => {
                std::mem::swap(&mut map.ground, other);
                if let Some(paint) = paint {
                    std::mem::swap(&mut map.paint, paint);
                }
                Some(DirtyRect::EMPTY)
            }
            Self::Paint { side, tiles } => {
                if *side != map.paint.side() {
                    return None;
                }
                for tile in tiles {
                    let texels = if old { &tile.before } else { &tile.after };
                    map.paint.write(tile.rect, texels);
                }
                Some(DirtyRect::EMPTY)
            }
        }
    }
}

/// The samples of `rect` without the rivers and the roads, row by row.
fn read(map: &TerrainMap, rect: DirtyRect) -> Vec<f32> {
    let width = (rect.max.x - rect.min.x) as usize;
    let mut values = Vec::with_capacity(width * (rect.max.y - rect.min.y) as usize);
    for z in rect.min.y..rect.max.y {
        let start = map.index(rect.min.x, z);
        values.extend_from_slice(&map.natural()[start..start + width]);
    }
    values
}

/// Writes what `read` gave. Call it within `edit_natural`.
fn write(map: &mut TerrainMap, rect: DirtyRect, values: &[f32]) {
    let width = (rect.max.x - rect.min.x) as usize;
    for (z, row) in (rect.min.y..).zip(values.chunks_exact(width)) {
        let start = map.index(rect.min.x, z);
        std::sync::Arc::make_mut(&mut map.heights)[start..start + width].copy_from_slice(row);
    }
}

/// The edit in progress: the grid it started on and the tiles it has touched, by
/// row and column, with their old heights.
struct Pending {
    cells: u32,
    step_m: f32,
    tiles: BTreeMap<(u32, u32), (DirtyRect, Vec<f32>)>,
}

/// The stroke of paint in progress: the side of the paint and the tiles that it has
/// touched, by row and column, with their old texels.
struct PendingPaint {
    side: u32,
    tiles: BTreeMap<(u32, u32), (DirtyRect, Vec<Texel>)>,
}

#[derive(Default)]
pub struct History {
    pending: Option<Pending>,
    paint: Option<PendingPaint>,
    /// Where undo or redo changed the paint since `take_paint_change`.
    paint_change: Option<DirtyRect>,
    /// The layers of the ground as they were when the current edit of them began.
    ground: Option<Ground>,
    ground_change: bool,
    /// The trees as they were when the current edit began, and where it has
    /// changed them.
    trees: Option<(TreeLayer, Area)>,
    /// Where undo or redo changed trees since `take_tree_change`.
    tree_change: Option<Area>,
    entities_change: bool,
    /// The entities as they were when the current edit of them began.
    entities: Option<World>,
    /// The rivers as they were when the current edit of them began.
    rivers: Option<RiverNetwork>,
    /// The roads as they were when the current edit of them began.
    roads: Option<RoadNetwork>,
    /// Undo or redo gave the map another relief, which may have another size.
    map_replaced: bool,
    undo: VecDeque<Step>,
    redo: Vec<Step>,
}

impl History {
    /// Saves the samples of `rect` before they change. Call it before every write
    /// of the current edit.
    pub fn touch(&mut self, map: &TerrainMap, rect: DirtyRect) {
        let _tag = heap::tagged(Tag::History);
        let max = rect.max.min(UVec2::splat(map.samples()));
        if rect.is_empty() || rect.min.cmpge(max).any() {
            return;
        }
        // Tiles saved on another grid no longer mean anything.
        if self
            .pending
            .as_ref()
            .is_some_and(|pending| (pending.cells, pending.step_m) != (map.cells, map.step_m))
        {
            self.pending = None;
        }
        let pending = self.pending.get_or_insert_with(|| Pending {
            cells: map.cells,
            step_m: map.step_m,
            tiles: BTreeMap::new(),
        });
        for z in rect.min.y / TILE..=(max.y - 1) / TILE {
            for x in rect.min.x / TILE..=(max.x - 1) / TILE {
                pending.tiles.entry((z, x)).or_insert_with(|| {
                    let min = UVec2::new(x, z) * TILE;
                    let tile = DirtyRect {
                        min,
                        max: (min + TILE).min(UVec2::splat(map.samples())),
                    };
                    (tile, read(map, tile))
                });
            }
        }
    }

    /// Saves the texels of `rect` before the current stroke paints them.
    pub fn touch_paint(&mut self, map: &TerrainMap, rect: DirtyRect) {
        let _tag = heap::tagged(Tag::History);
        let side = map.paint.side();
        let max = rect.max.min(UVec2::splat(side));
        if rect.is_empty() || rect.min.cmpge(max).any() {
            return;
        }
        // Tiles saved of paint of another size no longer mean anything.
        if self
            .paint
            .as_ref()
            .is_some_and(|pending| pending.side != side)
        {
            self.paint = None;
        }
        let pending = self.paint.get_or_insert_with(|| PendingPaint {
            side,
            tiles: BTreeMap::new(),
        });
        for z in rect.min.y / TILE..=(max.y - 1) / TILE {
            for x in rect.min.x / TILE..=(max.x - 1) / TILE {
                pending.tiles.entry((z, x)).or_insert_with(|| {
                    let min = UVec2::new(x, z) * TILE;
                    let tile = DirtyRect {
                        min,
                        max: (min + TILE).min(UVec2::splat(side)),
                    };
                    (tile, map.paint.read(tile))
                });
            }
        }
    }

    fn commit_paint(&mut self, map: &TerrainMap) {
        let _tag = heap::tagged(Tag::History);
        let Some(pending) = self.paint.take() else {
            return;
        };
        if pending.side != map.paint.side() {
            return;
        }
        let tiles: Vec<PaintTile> = pending
            .tiles
            .into_values()
            .filter_map(|(rect, before)| {
                let after = map.paint.read(rect);
                (before != after).then_some(PaintTile {
                    rect,
                    before,
                    after,
                })
            })
            .collect();
        if !tiles.is_empty() {
            self.push(Step::Paint {
                side: pending.side,
                tiles,
            });
        }
    }

    /// Saves the layers of the ground before the current edit changes them. Call it
    /// before every such change: only the first call of an edit keeps anything.
    pub fn touch_ground(&mut self, map: &TerrainMap) {
        let _tag = heap::tagged(Tag::History);
        if self.ground.is_none() {
            self.ground = Some(map.ground.clone());
        }
    }

    /// Ends the current edit of the layers, which becomes one undo step if it changed
    /// them.
    pub fn commit_ground(&mut self, map: &TerrainMap) {
        let _tag = heap::tagged(Tag::History);
        if let Some(before) = self.ground.take() {
            if before != map.ground {
                self.push(Step::Ground {
                    other: Box::new(before),
                    paint: None,
                });
            }
        }
    }

    /// Takes a layer of the ground away, with what was painted with it, as one undo
    /// step.
    pub fn remove_layer(&mut self, map: &mut TerrainMap, slot: u8) {
        let _tag = heap::tagged(Tag::History);
        self.commit(map);
        self.commit_ground(map);
        let other = Box::new(map.ground.clone());
        map.ground.layers.retain(|layer| layer.slot != slot);
        map.ground.drop_unused_biomes(&map.trees.placed);
        let paint = (!map.paint.is_empty()).then(|| {
            let before = Box::new(map.paint.clone());
            map.paint.clear_layer(usize::from(slot));
            before
        });
        if paint.is_some() {
            let side = map.paint.side();
            self.note_paint(DirtyRect {
                min: UVec2::ZERO,
                max: UVec2::splat(side),
            });
        }
        self.push(Step::Ground { other, paint });
    }

    /// Where undo, redo or the removal of a layer changed the paint since the last
    /// call.
    pub fn take_paint_change(&mut self) -> Option<DirtyRect> {
        self.paint_change.take()
    }

    /// Whether undo or redo changed the layers of the ground since the last call.
    pub fn take_ground_change(&mut self) -> bool {
        std::mem::take(&mut self.ground_change)
    }

    fn note_paint(&mut self, area: DirtyRect) {
        self.paint_change = Some(self.paint_change.map_or(area, |old| old.union(area)));
    }

    /// Saves the placed trees and erased discs before the current edit changes
    /// them, and notes `area` as changed. Call it before every such write.
    pub fn touch_trees(&mut self, map: &TerrainMap, area: Area) {
        let _tag = heap::tagged(Tag::History);
        match &mut self.trees {
            Some((_, changed)) => *changed = changed.union(area),
            None => self.trees = Some((map.trees.clone(), area)),
        }
    }

    /// Saves the entities before the current edit changes them. Call it before
    /// every such change: only the first call of an edit keeps anything.
    pub fn touch_entities(&mut self, world: &World) {
        let _tag = heap::tagged(Tag::History);
        if self.entities.is_none() {
            self.entities = Some(world.clone());
        }
    }

    /// Ends the current edit of the entities, which becomes one undo step if it
    /// changed them.
    pub fn commit_entities(&mut self, world: &World) {
        let _tag = heap::tagged(Tag::History);
        if let Some(before) = self.entities.take() {
            if before != *world {
                self.push(Step::Entities(Box::new(before)));
            }
        }
    }

    /// Whether undo or redo changed the entities since the last call.
    pub fn take_entities_change(&mut self) -> bool {
        std::mem::take(&mut self.entities_change)
    }

    /// Saves the rivers before the current edit changes them. Call it before every such
    /// change: only the first call of an edit keeps anything.
    pub fn touch_rivers(&mut self, map: &TerrainMap) {
        let _tag = heap::tagged(Tag::History);
        if self.rivers.is_none() {
            self.rivers = Some(map.courses.network().clone());
        }
    }

    /// Ends the current edit of the rivers, which becomes one undo step if it changed them.
    pub fn commit_rivers(&mut self, map: &TerrainMap) {
        let _tag = heap::tagged(Tag::History);
        if let Some(before) = self.rivers.take() {
            if before != *map.courses.network() {
                self.push(Step::Rivers(Box::new(before)));
            }
        }
    }

    /// Saves the roads before the current edit changes them. Call it before every such
    /// change: only the first call of an edit keeps anything.
    pub fn touch_roads(&mut self, map: &TerrainMap) {
        let _tag = heap::tagged(Tag::History);
        if self.roads.is_none() {
            self.roads = Some(map.roads.network().clone());
        }
    }

    /// Ends the current edit of the roads, which becomes one undo step if it changed them.
    pub fn commit_roads(&mut self, map: &TerrainMap) {
        let _tag = heap::tagged(Tag::History);
        if let Some(before) = self.roads.take() {
            if before != *map.roads.network() {
                self.push(Step::Roads(Box::new(before)));
            }
        }
    }

    /// Whether undo or redo replaced the map since the last call.
    pub fn take_map_replaced(&mut self) -> bool {
        std::mem::take(&mut self.map_replaced)
    }

    /// Whether an edit of the map, of the rivers, of the roads, of the ground or of the
    /// entities has started and is not committed yet.
    pub fn is_busy(&self) -> bool {
        self.is_editing()
            || self.entities.is_some()
            || self.rivers.is_some()
            || self.roads.is_some()
            || self.ground.is_some()
    }

    /// Ends the current edit, which becomes one undo step.
    pub fn commit(&mut self, map: &TerrainMap) {
        let _tag = heap::tagged(Tag::History);
        self.commit_paint(map);
        if let Some((before, area)) = self.trees.take() {
            if before != map.trees {
                self.push(Step::Trees {
                    other: before,
                    area,
                });
            }
        }
        let Some(pending) = self.pending.take() else {
            return;
        };
        if (pending.cells, pending.step_m) != (map.cells, map.step_m) {
            return;
        }
        let tiles: Vec<Tile> = pending
            .tiles
            .into_values()
            .filter_map(|(rect, before)| {
                let after = read(map, rect);
                (before != after).then_some(Tile {
                    rect,
                    before,
                    after,
                })
            })
            .collect();
        if !tiles.is_empty() {
            self.push(Step::Edit {
                cells: pending.cells,
                step_m: pending.step_m,
                tiles,
            });
        }
    }

    /// Replaces the whole map as one undo step, for a generated or preset map.
    pub fn replace(&mut self, map: &mut TerrainMap, mut new: TerrainMap) -> DirtyRect {
        let _tag = heap::tagged(Tag::History);
        self.commit(map);
        self.commit_rivers(map);
        self.commit_roads(map);
        self.commit_ground(map);
        // The sky is not part of the relief: the new map keeps the one in use.
        new.atmosphere = map.atmosphere;
        let old = std::mem::replace(map, new);
        self.push(Step::Map(Box::new(old)));
        DirtyRect::all(map)
    }

    /// Whether an edit has started and is not committed yet.
    pub fn is_editing(&self) -> bool {
        self.pending.is_some() || self.trees.is_some() || self.paint.is_some()
    }

    /// Where undo or redo changed the placed trees since the last call.
    pub fn take_tree_change(&mut self) -> Option<Area> {
        self.tree_change.take()
    }

    pub fn can_undo(&self) -> bool {
        !self.undo.is_empty()
    }

    pub fn can_redo(&self) -> bool {
        !self.redo.is_empty()
    }

    /// Reverts the last step and returns the samples to refresh.
    pub fn undo(&mut self, map: &mut TerrainMap, world: &mut World) -> DirtyRect {
        self.commit(map);
        self.commit_rivers(map);
        self.commit_roads(map);
        self.commit_ground(map);
        self.commit_entities(world);
        let Some(mut step) = self.undo.pop_back() else {
            return DirtyRect::EMPTY;
        };
        let area = step.tree_area();
        self.ground_change |= step.changes_ground();
        self.entities_change |= matches!(step, Step::Entities(_));
        self.map_replaced |= matches!(step, Step::Map(_));
        match step.apply(map, world, true) {
            Some(changed) => {
                self.note_trees(area);
                if let Some(area) = step.paint_area(&map.paint) {
                    self.note_paint(area);
                }
                self.redo.push(step);
                changed
            }
            None => self.forget(),
        }
    }

    pub fn redo(&mut self, map: &mut TerrainMap, world: &mut World) -> DirtyRect {
        self.commit(map);
        self.commit_rivers(map);
        self.commit_roads(map);
        self.commit_ground(map);
        self.commit_entities(world);
        let Some(mut step) = self.redo.pop() else {
            return DirtyRect::EMPTY;
        };
        let area = step.tree_area();
        self.ground_change |= step.changes_ground();
        self.entities_change |= matches!(step, Step::Entities(_));
        self.map_replaced |= matches!(step, Step::Map(_));
        match step.apply(map, world, false) {
            Some(changed) => {
                self.note_trees(area);
                if let Some(area) = step.paint_area(&map.paint) {
                    self.note_paint(area);
                }
                self.undo.push_back(step);
                changed
            }
            None => self.forget(),
        }
    }

    fn note_trees(&mut self, area: Option<Area>) {
        if let Some(area) = area {
            self.tree_change = Some(self.tree_change.map_or(area, |old| old.union(area)));
        }
    }

    /// Drops every step, after the map was replaced without `replace`.
    fn forget(&mut self) -> DirtyRect {
        self.undo.clear();
        self.redo.clear();
        DirtyRect::EMPTY
    }

    fn push(&mut self, step: Step) {
        self.redo.clear();
        self.undo.push_back(step);
        let mut bytes: usize = self.undo.iter().map(Step::bytes).sum();
        while bytes > MEMORY_LIMIT && self.undo.len() > 1 {
            bytes -= self.undo.pop_front().map_or(0, |oldest| oldest.bytes());
        }
    }
}
