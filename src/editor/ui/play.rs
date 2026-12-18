//! Play mode: the interface is gone, the scene fills the window, the mouse
//! turns the camera and the camera is a person walking on the terrain.
//! Escape goes back to the editor.

use super::{view_panel::ViewInput, Shell};
use crate::{
    camera::Lens,
    ecs::component::Camera as EntityCamera,
    editor::EditorState,
    player::{Player, Walk},
    renderer::view_texture,
    terrain::floor::Floor,
};
use dear_imgui_rs::{Condition, Key, StyleVar, Ui, WindowFlags};
use glam::{Vec2, Vec3};

/// The player starts at most this high above the ground, whatever height the
/// editor's camera is at: the fall from there takes about three seconds.
const MAX_DROP_M: f32 = 50.0;

/// Enters play mode, with the player standing where the camera is, or where the
/// camera that is set to play from is, seeing with that camera's lens.
pub fn start(state: &EditorState, shell: &mut Shell) {
    let world = &state.entities;
    if let Some(id) = world.play_camera() {
        if let (Some(matrix), Some(rotation), Some(camera)) = (
            world.world_matrix(id),
            world.world_rotation(id),
            world.get::<EntityCamera>(id),
        ) {
            shell.camera.eye = matrix.w_axis.truncate();
            // The roll of the entity is not played: the horizon stays level.
            shell.camera.look_along(rotation * Vec3::NEG_Z);
            shell.camera.lens = Lens {
                fov_deg: camera.fov_deg,
                near_m: camera.near_m,
            };
        }
    }
    let floor = Floor::new(&state.map);
    shell.playing = Some(Player::new(shell.camera.eye, &floor, MAX_DROP_M));
    shell.stop_play = false;
    shell.view_input = ViewInput::default();
}

/// Leaves play mode. The editor's camera stays where the player's eyes are,
/// and looks where the player looked.
pub fn stop(shell: &mut Shell) {
    if let Some(player) = shell.playing.take() {
        shell.camera.eye = player.latest_eye();
    }
    shell.camera.lens = Lens::EDITOR;
    shell.stop_play = false;
}

/// One frame of play mode: the keys and the mouse move the player, and the
/// scene is shown over the whole window.
pub fn frame(ui: &Ui, state: &mut EditorState, shell: &mut Shell) {
    // No edit happens in the game, and no tool shows its brush.
    state.view = None;
    shell.cursor = None;
    // Escape is only taken once the frame is over, so that the editor's own
    // frame, which comes next, does not also see it.
    if ui.is_key_pressed_with_repeat(Key::Escape, false) {
        shell.stop_play = true;
    }
    walk(ui, state, shell);
    show_scene(ui, shell);
}

fn walk(ui: &Ui, state: &EditorState, shell: &mut Shell) {
    let io = ui.io();
    let seconds = io.delta_time().min(0.1);
    // The mouse turns the head, in pixels as in the editor's mouse look.
    let look = shell.look.unwrap_or(Vec2::ZERO);
    shell.camera.update(Vec2::ZERO, look, 0.0, false);
    let key = |key| f32::from(u8::from(ui.is_key_down(key)));
    let walk = Walk {
        movement: Vec2::new(key(Key::D) - key(Key::A), key(Key::W) - key(Key::S)),
        run: io.key_shift(),
        jump: ui.is_key_pressed_with_repeat(Key::Space, false),
    };
    let floor = Floor::new(&state.map);
    let yaw = shell.camera.yaw;
    if let Some(player) = shell.playing.as_mut() {
        player.update(seconds, yaw, walk, &state.map, &floor);
        shell.camera.eye = player.eye();
    }
}

/// Shows the image of the scene over the whole window, and nothing else.
fn show_scene(ui: &Ui, shell: &mut Shell) {
    let size = ui.io().display_size();
    shell.scene_size = Some(shell.window_pixels);
    let _padding = ui.push_style_var(StyleVar::WindowPadding([0.0, 0.0]));
    let _border = ui.push_style_var(StyleVar::WindowBorderSize(0.0));
    ui.window("##Play")
        .position([0.0, 0.0], Condition::Always)
        .size(size, Condition::Always)
        .flags(
            WindowFlags::NO_DECORATION
                | WindowFlags::NO_MOVE
                | WindowFlags::NO_DOCKING
                | WindowFlags::NO_SAVED_SETTINGS
                | WindowFlags::NO_BACKGROUND
                | WindowFlags::NO_INPUTS
                | WindowFlags::NO_NAV
                | WindowFlags::NO_SCROLLBAR,
        )
        .build(|| {
            ui.with_window_draw_list(|list| {
                list.add_image(
                    view_texture(),
                    [0.0, 0.0],
                    size,
                    [0.0, 0.0],
                    [1.0, 1.0],
                    [1.0, 1.0, 1.0, 1.0],
                );
            });
        });
}
