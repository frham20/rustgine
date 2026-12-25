//! The model of a tree for the forest of the map. The forest draws hundreds of
//! thousands of copies of it, so its meshes are not those of the preview: the tree
//! is coarser, and its last two levels are not the tree at all but cards that wear a
//! picture of it, then a single triangle. It is a model like any other, in metres with
//! its foot at the origin; the shading of its materials says which part of a tree each
//! one is, and the shades of its vertices how deep in the crown they are.

use super::{
    billboard::billboard,
    lod::LodDistances,
    model::{generate, Detail, TreeMesh},
    params::ConiferParams,
    texture::{srgb_linear, Materials, Texture},
};
use crate::{
    ecs::id::ModelId,
    models::model::{
        bounds, Distances, Level, Material, Model, Part, Picture, Shading, Vertex, TREE_LEVELS,
    },
};
use glam::{Vec2, Vec3};

/// The materials of the model, in the order of its list, and its pictures.
const BARK: u32 = 0;
const NEEDLES: u32 = 1;
const CARDS: u32 = 2;
const FAR: u32 = 3;
const NEEDLE_PICTURE: u32 = 0;
const CARDS_PICTURE: u32 = 1;
/// The alpha under which a texel of a picture is cut out.
const COVERAGE: f32 = 0.5;
const ROUGHNESS: f32 = 0.94;
/// Where the far triangle starts, in heights.
const FAR_BASE: f32 = 0.05;
/// The shade of the far triangle against the mean colour of the tree: the
/// picture of the cards has the crown lit from nowhere, and the triangle is
/// seen from afar through the haze.
const FAR_SHADE: f32 = 0.85;

/// The model of the tree that `params` grow, under the identity `id`.
pub fn map_model(id: ModelId, params: &ConiferParams) -> Model {
    let params = params.clamped();
    let pictures = Materials::new(&params);
    let full = generate(&params, Detail::Full);
    let board = billboard(&full, &pictures);
    let levels: [Level; TREE_LEVELS] = [
        whole_tree(&full),
        whole_tree(&generate(&params, Detail::Reduced)),
        whole_tree(&generate(&params, Detail::Low)),
        crossed_cards(&board.mesh),
        far_tree(&board.mesh, &board.color, params.height_m),
    ];
    let (min, max) = bounds(&levels[0]);
    let part = |name: &str, color: Vec3, map: Option<u32>, shading| Material {
        name: name.into(),
        color: color.to_array(),
        roughness: ROUGHNESS,
        cutoff: if map.is_some() { COVERAGE } else { 0.0 },
        // The cards and the far triangle are seen from both sides.
        double_sided: true,
        color_map: map,
        shading,
        ..Material::default()
    };
    let materials = vec![
        part(
            "Bark",
            mean_color(&pictures.bark.color),
            None,
            Shading::Bark,
        ),
        part("Needles", Vec3::ONE, Some(NEEDLE_PICTURE), Shading::Needles),
        part("Cards", Vec3::ONE, Some(CARDS_PICTURE), Shading::Cards),
        part("Far", far_color(&board.color), None, Shading::Facing),
    ];
    let picture = |texture: Texture| Picture {
        size: texture.size,
        rgba: texture.rgba,
    };
    let [lod0, lod1, lod2, _] = LodDistances::DEFAULT.ends_m;
    Model {
        id,
        source: String::new(),
        warnings: Vec::new(),
        // The forest draws each tree as far as the distances of its biome say.
        distances: Distances {
            ends_m: [lod0, lod1, lod2],
            hide_m: None,
        },
        min,
        max,
        bones: Vec::new(),
        levels: levels.into(),
        materials,
        pictures: vec![picture(pictures.needles.color), picture(board.color)],
        tree_height_m: Some(params.height_m),
    }
}

fn vertex(position: Vec3, normal: Vec3, uv: Vec2) -> Vertex {
    Vertex {
        position: position.to_array(),
        normal: normal.to_array(),
        uv: uv.to_array(),
    }
}

/// A level that is the triangles of `mesh`, all of one material and in the open.
fn of_mesh(vertices: Vec<Vertex>, indices: Vec<u32>, material: u32) -> Level {
    let parts = vec![Part {
        material,
        first: 0,
        count: indices.len() as u32,
    }];
    Level {
        shades: vec![1.0; vertices.len()],
        vertices,
        indices,
        parts,
        ..Level::default()
    }
}

/// The tree at one level of detail: its bark and its cards of needles.
fn whole_tree(tree: &TreeMesh) -> Level {
    let bark_vertices = tree.indices[..tree.needle_start]
        .iter()
        .max()
        .map_or(0, |last| *last as usize + 1);
    let vertices = (tree.vertices.iter())
        .map(|v| vertex(v.position, v.normal, v.uv))
        .collect();
    let mut level = of_mesh(vertices, tree.indices.clone(), BARK);
    // The bark is not dimmed by the crown, the cards of needles are.
    for (shade, v) in level
        .shades
        .iter_mut()
        .zip(&tree.vertices)
        .skip(bark_vertices)
    {
        *shade = v.occlusion;
    }
    let bark = tree.needle_start as u32;
    level.parts[0].count = bark;
    level.parts.push(Part {
        material: NEEDLES,
        first: bark,
        count: tree.indices.len() as u32 - bark,
    });
    level
}

/// The crossed cards, which wear the picture of the tree.
fn crossed_cards(board: &TreeMesh) -> Level {
    let vertices = (board.vertices.iter())
        .map(|v| vertex(v.position, v.normal, v.uv))
        .collect();
    of_mesh(vertices, board.indices.clone(), CARDS)
}

/// The texels of the picture of the cards that are not cut out.
fn covered(picture: &Texture) -> impl Iterator<Item = &[u8; 4]> {
    let texels = picture.rgba.as_chunks::<4>().0.iter();
    texels.filter(|texel| texel[3] >= 128)
}

/// The mean colour of the tree, shaded as the far triangle is.
fn far_color(picture: &Texture) -> Vec3 {
    mean_of(covered(picture)) * FAR_SHADE
}

/// One triangle as wide at its foot as the tree is wide on average, which the picture
/// of the cards measures.
fn far_tree(board: &TreeMesh, picture: &Texture, height_m: f32) -> Level {
    let texels = picture.size[0] as usize * picture.size[1] as usize;
    let share = covered(picture).count() as f32 / texels.max(1) as f32;
    let half_width = board.vertices.iter().fold(0.0f32, |widest, v| {
        widest.max(v.position.x.abs().max(v.position.z.abs()) / height_m)
    });
    // The cards are as high as the tree and 2 `half_width` wide.
    let area = share * 2.0 * half_width;
    let half = (area / (1.0 - FAR_BASE)).clamp(0.05, 0.4);
    // Lit from above, as the canopy is: the triangle turns to the camera, so any slant
    // would be lit or dark by where the sun is against it, and the far trees would go dark
    // all at once when the sun is behind them.
    let corner = |x: f32, y: f32| vertex(Vec3::new(x, y, 0.0) * height_m, Vec3::Y, Vec2::ZERO);
    let corners = vec![
        corner(-half, FAR_BASE),
        corner(half, FAR_BASE),
        corner(0.0, 1.0),
    ];
    of_mesh(corners, vec![0, 1, 2], FAR)
}

fn mean_of<'a>(texels: impl Iterator<Item = &'a [u8; 4]>) -> Vec3 {
    let mut sum = Vec3::ZERO;
    let mut count = 0;
    for texel in texels {
        sum += Vec3::new(
            srgb_linear(texel[0]),
            srgb_linear(texel[1]),
            srgb_linear(texel[2]),
        );
        count += 1;
    }
    sum / count.max(1) as f32
}

/// The mean colour of a picture, in linear light.
fn mean_color(texture: &Texture) -> Vec3 {
    mean_of(texture.rgba.as_chunks::<4>().0.iter())
}
