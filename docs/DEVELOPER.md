# Developer guide

The details behind the [README](../README.md): how the editor behaves, the command line, the source, and how to measure.

## Command line

Rustgine opens in the terrain editor (`cargo run --release --locked`). Arguments go after `--`.

| Argument | Effect |
|---|---|
| `--runtime` | Starts the fly-through demo of the default map instead of the editor. |
| `--editor` | Starts the editor, which is the default. |
| `--sdr` | Presents in SDR, also on an HDR screen. |
| `--warp` | Renders with the software adapter of Windows. |
| `--capture FILE.ppm` | Saves a picture to the file. |
| `--time SECONDS` | Sets the animation time, in seconds. |
| `--grass-path auto\|mesh\|instanced\|off` | Chooses how the grass is drawn. |
| `--grass-full-density` | Draws the grass at full density. |
| `--help` | Prints the arguments and the controls of the demo. |

In the demo, WASD flies at 50 km/h, or 100 km/h with Shift. Click the scene for mouse look. F1 cycles the three rendering modes. F3 starts and stops the animation of the time of day, and F4 steps it forward by 15 minutes. Insert and Delete grow and shrink the grass distance. Space pauses the animation, + and - set the exposure, and Escape releases the mouse, then closes the window.

## Editor

The editor shows the map in a central panel, with the Terrain panel on the left and Settings on the right. **Terrain** is one list of collapsible groups: **Tools**, **Generate** and **Infos**. View shows or hides each panel, and Reset layout docks them again.

- **Camera:** hold the right button to look, WASD to fly, Q and E down and up, Shift for speed, while flying the wheel changes the speed, otherwise over the view it changes the size of the active tool's brush, Home frames the map.
- **Play:** the **Play** button in the toolbar under the menu (a green triangle) starts the game. Every panel, the menu and the toolbar go away and the 3D view fills the whole window; Escape brings the editor back with the panels, the selected tool and the settings as they were. In the game the mouse is captured and turns the camera without a button (the cursor is hidden and kept in the window, and given back when the window loses focus or the game ends). You walk on the terrain: WASD to move at a walking pace (1.4 m/s), Shift to run (5 m/s), Space to jump (about 0.5 m). The eyes are 1.83 m above the ground and Earth's gravity (9.81 m/s²) pulls you down, so you fall from a height and land. Slopes steeper than about 50° stop you, shallow water slows you and water deeper than 3 m is a wall; there is no swimming, and trees are not solid. You start where the editor camera was, at most 50 m above the ground, and the editor camera takes your place when you leave. The terrain cannot be edited in the game. Play is disabled while a map is being generated. The movement lives in `src/player.rs` and the toolbar in `src/editor/ui/toolbar.rs` and `play.rs`; the mouse sensitivity is `LOOK_SENSITIVITY` in `src/camera.rs`.
- **Rendering mode:** the toolbar at the top of the view has three buttons, **Standard** (the lit scene), **Wireframe** (the wireframe over the lit scene) and **Wireframe only** (the wireframe alone on an empty background). F1 cycles the same three modes and the toolbar follows it.
- **Sculpting:** Raise, Lower, Smooth, Flatten and Noise in the Tools group of the Terrain panel, with radius, strength and falloff. Hold the left button on the terrain. Ctrl+Z and Ctrl+Y undo and redo.
- **Tools:** the editor starts with no tool selected, so a click in the view changes nothing. Click a tool to select it, click the tool in use again, or press Escape, to put it down: no button is lit, the brush is not drawn, the wheel leaves the brush alone and a click or a drag does not edit. Escape does nothing while a dialog is open, a field is being edited or a stroke is going. Shift still smooths or erases, with a tool selected. The tool is not kept between runs; the size, strength and falloff of the brush are.
- **Trees:** Plant sows trees (radius, density, spacing, size, random turn), Erase deletes placed trees and clears the automatic forest under the brush. Holding Shift while planting erases.
- **Generate:** pick High mountains, Hills or Plateau, a seed, the map size (1 to 16 km) and the spacing (4 to 16 m), and press Generate. The Erosion and Rivers sections tune the erosion, the rivers and the lakes. A generation is one undo step.
- **Settings:** one scrolling list of collapsible groups, **Atmosphere** (time of day, animation, the look of the air: size of the Sun, its glow, haze, depth of the sky, bloom, sun rays and their softness, vignette and film grain, with a reset), **Rendering** (maximum FPS, shadow map size), **Camera** (speed), **Clouds** (see [Clouds](#clouds)), **Grass** and **God rays**. Clouds, grass and god rays each have an **Enabled** box: off, they are not computed at all. They act on the 3D view at once, and Infos in the Terrain panel only describes the map. The demo has no settings.
- **View distance:** there is none to set. The camera has no far plane, the ranges around the map and the open sea go on for 140 km and more, past which the sky takes over, and the haze of the atmosphere hides the far ground as it does the near. The shadows of the Sun reach 18 km, the trees keep their own distances and the grass its own setting in the Settings panel. An old settings file with a scene draw distance in it still loads; the value is ignored.
- **Vista:** what lies beyond the edge of the map is set in **Generate > Vista**: Mountains (the default), Hills, Flat, or Water, a sea that reaches the horizon. Each has a seed, a height, a scale, a roughness and a blend width, and Hills and Mountains a foot height above the water level. The edge of the map joins it smoothly, never cut square. With Water, **Generate** also lowers the map under the water near its sides, over the shore width, with a noisy coastline and rounded corners, and the depth sets the sea floor beyond, which sinks ever deeper with the distance until no light reaches it: under 1.2 km of water it is not drawn at all, and the far sea is a few coarse rings of plain water out to the horizon. The vista is saved in the `.rgterrain` file (a file without one, as the older files, shows Mountains) and follows its settings in the editor a moment after they stop moving, without generating the map again. Changing the type of an existing map only changes what lies beyond it: the lowering of its own sides needs Generate.
- **Water:** lakes and rivers are transparent and mirror the scene, in proportions that the Fresnel term sets from the angle of view. The surface of the water is drawn into a target of its own and does not hide the terrain: the lighting shades the bed under it as usual, then dims it by the depth of water above it with Beer-Lambert absorption per channel (red goes first), along the refracted view and Sun paths, and adds the light that the water scatters back, which is all that remains of a deep bed. A pass after the lighting then gives the water its colour: the bed seen through the waves, shifted by refraction (index 1.33) where the picture shows water there and not what stands in front of it, plus the mirror image by screen space reflection. A reflected ray is marched through the depth buffer and its hit refined. A ray that leaves the screen or finds nothing falls back to the sky of the atmosphere model, with its clouds taken from the picture where that direction is on screen. The Sun on the water is a column of glitter of its own, wider the farther the waves are, gone in the shade of the land and of the clouds. Seen from above the water shows its bed, at a grazing angle almost only the mirror. It shows only what is on screen: what hides behind the camera, behind a ridge or past the screen edge is not mirrored. The pass costs nothing when no water is drawn. The **Water** group of the Settings panel sets the absorption, the visibility depth, the colour of deep water, the refraction, and whether the scene is reflected with its steps, thickness, intensity and farthest distance.
- **Layout rule:** every setting puts its label on the left and its control on the right, in one column per group, as `label` and the helpers beside it in `src/editor/ui/panels.rs` do. A new control follows it.
- **Files:** File > New (a flat map of the size and spacing that you choose), Open, Save and Save As, as `.rgterrain` files. The editor asks before it discards unsaved changes.

## Settings file

The editor keeps its settings between runs in `%APPDATA%\Rustgine\settings.ini`: the Settings panel, the panels shown, the brush, the window placement and the Dear ImGui dock layout. It is read at start and written when the editor closes, and a moment after a change in case it crashes. A value that is missing, unreadable or out of range falls back to its default or its range, and a file that is not text is kept as `settings.ini.bak`. View > Reset layout and View > Reset all settings put things back. `RG_SETTINGS=none` ignores the file, `RG_SETTINGS=<path>` uses another one, and `--capture`, `RG_MEASURE` and `--runtime` neither read nor write it. A new setting is one more line in `visit` in `src/editor/persist.rs`.

## Default map, demo and rendering notes

The editor and `--runtime` both start on the same default map: a perfectly flat, dry 2 km × 2 km plain (256 × 256 cells, 7.8125 m apart) without automatic forest. The camera stands at its southern end, 40 m above the ground, looking north at the sky, the clouds and the mountain ranges that rise beyond the map. The editor opens a 1920 × 1200 window, shrunk to fit the screen if it is larger, and `--runtime` a 1280 × 720 one. A generated map comes with depth-colored water and instanced conifer stands. Close trees use branch meshes and distant trees use camera-facing silhouettes.

Cliffs use triplanar limestone and shale with filtered detail normals. Sheltered gullies retain snow and loose scree collects below steep rock. Terrain textures use full mip chains and 16× anisotropic filtering. Distant stands blend into canopy cover as individual crowns shrink below a few pixels.

Run `cargo run --release --locked -- --runtime` for the fly-through of the default map. To capture the same viewpoint and animation time, run `cargo run --release --locked -- --runtime --time 0 --capture target/default-map.ppm`.

In the **God rays** group of the Settings panel, adjust **Radial samples** to resolve finer shafts and **Edge refinement** to smooth them near silhouettes. Set radial samples to zero to turn off god rays. Reset restores 12 radial samples and 5 edge refinement steps.

## Clouds

The sky has two layers of clouds. Each one has a **shape**, a **base altitude** above sea level (200 m to 12 km), a **thickness**, a **cover**, a **density**, a **size** and a **detail**, and can be shown or hidden. The nearer layer stands in front, so they look right from below, from between them and from above. The settings are in the **Clouds** group of the Settings panel, apply at once and are kept between runs.

**Cloud type** fills both layers from a preset; it reads *Custom* once anything in a layer differs.

| Preset | Shape | Base | Thickness |
| --- | --- | --- | --- |
| Fair cumulus (default) | heaps | 1500 m | 1800 m |
| Tall cumulus | heaps | 1200 m | 3800 m |
| Cumulonimbus | towers | 1000 m | 10000 m |
| Stratus | sheet | 1100 m | 600 m |
| Stratocumulus | sheet | 1200 m | 700 m |
| Altocumulus | puffs | 4000 m | 500 m |
| Cirrocumulus | puffs | 7500 m | 300 m |
| Cirrus | streaks | 8500 m | 900 m |
| Cirrostratus | streaks | 7000 m | 1200 m |
| Mixed sky | heaps and streaks | 1500 m and 8500 m | 1800 m and 900 m |

The shapes, in `shaders/clouds.hlsli`:

- **Heaps** (cumulus): a flat base and domed, eroded tops, from one 64³ noise.
- **Towers** (cumulonimbus): towers stand in some cells of a grid as wide as the size of the layer, with lower turrets on their flanks, and spread into an anvil that the wind draws out. The march skips the air between them.
- **Sheet** (stratus, stratocumulus): a nearly even layer, deeper and heavier in places; the detail lays rolls across the wind.
- **Puffs** (altocumulus, cirrocumulus): small cells gathered in patches.
- **Streaks** (cirrus, cirrostratus): one thin shell, noise stretched and bent along the wind, translucent, with the halo of ice at 22° from the Sun. It takes a few samples per pixel.

For the whole sky: **wind** speed and direction (the clouds drift, and it draws out cirrus and anvils), **seed** (another sky of the same kind, with a random button), **silver lining**, **ambient light**, **base darkening** and **scattering**. Under **Quality** are the sky resolution and the three sample counts; lighting or shadow samples at zero skip that work.

The ground shadows add up both layers, and streaks shade very little. The haze, the god rays, the water and the Sun's disk read the composited sky; seen from above, the clouds also stand in front of the water. From above the lowest base, the march of the sky stops at the depth of the land, at the resolution of the sky, so that looking down costs no more than looking up. The constants of the shader are built in `src/clouds.rs`.

The Sun's disk is hundreds of times as bright as a cloud, so it goes away much faster than what else lies behind one (`sunBeam` in `shaders/lighting.hlsli`): a thin veil leaves it whole, a thick cloud hides it, and its star and bloom follow. The glitter on the water goes by the cloud shadows the same way, and past their 12 km reach by their average. Right at the horizon, where far clouds dissolve into the haze, the Sun can still show.

`RG_CLOUDS=<preset>`, with dashes for spaces (`RG_CLOUDS=Mixed-sky`), starts a measurement or a capture with that sky.

## Source layout

- `src/main.rs`, `cli.rs`, `window.rs`, `window_input.rs`: the entry point, the command line and the window, shared by both modes.
- `src/interface.rs`: the Dear ImGui context and the window input that feeds it. Only the editor draws with it.
- `src/runtime.rs`: the fly-through demo (`--runtime`).
- `src/editor/`: the terrain editor. `ui/` holds the panels and menus, `tools/` the brushes, picking and undo history, and `map_file.rs` the `.rgterrain` format. The editor depends on the engine; the engine never depends on it.
- `src/renderer/`, `pipeline.rs`, `gpu.rs`, `display.rs`, `capture.rs`, `scene.rs`, `camera.rs`, `grass/`: the engine, which both modes draw with.
- `src/player.rs`: the walking, falling and jumping of the Play mode.
- `src/terrain/`: the world. The map, the trees on it, the generator that the water derives from, the camera floor, and the terrain on the GPU.

## Measuring

To time the passes of the editor on a generated map, set `RG_MEASURE=1`, `RG_SIDE_KM` and `RG_STEP_M`, and run the release build. It prints the generation, file and upload times, the video memory, and the mean and 95th percentile of each pass for a wide view, a low view, a fly-through and a brush stroke. `RG_SCENARIOS` picks `all`, `still`, `stroke`, `plant` (sowing trees) or `play` (standing in Play mode), and `RG_POSE=low` with `RG_SCENARIOS=none` and `--capture` saves a picture of the generated map. `RG_MEASURE_MAX=1` maximises the window. The GPU is waited for after every frame, so the frame times are the CPU and the GPU added up. `RG_SEED`, `RG_PRESET` (`hills`), `RG_VISTA` (`kind,seed,height,scale,roughness,blend,foot,depth,shore`, kind being `mountains`, `hills`, `flat` or `water`), `RG_FLATMAP` and `RG_LOAD=file.rgterrain` choose the map; `RG_CAM=x,z,height,yaw,pitch` and `RG_TIME` (minutes of the day) the view of the still phases and of a capture; `RG_WATER=absorption,visibility,refraction,reflect` the water, and `RG_LOOK=sun_size,sun_glow,haze,sky_depth,cloud_cover,bloom,sun_rays,vignette,grain,ray_softness` the look of the air (the first values given are enough), and `RG_OFF=clouds,god_rays,grass` turns effects off, and `RG_CLOUDS` picks a sky (see [Clouds](#clouds)). The report also gives the time of each stage of the generation (`GEN_STAGE`) and the CPU time of the interface (`ui_mean`). With `--capture`, the picture of the map as the phases left it is saved at the end, and `RG_FLY_SHOT=frame:path` saves one of the frame of the fly-through (with `--capture`, the animation is frozen, so two runs give the same picture). The far shadow cascades are drawn every other frame while the camera moves; `RG_SHADOWS_EVERY_FRAME=1` draws them every frame, as before.

## Features at a glance

- PBR Rendering
- HDR Rendering
- Deferred Rendering
- GPU terrain
- GPU grass
- Four cascaded shadow maps for terrain and conifers
- Rayleigh scattering and altitude-dependent valley haze, which fades distant terrain and clouds into the colour of the sky at the horizon
- Two layers of raymarched clouds, from cumulus to cumulonimbus and cirrus, with moving shadows on land and water
- ImGUI integration for debug operations

## Other documents

- [Performance measurements](PERFORMANCE.md)
- [Code review](CODE_REVIEW.md)
- [Atmosphere look: plan and results](ATMOSPHERE_PLAN.md)
- [Engine plan](../ENGINE_PLAN.md)
- [Working on the editor in parallel](../PARALLEL_WORK.md)
- [Multi-agent development workflow](../MULTI_AGENT_WORKFLOW.md)
