# Textures

A texture is a picture with what it holds, which says how the GPU keeps it: its mip levels and its compression. The library keeps each one as a `.rgtexture` file, and the materials refer to them ([MATERIALS](MATERIALS.md)). The data, the file and the compression are in `src/textures.rs` and `src/textures/` (no Direct3D).

## The data (`textures.rs`)

| Setting | What it is |
|---|---|
| Type (`Kind`) | **Color** (sRGB, opacity in the alpha), **Normal map**, **Grayscale** (one value, read from the red), **Packed channels** (a value of its own in each, such as roughness and metal) |
| Compression | **Automatic**, or a format that suits the type (below) |
| Mipmaps | smaller levels down to one texel; on at first |
| Cutout coverage | for a colour with an alpha: the smaller levels keep the share of the texels that pass this alpha; 0 for none |

A texture also keeps the file that it came from, its sides, whether some texel is not opaque, and its pixels as a PNG, at most 2048 pixels a side (larger ones are halved, colours in linear light). The file that it came from is not read again.

**The type of a new texture.** A material that makes one knows what the slot holds. **Add > Texture** guesses it (`guess_kind`): from a word of the file name (`normal`, `nrm`, `orm`, `roughness`, `ao`, `mask` and the like), and else from the picture, a normal map if nine texels in ten point out of the surface, and a colour otherwise. A map that is not grey, such as an ORM picture, is Packed channels.

## Compression

| Type | Automatic | Also offered |
|---|---|---|
| Color, opaque | BC1 sRGB, 4 bits a texel | BC3, BC7, none |
| Color with an alpha | BC7 sRGB, 8 bits | BC1 (drops the alpha), BC3, none |
| Normal map | BC5, 8 bits: red and green, the blue is made again in the shaders | BC7, none |
| Grayscale | BC4, 4 bits | none |
| Packed channels | BC7, 8 bits | BC1, none |

Direct3D takes blocks only for a texture whose sides are multiples of 4: another is kept uncompressed (RGBA8, or R8 for a grayscale), and the panel says so. A change of type puts the compression back to Automatic.

With its levels, a texture of 2048 x 2048 takes 2.8 MB of video memory in BC1 or BC4, 5.6 MB in BC5 or BC7 and 22 MB without compression.

**When it is compressed** (`textures/cook.rs`). The file keeps the PNG and the settings only. The loading thread of the models decodes it, makes the levels and compresses them each time the texture is loaded, with the ISPC kernels of the crate `intel_tex_2`, on all the cores; BC7 uses its fastest settings. A texture of 2048 x 1024 takes about 0.3 s in BC7 on four cores, and less in the other formats.

## File `.rgtexture` (`textures/file.rs`, version 1, little-endian)

Magic `RGTEXTR\0`, `u32` version, `u64` identity, `u64` hash of the content, `u64` length and checksum of the rest; then the type, the compression, the flags (mipmaps, alpha), the coverage, the source, the sides and the PNG. The head of the file gives the layout. The library reads only the first 48 bytes to list a texture.

`Texture::content` hashes the type, the coverage and the PNG: it is how an import knows a texture that the library already has, whatever compression was chosen for it.

## Library (`editor/texture_library.rs`)

One file per texture, in `RG_TEXTURES` or `%APPDATA%\Rustgine\textures`. The name of a texture is the name of its file and may change; its identity does not, and is what the materials keep. A damaged file, or a copy of another made outside the editor, is not listed, and the library says so.

Textures come from **Add > Texture**, from the **Import...** button of a slot of a material, and with the materials of an imported model, under the name of the material and of the slot (`Rock color`, `Rock normal`). A picture that the library already has, with the same type and coverage, is that texture: materials share it.

Each file that is written gets a new revision (`TextureFile`), by which the materials that wear the texture, and the preview, load it again. Deleting a texture leaves the materials with an empty slot that says it is missing.

## In the Asset Library (`editor/ui/texture_panel.rs`, `editor/ui/texture_preview.rs`)

**Textures** is a kind of the tree of assets. **Rename**, **Duplicate** and **Delete...** work as for the other kinds; the question before a delete says how many materials wear the texture.

| Panel | What it does |
|---|---|
| Texture preview (centre) | What the GPU holds, decoded by it, so the loss of the compression shows. One level, as large as the view takes, or **All levels** side by side; **Larger level**, **Smaller level**; all the channels, or R, G, B or A alone; middle button to slide, wheel to go closer around the mouse, **Fit** or F for the whole. A transparent colour shows a checkerboard |
| Texture (right) | **Settings**: type, compression, mipmaps, cutout coverage; **Replace the picture...**, which keeps the identity and the settings; **On the GPU**: format, video memory, alpha, source; **Mip levels**: the size and the memory of each |

A change is written to the file as it is made (a slider when it is let go), and the materials that wear the texture load it again. There is nothing to save, and none of it is in the undo history.

`RG_WORKSPACE=textures/Name` opens the library on a texture ([EDITOR](EDITOR.md#asset-library-uilibraryrs)).

## Drawing (`renderer/models/textures.rs`, `renderer/preview/texture.rs`)

The loading thread makes one GPU texture for each texture of the library that is in use, however many materials wear it, and lets go of it with the last of them (`TextureCache`). The preview draws it with `shaders/preview_texture.hlsl`.
