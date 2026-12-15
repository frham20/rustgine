//! Applies the active brush to the map under the mouse, and undo and redo
//! (chantier C).

use super::EditorState;
use dear_imgui_rs::Ui;

/// Runs once per frame, after the panels.
pub fn update(_ui: &Ui, _state: &mut EditorState) {}

/// Draws the items of the Edit menu, while it is open.
pub fn edit_menu(_ui: &Ui, _state: &mut EditorState) {}
