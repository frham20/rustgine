//! The command line.

use crate::{grass::GrassPath, scene::SceneOptions, AppResult};
use std::{env, path::PathBuf};

#[derive(Default)]
pub struct Options {
    /// Runs the fly-through demo instead of the editor.
    pub runtime: bool,
    /// Runs the prototype of the editor whose interface is drawn by GPUI.
    pub gpui: bool,
    pub warp: bool,
    pub sdr: bool,
    pub capture: Option<PathBuf>,
    pub time: f32,
    pub scene: SceneOptions,
}

impl Options {
    pub fn parse() -> AppResult<Self> {
        let mut options = Self::default();
        let mut args = env::args_os().skip(1);
        while let Some(arg) = args.next() {
            match arg.to_str() {
                Some("--runtime") => options.runtime = true,
                Some("--editor") => options.runtime = false,
                Some("--gpui") => options.gpui = true,
                Some("--warp") => options.warp = true,
                Some("--sdr") => options.sdr = true,
                Some("--terrain") => {} // Compatibility alias for the default world.
                Some("--grass-path") => {
                    options.scene.grass_path =
                        match args.next().as_deref().and_then(std::ffi::OsStr::to_str) {
                            Some("auto") => GrassPath::Auto,
                            Some("mesh") => GrassPath::Mesh,
                            Some("instanced") => GrassPath::Instanced,
                            Some("off") => GrassPath::Off,
                            _ => {
                                return Err(
                                    "--grass-path expects auto, mesh, instanced, or off".into()
                                )
                            }
                        };
                }
                Some("--grass-full-density") => options.scene.grass_full_density = true,
                Some("--capture") => {
                    options.capture = Some(
                        args.next()
                            .ok_or("--capture requires a PPM file path")?
                            .into(),
                    )
                }
                Some("--time") => {
                    options.time = args
                        .next()
                        .ok_or("--time requires seconds")?
                        .to_string_lossy()
                        .parse()?;
                    if !options.time.is_finite() {
                        return Err("--time requires a finite number".into());
                    }
                }
                Some("--help" | "-h") => {
                    println!("rustgine [--runtime] [--gpui] [--warp] [--sdr] [--capture FILE.ppm] [--time SECONDS]\n         [--grass-path auto|mesh|instanced|off] [--grass-full-density]\nThe terrain editor opens by default. --gpui opens the prototype of its interface with GPUI. --runtime starts the fly-through, and the rest of this text is about it.\nIt starts over the flat default map, 1 km across, in the sea.\nWASD flies at 50 km/h. Hold Shift for 100 km/h. Click the scene for mouse look.\nF1 cycles Normal, Wireframe Overlay, and Wireframe Only.\nF3 toggles time-of-day animation at two minutes per second. F4 steps forward 15 minutes.\nInsert increases grass distance. Delete decreases it.\nEsc releases the mouse, then closes the window. Space pauses the animation. + and - adjust exposure.");
                    std::process::exit(0);
                }
                _ => return Err(format!("Unknown argument {}", arg.to_string_lossy()).into()),
            }
        }
        Ok(options)
    }
}
