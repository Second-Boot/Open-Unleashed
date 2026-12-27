//! The tick's collisions: smackables, traffic, police and racers.

use super::*;

impl App {
    /// **The collision pass's switches and masses** (see [`Self::simulate`]): whether cars meet at all, and the collision mass of the player and of each opponent under `HEAVY` and `.TINYCAR`. Moved out of `simulate` unchanged.
    pub(super) fn collision_inputs(&self, ctx: &TickCtx) -> CollisionInputs {
        let (heavy_on, net_seats) = (ctx.heavy_on, &ctx.net_seats);
        // **`if ([0x657408] == 0 || [0x65740C] == 0)` (0x498FF0)** guards the pair loop and the
        // car's entry into the list `0x628CDC[]`: with `COMMSPOSITIONAL && NOCOLLISION` no car
        // meets another (each car's walls 0x495020 and props 0x498DE0 run before the gate);
        // `NFS_NO_CARCOL` is the port's own diagnostic switch for the same skip
        let no_carcol = self.net_launch.nocollision || nfs_game::config::cfg().nfs_no_carcol.is_set();
        // `car+0x354`, the collision mass: `HEAVY` `[0x6573FC]` (the fetherw8 code, cheat bit 8)
        // multiplies a human car's by 12 (0x49B5FB…0x49B613, `[0x5B240C]`)
        // …and otherwise `.TINYCAR` divides any car's by 12 (0x49B615…0x49B62F, `[0x5B49B0]`) —
        // every car but traffic carries it under the Gulliver code
        let tiny_k = if self.cheat_bits & CHEAT_TINY != 0 { 1.0 / 12.0 } else { 1.0 };
        let player_mass = self.specs.mass * if heavy_on { 12.0 } else { tiny_k };
        // every opponent's collision-mass factor (0x49B5FB…0x49B62F): a human car — a network seat —
        // takes `HEAVY`'s ×12 when the launch has it, else the car's own `.TINYCAR` /12
        // (`RaceCar::tiny`: this machine's bit for an AI opponent, the record's for a seat)
        let opp_k: Vec<f32> = self
            .road
            .opponents
            .iter()
            .enumerate()
            .map(|(oi, o)| if heavy_on && net_seats.contains(&oi) { 12.0 } else if o.tiny { 1.0 / 12.0 } else { 1.0 })
            .collect();
        CollisionInputs { no_carcol, tiny_k, player_mass, opp_k }
    }

    /// **The collision pass, the race's smackables** (see [`Self::simulate`]): the signs, hydrants, cones … after every car's own pass, each meeting the cars as B. Moved out of `simulate` unchanged; `ai_hits` and the player's body-ground event word are the pass's shared state.
    pub(super) fn tick_collide_smackables(&mut self, ctx: &TickCtx, ci: &CollisionInputs, ai_hits: &mut Vec<(AudioCar, nfs_audio::sfx::QueuedSfx)>, ground_event_out: &mut Option<(f32, usize)>) {
        let Some(v) = self.vehicle.as_mut() else { return };
        let Some(w) = self.world.as_ref() else { return };
        let exch_order = &ctx.exch_order;
        let reg_of = |s: usize| ctx.reg_of(s);
        let (tiny_k, player_mass, opp_k) = (ci.tiny_k, ci.player_mass, &ci.opp_k);
        // `Car_wallCollide` 0x495020's corner skip, as in the rest of the pass
        let patch_height = |p: Vec3| w.collision.find_patch_height(p).and_then(|(word, h)| (word & 0xF != 0).then_some(h));
        let tick = self.tick as u32;
        let mut ground_event = *ground_event_out;
        // the race's smackables — a mission's cones and the track's own signs, hydrants, pipes,
        // sawhorses … (0x4A17F0 in every race) — after every car's collision pass: each is a
        // car record of its own, and its pairs meet the cars of `0x5E8B34` as B (the human,
        // the opponents, the cops, the traffic; `nfs_game::smackables`,
        // `nfs_physics::smackable`); a car's own impact from one plays as its contact event
        // (`car+0x438 = 0x50000 | smackable+0x44C` with `+0x434` = the prop, a car record, so
        // 0x40F740 queues CarBody × the prop's material, `idB = word & 0xFF` at 0x40FA38 — a
        // cone's 0x10 is **Pylon**, group 0x56; corrected 2026-09-26 from "CarBody × CarBody",
        // `Vehicle::pair_event`). The prop's own 0x410280 event is never played: only
        // 0x4A7080 (slot cars, from `0x5E8B34`) and 0x4A7660 (the human) drain `car+0x110C`,
        // and 0x498220 zeroes every smackable's count unheard (`skill-tests.md` §5.4)
        {
            // `[0x658080]`: the cars of `0x5E8B34[]` — the player, the opponents, the cops, the
            // traffic — ahead of the props' slots
            let n_cars = 1
                + self.road.opponents.len()
                + self.road.police.as_ref().map_or(0, |p| p.cars.len())
                + self.road.traffic.as_ref().map_or(0, |tr| tr.cars.len());
            let racers = 1 + self.road.opponents.len();
            let mut keys: Vec<Option<AudioCar>> = vec![None];
            keys.extend((0..self.road.opponents.len()).map(|i| Some(AudioCar::Opponent(i))));
            let mut cars: Vec<(&mut nfs_physics::vehicle::Vehicle, f32)> = std::iter::once((&mut *v, player_mass / 128.0))
                .chain(self.road.opponents.iter_mut().enumerate().map(|(oi, o)| (&mut o.vehicle, o.specs.mass * opp_k[oi] / 128.0)))
                .collect();
            // an exchange race: the human cars in registration order, so that a prop two of them hit on
            // one tick goes to the same one on every machine (`0x5E8B34[]`, 0x4A17F0's walk)
            if !exch_order.is_empty() {
                let mut by_storage: Vec<Option<(&mut nfs_physics::vehicle::Vehicle, f32)>> = cars.drain(..).map(Some).collect();
                let old_keys = std::mem::take(&mut keys);
                let mut order: Vec<usize> = (0..by_storage.len()).collect();
                order.sort_by_key(|&s| reg_of(s));
                for s in order {
                    cars.push(by_storage[s].take().expect("each car once"));
                    keys.push(old_keys[s]);
                }
            }
            if let Some(pol) = self.road.police.as_mut() {
                for (i, c) in pol.cars.iter_mut().enumerate().filter(|(_, c)| c.active) {
                    keys.push(Some(AudioCar::Police(i)));
                    cars.push((&mut c.body, c.mass * tiny_k / 128.0));
                }
            }
            if let Some(tr) = self.road.traffic.as_mut() {
                let masses: Vec<(usize, f32)> = tr.cars.iter().enumerate().filter(|(i, c)| c.active && *i < tr.bodies.len()).map(|(i, c)| (i, c.mass)).collect();
                let mut bodies: Vec<Option<&mut nfs_physics::vehicle::Vehicle>> = tr.bodies.iter_mut().map(Some).collect();
                for (i, m) in masses {
                    if let Some(b) = bodies[i].take() {
                        keys.push(Some(AudioCar::Traffic(i)));
                        cars.push((b, m / 128.0));
                    }
                }
            }
            let mut walls = |c: &mut nfs_physics::vehicle::Vehicle| {
                c.collide_walls(&w.walls, &w.tree, &patch_height);
                c.collide_props(&w.props, &w.tree, tick);
            };
            let hits = self.smackables.step(w, self.slices.as_ref(), self.tick, nfs_game::smackables::Field { n_cars, racers }, &mut cars, &mut walls);
            let mut touched_cops = Vec::new();
            let mut touched_traffic = Vec::new();
            for (i, effect) in hits {
                let Some((car, _)) = cars.get(i) else { continue };
                let material = car.pair_event & 0xFF;
                match keys.get(i).copied().flatten() {
                    Some(key) => {
                        match key {
                            AudioCar::Police(k) => touched_cops.push(k),
                            AudioCar::Traffic(k) => touched_traffic.push(k),
                            AudioCar::Opponent(_) => {}
                        }
                        ai_hits.push((key, nfs_audio::sfx::QueuedSfx::Smackable { effect, material }));
                    }
                    None => {
                        ground_event = None;
                        tracing::debug!(effect, material, "smackable contact: the player's CarBody x smackable one-shot");
                        self.snd.player_loops.push_impact(nfs_audio::sfx::QueuedSfx::Smackable { effect, material });
                    }
                }
            }
            drop(cars);
            // the bodies the props moved hold the kinematic state the cops' and the
            // traffic's own records read back — every one in the list, touched or not: a prop's pair inside the broad
            // phase rounds the car's spin through the 2π scale and back (0x499103…0x499149) without any contact
            // (`orig_c4` cop 2 at tick 1424, next to a sign)
            for key in keys.iter().flatten() {
                match *key {
                    AudioCar::Police(k) => touched_cops.push(k),
                    AudioCar::Traffic(k) => touched_traffic.push(k),
                    AudioCar::Opponent(_) => {}
                }
            }
            touched_cops.sort_unstable();
            touched_cops.dedup();
            touched_traffic.sort_unstable();
            touched_traffic.dedup();
            if let Some(pol) = self.road.police.as_mut() {
                for k in touched_cops {
                    pol.cars[k].sync_body_out();
                }
            }
            if let Some(tr) = self.road.traffic.as_mut() {
                for k in touched_traffic {
                    tr.sync_out(k);
                }
            }
        }
        *ground_event_out = ground_event;
    }

    /// **The collision pass, the traffic** (see [`Self::simulate`]): each traffic car as its own rigid body against the walls, the props, the human cars, the cops and the traffic cars before it. Moved out of `simulate` unchanged.
    pub(super) fn tick_collide_traffic(&mut self, ctx: &TickCtx, ci: &CollisionInputs, ai_hits: &mut Vec<(AudioCar, nfs_audio::sfx::QueuedSfx)>, ground_event_out: &mut Option<(f32, usize)>) {
        let Some(v) = self.vehicle.as_mut() else { return };
        let Some(w) = self.world.as_ref() else { return };
        let exch_order = &ctx.exch_order;
        let (no_carcol, tiny_k, player_mass, opp_k) = (ci.no_carcol, ci.tiny_k, ci.player_mass, &ci.opp_k);
        // `Car_wallCollide` 0x495020's corner skip, as in the rest of the pass
        let patch_height = |p: Vec3| w.collision.find_patch_height(p).and_then(|(word, h)| (word & 0xF != 0).then_some(h));
        let tick = self.tick as u32;
        // 0x4980D0's rounds collide each car's walls again between them (0x495020)
        let mut racer_walls = |c: &mut nfs_physics::vehicle::Vehicle| {
            c.collide_walls(&w.walls, &w.tree, &patch_height);
            c.collide_props(&w.props, &w.tree, tick);
        };
        let mut ground_event = *ground_event_out;
        // traffic vs everyone (`traffic.md` §21.5): the broad phase walks every car pair, so a
        // traffic car is its own rigid body (`TrafficSet::bodies`). The impulse it takes lives
        // until the next AI tick overwrites its velocity, exactly as in the original.
        // `car+0x1100` / `car+0xDB0` go through the body: the solver's `Damage` (0x496F8E →
        // 0x4948E6 / 0x4948C1, `Vehicle::crash_response`) arms the crash countdown on the
        // traffic car's own impact past 80 and kills it past 120, and the walls' call
        // (0x495563) does the same (`TrafficSet::sync_in` / `sync_out`). *(Until 2026-09-26
        // the body was a stand-in synced with its angular velocity zeroed.)*
        if !no_carcol && let Some(tr) = self.road.traffic.as_mut() {
            for i in 0..tr.cars.len() {
                if !tr.cars[i].active || i >= tr.bodies.len() {
                    continue;
                }
                tr.sync_in(i);
                let (cars, bodies) = (&mut tr.cars, &mut tr.bodies);
                let (done_cars, rest_cars) = cars.split_at_mut(i);
                let (done_bodies, rest_bodies) = bodies.split_at_mut(i);
                let (c, b) = (&mut rest_cars[0], &mut rest_bodies[0]);
                // its own walls and props first (0x495020 / 0x498DE0 behind `car+0x7C`)
                b.impact = 0.0;
                if b.collide_walls(&w.walls, &w.tree, &patch_height) {
                    ai_hits.push((AudioCar::Traffic(i), wall_sfx(b)));
                }
                if let Some((impact, event)) = b.collide_props(&w.props, &w.tree, tick) {
                    ai_hits.push((AudioCar::Traffic(i), prop_sfx(impact, event)));
                }
                // the human cars meet it in registration order (an exchange race: by race index, the
                // same on every machine; otherwise the local car, then the opponents)
                let human_pass: Vec<HumanCar> = if exch_order.is_empty() {
                    std::iter::once(HumanCar::Local).chain((0..self.road.opponents.len()).map(HumanCar::Seat)).collect()
                } else {
                    exch_order.clone()
                };
                for who in human_pass {
                    match who {
                        HumanCar::Local => {
                            if let Some((ea, eb)) =
                                nfs_physics::vehicle::collide_pair_ordered(v, player_mass, b, c.mass, &mut racer_walls)
                            {
                                ai_hits.push((AudioCar::Traffic(i), nfs_audio::sfx::QueuedSfx::CarCar { effect: eb }));
                                ground_event = None;
                                // the collision script trigger (§12.9 trigger 0)
                                c.hit_by_human_tick = self.tick;
                                // `car+0x418`, the counter that disables the "on its roof" exit (§21.7)
                                c.collisions += 1;
                                tracing::debug!(
                                    car = i,
                                    ea,
                                    eb,
                                    mass = c.mass,
                                    speed = v.speed(),
                                    "player hit traffic"
                                );
                                if !exch_order.is_empty() {
                                    tracing::info!(target: "netplay", tick = self.tick, traffic = i, ea, eb, "an input-exchange race: the local car hit the traffic car");
                                }
                                // the player's own `car+0x430` (A)
                                self.snd.player_loops.push_impact(nfs_audio::sfx::QueuedSfx::CarCar { effect: ea });
                            }
                        }
                        HumanCar::Seat(oi) => {
                            let o = &mut self.road.opponents[oi];
                            if let Some((ea, eb)) = nfs_physics::vehicle::collide_pair_ordered(
                                &mut o.vehicle,
                                o.specs.mass * opp_k[oi],
                                b,
                                c.mass,
                                &mut racer_walls,
                            ) {
                                let effect = ea.max(eb);
                                ai_hits.push((AudioCar::Opponent(oi), nfs_audio::sfx::QueuedSfx::CarCar { effect: ea }));
                                ai_hits.push((AudioCar::Traffic(i), nfs_audio::sfx::QueuedSfx::CarCar { effect: eb }));
                                c.collisions += 1;
                                // a seat is a human in an exchange race (`car+0x52C & 4`): the script
                                // trigger 0 sees its hit as it sees the local car's
                                if !exch_order.is_empty() {
                                    c.hit_by_human_tick = self.tick;
                                }
                                tracing::debug!(
                                    car = i,
                                    opponent = o.name,
                                    effect,
                                    "opponent hit traffic"
                                );
                                if !exch_order.is_empty() {
                                    tracing::info!(target: "netplay", tick = self.tick, traffic = i, seat = oi, ea, eb, "an input-exchange race: a seat's car hit the traffic car");
                                }
                            }
                        }
                    }
                }
                // …and the cops, whose passes ran before this traffic car's (their slots
                // precede the traffic's in `0x5E8B34`)
                if let Some(pol) = self.road.police.as_mut() {
                    for (pi, p) in pol.cars.iter_mut().enumerate().filter(|(_, p)| p.active) {
                        let p_mass = p.mass * tiny_k;
                        let hit = nfs_physics::vehicle::collide_pair_ordered(&mut p.body, p_mass, b, c.mass, &mut racer_walls);
                        // the broad phase's 2π round trip of the spin (0x499103…0x499149) happens without a contact too
                        p.sync_body_out();
                        if let Some((ea, eb)) = hit {
                            c.collisions += 1;
                            ai_hits.push((AudioCar::Police(pi), nfs_audio::sfx::QueuedSfx::CarCar { effect: ea }));
                            ai_hits.push((AudioCar::Traffic(i), nfs_audio::sfx::QueuedSfx::CarCar { effect: eb }));
                        }
                    }
                }
                // …and the traffic cars before it, whose bodies hold their own pass's state
                let mut touched = Vec::new();
                for (j, (dc, db)) in done_cars.iter_mut().zip(done_bodies.iter_mut()).enumerate().filter(|(_, (dc, _))| dc.active) {
                    // every pair in the broad phase rounds both spins (0x499103…0x499149): the earlier car's record takes
                    // its body back whether or not they touch
                    touched.push(j);
                    if let Some((ea, eb)) = nfs_physics::vehicle::collide_pair_ordered(db, dc.mass, b, c.mass, &mut racer_walls) {
                        dc.collisions += 1;
                        c.collisions += 1;
                        ai_hits.push((AudioCar::Traffic(j), nfs_audio::sfx::QueuedSfx::CarCar { effect: ea }));
                        ai_hits.push((AudioCar::Traffic(i), nfs_audio::sfx::QueuedSfx::CarCar { effect: eb }));
                    }
                }
                tr.sync_out(i);
                for j in touched {
                    tr.sync_out(j);
                }
            }
        }
        *ground_event_out = ground_event;
    }

    /// **The collision pass, the cops** (see [`Self::simulate`]): each active cop against the walls, the props, the player, the opponents and the cops before it. Moved out of `simulate` unchanged.
    pub(super) fn tick_collide_police(&mut self, ctx: &TickCtx, ci: &CollisionInputs, ai_hits: &mut Vec<(AudioCar, nfs_audio::sfx::QueuedSfx)>, ground_event_out: &mut Option<(f32, usize)>) {
        let Some(v) = self.vehicle.as_mut() else { return };
        let Some(w) = self.world.as_ref() else { return };
        let (rally_on, derby_on) = (ctx.rally_on, ctx.derby_on);
        let (no_carcol, tiny_k, player_mass, opp_k) = (ci.no_carcol, ci.tiny_k, ci.player_mass, &ci.opp_k);
        // `Car_wallCollide` 0x495020's corner skip, as in the rest of the pass
        let patch_height = |p: Vec3| w.collision.find_patch_height(p).and_then(|(word, h)| (word & 0xF != 0).then_some(h));
        let tick = self.tick as u32;
        // 0x4980D0's rounds collide each car's walls again between them (0x495020)
        let mut racer_walls = |c: &mut nfs_physics::vehicle::Vehicle| {
            c.collide_walls(&w.walls, &w.tree, &patch_height);
            c.collide_props(&w.props, &w.tree, tick);
        };
        let mut ground_event = *ground_event_out;
        // The cops' passes, in `0x5E8B34` order — after the humans and the opponents, before
        // the traffic (0x4ED103 / 0x4ED1ED). 0x498FF0 heads each car's pass with its own walls
        // (0x495020) and props (0x498DE0) behind `car+0x7C`, which `RigidBody_init` sets to 1
        // for every body (0x49B525) — a cop included (`traffic.md` §22) — and then pairs it
        // with every car already processed this tick (`0x628CDC[]`): the human, the opponents
        // and the cops before it. *(Until 2026-09-25 a cop met the walls only inside a car–car
        // round, so one that ran wide drove through the edge line and off the road; until
        // 2026-09-26 the cops came after the traffic and never met each other.)* The body is the
        // cop's own car record (`CopCar::body`), so the impulse's `car+0x418` step
        // (0x496F1E / 0x496F25) and `Damage` land where the drive and the ground read them.
        if let Some(pol) = self.road.police.as_mut() {
            for i in 0..pol.cars.len() {
                if !pol.cars[i].active {
                    continue;
                }
                let (done, rest) = pol.cars.split_at_mut(i);
                let c = &mut rest[0];
                c.body.tiny = self.cheat_bits & CHEAT_TINY != 0;
                // `DERBY` `[0x657400]`, which only the Smash Up code sets (cheat bit 7): `Damage` takes ×1.5, not ×0.5 (0x49452F)
                c.body.derby = derby_on;
                c.body.rally = rally_on;
                c.sync_body_in();
                c.body.impact = 0.0;
                if c.body.collide_walls(&w.walls, &w.tree, &patch_height) {
                    ai_hits.push((AudioCar::Police(i), wall_sfx(&c.body)));
                }
                if let Some((impact, event)) = c.body.collide_props(&w.props, &w.tree, tick) {
                    ai_hits.push((AudioCar::Police(i), prop_sfx(impact, event)));
                }
                if !no_carcol {
                    let cop_mass = c.mass * tiny_k;
                    if let Some((ea, eb)) =
                        nfs_physics::vehicle::collide_pair_ordered(v, player_mass, &mut c.body, cop_mass, &mut racer_walls)
                    {
                        tracing::debug!(cop = i, ea, eb, "player hit a cop");
                        ground_event = None;
                        ai_hits.push((AudioCar::Police(i), nfs_audio::sfx::QueuedSfx::CarCar { effect: eb }));
                        // the player's own `car+0x430` (A)
                        self.snd.player_loops.push_impact(nfs_audio::sfx::QueuedSfx::CarCar { effect: ea });
                    }
                    for (oi, o) in self.road.opponents.iter_mut().enumerate() {
                        if let Some((ea, eb)) = nfs_physics::vehicle::collide_pair_ordered(&mut o.vehicle, o.specs.mass * opp_k[oi], &mut c.body, cop_mass, &mut racer_walls) {
                            ai_hits.push((AudioCar::Opponent(oi), nfs_audio::sfx::QueuedSfx::CarCar { effect: ea }));
                            ai_hits.push((AudioCar::Police(i), nfs_audio::sfx::QueuedSfx::CarCar { effect: eb }));
                        }
                    }
                    for (di, d) in done.iter_mut().enumerate().filter(|(_, d)| d.active) {
                        // the earlier cop is the listed car (B of 0x4980D0, `collide_pair_ordered`); its body holds its
                        // kinematic state from its own pass
                        let d_mass = d.mass * tiny_k;
                        let hit = nfs_physics::vehicle::collide_pair_ordered(&mut d.body, d_mass, &mut c.body, cop_mass, &mut racer_walls);
                        // a pair inside the broad phase rounds both spins through the 2π scale (0x499103…0x499149) even
                        // without a contact, so the earlier cop's record takes its body back either way
                        d.sync_body_out();
                        if let Some((ea, eb)) = hit {
                            ai_hits.push((AudioCar::Police(di), nfs_audio::sfx::QueuedSfx::CarCar { effect: ea }));
                            ai_hits.push((AudioCar::Police(i), nfs_audio::sfx::QueuedSfx::CarCar { effect: eb }));
                        }
                    }
                }
                c.sync_body_out();
            }
        }
        *ground_event_out = ground_event;
    }

    /// **The collision pass, the human cars and the opponents** (see [`Self::simulate`]): the player's and the opponents' own walls and props, then their pairs, car by car (in race-index order in an exchange race). Moved out of `simulate` unchanged.
    pub(super) fn tick_collide_racers(&mut self, ctx: &TickCtx, ci: &CollisionInputs, ai_hits: &mut Vec<(AudioCar, nfs_audio::sfx::QueuedSfx)>, ground_event_out: &mut Option<(f32, usize)>) {
        let Some(v) = self.vehicle.as_mut() else { return };
        let Some(w) = self.world.as_ref() else { return };
        let exchange_in = &ctx.exchange_in;
        let (no_carcol, player_mass, opp_k) = (ci.no_carcol, ci.player_mass, &ci.opp_k);
        // `Car_wallCollide` 0x495020's corner skip: the drivable patch that contains the
        // corner in plan and its height, which the collider compares with the car's own y
        // (§6.1). It used to be a downward ray with a 6 m window, which is not the rule.
        let patch_height = |p: Vec3| w.collision.find_patch_height(p).and_then(|(word, h)| (word & 0xF != 0).then_some(h));
        let mut ground_event = *ground_event_out;
        // 0x4980D0's rounds collide each car's walls again between them (0x495020)
        let tick = self.tick as u32;
        let mut racer_walls = |c: &mut nfs_physics::vehicle::Vehicle| {
            c.collide_walls(&w.walls, &w.tree, &patch_height);
            c.collide_props(&w.props, &w.tree, tick);
        };
        // **Input exchange: the cars in race-index order.** Every machine runs the same pass over the
        // same cars — each car's walls and props, then its pairs with the cars already done, the
        // earlier of a pair being A — whichever of them is this machine's own (`v`), so the two
        // sides of a contact are the same numbers everywhere (`network.md` §11.17). The seats a
        // player's launch left without a race index (parked) follow the humans.
        if let Some(x) = exchange_in.as_ref() {
            #[derive(Clone, Copy, PartialEq)]
            enum H {
                Local,
                Seat(usize),
            }
            let mut order: Vec<(u32, H)> = vec![(x.local_index, H::Local)];
            order.extend(x.seats.iter().map(|e| (e.1, H::Seat(e.0))));
            order.sort_by_key(|e| e.0);
            let mut order: Vec<H> = order.into_iter().map(|e| e.1).collect();
            for oi in 0..self.road.opponents.len() {
                if !order.contains(&H::Seat(oi)) {
                    order.push(H::Seat(oi));
                }
            }
            let mut done: Vec<H> = Vec::new();
            for who in order.iter().copied() {
                // this car's own walls and props (0x495020 / 0x498DE0)
                match who {
                    H::Local => {
                        v.impact = 0.0;
                        if v.collide_walls(&w.walls, &w.tree, &patch_height) {
                            ground_event = None;
                            self.wall_hits += 1;
                            self.snd.player_loops.push_impact(wall_sfx(v));
                            v.impact = 0.0;
                        }
                        let prop_hit = v.collide_props(&w.props, &w.tree, self.tick as u32);
                        if prop_hit.is_some() {
                            ground_event = None;
                        }
                        if let Some((impact, event)) = prop_hit {
                            self.snd.player_loops.push_impact(prop_sfx(impact, event));
                        }
                    }
                    H::Seat(oi) => {
                        let o = &mut self.road.opponents[oi];
                        o.vehicle.impact = 0.0;
                        if o.vehicle.collide_walls(&w.walls, &w.tree, &patch_height) {
                            o.wall_hits += 1;
                            ai_hits.push((AudioCar::Opponent(oi), wall_sfx(&o.vehicle)));
                        }
                        if let Some((impact, event)) = o.vehicle.collide_props(&w.props, &w.tree, tick) {
                            ai_hits.push((AudioCar::Opponent(oi), prop_sfx(impact, event)));
                        }
                    }
                }
                if !no_carcol {
                    for d in done.iter().copied() {
                        // the listed car is `d` (B of 0x4980D0), this one (`who`) is A: `collide_pair_ordered`
                        let mass_of = |h: H, opp: &[RaceCar]| match h {
                            H::Local => player_mass,
                            H::Seat(k) => opp[k].specs.mass * opp_k[k],
                        };
                        let (ma, mb) = (mass_of(d, &self.road.opponents), mass_of(who, &self.road.opponents));
                        let hit = match (d, who) {
                            (H::Local, H::Seat(b)) => nfs_physics::vehicle::collide_pair_ordered(v, ma, &mut self.road.opponents[b].vehicle, mb, &mut racer_walls),
                            (H::Seat(a), H::Local) => nfs_physics::vehicle::collide_pair_ordered(&mut self.road.opponents[a].vehicle, ma, v, mb, &mut racer_walls),
                            (H::Seat(a), H::Seat(b)) => {
                                let (lo, hi) = (a.min(b), a.max(b));
                                let (head, tail) = self.road.opponents.split_at_mut(hi);
                                let (ca, cb) = if a < b { (&mut head[lo].vehicle, &mut tail[0].vehicle) } else { (&mut tail[0].vehicle, &mut head[lo].vehicle) };
                                nfs_physics::vehicle::collide_pair_ordered(ca, ma, cb, mb, &mut racer_walls)
                            }
                            (H::Local, H::Local) => None,
                        };
                        if let Some((ea, eb)) = hit {
                            for (h, effect) in [(d, ea), (who, eb)] {
                                match h {
                                    H::Local => {
                                        ground_event = None;
                                        self.snd.player_loops.push_impact(nfs_audio::sfx::QueuedSfx::CarCar { effect });
                                    }
                                    H::Seat(k) => ai_hits.push((AudioCar::Opponent(k), nfs_audio::sfx::QueuedSfx::CarCar { effect })),
                                }
                            }
                        }
                    }
                }
                done.push(who);
            }
        } else {
            // the human's pass: its walls and props (no earlier car to pair with)
            v.impact = 0.0;
            if v.collide_walls(&w.walls, &w.tree, &patch_height) {
                ground_event = None;
                self.wall_hits += 1;
                self.snd.player_loops.push_impact(wall_sfx(v));
                v.impact = 0.0;
            }
            let prop_hit = v.collide_props(&w.props, &w.tree, self.tick as u32);
            if prop_hit.is_some() {
                ground_event = None;
            }
            if let Some((impact, event)) = prop_hit {
                self.snd.player_loops.push_impact(prop_sfx(impact, event));
            }
            // each opponent's pass: its walls and props, then the human and the opponents before it.
            // Each body's own impact (`collide_pair`, the one `collide_cars_with` takes the larger
            // of) goes to its own queue: the player's plays, the other car's is queued. 0x40F740
            // reads each car's own `car+0x430`, which 0x496860 stores per body (A 0x496B42…0x496B91,
            // B 0x496BEF…0x496C3E) — the player is always A here, so its one-shot takes `ea`
            // (until 2026-09-26 it took the larger of the two)
            for oi in 0..self.road.opponents.len() {
                let (done, rest) = self.road.opponents.split_at_mut(oi);
                let o = &mut rest[0];
                // the impact `car+0x430` 0x40F740 turns into the opponent's queued one-shot
                o.vehicle.impact = 0.0;
                if o.vehicle.collide_walls(&w.walls, &w.tree, &patch_height) {
                    o.wall_hits += 1;
                    ai_hits.push((AudioCar::Opponent(oi), wall_sfx(&o.vehicle)));
                }
                if let Some((impact, event)) = o.vehicle.collide_props(&w.props, &w.tree, tick) {
                    ai_hits.push((AudioCar::Opponent(oi), prop_sfx(impact, event)));
                }
                if no_carcol {
                    continue;
                }
                let o_mass = o.specs.mass * opp_k[oi];
                if let Some((ea, eb)) = nfs_physics::vehicle::collide_pair_ordered(v, player_mass, &mut o.vehicle, o_mass, &mut racer_walls) {
                    ai_hits.push((AudioCar::Opponent(oi), nfs_audio::sfx::QueuedSfx::CarCar { effect: eb }));
                    ground_event = None;
                    // the player's own `car+0x430` (A)
                    self.snd.player_loops.push_impact(nfs_audio::sfx::QueuedSfx::CarCar { effect: ea });
                }
                for (di, d) in done.iter_mut().enumerate() {
                    if let Some((ea, eb)) = nfs_physics::vehicle::collide_pair_ordered(&mut d.vehicle, d.specs.mass * opp_k[di], &mut o.vehicle, o_mass, &mut racer_walls) {
                        ai_hits.push((AudioCar::Opponent(di), nfs_audio::sfx::QueuedSfx::CarCar { effect: ea }));
                        ai_hits.push((AudioCar::Opponent(oi), nfs_audio::sfx::QueuedSfx::CarCar { effect: eb }));
                    }
                }
            }
        }
        *ground_event_out = ground_event;
    }
}
