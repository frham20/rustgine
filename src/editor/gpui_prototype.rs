//! A prototype of the editor whose interface is drawn by GPUI (`--gpui`), to judge
//! that library on the real scene. The engine draws on its own thread, in a layer
//! of the window under the interface, which leaves the view transparent. Nothing is
//! saved, neither the map nor the settings.

mod engine;
mod link;
mod panels;
mod view;
mod window;

use crate::{cli::Options, AppResult};
use gpui_kit::*;
use link::{Command, Link};
use std::{cell::RefCell, rc::Rc, sync::Arc};

/// The interface units of the window when it opens.
const WINDOW_SIZE: [f32; 2] = [1600.0, 1000.0];

/// Runs the prototype until its window closes.
pub fn run(options: &Options) -> AppResult<()> {
    if options.runtime || options.capture.is_some() {
        return Err("--gpui works neither with --runtime nor with --capture".into());
    }
    let settings = engine::Settings {
        warp: options.warp,
        sdr: options.sdr,
        scene: options.scene,
    };
    let failure = Rc::new(RefCell::new(None));
    let seen = failure.clone();
    gpui_kit::application()
        .with_assets(gpui_kit::assets::Assets)
        .run(move |cx| {
            gpui_kit::init(cx);
            component::Theme::change(component::ThemeMode::Dark, None, cx);
            cx.on_window_closed(|cx, _| cx.quit()).detach();
            let area = size(px(WINDOW_SIZE[0]), px(WINDOW_SIZE[1]));
            let options = WindowOptions {
                window_bounds: Some(WindowBounds::Windowed(Bounds::centered(None, area, cx))),
                titlebar: Some(TitlebarOptions {
                    title: Some("Rustgine  |  GPUI prototype".into()),
                    ..Default::default()
                }),
                // The scene is under the interface.
                window_background: WindowBackgroundAppearance::Transparent,
                ..Default::default()
            };
            let opened = cx.open_window(options, move |window, cx| open(settings, window, cx));
            cx.spawn(async move |cx| {
                if let Err(error) = opened.await {
                    *failure.borrow_mut() = Some(error.to_string());
                    cx.update(|cx| cx.quit());
                }
            })
            .detach();
        });
    let failed = seen.borrow_mut().take();
    failed.map_or(Ok(()), |error| Err(error.into()))
}

/// Starts the engine in the new window, and builds its interface.
fn open(settings: engine::Settings, window: &mut Window, cx: &mut App) -> Entity<base::Root> {
    let (link, commands) = Link::new();
    let link = Arc::new(link);
    let engine = window::handle(window).map(|hwnd| {
        // The hook goes first, so that the engine misses no message.
        if let Err(error) = unsafe { window::hook(hwnd, link.clone()) } {
            link.fail(error.to_string());
        }
        engine::start(hwnd, settings, commands, link.clone())
    });
    if engine.is_none() {
        link.fail("The window has no handle.".into());
    }
    let engine = RefCell::new(engine);
    let closing = link.clone();
    window.on_window_should_close(cx, move |_, _| {
        // The engine lets go of the window before it is destroyed.
        closing.send(Command::Quit);
        if let Some(engine) = engine.take() {
            let _ = engine.join();
        }
        true
    });
    let view = cx.new(|cx| panels::Editor::new(link, window, cx));
    // The root would otherwise paint the background of the theme over the scene.
    cx.new(|cx| base::Root::new(view, window, cx).bg(transparent_black()))
}
