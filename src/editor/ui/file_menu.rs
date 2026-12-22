//! New, Open, Save and Save As.
//!
//! A Windows file dialog runs its own message loop, so none opens while the
//! interface is being built: the menu and the shortcuts record a request, and
//! `perform` carries it out after the frame.

use super::panels::{label, value_column};
use crate::biomes;
use crate::editor::{map_file as file, tools::history::History, EditorState};
use crate::terrain::map::{
    grid_for, TerrainMap, DEFAULT_SIDE_M, DEFAULT_STEP_M, MAX_SIDE_M, MAX_STEP_M, MIN_SIDE_M,
    MIN_STEP_M,
};
use dear_imgui_rs::{Key, KeyChord, KeyMods, NumericFormat, SliderFlags, Ui, WindowFlags};
use std::{
    ffi::OsString,
    os::windows::ffi::{OsStrExt, OsStringExt},
    path::{Path, PathBuf},
};
use windows::{
    core::{w, PCWSTR, PWSTR},
    Win32::{
        Foundation::HWND,
        UI::{Controls::Dialogs::*, WindowsAndMessaging::*},
    },
};

const NEW_POPUP: &str = "New map";
const ERROR_POPUP: &str = "File error";

#[derive(Clone, Copy)]
enum Request {
    Flat {
        side_m: f32,
        step_m: f32,
    },
    Open,
    /// Replaces the biome of the map with one from a `.rgbiome` file.
    OpenBiome,
    Save,
    SaveAs,
}

/// What the File menu keeps between frames.
pub struct FileMenu {
    request: Option<Request>,
    /// Opens the "New map" popup on this frame.
    choose_new: bool,
    side_km: f32,
    step_m: f32,
    /// Shown in a popup until it is dismissed.
    error: Option<String>,
}

impl Default for FileMenu {
    fn default() -> Self {
        Self {
            request: None,
            choose_new: false,
            side_km: DEFAULT_SIDE_M / 1000.0,
            step_m: DEFAULT_STEP_M,
            error: None,
        }
    }
}

impl FileMenu {
    /// Asks for a `.rgbiome` file to take the place of the biome of the map.
    pub fn ask_open_biome(&mut self) {
        self.request = Some(Request::OpenBiome);
    }

    /// Shows `message` in the popup of the file errors.
    pub fn report(&mut self, message: String) {
        self.error = Some(message);
    }

    /// What the popup of the file errors shows, to be set by a panel.
    pub fn error_mut(&mut self) -> &mut Option<String> {
        &mut self.error
    }
}

/// Draws the items of the File menu, while it is open.
pub fn items(ui: &Ui, state: &mut EditorState) {
    let files = &mut state.files;
    if ui.menu_item_with_shortcut("New...", "Ctrl+N") {
        files.choose_new = true;
    }
    if ui.menu_item_with_shortcut("Open...", "Ctrl+O") {
        files.request = Some(Request::Open);
    }
    if ui.menu_item_with_shortcut("Save", "Ctrl+S") {
        files.request = Some(Request::Save);
    }
    if ui.menu_item("Save As...") {
        files.request = Some(Request::SaveAs);
    }
}

/// Reads the keyboard shortcuts and draws the popups, once per frame.
pub fn draw(ui: &Ui, state: &mut EditorState) {
    let generating = state.generation.is_running();
    let files = &mut state.files;
    if !generating && files.error.is_none() && !ui.is_popup_open(NEW_POPUP) {
        let pressed = |key| ui.is_key_chord_pressed(KeyChord::new(key).with_mods(KeyMods::CTRL));
        if pressed(Key::N) {
            files.choose_new = true;
        } else if pressed(Key::O) {
            files.request = Some(Request::Open);
        } else if pressed(Key::S) {
            files.request = Some(Request::Save);
        }
    }
    new_popup(ui, files);
    error_popup(ui, files);
}

fn new_popup(ui: &Ui, files: &mut FileMenu) {
    if std::mem::take(&mut files.choose_new) {
        ui.open_popup(NEW_POPUP);
    }
    let Some(_popup) = ui
        .begin_modal_popup_config(NEW_POPUP)
        .flags(WindowFlags::ALWAYS_AUTO_RESIZE)
        .begin()
    else {
        return;
    };
    let mut chosen = None;
    ui.separator_with_text("Flat map");
    {
        let column = value_column(ui, &["Spacing"]);
        label(ui, column, "Size");
        ui.set_next_item_width(220.0);
        ui.slider_config("##new_size", MIN_SIDE_M / 1000.0, MAX_SIDE_M / 1000.0)
            .flags(SliderFlags::ALWAYS_CLAMP)
            .display_format(format("%.1f km"))
            .build(&mut files.side_km);
        label(ui, column, "Spacing");
        ui.set_next_item_width(220.0);
        ui.slider_config("##new_spacing", MIN_STEP_M, MAX_STEP_M)
            .flags(SliderFlags::ALWAYS_CLAMP)
            .display_format(format("%.2f m"))
            .build(&mut files.step_m);
    }
    let side_m = files.side_km * 1000.0;
    let (cells, step_m) = grid_for(side_m, files.step_m);
    ui.text_disabled(format!(
        "{samples} x {samples} samples, {step_m:.2} m spacing",
        samples = cells + 1
    ));
    if ui.button("Create flat map") {
        chosen = Some(Request::Flat {
            side_m,
            step_m: files.step_m,
        });
    }
    ui.separator();
    let cancel = ui.button("Cancel") || ui.is_key_pressed_with_repeat(Key::Escape, false);
    if chosen.is_some() {
        files.request = chosen;
    }
    if chosen.is_some() || cancel {
        ui.close_current_popup();
    }
}

fn error_popup(ui: &Ui, files: &mut FileMenu) {
    let Some(message) = &files.error else {
        return;
    };
    if !ui.is_popup_open(ERROR_POPUP) {
        ui.open_popup(ERROR_POPUP);
    }
    let Some(_popup) = ui
        .begin_modal_popup_config(ERROR_POPUP)
        .flags(WindowFlags::ALWAYS_AUTO_RESIZE)
        .begin()
    else {
        return;
    };
    {
        let _wrap = ui.push_text_wrap_pos(460.0);
        ui.text(message);
    }
    if ui.button("OK") || ui.is_key_pressed_with_repeat(Key::Escape, false) {
        files.error = None;
        ui.close_current_popup();
    }
}

fn format(text: &'static str) -> NumericFormat<'static, f32> {
    NumericFormat::new(text).expect("valid slider format")
}

/// Carries out what the menu or a shortcut asked for. Call it between frames.
pub fn perform(hwnd: HWND, state: &mut EditorState) {
    let Some(request) = state.files.request.take() else {
        return;
    };
    let replaces = matches!(request, Request::Flat { .. } | Request::Open);
    if replaces && !may_discard(hwnd, state) {
        return;
    }
    let result = match request {
        Request::Flat { side_m, step_m } => {
            replace(state, TerrainMap::flat(side_m, step_m), None);
            Ok(())
        }
        Request::Open => open(hwnd, state),
        Request::OpenBiome => open_biome(hwnd, state),
        Request::Save => match state.path.clone() {
            Some(path) => save(state, path),
            None => save_as(hwnd, state),
        },
        Request::SaveAs => save_as(hwnd, state),
    };
    if let Err(message) = result {
        state.files.error = Some(message);
    }
}

fn replace(state: &mut EditorState, map: TerrainMap, path: Option<PathBuf>) {
    state.map = map;
    state.entities = Default::default();
    state.history = History::default();
    state.path = path;
    state.mark_replaced();
    state.unsaved = false;
}

/// Whether the current map may be thrown away. If it has unsaved changes, this
/// asks first and saves on request. Call it between frames.
pub fn may_discard(hwnd: HWND, state: &mut EditorState) -> bool {
    if !state.unsaved {
        return true;
    }
    // A message box of a minimised window stays hidden.
    let answer = unsafe {
        if IsIconic(hwnd).as_bool() {
            let _ = ShowWindow(hwnd, SW_RESTORE);
        }
        MessageBoxW(
            hwnd,
            w!("The map has unsaved changes. Save them first?"),
            w!("Rustgine"),
            MB_YESNOCANCEL | MB_ICONWARNING,
        )
    };
    match answer {
        IDYES => {
            let result = match state.path.clone() {
                Some(path) => save(state, path),
                None => save_as(hwnd, state),
            };
            if let Err(message) = result {
                state.files.error = Some(message);
            }
            // Still set if the save failed or was cancelled.
            !state.unsaved
        }
        IDNO => true,
        _ => false,
    }
}

fn open(hwnd: HWND, state: &mut EditorState) -> Result<(), String> {
    let Some(path) = choose_path(hwnd, Dialog::Open, state.path.as_deref(), TERRAIN)? else {
        return Ok(());
    };
    let (map, entities) = file::load(&path)
        .map_err(|error| format!("Could not open {}\n\n{error}", path.display()))?;
    replace(state, map, Some(path));
    state.entities = entities;
    Ok(())
}

fn open_biome(hwnd: HWND, state: &mut EditorState) -> Result<(), String> {
    let Some(path) = choose_path(hwnd, Dialog::Open, None, BIOME)? else {
        return Ok(());
    };
    let biome = biomes::file::load(&path)
        .map_err(|error| format!("Could not open {}\n\n{error}", path.display()))?;
    state.history.replace_biome(&mut state.map, biome);
    state.unsaved = true;
    Ok(())
}

fn save_as(hwnd: HWND, state: &mut EditorState) -> Result<(), String> {
    match choose_path(hwnd, Dialog::Save, state.path.as_deref(), TERRAIN)? {
        Some(path) => save(state, path),
        None => Ok(()),
    }
}

fn save(state: &mut EditorState, path: PathBuf) -> Result<(), String> {
    file::save(&state.map, &state.entities, &path)
        .map_err(|error| format!("Could not save {}\n\n{error}", path.display()))?;
    state.path = Some(path);
    state.unsaved = false;
    Ok(())
}

#[derive(Clone, Copy)]
pub(super) enum Dialog {
    Open,
    Save,
}

/// What a file of a kind is called, and its extensions, the
/// usual one first.
const TERRAIN: (&str, &[&str]) = ("Rustgine terrain", &[file::EXTENSION]);
const BIOME: (&str, &[&str]) = ("Rustgine biome", &[biomes::file::EXTENSION]);

/// Shows the Windows file dialog for files of `kind`. Returns `None` if the user
/// cancelled it.
pub(super) fn choose_path(
    hwnd: HWND,
    dialog: Dialog,
    current: Option<&Path>,
    (description, extensions): (&str, &[&str]),
) -> Result<Option<PathBuf>, String> {
    let wide = |text: &str| text.encode_utf16().chain(Some(0)).collect::<Vec<u16>>();
    let patterns: Vec<String> = extensions.iter().map(|e| format!("*.{e}")).collect();
    let filter = wide(&format!(
        "{description} ({})\0{}\0All files (*.*)\0*.*\0",
        patterns.join(", "),
        patterns.join(";"),
    ));
    let default_extension = wide(extensions.first().unwrap_or(&""));
    // Save As starts from the current file, Open from its folder.
    let mut buffer = vec![0u16; 32_768];
    if let (Dialog::Save, Some(path)) = (dialog, current) {
        let path: Vec<u16> = path.as_os_str().encode_wide().collect();
        if path.len() < buffer.len() {
            buffer[..path.len()].copy_from_slice(&path);
        }
    }
    let folder: Option<Vec<u16>> = current
        .and_then(Path::parent)
        .filter(|folder| !folder.as_os_str().is_empty())
        .map(|folder| folder.as_os_str().encode_wide().chain(Some(0)).collect());
    let mut options = OPENFILENAMEW {
        lStructSize: size_of::<OPENFILENAMEW>() as u32,
        hwndOwner: hwnd,
        lpstrFilter: PCWSTR(filter.as_ptr()),
        nFilterIndex: 1,
        lpstrFile: PWSTR(buffer.as_mut_ptr()),
        nMaxFile: buffer.len() as u32,
        lpstrInitialDir: folder
            .as_ref()
            .map_or(PCWSTR::null(), |folder| PCWSTR(folder.as_ptr())),
        lpstrDefExt: PCWSTR(default_extension.as_ptr()),
        Flags: OFN_EXPLORER | OFN_NOCHANGEDIR | OFN_HIDEREADONLY | OFN_PATHMUSTEXIST,
        ..Default::default()
    };
    options.Flags |= match dialog {
        Dialog::Open => OFN_FILEMUSTEXIST,
        Dialog::Save => OFN_OVERWRITEPROMPT,
    };
    // Every pointer in `options` refers to a buffer that outlives the call.
    let (accepted, failure) = unsafe {
        let accepted = match dialog {
            Dialog::Open => GetOpenFileNameW(&mut options),
            Dialog::Save => GetSaveFileNameW(&mut options),
        }
        .as_bool();
        (accepted, CommDlgExtendedError().0)
    };
    if !accepted {
        return match failure {
            0 => Ok(None),
            code => Err(format!("The file dialog failed (error 0x{code:04X}).")),
        };
    }
    let length = buffer.iter().position(|&c| c == 0).unwrap_or(buffer.len());
    Ok(Some(OsString::from_wide(&buffer[..length]).into()))
}
