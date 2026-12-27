//! The tick of the traffic and what the cops and the traffic drive.

use super::*;

impl App {
    /// **The AI pass for the traffic** (see [`Self::simulate`]): `AIHigh_Traffic::update` over the lists built from the human cars, the opponents and the cops. Moved out of `simulate` unchanged; the player's pose it took goes to `st.traffic_reference`.
    pub(super) fn tick_ai_traffic(&mut self, ctx: &TickCtx, st: &mut TickState) {
        let horn_now = self.live_horn();
        let Some(v) = self.vehicle.as_mut() else { return };
        let (exchange_in, exch_order, pos_order, pos_seat_horns) = (&ctx.exchange_in, &ctx.exch_order, &ctx.pos_order, &ctx.pos_seat_horns);
        let reg_of = |s: usize| ctx.reg_of(s);
        // traffic: `AIHigh_Traffic::update` 0x406020, last in 0x406720's index order. Its drive
        // 0x408360 is a Sc32 entry and runs below, after the player's step.
        let mut traffic_reference = None;
        if let (Some(tr), Some(t)) = (self.road.traffic.as_mut(), self.slices.as_ref()) {
            let slice = self.race.as_ref().map(|r| r.slice).unwrap_or(0);
            // the player's own `car+0xEC0` / `car+0xEB0` as 0x417800 stored them on the last even tick ([`RacerEd`]: the
            // velocity along the frame block's forward, 0x4178BE…0x4178E6, and the direction from it) — what the traffic's
            // `[car+0xED4]+0xEC0` / `+0xEB0` read (0x40B1D0's target-speed ladder, the spawn). Live, PHYS-SCEN3 night: after
            // the human's wall hit at 1092 its heading speed was 8.99 against the stored 14.99, and traffic EAS3's target
            // came out 16.5 for the original's 13.333333 at 1100. Before the first measurement: the live values, as before
            // (−1 below −3 m/s, +1 from 0 up, otherwise the sign of the heading against the slice)
            let (vl, dir) = match (self.road.human_ed.values, v.v_long()) {
                (Some((_, spd)), _) => (spd, self.road.human_ed.dir),
                (None, vl) if vl <= -3.0 => (vl, -1.0),
                (None, vl) if vl >= 0.0 => (vl, 1.0),
                (None, vl) => (vl, v.forward().dot(t.slices[slice].forward).signum()),
            };
            let laps = self.race.as_ref().map(|r| r.laps).unwrap_or(0);
            let mut reference = Reference {
                position: v.position,
                slice,
                laps,
                speed: vl,
                dir,
                // `human+0xD86`: bit 1 of the buttons byte `[0x5E9664]`, copied by 0x4991E0
                // (`physics.md` §8) — the same button the horn sound reads
                honking: horn_now,
            };
            // **Input exchange** (`network.md` §11.18): every list the traffic reads is built from
            // the human cars in registration order (race index — the same on every machine), each
            // human's numbers taken the same way whichever machine's car it is; the local car first
            // and the seats after it is a per-machine order. Empty outside an exchange race, where
            // the single-player lists below stand unchanged.
            // **A positional network race** builds the same lists: `0x5E8B34[]` holds every player's car,
            // in race-index order (0x40F189, `Car_register`), so the reference `car+0xED4`, the lane
            // scorers, `HumanView` and 0x4013D0's `Honk` see the remote humans too.
            let hum_order: &[HumanCar] = if exchange_in.is_some() { exch_order } else { pos_order };
            let horn_of = |h: HumanCar| match (exchange_in.as_ref(), h) {
                (Some(x), _) => x.horn(h),
                (None, HumanCar::Local) => reference.honking,
                (None, HumanCar::Seat(k)) => pos_seat_horns.get(k).copied().unwrap_or(false),
            };
            let hum: Vec<ExchHuman> = match !hum_order.is_empty() {
                true => hum_order
                    .iter()
                    .copied()
                    .map(|h| match h {
                        HumanCar::Local => {
                            let r = self.race.as_ref();
                            let s = r.map_or(slice, |r| r.slice);
                            let vl = v.v_long();
                            ExchHuman {
                                position: v.position,
                                slice: s,
                                laps: r.map_or(0, |r| r.laps),
                                vl,
                                dir: exch_dir(t, vl, v.forward(), s),
                                speed: v.speed(),
                                hw: v.half_extents.x,
                                hl: v.half_extents.z,
                                horn: horn_of(h),
                            }
                        }
                        HumanCar::Seat(k) => {
                            let o = &self.road.opponents[k];
                            let s = o.progress.slice;
                            let vl = o.vehicle.v_long();
                            ExchHuman {
                                position: o.vehicle.position,
                                slice: s,
                                laps: o.progress.laps,
                                vl,
                                dir: exch_dir(t, vl, o.vehicle.forward(), s),
                                speed: o.vehicle.speed(),
                                hw: o.vehicle.half_extents.x,
                                hl: o.vehicle.half_extents.z,
                                horn: horn_of(h),
                            }
                        }
                    })
                    .collect(),
                false => Vec::new(),
            };
            // the storage index of each human (`race_order`'s place table is indexed by registration
            // in an exchange race, by the port's storage index — 0 local, `1 + k` seat — otherwise)
            let hum_place = |r: usize| match (exchange_in.is_some(), hum_order.get(r)) {
                (false, Some(HumanCar::Seat(k))) => self.race_order.place(1 + k),
                (false, Some(HumanCar::Local)) => self.race_order.place(0),
                _ => self.race_order.place(r),
            };
            if let Some(h0) = hum.first() {
                // `0x5E8B34[0]`, the first human registered: what the spawn gate's tunnel window,
                // the early-race boost and the purgatory constructor read (`traffic.md` §34.5)
                reference = Reference { position: h0.position, slice: h0.slice, laps: h0.laps, speed: h0.vl, dir: h0.dir, honking: h0.horn };
            }
            // the cars the lane scorers must see besides the traffic set itself
            let lane_car = |pos_slice: usize,
                            lateral_of: f32,
                            hw: f32,
                            hl: f32,
                            speed: f32,
                            est: f32,
                            human: bool| {
                let sl = &t.slices[pos_slice];
                LaneCar {
                    slice: pos_slice,
                    lane: lane_of(sl, lateral_of),
                    lane_mask: lane_span(sl, lateral_of, hw),
                    speed,
                    speed_est: est,
                    half_len: hl,
                    lateral: lateral_of,
                    half_span: hw,
                    is_human: human,
                    // every car this closure builds is in the race — the player or an
                    // opponent — and 0x401C8D's shoulder bonus asks for `52C & 1`, which is
                    // exactly that (`traffic.md`)
                    is_racer: true,
                }
            };
            let lateral_on = |pos: Vec3, s: usize| {
                (pos - t.slices[s].centre).dot(t.slices[s].lateral.normalize_or_zero())
            };
            // the stored words of 0x417800 where they exist ([`RacerEd`]), the live ones before the first even tick
            let mut others = vec![self.road.human_ed.lane_car(t, slice, v.half_extents.z, v.speed(), true).unwrap_or_else(|| {
                lane_car(slice, lateral_on(v.position, slice), self.car_half_width, v.half_extents.z, vl, v.speed(), true)
            })];
            let opp_ed = &self.road.opp_ed;
            others.extend(self.road.opponents.iter().enumerate().map(|(k, o)| {
                let s = o.progress.slice;
                if let Some(c) = opp_ed.get(k).and_then(|e| e.lane_car(t, s, o.vehicle.half_extents.z, o.vehicle.speed(), false)) {
                    return c;
                }
                lane_car(
                    s,
                    lateral_on(o.vehicle.position, s),
                    o.vehicle.half_extents.x,
                    o.vehicle.half_extents.z,
                    o.vehicle.v_long(),
                    o.vehicle.speed(),
                    false,
                )
            }));
            if !hum.is_empty() {
                // every human in registration order, each a human (`car+0x52C & 4`) of the lane pass
                others = hum.iter().map(|h| lane_car(h.slice, lateral_on(h.position, h.slice), h.hw, h.hl, h.vl, h.speed, true)).collect();
            }
            // …and the cops. The lane scorers walk every car in the world: `0x401F20` (the
            // blockers) `0x5E8B88[0 … [0x5E8B58])` from 0x401FD3, `0x4026B0` `0x5E8B34[]` from
            // 0x4026E4 — the lists `Car_register` 0x40F189 fills with every car that is not a
            // smackable, cops included — skipping only itself and a car with `car+0x7F == 0`
            // (0x401FE2), which a cop in purgatory is (0x40DE60). The port left the cops out.
            if let Some(pol) = &self.road.police {
                others.extend(pol.cars.iter().filter(|c| c.active).map(|c| c.as_lane_car(t)));
            }
            // **Once**, not twice. `traffic.md` §21.5 used to say 0x408360 was inserted into
            // two scheduler slots for a traffic car and therefore ran twice per due tick; it
            // is not. `Car_installHandlers` seeds `car+0xE0C = 0x49AF70` at 0x410DDD and only
            // overwrites it with 0x408360 at 0x410E6D **when `car+0x52C & 1`** — the racer
            // bit, which traffic does not have (`test bl, al; je` at 0x410E64/0x410E6B skips
            // the store). `+0xE1C` gets 0x408360 unconditionally at 0x410E83, so traffic has
            // it in one slot. A racer has it in both and 0x408366 makes it return at once for
            // exactly that case, so it never does work twice for anybody.
            // the gate's phase is the slot, and the traffic's slots follow the cops' (0x4ECF00)
            tr.slot_base = 1 + self.road.opponents.len() + self.road.police.as_ref().map_or(0, |p| p.cars.len());
            // `0x405ED0`'s view of the cops (`0x5E8AC4[]`, registration order), after their own
            // AI this tick: the traffic's reaction to a cop within 75 m (`traffic.md` §11, §34.4)
            // `car+0x330` of each of `others`, in its order, for 0x40E860's fine step
            tr.other_positions = std::iter::once(v.position)
                .chain(self.road.opponents.iter().map(|o| o.vehicle.position))
                .chain(self.road.police.iter().flat_map(|p| p.cars.iter().filter(|c| c.active).map(|c| c.position)))
                .collect();
            tr.human_views = hum.iter().map(|h| nfs_game::traffic::HumanView { laps: h.laps, honking: h.horn, position: h.position }).collect();
            if !hum.is_empty() {
                tr.other_positions = hum.iter().map(|h| h.position).collect();
            }
            debug_assert_eq!(tr.other_positions.len(), others.len());
            // `car+0x528` of each of `others` and of every traffic car — the previous even tick's
            // `0x5E8B88[]` places, which 0x401FA2's walk starts from (`nfs_game::race_order`)
            {
                let n_opp = self.road.opponents.len();
                let n_cops = self.road.police.as_ref().map_or(0, |p| p.cars.len());
                // (in an exchange race `race_order` is indexed by registration index, `reg_of`,
                // and `others` is the humans in that order: place `r` is the `r`-th human's)
                tr.other_places = (0..=n_opp)
                    .map(|k| self.race_order.place(reg_of(k)))
                    .chain(
                        self.road
                            .police
                            .iter()
                            .flat_map(|p| p.cars.iter().enumerate().filter(|(_, c)| c.active).map(move |(i, _)| 1 + n_opp + i))
                            .map(|k| self.race_order.place(k)),
                    )
                    .collect();
                if !hum.is_empty() {
                    tr.other_places = (0..hum.len()).map(&hum_place).collect();
                }
                debug_assert_eq!(tr.other_places.len(), others.len());
                for (j, c) in tr.cars.iter_mut().enumerate() {
                    c.place = self.race_order.place(1 + n_opp + n_cops + j);
                }
            }
            tr.cops = self
                .road
                .police
                .as_ref()
                .map(|p| p.cars.iter().map(|c| nfs_game::traffic::CopView { slice: c.slice, speed: c.speed, in_world: c.active, has_target: c.target.is_some() }).collect())
                .unwrap_or_default();
            // `0x5E8B10[]`, the chase targets a traffic car takes its reference `car+0xED4` from:
            // the human, and the opponents only under `COPS [0x657414]` (`Car_register`
            // 0x40F336) — the port's `COPS` is a race with police (`traffic.md` §34.5)
            let dir_of = |vl: f32, fwd: Vec3, s: usize| {
                // 0x417800's `car+0xEB0`: −1 below −3 m/s, +1 from 0 up, else the heading's sign
                if vl <= -3.0 {
                    -1.0
                } else if vl >= 0.0 {
                    1.0
                } else {
                    fwd.dot(t.slices[s].forward).signum()
                }
            };
            tr.chase_targets = std::iter::once(nfs_game::traffic::ChaseTarget {
                position: v.position,
                slice,
                speed: vl,
                dir,
                place: self.race_order.place(reg_of(0)),
            })
            .chain(self.road.opponents.iter().enumerate().filter(|_| self.road.police.is_some() && hum.is_empty()).map(|(k, o)| {
                let s = o.progress.slice;
                let ovl = o.vehicle.velocity.dot(t.slices[s].forward.normalize_or_zero());
                nfs_game::traffic::ChaseTarget {
                    position: o.vehicle.position,
                    slice: s,
                    speed: ovl,
                    dir: dir_of(ovl, o.vehicle.forward(), s),
                    place: self.race_order.place(1 + k),
                }
            }))
            .collect();
            if !hum.is_empty() {
                // every human is appended to `0x5E8B10[]` unconditionally (0x40F299), in
                // registration order
                tr.chase_targets = hum
                    .iter()
                    .enumerate()
                    .map(|(r, h)| nfs_game::traffic::ChaseTarget { position: h.position, slice: h.slice, speed: h.vl, dir: h.dir, place: hum_place(r) })
                    .collect();
            }
            // the racers `0x5E8E2C[]` for a retiring car's parking placement (its tracker's `car+0x78`, `TrafficSet::park_at`)
            tr.racer_positions = if hum.is_empty() {
                std::iter::once(v.position).chain(self.road.opponents.iter().map(|o| o.vehicle.position)).collect()
            } else {
                hum.iter().map(|h| h.position).collect()
            };
            // `[0x5E6674]` is one global: the cops' passes (earlier in the registration order) leave
            // their cap for the traffic's honk gate (0x4011A7), and the traffic's for the next tick's cops
            if let Some(p) = self.road.police.as_ref() {
                tr.lane_cap = p.lane_cap;
            }
            tr.ai_on(t, self.tick, reference, &others, self.world.as_ref().map(|w| &w.collision));
            if let Some(p) = self.road.police.as_mut() {
                p.lane_cap = tr.lane_cap;
            }
            traffic_reference = Some(reference);
            // Sc32 priority 6, the trackers 0x49AF70 → 0x417190: each traffic car's `car+0x78`,
            // its distance to the nearest racer (the human, then the opponents, `0x5E8E2C[]`),
            // which the next AI pass's gate reads
            let racers: Vec<Vec3> = if hum.is_empty() {
                std::iter::once(v.position).chain(self.road.opponents.iter().map(|o| o.vehicle.position)).collect()
            } else {
                hum.iter().map(|h| h.position).collect()
            };
            tr.track_slices(t, self.world.as_ref().map(|w| &w.collision));
            tr.track_racers(&racers);
        }
        st.traffic_reference = traffic_reference;
    }

    /// **The cops' and the traffic's drive** (see [`Self::simulate`]): `0x408360` for each, then its `Car_ground`, after the player's step and before the collision pass. Moved out of `simulate` unchanged; the traffic reads the reference its AI pass took (`st.traffic_reference`).
    pub(super) fn tick_cop_and_traffic_drive(&mut self, st: &TickState) {
        let Some(w) = self.world.as_ref() else { return };
        // the traffic's drive `0x408360` (`car+0xE1C`, Sc32 priority 0x1E): after the player's
        // step (slot 0, the same priority, inserted first) and before the collision pass at
        // 0x28, from the targets this tick's AI pass wrote. Its reference is the one the AI
        // pass took, the player's pose as the tick began: positions move only on the Sc64 list.
        // The cops' drives come first: `Cars_create` inserts the Sc32 entries car by car in
        // `0x5E8B34` order (0x411277…0x411349) and the cops' slots precede the traffic's.
        if let (Some(pol), Some(t)) = (self.road.police.as_mut(), self.slices.as_ref()) {
            // 0x408750's net → `0x40F540(car, 1, 0)` → 0x40F480 walks every live car of
            // `0x5E8B34[]` for a taken slice: the human, the opponents and the traffic (the
            // other cops `Police` adds itself), then the smackables
            let occupied: Vec<usize> = self
                .race
                .as_ref()
                .map(|r| r.slice)
                .into_iter()
                .chain(self.road.opponents.iter().filter(|o| !o.eliminated).map(|o| o.progress.slice))
                .chain(reset_blockers(None, self.road.traffic.as_ref(), &self.smackables))
                .collect();
            pol.drive(t, self.tick, Some(nfs_game::police::CopWorld { grid: &w.collision, occupied: &occupied }));
            // …and each cop's `Car_ground` 0x49BD40 (`car+0xE20`, the entry after its drive)
            pol.ground(t, &w.collision, self.tick);
        }
        // the slices 0x408750's reset skips (0x40F480 walks every live car of `0x5E8B34` — the
        // racers and the cops; the traffic adds its own — and every smackable of `0x5E8C24`)
        let racer_slices_now: Vec<usize> = self
            .race
            .as_ref()
            .map(|r| r.slice)
            .into_iter()
            .chain(self.road.opponents.iter().filter(|o| !o.eliminated).map(|o| o.progress.slice))
            .chain(reset_blockers(self.road.police.as_ref(), None, &self.smackables))
            .collect();
        if let (Some(tr), Some(t), Some(reference)) = (self.road.traffic.as_mut(), self.slices.as_ref(), st.traffic_reference) {
            let grid = self.world.as_ref().map(|w| &w.collision);
            tr.drive(t, self.tick, reference, grid, &racer_slices_now);
            // …and each car's `Car_ground` 0x49BD40 (`car+0xE20`, the entry after its drive)
            if let Some(g) = grid {
                tr.ground(g, self.tick);
            }
        }
    }

    /// **The traffic's post-impact pass** (see [`Self::simulate`]): the crash countdown and the in-place reset of each traffic car, then the second race-order sort whose swaps are the overtake triggers (`0x417800`'s end). Moved out of `simulate` unchanged.
    pub(super) fn tick_traffic_post_impact(&mut self, ctx: &TickCtx) {
        let Some(w) = self.world.as_ref() else { return };
        let exch_order = &ctx.exch_order;
        let n_seat_cars = ctx.n_seat_cars;
        let reg_of = |s: usize| ctx.reg_of(s);
        // the traffic's post-impact pass (each car's own 0x410280 slot, after the racers' in
        // `0x5E8B34` order): 0x40F740's crash countdown and the in-place reset 0x40F540
        // (`nfs_game::traffic` module docs); the racers', the cops' and the smackables' slices are
        // what 0x40F480 skips
        if let (Some(tr), Some(t)) = (self.road.traffic.as_mut(), self.slices.as_ref()) {
            let occupied: Vec<usize> = self
                .race
                .as_ref()
                .map(|r| r.slice)
                .into_iter()
                .chain(self.road.opponents.iter().filter(|o| !o.eliminated).map(|o| o.progress.slice))
                .chain(reset_blockers(self.road.police.as_ref(), None, &self.smackables))
                .collect();
            tr.post_impact(t, Some(&w.collision), &occupied);
            // `0x417800`'s end (0x4179BF → 0x417710): the second race-order sort on `car+0xAF8`,
            // whose swaps are 0x401580's triggers 4 / 5 (`traffic.md` §34.8). The keys as they
            // stand before this tick's Sc64: the human's and the opponents' `lap + frac −
            // unlaps`, a cop's and a traffic car's bare lap fraction (0 out of the world), as
            // 0x4169B0 wrote it on the even tick before the move (`CopCar::progress`,
            // `TrafficCar::progress`).
            let cops: Vec<f32> = self
                .road
                .police
                .as_ref()
                .map(|p| p.cars.iter().map(|c| if c.active { c.progress } else { 0.0 }).collect())
                .unwrap_or_default();
            let keys: Vec<f32> = std::iter::once(self.race.as_ref().map_or(0.0, |r| r.progress))
                .chain(self.road.opponents.iter().map(|o| o.progress.progress))
                .chain(cops.iter().copied())
                .chain(tr.cars.iter().map(|c| c.progress))
                .collect();
            let keys = if exch_order.is_empty() {
                keys
            } else {
                let mut k2 = keys.clone();
                for s in 0..=n_seat_cars {
                    k2[reg_of(s)] = keys[s];
                }
                k2
            };
            tr.overtakes(&keys, self.tick, 1 + self.road.opponents.len() + cops.len());
        }
    }
}
