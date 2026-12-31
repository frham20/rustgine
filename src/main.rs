#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

mod airplane;
#[cfg(feature = "alloc-stats")]
mod alloc_stats;
mod atmosphere;
mod biomes;
mod cache;
mod camera;
mod capture;
mod cli;
mod clouds;
mod content;
mod display;
mod dof;
mod ecs;
mod editor;
mod fps;
mod gpu;
mod grass;
mod helicopter;
mod interface;
mod linear;
mod logic;
mod materials;
mod mcp;
mod models;
mod pipeline;
mod renderer;
mod rivers;
mod roads;
mod runtime;
mod scene;
mod splines;
mod terrain;
mod text_file;
mod textures;
mod trees;
mod upscale;
mod vehicle;
mod window;
mod window_input;

#[cfg(feature = "alloc-stats")]
#[global_allocator]
static ALLOCATOR: alloc_stats::Counting = alloc_stats::Counting;

use cli::Options;
use renderer::{Renderer, Surface};
use std::env;
use window::OwnedWindow;
use windows::{
    core::{w, PCWSTR},
    Win32::UI::WindowsAndMessaging::{MessageBoxW, ShowWindow, MB_ICONERROR, MB_OK, SW_SHOW},
};

/// The area that the fly-through draws in when its window opens, in pixels.
const CLIENT_SIZE: [i32; 2] = [1280, 720];

type AppResult<T> = Result<T, Box<dyn std::error::Error>>;

unsafe fn run(options: Options) -> AppResult<()> {
    if options.cook {
        return cook();
    }
    if !options.runtime {
        return match &options.capture {
            Some(path) => editor::capture(&options, path),
            None => editor::run(options),
        };
    }
    let window = OwnedWindow::create(options.capture.is_none(), CLIENT_SIZE)?;
    let mut renderer = Renderer::new(
        window.handle,
        window.client_size()?,
        options.warp,
        options.sdr || options.capture.is_some(),
        options.scene,
        Surface::Window,
    )?;
    if options.capture.is_none() {
        let _ = ShowWindow(window.handle, SW_SHOW);
    }
    runtime::run(&options, &window, &mut renderer)
}

/// Fills the cache with all that the content needs, and opens no window.
fn cook() -> AppResult<()> {
    let content = content::root().filter(|content| content.is_dir());
    let content = content.ok_or("There is no content folder.")?;
    let cache = cache::root().ok_or("There is no folder for the cache.")?;
    let report = cache::cook_all(&content, &cache);
    for failure in &report.failed {
        eprintln!("{failure}");
    }
    println!(
        "{} textures and models cooked, {} already in {}.",
        report.made,
        report.there,
        cache.display()
    );
    match report.failed.len() {
        0 => Ok(()),
        failed => Err(format!("{failed} could not be cooked.").into()),
    }
}

fn main() {
    let result = Options::parse().and_then(|options| unsafe { run(options) });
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
