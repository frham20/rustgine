# The content folder

The assets of a project are files of one folder, `content/`, which a text editor can change. Git ignores it: it holds the assets of the owner, not the sources of the program, and is never committed, so Git keeps no copy of it. The Asset Library shows that folder, its folders included. The reading and writing are in `src/content.rs` and `src/text_file.rs`, the cache of what is made from it in `src/cache.rs` (no Direct3D).

## Where it is

`RG_CONTENT`, or else `content` in the nearest folder above the program, or above where it was started, that holds a `Cargo.toml`; else `content` next to the program.

## Files

| Asset | File | Format |
|---|---|---|
| Tree | `Name.tree.toml` | [TREES](TREES.md#saved-trees) |
| Biome | `Name.biome.toml` | [BIOMES](BIOMES.md#files) |
| Material | `Name.material.toml` | [MATERIALS](MATERIALS.md#file-namematerialtoml-materialsfilers) |
| Texture | `Name.texture.toml`, and `Name.png` or `Name.jpg` | [TEXTURES](TEXTURES.md#files-nametexturetoml-and-its-picture-texturesfilers) |
| Model | `Name.model.toml`, and `Name.usdz`, `.usdc`, `.usda`, `.usd` or `.rgmodel` | [MODELS](MODELS.md#file-namemodeltoml-modelssettingsrs) |

A map (`Name.map.toml` and `Name.heights`, [TERRAIN](TERRAIN.md#map-files-editormap_textrs-editorheightsrs)) can be saved there too; it is opened from the File menu, not from the Asset Library.

* The end of the name says the kind, so a folder holds assets of any kind together.
* The name of an asset is that of its file, and is unique among its kind across all folders, whatever the letter case. The second file of a name is not listed, and the library says so.
* Trees, materials, textures and models have an identity of 16 hexadecimal digits, which is what the others refer to: they can be renamed and moved, inside the editor or outside it. Biomes have none; the library knows them by name.
* Files and folders whose name starts with a dot are left out.

## Text files (`text_file.rs`)

They are TOML, starting with `version = 1`.

* A value that a file lacks is the default one, and a number out of its range comes back into it.
* A key that is not known, or a value of the wrong kind, is refused, and the message says the line or the key.
* The editor writes over a file by changing only the values that differ, so comments and layout stay. In a list such as the `[[trees]]` of a biome, a comment stays at its place in the list, not with the tree that moves.
* A file with a mistake is not written over.

## Changes made outside the editor (`editor/watch.rs`)

The editor looks at the content folder every 300 ms, on a thread of its own, and takes a change in once the folder holds still. A material, a texture or a model whose file changed is loaded again, and shows in the scene and the previews. The tree and the biome that are open follow their files, unless they have edits that are not saved: saving those writes them over the file. The biomes and the map follow the trees that they name.

A file with a mistake is named under **Files with problems** in the Asset Library, with its line, and what it held before stays on screen.

**Read the files again** loads every material and texture anew, changed or not.

## The cache (`cache.rs`)

What the GPU takes is made from the content the first time that it is asked for, on the loading thread, and kept in `.cache/windows-d3d12/` beside the content folder (or in `RG_CACHE`). Git leaves it out.

* An entry is named by the BLAKE3 hash of all that it is made from. For a texture: the bytes of the picture, the type, the compression, the mipmaps, the cutout coverage and `TEXTURE_VERSION`, which changes with the cooking. What changes gets another entry, and nothing has to be told that the old one is stale.
* A damaged entry is made again. The folder can be deleted at any time; nothing removes the entries that are no longer used.
* For a model: the bytes of its USD file, the names of the materials that the library gives it (their pictures are not kept, and need not be beside the file) and `MODEL_VERSION`, which changes with the importer. A model whose source is an `.rgmodel` is in that form already.
* For a conifer of the forest: its parameters and `TREE_VERSION`, which changes with the generator. The entry is an `.rgmodel` like that of a model: five levels, its materials, the picture of its needles and the atlas of its billboard. Its identity is made from the same hash.
* For the [billboard](MODELS.md#billboards-modelsimpostorrs) of a model of the library: its finest level, and the colour, tiling, cutout and picture of each of its materials, with `BILLBOARD_VERSION`, which changes with `models/impostor.rs`. The entry is a `.billboard.png`.
* Meshes are only kept as `.rgmodel`. Entries named `.tree`, of older versions, are no longer read.
* The text files of materials, trees and biomes are small and are read as they are.
* `rustgine --cook` fills it with all that the content needs, without opening a window, and says how many textures, models and conifers it cooked and how many were there. A release build has no console: redirect its output to see it (`rustgine --cook | Out-Host` in PowerShell).

## The libraries of older versions (`editor/content_import.rs`)

Older versions kept each kind in a folder of `%APPDATA%\Rustgine` (or what `RG_TREES`, `RG_BIOMES`, `RG_MODELS`, `RG_MATERIALS`, `RG_TEXTURES` and `RG_FOLDERS` name), with the folders of the library in `library.rgfolders`.

The editor brings them into the content folder when it starts and there is no content folder. It builds `content.importing` and renames it once it is whole. Identities are kept, the folders of the library become folders on disk, and materials that held their pictures get textures made from them. Nothing of the old files is changed or removed. What could not be brought is said in the Asset Library. To bring them again, delete the content folder.

A model was one `.rgmodel` file before it had a text. When the editor starts, each one of the content folder that has none gets a `.model.toml` (`adopt_models`). If the USD file that it came from is still there and gives the same model (the same triangles in the finest level and the same materials), that file is copied beside the text and the `.rgmodel` is removed; where it was is remembered in `%APPDATA%\Rustgine\origins`, so that **Import again** still reads it on that machine. Else the `.rgmodel` stays as the source of the model, and the Asset Library says why. The old files in `%APPDATA%` are not touched.
