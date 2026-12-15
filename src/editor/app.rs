//! The editor's message and frame loop.

use super::{
    file_menu, theme,
    ui::{self, Shell},
    view_panel, EditorState, MapChange,
};
use crate::{
    camera::Camera, fps::pace_frame, renderer::Renderer, scene::Animation, settings::SettingsPanel,
    terrain::floor::Floor, window_input::WindowInput, AppResult,
};
use dear_imgui_rs::ConfigFlags;
use std::{
    path::Path,
    time::{Duration, Instant},
};
use windows::{
    core::w,
    Win32::{
        Foundation::{HWND, RECT},
        UI::{HiDpi::GetDpiForWindow, WindowsAndMessaging::*},
    },
};

// Lets the dock layout and the menu bar's work area settle before a capture.
const MIN_CAPTURE_FRAME: u64 = 3;
// A capture is taken by then even if the terrain mesh keeps changing.
const MAX_CAPTURE_FRAME: u64 = 600;
// The clock at which the editor opens.
const START_MINUTES: f64 = 9.75 * 60.0;

/// Runs the editor until the window closes, or until it has saved `capture`.
pub unsafe fn run(
    hwnd: HWND,
    window: &WindowInput,
    panel: &mut SettingsPanel,
    renderer: &mut Renderer,
    capture: Option<&Path>,
) -> AppResult<()> {
    // Docking has to be enabled before the first frame.
    let flags = panel.context.io().config_flags() | ConfigFlags::DOCKING_ENABLE;
    panel.context.io_mut().set_config_flags(flags);
    theme::apply(&mut panel.context);
    SetWindowTextW(hwnd, w!("Rustgine  |  Terrain editor"))?;
    // In the editor the interface receives every input message.
    window.set_panel_open(hwnd, true);
    window.hold_close();
    let mut state = EditorState::new();
    renderer.load_map(&state.map)?;
    let mut animation = Animation::new(0.0);
    animation.set_day_minutes(START_MINUTES);
    let mut shell = Shell::new(Camera::alpine_overlook(), animation);
    shell.frame_map(&state);
    let mut measure = super::measure::Measure::from_env();
    if let Some(measure) = measure.as_mut() {
        measure.prepare(hwnd, &mut state, renderer, &mut shell)?;
    }
    if measure.as_ref().is_some_and(super::measure::Measure::idle) {
        measure = None;
    }
    let mut side_m = state.map.side_m();

    let mut previous = Instant::now();
    let mut display_check = previous;
    let mut frame = 0u64;
    // Whether the last frame still changed the terrain mesh.
    let mut refining = true;
    loop {
        let mut msg = MSG::default();
        while PeekMessageW(&mut msg, None, 0, 0, PM_REMOVE).as_bool() {
            if msg.message == WM_QUIT {
                return Ok(());
            }
            let _ = TranslateMessage(&msg);
            DispatchMessageW(&msg);
        }
        if window.take_close_request() && file_menu::may_discard(hwnd, &mut state) {
            return Ok(());
        }
        let mut rect = RECT::default();
        GetClientRect(hwnd, &mut rect)?;
        if IsIconic(hwnd).as_bool() || rect.right == 0 || rect.bottom == 0 {
            WaitMessage()?;
            previous = Instant::now();
            continue;
        }
        let now = Instant::now();
        let check_display = now.duration_since(display_check) >= Duration::from_secs(1);
        if check_display {
            display_check = now;
        }
        renderer.refresh(hwnd, rect.right as u32, rect.bottom as u32, check_display)?;
        let seconds = now.duration_since(previous).as_secs_f32();
        previous = now;
        // A capture does not depend on how long its frames took.
        if capture.is_none() {
            shell.animation.advance(f64::from(seconds));
            shell.animation.update_time_of_day(f64::from(seconds));
        }
        if let Some(measure) = measure.as_mut() {
            measure.before(&mut shell, &mut state);
        }
        shell.scale = GetDpiForWindow(hwnd).max(96) as f32 / 96.0;
        shell.look = window.look_delta();
        let interface = panel.interface_frame(
            &window.panel,
            [rect.right as f32, rect.bottom as f32, shell.scale],
            seconds,
            renderer,
            |ui| ui::draw(ui, &mut state, &mut shell),
        );
        // After the keys and the brush of this frame, so that the ground that
        // rises under the camera lifts it before it is drawn.
        shell.camera.keep_above(&Floor::new(&state.map));
        if shell.view_input.flying {
            window.begin_look(hwnd);
        } else {
            window.end_look();
        }
        window.set_ui_cursor(shell.cursor);
        let capture_now = capture
            .filter(|_| frame >= MIN_CAPTURE_FRAME && (!refining || frame >= MAX_CAPTURE_FRAME));
        refining = renderer.draw_editor(interface, view_panel::scene_view(&shell), capture_now)?;
        // Outside the frame, because a file dialog runs its own message loop.
        file_menu::perform(hwnd, &mut state);
        let update_started = Instant::now();
        match std::mem::take(&mut state.change) {
            MapChange::None => {}
            MapChange::Region(rect) => renderer.update_map_region(&state.map, rect)?,
            MapChange::Replaced => {
                renderer.load_map(&state.map)?;
                // The camera only moves for a map of another size.
                if state.map.side_m() != side_m {
                    side_m = state.map.side_m();
                    shell.frame_map(&state);
                }
            }
        }
        if let Some(area) = state.tree_change.take() {
            renderer.update_trees(&state.map.trees, area)?;
        }
        // The scenery follows an edit after a pause, and a capture waits for it.
        let update_ms = update_started.elapsed().as_secs_f64() * 1000.0;
        let settle_started = Instant::now();
        refining |= renderer.settle_map()?;
        let settle_ms = settle_started.elapsed().as_secs_f64() * 1000.0;
        if let Some(measure) = measure.as_mut() {
            let wall_ms = now.elapsed().as_secs_f64() * 1000.0;
            if measure.after(renderer, refining, update_ms, settle_ms, wall_ms) {
                return Ok(());
            }
            frame += 1;
            continue;
        }
        if capture_now.is_some() {
            if refining {
                eprintln!("The terrain was still changing after {frame} frames.");
            }
            return Ok(());
        }
        if capture.is_none() {
            pace_frame(now, panel.max_fps());
        }
        frame += 1;
    }
}
