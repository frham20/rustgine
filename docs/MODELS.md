# Models

A model is a mesh with materials, pictures and levels of detail, made in another program and brought in from a USD file. The library keeps the models as `.rgmodel` files; an entity shows one with its `Model` component ([ENTITIES](ENTITIES.md)). The data, the file and the import are in `src/models/` (no Direct3D).

## The data (`models/model.rs`)

| Part | Holds |
|---|---|
| `Model` | identity (`ModelId`, 64 bits, `ecs/id.rs`), path of the USD file, remarks of the import, distances, the box of the finest level, levels, materials, pictures |
| `Level` | vertices (position in metres with `y` up, normal, texture coordinates with `v` down: 32 bytes), indices, and `Part`s: the run of indices that wears one material. 1 to 4 levels, the finest first |
| `Material` | linear colour, metal, roughness, alpha cutoff (0 cuts nothing), two-sided, and up to three pictures: colour with alpha (sRGB), normal (green up), surface (roughness in the green, metal in the blue). The numbers multiply the pictures |
| `Distances` | where levels 0, 1 and 2 give way to the next, and where the model is no longer drawn (or never) |

There are no tangents: the basis of a normal map comes from the derivatives of the position and the texture coordinates in the pixel shader (`bumped`, `model.hlsl`).

A new model of radius r (half the diagonal of its box) gets 20 r, 50 r and 120 r for its levels and is not drawn past 400 r, where it is about five pixels high on a screen of 1080 lines. `Distances::ordered` keeps each distance at least as far as the one before; `fitted` does so for the levels that the model has, when they are edited.

Limits: 5 million triangles per level, 256 materials, pictures of 2048 pixels a side (larger ones are halved at the import, colours in linear light).

## Import (`models/usd.rs`, `models/usd/materials.rs`)

`.usd`, `.usda`, `.usdc` and `.usdz`, read by the crates `openusd` and `openusd-schemas`, pure Rust; these two files are the only ones that know them. Their interface changes between minor versions, so `Cargo.toml` pins them. JPEG pictures are read by `zune-jpeg`, PNG ones by `png`.

| Of the file | What the model gets |
|---|---|
| Scene | every visible mesh, in the pose of the first frame, joined into one mesh per level, in the place that the file gives it (its origin is the entity's) |
| Unit and up axis | metres and `y` up, from `metersPerUnit` (USD's default is the centimetre) and `upAxis` |
| Faces | polygons are cut into triangles by ears, holes left out, the winding turned for `leftHanded` meshes and mirrored transforms |
| Normals | the file's, in any interpolation; else smooth for a subdivision surface and faceted for the others |
| Texture coordinates | the set that the material names, else `st`, `UVMap`, or the first that there is |
| Materials | `UsdPreviewSurface`, per mesh or per `GeomSubset`: colour, metal, roughness, normal, opacity as a cutout, with the channel, scale and bias of each texture, so packed pictures work; `displayColor` where there is no material |

**Levels of detail**, in any of these ways:

- a variant set named `lod`, which is how the tree editor exports ([TREES](TREES.md#export-usdz)): numbered variants in order, `billboard` or `impostor` last;
- prims with the `LODRootAPI` of OpenUSD, whose children are the levels; the `thresholds` of a `LODDistanceHeuristic` become the distances;
- names that end in `LOD0`, `LOD1`... (`Rock_LOD0`), on a mesh or on what is above it.

A mesh that belongs to no level is in all of them, and a group with fewer levels than another keeps its last. A file without levels gets some made for it (below).

**Levels that are made** (`models/simplify.rs`, with [meshoptimizer](https://github.com/zeux/meshoptimizer) through the crate `meshopt`), when the file gives one level of at least 300 triangles. They are made from the finest, each to stay within a pixel of it (0.7 mrad, a screen of 1440 lines) at the distance where it begins: 20, 50 and 120 radii. A level that does not save 30 % of the one before is left out. Each material is simplified alone; small pieces go once they are smaller than the error. A material that is cut out or two-sided and made of many small pieces, such as leaves, is thinned instead: one piece in 2, 5 and 9 is left, enlarged inwards to cover as much within the same outline. The remarks say how many levels were made; **Import again** makes them for a model that was imported before. A head of 252 000 triangles gets 875, 396 and 181, in about a second.

Left out, with a remark that the Model window shows: shapes that are not meshes (spheres, curves, points), copies placed by a `PointInstancer`, skeletons (the mesh stays in its pose at rest), emission, partial transparency (cut out at half, or opaque if it is a constant), the transform of a texture, pictures in tiles (UDIM), other shaders (MaterialX), files that are missing. A subdivision surface is not subdivided. The wrap mode of textures is ignored: they repeat.

## Drawing (`renderer/models/`, `shaders/model.hlsl`)

The editor gives the renderer, each frame, the copies that the entities show: `SceneView::models`, a list of `ModelInstance` (model, matrix, whether it casts shadows) made by `view_panel::scene_models`. `ModelLibrary::serve` asks for the files of the models that the scene shows (`Models::load`), lets go of the others (`Models::keep`), and asks again after a new import; the old model is drawn until the new one is there. The model of the preview is served the same way. Distances that are being edited go straight to the loaded model (`Models::set_distances`). The biome patch and `--runtime` have no entities, so no models.

* **Loading** (`loading.rs`). One thread reads the file, makes the smaller levels of the pictures (`models/picture.rs`: colours averaged as light, cut-out pictures keep their coverage), fills the buffers and records the copies in a command list of its own. The frame that takes the model in only submits that list and copies the descriptors. A file that cannot be read is said in the Properties of the entity.
* **Choice** (`batches.rs`, CPU). For each copy: the distance from the camera to the middle of its box gives its level (`Distances::level_at`) or hides it, whatever its scale; its ball is tested against the camera, lowered by the curve of the Earth, and against each shadow cascade that is drawn. A cascade leaves out the casters smaller than one of its texels. The shadows use the level of the camera. Copies change level at once, without a fade.
* **Batches.** The copies that a view sees are sorted by model and level. Each group is one `DrawIndexedInstanced` for each material of the level, whatever the number of copies. The matrices and the lists of the views go up once a frame in one buffer.
* **Materials.** `materialSample` with the standard class: the light of the land and the plants, plus a reflection of the sky and the ground that the roughness dims (`shadeSurface`); metal shows only that reflection, the Sun and the entities' lights, not the scene around it. Three pipelines (`ModelFaces`): from outside, two-sided, cut out; only the last has a pixel shader for its shadow. A cut-out material is always two-sided. Pictures are 8 bits a channel, uncompressed: one of 2048 x 2048 takes 22 MB of video memory with its levels. There is room for 4 095 materials with pictures at once.

`RG_MODEL=name,count,spacing_m` puts copies of a model of the library on a grid, to look at it or to measure ([PERFORMANCE](PERFORMANCE.md)).

## File `.rgmodel` (`models/file.rs`, version 1, little-endian)

Magic `RGMODEL\0`, `u32` version, `u64` identity, `u64` length and FNV-1a checksum (over words of 8 bytes) of the rest; then the source, the remarks, the distances, the box, the materials, the levels and the pictures as PNG. The head of the file gives the layout. The library reads only the first 36 bytes to list a model. `save_distances` changes the distances and the checksum, and leaves the pictures packed. `load` checks the length, the checksum, the counts, the indices and that every number is finite; `save` writes a temporary file and renames it.

## Library (`editor/model_library.rs`)

One file per model, in `RG_MODELS` or `%APPDATA%\Rustgine\models`. The name of a model is the name of its file, and may change; its identity does not, and is what the scenes keep. A file that is damaged, or that has the identity of another (a copy made in Explorer), is not listed, and the library says so.

An import runs on a thread of its own (`ModelLibrary::import`), and `model_panel::perform` takes in the result between frames. A name that is taken gets a number: `Rock`, `Rock 2`. **Import again** reads the USD file at the path that the model remembers, and keeps the identity, the name and the distances.

## The Models workspace (`editor/ui/model_panel.rs`, `editor/ui/model_preview.rs`)

`RG_WORKSPACE=models` opens it, with the model of `RG_MODEL` chosen if there is one.

| Panel | What it does |
|---|---|
| Model library (left) | **Import a model...** (one USD file), a search field (the names that hold the text), the models by name; **Add to the scene**, **Rename** (or a double click), **Delete...** and a button that reads the folder again. Delete asks first, says how many entities of the open scene show the model, and removes the file for good; those entities then have a **Missing model** |
| Model preview (centre) | The chosen model, one level at a time: **Lit** or **Wireframe**, **LOD 0** to **LOD 3**, **Ground**, **Turntable**, **Frame the model**. Drag to turn, wheel to zoom, F to frame |
| Model (right) | The triangles of each level; **Distances**: where each level but the last ends, whether the model is hidden when far and past which distance (1 m to 100 km), **Defaults**; source, size, materials, pictures, the remarks of the import, and **Import again** |

A distance is measured from the camera to the middle of the model, whatever the scale of the entity. The scene follows a slider at once; the file is written when it is let go. A model that is being imported again cannot be edited, renamed or deleted meanwhile. None of this is in the undo history, which belongs to the map.

**The preview** (`editor/model_view.rs`, `renderer/preview/model.rs`, `shaders/model_preview.hlsl`) draws the buffers and the pictures that the scene uses, so it needs the model loaded, and brings every model to a radius of 5 units so that one camera and one haze suit them all. The ground is a checkerboard whose squares stay 1 m wide at the size of the model. Its light is simpler than the scene's: one Sun without shadows and a reflection of a plain sky.

## In the scene

**Models** panel (`model_panel::beside_scene`), under the Scene panel: the same list with its search, without the import, which belongs to the Models workspace. Dragging a model over the Viewport shows it on the ground under the mouse (`Shell::dropping`, one more copy for the renderer, with its shadow), and letting go adds an entity there, under the name of the model. A double click adds it in the middle of the view, as **Add to the scene** does. Its origin goes on the ground, or on the water.

**Clicks** (`tools/model_pick.rs`, `models/hit.rs`). A click that takes no symbol goes to the nearest model that its ray meets, unless the ground is nearer. The triangles are those of the coarsest level that has at least 200 of them, kept in main memory (12 bytes a vertex and 12 a triangle), so the holes of a cut-out picture count as full. An entity whose model is drawn has no symbol and no name in the view, unless it is selected or has a camera or a light; the one that is selected shows its box.
