//! The picture of a spray of needles, which every needle card of a tree wears.
//! It is drawn by the program, so that it needs no file and a tree exports
//! with the very picture that its preview shows.

/// The size of the picture of a spray, in pixels.
pub const SPRAY_SIZE: [u32; 2] = [128, 256];

/// Straight RGBA, 8 bits a channel, row 0 at the base of the spray.
pub struct Texture {
    pub size: [u32; 2],
    pub rgba: Vec<u8>,
}

impl Texture {
    /// The colour at `(u, v)` in `0..1`, blended between the four nearest texels.
    /// `u` runs across the spray and `v` from its base to its tip.
    pub fn sample(&self, u: f32, v: f32) -> [f32; 4] {
        let [width, height] = self.size.map(|side| side as usize);
        let x = (u * width as f32 - 0.5).clamp(0.0, (width - 1) as f32);
        let y = (v * height as f32 - 0.5).clamp(0.0, (height - 1) as f32);
        let (x0, y0) = (x as usize, y as usize);
        let (x1, y1) = ((x0 + 1).min(width - 1), (y0 + 1).min(height - 1));
        let (fx, fy) = (x - x0 as f32, y - y0 as f32);
        let texel = |x: usize, y: usize| {
            let at = 4 * (y * width + x);
            let alpha = self.rgba[at + 3] as f32 / 255.0;
            // Weighted by opacity, so that the clear texels do not darken the
            // edges of the needles.
            [
                self.rgba[at] as f32 / 255.0 * alpha,
                self.rgba[at + 1] as f32 / 255.0 * alpha,
                self.rgba[at + 2] as f32 / 255.0 * alpha,
                alpha,
            ]
        };
        let (a, b, c, d) = (texel(x0, y0), texel(x1, y0), texel(x0, y1), texel(x1, y1));
        let mix = |i: usize| {
            (a[i] * (1.0 - fx) + b[i] * fx) * (1.0 - fy) + (c[i] * (1.0 - fx) + d[i] * fx) * fy
        };
        let alpha = mix(3);
        if alpha <= 1e-4 {
            return [0.0; 4];
        }
        [mix(0) / alpha, mix(1) / alpha, mix(2) / alpha, alpha]
    }
}

/// A small generator of numbers in `0..1`, the same on every machine.
pub struct Random(u64);

impl Random {
    pub fn new(seed: u32) -> Self {
        let mut random = Self(u64::from(seed) ^ 0x9E37_79B9_7F4A_7C15);
        random.next();
        random.next();
        random
    }

    pub fn next(&mut self) -> f32 {
        // splitmix64.
        self.0 = self.0.wrapping_add(0x9E37_79B9_7F4A_7C15);
        let mut z = self.0;
        z = (z ^ (z >> 30)).wrapping_mul(0xBF58_476D_1CE4_E5B9);
        z = (z ^ (z >> 27)).wrapping_mul(0x94D0_49BB_1331_11EB);
        z ^= z >> 31;
        (z >> 40) as f32 / (1u64 << 24) as f32
    }

    /// A number in `-1..1`.
    pub fn signed(&mut self) -> f32 {
        self.next() * 2.0 - 1.0
    }
}

/// The distance from a point to a segment.
fn distance_to_segment(p: [f32; 2], a: [f32; 2], b: [f32; 2]) -> f32 {
    let ab = [b[0] - a[0], b[1] - a[1]];
    let ap = [p[0] - a[0], p[1] - a[1]];
    let length2 = (ab[0] * ab[0] + ab[1] * ab[1]).max(1e-6);
    let t = ((ap[0] * ab[0] + ap[1] * ab[1]) / length2).clamp(0.0, 1.0);
    let d = [ap[0] - ab[0] * t, ap[1] - ab[1] * t];
    (d[0] * d[0] + d[1] * d[1]).sqrt()
}

struct Stroke {
    from: [f32; 2],
    to: [f32; 2],
    radius: f32,
    color: [f32; 3],
}

/// A spray of needles along a thin stem: pairs of needles that sweep toward the
/// tip, longest near the base. The colour is a neutral dark green that the
/// shader tints.
pub fn needle_spray() -> Texture {
    let [width, height] = SPRAY_SIZE.map(|side| side as usize);
    let mut rgba = vec![0u8; width * height * 4];
    let mut random = Random::new(1);
    let mut strokes = Vec::new();
    let middle = width as f32 / 2.0;
    strokes.push(Stroke {
        from: [middle, 2.0],
        to: [middle, height as f32 - 4.0],
        radius: 1.6,
        color: [0.30, 0.22, 0.14],
    });
    const STEPS: usize = 22;
    for step in 0..STEPS {
        let v = 0.05 + 0.93 * step as f32 / (STEPS - 1) as f32;
        // Needles are short at the base, longest a little way up, and shorten
        // to the tip.
        let envelope = (v / 0.18).min(1.0) * (1.0 - 0.8 * v * v);
        for side in [-1.0f32, 1.0] {
            for _ in 0..3 {
                let y = v * height as f32 + random.signed() * 3.0;
                let length = 60.0 * envelope * (0.8 + 0.3 * random.next());
                let sweep = (58.0 + 14.0 * random.signed()).to_radians();
                let shade = 0.75 + 0.5 * random.next();
                strokes.push(Stroke {
                    from: [middle, y],
                    to: [
                        middle + side * length * sweep.sin(),
                        y + length * sweep.cos(),
                    ],
                    radius: 1.15 + 0.3 * random.next(),
                    color: [0.17 * shade, 0.36 * shade, 0.20 * shade],
                });
            }
        }
    }
    for stroke in &strokes {
        let reach = stroke.radius + 1.0;
        let low = |a: f32, b: f32| (a.min(b) - reach).floor().max(0.0) as usize;
        let high = |a: f32, b: f32, side: usize| ((a.max(b) + reach).ceil() as usize).min(side - 1);
        let (x_range, y_range) = (
            low(stroke.from[0], stroke.to[0])..=high(stroke.from[0], stroke.to[0], width),
            low(stroke.from[1], stroke.to[1])..=high(stroke.from[1], stroke.to[1], height),
        );
        for y in y_range {
            for x in x_range.clone() {
                let d =
                    distance_to_segment([x as f32 + 0.5, y as f32 + 0.5], stroke.from, stroke.to);
                let coverage = (stroke.radius + 0.5 - d).clamp(0.0, 1.0);
                let at = 4 * (y * width + x);
                let old = rgba[at + 3] as f32 / 255.0;
                if coverage > old {
                    for (channel, value) in stroke.color.iter().enumerate() {
                        rgba[at + channel] = (value.powf(1.0 / 2.2) * 255.0 + 0.5) as u8;
                    }
                    rgba[at + 3] = (coverage * 255.0 + 0.5) as u8;
                }
            }
        }
    }
    Texture {
        size: SPRAY_SIZE,
        rgba,
    }
}
