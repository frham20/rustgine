//! The meshes of a tree for the forest of the map. The forest draws hundreds of
//! thousands of instances of one mesh, so these are not the meshes of the
//! preview: they have no texture, and a spray of needles is a small solid
//! feather instead of a card that a picture cuts out.
//!
//! The shaders of the forest (`scenery.hlsl`) scale a mesh by the height of
//! each tree, so every mesh here is one unit high, with its foot at the origin.
//! A vertex with a normal of length 2 is bark; the shader turns the normal back
//! to a unit one.

use super::{
    model::{generate, Detail},
    params::ConiferParams,
};
use glam::Vec3;

/// A vertex as the forest reads it.
#[derive(Clone, Copy, Debug)]
pub struct MapVertex {
    pub position: [f32; 3],
    pub normal: [f32; 3],
}

#[derive(Default)]
pub struct MapMesh {
    pub vertices: Vec<MapVertex>,
    pub indices: Vec<u32>,
}

impl MapMesh {
    fn vertex(&mut self, position: Vec3, normal: Vec3) -> u32 {
        self.vertices.push(MapVertex {
            position: position.to_array(),
            normal: normal.to_array(),
        });
        self.vertices.len() as u32 - 1
    }

    fn quad(&mut self, a: u32, b: u32, c: u32, d: u32) {
        self.indices.extend([a, b, c, a, c, d]);
    }
}

/// The three levels of the forest, nearest first: the whole tree, a silhouette
/// that always faces the camera, and a single triangle for a tree that is a few
/// pixels wide.
pub struct MapTrees {
    pub tree: MapMesh,
    pub billboard: MapMesh,
    pub far: MapMesh,
}

/// A spray is a feather: the corners of the card that the preview draws, and
/// points inside it, as `(across, along)` in `0..1`.
const FEATHER: [(f32, f32); 6] = [
    (0.5, 0.0),
    (0.0, 0.3),
    (1.0, 0.3),
    (0.12, 0.72),
    (0.88, 0.72),
    (0.5, 1.0),
];
const FEATHER_TRIANGLES: [u32; 12] = [0, 1, 2, 1, 3, 2, 2, 3, 4, 3, 5, 4];

/// The bands of the silhouette, from the first branch to the tip.
const BANDS: usize = 5;
/// The silhouette keeps this share of the widest reach of each band, since the
/// outermost sprays are thin.
const REACH_SHARE: f32 = 0.85;
/// A band narrows to this share of its width along its height, and widens
/// again at the start of the next, as a tier of boughs does.
const BAND_NARROWING: f32 = 0.55;
/// The most triangles of the whole tree that the forest asks for. A tree with
/// more sprays keeps one in so many, grown to stand for the others.
const TRIANGLE_BUDGET: usize = 2_400;
/// What the foliage keeps whatever the trunk and the branches take.
const MIN_FOLIAGE_TRIANGLES: usize = 600;
/// The widest the far triangle gets, so that it does not exceed a tree.
const FAR_BASE: f32 = 0.05;

pub fn map_trees(params: &ConiferParams) -> MapTrees {
    let params = params.clamped();
    let (tree, reach) = whole_tree(&params);
    let billboard = billboard(&params, &reach);
    let far = far_tree(&billboard);
    MapTrees {
        tree,
        billboard: billboard.mesh,
        far,
    }
}

/// The tree with feathers for sprays, and how far the foliage reaches from the
/// trunk in each band of height, in heights.
fn whole_tree(params: &ConiferParams) -> (MapMesh, [f32; BANDS]) {
    let source = generate(params, Detail::Low);
    let scale = 1.0 / params.height_m;
    let bark_vertices = source.indices[..source.needle_start]
        .iter()
        .max()
        .map_or(0, |last| *last as usize + 1);
    let mut mesh = MapMesh::default();
    for vertex in &source.vertices[..bark_vertices] {
        mesh.vertex(vertex.position * scale, vertex.normal * 2.0);
    }
    mesh.indices
        .extend_from_slice(&source.indices[..source.needle_start]);
    let mut reach = [0.0f32; BANDS];
    let cards = (source.vertices.len() - bark_vertices) / 4;
    let foliage =
        (TRIANGLE_BUDGET.saturating_sub(source.needle_start / 3)).max(MIN_FOLIAGE_TRIANGLES);
    let stride = (cards * FEATHER_TRIANGLES.len() / 3)
        .div_ceil(foliage)
        .max(1);
    let growth = 1.0 + 0.25 * (stride - 1) as f32;
    // The cards of a spray come as four vertices, from the base of the spray.
    for card in source.vertices[bark_vertices..]
        .as_chunks::<4>()
        .0
        .iter()
        .step_by(stride)
    {
        let corner = |i: usize| card[i].position * scale;
        let base = corner(0).lerp(corner(1), 0.5);
        let at = |across: f32, along: f32| {
            let low = corner(0).lerp(corner(1), across);
            let high = corner(3).lerp(corner(2), across);
            let grown = base + (low.lerp(high, along) - base) * growth;
            // Grown sprays stay within the height of the tree and above the ground.
            grown.with_y(grown.y.clamp(0.0, 1.01))
        };
        let first = mesh.vertices.len() as u32;
        for (across, along) in FEATHER {
            let position = at(across, along);
            mesh.vertex(position, card[0].normal);
            let band = band_of(position.y, params.crown_start);
            reach[band] = reach[band].max(position.x.hypot(position.z));
        }
        mesh.indices
            .extend(FEATHER_TRIANGLES.iter().map(|i| first + i));
    }
    (mesh, reach)
}

fn band_of(y: f32, crown_start: f32) -> usize {
    let along = (y - crown_start) / (1.0 - crown_start);
    ((along * BANDS as f32).max(0.0) as usize).min(BANDS - 1)
}

/// The silhouette as rows of three vertices, each with a height and a half
/// width, in heights.
struct Billboard {
    mesh: MapMesh,
    rows: Vec<(f32, f32)>,
}

fn billboard(params: &ConiferParams, reach: &[f32; BANDS]) -> Billboard {
    let trunk = (params.base_radius_m / params.height_m * 0.85).max(0.004);
    let start = params.crown_start.max(0.02);
    let mut rows = vec![(0.0, trunk), (start, trunk)];
    let mut widest = trunk;
    for (band, &extent) in reach.iter().enumerate() {
        let low = start + (1.0 - start) * band as f32 / BANDS as f32;
        let high = start + (1.0 - start) * (band + 1) as f32 / BANDS as f32;
        // A band that grew no foliage takes the width of the one below it.
        let width = if extent > 0.0 {
            extent * REACH_SHARE
        } else {
            widest
        };
        widest = width;
        let overlap = if band > 0 { 0.01 } else { 0.0 };
        rows.push((low - overlap, width));
        // The last band ends in the tip.
        if band + 1 < BANDS {
            rows.push((high, width * BAND_NARROWING));
        }
    }
    rows.push((1.0, 0.0));
    let mut mesh = MapMesh::default();
    for (row, &(y, half)) in rows.iter().enumerate() {
        for side in [-1.0, 0.0, 1.0] {
            let normal = Vec3::new(side * 0.75, 0.48, 0.7).normalize();
            mesh.vertex(
                Vec3::new(side * half, y, 0.0),
                if row < 2 { normal * 2.0 } else { normal },
            );
        }
        if row > 0 {
            let i = row as u32 * 3;
            mesh.quad(i - 3, i, i + 1, i - 2);
            mesh.quad(i - 2, i + 1, i + 2, i - 1);
        }
    }
    Billboard { mesh, rows }
}

/// One triangle as wide at its foot as the silhouette is wide on average.
fn far_tree(billboard: &Billboard) -> MapMesh {
    let area: f32 = billboard
        .rows
        .windows(2)
        .map(|pair| (pair[0].1 + pair[1].1) * (pair[1].0 - pair[0].0).max(0.0))
        .sum();
    let half = (area / (1.0 - FAR_BASE)).clamp(0.05, 0.4);
    let mut mesh = MapMesh::default();
    let normal = |side: f32| Vec3::new(side * 0.75, 0.48, 0.7).normalize();
    let left = mesh.vertex(Vec3::new(-half, FAR_BASE, 0.0), normal(-1.0));
    let right = mesh.vertex(Vec3::new(half, FAR_BASE, 0.0), normal(1.0));
    let top = mesh.vertex(Vec3::new(0.0, 1.0, 0.0), normal(0.0));
    mesh.indices.extend([left, right, top]);
    mesh
}
