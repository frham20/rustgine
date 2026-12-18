# Entities

The scene holds entities: things that stand in the world, have a transform, a name and an identity, and carry components. The data is in `src/ecs/` (no Direct3D; the editor depends on it, never the reverse).

## The world (`ecs/world.rs`)

`World` owns every entity and every component. Entities live in slots of a vector, found by a `Handle` (slot index and the generation of the slot, so that a link to a removed entity never reaches the one that took its place). The public API speaks in `EntityId`s, the identity that files keep. Components of a kind are in a column indexed by slot (`ecs/component.rs`); an entity that lacks one leaves a hole. `World` is `Clone` and `PartialEq`: undo swaps whole snapshots of it.

| Rule | Value |
|---|---|
| Entities per scene | 10 000 (`MAX_ENTITIES`) |
| Levels of hierarchy | 64 (`MAX_DEPTH`) |
| Name | unique in the scene without regard to case, at most 128 bytes, no control characters, `Entity` if empty |
| Order | siblings keep the order in which they were added, a copy comes right after its original |

### Identity (`ecs/id.rs`)

`EntityId` is 64 bits, never 0, drawn when the entity is created and never changed, by a rename or otherwise. The bits are the standard library's `RandomState` (SipHash with keys drawn from the system) over the clock in nanoseconds and a counter, so that there is no dependency on a random generator; the world redraws if the identity is taken. It is shown as 16 hexadecimal digits in four groups, `9F3A·61C2·D07B·4E18`. A copy gets a new identity.

### Names

`spawn` and `duplicate` give the first free name that starts like the one asked for: `Campfire`, `Campfire 2`, `Campfire 3`. A number that already ends the name is replaced, so a copy of `Campfire 2` is `Campfire 3`. `rename` refuses a name that another entity has and keeps the old one (`Error::NameTaken` carries the other entity's name).

### Hierarchy

An entity has no parent or one. Its `Transform` (position in metres, rotation as a quaternion, scale per axis from 0.001) is relative to the parent, or to the world without one. The world matrix is the product of the transforms from the outermost parent down (`World::world_matrix`). There are no cycles: `set_parent` refuses a parent that is the entity or under it. `set_parent` keeps the entity where it is in the world by changing its local transform; under a rotated parent with an uneven scale a child can be sheared, and the nearest transform without shear is kept. `remove` takes the children with it; `duplicate` copies the subtree.

Rotation is edited as yaw, pitch and roll in degrees with the signs of `Camera` (`camera.rs`): yaw 0 faces -Z and turns toward +X, a positive pitch looks up.

### Components (`ecs/component.rs`)

| Component | Fields |
|---|---|
| `Camera` | vertical field of view 10 to 120° (60), near plane 0.05 to 10 m (0.12, the editor camera's), no far plane, `play_from_here` (only one camera of a world has it: giving it to one clears the others) |
| `Light` | kind Point or Spot (the Sun is in the atmosphere), colour, intensity 0 to 1 000, range 0.5 to 500 m, spot angle 5 to 170° (spot only) |

A camera and a light look along the -Z axis of their entity. Lights are data for now: the editor draws them, the renderer does not light the scene with them. `World::insert` brings a component's numbers into range.
