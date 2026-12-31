//! The tab of the memory: what is held on the GPU and in the process, by what, and how
//! it has gone over the session.

use super::{
    chart::{bar, Stack},
    gpu::cell,
    ink, panel, size, Profiler,
};
use crate::profiler::{
    heap::{self, Tag},
    memory::{self, Category, Mark, Resource, Sample},
};
use component::{button::Button, Sizable as _};
use gpui_kit::{prelude::FluentBuilder as _, *};

/// The resources of the list.
const LARGEST: usize = 40;
/// The column of the names of what holds memory, which the longest of them fits.
const NAMES: f32 = 220.0;

/// What the memory holds at one moment.
#[derive(Default)]
pub(super) struct Held {
    resources: Vec<Resource>,
    samples: Vec<Sample>,
    marks: Vec<Mark>,
    heap: [heap::Held; Tag::ALL.len()],
}

impl Held {
    /// The last sample alone, which the other tabs show.
    pub fn last_sample() -> Self {
        Self {
            samples: memory::session().0.into_iter().last().into_iter().collect(),
            ..Default::default()
        }
    }

    pub fn now() -> Self {
        let (samples, marks) = memory::session();
        Self {
            resources: memory::resources(),
            samples,
            marks,
            heap: Tag::ALL.map(heap::held),
        }
    }
}

/// What the process held when it was asked to remember it, to compare with later.
#[derive(Clone, Copy)]
pub(super) struct Snapshot {
    heap: [heap::Held; Tag::ALL.len()],
    process: u64,
    video: u64,
}

fn megabytes(bytes: u64) -> f32 {
    (bytes as f64 / f64::from(1u32 << 20)) as f32
}

/// The change between two sizes, with its sign.
fn change(from: u64, to: u64) -> String {
    let sign = if to >= from { "+" } else { "-" };
    format!("{sign}{}", size(from.abs_diff(to)))
}

impl Held {
    pub fn last(&self) -> Sample {
        self.samples.last().copied().unwrap_or_default()
    }

    fn snapshot(&self) -> Snapshot {
        let sample = self.last();
        Snapshot {
            heap: self.heap,
            process: sample.process,
            video: sample.video,
        }
    }

    /// The history of one of the sizes of the samples, with the marks over it.
    fn history(&self, of: fn(&Sample) -> u64, color: &'static [u32]) -> Stack {
        let count = self.samples.len();
        let marks = self.marks.iter().filter_map(|mark| {
            let after = self.samples.iter().position(|s| s.time >= mark.time);
            after.or(count.checked_sub(1))
        });
        Stack {
            frames: self
                .samples
                .iter()
                .map(|sample| vec![megabytes(of(sample))])
                .collect(),
            colors: color,
            // Two minutes at least, so that a short session does not fill it.
            room: count.max(120),
            budget: None,
            selected: None,
            marks: marks.collect(),
            unit: "MB",
        }
    }

    /// What happened to the memory, the latest first.
    fn marked(&self) -> Div {
        let start = self.samples.first().map_or(0, |sample| sample.time);
        let marks = self.marks.iter().rev().take(6).map(|mark| {
            let seconds = mark.time.saturating_sub(start) / 1_000_000_000;
            format!("{}:{:02}  {}", seconds / 60, seconds % 60, mark.name)
        });
        div()
            .flex()
            .flex_col()
            .text_color(rgb(ink::FAINT))
            .children(marks)
    }
}

impl Profiler {
    pub(super) fn memory_tab(&self, cx: &mut Context<Self>) -> Div {
        let held = &self.data.memory_held;
        let columns = div()
            .flex()
            .gap_2()
            .items_start()
            .child(self.video(held).flex_1().min_w_0())
            .child(self.process(held, cx).flex_1().min_w_0());
        div()
            .flex()
            .flex_col()
            .gap_2()
            .child(columns)
            .child(largest(&held.resources))
    }

    fn video(&self, held: &Held) -> Div {
        let sample = held.last();
        let by_category = Category::VIDEO
            .map(|category| (category.name(), memory::total(&held.resources, category)));
        let tracked: u64 = by_category.iter().map(|(_, bytes)| bytes).sum();
        let other = sample.video.saturating_sub(tracked);
        let rows: Vec<_> = by_category
            .into_iter()
            .chain([("Not tracked (driver, FSR, interface)", other)])
            .collect();
        let most = rows.iter().map(|&(_, bytes)| bytes).max().unwrap_or(0);
        let rows = rows.into_iter().map(|(name, bytes)| {
            bar(
                name,
                NAMES,
                0x338ced,
                bytes as f32,
                most as f32,
                size(bytes),
            )
        });
        let history = held.history(|sample| sample.video, &[0x338ced]);
        div().flex().flex_col().gap_2().child(
            panel(format!(
                "Video memory: {} of a budget of {}",
                size(sample.video),
                size(sample.budget)
            ))
            .children(rows)
            .child(history.draw("video history", 110.0, |_, _, _| {}))
            .child(held.marked()),
        )
    }

    fn process(&self, held: &Held, cx: &mut Context<Self>) -> Div {
        let sample = held.last();
        let heap: u64 = held.heap.iter().map(|held| held.bytes).sum();
        let uploads = memory::total(&held.resources, Category::System);
        let outside = sample.process.saturating_sub(heap + uploads);
        let rows: Vec<_> = Tag::ALL
            .iter()
            .zip(held.heap)
            .map(|(tag, held)| (tag.name(), held.bytes))
            .chain([
                ("Upload and read back of the GPU", uploads),
                ("Outside the Rust heap (DLLs, C++)", outside),
            ])
            .collect();
        let most = rows.iter().map(|&(_, bytes)| bytes).max().unwrap_or(0);
        let rows = rows.into_iter().map(|(name, bytes)| {
            bar(
                name,
                NAMES,
                0x9887ef,
                bytes as f32,
                most as f32,
                size(bytes),
            )
        });
        let history = held.history(|sample| sample.process, &[0x9887ef]);
        let take = Button::new("snapshot")
            .label(match self.snapshot {
                Some(_) => "Take the snapshot again",
                None => "Take a snapshot",
            })
            .small()
            .on_click(cx.listener(|this, _, _, cx| {
                this.snapshot = Some(this.data.memory_held.snapshot());
                cx.notify();
            }));
        let compared = self
            .snapshot
            .map(|before| compared(before, held.snapshot()));
        let allocations = Stack {
            frames: self
                .data
                .frames
                .iter()
                .map(|frame| vec![frame.allocations as f32])
                .collect(),
            colors: &[0x9887ef],
            room: crate::profiler::HISTORY,
            budget: None,
            selected: None,
            marks: Vec::new(),
            unit: "",
        };
        div()
            .flex()
            .flex_col()
            .gap_2()
            .child(
                panel(format!(
                    "Process: {} of private bytes, {} of them in the Rust heap",
                    size(sample.process),
                    size(sample.heap)
                ))
                .children(rows)
                .child(history.draw("process history", 110.0, |_, _, _| {})),
            )
            .child(
                panel("Compare with a snapshot")
                    .child(div().flex().child(take))
                    .children(compared),
            )
            .child(
                panel("Allocations of each frame, engine thread").child(allocations.draw(
                    "allocations",
                    80.0,
                    |_, _, _| {},
                )),
            )
    }
}

/// What has changed in the heap since a snapshot.
fn compared(before: Snapshot, now: Snapshot) -> Div {
    let line = |name: &str, from: u64, to: u64, blocks: Option<i64>| {
        div()
            .flex()
            .gap_2()
            .child(div().flex_1().truncate().child(name.to_owned()))
            .child(cell(size(from)))
            .child(cell(size(to)))
            .child(cell(change(from, to)).when(to > from, |cell| cell.text_color(rgb(ink::WARN))))
            .child(cell(
                blocks.map_or_else(String::new, |blocks| format!("{blocks:+}")),
            ))
    };
    let heading = div()
        .flex()
        .gap_2()
        .text_color(rgb(ink::FAINT))
        .child(div().flex_1().child("What for"))
        .child(cell("Then"))
        .child(cell("Now"))
        .child(cell("Change"))
        .child(cell("Blocks"));
    let tags = Tag::ALL
        .iter()
        .zip(before.heap.iter().zip(now.heap))
        .map(|(tag, (from, to))| {
            let blocks = to.blocks as i64 - from.blocks as i64;
            line(tag.name(), from.bytes, to.bytes, Some(blocks))
        });
    div()
        .flex()
        .flex_col()
        .child(heading)
        .children(tags)
        .child(line(
            "Private bytes of the process",
            before.process,
            now.process,
            None,
        ))
        .child(line("Video memory", before.video, now.video, None))
}

/// The largest resources of the GPU.
fn largest(resources: &[Resource]) -> Div {
    let heading = div()
        .flex()
        .gap_2()
        .text_color(rgb(ink::FAINT))
        .child(div().flex_1().child("Name"))
        .child(div().w(px(190.0)).flex_none().child("Category"))
        .child(div().w(px(260.0)).flex_none().child("Size and format"))
        .child(cell("Memory"));
    let rows = resources.iter().take(LARGEST).map(|resource| {
        div()
            .flex()
            .gap_2()
            .child(div().flex_1().truncate().child(resource.name.clone()))
            .child(
                div()
                    .w(px(190.0))
                    .flex_none()
                    .child(resource.category.name()),
            )
            .child(
                div()
                    .w(px(260.0))
                    .flex_none()
                    .child(resource.detail.clone()),
            )
            .child(cell(size(resource.bytes)))
    });
    panel(format!(
        "Largest resources of Direct3D, of {} in all",
        resources.len()
    ))
    .child(heading)
    .children(rows)
}
