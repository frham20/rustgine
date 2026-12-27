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

## Controls

The keys are those of the helicopters of Battlefield 6 on a PC, as far as players have published them (EA gives no list). Space is an addition.

| Input | With the flight assist |
|---|---|
| W, S | climbs and descends; without them the height is held |
| A, D | turns left and right, for as long as it is held |
| Mouse away, toward you | lowers and raises the nose, which stays there |
| Mouse left, right | rolls, and the bank stays |
| Arrows | the same as the mouse: Up raises the nose, Down lowers it, Left and Right roll |
| Space held | levels and stops |
| V or middle button held, mouse | looks around, the helicopter as if the mouse were left alone |
| C | cockpit or camera behind |
| Right button held | zooms |
| Escape | leaves Play |

A start is on the skids with the collective down: hold W for about two seconds to lift off, and hold S to land.

## The flight assist

A real Huey has no stabilization but the bar on its rotor: its pilot corrects all the time. A mouse and four keys give no hold of its controls, so by default (**Flight assist**) an assisting pilot works the collective, the cyclic and the pedals, within their real travel, to do what the player asks.

- **Attitude.** The mouse tilts the helicopter (0.05° a count, at most 25° of pitch and 60° of roll) and it keeps that attitude. A movement of the mouse and its opposite come back to the same attitude. In a hover it starts from the attitude that keeps still, then drifts as the helicopter does: there is no hold of the position.
- **Height.** W asks for more climb than the engine gives, so the collective goes to 100 % of torque and no further. S descends at 4 m/s at low speed (faster would fall into the rotor's own wake), 10 m/s at speed, and gently near the ground. Without them, the altitude where the climb stops is held. It does not follow the ground: flying toward a hill takes W.
- **Turning.** Below 29 km/h A and D turn the helicopter where it is. Above 72 km/h they bank it into the turn, up to 45°, with the nose into the wind, so that it goes on turning. A bank made with the mouse turns it the same way.
- **Space** raises the nose against the speed, levels, then stays level. Stopping from full speed takes some twenty seconds and gains height.

Turned off, the mouse is the stick itself, which goes back to where it hovers once the mouse stops (**Stick centering**), W and S move the collective lever, A and D the pedals, nothing limits them, and the helicopter wanders as a Huey does.

The other parameters are the start (at the camera or at the entity, on the ground or in a hover), the gross weight, a factor of the engine power, the mouse (sensitivity, inverted), the turn of the model and the distance of the camera.

## The model (240 steps a second)

The rotors, the air on the airframe, the controls, their rigging, the stabilizer bar, the mass and the inertia are those of NASA TM-73254 (Talbot and Corliss, *A mathematical force and moment model of a UH-1H helicopter for flight dynamics simulations*, 1977), which its authors matched to flight tests.

1. **Main rotor.** Thrust, side and drag forces, torque and flapping from the collective, the cyclic and the air at the hub. The disc follows the swashplate with a delay, and the stabilizer bar holds its own plane for a while.
2. **Induced velocity.** Momentum theory, with a fit to measurements in a descent that gives the **vortex ring state**: coming down fast at low speed with power, the lift falls and the airframe shakes. Near the ground it is less, which is the **ground effect**.
3. **Tail rotor** on the left of the fin, which cancels the torque and also pushes the helicopter to the right: the cyclic holds against it.
4. **Airframe.** Fuselage, fin, and the horizontal stabilizer that the stick moves.
5. **Engine.** 1,400 shp, a governor that holds 324 rpm, and a freewheel. The transmission is rated for 1,100 shp (100 % of torque). Past it, or past the engine, the rotor slows and lift runs out.
6. **Skids.** Each of four places on each skid and the tail skid is a spring with friction that holds it still.

Added to the report, and **estimated**: the inertia of the rotor, the engine and its governor, the power of the tail rotor and of the accessories, the vortex ring and the skids.

## Crashes and warnings

It starts again where it started after touching the ground with a skid faster than 3 m/s, striking the ground with the rotor, the tail or the airframe, rolling over (40°) or reaching the water. Trees and entities are not solid. The status bar warns of a hard landing, low rotor rpm, low g (on a real teetering rotor, the start of mast bumping; here it does no harm), the vortex ring, too much torque and too much speed (124 knots).

## What it does

At 3,000 kg, the default, at sea level, from the simulation. NASA's report is at 3,946 kg (8,700 lb), where it climbs about half as fast.

| | |
|---|---|
| Hover | about 60 % of torque |
| Climb straight up at 100 % of torque | about 11 m/s |
| Most in level flight at 100 % of torque | about 230 km/h |
| Turn in a hover with A or D | about 60°/s |
| Turn at 180 km/h with A or D | about 11°/s |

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
