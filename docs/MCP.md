# MCP server: the editor in Claude Code

The editor listens for clients of the [Model Context Protocol](https://modelcontextprotocol.io) such as Claude Code, which can then read and edit what is open in it: the terrain, its ground and biomes, trees and atmosphere, and everything of the Asset Library and of the Tree Editor.

## Connecting Claude Code

1. Start the editor (`cargo run --release --locked`). The **MCP server** group of the Settings panel says where it listens.
2. Start Claude Code in the folder of the repository. It reads `.mcp.json` and asks once to approve the server `rustgine`. From another folder: `claude mcp add --transport http rustgine http://127.0.0.1:47831/mcp`.
3. `/mcp` in Claude Code shows the connection, and reconnects if the editor was started after it.

The server is on by default for a run that a user sees, and listens on `127.0.0.1:47831` only. The setting **Enabled** turns it off. `RG_MCP=off` does the same for one run; `RG_MCP=<port>` turns it on at another port, also with `RG_SETTINGS=none`, `--capture` or `RG_MEASURE`, which do not listen otherwise. A second editor finds the port taken and says so in its panel.

There is no password: any program of this computer can connect, and so act on the map and on the files that the user can write (maps, exports, imports). Web pages cannot: a request with the `Origin` of another site, or for another `Host`, is refused.

## Tools

| Tool | Does |
|---|---|
| `get_status`, `screenshot`, `set_camera`, `undo` | What is open, a picture of the 3D view, of the preview of an asset (`view`: `asset`) or of that of a tree (`tree`), the camera, undo and redo |
| `new_map`, `open_map`, `save_map` | The files of maps |
| `generate_terrain`, `get_terrain`, `set_terrain`, `sculpt_terrain` | Generate as the Terrain panel does; heights and a map seen from above; water level, vista; the brushes |
| `get_ground`, `set_ground`, `paint_ground` | The stack of layers of the ground, their terrain types, their looks, the rules that place them, their order, painting |
| `edit_trees` | The models of the biomes placed by hand, which the map calls its trees: plant, place one by one, erase |
| `get_atmosphere`, `set_atmosphere` | Sun, haze, lens, clouds (with their presets), god rays, ground wind |
| `get_biome`, `set_biome` | A biome of the map (`map`) or of the library (`asset`); `set_ground` gives a biome to a layer |
| `list_assets`, `get_asset`, `show_asset` | What the library holds, all about an asset, opening it in its window |
| `create_asset`, `update_asset`, `rename_asset`, `duplicate_asset`, `delete_asset`, `move_asset`, `edit_folder` | Trees, biomes and materials, the settings of textures (type, compression, mipmaps) and of models (distances, materials), folders |
| `get_effect`, `set_effect`, `place_effect` | The [particle effects](VFX.md): read and write their `.vfx.toml` text or start one from a template, and put one in the scene, as a new entity or on an existing one, with its exposed settings |
| `profiler` | What the frames spend on the GPU, the CPU and the memory (the [profiler](PROFILER.md)): start and stop the recording, a summary by zone, the memory, a capture file |
| `import_texture`, `replace_texture_picture`, `import_model`, `reimport_model`, `export_tree` | Pictures and USD files in, `.usdz` trees out |

Not there: entities other than those that play an effect (camera, lights, models in the scene), rivers, roads, and Play.

Paths are absolute paths of this computer. `tools/list` gives the arguments of each tool.

## What it does to the editor

* A call is carried out on the thread of the engine, between two frames, one at a time: the user watches it happen. A generation or an import answers when it has ended; the editor stays usable, with the dialog that it shows for them.
* An edit is refused while Play runs, while a map is generated, and while the user is in the middle of a stroke or of a drag.
* Edits of the relief, the ground, the paint, the placed trees and the biomes of the map are undo steps, as those of the user. Those of the atmosphere, the water level excepted, are not.
* The assets are written at once. A tree or a biome that is open with unsaved edits, and a map with unsaved changes, are only thrown away with `discard_unsaved`; files are only replaced or deleted with `overwrite` or `force`. No Windows message box is shown.
* A biome and a map only name models of the library, never a tree of the tree editor: to grow one, `export_tree` it, `import_model` the file and add that model with `set_biome`. `set_biome` with `asset` also replaces the copy of the same name that the map has, as an undo step. `undergrowth_density` scales the covers of all of the undergrowth. Its `undergrowth` replaces the whole list of low plants, each with a `model`, a `cover` and scales ([BIOMES](BIOMES.md#undergrowth)). `get_biome` names the model of each entry of `models`, as renaming it leaves the `name` of the entry, and marks one that is gone with `missing`.
* A screenshot waits for the scene to settle. A minimised editor draws none. In an HDR window, what is brighter than the white of the interface is clipped to it, so a bright sky can look flatter than on screen.

## Code

| Path | Holds |
|---|---|
| `src/mcp.rs`, `src/mcp/` | The server: as much of HTTP as it needs (`http.rs`), the protocol (`protocol.rs`). It knows nothing of the editor and uses no crate of Windows |
| `src/editor/mcp.rs`, `src/editor/mcp/` | The calls carried out in the editor: the list of the tools (`tools.rs`), the arguments (`args.rs`), the tools by subject, the pictures |
| `src/renderer/grab.rs` | The read-back of the views and of the preview |

The protocol is Streamable HTTP without streams: one `POST /mcp` per message, answered with JSON. Both forms of it are answered, that of 2026-07-28 (`server/discover`, the version in each request) and the older one that starts with `initialize`.

A new tool takes an entry in `tools.rs` (and in `READ_ONLY` if it changes nothing), an arm in `dispatch` and its function. It should change the editor through what the panels use, so that the undo, the renderer and the library follow.
