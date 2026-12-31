//! Where the memory is: the resources of Direct3D, which `gpu.rs` tells of as it makes
//! and releases them, and the totals of the process, sampled over the session.

use super::{cpu::now, heap};
use std::{
    collections::{BTreeMap, VecDeque},
    sync::{Mutex, MutexGuard, PoisonError},
};

/// What a resource of the GPU is for.
#[derive(Clone, Copy, PartialEq, Eq)]
pub enum Category {
    Terrain,
    Shadows,
    Targets,
    Textures,
    Models,
    Vegetation,
    Water,
    Sky,
    Interface,
    Other,
    /// In the memory of the system: what carries data to the GPU and back.
    System,
}

impl Category {
    /// Those of video memory, in the order in which they are listed.
    pub const VIDEO: [Self; 10] = [
        Self::Terrain,
        Self::Shadows,
        Self::Targets,
        Self::Textures,
        Self::Models,
        Self::Vegetation,
        Self::Water,
        Self::Sky,
        Self::Interface,
        Self::Other,
    ];

    pub fn name(self) -> &'static str {
        match self {
            Self::Terrain => "Terrain",
            Self::Shadows => "Shadow maps",
            Self::Targets => "Render targets and upscaling",
            Self::Textures => "Textures of materials",
            Self::Models => "Models and billboards",
            Self::Vegetation => "Forest and grass",
            Self::Water => "Water",
            Self::Sky => "Clouds and sky",
            Self::Interface => "Interface and marks",
            Self::Other => "Other",
            Self::System => "Upload and read back",
        }
    }
}

#[derive(Clone)]
pub struct Resource {
    pub name: String,
    pub category: Category,
    pub bytes: u64,
    /// Its size and format, in words.
    pub detail: String,
}

/// By address, which no other resource takes before this one is taken out.
static RESOURCES: Mutex<BTreeMap<usize, Resource>> = Mutex::new(BTreeMap::new());

fn lock<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(PoisonError::into_inner)
}

pub fn add_resource(address: usize, resource: Resource) {
    let _tag = heap::tagged(heap::Tag::Profiler);
    lock(&RESOURCES).insert(address, resource);
}

pub fn remove_resource(address: usize) {
    lock(&RESOURCES).remove(&address);
}

/// Gives the resource at `address` a name that says what it is, and its category.
pub fn label(address: usize, name: &str, category: Category) {
    let _tag = heap::tagged(heap::Tag::Profiler);
    if let Some(resource) = lock(&RESOURCES).get_mut(&address) {
        name.clone_into(&mut resource.name);
        if resource.category != Category::System {
            resource.category = category;
        }
    }
}

/// Every resource there is, the largest first.
pub fn resources() -> Vec<Resource> {
    let mut resources: Vec<_> = lock(&RESOURCES).values().cloned().collect();
    resources.sort_by_key(|resource| std::cmp::Reverse(resource.bytes));
    resources
}

pub fn total(resources: &[Resource], category: Category) -> u64 {
    let of_it = resources.iter().filter(|r| r.category == category);
    of_it.map(|resource| resource.bytes).sum()
}

/// The totals at one moment.
#[derive(Clone, Copy, Default)]
pub struct Sample {
    /// On the clock of the profiler, in nanoseconds.
    pub time: u64,
    /// What Windows says that the process takes of video memory, and may take.
    pub video: u64,
    pub budget: u64,
    /// The private bytes of the process.
    pub process: u64,
    /// What it holds of the heap of Rust.
    pub heap: u64,
}

/// Something that the memory may have changed with.
#[derive(Clone)]
pub struct Mark {
    pub time: u64,
    pub name: String,
}

/// An hour of samples, one a second.
const SAMPLES: usize = 3600;
const MARKS: usize = 64;

#[derive(Default)]
struct Session {
    samples: VecDeque<Sample>,
    marks: VecDeque<Mark>,
}

static SESSION: Mutex<Option<Session>> = Mutex::new(None);

pub fn sample(video: u64, budget: u64, process: u64) {
    let _tag = heap::tagged(heap::Tag::Profiler);
    let heap = heap::Tag::ALL
        .iter()
        .map(|&tag| heap::held(tag).bytes)
        .sum();
    let mut session = lock(&SESSION);
    let samples = &mut session.get_or_insert_with(Default::default).samples;
    if samples.len() == SAMPLES {
        samples.pop_front();
    }
    samples.push_back(Sample {
        time: now(),
        video,
        budget,
        process,
        heap,
    });
}

pub fn mark(name: impl Into<String>) {
    let _tag = heap::tagged(heap::Tag::Profiler);
    let mut session = lock(&SESSION);
    let marks = &mut session.get_or_insert_with(Default::default).marks;
    if marks.len() == MARKS {
        marks.pop_front();
    }
    marks.push_back(Mark {
        time: now(),
        name: name.into(),
    });
}

pub fn session() -> (Vec<Sample>, Vec<Mark>) {
    let session = lock(&SESSION);
    let Some(session) = session.as_ref() else {
        return Default::default();
    };
    (
        session.samples.iter().copied().collect(),
        session.marks.iter().cloned().collect(),
    )
}
