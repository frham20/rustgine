//! The first tab: the times and the memory at a glance, and what one frame spent.

use super::{
    chart::{bar, legend, Stack},
    ink, ms, panel, size, Profiler,
};
use crate::profiler::{
    stats::{cpu_split, gpu_split, spread, CpuCategory, GpuCategory, Spread},
    Frame, HISTORY,
};
use gpui_kit::*;

pub(super) const GPU_COLORS: [u32; 8] = [
    0x338ced, 0xe76624, 0x00a888, 0xd28e05, 0xe24d8b, 0x0aac23, 0x9887ef, 0x6d7078,
];
/// In the order of `CpuCategory::ALL`.
pub(super) const CPU_COLORS: [u32; 6] =
    [0x338ced, 0x9887ef, 0x00a888, 0xe24d8b, 0xe76624, 0x6d7078];
/// The time of a frame at 60 a second, which the charts mark.
const BUDGET_MS: f32 = 1000.0 / 60.0;
/// The column of the names of the categories.
const NAMES: f32 = 130.0;

fn tile(title: &str, value: String, note: String) -> impl IntoElement {
    div()
        .flex_1()
        .flex()
        .flex_col()
        .p_2()
        .rounded_md()
        .bg(rgb(ink::PANEL))
        .child(div().text_color(rgb(ink::SOFT)).child(title.to_owned()))
        .child(div().text_xl().child(value))
        .child(div().text_color(rgb(ink::FAINT)).child(note))
}

/// The tile of a time: its mean and what its slow frames take.
fn timed(title: &str, spread: Spread) -> impl IntoElement {
    let note = format!("95% under {}, most {}", ms(spread.p95), ms(spread.max));
    tile(title, ms(spread.mean), note)
}

impl Profiler {
    pub(super) fn overview(&self, cx: &mut Context<Self>) -> Div {
        let data = self.data.clone();
        let frames = &data.frames;
        let frame_time = spread(frames.iter().map(|frame| frame.ms()));
        let gpu_time = spread(frames.iter().filter_map(|frame| frame.gpu_ms()));
        let cpu_time = spread(frames.iter().map(|frame| frame.cpu_ms()));
        let sample = data.memory_held.last();
        let (video, budget, process) = (sample.video, sample.budget, sample.process);
        let tiles = div()
            .flex()
            .gap_2()
            .child(tile(
                "Frame",
                ms(frame_time.mean),
                format!("{:.0} a second", 1000.0 / frame_time.mean.max(0.001)),
            ))
            .child(timed("GPU", gpu_time))
            .child(timed("CPU, engine thread", cpu_time))
            .child(tile(
                "Video memory",
                size(video),
                format!("of a budget of {}", size(budget)),
            ))
            .child(tile(
                "Process memory",
                size(process),
                "private bytes".into(),
            ));

        // The frames whose GPU times are not there yet leave a gap.
        let gpu = Stack {
            frames: frames
                .iter()
                .map(|frame| gpu_split(frame).to_vec())
                .collect(),
            colors: &GPU_COLORS,
            room: HISTORY,
            budget: Some(BUDGET_MS),
            selected: data.selected,
            marks: Vec::new(),
            unit: "ms",
        };
        let cpu = Stack {
            frames: frames
                .iter()
                .map(|frame| cpu_split(frame).to_vec())
                .collect(),
            colors: &CPU_COLORS,
            room: HISTORY,
            budget: Some(BUDGET_MS),
            selected: data.selected,
            marks: Vec::new(),
            unit: "ms",
        };
        let pick = |cx: &mut Context<Self>| {
            let (view, data) = (cx.weak_entity(), data.clone());
            move |at: usize, _: &mut Window, cx: &mut App| {
                let number = data.frames[at].number;
                let _ = view.update(cx, |this, cx| this.pin(Some(number), cx));
            }
        };
        let gpu_names = GpuCategory::ALL.map(GpuCategory::name);
        let cpu_names = CpuCategory::ALL.map(CpuCategory::name);
        div()
            .flex()
            .flex_col()
            .gap_2()
            .child(tiles)
            .child(
                panel("GPU time of each frame")
                    .child(legend(gpu_names.into_iter().zip(GPU_COLORS)))
                    .child(gpu.draw("gpu history", 170.0, pick(cx))),
            )
            .child(
                panel("CPU time of each frame, engine thread, without its waits")
                    .child(legend(cpu_names.into_iter().zip(CPU_COLORS)))
                    .child(cpu.draw("cpu history", 110.0, pick(cx))),
            )
            .child(match data.selected() {
                Some(frame) => breakdown(frame),
                None => div().child("No frame has been recorded yet."),
            })
    }
}

/// What one frame spent, and what happened in it.
fn breakdown(frame: &Frame) -> Div {
    let gpu = gpu_split(frame);
    let cpu = cpu_split(frame);
    let gpu_total: f32 = gpu.iter().sum();
    let cpu_total: f32 = cpu.iter().sum();
    let gpu_rows =
        GpuCategory::ALL
            .into_iter()
            .zip(GPU_COLORS)
            .zip(gpu)
            .map(|((category, color), value)| {
                bar(category.name(), NAMES, color, value, gpu_total, ms(value))
            });
    let cpu_rows =
        CpuCategory::ALL
            .into_iter()
            .zip(CPU_COLORS)
            .zip(cpu)
            .map(|((category, color), value)| {
                bar(category.name(), NAMES, color, value, cpu_total, ms(value))
            });
    let waited: f64 = frame
        .engine()
        .iter()
        .filter(|span| span.wait)
        .map(|span| span.ms())
        .sum();
    let events = if frame.events.is_empty() {
        vec![div()
            .text_color(rgb(ink::FAINT))
            .child("Nothing out of the ordinary.")]
    } else {
        frame
            .events
            .iter()
            .map(|event| {
                div()
                    .flex()
                    .flex_col()
                    .child(event.title.to_string())
                    .child(div().text_color(rgb(ink::SOFT)).child(event.detail.clone()))
            })
            .collect()
    };
    div()
        .flex()
        .gap_2()
        .items_start()
        .child(
            panel(format!("Frame {}: GPU {}", frame.number, ms(gpu_total)))
                .flex_1()
                .children(gpu_rows),
        )
        .child(
            panel(format!(
                "CPU {}, and {} of waits",
                ms(cpu_total),
                ms(waited as f32)
            ))
            .flex_1()
            .children(cpu_rows),
        )
        .child(
            panel("What happened in this frame")
                .flex_1()
                .children(events)
                .child(div().text_color(rgb(ink::FAINT)).child(format!(
                    "{} memory allocations by the engine thread, {}.",
                    frame.allocations,
                    size(frame.allocated)
                ))),
        )
}
