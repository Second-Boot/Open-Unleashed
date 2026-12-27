//! The tick of the AI opponents.

use super::*;

impl App {
    /// **TEST GLUE** `NFS_AUTOPILOT=ai`: an opponent's driver for the player's car — its `.ais`, its `.sim` tail and
    /// the steering family of its `nfs5.car` record, as `race_stages` builds one for an opponent (default skill)
    pub(super) fn make_player_ai(&self) -> Option<Box<nfs_game::ai::AiDriver>> {
        let sim = CarAssets::load_sim(&self.paths, if self.sim_name.is_empty() { "default" } else { &self.sim_name }).ok()?;
        let id = self.player_car_id.unwrap_or(self.car_id);
        let family = self.fe_car_catalog().into_iter().find(|e| e.id == id).map(|e| e.sim_family).unwrap_or_default();
        // 0x49CA30: keyed on the car-info `.AISPECNAME`, the catalogue family
        let ais = CarAssets::load_ais(&self.paths, &family).ok()?;
        let mut d = nfs_game::ai::AiDriver::new(ais, &sim.unknown_tail);
        d.set_track(&self.track.name, self.backwards, &family);
        tracing::info!(model = self.car.model, family, "NFS_AUTOPILOT=ai: the opponents' driver drives the player's car");
        Some(Box::new(d))
    }

    /// The racers' trackers of an even tick at the positions the tick began with ([`RacerEd::refresh`]): the human's
    /// Sc32 priority-6 0x49AF70 (no car moves before it), each opponent's first call of 0x40CA20.
    pub(super) fn refresh_racer_eds(&mut self) {
        let (Some(t), Some(w), Some(v)) = (self.slices.as_ref(), self.world.as_ref(), self.vehicle.as_ref()) else { return };
        let slice = self.race.as_ref().map(|r| r.slice).unwrap_or(0);
        self.road.human_ed.refresh(t, &w.collision, v.position, slice);
        let n = self.road.opponents.len();
        self.road.opp_ed.resize_with(n, RacerEd::default);
        for (e, o) in self.road.opp_ed.iter_mut().zip(&self.road.opponents) {
            e.refresh(t, &w.collision, o.vehicle.position, o.progress.slice);
        }
    }

    /// **The AI pass for the opponents** (see [`Self::simulate`]): each opponent's controller, `Car_simulate` and lap tracker, in slot order; the remote seats of a positional race are collected for their step later in the tick. Moved out of `simulate` unchanged; `st.ko_laps` and `st.remote_steps` are its outputs.
    pub(super) fn tick_ai_opponents(&mut self, ctx: &TickCtx, st: &mut TickState) {
        let Some(v) = self.vehicle.as_mut() else { return };
        let Some(w) = self.world.as_ref() else { return };
        let (rally_on, derby_on) = (ctx.rally_on, ctx.derby_on);
        let (exchange_in, net_seats) = (&ctx.exchange_in, &ctx.net_seats);
        let reg_of = |s: usize| ctx.reg_of(s);
        let controls = st.controls;
        // AI pass: opponents (parked controller until the AI rules land)
        let mut ko_laps: Vec<(usize, u32)> = Vec::new();
        // the remote cars of a positional race whose `Car_simulate` runs this tick on the wire's controls
        let mut remote_steps: Vec<(usize, u32, Controls)> = Vec::new();
        // (opponent, its slice before this tick's re-find by 0x49AF70) for the Sc32 `Car_ground` and the progress after the player's step
        let mut opp_grounds: Vec<(usize, usize)> = Vec::new();
        if let Some(t) = &self.slices {
            // race order for the avoidance rule: `0x5E8B88`, sorted ascending by
            // `car+0xAF8 − car+0xB20` (0x417710) — the progress **into the lap**, laps timed
            // taken off, so a lapping leader sits among the cars it is physically near. For
            // traffic `+0xB20` stays 0 and `+0xAF8` is its slice's lap fraction
            // (`traffic.md` §17.5c). *(Until the audit of 2026-09-26 the port sorted the racers
            // on their whole progress, laps included, next to the traffic's lap fraction.)*
            // Entries: (registration index, opponent index, the `AheadCar` the AI reads). The human
            // is registered first (`0x5E8B34[0]`), then the opponents, the cops, the traffic;
            // the order is the places `nfs_game::race_order::RaceOrder` gave at the end of the
            // previous even tick (0x417800 → 0x417710's stable bubble sort), ties included.
            type AheadEntry = nfs_game::ai::AheadCar;
            // `0x5E8B88[]` as the previous even tick's `0x417710` left it (`nfs_game::race_order`):
            // every registered car — the human, the opponents, the cops, the traffic — in the
            // array's order, each with what the avoidance reads off it. *(Until 2026-09-26 this
            // was a fresh sort on this tick's progress, without the cops.)*
            let n_opp = self.road.opponents.len();
            let n_cops = self.road.police.as_ref().map_or(0, |p| p.cars.len());
            let mut order: Vec<(usize, Option<usize>, AheadEntry)> = Vec::new();
            if let Some(r) = &self.race {
                order.push((0, None, AheadEntry { position: v.position, slice: r.slice, v_long: v.v_long(), half_width: v.half_extents.x, human: true }));
            }
            order.extend(self.road.opponents.iter().enumerate().map(|(k, o)| {
                (
                    1 + k,
                    Some(k),
                    AheadEntry {
                        position: o.vehicle.position,
                        slice: o.progress.slice,
                        v_long: o.vehicle.v_long(),
                        // `o.hw` = `car+0x3A8` (0x40C571), the model box's half width
                        half_width: o.vehicle.half_extents.x,
                        human: false,
                    },
                )
            }));
            // traffic is in the race-order array too (`traffic.md` §8), so the opponents' "two cars
            // directly ahead" rule sees it and steers around it
            if let Some(pol) = &self.road.police {
                order.extend(
                    pol.cars
                        .iter()
                        .enumerate()
                        .filter(|(_, c)| c.active)
                        .map(|(i, c)| (1 + n_opp + i, None, AheadEntry { position: c.position, slice: c.slice, v_long: c.body.v_long(), half_width: c.body.half_extents.x, human: false })),
                );
            }
            if let Some(tr) = &self.road.traffic {
                order.extend(
                    tr.cars
                        .iter()
                        .enumerate()
                        .filter(|(_, c)| c.active)
                        .map(|(j, c)| (1 + n_opp + n_cops + j, None, AheadEntry { position: c.position, slice: c.slice, v_long: c.speed * c.dir, half_width: c.half_extents.x, human: false })),
                );
            }
            order.sort_by_key(|e| self.race_order.place(reg_of(e.0)));
            // catch-up band (`ai.md` §5.2 rule 1): the human's progress and average pace
            let (player_progress, player_pace) = match &self.race {
                Some(r) => (
                    r.progress,
                    if self.tick > 0 {
                        (r.progress - r.start_progress) * 640_000.0 / self.tick as f32
                    } else {
                        0.0
                    },
                ),
                None => (0.0, 0.0),
            };
            // every racer's position: index 0 is the human, then the opponents in order
            let racer_positions: Vec<Vec3> = std::iter::once(self.car_pos)
                .chain(self.road.opponents.iter().map(|o| o.vehicle.position))
                .collect();
            // the avoidance reads the other cars **live** — `o+0x330`, `o+0xD60` at 0x40C31A /
            // 0x40C4E0 — and every opponent's `AIState_Racing::update` runs its own
            // `Car_simulate` (0x40CA6F), so the ones updated earlier this tick are seen where
            // they have just moved to. Kept here per opponent: (position, v_long).
            let mut live: Vec<(Vec3, f32)> = self.road.opponents.iter().map(|o| (o.vehicle.position, o.vehicle.v_long())).collect();
            for (oi, o) in self.road.opponents.iter_mut().enumerate() {
                // the stale remote car's block, for 0x4A0680 after the AI arm (`car+0x70 == 1`)
                let mut stale_arm: Option<nfs_physics::vehicle::NetBlock> = None;
                o.vehicle.race_started = self.tick >= RACE_START_TICK;
                // `car+0xB50`: 2 once the opponent has finished, 3 when it is knocked out —
                // which the AI's stuck counter (0x40C92B), the reset gate (0x40F7EB) and
                // `Damage` (0x494521) read. The port never set it for an opponent until the
                // audit of 2026-09-26, so a finished opponent kept taking zone damage.
                o.vehicle.race_state = if o.eliminated {
                    RaceState::Out
                } else if o.progress.finished {
                    RaceState::Finished
                } else {
                    RaceState::Racing
                };
                o.vehicle.game_tick = self.tick;
                o.vehicle.rally = rally_on;
                o.vehicle.tiny = o.tiny;
                // `DERBY` `[0x657400]`, which only the Smash Up code sets (cheat bit 7): `Damage` takes ×1.5, not ×0.5 (0x49452F)
                o.vehicle.derby = derby_on;
                if net_seats.contains(&oi) {
                    // an input-exchange seat is a human car: it steps beside the player's own
                    // (below) and its tracker runs with the player's, after the tick's physics
                    if exchange_in.is_some() {
                        continue;
                    }
                    // **A remote car of a positional race** — a human car (`car+0xDA8 == 0`) whose
                    // controller copy 0x4991E0 takes one of three arms (`NetPlay::seat_arm`):
                    // the **local pad** until the first block has come (`car+0xDAC == 0`,
                    // 0x4992CF…0x499330), the last block's steering / brake / handbrake (0x499285…
                    // 0x4992CD; the throttle byte is not written and keeps the last one), or — once the
                    // 64 Hz gate 0x49B9F1 has set `car+0xDA8 = 1` for a stale car (`car+0x70`) — the AI
                    // arm: 0x40B650 / 0x40BFE0 (the ordinary opponent code below) and then 0x4A0680.
                    // `car+0xD8B` is the local pad's command in all three (0x499336); the tick's 64 Hz
                    // apply (`NetPlay::apply`) puts the car back on the packet's track.
                    let arm = self.net.session.as_ref().map_or(netplay::SeatArm::Pad, |n| n.seat_arm(oi));
                    if !matches!(arm, netplay::SeatArm::Ai { .. }) {
                        let c = match arm {
                            netplay::SeatArm::Block { brake, steer, handbrake, .. } => {
                                Controls { throttle: o.vehicle.throttle_raw, brake, steer, handbrake, command: controls.command }
                            }
                            _ => controls,
                        };
                        o.vehicle.ai_driven = false;
                        o.vehicle.traction_control = false;
                        if matches!(arm, netplay::SeatArm::Pad) && self.tick % 64 == 0 {
                            tracing::debug!(target: "netplay", seat = oi, tick = self.tick, pos = ?o.vehicle.position, throttle = c.throttle, steer = c.steer, "remote seat before its first block: driven by the local pad (0x4992CF)");
                        }
                        // the race index the slot list (`Cars_create`) orders the cars by
                        let idx = self.net.session.as_ref().and_then(|n| n.seat_race_index(oi)).unwrap_or(u32::MAX);
                        remote_steps.push((oi, idx, c));
                        o.progress.update_tracked(
                            t,
                            o.vehicle.position,
                            o.vehicle.forward(),
                            self.tick,
                            self.num_laps,
                            None,
                        );
                        continue;
                    }
                    o.vehicle.ai_driven = true;
                    o.vehicle.traction_control = true;
                    stale_arm = match arm {
                        netplay::SeatArm::Ai { block, stale: true } => Some(block),
                        _ => None,
                    };
                }
                // **`AIHigh_Opponent::update` 0x4058A0's first call**: the object is new at every race start
                // (0x414EB0 deletes them, 0x4066D0, and 0x406710 → 0x406520 builds them after
                // `Cars_resetAll`), its state id `+0xC` 0 (base ctor 0x406790), and that call only builds
                // `AIState_Racing` and sets the id 0xB (0x4058C6…0x4058F7) — it returns without the state's
                // update. So on the race's first AI pass (tick 0) an opponent neither decides nor runs
                // `Car_simulate`; its `Car_ground` on the Sc32 list still runs (measured: the AI car's first
                // step is at tick 2, its alive count one step behind the human's, `REFERENCE-2026-10-22-PA-TRACE.md`)
                if !net_seats.contains(&oi) && self.tick == 0 {
                    opp_grounds.push((oi, o.progress.slice));
                    continue;
                }
                // **0x49AF70 at the head of `AIState_Racing::update`** (0x40CA27, before 0x40B650 /
                // 0x40BFE0): the tracker re-finds `car+8` (0x474440, with the preferred section the last
                // branch choice left) and the body's patch / surface `car+0x464` at the position the odd
                // tick left — the slice and the surface the decisions read. The opponent's own Sc32 slot
                // `+0xE0C` is 0x408360, which returns at once (`traffic.md` §17.5e), so this is its only
                // tracker pass. *(The port had re-found the slice after the ground contact, one odd
                // tick's travel earlier: the s4 trace's AI car turned in two ticks late at 520,
                // `REFERENCE-2026-10-22-PA-TRAFFIC.md`.)*
                let ai_prev_slice = o.progress.slice;
                if !net_seats.contains(&oi) {
                    let pref = match &o.controller {
                        Controller::Ai(d) => d.preferred_segment,
                        _ => None,
                    };
                    o.progress.track_only(t, o.vehicle.position, pref);
                    o.vehicle.track32(&w.collision);
                }
                if let Controller::Ai(d) = &mut o.controller {
                    d.set_catchup(self.race_skill, player_progress, player_pace);
                    // 0x40BAF0…0x40BB13: `[0x606AE0]` (autobahn) and nothing overhead
                    d.wet = self.track.name.eq_ignore_ascii_case(TrackId::Autobahn.name()) && w.overhead_flags(o.vehicle.position) == 0;
                }
                // the two entries after the car's own index `car+0x528` (0x40C2CC…0x40C2E7:
                // `j = min(idx + 2, n − 1)` down to `idx + 1`), whatever their keys
                let ahead: Vec<AheadEntry> = match order.iter().position(|e| e.1 == Some(oi)) {
                    Some(i) => order[i + 1..(i + 3).min(order.len())]
                        .iter()
                        .map(|e| match e.1 {
                            Some(k) => AheadEntry { position: live[k].0, slice: e.2.slice, v_long: live[k].1, half_width: e.2.half_width, human: e.2.human },
                            None => e.2,
                        })
                        .collect(),
                    None => Vec::new(),
                };
                let mut c =
                    o.controls_for(&controls, t, self.racing_line.as_ref(), self.tick, &ahead);
                // **0x4A0680** after the AI arm of a stale remote car (0x499232…0x499252): the progress
                // error against the block either puts the car back on the road or brakes it
                if let Some(block) = stale_arm {
                    let preferred = match &o.controller {
                        Controller::Ai(d) => d.preferred_segment,
                        _ => None,
                    };
                    match nfs_game::netcar::stale_place(t, &block, self.tick as i32, o.progress.slice, preferred, o.vehicle.velocity, o.progress.progress) {
                        nfs_game::netcar::StalePlace::Left => {}
                        nfs_game::netcar::StalePlace::PutOnRoad { forward, along } => {
                            o.vehicle.net_stale_place(block.position, forward, along, &w.collision, &o.specs);
                            // 0x4A02A0's `car+0xE94 = 0`, `car+0xC = −1`
                            if let Controller::Ai(d) = &mut o.controller {
                                d.clear_branch();
                            }
                            tracing::info!(target: "netplay", seat = oi, tick = self.tick, slice = o.progress.slice, "stale remote car put on the road (0x4A0680)");
                        }
                        nfs_game::netcar::StalePlace::Brake(b) => {
                            c.throttle = 0;
                            c.brake = b;
                            tracing::debug!(target: "netplay", seat = oi, tick = self.tick, brake = b, "stale remote car: 0x4A0680's brake rule");
                        }
                    }
                }
                if let Controller::Ai(d) = &mut o.controller {
                    o.vehicle.shift_roll = d.shift_roll.take();
                }
                // `DraftFactor` 0x49D9B0 runs inside the step (0x49E4E5) on these positions
                o.vehicle.draft_others.clear();
                o.vehicle.draft_others.extend(racer_positions.iter().enumerate().filter(|(k, _)| *k != oi + 1).map(|(_, p)| *p));
                // `LoadTransfer`'s wet test, 0x4A191D…0x4A194D: `[0x606AE0]` and nothing overhead
                o.vehicle.wet_track = self.track.name.eq_ignore_ascii_case(TrackId::Autobahn.name()) && w.overhead_flags(o.vehicle.position) == 0;
                if net_seats.contains(&oi) {
                    // a stale remote car on the AI arm is a human car: its `Car_simulate` and
                    // `Car_ground` are both Sc32 entries
                    o.vehicle.step32(&c, &o.specs, &w.collision);
                } else {
                    // the AI pass's `Car_simulate` (0x40CA6F); `Car_ground` follows on the Sc32 list
                    o.vehicle.simulate32(&c, &o.specs);
                    live[oi] = (o.vehicle.position, o.vehicle.v_long());
                    opp_grounds.push((oi, ai_prev_slice));
                    continue;
                }
                live[oi] = (o.vehicle.position, o.vehicle.v_long());
                // its walls and props run in the collision pass 0x498FF0 below (priority 0x28),
                // after every car's step, not here (priority 0x1E). *(Until 2026-09-26 the port
                // collided them in the step.)*
                // the tracker's `preferredSection`: the branch this opponent chose (§1.4)
                let pref = match &o.controller {
                    Controller::Ai(d) => d.preferred_segment,
                    _ => None,
                };
                let o_lap_done = o.progress.update_tracked(
                    t,
                    o.vehicle.position,
                    o.vehicle.forward(),
                    self.tick,
                    self.num_laps,
                    pref,
                );
                if o_lap_done {
                    tracing::info!(opponent = oi, lap = o.progress.laps, tick = self.tick, finished = o.progress.finished, "opponent lap");
                }
                if o_lap_done && !o.eliminated && o.progress.laps <= self.num_laps {
                    ko_laps.push((oi, o.progress.laps));
                }
            }
        }
        st.ko_laps = ko_laps;
        st.remote_steps = remote_steps;
        st.opp_grounds = opp_grounds;
    }

    /// **The AI opponents' `Car_ground`** 0x49BD40 (Sc32 `+0xE20`, priority 0x1E): after every human
    /// car's `+0xE1C` / `+0xE20` (the list holds them in slot order, the humans first, `traffic.md`
    /// §17.5e) and before the cops' and the traffic's; then what the port reads off the grounded
    /// car — the surface flag and the tracked progress with its lap.
    pub(super) fn tick_opponent_grounds(&mut self, st: &mut TickState) {
        let (Some(w), Some(t)) = (self.world.as_ref(), self.slices.as_ref()) else { return };
        for &(oi, prev_slice) in &st.opp_grounds {
            let Some(o) = self.road.opponents.get_mut(oi) else { continue };
            o.vehicle.ground32(&w.collision, &o.specs);
            // the per-car progress 0x4169B0 on the slice 0x49AF70 found at the head of the AI pass
            let o_lap_done = o.progress.account(t, prev_slice, o.vehicle.forward(), self.tick, self.num_laps);
            if o_lap_done {
                tracing::info!(opponent = oi, lap = o.progress.laps, tick = self.tick, finished = o.progress.finished, "opponent lap");
            }
            if o_lap_done && !o.eliminated && o.progress.laps <= self.num_laps {
                st.ko_laps.push((oi, o.progress.laps));
            }
        }
    }

    /// **The opponents' and the cops' post-impact pass** (see [`Self::simulate`]): the AI reset request and the crash countdown of every opponent (a human seat's request is its sample's command 5), then the cops' pass. Moved out of `simulate` unchanged; `st.asked` is the player's reset request.
    pub(super) fn tick_opponent_resets(&mut self, ctx: &TickCtx, st: &TickState) {
        let Some(w) = self.world.as_ref() else { return };
        let (exchange_in, net_seats) = (&ctx.exchange_in, &ctx.net_seats);
        let asked = st.asked;
        // the opponents' post-impact pass, after the player's (each car's 0x410280 slot, in the
        // cars' order): the AI reset request and 0x40F740's crash countdown
        if let Some(t) = &self.slices {
            let racer_slices: Vec<Option<usize>> = std::iter::once(self.race.as_ref().map(|r| r.slice))
                .chain(self.road.opponents.iter().map(|o| (!o.eliminated).then_some(o.progress.slice)))
                .collect();
            // …and the cops', the traffic's and the smackables' (0x40F480)
            let blockers = reset_blockers(self.road.police.as_ref(), self.road.traffic.as_ref(), &self.smackables);
            for (oi, o) in self.road.opponents.iter_mut().enumerate() {
                // stuck: reset onto the slice (AI reset request car+0xD8B = 5)
                // the three arms are kept apart for the log (`ai.md` §3.2): facing back under
                // 10 m/s, five seconds under 2 m/s, and the dead car's countdown
                let (why_ai, facing) = match &o.controller {
                    Controller::Ai(ai) => (ai.reset_why, ai.dbg_facing),
                    _ => (None, 0.0),
                };
                // an input-exchange seat is a human car: its request is its sample's command 5
                let exchange_seat = exchange_in.as_ref().and_then(|x| x.seats.iter().find(|e| e.0 == oi));
                // a remote car of a positional race is a human car whose `car+0xD8B` is the **local** pad's
                // command in every arm (0x4991E0 at 0x499336), the AI arm's own reset request overwritten —
                // so the local reset key resets it (0x40F7EB), through the same gates as any car's
                let net_human = exchange_seat.is_none() && exchange_in.is_none() && net_seats.contains(&oi);
                let stuck = match (&mut o.controller, exchange_seat) {
                    (_, Some(e)) => e.2.command == nfs_net::exchange::CMD_RESET,
                    _ if net_human => asked,
                    (Controller::Ai(ai), None) => ai.wants_reset(),
                    _ => false,
                };
                // 0x40F740's crash countdown runs for the AI cars too, with the same
                // off-surface rule (`car+0x464 == 0`)
                let off_surface = w.collision.find_patch(o.vehicle.position) & 0xF == 0;
                let crashed = o.vehicle.reset_countdown_tick(off_surface);
                let stuck = o.vehicle.reset_request(stuck, self.tick);
                let behind = std::mem::take(&mut o.progress.behind_start);
                if stuck || crashed || behind {
                    let occupied: Vec<usize> = racer_slices
                        .iter()
                        .enumerate()
                        .filter(|&(k, _)| k != oi + 1)
                        .filter_map(|(_, s)| *s)
                        .chain(blockers.iter().copied())
                        .collect();
                    let from = if behind { o.progress.start_slice } else { o.progress.slice };
                    let slice = free_reset_slice(t, &w.collision, from, &occupied);
                    let sl = &t.slices[slice];
                    tracing::debug!(
                        opponent = oi,
                        why = if !stuck { "crash countdown" } else { why_ai.unwrap_or("reset request") },
                        from_slice = o.progress.slice,
                        to_slice = slice,
                        pos = ?o.vehicle.position,
                        kmh = o.vehicle.speed() * 3.6,
                        engine = o.vehicle.engine_alive,
                        killed_by = o.vehicle.engine_kill,
                        wheels_down = o.vehicle.wheels.iter().filter(|w| w.contact).count(),
                        gear = o.vehicle.gear,
                        facing,
                        "opponent reset"
                    );
                    // 0x40F6A2…0x40F6DA: an opponent (`car+0x52C & 8`) is handed its
                    // racing-line point on the slice, `{line.x, centre.y, line.z}` (0x403450,
                    // `.lsp`), which 0x49B090 takes as a world position once the race runs
                    // (tick > 0x1C0); then the drop onto the road (`place_at_slice`)
                    let line = self
                        .racing_line
                        .as_ref()
                        .and_then(|l| l.points.get(slice))
                        .map_or(Vec3::ZERO, |p| Vec3::new(p[0], sl.centre.y, p[1]));
                    if exchange_seat.is_some() || net_human {
                        // a human's reset (0x40F6DE: offset zero, `car+0x52C & 8` clear), the player's own block
                        o.vehicle.place_at_slice(&w.collision, &o.specs, t.frame(slice, false), Vec3::ZERO, false, false);
                        o.vehicle.velocity = Vec3::ZERO;
                        o.vehicle.angular_velocity = Vec3::ZERO;
                        o.vehicle.airborne_count = 0;
                        o.vehicle.rpm = 0.0;
                        o.vehicle.gear = 2;
                        o.vehicle.rearm_after_reset();
                        o.vehicle.reset_countdown = 0;
                    } else {
                    o.vehicle.reset_to(o.vehicle.position, o.vehicle.orientation);
                    o.vehicle.place_at_slice(&w.collision, &o.specs, t.frame(slice, false), line, true, false);
                    // 0x40F711…0x40F724: the velocity, then 0x40F400 the spin and `+0x418`
                    o.vehicle.velocity = Vec3::ZERO;
                    o.vehicle.angular_velocity = Vec3::ZERO;
                    o.vehicle.airborne_count = 0;
                    }
                    // 0x49E421 / 0x4A03A3 / 0x4A047F: a reset clears the branch latch
                    // (`car+0xE94 = 0`) and the tracker's preferred section (`car+0xC = -1`)
                    if let Controller::Ai(d) = &mut o.controller {
                        d.clear_branch();
                    }
                    o.resets += 1;
                }
                let off_surface = w.collision.find_patch(o.vehicle.position) & 0xF == 0;
                o.vehicle.reset_countdown_start(t.slices[o.progress.slice].up.normalize(), off_surface);
            }
            // …and the cops' (their `car+0xE30` slots follow the opponents'): 0x40F740's
            // countdown, loaded by `Damage` on a hard hit, and its reset 0x40F540
            if let Some(pol) = self.road.police.as_mut() {
                let occupied: Vec<usize> = racer_slices
                    .iter()
                    .filter_map(|s| *s)
                    .chain(reset_blockers(None, self.road.traffic.as_ref(), &self.smackables))
                    .collect();
                pol.post_impact(t, &w.collision, &occupied);
            }
        }
    }
}
