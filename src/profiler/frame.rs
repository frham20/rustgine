//! What is kept of a frame: the zones of each thread and of the GPU on one clock, and
//! what happened in it.

use std::borrow::Cow;

/// What the pipeline of the GPU did in a zone.
#[derive(Clone, Copy, Default)]
pub struct Work {
    /// The draws and dispatches that were recorded.
    pub draws: u32,
    pub triangles: u64,
    pub pixels: u64,
    pub compute: u64,
}

/// A stretch of time under a name. Times are in nanoseconds since the profiler's clock
/// started.
#[derive(Clone)]
pub struct Span {
    pub name: Cow<'static, str>,
    pub start: u64,
    pub end: u64,
    /// How many zones of the same track it is inside.
    pub depth: u8,
    /// The thread waited here: for the GPU, the frame cap or the screen.
    pub wait: bool,
    /// The blocks of memory that the thread asked for in it.
    pub allocations: u32,
    /// Only for the zones of the GPU whose work is counted.
    pub work: Option<Work>,
}

impl Span {
    pub fn new(name: impl Into<Cow<'static, str>>, start: u64, end: u64) -> Self {
        Self {
            name: name.into(),
            start,
            end,
            depth: 0,
            wait: false,
            allocations: 0,
            work: None,
        }
    }

    pub fn ms(&self) -> f64 {
        milliseconds(self.end.saturating_sub(self.start))
    }
}

pub fn milliseconds(nanoseconds: u64) -> f64 {
    nanoseconds as f64 / 1e6
}

/// Puts the spans of a track in the order in which they start, the outer ones first,
/// and gives each its depth.
pub fn nest(spans: &mut [Span]) {
    spans.sort_by(|a, b| a.start.cmp(&b.start).then(b.end.cmp(&a.end)));
    let mut open: Vec<u64> = Vec::new();
    for span in spans {
        while open.last().is_some_and(|&end| end <= span.start) {
            open.pop();
        }
        span.depth = open.len().min(usize::from(u8::MAX)) as u8;
        open.push(span.end);
    }
}

/// The zones of a thread.
#[derive(Clone)]
pub struct Track {
    pub name: String,
    pub spans: Vec<Span>,
}

/// Something that explains the time of a frame.
#[derive(Clone)]
pub struct Event {
    pub title: Cow<'static, str>,
    pub detail: String,
}

#[derive(Clone, Default)]
pub struct Frame {
    pub number: u64,
    pub start: u64,
    pub end: u64,
    /// The thread of the engine comes first.
    pub tracks: Vec<Track>,
    /// Empty until the GPU has done with the frame.
    pub gpu: Vec<Span>,
    pub events: Vec<Event>,
    /// The blocks of memory that the engine's thread asked for during it, and their
    /// bytes.
    pub allocations: u64,
    pub allocated: u64,
}

/// The name of the track of the engine.
pub const ENGINE: &str = "Engine";

impl Frame {
    /// From its start to that of the next.
    pub fn ms(&self) -> f64 {
        milliseconds(self.end.saturating_sub(self.start))
    }

    /// What the GPU took, once it is known.
    pub fn gpu_ms(&self) -> Option<f64> {
        let outer = self.gpu.iter().filter(|span| span.depth == 0);
        (!self.gpu.is_empty()).then(|| outer.map(Span::ms).sum())
    }

    pub fn engine(&self) -> &[Span] {
        let track = self.tracks.iter().find(|track| track.name == ENGINE);
        track.map_or(&[], |track| &track.spans)
    }

    /// The time that the thread of the engine worked, without its waits.
    pub fn cpu_ms(&self) -> f64 {
        let spans = self.engine();
        let outer = spans.iter().filter(|span| span.depth == 0);
        let waits = spans.iter().filter(|span| span.wait);
        (outer.map(Span::ms).sum::<f64>() - waits.map(Span::ms).sum::<f64>()).max(0.0)
    }
}
