//! The model of a tree for the forest of the map. The forest draws hundreds of
//! thousands of copies of it, so its meshes are not those of the preview: the tree
//! is coarser, and its last two levels are not the tree at all but a billboard that
//! wears views of it, then a single triangle. It is a model like any other, in metres with
//! its foot at the origin; the shading of its materials says which part of a tree each
//! one is, and the shades of its vertices how deep in the crown they are.

use super::{
    bark::{Bark, BRANCHES, TRUNK},
    lod::LodDistances,
    model::{self, generate, Detail, TreeMesh},
    params::ConiferParams,
    texture::{srgb_linear, Materials, Texture},
};
use crate::{
    ecs::id::ModelId,
    models::{
        impostor::{self, Atlas, Frame, Surface, CELL, CUTOFF, INNER, VIEWS_AROUND},
        model::{
            bounds, Distances, Level, Material, Model, Part, Picture, Shading, Vertex, TREE_LEVELS,
        },
    },
};
use glam::{Vec2, Vec3};

/// The materials of the model, in the order of its list, and its pictures. The billboard
/// has three, its colours, its light and its sides; those of the bark follow.
const TRUNK_PART: u32 = 0;
const NEEDLES: u32 = 1;
const BRANCH_PART: u32 = 2;
const BILLBOARD: u32 = 3;
const FAR: u32 = 4;
const NEEDLE_PICTURE: u32 = 0;
const BILLBOARD_PICTURE: u32 = 1;
const BARK_PICTURES: u32 = 4;
const ROUGHNESS: f32 = 0.94;
/// Where the far triangle starts, in heights.
const FAR_BASE: f32 = 0.05;
/// The shade of the far triangle against the mean colour of the tree: the views
/// of the billboard have the crown lit from nowhere, and the triangle is seen
/// from afar through the haze.
const FAR_SHADE: f32 = 0.85;

/// The model of the tree that `params` grow, under the identity `id`. `assigned` are the
/// pictures of the materials of the library that its bark wears.
pub fn map_model(id: ModelId, params: &ConiferParams, assigned: [Option<Bark>; 2]) -> Model {
    let params = params.clamped();
    let pictures = Materials::new(&params, assigned);
    // The trunk and the branches are one part, and one draw, while they wear the same.
    let split = params.trunk_material != params.branch_material;
    let grown = |detail| {
        let mut tree = generate(&params, detail);
        tree.tile_bark(pictures.tiling());
        whole_tree(&tree, split)
    };
    let finest = grown(Detail::Full);
    let (frame, atlas) = views(&finest, &pictures);
    let mean = mean_of(kept(&views_from_level(&atlas.color).rgba));
    let far = far_tree(&frame, &atlas.color, params.height_m);
    let levels: [Level; TREE_LEVELS] = [
        finest,
        grown(Detail::Reduced),
        grown(Detail::Low),
        impostor::quad(&frame, BILLBOARD),
        far,
    ];
    let (min, max) = bounds(&levels[0]);
    let part = |name: &str, color: Vec3, map: Option<u32>, shading| Material {
        name: name.into(),
        color: color.to_array(),
        roughness: ROUGHNESS,
        cutoff: if map.is_some() { CUTOFF } else { 0.0 },
        // The far triangle is seen from both sides.
        double_sided: true,
        color_map: map,
        shading,
        ..Material::default()
    };
    let mut bark_pictures = Vec::new();
    let [trunk, branches] = [("Trunk", TRUNK), ("Branches", BRANCHES)].map(|(name, at)| {
        let bark = &pictures.bark[at];
        if !bark.assigned {
            return part(name, mean_color(&bark.maps.color), None, Shading::Bark);
        }
        // A file has the upper end of a picture first: the coordinates of the bark of
        // the model go down the branch, see `whole_tree`.
        let first = BARK_PICTURES + bark_pictures.len() as u32;
        bark_pictures.push(picture(bark.maps.color.flipped()));
        bark_pictures.push(picture(bark.maps.normal.flipped()));
        Material {
            color: [1.0; 3],
            roughness: mean_value(&bark.roughness),
            cutoff: 0.0,
            color_map: Some(first),
            normal_map: Some(first + 1),
            ..part(name, Vec3::ONE, None, Shading::Bark)
        }
    });
    let materials = vec![
        trunk,
        part("Needles", Vec3::ONE, Some(NEEDLE_PICTURE), Shading::Needles),
        branches,
        impostor::material(BILLBOARD_PICTURE, ROUGHNESS),
        part("Far", mean * FAR_SHADE, None, Shading::Facing),
    ];
    let mut model_pictures = vec![
        picture(pictures.needles.color),
        atlas.color,
        atlas.light,
        atlas.sides,
    ];
    model_pictures.append(&mut bark_pictures);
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
        pictures: model_pictures,
        made_levels: 0,
        tree_height_m: Some(params.height_m),
    }
}

/// The frame and the atlas of the billboard of a tree whose finest level is `finest`.
fn views(finest: &Level, pictures: &Materials) -> (Frame, Atlas) {
    let frame = Frame::of(finest);
    let needles = picture(pictures.needles.color.clone());
    let barks = pictures
        .bark
        .each_ref()
        .map(|bark| bark.assigned.then(|| picture(bark.maps.color.flipped())));
    // The bark that the program draws is flat, as the forest draws it.
    let bark = |at: usize| Surface {
        color: match barks[at] {
            Some(_) => [1.0; 3],
            None => mean_color(&pictures.bark[at].maps.color).to_array(),
        },
        map: barks[at].as_ref(),
        tiling: [1.0; 2],
        cutoff: 0.0,
        shaded: false,
    };
    // In the order of `TRUNK_PART`, `NEEDLES` and `BRANCH_PART`.
    let surfaces = [
        bark(TRUNK),
        Surface {
            color: [1.0; 3],
            map: Some(&needles),
            tiling: [1.0; 2],
            cutoff: CUTOFF,
            shaded: true,
        },
        bark(BRANCHES),
    ];
    let atlas = impostor::atlas(finest, &surfaces, &frame, impostor::WIDTH);
    (frame, atlas)
}

/// The billboard of a tree grown at full detail, for the preview of the tree editor,
/// which shows it as the forest does: its quad, and the three pictures of its views, the
/// colours, the light, then the sides (`Atlas`).
pub fn billboard_view(full: &TreeMesh, pictures: &Materials) -> (TreeMesh, [Texture; 3]) {
    let (frame, atlas) = views(&whole_tree(full, true), pictures);
    let quad = impostor::quad(&frame, 0);
    let vertices = (quad.vertices.iter())
        .map(|v| model::Vertex {
            position: v.position.into(),
            normal: v.normal.into(),
            uv: v.uv.into(),
            occlusion: 1.0,
        })
        .collect();
    let mesh = TreeMesh {
        vertices,
        indices: quad.indices,
        branch_start: 0,
        needle_start: 0,
        skeleton: full.skeleton.clone(),
        min: full.min,
        max: full.max,
    };
    let atlas = [atlas.color, atlas.light, atlas.sides].map(|picture| Texture {
        size: picture.size,
        rgba: picture.rgba,
    });
    (mesh, atlas)
}

fn picture(texture: Texture) -> Picture {
    Picture {
        size: texture.size,
        rgba: texture.rgba,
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

/// The tree at one level of detail: its bark and its cards of needles. With `split`, the
/// trunk and the branches are parts of their own.
fn whole_tree(tree: &TreeMesh, split: bool) -> Level {
    let bark_vertices = tree.indices[..tree.needle_start]
        .iter()
        .max()
        .map_or(0, |last| *last as usize + 1);
    let vertices = (tree.vertices.iter().enumerate())
        .map(|(i, v)| {
            // The pictures of a model have their first row at `v = 0`, and a file has the
            // upper end of a picture of bark first.
            let uv = if i < bark_vertices {
                Vec2::new(v.uv.x, -v.uv.y)
            } else {
                v.uv
            };
            vertex(v.position, v.normal, uv)
        })
        .collect();
    let mut level = of_mesh(vertices, tree.indices.clone(), TRUNK_PART);
    // The bark is not dimmed by the crown, the cards of needles are.
    for (shade, v) in level
        .shades
        .iter_mut()
        .zip(&tree.vertices)
        .skip(bark_vertices)
    {
        *shade = v.occlusion;
    }
    let ends = [tree.branch_start, tree.needle_start, tree.indices.len()].map(|at| at as u32);
    let [trunk_end, bark_end, end] = ends;
    level.parts[0].count = if split { trunk_end } else { bark_end };
    if split {
        level.parts.push(Part {
            material: BRANCH_PART,
            first: trunk_end,
            count: bark_end - trunk_end,
        });
    }
    level.parts.push(Part {
        material: NEEDLES,
        first: bark_end,
        count: end - bark_end,
    });
    level
}

/// The views of the atlas that look at the tree level, its first row.
fn views_from_level(atlas: &Picture) -> Texture {
    let size = [atlas.size[0], CELL[1] as u32];
    let bytes = 4 * size[0] as usize * size[1] as usize;
    Texture {
        size,
        rgba: atlas.rgba[..bytes].to_vec(),
    }
}

/// The texels of a picture that are not cut out.
fn kept(picture: &[u8]) -> impl Iterator<Item = &[u8; 4]> {
    let texels = picture.as_chunks::<4>().0.iter();
    texels.filter(|texel| texel[3] >= 128)
}

/// One triangle as wide at its foot as the tree is wide on average, which the views of
/// the billboard that look at it level measure.
fn far_tree(frame: &Frame, atlas: &Picture, height_m: f32) -> Level {
    let level = views_from_level(atlas);
    // What a view covers of the part of its cell that the tree is drawn in.
    let texels = VIEWS_AROUND * INNER[0] * INNER[1];
    let share = kept(&level.rgba).count() as f32 / texels as f32;
    // That part is as high as the frame and twice as wide as its radius.
    let area = share * 2.0 * frame.radius * (frame.top - frame.bottom) / (height_m * height_m);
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

/// The mean of the values of a grey picture.
fn mean_value(texture: &Texture) -> f32 {
    let texels = texture.rgba.as_chunks::<4>().0;
    let sum: u64 = texels.iter().map(|texel| u64::from(texel[0])).sum();
    sum as f32 / (texels.len().max(1) as f32 * 255.0)
}
