# Terrain

## The map (`src/terrain/map.rs`)

`TerrainMap` is the only source of relief: `cells` per side, `step_m`, `courses` and `roads` (`RiverLayer`, `RoadLayer`: a change of the relief goes through `edit_natural`, [RIVERS](RIVERS.md), [ROADS](ROADS.md)), `heights` as `(cells + 1)²` `f32` rows along +Z (each row along +X), `water_level`, `forest` flag, optional `rivers` (`RiverParams`: the map has rivers and lakes above its water level), `trees` (`TreeLayer`), `vista` (`VistaParams`), `ground` (`Ground`, with its biomes) and its `paint`, `atmosphere` (`Atmosphere`, `src/atmosphere.rs`: the place and the look of the Sun, the air and the lens, the clouds and the god rays; the editor gives it to the renderer, which does not read it from the map).

* Side 1 to 16 km, spacing 0.5 to 16 m, at most `MAX_CELLS` = 8 192 cells per side: 0.5 m up to 4 km, 1 m up to 8 km, 2 m at 16 km. `grid_for(side, step)` keeps the side and adjusts the spacing so that `cells` is a multiple of `CELL_BLOCK` = 64 and within that limit.
* A sample takes 4 bytes in the map, 4 in the copy of the renderer and about 9.3 of video memory (heights, normals and their mips), and 4 more while there are roads. There is no streaming: the largest maps take about 540 MB of memory and 630 MB of video memory.
* `TerrainMap::with_spacing` (`resample.rs`) gives a map another spacing: cubic interpolation of the natural relief, or the mean around each sample for a coarser grid, then the roads are carved again.
* `flow_factor`: water is followed on a grid of at most 2 048 cells, of 3 m or more, because that work is sequential. A dense map gives it one sample in 2, 4 or 8.
* Default map (`TerrainMap::default`): flat, dry, 1 km, 1 024 cells (0.98 m), ground 200 m, water level 165 m, with the default vista, the sea (the ground sinks into the water beyond its edge). New and the generator start from the same vista.
* `height_at` is bilinear and clamped. `floor::Floor::ground` is the highest of the bilinear surface and both triangulations, and uses `Surroundings` outside the map. On a road it is the deck or the shoulder.
* **Every write returns a `DirtyRect`** (`min` included, `max` excluded); readers refresh only that. A change of `cells` or `step_m` needs a full rebuild.

## Level of detail: a quadtree (`quadtree.rs`, `surface.rs`, `terrain_surface.hlsli`, `terrain.hlsl`)

The ground is drawn as patches of 32 × 32 quads (`PATCH_CELLS`), instances of one index buffer. At level 0 the quads are the cells of the map; each level doubles their size, up to the one patch that covers the map. A map whose cells are no power of two has a tree that goes past its edge: the last heights go on there, and `terrain_vs` clips it (`SV_ClipDistance`).

* **Choice, on the CPU, each frame** (`quadtree::select`). A level reaches `detail × spacing × 2^level` metres (`Lod::reach_m` is that of level 0; `detail` is the "Terrain detail" setting, 256 to 768 cells). A square splits when its distance is within the reach of the level below. The distance is the horizontal one, or the distance from the camera to the nearest ground if that is more (`Lod::near_m`): from high up, nothing is finer than it needs to be. It depends on the place seen from above only, so that the shader finds the same level (`groundLevel`).
* **Culling** with the lowest and highest height of each square (`Pyramid`), for the camera, lowered by the curve of the Earth, and for each shadow cascade that is drawn. All take their levels from the camera, or the ground would shade itself.
* **No crack, no jump.** The vertices that the next level leaves out slide onto its triangles between 0.7 of the reach and the reach (`drawnHeight`). Every quad is cut along the same diagonal, so the triangles of a level lie on those of the next. Along a coarser patch, a patch uses only the vertices that both have (the side bits of the instance). `Lod::MIN_DETAIL` = 256 is what keeps patches that touch at most a level apart and their edges equal; the reason is in its comment, and `patches_that_touch_share_their_edge` checks it.
* **On the GPU** (`surface.rs`): the heights, one `R32_FLOAT` texture with a texel per sample, and the normals, `R16G16_SNORM` with a texel per cell and mips, which `terrain_normals.hlsl` works out from the heights. The pixel shader reads the normals, so the lighting does not depend on the level.
* `Terrain::prepare` tells whether the ground is not the one of the last frame (edited, levels moved with the camera, or `restart`): the trees settle on it again (`forest_anchor.hlsl`), as the heights slide with the camera.

`terrain/update.rs` handles `DirtyRect` edits: it copies the heights that changed, brings the `Pyramid`, the texture, the normals and their mips up to date around them, and records `Changes` by 64-sample blocks for the scenery.

### Placing or drawing something on the ground

Include `terrain_surface.hlsli`, from any stage:

| Function | Gives |
|---|---|
| `float groundHeight(float2 xz)` | The height of the triangle that is drawn at a place of the map, its level and slide included |
| `float4 groundSurface(float2 xz)` | That height, then the unit normal of the ground from the finest samples |
| `float sampleHeight(int2 p)`, `float2 gridPlace(float2 xz)` | The height of a sample of the map; the place of a point in cells |

They need the frame constants (`b0`) and the table of the heights (`t3`) and the normals (`t4`); `groundSurface` also needs the sampler `s3`. In the graphics pipelines both are bound for the whole frame, for every stage (`TERRAIN_SURFACE_ROOT`, by `Terrain::bind`). A compute root signature takes `terrain_surface_table()` as a parameter and `Terrain::bind_compute` sets it. Within one quad of a border between two levels, the drawn triangles may differ from `groundHeight` by a hundredth of the height that slides.

`GBuffer terrainSurface(float3 world, float3 n)` in `terrain.hlsl` gives the ground at a place with a unit normal: its materials, relief and colour. It is for the pixel shader of anything that must look like the ground. Call it outside any branch, as it takes derivatives. It also needs what `terrain_ps` has: the tiles (`t12`), the rock slopes (`t17`), the landforms (`t16`), and the materials and the paint of the layers of the ground (`t201` to `t344`, `t80`).

## Beyond the edge (`vista.rs`, `surroundings.rs`, `renderer/scenery/meshes.rs`)

`VistaKind`: Water (default), Mountains, Hills, Flat (saved as the bits 0 to 3 of `VistaKind::ALL`: Mountains, Hills, Flat, Water). `VistaParams::mountains()` is what maps had before the sea became the default. `VistaParams`: `seed` (0 = original), `height`, `scale`, `roughness`, `blend`, `foot_m` (above water, land vistas), `depth_m` (sea floor), `shore_m` (band where the generator lowers the map itself into the water). Each has a range constant; `clamped()` sanitises.

`Surroundings::height` continues the ground from the elevation of the edge to the chosen landscape; `outer_ranges` meshes it in rings. With Water, open water goes out to 150 km in growing rings, and ground deeper than 1 200 m out is not drawn. There is no view distance and no far plane.

Changing the type on an existing map only changes what lies beyond it; `shore_m` acts at generation.

## Water (`water.rs`, `water/`, `inland.hlsl`)

* **Sea level water** is drawn wherever the ground is below `water_level` (`lake_mesh`, a grid and rings of its own). With the **Water** vista and its waves on ([FEATURES](FEATURES.md#ocean--oceansettings-oceanrs-ocean_simhlsl-oceanhlsli)), it is the [open sea](#the-open-sea-oceanrs-rendereroceanrs) instead; the wireframe still shows the flat mesh.
* **Lakes and rivers above it.** `Water::new(relief, settings, shape)` derives them from the current heights without the roads (`TerrainMap::bedded_shared`) and the [rivers](RIVERS.md), so an edit can move or drain them. It runs on a worker thread, which also builds what follows it ([ARCHITECTURE](ARCHITECTURE.md)).
  * **Lakes** exist on maps with `rivers` settings. They are found on the grid of `flow_factor`: hollows at least 1 m deep and large enough, with a shore of shingle. A lake stands at the level of the river that leaves it, or a little under its rim if no river does.
  * **Rivers** follow their splines (`water/rivers.rs`), at the levels of their stations. Where one falls faster than `CASCADE_SLOPE` (0.2), it stands at most `CASCADE_DEPTH_M` over its ground. It foams where it falls.
  * **No water stands above the ground beside it** (`water/field.rs`). Water floods from the lakes and the courses over the ground that is lower, then is lowered, lowest first, wherever it would stand above a dry or unreached sample next to it: a lake to that ground, a river to it plus its own fall toward there. Up the current, a river also keeps the difference that its courses gave two samples of water and may climb back by `RECOVERY` (5 cm per metre), so that one low bank does not empty it far upstream. Neighbours are those that the triangles of the ground join. A bank that a brush has cut down is raised again by its river; where the ground falls too far for that, the river narrows or dries rather than leaving a wall of water.
  * Only blocks of 32 × 32 samples that some water comes near are kept.
* **They are drawn by the patches of the quadtree** (`water/patches.rs`, `renderer/scenery/inland.rs`): each square that holds water has a level for each vertex of its patch, and the camera's patches of the water are chosen with the levels of the ground and slide as it does (`select_within`, `inland_vs`). The water so meets the ground on the triangles that it is made of. A vertex beside the water carries its level on into the bank; a vertex with none drops its triangles. At a coarse level, a river narrower than the spacing shows only where a vertex falls in it.
* `Water::cover_at` keeps trees and grass off water and banks; `LandformMaps` carry it to the ground materials.
* The water passes run only when a patch of water or a box of the sea is in view (`Landscape::see_water`; the open sea always).

### The open sea (`ocean.rs`, `renderer/ocean.rs`)

* **Waves** (Tessendorf): a JONSWAP spectrum with the directional spreading of Hasselmann, bounded by the depth of the sea, over three squares of 1237, 181 and 31 m that repeat, each with its own band of wavelengths. `ocean.rs` draws the amplitudes on the CPU when the settings change; `ocean_sim.hlsl` turns them into displacement, slopes and foam with an FFT each frame.
* **Surface** (`ocean_surface.hlsl`): `ocean::squares` chooses squares of 32 × 32 cells by the distance to the camera, from 16 m (cells of 0.5 m) to the horizon of the round Earth; the vertices of a square slide onto those of the next level before it takes over, so the levels meet. Waves fade where the water is shallow; beyond the map the depth comes from a 512² texture made of `Surroundings::height`.
* **Foam** comes where the area of the surface of a cascade folds under a threshold that falls rarer with less wind (`ocean::Breaking`), fades over a few seconds and is drawn torn into lace. Along the shore `water_ps` adds surf from the depth of the bed, and `seaWetness` (`terrain_materials.hlsli`) darkens the ground that the waves wash.
* The eyes of the camera stay above the crests (`Floor::eye_level`). Vehicles and particles meet the flat water level, not the waves.

## Forest (`renderer/scenery/forest.rs`, `forest_cull.hlsl`)

* Tiles of about 125 m (at most 127 per side), each sown on a 16×16 jittered grid. Trees, which are copies of the models of the biomes, grow where the layers of the ground that have a biome with models lie (`ground_sample.rs` places the layers on the CPU as the shader does), as densely as their biomes say, thinned only near the water (`landforms::shore_room`); none stands under water, on a road or beside it (`Cover::clears`). No tree line or slope limit is built in: a layer's rules of altitude and slope say where its forest ends. Deterministic.
* Hand-placed trees come after the automatic ones of their tile; erased discs hide automatic ones. A placed tree under water or on a road is kept in the map but not drawn.
* The forest is culled by the GPU for the camera and each cascade. A stand (a tile with trees) is tested as a whole against the view; then each of its copies is tested and given a level of its model by its own distance to the camera, up to eight, with the distances of the model ([MODELS](MODELS.md)). No shadows beyond 6 000 m in the last cascade.
* **The biomes:** each layer of the ground may have a biome ([BIOMES](BIOMES.md)), which says how much forest there is (`forest_density`) and which models, at what scales. A cell grows a copy with the chance that the shares of the layers of each biome give it, times the density of that biome, thinned across mixed ground as the grass is (nothing under 0.22, all over 0.82), and takes its species from that biome by `Biome::pick`; a placed tree has the species that the Plant tool gave it, or the place picks one. A species is the slot of the biome times `MAX_TREES` plus the place of the model in it. `Stage::update_ground` (every frame, and from `load_map`) sows the forest again when the layers lie differently or a biome sows differently (`Ground::sows_like`), once the edits have paused for a moment. See [BIOMES](BIOMES.md#the-forest). The biomes may also have an undergrowth, sown on the same tiles but only around the camera ([BIOMES](BIOMES.md#undergrowth)).

## Grass (`grass.rs`, `grass/compute.rs`, `grass_generate.hlsl`, `grass.hlsl`)

Blades are generated on the GPU every frame around the camera: four LOD grids (cells of 0.56 m and multiples), classify → scan → commands → scatter → indirect draw with mesh shaders or instancing. Settings: draw distance and the end of each LOD; density, height, colour, material and plants come from the biomes of the layers under each blade ([BIOMES](BIOMES.md#grass)). The normal of a blade is mostly up, with a part of the side of the ribbon that the camera sees (the triangles turn counterclockwise seen from their normal, so `SV_IsFrontFace` is false on that side); how the lights of the entities fall on it is in [RENDERING](RENDERING.md#lights-of-the-entities). Off, nothing is generated and the ground stops blending toward the blade colour (`grassOff`). `terrain_surface.hlsli` puts blades on the drawn triangles. The classification leaves out the patches that a road touches (`road_cover.hlsli`).

## Ground materials (`terrain/ground.rs`, `renderer/ground.rs`, `ground_stack.hlsli`)

`TerrainMap::ground` (`Ground`) is one stack of at most 16 layers, from the bottom up. All have the same properties:

| Property | What it is |
|---|---|
| Type | What the ground is for the game: dirt (that of a new layer), grass, rocks, snow, ice, asphalt or water ([below](#terrain-type-terrainfootingrs)). It changes nothing of what is drawn |
| Look | The checker, which every layer has until another is chosen, a plain colour, or a material of the library |
| Repeat, tint | The metres that one repeat covers, and what multiplies the look (the colour itself of a plain one) |
| Tiling, near detail, far detail | How the repeats of a material are hidden, and two materials laid over the layer at other scales ([below](#tiling-and-details)) |
| Biome | None, or one of the biomes of the library, of which the ground keeps a copy (`Ground::biomes`, at most 8): its grass, plants and trees grow where the layer lies, painted or not |
| Automatic, amount | Whether the rules place it, or only the brush, and the share that it takes where they all hold |
| Rules (`RULES`) | Altitude above the water and slope in degrees. Each is `from`, `to` and `fade`, and a rule that a layer does not have bounds nothing |

`groundShares` (`ground_stack.hlsli`, for the ground and for the blades of grass) goes from the top of the stack down: each layer takes, of what the layers above left, its amount times the weight of each rule, and the bottom layer takes all that is left. The paint then goes over the result, by the slot of its layer. A layer has a slot (0 to 15) that stays when the stack is reordered: the paint and the tables of the GPU are by slot. The map keeps a copy of each biome that a layer or a planted tree refers to, at a slot that stays as long as it is referred to (`Ground::drop_unused_biomes`); two layers with a biome of the same name share the copy. A new map has one layer, "Base", a grey checker with no biome, so no grass and no tree.

`groundSurfaceAt` (`geology.hlsli`) composes the shares: the checker is squares of half the repeat (1 m), white and grey under the tint of the layer, where the grey is lighter (0.6) and darker (0.2) by turns from one square of ten times that side (10 m) to the next and the white is the same everywhere, laid on the one plane of the world that the ground faces most (so a slope shows one grid, with a break where the plane changes) and averaged over each pixel; a material or a plain colour takes its colour, normals and roughness (`layerPictures` in `ground_layers.hlsli`, from three sides). Unless a layer has a detail, it looks the same near and far: far off, its pictures average to their mean colour in the mips, and nothing tints the ground by distance or by noise, so what varies over a single layer is its lighting. The land beyond the map takes the layers as the map does. A material that the library no longer has leaves the layer its checker. The metal and the cut out of a material are not used. Its [specular](RENDERING.md#specular) is, blended by the shares of the layers; that of the materials of the details is not.

The rules read two RGBA8 maps with mips (`landforms.rs`; inner: the map; outer: `outer_span`), whose last channel is the water and its banks; the others are unused.

### Terrain type (`terrain/footing.rs`)

`Footing::at` says what the game meets at a place, its `TerrainType` and its height, in this order:

1. **Water** where the sea, a lake or a river stands over the ground; the height is then that of the water, without the waves.
2. On the **deck of a road**, what its surface stands for: asphalt is Asphalt, gravel is Rocks, dirt is Dirt. A shoulder, which looks like the ground around it, is of that ground.
3. Else the type of the layer that covers the most of the ground there (`Ground::layer_at`), paint included.

The logics of the Jeep and of the Huey ([LOGIC](LOGIC.md#a-game-session)) choose their effects by it. The physics of the vehicles does not read it yet.

### Tiling and details

Each layer says how it hides that its material repeats, and has a near and a far detail. All are off on a new layer and on maps made before them, which are drawn as before.

| Tiling (`Tiling`) | What it is |
|---|---|
| Method | **Shifted copies** (the default): two copies, each shifted by another amount every few repeats, blended by noise. **Hex tiles**: the picture is cut into hexagonal tiles, centred on the corners of a grid of triangles, each shifted and turned by its own amount, and each pixel blends the three around it (Mikkelsen, *Practical Real-Time Hex-Tiling*, JCGT 2022). The brighter texel weighs more, for less blur |
| Tile size | The repeats between the centres of two tiles (0.25 to 8; hex only, as the three below) |
| Rotation | Each tile is turned by up to this either way (0 to 180 degrees); 0 keeps a material with a direction |
| Offset, sharpness | How far each tile is shifted, and how sharply the tiles give way to each other (0 to 1) |

| Detail (`Detail`) | Near | Far |
|---|---|---|
| Enabled, material | off, none | off, none |
| Repeat | 0.4 m (0.05 to 4) | 48 m (4 to 512) |
| Rotation | 0 to 360 degrees | the same |
| Relief | 1 (0 to 4), multiplies that of the normal map | the same |
| Color, roughness | 0, 0 | 0.5, 0 |
| Distance from the camera (from, to, fade) | up to 40 m, fade 15 | from 60 m, fade 30 |
| Hex tiles: cut into them where the layer is | on | on |

A detail is a material of the library laid over the layer at its own scale. Its slopes are added to those of the layer. Its colour multiplies that of the layer by what each texel is next to the average of the picture (its smallest mip), and its roughness adds what each texel differs from that average, so the layer keeps its own on average; a texture without mipmaps has no average to compare with, and only gives its relief. The colour is applied over the tint of the grass, which would hide it far off. Where the method of the layer is hex tiles, a detail whose **Hex tiles** is on is cut into them too; else it is one plain copy, whose repeats show at a grazing angle. A checker has neither. Its relief is of the lighting only: the silhouette of the ground, its shadows and what rolls on it do not change.

A distance bound at an end of its range (1 m, 20 000 m) bounds nothing. A detail costs up to three texture reads for each plane that the ground is seen on and each layer under the pixel (nine with hex tiles), and nothing where its distance or its strengths leave it out.

### Paint (`terrain/paint.rs`, `ground_paint.hlsli`, `editor/tools/paint_tool.rs`)

`TerrainMap::paint` keeps for each texel a layer and how much of the ground it covers. It is a square over the map, 1 m a texel, up to 4 096 (about 4 m on a map of 16 km), blank until the first stroke. It goes to the GPU as `R8G8_UINT` with mips, and only the region that a stroke changed is uploaded. Any layer can be painted. The paint takes the place of what the rules give by its coverage, and the grass and the automatic forest (not the trees placed by hand) follow it with the biome of the painted layer (`Ground::shares`, `forest.rs`, `landforms.rs`).

## Generator (`terrain/generator/`)

`generate(&GeneratorParams, &Progress) -> Option<TerrainMap>` (None when cancelled). Same parameters, same map, whatever the thread count.

A dense map is first made on the grid of `flow_factor`, where the three first steps work; the last one refines it.

1. `base::shape` — noise massifs, valleys, spurs; preset (`HighMountains`, `Hills`, `Plateau`); `relief_m` limited to 0.6 × side; with the Water vista the edges sink (`sink_into_water`). The large forms depend on seed, preset and side only, not on the spacing.
2. `erosion::erode` — river carving and talus on a grid of at most 1 024 cells (40 steps), refinement level by level, rain droplets, talus, pit filling. Returns the depth of the sediment. Parameters `ErosionParams`: carving, deposition, rain, talus_deg, talus_passes, cliffs, hardness, lake_depth_m.
3. `hydrology::route` — priority flood from the edges (`drainage`), valleys along the streams (`RiverParams`: size, source_km2), fills places where water would stop, and returns the [rivers](RIVERS.md) that follow the streams. A valley floor lies at the depth of its channel under the lower of the banks beside it (at most `MAX_DIG` depths under its course). The ground around a lake keeps its level, and where a stream leaves it the valley is cut `OUTFLOW_CUT_M` under its surface.

4. `detail::refine` — only for a dense map: cubic interpolation to its grid, then bumps from three cells of the first grid down to 2.5 of the last. They are strong on rock and steep slopes, faint on soil and sediment, and there is none where the rivers and lakes will be.
5. `set_rivers` digs the channels of the rivers in the finished ground.

`StageClock` prints `GEN_STAGE` lines when `RG_MEASURE` is set. The drainage flood is sequential ; the carving of the valleys that repeats it is most of the time of a large map.

## Map files (`editor/map_text.rs`, `editor/heights.rs`)

A map is saved as two files: `Name.map.toml`, a text ([rules](CONTENT.md#text-files-text_filers)), and `Name.heights` beside it, which is binary, and a third, `Name.paint`, when its ground is painted.

| In the text | What it holds |
|---|---|
| `[terrain]` | `cells`, `step_m`, `water_level` |
| `[rivers]` | `size`, `source_km2`, and `splines = true` once the rivers are splines. Absent on a map without lakes |
| `[vista]` | `kind` (`mountains`, `hills`, `flat` or `water`), `seed` and the other numbers of `VistaParams` |
| `[atmosphere]` | The keys of `Atmosphere::visit`. Absent for the default one |
| `[ground]` | `paint`, set when the ground is painted. Absent when the ground is as a new map has it |
| `[[ground.biomes]]` | The biomes of the ground, written with the layers: `slot` (0 to 7), `name` and the keys of a [`.biome.toml`](BIOMES.md#files) |
| `[[ground.layers]]` | The whole stack from the bottom up, unless it is that of a new map: `slot` (0 to 15), `name`, `type` (`dirt`, `grass`, `rocks`, `snow`, `ice`, `asphalt` or `water`; dirt if absent), `look` (`checker` or `color`; `meadow`, `forest_floor`, `earth`, `rock`, `scree` and `snow`, which earlier versions drew, are read as `checker`, with the repeat of a checker and, where the tint was white, that of a new map or layer) or `material` (the identity of a material, 16 hexadecimal digits), `repeat_m`, `tint`, `biome` (the `slot` of one of `ground.biomes`, absent for none), `automatic`, `amount`, `altitude`, and `slope` (each `[from, to, fade]`, absent where it bounds nothing), then the tables `tiling`, `near_detail` and `far_detail`, each absent where it is as a new layer has it ([above](#tiling-and-details)) |
| `[planted]` | `trees`, a list of `[x, z, height]` with its species after it if one was picked (the slot of the biome times 8, plus the place of the tree), and `erased`, a list of `[x, z, radius]` |
| `[[river_points]]` | `id`, `x`, `z`, `height` for one that is not on the ground, `width` and `depth` for factors other than 1 |
| `[[river_courses]]` | `id`, `name`, `width_m`, `depth_m`, `bank_m`, `shore_m`, `slope`, `points` |
| `[[road_points]]` | `id`, `x`, `z`, and `height` for one that is not on the ground |
| `[[roads]]` | `id`, `name`, `width_m`, `shoulder_m`, `slope`, `surface` (`asphalt`, `gravel` or `dirt`), `points` |
| `[[entities]]` | Parents before children: `id`, `parent`, `name`, `position`, `rotation` (a quaternion, x y z w), `scale`, `folder`, and the tables `camera`, `light`, `model` and `logic` |

`Name.paint` is the layer of each texel and then its coverage, each in deflate, with a version, the side and a checksum (`editor/paint_file.rs`). A save that has no paint removes one that is beside the map.

The heights are those of the relief without the rivers and the roads, which are laid when it is read. `.heights` keeps them to 1/1024 m, so a map that was generated moves by less than 0.5 mm the first time that it is saved, and not after. Each height is written as what it differs by from the plane through its neighbours, in deflate, by runs of 128 rows, with a version, the number of cells and a checksum. A large map can give a file over the 100 MB that GitHub accepts; such a file needs Git LFS.

A save writes the text over the one that is there, keeping its comments: in `[[roads]]` or `[[entities]]` a comment stays at its place in the list. A text with a mistake is not written over, and Open says its line. A change that is made to the files of the open map is not read by itself: open it again. What a map that is refused may hold is the same in both formats (`map_file::check`).

## File format `.rgterrain` (`editor/map_file.rs`, version 1, little-endian)

Maps of earlier builds. They are read, never written: **Save** on one asks for the `.map.toml` to write, and leaves the old file as it is.

Magic `RGTERRAN`, `u32` version, `u32` cells, `f32` spacing, `f32` water level, `u32` flags; optional river settings, vista and tree (of old files); heights, then in old files flow and sediment; optional trees and their species, biome, atmosphere, roads and entities; `u64` FNV-1a checksum.

| Flag | Meaning | Absent means |
|---|---|---|
| 1 | flow, a layer of old files. Read past, never written | see flag 4 |
| 2 | sediment, the same | none |
| 4 | river size and source (2 × `f32`): the map has rivers | no river, or the default ones with flag 1 |
| 8 | placed trees and erased discs | none |
| 16 | no automatic forest; read, never written, and not followed | |
| 32 | vista (2 × `u32`, 7 × `f32`). Always written | mountains (`VistaParams::mountains()`): a file without it was made before the sea was the default |
| 64 | tree of the tree editor, as maps kept it before biomes: 20 words. Read past: biomes no longer grow such a tree | no tree |
| 128 | the biome, after the trees placed by hand (and their species) and up to the checksum: a `u32` count of trees, the names, the models with flag 16384, then the numbers of `Biome::visit` (`biomes/binary.rs`) | no biome. It is read as the biome of the layer of the default ground |
| 256 | the species of the placed trees, after them: one byte each, the index of its tree in the biome or 255 for one that the biome picks, padded with zeros to whole words | every placed tree picked by the biome |
| 512 | the atmosphere, after the biome and before the checksum: the 39 numbers of `Atmosphere::visit` (`atmosphere::binary`), one word each (`f32`, or `u32` for a count or a flag). Of a fixed length | the default atmosphere (the default Sun and sky) |
| 1024 | the entities of the scene (`ecs/binary.rs`), after the atmosphere and before the checksum, written only if there are any: a `u32` count, then per entity, parents before children, its identity and its parent's (`u64`, 0 for none), its name (`u32` length, UTF-8 padded to words), its local transform (10 `f32`: position, quaternion, scale), a `u32` mask of its components (1 camera, 2 light, 4 model, 16 logic, or 8 alone for a folder) and their fields; and as the last word the length of the section in bytes, because the biome before it takes the rest of the file | no entities |
| 2048 | four distances for each tree of the tree editor in the biome, at the end of the biome's section (so it needs flag 128). Read past, never written (`biomes::binary`) | none |
| 4096 | the atmosphere begins with the elevation and the azimuth of the Sun (so it needs flag 512). Always written with an atmosphere | one word in their place, the time of day in minutes, which gives the place of the Sun: 38 numbers in all |
| 8192 | the roads, after the atmosphere and before the entities (`roads::binary`, [ROADS](ROADS.md)); the section ends with its own length, like that of the entities. The heights are then those without the roads | no road |
| 16384 | the models of the biome, in its section after the names (so it needs flag 128): a `u64` identity per entry, 0 for a tree of the tree editor, which is left out. Written when the biome has a model | every entry of the biome is a tree of the tree editor, left out |

A new field takes a new flag (as the tree did, without a new version), is written only when it differs from the default, and keeps old files readable. Unknown flags are refused. `load` checks magic, version, grid, flags, length, checksum and finite values before allocating much (the entities also: unit quaternions, identities that are not zero or used twice, parents read before their children, names that are unique without regard to case and at most 128 bytes, at most 10 000 entities and one camera that plays); `save` writes a temporary file and renames it.
