# Performance

Measured on one machine: Intel Core i9-12900K (16 cores, 24 threads), NVIDIA GeForce RTX 3080, Windows 11, HDR scRGB output. The editor window is maximised, so the 3D view is 2299 × 1837 pixels (4.2 Mpixels). Release build, `RG_MEASURE=1` (see the [developer guide](DEVELOPER.md#measuring)). The GPU is waited for after every frame, so `wall` is the CPU and the GPU added up; in normal use they overlap and the frame rate is capped at 60 by default. Each phase is 120 frames (180 for the fly-through) after the terrain has settled; the means vary by about ±0.1 ms from run to run and the 95th percentiles are within 0.5 ms of them. Numbers are in milliseconds.

Reproduce: `pwsh` with `RG_MEASURE=1 RG_SIDE_KM=5 RG_SCENARIOS=all RG_MEASURE_MAX=1 target\release\rustgine.exe`, plus `RG_SEED`, `RG_CAM`, `RG_WATER` and the other variables of the [developer guide](DEVELOPER.md#measuring) to pick the scenario. The `MAP_HASH` line tells whether two builds generate the same map. `cargo build --release --features alloc-stats` adds the allocations per frame to the report.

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

## Second pass: before and after

Release build, same machine and scenarios (`RG_SCENARIOS`), maps generated with the default seed. Mean GPU ms per frame, wall time per frame between brackets. "Before" is the first pass of this branch (e514b5e), "after" is the head of the branch.

| Scenario | Before | After |
|---|---|---|
| 2 km, still, high view | 3.37 | 3.05 |
| 2 km, fly-through | 4.75 (6.97) | 4.35 (6.20) |
| 2 km, stroke, small brush | 3.91 (6.20) | 3.36 (5.41) |
| 5 km, still, high view | 5.22 | 4.76 |
| 5 km, still, low view | 4.71 | 4.42 |
| 5 km, fly-through | 5.94 (8.61) | 5.25 (7.76) |
| 5 km, stroke, small brush | 6.10 (8.98) | 5.34 (8.05) |
| 5 km, stroke, large brush | 6.05 (12.22) | 5.17 (10.74) |
| 5 km, sowing trees | 5.60 | 5.01 |
| 5 km, standing in Play mode | 7.65 (9.97) | 6.75 (8.81) |
| 16 km, still, high view | 5.39 | 4.58 |
| 16 km, still, low view | 5.43 | 4.67 |
| 16 km, fly-through | 8.23 (11.29) | 6.43 (9.63) |
| 16 km, stroke, small brush | 8.86 (13.22) | 6.47 (9.55) |
| 16 km, stroke, large brush | 8.83 (16.13) | 6.39 (11.87) |
| Water vista 5 km, high / low / fly | 3.65 / 3.28 / 4.65 | 3.15 / 3.05 / 3.96 |
| Hills vista 5 km, high / low / fly | 4.10 / 3.35 / 4.71 | 3.13 / 3.02 / 4.11 |

Same views before and after, compared pixel by pixel (8-bit, status bar ignored): most are identical, the others differ by 1 to 16 pixels of 8.3 M, by 1/255 at most, except one low view of the 16 km map (19 pixels, up to 20/255). While the camera flies, a few hundred pixels differ (<= 3/255 at 2 and 5 km, < 20/255 at 16 km) because the far shadow cascades are one frame old; every settled image is identical. The D3D12 debug layer stayed silent in the scenarios all, plant, play and still. The real editor window was driven through generate, sculpt, undo, redo, plant, save, open, Play, Escape and the settings: the screens match the first-pass build.

## What was changed

| Commit | Change | Gain | Image |
|---|---|---|---|
| Compile the shaders at the same time in build.rs | 35 compiler runs on 35 threads | 1.2 s of 6.8 s per release build after a shader change | none (same shaders) |
| Read RG_MEASURE once | one environment lookup less per frame | 3 allocations per frame of 61 | none |
| Measurement instrumentation | stage times, UI time, allocations, map hash, scenario variables | none: it is what finds the next gains | none |
| Run only the passes that the terrain needs after an edit | the GPU tells the CPU, two frames later, how many refinement passes were needed; the next edit runs that many plus 2 | terrain LOD 0.54 to 0.16 ms (5 km), 2.11 to 0.65 ms (16 km) per stroke frame; GPU 6.1 to 5.8 and 8.8 to 7.4-7.6 | none: same triangle counts once settled (92 124 and 203 631), pixels identical |
| Reuse the upload buffer of the terrain updates | one kept buffer per frame slot, 1 to 32 MB, power of two | update 1.10/0.78/0.96 to 0.71/0.71/0.64 ms (small), 2.22/2.11/1.86 to 1.83/1.82/1.01 ms (large) | none |
| Skip the water passes when no water can be on screen | 16 x 16 cell boxes of each lake tested against the frustum and the view cone; the open sea always counts as visible | 0.14 ms of GPU when no water is in view (nothing when it is) | identical |
| Draw the far shadow cascades every other frame while the camera moves | near cascades every frame; the far ones alternate and keep their last matrix; everything is redrawn when the view stands still, the sun moves, the map or the shadow size changes, or the camera jumps. `RG_SHADOWS_EVERY_FRAME=1` turns it off | fly-through: shadows 1.28 to 0.84 ms (5 km), 2.15 to 1.31 ms (16 km) | <= 3/255 on a few hundred pixels while moving |
| Work out the rock, gravel and snow of the terrain only where they show | `[branch]` around the cliff, gravel, grit and fold work of the ground material | terrain surfaces 2.51 to 1.98 ms (5 km wide), 3.27 to 2.34 ms (16 km wide); GPU 16 km 5.49 to 4.60 | 1 to 16 pixels differ by 1/255 in 5 views, 8 pixels by <= 9/255 in one |
| Measure sowing trees and standing in Play mode | `RG_SCENARIOS=plant` and `play` | none: more of the editor is covered by the measurements | none |

## What was tried and dropped

* **Flood of the drainage with one record per sample instead of four arrays** (to cut the cache misses): the generated map is identical bit for bit, but the coarse loop at 16 km goes from 4.48 s to 4.24 s (-5 %). Not worth the code.
* **The binary heap of the flood**: only 2 % of the samples go through it (24 000 of 1 M per call), so it is not the cost.
* **Water target in 16-bit float**: the view distance goes to 140 km, and half floats give 8 m of resolution at 8 km, which would show in the ripples and in the test of the bed. The four channels stay in 32 bits.
* **A depth pre-pass for the terrain**: the geometry costs 0.5 ms, and the shading could save only the overdraw of the 2 ms; no gain expected.
* **Branches on the noise weights and on the distant hillside in the ground shader**: no gain (1.98/1.57/1.65 ms became 2.02/1.73/1.68 ms); the GPU already skips the work. Reverted.
* **Fewer texture families per pixel**: the texture reads cost only 0.15 to 0.2 ms of the ground pass, the landforms and deposits 0.2 ms (and they are needed). What is left of the ground pass, about 1.3 ms, is spread over many small things and the raster (0.5 ms).

## Leads, with an estimate

| Lead | Estimate | Cost and risk |
|---|---|---|
| Parallel flood for the drainage (by tiles, with a merge) | up to 2 s of 5 s at 16 km | Changes the order of the samples, so the generated maps change (they are deterministic today); needs Frank's agreement |
| Stagger the far cascades during edits as well | 0.5 ms while sculpting | The edit already redraws everything on purpose, because the terrain shape changes the shadows |
| Ground pass: the remaining 1.3 ms | maybe 0.3 ms | Many small costs, no single dominant one; each needs a visual check |
