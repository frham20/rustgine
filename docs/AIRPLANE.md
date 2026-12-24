# The biplane of Play

Play flies a Super Stearman 450: a Boeing-Stearman biplane whose engine was changed for a Pratt & Whitney R-985 of 450 hp. It is the **Biplane** [logic](LOGIC.md): give the entity of the model **Add component › Logic**, then choose Biplane. The simulation is in `src/airplane.rs` and `src/airplane/` (no Direct3D): a rigid body that only the air, the engine and its weight move. Nothing steers it but its control surfaces.

| File | Holds |
|---|---|
| `airplane.rs` | `Airplane`: the body, the step, the trim, the ground that ends a flight |
| `airplane/spec.rs` | every number of the airplane, with which ones are published and which are estimates |
| `airplane/aero.rs` | the surfaces that lift, the fuselage, the engine and its propeller |
| `airplane/pilot.rs` | the throttle lever, the pedals and the stick that the keys and the mouse move |
| `airplane/chase.rs` | the camera behind |
| `airplane/looks.rs` | where the model of the entity goes, and the placeholder |

`logic/biplane.rs` joins them to the game.

## Controls

| Input | Does |
|---|---|
| W, S | opens and closes the throttle, which stays where it is left |
| A, D | the rudder, to the left and to the right, as long as the key is held |
| Mouse left, right | rolls with the ailerons |
| Mouse toward you, away | raises and lowers the nose with the elevator |
| Escape | leaves Play |

The mouse moves a stick: it stays where it is while the mouse moves, and goes back to the middle once it stops (**Stick centering**). Past 40 m/s the air holds the stick and the pedals back: they go as much less far as it pushes harder, so that a sudden pull does not tear the wing from the air.

The parameters are the height and speed of the start, factors of the power and of the effects of the propeller, the mouse (sensitivity, centering, inverted), the turn of the model and the distance of the camera.

## A step (240 a second)

1. **Surfaces.** The two wings in four parts each, the outer ones with ailerons, the two halves of the tail with the elevator, and the fin with the rudder. Each meets the air that its own place meets, so that the damping of the turns, the adverse yaw and the drop of a wing that stalls first come by themselves. Past its stall angle a part lifts like a flat plate, which gives stalls and spins.
2. **Engine.** The thrust comes from momentum theory with the power of the throttle. The slipstream pushes the tail, which keeps the elevator and the rudder strong at low speed. The torque rolls to the left, the slipstream and the propeller pull the nose to the left at high power and low speed, and the propeller is a gyroscope.
3. **Body.** Weight, the forces above and the drag of the struts, the wires, the gear and the fuselage.

## Start and crash

It flies from the start: 500 m above the camera (or above its entity), level, at 198 km/h, with the throttle and the trim that hold this. The trim is found by Newton's method from the numbers of `spec.rs`, so other numbers need no other change. Left alone at that throttle it keeps its height and heading. Another throttle makes it climb or descend, and since the trim no longer cancels the torque, it slowly starts to turn: the pilot holds the wings level.

When any of its points (wheels, tail wheel, propeller, nose, tips) reaches the ground or the water, it starts again above that place, level, headed as it was. There is no landing and no take-off. Trees and entities are not solid.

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

The model of the entity is placed by its box: its wheels, its nose and its middle go where those of the airplane are (`looks::fit`), at the scale of the entity, and **Model turn** turns it so that its nose is in front. The model moves in one piece. Without a model the placeholder is a few boxes with a propeller that turns. The entity goes with the airplane, and the scene is put back when the game ends.

## Limits

- The propeller, the control surfaces and the wheels of the model do not move: that needs bones in the model.
- No landing, no take-off, no damage, no wind, no sound, no instruments but the status bar.
- The mass, the inertia and the aerodynamic coefficients are estimates.
- The camera stays level: it does not roll with the airplane.
