//! Car-against-car collision (0x498FF0…): the broad phase, the pair test, the separation and the impulse (a move out of the parent module, no logic changed).

use super::*;
use crate::x87::wide;

/// The broad phase in front of the pair test (0x498FF0, 0x499077…0x499101): each of `|Δy|`, `|Δx|`
/// and `|Δz|` under the sum of the two bounding radii `car+0x3B4` — `|car+0x3A8…+0x3B0|`, the half
/// extents' length: `RigidBody_init` 0x49B510 stores it at 0x49B5CD in every `Car_reset`, over
/// the load-time `√(|h|² + h_z²)` of 0x4451A0 (`car-model.md` §12).
fn near(a: &Vehicle, b: &Vehicle) -> bool {
    let r = a.half_extents.length() + b.half_extents.length();
    let d = (b.position - a.position).abs();
    d.y < r && d.x < r && d.z < r
}

/// The face centres `0x496FD0` samples, in its order (0x497006…0x497103).
const FACES: [Vec3; 6] = [Vec3::X, Vec3::Y, Vec3::Z, Vec3::NEG_X, Vec3::NEG_Y, Vec3::NEG_Z];
/// And the corners (0x497113…0x4971EB, 0x4975EE…0x4976C6).
const CORNERS: [Vec3; 8] = [
    Vec3::new(1.0, 1.0, 1.0),
    Vec3::new(1.0, 1.0, -1.0),
    Vec3::new(1.0, -1.0, 1.0),
    Vec3::new(1.0, -1.0, -1.0),
    Vec3::new(-1.0, 1.0, 1.0),
    Vec3::new(-1.0, 1.0, -1.0),
    Vec3::new(-1.0, -1.0, 1.0),
    Vec3::new(-1.0, -1.0, -1.0),
];

/// The tables `0x497B10` fills once on entry for the box test `0x496FD0` (0x497B1F…0x497D3C): `r[i][j]` = `A.row i · B.row j`
/// (0x532910, one `fstp` each, globals 0x628F08…0x628F28), `tb[i][j]` = `r[i][j] · hB[j]` (0x628F2C…0x628F4C) and
/// `ta[i][j]` = `r[i][j] · hA[i]` (0x628C8C…0x628CAC), each one rounding. The rows do not move between the passes; only the
/// offset does ([`BoxPair::offset`]).
struct BoxPair {
    tb: [[f32; 3]; 3],
    ta: [[f32; 3]; 3],
    /// `A.row i · d` (0x628CC4…0x628CCC) and `B.row j · d` (0x628CD0…0x628CD8) with `d = B.pos − A.pos` (0x497D42…0x497DE2)
    da: [f32; 3],
    db: [f32; 3],
}

impl BoxPair {
    fn new(a: &Vehicle, b: &Vehicle) -> Self {
        let ra = [a.orientation.row(0), a.orientation.row(1), a.orientation.row(2)];
        let rb = [b.orientation.row(0), b.orientation.row(1), b.orientation.row(2)];
        let r: [[f32; 3]; 3] = std::array::from_fn(|i| std::array::from_fn(|j| dot_x87(ra[i], rb[j])));
        let (ha, hb) = (a.half_extents.to_array(), b.half_extents.to_array());
        let mut p = BoxPair {
            tb: std::array::from_fn(|i| std::array::from_fn(|j| r[i][j] * hb[j])),
            ta: std::array::from_fn(|i| std::array::from_fn(|j| r[i][j] * ha[i])),
            da: [0.0; 3],
            db: [0.0; 3],
        };
        p.offset(a, b);
        p
    }

    /// The top of every pass (0x497D42…0x497DE2): `d = B.pos − A.pos` (0x532330, `f32`), its dots with both bodies' rows.
    fn offset(&mut self, a: &Vehicle, b: &Vehicle) {
        let d = b.position - a.position;
        self.da = std::array::from_fn(|i| dot_x87(a.orientation.row(i), d));
        self.db = std::array::from_fn(|j| dot_x87(b.orientation.row(j), d));
    }

    /// `0x495600` / `0x495B30`: B's point `s` (unit box coordinates) in A's frame, `(tb[i]·s) + da[i]`, one rounding each.
    fn b_in_a(&self, s: Vec3) -> [f32; 3] {
        let s = s.to_array().map(wide);
        std::array::from_fn(|i| (wide(self.tb[i][0]) * s[0] + wide(self.tb[i][1]) * s[1] + wide(self.tb[i][2]) * s[2] + wide(self.da[i])) as f32)
    }

    /// `0x495890` / `0x495D30`: A's point `s` in B's frame, `(Σ ta[i][j]·s_i) − db[j]`, one rounding each.
    fn a_in_b(&self, s: Vec3) -> [f32; 3] {
        let s = s.to_array().map(wide);
        std::array::from_fn(|j| (wide(self.ta[0][j]) * s[0] + wide(self.ta[1][j]) * s[1] + wide(self.ta[2][j]) * s[2] - wide(self.db[j])) as f32)
    }
}

/// The point of a body's box at `s` in the world (0x4957AE…0x495886, 0x495C50…0x495D28): per component
/// `(h.x·row0)·s.x + (h.y·row1)·s.y + (h.z·row2)·s.z + pos` in the register, one `fstp`.
fn box_point(v: &Vehicle, s: Vec3) -> Vec3 {
    let (h, s) = (v.half_extents.to_array().map(wide), s.to_array().map(wide));
    let r = [v.orientation.row(0), v.orientation.row(1), v.orientation.row(2)].map(|r| r.to_array().map(wide));
    let p = v.position.to_array();
    Vec3::from_array(std::array::from_fn(|c| (h[0] * r[0][c] * s[0] + h[1] * r[1][c] * s[1] + h[2] * r[2][c] * s[2] + wide(p[c])) as f32))
}

/// A face normal (0x495720…0x4957AB): per component `s.x·row0 + s.y·row1 + s.z·row2` (one row only, so exact).
fn face_normal(v: &Vehicle, s: Vec3) -> Vec3 {
    let o = v.orientation;
    o.row(0) * s.x + o.row(1) * s.y + o.row(2) * s.z
}

/// `0x496FD0(A, B, &point, &normal)` — whether the two bodies' boxes (`car+0x330` centred, rows
/// `car+0x364…`, half extents `car+0x3A8…`) overlap, and if so where and along what: **28 point
/// tests**, the first hit deciding.
///
/// 1. B's six face centres against A (0x495600): the point is the face centre, the normal B's
///    face normal.
/// 2. A's six against B (0x495890): A's face normal **negated** (0x4959DC).
/// 3. B's eight corners against A (0x495B30), then 4. A's eight against B (0x495D30): the point
///    is the corner; the normal is one of the other box's axes. When the bodies' velocities
///    differ by more than 15 m/s on some axis (`[0x5B243C]`, 0x4971FB…0x497297) it is the axis —
///    each turned to face away from the corner's side — most aligned with the corner owner's
///    velocity (0x4972A7…0x4974C3); otherwise the axis of least penetration `h − |q|`, turned the
///    same way (0x4974C4…0x4975EC, 0x497ACD).
///
/// A point is inside when every coordinate is within the half extent, both ends inclusive. The
/// normal always points from B toward A, which is the way `0x496860` wants it. The arithmetic is
/// the tables' ([`BoxPair`]): `q` is one rounding of a register sum, the point one of another.
#[cfg(test)]
pub(crate) fn box_contact(a: &Vehicle, b: &Vehicle) -> Option<(Vec3, Vec3)> {
    box_contact_with(&BoxPair::new(a, b), a, b)
}

fn box_contact_with(t: &BoxPair, a: &Vehicle, b: &Vehicle) -> Option<(Vec3, Vec3)> {
    let (ha, hb) = (a.half_extents.to_array(), b.half_extents.to_array());
    let inside = |q: [f32; 3], h: [f32; 3]| (0..3).all(|i| q[i] <= h[i] && -h[i] <= q[i]);
    for s in FACES {
        if inside(t.b_in_a(s), ha) {
            return Some((box_point(b, s), face_normal(b, s)));
        }
    }
    for s in FACES {
        if inside(t.a_in_b(s), hb) {
            return Some((box_point(a, s), -face_normal(a, s)));
        }
    }
    // 0x4971FB…0x497297 / 0x4976D6…0x497772: `|vB − vA|` per axis; the x difference stays in the register, y is tested against
    // the **stored** x, z against the running maximum
    let fast = {
        let dx = (wide(b.velocity.x) - wide(a.velocity.x)).abs();
        let dy = (b.velocity.y - a.velocity.y).abs();
        let dz = (b.velocity.z - a.velocity.z).abs();
        let mut m = dx;
        if dy > dx as f32 {
            m = wide(dy);
        }
        if wide(dz) > m {
            m = wide(dz);
        }
        m > 15.0
    };
    // the corner's normal: `axes` the other box's rows, `q` the corner in its frame (the globals 0x628F50 / 0x628F54 / 0x628CB0),
    // `h` that box's extents, `flip` the side rule (B's corner: an axis is turned where `q > 0`; A's: where `q < 0`), `v` the
    // corner owner's velocity
    let corner_normal = |axes: [Vec3; 3], q: [f32; 3], h: [f32; 3], flip: &dyn Fn(f32) -> bool, v: Vec3| -> Vec3 {
        if fast {
            // 0x4972D6…0x497453: the turned axes (`× −1`, 0x5B2624); `|axis0·v|` and `|axis1·v|` stored, `|axis2·v|` in the
            // register
            let turned: [Vec3; 3] = std::array::from_fn(|i| if flip(q[i]) { -axes[i] } else { axes[i] });
            let d0 = wide(dot_x87(turned[0], v).abs());
            let d1 = wide(dot_x87(turned[1], v).abs());
            let d2 = dot_x87_wide(turned[2], v).abs();
            let k = if d0 > d1 && d0 > d2 {
                0
            } else if d1 > d2 {
                1
            } else {
                2
            };
            turned[k]
        } else {
            // 0x4974C4…0x4975EC: `h − |q|`, x stored, y and z in the register; the axis untouched, turned after (0x497ACD)
            let px = wide((wide(h[0]) - wide(q[0]).abs()) as f32);
            let py = wide(h[1]) - wide(q[1]).abs();
            let pz = wide(h[2]) - wide(q[2]).abs();
            let k = if px < py && px < pz {
                0
            } else if py < pz {
                1
            } else {
                2
            };
            if flip(q[k]) { -axes[k] } else { axes[k] }
        }
    };
    let rows = |v: &Vehicle| [v.orientation.row(0), v.orientation.row(1), v.orientation.row(2)];
    for s in CORNERS {
        let q = t.b_in_a(s);
        if inside(q, ha) {
            return Some((box_point(b, s), corner_normal(rows(a), q, ha, &|x| x > 0.0, b.velocity)));
        }
    }
    for s in CORNERS {
        let q = t.a_in_b(s);
        if inside(q, hb) {
            return Some((box_point(a, s), corner_normal(rows(b), q, hb, &|x| x < 0.0, a.velocity)));
        }
    }
    None
}

/// `0x497B10` runs its separation up to this many times.
const SEPARATION_PASSES: usize = 0x20;

/// `0x497B10(A, B, &point, &normal)`: up to 32 passes (0x497D42…0x4980B7) of `0x496FD0`; while
/// the boxes overlap both bodies move by the pass's push, and the first overlap fixes the push
/// (0x497E03): with a horizontal closing speed `|vA − vB|` over **60 m/s** (`[0x5B49CC]` = 3600 on
/// the squares) and either the centres within √0.05 of each other or the closing direction
/// within `acos 0.85` of the line to B, each body backs up along its **own** velocity by
/// `v / (32 · |vA − vB|)` (0x497E4B…0x497FC0); otherwise the two move apart along the line of
/// centres, A by `mB / (mA + mB) / 32`, B by `mA / (mA + mB) / 32` (0x497FC5…0x498079). The
/// contact is the last overlapping pass's; none when the first pass finds the boxes clear.
pub(crate) fn separate(a: &mut Vehicle, mass_a: f32, b: &mut Vehicle, mass_b: f32) -> Option<(Vec3, Vec3)> {
    let mut contact = None;
    let (mut push_a, mut push_b) = (Vec3::ZERO, Vec3::ZERO);
    let mut t = BoxPair::new(a, b);
    for pass in 0..SEPARATION_PASSES {
        if pass > 0 {
            t.offset(a, b);
        }
        let Some(c) = box_contact_with(&t, a, b) else { break };
        if contact.is_none() {
            // 0x497E0B…0x497E45: `dv = vA − vB` (`f32`), `dv.z² + dv.x²` in the register against 3600
            let dv = a.velocity - b.velocity;
            let d = b.position - a.position;
            let along = if wide(dv.z) * wide(dv.z) + wide(dv.x) * wide(dv.x) > 3600.0 {
                // 0x497E4B…0x497E68: `d.x² + d.z²` against the `f32` 0.05 (`[0x5B26A0]`); else 0x497E99…0x497F04: both
                // directions through 0x5328D0, their dot in the register against the `f32` 0.85 (`[0x5B25E0]`)
                if wide(d.x) * wide(d.x) + wide(d.z) * wide(d.z) < wide(0.05) {
                    true
                } else {
                    dot_x87_wide(normalize_x87(d), normalize_x87(dv)) > wide(0.85)
                }
            } else {
                false
            };
            if along {
                // 0x497E6A…0x497F3C: `k = −(0.5 / (|dv|·0.5))` (or −1 when the length is 0), one `fstp`; each push
                // `v·k` (0x532360) then `× 1/32` (0x5B24B8), each `f32`
                let s = dot_x87_wide(dv, dv).sqrt() * 0.5;
                let k = -(if s == 0.0 { 1.0 } else { 0.5 / s }) as f32;
                push_a = a.velocity * k * 0.031_25;
                push_b = b.velocity * k * 0.031_25;
            } else {
                // 0x497FC5…0x498079: `n` = `d` through 0x5328D0; `qA = mA / (mB + mA)` stored, `mB / (mB + mA)` kept in the
                // register: A's push `n·(mB/sum)·(−1/32)` and B's `n·qA·(1/32)`, one rounding per component
                let n = normalize_x87(d);
                let (ma, mb) = (wide(mass_a), wide(mass_b));
                let sum = mb + ma;
                let qa = wide((ma / sum) as f32);
                let qb = mb / sum;
                push_a = Vec3::from_array(n.to_array().map(|c| (wide(c) * qb * -0.031_25) as f32));
                push_b = Vec3::from_array(n.to_array().map(|c| (wide(c) * qa * 0.031_25) as f32));
            }
        }
        contact = Some(c);
        a.position += push_a;
        b.position += push_b;
        for w in &mut a.wheels {
            w.world_pos += push_a;
        }
        for w in &mut b.wheels {
            w.world_pos += push_b;
        }
    }
    contact
}

/// `CarPair_collide` 0x4980D0 without the walls: see [`collide_cars_with`].
pub fn collide_cars(a: &mut Vehicle, mass_a: f32, b: &mut Vehicle, mass_b: f32) -> Option<f32> {
    collide_cars_with(a, mass_a, b, mass_b, &mut |_| {})
}

/// `CarPair_collide` 0x4980D0: the separation (`0x497B10`); only when the boxes overlapped,
/// `CarCarImpulse` 0x496860 at the contact point and normal it left (`RE/notes/traffic.md` §21.6),
/// then each car's walls (`walls`, 0x495020) — A's, then B's (0x49810E…0x498126); then up to **four**
/// more rounds (`ebx = 4`, 0x49810F): separate again, and while the boxes still overlap and the
/// impulse still acts (0x496860 returns 0 on a separating pair, 0x498164), the walls again
/// (0x49816C…0x49817F). The answer is the last impulse's effect (`car+0x430` is overwritten by each).
/// Not carried: the props test 0x498DE0 beside each wall call (this port's props are the skill
/// test's cones, handled on their own).
pub fn collide_cars_with(a: &mut Vehicle, mass_a: f32, b: &mut Vehicle, mass_b: f32, walls: &mut dyn FnMut(&mut Vehicle)) -> Option<f32> {
    collide_pair(a, mass_a, b, mass_b, walls).map(|(ea, eb)| ea.max(eb))
}

/// The pair as `0x498FF0` makes it (0x49912B…0x49912D): `push ebp` (the car already in the list
/// `0x628CDC[]`), `push ebx` (the car whose pass this is), `call 0x4980D0` — so **A is the car
/// being processed (the later one in `0x5E8B34` order) and B the earlier one**. [`box_contact`]
/// tests B's faces and corners first and the contact point and normal depend on which box is
/// which (alps, human beside the AI car at the start: the original's pair at tick 798 is
/// A = slot 1, B = slot 0, and its point `(-171.105, 2.0948, 154.4005)` is reproduced only in that
/// order — `RE/notes/REFERENCE-2026-10-31-CARCONTACT.md`). Arguments and the answer are in the
/// listing's order: `earlier` first, the answer is (earlier's, later's) `car+0x430`; the walls
/// between the rounds run later car first, as 0x4980D0 does for A then B.
pub fn collide_pair_ordered(earlier: &mut Vehicle, mass_earlier: f32, later: &mut Vehicle, mass_later: f32, walls: &mut dyn FnMut(&mut Vehicle)) -> Option<(f32, f32)> {
    collide_pair(later, mass_later, earlier, mass_earlier, walls).map(|(la, ea)| (ea, la))
}

/// [`collide_cars_with`], answering each body's own impact `car+0x430` from the last impulse
/// (A's, B's) — what each car's post-impact pass 0x410280 then reads for itself. Both are 0 when
/// the boxes overlapped but the first impulse found the pair separating.
pub fn collide_pair(a: &mut Vehicle, mass_a: f32, b: &mut Vehicle, mass_b: f32, walls: &mut dyn FnMut(&mut Vehicle)) -> Option<(f32, f32)> {
    if !near(a, b) {
        return None;
    }
    // 0x499103…0x499126: for **every** pair inside the broad phase — touching or not — 0x498FF0 scales both cars' `car+0x388…0x390`
    // by `0x40C90FDB` (the `f32` 2π) with the vector scale 0x532360 (`fmul` + `fstp` per component), runs 0x4980D0 on the rad/s spin
    // (the box test 0x497B10, the impulse 0x496860, the walls 0x495020 / 0x498DE0 between the rounds, `Damage` inside the solver) and
    // scales back by `0x3E22F981` (the `f32` 0.15915494) at 0x499132…0x499149 — so a pair that never touches still has its spin
    // rounded twice, ~2 ulp lower (`orig_co1` human at tick 1: `ω.x` 0xBCA136EF in the original, 0xBCA136F1 before this).
    scale_spin(a, f32::from_bits(0x40C9_0FDB));
    scale_spin(b, f32::from_bits(0x40C9_0FDB));
    let out = collide_rad(a, mass_a, b, mass_b, walls);
    scale_spin(a, f32::from_bits(0x3E22_F981));
    scale_spin(b, f32::from_bits(0x3E22_F981));
    // ClampAngVel 0x4964D0 for both cars when 0x4980D0 returns (0x499152 / 0x499158)
    let clamp = |w: Vec3, lim: f32| w.clamp(Vec3::splat(-lim), Vec3::splat(lim));
    a.angular_velocity = clamp(a.angular_velocity, a.ang_limit());
    b.angular_velocity = clamp(b.angular_velocity, b.ang_limit());
    out
}

/// 0x532360 on `car+0x388`: each component `x · s` rounded to `f32`.
fn scale_spin(v: &mut Vehicle, s: f32) {
    v.angular_velocity = Vec3::new(v.angular_velocity.x * s, v.angular_velocity.y * s, v.angular_velocity.z * s);
}

/// `0x4980D0` on spins already in rad/s.
fn collide_rad(a: &mut Vehicle, mass_a: f32, b: &mut Vehicle, mass_b: f32, walls: &mut dyn FnMut(&mut Vehicle)) -> Option<(f32, f32)> {
    let (pt, ni) = separate(a, mass_a, b, mass_b)?;
    // the first impulse's answer is not tested (0x498109 → 0x49810E): the walls follow regardless
    let mut effect = pair_impulse(a, mass_a, b, mass_b, pt, ni).unwrap_or((0.0, 0.0));
    walls(a);
    walls(b);
    for _ in 0..4 {
        let Some((pt, ni)) = separate(a, mass_a, b, mass_b) else { break };
        let Some(e) = pair_impulse(a, mass_a, b, mass_b, pt, ni) else { break };
        effect = e;
        walls(a);
        walls(b);
    }
    Some(effect)
}

/// `CarCarImpulse` 0x496860 at `pt` along `ni` (from B toward A); `None` when the pair is
/// separating (`j < 0`, 0x4969DF) and nothing happens. The answer is (A's, B's) `car+0x430`.
///
/// The masses are `car+0x354`. Every branch that compares one with a constant — 0.65, 0.75, 3.0,
/// and the `4 − mA` below — is in the original's units (kg / 128); a pair of cars given in kg
/// never meets any of them, which is why the racers' pairs can pass kg. A pair with a smackable
/// has to pass the original's units for both.
///
/// The smackable (`car+0x52C & 0x80`) branches, read 2026-09-25:
/// * 0x496985…0x4969DB: on a smackable's **first** contact (`car+0x7C == 0`) `j` is made
///   non-negative (`fchs` when below 0) and `car+0x7C = 1` — so the first touch always pushes.
/// * 0x4969F8…0x496A2B: a contact that goes on (`j ≥ 0`) marks a smackable whose class
///   `car+0x44C` is **0x10** (a pylon) as hit, `car+0x42C = 1`.
/// * 0x496ADD…0x496B42 / 0x496B97…0x496BEF: a smackable lighter than **3.0** takes
///   `car+0x430 = min((4 − mA)·S, |P|·invM)` — **`mA` for both sides** (0x496B1F and 0x496BCC both
///   read `[esi+0x354]`, A's mass), where the other rule is `mOther > 0.65 ? min(S, |P|·invM) : 9`.
/// * 0x496DDB…0x496E08 / 0x496E83…0x496EA6: a smackable lighter than **0.75** turns with
///   `1.5 / m` instead of 3.0 / 1.5.
///
/// And for every body (0x496E0A…0x496E25, 0x496EAC…0x496EC7): the angular factor is 3.0 only when
/// `car+0x430` is **above** 80 (`test ah, 0x41` — at exactly 80 it is 1.5), while the linear
/// ×1.25 takes 80 itself (0x496C4A…0x496C5A, `test ah, 1`). The port had `≥ 80` for both.
fn pair_impulse(a: &mut Vehicle, mass_a: f32, b: &mut Vehicle, mass_b: f32, pt: Vec3, ni: Vec3) -> Option<(f32, f32)> {
    // `CarCarImpulse` 0x496860, symmetric and with no special case for traffic; the solver works on the rad/s spin
    // [`collide_pair`] has scaled by 2π (0x498FF0). `ni` points from B toward A.
    // `car+0x358` = 1/m (0x49B635…0x49B652: `fld 1.0; fdiv [car+0x354]`, one `fstp`) and `car+0x398` = 1/(6m)
    // (0x49B658…0x49B672: `m·6` stays in the register, `fdiv` by it, one `fstp`); the port's kg masses are 128 times the
    // original's units, a power of two, so every rounding below lands on the same bits. Never below 1 kg for a car.
    let m_a = f64::from(mass_a.max(1e-6));
    let m_b = f64::from(mass_b.max(1e-6));
    let (inv_a, inv_b) = ((1.0 / m_a) as f32, (1.0 / m_b) as f32);
    let (inv6_a, inv6_b) = ((1.0 / (m_a * 6.0)) as f32, (1.0 / (m_b * 6.0)) as f32);
    // 0x49687E / 0x496899 (0x532330): `r = pt − pos`, `f32`; 0x4968B0 / 0x4968C3 (0x532880): `c = r × n`, each component one
    // rounding
    let (r_a, r_b) = (pt - a.position, pt - b.position);
    let (c_a, c_b) = (cross_x87(r_a, ni), cross_x87(r_b, ni));
    let (w_a, w_b) = (a.angular_velocity, b.angular_velocity);
    // 0x4968C8…0x496938: the closing speed, four dots (0x532910) chained through the stack slot `[esp+0x74]`, each step
    // one `fstp`: `vB·n`, `− vA·n`, `− ωA·cA`, `+ ωB·cB` (stored at `[esp+0x7C]`)
    let mut vrel = dot_x87(b.velocity, ni);
    vrel = (wide(vrel) - dot_x87_wide(a.velocity, ni)) as f32;
    vrel = (wide(vrel) - dot_x87_wide(w_a, c_a)) as f32;
    vrel = (dot_x87_wide(w_b, c_b) + wide(vrel)) as f32;
    // 0x49693F…0x49699C: `x = (cA·cA)·invIA·0.5` stored; then `(cB·cB)·invIB·0.5 + x + invB·0.5 + invA·0.5` in the
    // register and `j = vrel / that` (`fdivr`), unrounded
    let x = (dot_x87_wide(c_a, c_a) * wide(inv6_a) * 0.5) as f32;
    let den = dot_x87_wide(c_b, c_b) * wide(inv6_b) * 0.5 + wide(x) + wide(inv_b) * 0.5 + wide(inv_a) * 0.5;
    let mut j = wide(vrel) / den;
    // a smackable's first contact (0x496985 / 0x4969BC)
    for body in [&mut *a, &mut *b] {
        if body.smackable && !body.disturbed {
            // `fchs` below 0 (0x4969A9…0x4969B6)
            j = j.abs();
            body.disturbed = true;
        }
    }
    if j < 0.0 {
        return None;
    }
    // a pylon that is struck is down for the count (0x496A08 / 0x496A23)
    for body in [&mut *a, &mut *b] {
        if body.smackable && body.material_class == 0x10 {
            body.knocked_over = true;
        }
    }
    {
        // 0x496A35…0x496A66: `[0x657408]` and either car's `car+0xDAC` — a car of a positional race that
        // has a remote car in the pair — scale the impulse by `[0x5B2694]` = 0.2 (a remote car's own
        // position comes from its owner's packet, so a bump is only felt a fifth)
        // 0x496A35: `j·0.5`, one `fstp`; the remote car's scale another (0x496A5C…0x496A66)
        let mut jj = (j * 0.5) as f32;
        if a.net_car || b.net_car {
            jj *= f32::from_bits(0x3E4C_CCCD);
        }
        // 0x496A77 (0x532360): `n·jj`, `f32` per component
        let imp = ni * jj;
        // impact magnitude 0x430: `min(4·|Δv|, |vclose·(mA+mB)|/m)`, floored at 9 when the other body
        // is lighter than 0.65 mass units; a smackable under 3.0 has its own rule
        // 0x496A7C…0x496ABE: `p = (vA·n stored − vB·n)·(mB + mA)`, one `fstp`; 0x496AC5…0x496AED: `sp = |vA − vB|·4`, the
        // length 0x532B20 in the register, one `fstp`
        let p = ((wide(dot_x87(a.velocity, ni)) - dot_x87_wide(b.velocity, ni)) * (m_b + m_a)) as f32;
        let sp = (dot_x87_wide(a.velocity - b.velocity, a.velocity - b.velocity).sqrt() * 4.0) as f32;
        let own = |body: &Vehicle, m: f32, inv: f32, other: f32| -> f32 {
            if body.smackable && m < 3.0 {
                ((4.0 - mass_a) * sp).min(p.abs() * inv)
            } else if other > 0.65 {
                sp.min(p.abs() * inv)
            } else {
                9.0
            }
        };
        let eff_a = own(a, mass_a, inv_a, mass_b);
        let eff_b = own(b, mass_b, inv_b, mass_a);
        // 0x496C44…0x496C92 / 0x496D55…0x496DA9: the scale `invM` (×1.25 rounded first when `car+0x430 ≥ 80`), then
        // `imp·scale` per component (0x532360) and the add / subtract (0x532300 / 0x532330), each `f32`
        let lin = |inv: f32, eff: f32| if eff >= 80.0 { inv * 1.25 } else { inv };
        a.velocity += imp * lin(inv_a, eff_a);
        b.velocity -= imp * lin(inv_b, eff_b);
        let turn = |body: &Vehicle, m: f32, eff: f32| -> f32 {
            if body.smackable && m < 0.75 {
                // 0x496DF8…0x496E04: `fld 1.5; fdiv m`, one `fstp`
                (1.5 / f64::from(m)) as f32
            } else if eff > 80.0 {
                3.0
            } else {
                1.5
            }
        };
        let (t_a, t_b) = (turn(a, mass_a, eff_a), turn(b, mass_b, eff_b));
        // 0x496E2D…0x496E75 / 0x496ECF…0x496F19: `r × imp` (0x532880, one rounding per component) times
        // `t·invI` (one `fstp`, B's negated), added to `ω`
        let w_a = w_a + cross_x87(r_a, imp) * (t_a * inv6_a);
        let w_b = w_b + cross_x87(r_b, imp) * -(t_b * inv6_b);
        // `Damage`'s crash response (0x496F8E / 0x496FB9) runs **inside** the solver, so on the
        // rad/s spin (the original's own `Damage` entry reads 2π times the turns/s that the tick
        // ends with — a live sign hit: (2.50, 1.43, 5.06) at the call, (0.40, 0.23, 0.81) after —
        // `RE/notes/REFERENCE-2026-10-17-SIGN.md`); it is converted back to turns/s as 0x498FF0
        // does when the pair returns, and the scale back and the clamp wait for the whole pair (`collide_pair`).
        a.angular_velocity = w_a;
        b.angular_velocity = w_b;
        // 0x496F1E / 0x496F25: `word car+0x418` steps for both bodies
        a.airborne_count = a.airborne_count.wrapping_add(1);
        b.airborne_count = b.airborne_count.wrapping_add(1);
        // 0x496F2C…0x496F88: both cars' `car+0x440` = the midpoint of their positions
        let mid = (a.position + b.position) * 0.5;
        a.last_contact = mid;
        b.last_contact = mid;
        // 0x496CA0…0x496CBD / 0x496DB7…0x496DCF: each body's event word names the other
        a.pair_event = if b.smackable { 0x50000 | b.material_class } else { 0x50003 };
        b.pair_event = if a.smackable { 0x50000 | a.material_class } else { 0x50003 };
        a.impact = a.impact.max(eff_a);
        b.impact = b.impact.max(eff_b);
        // `car+0x430` is assigned (0x496B42…0x496C3E), the word's kind is 5
        a.contact_mag = eff_a;
        b.contact_mag = eff_b;
        a.contact_kind = ContactKind::PropOrCar;
        b.contact_kind = ContactKind::PropOrCar;
        // The damage normal is not the contact normal (read 2026-09-26): the local 0x496F38 hands
        // 0x494DF0 is `A.pos − B.pos` (0x496CC3…0x496CF5), normalised in place (0x5328D0 at
        // 0x496D4D) — or `(0, 1, 0)` when the contact normal is exactly zero (0x496CF9…0x496D39),
        // which picks no zone. So A's points from B toward A, the same sense as a wall's (a hit
        // on the nose reads `z < −0.1`, zone 1), and B takes it negated (0x496F93…0x496FB9). The
        // port handed A the contact normal from A toward B, which put a nose hit on the tail.
        let dn = if ni == Vec3::ZERO { Vec3::Y } else { normalize_x87(a.position - b.position) };
        a.damage_by_normal(eff_a, dn, 2, mass_a);
        b.damage_by_normal(eff_b, -dn, 2, mass_b);
        Some((eff_a, eff_b))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The first impulse of a live hit on the original (alps SIGN 0 hit by car 993 at 13.9 m/s, the
    /// solver's entry at tick 6254, `REFERENCE-2026-10-17-SIGN.md`): the numerator at 0x4969DF read
    /// 13.8968 = `(vB − vA)·n` plus the spin terms (−0.0066), the quotient `j` = 11.3507, and the
    /// sign's velocity at the `Damage` call 11.35 along `n` — the denominator 1.2243 is this
    /// function's `den` to four digits. (An earlier note's "closing speed 11.8" was `j` times a
    /// guessed denominator, not a measurement.)
    #[test]
    fn the_impulse_of_a_live_sign_hit_is_the_originals() {
        let (ma, mb) = (0.625f32, 10.3125);
        let mut sign = Vehicle::bare(Vec3::new(-158.848, 3.5715, 193.4924), Mat3::IDENTITY, 0.0, 80.0, 0.0, 0.0);
        sign.smackable = true;
        let mut car = Vehicle::bare(Vec3::new(-157.82, 2.2570, 196.0780), Mat3::IDENTITY, 2.5, 1300.0, 0.8, 0.3);
        car.velocity = Vec3::new(-5.1303, -0.85415, -12.8956);
        car.angular_velocity = Vec3::new(-0.035889, 0.0000917, 0.0061115); // rad/s: the solver runs between the two scalings of 0x498FF0
        let pt = Vec3::new(-158.23468, 1.9708, 194.00198);
        let ni = Vec3::new(-0.369168, -0.0465407, -0.928197);
        pair_impulse(&mut sign, ma, &mut car, mb, pt, ni).unwrap();
        // the sign's velocity change along n is j (·0.5·invM·1.25 = 1.0 here), plus the crash
        // response's lift (y only, `n.y` = −0.047 of it)
        let dj = sign.velocity.dot(ni);
        assert!((dj - 11.3507).abs() < 0.4, "{dj}");
    }
}
