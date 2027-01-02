# Materials

A material says what a surface is made of. The library keeps each one as a `.material.toml` file of the [content folder](CONTENT.md), and the models refer to them ([MODELS](MODELS.md)), as the trees do for their bark ([TREES](TREES.md#bark)). There is one kind, the **PBR** material. The data and the file are in `src/materials/` (no Direct3D).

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
| Specular: how much of the highlights of the Sun and of the lights shows ([RENDERING](RENDERING.md#specular)) | 0 to 1 | 1 |
| Relief (strength of the normal map) | 0 to 4 | 1 |
| Tiling across and down | 0.01 to 100 | 1 |
| Cut out under (alpha) | 0 to 1; 0 cuts nothing | 0 |
| Transparent | yes or no: the surface is seen through ([RENDERING](RENDERING.md#transparency)) | no |
| Opacity, of a transparent material | 0 to 1; multiplies the alpha of the colour picture | 0.5 |
| Two-sided, Green down | yes or no | no |

A slot that gets its first texture sets the number that multiplies it to 1 (white for the colour). Roughness and metallic also keep the channel that they read, for a texture of packed channels.

## File `Name.material.toml` (`materials/file.rs`)

[TOML](CONTENT.md#text-files-text_filers). The slots are tables, absent when empty; the comment beside an identity is the name that the texture had when the file was written.

```toml
version = 1
id = "9f3a61c2d07b4e18"
color = [0.5, 0.5, 0.5]        # linear
metallic = 0.0
roughness = 1.0
specular = 0.0                 # only for a material with fewer highlights than the 1 of most
normal_strength = 1.0
tiling = [2.0, 2.0]
cutoff = 0.0
double_sided = false
green_down = false
transparent = true             # this key and the next only for a transparent material
opacity = 0.4

[maps.base_color]              # or normal, roughness, metallic
texture = "51c09a77e2b4d310"  # Limestone color

[maps.roughness]
texture = "07aa41c3be90f12d"  # Limestone ORM
channel = "g"                  # r, g, b or a
```

`Pbr::content` hashes the numbers, the identities of the textures and the channels: it is how an import knows a material that the library already has.

## Library (`editor/material_library.rs`)

One file per material. The name of a material is the name of its file and may change; its identity does not, and is what the models keep. A damaged file, or a copy of another made outside the editor, is not listed, and the library says so.

**Import.** Each material of an imported model becomes one of the library ([MODELS](MODELS.md#import-modelsusdrs-modelsusdmaterialsrs-modelsusdskeletonrs)), under its name in the file, or the name of the model if the file gives none. Its pictures become [textures](TEXTURES.md) of the library first, and it refers to them. One that has the same numbers and textures as a material of that name (or that name and a number) is that material: two models made from the same file share them. So do two models from unrelated files whose materials agree in both, such as two plain grey ones called `Metal`, and a change to one shows on both. Else a taken name gets a number. That is what the `import_model` and `reimport_model` tools of [MCP](MCP.md) do; an import from the interface asks instead.

**Names that the library has** (`editor/import_names.rs`). Before it adds anything, an import from the interface lists, in a dialog of the Asset Library, the materials and textures that it would add under a name that the library has, whatever the letter case. A texture is named after its material and its slot (`Wood color`), not after the picture in the USD file. The dialog has one line for each, with its choice: **Existing**, the asset of the library, the default when it holds the same, or **New**, a new asset named after the model (`Chair Wood`), the default otherwise, which the model and its new materials then refer to. The tooltip of a line says whether the library holds the same. **New** always adds an asset from what the file holds, even if the library has the same elsewhere. A material added as new takes textures of its own from the file, and its textures can then be set back to **Existing** one by one. **All existing** and **All new** set every line. A material that is taken from the library keeps its own textures, so those that only it would wear are greyed. **Cancel** calls the whole import off, and nothing is written. A material that an import again keeps (below) is not asked about. In a material without a conflict, a texture whose name is free and that holds the same as one of another name is that texture, without a question.

### Files read again

A material that a model keeps when its file is read again (`import_names::refresh`) keeps its numbers, and takes the pictures of the file that changed, such as the leaves of a tree that was exported again with another tone. The model text records what the file held for each slot (`file_pictures`, the checksums of the pictures).

* A texture takes the new picture only if it still holds what the file gave before: one whose picture was changed, or another texture chosen for the slot, stays. A model that was imported before this was recorded has its textures taken for unchanged if they came from a file of the same name.
* The texture is written over, and keeps its identity, its name and its settings. If something else wears it and is not to have the same picture, the material gets a new texture instead.
* A material that another model wears is not changed: this model gets a copy of it, named after the model, that wears the new pictures.
* A slot that the file gains or loses is left as the material has it.

The remarks of the model say what was taken.

## In the Asset Library (`editor/ui/material_panel.rs`, `editor/ui/material_preview.rs`)

**Materials** is the fourth kind of the tree of assets. **Add > Material** makes one without textures. Renaming, copying and deleting work as for the other kinds; the question before a delete says how many models and trees refer to the material. A material is not dragged into the scene.

| Panel | What it does |
|---|---|
| Material preview (centre) | A sphere that wears the chosen material, its textures twice around and once from pole to pole. **Ground**, **Turntable**, **Frame the sphere**; middle button to turn, Shift + middle button to slide, wheel to go closer, F to frame |
| Material (right) | The kind; for each slot the texture of the library that it wears or **None**, with its thumbnail, under a line with the name of the slot and the buttons that import a PNG or JPEG picture (it becomes a texture of the type of the slot), open the texture and take it out; the channel for roughness and metallic (not asked of a grayscale); then the numbers |

A change shows at once, on the sphere and on every model in the scene that wears the material, and is written to the file when the control is let go. There is nothing to save, and none of it is in the undo history.

`RG_WORKSPACE=materials/Name` opens the library on a material ([EDITOR](EDITOR.md#asset-library-uilibraryrs)).

## Drawing

The preview uses the light of the preview of the models (`model_preview.hlsl`), and the scene draws a material as part of a model ([MODELS](MODELS.md#drawing-renderermodels-shadersmodelhlsl)) or as a layer of the ground ([TERRAIN](TERRAIN.md#ground-materials-terraingroundrs-renderergroundrs-ground_stackhlsli)), where it wants a texture that repeats without a seam. The loading thread of the models reads the file and loads the textures that it refers to ([TEXTURES](TEXTURES.md#drawing-renderermodelstexturesrs-rendererpreviewtexturers)); a material takes a table of four views, and materials that wear the same texture share its memory. A texture that changes has the materials that wear it loaded again.
