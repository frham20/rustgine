# Features and their settings

Defaults are in brackets. The editor's controls are in `editor/ui/settings_panel.rs`, and `ui/atmosphere_group.rs` for the atmosphere, the clouds and the god rays that the map saves; "RG" names the measurement override (only with `RG_MEASURE`, see [PERFORMANCE.md](PERFORMANCE.md)). The runtime has no settings panel.

## Atmosphere and lens — `Atmosphere` (`atmosphere.rs`), `LookSettings`, `Animation` (`scene.rs`)

This group, the ground wind (speed 0 to 30 m/s (1) and direction, which carries particles), the place of the Sun, the clouds and the god rays are the atmosphere of the map: they are saved in the file of the map ([TERRAIN](TERRAIN.md#map-files-editormap_textrs-editorheightsrs)), a new map has the defaults, and Undo does not take them back. The editor keeps them in `TerrainMap::atmosphere` and gives them to the renderer when they change (`Renderer::set_atmosphere`). There is no time of day: the Sun stays where it is placed. `Animation` only holds the clocks of the wind.

Sun elevation -90 to 90 degrees above the horizon (53.4), Sun azimuth 0 to 360 degrees from +x toward +z, like the wind (212.1), Sun size 0.5 to 3 degrees of diameter (1), Sun glow 0 to 3 (1), haze 0 to 3 (1), sky depth 0 to 1 (0.7), bloom 0 to 1 (0.5), Sun rays 0 to 6 (0.5), ray softness 0 to 1 (0.6), vignette 0 to 1 (0.4), grain 0 to 1 (0.25), curvature 0 to 10 (1: the real Earth, 0: flat). RG: `RG_SUN`, `RG_LOOK`.

* Place of the Sun (`LookSettings::sun_direction`): "Reset atmosphere" leaves it alone. A map saved with a time of day opens with the Sun where that time put it (`atmosphere::binary::decode_timed`).
* Air (`atmosphere.hlsli`, `aerial.hlsli`): single-scattering Rayleigh with a low aerosol layer (aureole, valley haze); land and clouds fade to `horizonRadiance` so that no line appears. Ozone takes green out of a slanting Sun, and `twilight()` turns the haze to rose and removes what green is left: keep dusk orange, rose and blue.
* Sun disk (`deferred_ps`), 6-ray star (`sunRays` in `scene.hlsl`, only while the disk shows), bloom (`bloom.hlsl`).
* The disk and the glitter on water fade much faster behind cloud than the sky does (`sunBeam`: cube of the transmission).

## Clouds — `CloudSettings` (`clouds.rs`), `CloudQuality` (`scene.rs`), `clouds.hlsli`

Enabled (on; off skips the passes and shadows). Two layers, each: shown, shape, base 200 to 12 000 m above sea level, thickness 100 to 12 000 m, cover 0 to 1.5, density 0.1 to 3, size 1 to 60 km, detail 0 to 2. Sky: wind speed 0 to 80 m/s (12) and direction, seed, silver lining, ambient, base darkening, scattering. Quality: resolution 1/8, 1/4, 1/2, full (1/4); ray samples 12 to 128 (40); light samples 0 to 8 (4); shadow samples 0 to 48 (16). RG: `RG_CLOUDS`, `RG_OFF=clouds`.

| Shape | Look | Implementation |
|---|---|---|
| Heaps | cumulus, flat base, domed tops | volume march, 64³ noise |
| Towers | cumulonimbus with anvil | grid of towers as wide as the layer size; the march skips air |
| Sheet | stratus, stratocumulus | nearly even, rolls across the wind |
| Puffs | altocumulus, cirrocumulus | small cells in patches |
| Streaks | cirrus, cirrostratus, 22° halo | one thin shell, no march |

| Preset (`PRESETS`) | Shape, base/thickness m |
|---|---|
| Fair cumulus (default) | Heaps 1500/1800 |
| Tall cumulus | Heaps 1200/3800 |
| Cumulonimbus | Towers 1000/10000 |
| Stratus | Sheet 1100/600 |
| Stratocumulus | Sheet 1200/700 |
| Altocumulus | Puffs 4000/500 |
| Cirrocumulus | Puffs 7500/300 |
| Cirrus | Streaks 8500/900 |
| Cirrostratus | Streaks 7000/1200 |
| Mixed sky | Heaps + Streaks |

Editing a layer makes the preset read "Custom".

## Lights of the entities — `Frame::set_lights` (`scene.rs`), `entityLights` (`lighting.hlsli`)

Enabled (on; Settings › Lights, saved as `lights_enabled`; off sends none and costs nothing). Point and Spot components light the terrain, trees, grass and what lies under water: 32 at most per frame, the strongest in view; intensity 0 to 1 000 is the irradiance at 1 m in the Sun's unit, range 0.5 to 500 m, a spot's opening 5 to 170°. No shadows, and no light on the water surface, clouds or haze. In the editor view and in Play. RG: `RG_OFF=lights`, `RG_LIGHTS=count,range,intensity` (measurement). See [RENDERING](RENDERING.md#lights-of-the-entities).

## Particle effects — `vfx.rs`, `renderer/particles.rs`, `particles.hlsl`

Fire, smoke and sparks of the `Effect` components, moved, sorted and drawn by the GPU from `.vfx.toml` files: lit, shadowed, hazed and blown by the ground wind, with textures and flipbooks, a light of their own, force fields (`ForceField` components), effects that the logics of the game show (dust, downwash, crash), ribbons and solid debris, effects born where particles die, rain and snow and the ambiance of a biome around the camera, shadows of smoke and debris, and collision with the ground, the sea and what the view shows ([VFX](VFX.md)). Settings **Particles** › Enabled; `RG_OFF=particles`.

## Water — `WaterSettings` (`scene.rs`), `water.hlsl`, `water.hlsli`

Absorption 0 to 4 (1), visibility depth 1 to 80 m (14), deep colour, refraction 0 to 2 (1), reflect the scene (on), steps 4 to 96 (40), thickness 0.5 to 40 m (0.5), intensity 0 to 2 (1), farthest distance 100 to 20 000 m (8 000). RG: `RG_WATER`.

Transparent with depth colour, refraction (IOR 1.33), screen-space reflection with sky and cloud fallback, Sun glitter, foam on falling rivers. Only what is on screen is mirrored. A ray that touches nothing mirrors the sky, whatever it passed behind: the land, the plants and the models follow the same rule. A larger thickness stretches their outlines down the water. No cost without water in view.

## Grass — `GrassSettings` (`grass.rs`)

Enabled (on), draw distance 5 to 1 000 m (1 000), LOD ends (96, 224, 640, 1 000 m): quality settings, saved with the editor's settings. RG: `RG_OFF=grass`. What the grass looks like (density 0 to 500 % (100), height 10 to 300 % (100), colour, a material, and up to 4 plants in patches) is the `GrassLook` of the biome of each layer of the ground (`GrassSettings::looks`): see [BIOMES](BIOMES.md#grass).

## Ocean — `OceanSettings` (`ocean.rs`), `ocean_sim.hlsl`, `ocean.hlsli`

The waves of the sea of the **Water** vista, out to the horizon ([how](TERRAIN.md#the-open-sea-oceanrs-rendereroceanrs)): relief, light that follows their roughness, foam on the crests once the wind is up, surf and wet ground along the shore. The waves fade where the water is shallow, the camera stays above them, and vehicles and particles still meet the flat water level. Lakes and rivers are not changed. The group is in the Properties panel with the atmosphere and is saved in the map with it. Enabled (on; off, the sea is flat and the waves cost nothing), wind speed 1 to 28 m/s (6.5, waves of about 1.1 m), wind direction in degrees (250, where the waves go, from +x toward +z), swell 0 to 1 (0.3), choppiness 0 to 1.5 (1). RG: `RG_OCEAN=wind,direction,swell,choppiness`, `RG_OFF=ocean`.

## God rays — `GodRaySettings` (`scene.rs`), `god_rays.hlsl`

Enabled (on), intensity 0 to 3 (1), samples 0 to 96 (32). Beams of sunlight in the haze, up to 14 km: each view ray is marched at a quarter of the scene's size against the shadow cascades and the cloud shadow map, then the air that gets more of the Sun than the clouds let through on average brightens; the air in shadow is never darkened. They work with the Sun out of view. No pass runs with them off or the Sun at the horizon. RG: `RG_OFF=god_rays`.

## Upscaling — `UpscaleSettings` (`upscale.rs`), `renderer/upscaler.rs`, `renderer/fsr.rs`

AMD FidelityFX Super Resolution (FSR), in Settings > Rendering: Off (default), Native AA (1x), Quality (1.5x), Balanced (1.7x), Performance (2x), Ultra performance (3x), and a sharpness from 0 to 1 (0.5). The scene is drawn with that many fewer pixels along each side and FSR builds the picture from it over several frames, which also smooths its edges: the engine has no other anti-aliasing. The sharpness and the mode are kept with the editor's settings. RG: `RG_UPSCALE=off|native|quality|balanced|performance|ultra`, `RG_SHARPNESS`.

**The DLLs of AMD are not in the repository.** `tools/fetch_fsr.ps1` downloads the two signed ones of the FidelityFX SDK 2.4 (58 MB) into `.tooling/fsr/`, and the next build copies them beside the program. Without them the setting is greyed out, with the reason. AMD's DLL chooses the upscaler for the GPU: the analytical FSR 3.1.6 on any recent one, the machine-learning FSR 4 only on a Radeon RX 6000 or later. The panel shows which one runs.

**Limits.** The sway of the grass and of the trees and the waves of the water have no motion vectors, so FSR may soften or smear them in motion. A model that moves and is far enough to be drawn as a billboard has none either. The wireframe modes are upscaled like the rest.

## Depth of field — `DofSettings` (`dof.rs`), `renderer/dof.rs`, `dof.hlsl`

Enabled (off), near and far distance 0.3 to 20 000 m (5 and 100), transition 0 to 400 % (100), blur size 0.2 to 4 % of the view's height (1.2), aperture round or 5 to 8 blades (6), rotation 0 to 72°, quality 43, 71 or 106 samples (71). Settings › Depth of field, saved as `dof_*`. RG: `RG_DOF=on`, or near and far, then transition and blur (`5,100,100,1.2`); `RG_OFF=dof`.

What is nearer than the near distance or farther than the far one blurs into the shape of the aperture, which bright points show (bokeh); everything between the two is sharp. Distances are metres along the view. The blur comes in smoothly past each of them and is full, at the blur size, at the near distance divided by 1 + transition and at the far distance times it: at 100 %, at half the near distance and at twice the far one. At 0 % it starts at once. The sky is beyond the far distance. The panel keeps the near distance at or before the far one. The water counts at its surface. In the editor view and in Play, not in the test patch of the biome editor, the previews or the wireframe modes. A blurred Sun draws a fainter star. With upscaling on, it runs after FSR, at the size of the picture.

## Transparency — `TransparencySettings` (`scene.rs`), `renderer/transparency.rs`, `transparency.hlsl`

Settings › Transparency: **Enabled** (on; off draws the transparent materials opaque and frees their targets) and **Quality**: Low (weighted blend), Medium (8 layers), High (16 layers, the default), Ultra (32 layers). `RG_OFF=transparency`. How it is drawn and what it costs in memory: [RENDERING](RENDERING.md#transparency).

## Rendering, camera, HDR

Max FPS 15 to 1 000 (60), shadow map 512 to 4096 (2048), terrain detail 256 to 768 cells around the camera drawn whole (256; RG: `RG_DETAIL`), camera speed (from the map size), Fly or Orbit camera in the Viewport ([EDITOR](EDITOR.md#camera-and-viewport)), HDR interface white and scene white 80 to 480 nits, peak 200 to 10 000 nits, with a calibration window (`ui/hdr_panel.rs`). Rendering mode Standard, Wireframe, Wireframe only.

## Profiler — `profiler.rs`, `profiler/`, `renderer/timing.rs`, `editor/shell/profiler.rs`

A window of the editor with the times of the GPU and of the CPU and the memory, by frame and by zone; captures, a reference to compare with, and effects to try without. Its settings (the tab, the limit of a spike, what is turned off) are not saved. See [PROFILER](PROFILER.md).

## Editing and world

| Feature | Where | Page |
|---|---|---|
| Sculpt brushes, undo/redo | `editor/tools/` | [EDITOR](EDITOR.md) |
| Materials of the ground: one stack of layers with the same look and placement settings, and a brush for any of them; each layer has a terrain type (dirt, grass, rocks, snow, ice, asphalt, water), by which the Jeep and the Huey choose their effects | `terrain/ground.rs`, `terrain/footing.rs`, `terrain/paint.rs`, `renderer/ground.rs`, `editor/ui/ground_panel.rs` | [TERRAIN](TERRAIN.md#ground-materials-terraingroundrs-renderergroundrs-ground_stackhlsli) |
| Plant and erase models of the biomes by hand | `editor/tools/tree_tool.rs`, `terrain/trees.rs` | [EDITOR](EDITOR.md) |
| Roads: draw, connect, level ground under them | `roads/`, `editor/tools/spline_tool.rs` | [ROADS](ROADS.md) |
| Rivers: draw, connect, channel and water, width, depth and banks | `rivers/`, `editor/tools/spline_tool.rs` | [RIVERS](RIVERS.md) |
| Generate: presets, erosion, rivers, lakes | `terrain/generator/` | [TERRAIN](TERRAIN.md) |
| Ground up to 0.5 m between samples, and another spacing for the open map | `terrain/resample.rs`, `terrain/generator/detail.rs`, `editor/ui/panels.rs` `resolution` | [TERRAIN](TERRAIN.md) |
| Vista beyond the edge | `terrain/vista.rs`, `surroundings.rs` | [TERRAIN](TERRAIN.md) |
| Automatic forest of the models of the biomes | `renderer/scenery/`, `terrain/landforms.rs` | [TERRAIN](TERRAIN.md) |
| Undergrowth: low plants in colonies about 2 m apart, sown around the camera and drawn up to 120 m | `renderer/scenery/forest.rs` | [BIOMES](BIOMES.md#undergrowth) |
| New, Open, Save | `editor/map_file.rs`, `editor/map_text.rs`, `editor/heights.rs` | [TERRAIN](TERRAIN.md#map-files-editormap_textrs-editorheightsrs) |
| Play mode: a Jeep with independent suspensions and four-wheel drive, seen from around it or from the driver's seat (C); it is the Jeep logic, and wears the model of its entity, or of the one called `player`, and moves its bones; the trunks and the high rocks of the forest stop it, it climbs the low ones, and F3 shows what is solid | `vehicle.rs`, `vehicle/`, `collision.rs`, `models/tree.rs`, `models/rock.rs`, `logic/jeep.rs`, `editor/ui/play.rs` | [VEHICLE](VEHICLE.md), [EDITOR](EDITOR.md) |
| The biplane: a Super Stearman 450 flown with W/S (throttle), A/D (rudder) and the mouse (roll and pitch), from the cockpit or from behind, which starts again 500 m up, 2 s after hitting the ground or a tree; the Biplane logic | `airplane.rs`, `airplane/`, `logic/biplane.rs` | [AIRPLANE](AIRPLANE.md) |
| The Huey: a Bell UH-1H flown as an arcade helicopter, the mouse or the arrows tilting it, W/S its power and A/D its tail, from the cockpit or from behind, which a tree brings down; the Huey logic | `helicopter.rs`, `helicopter/`, `logic/huey.rs` | [HELICOPTER](HELICOPTER.md) |
| Game logic: code with an update per frame, registered in a table, given to an entity by a Logic component, with parameters tuned in Properties | `logic.rs`, `logic/`, `editor/ui/entity_panel.rs` | [LOGIC](LOGIC.md) |
| Entities: identity, unique names, hierarchy, transform, Camera, Light, Model, Logic, Effect and ForceField components; folders; their rows in the Scene panel and their Properties; Move, Rotate and Scale tools with gizmos, snap, World/Local axes and markers in the view, the range, cone, frustum and box of the selected component, hidden by what lies in front of them; the lights light the scene; View through a camera (button in Properties); Play from a camera with its lens; undo | `ecs/`, `editor/ui/scene_panel.rs`, `editor/ui/entity_panel.rs`, `editor/tools/transform_tool.rs`, `editor/tools/transform_gizmo.rs`, `editor/tools/markers.rs`, `editor/tools/history.rs` | [ENTITIES](ENTITIES.md) |
| Models: import from `.usd`, `.usda`, `.usdc` and `.usdz` with their levels of detail, materials and skeletons, levels made for the files that have none (`models/simplify.rs`), the library (`.model.toml` beside its USD file), a preview of each level, levels added and removed by hand (from a file of their own, simplified, a billboard or voxels) and the distances of the levels and of the end; selected in the view with a click. Drawn in batches with their levels, their distances and their shadows (`renderer/models/`, `model.hlsl`) | `models/` (`lods.rs`), `cache.rs`, `editor/model_library.rs`, `editor/model_view.rs`, `editor/ui/model_panel.rs`, `editor/ui/model_preview.rs`, `editor/tools/model_pick.rs`, `renderer/preview/model.rs` | [MODELS](MODELS.md) |
| Materials: PBR materials in the library (`.material.toml`) that refer to its textures for base colour, normal, roughness and metallic, colour, metal, roughness, specular, relief, tiling, cutout and two-sided; a preview on a sphere; the materials of an imported model go to the library with their textures and the model refers to them; for those whose names the library has, a dialog chooses one by one whether it is used or a new one is added under the name of the model | `materials/`, `editor/material_library.rs`, `editor/import_names.rs`, `editor/ui/material_panel.rs`, `editor/ui/material_preview.rs`, `renderer/models/materials.rs` | [MATERIALS](MATERIALS.md) |
| Textures: in the library (`.texture.toml` and a PNG or JPEG), with a type (colour, normal map, grayscale, packed channels), mip levels, a block compression chosen from the type and the alpha or by hand, and a preview of each level and channel | `textures/`, `editor/texture_library.rs`, `editor/texture_view.rs`, `editor/ui/texture_panel.rs`, `editor/ui/texture_preview.rs`, `renderer/models/textures.rs`, `renderer/preview/texture.rs` | [TEXTURES](TEXTURES.md) |
| Tree Editor, a window of its own: procedural conifers (Pine, Spruce, Fir, Larch) broadleaves (Birch, Maple) and shrubs (Juniper, Willow, Dogwood, Blueberry, Rose, Sumac), GPU preview | `trees/`, `renderer/preview/tree.rs`, `shaders/tree_preview.hlsl`, `editor/tree_editor.rs`, `editor/ui/tree_panel.rs`, `editor/ui/tree_preview.rs` | [TREES](TREES.md) |
| Tree textures, levels of detail | `trees/texture.rs`, `trees/model.rs` | [TREES](TREES.md#levels-of-detail) |
| Library materials on the bark of the trunk and of the branches of a tree, in the preview and the export | `trees/bark.rs`, `editor/ui/tree_panel.rs` | [TREES](TREES.md#bark) |
| Billboards of models (one quad with an atlas of views; **Type** of a generated level in the Model panel) | `models/impostor.rs`, `billboard.hlsli`, `cache.rs` | [MODELS](MODELS.md#billboards-modelsimpostorrs) |
| Voxel levels of detail of models (grid of cubes or of a count across, up and along, coverage, lighting), drawn as one box whose pixel shader walks the grid | `models/voxels.rs`, `voxels.hlsli`, `cache.rs` | [MODELS](MODELS.md#voxels-modelsvoxelsrs) |
| What is solid of a model: as found in its mesh, nothing, or capsules, boxes and its relief set by hand (Model panel, **Collision**), drawn over the preview | `models/solid.rs`, `collision.rs`, `editor/ui/model_panel.rs` | [MODELS](MODELS.md#what-is-solid-modelssolidrs-modelstreers-modelsrockrs) |
| Shadows of a model: whether it casts any, which its entities cannot override, and a LOD bias that draws them a number of levels of detail coarser than what is seen (Model panel, **Shadows**) | `models/model.rs`, `renderer/models/batches.rs`, `forest_cull.hlsl` | [MODELS](MODELS.md#the-levels-of-a-model-modelslodsrs) |
| Tree export to `.usdz` (Y up, metres, LOD 0 to 2) | `trees/usd.rs`, `trees/zip.rs`, `editor/ui/tree_panel.rs` | [TREES](TREES.md#export-usdz) |
| Biomes of the layers of the ground (`Ground::biomes`, `[[ground.biomes]]` of `.map.toml`, `.biome.toml`): the models of the forest (up to 8 a biome, by density, none by default), those of the undergrowth (up to 8, by cover), and the look of the grass | `biomes/`, `renderer/scenery/`, `editor/map_file.rs` | [BIOMES](BIOMES.md) |
| Asset Library: a window for the biomes, the models, the materials, the textures and the particle effects, the folders of the content folder on disk, which hold assets of any kind, with new, rename, duplicate, delete, drag between folders, search and the mark of what is not saved; assets dragged into the scene (an entity, the biome of a layer) | `editor/ui/library.rs`, `editor/ui/drop_asset.rs`, `editor/assets.rs`, `editor/asset_folder.rs`, `editor/asset_tree.rs`, `editor/shell/` | [EDITOR](EDITOR.md#asset-library-uilibraryrs) |
| Biome editor: the biomes of the library (`.biome.toml`) and the test patch, alive beside the scene | `editor/biome_editor.rs`, `editor/ui/biome_*.rs`, `biomes/preview.rs` | [BIOMES](BIOMES.md#the-biome-editor) |
| [MCP server](MCP.md): Claude Code and other clients of the Model Context Protocol read and edit the open map and the Asset Library, with pictures of the view. Settings › MCP server (on, port 47831), `RG_MCP` | `mcp.rs`, `mcp/`, `editor/mcp.rs`, `editor/mcp/`, `renderer/grab.rs` | [MCP](MCP.md) |
| [Content folder](CONTENT.md): the assets as TOML files in `content/` (`RG_CONTENT`), which a text editor can change and Git ignores; written with their comments kept. What another program changes shows on its own. Compressed textures and imported models are kept in a cache, and `--cook` fills it | `content.rs`, `text_file.rs`, `cache.rs`, `editor/model_adopt.rs`, `editor/watch.rs` | [CONTENT](CONTENT.md) |
