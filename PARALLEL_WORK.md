# Working on the terrain editor in parallel

## Setup for each work stream

- Use one git worktree and one branch per work stream, started from the integration branch: `git worktree add ../rustgine-<stream> -b editor/<stream>`.
- Give each worktree its own build directory: `$env:CARGO_TARGET_DIR = "<worktree>\target"`.
- A worktree has no `.tooling` directory. Point `CARGO_HOME` and `RUSTUP_HOME` at the one in the main checkout, and put its `cargo\bin` on `PATH`.
- The machine has one GPU. Only one check that opens a window or captures a frame runs at a time.
- Before merging: `cargo fmt --all -- --check`, `cargo clippy --all-targets --locked -- -D warnings`, `cargo build --release --locked`.
- Write no general tests. Add a test only when it is directly tied to a problem that the work has to solve.

## Who owns which files

| Stream | Files |
| --- | --- |
| A. Variable map size and LOD | `src/terrain.rs`, `src/terrain/heightfield.rs`, `src/terrain/surroundings.rs`, `src/terrain/landforms.rs`, `src/renderer/scene.rs`, `shaders/terrain_*`, and `load_map` in `src/renderer/map_sync.rs` |
| B. Editor shell and 3D view | `src/editor/app.rs`, `src/editor/ui.rs`, `src/renderer/editor_view.rs`, `src/renderer/imgui.rs`, `shaders/imgui.hlsl`, `src/window_input.rs`, `src/settings.rs`, `src/camera.rs` |
| C. Sculpting tools | `src/terrain/brush.rs`, `history.rs`, `pick.rs`, `src/editor/sculpt.rs` |
| D. Incremental update, after A and C | `src/terrain/update.rs`, `src/renderer/map_sync.rs`, `src/renderer/scenery/` |
| E1, E2, E3. Generator | `src/terrain/generator/base.rs`, `erosion.rs`, `hydrology.rs` |
| F. Generation panel | `src/editor/generator_panel.rs` |
| G. Files | `src/terrain/file.rs`, `src/editor/file_menu.rs` |

`src/terrain/map.rs`, `src/terrain/generator/mod.rs`, `src/editor/mod.rs`, `src/renderer.rs`, `src/main.rs` and `Cargo.toml` are shared. Keep changes there to a few lines and say so in the handoff, because another stream may be editing them. A change to a signature below has to be agreed with the streams that use it.

## Contracts

- `TerrainMap` is the only source of relief. Its `cells` value is a multiple of `CELL_BLOCK` (64), and `grid_for` turns a size in kilometres and a spacing into a valid grid.
- Every write returns a `DirtyRect` of height samples. A map whose `cells` or `step_m` changed is shown with `Renderer::load_map`; otherwise `Renderer::update_map_region` refreshes the rectangle.
- Edit order for a brush: `brush::footprint`, then `History::touch`, then `brush::apply`, and `History::commit` at the end of the stroke.
- The view panel writes `EditorState::view` each frame; `sculpt::update` reads it afterwards.
- Anything that edits or replaces the map calls `mark_region` or `mark_replaced`, and the frame loop refreshes the renderer.
- `generate` runs on a worker thread, reports through `Progress`, and returns `None` when cancelled.
- Code that works on the map on the CPU does not use Direct3D.

Skeleton modules carry `#![allow(dead_code)]` while nothing calls them. Remove it when you connect yours.

## Checking the editor without a visible window

`rustgine --capture target\editor.ppm` renders a few editor frames in a hidden window, saves the last one and exits. Add `--runtime` to capture the demo instead.
