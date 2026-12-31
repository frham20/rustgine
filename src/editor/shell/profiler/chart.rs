//! The drawings of the window of the profiler.

use super::ink;
use gpui_kit::*;
use std::{cell::Cell, rc::Rc};

/// The time of each frame, stacked by category.
pub struct Stack {
    /// For each frame, the values of the categories.
    pub frames: Vec<Vec<f32>>,
    pub colors: &'static [u32],
    /// How many frames the chart has room for: those that are kept.
    pub room: usize,
    /// A line across, such as the time that a frame should stay under.
    pub budget: Option<f32>,
    /// The frame that is marked, by its place in `frames`.
    pub selected: Option<usize>,
    /// The places where something happened.
    pub marks: Vec<usize>,
    /// What the values are in.
    pub unit: &'static str,
}

/// A round number at or above `value`, for the top of a chart.
fn top_of(value: f32) -> f32 {
    let steps = [1.0, 2.0, 5.0, 10.0, 20.0, 25.0, 33.4, 50.0, 100.0, 200.0];
    steps
        .into_iter()
        .find(|&step| step >= value)
        .unwrap_or_else(|| (value / 100.0).ceil() * 100.0)
}

impl Stack {
    /// The top of the chart: what almost every frame stays under, and the budget.
    fn top(&self) -> f32 {
        let mut totals: Vec<f32> = self
            .frames
            .iter()
            .map(|values| values.iter().sum())
            .collect();
        totals.sort_unstable_by(f32::total_cmp);
        let most = crate::profiler::stats::percentile(&totals, 99);
        top_of(most.max(self.budget.unwrap_or(0.0) * 1.1))
    }

    /// The chart. `pick` is told of the frame that is clicked, by its place in `frames`.
    pub fn draw(
        self,
        id: &'static str,
        height: f32,
        pick: impl Fn(usize, &mut Window, &mut App) + 'static,
    ) -> impl IntoElement {
        let (top, unit) = (self.top(), self.unit);
        let count = self.frames.len();
        let room = self.room.max(count).max(1);
        let area: Rc<Cell<Bounds<Pixels>>> = Rc::default();
        let drawn = area.clone();
        let plot = canvas(
            |_, _, _| {},
            move |bounds, _, window, _| {
                drawn.set(bounds);
                let (left, bottom) = (bounds.left(), bounds.bottom());
                let width = bounds.size.width / room as f32;
                let scale = bounds.size.height / top;
                let line = |window: &mut Window, value: f32, color: u32| {
                    let y = bottom - scale * value;
                    let across = Bounds::new(point(left, y), size(bounds.size.width, px(1.0)));
                    window.paint_quad(fill(across, rgb(color)));
                };
                for quarter in 1..=4 {
                    line(window, top * quarter as f32 / 4.0, ink::LINE);
                }
                // The last frame is at the right edge.
                let first = room - self.frames.len();
                for (at, values) in self.frames.iter().enumerate() {
                    let x = left + width * (first + at) as f32;
                    let mut base = 0.0;
                    for (&value, &color) in values.iter().zip(self.colors) {
                        let high = (base + value).min(top);
                        if high > base {
                            // A little wider than its place, or rounding to
                            // pixels leaves a gap between two of them.
                            let piece = Bounds::new(
                                point(x, bottom - scale * high),
                                size(width.max(px(1.0)) + px(0.5), scale * (high - base)),
                            );
                            window.paint_quad(fill(piece, rgb(color)));
                        }
                        base += value;
                    }
                }
                if let Some(budget) = self.budget {
                    line(window, budget, ink::SOFT);
                }
                let upright = |window: &mut Window, at: usize, color: u32| {
                    let x = left + width * (first + at) as f32 + width / 2.0;
                    let mark =
                        Bounds::new(point(x, bounds.top()), size(px(1.0), bounds.size.height));
                    window.paint_quad(fill(mark, rgb(color)));
                };
                for &at in &self.marks {
                    upright(window, at, ink::FAINT);
                }
                if let Some(at) = self.selected {
                    upright(window, at, ink::TEXT);
                }
            },
        )
        .size_full();
        let scale_labels = div()
            .flex_none()
            // Room for "2700 MB" on one line.
            .w(px(52.0))
            .h(px(height))
            .flex()
            .flex_col()
            .justify_between()
            .items_end()
            .pr_1()
            .whitespace_nowrap()
            .text_color(rgb(ink::FAINT))
            .child(format!("{top:.0} {unit}"))
            .child(format!("{:.0}", top / 2.0))
            .child("0");
        div().flex().w_full().child(scale_labels).child(
            div()
                .id(id)
                .flex_1()
                .h(px(height))
                .on_mouse_down(MouseButton::Left, move |event, window, cx| {
                    let bounds = area.get();
                    let across = (event.position.x - bounds.left()) / bounds.size.width;
                    let slot = (across * room as f32) as usize;
                    if let Some(at) = slot.checked_sub(room - count) {
                        if at < count {
                            pick(at, window, cx);
                        }
                    }
                })
                .child(plot),
        )
    }
}

/// The keys of the colours of a chart.
pub fn legend<'a>(entries: impl Iterator<Item = (&'a str, u32)>) -> impl IntoElement {
    div().flex().flex_wrap().gap_3().children(
        entries
            .map(|(name, color)| {
                div()
                    .flex()
                    .items_center()
                    .gap_1()
                    .child(square(color))
                    .child(div().text_color(rgb(ink::SOFT)).child(name.to_owned()))
            })
            .collect::<Vec<_>>(),
    )
}

pub fn square(color: u32) -> Div {
    div().flex_none().size(px(9.0)).rounded_sm().bg(rgb(color))
}

/// A row of a breakdown: a colour, a name in a column `room` wide, a bar as long as its
/// share of `whole`, and the value as written.
pub fn bar(
    name: &str,
    room: f32,
    color: u32,
    value: f32,
    whole: f32,
    written: String,
) -> impl IntoElement {
    let share = if whole > 0.0 {
        (value / whole).clamp(0.0, 1.0)
    } else {
        0.0
    };
    div()
        .flex()
        .items_center()
        .gap_2()
        .child(square(color))
        .child(
            div()
                .w(px(room))
                .flex_none()
                .truncate()
                .child(name.to_owned()),
        )
        .child(
            div().flex_1().h(px(7.0)).child(
                div()
                    .h_full()
                    .w(relative(share))
                    .rounded_sm()
                    .bg(rgb(color)),
            ),
        )
        .child(
            div()
                .w(px(70.0))
                .flex_none()
                .text_right()
                .text_color(rgb(ink::SOFT))
                .child(written),
        )
}

/// Bars side by side, one for each value, from 0 to `top`.
pub fn bars(values: Vec<f32>, top: f32, color: u32, width: f32, height: f32) -> impl IntoElement {
    canvas(
        |_, _, _| {},
        move |bounds, _, window, _| {
            let count = values.len().max(1) as f32;
            let step = bounds.size.width / count;
            let scale = bounds.size.height / top.max(f32::MIN_POSITIVE);
            for (at, &value) in values.iter().enumerate() {
                let high = scale * value.clamp(0.0, top);
                let bar = Bounds::new(
                    point(bounds.left() + step * at as f32, bounds.bottom() - high),
                    size(step.max(px(1.0)), high),
                );
                window.paint_quad(fill(bar, rgb(color)));
            }
        },
    )
    .flex_none()
    .w(px(width))
    .h(px(height))
}

/// `values` brought down to `count` at most, each the largest of those that it stands
/// for, so that a spike stays in sight.
pub fn narrow(values: &[f32], count: usize) -> Vec<f32> {
    let each = values.len().div_ceil(count.max(1)).max(1);
    values
        .chunks(each)
        .map(|chunk| chunk.iter().copied().fold(0.0, f32::max))
        .collect()
}
