# Materials

A material says what a surface is made of. The library keeps each one as a `.rgmaterial` file, and the models refer to them ([MODELS](MODELS.md)). There is one kind, the **PBR** material. The data and the file are in `src/materials/` (no Direct3D).

## The data (`materials.rs`)

`Pbr` is four optional textures (`Slot`) and the numbers (`Params`) that multiply them. A slot refers to a [texture](TEXTURES.md) of the library by its identity (`Map`); the material holds no picture.

| Slot | Holds |
|---|---|
| Base color | colour (sRGB), with the opacity in the alpha |
| Normal | normal in the space of the texture, green up unless **Green down** is set |
| Roughness | one channel of a picture |
| Metallic | one channel of a picture |

| Number | Range | Default |
|---|---|---|
| Colour (linear) | 0 to 1 | 0.5 |
| Metallic, Roughness | 0 to 1 | 0, 0.5 |
| Relief (strength of the normal map) | 0 to 4 | 1 |
| Tiling across and down | 0.01 to 100 | 1 |
| Cut out under (alpha) | 0 to 1; 0 cuts nothing | 0 |
| Two-sided, Green down | yes or no | no |

A slot that gets its first texture sets the number that multiplies it to 1 (white for the colour). Roughness and metallic also keep the channel that they read, for a texture of packed channels.

## File `.rgmaterial` (`materials/file.rs`, version 2, little-endian)

Magic `RGMATER\0`, `u32` version, `u64` identity, `u64` hash of the content, `u64` length and checksum of the rest; then the kind (0 for PBR), the numbers and the four slots, each with the identity of its texture and a channel. The head of the file gives the layout. The library reads only the first 44 bytes to list a material.

`Pbr::content` hashes the numbers, the identities of the textures and the channels: it is how an import knows a material that the library already has.

**Version 1** held the pictures in the file. The editor converts such files when it starts and on **Read the files again** (`MaterialLibrary::convert_embedded`): each picture becomes a texture named after the material and the slot, the material keeps its identity and refers to it, and the old file stays beside it as `name.rgmaterial.v1`, which nothing reads or deletes.

## Library (`editor/material_library.rs`)

One file per material, in `RG_MATERIALS` or `%APPDATA%\Rustgine\materials`. The name of a material is the name of its file and may change; its identity does not, and is what the models keep. A damaged file, or a copy of another made outside the editor, is not listed, and the library says so.

**Import.** Each material of an imported model becomes one of the library ([MODELS](MODELS.md#import-modelsusdrs-modelsusdmaterialsrs-modelsusdskeletonrs)), under its name in the file, or the name of the model if the file gives none. Its pictures become [textures](TEXTURES.md) of the library first, and it refers to them. One that has the same numbers and textures as a material of that name (or that name and a number) is that material: two models made from the same file share them. So do two models from unrelated files whose materials agree in both, such as two plain grey ones called `Metal`, and a change to one shows on both. Else a taken name gets a number.

## In the Asset Library (`editor/ui/material_panel.rs`, `editor/ui/material_preview.rs`)

**Materials** is the fourth kind of the tree of assets. **Add > Material** makes one without textures. **Rename**, **Duplicate** and **Delete...** work as for the other kinds; the question before a delete says how many models refer to the material. A material is not dragged into the scene.

| Panel | What it does |
|---|---|
| Material preview (centre) | A sphere that wears the chosen material, its textures twice around and once from pole to pole. **Ground**, **Turntable**, **Frame the sphere**; middle button to turn, Shift + middle button to slide, wheel to go closer, F to frame |
| Material (right) | The kind; for each slot the texture of the library that it wears or **None**, **Import...** (a PNG or JPEG picture becomes a texture of the type of the slot), **Open** to see the texture, and the channel for roughness and metallic (not asked of a grayscale); then the numbers |

A change shows at once, on the sphere and on every model in the scene that wears the material, and is written to the file when the control is let go. There is nothing to save, and none of it is in the undo history.

`RG_WORKSPACE=materials/Name` opens the library on a material ([EDITOR](EDITOR.md#asset-library-uilibraryrs)).

## Drawing

The preview uses the light of the preview of the models (`model_preview.hlsl`), and the scene draws a material as part of a model ([MODELS](MODELS.md#drawing-renderermodels-shadersmodelhlsl)). The loading thread of the models reads the file and loads the textures that it refers to ([TEXTURES](TEXTURES.md#drawing-renderermodelstexturesrs-rendererpreviewtexturers)); a material takes a table of four views, and materials that wear the same texture share its memory. A texture that changes has the materials that wear it loaded again.
