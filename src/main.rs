#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

#[cfg(feature = "alloc-stats")]
mod alloc_stats;
mod atmosphere;
mod biomes;
mod camera;
mod capture;
mod cli;
mod clouds;
mod display;
mod ecs;
mod editor;
mod fps;
mod gpu;
mod grass;
mod interface;
mod models;
mod pipeline;
mod player;
mod renderer;
mod runtime;
mod scene;
mod terrain;
mod trees;
mod window;
mod window_input;

#[cfg(feature = "alloc-stats")]
#[global_allocator]
static ALLOCATOR: alloc_stats::Counting = alloc_stats::Counting;

use cli::Options;
use interface::Interface;
use renderer::{Renderer, Surface};
use std::env;
use window::OwnedWindow;
use windows::{
    core::{w, PCWSTR},
    Win32::UI::WindowsAndMessaging::{MessageBoxW, ShowWindow, MB_ICONERROR, MB_OK, SW_SHOW},
};

/// The area to draw in when the window opens, in pixels.
const RUNTIME_CLIENT_SIZE: [i32; 2] = [1280, 720];
const EDITOR_CLIENT_SIZE: [i32; 2] = [1920, 1200];

type AppResult<T> = Result<T, Box<dyn std::error::Error>>;

unsafe fn run(options: &Options) -> AppResult<()> {
    if options.gpui {
        return editor::run_gpui(options);
    }
    let window = OwnedWindow::create(
        options.capture.is_none(),
        if options.runtime {
            RUNTIME_CLIENT_SIZE
        } else {
            EDITOR_CLIENT_SIZE
        },
    )?;
    let mut interface = Interface::new();
    let mut renderer = Renderer::new(
        window.handle,
        window.client_size()?,
        options.warp,
        options.sdr || options.capture.is_some(),
        options.scene,
        Surface::Window,
        &mut interface.context,
    )?;
    if options.capture.is_none() {
        let _ = ShowWindow(window.handle, SW_SHOW);
    }
    if options.runtime {
        runtime::run(options, &window, &mut renderer)
    } else {
        editor::run(
            window.handle,
            &window.input,
            &mut interface,
            &mut renderer,
            options.capture.as_deref(),
        )
    }
}

fn main() {
    let result = Options::parse().and_then(|options| unsafe { run(&options) });
    if let Err(error) = result {
        eprintln!("Rustgine: {error}");
        // Explorer-launched release builds may have no console.
        if !cfg!(debug_assertions) && env::args_os().len() == 1 {
            let text: Vec<u16> = error.to_string().encode_utf16().chain(Some(0)).collect();
            unsafe {
                MessageBoxW(
                    None,
                    PCWSTR(text.as_ptr()),
                    w!("Rustgine"),
                    MB_ICONERROR | MB_OK,
                );
            }
        }
        std::process::exit(1);
    }
}
