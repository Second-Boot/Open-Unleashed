//! `Vehicle` methods split out of the parent module (a move, no logic changed).

use super::*;

/// The LOD gate's answer ([`ground_due`]): the rate in Hz and the number of 32 Hz ticks.
#[derive(Clone, Copy)]
struct GroundRate {
    rate_hz: f32,
    n_ticks: i32,
}

impl Vehicle {
    /// `Roughness` 0x499730 (car, i) — per-wheel random road-height offset, CONFIRMED:
    /// amplitude and period by surface type, a new target drawn every `period` metres of travel and
    /// interpolated linearly in between. Returns 0 while the car is tilted (`cosTilt < 0.86`).
    ///
    /// Returns the value the original leaves in `st0` (0x49986C…0x49988A: `prev + (target − prev) · (phase / period)` in the
    /// 53-bit register, control word 0x27F) — the caller adds the patch height and rounds once (0x499C84 `fadd`, 0x499C8E `fstp`).
    pub(super) fn roughness(&mut self, i: usize) -> f64 {
        if self.cos_tilt < 0.86 {
            return 0.0;
        }
        // the amplitude is the `f32` `[esp+4]` (0x3DCCCCCD = 0.1f, 0x3CF5C28F = 0.03f, 0x4997A0 / 0x4997C4), the period the
        // `f32` constants `[0x5B2464]` 2.5 / `[0x5B2468]` 0.25 / `[0x5B23F0]` 0.5 (exact)
        let (amp, period): (f32, f64) = match self.wheels[i].surface & 0xF {
            3 | 5 | 9 => (0.1, 2.5),
            2 | 7 => (0.03, 0.25),
            4 | 10 => (0.03, 0.5),
            _ => (0.0, 0.5),
        };
        let amp = f64::from(amp);
        let speed_est = self.speed_est;
        let w = &mut self.wheels[i];
        // `phase += car+0x35C · 1/32` (0x4997CC…0x4997DE): the held-over speed estimate
        w.rough_phase += speed_est * (1.0 / 32.0);
        // 0x4997E4…0x49980B: a new target is drawn when the phase is **past** the period
        // (`test ah,0x41; jne` keeps it at `phase <= period`) and positive, and also on every
        // tick of a smooth surface (amp < 0.01) — which keeps `prev`/`target` at ~0 there, so
        // a wheel leaving a rough patch does not carry a stale offset.
        if (f64::from(w.rough_phase) > period && w.rough_phase > 0.0) || amp < 0.01 {
            w.rough_phase = 0.0;
            w.rough_prev = w.rough_target;
            let r = self.rand16() as f32;
            let w = &mut self.wheels[i];
            // `amp · [0x5B49D4] − r16 · amp · [0x5B253C]` (1/6, 2⁻¹⁶), in that order
            // (0x49982D…0x499864)
            // one register chain, one `fstp [ecx+0x830]`
            w.rough_target = (amp * f64::from(x87::ONE_SIXTH_F32) - f64::from(r) * amp * f64::from(1.525_878_9e-5f32)) as f32;
        }
        let w = &self.wheels[i];
        let (prev, target) = (f64::from(w.rough_prev), f64::from(w.rough_target));
        prev + (target - prev) * (f64::from(w.rough_phase) / period)
    }

    /// `BodyGroundCollide` 0x496610 + `GroundImpulse` 0x495F30 (`RE/notes/suspension-collision.md`
    /// §6.3, read to the instruction 2026-09-26 — CONFIRMED; every register chain re-read 2026-12-08,
    /// `REFERENCE-2026-12-08-VYBLIP-GROUND.md`): body points below the contact plane take a normal
    /// impulse with surface friction `k`. `mass` is in kg; `invM = 1/m`, `invI = 1/(6m)` with
    /// `m = mass / 128`, `car+0x354` (`Car_physInit` 0x49B510, CONFIRMED). `car+0x428` is
    /// [`Self::min_height`] from [`Self::body_height_on`].
    ///
    /// Control word 0x27F: an unrounded register value is `f64`, every `fstp dword` one rounding to `f32`. The vector helpers
    /// round per component: 0x532360 (`s·v[i]`), 0x532300 / 0x532330 (`a[i] ± b[i]`), 0x532880 ([`cross_x87`]); the dot
    /// 0x532910 ([`dot_x87_wide`]) is left in the register.
    ///
    /// Answers the effect `car+0x430 = 4·|vel·n|` it leaves (0x496807…0x496844), `None` when no
    /// point is under the plane (no impulse, nothing written).
    pub(crate) fn body_ground_collide_mass(&mut self, mass: f32, n: Vec3, plane_pt: Vec3, k: f32) -> Option<f32> {
        let w = x87::wide;
        let scale = |v: Vec3, s: f32| Vec3::new(s * v.x, s * v.y, s * v.z);
        let m = self.orientation;
        let (hw, hh, hl) = (self.half_extents.x, self.half_extents.y, self.half_extents.z);
        // 0x496623…0x496645: the deepest penetration `[esp+0x10] = −1`, the count `[esp+0x14] = 0` (an `f32`), the sum 0
        let (mut count, mut deepest, mut sum) = (0.0f32, -1.0f32, Vec3::ZERO);
        let mut contact = |p: Vec3| {
            // 0x49665D…0x49668A: `d = p − q` (0x532330), `−(d·n)` in the register (0x532910, `fchs`) above −0.01 (`[0x5B49C4]`)
            let neg = -dot_x87_wide(p - plane_pt, n);
            if neg > f64::from(-0.01f32) {
                count += 1.0;
                // 0x49669A…0x4966A9: the larger `−(d·n)` is kept, rounded at its `fstp`
                if neg > f64::from(deepest) {
                    deepest = neg as f32;
                }
                sum += p;
            }
        };
        if self.body_points.is_empty() {
            // port fallback: a body without points (the port's scenarios) measures its box corners
            let (bx, by, bz) = (m.row(0), m.row(1), m.row(2));
            for sz in [-1.0, 1.0] {
                for sx in [-1.0, 1.0] {
                    for sy in [-1.0, 1.0] {
                        contact(self.position + by * (sy * hh) + bz * (sz * hl) + bx * (sx * hw));
                    }
                }
            }
        } else {
            // the stored world points `car+0x1DC` (0x49AE30: `f32(dot(p, row) + pos)`), the same [`Self::body_height_on`] measured
            let mt = self.point_rows.unwrap_or(m).transpose();
            for p in &self.body_points {
                contact(Vec3::new(
                    (dot_x87_wide(*p, mt.row(0)) + w(self.position.x)) as f32,
                    (dot_x87_wide(*p, mt.row(1)) + w(self.position.y)) as f32,
                    (dot_x87_wide(*p, mt.row(2)) + w(self.position.z)) as f32,
                ));
            }
        }
        // 0x4966E3…0x4966F2: nothing when the count is not above 0
        if count <= 0.0 {
            return None;
        }
        // 0x4966F8…0x496709: a negative deepest value becomes 0
        if deepest < 0.0 {
            deepest = 0.0;
        }
        // 0x496711…0x49672B: `C = Σp · f32(1/count)`
        let c = scale(sum, (1.0 / f64::from(count)) as f32);
        // 0x496730…0x49673F: the spin to rad/s by the `f32` 0x40C90FD0 (6.28318, not the `f32` 2π), stored per component
        let mut omega = scale(self.angular_velocity, x87::RAD_PER_TURN_F32);
        let pos = self.position;
        // 0x496744…0x49677F: `r = C − pos`, `v_c = (ω × r) + vel`
        let v_c = cross_x87(omega, c - pos) + self.velocity;

        // ---- GroundImpulse 0x495F30 (car, C, v_c, n, k) ----
        // 0x495F70…0x495F92: `vn = n·vel`, stored over the argument `n`'s slot
        let vn = dot_x87(n, self.velocity);
        // 0x495F87…0x495FBB: `r = C − pos`, `rn = r × n`
        let r = c - pos;
        let rn = cross_x87(r, n);
        // `car+0x358 = 1/m` (0x49B635…0x49B652: `fld 1.0; fdiv [car+0x354]`, one `fstp`), `car+0x398 = 1/(6m)` (0x49B658…
        // 0x49B672: `m·6` in the register, one `fstp`); `m = car+0x354` is the mass in the original's units, kg / 128
        // (0x4107CD / 0x4A12B5): the velocity changes do not depend on the unit, but `j` is compared with 0.001 and 10 below
        let mu = f64::from(mass.max(1e-6) / 128.0);
        let inv_m = (1.0 / mu) as f32;
        let inv_i = (1.0 / (mu * 6.0)) as f32;
        // 0x495FD4…0x495FFC: `q = f32(invM·0.5·0.5)`; `vrel = f32(ω·rn + vn)` (the dot unrounded)
        let q = (w(inv_m) * 0.5 * 0.5) as f32;
        let vrel = (dot_x87_wide(omega, rn) + w(vn)) as f32;
        // 0x496003…0x49602E: `j = −(vrel / (|rn|·(invI + invI)·0.5 + q))`, the length 0x532B20 unrounded (the length, not
        // its square)
        let len_rn = dot_x87_wide(rn, rn).sqrt();
        let jw = -(w(vrel) / (len_rn * (w(inv_i) + w(inv_i)) * 0.5 + w(q)));
        // 0x496010…0x4960B2: `test al, 0x80; je 0x4960AC` — a body **without** the smackable bit takes `j · 0.3` (`[0x5B25F0]`);
        // a smackable takes `(j · 0.6) / m` (`[0x5B49B8]`, one rounding) when the **largest** half extent `m` (`fcom`,
        // `test ah, 0x41; je` keeps the larger, 0x496038…0x496079) is above 1.5 (`[0x5B246C]`), else `j · 0.4` (`[0x5B261C]`).
        // *(Corrected 2026-12-08, `REFERENCE-2026-12-08-VYBLIP-PROPS.md`: the port had the branch inverted and took the smallest
        // extent.)* `j` is stored `f32` (`[esp+0x80]`) and read back from there.
        let j = if !self.smackable {
            (jw * w(0.3f32)) as f32
        } else {
            let mut mx = hw;
            if mx <= hh {
                mx = hh;
            }
            if mx <= hl {
                mx = hl;
            }
            if mx > 1.5 {
                (jw * w(0.6f32) / w(mx)) as f32
            } else {
                (jw * w(0.4f32)) as f32
            }
        };
        // 0x4960B9…0x4960E6: `car+0x430 = |vn|` (the caller writes its own value over it at 0x496844)
        self.impact = self.impact.max(vn.abs());
        // `GroundImpulse` 0x4960FE: `car+0x440 = C`
        self.last_contact = c;
        // the friction vector `t` is the copy of the contact velocity (`[esp+0x14]`, 0x495F3A…0x495F61)
        let mut t = v_c;
        // 0x4960EC…0x49611F: only with `k > 0` (no surface of `0x5D0B94` and no caller has `k ≤ 0`; `t` would stay `v_c`)
        if k > 0.0 {
            // `[esp+0x10]`, the tangential length: 0 when the contact velocity is exactly zero (0x495F72)
            let mut len = 0.0f32;
            // 0x496125…0x496156: all three components exactly 0 skip the tangent
            if v_c.x != 0.0 || v_c.y != 0.0 || v_c.z != 0.0 {
                // 0x49615C…0x49619F: `vt[i] = f32(v_c[i] − n[i]·(v_c·n))`, the dot unrounded
                let dn = dot_x87_wide(v_c, n);
                let vt = Vec3::new((w(v_c.x) - w(n.x) * dn) as f32, (w(v_c.y) - w(n.y) * dn) as f32, (w(v_c.z) - w(n.z) * dn) as f32);
                // 0x4961A1…0x4961C4: `fsqrt(f32(vt·vt))` (0x5327D0), `fst` the length, the register value against 0.01
                let lw = f64::from(dot_x87(vt, vt)).sqrt();
                len = lw as f32;
                t = if lw > f64::from(0.01f32) {
                    // 0x4961C6…0x4961F9: `vt · f32(−(0.5 / (len·0.5)))`
                    scale(vt, (-(0.5 / (w(len) * 0.5))) as f32)
                } else {
                    // 0x4961E8…0x4961F9: `vt · −1`
                    scale(vt, -1.0)
                };
            }
            // 0x496201…0x496239: `jf = f32(j·k)`, `L = t · f32(jf·invM·0.5)`
            let mut jf = (w(j) * w(k)) as f32;
            let mut lin = scale(t, (w(jf) * w(inv_m) * 0.5) as f32);
            // 0x49623E…0x496290: `u = ((t × r) × r) · f32(jf·invI·2)`; 0x496295…0x4962AC: `L = L + u`
            let s3 = (w(jf) * w(inv_i) * 2.0) as f32;
            lin += scale(cross_x87(cross_x87(t, r), r), s3);
            // 0x4962B4…0x4962DE: `d = L·t` in the register; above the stored length, `jf = f32((len / d)·jf)`
            let d = dot_x87_wide(lin, t);
            if d > w(len) {
                jf = (w(len) / d * w(jf)) as f32;
            }
            // 0x4962E5…0x4962FB: `t = t · jf`
            t = scale(t, jf);
        }
        // 0x496303: `j < 0.001` — the contact is not closing: `vel ·= 0.9`, `ω ·= 0.9` (0x3F666666, 0x496317…0x49633D) and
        // nothing else, no friction and no normal impulse. *(Corrected 2026-09-26: the port tested `k < 0.001` here.)*
        if j < 0.001 {
            self.velocity = scale(self.velocity, 0.9);
            omega = scale(omega, 0.9);
        } else {
            // 0x49633E…0x496368: `P = n·j + t`
            let p = scale(n, j) + t;
            // 0x49636D…0x49639A: `vel += P · f32(invM·0.5)`
            self.velocity += scale(p, (w(inv_m) * 0.5) as f32);
            // 0x49639F…0x4963DC: `ω += (r × P) · f32(invI + invI)`
            omega += scale(cross_x87(r, p), (w(inv_i) + w(inv_i)) as f32);
            // settle a body resting on its points (0x4963E1…0x4964C0): `(flags & 0x80 or cosTilt < 0.2) and car+0x428 < 0.005
            // and j < 10 and every |ω| < 1 rad/s` → `ω ·= 0.75`, `vel ·= 0.95` (0x3F400000, 0x3F733333). `car+0x428` is
            // [`Self::min_height`] (`BodyHeight` 0x49A900); `j` is the slot 0x4960B2 stored (0x49641C), in the original's units.
            if (self.smackable || self.cos_tilt < 0.2) && self.min_height < 0.005 && j < 10.0 && omega.x.abs() < 1.0 && omega.y.abs() < 1.0 && omega.z.abs() < 1.0 {
                omega = scale(omega, 0.75);
                self.velocity = scale(self.velocity, 0.95);
            }
        }
        // ---- back in BodyGroundCollide ----
        // 0x4967A0…0x4967F1: `lift = n · deepest`; the body and the four wheels' `wheel+0x40` move by it
        let lift = scale(n, deepest);
        self.position += lift;
        for wh in &mut self.wheels {
            wh.world_pos += lift;
        }
        // 0x4967F3…0x4967FC: the spin back to turns/s by the `f32` 0x3E22F987 (0.159155); ClampAngVel 0x4964D0: each component
        // to ±0.75 turns/s for a normal car, ±2.25 for a `.TINYCAR` (0x4964E0…0x4964EC, `[0x5B49C0]`)
        let lim = self.ang_limit();
        self.angular_velocity = scale(omega, x87::TURN_PER_RAD_F32).clamp(Vec3::splat(-lim), Vec3::splat(lim));
        // 0x496807…0x496844: `car+0x430 = f32(|n·vel| · 4)`, the dot unrounded
        let effect = (dot_x87_wide(n, self.velocity).abs() * 4.0) as f32;
        self.damage_by_normal(effect, n, 0, mass);
        Some(effect)
    }

    /// `BodyHeight` 0x49A900 (car, &n, &q) — read 2026-09-25, CONFIRMED: the height of the body's
    /// lowest points above the plane through `q` with normal `n`, measured on the world collision
    /// points `car+0x1DC` (`0x49AE30`: `M·car+0x8C[i] + pos`). `d = (p − q)·n` (0x532330 /
    /// 0x532910) goes into a four-slot ascending list that starts at 1000 (0x49A917…0x49A92F,
    /// `0x447A0000`).
    ///
    /// * **Upright** — `car+0x3A0 > 0.939` (`[0x5B4A0C]`, the previous `Car_ground`'s) and not a
    ///   smackable (0x49A90A…0x49A949): the **first four** points only (the counter at
    ///   0x49A95D), which 0x49ABC0 leaves as the four lowest `BndP` points — the tyre contact set.
    ///   `car+0x424` **and** `car+0x428` both get `½·(mean + min)` of them
    ///   (`[0x5B2468]` = 0.25, `[0x5B23F0]` = 0.5, 0x49AA23…0x49AA4C).
    /// * **Tilted, or a smackable** (0x49AA57): all `car+0x32C` points; `car+0x424` = the lowest,
    ///   `car+0x428` = the mean of the three lowest (`[0x5B2680]` = 1/3, 0x49AB33…0x49AB52).
    ///
    /// `Susp_update` 0x499A70 hands it its own ground normal and `Σc/4`, the mean of the four
    /// wheel contact points (0x49A8CF…0x49A8DD; the same vector whose `.y` it returns);
    /// `Susp_AI` 0x4998C0 the tracker's normal and plane point `car+0x400` (0x499934).
    ///
    /// A body with no [`Self::body_points`] (the port's scenarios) measures its four tyre-bottom
    /// points, which is what the first four `BndP` points are on a real car (port fallback).
    ///
    /// The stored points are those 0x49AE30 last wrote: a car's `Susp_update` refreshes them just before (0x49A8CA), but
    /// `Susp_AI` does not, so a smackable measures the points of its last 64 Hz step (0x49B9FC) — built from the raw rows
    /// when that step re-orthonormalised the matrix after them ([`Self::point_rows`]).
    pub(crate) fn body_height_on(&mut self, n: Vec3, q: Vec3) {
        let mt = self.point_rows.unwrap_or(self.orientation).transpose();
        let upright = self.cos_tilt > UPRIGHT_COS_TILT && !self.smackable;
        let fallback = self.probe_points();
        let pts: &[Vec3] = if self.body_points.is_empty() { &fallback } else { &self.body_points };
        let pts = if upright { &pts[..pts.len().min(4)] } else { pts };
        let mut low = [1000.0f32; 4];
        for p in pts {
            // the stored world point (0x49AE30: `f32(dot(p, row) + pos)`), `p − q` (0x532330) and the dot 0x532910 (0x49A98D…0x49A993)
            let wp = Vec3::new(
                (dot_x87_wide(*p, mt.row(0)) + f64::from(self.position.x)) as f32,
                (dot_x87_wide(*p, mt.row(1)) + f64::from(self.position.y)) as f32,
                (dot_x87_wide(*p, mt.row(2)) + f64::from(self.position.z)) as f32,
            );
            let d = dot_x87(n, wp - q);
            // 0x49A998…0x49AA0F: shift down from the first slot `d` is not above
            if let Some(k) = low.iter().position(|l| d <= *l) {
                low[k..].rotate_right(1);
                low[k] = d;
            }
        }
        if upright {
            // 0x49AA23…0x49AA40: `((((l3 + l2) + l1) + l0) · 0.25 + l0) · 0.5` in the register, one `fst` / `fstp`
            let l = crate::x87::wide;
            let v = (((((l(low[3]) + l(low[2])) + l(low[1])) + l(low[0])) * 0.25 + l(low[0])) * 0.5) as f32;
            self.body_height = v;
            self.min_height = v;
        } else {
            self.body_height = low[0];
            // 0x49AB33…0x49AB52: `((l2 + l1) + l0) · [0x5B2680]` (the `f32` 1/3) in the register, one `fstp`
            let l = crate::x87::wide;
            self.min_height = (((l(low[2]) + l(low[1])) + l(low[0])) * l(crate::x87::ONE_THIRD_F32)) as f32;
        }
    }

    /// `ClampAngVel` 0x49BBA0: each component of the world spin `car+0x388` to ±[`Self::ang_limit`]
    /// (0.75; 2.25 for a `.TINYCAR`; 6.75 for a smackable lighter than 0.75, 0x49BBAA…0x49BBE2) —
    /// per component, not on the length.
    fn clamp_ang_vel(&mut self) {
        let lim = self.ang_limit();
        self.angular_velocity = self.angular_velocity.clamp(Vec3::splat(-lim), Vec3::splat(lim));
    }

    /// `Susp_applyLift` 0x49AEC0 (car, dy): after `Car_ground` moved the body by `dy`, each wheel's
    /// compression `wheel+0x68` (`car+0x820 + 0xC4·i`) becomes `c = compr − dy·M[1].y` (`car+0x374`),
    /// clamped to `(i < 2 ? 0.9 : 0.75)·(specs[0x124] − specs[0x120])` above 0 and to
    /// `−specs[0x124]` below (0x49AEE0…0x49AF50). `travel` is `(specs[0x120], specs[0x124])`;
    /// `None` is the smackable's early return (0x49AEC5).
    fn susp_apply_lift(&mut self, dy: f32, travel: Option<(f32, f32)>) {
        let Some((probe, bump)) = travel else { return };
        let up_y = self.orientation.row(1).y;
        let wd = f64::from;
        for (i, w) in self.wheels.iter_mut().enumerate() {
            // 0x49AEEC…0x49AEFA: `−(dy·M[1].y) + compr` in the register, `fst` to `f32`; the sign test reads the register
            // (0x49AEFE), the clamps compare the stored `c` (0x49AF2A / 0x49AF3D) with the register's
            // `(specs[0x124] − specs[0x120])·(i < 2 ? 0.9 : 0.75)` (0x49AF14…0x49AF24) or `−specs[0x124]`, and the cap is
            // stored from the register (0x49AF50)
            let c = wd(w.compression) - wd(dy) * wd(up_y);
            let cs = c as f32;
            w.compression = if c > 0.0 {
                let cap = compression_cap_wide(i, probe, bump);
                if wd(cs) > cap { cap as f32 } else { cs }
            } else if cs > -bump {
                cs
            } else {
                -bump
            };
        }
    }

    /// `Car_ground` 0x49BD40 from the gravity on (0x49BE53…0x49C344), the part a car and a
    /// smackable share — read 2026-09-25, CONFIRMED. The caller has run `Susp_update` 0x499A70 (a
    /// car) or `Susp_AI` 0x4998C0 (a smackable, `car+0x52C & 0x80`), set [`Self::cos_tilt`]
    /// (`car+0x3A0 = N·M[1]`), [`Self::body_height`] (`car+0x424`) and [`Self::min_height`]
    /// (`car+0x428`), and works out `dh = (h − car+0x41C)·rateHz`. `n` / `q` are the tracker's
    /// patch normal and plane point (`car+0x400`), `surf` the surface nibble `car+0x2C & 0xF`,
    /// `mass` the body's for `BodyGroundCollide`, `travel` [`Self::susp_apply_lift`]'s.
    ///
    /// * gravity `0.30625 · nTicks · car+0x84` while `car+0x428 > 0.005` or the car is a
    ///   `.TINYCAR` (0x49BE59…0x49BE97); `vy` is the velocity after it, `closing = dh − vy`
    ///   (0x49BF36);
    /// * the **tilted test** — `cosTilt < 0.939` (0x49BF48), or any smackable (0x49BF55) — asks
    ///   `car+0x424 < 0.001` (0x49BF62). When it holds: `BodyGroundCollide` 0x496610 with the
    ///   surface's friction `0x5D0B94[surf][0]`, **0.1** instead when `cosTilt > 0.707` on a car
    ///   that is not a smackable (0x49BFBA…0x49BFE8: `test ah, 0x41` jumps over the 0.1 for
    ///   `cosTilt ≤ 0.707` — *corrected 2026-09-26*, the port had it the other way round); a car left upside down (`cosTilt < 0`) dies
    ///   (`car+0xDB0 = 0`, 0x49C01B); and when `cosTilt < 0.707` and `vy < −2` a bounce
    ///   `vel.y −= 0x5D0B98[surf] · vy` with ×0.95 on `vel.x`, `vel.z` and the spin
    ///   (0x49C038…0x49C08D) — `vy` is reloaded at 0x49BF87 and is the value **before** the
    ///   impulse, not `closing`;
    /// * otherwise (upright, or the test failed) the **upright arm** 0x49C19A: `closing > 6` and
    ///   `car+0x424 < −0.05` is a hard landing — `lift = −0.05 − car+0x424`, `car+0x424 = −0.05`,
    ///   `pos.y += lift`, `Susp_applyLift(lift)`, `car+0xAD0 = closing`,
    ///   `vel.y = 0.4 · 0x5D0B98[surf] · closing + dh`, `ClampAngVel` (0x49C1D6…0x49C270);
    ///   `closing ≤ 6` and `car+0x424 < 0.005` sets the body on the plane — `pos.y −= car+0x424`,
    ///   `car+0x424 = 0`, `vel.y = dh` unless both `vy` and `dh` are positive, then the larger —
    ///   and `Susp_applyLift(−car+0x424_old)` (0x49C27D…0x49C321);
    /// * then always (0x49C0F4…0x49C149) the **8 m ceiling rule**: when the enclosure test
    ///   0x473330 finds a patch more than 3.5 m overhead with a non-zero word, the body is rising
    ///   and `pos.y − car+0x404 > 8`, `vel.y = −vel.y`.
    ///
    /// Also (read 2026-09-25): the hard landing runs 0x493DD0 for a racer (`racer`, corrected 2026-09-26)
    /// ([`Self::landing_reset`]) and pushes the landing event ([`Self::landing_sound`]); both
    /// landings clear [`Self::airborne_count`] when upright; in the tilted arm a car upside down
    /// (`cosTilt < −0.86`) with damage on, roof damage `car+0x504` under 40 and still racing
    /// (`car+0xB50 == 0`) pushes the roll-over event and has its roof damage **set to 40**
    /// (0x49C095…0x49C0E6); last, [`Self::travel_dir`] (`car+0x348`). Dead, so not carried:
    /// `car+0x40C = (dh − car+0x420 + 7·car+0x40C)/8`, `car+0x420 = dh` (0x49BF08…0x49BF30) and
    /// `car+0xAD0 = closing` — nothing but the resets (0x40F461 / 0x40F473, 0x49B6BC / 0x49B6D4,
    /// 0x410D10…0x410D1C) touches them; nor is `car+0x88 = tick` (0x49C105), which has no reader found.
    ///
    /// `n_ticks` is the LOD gate's `nTicks` ([`ground_due`]): 1 for every racer, 1 / 2 / 4 for a
    /// cop, a traffic car or a smackable by its distance from the nearest racer.
    pub(crate) fn car_ground_body(&mut self, contact: GroundContact, mass: f32, travel: Option<(f32, f32)>, grid: &TriangleGrid, n_ticks: i32, racer: bool) {
        let GroundContact { dh, n, q, surf } = contact;
        if self.min_height > 0.005 || self.tiny {
            // 0x49BE7F…0x49BE9F: `fild nTicks; fmul [0x5B4A20] (0.30625); fmul [car+0x84]` stays in the register, then
            // `vy − that` with one rounding at the `fstp [esp+0x10]` (control word 0x27F: 53-bit mantissa)
            let g = (f64::from(n_ticks) * f64::from(GRAVITY / 32.0)) * f64::from(self.gravity_scale);
            self.velocity.y = (f64::from(self.velocity.y) - g) as f32;
        }
        // `car+0x35C` (0x49BEA9…0x49BF02), held for next tick's `Roughness`
        self.speed_est = self.horizontal_speed();
        let vy = self.velocity.y;
        let closing = dh - vy;
        let surf = surf & 15;
        if (self.cos_tilt < UPRIGHT_COS_TILT || self.smackable) && self.body_height < 0.001 {
            let k = if self.cos_tilt > 0.707 && !self.smackable { 0.1 } else { SURFACE_BOUNCE[surf][0] };
            // `GroundImpulse` leaves the event word `car+0x438 = 0x30000 | car+0x464` (0x4960D6…
            // 0x496104) and `BodyGroundCollide` the magnitude `car+0x430 = 4·|vel·n|` (0x496844)
            if let Some(effect) = self.body_ground_collide_mass(mass, n, q, k) {
                self.ground_sound = Some((effect, self.surface_nibble()));
                self.contact_mag = effect;
                self.contact_kind = ContactKind::Ground;
            }
            // 0x49C005…0x49C01B: left upside down by the contact, the car is dead
            if self.cos_tilt < 0.0 {
                if self.engine_alive != 0 {
                    self.engine_kill = 2;
                }
                self.engine_alive = 0;
            }
            if self.cos_tilt < 0.707 && vy < -2.0 {
                // 0x49C049…0x49C069: `vel.y − bounce·vy` is one register chain and one `fstp`
                self.velocity.y = (f64::from(self.velocity.y) - f64::from(SURFACE_BOUNCE[surf][1]) * f64::from(vy)) as f32;
                self.velocity.x *= 0.95;
                self.velocity.z *= 0.95;
                self.angular_velocity *= 0.95;
            }
            // 0x49C095…0x49C0E6: rolled over with damage on (`[0x657A2C]`), roof under 40, still
            // racing — the roll-over event, and the roof damage is set to 40
            if self.damage_enabled && self.cos_tilt < -0.86 && self.damage[8] < 40.0 && self.race_state == RaceState::Racing {
                self.rollover_sound = true;
                self.damage[8] = 40.0;
            }
        } else if closing > 6.0 {
            if self.body_height < -0.05 {
                // hard landing: 0x493DD0 for a **racer** (`car+0x52C & 1`, 0x49C1C4 — set on the
                // human's 0x105 and the opponents' 0x10B alike), then the event. *(Corrected
                // 2026-09-26: the port ran it for the human only.)*
                if racer {
                    self.landing_reset();
                }
                self.landing_sound = Some(closing);
                let lift = -0.05 - self.body_height;
                self.body_height = -0.05;
                self.position.y += lift;
                self.susp_apply_lift(lift, travel);
                // 0x49C223…0x49C23B
                if self.cos_tilt > 0.9 {
                    self.airborne_count = 0;
                }
                // `car+0x430` is not written here — the original stores the closing speed in the
                // dead `car+0xAD0`; the event is [`Self::landing_sound`]
                self.velocity.y = 0.4 * SURFACE_BOUNCE[surf][1] * closing + dh;
                self.clamp_ang_vel();
            }
        } else if self.body_height < 0.005 {
            // resting / soft landing: follow the ground
            let old = self.body_height;
            self.position.y -= old;
            self.body_height = 0.0;
            // 0x49C2B1…0x49C2C4
            if self.cos_tilt > 0.86 {
                self.airborne_count = 0;
            }
            self.height_marker = 0.0;
            self.velocity.y = if vy <= 0.0 || dh <= 0.0 { dh } else { vy.max(dh) };
            self.susp_apply_lift(-old, travel);
        }
        // the 8 m ceiling rule; the enclosure test 0x473330 walks the whole quadtree cell, so no depth limit ([`TriangleGrid::overhead_word`])
        if self.velocity.y > 0.0
            && self.position.y - q.y > 8.0
            && grid.overhead_word(self.position) != 0
        {
            self.velocity.y = -self.velocity.y;
        }
        // `car+0x348` (0x49C14F…0x49C341, 0x5328D0)
        self.travel_dir = if self.velocity == Vec3::ZERO { self.orientation.row(2) } else { normalize_x87(self.velocity) };
    }

    /// `flags & 1`, the human-driven car — in this port's fields, one that is neither AI-driven,
    /// traffic nor a smackable (the port keeps no flags word).
    pub fn is_human(&self) -> bool {
        !self.ai_driven && !self.is_traffic && !self.smackable
    }

    /// `PostHit` 0x493E40 (car) — read 2026-09-25, CONFIRMED: after a wall (0x494351) or a solid
    /// prop (0x498588) hit, `vel *= 0.998` (`0x3F7F7CEE`, 0x493E4D), the body-frame velocity
    /// `car+0xD58…+0xD60` from the body rows `car+0x364…` (0x493E5A…0x493E8D), the speed estimate
    /// `car+0x35C` (the port works it out where it is read), and **for the human**
    /// (`car+0x52C & 4`, 0x493EF1 — the human's flags 0x105 carry it, an opponent's 0x10B does not)
    /// 0x493DD0 ([`Self::landing_reset`]). *(Corrected 2026-09-25: the notes had "AI cars call
    /// 0x493DD0".)*
    pub(super) fn post_hit(&mut self) {
        self.velocity *= 0.998;
        self.speed_est = self.horizontal_speed();
        // 0x493E5A…0x493E8D: `car+0xD58…0xD60` = three dots 0x532910 of the velocity with the body rows, one `fstp` each
        let m = self.orientation;
        self.v_local = x87::dot_rows_x87(self.velocity, m);
        if self.is_human() {
            self.landing_reset();
        }
    }

    /// 0x493DD0 (car) — read 2026-09-25, CONFIRMED: the body-frame velocity `car+0xD58` /
    /// `+0xD60` from the physics frame rows `car+0x490` / `+0x4A8` (0x493DD6…0x493DFC; the `|vz|`
    /// it works out goes nowhere), the slip tangent `car+0xDC0 = 0`, every wheel's slip fraction
    /// `wheel+0xB8 = 0` (`car+0x870 + 0xC4·i`) and the wheelspin state `car+0xDB8 = 0`
    /// (0x493E1A…0x493E37). Callers: `Car_ground`'s hard landing for the human (0x49C1CE),
    /// [`Self::post_hit`] for the human (0x493EF6) and the crash counter 0x40F740 (0x40F8DB) —
    /// the last not wired: it runs for the human only when the impact `car+0x430` is non-zero, no
    /// other car is recorded (`car+0x434 == 0`) and the impact is above `[0x5B2730]` =
    /// **6553600.0** (0x40F891…0x40F8DB), which no hit in the game reaches.
    pub fn landing_reset(&mut self) {
        let f = self.frame;
        // 0x493DE4 / 0x493DF7: the dots 0x532910 with the physics frame rows `car+0x490` / `+0x4A8`, one store each
        self.v_local.x = dot_x87(self.velocity, f.row(0));
        self.v_local.z = dot_x87(self.velocity, f.row(2));
        self.slip_tangent = 0.0;
        // `car+0x870 + 0xC4·i` is `wheel+0xB8`, the slip fraction (wheel blocks from
        // `car+0x7B8`, 0x49F8F7) — not the airborne flag `wheel+0x84` (`car+0x83C`, 0x49F186).
        // *(Corrected 2026-09-26: the port cleared the airborne flags and set `contact`, so the
        // next step saw both axles on the ground after a hard landing or a wall hit.)*
        for w in &mut self.wheels {
            w.slip = 0.0;
        }
        self.rear_spin = false;
    }

    /// `Susp_update` 0x499A70 + `Car_ground` 0x49BD40 (CONFIRMED, `RE/notes/suspension-collision.md` §3–4).
    /// Wheel reference points (tyre bottoms) probe the ground; pitch/roll rates are driven by the
    /// front/rear and left/right contact height differences; the body follows the contact plane.
    pub(super) fn ground_contact(&mut self, grid: &TriangleGrid, specs: &CarSpecs) {
        let h = self.susp_update(grid, specs, false);
        let up = self.orientation.row(1);
        self.car_ground_rest(h, up, grid, specs, GroundRate { rate_hz: 32.0, n_ticks: 1 }, true);
    }

    /// `Car_ground` 0x49BD40 for a car whose `car+0xE20` it is but which is not a racer — a cop
    /// (`nfs_game::police`): the same `Susp_update` 0x499A70 (only `car+0x52C & 0x80` forks, at
    /// 0x49BD9C) and the same arms, at the rate the LOD gate hands it — `(rate_hz, n_ticks)` from
    /// [`ground_due`], the racers' (32, 1) otherwise. The caller has tracked [`Self::tracker`]
    /// (0x49AF70, priority 6) and set the AI's `car+0xD4C…` / `car+0xD40` ([`Self::accel_local`],
    /// [`Self::accel_world`]) and `car+0xD58…` ([`Self::v_local`]) from its drive.
    ///
    /// `police` is `car+0x52C & 0x20`, set only on a cop (0x40F3C9…0x40F3F3, `traffic.md` §7):
    /// `Susp_update` gives such a car its own dive / roll filters (0x49A4CD, 0x49A61E).
    pub fn ai_ground_step(&mut self, grid: &TriangleGrid, specs: &CarSpecs, rate_hz: f32, n_ticks: i32, police: bool) {
        let h = self.susp_update(grid, specs, police);
        let up = self.orientation.row(1);
        self.car_ground_rest(h, up, grid, specs, GroundRate { rate_hz, n_ticks }, false);
    }

    /// `Susp_update` 0x499A70 (car, &normalOut) → the ground height `(Σc/4).y`
    /// (`RE/notes/suspension-collision.md` §3): the four wheel probes, the compression, the
    /// suspension vectors, the ground normal ([`Self::ground_normal`]), the pitch / roll rates,
    /// `car+0x418` and `BodyHeight` 0x49A900 into `car+0x424` / `+0x428`. The named steps run in
    /// the binary's order; correction history in `RE/notes/physics-history.md` §2.
    pub(super) fn susp_update(&mut self, grid: &TriangleGrid, specs: &CarSpecs, police: bool) -> f32 {
        self.susp_update_from(grid, specs, police, self.position)
    }

    /// [`Self::susp_update`] with the world collision points `car+0x1DC + 12i` taken from `origin`
    /// instead of the body's position. `Susp_update` 0x499A70 reads the stored points (0x499AD4…0x499B13),
    /// which 0x49AE30 fills from `car+0x330` — the caller, and this call's own tail (0x49A8CA) after the
    /// two-wheel shift — so `Car_placeAtSlice`'s second call (0x49B4C2), after the body was dropped by
    /// `BodyHeight` (0x49B4AA…0x49B4BC), still probes from the height the first one left (live: a traffic
    /// car placed 1.08 m below the road, `REFERENCE-2026-10-22-PA-TRAFFIC2.md`; the second pass leaves every
    /// wheel's `+0x58` as the first wrote it and shifts nothing), shifted with it when it shifted.
    pub(super) fn susp_update_from(&mut self, grid: &TriangleGrid, specs: &CarSpecs, police: bool, origin: Vec3) -> f32 {
        let m = self.orientation; // rows = body axes in world space
        let mt = m.transpose();
        let up = m.row(1);
        let s_sign = if self.cos_tilt > 0.0 { 1.0 } else { -1.0 };
        // (the stored points are refreshed by this call's tail, 0x49A8CA: the old rows are used once)
        let point_rows = self.point_rows.take();
        let body = SuspFrame { m, mt, up, s_sign, origin, point_mt: point_rows.map_or(mt, |r| r.transpose()) };
        let mut contacts = [Vec3::ZERO; 4];
        let mut susp_y = [0f32; 4];
        let mut n_air = 0;
        let mut heights = [0f32; 4];
        let probes = self.probe_points();
        for (i, &body_pt) in probes.iter().enumerate() {
            let s = self.wheel_probe(i, body_pt, &body, grid, specs);
            heights[i] = s.height;
            contacts[i] = s.contact;
            susp_y[i] = s.susp_y;
            if s.hangs {
                n_air += 1;
            }
        }
        let h = (heights[0] + heights[1] + heights[2] + heights[3]) * 0.25;
        let n = self.susp_ground_normal(&contacts, &mut n_air);
        self.susp_pitch_roll(specs, police, &body, &susp_y, n_air);
        // body height above the contact plane: `BodyHeight` 0x49A900 on Susp_update's normal and
        // `Σc/4` (0x49A8CF…0x49A8DD), over the body points (`Self::body_height_on`)
        let centre = (contacts[0] + contacts[1] + contacts[2] + contacts[3]) * 0.25;
        // 0x49A8CA…: `Susp_update` itself calls 0x49AE30 before `BodyHeight` — after the two-wheel shift — so a network car's stored
        // points (read by its next apply's probes, `Vehicle::net_reseat`) are where this call left the body, whoever called it: the
        // car's own `Car_ground` on the even tick as much as the apply (5 cm of probe offset on the even ticks, RE/notes/REFERENCE-2026-10-24-PA-DEADRECK2.md)
        if self.net_car {
            self.refresh_net_points();
        }
        self.body_height_on(n, centre);
        self.height_marker = if self.body_height > 0.05 { self.body_height } else { 0.0 };
        h
    }

    /// One pass of `Susp_update`'s wheel loop (0x499AD4…0x49A1AC) for wheel `i` at body point
    /// `body_pt`: the probe, the surface, the ground height, the compression and the suspension
    /// vector's `y`.
    fn wheel_probe(&mut self, i: usize, body_pt: Vec3, body: &SuspFrame, grid: &TriangleGrid, specs: &CarSpecs) -> WheelSample {
        let SuspFrame { m, mt: _, up, s_sign, origin, point_mt: _ } = *body;
        // the world collision point `car+0x1DC + 12i` (0x49AE30: `pos + Σ p_k·M[k]`) of body
        // point i, which 0x49ABC0 left as wheel i's ground reference (0x499AD4…0x499B13)
        // `0x49AE66…0x49AEA6`: `f32(dot(p, row_i) + pos_i)`, the dot 0x532910 and the `fadd` of the position both in the register
        let pm = body.point_mt;
        let world_pt = Vec3::new(
            (dot_x87_wide(body_pt, pm.row(0)) + f64::from(origin.x)) as f32,
            (dot_x87_wide(body_pt, pm.row(1)) + f64::from(origin.y)) as f32,
            (dot_x87_wide(body_pt, pm.row(2)) + f64::from(origin.z)) as f32,
        );
        // 0x499AFB…0x499B10: `fld specs[0x120]; fmul [car+0x374]; fadd [point.y]; fstp` — one rounding
        let probe = Vec3::new(world_pt.x, (f64::from(specs.probe_offset) * f64::from(up.y) + f64::from(world_pt.y)) as f32, world_pt.z);
        // the wheel's tracker (0x499B64 `updateZone(probe, 1)`); its zone word — 0 with no
        // patch — is the wheel's surface `wheel+0x8C` on **both** branches (0x499B86…0x499BA7,
        // `RALLY` turning nibbles 1 and 10 into 2)
        self.wheels[i].tracker.update_zone(grid, probe);
        let nibble = (self.wheels[i].tracker.word & 0xF) as usize;
        let zone = if rally_reads_as_two(nibble, self.rally) { 2 } else { self.wheels[i].tracker.word & 0xFFFF };
        self.wheels[i].zone = zone;
        self.wheels[i].surface = (zone & 0xF) as usize;
        // 0x494480: no surface nibble ⇒ 1; the patch plane more than 4 m from the body's
        // `car+0x334` ⇒ 2 (0x4944CB…0x4944F0, `[0x5B2404]`); else 0, the patch branch
        let patch_h = if nibble == 0 {
            None
        } else {
            self.wheels[i].tracker.patch_height(probe.x, probe.z).filter(|h| (h - self.position.y).abs() <= 4.0)
        };
        let h_i = match patch_h {
            Some(h) => {
                // road roughness (0x499730), added on the patch branch only; its speed is
                // `car+0x35C` ([`Self::speed_est`]) — history: `physics-history.md` §2.1
                let mut h = (f64::from(h) + self.roughness(i)) as f32;
                // the front wheels' wobble from suspension damage (0x499C8B…0x499CC1):
                // `SuspDamage(car)·sin(6.28318·(0.5·i + wheel+0x88))·(1/1500)` — 0x493BC0,
                // `[0x5B23F0]` 0.5, `[0x5B4A08]` 6.28318, the double `[0x5B4A00]` 1/1500
                if i < 2 {
                    // the original's constant is 6.28318, not TAU. The whole wobble is one register chain (0x499C95…0x499CC1):
                    // `wear` (0x493BC0's `st0`), `(0.5·i + rot) · [0x5B4A08]` unrounded into `fsin`, `· wear`, `· 1/1500`, `+ h`, one `fstp`
                    let arg = (0.5 * i as f64 + f64::from(self.wheels[i].rotation)) * f64::from(x87::RAD_PER_TURN_F32);
                    // PORT-DEVIATION D1 (RE/notes/PORT-DEVIATIONS.md): the inline x87 `fsin` (0x499CB3) in portable arithmetic;
                    // `fmulp` rounds `wear · fsin` to 53 bits (0x499CB5)
                    h = (f64::from(h) + nfs_math::portable::x87::fsin(arg).fmul(self.suspension_wear_wide(specs)) * (1.0 / 1500.0)) as f32;
                }
                h
            }
            // no usable patch: the kept plane `car+0x3E8` / `car+0x400` (0x499BC4…0x499C2E),
            // with no roughness — the branch jumps straight to the sum at 0x499CC9
            None => self.tracker.plane_height(probe.x, probe.z),
        };
        // the plane's normal the branch used, `wheel+0x4C` (0x499D0F…0x499D12): the tracker's
        // on the patch branch, `car+0x3E8` or `(0, 1, 0)` on the fallback
        let n_i = if patch_h.is_some() { self.wheels[i].tracker.normal } else { self.tracker.fallback_normal() };
        let (vel, acc, row0) = (self.velocity, self.accel_world, m.row(0));
        let w = &mut self.wheels[i];
        let contact = Vec3::new(probe.x, h_i, probe.z);
        w.world_pos = Vec3::new(probe.x, h_i + self.ride_height, probe.z);
        // compression (feeds the wheel render height only), and the wheel's stiffness: 1.0,
        // or **1.25** when the compression is past twice its cap (0x499DD6…0x499DE7 front,
        // 0x499E14…0x499E25 rear; `stiff[4]` at `[esp+0x9C]`, 1.0 each at 0x499A81)
        // `c = (contact − probe)·M[1]`: 0x532330 → 0x56E6AA stores the difference as `f32`, the dot 0x532910 stays in the
        // register (0x499D5F…0x499D73); −0.1 when `M[1].y < 0.3` (0x499D78…0x499D90, `[0x5B25F0]` / `[0x5B2444]`)
        let c = if up.y < 0.3 { f64::from(-0.1f32) } else { dot_x87_wide(contact - probe, up) };
        let mut stiff = 1.0;
        // 0x499D15: before game tick 2 (`[0x606AC4] < 2`) the block is skipped — the
        // compression `wheel+0x68` and the render angle `wheel+0x70` are zeroed (0x499EE4…
        // 0x499EE9) and the stiffness stays 1.0 — and so for a network car (`[0x657408]` and
        // `car+0xDAC`, 0x499D22…0x499D34: `net_car`, a remote car in a positional race).
        if self.game_tick < 2 || self.net_car {
            w.compression = 0.0;
            w.render_angle = 0.0;
        } else if c > 0.0 {
            // 0x499DC8…0x499DD6 / 0x499E06…0x499E14: `cmax = (specs[0x124] − specs[0x120])·(i < 2 ? 0.9 : 0.75)` in the
            // register, `fst` to `f32` for the cap, the register's `2·cmax` for the stiffness test; `c` above the stored
            // cap takes it, else `c` itself is stored (0x499DED…0x499DFE, 0x499E2B…0x499E3C)
            let cmax = compression_cap_wide(i, specs.probe_offset, specs.bump_travel);
            if c > 2.0 * cmax {
                stiff = 1.25;
            }
            let cap = cmax as f32;
            w.compression = if c > f64::from(cap) { cap } else { c as f32 };
        } else {
            // 0x499E41…0x499E8E: the floor `specs[0x124]·(hung ? −1.65 : −1.6)` stored as `f32`; the register's `c` (or the
            // floor) plus the old compression, times 0.5, one `fstp`
            let floor = (f64::from(specs.bump_travel) * f64::from(if w.airborne { -1.65f32 } else { -1.6 })) as f32;
            let c = if c > f64::from(floor) { c } else { f64::from(floor) };
            w.compression = ((c + f64::from(w.compression)) * 0.5) as f32;
        }
        // `wheel+0x70` (0x499E91...0x499EDA): `asin(0.1·specs[0x120])`, plus `0.1·compression` only
        // when this tick's `c` was above 0 (one register chain into the `fstp`, 0x499EAC…0x499EB9), negated for wheels 1
        // and 3 (`ebp` 0x0 / 0x18 positive)
        if !(self.game_tick < 2 || self.net_car) {
            let mut arg = specs.probe_offset * 0.1;
            if c > 0.0 {
                arg = (f64::from(w.compression) * f64::from(0.1f32) + f64::from(arg)) as f32;
            }
            let a = nfs_math::portable::asin(arg as f64) as f32;
            w.render_angle = if i == 0 || i == 2 { a } else { -a };
        }
        w.height_d = h_i - probe.y;
        // 0x499F72…0x499FD4: `d = h − probe.y` stays in the register (0x499F77 `fst` only stores `wheel+0x64`), clamped there
        // against −0.30625 (`[0x5B49F4]`), and `v = d·M[k].y` is one `fstp` per component; the hang test 0x499FF8 reads that `d`
        let d_wide = (f64::from(h_i) - f64::from(probe.y)).max(f64::from(-0.30625f32));
        let v_y = s_sign * ((d_wide * f64::from(up.y)) as f32);
        let susp_y;
        let hangs;
        // the hang bound `[0x5B49F0]` is the image's 0xBE511111 (−0.20416666), 2 ulp from the f32 of −0.2041667
        if d_wide < f64::from(f32::from_bits(0xBE51_1111)) {
            w.airborne = true;
            hangs = true;
            // `.TINYCAR` keeps the whole of it (0x49A01B skips the ×0.8)
            susp_y = stiff * if self.tiny { v_y } else { v_y * 0.8 };
        } else {
            // **The lateral term** (0x49A050…0x49A1A7): with the velocity's `|x|` and `|z|`
            // both over 0.01 (`[0x5B27A8]`, `test ah,0x41; jne` skips at ≤), `u = normalize(−vx,
            // 0, −vz)`, `u' = (n_i × u) × n_i` (0x532880 twice — the ground-plane direction
            // against the motion), `k = 0.0666667·|vel·M[0]|` (`[0x5B49EC]`) when the wheel
            // hung last tick (`wheel+0x84` is read before 0x49A1AC clears it) or
            // `0.0625·|car+0xD40·M[0]|` (`[0x5B26A4]`) — positive either way, the `fchs` at
            // 0x49A11F / 0x49A163 takes the absolute value — and `(k·u')·M[1]` is added to
            // `susp.y` **after** the stiffness (0x49A1DA `fadd st(1)`). Anything else leaves the
            // 0.0 pushed at 0x499F60.
            // Extended precision (control word 0x27F, `REFERENCE-2026-10-31-VYBLIP-CHAINS.md`): 0x5328D0 normalise and 0x532880 cross
            // as in [`normalize_x87`] / [`cross_x87`]; `k` is `|0x532910(…)| · c` with the dot left in the register (0x49A108…0x49A137,
            // 0x49A144…0x49A16F) and one `fstp [esp+0x28]`; `0x532360` scales the vector by the stored `k` (f32 products); the last dot
            // 0x49A19B (`u'·k` with row 1) is not stored either — 0x49A1D0…0x49A1DC `fmul stiff; fadd st(1); fstp` rounds
            // `stiff·v_y + lat` once.
            let mut lat = 0.0f64;
            if vel.x.abs() > 0.01 && vel.z.abs() > 0.01 {
                let u = normalize_x87(Vec3::new(-vel.x, 0.0, -vel.z));
                let u2 = cross_x87(cross_x87(n_i, u), n_i);
                let k = if w.airborne {
                    (dot_x87_wide(vel, row0).abs() * f64::from(0.066_666_67f32)) as f32
                } else {
                    (dot_x87_wide(acc, row0).abs() * f64::from(0.0625f32)) as f32
                };
                lat = dot_x87_wide(u2 * k, up);
            }
            w.airborne = false;
            hangs = false;
            susp_y = (f64::from(stiff) * f64::from(v_y) + lat) as f32;
        }
        w.contact = !w.airborne;
        w.susp_y = susp_y;
        WheelSample { height: h_i, contact, susp_y, hangs }
    }

    /// `Susp_update` 0x49A36C…0x49A3CF and 0x49A8AA…0x49A8C0: the ground normal from the four contact points into
    /// [`Self::ground_normal`], `nAir = 4` for a steep one, and `car+0x418`.
    fn susp_ground_normal(&mut self, contacts: &[Vec3; 4], n_air: &mut i32) -> Vec3 {
        // ground normal from the contact points
        // 0x49A201…0x49A2BD: each component `((a + b) − (c + d)) · 0.5` in the register, one `fstp`
        let comb = |a: Vec3, b: Vec3, c: Vec3, d: Vec3| {
            let e = |a: f32, b: f32, c: f32, d: f32| (((f64::from(a) + f64::from(b)) - (f64::from(c) + f64::from(d))) * 0.5) as f32;
            Vec3::new(e(a.x, b.x, c.x, d.x), e(a.y, b.y, c.y, d.y), e(a.z, b.z, c.z, d.z))
        };
        let f = comb(contacts[1], contacts[0], contacts[3], contacts[2]);
        let r = comb(contacts[3], contacts[1], contacts[2], contacts[0]);
        // 0x49A32B…0x49A367: `0x5328D0` on `f` and `r`, `0x532880` cross, `0x5328D0` again (extended precision, `x87.rs`)
        let mut n = normalize_x87(cross_x87(normalize_x87(f), normalize_x87(r)));
        // 0x49A36C…0x49A3CF: `*normalOut` gets `N`, negated when `N.y < 0`, but the `N.y < 0.5`
        // test that sets `nAir = 4` reads the stack copy **before** the negation (`[esp+0x30]`),
        // so a normal that pointed down (a car on its roof) always counts as all four wheels
        // hanging (history: `physics-history.md` §2.2).
        let steep = n.y < 0.5;
        if n.y < 0.0 {
            n = -n;
        }
        if n.length_squared() < 0.5 {
            n = Vec3::Y;
        } else if steep {
            *n_air = 4;
        }
        self.ground_normal = n;
        // 0x49A8AA…0x49A8C0: `word car+0x418 = nAir > 1` (after `nAir = 4` for a steep normal)
        self.airborne_count = u16::from(*n_air > 1);
        n
    }

    /// `Susp_update` …0x49A8A4: the pitch / roll rate kinematics from the suspension
    /// vectors' `y`, the dive / roll filters `car+0xDC4` / `+0xDC8`, and the two-wheel shift.
    fn susp_pitch_roll(&mut self, specs: &CarSpecs, police: bool, body: &SuspFrame, susp_y: &[f32; 4], n_air: i32) {
        let SuspFrame { m, mt, .. } = *body;
        // pitch / roll rate kinematics
        if self.cos_tilt < 0.707 {
            self.dive *= 0.5;
            self.roll_lp *= 0.5;
        } else if n_air < 4 {
            // 8, or 4 for `.TINYCAR` (0x49A438…0x49A44A)
            let div = if self.tiny { 4.0 } else { 8.0 };
            // 0x49A466…0x49A488: three dot products 0x532910 of ω with the body rows `car+0x364 / +0x370 / +0x37C`
            // into `car+0xD64…+0xD6C` (pitch, yaw, roll rates in body axes); the roll dot stays on the x87 stack
            // (0x49A48D `fst`) up to its use at 0x49A6F3. Extended precision (control word 0x27F): the chains below
            // are evaluated in `f64` and stored once, `RE/notes/REFERENCE-2026-10-31-HUMAN-DRIFT.md`.
            let w_roll_wide = dot_x87_wide(self.angular_velocity, m.row(2));
            let w_body = Vec3::new(dot_x87(self.angular_velocity, m.row(0)), dot_x87(self.angular_velocity, m.row(1)), w_roll_wide as f32);
            let d = crate::x87::wide;
            // `((s2 + s3) − (s0 + s1)) / div`, which stays in the register (0x49A493…0x49A4B8)
            let p_in = ((d(susp_y[2]) + d(susp_y[3])) - (d(susp_y[0]) + d(susp_y[1]))) / d(div);
            let a_l = self.accel_local.z;
            // `.TINYCAR` takes the gain unfiltered (0x49A522…0x49A53E, 0x49A647…0x49A655)
            // A cop (`car+0x52C & 0x20`, 0x49A4CD) clamps `aL` to ±10 (`[0x5B241C]`, `[0x5B49E8]`)
            // and takes 0.125 either way (0x49A4D6…0x49A51A); `.TINYCAR` the gain unfiltered;
            // anyone else 0.125 accelerating, 0.175 braking (0x49A540…0x49A57F), plus 0.8 of the
            // old value (0x49A585). History: `physics-history.md` §2.3.
            // a network car (`car+0xDAC`, 0x49A4AB…0x49A4C8) holds `car+0xDC4` at 0 and skips the filter
            self.dive = if self.net_car {
                0.0
            } else if police {
                (d(a_l.clamp(-10.0, 10.0)) * d(specs.dive_gain) * 0.125 + d(self.dive) * d(0.8)) as f32
            } else if self.tiny {
                specs.dive_gain * a_l
            } else {
                (d(specs.dive_gain) * d(a_l) * d(if a_l > 0.0 { 0.125 } else { 0.175 }) + d(self.dive) * d(0.8)) as f32
            };
            // 0x49A599 `fsub [car+0xDC4]`, stored to `[esp+0x28]` (0x49A5AB `fst`), then the sign-first clamp
            let p = sign_clamp((p_in - d(self.dive)) as f32, specs.pitch_clamp);
            let r_in = ((d(susp_y[3]) + d(susp_y[1])) - (d(susp_y[2]) + d(susp_y[0]))) / d(div);
            // the cop's roll filter takes 0.15 (`[0x5B2638]`, 0x49A627…0x49A639), anyone else 0.25
            // a network car (`car+0xDAC`, 0x49A608 `test edx, edx`; 0x49A612 `mov [esi+0xDC8], 0; jmp 0x49A671`) holds the roll filter
            // at 0 as well — the dive's 0x49A4BE twin — and skips the filter
            self.roll_lp = if self.net_car {
                0.0
            } else if police {
                (d(specs.roll_gain) * d(self.accel_local.x) * d(0.15) + d(self.roll_lp) * d(0.8)) as f32
            } else if self.tiny {
                specs.roll_gain * self.accel_local.x
            } else {
                (d(specs.roll_gain) * d(self.accel_local.x) * d(0.25) + d(self.roll_lp) * d(0.8)) as f32
            };
            // the roll target is scaled by `1 − car+0xD7F · [0x5B49E0]` (1/1275, `0x3A4D9A67`): the
            // throttle **byte** as 0x49DD20 left it (0x49A671 `mov al, [esi+0xD7F]` / `fild`),
            // 0…254, so full throttle leaves 0.8 of it (0x49A671…0x49A693). History:
            // `physics-history.md` §2.4.
            let thr = d(self.throttle_byte as f32) * d(f32::from_bits(0x3A4D_9A67));
            let rr = sign_clamp_wide(r_in + (1.0 - thr) * d(self.roll_lp), specs.roll_clamp);
            // `fld specs[0x114]; fmul [car+0xD64]; fmul [0x5B49DC]` (0.925), then `+ p`, in that
            // order (0x49A6DC…0x49A6EB); the roll `D6C · specs[0x118] + r` (0x49A6F1…0x49A6F9) with
            // the unrounded roll dot; then `ClampAngVel`'s sibling 0x49BC80 clamps `D64` / `D68` / `D6C` to ±0.75 each
            let wp = ((d(specs.pitch_ret) * d(w_body.x) * d(0.925) + d(p)) as f32).clamp(-0.75, 0.75);
            let wr = ((d(specs.roll_ret) * w_roll_wide + rr) as f32).clamp(-0.75, 0.75);
            let wy = w_body.y.clamp(-0.75, 0.75);
            // 0x49A711…0x49A744: `0x532A00` transposes the rows, three dots (0x532910) give ω back in world axes
            let wb = Vec3::new(wp, wy, wr);
            self.angular_velocity = x87::dot_cols_x87(wb, m);
            // 0x49A756…0x49A8A4: on two wheels — some wheel hangs but not a wheel on **each** side
            // (left = wheels 0 / 2, `car+0x83C` / `+0x9C4`; right = 1 / 3, `+0x900` / `+0xA88`) —
            // the body is shifted by `Mᵀ·v/32` (`[0x5B24B8]`), `v = (−2·sin(2π·wr)·halfW,
            // −2·cos(2π·wr)·halfH, 0)` (`[0x5B2628]` = −2, 0x5327E0 / 0x5327F0 take turns, the
            // clamped roll rate `car+0xD6C`, the half extents `car+0x3A8` / `+0x3AC`), `v.y` negated
            // when the left side hangs and `wr < 0` or the right side hangs and `wr > 0`
            let left_air = self.wheels[0].airborne || self.wheels[2].airborne;
            let right_air = self.wheels[1].airborne || self.wheels[3].airborne;
            if n_air > 0 && !(left_air && right_air) {
                // PORT-DEVIATION D1 (RE/notes/PORT-DEVIATIONS.md): the x87 `fsin` / `fcos` of 0x5327E0 / 0x5327F0 (0x49A7AB / 0x49A7C7)
                // in portable arithmetic: the register value times the half extent rounded to 53 bits (0x49A7B0 / 0x49A7CC), times
                // −2 (exact), one `fstp` each (0x49A7C3 / 0x49A7E5)
                let (s, c) = crate::x87::sin_cos_turns_reg(wr);
                let mut v = Vec3::new(
                    (s.fmul(f64::from(self.half_extents.x)) * -2.0) as f32,
                    (c.fmul(f64::from(self.half_extents.y)) * -2.0) as f32,
                    0.0,
                );
                if (left_air && wr < 0.0) || (right_air && wr > 0.0) {
                    v.y = -v.y;
                }
                // 0x49A81F…0x49A8A4: three dots with the transposed rows (0x532910); the first two stored, the third left in
                // the register; each `· [0x5B24B8]` (1/32) `+ pos` one chain into the `fstp`
                let (d0, d1, d2) = (dot_x87(v, mt.row(0)), dot_x87(v, mt.row(1)), dot_x87_wide(v, mt.row(2)));
                let k = f64::from(1.0f32 / 32.0);
                self.position = Vec3::new(
                    (f64::from(d0) * k + f64::from(self.position.x)) as f32,
                    (f64::from(d1) * k + f64::from(self.position.y)) as f32,
                    (d2 * k + f64::from(self.position.z)) as f32,
                );
            }
        }
    }

    /// The physics frame `car+0x490`, 0x49BA30(car, &N, cosTilt) — read to the instruction
    /// 2026-09-26. Row 1 is always the normal `N`. A car that is **not** a racer
    /// (`car+0x52C & 1` clear, 0x49BA37) with `cosTilt > 0.9` (0x49BA44…0x49BA4F) keeps the
    /// body's rows 0 and 2 as they are. Otherwise the frame is orthonormalised: with
    /// `cosTilt < 0.5` and `|M[0]·N| > 0.5` (0x49BAC5…0x49BB2C) `x = N × M[2]`, `z = x × N`
    /// (0x49BB2E…0x49BB59), else `z = M[0] × N`, `x = N × z` (0x49BB65…0x49BB90), each
    /// normalised (0x5328D0; `0x532880(a, b)` is `a × b`, 0x56E8F5). *(Corrected 2026-09-26:
    /// the port kept the body rows for every car above 0.9, racers included, and below it
    /// took `x = M[2] × N` — the negated lateral axis — and `z = N × x`.)*
    /// It runs for every body `Car_ground` 0x49BD40 steps, the smackables included (0x49BE4E is past the `& 0x80` fork).
    pub(crate) fn physics_frame(&mut self, racer: bool) {
        let n = self.ground_normal;
        let (m0, m2) = (self.orientation.row(0), self.orientation.row(2));
        let cos = self.cos_tilt;
        let (x, z) = if !racer && cos > 0.9 {
            (m0, m2)
        } else if cos < 0.5 && dot_x87(m0, n).abs() > 0.5 {
            // 0x49BB2E…0x49BB5E: 0x532880 cross (0x56E8F5, one rounding per component) and 0x5328D0 normalise
            let x = normalize_x87(cross_x87(n, m2));
            (x, normalize_x87(cross_x87(x, n)))
        } else {
            let z = normalize_x87(cross_x87(m0, n));
            (normalize_x87(cross_x87(n, z)), z)
        };
        self.frame = Mat3::from_cols(x, n, z).transpose();
    }

    /// `Car_ground` 0x49BD40 after its `Susp_update` call, `h` that call's height, `rate_hz` /
    /// `n_ticks` the LOD gate's answer ([`ground_due`]).
    /// `racer` is `car+0x52C & 1`, set on the human (0x105) and the opponents (0x10B) and on no
    /// cop, traffic car or smackable — in this port, a car stepped by [`Self::step32`].
    fn car_ground_rest(&mut self, h: f32, up: Vec3, grid: &TriangleGrid, specs: &CarSpecs, rate: GroundRate, racer: bool) {
        let GroundRate { rate_hz, n_ticks } = rate;
        // ---- Car_ground 0x49BD40 from 0x49BDBD on (`RE/notes/suspension-collision.md` §4.2) ----
        // `Lod_shouldUpdate` 0x414B10 hands a racer the full rate: 0x417190 leaves `car+0x78` 0
        // for the human (`flags & 1`, 0x4171A5) and the octagonal distance to the nearest racer
        // `0x5E8E2C[]` for anyone else, which for a racer is itself (0); the player also has the
        // force flag `car+0x10B8` (0x406E7F). Every racer therefore runs at `rateHz = 32`,
        // `nTicks = 1` (0x5CC700 / 0x5CC71C at index 6); a cop takes the gate's answer.
        // 0x49BDC5…0x49BDFA: `fld h; fsub [car+0x41C]; fimul rate` in the register, one rounding at the `fstp`
        let dh = ((f64::from(h) - f64::from(self.ground_h)) * f64::from(rate_hz)) as f32;
        self.ground_h = h;
        // `car+0x2C & 0xF`, the car tracker's zone word (0x49BF96, 0x49C244)
        let surf = (self.tracker.word & 15) as usize;
        // 0x49BE15…0x49BE20: `car+0x3A0 = 0x532910(row1, N)` (the dot rounds once at the `fstp`)
        self.cos_tilt = dot_x87(self.ground_normal, up);
        // the tilted arm's `BodyGroundCollide` takes the car tracker's normal (0x474420,
        // 0x49BFB3) and the patch centre `car+0x400` (0x49BF77); the ceiling rule `car+0x404`
        let (tn, tq) = (self.tracker.normal, self.tracker.plane_point);
        // the physics frame 0x49BA30 comes before the arms (0x49BE4E), so 0x493DD0 reads it
        self.physics_frame(racer);
        self.car_ground_body(GroundContact { dh, n: tn, q: tq, surf }, specs.mass, Some((specs.probe_offset, specs.bump_travel)), grid, n_ticks, racer);
    }
}

/// `Susp_update`'s body frame for one call: the orientation `M` (rows = body axes in world
/// space), its transpose, `M[1]` and the sign of `cosTilt`.
#[derive(Clone, Copy)]
struct SuspFrame {
    m: Mat3,
    mt: Mat3,
    up: Vec3,
    s_sign: f32,
    /// where the world collision points were taken from (see [`Vehicle::susp_update_from`])
    origin: Vec3,
    /// the transposed rows the stored points were built with ([`Vehicle::point_rows`]; `mt` normally)
    point_mt: Mat3,
}

/// What one wheel's pass of `Susp_update` hands back: its ground height, its contact point, its
/// suspension vector's `y`, and whether it hangs (counted into `nAir`).
struct WheelSample {
    height: f32,
    contact: Vec3,
    susp_y: f32,
    hangs: bool,
}

/// A wheel's compression cap `(specs[0x124] − specs[0x120]) · (i < 2 ? 0.9 : 0.75)` in the register (the `f32` 0.9 / 0.75):
/// `Susp_update` 0x499DC8…0x499DD6 (front) / 0x499E06…0x499E14 (rear) and the lift 0x49AF14…0x49AF24.
fn compression_cap_wide(i: usize, probe: f32, bump: f32) -> f64 {
    (f64::from(bump) - f64::from(probe)) * f64::from(if i < 2 { 0.9f32 } else { 0.75 })
}
