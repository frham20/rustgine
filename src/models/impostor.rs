//! The billboard of a model: one quad that the shaders turn to the camera, which wears
//! the view of the model that is nearest to the one the camera has of it. The views are
//! in three pictures of the same layout (`Atlas`), drawn here on the CPU from the finest
//! level: the colours, how each texel takes the light, and how much of a Sun from each
//! side reaches it. CPU only, no Direct3D.
//!
//! A view looks at the middle of the upright cylinder that holds the model (`Frame`),
//! along a straight line (no perspective), from one of `VIEWS_AROUND` sides and one of
//! `VIEWS_UP` heights, from level to straight above. A column of the atlas is a side and
//! a row is a height. `shaders/billboard.hlsli` chooses the view and lays the quad out
//! with the same numbers: change both together.

use super::{
    model::{Level, Material, Model, Part, Picture, Shading, Vertex},
    raster::Canvas,
};
use crate::trees::texture::{srgb_byte, srgb_linear, Texture};
use glam::{Vec2, Vec3};
use rayon::prelude::*;
use std::f32::consts::{FRAC_PI_2, PI, TAU};

/// The sides that the model is seen from, evenly around it from `+z` toward `+x`.
pub const VIEWS_AROUND: usize = 16;
/// The heights that it is seen from, evenly from level to straight above.
pub const VIEWS_UP: usize = 4;
/// The width of an atlas in pixels, unless another is chosen; it is half as high.
pub const WIDTH: u32 = (VIEWS_AROUND * CELL[0]) as u32;
/// The size of one view in an atlas of that width, in pixels.
pub const CELL: [usize; 2] = [128, 256];
/// The pixels kept clear along each side of such a view, so that the smaller pictures
/// that are made of the atlas do not mix one view with the next too soon. A view of
/// another size keeps as much of its width and of its height clear, which lets one
/// shader read every atlas.
pub const MARGIN: usize = 3;
/// What a view covers of its cell.
pub const INNER: [usize; 2] = [CELL[0] - 2 * MARGIN, CELL[1] - 2 * MARGIN];
/// The alpha under which a texel of the atlas is cut out.
pub const CUTOFF: f32 = 0.5;
/// The samples across and down each pixel of a view.
const SAMPLES: usize = 2;
/// The directions from above over which the light that reaches a texel is weighed.
const SKY: usize = 48;
/// The texels, along the longer side, of the map of what stands in one of them.
const SKY_TEXELS: usize = 512;
/// What lies less than this many such texels before a point does not hide it: the
/// triangle that the point is on, mostly.
const SKY_BIAS: f32 = 3.0;
/// The sides that a Sun can be on, in the space of the model, in the order of the
/// channels of `Atlas::sides`; as `billboardSunShare` in shaders/billboard.hlsli.
const SIDES: [Vec3; 4] = [Vec3::X, Vec3::Z, Vec3::NEG_X, Vec3::NEG_Z];
/// The shade of a needle at the deepest point of the crown (`occlusion` 0) and in the
/// open (`occlusion` 1); the same numbers as the needle cards in `model_tree_vs`.
pub const SHADE_DEEP: f32 = 0.45;
pub const SHADE_OPEN: f32 = 1.15;
/// The name of the material that wears the atlas.
pub const MATERIAL_NAME: &str = "Billboard";

/// The upright cylinder that the views frame, in the space of the model.
#[derive(Clone, Copy, PartialEq, Debug)]
pub struct Frame {
    /// Where its axis stands, in `x` and `z`.
    pub axis: Vec2,
    pub radius: f32,
    pub bottom: f32,
    pub top: f32,
}

impl Frame {
    /// The smallest around the box of `level` that holds all of its vertices.
    pub fn of(level: &Level) -> Self {
        let points = || level.vertices.iter().map(|v| Vec3::from(v.position));
        let (min, max) = points().fold(
            (Vec3::splat(f32::MAX), Vec3::splat(f32::MIN)),
            |(min, max), p| (min.min(p), max.max(p)),
        );
        if level.vertices.is_empty() {
            return Self {
                axis: Vec2::ZERO,
                radius: 1.0,
                bottom: 0.0,
                top: 1.0,
            };
        }
        let axis = Vec2::new(min.x + max.x, min.z + max.z) * 0.5;
        let radius = points()
            .map(|p| Vec2::new(p.x, p.z).distance(axis))
            .fold(1e-3, f32::max);
        Self {
            axis,
            radius,
            bottom: min.y,
            top: max.y,
        }
    }

    /// How low and how high the cylinder reaches up the picture of a view from
    /// `elevation` radians, in metres from the foot of its axis.
    fn reach(&self, elevation: f32) -> [f32; 2] {
        let (sin, cos) = elevation.sin_cos();
        let low = self.bottom * cos - self.radius * sin;
        let high = self.top * cos + self.radius * sin;
        [low, high.max(low + 1e-3)]
    }
}

/// How the triangles of one material look in the views.
pub struct Surface<'a> {
    /// Linear; multiplies the picture.
    pub color: [f32; 3],
    /// The colour, sRGB, with the coverage in the alpha.
    pub map: Option<&'a Picture>,
    pub tiling: [f32; 2],
    /// Texels of the picture whose alpha is under this are cut out.
    pub cutoff: f32,
    /// Whether it is foliage of a conifer: the shade of the crown dims it, and it keeps
    /// the normal of the crown from either side.
    pub shaded: bool,
}

/// The pictures of the views, of the same layout.
pub struct Atlas {
    /// The colour, sRGB, with the coverage in the alpha.
    pub color: Picture,
    /// The normal in the space of the model, from -1..1 to 0..255, and in the alpha the
    /// share of the light from above that the rest of the model lets through to there.
    pub light: Picture,
    /// Half as wide and as high: of a Sun toward `+x`, `+z`, `-x` and `-z` of the model,
    /// the share that reaches there, which is what tells the side of a crown that the Sun
    /// is on from the one in its own shade.
    pub sides: Picture,
}

/// The texel of `picture` at `uv`, which repeats.
pub(super) fn sample(picture: &Picture, uv: Vec2) -> &[u8] {
    let [width, height] = picture.size.map(|side| side as usize);
    let uv = uv - uv.floor();
    let x = ((uv.x * width as f32) as usize).min(width - 1);
    let y = ((uv.y * height as f32) as usize).min(height - 1);
    &picture.rgba[4 * (y * width + x)..][..4]
}

/// The colour of the triangle of the corners `at` at the barycentric `weights`, or
/// nothing where the picture of its material is clear.
pub(super) fn texel(
    level: &Level,
    surface: &Surface,
    at: [usize; 3],
    weights: [f32; 3],
) -> Option<Vec3> {
    let color = Vec3::from(surface.color);
    let Some(map) = surface.map else {
        return Some(color);
    };
    let mut uv = Vec2::ZERO;
    for (&i, weight) in at.iter().zip(weights) {
        uv += Vec2::from(level.vertices[i].uv) * weight;
    }
    let texel = sample(map, uv * Vec2::from(surface.tiling));
    if f32::from(texel[3]) < surface.cutoff * 255.0 {
        return None;
    }
    let texel = [texel[0], texel[1], texel[2]].map(srgb_linear);
    Some(color * Vec3::from(texel))
}

/// The triangles of `level`, each with how its material looks and the places of its
/// corners among the vertices.
fn triangles<'a>(
    level: &'a Level,
    surfaces: &'a [Surface],
) -> impl Iterator<Item = (&'a Surface<'a>, [usize; 3])> {
    level.parts.iter().flat_map(move |part| {
        let run = &level.indices[part.first as usize..][..part.count as usize];
        let surface = surfaces.get(part.material as usize);
        surface.into_iter().flat_map(move |surface| {
            let triangles = run.as_chunks::<3>().0.iter();
            triangles.map(move |triangle| (surface, triangle.map(|index| index as usize)))
        })
    })
}

/// What stands in the light that comes from one direction: how far toward it the model
/// reaches over each texel of a plane that faces it.
struct Shadow {
    toward: Vec3,
    right: Vec3,
    up: Vec3,
    /// The least of `right` and of `-up` over the model, and the texels of a metre.
    low: Vec2,
    scale: f32,
    size: [usize; 2],
    depth: Vec<f32>,
}

impl Shadow {
    /// Of the model whose vertices are at `points`.
    fn new(level: &Level, surfaces: &[Surface], points: &[Vec3], toward: Vec3) -> Self {
        let right = toward.cross(Vec3::Y).normalize();
        let up = right.cross(toward);
        let flat = |p: &Vec3| Vec2::new(p.dot(right), -p.dot(up));
        let (low, high) = points.iter().map(flat).fold(
            (Vec2::splat(f32::MAX), Vec2::splat(f32::MIN)),
            |(low, high), p| (low.min(p), high.max(p)),
        );
        let extent = (high - low).max(Vec2::ZERO);
        let scale = (SKY_TEXELS - 1) as f32 / extent.max_element().max(1e-3);
        let mut canvas = Canvas::new([extent.x, extent.y].map(|e| (e * scale) as usize + 1));
        let corners: Vec<Vec3> = points
            .iter()
            .map(|p| ((flat(p) - low) * scale).extend(p.dot(toward)))
            .collect();
        for (surface, at) in triangles(level, surfaces) {
            canvas.triangle(at.map(|i| corners[i]), |_, weights| {
                texel(level, surface, at, weights)
            });
        }
        Self {
            toward,
            right,
            up,
            low,
            scale,
            size: canvas.size,
            depth: canvas.depth,
        }
    }

    /// Whether the light reaches `point`, which is on the model.
    fn reaches(&self, point: Vec3) -> bool {
        let flat = Vec2::new(point.dot(self.right), -point.dot(self.up));
        let place = ((flat - self.low) * self.scale).max(Vec2::ZERO);
        let x = (place.x as usize).min(self.size[0] - 1);
        let y = (place.y as usize).min(self.size[1] - 1);
        self.depth[y * self.size[0] + x] <= point.dot(self.toward) + SKY_BIAS / self.scale
    }
}

/// The directions from above, spread evenly over the half sphere.
fn sky() -> impl ParallelIterator<Item = Vec3> {
    let turn = PI * (3.0 - 5.0f32.sqrt());
    (0..SKY).into_par_iter().map(move |i| {
        let y = (i as f32 + 0.5) / SKY as f32;
        let (sin, cos) = (i as f32 * turn).sin_cos();
        let level = (1.0 - y * y).sqrt();
        Vec3::new(sin * level, y, cos * level)
    })
}

/// The share of the light from above that reaches `point`, over the directions that
/// its `normal` faces, each counted as much as it lights it: of the whole sky, then of
/// the half of it on each of `SIDES`, the more toward that side the more it counts.
fn lit(shadows: &[Shadow], point: Vec3, normal: Vec3) -> [f32; 5] {
    let (mut through, mut all) = ([0.0; 5], [0.0; 5]);
    for shadow in shadows {
        let facing = normal.dot(shadow.toward);
        if facing <= 0.0 {
            continue;
        }
        let reaches = shadow.reaches(point);
        for (i, (through, all)) in through.iter_mut().zip(&mut all).enumerate() {
            let near = match i {
                0 => 1.0,
                _ => shadow.toward.dot(SIDES[i - 1]).max(0.0).powi(2),
            };
            *all += facing * near;
            if reaches {
                *through += facing * near;
            }
        }
    }
    // What faces down takes none of it. A side that lights nothing that faces it has
    // what the whole sky has, which a Sun between two sides mixes it with.
    let sky = if all[0] > 0.0 {
        through[0] / all[0]
    } else {
        0.0
    };
    std::array::from_fn(|i| match i {
        _ if i > 0 && all[i] > 0.0 => through[i] / all[i],
        _ => sky,
    })
}

/// One view, its samples and what takes the light at each.
struct View {
    canvas: Canvas,
    normal: Vec<Vec3>,
    lit: Vec<[f32; 5]>,
}

/// How the samples of a view are laid out, for a cell of `cell` pixels.
#[derive(Clone, Copy)]
struct Layout {
    cell: [usize; 2],
    /// The samples kept clear along each side, and those that the model is drawn over.
    margin: Vec2,
    inner: Vec2,
}

impl Layout {
    fn of(width: u32) -> Self {
        let across = width as usize / VIEWS_AROUND;
        let cell = [across, 2 * across];
        let samples = Vec2::new(cell[0] as f32, cell[1] as f32) * SAMPLES as f32;
        let margin = samples
            * Vec2::new(
                MARGIN as f32 / CELL[0] as f32,
                MARGIN as f32 / CELL[1] as f32,
            );
        Self {
            cell,
            margin,
            inner: samples - 2.0 * margin,
        }
    }
}

/// Draws the view of `level`, whose vertices are at `points` from the foot of the axis
/// of `frame`, from the side `column` and the height `row`.
#[allow(clippy::too_many_arguments)]
fn view(
    level: &Level,
    surfaces: &[Surface],
    shadows: &[Shadow],
    points: &[Vec3],
    frame: &Frame,
    layout: Layout,
    column: usize,
    row: usize,
) -> View {
    let mut canvas = Canvas::new(layout.cell.map(|side| side * SAMPLES));
    let (margin, inner) = (layout.margin, layout.inner);
    let (sin_around, cos_around) = (column as f32 / VIEWS_AROUND as f32 * TAU).sin_cos();
    let elevation = row as f32 / (VIEWS_UP - 1) as f32 * FRAC_PI_2;
    let (sin_up, cos_up) = elevation.sin_cos();
    let right = Vec3::new(cos_around, 0.0, -sin_around);
    let toward = Vec3::new(sin_around * cos_up, sin_up, cos_around * cos_up);
    let up = Vec3::new(-sin_around * sin_up, cos_up, -cos_around * sin_up);
    let [low, high] = frame.reach(elevation);
    let corners: Vec<Vec3> = points
        .iter()
        .map(|p| {
            Vec3::new(
                margin.x + (p.dot(right) / (2.0 * frame.radius) + 0.5) * inner.x,
                margin.y + (high - p.dot(up)) / (high - low) * inner.y,
                p.dot(toward),
            )
        })
        .collect();
    let mut normal = vec![Vec3::ZERO; canvas.depth.len()];
    for (surface, at) in triangles(level, surfaces) {
        let normals = at.map(|i| Vec3::from(level.vertices[i].normal));
        // Foliage keeps the normal of the crown; of the rest, a back that is seen is
        // lit as the side that it is. Which side of the triangle is its front follows
        // from its normals, not from its winding.
        let [a, b, c] = at.map(|i| points[i]);
        let mut face = (b - a).cross(c - a);
        if face.dot(normals.iter().sum()) < 0.0 {
            face = -face;
        }
        // As `inside` in shaders/bump.hlsli: only what the normal has along the face turns
        // round, so that leaves whose normals follow the crown keep the light from above.
        let across = (!surface.shaded && face.dot(toward) < 0.0).then(|| face.normalize_or_zero());
        canvas.triangle(at.map(|i| corners[i]), |sample, weights| {
            let mut color = texel(level, surface, at, weights)?;
            if surface.shaded && !level.shades.is_empty() {
                let shade: f32 = at
                    .iter()
                    .zip(weights)
                    .map(|(&i, weight)| level.shades[i] * weight)
                    .sum();
                color *= SHADE_DEEP + (SHADE_OPEN - SHADE_DEEP) * shade;
            }
            let mixed: Vec3 = normals.iter().zip(weights).map(|(n, w)| *n * w).sum();
            let seen = across.map_or(mixed, |face| mixed - face * (2.0 * mixed.dot(face)));
            normal[sample] = seen.normalize_or(Vec3::Y);
            Some(color)
        });
    }
    // Where each sample that was drawn is, and how much light reaches it.
    let across = canvas.size[0];
    let lit = (canvas.depth.iter().zip(&normal).enumerate())
        .map(|(i, (&depth, &normal))| {
            if depth == f32::MIN {
                return [0.0; 5];
            }
            let x = ((i % across) as f32 + 0.5 - margin.x) / inner.x - 0.5;
            let y = ((i / across) as f32 + 0.5 - margin.y) / inner.y;
            let point =
                right * (x * 2.0 * frame.radius) + up * (high - y * (high - low)) + toward * depth;
            lit(shadows, point, normal)
        })
        .collect();
    View {
        canvas,
        normal,
        lit,
    }
}

impl View {
    /// The cells of the three pictures of this view, of `cell` pixels, the last of half
    /// that.
    fn cells(&self, cell: [usize; 2]) -> [Vec<u8>; 3] {
        let mut color = vec![0; 4 * cell[0] * cell[1]];
        let mut covered_at = Vec::new();
        let (mut normals, mut lits, mut count) = (Vec3::ZERO, 0.0, 0);
        let half = cell.map(|side| side / 2);
        // For each texel of the sides, their sum over its samples and how many they are.
        let mut sides = vec![([0.0; 4], 0); half[0] * half[1]];
        for y in 0..cell[1] {
            for x in 0..cell[0] {
                let (mean, covered) = self.canvas.pixel(x, y, SAMPLES);
                if covered == 0 {
                    continue;
                }
                // Half of the samples or more keep a pixel under the alpha test.
                let samples = SAMPLES * SAMPLES;
                let alpha = ((covered * 255 + samples / 2) / samples) as u8;
                let place = y * cell[0] + x;
                color[4 * place..][..4].copy_from_slice(&[
                    srgb_byte(mean.x),
                    srgb_byte(mean.y),
                    srgb_byte(mean.z),
                    alpha,
                ]);
                let (mut normal, mut lit) = (Vec3::ZERO, 0.0);
                let side = &mut sides[y / 2 * half[0] + x / 2];
                for i in (0..samples).map(|s| {
                    (y * SAMPLES + s / SAMPLES) * self.canvas.size[0] + x * SAMPLES + s % SAMPLES
                }) {
                    if self.canvas.depth[i] > f32::MIN {
                        normal += self.normal[i];
                        lit += self.lit[i][0];
                        for (sum, &of) in side.0.iter_mut().zip(&self.lit[i][1..]) {
                            *sum += of;
                        }
                    }
                }
                side.1 += covered;
                normals += normal;
                lits += lit;
                count += covered;
                covered_at.push((place, normal, lit / covered as f32));
            }
        }
        // The clear texels hold what the others do on average, which the smaller
        // pictures that are made of the atlas mix them with.
        let mean = if count > 0 {
            packed(normals, lits / count as f32)
        } else {
            packed(Vec3::Y, 1.0)
        };
        let mut light = vec![mean; cell[0] * cell[1]];
        for (place, normal, lit) in covered_at {
            light[place] = packed(normal, lit);
        }
        let mean: [f32; 4] = std::array::from_fn(|k| {
            let sum: f32 = sides.iter().map(|(sum, _)| sum[k]).sum();
            if count > 0 {
                sum / count as f32
            } else {
                1.0
            }
        });
        let sides: Vec<[u8; 4]> = sides
            .into_iter()
            .map(|(sum, covered)| match covered {
                0 => mean.map(byte),
                _ => sum.map(|sum| byte(sum / covered as f32)),
            })
            .collect();
        [color, light.into_flattened(), sides.into_flattened()]
    }
}

/// From 0..1 to 0..255.
fn byte(value: f32) -> u8 {
    (value * 255.0).round() as u8
}

/// A texel of the picture of the light.
fn packed(normal: Vec3, lit: f32) -> [u8; 4] {
    let [x, y, z] = (normal.normalize_or(Vec3::Y) * 0.5 + 0.5).to_array();
    [x, y, z, lit].map(byte)
}

/// The atlas of the views of `level`, pictures of `VIEWS_AROUND` by `VIEWS_UP` cells,
/// `width` pixels wide. `surfaces` are in the order of the materials that the parts of
/// the level name.
pub fn atlas(level: &Level, surfaces: &[Surface], frame: &Frame, width: u32) -> Atlas {
    let layout = Layout::of(width);
    let cell = layout.cell;
    let size = [VIEWS_AROUND * cell[0], VIEWS_UP * cell[1]];
    let foot = Vec3::new(frame.axis.x, 0.0, frame.axis.y);
    let points: Vec<Vec3> = level
        .vertices
        .iter()
        .map(|v| Vec3::from(v.position) - foot)
        .collect();
    let shadows: Vec<Shadow> = sky()
        .map(|toward| Shadow::new(level, surfaces, &points, toward))
        .collect();
    let views: Vec<[Vec<u8>; 3]> = (0..VIEWS_AROUND * VIEWS_UP)
        .into_par_iter()
        .map(|at| {
            let (column, row) = (at % VIEWS_AROUND, at / VIEWS_AROUND);
            view(
                level, surfaces, &shadows, &points, frame, layout, column, row,
            )
            .cells(cell)
        })
        .collect();
    let [mut color, light, sides] = [0, 1, 2].map(|which| {
        // The last is of half the size.
        let shrunk = if which == 2 { 2 } else { 1 };
        let cell = cell.map(|side| side / shrunk);
        let size = size.map(|side| side / shrunk);
        let mut atlas = Texture::new(size.map(|side| side as u32));
        for (at, cells) in views.iter().enumerate() {
            let left = at % VIEWS_AROUND * cell[0];
            let top = at / VIEWS_AROUND * cell[1];
            for (y, line) in cells[which].chunks_exact(4 * cell[0]).enumerate() {
                let start = 4 * ((top + y) * size[0] + left);
                atlas.rgba[start..start + line.len()].copy_from_slice(line);
            }
        }
        atlas
    });
    // The colour of what is clear is read by the filtering at the edges.
    color.bleed();
    let picture = |atlas: Texture| Picture {
        size: atlas.size,
        rgba: atlas.rgba,
    };
    Atlas {
        color: picture(color),
        light: picture(light),
        sides: picture(sides),
    }
}

/// The quad of the billboard of `frame`, all of the material `material`.
///
/// The shaders make its corners anew, so what it holds is what they need: a corner is
/// at a side of the axis and at the bottom or the top, its `uv` says which (0, 0 is the
/// top left of a view), and its normal is not one, but the radius, the bottom and the
/// top of the frame.
pub fn quad(frame: &Frame, material: u32) -> Level {
    let normal = [frame.radius, frame.bottom, frame.top];
    let vertices = [[0.0, 0.0], [1.0, 0.0], [1.0, 1.0], [0.0, 1.0]]
        .map(|[across, down]: [f32; 2]| Vertex {
            position: [
                frame.axis.x + (2.0 * across - 1.0) * frame.radius,
                if down == 0.0 { frame.top } else { frame.bottom },
                frame.axis.y,
            ],
            normal,
            uv: [across, down],
        })
        .to_vec();
    Level {
        vertices,
        indices: vec![0, 3, 2, 0, 2, 1],
        parts: vec![Part {
            material,
            first: 0,
            count: 6,
        }],
        ..Level::default()
    }
}

/// The material that wears the atlas whose colours are at the place `picture` of the
/// pictures, with its light and its sides right after. Its normal map is the picture of
/// the light and its surface map that of the sides, which the shaders of a billboard
/// read as `Atlas` says.
pub fn material(picture: u32, roughness: f32) -> Material {
    Material {
        name: MATERIAL_NAME.into(),
        color: [1.0; 3],
        roughness,
        cutoff: CUTOFF,
        double_sided: true,
        color_map: Some(picture),
        normal_map: Some(picture + 1),
        surface_map: Some(picture + 2),
        shading: Shading::Billboard,
        ..Material::default()
    }
}

/// Gives `model` one more level: the billboard that wears `atlas`, drawn from the
/// finest level in `frame`.
pub fn append(model: &mut Model, frame: &Frame, atlas: Atlas) {
    // One roughness stands for all: the one of the surfaces, or else that of a matte one.
    let roughness = model
        .own_materials()
        .map(|material| material.roughness)
        .reduce(f32::max)
        .unwrap_or(1.0);
    let place = model.materials.len() as u32;
    model
        .materials
        .push(material(model.pictures.len() as u32, roughness));
    model
        .pictures
        .extend([atlas.color, atlas.light, atlas.sides]);
    let mut level = quad(frame, place);
    if !model.levels.iter().all(|level| level.skins.is_empty()) {
        // The bones do not move a billboard.
        level.skins = vec![super::model::Skin::NONE; level.vertices.len()];
    }
    model.levels.push(level);
}

#[cfg(test)]
mod tests {
    use super::*;

    /// An upright square that faces `+z`, two metres wide and high, standing on the
    /// ground: red on its `-x` half and green on its `+x` half.
    fn square() -> Level {
        let mut level = Level::default();
        for (half, material) in [(-1.0, 0), (0.0, 1)] {
            let first = level.vertices.len() as u32;
            for [x, y] in [[0.0, 0.0], [1.0, 0.0], [1.0, 2.0], [0.0, 2.0]] {
                level.vertices.push(Vertex {
                    position: [half + x, y, 0.0],
                    normal: [0.0, 0.0, 1.0],
                    uv: [0.0, 0.0],
                });
            }
            level.parts.push(Part {
                material,
                first: level.indices.len() as u32,
                count: 6,
            });
            level.indices.extend([0, 1, 2, 0, 2, 3].map(|i| first + i));
        }
        level
    }

    /// Each view is in its cell and has the sides of the model where the camera of that
    /// view sees them.
    #[test]
    fn the_atlas_holds_the_views_of_the_model() {
        let level = square();
        let frame = Frame::of(&level);
        assert_eq!((frame.radius, frame.bottom, frame.top), (1.0, 0.0, 2.0));
        let flat = |color| Surface {
            color,
            map: None,
            tiling: [1.0; 2],
            cutoff: 0.0,
            shaded: false,
        };
        let surfaces = [flat([1.0, 0.0, 0.0]), flat([0.0, 1.0, 0.0])];
        let Atlas {
            color: atlas,
            light,
            sides,
        } = atlas(&level, &surfaces, &frame, WIDTH);
        assert_eq!(atlas.size, [2048, 1024]);
        assert_eq!(light.size, atlas.size);
        assert_eq!(sides.size, [1024, 512]);
        let at = |column: usize, row: usize, x: usize, y: usize| {
            let place = (row * CELL[1] + y) * atlas.size[0] as usize + column * CELL[0] + x;
            <[u8; 4]>::try_from(&atlas.rgba[4 * place..][..4]).unwrap()
        };
        let (left, right, middle) = (CELL[0] / 4, 3 * CELL[0] / 4, CELL[1] / 2);
        // From +z, red is on the left.
        assert_eq!(at(0, 0, left, middle), [255, 0, 0, 255]);
        assert_eq!(at(0, 0, right, middle), [0, 255, 0, 255]);
        // From -z, on the right.
        assert_eq!(at(VIEWS_AROUND / 2, 0, left, middle), [0, 255, 0, 255]);
        assert_eq!(at(VIEWS_AROUND / 2, 0, right, middle), [255, 0, 0, 255]);
        // Edge on, and straight above, it covers nothing that can be seen.
        assert_eq!(at(VIEWS_AROUND / 4, 0, left, middle)[3], 0);
        assert_eq!(at(0, VIEWS_UP - 1, left, middle)[3], 0);
        // The margin stays clear.
        assert_eq!(at(0, 0, 0, middle)[3], 0);
        // Nothing stands before the square, which faces `+z` from either side of it.
        let taken = |column: usize, x: usize| {
            let place = middle * atlas.size[0] as usize + column * CELL[0] + x;
            <[u8; 4]>::try_from(&light.rgba[4 * place..][..4]).unwrap()
        };
        for (column, z) in [(0, 255), (VIEWS_AROUND / 2, 0)] {
            let [x, y, normal, lit] = taken(column, left);
            assert_eq!([x, y, normal], [128, 128, z]);
            // It takes all of the light, but for some of that which grazes it.
            assert!(lit > 250, "{lit}");
        }
    }

    /// A level square hides the one under it from the light, and foliage keeps its
    /// normal from either side.
    #[test]
    fn the_light_of_a_texel_is_dimmed_by_what_stands_above_it() {
        let mut level = Level::default();
        for y in [1.0, 2.0] {
            let first = level.vertices.len() as u32;
            for [x, z] in [[-1.0, -1.0], [1.0, -1.0], [1.0, 1.0], [-1.0, 1.0]] {
                level.vertices.push(Vertex {
                    position: [x, y, z],
                    normal: [0.0, 1.0, 0.0],
                    uv: [0.0, 0.0],
                });
            }
            level.indices.extend([0, 1, 2, 0, 2, 3].map(|i| first + i));
        }
        level.parts.push(Part {
            material: 0,
            first: 0,
            count: 12,
        });
        let surfaces = [Surface {
            color: [1.0; 3],
            map: None,
            tiling: [1.0; 2],
            cutoff: 0.0,
            shaded: true,
        }];
        let points: Vec<Vec3> = level.vertices.iter().map(|v| v.position.into()).collect();
        let shadows: Vec<Shadow> = sky()
            .map(|toward| Shadow::new(&level, &surfaces, &points, toward))
            .collect();
        let [under, ..] = lit(&shadows, Vec3::new(0.0, 1.0, 0.0), Vec3::Y);
        let [over, ..] = lit(&shadows, Vec3::new(0.0, 2.0, 0.0), Vec3::Y);
        assert!(under < 0.5, "{under}");
        assert!(over > 0.99, "{over}");
        // At the edge toward `+x` of the lower square, a Sun on that side passes by the
        // upper one, and a Sun on the other side does not.
        let [_, east, _, west, _] = lit(&shadows, Vec3::new(0.9, 1.0, 0.0), Vec3::Y);
        assert!(east > west + 0.4, "{east} {west}");
    }
}
