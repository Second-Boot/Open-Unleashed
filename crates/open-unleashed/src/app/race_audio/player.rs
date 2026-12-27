//! The player's car in the audio update.

use super::*;

impl App {
    /// The player's engine, 0x4AA050's engine layers.
    pub(super) fn audio_player_engine(&mut self, view: u16, open_car: bool) {
        let Some(v) = self.vehicle.as_ref() else { return };
        let car_330 = self.audio_car_position(v);
        if let (Some(a), Some(e)) = (&self.snd.audio, self.snd.engine_sound.as_mut()) {
            // view mode: the audio mode follows the view id the camera stands for
            // (`nfs_game::camera::audio_mode`, `engine-audio.md` §4.2) — 1 for the bumper view,
            // 2 for the chase views, on the driver view 0 (the `.cct`/`.clt` cockpit layers) for a
            // closed car and 1 for an open one (`0x443EE0`), and 3 for the detached trackside camera.
            // `[0x627F43] & 8` is **`viewId <= 1`** (0x46596B…0x465986), not this port's earlier
            // "any view but 0x0C / 0x14": views 5…14 and above 15 are detached and take mode 3.
            let attached = view <= 1;
            let mode = nfs_game::camera::audio_mode(view, attached, open_car);
            // the car's `+0x330` (0x4A7753…0x4A7790 → 0x4AA050's distance, 0x4A7862 its angle, 0x4A7918
            // its `cos`), not the draw origin `car_pos`, which sits the body lift below it. *(Until
            // 2026-10-24 the port measured from the draw origin: in the cockpit 1.11 m for the
            // original's 0.57 m, the engine 1.6 dB quieter and its pair pan narrower —
            // `REFERENCE-2026-10-24-PA-AUDIOMIX.md`.)*
            let to_car = car_330 - self.camera.position;
            let dist = to_car.length();
            let cos = if dist > 0.1 {
                (to_car / dist).dot(v.forward())
            } else {
                0.0
            };
            // mirrored races negate the pan (see the AI engines above)
            let pan_of = listener_pan_of(self.camera.position, self.camera.target, self.mirror);
            let pan = pan_of(to_car);
            e.update(
                a,
                nfs_audio::engine::EngineInput {
                    // §4.3's last line: `[0x627F43] & 8` and `0x443EE0()` halve the engine gain
                    // `[ebp+0x13]`: stored only on the jump table's default arm (views 1, 5…14,
                    // > 15) when attached — view 1 — never on views 0 / 15 (0x4AA279), and only
                    // for an open car. The port had it on view 0 until 2026-09-26.
                    attached_exterior: nfs_game::camera::audio_open_flag(view, attached, open_car),
                    // `[0x5E99F4] >= 2`: a replay playing back (2) or run out (3)
                    view_0c_replay: view == nfs_game::camera::view::TV
                        && self.replay.stream.as_ref().is_some_and(|r| matches!(r.mode, nfs_game::replay::Mode::Playing | nfs_game::replay::Mode::Exhausted)),
                    // `car+0xDB4` as it is: 0x4A79F9 (the rpm level) and 0x4AA8A5 (rpm/redline) read
                    // it raw — the port's `max(600)` floor had no source and is gone (2026-09-26)
                    rpm: v.rpm,
                    automatic: v.automatic,
                    airborne_count: v.airborne_count,
                    redline: self.specs.redline,
                    throttle: v.throttle_raw,
                    brake: v.brake_raw,
                    reversing: v.gear == 0,
                    running: v.engine_alive != 0, // `car+0xDB0`: a heavy crash or a roll kills it until the reset
                    // `car+0x548`, the rev limiter's ignition-cut counter (`physics.md` §4.1) — the
                    // engine carries it, so the loud-load branch of `engine-audio.md` §3 gets the real
                    // thing rather than "at or past the redline"
                    rev_cut: v.ignition_cut > 0,
                    mode,
                    cos,
                    pan,
                    distance: dist,
                    // `.TINYCAR` doubles the pitch base it hands the engine queue (0x4AA8F9…0x4AA906),
                    // after the road and turbo layers have taken theirs
                    doppler: if self.cheat_bits & CHEAT_TINY != 0 { 2.0 } else { 1.0 },
                    detail: self.snd.audio_settings.audio_quality,
                    crowding: self.snd.crowding,
                    engine_level: self.snd.audio_settings.engine_level,
                    // §4.3's dip runs while the shift timer is up, `car+0xD82 > car+0xD81` (an
                    // upshift: the gear over the one before it, `car+0xD81` = `prev_gear`, kept from
                    // the change to the next, 0x4AA62C…0x4AA63A) **and `car+0xD81 != 1`** — out of
                    // neutral it does not dip at all (0x4AA640). *(Until 2026-10-24 the port compared
                    // the gear with the one its last audio update saw, true on the change's update
                    // alone: the dip ran for one update instead of the whole shift.)*
                    shift: (v.shift_timer > 0 && v.gear > v.prev_gear && v.prev_gear != 1)
                        .then_some((v.shift_timer, self.specs.shift_ticks)),
                },
            );
            // The click fires on the last tick of the shift (`car+0xD84 == 1`), not at the gear
            // change, with `[0x627F43] & 8` (viewId <= 1) **and** `viewId ∉ {0, 0xF}`, which together
            // leave exactly **view 1** (0x4AA6C5…0x4AA6FE) — on **every** gear change: the test is
            // after §4.3's dip, which every one of its exits reaches (0x4AA626 / 0x4AA63A / 0x4AA642
            // → 0x4AA6C2 → 0x4AA6C5), so an upshift, a downshift and the pull away out of neutral all
            // click. Measured on the running original (`REFERENCE-2026-10-24-PA-AUDIOMIX.md`): the click
            // a shift's length after the launch, each upshift and each downshift. *(Until 2026-10-24
            // the port took it as part of the dip — upshifts out of a forward gear only — and compared
            // the gear with its last audio update's, so it never fired.)*
            if v.shift_timer == 1 && view == 1 {
                e.play_shift(a, self.snd.audio_settings.sfx_level);
            }
        }
    }

    /// The player's own sounds: the wrong-way cue, the queued one-shots, the loops, the road, the wind and the turbo.
    pub(super) fn audio_player_sfx(&mut self, view: u16, open_car: bool) {
        let Some(v) = self.vehicle.as_ref() else { return };
        let car_330 = self.audio_car_position(v);
        // **0x4A7660's head** (0x4A76B1…0x4A7744), the player's audio update: the wrong-way counter
        // `car+0xD30` steps here, on the odd tick, and its 64th, 96th and 128th step sound the cue
        // 0x4AAE70 (outside a mission, which gates the counter to 0, and a skill test)
        let forward = v.forward();
        if let (Some(t), Some(r)) = (&self.slices, self.race.as_mut())
            && r.wrong_way_audio_step(t, forward)
            && self.mission.is_none()
            && self.skill.is_none()
            && let (Some(a), Some(s)) = (&self.snd.audio, self.snd.sfx.as_mut())
        {
            s.wrong_way_cue(a);
        }
        if let (Some(a), Some(s)) = (&self.snd.audio, self.snd.sfx.as_mut()) {
            s.update();
            // the queue's distance is the car's own (`car+0x330`, 0x4A78E8) and so is the loops'
            // pan (0x4A7862…0x4A78E5, `MIRROR` negating it at 0x4A78C1 as for the engine above)
            let to_car = car_330 - self.camera.position;
            let dist = to_car.length();
            let pan_of = listener_pan_of(self.camera.position, self.camera.target, self.mirror);
            // 0x4A7855: on view 0 the angle is not computed — `ebp` stays 0 (centre) for the engine,
            // the road layer and the loops (the one-shots' contact-point angle is separate)
            let pan = if view == 0 { 0 } else { pan_of(to_car) };
            s.set_levels(
                self.snd.audio_settings.sfx_level,
                self.snd.audio_settings.engine_level,
                self.snd.reverb.level(),
                dist,
                view == nfs_game::camera::view::TV,
                pan,
            );
            // the queue's one-shots — pushed during the tick's physics, above — take the angle to
            // `car+0x440` as it stands now, read ONCE at this drain (0x4A7BB1…0x4A7C3B), after the
            // whole tick's collisions: every one-shot of the tick takes the same, final contact,
            // not each one's own moment (`CollisionSfx::drain_player`; approximation withdrawn
            // 2026-09-27, `sfx.md` "The drain's distance and pan")
            let one_shot_pan = listener_pan(self.camera.position, self.camera.target, self.mirror, v.last_contact);
            // TEST GLUE: `NFS_PA_LOOPS`, the drain's loop entries (the original's 0x4A93C0 calls)
            super::super::glue::pa_trace::loops(self.tick, self.snd.player_loops.entries(), self.camera.position, v.position, (self.camera.target - self.camera.position).normalize_or_zero(), v.orientation.row(2));
            s.drain_player(a, &self.snd.player_loops, one_shot_pan);
            self.snd.player_loops.clear();
            // road roll (§4.4), wind (§4.5) and the turbo layer (§4.6) of 0x4AA050, with the view
            // mode the engine took (`audio_mode`: `[0x627F43] & 8` is `viewId <= 1`) and the loops'
            // pan above (0 on view 0, negated under `MIRROR`) — the port had its own un-mirrored
            // pan here and "not 0x0C / 0x14" for the turbo's attached test until 2026-09-26
            let attached = view <= 1;
            let mode = nfs_game::camera::audio_mode(view, attached, open_car);
            let exterior = nfs_game::camera::audio_open_flag(view, attached, open_car);
            tracing::trace!(tick = nfs_audio::trace_tick(), view, open_car, mode, exterior, filter = ?s.filter, gain = self.snd.engine_sound.as_ref().map(|e| e.gain()), "0x443EE0 view arms");
            if let Some(e) = &self.snd.engine_sound {
                // `A`, or `12800/(d+1)` on view 0x0C (0x4AA3B2…0x4AA3E1)
                let road_a = if view == nfs_game::camera::view::TV { nfs_audio::fix_atten(0x64_0000, 0x1_0000, 7, dist) } else { e.road_gain() };
                // `car+0x464`, the body's surface nibble (0x4AA0CE, 0x4AA246…0x4AA253), not a
                // wheel's; `V >> 1` in modes 2 and 3 (0x4AA2C8)
                s.road_roll(a, v.v_long(), v.surface_nibble(), road_a, mode >= 2, nfs_audio::ai_engine::Heard::still(pan));
            }
            // §4.5: `[ebp+0x13]` and `(int)(|car+0x35C| · 5) != 0` (0x4AA4D8…0x4AA4E5); the
            // walk's draws are 0x538040's (the shared `fe_rng`), at this point of the audio update
            let rng = &mut self.fe_rng;
            s.wind(a, exterior, v.horizontal_speed(), v.v_long(), v.surface_nibble(), &mut || rng.next_u32());
            // §4.6: the boost state the physics now keeps (`car+0x54C`), at the aux base level of
            // `Engine_auxVolume(mode)` scaled by the engine gain before the exterior halving
            if let Some(e) = &self.snd.engine_sound {
                s.turbo(
                    a,
                    nfs_audio::sfx::TurboState { boost: v.boost, throttle: v.throttle_raw, rpm: v.rpm, redline: self.specs.redline },
                    e.aux_volume(mode),
                    e.turbo_gain(),
                    nfs_audio::ai_engine::Heard::still(pan),
                );
            }
        }
    }
}
