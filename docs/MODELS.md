# Models

A model is a mesh with materials, levels of detail and maybe a skeleton, made in another program and brought in from a USD file. Its materials are those of the library ([MATERIALS](MATERIALS.md)). The library keeps each one as a `.model.toml` file beside its USD file, in the [content folder](CONTENT.md); an entity shows one with its `Model` component ([ENTITIES](ENTITIES.md)). The data, the file and the import are in `src/models/` (no Direct3D).

## The data (`models/model.rs`)

| Part | Holds |
|---|---|
| `Model` | identity (`ModelId`, 64 bits, `ecs/id.rs`), path of the USD file, remarks of the import, distances, the box of the finest level, bones, levels, materials, pictures |
| `Level` | vertices (position in metres with `y` up, normal, texture coordinates with `v` down: 32 bytes), indices, and `Part`s: the run of indices that wears one material. 1 to 4 levels, the finest first. In a model with bones, also a `Skin` for each vertex |
| `Bone` | name, parent (always before it in the list) and place at rest, a matrix to the space of the model |
| `Skin` | the four bones that move a vertex and their weights, of 255 in all: 8 bytes. 0 is the model itself, `i + 1` the bone `i` |
| `Material` | the name that the file gives it, and the identity of a material of the library. Without one, what the model holds itself: linear colour, metal, roughness, alpha cutoff (0 cuts nothing), transparent and opacity, two-sided, and up to three pictures: colour with alpha (sRGB), normal (green up), surface (roughness in the green, metal in the blue) |
| `Distances` | where levels 0, 1 and 2 give way to the next, and where the model is no longer drawn (or never) |

A level can be a [billboard](#billboards-modelsimpostorrs): its `Material` has the `Shading` `Billboard` and wears an atlas. It can be made of [voxels](#voxels-modelsvoxelsrs): its `Material` has the `Shading` `Voxels` and wears a picture of their colours.

There are no tangents: the basis of a normal map comes from the derivatives of the position and the texture coordinates in the pixel shader (`bumped`, `model.hlsl`).

A new model of radius r (half the diagonal of its box) gets 20 r, 50 r, 120 r, 180 r, 240 r, 300 r and 350 r for its levels, as many of them as it has, and is not drawn past 400 r, where it is about five pixels high on a screen of 1080 lines. `Distances::ordered` keeps each distance at least as far as the one before; `fitted` does so for the levels that the model has, when they are edited.

Limits: 5 million triangles per level, 256 materials, 255 bones, pictures of 2048 pixels a side (larger ones are halved at the import, colours in linear light).

## Import (`models/usd.rs`, `models/usd/materials.rs`, `models/usd/skeleton.rs`)

`.usd`, `.usda`, `.usdc` and `.usdz`, read by the crates `openusd` and `openusd-schemas`, pure Rust; these three files are the only ones that know them. Their interface changes between minor versions, so `Cargo.toml` pins them. JPEG pictures are read by `zune-jpeg`, PNG ones by `png`.

| Of the file | What the model gets |
|---|---|
| Scene | every visible mesh, in the pose of the first frame, joined into one mesh per level, in the place that the file gives it (its origin is the entity's) |
| Skeletons | the joints become the bones, and each mesh that is bound to them (`UsdSkel`) keeps for each point the four that count the most. Such a mesh is in the pose that it was bound in, wherever its own transform is. Copies of a skeleton, one for each level, count as one |
| Unit and up axis | metres and `y` up, from `metersPerUnit` (USD's default is the centimetre) and `upAxis` |
| Faces | polygons are cut into triangles by ears, holes left out, the winding turned for `leftHanded` meshes and mirrored transforms |
| Normals | the file's, in any interpolation; else smooth for a subdivision surface and faceted for the others |
| Texture coordinates | the set that the material names, else `st`, `UVMap`, or the first that there is |
| Materials | `UsdPreviewSurface`, per mesh or per `GeomSubset`: colour, metal, roughness, normal, opacity as a cutout or as [transparency](RENDERING.md#transparency), with the channel, scale and bias of each texture, so packed pictures work; `displayColor` where there is no material |

**Levels of detail**, in any of these ways:

- a variant set named `lod`, which is how the tree editor exports ([TREES](TREES.md#export-usdz)): numbered variants in order (the tree editor writes `lod0` to `lod2`), `billboard` or `impostor` last;
- prims with the `LODRootAPI` of OpenUSD, whose children are the levels; the `thresholds` of a `LODDistanceHeuristic` become the distances;
- names that end in `LOD0`, `LOD1`... (`Rock_LOD0`), on a mesh or on what is above it.

A mesh that belongs to no level is in all of them, and a group with fewer levels than another keeps its last. A file without levels gets some made for it (below). This is what a model has until its owner changes its levels ([below](#the-levels-of-a-model-modelslodsrs)).

**Levels that are made** (`models/simplify.rs`, with [meshoptimizer](https://github.com/zeux/meshoptimizer) through the crate `meshopt`), when the file gives one level of at least 300 triangles. They are made from the finest, each to stay within a pixel of it (0.7 mrad, a screen of 1440 lines) at the distance where it begins: 20, 50 and 120 radii. A level that does not save 30 % of the one before is left out. Each material is simplified alone; small pieces go once they are smaller than the error. A material that is cut out or two-sided and made of many small pieces, such as leaves, is thinned instead: one piece in 2, 5 and 9 is left, enlarged inwards to cover as much within the same outline. The remarks say how many levels were made; choosing the file of a model again makes them for one that was imported before. A head of 252 000 triangles gets 875, 396 and 181, in about a second.

**Opacity.** With an `opacityThreshold` above 0 the material is cut out there. Without one, a constant opacity below 1 makes the material transparent with that opacity, and an opacity picture makes it transparent when, of the texels that its triangles wear and that are not clear, more than a quarter are partly so, such as tinted glass (the rest of a picture that materials share does not count); leaves, which wear texels that are clear or opaque, are cut out at half. A material of the library that an import again keeps stays as it is: tick **Transparent** on it, or delete it before importing again.

**Materials** go to the library ([MATERIALS](MATERIALS.md#library-editormaterial_libraryrs)) and their pictures with them, as [textures](TEXTURES.md); the text of the model keeps the identities of the materials, and its cooked form no picture. Reading the file of a model again keeps the material that a name referred to before, with what was changed in it or chosen for it, as long as the library has it; its pictures that changed in the file are taken ([Files read again](MATERIALS.md#files-read-again)), and deleting the material first gets all that the file says.

A model that holds its materials itself, imported before there was a library of materials or made by the program, is drawn with those. Choosing its file again puts them in the library.

Left out, with a remark that the Model window shows: shapes that are not meshes (spheres, curves, points), copies placed by a `PointInstancer`, the animations of a skeleton and blend shapes, emission, the transform of a texture, pictures in tiles (UDIM), other shaders (MaterialX), files that are missing. A subdivision surface is not subdivided. The wrap mode of textures is ignored: they repeat.

## The levels of a model (`models/lods.rs`)

Levels can be added and removed by hand in the Model panel, up to eight in all (those of the file included). LOD 0 is the file of the model. Each of the others is, as chosen:

| Level | What is drawn |
|---|---|
| From a file | the finest mesh of a `.usd`, `.usda`, `.usdc` or `.usdz` chosen or typed in the line of the level. One of the content folder is read where it is; one from elsewhere is copied beside the model as `Name.lod1.usdz`; other levels that the file has are left out. Its materials are those of the model that have the same names, and the others go to the library. Its bones are those of the model that have the same names |
| From the file of the model | the level of that number, when the file has several |
| Nothing yet | the level before |
| **Auto-generated**, **Mesh** | LOD 0 simplified, as `simplify.rs` does, to stay within a pixel of it at the distance where this level begins. Moving that distance makes it again |
| **Auto-generated**, **Billboard** | a [billboard](#billboards-modelsimpostorrs) of LOD 0, with an atlas of the width chosen |
| **Auto-generated**, **Voxels** | LOD 0 cut into [voxels](#voxels-modelsvoxelsrs), with the settings chosen |

A level that cannot be had (a file that is missing or cannot be read, a mesh of which nothing is left) is drawn as the one before, and the MCP `get_asset` says why in its `warnings`. So is a level from a file whose size is very unlike that of LOD 0, to catch a wrong unit, though it is drawn. A new level is added after the last, as a made mesh, before the distance where the model is hidden; removing one gives its distance to the level before and deletes the copy of its file. Ticking **Auto-generated** keeps the file of a level, so that unticking it brings it back.

The changes are made on a thread of their own (`ModelLibrary::change`): the file is copied, what the list asks for is made and cached, and then the text is written, with every level under `[[lods]]`. A model without that list has the levels of its file, those that were made among them.

**Shadows** of a model have their own group in the Model panel. **Cast shadows** (`cast_shadows`; on at first) says whether the model casts any: off, none of its copies does, in the forest or as an entity, whatever the **Cast shadows** box of the entity says ([ENTITIES](ENTITIES.md)), which is greyed. On, each entity decides for its own.

**LOD bias** (`shadow_lod_bias`) is how many levels coarser than the one that is seen the shadow of a copy is drawn with: at 1, a copy that shows LOD 0 casts the shadow of LOD 1. It stops at the last level of the model, billboard or voxels included, and does not change the distance where the model is hidden. It is 0 at first, and holds for the entities and for the trees of the forest. A shadow that is coarser than what receives it can darken the model where the coarser level is larger than the finer one. The MCP `update_asset` sets both, under the names of the text.

## Billboards (`models/impostor.rs`)

A level of a model can be a billboard: one quad (2 triangles) that the vertex shader turns to the camera, and that wears the view of the model nearest to the one the camera has, out of an atlas. Choose it as the **Type** of a generated level in the Model panel. `billboard_lod` in a text without `[[lods]]`, or in the MCP `update_asset`, does it too: the level chosen, 1 to 3, becomes the billboard (in a text without a list, those after it are dropped), and a model with fewer levels gets it after its last one. The conifers of the trees always have one as their level 3 ([TREES](TREES.md#on-the-map)).

* **Atlas:** two pictures, and a third of half their size, of 512 × 256, 1024 × 512, 2048 × 1024 (unless chosen otherwise) or 4096 × 2048, with the same layout, 16 sides of the model (every 22.5°) × 4 heights (0°, 30°, 60° and straight above). The figures below are those of 2048, one cell of 128 × 256 a view; the other widths scale the cell and its margin, which lets one shader read them all: the colours with the coverage, and the light (in the RGB the normal in the space of the model, from the vertex normals; in the alpha the share of the light from above that reaches the texel). Both are drawn on the CPU from level 0, by orthographic views fitted to the upright cylinder around the model, 2 × 2 samples a pixel, with the colour, the tiling and the cutout of each material (those of the library included). The third holds, in its four channels, the share of a Sun toward `+x`, `+z`, `-x` and `-z` of the model that reaches the texel. With their smaller levels the three take about 25 MB of video memory, and 1.6, 6.3 or 100 MB at the other widths.
* **Light that reaches a texel:** the model is drawn from 48 directions spread over the upper half sphere, and a point counts, of those that its normal faces and by how much it faces each, the ones in which nothing stands before it: over the whole half sphere, then over the half on each side, the more toward that side the more a direction counts. It stands for the shadows that the finer levels cast on themselves, and for the occlusion of their depths. The shader mixes the two sides that the Sun is between, and comes to the whole sky as the Sun nears the zenith.
* **Cache:** the atlas of a model of the library is a `.billboard.png` file (the three pictures one above the other) of the [cache](CONTENT.md#the-cache-cachers), named by the width, by the finest level and by the colours and pictures of its materials. It is not an asset. A material that changes while the model is loaded shows in the billboard once the model is read again (the level changed again, or a restart).
* **Drawing** (`billboard.hlsli`): the view is chosen in the space of the model, so a turned or tipped copy shows the right side. The quad stands at the middle of the cylinder, perpendicular to the direction of the camera; in the shadow pass it turns to the Sun, as a card that leans back 40 degrees at most (`BILLBOARD_CARD_LEAN`), so that under a high Sun it still has a height to shade a neighbour with. It is matte, lit with the normal of its atlas; its colour is scaled by 0.8 to 1 with the share of the light from above that reaches the texel, and the light from the Sun by 0.45 to 1.2 with the share of the Sun that does (`billboardSunFactor`), so that the side of a crown away from the Sun is darker than the one toward it. A leaning card stands toward the Sun from the axis of the model by what keeps it out of the ground, which leaves its shadow in place. The quad that the camera sees of a model of the library is brought nearer by the radius of the model along the lines to the eye, so that the ground does not hide its foot. A point of that quad looks for its shadow just past its own card and no farther (`billboardLift`), so that the card does not cut across it and whatever stands nearer the Sun still shades it; the G-buffer marks it with `MATERIAL_BILLBOARD` and keeps that distance where the roughness would be, and the share of the Sun where the metal would be. Bones do not move it, and it does not wear a material that is put on the whole model. Below the horizon of the model the level views are used.
* **Limits:** no blend between views; the shape is flat, so it intersects the ground and other objects as a plane does. Seen from a height between two of the atlas, a wide and low model is taller or shorter on screen than its mesh, by up to about a third.

## Voxels (`models/voxels.rs`)

A level of a model can be made of voxels: the boxes of a grid that the surface of LOD 0 passes through, each of one colour, as a pixel is. Choose it as the **Type** of a generated level in the Model panel.

| Setting (panel; text) | What it does | At first |
|---|---|---|
| **Cubic voxels**, **Longest side**; `voxels` | cubes, so many of them (2 to 128) along the longest side of the model; the other sides get as many as they need | 32 |
| **Cubic voxels** unticked, **Width**, **Height**, **Depth**; `voxel_grid` | so many voxels (1 to 128) across, up and along, whatever their shape | |
| **Coverage**; `coverage` | a box is a voxel if the surface in it has at least this share of the area of a face of the voxel, in percent. Low keeps thin parts and makes the model fatter; high removes them | 15 |
| **Lighting**; `smooth` | lit as the boxes that they are, or as the surface of LOD 0 that they stand for | Model surface |

The colour of a voxel is the mean of that of the surface in it, weighted by area, with the colour, the texture, the tiling and the cutout of each material (those of the library included); so are its roughness, its metal and its [specular](RENDERING.md#specular). Each voxel keeps its own colour. The surface is looked at every quarter of a voxel, and a face that lies between two boxes counts for the one that it closes.

**The level** is one box around the grid, 12 triangles, however many voxels there are. Its pixel shader walks the grid along the ray of its pixel up to the first voxel (`shaders/voxels.hlsli`), and writes the colour, the normal and the depth of the face that it meets, so the level hides and is hidden as a mesh is. The pictures of the level are the grid: its slices side by side, the alpha 1 in a voxel. All the copies of a level are one draw, and each costs the pixels that its box covers, not its voxels.

* **Shadows:** the box casts them with the same walk, along the light (`model_voxel_shadow_ps`), and the voxels receive them as any surface does. The bias that the rasterizer gives the meshes is given by that shader.
* **The camera inside the box** sees it from within: the vertex shader mirrors the box, which turns its faces inward; from within a voxel it sees out of the voxels around it.
* A normal of **Model surface** that leans behind its face is bent out, so that the face does not take its own shadow.
* **Bones** do not move the voxels: the box follows the model, not its pose. Moving copies have no motion vectors of their own, as billboards.
* **Wireframe** shows the edges of the box.

The level is made on the CPU and kept in the [cache](CONTENT.md#the-cache-cachers). A material that changes while the model is loaded shows once the model is read again. A level of which no voxel is left is drawn as the one before, and `get_asset` says why.

## What is solid (`models/solid.rs`, `models/tree.rs`, `models/rock.rs`)

For what runs into the copies of the forest, what is solid of a model is found in its finest level when it is loaded, and by default nothing is kept in a file: a model is a tree, a rock or nothing.

- **Trunks.** A level plane cuts the mesh 1 m above the origin, which a copy has on the ground: each closed line of the cut that is about round, 0.08 to 1.2 m in radius, no thicker than a tenth of the height of the model and within 2 m of the origin is a trunk, the four thickest at most. Cuts at 0.5 and 1.5 m say which way it leans, and it goes up to 80 % of the height. Leaves and cards close no ring. A model lower than 3 m, such as a rock or a bush, has none.
- **Crown.** Only for a model with a trunk: the height is cut into 12 slices, and each gets a radius around the vertical through the origin, within which three quarters of the points of the slice are: a little less than the foliage reaches.
- **Rock.** A model without a trunk whose mesh is closed (under a tenth of its edges, with its corners welded, are on one triangle alone) is a rock: its shape is the height of its top over a grid of 48 cells a side, as the mesh has it. Bushes and grass made of cards are open, so they are not solid, and in the undergrowth only rocks are.

**Set by hand.** The **Collision** group of the Model panel, or `collision` in the [file](#file-namemodeltoml-modelssettingsrs), says what is solid instead: **Automatic**, **None**, or **Manual** with up to 16 shapes in the space of the model. A list starts from what is found. Its shapes are:

- **capsule**: an upright post, with its radius, bottom, top and place along X and Z. A trunk that leans stands upright once it is set by hand.
- **box**: its center, size and turn about the vertical. It is solid from its top down to the ground, and low ones are climbed as rocks are.
- **relief**: the top of the mesh, as for a rock, with a margin that widens or tightens it. It can be added to any model, closed or not.

On the model of a **vehicle**, the capsules and boxes of a manual list replace the shapes of its body that meet the trees and the rocks: the two boxes of the Jeep, or the rods and boxes of an aircraft, whose propeller and rotor discs stay. A box or a capsule of the Jeep is the box along its axes that holds it. The wheels and what touches the ground do not change, and with no capsule or box the vehicle keeps its own shapes. **F3** in Play shows those that it has.

**Foliage** keeps or drops the foliage found in a tree. A bush of the undergrowth with shapes set by hand keeps all of them. **Collision** over the preview draws what is solid, which every change in the group turns on, with a blue square where the ground is under a copy: at the origin of the model. A model with bones is taken to be a vehicle: its list does not start from a relief. The scene follows a change at once, and the file when the number is let go.

## Drawing (`renderer/models/`, `shaders/model.hlsl`)

The editor gives the renderer, each frame, the copies that the entities show: `SceneView::models`, a list of `ModelInstance` (model, matrix, whether it casts shadows, pose, whether a game may move it) made by `view_panel::scene_models`. `ModelLibrary::serve` asks for the files of the models that the scene shows (`Models::load`), lets go of the others (`Models::keep`), and asks again after a new import; the old model is drawn until the new one is there. The model of the preview is served the same way. `Models::add` takes a model that the program made, with no file (the Jeep of Play): it stays. Distances that are being edited go straight to the loaded model (`Models::set_distances`). The forest of a biome draws the models that the biome names, on the map and on the test patch, without instances from the editor ([BIOMES](BIOMES.md#models-in-the-forest)). `--runtime` has neither entities nor biome models.

* **Loading** (`loading.rs`). One thread reads the file, makes the smaller levels of the pictures (`models/picture.rs`: colours averaged as light, cut-out pictures keep their coverage), fills the buffers and records the copies in a command list of its own. The frame that takes the model in only submits that list and copies the descriptors. A file that cannot be read is said in the Properties of the entity.
* **Choice** (`batches.rs`, CPU). For each copy: the distance from the camera to the middle of its box gives its level (`Distances::level_at`) or hides it, whatever its scale; its ball is tested against the camera, lowered by the curve of the Earth, and against each shadow cascade that is drawn. A cascade leaves out the casters smaller than one of its texels, and the copies that a game moves, which have a shadow map of their own ([Shadows](RENDERING.md#shadows)). The shadows use the level of the camera, made coarser by the shadow LOD bias of the model (`Distances::shadow_level`; `classify` of `forest_cull.hlsl` does the same for the forest). Copies change level at once, without a fade.
* **Batches.** The copies that a view sees are sorted by model, level and whether they have a pose. Each group is one `DrawIndexedInstanced` for each material of the level, whatever the number of copies. The matrices and the lists of the views go up once a frame in one buffer.
* **Bones.** `ModelInstance::pose` has a matrix for the model and one for each bone, which take them from rest to where they are, in the space of the model. The copy then has as many places in a row in the buffer, and `model_posed_vs` blends those that the `Skin` of the vertex names. The skins are in a vertex buffer of their own, so a copy without a pose costs the same as a model without bones: it is drawn at rest, by `model_vs`. A pose made for another number of bones is ignored. The culling and the clicks take the model at rest. Only Play makes a pose ([VEHICLE](VEHICLE.md#looks)).
* **Materials of the library** (`materials.rs`). The models that are loaded say which they refer to; `MaterialLibrary::serve` has them loaded once, whatever the number of models, and lets go of the others. Until one is there, and if the library no longer has it, the part is drawn with what the model holds, which is plain grey once it refers to a material. The numbers of the material that is being edited go straight to it (`Models::set_params`).
* **Materials.** `materialSample` with the standard class: the light of the land and the plants, plus a reflection of the sky and the ground that the roughness dims (`shadeSurface`); metal shows only that reflection, the Sun and the entities' lights, not the scene around it. Three pipelines (`ModelFaces`), and three more for the posed copies: from outside, two-sided, cut out; only the last has a pixel shader for its shadow. A billboard has its own. A cut-out material is always two-sided. The materials of the library wear [textures](TEXTURES.md#compression), compressed in video memory. The pictures that a model holds itself are 8 bits a channel, uncompressed: one of 2048 x 2048 takes 22 MB with its levels. There is room for 4 095 materials with pictures at once.

`RG_MODEL=name,count,spacing_m` puts copies of a model of the library on a grid, to look at it or to measure ([PERFORMANCE](PERFORMANCE.md)).

## File `Name.model.toml` (`models/settings.rs`)

[TOML](CONTENT.md#text-files-text_filers) beside the file of the geometry, which has the same name: `Name.usdz`, `.usdc`, `.usda`, `.usd` or `.rgmodel`, the first that is there. `source` names another file of the content instead.

```toml
version = 1
id = "4be1c07a99d2305f"
levels_end_m = [45.0, 110.0, 240.0] # where each level but the last ends, at most 7
hide_m = 900.0            # 0 for a model that is never hidden
cast_shadows = false      # no copy casts a shadow; left out if they can
shadow_lod_bias = 1       # shadows drawn a level coarser; left out for 0
collision = "manual"      # or "none"; left out for what is found in the mesh
collision_foliage = false # left out unless the aircraft go through the leaves
billboard_lod = 2         # LOD 2 is a billboard; left out without one
# source = "Props/boulder.usdz"  # from the content folder, instead of Name.usdz

# Or, in place of billboard_lod, every level, as the editor writes them once one of
# them is changed. Left out, the levels are those of the source.
[[lods]]                  # LOD 0, the finest of the source: always this
level = 0
[[lods]]
file = "Rock.lod1.usdz"   # a file of its own, beside this one
# or: path = "Props/boulder.usdz"  # any file of the content folder
[[lods]]
auto = "mesh"             # made from LOD 0
[[lods]]
auto = "billboard"
atlas = 1024              # the width of its atlas in pixels, 2048 if left out
# A level of voxels, in place of one of those above, has:
#   auto = "voxels"
#   voxels = 32             # cubes along the longest side, or else
#   voxel_grid = [32, 16, 24]  # so many across, up and along
#   coverage = 15           # percent
#   smooth = true           # false: lit as boxes

[[collision_shapes]]      # in manual mode, in metres in the space of the model
shape = "capsule"         # or "box", with center, size and turn_deg, or "relief", with margin_m
at = [0.0, 0.0]           # along X and Z
bottom_m = 0.0
top_m = 6.0
radius_m = 0.3
[[materials]]             # one per material of the source, in its order
name = "Paint"            # its name in the source
material = "9f3a61c2d07b4e18"  # Red paint
```

A distance that the file lacks is the one that the size of the model gives. A material without `material` is drawn with what the source gives it. A material of the source that the text does not name, as after it was exported again with one more, is drawn so too until the file is read again, by choosing it again.

The geometry is cooked from the source into the [cache](CONTENT.md#the-cache-cachers) as an `.rgmodel` when it is first asked for. Writing over the USD file in the content folder, as by exporting to it, cooks it again and shows on its own: the geometry, not the pictures, which the library holds and takes when the file is [read again](MATERIALS.md#files-read-again).

## File `.rgmodel` (`models/file.rs`, version 8, little-endian)

Magic `RGMODEL\0`, `u32` version, `u64` identity, `u64` length and FNV-1a checksum (over words of 8 bytes) of the rest; then the source, the remarks, the distances, the box, the materials, the bones, the levels and the pictures as PNG. The head of the file gives the layout. Version 3 adds to each material the identity of the material of the library. Version 4 adds the `Shading` of each material. Version 5 adds how many of the last levels were made by simplification. Versions 4 and 5 also hold a height and an optional shade for each vertex of a level, which the conifers that the forest once grew had: version 6 leaves them out, and they are read past in the older ones. It is the form of a cooked model, and the source of a model that has no USD file to keep. Version 7 holds seven distances, the older ones three. Version 8 adds to each material whether it is transparent and its opacity. Versions 1 (without bones) to 7 are still read. A model has at most eight levels. `load` checks the length, the checksum, the counts, the indices and that every number is finite; `save` writes a temporary file and renames it.

## Library (`editor/model_library.rs`)

Two files per model, and one for each level that has its own, in the [content folder](CONTENT.md): those whose names start with `Name.lod` are renamed, copied, moved and deleted with the model. The name of a model is that of its files, and may change; its identity does not, and is what the scenes keep. A text that is damaged, or that has the identity of another (a copy made in Explorer), is not listed, and the library says so.

An import runs on a thread of its own (`ModelLibrary::import`), and `model_panel::perform` takes in the result between frames. If materials or textures of the file have names that the library has, the thread waits while a dialog asks [what becomes of each](MATERIALS.md#library-editormaterial_libraryrs); the same goes for another file given to a model or to one of its levels. It copies the USD file into the content folder under the name of the model. A file that takes meshes from other files (sublayers or references) cannot be kept alone: what was imported is kept as an `.rgmodel` instead, and a remark says so. A name that is taken gets a number: `Rock`, `Rock 2`. A copy gets an identity of its own (`ModelLibrary::duplicate`). **Model file**, at the top of the panel, gives a model [another file](CONTENT.md#files-that-an-asset-refers-to-editorreferencesrs), or reads the same one again, and keeps the identity, the name, the distances and the list of levels. The `reimport_model` tool reads the file that the model names, or else the one that it was imported from, whose path this machine keeps in the `origins` folder beside the executable, or else its own.

## In the Asset Library (`editor/ui/model_panel.rs`, `editor/ui/model_preview.rs`)

The window and its tree of assets are described in [EDITOR](EDITOR.md#asset-library-uilibraryrs). The **+** of Models imports one USD file. A model goes into the scene by dragging it onto the view of the main window. Delete says how many entities of the open scene show the model, and removes the file for good; those entities then have a **Missing model**. `RG_WORKSPACE=models` opens the window on a model, that of `RG_MODEL` if there is one.

| Panel | What it does |
|---|---|
| Model preview (centre) | The chosen model, one level at a time: **Lit** or **Wireframe**, **LOD 0** to **LOD 3** (a billboard turns to the camera of the preview), **Ground**, **Collision** (what is solid, in yellow lines over the model), **Turntable**, **Frame the model**. Middle button to turn, Shift + middle button to slide, wheel to go closer, F to frame |
| Model (right) | **Model file**, the path of the file of the geometry, with three dots to choose it among USD files; **Levels of detail**: a line for each level past LOD 0 with **Auto**, its type (**Mesh**, **Billboard**, with the size of its atlas, or **Voxels**, with [their settings](#voxels-modelsvoxelsrs)) and a button that removes it, or else the path of its file, with three dots; then **Add LOD**. **Levels of detail distances**: where each level ends, for the last whether the model is hidden when far and past which distance (1 m to 100 km), then **Default distances**. **Shadows**: **Cast shadows** and **LOD bias**. **Collision**: **Solid** (Automatic, None or Manual), and in Manual the shapes, the buttons that add one and **Foliage** ([What is solid](#what-is-solid-modelssolidrs-modelstreers-modelsrockrs)). **Infos**: the size of the model, that of its pictures, and the triangles and vertices of each level (or its voxels, or the quad of a billboard). The names of the **Bones**; **Materials**: for each, the material of the library that it wears, with its thumbnail, which can be changed, and a button that opens it |

A distance is measured from the camera to the middle of the model, whatever the scale of the entity. The scene follows a slider at once; the file is written when it is let go. A model that is being imported again cannot be edited, renamed or deleted meanwhile. None of this is in the undo history, which belongs to the map.

**The preview** (`editor/model_view.rs`, `renderer/preview/model.rs`, `shaders/model_preview.hlsl`) draws the buffers and the materials that the scene uses, so it needs the model loaded, and brings every model to a radius of 5 units so that one camera and one haze suit them all. The ground is a checkerboard whose squares stay 1 m wide at the size of the model. Its light is simpler than the scene's: one Sun without shadows and a reflection of a plain sky.

## In the scene

Dragging a model from the Asset Library over the Viewport shows it on the ground under the mouse (`Shell::dropping`, one more copy for the renderer, with its shadow), and letting go adds an entity there, under the name of the model. Its origin goes on the ground, or on the water.

**Clicks** (`tools/model_pick.rs`, `models/hit.rs`). A click that takes no symbol goes to the nearest model that its ray meets, unless the ground is nearer. The triangles are those of the coarsest level that has at least 200 of them, kept in main memory (12 bytes a vertex and 12 a triangle), so the holes of a cut-out picture count as full. An entity whose model is drawn has no symbol and no name in the view, unless it is selected or has a camera or a light; the one that is selected shows its box.
