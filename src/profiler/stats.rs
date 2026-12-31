//! What the frames add up to: their time by category, and each zone over all of them.

use super::frame::{milliseconds, Frame, Span, Work, ENGINE};
use std::{borrow::Cow, collections::HashMap, sync::Arc};

/// What a part of the time of the GPU goes to.
#[derive(Clone, Copy, PartialEq, Eq)]
pub enum GpuCategory {
    Shadows,
    Ground,
    Grass,
    Clouds,
    Trees,
    Upscaling,
    Lighting,
    Other,
}

impl GpuCategory {
    pub const ALL: [Self; 8] = [
        Self::Shadows,
        Self::Ground,
        Self::Grass,
        Self::Clouds,
        Self::Trees,
        Self::Upscaling,
        Self::Lighting,
        Self::Other,
    ];

    pub fn name(self) -> &'static str {
        match self {
            Self::Shadows => "Shadows",
            Self::Ground => "Ground",
            Self::Grass => "Grass",
            Self::Clouds => "Clouds and sky",
            Self::Trees => "Trees and models",
            Self::Upscaling => "Upscaling",
            Self::Lighting => "Lighting and water",
            Self::Other => "Other",
        }
    }

    /// The category of a zone, unless it takes that of the zone around it.
    fn of(name: &str) -> Option<Self> {
        Some(match name {
            "Shadows and sky" => Self::Shadows,
            "Terrain preparation" | "Ground" => Self::Ground,
            "Grass generation" | "Grass" => Self::Grass,
            "Clouds" | "Clouds and water surface" | "Air at the horizon" => Self::Clouds,
            "Forest culling" | "Models and trees" => Self::Trees,
            "Upscaling" => Self::Upscaling,
            "Lighting" | "Water" | "Water surface" => Self::Lighting,
            "Picture" | "View" | "Test patch" | "Preview" | "Interface" => Self::Other,
            _ => return None,
        })
    }
}

/// What a part of the time of the engine's thread goes to.
#[derive(Clone, Copy, PartialEq, Eq)]
pub enum CpuCategory {
    Rendering,
    Interface,
    Tools,
    Assets,
    Edits,
    Other,
}

impl CpuCategory {
    pub const ALL: [Self; 6] = [
        Self::Rendering,
        Self::Interface,
        Self::Tools,
        Self::Assets,
        Self::Edits,
        Self::Other,
    ];

    pub fn name(self) -> &'static str {
        match self {
            Self::Rendering => "Rendering",
            Self::Interface => "Panels",
            Self::Tools => "Views and tools",
            Self::Assets => "Models and assets",
            Self::Edits => "Map edits",
            Self::Other => "Other",
        }
    }

    fn of(name: &str) -> Option<Self> {
        Some(match name {
            "Draw" => Self::Rendering,
            "Panels" => Self::Interface,
            "Views and tools" => Self::Tools,
            "Models and assets" => Self::Assets,
            "Edits of the map" | "Scenery that follows" => Self::Edits,
            _ => return None,
        })
    }
}

/// Goes through spans in the order that `nest` gives them, with the time of each that
/// is not in one that it holds, and the categories of those around it.
fn own_times<C: Copy>(
    spans: &[Span],
    of: impl Fn(&str) -> Option<C>,
    mut each: impl FnMut(&Span, Option<C>, u64),
) {
    let mut own: Vec<u64> = spans
        .iter()
        .map(|span| span.end.saturating_sub(span.start))
        .collect();
    let mut categories = Vec::with_capacity(spans.len());
    // The spans around the one that is looked at.
    let mut open: Vec<usize> = Vec::new();
    for (index, span) in spans.iter().enumerate() {
        open.truncate(usize::from(span.depth));
        let around = open.last().copied();
        if let Some(around) = around {
            own[around] = own[around].saturating_sub(span.end.saturating_sub(span.start));
        }
        categories.push(of(&span.name).or_else(|| around.and_then(|at| categories[at])));
        open.push(index);
    }
    for ((span, category), own) in spans.iter().zip(categories).zip(own) {
        each(span, category, own);
    }
}

/// The milliseconds of each category of the GPU in a frame, in the order of `ALL`.
pub fn gpu_split(frame: &Frame) -> [f32; GpuCategory::ALL.len()] {
    let mut split = [0.0; GpuCategory::ALL.len()];
    own_times(&frame.gpu, GpuCategory::of, |_, category, own| {
        split[category.unwrap_or(GpuCategory::Other) as usize] += milliseconds(own) as f32;
    });
    split
}

/// The same for the work of the engine's thread, whose waits are left out.
pub fn cpu_split(frame: &Frame) -> [f32; CpuCategory::ALL.len()] {
    let mut split = [0.0; CpuCategory::ALL.len()];
    own_times(frame.engine(), CpuCategory::of, |span, category, own| {
        if !span.wait {
            split[category.unwrap_or(CpuCategory::Other) as usize] += milliseconds(own) as f32;
        }
    });
    split
}

/// A zone over a run of frames.
pub struct Row {
    /// The thread it was on; empty for the GPU.
    pub track: String,
    /// Its name and those of the zones around it, with `/` between them. For a thread,
    /// its name alone.
    pub path: String,
    pub name: Cow<'static, str>,
    pub depth: u8,
    pub wait: bool,
    /// How many times a frame.
    pub calls: f32,
    /// The means over the frames, in milliseconds: of its own time, and of its whole.
    pub own_ms: f32,
    pub total_ms: f32,
    pub p95_ms: f32,
    pub max_ms: f32,
    /// The blocks of memory that it asked for, a frame.
    pub allocations: f32,
    /// Its whole time in each of the frames, the oldest first.
    pub history: Vec<f32>,
    /// What its pipeline did, a frame.
    pub work: Option<Work>,
}

#[derive(Default)]
struct Sum {
    calls: u64,
    own: u64,
    allocations: u64,
    work: Work,
    counted: bool,
}

/// Collects the rows as the frames are gone through.
struct Rows {
    frames: usize,
    rows: Vec<(Row, Sum)>,
    index: HashMap<(String, String), usize>,
}

impl Rows {
    fn new(frames: usize) -> Self {
        Self {
            frames,
            rows: Vec::new(),
            index: HashMap::new(),
        }
    }

    /// Adds a span of frame `frame` to the row of its track and path.
    fn add(&mut self, frame: usize, track: &str, path: String, span: &Span, depth: u8, own: u64) {
        let key = (track.to_owned(), path);
        let at = match self.index.get(&key) {
            Some(&at) => at,
            None => {
                self.index.insert(key.clone(), self.rows.len());
                let (track, path) = key;
                self.rows.push((
                    Row {
                        track,
                        path,
                        name: span.name.clone(),
                        depth,
                        wait: span.wait,
                        calls: 0.0,
                        own_ms: 0.0,
                        total_ms: 0.0,
                        p95_ms: 0.0,
                        max_ms: 0.0,
                        allocations: 0.0,
                        history: vec![0.0; self.frames],
                        work: None,
                    },
                    Sum::default(),
                ));
                self.rows.len() - 1
            }
        };
        let (row, sum) = &mut self.rows[at];
        row.history[frame] += span.ms() as f32;
        sum.calls += 1;
        sum.own += own;
        sum.allocations += u64::from(span.allocations);
        if let Some(work) = span.work {
            sum.counted = true;
            sum.work.draws += work.draws;
            sum.work.triangles += work.triangles;
            sum.work.pixels += work.pixels;
            sum.work.compute += work.compute;
        }
    }

    /// The rows, their means taken over `count` frames.
    fn finish(self, count: usize) -> Vec<Row> {
        let count = count.max(1) as f32;
        let mut sorted = Vec::new();
        self.rows
            .into_iter()
            .map(|(mut row, sum)| {
                row.calls = sum.calls as f32 / count;
                row.own_ms = milliseconds(sum.own) as f32 / count;
                row.total_ms = row.history.iter().sum::<f32>() / count;
                sorted.clear();
                sorted.extend_from_slice(&row.history);
                sorted.sort_unstable_by(f32::total_cmp);
                row.p95_ms = percentile(&sorted, 95);
                row.max_ms = sorted.last().copied().unwrap_or(0.0);
                row.allocations = sum.allocations as f32 / count;
                row.work = sum.counted.then(|| {
                    let each = |total: u64| (total as f32 / count).round() as u64;
                    Work {
                        draws: (sum.work.draws as f32 / count).round() as u32,
                        triangles: each(sum.work.triangles),
                        pixels: each(sum.work.pixels),
                        compute: each(sum.work.compute),
                    }
                });
                row
            })
            .collect()
    }
}

/// The value that `percent` of the sorted values do not exceed.
pub fn percentile(sorted: &[f32], percent: usize) -> f32 {
    let last = sorted.len().saturating_sub(1);
    let at = (sorted.len() * percent / 100).min(last);
    sorted.get(at).copied().unwrap_or(0.0)
}

/// The zones of the GPU as a tree, each under the one that holds it, over the frames
/// whose GPU times are known. `history` follows those frames.
pub fn gpu_rows(frames: &[Arc<Frame>]) -> Vec<Row> {
    let known: Vec<_> = frames
        .iter()
        .filter(|frame| !frame.gpu.is_empty())
        .collect();
    let mut rows = Rows::new(known.len());
    let mut path = Vec::new();
    for (number, frame) in known.iter().enumerate() {
        path.clear();
        own_times(
            &frame.gpu,
            |_| None::<()>,
            |span, _, own| {
                path.truncate(usize::from(span.depth));
                path.push(span.name.clone());
                rows.add(number, "", path.join("/"), span, span.depth, own);
            },
        );
    }
    tree_order(rows.finish(known.len()))
}

/// Puts each row right after the one that holds it, and after what that one held
/// before it.
fn tree_order(rows: Vec<Row>) -> Vec<Row> {
    let mut children: HashMap<String, Vec<usize>> = HashMap::new();
    let parent = |path: &str| {
        path.rsplit_once('/')
            .map_or("", |(parent, _)| parent)
            .to_owned()
    };
    for (at, row) in rows.iter().enumerate() {
        children.entry(parent(&row.path)).or_default().push(at);
    }
    let mut order = Vec::with_capacity(rows.len());
    // Depth first, the children in the order in which they were first seen.
    let mut open = children.get("").cloned().unwrap_or_default();
    open.reverse();
    while let Some(at) = open.pop() {
        order.push(at);
        if let Some(held) = children.get(&rows[at].path) {
            open.extend(held.iter().rev());
        }
    }
    let mut rows: Vec<Option<Row>> = rows.into_iter().map(Some).collect();
    order.into_iter().filter_map(|at| rows[at].take()).collect()
}

/// Every zone of every thread over the frames, the longest of their own first. The
/// waits come last.
pub fn cpu_rows(frames: &[Arc<Frame>]) -> Vec<Row> {
    let mut rows = Rows::new(frames.len());
    for (number, frame) in frames.iter().enumerate() {
        for track in &frame.tracks {
            own_times(
                &track.spans,
                |_| None::<()>,
                |span, _, own| {
                    rows.add(number, &track.name, span.name.to_string(), span, 0, own);
                },
            );
        }
    }
    let mut rows = rows.finish(frames.len());
    rows.sort_by(|a, b| {
        a.wait
            .cmp(&b.wait)
            .then((a.track != ENGINE).cmp(&(b.track != ENGINE)))
            .then(b.own_ms.total_cmp(&a.own_ms))
    });
    rows
}

/// The mean, the 95th percentile and the most of a time over the frames.
#[derive(Clone, Copy, Default)]
pub struct Spread {
    pub mean: f32,
    pub p95: f32,
    pub max: f32,
}

pub fn spread(values: impl Iterator<Item = f64>) -> Spread {
    let mut sorted: Vec<f32> = values.map(|value| value as f32).collect();
    sorted.sort_unstable_by(f32::total_cmp);
    let count = sorted.len().max(1) as f32;
    Spread {
        mean: sorted.iter().sum::<f32>() / count,
        p95: percentile(&sorted, 95),
        max: sorted.last().copied().unwrap_or(0.0),
    }
}
