# Editor

## Command line (`cli.rs`)

| Argument | Effect |
|---|---|
| `--editor` | Editor (the default) |
| `--runtime` | Fly-through of the default map |
| `--sdr` | No HDR |
| `--warp` | Software rendering |
| `--capture FILE.ppm` | Hidden window, SDR, saves one frame and exits. In the editor it is a picture of the view alone, without the interface |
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
| Anywhere (not typing, not flying), or its button in the toolbar of the Viewport | X | Frame the selection: move the camera to see the whole selected entity |
| Anywhere | F1 | Standard → Wireframe → Wireframe only |
| Anywhere | Ctrl+N, Ctrl+O, Ctrl+S | New, Open, Save |
| Anywhere | Ctrl+Z, Ctrl+Y or Ctrl+Shift+Z | Undo, redo |
| Entity selected (not typing, no field held) | F2, Del, Ctrl+D | Rename in the tree, delete, duplicate |
| Viewport | Left button on a handle | Drag it with the Move, Rotate or Scale tool (Ctrl snaps, Escape cancels the drag) |
| Viewport | Left button on an entity's symbol or on its model | Select that entity |
| Models panel | Drag a model into the Viewport, or double-click it | Add an entity that shows it |
| Viewport | Left button on nothing that can be selected (not on a handle, not with a brush) | Select nothing: Properties shows "Nothing selected" |
| Anywhere (not typing, not flying) | Q, W, E, R | Select, Move, Rotate, Scale tool |
| Viewport seen through a camera | Escape, right button | Leave the camera view |
| Anywhere | Escape | Put the tool down (ignored in a dialog, a text field or a stroke); leaves Play |
| Runtime | WASD, Shift (50/100 km/h), click for mouse look, F1, Insert/Delete grass distance, Space pause, +/− exposure, Escape | |

## Window (`ui/mod.rs`, `shell/`)

Menu bar (File, Edit, View), toolbar with the Play button, the **Scene | Trees | Biomes | Models** workspace switch and, in the Scene workspace, the Move, Rotate and Scale tools with the **World/Local** and **Snap** buttons (`ui/toolbar.rs`), docked panels (`shell/docks.rs`; they move by their tabs, their × hides them): the **Scene** panel on the left with the **Models** panel under it (the library, to drag into the view: [MODELS](MODELS.md#in-the-scene)), **Properties** and **Settings** as tabs on the right, **Viewport** in the middle with a toolbar of icons (three rendering-mode buttons and **Frame the selection** (X), greyed when no entity is selected), status bar. View shows or hides the panels of the workspace, "Reset layout", "Reset all settings". `Shell` holds the window state, `EditorState` the map and tools.

The **Scene** workspace is the scene of the map as a tree (`ui/scene_panel.rs`): **Atmosphere**, **Terrain** with its child **Biomes**, then the entities and their folders ([ENTITIES](ENTITIES.md#in-the-editor)). The element that is selected (`Shell::selection`, saved as `scene_selection`; Terrain at first) is what **Properties** shows (`ui/properties_panel.rs`):

| Element | Properties |
|---|---|
| Atmosphere | The groups Atmosphere (elevation and azimuth of the Sun, its look, air, lens), Clouds (the kind of sky, two layers, wind and light) and God rays (`ui/atmosphere_group.rs`). They are saved in the map: see [FEATURES](FEATURES.md) |
| Terrain | Tools (the sculpting tools and the brush), Generate, Infos |
| Biomes | Tools (Plant and Erase with their settings), Biome (name, forest, grass, trees, **Open biome...**, and a button to the Biomes workspace), Grass (density, height, colour) |
| A folder | Name, ID, parent |
| An entity | Name, ID, parent, Transform with **Place on ground**, its components with **Add component** (`ui/entity_panel.rs`): see [ENTITIES](ENTITIES.md#in-the-editor) |

An entity that is selected is `SceneItem::Entity` with `Shell::entity`; `SceneItem::None` is nothing selected (no row of the tree lit, Properties shows "Nothing selected"). The selection that is saved never names an entity and is never nothing, so an editor that starts on one opens on Terrain.

Changing the selection puts the tool down: a tool is shown by the element that owns it. **Settings** keeps what depends on the machine and not on the map: Rendering, HDR, Camera, Cloud quality, Grass (draw distance and levels of detail) and Water.

The **Trees** workspace has its own panels and dock layout (Tree, with the distances at which each level of detail of the tree ends on the map, Preview with its own toolbar, Library); see [TREES](TREES.md). The settings file keeps the workspace; `RG_WORKSPACE=trees` opens it, which is how a `--capture` shows it.

The **Biomes** workspace (Biome panel, Preview, Library; `ui/biome_panel.rs`, `biome_library.rs`, `biome_preview.rs`, state in `editor/biome_editor.rs`) edits a biome apart from the map and shows it on a test patch: see [BIOMES](BIOMES.md#the-biomes-workspace). `RG_WORKSPACE=biomes` opens it.

The **Models** workspace (Model library, Model preview, Model; `ui/model_panel.rs`, `ui/model_preview.rs`, state in `editor/model_library.rs` and `editor/model_view.rs`) imports models from USD files, shows their levels of detail and sets their distances: see [MODELS](MODELS.md). `RG_WORKSPACE=models` opens it.

The panels are forms that GPUI draws: see [ARCHITECTURE](ARCHITECTURE.md#the-interface-of-the-editor). A number is a bar: drag it, or type a value after Ctrl and a click or a double click (Enter keeps it, Escape does not); a number without a bar changes as the mouse is dragged, Shift faster, Alt slower.

Interface rules: label on the left, control on the right, one column per group (`value_column`, `label`, `slider`, `logarithmic`, `count`, `toggle`, `tooltip`, `section` in `ui/panels.rs`); ids unique (`##name`); every non-obvious control has a tooltip; an effect that is off greys its settings. Icons in `ui/icons.rs` and [the atlas](../assets/editor/icons_atlas.md) (decoded by `renderer/icon_atlas.rs`, 640×384); the symbols of the entity tools and markers are not in the atlas: `Glyph` in `ui/icons.rs` draws them over the view, in any colour and size).

## Tools

The editor starts with no tool; clicking the active tool again puts it down. Tool choice is not saved; brush size, strength and falloff are.

* **Sculpt** (`tools/brush.rs`, `tools/sculpt.rs`): Raise, Lower, Noise move ground (m/s); Smooth and Flatten blend (per second). Flatten aims at the height where the stroke starts. Radius 5 to 2 000 m (default 100), strength 0.1 to 200 (20), falloff 0 to 1 (0.5). Results depend only on map, brush, centre and time step.
* **Plant / Erase** (`tools/tree_tool.rs`): Plant fills the disc up to a density (per 100 m²) with a minimum spacing, size and random turn; Erase deletes placed trees and clears the automatic forest under the disc. Radius 5 to 500 m. With no tree in the biome of the map Plant plants nothing and the Tree row says "Add a tree to the biome first"; Erase works. Limits in `terrain/trees.rs` (200 000 trees, 4 096 discs). The line Tree of the tool settings is the tree that Plant sows: a tree of the biome of the map, or the mix of the biome (by the shares of its trees), which is what the trees of old maps are. The Biomes element of the Properties panel has the Plant and Erase tools, a Biome group (name, forest, grass, trees and their shares) and **Open biome...**, which takes the biome of a `.rgbiome` file for the map and marks it unsaved; the Trees workspace can make a one-tree biome. Open biome and **Use on the map** (of the Trees and of the Biomes workspaces) are one undo step each.
* **Gizmo** (`tools/gizmo.rs`): drawn over the viewport (`interface/sketch.rs`) on the terrain surface; the disc opacity is the brush's own `falloff_weight`.
* **Picking** (`tools/pick.rs`): walks the grid cell by cell against the bilinear surface.

A stroke is: `footprint` → `History::touch` → `apply` → `state.mark_region`, every frame the button is down; `History::commit` on release (`sculpt::update`). Trees use `History::touch_trees` and `state.mark_trees`.

**Undo** (`tools/history.rs`): an edit stores the old and new heights of 64×64 tiles; Generate stores the whole map (`History::replace`); trees are swapped; the entities are swapped as a whole snapshot of the `World` (`History::touch_entities`, `commit_entities`). New and Open start an empty history. Oldest steps drop beyond 512 MiB.

## Generate (`ui/generator_panel.rs`)

Preset, seed, size, spacing, relief (50 to 2 000 m, the preset sets a typical value), water level (0 to 500 m), and the collapsible Erosion, Rivers and Vista groups. The job runs on a thread with a progress popup and Cancel; the result replaces the map as one undo step. Vista settings act on the current map at once. Defaults: seed 1, 5 km, 512 cells, High mountains, relief 900 m, water 165 m, Water vista (the edges of the map sink into the sea).

## Files (`ui/file_menu.rs`)

New (flat map of a chosen size and spacing, in the sea; at first 1 km at 4 m, the map that the editor starts with, with no entities), Open, Save, Save As (the file keeps the entities: see [ENTITIES](ENTITIES.md#files)), with a question before unsaved changes are lost. The menu records a request; `file_menu::perform` shows the dialog between frames.

## Play mode (`ui/play.rs`, `player.rs`)

The play button hides the interface and fills the window; Escape returns, leaving the camera where the player's eyes were. The body starts at the camera, at most 50 m above the ground; if a camera entity has **Play from here**, it starts at that entity instead, looking where it looks (yaw and pitch; the roll is dropped) and seeing with its field of view and near plane, which `Camera::lens` carries and Escape resets ([ENTITIES](ENTITIES.md#in-the-editor)). Walk 1.4 m/s, run 5 m/s (Shift), jump 0.5 m (Space), eyes 1.83 m, gravity 9.81, slopes above about 50° stop, water slows from 0.4 m and is a wall beyond 3 m, trees are not solid. Physics at 120 Hz with interpolation. No editing; disabled while generating.

## Camera and viewport

`Camera` (`camera.rs`): eye, yaw, pitch, `lens` (`Lens`: field of view and near plane, 56° and 0.12 m for the editor), `speed_kmh` (10 to 5 000 in the editor), look sensitivity 0.0025 rad per pixel, pitch ±89°. `keep_above` holds the eyes at least 1.83 m over the ground. The viewport (`ui/view_panel.rs`) shows the scene one image pixel per screen pixel and builds the pick ray from the same matrix as the renderer (`Frame::new`).

## Saved settings (`persist.rs`)

`%APPDATA%\Rustgine\settings.ini`: a `[Rustgine][Settings]` section of `key=value` lines: Settings panel, the layout of the panels of each workspace (`layout_scene` and the like, as JSON, with the ones that are hidden), render mode, brush, whether the clock runs, the choices of the tree export (`tree_export_*`), window placement. Read at start; written at exit and 2 s after a change (atomically). Bad values keep the default or are clamped; a file that is not text is kept as `settings.ini.bak`.

`visit` is the only list of settings: it reads, writes, provides the defaults and "Reset all settings". `RG_SETTINGS=none` or `=path` overrides. `--capture`, `RG_MEASURE` and `--runtime` neither read nor write. The atmosphere (Sun, air, lens, clouds, god rays) is in the map, not here: the old `atmosphere_*`, `cloud_layer*`, `cloud_wind_*`, `god_rays_*`, `clouds_enabled` `time_of_day_minutes` and `animate_time_of_day` keys are no longer read, and "Reset all settings" leaves the sky of the map alone.
