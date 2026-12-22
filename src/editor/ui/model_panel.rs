//! The windows of the Models workspace: the library with its import, and what the
//! chosen model is made of.

use super::{
    file_menu::{choose_path, Dialog},
    panels::{label, section, tooltip, value_column},
};
use crate::{
    editor::{
        model_library::{Facts, ModelLibrary},
        EditorState,
    },
    models::usd,
};
use dear_imgui_rs::{Ui, WindowFlags, WindowKey};
use windows::Win32::Foundation::HWND;

const BUTTON_HEIGHT: f32 = 26.0;

pub fn library(ui: &Ui, key: &WindowKey, open: &mut bool, library: &mut ModelLibrary) {
    if !*open {
        return;
    }
    ui.window(key)
        .opened(open)
        .flags(WindowFlags::NO_COLLAPSE)
        .build(|| {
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
            ui.spacing();
            if library.entries().is_empty() {
                ui.text_disabled("No model yet.");
            }
            let mut picked = None;
            for entry in library.entries() {
                let current = library.selected() == Some(entry.id);
                let row = format!("{}##{:x}", entry.name, entry.id.bits());
                if ui.selectable_config(row).selected(current).build() {
                    picked = Some(entry.id);
                }
            }
            if let Some(id) = picked {
                library.select(id);
            }
            if !library.ignored().is_empty() {
                ui.spacing();
                ui.text_disabled("Not listed");
                for file in library.ignored() {
                    ui.text_wrapped(file);
                }
            }
            ui.spacing();
            if ui.button_with_size("Read the folder again##model_scan", [-1.0, 0.0]) {
                library.scan();
            }
            if let Some(folder) = library.folder() {
                tooltip(ui, &folder.display().to_string());
            }
        });
}

/// What the chosen model is made of.
pub fn facts(ui: &Ui, key: &WindowKey, open: &mut bool, library: &mut ModelLibrary) {
    if !*open {
        return;
    }
    ui.window(key)
        .opened(open)
        .flags(WindowFlags::NO_COLLAPSE)
        .build(|| {
            let name = library.selected().and_then(|id| library.name(id));
            let (Some(name), Some(facts)) = (name, library.facts()) else {
                ui.text_disabled("No model selected.");
                return;
            };
            ui.text(name);
            ui.spacing();
            match facts {
                Ok(facts) => sections(ui, facts),
                Err(error) => {
                    ui.text_wrapped(error);
                    return;
                }
            }
            ui.spacing();
            let again = {
                let _busy = ui.begin_disabled_with_cond(library.importing().is_some());
                ui.button_with_size("Import again", [220.0, BUTTON_HEIGHT])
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

fn sections(ui: &Ui, facts: &Facts) {
    let column = value_column(ui, &["Not drawn past"]);
    let row = |name: &str, value: String| {
        label(ui, column, name);
        ui.text_wrapped(value);
    };
    if section(ui, "Facts##model_facts", true) {
        let [width, height, depth] = facts.size_m;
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
    if section(ui, "Levels of detail##model_levels", true) {
        let last = facts.levels.len().saturating_sub(1);
        for (index, [vertices, triangles]) in facts.levels.iter().enumerate() {
            let until = match facts.distances.ends_m.get(index) {
                Some(end) if index < last => format!(", up to {end:.0} m"),
                _ => String::new(),
            };
            row(
                &format!("LOD {index}"),
                format!("{triangles} triangles, {vertices} vertices{until}"),
            );
        }
        row(
            "Not drawn past",
            facts
                .distances
                .hide_m
                .map_or("Always drawn".into(), |hide| format!("{hide:.0} m")),
        );
    }
    if !facts.warnings.is_empty() && section(ui, "Remarks of the import##model_remarks", true) {
        for warning in &facts.warnings {
            ui.text_wrapped(warning);
        }
    }
}

/// Takes in the import that has ended and starts the one that was asked for. Call
/// it between frames, as the file dialog runs a message loop of its own.
pub fn perform(hwnd: HWND, state: &mut EditorState) {
    let models = &mut state.models;
    let mut result = models.finish_import();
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
