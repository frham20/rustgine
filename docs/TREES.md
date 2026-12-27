# Trees

The tree editor makes conifers from a list of parameters. It lives in the [Asset Library](EDITOR.md#asset-library-uilibraryrs), shows the tree in a preview, and exports it as `.usdz`. The forest of the map grows the tree that the editor sends to it.

## Generation (`src/trees/`)

CPU only, no Direct3D; the same data feeds the preview and the export.

| File | Holds |
|---|---|
| `params.rs` | `ConiferParams`, `PRESETS` (Pine, Spruce, Fir, Larch) and `visit`, the only list of the parameters: name, field and range |
| `map_model.rs` | `map_model`: the model of the forest of the map ([On the map](#on-the-map)); `billboard_view`: its billboard, for the preview |
| `model.rs` | `generate(&ConiferParams, Detail) -> TreeMesh` |
| `texture.rs` | `Materials` (the colour and normal pictures of a spray of needles and of the bark of the trunk and of the branches, their roughness); `Random` (splitmix64) |
| `bark.rs` | `Bark`: the pictures of a bark, and `Assigned`, those of the library material that a tree wears ([Bark](#bark)) |
| `billboard.rs` | `billboard(&TreeMesh, &Materials)`, the two crossed cards of the export and their picture |
| `usd.rs`, `zip.rs` | The `.usdz` package |
| `file.rs` | The `.tree.toml` file (`Tree`: the parameters and the distances of the levels of detail) |
| `lod.rs` | `LodDistances`: how far each level of detail of a tree is drawn, with their ranges and their order |
| `view.rs` | How the preview looks at the tree: `OrbitCamera`, `ViewSettings`, `ViewMode` |

**Determinism:** the parameters, seed included, decide the mesh and nothing else.

**The mesh** (`TreeMesh`): vertices with position, normal, UV and an `occlusion` factor (1 in the open, less deep in the crown, standing for the shade of the foliage); triangle indices, bark first (the trunk, then the branches from `branch_start`), then needles from `needle_start`; the `skeleton` as lines. Y is up, the foot of the trunk is the origin, units are metres. On the bark, `u` turns around the branch and `v` runs along it, one tile every 1.5 m, divided by the tiling of its material (`TreeMesh::tile_bark`).

**How it grows:** the trunk is a tube along a slightly bent line, wider at its foot (`flare`) and narrowing (`taper`). Whorls of branches stand from `crown_start` to the tip; a branch is a tube whose direction starts at `branch_angle_deg`, bends down by `droop` and turns up at its end. Its length follows `crown_shape` (profile of the crown) and `branch_length` (the longest, as a fraction of the height). On each side of a branch hang `sprays` needle sprays, and one more ends the branch. A spray is two cards that open like a book; the card normals follow the outline of the crown, so the foliage is lit as a mass. A leader of three sprays tops the trunk.

**Pictures:** the needles are drawn from `tone`, and the bark that the program grows from `bark_tone` (from dark brown to orange) and `bark_furrows`; they are only remade when one of them, or a material of the tree, changes. The needle picture is 128 × 256 with straight alpha; the grown bark pictures are 512 × 512 and tile both ways.

## Bark

The trunk and the branches each wear a [library material](MATERIALS.md) (`trunk_material`, `branch_material`), or, without one, the bark that the program grows. `bark_tone` and `bark_furrows` belong to that grown bark: they come with the preset and the file, and the panel has no control for them. A preset keeps the materials of the tree.

Of a material, the bark takes the colour texture times its colour, the normal map with its strength and green direction baked in, the mean of its roughness and its tiling. Metalness, cutoff and double-sidedness do not apply. The pictures are read from the files of the content folder, at 1024 pixels across at most. A material that is gone leaves the grown bark. The colour and the relief show in the preview, the export and the forest, whose billboard is drawn with them. A saved change of a material or of one of its textures is followed at once by the preview and by the forest, which grows its trees again.

**Adding a parameter:** the field in `ConiferParams`, its line in `visit` (which gives the range, the clamping and the key of the files) and its value in every preset; the use in `model.rs` or `texture.rs`; the control in `editor/ui/tree_panel.rs` (same range), unless it is only of the grown bark; this page. A number that is kept in files by position (`.rgterrain`, [TERRAIN](TERRAIN.md)) changes their length: `visit` is only for what grows the tree, and the distances of the levels of detail are kept apart (`LodDistances::visit`) so that they neither regrow the tree nor change those files.

## Levels of detail

Every level makes the same random draws, so it is the same tree, with the same skeleton.

| Level | Mesh | Triangles (Pine to Spruce presets) |
|---|---|---|
| LOD 0 | Everything | 7 600 to 22 000 |
| LOD 1 | Fewer sides and rings in the tubes, one spray in two, larger | 3 000 to 9 400 |
| LOD 2 | Fewer still, one spray in three, each a single tilted card | 1 300 to 4 100 |
| Billboard | One quad turned to the camera, with views of LOD 0 ([MODELS](MODELS.md#billboards-modelsimpostorrs)) | 2 |

The atlas of the billboard is 2048 × 1024 (16 sides × 4 heights), drawn on the CPU from the LOD 0 mesh with the shade of `occlusion` baked into the colours (the one the needle cards of the forest wear). A second picture of the same layout holds the normals of the tree and the share of the light from above that reaches each texel ([MODELS](MODELS.md#billboards-modelsimpostorrs)). The **Level of detail** drop-down of the preview toolbar shows any of the four; the billboard turns to the camera of the preview as it does on the map.

## Export (`.usdz`)

**Export .usdz...** in the Export panel. The package is a zip without compression, each file starting on a multiple of 64 bytes: `tree.usda` first, then `textures/*.png`.

* **Scene:** `Tree`, an `Xform` with the variant set `lod` (`lod0`, `lod1`, `lod2`, `billboard`, `lod0` selected); the meshes `Bark` (or `Trunk` and `Branches`, when they wear different materials) and `Foliage`, or `Card`, with normals, `primvars:st` and `primvars:occlusion`. The foliage is double-sided.
* **Materials:** `UsdPreviewSurface`. Bark, one material for each of its meshes, has colour, normal and roughness maps; needles have colour and normal maps, cut out by the alpha (`opacityThreshold` 0.5); each billboard has its picture.
* **Billboard:** a `.usdz` file cannot say that a quad turns to the camera, so the export keeps two crossed cards with a 1024 × 1024 picture, one side of the tree in each half (`billboard.rs`).
* **Settings** (kept with the editor's settings): up axis Y or Z, metres or centimetres, LOD 1, LOD 2 and billboard in or out, 1 to 16 variations. With more than one, the root is `Trees` with `Tree1`, `Tree2`, … side by side along X, each grown from the next seed.

The file is written beside its place first, then renamed, so a failure keeps the old one.

## Saved trees

A tree of the library is one `Name.tree.toml` file of the [content folder](CONTENT.md) (`trees/file.rs`, `editor/asset_folder.rs`): `version = 1`, the `id` that biomes and maps name it by (16 hexadecimal digits; a file without one gets one when the library reads it, and so does a copy of a file, the one that comes later by name), then a key per parameter (those of `ConiferParams::visit`) one per distance of the levels of detail (`lod0_end_m`, `lod1_end_m`, `lod2_end_m`, `billboard_end_m`), and `trunk_material` and `branch_material`, the identities of the library materials of the bark, absent without one. A value that the file lacks is that of the default tree of the editor (the Pine preset) or the default distance; values are clamped to their range and the distances put in order.

## Preview

Drawn by the GPU: `renderer/preview/tree.rs` and `shaders/tree_preview.hlsl`, with the camera, the sky and the ground that the preview of the models shares (`renderer/preview.rs`, `shaders/preview.hlsli`, `shaders/preview_sky.hlsl`). `editor/tree_editor.rs` holds what it shows and gives the renderer a `TreePreview` (size in pixels, mesh and its `serial`, pictures of the cards and of the bark, camera, view settings), which `Renderer::draw_editor` takes in its `EditorFrame`.

* **Targets:** colour and depth of the size of the panel at 4 samples a pixel, resolved into an RGBA8 picture that the overlay draws as `Texture::Preview`, like the icons (in the colours of the style), so HDR needs no special case. They are remade, after an `idle`, when the panel changes size. The picture is drawn again every frame.
* **Mesh and textures:** vertices, indices, the segments of the skeleton and the pictures (needle cards or the colours of the billboard atlas, then the colour and normal of the bark of the trunk and of the branches, or the light of the atlas; the bark ones with smaller levels) go to buffers and textures of their own when `serial` changes, after an `idle`.
* **Lit:** the cards are alpha-tested against their picture; the bark takes its colour and its relief from the two bark textures. The tree is shaded once a sample (`sample` inputs), which smooths the edges that the test cuts. Light is one Sun (a fixed direction, 140° of azimuth and 42° of elevation, that the preview does not let move) and a sky ambient, scaled by `occlusion`; foliage is lit with a wrap so that light passes through needles. The colours are tone mapped in the shader, and gamma 2 stands for sRGB.
* **Background:** one triangle over the picture. The ground is not geometry: each pixel above the horizon line meets the plane `y = 0`, with a soft shadow of the crown and haze with distance.
* **Modes:** Lit, Wireframe (dimmed lit image, then the triangles again in wireframe with a small depth bias), Skeleton (each segment a quad of constant width on screen).
* **Controls:** over the picture, the middle button turns the camera, Shift + middle button slides it with its target, the wheel goes toward the target and stops on it, as with the [Orbit camera](EDITOR.md#camera-and-viewport) of the scene, and F frames the tree. The camera stays above the ground. The toolbar over the picture, which goes on to another row when the panel is narrow, holds the three modes (Lit, Wireframe, Skeleton), the Level of detail drop-down, the Ground and Turntable toggles and the Frame the tree button. The two labels over the picture give the controls and the facts of the mesh (triangles, cards, height, width).

## The panels (`editor/ui/`)

| Panel | File | Holds |
|---|---|---|
| Preview (centre) | `tree_preview.rs` | The picture, the two labels over it, the toolbar above it |
| Tree (right) | `tree_panel.rs` | Species (presets, seed), On the map, Trunk (with its material), Branches (with their material), Foliage, Level of detail |
| Export (right, behind Tree) | `tree_export.rs` | Export USDZ |

The status bar shows the tree (height, width, triangles, seed).

## Limits

* Preview: the shadow on the ground is a soft oval, not the silhouette of the tree; the ground is a checkerboard with squares of 1 m; the crown has no self-shadowing beyond `occlusion`; the roughness map is not used. The card picture has no smaller levels, so distant foliage can shimmer while the tree turns.
* The billboard cards of an export are flat: a viewer lights each as a plane, and one can shade the other.
* The pictures are remade on the CPU while a slider moves: about 60 ms for the needles and bark, and a few hundred milliseconds more while the billboard is shown (release build).
* The library has no thumbnails.
* The billboard changes view at once, without a blend: going around a tree, its picture jumps every 22.5°, and going up, every 30°.

## On the map (`trees/map_model.rs`, `renderer/scenery/`)

The forest of the map grows the trees of the biomes of the layers of the ground ([BIOMES](BIOMES.md)), up to eight in each, which start with none: a map has no forest until a tree of the tree editor is put in the biome of a layer. The Plant tool has nothing to plant while no biome has a tree (its Tree row says so). The group **On the map** of the Tree panel has the button **Use on the map**, which makes the open tree the tree of every biome that has trees, with the name that it has in the library (and marks the map as unsaved); if none has any, the biome of the bottom layer takes it, or a new "Forest" biome if that layer has none. The grass and the sowing of the biomes are kept. The map names the tree, so the button waits for the tree to be saved, and saving it again changes the map. In a biome that has models ([BIOMES](BIOMES.md)), they stay, and each conifer becomes that tree in its place. A tree that is dragged into the scene is planted, and joins a biome ([EDITOR](EDITOR.md#asset-library-uilibraryrs)). Other trees come from a biome file (Properties panel, Ground element, **Open biome...**). Generating a new relief keeps the ground and its biomes; Open and Undo bring back those of that map. The map file keeps them, only when the ground is not the default one ([TERRAIN](TERRAIN.md#map-files-editormap_textrs-editorheightsrs)).

The forest draws the whole chain of levels of the tree, and no tree is built by hand: every tree of a map comes from the tree editor (the parameters of a `ConiferParams`, `Pine`, `Spruce`, `Fir` and `Larch` being its presets, and the Pine its default when it starts). `map_model` builds from them a [model](MODELS.md) like those of the library, in metres with its foot at the origin: five levels, the materials **Trunk**, **Needles**, **Branches**, **Billboard** and **Far**, the picture of the needles and the atlas of the billboard, and for each vertex the shade inside the crown. The `Shading` of a material says which part of a conifer it is, which the shaders of the conifers read (`model_tree_vs`, `model_tree_ps`, `model_tree_shadow_ps` in `model.hlsl`), and the model keeps the height that it was grown at, by which each tree of the forest is scaled to its own. Its identity comes from the parameters. The trunk and the branches are one part, unless they wear different materials; a material of the library gives them its pictures, which the model holds. It is kept as an `.rgmodel` in the [cache](CONTENT.md#the-cache-cachers), from which the next runs read it. It is not in the model library, and only the forest draws it: an entity of the scene cannot be a conifer.

| Level | Mesh | For a tree whose distance to the camera is |
|---|---|---|
| 0 | `Detail::Full` (LOD 0 of the editor) | under 45 m |
| 1 | `Detail::Reduced` (LOD 1) | under 110 m |
| 2 | `Detail::Low` (LOD 2) | under 240 m |
| 3 | The billboard: one quad that turns to the camera and wears the view of the tree that the camera has, out of its atlas ([MODELS](MODELS.md#billboards-modelsimpostorrs)) | under 2 500 m (700 m in shadows) |
| 4 | One triangle that faces the camera, as wide as the tree is on average and of its mean colour, lit as a surface that faces up (a slant toward the camera made it dark whenever the sun stood behind the tree) | beyond |

**The distances belong to each tree** (`trees/lod.rs`, `LodDistances`, the **Level of detail** group of the Tree panel): the end of LOD 0 (45 m by default, 5 to 1 000), of LOD 1 (110 m, up to 2 000), of LOD 2 (240 m, up to 5 000) and of the billboard (2 500 m, up to 20 000), each at least 1 m past the one before (the sliders keep that order; files are put in order when they are read). They are saved in the `.tree.toml` file, and the biomes and maps that name the tree take them from there; a file without them has the defaults, which are what every tree had before. They do not change the mesh, so the tree is not grown again when they change. A preset does not change them; **Default distances** does. The preview is not drawn by distance (its drop-down picks a level), so it is not affected. In shadows the billboard of a tree ends at 700 m at most (`CARDS_SHADOW_END_M`, `renderer/scenery/mod.rs`), or sooner if its own end is sooner. The renderer hands each grove its tree's distances as root constants of its culling (`Landscape::set_distances`, from the biomes on screen, so a change shows at once without uploading anything: the culling is recorded again); there is no global setting of tree distances, and the draw distance of the grass in Settings is not involved. A long distance costs triangles: pushing LOD 0 to 600 m on a forest multiplies the shadow pass by twenty ([PERFORMANCE](PERFORMANCE.md)). The level is chosen for each tree, by its distance to the camera and not by the tile that it stands in (`forest_cull.hlsl`): see below, how the forest is culled. The culling keeps one list of trees and one draw per level and view (`LODS_PER_VIEW`, five). A level of the tree gets about 7 700, 3 000 and 1 300 triangles for the Pine, and up to 22 000, 9 400 and 4 100 for the Spruce. Every level stands as the tree does (same turn from its seed), so that a change of level does not turn it. The billboard is alpha-tested like the needles and takes the colour of the canopy as the tree shrinks on screen. Its view follows the turn of each tree; in the shadow pass it turns to the Sun instead and stands behind the trunk as the Sun sees it, so its shadow has the outline of the tree. The quad that the camera sees looks for its own shadow in front of the trunk, so that the other quad does not darken it. It takes its normal from the atlas, and the Sun is scaled by the share of the light that reaches each texel through the crown, for the needles that shade one another at the finer levels; where the tree takes the colour of the canopy, both give way to a surface that faces up and is not shaded.

Making the atlas of the billboard draws the tree 112 times on the CPU (64 views, and 48 to find what light reaches them), on all cores (about 1.5 s on 4 cores for the Pine). The atlas is part of the cached `.rgmodel`, not an asset. The first tree is grown at start-up. Afterwards `Growth` (`renderer/map_sync.rs`) grows the trees that a biome adds on other threads, one per tree, and keeps them by the bits of their parameters; the forest keeps what it shows until all of them are ready, and `load_map` waits for them. Trees that the biome no longer has are forgotten.

The cards of needles are cut out of the picture of a spray (the albedo and coverage of the preview's needles), the billboard out of its atlas: they are the colour maps of the **Needles** and **Billboard** materials, cut out below one half, and take their slots among the pictures of the models. Their levels are made as those of the cut-out pictures of any model (`models/picture.rs`), which scales the coverage of each level so that as many texels pass the cut as in the picture, or the foliage would thin out with distance. The pixel shaders discard the texels under the cut, in the shadow pass too, so the shadows of the trees follow the needles (the shadow pass of the trees has a pixel shader, which costs more than a depth-only pass). The colour of a needle card is the picture times the shade of its vertex.

The scenery keeps a `Grove` (`renderer/scenery/grove.rs`) for each tree of each biome of the ground: its own tiles, instance buffer, stands, counts, lists and draw commands, so that every tree is culled, anchored and drawn alike: four culling dispatches, one anchoring dispatch and, per view, one `ExecuteIndirect` for each material of each level (eight for a conifer: bark and needles at its first three levels, then the billboard and the triangle).

**How the forest is culled** (`forest_cull.hlsl`, `Landscape::prepare_forest_draws`, for the camera and each of the four cascades, the first time and each time that a view changes): `count_forest` has a group for each stand and view; it tests the box of the stand against the view (a stand out of view, or past the reach of the last cascade, costs nothing more), and for a stand that is in view each tree is tested against the view with a box of its own and given its level by its own distance to the camera (the curve of the Earth lowers it for the camera, as for the picture), the shadow caps and the tree's distances; the group counts the trees of each level. `scan_forest` turns the counts of the stands into the places where each starts in the list of its level. `scatter_forest` repeats the test and writes the index of each tree (its place in the instance buffer) into the list of its level. `parts_forest` then fills the draw command of each material of each level. Each view has a list of as many indices as the grove has trees, the levels one after another (a tree is in one level at most, so there is always room: 4 bytes a tree and a view, about 4 MB for 200 000 trees), and a command for each material of each level: one `DrawIndexedInstanced` of every tree that the view has at the level, which `model_tree_vs` reads through the list (`modelList`, `t14`, the command's root constant being where its level starts). The order is that of the stands and then of the trees in them, as it always was, so that the trees that tie in depth do not change from one frame to the next. The test of a tree uses a box as wide as its height and a margin of 28 m in height for the settling of the trees on the ground when the terrain is refined (the trees are not culled again when that happens), as the box of a stand always did. A tree is classed at its centre, half its height above its foot.

The stands and counts of a tree only cover the tiles where it grows, but a list has room for each tree of the grove: the eight trees of a biome take as much as the one tree that they share between them. `Landscape::set_trees` (called by `Stage::update_ground` and `load_map`, with the GPU idle) puts the models of the new conifers into `Models` (`Models::put`), lets go of those that left (`Models::remove`) and clears `last_view` so that culling is recorded again with the new parts; `Landscape::resow` makes the groves again from the biomes of the terrain.

## Planned

Thumbnails in the library; several species on one map, and the choice of one in the Plant tool; a tab to see a stand of the tree from afar; broadleaf trees; wind.
