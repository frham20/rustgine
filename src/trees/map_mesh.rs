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
    billboard::billboard,
    model::{generate, Detail},
    params::ConiferParams,
    texture::{Materials, Texture},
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

/// The three levels of the forest, nearest first: the whole tree, two crossed
/// cards that wear a picture of it, and a single triangle for a tree that is a
/// few pixels wide.
pub struct MapTrees {
    pub tree: MapMesh,
    pub billboard: MapMesh,
    /// The picture of the crossed cards: sRGB, with the coverage in the alpha.
    pub billboard_picture: Texture,
    pub far: MapMesh,
}

/// The most triangles of the whole tree that the forest asks for. A tree with
/// more sprays keeps one in so many, grown to stand for the others.
const TRIANGLE_BUDGET: usize = 2_400;
/// What the foliage keeps whatever the trunk and the branches take.
const MIN_FOLIAGE_TRIANGLES: usize = 600;
/// Triangles of a needle card.
const CARD_TRIANGLES: usize = 2;
/// Where the far triangle starts, in heights.
const FAR_BASE: f32 = 0.05;

pub fn map_trees(params: &ConiferParams) -> MapTrees {
    let params = params.clamped();
    let tree = whole_tree(&params);
    let (billboard, billboard_picture, half_width) = crossed_cards(&params);
    let far = far_tree(&billboard_picture, half_width);
    MapTrees {
        tree,
        billboard,
        billboard_picture,
        far,
    }
}

/// The tree with its cards of needles.
fn whole_tree(params: &ConiferParams) -> MapMesh {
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
        }
        mesh.quad(first, first + 1, first + 2, first + 3);
    }
    mesh
}

/// The crossed cards of the tree and the picture they wear, with the half width
/// of the cards in heights.
fn crossed_cards(params: &ConiferParams) -> (MapMesh, Texture, f32) {
    let full = generate(params, Detail::Full);
    let board = billboard(&full, &Materials::new(params));
    let scale = 1.0 / params.height_m;
    let mut mesh = MapMesh::default();
    let mut half_width = 0.0f32;
    for vertex in &board.mesh.vertices {
        mesh.vertex(
            vertex.position * scale,
            vertex.normal,
            vertex.uv,
            vertex.occlusion,
        );
        half_width = half_width.max(vertex.position.x.abs().max(vertex.position.z.abs()) * scale);
    }
    mesh.indices = board.mesh.indices;
    (mesh, board.color, half_width)
}

/// One triangle as wide at its foot as the tree is wide on average, which the
/// picture of the cards measures.
fn far_tree(picture: &Texture, half_width: f32) -> MapMesh {
    let texels = picture.rgba.as_chunks::<4>().0;
    let covered = texels.iter().filter(|texel| texel[3] >= 128).count();
    let share = covered as f32 / texels.len().max(1) as f32;
    // The cards are as high as the tree and 2 `half_width` wide.
    let area = share * 2.0 * half_width;
    let half = (area / (1.0 - FAR_BASE)).clamp(0.05, 0.4);
    let mut mesh = MapMesh::default();
    let normal = |side: f32| Vec3::new(side * 0.75, 0.48, 0.7).normalize();
    let left = mesh.bare(Vec3::new(-half, FAR_BASE, 0.0), normal(-1.0));
    let right = mesh.bare(Vec3::new(half, FAR_BASE, 0.0), normal(1.0));
    let top = mesh.bare(Vec3::new(0.0, 1.0, 0.0), normal(0.0));
    mesh.indices.extend([left, right, top]);
    mesh
}
