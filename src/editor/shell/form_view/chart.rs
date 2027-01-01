//! The curves and the gradients over a life: charts whose keys the mouse moves, adds
//! with a double click and removes with the right button.

use super::{FormView, Sent};
use crate::{
    editor::ui::form::{Action, Id},
    vfx::{self, MAX_KEYS},
};
use component::ActiveTheme as _;
use gpui_kit::*;

const CURVE_HEIGHT: f32 = 64.0;
const GRADIENT_HEIGHT: f32 = 30.0;
/// The part of a gradient that holds its bar; its keys hang under it.
const BAR_HEIGHT: f32 = 18.0;
/// Between the edges of a chart and the keys at its ends.
const PAD: f32 = 6.0;
/// How near the mouse takes a key.
const REACH: f32 = 8.0;
/// The parts that the bar of a gradient is painted in.
const STEPS: usize = 64;

#[derive(Clone, PartialEq)]
pub enum Chart {
    Curve(Vec<[f32; 2]>),
    /// With the key that is picked.
    Gradient(Vec<[f32; 4]>, usize),
}

/// The key that the mouse holds.
pub struct ChartDrag {
    id: Id,
    key: usize,
    area: Area,
}

/// Where a chart is, and the values at its top.
#[derive(Clone, Copy)]
struct Area {
    bounds: Bounds<Pixels>,
    top: f32,
    most: f32,
}

impl Area {
    fn width(&self) -> f32 {
        (f32::from(self.bounds.size.width) - 2.0 * PAD).max(1.0)
    }

    fn height(&self) -> f32 {
        (f32::from(self.bounds.size.height) - 2.0 * PAD).max(1.0)
    }

    fn at(&self, time: f32, value: f32) -> Point<Pixels> {
        let value = (value / self.top).min(1.0);
        point(
            self.bounds.left() + px(PAD + time * self.width()),
            self.bounds.bottom() - px(PAD + value * self.height()),
        )
    }

    fn time(&self, place: Point<Pixels>) -> f32 {
        let along = f32::from(place.x - self.bounds.left()) - PAD;
        (along / self.width()).clamp(0.0, 1.0)
    }

    fn value(&self, place: Point<Pixels>) -> f32 {
        let up = f32::from(self.bounds.bottom() - place.y) - PAD;
        (up / self.height() * self.top).clamp(0.0, self.most)
    }

    /// Where the key of a gradient hangs.
    fn marker(&self, time: f32) -> Point<Pixels> {
        point(
            self.at(time, 0.0).x,
            self.bounds.top() + px((BAR_HEIGHT + GRADIENT_HEIGHT) / 2.0),
        )
    }
}

fn near(a: Point<Pixels>, b: Point<Pixels>) -> bool {
    f32::from(a.x - b.x).hypot(f32::from(a.y - b.y)) <= REACH
}

/// A time that stays between the keys beside `at`, which keeps them in order.
fn between<const N: usize>(keys: &[[f32; N]], at: usize, time: f32) -> f32 {
    let low = at.checked_sub(1).map_or(0.0, |before| keys[before][0]);
    let high = keys.get(at + 1).map_or(1.0, |after| after[0]);
    time.clamp(low, high)
}

/// The colour of the screen for a linear one.
fn shown(color: [f32; 3]) -> Rgba {
    let encode = |value: f32| {
        if value <= 0.003_130_8 {
            value * 12.92
        } else {
            1.055 * value.powf(1.0 / 2.4) - 0.055
        }
    };
    let [r, g, b] = color.map(encode);
    Rgba { r, g, b, a: 1.0 }
}

fn dot(window: &mut Window, centre: Point<Pixels>, half: f32, color: impl Into<Background>) {
    let bounds = Bounds::new(
        point(centre.x - px(half), centre.y - px(half)),
        size(px(2.0 * half), px(2.0 * half)),
    );
    window.paint_quad(fill(bounds, color).corner_radii(px(half)));
}

impl FormView {
    /// What a chart shows: what the mouse made of it until the forms answer to that.
    fn chart(&self, id: Id, published: Chart) -> Chart {
        let held = self.chart_drag.as_ref().is_some_and(|drag| drag.id == id);
        match self.charts.get(&id) {
            Some(sent) if held || !self.has_seen(sent.count) => sent.value.clone(),
            _ => published,
        }
    }

    pub fn curve(
        &mut self,
        id: Id,
        keys: &[[f32; 2]],
        [top, most]: [f32; 2],
        enabled: bool,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let keys = match self.chart(id, Chart::Curve(keys.to_vec())) {
            Chart::Curve(keys) => keys,
            Chart::Gradient(..) => keys.to_vec(),
        };
        // The chart keeps its scale while a key is held.
        let held = self.chart_drag.as_ref().filter(|drag| drag.id == id);
        let top = held.map_or(top, |drag| drag.area.top);
        let (line, knot) = (cx.theme().primary, cx.theme().foreground);
        let grid = cx.theme().muted_foreground.opacity(0.25);
        let painted = keys.clone();
        let this = cx.weak_entity();
        let chart = canvas(
            |bounds, window, _| window.insert_hitbox(bounds, HitboxBehavior::Normal),
            move |bounds, hitbox, window, _| {
                let area = Area { bounds, top, most };
                for part in 0..=4 {
                    let across = area.at(0.0, top * part as f32 / 4.0);
                    let rule = Bounds::new(across, size(px(area.width()), px(1.0)));
                    window.paint_quad(fill(rule, grid));
                }
                let mut path = PathBuilder::stroke(px(1.5));
                let first = vfx::curve(&painted, 1, 0.0);
                path.move_to(area.at(0.0, first));
                for key in &painted {
                    path.line_to(area.at(key[0], key[1]));
                }
                path.line_to(area.at(1.0, vfx::curve(&painted, 1, 1.0)));
                if let Ok(path) = path.build() {
                    window.paint_path(path, line);
                }
                for key in &painted {
                    dot(window, area.at(key[0], key[1]), 3.5, knot);
                }
                if enabled {
                    follow(this, id, Chart::Curve(painted), area, hitbox, window);
                }
            },
        )
        .size_full();
        div()
            .relative()
            .w_full()
            .h(px(CURVE_HEIGHT))
            .rounded(cx.theme().radius)
            .bg(cx.theme().secondary)
            .child(chart)
            .child(
                div()
                    .absolute()
                    .top_0()
                    .right_1()
                    .text_xs()
                    .text_color(cx.theme().muted_foreground)
                    .child(format!("{top}")),
            )
            .into_any_element()
    }

    pub fn gradient(
        &mut self,
        id: Id,
        keys: &[[f32; 4]],
        picked: usize,
        enabled: bool,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let published = Chart::Gradient(keys.to_vec(), picked);
        let (keys, picked) = match self.chart(id, published) {
            Chart::Gradient(keys, picked) => (keys, picked),
            Chart::Curve(_) => (keys.to_vec(), picked),
        };
        let (ring, other) = (cx.theme().primary, cx.theme().muted_foreground);
        let this = cx.weak_entity();
        let chart = canvas(
            |bounds, window, _| window.insert_hitbox(bounds, HitboxBehavior::Normal),
            move |bounds, hitbox, window, _| {
                let area = Area {
                    bounds,
                    top: 1.0,
                    most: 1.0,
                };
                let step = area.width() / STEPS as f32;
                for at in 0..STEPS {
                    let time = (at as f32 + 0.5) / STEPS as f32;
                    let color = [1, 2, 3].map(|channel| vfx::curve(&keys, channel, time));
                    let piece = Bounds::new(
                        point(bounds.left() + px(PAD + at as f32 * step), bounds.top()),
                        // Over the next one, or rounding leaves gaps.
                        size(px(step + 0.5), px(BAR_HEIGHT)),
                    );
                    window.paint_quad(fill(piece, shown(color)));
                }
                for (at, key) in keys.iter().enumerate() {
                    let centre = area.marker(key[0]);
                    dot(window, centre, 5.5, if at == picked { ring } else { other });
                    dot(window, centre, 3.5, shown([key[1], key[2], key[3]]));
                }
                if enabled {
                    let chart = Chart::Gradient(keys, picked);
                    follow(this, id, chart, area, hitbox, window);
                }
            },
        )
        .size_full();
        div()
            .w_full()
            .h(px(GRADIENT_HEIGHT))
            .child(chart)
            .into_any_element()
    }

    fn press_chart(
        &mut self,
        id: Id,
        chart: &Chart,
        area: Area,
        event: &MouseDownEvent,
        cx: &mut Context<Self>,
    ) {
        let place = event.position;
        let remove = event.button == MouseButton::Right;
        let add = event.button == MouseButton::Left && event.click_count == 2;
        let mut chart = chart.clone();
        let taken = match &mut chart {
            Chart::Curve(keys) => {
                let under = keys
                    .iter()
                    .position(|key| near(area.at(key[0], key[1]), place));
                match under {
                    Some(at) if remove => {
                        if keys.len() > 1 {
                            keys.remove(at);
                        }
                        None
                    }
                    Some(at) => Some(at),
                    None if add && keys.len() < MAX_KEYS => {
                        let key = [area.time(place), area.value(place)];
                        let at = keys.partition_point(|other| other[0] <= key[0]);
                        keys.insert(at, key);
                        Some(at)
                    }
                    None => None,
                }
            }
            Chart::Gradient(keys, picked) => {
                let under = keys.iter().position(|key| near(area.marker(key[0]), place));
                match under {
                    Some(at) if remove => {
                        if keys.len() > 1 {
                            keys.remove(at);
                            *picked = (*picked).min(keys.len() - 1);
                        }
                        None
                    }
                    Some(at) => {
                        *picked = at;
                        Some(at)
                    }
                    None if add && keys.len() < MAX_KEYS => {
                        let time = area.time(place);
                        let [r, g, b] = [1, 2, 3].map(|channel| vfx::curve(keys, channel, time));
                        let at = keys.partition_point(|other| other[0] <= time);
                        keys.insert(at, [time, r, g, b]);
                        *picked = at;
                        Some(at)
                    }
                    None => None,
                }
            }
        };
        if let Some(key) = taken.filter(|_| !remove) {
            self.hold(Some(id));
            self.chart_drag = Some(ChartDrag { id, key, area });
        }
        self.set_chart(id, chart);
        cx.notify();
    }

    fn drag_chart(&mut self, id: Id, event: &MouseMoveEvent, cx: &mut Context<Self>) {
        let Some(drag) = self.chart_drag.as_ref().filter(|drag| drag.id == id) else {
            return;
        };
        let (key, area) = (drag.key, drag.area);
        // The button may have come up outside the window.
        if event.pressed_button != Some(MouseButton::Left) {
            self.release_chart(id, cx);
            return;
        }
        let Some(mut chart) = self.charts.get(&id).map(|sent| sent.value.clone()) else {
            return;
        };
        let time = area.time(event.position);
        match &mut chart {
            Chart::Curve(keys) => {
                let time = between(keys, key, time);
                if let Some(moved) = keys.get_mut(key) {
                    *moved = [time, area.value(event.position)];
                }
            }
            Chart::Gradient(keys, _) => {
                let time = between(keys, key, time);
                if let Some(moved) = keys.get_mut(key) {
                    moved[0] = time;
                }
            }
        }
        self.set_chart(id, chart);
        cx.notify();
    }

    fn release_chart(&mut self, id: Id, cx: &mut Context<Self>) {
        if self.chart_drag.take_if(|drag| drag.id == id).is_some() {
            self.hold(None);
            cx.notify();
        }
    }

    /// Sends what the mouse made of a chart, if that is not what was sent last.
    fn set_chart(&mut self, id: Id, chart: Chart) {
        if self.charts.get(&id).is_some_and(|sent| sent.value == chart) {
            return;
        }
        let action = match &chart {
            Chart::Curve(keys) => Action::Curve(keys.clone()),
            Chart::Gradient(keys, picked) => Action::Gradient(keys.clone(), *picked),
        };
        let count = self.send(id, action);
        self.charts.insert(
            id,
            Sent {
                value: chart,
                count,
            },
        );
    }
}

/// Has the mouse act on the chart of `id`, which shows `chart` in `area`.
fn follow(
    this: WeakEntity<FormView>,
    id: Id,
    chart: Chart,
    area: Area,
    hitbox: Hitbox,
    window: &mut Window,
) {
    window.on_mouse_event({
        let this = this.clone();
        move |event: &MouseDownEvent, phase, window, cx| {
            let ours = phase == DispatchPhase::Bubble
                && matches!(event.button, MouseButton::Left | MouseButton::Right)
                && hitbox.is_hovered(window);
            if ours {
                cx.stop_propagation();
                let _ = this.update(cx, |this, cx| {
                    this.press_chart(id, &chart, area, event, cx);
                });
            }
        }
    });
    window.on_mouse_event({
        let this = this.clone();
        move |event: &MouseMoveEvent, phase, _, cx| {
            if phase == DispatchPhase::Capture {
                let _ = this.update(cx, |this, cx| this.drag_chart(id, event, cx));
            }
        }
    });
    window.on_mouse_event(move |_: &MouseUpEvent, phase, _, cx| {
        if phase == DispatchPhase::Capture {
            let _ = this.update(cx, |this, cx| this.release_chart(id, cx));
        }
    });
}
