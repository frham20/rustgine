# Atmosphere look: plan

Goal: come close to a reference picture given by the owner: a wide view from about 700 m toward a sun 20° above the horizon. A small bright disk with a wide warm aureole and a faint star of rays; a sky that goes from cream around the sun to deep navy on the far side; a warm band on the horizon and a blue-violet haze that dissolves the ground into it; back-lit cumulus with bright rims; water with a glittering column under the sun that melts into the haze; dark corners, soft highlights.

## Where the engine stands

| Part | Now | Gap |
|---|---|---|
| Sun (`deferred.hlsl`) | 0.53° disk at 20 units, no bloom | a few pixels of white dot, no glare |
| Sky (`atmosphere.hlsli`) | Rayleigh single scattering only | no aureole at all, the anti-solar side is as bright as the solar side |
| Haze (`aerial.hlsli`) | valley aerosol toward `horizonRadiance` | grey-blue, no warmth toward the sun, a visible step between the horizon and the sky above |
| Clouds (`clouds.hlsli`) | one Henyey-Greenstein lobe, g = 0.6 | flat, no silver lining, covers most of the sky |
| Water (`water.hlsl`) | sky mirror, a soft glint only when the sun is off screen | no column of glitter |
| Output (`scene.hlsl`) | ACES fit (SDR), soft knee (HDR) | no bloom, glare, vignette or grain |

## Changes, in order of visual return

1. **Settings**: one `LookSettings` struct in the Atmosphere section, saved in `settings.ini`, passed to the shaders in the frame constants.
2. **Sun and glare**: adjustable disk (default 1°, as large on screen as in the reference), far brighter; a bloom chain (6 levels) over the whole HDR picture; a faint six-ray star around the disk, only while the disk shows.
3. **Aureole and sky**: an analytic aerosol (Mie) term inside `sampleAtmosphere`, two Cornette-Shanks lobes, so that the sky, the haze, the horizon and the reflections agree; a deeper sky away from the sun.
4. **Haze and horizon**: denser valley haze, blue-violet in the shade and warm toward the sun; the sky just above the horizon blends into the same colour.
5. **Clouds**: forward-scattering lobe for bright rims, bluer and darker bellies, less cover by default.
6. **Water**: glitter of the sun on the waves as an analytic specular lobe whose width grows with distance.
7. **Lens**: warm highlight roll-off, vignette, light grain; all can be set to zero.

Out of scope: a curved horizon (the dip is under 1° at these heights), lens ghosts, volumetric cloud shadows in the air.

## How it is judged

A bench of fixed captures (16 km water vista, 16:37, camera at 700 m toward the sun, the opposite way, over the water, near the ground, plus morning, noon, low sun and night), compared zone by zone with the description above. GPU cost measured before and after on the 16 km map.
