//! The meshes of a tree for the forest of the map. The forest draws hundreds of
//! thousands of instances of one mesh, so these are not the meshes of the
//! preview: the tree is coarser, and every mesh is one unit high with its foot
//! at the origin, since the shaders (`scenery.hlsl`) scale it by the height of
//! each tree.
//!
//! A vertex with a normal of length 2 is bark; the shader turns the normal back
//! to a unit one. A needle card has the `uv` that cuts it out of the picture of
//! a spray; every other vertex has a negative `uv`.

use super::{
    model::{generate, Detail},
    params::ConiferParams,
};
use glam::{Vec2, Vec3};

/// A vertex as the forest reads it: 36 bytes.
#[repr(C)]
#[derive(Clone, Copy, Debug)]
pub struct MapVertex {
    pub position: [f32; 3],
    pub normal: [f32; 3],
    pub uv: [f32; 2],
    /// How much light reaches a needle card: 1 in the open, less in the crown.
    pub occlusion: f32,
}

/// The `uv` of a vertex that wears no picture.
const BARE: Vec2 = Vec2::splat(-1.0);

#[derive(Default)]
pub struct MapMesh {
    pub vertices: Vec<MapVertex>,
    pub indices: Vec<u32>,
}

impl MapMesh {
    fn vertex(&mut self, position: Vec3, normal: Vec3, uv: Vec2, occlusion: f32) -> u32 {
        self.vertices.push(MapVertex {
            position: position.to_array(),
            normal: normal.to_array(),
            uv: uv.to_array(),
            occlusion,
        });
        self.vertices.len() as u32 - 1
    }

    fn bare(&mut self, position: Vec3, normal: Vec3) -> u32 {
        self.vertex(position, normal, BARE, 1.0)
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
/// Triangles of a needle card.
const CARD_TRIANGLES: usize = 2;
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

/// The tree with its cards of needles, and how far the foliage reaches from the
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
        mesh.bare(vertex.position * scale, vertex.normal * 2.0);
    }
    mesh.indices
        .extend_from_slice(&source.indices[..source.needle_start]);
    let mut reach = [0.0f32; BANDS];
    let cards = (source.vertices.len() - bark_vertices) / 4;
    let foliage =
        (TRIANGLE_BUDGET.saturating_sub(source.needle_start / 3)).max(MIN_FOLIAGE_TRIANGLES);
    let stride = (cards * CARD_TRIANGLES).div_ceil(foliage).max(1);
    let growth = 1.0 + 0.25 * (stride - 1) as f32;
    // The corners of a card come in order round it, from the base of the spray.
    for card in source.vertices[bark_vertices..]
        .as_chunks::<4>()
        .0
        .iter()
        .step_by(stride)
    {
        let base = (card[0].position + card[1].position) * 0.5 * scale;
        let first = mesh.vertices.len() as u32;
        for corner in card {
            let grown = base + (corner.position * scale - base) * growth;
            // Grown sprays stay within the height of the tree and above the ground.
            let position = grown.with_y(grown.y.clamp(0.0, 1.01));
            mesh.vertex(position, corner.normal, corner.uv, corner.occlusion);
            let band = band_of(position.y, params.crown_start);
            reach[band] = reach[band].max(position.x.hypot(position.z));
        }
        mesh.quad(first, first + 1, first + 2, first + 3);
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
            mesh.bare(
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
    let left = mesh.bare(Vec3::new(-half, FAR_BASE, 0.0), normal(-1.0));
    let right = mesh.bare(Vec3::new(half, FAR_BASE, 0.0), normal(1.0));
    let top = mesh.bare(Vec3::new(0.0, 1.0, 0.0), normal(0.0));
    mesh.indices.extend([left, right, top]);
    mesh
}
