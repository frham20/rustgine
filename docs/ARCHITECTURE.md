# Architecture

One executable, two modes: the **editor** (default) and the **runtime** (`--runtime`, a fly-through of the default map). Both draw with the same `Renderer`. x64 Windows, Direct3D 12, one direct queue, no engine framework.

Dependencies (`Cargo.toml`): `windows`, `glam`, `rayon`, `dear-imgui-rs`, `png` (the icon atlas and the pictures of the models), `openusd`, `openusd-schemas` and `zune-jpeg` (the import of [models](MODELS.md)), `meshopt` (their missing levels of detail; it compiles C++, so the build needs the compiler of the Visual Studio Build Tools). Feature `alloc-stats` counts allocations.

## Source layout

| Path | Holds |
|---|---|
| `src/main.rs`, `src/cli.rs` | Startup and command line |
| `src/window.rs`, `src/window_input.rs` | The Win32 window, its messages, mouse capture |
| `src/interface.rs` | Dear ImGui context and the input that it receives (editor only) |
| `src/runtime.rs` | The fly-through loop |
| `src/editor/` | Editor state, loop (`app.rs`), panels (`ui/`), tools (`tools/`), settings (`persist.rs`), files (`map_file.rs`), measurement (`measure.rs`) |
| `src/editor/gpui_prototype.rs`, `src/editor/gpui_prototype/` | The prototype of the interface with GPUI, see below |
| `src/renderer.rs`, `src/renderer/` | `Renderer`: device, frame recording (`passes.rs`, `scene_view.rs`), targets, descriptor slots (`layout.rs`), map updates (`map_sync.rs`), scenery, interface drawing, previews of a tree and of a model (`preview.rs`, `preview/`) |
| `src/pipeline.rs` | Main root signature and the graphics pipelines |
| `src/gpu.rs` | Small D3D12 helpers: resources, barriers, uploads, descriptors, `Timeline`, formats |
| `src/display.rs` | Adapter choice, HDR/SDR detection and levels |
| `src/capture.rs` | GPU timestamps and read-back of pictures |
| `src/scene.rs` | `Frame` constants, `Animation` (time, Sun), the settings structs of the effects |
| `src/camera.rs`, `src/player.rs`, `src/fps.rs` | Fly camera, walking body, frame pacing |
| `src/clouds.rs` | Cloud layers, presets, drift |
| `src/atmosphere.rs` | The atmosphere of a map (time, Sun, air, lens, clouds, god rays) as data, and its words in `.rgterrain` (no Direct3D) |
| `src/ecs.rs`, `src/ecs/` | The entities of a scene as data: identity, names, hierarchy, transform, camera, light and model components ([ENTITIES](ENTITIES.md)) (no Direct3D) |
| `src/grass.rs`, `src/grass/compute.rs` | Grass |
| `src/terrain.rs`, `src/terrain/` | The map and all that derives from it; the generator; the GPU level of detail |
| `src/biomes.rs`, `src/biomes/` | The biome of a map: its trees and the look of its grass, as data, the `.rgbiome` file and the test patch of the biome editor ([BIOMES](BIOMES.md)) |
| `src/trees.rs`, `src/trees/` | The procedural conifer: parameters, mesh and levels of detail, meshes of the map's forest, textures, billboard, `.usdz` and `.rgtree` files, camera and light of the preview ([TREES](TREES.md)) |
| `src/models.rs`, `src/models/` | Models: the data, the `.rgmodel` file, the USD import ([MODELS](MODELS.md)) (no Direct3D) |
| `shaders/` | HLSL, compiled by `build.rs` with DXC and embedded |
| `assets/` | Terrain tiles (DDS, see [assets/terrain/README.md](../assets/terrain/README.md)), cloud noise, icon atlas |
| `tools/` | Python scripts that bake the cloud noise and the rock detail slopes |

**Dependency rule:** the editor depends on the engine, never the reverse. `src/terrain/map.rs`, `generator/`, `trees.rs`, `vista.rs`, `water.rs`, `surroundings.rs`, `floor.rs`, everything in `src/trees/` and everything in `src/biomes/`, `src/ecs/`, `src/models/` and `src/atmosphere.rs` use no Direct3D.

## Startup (`main.rs`)

1. `Options::parse`.
2. `OwnedWindow::create` (hidden; 1920×1200 client for the editor, 1280×720 for the runtime).
3. `Interface::new` then `Renderer::new`: device (`display::choose_device`, `--warp` for software), swap chain with `BUFFER_COUNT` = 2, descriptor heaps, frame slots, `Pipelines::new`, textures, `RenderScene::new` (terrain of the default map, scenery, grass), shadow map, ImGui overlay; uploads are submitted and waited for.
4. `editor::run` or `runtime::run`.

## Frame loops

**Runtime** (`runtime.rs`): pump messages and keys → `renderer.refresh` (size, HDR) → camera from `window.input.sample`, kept above `Floor` → `Animation` → `Renderer::draw` (records scene and output, presents) → `pace_frame` at 300 FPS.

**Editor** (`editor/app.rs`), each frame in this order:

1. Messages; close request goes through `file_menu::may_discard`.
2. `renderer.refresh`; advance `shell.animation`.
   After the interface frame (3), a changed `map.atmosphere` goes to the renderer and the clock, and the clock goes back into the map.
3. `interface.frame` → `ui::draw`: menu, toolbar, docked panels, viewport, then `sculpt::update` (tools edit `EditorState.map`).
4. `camera.keep_above` (after the edits of this frame).
5. `Renderer::draw_editor`: records the scene at the size of the viewport into the view texture, then the interface on the back buffer, presents. Returns whether the terrain mesh is still refining.
6. `file_menu::perform` (dialogs run their own message loop, so never inside the ImGui frame).
7. Map changes go to the GPU (below), then `renderer.settle_map`.
8. `persist.save` (debounced), `pace_frame` at the "Max FPS" setting.

`ui::draw` returns early in Play mode: only `play::frame` runs.

## From an edit to the screen

The editor owns the truth, `EditorState.map`. The renderer keeps its own copy, `Terrain::map()`, without `flow` and `sediment`.

| The editor sets | The loop calls | Effect |
|---|---|---|
| `state.mark_region(rect)` → `MapChange::Region` | `update_map_region` | Partial upload of samples and node errors (`terrain/update.rs`), submitted without waiting. Falls back to `load_map` if size, spacing, water level or hydrology differ |
| `state.mark_replaced()` → `MapChange::Replaced` | `load_map` | Waits for the GPU, rebuilds terrain, scenery and landforms; water follows from a worker |
| `state.map.vista` changed, stable 250 ms | `update_vista` | Ground and water beyond the edge, landform maps |
| `state.mark_trees(area)` → `tree_change` | `update_trees` | Forest tiles under the area |

After `PAUSE` (250 ms) without edits, `settle_map` updates what derives from the relief: scenery (forest, meshes of water and ranges) and landform maps. For maps with hydrology, `Water::new` runs first on a worker thread (`WaterJob`) and is applied when it finishes.

## Threads

| Thread | Work |
|---|---|
| Main | Messages, interface, recording, submission |
| rayon pool | Generator, brushes above 16 K samples, vertices and node errors, sowing |
| Generation worker (`ui/generator_panel.rs`) | `generate(params, progress)`; `Progress` carries the fraction and cancellation |
| Water worker (`renderer/map_sync.rs`) | `Water::new` on a snapshot of the map |

## GPU ownership and synchronisation

* One queue, one `Timeline` (one fence with increasing values).
* **Frame slot** (`FrameSlot`, one per back buffer): command allocator, `Frame` constant buffer, LOD feedback, ImGui mesh. `draw`/`draw_editor` wait for the slot's fence before reusing any of it.
* **Edits between frames** (`Renderer::submit`): two upload slots with their own allocator and staging list, so that an update does not wait for the previous one. `Terrain::upload_slot` picks the kept upload buffer.
* **Replaced resources** are pushed to a `staging` vector that lives until its commands have run. Never drop a resource that a frame in flight may read.
* **Rebuilds** (`record_now`, resize, shadow size, cloud resolution, view size, tree preview size or tree mesh) call `idle()` first.
* Resting states: textures in `SAMPLE_STATE` (pixel shader resource), depth in `DEPTH_WRITE`, back buffers in `PRESENT`. A pass that changes a state puts it back.
* Debug builds enable the debug layer; `check_debug` prints its messages after each frame and fails on errors.

## The GPUI prototype (`--gpui`)

A throwaway trial of an interface drawn by GPUI in place of Dear ImGui. `cargo run --release --locked -- --gpui` opens it; it saves nothing, and the editor is not affected.

- **Layers:** the window has two DirectComposition targets. GPUI draws the interface on the topmost one, transparent where the view is, and the engine presents on the other (`Surface::UnderInterface`, `src/renderer/layer.rs`), so the scene keeps its HDR output. The published `gpui_renderer_d3d11` takes the lower target: `vendor/` holds a copy with that one word changed.
- **Threads:** GPUI runs on the main thread and the engine on its own (`engine.rs`). They share a `Link`: commands in order one way, a snapshot of the state the other way, which the panels read ten times a second.
- **Input:** GPUI decides which clicks reach the view, so that a menu covers it. The keys and the mouse look come from a subclass of the window (`window.rs`).
- It needs a newer Rust than the rest (1.100.0 works, 1.97.0 does not) and `fxc.exe` from the Windows SDK.
