//! The heap of the process, counted by what asks for it. Every block carries the tag
//! that was current on its thread when it was made, in a small header before it, so
//! that its release is taken from the same count.

use std::{
    alloc::{GlobalAlloc, Layout, System},
    cell::Cell,
    sync::atomic::{AtomicU64, Ordering::Relaxed},
};

/// What a block is counted under.
#[derive(Clone, Copy, PartialEq, Eq)]
#[repr(u8)]
pub enum Tag {
    Other,
    Terrain,
    Water,
    History,
    Models,
    Textures,
    Scenery,
    Renderer,
    Interface,
    Profiler,
}

impl Tag {
    pub const ALL: [Self; 10] = [
        Self::Terrain,
        Self::Water,
        Self::History,
        Self::Models,
        Self::Textures,
        Self::Scenery,
        Self::Renderer,
        Self::Interface,
        Self::Profiler,
        Self::Other,
    ];

    pub fn name(self) -> &'static str {
        match self {
            Self::Other => "Other",
            Self::Terrain => "Terrain map",
            Self::Water => "Water and hydrology",
            Self::History => "Undo history",
            Self::Models => "Models and import",
            Self::Textures => "Textures and materials",
            Self::Scenery => "Vista, forest, biomes",
            Self::Renderer => "Renderer",
            Self::Interface => "Interface",
            Self::Profiler => "Profiler",
        }
    }
}

const TAGS: usize = Tag::ALL.len();
/// The room before a block, which keeps the alignment of one that asks for no more.
const HEADER: usize = 16;

static LIVE_BYTES: [AtomicU64; TAGS] = [const { AtomicU64::new(0) }; TAGS];
static LIVE_BLOCKS: [AtomicU64; TAGS] = [const { AtomicU64::new(0) }; TAGS];
static MADE: AtomicU64 = AtomicU64::new(0);
static MADE_BYTES: AtomicU64 = AtomicU64::new(0);

thread_local! {
    // Neither has a destructor, so the allocator can reach them at any time.
    static CURRENT: Cell<u8> = const { Cell::new(Tag::Other as u8) };
    static MADE_HERE: Cell<(u64, u64)> = const { Cell::new((0, 0)) };
}

/// Puts back the tag that was current before, when it goes.
pub struct Scope(u8);

/// Counts what this thread asks for under `tag`, until the scope goes.
pub fn tagged(tag: Tag) -> Scope {
    Scope(CURRENT.replace(tag as u8))
}

impl Drop for Scope {
    fn drop(&mut self) {
        CURRENT.set(self.0);
    }
}

/// What is held under a tag now.
#[derive(Clone, Copy, Default)]
pub struct Held {
    pub bytes: u64,
    pub blocks: u64,
}

pub fn held(tag: Tag) -> Held {
    Held {
        bytes: LIVE_BYTES[tag as usize].load(Relaxed),
        blocks: LIVE_BLOCKS[tag as usize].load(Relaxed),
    }
}

/// The blocks that were asked for so far, by all threads, and their sizes added up.
pub fn made() -> (u64, u64) {
    (MADE.load(Relaxed), MADE_BYTES.load(Relaxed))
}

/// The same for this thread alone, without what the profiler asks for to keep its
/// history, so that the frames show what they would do with nothing recording.
pub fn made_here() -> (u64, u64) {
    MADE_HERE.get()
}

fn count_request(size: usize) {
    MADE.fetch_add(1, Relaxed);
    MADE_BYTES.fetch_add(size as u64, Relaxed);
    if CURRENT.get() != Tag::Profiler as u8 {
        let (blocks, bytes) = MADE_HERE.get();
        MADE_HERE.set((blocks + 1, bytes + size as u64));
    }
}

/// The distance from the start of what the system gave to the block, and the whole.
fn with_header(layout: Layout, size: usize) -> Option<(usize, Layout)> {
    let offset = layout.align().max(HEADER);
    let whole = Layout::from_size_align(size.checked_add(offset)?, layout.align()).ok()?;
    Some((offset, whole))
}

pub struct Tracking;

/// Writes the tag before the block and counts it. `base` came from the system for `whole`.
unsafe fn hand_out(base: *mut u8, offset: usize, size: usize) -> *mut u8 {
    if base.is_null() {
        return base;
    }
    let block = base.add(offset);
    let tag = CURRENT.get();
    block.sub(1).write(tag);
    LIVE_BYTES[tag as usize].fetch_add(size as u64, Relaxed);
    LIVE_BLOCKS[tag as usize].fetch_add(1, Relaxed);
    count_request(size);
    block
}

// None of these may be inlined: they reach before the block, into the header, which the
// compiler takes for a read outside what was allocated when it sees both the allocation
// and this code. In a release build it then cut code down to a bounds panic.
unsafe impl GlobalAlloc for Tracking {
    #[inline(never)]
    unsafe fn alloc(&self, layout: Layout) -> *mut u8 {
        match with_header(layout, layout.size()) {
            Some((offset, whole)) => hand_out(System.alloc(whole), offset, layout.size()),
            None => std::ptr::null_mut(),
        }
    }

    #[inline(never)]
    unsafe fn alloc_zeroed(&self, layout: Layout) -> *mut u8 {
        match with_header(layout, layout.size()) {
            Some((offset, whole)) => hand_out(System.alloc_zeroed(whole), offset, layout.size()),
            None => std::ptr::null_mut(),
        }
    }

    #[inline(never)]
    unsafe fn dealloc(&self, block: *mut u8, layout: Layout) {
        // It was made with this layout, which had a whole one then.
        let Some((offset, whole)) = with_header(layout, layout.size()) else {
            return;
        };
        let tag = block.sub(1).read() as usize;
        LIVE_BYTES[tag].fetch_sub(layout.size() as u64, Relaxed);
        LIVE_BLOCKS[tag].fetch_sub(1, Relaxed);
        System.dealloc(block.sub(offset), whole);
    }

    #[inline(never)]
    unsafe fn realloc(&self, block: *mut u8, layout: Layout, size: usize) -> *mut u8 {
        let (Some((offset, whole)), Some((_, wanted))) = (
            with_header(layout, layout.size()),
            with_header(layout, size),
        ) else {
            return std::ptr::null_mut();
        };
        let tag = block.sub(1).read();
        let base = System.realloc(block.sub(offset), whole, wanted.size());
        if base.is_null() {
            return base;
        }
        // The header moved with the block, which keeps its tag.
        let bytes = &LIVE_BYTES[tag as usize];
        bytes.fetch_add(size as u64, Relaxed);
        bytes.fetch_sub(layout.size() as u64, Relaxed);
        count_request(size);
        base.add(offset)
    }
}
