# Code review

A reading of the whole repository (about 21 500 lines of Rust and HLSL, `build.rs`, `Cargo.toml`, the README) together with the measurements of [PERFORMANCE.md](PERFORMANCE.md). Each finding has an impact (what it costs if left) and an effort (what a fix takes), both low, medium or high. What is marked **done** is in the commits of this branch; the rest is a recommendation. Nothing was changed that alters the behaviour or the image.

## Architecture

* **Entry and windowing:** `main.rs`, `cli.rs`, `window.rs`, `window_input.rs`. One window, shared by the editor and `--runtime`.
* **Engine:** `renderer.rs` and `renderer/` (frame loop, passes, targets, ImGui overlay, scenery, map synchronisation), `pipeline.rs` (root signature and the 35 pipelines), `gpu.rs` (device helpers, one fence timeline), `display.rs` (HDR and the swap chain), `scene.rs` (settings and animation), `grass/`, `terrain.rs` and `terrain/` (the GPU terrain with its LOD tree, the map, the generator, the water, the trees, the vista).
* **Editor:** `editor/` (state, panels, tools, history, `.rgterrain` files, settings persistence). The editor depends on the engine, never the other way round, and that holds in the code.
* **Data flow of a frame:** window messages, then the ImGui frame (which draws the panels and applies the tools to the `TerrainMap`), then `draw_editor` records the scene (terrain LOD compute, forest culling, grass generation, shadow cascades when they are stale, G-buffer, water surface, clouds, lighting, water, output) and the overlay on one command list per swap-chain slot, and presents. Edits go to the GPU between frames through `map_sync` (`submit`), on their own command list that is not waited for.
* **Ownership of GPU resources:** the renderer owns the targets (rebuilt at resize after `idle()`), each frame slot owns its allocator, constants and upload buffers, and a fence value per slot says when they are free again. Staging buffers of an update live in the slot that recorded it until its fence passes.
* **Threads:** rayon for the generator, the terrain errors and vertices and the scenery; one worker for the water after an edit (`map_sync`), joined from the frame loop.

## Findings

Ranked by impact, then by effort.

| # | Finding | Impact | Effort | State |
|---|---|---|---|---|
| 1 | The drainage of the generator is a sequential priority flood that runs 44 times per generation; it is 44 % of a 16 km generation (2.2 s of 5.1 s). Its output (the order of the samples) defines the maps, so a parallel version changes them. | medium (5 s at 16 km, nothing at 5 km) | high | recommended, needs a decision |
| 2 | `Renderer::draw` (runtime, capture) and `draw_editor` repeat the recording of the output, the capture read-back and the present (about 100 lines each). A change in one must be made in the other. | medium (drift) | medium | recommended |
| 3 | Rust and HLSL share constants by comment (`ROOT_CELLS`, `UPDATE_THREADS`, `REDUCE_THREADS`, `ROOT_THREADS`, the cascade count, the terrain grid): "has the same value" in `heightfield.rs`. A mismatch is a silent GPU bug. | medium | medium | recommended: have `build.rs` write one header from the Rust constants, and pass it to the compiler |
| 4 | Every edit creates a new committed upload buffer in `update_region` (0.3 to 0.44 ms of CPU per edit frame), and similar buffers in the scenery updates. | low (hidden by the GPU) | low | recommended: a pool per upload slot, freed by the existing fence |
| 5 | Long functions: `pipeline::new` (261 lines), `hydrology::trace` (206), `renderer::new` (201), `editor::app::run` (183), `persist::visit` (161), `scene_view::draw_editor` (158). Each reads top to bottom, but they mix several steps. | low | medium | recommended: split `app::run` (frame, then update) and `renderer::new` (device, targets, pipelines) first |
| 6 | Diagnostic variables are read in several places: `RG_SETTINGS` and `APPDATA` (persist), `RG_MEASURE` (renderer and generator), the scenario variables (measure). | low | low | **done** for the per-frame lookup of `RG_MEASURE` (it allocated); a single `Diagnostics` struct read at start is the next step |
| 7 | The water of an edit is built by a worker that is joined with `expect`: if it panics, the editor ends. | low | low | recommended: report the error in the status line and keep the old water |
| 8 | Water costs when no water is in view: the clear of the 16-byte target, the copy of the scene and the full-screen pass (estimated 0.1 to 0.25 ms). | low | medium | recommended |
| 9 | `unsafe`: 189 occurrences, all of them Direct3D 12 and Win32 calls. The helpers in `gpu.rs` (`transition`, `uav_barrier`, `buffer`) keep most of the raw calls out of the passes. Undefined behaviour was found once in the shaders instead: a speculative load past a root descriptor (fixed earlier in `terrain_lod.hlsl`). | low | high to remove | accept; the debug layer is silent in all measured scenarios |
| 10 | Documentation: the README matches the code for the parts that were checked (Play, view distance, Vista, tools, files, settings); `docs/` did not exist and now holds this review and the measurements. | low | low | **done** |

## Robustness and untrusted input

* **`.rgterrain` files** (`editor/map_file.rs`): the magic, the version, the size of the grid, the flags, the length of the file against what the header announces, a checksum, and the finiteness of every float are checked before the arrays are read, and a damaged file gives an error message and leaves the open map alone. No path found where a file makes the loader allocate more than its own length.
* **`settings.ini`** (`editor/persist.rs`): every value is clamped to its range or falls back to its default, as the [developer guide](DEVELOPER.md#settings-file) says (this part was read, not attacked with damaged files).
* **Panics:** 17 `unwrap` and 8 `expect` outside the measurement. Those on D3D12 results (`gpu.rs:148`, `pipeline.rs:80, 102`, `capture.rs:46`, `display.rs:57`) are creation calls that return a value whenever they report success. The `targets.as_ref().unwrap()` calls follow the construction of the targets. The one that depends on a thread is finding 7.
* **Resource lifetime:** the frame slots wait on their fence before reuse; `idle()` precedes anything that replaces a target. The video memory is flat across brush strokes (528 MB after the wide view, 525 MB after the strokes), the Direct3D 12 debug layer prints nothing, and the working set peaks at 141, 149 and 318 MB for 2, 5 and 16 km.

## Allocations

58 allocations (2 KB) per frame when nothing changes, 80 to 90 during a stroke. Not worth work.

## Dependencies

`glam`, `dear-imgui-rs`, `rayon`, `windows` (a list of features), `png` without its default features. Small, all current, and `--locked` builds are reproducible. No dependency was added by this work; the allocation counter is a feature of the crate itself (`alloc-stats`).

## Technical debt

* The generator and the terrain upload still carry their sizes as `u32` and `usize` mixed in several places (`cells`, `samples`, offsets); harmless at 1024 cells and a reason to look before going to 2048.
* `src/terrain/generator/erosion.rs` (921 lines), `renderer.rs`, `pipeline.rs`, `hydrology.rs` and `terrain.rs` are the largest files; `erosion.rs` holds the stream power erosion, the rain, the talus, the lakes and the multigrid, and would read better as three files.
* The measurement harness (`editor/measure.rs`) is the only part that reads many environment variables; the [developer guide](DEVELOPER.md#measuring) lists them.
