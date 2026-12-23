//! What the thread of the interface and the thread of the engine tell each other.

use crate::{ecs::id::EntityId, editor::tools::brush::BrushTool, renderer::RenderMode};
use glam::{IVec2, Vec2};
use std::sync::{
    atomic::{AtomicBool, AtomicI32, AtomicU8, Ordering::Relaxed},
    mpsc::{self, Receiver, Sender},
    Mutex, MutexGuard, PoisonError,
};

/// What the interface asks of the engine, in order.
pub enum Command {
    /// A message of the window that is for the view.
    Input(u32, usize, isize),
    Tool(Option<BrushTool>),
    Radius(f32),
    Strength(f32),
    Falloff(f32),
    /// The time of day, in minutes.
    Time(f32),
    Mode(RenderMode),
    MaxFps(u32),
    Undo,
    Redo,
    AddLight,
    Select(EntityId),
    Rename(EntityId, String),
    Quit,
}

/// What the interface shows of the engine's state.
#[derive(Clone, Default, PartialEq)]
pub struct Snapshot {
    /// The first frame has been presented.
    pub running: bool,
    pub fps: u32,
    pub hdr: bool,
    pub view_size: [u32; 2],
    pub speed_kmh: f32,
    pub tool: Option<BrushTool>,
    pub radius_m: f32,
    pub strength: f32,
    pub falloff: f32,
    pub day_minutes: f32,
    pub mode: RenderMode,
    pub max_fps: u32,
    pub can_undo: bool,
    pub can_redo: bool,
    pub entities: Vec<(EntityId, String)>,
    pub selected: Option<EntityId>,
    /// Why the engine stopped, or refused something.
    pub error: Option<String>,
}

/// The rectangle of the view in the window, in physical pixels: left, top, right,
/// bottom.
pub type ViewRect = [f32; 4];

pub struct Link {
    commands: Sender<Command>,
    snapshot: Mutex<Snapshot>,
    view: Mutex<ViewRect>,
    /// The keys go to the view.
    pub view_focused: AtomicBool,
    /// The mouse buttons that went down over the view and are still held, one bit
    /// each.
    pub buttons: AtomicU8,
    /// The view was last told that the mouse is over it.
    pub mouse_over: AtomicBool,
    /// The cursor is held for mouse look.
    pub looking: AtomicBool,
    /// The mouse movement that the camera has not taken yet, in pixels.
    look: [AtomicI32; 2],
}

fn lock<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(PoisonError::into_inner)
}

impl Link {
    pub fn new() -> (Self, Receiver<Command>) {
        let (commands, receiver) = mpsc::channel();
        let link = Self {
            commands,
            snapshot: Mutex::default(),
            view: Mutex::default(),
            view_focused: AtomicBool::new(false),
            buttons: AtomicU8::new(0),
            mouse_over: AtomicBool::new(false),
            looking: AtomicBool::new(false),
            look: Default::default(),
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

    pub fn snapshot(&self) -> Snapshot {
        lock(&self.snapshot).clone()
    }

    pub fn publish(&self, snapshot: Snapshot) {
        *lock(&self.snapshot) = snapshot;
    }

    pub fn fail(&self, error: String) {
        eprintln!("Rustgine: {error}");
        lock(&self.snapshot).error = Some(error);
    }

    pub fn view(&self) -> ViewRect {
        *lock(&self.view)
    }

    pub fn set_view(&self, rect: ViewRect) {
        *lock(&self.view) = rect;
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
