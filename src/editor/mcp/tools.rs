//! The tools as a client is told of them: their names, what they do and their arguments.

use crate::vfx::templates::TEMPLATES;
use serde_json::{json, Value};

/// What a model reads before it uses the tools.
pub const INSTRUCTIONS: &str = "\
These tools act on the Rustgine terrain editor that is open on this computer: the user \
watches the same map in its window.

Positions are in metres. The map is a square centred on [0, 0]: x grows to the east and z \
to the south, so north is -z. y is the elevation.

Look before and after an edit: get_status and get_terrain describe the map, screenshot \
shows the 3D view, and set_camera moves it. Edits of the terrain, the trees, the ground \
and the biomes of the map can be undone with undo. Edits of the atmosphere and of the \
assets of the library cannot; the answer of set_atmosphere gives the previous values.

The Tree Editor holds trees (procedural conifers and broadleaves, which export_tree writes to .usdz and \
import_model brings back as models). The Asset Library holds biomes (which models and grass grow on a layer of the \
ground), models (USD files), materials and textures. They are files of the content folder, \
and are written as soon as they are changed.";

/// The tools that change nothing of the map or of the content.
const READ_ONLY: [&str; 11] = [
    "get_status",
    "screenshot",
    "set_camera",
    "get_terrain",
    "get_atmosphere",
    "get_ground",
    "get_biome",
    "list_assets",
    "get_asset",
    "get_effect",
    "profiler",
];

pub fn is_read_only(tool: &str) -> bool {
    READ_ONLY.contains(&tool)
}

fn tool(name: &str, description: &str, properties: Value, required: &[&str]) -> Value {
    json!({
        "name": name,
        "description": description,
        "inputSchema": {
            "type": "object",
            "properties": properties,
            "required": required,
        },
        "annotations": { "readOnlyHint": is_read_only(name) },
    })
}

fn text(description: &str) -> Value {
    json!({ "type": "string", "description": description })
}

fn number(description: &str) -> Value {
    json!({ "type": "number", "description": description })
}

fn flag(description: &str) -> Value {
    json!({ "type": "boolean", "description": description })
}

fn choice(values: &[&str], description: &str) -> Value {
    json!({ "type": "string", "enum": values, "description": description })
}

fn object(description: &str) -> Value {
    json!({ "type": "object", "description": description })
}

fn list(items: Value, description: &str) -> Value {
    json!({ "type": "array", "items": items, "description": description })
}

fn points(description: &str) -> Value {
    let point = json!({ "type": "array", "items": { "type": "number" } });
    list(point, description)
}

fn color(description: &str) -> Value {
    list(json!({ "type": "number" }), description)
}

const KINDS: [&str; 6] = ["tree", "biome", "model", "material", "texture", "effect"];

fn kind() -> Value {
    choice(&KINDS, "The kind of asset.")
}

fn name() -> Value {
    text("The name of the asset, as list_assets gives it.")
}

fn folder() -> Value {
    text("A folder of the Asset Library, such as \"Rocks/Large\"; \"\" is the top.")
}

fn discard() -> Value {
    flag("Set it to lose edits that the user has not saved, after asking the user.")
}

/// The values of a tree, a material or a texture, as `create_asset` and `update_asset`
/// take them.
fn asset_values() -> Vec<(&'static str, Value)> {
    vec![
        (
            "preset",
            choice(
                &[
                    "Pine",
                    "Spruce",
                    "Fir",
                    "Larch",
                    "Birch",
                    "Maple",
                    "Juniper",
                    "Willow",
                    "Dogwood",
                    "Blueberry",
                    "Rose",
                    "Sumac",
                ],
                "Tree: start from this tree or shrub, before params.",
            ),
        ),
        (
            "params",
            object(
                "Tree: any of its parameters by name (seed, height_m, whorls, droop, ...). \
                 get_asset lists them with their ranges.",
            ),
        ),
        (
            "trunk_material",
            text("Tree: name of the material on the bark of the trunk; \"\" for its own bark."),
        ),
        (
            "branch_material",
            text("Tree: name of the material on the bark of the branches; \"\" for its own bark."),
        ),
        (
            "color",
            color("Material: linear colour, [r, g, b] from 0 to 1."),
        ),
        ("metallic", number("Material: 0 to 1.")),
        ("roughness", number("Material: 0 to 1.")),
        (
            "specular",
            number("Material: highlights of the Sun and lights, 0 (none) to 1."),
        ),
        ("normal_strength", number("Material: 0 to 4.")),
        (
            "tiling",
            color("Material: repeats of the pictures, [u, v]."),
        ),
        (
            "cutoff",
            number("Material: alpha under which texels are cut out, 0 to 1."),
        ),
        ("double_sided", flag("Material: drawn from both sides.")),
        ("transparent", flag("Material: seen through, as glass.")),
        (
            "opacity",
            number(
                "Material: how much a transparent one covers, 0 to 1, times the alpha of its \
                 base color.",
            ),
        ),
        (
            "green_down",
            flag("Material: the normal map has its green going down (DirectX)."),
        ),
        (
            "maps",
            object(
                "Material: textures of its slots base_color, normal, roughness and metallic: \
                 each {\"texture\": name, \"channel\": \"r\"|\"g\"|\"b\"|\"a\"}, or null to \
                 take it away.",
            ),
        ),
        (
            "type",
            choice(
                &["color", "normal", "grayscale", "packed"],
                "Texture: what the picture holds.",
            ),
        ),
        (
            "compression",
            choice(
                &["auto", "none", "bc1", "bc3", "bc4", "bc5", "bc7"],
                "Texture: GPU compression. get_asset lists those that suit its type.",
            ),
        ),
        ("mipmaps", flag("Texture: whether smaller levels are made.")),
        (
            "cutout_coverage",
            number(
                "Texture: alpha at which a colour is cut out, which its mipmaps keep; 0 for none.",
            ),
        ),
        (
            "levels_end_m",
            color(
                "Model: distances in metres at which its levels of detail end, the finest \
                 first, at most 7. Those left out stay.",
            ),
        ),
        (
            "hide_m",
            number("Model: distance past which it is not drawn; 0 for never."),
        ),
        (
            "cast_shadows",
            flag("Model: whether it casts shadows at all; false wins over the entities."),
        ),
        (
            "shadow_lod_bias",
            number(
                "Model: levels of detail, 0 to 7, that its shadows are drawn coarser than \
                 what is seen, up to its last level.",
            ),
        ),
        (
            "billboard_lod",
            number(
                "Model: level of detail, 1 to 7, that is a billboard turned to the camera with \
                 views of the finest level; 0 for none.",
            ),
        ),
        (
            "collision",
            choice(
                &["auto", "none", "manual"],
                "Model: what vehicles run into of its copies in the forest: what is found in \
                 the mesh, nothing, or `collision_shapes`.",
            ),
        ),
        (
            "collision_foliage",
            flag("Model: whether aircraft meet the foliage found in the mesh, in manual mode."),
        ),
        (
            "collision_shapes",
            list(
                json!({ "type": "object" }),
                "Model: its shapes in manual mode, in metres in its own space. \
                 {\"shape\": \"capsule\", \"at\": [x, z], \"bottom_m\", \"top_m\", \"radius_m\"}, \
                 {\"shape\": \"box\", \"center\": [x, y, z], \"size\": [x, y, z], \"turn_deg\"} \
                 (solid down to the ground), or {\"shape\": \"relief\", \"margin_m\"}, the top of \
                 the mesh.",
            ),
        ),
        (
            "materials",
            object(
                "Model: library material of its materials, {\"name in the model\": \
                 \"library material name\" or null}.",
            ),
        ),
    ]
}

fn properties(entries: Vec<(&str, Value)>) -> Value {
    Value::Object(
        entries
            .into_iter()
            .map(|(key, value)| (key.to_owned(), value))
            .collect(),
    )
}

/// The list that `tools/list` returns.
pub fn list_all() -> Value {
    let with_values = |mut entries: Vec<(&'static str, Value)>| {
        entries.extend(asset_values());
        properties(entries)
    };
    let layer_keys = "\"type\" (what the ground is for the game: dirt, the type of a new layer, \
                      grass, rocks, snow, ice, asphalt or water), \"look\" (checker, the look of a new layer: 1 m squares under the tint, the grey ones lighter and darker by turns every 10 m; or color), \
                      \"material\" (library material name, or null), \"repeat_m\" (metres of one \
                      repeat, 0.25 to 64), \"tint\" ([r, g, b] linear), \"biome\" (name of a biome of \
                      the map or of the library, whose grass, plants and models grow on the \
                      layer, or null), \"automatic\" (whether its rules place it, or only \
                      the brush), \"amount\" (0 to 1), \"altitude\" (metres above the water), \
                      \"slope\" (degrees), each {\"from\", \"to\", \"fade\"} or null to bound nothing, \
                      \"position\" (place in the stack, 0 at the bottom), \"tiling\" (how \
                      the repeats of the material are hidden: {\"method\": shifted or hex, \
                      \"patch\" 0.25 to 8 repeats, \"rotation\" 0 to 180 degrees, \"offset\" \
                      and \"sharpness\" 0 to 1}, all but method for hex), \"near_detail\" and \
                      \"far_detail\" (a material laid over the layer at a small or a large \
                      scale: {\"enabled\", \"material\" (name or null), \"repeat_m\" (near \
                      0.05 to 4, far 4 to 512), \"rotation\" 0 to 360, \"relief\" 0 to 4, \
                      \"color\" and \"roughness\" 0 to 1 (how much they vary as the material \
                      does), \"distance\" {\"from\", \"to\", \"fade\"} metres from the camera, \
                      from 1 or to 20000 for no bound, \"hex\" (cut into hex tiles where the tiling is \
                      hex)}); null gives tiling or a detail back \
                      as a new layer has it";
    let model_of_biome = "Each entry: \"model\" (library asset name), \"density\" (0 to 1, \
                          0.25 when added: 1 is one about every 8 m, and those of a biome add \
                          up), \"scale_min\"/\"scale_max\".";
    json!([
        tool(
            "get_status",
            "What is open in the editor: the map, its biomes, the camera, unsaved changes and \
             how many assets the library has.",
            json!({}),
            &[],
        ),
        tool(
            "profiler",
            "What the frames of the editor spend on the GPU, the CPU and the memory. Start \
             recording, wait a few seconds while the view draws, then ask for the summary. \
             A minimised editor draws no frames.",
            json!({
                "action": choice(
                    &["start", "stop", "summary", "memory", "save"],
                    "summary: the times of the last frames, up to 600, by zone. memory: what \
                     is held now. save: write those frames to a capture file.",
                ),
                "path": text("save: absolute path of the new file, such as C:/temp/capture.json."),
            }),
            &["action"],
        ),
        tool(
            "get_effect",
            "The particle effects of the content folder, or with `name` the text of one.",
            json!({ "name": text("Name of the effect.") }),
            &[],
        ),
        tool(
            "set_effect",
            "Writes a particle effect, a .vfx.toml file: a new one, or over the one of that \
             name, and every entity that plays it shows it at once. Give its `toml` or the \
             `template` to start from; without either, a new one is the campfire. The text has \
             `version = 1` and 1 to 8 [[emitters]] tables; get_effect of an effect shows its \
             keys, and docs/VFX.md explains them.",
            json!({
                "name": text("Name of the effect, which is that of its file."),
                "toml": text("The whole text of the effect; `id` may be left out."),
                "template": choice(
                    &TEMPLATES.map(|template| template.name),
                    &format!(
                        "A ready-made effect, in place of `toml`. {}",
                        TEMPLATES
                            .map(|template| format!("{}: {}", template.name, template.help))
                            .join(" "),
                    ),
                ),
            }),
            &["name"],
        ),
        tool(
            "place_effect",
            "Puts a particle effect in the scene: a new entity at `position` that plays it, \
             or the component of the entity called `entity`.",
            json!({
                "effect": text("Name of the effect."),
                "position": list(
                    number("Metres."),
                    "[x, z] on the ground, or [x, y, z]. For a new entity.",
                ),
                "entity": text("Name of the entity: an existing one, or that of the new one."),
                "seed": number("Draws the particles otherwise."),
                "intensity": number("Factor on the brightness, if the effect exposes it."),
                "color": list(
                    number("0 to 1."),
                    "Linear [r, g, b] that multiplies the colours, if the effect exposes it.",
                ),
                "size": number("Factor on the size, if the effect exposes it."),
                "rate": number("Factor on the particles born, if the effect exposes it."),
            }),
            &[],
        ),
        tool(
            "screenshot",
            "A picture of the 3D view, without the panels, once the scene has settled; or of \
             the preview of the asset that the Asset Library shows, or of the tree that the Tree \
             Editor shows (see show_asset).",
            json!({
                "view": choice(&["scene", "asset", "tree"], "Default: scene."),
                "max_width": number("Pixels; 1280 by default."),
            }),
            &[],
        ),
        tool(
            "set_camera",
            "Moves the camera of the view. Give position and target, or frame_map.",
            json!({
                "position": color("[x, z] or [x, y, z]."),
                "target": color("What it looks at: [x, z] on the ground, or [x, y, z]."),
                "height_m": number("Height above the ground for a position [x, z]; 100 by default."),
                "frame_map": flag("Look over the whole map."),
            }),
            &[],
        ),
        tool(
            "undo",
            "Undoes the last edits of the map, or redoes them.",
            json!({
                "steps": number("1 by default."),
                "redo": flag("Redo instead."),
            }),
            &[],
        ),
        tool(
            "new_map",
            "Replaces the map with a flat one, without forest.",
            json!({
                "side_m": number("1000 to 16000; 1000 by default."),
                "spacing_m": number("Distance between height samples, 0.5 to 16; 1 by default."),
                "discard_unsaved": discard(),
            }),
            &[],
        ),
        tool(
            "open_map",
            "Opens a .map.toml or .rgterrain file.",
            json!({
                "path": text("Absolute path."),
                "discard_unsaved": discard(),
            }),
            &["path"],
        ),
        tool(
            "save_map",
            "Saves the map, with its atmosphere, ground and biomes, rivers, roads and entities.",
            json!({
                "path": text("Absolute path of a .map.toml; omit to save over the open file."),
                "overwrite": flag("Set it to replace another file that is there."),
            }),
            &[],
        ),
        tool(
            "get_atmosphere",
            "The Sun, haze, lens, clouds and god rays of the map, with the range of each value, \
             and the cloud presets.",
            json!({}),
            &[],
        ),
        tool(
            "set_atmosphere",
            "Changes the sky of the map.",
            json!({
                "cloud_preset": text("A sky to start from, such as \"Cumulonimbus\"."),
                "values": object(
                    "Values by the names of get_atmosphere, such as {\"sun_elevation\": 8, \
                     \"haze\": 1.5}.",
                ),
            }),
            &[],
        ),
        tool(
            "generate_terrain",
            "Generates a new relief with erosion and rivers, which takes seconds to minutes. It \
             keeps the ground and its biomes, the atmosphere and the roads, and the paint if the \
             size is the same. What is omitted is as in the Terrain panel.",
            json!({
                "preset": choice(&["high_mountains", "hills", "plateau"], "Also sets the relief."),
                "seed": number("Another landscape of the same preset."),
                "side_m": number("1000 to 16000."),
                "spacing_m": number("0.5 to 16."),
                "relief_m": number("Height from lowest to highest before erosion, 50 to 2000."),
                "water_level": number("Metres, 0 to 500."),
                "erosion": object(
                    "carving (0-3), deposition (0-2), rain (0-2), talus_deg (25-60), \
                     talus_passes (0-100), cliffs (0-1), rock_variation (0-1), lake_depth_m \
                     (0.5-20).",
                ),
                "rivers": object("size (0-3, 0 for none), source_km2 (0.02-2; smaller is denser)."),
                "vista": object(
                    "What lies beyond the map: type (mountains, hills, flat or water), seed, \
                     height, scale, roughness, blend, foot_m, depth_m, shore_m.",
                ),
            }),
            &[],
        ),
        tool(
            "get_terrain",
            "The relief: its statistics, heights and slopes at points, and a map of it seen \
             from above, north up, with water and placed trees.",
            json!({
                "points": points("[x, z] to read the height and the slope at."),
                "map": flag("Whether to include the picture; true by default."),
            }),
            &[],
        ),
        tool(
            "set_terrain",
            "Changes the water level and what lies beyond the edge of \
             the map.",
            json!({
                "water_level": number("Metres."),
                "vista": object("As in generate_terrain."),
            }),
            &[],
        ),
        tool(
            "sculpt_terrain",
            "Applies a brush once at each point. For a ridge or a valley, space the points \
             about half a radius apart.",
            json!({
                "tool": choice(&["raise", "lower", "smooth", "flatten", "noise"], "The brush."),
                "points": points("[x, z] in metres."),
                "radius_m": number("100 by default."),
                "amount_m": number(
                    "Raise, lower, noise: metres that the centre moves at each point; 10 by default.",
                ),
                "strength": number("Smooth and flatten: 0 to 1, how far it goes; 0.8 by default."),
                "falloff": number("0 is a hard edge, 1 fades from the centre; 0.5 by default."),
                "target_height_m": number("Flatten: the elevation; that of the first point by default."),
            }),
            &["tool", "points"],
        ),
        tool(
            "get_ground",
            "The stack of layers of the ground, from the bottom up: each covers those before \
             it where its rules place it or where it is painted, and the first covers all that \
             is left. Also the ranges of the rules.",
            json!({}),
            &[],
        ),
        tool(
            "set_ground",
            "Changes the layers of the ground: what each looks like, where it lies, its biome \
             and their order.",
            json!({
                "layers": list(
                    object("A change of one layer."),
                    &format!("Each entry: \"layer\" (name from get_ground), and any of \
                              \"name\", {layer_keys}."),
                ),
                "add_layers": list(
                    object("A new layer, on top and only painted unless said otherwise."),
                    &format!("Each entry: \"name\", and any of {layer_keys}. At most 16 \
                              layers."),
                ),
                "remove_layers": list(
                    text("Name of a layer."),
                    "Takes layers away, with what they painted.",
                ),
            }),
            &[],
        ),
        tool(
            "paint_ground",
            "Paints a layer of the ground over it, or erases paint.",
            json!({
                "layer": text("Name of a layer; not needed to erase."),
                "points": points("[x, z] in metres. Space them about half a radius apart."),
                "radius_m": number("10 by default."),
                "amount": number("Cover given at the centre, 0 to 1; 1 by default."),
                "falloff": number("0 is a hard edge, 1 fades from the centre; 0.3 by default."),
                "erase": flag("Erase paint instead."),
            }),
            &["points"],
        ),
        tool(
            "edit_trees",
            "Plants models by hand, or erases them; the map calls them its trees. They are \
             those of the biomes of the layers of the ground (see set_ground).",
            json!({
                "action": choice(
                    &["plant", "place", "erase"],
                    "plant sows discs at points, as the Plant brush; place puts one model at each \
                     of `trees`; erase deletes what was planted and clears the forest under \
                     discs at points.",
                ),
                "points": points("plant, erase: centres [x, z] of the discs."),
                "radius_m": number("plant, erase: 40 by default."),
                "density": number("plant: models per 100 square metres; 1.5 by default."),
                "spacing_m": number("plant: least distance between them; 4 by default."),
                "species": text("plant: a model of a biome of the map by name; the mix of the place by default."),
                "trees": list(
                    object("One planted model."),
                    "place: each {\"position\": [x, z], \"species\": name}.",
                ),
            }),
            &["action"],
        ),
        tool(
            "get_biome",
            "A biome of the map or of the library: forest density, grass, models and \
             undergrowth. Without either, all the biomes of the map.",
            json!({
                "asset": text("Library biome."),
                "map": text("Biome of the map, by name."),
            }),
            &[],
        ),
        tool(
            "set_biome",
            "Changes a biome of the map, which is the copy that its layers have, or one of \
             the library. A new map has no forest: add models here before it can grow or be \
             planted. set_ground gives a biome to a layer.",
            json!({
                "asset": text("Library biome to change."),
                "map": text("Biome of the map to change, by name."),
                "load": text("Library biome that `map` becomes, before the other changes."),
                "forest_density": number("0 to 2: a factor on the densities of all the models."),
                "undergrowth_density": number(
                    "0 to 2: a factor on the covers of all of the undergrowth.",
                ),
                "grass": object(
                    "density_percent (0-500), height_percent (10-300), color ([r, g, b]), \
                     material (name of a material of the blades, \"\" for none), atlas \
                     ([columns, rows] of variants in its pictures), plants (at most 4, replacing \
                     all: shape \"blade\", \"leaf\" or \"flower\", share_percent, cover_percent, \
                     patch_m, height_m, width_m, color, heart, material, atlas).",
                ),
                "undergrowth": list(
                    object("A low plant."),
                    "At most 8, replacing all: bushes that grow in colonies about 2 m apart, \
                     drawn near the camera only. Each entry: \"model\" (library asset name), \
                     \"cover\" (0 to 1, the share of the ground that its colonies cover, 0.25 \
                     by default), \"scale_min\"/\"scale_max\".",
                ),
                "add": list(object("A model."), model_of_biome),
                "change": list(
                    object("A change."),
                    "Each entry: \"name\" (as in the biome) and any of \"density\", \
                     \"scale_min\", \"scale_max\".",
                ),
                "remove": list(text("Name in the biome."), "Models to take out of the biome."),
                "discard_unsaved": discard(),
            }),
            &[],
        ),
        tool(
            "list_assets",
            "The assets of the library with their folders, and the folders.",
            json!({ "kind": kind(), "folder": folder() }),
            &[],
        ),
        tool(
            "get_asset",
            "All about an asset: its values with their ranges, and what uses it.",
            json!({ "kind": kind(), "name": name() }),
            &["kind", "name"],
        ),
        tool(
            "show_asset",
            "Opens an asset in the Asset Library window, or a tree in the Tree Editor window, to \
             then take a screenshot of it.",
            json!({ "kind": kind(), "name": name(), "discard_unsaved": discard() }),
            &["kind", "name"],
        ),
        tool(
            "create_asset",
            "Makes a tree, a material or a biome. Textures and models are imported instead \
             (import_texture, import_model). A biome then takes set_biome.",
            with_values(vec![
                (
                    "kind",
                    choice(&["tree", "material", "biome"], "The kind of asset.")
                ),
                (
                    "name",
                    text("Its name; a free one is made from it if it is taken.")
                ),
                ("folder", folder()),
            ]),
            &["kind", "name"],
        ),
        tool(
            "update_asset",
            "Changes a tree, a material, a texture (its type and compression) or a model (its \
             distances and materials). Biomes take set_biome.",
            with_values(vec![
                (
                    "kind",
                    choice(
                        &["tree", "material", "texture", "model"],
                        "The kind of asset."
                    )
                ),
                ("name", name()),
                ("discard_unsaved", discard()),
            ]),
            &["kind", "name"],
        ),
        tool(
            "rename_asset",
            "Gives an asset another name.",
            json!({ "kind": kind(), "name": name(), "new_name": text("The new name.") }),
            &["kind", "name", "new_name"],
        ),
        tool(
            "duplicate_asset",
            "Copies an asset, in the folder of the original.",
            json!({ "kind": kind(), "name": name(), "new_name": text("Name of the copy.") }),
            &["kind", "name"],
        ),
        tool(
            "delete_asset",
            "Deletes the files of an asset. It cannot be undone: ask the user first.",
            json!({
                "kind": kind(),
                "name": name(),
                "force": flag("Delete it even if something uses it or it has unsaved edits."),
            }),
            &["kind", "name"],
        ),
        tool(
            "move_asset",
            "Moves an asset to a folder, which is made if it is not there.",
            json!({ "kind": kind(), "name": name(), "folder": folder() }),
            &["kind", "name", "folder"],
        ),
        tool(
            "edit_folder",
            "Makes, renames, moves or removes a folder of the library. Removing one keeps its \
             assets, which go to the folder above.",
            json!({
                "action": choice(&["create", "rename", "move", "remove"], "What to do."),
                "folder": folder(),
                "new_name": text("rename: the new name."),
                "into": text("move: the folder to put it in; \"\" for the top."),
            }),
            &["action", "folder"],
        ),
        tool(
            "import_texture",
            "Adds a PNG or JPEG picture to the library as a texture. A picture that the \
             library already holds is not added twice.",
            json!({
                "path": text("Absolute path of the picture."),
                "type": choice(
                    &["color", "normal", "grayscale", "packed"],
                    "Guessed from the name and the picture if omitted.",
                ),
                "name": text("Name of the texture; that of the file by default."),
                "folder": folder(),
            }),
            &["path"],
        ),
        tool(
            "replace_texture_picture",
            "Gives a texture the picture of another file. It keeps its settings, and the \
             materials that have it show the new picture. A file of the content folder is \
             used where it is, another one is copied beside the texture.",
            json!({ "name": name(), "path": text("Absolute path of the picture.") }),
            &["name", "path"],
        ),
        tool(
            "import_model",
            "Imports a USD model (.usd, .usda, .usdc, .usdz), with its materials and textures. \
             It takes seconds to minutes.",
            json!({
                "path": text("Absolute path of the file."),
                "name": text("Name of the model; that of the file by default."),
                "folder": folder(),
            }),
            &["path"],
        ),
        tool(
            "reimport_model",
            "Reads the USD file of a model again, after it has changed.",
            json!({ "name": name() }),
            &["name"],
        ),
        tool(
            "export_tree",
            "Writes a tree of the library to a .usdz file.",
            json!({
                "name": name(),
                "path": text("Absolute path of the .usdz file."),
                "overwrite": flag("Set it to replace a file that is there."),
            }),
            &["name", "path"],
        ),
    ])
}
