//! The race's course after the cars have moved: the order, the knockout, the derby, the laps and the finish.

use super::*;

impl App {
    /// **The race order's first sort** (see [`Self::simulate`]): `0x417710`'s sort of `0x5E8B88[]` by progress into the lap over every registered car, which the next tick's AI, lane passes and cops read. Moved out of `simulate` unchanged.
    pub(super) fn tick_race_order(&mut self, ctx: &TickCtx) {
        let exch_order = &ctx.exch_order;
        let n_seat_cars = ctx.n_seat_cars;
        let reg_of = |s: usize| ctx.reg_of(s);
        // `0x417710`'s first sort, the same call (0x4179BF): `0x5E8B88[]` ascending by
        // `car+0xAF8 − car+0xB20` — a racer's progress less the laps it has timed, a cop's or a
        // traffic car's bare lap fraction (`+0xB20` = 0), 0 for a car out of the world — over
        // every registered car (the human, the opponents, the cops, the traffic). What the AI,
        // the lane passes and the cops read during the next tick pair.
        if self.slices.is_some() {
            // The racers' `car+0xAF8` is first written by the progress pass of tick 0 (0x416310: 0x416577 / 0x41660A), which
            // runs after this sort; nothing writes it before (no other store to `+0xAF8` in the image but 0x416A30's traffic
            // arm and the debug lap cheat 0x427A10), so tick 0's sort sees every racer at 0 and keeps the registration order.
            // Live (alps, three opponents, the human last on the grid, `REFERENCE-2026-12-08-VYBLIP-AVOID.md`): the AI of
            // tick 2 still reads `0x5E8B88` = 0, 1, 2, 3, tick 4 the sorted 0, 3, 2, 1.
            let first = self.tick == 0;
            let keys: Vec<f32> = std::iter::once(if first { 0.0 } else { self.race.as_ref().map_or(0.0, |r| r.progress - r.lap_times.len() as f32) })
                .chain(self.road.opponents.iter().enumerate().map(|(i, o)| if first { 0.0 } else { self.opp_sort_keys.get(i).copied().unwrap_or(o.progress.progress - o.progress.lap_times.len() as f32) }))
                .chain(self.road.police.iter().flat_map(|p| p.cars.iter().map(|c| if c.active { c.progress } else { 0.0 })))
                .chain(self.road.traffic.iter().flat_map(|tr| tr.cars.iter().map(|c| if c.active { c.progress } else { 0.0 })))
                .collect();
            // in an exchange race the array is indexed by registration index (`reg_of`)
            let keys = if exch_order.is_empty() {
                keys
            } else {
                let mut k2 = keys.clone();
                for s in 0..=n_seat_cars {
                    k2[reg_of(s)] = keys[s];
                }
                k2
            };
            self.race_order.resort(&keys);
        }
    }

    /// **The Quick Knockout cut for the opponents** (see [`Self::simulate`], `modes.md` §4): the opponents that completed a lap this tick (`st.ko_laps`) and sit at the cut put themselves and every car behind out. Moved out of `simulate` unchanged.
    pub(super) fn tick_quick_knockout(&mut self, st: &TickState) {
        // Quick Knockout cut for opponents that completed a lap this tick (modes.md §4)
        if self.ko.quick_knockout && !st.ko_laps.is_empty() {
            let mut all: Vec<(usize, f32)> = self
                .road.opponents
                .iter()
                .enumerate()
                .map(|(i, o)| (i + 1, o.progress.progress))
                .collect();
            if let Some(r) = &self.race {
                all.push((0, r.progress));
            }
            all.sort_by(|a, b| b.1.partial_cmp(&a.1).unwrap_or(std::cmp::Ordering::Equal));
            let pos_of = |d: usize| {
                all.iter()
                    .position(|(i, _)| *i == d)
                    .map(|p| p as i64 + 1)
                    .unwrap_or(99)
            };
            for &(oi, lap) in &st.ko_laps {
                let cut = self.num_laps as i64 - lap as i64 + 2;
                if pos_of(oi + 1) == cut {
                    for &(d, _) in all.iter().filter(|(d, _)| pos_of(*d) >= cut) {
                        if d == 0 {
                            if let Some(r) = self.race.as_mut()
                                && !r.finished
                            {
                                self.ko.player_eliminated = true;
                                r.finished = true;
                                r.progress -= 0.01;
                                r.tick = self.tick;
                                if let (Some(a), Some(sp)) = (&self.snd.audio, &self.snd.speech) {
                                    sp.say(a, "KO-eliminated.bnk");
                                }
                            }
                        } else if let Some(o) = self.road.opponents.get_mut(d - 1)
                            && !o.eliminated
                        {
                            o.eliminated = true;
                            o.progress.finished = true;
                            o.progress.progress -= 0.01;
                            o.progress.tick = self.tick;
                            // it keeps its AI: `car+0xB50 = 3` pulls it over (0x40C60C)
                            tracing::info!(opponent = o.name, lap, "knocked out");
                        }
                    }
                }
            }
        }
    }

    /// **`DERBY`'s knockout** (see [`Self::simulate`]): for each racer still racing, in registration order, the damage-zone outcome (out / last one standing) and the room's race-time message. Moved out of `simulate` unchanged.
    pub(super) fn tick_derby_outcomes(&mut self, ctx: &TickCtx) {
        let Some(v) = self.vehicle.as_mut() else { return };
        let exch_order = &ctx.exch_order;
        // **`DERBY`'s knockout** (`Race_updateProgress` 0x416310's game-type-3 arm, 0x416407…0x41646A —
        // `nfs_game::race::derby_outcome`): for each racer still racing, in registration order (the racer
        // array `0x5E8C00[]`), state 3 when all eight ring zones are past 30, else state 2 when every
        // other racer is out; and each machine's `0x48DA60(tick − 0x1C0, tick)` says so to the room —
        // for every racer that ends, whichever machine's car it is (`network.md` §11.18). A race by
        // laps is not run: this arm ends every path of the function before the lap code (0x4164C0).
        //
        // **A positional race** (`Comms.Positional` 1) runs the same loop over the same racers, on this
        // machine's own copy of each: the local car's ten zones are real, a remote car's are whatever
        // this machine's own contacts with it did (its `0xBE` state carries no damage — 0x4A0DF0's block
        // has no zone), so each machine finds *its own* car out and the rest by the "last one wins" count
        // — `network.md` §11.20. The order is by race index (`0x5E8C00[]`, the same on every machine).
        let derby_order: Vec<HumanCar> = if !self.net_launch.derby {
            Vec::new()
        } else if !exch_order.is_empty() {
            exch_order.clone()
        } else if let Some(n) = self.net.session.as_ref().filter(|n| n.in_race != 0) {
            let mut o: Vec<(u32, HumanCar)> = n.local_race_index().map(|i| (i, HumanCar::Local)).into_iter().collect();
            o.extend((0..self.road.opponents.len()).filter_map(|k| n.seat_race_index(k).map(|i| (i, HumanCar::Seat(k)))));
            o.sort_by_key(|e| e.0);
            o.into_iter().map(|e| e.1).collect()
        } else {
            Vec::new()
        };
        if !derby_order.is_empty() {
            let tick = self.tick;
            let racers = derby_order.len();
            let mut out = derby_order
                .iter()
                .filter(|h| match **h {
                    HumanCar::Local => self.ko.player_eliminated,
                    HumanCar::Seat(k) => self.road.opponents.get(k).is_some_and(|o| o.eliminated),
                })
                .count();
            for h in derby_order.iter().copied() {
                let (racing, zones): (bool, [f32; 10]) = match h {
                    HumanCar::Local => (self.race.as_ref().is_some_and(|r| !r.finished), v.damage),
                    HumanCar::Seat(k) => match self.road.opponents.get(k) {
                        Some(o) => (!o.progress.finished, o.vehicle.damage),
                        None => continue,
                    },
                };
                if !racing {
                    continue;
                }
                let outcome = nfs_game::race::derby_outcome(&zones, out, racers);
                if outcome == nfs_game::race::DerbyOutcome::Racing {
                    continue;
                }
                let out_now = outcome == nfs_game::race::DerbyOutcome::Out;
                match h {
                    HumanCar::Local => {
                        if let Some(r) = self.race.as_mut() {
                            r.finished = true;
                            r.tick = tick;
                        }
                        self.ko.player_eliminated = out_now;
                    }
                    HumanCar::Seat(k) => {
                        if let Some(o) = self.road.opponents.get_mut(k) {
                            o.progress.finished = true;
                            o.progress.tick = tick;
                            o.eliminated = out_now;
                        }
                    }
                }
                if out_now {
                    out += 1;
                }
                tracing::info!(target: "netplay", ?h, tick, out = out_now, "DERBY: a racer ends its race (0x416407…0x41646A)");
                if let Some(n) = self.net.session.as_mut() {
                    n.send_race_time((tick as i32).wrapping_sub(0x1C0), tick as i32);
                }
            }
        }
    }

    /// **The lap trackers and the player's race progress** (see [`Self::simulate`]): the exchange seats' trackers, then the player's `Race::update` — wrong-way gate, lap speech, the finish and the Quick Knockout cut for the player. Moved out of `simulate` unchanged.
    pub(super) fn tick_race_progress(&mut self, ctx: &TickCtx) {
        let Some(v) = self.vehicle.as_mut() else { return };
        let exchange_in = &ctx.exchange_in;
        // the input-exchange seats' lap trackers, beside the player's (which follows): every machine's
        // copy of a car is tracked at the same point of the tick
        if let (Some(x), Some(t)) = (exchange_in.as_ref(), &self.slices) {
            for e in &x.seats {
                let o = &mut self.road.opponents[e.0];
                o.progress.update(t, o.vehicle.position, o.vehicle.forward(), self.tick, self.num_laps);
            }
        }
        if let (Some(t), Some(r)) = (&self.slices, self.race.as_mut()) {
            let was_finished = r.finished;
            // 0x4A7660's gates: finished or in a mission clears the counter; `word car+0x418`
            // non-zero holds it — `Vehicle::airborne_count`, which the suspension, the landing,
            // a car–car hit and a heavy `Damage` write. `+0x1104` (0x4948F0, cleared by
            // 0x40F865…0x40F876 once `+0x418` is 0) is not carried. `+0xDA8` (AI-driven) and
            // `+0x544` (post-finish) are 0 for the player in a race
            let gate = if r.finished || self.mission.is_some() {
                nfs_game::race::WrongWayGate::Reset
            } else if v.airborne_count != 0 {
                nfs_game::race::WrongWayGate::Hold
            } else {
                nfs_game::race::WrongWayGate::Count
            };
            r.wrong_way_gate = gate;
            // a skill test runs 0x416170 in place of 0x416310 (0x4169FE): no lap logic, so the
            // cone drive's teleport (or any jump across the line) counts no lap and finishes
            // nothing. *(Until 2026-09-27 the port ran the race's lap logic too: on canyon
            // mission 2 with `NFS_CONE_DRIVE=0` the teleport past the finish fraction counted a
            // 600-tick "lap" and then one every step, twelve by the finish — all in
            // `lap_times`.)* The gate is `Reset` in a mission, so the wrong-way counters
            // `update` would clear stay 0.
            let lap_done = if self.skill.is_some() {
                r.track_only(t, v.position, None);
                false
            } else {
                r.update(t, v.position, v.forward(), self.tick, self.num_laps)
            };
            // **0x4174A2…0x4174B8: `Lap_check` calls 0x40F540(car, 3, 0) itself**, inside the progress
            // pass (Sc64 0x4169B0 → 0x416310 → 0x417440), so a point-to-point car below its start bound
            // is placed in the tick that finds it there, after the Sc32 list — not by the next even
            // tick's post-impact pass, as the port had it (the s4 trace: the reversing human placed at
            // 764, the port at 766). 0x40F540 itself refuses a skill test on the skidpad.
            let exempt = self.skill.is_some() && self.track.name.eq_ignore_ascii_case("skidpad");
            if std::mem::take(&mut r.behind_start)
                && !exempt
                && let Some(w) = self.world.as_ref()
            {
                Self::place_player_on_reset(v, ResetWorld { specs: &self.specs, w, t, r, road: &self.road, smackables: &self.smackables }, true);
                self.resets += 1;
            }
            let n_cars = self.road.opponents.len() + 1;
            let place = 1 + self
                .road.opponents
                .iter()
                .filter(|o| o.progress.progress > r.progress)
                .count();
            if lap_done {
                tracing::info!(
                    lap = r.laps,
                    tick = self.tick,
                    time_s = r.lap_times.last().map(|t| *t as f32 / TICKS_PER_SEC_F32),
                    "lap completed"
                );
                if let (Some(_), Some(sp)) = (&self.snd.audio, &self.snd.speech) {
                    // every variant is a draw of 0x538040 (`nfs_audio::speech::phrase`), in
                    // the order the wrappers are called; until 2026-09-26 the port took the
                    // tick (`tick ^ laps·7919`) and named the banks itself
                    use nfs_audio::speech::phrase;
                    let rng = &mut self.fe_rng;
                    let mut draw = || rng.next_u32();
                    if r.finished && !was_finished {
                        // nothing at the line: the placing speech is `HCongrats`' first draw
                        // (0x41D16B / 0x41D187), over the automatic replay
                        // (`App::open_result_pages`). *(Until 2026-09-27 the port said it here,
                        // in a playback too.)*
                    } else if self.num_laps < 99
                        // the whole bundle is skipped while `REPLAY` is 2 or 3 (0x427874…
                        // 0x427886) — a playback, run out or not. *(Until 2026-09-27 the port
                        // said it in a playback too.)*
                        && !self.replay.stream.as_ref().is_some_and(|p| matches!(p.mode, nfs_game::replay::Mode::Playing | nfs_game::replay::Mode::Exhausted))
                    {
                        // Race_lapSpeech 0x4277D0 bundle (RE/notes/sfx.md §7.2): kLap 0x4A6640(n)
                        let n = r.laps.saturating_sub(1); // lapsDone − 1
                        sp.say_id(phrase::lap(n, &mut draw));
                        let lap_m = t.lap_len as f32 * nfs_game::race::SLICE_SPACING;
                        let leader = self
                            .road.opponents
                            .iter()
                            .map(|o| o.progress.progress)
                            .fold(r.progress, f32::max);
                        let speed = v.speed();
                        if n_cars == 2 {
                            // kPositionRel 0x4A61A0(g): seconds ahead (+) / behind (−) of the
                            // rival, `38 + bucket` — no draw
                            if let Some(o) = self.road.opponents.first()
                                && speed > 1.0
                            {
                                let g =
                                    ((r.progress - o.progress.progress) * lap_m / speed) as i32;
                                let bucket = if g > 30 {
                                    0
                                } else if g >= 13 {
                                    1
                                } else if g >= 7 {
                                    2
                                } else if g == 6 {
                                    3
                                } else if g == 5 {
                                    4
                                } else if g == 4 {
                                    5
                                } else if g == 3 {
                                    6
                                } else if g == 2 {
                                    7
                                } else if g == 1 {
                                    8
                                } else if g >= -4 {
                                    9
                                } else {
                                    10
                                };
                                sp.say_id(38 + bucket);
                            }
                        } else if n_cars >= 3 {
                            // kLapPosition 0x4A6390(place − 1) + kLapTimeBehind 0x4A63E0(s)
                            // (whole seconds to the leader, speed > 13.4 m/s)
                            sp.say_id(phrase::lap_position((place - 1).min(7) as u32, &mut draw));
                            if speed > 13.4 {
                                let sec =
                                    ((leader - r.progress) * lap_m / speed).floor() as i32;
                                if let Some(id) = phrase::lap_time_behind(sec, &mut draw) {
                                    sp.say_id(id);
                                }
                            }
                        }
                        // kBestLap 0x4A6580: this lap beat the session best (not on the first lap)
                        if r.lap_times.len() >= 2
                            && let Some(last) = r.lap_times.last()
                            && r.lap_times[..r.lap_times.len() - 1]
                                .iter()
                                .all(|t| last < t)
                        {
                            sp.say_id(phrase::best_lap(&mut draw));
                        }
                        // kFinalLap 0x4A65C0
                        if r.laps + 1 == self.num_laps {
                            sp.say_id(phrase::final_lap(&mut draw));
                        }
                    }
                }
            }
            // the automatic replay re-runs the finish: what the live race did once at the line
            // (the jingle, the finale's speech, the track record) is not done again — the
            // playback skips the music altogether (0x4A8A4A) and the record went in once
            let playback = self.replay.stream.as_ref().is_some_and(|s| matches!(s.mode, nfs_game::replay::Mode::Playing | nfs_game::replay::Mode::Exhausted));
            // the jingle is `HCongrats`'s, at the replay's start (`App::open_result_pages`); the
            // track record goes in as the front end files the race (`App::end_finished_race`)
            if r.finished && !was_finished {
                tracing::info!(place, n_cars, playback, tick = self.tick, "race finished");
            }
            // Quick Knockout (RACE_TYPE 3, modes.md §4): when the car that just completed lap L sits in
            // position cut = NUM_LAPS − L + 2 it and every car behind it are out
            if self.ko.quick_knockout && lap_done && !r.finished {
                let lap = r.laps;
                let cut = self.num_laps as i64 - lap as i64 + 2;
                if place as i64 == cut {
                    self.ko.player_eliminated = true;
                    r.finished = true;
                    r.progress -= 0.01;
                    r.tick = self.tick;
                    for o in self
                        .road.opponents
                        .iter_mut()
                        .filter(|o| o.progress.progress < r.progress + 0.01)
                    {
                        if !o.progress.finished {
                            o.eliminated = true;
                            o.progress.finished = true;
                            o.progress.progress -= 0.01;
                            o.progress.tick = self.tick;
                            // it keeps its AI: `car+0xB50 = 3` pulls it over (0x40C60C)
                        }
                    }
                    if let (Some(a), Some(sp)) = (&self.snd.audio, &self.snd.speech) {
                        sp.say(a, "KO-eliminated.bnk");
                    }
                    tracing::info!(lap, place, "player knocked out");
                }
            }
        }
    }
}
