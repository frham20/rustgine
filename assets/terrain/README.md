# Road textures

The three 512 × 512 sRGB BC1 DDS tiles each contain a complete mip chain. The renderer embeds them in one texture array, which only the roads sample (`shaders/road.hlsl`): the grain of the asphalt, the gravel and the dirt. Each tile wraps independently. The DDS files use the DX10 header to record the texture format. [Microsoft DDS format guide](https://learn.microsoft.com/en-us/windows/win32/direct3ddds/dx-graphics-dds-pguide)

The built-in ImageGen tool generated one source image per tile. The source images were cropped to square tiles, corrected for periodic edges, matched to the terrain palette, and converted to mipmapped DDS.

## Source prompts

Each prompt started with the following text. The material description in the table followed `Surface:`.

> Use case: photorealistic-natural. Generate a single square seamless repeating albedo texture tile for a realistic temperate rolling hills terrain in a 3D game engine. Straight-down orthographic macro view of only the ground. Physical material fills the entire square at uniform scale and density. Diffuse flat even color under neutral light, no directional shadows, no vignettes, no specular highlights, no perspective, no uncluttered central area, no text or margins. Treat opposite edges and all corners as continuous with matching features for a seamless tile in both axes. Natural restrained color and subtle high-frequency detail. Surface:

| Tile | Material description |
| --- | --- |
| `compacted-earth.dds` | warm taupe compacted mineral earth, fine granular packed dirt and barely visible tiny stone chips. |
| `sandy-grit.dds` | weathered cool buff sandy grit with evenly distributed millimeter dark minerals and grain clumps. |
| `angular-gravel.dds` | densely scattered small angular gray limestone chips and warm brown gravel in packed soil. |
