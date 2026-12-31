//! The curve of a path on the map plane, and a height along it that never goes beyond the
//! values of the two knots that it is between.

use glam::Vec2;

/// A place along the curve: where it is, which way it goes and how far it is from the start.
#[derive(Clone, Copy, Debug)]
pub struct Step {
    pub at: Vec2,
    /// Of length 1.
    pub direction: Vec2,
    pub s: f32,
}

/// A knot of a profile: how far along the path, and a value there.
pub type Knot = (f32, f32);

/// The places of a centripetal Catmull-Rom curve through `places`, whose first and last
/// only give the direction at the ends, about `every` metres apart, and the place of each
/// of the others.
pub fn trace(places: &[Vec2], every: f32) -> (Vec<Step>, Vec<usize>) {
    let mut steps: Vec<Step> = Vec::new();
    let mut knots = vec![0];
    for four in places.windows(4) {
        let [p0, p1, p2, p3] = [four[0], four[1], four[2], four[3]];
        let gap = |a: Vec2, b: Vec2| a.distance(b).sqrt().max(1e-3);
        let (d0, d1, d2) = (gap(p0, p1), gap(p1, p2), gap(p2, p3));
        let m1 = d1 * ((p1 - p0) / d0 - (p2 - p0) / (d0 + d1) + (p2 - p1) / d1);
        let m2 = d1 * ((p2 - p1) / d1 - (p3 - p1) / (d1 + d2) + (p3 - p2) / d2);
        let point = |t: f32| {
            let (t2, t3) = (t * t, t * t * t);
            p1 * (2.0 * t3 - 3.0 * t2 + 1.0)
                + m1 * (t3 - 2.0 * t2 + t)
                + p2 * (3.0 * t2 - 2.0 * t3)
                + m2 * (t3 - t2)
        };
        let slope = |t: f32| {
            let t2 = t * t;
            (p1 - p2) * (6.0 * (t2 - t))
                + m1 * (3.0 * t2 - 4.0 * t + 1.0)
                + m2 * (3.0 * t2 - 2.0 * t)
        };
        let chord = (p2 - p1).normalize_or(Vec2::X);
        const ROUGH: usize = 16;
        let rough: f32 = (0..ROUGH)
            .map(|i| point(i as f32 / ROUGH as f32).distance(point((i + 1) as f32 / ROUGH as f32)))
            .sum();
        let count = (rough / every).ceil().max(1.0) as usize;
        for i in usize::from(!steps.is_empty())..=count {
            let t = i as f32 / count as f32;
            // Exactly on the points, for the paths that share them.
            let at = match i {
                0 => p1,
                _ if i == count => p2,
                _ => point(t),
            };
            let s = steps
                .last()
                .map_or(0.0, |last| last.s + last.at.distance(at).max(1e-3));
            steps.push(Step {
                at,
                direction: slope(t).normalize_or(chord),
                s,
            });
        }
        knots.push(steps.len() - 1);
    }
    (steps, knots)
}

/// Calls `set` with each of `along`, distances that only grow, and the value there of a
/// monotone cubic through the knots. `beyond` are knots past each end, which give the slope
/// there.
pub fn profile(
    knots: &[Knot],
    beyond: [Option<Knot>; 2],
    along: impl Iterator<Item = f32>,
    mut set: impl FnMut(usize, f32),
) {
    let secant = |a: Knot, b: Knot| (b.1 - a.1) / (b.0 - a.0).max(1e-3);
    let last = knots.len() - 1;
    let length = knots[last].0;
    let before = beyond[0].map(|(s, y)| (-s, y));
    let after = beyond[1].map(|(s, y)| (length + s, y));
    let slopes: Vec<f32> = (0..=last)
        .map(|i| {
            let previous = if i > 0 { Some(knots[i - 1]) } else { before };
            let next = if i < last { Some(knots[i + 1]) } else { after };
            match (previous, next) {
                (Some(a), Some(b)) => {
                    let (d0, d1) = (secant(a, knots[i]), secant(knots[i], b));
                    if d0 * d1 <= 0.0 {
                        return 0.0;
                    }
                    let (h0, h1) = (knots[i].0 - a.0, b.0 - knots[i].0);
                    let (w0, w1) = (2.0 * h1 + h0, h1 + 2.0 * h0);
                    (w0 + w1) / (w0 / d0 + w1 / d1)
                }
                (Some(a), None) => secant(a, knots[i]),
                (None, Some(b)) => secant(knots[i], b),
                (None, None) => 0.0,
            }
        })
        .collect();
    let mut i = 0;
    for (index, s) in along.enumerate() {
        while i + 1 < last && s > knots[i + 1].0 {
            i += 1;
        }
        let ((s0, y0), (s1, y1)) = (knots[i], knots[i + 1]);
        let h = (s1 - s0).max(1e-3);
        let t = ((s - s0) / h).clamp(0.0, 1.0);
        let (t2, t3) = (t * t, t * t * t);
        // Written from `y0`, so that a level stretch is level to the last bit.
        let y = y0
            + (y1 - y0) * (3.0 * t2 - 2.0 * t3)
            + h * (slopes[i] * (t3 - 2.0 * t2 + t) + slopes[i + 1] * (t3 - t2));
        set(index, y);
    }
}

/// The nearest point of a segment to `p`, as a fraction of it, and how far it is.
pub fn nearest(a: Vec2, b: Vec2, p: Vec2) -> (f32, f32) {
    let along = b - a;
    let t = ((p - a).dot(along) / along.length_squared().max(1e-12)).clamp(0.0, 1.0);
    (t, p.distance(a + along * t))
}
