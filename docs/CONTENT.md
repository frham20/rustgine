# The content folder

The assets of a project are files of one folder, `content/`, which Git can keep and a text editor can change. The Asset Library shows that folder, its folders included. The reading and writing are in `src/content.rs` and `src/text_file.rs` (no Direct3D).

## Where it is

`RG_CONTENT`, or else `content` in the nearest folder above the program, or above where it was started, that holds a `Cargo.toml`; else `content` next to the program.

## Files

| Asset | File | Format |
|---|---|---|
| Tree | `Name.tree.toml` | [TREES](TREES.md#saved-trees) |
| Biome | `Name.biome.toml` | [BIOMES](BIOMES.md#files) |
| Material | `Name.material.toml` | [MATERIALS](MATERIALS.md#file-namematerialtoml-materialsfilers) |
| Texture | `Name.texture.toml`, and `Name.png` or `Name.jpg` | [TEXTURES](TEXTURES.md#files-nametexturetoml-and-its-picture-texturesfilers) |
| Model | `Name.rgmodel` (binary) | [MODELS](MODELS.md#file-rgmodel-modelsfilers-version-3-little-endian) |

* The end of the name says the kind, so a folder holds assets of any kind together.
* The name of an asset is that of its file, and is unique among its kind across all folders, whatever the letter case. The second file of a name is not listed, and the library says so.
* Materials, textures and models have an identity of 16 hexadecimal digits, which is what the others refer to: they can be renamed and moved, inside the editor or outside it. Trees and biomes have none; the library knows them by name.
* Files and folders whose name starts with a dot are left out.
* `.gitignore` leaves the models out of Git: their geometry is large and is made from a USD file.

## Text files (`text_file.rs`)

They are TOML, starting with `version = 1`.

* A value that a file lacks is the default one, and a number out of its range comes back into it.
* A key that is not known, or a value of the wrong kind, is refused, and the message says the line or the key.
* The editor writes over a file by changing only the values that differ, so comments and layout stay. In a list such as the `[[trees]]` of a biome, a comment stays at its place in the list, not with the tree that moves.
* A file with a mistake is not written over.

**Read the files again** (Asset Library) takes in what was changed outside the editor. A tree or a biome that is open keeps what the editor holds until it is opened again.

## The libraries of older versions (`editor/content_import.rs`)

Older versions kept each kind in a folder of `%APPDATA%\Rustgine` (or what `RG_TREES`, `RG_BIOMES`, `RG_MODELS`, `RG_MATERIALS`, `RG_TEXTURES` and `RG_FOLDERS` name), with the folders of the library in `library.rgfolders`.

The editor brings them into the content folder when it starts and there is no content folder. It builds `content.importing` and renames it once it is whole. Identities are kept, the folders of the library become folders on disk, and materials that held their pictures get textures made from them. Nothing of the old files is changed or removed. What could not be brought is said in the Asset Library. To bring them again, delete the content folder.
