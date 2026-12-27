//! The tick of the police.

use super::*;

impl App {
    /// **The AI pass for the police** (see [`Self::simulate`]): the human's perp update and the cops' decisions in index order (`traffic.md` §17.3, §25, §27). Moved out of `simulate` unchanged.
    pub(super) fn tick_ai_police(&mut self, ctx: &TickCtx) {
        let Some(v) = self.vehicle.as_mut() else { return };
        let Some(w) = self.world.as_ref() else { return };
        let reg_of = |s: usize| ctx.reg_of(s);
        // AI pass: the human's perp update (slot 0; the port runs it here, next to the cops that
        // read it — nothing an opponent does reads the violation) and the cops in index order
        // (`traffic.md` §17.3 violation, §25 spawn, §27 chase). `Police::ai` is the decision
        // half only; each cop's drive 0x408360 is a Sc32 entry and runs below, after the
        // player's step and before the traffic's (§17.5e).
        if let (Some(pol), Some(t)) = (self.road.police.as_mut(), self.slices.as_ref()) {
            let slice = self.race.as_ref().map(|r| r.slice).unwrap_or(0);
            let sl0 = &t.slices[slice];
            // `car+0xEC0` is `velocity · slice forward` (0x4178BE…0x4178E6), not the body-frame
            // speed, and `car+0x1020` is the lane `0x40EBB0` puts the car in — both are what
            // 0x403990 reads. The table is already reversed for a backwards race, so the sign
            // and the lane side flip together, as they do in the original (cb1ad65).
            let vl_live = v.velocity.dot(sl0.forward.normalize_or_zero());
            // the stored `car+0xEC0` / `car+0xED0` (see [`RacerEd`]); the live ones before the first even tick
            let (vl, lat_stored) = match self.road.human_ed.values {
                Some((lat, spd)) => (spd, Some(lat)),
                None => (vl_live, None),
            };
            let lane = lane_of(sl0, (v.position - sl0.centre).dot(sl0.lateral.normalize_or_zero()));
            // `[0x5E7544]`: slice 1's lanesA in the track's own frame (0x40E670), which the
            // reversed table of a backwards race keeps in `lanes_b`
            let one_way = nfs_game::police::one_way_road(t);
            // the racers in registration order (`0x5E8E2C`: the human, then the opponents) —
            // the perps the spawn search and `0x405220` walk, and the cars a cop may take as
            // its reference car `car+0xED4` — and `0x417710`'s two race-order sorts
            // `car+0x528` of every cop and of the cars its lane pass is handed (`others` below:
            // the human, the opponents, the traffic in the world) — the previous even tick's
            // `0x5E8B88[]` places (`nfs_game::race_order`)
            {
                let n_opp = self.road.opponents.len();
                let n_cops = pol.cars.len();
                for (i, c) in pol.cars.iter_mut().enumerate() {
                    c.place = self.race_order.place(1 + n_opp + i);
                }
                pol.other_places = (0..=n_opp)
                    .map(|k| self.race_order.place(reg_of(k)))
                    .chain(
                        self.road
                            .traffic
                            .iter()
                            .flat_map(|tr| tr.cars.iter().enumerate().filter(|(_, c)| c.active).map(move |(j, _)| 1 + n_opp + n_cops + j))
                            .map(|k| self.race_order.place(k)),
                    )
                    .collect();
            }
            pol.set_racers(
                std::iter::once(nfs_game::police::RacerRef {
                    position: v.position,
                    slice,
                    progress: self.race.as_ref().map(|r| r.progress).unwrap_or(0.0),
                    laps_timed: self.race.as_ref().map(|r| r.lap_times.len() as u32).unwrap_or(0),
                    speed: vl,
                })
                .chain(self.road.opponents.iter().map(|o| nfs_game::police::RacerRef {
                    position: o.vehicle.position,
                    slice: o.progress.slice,
                    progress: o.progress.progress,
                    laps_timed: o.progress.lap_times.len() as u32,
                    speed: o.vehicle.velocity.dot(t.slices[o.progress.slice].forward.normalize_or_zero()),
                }))
                .collect(),
            );
            // the speed limit is a flat 22 m/s; wrong way is the side of the centreline not
            // matching the direction of travel, or, on a one-way road, progress against the race
            // — and once the player has finished, 0x4059C0 clears it instead (every tick)
            let finished = self.race.as_ref().map(|r| r.finished).unwrap_or(false);
            // 0x403B49…0x403B8C: the new violation is committed only once `gGameTick >= 0x200`
            // and a cop-class car is in the world (`c+0x52C & 0x20`, `c+0x7F` — a cop out of
            // purgatory); otherwise `+0x78` keeps what it had
            let tick = self.tick;
            let cop_in_world = pol.active_count() > 0;
            // `AIHigh_Human` keeps `+0x10 = 0` (base ctor 0x406790), so the AI pass runs its
            // update — `tickHeat` 0x405D70 and the check — only when 0x414B10 says it is due:
            // slot 0, forced to lod 0 by `car+0x10B8`, i.e. every fourth 32 Hz tick (§17.5e)
            if nfs_game::traffic::ai_pass_due(0.0, true, tick, 0).is_some() {
                pol.violation = nfs_game::police::perp_update(pol.violation, finished, |cur| {
                    let v = nfs_game::police::check_violation(cur, vl, 1.0, one_way, lane, false, 0.0);
                    if v != nfs_game::police::Violation::None && tick >= nfs_game::police::PURSUIT_START_TICK && cop_in_world { v } else { cur }
                });
            }
            let clean = pol.violation.is_clean();
            // §25.5 runs for every on-duty cop whatever the perp is doing: while the perp is
            // clean the probability doubles and the cop comes out on *patrol* (§17.4 states
            // 2/3); a wanted perp gets chasers. `set_wanted` is the order that turns the patrol
            // cars into chasers when the perp offends.
            pol.set_wanted(!clean);
            // state 1 of every idle cop: `0x405440` over every racer — the human and the
            // opponents (§17.5d) — each with its own cursor, claims and 500 m clearance; the
            // 172 m veto is the human's. State 1 (0x40403F…0x40405E) has no tick gate — only
            // the duty bit and the order — and the records are live from tick 1 (§25.5).
            // *(Until 2026-09-25 the port held the search back to tick 0x200, the violation
            // commit's gate, which belongs above.)* Every cop runs in index order, the idle
            // ones' searches between the others' updates (0x406720, `Police::tick`).
            {
                let sl = &t.slices[slice];
                let lat_live = (v.position - sl.centre).dot(sl.lateral.normalize_or_zero());
                let lat = lat_stored.unwrap_or(lat_live);
                let target = nfs_game::police::ChaseTarget {
                    position: v.position,
                    slice,
                    lateral: lat,
                    lane: lane_of(sl, lat),
                    speed: vl,
                    // `car+0x3A8` / `car+0x3B0`, the windows the §27.8 sector tests use: the model's LOD-5 box
                    // (0x445090), [`Vehicle::half_extents`] — live, the 993: 0.90996 (the body's span / 2, 0.938, is not it:
                    // the lateral error −0.9203 at tick 1114 is outside −0.90996, which keeps MODE −2 off, but inside −0.938)
                    half_width: v.half_extents.x,
                    half_length: v.half_extents.z,
                    finished: self.race.as_ref().map(|r| r.finished).unwrap_or(false),
                };
                // the lane scorers read the stored `car+0xED0` / `+0xEC0` / `+0x538` / `+0x1020` / `+0xEA8` (0x417800 →
                // 0x417680 / 0x40EBB0, [`RacerEd`]); the live ones before the first even tick
                let mut others = vec![self.road.human_ed.lane_car(t, slice, v.half_extents.z, v.speed(), true).unwrap_or(LaneCar {
                    slice,
                    lane: target.lane,
                    lane_mask: lane_span(sl, lat, v.half_extents.x),
                    speed: vl,
                    speed_est: v.speed(),
                    half_len: v.half_extents.z,
                    lateral: lat,
                    half_span: v.half_extents.x,
                    is_human: true,
                    is_racer: true,
                })];
                // A cop's lane pass runs the same scorers as a traffic car's (`AIState_Normal`
                // 0x40B5A0 / `AIState_Chase`, §27), and they walk every car in the world with
                // `car+0x7F` set (0x401FD3 over `0x5E8B88[]`, 0x4026E4 over `0x5E8B34[]`) —
                // the opponents and the traffic too, not only the player. `Police::lane_pass`
                // adds the other cops itself.
                let opp_ed = &self.road.opp_ed;
                others.extend(self.road.opponents.iter().enumerate().map(|(k, o)| {
                    let s = o.progress.slice;
                    if let Some(c) = opp_ed.get(k).and_then(|e| e.lane_car(t, s, o.vehicle.half_extents.z, o.vehicle.speed(), false)) {
                        return c;
                    }
                    let osl = &t.slices[s];
                    let olat = (o.vehicle.position - osl.centre).dot(osl.lateral.normalize_or_zero());
                    LaneCar {
                        slice: s,
                        lane: lane_of(osl, olat),
                        lane_mask: lane_span(osl, olat, o.vehicle.half_extents.x),
                        speed: o.vehicle.v_long(),
                        speed_est: o.vehicle.speed(),
                        half_len: o.vehicle.half_extents.z,
                        lateral: olat,
                        half_span: o.vehicle.half_extents.x,
                        is_human: false,
                        is_racer: true,
                    }
                }));
                if let Some(tr) = &self.road.traffic {
                    others.extend(tr.cars.iter().filter(|c| c.active).map(|c| c.as_lane_car(t)));
                }
                // world positions in `others`' own order — the player, the opponents, the
                // traffic — for `Police::lane_pass`'s `0x40E860` fine step (`traffic.md` §34.6);
                // `TrafficSet::ai`'s `other_positions` is the same idea for a traffic car's pass.
                pol.other_positions = std::iter::once(v.position)
                    .chain(self.road.opponents.iter().map(|o| o.vehicle.position))
                    .chain(self.road.traffic.iter().flat_map(|tr| tr.cars.iter().filter(|c| c.active).map(|c| c.position)))
                    .collect();
                // the AI pass's gate phase: the cops' slots follow the human's and the
                // opponents' (0x4ECF00, `edi = nP + nOpp`)
                pol.slot_base = 1 + self.road.opponents.len();
                pol.ai(t, self.tick, &target, &others, &[slice], &mut nfs_game::rng::rand16, Some(&w.collision));
                // Sc32 priority 6, the trackers 0x49AF70 → 0x417190: each cop's `car+0x78`,
                // its distance to the nearest racer, which the next AI pass's gate reads
                let racers: Vec<Vec3> = std::iter::once(v.position).chain(self.road.opponents.iter().map(|o| o.vehicle.position)).collect();
                pol.track_slices(t, Some(&w.collision));
                pol.track_racers(&racers);
            }
        }
    }
}
