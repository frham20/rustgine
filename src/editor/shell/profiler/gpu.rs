//! The tab of the GPU: every zone over the frames, what one of them does, and the
//! effects to try without.

use super::{
    chart::{bars, narrow},
    ink, ms, panel, Profiler,
};
use crate::profiler::{
    stats::{percentile, Row},
    Bypass,
};
use component::checkbox::Checkbox;
use gpui_kit::{prelude::FluentBuilder as _, *};

const NUMBER: f32 = 64.0;
const SPARK: f32 = 120.0;
/// The bars of the histogram of a zone.
const BINS: usize = 40;

/// A cell of a table that holds a number.
pub(super) fn cell(text: impl Into<SharedString>) -> Div {
    div()
        .w(px(NUMBER))
        .flex_none()
        .text_right()
        .child(text.into())
}

/// A count in thousands or millions once it is long.
fn count(value: u64) -> String {
    match value {
        0..10_000 => value.to_string(),
        10_000..10_000_000 => format!("{:.0} k", value as f64 / 1e3),
        _ => format!("{:.1} M", value as f64 / 1e6),
    }
}

impl Profiler {
    pub(super) fn gpu_tab(&self, cx: &mut Context<Self>) -> Div {
        let data = &self.data;
        let selected = self.zone.as_deref();
        let heading = div()
            .flex()
            .gap_2()
            .text_color(rgb(ink::FAINT))
            .child(div().flex_1().child("Zone (milliseconds)"))
            .child(cell("Frame"))
            .child(cell("Average"))
            .child(cell("95th"))
            .child(cell("Max"))
            .children(self.reference.is_some().then(|| cell("Change")))
            .child(div().w(px(SPARK)).flex_none().child("History"));
        let rows = data.rows.iter().enumerate().map(|(at, row)| {
            let path = row.path.clone();
            let now = data.known.map_or(0.0, |known| row.history[known]);
            let change = self.reference.as_ref().map(|reference| {
                let before = reference.gpu.get(&row.path);
                change_cell(before.map(|before| row.total_ms - before))
            });
            div()
                .id(("zone", at))
                .flex()
                .items_center()
                .gap_2()
                .h(px(20.0))
                .rounded_sm()
                .cursor_pointer()
                .when(selected == Some(row.path.as_str()), |line| {
                    line.bg(rgb(ink::LINE))
                })
                .child(
                    div()
                        .flex_1()
                        .truncate()
                        .pl(px(14.0 * f32::from(row.depth)))
                        .child(row.name.to_string()),
                )
                .child(cell(format!("{now:.2}")))
                .child(cell(format!("{:.2}", row.total_ms)))
                .child(cell(format!("{:.2}", row.p95_ms)))
                .child(cell(format!("{:.2}", row.max_ms)))
                .children(change)
                .child(bars(
                    narrow(&row.history, SPARK as usize),
                    row.max_ms,
                    0x338ced,
                    SPARK,
                    16.0,
                ))
                .on_click(cx.listener(move |this, _, _, cx| {
                    this.zone = Some(path.clone());
                    cx.notify();
                }))
        });
        let table = panel("Zones of the GPU")
            .flex_1()
            .min_w_0()
            .child(heading)
            .children(rows)
            .child(div().text_color(rgb(ink::FAINT)).child(
                "The GPU works on several passes at once: the time of a zone is from its \
                 first command to its last.",
            ));
        let details = data
            .rows
            .iter()
            .find(|row| Some(row.path.as_str()) == selected)
            .map(details);
        let side = div()
            .flex()
            .flex_col()
            .gap_2()
            .w(px(300.0))
            .flex_none()
            .children(details)
            .child(self.without(cx));
        div().flex().gap_2().items_start().child(table).child(side)
    }

    /// The effects that can be turned off, to see what they cost.
    fn without(&self, cx: &mut Context<Self>) -> Div {
        let choices = Bypass::ALL.into_iter().enumerate().map(|(at, effect)| {
            Checkbox::new(("without", at))
                .label(effect.name())
                .checked(effect.on())
                .on_click(cx.listener(move |_, off: &bool, _, cx| {
                    effect.set(*off);
                    cx.notify();
                }))
        });
        panel("Try without").children(choices).child(
            div()
                .text_color(rgb(ink::FAINT))
                .child("Until the profiler closes. The map and the settings do not change."),
        )
    }
}

/// The change of a time since the reference.
pub(super) fn change_cell(change: Option<f32>) -> Div {
    let Some(change) = change else {
        return cell("new");
    };
    // What rounds to nothing is not written "-0.00".
    let change = if change.abs() < 0.005 { 0.0 } else { change };
    let color = if change > 0.05 {
        ink::WARN
    } else if change < -0.05 {
        ink::GOOD
    } else {
        ink::SOFT
    };
    cell(format!("{change:+.2}")).text_color(rgb(color))
}

/// What is known of one zone.
fn details(row: &Row) -> Div {
    let mut sorted = row.history.clone();
    sorted.sort_unstable_by(f32::total_cmp);
    let mut bins = vec![0.0f32; BINS];
    let top = row.max_ms.max(f32::MIN_POSITIVE);
    for &value in &row.history {
        bins[((value / top * BINS as f32) as usize).min(BINS - 1)] += 1.0;
    }
    let most = bins.iter().copied().fold(0.0, f32::max);
    let fact = |name: &str, value: String| {
        div()
            .flex()
            .justify_between()
            .child(div().text_color(rgb(ink::SOFT)).child(name.to_owned()))
            .child(value)
    };
    let work = row.work.map(|work| {
        div()
            .flex()
            .flex_col()
            .child(fact("Draws and dispatches", count(u64::from(work.draws))))
            .child(fact("Triangles", count(work.triangles)))
            .child(fact("Pixels shaded", count(work.pixels)))
            .child(fact("Compute threads", count(work.compute)))
    });
    panel(row.name.to_string())
        .child(fact("Without what it holds", ms(row.own_ms)))
        .child(fact(
            "Half of the frames under",
            ms(percentile(&sorted, 50)),
        ))
        .child(fact("99% of the frames under", ms(percentile(&sorted, 99))))
        .children(work)
        .child(
            div()
                .text_color(rgb(ink::FAINT))
                .child(format!("How often it takes from 0 to {}", ms(row.max_ms))),
        )
        .child(bars(bins, most, 0x338ced, 280.0, 60.0))
}
