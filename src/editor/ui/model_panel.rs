//! The library of models, in its own workspace and beside the scene, and what the
//! chosen model is made of, with its distances.

use super::{
    file_menu::{choose_path, Dialog},
    panels::{label, logarithmic, section, toggle, tooltip, value_column},
};
use crate::{
    ecs::{component::Model, id::ModelId, world::World},
    editor::{
        model_library::{Facts, ModelLibrary},
        EditorState,
    },
    models::{
        model::{Distances, MAX_DISTANCE_M},
        usd,
    },
};
use dear_imgui_rs::{Key, MouseButton, Ui, WindowFlags, WindowKey};
use windows::Win32::Foundation::HWND;

const BUTTON_HEIGHT: f32 = 26.0;
/// What a model that is dragged out of the library carries.
pub const DRAG_NAME: &str = "MODEL";
const DELETE_POPUP: &str = "Delete the model";
/// The least distance that can be set, in metres.
const MIN_DISTANCE_M: f32 = 1.0;

/// What the lists of the library remember between frames.
#[derive(Default)]
pub struct ModelUi {
    /// Only the names that hold this are listed.
    search: String,
    /// The model whose name is being typed, and the name.
    rename: Option<(ModelId, String)>,
    /// The rename has just begun, so that its field takes the keys.
    rename_focus: bool,
}

/// What was asked of a list of models.
enum Asked {
    Select(ModelId),
    /// A double click.
    Open(ModelId),
    Rename(ModelId, String),
}

/// The library beside the scene: a model is dragged into the view, or put in the middle
/// of it. Returns the one to add there.
pub fn beside_scene(
    ui: &Ui,
    key: &WindowKey,
    open: &mut bool,
    library: &mut ModelLibrary,
    memory: &mut ModelUi,
) -> Option<ModelId> {
    if !*open {
        return None;
    }
    let mut added = None;
    ui.window(key)
        .opened(open)
        .flags(WindowFlags::NO_COLLAPSE)
        .build(|| {
            let help = "Drag it into the view, or double-click it to put it in the middle.";
            memory.rename = None;
            match list(ui, library, memory, Some(help)) {
                Some(Asked::Select(id)) => library.select(id),
                Some(Asked::Open(id)) => added = Some(id),
                Some(Asked::Rename(..)) | None => {}
            }
        });
    added
}

/// The library of the Models workspace. Returns the model to add to the scene. `error`
/// receives what went wrong with a file.
pub fn library(
    ui: &Ui,
    key: &WindowKey,
    open: &mut bool,
    library: &mut ModelLibrary,
    memory: &mut ModelUi,
    world: &World,
    error: &mut Option<String>,
) -> Option<ModelId> {
    if !*open {
        return None;
    }
    let mut added = None;
    ui.window(key)
        .opened(open)
        .flags(WindowFlags::NO_COLLAPSE)
        .build(|| {
            import_button(ui, library);
            ui.spacing();
            match list(ui, library, memory, None) {
                Some(Asked::Select(id)) => library.select(id),
                Some(Asked::Open(id)) => begin_rename(library, memory, id),
                Some(Asked::Rename(id, name)) => *error = library.rename(id, &name).err(),
                None => {}
            }
            if !library.ignored().is_empty() {
                ui.spacing();
                ui.text_disabled("Not listed");
                for file in library.ignored() {
                    ui.text_wrapped(file);
                }
            }
            ui.spacing();
            added = actions(ui, library, memory);
            delete_popup(ui, library, world, error);
            if ui.button_with_size("Read the folder again##model_scan", [-1.0, 0.0]) {
                library.scan();
            }
            if let Some(folder) = library.folder() {
                tooltip(ui, &folder.display().to_string());
            }
        });
    added
}

fn import_button(ui: &Ui, library: &mut ModelLibrary) {
    {
        let _busy = ui.begin_disabled_with_cond(library.importing().is_some());
        if ui.button_with_size("Import a model...", [-1.0, BUTTON_HEIGHT]) {
            library.import_asked = true;
        }
    }
    tooltip(
        ui,
        "Adds the model of a USD file (.usd, .usda, .usdc or .usdz) to the library.",
    );
    if let Some(file) = library.importing() {
        ui.text_wrapped(format!("Importing {file}..."));
    }
}

/// The search field and the models whose names match. `drag` is the help of the rows
/// where they can be dragged out.
fn list(
    ui: &Ui,
    library: &ModelLibrary,
    memory: &mut ModelUi,
    drag: Option<&str>,
) -> Option<Asked> {
    ui.set_next_item_width(-1.0);
    ui.input_text("##model_search", &mut memory.search)
        .hint("Search")
        .build();
    let search = memory.search.trim().to_lowercase();
    let mut asked = None;
    let mut listed = 0;
    for entry in library.entries() {
        if !entry.name.to_lowercase().contains(&search) {
            continue;
        }
        listed += 1;
        let id = entry.id;
        if memory.rename.as_ref().is_some_and(|(who, _)| *who == id) {
            asked = rename_field(ui, memory).or(asked);
            continue;
        }
        let row = format!("{}##{:x}", entry.name, id.bits());
        let current = library.selected() == Some(id);
        if ui.selectable_config(row).selected(current).build() {
            asked = Some(Asked::Select(id));
        }
        if ui.is_item_hovered() && ui.is_mouse_double_clicked(MouseButton::Left) {
            asked = Some(Asked::Open(id));
        }
        if let Some(help) = drag {
            tooltip(ui, help);
            if let Some(source) = ui.drag_drop_source_config(DRAG_NAME).begin_payload(id) {
                ui.text(&entry.name);
                source.end();
            }
        }
    }
    if library.entries().is_empty() {
        ui.text_disabled("No model yet.");
        if drag.is_some() {
            ui.text_wrapped("Import one in the Models workspace.");
        }
    } else if listed == 0 {
        ui.text_disabled("No model of that name.");
    }
    asked
}

/// The field of the row that is being renamed. Enter or leaving the field keeps the
/// name, Escape drops it.
fn rename_field(ui: &Ui, memory: &mut ModelUi) -> Option<Asked> {
    let focus = std::mem::take(&mut memory.rename_focus);
    let (_, name) = memory.rename.as_mut()?;
    if focus {
        ui.set_keyboard_focus_here();
    }
    ui.set_next_item_width(-1.0);
    let entered = ui
        .input_text("##model_rename", name)
        .auto_select_all(true)
        .enter_returns_true(true)
        .build();
    if ui.is_key_pressed_with_repeat(Key::Escape, false) {
        memory.rename = None;
    } else if entered || ui.is_item_deactivated() {
        let (id, name) = memory.rename.take()?;
        return Some(Asked::Rename(id, name));
    }
    None
}

fn begin_rename(library: &ModelLibrary, memory: &mut ModelUi, id: ModelId) {
    // The import would write the file under its old name.
    if let Some(name) = library.name(id).filter(|_| !library.is_busy(id)) {
        memory.rename = Some((id, name.to_owned()));
        memory.rename_focus = true;
    }
}

/// The buttons that act on the chosen model. Returns it if it is to be added.
fn actions(ui: &Ui, library: &ModelLibrary, memory: &mut ModelUi) -> Option<ModelId> {
    let chosen = library.selected();
    let mut added = None;
    {
        let _none = ui.begin_disabled_with_cond(chosen.is_none());
        if ui.button_with_size("Add to the scene", [-1.0, BUTTON_HEIGHT]) {
            added = chosen;
        }
    }
    tooltip(
        ui,
        "Puts an entity with this model where the middle of the view meets the ground, \
         and shows the scene.",
    );
    let free = chosen.filter(|&id| !library.is_busy(id));
    let _busy = ui.begin_disabled_with_cond(free.is_none());
    let half = 0.5 * (ui.content_region_avail()[0] - ui.clone_style().item_spacing()[0]);
    if ui.button_with_size("Rename##model", [half, 0.0]) {
        if let Some(id) = free {
            // The row has to be there for its name to be typed.
            memory.search.clear();
            begin_rename(library, memory, id);
        }
    }
    tooltip(
        ui,
        "The entities that show the model keep it. A double click on its name does the same.",
    );
    ui.same_line();
    if ui.button_with_size("Delete...##model", [-1.0, 0.0]) {
        ui.open_popup(DELETE_POPUP);
    }
    tooltip(ui, "Deletes the file of the model from the library.");
    added
}

/// Asks before the chosen model is deleted, as its file is not kept.
fn delete_popup(ui: &Ui, library: &mut ModelLibrary, world: &World, error: &mut Option<String>) {
    let Some(_popup) = ui
        .begin_modal_popup_config(DELETE_POPUP)
        .flags(WindowFlags::ALWAYS_AUTO_RESIZE)
        .begin()
    else {
        return;
    };
    let chosen = library.selected();
    let name = chosen.and_then(|id| library.name(id)).unwrap_or_default();
    ui.text(format!("Delete {name} from the library?"));
    let users = world
        .components::<Model>()
        .filter(|(_, model)| model.model == chosen)
        .count();
    if users > 0 {
        ui.text(format!(
            "The open scene shows it {users} times, and would no longer."
        ));
    }
    ui.text_disabled("The file is deleted for good. The USD file that it came from is not.");
    if ui.button("Delete") {
        *error = chosen.and_then(|id| library.delete(id).err());
        ui.close_current_popup();
    }
    ui.same_line();
    if ui.button("Cancel") || ui.is_key_pressed_with_repeat(Key::Escape, false) {
        ui.close_current_popup();
    }
}

/// What the chosen model is made of, and how far it is drawn.
pub fn facts(ui: &Ui, key: &WindowKey, open: &mut bool, library: &mut ModelLibrary) {
    if !*open {
        return;
    }
    ui.window(key)
        .opened(open)
        .flags(WindowFlags::NO_COLLAPSE)
        .build(|| {
            let chosen = library.selected();
            let Some(name) = chosen.and_then(|id| library.name(id)) else {
                ui.text_disabled("No model selected.");
                return;
            };
            ui.text(name);
            ui.spacing();
            let busy = chosen.is_some_and(|id| library.is_busy(id));
            let facts = match library.facts() {
                Some(Ok(facts)) => facts,
                Some(Err(error)) => {
                    ui.text_wrapped(error);
                    return;
                }
                None => return,
            };
            let changed = sections(ui, facts, busy);
            if let Some(changed) = changed {
                library.set_distances(changed);
            }
            // Once the slider is let go.
            library.save_asked |= library.distances_changed && !ui.is_any_item_active();
            ui.spacing();
            let again = {
                let _busy = ui.begin_disabled_with_cond(library.importing().is_some());
                ui.button_with_size("Import again", [-1.0, BUTTON_HEIGHT])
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
}

/// The groups of the Model window. Returns the distances if they were changed; they
/// are held while `busy`, as an import is about to write them.
fn sections(ui: &Ui, facts: &Facts, busy: bool) -> Option<Distances> {
    let column = value_column(ui, &["Hide when far"]);
    let row = |name: &str, value: String| {
        label(ui, column, name);
        ui.text_wrapped(value);
    };
    let mut changed = None;
    if section(ui, "Levels of detail##model_levels", true) {
        for (index, [vertices, triangles]) in facts.levels.iter().enumerate() {
            row(
                &format!("LOD {index}"),
                format!("{triangles} triangles, {vertices} vertices"),
            );
        }
    }
    if section(ui, "Distances##model_distances", true) {
        let _busy = ui.begin_disabled_with_cond(busy);
        changed = distances(ui, column, facts);
    }
    if section(ui, "Facts##model_facts", true) {
        let [width, height, depth] = (facts.max - facts.min).to_array();
        row("Source", facts.source.clone());
        row(
            "Size",
            format!("{width:.2} x {height:.2} x {depth:.2} m (width, height, depth)"),
        );
        row("Materials", facts.materials.join(", "));
        let sizes: Vec<String> = facts
            .pictures
            .iter()
            .map(|[width, height]| format!("{width} x {height}"))
            .collect();
        row(
            "Pictures",
            if sizes.is_empty() {
                "None".into()
            } else {
                sizes.join(", ")
            },
        );
    }
    if !facts.warnings.is_empty() && section(ui, "Remarks of the import##model_remarks", true) {
        for warning in &facts.warnings {
            ui.text_wrapped(warning);
        }
    }
    changed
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
    if ui.button_with_size("Defaults##model_distances", [-1.0, 0.0]) {
        distances = defaults;
    }
    tooltip(ui, "The distances that suit a model of this size.");
    (distances != facts.distances).then_some(distances)
}

/// Takes in the import that has ended, and saves and starts what was asked for. Call
/// it between frames, as the file dialog runs a message loop of its own.
pub fn perform(hwnd: HWND, state: &mut EditorState) {
    let models = &mut state.models;
    let mut result = models.finish_import();
    if std::mem::take(&mut models.save_asked) {
        result = result.and(models.save_distances());
    }
    if std::mem::take(&mut models.again_asked) {
        result = result.and(models.import_again());
    }
    if std::mem::take(&mut models.import_asked) {
        let kind = ("USD model", usd::EXTENSIONS.as_slice());
        let chosen = choose_path(hwnd, Dialog::Open, None, kind);
        result = result.and(chosen.and_then(|path| match path {
            Some(path) => models.import(&path),
            None => Ok(()),
        }));
    }
    if let Err(message) = result {
        state.files.report(message);
    }
}
