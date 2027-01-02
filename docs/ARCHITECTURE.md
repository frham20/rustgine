# Architecture

One executable, two modes: the **editor** (default) and the **runtime** (`--runtime`, a fly-through of the default map). Both draw with the same `Renderer`. x64 Windows, Direct3D 12, one direct queue, no engine framework.

Dependencies (`Cargo.toml`): `windows`, `glam`, `rayon`, `gpui-kit` (the interface of the editor, pinned; it needs Rust 1.100 and `fxc.exe`), `raw-window-handle` and `serde_json` (its window and its saved layouts), `png` (the icon atlas and the pictures of the models), `toml_edit` (the text files of the content, written with their comments kept), `blake3` (the names of the entries of the cache; it compiles assembly with the Build Tools too), `intel_tex_2` (the block compression of the [textures](TEXTURES.md); ISPC kernels that come built), `openusd`, `openusd-schemas` and `zune-jpeg` (the import of [models](MODELS.md)), `meshopt` (their missing levels of detail; it compiles C++, so the build needs the compiler of the Visual Studio Build Tools). The heap of the process is counted by the [profiler](PROFILER.md).

## Source layout

| Path | Holds |
|---|---|
| `src/main.rs`, `src/cli.rs` | Startup and command line |
| `src/window.rs`, `src/window_input.rs` | The Win32 window of the runtime and of the captures, its messages, mouse capture |
| `src/interface.rs`, `src/interface/` | What the engine draws over the views of the editor, and the mouse and keys that go to them |
| `src/runtime.rs` | The fly-through loop |
| `src/editor/` | Editor state, loop (`app.rs`), panels (`ui/`), tools (`tools/`), settings (`persist.rs`), files of maps (`map_file.rs`, `map_text.rs`, `heights.rs`), measurement (`measure.rs`) |
| `src/editor/shell.rs`, `src/editor/shell/` | The windows of the editor, drawn by GPUI: see [below](#the-interface-of-the-editor) |
| `src/renderer.rs`, `src/renderer/` | `Renderer`: device and what every map shares (`shared.rs`), a map on the GPU (`world.rs`), a window to draw in (`presenter.rs`), frame recording (`passes.rs`, `scene_view.rs`), targets, descriptor slots (`layout.rs`), map updates (`map_sync.rs`), upscaling (`upscaler.rs`, and `fsr.rs` for AMD's DLL), order-independent transparency (`transparency.rs`), scenery, interface drawing, previews of a tree, of a model and of a texture (`preview.rs`, `preview/`) |
| `src/pipeline.rs` | Main root signature and the graphics pipelines |
| `src/gpu.rs` | Small D3D12 helpers: resources, barriers, uploads, descriptors, `Timeline`, formats |
| `src/display.rs` | Adapter choice, HDR/SDR detection and levels |
| `src/capture.rs` | Read-back of pictures |
| `src/profiler.rs`, `src/profiler/` | The [profiler](PROFILER.md): the zones of the CPU, the history of the frames, the counting heap, the list of the GPU's resources, capture files (no Direct3D). `renderer/timing.rs` records the zones of the GPU, and `editor/shell/profiler.rs` is its window |
| `src/scene.rs` | `Frame` constants, `Animation` (the clocks of the wind), the settings structs of the effects |
| `src/camera.rs`, `src/fps.rs` | Fly camera, frame pacing |
| `src/upscale.rs` | The choices of the upscaling, its sizes and the jitter of its camera (no Direct3D) |
| `src/vehicle.rs`, `src/vehicle/` | The Jeep of Play: its physics, its camera, the bones of its model and its placeholder ([VEHICLE](VEHICLE.md)) (no Direct3D) |
| `src/airplane.rs`, `src/airplane/` | The biplane of Play: its flight, its camera, its placeholder ([AIRPLANE](AIRPLANE.md)) (no Direct3D) |
| `src/helicopter.rs`, `src/helicopter/` | The Huey of Play: its flight, its cameras, its placeholder ([HELICOPTER](HELICOPTER.md)) (no Direct3D) |
| `src/collision.rs` | What is solid beside the ground: the trunks, crowns and rocks of the forest and the shapes of a vehicle's body, and where they meet ([VEHICLE](VEHICLE.md#solid-things)) (no Direct3D) |
| `src/linear.rs` | Solves the small linear systems of the trims (no Direct3D) |
| `src/logic.rs`, `src/logic/` | The game logic that runs the entities while Play does ([LOGIC](LOGIC.md)) |
| `src/clouds.rs` | Cloud layers, presets, drift |
| `src/dof.rs` | The settings of the depth of field (no Direct3D; `renderer/dof.rs` draws it) |
| `src/atmosphere.rs` | The atmosphere of a map (time, Sun, air, lens, clouds, god rays) as data, and its words in old `.rgterrain` files (no Direct3D) |
| `src/ecs.rs`, `src/ecs/` | The entities of a scene as data: identity, names, hierarchy, transform, camera, light, model, logic and effect components ([ENTITIES](ENTITIES.md)) (no Direct3D) |
| `src/grass.rs`, `src/grass/compute.rs` | Grass |
| `src/terrain.rs`, `src/terrain/` | The map and all that derives from it; the generator; the quadtree that draws it |
| `src/splines.rs`, `src/splines/` | What roads and rivers share: the network of points and paths, curves through them, the tiles that a change reaches |
| `src/rivers.rs`, `src/rivers/` | The rivers: the network, its shape in space, the channels dug along it, the rivers that the generator and older maps give ([RIVERS](RIVERS.md)) |
| `src/roads.rs`, `src/roads/` | The roads: the network, its shape in space, the ground dug and filled under it, their triangles (drawn by `renderer/roads.rs`), the section of the map file ([ROADS](ROADS.md)) |
| `src/biomes.rs`, `src/biomes/` | Biomes (the models of the forest and the look of grass, which the layers of the ground of a map have) as data, the `.biome.toml` file and the test patch of the biome editor ([BIOMES](BIOMES.md)) |
| `src/trees.rs`, `src/trees/` | The procedural trees of the tree editor, conifers and broadleaves: parameters, mesh and levels of detail, textures, `.usdz` and `.tree.toml` files, camera and light of the preview ([TREES](TREES.md)). The map does not draw it: an export is imported as a model |
| `src/models.rs`, `src/models/` | Models: the data, the `.model.toml` and `.rgmodel` files, the USD import, the levels of detail that are chosen or made, the atlases of the billboards, the voxels ([MODELS](MODELS.md)) (no Direct3D) |
| `src/materials.rs`, `src/materials/` | The PBR materials of the library and the `.material.toml` file ([MATERIALS](MATERIALS.md)) (no Direct3D) |
| `src/vfx.rs`, `src/vfx/` | The particle effects of the library, the `.vfx.toml` file, the births of an emitter ([VFX](VFX.md)) (no Direct3D) |
| `src/renderer/particles.rs`, `renderer/particles/` | The particles on the GPU: their buffer, their compute, sort and draw pipelines, their textures ([VFX](VFX.md)) |
| `src/textures.rs`, `src/textures/` | The textures of the library, their mip levels and compression, the `.texture.toml` file ([TEXTURES](TEXTURES.md)) (no Direct3D) |
| `src/mcp.rs`, `src/mcp/` | The server of the Model Context Protocol, which hands its calls to the editor (`editor/mcp.rs`) ([MCP](MCP.md)) (no Direct3D) |
| `src/content.rs`, `src/text_file.rs` | The [content folder](CONTENT.md) and its TOML files (no Direct3D) |
| `src/cache.rs` | The [cache](CONTENT.md#the-cache-cachers) of what is made from the content for the GPU (no Direct3D) |
| `shaders/` | HLSL, compiled by `build.rs` with DXC and embedded |
| `assets/` | Pictures of the roads (DDS, see [assets/terrain/README.md](../assets/terrain/README.md)), icon atlas of the editor, icon of the program (`app/`, embedded by `build.rs`: resource 1, which every window wears) |
| `tools/` | The Python scripts that bake the cloud noise into `src/renderer/cloud_noise_data.rs` and the icon of the program into `assets/app/rustgine.ico`; `fetch_fsr.ps1`, which downloads AMD's upscaling DLLs |

**Dependency rule:** the editor depends on the engine, never the reverse. `src/terrain/map.rs`, `generator/`, `trees.rs`, `vista.rs`, `water.rs`, `surroundings.rs`, `floor.rs`, everything in `src/trees/`, `src/splines/`, `src/rivers/`, `src/roads/` and everything in `src/biomes/`, `src/ecs/`, `src/models/`, `src/materials/`, `src/textures/`, `src/vfx/`, `src/vehicle/`, `src/airplane/`, `src/helicopter/`, `src/linear.rs`, `src/collision.rs`, `src/atmosphere.rs`, `src/content.rs`, `src/text_file.rs` and `src/cache.rs` use no Direct3D. Nor does `src/logic/`, which only asks `renderer::Models` about the models that it moves.

## Startup (`main.rs`)

1. `Options::parse`.
2. The window: `editor::run` shows the splash screen (below), then opens the window with GPUI (1600×1000 interface units) and starts the thread of the engine; the runtime (1280×720) and the captures (1920×1200, hidden) use `OwnedWindow::create`.
3. `Renderer::new`: device (`display::choose_device`, `--warp` for software), swap chain with `BUFFER_COUNT` = 2, descriptor heaps, frame slots, `Pipelines::new`, textures, `RenderScene::new` (terrain of the default map, scenery, grass), shadow map, overlay; uploads are submitted and waited for.
4. `app::run` or `runtime::run`.

**Splash screen** (`editor/shell/splash.rs`, editor only, not in a measurement run): a layered window on a thread of its own, drawn with GDI, with the icon of the program and "Rustgine Editor". The main window is cloaked (`DWMWA_CLOAK`), so that it draws without being seen. Once the engine has drawn its view for a quarter of a second and the scene has stopped changing, or after 15 s, it calls `Link::set_ready`; the interface then uncloaks the window and the splash screen fades out over 2 s above it, letting the mouse through. An error of the start closes it at once.

## Frame loops

**Runtime** (`runtime.rs`): pump messages and keys → `renderer.refresh` (size, HDR) → camera from `window.input.sample`, kept above `Floor` → `Animation` → `Renderer::draw` (records scene and output, presents) → `pace_frame` at 300 FPS.

**Editor** (`editor/app.rs`), each frame in this order, for the main window and, while it is open, for the Asset Library (a `Screen` each; the loop only sleeps when neither is visible):

1. Commands of the interface (`Screen::receive`); a request to close the main window goes through `file_menu::may_discard` and `library::may_discard`.
2. `renderer.refresh` and `refresh_library`; advance `shell.animation`.
   After the panels (3), a changed `map.atmosphere` goes to the renderer.
3. `ui::panels` (menus, toolbar, panels, dialogs as forms, published), 30 times a second or after an event; then `ui::views`, every frame: the view, its tools and the keys, then `sculpt::update` (tools edit `EditorState.map`). `library::panels` and `library::views` do the same for the library.
4. `camera.keep_above` (after the edits of this frame).
5. `Renderer::draw_editor`: records the scene at the size of the viewport into the view texture, and the test patch or the preview that the library shows, then the picture of each sketch on the back buffer of its window, presents. Returns whether the next frame of the same view may differ: the ground has just changed, a far shadow cascade waited, or a model is being loaded.
6. `file_menu::perform` (dialogs hold this thread; the interface goes on behind them), then the calls of the [MCP server](MCP.md) (`Mcp::serve`); after `settle_map`, `Mcp::watch` answers a screenshot that waits.
7. Changes of the map (`Follow::edits`) and of the test patch go to the GPU (below), then `settle_map`.
8. `persist.save` (debounced), `pace_frame` at the "Max FPS" setting.

In Play mode the panels are still built and published, without the dialogs, which wait for its end; of the views of the main window only `play::frame` runs.

## From an edit to the screen

The editor owns the truth, `EditorState.map`. The renderer keeps its own copy, `Terrain::map()`. It changes through a `Stage`: `renderer.map()`, or `renderer.patch()` for the test patch of the biome editor.

| The editor sets | The loop calls | Effect |
|---|---|---|
| `state.mark_region(rect)` → `MapChange::Region` | `update_map_region` | Partial upload of the heights, and their normals on the GPU (`terrain/update.rs`), submitted without waiting. Falls back to `load_map` if size, spacing, water level or hydrology differ |
| `state.mark_replaced()` → `MapChange::Replaced` | `load_map` | Waits for the GPU, rebuilds terrain, scenery and landforms; water follows from a worker |
| `state.map.vista` changed, stable 250 ms | `update_vista` | Ground and water beyond the edge, landform maps |
| `state.mark_trees(area)` → `tree_change` | `update_trees` | Forest tiles under the area |

After `PAUSE` (250 ms) without edits, `settle_map` updates what derives from the relief: scenery (forest, meshes of water and ranges) and landform maps. `Landforms::update` computes each texel of an area once, however many of the changed areas reach it. A change of the roads counts as an edit of what they cover (`update_roads`).

For maps with hydrology, a worker thread (`WaterJob`) first works out the water, then what follows it on the CPU: the areas where it differs, the patches of the rivers and lakes, the sea, and the landform texels. The frame thread then only uploads them and sows the forest again. The worker reads a copy of the renderer's map that shares its heights (`TerrainMap::heights` is an `Arc`, copied by the first write while it is shared). If the paint, the ground or the vista rebuilt the landforms meanwhile (`RenderScene::rebuilds`), the frame thread computes its landform texels and sea again. Edits made meanwhile wait for the next settle.

## Threads

| Thread | Work |
|---|---|
| `mcp server`, `mcp request` | Listen for clients of the [MCP server](MCP.md) and read their requests; a call waits there for the thread of the engine to answer it |
| Main | In the editor: messages and GPUI. In the runtime: everything |
| Engine (editor) | The panels as forms, the views, recording, submission, file dialogs |
| rayon pool | Generator, brushes above 16 K samples, the heights that are uploaded, sowing |
| Generation worker (`ui/generator_panel.rs`) | `generate(params, progress)`; `Progress` carries the fraction and cancellation |
| Model loading (`renderer/models/loading.rs`) | Models, materials and textures, one after the other |
| Water worker (`renderer/map_sync.rs`) | `Water::new` on a snapshot of the map, with the relief as it is without roads and the shape of the rivers, then the meshes and landform texels that follow the water |

## GPU ownership and synchronisation

* One queue, one `Timeline` (one fence with increasing values).
* **Shared** (`shared.rs`): the device, the queue, the command list, the frame slots, the pipelines and the settings of the picture. **World** (`world.rs`): a map with its descriptor heaps, terrain, scenery, grass, shadows and targets. There is one for the scene, and a second one for the test patch while the library shows a biome. **Presenter** (`presenter.rs`): the swap chain of a window. A frame records every world that shows in one command list, then presents each window.
* **Frame slot** (`FrameSlot`, one per back buffer): command allocator, overlay meshes, and for each world a `Frame` constant buffer (`WorldSlot`) and the patches of the ground (`terrain/surface.rs`). `draw`/`draw_editor` wait for the slot's fence before reusing any of it.
* **Edits between frames** (`Stage::submit`): two upload slots with their own allocator and staging list, so that an update does not wait for the previous one. `Terrain::upload_slot` picks the kept upload buffer.
* **Replaced resources** are pushed to a `staging` vector that lives until its commands have run. Never drop a resource that a frame in flight may read.
* **Rebuilds** (`record_now`, resize, shadow size, cloud resolution, view size, tree preview size or tree mesh) call `idle()` first.
* Resting states: textures in `SAMPLE_STATE` (pixel shader resource), depth in `DEPTH_WRITE`, back buffers in `PRESENT`. A pass that changes a state puts it back.
* Debug builds enable the debug layer; `check_debug` prints its messages after each frame and fails on errors.

## The interface of the editor

[GPUI](https://crates.io/crates/gpui) with GPUI Kit draws the menus, the panels and the dialogs; the engine draws what is in the views, with the marks of the tools.

- **Windows:** the main one and the Asset Library, each a GPUI window (`shell/editor.rs`, `Role`) with a `Link` of its own. The main window opens the library when `Published::library_requests` changes and hands it to the engine (`Command::OpenLibrary`).
- **Layers:** each window has two DirectComposition targets. GPUI draws on the topmost one, transparent where a view is, and the engine presents on the other (`Surface::UnderInterface`, `renderer/layer.rs`), so the scene keeps its HDR output. The engine's swap chains allow tearing where Windows supports it, as that of the runtime does, so that the frame rate is not held at the refresh rate of the screen. The published `gpui_renderer_d3d11` takes the lower target: `vendor/` holds a copy with that one word changed.
- **Threads:** GPUI runs on the main thread, and the loop of the editor on its own (`app.rs`). They share a `Link` for each window (`shell/link.rs`): commands in order one way (events of the controls, messages for the view, layouts, close), the published forms the other way, which the interface looks at every 15 ms.
- **Forms** (`ui/form.rs`): a panel is a function on the thread of the engine that names its controls one after the other, each with its value; a control answers at once with what the user did to it since the last time. The panels are built 30 times a second, and at once after an event; the result is data, published if it changed. `shell/form_view.rs` turns any form into GPUI elements: a new control of a panel needs nothing there.
- **Late answers:** a value that the user sets shows at once and holds until `Published::seen` says that the forms answer to its event.
- **Views** (`shell/view.rs`): a transparent element that reports its place in pixels and takes the mouse, so that a menu or a dialog over it keeps its clicks. The keys and the mouse look come from a subclass of the window (`shell/window.rs`): every key goes to the engine, except while a text field, a menu or a dialog has the focus.
- **Sketch** (`interface/sketch.rs`): the lines, shapes, icons and text (letters from GDI, `interface/glyphs.rs`) that the engine lays over a view, as triangles for `renderer/overlay.rs`.
- **Patches:** the squares of the HDR calibration are brighter than the interface can draw: the form leaves holes, whose places come back to the engine.
- **Closing:** the interface asks, the engine puts the question about unsaved changes, saves the settings and ends; then the window goes.
- `--capture` runs the same loop in a hidden window without GPUI: the picture is the view alone.
