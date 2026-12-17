# Trees

The tree editor makes conifers from a list of parameters. It lives in the **Trees** workspace of the editor, shows the tree in a preview, keeps a library of saved trees and exports them as `.usdz`. The use of the generated tree on the map is planned and not built yet.

## Generation (`src/trees/`)

CPU only, no Direct3D; the same data feeds the preview and the export.

| File | Holds |
|---|---|
| `params.rs` | `ConiferParams`, `PRESETS` (Pine, Spruce, Fir, Larch) and `visit`, the only list of the parameters: name, field and range |
| `model.rs` | `generate(&ConiferParams, Detail) -> TreeMesh` |
| `texture.rs` | `Materials` (the colour and normal pictures of a spray of needles and of the bark, the roughness of the bark); `Random` (splitmix64) |
| `billboard.rs` | `billboard(&TreeMesh, &Materials)`, the two crossed cards and their picture |
| `usd.rs`, `zip.rs` | The `.usdz` package |
| `file.rs` | The `.rgtree` file |
| `view.rs` | How the preview looks at the tree: `OrbitCamera`, `ViewSettings`, `ViewMode` |

**Determinism:** the parameters, seed included, decide the mesh and nothing else.

**The mesh** (`TreeMesh`): vertices with position, normal, UV and an `occlusion` factor (1 in the open, less deep in the crown, standing for the shade of the foliage); triangle indices, bark first, then needles from `needle_start`; the `skeleton` as lines. Y is up, the foot of the trunk is the origin, units are metres. On the bark, `u` turns around the branch and `v` runs along it, one tile every 1.5 m.

**How it grows:** the trunk is a tube along a slightly bent line, wider at its foot (`flare`) and narrowing (`taper`). Whorls of branches stand from `crown_start` to the tip; a branch is a tube whose direction starts at `branch_angle_deg`, bends down by `droop` and turns up at its end. Its length follows `crown_shape` (profile of the crown) and `branch_length` (the longest, as a fraction of the height). On each side of a branch hang `sprays` needle sprays, and one more ends the branch. A spray is two cards that open like a book; the card normals follow the outline of the crown, so the foliage is lit as a mass. A leader of three sprays tops the trunk.

**Materials:** drawn from `tone` (needles), `bark_tone` (from dark brown to orange) and `bark_furrows`, and only remade when one of them changes. The needle picture is 128 × 256 with straight alpha; the bark pictures are 512 × 512 and tile both ways.

**Adding a parameter:** the field in `ConiferParams`, its line in `visit` (which gives the range, the clamping and the `.rgtree` key) and its value in every preset; the use in `model.rs` or `texture.rs`; the control in `editor/ui/tree_panel.rs` (same range); this page.

## Levels of detail

Every level makes the same random draws, so it is the same tree, with the same skeleton.

| Level | Mesh | Triangles (Pine to Spruce presets) |
|---|---|---|
| LOD 0 | Everything | 7 600 to 22 000 |
| LOD 1 | Fewer sides and rings in the tubes, one spray in two, larger | 3 000 to 9 400 |
| LOD 2 | Fewer still, one spray in three, each a single tilted card | 1 300 to 4 100 |
| Billboard | Two crossed cards | 4 |

The billboard picture is 1024 × 1024, one side of the tree in each half, drawn on the CPU from the LOD 0 mesh with `occlusion` baked in and no light. The **Level of detail** buttons of the preview settings show any of the four.

## Export (`.usdz`)

The **Export USD** button of the toolbar, or **Export .usdz...** in the Library window. The package is a zip without compression, each file starting on a multiple of 64 bytes: `tree.usda` first, then `textures/*.png`.

* **Scene:** `Tree`, an `Xform` with the variant set `lod` (`lod0`, `lod1`, `lod2`, `billboard`, `lod0` selected); the meshes `Bark` and `Foliage`, or `Card`, with normals, `primvars:st` and `primvars:occlusion`. The foliage is double-sided.
* **Materials:** `UsdPreviewSurface`. Bark has colour, normal and roughness maps; needles have colour and normal maps, cut out by the alpha (`opacityThreshold` 0.5); each billboard has its picture.
* **Settings** (kept with the editor's settings): up axis Y or Z, metres or centimetres, LOD 1, LOD 2 and billboard in or out, 1 to 16 variations. With more than one, the root is `Trees` with `Tree1`, `Tree2`, … side by side along X, each grown from the next seed.

The file is written beside its place first, then renamed, so a failure keeps the old one.

## Saved trees

The Library window saves the parameters under a name, one `.rgtree` file each, in `%APPDATA%\Rustgine\trees` (or `RG_TREES`). A click on a name loads it. The file is text: `rgtree=1`, then a `key=value` line per parameter; a missing or bad value keeps the one of the Pine preset, and values are clamped to their range.

## Preview

Drawn by the GPU: `renderer/tree_preview.rs` and `shaders/tree_preview.hlsl`. `editor/tree_editor.rs` holds what it shows and gives the renderer a `TreePreview` (size in pixels, mesh and its `serial`, pictures of the cards and of the bark, camera, view settings), which `Renderer::draw_editor` takes as its third argument.

* **Targets:** colour and depth of the size of the panel at 4 samples a pixel, resolved into an RGBA8 picture that the interface draws from user slot `PREVIEW_SLOT`. That slot is drawn like the icons (in the colours of the style), so HDR needs no special case. They are remade, after an `idle`, when the panel changes size. The picture is drawn again every frame.
* **Mesh and textures:** vertices, indices, the segments of the skeleton and the three pictures (cards, bark colour, bark normal; the bark ones with smaller levels) go to buffers and textures of their own when `serial` changes, after an `idle`.
* **Lit:** the cards are alpha-tested against their picture; the bark takes its colour and its relief from the two bark textures. The tree is shaded once a sample (`sample` inputs), which smooths the edges that the test cuts. Light is one Sun (direction from the azimuth and elevation of the view settings) and a sky ambient, scaled by `occlusion`; foliage is lit with a wrap so that light passes through needles. The colours are tone mapped in the shader, and gamma 2 stands for sRGB.
* **Background:** one triangle over the picture. The ground is not geometry: each pixel above the horizon line meets the plane `y = 0`, with a soft shadow of the crown and haze with distance.
* **Modes:** Lit, Wireframe (dimmed lit image, then the triangles again in wireframe with a small depth bias), Skeleton (each segment a quad of constant width on screen).
* **Controls:** over the picture, drag any button to turn the camera, wheel to zoom, F to frame the tree.

## Workspaces and panels (`editor/ui/`)

`Shell::workspace` (`Workspace::Terrain` or `Trees`, saved as `workspace`) is chosen by two buttons in the toolbar, next to Play. Each workspace has its own dock space (`EditorDockSpace`, `TreeDockSpace2`) and default layout, so each keeps its arrangement; "Reset layout" resets the one that is shown. In Trees the scene is not drawn (`shell.scene_size` is `None`, so the renderer skips it), no tool works, and the File menu still acts on the map.

| Window | File | Holds |
|---|---|---|
| Tree (left) | `tree_panel.rs` | Species (presets, seed), Trunk, Branches, Foliage, Bark |
| Preview (centre) | `tree_preview.rs` | The picture, the two labels over it |
| Preview settings (right) | `tree_panel.rs` | View mode, Level of detail, Sun, Ground, Turntable, Frame the tree, Infos (height, width, triangles, cards, vertices) |
| Library (right, a tab) | `tree_library.rs` | Saved trees, Export USDZ |

The status bar shows the tree (height, width, triangles, seed) instead of the map. The View menu shows the panels of the workspace that is on. Their visibility is saved (`panel_tree`, `panel_tree_preview`, `panel_tree_settings`, `panel_tree_library`).

## Limits

* Preview: the shadow on the ground is a soft oval, not the silhouette of the tree; the ground has no texture; the crown has no self-shadowing beyond `occlusion`; the roughness map is not used. The card picture has no smaller levels, so distant foliage can shimmer while the tree turns.
* The billboard cards are flat: a viewer lights each as a plane, and one can shade the other.
* The pictures are remade on the CPU while a slider moves: about 60 ms for the needles and bark, and 150 to 300 ms more while the billboard is shown (release build).
* The library has no thumbnails, and no rename or delete.

## Planned

Thumbnails in the library; the generated tree replaces the pine of the map, which needs the species in `.rgterrain`; broadleaf trees; wind.
