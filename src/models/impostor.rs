//! The billboard of a model: one quad that the shaders turn to the camera, which wears
//! the view of the model that is nearest to the one the camera has of it. The views are
//! in one picture, an atlas of colours with the coverage in the alpha, drawn here on the
//! CPU from the finest level. CPU only, no Direct3D.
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
use std::f32::consts::{FRAC_PI_2, TAU};

/// The sides that the model is seen from, evenly around it from `+z` toward `+x`.
pub const VIEWS_AROUND: usize = 16;
/// The heights that it is seen from, evenly from level to straight above.
pub const VIEWS_UP: usize = 4;
/// The size of one view in the atlas, in pixels.
pub const CELL: [usize; 2] = [128, 256];
/// The pixels kept clear along each side of a view, so that the smaller pictures that
/// are made of the atlas do not mix one view with the next too soon.
pub const MARGIN: usize = 3;
/// What a view covers of its cell.
pub const INNER: [usize; 2] = [CELL[0] - 2 * MARGIN, CELL[1] - 2 * MARGIN];
/// The alpha under which a texel of the atlas is cut out.
pub const CUTOFF: f32 = 0.5;
/// The samples across and down each pixel of a view.
const SAMPLES: usize = 2;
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
    /// Whether the shade of the crown of a conifer dims it.
    pub shaded: bool,
}

/// The texel of `picture` at `uv`, which repeats.
fn sample(picture: &Picture, uv: Vec2) -> &[u8] {
    let [width, height] = picture.size.map(|side| side as usize);
    let uv = uv - uv.floor();
    let x = ((uv.x * width as f32) as usize).min(width - 1);
    let y = ((uv.y * height as f32) as usize).min(height - 1);
    &picture.rgba[4 * (y * width + x)..][..4]
}

/// Draws the view of `level` from the side `column` and the height `row`.
fn view(level: &Level, surfaces: &[Surface], frame: &Frame, column: usize, row: usize) -> Canvas {
    let mut canvas = Canvas::new(INNER.map(|side| side * SAMPLES));
    let [width, height] = canvas.size.map(|side| side as f32);
    let (sin_around, cos_around) = (column as f32 / VIEWS_AROUND as f32 * TAU).sin_cos();
    let elevation = row as f32 / (VIEWS_UP - 1) as f32 * FRAC_PI_2;
    let (sin_up, cos_up) = elevation.sin_cos();
    let right = Vec3::new(cos_around, 0.0, -sin_around);
    let toward = Vec3::new(sin_around * cos_up, sin_up, cos_around * cos_up);
    let up = Vec3::new(-sin_around * sin_up, cos_up, -cos_around * sin_up);
    let [low, high] = frame.reach(elevation);
    let foot = Vec3::new(frame.axis.x, 0.0, frame.axis.y);
    let corners: Vec<Vec3> = level
        .vertices
        .iter()
        .map(|v| {
            let p = Vec3::from(v.position) - foot;
            Vec3::new(
                (p.dot(right) / (2.0 * frame.radius) + 0.5) * width,
                (high - p.dot(up)) / (high - low) * height,
                p.dot(toward),
            )
        })
        .collect();
    for part in &level.parts {
        let Some(surface) = surfaces.get(part.material as usize) else {
            continue;
        };
        let run = &level.indices[part.first as usize..][..part.count as usize];
        for triangle in run.as_chunks::<3>().0 {
            let at = triangle.map(|index| index as usize);
            canvas.triangle(at.map(|i| corners[i]), |weights| {
                let mut color = Vec3::from(surface.color);
                if let Some(map) = surface.map {
                    let mut uv = Vec2::ZERO;
                    for (&i, weight) in at.iter().zip(weights) {
                        uv += Vec2::from(level.vertices[i].uv) * weight;
                    }
                    let texel = sample(map, uv * Vec2::from(surface.tiling));
                    if f32::from(texel[3]) < surface.cutoff * 255.0 {
                        return None;
                    }
                    color *= Vec3::new(
                        srgb_linear(texel[0]),
                        srgb_linear(texel[1]),
                        srgb_linear(texel[2]),
                    );
                }
                if surface.shaded && !level.shades.is_empty() {
                    let shade: f32 = at
                        .iter()
                        .zip(weights)
                        .map(|(&i, weight)| level.shades[i] * weight)
                        .sum();
                    color *= SHADE_DEEP + (SHADE_OPEN - SHADE_DEEP) * shade;
                }
                Some(color)
            });
        }
    }
    canvas
}

/// The atlas of the views of `level`, a picture of `VIEWS_AROUND` by `VIEWS_UP` cells.
/// `surfaces` are in the order of the materials that the parts of the level name.
pub fn atlas(level: &Level, surfaces: &[Surface], frame: &Frame) -> Picture {
    let size = [VIEWS_AROUND * CELL[0], VIEWS_UP * CELL[1]];
    let mut atlas = Texture::new(size.map(|side| side as u32));
    let views: Vec<Vec<u8>> = (0..VIEWS_AROUND * VIEWS_UP)
        .into_par_iter()
        .map(|at| {
            let canvas = view(level, surfaces, frame, at % VIEWS_AROUND, at / VIEWS_AROUND);
            let mut pixels = vec![0; 4 * INNER[0] * INNER[1]];
            for y in 0..INNER[1] {
                for x in 0..INNER[0] {
                    let (color, covered) = canvas.pixel(x, y, SAMPLES);
                    if covered == 0 {
                        continue;
                    }
                    // Half of the samples or more keep a pixel under the alpha test.
                    let samples = SAMPLES * SAMPLES;
                    let alpha = ((covered * 255 + samples / 2) / samples) as u8;
                    pixels[4 * (y * INNER[0] + x)..][..4].copy_from_slice(&[
                        srgb_byte(color.x),
                        srgb_byte(color.y),
                        srgb_byte(color.z),
                        alpha,
                    ]);
                }
            }
            pixels
        })
        .collect();
    for (at, pixels) in views.iter().enumerate() {
        let left = at % VIEWS_AROUND * CELL[0] + MARGIN;
        let top = at / VIEWS_AROUND * CELL[1] + MARGIN;
        for (y, line) in pixels.as_chunks::<{ 4 * INNER[0] }>().0.iter().enumerate() {
            let start = 4 * ((top + y) * size[0] + left);
            atlas.rgba[start..start + line.len()].copy_from_slice(line);
        }
    }
    // The colour of what is clear is read by the filtering at the edges.
    atlas.bleed();
    Picture {
        size: atlas.size,
        rgba: atlas.rgba,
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

/// The material that wears the atlas at the place `picture` of the pictures.
pub fn material(picture: u32, roughness: f32) -> Material {
    Material {
        name: MATERIAL_NAME.into(),
        color: [1.0; 3],
        roughness,
        cutoff: CUTOFF,
        double_sided: true,
        color_map: Some(picture),
        shading: Shading::Billboard,
        ..Material::default()
    }
}

/// Makes the level `at` of `model` the billboard that wears `atlas`, drawn from the
/// finest level in `frame`: the levels from there on are dropped.
pub fn replace(model: &mut Model, at: usize, frame: &Frame, atlas: Picture) {
    // One roughness stands for all: the one of the surfaces, or else that of a matte one.
    let roughness = model
        .materials
        .iter()
        .map(|material| material.roughness)
        .reduce(f32::max)
        .unwrap_or(1.0);
    let place = model.materials.len() as u32;
    model
        .materials
        .push(material(model.pictures.len() as u32, roughness));
    model.pictures.push(atlas);
    let mut level = quad(frame, place);
    if !model.levels.iter().all(|level| level.skins.is_empty()) {
        // The bones do not move a billboard.
        level.skins = vec![super::model::Skin::NONE; level.vertices.len()];
    }
    model.levels.truncate(at);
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
        let atlas = atlas(&level, &surfaces, &frame);
        assert_eq!(atlas.size, [2048, 1024]);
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
    }
}
