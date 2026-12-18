# Editor

## Command line (`cli.rs`)

| Argument | Effect |
|---|---|
| `--editor` | Editor (the default) |
| `--runtime` | Fly-through of the default map |
| `--sdr` | No HDR |
| `--warp` | Software rendering |
| `--capture FILE.ppm` | Hidden window, SDR, saves one frame and exits. In the editor the picture includes the interface |
| `--time SECONDS` | Sets the animation time (wind, clouds) |
| `--grass-path auto\|mesh\|instanced\|off`, `--grass-full-density` | Grass variants |
| `--help` | Usage |

## Controls

| Where | Input | Effect |
|---|---|---|
| Viewport | Right button held | Look; WASD move, Q/E down/up, Shift faster, wheel changes speed |
| Viewport | Wheel (not flying, tool active) | Brush radius |
| Viewport | Left button | Apply the tool; Shift smooths (or erases with a tree tool) |
| Anywhere | Home | Frame the map |
| Anywhere | F1 | Standard → Wireframe → Wireframe only |
| Anywhere | Ctrl+N, Ctrl+O, Ctrl+S | New, Open, Save |
| Anywhere | Ctrl+Z, Ctrl+Y or Ctrl+Shift+Z | Undo, redo |
| Anywhere | Escape | Put the tool down (ignored in a dialog, a text field or a stroke); leaves Play |
| Runtime | WASD, Shift (50/100 km/h), click for mouse look, F1, F3 animate time, F4 +15 min, Insert/Delete grass distance, Space pause, +/− exposure, Escape | |

## Window (`ui/mod.rs`)

Menu bar (File, Edit, View), toolbar with the Play button and the **Terrain | Trees | Biomes** workspace switch (`ui/toolbar.rs`), dock space: **Terrain** panel on the left (groups Tools, Biome, Generate, Infos), **Settings** on the right (Atmosphere, Rendering, HDR, Camera, Clouds, Grass, Water, God rays), **Viewport** in the middle with three rendering-mode buttons, status bar. View shows or hides panels, "Reset layout", "Reset all settings". `Shell` holds the window state, `EditorState` the map and tools.

The **Trees** workspace has its own panels and dock layout (Tree, Preview with its own toolbar, Library); see [TREES](TREES.md). The settings file keeps the workspace; `RG_WORKSPACE=trees` opens it, which is how a `--capture` shows it.

The **Biomes** workspace (Biome panel, Preview, Library; `ui/biome_panel.rs`, `biome_library.rs`, `biome_preview.rs`, state in `editor/biome_editor.rs`) edits a biome apart from the map and shows it on a test patch: see [BIOMES](BIOMES.md#the-biomes-workspace). `RG_WORKSPACE=biomes` opens it.

Interface rules: label on the left, control on the right, one column per group (`value_column`, `label`, `slider`, `logarithmic`, `count`, `toggle`, `tooltip`, `section` in `ui/panels.rs`); ids unique (`##name`); every non-obvious control has a tooltip; an effect that is off greys its settings. Style in `ui/theme.rs`, icons in `ui/icons.rs` and [the atlas](../assets/editor/icons_atlas.md) (decoded by `renderer/icon_atlas.rs`, 640×256).

## Tools

The editor starts with no tool; clicking the active tool again puts it down. Tool choice is not saved; brush size, strength and falloff are.

* **Sculpt** (`tools/brush.rs`, `tools/sculpt.rs`): Raise, Lower, Noise move ground (m/s); Smooth and Flatten blend (per second). Flatten aims at the height where the stroke starts. Radius 5 to 2 000 m (default 100), strength 0.1 to 200 (20), falloff 0 to 1 (0.5). Results depend only on map, brush, centre and time step.
* **Plant / Erase** (`tools/tree_tool.rs`): Plant fills the disc up to a density (per 100 m²) with a minimum spacing, size and random turn; Erase deletes placed trees and clears the automatic forest under the disc. Radius 5 to 500 m. Limits in `terrain/trees.rs` (200 000 trees, 4 096 discs). The line Tree of the panel is the tree that Plant sows: a tree of the biome of the map, or the mix of the biome (by the shares of its trees), which is what the trees of old maps are. The Terrain panel has a Biome group (name, forest, grass, trees and their shares) and **Open biome...**, which takes the biome of a `.rgbiome` file for the map and marks it unsaved; the Trees workspace can make a one-tree biome. Open biome and **Use on the map** (of the Trees and of the Biomes workspaces) are one undo step each.
* **Gizmo** (`tools/gizmo.rs`): drawn by ImGui over the viewport on the terrain surface; the disc opacity is the brush's own `falloff_weight`.
* **Picking** (`tools/pick.rs`): walks the grid cell by cell against the bilinear surface.

A stroke is: `footprint` → `History::touch` → `apply` → `state.mark_region`, every frame the button is down; `History::commit` on release (`sculpt::update`). Trees use `History::touch_trees` and `state.mark_trees`.

**Undo** (`tools/history.rs`): an edit stores the old and new heights of 64×64 tiles; Generate stores the whole map (`History::replace`); trees are swapped. New and Open start an empty history. Oldest steps drop beyond 512 MiB.

## Generate (`ui/generator_panel.rs`)

Preset, seed, size, spacing, relief (50 to 2 000 m, the preset sets a typical value), water level (0 to 500 m), and the collapsible Erosion, Rivers and Vista groups. The job runs on a thread with a progress popup and Cancel; the result replaces the map as one undo step. Vista settings act on the current map at once. Defaults: seed 1, 5 km, 512 cells, High mountains, relief 900 m, water 165 m.

## Files (`ui/file_menu.rs`)

New (flat map of a chosen size and spacing), Open, Save, Save As, with a question before unsaved changes are lost. The menu records a request; `file_menu::perform` shows the dialog between frames.

## Play mode (`ui/play.rs`, `player.rs`)

The play button hides the interface and fills the window; Escape returns, leaving the camera where the player's eyes were. The body starts at the camera, at most 50 m above the ground. Walk 1.4 m/s, run 5 m/s (Shift), jump 0.5 m (Space), eyes 1.83 m, gravity 9.81, slopes above about 50° stop, water slows from 0.4 m and is a wall beyond 3 m, trees are not solid. Physics at 120 Hz with interpolation. No editing; disabled while generating.

## Camera and viewport

`Camera` (`camera.rs`): eye, yaw, pitch, `speed_kmh` (10 to 5 000 in the editor), look sensitivity 0.0025 rad per pixel, pitch ±89°. `keep_above` holds the eyes at least 1.83 m over the ground. The viewport (`ui/view_panel.rs`) shows the scene one image pixel per screen pixel and builds the pick ray from the same matrix as the renderer (`Frame::new`).

## Saved settings (`persist.rs`)

`%APPDATA%\Rustgine\settings.ini`: ImGui's dock layout, then a `[Rustgine][Settings]` section of `key=value` lines: Settings panel, shown panels, render mode, brush, whether the clock runs, the choices of the tree export (`tree_export_*`), window placement. Read at start; written at exit and 2 s after a change (atomically). Bad values keep the default or are clamped; a file that is not text is kept as `settings.ini.bak`.

`visit` is the only list of settings: it reads, writes, provides the defaults and "Reset all settings". `RG_SETTINGS=none` or `=path` overrides. `--capture`, `RG_MEASURE` and `--runtime` neither read nor write. The atmosphere (time of day, Sun, air, lens, clouds, god rays) is in the map, not here: the old `atmosphere_*`, `cloud_layer*`, `cloud_wind_*`, `god_rays_*`, `clouds_enabled` and `time_of_day_minutes` keys are no longer read, and "Reset all settings" leaves the sky of the map alone.
