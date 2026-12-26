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
| `helicopter/rig.rs` | the bones of the rotors, found and turned |

`logic/huey.rs` joins them to the game.

## Controls

The keys are those of the helicopters of Battlefield 6 on a PC, as far as players have published them (EA gives no list).

| Input | Does |
|---|---|
| W, S | raises and lowers the collective, which stays where it is left |
| A, D | the pedals: turns the nose left and right |
| Mouse away, toward you | lowers and raises the nose |
| Mouse left, right | rolls |
| Arrows | the same as the mouse: Up raises the nose, Down lowers it, Left and Right roll |
| V or middle button held, mouse | looks around, the stick as if the mouse were left alone |
| C | cockpit or camera behind |
| Right button held | zooms |
| Escape | leaves Play |

A start is on the skids with the collective down: hold W for about three seconds to lift off.

## The hands and the feet

A real Huey has no stabilization but the bar on its rotor: its pilot corrects all the time. A mouse gives no feel of a stick, so by default the pilot does that part, within the travel of the real controls.

- **Hands hold the attitude** (yes): the mouse tilts the helicopter (0.12° a pixel, at most 40° of pitch and 60° of roll) and the cyclic holds that attitude. In a hover it starts from the attitude that keeps still, then drifts as the helicopter does: there is no hold of the position or of the height. The collective is not pulled past 100 % of torque.
- **Feet hold the heading** (yes): the pedals cancel the torque and hold the heading below 36 km/h, and keep the nose into the wind above 80 km/h, so that a bank is a turn.

Turned off, the mouse is the stick itself, which goes back to where it hovers once the mouse stops (**Stick centering**), the pedals are only A and D, and nothing limits the collective.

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

At 3,946 kg (8,700 lb) at sea level, from the simulation:

| | |
|---|---|
| Hover | about 77 % of torque, the fuselage some 5° nose up |
| Climb straight up at 100 % of torque | about 6 m/s |
| Most in level flight at 100 % of torque | about 235 km/h |
| Turn in a hover with a pedal key | up to about 60°/s |

## Looks

The model of the entity is placed by its box at the scale of the entity, and **Model turn** turns it so that its nose is in front: its lowest point goes where the skids are, and the bone of its main rotor under the hub, or without one its nose and middle where those of the helicopter are (`looks::fit`). Without a model the placeholder is boxes and tubes: an open cabin, two blades with the stabilizer bar, and a tail rotor. The entity goes with the helicopter, and the scene is put back when the game ends.

**Bones** (`helicopter/rig.rs`) are found by their names: one with `rotor` in it turns as the main rotor, one with `tail` and `rotor` as the tail rotor. Each turns about its own place, so it must be on its shaft. A bone under one of them, such as a stabilizer bar, follows it.
