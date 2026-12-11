//! **x87 `fsin` / `fcos` rounded to `f32`**, in plain IEEE `f64` arithmetic (the same bits on every OS).
//!
//! The original takes a sine or cosine as `fld` / `fmul qword [0x5BB2C0]` / `fsin` (or `fcos`) and stores the register
//! with `fstp dword` (0x5327E0 / 0x5327F0, through 0x532800). The `fmul` is rounded to the control word's precision
//! (0x27F, 53 bits: an `f64` multiply); `fsin` / `fcos` are not subject to the precision control and leave a 64-bit
//! significand, which the `fstp` rounds to `f32`.
//!
//! The model here: the argument is reduced by a multiple of π/2 taken from the x87's documented **66-bit π**
//! (`0xC90FDAA22168C234C · 2⁻⁶⁶`, Intel SDM vol. 1 §8.3.10), exactly, in integers, for every `|a| < 2⁶³` (above it `fsin` /
//! `fcos` leave the operand in the register and set C2, which no caller reads); the reduced sine / cosine is summed as a
//! double-double (error below 2⁻¹⁰⁰ relative). The x87 result differs from the exact value of that model by at most its own
//! last-place error (1 ulp of a 64-bit significand). So a value this module derives from it is the x87's whenever the
//! model is not closer than that error to the next rounding's midpoint: [`Trig::f32_is_decided`] for an `fstp dword`,
//! [`Trig::mul_range`] for an `fmul` that rounds the register to 53 bits (with an extra allowance for a reduction by the
//! true π instead of the 66-bit one). It is not a table: every value is computed.
//!
//! The x87's own error bound (below 1 ulp of its 64-bit significand, Intel SDM vol. 1 §8.3.10 / the `FSIN` reference) is
//! the one premise taken from the manual. With it, an exhaustive scan of **every** `f32` `turns` value through
//! [`sin_cos_turns_f32`] (2³² bit patterns less the NaNs, 2026-12-08, `RE/notes/REFERENCE-2026-12-08-PHYS-TAILS.md`) found
//! every one with `|turns| < 2¹²` decided except `±0` (exact, handled first), `±2⁻¹²⁹` (bits `0x00100000`: `sin` lies
//! exactly on an `f32` tie of two subnormals, which both the x87's `fstp` and this module resolve to even) and `±58.000008`
//! (bits `0x42680002`); above `2¹²` the `|k|·2⁻⁶⁶` allowance leaves a growing share undecided (`2¹⁶…2¹⁷`: 38 of 16.8 M). The
//! integer reduction gives the same `f32` as the earlier `|k| < 8` double-double one for every `turns` in `(−1, 1)`. `f64`
//! libm rounded to `f32` differs from this module in `(−1, 1)` at two arguments only, `turns = ±1.464468e-5` (bits
//! `0x3775B26C`). An `fmul` of the register by an operand is undecided in about one case of 2⁹…2¹⁰ (its `f64` lies within
//! the x87's error of a midpoint); the stored `f32` after it moves only when that `f64` also sits on an `f32` midpoint.

/// A double-double: `hi + lo`, `|lo| ≤ ulp(hi) / 2`.
#[derive(Clone, Copy, Debug)]
struct Dd(f64, f64);

fn two_sum(a: f64, b: f64) -> Dd {
    let s = a + b;
    let bb = s - a;
    Dd(s, (a - (s - bb)) + (b - bb))
}

fn quick_two_sum(a: f64, b: f64) -> Dd {
    let s = a + b;
    Dd(s, b - (s - a))
}

/// Dekker's split (no fused multiply-add, so the bits do not depend on the target).
fn split(a: f64) -> (f64, f64) {
    let t = 134_217_729.0 * a;
    let hi = t - (t - a);
    (hi, a - hi)
}

fn two_prod(a: f64, b: f64) -> Dd {
    let p = a * b;
    let (ah, al) = split(a);
    let (bh, bl) = split(b);
    Dd(p, ((ah * bh - p) + ah * bl + al * bh) + al * bl)
}

impl Dd {
    fn add(self, y: Dd) -> Dd {
        let s = two_sum(self.0, y.0);
        let t = two_sum(self.1, y.1);
        let s = quick_two_sum(s.0, s.1 + t.0);
        quick_two_sum(s.0, s.1 + t.1)
    }

    fn mul(self, y: Dd) -> Dd {
        let p = two_prod(self.0, y.0);
        quick_two_sum(p.0, p.1 + (self.0 * y.1 + self.1 * y.0))
    }

    /// `self / b` for a small integer `b`.
    fn div_int(self, b: f64) -> Dd {
        let q = self.0 / b;
        let p = two_prod(q, b);
        let r = (((self.0 - p.0) - p.1) + self.1) / b;
        quick_two_sum(q, r)
    }

    fn neg(self) -> Dd {
        Dd(-self.0, -self.1)
    }
}

/// `2ᵉ`, exactly.
fn pow2(e: i32) -> f64 {
    f64::from_bits(((1023 + e) as u64) << 52)
}

/// The x87's 66-bit π / 2: `0xC90FDAA22168C234C · 2⁻⁶⁷` (68 bits, the last two zero).
const PIO2_66: u128 = 0xC_90FD_AA22_168C_234C;

/// `|a| ≥ 2⁶³`: `fsin` / `fcos` leave the operand as it is and set C2 (Intel SDM vol. 2, `FSIN`); no caller tests C2.
const X87_TRIG_LIMIT: f64 = 9_223_372_036_854_775_808.0;

/// The reduction `a = k · π₆₆/2 + r`, `|r| ≤ π₆₆/4`, **exactly** in integers: `a = m · 2ᵉ` (`m < 2⁵³`), so
/// `a · 2⁶⁷ = m · 2ᵉ⁺⁶⁷` is divided by `PIO2_66` with the remainder carried through shifts of at most 59 bits
/// (`R < 2⁶⁸`, `R · 2⁵⁹ < 2¹²⁷`). Answers `k mod 4`, `|k|` as a float, and `r` as an exact double-double. `0 < |a| < 2⁶³`.
fn reduce(a: f64) -> (i64, f64, Dd) {
    if a.abs() < 0.785 {
        return (0, 0.0, Dd(a, 0.0));
    }
    let bits = a.abs().to_bits();
    let (exp, frac) = ((bits >> 52) as i32, bits & ((1u64 << 52) - 1));
    // `|a| ≥ 0.785` is normal
    let (m, e) = ((frac | (1u64 << 52)) as u128, exp - 1075);
    let mut shift = e + 67; // ≥ 14 for |a| ≥ 0.785
    let (mut r, mut q) = (m % PIO2_66, (m / PIO2_66) as u64 & 3);
    while shift > 0 {
        let t = shift.min(59);
        let x = r << t;
        q = (q << t.min(2)).wrapping_add((x / PIO2_66) as u64) & 3;
        r = x % PIO2_66;
        shift -= t;
    }
    // nearest `k` (a remainder of exactly half of π₆₆/2 keeps the even `k`)
    let half = PIO2_66 / 2;
    let (mag, neg_r) = if r > half || r == half && q & 1 == 1 {
        q = (q + 1) & 3;
        (PIO2_66 - r, true)
    } else {
        (r, false)
    };
    // `mag < 2⁶⁷` as `hi + lo`, both exact: the top 53 bits and the rest
    let sh = (128 - mag.leading_zeros()).saturating_sub(53);
    let hi = ((mag >> sh) << sh) as f64 * pow2(-67);
    let lo = (mag & ((1u128 << sh) - 1)) as f64 * pow2(-67);
    let mut rr = Dd(hi, lo);
    if neg_r {
        rr = rr.neg();
    }
    // `|k|` for the error bound only: the nearest double to π/2 (the same bits as the literal it replaced)
    let kabs = (a.abs() / std::f64::consts::FRAC_PI_2).round();
    let (k4, rr) = if a < 0.0 { ((4 - q as i64) & 3, rr.neg()) } else { (q as i64, rr) };
    (k4, kabs, rr)
}

/// `(sin r, cos r)` for a reduced `|r| ≤ π/4 + ε`, Taylor series in double-double.
fn sin_cos_reduced(r: Dd) -> (Dd, Dd) {
    let r2 = r.mul(r);
    let (mut s, mut t) = (r, r);
    let mut n = 1.0;
    while t.0.abs() > 1e-40 {
        t = t.mul(r2).neg().div_int((n + 1.0) * (n + 2.0));
        s = s.add(t);
        n += 2.0;
    }
    let (mut c, mut t) = (Dd(1.0, 0.0), Dd(1.0, 0.0));
    let mut n = 0.0;
    while t.0.abs() > 1e-40 {
        t = t.mul(r2).neg().div_int((n + 1.0) * (n + 2.0));
        c = c.add(t);
        n += 2.0;
    }
    (s, c)
}

/// `|k|` and the model's `(sin a, cos a)` as double-doubles, for a finite `0 < |a| < 2⁶³`.
fn sin_cos_dd(a: f64) -> (f64, Dd, Dd) {
    let (k4, kabs, r) = reduce(a);
    let (s, c) = sin_cos_reduced(r);
    let out = match k4 {
        0 => (s, c),
        1 => (c, s.neg()),
        2 => (s.neg(), c.neg()),
        _ => (c.neg(), s),
    };
    (kabs, out.0, out.1)
}

/// The `f32` nearest to `hi + lo` (ties to even), as an `fstp dword` of the exact value.
fn dd_to_f32(x: Dd) -> f32 {
    let f = x.0 as f32;
    if !f.is_finite() || f == 0.0 && x.1 == 0.0 {
        return f;
    }
    let up = f64::from(f.next_up());
    let down = f64::from(f.next_down());
    let fw = f64::from(f);
    // the midpoints are exact in `f64`; `x − m` is formed as `(hi − m) + lo` (`hi − m` exact by Sterbenz)
    let above = (x.0 - (fw + up) * 0.5) + x.1;
    let below = (x.0 - (fw + down) * 0.5) + x.1;
    let even = |g: f32| g.to_bits() & 1 == 0;
    if above > 0.0 || above == 0.0 && !even(f) {
        f.next_up()
    } else if below < 0.0 || below == 0.0 && !even(f) {
        f.next_down()
    } else {
        f
    }
}

/// How far `x` is from the nearest `f32` rounding midpoint, as a positive number (absolute).
fn midpoint_distance(x: Dd) -> f64 {
    let f = dd_to_f32(x);
    let fw = f64::from(f);
    let up = (fw + f64::from(f.next_up())) * 0.5;
    let down = (fw + f64::from(f.next_down())) * 0.5;
    (((x.0 - up) + x.1).abs()).min(((x.0 - down) + x.1).abs())
}

/// An `fsin` / `fcos` result in the x87 register (64-bit significand, not subject to the precision control): the model's
/// value and a bound on how far the x87's own result can lie from it — 2 ulps of the 64-bit significand (the x87's
/// error is below 1), plus `|k| · 2⁻⁶⁶` (a reduction by the true π instead of the 66-bit one), plus the model's own
/// `2⁻¹⁰⁰` relative. Exact (`err = 0`) for `±0`, the out-of-range operand and the specials.
#[derive(Clone, Copy, Debug)]
pub struct Trig {
    v: Dd,
    err: f64,
}

fn trig(a: f64, cos: bool) -> Trig {
    // `fsin ±0` is `±0` and `fcos ±0` is `+1`, exactly (the reduction would turn `−0` into `+0`)
    if a == 0.0 {
        return Trig { v: Dd(if cos { 1.0 } else { a }, 0.0), err: 0.0 };
    }
    // ±∞: the invalid operation, masked: the real indefinite (a negative quiet NaN); a NaN stays a NaN
    if a.is_infinite() {
        return Trig { v: Dd(f64::from_bits(0xFFF8_0000_0000_0000), 0.0), err: 0.0 };
    }
    if a.is_nan() {
        return Trig { v: Dd(a, 0.0), err: 0.0 };
    }
    // out of range: the operand stays in the register (C2 set, unread)
    if a.abs() >= X87_TRIG_LIMIT {
        return Trig { v: Dd(a, 0.0), err: 0.0 };
    }
    let (kabs, s, c) = sin_cos_dd(a);
    let v = if cos { c } else { s };
    let err = if v.0 == 0.0 { 0.0 } else { 2.0 * pow2(v.0.abs().log2().floor() as i32 - 63) + kabs * pow2(-66) + v.0.abs() * pow2(-100) };
    Trig { v, err }
}

/// `fsin` of the register value `a` (an `f64`: the control word 0x27F rounds the `fmul` that forms it to 53 bits).
pub fn fsin(a: f64) -> Trig {
    trig(a, false)
}

/// `fcos` of the register value `a`.
pub fn fcos(a: f64) -> Trig {
    trig(a, true)
}

impl Trig {
    /// `fstp dword`: the register rounded to `f32` (ties to even).
    pub fn to_f32(self) -> f32 {
        dd_to_f32(self.v)
    }

    /// Whether [`Self::to_f32`] is the x87's: the model is farther from an `f32` rounding midpoint than [`Trig`]'s bound.
    pub fn f32_is_decided(self) -> bool {
        self.err == 0.0 || midpoint_distance(self.v) > self.err
    }

    /// `fmul` by an operand `y` exact in `f64` (an `f32` / `f64` in memory, or a register already rounded to 53 bits) at the
    /// control word 0x27F: the exact product rounded once to 53 bits. An `f64` result that would be subnormal or overflow
    /// is not the x87's (its register keeps the 15-bit exponent); the simulation's values are far from both.
    pub fn fmul(self, y: f64) -> f64 {
        self.v.mul(Dd(y, 0.0)).0
    }

    /// The two `f64` the x87's [`Self::fmul`] can give at the ends of [`Trig`]'s bound (times `|y|`, plus the double-double
    /// product's own `2⁻¹⁰⁰` relative): `(low end, high end)`. Equal when the x87's product is decided; a caller that
    /// rounds further runs its chain from both to see whether its own stored result is.
    pub fn mul_range(self, y: f64) -> (f64, f64) {
        let p = self.v.mul(Dd(y, 0.0));
        if self.err == 0.0 {
            return (p.0, p.0);
        }
        let e = self.err * y.abs() + p.0.abs() * pow2(-100);
        (two_sum(p.0, p.1 - e).0, two_sum(p.0, p.1 + e).0)
    }

    /// Whether [`Self::fmul`] is the x87's (both ends of [`Self::mul_range`] round alike).
    pub fn mul_is_decided(self, y: f64) -> bool {
        let (a, b) = self.mul_range(y);
        a == b
    }
}

/// `fsin` / `fcos` of the register value `a`, each stored with `fstp dword`.
pub fn sin_cos_f32(a: f64) -> (f32, f32) {
    (fsin(a).to_f32(), fcos(a).to_f32())
}

/// Whether [`sin_cos_f32`] is the x87's for `a` (both [`Trig::f32_is_decided`]).
pub fn sin_cos_f32_is_decided(a: f64) -> bool {
    fsin(a).f32_is_decided() && fcos(a).f32_is_decided()
}

/// `0x532800`: `(sin, cos)` of `turns · [0x5BB2C0]` (0x5327E0 / 0x5327F0: `fld dword`, `fmul qword` at the 53-bit control
/// word, `fsin` / `fcos`), each stored to `f32` (0x532818, 0x532826).
pub fn sin_cos_turns_f32(turns: f32) -> (f32, f32) {
    sin_cos_f32(turns_arg(turns))
}

/// The register value 0x5327E0 / 0x5327F0 hand to `fsin` / `fcos`: `fld dword` (exact) times the double `[0x5BB2C0]`,
/// rounded to 53 bits.
pub fn turns_arg(turns: f32) -> f64 {
    f64::from(turns) * super::TWO_PI_IMAGE
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The model against `f64` libm far from the hard cases: the same `f32` for the bulk of the arguments.
    #[test]
    fn the_model_agrees_with_libm_where_both_are_decided() {
        let mut bad = 0;
        for i in -4000..=4000 {
            let a = f64::from(i) * 0.0031;
            let (s, c) = sin_cos_f32(a);
            if s != libm::sin(a) as f32 || c != libm::cos(a) as f32 {
                bad += 1;
            }
        }
        assert_eq!(bad, 0);
    }

    /// 0x539BD0(90, 1, 0, 0) (the sign's turn, 0x476C9B…0x476CB0): `90 · (1/360)` is `0.25` as an `f32`, the argument
    /// `0.25 · [0x5BB2C0]` is below π/2, so `fcos` is not 0 but `0x345110B4` (≈1.947e-7) and `fsin` 1.0 — the values
    /// the original's sign point clouds carry (`REFERENCE-2026-12-08-VYBLIP-PROPS.md`).
    #[test]
    fn the_quarter_turn_is_the_originals() {
        let (s, c) = sin_cos_turns_f32(0.25);
        assert_eq!((s.to_bits(), c.to_bits()), (0x3F80_0000, 0x3451_10B4));
        assert!(sin_cos_f32_is_decided(0.25 * crate::portable::TWO_PI_IMAGE));
    }

    #[test]
    fn the_signs_of_zero_are_the_x87s() {
        assert_eq!(sin_cos_turns_f32(0.0).0.to_bits(), 0);
        assert_eq!(sin_cos_turns_f32(-0.0).0.to_bits(), 0x8000_0000);
        assert_eq!(sin_cos_turns_f32(-0.0).1, 1.0);
        assert!(sin_cos_f32_is_decided(0.0) && sin_cos_f32_is_decided(-0.0));
    }

    /// The exhaustive scan's one undecided `|turns| < 2¹²` beside the ties (`REFERENCE-2026-12-08-PHYS-TAILS.md`), the
    /// reduction far from zero against libm, and the out-of-range operand.
    #[test]
    fn the_reduction_holds_far_from_zero() {
        assert!(!sin_cos_f32_is_decided(turns_arg(f32::from_bits(0x4268_0002))));
        assert!(sin_cos_f32_is_decided(turns_arg(58.0)));
        let mut bad = 0;
        for i in 1..=2000 {
            // an irrational-looking step to spread the arguments, not the golden ratio's value
            #[allow(clippy::approx_constant)]
            let t = i as f32 * 1.618_034 + 0.37;
            let a = turns_arg(t);
            assert!(sin_cos_f32_is_decided(a), "{t}");
            if sin_cos_turns_f32(t) != (libm::sin(a) as f32, libm::cos(a) as f32) {
                bad += 1;
            }
        }
        assert_eq!(bad, 0);
        let big = 1.0e19;
        assert_eq!((fsin(big).to_f32(), fcos(-big).to_f32()), (big as f32, -big as f32));
        assert!(fsin(f64::INFINITY).to_f32().is_nan());
    }

    /// `fmul` of the register: an exact register value multiplies as an `f64` product; a model value answers both ends.
    #[test]
    fn a_register_product_rounds_once() {
        assert_eq!(fcos(0.0).fmul(0.1), 0.1);
        let s = fsin(1.0);
        let (lo, hi) = s.mul_range(3.0);
        assert!(lo <= s.fmul(3.0) && s.fmul(3.0) <= hi && hi - lo <= 2.0 * f64::EPSILON * 3.0);
        assert!((s.fmul(3.0) - libm::sin(1.0) * 3.0).abs() <= 4.0 * f64::EPSILON);
    }

    #[test]
    fn rounding_a_double_double_to_f32_is_nearest_even() {
        let one = 1.0f64;
        let half_ulp = f64::from(1.0f32.next_up()) - one;
        assert_eq!(dd_to_f32(Dd(one + half_ulp / 2.0, 0.0)), 1.0);
        assert_eq!(dd_to_f32(Dd(one + half_ulp / 2.0, 1e-30)), 1.0f32.next_up());
        assert_eq!(dd_to_f32(Dd(one + half_ulp / 2.0, -1e-30)), 1.0);
        assert_eq!(dd_to_f32(Dd(-one - half_ulp / 2.0, -1e-30)), -1.0f32.next_up());
    }
}
