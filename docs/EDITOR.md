# Editor

## Command line (`cli.rs`)

| Argument | Effect |
|---|---|
| `--editor` | Editor (the default) |
| `--runtime` | Fly-through of the default map |
| `--sdr` | No HDR |
| `--warp` | Software rendering |
| `--capture FILE.ppm` | Hidden window, SDR, saves one frame and exits. In the editor it is a picture of the view alone, without the interface |
| `--cook` | Fills the [cache](CONTENT.md#the-cache-cachers) of the content and ends, without a window |
| `--time SECONDS` | Sets the animation time (wind, clouds) |
| `--grass-path auto\|mesh\|instanced\|off`, `--grass-full-density` | Grass variants |
| `--help` | Usage |

## Controls

| Where | Input | Effect |
|---|---|---|
| Viewport, Fly camera | Right button held | Look; WASD move, Q/E down/up, Shift faster, wheel changes speed |
| Viewport, Orbit camera, an entity selected | Middle button held; Shift + middle button held; wheel | Turn around the entity; slide the view, and the point that it turns around; go toward the entity, as far as its middle, or away |
| Viewport, Orbit camera, no entity selected | Middle button held; Shift + middle button held; wheel | Look around; slide the view; move forward or back, by the camera speed (Shift doubles it) |
| Viewport | Wheel (brush active, no camera button held) | Brush radius |
| Viewport | Left button | Apply the tool; with Shift, Raise / Dig digs, the other sculpting tools smooth, and a tree or a paint tool erases |
| Anywhere | Home | Frame the map |
| Anywhere (not typing, not flying), or its button in the toolbar of the Viewport | X | Frame the selection: move the camera to see the whole selected entity |
| Anywhere | F1 | Standard → Wireframe → Wireframe only |
| Anywhere | Ctrl+N, Ctrl+O, Ctrl+S | New, Open, Save |
| Anywhere | Ctrl+Z, Ctrl+Y or Ctrl+Shift+Z | Undo, redo |
| Scene panel | Right button on a row or on the empty room under the tree | The menu with New, Duplicate and Delete: see [ENTITIES](ENTITIES.md#in-the-editor) |
| Entity selected (not typing, no field held) | F2, Del, Ctrl+D | Rename in the tree, delete, duplicate |
| Viewport | Left button on a handle | Drag it with the Move, Rotate or Scale tool (Ctrl snaps, Escape cancels the drag) |
| Viewport | Left button on an entity's symbol or on its model | Select that entity |
| Asset Library | Drag an asset over the Viewport of the main window | A model or an effect goes there, a biome goes to the layer of the ground under it; Escape cancels |
| Asset Library, over a preview | Middle button held; Shift + middle button held; wheel | Turn around the tree, the model or the middle of the test patch; slide; go closer or away |
| Asset Library, over the preview of a biome or of an effect | Right button held | Fly, as with the Fly camera |
| Asset Library, Tree Editor | Ctrl+S, F2, Del, Ctrl+D | Save the open asset; rename, delete, copy the selected row (a folder is not copied) |
| Viewport | Left button on nothing that can be selected (not on a handle, not with a brush) | Select nothing: Properties shows "Nothing selected" |
| Anywhere (not typing, not flying) | Q, W, E, R | Select, Move, Rotate, Scale tool |
| Viewport seen through a camera | Escape, right button (Fly) or middle button (Orbit) | Leave the camera view |
| Anywhere | Escape | Put the tool down (ignored in a dialog, a text field or a stroke); leaves Play |
| Runtime | WASD, Shift (50/100 km/h), click for mouse look, F1, Insert/Delete grass distance, Space pause, +/− exposure, Escape | |

## Window (`ui/mod.rs`, `shell/`)

The editor has three windows: the main one, for the scene, and the [Asset Library](#asset-library-uilibraryrs) and the [Tree Editor](#tree-editor-uilibraryrs), which are opened when they are needed (the profiler has a [window of its own](PROFILER.md) too).

The title bar of the main window reads `Rustgine  |  map  |  branch @ commit`: the name of the open map without `.map.toml` (**Untitled map** until it is saved or opened), then the branch and the short hash of the commit that the program was built from. `build.rs` asks git for them at each build that follows a commit or a checkout. A commit checked out without a branch counts as `main` if `main` or `origin/main` holds it, else as a branch that ends at it, else as `detached`; without git both read `unknown`. Changes that are not committed do not show.

The main window has a menu bar (File, Edit, View), a toolbar with the Play button, the **Asset Library**, **Tree Editor** and **Profiler** buttons ([PROFILER](PROFILER.md)) and the Move, Rotate and Scale tools with the **World/Local** and **Snap** buttons (`ui/toolbar.rs`), docked panels (`shell/docks.rs`; they move by their tabs, their × hides them): the **Scene** panel on the left, **Properties** and **Settings** as tabs on the right, **Viewport** in the middle with a toolbar of icons (three rendering-mode buttons, **Fly camera** and **Orbit camera**, and **Frame the selection** (X), greyed when no entity is selected), and a status bar. View opens the profiler, shows or hides the panels, "Reset layout", "Reset all settings". `Shell` holds the state of the windows, `EditorState` the map, the tools and the assets.

The scene of the map is a tree (`ui/scene_panel.rs`): **Atmosphere**, **Terrain** with its children **Ground**, **Rivers** (a row for each river, [RIVERS](RIVERS.md)) and **Roads** (a row for each road, [ROADS](ROADS.md)), then the entities and their folders ([ENTITIES](ENTITIES.md#in-the-editor)). The tree starts folded, when the editor starts and when a map is opened or made: a row opens with its arrow, or because something under it has to show (a row that is added from its menu or renamed, an entity that is clicked in the 3D view, a filter). Which rows are open is not saved. The element that is selected (`Shell::selection`, saved as `scene_selection`; Terrain at first) is what **Properties** shows (`ui/properties_panel.rs`):

| Element | Properties |
|---|---|
| Atmosphere | The groups Atmosphere (elevation and azimuth of the Sun, its look, air, lens), Clouds (the kind of sky, two layers, wind and light) and God rays (`ui/atmosphere_group.rs`). They are saved in the map: see [FEATURES](FEATURES.md) |
| Terrain | Tools (the sculpting tools and the brush), Generate, Resolution (another spacing for the open map, as one undo step: trees, rivers, roads and entities keep their places), Infos |
| Ground (under Terrain) | Layers (the stack from the top down, each with a thumbnail of its look, its name, where it lies and its biome, and a button on its line to remove it. The line of the picked layer also has Show where it is, which lights it up orange on the terrain, greys the rest and leaves the grass out, then Up, Down, Duplicate and Reset, which gives back the look and the placement of a new map or of a new layer. **Add layer** is under the list), the look of the picked layer (name, [terrain type](TERRAIN.md#terrain-type-terrainfootingrs), look, repeat, tint), its placement (automatic, amount, altitude, slope), its **Biome** (none or one of the library, with what it grows, a button that edits it in the Asset Library, and the Plant and Erase tools for trees by hand), Paint and Erase paint with their brush |
| A folder | Name, ID, parent |
| An entity | Name, ID, parent, Transform with **Place on ground**, its components with **Add component** (`ui/entity_panel.rs`): see [ENTITIES](ENTITIES.md#in-the-editor) |

An entity that is selected is `SceneItem::Entity` with `Shell::entity`; `SceneItem::None` is nothing selected (no row of the tree lit, Properties shows "Nothing selected"). The selection that is saved never names an entity and is never nothing, so an editor that starts on one opens on Terrain.

Changing the selection puts the tool down: a tool is shown by the element that owns it. **Settings** keeps what depends on the machine and not on the map: Rendering, HDR, Camera, Cloud quality, Grass (draw distance and levels of detail) and Water.

The panels are forms that GPUI draws: see [ARCHITECTURE](ARCHITECTURE.md#the-interface-of-the-editor). A number is a bar: drag it, or type a value after Ctrl and a click or a double click (Enter keeps it, Escape does not); a number without a bar changes as the mouse is dragged, Shift faster, Alt slower.

Interface rules: label on the left, control on the right, one column per group; what acts on one element (remove, open, edit, another seed) is an icon button on the line of that element, with a tooltip (`Ui::icon_button`, `Line::buttons`); a reference to an asset (texture, material, model or biome) is no drop-down: it shows what is chosen and a **⋯** button that opens the [list to choose from](#choosing-an-asset) (`Ui::reference`), and where a texture or a material is referred to, its thumbnail shows (`ui/thumbnails.rs`, `Line::thumbnail`); in the Asset Library, whose panels are narrow, such a reference takes the whole width under a line with its name and its buttons (`heading`); the helpers are `value_column`, `label`, `slider`, `logarithmic`, `count`, `toggle`, `tooltip` and `section` in `ui/panels.rs`; ids unique (`##name`); every non-obvious control has a tooltip; an effect that is off greys its settings. Icons in `ui/icons.rs` and [the atlas](../assets/editor/icons_atlas.md) (decoded by `renderer/icon_atlas.rs`, 640×384); the symbols of the entity tools and markers are not in the atlas: `Glyph` in `ui/icons.rs` draws them over the view, in any colour and size).

## Choosing an asset

The **⋯** button of a reference opens a dialog with the list of what it can be: the assets of that kind in the library, after **None** or the other choices that the control has. A field over the list, which has the keys, keeps the names that hold what is typed, whatever the letter case; Enter takes the first of them. A click on a line takes it and closes the dialog; Escape or **Cancel** closes it and changes nothing. What is chosen already is lit and in view. Textures and materials show their thumbnail (the base colour texture of a material, or else its colour). **Add a model** of a biome and the **Model** to plant by hand use the same list.

The engine thread makes the dialog (`Ui::pick` in `ui/form.rs`), so a panel only names the reference; the interface builds the lines that show (`shell/form_view/gallery.rs`).

## Asset Library (`ui/library.rs`)

A window of its own for the biomes, the models, the materials, the textures and the [particle effects](VFX.md) (the trees have the [Tree Editor](#tree-editor-uilibraryrs)), beside the scene, which stays on screen and alive. The **Asset Library** button opens it or brings it to the front; so do the buttons that edit the biome or the material of a layer and the one that opens the library from the Model component, on their asset. Closing it leaves the editor open, with the edits that are not saved; closing the main window closes both.

* **Back and Forward** (the bar under the menu bar, and the side buttons of the mouse): go through the assets that the window showed, as a browser goes through pages (`ui/visits.rs`). Whatever way an asset came to show is a visit; a folder that is selected is not one. Choosing an asset after going back forgets what was ahead. A deleted asset is passed over, a renamed one is followed, and going to an asset asks about unsaved edits as a click does. As in a browser, the first side button (XBUTTON1, often called button 4) goes back and the second (XBUTTON2, button 5) forward. The last 100 visits are kept until the editor closes; they are not saved.
* **Assets** (on the left at first): one tree of folders and of assets of every kind (`editor/assets.rs`). It is a docked panel like the others: it moves by its tab, its × hides it and View shows it again. On top, one row that stays there: **Add**, the folder button and the **Filter** field (`Ui::filter`). Under it the tree, which scrolls with a scrollbar that always shows (`Ui::scroll_below`); the Scene panel has the same row and behaves the same. Nothing groups the assets by kind: the icon of a row says what it is, and any asset goes in any folder. **Add** makes a biome or a material, or imports a model or a texture, at the top of the tree; the folder button beside it makes a folder there. What acts on a row is in the menu of the right button, which adds in a folder (or beside an asset), renames, copies (the copy goes beside the original; a folder is not copied) and deletes, and on the keys: F2 (or a double click) renames, Ctrl+D copies, Del deletes. The filter lists the names that hold what is typed, with the folders that hold them; adding or renaming clears it. The tree starts folded each time the window opens: a folder opens with its arrow, or because something under it has to show (an asset that is opened from elsewhere or added in it, a filter). Changes made to the content folder by another program show on their own ([CONTENT](CONTENT.md#changes-made-outside-the-editor-editorwatchrs)); **Read the files again** loads every material and texture anew. Files that cannot be listed are named under the tree.
* **Folders** (`editor/asset_tree.rs`): drag an asset or a folder onto a folder to put it in it, onto an asset to put it beside that one, or onto the empty room under the tree to bring it back to the top. A new or imported asset is at the top unless it was added from the menu of a folder; so are the materials and textures that the import of a model makes, wherever the model goes, and the texture that a slot of a material imports. Deleting an asset asks first; deleting a folder does not, as what it holds goes to the folder above and no file is deleted. They are the folders of the [content folder](CONTENT.md) on disk: what is moved in the tree is moved on disk.
* A click opens an asset, and the panels beside the tree become those of its kind. The window has one layout for all of them, so the tree stays where it is from one kind to the other: [biomes](BIOMES.md#the-biome-editor) (Biome preview; Biome), [models](MODELS.md#in-the-asset-library) (Model preview; Model), [materials](MATERIALS.md#in-the-asset-library-editoruimaterial_panelrs-editoruimaterial_previewrs) (Material preview; Material), [textures](TEXTURES.md#in-the-asset-library-editoruitexture_panelrs-editoruitexture_previewrs) (Texture preview; Texture). One asset of each kind can be open at a time.
* **Status bar** (at the bottom): the facts of the open asset and the controls of its preview. While a model is imported or changed, it also says so ("Importing …", "Changing …"), whatever is open; the Model panel only greys its controls.
* **Saving:** Ctrl+S or File > Save writes the open biome to its file. A dot marks one that has edits which its file lacks; the editor asks before another of its kind takes its place, and before it closes. A model, a material and a texture have nothing to save: their changes are written as they are made. None of this is in the undo history, which belongs to the map.

**Dragging into the scene** (`ui/drop_asset.rs`): a model shows where it would go and becomes an entity there. A biome shows a circle that names the layer of the ground under it, and becomes the biome of that layer. An asset that is open is dropped as it is edited, saved or not. Each drop is one undo step. A tree of the Tree Editor is not dropped: it is exported as `.usdz` and imported as a model ([TREES](TREES.md#export-usdz)). A model can also be dropped on the Biome panel, which adds it to the biome ([BIOMES](BIOMES.md)).

Windows sends the messages of a drag to the window where it began, so the library follows the mouse over the main window itself (`Editor::carry` in `shell/editor.rs`, `window::mouse_in`) and tells the engine through the link of that window (`Command::HoldAsset`).

`RG_WORKSPACE=biomes`, `models`, `materials`, `textures` or `effects` opens the library on the first asset of that kind, `trees` the Tree Editor on the first tree, and `RG_WORKSPACE=trees/Pine` on that one. A `--capture` then shows the view of that window in place of the scene.

## Tree Editor (`ui/library.rs`)

A window of its own for the trees and the shrubs, which the **Tree Editor** button of the toolbar opens or brings to the front. It is made like the Asset Library, which no longer lists trees: the same code draws both (`ui::Side` says which of the two), so Back and Forward, the folders, the filter, the menus of the right button, the keys, saving and the questions about unsaved edits work alike. It differs in this:

* **Trees** (on the left at first): the trees and their folders, under **New tree**, the folder button and **Filter**. Beside it are the [Preview and Tree panels](TREES.md#the-panels-editorui).
* **Folders** are those of the content folder, which both windows show. A window leaves out a folder whose assets are all for the other one, with what is under it; any other empty folder shows in both.
* The **Edit** button of a bark material opens the material in the Asset Library.

## Tools

The editor starts with no tool; clicking the active tool again puts it down. Tool choice is not saved; brush size, strength and falloff are, for sculpting and for painting.

* **Sculpt** (`tools/brush.rs`, `tools/sculpt.rs`): Raise / Dig lifts the ground and, while Shift is held, digs into it (Shift may change during a stroke; the colour and the icon of the gizmo follow). It and Noise move ground (m/s); Smooth and Flatten blend (per second). Flatten aims at the height where the stroke starts. Radius 5 to 2 000 m (default 100), strength 0.1 to 200 (20), falloff 0 to 1 (0.5). Results depend only on map, brush, centre and time step.
* **Plant / Erase** (`tools/tree_tool.rs`): Plant fills the disc with the models of the biomes up to a density (per 100 m²) with a minimum spacing; Erase deletes what was planted and clears the automatic forest under the disc. Radius 5 to 500 m. With no model in any biome of the map Plant plants nothing and the Model row says so; Erase works. Limits in `terrain/trees.rs` (200 000 placed, 4 096 discs). The line Model of the tool settings is what Plant sows: a model of one of the biomes, or the mix of the place (that of the biome of the layer there, by the densities of its models). The scale of each comes from the range of its biome. Giving a layer a biome is one undo step, and so is the change that saving a biome makes to the map ([BIOMES](BIOMES.md#the-biome-editor)).
* **Paint / Erase paint** (`tools/paint_tool.rs`, `ui/ground_panel.rs`): under the Ground element. Paint covers the picked layer over what the rules place; Erase (or Shift) gives it back. Radius 1 to 500 m (default 10), strength 0.5 to 20 per second (4), falloff 0 to 1 (0.5). See [TERRAIN](TERRAIN.md#paint-terrainpaintrs-ground_painthlsli-editortoolspaint_toolrs).
* **Edit / Draw a road or a river** (`tools/spline_tool.rs`): the roads and the rivers of the map, under Terrain in the Scene panel. See [ROADS](ROADS.md#in-the-editor) and [RIVERS](RIVERS.md#in-the-editor).
* **Gizmo** (`tools/gizmo.rs`): drawn over the viewport (`interface/sketch.rs`) on the terrain surface; the disc opacity is the brush's own `falloff_weight`.
* **Picking** (`tools/pick.rs`): walks the grid cell by cell against the bilinear surface.

A stroke is: `footprint` → `History::touch` → `apply` → `state.mark_region`, every frame the button is down; `History::commit` on release (`sculpt::update`). Trees use `History::touch_trees` and `state.mark_trees`.

**Undo** (`tools/history.rs`): an edit stores the old and new heights of 64×64 tiles; a stroke of paint the old and new texels of its tiles; a change of the ground (material, rule, layer) the whole `Ground`, and the paint with it when a layer is removed; Generate stores the whole map (`History::replace`); trees are swapped; the entities are swapped as a whole snapshot of the `World` (`History::touch_entities`, `commit_entities`). New and Open start an empty history. Oldest steps drop beyond 512 MiB.

## Generate (`ui/generator_panel.rs`)

Type of landscape (a drop-down), seed (with a **Random** button beside it), size, spacing, relief (50 to 2 000 m, the type sets a typical value), water level (0 to 500 m), and the collapsible Erosion, Rivers and Vista groups. The job runs on a thread with a progress popup and Cancel; the result replaces the map as one undo step. The Vista group has its own type (a drop-down: Mountains, Hills, Flat or Water) and seed. Vista settings act on the current map at once. Defaults: seed 1, 5 km, 512 cells, High mountains, relief 900 m, water 165 m, Water vista (the edges of the map sink into the sea).

## Files (`ui/file_menu.rs`)

New (flat map of a chosen size and spacing, in the sea; at first 1 km at 1 m, the map that the editor starts with, with no entities), Open, Save, Save As, with a question before unsaved changes are lost. A map is saved as `Name.map.toml` and `Name.heights` ([TERRAIN](TERRAIN.md#map-files-editormap_textrs-editorheightsrs)), with its entities ([ENTITIES](ENTITIES.md#files)). Open also reads the `.rgterrain` of earlier builds; Save on one asks for the new file. The menu records a request; `file_menu::perform` shows the dialog between frames.

## Play mode (`ui/play.rs`, `logic/`)

The play button starts the game in the Viewport, which it shows if it was hidden. It runs the [logics](LOGIC.md) of the entities, and adds a Jeep if none takes the keys. The interface stays around it, but nothing of the game is shown in it: during Play the status bar leaves out the place of the camera and keeps only the facts of the map, how to leave and the frame rate, so that the game does not make the window redraw. The game holds the mouse and the keys, so nothing in the panels answers until Escape, which leaves the camera where that of the game was. The added Jeep wears the model of the entity called `player`, if there is one ([VEHICLE](VEHICLE.md#looks)). A driven Jeep falls from 0.7 m onto the ground, 7 m in front of the place where the camera is, whatever its height; if a camera entity has **Play from here**, it is in front of that entity instead, headed where it looks and seen with its lens ([ENTITIES](ENTITIES.md#in-the-editor)). W accelerates, S brakes (pressed again once stopped, it backs up), A and D steer, Space is the handbrake, and the mouse turns the camera around the vehicle. The trunks of the forest stop it, it climbs the low rocks, and an aircraft that meets a tree starts again; F3 shows what is [solid](VEHICLE.md#solid-things). How it drives is in [VEHICLE](VEHICLE.md). An entity with the Biplane or the Huey logic is flown instead of the added Jeep ([AIRPLANE](AIRPLANE.md), [HELICOPTER](HELICOPTER.md)). The middle and right buttons are the only mouse buttons that the game hears of. No editing; disabled while generating.

## Camera and viewport

`Camera` (`camera.rs`): eye, yaw, pitch, `lens` (`Lens`: field of view and near plane, 56° and 0.12 m for the editor), `speed_kmh` (10 to 5 000 in the editor), look sensitivity 0.0025 rad per pixel, pitch ±89°. `keep_above` holds the eyes at least 1.83 m over the ground, except when they are `seated`, as in the cockpit of the Jeep. The viewport (`ui/view_panel.rs`) shows the scene one image pixel per screen pixel and builds the pick ray from the same matrix as the renderer (`Frame::new`).

**Fly and Orbit** (`Shell::camera_mode`, saved as `camera_mode`; Fly at first). The two buttons in the toolbar of the Viewport choose how the scene's camera moves; in the Asset Library the middle button always orbits (below). Orbit (`ui/camera_mode.rs`) takes the mouse only: the middle button turns, with Shift it slides (Shift may change during a drag), and the right button does nothing. Its pivot is the middle of the box that **Frame the selection** uses, plus the offset that the slides gave it (`Shell::orbit`), which another selection, X or a change of mode clears.

- `Camera::orbit` turns the camera and its place together, so the pivot keeps its distance and its place in the view: selecting an entity does not move the camera. A pivot that is out of sight is looked at when the camera next turns or goes toward it.
- `Camera::approach` leaves 85 % of the distance per notch, less 5 cm, and stops on the pivot.
- Where the ground is in the way, both climb over it at the same distance and look down as much (`Camera::climb`). The middle of an entity that is lower than the eyes may go (1.83 m) is therefore not reached: the camera stops above it.
- A slide moves the camera so that the pivot follows the mouse. With no entity selected there is no distance to go by: a drag over the height of the view is worth 1 s of flight, and a notch of the wheel 0.1 s.
- The previews of the Asset Library take the same gestures (`camera_mode::Motion`), sensitivity and steps of the wheel. Trees and models move an `OrbitCamera` (`trees/view.rs`, `ui/orbit.rs`), the patch of a biome the same `Camera` as the scene, around the middle of the patch (`camera_mode::around`).

## Saved settings (`persist.rs`)

`settings.ini` beside the executable (each build folder has its own, and `cargo clean` removes it with the folder): a `[Rustgine][Settings]` section of `key=value` lines: Settings panel, the layout of the panels of the main window, of the Asset Library and of the Tree Editor (`panels_scene`, `panels_library` and `panels_trees`, as JSON, with the ones that are hidden; a layout that names a panel which its window no longer has is left out), the kind of asset that the library shows (`library_workspace`), render mode, brush, whether the clock runs, the placement of the three windows (`window`, `library_window`, `tree_editor_window`). Read at start; written at exit and 2 s after a change (atomically). Bad values keep the default or are clamped; a file that is not text is kept as `settings.ini.bak`.

`visit` is the only list of settings: it reads, writes, provides the defaults and "Reset all settings". `RG_SETTINGS=none` or `=path` overrides. The **MCP server** setting (`mcp_server`, on) and `RG_MCP` are described in [MCP](MCP.md). `--capture`, `RG_MEASURE` and `--runtime` neither read nor write. The atmosphere (Sun, air, lens, clouds, god rays) is in the map, not here: the old `atmosphere_*`, `cloud_layer*`, `cloud_wind_*`, `god_rays_*`, `clouds_enabled` `time_of_day_minutes` and `animate_time_of_day` keys are no longer read, and "Reset all settings" leaves the sky of the map alone.
