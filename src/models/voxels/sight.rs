//! Which faces of the voxels can be seen from outside the model. A face that has no voxel
//! in front of it can still be out of sight, deep between the others: rays are followed
//! from it, and it is seen if one of them leaves the grid.

use glam::Vec3;

/// The rays that are followed from a face before it is held to be out of sight.
const RAYS: usize = 4096;

/// The boxes of a grid, of which some are voxels.
pub(super) struct Sight<'a> {
    dims: [usize; 3],
    /// Whether each box is a voxel, `x` first.
    solid: &'a [bool],
    /// For each side of a box, the rays that leave it, those that leave it the most
    /// squarely first: the point of the face, as shares of its two sides, and the
    /// direction, in boxes of the grid.
    rays: [Vec<([f32; 2], Vec3)>; 6],
}

impl<'a> Sight<'a> {
    /// Of the grid of `dims` boxes of the size `cell`.
    pub fn new(solid: &'a [bool], dims: [usize; 3], cell: Vec3) -> Self {
        let turn = std::f32::consts::PI * (3.0 - 5f32.sqrt());
        let rays = std::array::from_fn(|side| {
            let (axis, sign) = (side / 2, if side % 2 == 1 { 1.0 } else { -1.0 });
            // The directions are spread evenly over the half sphere in front of the face,
            // and each has a point of its own, spread evenly over the face.
            (0..RAYS)
                .map(|i| {
                    let out = 1.0 - (i as f32 + 0.5) / RAYS as f32;
                    let level = (1.0 - out * out).sqrt();
                    let (sin, cos) = (turn * i as f32).sin_cos();
                    let mut way = Vec3::ZERO;
                    way[axis] = out * sign;
                    way[(axis + 1) % 3] = level * cos;
                    way[(axis + 2) % 3] = level * sin;
                    let point = [0.754_877_7, 0.569_840_3]
                        .map(|step| 0.01 + 0.98 * (0.5 + step * i as f32).fract());
                    (point, way / cell)
                })
                .collect()
        });
        Self { dims, solid, rays }
    }

    /// Whether the face of the box at `place` that looks along `axis`, `forward` or back,
    /// is seen from outside the grid. The box that it looks into holds no voxel.
    pub fn sees(&self, place: [usize; 3], axis: usize, forward: bool) -> bool {
        let mut front = place.map(|p| p as isize);
        front[axis] += if forward { 1 } else { -1 };
        if (0..3).any(|i| front[i] < 0 || front[i] >= self.dims[i] as isize) {
            return true;
        }
        let [u, v] = [(axis + 1) % 3, (axis + 2) % 3];
        let rays = &self.rays[axis * 2 + usize::from(forward)];
        rays.iter().any(|&([across, down], way)| {
            let mut start = Vec3::ZERO;
            start[axis] = (place[axis] + usize::from(forward)) as f32;
            start[u] = place[u] as f32 + across;
            start[v] = place[v] as f32 + down;
            self.leaves(front, start, way)
        })
    }

    /// Whether the ray from `start` along `way`, which begins in the empty box `at`,
    /// reaches the outside of the grid.
    fn leaves(&self, mut at: [isize; 3], start: Vec3, way: Vec3) -> bool {
        let strides = [1, self.dims[0], self.dims[0] * self.dims[1]].map(|s| s as isize);
        let mut index: isize = (0..3).map(|i| at[i] * strides[i]).sum();
        if self.solid[index as usize] {
            return false;
        }
        let step = way.to_array().map(|w| if w < 0.0 { -1 } else { 1 });
        // How far along the ray one box is, on each axis, and where the next one begins.
        let delta = way.abs().recip();
        let mut next: [f32; 3] = std::array::from_fn(|i| {
            if way[i] == 0.0 {
                f32::INFINITY
            } else if way[i] > 0.0 {
                ((at[i] + 1) as f32 - start[i]) * delta[i]
            } else {
                (start[i] - at[i] as f32) * delta[i]
            }
        });
        loop {
            let axis = if next[0] <= next[1] && next[0] <= next[2] {
                0
            } else if next[1] <= next[2] {
                1
            } else {
                2
            };
            at[axis] += step[axis];
            if at[axis] < 0 || at[axis] >= self.dims[axis] as isize {
                return true;
            }
            index += step[axis] * strides[axis];
            if self.solid[index as usize] {
                return false;
            }
            next[axis] += delta[axis];
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A block of voxels with a tunnel that goes in along `x`, then turns along `y`.
    #[test]
    fn a_face_deep_in_a_bent_tunnel_is_not_seen() {
        let dims = [12, 12, 12];
        let mut solid = vec![true; 12 * 12 * 12];
        let at = |x: usize, y: usize, z: usize| x + 12 * (y + 12 * z);
        for x in 0..7 {
            solid[at(x, 3, 6)] = false;
        }
        for y in 3..11 {
            solid[at(6, y, 6)] = false;
        }
        let sight = Sight::new(&solid, dims, Vec3::ONE);
        // The floor of the mouth of the tunnel, and the end of its straight part.
        assert!(sight.sees([0, 2, 6], 1, true));
        assert!(sight.sees([7, 3, 6], 0, false));
        // The ceiling of the dead end, far up the turn.
        assert!(!sight.sees([6, 11, 6], 1, false));
    }
}
