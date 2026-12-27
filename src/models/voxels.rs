//! A level of detail made of voxels: the surface of the finest level is cut into the boxes
//! of a grid, each box that holds enough of it becomes a voxel of one colour, and the
//! faces of the voxels that can be seen from outside become the mesh. Their colours are
//! the texels of a small picture, one for each colour. CPU only, no Direct3D.

use super::{
    impostor::{sample, texel, Surface},
    model::{Level, Material, Part, Picture, Shading, Skin, Vertex, MAX_TRIANGLES},
};
use crate::trees::texture::srgb_byte;
use glam::{UVec3, Vec2, Vec3};
use std::collections::HashMap;

/// The most voxels along a side of a grid.
pub const MOST_A_SIDE: u32 = 256;
/// The choices of how many colours the voxels have between them; 0 for each its own.
pub const COLOURS: [u32; 4] = [0, 256, 64, 16];
/// The name of the material that wears the colours.
pub const MATERIAL_NAME: &str = "Voxels";
/// The samples along a side of a voxel: the surface is looked at every quarter of one.
const SAMPLES_A_SIDE: f32 = 4.0;
/// The most samples along a side of a triangle.
const MOST_SAMPLES: u32 = 2048;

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
    /// How many colours the voxels have between them, at most; 0 for each its own.
    pub colours: u32,
    /// The voxels are lit as the surface that they stand for, instead of as boxes.
    pub smooth: bool,
}

impl Voxels {
    pub const DEFAULT: Self = Self {
        grid: Grid::Cubes(32),
        coverage: 15,
        colours: 64,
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
    /// The colours, sRGB, one texel each.
    pub color: Picture,
    /// The roughness of each in the green, its metal in the blue.
    pub surface: Picture,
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

/// Brings the colours to at most `most`, by cutting the box of those that there are in
/// two at the middle of its widest side, again and again.
fn reduced(colours: &mut [[u8; 3]], most: usize) {
    let mut boxes: Vec<Vec<usize>> = vec![(0..colours.len()).collect()];
    let spread = |held: &[usize], colours: &[[u8; 3]]| {
        let side = |channel: usize| {
            let values = || held.iter().map(|&i| colours[i][channel]);
            values().max().unwrap_or(0) - values().min().unwrap_or(0)
        };
        let widest = (0..3).max_by_key(|&channel| side(channel)).unwrap_or(0);
        (side(widest), widest)
    };
    while boxes.len() < most {
        let widest = (boxes.iter().enumerate())
            .map(|(at, held)| (at, spread(held, colours), held.len()))
            .filter(|&(_, (side, _), _)| side > 0)
            .max_by_key(|&(_, (side, _), count)| side as usize * count);
        let Some((at, (_, channel), _)) = widest else {
            break;
        };
        let mut held = boxes.swap_remove(at);
        held.sort_by_key(|&i| colours[i][channel]);
        // Between two values, so that one colour is not cut in two.
        let middle = colours[held[held.len() / 2]][channel];
        let mut cut = held.partition_point(|&i| colours[i][channel] < middle);
        if cut == 0 {
            cut = held.partition_point(|&i| colours[i][channel] <= middle);
        }
        let above = held.split_off(cut);
        boxes.extend([held, above]);
    }
    for held in boxes.iter().filter(|held| !held.is_empty()) {
        let mean = std::array::from_fn(|channel| {
            let sum: usize = held.iter().map(|&i| usize::from(colours[i][channel])).sum();
            ((sum + held.len() / 2) / held.len()) as u8
        });
        for &i in held {
            colours[i] = mean;
        }
    }
}

/// A voxel as it is drawn.
#[derive(Clone, Copy)]
struct Voxel {
    /// Its texel in the pictures.
    colour: u32,
    skin: Skin,
    /// The normal of the surface in it, if that is what lights it.
    normal: Option<Vec3>,
}

/// Faces that can be one rectangle have the same of these: they look alike.
#[derive(Clone, Copy, PartialEq, Eq)]
struct Alike {
    colour: u32,
    skin: Skin,
    normal: Option<[u32; 3]>,
}

impl Voxel {
    fn alike(&self) -> Alike {
        Alike {
            colour: self.colour,
            skin: self.skin,
            normal: self.normal.map(|n| n.to_array().map(f32::to_bits)),
        }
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

    // The colours, and how rough and how much of a metal each is, in coarse steps so
    // that neighbours are alike.
    let mean = |cell: &Cell| cell.color / cell.area;
    let mut colours: Vec<[u8; 3]> = filled
        .iter()
        .map(|(_, cell)| mean(cell).to_array().map(srgb_byte))
        .collect();
    if voxels.colours > 0 {
        reduced(&mut colours, voxels.colours as usize);
    }
    let coarse = |value: f32| ((value.clamp(0.0, 1.0) * 15.0).round() * 17.0) as u8;
    let mut palette: Vec<([u8; 3], [u8; 2])> = Vec::new();
    let mut known = HashMap::new();
    let mut held: Vec<Voxel> = Vec::with_capacity(filled.len());
    for ((_, cell), colour) in filled.iter().zip(colours) {
        let surface = [
            coarse(cell.roughness / cell.area),
            coarse(cell.metal / cell.area),
        ];
        let colour = *known.entry((colour, surface)).or_insert_with(|| {
            palette.push((colour, surface));
            palette.len() as u32 - 1
        });
        let skin = level.skins.get(cell.skin.0 as usize);
        held.push(Voxel {
            colour,
            skin: skin.copied().unwrap_or(Skin::NONE),
            normal: cell.normal.try_normalize().filter(|_| voxels.smooth),
        });
    }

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

    let side = (palette.len() as f32).sqrt().ceil().max(1.0) as u32;
    let side = side.next_power_of_two();
    let mut out = Level::default();
    let counts = [across, up, along];
    for axis in 0..3 {
        let [u, v] = [(axis + 1) % 3, (axis + 2) % 3];
        for forward in [false, true] {
            let mut mask: Vec<Option<(Alike, u32)>> = vec![None; counts[u] * counts[v]];
            for slice in 0..counts[axis] {
                for (i, seen) in mask.iter_mut().enumerate() {
                    let mut place = [0; 3];
                    place[axis] = slice + 1;
                    place[u] = i % counts[u] + 1;
                    place[v] = i / counts[u] + 1;
                    let here = boxes[at(place)];
                    place[axis] = if forward { slice + 2 } else { slice };
                    let visible = here != 0 && here != OUTSIDE && boxes[at(place)] == OUTSIDE;
                    *seen = visible.then(|| (held[here as usize - 1].alike(), here - 1));
                }
                // The faces that are alike and side by side are one rectangle.
                for i in 0..mask.len() {
                    let Some((alike, voxel)) = mask[i] else {
                        continue;
                    };
                    let [left, top] = [i % counts[u], i / counts[u]];
                    let same =
                        |face: &Option<(Alike, u32)>| face.is_some_and(|(other, _)| other == alike);
                    let width = 1
                        + (left + 1..counts[u])
                            .take_while(|&x| same(&mask[top * counts[u] + x]))
                            .count();
                    let height = 1
                        + (top + 1..counts[v])
                            .take_while(|&y| {
                                (left..left + width).all(|x| same(&mask[y * counts[u] + x]))
                            })
                            .count();
                    for y in top..top + height {
                        mask[y * counts[u] + left..][..width].fill(None);
                    }
                    let voxel = &held[voxel as usize];
                    let mut normal = Vec3::ZERO;
                    normal[axis] = if forward { 1.0 } else { -1.0 };
                    let normal = voxel.normal.unwrap_or(normal);
                    let texel = [voxel.colour % side, voxel.colour / side];
                    let uv = texel.map(|t| (t as f32 + 0.5) / side as f32);
                    let corner = |across: usize, down: usize| {
                        let mut place = [0; 3];
                        place[axis] = slice + usize::from(forward);
                        place[u] = left + across * width;
                        place[v] = top + down * height;
                        let place = Vec3::from_array(place.map(|p| p as f32));
                        Vertex {
                            position: (layout.origin + place * size).to_array(),
                            normal: normal.to_array(),
                            uv,
                        }
                    };
                    // Counterclockwise seen from outside: `u` then `v` turns toward
                    // the axis.
                    let mut corners = [corner(0, 0), corner(1, 0), corner(1, 1), corner(0, 1)];
                    if !forward {
                        corners.reverse();
                    }
                    let first = out.vertices.len() as u32;
                    out.vertices.extend(corners);
                    if !level.skins.is_empty() {
                        out.skins.extend([voxel.skin; 4]);
                    }
                    out.indices.extend([0, 1, 2, 0, 2, 3].map(|i| first + i));
                    if out.indices.len() / 3 > MAX_TRIANGLES {
                        return Err(format!(
                            "The voxels need more than {MAX_TRIANGLES} triangles."
                        ));
                    }
                }
            }
        }
    }
    if !out.indices.is_empty() {
        out.parts.push(Part {
            material: 0,
            first: 0,
            count: out.indices.len() as u32,
        });
    }

    let mut color = vec![0; 4 * (side * side) as usize];
    let mut surface = color.clone();
    for (i, (rgb, [roughness, metal])) in palette.iter().enumerate() {
        color[4 * i..][..4].copy_from_slice(&[rgb[0], rgb[1], rgb[2], 255]);
        surface[4 * i..][..4].copy_from_slice(&[0, *roughness, *metal, 255]);
    }
    Ok(Voxelized {
        level: out,
        color: Picture {
            size: [side; 2],
            rgba: color,
        },
        surface: Picture {
            size: [side; 2],
            rgba: surface,
        },
        count: filled.len(),
    })
}

/// The material that wears the colours at the place `picture` of the pictures, and how
/// rough and metallic each is, which is right after.
pub fn material(picture: u32) -> Material {
    Material {
        name: MATERIAL_NAME.into(),
        color: [1.0; 3],
        roughness: 1.0,
        metal: 1.0,
        color_map: Some(picture),
        surface_map: Some(picture + 1),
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

    #[test]
    fn a_cube_is_a_shell_of_voxels_whose_faces_are_joined() {
        let looks = [Look {
            surface: Surface {
                color: [1.0, 0.0, 0.0],
                map: None,
                tiling: [1.0; 2],
                cutoff: 0.0,
                shaded: false,
            },
            roughness: 0.5,
            metal: 0.0,
            roughness_map: None,
            metal_map: None,
        }];
        let voxels = Voxels {
            grid: Grid::Cubes(8),
            ..Voxels::default()
        };
        let made = voxelize(&cube(), &looks, [Vec3::splat(-1.0), Vec3::ONE], voxels).unwrap();
        // The shell of 8 voxels a side, without what is inside.
        assert_eq!(made.count, 8 * 8 * 8 - 6 * 6 * 6);
        // One rectangle for each side: nothing that looks inward is drawn.
        assert_eq!(made.level.triangles(), 12);
        assert_eq!(made.color.rgba, [255, 0, 0, 255]);
        // Every triangle turns counterclockwise seen from outside.
        for triangle in made.level.indices.as_chunks::<3>().0 {
            let [a, b, c] = triangle.map(|i| made.level.vertices[i as usize]);
            let [a, b, c, normal] = [a.position, b.position, c.position, a.normal].map(Vec3::from);
            assert!((b - a).cross(c - a).dot(normal) > 0.0);
            assert!(a.dot(normal) > 0.99, "{a} {normal}");
        }
    }

    #[test]
    fn colours_are_brought_to_the_number_asked_for() {
        let mut colours: Vec<[u8; 3]> = (0..=255).map(|i| [i, 0, 0]).collect();
        reduced(&mut colours, 4);
        colours.dedup();
        assert_eq!(colours.len(), 4);
    }
}
