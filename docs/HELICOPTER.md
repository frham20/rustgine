# The Huey of Play

Play flies a Bell UH-1H Iroquois, the "Huey". It is the **Huey** [logic](LOGIC.md): give an entity **Add component › Logic**, then choose Huey. The simulation is in `src/helicopter.rs` and `src/helicopter/` (no Direct3D): a rigid body that only its two rotors, the air, its weight and the ground under its skids move. Nothing steers it but its controls.

| File | Holds |
|---|---|
| `helicopter.rs` | `Helicopter`: the body, the step, the engine, the trim, what breaks it |
| `helicopter/spec.rs` | every number of the helicopter, with which ones are from NASA and which are estimates |
| `helicopter/rotor.rs` | the two rotors, the induced velocity, the vortex ring and the ground effect |
| `helicopter/airframe.rs` | the fuselage, the horizontal stabilizer and the fin |
| `helicopter/ground.rs` | the skids on the ground |
| `helicopter/pilot.rs` | what the keys and the mouse do to the collective, the cyclic and the pedals |
| `helicopter/chase.rs` | the camera behind and the view from the cockpit |
| `helicopter/looks.rs` | where the model of the entity goes, and the placeholder |
| `helicopter/rig.rs` | the bones of the model, found and turned: the rotors, the elevator, the eyes of the pilot |

`logic/huey.rs` joins them to the game.

## How it flies

A helicopter has three controls, and this is all that moves it:

- the **cyclic** (the stick) leans the rotor, which turns the helicopter in pitch and roll. It does not move it: the lean of the helicopter does. Nose down it speeds up, nose up it slows down, banked it slides to that side in a hover and turns at speed;
- the **collective** (the lever) is the thrust: up or down in a hover. Leaned, a part of the thrust goes ahead, so that holding the height takes more of it;
- the **pedals** change the thrust of the tail rotor, which holds against the torque of the main one. They turn the nose, the more easily the slower it flies.

Nothing corrects the player. Each control acts on the others, as on a real one: more collective is more torque, so the nose turns to the right until A holds it; at speed the nose rises until the stick goes further ahead; a turn with the pedals makes it lean. Pushed past what it can do, it rolls over or falls.

From the ground: hold W until it rises, with A held in taps against the turn. Move the stick a little ahead, then most of the way back once the nose is 5° to 10° down. To stop, bring the nose up and lower the lever. A movement of the mouse is a push to start a turn or a tilt, and the opposite one stops it.

## Controls

Each works one control and nothing else, the same in a hover and at any speed.

| Input | |
|---|---|
| W, S | the collective lever: up and down. Let go, it stays there. A tap moves it a little |
| A, D | the pedals: pushed for as long as they are held, then back to where they hold a hover |
| Mouse away, toward you | leans the main rotor ahead and back: the nose goes down and up for as long as it leans |
| Mouse left, right | leans the main rotor to the side: the helicopter rolls for as long as it leans |
| Arrows | the same as the mouse: Up raises the nose, Down lowers it, Left and Right roll |
| V or middle button held, mouse | looks around, the helicopter as if the mouse were left alone |
| C | cockpit or camera behind |
| Right button held | zooms |
| Escape | leaves Play |

The stick stays where the mouse leaves it, and the status bar says where that is, from where it holds a hover. **Stick centering** makes it go back there once the mouse stops.

The other parameters are the start (at the camera or at the entity, on the ground or in a hover), the gross weight, a factor of the engine power, the agility (below), the mouse (sensitivity, inverted), the turn of the model and the distance of the camera.

## The model (240 steps a second)

The rotors, the air on the airframe, the controls, their rigging, the stabilizer bar, the mass and the inertia are those of NASA TM-73254 (Talbot and Corliss, *A mathematical force and moment model of a UH-1H helicopter for flight dynamics simulations*, 1977), which its authors matched to flight tests.

1. **Main rotor.** Thrust, side and drag forces, torque and flapping from the collective, the cyclic and the air at the hub. The disc follows the swashplate with a delay, and the stabilizer bar holds its own plane for a while.
2. **Induced velocity.** Momentum theory, with a fit to measurements in a descent that gives the **vortex ring state**: coming down fast at low speed with power, the lift falls and the airframe shakes. Near the ground it is less, which is the **ground effect**.
3. **Tail rotor** on the left of the fin, which cancels the torque and also pushes the helicopter to the right: the cyclic holds against it.
4. **Airframe.** Fuselage, fin, and the horizontal stabilizer that the stick moves.
5. **Engine.** 1,400 shp, a governor that holds 324 rpm, and a freewheel. The transmission is rated for 1,100 shp (100 % of torque). Past it, or past the engine, the rotor slows and lift runs out.
6. **Skids.** Each of four places on each skid and the tail skid is a spring with friction that holds it still.

Added to the report, and **estimated**: the inertia of the rotor, the engine and its governor, the power of the tail rotor and of the accessories, the vortex ring and the skids.

**Changed from the real one**, so that it can be flown with a mouse:

- **Agility** (3): its inertia, the delay of its disc and the hold of its stabilizer bar are divided by it. At 1 it answers as slowly as a real Huey.
- **Its hub is stiffer.** A teetering rotor turns the helicopter only by its thrust. Nearly weightless, the stick of a real Huey does nothing, its tail rotor rolls it over and it may lose its mast. Here the disc turns it as with at least its weight of thrust, so that the stick always answers.
- **Its blades stall softly**, near 3 g at 3,000 kg. The report has no stall.
- **Its tail rotor stalls in the wind**: past about 10 m/s across, more wind changes its thrust little. In the report that grows without end, and at speed the pedals could not turn the nose past the side.
- The torque leaves out the flapping of the rates of the helicopter, for which the equations of the report are not made: a quick roll drove the rotor to 400 rpm out of nothing.

## Crashes and warnings

It starts again where it started after touching the ground with a skid faster than 3 m/s, striking the ground with the rotor, the tail or the airframe, rolling over (40°) or reaching the water. Trees and entities are not solid. The status bar warns of a hard landing, low rotor rpm, low g (on a real teetering rotor, the start of mast bumping; here it does no harm), the vortex ring, too much torque and too much speed (124 knots).

## What it does

At 3,000 kg, the default, at sea level, from the simulation. NASA's report is at 3,946 kg (8,700 lb), where it climbs about half as fast.

| | |
|---|---|
| Hover | about 60 % of torque |
| Climb straight up at 100 % of torque | about 11 m/s |
| Most in level flight at 100 % of torque | about 215 km/h |
| Stick a tenth of its travel to the right, from a hover | 6° of bank after 1 s, 10° after 2 s |
| Stick a tenth of its travel ahead, from a hover | 9° nose down after 2 s, 20° after 4 s |
| Turn with A or D held in a hover | about 50°/s to 80°/s |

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
