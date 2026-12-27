# Trees

The tree editor makes conifers from a list of parameters. It lives in the [Asset Library](EDITOR.md#asset-library-uilibraryrs), shows the tree in a preview, and exports it as `.usdz`. That file is all it makes: neither biomes nor maps refer to a tree of the editor. To grow one in a forest, import the export as a model and add the model to a biome ([BIOMES](BIOMES.md)).

## Generation (`src/trees/`)

CPU only, no Direct3D; the same data feeds the preview and the export.

| File | Holds |
|---|---|
| `params.rs` | `ConiferParams`, `PRESETS` (Pine, Spruce, Fir, Larch) and `visit`, the only list of the parameters: name, field and range |
| `model.rs` | `generate(&ConiferParams, Detail) -> TreeMesh` |
| `texture.rs` | `Materials` (the colour and normal pictures of a spray of needles and of the bark of the trunk and of the branches, their roughness); `Random` (splitmix64) |
| `bark.rs` | `Bark`: the pictures of a bark, and `Assigned`, those of the library material that a tree wears ([Bark](#bark)) |
| `usd.rs`, `zip.rs` | The `.usdz` package |
| `file.rs` | The `.tree.toml` file: the parameters of the tree |
| `view.rs` | How the preview looks at the tree: `OrbitCamera`, `ViewSettings`, `ViewMode` |

**Determinism:** the parameters, seed included, decide the mesh and nothing else.

**The mesh** (`TreeMesh`): vertices with position, normal, UV and an `occlusion` factor (1 in the open, less deep in the crown, standing for the shade of the foliage); triangle indices, bark first (the trunk, then the branches from `branch_start`), then needles from `needle_start`; the `skeleton` as lines. Y is up, the foot of the trunk is the origin, units are metres. On the bark, `u` turns around the branch and `v` runs along it, one tile every 1.5 m, divided by the tiling of its material (`TreeMesh::tile_bark`).

**How it grows:** the trunk is a tube along a slightly bent line, wider at its foot (`flare`) and narrowing (`taper`). Whorls of branches stand from `crown_start` to the tip; a branch is a tube whose direction starts at `branch_angle_deg`, bends down by `droop` and turns up at its end. Its length follows `crown_shape` (profile of the crown) and `branch_length` (the longest, as a fraction of the height). On each side of a branch hang `sprays` needle sprays, and one more ends the branch. A spray is two cards that open like a book; the card normals follow the outline of the crown, so the foliage is lit as a mass. A leader of three sprays tops the trunk.

**Pictures:** the needles are drawn from `tone`, and the bark that the program grows from `bark_tone` (from dark brown to orange) and `bark_furrows`; they are only remade when one of them, or a material of the tree, changes. The needle picture is 128 × 256 with straight alpha; the grown bark pictures are 512 × 512 and tile both ways.

## Bark

The trunk and the branches each wear a [library material](MATERIALS.md) (`trunk_material`, `branch_material`), or, without one, the bark that the program grows. `bark_tone` and `bark_furrows` belong to that grown bark: they come with the preset and the file, and the panel has no control for them. A preset keeps the materials of the tree.

Of a material, the bark takes the colour texture times its colour, the normal map with its strength and green direction baked in, the mean of its roughness and its tiling. Metalness, cutoff and double-sidedness do not apply. The pictures are read from the files of the content folder, at 1024 pixels across at most. A material that is gone leaves the grown bark. The colour and the relief show in the preview and the export. A saved change of a material or of one of its textures is followed at once by the preview; a file that was exported before keeps what it had.

**Adding a parameter:** the field in `ConiferParams`, its line in `visit` (which gives the range, the clamping and the key of the files) and its value in every preset; the use in `model.rs` or `texture.rs`; the control in `editor/ui/tree_panel.rs` (same range), unless it is only of the grown bark; this page. Old `.rgterrain` files hold a tree as 20 numbers ([TERRAIN](TERRAIN.md)), which are read past: adding a parameter leaves them alone.

## Levels of detail

Every level makes the same random draws, so it is the same tree, with the same skeleton.

| Level | Mesh | Triangles (Pine to Spruce presets) |
|---|---|---|
| LOD 0 | Everything | 7 600 to 22 000 |
| LOD 1 | Fewer sides and rings in the tubes, one spray in two, larger | 3 000 to 9 400 |
| LOD 2 | Fewer still, one spray in three, each a single tilted card | 1 300 to 4 100 |

The **Level of detail** drop-down of the preview toolbar shows any of the three. There is no billboard, and no setting of distances: an imported model gets those of [its levels](MODELS.md#the-levels-of-a-model-modelslodsrs).

## Export (`.usdz`)

**Export .usdz...** at the bottom of the Tree panel, with no settings. The package is a zip without compression, each file starting on a multiple of 64 bytes: `tree.usda` first, then `textures/*.png`.

* **Scene:** `Tree`, an `Xform` with the variant set `lod` (`lod0`, `lod1`, `lod2`, `lod0` selected); the meshes `Bark` (or `Trunk` and `Branches`, when they wear different materials) and `Foliage`, with normals, `primvars:st` and `primvars:occlusion`. The foliage is double-sided. Y is up and the units are metres. The importer reads the variants as the three levels of the model.
* **Materials:** `UsdPreviewSurface`. Bark, one material for each of its meshes, has colour, normal and roughness maps; needles have colour and normal maps, cut out by the alpha (`opacityThreshold` 0.5).

The file is written beside its place first, then renamed, so a failure keeps the old one.

## Saved trees

A tree of the library is one `Name.tree.toml` file of the [content folder](CONTENT.md) (`trees/file.rs`, `editor/asset_folder.rs`): `version = 1`, then a key per parameter (those of `ConiferParams::visit`), and `trunk_material` and `branch_material`, the identities of the library materials of the bark, absent without one. A value that the file lacks is that of the default tree of the editor (the Pine preset); values are clamped to their range. The `id` and the distances of the levels of detail (`lod0_end_m`, `lod1_end_m`, `lod2_end_m`, `billboard_end_m`) that earlier files hold are read past, and dropped when the tree is saved.

## Preview

Drawn by the GPU: `renderer/preview/tree.rs` and `shaders/tree_preview.hlsl`, with the camera, the sky and the ground that the preview of the models shares (`renderer/preview.rs`, `shaders/preview.hlsli`, `shaders/preview_sky.hlsl`). `editor/tree_editor.rs` holds what it shows and gives the renderer a `TreePreview` (size in pixels, mesh and its `serial`, pictures of the needles and of the bark, camera, view settings), which `Renderer::draw_editor` takes in its `EditorFrame`.

* **Targets:** colour and depth of the size of the panel at 4 samples a pixel, resolved into an RGBA8 picture that the overlay draws as `Texture::Preview`, like the icons (in the colours of the style), so HDR needs no special case. They are remade, after an `idle`, when the panel changes size. The picture is drawn again every frame.
* **Mesh and textures:** vertices, indices, the segments of the skeleton and the pictures (the needle card, then the colour and normal of the bark of the trunk and of the branches; the bark ones with smaller levels) go to buffers and textures of their own when `serial` changes, after an `idle`.
* **Lit:** the cards are alpha-tested against their picture; the bark takes its colour and its relief from the two bark textures. The tree is shaded once a sample (`sample` inputs), which smooths the edges that the test cuts. Light is one Sun (a fixed direction, 140° of azimuth and 42° of elevation, that the preview does not let move) and a sky ambient, scaled by `occlusion`; foliage is lit with a wrap so that light passes through needles. The colours are tone mapped in the shader, and gamma 2 stands for sRGB.
* **Background:** one triangle over the picture. The ground is not geometry: each pixel above the horizon line meets the plane `y = 0`, with a soft shadow of the crown and haze with distance.
* **Modes:** Lit, Wireframe (dimmed lit image, then the triangles again in wireframe with a small depth bias), Skeleton (each segment a quad of constant width on screen).
* **Controls:** over the picture, the middle button turns the camera, Shift + middle button slides it with its target, the wheel goes toward the target and stops on it, as with the [Orbit camera](EDITOR.md#camera-and-viewport) of the scene, and F frames the tree. The camera stays above the ground. The toolbar over the picture, which goes on to another row when the panel is narrow, holds the three modes (Lit, Wireframe, Skeleton), the Level of detail drop-down, the Ground and Turntable toggles and the Frame the tree button. The two labels over the picture give the controls and the facts of the mesh (triangles, cards, height, width).

## The panels (`editor/ui/`)

| Panel | File | Holds |
|---|---|---|
| Preview (centre) | `tree_preview.rs` | The picture, the two labels over it, the toolbar above it |
| Tree (right) | `tree_panel.rs` | Species (presets, seed), Trunk (with its material), Branches (with their material), Foliage, the **Export .usdz...** button |

The status bar shows the tree (height, width, triangles, seed).

## Limits

* Preview: the shadow on the ground is a soft oval, not the silhouette of the tree; the ground is a checkerboard with squares of 1 m; the crown has no self-shadowing beyond `occlusion`; the roughness map is not used. The card picture has no smaller levels, so distant foliage can shimmer while the tree turns.
* The pictures are remade on the CPU while a slider moves: about 60 ms for the needles and bark (release build).
* The library has no thumbnails.

## Planned

Thumbnails in the library; broadleaf trees; wind.
