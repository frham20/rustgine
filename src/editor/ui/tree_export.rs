//! The Export panel of the tree editor: the export of the tree to `.usdz`.

use super::form::{Panel, Ui};
use super::{
    file_menu::{choose_path, Dialog},
    panels::{button_grid, count, label, toggle, tooltip, value_column, ToolButton},
};
use crate::{
    editor::{tree_editor::TreeEditor, EditorState},
    trees::usd::MAX_VARIATIONS,
};
use std::path::PathBuf;
use windows::Win32::Foundation::HWND;

const BUTTON_HEIGHT: f32 = 26.0;

pub fn draw(ui: &Ui, editor: &mut TreeEditor) {
    ui.panel(Panel::TreeExport, || {
        if editor.library.opened().is_none() {
            ui.text_dim("No tree is open.");
            return;
        }
        let column = value_column(ui, &["Variations", "Up axis"]);
        export(ui, column, editor);
    });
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
pub fn perform(hwnd: HWND, state: &mut EditorState) -> Result<(), String> {
    if !std::mem::take(&mut state.tree_editor.export_asked) {
        return Ok(());
    }
    let editor = &mut state.tree_editor;
    let suggested = editor.exported.clone().unwrap_or_else(|| {
        let name = editor.library.opened().unwrap_or("tree");
        PathBuf::from(format!("{name}.usdz"))
    });
    let kind = ("USD package", ["usdz"].as_slice());
    choose_path(hwnd, Dialog::Save, Some(&suggested), kind).and_then(|path| {
        path.map_or(Ok(()), |path| {
            editor
                .export_to(&path)
                .map_err(|error| format!("Could not export {}\n\n{error}", path.display()))
        })
    })
}
