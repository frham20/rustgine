//! Finds the terrain point under the mouse. The ray walks the grid cell by cell
//! and meets the same bilinear surface as `TerrainMap::height_at`, so nothing can
//! slip between two steps and nothing has to be rebuilt after an edit.

use crate::terrain::map::TerrainMap;
use glam::Vec3;

/// Longest distance searched, in metres. It only bounds vertical rays.
const MAX_DISTANCE: f64 = 1.0e7;

/// Returns the first point of the map that the ray from the camera meets. The
/// map is seen lowered by `drop` metres per square metre of distance to the
/// camera; the point returned is that of the flat map.
pub fn pick(map: &TerrainMap, origin: Vec3, direction: Vec3, drop: f32) -> Option<Vec3> {
    pick_on(map, &map.heights, origin, direction, drop)
}

/// The same on `heights`, which are the samples of the map or of its relief without roads.
pub fn pick_on(
    map: &TerrainMap,
    heights: &[f32],
    origin: Vec3,
    direction: Vec3,
    drop: f32,
) -> Option<Vec3> {
    let direction = direction.normalize_or_zero();
    if direction == Vec3::ZERO || !origin.is_finite() {
        return None;
    }
    let (origin, direction) = (origin.as_dvec3(), direction.as_dvec3());
    let cells = i64::from(map.cells);
    let step = f64::from(map.step_m);
    // The ray in cell units along X and Z; heights and distances stay in metres.
    let start = [origin.x, origin.z].map(|v| v / step + cells as f64 * 0.5);
    let slope = [direction.x, direction.z].map(|v| v / step);
    // Seen from the flat map, the ray rises by this times its length squared.
    let rise = f64::from(drop) * (direction.x * direction.x + direction.z * direction.z);

    // The distances at which the ray is over the map.
    let (mut near, mut far) = (0.0f64, MAX_DISTANCE);
    for axis in 0..2 {
        if slope[axis] != 0.0 {
            let a = -start[axis] / slope[axis];
            let b = (cells as f64 - start[axis]) / slope[axis];
            near = near.max(a.min(b));
            far = far.min(a.max(b));
        } else if !(0.0..=cells as f64).contains(&start[axis]) {
            return None;
        }
    }
    if near > far {
        return None;
    }

    let mut cell =
        [0, 1].map(|axis| ((start[axis] + slope[axis] * near).floor() as i64).clamp(0, cells - 1));
    let mut t = near;
    // 1 when the ray starts above the surface, -1 when it starts below.
    let mut side = 0.0;
    loop {
        // The distance at which the ray leaves this cell along each axis.
        let exit = [0, 1].map(|axis| {
            if slope[axis] == 0.0 {
                f64::INFINITY
            } else {
                let edge = cell[axis] + i64::from(slope[axis] > 0.0);
                (edge as f64 - start[axis]) / slope[axis]
            }
        });
        let end = exit[0].min(exit[1]).min(far).max(t);

        let [x, z] = cell.map(|v| v as u32);
        let height = |x, z| f64::from(heights[map.index(x, z)]);
        let (h00, h10) = (height(x, z), height(x + 1, z));
        let (h01, h11) = (height(x, z + 1), height(x + 1, z + 1));
        // The surface of the cell is h00 + a u + b v + c u v.
        let (a, b, c) = (h10 - h00, h01 - h00, h00 - h10 - h01 + h11);
        let u = start[0] + slope[0] * t - cell[0] as f64;
        let v = start[1] + slope[1] * t - cell[1] as f64;
        // The height of the ray above it at t + s is k2 s² + k1 s + k0.
        let k0 = origin.y + direction.y * t + rise * t * t - (h00 + a * u + b * v + c * u * v);
        let k1 = direction.y + 2.0 * rise * t
            - a * slope[0]
            - b * slope[1]
            - c * (u * slope[1] + v * slope[0]);
        let k2 = rise - c * slope[0] * slope[1];
        if side == 0.0 {
            side = if k0 < 0.0 { -1.0 } else { 1.0 };
        }
        if let Some(s) = first_crossing(k2 * side, k1 * side, k0 * side, end - t) {
            let mut point = origin + direction * (t + s);
            point.y += rise * (t + s) * (t + s);
            return Some(point.as_vec3());
        }

        if end >= far {
            return None;
        }
        let axis = usize::from(exit[1] < exit[0]);
        cell[axis] += if slope[axis] > 0.0 { 1 } else { -1 };
        if !(0..cells).contains(&cell[axis]) {
            return None;
        }
        t = end;
    }
}

/// The smallest `s` within `0..=length` where `k2 s² + k1 s + k0` is not above
/// zero.
fn first_crossing(k2: f64, k1: f64, k0: f64, length: f64) -> Option<f64> {
    if k0 <= 0.0 {
        return Some(0.0);
    }
    let root = if k2 == 0.0 {
        if k1 >= 0.0 {
            return None;
        }
        -k0 / k1
    } else {
        let discriminant = k1 * k1 - 4.0 * k2 * k0;
        if discriminant < 0.0 {
            return None;
        }
        // Avoids subtracting two nearly equal numbers.
        let q = -0.5 * (k1 + discriminant.sqrt().copysign(k1));
        [q / k2, k0 / q]
            .into_iter()
            .filter(|&root| root >= 0.0)
            .fold(f64::INFINITY, f64::min)
    };
    (root <= length).then_some(root)
}
