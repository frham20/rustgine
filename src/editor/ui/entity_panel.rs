//! The Properties of an entity: its name and identity, its transform, and its
//! components.

use super::{
    panels::{format, label, logarithmic, section, slider, toggle, tooltip, value_column},
    scene_panel::{self, selected_entity},
    Shell, Workspace,
};
use crate::{
    ecs::{
        component::{
            Camera, Light, LightKind, Model, MAX_FOV_DEG, MAX_INTENSITY, MAX_NEAR_M, MAX_RANGE_M,
            MAX_SPOT_ANGLE_DEG, MIN_FOV_DEG, MIN_NEAR_M, MIN_RANGE_M, MIN_SPOT_ANGLE_DEG,
        },
        id::EntityId,
        transform::{Transform, MAX_POSITION_M, MAX_SCALE, MIN_SCALE},
    },
    editor::EditorState,
    terrain::floor::Floor,
};
use dear_imgui_rs::Ui;
use glam::{Vec2, Vec3};

pub fn draw(ui: &Ui, state: &mut EditorState, shell: &mut Shell) {
    let Some(id) = selected_entity(state, shell) else {
        ui.text_disabled("No entity selected.");
        return;
    };
    identity(ui, state, shell, id);
    if section(ui, "Transform", true) {
        transform(ui, state, id);
    }
    camera(ui, state, shell, id);
    light(ui, state, id);
    model(ui, state, shell, id);
    ui.spacing();
    add_component(ui, state, id);
}

/// The name, which may be typed over, the identity, and the parent.
fn identity(ui: &Ui, state: &mut EditorState, shell: &mut Shell, id: EntityId) {
    let column = value_column(ui, &["Name", "ID", "Parent"]);
    label(ui, column, "Name");
    let pending = shell.entity_ui.name_edit.take();
    let mut text = match &pending {
        Some((who, text)) if *who == id => text.clone(),
        _ => state.entities.name(id).unwrap_or_default().to_owned(),
    };
    ui.set_next_item_width(-1.0);
    ui.input_text("##entity_name", &mut text).build();
    if ui.is_item_deactivated_after_edit() {
        // The field may have been left by a click on another entity.
        let (who, text) = pending.unwrap_or((id, text));
        scene_panel::rename(state, shell, who, &text);
    } else if ui.is_item_active() {
        shell.entity_ui.name_edit = Some((id, text));
    }
    tooltip(
        ui,
        "Unique in the scene, whatever the case. The identity below does not change with it.",
    );
    if let Some(notice) = &shell.entity_ui.notice {
        ui.text_colored([1.0, 0.62, 0.3, 1.0], notice);
    }
    label(ui, column, "ID");
    ui.text(id.to_string());
    tooltip(
        ui,
        "64 bits drawn when the entity was made. A rename does not change it.",
    );
    ui.same_line();
    if ui.small_button("Copy") {
        shell.copy = Some(format!("{:016X}", id.bits()));
    }
    tooltip(ui, "Copy the 16 digits to the clipboard.");
    label(ui, column, "Parent");
    match state
        .entities
        .parent(id)
        .and_then(|parent| state.entities.name(parent))
    {
        Some(name) => ui.text(name),
        None => ui.text_disabled("None"),
    }
    tooltip(
        ui,
        "Drag the entity onto another in the Scene panel to change it.",
    );
}

/// Three values side by side with their axis in front, from `min` to `max`.
/// Returns whether one changed.
fn row3(
    ui: &Ui,
    id: &str,
    formats: [&str; 3],
    speed: f32,
    range: [(f32, f32); 3],
    values: &mut [f32; 3],
) -> bool {
    let spacing = ui.clone_style().item_spacing()[0];
    let width = (ui.content_region_avail()[0] - 2.0 * spacing) / 3.0;
    let mut changed = false;
    for axis in 0..3 {
        if axis > 0 {
            ui.same_line();
        }
        ui.set_next_item_width(width);
        changed |= ui
            .drag_float_config(format!("##{id}{axis}"))
            .speed(speed)
            .range(range[axis].0, range[axis].1)
            .display_format(format(formats[axis]))
            .build(&mut values[axis]);
    }
    changed
}

fn transform(ui: &Ui, state: &mut EditorState, id: EntityId) {
    let Some(old) = state.entities.transform(id) else {
        return;
    };
    let column = value_column(ui, &["Position", "Rotation", "Scale"]);
    let mut position = old.position.to_array();
    let mut angles = old.euler_deg();
    let mut scale = old.scale.to_array();
    let limit = (-MAX_POSITION_M, MAX_POSITION_M);
    label(ui, column, "Position");
    let moved = row3(
        ui,
        "position",
        ["X %.2f", "Y %.2f", "Z %.2f"],
        0.1,
        [limit; 3],
        &mut position,
    );
    tooltip(
        ui,
        "In metres, relative to the parent. Y is up, forward is -Z.",
    );
    label(ui, column, "Rotation");
    let turned = row3(
        ui,
        "rotation",
        ["Yaw %.1f", "Pitch %.1f", "Roll %.1f"],
        0.5,
        [(0.0, 360.0), (-90.0, 90.0), (-180.0, 180.0)],
        &mut angles,
    );
    tooltip(
        ui,
        "In degrees, as the camera turns: yaw 0 faces -Z and turns toward +X, \
         a positive pitch looks up.",
    );
    label(ui, column, "Scale");
    let scaled = row3(
        ui,
        "scale",
        ["X %.3f", "Y %.3f", "Z %.3f"],
        0.01,
        [(MIN_SCALE, MAX_SCALE); 3],
        &mut scale,
    );
    tooltip(ui, "Per axis, from 0.001.");
    if moved || turned || scaled {
        let mut new = Transform {
            position: Vec3::from(position),
            scale: Vec3::from(scale),
            ..old
        };
        if turned {
            new.set_euler_deg(angles);
        }
        state.edit_entities().set_transform(id, new);
    }
    if ui.button_with_size("Place on ground", [-1.0, 0.0]) {
        place_on_ground(state, id);
    }
    tooltip(
        ui,
        "Set the height so that the origin of the entity is on the ground, \
         which under the sea is the sea floor.",
    );
}

/// Moves the entity straight down or up to the ground, whatever its parents are.
fn place_on_ground(state: &mut EditorState, id: EntityId) {
    let (Some(world), Some(parent), Some(local)) = (
        state.entities.world_matrix(id),
        state.entities.parent_matrix(id),
        state.entities.transform(id),
    ) else {
        return;
    };
    let at = world.w_axis.truncate();
    let ground = Floor::new(&state.map).ground(Vec2::new(at.x, at.z));
    let position = parent
        .inverse()
        .transform_point3(Vec3::new(at.x, ground, at.z));
    state
        .edit_entities()
        .set_transform(id, Transform { position, ..local });
}

fn camera(ui: &Ui, state: &mut EditorState, shell: &mut Shell, id: EntityId) {
    let Some(old) = state.entities.get::<Camera>(id) else {
        return;
    };
    if !section(ui, "Camera##entity_camera", true) {
        return;
    }
    let mut camera = old;
    let column = value_column(ui, &["Field of view", "Play from here"]);
    label(ui, column, "Field of view");
    slider(
        ui,
        "##fov",
        MIN_FOV_DEG,
        MAX_FOV_DEG,
        "%.0f deg",
        &mut camera.fov_deg,
    );
    tooltip(ui, "The vertical angle of view.");
    label(ui, column, "Near plane");
    logarithmic(
        ui,
        "##near",
        MIN_NEAR_M,
        MAX_NEAR_M,
        "%.2f m",
        &mut camera.near_m,
    );
    tooltip(
        ui,
        "Nothing nearer than this is drawn. There is no far plane.",
    );
    toggle(
        ui,
        column,
        "Play from here",
        "##play_from_here",
        &mut camera.play_from_here,
    );
    tooltip(
        ui,
        "Play starts with the eyes at this camera. Only one camera has it: \
         choosing another takes it from this one.",
    );
    if camera != old {
        state.edit_entities().insert(id, camera);
    }
    let through = shell.through == Some(id);
    if ui.button_with_size(
        if through {
            "Leave the camera view"
        } else {
            "View through camera"
        },
        [-1.0, 0.0],
    ) {
        shell.through = (!through).then_some(id);
    }
    tooltip(
        ui,
        "Shows the viewport as this camera sees it, with its field of view and near \
         plane. The editor's camera stays where it is. Escape or the right button \
         leaves; the tools are off meanwhile.",
    );
    if ui.button_with_size("Remove Camera", [-1.0, 0.0]) {
        state.edit_entities().remove_component::<Camera>(id);
    }
}

fn light(ui: &Ui, state: &mut EditorState, id: EntityId) {
    let Some(old) = state.entities.get::<Light>(id) else {
        return;
    };
    if !section(ui, "Light##entity_light", true) {
        return;
    }
    let mut light = old;
    let column = value_column(ui, &["Intensity", "Spot angle"]);
    label(ui, column, "Type");
    let mut kind = light.kind as usize;
    ui.set_next_item_width(-1.0);
    if ui.combo_simple_string("##light_kind", &mut kind, &["Point", "Spot"]) {
        light.kind = if kind == 1 {
            LightKind::Spot
        } else {
            LightKind::Point
        };
    }
    tooltip(
        ui,
        "A point shines all around; a spot, in a cone along -Z. The Sun is in the Atmosphere.",
    );
    label(ui, column, "Colour");
    ui.set_next_item_width(-1.0);
    ui.color_edit3("##light_color", &mut light.color);
    label(ui, column, "Intensity");
    slider(
        ui,
        "##light_intensity",
        0.0,
        MAX_INTENSITY,
        "%.1f",
        &mut light.intensity,
    );
    tooltip(ui, "Without a unit for now.");
    label(ui, column, "Range");
    logarithmic(
        ui,
        "##light_range",
        MIN_RANGE_M,
        MAX_RANGE_M,
        "%.1f m",
        &mut light.range_m,
    );
    tooltip(ui, "Beyond this distance the light has no effect.");
    {
        let _disabled = ui.begin_disabled_with_cond(light.kind != LightKind::Spot);
        label(ui, column, "Spot angle");
        slider(
            ui,
            "##light_angle",
            MIN_SPOT_ANGLE_DEG,
            MAX_SPOT_ANGLE_DEG,
            "%.0f deg",
            &mut light.spot_angle_deg,
        );
        tooltip(ui, "The whole opening of the cone.");
    }
    if light != old {
        state.edit_entities().insert(id, light);
    }
    if ui.button_with_size("Remove Light", [-1.0, 0.0]) {
        state.edit_entities().remove_component::<Light>(id);
    }
}

fn model(ui: &Ui, state: &mut EditorState, shell: &mut Shell, id: EntityId) {
    let Some(old) = state.entities.get::<Model>(id) else {
        return;
    };
    if !section(ui, "Model##entity_model", true) {
        return;
    }
    let mut model = old;
    let column = value_column(ui, &["Cast shadows"]);
    label(ui, column, "Model");
    let known = model.model.map(|id| state.models.name(id));
    let shown = match known {
        None => "None",
        Some(Some(name)) => name,
        Some(None) => "Missing model",
    };
    ui.set_next_item_width(-1.0);
    if let Some(_combo) = ui.begin_combo("##model", shown) {
        let none = model.model.is_none();
        if ui.selectable_config("None").selected(none).build() {
            model.model = None;
        }
        for entry in state.models.entries() {
            let current = model.model == Some(entry.id);
            // The name of a model may be the one of the line above.
            let row = format!("{}##{:x}", entry.name, entry.id.bits());
            if ui.selectable_config(row).selected(current).build() {
                model.model = Some(entry.id);
            }
        }
    }
    tooltip(ui, "One of the models of the library.");
    if known == Some(None) {
        ui.text_wrapped("The library has no model with the identity that the scene keeps.");
    }
    if let Some(why) = model.model.and_then(|id| state.models.failure(id)) {
        ui.text_wrapped(format!("The model could not be loaded: {why}"));
    }
    toggle(
        ui,
        column,
        "Cast shadows",
        "##model_shadows",
        &mut model.cast_shadows,
    );
    if model != old {
        state.edit_entities().insert(id, model);
    }
    if ui.button_with_size("Open the library", [-1.0, 0.0]) {
        if let Some(id) = model.model {
            state.models.select(id);
        }
        shell.workspace = Workspace::Models;
    }
    tooltip(ui, "The Models workspace, where models are imported.");
    if ui.button_with_size("Remove Model", [-1.0, 0.0]) {
        state.edit_entities().remove_component::<Model>(id);
    }
}

/// The button that adds a component that the entity lacks.
fn add_component(ui: &Ui, state: &mut EditorState, id: EntityId) {
    let has_camera = state.entities.get::<Camera>(id).is_some();
    let has_light = state.entities.get::<Light>(id).is_some();
    let has_model = state.entities.get::<Model>(id).is_some();
    let _disabled = ui.begin_disabled_with_cond(has_camera && has_light && has_model);
    if ui.button_with_size("Add component", [-1.0, 0.0]) {
        ui.open_popup("##add_component");
    }
    if let Some(_popup) = ui.begin_popup("##add_component") {
        if !has_camera && ui.menu_item("Camera") {
            state.edit_entities().insert(id, Camera::default());
        }
        if !has_light && ui.menu_item("Light") {
            state.edit_entities().insert(id, Light::default());
        }
        if !has_model && ui.menu_item("Model") {
            state.edit_entities().insert(id, Model::default());
        }
    }
}
