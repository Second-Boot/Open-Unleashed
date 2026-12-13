//! 0x5A0480, the incremental convex hull of points' `(x, z)` — shared by the fitted tree's footprints
//! (`nfs_game::fitted_tree::convex_hull`) and the smackables' point clouds (0x476B30 / 0x476ED0,
//! [`crate::smackable`]), which keep each hull point whole (0x5A0480 copies the 16-byte points it keeps,
//! 0x5A04CA…0x5A04E0 / 0x5A0525…0x5A0538).

/// The epsilon 0x5A0480 tests squared distances against (`[0x5C18E4]`, `1e-8f`).
const HULL_EPS: f64 = 9.999_999_939_225_29e-9;

/// A difference of two coordinates as 0x5A0480 forms it: `fsub` in the register, stored as a float.
fn sub_f32(a: f32, b: f32) -> f32 {
    (a as f64 - b as f64) as f32
}

/// The duplicate test of 0x5A04F0…0x5A0544 and 0x5A06D4…0x5A0769: `a − b` per axis stored, `dz² + dx²` at 53 bits
/// against `[0x5C18E4]`.
fn apart(a: (f32, f32), b: (f32, f32)) -> bool {
    let dx = sub_f32(a.0, b.0);
    let dz = sub_f32(a.1, b.1);
    dz as f64 * dz as f64 + dx as f64 * dx as f64 > HULL_EPS
}

/// 0x5A0480 (`count`, `points`, `out`): the convex hull of the points' `(x, z)`, built by adding
/// each point in turn (the input order matters), answered as indices into `pts` in the list's order.
///
/// The first point starts the list; the first later point farther than `√1e-8` from it is the
/// second (`0x5A04F0…0x5A0544`). Every later point is tested against each edge `j → j+1` of the
/// list (wrapping): `flag[j] = bx·az − bz·ax ≥ 0` with `a = next − cur`, `b = point − cur`
/// (`0x5A0563…0x5A0602`); with no false flag the point is inside and dropped; else the (circular)
/// run of false flags starts at `s` (`0x5A0617…0x5A064E`) and the list becomes `point`, then the
/// vertices from `s + m` round to `s` (`m` the number of false flags; `0x5A064F…0x5A06D2`), with
/// each vertex less than `√1e-8` from the one before it dropped (`0x5A06D4…0x5A0769`). All the
/// subtractions are stored as floats, the products and their sum kept at 53 bits.
pub fn convex_hull_indices(pts: &[(f32, f32)]) -> Vec<usize> {
    if pts.is_empty() {
        return Vec::new();
    }
    let mut out = vec![0usize];
    let mut i = 1;
    // 0x5A04F0: while the list holds one point
    while i < pts.len() && out.len() == 1 {
        if apart(pts[i], pts[out[0]]) {
            out.push(i);
        }
        i += 1;
    }
    let mut flag = Vec::new();
    for pi in i..pts.len() {
        let p = pts[pi];
        let h = out.len();
        flag.clear();
        let mut m = 0usize;
        for j in 0..h {
            let (cur, nxt) = (pts[out[j]], pts[out[(j + 1) % h]]);
            let (ax, az) = (sub_f32(nxt.0, cur.0), sub_f32(nxt.1, cur.1));
            let (bx, bz) = (sub_f32(p.0, cur.0), sub_f32(p.1, cur.1));
            let cross = bx as f64 * az as f64 - bz as f64 * ax as f64;
            // `fcomp` then `test ah, 1`: C0 is set for less-than and for an unordered compare
            let f = !(cross < 0.0 || cross.is_nan());
            flag.push(f);
            if !f {
                m += 1;
            }
        }
        if m == 0 {
            continue;
        }
        // the start of the circular run of false flags
        let s = if flag[0] {
            (1..h).find(|&k| !flag[k]).unwrap_or(1)
        } else if flag[h - 1] {
            0
        } else {
            let mut e = h - 1;
            loop {
                let b = flag[e - 1];
                e -= 1;
                if b {
                    break;
                }
            }
            e + 1
        };
        let c = h - m + 1;
        let mut tmp = Vec::with_capacity(c + 1);
        tmp.push(pi);
        for t in 0..c {
            tmp.push(out[(s + m + t) % h]);
        }
        // 0x5A06D4…0x5A0769: drop a vertex within √eps of the one before it
        let mut n_new = tmp.len();
        let mut kept = vec![tmp[0]];
        let mut k = 1;
        while kept.len() < n_new && k < tmp.len() {
            if apart(pts[tmp[k - 1]], pts[tmp[k]]) {
                kept.push(tmp[k]);
            } else {
                n_new -= 1;
            }
            k += 1;
        }
        out = kept;
    }
    out
}

/// [`convex_hull_indices`] over items whose `(x, z)` is `xz(item)`, answering the hull's items themselves (each kept
/// whole, as 0x5A0480 copies the points it keeps).
pub fn convex_hull_of<T: Copy>(items: &[T], xz: impl Fn(&T) -> (f32, f32)) -> Vec<T> {
    let pts: Vec<(f32, f32)> = items.iter().map(xz).collect();
    convex_hull_indices(&pts).into_iter().map(|i| items[i]).collect()
}
