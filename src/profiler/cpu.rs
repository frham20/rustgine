//! The zones of the CPU. A zone is a value that lives as long as what it measures:
//! `let _zone = profiler::zone("Panels");`. While nothing records, it costs the test
//! of a flag.

use super::{
    frame::{Span, Track, ENGINE},
    heap,
};
use std::{
    cell::OnceCell,
    sync::{
        atomic::{AtomicBool, AtomicU32, Ordering::Relaxed},
        Arc, LazyLock, Mutex, MutexGuard, PoisonError,
    },
    time::Instant,
};

/// Zones that a thread keeps while no frame takes them, at most.
const MOST_WAITING: usize = 4096;

static RECORDING: AtomicBool = AtomicBool::new(false);
static EPOCH: LazyLock<Instant> = LazyLock::new(Instant::now);
static LOGS: Mutex<Vec<Arc<Log>>> = Mutex::new(Vec::new());
static UNNAMED: AtomicU32 = AtomicU32::new(0);

/// The zones that a thread has closed since the last frame.
struct Log {
    name: String,
    spans: Mutex<Vec<Span>>,
}

thread_local! {
    static LOG: OnceCell<Arc<Log>> = const { OnceCell::new() };
}

fn lock<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(PoisonError::into_inner)
}

/// The time on the clock of the profiler, in nanoseconds.
pub fn now() -> u64 {
    EPOCH.elapsed().as_nanos() as u64
}

pub(super) fn set_recording(recording: bool) {
    RECORDING.store(recording, Relaxed);
}

fn thread_name() -> String {
    if let Some(worker) = rayon::current_thread_index() {
        return format!("Worker {}", worker + 1);
    }
    match std::thread::current().name() {
        Some("main") => "Interface".into(),
        Some(name) => name.into(),
        None => format!("Thread {}", UNNAMED.fetch_add(1, Relaxed) + 1),
    }
}

/// Adds a closed span to the log of this thread.
fn push(span: Span) {
    // A thread that ends has no log left to add to.
    let _ = LOG.try_with(|log| {
        let log = log.get_or_init(|| {
            let _tag = heap::tagged(heap::Tag::Profiler);
            let log = Arc::new(Log {
                name: thread_name(),
                spans: Mutex::default(),
            });
            lock(&LOGS).push(log.clone());
            log
        });
        let _tag = heap::tagged(heap::Tag::Profiler);
        let mut spans = lock(&log.spans);
        if spans.len() < MOST_WAITING {
            spans.push(span);
        }
    });
}

#[must_use = "the zone ends as soon as it is dropped"]
pub struct Zone(Option<Open>);

struct Open {
    name: &'static str,
    start: u64,
    allocations: u64,
    wait: bool,
}

fn open(name: &'static str, wait: bool) -> Zone {
    Zone(RECORDING.load(Relaxed).then(|| Open {
        name,
        start: now(),
        allocations: heap::made_here().0,
        wait,
    }))
}

/// Measures what the thread does until the zone goes.
pub fn zone(name: &'static str) -> Zone {
    open(name, false)
}

/// The same for what the thread only waits for.
pub fn wait(name: &'static str) -> Zone {
    open(name, true)
}

impl Drop for Zone {
    fn drop(&mut self) {
        if let Some(open) = self.0.take() {
            let allocations = heap::made_here().0 - open.allocations;
            push(Span {
                allocations: allocations.min(u64::from(u32::MAX)) as u32,
                wait: open.wait,
                ..Span::new(open.name, open.start, now())
            });
        }
    }
}

/// Takes the zones that the threads have closed: the engine first, then the interface,
/// then the others by name.
pub(super) fn take() -> Vec<Track> {
    let mut logs = lock(&LOGS);
    let mut tracks: Vec<Track> = Vec::new();
    for log in logs.iter() {
        let mut waiting = lock(&log.spans);
        if waiting.is_empty() {
            continue;
        }
        // The history keeps these. The next frame has as many, near enough, so it gets
        // the room for them at once.
        let room = Vec::with_capacity(waiting.len());
        let spans = std::mem::replace(&mut *waiting, room);
        drop(waiting);
        match tracks.iter_mut().find(|track| track.name == log.name) {
            Some(track) => track.spans.extend(spans),
            None => tracks.push(Track {
                name: log.name.clone(),
                spans,
            }),
        }
    }
    // A log that only this list holds belongs to a thread that has ended.
    logs.retain(|log| Arc::strong_count(log) > 1);
    let rank = |name: &str| match name {
        ENGINE => 0,
        "Interface" => 1,
        _ => 2,
    };
    // By length first, so that "Worker 10" comes after "Worker 9".
    tracks.sort_by(|a, b| {
        (rank(&a.name), a.name.len(), &a.name).cmp(&(rank(&b.name), b.name.len(), &b.name))
    });
    for track in &mut tracks {
        super::frame::nest(&mut track.spans);
    }
    tracks
}
