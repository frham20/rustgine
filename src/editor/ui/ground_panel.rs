//! The properties of the ground: its layers, what each looks like and where it lies,
//! and the brushes that paint them.

use super::{
    biome_group,
    form::{Candidate, Line, LineButton, Picture, Scale, Thumbnail, Ui},
    icons::Icon,
    panels::{
        button_grid, label, logarithmic, planting_tools, section, slider, toggle, tooltip,
        value_column, ToolButton,
    },
    thumbnails, Shell,
};
use crate::{
    editor::{
        assets::Asset,
        tools::paint_tool::{Mode, MAX_RADIUS_M, MAX_STRENGTH, MIN_RADIUS_M, MIN_STRENGTH},
        EditorState,
    },
    terrain::ground::{
        Ground, Layer, Look, TilingMethod, DETAILS, DETAIL_DISTANCE_RANGE, DETAIL_FADE_RANGE,
        DETAIL_RELIEF_RANGE, DETAIL_ROTATION_RANGE, LAYERS, PATCH_RANGE, REPEAT_RANGE, RULES,
        TERRAIN_TYPES, TILE_ROTATION_RANGE, TILING_METHODS,
    },
};

/// The gamma that the colour of the picker is shown with.
const GAMMA: f32 = 2.2;
/// The sRGB colour of the checker, seen from afar, before the tint.
const CHECKER_SWATCH: [f32; 3] = [0.90, 0.90, 0.90];
/// The height of a button of the brushes, in interface units.
const TOOL_HEIGHT: f32 = 40.0;
/// What the buttons of the line of a layer answer.
const SHOW: usize = 0;
const UP: usize = 1;
const DOWN: usize = 2;
const DUPLICATE: usize = 3;
const RESET: usize = 4;
const REMOVE: usize = 5;

pub fn draw(ui: &Ui, state: &mut EditorState, shell: &mut Shell) {
    // A layer that an undo took away is no longer the one in hand.
    if state.map.ground.layer(state.ground.layer).is_none() {
        state.ground.layer = state.map.ground.layers.last().map_or(0, |layer| layer.slot);
    }
    if section(ui, "Layers", true) {
        layers(ui, state);
    }
    if section(ui, "Look##ground_look", true) {
        look(ui, state, shell);
    }
    if section(ui, "Tiling##ground_tiling", false) {
        tiling(ui, state);
    }
    for (which, kind) in DETAILS.iter().enumerate() {
        if section(ui, &format!("{}##ground_{}", kind.name, kind.key), false) {
            detail(ui, state, which);
        }
    }
    if section(ui, "Placement##ground_placement", true) {
        placement(ui, state);
    }
    if section(ui, "Biome##ground_biome", true) {
        biome(ui, state, shell);
    }
    if section(ui, "Paint##ground_paint", true) {
        brushes(ui, state);
    }
}

/// The stack, from the top down, where a layer is picked, and what changes the stack.
fn layers(ui: &Ui, state: &mut EditorState) {
    let ground = &state.map.ground;
    let (count, free) = (ground.layers.len(), ground.free_slot());
    let full = format!("A map has at most {LAYERS} layers.");
    let (mut picked, mut asked) = (None, None);
    for (place, layer) in ground.layers.iter().enumerate().rev() {
        let worn = match layer.look {
            Look::Checker => "Checker",
            Look::Color => "Plain colour",
            Look::Material(id) => state.materials.name(id).unwrap_or("Missing material"),
        };
        let biome = ground.biome_of(layer).map(|biome| biome.name.as_str());
        let lies = place_of(layer, place == 0);
        let help = format!(
            "{}, {worn}, {}, {lies}. {}",
            TERRAIN_TYPES[layer.terrain as usize].2,
            biome.map_or("no biome".to_owned(), |name| format!("biome {name}")),
            if place == 0 {
                "The bottom of the stack: it covers all that the layers above leave."
            } else if layer.automatic {
                "Covers the layers under it where its rules hold, and where it is painted."
            } else {
                "Only the brush places this layer."
            }
        );
        let thumbnail = match layer.look {
            Look::Checker => Thumbnail::Color(tinted(CHECKER_SWATCH, layer.tint)),
            Look::Color => Thumbnail::Color(tinted([1.0; 3], layer.tint)),
            Look::Material(id) => thumbnails::material(&state.materials, &state.textures, id),
        };
        let selected = state.ground.layer == layer.slot;
        let button = |picture, choice, enabled: bool, help: &str| LineButton {
            picture,
            help: help.to_owned(),
            active: false,
            enabled,
            choice,
        };
        let mut buttons = Vec::new();
        // The picked layer has all that can be done with it, the others can be removed.
        if selected {
            buttons.push(LineButton {
                active: state.ground.shown,
                ..button(
                    Picture::Eye,
                    SHOW,
                    true,
                    "Show where it is: light up the layer on the terrain and grey the rest, \
                     without the grass.",
                )
            });
            let help = "Up: higher in the stack, this layer covers more of the others.";
            buttons.push(button(Picture::Up, UP, place + 1 < count, help));
            let help = "Down: lower in the stack, the other layers cover more of this one.";
            buttons.push(button(Picture::Down, DOWN, place > 0, help));
            let help = if free.is_some() {
                "Duplicate: the same layer again, above this one. The paint stays with this one."
            } else {
                &full
            };
            buttons.push(button(Picture::Duplicate, DUPLICATE, free.is_some(), help));
            let help = "Reset: give back the look and the placement that a new map gives the \
                        layer of this name, or else those of a new layer. Its name, biome and \
                        paint stay.";
            buttons.push(button(Picture::Reset, RESET, true, help));
        }
        let help_remove = "Remove the layer, with all that was painted with it.";
        buttons.push(button(Picture::Trash, REMOVE, count > 1, help_remove));
        let detail = match biome {
            Some(biome) => format!("{lies} \u{b7} {biome}"),
            None => lies,
        };
        let actions = ui.line(
            ("ground layer", layer.slot),
            Line {
                name: layer.name.clone(),
                // The buttons of the picked layer leave no room for it.
                detail: if selected { String::new() } else { detail },
                help,
                thumbnail: Some(thumbnail),
                buttons,
                selected,
                ..Default::default()
            },
        );
        if actions.clicked {
            picked = Some(layer.slot);
        }
        if let Some(choice) = actions.chosen {
            asked = Some((place, choice));
        }
    }
    let mut changed = None;
    {
        let _full = ui.disabled(free.is_none());
        let added = ui.wide_button("Add layer");
        ui.tooltip(if free.is_some() {
            "A new layer on top, which only the brush places at first."
        } else {
            &full
        });
        if let (true, Some(slot)) = (added, free) {
            let mut ground = ground.clone();
            ground
                .layers
                .push(Layer::new(slot, format!("Layer {}", slot + 1)));
            state.ground.layer = slot;
            changed = Some(ground);
        }
    }
    if let Some(slot) = picked {
        state.ground.layer = slot;
    }
    match asked {
        Some((_, SHOW)) => state.ground.shown = !state.ground.shown,
        Some((place, REMOVE)) if count > 1 => {
            let slot = ground.layers[place].slot;
            state.history.remove_layer(&mut state.map, slot);
            if let Some(rect) = state.history.take_paint_change() {
                state.mark_paint(rect);
            }
            state.unsaved = true;
            return;
        }
        Some((place, choice)) => {
            let mut ground = ground.clone();
            match (choice, free) {
                (UP, _) if place + 1 < count => ground.layers.swap(place, place + 1),
                (DOWN, _) if place > 0 => ground.layers.swap(place, place - 1),
                (DUPLICATE, Some(slot)) => {
                    let mut layer = ground.layers[place].clone();
                    layer.slot = slot;
                    layer.name = format!("{} copy", layer.name);
                    ground.layers.insert(place + 1, layer);
                    state.ground.layer = slot;
                }
                (RESET, _) => ground.layers[place] = reset(&ground.layers[place]),
                _ => return,
            }
            changed = Some(ground);
        }
        None => {}
    }
    if let Some(ground) = changed {
        state.edit_ground(ground);
    }
}

/// The sRGB colour of a look, multiplied by the linear tint of its layer.
fn tinted(base: [f32; 3], tint: [f32; 3]) -> [f32; 3] {
    std::array::from_fn(|c| (base[c] * tint[c].powf(1.0 / GAMMA)).min(1.0))
}

/// Where a layer lies, in a few words: its first rule.
fn place_of(layer: &Layer, bottom: bool) -> String {
    if bottom {
        return "everywhere".to_owned();
    }
    if !layer.automatic {
        return "painted".to_owned();
    }
    let first = (layer.rules.iter().zip(&RULES)).find_map(|(band, rule)| {
        let band = (*band)?;
        Some(match rule.key {
            "altitude" => format!("{:.0}-{:.0} m", band.from, band.to),
            "slope" => format!("{:.0}-{:.0} deg", band.from, band.to),
            _ => rule.name.to_lowercase(),
        })
    });
    first.unwrap_or_else(|| "everywhere".to_owned())
}

/// The layer with the look and the placement that a new map gives the one of its name,
/// or else with those of a new layer.
fn reset(layer: &Layer) -> Layer {
    let new = Ground::default();
    let found = (new.layers.into_iter()).find(|new| new.name.eq_ignore_ascii_case(&layer.name));
    let new = found.unwrap_or_else(|| Layer::new(layer.slot, layer.name.clone()));
    Layer {
        slot: layer.slot,
        name: layer.name.clone(),
        terrain: layer.terrain,
        biome: layer.biome,
        ..new
    }
}

/// What the picked layer looks like.
fn look(ui: &Ui, state: &mut EditorState, shell: &mut Shell) {
    let mut ground = state.map.ground.clone();
    let slot = state.ground.layer;
    let Some(layer) = ground.layer_mut(slot) else {
        return;
    };
    let column = value_column(ui, &["Automatic"]);
    label(ui, column, "Name");
    ui.field(&format!("##layer_name{slot}"), "Name", &mut layer.name);
    label(ui, column, "Type");
    let names = TERRAIN_TYPES.map(|(_, _, name)| name);
    let mut chosen = layer.terrain as usize;
    ui.combo(&format!("##layer_terrain{slot}"), &mut chosen, &names);
    tooltip(
        ui,
        "What the ground is for the game, whatever it looks like: the Jeep and the \
         helicopter raise the effect of this type.",
    );
    layer.terrain = TERRAIN_TYPES[chosen].0;
    look_choice(ui, state, shell, layer, column);
    label(ui, column, "Repeat");
    {
        let _plain = ui.disabled(layer.look == Look::Color);
        let [least, most] = REPEAT_RANGE;
        logarithmic(
            ui,
            &format!("##layer_repeat{slot}"),
            least,
            most,
            "%.2f m",
            &mut layer.repeat_m,
        );
        tooltip(ui, "The metres that one repeat of the look covers.");
    }
    label(
        ui,
        column,
        if layer.look == Look::Color {
            "Color"
        } else {
            "Tint"
        },
    );
    let mut shown = layer.tint.map(|value| value.powf(1.0 / GAMMA));
    if ui.color(&format!("##layer_tint{slot}"), &mut shown) {
        layer.tint = shown.map(|value| value.powf(GAMMA));
    }
    tooltip(ui, "Multiplies the look.");
    state.edit_ground(ground);
}

/// How the picked layer hides that its material repeats.
fn tiling(ui: &Ui, state: &mut EditorState) {
    let mut ground = state.map.ground.clone();
    let slot = state.ground.layer;
    let Some(layer) = ground.layer_mut(slot) else {
        return;
    };
    let column = value_column(ui, &["Sharpness"]);
    // A plain colour has no picture of its own, but its details are tiled as it says.
    let detailed = layer.details.iter().any(|detail| detail.shown().is_some());
    let tiled = !layer.look.is_bare() || (layer.look == Look::Color && detailed);
    let _bare = ui.disabled(!tiled);
    let tiling = &mut layer.tiling;
    let names = TILING_METHODS.map(|(_, _, name)| name);
    let found = TILING_METHODS
        .iter()
        .position(|&(method, ..)| method == tiling.method);
    let mut chosen = found.unwrap_or(0);
    label(ui, column, "Method");
    ui.combo(&format!("##tiling_method{slot}"), &mut chosen, &names);
    tooltip(
        ui,
        "How the repeats of the material are hidden. Shifted copies go into each other every \
         few repeats. Hex tiles are each shifted and turned by their own amount.",
    );
    tiling.method = TILING_METHODS[chosen].0;
    {
        let _shifted = ui.disabled(tiling.method != TilingMethod::Hex);
        label(ui, column, "Tile size");
        let [least, most] = PATCH_RANGE;
        let id = format!("##tiling_patch{slot}");
        logarithmic(ui, &id, least, most, "%.2f", &mut tiling.patch);
        tooltip(
            ui,
            "The repeats of the material between the centres of two tiles.",
        );
        label(ui, column, "Rotation");
        let [least, most] = TILE_ROTATION_RANGE;
        let id = format!("##tiling_rotation{slot}");
        slider(ui, &id, least, most, "%.0f deg", &mut tiling.rotation_deg);
        tooltip(
            ui,
            "Each tile is turned by up to this either way. 0 keeps a material with a \
             direction, such as rock strata.",
        );
        label(ui, column, "Offset");
        let id = format!("##tiling_offset{slot}");
        slider(ui, &id, 0.0, 1.0, "%.2f", &mut tiling.offset);
        tooltip(
            ui,
            "The share of a repeat by which each tile is shifted at most.",
        );
        label(ui, column, "Sharpness");
        let id = format!("##tiling_sharpness{slot}");
        slider(ui, &id, 0.0, 1.0, "%.2f", &mut tiling.sharpness);
        tooltip(ui, "How sharply the tiles give way to each other.");
    }
    state.edit_ground(ground);
}

/// A detail of the picked layer: its material, scale, strengths and distances.
fn detail(ui: &Ui, state: &mut EditorState, which: usize) {
    let mut ground = state.map.ground.clone();
    let slot = state.ground.layer;
    let Some(layer) = ground.layer_mut(slot) else {
        return;
    };
    let checker = layer.look == Look::Checker;
    let cut = layer.tiling.method == TilingMethod::Hex;
    if checker {
        ui.text_wrapped("A checker has no detail: give the layer a material or a plain colour.");
    }
    let _checker = ui.disabled(checker);
    let kind = &DETAILS[which];
    let detail = &mut layer.details[which];
    let key = kind.key;
    let column = value_column(ui, &["Roughness"]);
    toggle(
        ui,
        column,
        "Enabled",
        &format!("##{key}_enabled{slot}"),
        &mut detail.enabled,
    );
    tooltip(ui, kind.help);
    let _off = ui.disabled(!detail.enabled);
    // None, then the materials of the library.
    let mut choices = vec![None];
    let mut candidates = vec![Candidate::named("None")];
    choices.extend(state.materials.entries().iter().map(|entry| Some(entry.id)));
    candidates.extend(thumbnails::materials(&state.materials, &state.textures));
    let known = choices.iter().position(|&choice| choice == detail.material);
    label(ui, column, "Material");
    let picked = ui.reference(
        &format!("##{key}_material{slot}"),
        "Select a material",
        &candidates,
        known.ok_or("Missing material"),
    );
    if let Some(picked) = picked {
        detail.material = choices[picked];
    }
    tooltip(
        ui,
        "The material of the Asset Library that is laid over the layer. Its normal map gives \
         the relief; its colour and roughness vary those of the layer around their average.",
    );
    let id = |name: &str| format!("##{key}_{name}{slot}");
    label(ui, column, "Repeat");
    let [least, most] = kind.repeat_range;
    logarithmic(
        ui,
        &id("repeat"),
        least,
        most,
        "%.2f m",
        &mut detail.repeat_m,
    );
    tooltip(ui, "The metres that one repeat of the detail covers.");
    label(ui, column, "Rotation");
    let [least, most] = DETAIL_ROTATION_RANGE;
    slider(
        ui,
        &id("rotation"),
        least,
        most,
        "%.0f deg",
        &mut detail.rotation_deg,
    );
    label(ui, column, "Relief");
    let [least, most] = DETAIL_RELIEF_RANGE;
    slider(ui, &id("relief"), least, most, "%.2f", &mut detail.relief);
    tooltip(
        ui,
        "Multiplies the relief of the normal map of the material.",
    );
    label(ui, column, "Color");
    slider(ui, &id("color"), 0.0, 1.0, "%.2f", &mut detail.color);
    tooltip(
        ui,
        "How much the colour of the layer varies as that of the material does. Its average \
         stays. Needs a colour texture with mipmaps.",
    );
    label(ui, column, "Roughness");
    slider(
        ui,
        &id("roughness"),
        0.0,
        1.0,
        "%.2f",
        &mut detail.roughness,
    );
    tooltip(
        ui,
        "How much the roughness varies as that of the material does. Needs a roughness \
         texture with mipmaps.",
    );
    {
        let _plain = ui.disabled(!cut);
        toggle(ui, column, "Hex tiles", &id("hex"), &mut detail.hex);
        tooltip(
            ui,
            "Cuts the detail into hex tiles, when the Method of the Tiling group is Hex \
             tiles. Off, it is one plain copy, whose repeats can show, and costs less.",
        );
    }
    ui.space();
    ui.separator("Distance from the camera");
    let [least, most] = DETAIL_DISTANCE_RANGE;
    let distance = &mut detail.distance;
    let mut shown = *distance;
    label(ui, column, "From");
    logarithmic(ui, &id("from"), least, most, "%.0f m", &mut shown.from);
    tooltip(
        ui,
        "Where the detail comes. At the lowest value, it starts at the camera.",
    );
    label(ui, column, "To");
    logarithmic(ui, &id("to"), least, most, "%.0f m", &mut shown.to);
    tooltip(
        ui,
        "Where the detail goes. At the highest value, it does not go.",
    );
    label(ui, column, "Fade");
    let [sharpest, softest] = DETAIL_FADE_RANGE;
    logarithmic(
        ui,
        &id("fade"),
        sharpest,
        softest,
        "%.1f m",
        &mut shown.fade,
    );
    tooltip(
        ui,
        "Half of the metres over which the detail comes and goes.",
    );
    // The bound that is moved takes the other with it.
    if shown.from > distance.from {
        shown.to = shown.to.max(shown.from);
    }
    shown.from = shown.from.min(shown.to);
    *distance = shown;
    state.edit_ground(ground);
}

/// Where the rules place the picked layer.
fn placement(ui: &Ui, state: &mut EditorState) {
    let mut ground = state.map.ground.clone();
    let slot = state.ground.layer;
    let Some(place) = ground.layers.iter().position(|layer| layer.slot == slot) else {
        return;
    };
    if place == 0 {
        ui.text_wrapped("The bottom layer covers all that the layers above leave.");
        return;
    }
    let layer = &mut ground.layers[place];
    let column = value_column(ui, &["Automatic"]);
    toggle(
        ui,
        column,
        "Automatic",
        &format!("##layer_automatic{slot}"),
        &mut layer.automatic,
    );
    tooltip(
        ui,
        "Whether the rules place the layer. Without it, only the brush does.",
    );
    let _painted_only = ui.disabled(!layer.automatic);
    label(ui, column, "Amount");
    slider(
        ui,
        &format!("##layer_amount{slot}"),
        0.0,
        1.0,
        "%.2f",
        &mut layer.amount,
    );
    tooltip(
        ui,
        "The share of the ground that the layer takes where all its rules hold.",
    );
    for (band, rule) in layer.rules.iter_mut().zip(&RULES) {
        let id = format!("##{}{slot}", rule.key);
        let mut on = band.is_some();
        toggle(ui, column, rule.name, &id, &mut on);
        tooltip(ui, rule.help);
        if on != band.is_some() {
            *band = on.then_some(rule.start);
        }
        let mut shown = band.unwrap_or(rule.start);
        {
            let _anywhere = ui.disabled(!on);
            let [least, most] = rule.range;
            label(ui, column, "  From");
            slider(
                ui,
                &format!("##{}_from{slot}", rule.key),
                least,
                most,
                rule.format,
                &mut shown.from,
            );
            label(ui, column, "  To");
            slider(
                ui,
                &format!("##{}_to{slot}", rule.key),
                least,
                most,
                rule.format,
                &mut shown.to,
            );
            label(ui, column, "  Fade");
            let [sharpest, softest] = rule.fade_range;
            logarithmic(
                ui,
                &format!("##{}_fade{slot}", rule.key),
                sharpest,
                softest,
                rule.format,
                &mut shown.fade,
            );
            tooltip(ui, "How gradually the layer comes and goes at each end.");
        }
        if let Some(band) = band {
            // The bound that is moved takes the other with it.
            if shown.from > band.from {
                shown.to = shown.to.max(shown.from);
            }
            shown.from = shown.from.min(shown.to);
            *band = shown;
        }
    }
    state.edit_ground(ground);
}

/// The biome whose grass and trees grow on the picked layer, and the tools that plant
/// trees by hand.
fn biome(ui: &Ui, state: &mut EditorState, shell: &mut Shell) {
    let ground = &state.map.ground;
    let slot = state.ground.layer;
    let Some(layer) = ground.layer(slot) else {
        return;
    };
    // None, then the biomes of the library.
    let worn = ground.biome_of(layer);
    let mut candidates = vec![Candidate::named("None")];
    let mut choices = vec![None];
    let mut chosen = worn.is_none().then_some(0);
    for name in state.biomes.library.names() {
        if worn.is_some_and(|biome| biome.name.eq_ignore_ascii_case(name)) {
            chosen = Some(candidates.len());
        }
        candidates.push(Candidate::pictured(name, Picture::Biome));
        choices.push(Some(name.clone()));
    }
    // An undo can bring back one that has left the library since.
    let gone = worn.map_or_else(String::new, |biome| {
        format!("{} (not in the library)", biome.name)
    });
    let column = value_column(ui, &["Automatic"]);
    label(ui, column, "Biome");
    let picked = ui.reference(
        &format!("##layer_biome{slot}"),
        "Select a biome",
        &candidates,
        chosen.ok_or(gone.as_str()),
    );
    tooltip(
        ui,
        "The grass, the plants and the trees that grow where the layer is. Saving a biome in \
         the Asset Library changes it on the map too.",
    );
    let kept = layer.biome;
    let mut edit = false;
    if kept.is_some() {
        ui.same_line();
        edit = ui.icon_button("Edit in the Asset Library", Picture::Edit);
        tooltip(
            ui,
            "Edit in the Asset Library: opens the biome of this name, on a test patch, or adds \
             this one to the library if it has none.",
        );
    }
    if let Some(biome) = ground.biome_of(layer) {
        biome_group::summary(ui, column, biome);
    }
    if let Some(picked) = picked.filter(|&picked| Some(picked) != chosen) {
        let given = match &choices[picked] {
            None => state.set_layer_biome(slot, None),
            Some(name) => (state.current_biome(name))
                .and_then(|biome| state.set_layer_biome(slot, Some(biome))),
        };
        if let Err(error) = given {
            state.files.report(error);
        }
    }
    if let Some(kept) = kept.filter(|_| edit) {
        match state.asset_of_biome(kept) {
            Ok(asset) => shell.library.show_asset(state, asset),
            Err(error) => state.files.report(error),
        }
    }
    ui.space();
    ui.separator("Planted by hand");
    planting_tools(ui, state);
}

/// The choice of the look of a layer.
fn look_choice(
    ui: &Ui,
    state: &mut EditorState,
    shell: &mut Shell,
    layer: &mut Layer,
    column: f32,
) {
    let entries = state.materials.entries();
    let mut looks = vec![Look::Checker, Look::Color];
    let mut candidates = vec![
        Candidate::thumbnailed(
            "Checker",
            Thumbnail::Color(tinted(CHECKER_SWATCH, layer.tint)),
        ),
        Candidate::thumbnailed(
            "Plain colour",
            Thumbnail::Color(tinted([1.0; 3], layer.tint)),
        ),
    ];
    looks.extend(entries.iter().map(|entry| Look::Material(entry.id)));
    candidates.extend(thumbnails::materials(&state.materials, &state.textures));
    let known = looks.iter().position(|&look| look == layer.look);
    label(ui, column, "Look");
    let slot = layer.slot;
    let picked = ui.reference(
        &format!("##layer_look{slot}"),
        "Select a look",
        &candidates,
        known.ok_or("Missing material"),
    );
    if let Some(picked) = picked.filter(|&picked| Some(picked) != known) {
        // The tint that colours a checker would darken pictures, which take white.
        let own = layer.default_tint();
        match (layer.look.is_bare(), looks[picked].is_bare()) {
            (true, false) if layer.tint == own => layer.tint = [1.0; 3],
            (false, true) if layer.tint == [1.0; 3] => layer.tint = own,
            _ => {}
        }
        layer.look = looks[picked];
    }
    tooltip(
        ui,
        "A checker of the tint, a plain colour or a material of the Asset Library. The metalness and the cut out of a material are not used on the ground.",
    );
    if let (Look::Material(id), Some(_)) = (layer.look, known) {
        ui.same_line();
        if ui.icon_button("Edit the material", Picture::Edit) {
            shell.library.show_asset(state, Asset::Material(id));
        }
        tooltip(
            ui,
            "Edit the material: opens it in the Asset Library; the ground follows its changes.",
        );
    }
    if known.is_none() {
        ui.text_warning("The layer shows its checker until the material is back.");
    }
}

/// The brushes that paint the picked layer, and their settings.
fn brushes(ui: &Ui, state: &mut EditorState) {
    let column = value_column(ui, &["Strength"]);
    let mode = state.ground.mode;
    let buttons = [
        ToolButton {
            name: "Paint",
            help: "Paint the picked layer over the ground.",
            active: mode == Mode::Paint,
            icon: Some(Icon::PaintGround),
        },
        ToolButton {
            name: "Erase paint",
            help: "Give the ground back what it places by itself. Shift does it with Paint.",
            active: mode == Mode::Erase,
            icon: Some(Icon::ErasePaint),
        },
    ];
    if let Some(picked) = button_grid(ui, "##paint", buttons, TOOL_HEIGHT) {
        // Clicking the tool in use puts it down.
        let picked = [Mode::Paint, Mode::Erase][picked];
        state.deselect_tool();
        if mode != picked {
            state.ground.mode = picked;
        }
    }
    ui.space();
    ui.separator("Brush");
    let _unused = ui.disabled(state.ground.mode == Mode::Off);
    let settings = &mut state.ground;
    label(ui, column, "Radius");
    logarithmic(
        ui,
        "##paint_radius",
        MIN_RADIUS_M,
        MAX_RADIUS_M,
        "%.0f m",
        &mut settings.radius_m,
    );
    label(ui, column, "Strength");
    logarithmic(
        ui,
        "##paint_strength",
        MIN_STRENGTH,
        MAX_STRENGTH,
        "%.1f /s",
        &mut settings.strength,
    );
    tooltip(
        ui,
        "How much of the ground the centre of the brush covers in a second.",
    );
    label(ui, column, "Falloff");
    ui.slider(
        "##paint_falloff",
        [0.0, 1.0],
        Scale::Linear,
        "%.2f",
        &mut settings.falloff,
    );
    ui.tooltip("0 gives a hard edge, 1 fades out from the centre.");
}
