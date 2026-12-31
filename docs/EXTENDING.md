# Adding things

## A setting of an existing effect

1. Field with its `Default` and range constants in its struct (`scene.rs`, `clouds.rs`, `grass.rs`…).
2. If a shader reads it: fill it in `Frame` (`set_look`, `set_water`, `set_clouds`…) and declare it in `lighting.hlsli` at the same offset. Prefer a free component (`water_optics.w`, `look_clouds.x`, `z`, `w`) to a new row.
3. Control in `editor/ui/settings_panel.rs` with the helpers of `ui/panels.rs`, a unique `##id` and a tooltip.
4. **One line in `visit`** (`editor/persist.rs`); it gives loading, saving, default and reset. A setting of the sky (look, clouds, god rays) belongs to the map instead: a line in `Atmosphere::visit` (`atmosphere.rs`), the control in `ui/atmosphere_group.rs`, and one more word in `atmosphere::binary::FIELDS` (the file section has a fixed length: add a flag or bump the version for old files that are not to read it).
5. If a comparison build needs it from the command line: read it in `Measure::prepare`.
6. Update [FEATURES.md](FEATURES.md).

## An effect or a pass

Everything above, plus an **Enabled** box whose off state costs nothing:

1. Flag in `Effects` (`scene.rs`) or in the effect's settings; getter on `Renderer` if the panel needs one.
2. In `record_scene`, do not record the pass when off; if a shader also depends on it, zero its sample count in `Frame` (as clouds and god rays do).
3. `RG_OFF` name in `Measure::prepare`.

For a new pass:

1. **Shader:** entry in `build.rs` (`entries`, and check the file that its name selects); `shader!("entry")` in `pipeline.rs`.
2. **Pipeline:** a field in `Pipelines`, built in `Pipelines::new` (copy `clouds` or `bloom_down` for a full-screen pass with `output_vs`).
3. **Target:** resource and views in `renderer/targets.rs`, slots in `renderer/layout.rs` (RTV and SRV chains; `OVERLAY_SRV` must stay last). The heap sizes in `World::new` (`renderer/world.rs`) follow from the last constants.
4. **New register:** range and table in `signature` (`pipeline.rs`), a root index constant, update the `debug_assert`s, bind it in `passes.rs`.
5. **Record it** in `passes.rs` at the right place in the frame, with its barriers; leave every resource in its resting state. Resize is covered if the target is in `Targets`.
6. **Timing:** `let _zone = gpu.timing.zone(list, "name");` shows it in the [profiler](PROFILER.md). A new `Section` in `renderer/timing.rs` changes the `[f64; 10]` of `section_milliseconds`, `Renderer::last_gpu_ms` and the names in `measure.rs`; otherwise the pass counts in the section around it. Call `drew()` beside each draw or dispatch.
7. Update [RENDERING.md](RENDERING.md).

A pass that happens in the output goes in `World::record_output`, which `draw` and `draw_editor` share.

## Something drawn in the world

Add its draws to `RenderScene::draw_surfaces` (G-buffer and wireframe) and, if it casts shadows, `draw_shadow`; build pipelines with `SurfacePipelines::new` so that all three modes work. Write `materialSample(...)`. Call `ShadowCache::redraw` when its casters change. Data that follows the map is rebuilt in `RenderScene::load_map`, updated in `map_sync.rs` (`update_scenery`), with replaced buffers moved to `staging`.

## An editing tool

* A sculpting operation: variant in `BrushTool` (`tools/brush.rs`), its case in `apply`, `strength_unit`, an entry in `TOOLS` (`ui/panels.rs`, update the array length), an icon (`ui/icons.rs` and the atlas), a gizmo colour (`tools/gizmo.rs`).
* Another kind of tool: follow `tools/tree_tool.rs`: a mode, its `TOOLS` entry, its settings UI, `update` and `finish_stroke` called from `sculpt::update`.
* Call `History::touch` (or `touch_trees`) **before** writing, `mark_region` (or `mark_trees`) after.
* Saved tool settings go in `visit`.

## A panel

A `form::Panel`, its place in `columns` (`shell/docks.rs`; the name goes to the settings file), and a function that builds its form, called from `ui::panels`. The View menu lists it by itself. A new kind of control is a `form::Control`, its method on `form::Ui` and its element in `shell/form_view.rs`.

## A cloud preset or shape, a vista kind, a generator preset

* Preset: an entry in `PRESETS` (`clouds.rs`, update the length).
* Shape: `Shape`, `ALL`, `NAMES`; `SHAPE_*` and `cloudDensity` or a shading path in `clouds.hlsli`.
* Vista kind: `VistaKind` (`ALL`, saved as bits: add at the end), `Surroundings`, `meshes.rs`, the panel, `RG_VISTA` parsing.
* Generator preset: `Preset`, `Relief` in `base.rs`, the panel's `PRESETS`.

## A field of the map

`TerrainMap` → new flag in `map_file.rs` (write only when not default, read old files) → copy it in `Terrain::rebuild` and compare it in `Terrain::shows` → `History` if a tool edits it.

## Checking a change

Check what the change can affect, and no more (see [AGENTS.md](../AGENTS.md)).

| To see | Command (PowerShell) |
|---|---|
| The default map | `rustgine.exe --runtime --time 0 --capture target/reference.ppm`, compare pixels with a build of `main` |
| A generated map, from a chosen place | `$env:RG_MEASURE=1; $env:RG_SCENARIOS='none'; $env:RG_CAM='x,z,height,yaw,pitch'; rustgine.exe --capture out.ppm` |
| The same, interactive, without touching the saved settings | the same without `--capture` |
| Editor behaviour | run a debug build with `$env:RG_SETTINGS='none'` and drive it |
| Cost | [PERFORMANCE.md](PERFORMANCE.md) |

A debug build prints Direct3D 12 validation messages: use it after touching resources, barriers, descriptors or shaders' bindings. Once at the end: `cargo fmt --all -- --check`, `cargo clippy --all-targets --locked -- -D warnings`, `cargo build --release --locked`.
