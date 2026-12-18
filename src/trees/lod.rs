//! How far from the camera each level of detail of a tree is drawn. They belong to
//! the tree, saved with it, but they do not change its shape: the tree is not
//! grown again when they do.

use super::params::Field;

/// The levels that a distance ends: the full mesh (LOD 0), the reduced one, the
/// low one and the crossed cards. The triangle that follows goes on to the end.
pub const LEVEL_NAMES: [&str; 4] = ["LOD 0", "LOD 1", "LOD 2", "Billboard"];
/// The keys of the files, in the order of the levels.
const KEYS: [&str; 4] = ["lod0_end_m", "lod1_end_m", "lod2_end_m", "billboard_end_m"];
/// What each distance can be, in metres.
const LIMITS: [[f32; 2]; 4] = [[5.0, 1000.0], [6.0, 2000.0], [7.0, 5000.0], [8.0, 20_000.0]];
/// The least that a level spans.
pub const MIN_SPAN_M: f32 = 1.0;

/// The distance at which each level of a tree gives way to the next, in metres:
/// each is greater than the one before.
#[derive(Clone, Copy, PartialEq, Debug)]
pub struct LodDistances {
    pub ends_m: [f32; 4],
}

impl LodDistances {
    /// The distances that every tree had before they could be set.
    pub const DEFAULT: Self = Self {
        ends_m: [45.0, 110.0, 240.0, 2500.0],
    };

    /// Every distance, by the name that a file gives it, with its range. The order
    /// between them is `clamped`'s.
    pub fn visit(&mut self, v: &mut dyn FnMut(&'static str, Field)) {
        for ((end, key), [min, max]) in self.ends_m.iter_mut().zip(KEYS).zip(LIMITS) {
            v(key, Field::Number(end, min, max));
        }
    }

    /// What distance `level` can be given while the others stay: above the one
    /// before it and under the one after it.
    pub fn bounds(&self, level: usize) -> [f32; 2] {
        let [mut min, mut max] = LIMITS[level];
        if let Some(before) = level.checked_sub(1).map(|i| self.ends_m[i]) {
            min = min.max(before + MIN_SPAN_M);
        }
        if let Some(after) = self.ends_m.get(level + 1) {
            max = max.min(after - MIN_SPAN_M);
        }
        [min, max.max(min)]
    }

    /// Sets the distance of `level`, kept between its neighbours.
    pub fn set(&mut self, level: usize, end: f32) {
        let [min, max] = self.bounds(level);
        self.ends_m[level] = end.clamp(min, max);
    }

    /// Brings every distance into its range and puts them in order, each at least
    /// `MIN_SPAN_M` over the one before. A value that is not a number is the
    /// default's.
    pub fn clamped(mut self) -> Self {
        for (level, end) in self.ends_m.iter_mut().enumerate() {
            if !end.is_finite() {
                *end = Self::DEFAULT.ends_m[level];
            }
        }
        for level in 0..self.ends_m.len() {
            let [min, max] = LIMITS[level];
            let floor = level
                .checked_sub(1)
                .map_or(min, |i| min.max(self.ends_m[i] + MIN_SPAN_M));
            self.ends_m[level] = self.ends_m[level].clamp(floor, max.max(floor));
        }
        self
    }
}

impl Default for LodDistances {
    fn default() -> Self {
        Self::DEFAULT
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Distances out of order, or out of range, come back in order and in range.
    #[test]
    fn distances_are_kept_in_order() {
        let tidy = LodDistances {
            ends_m: [900.0, 100.0, f32::NAN, 5.0],
        }
        .clamped();
        assert!(tidy.ends_m.windows(2).all(|w| w[1] >= w[0] + MIN_SPAN_M));
        assert_eq!(tidy.ends_m[0], 900.0);
        assert_eq!(LodDistances::DEFAULT.clamped(), LodDistances::DEFAULT);
        let mut set = LodDistances::DEFAULT;
        set.set(1, 10_000.0);
        assert_eq!(set.ends_m[1], set.ends_m[2] - MIN_SPAN_M);
    }
}
