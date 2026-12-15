//! The fly-through demo: the default map with the keys of the viewer.

use crate::{
    camera::Camera,
    cli::Options,
    fps::{pace_frame, FpsCounter},
    renderer::{Hud, RenderMode, Renderer},
    scene::Animation,
    settings::SettingsPanel,
    terrain::{self, floor::Floor},
    window::{visible_size, DisplayCheck, OwnedWindow},
    AppResult,
};
use std::time::Instant;
use windows::Win32::UI::{
    HiDpi::GetDpiForWindow,
    Input::KeyboardAndMouse::{
        VK_DELETE, VK_ESCAPE, VK_F1, VK_F3, VK_F4, VK_F5, VK_INSERT, VK_OEM_MINUS, VK_OEM_PLUS,
        VK_SPACE,
    },
    WindowsAndMessaging::*,
};

pub unsafe fn run(
    options: &Options,
    window: &OwnedWindow,
    panel: &mut SettingsPanel,
    renderer: &mut Renderer,
) -> AppResult<()> {
    let hwnd = window.handle;
    let mut previous = Instant::now();
    let mut display_check = DisplayCheck::new();
    let mut fps = FpsCounter::new(previous);
    let mut playing = true;
    let mut camera = Camera::start(renderer.terrain_map().height_at(glam::Vec2::ZERO));
    let mut animation = Animation::new(f64::from(options.time));
    animation.set_day_minutes(9.75 * 60.0);
    let mut exposure = 0.0f32;
    let mut mode = RenderMode::default();
    let mut frame = 0;
    let capture_frame = u64::from(terrain::MAX_DEPTH + 2);
    loop {
        let mut msg = MSG::default();
        while PeekMessageW(&mut msg, None, 0, 0, PM_REMOVE).as_bool() {
            if msg.message == WM_QUIT {
                return Ok(());
            }
            if msg.message == WM_KEYDOWN {
                let key = msg.wParam.0 as u16;
                let panel_open = window.input.panel.is_open();
                let first_press = msg.lParam.0 & (1 << 30) == 0;
                if key == VK_F5.0 {
                    if first_press {
                        window.input.set_panel_open(hwnd, !panel_open);
                    }
                    continue;
                }
                if panel_open && panel.context.io().want_text_input() {
                    let _ = TranslateMessage(&msg);
                    DispatchMessageW(&msg);
                    continue;
                }
                if key == VK_ESCAPE.0 {
                    if first_press {
                        if panel_open {
                            window.input.set_panel_open(hwnd, false);
                        } else if !window.input.release_mouse(hwnd) {
                            DestroyWindow(hwnd)?;
                        }
                    }
                    continue;
                }
                if key == VK_SPACE.0 && first_press && !panel_open {
                    playing = !playing;
                }
                if key == VK_F1.0 {
                    if first_press {
                        mode = mode.next();
                    }
                    continue;
                }
                if key == VK_F3.0 || key == VK_F4.0 {
                    if first_press {
                        if key == VK_F3.0 {
                            animation.toggle_time_of_day();
                        } else {
                            animation.step_time_of_day();
                        }
                    }
                    continue;
                }
                if key == VK_INSERT.0 || key == VK_DELETE.0 {
                    if first_press {
                        renderer.adjust_grass_distance(key == VK_INSERT.0);
                    }
                    continue;
                }
                if key == VK_OEM_PLUS.0 {
                    exposure = (exposure + 0.25).min(4.0);
                }
                if key == VK_OEM_MINUS.0 {
                    exposure = (exposure - 0.25).max(-4.0);
                }
            }
            let _ = TranslateMessage(&msg);
            DispatchMessageW(&msg);
        }
        let Some(size) = visible_size(hwnd)? else {
            previous = Instant::now();
            fps = FpsCounter::new(previous);
            continue;
        };
        let now = Instant::now();
        renderer.refresh(hwnd, size[0], size[1], display_check.due(now))?;
        let seconds = now.duration_since(previous).as_secs_f64();
        let (movement, mouse, boost) = window.input.sample(hwnd);
        camera.update(movement, mouse, seconds.min(0.1) as f32, boost);
        camera.keep_above(&Floor::new(renderer.terrain_map()));
        if options.capture.is_none() {
            if playing {
                animation.advance(seconds);
            }
            animation.update_time_of_day(seconds);
        }
        previous = now;
        let capture = options
            .capture
            .as_deref()
            .filter(|_| frame == capture_frame);
        let dpi = GetDpiForWindow(hwnd);
        let fps_hud = if options.capture.is_none() {
            fps.shader_constants(dpi)
        } else {
            [0; 4]
        };
        let settings = panel.frame(
            &window.input.panel,
            [size[0] as f32, size[1] as f32, dpi.max(96) as f32 / 96.0],
            seconds as f32,
            &mut animation,
            &mut camera,
            renderer,
        );
        renderer.draw(
            &camera,
            animation,
            exposure,
            mode,
            capture,
            Hud {
                fps: fps_hud,
                settings,
            },
        )?;
        fps.frame_presented(Instant::now());
        if capture.is_some() {
            return Ok(());
        }
        if options.capture.is_none() {
            pace_frame(now, panel.max_fps());
        }
        frame += 1u64;
    }
}
