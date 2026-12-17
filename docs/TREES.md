# Trees

The tree editor makes conifers from a list of parameters. It lives in the **Trees** workspace of the editor and shows the tree in a preview. Export to `.usdz`, the library of saved trees and the use of the generated tree on the map are planned and not built yet.

## Generation (`src/trees/`)

CPU only, no Direct3D; the same data feeds the preview and, later, the export.

| File | Holds |
|---|---|
| `params.rs` | `ConiferParams` (every parameter, its range in `clamped`) and `PRESETS` (Pine, Spruce, Fir, Larch) |
| `model.rs` | `generate(&ConiferParams) -> TreeMesh` |
| `texture.rs` | `needle_spray()`, the 128 × 256 picture of a spray of needles; `Random` (splitmix64) |
| `view.rs` | How the preview looks at the tree: `OrbitCamera`, `ViewSettings`, `ViewMode` |

**Determinism:** the parameters, seed included, decide the mesh and nothing else.

**The mesh** (`TreeMesh`): vertices with position, normal, UV and an `occlusion` factor (1 in the open, less deep in the crown, standing for the shade of the foliage); triangle indices, bark first, then needles from `needle_start`; the `skeleton` as lines. Y is up, the foot of the trunk is the origin, units are metres.

**How it grows:** the trunk is a tube along a slightly bent line, wider at its foot (`flare`) and narrowing (`taper`). Whorls of branches stand from `crown_start` to the tip; a branch is a tube whose direction starts at `branch_angle_deg`, bends down by `droop` and turns up at its end. Its length follows `crown_shape` (profile of the crown) and `branch_length` (the longest, as a fraction of the height). On each side of a branch hang `sprays` needle sprays, and one more ends the branch. A spray is two cards that open like a book; the card normals follow the outline of the crown, so the foliage is lit as a mass. A leader of three sprays tops the trunk. A tree of the presets has about 12 000 to 25 000 triangles.

**Adding a parameter:** the field in `ConiferParams` with its range in `clamped` and in every preset; the use in `model.rs`; the control in `editor/ui/tree_panel.rs` (same range); this page. The parameters are not saved yet (they start from the Pine preset); the file that will keep them is planned with the library.

## Preview

Drawn by the GPU: `renderer/tree_preview.rs` and `shaders/tree_preview.hlsl`. `editor/tree_editor.rs` holds what it shows and gives the renderer a `TreePreview` (size in pixels, mesh and its `serial`, tone, camera, view settings), which `Renderer::draw_editor` takes as its third argument.

* **Targets:** colour and depth of the size of the panel at 4 samples a pixel, resolved into an RGBA8 picture that the interface draws from user slot `PREVIEW_SLOT`. That slot is drawn like the icons (in the colours of the style), so HDR needs no special case. They are remade, after an `idle`, when the panel changes size. The picture is drawn again every frame.
* **Mesh:** vertices, indices and the segments of the skeleton go to buffers of their own when `serial` changes, after an `idle`.
* **Lit:** the needle cards are alpha-tested against `needle_spray`, uploaded with its colour multiplied by its opacity. The tree is shaded once a sample (`sample` inputs), which smooths the edges that the test cuts. Light is one Sun (direction from the azimuth and elevation of the view settings) and a sky ambient, scaled by `occlusion`; foliage is lit with a wrap so that light passes through needles. The colours are tone mapped in the shader, and gamma 2 stands for sRGB.
* **Background:** one triangle over the picture. The ground is not geometry: each pixel above the horizon line meets the plane `y = 0`, with a soft shadow of the crown and haze with distance.
* **Modes:** Lit, Wireframe (dimmed lit image, then the triangles again in wireframe with a small depth bias), Skeleton (each segment a quad of constant width on screen).
* **Controls:** over the picture, drag any button to turn the camera, wheel to zoom, F to frame the tree.

## Workspaces and panels (`editor/ui/`)

`Shell::workspace` (`Workspace::Terrain` or `Trees`, saved as `workspace`) is chosen by two buttons in the toolbar, next to Play. Each workspace has its own dock space (`EditorDockSpace`, `TreeDockSpace`) and default layout, so each keeps its arrangement; "Reset layout" resets the one that is shown. In Trees the scene is not drawn (`shell.scene_size` is `None`, so the renderer skips it), no tool works, and the File menu still acts on the map.

| Window | File | Holds |
|---|---|---|
| Tree (left) | `tree_panel.rs` | Species (presets, seed), Trunk, Branches, Foliage |
| Preview (centre) | `tree_preview.rs` | The picture, the two labels over it |
| Preview settings (right) | `tree_panel.rs` | View mode, Sun, Ground, Turntable, Frame the tree, Infos (height, width, triangles, cards, vertices) |

The status bar shows the tree (height, width, triangles, seed) instead of the map. The View menu shows the panels of the workspace that is on. Their visibility is saved (`panel_tree`, `panel_tree_preview`, `panel_tree_settings`).

## Limits

The shadow on the ground is a soft oval, not the silhouette of the tree; the ground has no texture; the crown has no self-shadowing beyond `occlusion`. The needle texture has no smaller levels, so distant foliage can shimmer while the tree turns.

## Planned

Library of saved trees; `.usdz` export (a zip without compression holding a `.usda` and PNG textures, with levels of detail as variants); the generated tree replaces the pine of the map, which needs the species in `.rgterrain`; broadleaf trees; wind.
