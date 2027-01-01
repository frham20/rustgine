# Roads

A road is a curve through points on the map, under which the ground is dug or filled so that the road is level from side to side. It climbs and descends along its length and never leans. The code is in `src/roads/` (no Direct3D); the network is that of `src/splines/`, and the tools (`src/editor/tools/spline_tool.rs`) and panels (`src/editor/ui/spline_panel.rs`) are shared with the [rivers](RIVERS.md).

## Data (`splines/network.rs`, `roads/network.rs`)

`TerrainMap::roads` is a `RoadLayer`: the `RoadNetwork`, the relief as it is without roads, and the `Shape`.

* A **point** has a number, a place on the map plane, and a height: `Auto`, on the ground as it is without roads and 1 m out of the water, or `Fixed`, at an elevation.
* A **road** has a number, a name, a `Style` (width 3 to 30 m, shoulder 0.5 to 5 m, slope of the banks 20 to 200 %, surface) and the numbers of its points.
* Two roads are **connected** where they share a point. A connection in the middle of a road adds a point there. `disconnect` gives each road a point of its own again.
* `tidy` keeps the network sound after each edit: no road with fewer than two points, no point without a road, no point twice in a row.

At most 20 000 points and 2 000 roads.

## Shape (`roads/shape.rs`)

`Shape::new` turns the network into stations about 2 m apart: place, direction, height and cross section. The carving, the tools and whatever draws the roads read these stations, so they agree.

* In plan, a centripetal Catmull-Rom curve through the points. In height, a monotone cubic, which never goes above or below the two points it is between.
* Two ends that meet go on into each other: same direction, same slope, and the width changes over 10 m per metre of difference.
* Where three stretches or more meet (`Node::is_intersection`), all of them have the height of the point until they are clear of each other, and a little beyond. That keeps every branch level across.
* `Node::rim` is the edge of the deck of an intersection: the ends of its roads, 4 m and a shoulder beyond the place where they are clear of each other, and round corners between them. The ground under it is level (`Part::Pad` of the carving).
* `faults` lists what cannot be driven: steeper than 15 %, a curve that turns inside the width, a crossing without a connection, two intersections too close to each other. The view shows them in red and the properties say which.

## The ground (`roads/carve.rs`, `terrain/layers.rs`)

`TerrainMap::heights` is the ground with its roads, which everything reads. While there are roads the layer keeps the relief under them beside it: the natural one with the channels of the [rivers](RIVERS.md). `map.natural()` is the relief without either.

* Whatever changes the relief goes through `edit_natural`, which shows it the natural relief in `heights` and lays the roads again. The brushes and the undo history do.
* `set_roads` changes the network. Both compute only the tiles that the old and the new roads reach and return a `DirtyRect`. The result depends on the relief under them and the roads alone, so removing a road gives the ground back to the bit.
* The ground lies 0.15 m under the deck. The level strip is wide enough for the cells of the grid that the deck touches: half the width, the shoulder and a diagonal of a cell on each side. **At a spacing of 4 m a road of 6 m takes a strip of about 19 m**, and more on coarser maps.
* Beyond it the ground may rise or fall by the slope of the road, a little steeper farther away, so that no bank reaches more than 120 m. Between two roads side by side at different heights, as the legs of a hairpin, each keeps its own strip up to where the triangles under the lower one begin: the ground never covers a deck.

## The picture (`roads/mesh.rs`, `renderer/roads.rs`)

`RoadMesh` turns a line into triangles, seven vertices across each station: the deck, the shoulders that go down to the ground, and an apron that goes on into it. The apron is as deep as the ground asks (`Shape::reach_ground`): where another road is dug right beside this one, it is a wall down to it. What one sees as the edge of a road is therefore the line where it meets the ground, also where a wide grid leaves the ground lower than it should be.

* `Source::all` says which meshes there are: each road without the stretches that its intersections take, and each intersection, a level fan around its point. Nothing overlaps, so nothing flickers. An intersection has the surface of the road that goes through it, or else of the widest one, and the others go from that surface to their own over 3 m.
* `renderer.map().update_roads(shape)` runs every frame and does nothing while the `Arc<Shape>` is the one on screen. Otherwise only the sources that differ are copied, all out of one upload buffer (`Batch`), into the buffers that they had while those are large enough: making a buffer costs more than filling it.
* The mesh is culled in parts of 64 stations. A road receives shadows and casts none: the ground under it does.
* `road.hlsl` draws it into the G-buffer. A vertex says how far it is inside the edge of the deck, and how much of the surface is gravel and dirt. The shoulder takes the colour of the ground around it, which is `terrainSurface` of `terrain.hlsl`.
* **At a distance** the ground is simplified: it can stand over the deck, or leave it in the air. `road_vs` (`roadLift`, `road_lift.hlsli`) brings each section of the road, as a whole, over the highest ground that is drawn (`groundHeight`) at five places across its deck: it never leans. An intersection takes the most that its deck needs anywhere and stays level; the ends that touch it take the same lift, which fades over 40 m along each road. The lower edge of the sides goes 0.3 m under the drawn ground. The sections are in a buffer of each mesh (`LiftSection`). Where the ground is drawn from all its samples nothing moves; elsewhere the lift slides with the levels, as they do. It is for the eye only: Play, trees and grass keep the real heights.

## The rest of the world (`roads/cover.rs`)

`Shape::cover` sorts the pieces of all the roads by square of the map plane, 16 m wide or more, so that a place is looked up at once.

* `Floor` stands on the deck and its shoulders: the wheels of the Jeep and the cameras do too, and entities put on the ground.
* No tree is sown less than 3.5 m from a shoulder. A tree placed by hand that a road covers stays in the map, out of sight.
* No blade of grass stands on a road. The same squares are on the GPU (`renderer/roads.rs`, `road_cover.hlsli`), where `roadIsNear` decides for each patch; far away, where a patch is several metres wide, the grass ends that much earlier.
* The lakes and rivers are those of the relief without the roads: a road neither dams a river nor drains a lake. Their surface is left out of every cell that a road touches (`inland_mesh`), so a road crosses a river on a bank, with the water on both sides. The sea and the lakes at the water level are a plane: a road whose height is Fixed under it is under water.
* `update_roads` marks what changed for `settle_map`, so the trees and the water follow after the usual pause.

## In the editor

**Roads** is under Terrain in the Scene panel, with a row for each road. The right button has New road, Duplicate and Delete; F2 or a double click renames. Selecting Roads or a road takes no tool: Edit and Draw are buttons of Properties, and New road takes Draw. A tool in use stays from one road to another. In Properties, the header of the road has a button that deletes it, and that of the selected point has one that deletes it and, where roads meet, one that disconnects them.

| Tool | Gesture | Does |
|---|---|---|
| Edit | Drag a point | Moves it. Onto a point or the curve of a road, it connects to it |
| Edit | Drag the green arrow of the selected point | Raises or lowers it, which makes its height Fixed. Ctrl: whole metres |
| Edit | Click a road, then its curve | Selects it, then adds a point there |
| Edit | Del | Deletes the selected point, or else the road |
| Draw | Click | Adds a point. On a point or a curve, it connects. From a free end of the selected road, that road goes on |
| Both | Esc | Puts back what is dragged, or ends the road, or lets go of the point; then puts the tool down |

The lines along the roads and the dots of their points are made by `spline_tool.rs` and drawn by the renderer ([Rendering](RENDERING.md)), faint where the land hides them. Trees, grass and models do not hide them.

A drag starts each frame from the roads as they were when it began, and follows the mouse on the natural relief, so the ground that moves under the road does not move the point. `EditorState::edit_roads` is the only way in: a gesture is one undo step, which keeps the whole network from before (`Step::Roads`).

Generating a map keeps the roads and rests them on the new relief: points off the map are dropped and every height becomes Auto.

## File

`[[road_points]]` and `[[roads]]` of `.map.toml` ([TERRAIN](TERRAIN.md#map-files-editormap_textrs-editorheightsrs)); in an old `.rgterrain` file, flag 8192 and `roads/binary.rs`. The heights of a map file are those of the natural relief, and the roads are laid when it is read.

## Limits

* No bridge, no tunnel, no markings on the road, and the grid of the terrain is not finer under a road (a map can be given a finer one as a whole, in the Terrain properties).
* The natural relief is a second copy of the heights while there are roads: 4 bytes for each sample, 4 MB at 1 025² and 256 MB at 8 193².
