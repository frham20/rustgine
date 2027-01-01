# Known issues and limits

Remove an entry in the commit that fixes it.

## Rendering

* At most two cloud layers, and no cloud crosses both. Inside a thick layer the fog is uniform. There is no ground fog.
* Right at the horizon the Sun can show through far clouds.
* Night is very dark, under clouds or not.
* Water mirrors only what is on screen, clouds included. The far sea can show faint hatching. Fine pale streaks can show on it at the horizon beside a near model with thin parts, such as a tree (seen with one imported pine; the cause has not been confirmed).
* The curve of the Earth is a matter of drawing, and at its real size shows little from low down. The air and the clouds keep the real radius whatever the setting.
* The beams of sunlight reach 14 km, and those of the clouds come from the cloud shadow map (24 km square). Under a clear or an even sky, only the land casts them.
* A thin layer of cloud seen nearly edge-on shows faint horizontal bands.
* Models change level of detail at once, which can be seen if the levels differ much; the blades of grass grow through a model that stands on the ground; the pictures that a model holds itself, without a material of the library, are not compressed in video memory ([MODELS](MODELS.md)).
* The textures of the library are compressed each time they are loaded, as the compressed blocks are not saved: models with many large ones can take seconds longer to show their materials ([TEXTURES](TEXTURES.md#compression)).
* A change of the cutout of a material does not change the coverage that the mip levels of its texture keep: that is a setting of the texture.
* Transparent materials cast no shadow, and clouds, depth of field and the beams of sunlight ignore them: they take what is behind. The water does not mirror them. Billboards and voxels draw them opaque, and the previews of the Asset Library blend them in the order of the mesh, the far faces of two-sided ones first.
* Moving the running window between an HDR and an SDR screen has not been verified.
* The particles of the effects shade each other with nothing, and pass through the lakes, rivers, roads and models that the view does not show ([VFX](VFX.md#limits)).

## Robustness

* A panic in the water worker ends the editor (`settle_map` joins it with `expect`).
* Damaged map files are refused and the open map is kept; settings values are clamped.
* A dense map is whole in memory, as there is no streaming: about 540 MB of memory and 630 MB of video memory at 8 192 cells per side, and undo keeps the previous map when one is replaced.
* With thousands of entities without a model, their markers and names cover the view.

## Technical debt

* Values shared by Rust and HLSL are kept equal by comments only (table in [RENDERING.md](RENDERING.md)); generating an HLSL header from `build.rs` would remove the risk.
* The drainage flood is sequential, so lakes are found on at most 2 048 cells per side: a dam narrower than a cell of that grid (up to 8 m on the largest maps) may not hold one.
* Rivers and lakes meet the ground as it is drawn, so far off, where the ground is coarser than a river is wide, the river shows in pieces.
* A river whose level stands far over the ground beside it, where its bank cannot be raised, is narrowed or dry there. Rivers of older maps that are moved leave their old channel dry ([RIVERS](RIVERS.md#files-and-older-maps)).
* Long functions: `Pipelines::new`, `hydrology::trace`, `Renderer::new`, `editor::app::run` (its loop), `persist::visit`, `draw_editor`.
* `RG_*` variables are read in several places rather than from one struct.
* The generator mixes `u32` and `usize` indices. It never works on more than 2 048 cells per side (`flow_factor`); check before raising that.
* About 190 `unsafe` sites, accepted: they are Direct3D calls.
