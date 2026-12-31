//! The tab of the CPU: what each thread did during one frame, beside the GPU, and every
//! zone over the frames.

use super::{
    gpu::{cell, change_cell},
    ink, ms, panel, Profiler,
};
use crate::profiler::{Frame, Span};
use component::{button::Button, Sizable as _};
use gpui_kit::{prelude::FluentBuilder as _, *};

const LANE: f32 = 17.0;
const NAMES: f32 = 110.0;
/// The zones of the table.
const MOST_ROWS: usize = 40;

/// The colour of a zone, which is the same for a name wherever it is.
fn color_of(name: &str) -> u32 {
    const COLORS: [u32; 6] = [0x2c6fb8, 0x6f5fb5, 0x0b7f68, 0xab3d6d, 0xb05322, 0x55585f];
    let sum: usize = name.bytes().map(usize::from).sum();
    COLORS[sum % COLORS.len()]
}

/// A zone that was clicked in the timeline.
#[derive(Clone)]
pub(super) struct Picked {
    track: String,
    span: Span,
}

impl Profiler {
    pub(super) fn cpu_tab(&self, cx: &mut Context<Self>) -> Div {
        let data = &self.data;
        let worst = Button::new("worst")
            .label("Go to the worst frame")
            .small()
            .on_click(cx.listener(|this, _, _, cx| {
                let worst = this
                    .data
                    .frames
                    .iter()
                    .max_by(|a, b| a.cpu_ms().total_cmp(&b.cpu_ms()));
                let number = worst.map(|frame| frame.number);
                this.pin(number, cx);
            }));
        let timeline = match data.selected() {
            Some(frame) => panel(format!("Frame {}: {}", frame.number, ms(frame.ms() as f32)))
                .child(div().flex().child(worst))
                .child(self.timeline(frame, cx)),
            None => panel("Timeline").child("No frame has been recorded yet."),
        };
        let picked = self.picked.as_ref().map(|picked| {
            let span = &picked.span;
            div().text_color(rgb(ink::SOFT)).child(format!(
                "{} on {}: {}, {} allocations{}",
                span.name,
                picked.track,
                ms(span.ms() as f32),
                span.allocations,
                if span.wait { ", a wait" } else { "" },
            ))
        });
        let heading = div()
            .flex()
            .gap_2()
            .text_color(rgb(ink::FAINT))
            .child(div().flex_1().child("Zone (milliseconds)"))
            .child(div().w(px(NAMES)).flex_none().child("Thread"))
            .child(cell("Calls"))
            .child(cell("Own"))
            .child(cell("Total"))
            .child(cell("95th"))
            .child(cell("Max"))
            .child(cell("Allocs"))
            .children(self.reference.is_some().then(|| cell("Change")));
        let rows = data.rows.iter().take(MOST_ROWS).map(|row| {
            let change = self.reference.as_ref().map(|reference| {
                let before = reference.cpu.get(&(row.track.clone(), row.path.clone()));
                change_cell(before.map(|before| row.total_ms - before))
            });
            div()
                .flex()
                .gap_2()
                .when(row.wait, |line| line.text_color(rgb(ink::FAINT)))
                .child(div().flex_1().truncate().child(row.name.to_string()))
                .child(div().w(px(NAMES)).flex_none().child(row.track.clone()))
                .child(cell(format!("{:.1}", row.calls)))
                .child(cell(format!("{:.2}", row.own_ms)))
                .child(cell(format!("{:.2}", row.total_ms)))
                .child(cell(format!("{:.2}", row.p95_ms)))
                .child(cell(format!("{:.2}", row.max_ms)))
                .child(cell(format!("{:.0}", row.allocations)))
                .children(change)
        });
        div()
            .flex()
            .flex_col()
            .gap_2()
            .child(timeline.children(picked))
            .child(
                panel("Zones of the CPU, over the frames that are kept")
                    .child(heading)
                    .children(rows),
            )
    }

    /// The zones of each thread and of the GPU during `frame`, on one clock.
    fn timeline(&self, frame: &Frame, cx: &mut Context<Self>) -> Div {
        let start = frame.start;
        // The GPU ends its part of a frame after the engine has ended its own.
        let end = (frame.gpu.iter().map(|span| span.end)).fold(frame.end, u64::max);
        let length = end.saturating_sub(start).max(1) as f32;
        let across = move |time: u64| time.saturating_sub(start) as f32 / length;
        let tracks = frame
            .tracks
            .iter()
            .map(|track| (track.name.as_str(), &track.spans[..]))
            .chain((!frame.gpu.is_empty()).then_some(("GPU", &frame.gpu[..])));
        let mut number = 0usize;
        let lanes = tracks.map(|(name, spans)| {
            let deepest = spans.iter().map(|span| span.depth).max().unwrap_or(0);
            let zones = spans.iter().map(|span| {
                number += 1;
                let (left, right) = (across(span.start), across(span.end));
                let picked = Picked {
                    track: name.to_owned(),
                    span: span.clone(),
                };
                let color = rgb(color_of(&span.name));
                div()
                    .id(("span", number))
                    .absolute()
                    .left(relative(left))
                    .top(px(LANE * f32::from(span.depth)))
                    .w(relative((right - left).max(0.0)))
                    .min_w(px(1.0))
                    .h(px(LANE - 1.0))
                    .line_height(px(LANE - 1.0))
                    .overflow_hidden()
                    .rounded_sm()
                    .px_0p5()
                    .whitespace_nowrap()
                    .cursor_pointer()
                    .when(!span.wait, |zone| zone.bg(color))
                    .when(span.wait, |zone| {
                        zone.bg(pattern_slash(rgb(ink::FAINT), 2.0, 4.0))
                    })
                    .child(span.name.to_string())
                    .on_click(cx.listener(move |this, _, _, cx| {
                        this.picked = Some(picked.clone());
                        cx.notify();
                    }))
            });
            div()
                .flex()
                .gap_2()
                .border_t_1()
                .border_color(rgb(ink::LINE))
                .py_0p5()
                .child(
                    div()
                        .w(px(NAMES))
                        .flex_none()
                        .text_color(rgb(ink::SOFT))
                        .child(name.to_owned()),
                )
                .child(
                    div()
                        .relative()
                        .flex_1()
                        .h(px(LANE * (f32::from(deepest) + 1.0)))
                        .children(zones.collect::<Vec<_>>()),
                )
        });
        let lanes = lanes.collect::<Vec<_>>();
        let scale = div()
            .flex()
            .justify_between()
            .pl(px(NAMES + 8.0))
            .text_color(rgb(ink::FAINT))
            .child("0")
            .child(ms(length / 2e6))
            .child(ms(length / 1e6));
        div().flex().flex_col().child(scale).children(lanes)
    }
}
