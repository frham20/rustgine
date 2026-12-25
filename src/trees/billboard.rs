//! The farthest level of detail of a tree: two crossed cards that wear pictures
//! of it, one seen along `z` and one along `x`, side by side in one texture.

use super::{
    model::{TreeMesh, Vertex},
    texture::{srgb_byte, srgb_linear, Materials, Texture},
};
use glam::{Vec2, Vec3};

/// The size of the picture of one side of the tree, in pixels.
const VIEW: [usize; 2] = [512, 1024];
/// The samples across and along each pixel of a picture.
const SAMPLES: usize = 2;
/// The shade of a needle at the deepest point of the crown (`occlusion` 0) and in the open
/// (`occlusion` 1); the same numbers as the needle cards in `model_tree_vs`.
const SHADE_DEEP: f32 = 0.45;
const SHADE_OPEN: f32 = 1.15;

pub struct Billboard {
    /// The two cards. All of it is foliage (`needle_start` is 0), and it keeps
    /// the skeleton of the tree.
    pub mesh: TreeMesh,
    /// sRGB, with the coverage in the alpha, row 0 at the foot of the tree.
    pub color: Texture,
}

/// The colour and the depth of the samples of one view.
struct Canvas {
    size: [usize; 2],
    depth: Vec<f32>,
    /// Linear colour; meaningful where the depth is set.
    color: Vec<Vec3>,
}

impl Canvas {
    fn new(size: [usize; 2]) -> Self {
        Self {
            size,
            depth: vec![f32::MIN; size[0] * size[1]],
            color: vec![Vec3::ZERO; size[0] * size[1]],
        }
    }

    /// Draws one triangle, given its corners in samples with the depth, which is
    /// greater toward the viewer. `shade` gives the colour at barycentric
    /// weights, or nothing where the triangle is clear.
    fn triangle(&mut self, corners: [Vec3; 3], shade: impl Fn([f32; 3]) -> Option<Vec3>) {
        let [a, b, c] = corners;
        let area = (b.x - a.x) * (c.y - a.y) - (b.y - a.y) * (c.x - a.x);
        if area.abs() < 1e-6 {
            return;
        }
        let low = a.min(b).min(c);
        let high = a.max(b).max(c);
        let columns = low.x.max(0.0) as usize..(high.x.ceil().max(0.0) as usize).min(self.size[0]);
        let rows = low.y.max(0.0) as usize..(high.y.ceil().max(0.0) as usize).min(self.size[1]);
        for y in rows {
            for x in columns.clone() {
                let p = Vec2::new(x as f32 + 0.5, y as f32 + 0.5);
                let edge = |from: Vec3, to: Vec3| {
                    ((to.x - from.x) * (p.y - from.y) - (to.y - from.y) * (p.x - from.x)) / area
                };
                let weights = [edge(b, c), edge(c, a), edge(a, b)];
                if weights.iter().any(|&weight| weight < 0.0) {
                    continue;
                }
                let depth = a.z * weights[0] + b.z * weights[1] + c.z * weights[2];
                let i = y * self.size[0] + x;
                if depth <= self.depth[i] {
                    continue;
                }
                if let Some(color) = shade(weights) {
                    self.depth[i] = depth;
                    self.color[i] = color;
                }
            }
        }
    }
}

/// The texel of `texture` at `uv`, repeating outside `0..1` if `wrap`.
fn sample(texture: &Texture, uv: Vec2, wrap: bool) -> &[u8] {
    let [width, height] = texture.size.map(|side| side as usize);
    let uv = if wrap {
        uv - uv.floor()
    } else {
        uv.clamp(Vec2::ZERO, Vec2::ONE)
    };
    let x = ((uv.x * width as f32) as usize).min(width - 1);
    let y = ((uv.y * height as f32) as usize).min(height - 1);
    &texture.rgba[4 * (y * width + x)..][..4]
}

/// Draws the tree as seen along one horizontal axis. `flat` gives, for a
/// position, the place across the picture and the nearness.
fn view(
    tree: &TreeMesh,
    materials: &Materials,
    half_width: f32,
    flat: impl Fn(Vec3) -> (f32, f32),
) -> Canvas {
    let mut canvas = Canvas::new(VIEW.map(|side| side * SAMPLES));
    let [width, height] = canvas.size.map(|side| side as f32);
    let bottom = tree.min.y;
    let tall = (tree.max.y - bottom).max(1e-3);
    for (index, triangle) in tree.indices.as_chunks::<3>().0.iter().enumerate() {
        let needles = 3 * index >= tree.needle_start;
        let vertices = [0, 1, 2].map(|i| tree.vertices[triangle[i] as usize]);
        let corners = vertices.map(|vertex| {
            let (across, near) = flat(vertex.position);
            Vec3::new(
                (across / (2.0 * half_width) + 0.5) * width,
                (vertex.position.y - bottom) / tall * height,
                near,
            )
        });
        canvas.triangle(corners, |weights| {
            let mut uv = Vec2::ZERO;
            let mut occlusion = 0.0;
            for (vertex, weight) in vertices.iter().zip(weights) {
                uv += vertex.uv * weight;
                occlusion += vertex.occlusion * weight;
            }
            let texture = if needles {
                &materials.needles.color
            } else {
                &materials.bark.color
            };
            let texel = sample(texture, uv, !needles);
            if texel[3] < 128 {
                return None;
            }
            // The shade of the crown is in the picture, since the cards have none. It is the one
            // that `model_tree_vs` gives the needle cards, or the tree would jump in tone when the
            // forest swaps its meshes for the cards.
            let albedo = Vec3::new(
                srgb_linear(texel[0]),
                srgb_linear(texel[1]),
                srgb_linear(texel[2]),
            );
            Some(albedo * (SHADE_DEEP + (SHADE_OPEN - SHADE_DEEP) * occlusion))
        });
    }
    canvas
}

/// Averages the samples of a view into its half of the picture, from column
/// `left` on.
fn resolve(canvas: &Canvas, picture: &mut Texture, left: usize) {
    let stride = picture.size[0] as usize;
    for y in 0..VIEW[1] {
        for x in 0..VIEW[0] {
            let mut color = Vec3::ZERO;
            let mut covered = 0;
            for dy in 0..SAMPLES {
                for dx in 0..SAMPLES {
                    let i = (y * SAMPLES + dy) * canvas.size[0] + x * SAMPLES + dx;
                    if canvas.depth[i] > f32::MIN {
                        color += canvas.color[i];
                        covered += 1;
                    }
                }
            }
            if covered == 0 {
                continue;
            }
            let color = color / covered as f32;
            // Half of the samples or more keep a pixel under an alpha test.
            let alpha = (covered * 255 / (SAMPLES * SAMPLES)) as u8;
            picture.rgba[4 * (y * stride + left + x)..][..4].copy_from_slice(&[
                srgb_byte(color.x),
                srgb_byte(color.y),
                srgb_byte(color.z),
                alpha,
            ]);
        }
    }
}

pub fn billboard(tree: &TreeMesh, materials: &Materials) -> Billboard {
    let half_width = tree.vertices.iter().fold(0.1f32, |widest, vertex| {
        widest
            .max(vertex.position.x.abs())
            .max(vertex.position.z.abs())
    });
    let mut color = Texture::new([2 * VIEW[0] as u32, VIEW[1] as u32]);
    let along_z = view(tree, materials, half_width, |p| (p.x, p.z));
    let along_x = view(tree, materials, half_width, |p| (p.z, p.x));
    resolve(&along_z, &mut color, 0);
    resolve(&along_x, &mut color, VIEW[0]);
    color.bleed();

    let mut vertices = Vec::new();
    let mut indices = Vec::new();
    // Each card: the axis that it spans, the one that it faces, and the left
    // edge of its half of the picture.
    for (across, facing, left) in [(Vec3::X, Vec3::Z, 0.0), (Vec3::Z, Vec3::X, 0.5)] {
        let first = vertices.len() as u32;
        for (side, up) in [(-1.0, 0.0), (1.0, 0.0), (1.0, 1.0), (-1.0, 1.0)] {
            let y = tree.min.y + up * (tree.max.y - tree.min.y);
            vertices.push(Vertex {
                position: across * side * half_width + Vec3::Y * y,
                normal: (across * side * 0.6 + Vec3::Y * 0.6 + facing * 0.5).normalize(),
                uv: Vec2::new(left + (side * 0.5 + 0.5) * 0.5, up),
                occlusion: 1.0,
            });
        }
        indices.extend([0, 1, 2, 0, 2, 3].map(|i| first + i));
    }
    let (min, max) = vertices.iter().fold(
        (Vec3::splat(f32::MAX), Vec3::splat(f32::MIN)),
        |(min, max), vertex| (min.min(vertex.position), max.max(vertex.position)),
    );
    Billboard {
        mesh: TreeMesh {
            vertices,
            indices,
            needle_start: 0,
            skeleton: tree.skeleton.clone(),
            min,
            max,
        },
        color,
    }
}
