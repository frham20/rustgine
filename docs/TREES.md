# Trees

The tree editor makes conifers from a list of parameters. It lives in the **Trees** workspace of the editor and shows the tree in a preview. Export to `.usdz`, the library of saved trees and the use of the generated tree on the map are planned and not built yet.

## Generation (`src/trees/`)

CPU only, no Direct3D; the same code feeds the preview (which draws the mesh on the GPU) and, later, the export.

| File | Holds |
|---|---|
| `params.rs` | `ConiferParams` (every parameter, its range in `clamped`) and `PRESETS` (Pine, Spruce, Fir, Larch) |
| `model.rs` | `generate(&ConiferParams) -> TreeMesh` |
| `texture.rs` | `needle_spray()`, the 128 × 256 picture of a spray of needles; `Random` (splitmix64) |
| `view.rs` | What the preview looks from: `OrbitCamera`, `ViewSettings`, `ViewMode` |

**Determinism:** the parameters, seed included, decide the mesh and nothing else.

**The mesh** (`TreeMesh`): vertices with position, normal, UV and an `occlusion` factor (1 in the open, less deep in the crown, standing for the shade of the foliage); triangle indices, bark first, then needles from `needle_start`; the `skeleton` as lines. Y is up, the foot of the trunk is the origin, units are metres.

**How it grows:** the trunk is a tube along a slightly bent line, wider at its foot (`flare`) and narrowing (`taper`). Whorls of branches stand from `crown_start` to the tip; a branch is a tube whose direction starts at `branch_angle_deg`, bends down by `droop` and turns up at its end. Its length follows `crown_shape` (profile of the crown) and `branch_length` (the longest, as a fraction of the height). On each side of a branch hang `sprays` needle sprays, and one more ends the branch. A spray is two cards that open like a book; the card normals follow the outline of the crown, so the foliage is lit as a mass. A leader of three sprays tops the trunk. A tree of the presets has about 12 000 to 25 000 triangles.

**Adding a parameter:** the field in `ConiferParams` with its range in `clamped` and in every preset; the use in `model.rs`; the control in `editor/ui/tree_panel.rs` (same range); this page. The parameters are not saved yet (they start from the Pine preset); the file that will keep them is planned with the library.

## Preview (`renderer/tree_preview.rs`, `shaders/tree_preview.hlsl`, `editor/tree_editor.rs`)

The preview is a small Direct3D pass of its own. It does not use the scene, so it needs no map and does not depend on the terrain settings: it draws into a 4× multisampled RGBA8 target with its own depth (`PREVIEW_RTV`, `PREVIEW_DSV`), resolves it into a texture, and the interface shows that texture from user slot `PREVIEW_SLOT`. That slot is drawn like the icons (in the colours of the style), so HDR needs no special case, which is why the shader does its own tone mapping and gamma (`sqrt`).

* **When:** `Renderer::draw_editor` takes an `Option<TreePreviewFrame>` as its third argument (size in pixels, the mesh with a `mesh_serial`, the camera, the view settings, the tone). `TreeEditor::preview_frame()` gives it while the Trees workspace shows the preview panel; the panel tells its size each frame (`show_preview`). The pass is recorded at the start of the frame, before the interface.
* **Targets:** `fit_tree_preview` recreates them (after an `idle`, like the view texture) when the size changes.
* **Mesh:** `mesh_serial` changes whenever the tree grows again; the renderer then uploads the vertex and index buffers (`upload_to_gpu`) and keeps the old ones until the frame slot is reused. `trees::model::Vertex` is `#[repr(C)]` and is the vertex layout (36 bytes).
* **Needles:** the cards wear `needle_spray()`, uploaded with 8 mips (`SPRAY_MIPS`) at `PREVIEW_SRV`. The shader turns alpha into coverage (alpha to coverage by hand, with a per-pixel rotation of the mask so that edges dither), so cards need no sorting.
* **Passes:** the background (a full-screen triangle: sky, ground, soft oval shadow and haze from the camera rays), then bark (indices `0..needle_start`) and needles (the `Draw` root constant selects the material). Wireframe mode adds the edges (wireframe fill with a depth bias) over a dimmed lit image; Skeleton mode draws the `skeleton` lines (trunk, then branches) over a flat dark background.
* **Light:** one Sun (direction from the azimuth and elevation of the view settings) and a sky ambient, scaled by `occlusion`; foliage is lit with a wrap so that light passes through needles.
* **Constants:** `Constants` in `tree_preview.rs` and `cbuffer Preview` in `tree_preview.hlsl` are the same block written twice, in the same order. There is one 256-byte upload buffer per frame slot (`FrameSlot::preview_constants`).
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

The shadow on the ground is a soft oval, not the silhouette of the tree; the ground has no texture; the crown has no self-shadowing beyond `occlusion`; the preview is drawn every frame the panel is visible, even while nothing moves.

## Planned

Library of saved trees; `.usdz` export (a zip without compression holding a `.usda` and PNG textures, with levels of detail as variants); the generated tree replaces the pine of the map, which needs the species in `.rgterrain`; broadleaf trees; wind.
