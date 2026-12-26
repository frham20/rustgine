//! The panel of a model of the library: what it is made of, the materials that it
//! refers to, and how far it is drawn.

use super::{
    file_menu::{choose_path, Dialog},
    form::{Panel, Ui},
    panels::{label, logarithmic, section, toggle, tooltip, value_column},
};
use crate::{
    ecs::id::MaterialId,
    editor::{
        assets::Asset,
        material_library::MaterialLibrary,
        model_library::{Facts, ModelLibrary},
        EditorState,
    },
    models::{
        model::{Distances, MAX_DISTANCE_M, MAX_LEVELS},
        usd,
    },
};
use windows::Win32::Foundation::HWND;

/// The least distance that can be set, in metres.
const MIN_DISTANCE_M: f32 = 1.0;

/// What the chosen model is made of, and how far it is drawn. Returns the material
/// that is asked to be opened.
pub fn draw(
    ui: &Ui,
    library: &mut ModelLibrary,
    materials: &MaterialLibrary,
) -> Option<MaterialId> {
    let mut open = None;
    ui.panel(Panel::Model, || {
        let chosen = library.selected();
        let Some(name) = chosen.and_then(|id| library.name(id)) else {
            ui.text_dim("No model is open.");
            return;
        };
        ui.text(name);
        ui.space();
        let busy = chosen.is_some_and(|id| library.is_busy(id));
        let facts = match library.facts() {
            Some(Ok(facts)) => facts,
            Some(Err(error)) => {
                ui.text_wrapped(error);
                return;
            }
            None => return,
        };
        let (changed, billboard) = sections(ui, facts, busy);
        let asked = material_rows(ui, facts, materials, busy);
        if let Some(Asked::Open(material)) = asked {
            open = Some(material);
        } else if let Some(Asked::Assign(index, material)) = asked {
            library.assign_asked = Some((index, material));
        }
        if let Some(changed) = changed {
            library.set_distances(changed);
        }
        if billboard.is_some() {
            library.billboard_asked = billboard;
        }
        // Once the slider is let go.
        library.save_asked |= library.distances_changed && ui.held.get().is_none();
        ui.space();
        let again = {
            let _busy = ui.disabled(library.importing().is_some());
            ui.wide_button("Import again")
        };
        tooltip(
            ui,
            "Reads the USD file again. The entities that show the model keep it, and its \
                 distances stay.",
        );
        if again {
            library.again_asked = true;
        }
    });
    open
}

/// What a row of a material was asked for.
enum Asked {
    Open(MaterialId),
    /// The material at this place among those of the model is to be that one.
    Assign(usize, MaterialId),
}

/// The material of the library that each material of the model refers to.
fn material_rows(ui: &Ui, facts: &Facts, library: &MaterialLibrary, busy: bool) -> Option<Asked> {
    /// A longer name is cut off, so that the choices keep their room.
    const WIDEST_COLUMN: f32 = 150.0;
    if !section(ui, "Materials##model_materials", true) {
        return None;
    }
    let names: Vec<&str> = facts.materials.iter().map(|(name, _)| &**name).collect();
    let column = value_column(ui, &names).min(WIDEST_COLUMN);
    let entries = library.entries();
    let mut asked = None;
    for (index, (name, link)) in facts.materials.iter().enumerate() {
        let found = link.and_then(|id| entries.iter().position(|entry| entry.id == id));
        // What the list says while the material is none of the library.
        let other = match (link, found) {
            (None, _) => Some("In the model"),
            (Some(_), None) => Some("Missing material"),
            (Some(_), Some(_)) => None,
        };
        let first = usize::from(other.is_some());
        let choices: Vec<&str> = other
            .into_iter()
            .chain(entries.iter().map(|entry| &*entry.name))
            .collect();
        let mut current = found.unwrap_or(0);
        label(ui, column, name);
        {
            let _busy = ui.disabled(busy);
            if ui.combo(&format!("##model_material{index}"), &mut current, &choices)
                && current >= first
            {
                asked = Some(Asked::Assign(index, entries[current - first].id));
            }
        }
        tooltip(
            ui,
            "The material of the library that this part of the model wears.",
        );
        if let Some(found) = found {
            label(ui, column, "");
            if ui.button(&format!("Edit##model_material{index}")) {
                asked = Some(Asked::Open(entries[found].id));
            }
            tooltip(ui, "Opens the material.");
        }
    }
    if facts.materials.iter().any(|(_, link)| link.is_none()) {
        ui.text_wrapped("Import again puts the materials of the model in the library.");
    }
    asked
}

/// The groups of the Model window. Returns the distances if they were changed, and
/// the level that is asked to be a billboard; both are held while `busy`, as an import
/// is about to write them.
fn sections(ui: &Ui, facts: &Facts, busy: bool) -> (Option<Distances>, Option<Option<u32>>) {
    let column = value_column(ui, &["Hide when far"]);
    let row = |name: &str, value: String| {
        label(ui, column, name);
        ui.text_wrapped(value);
    };
    let mut changed = None;
    let mut billboard = None;
    if section(ui, "Levels of detail##model_levels", true) {
        for (index, [vertices, triangles]) in facts.levels.iter().enumerate() {
            row(
                &format!("LOD {index}"),
                if facts.billboard == Some(index) {
                    "Billboard".into()
                } else {
                    format!("{triangles} triangles, {vertices} vertices")
                },
            );
        }
        let _busy = ui.disabled(busy);
        billboard = billboard_row(ui, column, facts);
    }
    if section(ui, "Distances##model_distances", true) {
        let _busy = ui.disabled(busy);
        changed = distances(ui, column, facts);
    }
    if section(ui, "Facts##model_facts", true) {
        let [width, height, depth] = (facts.max - facts.min).to_array();
        row("Source", facts.source.clone());
        row(
            "Size",
            format!("{width:.2} x {height:.2} x {depth:.2} m (width, height, depth)"),
        );
        let sizes: Vec<String> = facts
            .pictures
            .iter()
            .map(|[width, height]| format!("{width} x {height}"))
            .collect();
        // Those of the materials that are still in the model.
        if !sizes.is_empty() {
            row("Pictures", sizes.join(", "));
        }
    }
    if !facts.bones.is_empty() && section(ui, "Bones##model_bones", false) {
        for bone in &facts.bones {
            ui.text_wrapped(bone);
        }
    }
    if !facts.warnings.is_empty() && section(ui, "Remarks of the import##model_remarks", true) {
        for warning in &facts.warnings {
            ui.text_wrapped(warning);
        }
    }
    (changed, billboard)
}

/// Which level is a billboard. Returns the choice if it changed.
fn billboard_row(ui: &Ui, column: f32, facts: &Facts) -> Option<Option<u32>> {
    let choices: Vec<String> = std::iter::once("None".to_owned())
        .chain((1..MAX_LEVELS).map(|level| format!("LOD {level}")))
        .collect();
    let choices: Vec<&str> = choices.iter().map(String::as_str).collect();
    let mut current = facts.billboard.unwrap_or(0);
    label(ui, column, "Billboard");
    let changed = ui.combo("##model_billboard", &mut current, &choices);
    tooltip(
        ui,
        "The level that is one quad turned to the camera, which wears views of the finest \
         level. It takes the place of that level and of those after it. A model with fewer \
         levels gets it after its last one.",
    );
    changed.then(|| (current > 0).then_some(current as u32))
}

/// Where each level but the last ends, and where the model is no longer drawn.
fn distances(ui: &Ui, column: f32, facts: &Facts) -> Option<Distances> {
    let defaults = Distances::for_radius(0.5 * (facts.max - facts.min).length());
    let mut distances = facts.distances;
    let slider = |id: &str, value: &mut f32| {
        logarithmic(ui, id, MIN_DISTANCE_M, MAX_DISTANCE_M, "%.0f m", value);
    };
    let used = facts.levels.len() - 1;
    for (index, end) in distances.ends_m[..used].iter_mut().enumerate() {
        label(ui, column, &format!("LOD {index} until"));
        slider(&format!("##model_end{index}"), end);
        tooltip(
            ui,
            "The distance from the camera at which this level gives way to the next one, \
             whatever the scale of the entity.",
        );
    }
    let mut hides = distances.hide_m.is_some();
    toggle(ui, column, "Hide when far", "##model_hides", &mut hides);
    tooltip(
        ui,
        "Whether the model stops being drawn past a distance. Its shadow goes with it.",
    );
    distances.hide_m = hides
        .then(|| distances.hide_m.or(defaults.hide_m))
        .flatten();
    if let Some(hide) = &mut distances.hide_m {
        label(ui, column, "Hidden past");
        slider("##model_hide", hide);
        tooltip(
            ui,
            "The distance from the camera past which nothing is drawn.",
        );
    }
    if ui.wide_button("Defaults##model_distances") {
        distances = defaults;
    }
    tooltip(ui, "The distances that suit a model of this size.");
    (distances != facts.distances).then_some(distances)
}

/// Takes in the import that has ended, if one has: the model that it made is chosen,
/// and put in the folder that was asked for.
pub fn take_in_import(state: &mut EditorState) -> Option<Result<(), String>> {
    let mut result = state.models.finish_import()?;
    // The import may have added some, even if it failed.
    state.textures.scan();
    state.materials.scan();
    let folder = state.import_into.take();
    if let (true, Some(id), Some(_)) = (result.is_ok(), state.models.selected(), folder) {
        result = state.place_asset(&Asset::Model(id), folder);
    }
    Some(result)
}

/// Takes in the import that has ended, and saves and starts what was asked for. Call
/// it between frames, as the file dialog runs a message loop of its own.
pub fn perform(hwnd: HWND, state: &mut EditorState) -> Result<(), String> {
    let mut result = take_in_import(state).unwrap_or(Ok(()));
    let models = &mut state.models;
    let materials = &mut state.materials;
    if std::mem::take(&mut models.save_asked) {
        result = result.and(models.save_distances());
    }
    if let Some(level) = models.billboard_asked.take() {
        result = result.and(models.set_billboard(level));
    }
    if let Some((index, material)) = models.assign_asked.take() {
        result = result.and(models.assign(index, material, materials));
    }
    if std::mem::take(&mut models.again_asked) {
        let deposit = materials.deposit(&state.textures);
        result = result.and(deposit.and_then(|deposit| models.import_again(deposit)));
    }
    if std::mem::take(&mut models.import_asked) {
        let kind = ("USD model", usd::EXTENSIONS.as_slice());
        let chosen = choose_path(hwnd, Dialog::Open, None, kind);
        let started = chosen.and_then(|path| match path {
            Some(path) => models.import(&path, materials.deposit(&state.textures)?),
            None => {
                state.import_into = None;
                Ok(())
            }
        });
        if started.is_err() {
            state.import_into = None;
        }
        result = result.and(started);
    }
    result
}
