//! The meshes of a tree for the forest of the map. The forest draws hundreds of
//! thousands of instances of one mesh, so these are not the meshes of the
//! preview: the tree is coarser, and every mesh is one unit high with its foot
//! at the origin, since the shaders (`scenery.hlsl`) scale it by the height of
//! each tree.
//!
//! A vertex with a normal of length 2 is bark; the shader turns the normal back
//! to a unit one. A needle card has the `uv` that cuts it out of a picture;
//! every other vertex has a negative `uv` and a `color` of its own, taken from
//! the tree.

use super::{
    billboard::billboard,
    model::{generate, Detail},
    params::ConiferParams,
    texture::{srgb_linear, Materials, Texture},
};
use glam::{Vec2, Vec3};

/// A vertex as the forest reads it: 48 bytes.
#[repr(C)]
#[derive(Clone, Copy, Debug)]
pub struct MapVertex {
    pub position: [f32; 3],
    pub normal: [f32; 3],
    pub uv: [f32; 2],
    /// How much light reaches a needle card: 1 in the open, less in the crown.
    pub occlusion: f32,
    /// The colour of a vertex that wears no picture: bark, or the far triangle.
    pub color: [f32; 3],
}

/// The `uv` of a vertex that wears no picture.
const BARE: Vec2 = Vec2::splat(-1.0);

#[derive(Default)]
pub struct MapMesh {
    pub vertices: Vec<MapVertex>,
    pub indices: Vec<u32>,
}

impl MapMesh {
    fn push(&mut self, position: Vec3, normal: Vec3, uv: Vec2, occlusion: f32, color: Vec3) -> u32 {
        self.vertices.push(MapVertex {
            position: position.to_array(),
            normal: normal.to_array(),
            uv: uv.to_array(),
            occlusion,
            color: color.to_array(),
        });
        self.vertices.len() as u32 - 1
    }

    /// A vertex of a card, which the picture colours.
    fn vertex(&mut self, position: Vec3, normal: Vec3, uv: Vec2, occlusion: f32) -> u32 {
        self.push(position, normal, uv, occlusion, Vec3::ONE)
    }

    /// A vertex that wears no picture, but a colour.
    fn bare(&mut self, position: Vec3, normal: Vec3, color: Vec3) -> u32 {
        self.push(position, normal, BARE, 1.0, color)
    }

    fn quad(&mut self, a: u32, b: u32, c: u32, d: u32) {
        self.indices.extend([a, b, c, a, c, d]);
    }
}

/// The levels of the forest.
pub const LEVELS: usize = 5;

/// The levels of the forest, nearest first: the three levels of detail of the
/// tree, two crossed cards that wear a picture of it, and a single triangle for
/// a tree that is a few pixels wide.
pub struct MapTrees {
    pub levels: [MapMesh; LEVELS],
    /// The picture of the crossed cards: sRGB, with the coverage in the alpha.
    pub billboard_picture: Texture,
}

/// Where the far triangle starts, in heights.
const FAR_BASE: f32 = 0.05;
/// The shade of the far triangle against the mean colour of the tree: the
/// picture of the cards has the crown lit from nowhere, and the triangle is
/// seen from afar through the haze.
const FAR_SHADE: f32 = 0.85;

pub fn map_trees(params: &ConiferParams) -> MapTrees {
    let params = params.clamped();
    let materials = Materials::new(&params);
    let bark = mean_color(&materials.bark.color);
    let (cards, billboard_picture, half_width) = crossed_cards(&params, &materials);
    let far = far_tree(&billboard_picture, half_width);
    MapTrees {
        levels: [
            whole_tree(&params, Detail::Full, bark),
            whole_tree(&params, Detail::Reduced, bark),
            whole_tree(&params, Detail::Low, bark),
            cards,
            far,
        ],
        billboard_picture,
    }
}

/// The tree at one level of detail: its bark and its cards of needles.
fn whole_tree(params: &ConiferParams, detail: Detail, bark: Vec3) -> MapMesh {
    let source = generate(params, detail);
    let scale = 1.0 / params.height_m;
    let bark_vertices = source.indices[..source.needle_start]
        .iter()
        .max()
        .map_or(0, |last| *last as usize + 1);
    let mut mesh = MapMesh::default();
    for vertex in &source.vertices[..bark_vertices] {
        mesh.bare(vertex.position * scale, vertex.normal * 2.0, bark);
    }
    mesh.indices
        .extend_from_slice(&source.indices[..source.needle_start]);
    // The corners of a card come in order round it, from the base of the spray.
    for card in source.vertices[bark_vertices..].as_chunks::<4>().0 {
        let first = mesh.vertices.len() as u32;
        for corner in card {
            mesh.vertex(
                corner.position * scale,
                corner.normal,
                corner.uv,
                corner.occlusion,
            );
        }
        mesh.quad(first, first + 1, first + 2, first + 3);
    }
    mesh
}

/// The crossed cards of the tree and the picture they wear, with the half width
/// of the cards in heights.
fn crossed_cards(params: &ConiferParams, materials: &Materials) -> (MapMesh, Texture, f32) {
    let full = generate(params, Detail::Full);
    let board = billboard(&full, materials);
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

/// One triangle as wide at its foot as the tree is wide on average, and of its
/// mean colour, which the picture of the cards measures.
fn far_tree(picture: &Texture, half_width: f32) -> MapMesh {
    let texels = picture.rgba.as_chunks::<4>().0;
    let covered: Vec<_> = texels.iter().filter(|texel| texel[3] >= 128).collect();
    let share = covered.len() as f32 / texels.len().max(1) as f32;
    let mut color = Vec3::ZERO;
    for texel in &covered {
        color += Vec3::new(
            srgb_linear(texel[0]),
            srgb_linear(texel[1]),
            srgb_linear(texel[2]),
        );
    }
    color = color / covered.len().max(1) as f32 * FAR_SHADE;
    // The cards are as high as the tree and 2 `half_width` wide.
    let area = share * 2.0 * half_width;
    let half = (area / (1.0 - FAR_BASE)).clamp(0.05, 0.4);
    let mut mesh = MapMesh::default();
    // Lit from above, as the canopy is: the triangle turns to the camera, so any slant
    // would be lit or dark by where the sun is against it, and the far trees would go dark
    // all at once when the sun is behind them.
    let left = mesh.bare(Vec3::new(-half, FAR_BASE, 0.0), Vec3::Y, color);
    let right = mesh.bare(Vec3::new(half, FAR_BASE, 0.0), Vec3::Y, color);
    let top = mesh.bare(Vec3::new(0.0, 1.0, 0.0), Vec3::Y, color);
    mesh.indices.extend([left, right, top]);
    mesh
}

/// The mean colour of a picture, linear.
fn mean_color(picture: &Texture) -> Vec3 {
    let mut sum = Vec3::ZERO;
    for texel in picture.rgba.as_chunks::<4>().0 {
        sum += Vec3::new(
            srgb_linear(texel[0]),
            srgb_linear(texel[1]),
            srgb_linear(texel[2]),
        );
    }
    sum / (picture.rgba.len() / 4).max(1) as f32
}
