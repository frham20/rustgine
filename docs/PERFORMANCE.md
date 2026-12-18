# Performance

## Measuring

The code is `editor/measure.rs`. `RG_MEASURE=1` with a release build: the editor generates a map, runs phases, prints and exits. It waits for the GPU after every frame, so `wall` adds CPU and GPU. It neither reads nor writes the saved settings.

| Variable | Effect (default) |
|---|---|
| `RG_SIDE_KM`, `RG_STEP_M` | Map size (5) and spacing (side / 512) |
| `RG_SEED`, `RG_PRESET=hills` | Seed (1), preset (High mountains) |
| `RG_VISTA` | `kind,seed,height,scale,roughness,blend,foot,depth,shore`; kind `mountains\|hills\|flat\|water` |
| `RG_FLATMAP`, `RG_LOAD=file` | Flat map or a saved one instead of generating |
| `RG_SCENARIOS` | `all` or `stroke`: still high, still low, fly, small stroke, large stroke, settle (`all`); `plant`; `play`; `none` (only show the map); anything else, e.g. `still`: the first three |
| `RG_POSE=low` | Low camera when nothing is measured |
| `RG_CAM` | `x,z,height,yaw,pitch` for still phases and captures |
| `RG_TIME` | Minutes of the day |
| `RG_CLOUDS` | A preset name, with dashes for spaces |
| `RG_LOOK` | `sun_size,sun_glow,haze,sky_depth,cloud_cover,bloom,sun_rays,vignette,grain,ray_softness,curvature` (leading values suffice) |
| `RG_WATER` | `absorption,visibility,refraction,reflect` (all four) |
| `RG_OFF` | `clouds,god_rays,grass,lights` |
| `RG_LIGHTS` | `count,range_m,intensity`: point lights in a spiral over the map, 3 m over the ground (0, 250, 50) |
| `RG_MEASURE_MAX` | Maximise the window |
| `RG_FLY_SHOT=frame:path` | Picture of one frame of the fly-through |
| `RG_FILE=path`, `RG_KEEP` | Time save and load; keep the file |
| `RG_SHADOWS_EVERY_FRAME` | No alternate far cascades (works without `RG_MEASURE`) |

Output lines: `CONFIG`, `MEMPOINT`, `GENERATE`, `GEN_STAGE`, `MAP_HASH` (same hash = same generated map), `LOAD_MAP`, `FOREST`, `WATER_JOB`, `VIEW`, `PHASE`, `RESULT` (wall, GPU total and per pass, record, update, settle, interface), `BRUSH_APPLY`, `PLANT_APPLY`, `SETTLE_LAG`. Build with `--features alloc-stats` for allocations per frame.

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

Other views at 5 km: sowing trees 5.0, Play 6.75; Water vista 3.15/3.05/3.96 and Hills vista 3.13/3.02/4.11 (high/low/fly).

Cloud pass by preset, worst view (16 km lake), ms: fair cumulus 1.10, tall 1.41, cumulonimbus 1.47, stratus 0.93, stratocumulus 0.85, altocumulus 1.22, cirrocumulus 0.64, cirrus 0.10, cirrostratus 0.08, mixed 1.14. **Budget: keep the cloud pass at or under 1.5 ms.**

CPU and memory (5 km / 16 km): idle frame about 1 ms CPU and 58 allocations; terrain update in a stroke about 0.7 to 1.8 ms; generation 1.05 s (512 cells) / 5.1 s (1 024); load on the GPU 29 / 126 ms; save and load 5+6 / 14+11 ms; video memory 260 MB at startup, about 530 / 665 MB once drawn. Release rebuild after a shader change: 5.5 s.

Lights of the entities (still views at 5 km, maximised window, `lighting` interval and GPU mean, ms; `RG_LIGHTS=count,range,intensity`; the effect off, or no lights, costs nothing measurable):

| Case | `lighting` high / low | GPU mean high / low |
|---|---|---|
| Before the lights existed | 1.38 / 1.11 | 3.96 / 3.67 |
| 0 lights | 1.38 / 1.10 | 3.96 / 3.67 |
| 8 lights, range 250 m | 1.44 / 1.11 | 4.02 / 3.68 |
| 32 lights, range 250 m | 1.58 / 1.18 | 4.17 / 3.75 |
| 32 lights, range 6 000 m (every pixel in reach of all) | 1.61 / 1.23 | 4.24 / 3.79 |

That is at most about +0.25 ms (high) and +0.13 ms (low) for the 32 allowed, with every pixel in range of every light. Measured with another copy of the editor open, so the numbers are only good to about ±0.1 ms.

Distances of the levels of detail of each tree (the `Fly` phase of a 5 km mountain map, `RG_SCENARIOS=all`, GPU mean 3.24 ms before and 3.22 ms after the tree's own distances replaced the constants of `forest_cull.hlsl`; `forest_draws` 0.046 ms both; they are root constants, so the cost is nil). What costs is a long distance chosen for a tree: in the same flight, the default distances give 1.46 ms of shadows, LOD 0 to LOD 2 ending at 600, 700 and 800 m give 20 ms, and all the levels ending at 5 to 8 m (single triangles) give 0.6 ms. (Measured with a temporary variable that set the distances of the first tree; to try some, set them in the Tree panel and use the tree on the map.)

## Where the time goes

GPU bound everywhere. The terrain G-buffer is the largest pass (about 2 ms of shading, 0.5 ms of geometry at 5 km). A lake in view adds 0.45 ms of reflection. Shadows cost 0.8 to 1.3 ms while the camera moves and 0.08 ms when it is still. A stroke restarts the refinement and redraws the shadows. The beams of sunlight add 0.25 to 0.45 ms at 16 km (`lighting` interval), at a quarter of the scene's size with 32 samples.

## Done, so do not redo

Parallel shader compilation; adaptive catch-up passes after edits; kept upload buffer per slot; water passes skipped when no water is in view; far cascades on alternate frames; `[branch]` around cliff, gravel, grit and fold work in the ground material.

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
| Alternate far cascades during edits too | 0.5 ms while sculpting | shadows of the edited ground lag |
| Rest of the ground shader (about 1.3 ms) | maybe 0.3 ms | many small items, each to verify visually |
