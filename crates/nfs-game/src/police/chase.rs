//! A cop's behaviour: the chase, the patrol and the drive that follows (`Police`).

use super::*;

impl Police {
    pub(super) fn run(&mut self, scene: ChaseScene, mut spawn: Option<(&[usize], &mut dyn FnMut() -> u32)>, due: &dyn Fn(usize) -> Option<i32>, grid: Option<&TriangleGrid>) {
        let ChaseScene { table, tick, target, others } = scene;
        // `AIHigh+0x60`, the rank, is each cop's place in the perp's roster (`0x403C00`, run by the
        // cop itself when it claims the perp and on each of its state-4 ticks — [`Police::roster_bubble`]),
        // not a sort of all the chasers. (history: `game-history.md` §1.15)
        for i in 0..self.cars.len() {
            // 0x406745…0x406770: the AI pass's gate, and `[0x5E6654]` for this update
            let Some(ai_ticks) = due(i) else { continue };
            if self.cars[i].purgatory_pending
                && let Some((_, rand16)) = spawn.as_mut()
            {
                self.purgatory_init(table, i, &mut **rand16, grid);
                continue;
            }
            if !self.cars[i].active {
                // state 1: search, and on a record place the car (0x407890, [`Police::deploy_as`])
                // and run the new state's update at once (0x404243) — the `placed` arm below
                let Some((humans, rand16)) = spawn.as_mut() else { continue };
                let Some(rec) = self.find_spawn_point(table, tick, humans, &mut **rand16) else { continue };
                // 0x40419B…0x4041BB: the record-kind-1 arm steps the shared word once and discards it
                // before the placement (live, alps tick 986: the draw between 0x4055E2 and the placement's eight)
                rand16();
                let wanted = self.wanted;
                if !self.deploy_as(table, i, rec, tick, wanted, grid) {
                    continue;
                }
            }
            // State 9, `AIState_GotoSlice` (arm 0x40501E): the cop gives its slot on the perp back
            // (0x403BA0) and drops the target (`+0x58 = 0`), then asks `0x40E330(state, 10.0)` —
            // `|0x40E740(car, state+0x08)| < 10`, the signed track gap to the goal slice. Once it
            // holds, an `AIState_Normal` (0x40B5D0) replaces the GotoSlice, the state becomes **2**
            // and 0x405092 runs the *new* state's update in the same tick, which is the patrol drive.
            // Until then the GotoSlice keeps driving. The arm has none of state 4's give-up tests,
            // so this comes before them.
            if let Some(goal) = self.cars[i].goto_slice {
                // 0x405024…0x405045: `+0x58` given back (0x403BA0) and cleared — once, the first
                // state-9 tick after the stuck one
                self.release(i);
                if track_distance(table, self.cars[i].slice, goal).abs() < GOTO_SLICE_ARRIVED {
                    self.cars[i].goto_slice = None;
                    self.cars[i].chasing = false;
                    // `AIState_Normal::update` 0x40B5A0 never writes `car+0xEAC`, so the direction
                    // the GotoSlice asked for (0x40E1F8 / 0x40E207) stands, and 0x408360 keeps
                    // granting it below 8.889 m/s until the next chase writes its own.
                    // The lights stay on through this tick (nothing in state 9 or `AIState_Normal`
                    // touches them); state 2's head (0x4042DA) clears them next tick, before
                    // `0x405220` re-acquires the still-wanted perp and a fresh chase is built.
                    self.patrol(table, i, target, others, ai_ticks);
                    tracing::debug!(cop = i, "police GotoSlice reached; back to state 2");
                } else {
                    self.goto_slice(table, i, target, others, ai_ticks);
                }
                continue;
            }
            // State 1's type-1 arm (0x40419B…0x4042BE) placed the cop this tick and ran the new
            // state's update itself (0x404243) — `AIState_Normal` (state 2) or `AIState_Stop` mode 1
            // (state 3), lights off from state 1's head (0x403F4A) — then returned: no acquire and
            // no give-up test until the next tick. §17.5b.
            if std::mem::take(&mut self.cars[i].placed) {
                self.patrol(table, i, target, others, ai_ticks);
                continue;
            }
            let mut built_parked = false;
            if self.cars[i].chasing {
                self.chase_head(table, i, target, tick, ai_ticks, &mut spawn);
            } else {
                built_parked = self.patrol_head(table, i, target, tick, ai_ticks);
            }
            // §17.5 give-up: too far (`0x4071E0` — in state 4 at 0x40484D, in state 2 at 0x4043D6
            // also right after it built a chase, in state 3 at 0x404E80 only when it built none).
            // A finished perp is **not** a give-up: the cop dropped to state 2 above and patrols
            // until this test sends it to purgatory. (history: `game-history.md` §1.18)
            // `0x4071E0(car)` measures to `car+0xED4`, the reference car — the racer that led when
            // the cop was placed — not to the target: octdist over X/Z (`+0x330` / `+0x338`, the
            // 0.25 at `[0x5B2468]`) `> 216.0`. (history: `game-history.md` §1.19)
            let (ref_pos, _) = self.reference_of(i, target);
            if crate::traffic::oct_distance(self.cars[i].position, ref_pos) > GIVE_UP_DISTANCE && !built_parked {
                self.retire(i);
                continue;
            }
            if !self.cars[i].chasing {
                self.patrol(table, i, target, others, ai_ticks);
                continue;
            }
            // Too long unable to reach the target's lane (`chase+0x90 > 160`, counted by `0x40DA00`):
            // the original does **not** drop the cop. State 4 (0x4044FC…0x404548) builds an
            // `AIState_GotoSlice(car, [[car+0xED4]+8], 0)` — the **reference car's** slice — deletes
            // the chase through `[vt+4]`, and sets state 9. The rest of the state-4 arm then runs on
            // (its give-up tests are the ones above) and 0x405092 drives the GotoSlice this very
            // tick. (history: `game-history.md` §34.4)
            // (0x404551… keeps using `ebx`, the chase it has just freed — 0x40CCA0 / 0x40CD50 write
            // into freed memory; nothing reads it again, so there is nothing to port.)
            if self.cars[i].stuck_ticks > STUCK_LIMIT {
                let (_, goal) = self.reference_of(i, target);
                let c = &mut self.cars[i];
                c.goto_slice = Some(goal);
                c.stuck_ticks = 0;
                // the Chase's deleting dtor 0x40CC10 zeroes `car+0x1064…0x1070`, `+0x1078`, `+0x107C`
                // (the ram aim point) and puts `car+0x1098` / `+0x109C` back to 1.0
                c.aim_point = Vec3::ZERO;
                c.boost_engine = 1.0;
                c.boost_speed = 1.0;
                c.ram = false;
                c.lane_override = 0.0;
                c.lane_bias = 0.0;
                // the slot is given back by state 9's own arm on the next tick (0x40503A)
                tracing::debug!(cop = i, "police stuck 160 ticks: GotoSlice to the reference car's slice (state 9)");
                self.goto_slice(table, i, target, others, ai_ticks);
                continue;
            }

            // `AIState_Chase::update` 0x40CF70 — `0x40CD70` first: the tracker, the geometry, the
            // aim point cleared, the ram mode lapsed, the boost charged and reset
            self.chase_geometry(table, i, target, tick, ai_ticks);
            let gap = self.cars[i].chase_gap;
            let lateral_err = self.cars[i].chase_lat_err;
            let mode = self.chase_mode(i, target, gap);
            self.cars[i].mode = Some(mode);
            // CATCH-UP (0x40D049 / 0x40D055) and PURSUE (0x40D6FE / 0x40D70A) point the car at the
            // target — `chase+0x68 > 0` → −1, else +1, behind `gGameTick > chase+0x44`, which only
            // the ctor writes (0), so always; CLOSE-QUARTERS writes no `cop+0xEAC` at all, so a cop
            // holding a slot ahead of the target keeps whatever was asked last. Every behaviour
            // spends the boost.
            if !matches!(mode, ChaseMode::CloseQuarters) {
                self.cars[i].requested_dir = if gap > 0.0 { -1.0 } else { 1.0 };
            }
            // `0x40CE80`'s human test is `0x40E6E0(cop, human)`, the plain slice gap
            let human_gap = track_distance(table, self.cars[i].slice, target.slice);
            self.apply_boost(i, tick, human_gap, true);
            // CLOSE-QUARTERS in the ram mode runs `0x40CE80(this, 0)` again (0x40D19F) — the boost
            // without the human suppression — before its `0x40AF70` (0x40D507). (history: `game-history.md` §1.22)
            if matches!(mode, ChaseMode::CloseQuarters) && self.cars[i].ram {
                self.apply_boost(i, tick, human_gap, false);
            }

            let mut speed = self.base_target_speed(i, target);
            match mode {
                // §27.7: flat out, no cap at all; out of the slot (`chase+0x78 = 0`, 0x40D029)
                ChaseMode::CatchUp => self.cars[i].slot_ticks = 0,
                // §27.8, the formation controller in full: compare the sector the cop is in with
                // the one its formation slot wants, pick a speed to close the difference and bias
                // the lateral aim toward the slot.
                ChaseMode::CloseQuarters => speed = self.close_quarters(table, i, target, ChaseError { gap, lateral_err }, ai_ticks, speed),
                // §27.9: the distance ladder is a cap on the 100 m/s base, and `hard` rams
                ChaseMode::Pursue { hard } => {
                    let d = crate::traffic::oct_distance(self.cars[i].position, target.position);
                    let v = pursue_cap(self.cars[i].level, d);
                    speed = if self.cars[i].dir >= 0.0 { speed.min(v) } else { speed.max(-v) };
                    // out of the slot (`chase+0x78 = 0`, 0x40D6D6)
                    self.cars[i].slot_ticks = 0;
                    if hard {
                        // 0x40D9A7…0x40D9EF, after the lane pass: `car+0x1064… = target.pos`,
                        // `car+0x1070 = target+0xED0` — and `car+0x1078 = target+0xED0`, `+0x107C =
                        // 15`, which nothing reads before the next `0x40CD70` puts both back to 1.0
                        // (or the chase's dtor zeroes them), so they are not carried
                        self.cars[i].aim_point = target.position;
                        self.cars[i].aim_lateral = target.lateral;
                    }
                }
            }
            // §27.7's U-turn needs nothing here: asking for the opposite direction makes the
            // throttle windows fail (`car+0xEAC == car+0xEB0` at 0x409AAF / 0x40A09B, which
            // `aidrive` carries), so the cop brakes to a stop, 0x408360 flips it and it drives
            // back. `car+0xEB8` itself keeps what `0x40AF70` and the behaviour gave it. (history: `game-history.md` §1.25)
            self.cars[i].target_speed = speed;

            // §12/§23 lane pass, with §27.10's `0x40DA00` in front of the scorers: every behaviour
            // calls it (0x40D07F, 0x40D653, 0x40D985), and it runs the stuck timer
            self.lane_pass(table, i, target, others, true, ai_ticks);
        }
    }

    /// State 4's head (0x40444C…0x404719, then its `0x405220`, 0x40471F): the lights, the roster
    /// step and re-aim, the ram latch (§27.4), the nudge's LCG roll and the acquire / drop.
    pub(super) fn chase_head(&mut self, table: &SliceTable, i: usize, target: &ChaseTarget, tick: u64, ai_ticks: i32, spawn: &mut Option<(&[usize], &mut dyn FnMut() -> u32)>) {
        // state 4's head (0x40444C…0x404455) sets `car+0xECC & 2`, the lights, before its
        // give-up tests
        self.cars[i].lights = true;
        // The arm in the binary's order (0x4044FC…0x404719), before its `0x405220`: the stuck
        // test (acted on below, after the give-up test — the GotoSlice is only driven if
        // the cop is still out), then on the live chase the roster, the ram latch and the
        // nudge. The nudge's LCG step comes even on a stuck tick (0x4046E1 runs on the
        // freed chase), and before any drop or give-up. (history: `game-history.md` §1.16)
        let stuck = self.cars[i].stuck_ticks > STUCK_LIMIT;
        // 0x404600…0x404666: the roster answers this cop's rank; a changed rank re-aims the chase
        // at the new formation slot through `0x40CCA0` — but only outside the ram mode, so a
        // cop that is ramming keeps its slot (and `AIHigh+0x60` still takes the new rank).
        let lvl = self.cars[i].level.min(2);
        // (On a stuck tick the roster step still runs — it is the perp's object, 0x40460D —
        // while the re-aim, the latch and the nudge would write the freed chase.)
        let r = self.roster_bubble(table, i);
        if r != self.cars[i].rank {
            self.cars[i].rank = r;
            if !stuck && !self.cars[i].ram {
                self.retarget(table, i, target, FORMATION[lvl][r.min(5)], tick, ai_ticks);
            }
        }
        // §27.4, 0x40466B…0x4046CE, read to the instruction 2026-09-26: the chase latches the ram
        // mode for 8 / 12 / 18 s (`0x40CD50`, only while it is not already on) when the cop has
        // held its formation slot for **more** than `0x5CBEA0[lvl]+0x00` = 10 / 8 / 4 ticks of
        // `[0x5E6654]` (`chase+0x78`, `jle` skips), sits within `+0x04` = 10 / 14 / 18 m of the
        // tracked target laterally (`|chase+0x6C|`) and within `+0x08` = 13 / 15 / 18 m of it
        // along the road (`|chase+0x68|`), both strict. The arm reads what the last `0x40CD70` /
        // CLOSE-QUARTERS left. (history: `game-history.md` §1.17)
        let hold = self.cars[i].slot_ticks > CLOSE_IN_SLOT_TICKS[lvl] && self.cars[i].chase_lat_err.abs() < CLOSE_IN_LATERAL[lvl];
        if !stuck && !self.cars[i].ram && hold && self.cars[i].chase_gap.abs() < CLOSE_IN_GAP[lvl] {
            tracing::debug!(cop = i, tick, "police ram: close-in mode latched (0x4046CE)");
            self.cars[i].ram = true;
            self.cars[i].ram_until = tick + CLOSE_IN_TICKS[lvl];
        }
        // 0x4046D3…0x404719: the nudge. `0x403850(cop, 0.25, target)` rolls the shared LCG on
        // every state-4 tick and then asks whether the cop is alongside and just ahead; if so
        // and the ram mode is off, `0x40CCA0` re-aims the chase at the offset `{0, 0, 0}` —
        // right on the target, and latched until the next rank change — and `0x40CD50(chase, 1,
        // 0x20)` rams for half a second. (Without the LCG — the unit tests' `update` — no roll.)
        if let Some((_, rand16)) = spawn.as_mut() {
            let r = rand16();
            if !stuck && nudge_roll(ai_ticks, r) && self.alongside(table, i, target) && !self.cars[i].ram {
                self.retarget(table, i, target, [0.0; 3], tick, ai_ticks);
                self.cars[i].ram = true;
                self.cars[i].ram_until = tick + NUDGE_TICKS;
                tracing::debug!(cop = i, tick, "police nudge: dead-on ram for 0x20 ticks (0x404714)");
            }
        }

        // State 4 runs `0x405220` itself (0x40471F). With no wanted perp left both of its
        // passes come up empty (pass 1's `lim` is 0 for a clean perp, pass 2 asks for
        // `perp+0x78 != 0`), and since the cop still holds a target it releases the slot
        // (0x403BA0) and clears `+0x58` (0x4053E9…0x405424). 0x404795 then sees the target
        // gone and takes 0x4047D9, which builds an
        // `AIState_Normal`, deletes the chase (its dtor 0x40CC10 resets the aim point and
        // the boost) and sets **state 2** — no `car+0xEAC` write, the lights left on this
        // tick. The give-up test (0x404840) still runs, and then 0x405092 runs the Normal's
        // update, i.e. the patrol drive. 0x40479F sends a **finished** target
        // (`tgt+0xB50 >= 2`) down the same exit; with one human it is the drop that fires
        // first, since the perp's own tick (0x4059C0, before any cop's) has already
        // cleared `+0x78` — see [`perp_update`].
        // A different perp would re-rank and re-aim the chase (0x404728…0x40477F, 0x40CCA0);
        // only the human can be wanted, so the same one is kept (`best == old`, 0x40536F).
        let got = self.acquire(table, i, target);
        if got.is_some() {
            self.cars[i].target = got;
        }
        if got.is_none() || target.finished {
            self.drop_chase(i);
            tracing::debug!(cop = i, "police target dropped; back to state 2");
        }
    }

    /// State 2's / 3's head (0x4042DA / 0x404D75): the lights off and `0x405220`'s acquire, which
    /// builds the chase. Returns whether the chase was built on a parked cop (the give-up test
    /// skips such a cop this tick).
    pub(super) fn patrol_head(&mut self, table: &SliceTable, i: usize, target: &ChaseTarget, tick: u64, ai_ticks: i32) -> bool {
        let mut built_parked = false;
        // State 2's head (0x4042DA) / state 3's (0x404D75) clear the lights; then
        // `0x405220` (0x4042F8 / 0x404D86) looks for a perp. With one human its second pass
        // (0x4052FA…) takes the wanted perp whatever the slot count says, so every patrol
        // car gets it; the chase is built (0x4043A8 / 0x404E4B, state 4) and its update runs
        // this very tick (0x405092 / 0x404E70) with the lights still off. The orders
        // (`AIHigh+0x20`) that could also move state 3 are never set in this build (§17.5b).
        self.cars[i].lights = false;
        if let Some(p) = self.acquire(table, i, target) {
            // 0x4053AC / 0x4053C3: `+0x58` and the claim on the perp; 0x404316 the rank
            self.cars[i].target = Some(p);
            self.cars[i].rank = self.roster_claim(table, i);
            built_parked = self.cars[i].parked;
            self.build_chase(table, i, target, tick, ai_ticks);
        }
        built_parked
    }

    /// `AIState_Chase::update` 0x40CF70's dispatch (§27.6) on the gap `chase+0x68` that
    /// [`Police::chase_geometry`] left.
    pub(super) fn chase_mode(&self, i: usize, target: &ChaseTarget, gap: f32) -> ChaseMode {
        // `chase+0x64` = sign of the cop's `car+0xEC0` and `chase+0x60` = sign of the tracked
        // target speed `chase+0x40` (0x40CD81…0x40CDBB), `>= 0` giving +1 for both
        let sign_speed = if self.cars[i].speed >= 0.0 { 1.0 } else { -1.0 };
        let sign_tgt = if self.cars[i].tracker.speed >= 0.0 { 1.0 } else { -1.0 };

        // §27.6 dispatch: `dv` and `slow` read the target's own `car+0xEC0` (0x40CF9A, 0x40CFF4),
        // not the tracked one
        let dv = self.cars[i].speed - target.speed;
        let adv = dv.abs();
        let near = gap.abs() * 0.025;
        let slow = target.speed.abs() < 6.667;
        if near > adv && gap.abs() > 140.0 {
            ChaseMode::CatchUp
        } else if sign_tgt * sign_speed == 1.0 && !slow {
            // 0x40D09B…0x40D0B3: `chase+0x60 · chase+0x64 == 1` — the cop and the target travel
            // the same way. (history: `game-history.md` §1.20)
            ChaseMode::CloseQuarters
        } else if sign_speed * gap >= 0.0 && !slow {
            ChaseMode::CatchUp
        } else {
            // 0x40D0D6…0x40D10D: `fcomp 26.67 ; test ah, 0x41 ; je push 0` — the flag is 0 when
            // `adv` is **above** 26.67, and the same idiom on `|chase+0x68|` against 80 (`[0x5B26D4]`),
            // so the ram is for a cop that is close and not closing fast. (history: `game-history.md` §1.21)
            ChaseMode::Pursue { hard: adv <= 26.67 && gap.abs() <= 80.0 }
        }
    }

    /// §27.8's formation controller (CLOSE-QUARTERS): the sector the cop is in against the one its
    /// slot wants, the speed that closes the difference (returned, from `speed`) and the lateral
    /// aim toward the slot.
    pub(super) fn close_quarters(&mut self, table: &SliceTable, i: usize, target: &ChaseTarget, err: ChaseError, ai_ticks: i32, mut speed: f32) -> f32 {
        let ChaseError { gap, lateral_err } = err;
        let lvl = self.cars[i].level.min(2);
        let dir = self.cars[i].dir;
        let (hw, hl) = (target.half_width, target.half_length);
        let ram = self.cars[i].ram;
        let offset = self.cars[i].formation;
        // `chase+0x58` / `+0x5C`: the sectors of the latched offset. In the ram mode the
        // slot is "dead on" and the boost is not suppressed (0x40D194).
        let (want_lon, want_lat) = if ram { (0, 0) } else { (self.cars[i].want_lon, self.cars[i].want_lat) };
        let lat = sector(dir * lateral_err, -hw, hw);
        let g = dir * gap;
        let p = sector(g, 2.0 - hl, hl + 2.0);
        let lon = sector(g, -(hl + 2.0), hl + 2.0);
        self.cars[i].slot_ticks = if lat == want_lat && p == want_lon { self.cars[i].slot_ticks + ai_ticks } else { 0 };
        let (mut ok, mut m, mut sub) = (true, 0, 0);
        if want_lon * lon == -1 {
            m = if want_lat != 0 { want_lat } else { -1 };
        } else if want_lat * lat == -1 && lon == 0 {
            sub = -1;
            ok = false;
        } else if want_lat == 0 && lon == 0 && !ram {
            ok = false;
        } else if want_lon == 1 && lon == 1 && lat == 0 && gap < 20.0 {
            sub = -2;
        }
        // the target speed the slot implies, from the tracked `|chase+0x40|`
        let mut want = self.cars[i].tracker.speed.abs();
        if p < want_lon {
            want *= 1.4; // behind the slot: chase
        } else if p > want_lon || sub == -1 {
            want *= close_quarters_factor(gap); // ahead of it: ease off
        } else if gap <= 20.0 {
            // 0x40D3BC: the **signed** `chase+0x68` against 20 (`test ah, 0x41 ; jne`), so a
            // cop more than 20 m behind its slot keeps the target's speed here too.
            // (history: `game-history.md` §1.23)
            // The branch at 0x40D3CC (`> 20` and `< 10`) is dead.
            if sub == -2 {
                want *= CLOSE_QUARTERS_SLOW[lvl];
            }
        } else {
            want *= close_quarters_factor(gap);
        }
        // `cop+0xEB8 = dir · max(5, min(S, |cop+0xEB8|))`
        speed = dir * want.min(speed.abs()).max(5.0);
        if ok {
            // `chase+0x38`, the tracked target lateral
            let base = self.cars[i].tracker.lateral;
            let (y, bias) = if ram {
                (base, 30.0)
            } else {
                // `+ dir·(half width + 6)` when the cop has to swing out, else the
                // slot's own lateral offset; then clamped onto the road
                let y = base + if m != 0 { dir * (hw + 6.0) } else { dir * offset[0] };
                // 0x40D5CF…0x40D638: clamped to `[−rec+0x48·rec+0x38, rec+0x4C·rec+0x3C]`
                // of the cop's slice — lane width × lane count on each side, not the road
                // half-widths `rec+0x40` / `+0x44` (history: `game-history.md` §34.5)
                let sl = &table.slices[self.cars[i].slice.min(table.slices.len() - 1)];
                (y.max(-(sl.lane_width_a * sl.lanes_a as f32)).min(sl.lane_width_b * sl.lanes_b as f32), 15.0)
            };
            // 0x40D642 / 0x40D64B: `car+0x1078 = y`, `car+0x107C = 15 / 30` — the lane
            // pass that follows honours it through `0x402790`. (history: `game-history.md` §1.24)
            self.cars[i].lane_override = y;
            self.cars[i].lane_bias = bias;
        }
        speed
    }

    /// The lane scorers plus `0x40DA00`'s bias toward the target's lane.
    /// One tick of a patrolling cop: the traffic speed ladder, the same lane pass and the same drive
    /// model, with no chase behaviour at all (§17.4 states 2/3).
    ///
    /// `AIState_Normal::update` 0x40B5A0 writes no `car+0xEAC`: the requested direction is whatever
    /// the last writer left — the placement 0x407890 (the car's own direction) after a deploy, the
    /// GotoSlice after state 9. (history: `game-history.md` §1.26)
    pub(super) fn patrol(&mut self, table: &SliceTable, i: usize, target: &ChaseTarget, others: &[LaneCar], ai_ticks: i32) {
        if self.cars[i].parked {
            // `AIState_Stop::update` 0x40CAB0, mode 1 (0x404295 → `+0x0C = 1`): `car+0xEB8 = 0`,
            // `car+0xEB4 = car+0xED0` and nothing else — no `0x40AF70`, no lane pass
            let c = &mut self.cars[i];
            c.mode = None;
            c.target_speed = 0.0;
            c.lateral_target = c.lateral;
            return;
        }
        let speed = self.base_target_speed(i, target);
        {
            let c = &mut self.cars[i];
            c.mode = None;
            c.target_speed = speed;
            c.boost_engine = 1.0;
            c.boost_speed = 1.0;
            c.aim_point = Vec3::ZERO;
        }
        // `AIState_Normal::update` 0x40B5A0 is `0x40AF70`, `0x401000`, `0x401060`, `0x4012B0` and
        // nothing else: no `0x40DA00`, so a patrol car gets no pull toward the target's lane
        self.lane_pass(table, i, target, others, false, ai_ticks);
    }

    /// One tick of `AIState_GotoSlice::update` **0x40E1D0** (state 9). `0x40E7A0(goal, car)` is
    /// `(goal − car.slice)·6` wrapped into half a lap; its sign sets `car+0xEAC` (`< 0` → −1, else
    /// +1, 0x40E1E5…0x40E207), and then the same four calls as `AIState_Normal` run — `0x40AF70`,
    /// `0x401000`, `0x401060`, `0x4012B0` — with no `0x40DA00`. The tail from 0x40E235 caps
    /// `car+0xEB8` by the gap (`< 4 → 4`, `< 20 → 20`, `< 40 → 40`, `< 80 → 80`, else 200 m/s:
    /// `[0x5B240C]`/`[0x5B2404]`, `[0x5B251C]`/`[0x5B2470]`, `[0x5B248C]`/`[0x5B2410]`,
    /// `[0x5B25C4]`/`[0x5B26D4]`, default `[0x5B2484]`) only when `state+0x0C` is set, and the one
    /// constructor call (0x40452C) passes **0**, so it never runs and is not ported.
    ///
    /// The lights stay on (only state 2's head clears them), so `0x40AF70` still hands out the
    /// pursuit base speed, at the 1.0 boost the chase's dtor left.
    pub(super) fn goto_slice(&mut self, table: &SliceTable, i: usize, target: &ChaseTarget, others: &[LaneCar], ai_ticks: i32) {
        let Some(goal) = self.cars[i].goto_slice else { return };
        let d = track_distance(table, goal, self.cars[i].slice);
        // a zero gap is +1 in the original's slice order, which a backwards race's reversed table
        // runs the other way
        let req = if d > 0.0 {
            1.0
        } else if d < 0.0 {
            -1.0
        } else if table.backwards {
            -1.0
        } else {
            1.0
        };
        // the U-turn is the throttle gates' (§27.7), as in the chase
        let speed = self.base_target_speed(i, target);
        {
            let c = &mut self.cars[i];
            c.mode = None;
            c.requested_dir = req;
            c.target_speed = speed;
        }
        self.lane_pass(table, i, target, others, false, ai_ticks);
    }

    /// §27.2's drive model, the same one traffic runs — `0x408360` for cop `i`.
    /// `dt` / `n_ticks` are `[0x5E6D7C]` / `[0x5E6D78]` from the gate ([`Police::drive`]).
    pub(super) fn drive_car(&mut self, table: &SliceTable, tick: u64, i: usize, dt: f32, n_ticks: i32, world: Option<CopWorld<'_>>) {
        // `0x408360` grants the requested direction first (0x4083B6…0x4083CF: `car+0xEB0 =
        // car+0xEAC` while `car+0xEC4 < 8.889`, `[0x5B2430]`) and only then runs the drive chain
        // (0x40A900, 0x4082E0, …) — so a U-turn asked for by this tick's state (0x406720 runs
        // before the Sc32 scheduler, `timing.md` §7) is granted in time for this tick's throttle
        // gate. (history: `game-history.md` §1.27)
        {
            let c = &mut self.cars[i];
            if c.speed_estimate() < 8.889 {
                c.dir = c.requested_dir;
            }
        }
        let sl = table.slices[self.cars[i].slice.min(table.slices.len() - 1)];
        let st_road = aidrive::lane_extent(&sl);
        // The exits of 0x4084C3…0x408646, taken before the drive chain (`traffic.md` §21.7), each
        // zeroing the AI's force / torque `car+0xD34…`, `+0xD4C…`, `+0xD70…` and damping:
        // * 0x4084C3 — knocked over, `car+0x42C == 1` (`Damage` 0x49489A on an impact past 80,
        //   [`Vehicle::knocked_over`]; only a reset clears it): `vel ×= 0.98` (0x408505) and
        //   `ω.y ×= 0.98` (0x408512). (history: `game-history.md` §1.28)
        // * 0x40854C — `car+0x418 == 0` and the up axis `car+0x374` below 0.3 (`[0x5B25F0]`), on
        //   its side or its roof, and 0x4085EC — the target speed `car+0xEB8` exactly 0: `vel ×=
        //   0.94` (`[0x5B25F4]`, 0x40863C, 0x532360) and `ω.y ×= 0.98`. The damaged-out exit
        //   (`car+0x540`, 0.99) has no writer for a cop and the finished-racer exit needs
        //   `car+0x52C & 1`. (history: `game-history.md` §1.29)
        {
            let c = &mut self.cars[i];
            let damp = if c.body.knocked_over {
                Some(0.98)
            } else if (c.body.airborne_count == 0 && c.orientation.row(1).y < 0.3) || c.target_speed == 0.0 {
                Some(0.94)
            } else {
                None
            };
            if let Some(k) = damp {
                c.accel_local = Vec3::ZERO;
                c.velocity *= k;
                c.angular_velocity.y *= 0.98;
                return;
            }
        }
        // §27.2a, exactly as for traffic: trim while reversing, then flip the gear every 32 ticks
        // for as long as the car is off the lanes and tipped (or already backing up)
        let tick = tick as i64;
        let lane_target = {
            let c = &mut self.cars[i];
            let lane = lane_of(&sl, c.lateral);
            let up_y = c.orientation.row(1).y;
            let lat_vel = c.velocity.dot(sl.lateral.normalize_or_zero());
            // `0x40A470(car, 1)` (0x40842C) copies the lane target `car+0xEB4` into the one the aim
            // point follows, `car+0x1074`, on every drive; 0x408E30 clamps `car+0xEB8` and zeroes
            // `car+0x1074` while reversing — not `car+0xEB4`, so the lane pass's target is back on
            // the next drive. (history: `game-history.md` §1.30)
            let (speed, mut target) = aidrive::reverse_trim(&mut c.gear, tick, c.lateral, c.lateral_target, lat_vel, c.target_speed);
            c.target_speed = speed;
            // 0x408665…0x40868A: `(int)car+0xEB0 · car+0xEC0 < 0` — the car moving against its own
            // direction, as in a U-turn — with the gear not reversed: `car+0x1074 = 0`, so it aims
            // at the centre line. (history: `game-history.md` §1.31)
            if c.dir * c.speed < 0.0 && c.gear.sense >= 0.0 {
                target = 0.0;
            }
            // `car+0x1080` steps by `[0x5E6D78]` (0x40A5E7)
            if aidrive::in_trouble(&mut c.gear, lane, sl.lanes_a as i32, sl.lanes_b as i32, up_y, n_ticks) {
                aidrive::toggle_gear(&mut c.gear, tick, c.speed, aidrive::GEAR_PERIOD);
            }
            // `0x408F20` → `0x4090C0` (0x4086A9, after the trim and the U-turn zero): with an
            // explicit aim point `car+0x1074 = car+0x1070` (0x40954E…0x409557). (history: `game-history.md` §1.32)
            if c.aim_point != Vec3::ZERO {
                target = c.aim_lateral;
            }
            target
        };
        // `car+0x1084 = carSpecs[0xF4] · 9.8` (0x406EF0, for every AI car; live: 15.878614 = 1.620267 · 9.8)
        let mut st = self.cars[i].as_ai_state(self.cars[i].specs.grip * 9.8, self.phys.max_yaw_acc);
        st.lateral_target = lane_target;
        let aim = aidrive::aim_direction(table, &self.cfg, &st);
        let err = aidrive::heading_error(&st, aim);
        // `0x4081B0`'s speed curve is the traffic column only: a cop's base rate is a flat 1.0,
        // scaled by the pursuit boost `car+0x1098` and then, whatever the car's class, by 0.9 under
        // `WEATHER` (0x40825C). Two further factors of that function are **not** applied here and
        // are left out deliberately rather than approximated:
        //   * the HARD_BRAKE script action (`0x40AC60(car+0xE3C, 4)` → ×1.5 at 0x40829B) — the port
        //     runs `scripts.bin` for traffic, not for cops;
        //   * the early-race boost `0x40AEF0` (×`1 + opponents·0.2` in the first 30 s, and a cop
        //     takes the *full* factor because its `car+0x10D0` ordinal is 0). It compares
        //     `human+0xAF8` with `car+0xAF8`, the **lap fraction**, and neither `ChaseTarget` nor
        //     `CopCar` carries one — only a slice index, which is not the same thing across a lap
        //     boundary. It also needs more than one opponent, so it cannot fire in a pursuit race
        //     with none.
        let accel = crate::traffic::accel_rate_for(false, st.speed, self.cars[i].boost_engine)
            * if self.weather { 0.9 } else { 1.0 };
        let bend = aidrive::road_bend(table, self.cars[i].slice, self.cars[i].dir);
        // `car+0x108C` (the lit 0x40AF70's `car+0x109C`): the brake force `car+0x1014→+0x80` is
        // multiplied by it when it exceeds 1 in both controllers (0x409B46 / 0x40A105), and the
        // in-control lateral pair too (0x409E95…0x409EB2)
        let rate_mul = self.cars[i].rate_mul;
        let brake = self.phys.brake_force * crate::lanes::PERSONALITIES[self.personality_row(i)].braking * if rate_mul > 1.0 { rate_mul } else { 1.0 };
        let mut cmd = if aidrive::out_of_control(&st, &self.cfg.out_of_control, err, st_road, bend) {
            aidrive::out_of_control_command(&st, &self.cfg.out_of_control, err, accel, brake)
        } else {
            let grip = aidrive::grip_factor(&st);
            aidrive::in_control_command(&st, &self.cfg.in_control, err, aim, grip, rate_mul, accel, brake)
        };
        // `0x40A1D0` calls the stability assist 0x49F0C0 before it turns the force into the world acceleration, for every
        // car but a traffic one (`car+0x52C & 0x10`, 0x49F0C4) — a cop included: with the brake byte `car+0xD80` (the
        // controller's, just updated) under 0x40, `−4.9 · M[2].y` goes into the forward force (0x49F0E3…0x49F0FE); with
        // `|vL.x| > 1` or `M[1].y < 0.833`, `−19.6 · M[0].y` into the lateral one (0x49F104…0x49F151). Live, alps tick
        // 986: a braking cop's world acceleration 11.102 = 11 + 4.9 · 0.0214
        {
            let c = &self.cars[i];
            let rows = c.orientation;
            // each push `M[i].y · c + force` is one register chain, one `fstp`; the gate's `vL.x` is `car+0xD58`, the dot
            // 0x408F20 stored
            let push = |f: f32, y: f32, c: f32| (f64::from(y) * f64::from(c) + f64::from(f)) as f32;
            if aidrive::brake_light(c.brake_light, cmd.braking, n_ticks as u8) < 0x40 {
                cmd.forward = push(cmd.forward, rows.row(2).y, -4.9);
            }
            if nfs_physics::x87::dot_x87(st.velocity, rows.row(0)).abs() > 1.0 || rows.row(1).y < 0.833 {
                cmd.lateral = push(cmd.lateral, rows.row(0).y, -19.6);
            }
        }
        {
            let c = &self.cars[i];
            tracing::trace!(cop = i, tick, slice = c.slice, dir = c.dir, lat = c.lateral, lat_t = st.lateral_target, speed = c.speed, tgt = c.target_speed, up_y = c.orientation.row(1).y, pos = ?c.position, err, sense = c.gear.sense, "cop drive");
        }
        // the step covers `[0x5E6D7C]` (the integrator 0x40A1D0's dt)
        aidrive::integrate(&mut st, &cmd, dt);
        let c = &mut self.cars[i];
        // `[0x5E6D78]`: the 32 Hz ticks this step covers
        c.brake_light = aidrive::brake_light(c.brake_light, cmd.braking, n_ticks as u8);
        c.velocity = st.velocity;
        c.angular_velocity = st.angular_velocity;
        // the controller's `car+0xD4C…` (lateral, 0, forward; 0x40A18F / 0x40A1B9) and 0x40A1D0's
        // `car+0xD40…` = that force in the world (0x40A236 / 0x40A27B; `car+0xD70…` is 0)
        c.accel_local = Vec3::new(cmd.lateral, 0.0, cmd.forward);
        // (0x40A20F…0x40A258: three dots 0x532910 of `car+0xD4C` with the transposed rows, one `fstp` each)
        c.accel_world = nfs_physics::x87::dot_cols_x87(c.accel_local, c.orientation);
        // 0x408750 at the end of every driving tick (0x4086E6), read to the instruction
        // (0x408750…0x408800): `car+0x344` (`vel.z`) above 115 (`[0x5B25FC]`), or `car+0x33C`
        // (`vel.x`) above 115, or the speed estimate `car+0x35C` above 115 with `car+0x7E == 0`
        // (always — `+0x7E` is only ever written 0) — **signed** compares, not magnitudes
        // (`fcomp; test ah,0x41; je`) — or the lateral offset `car+0xED0` below
        // `−[slice+0x40] − 35` or above `[slice+0x40] + 35` (`[0x5B25F8]`; the slice's own
        // half-width field, `width_a` in the track's frame) → `0x40F540(car, 1, 0)`
        // ([`Police::reset_at`]). (history: `game-history.md` §1.33)
        let w_half = if table.backwards { sl.width_b } else { sl.width_a };
        let insane = c.velocity.z > SANITY_SPEED || c.velocity.x > SANITY_SPEED || c.speed_estimate() > SANITY_SPEED;
        let off_road = c.lateral < -(w_half + SANITY_OFF_ROAD) || c.lateral > w_half + SANITY_OFF_ROAD;
        if (insane || off_road) && let Some(w) = world {
            tracing::debug!(cop = i, tick, insane, off_road, lat = c.lateral, vel = ?c.velocity, "cop sanity net 0x408750");
            self.reset_at(table, w.grid, i, w.occupied);
        }
    }
}
