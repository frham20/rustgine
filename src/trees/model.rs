//! The mesh of a tree: its trunk and branches as tubes, and its foliage as textured
//! cards. Here grows a conifer, with its sprays of needles as pairs of cards; a
//! broadleaf grows in `broadleaf.rs` and a shrub in `shrub.rs`.

use super::{
    broadleaf,
    params::{ConiferParams, TreeParams},
    shrub,
    texture::{Random, BARK_TILE_M},
};
use glam::{Vec2, Vec3};
use std::f32::consts::TAU;

/// A vertex, laid out as the input of `shaders/tree_preview.hlsl` reads it.
#[repr(C)]
#[derive(Clone, Copy, Debug)]
pub struct Vertex {
    pub position: Vec3,
    pub normal: Vec3,
    /// On a card of foliage, `x` runs across it and `y` from its base to its
    /// tip, as in the picture of the spray or bunch. On bark, `x` goes round the branch
    /// and `y` along it, in pictures of the bark.
    pub uv: Vec2,
    /// How much light reaches the vertex, 1 in the open and less deep inside
    /// the crown. It stands for the shade of the foliage.
    pub occlusion: f32,
}

/// How finely a tree is meshed. Every level grows the same tree: the same
/// trunk, branches and sprays, with fewer of them turned into triangles.
#[derive(Clone, Copy, PartialEq, Eq, Debug, Default)]
pub enum Detail {
    #[default]
    Full,
    Reduced,
    Low,
}

/// What a level of detail keeps.
struct Level {
    trunk_sides: usize,
    branch_sides: usize,
    /// One point in so many of the trunk and of a branch carries a ring.
    trunk_stride: usize,
    branch_stride: usize,
    /// One spray in so many of each side of a branch is kept, and grown by
    /// `spray_growth` to stand for the others.
    spray_stride: usize,
    spray_growth: f32,
    /// The cards of a spray: two opened like a book, or one.
    book: bool,
}

impl Detail {
    fn level(self) -> Level {
        let (trunk_sides, branch_sides, trunk_stride, branch_stride) = match self {
            Detail::Full => (10, 5, 1, 1),
            Detail::Reduced => (7, 3, 2, 2),
            Detail::Low => (5, 3, 4, 4),
        };
        let (spray_stride, spray_growth) = match self {
            Detail::Full => (1, 1.0),
            Detail::Reduced => (2, 1.35),
            Detail::Low => (3, 1.5),
        };
        Level {
            trunk_sides,
            branch_sides,
            trunk_stride,
            branch_stride,
            spray_stride,
            spray_growth,
            book: self != Detail::Low,
        }
    }
}

/// A tree: triangles that share vertices, the bark first and then the foliage.
pub struct TreeMesh {
    pub vertices: Vec<Vertex>,
    pub indices: Vec<u32>,
    /// Where the triangles of the branches start in `indices`, after those of the trunk.
    pub branch_start: usize,
    /// Where the triangles of the foliage start in `indices`.
    pub foliage_start: usize,
    /// The trunk and the branches as lines, for the skeleton view.
    pub skeleton: Vec<Vec<Vec3>>,
    /// How many of the lines, the first ones, are trunks or stems.
    pub trunk_lines: usize,
    pub min: Vec3,
    pub max: Vec3,
}

impl TreeMesh {
    pub fn triangle_count(&self) -> usize {
        self.indices.len() / 3
    }

    /// Stretches the coordinates of the bark by how many times the pictures of the trunk
    /// and of the branches repeat (`Materials::tiling`).
    pub fn tile_bark(&mut self, [trunk, branches]: [[f32; 2]; 2]) {
        let end = |indices: &[u32]| indices.iter().max().map_or(0, |&last| last as usize + 1);
        let trunk_end = end(&self.indices[..self.branch_start]);
        let bark_end = end(&self.indices[..self.foliage_start]);
        for (i, vertex) in self.vertices[..bark_end].iter_mut().enumerate() {
            let tiling = if i < trunk_end { trunk } else { branches };
            vertex.uv *= Vec2::from(tiling);
        }
    }

    /// The cards of foliage, two triangles each.
    pub fn card_count(&self) -> usize {
        (self.indices.len() - self.foliage_start) / 6
    }

    /// The width of the crown at its widest, in metres.
    pub fn crown_diameter(&self) -> f32 {
        (self.max.x - self.min.x).max(self.max.z - self.min.z)
    }
}

#[derive(Default)]
pub(super) struct Part {
    vertices: Vec<Vertex>,
    pub(super) indices: Vec<u32>,
}

impl Part {
    pub(super) fn vertex(&mut self, vertex: Vertex) -> u32 {
        self.vertices.push(vertex);
        self.vertices.len() as u32 - 1
    }
}

/// A direction that is not along `axis`, to start a frame from.
pub(super) fn any_perpendicular(axis: Vec3) -> Vec3 {
    let reference = if axis.y.abs() < 0.95 {
        Vec3::Y
    } else {
        Vec3::X
    };
    axis.cross(reference).normalize()
}

/// The points that a level keeps, one in `stride` and always the last.
pub(super) fn thinned<T: Copy>(values: &[T], stride: usize) -> Vec<T> {
    let last = values.len() - 1;
    let kept = |i: &usize| i.is_multiple_of(stride) || *i == last;
    (0..=last).filter(kept).map(|i| values[i]).collect()
}

/// A tube along a line, its radius given at each point.
pub(super) fn tube(
    part: &mut Part,
    points: &[Vec3],
    radii: &[f32],
    sides: usize,
    occlusion: impl Fn(f32) -> f32,
) {
    let first = part.vertices.len() as u32;
    let mut normal = Vec3::ZERO;
    let mut length = 0.0;
    for (i, (&point, &radius)) in points.iter().zip(radii).enumerate() {
        let before = points[i.saturating_sub(1)];
        let after = points[(i + 1).min(points.len() - 1)];
        let tangent = (after - before).normalize_or(Vec3::Y);
        // Carries the frame along the line so that the rings do not twist.
        normal = if i == 0 {
            any_perpendicular(tangent)
        } else {
            let carried = normal - tangent * normal.dot(tangent);
            carried
                .try_normalize()
                .unwrap_or(any_perpendicular(tangent))
        };
        let binormal = tangent.cross(normal);
        if i > 0 {
            length += point.distance(points[i - 1]);
        }
        let along = i as f32 / (points.len() - 1) as f32;
        for side in 0..=sides {
            let angle = TAU * side as f32 / sides as f32;
            let outward = normal * angle.cos() + binormal * angle.sin();
            part.vertex(Vertex {
                position: point + outward * radius,
                normal: outward,
                uv: Vec2::new(side as f32 / sides as f32, length / BARK_TILE_M),
                occlusion: occlusion(along),
            });
        }
    }
    let ring = sides as u32 + 1;
    for i in 0..points.len() as u32 - 1 {
        for side in 0..sides as u32 {
            let a = first + i * ring + side;
            let (b, c, d) = (a + 1, a + ring, a + ring + 1);
            part.indices.extend([a, b, d, a, d, c]);
        }
    }
}

/// Two cards that meet along the axis of the spray and open like a book, so
/// that it has some depth from any side. Without `book` a single card stands
/// for both, wider and tilted so that it is not seen edge on from the side.
#[allow(clippy::too_many_arguments)]
fn spray(
    part: &mut Part,
    base: Vec3,
    direction: Vec3,
    length: f32,
    width: f32,
    occlusion: [f32; 2],
    crown_axis_x: f32,
    crown_axis_z: f32,
    book: bool,
) {
    let side = any_perpendicular(direction);
    let up = side.cross(direction).normalize();
    // The shade of foliage follows the outline of the crown, not the flat card,
    // so that the lighting reads as a mass.
    let middle = base + direction * length * 0.5;
    let radial = Vec3::new(middle.x - crown_axis_x, 0.0, middle.z - crown_axis_z)
        .try_normalize()
        .unwrap_or(Vec3::Y);
    let card_up = if up.y < 0.0 { -up } else { up };
    let normal = (radial * 0.75 + Vec3::Y * 0.5 + card_up * 0.35).normalize();
    let (angles, spread): (&[f32], f32) = if book {
        (&[-0.7, 0.7], 1.0)
    } else {
        (&[0.8], 1.1)
    };
    for &angle in angles {
        let across = (side * angle.cos() + up * angle.sin()) * width * spread * 0.5;
        let corners = [
            (base - across, Vec2::new(0.0, 0.0), occlusion[0]),
            (base + across, Vec2::new(1.0, 0.0), occlusion[0]),
            (
                base + direction * length + across,
                Vec2::new(1.0, 1.0),
                occlusion[1],
            ),
            (
                base + direction * length - across,
                Vec2::new(0.0, 1.0),
                occlusion[1],
            ),
        ];
        let ids = corners.map(|(position, uv, occlusion)| {
            part.vertex(Vertex {
                position,
                normal,
                uv,
                occlusion,
            })
        });
        part.indices
            .extend([ids[0], ids[1], ids[2], ids[0], ids[2], ids[3]]);
    }
}

/// Where along a line, given by its points, the fraction `f` of its length is.
fn along(points: &[Vec3], f: f32) -> (Vec3, Vec3) {
    let position = f.clamp(0.0, 1.0) * (points.len() - 1) as f32;
    let i = (position as usize).min(points.len() - 2);
    let t = position - i as f32;
    (
        points[i].lerp(points[i + 1], t),
        (points[i + 1] - points[i]).normalize_or(Vec3::X),
    )
}

/// Grows the tree that `params` describe and meshes it at `detail`.
pub fn generate(params: &TreeParams, detail: Detail) -> TreeMesh {
    match params {
        TreeParams::Conifer(params) => conifer(params, detail),
        TreeParams::Broadleaf(params) => broadleaf::generate(params, detail),
        TreeParams::Shrub(params) => shrub::generate(params, detail),
    }
}

fn conifer(params: &ConiferParams, detail: Detail) -> TreeMesh {
    let p = params.clamped();
    let level = detail.level();
    let mut random = Random::new(p.seed);
    let h = p.height_m;
    let mut bark = Part::default();
    let mut needles = Part::default();
    let mut skeleton = Vec::new();

    // The trunk leans one way and wanders a little.
    let lean_angle = random.next() * TAU;
    let lean = Vec3::new(lean_angle.cos(), 0.0, lean_angle.sin());
    let phase = [random.next() * TAU, random.next() * TAU];
    let spine = |t: f32| {
        let bend = p.lean * h * t * t;
        let wander = 0.01 * h * t.min(0.9);
        Vec3::new(
            lean.x * bend + wander * (t * 5.0 + phase[0]).sin(),
            t * h,
            lean.z * bend + wander * (t * 5.0 + phase[1]).sin(),
        )
    };
    let flare_reach = p.base_radius_m * 8.0 + 0.5;
    let radius = |t: f32| {
        let flare = (1.0 - t * h / flare_reach).max(0.0);
        (p.base_radius_m * (1.0 - p.taper * t) * (1.0 + p.flare * 2.5 * flare * flare)).max(0.02)
    };

    let rings = ((h / 0.9) as usize).clamp(10, 60);
    let trunk: Vec<Vec3> = (0..=rings)
        .map(|i| spine(i as f32 / rings as f32))
        .collect();
    let trunk_radii: Vec<f32> = (0..=rings)
        .map(|i| {
            let t = i as f32 / rings as f32;
            // The last ring closes the tip.
            if i == rings {
                0.004
            } else {
                radius(t)
            }
        })
        .collect();
    tube(
        &mut bark,
        &thinned(&trunk, level.trunk_stride),
        &thinned(&trunk_radii, level.trunk_stride),
        level.trunk_sides,
        |_| 1.0,
    );
    skeleton.push(trunk);
    let branch_start = bark.indices.len();

    let golden = 2.399_963;
    let steps = 8usize;
    let sprays_per_side = ((p.sprays as f32 * (0.45 + 0.55 * p.density)).round() as usize).max(2);
    for whorl in 0..p.whorls {
        let u = (whorl as f32 + 0.5) / p.whorls as f32;
        let t = p.crown_start + (0.985 - p.crown_start) * u;
        let profile = (1.0 - u).powf(p.crown_shape) * 0.92 + 0.08;
        let phase = whorl as f32 * golden + random.next() * 0.6;
        let root = spine(t);
        let trunk_radius = radius(t);
        for branch in 0..p.branches_per_whorl {
            let azimuth = phase
                + branch as f32 * TAU / p.branches_per_whorl as f32
                + random.signed() * 0.35 * (0.3 + p.gnarl);
            let length = p.branch_length
                * h
                * profile
                * (0.85 - 0.25 * p.gnarl + (0.3 + 0.5 * p.gnarl) * random.next());
            let pitch0 =
                (90.0 - p.branch_angle_deg).to_radians() + random.signed() * 0.12 * (0.5 + p.gnarl);
            let uplift = 0.35 * (0.4 + 0.6 * p.droop);

            let out = Vec3::new(azimuth.cos(), 0.0, azimuth.sin());
            let mut position = root + out * trunk_radius * 0.7;
            let mut points = vec![position];
            let (mut yaw, mut wobble) = (azimuth, 0.0f32);
            for step in 0..steps {
                let f = (step as f32 + 0.5) / steps as f32;
                yaw += random.signed() * 0.12 * p.gnarl;
                wobble += random.signed() * 0.1 * p.gnarl;
                let tip = ((f - 0.55) / 0.45).clamp(0.0, 1.0);
                let pitch = pitch0 - p.droop * 0.9 * f + uplift * tip * tip + wobble;
                let direction = Vec3::new(
                    pitch.cos() * yaw.cos(),
                    pitch.sin(),
                    pitch.cos() * yaw.sin(),
                );
                position += direction * (length / steps as f32);
                points.push(position);
            }
            let root_radius = (trunk_radius * 0.22).max(0.012);
            let radii: Vec<f32> = (0..=steps)
                .map(|i| {
                    let f = i as f32 / steps as f32;
                    root_radius * (0.12 + 0.88 * (1.0 - f).powf(0.9))
                })
                .collect();
            tube(
                &mut bark,
                &thinned(&points, level.branch_stride),
                &thinned(&radii, level.branch_stride),
                level.branch_sides,
                |f| 0.55 + 0.45 * f,
            );

            // Sprays hang on both sides of the branch, shorter toward its tip.
            for j in 0..sprays_per_side {
                let f = 0.2 + 0.8 * (j as f32 + 0.5) / sprays_per_side as f32;
                let (at, direction) = along(&points, f);
                let across = any_perpendicular(direction);
                for side in [-1.0f32, 1.0] {
                    let jitter =
                        Vec3::new(random.signed(), random.signed() * 1.4, random.signed()) * 0.2;
                    let twig = (direction * 0.55
                        + across * side * 0.9
                        + Vec3::NEG_Y * (0.1 + 0.3 * p.droop)
                        + jitter)
                        .normalize();
                    let twig_length = length * (0.44 - 0.28 * f) * (0.8 + 0.4 * random.next());
                    skeleton.push(vec![at, at + twig * twig_length]);
                    // Every draw above is made at every level, so that the
                    // levels grow the same tree.
                    if !j.is_multiple_of(level.spray_stride) {
                        continue;
                    }
                    let twig_length = twig_length * level.spray_growth;
                    spray(
                        &mut needles,
                        at,
                        twig,
                        twig_length,
                        twig_length * 0.8 * p.spray_width,
                        [0.25 + 0.5 * f, 0.5 + 0.5 * f],
                        root.x,
                        root.z,
                        level.book,
                    );
                }
            }
            // And a spray at the end of the branch, in line with it.
            let (at, direction) = along(&points, 0.85);
            let end_length = length * 0.2 + 0.3;
            spray(
                &mut needles,
                at,
                direction,
                end_length,
                end_length * 0.7 * p.spray_width,
                [0.8, 1.0],
                root.x,
                root.z,
                level.book,
            );
            skeleton.push(points);
        }
    }

    // The leader: sprays round the tip of the trunk, pointing up.
    let top = spine(0.93);
    for i in 0..3 {
        let a = i as f32 * TAU / 3.0 + phase[0];
        let direction = Vec3::new(0.18 * a.cos(), 1.0, 0.18 * a.sin()).normalize();
        spray(
            &mut needles,
            top,
            direction,
            h * 0.085,
            h * 0.05 * p.spray_width,
            [0.9, 1.0],
            top.x,
            top.z,
            level.book,
        );
    }

    assemble(bark, needles, branch_start, skeleton, 1)
}

/// One mesh of the bark and the foliage of a tree.
pub(super) fn assemble(
    bark: Part,
    mut foliage: Part,
    branch_start: usize,
    skeleton: Vec<Vec<Vec3>>,
    trunk_lines: usize,
) -> TreeMesh {
    let mut vertices = bark.vertices;
    let foliage_offset = vertices.len() as u32;
    vertices.append(&mut foliage.vertices);
    let mut indices = bark.indices;
    let foliage_start = indices.len();
    indices.extend(foliage.indices.iter().map(|index| index + foliage_offset));
    let (min, max) = vertices.iter().fold(
        (Vec3::splat(f32::MAX), Vec3::splat(f32::MIN)),
        |(min, max), vertex| (min.min(vertex.position), max.max(vertex.position)),
    );
    TreeMesh {
        vertices,
        indices,
        branch_start,
        foliage_start,
        skeleton,
        trunk_lines,
        min,
        max,
    }
}
