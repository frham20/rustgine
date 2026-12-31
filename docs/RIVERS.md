# Rivers

A river is a curve through points on the map, along which a channel is dug in the ground and filled with water. It is made and edited like a [road](ROADS.md): both are networks of paths (`src/splines/`). The code is in `src/rivers/` (no Direct3D), the water in `src/terrain/water.rs`, the tools in `src/editor/tools/spline_tool.rs` and the panels in `src/editor/ui/spline_panel.rs`, which roads and rivers share.

## Data (`splines/network.rs`, `rivers/network.rs`)

`TerrainMap::courses` is a `RiverLayer`: the `RiverNetwork`, the relief without rivers and roads, and the `Shape`. (`TerrainMap::rivers` is something else: the settings of a generated map, which says that it has lakes.)

* A **point** has a number, a place on the map plane, a height (`Auto` or `Fixed` at an elevation), and two factors: how wide and how deep its rivers are there, as shares of those of their style (5 to 800 %). The factors go straight from each point to the next. Where a river ends on another that goes on through the point, the factors there are those of the other one, and the river that ends keeps those of its point before.
* A **river** has a number, a name, a `Style` and the numbers of its points. The style is the width of the water (2 to 200 m), its depth (0.3 to 20 m), the height of the banks above it (0.1 to 5 m), the gravel on each side (0 to 30 m) and the slope of the ground beyond the banks (10 to 200 %).
* Two rivers are **connected** where they share a point, as roads are.

At most 100 000 points and 5 000 rivers.

## Shape (`rivers/shape.rs`)

`Shape::new` turns the network into stations about 4 m apart: place, direction, level of the water, width, depth, and `cover`, how far the natural ground stands over the banks in the middle of the river. The carving, the water and the tools read these stations, so they agree.

* In plan, a centripetal Catmull-Rom curve through the points. In level, a monotone cubic.
* **Water runs down.** A river flows from its higher end to its lower one, which its `forward` says. An `Auto` point is a bank height under the natural ground and no lower than the sea, and never above the points upstream of it: the channel is dug deeper there instead. A `Fixed` point keeps its level and passes it on.
* `faults` lists where the ground falls so far under the water that no bank holds it, except at the sea. The view shows those stretches in red and the properties say why.

## The ground (`rivers/carve.rs`, `terrain/layers.rs`)

The relief of a map is in three layers: the **natural** one (`map.natural()`), the natural one with the channels (`bedded_shared()`), and `heights`, which also has the roads. The brushes, the undo history and the files work on the natural relief (`edit_natural`), so a river can always be moved or removed and give the ground back to the bit. A layer is kept only while there is something above it.

Across a river:

| Where | The ground |
|---|---|
| Under the water | A bed, flat in the middle, 15 % of the depth at the edges. A hole deeper than it stays |
| 1.5 cells, at least 2 m | Rises from the edge of the water to the top of the banks |
| Beyond, up to 40 m | Cut back at the slope of the river where it stands higher; raised under the banks where it falls short of them by less than 2 to 4 m |

The walls are cut only as deep as the river is sunk in the ground there (`cover`), and by 1 m right beside it: a river that runs through a hill opens it, one at the bottom of a gorge leaves the walls standing. Walls steeper than 200 % are trimmed to it. No bank is raised past the end of a river, or at the sea.

A channel is at least 1.5 cells wide, so that it does not slip between samples. `set_rivers` computes only the tiles that the old and the new rivers reach.

The points of a road rest on the natural relief, so a road that crosses a river does not dip into it. The water follows the bedded relief: a road neither dams a river nor drains a lake ([ROADS](ROADS.md#the-rest-of-the-world-roadscoverrs)).

## The water

The stations give the water its courses and levels (`water/rivers.rs`), and the gravel its width; how it floods and is drawn is in [TERRAIN](TERRAIN.md#water-waterrs-water-inlandhlsl). Rivers hold water on any map. Lakes exist only on maps with `rivers` settings (generated ones): a lake that a river leaves stands at the level of its water, between 0.2 m under its rim and the depth of the river above it.

## In the editor

**Rivers** is under Terrain in the Scene panel, with a row for each river and its width. It works as **Roads** does ([ROADS](ROADS.md#in-the-editor)): the same tools, gestures, keys (F2, Del, Ctrl+D) and menu. The lines are blue.

In Properties: Name, Width, Depth, Bank height, Bank slope, Shore, then the length, the fall from end to end and the faults. With no river selected, the settings are those of the next one drawn. A point has Height (On the ground or Fixed), Elevation, Width here and Depth here.

`EditorState::edit_rivers` is the only way in: a gesture is one undo step (`Step::Rivers`).

## Generated maps

The generator carves the valleys, then lays rivers along its drainage and digs their channels with `set_rivers`, so every generated river is one that can be edited ([TERRAIN](TERRAIN.md#generator-generator)). `rivers/build.rs` makes them: a river goes from a source down its main stream, tributaries end on a point of the river that they join, points are at most 250 m apart, and factors give each point its own width and depth. The Width of such a river is that at its mouth, and its Depth the median one along it. Source streams under 100 m are left out.

## Files and older maps

`[[river_points]]` and `[[river_courses]]` of `.map.toml`, with `splines = true` in `[rivers]` ([TERRAIN](TERRAIN.md#map-files-editormap_textrs-editorheightsrs)). The heights of a map file are those of the natural relief.

A map saved before rivers were splines has its channels in its relief. On open, `water/convert.rs` lays splines along the same courses with their levels as `Fixed`. The banks beside the water are graded anew. The old channels remain part of the natural relief: a converted river that is moved or deleted leaves a dry one behind, which the sculpting tools can fill.

## Limits

* No waterfall, ford or bridge; a lake cannot be drawn or edited.
* A river does not erode or deposit: it only shapes its own channel and banks.
* The natural relief is one more copy of the heights while there are rivers: 4 bytes for each sample.
