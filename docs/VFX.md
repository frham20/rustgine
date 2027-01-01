# Particle effects

Fire, smoke, sparks and the like. An **effect** is an asset of the content folder; an entity plays one with its `Effect` component. The particles are born, moved and drawn by the GPU; the CPU counts the births and says where the emitters are, and never reads a particle back.

## Using one

Drag an effect from the [Asset Library](#in-the-asset-library) into the scene. Or: Scene panel, **Add** (or **New** in the menu of the tree) › **Effect**, or **Add component** on an entity, then choose the effect in Properties, or **New campfire effect**, which writes `Campfire.vfx.toml` in the content folder. The other values:

| Value | What it does |
|---|---|
| Play on start | It plays as soon as Play does. The editor shows it either way |
| Seed | Another number draws the particles of the same effect otherwise. Two entities differ even with one seed |
| Brightness, Colour, Size, Rate | Factors on the effect, for the settings that it exposes |
| Restart, Pause | Start over, or freeze. Not kept in the map |

The effect follows the place, the rotation and the scale of its entity: +Y of the entity is where particles leave toward, and the scale sizes the shape, the speed and the particles. Particles that have left stay where they are in the world when the entity moves, but for those of an emitter whose `space` is `entity`.

## In the Asset Library

**Add** › **Effect** makes one from a template: Campfire, Chimney smoke, Sparks, Dust, Explosion, Fountain, Rain, Snow, Fireflies, Fireworks or Trail. Rain, Snow and Fireflies are born around the camera: one entity that plays one makes it rain, snow or blink wherever the view goes. Its preview plays it on the test patch, bare of grass, in a light wind, seen from a camera that turns around it (middle button) or flies (right button). **Restart**, **Pause** and **Frame** (Home) are above it; one that ends plays again after a second.

The panel (`editor/ui/effect_panel.rs`) has the warm-up, what entities can change, the light, and a group for each emitter with all the keys below, which it can add, copy, remove and reorder. The size, spin and opacity over the life are curves, and the colour a gradient: drag a key, double-click to add one, right-click to remove one. A change shows at once, in the preview and in the scene, without starting the effect over; the file is written when the mouse lets go.

The file can also be edited in a text editor, and the view follows it, starting the effect over. Over [MCP](MCP.md): `get_effect`, `set_effect`, `place_effect`, and the tools of the assets with `kind` `effect`.

## The file: `Name.vfx.toml` (`vfx/file.rs`)

`version = 1`, `id` (16 hexadecimal digits, which the maps keep), `warmup_s`, an optional `[light]`, an optional `[exposed]` and 1 to 8 `[[emitters]]`, each one kind of particle. A key that is left out takes the value of a new emitter, a number out of range comes back into it, and a key that is not known is refused. Lengths are in metres and times in seconds.

Of the effect:

| Key | Left out | Meaning |
|---|---|---|
| `warmup_s` | 0 | How far the effect is run ahead when it starts, 0 to 30, so that a fire does not begin empty. An explosion wants 0 |
| `[light]` | none | The light that it casts on the scene, as a Point light: `color` (`[1, 0.55, 0.2]`), `intensity` (10), `range_m` (10), `offset` from the entity (`[0, 0.5, 0]`), `flicker`, 0 to 1 (0), and `fade_s` (0): the light dies out over that time from the start, as that of a blast. It goes out with the last particle of an effect that ends |
| `[exposed]` | none | `intensity`, `color`, `size`, `rate`: `true` for each setting that the `Effect` component of an entity may change. Each is a factor on the effect (the colour multiplies), kept in the map |

Of an emitter:

| Key | New emitter | Meaning |
|---|---|---|
| `name` | `"Emitter"` | |
| `born_from`, `on_hit` | none, false | The name of an emitter of the effect at whose deaths these are born, `burst` of them at each, or only at the deaths against the ground or the sea (`on_hit`, which needs `collision = "die"` on the other). `rate`, `per_metre`, `duration_s`, `loop`, the shape's `offset` from the entity and `max_particles` then mean nothing: there are as many slots as the other has particles times `burst`, 100 000 at most. `inherit` is the part of the speed of the dead particle. The other must have births of its own, and gives `distance_m` if it is the shorter. Deaths during the warm-up leave nothing |
| `max_particles` | 256 | The most that live at once, 1 to 100 000. Past it the oldest make room |
| `rate` | 20 | Births per second |
| `burst` | 0 | Births at once, at the start and at the start of each loop |
| `per_metre` | 0 | Births for each metre that the entity moves, spread along the way: a trail |
| `duration_s`, `loop` | 0, true | How long it emits (0: no end), and whether it starts over |
| `offset` | `[0, 0, 0]` | From the entity to the middle of the shape |
| `shape` | `{ kind = "point" }` | `point`, `sphere`, `disc` or `cone` with `radius`, `box` with `size = [x, y, z]` |
| `spread_deg` | 20 | Half-angle around +Y in which particles leave. A sphere sends them outward instead, and a cone leans each one out the more, up to the spread, the farther from its middle it is born |
| `lifetime_s`, `speed`, `size_m` | `[1, 2]`, `[0.5, 1.5]`, `[0.1, 0.2]` | `[from, to]`, drawn for each particle. A speed below 0 sends it the other way: down, or into the shape |
| `inherit` | 0 | The part of the speed of the entity that a particle is born with, 0 to 1 |
| `space` | `"world"` | `world`: a particle stays where it is when the entity moves, as smoke. `entity`: it moves and turns with the entity, as an aura. `camera`: it is born around the camera, the shape set by `offset` in the axes of the world, wherever the entity is, and stays in the world, as rain. Such an emitter is never too far to be seen |
| `vortex_deg` | 0 | Turns the particles around the upright axis of the emitter, degrees per second |
| `spin_deg` | `[0, 0]` | Turning on the screen, degrees per second; one that turns starts at an angle of its own |
| `gravity`, `buoyancy` | 0, 0 | Accelerations down and up, m/s² |
| `drag` | 0 | The part of its speed that a particle loses per second |
| `turbulence` | `{ strength = 0, scale_m = 1 }` | Swirls: an acceleration and the size of them |
| `wind` | 0 | How much of the ground wind of the map carries a particle, 0 to 1 |
| `collision`, `bounce` | `"none"`, 0.4 | What a particle does on the ground and the sea: `bounce` (keeping the part `bounce` of its speed), `slide` or `die` |
| `on_objects` | false | With a `collision`, it also collides with what the view shows: models, vehicles, trees, roads. Only what was on screen in the last frame, up to 0.5 m behind what is seen, so a particle out of sight goes through. Not for `solid` particles |
| `casts_shadow` | false | Its particles shade the ground and what stands under them from the Sun: see [Shadows](#shadows). Not for a `ribbon` |
| `size_over_life`, `spin_over_life`, `opacity_over_life` | constant, constant, fading | Up to 8 `[time, factor]` keys, time from 0 at birth to 1 at death |
| `color_over_life` | white | Up to 8 `[time, r, g, b]` keys, linear |
| `intensity` | 1 | Factor on the colour; above 1 it is brighter than white |
| `stretch_s` | 0 | A streak as long as the speed times this. A particle that streaks is turned along its way, not by `spin_deg` |
| `blend` | `"additive"` | `additive` adds light (fire, sparks), `alpha` covers (smoke, dust) |
| `facing` | `"camera"` | `camera`: the square of a particle faces it. `flat`: it lies level, as a ring of dust or a ripple. `ribbon`: a strip from each particle to the one born before it, as a trail in one piece, as wide as the particles; `spin_deg` and `stretch_s` then mean nothing, a texture runs along each strip, and births 30 m apart are not joined. `solid`: not a picture but a small rock of its own shape, `size_m` across, which turns with `spin_deg`, hides what is behind it and writes the depth; `opacity_over_life`, `blend`, `sprite`, `texture` and `stretch_s` then mean nothing (shrink it with `size_over_life`), and a `lit` one is shaded face by face |
| `lit` | false | Lit by the Sun (and its shadows and those of the clouds), the sky, and the lights of the entities and of the effects, instead of shining by itself |
| `sprite` | `"soft"` | `soft` glow, `puff` broken up by noise, `disc` with a hard edge |
| `texture` | none | The identity of a [texture](TEXTURES.md) of the library, its 16 digits in quotes, in place of `sprite`: its colour and its alpha |
| `flipbook` | `{ columns = 1, rows = 1, cycles = 1 }` | A grid of pictures in the texture, read row by row, `cycles` times over the life of a particle |
| `distance_m` | 200 | Beyond it the emitter is neither moved nor drawn, and starts empty when it comes back |

The wind is that of the map: **Ground wind** in the Atmosphere group of Properties (1 m/s to begin with). A change to the file of an effect from outside the panel, or a Restart, starts it over.

## Biome ambiance

A biome may name an effect (**Ambiance** in the biome panel, `ambiance` in its file). It plays around the camera, in the editor and in Play, while the layer that covers the most of the ground under the camera grows that biome: fireflies in a forest, snow on the heights. It comes and goes over 3 s as the camera crosses from one to another. Its emitters are placed at the camera, so one of `space = "camera"` suits it best. The preview of the Asset Library does not show it.

## Force fields

An entity with the `ForceField` component moves the particles around it, those of every effect. Its effect fades from the entity to nothing at its radius, and its radius follows the scale of the entity.

| Kind | What it does | Strength |
|---|---|---|
| Wind | Takes particles along the way the entity faces, its -Z | Speed of the air, m/s |
| Vortex | Turns them about the +Y of the entity, and holds them on their circle | Speed around, m/s |
| Pull | Draws them to the entity | Acceleration, m/s² |

A strength below 0 goes the other way: a Pull pushes away. At most 16 fields count in a frame, those of the entities before those of the game. The preview of the Asset Library has none.

## In the game

While Play runs, [logics](LOGIC.md#a-game-session) show effects of their own (dust, downwash, crash) and add force fields. An effect that a logic shows starts without its warm-up; a factor of the logic replaces the births that an entity would set. An effect that a logic sets off plays once; one that never ends is stopped after 20 s.

## How it runs (`renderer/particles.rs`, `particles.hlsl`)

One buffer of 2²⁰ particles of 48 bytes (48 MB), made when the first effect comes near. Each emitter of each entity has a ring of `max_particles` slots in it; one that finds no room is not shown. Each frame, for at most 256 emitters within their distance, farthest effect first:

1. **Births** (`vfx::Clock`, CPU): how many, from the rate, the bursts and the duration. They take the slots after those of the last ones. One born from the deaths of another has none of these. An emitter that starts is run `warmup_s` ahead at once, but no more than its longest life.
2. **`particle_simulate`** (compute, one dispatch an emitter, those born from deaths after the others, whose slots they read): initialises the newborn slots, spread over the step and along the way the entity came, takes those that follow the entity along with it, and moves the others: buoyancy and gravity, turbulence, drag and wind, the force fields that reach the emitter, the vortex, then the collision with the drawn ground (`terrain_surface.hlsli`) or the sea, and for `on_objects` with the depth of the last frame.
3. **Order** (compute), while an `alpha` emitter is in view and the slots in view are at most 131 072: a key a slot (the distance to the camera), then a bitonic sort from far to near, blocks of 1024 in group memory and the larger passes through the buffer.
4. **`particle_vs` / `particle_ps`**: a quad a slot that faces the camera, or lies flat (a dead one has no size), in one instanced draw in that order, else in one draw an emitter. The `solid` emitters are drawn first, as 20 faces a slot (`debris_vs`), into the depth of the scene. The emitters out of the view are moved but not drawn. The colour, opacity and size over the life are 16 samples in the constants of the emitter. The vertex shader lights a `lit` particle at its centre (cascades, cloud shadows, entity lights) and puts the air in front of each particle (`aerial.hlsli`). The pixel shader reads the scene's depth to fade a particle where it meets what is behind it, and fades those at the lens.

### Shadows

The emitters with `casts_shadow` are also drawn from the Sun (`particle_shadow_vs` / `particle_shadow_ps`), after their motion and before the lighting, into a map of 1024² (`R16G16B16A16_UNORM`, 8 MB a world) over a box that reaches 96 m from the camera and 500 m toward the Sun and away from it. Each particle is a disc that faces the Sun, as opaque as the particle (a soft edge, without its texture or the holes of a puff), a `solid` one an opaque disc half its size. The blend multiplies what each lets through and keeps the depth that is nearest to the Sun, so their order does not matter. The lighting of the surfaces and of the water takes the Sun through it for what stands under that depth (`particleVisibility` in `lighting.hlsli`), fading at the edge of the box; the particles themselves are not shaded by it. A frame without a caster in view of the map, with the Sun down or with particles off (Settings or `RG_OFF=particles`) costs nothing. The templates Campfire, Chimney smoke, Dust and Explosion cast with their smoke, dust and debris.

The draw comes after the lighting and the transparent surfaces, over the scene, tested against its depth without writing it. One blend does both kinds: the colour is premultiplied, and an additive particle covers nothing. The particles also write the mask by which FSR takes what moved from the new frame ([RENDERING](RENDERING.md)).

A texture is read on a thread of its own the first time that an emitter near enough wears it (the [cache](CONTENT.md#the-cache-cachers) may have to compress it), and the emitter shows its `sprite` until then. A scene's particles wear at most 32 textures at once.

The light of an effect is one of the lights of the scene ([ENTITIES](ENTITIES.md)): it counts among the 32 of a frame.

A capture (`--capture`) moves the effects by 1/60 s a frame.

## Limits

- Past 131 072 slots in view, particles are no longer sorted, which shows where `alpha` particles of different emitters overlap.
- Rain and snow stop on what the camera sees, and fall through what it does not: under a roof seen from inside, drops still come through.
- Transparent surfaces are behind or in front as a whole: particles are drawn after them.
- The shadows of particles reach no farther than the box of their map around the camera, and one particle cannot tell what is between the others: a surface between two puffs, one over and one under it, takes the shade of both. Particles take none from each other, and the shadow they receive is looked up at their centre.
- Collision is with the ground and the sea, and with `on_objects` with what was in view: what is hidden or off screen lets particles through, and lakes and rivers do too unless they are seen.
- The textures of particles are not watched: a change to one is seen once the editor reads the textures again.
- Depth of field blurs a particle as what is behind it.
- The runtime (without the editor) plays none.
