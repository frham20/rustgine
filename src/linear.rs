//! Small linear systems, for the trims of what flies.

/// Solves `matrix * x = right` by elimination, or gives nothing if it cannot.
pub fn solve<const N: usize>(mut matrix: [[f32; N]; N], mut right: [f32; N]) -> Option<[f32; N]> {
    for column in 0..N {
        let pivot = (column..N)
            .max_by(|&a, &b| matrix[a][column].abs().total_cmp(&matrix[b][column].abs()))?;
        matrix.swap(column, pivot);
        right.swap(column, pivot);
        if matrix[column][column].abs() < 1.0e-6 {
            return None;
        }
        for row in column + 1..N {
            let factor = matrix[row][column] / matrix[column][column];
            let above = matrix[column];
            for (value, above) in matrix[row].iter_mut().zip(above).skip(column) {
                *value -= factor * above;
            }
            right[row] -= factor * right[column];
        }
    }
    let mut x = [0.0; N];
    for row in (0..N).rev() {
        let known: f32 = (row + 1..N).map(|i| matrix[row][i] * x[i]).sum();
        x[row] = (right[row] - known) / matrix[row][row];
    }
    Some(x)
}
