//! The race simulation tick (`simulate`): controller sampling, the vehicle, the opponents, the police and the traffic.

use crate::*;
use nfs_game::track_id::TrackId;
use nfs_physics::vehicle::{ContactKind, RaceState};
mod net_dump;
mod opponents;
mod police;
mod traffic;
mod player;
mod collisions;
mod outcome;

impl App {
    /// **One 32 Hz sample of the controller**, the packer 0x412E70's output as the car reads it
    /// (`replay.md` §2, `Car_applyInput` 0x4991E0): the steering (negated under `MIRROR`, 0x4992D6), the
    /// throttle and brake bytes doubled, the handbrake, and the command code the packer fires on a
    /// press (0x41312F…0x4131E9), the reset key as command **5** (`C1_RESET`) among them: 0x40F7EB reads
    /// it back from `car+0xD8B` for every human car, in the exchange, in a live race and in a playback.
    /// The scripted drive (`follow_road`, autotest only, not the original's) steers the car itself.
    pub(crate) fn controller_sample(
        input: &mut InputState,
        mirror: bool,
        follow_road: bool,
        slices: Option<&SliceTable>,
        race: Option<&RaceProgress>,
        v: &Vehicle,
    ) -> Controls {
        // right = +x in the body frame; rounded, so a pad's packet byte (a multiple of 2/126)
        // comes back whole
        let mut steer = (input.steer() * 126.0).round() as i32;
        if mirror {
            steer = -steer;
        }
        // **TEST GLUE** (not in the original): `NFS_AUTOPILOT=1` with `--follow` drives a windowed race too — the
        // throttle held, the steering below — so a live race (HUD and all) can be filmed without a driver
        if follow_road && nfs_game::config::cfg().nfs_autopilot.is_set() {
            input.press(Action::Throttle);
        }
        if follow_road && let (Some(t), Some(r)) = (slices, race) {
            // pure pursuit on the slice ahead (autotest only; not the original AI)
            let ahead = t.add(r.slice, 4);
            let target = t.slices[ahead].centre;
            let to = v.orientation * (target - v.position); // body-frame vector (rows = axes)
            // PORT-DEVIATION D1 (RE/notes/PORT-DEVIATIONS.md): portable atan2 for the scripted drive (test glue, no original counterpart).
            let angle = nfs_math::portable::atan2f(to.x, to.z.max(0.1));
            steer = ((angle / 0.4).clamp(-1.0, 1.0) * 126.0) as i32;
            // crude speed limit for the scripted drive: ease off above 110 km/h or in sharp bends
            let limit = if angle.abs() > 0.15 { 60.0 } else { 110.0 };
            if v.speed() * 3.6 > limit {
                input.release(Action::Throttle);
                input.press(Action::Brake);
            } else {
                input.release(Action::Brake);
            }
        }
        // the plain group's codes (below); code 16 `C1_SWITCHMUSIC` (F9, 0x411760's `[0x5E970C]`) is the
        // highest of them when pressed, and **0x4136D9** strips it: byte 0 keeps only its handbrake / horn bits
        // (`and al, 7`, so no command goes to the car this sample — a shift pressed in the same sample is lost)
        // and the interface word gets bit 0x40000, `I_MUSIC`'s 0x12 (0x41370D…0x413715). F9 is also
        // `fe.txt`'s `I_MUSIC`, and both set the same bit of one sample, so the music switches once: the bit is
        // given here only when `I_MUSIC` is on another key.
        let command = [
            (Action::ShiftUp, 2u8),
            (Action::ShiftDown, 3),
            (Action::Abort, 4),
            (Action::Reset, 5),
            (Action::AiDrive, 6),
            (Action::SignalLeft, 10),
            (Action::SignalRight, 11),
            (Action::Hazards, 12),
            (Action::Lights, 13),
            (Action::SwitchMusic, 16),
        ]
        .into_iter()
        .fold(0, |code, (a, c)| if input.take_pressed(a) { c } else { code });
        let command = if command == 16 {
            let key = |a: Action| input.binding_of(a).filter(|b| b.kind == 3).map(|b| b.index);
            if key(Action::Music) != key(Action::SwitchMusic) {
                input.pulse(Action::Music);
            }
            0
        } else {
            command
        };
        let mut throttle = input.throttle();
        if follow_road {
            // autotest: ease off above 130 km/h and when steering hard
            if v.speed() > 36.0 || steer.abs() > 80 {
                throttle = throttle.min(0.35);
            }
        }
        // The shape the original's controller packet has (`replay.md` §2): every axis is at
        // most 0x7E and the car doubles it (0x4992CF), so the values the physics sees are even
        // and never exceed 252 / ±126.
        Controls {
            throttle: ((throttle * 126.0) as u8).min(0x7E) * 2,
            brake: ((input.brake() * 126.0) as u8).min(0x7E) * 2,
            steer: (steer / 2).clamp(-63, 63) * 2,
            handbrake: input.held(Action::Handbrake),
            // the packer's plain group fires a command on its press (0x41312F…0x4131E9): code 2
            // `C1_SHIFTUP`, 3 `C1_SHIFTDOWN`, 4 `C1_ABORT`, 6 `C1_AIDRIVE`, 10 / 11 the turn
            // signals, 12 `C1_SIREN` (the hazards), 13 `C1_LIGHTSON`; it walks them in code
            // order and each one pressed overwrites the code (0x413178), so the highest wins.
            // Code 5 `C1_RESET` is one of the codes in every race (PAD-END2): the packer puts the
            // reset press into the packet like the others, `Car_applyInput` copies it to `car+0xD8B`
            // (0x499336) and 0x40F7EB reads it back from there; the recorder (0x4143F0) and the
            // positional block's `+0x03` (0x499216) take the whole byte. The reset request
            // (`tick_player_reset`) reads this sample's command, not the key.
            command,
        }
    }

    /// **The cars' cheat flags** `(RALLY [0x6573F8], HEAVY [0x6573FC], DERBY [0x657400])`: in a network race
    /// the host's, as its stream carried them (`net_flags`; 0x4B4B80 writes the three globals on every
    /// machine and nothing else does), otherwise this machine's own cheat bits 0, 8 and 7.
    fn launch_flags(&self) -> (bool, bool, bool) {
        self.net_launch.flags.unwrap_or((self.cheat_bits & CHEAT_RALLY != 0, self.cheat_bits & CHEAT_HEAVY != 0, self.cheat_bits & CHEAT_DERBY != 0))
    }

    /// **`GameTick` 0x414FF0**: one 64 Hz game tick, run under the tick counter `gGameTick`
    /// (`[0x606AC4]`, [`App::tick`]) and counted **at its end** — `inc [0x606AC4]` at 0x415101 is the
    /// routine's last instruction. So the first tick of a race runs with the counter at 0 (zeroed by
    /// the race init 0x414EB0, 0x414EDF), an even tick with its 32 Hz block; everything inside the tick
    /// reads the value it runs under, and between two ticks (the draw, the HUD, the frame driver) the
    /// counter is the number of ticks done. *(Until 2026-10-22 the port counted first, so its first
    /// tick ran as tick 1 and tick 0 never ran: every car's alive count `+0xDB0` was one 32 Hz step
    /// behind the original's — measured, `REFERENCE-2026-10-22-PA-TRACE.md`.)*
    pub(crate) fn simulate(&mut self) {
        // TEST GLUE: `NFS_PA_TRACE`, the state the last tick left (`pa_trace.rs`)
        self.pa_trace_tick();
        // TEST GLUE: `NFS_PA_FINISH`, the human's lap counter set at a fixed tick (`pa_trace.rs`)
        if let Some(r) = self.race.as_mut() {
            // `<tick>:0` is the race's own lap total (the gdb side's `PA_LAPS=0` reads `[0x6573F0]`), for a series whose rounds differ
            match (super::glue::pa_trace::finish_lap_counter(self.tick).map(|n| if n == 0 { self.num_laps } else { n }), self.slices.as_ref()) {
                // a circuit: the block `+0xB20 != +0x530` of 0x416310 (the lap timed, the finish at 0x4166FF), which the
                // port's `account` runs only on a counted line crossing
                (Some(n), Some(t)) if r.linear.is_none() => r.force_lap_counter(t, n, self.tick, self.num_laps),
                (Some(n), _) => r.laps = n,
                _ => {}
            }
        }
        // TEST GLUE: the tick for the audio's debug lines
        nfs_audio::TRACE_TICK.store(self.tick, std::sync::atomic::Ordering::Relaxed);
        self.game_tick();
        // 0x415101
        self.tick += 1;
        // TEST GLUE: `NFS_AUDIO_DUMP_TICKS`, the offline mix on the game's clock (`pa_trace.rs`)
        if let Some(a) = &self.snd.audio {
            a.offline_game_tick();
        }
    }

    /// The body of [`Self::simulate`]: the tick under `self.tick`, before the count.
    fn game_tick(&mut self) {
        // `COMM_MODE [0x657404]`: 4 for a network race (`Race_setTypeSkillDamage` 0x4EB470, game type 3; the replay of
        // one restores it from the snapshot, `replay.md` §18.15), 0 otherwise — `Car_processInput` divides the pedal
        // bytes by 240 instead of 252 above 0 (0x49E0CA, `nfs_physics::comm`)
        nfs_physics::comm::set(if self.fe.race_game_type == Some(game_type::NETWORK) || self.replay_net.is_some() { 4 } else { 0 });
        // the stability assist's gate 0x49F0D1…0x49F0E1: game type 3 with `COMMSPOSITIONAL` (a positional race; the
        // input-exchange race and a replay of one carry 0, `nfs_physics::comm::positional_network`)
        let positional = self.fe.race_game_type == Some(game_type::NETWORK) && self.net.session.as_ref().is_some_and(|n| n.positional);
        nfs_physics::comm::set_positional_network(positional);
        let (rally_on, heavy_on, derby_on) = self.launch_flags();
        // 0x415060…0x41508E, the race-start SFX fade: in the `[0x606AC0] == 0` part of the tick (0x414FFC),
        // which runs up to and including the tick that sets the flag (tick 448, 0x415056); the fade
        // itself only acts on tick 0 and ticks 17…80. Audio only: the simulation never reads the level.
        if self.tick <= RACE_START_TICK {
            self.snd.audio_settings.race_start_fade(self.tick, &mut self.snd.sfx_registry);
        }
        // diagnostic: `NFS_HUD_KEYS` — a scripted HUD toggle press on its tick
        while let Some(&(t, a)) = self.hud_state.hud_key_script.front()
            && t <= self.tick
        {
            self.hud_state.hud_key_script.pop_front();
            if self.vehicle.is_some() && !self.paused {
                match a {
                    // a network race (`[0x6573E8] == 3`): 0x415110's rules — the notice, the second press leaves
                    ScriptedHudKey::Pause if self.fe.race_game_type == Some(game_type::NETWORK) => {
                        if self.net_pause_press() {
                            self.hud_state.scripted_hud.net_leave = true;
                        }
                    }
                    ScriptedHudKey::Pause | ScriptedHudKey::PauseRestart | ScriptedHudKey::PauseQuit => {
                        // the pause key's own arm (the keyboard handler's), with no dialog up
                        if self.results.is_none() {
                            self.paused = true;
                            self.cam.orbit = Orbit::default();
                            self.hud_state.pause_sel = 0;
                            self.hud_state.pause_confirm = None;
                            self.hud_state.scripted_hud.pause = true;
                            self.hud_state.scripted_hud.restart = a == ScriptedHudKey::PauseRestart;
                            self.hud_state.scripted_hud.quit = a == ScriptedHudKey::PauseQuit;
                        }
                    }
                    ScriptedHudKey::Toggle(k) => self.hud_key(k),
                    ScriptedHudKey::Tap(k) => {
                        self.input.press(k);
                        self.input.release(k);
                    }
                    ScriptedHudKey::Pad(k, true) => self.input.press(k),
                    ScriptedHudKey::Pad(k, false) => self.input.release(k),
                    ScriptedHudKey::Pointer(x, y) => self.fe.cursor = Some((x, y)),
                    ScriptedHudKey::Space => {
                        let answered = self.race_accept();
                        tracing::info!(tick = self.tick, answered, "NFS_HUD_KEYS: space");
                    }
                    ScriptedHudKey::Esc => self.hud_state.scripted_hud.esc = true,
                }
            }
        }
        // **TEST GLUE** (not in the original): `NFS_NET_TELEPORT=<tick>:<slices>[,<tick>:<slices>…]` moves the human car forward along the
        // road by that many slices (6 m each) on that tick, so the remote machine's dead reckoning sees the block jump (the snap arm of 0x4A04A0,
        // `d > 20`). The car keeps its velocity and orientation, the tracker finds its patch on the next tick. In a single-player race it
        // takes a scripted still to a far place of the road (the finish line) without driving there
        if let Some(spec) = nfs_game::config::cfg().nfs_net_teleport.as_str()
            && let (Some(v), Some(t), Some(r)) = (self.vehicle.as_mut(), self.slices.as_ref(), self.race.as_ref())
        {
            for hop in spec.split(',') {
                if let Some((at, n)) = hop.split_once(':')
                    && at.trim().parse::<u64>().ok() == Some(self.tick)
                    && let Some(n) = n.trim().parse::<i32>().ok()
                {
                    let (a, b) = (&t.slices[r.slice], &t.slices[t.add(r.slice, n)]);
                    let lateral = (v.position - a.centre).dot(a.lateral);
                    v.position = b.centre + b.lateral * lateral + Vec3::Y * (v.position.y - a.centre.y);
                    // TEST GLUE (review stills): `NFS_TELEPORT_TURN=1` also turns the car (and its velocity) by the road's change of heading
                    if nfs_game::config::cfg().nfs_teleport_turn.is_set() {
                        let yaw = |f: Vec3| f.x.atan2(f.z);
                        let r = glam::Mat3::from_rotation_y(yaw(b.forward) - yaw(a.forward));
                        v.orientation = r * v.orientation;
                        v.velocity = r * v.velocity;
                    }
                    tracing::info!(tick = self.tick, slices = n, pos = ?v.position, "NFS_NET_TELEPORT: the human car moved ahead");
                }
            }
        }
        // **TEST GLUE** (not in the original): `NFS_TEST_SPEEDHACK=<m/s>[@<tick>]` (LOBBY-AC4, for the server's anti-cheat runs) holds the
        // human car's speed at that value or above (its direction kept) from that tick on (default 2500) -- a speed hack: what this
        // machine then tells the others (and the server records) is impossible for the car it claims. A network race only.
        if self.net.session.is_some()
            && let Some((target, from)) = speedhack_glue()
            && self.tick >= from
            && let Some(v) = self.vehicle.as_mut()
        {
            let s = v.velocity.length();
            if s > 1.0 && s < target {
                v.velocity *= target / s;
            }
        }
        // 0x417010, the first call of `GameTick`'s odd-tick group (0x4150D5 `test al, 1` → 0x4150D9).
        // What it reads — the finish state and `+0xB14` — only the even tick's progress update
        // changes, so testing it here, before this odd tick's work, is the same test
        // diagnostic `NFS_RACE_PLACE=<p>:<tick>`: the player's car flagged finished at that tick,
        // as its line would (state 2, `+0xB14 = tick`), so a scripted race reaches race over and
        // its result pages
        if let Some(at) = race_finish_diagnostic()
            && self.tick >= at
            && self.replay.stream.as_ref().is_none_or(|s| !matches!(s.mode, nfs_game::replay::Mode::Playing | nfs_game::replay::Mode::Exhausted))
            && let Some(r) = self.race.as_mut().filter(|r| !r.finished)
        {
            r.finished = true;
            r.tick = self.tick;
            tracing::info!(tick = self.tick, "NFS_RACE_PLACE: the player flagged finished");
        }
        if self.tick % 2 == 1 {
            self.race_over_check();
        }
        if self.results.is_some()
            && let Some(page) = self.result_pages().get(self.hud_state.pages.page as usize).copied()
            && let (Some(limit), Some(t0)) = (Self::page_timeout(page, self.block_game_type() == Some(game_type::NETWORK)), self.hud_state.pages.open_tick)
            && self.hud_state.pages.seen == Some(self.hud_state.pages.page)
            && self.tick.saturating_sub(t0) > limit
        {
            self.hud_state.pages.open_tick = None;
            self.close_results_page();
        }
        if self.tick % 64 == 1
            && !self.road.opponents.is_empty()
            && let Some(t) = &self.slices
        {
            let laps = self.num_laps as f32;
            let m = |p: f32| (p.min(laps) * t.lap_len as f32 * 6.0).round_ties_even() as i32;
            self.hud_state.hud_metres = std::iter::once(self.race.as_ref().map_or(0, |r| m(r.progress)))
                .chain(self.road.opponents.iter().map(|o| m(o.progress.progress)))
                .collect();
        }
        // the track's particle systems run on the 64 Hz clock (0x4689C0 → 0x4551E0)
        if self.track_particles.is_none()
            && !self.track_particle_defs.is_empty()
            && let Some(w) = self.world.as_ref()
        {
            let level = self.special_fx_level();
            let budget = [0, 100, 200, 256][level];
            let mut p = nfs_game::track_particles::TrackParticles::new(std::mem::take(&mut self.track_particle_defs), &w.emitters, self.traffic_seed, budget);
            // every car's effect set (0x43EE10 from each `R3DCar`'s constructor, 0x437A1E), made on
            // a car's first drive — the same empty, silent state the constructor leaves
            self.car_effects = Some(nfs_game::car_effects::CarEffects::new(std::mem::take(&mut self.car_effect_defs), budget));
            tracing::info!(emitters = w.emitters.len(), systems = p.systems(), flares = w.flares.len(), "track effects");
            // the weather layer, made by the track load (0x469092 → 0x458C90) and primed by the
            // pass (0x4690AF → 0x459260) with the new sky's values at slice 0 (`weather_strengths_at`)
            let (snow, rain) = self.weather_strengths_at(0);
            // (a restart or the replay primes the layer it kept: `weather_kept`)
            let wx = match self.ambient.weather_kept.take() {
                Some(mut wx) => {
                    wx.prime(snow, rain, p.rng_mut(), &mut self.fe_rng);
                    wx
                }
                None => nfs_game::weather::Weather::new(level, snow, rain, p.rng_mut(), &mut self.fe_rng),
            };
            tracing::info!(snow, rain, snow_n = wx.snow.count(), rain_n = wx.rain.count(), "weather");
            self.ambient.weather = Some(wx);
            self.track_particles = Some(p);
        }
        if let Some(p) = self.track_particles.as_mut() {
            p.step(self.draw_distance);
        }
        self.render_prev = Some((self.car_pos, self.car_rot));
        self.local_prev = Some(self.local_pose);
        // PORT-DEVIATION D8 (PORT-DEVIATIONS.md) [the original draws the last tick, 0x483590 / 0x470E90]: the smackables' previous pose, render state only
        self.smackables.snapshot_prev();
        let steer4 = |v: &nfs_physics::vehicle::Vehicle| [v.wheels[0].steer, v.wheels[1].steer, v.steer_smoothed[0], v.steer_smoothed[1]];
        self.road.player_steer_prev = self.vehicle.as_ref().map(steer4);
        // (the previous-pose lists keep their buffers: cleared and refilled in the same order)
        self.road.opp_steer_prev.clear();
        self.road.opp_steer_prev.extend(self.road.opponents.iter().map(|o| steer4(&o.vehicle)));
        self.road.opp_prev.clear();
        self.road.opp_prev.extend(self.road.opponents.iter().map(|o| {
            (
                o.vehicle.draw_origin(),
                Quat::from_mat3(&o.vehicle.orientation.transpose()).normalize(),
            )
        }));
        let net_seats = self.net_step();
        // the input exchange's samples for this tick (`net_step` latched them at an even tick)
        let exchange_in = self.exchange_in.take();
        // **Input exchange: registration order** (`network.md` §11.18). The port keeps the local car
        // first and the seats after it; the original's arrays (`0x5E8B34[]`, `0x5E8E2C[]`, `0x5E8B88[]`
        // …) are in the order the cars were created, by race index, the same on every machine. Empty
        // outside an exchange race, where `reg_of` is the identity.
        let exch_order: Vec<HumanCar> = exchange_in.as_ref().map(|x| x.humans(self.road.opponents.len())).unwrap_or_default();
        let n_seat_cars = self.road.opponents.len();
        // a **positional** race's human cars in registration order, for the traffic's lists only
        let pos_order: Vec<HumanCar> = if exchange_in.is_none() { self.positional_human_order() } else { Vec::new() };
        // the seats' horns (`car+0xD86`) of a positional race: the block's bit 1, the local pad's before the
        // first block, 0 for a stale car (`SeatArm::horn`)
        let pos_seat_horns: Vec<bool> = match self.net.session.as_ref() {
            Some(n) if !pos_order.is_empty() => {
                let local_horn = self.live_horn();
                (0..self.road.opponents.len()).map(|k| n.seat_arm(k).horn(local_horn)).collect()
            }
            _ => Vec::new(),
        };
        let view = self.camera_view();
        // whether the camera key steps the replay's own nine ids (`replay.md` §8) — taken before
        // the car is borrowed
        let replay_camera = self.replay_view().is_some();
        let fx_marks = self.choice_index(choice::GRAPHICS_SPECIAL_FX).is_none_or(|(i, _)| i >= 2);
        // force feedback (output only, `RE/notes/force-feedback.md`): the five levels, read before the car is borrowed
        self.ff_levels = self.ff_levels();
        let ff_replay = self.replay.stream.as_ref().is_some_and(|s| matches!(s.mode, nfs_game::replay::Mode::Playing | nfs_game::replay::Mode::Exhausted));
        // what the sections of the 32 Hz block read of the above (`TickCtx`)
        let ctx = TickCtx { rally_on, heavy_on, derby_on, ff_replay, view, replay_camera, net_seats, exchange_in, exch_order, n_seat_cars, pos_order, pos_seat_horns };
        // …and what one section hands on to a later one (`TickState`)
        let mut st = TickState::default();
        // the test glue: scripted placements of the cars (it borrows the car and the world itself)
        self.apply_tick_glue();
        if self.tick % 2 == 0 {
            // the non-player cars' collision events of this tick, in the order they happen, for
            // their sound queues (`car+0x1110`, 0x40F740) — committed after the collision pass
            // (`App::ai_hits_buf`: the buffer is drained whole by `tick_ai_sound_queues`, so a tick starts with it empty)
            let mut ai_hits = std::mem::take(&mut self.ai_hits_buf);
            self.tick_controls(&ctx, &mut st);
            // **The even tick, in the original's order** (`GameTick` 0x414FF0, `traffic.md` §17.5d):
            // `0x416140`, `Collide_beginTick` 0x498220, then **the AI pass `0x406720`** (0x4150A9),
            // then **the Sc32 list** (0x4150B4), then `0x417800`; the Sc64 list runs every tick.
            //
            // The AI pass walks `0x5E6774[]` / `0x5E8B34[]` in racer-slot order (0x40672C…0x406785)
            // — the humans, the opponents (slot `nPlayers + i`), the cops (from `nPlayers + nOpp`,
            // 0x4ED103 / 0x4ED1ED), the traffic — and calls each `AIHigh`'s update (`call [vt+0]`,
            // 0x40677B). An `AIHigh_Opponent` runs its physics inside it: `AIState_Racing::update`
            // 0x40CA20 writes the input bytes and calls `Car_simulate` 0x49FD30 (0x40CA6F, its only
            // call site), and its Sc32 slots `+0xE0C` / `+0xE1C` hold 0x408360, which returns at once
            // for a racer (0x408366). So an opponent's decision and step stay together, in slot
            // order. Everything else only decides here: the human's perp update (0x405690 →
            // `tickHeat` 0x405D70), a cop's `AIHigh_Cop::update` 0x403E40 and a traffic car's
            // `AIHigh_Traffic::update` 0x406020 write targets, and their motion is on the Sc32 list.
            //
            // The Sc32 list (`Cars_create` 0x411277…0x411349 inserts each car's entries in slot order,
            // `0x414C30` puts an entry after every one of equal priority): priority 6 `+0xE0C`
            // (0x49AF70, the tracker), 0x15 `+0xE14` (the human's controller copy 0x4991E0), 0x1E
            // `+0xE1C` then `+0xE20` per car (the human's `Car_simulate` and `Car_ground`; the
            // cops' and the traffic's drive 0x408360), 0x28 `+0xE2C` (the collision pass 0x498FF0),
            // 0x32 `+0xE30` (0x410280, the post-impact pass). So the player steps after every AI
            // decision of the tick, which therefore sees the player as the tick began.
            //
            // **What `0x417710` will sort on** (AI-STEER-COPS, `REFERENCE-2026-10-31-AI-STEER-COPS.md`): `car+0xAF8` is written by the progress pass 0x4169B0 *after*
            // `0x417800` of the same even tick (the orig_co1 trace: the human's `+0xAF8` steps at 526 and the places change only at 528; an opponent and the human that cross a
            // slice in the same tick never swap), so the sort reads the values the previous even tick wrote. The port writes the opponents' progress in the AI pass
            // and in `tick_opponent_grounds`, before the sort — keep the values as the tick began.
            self.opp_sort_keys = self.road.opponents.iter().map(|o| o.progress.progress - o.progress.lap_times.len() as f32).collect();
            self.refresh_racer_eds();
            self.tick_ai_opponents(&ctx, &mut st);
            self.tick_ai_police(&ctx);
            self.tick_ai_traffic(&ctx, &mut st);
            self.tick_player_step(&ctx, &st);
            self.tick_opponent_grounds(&mut st);
            let mut ground_event = None;
            self.tick_step_sounds(&mut ground_event);
            self.tick_trackside_and_skill(&ctx);
            self.tick_cop_and_traffic_drive(&st);
            // The collision pass 0x498FF0 (priority 0x28 on the 32 Hz list, behind the drive (6) and
            // the ground contact (0x1E) of all cars, `traffic.md` §21.5): car by car in `0x5E8B34`
            // order — the human, the opponents, the cops, the traffic (0x4ECF00) — each car's own
            // walls (0x495020) and props (0x498DE0) behind `car+0x7C` (every body's, 0x49B525), then
            // its pairs with every car already done this tick (`0x628CDC[]`, 0x4980D0's first round
            // per pair — `nfs_physics::vehicle::collide_pair`), then the car joins the list.
            // *(Until 2026-09-26 the port collided the human's and the opponents' walls in their own
            // steps, ran the opponent pairs after the cops' and the traffic's, gave the traffic no
            // walls and no pairs among themselves — the "approximation of the pass itself".)*
            let ci = self.collision_inputs(&ctx);
            self.tick_collide_racers(&ctx, &ci, &mut ai_hits, &mut ground_event);
            self.tick_collide_police(&ctx, &ci, &mut ai_hits, &mut ground_event);
            self.tick_collide_traffic(&ctx, &ci, &mut ai_hits, &mut ground_event);
            self.tick_collide_smackables(&ctx, &ci, &mut ai_hits, &mut ground_event);
            self.tick_player_contact(&ctx, ground_event);
            self.tick_ai_sound_queues(&mut ai_hits);
            // `Car_postImpact` 0x410280's loop producers (priority 0x32): their roof-scrape draws are on this even tick
            let exch_humans_now = self.exch_human_order();
            self.tick_loop_producers(exch_humans_now);
            self.ai_hits_buf = ai_hits;
            self.tick_ai_sparks();
            self.tick_player_reset(&ctx, &mut st);
            self.tick_opponent_resets(&ctx, &st);
            self.tick_traffic_post_impact(&ctx);
            // `0x417800` runs after the whole Sc32 list of an even tick (the drive and `Car_simulate` at 0x1E, the collision
            // pass 0x28, the post-impact pass 0x32), so `car+0xED0` / `car+0xEC0` are measured with the position and velocity
            // THOSE left, against the frame block and slice the priority-6 tracker had (`RacerEd`, refreshed before the step).
            // Live, alps cop + traffic trace (PA-COPS 2026-10-24): taking both from the start of the tick left the tracker's
            // lateral difference 5e-4 off from tick 1042 (an airborne human, ed0 12 mm off at 1020) and the speed one pair
            // stale (a wall hit at 1256 reached the original's `car+0xEC0` in the same tick); after this the cop follows the
            // original within 6e-5 m/s over 30 s and `[0x5E6674]` matches on every tick
            if self.tick % 2 == 0 {
                if let Some(v) = self.vehicle.as_ref() {
                    self.road.human_ed.measure(v);
                }
                for (e, o) in self.road.opp_ed.iter_mut().zip(&self.road.opponents) {
                    e.measure(&o.vehicle);
                }
                // 0x4179C4…0x417A08, after 0x417710's sort and before 0x40B390: while the AI list `0x5E8AEC[]` holds any
                // car (`[0x5E8E28]`, counted by 0x40F160 for every opponent, traffic car and cop), the shared word steps
                // `[0x5E8C00]→car+0xD94 / 16` times (the steering, `cdq; and edx,0xF; add; sar 4` — toward zero), none
                // at 0 or below: steering right burns draws (live, PHYS-SCEN2 `night` / `roll`: one draw more from the
                // human's first steering tick)
                let ai_cars = !self.road.opponents.is_empty() || self.road.traffic.as_ref().is_some_and(|t| !t.cars.is_empty()) || self.road.police.as_ref().is_some_and(|p| !p.cars.is_empty());
                if ai_cars && let Some(v) = self.vehicle.as_ref() {
                    for _ in 0..v.steer / 16 {
                        nfs_game::rng::rand16();
                    }
                }
            }
            self.tick_race_order(&ctx);
            self.tick_quick_knockout(&st);
            self.tick_derby_outcomes(&ctx);
            self.tick_race_progress(&ctx);
            self.tick_camera_key(&ctx);
        }
        if self.world.is_none() || self.vehicle.is_none() {
            return;
        }
        self.tick_integrate64(&ctx, fx_marks);
        self.tick_pose_and_camera_history();
        self.tick_net_dump();
        // **The audio update `0x4A8120` runs on the odd tick only** — `GameTick` 0x414FF0 calls it
        // at 0x4150E3 behind `test byte [gGameTick], 1 ; je` (0x4150D5), after the even tick's
        // physics and AI (`timing.md` §7): 32 Hz. Everything below is that update — the slot table
        // 0x4A7DC0, the slot cars 0x4A7080 (engines, honk timers, sirens, queue drains), the
        // player 0x4A7660 (engine, horn, loops, the one-shot gate's decay 0x4AA056, the ambience
        // 0x4AEF30 its `(tick >> 1) & 3` quarter assumes) — so its per-update counters (the ±8
        // layer slew, the gate, the reverb's 100 → 68 → 36 → 8 fade, the honk timers) run at the
        // original's rate. *(Until 2026-09-26 the port ran it on every 64 Hz tick: twice as fast.)*
        if self.tick % 2 == 0 {
            self.replay_tick();
            return;
        }
        // the listener is the camera slot as this tick's `Sc64` step left it (0x463C30 before 0x4A8120, 0x4150C8 / 0x4150E3)
        let render_camera = self.camera;
        if let Some((eye, target)) = self.audio_listener_pass() {
            self.camera.position = eye;
            self.camera.target = target;
        }
        self.simulate_audio(view);
        self.camera = render_camera;
        self.replay_tick();
    }

    /// **The 64 Hz tail's integrators** (see [`Self::simulate`]): the cops and the traffic, the player's and the opponents' `step64`, the skid marks, the smackables. Moved out of `game_tick` unchanged.
    fn tick_integrate64(&mut self, ctx: &TickCtx, fx_marks: bool) {
        let Some(v) = self.vehicle.as_mut() else {
            return;
        };
        // police move on the same 64 Hz integrator as traffic
        if let (Some(pol), Some(t)) = (self.road.police.as_mut(), self.slices.as_ref()) {
            self.road.police_prev.clear();
            self.road.police_prev.extend(pol.cars.iter().map(|c| {
                (
                    c.draw_origin(),
                    Quat::from_mat3(&c.orientation.transpose()).normalize(),
                )
            }));
            // the ground contact is the 32 Hz `Police::ground`; without a world the slice's height
            pol.integrate_tick(t, 1.0 / 64.0, self.world.is_some(), Some(self.tick));
        }
        // traffic is integrated at 64 Hz from the velocity the AI wrote on the last 32 Hz tick
        if let (Some(tr), Some(t)) = (self.road.traffic.as_mut(), self.slices.as_ref()) {
            self.road.traffic_prev.clear();
            self.road.traffic_prev.extend(tr.cars.iter().map(|c| {
                (
                    c.draw_origin(),
                    Quat::from_mat3(&c.orientation.transpose()).normalize(),
                )
            }));
            // `[0x5B2828]`, the integrator's fixed dt; the collision grid gives the cars the ground
            // contact `Car_installHandlers` leaves them with (`car+0xE20`, §14.1)
            let grid = self.world.as_ref().map(|w| &w.collision);
            tr.integrate_tick(t, 1.0 / 64.0, grid, Some(self.tick));
            self.road.traffic_spin.resize(tr.cars.len(), 0.0);
            for (sp, c) in self.road.traffic_spin.iter_mut().zip(tr.cars.iter()) {
                *sp = if c.active {
                    *sp + c.speed / TICKS_PER_SEC_F32 / 0.32
                } else {
                    0.0
                };
            }
        }
        v.step64(&self.specs);
        let exchanging = self.net.session.as_ref().is_some_and(|n| n.exchanging());
        for (oi, o) in self.road.opponents.iter_mut().enumerate() {
            o.vehicle.step64(&o.specs);
            // **0x49B8E0's network hook** (0x49B9AB…0x49B9EC), after the orientation step: a remote
            // car of a positional race, whose class 0x490140 is at most 2 (a player who has left keeps
            // its car where it stopped) — `NetPlay::apply` holds the other gates (`car+0xDAC`, `+0x70`)
            if ctx.net_seats.contains(&oi)
                && !exchanging
                && let (Some(n), Some(w)) = (self.net.session.as_mut(), self.world.as_ref())
                && !n.seat_race_index(oi).is_some_and(|i| n.link_quality(i, self.tick as u32).gone())
            {
                // the retrack's walk goes toward the car's slice centre (the tracker's slice, `slice + 4`)
                let centre = self.slices.as_ref().and_then(|t| t.slices.get(o.progress.slice)).map(|sl| sl.centre);
                n.apply(oi, &mut o.vehicle, netplay::SeatApply { specs: &o.specs, grid: &w.collision, centre, slice: o.progress.slice, tick: self.tick });
                remote_dump(self.tick, oi, &o.vehicle, n);
                // 0x49B9FC: the tail of 0x49B8E0 rebuilds the stored world points whether the apply ran or not
                o.vehicle.refresh_net_points();
            }
            // the re-orthonormalisation is the car's own countdown `car+0x80` in its 64 Hz step
            // (0x49BA01…0x49BA1D, `Vehicle::integrate64`) — *(corrected 2026-10-22 by the live trace: the
            // port ran it on every 32nd game tick from tick 0)*
        }
        // the skid marks, per wheel (0x4A2880 from the 64 Hz position step 0x49B84F, which
        // skips only the smackables, `car+0x52C & 0x80` — the traffic and the cops run it too,
        // `ai.md` §6 corrected 2026-09-25). **Every tick, after the car's move**: 0x49B7A0 is the
        // Sc64 integrator (`car+0xE24`), and it adds `vel/64` to the body and the four contacts
        // `wheel+0x40` (0x49B7F5…0x49B84C) before it calls 0x4A2880 — so the emitters' counter, the
        // commit every eighth call and the head pair all run at 64 Hz. *(Until 2026-09-26 the port
        // fed them on the even tick only, before the move: half the calls, a pair every 1/4 s.)*
        // The cars' order is the Sc64 list's at priority 0x1E — `+0xE24` inserted car by car in
        // `0x5E8B34` order (`Cars_create` 0x411277…0x411349, 0x414C30 after every equal
        // priority, `traffic.md` §17.5e): the human, the opponents, the cops, the traffic, as
        // here; the traffic's and the cops' contacts are moved by `vel/64` in their own
        // integrators (`TrafficSet::integrate_tick`, `Police::integrate_tick`). The emitter 0x478F30 is gated by
        // `byte [0x6197E7]`, which 0x44ED10 sets only when `SPECIALFX` is 2 or 3 (0x44EE93,
        // 0x44EEDC; `fe.txt` ships 3) — `fx_marks`, above. The point is `wheel+0x40`, the ground
        // contact `(probe.x, h_i, probe.z)` (`suspension-collision.md` §2) — the port's hub
        // position less its ride height. The traffic's and the cops' wheels are their bodies'
        // (`Car_ground` on `TrafficSet::bodies` / `CopCar::body`, 2026-09-26): their zone word
        // and contact come from `Susp_update`, their slip `wheel+0xB8` stays 0 (only
        // `Car_simulate` 0x49FD30 writes it, which they do not run — `sfx.md` §4.2), so they
        // mark only the kinds 0x4A2880 emits regardless of slip (surface 9, water / wet 1)
        if fx_marks {
            let feed = |skid: &mut nfs_game::skidmarks::SkidMarks, base: usize, car: &nfs_physics::vehicle::Vehicle, tyre_mm: f32| {
                // `car+0x348`, the travel direction `Car_ground` keeps (the forward row at rest)
                let dir = car.travel_dir;
                for (i, w) in car.wheels.iter().enumerate() {
                    skid.set_width(base + i, nfs_game::skidmarks::half_width(tyre_mm, true));
                    // 0x4A2880 reads the wheel's whole zone word (`wheel+0x8C`) — `== 9`, `== 6`, `== 1`,
                    // and hands it on as the kind, which 0x478F30 masks `& 0xF` only to index its
                    // colours (0x478F99)
                    let (strength, kind, a, b) = nfs_game::particles::wheel_input(i < 2, w.zone as usize, w.wet, w.slip);
                    let ground = w.world_pos - Vec3::Y * car.ride_height;
                    skid.emit(base + i, &nfs_game::skidmarks::WheelMark { ground, strength, kind, dir, a, b });
                }
            };
            feed(&mut self.skid, 0, v, self.specs.tyre_width_mm);
            for (k, o) in self.road.opponents.iter().enumerate() {
                feed(&mut self.skid, 4 + 4 * k, &o.vehicle, o.specs.tyre_width_mm);
            }
            let mut base = 4 + 4 * self.road.opponents.len();
            if let Some(pol) = &self.road.police {
                for c in pol.cars.iter() {
                    if c.active {
                        feed(&mut self.skid, base, &c.body, c.specs.tyre_width_mm);
                    }
                    base += 4;
                }
            }
            if let Some(tr) = &self.road.traffic {
                let tyre = tr.specs.as_ref().map_or(self.specs.tyre_width_mm, |s| s.tyre_width_mm);
                for (c, b) in tr.cars.iter().zip(tr.bodies.iter()) {
                    if c.active {
                        feed(&mut self.skid, base, b, tyre);
                    }
                    base += 4;
                }
            }
        }
        self.smackables.integrate();
    }

    /// **The player's draw pose and the camera history** (`Sc64`, 0x463C30) of this tick. Moved out of `game_tick` unchanged.
    fn tick_pose_and_camera_history(&mut self) {
        let Some(v) = self.vehicle.as_ref() else {
            return;
        };
        // (the player's re-orthonormalisation: its own `car+0x80` countdown in `integrate64`)
        self.car_pos = v.draw_origin();
        self.car_rot = Quat::from_mat3(&v.orientation.transpose()).normalize();
        // a network replay's viewed car (`[0x606858]`): the camera follows that human's car, not the recorded
        // machine's own. The recorded machine's own car keeps its pose for the draw (`local_pose`): whether
        // the "followed car" arms of the car model (0x465D80(0)) follow the viewed car is [`Self::followed_seat`].
        // The HUD's gauges keep reading the recorded machine's car, as the original's do: the readers of the
        // viewed car `[0x606858]` are the trackside camera sweep 0x413BFE, the commands 9 / 10 (0x414953,
        // 0x4149CF), their writers 0x413D09 / 0x413E6D / 0x413F86 / 0x413FB3 and the followed-car test 0x465DA0;
        // every gauge reads `[0x65741C]` (`replay.md` section 18.15) — settled, AC 2026-09-30.
        self.local_pose = (self.car_pos, self.car_rot);
        if let Some(k) = Self::viewed_seat_of(self.replay_net.as_ref(), self.replay_view)
            && let Some(o) = self.road.opponents.get(k)
        {
            self.car_pos = o.vehicle.draw_origin();
            self.car_rot = Quat::from_mat3(&o.vehicle.orientation.transpose()).normalize();
        }
        // the pose this tick's camera update would read (`Sc64`, 0x463C30), with the viewed
        // car's body lift the draw adds (`viewed_lift`)
        {
            let lift = match Self::viewed_seat_of(self.replay_net.as_ref(), self.replay_view) {
                Some(k) => self.road.opponents.get(k).map_or(0.0, |o| o.vehicle.body_lift),
                None => v.body_lift,
            };
            let (slice, wrong_way) = self.race.as_ref().map_or((0, false), |r| (r.slice, r.wrong_way_ticks > 0));
            self.cam.cam_hist.push_back(CamTick {
                // (tagged with the count after this tick, as the frame's camera pass counts the ticks done)
                tick: self.tick + 1,
                pos: self.car_pos + self.car_rot * Vec3::Y * lift,
                rot: self.car_rot,
                v_local: v.v_local,
                half_z: v.half_extents.z,
                slice,
                wrong_way,
                velocity: v.velocity,
                cos_tilt: v.cos_tilt,
            });
            // the audio update's copy of the slot steps against the same ticks (`audio_listener_pass`)
            if let (Some(s), Some(h)) = (self.audio_cam.as_mut(), self.cam.cam_hist.back().copied()) {
                s.slot.cam_hist.push_back(h);
                while s.slot.cam_hist.len() > 64 {
                    s.slot.cam_hist.pop_front();
                }
            }
        }
    }

    /// **The non-player cars' sound queues** (see [`Self::simulate`]): each body's landing, roll-over and crash flags, the body-ground events and the tick's collision events (`ai_hits`), queued in the order the original pushes them. Moved out of `simulate` unchanged.
    fn tick_ai_sound_queues(&mut self, ai_hits: &mut Vec<(AudioCar, nfs_audio::sfx::QueuedSfx)>) {
        // The non-player cars' sound queues, in the order the original pushes (§4 of sfx.md):
        // `Car_ground`'s landing / roll-over (0x49C1E6 / 0x49C0DE, priority 0x1E), `Damage`'s
        // crash (0x494500, inside the collision pass), then 0x40F740's collision one-shot in
        // `Car_postImpact` 0x410280 (priority 0x32). The loops (0x40FFF0) are produced in the
        // audio pass. The cars' own flags are outputs only; taking them changes no physics.
        {
            let q = &mut self.snd.ai_sfx;
            // `Car_ground`'s body–ground event words, held until the tick's contacts are known:
            // a wall, prop or car contact of the same car writes `car+0x438` after it, and
            // 0x40F740 pushes one event per tick from the last word
            let mut grounds: Vec<(AudioCar, f32, usize)> = Vec::new();
            let mut take = |key: AudioCar, b: &mut nfs_physics::vehicle::Vehicle| {
                if let Some((effect, nibble)) = b.ground_sound.take() {
                    grounds.push((key, effect, nibble));
                }
                let e = q.entry(key).or_default();
                if let Some(closing) = b.landing_sound.take() {
                    e.push(nfs_audio::sfx::QueuedSfx::Landing { closing });
                }
                if std::mem::take(&mut b.rollover_sound) {
                    e.push(nfs_audio::sfx::QueuedSfx::Crash);
                }
                if std::mem::take(&mut b.crash_sound) {
                    e.push(nfs_audio::sfx::QueuedSfx::Crash);
                }
            };
            for (oi, o) in self.road.opponents.iter_mut().enumerate() {
                take(AudioCar::Opponent(oi), &mut o.vehicle);
            }
            if let Some(pol) = self.road.police.as_mut() {
                for (i, c) in pol.cars.iter_mut().enumerate() {
                    take(AudioCar::Police(i), &mut c.body);
                }
            }
            if let Some(tr) = self.road.traffic.as_mut() {
                for (i, b) in tr.bodies.iter_mut().enumerate() {
                    take(AudioCar::Traffic(i), b);
                }
            }
            for (key, effect, nibble) in grounds {
                let replaced = ai_hits.iter().any(|(k, _)| *k == key);
                tracing::debug!(car = ?key, effect, nibble, replaced, "ai body-ground event (0x40F740 kind 3)");
                if !replaced {
                    q.entry(key).or_default().push_ground_impact(nfs_audio::sfx::QueuedSfx::Ground { effect, nibble });
                }
            }
            for (key, e) in ai_hits.drain(..) {
                q.entry(key).or_default().push_impact(e);
            }
            // each car's 0x40F740: its tick's one collision event from its contact slot
            for e in q.values_mut() {
                e.commit_impact();
            }
        }
    }

    /// **The other cars' sparks** (see [`Self::simulate`]): each opponent's, cop's and traffic car's contact word and magnitude, taken and cleared, fire the sparks (`0x40F740` → `0x43F4C0`). Moved out of `simulate` unchanged.
    fn tick_ai_sparks(&mut self) {
        // the other cars' sparks (0x40F740 → 0x43F4C0, as the player's above): each body's tick
        // word and magnitude, taken and cleared
        {
            let mut fired: Vec<(usize, Vec3, Vec3, Vec3)> = Vec::new();
            let n_opp = self.road.opponents.len();
            let n_pol = self.road.police.as_ref().map_or(0, |p| p.cars.len());
            let mut check = |k: usize, b: &mut nfs_physics::vehicle::Vehicle| {
                let (mag, kind) = b.take_contact();
                if matches!(kind, ContactKind::Ground | ContactKind::Wall) && mag > 1.5 {
                    fired.push((k, b.last_contact, b.velocity, b.position));
                }
            };
            for (i, o) in self.road.opponents.iter_mut().enumerate() {
                check(1 + i, &mut o.vehicle);
            }
            if let Some(pol) = self.road.police.as_mut() {
                for (i, c) in pol.cars.iter_mut().enumerate() {
                    check(1 + n_opp + i, &mut c.body);
                }
            }
            if let Some(tr) = self.road.traffic.as_mut() {
                for (i, b) in tr.bodies.iter_mut().enumerate() {
                    check(1 + n_opp + n_pol + i, b);
                }
            }
            if let Some(fx) = self.car_effects.as_mut() {
                for (k, contact, velocity, position) in fired {
                    tracing::debug!(car = k, "sparks: a car's contact word (0x40F740)");
                    fx.sparks(k, contact, velocity, position, self.camera.position);
                }
            }
        }
    }

    /// **The camera key and the end of the 32 Hz input step** (see [`Self::simulate`]): `I_CYCLECAMERA` steps the car's own camera list (not in a replay, not while the opening animation runs), then the input's tick ends. Moved out of `simulate` unchanged.
    fn tick_camera_key(&mut self, ctx: &TickCtx) {
        let replay_camera = ctx.replay_camera;
        // taken once: `take_pressed(..) && replay_camera` consumed the press before testing the
        // replay, so outside a replay the `else if` below never saw it (since f5d06f8c)
        let camera_next = self.input.take_pressed(Action::CameraNext);
        if camera_next && replay_camera {
            // In a replay `RaceFrame` skips bit 0x17 (`[0x5E99F4] >= 2`, 0x415ACA): the key does
            // nothing, and the replay's nine ids step only by command 8, the bar's cam cell
            // (`replay_bar_apply_press`). *(Corrected 2026-09-26: the port stepped them with this key,
            // "which key is UNKNOWN (§15)"; no key reaches the replay's commands at all — they
            // are the HUD dialogs' answers, 0x425EF0.)*
        } else if camera_next && self.cam.anim_cam != AnimCamSlot::Off {
            // 0x465A60 returns at once while the slot is on `AnimCam` (`cmp ax, 0xE; je
            // 0x465CE2`, 0x465ABF): the opening animation cannot be cycled away
        } else if camera_next {
            // `I_CYCLECAMERA`: step through the car's own camera list (`car[0].camera`)
            let n = self.camera_cycle.len().max(1) as u8;
            let driver = nfs_game::camera::view::DRIVER;
            let has_driver = self.driver_cam.is_some();
            // 0x465A60 re-runs the slot's reset (settle count 0x32, 0x465BB1; the offset seed 0x465B1A when the old
            // view is outside 2…7) whatever view the list lands on
            self.slot_key_enters = self.slot_key_enters.wrapping_add(1);
            self.camera_mode = (self.camera_mode + 1) % n;
            if !has_driver && self.camera_cycle.get(self.camera_mode as usize) == Some(&driver)
            {
                self.camera_mode = (self.camera_mode + 1) % n;
            }
        }
        self.input.end_tick();
    }
}

/// What the sections of one tick's 32 Hz block (`App::simulate`) read and do not change: the cheat flags of
/// the launch, the input exchange's samples and the registration order of the human cars, all taken before
/// the car is borrowed.
struct TickCtx {
    rally_on: bool,
    heavy_on: bool,
    derby_on: bool,
    /// a replay is playing back or has run out (`[0x5E99F4] >= 2`)
    ff_replay: bool,
    /// the camera view id, and whether the camera key steps the replay's own nine ids
    view: u16,
    replay_camera: bool,
    /// the seats `net_step` found driven by a remote machine (a positional race)
    net_seats: Vec<usize>,
    exchange_in: Option<ExchangeIn>,
    exch_order: Vec<HumanCar>,
    n_seat_cars: usize,
    pos_order: Vec<HumanCar>,
    pos_seat_horns: Vec<bool>,
}

impl TickCtx {
    /// the registration index of a car by the port's storage index (0 = the local car, `1 + k` = seat
    /// `k`, the rest — cops, traffic — after the racers, unchanged)
    fn reg_of(&self, s: usize) -> usize {
        if self.exch_order.is_empty() || s > self.n_seat_cars {
            return s;
        }
        let want = if s == 0 { HumanCar::Local } else { HumanCar::Seat(s - 1) };
        self.exch_order.iter().position(|h| *h == want).unwrap_or(s)
    }
}

/// The collision pass's per-tick inputs (`App::collision_inputs`).
struct CollisionInputs {
    /// `if ([0x657408] == 0 || [0x65740C] == 0)` fails: no car meets another
    no_carcol: bool,
    /// `.TINYCAR`'s divisor of a car's collision mass
    tiny_k: f32,
    player_mass: f32,
    /// every opponent's collision-mass factor
    opp_k: Vec<f32>,
}

/// What a section of the 32 Hz block hands on to the later ones (`App::simulate`).
#[derive(Default)]
struct TickState {
    /// the controller sample the car reads this tick (`tick_controls`)
    controls: Controls,
    /// the opponents that completed a lap this tick, for the Quick Knockout cut (`tick_ai_opponents`)
    ko_laps: Vec<(usize, u32)>,
    /// the remote cars of a positional race whose `Car_simulate` runs this tick on the wire's controls
    remote_steps: Vec<(usize, u32, Controls)>,
    /// the AI opponents whose `Car_ground` (Sc32 `+0xE20`) is still to run this tick, in slot order
    /// (`tick_opponent_grounds`, after the humans' steps)
    opp_grounds: Vec<(usize, usize)>,
    /// the player's pose as the traffic's AI pass took it, which the traffic's drive reads too (`tick_ai_traffic`)
    traffic_reference: Option<Reference>,
    /// the player asked for a reset (the key, the exchange's command 5 or the scripted bot), which a remote
    /// car of a positional race shares (`tick_player_reset`)
    asked: bool,
}

/// The human's lateral `car+0xED0` and speed `car+0xEC0` as the original keeps them: `0x417800` (after the Sc32 list of an
/// even tick, before the Sc64 integrators) measures them against the human's frame block `car+0x3B8…` (the slice vectors of
/// the last patch-zone change, 0x499520) and the AI pass of the next even tick reads that value — two ticks stale. This
/// keeps the frame with a shadow tracker run at the same position the human's own tracker 0x49AF70 sees (priority 6,
/// before the step); the values themselves are measured after the tick's Sc32 list, with the position and velocity it left
/// (`centre` is the tracker's slice of the refresh).
///
/// The opponents keep the same record (`RoadCars::opp_ed`): an opponent's tracker 0x49AF70 is the first call of its
/// `AIState_Racing::update` 0x40CA20, at the position the tick began with, and 0x417800 measures it after the Sc32 list
/// like the human's. `span` is `car+0x538` (0x41782F → 0x417680, [`nfs_game::lanes::road_half_span`]) of the same
/// moment, `slice` the `car+8` 0x40EBB0 puts the lane (`car+0x1020`) and the lane mask (`car+0xEA8`) on.
pub(crate) struct RacerEd {
    pub(crate) tracker: nfs_physics::collision::PatchTracker,
    pub(crate) frame: [Vec3; 3],
    pub(crate) values: Option<(f32, f32)>,
    /// the centre of the tracker's slice (`car+8`) of the last refresh
    pub(crate) centre: Vec3,
    /// `car+8` of the last refresh
    pub(crate) slice: usize,
    /// `car+0x538` of the last measurement
    pub(crate) span: f32,
    /// the forward vector (record `+0x1C`) of the tracker's slice `car+8` of the last refresh
    pub(crate) slice_fwd: Vec3,
    /// `car+0xEB0` of the last measurement (0x417800 for a human, `car+0x52C & 4`; see [`Self::measure`])
    pub(crate) dir: f32,
}

impl Default for RacerEd {
    fn default() -> Self {
        Self { tracker: nfs_physics::collision::PatchTracker::new(Vec3::ZERO), frame: [Vec3::ZERO; 3], values: None, centre: Vec3::ZERO, slice: 0, span: 0.0, slice_fwd: Vec3::ZERO, dir: 1.0 }
    }
}

impl RacerEd {
    /// The tracker 0x49AF70 at `pos` (the frame block refreshed with the slice's raw vectors on a zone change, 0x499520)
    /// and `car+8`.
    fn refresh(&mut self, t: &nfs_game::race::SliceTable, grid: &nfs_physics::collision::TriangleGrid, pos: Vec3, hint: usize) {
        let cur = t.find_slice(pos, hint);
        let sl = &t.slices[cur];
        if self.tracker.track(grid, pos) || self.frame == [Vec3::ZERO; 3] {
            self.frame = [sl.lateral, sl.up, sl.forward];
        }
        self.centre = sl.centre;
        self.slice = cur;
        self.slice_fwd = sl.forward;
    }

    /// `0x417800`'s measurement: `car+0xED0` (0x41788F `pos − centre` per component, the dot 0x532910), `car+0x538`
    /// (0x417680 with the rows as they stand) and `car+0xEC0` (0x4178BE…0x4178E6), each one rounding.
    fn measure(&mut self, v: &nfs_physics::vehicle::Vehicle) {
        if self.frame == [Vec3::ZERO; 3] {
            return;
        }
        let x = nfs_physics::x87::dot_x87;
        let spd = x(self.frame[2], v.velocity);
        self.values = Some((x(self.frame[0], v.position - self.centre), spd));
        self.span = nfs_game::lanes::road_half_span(self.frame[0], v.orientation, v.half_extents);
        // 0x41790B…0x417995 (a human's): `car+0xEB0` from the stored `car+0xEC0` — −1 at or below −3, +1 from 0 up, else
        // the sign of `car+0x37C · slice(car+8)+0x1C` (0x417952, a dot ≤ 0 is −1)
        self.dir = if spd <= -3.0 {
            -1.0
        } else if spd >= 0.0 || x(v.orientation.row(2), self.slice_fwd) > 0.0 {
            1.0
        } else {
            -1.0
        };
    }

    /// The lane scorers' view of this racer from the stored words, `None` before the first measurement.
    fn lane_car(&self, t: &nfs_game::race::SliceTable, slice: usize, half_len: f32, speed_est: f32, is_human: bool) -> Option<LaneCar> {
        let (lat, spd) = self.values?;
        let sl = &t.slices[self.slice];
        Some(LaneCar {
            slice,
            lane: lane_of(sl, lat),
            lane_mask: lane_span(sl, lat, self.span),
            speed: spd,
            speed_est,
            half_len,
            lateral: lat,
            half_span: self.span,
            is_human,
            is_racer: true,
        })
    }
}

/// Everyone else on the road, split out of [`App`] on 2026-09-21: the opponents, the traffic and
/// the police, each with its models, bodies, previous poses and per-car sound set and paint.
/// The fields kept their names, so `self.x` became `self.road.x`.
pub(crate) struct RoadCars {
    /// opponents (parked until the AI rules are implemented) with their own models
    pub(crate) opponents: Vec<RaceCar>,
    pub(crate) opponent_models: Vec<CarModel>,
    /// opponent poses before the last physics tick, as `App::render_prev` is for the player
    pub(crate) opp_prev: Vec<(Vec3, Quat)>,
    /// PORT-DEVIATION D8 (PORT-DEVIATIONS.md) [the original draws the last tick, 0x438478…0x4384B5]:
    /// each opponent's front-wheel angles before the last tick — `wheels[0..2].steer` and, for a
    /// replay, `steer_smoothed` — as `opp_prev` is for the pose; render state only
    pub(crate) opp_steer_prev: Vec<[f32; 4]>,
    /// the same for the player's car
    pub(crate) player_steer_prev: Option<[f32; 4]>,
    /// kinematic traffic (`nfs_game::traffic`), rebuilt with the scene
    pub(crate) traffic: Option<TrafficSet>,
    pub(crate) traffic_models: Vec<CarModel>,
    /// engine sound set per opponent (`nfs5.car +0x179`), for the AI engine loops
    pub(crate) opponent_sets: Vec<String>,
    /// engine sound set per traffic car, same source
    pub(crate) traffic_sets: Vec<String>,
    /// paint colour per opponent, for the HUD map blips
    pub(crate) opponent_paints: Vec<[u8; 3]>,
    /// each opponent's `nfs5.car +0x34` family (`spec+0x534`, the short car label the results
    /// boards print — `modes.md` §7.1, 0x42C368…0x42C3BA), pushed beside `opponent_paints`
    pub(crate) opponent_families: Vec<String>,
    /// paint colour per traffic car, same use
    pub(crate) traffic_paints: Vec<[u8; 3]>,
    /// police: the spawn manager, the cop cars and their models (`traffic.md` §17, §25, §27)
    pub(crate) police: Option<nfs_game::police::Police>,
    pub(crate) police_models: Vec<CarModel>,
    /// per cop car: its catalogue engine sound set and its own `.sim`'s specs (§17.1), for the
    /// engine it sounds from an audio slot (0x4A7080, as any car)
    pub(crate) police_sets: Vec<String>,
    pub(crate) police_specs: Vec<CarSpecs>,
    pub(crate) police_prev: Vec<(Vec3, Quat)>,
    /// The human's `car+0xED0` / `car+0xEC0` as `0x417800` last left them (the cops' AI reads these, not the live pose)
    pub(crate) human_ed: RacerEd,
    /// the opponents' `car+0xED0` / `+0xEC0` / `+0x538` records, in opponent order (see [`RacerEd`])
    pub(crate) opp_ed: Vec<RacerEd>,
    /// whether the race was set up with police at all (`COPS`)
    pub(crate) cops_enabled: bool,
    /// how many cop cars go on the road when `cops_enabled`: **4** for the cops race
    /// (0x4ED0BC…0x4ED282), **2** for a factory-driver mission with `fac+0x26` (0x4ED0E7)
    pub(crate) cop_count: u32,
    /// `RACE_TYPE 1` (0x4EB4FD): a single race launched with the Fuzzyfuz code, cheat bit 5
    pub(crate) cops_race: bool,
    pub(crate) traffic_prev: Vec<(Vec3, Quat)>,
    /// `default.sim` — what `Car_loadSim` 0x49C6C0 falls back to for a car with no sim name (§21.1)
    pub(crate) traffic_specs: Option<CarSpecs>,
    /// wheel roll angle per traffic car (radians), integrated from the distance driven
    pub(crate) traffic_spin: Vec<f32>,
    /// each car's LOD class and translation channels (`R3DCar+0x2C0`, `+0x6D0`), which the
    /// original keeps on the car's own `R3DCar` — here beside the models the cars of a type share
    pub(crate) opponent_lods: Vec<nfs_game::world::CarLodState>,
    pub(crate) police_lods: Vec<nfs_game::world::CarLodState>,
    pub(crate) traffic_lods: Vec<nfs_game::world::CarLodState>,
    /// number of traffic cars this race was set up with
    pub(crate) traffic_count: u32,
    /// `Game.Damage` `[0x657A2C]`: `Damage` 0x494500 adds to any car's zones only while it is
    /// set (0x49451B), and `Car_ground`'s roll-over sound needs it too (0x49C095); the crash
    /// response runs regardless. Every body of the race takes it (`Vehicle::damage_enabled`)
    pub(crate) damage_on: bool,
    /// car ids to build the traffic from instead of the track's list (a tournament's own
    /// `trn+0x382`, `career_ui::StartRequest::traffic_ids`)
    pub(crate) traffic_ids: Option<Vec<u16>>,
    /// per traffic car, the colour of its launch record: the launch's own draw (0x4ECF00,
    /// `launch_traffic_colours`), or in a network race the host's per-slot `.COLOUR` (0x225,
    /// 0x4EEDA0) when it differs from the model's first paint set; kept for the session's passes
    pub(crate) traffic_colours: Vec<Option<[u8; 3]>>,
}

/// A lap or record time in 64 Hz ticks, the way 0x4356E0 prints it: seconds are `ticks/64`, the
/// minutes `secs/60` and the seconds `secs % 60`, and the hundredths `(ticks & 63)·100/64`
/// (0x43573C…0x43579D). Minutes below ten get a leading zero (0x4357AF).
/// 0x40F654…0x40F691: the slice a reset puts a car on — its own, or the first one after it along
/// the race (0x4817D0 with `[0x657430] ? −1 : 1`, which is +1 along this port's lap) that
/// 0x40F480 calls free: the slice centre is over a drivable patch (`Tracker::updateZone` then
/// `car+0x2C & 0xF`, 0x40F4BF…0x40F4C8) and no other live racer stands on it (0x40F4D3…0x40F500).
/// The other cars and the smackables are the `occupied` list's too ([`reset_blockers`]).
/// The original searches without end; the port stops after one lap (a guard, not a rule).
fn free_reset_slice(t: &SliceTable, grid: &nfs_physics::collision::TriangleGrid, start: usize, occupied: &[usize]) -> usize {
    let mut s = start;
    for _ in 0..t.lap_len.max(1) {
        if grid.find_patch(t.slices[s].centre) & 0xF != 0 && !occupied.contains(&s) {
            return s;
        }
        s = t.add(s, 1);
    }
    start
}

/// The slices 0x40F480 finds taken besides a racer's: every live cop and traffic car of
/// `0x5E8B34[]` (`car+0x7F`, 0x40F4EC — all classes are in that list) and every smackable of
/// `0x5E8C24[]` whether asleep or not (0x40F502…0x40F523, `RaceSmackables::slices` — the track's
/// signs and hydrants as much as a mission's cones). The caller leaves out the set whose own reset
/// adds itself (`Police::reset_at`, `TrafficSet::reset_to_slice`).
fn reset_blockers(police: Option<&nfs_game::police::Police>, traffic: Option<&TrafficSet>, props: &nfs_game::smackables::RaceSmackables) -> Vec<usize> {
    police
        .into_iter()
        .flat_map(|p| p.cars.iter().filter(|c| c.active).map(|c| c.slice))
        .chain(traffic.into_iter().flat_map(|tr| tr.cars.iter().filter(|c| c.active).map(|c| c.slice)))
        .chain(props.slices().iter().copied())
        .collect()
}

/// **TEST GLUE** `NFS_TEST_SPEEDHACK=<m/s>[@<tick>]`: the speed to hold and the tick it starts at, read once.
fn speedhack_glue() -> Option<(f32, u64)> {
    static G: std::sync::OnceLock<Option<(f32, u64)>> = std::sync::OnceLock::new();
    *G.get_or_init(|| {
        let v = nfs_game::config::cfg().nfs_test_speedhack.as_str()?;
        let (speed, tick) = v.split_once('@').map_or((v, "2500"), |(a, b)| (a, b));
        Some((speed.trim().parse().ok()?, tick.trim().parse().ok()?))
    })
}
