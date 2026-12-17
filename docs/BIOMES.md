# Biomes

A biome is the flora of a map: a list of trees, each with its share of the forest and its range of heights, and the look of the grass. A map holds one, `TerrainMap::biome`. The forest and the grass are drawn from it. It is edited in the **Biomes** workspace, which shows it on a test patch; it can also come from a file (Properties panel, Biomes element, **Open biome...**), the Tree panel can make its one tree, and the Biomes element also edits its grass on the map.

## Data (`src/biomes/`)

CPU only, no Direct3D.

| File | Holds |
|---|---|
| `biome.rs` | `Biome`, `BiomeTree`, `GrassLook`, their ranges, `Biome::visit` (the only list of the numbers: key and range) and `clamped` |
| `binary.rs` | The biome as words inside `.rgterrain` ([TERRAIN](TERRAIN.md), file format) |
| `file.rs` | The `.rgbiome` text file: `load`, `parse` and `save` |
| `preview.rs` | The test patch of the Biomes workspace: its ground and its forest, with a clearing of 16 m where the camera starts |

| Field | Meaning | Range (default) |
|---|---|---|
| `name` | Name of the biome | at most 64 bytes ("Default") |
| `forest_density` | The forest that the ground allows, times this | 0 to 2 (1) |
| `trees` | At most 8 `BiomeTree`; with none, the forest sows nothing | |
| `BiomeTree::name`, `params` | The name that the tree had in the library, and a copy of its `ConiferParams` | |
| `BiomeTree::share` | Chance of the tree relative to the others | 0 to 100 (100) |
| `BiomeTree::height_min_m`, `height_max_m` | Heights that the forest sows, in metres | 3 to 60 (11, 26) |
| `GrassLook` | Density 0 to 500 % (100), height 10 to 300 % (100), colour | |

`Biome::default()` has no tree, so no forest, and the default grass. It is what the editor starts with and what a new or generated map has, and a map that holds it writes nothing for it. The only trees that exist are those that the tree editor makes: `BiomeTree::new(name, params)` gives one the heights 11 to 26 m, a share of 100 and the default distances of its levels of detail, and a tree gets into a biome from the Trees workspace (**Use on the map**), from the Biomes workspace (the tree being edited, or a saved `.rgtree`) or from a `.rgbiome` file.

A biome holds a copy of its trees, not a name to look up, so a file does not depend on the library of the machine that reads it.

How far the grass is drawn (enabled, draw distance, the end of each level of detail) is not part of a biome: it is a quality setting of the renderer ([FEATURES](FEATURES.md)).

## The forest

`scatter_tile` (`renderer/scenery/forest.rs`) reads the biome from the terrain's own copy of the map: no automatic forest with no tree, `forest_density` multiplies the density that `forest_density()` (the function) gives. A cell that grows a tree gets its species from `Biome::pick`, a roll of the hash of the cell against the shares (a tree with no share never grows; the roll does not touch the other numbers of the cell, so the same cells grow trees whatever the shares), and the height of the tree is the range of its species (`height_min_m` to `height_max_m`, as `11 + 15 r` was) scaled by the density as before. The result is one list of trees per species, which the scenery keeps as groves. A placed tree has the species that it was planted with; if the biome has no such tree (or the tree was planted from the mix, species 255) the biome picks one from where it stands. With no tree in the biome the placed trees stay in the map and are not drawn.

`Terrain::set_biome` keeps the copy of the biome and says, with `Biome::sows_like`, when the forest has to be sown again (the density, or a share or a height range). `Renderer::update_biome` (every frame, and from `load_map`) sets the look of the grass, grows trees that are new to the forest on other threads, and then replaces the meshes, pictures and groves in one step ([TREES](TREES.md#on-the-map)). A change that only touches names does nothing.

## The Biomes workspace

Three panels, like the Trees workspace (`ui/mod.rs`, `shell/docks.rs`):

* **Biome** (`ui/biome_panel.rs`): name, forest density; the list of trees with the chance of each (its share over the total) and, for the selected one, name, share, the two heights, a button that reads the saved tree of the same name again and one that removes it; the grass (density, height, colour); and the group **On the map**.
* **Biome library** (`ui/biome_library.rs`): add a tree (a copy of the tree being edited in the Trees workspace, or a saved tree), and the saved biomes: Save or Overwrite under the name of the biome, click to open, read the folder again. A new tree gets heights of 0.7 to 1.3 times its own height and the average share of the others. The biomes are `.rgbiome` files (`editor/biome_library.rs`), in `RG_BIOMES` or `%APPDATA%\Rustgine\biomes`.
* **Biome preview** (`ui/biome_preview.rs`): the scene drawn by the renderer, with its sky, its light and its grass, seen from a camera of its own that flies like the one over the map (right button, WASD, Q/E, wheel for the speed, Home puts it back, the three rendering modes of the Viewport).

**On the map** has **Use on the map**, which gives the map the biome being edited as one step of the undo history (`History::replace_biome`; Undo and Redo bring the old one back, and Open biome of the Properties panel is a step too), and **Edit the biome of the map**, which brings the biome of the map here.

The preview needs a map to draw, so while the workspace is open the renderer shows a patch in place of the map: `app.rs` loads `BiomeEditor::enter()` into the renderer when the workspace opens and the map again when it closes (`load_map`, about 100 ms at 5 km and 450 ms at 16 km, measured), and the edits of the map wait until then. The patch (`biomes/preview.rs`) is the smallest map, 1 km, with mountains in the distance, with a gently rolling plain of its own and a round forest of 220 m radius made of trees placed by hand, which show every tree of the biome whatever the ground. They are picked by `Biome::pick`, spaced by 8 m over the root of the forest density, and are the same trees while the shares, the heights and the density stay, so editing the grass or the look of a tree leaves them where they are; the forest of the patch is made again when `Biome::sows_like` is false, and the new trees of the biome are grown in the background as on the map.

## Grass

`GrassSettings::look` is the `GrassLook` of the biome of the map; `Renderer::update_biome` sets it each frame. The Grass group of the Properties panel (Biomes element) edits it on the map (density, height, colour) and marks the map as unsaved; the Settings panel keeps the quality of the grass. Old `settings.ini` values (`grass_density_percent`, `grass_height_percent`, `grass_color`) are no longer read.

## Files

`.rgbiome` is text, one `key=value` per line, versioned (`rgbiome=1`): the keys of `Biome::visit`, `name`, and `tree.N.name` for each tree. The trees are `tree.0.` upwards, as many as have a name; their keys are the ones of the `.rgtree` file after `tree.N.` (the distances of the levels of detail, `lod0_end_m` to `billboard_end_m`, included: a file without them gives the tree the default ones). A missing or bad value keeps the default (for the parameters of a tree, the default of the tree editor), and a number out of its range is clamped. `RG_BIOME=file.rgbiome` gives the first map of the editor that biome.

Inside `.rgterrain` the biome is flag 128 ([TERRAIN](TERRAIN.md), file format); the distances of the levels of detail of its trees are flag 2048, at the end of the same section, written only if one tree has other than the default distances (`biomes::binary`).

## Planned

The grass tab, presets (alpine forest, boreal, pine meadow, open meadow), thumbnails of the biomes, a patchiness of the grass colour. See the plan in the project.
