//! Between the grids of the levels, each twice as fine as the one before.

use super::Field;
use rayon::prelude::*;

/// Halves the resolution of a grid of `n` samples per side.
pub(super) fn restrict(fine: &[f32], n: usize) -> Vec<f32> {
    let m = n / 2 + 1;
    (0..m * m)
        .into_par_iter()
        .map(|i| {
            let (x, z) = (2 * (i % m) as isize, 2 * (i / m) as isize);
            let at = |x: isize, z: isize| {
                let clamp = |v: isize| v.clamp(0, n as isize - 1) as usize;
                fine[clamp(z) * n + clamp(x)]
            };
            let row = |z: isize| 0.25 * at(x - 1, z) + 0.5 * at(x, z) + 0.25 * at(x + 1, z);
            0.25 * row(z - 1) + 0.5 * row(z) + 0.25 * row(z + 1)
        })
        .collect()
}

/// Doubles the resolution of a grid of `m` samples per side, with cubic
/// interpolation.
fn prolong(coarse: &[f32], m: usize) -> Vec<f32> {
    let n = 2 * m - 1;
    // Value halfway between `at(i)` and `at(i + 1)`.
    let between = |i: usize, at: &dyn Fn(usize) -> f32| {
        let (before, after) = (i.saturating_sub(1), (i + 2).min(m - 1));
        0.5625 * (at(i) + at(i + 1)) - 0.0625 * (at(before) + at(after))
    };
    let mut wide = vec![0.0f32; n * m];
    wide.par_chunks_mut(n)
        .zip(coarse.par_chunks(m))
        .for_each(|(wide, coarse)| {
            for (x, value) in wide.iter_mut().enumerate() {
                *value = if x % 2 == 0 {
                    coarse[x / 2]
                } else {
                    between(x / 2, &|i| coarse[i])
                };
            }
        });
    let mut fine = vec![0.0f32; n * n];
    fine.par_chunks_mut(n).enumerate().for_each(|(z, fine)| {
        for (x, value) in fine.iter_mut().enumerate() {
            *value = if z % 2 == 0 {
                wide[z / 2 * n + x]
            } else {
                between(z / 2, &|i| wide[i * n + x])
            };
        }
    });
    fine
}

/// Moves the eroded field to the next finer grid and puts back the detail that
/// the base relief has there, except where sediment buried it.
pub(super) fn refine(field: &mut Field, base: &[f32], coarser_base: &[f32]) {
    let smooth_base = prolong(coarser_base, field.n);
    let mut z = prolong(&field.z, field.n);
    let mut sediment = prolong(&field.sediment, field.n);
    z.par_iter_mut()
        .zip(&mut sediment)
        .enumerate()
        .for_each(|(i, (z, sediment))| {
            *sediment = sediment.max(0.0);
            *z += (base[i] - smooth_base[i]) / (1.0 + *sediment);
        });
    field.n = 2 * field.n - 1;
    field.cell *= 0.5;
    field.z = z;
    field.sediment = sediment;
}
