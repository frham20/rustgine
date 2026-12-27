# Biomes

A biome is what a layer of the ground grows: a list of trees, each with its share of the forest and its range of sizes, and the look of the grass, with the plants that grow among it. A "tree" of a biome is either a conifer of the tree editor or **any model of the library** (a rock, a bush, a house): the forest sows, plants and culls both alike. A map has no biome of its own as a whole: each [layer of the ground](TERRAIN.md#ground-materials-terraingroundrs-renderergroundrs-ground_stackhlsli) may name one, and its trees and grass grow where that layer lies. The map holds a copy of each biome that a layer names (`Ground::biomes`, at most 16, told apart by their names), so it keeps its look without the library. A biome is edited in the [Asset Library](EDITOR.md#asset-library-uilibraryrs), which shows it on a test patch. A layer takes one in the Ground panel (**Biome**, which also reads one from a file), from the Biome panel (**Use on this layer**), or by dragging it onto the ground where the layer lies. The grass of a biome is edited only in the Asset Library.

## Data (`src/biomes/`)

CPU only, no Direct3D.

| File | Holds |
|---|---|
| `biome.rs` | `Biome`, `BiomeTree`, `TreeKind`, `GrassLook`, `Plant`, `Skin`, their ranges, `Biome::visit` (the list of the numbers of the forest and the grass: key and range) and `clamped` |
| `binary.rs` | The biome as words inside old `.rgterrain` files ([TERRAIN](TERRAIN.md), file format) |
| `file.rs` | The `.biome.toml` file: `load` and `save` |
| `preview.rs` | The test patch of the biome editor: its ground and its forest, with a clearing of 16 m where the camera starts |

| Field | Meaning | Range (default) |
|---|---|---|
| `name` | Name of the biome | at most 64 bytes ("Default") |
| `forest_density` | The forest that the ground allows, times this | 0 to 2 (1) |
| `trees` | At most 8 `BiomeTree`, conifers and models together; with none, the forest sows nothing | |
| `BiomeTree::name` | The name that the tree or the model had in the library | |
| `BiomeTree::share` | Chance of the tree relative to the others | 0 to 100 (100) |
| `TreeKind::Conifer` | The `TreeId` of a tree of the library (`Source`), its `ConiferParams` and the distances of its levels of detail as the library has them, and `height_min_m`, `height_max_m`, the heights that the forest sows, in metres | 3 to 60 (11, 26) |
| `TreeKind::Model` | The `ModelId` of a model of the library, and `scale_min`, `scale_max`, the scales that the forest sows, next to the size of the model | 0.05 to 20 (0.8, 1.2) |
| `GrassLook` | Density 0 to 500 % (100), height 10 to 300 % (100), colour, the `Skin` of the blades and at most 4 `Plant`s | |
| `Plant` | Shape (`blade`, `leaf`, `flower`), share of the blades in its patches and cover of the patches (0 to 100 %), patch size 0.5 to 30 m, height 0.03 to 1.5 m, width 0.005 to 0.6 m, colour, colour of the heart of a flower, `Skin` | |
| `Skin` | A material of the library (none by default) and the columns and rows of its atlas, 1 to 8 (1) | |

`Biome::default()` has no tree, so no forest, and the default grass. A new or generated map has that one biome, on its meadow layer, and writes nothing for a ground that is as a new map has it. The only conifers that exist are those that the tree editor makes: a tree of the library that a biome takes in gets heights of 0.7 to 1.3 times its own, and it gets into a biome from the Tree panel (**Use on the map**), from the Biome panel (a tree of the library), by being dragged into the scene, or from a biome file.

A model comes from the Biome panel (**Add a model**, or dragged onto it); `BiomeTree::model(name, id)` gives it a share and the scales 0.8 to 1.2.

A biome only names its trees and models, by their identities: renaming one keeps it, and a machine whose library lacks it grows nothing in its place (the panel says **Missing tree** or **Missing model**). The name, the share and the range of sizes are those of the biome; everything else is that of the asset, so saving a tree changes every biome and map that has it. A biome of a map is a copy: saving a biome of the library changes no map until it is given to it again.

`Biome::resolve` gives the conifers what their trees are in the library (`EditorState::follow_trees`, before the renderer is told of the biome and when a biome is opened or taken). Only the saved tree counts, not the edits of the one that is open.

A conifer can also hold its own parameters (`Source::Own`): one of a file written before the trees had identities. If a tree of the library has the same parameters it is taken to be that tree. Saving the biome or the map (`EditorState::referred`) makes it name its tree, adding to the library a tree for each shape that the library lacks, and saying so.

How far the grass is drawn (enabled, draw distance, the end of each level of detail) is not part of a biome: it is a quality setting of the renderer ([FEATURES](FEATURES.md)).

## The forest

`scatter_tile` (`renderer/scenery/forest.rs`) reads the ground from the terrain's own copy of the map. Each candidate cell is given a layer by lot, in proportion to the share that each takes of the ground there (the rules and the paint, `cover::shares_at`), and grows the biome of that layer: nothing with no biome or no tree, and its `forest_density` multiplies the density that `forest_density()` (the function) gives. Where the layer was painted the forest grows at any height, but not in the water nor on the steepest ground (`open_density`). A cell that grows a tree gets its species from `Biome::pick`, a roll of the hash of the cell against the shares (a tree with no share never grows; the roll does not touch the other numbers of the cell, so the same cells grow trees whatever the shares), and the height of the tree is the range of its species (`height_min_m` to `height_max_m`, as `11 + 15 r` was) scaled by the density as before. A model takes a scale of its range instead, which the density does not change. The result is one list of trees per species, which the scenery keeps as groves. A placed tree has the species that it was planted with, a tree of a biome of the map; if there is no such tree (or the tree was planted from the mix, species 255) the biome of the layer under it picks one from where it stands, or else the first biome that has one. With no tree in any biome the placed trees stay in the map and are not drawn. A planted tree whose species is a model keeps its height in the map but shows a scale of the model's range, drawn by lot from where it stands.

Models share the grid of the forest (one candidate every 7.8 m) and its rules: they grow where the ground allows trees, with the density of the biome of the layer. There is no separate, denser layer for small things.

## Models in the forest

A conifer of the forest is a model too ([TREES](TREES.md#on-the-map)), and every grove is culled by the same compute passes (`forest_cull.hlsl`) and drawn by the same code (`Models::draw_scattered`). The instances of a model of the library hold a scale where those of a conifer hold a height. What differs for a model of the library:

* Its levels, up to four, and their distances are those of the model in the library ([MODELS](MODELS.md)); past the distance where it is hidden it is not drawn. A distance is measured to the middle of the copy, whatever its scale.
* The culling takes the space of a copy from the box of the model (`Models::scattered`); `parts_forest` fills one draw command for each material of each level (`Grove::commands`), drawn by `model_scattered_vs` with the pipelines and the materials of the models.
* A copy stands on its origin, as an entity does, and is turned around the vertical by a hash of where it stands. Conifers go 35 cm into the ground; models do not, and they are not tilted with the slope.
* The models of the biomes are loaded like those of the entities (`ModelLibrary::serve`), by the world of the map and by that of the test patch, which each have their own. A grove shows once its model is loaded.
* The ground takes the colour of the canopy from afar only on the layers whose biome has a conifer.

`Terrain::set_ground` keeps the copy of the ground and says when the forest has to be sown again (`Ground::sows_like`: the rules, the biome of a layer, or the density, a share or a height range of a biome). `Stage::update_ground` (every frame, and from `load_map`) grows trees that are new to the forest on other threads, and then replaces the meshes, pictures and groves in one step ([TREES](TREES.md#on-the-map)). A change that only touches names does nothing.

## The biome editor

The panels of the Asset Library while a biome is open (`ui/library.rs`, `shell/docks.rs`; the state is in `editor/biome_editor.rs`):

* **Biome** (`ui/biome_panel.rs`): forest density; **Add a tree** (a tree of the library, with heights of 0.7 to 1.3 times its own) and **Add a model** (a model of the library, with scales of 0.8 to 1.2), either of which can also be dragged onto the panel and gets the average share of the others; the list of trees and models with the chance of each (its share over the total) and, for the selected one, name, share, the two heights or the two scales, and a button that removes it; the grass (density, height, colour); and the group **On the map**.
* **Biome preview** (`ui/biome_preview.rs`): the scene drawn by the renderer, with its sky, its light and its grass, seen from a camera of its own that flies like the one over the map (right button, WASD, Q/E, wheel for the speed) or, with the middle button, Shift + middle button and the wheel, moves around the middle of the patch as the [Orbit camera](EDITOR.md#camera-and-viewport) of the scene does (Home puts it back, the three rendering modes of the Viewport).

The biomes are the `Name.biome.toml` files of the [content folder](CONTENT.md) (`editor/asset_folder.rs`). The name of a biome is that of its file.

**On the map** says on which layers the biome of this name grows on the map. **Use on the map** makes the map's copy the one being edited, and **Edit the biome of the map** copies the map's copy over the open one. **Layer** and **Use on this layer** give the biome to a layer. Each change of the map is one step of the undo history.

The preview needs a map to draw: the renderer has a second world for it, the patch, beside that of the map ([ARCHITECTURE](ARCHITECTURE.md#gpu-ownership-and-synchronisation)). `app.rs` makes it with `BiomeEditor::enter()` and `Renderer::open_patch` while a biome shows in the library, and frees it otherwise, so it costs memory and time only then ([PERFORMANCE](PERFORMANCE.md)). The patch (`biomes/preview.rs`) is the smallest map, 1 km, with mountains in the distance, with a gently rolling plain of its own and a round forest of 220 m radius made of trees placed by hand, which show every tree of the biome whatever the ground. They are picked by `Biome::pick`, spaced by 8 m over the root of the forest density, and are the same trees while the shares, the heights and the density stay, so editing the grass or the look of a tree leaves them where they are; the forest of the patch is made again when `Biome::sows_like` is false, and the new trees of the biome are grown in the background as on the map.

## Grass

The grass of a biome (`GrassLook`) grows where the layers that name it lie. Each pair of blades takes the biome of one of the layers there, in proportion to their shares, so two biomes mix across the edge of their layers. The blades are made for the densest and the tallest grass of the map, and each biome keeps its share of them and shortens them (`grass.rs`, `renderer/grass_looks.rs`); at most 16 materials give their pictures to the grass of a map. The grass is edited in the **Grass** group of the Biome panel of the Asset Library (density, height, colour, material and plants); the scene has no control of its own. A map holds copies of its biomes, so what a map saved of its grass stays until a biome is given again: **Edit the biome of the map**, then **Use on the map**, changes it. The Settings panel keeps the quality of the grass. Old `settings.ini` values (`grass_density_percent`, `grass_height_percent`, `grass_color`) are no longer read.

### Plants and materials

A plant takes some of the blades of grass: there is no other geometry and no other pass, and a biome without plants or material draws as before. It does so with a pixel shader of its own (`grass_plain_ps`, chosen by `GrassLook::is_plain`): the larger one, `grass_ps`, costs half as much again even where it only draws plain blades. Blades go by pairs. The first of a pair picks, where it stands, which plant takes both (`speciesAt` in `grass.hlsl`): each plant has patches, where a gradient noise of its own, at its patch size, is under a threshold set by its cover, and takes its share of the pairs there. A `blade` is the ribbon of the grass with its own height and width; a `leaf` leaves the ground sideways as a pointed oval; a `flower` is a thin stem (the first of the pair) and an octagon on top of it (the second), which without a material is cut into eight petals around its heart.

A `Skin` gives the blades of grass or a plant a material of the library ([MATERIALS](MATERIALS.md)): its colour, whose alpha cuts the shape out (below the cutoff of the material, or one half if it is zero), its normals, its roughness and its numbers. The metal and the tiling are not used. A plant `blade` or `leaf` with a colour picture is a rectangle, so that the picture alone gives the shape; the blades of grass keep their tapered shape. Of a flower only the head wears it. The picture runs from the root (bottom) to the tip (top); that of a head is seen from above. With more than one column or row the pictures are an **atlas**: each blade takes one cell. Leave an empty margin around the pictures of the cells, which the smaller levels of the texture would otherwise mix. The pictures of the textures need their cutout coverage set ([TEXTURES](TEXTURES.md)) to keep their outline from afar.

The plants of the MCP `edit_biome` are its `grass.plants`, and the material `grass.material` or that of a plant, by name.

The cost of the grass pass, on a flat meadow seen from 1.9 m in a view of 2381 x 1846 on an RTX 3080: 0.26 ms as before this feature, 0.27 ms with a plain grass, 0.43 ms with a flower, a leaf and a blade at their default values, 0.47 ms with a material on the blades, 0.55 ms with those three plants wearing materials, and 1.0 ms with large textured leaves everywhere.

The limits: the engine has no anti-aliasing, so cut-out edges can shimmer; plants cast no shadows, as the grass; the ground does not take the colour of the patches from afar, so flowers fade out with the grass; with a grass density of 0 nothing grows; `--runtime` has no library, so it draws plain colours.

## Files

`.biome.toml` (`biomes/file.rs`) is [TOML](CONTENT.md#text-files-text_filers): `version = 1`, the keys of `Biome::visit` and `Biome::visit_lod`, then a `[[trees]]` table per tree, with `name`, `share` and either `tree` (the identity of a [tree of the library](TREES.md#saved-trees), with `height_min` and `height_max`) or `model` (that of a model, with `scale_min` and `scale_max`). The plants are `[[grass_plants]]` tables, and `grass_material`, `grass_columns` and `grass_rows` are the skin of the blades (`material`, `columns`, `rows` in a plant). A `[[trees]]` table with neither is a conifer that holds its parameters and distances itself, with the keys of a tree file, as biomes did before; it is read, and written only for a tree that could not be added to the library. A missing value is the default one, and a number out of its range is clamped. The `.rgbiome` files of older versions are still read. `RG_BIOME=file` gives the first map of the editor that biome.

In a `.map.toml` the biomes of the ground are `[[biomes]]`, each with its `name`, and a layer names one with `biome`. A file written while a map had one biome for all of its ground has `[biome]`: if it says nothing of its layers, that biome goes to the layers where trees or grass grew. Inside an old `.rgterrain` it is flag 128 ([TERRAIN](TERRAIN.md), file format); the distances of the levels of detail of its trees are flag 2048, at the end of the same section, written only if one tree has other than the default distances; its models are flag 16384, in the same section (`biomes::binary`).

## Planned

The grass tab, presets (alpine forest, boreal, pine meadow, open meadow), thumbnails of the biomes, a patchiness of the grass colour. See the plan in the project.
