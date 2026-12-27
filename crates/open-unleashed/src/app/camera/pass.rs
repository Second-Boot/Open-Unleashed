//! The camera slot's per-frame pass (`App::camera_pass`: the view's updates since the last tick, the slot's view switch, the
//! `AnimCam` steps) and the audio listener's second copy of the slot. Moved out of `render_scene.rs` unchanged.

use crate::*;

use super::views::{SlotUpdate, slot_fov};
use nfs_game::camera::view as view_id;

impl App {
    /// The camera slot's per-frame work (`RE/notes/camera*.md`): the view's update(s) since the last
    /// game tick, the car-relative eye, the mirror's eye, the beacon and the headlight frames.
    /// Returns the view id and the slot's near plane.
    pub(crate) fn camera_pass(&mut self, car_pos: Vec3, car_rot: Quat, rear_view: bool, audio: bool, alpha: f32) -> (u16, f32) {
        // every view is slot 0's half-angle, 37.5° by default, across (`camera::fov_y`); only a
        // trackside camera element brings its own (`+0x9C` when `+0x98` is set)
        // the TV modes take the view the last trackside camera set (`TvSlot::view`): the sweep
        // 0x413B80 switches only while the chosen camera `[0x606850]` is 0x14 (0x463E1D…0x463E28),
        // and then 0x413960's SetSlotView makes the element's own view the slot's.
        // `[0x606850] == 0x14`: the chosen camera is the TV one
        // the slot's `AnimCam` update 0x462F30 runs once per game tick too (dispatch 0x463FFE of the
        // same `Sc64`): it samples the player at `gGameTick − start`, so a frame of several ticks asks it for
        // each tick in turn, and when the player runs out at tick `m` of the frame (status 2, 0x462F89) the
        // slot's SetSlotView takes the cycle's first view and the dispatcher runs again in the same tick
        // (0x46324A) — the new view's updates are the frame's remaining ticks, from `m` on. (`AnimCam` keeps
        // no state but the clock, so the ticks before the end leave nothing else behind.) A frame between two
        // ticks (`steps == 0`) asks once, at the frame's own tick.
        let cam_tick0 = self.cam.camera_tick;
        let mut steps = self.tick.saturating_sub(self.cam.camera_tick).min(u32::MAX as u64) as u32;
        self.cam.camera_tick = self.tick;
        let mut anim_pose = None;
        let mut anim_done = 0;
        for u in 0..steps.max(1) {
            let was_anim = self.cam.anim_cam != AnimCamSlot::Off;
            let at = if steps == 0 { self.tick } else { cam_tick0 + 1 + u64::from(u) };
            anim_pose = self.camera_anim_step(at, car_pos, car_rot);
            if was_anim && anim_pose.is_none() && self.cam.anim_cam == AnimCamSlot::Off {
                anim_done = u;
                break;
            }
        }
        steps -= anim_done;
        let tv_mode = view_id::is_trackside(self.camera_view());
        let view = match (self.camera_view(), self.track_cameras.as_ref().and_then(|t| t.tv.view)) {
            (view_id::TV | view_id::DIRECTORS, Some(v)) if v != view_id::TV && v <= view_id::COP_3 => v,
            (v, _) => v,
        };
        // **The slot's offset `+0x08` seed 0x465CF0**: `-4.0 · car+0x37C` (the matrix's third row — the
        // car's forward axis), called with the slot's mask at the race's init 0x4640B0 (0x464247), by SetSlotView
        // 0x465790 (0x465805) and by the cycle key 0x465A60 (0x465B1A) — the last two only when the slot's OLD
        // view is outside 2…7 (`cmp ax, 2 ; jl` / `cmp ax, 7 ; jle`, 0x4657EF…0x4657FF, 0x465B0A…0x465B14),
        // before the new view is stored. The views 2…7 keep their own offset across a switch; the others
        // (0, 1, 8…0x0F, 0x10…) leave it at the seed, which a view whose update never writes it (CircleCam,
        // SplineCam, TVCam, BlimpCam, 0x10 / 0x11 / 0x12 / 0x13) then keeps for the pause orbit (0x461850) to turn.
        // The switch is seen here as a change of the view since the last pass.
        // SetSlotView re-entered on the SAME view (the cycle key landing on it, 0x465A60; an enabled
        // trackside switch to an element of the same view, 0x4139DD) runs the same reset — the settle count back
        // to 0x32 (0x465848) and, when the old view is outside 2…7, the offset seed — which a view-tag compare
        // cannot see
        let entered_now = (self.slot_key_enters, self.track_cameras.as_ref().map_or(0, |t| t.tv.switches));
        let slot_entered = self.cam.slot_view.is_some() && entered_now != self.cam.slot_seen;
        self.cam.slot_seen = entered_now;
        if self.cam.slot_view.is_none_or(|old| (old != view || slot_entered) && !view_id::is_chase(old)) {
            self.cam.chase_offset = Some((car_rot * Vec3::Z * -4.0, u16::MAX));
        }
        // SetSlotView ran this pass (a new view, or the same one entered again)
        let view_entered = self.cam.slot_view.is_none_or(|old| old != view) || slot_entered;
        self.cam.slot_view = Some(view);
        let ws = self.widescreen();
        // the dll's SetMode cells (`camera::set_mode`) for the window as it is now — the
        // default half-angle `[0x10006080]` SetSlotView stores (0x46584F) and the aspect 0x466F30 takes
        if !audio && let Some(r) = self.renderer.as_ref() {
            let (w, h) = r.size();
            nfs_game::camera::set_mode(w, h);
        }
        // ENHANCEMENT E4: the race views' default angle widened by `bonus` degrees on the original's horizontal
        // angle (the half-angle after the wide-screen factor, so +N° across); a trackside / TV / spline camera
        // that brings its own half-angle keeps the authored one, the mirror and the front end's rooms are other builds
        let bonus_half = self.enh_fov_bonus() * 0.5;
        self.camera.fov_y_radians = if bonus_half > 0.0 {
            nfs_game::camera::fov_y_window(nfs_game::camera::half_angle(nfs_game::camera::mode_half_angle(), ws, view) + bonus_half)
        } else {
            slot_fov(nfs_game::camera::mode_half_angle(), ws, view)
        };
        // the slot's near plane `+0x5C` (`camera::near_plane`, applied with the far plane below):
        // SetSlotView's 0.5 unless 0x462B80 (TVCam, SplineCam) has zoomed
        let mut slot_near = nfs_game::camera::DEFAULT_NEAR;
        // the aimed views' up comes out of 0x464BF0 below, which may keep last build's up row
        let prev_up = self.camera.up;
        // and its forward row `+0x94`, which the roll-over camera reads on its first update
        let prev_fwd = (self.camera.target - self.camera.position).normalize_or_zero();
        // the slot updates since the last frame: one per game tick (`camera_tick`); a frame drawn
        // between two ticks moves nothing but the interpolated car the offsets hang off.
        // every view's update (chase / heli 0x461E80 / 0x4623D0, the roll-over 0x461590,
        // 0x4618B0, the driver's head lag 0x461A30, BlimpCam, the circle / spline / trackside cameras) runs once
        // per game tick against its own tick's car (`Sc64`, 0x463C30) — the [`CamTick`] history; the last update
        // of the frame takes this frame's (interpolated) pose. The look-around (0x4611C0) reads no car state
        // (held bits only); `AnimCam` 0x462F30 is stepped per tick above.
        // `+0xC0 & 0x08`, the aim bit — the table's 0x04 shifted up by SetSlotView: views 2…8,
        // 0x0A, 0x0B…0x0D (a trackside camera without its own matrix, below), 0x12 / 0x13 (the cop
        // cameras, not carried)
        let aimed0 = matches!(view, view_id::TAIL_0..=view_id::SHOTGUN_2 | view_id::CIRCLE | view_id::SPLINE | view_id::BLIMP);
        self.camera.up = Vec3::Y;
        let off = nfs_game::camera::VIEW_OFFSETS
            .get(view as usize)
            .copied()
            .unwrap_or(nfs_game::camera::VIEW_OFFSETS[2]);
        // **0x4611C0**: the bumper and driver views turn about the slot's up axis toward the
        // target the four look bits make (`look_target`) and back to 0 when they are released
        // (`camera::look_step`). The bits are levels, `RaceFrame` reading them held
        // (0x415AFA…0x415B2C: 0x16 `[0x5E99A8]`, 0x15 `[0x5E99AC]`, 0x13 `[0x5E99B0]`, 0x14
        // `[0x5E99B4]`), and only while the pause is off (`[0x606A90]`, 0x415982).
        if !self.paused {
            self.cam.look_held = [Action::LookLeft, Action::LookRight, Action::LookForward].map(|a| self.vehicle.is_some() && self.input.held(a));
        }
        let [look_left, look_right, look_fwd] = self.cam.look_held;
        let look = if matches!(view, view_id::BUMPER | view_id::DRIVER) && self.vehicle.is_some() {
            let (mut y, mut turn) = match self.cam.look_yaw {
                Some((y, v, t)) if v == view => (y, t),
                _ => (0, false),
            };
            let target = look_target(look_left, look_right, rear_view, look_fwd);
            for _ in 0..steps {
                (y, turn) = nfs_game::camera::look_step(y, target);
            }
            self.cam.look_yaw = Some((y, view, turn));
            Quat::from_rotation_y(if turn { (y as f32).to_radians() } else { 0.0 })
        } else {
            self.cam.look_yaw = None;
            Quat::IDENTITY
        };
        // **one slot update per game tick** (`Sc64`, 0x463C30 — every view's update, not the chase /
        // heli pair alone): update `upd` of the frame reads its own tick's car (`car+0x330`, `+0x364`,
        // `+0x3A0`, the velocity, the slice), the last the frame's interpolated pose (glue); the slot's eye
        // `+0x24` the update before left seeds the next one's ceiling tests. A frame between two ticks
        // (`steps == 0`) runs the body once with no step. The build 0x464F80 (pushes, clamp, aim) is not in
        // the dispatcher: it runs once per frame on the last eye, as below. (The slot matrix's forward row,
        // which the roll-over latch reads, is the build's, so `prev_fwd` is the frame's for every update.)
        let mut aimed = aimed0;
        let frame_steps = steps;
        let n_upd = (frame_steps + anim_done).max(1);
        let (frame_car_pos, frame_car_rot) = (car_pos, car_rot);
        // PORT-DEVIATION D8 (camera followers, `CamFollow`): the views whose offset from the car is a state stepped
        // per tick (chase / heli, the roll-over of those, BlimpCam) take the tick's own pose in the frame's last
        // update too, not the interpolated one, so the state is a function of the tick sequence alone; the eye is
        // drawn at `lerp(offset before, offset after, alpha)` from the interpolated car below the loop. The
        // other views (rigid on the car, aimed at it, the world's cameras) keep the frame's pose in that update.
        let follower_view = (view_id::is_chase(view) || view == view_id::BLIMP) && !rear_view;
        let mut followed = false;
        for upd in anim_done..n_upd {
            let last_upd = upd + 1 == n_upd;
            let steps = frame_steps.min(1);
            let hist = if !last_upd || (follower_view && frame_steps > 0) {
                // the ticks are consecutive: the entry is at its offset from the oldest
                let want = cam_tick0 + 1 + u64::from(upd);
                let first = self.cam.cam_hist.front().map_or(want, |h| h.tick);
                self.cam.cam_hist.get(want.wrapping_sub(first) as usize).filter(|h| h.tick == want).copied()
            } else {
                None
            };
            // a frame between two ticks: the follower's latest tick pose
            let held = (last_upd && follower_view && frame_steps == 0).then(|| self.cam.cam_follow.filter(|f| f.view == view).map(|f| f.pose)).flatten();
            let (car_pos, car_rot) = hist.map(|h| (h.pos, h.rot)).or(held).unwrap_or((frame_car_pos, frame_car_rot));
            // what the update reads of its tick's car: the frame's own for the last
            let cam_car = hist.or_else(|| {
                let v = self.vehicle.as_ref()?;
                let (slice, wrong_way) = self.race.as_ref().map_or((0, false), |r| (r.slice, r.wrong_way_ticks > 0));
                Some(CamTick { tick: 0, pos: car_pos, rot: car_rot, v_local: v.v_local, half_z: v.half_extents.z, slice, wrong_way, velocity: v.velocity, cos_tilt: v.cos_tilt })
            });
            // look-back (bit 0x13) is read only by views 0…7 (0x4611C0, 0x461B96, 0x461E80, 0x4623D0; the
            // one other reader, 0x444F89, gates a draw): elsewhere it changes nothing
            let flip = self.rollover_offset(view, cam_car, prev_fwd);
            let u = SlotUpdate { view, off, steps, car_pos, car_rot, rear_view, tv_mode, ws, look, rigid: look_left || look_right, slot_entered, fresh: view_entered && upd == anim_done };
            let spline = self.slices.as_ref().is_some_and(|t| !t.slices.is_empty()) && self.track_cameras.is_some();
            let out = if let Some(a) = flip {
                self.rollover_update(&u, a)
            } else {
                match (view, cam_car) {
                    (view_id::SHOTGUN_2 | view_id::SHOTGUN_3 | view_id::REVERSE, _) => self.half_turned_update(&u),
                    (view_id::TAIL_0..=view_id::HELI_2, Some(v)) => self.chase_update(&u, v),
                    (view_id::TAIL_0..=view_id::HELI_2 | view_id::BLIMP, _) => self.blimp_update(&u),
                    (view_id::BUMPER, _) => self.bumper_update(&u),
                    (view_id::SPLINE, Some(v)) if spline => self.spline_update(&u, v),
                    (view_id::CIRCLE, _) => self.circle_update(&u),
                    (view_id::ANIM, _) if let Some(pose) = anim_pose => self.anim_update(pose),
                    (view_id::DRIVER, _) if let Some(dc) = self.driver_cam => self.driver_update(&u, dc),
                    _ => self.trackside_update(&u),
                }
            };
            let follow_off = out.follow_off;
            aimed = aimed0 || out.aimed;
            slot_near = out.near.unwrap_or(slot_near);
            // PORT-DEVIATION D8: the follower's offsets of the previous and of this tick (reset on a view switch, a
            // SetSlotView re-entry, the look-back's rigid branch and anything that is not a follower)
            if let (Some(off), true) = (follow_off, follower_view) {
                self.cam.cam_follow = Some(CamFollow::update(self.cam.cam_follow, view, off, (car_pos, car_rot), steps > 0, u.fresh));
                followed = last_upd;
            } else {
                self.cam.cam_follow = None;
            }
            if !last_upd {
                self.cam.slot_eye = Some(self.camera.position);
            }
        }
        // PORT-DEVIATION D8: the eye the follower updates built is the tick's (`car_tick + offset`, also the slot's
        // eye `+0x24` for the next tick's ceiling tests); the frame draws it at the interpolated car plus the
        // offset blended by `alpha`, the aim point at the interpolated car. At `alpha` 1 (and in the audio slot's
        // pass, which reads the tick's own eye) nothing moves.
        let mut eye_shift = Vec3::ZERO;
        if followed && !audio && let Some(f) = self.cam.cam_follow {
            let want = frame_car_pos + f.draw_offset(alpha);
            eye_shift = want - self.camera.position;
            self.camera.position = want;
            self.camera.target += frame_car_pos - f.pose.0;
        }
        // diagnostic (`RUST_LOG=camslot=debug`): the slot's eye `+0x24` after this frame's updates
        tracing::debug!(target: "camslot", tick = self.tick, view, updates = frame_steps, eye = ?self.camera.position, at = ?self.camera.target, up = ?self.camera.up, car = ?car_pos, "camera slot");
        // the ticks this frame's updates consumed are done with
        while self.cam.cam_hist.front().is_some_and(|h| h.tick <= self.tick) {
            self.cam.cam_hist.pop_front();
        }
        self.camera_build(view, car_pos, aimed, prev_up, eye_shift, audio);
        // (the render's pass alone sets the scene's beacon)
        if !audio {
            self.scene.beacon = self.police_beacon();
        }
        (view, slot_near)
    }


    /// The camera slot's state as it is now (the render's, the `App`'s own fields).
    pub(crate) fn cam_slot_state(&self) -> CamSlotState {
        CamSlotState { camera: self.camera, slot: self.cam.clone(), tv: self.track_cameras.as_ref().map(|t| t.tv) }
    }

    /// Exchanges the slot state the `App` holds with `s` (a pass runs on whichever is in the fields).
    pub(crate) fn swap_cam_slot(&mut self, s: &mut CamSlotState) {
        use std::mem::swap;
        swap(&mut self.camera, &mut s.camera);
        swap(&mut self.cam, &mut s.slot);
        if let Some(tc) = self.track_cameras.as_mut() {
            let theirs = s.tv.unwrap_or(tc.tv);
            s.tv = Some(tc.tv);
            tc.tv = theirs;
        }
    }

    /// **The listener at the audio update's tick.** The original steps the camera slot in the `Sc64` table
    /// (0x463C30, `GameTick` 0x4150C8) on every tick, and the odd tick's audio update 0x4A8120 (0x4150E3)
    /// comes after it in the same tick: its 0x4654A0 (0x4A8150) copies the slot's eye `+0x24` (0x627EA4) into
    /// the listener `[0x655E50]`, so the listener is the slot as that tick's step left it, and the car it
    /// follows is that tick's. The port steps the render's slot once per drawn frame, the frames' ticks one
    /// after the other (`camera_pass`); the audio read the last drawn frame's camera, a frame or more behind.
    /// This runs the same pass on a second copy of the slot ([`App::audio_cam`]), once per audio update, over
    /// the ticks since the last one (the history it keeps, `CamSlotState::cam_hist`, is pushed by `simulate`),
    /// at the tick's own pose (alpha 1, no frame interpolation: the original draws that pose, PORT-DEVIATION
    /// D8) and with no side effect on the render's slot, the scene or the particles' RNG. Returns the listener's
    /// eye and aim point; the render's camera is unchanged. Called inside `simulate`, before the tick count.
    pub(crate) fn audio_listener_pass(&mut self) -> Option<(Vec3, Vec3)> {
        // the pose of the tick just simulated (`simulate` tags it with the count after the tick)
        let h = *self.cam.cam_hist.back().filter(|h| h.tick == self.tick + 1)?;
        self.vehicle.as_ref()?;
        let mut slot = match self.audio_cam.take() {
            Some(s) => s,
            None => Box::new(self.cam_slot_state()),
        };
        let rear_view = self.input.held(Action::RearView) && self.vehicle.is_some();
        self.swap_cam_slot(&mut slot);
        // `camera_pass` counts the ticks done: the update of this tick is the one that brings the count to `tick + 1`
        self.tick += 1;
        self.camera_pass(h.pos, h.rot, rear_view, true, 1.0);
        self.tick -= 1;
        let out = (self.camera.position, self.camera.target);
        self.swap_cam_slot(&mut slot);
        self.audio_cam = Some(slot);
        Some(out)
    }
}
