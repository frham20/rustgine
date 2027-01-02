//! The profiler: what the frames of the editor spend their time and their memory on.
//! The engine records zones of the CPU (`cpu`) and of the GPU (`renderer/timing.rs`)
//! into a history of the last frames, which the window of the profiler and the MCP
//! server read. See `docs/PROFILER.md`. No Direct3D here.

mod cpu;
mod frame;
pub mod heap;
pub mod memory;
pub mod stats;
pub mod trace;

pub use cpu::{now, wait, zone};
pub use frame::{nest, Event, Frame, Span, Work, ENGINE};

use std::{
    collections::VecDeque,
    sync::{
        atomic::{AtomicBool, AtomicU32, AtomicU64, AtomicU8, Ordering::Relaxed},
        Arc, Mutex, MutexGuard, PoisonError,
    },
};

/// The frames that are kept.
pub const HISTORY: usize = 600;

/// Who asks for the frames to be recorded.
#[derive(Clone, Copy)]
pub enum Client {
    Window = 1,
    Mcp = 2,
}

static CLIENTS: AtomicU8 = AtomicU8::new(0);
static PAUSED: AtomicBool = AtomicBool::new(false);
/// A frame that takes more than this stops the recording, in microseconds; 0 for none.
static SPIKE: AtomicU32 = AtomicU32::new(0);
static BYPASS: AtomicU32 = AtomicU32::new(0);
/// Changes with the history.
static VERSION: AtomicU64 = AtomicU64::new(0);

struct State {
    frames: VecDeque<Arc<Frame>>,
    /// The number of the frame that runs, when it started and what the engine's thread
    /// had asked the heap for by then.
    number: u64,
    running: bool,
    start: u64,
    made: (u64, u64),
    events: Vec<Event>,
    /// What the GPU did in the frame that runs, when it is already known.
    gpu: Vec<Span>,
    /// The frame that stopped the recording.
    spike: Option<u64>,
}

static STATE: Mutex<State> = Mutex::new(State {
    frames: VecDeque::new(),
    number: 0,
    running: false,
    start: 0,
    made: (0, 0),
    events: Vec::new(),
    gpu: Vec::new(),
    spike: None,
});

fn state() -> MutexGuard<'static, State> {
    STATE.lock().unwrap_or_else(PoisonError::into_inner)
}

fn follow_recording() {
    cpu::set_recording(recording());
}

/// Starts or stops the recording for a client. What it turned off to try without comes
/// back when the window goes.
pub fn set_wanted(client: Client, wanted: bool) {
    let bit = client as u8;
    if wanted {
        CLIENTS.fetch_or(bit, Relaxed);
    } else {
        CLIENTS.fetch_and(!bit, Relaxed);
        if let Client::Window = client {
            BYPASS.store(0, Relaxed);
            PAUSED.store(false, Relaxed);
        }
    }
    follow_recording();
}

pub fn recording() -> bool {
    CLIENTS.load(Relaxed) != 0 && !PAUSED.load(Relaxed)
}

pub fn paused() -> bool {
    PAUSED.load(Relaxed)
}

pub fn set_paused(paused: bool) {
    PAUSED.store(paused, Relaxed);
    if !paused {
        state().spike = None;
    }
    follow_recording();
}

pub fn set_spike_ms(limit: Option<f32>) {
    SPIKE.store(limit.map_or(0, |ms| (ms * 1000.0) as u32), Relaxed);
}

pub fn spike_ms() -> Option<f32> {
    let limit = SPIKE.load(Relaxed);
    (limit > 0).then(|| limit as f32 / 1000.0)
}

/// The number of the frame that stopped the recording, if one did.
pub fn spike() -> Option<u64> {
    state().spike
}

/// The effects that the profiler turns off to measure what they cost.
#[derive(Clone, Copy, PartialEq, Eq)]
pub enum Bypass {
    Shadows,
    Grass,
    Clouds,
    GodRays,
    Lights,
    DepthOfField,
    Transparency,
    GroundDetails,
    HexTiles,
    Upscaling,
    Particles,
    Ocean,
}

impl Bypass {
    pub const ALL: [Self; 12] = [
        Self::Shadows,
        Self::Grass,
        Self::Clouds,
        Self::GodRays,
        Self::Lights,
        Self::DepthOfField,
        Self::Transparency,
        Self::GroundDetails,
        Self::HexTiles,
        Self::Upscaling,
        Self::Particles,
        Self::Ocean,
    ];

    pub fn name(self) -> &'static str {
        match self {
            Self::Shadows => "Shadows",
            Self::Grass => "Grass",
            Self::Clouds => "Clouds",
            Self::GodRays => "God rays",
            Self::Lights => "Lights of the entities",
            Self::DepthOfField => "Depth of field",
            Self::Transparency => "Transparency",
            Self::GroundDetails => "Ground details",
            Self::HexTiles => "Hex tiles",
            Self::Upscaling => "Upscaling",
            Self::Particles => "Particles",
            Self::Ocean => "Waves of the sea",
        }
    }

    /// Whether the effect is turned off.
    pub fn on(self) -> bool {
        BYPASS.load(Relaxed) & 1 << self as u32 != 0
    }

    pub fn set(self, off: bool) {
        if off {
            BYPASS.fetch_or(1 << self as u32, Relaxed);
        } else {
            BYPASS.fetch_and(!(1 << self as u32), Relaxed);
        }
    }
}

/// Ends the frame of the engine that runs, if one does, and starts the next.
pub fn next_frame() {
    end_frame();
    let mut state = state();
    state.number += 1;
    // A frame that began while nothing recorded has no zones, and is not kept.
    state.running = recording();
    state.start = now();
    state.made = heap::made_here();
    state.events.clear();
    state.gpu.clear();
}

/// Lets go of the frame that runs, which is not one to keep.
pub fn skip_frame() {
    state().running = false;
}

/// The number of the frame that runs.
pub fn frame_number() -> u64 {
    state().number
}

/// Says why the frame that runs takes its time.
pub fn event(title: &'static str, detail: impl FnOnce() -> String) {
    if recording() {
        let _tag = heap::tagged(heap::Tag::Profiler);
        let detail = detail();
        state().events.push(Event {
            title: title.into(),
            detail,
        });
    }
}

/// Keeps the zones of the frame that runs, while something records.
fn end_frame() {
    let _tag = heap::tagged(heap::Tag::Profiler);
    // Taken even when they are not kept, so that the next frame does not get them.
    let mut tracks = cpu::take();
    if !recording() || !state().running {
        return;
    }
    let made = heap::made_here();
    let end = now();
    let mut state = state();
    let start = state.start;
    // What ended before the frame is left over from a time when no frame took it.
    for track in &mut tracks {
        track.spans.retain(|span| span.end >= start);
    }
    tracks.retain(|track| !track.spans.is_empty());
    let number = state.number;
    let frame = Frame {
        number,
        start,
        end,
        tracks,
        gpu: Vec::new(),
        events: std::mem::take(&mut state.events),
        allocations: made.0 - state.made.0,
        allocated: made.1 - state.made.1,
    };
    if state.frames.len() == HISTORY {
        state.frames.pop_front();
    }
    state.frames.push_back(Arc::new(frame));
    VERSION.fetch_add(1, Relaxed);
    let gpu = std::mem::take(&mut state.gpu);
    drop(state);
    if !gpu.is_empty() {
        gpu_results(number, gpu);
    }
}

/// Gives a frame what the GPU did in it, which is mostly known some frames later.
pub fn gpu_results(number: u64, mut spans: Vec<Span>) {
    let _tag = heap::tagged(heap::Tag::Profiler);
    nest(&mut spans);
    let mut state = state();
    let mut frames = state.frames.iter_mut().rev();
    let Some(frame) = frames.find(|frame| frame.number == number) else {
        if state.running && state.number == number {
            state.gpu = spans;
        }
        return;
    };
    let frame = Arc::make_mut(frame);
    frame.gpu = spans;
    let worst = frame.gpu_ms().unwrap_or_default().max(frame.cpu_ms());
    VERSION.fetch_add(1, Relaxed);
    if recording() && spike_ms().is_some_and(|limit| worst > f64::from(limit)) {
        state.spike = Some(number);
        drop(state);
        PAUSED.store(true, Relaxed);
        follow_recording();
    }
}

pub fn version() -> u64 {
    VERSION.load(Relaxed)
}

/// The kept frames, the oldest first.
pub fn frames() -> Vec<Arc<Frame>> {
    state().frames.iter().cloned().collect()
}
