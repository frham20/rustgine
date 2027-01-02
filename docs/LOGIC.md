# Game logic

A logic is code of the game that runs an entity while Play does. It is written in `src/logic/` (no Direct3D), registered in a table, given to an entity by its **Logic** component, and tuned per entity by the parameters that it names.

| File | Holds |
|---|---|
| `logic.rs` | `GameLogic`, what a logic does; `Context` and `Player`, what it sees; `Visitor`, how it names its parameters; `LOGICS`, the table of the logics |
| `logic/session.rs` | `Session`: the logics of the scene while the game plays |
| `logic/jeep.rs` | the Jeep: the vehicle of [VEHICLE](VEHICLE.md), the keys, the camera, the model |
| `logic/biplane.rs` | the biplane: the airplane of [AIRPLANE](AIRPLANE.md), the keys, the mouse, the camera, the model |
| `logic/huey.rs` | the Huey: the helicopter of [HELICOPTER](HELICOPTER.md), the keys, the mouse, the cameras, the model |
| `logic/terrain_effects.rs` | the effects of a logic by terrain type |
| `logic/spin.rs` | turns its entity: the simplest one |

## The logics

| Name | Parameters (default) |
|---|---|
| Jeep | Driven (yes), Start at the camera (yes), Drop height (0.7 m), Engine torque, Tire grip, Brake force and Spring rate (factors, 1), Steering lock (36°), Top speed (160 km/h), Stability control (yes), Camera distance (7 m), Dust (none), On dirt to On water (none, [below](#effects-by-terrain-type)) |
| Biplane | Flown (yes), Start at the camera (yes), Height (500 m), Start speed (198 km/h), Engine power and Engine effects (factors, 1), Mouse sensitivity (1), Stick centering (1.5), Inverted mouse (no), Model turn (180°), Camera distance (18 m), Crash effect (none) |
| Huey | Flown (yes), Start at the camera (yes), Start in the air (no), Mouse sensitivity (1), Inverted mouse (no), Model turn (180°), Camera distance (18 m), Downwash (none), On dirt to On water (none, [below](#effects-by-terrain-type)), Crash effect (none) |
| Spin | Turn speed: yaw, pitch and roll per second (45°, 0, 0) |

## A game (`Session`)

Play makes one logic for each entity that has a Logic component with a known name, in the order of the Scene panel, with the defaults of the code and then the parameters of the entity. The first of them whose `plays` is true gets the keys, the mouse and the camera. **If none does, Play adds a Jeep**, which takes the model of the entity called `player`, in any case, unless that entity already runs a logic; so a scene without any Logic component plays as a Jeep.

At each frame of the game, every `start` runs once, before the first `update`; then the `update`s, in the same order. A logic moves entities through `Context::world`, adds what it draws by itself to `Context::shown` (and hides the model of an entity that it draws), and places the camera if it has `Context::player`. `Context::forest` tells it the copies of the forest near a place, for what they [stop](VEHICLE.md#solid-things), and while `Context::show_solids` (F3) is set it may add the edges of what is solid to `Context::shown`.

**Effects and force fields.** A logic does not add entities for what it throws up: it names effects of the library in its parameters and shows them through `Context::shown` ([VFX](VFX.md#in-the-game)):

- `effects`: played where the logic says for as long as it pushes them, each frame, with a factor on the births (0 lets the particles that live go on). The Jeep's **Dust** is under each rear wheel, from 1 m/s and in full at 12. The Huey's **Downwash** plays at eight places of a ring of the ground around it, with four times its births at each, from nothing 25 m up to full near the ground with full power. Both may differ [by terrain type](#effects-by-terrain-type).
- `blasts`: set off once. The **Crash effect** of the Biplane and of the Huey plays where they crashed; the Biplane waits 2 s there before it flies again.
- `fields`: force fields for this frame. The rotor of the Huey blows what is under it down, and out along the ground, with or without an effect of its own.

### Effects by terrain type

The Jeep and the Huey have, beside **Dust** and **Downwash**, one effect for each [terrain type](TERRAIN.md#terrain-type-terrainfootingrs): **On dirt**, **On grass**, **On rocks**, **On snow**, **On ice**, **On asphalt** and **On water**. Each rear wheel, and each place of the ring of the rotor, plays the effect of the type that is under it, or Dust or Downwash where that type has none. On water, only **On water** plays for the Jeep; the Huey falls back to Downwash there. A type with an effect of its own needs no Dust or Downwash. To have nothing on a type while Dust plays on the others, give it an effect that has no births.

When a wheel leaves a type, its effect stays 10 s with no births, for the particles in the air to live out (`logic/terrain_effects.rs`).

**The scene is put back.** The session keeps a copy of the entities when the game starts and restores it when it ends, or when the window closes: nothing that a logic does is saved or enters the undo history.

## In the editor

**Add component › Logic**, then choose the logic in the **Logic** section of Properties. Under it are its description and a control for each parameter. Only the values that differ from those of the code are kept, so a new default in the code reaches the entities that did not change that parameter; the reset button in the header of the section drops them all. Choosing another logic drops them too. A logic that the program does not have is shown as **Missing logic**, and the scene keeps it. An edit is one undo step, as for any component.

An entity has one logic at most.

## Writing one

1. A file in `src/logic/` with a struct that implements `Default` and `GameLogic`:

```rust
pub struct Lift {
    speed: f32,
}

impl Default for Lift {
    fn default() -> Self {
        Self { speed: 1.0 }
    }
}

impl GameLogic for Lift {
    fn params(&mut self, visitor: &mut dyn Visitor) {
        visitor.number("Speed", "Metres per second.", [-10.0, 10.0], "%.1f m/s", &mut self.speed);
    }

    fn update(&mut self, context: &mut Context) {
        let Some(id) = context.entity else { return };
        if let Some(mut transform) = context.world.transform(id) {
            transform.position.y += self.speed * context.seconds;
            context.world.set_transform(id, transform);
        }
    }
}
```

2. Its module and a line of `LOGICS` in `logic.rs`. The editor lists it from there.

A parameter is a flag, a number, three numbers or an effect of the library (`Visitor`). Its name is what the map file keeps: renaming one loses the values that entities had for it, and the same for the name of a logic, which shows as missing.
