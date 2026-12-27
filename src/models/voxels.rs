//! A level of detail made of voxels: the surface of the finest level is cut into the boxes
//! of a grid, each box that holds enough of it becomes a voxel of one colour, and the
//! faces of the voxels that can be seen from outside (`sight.rs`) become the mesh. The faces of a plane
//! are joined into rectangles whatever their colours: pictures have one texel for each
//! face, read as it is (`modelTexel`, `model.hlsl`). CPU only, no Direct3D.

mod sight;

use super::{
    impostor::{sample, texel, Surface},
    model::{
        Level, Material, Part, Picture, Shading, Skin, Vertex, MAX_PICTURE_SIDE, MAX_TRIANGLES,
    },
};
use crate::trees::texture::srgb_byte;
use glam::{UVec3, Vec2, Vec3};
use rayon::prelude::*;
use sight::Sight;

/// The most voxels along a side of a grid.
pub const MOST_A_SIDE: u32 = 256;
/// The name of the material that wears the colours.
pub const MATERIAL_NAME: &str = "Voxels";
/// The samples along a side of a voxel: the surface is looked at every quarter of one.
const SAMPLES_A_SIDE: f32 = 4.0;
/// The most samples along a side of a triangle.
const MOST_SAMPLES: u32 = 2048;
/// How far inside its texel the picture of a face ends, in texels, so that the edge of a
/// rectangle does not read the one of another.
const TEXEL_MARGIN: f32 = 0.01;
/// The least that the normal of a face lit as the surface leans out of the face.
const LEAST_OUTWARD: f32 = 0.2;

/// How finely a model is cut into voxels.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Grid {
    /// Cubes, so many of them along the longest side of the model.
    Cubes(u32),
    /// So many voxels across, up and along the model, whatever their shape.
    Counts([u32; 3]),
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub struct Voxels {
    pub grid: Grid,
    /// How much of the face of a voxel the surface in it must cover for the voxel to be
    /// there, in percent.
    pub coverage: u32,
    /// The voxels are lit as the surface that they stand for, instead of as boxes.
    pub smooth: bool,
}

impl Voxels {
    pub const DEFAULT: Self = Self {
        grid: Grid::Cubes(32),
        coverage: 15,
        smooth: false,
    };
}

impl Default for Voxels {
    fn default() -> Self {
        Self::DEFAULT
    }
}

/// Where a grid lies around a model.
#[derive(Clone, Copy, PartialEq, Debug)]
pub struct Layout {
    /// Across, up and along.
    pub counts: [u32; 3],
    /// The least corner of the grid.
    pub origin: Vec3,
    /// The size of one voxel.
    pub cell: Vec3,
}

impl Grid {
    /// The grid around the box from `min` to `max`, which stands on the bottom of it.
    pub fn layout(self, min: Vec3, max: Vec3) -> Layout {
        let extent = (max - min).max(Vec3::ZERO);
        let longest = extent.max_element().max(1e-3);
        let (counts, cell) = match self {
            Self::Cubes(most) => {
                let most = most.clamp(1, MOST_A_SIDE);
                let side = longest / most as f32;
                // A side that is a whole number of voxels long does not get one more.
                let count = |length: f32| ((length / side - 1e-3).ceil() as u32).clamp(1, most);
                (extent.to_array().map(count), Vec3::splat(side))
            }
            Self::Counts(counts) => {
                let counts = counts.map(|count| count.clamp(1, MOST_A_SIDE));
                let cell = extent.max(Vec3::splat(longest * 1e-3)) / UVec3::from(counts).as_vec3();
                (counts, cell)
            }
        };
        let size = cell * UVec3::from(counts).as_vec3();
        let middle = (min + max) * 0.5;
        Layout {
            counts,
            origin: Vec3::new(middle.x - size.x * 0.5, min.y, middle.z - size.z * 0.5),
            cell,
        }
    }
}

/// How the triangles of one material look to the voxels.
pub struct Look<'a> {
    pub surface: Surface<'a>,
    pub roughness: f32,
    pub metal: f32,
    /// Pictures that multiply the two, and the channel of each that is read.
    pub roughness_map: Option<(&'a Picture, usize)>,
    pub metal_map: Option<(&'a Picture, usize)>,
}

/// A level of voxels.
pub struct Voxelized {
    /// Its parts wear the material 0.
    pub level: Level,
    /// The colours, sRGB, one texel for each face.
    pub color: Picture,
    /// The roughness of each in the green, its metal in the blue; one texel for all if
    /// they are alike.
    pub surface: Picture,
    /// If the voxels are lit as the surface that they stand for, its normal at each face,
    /// in the basis of the face: along the picture, down it, and out of the face.
    pub normals: Option<Picture>,
    /// How many voxels the surface fills.
    pub count: usize,
}

/// What the samples in one box of the grid add up to.
#[derive(Clone, Copy, Default)]
struct Cell {
    area: f32,
    color: Vec3,
    normal: Vec3,
    roughness: f32,
    metal: f32,
    /// The vertex whose bones it follows, and the area of the sample that gave it.
    skin: (u32, f32),
}

/// The boxes that the surface passes through.
struct Cells {
    layout: Layout,
    /// For each box of the grid, its place in `held`, plus one; 0 for none.
    places: Vec<u32>,
    held: Vec<(usize, Cell)>,
}

impl Cells {
    fn index(&self, [x, y, z]: [u32; 3]) -> usize {
        let [across, up, _] = self.layout.counts.map(|count| count as usize);
        x as usize + across * (y as usize + up * z as usize)
    }

    fn at(&mut self, point: Vec3) -> &mut Cell {
        let place = (point - self.layout.origin) / self.layout.cell;
        let place = std::array::from_fn(|axis| {
            (place[axis].max(0.0) as u32).min(self.layout.counts[axis] - 1)
        });
        let index = self.index(place);
        if self.places[index] == 0 {
            self.held.push((index, Cell::default()));
            self.places[index] = self.held.len() as u32;
        }
        &mut self.held[self.places[index] as usize - 1].1
    }
}

/// Adds the surface of the triangle of the vertices `at` to the boxes that it passes
/// through, a sample at a time.
fn add(cells: &mut Cells, level: &Level, look: &Look, at: [usize; 3]) {
    let vertices = at.map(|i| level.vertices[i]);
    let [a, b, c] = vertices.map(|v| Vec3::from(v.position));
    let cross = (b - a).cross(c - a);
    let area = cross.length() * 0.5;
    if !(area > 0.0 && area.is_finite()) {
        return;
    }
    // Which side of the triangle is its front follows from its normals.
    let normals = vertices.map(|v| Vec3::from(v.normal));
    let mut face = cross.normalize_or_zero();
    if face.dot(normals.iter().sum()) < 0.0 {
        face = -face;
    }
    let least = cells.layout.cell.min_element();
    let longest = a.distance(b).max(b.distance(c)).max(c.distance(a));
    let along = ((longest * SAMPLES_A_SIDE / least).ceil() as u32).clamp(1, MOST_SAMPLES);
    let weight = area / (along * along) as f32;
    // A surface that lies between two boxes is taken for the one that it closes.
    let inward = face * least * 1e-3;
    let mut sampled = |u: f32, v: f32| {
        let weights = [1.0 - u - v, u, v];
        let Some(color) = texel(level, &look.surface, at, weights) else {
            return;
        };
        let mut uv = Vec2::ZERO;
        for (vertex, part) in vertices.iter().zip(weights) {
            uv += Vec2::from(vertex.uv) * part;
        }
        let uv = uv * Vec2::from(look.surface.tiling);
        let read = |map: Option<(&Picture, usize)>| {
            map.map_or(1.0, |(picture, channel)| {
                f32::from(sample(picture, uv)[channel.min(3)]) / 255.0
            })
        };
        let cell = cells.at(a * weights[0] + b * weights[1] + c * weights[2] - inward);
        cell.area += weight;
        cell.color += color * weight;
        for (normal, part) in normals.iter().zip(weights) {
            cell.normal += *normal * (part * weight);
        }
        cell.roughness += look.roughness * read(look.roughness_map) * weight;
        cell.metal += look.metal * read(look.metal_map) * weight;
        if weight > cell.skin.1 {
            let nearest = (0..3).max_by(|&i, &j| weights[i].total_cmp(&weights[j]));
            cell.skin = (at[nearest.unwrap_or(0)] as u32, weight);
        }
    };
    let step = 1.0 / along as f32;
    for i in 0..along {
        for j in 0..along - i {
            // The middles of the small triangles that stand as the large one does, and
            // of those between them.
            sampled((i as f32 + 1.0 / 3.0) * step, (j as f32 + 1.0 / 3.0) * step);
            if j + 1 < along - i {
                sampled((i as f32 + 2.0 / 3.0) * step, (j as f32 + 2.0 / 3.0) * step);
            }
        }
    }
}

/// A voxel as it is drawn.
#[derive(Clone, Copy)]
struct Voxel {
    color: [u8; 3],
    /// Its roughness and its metal.
    surface: [u8; 2],
    /// The normal of the surface in it.
    normal: Vec3,
    skin: Skin,
}

/// A run of faces that look one way in one plane, which are drawn as one rectangle: the
/// plane is at the `slice` of the `axis`, and it runs along the two other axes.
struct Rectangle {
    axis: usize,
    forward: bool,
    slice: usize,
    /// Its first face and its size, along the axes after `axis`.
    first: [usize; 2],
    size: [usize; 2],
    /// Its place in the pictures.
    texel: [usize; 2],
}

/// The rectangles that cover the faces of `mask`, of so many columns, and only them: each
/// face has the bones that move it, which all those of a rectangle share. `down` tries
/// each rectangle downward before across. Takes the faces out of `mask`.
fn covering(mask: &mut [Option<Skin>], columns: usize, down: bool) -> Vec<[usize; 4]> {
    let rows = mask.len() / columns;
    let [along, lines] = if down {
        [rows, columns]
    } else {
        [columns, rows]
    };
    let index = |at: usize, line: usize| {
        if down {
            at * columns + line
        } else {
            line * columns + at
        }
    };
    let mut found = Vec::new();
    for line in 0..lines {
        for at in 0..along {
            let Some(skin) = mask[index(at, line)] else {
                continue;
            };
            let length = 1
                + (at + 1..along)
                    .take_while(|&x| mask[index(x, line)] == Some(skin))
                    .count();
            let width = 1
                + (line + 1..lines)
                    .take_while(|&y| (at..at + length).all(|x| mask[index(x, y)] == Some(skin)))
                    .count();
            for y in line..line + width {
                for x in at..at + length {
                    mask[index(x, y)] = None;
                }
            }
            found.push(if down {
                [line, at, width, length]
            } else {
                [at, line, length, width]
            });
        }
    }
    found
}

/// Gives each rectangle its place in pictures of the size that is returned: in rows, the
/// tallest first.
fn packed(rectangles: &mut [Rectangle]) -> Result<[usize; 2], String> {
    let most = MAX_PICTURE_SIDE as usize;
    let faces: usize = rectangles.iter().map(|r| r.size[0] * r.size[1]).sum();
    let widest = rectangles.iter().map(|r| r.size[0]).max().unwrap_or(1);
    let side = (faces as f32).sqrt().ceil() as usize;
    let mut width = side.max(widest).max(1).next_power_of_two().min(most);
    let mut order: Vec<usize> = (0..rectangles.len()).collect();
    order.sort_by_key(|&i| {
        let [across, down] = rectangles[i].size;
        std::cmp::Reverse((down, across))
    });
    loop {
        let [mut x, mut y, mut tall] = [0; 3];
        for &i in &order {
            let [across, down] = rectangles[i].size;
            if x + across > width {
                [x, y, tall] = [0, y + tall, 0];
            }
            rectangles[i].texel = [x, y];
            x += across;
            tall = tall.max(down);
        }
        let height = (y + tall).max(1).next_power_of_two();
        if height <= most {
            return Ok([width, height]);
        }
        if width == most {
            return Err("The voxels have too many faces for their pictures.".into());
        }
        width *= 2;
    }
}

/// The voxels of `level` in the box from `min` to `max`. `looks` are in the order of the
/// materials that the parts of the level name.
pub fn voxelize(
    level: &Level,
    looks: &[Look],
    [min, max]: [Vec3; 2],
    voxels: Voxels,
) -> Result<Voxelized, String> {
    let layout = voxels.grid.layout(min, max);
    let [across, up, along] = layout.counts.map(|count| count as usize);
    let mut cells = Cells {
        layout,
        places: vec![0; across * up * along],
        held: Vec::new(),
    };
    for part in &level.parts {
        let Some(look) = looks.get(part.material as usize) else {
            continue;
        };
        let run = &level.indices[part.first as usize..][..part.count as usize];
        for triangle in run.as_chunks::<3>().0 {
            add(&mut cells, level, look, triangle.map(|i| i as usize));
        }
    }

    let size = layout.cell;
    let face = (size.x * size.y + size.y * size.z + size.z * size.x) / 3.0;
    let least = face * voxels.coverage as f32 / 100.0;
    let filled: Vec<(usize, Cell)> = (cells.held.iter())
        .filter(|(_, cell)| cell.area >= least)
        .copied()
        .collect();
    let byte = |value: f32| (value.clamp(0.0, 1.0) * 255.0).round() as u8;
    let held: Vec<Voxel> = filled
        .iter()
        .map(|(_, cell)| Voxel {
            color: (cell.color / cell.area).to_array().map(srgb_byte),
            surface: [
                byte(cell.roughness / cell.area),
                byte(cell.metal / cell.area),
            ],
            normal: cell.normal.normalize_or_zero(),
            skin: (level.skins.get(cell.skin.0 as usize))
                .copied()
                .unwrap_or(Skin::NONE),
        })
        .collect();

    // Which boxes are voxels, and which of the others the outside reaches: a face that
    // only looks into the model is never seen. The grid has one box more on every side.
    let dims = [across + 2, up + 2, along + 2];
    let strides = [1, dims[0], dims[0] * dims[1]];
    let at =
        |place: [usize; 3]| place[0] * strides[0] + place[1] * strides[1] + place[2] * strides[2];
    const OUTSIDE: u32 = u32::MAX;
    // 0 for an empty box that is not known to be outside, else a voxel plus one.
    let mut boxes = vec![0u32; dims[0] * dims[1] * dims[2]];
    for (voxel, (index, _)) in filled.iter().enumerate() {
        let place = [index % across, index / across % up, index / across / up];
        boxes[at(place.map(|p| p + 1))] = voxel as u32 + 1;
    }
    boxes[0] = OUTSIDE;
    let mut open = vec![[0; 3]];
    while let Some(place) = open.pop() {
        for axis in 0..3 {
            let held: usize = place[axis];
            for next in [held.checked_sub(1), Some(held + 1)] {
                let Some(next) = next.filter(|&next| next < dims[axis]) else {
                    continue;
                };
                let mut there = place;
                there[axis] = next;
                if boxes[at(there)] == 0 {
                    boxes[at(there)] = OUTSIDE;
                    open.push(there);
                }
            }
        }
    }

    // The faces that are seen from outside: for each voxel, a bit for each of its sides.
    let solid: Vec<bool> = boxes.iter().map(|&b| b != 0 && b != OUTSIDE).collect();
    let sight = Sight::new(&solid, dims, size);
    let open: Vec<u8> = (filled.par_iter())
        .map(|&(index, _)| {
            let place = [index % across, index / across % up, index / across / up].map(|p| p + 1);
            (0..6).fold(0, |bits, side| {
                let (axis, forward) = (side / 2, side % 2 == 1);
                let mut front = place;
                front[axis] = if forward {
                    place[axis] + 1
                } else {
                    place[axis] - 1
                };
                let seen = boxes[at(front)] == OUTSIDE && sight.sees(place, axis, forward);
                bits | u8::from(seen) << side
            })
        })
        .collect();

    // The visible faces of each plane, joined.
    let counts = [across, up, along];
    // The voxel whose face looks `forward` along `axis` at this place of the plane
    // `slice`, if that face is seen.
    let shown = |axis: usize, forward: bool, slice: usize, [x, y]: [usize; 2]| {
        let mut place = [0; 3];
        place[axis] = slice + 1;
        place[(axis + 1) % 3] = x + 1;
        place[(axis + 2) % 3] = y + 1;
        let here = boxes[at(place)];
        let side = 1 << (axis * 2 + usize::from(forward));
        let voxel = (here != 0 && here != OUTSIDE).then(|| here as usize - 1);
        voxel.filter(|&voxel| open[voxel] & side != 0)
    };
    let mut rectangles = Vec::new();
    for axis in 0..3 {
        let [columns, rows] = [counts[(axis + 1) % 3], counts[(axis + 2) % 3]];
        for forward in [false, true] {
            for slice in 0..counts[axis] {
                let mut mask: Vec<Option<Skin>> = (0..columns * rows)
                    .map(|i| {
                        let place = [i % columns, i / columns];
                        shown(axis, forward, slice, place).map(|voxel| held[voxel].skin)
                    })
                    .collect();
                if mask.iter().all(Option::is_none) {
                    continue;
                }
                // Whichever way round gives fewer rectangles.
                let down = covering(&mut mask.clone(), columns, true);
                let mut found = covering(&mut mask, columns, false);
                if down.len() < found.len() {
                    found = down;
                }
                rectangles.extend(found.into_iter().map(|[x, y, width, height]| Rectangle {
                    axis,
                    forward,
                    slice,
                    first: [x, y],
                    size: [width, height],
                    texel: [0; 2],
                }));
                if 2 * rectangles.len() > MAX_TRIANGLES {
                    return Err(format!(
                        "The voxels need more than {MAX_TRIANGLES} triangles."
                    ));
                }
            }
        }
    }

    let [width, height] = packed(&mut rectangles)?;
    let mut color = [0, 0, 0, 255].repeat(width * height);
    let surfaces_alike = held
        .windows(2)
        .all(|pair| pair[0].surface == pair[1].surface);
    let mut surface = if surfaces_alike {
        let [roughness, metal] = held.first().map_or([255, 0], |voxel| voxel.surface);
        vec![0, roughness, metal, 255]
    } else {
        color.clone()
    };
    let mut normals = voxels
        .smooth
        .then(|| [128, 128, 255, 255].repeat(width * height));
    let mut out = Level::default();
    for rectangle in &rectangles {
        let &Rectangle {
            axis,
            forward,
            slice,
            first,
            size: [wide, tall],
            texel: [left, top],
        } = rectangle;
        let [u, v] = [(axis + 1) % 3, (axis + 2) % 3];
        let toward = if forward { 1.0 } else { -1.0 };
        let mut skin = Skin::NONE;
        for y in 0..tall {
            for x in 0..wide {
                let place = [first[0] + x, first[1] + y];
                let Some(voxel) = shown(axis, forward, slice, place) else {
                    continue;
                };
                let voxel = &held[voxel];
                skin = voxel.skin;
                let texel = 4 * ((top + y) * width + left + x);
                color[texel..texel + 3].copy_from_slice(&voxel.color);
                if !surfaces_alike {
                    surface[texel + 1..texel + 3].copy_from_slice(&voxel.surface);
                }
                if let Some(normals) = &mut normals {
                    let n = voxel.normal;
                    // A voxel whose surface faces both ways has no normal of its own. One
                    // that leans behind the face would have it take its own shadow, which
                    // is looked up a little along the normal.
                    if n != Vec3::ZERO {
                        let out = (n[axis] * toward).max(LEAST_OUTWARD);
                        let local = Vec3::new(n[u], n[v], out).normalize();
                        let encoded = local.to_array().map(|part| byte(part * 0.5 + 0.5));
                        normals[texel..texel + 3].copy_from_slice(&encoded);
                    }
                }
            }
        }
        let mut normal = Vec3::ZERO;
        normal[axis] = toward;
        let corner = |right: usize, down: usize| {
            let mut place = [0; 3];
            place[axis] = slice + usize::from(forward);
            place[u] = first[0] + right * wide;
            place[v] = first[1] + down * tall;
            let place = Vec3::from_array(place.map(|p| p as f32));
            let inward = |far: usize| {
                if far == 0 {
                    TEXEL_MARGIN
                } else {
                    -TEXEL_MARGIN
                }
            };
            Vertex {
                position: (layout.origin + place * layout.cell).to_array(),
                normal: normal.to_array(),
                uv: [
                    ((left + right * wide) as f32 + inward(right)) / width as f32,
                    ((top + down * tall) as f32 + inward(down)) / height as f32,
                ],
            }
        };
        // Counterclockwise seen from outside: `u` then `v` turns toward the axis.
        let mut corners = [corner(0, 0), corner(1, 0), corner(1, 1), corner(0, 1)];
        if !forward {
            corners.reverse();
        }
        let first = out.vertices.len() as u32;
        out.vertices.extend(corners);
        if !level.skins.is_empty() {
            out.skins.extend([skin; 4]);
        }
        out.indices.extend([0, 1, 2, 0, 2, 3].map(|i| first + i));
    }
    if !out.indices.is_empty() {
        out.parts.push(Part {
            material: 0,
            first: 0,
            count: out.indices.len() as u32,
        });
    }

    let picture = |size: [usize; 2], rgba| Picture {
        size: size.map(|side| side as u32),
        rgba,
    };
    Ok(Voxelized {
        level: out,
        color: picture([width, height], color),
        surface: picture(
            if surfaces_alike {
                [1, 1]
            } else {
                [width, height]
            },
            surface,
        ),
        normals: normals.map(|rgba| picture([width, height], rgba)),
        count: filled.len(),
    })
}

/// The material that wears the colours at the place `picture` of the pictures; how rough
/// and metallic each face is comes right after, and then the normals, if there are any.
pub fn material(picture: u32, normals: bool) -> Material {
    Material {
        name: MATERIAL_NAME.into(),
        color: [1.0; 3],
        roughness: 1.0,
        metal: 1.0,
        color_map: Some(picture),
        surface_map: Some(picture + 1),
        normal_map: normals.then_some(picture + 2),
        shading: Shading::Voxels,
        ..Material::default()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A closed cube of two metres, red.
    fn cube() -> Level {
        let mut level = Level::default();
        for axis in 0..3 {
            for side in [-1.0, 1.0] {
                let first = level.vertices.len() as u32;
                let mut normal = [0.0; 3];
                normal[axis] = side;
                for [a, b] in [[-1.0, -1.0], [1.0, -1.0], [1.0, 1.0], [-1.0, 1.0]] {
                    let mut position = [0.0; 3];
                    position[axis] = side;
                    position[(axis + 1) % 3] = a;
                    position[(axis + 2) % 3] = b;
                    level.vertices.push(Vertex {
                        position,
                        normal,
                        uv: [0.0; 2],
                    });
                }
                level.indices.extend([0, 1, 2, 0, 2, 3].map(|i| first + i));
            }
        }
        level.parts.push(Part {
            material: 0,
            first: 0,
            count: 36,
        });
        level
    }

    fn look(map: Option<&Picture>) -> Look<'_> {
        Look {
            surface: Surface {
                color: [1.0; 3],
                map,
                tiling: [1.0; 2],
                cutoff: 0.0,
                shaded: false,
            },
            roughness: 0.5,
            metal: 0.0,
            roughness_map: None,
            metal_map: None,
        }
    }

    #[test]
    fn a_cube_is_a_shell_of_voxels_whose_faces_are_joined() {
        let mut red = look(None);
        red.surface.color = [1.0, 0.0, 0.0];
        let looks = [red];
        let voxels = Voxels {
            grid: Grid::Cubes(8),
            ..Voxels::default()
        };
        let made = voxelize(&cube(), &looks, [Vec3::splat(-1.0), Vec3::ONE], voxels).unwrap();
        // The shell of 8 voxels a side, without what is inside.
        assert_eq!(made.count, 8 * 8 * 8 - 6 * 6 * 6);
        // One rectangle for each side: nothing that looks inward is drawn.
        assert_eq!(made.level.triangles(), 12);
        assert!(made.color.rgba.starts_with(&[255, 0, 0, 255]));
        // Every triangle turns counterclockwise seen from outside.
        for triangle in made.level.indices.as_chunks::<3>().0 {
            let [a, b, c] = triangle.map(|i| made.level.vertices[i as usize]);
            let [a, b, c, normal] = [a.position, b.position, c.position, a.normal].map(Vec3::from);
            assert!((b - a).cross(c - a).dot(normal) > 0.0);
            assert!(a.dot(normal) > 0.99, "{a} {normal}");
        }
    }

    /// Voxels of many colours are not more triangles than of one.
    #[test]
    fn faces_are_joined_whatever_their_colours() {
        let checker = Picture {
            size: [2, 2],
            rgba: [
                [255, 0, 0, 255],
                [0, 255, 0, 255],
                [0, 0, 255, 255],
                [255, 255, 0, 255],
            ]
            .concat(),
        };
        let mut level = cube();
        for (i, vertex) in level.vertices.iter_mut().enumerate() {
            vertex.uv = [[0.0, 0.0], [1.0, 0.0], [1.0, 1.0], [0.0, 1.0]][i % 4];
        }
        let voxels = Voxels {
            grid: Grid::Cubes(8),
            smooth: true,
            ..Voxels::default()
        };
        let looks = [look(Some(&checker))];
        let made = voxelize(&level, &looks, [Vec3::splat(-1.0), Vec3::ONE], voxels).unwrap();
        assert_eq!(made.level.triangles(), 12);
        // One texel for each of the 6 x 64 faces.
        assert_eq!(made.color.size, [32, 16]);
        assert!(made.normals.is_some());
        assert_eq!(made.surface.size, [1, 1]);
    }
}
