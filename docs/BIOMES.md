# Biomes

A biome is the flora of a map: a list of trees, each with its share of the forest and its range of heights, and the look of the grass. A map holds one, `TerrainMap::biome`. The forest and the grass are drawn from it. The editor for biomes (a **Biomes** workspace next to Terrain and Trees) is planned; today a biome comes from a file (Terrain panel, Biome group, **Open biome...**) or from the default, the Tree panel can make its one tree, and the Settings panel edits its grass.

## Data (`src/biomes/`)

CPU only, no Direct3D.

| File | Holds |
|---|---|
| `biome.rs` | `Biome`, `BiomeTree`, `GrassLook`, their ranges, `Biome::visit` (the only list of the numbers: key and range) and `clamped` |
| `binary.rs` | The biome as words inside `.rgterrain` ([TERRAIN](TERRAIN.md), file format) |
| `file.rs` | The `.rgbiome` text file: `load` and `parse` |

| Field | Meaning | Range (default) |
|---|---|---|
| `name` | Name of the biome | at most 64 bytes ("Default") |
| `forest_density` | The forest that the ground allows, times this | 0 to 2 (1) |
| `trees` | At most 8 `BiomeTree`; with none, the forest sows nothing | |
| `BiomeTree::name`, `params` | The name that the tree had in the library, and a copy of its `ConiferParams` | |
| `BiomeTree::share` | Chance of the tree relative to the others | 0 to 100 (100) |
| `BiomeTree::height_min_m`, `height_max_m` | Heights that the forest sows, in metres | 3 to 60 (11, 26) |
| `GrassLook` | Density 0 to 500 % (100), height 10 to 300 % (100), colour | |

`Biome::default()` is the look that maps had before biomes: the Pine, heights 11 to 26 m, the default grass. It is what the editor starts with, and a map that holds it writes nothing for it.

A biome holds a copy of its trees, not a name to look up, so a file does not depend on the library of the machine that reads it.

How far the grass is drawn (enabled, draw distance, the end of each level of detail) is not part of a biome: it is a quality setting of the renderer ([FEATURES](FEATURES.md)).

## The forest

`scatter_tile` (`renderer/scenery/forest.rs`) reads the biome from the terrain's own copy of the map: no automatic forest with no tree, `forest_density` multiplies the density that `forest_density()` (the function) gives. A cell that grows a tree gets its species from `Biome::pick`, a roll of the hash of the cell against the shares (a tree with no share never grows; the roll does not touch the other numbers of the cell, so the same cells grow trees whatever the shares), and the height of the tree is the range of its species (`height_min_m` to `height_max_m`, as `11 + 15 r` was) scaled by the density as before. The result is one list of trees per species, which the scenery keeps as groves. A placed tree has the species that it was planted with; if the biome has no such tree (or the tree was planted from the mix, species 255) the biome picks one from where it stands. With no tree in the biome the placed trees stay in the map and are not drawn.

`Terrain::set_biome` keeps the copy of the biome and says, with `Biome::sows_like`, when the forest has to be sown again (the density, or a share or a height range). `Renderer::update_biome` (every frame, and from `load_map`) sets the look of the grass, grows trees that are new to the forest on other threads, and then replaces the meshes, pictures and groves in one step ([TREES](TREES.md#on-the-map)). A change that only touches names does nothing.

## Grass

`GrassSettings::look` is the `GrassLook` of the biome of the map; `Renderer::update_biome` sets it each frame. Until the biome has an editor, the Grass group of Settings edits it (density, height, colour) and marks the map as unsaved. Old `settings.ini` values (`grass_density_percent`, `grass_height_percent`, `grass_color`) are no longer read.

## Files

`.rgbiome` is text, one `key=value` per line, versioned (`rgbiome=1`): the keys of `Biome::visit`, `name`, and `tree.N.name` for each tree. The trees are `tree.0.` upwards, as many as have a name; their keys are the ones of the `.rgtree` file after `tree.N.`. A missing or bad value keeps the default (the Pine for the parameters of a tree), and a number out of its range is clamped. `RG_BIOME=file.rgbiome` gives the first map of the editor that biome.

Inside `.rgterrain` the biome is flag 128 ([TERRAIN](TERRAIN.md), file format).

## Planned

The Biomes workspace and its preview, `.rgbiome` saving and a library of biomes, a patchiness of the grass colour. See the plan in the project.
