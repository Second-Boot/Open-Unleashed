//! The engine's 4×4 matrix routines as the x87 evaluates them (control word 0x27F: every `fadd` / `fmul` / `fsqrt` /
//! `fdiv` in the register is an `f64` operation, one rounding to `f32` at each `fstp dword`). The products and sums are
//! taken in the original's order, so the last bits and the signs of the zeros come out as the original's.
//!
//! A matrix is the engine's 16 floats, row-major, for row vectors (`p' = p · M`, the translation in row 3).

use crate::x87::{normalize_x87, wide};

/// 16 floats, row-major (`m[4·i + j]` = row `i`, column `j`).
pub type Mat4x87 = [f32; 16];

/// `0x559230`: `a · b`. Each entry is a sum of four products kept in the register, in the order the routine takes them
/// (0x55924F…0x559455), rounded once at its `fstp`. The order per entry, as the `k` of `a[i][k] · b[k][j]`:
const PRODUCT_ORDER: [[usize; 4]; 16] = [
    [3, 1, 2, 0],
    [3, 1, 2, 0],
    [3, 1, 2, 0],
    [3, 2, 1, 0],
    [2, 1, 3, 0],
    [2, 1, 3, 0],
    [1, 3, 2, 0],
    [2, 3, 0, 1],
    [2, 1, 3, 0],
    [2, 1, 3, 0],
    [1, 3, 2, 0],
    [2, 3, 0, 1],
    [2, 1, 3, 0],
    [2, 1, 3, 0],
    [1, 3, 2, 0],
    [2, 3, 0, 1],
];

/// `0x559230`: the product `a · b` (an output that is one of the inputs goes through a temporary, 0x559243…0x55924B /
/// 0x55945F, so aliasing does not change the result).
pub fn mul_559230(a: &Mat4x87, b: &Mat4x87) -> Mat4x87 {
    let mut out = [0.0; 16];
    for (e, o) in out.iter_mut().enumerate() {
        let (i, j) = (e / 4, e % 4);
        let p = |k: usize| wide(a[4 * i + k]) * wide(b[4 * k + j]);
        let [k0, k1, k2, k3] = PRODUCT_ORDER[e];
        *o = (((p(k0) + p(k1)) + p(k2)) + p(k3)) as f32;
    }
    out
}

/// `0x539DB0`: the rigid inverse in place — the 3×3 transposed and the translation row `−t · Rᵀ`, each component
/// `(−(t0·r0) − t1·r1) − t2·r2` in the register (0x539DDE…0x539E43). Column 3 is left as it is.
pub fn rigid_inverse_539db0(m: &Mat4x87) -> Mat4x87 {
    let mut o = *m;
    (o[1], o[4]) = (m[4], m[1]);
    (o[2], o[8]) = (m[8], m[2]);
    (o[6], o[9]) = (m[9], m[6]);
    let (t0, t1, t2) = (wide(m[12]), wide(m[13]), wide(m[14]));
    for j in 0..3 {
        o[12 + j] = ((-(t0 * wide(o[j])) - t1 * wide(o[4 + j])) - t2 * wide(o[8 + j])) as f32;
    }
    o
}

/// `0x539B30`: `diag(a, b, c, d)`, the other twelve `+0`.
pub fn diag_539b30(a: f32, b: f32, c: f32, d: f32) -> Mat4x87 {
    let mut m = [0.0; 16];
    (m[0], m[5], m[10], m[15]) = (a, b, c, d);
    m
}

/// `0x539CD0`: a 3×3 (row-major) and a translation into a 4×4, column 3 `(+0, +0, +0, 1)`.
pub fn from_rows_539cd0(r: &[f32; 9], t: [f32; 3]) -> Mat4x87 {
    [r[0], r[1], r[2], 0.0, r[3], r[4], r[5], 0.0, r[6], r[7], r[8], 0.0, t[0], t[1], t[2], 1.0]
}

/// `0x476A80`: a matrix split into its axis lengths and the matrix without them. The lengths are `sqrt` of the diagonal
/// of `M · M⁻¹` (`0x539DB0`, `0x559230`; `0x5327D0` = `fsqrt` of the stored `f32`), stored as `f32` (0x476AC3 / 0x476ACE /
/// 0x476AD7); the scale `diag(1/l0, 1/l1, 1/l2, 1)` (0x539B30) takes `1/l2` from the unrounded root still in the register
/// and the other two from the stored lengths (0x476ADA…0x476B0A), each stored as `f32`; the result is `M · scale`.
pub fn split_scale_476a80(m: &Mat4x87) -> (Mat4x87, [f32; 3]) {
    let p = mul_559230(m, &rigid_inverse_539db0(m));
    let root2 = wide(p[10]).sqrt();
    let lengths = [wide(p[0]).sqrt() as f32, wide(p[5]).sqrt() as f32, root2 as f32];
    let scale = diag_539b30((1.0 / wide(lengths[0])) as f32, (1.0 / wide(lengths[1])) as f32, (1.0 / root2) as f32, 1.0);
    (mul_559230(m, &scale), lengths)
}

/// `[0x5B3E84]`, the `f32` 1/360 (0x3B360B61) 0x539BD3 turns degrees into turns by.
const TURNS_PER_DEGREE: f32 = f32::from_bits(0x3B36_0B61);

/// `0x539BD0`: the rotation of `degrees` about `axis`. The angle in turns is `degrees · [0x5B3E84]` (1/360) less its
/// `_ftol` (0x5A0F98, toward zero), stored as `f32` (0x539BD3…0x539C13); `0x5326C0` builds the 3×3 from it: the identity
/// `[0x5BB2D0]` for 0 turns, else `0x532800`'s `fsin` / `fcos` ([`nfs_math::portable::x87::sin_cos_turns_f32`]), the
/// axis normalised by 0x5328D0 and the nine entries as register chains (0x53270F…0x5327C7). Row 3 and column 3 are the
/// identity's (0x539C59…0x539C73).
pub fn rotation_539bd0(degrees: f32, axis: glam::Vec3) -> Mat4x87 {
    let p = wide(degrees) * wide(TURNS_PER_DEGREE);
    let turns = (p - f64::from(p.trunc() as i32)) as f32;
    let r: [f32; 9] = if turns == 0.0 {
        [1.0, 0.0, 0.0, 0.0, 1.0, 0.0, 0.0, 0.0, 1.0]
    } else {
        let (s, c) = nfs_math::portable::x87::sin_cos_turns_f32(turns);
        let n = normalize_x87(axis);
        let (nx, ny, nz, s, c) = (wide(n.x), wide(n.y), wide(n.z), wide(s), wide(c));
        let t = 1.0 - c;
        let a = wide((nx * t) as f32);
        let b = wide((ny * t) as f32);
        let cc = t * nz;
        let (d, e, f) = (nx * s, ny * s, nz * s);
        [
            (nx * a + c) as f32,
            (ny * a + f) as f32,
            (nz * a - e) as f32,
            (b * nx - f) as f32,
            (ny * b + c) as f32,
            (nz * b + d) as f32,
            (cc * nx + e) as f32,
            (cc * ny - d) as f32,
            (nz * cc + c) as f32,
        ]
    };
    from_rows_539cd0(&r, [0.0; 3])
}

/// `0x539F50` with the source and the destination the same array (0x539F90…0x53A03D): `p · M`, each component a register
/// chain in this order.
pub fn transform_in_place_539f50(m: &Mat4x87, p: [f32; 4]) -> [f32; 4] {
    let (x, y, z, w) = (wide(p[0]), wide(p[1]), wide(p[2]), wide(p[3]));
    let e = |i: usize| wide(m[i]);
    [
        (((w * e(12) + x * e(0)) + y * e(4)) + z * e(8)) as f32,
        (((w * e(13) + z * e(9)) + x * e(1)) + y * e(5)) as f32,
        (((y * e(6) + w * e(14)) + z * e(10)) + x * e(2)) as f32,
        (((z * e(11) + x * e(3)) + w * e(15)) + y * e(7)) as f32,
    ]
}

/// `0x539F50` into another array (0x53A04D…0x53A0D6): `p · M` with the products taken in this order.
pub fn transform_copy_539f50(m: &Mat4x87, p: [f32; 4]) -> [f32; 4] {
    let (x, y, z, w) = (wide(p[0]), wide(p[1]), wide(p[2]), wide(p[3]));
    let e = |i: usize| wide(m[i]);
    [
        (((x * e(0) + y * e(4)) + z * e(8)) + w * e(12)) as f32,
        (((z * e(9) + x * e(1)) + y * e(5)) + w * e(13)) as f32,
        (((w * e(14) + x * e(2)) + z * e(10)) + y * e(6)) as f32,
        (((e(15) * w + y * e(7)) + z * e(11)) + x * e(3)) as f32,
    ]
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The sign's quarter turn 0x539BD0(90, 1, 0, 0): `fcos` of `0.25 · [0x5BB2C0]` is 1.947e-7, not 0, so the turn
    /// keeps it on the diagonal; its rigid inverse carries the translation `(−0, −0, +0)` (`−0 − 0·(−1)` is `+0`).
    #[test]
    fn the_quarter_turn_about_x() {
        let m = rotation_539bd0(90.0, glam::Vec3::X);
        let c = f32::from_bits(0x3451_10B4);
        assert_eq!(m, [1.0, 0.0, 0.0, 0.0, 0.0, c, 1.0, 0.0, 0.0, -1.0, c, 0.0, 0.0, 0.0, 0.0, 1.0]);
        let inv = rigid_inverse_539db0(&m);
        assert_eq!(inv[12..15].iter().map(|v| v.to_bits()).collect::<Vec<_>>(), vec![0x8000_0000, 0x8000_0000, 0]);
        assert_eq!(inv[4..12], [0.0, c, -1.0, 0.0, 0.0, 1.0, c, 0.0]);
    }

    /// A pure rotation scaled by `(2, 3, 4)` per row splits into lengths `(2, 3, 4)` and the scale undone.
    #[test]
    fn a_scaled_matrix_splits_into_its_lengths() {
        let m = diag_539b30(2.0, 3.0, 4.0, 1.0);
        let (u, l) = split_scale_476a80(&m);
        assert_eq!(l, [2.0, 3.0, 4.0]);
        assert_eq!(u, diag_539b30(1.0, 1.0, 1.0, 1.0));
    }

    /// The product is the ordinary one where no rounding happens.
    #[test]
    fn the_product_of_small_integers_is_exact() {
        let a: Mat4x87 = core::array::from_fn(|i| i as f32);
        let b: Mat4x87 = core::array::from_fn(|i| (16 - i) as f32);
        let g = glam::Mat4::from_cols_array(&b) * glam::Mat4::from_cols_array(&a);
        assert_eq!(mul_559230(&a, &b), g.to_cols_array());
    }
}
