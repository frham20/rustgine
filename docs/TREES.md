# Trees

The tree editor makes trees from a list of parameters: conifers (Pine, Spruce, Fir, Larch), broadleaves (Birch, Maple) and shrubs (Juniper, Willow, Dogwood, Blueberry, Rose, Sumac). It has a window of its own, the [Tree Editor](EDITOR.md#tree-editor-uilibraryrs), shows the tree in a preview, and exports it as `.usdz`. That file is all it makes: neither biomes nor maps refer to a tree of the editor. To grow one in a forest, import the export as a model and add the model to a biome ([BIOMES](BIOMES.md)).

## Generation (`src/trees/`)

CPU only, no Direct3D; the same data feeds the preview and the export.

| File | Holds |
|---|---|
| `params.rs` | `ConiferParams`, `BroadleafParams`, `ShrubParams` and `TreeParams`, one of the three; `PRESETS` (the trees, then the shrubs from `FIRST_SHRUB_PRESET`); `visit`, the only list of the parameters of each kind: name, field and range |
| `model.rs` | `generate(&TreeParams, Detail) -> TreeMesh`, the tubes, and the growth of a conifer |
| `broadleaf.rs` | The growth and the mesh of a broadleaf |
| `shrub.rs` | The growth and the mesh of a shrub |
| `growth.rs` | What broadleaves and shrubs share: stems, outlines, tubes and cards |
| `texture.rs` | `Materials` (the colour and normal pictures of the foliage, and the bark of the trunk and of the branches with their roughness); `Random` (splitmix64) |
| `leaf.rs` | The picture of a bunch of leaves, and the atlas of a shrub |
| `bark.rs` | `Bark`: the pictures of a bark, and `Assigned`, those of the library material that a tree wears ([Bark](#bark)) |
| `usd.rs`, `zip.rs` | The `.usdz` package |
| `file.rs` | The `.tree.toml` file: the parameters of the tree |
| `view.rs` | How the preview looks at the tree: `OrbitCamera`, `ViewSettings`, `ViewMode` |

**Determinism:** the parameters, seed included, decide the mesh and nothing else.

**The mesh** (`TreeMesh`): vertices with position, normal, UV and an `occlusion` factor (1 in the open, less deep in the crown, standing for the shade of the foliage); triangle indices, bark first (the trunk, then the branches from `branch_start`), then foliage from `foliage_start`; the `skeleton` as lines. Y is up, the foot of the trunk is the origin, units are metres. On the bark, `u` turns around the branch and `v` runs along it, one tile every 1.5 m, divided by the tiling of its material (`TreeMesh::tile_bark`).

**How a conifer grows:** the trunk is a tube along a slightly bent line, wider at its foot (`flare`) and narrowing (`taper`). Whorls of branches stand from `crown_start` to the tip; a branch is a tube whose direction starts at `branch_angle_deg`, bends down by `droop` and turns up at its end. Its length follows `crown_shape` (profile of the crown) and `branch_length` (the longest, as a fraction of the height). On each side of a branch hang `sprays` needle sprays, and one more ends the branch. A spray is two cards that open like a book; the card normals follow the outline of the crown, so the foliage is lit as a mass. A leader of three sprays tops the trunk.

**How a broadleaf grows** (`broadleaf.rs`): the whole tree is grown first, then meshed.

* **Crown:** an outline of two half ellipses from `crown_start` to near the top, `crown_width` times the height across, widest at `crown_widest` of the way up.
* **Trunks:** `stems` of them from one foot, winding by `sinuosity`. Each carries on as one up to `leader` of the crown: near 1 it ends in a point near the top, near 0 it gives way to the limbs where the crown starts.
* **Limbs:** `limbs` of them, leaving at `limb_angle_deg` (steeper the higher), turning up by `upward`, each as long as it can be while its tip stays in the outline.
* **Branches and twigs:** `side_branches` along each limb, `twigs` along each branch, a few more at the tips of the limbs and of the trunk. `droop` bends the twigs down, `gnarl` makes every stem wander. With `opposite`, they stand in pairs that cross; without, in a spiral.
* **Leaves:** 6 bunches a twig times `density`, each one card 5 leaves long (`leaf_size_cm`), lying flat or hanging by `leaf_hang`, lit by the outline of the crown.

**How a shrub grows** (`shrub.rs`): as a broadleaf, grown first and meshed after.

* **Outline:** `height_m` high, `spread` times that across, widest at `widest` of the way up, drawn in by about a card of foliage, which reaches past the wood.
* **Stems:** `stems` of them from a patch of `foot_radius_m`, the inner ones upright and the outer ones leaning by `stem_angle_deg`. `arch` bends them over; each is as long as the outline allows.
* **Branches and twigs:** `side_branches` along each stem, `twigs` along each branch and a few at the tip of the stem. `leaf_hang` bends them down, `gnarl` makes them wander.
* **Foliage:** cards of needles (Juniper), of leaves (Willow, Dogwood, Blueberry) or of compound leaves (Rose, Sumac, which holds them in a ring at the end of a twig), `density` of them, sized by `leaf_size_cm`.
* **Flowers and fruits:** of the twigs that end in the outer part of the shrub, the share `flowers` ends in a flower (`flower_shape`: Cluster, Rose, Catkin) and, of the others, the share `fruits` in fruits (`fruit_shape`: Blue berries, White berries, Red hips, Red cone).

**Pictures:** those of a conifer are the spray of needles, drawn from `tone`, and the grown bark from `bark_tone` (from dark brown to orange) and `bark_furrows`. Those of a broadleaf are the bunch of leaves, drawn from `leaf_shape` (triangular toothed birch, or five-lobed maple), `tone` and `autumn` (yellow for a birch, orange to red for a maple), and the grown bark from `bark_white` (grey, to the white of a birch marked with dashes and patches) and `bark_furrows`; its limbs keep 40 % of the whiteness of the trunk. A shrub has one atlas of 512 × 512 for its foliage, its flower and its fruit, so that it keeps a single foliage material (`Leaves` in the export), and a grown bark from grey brown to red (`bark_tone`, `bark_furrows`). They are only remade when one of these, or a material of the tree, changes. The needle picture is 128 × 256 and the leaf picture 256 × 256, with straight alpha; the grown bark pictures are 512 × 512 and tile both ways.

## Bark

The trunk and the branches each wear a [library material](MATERIALS.md) (`trunk_material`, `branch_material`), or, without one, the bark that the program grows. For a conifer, `bark_tone` and `bark_furrows` belong to that grown bark: they come with the preset and the file, and the panel has no control for them. For a broadleaf, `bark_white` and `bark_furrows` are in the Trunk section, greyed while both parts wear a material. A preset keeps the materials of the tree.

Of a material, the bark takes the colour texture times its colour, the normal map with its strength and green direction baked in, the mean of its roughness and its tiling. Metalness, cutoff and double-sidedness do not apply. The pictures are read from the files of the content folder, at 1024 pixels across at most. A material that is gone leaves the grown bark. The colour and the relief show in the preview and the export. A saved change of a material or of one of its textures is followed at once by the preview; a file that was exported before keeps what it had.

**Adding a parameter:** the field in `ConiferParams`, `BroadleafParams` or `ShrubParams`, its line in `visit` (which gives the range, the clamping and the key of the files) and its value in every preset; the use in `model.rs`, `broadleaf.rs`, `shrub.rs`, `leaf.rs` or `texture.rs`; the control in `editor/ui/tree_panel.rs` (same range), unless it is only of the grown bark; this page. Old `.rgterrain` files hold a tree as 20 numbers ([TERRAIN](TERRAIN.md)), which are read past: adding a parameter leaves them alone.

## Levels of detail

Every level makes the same random draws, so it is the same tree, with the same skeleton.

| Level | Conifer | Broadleaf | Triangles (Pine to Spruce, Maple to Birch) |
|---|---|---|---|
| LOD 0 | Everything | Everything | 7 600 to 22 000, 25 000 to 40 000 |
| LOD 1 | Fewer sides and rings in the tubes, one spray in two, larger | No twigs, one bunch in two, larger | 3 000 to 9 400, 4 700 to 7 400 |
| LOD 2 | Fewer still, one spray in three, each a single tilted card | Trunks and limbs alone, one bunch in five, larger | 1 300 to 4 100, 1 600 to 2 600 |

The **Level of detail** drop-down of the preview toolbar shows any of the three. A shrub keeps the same three levels: one card of foliage in two at LOD 1 and one in five at LOD 2, each larger. Its presets have 3 500 to 14 000 triangles at LOD 0, about 30 % of that at LOD 1 and 10 % at LOD 2.

There is no billboard, and no setting of distances: an imported model gets those of [its levels](MODELS.md#the-levels-of-a-model-modelslodsrs).

## Export (`.usdz`)

**Export .usdz...** at the bottom of the Tree panel, with no settings. The package is a zip without compression, each file starting on a multiple of 64 bytes: `tree.usda` first, then `textures/*.png`.

* **Scene:** `Tree`, an `Xform` with the variant set `lod` (`lod0`, `lod1`, `lod2`, `lod0` selected); the meshes `Bark` (or `Trunk` and `Branches`, when they wear different materials or are a white grown bark) and `Foliage`, with normals, `primvars:st` and `primvars:occlusion`. The foliage is double-sided. Y is up and the units are metres. The importer reads the variants as the three levels of the model. After a tree is exported again, read the file again in its model (**Model file**) for the library to take the pictures that changed ([Files read again](MATERIALS.md#files-read-again)).
* **Materials:** `UsdPreviewSurface`. Bark, one material for each of its meshes, has colour, normal and roughness maps; the foliage (`Needles` or `Leaves`) has colour and normal maps, cut out by the alpha (`opacityThreshold` 0.5).

The file is written beside its place first, then renamed, so a failure keeps the old one.

## Saved trees

A tree of the library is one `Name.tree.toml` file of the [content folder](CONTENT.md) (`trees/file.rs`, `editor/asset_folder.rs`): `version = 1`, `kind = "broadleaf"` for a broadleaf and `"shrub"` for a shrub (absent for a conifer), then a key per parameter (those of the `visit` of its kind), and `trunk_material` and `branch_material`, the identities of the library materials of the bark, absent without one. A value that the file lacks is that of the default tree of its kind (the Pine, Birch or Dogwood preset); values are clamped to their range. The `id` and the distances of the levels of detail (`lod0_end_m`, `lod1_end_m`, `lod2_end_m`, `billboard_end_m`) that earlier files hold are read past, and dropped when the tree is saved.

## Preview

Drawn by the GPU: `renderer/preview/tree.rs` and `shaders/tree_preview.hlsl`, with the camera, the sky and the ground that the preview of the models shares (`renderer/preview.rs`, `shaders/preview.hlsli`, `shaders/preview_sky.hlsl`). `editor/tree_editor.rs` holds what it shows and gives the renderer a `TreePreview` (size in pixels, mesh and its `serial`, pictures of the foliage and of the bark, camera, view settings), which `Renderer::draw_editor` takes in its `EditorFrame`.

* **Targets:** colour and depth of the size of the panel at 4 samples a pixel, resolved into an RGBA8 picture that the overlay draws as `Texture::Preview`, like the icons (in the colours of the style), so HDR needs no special case. They are remade, after an `idle`, when the panel changes size. The picture is drawn again every frame.
* **Mesh and textures:** vertices, indices, the segments of the skeleton and the pictures (the card of foliage, then the colour and normal of the bark of the trunk and of the branches; the bark ones with smaller levels) go to buffers and textures of their own when `serial` changes, after an `idle`.
* **Lit:** the cards are alpha-tested against their picture; the bark takes its colour and its relief from the two bark textures. The tree is shaded once a sample (`sample` inputs), which smooths the edges that the test cuts. Light is one Sun (a fixed direction, 140° of azimuth and 42° of elevation, that the preview does not let move) and a sky ambient, scaled by `occlusion`; foliage is lit with a wrap so that light passes through needles and leaves. The colours are tone mapped in the shader, and gamma 2 stands for sRGB.
* **Background:** one triangle over the picture. The ground is not geometry: each pixel above the horizon line meets the plane `y = 0`, with a soft shadow of the crown and haze with distance.
* **Modes:** Lit, Wireframe (dimmed lit image, then the triangles again in wireframe with a small depth bias), Skeleton (each segment a quad of constant width on screen).
* **Controls:** over the picture, the middle button turns the camera, Shift + middle button slides it with its target, the wheel goes toward the target and stops on it, as with the [Orbit camera](EDITOR.md#camera-and-viewport) of the scene, and F frames the tree. The camera stays above the ground. The toolbar over the picture, which goes on to another row when the panel is narrow, holds the three modes (Lit, Wireframe, Skeleton), the Level of detail drop-down, the Ground and Turntable toggles and the Frame the tree button. The two labels over the picture give the controls and the facts of the mesh (triangles, cards, height, width).

## The panels (`editor/ui/`)

| Panel | File | Holds |
|---|---|---|
| Trees (left) | `library.rs` | The saved trees and their folders: see [Tree Editor](EDITOR.md#tree-editor-uilibraryrs) |
| Preview (centre) | `tree_preview.rs` | The picture, the two labels over it, the toolbar above it |
| Tree (right) | `tree_panel.rs` | Species (presets of trees and of shrubs, seed), Trunk or Stems (with its material), Crown (broadleaves) or Shape (shrubs), Branches (with their material), Foliage, Flowers and fruits (shrubs), the **Export .usdz...** button |

The status bar shows the tree (height, width, triangles, seed).

## Limits

* Preview: the shadow on the ground is a soft oval, not the silhouette of the tree; the ground is a checkerboard with squares of 1 m; the crown has no self-shadowing beyond `occlusion`; the roughness map is not used. The card picture has no smaller levels, so distant foliage can shimmer while the tree turns.
* The pictures are remade on the CPU while a slider moves: about 60 ms for the needles and bark (release build). Broadleaf bunches of leaves are drawn for two shapes only and the leaves, flowers and fruits of shrubs are drawn by the program, each one way; the leaf pictures of the library are not used, and the limbs have no collar where they leave their parent.
* The list of the trees has no thumbnails.

## Planned

Thumbnails in the list of the trees; other broadleaf species and leaf materials of the library; wind.
