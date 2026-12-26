//! A small rasterizer on the CPU, for the pictures that are made of models and trees:
//! flat triangles with a depth test, a few samples to a pixel.

use glam::{Vec2, Vec3};

/// The colour and the depth of the samples of one view.
pub(crate) struct Canvas {
    pub size: [usize; 2],
    pub depth: Vec<f32>,
    /// Linear colour; meaningful where the depth is set.
    pub color: Vec<Vec3>,
}

impl Canvas {
    pub fn new(size: [usize; 2]) -> Self {
        Self {
            size,
            depth: vec![f32::MIN; size[0] * size[1]],
            color: vec![Vec3::ZERO; size[0] * size[1]],
        }
    }

    /// Draws one triangle, given its corners in samples with the depth, which is
    /// greater toward the viewer. `shade` gives the colour of a sample, by its
    /// place in `depth` and its barycentric weights, or nothing where the
    /// triangle is clear.
    pub fn triangle(
        &mut self,
        corners: [Vec3; 3],
        mut shade: impl FnMut(usize, [f32; 3]) -> Option<Vec3>,
    ) {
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
                if let Some(color) = shade(i, weights) {
                    self.depth[i] = depth;
                    self.color[i] = color;
                }
            }
        }
    }

    /// The mean colour of the samples of the pixel at `(x, y)` that were drawn, of
    /// `samples` across and down, and how many they are.
    pub fn pixel(&self, x: usize, y: usize, samples: usize) -> (Vec3, usize) {
        let mut color = Vec3::ZERO;
        let mut covered = 0;
        for dy in 0..samples {
            for dx in 0..samples {
                let i = (y * samples + dy) * self.size[0] + x * samples + dx;
                if self.depth[i] > f32::MIN {
                    color += self.color[i];
                    covered += 1;
                }
            }
        }
        (color / covered.max(1) as f32, covered)
    }
}
