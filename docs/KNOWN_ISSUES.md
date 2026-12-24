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
* Models change level of detail at once, which can be seen if the levels differ much; the blades of grass grow through a model that stands on the ground; the pictures of a model are not compressed in video memory ([MODELS](MODELS.md)).
* Moving the running window between an HDR and an SDR screen has not been verified.

## Robustness

* A panic in the water worker ends the editor (`settle_map` joins it with `expect`).
* `RG_WATER` with fewer than four values panics (measurement only).
* Damaged `.rgterrain` files are refused and the open map is kept; settings values are clamped.
* A dense map is whole in memory, as there is no streaming: about 540 MB of memory and 630 MB of video memory at 8 192 cells per side, and undo keeps the previous map when one is replaced.
* With thousands of entities without a model, their markers and names cover the view.

## Technical debt

* `Renderer::draw` and `draw_editor` duplicate the recording of the output and of the capture.
* Values shared by Rust and HLSL are kept equal by comments only (table in [RENDERING.md](RENDERING.md)); generating an HLSL header from `build.rs` would remove the risk.
* The drainage flood is sequential, so water is followed on at most 2 048 cells per side: a dam or a ditch narrower than a cell of that grid (up to 8 m on the largest maps) may not change a river.
* Long functions: `Pipelines::new`, `hydrology::trace`, `Renderer::new`, `editor::app::run`, `persist::visit`, `draw_editor`.
* `RG_*` variables are read in several places rather than from one struct.
* The generator mixes `u32` and `usize` indices. It never works on more than 2 048 cells per side (`flow_factor`); check before raising that.
* `generator/erosion.rs` would read better split in three.
* About 190 `unsafe` sites, accepted: they are Direct3D calls.
* Stale comments: `BrushTool` says that the panel selecting the other tools is not written; `renderer/layout.rs` calls the terrain table three entries long; the header of `editor/measure.rs` refers to `README.md` for the variables, which are in [PERFORMANCE.md](PERFORMANCE.md).
