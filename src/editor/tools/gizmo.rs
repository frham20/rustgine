//! What the active tool shows over the terrain, in the 3D view: where it reaches,
//! how strongly, and what it does to the ground. It is drawn by the interface
//! over the picture of the scene, on the surface of the terrain, and does not
//! exist in the runtime.
//!
//! The sculpting brush is a disc whose opacity is its weight at each distance,
//! the very function that the brush applies, scaled by its strength. An outer
//! ring is its radius and an inner one the start of the falloff; the brushes of
//! the ground paint are drawn in the same way. The tree tools are a disc, and the
//! planting brush shows where trees would stand.

use super::{
    brush::{self, Brush, BrushTool},
    paint_tool,
    tree_tool::{Mode, Settings},
};
use crate::editor::{
    ui::{
        icons::Icon,
        panels::{MAX_STRENGTH, MIN_STRENGTH},
    },
    ViewState,
};
use crate::interface::{Sketch, LINE_HEIGHT};
use crate::terrain::map::TerrainMap;
use glam::{Vec2, Vec3};
use std::f32::consts::TAU;

/// Rings that the disc is cut into from its centre outward.
const BANDS: usize = 36;
/// Points along the terrain between the eye and a point, to see whether a hill
/// stands in the way.
const OCCLUSION_STEPS: usize = 12;
/// The most points that the planting preview shows.
const MAX_DOTS: usize = 600;
/// Pixels from the cursor to the readout.
const READOUT_OFFSET: f32 = 24.0;

const DARK: [f32; 4] = [0.0, 0.0, 0.0, 0.65];

/// The colour of a tool, readable over grass, rock, snow and water.
fn color(tool: BrushTool) -> [f32; 3] {
    match tool {
        BrushTool::Raise => [1.0, 0.68, 0.2],
        BrushTool::Lower => [0.28, 0.62, 1.0],
        BrushTool::Smooth => [0.25, 0.9, 0.85],
        BrushTool::Flatten => [1.0, 0.92, 0.35],
        BrushTool::Noise => [0.9, 0.45, 0.9],
    }
}

const PLANT: [f32; 3] = [0.45, 0.9, 0.35];
const PAINT: [f32; 3] = [0.35, 0.75, 1.0];
const ERASE: [f32; 3] = [1.0, 0.33, 0.28];

fn rgba([r, g, b]: [f32; 3], alpha: f32) -> [f32; 4] {
    [r, g, b, alpha]
}

/// The brush over the terrain, with `center` the point under the mouse and
/// `target` the height that Flatten works toward.
pub(super) fn brush(
    sketch: &Sketch,
    view: &ViewState,
    map: &TerrainMap,
    brush: &Brush,
    center: Vec2,
    target: f32,
) {
    let Some(canvas) = Canvas::new(sketch, view, map) else {
        return;
    };
    let tint = color(brush.tool);
    let radius = brush::radius(map, brush);
    let falloff = brush.falloff.clamp(0.0, 1.0);
    // Strength is spread over decades, so the opacity follows its logarithm.
    let strength =
        ((brush.strength / MIN_STRENGTH).ln() / (MAX_STRENGTH / MIN_STRENGTH).ln()).clamp(0.0, 1.0);
    let opacity = 0.08 + 0.34 * strength;
    canvas.disc(center, radius, tint, |distance| {
        brush::falloff_weight(distance, falloff) * opacity
    });
    let thickness = 2.0 + 2.0 * strength;
    canvas.outline(center, radius, None, rgba(tint, 1.0), thickness);
    if falloff > 0.08 && falloff < 0.98 {
        canvas.outline(center, radius * (1.0 - falloff), None, rgba(tint, 0.9), 1.5);
    }
    if brush.tool == BrushTool::Flatten {
        canvas.plane(center, radius, target, tint);
    }
    canvas.badge(center, Icon::from(brush.tool), tint);
    if !view.pressed {
        let unit = brush.tool.strength_unit();
        let lines = [
            ("Radius", format!("{radius:.0} m")),
            ("Strength", format!("{:.1} {unit}", brush.strength)),
            ("Falloff", format!("{falloff:.2}")),
        ];
        canvas.readout(&lines, Some((falloff, tint)));
    }
}

/// The brush of the ground paint over the terrain. `erase` is whether it takes paint
/// away.
pub(super) fn ground(
    sketch: &Sketch,
    view: &ViewState,
    map: &TerrainMap,
    settings: &paint_tool::Settings,
    erase: bool,
    center: Vec2,
) {
    let Some(canvas) = Canvas::new(sketch, view, map) else {
        return;
    };
    let tint = if erase { ERASE } else { PAINT };
    let (radius, falloff) = (settings.radius_m, settings.falloff.clamp(0.0, 1.0));
    canvas.disc(center, radius, tint, |distance| {
        brush::falloff_weight(distance, falloff) * 0.3
    });
    canvas.outline(center, radius, None, rgba(tint, 1.0), 2.5);
    if falloff > 0.08 && falloff < 0.98 {
        canvas.outline(center, radius * (1.0 - falloff), None, rgba(tint, 0.9), 1.5);
    }
    let icon = if erase {
        Icon::ErasePaint
    } else {
        Icon::PaintGround
    };
    canvas.badge(center, icon, tint);
    if !view.pressed {
        let lines = [
            ("Radius", format!("{radius:.0} m")),
            ("Strength", format!("{:.1} /s", settings.strength)),
            ("Falloff", format!("{falloff:.2}")),
        ];
        canvas.readout(&lines, Some((falloff, tint)));
    }
}

/// The tree tools over the terrain. `erase` is whether Shift turns the planting
/// brush into the eraser.
pub(super) fn trees(
    sketch: &Sketch,
    view: &ViewState,
    map: &TerrainMap,
    settings: &Settings,
    erase: bool,
    center: Vec2,
) {
    let Some(canvas) = Canvas::new(sketch, view, map) else {
        return;
    };
    let erase = erase || settings.mode == Mode::Erase;
    let tint = if erase { ERASE } else { PLANT };
    let radius = settings.radius_m;
    canvas.disc(center, radius, tint, |_| 0.2);
    canvas.outline(center, radius, None, rgba(tint, 1.0), 2.5);
    if !erase {
        canvas.dots(center, radius, settings, tint);
    }
    canvas.badge(center, if erase { Icon::Erase } else { Icon::Plant }, tint);
    if !view.pressed {
        let mut lines = vec![("Radius", format!("{radius:.0} m"))];
        if !erase {
            lines.push(("Density", format!("{:.1}", settings.density)));
            lines.push(("Spacing", format!("{:.1} m", settings.spacing_m)));
            lines.push((
                "Size",
                format!(
                    "{:.0} - {:.0} m",
                    settings.min_height_m, settings.max_height_m
                ),
            ));
        }
        canvas.readout(&lines, None);
    }
}

/// Where a tree that is dragged over the terrain would stand, with its name.
pub fn tree_place(
    sketch: &Sketch,
    view: &ViewState,
    map: &TerrainMap,
    center: Vec2,
    radius: f32,
    name: &str,
) {
    let Some(canvas) = Canvas::new(sketch, view, map) else {
        return;
    };
    canvas.disc(center, radius, PLANT, |_| 0.2);
    canvas.outline(center, radius, None, rgba(PLANT, 1.0), 2.5);
    canvas.badge(center, Icon::Plant, PLANT);
    if let Some([x, y]) = canvas.ground(center) {
        let size = sketch.text_size(name);
        let (left, top) = (x - 0.5 * size.x, y + 22.0);
        canvas.clipped(|| {
            sketch.rect_filled(
                [left - 6.0, top - 3.0],
                [left + size.x + 6.0, top + LINE_HEIGHT + 3.0],
                [0.06, 0.06, 0.07, 0.82],
                4.0,
            );
            sketch.text([left, top], [0.95, 0.95, 0.95, 1.0], name);
        });
    }
}

/// The view that things are drawn over, and the terrain that they lie on.
struct Canvas<'a> {
    sketch: &'a Sketch<'a>,
    view: &'a ViewState,
    map: &'a TerrainMap,
    eye: Vec3,
}

impl<'a> Canvas<'a> {
    /// `None` unless the mouse is over the view and the camera not flying.
    fn new(sketch: &'a Sketch<'a>, view: &'a ViewState, map: &'a TerrainMap) -> Option<Self> {
        let (eye, _) = view.ray?;
        Some(Self {
            sketch,
            view,
            map,
            eye,
        })
    }

    fn clipped(&self, items: impl FnOnce()) {
        let [left, top] = self.view.position;
        let [width, height] = self.view.size;
        self.sketch
            .clipped(self.view.position, [left + width, top + height], items);
    }

    /// Where a point of the world is in the interface, if it is in front of the
    /// camera.
    fn screen(&self, p: Vec3) -> Option<[f32; 2]> {
        self.view.project(p).map(|(screen, _)| screen)
    }

    /// The point of the surface over `xz`: the ground, or the water where it
    /// lies over the ground. `None` off the map.
    fn surface(&self, xz: Vec2) -> Option<Vec3> {
        if xz.abs().max_element() > self.map.side_m() * 0.5 {
            return None;
        }
        let height = self.map.height_at(xz).max(self.map.water_level);
        Some(Vec3::new(xz.x, height, xz.y))
    }

    /// Whether no hill stands between the camera and `point`.
    fn visible(&self, point: Vec3) -> bool {
        let reach = point.distance(self.eye);
        // A margin for the bilinear surface and for grazing views.
        let margin = 0.5 + 0.004 * reach;
        (1..OCCLUSION_STEPS).all(|i| {
            let at = self.eye.lerp(point, i as f32 / OCCLUSION_STEPS as f32);
            let xz = Vec2::new(at.x, at.z);
            xz.abs().max_element() > self.map.side_m() * 0.5
                || self.map.height_at(xz) <= at.y + margin
        })
    }

    /// Where a point of the surface over `xz` is on screen, unless a hill hides
    /// it.
    fn ground(&self, xz: Vec2) -> Option<[f32; 2]> {
        let point = self.surface(xz)?;
        self.visible(point).then(|| self.screen(point)).flatten()
    }

    /// Points of a circle on screen. On the terrain, or at `height` where given.
    fn circle(&self, center: Vec2, radius: f32, height: Option<f32>) -> Vec<Option<[f32; 2]>> {
        let segments = ((radius / self.map.step_m * 3.0) as usize).clamp(64, 192);
        (0..=segments)
            .map(|i| {
                let xz = center + radius * Vec2::from_angle(TAU * i as f32 / segments as f32);
                match height {
                    None => self.ground(xz),
                    Some(y) => {
                        let point = self.surface(xz)?;
                        self.screen(Vec3::new(point.x, y, point.z))
                    }
                }
            })
            .collect()
    }

    /// A disc on the terrain, as opaque at each fraction of the radius as
    /// `opacity` says.
    fn disc(&self, center: Vec2, radius: f32, tint: [f32; 3], opacity: impl Fn(f32) -> f32) {
        let rings: Vec<_> = (0..=BANDS)
            .map(|i| self.circle(center, radius * i as f32 / BANDS as f32, None))
            .collect();
        self.clipped(|| {
            for (band, pair) in rings.windows(2).enumerate() {
                let alpha = opacity((band as f32 + 0.5) / BANDS as f32);
                if alpha <= 0.002 {
                    continue;
                }
                let shade = rgba(tint, alpha);
                for j in 0..pair[0].len() - 1 {
                    if let (Some(a), Some(b), Some(c), Some(d)) =
                        (pair[0][j], pair[0][j + 1], pair[1][j + 1], pair[1][j])
                    {
                        self.sketch.quad_filled([a, b, c, d], shade);
                    }
                }
            }
        });
    }

    /// A circle on the terrain, or at `height`: a dark line under a bright one,
    /// so that it shows on snow as well as on grass.
    fn outline(
        &self,
        center: Vec2,
        radius: f32,
        height: Option<f32>,
        color: [f32; 4],
        thickness: f32,
    ) {
        let points = self.circle(center, radius, height);
        self.clipped(|| {
            for (color, thickness) in [(DARK, thickness + 2.0), (color, thickness)] {
                for pair in points.windows(2) {
                    if let (Some(a), Some(b)) = (pair[0], pair[1]) {
                        self.sketch.line(a, b, color, thickness);
                    }
                }
            }
        });
    }

    /// The height that Flatten levels toward: a circle in the air at that height,
    /// tied to the ground by four posts.
    fn plane(&self, center: Vec2, radius: f32, height: f32, tint: [f32; 3]) {
        let points = self.circle(center, radius, Some(height));
        let segments = points.len() - 1;
        self.clipped(|| {
            // Dashes, to tell it from the circle on the ground.
            for (i, pair) in points.windows(2).enumerate() {
                if let (true, Some(a), Some(b)) = (i / 3 % 2 == 0, pair[0], pair[1]) {
                    self.sketch.line(a, b, DARK, 4.0);
                    self.sketch.line(a, b, rgba(tint, 1.0), 2.0);
                }
            }
            for quarter in 0..4 {
                let i = quarter * segments / 4;
                let xz = center + radius * Vec2::from_angle(TAU * i as f32 / segments as f32);
                if let (Some(low), Some(high)) = (self.ground(xz), points[i]) {
                    self.sketch.line(low, high, DARK, 3.0);
                    self.sketch.line(low, high, rgba(tint, 0.9), 1.0);
                }
            }
        });
    }

    /// Where trees would stand: the points of a hexagonal lattice, fixed to the
    /// world, as far apart as the spacing and the density ask, leaving out the
    /// water, where nothing grows.
    fn dots(&self, center: Vec2, radius: f32, settings: &Settings, tint: [f32; 3]) {
        let disc = std::f32::consts::PI * radius * radius;
        let wanted = (settings.density * disc / 100.0).round().max(1.0);
        // The side of the lattice whose cells hold that many trees.
        let side = (2.0 / 3.0_f32.sqrt() * disc / wanted)
            .sqrt()
            .max(settings.spacing_m);
        let rows = side * 3.0_f32.sqrt() * 0.5;
        if disc / (side * rows) > MAX_DOTS as f32 {
            return;
        }
        let first = ((center.y - radius) / rows).floor() as i32;
        let last = ((center.y + radius) / rows).ceil() as i32;
        let mut dots = Vec::new();
        for row in first..=last {
            let z = row as f32 * rows;
            let shift = if row & 1 == 0 { 0.0 } else { 0.5 };
            let from = ((center.x - radius) / side - shift).floor() as i32;
            let to = ((center.x + radius) / side - shift).ceil() as i32;
            for column in from..=to {
                let xz = Vec2::new((column as f32 + shift) * side, z);
                if xz.distance(center) > radius
                    || self.map.height_at(xz.clamp(
                        Vec2::splat(-self.map.side_m() * 0.5),
                        Vec2::splat(self.map.side_m() * 0.5),
                    )) < self.map.water_level
                {
                    continue;
                }
                if let Some(screen) = self.ground(xz) {
                    dots.push(screen);
                }
            }
        }
        self.clipped(|| {
            for &dot in &dots {
                self.sketch.circle_filled(dot, 3.5, DARK);
                self.sketch.circle_filled(dot, 2.5, rgba(tint, 1.0));
            }
        });
    }

    /// The icon of the tool where the brush is.
    fn badge(&self, center: Vec2, icon: Icon, tint: [f32; 3]) {
        let Some([x, y]) = self.ground(center) else {
            return;
        };
        self.clipped(|| {
            self.sketch
                .circle_filled([x, y], 15.0, [0.05, 0.05, 0.06, 0.8]);
            self.sketch.circle([x, y], 15.0, rgba(tint, 1.0), 2.0);
            icon.draw(self.sketch, [x - 11.0, y - 11.0], [x + 11.0, y + 11.0]);
        });
    }

    /// Numbers next to the cursor, and the curve of the falloff if there is one.
    fn readout(&self, lines: &[(&str, String)], profile: Option<(f32, [f32; 3])>) {
        const PADDING: f32 = 8.0;
        const CURVE: [f32; 2] = [120.0, 40.0];
        let sketch = self.sketch;
        let lines_height = lines.len() as f32 * LINE_HEIGHT;
        // Names on the left, then the values in a column.
        let names = lines
            .iter()
            .map(|(name, _)| sketch.text_size(name).x)
            .fold(0.0, f32::max)
            + 14.0;
        let values = lines
            .iter()
            .map(|(_, value)| sketch.text_size(value).x)
            .fold(0.0, f32::max);
        let width =
            (names + values).max(if profile.is_some() { CURVE[0] } else { 0.0 }) + 2.0 * PADDING;
        let height = lines_height
            + if profile.is_some() {
                CURVE[1] + PADDING
            } else {
                0.0
            }
            + 2.0 * PADDING;
        let mouse = sketch.mouse();
        let [left, top] = self.view.position;
        let [view_width, view_height] = self.view.size;
        // Beside the cursor, on the side that has room.
        let x = if mouse.x + READOUT_OFFSET + width > left + view_width {
            mouse.x - READOUT_OFFSET - width
        } else {
            mouse.x + READOUT_OFFSET
        };
        let y = if mouse.y + READOUT_OFFSET + height > top + view_height {
            mouse.y - READOUT_OFFSET - height
        } else {
            mouse.y + READOUT_OFFSET
        };
        self.clipped(|| {
            self.sketch.rect_filled(
                [x, y],
                [x + width, y + height],
                [0.06, 0.06, 0.07, 0.82],
                4.0,
            );
            let mut line_y = y + PADDING;
            for (name, value) in lines {
                self.sketch
                    .text([x + PADDING, line_y], [0.62, 0.62, 0.66, 1.0], name);
                self.sketch.text(
                    [x + PADDING + names, line_y],
                    [0.95, 0.95, 0.95, 1.0],
                    value,
                );
                line_y += LINE_HEIGHT;
            }
            if let Some((falloff, tint)) = profile {
                let origin = [x + PADDING, line_y + 2.0];
                let at = |t: f32| {
                    [
                        origin[0] + t * CURVE[0],
                        origin[1]
                            + (1.0 - brush::falloff_weight(t, falloff)) * (CURVE[1] - 4.0)
                            + 2.0,
                    ]
                };
                // The ground line, and the radius at which the falloff starts.
                let floor = origin[1] + CURVE[1] - 2.0;
                self.sketch.line(
                    [origin[0], floor],
                    [origin[0] + CURVE[0], floor],
                    [1.0, 1.0, 1.0, 0.25],
                    1.0,
                );
                let inner = origin[0] + (1.0 - falloff) * CURVE[0];
                self.sketch.line(
                    [inner, origin[1]],
                    [inner, floor],
                    [1.0, 1.0, 1.0, 0.25],
                    1.0,
                );
                let curve: Vec<[f32; 2]> = (0..=32).map(|i| at(i as f32 / 32.0)).collect();
                self.sketch.polyline(&curve, rgba(tint, 1.0), 2.0, false);
            }
        });
    }
}
