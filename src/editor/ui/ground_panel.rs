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
        Ground, PaintLayer, AUTOMATIC_LAYERS, LAYERS, PAINT_LAYERS, REPEAT_RANGE, ROCK, RULES,
    },
};

/// The gamma that the colour of the picker is shown with.
const GAMMA: f32 = 2.2;
/// The height of a button of the brushes, in interface units.
const TOOL_HEIGHT: f32 = 40.0;

pub fn draw(ui: &Ui, state: &mut EditorState, shell: &mut Shell) {
    // A layer that an undo took away is no longer the one in hand.
    if state.map.ground.layer(state.ground.layer).is_none() {
        state.ground.layer = ROCK;
    }
    if section(ui, "Layers", true) {
        layers(ui, state);
    }
    let index = state.ground.layer;
    if section(ui, "Layer##ground_layer", true) {
        layer(ui, state, shell, index);
    }
    if section(ui, "Paint##ground_paint", true) {
        brushes(ui, state);
    }
}

/// The list of the layers, where one is picked, and the button that adds one.
fn layers(ui: &Ui, state: &mut EditorState) {
    let ground = &state.map.ground;
    let mut picked = None;
    for index in 0..LAYERS {
        let Some(layer) = ground.layer(index) else {
            continue;
        };
        let worn = match layer.material {
            Some(id) => state.materials.name(id).unwrap_or("Missing material"),
            None if index < AUTOMATIC_LAYERS => "Default",
            None => "Plain colour",
        };
        let help = if index < AUTOMATIC_LAYERS {
            "The ground places this layer by itself, and the brush can paint it anywhere."
        } else {
            "Only the brush places this layer."
        };
        let actions = ui.line(
            ("ground layer", index),
            Line {
                name: ground.name(index).unwrap_or_default().to_owned(),
                detail: worn.to_owned(),
                help: help.to_owned(),
                selected: state.ground.layer == index,
                ..Default::default()
            },
        );
        if actions.clicked {
            picked = Some(index);
        }
    }
    if let Some(index) = picked {
        state.ground.layer = index;
    }
    let free = ground.painted.iter().position(Option::is_none);
    let added = {
        let _full = ui.disabled(free.is_none());
        ui.wide_button("Add a paint layer")
    };
    ui.tooltip(format!(
        "A layer that only the brush places, such as sand, mud or a path. A map has at most \
         {PAINT_LAYERS}."
    ));
    if let (true, Some(slot)) = (added, free) {
        let mut ground = state.map.ground.clone();
        ground.painted[slot] = Some(PaintLayer::new(format!("Paint {}", slot + 1)));
        state.edit_ground(ground);
        state.ground.layer = AUTOMATIC_LAYERS + slot;
    }
}

/// What the layer at `index` looks like, what grows on it and where it lies.
fn layer(ui: &Ui, state: &mut EditorState, shell: &mut Shell, index: usize) {
    let mut ground = state.map.ground.clone();
    let column = value_column(ui, &["Steepest slope"]);
    let paint_slot = index.checked_sub(AUTOMATIC_LAYERS);
    if let Some(layer) = paint_slot.and_then(|slot| ground.painted[slot].as_mut()) {
        label(ui, column, "Name");
        ui.field(&format!("##layer_name{index}"), "Name", &mut layer.name);
    }
    material(ui, state, shell, &mut ground, column, index);
    let Some(layer) = ground.layer_mut(index) else {
        return;
    };
    let worn = layer.material.is_some();
    {
        let _built_in = ui.disabled(!worn);
        label(ui, column, "Repeat");
        let [least, most] = REPEAT_RANGE;
        logarithmic(
            ui,
            &format!("##layer_repeat{index}"),
            least,
            most,
            "%.2f m",
            &mut layer.repeat_m,
        );
        tooltip(
            ui,
            "The metres that one repeat of the material covers. The tiling of the material \
             multiplies it.",
        );
    }
    {
        // A paint layer without a material is its colour.
        let _built_in = ui.disabled(!worn && paint_slot.is_none());
        label(ui, column, if worn { "Tint" } else { "Color" });
        let mut shown = layer.tint.map(|value| value.powf(1.0 / GAMMA));
        if ui.color(&format!("##layer_tint{index}"), &mut shown) {
            layer.tint = shown.map(|value| value.powf(GAMMA));
        }
        tooltip(ui, "Multiplies the material.");
    }
    toggle(
        ui,
        column,
        "Grass",
        &format!("##layer_grass{index}"),
        &mut layer.grass,
    );
    tooltip(
        ui,
        "Whether the grass of the biome grows where this layer is painted. For the meadow, \
         also where the ground places it.",
    );
    toggle(
        ui,
        column,
        "Trees",
        &format!("##layer_trees{index}"),
        &mut layer.trees,
    );
    tooltip(
        ui,
        "Whether the automatic forest grows where this layer is painted. Trees placed by hand \
         stay.",
    );
    for (rule, value) in RULES.iter().zip(&mut ground.rules.0) {
        if rule.layer != index {
            continue;
        }
        label(ui, column, rule.name);
        slider(
            ui,
            &format!("##{}", rule.key),
            rule.range[0],
            rule.range[1],
            rule.format,
            value,
        );
        tooltip(ui, rule.help);
    }
    state.edit_ground(ground);
    if let Some(slot) = paint_slot {
        ui.space();
        let removed = ui.wide_button("Remove this layer");
        ui.tooltip("Takes the layer away, with all that was painted with it.");
        if removed {
            state.history.remove_paint_layer(&mut state.map, slot);
            if let Some(rect) = state.history.take_paint_change() {
                state.mark_paint(rect);
            }
            state.unsaved = true;
            state.ground.layer = ROCK;
        }
    }
}

/// The choice of the material of a layer.
fn material(
    ui: &Ui,
    state: &mut EditorState,
    shell: &mut Shell,
    ground: &mut Ground,
    column: f32,
    index: usize,
) {
    let automatic = index < AUTOMATIC_LAYERS;
    let Some(layer) = ground.layer_mut(index) else {
        return;
    };
    let entries = state.materials.entries();
    let known = layer
        .material
        .and_then(|id| entries.iter().position(|entry| entry.id == id));
    let mut names = vec![if automatic { "Default" } else { "None" }];
    names.extend(entries.iter().map(|entry| entry.name.as_str()));
    let missing = layer.material.is_some() && known.is_none();
    if missing {
        names.push("Missing material");
    }
    let mut chosen = match (layer.material, known) {
        (None, _) => 0,
        (Some(_), Some(at)) => at + 1,
        (Some(_), None) => names.len() - 1,
    };
    label(ui, column, "Material");
    let before = chosen;
    if ui.combo(&format!("##layer_material{index}"), &mut chosen, &names) && chosen != before {
        layer.material = chosen
            .checked_sub(1)
            .and_then(|at| entries.get(at))
            .map(|entry| entry.id);
    }
    tooltip(
        ui,
        "A material of the Asset Library, or the look that the program gives the layer. Its \
         metalness and its cut out are not used on the ground.",
    );
    if missing {
        ui.text_warning("The layer keeps its default look.");
    }
    if let (Some(id), false) = (layer.material, missing) {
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
