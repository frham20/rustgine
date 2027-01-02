//! The windows of the editor: that of the scene, the Asset Library and the Tree Editor.
//! GPUI draws the
//! panels, on the main thread, from the forms that the engine publishes (`ui::form`), and
//! sends back what the user does to them. The engine draws the views on a thread of its own
//! (`app`), in a layer of each window under the interface, which leaves them transparent.
//!
//! Each window has its own link to the engine. The library is closed and opened again while
//! the editor runs; closing the main window ends them both.

mod docks;
mod editor;
mod form_view;
mod help;
mod link;
mod menus;
mod profiler;
mod splash;
mod view;
mod window;

pub use link::{Command, Layouts, Link, OpenedWindow, Places, Published};

use super::{app, measure::Measure, persist::Persist, ui::Side};
use crate::{
    cli::Options,
    renderer::{Renderer, Surface},
    window::OwnedWindow,
    AppResult,
};
use editor::{Editor, MainWindow, SideWindow};
use gpui_kit::*;
use splash::Splash;
use std::{
    cell::RefCell,
    path::Path,
    rc::Rc,
    sync::{Arc, Mutex, PoisonError},
    thread::JoinHandle,
};
use windows::Win32::{
    Foundation::{HWND, RECT},
    UI::WindowsAndMessaging::{
        DispatchMessageW, GetClientRect, PeekMessageW, TranslateMessage, MSG, PM_REMOVE,
    },
};

/// The interface units of the window when it opens.
const WINDOW_SIZE: [f32; 2] = [1600.0, 1000.0];
/// Of the Asset Library and of the Tree Editor.
const SIDE_SIZE: [f32; 2] = [1200.0, 800.0];
const PROFILER_SIZE: [f32; 2] = [1280.0, 860.0];
/// The pixels of a capture.
const CAPTURE_SIZE: [i32; 2] = [1920, 1200];

/// Why the engine stopped, if it did not finish as it was asked to.
type Failure = Arc<Mutex<Option<String>>>;

fn fail(failure: &Failure, error: String) {
    *failure.lock().unwrap_or_else(PoisonError::into_inner) = Some(error);
}

/// Runs the editor until its window closes.
pub fn run(options: Options) -> AppResult<()> {
    let failure = Failure::default();
    let seen = failure.clone();
    // Before anything that takes time. A measurement keeps its window in sight.
    let splash = (!Measure::is_asked()).then(Splash::show);
    gpui_kit::application()
        .with_assets(gpui_kit::assets::AllAssets)
        .run(move |cx| {
            gpui_kit::init(cx);
            component::Theme::change(component::ThemeMode::Dark, None, cx);
            let looks = window_options("Rustgine  |  Terrain editor", WINDOW_SIZE, cx);
            let opened = cx.open_window(looks, {
                let failure = failure.clone();
                move |window, cx| open(options, splash, failure, window, cx)
            });
            cx.spawn(async move |cx| {
                if let Err(error) = opened.await {
                    fail(&failure, error.to_string());
                    cx.update(|cx| cx.quit());
                }
            })
            .detach();
        });
    let failed = seen.lock().unwrap_or_else(PoisonError::into_inner).take();
    failed.map_or(Ok(()), |error| Err(error.into()))
}

fn window_options(title: &'static str, [width, height]: [f32; 2], cx: &App) -> WindowOptions {
    let area = size(px(width), px(height));
    WindowOptions {
        window_bounds: Some(WindowBounds::Windowed(Bounds::centered(None, area, cx))),
        titlebar: Some(TitlebarOptions {
            title: Some(title.into()),
            ..Default::default()
        }),
        // The views are under the interface.
        window_background: WindowBackgroundAppearance::Transparent,
        ..Default::default()
    }
}

/// Opens a window beside that of the scene, and hands it to the engine of the main one.
fn open_side(
    side: Side,
    main: MainWindow,
    cx: &mut App,
) -> Task<gpui_kit::Result<WindowHandle<base::Root>>> {
    let title = match side {
        Side::Library => "Rustgine  |  Asset Library",
        Side::Trees => "Rustgine  |  Tree Editor",
    };
    let looks = window_options(title, SIDE_SIZE, cx);
    cx.open_window(looks, move |window, cx| {
        let (link, commands) = Link::new();
        let link = Arc::new(link);
        let hwnd = window::handle(window).unwrap_or_default();
        // The hook goes first, so that the engine misses no message.
        match unsafe { window::hook(hwnd, link.clone()) } {
            Ok(()) => main.link.send(Command::OpenWindow(OpenedWindow {
                side,
                hwnd,
                link: link.clone(),
                commands,
            })),
            Err(error) => {
                eprintln!("The {} could not open: {error}", side.name());
                link.finish();
            }
        }
        main.sides.borrow_mut()[side as usize] = Some(SideWindow {
            hwnd,
            link: link.clone(),
        });
        close_through(&link, window, cx);
        let view = cx.new(|cx| Editor::side(side, main, hwnd, link, window, cx));
        cx.new(|cx| base::Root::new(view, window, cx).bg(transparent_black()))
    })
}

/// Opens the window of the profiler on a tab. The engine does not draw in it.
fn open_profiler(
    tab: profiler::Tab,
    cx: &mut App,
) -> Task<gpui_kit::Result<WindowHandle<base::Root>>> {
    let looks = WindowOptions {
        window_background: WindowBackgroundAppearance::Opaque,
        ..window_options("Rustgine  |  Profiler", PROFILER_SIZE, cx)
    };
    cx.open_window(looks, move |window, cx| {
        let view = cx.new(|cx| profiler::Profiler::new(tab, window, cx));
        cx.new(|cx| base::Root::new(view, window, cx))
    })
}

/// Has the engine close the window: it asks about the changes that are not saved, and lets
/// go of the window before it is destroyed.
fn close_through(link: &Arc<Link>, window: &Window, cx: &App) {
    let link = link.clone();
    window.on_window_should_close(cx, move |_, _| {
        link.send(Command::Close);
        false
    });
}

/// Starts the engine in the new window, and builds its interface.
fn open(
    options: Options,
    splash: Option<Splash>,
    failure: Failure,
    window: &mut Window,
    cx: &mut App,
) -> Entity<base::Root> {
    let (link, commands) = Link::new();
    let link = Arc::new(link);
    // A measurement does not depend on what the user chose.
    let persist = Persist::open(!Measure::is_asked());
    let layouts = persist
        .as_ref()
        .map(|persist| persist.layouts.clone())
        .unwrap_or_default();
    // The other windows do not outlive the main one.
    let main = window.window_handle().window_id();
    cx.on_window_closed(move |cx, closed| {
        if closed == main {
            cx.quit();
        }
    })
    .detach();
    let handle = window::handle(window);
    // The window shows once it is built, behind the splash screen as that one fades.
    if let Some(hwnd) = handle.filter(|_| splash.is_some()) {
        unsafe { splash::cloak(hwnd, true) };
    }
    let engine = handle
        .ok_or_else(|| "The window has no handle.".to_owned())
        .and_then(|hwnd| {
            // The hook goes first, so that the engine misses no message.
            unsafe { window::hook(hwnd, link.clone()) }.map_err(|error| error.to_string())?;
            Ok(start(
                hwnd,
                options,
                persist,
                commands,
                link.clone(),
                failure.clone(),
            ))
        })
        .map_err(|error| {
            fail(&failure, error);
            link.finish();
        })
        .ok();
    close_through(&link, window, cx);
    let main = MainWindow {
        hwnd: handle.unwrap_or_default(),
        link,
        layouts: Rc::new(RefCell::new(layouts)),
        sides: Rc::default(),
    };
    let view = cx.new(|cx| Editor::new(main, engine, splash, window, cx));
    // The root would otherwise paint the background of the theme over the views.
    cx.new(|cx| base::Root::new(view, window, cx).bg(transparent_black()))
}

/// Runs the engine in `hwnd`, which has to outlive the thread.
fn start(
    hwnd: HWND,
    options: Options,
    persist: Option<Persist>,
    commands: std::sync::mpsc::Receiver<Command>,
    link: Arc<Link>,
    failure: Failure,
) -> JoinHandle<()> {
    // A window handle is only a number, and Windows lets every thread of the process
    // draw in the window.
    let window = hwnd.0 as usize;
    let engine = move || {
        let hwnd = HWND(window as *mut _);
        let run = || -> AppResult<()> {
            unsafe {
                let mut renderer = Renderer::new(
                    hwnd,
                    client_size(hwnd)?.map(|side| side.max(1)),
                    options.warp,
                    options.sdr,
                    options.scene,
                    Surface::UnderInterface,
                )?;
                let host = app::Host {
                    hwnd,
                    link: link.clone(),
                    commands,
                    persist,
                    capture: None,
                    before_frame: &mut || {},
                };
                app::run(host, &mut renderer)
            }
        };
        // The interface would otherwise wait for ever.
        let ended = std::panic::catch_unwind(std::panic::AssertUnwindSafe(run));
        match ended {
            Ok(Ok(())) => {}
            Ok(Err(error)) => fail(&failure, error.to_string()),
            Err(_) => fail(&failure, "The engine stopped on an internal error.".into()),
        }
        link.finish();
    };
    std::thread::Builder::new()
        .name(crate::profiler::ENGINE.into())
        .spawn(engine)
        .expect("a thread for the engine")
}

unsafe fn client_size(hwnd: HWND) -> windows::core::Result<[u32; 2]> {
    let mut rect = RECT::default();
    GetClientRect(hwnd, &mut rect)?;
    Ok([rect.right as u32, rect.bottom as u32])
}

/// Saves a picture of the view as the editor opens, without its interface.
pub unsafe fn capture(options: &Options, path: &Path) -> AppResult<()> {
    let window = OwnedWindow::create(false, CAPTURE_SIZE)?;
    let hwnd = window.handle;
    let size = client_size(hwnd)?;
    let mut renderer = Renderer::new(
        hwnd,
        size,
        options.warp,
        true,
        options.scene,
        Surface::Window,
    )?;
    let (link, commands) = Link::new();
    let link = Arc::new(link);
    link.set_places(Places {
        view: Some([0.0, 0.0, size[0] as f32, size[1] as f32]),
        ..Default::default()
    });
    let host = app::Host {
        hwnd,
        link,
        commands,
        persist: None,
        capture: Some(path),
        before_frame: &mut || {
            let mut message = MSG::default();
            while PeekMessageW(&mut message, None, 0, 0, PM_REMOVE).as_bool() {
                let _ = TranslateMessage(&message);
                DispatchMessageW(&message);
            }
        },
    };
    app::run(host, &mut renderer)
}

/// What the parts of the interface share.
pub struct Shared {
    link: Arc<Link>,
    published: RefCell<Arc<Published>>,
    /// Where the patches are, as this frame lays them out.
    places: RefCell<Places>,
}

impl Shared {
    fn new(link: Arc<Link>) -> Rc<Self> {
        Rc::new(Self {
            published: RefCell::new(link.published()),
            places: RefCell::default(),
            link,
        })
    }

    fn published(&self) -> Arc<Published> {
        self.published.borrow().clone()
    }
}

/// `bounds` in physical pixels.
fn pixel_rect(bounds: Bounds<Pixels>, window: &Window) -> [f32; 4] {
    let scale = window.scale_factor();
    [bounds.left(), bounds.top(), bounds.right(), bounds.bottom()]
        .map(|edge| f32::from(edge) * scale)
}
