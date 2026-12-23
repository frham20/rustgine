//! The Library window of the tree editor: the saved trees, and the export of the
//! tree to `.usdz`.

use super::form::{Panel, Ui};
use super::{
    file_menu::{choose_path, Dialog},
    panels::{button_grid, count, label, section, toggle, tooltip, value_column, ToolButton},
};
use crate::{
    editor::{tree_editor::TreeEditor, EditorState},
    trees::usd::MAX_VARIATIONS,
};
use std::path::PathBuf;
use windows::Win32::Foundation::HWND;

const BUTTON_HEIGHT: f32 = 26.0;

/// The window. `error` receives what went wrong with a file.
pub fn draw(ui: &Ui, editor: &mut TreeEditor, error: &mut Option<String>) {
    ui.panel(Panel::TreeLibrary, || {
        let column = value_column(ui, &["Variations", "Up axis"]);
        if section(ui, "Saved trees", true) {
            saved_trees(ui, column, editor, error);
        }
        if section(ui, "Export USDZ", true) {
            export(ui, column, editor);
        }
    });
}

fn saved_trees(ui: &Ui, column: f32, editor: &mut TreeEditor, error: &mut Option<String>) {
    label(ui, column, "Name");
    ui.field("##tree_name", "", &mut editor.library.name);
    tooltip(ui, "The name under which the tree is saved.");
    let name = &editor.library.name;
    let text = if editor.library.holds(name) {
        "Overwrite##tree_save"
    } else {
        "Save##tree_save"
    };
    label(ui, column, "");
    let saved = {
        let _unnamed = ui.disabled(!editor.library.accepts(name));
        ui.wide_button(text)
    };
    if saved {
        *error = editor.library.save(&editor.tree()).err();
    }
    ui.space();
    if editor.library.names().is_empty() {
        ui.text_dim("No saved tree yet.");
    }
    let mut picked = None;
    for name in editor.library.names() {
        let current = *name == editor.library.name;
        if ui.selectable(name, current) {
            picked = Some(name.clone());
        }
    }
    if let Some(name) = picked {
        match editor.library.load(&name) {
            Ok(tree) => {
                editor.params = tree.params;
                editor.lod = tree.lod;
                editor.frame();
            }
            Err(message) => *error = Some(message),
        }
    }
    if ui.wide_button("Read the folder again##tree_scan") {
        editor.library.scan();
    }
    if let Some(folder) = editor.library.folder() {
        tooltip(ui, &folder.display().to_string());
    }
}

/// Two buttons side by side of which one is on.
fn choice(ui: &Ui, id: &str, names: [(&str, &str); 2], second: &mut bool) {
    let buttons = [false, true].map(|value| {
        let (name, help) = names[usize::from(value)];
        ToolButton {
            name,
            help,
            active: *second == value,
            icon: None,
        }
    });
    if let Some(picked) = button_grid(ui, id, buttons, BUTTON_HEIGHT) {
        *second = picked == 1;
    }
}

fn export(ui: &Ui, column: f32, editor: &mut TreeEditor) {
    let settings = &mut editor.export;
    label(ui, column, "Up axis");
    choice(
        ui,
        "##up",
        [
            ("Y", "y up, as USD and Rustgine have it."),
            ("Z", "z up, for tools that work that way."),
        ],
        &mut settings.z_up,
    );
    label(ui, column, "Units");
    choice(
        ui,
        "##units",
        [
            ("m", "Lengths in metres."),
            ("cm", "Lengths in centimetres."),
        ],
        &mut settings.centimetres,
    );
    toggle(ui, column, "LOD 1", "##export_lod1", &mut settings.lod1);
    tooltip(ui, "A lighter mesh of the same tree.");
    toggle(ui, column, "LOD 2", "##export_lod2", &mut settings.lod2);
    tooltip(ui, "A much lighter mesh of the same tree.");
    toggle(
        ui,
        column,
        "Billboard",
        "##export_billboard",
        &mut settings.billboard,
    );
    tooltip(
        ui,
        "Two crossed cards with pictures of the tree, for far away.",
    );
    label(ui, column, "Variations");
    count(
        ui,
        "##export_variations",
        1,
        MAX_VARIATIONS,
        &mut settings.variations,
    );
    tooltip(ui, "Trees in the file, each grown from the next seed.");
    if ui.wide_button("Export .usdz...") {
        editor.export_asked = true;
    }
    tooltip(
        ui,
        "The mesh, the materials and their pictures in one file.",
    );
    if let Some(report) = &editor.export_report {
        ui.text_wrapped(report);
    }
}

/// Asks for the file of an export and writes it. Call it between frames, as the
/// file dialog runs a message loop of its own.
pub fn perform(hwnd: HWND, state: &mut EditorState) {
    if !std::mem::take(&mut state.tree_editor.export_asked) {
        return;
    }
    let editor = &mut state.tree_editor;
    let suggested = editor.exported.clone().unwrap_or_else(|| {
        let name = editor.library.name.trim();
        let name = if editor.library.accepts(name) {
            name
        } else {
            "tree"
        };
        PathBuf::from(format!("{name}.usdz"))
    });
    let kind = ("USD package", ["usdz"].as_slice());
    let result = choose_path(hwnd, Dialog::Save, Some(&suggested), kind).and_then(|path| {
        path.map_or(Ok(()), |path| {
            editor
                .export_to(&path)
                .map_err(|error| format!("Could not export {}\n\n{error}", path.display()))
        })
    });
    if let Err(message) = result {
        state.files.report(message);
    }
}
