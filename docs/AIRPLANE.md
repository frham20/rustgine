# The biplane of Play

Play flies a Super Stearman 450: a Boeing-Stearman biplane whose engine was changed for a Pratt & Whitney R-985 of 450 hp. It is the **Biplane** [logic](LOGIC.md): give the entity of the model **Add component › Logic**, then choose Biplane. The simulation is in `src/airplane.rs` and `src/airplane/` (no Direct3D): a rigid body that only the air, the engine and its weight move. Nothing steers it but its control surfaces.

| File | Holds |
|---|---|
| `airplane.rs` | `Airplane`: the body, the step, the trim, the ground that ends a flight |
| `airplane/spec.rs` | every number of the airplane, with which ones are published and which are estimates |
| `airplane/aero.rs` | the surfaces that lift, the fuselage, the engine and its propeller |
| `airplane/pilot.rs` | the throttle lever, the pedals and the stick that the keys and the mouse move |
| `airplane/chase.rs` | the camera behind and the view from the cockpit |
| `airplane/looks.rs` | where the model of the entity goes, and the placeholder |
| `airplane/rig.rs` | the bones of the model, found and moved |

`logic/biplane.rs` joins them to the game.

## Controls

| Input | Does |
|---|---|
| W, S | opens and closes the throttle, which stays where it is left |
| A, D | the rudder, to the left and to the right, as long as the key is held |
| Mouse left, right | rolls with the ailerons |
| Mouse toward you, away | raises and lowers the nose with the elevator |
| C | cockpit or camera behind |
| V or middle button held, mouse | looks around: the camera turns around the airplane, or the pilot turns their head; the stick goes back to the middle as if the mouse were left alone. Released, the view comes back ahead |
| Right button held | zooms |
| Escape | leaves Play |

The mouse moves a stick: it stays where it is while the mouse moves, and goes back to the middle once it stops (**Stick centering**). Past 40 m/s the air holds the stick and the pedals back: they go as much less far as it pushes harder, so that a sudden pull does not tear the wing from the air. A push of the stick keeps at least 30 % of its way, which only matters past 263 km/h: without it the trim raises the nose out of any fast dive.

The parameters are the height and speed of the start, factors of the power and of the effects of the propeller, the mouse (sensitivity, centering, inverted), the turn of the model and the distance of the camera.

## A step (240 a second)

1. **Surfaces.** The two wings in four parts each, the outer ones with ailerons, the two halves of the tail with the elevator, and the fin with the rudder. Each meets the air that its own place meets, so that the damping of the turns, the adverse yaw and the drop of a wing that stalls first come by themselves. Past its stall angle a part lifts like a flat plate, which gives stalls and spins.
2. **Engine.** The thrust comes from momentum theory with the power of the throttle. The slipstream pushes the tail, which keeps the elevator and the rudder strong at low speed. The torque rolls to the left, the slipstream and the propeller pull the nose to the left at high power and low speed, and the propeller is a gyroscope.
3. **Body.** Weight, the forces above and the drag of the struts, the wires, the gear and the fuselage.

## Start and crash

It flies from the start, level, at 198 km/h, with the throttle and the trim that hold this. With **Start at the camera** it starts where the camera is, headed where it looks (a camera less than 2.6 m above the ground or the water is lifted that high); otherwise 500 m above its entity. The trim is found by Newton's method from the numbers of `spec.rs`, so other numbers need no other change. Left alone at that throttle it keeps its height and heading. Another throttle makes it climb or descend, and since the trim no longer cancels the torque, it slowly starts to turn: the pilot holds the wings level.

When any of its points (wheels, tail wheel, propeller, nose, tips) reaches the ground, a rock of the forest or the water, or any part of it a tree, it crashes: for 2 s it is gone while the camera stays on the place (from the cockpit it steps back to see it), then it starts again above that place, level, headed as it was. There is no landing and no take-off. Entities are not solid.

**Trees.** The shapes that meet them are `spec::PARTS`: rods for the fuselage and the gear, boxes for the wings and the tail, and the disc of the propeller; shapes [set by hand](MODELS.md#what-is-solid-modelssolidrs-modelstreers-modelsrockrs) on its model replace all but the disc. A rock that a part of them is 0.3 m into brings it down too. A trunk is met exactly, and the [crown](MODELS.md#what-is-solid-modelssolidrs-modelstreers-modelsrockrs) at places over the shapes, at most 1 m apart, within 35 m (`collision.rs`, `logic/obstacles.rs`). **F3** shows the shapes, and the trunks, crowns and rocks within 25 m.

## What it does

| | |
|---|---|
| Stall, level | about 87 km/h |
| Cruise at 70 % throttle | about 215 km/h |
| Most in level flight | about 255 km/h |
| Climb at full power | about 10 m/s |
| Roll | 85 deg/s at 200 km/h |

These come from the simulation, set to agree with what is published of the Stearman and its 450 hp conversions: the size and wing area, the engine, a stall near 53 mph, a cruise near 135 mph and a climb of about 2,000 ft/min.

## Looks

The model of the entity is placed by its box: its wheels, its nose and its middle go where those of the airplane are (`looks::fit`), at the scale of the entity, and **Model turn** turns it so that its nose is in front. Without a model the placeholder is a few boxes with a propeller that turns. The entity goes with the airplane, and the scene is put back when the game ends.

**Bones** (`airplane/rig.rs`) are found by their names, whose words may be joined by anything or by capitals. Each turns about its own place, so it must be on the shaft or on the hinge; its axes do not matter.

| Bone | Found by | What moves it |
|---|---|---|
| Propeller | `propeller` or `prop` | turns with the engine, shown at 11 turns a second at full power: the real 38 would look still or backward |
| Ailerons | `aileron` | up on the side that the stick goes to, down on the other; the side comes from where it is |
| Elevator | `elevator` | up with the stick back |
| Rudder | `rudder` | to the side of the pedal |
| Tail wheel | `tail wheel` | steers with the rudder |
| Eyes | `cockpit camera` | nothing: its place is that of the eyes in the cockpit view, which looks ahead whatever way the bone points. Without it they are in the rear cockpit of the real one |

## Limits

- The main wheels of the model do not turn. A model without bones moves in one piece.
- No landing, no take-off, no damage, no wind, no sound, no instruments.
- The mass, the inertia and the aerodynamic coefficients are estimates.
- The camera behind stays level: only the cockpit view rolls with the airplane.
