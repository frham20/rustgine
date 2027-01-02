# Performance

## Measuring

The code is `editor/measure.rs`. `RG_MEASURE=1` with a release build: the editor generates a map, runs phases, prints and exits. It waits for the GPU after every frame, so `wall` adds CPU and GPU. It neither reads nor writes the saved settings.

| Variable | Effect (default) |
|---|---|
| `RG_SIDE_KM`, `RG_STEP_M` | Map size (5) and spacing (side / 512) |
| `RG_SEED`, `RG_PRESET=hills` | Seed (1), preset (High mountains) |
| `RG_VISTA` | `kind,seed,height,scale,roughness,blend,foot,depth,shore`; kind `mountains\|hills\|flat\|water` |
| `RG_FLATMAP`, `RG_LOAD=file` | Flat map or a saved one, with its entities, instead of generating. `RG_FLATMAP=60`: with hills of 60 m |
| `RG_SCENARIOS` | `all` or `stroke`: still high, still low, fly, small stroke, large stroke, settle (`all`); `plant`; `play`; `roads` (drags the point where the first road of `RG_ROADS` forks, then settles); `none` (only show the map); anything else, e.g. `still`: the first three |
| `RG_POSE=low` | Low camera when nothing is measured |
| `RG_CAM` | `x,z,height,yaw,pitch` for still phases and captures |
| `RG_ROAD_CAM` | `road,s,distance,yaw,pitch`: looks at a place `s` metres along a road of `RG_ROADS`, from that far; the yaw is from the direction of the road |
| `RG_SUN` | `elevation,azimuth` of the Sun in degrees |
| `RG_CLOUDS` | A preset name, with dashes for spaces |
| `RG_LOOK` | `sun_size,sun_glow,haze,sky_depth,cloud_cover,bloom,sun_rays,vignette,grain,ray_softness,curvature` (leading values suffice) |
| `RG_WATER` | `absorption,visibility,refraction,reflect` (all four) |
| `RG_OCEAN` | `wind,direction,swell,choppiness`: the waves of the sea, leading values suffice |
| `RG_OFF` | `clouds,god_rays,grass,lights,particles,dof,transparency,ocean,details,hex` (the last two: the [details and the hex tiles](TERRAIN.md#tiling-and-details) of the layers of the ground) |
| `RG_TRANSPARENCY` | `low\|medium\|high\|ultra` (`high`): the quality of the transparency |
| `RG_DOF` | Turns the depth of field on: `on`, or the near and far distances in metres, then the transition and the blur in percent (`5,100,100,1.2`); works without `RG_MEASURE`, where the saved settings do not replace it |
| `RG_UPSCALE`, `RG_SHARPNESS` | `off\|native\|quality\|balanced\|performance\|ultra` (`off`), 0 to 1 (0.5): the upscaling; its cost is in the `output` time |
| `RG_LIGHTS` | `count,range_m,intensity`: point lights in a spiral over the map, 3 m over the ground (0, 250, 50) |
| `RG_MODEL` | `name,count,spacing_m`: copies of a model of the library on a square grid around the middle of the map (1, 10) |
| `RG_ROADS=n` | n groups of six roads that meet in every way, 1 km apart |
| `RG_SELECT_ROAD=n` | Selects the road n of `RG_ROADS` with the Edit tool, in every phase and in captures; with no such road, the Roads row |
| `RG_SELECT_RIVER=n` | The same for the rivers: selects the river n with the Edit tool, or the Rivers row |
| `RG_MEASURE_MAX` | Maximise the window |
| `RG_WORKSPACE=biomes` | Open the Asset Library on a biome, whose test patch is drawn beside the scene (`patch` in `RESULT`, which `gpu` does not count) |
| `RG_SPACING` | Gives the map another spacing after it is made, as the Terrain properties do; prints `SPACING` |
| `RG_WIREFRAME` | `1` the wireframe over the scene, `2` the wireframe alone |
| `RG_DETAIL` | Terrain detail, in cells (256 to 768) |
| `RG_FLY_SHOT=frame:path` | Picture of one frame of the fly-through |
| `RG_FILE=path`, `RG_KEEP` | Time save and load of the map as `.map.toml` and `.heights`; keep the files |
| `RG_SHADOWS_EVERY_FRAME` | Every shadow cascade drawn at every frame, none kept (works without `RG_MEASURE`) |
| `RG_PROFILER` | `overview\|gpu\|cpu\|memory`: opens the [profiler](PROFILER.md) on that tab with the editor (works without `RG_MEASURE`) |

A generated map has no forest, as every new map: its biomes have no model, and `RG_MEASURE` gives them none, so a generated map measures the ground and the grass. To measure a forest, load a map whose biomes have models with `RG_LOAD`. The forest figures of this page from before biomes held only models were measured with the conifers that the forest then grew itself, the Pine preset at 11 to 26 m.

Output lines: `CONFIG`, `MEMPOINT`, `GENERATE`, `GEN_STAGE`, `MAP_HASH` (same hash = same generated map), `LOAD_MAP`, `FOREST`, `WATER_JOB`, `VIEW`, `PHASE`, `RESULT` (wall, GPU total and per pass, `patch`, record, update, settle, interface), `BRUSH_APPLY`, `PLANT_APPLY`, `SETTLE_LAG`. `RESULT` also gives the blocks asked of the heap per frame (`allocs_mean`) and their size. The same figures, and much more, are in the [profiler](PROFILER.md).

To compare two builds: same machine, one window at a time, same variables, mean and p95. Means vary by about ±0.1 ms.

## Reference numbers

i9-12900K, RTX 3080, HDR, maximised window (3D view 2299 × 1837), seed 1, High mountains, 512 cells at 2 and 5 km, 1 024 at 16 km. Mean GPU ms per frame, measured before the cloud layers and Sun occlusion; recheck against `main` before judging a change.

| Scenario | 2 km | 5 km | 16 km |
|---|---|---|---|
| Still, high view | 3.05 | 4.76 | 4.65 |
| Still, low view | | 4.42 | 4.72 |
| Fly-through | 4.35 | 5.25 | 6.44 |
| Small stroke | 3.36 | 5.34 | 6.47 |
| Large stroke | | 5.17 | 6.39 |

Upscaling (FSR 3.1.6, sharpness 0.5), same machine, 2381 × 1846 view, seed 1, High mountains at 5 km, `RG_SCENARIOS=still`, mean GPU ms per frame, measured with the grass plants in:

| `RG_UPSCALE` | Still, high view | Still, low view | Fly-through |
|---|---|---|---|
| `off` | 4.17 | 3.96 | 4.39 |
| `native` | 5.60 | 5.35 | 6.02 |
| `quality` | 3.37 | 3.34 | 3.93 |
| `balanced` | 2.79 | 2.91 | 3.50 |
| `performance` | 2.60 | 2.61 | 3.14 |

FSR and the bloom at the size of the picture take about 1 to 1.5 ms of it (the `output` time: 0.17 ms without upscaling).

Depth of field (71 samples, blur 1.2 %), same machine, 2381 × 1846 view, High mountains at 5 km: about 0.55 to 0.6 ms of the `output` time, without upscaling and with `RG_UPSCALE=quality` (it runs at the size of the picture either way).

Other views at 5 km: sowing trees 5.0, Play 6.75 (when it filled the window); Water vista 3.15/3.05/3.96 and Hills vista 3.13/3.02/4.11 (high/low/fly).

Cloud pass by preset, worst view (16 km lake), ms: fair cumulus 1.10, tall 1.41, cumulonimbus 1.47, stratus 0.93, stratocumulus 0.85, altocumulus 1.22, cirrocumulus 0.64, cirrus 0.10, cirrostratus 0.08, mixed 1.14. **Budget: keep the cloud pass at or under 1.5 ms.**

CPU and memory (5 km / 16 km): idle frame about 1 ms CPU and 58 allocations; terrain update in a stroke about 0.7 to 1.8 ms; generation 1.05 s (512 cells) / 5.1 s (1 024); load on the GPU 29 / 126 ms; save and load 5+6 / 14+11 ms; video memory 260 MB at startup, about 530 / 665 MB once drawn. Release rebuild after a shader change: 5.5 s.

Dense maps and the quadtree (seed 1, High mountains, terrain detail 256). "Before" is the bintree on the GPU that the quadtree replaced:

| | 5 km, 9.8 m, before | 5 km, 9.8 m | 5 km, 2 m | 16 km, 4 m, before | 16 km, 4 m | 16 km, 2 m | 4 km, 0.5 m |
|---|---|---|---|---|---|---|---|
| Still, high view, GPU ms | 2.38 | 2.08 | 2.22 | 2.59 | 2.58 | 2.55 | 2.28 |
| Still, low view | 1.97 | 2.03 | 2.28 | 2.85 | 2.92 | 2.94 | 2.22 |
| Fly-through | 2.92 | 2.92 | 3.59 | 8.97 | 4.53 | 4.61 | 3.66 |
| Small stroke | 2.56 | 2.44 | 2.67 | 8.94 | 4.01 | 4.04 | 2.59 |
| Update in a small stroke, CPU ms, mean and max | 0.5, 2.8 | 0.3, 1.8 | 0.7, 3.5 | 0.5, 2.1 | 0.6, 3.5 | 0.8, 2.5 | 0.7, 3.4 |
| Update in a large stroke | 0.7, 2.8 | 0.4, 2.1 | 2.1, 6.6 | 1.2, 3.1 | 0.8, 3.1 | 2.1, 5.3 | 13.1, 22.3 |
| Video memory once loaded, MB | 234 | 203 | 272 | 1 241 | 440 | 909 | 790 |
| Generation, s | 1.0 | 0.9 | 2.0 | 14.4 | 6.9 | 9.7 | 4.6 |

Dragging a road point where three roads meet (4 km, `RG_SCENARIOS=roads RG_ROADS=1 RG_FLATMAP=60`, window not maximised, means of three runs, ms). "Before" looked at every segment in reach for every sample, and made new buffers for each frame:

| Spacing | Lay the roads and dig, before | after | Refresh, before | after | Whole frame, before | after |
|---|---|---|---|---|---|---|
| 0.5 m | 9.5 | 4.0 | 14.4 | 2.3 | 30.6 | 9.8 |
| 1 m | 3.8 | 2.2 | 13.0 | 1.4 | 21.7 | 6.2 |
| 4 m | 2.2 | 1.7 | 11.9 | 1.1 | 17.9 | 5.2 |

Generation with the rivers carved from records that hold what a sample needs (`erosion/rivers.rs`), same maps: 2.0 s to 1.8 s at 5 km and 2 m, 7.2 s to 5.6 s at 16 km and 4 m.

Roads (5 km, 4 m spacing, `RG_FLATMAP=60`, a low view of an intersection in the grass, three runs each): the generation of the grass goes from 0.05 to 0.11 ms, since it looks the roads up; everything else, the roads themselves included, is within the noise (GPU mean 1.66 to 1.69 ms without, 1.67 to 1.85 with six roads). While a point is dragged the ground follows at every frame (table above); the water and the trees follow 0.4 s after the last move. Bringing the roads over the simplified ground costs 0.02 to 0.03 ms (GPU mean 1.13 to 1.15 ms before, 1.16 to 1.17 with it, from 1 200 m with `RG_DETAIL=256`), and nothing where the ground is exact.

Selecting a road (4 km, `RG_ROADS=4`: 24 roads, 11 km; maximised window; `ui_mean`, ms of CPU for each frame, high view / low view / flight). Before, the CPU cast a ray through the grid for every 8 pixels of every line; now the GPU compares the lines with the depth of the ground (`road_marks.rs`):

| Spacing | Not selected | Selected, before | Selected |
|---|---|---|---|
| 4 m | 0.03 / 0.03 / 0.03 | 7.6 / 4.1 / 4.6 | 0.11 / 0.12 / 0.12 |
| 1 m | 0.02 / 0.02 / 0.02 | 33.8 / 14.1 / 16.5 | 0.11 / 0.10 / 0.12 |
| 0.5 m | 0.02 / 0.02 / 0.02 | 102 / 34.7 / 40.3 | 0.12 / 0.18 / 0.15 |

On the GPU, the copy of the depth and the lines are within the noise (less than 0.1 ms). The CPU still walks every station to join them into pieces: 1.8 ms with 600 roads (280 km).

Transparency (RTX 3080, 1920 × 1200, still low view of a flat map, `lighting` interval / GPU mean, ms, medians of three runs; `RG_TRANSPARENCY`, `off` is `RG_OFF=transparency`). Two test models of panes: ten panes apart, a few layers at most on a fifth of the view, and 24 panes one behind the other on about 40 % of it (some 22 million fragments, more than any pool holds):

| Quality | Ten panes | 24 layers |
|---|---|---|
| off (drawn opaque) | 0.34 / 1.30 | 0.33 / 1.38 |
| Low | 0.44 / 1.42 | 0.89 / 1.93 |
| Medium | 0.49 / 1.47 | 1.24 / 2.28 |
| High | 0.49 / 1.47 | 2.18 / 3.22 |
| Ultra | 0.49 / 1.48 | 2.30 / 3.34 |

With no transparent surface in view the pass is not recorded. The pool of Ultra (256 MB) must fit in video memory: in one series, with 7.8 of the 10 GB taken by other programs, Ultra alone took 29 ms on the 24 layers and 2.7 ms on the ten panes, and High stayed as above.

Lights of the entities (still views at 5 km, maximised window, `lighting` interval and GPU mean, ms; `RG_LIGHTS=count,range,intensity`; the effect off, or no lights, costs nothing measurable):

| Case | `lighting` high / low | GPU mean high / low |
|---|---|---|
| Before the lights existed | 1.38 / 1.11 | 3.96 / 3.67 |
| 0 lights | 1.38 / 1.10 | 3.96 / 3.67 |
| 8 lights, range 250 m | 1.44 / 1.11 | 4.02 / 3.68 |
| 32 lights, range 250 m | 1.58 / 1.18 | 4.17 / 3.75 |
| 32 lights, range 6 000 m (every pixel in reach of all) | 1.61 / 1.23 | 4.24 / 3.79 |

That is at most about +0.25 ms (high) and +0.13 ms (low) for the 32 allowed, with every pixel in range of every light. Measured with another copy of the editor open, so the numbers are only good to about ±0.1 ms.

Models of the entities (5 km, maximised window, `RG_MODEL=Tree,count,12`: the Pine preset exported and imported, 7 652 / 3 012 / 1 266 / 4 triangles; means in ms). 9 999 pines are 3 draws and 6.4 million triangles in the low view:

| Case | GPU high / low / fly | `shadows` fly | `surfaces` fly | Interface, CPU |
|---|---|---|---|---|
| No model | 3.75 / 3.47 / 4.48 | 0.75 | 1.52 | 0.4 |
| 1 000 pines | 3.97 / 3.56 / 4.79 | 0.90 | 1.67 | 0.7 |
| 9 999 pines | 4.87 / 4.78 / 7.36 | 2.41 | 2.70 | 0.8 to 1.3 |
| 9 999 spheres hidden past 160 m | 4.41 / 4.35 / 4.76 | 0.79 | 1.62 | not measured again |

The interface was 2.0 ms with 1 000 pines and 5.9 ms with 9 999 while the Scene panel built a row for every entity. It now builds those in sight (`scene_panel::rows`), and an entity whose model is drawn has no marker. The GPU columns were measured before that.

Levels made by the import (`models/simplify.rs`; 5 km, a view of 2380 × 1837, `RG_MODEL=…,count,spacing`, means in ms). The pine is the finest level of the one above, 12 m apart; the rock has 202 500 triangles and one more level of 1 797, 8 m apart:

| Case | GPU high / low / fly | `shadows` fly | `surfaces` fly | Interface, CPU |
|---|---|---|---|---|
| No model | 3.97 / 3.78 / 4.65 | 0.79 | 1.61 | 0.3 |
| 1 000 pines, one level | 4.56 / 4.46 / 6.16 | 1.61 | 2.32 | 0.6 |
| 1 000 pines, levels made | 3.88 / 3.71 / 4.91 | 0.87 | 1.75 | 0.5 |
| 9 999 pines, one level | 10.98 / 10.63 / 19.11 | 8.84 | 8.06 | 3.2 |
| 9 999 pines, levels made | 4.21 / 4.38 / 6.85 | 2.00 | 2.62 | 0.9 |
| 1 000 rocks, one level | 3.81 / 8.57 / 28.27 | 10.24 | 15.83 | 1.8 |
| 1 000 rocks, levels made | 4.01 / 3.60 / 4.81 | 0.84 | 1.72 | 0.5 |
| 9 999 rocks, one level | 4.00 / 68.47 / 215.54 | 89.53 | 123.81 | 5.2 |
| 9 999 rocks, levels made | 4.04 / 4.04 / 6.22 | 1.49 | 2.49 | 1.2 |

The level of each copy, by its own distance (a `Fly` phase of a 5 km mountain map with 196 741 conifers, `RG_SCENARIOS=all`, three runs each, ms): before, the level was that of the tile (125 m) by its nearest point, which gave the whole tile the level of its nearest tree; after, a tree has the level that its distance calls for, and the draws are one for each level and view instead of one for each run of tiles.

| | GPU mean | `forest_draws` | `shadows` | `surfaces` |
|---|---|---|---|---|
| By tile, default distances | 3.22 | 0.046 | 1.45 | 0.70 |
| By tree, default distances | 2.30 | 0.053 | 0.72 | 0.50 |
| By tree, 20, 50, 100 and 2 500 m | 2.03 | 0.052 | 0.49 | 0.46 |
| By tree, all the levels ending at 5 to 8 m | 1.79 | 0.052 | 0.34 | 0.38 |
| By tree, LOD 0 to LOD 2 ending at 600, 700 and 800 m | 17.5 | 0.052 | 14.8 | 1.69 |

The test of each tree costs 0.007 ms more than the test of a tile in `forest_draws`, and the picture is lighter because the trees that were drawn at a finer level than their own distance asked for no longer are (a tile with a tree at 40 m had all its trees as LOD 0). The still views have no cost: the culling is only recorded again when a view changes. The lists take 4 bytes for each tree and view (3.9 MB for the 196 741 trees; video memory 293 to 296 MB after loading), the counts 143 KB. With a second tree of the biome, 6 000 trees placed by hand and an erased disc: 3.8 ms against 6.7 before, `forest_draws` 0.08 ms; 0.08% of the pixels differ between the two ways of culling, at the trees where a level changes. (Measured with a temporary variable that set the distances of the first tree.)

The Asset Library, beside the scene (release, 5 km map, maximised window, RTX 3080). Its test patch is a second world, which holds memory and GPU time only while a biome is shown:

| Library | Scene, high / low / flight (GPU ms) | Test patch (GPU ms) | Video memory (MB) |
|---|---|---|---|
| Closed | 4.1 / 3.75 / 4.9 | none | 722 |
| On a tree | 4.1 / 3.7 / 4.8 | none (the preview is not timed) | 822 |
| On a biome | 4.0 / 3.7 / 4.8 | 2.4 | 992 |

The CPU time of a frame is about 0.7 ms with the library closed, as it was before there was one, and 1.2 to 1.5 ms with a biome shown.

Open sea with waves (RTX 3080, HDR, maximised window, Water vista, flat 1 km map, `RG_SCENARIOS=still`, wind 6.5 m/s), mean GPU ms per frame, against the flat sea it replaces (a07d2a7): the FFT takes about 0.1 ms, the rest is the surface and its shading.

| View | Flat sea | With waves |
|---|---|---|
| From the beach | 2.4 | 3.5 |
| From 315 m up | 3.1 | 3.9 |
| Low Sun | 2.6 | 3.1 |
| Straight down from 255 m | 3.5 | 4.0 |
| 2.6 m over the water | 2.6 | 2.9 |

Reflections of the land are traced from the rough sea only toward where there can be land, along a flatter wave: traced as from calm water they cost 1 ms more, the rays going every way.

## Where the time goes

GPU bound everywhere. The terrain G-buffer is the largest pass (about 2 ms of shading, 0.5 ms of geometry at 5 km). A lake in view adds 0.45 ms of reflection. Shadows cost little while the view is still, and a stroke redraws them; in a forest they cost most while something in them moves (below). The beams of sunlight add 0.25 to 0.45 ms at 16 km (`lighting` interval), at a quarter of the scene's size with 32 samples.

Shadows kept while the view or a vehicle moves (release, RTX 3080, an 8 km map with 371 455 firs, a view of 1746 × 1346, 4 096 shadow maps; GPU ms, mean / 95th percentile, then the `shadows` mean). "Before" drew the scenery cascades again at every frame where the camera moved or a model changed:

| Case | Before | `shadows` | After | `shadows` |
|---|---|---|---|---|
| Play, the Jeep at rest | 15.2 / 17.1 | 9.3 | 5.9 / 6.0 | 0.00 |
| Play, the Jeep driving | 20.2 to 21.5 / 20.7 to 22.6 | 14.5 | 6.8 to 7.0 / 11.6 to 12.2 | 0.42 |
| Camera alone at 18 m/s | 16.3 / 16.9 | 10.0 | 6.9 / 11.0 | 0.48 |
| Camera alone at 300 m/s | 19.4 / 21.8 | 12.9 | 12.4 / 14.7 | 5.6 |

The frames that draw a cascade again are the slow ones of the 95th percentile. At 18 m/s about one frame in nine draws one, at 300 m/s every frame does. The map of what moves adds 4 MB of video memory.

A moving camera has the boxes drawn ahead of it (grande-vallée seen from the road, 8 km, the owner's settings, `shadows` mean of a straight flight, ms, without and with): at 18 m/s of the measurement, whose step is one sixtieth of a second a frame, 0.29 and 0.19; at 60, 0.87 and 0.55; at 160, 2.30 and 2.09; at 300, 3.35 and 3.03. Nearly all of a redraw is the trees of the first cascade.

## Done, so do not redo

Parallel shader compilation; kept upload buffer per slot; water passes skipped when no water is in view; shadow cascades kept while the camera stays in their margin; `[branch]` around cliff, gravel, grit and fold work in the ground material. Also: the ground drawn after what stands on it; one cloud texel in four marched and the others reused; the haze at the horizon read from a table; grass in mesh groups of 8 blades; water-following work off the frame thread; large maps opened faster; shadow textures sampled without the upscaling bias.

Grande-vallée with the owner's settings (RTX 3080, a view of 2381 × 1846), mean GPU ms, before (4229f59) and after these, still high / still low / flight at 300 m/s:

| Camera | Before | After |
|---|---|---|
| Framing the map | 7.6 / 9.1 / 10.0 | 5.7 / 6.0 / 6.9 |
| Above the road (`RG_CAM=169,1996,93.5,0,-0.02`) | 11.2 / 11.2 / 15.1 | 7.0 / 7.0 / 10.3 |

## Tried and dropped

| Idea | Why not |
|---|---|
| One record per sample in the drainage flood | identical maps, only 5 % faster |
| Another priority queue for the flood | only 2 % of samples use the heap |
| Water target in 16-bit float | 8 m of resolution at 8 km would show |
| Depth pre-pass for the terrain | no gain expected over 0.5 ms of geometry |
| Branches on noise weights and distant hillside | no gain |
| Fewer texture families per pixel | texture reads are only 0.15 to 0.2 ms |

## Leads

| Lead | Estimate | Cost |
|---|---|---|
| Parallel drainage flood (tiles and merge) | up to 2 s of 5 s of a 16 km generation | changes generated maps: needs the owner's agreement |
| Rest of the ground shader (about 1.3 ms) | maybe 0.3 ms | many small items, each to verify visually |
