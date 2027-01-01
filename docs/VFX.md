# Particle effects

Fire, smoke, sparks and the like. An **effect** is an asset of the content folder; an entity plays one with its `Effect` component. The particles are born, moved and drawn by the GPU; the CPU counts the births and says where the emitters are, and never reads a particle back.

## Using one

Scene panel, **Add** (or **New** in the menu of the tree) › **Effect**, or **Add component** on an entity. In Properties, choose the effect, or **New campfire effect**, which writes `Campfire.vfx.toml` in the content folder. The other values:

| Value | What it does |
|---|---|
| Play on start | It plays as soon as Play does. The editor shows it either way |
| Seed | Another number draws the particles of the same effect otherwise. Two entities differ even with one seed |
| Restart, Pause | Start over, or freeze. Not kept in the map |

The effect follows the place, the rotation and the scale of its entity: +Y of the entity is where particles leave toward, and the scale sizes the shape, the speed and the particles. Particles that have left stay where they are in the world when the entity moves.

There is no panel for an effect yet: its file is edited as text, and the view follows it. Over [MCP](MCP.md): `get_effect`, `set_effect`, `place_effect`.

## The file: `Name.vfx.toml` (`vfx/file.rs`)

`version = 1`, `id` (16 hexadecimal digits, which the maps keep) and 1 to 8 `[[emitters]]`, each one kind of particle. A key that is left out takes the value of a new emitter, a number out of range comes back into it, and a key that is not known is refused. Lengths are in metres and times in seconds.

| Key | New emitter | Meaning |
|---|---|---|
| `name` | `"Emitter"` | |
| `max_particles` | 256 | The most that live at once, 1 to 100 000. Past it the oldest make room |
| `rate` | 20 | Births per second |
| `burst` | 0 | Births at once, at the start and at the start of each loop |
| `duration_s`, `loop` | 0, true | How long it emits (0: no end), and whether it starts over |
| `offset` | `[0, 0, 0]` | From the entity to the middle of the shape |
| `shape` | `{ kind = "point" }` | `point`, `sphere` or `disc` with `radius`, `box` with `size = [x, y, z]` |
| `spread_deg` | 20 | Half-angle around +Y in which particles leave; a sphere sends them outward instead |
| `lifetime_s`, `speed`, `size_m` | `[1, 2]`, `[0.5, 1.5]`, `[0.1, 0.2]` | `[from, to]`, drawn for each particle |
| `spin_deg` | `[0, 0]` | Turning on the screen, degrees per second; one that turns starts at an angle of its own |
| `gravity`, `buoyancy` | 0, 0 | Accelerations down and up, m/s² |
| `drag` | 0 | The part of its speed that a particle loses per second |
| `turbulence` | `{ strength = 0, scale_m = 1 }` | Swirls: an acceleration and the size of them |
| `size_over_life`, `opacity_over_life` | constant, fading | Up to 8 `[time, factor]` keys, time from 0 at birth to 1 at death |
| `color_over_life` | white | Up to 8 `[time, r, g, b]` keys, linear |
| `intensity` | 1 | Factor on the colour; above 1 it is brighter than white |
| `stretch_s` | 0 | A streak as long as the speed times this. A particle that streaks is turned along its way, not by `spin_deg` |
| `blend` | `"additive"` | `additive` adds light (fire, sparks), `alpha` covers (smoke, dust) |
| `lit` | false | Lit by the Sun, the sky and the entities' lights instead of shining by itself |
| `sprite` | `"soft"` | `soft` glow, `puff` broken up by noise, `disc` with a hard edge. Pictures of the library come later |
| `distance_m` | 200 | Beyond it the emitter is neither moved nor drawn, and starts empty when it comes back |

## How it runs (`particles.rs`, `particles.hlsl`)

One buffer of 2²⁰ particles of 48 bytes (48 MB), made when the first effect comes near. Each emitter of each entity has a ring of `max_particles` slots in it; one that finds no room is not shown. Each frame, for at most 256 emitters within their distance, farthest effect first:

1. **Births** (`vfx::Clock`, CPU): how many, from the rate, the bursts and the duration. They take the slots after those of the last ones.
2. **`particle_simulate`** (compute, one dispatch an emitter): initialises the newborn slots, spread over the step, and moves the others: buoyancy and gravity, turbulence, drag.
3. **`particle_vs` / `particle_ps`**: one instanced draw an emitter, a quad a slot that faces the camera (a dead one has no size). The emitters out of the view are moved but not drawn. The colour, opacity and size over the life are 16 samples in the constants of the emitter.

The draw comes after the lighting and the transparent surfaces, over the scene, tested against its depth without writing it. One blend does both kinds: the colour is premultiplied, and an additive particle covers nothing. The particles also write the mask by which FSR takes what moved from the new frame ([RENDERING](RENDERING.md)).

A capture (`--capture`) moves the effects by 1/60 s a frame.

## Limits

- Particles are drawn in the order of their slots, not sorted, which only shows where `alpha` particles of different colours overlap.
- Transparent surfaces are behind or in front as a whole: particles are drawn after them.
- No shadow, cast or received, no haze, no soft edge where a particle meets the ground, no collision, no wind, and an effect gives no light: these are the next step.
- Depth of field blurs a particle as what is behind it.
- The runtime (without the editor) plays none.
