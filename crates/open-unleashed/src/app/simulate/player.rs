//! The player's step: the controls, the drive, the sounds of the step and the reset.

use super::*;

impl App {
    /// **The 32 Hz block's controller latch** (see [`Self::simulate`]): the car's flags for the tick, the countdown speech, the controller sample the car reads (this machine's own, the exchange's, the replay's), and the lamp bytes. Moved out of `simulate` unchanged; the sample goes to `st.controls`.
    pub(super) fn tick_controls(&mut self, ctx: &TickCtx, st: &mut TickState) {
        if self.player_ai.is_none() && self.follow_road && nfs_game::config::cfg().nfs_autopilot.as_str() == Some("ai") {
            self.player_ai = self.make_player_ai();
        }
        let Some(v) = self.vehicle.as_mut() else { return };
        let (rally_on, derby_on) = (ctx.rally_on, ctx.derby_on);
        let (exchange_in, exch_order, net_seats) = (&ctx.exchange_in, &ctx.exch_order, &ctx.net_seats);
        // 32 Hz: latch controller, run the force step (Sc32)
        // before the start tick the original forces full brake and no throttle (0x49DD20)
        v.race_started = self.tick >= RACE_START_TICK;
        v.game_tick = self.tick;
        v.rally = rally_on;
        v.keep_control = self.ini.car_control;
        v.tiny = self.cheat_bits & CHEAT_TINY != 0;
        // `DERBY` `[0x657400]`, which only the Smash Up code sets (cheat bit 7): `Damage` takes ×1.5, not ×0.5 (0x49452F)
        // (a network race's `DERBY` is the launch's, the same on every machine: a joiner has no cheat of its own)
        v.derby = derby_on;
        v.race_state = if exchange_in.is_some() && self.ko.player_eliminated {
            // `car+0xB50 = 3` (0x416310, `retired`), which every machine's copy of this car carries
            RaceState::Out
        } else if self.race.as_ref().is_some_and(|r| r.finished) {
            RaceState::Finished
        } else {
            RaceState::Racing
        };
        // countdown speech (Phrase_kCountdown: SOR-a-3/2/1/Go at ticks 256/320/384/448)
        let phase = COUNTDOWN_TICKS
            .iter()
            .chain(std::iter::once(&RACE_START_TICK))
            .filter(|&&t| self.tick >= t)
            .count() as u8;
        if phase > self.snd.countdown_said
            && let (Some(a), Some(sp)) = (&self.snd.audio, &self.snd.speech)
        {
            self.snd.countdown_said = phase;
            sp.say_countdown(
                a,
                ["SOR-a-3.bnk", "SOR-a-2.bnk", "SOR-a-1.bnk", "SOR-a-Go.bnk"]
                    [(phase - 1) as usize],
            );
        }
        // The controller as the car reads it: this machine's own sample (0x412E70's packer, the
        // helper below) — or, in an input-exchange race, what the frame driver latched for this car
        // from the room's frame (0x415EF0 → 0x413870 → 0x4992CF), which is the same sample sixteen
        // times a second, averaged in pairs and quantised, `network.md` §11.17
        let controls = match (exchange_in.as_ref(), self.player_ai.as_mut(), self.slices.as_ref(), self.race.as_ref()) {
            (Some(x), ..) => x.local,
            // **TEST GLUE** `NFS_AUTOPILOT=ai`: the opponents' driver steers the player's car (see `player_ai`), with
            // the assists an AI car runs with (`ai_driven`, traction control) and its gear-shift draw
            (None, Some(d), Some(t), Some(r)) => {
                let c = d.controls(t, self.racing_line.as_ref(), r, v, &self.specs, self.tick, &[], v.half_extents.x);
                v.ai_driven = true;
                v.traction_control = true;
                v.shift_roll = d.shift_roll.take();
                c
            }
            (None, ..) => Self::controller_sample(&mut self.input, self.mirror, self.follow_road, self.slices.as_ref(), self.race.as_ref(), v),
        };
        // replay.md §4: the hook sits inside the 32 Hz input step, before the car reads the
        // packet, so recording and playback are in phase with the simulation by construction
        let controls = match self.replay.stream.as_mut() {
            // **An input-exchange race records every human car** (`0x4143F0` per car, `car+0x524` =
            // the race index): the raw sample each car reads, into its own lane, in race-index
            // order — the local car is one of them, not lane 0 (`replay.md` §18.15). A network
            // replay's samples came from the lanes already (`net_step`), nothing to hook.
            Some(r) if exchange_in.is_some() => {
                if let Some(x) = exchange_in.as_ref()
                    && matches!(r.mode, nfs_game::replay::Mode::Recording | nfs_game::replay::Mode::Full)
                {
                    let (steer, gas, brake) = self.input.ramps();
                    for h in exch_order {
                        let (idx, raw, ramp) = match *h {
                            HumanCar::Local => (x.local_index, x.local_raw, nfs_game::replay::Ramp { steer, gas, brake }),
                            HumanCar::Seat(k) => match x.seats.iter().position(|e| e.0 == k) {
                                Some(j) => (x.seats[j].1, x.seat_raw[j], nfs_game::replay::Ramp::default()),
                                None => continue,
                            },
                        };
                        r.record_player(idx as usize, nfs_game::replay::Packet { buttons: raw[0], steer: raw[1] as i8, throttle: raw[2], brake: raw[3] }, ramp, self.tick);
                    }
                }
                controls
            }
            // `.RAMPS` / `.RAMPG` / `.RAMPB` are `kind != 1` of the `C1_RIGHT`, `C1_GAS` and
            // `C1_BRAKE` bindings (0x51CF54…0x51CFFC) — set for keys, clear for an axis
            Some(r) => r.step(
                controls,
                self.input.held(Action::Horn),
                {
                    let (steer, gas, brake) = self.input.ramps();
                    nfs_game::replay::Ramp { steer, gas, brake }
                },
                self.tick,
            ),
            None => controls,
        };
        // TEST GLUE: `NFS_PA_INPUT`, the scripted packet of the trace against the original (`pa_trace.rs`)
        let controls = super::super::glue::pa_trace::input(self.tick, controls);
        // `Car_applyInput` switches on the packet's code for the lamps (0x49933E, jump table
        // 0x499480) — the recorded code too, so a replay blinks as the race did
        self.lamp_bits = lamp_command(self.lamp_bits, controls.command);
        // `car+0xD8A`, the packed pad byte the block's `+0x03` carries (0x499216 → 0x48EE20): the handbrake
        // bit, the horn bit and the command code of this even tick's sample
        self.net_launch.pad_buttons = nfs_game::replay::Packet::from_controls(&controls).buttons | (u8::from(self.live_horn()) << 1);
        // **The other human cars' lamp bytes.** An input-exchange seat runs `Car_applyInput` on its own
        // latched sample, so its own command switches its lamps; a remote car of a positional race
        // takes the switch too, but 0x4991E0 leaves `car+0xD8B` at `[0x5E9664] >> 3` (0x499336, the
        // **local** pad's command) in all three of its arms — so the local player's lamp keys switch the
        // remote cars' lamps as well, whatever they are doing (the arms differ only above 0x499336)
        if let Some(x) = exchange_in.as_ref() {
            for &(oi, _, c) in &x.seats {
                if let Some(o) = self.road.opponents.get_mut(oi) {
                    o.lamp_bits = lamp_command(o.lamp_bits, c.command);
                }
            }
        } else if self.net.session.is_some() {
            for &oi in net_seats {
                if let Some(o) = self.road.opponents.get_mut(oi) {
                    o.lamp_bits = lamp_command(o.lamp_bits, controls.command);
                }
            }
        }
        st.controls = controls;
    }

    /// **The player's step and the human cars around it** (see [`Self::simulate`]): the seats of an exchange race (or of a positional one) with a lower race index, the player's `Car_simulate` (the force-feedback driver before it, the `--record` row after it), then the seats after it. Moved out of `simulate` unchanged.
    pub(super) fn tick_player_step(&mut self, ctx: &TickCtx, st: &TickState) {
        let Some(v) = self.vehicle.as_mut() else { return };
        let Some(w) = self.world.as_ref() else { return };
        let (rally_on, derby_on, ff_replay) = (ctx.rally_on, ctx.derby_on, ctx.ff_replay);
        let exchange_in = &ctx.exchange_in;
        let controls = st.controls;
        // Sc32, priority 0x1E, slot 0: the player's `Car_simulate` 0x49FD30 and `Car_ground`
        // 0x49BD40, after the whole AI pass; its walls and props run in the collision pass
        // below (0x495020 / 0x498DE0, priority 0x28), as of 2026-09-26.
        // **Input exchange: the human cars step in race-index order** (Sc32 priority 0x1E, the slot
        // order of `Cars_create`), whichever of them is this machine's — so a car sees the ones
        // before it where they have just moved to and the ones after it where the tick began
        // (`DraftFactor` reads them live, the misfire draw is the shared stream's next), and
        // every machine gets the same numbers. The seats with a lower index first…
        let autobahn = self.track.name.eq_ignore_ascii_case(TrackId::Autobahn.name());
        // **Sc32 priority 6, `+0xE0C` = 0x49AF70** for every human car, ahead of any priority-0x1E
        // step: `Tracker::update` 0x474440 re-finds `car+8` at the position the odd tick left, and
        // the progress 0x4169B0 (Sc64, after the Sc32 list) reads that slice (`RaceProgress::retrack`;
        // the body half, the patch tracker, is `Vehicle::track32` at the head of `step32`). *(The port
        // had re-found the slice after the step, at the even tick's position: the s4 trace's human,
        // reversing past its start, was sent back one 32 Hz step late, `REFERENCE-2026-10-22-PA-TRAFFIC.md`.)*
        if let Some(t) = self.slices.as_ref() {
            if let Some(r) = self.race.as_mut() {
                r.retrack(t, v.position, None);
            }
            if let Some(x) = exchange_in.as_ref() {
                for e in &x.seats {
                    let o = &mut self.road.opponents[e.0];
                    o.progress.retrack(t, o.vehicle.position, None);
                }
            }
        }
        if let Some(x) = exchange_in.as_ref() {
            let mut lower: Vec<(usize, u32, Controls)> = x.seats.iter().filter(|e| e.1 < x.local_index).copied().collect();
            lower.sort_by_key(|e| e.1);
            Self::exchange_seats_step(&mut self.road.opponents, SeatStep { seats: &lower, local: v.position, tick: self.tick, flags: (rally_on, derby_on), wet: &|p| autobahn && w.overhead_flags(p) == 0, grid: &w.collision });
        }
        // **A positional race: the same slot order** — the remote cars' `Car_simulate` is the
        // human's 0x49FD30 on the Sc32 list, inserted car by car in `Cars_create`'s order
        // (0x411277…0x411349, race index), so the seats with a lower index than this
        // machine's own car step before it and the rest after (until then
        // all of them stepped after the player's). Without a local index (no session) they
        // keep the old place, all after.
        let local_idx = self.net.session.as_ref().and_then(|n| n.local_race_index());
        let (mut early, mut late): (Vec<(usize, u32, Controls)>, Vec<(usize, u32, Controls)>) =
            st.remote_steps.iter().copied().partition(|e| local_idx.is_some_and(|l| e.1 < l));
        early.sort_by_key(|e| e.1);
        late.sort_by_key(|e| e.1);
        if !early.is_empty() {
            Self::exchange_seats_step(&mut self.road.opponents, SeatStep { seats: &early, local: v.position, tick: self.tick, flags: (rally_on, derby_on), wet: &|p| autobahn && w.overhead_flags(p) == 0, grid: &w.collision });
        }
        // `DraftFactor` 0x49D9B0: the racer array only — traffic and police do not draft
        v.draft_others.clear();
        v.draft_others.extend(self.road.opponents.iter().map(|o| o.vehicle.position));
        // (the misfire draw is the car's own, in place in `Engine_update`, 0x49E496)
        // `LoadTransfer`'s wet test, 0x4A191D…0x4A194D: `[0x606AE0]` and nothing overhead
        v.wet_track = self.track.name.eq_ignore_ascii_case(TrackId::Autobahn.name()) && w.overhead_flags(v.position) == 0;
        // 0x4123E0, the force-feedback driver: Sc32 priority 10, before the car's step (priority
        // 0x1E) — it reads what the last tick left
        super::super::force_feedback::ff_drive(&mut self.ff, &mut self.gamepads, super::super::force_feedback::FfTick { levels: self.ff_levels, replay: ff_replay, tick: self.tick }, &nfs_physics::force_feedback::FfCar::from_vehicle(v, &self.specs));
        v.step32(&controls, &self.specs, &w.collision);
        // the remote cars' `Car_simulate` (a positional race) with an index above this machine's
        // own, after the player's, in race-index order (above)
        if !late.is_empty() {
            Self::exchange_seats_step(&mut self.road.opponents, SeatStep { seats: &late, local: v.position, tick: self.tick, flags: (rally_on, derby_on), wet: &|p| autobahn && w.overhead_flags(p) == 0, grid: &w.collision });
        }
        // …and the seats after it
        if let Some(x) = exchange_in.as_ref() {
            let mut higher: Vec<(usize, u32, Controls)> = x.seats.iter().filter(|e| e.1 > x.local_index).copied().collect();
            higher.sort_by_key(|e| e.1);
            Self::exchange_seats_step(&mut self.road.opponents, SeatStep { seats: &higher, local: v.position, tick: self.tick, flags: (rally_on, derby_on), wet: &|p| autobahn && w.overhead_flags(p) == 0, grid: &w.collision });
        }
        if let Some(rec) = self.record.as_mut() {
            use std::io::Write;
            let _ = writeln!(
                rec,
                "{},{},{},{},{},{:.4},{:.4},{:.4},{:.4},{:.4},{:.4},{:.1},{},{}",
                self.tick,
                controls.throttle,
                controls.brake,
                controls.steer,
                controls.handbrake as u8,
                v.position.x,
                v.position.y,
                v.position.z,
                v.velocity.x,
                v.velocity.y,
                v.velocity.z,
                v.rpm,
                v.gear,
                self.race.as_ref().map(|r| r.slice).unwrap_or(0)
            );
        }
    }

    /// **The sounds the player's step raised** (see [`Self::simulate`]): the hard landing and the roll-over / crash one-shots, queued for the drain at the next odd tick. Moved out of `simulate` unchanged; the body-ground event word that a later contact of the tick may replace goes out through `ground_event_out`.
    pub(super) fn tick_step_sounds(&mut self, ground_event_out: &mut Option<(f32, usize)>) {
        let Some(v) = self.vehicle.as_mut() else { return };
        // the player's one-shots are panned by the angle to its last contact point `car+0x440`
        // (0x4A7BB1…0x4A7C3B), measured from the listener the loops' pan uses — but, as the
        // original's drain does (0x4A7AF8…0x4A7C97), only ONCE, after this whole tick's physics,
        // from whatever `car+0x440` this tick's contacts leave standing: every one-shot below is
        // *queued* (`self.snd.player_loops`, drained with the loops next tick, `CollisionSfx::drain_player`)
        // rather than played straight against its own moment's contact, as this port did until
        // 2026-09-27 (`sfx.md`'s "the drain's distance and pan"). The queue's cap is 7
        // (`SfxQueue::CAP`), the original's `car+0x1110`'s.
        // the hard-landing event `Car_ground` pushed during step32 (the closing speed): its
        // own queue entry (0x49C1E6, priority 0x1E), played whether or not the collision pass
        // below queues a wall hit too *(until 2026-09-26 a wall hit in the same tick silenced it)*
        let landing = v.landing_sound.take().unwrap_or(0.0);
        // `Car_ground`'s body–ground event word (`0x30000 | car+0x464`, 0x496104) — 0x40F740
        // plays it at the tick's end unless a later contact wrote its own word over it: a wall
        // hit (0x494000), a prop (0x498A44 / 0x498DB6 / 0x498F00 / 0x498F39) or a car
        // (0x496CB5 / 0x496CBD), the byte scan's other `car+0x438` writers in the pass below
        let ground_event = v.ground_sound.take();
        if landing > 6.0 {
            // Tires × Asphalt whatever the ground (0x49C1DD `push 5`) — the port had the
            // surface under the front-left wheel (corrected 2026-09-26)
            self.snd.player_loops.push(nfs_audio::sfx::QueuedSfx::Landing { closing: landing });
        }
        // the walls and the props run in the collision pass 0x498FF0 below
        // crash / roll-over one-shot (Damage 0x494500 zone rule; roll-over 0x49BC80 at level 127)
        // the roll-over event `Car_ground` raises (0x49C095…0x49C0E6: damage on, cos tilt
        // under −0.86, roof below 40, not finished)
        let rolled = std::mem::take(&mut v.rollover_sound);
        if v.crash_sound || rolled {
            if !self.snd.crash_played {
                self.snd.player_loops.push(nfs_audio::sfx::QueuedSfx::Crash);
            }
            self.snd.crash_played = rolled;
        } else {
            self.snd.crash_played = false;
        }
        v.crash_sound = false;
        *ground_event_out = ground_event;
    }

    /// **The trigger sweeps on the player's car** (see [`Self::simulate`]): the trackside cameras' sweep and the Factory Driver skill test's checkpoints, finish and cones, then the position the next tick's sweeps compare with. Moved out of `simulate` unchanged.
    pub(super) fn tick_trackside_and_skill(&mut self, ctx: &TickCtx) {
        let Some(v) = self.vehicle.as_mut() else { return };
        let (view, replay_camera) = (ctx.view, ctx.replay_camera);
        // trackside cameras: the trigger sweep 0x413B80 for the watched car. The dispatcher
        // calls it only while a replay plays (`[0x5E99F4] >= 2`, 0x463E14…0x463E28) — or in a
        // network session with `+0xBD` set (0x463E36…0x463E60, not carried) — never in a live
        // single-player race; its flag, `[0x606850] == 0x14`, lets the crossing switch the
        // view (0x413BFA). The `NFS_VIEW` diagnostic runs it live, so a TV view held on a
        // live race still follows the triggers. 0x0C counts as the TV choice, as it does for
        // the camera update's `tv_mode`.
        if replay_camera || nfs_game::config::cfg().nfs_view.is_set() {
            let probe = nfs_game::skill::TriggerCar {
                position: v.position,
                wheels: std::array::from_fn(|i| v.wheels[i].world_pos - Vec3::Y * v.ride_height),
                forward: v.forward(),
                velocity: v.velocity,
                speed: v.horizontal_speed(),
            };
            if let Some(tc) = self.track_cameras.as_mut()
                && let Some(i) = tc.update(&probe, nfs_game::camera::view::is_trackside(view))
            {
                tracing::debug!(camera = i, "trackside camera");
            }
        }
        // Factory Driver skill test: checkpoints / finish / cones (even ticks, 0x416170)
        if let Some(sk) = self.skill.as_mut() {
            // what 0x4704E0 / 0x4706C0 read: the wheels' world points `wheel+0x40` (the ground
            // contacts — the port's `world_pos` sits `ride_height` above them), `car+0x37C`,
            // `car+0x33C` and `car+0x35C`
            let probe = nfs_game::skill::TriggerCar {
                position: v.position,
                wheels: std::array::from_fn(|i| v.wheels[i].world_pos - Vec3::Y * v.ride_height),
                forward: v.forward(),
                velocity: v.velocity,
                speed: v.horizontal_speed(),
            };
            // 0x416170: `car+0xDB0 == 0 && car+0x1100 < 4`
            let about_to_reset = v.engine_alive == 0 && v.reset_countdown < 4;
            // TEST GLUE: `NFS_PA_FINISH` also finishes a skill test at a fixed tick (`pa_trace.rs`)
            let events = if super::super::glue::pa_trace::skill_finish_now(self.tick) { sk.force_finish(self.tick) } else { sk.tick(self.tick, &probe, about_to_reset) };
            for e in events {
                match e {
                    SkillEvent::Checkpoint { sequence, chime } => {
                        // 0x470460: a trigger whose field 15 is 1 chimes (0x4AAE30)
                        if chime
                            && let (Some(a), Some(s)) = (&self.snd.audio, self.snd.sfx.as_mut())
                        {
                            s.trigger_chime(a);
                        }
                        let shown: Vec<usize> = sk.shown_arrow.into_iter().collect();
                        self.world_actions
                            .push(WorldAction::Show(sk.arrows.clone(), shown));
                        tracing::info!(sequence, "checkpoint");
                    }
                    SkillEvent::Finish { time_ticks } => {
                        // 0x4161FB…0x416226: state 2, `car+0xB14 = tick`, `car+0xB24 =
                        // tick − 448` — and no lap slot `+0xB28[]` (the port had pushed the
                        // time as a lap, which `Race_finalize` then took as the best lap)
                        if let Some(r) = self.race.as_mut() {
                            r.finished = true;
                            r.tick = self.tick;
                        }
                        tracing::info!(
                            time_s = time_ticks as f32 / TICKS_PER_SEC_F32,
                            cones = self.smackables.knocked_count(),
                            "skill test finished"
                        );
                    }
                    SkillEvent::Dnf => {
                        if let Some(r) = self.race.as_mut() {
                            r.finished = true;
                        }
                        tracing::info!("skill test DNF");
                    }
                }
            }
        }
        // both trigger sweeps above compare the position with the previous tick's
        self.prev_car_pos = v.position;
    }

    /// **The player's contact word after the collision pass** (see [`Self::simulate`]): the force-feedback jolt, the sparks and the body-ground one-shot, on what the tick's contacts left in the car (`0x40F740`). Moved out of `simulate` unchanged.
    pub(super) fn tick_player_contact(&mut self, ctx: &TickCtx, ground_event: Option<(f32, usize)>) {
        let Some(v) = self.vehicle.as_mut() else { return };
        let ff_replay = ctx.ff_replay;
        // **the sparks** 0x43F4C0, from the same 0x40F740 (0x40F97E / 0x40F9D7): the tick's
        // word `car+0x438` of kind 4 (a wall) or 3 (the body on the ground) over the 1.5 gate
        // (0x40F944) on the tick's magnitude `car+0x430` fires them at the contact `car+0x440`
        // with the velocity `car+0x33C` (`nfs_game::car_effects`). Word and magnitude are what
        // the tick's writers left in `Vehicle::contact_kind` / `contact_mag` — the last writer's
        // kind and the largest-or-assigned magnitude, the pair rounds' wall hits (0x495020)
        // included; 0x40F740 clears them (`take_contact`). *(Until batch A6 the port took the
        // last event's own magnitude and let the pair rounds' wall hits raise none.)*
        let (contact_mag, contact_kind) = v.take_contact();
        // ENHANCEMENT E29: a hard contact kicks the picture's shake (render-side state, decays with the clock; the sim
        // reads nothing of it)
        if contact_mag > 1.5 {
            self.camfx.kick = self.camfx.kick.max(((contact_mag - 1.5) / 25.0).clamp(0.0, 1.0));
        }
        // 0x40F740 → 0x412230: the force-feedback jolt, on the same words (the car's body frame is
        // `R·(point − position)`, 0x4122A8…0x4122CB)
        if contact_mag > 0.0 {
            let body_point = v.orientation * (v.last_contact - v.position);
            super::super::force_feedback::ff_collision(
                &mut self.ff,
                &mut self.gamepads,
                super::super::force_feedback::FfTick { levels: self.ff_levels, replay: ff_replay, tick: self.tick },
                &nfs_physics::force_feedback::FfCar::from_vehicle(v, &self.specs),
                super::super::force_feedback::FfContact { kind: contact_kind.word(), body_point, magnitude: contact_mag },
            );
        }
        if matches!(contact_kind, ContactKind::Ground | ContactKind::Wall)
            && contact_mag > 1.5
            && let Some(fx) = self.car_effects.as_mut()
        {
            tracing::debug!(contact_mag, contact_kind = contact_kind.word(), "sparks: the player's contact word (0x40F740)");
            fx.sparks(0, v.last_contact, v.velocity, v.position, self.camera.position);
        }
        // the player's body–ground one-shot (0x40F740 kind 3: CarBody × `0x5CC4D8[car+0x464]`
        // at `car+0x430 / 8` over 1.5), when no later contact of the tick replaced its word
        if let Some((effect, nibble)) = ground_event {
            tracing::debug!(effect, nibble, "player body-ground one-shot (0x40F740 kind 3)");
            self.snd.player_loops.push_ground_impact(nfs_audio::sfx::QueuedSfx::Ground { effect, nibble });
        }
        // 0x40F740 in `Car_postImpact` 0x410280: the tick's one collision event from the contact
        // slot the tick's last contact wrote (`SfxQueue::push_impact`)
        self.snd.player_loops.commit_impact();
    }

    /// `0x40F540` for the human car: the free slice from `r.slice` (or, for mode 3 — `behind`, a
    /// point-to-point car below its start bound — from the start slice `car+0xAFC`), then
    /// `Car_placeAtSlice` and the reset's clears.
    pub(super) fn place_player_on_reset(v: &mut Vehicle, world: ResetWorld, behind: bool) {
        let ResetWorld { specs, w, t, r, road, smackables } = world;
        let occupied: Vec<usize> = road
            .opponents
            .iter()
            .filter(|o| !o.eliminated)
            .map(|o| o.progress.slice)
            .chain(reset_blockers(road.police.as_ref(), road.traffic.as_ref(), smackables))
            .collect();
        let from = if behind { r.start_slice } else { r.slice };
        let slice = free_reset_slice(t, &w.collision, from, &occupied);
        // 0x40F694 → 0x49E220 before the placement: the drivetrain, the controller bytes and the
        // wheels' suspension / roughness state are cleared, so the placement's two `Susp_update`s
        // start from them (the s4 trace's body height after the reset)
        v.reset_drive();
        // 0x40F6DE: the human's offset is zero — `Car_placeAtSlice` 0x49B090 puts the
        // origin on the slice centre and drops the body onto the road (`place_at_slice`),
        // dir `car+0xEAC` (+1 along this port's lap)
        v.place_at_slice(&w.collision, specs, t.frame(slice, false), Vec3::ZERO, false, false);
        // 0x40F727…: `car+0x33C…+0x344` = 0, then 0x40F400: the spin and `+0x418` the placement's
        // `Susp_update` left
        v.velocity = Vec3::ZERO;
        v.angular_velocity = Vec3::ZERO;
        v.airborne_count = 0;
        // 0x40F59D: every reset clears the countdown
        v.reset_countdown = 0;
        tracing::info!(slice, "car reset to track");
    }

    /// **The player's post-impact pass** (see [`Self::simulate`]): the crash countdown, the reset request (the key, the exchange's command 5, the scripted bot's stand-in) and the reset onto the slice. Moved out of `simulate` unchanged; the request goes to `st.asked` for the remote cars of a positional race.
    pub(super) fn tick_player_reset(&mut self, ctx: &TickCtx, st: &mut TickState) {
        let playback = self.playback_running();
        let Some(v) = self.vehicle.as_mut() else { return };
        let Some(w) = self.world.as_ref() else { return };
        let exchange_in = &ctx.exchange_in;
        // the post-impact pass (`Car_postImpact` 0x410280, priority 0x32, after the collisions):
        // reset to the current slice when 0x40F740's crash countdown runs out
        // (`Vehicle::reset_countdown_tick`), which runs eight times faster off the road
        // surface — `car+0x464 == 0`, the body tracker's word (0x49AFA1…0x49AFDB), which
        // `find_patch` answers. The placement is 0x40F540's: `Car_placeAtSlice` 0x49B090.
        let off_surface = w.collision.find_patch(v.position) & 0xF == 0;
        let crashed = v.reset_countdown_tick(off_surface);
        // headless runs stand in for a human pressing reset: a scripted bot that is stuck below
        // 2 m/s for 5 s resets itself (the original's AI rule `car+0xD8B = 5`, ai.md §3.2) so a
        // wedged car cannot block a regression run. Interactive play uses the key only.
        // (not under the trace glue's scripted controller `NFS_PA_INPUT`, which stands for the pad)
        if self.glue.scripted && nfs_game::config::cfg().nfs_pa_input.as_str().is_none() {
            self.glue.stuck_ticks = if v.speed() < 2.0 && v.race_started {
                self.glue.stuck_ticks + 1
            } else {
                0
            };
        }
        let bot_stuck = self.glue.stuck_ticks >= 160;
        if bot_stuck {
            self.glue.stuck_ticks = 0;
        }
        // 0x40F7EB: a reset request (the player's key, or the bot's stand-in for it) goes through
        // `Vehicle::reset_request`'s gates; 0x40F540 itself does nothing in a skill test on the
        // skidpad (`[0x6573EC] == 4` and the track "skidpad", 0x40F540…0x40F565)
        // in an input-exchange race the request is the latched sample's command 5 (`car+0xD8B`, 0x40F7EB)
        // — every machine's copy of the car reads the same one — and the scripted bot's own reset
        // (a stand-in for a key) is off, since it would reset this machine's copy alone
        // **The request is the latched sample's command 5** (`car+0xD8B` = `[0x5E9664] >> 3`,
        // 0x499336, read at 0x40F7EB) in every race (PAD-END2): the packer puts the reset press into
        // the packet (`controller_sample`), the recorder stores it (0x4143F0), and a playback
        // (`Replay_playbackInput` 0x4144B0 overwrites the packet) gets the stream's — so the key
        // pressed during a playback is read by the sample and dropped by the replay's step (PAD-END),
        // and a reset in a stream is replayed. The bot's stand-in for a key is not in the packet (the
        // original's AI sets `car+0xD8B` itself) and is off in a playback.
        let asked = match exchange_in.as_ref() {
            Some(x) => x.local.command == nfs_net::exchange::CMD_RESET,
            None => st.controls.command == nfs_net::exchange::CMD_RESET || (bot_stuck && !playback),
        };
        let requested = v.reset_request(asked, self.tick);
        let exempt = self.skill.is_some() && self.track.name.eq_ignore_ascii_case("skidpad");
        // a car behind its start on a point-to-point track goes back to its start slice
        // (0x4174A2 → 0x40F540(car, 3, 0), which starts from `car+0xAFC`, 0x40F640…0x40F658)
        let behind = self.race.as_mut().is_some_and(|r| std::mem::take(&mut r.behind_start));
        if (crashed || requested || behind)
            && !exempt
            && let (Some(t), Some(r)) = (&self.slices, &self.race)
        {
            Self::place_player_on_reset(v, ResetWorld { specs: &self.specs, w, t, r, road: &self.road, smackables: &self.smackables }, behind);
            self.resets += 1;
        }
        if let (Some(t), Some(r)) = (&self.slices, &self.race) {
            let off_surface = w.collision.find_patch(v.position) & 0xF == 0;
            v.reset_countdown_start(t.slices[r.slice].up.normalize(), off_surface);
        }
        st.asked = asked;
    }
}
