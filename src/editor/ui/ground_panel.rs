//! The properties of the ground: its layers, what each looks like and where it lies,
//! and the brushes that paint them.

use super::{
    form::{Line, Scale, Ui},
    icons::Icon,
    panels::{
        button_grid, label, logarithmic, section, slider, toggle, tooltip, value_column, ToolButton,
    },
    Shell,
};
use crate::{
    editor::{
        assets::Asset,
        tools::paint_tool::{Mode, MAX_RADIUS_M, MAX_STRENGTH, MIN_RADIUS_M, MIN_STRENGTH},
        EditorState,
    },
    terrain::ground::{
        Ground, Layer, Look, BUILT_IN, LAYERS, PATCH_SIZE_RANGE, REPEAT_RANGE, RULES,
    },
};

/// The gamma that the colour of the picker is shown with.
const GAMMA: f32 = 2.2;
/// The height of a button of the brushes, in interface units.
const TOOL_HEIGHT: f32 = 40.0;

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
    if section(ui, "Placement##ground_placement", true) {
        placement(ui, state);
    }
    if section(ui, "Paint##ground_paint", true) {
        brushes(ui, state);
    }
}

/// The stack, from the top down, where a layer is picked, and what changes the stack.
fn layers(ui: &Ui, state: &mut EditorState) {
    let ground = &state.map.ground;
    let mut picked = None;
    for (place, layer) in ground.layers.iter().enumerate().rev() {
        let worn = match layer.look {
            Look::BuiltIn(look) => BUILT_IN[look].name,
            Look::Color => "Plain colour",
            Look::Material(id) => state.materials.name(id).unwrap_or("Missing material"),
        };
        let help = if place == 0 {
            "The bottom of the stack: it covers all that the layers above leave."
        } else if layer.automatic {
            "Covers the layers under it where its rules hold, and where it is painted."
        } else {
            "Only the brush places this layer."
        };
        let actions = ui.line(
            ("ground layer", layer.slot),
            Line {
                name: layer.name.clone(),
                detail: worn.to_owned(),
                help: help.to_owned(),
                selected: state.ground.layer == layer.slot,
                ..Default::default()
            },
        );
        if actions.clicked {
            picked = Some(layer.slot);
        }
    }
    if let Some(slot) = picked {
        state.ground.layer = slot;
    }
    let Some(place) = (ground.layers.iter()).position(|layer| layer.slot == state.ground.layer)
    else {
        return;
    };
    let (count, free) = (ground.layers.len(), ground.free_slot());
    let mut changed = None;
    let button = |name: &str, on: bool, help: &str| {
        let _off = ui.disabled(!on);
        let pressed = ui.button(name);
        ui.tooltip(help);
        pressed
    };
    let help = "Higher in the stack: this layer covers more of the others.";
    if button("Up", place + 1 < count, help) {
        let mut ground = ground.clone();
        ground.layers.swap(place, place + 1);
        changed = Some(ground);
    }
    ui.same_line();
    let help = "Lower in the stack: the other layers cover more of this one.";
    if button("Down", place > 0, help) {
        let mut ground = ground.clone();
        ground.layers.swap(place, place - 1);
        changed = Some(ground);
    }
    let full = format!("A map has at most {LAYERS} layers.");
    let add = if free.is_some() {
        "A new layer on top, which only the brush places at first."
    } else {
        &full
    };
    ui.same_line();
    if let (true, Some(slot)) = (button("Add", free.is_some(), add), free) {
        let mut ground = ground.clone();
        ground
            .layers
            .push(Layer::new(slot, format!("Layer {}", slot + 1)));
        state.ground.layer = slot;
        changed = Some(ground);
    }
    let copy = if free.is_some() {
        "The same layer again, above this one. The paint stays with this one."
    } else {
        &full
    };
    ui.same_line();
    if let (true, Some(slot)) = (button("Duplicate", free.is_some(), copy), free) {
        let mut ground = ground.clone();
        let mut layer = ground.layers[place].clone();
        layer.slot = slot;
        layer.name = format!("{} copy", layer.name);
        ground.layers.insert(place + 1, layer);
        state.ground.layer = slot;
        changed = Some(ground);
    }
    if let Some(ground) = changed {
        state.edit_ground(ground);
        return;
    }
    ui.same_line();
    let help = "Takes the layer away, with all that was painted with it.";
    if button("Remove", count > 1, help) {
        let slot = state.ground.layer;
        state.history.remove_layer(&mut state.map, slot);
        if let Some(rect) = state.history.take_paint_change() {
            state.mark_paint(rect);
        }
        state.unsaved = true;
    }
}

/// What the picked layer looks like and what grows on it.
fn look(ui: &Ui, state: &mut EditorState, shell: &mut Shell) {
    let mut ground = state.map.ground.clone();
    let slot = state.ground.layer;
    let Some(layer) = ground.layer_mut(slot) else {
        return;
    };
    let column = value_column(ui, &["Patch size"]);
    label(ui, column, "Name");
    ui.field(&format!("##layer_name{slot}"), "Name", &mut layer.name);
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
    biome_choice(ui, state, shell, &mut ground, slot, column);
    state.edit_ground(ground);
}

/// The choice of the biome whose grass and trees grow on a layer: none, one of the map,
/// or one of the Asset Library, which the map takes a copy of.
fn biome_choice(
    ui: &Ui,
    state: &mut EditorState,
    shell: &mut Shell,
    ground: &mut Ground,
    slot: u8,
    column: f32,
) {
    let Some(layer) = ground.layer(slot) else {
        return;
    };
    let of_map = ground.biomes.len();
    let mut names = vec!["None".to_owned()];
    names.extend(ground.biomes.iter().map(|biome| biome.name.clone()));
    let in_library: Vec<String> = state
        .biomes
        .library
        .names()
        .iter()
        .filter(|name| ground.biome_named(name).is_none())
        .cloned()
        .collect();
    names.extend(in_library.iter().map(|name| format!("Library: {name}")));
    let own = ground.biome_of(layer);
    let mut chosen = own.map_or(0, |at| at + 1);
    label(ui, column, "Biome");
    let combo = ui.combo(&format!("##layer_biome{slot}"), &mut chosen, &names);
    tooltip(
        ui,
        "The grass and the trees that grow where this layer lies. A biome of the Asset \
         Library is copied into the map.",
    );
    if combo && chosen != own.map_or(0, |at| at + 1) {
        if chosen <= of_map {
            let name = chosen
                .checked_sub(1)
                .map(|at| ground.biomes[at].name.clone());
            if let Some(layer) = ground.layer_mut(slot) {
                layer.biome = name;
            }
        } else if let Some(name) = in_library.get(chosen - of_map - 1) {
            let taken = state
                .current_biome(name)
                .and_then(|biome| ground.grow(slot, biome, &state.map.trees.placed));
            if let Err(error) = taken {
                state.files.report(error);
            }
        }
    }
    let grown = ground.biome_on(slot).map(|(_, biome)| {
        (
            biome.name.clone(),
            biome.trees.len(),
            biome.grass.density_percent,
        )
    });
    if let Some((name, trees, grass)) = grown {
        label(ui, column, "");
        let trees = match trees {
            0 => "no tree".to_owned(),
            1 => "1 tree".to_owned(),
            count => format!("{count} trees"),
        };
        ui.text_dim(format!("{trees}, grass {grass} %"));
        label(ui, column, "");
        if ui.button("Edit the biome") {
            match state.asset_of_map(&name) {
                Ok(asset) => shell.library.show_asset(state, asset),
                Err(error) => state.files.report(error),
            }
        }
        tooltip(
            ui,
            "Opens the biome of this name in the Asset Library, or adds this one to it if it \
             has none. \"Use on the map\" there brings the changes back.",
        );
    }
    label(ui, column, "");
    if ui.button("From a file...") {
        state.files.ask_open_biome();
    }
    tooltip(ui, "Gives this layer the biome of a .biome.toml file.");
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
    let column = value_column(ui, &["Patch size"]);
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
    label(ui, column, "Patches");
    slider(
        ui,
        &format!("##layer_patches{slot}"),
        0.0,
        1.0,
        "%.2f",
        &mut layer.patches.strength,
    );
    tooltip(ui, "0 leaves the layer whole, 1 leaves only patches of it.");
    label(ui, column, "Patch size");
    {
        let _whole = ui.disabled(layer.patches.strength == 0.0);
        let [least, most] = PATCH_SIZE_RANGE;
        logarithmic(
            ui,
            &format!("##layer_patch_size{slot}"),
            least,
            most,
            "%.0f m",
            &mut layer.patches.size_m,
        );
    }
    state.edit_ground(ground);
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
    let mut looks: Vec<Look> = (0..BUILT_IN.len()).map(Look::BuiltIn).collect();
    looks.push(Look::Color);
    let mut names: Vec<String> = BUILT_IN
        .iter()
        .map(|look| format!("Default: {}", look.name))
        .collect();
    names.push("Plain colour".to_owned());
    for entry in entries {
        looks.push(Look::Material(entry.id));
        names.push(entry.name.clone());
    }
    let known = looks.iter().position(|&look| look == layer.look);
    if known.is_none() {
        looks.push(layer.look);
        names.push("Missing material".to_owned());
    }
    let mut chosen = known.unwrap_or(looks.len() - 1);
    label(ui, column, "Look");
    let before = chosen;
    let slot = layer.slot;
    if ui.combo(&format!("##layer_look{slot}"), &mut chosen, &names) && chosen != before {
        // A layer that keeps its repeat takes that of its new look.
        if layer.repeat_m == layer.look.repeat_m() {
            layer.repeat_m = looks[chosen].repeat_m();
        }
        layer.look = looks[chosen];
    }
    tooltip(
        ui,
        "A look that the program draws, a plain colour or a material of the Asset Library. \
         The metalness and the cut out of a material are not used on the ground.",
    );
    if known.is_none() {
        ui.text_warning("The layer takes the look of the program until the material is back.");
    }
    if let (Look::Material(id), Some(_)) = (layer.look, known) {
        label(ui, column, "");
        if ui.button("Edit the material") {
            shell.library.show_asset(state, Asset::Material(id));
        }
        tooltip(
            ui,
            "Opens it in the Asset Library; the ground follows its changes.",
        );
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
