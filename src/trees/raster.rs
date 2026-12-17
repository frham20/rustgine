//! A software renderer for the tree preview. The editor shows its picture as an
//! ordinary image, so the preview needs no Direct3D pass of its own, and the
//! same code makes the thumbnails of the library and the picture that a
//! package carries. Triangles are sorted into bands of rows, which rayon fills
//! in parallel.

use super::{
    model::{Material, TreeMesh},
    texture::Texture,
};
use glam::{Vec2, Vec3};
use rayon::prelude::*;

/// How the preview draws the tree.
#[derive(Clone, Copy, PartialEq, Eq, Debug, Default)]
pub enum ViewMode {
    #[default]
    Lit,
    /// The lit tree under the edges of its triangles.
    Wireframe,
    /// The trunk and the branches as lines.
    Skeleton,
}

#[derive(Clone, Copy, PartialEq, Debug)]
pub struct ViewSettings {
    pub mode: ViewMode,
    pub sun_azimuth_deg: f32,
    pub sun_elevation_deg: f32,
    /// Whether the ground is drawn under the tree.
    pub ground: bool,
}

impl Default for ViewSettings {
    fn default() -> Self {
        Self {
            mode: ViewMode::Lit,
            sun_azimuth_deg: 140.0,
            sun_elevation_deg: 42.0,
            ground: true,
        }
    }
}

impl ViewSettings {
    /// The direction toward the Sun.
    fn sun(&self) -> Vec3 {
        let (azimuth, elevation) = (
            self.sun_azimuth_deg.to_radians(),
            self.sun_elevation_deg.to_radians(),
        );
        Vec3::new(
            elevation.cos() * azimuth.cos(),
            elevation.sin(),
            elevation.cos() * azimuth.sin(),
        )
    }
}

/// A camera that turns round a point.
#[derive(Clone, Copy, PartialEq, Debug)]
pub struct OrbitCamera {
    pub yaw: f32,
    pub pitch: f32,
    pub distance: f32,
    pub target: Vec3,
}

const FOV_Y: f32 = 30.0 * std::f32::consts::PI / 180.0;
const MIN_PITCH: f32 = -0.05;
const MAX_PITCH: f32 = 1.45;

impl OrbitCamera {
    /// A camera that sees a tree of `height` metres whole.
    pub fn framing(height: f32) -> Self {
        Self {
            yaw: 0.6,
            pitch: 0.18,
            distance: height * 0.58 / (FOV_Y * 0.5).tan(),
            target: Vec3::new(0.0, height * 0.48, 0.0),
        }
    }

    pub fn turn(&mut self, yaw: f32, pitch: f32) {
        self.yaw += yaw;
        self.pitch = (self.pitch + pitch).clamp(MIN_PITCH, MAX_PITCH);
    }

    pub fn zoom(&mut self, factor: f32) {
        self.distance = (self.distance * factor).clamp(1.0, 400.0);
    }

    fn eye(&self) -> Vec3 {
        self.target
            + self.distance
                * Vec3::new(
                    self.pitch.cos() * self.yaw.sin(),
                    self.pitch.sin(),
                    self.pitch.cos() * self.yaw.cos(),
                )
    }

    fn basis(&self) -> (Vec3, Vec3, Vec3) {
        let forward = (self.target - self.eye()).normalize();
        let right = forward.cross(Vec3::Y).normalize();
        (forward, right, right.cross(forward))
    }
}

/// A picture of straight RGBA, 8 bits a channel, in sRGB.
pub struct Image {
    pub size: [u32; 2],
    pub rgba: Vec<u8>,
}

// Rows that one task fills.
const BAND: usize = 16;
const NEAR: f32 = 0.05;

struct Projector {
    eye: Vec3,
    forward: Vec3,
    right: Vec3,
    up: Vec3,
    tan: f32,
    size: Vec2,
}

impl Projector {
    fn new(camera: &OrbitCamera, size: Vec2) -> Self {
        let (forward, right, up) = camera.basis();
        Self {
            eye: camera.eye(),
            forward,
            right,
            up,
            tan: (FOV_Y * 0.5).tan(),
            size,
        }
    }

    /// The pixel that a point falls on, and its distance along the view.
    fn project(&self, point: Vec3) -> (Vec2, f32) {
        let v = point - self.eye;
        let depth = v.dot(self.forward);
        let scale = 1.0 / (depth.max(1e-4) * self.tan);
        let aspect = self.size.x / self.size.y;
        let x = v.dot(self.right) * scale / aspect;
        let y = v.dot(self.up) * scale;
        (
            Vec2::new((x * 0.5 + 0.5) * self.size.x, (0.5 - y * 0.5) * self.size.y),
            depth,
        )
    }

    /// The direction of the ray through the pixel `(x, y)`.
    fn ray(&self, x: f32, y: f32) -> Vec3 {
        let aspect = self.size.x / self.size.y;
        let ndc_x = x / self.size.x * 2.0 - 1.0;
        let ndc_y = 1.0 - y / self.size.y * 2.0;
        (self.forward + self.right * ndc_x * self.tan * aspect + self.up * ndc_y * self.tan)
            .normalize()
    }
}

struct Triangle {
    corner: [Vec2; 3],
    inverse_depth: [f32; 3],
    index: [u32; 3],
    needles: bool,
    inverse_area: f32,
    /// One over the length of the edge opposite each corner, to turn an edge
    /// function into a distance in pixels.
    inverse_length: [f32; 3],
}

fn edge(a: Vec2, b: Vec2, p: Vec2) -> f32 {
    (b.x - a.x) * (p.y - a.y) - (b.y - a.y) * (p.x - a.x)
}

// Gamma 2 stands for sRGB, which is close and costs a multiplication and a
// square root instead of a power.
fn to_linear(c: f32) -> f32 {
    c * c
}

fn encode(c: f32) -> u8 {
    (c.clamp(0.0, 1.0).sqrt() * 255.0 + 0.5) as u8
}

/// Filmic curve that keeps the sunlit needles from clipping.
fn tonemap(x: f32) -> f32 {
    (x * (2.51 * x + 0.03)) / (x * (2.43 * x + 0.59) + 0.14)
}

const HORIZON: [f32; 3] = [0.74, 0.82, 0.89];
const ZENITH: [f32; 3] = [0.27, 0.45, 0.72];
const SKELETON_BACKGROUND: [f32; 3] = [0.09, 0.09, 0.10];

fn mix3(a: [f32; 3], b: [f32; 3], t: f32) -> [f32; 3] {
    [0, 1, 2].map(|i| a[i] + (b[i] - a[i]) * t)
}

fn smoothstep(low: f32, high: f32, x: f32) -> f32 {
    let t = ((x - low) / (high - low)).clamp(0.0, 1.0);
    t * t * (3.0 - 2.0 * t)
}

/// The sky and the ground behind the tree, in display colours.
fn background(
    projector: &Projector,
    x: f32,
    y: f32,
    settings: &ViewSettings,
    crown: (f32, f32),
) -> [f32; 3] {
    if settings.mode == ViewMode::Skeleton {
        return SKELETON_BACKGROUND;
    }
    let ray = projector.ray(x, y);
    let sky = mix3(HORIZON, ZENITH, smoothstep(0.0, 0.7, ray.y).sqrt());
    if !settings.ground || ray.y > -1e-3 {
        return if ray.y > -1e-3 {
            sky
        } else {
            mix3(HORIZON, [0.36, 0.42, 0.26], 0.4)
        };
    }
    let t = -projector.eye.y / ray.y;
    let hit = projector.eye + ray * t;
    let (crown_radius, height) = crown;
    let sun = settings.sun();
    let toward = Vec2::new(sun.x, sun.z).normalize_or(Vec2::X);
    let along_shadow = -toward * height * 0.42 / sun.y.max(0.25);
    let d = Vec2::new(hit.x, hit.z) - along_shadow * 0.5;
    let along = d.dot(toward) / (1.0 + 0.5 / sun.y.max(0.25));
    let across = d.dot(Vec2::new(-toward.y, toward.x));
    let r = (along * along + across * across).sqrt() / (crown_radius * 0.9).max(0.5);
    let shadow = 1.0 - 0.5 * smoothstep(1.1, 0.5, r);
    let trunk = Vec2::new(hit.x, hit.z).length() / (crown_radius * 0.35).max(0.4);
    let contact = 1.0 - 0.35 * (-trunk * trunk).exp();
    let ground = [0.37, 0.43, 0.27].map(|c| c * shadow * contact);
    // The ground fades into the haze with distance.
    mix3(ground, HORIZON, smoothstep(25.0, 140.0, t))
}

/// Draws the tree into a new picture of `size` pixels, from `supersample` ×
/// `supersample` samples each.
pub fn render(
    mesh: &TreeMesh,
    texture: &Texture,
    tone: f32,
    camera: &OrbitCamera,
    settings: &ViewSettings,
    size: [u32; 2],
    supersample: u32,
) -> Image {
    let ss = supersample.clamp(1, 3) as usize;
    let out_size = size.map(|side| side.max(1) as usize);
    let (width, height) = (out_size[0] * ss, out_size[1] * ss);
    let projector = Projector::new(camera, Vec2::new(width as f32, height as f32));
    let crown = (mesh.crown_diameter() * 0.5, mesh.max.y);
    let sun = settings.sun();

    let mut frame = vec![0u8; width * height * 4];
    let mut depth = vec![0.0f32; width * height];

    let projected: Vec<(Vec2, f32)> = mesh
        .vertices
        .par_iter()
        .map(|vertex| projector.project(vertex.position))
        .collect();

    let lit = settings.mode != ViewMode::Skeleton;
    let mut triangles = Vec::new();
    if lit {
        for (index, corners) in mesh.indices.as_chunks::<3>().0.iter().enumerate() {
            let ids = *corners;
            let screen = ids.map(|id| projected[id as usize]);
            if screen.iter().any(|(_, z)| *z < NEAR) {
                continue;
            }
            let mut ids = ids;
            let mut corner = screen.map(|(p, _)| p);
            let mut inverse_depth = screen.map(|(_, z)| 1.0 / z);
            let mut area = edge(corner[0], corner[1], corner[2]);
            if area < 0.0 {
                corner.swap(1, 2);
                inverse_depth.swap(1, 2);
                ids.swap(1, 2);
                area = -area;
            }
            if area < 1e-3 {
                continue;
            }
            let length = |a: Vec2, b: Vec2| 1.0 / a.distance(b).max(1e-3);
            triangles.push(Triangle {
                corner,
                inverse_depth,
                index: ids,
                needles: index * 3 >= mesh.needle_start,
                inverse_area: 1.0 / area,
                inverse_length: [
                    length(corner[1], corner[2]),
                    length(corner[2], corner[0]),
                    length(corner[0], corner[1]),
                ],
            });
        }
    }

    let bands = height.div_ceil(BAND);
    let mut bins: Vec<Vec<u32>> = vec![Vec::new(); bands];
    for (id, triangle) in triangles.iter().enumerate() {
        let low = triangle.corner.iter().map(|c| c.y).fold(f32::MAX, f32::min);
        let high = triangle.corner.iter().map(|c| c.y).fold(f32::MIN, f32::max);
        let left = triangle.corner.iter().map(|c| c.x).fold(f32::MAX, f32::min);
        let right = triangle.corner.iter().map(|c| c.x).fold(f32::MIN, f32::max);
        if high < 0.0 || low >= height as f32 || right < 0.0 || left >= width as f32 {
            continue;
        }
        let first = (low.max(0.0) as usize) / BAND;
        let last = ((high.max(0.0) as usize) / BAND).min(bands - 1);
        for bin in &mut bins[first..=last] {
            bin.push(id as u32);
        }
    }

    let wireframe = settings.mode == ViewMode::Wireframe;
    frame
        .par_chunks_mut(width * 4 * BAND)
        .zip(depth.par_chunks_mut(width * BAND))
        .zip(bins.par_iter())
        .enumerate()
        .for_each(|(band, ((rows, depths), bin))| {
            let top = band * BAND;
            let band_height = rows.len() / (width * 4);
            for y in 0..band_height {
                for x in 0..width {
                    let sky = background(
                        &projector,
                        x as f32 + 0.5,
                        (top + y) as f32 + 0.5,
                        settings,
                        crown,
                    );
                    let at = (y * width + x) * 4;
                    for c in 0..3 {
                        rows[at + c] = (sky[c].clamp(0.0, 1.0) * 255.0 + 0.5) as u8;
                    }
                    rows[at + 3] = 255;
                }
            }
            for &id in bin {
                let triangle = &triangles[id as usize];
                let [a, b, c] = triangle.corner;
                let x_low = a.x.min(b.x).min(c.x).floor().max(0.0) as usize;
                let x_high = (a.x.max(b.x).max(c.x).ceil().max(0.0) as usize).min(width - 1);
                let y_low = (a.y.min(b.y).min(c.y).floor().max(top as f32) as usize).max(top);
                let y_high =
                    (a.y.max(b.y).max(c.y).ceil().max(0.0) as usize).min(top + band_height - 1);
                if y_low > y_high || x_low > x_high {
                    continue;
                }
                let vertices = triangle.index.map(|i| &mesh.vertices[i as usize]);
                for y in y_low..=y_high {
                    for x in x_low..=x_high {
                        let p = Vec2::new(x as f32 + 0.5, y as f32 + 0.5);
                        let w0 = edge(b, c, p);
                        let w1 = edge(c, a, p);
                        let w2 = edge(a, b, p);
                        if w0 < 0.0 || w1 < 0.0 || w2 < 0.0 {
                            continue;
                        }
                        let bary = [
                            w0 * triangle.inverse_area,
                            w1 * triangle.inverse_area,
                            w2 * triangle.inverse_area,
                        ];
                        let inverse_depth = bary[0] * triangle.inverse_depth[0]
                            + bary[1] * triangle.inverse_depth[1]
                            + bary[2] * triangle.inverse_depth[2];
                        let slot = (y - top) * width + x;
                        if inverse_depth <= depths[slot] {
                            continue;
                        }
                        let weight = [
                            bary[0] * triangle.inverse_depth[0] / inverse_depth,
                            bary[1] * triangle.inverse_depth[1] / inverse_depth,
                            bary[2] * triangle.inverse_depth[2] / inverse_depth,
                        ];
                        let mix2 = |f: fn(&super::model::Vertex) -> Vec2| {
                            f(vertices[0]) * weight[0]
                                + f(vertices[1]) * weight[1]
                                + f(vertices[2]) * weight[2]
                        };
                        let uv = mix2(|v| v.uv);
                        let (albedo, material) = if triangle.needles {
                            let texel = texture.sample(uv.x, uv.y);
                            if texel[3] < 0.5 {
                                continue;
                            }
                            let tint = mix3([0.7, 1.0, 1.15], [1.5, 1.3, 0.6], tone);
                            (
                                [0, 1, 2].map(|i| to_linear(texel[i]) * tint[i] * 0.3),
                                Material::Needles,
                            )
                        } else {
                            let grain =
                                0.8 + 0.2 * (uv.x * std::f32::consts::TAU * 6.0 + uv.y * 2.0).sin();
                            ([0.11 * grain, 0.07 * grain, 0.045 * grain], Material::Bark)
                        };
                        depths[slot] = inverse_depth;
                        let normal = (vertices[0].normal * weight[0]
                            + vertices[1].normal * weight[1]
                            + vertices[2].normal * weight[2])
                            .normalize_or(Vec3::Y);
                        let occlusion = vertices[0].occlusion * weight[0]
                            + vertices[1].occlusion * weight[1]
                            + vertices[2].occlusion * weight[2];
                        let facing = normal.dot(sun);
                        let direct = match material {
                            // Foliage is lit round the edge of its shade, since light
                            // goes through needles.
                            Material::Needles => ((facing + 0.45) / 1.45).clamp(0.0, 1.0),
                            Material::Bark => facing.max(0.0),
                        };
                        let sky_light = {
                            let up = normal.y * 0.5 + 0.5;
                            [
                                0.06 + (0.22 - 0.06) * up,
                                0.08 + (0.30 - 0.08) * up,
                                0.05 + (0.46 - 0.05) * up,
                            ]
                        };
                        let shade = occlusion * occlusion * occlusion;
                        let mut color = [0, 1, 2].map(|i| {
                            let sun_color = [2.6, 2.4, 2.05][i];
                            albedo[i] * (sun_color * direct * shade + sky_light[i] * occlusion)
                        });
                        if wireframe {
                            let near = (w0 * triangle.inverse_length[0])
                                .min(w1 * triangle.inverse_length[1])
                                .min(w2 * triangle.inverse_length[2]);
                            color = color.map(|c| c * 0.45);
                            if near < 0.7 {
                                color = [1.2, 1.2, 1.2];
                            }
                        }
                        let target = (y - top) * width * 4 + x * 4;
                        for i in 0..3 {
                            rows[target + i] = encode(tonemap(color[i]));
                        }
                    }
                }
            }
        });

    if settings.mode == ViewMode::Skeleton {
        draw_skeleton(mesh, &projector, &mut frame, width, height);
    }

    if ss == 1 {
        return Image {
            size: size.map(|side| side.max(1)),
            rgba: frame,
        };
    }
    let mut rgba = vec![0u8; out_size[0] * out_size[1] * 4];
    rgba.par_chunks_mut(out_size[0] * 4)
        .enumerate()
        .for_each(|(y, row)| {
            for x in 0..out_size[0] {
                let mut sum = [0u32; 3];
                for dy in 0..ss {
                    for dx in 0..ss {
                        let at = ((y * ss + dy) * width + x * ss + dx) * 4;
                        for c in 0..3 {
                            sum[c] += frame[at + c] as u32;
                        }
                    }
                }
                let count = (ss * ss) as u32;
                for c in 0..3 {
                    row[x * 4 + c] = ((sum[c] + count / 2) / count) as u8;
                }
                row[x * 4 + 3] = 255;
            }
        });
    Image {
        size: size.map(|side| side.max(1)),
        rgba,
    }
}

/// The lines of the trunk and branches, lighter where they are near.
fn draw_skeleton(
    mesh: &TreeMesh,
    projector: &Projector,
    frame: &mut [u8],
    width: usize,
    height: usize,
) {
    let thickness = (width as f32 / 900.0).max(1.0);
    for (index, line) in mesh.skeleton.iter().enumerate() {
        let trunk = index == 0;
        let projected: Vec<(Vec2, f32)> = line.iter().map(|&p| projector.project(p)).collect();
        for pair in projected.windows(2) {
            let ((a, za), (b, zb)) = (pair[0], pair[1]);
            if za < NEAR || zb < NEAR {
                continue;
            }
            let steps = a.distance(b).ceil().max(1.0) as usize;
            for step in 0..=steps {
                let t = step as f32 / steps as f32;
                let p = a.lerp(b, t);
                let radius = if trunk { thickness * 1.8 } else { thickness };
                let (x_low, x_high) = (
                    (p.x - radius).floor().max(0.0) as usize,
                    ((p.x + radius).ceil().max(0.0) as usize).min(width - 1),
                );
                let (y_low, y_high) = (
                    (p.y - radius).floor().max(0.0) as usize,
                    ((p.y + radius).ceil().max(0.0) as usize).min(height - 1),
                );
                for y in y_low..=y_high {
                    for x in x_low..=x_high {
                        let at = (y * width + x) * 4;
                        let color = if trunk {
                            [210, 160, 110]
                        } else {
                            [120, 200, 140]
                        };
                        frame[at..at + 3].copy_from_slice(&color);
                    }
                }
            }
        }
    }
}
