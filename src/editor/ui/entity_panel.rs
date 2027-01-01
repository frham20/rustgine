//! The Properties of an entity: its name and identity, its transform, and its
//! components.

use super::form::{Candidate, Picture, Scale, Ui};
use super::{
    effect_panel,
    panels::{label, logarithmic, section, slider, toggle, tooltip, value_column},
    scene_panel::{self, selected_entity},
    Shell,
};
use crate::{
    ecs::{
        component::{
            Camera, Effect, ForceField, Light, LightKind, Logic, Model, Value, MAX_FOV_DEG,
            MAX_INTENSITY, MAX_NEAR_M, MAX_RANGE_M, MAX_SPOT_ANGLE_DEG, MIN_FOV_DEG, MIN_NEAR_M,
            MIN_RANGE_M, MIN_SPOT_ANGLE_DEG,
        },
        id::{EffectId, EntityId},
        transform::{Transform, MAX_POSITION_M, MAX_SCALE, MIN_SCALE},
    },
    editor::{assets::Asset, effect_library::EffectLibrary, EditorState},
    grass::linear,
    logic::{self, Visitor, LOGICS},
    terrain::floor::Floor,
    vfx::{self, Exposed, FieldKind, Tuning},
};
use glam::{Vec2, Vec3};

pub fn draw(ui: &Ui, state: &mut EditorState, shell: &mut Shell) {
    let Some(id) = selected_entity(state, shell) else {
        ui.text_dim("No entity selected.");
        return;
    };
    identity(ui, state, shell, id);
    if state.entities.is_folder(id) {
        ui.text_wrapped(
            "A folder groups what it holds in the Scene panel. It has no place and no component.",
        );
        return;
    }
    if section(ui, "Transform", true) {
        transform(ui, state, id);
    }
    camera(ui, state, shell, id);
    light(ui, state, id);
    model(ui, state, shell, id);
    logic(ui, state, id);
    effect(ui, state, shell, id);
    force_field(ui, state, id);
    ui.space();
    add_component(ui, state, id);
}

/// The name, which may be typed over, the identity, and the parent.
fn identity(ui: &Ui, state: &mut EditorState, shell: &mut Shell, id: EntityId) {
    let column = value_column(ui, &["Name", "ID", "Parent"]);
    label(ui, column, "Name");
    let name = state.entities.name(id).unwrap_or_default().to_owned();
    // The field is the entity's own: it may be left by a click on another one, whose
    // name it must not change.
    let mut text = shell.entity_ui.name_edit.take().unwrap_or(name.clone());
    match ui.field(&format!("##entity_name{id}"), "", &mut text) {
        Some(true) if text != name => scene_panel::rename(state, shell, id, &text),
        Some(_) => {}
        None if text != name => shell.entity_ui.name_edit = Some(text),
        None => {}
    }
    tooltip(
        ui,
        "Unique in the scene, whatever the case. The identity below does not change with it.",
    );
    if let Some(notice) = &shell.entity_ui.notice {
        ui.text_warning(notice);
    }
    label(ui, column, "ID");
    ui.text(id.to_string());
    tooltip(
        ui,
        "64 bits drawn when the entity was made. A rename does not change it.",
    );
    ui.same_line();
    if ui.button("Copy") {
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
        None => ui.text_dim("None"),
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
    speed: f64,
    range: [(f32, f32); 3],
    values: &mut [f32; 3],
) -> bool {
    let mut changed = false;
    for axis in 0..3 {
        if axis > 0 {
            ui.same_line();
        }
        let (min, max) = range[axis];
        changed |= ui.slider(
            &format!("##{id}{axis}"),
            [min, max],
            Scale::Drag(speed),
            formats[axis],
            &mut values[axis],
        );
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
    if ui.wide_button("Place on ground") {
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
    let open = section(ui, "Camera##entity_camera", true);
    let through = shell.through == Some(id);
    ui.same_line();
    let name = if through {
        "Leave the camera view##entity_camera"
    } else {
        "View through camera##entity_camera"
    };
    if ui.toggle_picture(name, Picture::Eye, through) {
        shell.through = (!through).then_some(id);
    }
    tooltip(
        ui,
        "View through camera: shows the viewport as this camera sees it, with its field of \
         view and near plane. The editor's camera stays where it is. Escape or the camera's \
         button leaves; the tools are off meanwhile.",
    );
    if remove_button(ui, "Camera") {
        state.edit_entities().remove_component::<Camera>(id);
        return;
    }
    if !open {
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
}

/// The button at the right of the header of a component that removes it.
fn remove_button(ui: &Ui, component: &str) -> bool {
    ui.same_line();
    let pressed = ui.icon_button(&format!("Remove {component}"), Picture::Trash);
    tooltip(ui, &format!("Remove {component}"));
    pressed
}

fn light(ui: &Ui, state: &mut EditorState, id: EntityId) {
    let Some(old) = state.entities.get::<Light>(id) else {
        return;
    };
    let open = section(ui, "Light##entity_light", true);
    if remove_button(ui, "Light") {
        state.edit_entities().remove_component::<Light>(id);
        return;
    }
    if !open {
        return;
    }
    let mut light = old;
    let column = value_column(ui, &["Intensity", "Spot angle"]);
    label(ui, column, "Type");
    let mut kind = light.kind as usize;
    if ui.combo("##light_kind", &mut kind, &["Point", "Spot"]) {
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
    ui.color("##light_color", &mut light.color);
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
        let _disabled = ui.disabled(light.kind != LightKind::Spot);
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
}

fn model(ui: &Ui, state: &mut EditorState, shell: &mut Shell, id: EntityId) {
    let Some(old) = state.entities.get::<Model>(id) else {
        return;
    };
    let open = section(ui, "Model##entity_model", true);
    if remove_button(ui, "Model") {
        state.edit_entities().remove_component::<Model>(id);
        return;
    }
    if !open {
        return;
    }
    let mut model = old;
    let column = value_column(ui, &["Cast shadows"]);
    label(ui, column, "Model");
    let known = model.model.map(|id| state.models.name(id));
    let missing = known == Some(None);
    let entries = state.models.entries();
    let candidates: Vec<Candidate> = std::iter::once(Candidate::named("None"))
        .chain(
            entries
                .iter()
                .map(|entry| Candidate::pictured(&*entry.name, Picture::Model)),
        )
        .collect();
    let listed = |id| entries.iter().position(|entry| entry.id == id);
    let current = match model.model {
        None => Ok(0),
        Some(id) => listed(id).map(|at| at + 1).ok_or("Missing model"),
    };
    if let Some(picked) = ui.reference("##model", "Select a model", &candidates, current) {
        model.model = picked.checked_sub(1).map(|index| entries[index].id);
    }
    tooltip(ui, "One of the models of the library.");
    ui.same_line();
    if ui.icon_button("Open the library", Picture::Open) {
        match model.model.filter(|_| !missing) {
            Some(id) => shell.library.show_asset(state, Asset::Model(id)),
            None => shell.library.show(),
        }
    }
    tooltip(
        ui,
        "Open the library: the Asset Library, where models are imported, and dragged into \
         the scene.",
    );
    if missing {
        ui.text_wrapped("The library has no model with the identity that the scene keeps.");
    }
    if let Some(why) = model.model.and_then(|id| state.models.failure(id)) {
        ui.text_wrapped(format!("The model could not be loaded: {why}"));
    }
    let casts = model.model.is_none_or(|id| state.models.casts_shadows(id));
    {
        let _never = ui.disabled(!casts);
        toggle(
            ui,
            column,
            "Cast shadows",
            "##model_shadows",
            &mut model.cast_shadows,
        );
    }
    if !casts {
        ui.text_dim("The model itself casts none.");
    }
    if model != old {
        state.edit_entities().insert(id, model);
    }
}

fn logic(ui: &Ui, state: &mut EditorState, id: EntityId) {
    let Some(old) = state.entities.get::<Logic>(id) else {
        return;
    };
    let open = section(ui, "Logic##entity_logic", true);
    ui.same_line();
    let reset = {
        let _none = ui.disabled(old.params.is_empty());
        ui.icon_button("Reset parameters", Picture::Reset)
    };
    tooltip(ui, "Reset parameters: give back those of the code.");
    if remove_button(ui, "Logic") {
        state.edit_entities().remove_component::<Logic>(id);
        return;
    }
    if reset {
        state.edit_entities().insert(
            id,
            Logic {
                name: old.name.clone(),
                params: Vec::new(),
            },
        );
        return;
    }
    if !open {
        return;
    }
    let mut logic = old.clone();
    let known = logic::find(&logic.name);
    let defaults = known.map(logic::Registration::defaults).unwrap_or_default();
    let mut labels = vec!["Logic"];
    labels.extend(defaults.iter().map(|&(name, _)| name));
    let column = value_column(ui, &labels);
    label(ui, column, "Logic");
    let missing = known.is_none() && !logic.name.is_empty();
    let mut names = vec!["None"];
    names.extend(LOGICS.iter().map(|registration| registration.name));
    let listed = LOGICS
        .iter()
        .position(|registration| registration.name == logic.name);
    let mut choice = listed.map_or(0, |index| index + 1);
    if missing {
        choice = names.len();
        names.push("Missing logic");
    }
    if ui.combo("##logic", &mut choice, &names) && choice <= LOGICS.len() {
        // The parameters of another logic mean nothing to this one.
        logic = Logic {
            name: choice
                .checked_sub(1)
                .map_or_else(String::new, |index| LOGICS[index].name.to_owned()),
            params: Vec::new(),
        };
    }
    tooltip(ui, "Code of the game that runs the entity while Play does.");
    if missing {
        ui.text_wrapped(format!(
            "The program has no logic called {}. The scene keeps it and its parameters.",
            old.name
        ));
    }
    if let Some(registration) = logic::find(&logic.name) {
        ui.text_wrapped(registration.help);
        // Of the logic that was there when the panel was named.
        if logic.name == old.name {
            registration.create(&old).params(&mut Controls {
                ui,
                column,
                effects: &state.effects,
                defaults: &defaults,
                logic: &mut logic,
            });
        }
    }
    if logic != old {
        state.edit_entities().insert(id, logic);
    }
}

/// Draws a control for each parameter of a logic, and keeps in the component the values
/// that are not those of the code.
struct Controls<'a> {
    ui: &'a Ui,
    column: f32,
    effects: &'a EffectLibrary,
    defaults: &'a [(&'static str, Value)],
    logic: &'a mut Logic,
}

impl Controls<'_> {
    fn keep(&mut self, name: &str, value: Value) {
        let default = self.defaults.iter().any(|&(n, v)| n == name && v == value);
        self.logic.set(name, (!default).then_some(value));
    }
}

impl Visitor for Controls<'_> {
    fn flag(&mut self, name: &'static str, help: &'static str, value: &mut bool) {
        label(self.ui, self.column, name);
        if self.ui.checkbox(&format!("##logic {name}"), value) {
            self.keep(name, Value::Flag(*value));
        }
        tooltip(self.ui, help);
    }

    fn number(
        &mut self,
        name: &'static str,
        help: &'static str,
        range: [f32; 2],
        format: &'static str,
        value: &mut f32,
    ) {
        label(self.ui, self.column, name);
        let id = format!("##logic {name}");
        if self.ui.slider(&id, range, Scale::Linear, format, value) {
            self.keep(name, Value::Number(*value));
        }
        tooltip(self.ui, help);
    }

    fn vector(
        &mut self,
        name: &'static str,
        help: &'static str,
        [min, max]: [f32; 2],
        formats: [&'static str; 3],
        value: &mut [f32; 3],
    ) {
        label(self.ui, self.column, name);
        let id = format!("logic {name}");
        let speed = f64::from(max - min) / 1000.0;
        if row3(self.ui, &id, formats, speed, [(min, max); 3], value) {
            self.keep(name, Value::Vector(*value));
        }
        tooltip(self.ui, help);
    }

    fn effect(&mut self, name: &'static str, help: &'static str, value: &mut Option<EffectId>) {
        label(self.ui, self.column, name);
        let id = format!("##logic {name}");
        if effect_reference(self.ui, &id, self.effects, value) {
            self.keep(name, Value::Effect(*value));
        }
        tooltip(self.ui, help);
    }
}

/// Chooses one of the effects of the library, or none. Returns whether another was.
pub(super) fn effect_reference(
    ui: &Ui,
    id: &str,
    library: &EffectLibrary,
    value: &mut Option<EffectId>,
) -> bool {
    let entries = library.entries();
    let candidates: Vec<Candidate> = std::iter::once(Candidate::named("None"))
        .chain(entries.iter().map(|entry| Candidate::named(&*entry.name)))
        .collect();
    let current = match *value {
        None => Ok(0),
        Some(effect) => entries
            .iter()
            .position(|entry| entry.id == effect)
            .map(|at| at + 1)
            .ok_or("Missing effect"),
    };
    let picked = ui.reference(id, "Select an effect", &candidates, current);
    if let Some(picked) = picked {
        *value = picked.checked_sub(1).map(|index| entries[index].id);
    }
    picked.is_some()
}

/// The factors of an entity on the settings that its effect exposes.
fn exposed_settings(ui: &Ui, column: f32, exposed: Exposed, tuning: &mut Tuning) {
    let factors = [
        (
            exposed.intensity,
            "Brightness",
            "##effect_intensity",
            [0.0, 10.0],
            &mut tuning.intensity,
        ),
        (
            exposed.size,
            "Size",
            "##effect_size",
            [0.05, 10.0],
            &mut tuning.size,
        ),
        (
            exposed.rate,
            "Rate",
            "##effect_rate",
            [0.0, 10.0],
            &mut tuning.rate,
        ),
    ];
    for (shown, name, id, range, value) in factors {
        if shown {
            label(ui, column, name);
            ui.slider(id, range, Scale::Drag(0.01), "x %.2f", value);
            tooltip(ui, "A factor on what the effect has.");
        }
    }
    if exposed.color {
        label(ui, column, "Colour");
        let mut shown = tuning.color.map(effect_panel::screen);
        if ui.color("##effect_color", &mut shown) {
            tuning.color = shown.map(linear);
        }
        tooltip(ui, "Multiplies the colours of the effect.");
    }
}

fn effect(ui: &Ui, state: &mut EditorState, shell: &mut Shell, id: EntityId) {
    let Some(old) = state.entities.get::<Effect>(id) else {
        return;
    };
    let open = section(ui, "Effect##entity_effect", true);
    if remove_button(ui, "Effect") {
        state.edit_entities().remove_component::<Effect>(id);
        return;
    }
    if !open {
        return;
    }
    let mut effect = old;
    let column = value_column(ui, &["Play on start", "Effect", "Brightness"]);
    label(ui, column, "Effect");
    let missing = effect
        .effect
        .is_some_and(|id| state.effects.get(id).is_none());
    effect_reference(ui, "##effect", &state.effects, &mut effect.effect);
    tooltip(ui, "One of the particle effects of the content folder.");
    if missing {
        ui.text_wrapped("The library has no effect with the identity that the scene keeps.");
    }
    if let Some(entry) = effect.effect.and_then(|id| state.effects.get(id)) {
        let emitters = &entry.effect.emitters;
        let particles: u32 = emitters.iter().map(|emitter| emitter.max_particles).sum();
        let count = emitters.len();
        let word = if count == 1 { "emitter" } else { "emitters" };
        ui.text_dim(format!("{count} {word}, up to {particles} particles"));
        tooltip(
            ui,
            &format!(
                "To change it, edit {}: the view follows the file.",
                entry.path.display()
            ),
        );
    }
    for problem in state.effects.ignored() {
        ui.text_warning(problem);
    }
    if effect.effect.is_none() {
        if ui.wide_button("New campfire effect") {
            match state.effects.write_new("Campfire", vfx::Effect::campfire()) {
                Ok((made, _)) => effect.effect = Some(made),
                Err(error) => shell.entity_ui.notice = Some(error),
            }
        }
        tooltip(
            ui,
            "Writes a fire of flames, sparks and smoke in the content folder, and plays it here.",
        );
    }
    toggle(
        ui,
        column,
        "Play on start",
        "##effect_play_on_start",
        &mut effect.play_on_start,
    );
    tooltip(
        ui,
        "It plays as soon as Play does. The editor shows it either way.",
    );
    label(ui, column, "Seed");
    let mut seed = effect.seed as f32;
    if ui.slider(
        "##effect_seed",
        [0.0, 999.0],
        Scale::Linear,
        "%.0f",
        &mut seed,
    ) {
        effect.seed = seed.round() as u32;
    }
    tooltip(
        ui,
        "Another number draws the particles of the same effect otherwise.",
    );
    let chosen = effect.effect.and_then(|id| state.effects.get(id));
    let exposed = chosen.map(|entry| entry.effect.exposed).unwrap_or_default();
    exposed_settings(ui, column, exposed, &mut effect.tuning);
    if ui.button("Restart##effect") {
        shell.effects.restart(id);
    }
    tooltip(ui, "Start the effect over. Not kept in the map.");
    ui.same_line();
    let paused = shell.effects.paused(id);
    if ui.button(if paused {
        "Resume##effect"
    } else {
        "Pause##effect"
    }) {
        shell.effects.set_paused(id, !paused);
    }
    tooltip(
        ui,
        "Freeze the particles where they are. Not kept in the map.",
    );
    if effect != old {
        state.edit_entities().insert(id, effect);
    }
}

fn force_field(ui: &Ui, state: &mut EditorState, id: EntityId) {
    let Some(old) = state.entities.get::<ForceField>(id) else {
        return;
    };
    let open = section(ui, "Force field##entity_field", true);
    if remove_button(ui, "Force field") {
        state.edit_entities().remove_component::<ForceField>(id);
        return;
    }
    if !open {
        return;
    }
    let mut field = old;
    let column = value_column(ui, &["Strength"]);
    label(ui, column, "Kind");
    let mut kind = FieldKind::ALL
        .iter()
        .position(|&kind| kind == field.kind)
        .unwrap_or_default();
    let names = FieldKind::ALL.map(FieldKind::name);
    if ui.combo("##field_kind", &mut kind, &names) {
        field.kind = FieldKind::ALL[kind.min(names.len() - 1)];
    }
    tooltip(ui, field.kind.help());
    label(ui, column, "Radius");
    logarithmic(
        ui,
        "##field_radius",
        0.5,
        200.0,
        "%.1f m",
        &mut field.radius_m,
    );
    tooltip(ui, "It fades from the entity to nothing at this distance.");
    let format = match field.kind {
        FieldKind::Pull => "%.1f m/s2",
        FieldKind::Wind | FieldKind::Vortex => "%.1f m/s",
    };
    label(ui, column, "Strength");
    slider(
        ui,
        "##field_strength",
        -50.0,
        50.0,
        format,
        &mut field.strength,
    );
    tooltip(ui, "Below 0 it goes the other way.");
    ui.text_wrapped("It moves the particles of effects, not the trees or the vehicles.");
    if field != old {
        state.edit_entities().insert(id, field);
    }
}

/// The button that adds a component that the entity lacks.
fn add_component(ui: &Ui, state: &mut EditorState, id: EntityId) {
    let has_camera = state.entities.get::<Camera>(id).is_some();
    let has_light = state.entities.get::<Light>(id).is_some();
    let has_model = state.entities.get::<Model>(id).is_some();
    let has_logic = state.entities.get::<Logic>(id).is_some();
    let has_effect = state.entities.get::<Effect>(id).is_some();
    let has_field = state.entities.get::<ForceField>(id).is_some();
    let _disabled =
        ui.disabled(has_camera && has_light && has_model && has_logic && has_effect && has_field);
    let mut kinds = Vec::new();
    if !has_camera {
        kinds.push(("Camera", ""));
    }
    if !has_light {
        kinds.push(("Light", ""));
    }
    if !has_model {
        kinds.push(("Model", ""));
    }
    if !has_logic {
        kinds.push(("Logic", ""));
    }
    if !has_effect {
        kinds.push(("Effect", ""));
    }
    if !has_field {
        kinds.push(("Force field", ""));
    }
    let choices: Vec<_> = kinds.iter().map(|&(name, help)| (name, help, "")).collect();
    let picked = ui.menu_button("Add component", &choices);
    match picked.map(|index| kinds[index].0) {
        Some("Camera") => drop(state.edit_entities().insert(id, Camera::default())),
        Some("Light") => drop(state.edit_entities().insert(id, Light::default())),
        Some("Model") => drop(state.edit_entities().insert(id, Model::default())),
        Some("Logic") => drop(state.edit_entities().insert(id, Logic::default())),
        Some("Effect") => drop(state.edit_entities().insert(id, Effect::default())),
        Some(_) => drop(state.edit_entities().insert(id, ForceField::default())),
        None => {}
    }
}
