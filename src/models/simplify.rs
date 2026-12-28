//! Makes the levels of detail that a file does not give.
//!
//! Each level is made from the finest one, with as few triangles as it takes to stay
//! within a pixel of it at the distance where it begins. Leaves and other scattered
//! pieces cannot be simplified: there are fewer of them, each larger, which keeps
//! what they cover.

use super::model::{Distances, Level, Material, Part, Vertex};
use glam::Vec3;
use meshopt::{simplify_with_attributes_and_locks_decoder, SimplifyOptions};
use rayon::prelude::*;
use std::collections::HashMap;

/// A model with fewer triangles has nothing to gain.
const MIN_TRIANGLES: usize = 300;
/// The angle that a pixel covers on a screen of 1440 lines, in radians.
const PIXEL: f32 = 0.0007;
/// A level has at most this part of the triangles of the one before it.
const WORTH: f32 = 0.7;
/// How much a change of the normals counts next to a move of the surface.
const NORMAL_WEIGHTS: [f32; 3] = [0.3; 3];
/// What is left of the surface when its small pieces go, at least.
const MIN_AREA: f32 = 0.7;
/// A part is scattered if it has at least this many pieces, of at most this many
/// triangles on average.
const MIN_PIECES: usize = 64;
const PIECE_TRIANGLES: usize = 32;
/// Of how many scattered pieces one is left, for each level that is made of a source that
/// has only one.
const ONE_IN: [usize; 3] = [2, 5, 9];

/// The levels that can follow `finest`, each with the distance where it begins.
pub fn coarser(finest: &Level, materials: &[Material], radius_m: f32) -> Vec<(f32, Level)> {
    let mut found = Vec::new();
    let mut triangles = finest.triangles();
    if triangles < MIN_TRIANGLES {
        return found;
    }
    let starts = Distances::for_radius(radius_m).ends_m;
    let made: Vec<Level> = starts
        .par_iter()
        .zip(ONE_IN)
        .map(|(start, one_in)| simplified(finest, materials, start * PIXEL, one_in))
        .collect();
    for (start, level) in starts.into_iter().zip(made) {
        let worth = level.triangles() as f32 <= triangles as f32 * WORTH;
        if worth && !level.indices.is_empty() {
            triangles = level.triangles();
            found.push((start, level));
        }
    }
    found
}

/// The level made from `finest` that is to be seen from `start_m` on, of a model of
/// this radius: the same as `coarser` makes at its distances.
pub fn at_distance(finest: &Level, materials: &[Material], radius_m: f32, start_m: f32) -> Level {
    // The farther it begins, the fewer of the scattered pieces are left.
    let radii = start_m / radius_m.max(1e-6);
    let one_in = match radii {
        r if r < 35.0 => ONE_IN[0],
        r if r < 85.0 => ONE_IN[1],
        _ => ONE_IN[2],
    };
    simplified(finest, materials, start_m * PIXEL, one_in)
}

/// The level with its surfaces moved by at most `error_m`, and one in `one_in` of its
/// scattered pieces.
fn simplified(finest: &Level, materials: &[Material], error_m: f32, one_in: usize) -> Level {
    let parts: Vec<Level> = finest
        .parts
        .par_iter()
        .map(|part| {
            let (first, count) = (part.first as usize, part.count as usize);
            let alone = alone(finest, &finest.indices[first..first + count]);
            let material = &materials[part.material as usize];
            // Leaves are seen from both sides, unlike the bricks of a wall.
            let thin = material.double_sided || material.cutoff > 0.0;
            match pieces(&alone).filter(|_| thin) {
                Some(pieces) => thinned(&alone, &pieces, one_in),
                None => collapsed(&alone, error_m),
            }
        })
        .collect();
    let mut level = Level::default();
    for (part, mesh) in finest.parts.iter().zip(parts) {
        if mesh.indices.is_empty() {
            continue;
        }
        let base = level.vertices.len() as u32;
        level.parts.push(Part {
            material: part.material,
            first: level.indices.len() as u32,
            count: mesh.indices.len() as u32,
        });
        level.indices.extend(mesh.indices.iter().map(|i| base + i));
        level.vertices.extend(mesh.vertices);
        level.skins.extend(mesh.skins);
    }
    level
}

/// These triangles of a level, with only the vertices that they have.
fn alone(level: &Level, indices: &[u32]) -> Level {
    let mut places = HashMap::new();
    let mut alone = Level::default();
    for &index in indices {
        let place = *places.entry(index).or_insert_with(|| {
            alone.vertices.push(level.vertices[index as usize]);
            alone.skins.extend(level.skins.get(index as usize));
            alone.vertices.len() as u32 - 1
        });
        alone.indices.push(place);
    }
    alone
}

fn area(level: &Level, indices: &[u32]) -> f32 {
    let at = |i: u32| Vec3::from(level.vertices[i as usize].position);
    let corners = indices.as_chunks::<3>().0.iter();
    corners
        .map(|&[a, b, c]| 0.5 * (at(b) - at(a)).cross(at(c) - at(a)).length())
        .sum()
}

/// The mesh with as many edges collapsed as the error allows.
fn collapsed(mesh: &Level, error_m: f32) -> Level {
    let positions: Vec<[f32; 3]> = mesh.vertices.iter().map(|v| v.position).collect();
    let normals: Vec<f32> = mesh.vertices.iter().flat_map(|v| v.normal).collect();
    let locks = vec![false; positions.len()];
    let attempt = |options| {
        simplify_with_attributes_and_locks_decoder(
            &mesh.indices,
            &positions,
            &normals,
            &NORMAL_WEIGHTS,
            size_of::<[f32; 3]>(),
            &locks,
            0,
            error_m,
            options | SimplifyOptions::ErrorAbsolute,
            None,
        )
    };
    let best = |options| {
        let kept = attempt(options);
        // Without its small pieces, unless they are most of what is seen.
        let pruned = attempt(options | SimplifyOptions::Prune);
        if area(mesh, &pruned) >= MIN_AREA * area(mesh, &kept) {
            pruned
        } else {
            kept
        }
    };
    let mut indices = best(SimplifyOptions::None);
    if indices.len() as f32 > mesh.indices.len() as f32 * WORTH {
        // A mesh with facets has an edge of its normals everywhere, which holds it.
        indices = best(SimplifyOptions::Permissive);
    }
    alone(
        mesh,
        &meshopt::optimize_vertex_cache(&indices, positions.len()),
    )
}

/// The triangles of each piece of the mesh that touches no other, if it is made of many
/// small ones.
fn pieces(mesh: &Level) -> Option<Vec<Vec<[u32; 3]>>> {
    // The vertices of a piece may differ by their normals alone.
    let mut by_place = HashMap::new();
    let mut parents: Vec<u32> = (0..)
        .zip(&mesh.vertices)
        .map(|(index, vertex)| {
            *by_place
                .entry(vertex.position.map(f32::to_bits))
                .or_insert(index)
        })
        .collect();
    fn root(parents: &mut [u32], mut index: u32) -> u32 {
        while parents[index as usize] != index {
            let above = parents[parents[index as usize] as usize];
            parents[index as usize] = above;
            index = above;
        }
        index
    }
    let triangles = mesh.indices.as_chunks::<3>().0;
    for &[a, b, c] in triangles {
        let first = root(&mut parents, a);
        for corner in [b, c] {
            let other = root(&mut parents, corner);
            parents[other as usize] = first;
        }
    }
    let mut numbers = HashMap::new();
    let mut pieces: Vec<Vec<[u32; 3]>> = Vec::new();
    for &triangle in triangles {
        let number = *numbers
            .entry(root(&mut parents, triangle[0]))
            .or_insert_with(|| {
                pieces.push(Vec::new());
                pieces.len() - 1
            });
        pieces[number].push(triangle);
    }
    let many = pieces.len() >= MIN_PIECES && triangles.len() <= pieces.len() * PIECE_TRIANGLES;
    many.then_some(pieces)
}

/// One in `one_in` of the pieces, enlarged to cover as much. Each grows from its corner
/// that is farthest from the middle of the mesh, so that the outline stays.
fn thinned(mesh: &Level, pieces: &[Vec<[u32; 3]>], one_in: usize) -> Level {
    let scale = (one_in as f32).sqrt();
    let at = |vertex: &Vertex| Vec3::from(vertex.position);
    let middle = mesh.vertices.iter().map(at).sum::<Vec3>() / mesh.vertices.len() as f32;
    let mut thinned = Level::default();
    for (turn, group) in pieces.chunks(one_in).enumerate() {
        // Pieces often come in a pattern, such as two crossed cards, of which a fixed
        // step would always keep the same one. The golden ratio repeats no pattern.
        let chosen = (turn as f32 * 0.618_034).fract() * group.len() as f32;
        let piece = alone(mesh, group[chosen as usize].as_flattened());
        let far = |v: &Vec3| v.distance_squared(middle);
        let corners = piece.vertices.iter().map(at);
        let Some(fixed) = corners.max_by(|a, b| far(a).total_cmp(&far(b))) else {
            continue;
        };
        let base = thinned.vertices.len() as u32;
        thinned
            .indices
            .extend(piece.indices.iter().map(|i| base + i));
        thinned
            .vertices
            .extend(piece.vertices.iter().map(|v| Vertex {
                position: (fixed + scale * (at(v) - fixed)).to_array(),
                ..*v
            }));
        thinned.skins.extend(piece.skins);
    }
    thinned
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A grid of quads: joined into a bumpy sheet, or each a leaf of its own.
    fn grid(side: usize, joined: bool) -> Level {
        let corner = |x: usize, z: usize| {
            let (x, z) = (x as f32 / side as f32, z as f32 / side as f32);
            Vertex {
                position: [x, 0.02 * (9.0 * x).sin() * (7.0 * z).cos(), z],
                normal: [0.0, 1.0, 0.0],
                uv: [x, z],
            }
        };
        let mut level = Level::default();
        for i in 0..side * side {
            let (x, z) = (i % side, i / side);
            let base = level.vertices.len() as u32;
            let shift = if joined { 0.0 } else { i as f32 };
            let corners = [(0, 0), (0, 1), (1, 1), (1, 0)].map(|(dx, dz)| {
                let mut vertex = corner(x + dx, z + dz);
                vertex.position[1] += shift;
                vertex
            });
            level.vertices.extend(corners);
            level
                .indices
                .extend([0, 1, 2, 0, 2, 3].map(|corner| base + corner));
        }
        level.parts.push(Part {
            material: 0,
            first: 0,
            count: level.indices.len() as u32,
        });
        level
    }

    #[test]
    fn coarser_levels_keep_what_is_seen() {
        let sheet = grid(40, true);
        let made = coarser(&sheet, &[Material::default()], 0.7);
        assert!(!made.is_empty());
        let mut last = sheet.triangles();
        for (_, level) in &made {
            assert!(level.triangles() as f32 <= last as f32 * WORTH);
            assert!((area(level, &level.indices) / area(&sheet, &sheet.indices) - 1.0).abs() < 0.1);
            last = level.triangles();
        }

        let leaves = grid(40, false);
        let both_sides = Material {
            double_sided: true,
            ..Material::default()
        };
        let made = coarser(&leaves, &[both_sides], 0.7);
        assert_eq!(made.len(), ONE_IN.len());
        for (_, level) in &made {
            assert!(
                (area(level, &level.indices) / area(&leaves, &leaves.indices) - 1.0).abs() < 0.1
            );
        }
    }
}
