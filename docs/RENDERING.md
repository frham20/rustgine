# Rendering

## Conventions

* World in metres, +Y up, the map centred on the origin. Camera yaw 0 looks toward −Z (`Camera::forward`), yaw grows toward +X.
* **Camera depth is reversed**, `D32_FLOAT`, infinite far plane (`Mat4::perspective_infinite_reverse_rh`, near 0.12 m and 56° vertical for the editor and the runtime; `Camera::lens` changes them, as Play from a camera entity does). Nearer is greater, the clear value is 0, the test is `GREATER_EQUAL`. **Shadow maps are conventional** (clear 1, `LESS_EQUAL`).
* The sky is where the normal target has material class 0, not where depth is 0.
* The atmosphere and the clouds work in **kilometres**, with sea level at y = 0 and the Earth radius 6360 km.
* **The land and the water are flat, and drawn round.** The vertex stages of the camera project a point lowered by `curvature × horizontal distance²` (`projectView`, `lighting.hlsli`); shadow maps, lighting, materials and the editor keep the flat place (`flattened`, `bent`). Whatever rebuilds a place from the depth must flatten it, and whatever projects a flat place with `viewProjection` must use `projectView`. The sea then ends `horizonDip()` below level: the sky lifts the rays under level (`skyDirection`) and the horizon blends follow. `pick.rs` and the gizmo apply the same drop.
* The scene is linear `R16G16B16A16_FLOAT`. HDR presents linear scRGB (1.0 = 80 nits); SDR applies a filmic curve and encodes sRGB once, in `output_ps`.
* Matrices are column-major in `cbuffer`; `glam` arrays go in as they are.

## A frame (`Renderer::record_scene` in `renderer/passes.rs`)

| # | Pass | Code | Shaders | Skipped when | Time (`Section` of `renderer/timing.rs`, as `RG_MEASURE` names it) |
|---|---|---|---|---|---|
| 0 | Models: those that were loaded come in, the CPU chooses their copies and levels, their places are copied (a copy, no draw) | `Models::receive`, `Models::show`, `Models::prepare` ([MODELS](MODELS.md)) | | no model in the scene | |
| 1 | The patches of the ground, chosen by the CPU for the camera and the cascades that are drawn ([TERRAIN](TERRAIN.md)) | `Terrain::prepare` | | | |
| 2 | Forest culling (compute): `count_forest`, `scan_forest`, `scatter_forest` for each model of each biome, a level for each copy in the forest, then `parts_forest`, a draw for each material of each level | `Landscape::prepare_forest_draws` | `forest_cull.hlsl` | views unchanged | `forest_draws` |
| 3 | Trees settle on the ground as it is drawn | `Landscape::anchor_trees` | `forest_anchor.hlsl` | neither the ground nor the place of the camera changed, and no copy is new | `anchor` |
| 4 | Grass generation (compute) | `Grass::prepare` | `grass_generate.hlsl` | grass off | `grass_gen` |
| 4a | Waves of the sea (compute): the spectrum at the time of the frame, its FFT, displacement, slopes, foam and their smaller levels ([TERRAIN](TERRAIN.md#the-open-sea-oceanrs-rendereroceanrs)) | `Ocean::record` | `ocean_spectrum`, `ocean_rows`, `ocean_columns`, `ocean_assemble`, `ocean_downsample` | no sea with waves (another vista, Ocean off, `RG_OFF=ocean`) | `grass_gen` (zone `Waves of the sea`) |
| 5 | Shadow cascades (4), then the map of what moves | `shadow_pass`, `moving_shadow_pass` | `terrain_vs`, `land_vs`, `model_vs`, `model_scattered_vs` | Sun below horizon, wireframe only, or what each map holds is kept | `shadows` |
| 6 | Cloud shadow map, 256² `R8` | `cloud_shadow_pass` | `cloud_shadow_ps` | Sun below horizon, shadow samples 0 | `shadows` |
| 6a | Particles of the effects moved (compute), then those that cast [shadows](VFX.md#shadows) drawn from the Sun into a map of 1024² | `move_particles`, `particle_shadow_pass` | `particle_simulate`, `particle_shadow_vs` / `_ps` | no effect in the scene; the map: no caster, Sun below horizon, wireframe only | `shadows` |
| 6b | Haze at the horizon, a table of 128 × 64 by the angle from the Sun and the height of the view: `horizonRadiance` reads it in passes 10 to 12 instead of marching the air at each pixel | `horizon_pass` | `horizon_table_ps` | wireframe only | `shadows` |
| 7 | G-buffer: ranges, trees, models | `scene_pass` → `RenderScene::draw_objects` | `land_ps`, `model_ps`, `model_cutout_ps` (the models of the biomes are drawn with the forest) | | `surfaces` |
| 8 | G-buffer: grass | `Grass::draw` | `grass.hlsl` | grass off | `grass` |
| 8b | G-buffer: the ground (terrain, then roads), last so that the pixels that trees, models and grass hide are not shaded. While the marks of the roads are shown it is drawn before pass 7, which then needs the depth of the ground alone | `RenderScene::draw_ground` | `terrain_ps`, `road_ps` | | `ground` (`surfaces` when drawn first) |
| 9 | Water surface target: the sea, then the lakes and rivers on the patches of the quadtree ([TERRAIN](TERRAIN.md#water-waterrs-water-inlandhlsl)) | `water_surface_pass` | `sea_vs`, `sea_ps`; `lake_vs`, `inland_vs`, `lake_ps` | no water in view (`see_water`) | `clouds` |
| 10 | Clouds at reduced resolution; after the first frame of a view, one texel in four is marched ([below](#clouds-over-frames)) | `cloud_pass` | `clouds_fresh_ps`, `clouds_reuse_ps` (`clouds_ps` for the first frame) | clouds off | `clouds` |
| 11 | Deferred lighting and sky; the Sun and the entities' lights are in `shadeSurface` | `lighting_pass` | `deferred_ps` | wireframe only (the lights: none sent, or the effect off) | `lighting` |
| 12 | Water colour | `water_pass` (copies the scene first) | `water_ps` | no water in view | `lighting` |
| 13 | Beams of sunlight: march, then lay over the scene | `god_ray_passes` | `god_rays_march_ps`, `god_rays_ps` | god rays off, intensity or samples 0, Sun at the horizon, wireframe only | `lighting` |
| 13b | Transparent surfaces of the models, drawn in any order, then put together over the scene ([below](#transparency)) | `World::glass_pass` (`renderer/transparency.rs`) | `model_glass_ps` or `model_glass_layered_ps`, then `transparency_weighted_ps` or `transparency_layered_ps` | transparency off, no transparent surface in view, wireframe only | `lighting` |
| 13c | Particles of the effects: births, motion and their order from far to near (compute, after the shadows), then a quad a particle over the scene, reading its depth without writing it ([VFX](VFX.md#how-it-runs-rendererparticlesrs-particleshlsl)) | `Particles::simulate`, `World::particle_pass` | `particle_simulate`, `particle_keys`, `particle_sort_*`, `particle_vs`, `particle_ps` | no effect near, the setting off; not drawn in wireframe only | its own zones: `Particles: motion`, `Particles` |
| 14 | Wireframe over the picture | `scene_pass` | `wireframe_ps` | mode Standard | `lighting` |
| 15 | Upscaling: the motion of each pixel since the last frame, from the depth, then from the models that moved, then FSR | `World::upscale` | `motion_camera_ps`, `motion_model_vs`, `motion_posed_vs`, `motion_model_ps`, FSR's own | upscaling off | `output` |
| 16 | Depth of field: circle of confusion at half size, gather, tent, and over the scene | `depth_of_field_passes` | `dof.hlsl` | off (the default), wireframe modes, test patch | `output` |
| 17 | Bloom down and up (≤ 6 levels) | `bloom_pass` | `bloom.hlsl` | bloom 0 | `output` |
| 18 | Output: bloom, sun rays, vignette, tone map, grain, FPS HUD | `record_output` | `output_ps` | | `output` |
| 19 | Guides of the editor: lines of the selected entity's components | `record_guides` | `guide_vs`, `guide_ps` | editor view with guides | `output` |
| 20 | Lines and dots of the road tools | `record_road_marks` | `guide_road_vs`, `guide_road_ps` | editor view with roads selected | `output` |

**Upscaling** (`renderer/upscaler.rs`, `renderer/fsr.rs`, `upscale.rs`; `motion.hlsl`). While it is on, passes 1 to 14 draw at the size of the scene (`upscale::UpscaleMode::render_size`) and passes 16 to 20 at the size of the picture. `Upscaling::jitter` shifts the camera of each frame by a part of a pixel of the scene (Halton 2, 3): `Frame::view_projection` holds the shifted matrix and `steady_view_projection` the other one, which tells whether the view stands still (the kept shadow cascades and the forest culling compare it). Textures are sampled as sharp as at the size of the picture, with `Frame::texture_detail`: its first number scales the derivatives of `SampleGrad`, its second biases `SampleBias`; **a new texture of the scene must take one of them**, except in the shadow passes, whose texels are those of the shadow map. Its third number is the pixels of the picture for one of the scene: the grass fades its blades by their size in the picture, or upscaling would thin the meadows. The motion of what stands still comes from the depth, and from the water surface where there is water; a model that moved is drawn again over it, with its places and bones of the last frame (`renderer/models/motion.rs`). What goes over the picture reads `over_constants`: the same frame without the shift, at the size of the picture. The guides need a depth of that size, which `picture_depth` writes from the one of the scene. After FSR, which takes the bindings of the command list, only what the passes of the picture need is bound again. A capture and the editor wait until a view that stands still has been accumulated (`SETTLED_AFTER`).

**Depth of field** (`renderer/dof.rs`, `dof.hlsl`), after the scene (and after the upscaling, at the size of the picture) and before the bloom, so that the bloom and the output see the blurred picture. When FSR upscales, the depth and the water are smaller than the picture and shifted by the jitter of the frame, which the lookup adds back, so that the circle of confusion does not shake. It has a root signature and a descriptor heap of its own (15 constants `b0`; a table of the scene colour, `depth` and `water`; a table of the half-size input), after which `record_scene` binds those of the scene again (`over_constants` when the scene is upscaled). The circle of confusion of a pixel is zero between the near and the far distance, and eases to the blur size over the transition on either side; the distance is that of the water where water covers the pixel. `dof_prefilter_ps` halves the colour with the signed circle that lies farthest from zero of its four pixels. `dof_gather_ps` takes 1 + 7 i samples on ring i of a disk pulled in to the polygon of the aperture, and keeps what lies behind the focus apart from what lies in front: the blur in front spills over sharp things, the blur behind does not. `dof_tent_ps` hides the rings, and `dof_composite_ps` blends the result over `color`, or over the output of the upscaling, by its alpha, so that pixels in focus keep their full detail.

**Guides** (`renderer/guides.rs`, `guides.hlsl`; editor view only). `SceneView::guides` is a list of world-space lines (`Guide`: two points, a colour, a width in pixels), made each frame by `editor/tools/visuals.rs` from the selected entity, and during Play by `editor/ui/play.rs` from what is solid ([F3](VEHICLE.md#solid-things)). After the output has written the picture of the view, one draw puts them over it: each line is a quad of two triangles built in `guide_vs` (a core of the line's width and a dark halo of one pixel on each side, in `guide_ps`), the points are placed with `projectView`, so the Earth's curve is the scene's, and the part of a line nearer than 2 cm to the eye is cut. The test is `GREATER_EQUAL` against the scene's `depth` (still the one of the frame: the lighting pass gives it back in the depth-write state), so terrain, trees, grass and water hide them and the sky does not; the depth is written, so the nearer of two lines hides the other. Alpha blended, and the colours are display-referred sRGB, put at the interface white on an HDR display (`PASS_CONSTANT_ROOT` carries the gain, zero for SDR). One vertex buffer per frame in flight, at most 8 192 lines (`MAX_GUIDES`, about 2.5 MB of each buffer); nothing is recorded without lines. `draw` (the runtime) records none. The markers and the handles of the tools are not guides: the interface draws them over everything.

**Road marks** (`renderer/road_marks.rs`, `guides.hlsl`; editor view only). `SceneView::road_marks` is what `editor/tools/spline_tool.rs` draws: lines along the roads or the rivers and dots on their points, as instances in a buffer for each frame in flight that grows with them, so none is left out. Only the land hides them, and what it hides is faint, not gone. So while there are any, `scene_pass` copies the depth right after the land and the roads (`Targets::keep_ground`), before the trees, the grass, the models and the water. `guide_road_ps` compares the middle of the mark with the farthest of five pixels of that copy, with a margin of 1 m and 1 % of the distance. The marks take the lift of the deck under them (`deckLift`, `road_lift.hlsli`), but not the one that an intersection gives the ends of its roads.

The editor then lays the view and the marks of its tools on the back buffer (`draw_editor`, `renderer/overlay.rs`, `overlay.hlsl`), under the interface of GPUI ([ARCHITECTURE](ARCHITECTURE.md#the-interface-of-the-editor)), and the HDR calibration patches. `draw` and `draw_editor` share the output (`record_output`), and the back buffer and its capture (`Presenter::begin` and `finish`). It also draws what the Asset Library shows, in the same frame: the preview of a tree or of a model ([TREES](TREES.md#preview)), or the test patch of a biome, a second `World` with all the passes of a scene ([ARCHITECTURE](ARCHITECTURE.md#gpu-ownership-and-synchronisation)).

What each shader does, briefly:

* `deferred_ps`: sky (atmosphere, clouds, Sun disk, sea or ground below the horizon) or surface (`shadeSurface`: GGX sun, sky fill, shadows × cloud shadows), bed seen through water (`throughWater`, Beer-Lambert per channel), aerial perspective, clouds in front.
* `god_rays_march_ps`: at a quarter of the scene's size, the haze along each view ray and how much of it the Sun reaches (shadow cascades, cloud shadow map), in a 2 × 2 pattern of offsets.
* `god_rays_ps`: a tent filter over that pattern, then `colour × share + light` blended over the lit scene: air lit more than the clouds' mean brightens; air in shadow is left alone, so no dark beams hang under the clouds.
* `clouds_ps`: each layer is marched with a few samples toward the Sun; `silverLining` then adds, from the ray's transmittance alone, the light that a thin fringe sends on near the Sun.
* `water_ps`: refraction of the bed, Fresnel, screen-space reflection with the sky as fallback for every ray that touches nothing, clouds, Sun glitter, shore fade, foam, horizon blend. On the sea with waves, the variance of the slopes that a pixel does not show sets the Fresnel term (Bruneton 2010), the height and the blur of the mirrored sky and the width of the glitter; rays are traced along a flatter wave and only toward where there can be land; light crosses the crests toward an eye that faces the Sun; surf runs along the shore.
* `sea_vs`, `sea_ps` (`ocean_surface.hlsl`): squares of 32 × 32 cells around the camera, ever larger farther out, moved by the waves, and their normal, foam and motion ([TERRAIN](TERRAIN.md#the-open-sea-oceanrs-rendereroceanrs)).
* `output_ps`: the only place with tone mapping.
* `terrain_ps`: the stack of layers of the ground, placed from height, slope and the landform maps, with the paint over it ([TERRAIN](TERRAIN.md#ground-materials-terraingroundrs-renderergroundrs-ground_stackhlsli)), the checker and the materials (`geology.hlsli`), grass tint shared with the blades.
* `road_ps` (`road.hlsl`): asphalt, gravel or dirt on the deck, then the shoulder, which goes into the colour that `terrain_ps` gives the ground there ([ROADS](ROADS.md#the-picture-roadsmeshrs-rendererroadsrs)).

### Clouds over frames

The first frame of a view marches every texel of `clouds` (`clouds_ps`). Each frame after it marches one texel of each square of four, a different one at each (`clouds_fresh_ps`, at half the size), then makes the picture (`clouds_reuse_ps`): the marched texels as they are, the others from the copy of the last frame's picture, at the place where that frame saw them (`previousViewProjection`, with the distance that the marched texels around tell). A texel of the last frame whose march the land stopped elsewhere is left out, and the marched ones fill in where none is left. When the camera moves far enough in a frame to misplace an old texel, it is kept within the range of the marched ones around it. A camera that stands still so gets the same picture as a full march; what moves in the sky is up to three frames old.

The march is bound by its longest rays more than by the number of texels, so a quarter of the texels costs about 60 % of them all.

## Transparency

A material that is **Transparent** ([MATERIALS](MATERIALS.md)) is left out of the G-buffer, the depth, the shadow maps and the motion vectors, and drawn after the scene is lit (pass 13b), with the depth test and no depth write. `seeThrough` (`model.hlsl`) lights it as the deferred pass lights the other surfaces (`shadeSurface`, the air, the water in front of it) and returns its colour already scaled by the share of the pixel that it covers: its opacity times the alpha of its colour picture. The body fades with the opacity; what it mirrors does not, and covers more at grazing angles. Its cutout still cuts, and a two-sided material shows both faces. Seen from behind, a transparent face turns its whole normal, where an opaque one turns only the part of it along the face (`inside`, `bump.hlsli`), which would show each triangle of a curved pane.

The order of the triangles does not matter (`transparency.hlsli`, `transparency.hlsl`). The quality (Settings › Transparency, `TransparencyQuality`) is one of:

| Quality | How | Extra video memory, a pixel of the scene |
|---|---|---|
| Low (weighted blend) | a sum weighted by depth and the share that the surfaces let through (McGuire and Bavoil, 2013). The colour of a front layer and of what is behind it mix, the more so when their depths are close | 11 bytes: the two targets of the blend and the mask for FSR |
| Medium, High (default), Ultra | each fragment goes into a list of its pixel; the resolve sorts the 8, 16 or 32 nearest and blends the farther ones together behind them | 15 bytes, and a pool of 16 bytes a fragment for 2, 4 or 8 fragments a pixel on average |

The pool is shared by all pixels and holds at most 2^24 fragments (256 MB). At 1920 × 1080, High takes 133 MB of pool. A fragment that finds it full goes into the weighted blend, which the resolve lays behind the list. The resolve reads at most 256 fragments of a pixel, and empties the lists as it reads them. The targets and the pool are made the first time a transparent surface is in view and again when the size or the quality changes, so a scene without any costs nothing. Off (`RG_OFF=transparency`), these materials are drawn opaque, as the other surfaces.

The resolve also writes a reactive mask (the share that is covered, at most 0.9) for FSR, which has no motion vector for these surfaces.

## Targets (`renderer/targets.rs`)

| Target | Format | Size |
|---|---|---|
| `color`, `color_copy` | `SCENE_FORMAT` (RGBA16F) | scene |
| G-buffer 0: albedo (sRGB), metallic | `R8G8B8A8_UNORM_SRGB` | scene |
| G-buffer 1: octahedral normal, roughness, material class | RGBA16F | scene |
| `depth` | `D32_FLOAT` | scene |
| `water`: normal x/z, distance along view, kind | `R32G32B32A32_FLOAT` | scene |
| the sea with waves, made when it is first drawn: what the waves moved since the last frame and the variance of their slopes that the normal does not hold; its own copy of the depth, against which the sea hides itself | `R16G16B16A16_FLOAT`, `D32_FLOAT` | scene |
| `clouds`: premultiplied light, transmittance; how far the march of each texel went; a copy of both from the last frame | RGBA16F, `R32_FLOAT` | scene / divisor (8, 4, 2, 1) |
| the clouds marched this frame, and how far what they see lies | RGBA16F, `R16_FLOAT` | half of `clouds` |
| transparency, made when it is first needed: weighted sum, share that goes through | RGBA16F, `R16_FLOAT` | scene |
| `reactive`: what FSR takes from the new frame, written by the transparency and the particles; made when one of them is first drawn | `R8_UNORM` | scene |
| lists of the transparent fragments (the layered qualities): first of each pixel, pool, count | `R32_UINT`, buffers of 16 bytes a fragment and of 4 bytes | scene; 2 to 8 fragments a pixel |
| `god_rays`: lit and whole scattering, distance, mean sunlight | RGBA16F | scene / 4 |
| `bloom` mips | RGBA16F | half of the picture and down |
| `motion` of the upscaling: from a pixel to where it was, in coordinates of the picture | `R16G16_FLOAT` | scene |
| `output` of the upscaling, and the depth for what goes over it | RGBA16F, `D32_FLOAT` | picture |
| depth of field, made when it is first on: two halves of the picture (colour, then circle of confusion or cover) | RGBA16F | picture / 2 |
| shadow array | `D32_FLOAT`, 4 layers | 512 to 4096 |
| shadow map of what moves | `D32_FLOAT` | 1024² (4 MB) |
| cloud shadow | `R8_UNORM` | 256², 96 m per texel, on the water-level plane |
| haze at the horizon | `SCENE_FORMAT` | 128 × 64 |
| view (editor) | swap chain format | viewport |

The *picture* is the window or the view, and the *scene* is what is drawn to make it: the same size, unless it is upscaled.
| preview of a tree, a model or a texture: colour and depth at 4 samples, resolved picture (`renderer/preview.rs`) | `R8G8B8A8_UNORM`, `D32_FLOAT` | preview panel |

Material classes (`gbuffer.hlsli`): 1 standard (the models and asphalt), 2 matte ground (the land and the plants). Both take the same light from the Sun, the sky and the ground; the matte one has a weaker highlight and no reflection of the sky. Water kinds: 0 lake or sea, 1 river, 2 to 3 foam, -1 to 0 the foam of the sea. A billboard is either of the two plus 3: it is no metal, and keeps where the metal would be the share of the Sun that reaches it through the rest of its model (its atlas holds it, [MODELS](MODELS.md#billboards-modelsimpostorrs)), and where the roughness would be how far toward the Sun its shadow is looked up.

### Specular

A material has a **Specular** of 0 to 1, which scales the highlight that the Sun and the lights of the entities leave on it (GGX, `surfaceResponse`), and what that highlight takes from the diffuse light: 0 is a plain matte surface, 1 what a surface was before. The reflection of the sky on the standard class is not a highlight and stays. The G-buffer has no channel for it: a surface that loses some is written under its class, by up to `SPECULAR_SPAN` (0.5) for all of it (`classWithSpecular`, `gbuffer.hlsli`), and `deferred.hlsl` reads it back. Models take it from their material (`MaterialConstants`), voxels keep it in the red of their surface picture, the layers of the ground in bits of their flags, blended by their shares, and a road takes that of the ground where it goes into it. Transparent surfaces have it too. **Billboards and the blades of grass do not**: they keep all of their highlight.

## Descriptors and root signatures

`renderer/layout.rs` gives every slot of the three heaps (RTV, DSV, shader resources); the last ones belong to the overlay of the editor (`OVERLAY_SRV`: one for each `Texture` of `interface/sketch.rs`).

Main graphics root signature (`pipeline.rs`, `signature`):

| Root index | Constant | Content |
|---|---|---|
| 0 | | CBV `b0`: `Frame` |
| 1 | `PASS_CONSTANT_ROOT` | one constant `b1` (projection, draw flags, bloom level size or count, cloud shadow size) |
| 2 | | table `t0` (scene colour, cloud layer, bloom source) |
| 3 | | table `t1` shadow array, `t20` shadow map of what moves, `t17` shadow map of the particles |
| 4 | `GRASS_PATCHES_ROOT`, `ROAD_SECTIONS_ROOT`, `WATER_VERTICES_ROOT` | root SRV `t2` (grass patches, tree instances, places of the models, sections of the roads or vertices of the lakes and rivers) |
| 5 | `TERRAIN_PATCHES_ROOT` | root SRV `t7`: the patches of the ground of the view being drawn, or those of its water |
| 6 | `TERRAIN_SURFACE_ROOT` | table `t3`, `t4`: the heights and the normals of the ground, for every stage, bound for the whole frame |
| 7 | | table `t9`–`t11` G-buffer and depth |
| 8 | `TERRAIN_TEXTURES_ROOT` | table `t12` pictures of the roads **or** cloud noise (rebound by the cloud passes) |
| 9 | `INSTANCE_BASE_ROOT` | constant `b2` |
| 10 | `GRASS_STATS_ROOT` | root SRV `t13` |
| 11 | `CASCADE_ROOT` | constant `b3` |
| 12 to 15 | `CLOUD_SHADOW_ROOT`, `LANDFORMS_ROOT`, `WATER_SURFACE_ROOT`, `WATER_CLOUDS_ROOT` | tables `t15`, `t16`, `t18` and `t353` (what the waves of the sea moved and the variance of their slopes), `t19` |
| 16 | `TREE_LIST_ROOT` | root SRV `t14`: the indices of the trees that the culling kept at the level and view being drawn, or of the first place of each copy of the models |
| 17 | `MODEL_PICTURES_ROOT` | table `t22` to `t25`: the colour, the normals, the roughness and the metal of a model's material |
| 18 | `MODEL_MATERIAL_ROOT` | eleven constants `b4`: the rest of that material |
| 19 | `GROUND_PICTURES_ROOT` | table `t201` to `t344`: the colours, normals and roughness of the materials of the 16 layers of the ground, then of their near details and of their far ones, a table for each frame slot |
| 20 | `GROUND_PAINT_ROOT` | table `t80`: the paint of the ground, for every stage |
| 21 | `GRASS_PICTURES_ROOT` | table `t81` to `t200`: the colours (from `t81`), normals (`t121`) and roughness (`t161`) of the materials of the blades of grass and of the 4 plants of each of the 8 biomes of the ground, a table for each frame slot |
| 22 | `CLOUD_HISTORY_ROOT` | table `t26` to `t29`: the clouds of the last frame and how far their march went, the texels marched in this one and how far what they see lies |
| 23 | `HORIZON_ROOT` | table `t21`: the haze at the horizon |
| 24 | `FRAGMENTS_ROOT` | table `u2` to `u4`: the lists of the transparent fragments |
| 25 | `OCEAN_ROOT` | table `t350` to `t352`: the displacement and the slopes of the waves of the sea, and the depth of the water beyond the map |

Static samplers: `s0` shadow comparison, `s1` anisotropic wrap, `s2` linear wrap (clouds), `s3` anisotropic clamp (landforms, normals of the ground, bloom), `s4` linear wrap and `s5` anisotropic wrap (waves of the sea).

Other root signatures: the resolve of the transparency (`ResolvePipelines`: one constant `b0`, a table `t0`, `t1` of the two targets of the blend, a table `u2` to `u4` of the lists), normals of the ground (`NormalPass` in `terrain/surface.rs`, with a heap of its own, when the relief changes), forest compute (`Pipelines::new`: `forest_root` for the anchoring, which reads the ground through `terrain_surface_table`, `cull_root` for the culling, which reads the stands, the trees and the parts of a model, and writes the counts, the lists and the commands), grass compute (`grass/compute.rs`), waves of the sea (`OceanPipelines`: 17 constants `b0`, the amplitudes `t0`, a table `u0` to `u4`), overlay (`renderer/overlay.rs`), previews (`renderer/preview.rs`: constants `b0`, constants `b1` with whether needles are drawn, the material of a model or the view of a texture, table `t0`–`t2` with the needle card, the bark colour and the bark normal, the pictures of that material, or that texture; static samplers `s0` linear clamp, `s1` anisotropic wrap).

Surface pipelines come in three variants (`SurfacePipelines`: geometry, depth, wireframe). Grass uses mesh shaders when supported, else instancing (`--grass-path`). The generation cuts a cell of grass into patches of up to `MAX_BLADES` (32) blades for instancing, and the mesh path cuts those into groups of `MESH_BLADES` (8), which grow the same blades: a group of 64 vertices is drawn three times faster than one of 256 (RTX 3080).

## Shaders and the build

`build.rs` compiles each entry point with `-WX -O3`, all in parallel, into `OUT_DIR`; `shader!("name")` embeds it. **The source file is chosen from the entry name** by the chain of `if`s in the `compile` closure: a new entry needs a line in `entries` and a name that maps to the right file (or a new branch).

HLSL trap: `condition ? f() : g()` evaluates both sides. Put costly work under `[branch] if`.

## Frame constants

`Frame` in `src/scene.rs` and `cbuffer Frame` in `shaders/lighting.hlsli` are the same block written twice, **in the same order**, under HLSL packing rules (a `float4` starts a new 16-byte row). Add fields at the end, or use a free component. The overlay and compute passes have their own constants.

## Values kept equal by hand

| Value | Rust | HLSL |
|---|---|---|
| Frame block | `scene.rs` `Frame` | `lighting.hlsli` |
| A fragment of the lists, 16 bytes | `renderer/transparency.rs` `FRAGMENT_BYTES` | `Fragment` in `transparency.hlsli` |
| Most layers sorted | `scene.rs` `TransparencyQuality::layers` | `MAX_LAYERS` in `transparency.hlsl` |
| Cascade count 4 | `scene.rs` `SHADOW_CASCADES` | `lighting.hlsli` (`lightProjection` has one more, for what moves), `forest_cull.hlsl` |
| Lights per frame 32 | `scene.rs` `MAX_LIGHTS` (the array of `Frame` holds three `float4` each) | `lighting.hlsli` `lights[96]` |
| Waves of the sea: 3 cascades of 256 × 256, cells of a square 32, reach of a square 6 sides | `ocean.rs` `CASCADES`, `SIZE`, `CELLS`, `SQUARE_REACH` | `ocean.hlsli`, `ocean_sim.hlsl`, `ocean_surface.hlsl` |
| Constants of the waves | `renderer/ocean.rs` `Constants`, `pipeline.rs` `OCEAN_CONSTANTS` | `cbuffer Ocean` in `ocean_sim.hlsl` |
| Quads of a patch 32, bits of a patch | `terrain/quadtree.rs` `PATCH_CELLS`, `Lod::pack` | `terrain_surface.hlsli`, `terrain_vs` |
| Choice of the levels, and where they slide (0.7) | `terrain/quadtree.rs` `Lod::splits`, `MIN_DETAIL` | `terrain_surface.hlsli` `groundLevel`, `MORPH_START` |
| Threads of the normals 8 × 8 | `terrain/surface.rs` `GROUP` | `terrain_normals.hlsl` |
| Grass blades and groups | `grass.rs` `MAX_BLADES`, `MESH_BLADES`, `grass/compute.rs` `GROUP_WIDTH` | `grass_common.hlsli`, `grass_generate.hlsl` |
| Grass plants: their number, rows, shapes and flags | `scene.rs` `GrassSpecies`, `renderer/grass_looks.rs` | `grass.hlsl`, `grassSpecies` in `lighting.hlsli` |
| Grass biomes: their number, colour and height; the biome of each layer | `terrain/ground.rs` `MAX_BIOMES`, `scene.rs` `GrassBiome`, `GroundConstants::biomes` | `grassBiomes` and `groundBiomesLow`/`High` in `lighting.hlsli`, `ground_paint.hlsli`, `grass.hlsl` |
| Grass wind period | `scene.rs` `WIND_PERIOD` | `grass.hlsl` (0.65 rad/s) |
| Levels of the forest 8 and their order | `models/model.rs` `MAX_LEVELS`, `renderer/scenery/mod.rs` `LODS_PER_VIEW` and the fourteen root constants of `Cull::constants` (`FOREST_CONSTANTS`: the eight distances at which the levels of the model end, the stand count and the tree count, the space that a copy takes and the reach past the stands) | `forest_cull.hlsl` `LODS`, `ForestCull` |
| Shading of a material (surface, billboard, voxels) | `models/model.rs` `Shading`, `renderer/models/mod.rs` | `model.hlsl` |
| Material, places and vertices of the models | `renderer/models/mod.rs` `MaterialConstants` and the bits above it, `batches.rs` `Placement`, `models/model.rs` `Vertex` and `Skin` | `model.hlsl`; the material in `model_preview.hlsl` too |
| Vertices of the roads | `roads/mesh.rs` `RoadVertex`, `pipeline.rs` `road_layout` | `road.hlsl` `Vertex` |
| What the roads cover | `roads/cover.rs` `Piece`, `Cover::table`, `OVERLAP_M` | `road_cover.hlsli` |
| Scale of the beams of sunlight 4 | `renderer/layout.rs` `GOD_RAYS_DIVISOR` | `god_rays.hlsl` `RAYS_DIVISOR` |
| Cloud shapes and constants | `clouds.rs` `Shape`, `CloudSettings::constants` | `clouds.hlsli` |
| Preview constants and view modes | `renderer/preview.rs` `Constants` | `preview.hlsli` |
| View of a texture, its channels and flags | `renderer/preview/texture.rs` `View`, `Channels` | `preview_texture.hlsl` |
| Vertices of the previews | `trees/model.rs` `Vertex`, `models/model.rs` `Vertex` | `tree_preview.hlsl`, `model_preview.hlsl` |
| Root and slot indices | `pipeline.rs`, `renderer/layout.rs` | the `register(...)` of each shader |

A mismatch compiles and runs: it shows as a wrong picture or a device removal.

## Shadows

Four cascades of radius 120, 650, 3 200 and 18 000 m around the camera (`Frame::configure_scenery`), snapped to texels in a fixed light basis, 3×3 PCF, blended over the last 14 %. A cascade is kept, with the matrix that drew it, while the camera stays within 2 % of its radius of where it was drawn: the margin of its box (`renderer/shadow_cache.rs`). Past that it is drawn again, at most one cascade a frame unless the camera jumps, and turning draws nothing. While the camera moves, a box that is drawn is put ahead of it, by up to 0.8 of the margin (the way of 30 frames) and by whole texels, so the camera has up to 1.8 margins to cross before the next drawing: at 18 m/s and 100 frames a second the first cascade is drawn every 4 m or so instead of every 2.4 m, and the last every 650 m. Once the view has stopped for six frames, the cascades drawn from elsewhere are drawn again, one a frame. All of them are drawn when what casts the shadows changes: the models of the scene, the ground after an edit or a change of its detail, the forest (its [undergrowth](BIOMES.md#undergrowth) following the camera only when what it sows is within reach), the Sun or the size of the map; **a new source of change in casters must call `ShadowCache::redraw`.** What lags behind a moving camera is only the detail of the casters, the level of the trees and of the ground, which follows the camera. `RG_SHADOWS_EVERY_FRAME` keeps nothing.

**What Play moves** (`ModelInstance::moving`: the vehicles that the game shows, the entities that run a logic and those under them, the model being dragged in) is left out of the cascades and drawn into a map of its own (`renderer/models/moving.rs`), 1024² around those casters and fitted to them: the half width of its box is one of 4 to 48 m, its place snaps to its texels. `visibility` and the beams of sunlight take the darker of the two. The map is drawn again when what it holds or its box changes, so a moving Jeep costs its own few draws and not the forest, and a resting one nothing. Casters that do not fit in the widest box with the nearest ones go back into the cascades, and every cascade is then drawn again while they move.

## Lights of the entities

Point and Spot lights of the scene's entities (`SceneView::lights`, made by `view_panel::scene_lights` from the world; `--runtime`, the biome patch and the tree preview send none) are in the lighting pass, with no pass of their own. `Frame::set_lights` keeps those whose reach touches the frustum, then the 32 that light the camera's place most (intensity over squared distance), and says how many it left out (the status bar shows it). They fill the end of `Frame`: a count, then per light the place and range; the colour times the intensity and the cosine of the inner cone; the direction and the cosine of the outer cone (-2 for a point).

In `shadeSurface`, `surfaceResponse` is the GGX response shared with the Sun, and `entityLights` loops over the lights: one test of distance against the range rejects a light that does not reach, then `irradiance = window / (d² + 1)` with `window = (1 − (d / range)⁴)²`, times a smoothstep for a spot between 80 % and 100 % of its half angle. The intensity is the irradiance at one metre in the Sun's unit (5 at noon, before the factor of 0.65 of `shadeSurface`, which the lights share), so exposure and the tone map treat both alike; a light of 100 matches the noon Sun at 4.5 m. The surfaces of the G-buffer are lit (terrain, trees, grass, and the bed seen through water); **the water surface, the clouds and the haze are not**, there is no halo, and **no light casts a shadow**: one shines through a hill or a tree, and only the cosine keeps it off the back of a surface. The blades of grass are the exception: `grass_ps` writes a material between `MATERIAL_MATTE_GROUND` (2) and `MATERIAL_GRASS` (3), and what is above 2 is the share of the light of the entities that takes a cosine wrapped round the normal, `0.5 + 0.5 n·l`, without a specular term, so that a lamp near the ground, such as a headlight, lights the grass evenly and from both sides. The share falls to 0 as the blades fade into the ground. The Sun keeps the plain cosine. So a light under a crest also reaches the grass behind it. Haze (`aerialColor`) and the tone map come after, as for the Sun. Off (`Effects::lights`, Settings › Lights, `lights_enabled`; `RG_OFF=lights`), no light is sent, and `lightCount` 0 skips the loop. Cost: [PERFORMANCE](PERFORMANCE.md).

## HDR

`Output::detect` asks DXGI about the monitor under the window once a second (`DisplayCheck`). HDR uses an RGBA16F swap chain. `HdrSettings` holds what the user calibrated (interface white, scene white, peak); unset values follow the display. The editor takes the Windows SDR content brightness as white; the runtime 160 nits. `--sdr` and `--capture` force SDR.
