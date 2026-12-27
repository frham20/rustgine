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
- the **pedals** turn the nose in a hover. At speed the tail keeps the nose into the wind like a weathervane: they only lead a turn, which is made by banking.

From the ground: hold W for two seconds, lower the nose by 10° to 15° and wait. The speed comes from the nose, and builds for as long as it is down. Bring the nose back near level to keep the speed. To turn, bank with the mouse and pull it a little toward you, or hold A or D. To stop, raise the nose and let the height go with S, or hold Space. Hold S to land.

## Controls

The keys are laid out as in Battlefield 6 and Squad, and the mouse is the cyclic as in Arma 3, as far as players have published them. Space is what the automatic hover is in Arma 3.

| Input | With the flight assist |
|---|---|
| W, S | the collective: up and down. Let go, it goes back to that of level flight |
| A, D | the pedals: turn in a hover, and lead a banked turn at speed, for as long as they are held |
| Mouse away, toward you | lowers and raises the nose, which stays there |
| Mouse left, right | rolls, and the bank stays |
| Arrows | the same as the mouse: Up raises the nose, Down lowers it, Left and Right roll |
| Space held | stops in a hover |
| V or middle button held, mouse | looks around, the helicopter as if the mouse were left alone |
| C | cockpit or camera behind |
| Right button held | zooms |
| Escape | leaves Play |

## The flight assist

A real Huey has no stabilization but the bar on its rotor: its pilot corrects all the time. A mouse and four keys give no hold of its controls, so by default (**Flight assist**) an assisting pilot works them, within their real travel, to fly what the player asks. It moves nothing else: the speed, the height and the turns come from the attitude and the thrust, as above.

- **Attitude.** The mouse turns the helicopter about its own axes (0.05° a count, at most 35° of pitch and 65° of roll) and it keeps the attitude that it is left with. A movement of the mouse and its opposite come back to where they started. Banked, pulling the mouse brings the nose around the turn. Near the speed never to be exceeded, the nose goes down less.
- **Near level**, within 2.5°, the wings level themselves when the mouse is left alone, and slower than 18 km/h the drift stops too, so that a hover holds still.
- **Collective.** The pilot knows the lever of level flight at each speed. Without W and S it goes there, with more in a bank, and holds the climb that the nose points to: 70 % of the way up, 25 % of the way down. So pulling the nose up trades speed for height, and speeding up costs little of it. It does not follow the ground: flying toward a hill takes W or the nose. W asks for more climb than the engine gives, so the collective goes to 100 % of torque and no further. S descends at 5 m/s at low speed (faster would fall into the rotor's own wake), 12 m/s at speed, and gently near the ground.
- **Turning.** Below 29 km/h A and D turn the helicopter where it is, and it then holds its heading. Above 72 km/h they bank it by 45° with the nose a little inside the turn. A bank made with the mouse turns it the same way, the nose following the path.
- **Space** raises the nose by 20° against the speed with the lever down, then levels as the speed goes.
- **Keeping the rotor loaded.** The lever never drops so fast that the rotor carries nothing, and goes up if the rotor turns too fast in a hard flare.

Turned off, the mouse is the stick itself, which goes back to where it hovers once the mouse stops (**Stick centering**), W and S move the collective lever, A and D the pedals, nothing limits them, and the helicopter wanders as a Huey does.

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
- **Its hub is stiffer.** A teetering rotor turns the helicopter only by its thrust. Nearly weightless, a real Huey rolls over by its tail rotor and may lose its mast. Here the disc always turns it as with at least 1.4 times its weight of thrust.
- **Its blades stall softly**, near 3 g at 3,000 kg. The report has no stall.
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
| Bank of 30° with a quick movement of the mouse | about 0.7 s |
| Stop from 150 km/h with Space | about 12 s |
| Turn in a hover with A or D | about 70°/s |
| Turn at 90 km/h with A or D | about 23°/s |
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
