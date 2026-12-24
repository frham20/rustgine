# Terrain

## The map (`src/terrain/map.rs`)

`TerrainMap` is the only source of relief: `cells` per side, `step_m`, `roads` (`RoadLayer`: a change of the relief goes through `edit_natural`, [ROADS](ROADS.md)), `heights` as `(cells + 1)²` `f32` rows along +Z (each row along +X), `water_level`, `forest` flag, optional `flow` (catchment in m²) and `sediment`, `rivers` (`RiverParams`), `trees` (`TreeLayer`), `vista` (`VistaParams`), `biome` (`Biome`), `atmosphere` (`Atmosphere`, `src/atmosphere.rs`: the place and the look of the Sun, the air and the lens, the clouds and the god rays; the editor gives it to the renderer, which does not read it from the map).

* Side 1 to 16 km, spacing 4 to 16 m. `grid_for(side, step)` keeps the side and adjusts the spacing so that `cells` is a multiple of `CELL_BLOCK` = 64.
* Default map (`TerrainMap::default`): flat, dry, 1 km, 256 cells (3.90625 m), ground 200 m, water level 165 m, no automatic forest, with the default vista, the sea (the ground sinks into the water beyond its edge). New and the generator start from the same vista.
* `height_at` is bilinear and clamped. `floor::Floor::ground` is the highest of the bilinear surface and both triangulations, and uses `Surroundings` outside the map. On a road it is the deck or the shoulder.
* **Every write returns a `DirtyRect`** (`min` included, `max` excluded); readers refresh only that. A change of `cells` or `step_m` needs a full rebuild.

## Level of detail on the GPU (`terrain.rs`, `terrain_lod.hlsl`)

The map is covered by pairs of right triangles (roots), one pair per 64×64 cells. A node splits by bisecting its longest edge, down to `MAX_DEPTH` = 12 (one cell). Node ids are a binary heap inside each root; corners are derived from the id (`nodeCorners`). Active leaves live in a fixed pool (`POOL_CAPACITY` = 524 288) with an occupancy bitmap and a sum tree.

Each update: `terrain_evaluate` classifies every leaf as split, merge or keep from its projected error (split above 6 pixels, merge below 3.9, weaker off screen) → `terrain_split_offsets` → `terrain_apply` → reduction → seam passes, which force edge vertices onto coarser neighbours so that no crack opens → `ExecuteIndirect` draw.

* One update moves one level. The GPU reports through `LodFeedback` whether anything changed; when nothing does, updates stop (`settled`).
* After an edit (`catch_up`), several updates run in one frame, as many as the last edits needed plus two.
* Node errors (`heightfield.rs`) are the bound of the height departure of the whole subtree.
* Trees are re-anchored on the refined surface after it changes (`forest_anchor.hlsl`).

`terrain/update.rs` handles `DirtyRect` edits: it recomputes vertices and the errors of the touched roots, uploads them, and records `Changes` by 64-sample blocks for the scenery.

## Beyond the edge (`vista.rs`, `surroundings.rs`, `renderer/scenery/meshes.rs`)

`VistaKind`: Water (default), Mountains, Hills, Flat (saved as the bits 0 to 3 of `VistaKind::ALL`: Mountains, Hills, Flat, Water). `VistaParams::mountains()` is what maps had before the sea became the default. `VistaParams`: `seed` (0 = original), `height`, `scale`, `roughness`, `blend`, `foot_m` (above water, land vistas), `depth_m` (sea floor), `shore_m` (band where the generator lowers the map itself into the water). Each has a range constant; `clamped()` sanitises.

`Surroundings::height` continues the ground from the elevation of the edge to the chosen landscape; `outer_ranges` meshes it in rings. With Water, open water goes out to 150 km in growing rings, and ground deeper than 1 200 m out is not drawn. There is no view distance and no far plane.

Changing the type on an existing map only changes what lies beyond it; `shore_m` acts at generation.

## Water (`water.rs`, meshes, shaders)

* **Sea level water** is drawn wherever the ground is below `water_level` (`lake_mesh`).
* **Lakes and rivers above it** exist on maps with `flow`. `Water::new(map, rivers)` derives them from the current heights, without the roads (`TerrainMap::natural`): hollows at least 1 m deep and large enough become lakes with a shore of shingle; river courses follow the drainage. An edit can therefore move or drain water. It runs on a worker thread.
* `Water::cover_at` keeps trees and grass off water and banks; `LandformMaps` carry it to the ground materials.
* The water passes run only when a water box is in view (`Landscape::see_water`; the open sea always).

## Forest (`renderer/scenery/forest.rs`, `forest_cull.hlsl`)

* Tiles of about 125 m (at most 127 per side), each sown on a 16×16 jittered grid. `landforms::forest_density` depends on height above water (timberline near +410 to +555 m), slope (none above about 1.0 rise/run) and a stand noise; water cover removes trees, and none stands on a road or beside it (`Cover::clears`). Deterministic.
* Hand-placed trees come after the automatic ones of their tile; erased discs hide automatic ones. A placed tree under water or on a road is kept in the map but not drawn.
* The forest is culled by the GPU for the camera and each cascade. A stand (a tile with trees) is tested as a whole against the view; then each of its trees is tested and given a level by its own distance to the camera, with five levels: the three levels of detail of the tree (under 45, 110 and 240 m by default), crossed cards, one triangle (beyond 2 500 m, 700 m for shadows); the distances are the tree's own ([TREES](TREES.md#on-the-map)). No shadows beyond 6 000 m in the last cascade.
* **The biome:** `TerrainMap::biome` ([BIOMES](BIOMES.md)) says how much forest there is (`forest_density`, no tree means no automatic forest) and how tall the sown trees are. Each tree of the biome (a `ConiferParams` made in the tree editor; a map has none until one is put in its biome) is grown by `trees::map_mesh::map_trees` into its own meshes and pictures; each instance scales them to its own height. Each sown tree is of the species that `Biome::pick` gives its cell, by the shares; a placed tree has the species that the Plant tool gave it, or the biome picks one from where it stands. `Stage::update_biome` (called every frame, and by `load_map`) grows new trees on other threads, shows them and sows the forest again when the biome changes the trees or how it is sown. See [TREES](TREES.md#on-the-map).

## Grass (`grass.rs`, `grass/compute.rs`, `grass_generate.hlsl`, `grass.hlsl`)

Blades are generated on the GPU every frame around the camera: four LOD grids (cells of 0.56 m and multiples), classify → scan → commands → scatter → indirect draw with mesh shaders or instancing. Settings: draw distance and the end of each LOD; density, height and colour come from the biome of the map. Off, nothing is generated and the ground stops blending toward the blade colour (`grassOff`). `terrain_surface.hlsli` puts blades on the drawn triangles. The classification leaves out the patches that a road touches (`road_cover.hlsli`).

## Ground materials (`landforms.rs`, `terrain_materials.hlsli`)

Two RGBA8 maps with mips (inner: the map; outer: `outer_span`), channels shelter, scree sources, forest density, water. The terrain shader chooses meadow, soil, mineral and rock from them, height and slope; snow and talus come from `depositsAt`. Tiles are 16 sRGB BC1 textures plus three slope textures for rock relief.

## Generator (`terrain/generator/`)

`generate(&GeneratorParams, &Progress) -> Option<TerrainMap>` (None when cancelled). Same parameters, same map, whatever the thread count.

1. `base::shape` — noise massifs, valleys, spurs; preset (`HighMountains`, `Hills`, `Plateau`); `relief_m` limited to 0.6 × side; with the Water vista the edges sink (`sink_into_water`). The large forms depend on seed, preset and side only, not on the spacing.
2. `erosion::erode` — river carving and talus on a grid of at most 1 024 cells (40 steps), refinement level by level, rain droplets, talus, pit filling. Fills `sediment`. Parameters `ErosionParams`: carving, deposition, rain, talus_deg, talus_passes, cliffs, hardness, lake_depth_m.
3. `hydrology::route` — priority flood from the edges (`drainage`), river beds and valley floors (`RiverParams`: size, source_km2), fills places where water would stop, stores `flow`.

`StageClock` prints `GEN_STAGE` lines when `RG_MEASURE` is set. The drainage flood is sequential and dominates large maps.

## File format `.rgterrain` (`editor/map_file.rs`, version 1, little-endian)

Magic `RGTERRAN`, `u32` version, `u32` cells, `f32` spacing, `f32` water level, `u32` flags; optional river settings, vista and tree; heights, then optional flow and sediment; optional trees and their species, biome, atmosphere, roads and entities; `u64` FNV-1a checksum.

| Flag | Meaning | Absent means |
|---|---|---|
| 1 | flow | no hydrology |
| 2 | sediment | none |
| 4 | river size and source (2 × `f32`) | default river settings |
| 8 | placed trees and erased discs | none |
| 16 | no automatic forest | forest |
| 32 | vista (2 × `u32`, 7 × `f32`). Always written | mountains (`VistaParams::mountains()`): a file without it was made before the sea was the default |
| 64 | tree of the forest, as maps kept it before biomes: the 20 parameters of `ConiferParams::visit`, one word each (`f32`, or `u32` for a count). Read, never written | no tree |
| 128 | the biome, after the trees placed by hand (and their species) and up to the checksum: a `u32` count of trees, the names, then the numbers of `Biome::visit` (`biomes/binary.rs`) | the default biome, which has no tree, or the one-tree biome of flag 64 |
| 256 | the species of the placed trees, after them: one byte each, the index of its tree in the biome or 255 for one that the biome picks, padded with zeros to whole words | every placed tree picked by the biome |
| 512 | the atmosphere, after the biome and before the checksum: the 39 numbers of `Atmosphere::visit` (`atmosphere::binary`), one word each (`f32`, or `u32` for a count or a flag). Of a fixed length | the default atmosphere (the default Sun and sky) |
| 1024 | the entities of the scene (`ecs/binary.rs`), after the atmosphere and before the checksum, written only if there are any: a `u32` count, then per entity, parents before children, its identity and its parent's (`u64`, 0 for none), its name (`u32` length, UTF-8 padded to words), its local transform (10 `f32`: position, quaternion, scale), a `u32` mask of its components (1 camera, 2 light, 4 model, or 8 alone for a folder) and their fields; and as the last word the length of the section in bytes, because the biome before it takes the rest of the file | no entities |
| 2048 | the distances at which the levels of detail of each tree of the biome end, at the end of the biome's section (so it needs flag 128): four `f32` per tree, tree after tree (`biomes::binary`, [TREES](TREES.md#on-the-map)). Written only if a tree has other than the default distances | the default distances (45, 110, 240 and 2 500 m) |
| 4096 | the atmosphere begins with the elevation and the azimuth of the Sun (so it needs flag 512). Always written with an atmosphere | one word in their place, the time of day in minutes, which gives the place of the Sun: 38 numbers in all |
| 8192 | the roads, after the atmosphere and before the entities (`roads::binary`, [ROADS](ROADS.md)); the section ends with its own length, like that of the entities. The heights are then those without the roads | no road |

A new field takes a new flag (as the tree did, without a new version), is written only when it differs from the default, and keeps old files readable. Unknown flags are refused. `load` checks magic, version, grid, flags, length, checksum and finite values before allocating much (the entities also: unit quaternions, identities that are not zero or used twice, parents read before their children, names that are unique without regard to case and at most 128 bytes, at most 10 000 entities and one camera that plays); `save` writes a temporary file and renames it.
