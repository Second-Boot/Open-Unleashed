//! The camera slot's updates, one method a view: each moves `App::camera` (and the slot's own state) by one game tick.

use crate::*;

use super::build::ceiling_at;
use nfs_game::camera::view as view_id;

/// No trackside camera within this distance (m) of the car (TVCam / DirectorsCam before any trigger): the fallback view behind the
/// car, this far back, this high, aimed this high above it. APPROXIMATION (the port's stand-in: no original counterpart read).
const TV_REACH: f32 = 400.0;
const TV_FALLBACK_BACK: f32 = 7.5;
const TV_FALLBACK_UP: f32 = 2.3;
const TV_FALLBACK_AIM: f32 = 0.9;

/// The updates a new view glides in for, SetSlotView's count (0x465848).
const SETTLE_UPDATES: u8 = 0x32;
/// The follow's rate in y of the chase and heli cameras.
const CHASE_FOLLOW_Y: f32 = 0.05;
/// The shortest offset of the chase cameras (`[0x5B3F58]`) and of the heli's (`[0x5B37B0]`).
const CHASE_MIN_LENGTH: f32 = 4.94;
const HELI_MIN_LENGTH: f32 = 6.32;
/// What the aim adds to the forward's y before normalising: the tail cameras (`[0x5B3F84]`), the others (`[0x5B261C]`).
const AIM_LIFT_TAIL: f32 = 0.325;
const AIM_LIFT: f32 = 0.4;

/// What one update of the slot reads.
#[derive(Clone, Copy)]
pub(super) struct SlotUpdate {
    pub(super) view: u16,
    /// the view's table offset
    pub(super) off: Vec3,
    /// 1, or 0 on a frame between two ticks (the body runs once with no step)
    pub(super) steps: u32,
    pub(super) car_pos: Vec3,
    pub(super) car_rot: Quat,
    pub(super) rear_view: bool,
    /// the chosen camera is a trackside one, whatever view its element set
    pub(super) tv_mode: bool,
    pub(super) ws: bool,
    /// the look-around's turn, and whether looking left or right is held (0x461A90 / 0x461A9D)
    pub(super) look: Quat,
    pub(super) rigid: bool,
    /// SetSlotView ran again on the same view this pass
    pub(super) slot_entered: bool,
    /// the first update after SetSlotView
    pub(super) fresh: bool,
}

/// What an update leaves besides the camera itself.
#[derive(Clone, Copy, Default)]
pub(super) struct SlotOut {
    /// the follower's offset from the car (exact state, not eye - car)
    pub(super) follow_off: Option<Vec3>,
    /// the update set the aim bit
    pub(super) aimed: bool,
    /// the near plane, when 0x462B80 has zoomed
    pub(super) near: Option<f32>,
}

/// The vertical angle of the slot's half-angle `half`.
pub(super) fn slot_fov(half: f32, ws: bool, view: u16) -> f32 {
    nfs_game::camera::fov_y_window(nfs_game::camera::half_angle(half, ws, view))
}

impl App {
    /// The lower of the two ceiling tests 0x461370 on the height `y` over the car: at the car, and at the slot's old eye (before the
    /// first update, at `car + off`).
    fn under_ceiling(&self, car_pos: Vec3, off: Vec3, y: f32) -> f32 {
        let Some(w) = self.world.as_ref() else { return y };
        let old_eye = self.cam.slot_eye.unwrap_or(car_pos + off);
        ceiling_at(w, car_pos, car_pos, y).min(ceiling_at(w, old_eye, car_pos, y))
    }

    /// **The roll-over camera** (dispatcher 0x463C9E…0x463D2A): for a slot whose flags carry
    /// `+0xC0 & 0x40` — the table's 0x20, views 2…0x0A — the view's own update is replaced by
    /// **0x461590** while the car's `car+0x3A0` (the ground normal · its up) is below
    /// `[0x5B23F0]` 0.5 (`test ah, 1`: C0, strictly below). On the first such update (`+0xC2`
    /// 0) the side is latched in `+0xC3` bit 0: the slot matrix's forward row `+0x94` · the
    /// slice forward `car+0x3D0` < 0 (0x463CC6…0x463CFB); `+0xC2` is set to 100 on every
    /// tilted update, so it is only cleared — and the side read again — once the car is
    /// upright (0x463D03). 0x461590: the offset (0, 3, −10), or (0, 3, +10) with the bit, is
    /// turned by the **slice's** axes `car+0x3B8` (lateral, up, forward rows, 0x46160C); its y
    /// the lower of the two ceiling tests at the car and the old eye (0x461632…0x461669); the
    /// slot offset `+0x08` moves toward it by `[0x5B3F50]` 0.02 on every axis (0x46166D…
    /// 0x4616C7), eye = car + offset, and the slot flags become `+0xC0 & ~4 | 0x7A`
    /// (0x46171F…0x46172C): aimed with the lift (0.325 for views 2…4, else 0.4, 0x464EAF…
    /// 0x464ED0), pushed and clamped. The dispatcher sets `+0xC0` bit 0 so the next normal
    /// update reloads the view's flags (0x463D22…0x463D59); the offset carries over.
    pub(super) fn rollover_offset(&mut self, view: u16, cam_car: Option<CamTick>, prev_fwd: Vec3) -> Option<Vec3> {
        if matches!(view, view_id::TAIL_0..=view_id::CIRCLE)
            && let (Some(v), Some(t)) = (cam_car, self.slices.as_ref())
            && let Some(sl) = t.slices.get(v.slice)
        {
            if v.cos_tilt < 0.5 {
                let side = *self.cam.flip_side.get_or_insert(prev_fwd.dot(sl.forward) < 0.0);
                Some(sl.up * 3.0 + sl.forward * if side { 10.0 } else { -10.0 })
            } else {
                self.cam.flip_side = None;
                None
            }
        } else {
            None
        }
    }

    /// The roll-over camera's update 0x461590 toward the offset `a` ([`Self::rollover_offset`]).
    pub(super) fn rollover_update(&mut self, u: &SlotUpdate, mut a: Vec3) -> SlotOut {
        let SlotUpdate { view, steps, car_pos, .. } = *u;
        a.y = self.under_ceiling(car_pos, a, a.y);
        let mut cur = self.cam.chase_offset.map_or(a, |(o, _)| o);
        for _ in 0..steps {
            cur += (a - cur) * 0.02;
        }
        self.cam.chase_offset = Some((cur, view));
        self.camera.position = car_pos + cur;
        self.camera.target = car_pos + Vec3::Y * 4.0 * if view <= view_id::TAIL_2 { AIM_LIFT_TAIL } else { AIM_LIFT };
        SlotOut { follow_off: Some(cur), aimed: true, ..SlotOut::default() }
    }

    /// The views that look back down the car, 0x4618B0.
    pub(super) fn half_turned_update(&mut self, u: &SlotUpdate) -> SlotOut {
        let SlotUpdate { view, off, car_pos, car_rot, .. } = *u;
        let fwd = car_rot * Vec3::Z;
        // **0x4618B0** (`ShotgunCam2` / `ShotgunCam3` / `ReverseCam1`, dispatch 0x464005): the eye is
        // the car plus its matrix times the table offset, whose y is the lower of the two ceiling
        // tests at the car and the old eye (0x461903…0x461964); the slot's offset is that; the
        // slot matrix is the car's with its right and forward rows negated — a half turn about
        // its up (0x4619BD…0x461A1E). SetSlotView puts the table's flag bits one place up in
        // `+0xC0` (0x4658C0…0x465965), so the aim bit 0x08 is the table's 0x04: view 8 (0x3C) is
        // aimed at the car's origin with the world's up by 0x464BF0; 9 (0x38) and 0x0F (0x12)
        // keep the half-turned matrix and look back down the car.
        let mut a = car_rot * off;
        a.y = self.under_ceiling(car_pos, a, a.y);
        self.camera.position = car_pos + a;
        // the slot's offset `+0x08` is that same `A` (0x4619B1…0x4619BA)
        self.cam.chase_offset = Some((a, view));
        if view != view_id::SHOTGUN_2 {
            self.camera.target = self.camera.position - fwd * 20.0;
            self.camera.up = car_rot * Vec3::Y;
        } else {
            self.camera.target = car_pos;
        }
        SlotOut::default()
    }

    /// The chase and heli cameras' update, 0x461E80 / 0x4623D0.
    pub(super) fn chase_update(&mut self, u: &SlotUpdate, v: CamTick) -> SlotOut {
        let SlotUpdate { view, off, steps, car_pos, car_rot, rear_view, slot_entered, .. } = *u;
        let mut follow_off = None;
        // **The chase cameras 0x461E80** (views 2 / 3 / 4 with argument 0 / 1 / 2, race-logic §11.2):
        // the view's offset less the car's half length, lifted on a slope by the height difference
        // of the slices three behind and three ahead, turned by the car's matrix; the slot's offset
        // follows it by `k` in x and z and 0.05 in y, is kept at least 4.94 long, and the eye is the
        // car plus it, aimed above the car's centre (`aim_lift` below). The build's pushes, which
        // `+0xC0` bit 0x10 (the table's 0x08, set in 0x2D) turns on at 0x4651E4, follow the
        // view branches below.
        // the heli cameras 5 / 6 / 7 run **0x4623D0** with arguments 0 / 1 / 2, the same routine
        // but for: no half-length, the offset pulled back by `min(speed·[0x5B3F6C] 0.05, 2.0)`
        // (0x46256F…0x4625F6), the slope term halved (`[0x5B23F0]`) and clamped [0.25, 1.25] /
        // [−0.75, 3.0], and a 6.32 minimum length in place of 4.94
        let heli = view >= view_id::HELI_0;
        let arg = if heli { view - view_id::HELI_0 } else { view - view_id::TAIL_0 };
        // the heli alone: while a replay plays (`[0x5E99F4] >= 2`, playing or run out) the rate
        // is 0.01 whatever the argument (0x462538…0x462541); the chase has no such line
        let replay_heli = heli && self.playback_running();
        let table_off = off;
        let (slices, race_backwards) = (self.slices.as_ref(), self.backwards);
        // what one update reads of its tick's car: the offset before the slope lift, the
        // lift, the follow rate `k`
        let per_tick = |v_local: Vec3, half_z: f32, slice: usize, wrong: bool| -> (Vec3, f32, f32) {
            let (a, b) = (v_local.z.abs(), v_local.x.abs());
            let speed = a.max(b) + 0.25 * a.min(b);
            let mut off = off;
            if heli {
                off.z -= (speed * 0.05).min(2.0);
            } else {
                off.z -= half_z;
            }
            let lift = match (arg, slices) {
                (1 | 2, Some(t)) if !t.slices.is_empty() => {
                    // the step is +3 when wrong-way XOR REVERSE, else −3 (0x461EE2…0x461EFC)
                    let step: i32 = if wrong != race_backwards { 3 } else { -3 };
                    let y = |d: i32| t.slices[t.add_graph(slice, d, None)].centre.y;
                    let dy = y(step) - y(-step);
                    match (heli, arg) {
                        (false, 1) => (dy * (1.0f32 / 3.0)).clamp(0.25, 1.0),
                        (false, _) => (dy * (1.0f32 / 3.0)).clamp(-0.25, 2.0),
                        (true, 1) => (dy * 0.5).clamp(0.25, 1.25),
                        (true, _) => (dy * 0.5).clamp(-0.75, 3.0),
                    }
                }
                _ => 0.0,
            };
            // the follow rate: 0.1 for views 2 / 5; else `clamp((max + ¼ min of |v_long|, |v_lat|) / 900,
            // 0.02, 0.1 or 0.05)` (0x461F7D…0x462008)
            let k = if replay_heli {
                0.01
            } else {
                match arg {
                    0 => 0.1,
                    1 => (speed * (1.0 / 900.0)).clamp(0.02, 0.1),
                    _ => (speed * (1.0 / 900.0)).clamp(0.02, 0.05),
                }
            };
            (off, lift, k)
        };
        // ENHANCEMENT E48: the lift's side kept while the car's heading is near its slice's perpendicular
        // (`camera::steady_slope_wrong`); camera state only. Off: the original's bit, and no state is kept.
        let wrong = match slices.and_then(|t| t.slices.get(v.slice)) {
            Some(sl) if arg != 0 && self.enh.is_on(nfs_renderer::E48) => {
                let along = (v.rot * Vec3::Z).dot(sl.forward);
                let w = steady_slope_wrong(self.cam.slope_wrong, v.wrong_way, along);
                if w != v.wrong_way {
                    tracing::trace!(tick = v.tick, along, wrong = v.wrong_way, "slope side held (ENHANCEMENT E48)");
                }
                self.cam.slope_wrong = Some(w);
                w
            }
            _ => {
                self.cam.slope_wrong = None;
                v.wrong_way
            }
        };
        let (mut off, lift, k) = per_tick(v.v_local, v.half_z, v.slice, wrong);
        // look-back (bit 0x13) first snaps the slot's offset `+0x08` to the car-turned offset —
        // the chase one with the half length taken off (0x46200C…0x46202A), the heli one the
        // table's (0x462549…0x462567) — so the follow restarts from there on release
        let snap = car_rot * if heli { table_off } else { off };
        // the aim 0x464BF0: forward `(car − eye)·0.25` plus, with `+0xC0` bit 0x02 (the table's
        // 0x01, set in 0x2D), 0.325 (views 2…4, `[0x5B3F84]`) or 0.4 (`[0x5B261C]`) on y before
        // normalising (0x464E6B…0x464ED3): aimed 1.3 / 1.6 above the car's origin
        let aim_lift = Vec3::Y * 4.0 * if heli { AIM_LIFT } else { AIM_LIFT_TAIL };
        off.y += lift;
        let target = car_rot * off;
        // both branches seed 0x461370 at the car and at the slot's old eye with the offset's y
        // and keep the lower answer (0x462280 / 0x462292 then 0x462297…0x4622B7; the rigid
        // branch 0x4621BB / 0x4621CD)
        // SetSlotView (0x465848…0x46588C) resets the settle count but not the offset `+0x08`, so a
        // new view starts from where the last one left the eye and glides in at 0.1 for 0x32 updates
        let mut cur = match self.cam.chase_offset {
            Some((o, v0)) if v0 == view && !slot_entered => o,
            Some((o, _)) => {
                self.cam.chase_settle = SETTLE_UPDATES;
                o
            }
            None => {
                self.cam.chase_settle = SETTLE_UPDATES;
                target
            }
        };
        if rear_view {
            // **the rigid branch** 0x462136…0x462235 (heli 0x4626F1…0x4627F0): the eye is the car
            // plus the car-turned offset with its z negated — ahead of the car — aimed back at its
            // centre, and the update returns before the follow; the eye's y is the lower of the
            // two ceiling tests
            self.cam.chase_offset = Some((snap, view));
            let mut a = car_rot * Vec3::new(off.x, off.y, -off.z);
            a.y = self.under_ceiling(car_pos, target, a.y);
            self.camera.position = car_pos + a;
            self.camera.target = car_pos + aim_lift;
            self.camera.up = Vec3::Y;
        } else {
            // this update's own tick (the body runs once per tick, `steps` is 0 or 1
            // here); the ceiling test's old eye is the eye the update before left (0x461370 seeds).
            let mut tgt = target;
            tgt.y = self.under_ceiling(car_pos, target, tgt.y);
            for _ in 0..steps {
                let (k, ky) = if self.cam.chase_settle > 0 {
                    self.cam.chase_settle -= 1;
                    (0.1, 0.1)
                } else {
                    (k, CHASE_FOLLOW_Y)
                };
                cur.x += (tgt.x - cur.x) * k;
                cur.y += (tgt.y - cur.y) * ky;
                cur.z += (tgt.z - cur.z) * k;
                // unless the settle count is still running, an offset shorter than the minimum
                // is stretched to it (0x532B20 / 0x532360): `[0x5B3F58]` 4.94 for the chase
                // (0x462345…0x46236F), `[0x5B37B0]` 6.32 for the heli (0x462900…0x46292A) —
                // the length of the HeliCam0 / 1 offset (0, 2, −6)
                if self.cam.chase_settle == 0 {
                    let min = if heli { HELI_MIN_LENGTH } else { CHASE_MIN_LENGTH };
                    let len = cur.length();
                    if len > 0.0 && len < min {
                        cur *= min / len;
                    }
                }
            }
            self.cam.chase_offset = Some((cur, view));
            self.camera.position = car_pos + cur;
            self.camera.target = car_pos + aim_lift;
            self.camera.up = Vec3::Y;
            follow_off = Some(cur);
        }
        SlotOut { follow_off, ..SlotOut::default() }
    }

    /// `BlimpCam`'s update.
    pub(super) fn blimp_update(&mut self, u: &SlotUpdate) -> SlotOut {
        let SlotUpdate { off, steps, car_pos, .. } = *u;
        // **BlimpCam 0x0D**, inline in the dispatcher (0x463F11…0x463FF8): the table offset in world
        // axes — not turned by the car — its y the lower of the two ceiling tests 0x461370 at the
        // car and at the old eye; the eye's offset from the car `D = eye − car` (0x532330) moves
        // toward it by `[0x5B2604]` 0.1 per axis each update and the eye is `car + D` (0x532300).
        // Its flags 0x14 give `+0xC0` 0x28 — the aim bit without the lift — so it looks at the
        // car's origin with the world's up.
        let mut target = off;
        target.y = self.under_ceiling(car_pos, off, off.y);
        let mut d = self.cam.slot_eye.map_or(target, |e| e - car_pos);
        for _ in 0..steps {
            d += (target - d) * 0.1;
        }
        self.camera.position = car_pos + d;
        self.camera.target = car_pos;
        self.camera.up = Vec3::Y;
        SlotOut { follow_off: Some(d), ..SlotOut::default() }
    }

    /// `BumperCam`'s update, 0x461D50.
    pub(super) fn bumper_update(&mut self, u: &SlotUpdate) -> SlotOut {
        let SlotUpdate { off, car_pos, car_rot, look, .. } = *u;
        // bumper: the table's offset in the car's own frame, looking along it
        self.camera.position = car_pos + car_rot * off;
        self.camera.target = self.camera.position + car_rot * (look * Vec3::Z) * 20.0;
        // `BumperCam` (view 0, 0x461D50): the slot's matrix is the car's own `car+0x364` copied
        // whole (0x461DAF…0x461DC7), so the view rolls and pitches with the car; this port kept
        // the world's up; 0x4611C0 then turns it by the look-around yaw (`look` above).
        self.camera.up = car_rot * Vec3::Y;
        SlotOut::default()
    }

    /// `SplineCam`'s update, 0x463410.
    pub(super) fn spline_update(&mut self, u: &SlotUpdate, v: CamTick) -> SlotOut {
        let SlotUpdate { view, steps, car_pos, car_rot, tv_mode, ws, .. } = *u;
        let (Some(t), Some(tc)) = (self.slices.as_ref(), self.track_cameras.as_mut()) else { return SlotOut::default() };
        let fwd = car_rot * Vec3::Z;
        // **SplineCam 0x463410** (race-logic §11.5), slot state in `TvSlot`: `+0xCC` the pace,
        // `+0x60` the offset, `+0x30` the lift (3.0 when 0, `[0x5B2600]`).
        let n = t.slices.len();
        let car_slice = v.slice.min(n - 1);
        let lift = if tc.tv.lift != 0.0 { tc.tv.lift } else { 3.0 };
        let mut eye = tc.tv.spline_eye.or(self.cam.slot_eye).unwrap_or(car_pos + Vec3::Y * lift);
        // the watched car's distance (0x5323A0) and its way along the slices: the sign of its
        // forward · the slice's forward, turned round when it rolls backwards (0x463488…0x463501)
        let d = car_pos.distance(eye);
        let mut dir: i32 = if fwd.dot(t.slices[car_slice].forward) < 0.0 { -1 } else { 1 };
        if v.v_local.z < 0.0 {
            dir = -dir;
        }
        // the eye's tracker (0x474440) and the circular slice gap to the car (0x463537…0x463584)
        let mut eye_slice = t.find_slice(eye, tc.tv.spline_slice.unwrap_or(car_slice));
        let raw = car_slice as i32 - eye_slice as i32;
        let gap = if raw.unsigned_abs() as usize > n / 2 { n as i32 - raw.abs() } else { raw.abs() };
        let pace = tc.tv.pace;
        let k = ((1.0 - pace) * 15.0) as i32;
        if gap > k + 3 && pace < 1.0 && d > 25.0 && !tv_mode {
            // the jump (0x4635E3…0x4636CE): `min(k + 1, 8)` slices ahead in the car's way, cut at
            // the first junction 0x4816F0 finds; the eye goes to the centre of the slice that far
            // less one step, raised by the lift, and the offset `+0x60` is cleared
            let m = (k + 1).min(8) * dir;
            let mut e = m;
            let mut j = if m > 0 { 0 } else { m };
            while if m > 0 { j < m } else { j <= 0 } {
                if t.junction_within(car_slice, j).is_some() {
                    e = j;
                    break;
                }
                j += 1;
            }
            eye_slice = t.add_graph(car_slice, e - dir, None);
            eye = t.slices[eye_slice].centre + Vec3::Y * lift;
            tc.tv.spline_offset = Vec3::ZERO;
        }
        // the point it heads for (0x4636EF…0x463941): the next slice in its way — through a
        // junction the last link going that way — clamped to the table, its centre raised by
        // the lift plus `+0x60` along its lateral (× the way) / up / forward; from the eye, or in
        // the TV mode from its own slice's raised centre
        let base = if tv_mode { t.slices[eye_slice].centre + Vec3::Y * lift } else { eye };
        let next = if t.junction_within(eye_slice, dir).is_some() {
            t.add_graph(eye_slice, dir, None)
        } else {
            (eye_slice as i32 + dir).clamp(0, n as i32 - 1) as usize
        };
        let sl = &t.slices[next];
        let o = tc.tv.spline_offset;
        let q = sl.centre + Vec3::Y * lift + sl.lateral * (dir as f32 * o.x) + sl.up * o.y + sl.forward * o.z;
        let mut to = q - base;
        if to != Vec3::ZERO {
            to = to.normalize();
        }
        // the pace (0x46398F…0x463A39): the car's velocity along its slice, × the way, × `+0xCC`,
        // a sixty-fourth a step
        let speed = v.velocity.dot(t.slices[car_slice].forward) * dir as f32 * pace;
        // (per tick: this frame's `steps` updates move it along the one heading)
        eye += to * speed * (1.0 / 64.0) * steps as f32;
        tc.tv.spline_eye = Some(eye);
        tc.tv.spline_slice = Some(eye_slice);
        for _ in 0..steps {
            tc.tv.update(d);
        }
        self.camera.fov_y_radians = slot_fov(tc.tv.half_angle, ws, view);
        let near = Some(tc.tv.near);
        self.camera.position = eye;
        self.camera.target = car_pos;
        self.camera.up = Vec3::Y;
        SlotOut { near, ..SlotOut::default() }
    }

    /// `CircleCam`'s update, 0x462980.
    pub(super) fn circle_update(&mut self, u: &SlotUpdate) -> SlotOut {
        let SlotUpdate { view, steps, car_pos, car_rot, tv_mode, .. } = *u;
        // **CircleCam 0x462980** (`camera::CircleCam`): the eye circles the car on a 4.5 × 6.0
        // ellipse in its own frame, a lap per 1024 updates, at the heights 1 / 2 / 3 in turn
        // (0x4629E9…0x462ABC). Turned by the car's matrix, its y bounded by the two ceiling
        // tests, the eye is the car plus it (0x462AC0…0x462B72); flags 0x3C give the aim bit, so
        // it looks at the car's origin. It does not call 0x462B80: the half-angle stays
        // SetSlotView's 37.5. SetSlotView zeroes the count — a new view, or in the TV modes
        // every enabled trackside switch (0x4139DD)
        let switches = if tv_mode { self.track_cameras.as_ref().map_or(0, |t| t.tv.switches) } else { 0 };
        let (mut circle, v0, s0) = self.cam.circle;
        if v0 != view || s0 != switches {
            circle.reset();
        }
        let local = circle.step_count(steps);
        self.cam.circle = (circle, view, switches);
        let mut off = car_rot * local;
        off.y = self.under_ceiling(car_pos, off, off.y);
        self.camera.position = car_pos + off;
        self.camera.target = car_pos;
        self.camera.up = Vec3::Y;
        SlotOut::default()
    }

    /// `AnimCam`'s update, 0x462F30.
    pub(super) fn anim_update(&mut self, (eye, m): (Vec3, glam::Mat3)) -> SlotOut {
        // **AnimCam 0x462F30** (`camera_anim_step`): the eye and the whole matrix from the
        // animation; the table's flags for 0x0E (0x10, reloaded at 0x463D3A…0x463DC4 since
        // 0x4640B0 left `+0xC0` = 0xFF) carry neither the aim nor the pushes, so only the
        // ground clamp below acts on it
        self.camera.position = eye;
        self.camera.target = eye + m.row(2) * 20.0;
        self.camera.up = m.row(1);
        SlotOut::default()
    }

    /// The driver view's update, 0x461A30.
    pub(super) fn driver_update(&mut self, u: &SlotUpdate, dc: nfs_assets::car::DriverCam) -> SlotOut {
        let SlotUpdate { view, steps, car_pos, car_rot, rear_view, look, rigid, fresh, .. } = *u;
        // driver (`BumperCam2`): the car's own `drivercampos` / `drivercamrot`, in the same body
        // frame as the table, turned by the file's x / y / z in degrees: 0x5563D0 / 0x5564A0 /
        // 0x556560 each pre-multiply the slot matrix by 0x532600's family `M_x` / `M_y` / `M_z`
        // (0x461B5A…0x461B8E), so the car's matrix ends up `M_z·M_y·M_x·M` — in this port's
        // column form `car · Rx · Ry · Rz`, the roll innermost
        let aim = Quat::from_rotation_x(dc.rotation.x.to_radians())
            * Quat::from_rotation_y(dc.rotation.y.to_radians())
            * Quat::from_rotation_z(dc.rotation.z.to_radians());
        // 0x461A30 does not put the eye at the offset outright: the slot's world offset `+0x08`
        // moves toward `car matrix · offset` by `[0x5B23F4]` 0.2 in x and y and `[0x5B23F0]` 0.5 in
        // z each update (0x461BC5…0x461C25), so the head lags the body a little.
        // with look-back held the table offset's x is 0 (0x461B96…0x461B9F)
        let mut pos = dc.position;
        if rear_view {
            pos.x = 0.0;
        }
        let target = car_rot * pos;
        // **Looking left or right** (bit 0x14 `[0x5E99B4]` or 0x15 `[0x5E99AC]`, tested at
        // 0x461A90 / 0x461A9D) takes the rigid path 0x461C74: the car's matrix, the look-around
        // turn 0x4611C0, the look-back's x = 0 (0x461CD0), and the eye at `car + M·offset`
        // outright (0x461CE4…0x461D40) — none of the file's `drivercamrot` turns, and the
        // slot's lagged offset `+0x08` neither followed nor moved
        let frame = if rigid {
            self.camera.position = car_pos + target;
            car_rot * look
        } else {
            // **SetSlotView of a view outside 2…7 calls 0x4618B0** (0x465997…0x4659D4: `[0x5E99F4] < 2`), which
            // overwrites the slot's `+0x08` with the view's table offset turned by the car's matrix (0x4619B1…
            // 0x4619BA) — after the seed 0x465CF0 — so the first update of the driver view lags from its own
            // target, not from the seed's 4 m behind. PA-SCENES, gdb on the original: the offset reads
            // (−3.617, 0.270, 1.686) at 0x465790's entry and (0.037, 0.405, 0.405) at the update's entry, the
            // first cockpit tick 274 shows the settled eye. (The ceiling test on y, 0x461370, is not applied.)
            let mut cur = self.cam.chase_offset.map_or(target, |(o, _)| o);
            if fresh {
                cur = target;
            }
            for _ in 0..steps {
                cur.x += (target.x - cur.x) * 0.2;
                cur.y += (target.y - cur.y) * 0.2;
                cur.z += (target.z - cur.z) * 0.5;
            }
            self.cam.chase_offset = Some((cur, view));
            self.camera.position = car_pos + cur;
            // the look-around yaw turns the car's matrix before the slot's own turns (0x461B07
            // is ahead of 0x5563D0…0x556560)
            car_rot * look * aim
        };
        // the view is the slot matrix whole, so its up row carries the turns too (the roll)
        self.camera.target = self.camera.position + frame * Vec3::Z * 20.0;
        self.camera.up = frame * Vec3::Y;
        SlotOut::default()
    }

    /// `TVCam` / `DirectorsCam`: the trackside camera's update, 0x462E30.
    pub(super) fn trackside_update(&mut self, u: &SlotUpdate) -> SlotOut {
        let SlotUpdate { view, steps, car_pos, car_rot, ws, .. } = *u;
        let mut out = SlotOut::default();
        let fwd = car_rot * Vec3::Z;
        // `TVCam` / `DirectorsCam`: the camera the last camera trigger switched to
        // (0x413B80 → 0x413960), with its own field of view; before any trigger has fired, the
        // nearest element
        let slot_eye = self.cam.slot_eye;
        let cam = self
            .track_cameras
            .as_mut()
            .and_then(|t| {
                // 0x462E30: the eye rises above where the switch put it by the element's `+0x84`
                // as the car moves off, `d` measured from last update's eye; then 0x462B80(d)
                // steps the half-angle (`TvSlot`)
                let base = t.tv.eye?;
                let last = slot_eye.filter(|e| e.x == base.x && e.z == base.z).unwrap_or(base);
                let d = car_pos.distance(last);
                let lift = t.tv.eye_lift(d);
                for _ in 0..steps {
                    t.tv.update(d);
                }
                Some((base + Vec3::Y * lift, t.tv.half_angle, t.tv.fixed_view, t.tv.frozen, t.tv.near))
            })
            .or_else(|| {
                self.track.cameras.as_ref().and_then(|c| {
                    c.of_kind(&nfs_formats::scn::ElementKind::Camera)
                        .map(|e| Vec3::from(e.position))
                        .min_by(|a, b| {
                            a.distance_squared(self.car_pos)
                                .partial_cmp(&b.distance_squared(self.car_pos))
                                .unwrap()
                        })
                        .map(|p| (p, nfs_game::camera::mode_half_angle(), None, false, nfs_game::camera::DEFAULT_NEAR))
                })
            });
        match cam {
            Some((p, fov, fixed, frozen, near)) if p.distance(car_pos) < TV_REACH => {
                // view 12's flags 0x14 carry the aim bit, so 0x464BF0 points it at the car's
                // origin; a camera whose `+0x88` is 0 instead gets the element's own matrix and
                // loses the aim bit (0x413A4B…0x413A7F)
                self.camera.position = p;
                match fixed {
                    Some((f, u)) => {
                        self.camera.target = p + f * 20.0;
                        self.camera.up = u;
                    }
                    // a disabled `+0x88` 0 camera leaves the last matrix in place
                    None if frozen => {
                        let dir = self.camera.target - self.camera.position;
                        self.camera.target = p + dir;
                    }
                    None => {
                        self.camera.target = car_pos;
                        out.aimed = true;
                    }
                }
                self.camera.fov_y_radians = slot_fov(fov, ws, view);
                out.near = Some(near);
            }
            _ => {
                self.camera.position = car_pos - fwd * TV_FALLBACK_BACK + Vec3::Y * TV_FALLBACK_UP;
                self.camera.target = car_pos + Vec3::Y * TV_FALLBACK_AIM;
            }
        }
        out
    }
}
