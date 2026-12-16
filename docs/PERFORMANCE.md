# Performance

Measured on one machine: Intel Core i9-12900K (16 cores, 24 threads), NVIDIA GeForce RTX 3080, Windows 11, HDR scRGB output. The editor window is maximised, so the 3D view is 2299 × 1837 pixels (4.2 Mpixels). Release build, `RG_MEASURE=1` (see the README). The GPU is waited for after every frame, so `wall` is the CPU and the GPU added up; in normal use they overlap and the frame rate is capped at 60 by default. Each phase is 120 frames (180 for the fly-through) after the terrain has settled; the means vary by about ±0.1 ms from run to run and the 95th percentiles are within 0.5 ms of them. Numbers are in milliseconds.

Reproduce: `pwsh` with `RG_MEASURE=1 RG_SIDE_KM=5 RG_SCENARIOS=all RG_MEASURE_MAX=1 target\release\rustgine.exe`, plus `RG_SEED`, `RG_CAM`, `RG_WATER` and the other variables of the README to pick the scenario. The `MAP_HASH` line tells whether two builds generate the same map. `cargo build --release --features alloc-stats` adds the allocations per frame to the report.

## Where the frame goes (GPU, ms per pass)

Maps generated with the High mountains preset, seed 1, 512 cells for 2 and 5 km and 1024 for 16 km. "Wide" is the framed view of the whole map, "low" is 250 m above the ground, a third of the way up the map.

| Scenario | GPU total | terrain LOD | shadows | surfaces (G-buffer) | grass | clouds + water surface | lighting + water | wall |
|---|---|---|---|---|---|---|---|---|
| 2 km, wide | 3.67 | 0 | 0.08 | 2.01 | 0.11 | 0.61 | 0.76 | 5.22 |
| 2 km, low | 4.31 | 0 | 0.08 | 1.43 | 0.01 | 0.88 | 1.82 | 5.81 |
| 2 km, fly | 4.96 | 0.09 | 0.83 | 1.37 | 0.03 | 0.79 | 1.75 | 6.64 |
| 5 km, wide (lakes) | 5.33 | 0 | 0.08 | 2.57 | 0 | 0.34 | 2.24 | 7.09 |
| 5 km, low | 4.64 | 0 | 0.08 | 1.84 | 0.05 | 0.77 | 1.81 | 6.39 |
| 5 km, fly | 5.90 | 0.09 | 1.29 | 1.88 | 0.06 | 0.76 | 1.66 | 8.51 |
| 5 km, small brush stroke | 6.11 | 0.54 | 0.42 | 2.52 | 0 | 0.34 | 2.17 | 8.84 |
| 5 km, large brush stroke | 6.10 | 0.54 | 0.42 | 2.52 | 0 | 0.34 | 2.17 | 11.23 |
| 16 km, wide | 5.35 | 0 | 0.08 | 3.15 | 0 | 0.35 | 1.66 | 7.73 |
| 16 km, low | 5.42 | 0 | 0.08 | 2.96 | 0.05 | 0.77 | 1.47 | 7.58 |
| 16 km, fly | 8.06 | 0.38 | 2.13 | 2.87 | 0.04 | 0.78 | 1.43 | 11.16 |
| 16 km, small brush stroke | 8.81 | 2.11 | 1.32 | 3.14 | 0 | 0.35 | 1.66 | 12.35 |
| 16 km, large brush stroke | 8.72 | 2.07 | 1.32 | 3.10 | 0 | 0.35 | 1.65 | 14.30 |

What the tables say:

* The editor is GPU bound in every scenario: 200 frames per second or more at 4.2 Mpixels, with 1 ms of CPU per frame (below).
* The G-buffer of the terrain is the largest pass. With the wireframe-only mode, which keeps the geometry and drops the shading, the pass takes 0.53 ms instead of 2.49 ms (5 km, wide): about 2 ms are the pixel shader and the G-buffer writes of the terrain, 0.5 ms the geometry.
* A lake in view costs 0.45 ms of lighting for the reflection (5 km, camera at the water level, 1.47 ms with it and 1.02 ms without), and the scene copy and the full-screen pass of the water cost something even when no water is on screen.
* The shadow cascades cost 1.3 to 2.1 ms while the camera moves, because the trees that each cascade draws change, and 0.08 ms when it stands still (the shadows are kept).
* During a brush stroke the refinement of the terrain restarts at every frame: 0.5 ms at 5 km and 2.1 ms at 16 km, and the shadows are drawn again.

## CPU

| What | 5 km | 16 km |
|---|---|---|
| Frame, nothing changing (draw_editor + UI) | about 1.0 ms: scene recording 0.2, interface 0.28, `ExecuteCommandLists` 0.16, `Present` 0.3, overlay 0.05 | not split; `record_mean` of the report is 1.2 to 1.8 ms, which includes the timestamp queries that the measurement creates at every frame (about 0.4 ms) |
| Brush stroke, update of the terrain | 1.1 ms (small), 2.1 ms (large); of which the staging buffer 0.3 to 0.44 ms, errors 0.2 to 0.6, vertices 0.3 | 1.5 and 3.1 ms |
| Allocations per frame | 58 (2 KB) when nothing changes; 80 to 90 (76 to 87 KB) during a stroke | |
| Startup to the first captured frame (default map) | 330 ms (5 runs: 345, 329, 334, 332, 332) | |
| Generation | 1.05 s (512 cells) | 5.1 s (1024 cells) |
| Load of the map on the GPU, with the forest | 29 ms | 126 ms |
| Save and load of a `.rgterrain` file | 5 ms and 6 ms (3.2 MB) | 14 ms and 11 ms (12.6 MB) |

Generation by stage (milliseconds):

| Stage | 5 km | 16 km |
|---|---|---|
| shape | 21 to 46 | 71 to 81 |
| erosion, coarse loop (40 steps of river carving and talus) | 840 to 870 | 4 240 to 4 500 |
| erosion, rain | 81 | 154 |
| erosion, talus, carve, pits | 43 | 204 |
| hydrology | 33 | 150 to 157 |

Inside the coarse loop at 16 km (40 steps): the priority flood of the drainage takes 1.97 s, the rest of the drainage 0.27 s, the downstream and upstream passes 0.73 and 0.91 s, the breach of the closed basins 0.29 s, the accumulation 0.16 s, the talus 0.10 s. The flood is sequential by nature, and its output (the order of the samples) is what the rest of the generator is built on.

## Memory

| | 2 km | 5 km | 16 km |
|---|---|---|---|
| Video memory at startup | 260 MB | 260 MB | 260 MB |
| after the map is loaded | 273 MB | 278 MB | 381 MB |
| after the wide view | 520 MB | 528 MB | 665 MB |
| after the brush strokes | 520 MB | 525 MB | 626 MB |
| Peak working set of the process | 141 MB | 149 MB | 318 MB |

The video memory does not grow with the brush strokes (528 MB after the wide view and 525 MB after the strokes), and the Direct3D 12 debug layer reports nothing in the measured scenarios.

## Build

| | Before | After |
|---|---|---|
| Release build after a change to a shader (3 runs) | 6.93, 6.69, 6.75 s | 5.60, 5.44, 5.60 s |

## What was changed

| Commit | Change | Gain | Image |
|---|---|---|---|
| Compile the shaders at the same time in build.rs | 35 compiler runs on 35 threads | 1.2 s of 6.8 s per release build after a shader change | none (same shaders) |
| Read RG_MEASURE once | one environment lookup less per frame | 3 allocations per frame of 61 | none |
| Measurement instrumentation | stage times, UI time, allocations, map hash, scenario variables | none: it is what finds the next gains | none |

## What was tried and dropped

* **Flood of the drainage with one record per sample instead of four arrays** (to cut the cache misses): the generated map is identical bit for bit, but the coarse loop at 16 km goes from 4.48 s to 4.24 s (-5 %). Not worth the code.
* **The binary heap of the flood**: only 2 % of the samples go through it (24 000 of 1 M per call), so it is not the cost.
* **Water target in 16-bit float**: the view distance goes to 140 km, and half floats give 8 m of resolution at 8 km, which would show in the ripples and in the test of the bed. The four channels stay in 32 bits.
* **A depth pre-pass for the terrain**: the geometry costs 0.5 ms, and the shading could save only the overdraw of the 2 ms; no gain expected.

## Leads, with an estimate

| Lead | Estimate | Cost and risk |
|---|---|---|
| Skip the scene copy, the clear and the full-screen pass of the water when no water is in the frustum | 0.1 to 0.25 ms on maps with water, whenever it is out of view | Needs the bounds of the lakes and of the sea; exact |
| Pool the upload buffers of the edits (a new committed resource is made at every update) | 0.3 to 0.4 ms of CPU per edit frame (hidden by the GPU unless the CPU is slower) | Small; lifetimes follow the existing fences |
| Restart the refinement of the terrain only in the edited tiles | up to 2 ms of GPU per stroke frame at 16 km | Shader work; the passes after an edit run the whole depth of the tree |
| Parallel flood for the drainage (by tiles, with a merge) | up to 2 s of 5 s at 16 km | Changes the order of the samples, so the generated maps change (they are deterministic today); needs Frank's agreement |
| Cascade shadows of the far trees every other frame | 0.5 to 1 ms in the fly-through | Changes the image slightly; would be an option |
| Terrain pixel shader: fewer texture families per pixel, or a cheaper far material | the 2 ms of the terrain pass | Changes the image |
