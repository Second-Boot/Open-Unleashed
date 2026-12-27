//! What a traffic car wants: the AI's gate and states, the lane pass, the horn, the police (`TrafficSet`).

use super::*;

impl TrafficSet {
    /// The AI half of a tick: `AIHigh_Traffic::update` 0x406020 for every car in index order, which
    /// `0x406720` runs from `GameTick` 0x4150A9 on an even tick — purgatory and the spawn (§9, §11),
    /// the retire tests, and `AIState_Normal::update` 0x40B5A0's target speed, scripts and lane pass
    /// (§12, §23), which write only the targets `car+0xEB4` / `car+0xEB8`. `tick` is the 64 Hz game
    /// tick; `others` are the cars the lane scorers must see that this set does not own.
    ///
    /// Each car's update is thinned by the AI pass's own gate, [`ai_pass_due`] — 8 Hz inside 240 m
    /// of the nearest racer, 4 Hz beyond — and its counters step by the `[0x5E6654]` it returns.
    /// `grid` is the track's collision grid for the spawn's `Car_placeAtSlice` 0x49B090.
    pub fn ai_on(&mut self, table: &SliceTable, tick: u64, reference: Reference, others: &[LaneCar], grid: Option<&nfs_physics::collision::TriangleGrid>) {
        for i in 0..self.cars.len() {
            let Some(ai_ticks) = ai_pass_due(self.cars[i].racer_distance, false, tick, self.slot_base + i) else { continue };
            // 0x4080BD / 0x4080D2: the `scripts.bin` row is the `prsonal.bin` row
            self.cars[i].script.row = self.personality_row(i);
            if !self.ai_state(i, table, tick, ai_ticks, reference, grid) {
                continue;
            }
            // §14.4 longitudinal: step toward the target speed, never overshooting
            let (dir, factor) = (self.cars[i].dir, self.cars[i].speed_factor);
            // 0x40AF70 reads the car's own reference `car+0xED4`
            let target = target_speed(dir, self.race_dir, self.reference_of(i, reference).speed, factor).abs();
            // §12 / §23: score the three candidate lanes, move to the best one and cap the target
            // speed for the change. A traffic car's personality is row 0 (§23.10), whose lane offsets
            // are all zero, so there is no in-lane swerve to add.
            // in registration order (0x40F189): the caller's human, opponents and cops, then this
            // set's cars — the order `find_blockers`' race-order walk keeps for a tie
            // `car+0x528` of each entry (the race-order places of the previous even tick, 0x401FA2
            // walks `0x5E8B88[]` from the car's own) and the positions for 0x40E860's fine step go
            // with them; without the others' places (the unit tests) the walk sorts the cars itself
            let mut ctx = std::mem::take(&mut self.lane_ctx);
            ctx.fill(others, &self.other_places, &self.other_positions, self.cars.iter().enumerate().filter(|(j, o)| *j != i && o.active).map(|(_, o)| (o.as_lane_car(table), o.place, o.position)));
            let sl = table.slices[self.cars[i].slice];
            let c = &self.cars[i];
            let me = LaneSelf {
                slice: c.slice,
                lane: lane_of(&sl, c.lateral),
                lateral: c.lateral,
                dir: c.dir,
                speed: c.speed,
                target_speed: target * c.dir,
                half_width: c.half_extents.x,
                half_len: c.half_extents.z,
                is_traffic: true,
                // `0x40E9E0(car)` = `[0x628BC0]+4` (nSlicesLap) · `car+0xAF8` · 6.0 ([0x5B2460]) — for
                // a traffic car the metres from the lap's start to its slice, not the distance it drove
                travelled: metres(table, c.progress),
            };
            let my_scan = c.scan;
            // `0x40B4D0` (0x40B4D0…0x40B509): the script runner steps **first** — `0x40AB80(car+0xE3C,
            // [0x5E6654])` while `car+0x7F`, not a human, and `word car+0x41A == 0` (always: the only
            // store to it is `RigidBody_init`'s 0, 0x49B714) — and only then does it call the state's
            // update (`call [edx]`, 0x40B509), whose 0x401580 raises this call's requests. The port
            // stepped after the requests, starting a script one AI update early (audit 2026-09-26).
            self.step_script(i, ai_ticks);
            // 0x401060's head (0x40106C…0x401116): `s = addSlices(car+8, 2·car+0x520, −1)`; a traffic
            // car (`52C & 0x10`) re-rolls only when `s` is even, with probability `(rand16 ·
            // pers[+0x1C]) >> 16 == 1`, and then draws `car+0xEC8 = pers[0xC + 4·(rand >> 8 & 3)]` —
            // all zero in row 0, but the draws are taken. `car+0x520` is the racer slot. (The port's
            // `add_slices` runs along the race route; ±2·slot slices keep the parity either way.)
            self.personality_reroll(i, table);
            // §12.9: ask for a script when the human does something worth reacting to, then step the
            // runner. `0x401580` returns at once while `0x40E9E0(car) < 800` ([0x5B2414], 0x4015A8):
            // a traffic car on the first 800 m of the lap (its `+0xAF8` being the bare fraction), and
            // on the call that places it, whose `+0xAF8` is still the purgatory's 0.
            self.script_requests(i, table, tick, reference, &me, &ctx);

            // 0x401171…0x40123C, after the triggers: a traffic car travelling against the race
            // (`car+0xEB0 != (REVERSE ? −1 : 1)`), with cars in the race, draws `(rand16·1000) >> 16`
            // and, below 5 and while `|car+0xEC0| > 0.2` (`[0x5B23F4]`; `test ah, 0x41; jne` skips
            // `<= 0.2`), sounds `HonkPattern(car, 2, 0x20, 8)` 0x4A6DE0. The draw itself is gated on
            // `[0x5E6674] > −3` (0x4011A7…0x4011B8) — the current lane's hard cap, which 0x401000 does
            // **not** zero (it clears 0x5E6658…0x5E666C, 0x5E6694, 0x5E669C, 0x5E66A4…0x5E66AC), so
            // it still holds what the **previous** lane pass's 0x401F20 left ([`TrafficSet::lane_cap`]);
            // `[0x657404]` (split screen) is never 1 here. *(Corrected 2026-10-22: the note had the
            // test reading a zeroed scratch.)* The call
            // finds the car's audio slot and programs its honk timer (0x4A6DE0) — here the tick is
            // recorded (`honk_tick`) and the odd tick's audio update programs the timer from it.
            // (history: `game-history.md` §2.5)
            self.wrong_way_honk(i, tick, reference);
            self.lane_pass(i, table, &me, &mut ctx, my_scan, ai_ticks);
            self.lane_ctx = ctx;
        }
    }

    /// `AIHigh_Traffic::update` 0x406020's state arms ahead of `AIState_Normal`'s update: the
    /// purgatory and the spawn (state 1), the retire test (state 2) and the police reaction
    /// (states 2 / 3). `true` when the car runs the Normal update — the lane pass — this call.
    pub(super) fn ai_state(&mut self, i: usize, table: &SliceTable, tick: u64, ai_ticks: i32, reference: Reference, grid: Option<&nfs_physics::collision::TriangleGrid>) -> bool {
        // `AIHigh_Traffic::update` 0x406020. Every arm ends in `0x40B4D0` on the state object
        // the arm leaves in place, which steps the scripts (a car in the world only) and runs
        // that state's update **in the same call** — so a new state runs at once.
        if self.cars[i].purgatory_pending {
            // state 0 (0x406020 → 0x4060D5): the purgatory ctor 0x40DE10 draws the delay
            // `1 + rand_below(0x5CC4A0[n])` at 0x40DEAE, and 0x40B4D0 runs the new
            // purgatory's update in the same call
            self.cars[i].purgatory_pending = false;
            self.park(i, table, grid);
            let delay = RESPAWN_TABLE[self.cars.len().min(RESPAWN_TABLE.len() - 1)];
            // (no bus multiplier: 0x40DEC4…0x40DF30 compare `car+0x50C` with "SBUS" / "TBUS", but that is
            // `0x5D61E8[7·spec[0]]` (0x40F1AA…0x40F1BA) and `spec[0]` is `.TYPE`, which 0x4EEDA0 always
            // sets to 11 — a Porsche model name — for every slot, traffic included: the ×5 never runs.
            // Live: monaco1's second traffic car, the `eden4` bus, left purgatory on the same tick as
            // alps' non-bus car with the same delay draw.)
            self.cars[i].respawn_ticks = 1 + self.rng.below(delay) as i32;
            // 0x4060F3…0x4060FE, after the ctor (so after its delay draw): `Car_placeAtSlice(car, 0,
            // {0, 100, 0}, 1)` — the first AI pass parks the car again, 100 m above slice 0 (the
            // 0x42C80000 stored at 0x40605B), whichever slot it is
            self.park_at(i, table, grid, 100.0);
            self.purgatory_countdown(i, tick, ai_ticks);
            return false;
        }
        if !self.cars[i].active {
            // state 1 (0x40610E): the spawn gate `0x40E060` first — the delay `car+0xEE8` must
            // have run out, and if five cars are already out it re-arms the delay to 1 and says
            // no; on canyon / industrial it also says no, without re-arming, while the
            // reference car — `car+0xED4`, which the purgatory ctor 0x40DE10 set to racer 0,
            // the player — is in one of the track's windows — then, if it passes, a new
            // `AIState_Normal`, `Traffic_spawn` 0x407820, and 0x40B4D0 runs the new state's
            // update (0x406167…0x40616D) — the lane pass below. The arm also asks
            // `AIHigh+0x1C == 0` (0x40611E, and 0x4061D0 / 0x4063F4 in state 2): always true —
            // the only store to it is `AIHigh_Traffic`'s ctor's 0 (0x4064A8; every `[reg+0x1C]`
            // store in 0x401000…0x420000 and every `0x5E6774` read was checked).
            let mut spawned = false;
            if self.cars[i].respawn_ticks <= 0 {
                if self.active_count() >= MAX_ACTIVE {
                    self.cars[i].respawn_ticks = 1; // 0x40E135
                } else if self.no_spawn.iter().any(|&(a, b)| (a..=b).contains(&reference.slice)) {
                    tracing::debug!(car = i, slice = reference.slice, "traffic spawn gate: tunnel window");
                } else {
                    self.spawn(i, table, reference, grid);
                    spawned = true;
                }
            }
            if !spawned {
                // 0x406460 → 0x40B4D0 → the purgatory update 0x40E140
                self.purgatory_countdown(i, tick, ai_ticks);
                return false;
            }
        } else if self.should_retire(i, table, reference) {
            // state 2 (0x40617A): `0x407030` says retire → a new purgatory (0x40DE10, which
            // arms the delay) and 0x40B4D0 runs its update at once (0x4061C3): the countdown
            // takes its first step in the same call
            self.retire(i, table, grid);
            self.purgatory_countdown(i, tick, ai_ticks);
            return false;
        } else if self.police_reaction(i, table, reference, ai_ticks) {
            // states 2 / 3 with a cop near: `AIState_Idle`'s update ran instead of the lane pass
            return false;
        }
        true
    }

    /// `0x40B4D0`'s script step for car `i` (see [`Self::ai_on`]).
    pub(super) fn step_script(&mut self, i: usize, ai_ticks: i32) {
        let scripts = std::mem::take(&mut self.scripts);
        let before = self.cars[i].script.running();
        self.cars[i].script.step(&scripts, ai_ticks);
        if let Some(id) = self.cars[i].script.running()
            && before != Some(id)
        {
            tracing::debug!(car = i, id, "traffic script starts");
        }
        self.scripts = scripts;
    }

    /// The `prsonal.bin` / `scripts.bin` row of car `i`: `slot[slot_base + i].PERSONALITY % 5`
    /// (0x4080A4 `idiv` 5 — a signed remainder; a negative word indexes below the table, which the
    /// port does not model: row 0).
    pub(super) fn personality_row(&self, i: usize) -> usize {
        let p = self.slot_personalities.get(self.slot_base + i).copied().unwrap_or(0) % 5;
        usize::try_from(p).unwrap_or(0)
    }

    /// The brake force `car+0x1014→+0x80` of car `i`: 0x40A9B0 (called for every car of the master
    /// list by the race load's 0x4068F0, 0x406984, after 0x407EF0 gave each its personality row)
    /// stores `[0x5B240C] · pers[+0x20]` = **12 · the row's braking factor** for a car with neither
    /// `car+0x52C & 8` nor `& 0x20` (0x40A9C0…0x40A9EC; an opponent or a cop takes `[0x5B263C]` = 11,
    /// an opponent also `× 0x40B440(slot)`) into `+0x80` of the 0x84-byte block it allocates
    /// (0x40AA29) and hangs off `car+0x1014` (0x40AA83). Both controllers brake with it (0x409B46,
    /// 0x40A0E5). Live (`REFERENCE-2026-10-22-PA-TRAFFIC3.md`): the row-2 car's first drive step
    /// after its spawn took `−0.75` m/s along its forward axis in one 1/16 s step, `12 · 1.0`.
    pub(super) fn brake_force(&self, i: usize) -> f32 {
        BRAKE_TRAFFIC * PERSONALITIES[self.personality_row(i)].braking
    }

    /// 0x401060's personality re-roll for car `i` (see [`Self::ai_on`]): the draws are taken, the
    /// offset (row 0) is zero.
    pub(super) fn personality_reroll(&mut self, i: usize, table: &SliceTable) {
        let s = self.add_slices(table, self.cars[i].slice, 2 * (self.slot_base + i) as i32);
        let pers = &PERSONALITIES[self.personality_row(i)];
        if s.is_multiple_of(2) && self.rng.below(pers.reroll) == 1 {
            // car+0xEC8 (0x401116): read again only by a `flags & 8` car's lane pass (0x40128E) —
            // the spawn's 0x407671 re-reads it after its own 0x403000 — so the draw is all there is
            let _offset = pers.lane_offsets[(self.rng.rand16() & 3) as usize];
        }
    }

    /// 0x401580's script requests for car `i` (§12.9, see [`Self::ai_on`]), raised after this
    /// call's step.
    pub(super) fn script_requests(&mut self, i: usize, table: &SliceTable, tick: u64, reference: Reference, me: &LaneSelf, ctx: &LanePassCtx) {
        // the human-hit tick as the caller left it (nothing in this pass writes it)
        let hit_tick = self.cars[i].hit_by_human_tick;
        let travelled = me.travelled;
        // `0x40E9E0(human)`: the player's `+0xAF8` counts its laps
        let (my_lane, my_dir, my_speed, my_slice) = (me.lane, me.dir, me.speed, me.slice);
        let time_mode = self.time_mode;
        let mut requests: Vec<(i32, Trigger)> = Vec::new();
        if travelled >= 800.0 {
            if tick.saturating_sub(hit_tick) < 15 {
                requests.push((0, Trigger::Collision));
            }
            for (hi, h) in ctx.cars.iter().enumerate().filter(|(_, h)| h.is_human) {
                // `0x40E9E0(human)` and the horn of *this* human (the reference alone when the caller
                // gave no views: a single-player race has one human)
                let (h_laps, h_slice, h_honk) = match self.human_views.get(hi) {
                    Some(v) => (v.laps, h.slice, v.honking),
                    None => (reference.laps, reference.slice, reference.honking),
                };
                let human_m = metres(table, h_laps as f32 + table.frac(h_slice));
                let d = crate::lanes::gap_between(table, h.slice, my_slice).abs();
                // a much slower human close ahead
                if my_dir * h.speed + 40.0 < my_dir * my_speed && d < 12.0 {
                    requests.push((hi as i32, Trigger::OpponentWhizzedBy));
                }
                // in the same lane and close: 2 when `0x40E9E0(car) < 0x40E9E0(human)`, else 3
                // (0x401676…0x40169F) — metres along the lap, not the gap along the road
                if d < 12.0 && h.lane == my_lane {
                    requests.push((hi as i32, if travelled < human_m { Trigger::HumanBlocksOpponent } else { Trigger::OpponentBlocksHuman }));
                }
                // 4 / 5 (0x4016B7…0x40170B): `human+0x550 == car` and `gGameTick −
                // car+0x554 < 15` — **not** a collision: 0x417710's second sort (0x417783…
                // 0x4177F9) writes both fields on every swap, so this is "the human's last
                // swap in the `+0xAF8` order was with this car, and this car swapped within
                // 15 ticks" — an overtake ([`Self::overtakes`]). The port used the collision
                // tick until the audit of 2026-09-26. 4 when `0x40E9E0(human) <
                // 0x40E9E0(car)`, else 5 (0x4016D2…0x4016FB)
                let me_flat = self.overtake_base + i;
                let swapped = self.swap_partner.get(hi).copied().flatten() == Some(me_flat)
                    && self.swap_tick.get(me_flat).copied().flatten().is_some_and(|t| tick.saturating_sub(t) < 15);
                if swapped {
                    requests.push((hi as i32, if human_m < travelled { Trigger::OpponentPassesHuman } else { Trigger::HumanPassesOpponent }));
                }
                // trigger 6, `human honk` (0x401713…0x40174E): the slice distance under
                // 30 m (`[0x5B2408]`), the human's horn byte `human+0xD86` set, and the
                // `TIME` option `[0x657A30]` clear. The port has one human, the reference.
                if d < 30.0 && h_honk && !time_mode {
                    requests.push((hi as i32, Trigger::HumanHonks));
                }
            }
        }
        // the requests go in after this call's step (above): a trigger raised now starts
        // its script on the car's next AI update
        let c = &mut self.cars[i];
        for (target, trigger) in requests {
            tracing::debug!(car = i, target, ?trigger, "traffic script trigger");
            c.script.request(target, trigger, tick as i64);
        }
    }

    /// 0x401171…0x40123C: a traffic car against the race direction draws its honk (see
    /// [`Self::ai_on`]).
    ///
    /// **Gated on a human within 360 m**: 0x40119F `test eax, eax; je` reads `eax` as 0x407C20 left
    /// it (0x40116C — nothing between writes `eax`): the first human of `0x5E8C00[0 … [0x5E8BFC])`
    /// within `[0x5B25CC]` = 360 m by the octagonal x–z distance (0x407C20), or 0. *(The note had
    /// the return as discarded and the gate as `[0x5E8B58]`, the car count: the port drew on every
    /// call of an oncoming car — one draw too many at the s4-traffic trace's first spawn, 994, with
    /// the human 380 m away, `REFERENCE-2026-10-22-PA-TRAFFIC.md`.)*
    pub(super) fn wrong_way_honk(&mut self, i: usize, tick: u64, reference: Reference) {
        if self.lane_cap <= -3.0 {
            return;
        }
        let pos = self.cars[i].position;
        let near = if self.human_views.is_empty() {
            oct_distance(pos, reference.position) <= 360.0
        } else {
            self.human_views.iter().any(|h| oct_distance(pos, h.position) <= 360.0)
        };
        if self.cars[i].dir != 1.0 && near {
            let r = self.rng.below(1000);
            if r < 5 && self.cars[i].speed.abs() > 0.2 {
                tracing::debug!(car = i, "traffic honks: HonkPattern(car, 2, 0x20, 8)");
                self.cars[i].honk_tick = Some(tick);
            }
        }
    }

    /// §12 / §23's lane pass for car `i`: the blockers, the scorers (with §12.3's script reactions),
    /// the pick, the lateral target and the speed cap, written to the car.
    pub(super) fn lane_pass(&mut self, i: usize, table: &SliceTable, me: &LaneSelf, ctx: &mut LanePassCtx, my_scan: i32, ai_ticks: i32) {
        let mut sc = LaneScratch::default();
        let one_way = self.one_way;
        let mut scan = my_scan;
        ctx.find_blockers(&mut sc, table, me, self.cars[i].position, self.cars[i].place, &PERSONALITIES[self.personality_row(i)]);
        // 0x401F20 leaves the current lane's hard cap in `[0x5E6674]` for the next lane pass's honk gate
        self.lane_cap = sc.hard[1];
        sc.score_own_side(me, one_way, true);
        // §12.3's script reactions push the same lane scores the scorers do
        {
            let fine_ok = ctx.fine_ok();
            let r = &self.cars[i].script;
            // SWERVE (0x40146E…0x4014E7): the weave runs while the target is **more** than 12 m
            // away — `fcomp [0x5B240C]; test ah, 0x41; jne skip` at 0x40149B…0x4014A6 skips
            // `|d| <= 12` (the port had `< 12`, after the note). No shipped script uses SWERVE
            // (`traffic.md` §30.x), so this is dead data either way.
            if let Some(t) = r.query(nfs_formats::scripts::mask::SWERVE)
                && let Some(o) = ctx.cars.get(t.max(0) as usize)
                && crate::lanes::gap_between(table, o.slice, me.slice).abs() > 12.0
            {
                // a deterministic 1 Hz weave off the script's own timer, not a random draw:
                // `0x40AC80(script)`, `cdq; and edx, 0x1F; add; sar 5` = the signed `/ 32`
                if (r.timer() / 32) & 1 == 1 {
                    sc.score[0] += 30.0;
                } else {
                    sc.score[2] += 30.0;
                }
            }
            if let Some(t) = r.query(nfs_formats::scripts::mask::SWIPE)
                && let Some(o) = ctx.cars.get(t.max(0) as usize)
                // `0x40E860(car, o)` (0x401503: `push edi` the target, `push esi` the car) is
                // positive when **this car** is ahead — `gap_fine(car, o)`, the slice gap and
                // inside ±12 m the offset on this car's slice forward; the port had the
                // arguments the other way round, i.e. the sign flipped. Then `· car+0xEB0 < 4`
                // (0x40150A…0x401522, `test ah, 1`). Dead data for traffic: row 0 has no SWIPE.
                && crate::lanes::gap_fine(table, me.slice, o.slice, fine_ok.then(|| ctx.positions.get(t.max(0) as usize).map(|p| (self.cars[i].position, *p))).flatten()) * me.dir < 4.0
            {
                match o.lane.cmp(&me.lane) {
                    std::cmp::Ordering::Greater => sc.score[2] += 5.0,
                    std::cmp::Ordering::Less => sc.score[0] += 5.0,
                    std::cmp::Ordering::Equal => {}
                }
            }
        }
        sc.score_blockers(me);
        sc.score_abreast(table, me, &ctx.cars);
        sc.score_lane_exists(table, me, &mut scan, ai_ticks);
        sc.score_narrowing(table, me);
        sc.score_shoulders(table, me, &ctx.cars);
        let (slot, lane) = sc.pick(me);
        if lane != me.lane {
            tracing::debug!(car = i, from = me.lane, to = lane, scores = ?sc.score, "traffic lane change");
        }
        let lateral_target = sc.lateral_target(table, me, lane, slot, &ctx.cars);
        if (lateral_target - sc.lane_centre(table, me, lane)).abs() > 0.01 {
            tracing::debug!(car = i, lane, lateral_target, centre = sc.lane_centre(table, me, lane), "traffic squeezes past");
        }
        let capped = sc.capped_target(me, lane, lateral_target, self.cars[i].lateral_rate, &ctx.cars);
        let c = &mut self.cars[i];
        c.scan = scan;
        c.lateral_target = lateral_target;
        c.target_speed = capped;
    }

    /// `0x417710`'s second sort (0x417783…0x4177F9), at the end of `0x417800` on an even tick — after
    /// the Sc32 list, before the Sc64 progress update: `0x5E8BAC[]` bubble-sorted ascending by
    /// `car+0xAF8` (a swap when the earlier key is **greater**, `test ah, 0x41; jne` skipping `<=`),
    /// and on every swap both cars record each other in `+0x550` and the tick in `+0x554`. `keys` is
    /// every car's `car+0xAF8` in registration order (the human, the opponents, the cops, the
    /// traffic — `0x40F189`, which is also the array's initial order); `base` is where this set's
    /// car 0 sits in it. 0x401580's triggers 4 / 5 read the result.
    pub fn overtakes(&mut self, keys: &[f32], tick: u64, base: usize) {
        let n = keys.len();
        if self.overtake_order.len() != n {
            self.overtake_order = (0..n).collect();
            self.swap_partner = vec![None; n];
            self.swap_tick = vec![None; n];
        }
        self.overtake_base = base;
        loop {
            let mut swapped = false;
            for j in 0..n.saturating_sub(1) {
                let (a, b) = (self.overtake_order[j], self.overtake_order[j + 1]);
                if keys[a] > keys[b] {
                    self.swap_partner[a] = Some(b);
                    self.swap_partner[b] = Some(a);
                    self.swap_tick[a] = Some(tick);
                    self.swap_tick[b] = Some(tick);
                    self.overtake_order.swap(j, j + 1);
                    swapped = true;
                }
            }
            if !swapped {
                break;
            }
        }
    }

    /// The chase targets this pass: [`Self::chase_targets`], or the human alone. Borrowed — nothing
    /// is copied unless the list is empty (the human alone).
    pub(super) fn targets_of(chase_targets: &[ChaseTarget], reference: Reference) -> std::borrow::Cow<'_, [ChaseTarget]> {
        if chase_targets.is_empty() { std::borrow::Cow::Owned(vec![reference.into()]) } else { std::borrow::Cow::Borrowed(chase_targets) }
    }

    /// Car `i`'s reference `car+0xED4` as a chase target.
    pub(super) fn reference_of(&self, i: usize, reference: Reference) -> ChaseTarget {
        match self.chase_targets.len() {
            0 => reference.into(),
            n => self.chase_targets[self.cars[i].reference.min(n - 1)],
        }
    }

    /// The chase targets in `0x5E8B88[]`'s order — by the place each holds in the array the previous
    /// even tick's `0x417710` sorted ([`crate::race_order::RaceOrder`], carried 2026-09-26; before
    /// that a fresh sort on the key, ties in registration order).
    pub(super) fn race_order(targets: &[ChaseTarget]) -> Vec<usize> {
        let mut order: Vec<usize> = (0..targets.len()).collect();
        order.sort_by_key(|&a| targets[a].place);
        order
    }

    /// `0x405ED0(this, &out)` — the nearest cop in the world by `|0x40E6E0(car, cop)|` (the first of
    /// equals, from 20000; `car+0xECC & 4` skipped, 0x405F0F), and whether it counts: within 75 m
    /// (`[0x5B257C]`) and either moving faster than 2 m/s (`[0x5B2580]`, 0x405FDB…0x405FF7) or,
    /// slower, with a perp claimed (`AIHigh+0x58`, 0x405FC0…0x405FC5). Exactly 2 m/s counts
    /// neither way. The `*out` flag is not read by 0x406020.
    pub(super) fn cop_near(&self, i: usize, table: &SliceTable) -> bool {
        let slice = self.cars[i].slice;
        let mut best: Option<(&CopView, f32)> = None;
        for c in self.cops.iter().filter(|c| c.in_world) {
            let d = crate::lanes::gap_between(table, slice, c.slice).abs();
            if d < best.map_or(20000.0, |b| b.1) {
                best = Some((c, d));
            }
        }
        let Some((cop, d)) = best else { return false };
        let v = cop.speed.abs();
        d < 75.0 && ((v < 2.0 && cop.has_target) || v > 2.0)
    }

    /// `AIHigh_Traffic::update` 0x406020's states 2 and 3 around a cop (`traffic.md` §11, read to the
    /// instruction 2026-09-26, §34.4), for a car in the world whose retire test has said no. Returns
    /// true when the car is (now) stopped and `AIState_Idle`'s update 0x40CAB0 ran in place of the lane
    /// pass; false when `AIState_Normal`'s update is to run — including a car that has just left
    /// state 3, whose new Normal runs in the same call (0x406456 → 0x406460).
    ///
    /// * State 2 (0x4061D0…0x40634C): `0x405ED0` finds no cop → `+0x18 = 0`, drive. A cop and `+0x18
    ///   == 0` → `r = (rand16 · 10) >> 16` (0x4061F6…0x406227): `r < 1` → `AIState_Idle` mode 1, stop
    ///   dead; `r < 8` → `AIState_Idle` + `0x40CB40(extent)`, pull over; else `+0x18 = 1` and drive. The
    ///   extent (0x4062CE…0x406307) is `laneWidthB · lanesB` when `car+0xEB0 == 1`, else `laneWidthA ·
    ///   lanesA`, of the car's slice — **positive in both** (no `fchs`), so an oncoming car pulls over
    ///   across the road (the original's own oddity, kept). In the port's frame that is the car's own
    ///   side's product, negated on a backwards table (which swaps the sides and negates the
    ///   lateral; `SliceTable::backwards`).
    /// * State 3 (0x40634D…0x4063DE): a cop still near (or `car+0x52C & 0x400`, never traffic) → stay
    ///   stopped; else a new `AIState_Normal`, state 2, run at once.
    ///
    /// Either way 0x40B4D0 steps the script runner first (§34.3).
    pub(super) fn police_reaction(&mut self, i: usize, table: &SliceTable, reference: Reference, ai_ticks: i32) -> bool {
        let near = self.cop_near(i, table);
        if self.cars[i].stopped.is_none() {
            if !near {
                self.cars[i].ignore_cops = false;
                return false;
            }
            if self.cars[i].ignore_cops {
                return false;
            }
            let r = self.rng.below(10);
            let c = &mut self.cars[i];
            if r >= 8 {
                c.ignore_cops = true;
                tracing::debug!(car = i, "traffic ignores the cop");
                return false;
            }
            let mode = if r < 1 {
                StopMode::Dead
            } else {
                let sl = &table.slices[c.slice];
                let extent = if c.dir == 1.0 { sl.lane_width_b * sl.lanes_b as f32 } else { sl.lane_width_a * sl.lanes_a as f32 };
                // the port's backwards table (`SliceTable::backwards`; `race_dir` stays +1 there)
                // negates the lateral
                StopMode::PullOver(if table.backwards { -extent } else { extent })
            };
            c.stopped = Some(mode);
            tracing::debug!(car = i, ?mode, "traffic stops for a cop");
        } else if !near {
            self.cars[i].stopped = None;
            tracing::debug!(car = i, "traffic drives on: no cop near");
            return false;
        }
        // 0x40B4D0: the script step, then `AIState_Idle::update` 0x40CAB0
        let scripts = std::mem::take(&mut self.scripts);
        self.cars[i].script.step(&scripts, ai_ticks);
        self.scripts = scripts;
        let race_dir = self.race_dir;
        let ref_speed = self.reference_of(i, reference).speed;
        let c = &mut self.cars[i];
        match c.stopped {
            Some(StopMode::Dead) => {
                c.target_speed = 0.0;
                c.lateral_target = c.lateral;
            }
            Some(StopMode::PullOver(x)) => {
                // `d = car+0xED0 − this+8`: `d <= −1` or `d >= 1` (0x40CAD7…0x40CAFA) → 0x40AF70's
                // target speed × 0.25 (`[0x5B2468]`); inside the metre, 0
                let d = c.lateral - x;
                c.target_speed = if d <= -1.0 || d >= 1.0 { target_speed(c.dir, race_dir, ref_speed, c.speed_factor) * 0.25 } else { 0.0 };
                c.lateral_target = x;
            }
            None => unreachable!(),
        }
        true
    }
}
