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

### Folders

A folder is an entity that only groups others in the tree (`World::spawn_folder`, `is_folder`). It has an identity and a name like any other and counts among the entities and the levels, but its transform stays the identity and it takes no component. It is at the top or in another folder, never under an entity (`Error::FolderUnderEntity`), so what goes in or out of one keeps its transform to the bit.

### Components (`ecs/component.rs`)

| Component | Fields |
|---|---|
| `Camera` | vertical field of view 10 to 120° (60), near plane 0.05 to 10 m (0.12, the editor camera's), no far plane, `play_from_here` (only one camera of a world has it: giving it to one clears the others) |
| `Effect` | the identity of a [particle effect](VFX.md) or none, whether it plays on start (yes), a seed (0) and, for the settings that the effect exposes, its own intensity, colour, size and rate |
| `ForceField` | moves the particles of the effects ([VFX](VFX.md#force-fields)): kind Wind, Vortex or Pull, radius 0.1 to 500 m (6), strength -200 to 200 (6): m/s, or m/s² for Pull |
| `Light` | kind Point or Spot (the Sun is in the atmosphere), colour, intensity 0 to 1 000, range 0.5 to 500 m, spot angle 5 to 170° (spot only) |
| `Logic` | the name of a [game logic](LOGIC.md) and the parameters that differ from its defaults (32 at most, names of 64 bytes at most) |
| `Model` | the identity of a model of the library ([MODELS](MODELS.md)) or none, and whether it casts shadows (yes; a model that casts none in its own settings never does, [MODELS](MODELS.md#the-levels-of-a-model-modelslodsrs)). The scene keeps the identity of a model that the library lacks |

A camera and a light look along the -Z axis of their entity. Point and Spot lights light the scene in the editor view and in Play ([RENDERING](RENDERING.md#lights-of-the-entities): 32 at most, no shadows, not the water surface), and the editor draws their reach. `World::insert` brings a component's numbers into range.

## In the editor

The entities are `EditorState::entities`, next to the map and not in it: generating a map leaves them alone, New and Open clear them.

**Scene panel** (`ui/scene_panel.rs`). The entities are rows of the tree like Atmosphere and Terrain, nested by parent, with their components at the right end of the row. The folders come first at each level, with the icon of a folder and the number of things directly in them. Over the tree, one row that stays while the tree scrolls (with a scrollbar that always shows) has **Add**, **New folder** and the **Filter** field, as in the [Asset Library](EDITOR.md#asset-library-uilibraryrs). The filter keeps the rows whose names hold what is typed, the case aside (Atmosphere, Terrain, Ground, the roads and the entities alike), with what holds them, opened; adding or renaming clears it and opens what holds the row. What the buttons add goes to the top of the tree, outside any folder. **New folder** (the button with a folder) makes one whose name is typed at once. **Add** (Entity, Camera, Light, Model, Effect, Force field) puts a new entity on the ground under the middle of the view (`tools/pick.rs`, never under the water), nearer if that is farther than three times the height of the camera over the ground (at least 20 m), or 20 m in front of the camera where there is none; The right button on a row selects it and opens a menu. **New** (the same, and Folder) adds under the row, which opens if it was closed: under an entity the new one starts at its place, in a folder it goes where **Add** puts it, and a folder can only go in a folder. **Duplicate** (Ctrl+D) and **Delete** (Del) act on the row and what is under it. On Atmosphere, Terrain and Ground those two are greyed, and New adds at the top of the tree. On the empty room under the tree the menu has only New, which adds at the top. Double-click or F2 renames in the tree (Enter keeps, Escape drops). Dragging an entity onto a folder puts it in, and onto another entity makes it a child; it keeps its place in the world. Dropping it on Atmosphere, Terrain, Ground or the empty room under the tree takes it back to the top (`Ui::drop_room`). Deleting a folder deletes what is in it. A folder has no marker and no handles in the view. The row's identity is the entity's, so a rename does not close it. A change that is refused (a taken name, a cycle, too many entities) is said in red under the buttons.

**Properties** (`ui/entity_panel.rs`). The name (a taken one is refused and the old one stays), the ID with a **Copy** button (16 digits), the parent, **Transform** (position in metres, yaw, pitch and roll in degrees, scale per axis, all relative to the parent; **Place on ground** sets the world height to the ground's, `Floor::ground`), then a section per component, whose header has a button that removes it (and, for the camera, the view through it; for the logic, the reset of its parameters), and **Add component**. The Model section chooses among the models of the library, says **Missing model** when the scene's is not in it, and has a button beside the choice that opens the Asset Library on it. Fields are drag boxes and sliders, so a field is one step and not one per frame.

**Undo.** `History` keeps the entities as they were when an edit began (`touch_entities`, called by `EditorState::edit_entities` and by the name and parent changes) and makes one step when no item is active any more (`commit_entities`, in `sculpt::update`): a field edit, an add, a delete, a rename, a reparent and an added or removed component are one step each. The step is a whole `World` that undo and redo swap; the selection falls back to Terrain if its entity is gone.

**Framing** (`ui/view_panel.rs`, `Camera::frame_sphere`). **Frame the selection**, in the toolbar of the Viewport, or X, moves the editor's camera to see the boxes of the models of the selected entity and of what is under it. An entity without a model counts as its place, or not at all if it has no component and only groups others, and at least 1.5 m around the middle is framed. The camera keeps its direction unless the ground is in the way; a hill between the two may still hide the entity. It leaves the view through a camera.

**Tools** (`tools/transform_tool.rs`, `tools/transform_gizmo.rs`, `tools/markers.rs`). The toolbar has **Select**, **Move**, **Rotate** and **Scale** (Q, W, E, R), a **World/Local** button for the axes of the handles (Scale always follows the entity) and **Snap**; the first two settings are saved (`gizmo_local`, `gizmo_snap`), the tool is not. A tool is exclusive with the terrain and tree brushes, and goes on from one selected entity to the next; Escape or a second click puts it down. The handles are drawn by the interface over the view (like the brush ring), at the entity's world origin and about 110 interface units across at any distance, placed as the view draws them, lowered by the curve of the Earth (`ViewState::project`). The one under the mouse (8 units) is yellow.

- **Select**: no handles. A click on an entity's marker, or on its model, selects it.
- **Move**: three arrows and, between each pair, a square that moves in that plane.
- **Rotate**: three rings; only the near half of a ring takes the mouse. The angle is the one of the mouse in the ring's plane, so a drag may go round several times.
- **Scale**: an axis with a cube, or the cube in the middle for all three; dragging along an axis by its own length adds 100 %.

A drag starts from the numbers of the frame it began on and is solved from the mouse ray each frame, in the space the view draws; the result is raised again and brought back to the entity's own space through its parent, so a child of a turned or scaled entity follows the handles. Ctrl or **Snap** gives steps of 1 m, 15° and 0.1 from where the drag began. A number beside the mouse shows the move, the turn or the factor. Escape puts the entity back. The whole drag is one undo step, ended when the button is released. Every entity has a marker in the view, unless its model is drawn and stands for it ([MODELS](MODELS.md#in-the-scene)): its symbol and its name (the first 1000; drawn by the interface, so not in the game); a click on a marker selects that entity. A left click on the view that takes nothing (no marker, no handle of the tool) selects nothing (`SceneItem::None`), with Select, Move, Rotate, Scale or no tool; a brush owns the click, and the end of a fly or of a drag is not a click.

**What a component looks like** (`tools/visuals.rs`). For the selected entity only, lines in the view, drawn by the renderer into the picture with the scene's depth (`Shell::guides` carries them, [RENDERING](RENDERING.md)), so that the land, the trees and the water hide the part of them that lies behind, unlike the markers and the handles, which the interface draws over everything: a point light's range as three circles, a spot as a cone `range` long along its side with the opening of its angle, a camera as a pyramid with the field of view and the aspect of the view (about 1.2 gizmo lengths deep, with a mark over the top edge), where the particles of an effect are born (the shape of each emitter, orange, with lines that open by its spread), and the reach of a force field as three blue circles with arrows of what it does. Lines are 1.5 pixels wide with a dark halo. Nothing is drawn while the view looks through a camera and in the game. The lights themselves are in the renderer, not here.

**View through a camera.** The button with an eye in the header of the Camera section of Properties makes the Viewport draw the scene as that camera sees it (`Camera::through`: its world position, yaw and pitch with the roll dropped, field of view and near plane), in an amber frame with the label "Camera: name". It is the same single render with another `Camera`, so it costs nothing more, and there is no inset. `Shell::through` holds it; the editor's camera is not changed, and the status bar still gives its position. Meanwhile the tools, markers and component lines are off (`state.view` is `None`). The same button, Escape or the button that moves the editor's camera leaves; so do Play and the camera being deleted or losing its component. Not saved. A true picture-in-picture was left out: the renderer has one set of per-view state (terrain level of detail, forest and grass draws, shadow cascades), so a second view would cost nearly a whole frame.

**Play from a camera.** The play button (`ui/play.rs`, using `Camera::through` too) starts from the camera entity that has **Play from here**, if there is one: the Jeep is put on the ground 7 m in front of its world position, headed along its yaw, and the camera behind it takes the lens (`Camera::lens`) of the entity, its field of view and near plane, which Escape sets back to the editor's. Without one it starts from the view as before.

**Logic.** While Play runs, the logic of an entity moves it ([LOGIC](LOGIC.md)), and the scene is back as it was when Play ends. In a scene where no logic takes the keys, Play adds a Jeep, and an entity called `player` that has a model gives it its looks ([VEHICLE](VEHICLE.md#looks)).

## Files

The entities are the `[[entities]]` of the `.map.toml` file of the map ([TERRAIN](TERRAIN.md#map-files-editormap_textrs-editorheightsrs)); in an old `.rgterrain` file they are flag 1024 (words in `ecs/binary.rs`). Saving takes the map and the world, and `map_file::load` returns both. Identities, names, parents (always stored before their children) and local transforms are kept exactly; a file with a zero or repeated identity, a name used twice in any case, a parent that is not yet read, a rotation that is not a unit quaternion, a value that is not a number, more than 10 000 entities or two cameras that play is refused. Numbers out of their range are brought into it. New and Open replace the entities with those of the file, or with none.
