# The Jeep of Play

Play drives a Jeep Wrangler Rubicon with four doors. It is the **Jeep** [logic](LOGIC.md), whose parameters change the engine, the grip, the brakes, the springs, the steering, the top speed and the camera for one entity; the numbers below are those of the defaults. The simulation is in `src/vehicle.rs` and `src/vehicle/` (no Direct3D): a rigid body on four wheels, each with its own suspension. No force pushes the body along. The engine and the brakes turn the wheels, and only the grip of the tires on the ground moves the vehicle, holds it on a slope or lets it slide.

| File | Holds |
|---|---|
| `vehicle.rs` | `Vehicle`: the body, the wheels, the steering, the step; `Controls`, the keys |
| `vehicle/spec.rs` | every number of the Jeep, with where it comes from |
| `vehicle/tire.rs` | where a tire touches the ground, its load and its grip |
| `vehicle/drivetrain.rs` | pedals, engine, gearbox, four-wheel drive, brakes |
| `vehicle/stability.rs` | the stability control: which wheel it brakes, and when |
| `vehicle/chase.rs` | the camera that follows |
| `vehicle/rig.rs` | the model of the Jeep: its bones, found and moved |
| `vehicle/looks.rs` | the placeholder: boxes and cylinders |
| `collision.rs` | what is solid beside the ground, and where a body meets it (shared with the aircraft) |

`logic/jeep.rs` joins them to the game: the keys, the start, the camera and the entity.

## Conventions

Metres, kilograms, seconds, newtons, radians. In the space of the body the origin is the center of mass, 0.75 m above level ground at rest; -Z is forward, +X right, +Y up, as for the entities. The wheels are in the order front left, front right, rear left, rear right.

## A step (480 a second)

1. **Steering.** A held key turns the wheels in 0.7 s, up to 36° (a turning circle of 11.8 m) and less at speed, about what the tires can use. The inner wheel turns more (Ackermann).
2. **Drivetrain.** The torque of the V6 goes through a torque converter, the eight gears and the axles to the four wheels, a quarter each. The transfer case ties the front and rear shafts strongly together, and the differentials tie the wheels of an axle weakly. The engine lets go of a wheel that spins, and the brakes of one that locks.
3. **Suspension.** Each hub moves by itself along the up axis of the body, with its own mass, between the tire and a spring with a shock absorber, stops at both ends (12 cm up, 13 cm down) and the sway bar of its axle.
4. **Tire.** The ground is read at nine places along the wheel, and the nearest point of that profile to the hub gives the contact, so a wheel climbs what is in front of it and not only what is under it. The load comes from how much the tire is squeezed. The grip comes from the slip, forward and sideways together, through the rubber (`Tire::bend`), a spring that lets go as the wheel rolls: this is what keeps a stopped vehicle still on a slope. At its best it is 0.85 of the load, in any direction, and a fifth less when the tire slides. A tire that carries more than its share grips less for each newton (`spec::grip`), so a turn, which leans the body on its outer wheels, costs grip.
5. **Stability control** (`stability::help`), as in the real Jeep, with only the brakes and the engine to act. When the vehicle turns more than it is steered, it brakes the outer front wheel; when it turns less, the inner rear one; and it lets the engine go. When the body is about to lean as far as its springs let it, it brakes the outer front wheel, which then lets go of the ground sideways instead of tipping the body over. It does nothing under 18 km/h or with the handbrake.
6. **Body.** The forces of the wheels, of the hull where it touches the ground (16 points), of the air and of the water turn and move it.

7. **Solid things.** Where the body has run into a [trunk or a rock](#solid-things), the speed that carries it there is taken away at once, with a small bounce (`CRASH_BOUNCE`) and the rub of the bark along the ground (`BARK_GRIP`), and the body is put back outside. A hit off the middle turns it. This holds at any speed that the Jeep reaches.

The ground is `Floor::drawn`: the triangles that are drawn near the camera, and the roads. The pose that is drawn is between the last two steps. A frame of 60 a second costs under 0.1 ms.

## At rest

The springs and the tires never quite stop: left alone, the body keeps moving by a tenth of a millimetre, which is enough to have everything that looks at it done again at each frame. After a second within 2 mm and 0.1° of one place, with no key that drives it, the steering and the pedals released, and no hub or wheel moving, the vehicle sleeps: no step is made and it stays the same to the last bit. It wakes for W, S, A or D, when the handbrake is pulled or let go, when its tuning or the water level changes, or when the ground under a hub moves by more than a millimetre. A slope that it rolls down moves it farther than that in a second, so it does not fall asleep on one.

## Solid things

The trunks of the forest stop the Jeep. Each is a capsule, standing or leaning as in its model ([trees](MODELS.md#what-is-solid-modelssolidrs-modelstreers-modelsrockrs)), placed with the turn and the size of its copy (`collision::forest_trunk`, which shares the turn with `scatteredPlacement` of `model.hlsl`). At each frame the logic gathers those within 6 m and 0.2 s of speed (`logic/obstacles.rs`). The body is met by two boxes (`SOLIDS`): the chassis and hood from the bumper to the spare wheel, and the cabin over it; shapes [set by hand](MODELS.md#what-is-solid-modelssolidrs-modelstreers-modelsrockrs) on its model replace them. A trunk only pushes the body aside, it does not hold it up.

The rocks of the forest, of its undergrowth too, are ground and walls. A rock whose top is no higher than 0.4 m under the center of mass, about 0.35 m above the ground that the Jeep stands on, is ground: the wheels climb it and the hull rests on it, as on a step of the terrain. A higher one stops the body, whose boxes are tried against it at places 0.5 m apart, and is pushed out down the slope of the rock, level with its middle, so that the blow turns it without rolling it over. A start on a rock is moved to the nearest clear place within 18 m. A rock is the height of its top (`collision::Boulder`), so a hollow or an overhang of it is filled in.

The foliage does not stop the Jeep; it does stop the [airplane](AIRPLANE.md#start-and-crash) and the [helicopter](HELICOPTER.md#crashes).

**F3** shows or hides what is solid: the two boxes, rings around the trunks and a net over the rocks that are near, the nearest first and as many as a view draws (`MAX_GUIDES`). The land and the foliage hide the lines behind them.

## What it can do

Nothing helps the vehicle that a real one does not have. On level ground it is close to what the press measured (0.73 g sideways and about 42 m to stop from 100 km/h, for a four-door with this engine on road tires; about 7.5 s from 0 to 60 mph for the Rubicon):

| | |
|---|---|
| 0 to 100 km/h | 7.5 s |
| 100 km/h to 0 | 48 m |
| Sideways | 7.0 m/s² |
| Radius of the tightest turn at 60 and 100 km/h | 40 and 114 m |

The driver has to slow down before a turn. On level ground the steering alone does not tip it over; a bump taken sideways, a side slope or a bad landing does.

## Keys

W accelerates, S brakes, A and D steer, C goes from the camera behind to the cockpit and back, Space is the handbrake, which locks the rear wheels and lets go of their shaft, and F3 shows what is [solid](#solid-things). S backs up only when it is pressed again once the vehicle has stopped; W then brakes and goes forward again.

## Camera

There are two views, and C goes from one to the other. Play starts behind.

**Behind.** The mouse turns it around the vehicle, 7 m away. After 1.5 s without the mouse it comes back behind a vehicle that goes forward at more than 7 km/h. It stays 1.83 m above the ground and 0.5 m above the water. It follows the height of the vehicle with a little delay, which ends once they are within a millimetre, so that the view of a vehicle at rest is still.

**Cockpit.** The eyes of the driver, at the bone `cockpit camera` of the model, with a field of view of 72°. They turn, pitch and lean with the body, and stay at the bone although it is lower than the 1.83 m that eyes keep above the ground elsewhere. The mouse turns the head, up to 149° to each side, and after 1.5 s without it a vehicle that goes forward at more than 7 km/h looks ahead again, as behind.

## Looks

The vehicle is the model of the entity that has the Jeep logic (`show` in `logic/jeep.rs`). In a scene where no logic takes the keys, Play adds a Jeep that takes the entity called `player`, in any case. Without an entity, if it has no model or until the model is loaded, it is the placeholder.

**The entity goes with the vehicle.** At each frame its transform becomes the place of the root of the model, at the scale that it had, and all that is under it in the hierarchy (models, lights) follows, as with any parent. A driven Jeep starts in front of the camera, so the entity goes there first, unless **Start at the camera** is off: it then starts where the entity is, headed as its model faces, as does a Jeep that is not driven. When the game ends, or the window closes, the scene is put back as it was.

**The rig** (`Rig`) finds the bones by their names, whose words may be joined by anything or by capitals (`wheel_FL`, `Wheel.FL`, `FrontLeftWheel`):

| Bone | Found by | What moves it |
|---|---|---|
| Wheels | `wheel`, `tire`; the two in front also `front`, `F`, `FL`, `FR`, `LF` or `RF`. Left and right come from where they are | roll, and what a missing bone above them would do |
| Steering | `steer`, `knuckle` or `upright`, above one wheel | the steering of that wheel |
| Solid axle | `axle`, above the two wheels in front or in the rear | goes up and down and leans so that its two hubs are where the simulation has them. Without it each wheel moves by itself |
| Shocks | `shock`, `spring`, `damper` or `strut`, two named alike but for `upper`/`lower` or `top`/`bottom` | each points at the other; a mesh that both hold stretches between them |
| Steering wheel | `steering wheel` | turns about its Y axis, 14 times as much as the wheels |
| Eyes | `cockpit camera` | nothing: its place is that of the eyes in the cockpit view, which looks ahead whatever way the bone points. Without it they are where a driver sits in the placeholder |

The others follow their parent. The model is turned so that its front wheels are in front, centered on its wheels and put on the ground by the lowest point of its box: it may face any way in its file. Its size stays its own, and the physics keeps that of `spec.rs`: a wheel of another radius slides a little as it rolls. A model without the bones of four wheels moves in one piece, facing -Z.

**The placeholder.** `looks::models` makes three models (the body, a wheel, a link of the suspension) that the renderer keeps (`Models::add`), and `looks::instances` places them each frame: the body, four wheels that steer, roll and go up and down, and for each a spring and an arm stretched from the body to the hub.

## Limits

- The real Rubicon has solid axles; the wheels here are independent on purpose. A model with solid axles leans them to follow the wheels.
- What is under the entity follows its body, not its wheels, and the ground does not stop it.
- Vehicles do not collide with each other.
- One kind of ground: mud, snow and asphalt grip the same.
- Only the trunks and the rocks of the forest are solid: not the branches, the bushes of the undergrowth or the entities, and no tree gives way, however thin. A forest model in which no trunk is found and whose mesh is open is not solid. The camera behind does not go around a rock. It does not crawl over the larger rocks as a real one does, and a hit at speed can still roll it over now and then.
- No low range, no lockers, no sound. Water only slows the vehicle.
- A vehicle on its roof stays there: Escape, then Play, starts again.
- The sun shadows of the Jeep are drawn apart from those of what stands still ([Shadows](RENDERING.md#shadows)), so driving does not draw the forest again at each frame.
