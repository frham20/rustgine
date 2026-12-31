//! A level of detail made of voxels: the surface of the finest level is cut into the boxes
//! of a grid, and each box that holds enough of it is a voxel of one colour. The level is
//! one box around the grid, 12 triangles, whatever the voxels: the pixel shader walks the
//! grid to the first voxel on the ray of its pixel (`voxels.hlsli`), and the pictures of
//! the level are the grid itself. CPU only, no Direct3D.

use super::{
    impostor::{sample, texel, Surface},
    model::{Level, Material, Part, Picture, Shading, Vertex},
};
use crate::trees::texture::srgb_byte;
use glam::{UVec3, Vec2, Vec3};

/// The most voxels along a side of a grid: its pictures then fit those of a model.
pub const MOST_A_SIDE: u32 = 128;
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
    /// The voxels are lit as the surface that they stand for, instead of as boxes.
    pub smooth: bool,
}

impl Voxels {
    pub const DEFAULT: Self = Self {
        grid: Grid::Cubes(32),
        coverage: 15,
        smooth: true,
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
    pub specular: f32,
    /// Pictures that multiply the two, and the channel of each that is read.
    pub roughness_map: Option<(&'a Picture, usize)>,
    pub metal_map: Option<(&'a Picture, usize)>,
}

/// A level of voxels.
pub struct Voxelized {
    /// The box around the grid, whose parts wear the material 0. Each of its vertices
    /// holds a corner of the box as its place, the corner across as its normal, and the
    /// numbers of the grid as its texture coordinates (`voxelGrid`, `voxels.hlsli`).
    pub level: Level,
    /// The boxes of the grid, sRGB: its slices along `z`, side by side and row after
    /// row. The alpha is 1 in a voxel and 0 elsewhere.
    pub color: Picture,
    /// What each loses of its highlights in the red, its roughness in the green, its
    /// metal in the blue; one texel for all if they are alike.
    pub surface: Picture,
    /// If the voxels are lit as the surface that they stand for, its normal in each, in
    /// the space of the model.
    pub normals: Option<Picture>,
    /// How many voxels there are.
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
    /// What is lost of the highlights: 0 where the specular is 1.
    muted: f32,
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
        cell.muted += (1.0 - look.specular) * weight;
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

/// The box from `least` to `most`, its faces counterclockwise seen from outside.
fn boxed(least: Vec3, most: Vec3, code: [f32; 2]) -> Level {
    let corner = |at: usize| {
        let pick = |axis: usize, far: bool| if far { most[axis] } else { least[axis] };
        let far = |axis: usize| at >> axis & 1 == 1;
        Vertex {
            position: std::array::from_fn(|axis| pick(axis, far(axis))),
            normal: std::array::from_fn(|axis| pick(axis, !far(axis))),
            uv: code,
        }
    };
    let mut level = Level {
        vertices: (0..8).map(corner).collect(),
        ..Level::default()
    };
    for axis in 0..3 {
        let [u, v] = [1 << ((axis + 1) % 3), 1 << ((axis + 2) % 3)];
        for far in [0, 1 << axis] {
            // `u` then `v` turns toward the axis.
            let mut face = [far, far + u, far + u + v, far + v];
            if far == 0 {
                face.reverse();
            }
            level
                .indices
                .extend([0, 1, 2, 0, 2, 3].map(|i| face[i] as u32));
        }
    }
    level.parts.push(Part {
        material: 0,
        first: 0,
        count: level.indices.len() as u32,
    });
    level
}

/// The voxels of `level` in the box from `min` to `max`. `looks` are in the order of the
/// materials that the parts of the level name.
pub fn voxelize(level: &Level, looks: &[Look], [min, max]: [Vec3; 2], voxels: Voxels) -> Voxelized {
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

    // The slices side by side that make the picture about as wide as it is high.
    let columns = ((along * up) as f32 / across as f32).sqrt().ceil() as usize;
    let columns = columns.clamp(1, along);
    let [width, height] = [across * columns, up * along.div_ceil(columns)];
    let byte = |value: f32| (value.clamp(0.0, 1.0) * 255.0).round() as u8;
    let surface_of = |cell: &Cell| {
        [
            byte(cell.muted / cell.area),
            byte(cell.roughness / cell.area),
            byte(cell.metal / cell.area),
        ]
    };
    let alike = (filled.windows(2)).all(|pair| surface_of(&pair[0].1) == surface_of(&pair[1].1));
    let mut color = vec![0; 4 * width * height];
    let mut surface = if alike {
        let [muted, roughness, metal] = filled
            .first()
            .map_or([0, 255, 0], |(_, cell)| surface_of(cell));
        vec![muted, roughness, metal, 255]
    } else {
        color.clone()
    };
    // A normal of no length is that of the face.
    let mut normals = voxels
        .smooth
        .then(|| [128, 128, 128, 255].repeat(width * height));
    for (index, cell) in &filled {
        let [x, y, z] = [index % across, index / across % up, index / across / up];
        let texel = 4 * ((z / columns * up + y) * width + z % columns * across + x);
        let [r, g, b] = (cell.color / cell.area).to_array().map(srgb_byte);
        color[texel..texel + 4].copy_from_slice(&[r, g, b, 255]);
        if !alike {
            let [muted, roughness, metal] = surface_of(cell);
            surface[texel..texel + 4].copy_from_slice(&[muted, roughness, metal, 255]);
        }
        // A voxel whose surface faces both ways has no normal of its own.
        let normal = cell.normal.normalize_or_zero();
        if let Some(normals) = normals.as_mut().filter(|_| normal != Vec3::ZERO) {
            let encoded = normal.to_array().map(|part| byte(part * 0.5 + 0.5));
            normals[texel..texel + 3].copy_from_slice(&encoded);
        }
    }

    let picture = |size: [usize; 2], rgba| Picture {
        size: size.map(|side| side as u32),
        rgba,
    };
    let [nx, ny, nz] = layout.counts;
    let code = [nx + 256 * ny, nz + 256 * columns as u32].map(|number| number as f32);
    let most = layout.origin + layout.cell * UVec3::from(layout.counts).as_vec3();
    Voxelized {
        level: if filled.is_empty() {
            Level::default()
        } else {
            boxed(layout.origin, most, code)
        },
        color: picture([width, height], color),
        surface: picture(if alike { [1, 1] } else { [width, height] }, surface),
        normals: normals.map(|rgba| picture([width, height], rgba)),
        count: filled.len(),
    }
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
            },
            roughness: 0.5,
            metal: 0.0,
            specular: 1.0,
            roughness_map: None,
            metal_map: None,
        }
    }

    /// Whether the box of the grid at `place` is a voxel, as the shaders read it.
    fn held(made: &Voxelized, [x, y, z]: [usize; 3]) -> bool {
        let code = made.level.vertices[0].uv.map(|number| number as usize);
        let [across, up, columns] = [code[0] % 256, code[0] / 256, code[1] / 256];
        let width = made.color.size[0] as usize;
        let texel = (z / columns * up + y) * width + z % columns * across + x;
        made.color.rgba[4 * texel + 3] == 255
    }

    #[test]
    fn a_cube_is_one_box_around_a_shell_of_voxels() {
        let mut red = look(None);
        red.surface.color = [1.0, 0.0, 0.0];
        let voxels = Voxels {
            grid: Grid::Cubes(8),
            smooth: false,
            ..Voxels::default()
        };
        let made = voxelize(&cube(), &[red], [Vec3::splat(-1.0), Vec3::ONE], voxels);
        // The shell of 8 voxels a side, without what is inside.
        assert_eq!(made.count, 8 * 8 * 8 - 6 * 6 * 6);
        for z in 0..8 {
            for y in 0..8 {
                for x in 0..8 {
                    let outer = [x, y, z].iter().any(|&p| p == 0 || p == 7);
                    assert_eq!(held(&made, [x, y, z]), outer, "{x} {y} {z}");
                }
            }
        }
        assert_eq!(made.level.triangles(), 12);
        // Every triangle turns counterclockwise seen from outside.
        for triangle in made.level.indices.as_chunks::<3>().0 {
            let [a, b, c] = triangle.map(|i| Vec3::from(made.level.vertices[i as usize].position));
            assert!((b - a).cross(c - a).dot(a + b + c) > 0.0);
        }
        // Each vertex has the corner across the box from it.
        for vertex in &made.level.vertices {
            assert_eq!(Vec3::from(vertex.normal), -Vec3::from(vertex.position));
        }
        assert_eq!(made.surface.size, [1, 1]);
        assert!(made.normals.is_none());
    }
}
