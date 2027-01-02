//! What the thread of the interface and the thread of the engine tell each other about a
//! window. The editor has one link for each of its windows.

use crate::editor::ui::{
    camera_mode::CameraMode,
    drop_asset::HeldAsset,
    form::{Event, Forms, Id},
    Side, Workspace,
};
use glam::{IVec2, Vec2};
use std::{
    collections::HashMap,
    sync::{
        atomic::{
            AtomicBool, AtomicI32, AtomicU64, AtomicU8,
            Ordering::{Acquire, Relaxed, Release},
        },
        mpsc::{self, Receiver, Sender},
        Arc, Mutex, MutexGuard, PoisonError,
    },
};
use windows::Win32::Foundation::HWND;

/// Where the panels are, as the interface has them.
#[derive(Clone, Default, PartialEq)]
pub struct Layouts {
    /// Of the main window, of the Asset Library and of the Tree Editor, as the interface
    /// writes them.
    pub panels: [Option<String>; 3],
}

/// A window that the interface opened beside that of the scene, for the engine to draw in.
pub struct OpenedWindow {
    pub side: Side,
    pub hwnd: HWND,
    pub link: Arc<Link>,
    pub commands: Receiver<Command>,
}

// A window handle is only a number, and Windows lets every thread of the process draw in
// the window.
unsafe impl Send for OpenedWindow {}

/// What the interface asks of the engine, in order.
pub enum Command {
    /// A message of the window that is for the view.
    Input(u32, usize, isize),
    /// The user did something to a control.
    Event(Event),
    /// The control that is being dragged or typed in, if there is one.
    Hold(Option<Id>),
    /// The asset that is dragged from the library over this window, if there is one.
    HoldAsset(Option<HeldAsset>),
    /// A window beside that of the scene was opened.
    OpenWindow(OpenedWindow),
    /// The panels were moved.
    Layouts(Layouts),
    /// The user wants to leave.
    Close,
}

/// What the interface shows of the engine's state.
#[derive(Clone, Default, PartialEq)]
pub struct Published {
    pub forms: Forms,
    /// The title of the main window; empty for the others, which keep their own.
    pub title: String,
    pub workspace: Workspace,
    pub playing: bool,
    /// How the camera of the scene moves.
    pub camera_mode: CameraMode,
    /// How many events were counted in the forms.
    pub seen: u64,
    /// How many times the layout of the panels was reset.
    pub layout_resets: u32,
    /// How many times each window beside that of the scene was asked for, by `Side`, in
    /// the main window.
    pub side_requests: [u32; 2],
    /// The same for the window of the profiler.
    pub profiler_requests: u32,
}

/// Places in the window, in physical pixels: left, top, right, bottom.
#[derive(Clone, Default, PartialEq)]
pub struct Places {
    /// `None` while the workspace shows no view.
    pub view: Option<[f32; 4]>,
    /// The room left for the patches of the panels.
    pub patches: HashMap<Id, [f32; 4]>,
}

pub struct Link {
    commands: Sender<Command>,
    events: AtomicU64,
    published: Mutex<Arc<Published>>,
    version: AtomicU64,
    places: Mutex<Places>,
    clipboard: Mutex<Option<String>>,
    /// The keys go to a text field, a menu or a dialog.
    pub typing: AtomicBool,
    /// The mouse buttons that went down over the view and are still held, one bit
    /// each.
    pub buttons: AtomicU8,
    /// The view was last told that the mouse is over it.
    pub mouse_over: AtomicBool,
    /// The cursor is held for mouse look.
    pub looking: AtomicBool,
    /// The bit in `buttons` of the button that holds it.
    pub look_button: AtomicU8,
    /// The game holds the mouse, whatever its buttons do.
    pub playing: AtomicBool,
    /// The mouse movement that the camera has not taken yet, in pixels.
    look: [AtomicI32; 2],
    /// The engine has drawn the window as it opens.
    ready: AtomicBool,
    finished: AtomicBool,
}

fn lock<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(PoisonError::into_inner)
}

impl Link {
    pub fn new() -> (Self, Receiver<Command>) {
        let (commands, receiver) = mpsc::channel();
        let link = Self {
            commands,
            events: AtomicU64::new(0),
            published: Mutex::default(),
            version: AtomicU64::new(0),
            places: Mutex::default(),
            clipboard: Mutex::default(),
            typing: AtomicBool::new(false),
            buttons: AtomicU8::new(0),
            mouse_over: AtomicBool::new(false),
            looking: AtomicBool::new(false),
            look_button: AtomicU8::new(0),
            playing: AtomicBool::new(false),
            look: Default::default(),
            ready: AtomicBool::new(false),
            finished: AtomicBool::new(false),
        };
        (link, receiver)
    }

    /// Does nothing once the engine has stopped.
    pub fn send(&self, command: Command) {
        let _ = self.commands.send(command);
    }

    pub fn input(&self, message: u32, w: usize, l: isize) {
        self.send(Command::Input(message, w, l));
    }

    /// Sends an event. `Published::seen` reaches the number that this returns once the
    /// forms answer to it.
    pub fn event(&self, event: Event) -> u64 {
        // One thread sends them all, in the order in which it counts them.
        let count = self.events.fetch_add(1, Relaxed) + 1;
        self.send(Command::Event(event));
        count
    }

    /// Changes whenever something else is published.
    pub fn version(&self) -> u64 {
        self.version.load(Acquire)
    }

    pub fn published(&self) -> Arc<Published> {
        lock(&self.published).clone()
    }

    pub fn publish(&self, published: Published) {
        let mut last = lock(&self.published);
        if **last != published {
            *last = Arc::new(published);
            self.version.fetch_add(1, Release);
        }
    }

    pub fn places(&self) -> Places {
        lock(&self.places).clone()
    }

    pub fn set_places(&self, places: Places) {
        *lock(&self.places) = places;
    }

    pub fn copy(&self, text: String) {
        *lock(&self.clipboard) = Some(text);
    }

    pub fn take_copied(&self) -> Option<String> {
        lock(&self.clipboard).take()
    }

    /// The window is built and can be shown.
    pub fn set_ready(&self) {
        self.ready.store(true, Release);
    }

    pub fn is_ready(&self) -> bool {
        self.ready.load(Acquire)
    }

    /// The engine has let go of the window.
    pub fn finish(&self) {
        self.finished.store(true, Release);
    }

    pub fn is_finished(&self) -> bool {
        self.finished.load(Acquire)
    }

    pub fn add_look(&self, moved: IVec2) {
        self.look[0].fetch_add(moved.x, Relaxed);
        self.look[1].fetch_add(moved.y, Relaxed);
    }

    /// The movement since the last call, while the cursor is held.
    pub fn take_look(&self) -> Option<Vec2> {
        let moved = IVec2::new(self.look[0].swap(0, Relaxed), self.look[1].swap(0, Relaxed));
        self.looking.load(Relaxed).then(|| moved.as_vec2())
    }
}
