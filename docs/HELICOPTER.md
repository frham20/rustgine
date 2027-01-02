# The Huey of Play

Play flies a Bell UH-1H Iroquois, the "Huey". It is the **Huey** [logic](LOGIC.md): give an entity **Add component › Logic**, then choose Huey. It is an **arcade** helicopter, made to be flown with a mouse and four keys rather than to behave as the real one does. The model is in `src/helicopter.rs` and `src/helicopter/` (no Direct3D).

| File | Holds |
|---|---|
| `helicopter.rs` | `Helicopter`: what the keys and the mouse do, how it flies, lands and breaks |
| `helicopter/spec.rs` | the measures of the airframe: the rotors, the skids, what may not touch |
| `helicopter/chase.rs` | the camera behind and the view from the cockpit |
| `helicopter/looks.rs` | where the model of the entity goes, and the placeholder |
| `helicopter/rig.rs` | the bones of the model, found and turned: the rotors, the elevator, the eyes of the pilot |

`logic/huey.rs` joins them to the game.

## Controls

Each does one thing, the same in a hover and at any speed.

| Input | |
|---|---|
| Mouse away, toward you | tilts the nose down and up: it goes ahead, slows, then goes back |
| Mouse left, right | rolls it: it goes to that side |
| W, S | the power: up and down, all the way in about a second while held |
| A, D | the tail: turns the helicopter about its mast at 70°/s for as long as they are held |
| Arrows | the same as the mouse: Up raises the nose, Down lowers it, Left and Right roll |
| V or middle button held, mouse | looks around, the tilt left as it is |
| C | cockpit or camera behind |
| Right button held | zooms |
| Escape | leaves Play |

## How it flies

- **Tilt.** A count of the mouse is 0.06°, about the helicopter's own axes, with no limit: it rolls and loops all the way round. Banked, pulling the mouse back turns it. The tilt stays where the mouse leaves it: nothing levels it. Under 1.5° it does not move the helicopter.
- **Height.** It comes from the power and the tilt together. The rotor pushes along the mast as hard as the power says, times the square of the cosine of the tilt and no less than a quarter of it. What holds the helicopter up is thus the cube of the cosine, far more than the real loss, so that a lean is felt. It weighs twice what it would, so that the power and its loss are felt at once. Level, 50 % holds the height and 100 % climbs at 25 m/s. With the power cut or the mast leaned far over, nothing holds it back and it falls: 30 m/s after two seconds, and up to 80 m/s. Leaning, holding the height takes more power, and with less it sinks:

  | Tilt | Power that holds the height | Descent at 50 % power |
  |---|---|---|
  | 0° | 50 % | none |
  | 15° | 55 % | 1.6 m/s |
  | 30° | 77 % | 9 m/s |
  | 37° | 100 % | 18 m/s |
  | 45° | none: it sinks | 32 m/s |
  | 90° | none | a fall |

  The power stays where it is left, from 0 to 100 % with no stop between.
- **Speed.** The push of the rotor is all that moves it, with the weight and the air. It goes where the mast leans, and faster with more power. Holding its height with the nose 30° down, it passes 200 km/h in about ten seconds and ends near 300 km/h. The air slows it more backward and sideways.
- **Turning.** A and D turn it about the mast, not about the vertical: banked, they also raise or lower the nose, and the rotor goes on pushing the same way. Turning the nose does not turn the flight by itself: the air against the side of the fuselage brings it round in a few seconds. Rolling alone does not turn it.
- **Taking off and landing.** Hold W. To land, bring it back level, stop over the place and take a little power away: with 40 % to 48 %, it sinks softly. On the ground the mouse and A and D do nothing.

The other parameters are the start (at the camera or at the entity, on the ground or in a hover), the mouse (sensitivity, inverted), the turn of the model and the distance of the camera.

## Crashes

It starts again where it started after touching the ground while sinking faster than 9 m/s or moving faster than 54 km/h or tilted more than 40°, striking the ground with the rotor, the tail or the airframe, reaching the water, or meeting a tree of the forest. A rock of the forest is ground: it lands on its top, and flying into its side (a part of the body 0.3 m into it, or a skid suddenly more than 1 m under it) is a crash. Entities are not solid. Nothing on screen says why it crashed.

**Trees.** The shapes that meet them are `spec::parts`: boxes for the cabin and the housing of the engine, rods for the boom, the fin, the stabilizer and the skids, and the whole discs of the two rotors. Shapes [set by hand](MODELS.md#what-is-solid-modelssolidrs-modelstreers-modelsrockrs) on its model replace all but the discs. A trunk is met exactly, and the [crown](MODELS.md#what-is-solid-modelssolidrs-modelstreers-modelsrockrs) at places over the shapes, within 35 m (`collision.rs`, `logic/obstacles.rs`). A start among trees, whose rotor would strike at once, is in a hover 5 m above them instead. **F3** shows the shapes, and the trunks, crowns and rocks within 25 m.

## Looks

The model of the entity is placed by its box at the scale of the entity, and **Model turn** turns it so that its nose is in front: its lowest point goes where the skids are, and the bone of its main rotor under the hub, or without one its nose and middle where those of the helicopter are (`looks::fit`). For an entity without a model, or whose model cannot be loaded, the placeholder is boxes and tubes: an open cabin, two blades with the stabilizer bar, and a tail rotor. The entity goes with the helicopter, and the scene is put back when the game ends.

**Bones** (`helicopter/rig.rs`) are found by their names, those of `Huey_UH-1H`:

| Bone | Does |
|---|---|
| `mast` | turns with the main rotor. From it to `main_rotor` is the shaft; without it the shaft leans 5° forward |
| `main_rotor` | turns, and leans with the disc of the simulation |
| `tail_rotor` | turns about the axis across the helicopter |
| `elevator` | the horizontal stabilizer: its incidence follows the stick |
| `cockpit_camera` | its place is that of the eyes in the cockpit view, which looks ahead whatever way the bone points |

Each turns about its own place, so it must be on its shaft or its hinge. Any other bone follows the one that it hangs from, as the blades do: they have no pitch of their own. Any name with the word `rotor` is taken for the main rotor, or with `tail` too for the tail rotor.
