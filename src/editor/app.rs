//! The editor's message and frame loop.

use super::{file_menu, ui, EditorState, MapChange};
use crate::{
    fps::pace_frame, renderer::Renderer, settings::SettingsPanel, window_input::WindowInput,
    AppResult,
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
const CAPTURE_FRAME: u64 = 3;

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
    SetWindowTextW(hwnd, w!("Rustgine  |  Terrain editor"))?;
    // In the editor the interface receives every input message.
    window.set_panel_open(hwnd, true);
    let mut state = EditorState::new();
    renderer.load_map(&state.map)?;

    let mut previous = Instant::now();
    let mut display_check = previous;
    let mut frame = 0u64;
    loop {
        let mut msg = MSG::default();
        while PeekMessageW(&mut msg, None, 0, 0, PM_REMOVE).as_bool() {
            if msg.message == WM_QUIT {
                return Ok(());
            }
            let _ = TranslateMessage(&msg);
            DispatchMessageW(&msg);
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
        let interface = panel.interface_frame(
            &window.panel,
            [
                rect.right as f32,
                rect.bottom as f32,
                GetDpiForWindow(hwnd).max(96) as f32 / 96.0,
            ],
            seconds,
            renderer,
            |ui| ui::draw(ui, &mut state),
        );
        let capture_now = capture.filter(|_| frame == CAPTURE_FRAME);
        renderer.draw_editor(interface, capture_now)?;
        // Outside the frame, because a file dialog runs its own message loop.
        file_menu::perform(hwnd, &mut state);
        match std::mem::take(&mut state.change) {
            MapChange::None => {}
            MapChange::Region(rect) => renderer.update_map_region(&state.map, rect)?,
            MapChange::Replaced => renderer.load_map(&state.map)?,
        }
        if capture_now.is_some() {
            return Ok(());
        }
        if capture.is_none() {
            pace_frame(now, panel.max_fps());
        }
        frame += 1;
    }
}
