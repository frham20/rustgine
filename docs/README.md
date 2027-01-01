# Developer documentation

Written for whoever changes the engine next. The rules of work (language, tests, builds, git) are in [AGENTS.md](../AGENTS.md); these pages describe the code.

| Page | Read it for |
|---|---|
| [ARCHITECTURE.md](ARCHITECTURE.md) | Modules, startup, the two frame loops, how an edit reaches the screen, threads, GPU synchronisation |
| [CONTENT.md](CONTENT.md) | The content folder: the assets as text files, how they are written, models of an older version |
| [RENDERING.md](RENDERING.md) | Passes of a frame, targets, root signatures and registers, shaders, values shared between Rust and HLSL |
| [TERRAIN.md](TERRAIN.md) | The map, level of detail, surroundings, water, forest, grass, generator, map files |
| [ROADS.md](ROADS.md) | Roads: points and curves, the ground under them, the tools, the file |
| [RIVERS.md](RIVERS.md) | Rivers: points and curves, their channels and water, the tools, the file |
| [BIOMES.md](BIOMES.md) | Biomes, which layers of the ground have: trees and the look of the grass, `.biome.toml` |
| [TREES.md](TREES.md) | The tree editor: the generator, levels of detail, `.usdz` export, saved trees, the preview |
| [ENTITIES.md](ENTITIES.md) | Entities of a scene: identity, names, hierarchy, transform, camera, light and model components |
| [MODELS.md](MODELS.md) | Models: the USD import, levels of detail and materials, its files, the library |
| [MATERIALS.md](MATERIALS.md) | The PBR materials of the library, `.material.toml`, their panel and their preview |
| [VFX.md](VFX.md) | Particle effects on the GPU: the `Effect` component, `.vfx.toml`, how the particles are moved and drawn, their limits |
| [TEXTURES.md](TEXTURES.md) | The textures of the library: types, mip levels, compression, `.texture.toml`, their panel and their preview |
| [LOGIC.md](LOGIC.md) | Game logic: the logics of the entities, their parameters, how to write one |
| [VEHICLE.md](VEHICLE.md) | The Jeep of Play: suspension, tires, drivetrain, camera, the bones of the model of the player, placeholder |
| [AIRPLANE.md](AIRPLANE.md) | The biplane of Play: controls, flight model, start and crash, the model of the entity |
| [HELICOPTER.md](HELICOPTER.md) | The Huey of Play: controls, the pilot's help, flight model, crashes, the model of the entity |
| [PROFILER.md](PROFILER.md) | The profiler of the editor: what its window shows, how the GPU, the CPU and the memory are measured |
| [MCP.md](MCP.md) | The MCP server: connecting Claude Code to the editor, its tools and what they do to it |
| [EDITOR.md](EDITOR.md) | Controls, panels, the Asset Library, tools, undo, Play mode, settings file, command line |
| [FEATURES.md](FEATURES.md) | Every feature, where its code is and what its settings are |
| [EXTENDING.md](EXTENDING.md) | Recipes to add a setting, an effect, a pass, a shader, a tool, and how to check it |
| [PERFORMANCE.md](PERFORMANCE.md) | How to measure, the reference numbers, what was tried |
| [KNOWN_ISSUES.md](KNOWN_ISSUES.md) | Limits, defects and technical debt |

Where to start for a change:

| The change is about | Read | Then open |
|---|---|---|
| A look or an effect | RENDERING, then EXTENDING | `src/scene.rs`, `src/renderer/passes.rs`, the shader |
| The shape of the land | TERRAIN | `src/terrain/` |
| The Asset Library | EDITOR | `src/editor/ui/library.rs`, `src/editor/assets.rs` |
| A tool of the MCP server | MCP | `src/editor/mcp/` |
| A road | ROADS | `src/roads/`, `src/editor/tools/spline_tool.rs` |
| A river | RIVERS | `src/rivers/`, `src/terrain/water.rs` |
| An editing tool or a panel | EDITOR, then EXTENDING | `src/editor/` |
| A tree or the tree editor | TREES | `src/trees/`, `src/editor/tree_editor.rs` |
| A model or its import | MODELS | `src/models/`, `src/editor/model_library.rs` |
| A material | MATERIALS | `src/materials/`, `src/editor/material_library.rs` |
| A texture or its compression | TEXTURES | `src/textures/`, `src/editor/texture_library.rs` |
| A logic of the game | LOGIC | `src/logic.rs`, `src/logic/` |
| A particle effect | VFX | `src/vfx.rs`, `src/renderer/particles.rs`, `shaders/particles.hlsl` |
| The Jeep or its driving | VEHICLE | `src/vehicle.rs`, `src/vehicle/` |
| The biplane or its flight | AIRPLANE | `src/airplane.rs`, `src/airplane/` |
| The Huey or its flight | HELICOPTER | `src/helicopter.rs`, `src/helicopter/` |
| The flora of a map | BIOMES | `src/biomes/`, `src/renderer/scenery/forest.rs` |
| A file of an asset | CONTENT | `src/content.rs`, `src/text_file.rs` |
| A file or a saved setting | EDITOR, TERRAIN | `src/editor/persist.rs`, `src/editor/map_file.rs` |
| Speed | PERFORMANCE, PROFILER | `src/editor/measure.rs`, `src/renderer/timing.rs`, `src/profiler/` |

**Keep these pages true:** a change that adds or alters a feature updates the page that describes it, in the same commit. They describe the present code; history belongs to git. The documents that they replaced (a developer guide, plans, a code review and a long performance log) are in the history of `docs/`.
