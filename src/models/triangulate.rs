//! Cuts the faces of a mesh into triangles.

use glam::{Vec2, Vec3};

/// The normal of the polygon `points`, twice as long as its area. It stands for a
/// face that is not quite flat too.
pub fn area_normal(points: &[Vec3]) -> Vec3 {
    let Some(&origin) = points.first() else {
        return Vec3::ZERO;
    };
    points
        .windows(2)
        .map(|pair| (pair[0] - origin).cross(pair[1] - origin))
        .sum()
}

/// The triangles of the polygon `points`, as indices of its corners, which turn as
/// the polygon does. A polygon may be hollow in places, but not cross itself: what
/// is left of one that does is cut as a fan.
pub fn triangles(points: &[Vec3]) -> Vec<[usize; 3]> {
    match points.len() {
        0..=2 => return Vec::new(),
        3 => return vec![[0, 1, 2]],
        _ => {}
    }
    let normal = area_normal(points).normalize_or_zero();
    let (u, v) = if normal == Vec3::ZERO {
        (Vec3::X, Vec3::Y)
    } else {
        normal.any_orthonormal_pair()
    };
    // `any_orthonormal_pair` gives u x v = normal, so the outline turns
    // counterclockwise in the plane.
    let flat: Vec<Vec2> = points
        .iter()
        .map(|p| Vec2::new(p.dot(u), p.dot(v)))
        .collect();
    let area = |a: usize, b: usize, c: usize| (flat[b] - flat[a]).perp_dot(flat[c] - flat[a]);
    let mut left: Vec<usize> = (0..points.len()).collect();
    let mut out = Vec::with_capacity(points.len() - 2);
    while left.len() > 3 {
        let count = left.len();
        let ear = (0..count).find(|&i| {
            let [a, b, c] = [
                left[(i + count - 1) % count],
                left[i],
                left[(i + 1) % count],
            ];
            area(a, b, c) > 0.0
                && !left.iter().any(|&p| {
                    ![a, b, c].contains(&p)
                        && area(a, b, p) >= 0.0
                        && area(b, c, p) >= 0.0
                        && area(c, a, p) >= 0.0
                })
        });
        let Some(i) = ear else { break };
        out.push([
            left[(i + count - 1) % count],
            left[i],
            left[(i + 1) % count],
        ]);
        left.remove(i);
    }
    out.extend((1..left.len() - 1).map(|i| [left[0], left[i], left[i + 1]]));
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    /// An L, on a wall that faces -Z, is cut without leaving its outline.
    #[test]
    fn a_hollow_polygon_keeps_its_area() {
        let outline = [[0, 0], [0, 3], [1, 3], [1, 1], [3, 1], [3, 0]]
            .map(|[x, y]| Vec3::new(x as f32, y as f32, 5.0));
        let cut = triangles(&outline);
        assert_eq!(cut.len(), 4);
        let areas: Vec<f32> = cut
            .iter()
            .map(|t| {
                let [a, b, c] = t.map(|i| outline[i]);
                -(b - a).cross(c - a).z * 0.5
            })
            .collect();
        assert!(areas.iter().all(|&area| area > 0.0));
        assert!((areas.iter().sum::<f32>() - 5.0).abs() < 1.0e-5);
    }
}
