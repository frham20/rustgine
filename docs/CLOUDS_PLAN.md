# Cloud types and adjustable height

## Where we start

One volumetric layer between fixed altitudes, 1500 m and 3300 m above sea
level (world `y = 0`, the zero of the atmosphere and of the camera height).

- A 64³ noise texture gives the shape, the fine erosion and the weather.
- The sky is marched at a quarter of the resolution (40 samples, 4 toward the
  Sun), then composited, hazed and used by the god rays and the water.
- A 256² map holds the shadows of the clouds on the ground.
- Settings: cloud cover, resolution and the three sample counts. The wind is
  fixed, 12 m/s along +x.
- Cost on a 16 km map: 0.3 to 1.3 ms per frame, depending on the view.

## Goal

Choose the kind of sky, and set where the clouds are. The default stays the
present sky, to the pixel.

## Design

**Two layers**, each with its own shape, base altitude, thickness, cover,
density, size and detail. Two covers the usual skies (heaps under cirrus) at a
bounded cost. Layers are composited by their distance, so that they look right
from below, from between them and from above.

**Five shapes**, which the shader knows:

| Shape | Kinds | Technique |
| --- | --- | --- |
| Heaps | cumulus humilis, mediocris, congestus | the present noise, flat base and domed top; the thickness sets the kind |
| Towers | cumulonimbus | cells on a jittered grid: a column of lumpy noise that spreads into a flat anvil downwind, dark base; analytic distance to skip empty air |
| Sheet | stratus, stratocumulus | wide, flat and nearly even layer; the detail breaks it into rolls |
| Puffs | altocumulus, cirrocumulus | small cells from the erosion noise in a thin layer |
| Streaks | cirrus, cirrostratus | one thin shell, noise stretched and bent along the wind, translucent, with a faint 22° halo |

**Presets** fill both layers: fair cumulus (default), cumulus congestus,
cumulonimbus, stratus, stratocumulus, altocumulus, cirrus, cumulus and cirrus.
Any change afterwards reads as "Custom".

**For the whole sky:** wind speed and direction, seed (with a random button),
silver lining, ambient light, base darkening and forward scattering.

**Height** is in metres above sea level. The planet is a sphere of 6360 km, so
a layer meets the horizon as it should. Higher layers are seen farther, as far
as ten times their top, at least 64 km.

## Consistency

- Ground shadows add up both layers; high layers shade very little.
- The haze, the god rays, the water and the Sun's disk read the composited sky.
- "Enabled" still turns every cloud pass off.

## Cost

Heaps as today. Towers skip the empty air between cells. Streaks take a few
samples per pixel. Two volumetric layers cost about twice one. Target: at most
1.5 ms per frame for the clouds with the presets at the default quality, which
can be lowered in the settings.

## Steps

1. Layers, heights, wind and seed in the constants and the shaders, with the
   default unchanged.
2. Heaps and their presets.
3. Towers.
4. Sheet and puffs.
5. Streaks.
6. Settings panel and saved settings.
7. Measurements and documentation.
