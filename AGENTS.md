# Working on Rustgine

Rustgine is a terrain editor and renderer written in Rust on Direct3D 12, for x64 Windows only. The editor is the default mode; `--runtime` is a fly-through of the default map. The user-facing summary is in [README.md](README.md), and the code is documented in [docs/](docs/README.md). Before a change, read the page on what you are about to touch.

## Rules agreed with the owner

- **Reply in French.** Everything in the repository (code, comments, documents, commit messages) is in English.
- **Test only what the change can affect.** There is no standing test suite, and none is wanted. Add a test only when it serves the problem being solved, such as a regression test for a fixed bug. No sweeps of every scenario, editor flow or capture.
- **Run the build checks once**, when the work is finished, not after each edit.
- **On a crash** (panic, device hung, D3D12 validation error, black or frozen screen), diagnose it without being asked: reproduce it, read the debug layer, fix the cause, then rerun only the checks related to it, not areas you did not touch.
- **Keep the editor open** while no code changes, and run several checks in that one instance. Restart it after a rebuild, to check that settings are read back, or after a crash.
- **Keep the documentation true:** a change that adds or alters a feature updates its page in `docs/`, in the same commit.
- **`main` moves only when the owner asks** for that piece of work.

## Build, run and check

Needs the MSVC Rust toolchain (1.100 or later, for GPUI), Visual Studio's C++ build tools, a Windows SDK with `dxc.exe` (or `DXC_PATH`) and `fxc.exe`, and a Direct3D 12 GPU with Shader Model 6.0 (`--warp` renders in software). If `.tooling` exists at the root and Cargo is not on `PATH`:

```powershell
$env:CARGO_HOME = (Resolve-Path .tooling/cargo).Path
$env:RUSTUP_HOME = (Resolve-Path .tooling/rustup).Path
$env:PATH = (Join-Path $env:CARGO_HOME 'bin') + [IO.Path]::PathSeparator + $env:PATH
```

```powershell
cargo run --release --locked                  # the editor
cargo run --release --locked -- --runtime     # the fly-through
cargo fmt --all -- --check
cargo clippy --all-targets --locked -- -D warnings
cargo build --release --locked
```

- A running `target\release\rustgine.exe` locks the file, so the release build fails. Close only processes that you started; otherwise build with another `--target-dir`, or ask.
- A debug build (`cargo build --locked`) turns on the D3D12 debug layer and prints its messages.
- The editor keeps its settings in `settings.ini` beside the executable. Set `RG_SETTINGS=none` (or a path) so that a check neither depends on the owner's settings nor changes them.
- The editor keeps the assets in `content/` ([docs/CONTENT.md](docs/CONTENT.md)). Set `RG_CONTENT` to a folder of the check so that it does not change the owner's assets.
- Pictures: `--capture FILE.ppm` renders in a hidden window and saves one frame. The reference picture of the flat default map is `--runtime --time 0 --capture target/reference.ppm`; compare its pixels with the same capture from a build of `main`.
- `RG_*` variables choose the map, the view, the time, the sky and the timings: see [Measuring](docs/PERFORMANCE.md#measuring).
- One GPU: run one window, capture or measurement at a time.

## Where things are

The map of the source is in [Source layout](docs/ARCHITECTURE.md#source-layout). In short:

- `src/editor/`: the windows drawn by GPUI, the scene, the Asset Library and the Tree Editor (`shell/`), the frame loop on its own thread (`app.rs`), state, panels and menus (`ui/`), brushes, picking and undo (`tools/`), map files (`.map.toml`, `.rgterrain` read only), saved settings (`persist.rs`), measurement runs (`measure.rs`). The editor depends on the engine, never the reverse.
- `src/renderer.rs`, `src/renderer/`, `pipeline.rs`, `gpu.rs`, `scene.rs`: the engine that both modes draw with.
- `src/terrain/`: the map, the generator, water, trees, vista, and the terrain on the GPU.
- `src/biomes/`: the biome of a map (the models of its forest and the look of its grass) and its files (no Direct3D).
- `src/trees/`: the procedural conifer of the tree editor, its textures, files and `.usdz` export, and the camera of its preview (no Direct3D; `src/renderer/preview/tree.rs` draws it). The map only grows library models.
- `src/vehicle.rs`, `src/vehicle/`: the Jeep that Play drives (no Direct3D).
- `src/airplane.rs`, `src/airplane/`: the biplane that Play flies (no Direct3D).
- `src/helicopter.rs`, `src/helicopter/`: the Huey that Play flies (no Direct3D).
- `src/splines/`, `src/roads/`, `src/rivers/`: the networks of paths, and the ground that the roads and the rivers shape (no Direct3D).
- `src/content.rs`, `src/text_file.rs`, `src/cache.rs`: the content folder, its TOML files and the cache of what is made from them (no Direct3D).
- `src/models/`: the models of the entities, their files and their import from USD (no Direct3D).
- `src/materials/`: the PBR materials of the library and their `.material.toml` files (no Direct3D).
- `shaders/`: HLSL, compiled by DXC in `build.rs` with warnings as errors and embedded in the executable.
- `tools/`: scripts that bake assets. `docs/`: architecture, rendering, terrain, editor, features, recipes, performance, known issues.

## Architecture notes

- Camera depth is reversed, `D32_FLOAT`, with no far plane: nearer is greater, and 0 is the sky.
- The scene is linear `R16G16B16A16_FLOAT`. HDR presents scRGB, where 1.0 is 80 nits; SDR applies a filmic curve and encodes sRGB once.
- A frame: the patches of the ground (a quadtree, on the CPU), forest culling, grass, shadow cascades, G-buffer, water surface, clouds, lighting, water, output, then the interface. One direct queue; each frame slot waits for its fence before it is reused.
- The G-buffer holds sRGB albedo with metallic, and a packed normal with roughness and a material class.
- The frame constants are laid out twice: `Frame` in `src/scene.rs` and the constant buffer in `shaders/lighting.hlsli`. Change both together. Other values shared between Rust and HLSL are marked by comments; a mismatch is a silent GPU bug.
- `TerrainMap` is the only source of relief. Its cell count is a multiple of `CELL_BLOCK` (64); `grid_for` turns a size (1 to 16 km) and a spacing (0.5 to 16 m) into a grid of at most 8192 cells per side. CPU code that works on the map does not use Direct3D.
- Every write to the map returns a `DirtyRect`. A brush goes `footprint`, `History::touch`, `apply`, then `History::commit` at the end of the stroke. Edits call `mark_region` or `mark_replaced`, and the frame loop refreshes the renderer.
- Generation runs on a worker thread, reports through `Progress` and can be cancelled.
- The eyes are 1.83 m above the ground at the least, except in the seat of the Jeep's cockpit view (`Camera::seated`).

## Conventions

- rustfmt, and Clippy clean with `-D warnings`. No dead code. No new dependency without a reason.
- `unsafe` is for Direct3D 12 and Win32 calls; prefer the helpers in `gpu.rs`.
- HLSL: `condition ? f() : g()` evaluates both sides; use a `[branch] if` around costly work.
- Interface: the label on the left and the control on the right, in one column per group (`ui/panels.rs` helpers), unique ids, tooltips, collapsible groups. Settings of an effect that is off are greyed.
- Commit messages: a short imperative summary, then why, if it is not obvious. One theme per commit.

## Adding things

- **A setting:** the field with its default and range; the control in `src/editor/ui/settings_panel.rs` (or, for what belongs to the scene and is saved in the map, `ui/atmosphere_group.rs` and `Atmosphere::visit`, whose word count `atmosphere::binary::FIELDS` a test keeps); one line in `visit` in `src/editor/persist.rs`; the frame constants if a shader reads it; `docs/FEATURES.md`. Recipes: [Adding things](docs/EXTENDING.md).
- **An effect:** the same, plus an **Enabled** box that skips its passes entirely, and a name in `RG_OFF`.
- **An editing tool:** its entry in the `TOOLS` table (`ui/panels.rs` or `tools/tree_tool.rs`), an icon in `assets/editor/icons_atlas.png` and its description, and a tooltip.

## Git

- One branch per task, from an up-to-date `origin/main`. Push that branch; no pull request unless asked.
- When the owner asks to put it in `main`: fast-forward only (rebase locally first if `main` moved), never force. If asked to recompile, build the release executable from `origin/main` and check that it starts.
- Once the work is in `main`, you may delete the branch you worked on, on GitHub and locally, after checking that `main` holds all of its commits. Never delete `main` or a branch that you did not work on.
- A report says what changed, what was checked, what was skipped on purpose, the limits, and the GPU cost when it matters.

## Known limits and open work

- River and lake drainage in the generator is sequential and dominates large maps; a parallel version would change the maps.
- At most two cloud layers. Right at the horizon the Sun can show through far clouds. Night is very dark, with or without clouds.
- Reflections in water show only what is on screen. Far sea can show faint hatching.
- Moving the running window between HDR and SDR screens has not been verified.
- More in [Known issues](docs/KNOWN_ISSUES.md).
