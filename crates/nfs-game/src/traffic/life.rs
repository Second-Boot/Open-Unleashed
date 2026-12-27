//! A traffic car's life: the slice it is on, resets, retirement, the park and the spawn (`TrafficSet`).

use super::*;

impl TrafficSet {
    /// `AIState_Purgatory::update` 0x40E140: for a car without the cop bit, once `gGameTick ≥
    /// 0x3C0` (0x40E160 `cmp`, `jl` skips), `car+0xEE8 −= [0x5E6654]` — the AI pass's step. There is
    /// no floor: the spawn gate 0x40E060 only asks `car+0xEE8 > 0`.
    ///
    /// It first stores `car+0x1100 = car+0x43C = 0` (0x40E145 / 0x40E14E), as the purgatory's exit
    /// 0x40DFB0 does (0x40DFBA / 0x40DFC7). `car+0x43C` has no effect: it is only
    /// ever stored 0 (0x40DFC7, 0x40E14E, 0x40F45B, 0x410D0A, 0x49B6F2) and 0x49900E only decrements
    /// it while positive, so 0x498DE0's bail on it (0x498DE9) never fires — dead. `car+0x1100` is the
    /// crash countdown (module docs), which 0x40FBA2 would keep re-arming on a parked car left off
    /// the surface; this clear is what keeps it from running out there.
    pub(super) fn purgatory_countdown(&mut self, i: usize, tick: u64, ai_ticks: i32) {
        self.cars[i].reset_countdown = 0;
        if tick >= SPAWN_GATE_TICK {
            self.cars[i].respawn_ticks -= ai_ticks;
        }
    }

    /// `0x417190` from each car's tracker 0x49AF70 (Sc32 priority 6, after the AI pass): `car+0x78`,
    /// the octagonal x–z distance to the nearest racer (`0x5E8E2C[0 … [0x5E8AE8])`, from 1000 —
    /// `[0x5B2468]` = 0.25), for the cars in the world only.
    /// The slice half of each traffic car's tracker 0x49AF70 (`car+0xE0C`, Sc32 priority 6, after
    /// the AI pass and before the drives): `Tracker::update` 0x474440 re-finds `car+8` at the
    /// position the odd tick left, for a car in the world only (0x49AF75 bails on `car+0x7F == 0`).
    /// The AI pass of the next even tick reads that slice — e.g. the lane re-roll's parity test
    /// 0x401074…0x4010AA. *(The port re-found it at every 64 Hz step: the s4-traffic trace's car
    /// crossed into an even slice one even tick early and missed the re-roll draw at 1034,
    /// `REFERENCE-2026-10-22-PA-TRAFFIC.md`.)*
    ///
    /// `0x474060` then updates the patch zone and, when it changed (`tracker+0x11`), 0x499520 copies
    /// the slice's vectors into the frame block [`TrafficCar::frame`] — which is what `0x417800`
    /// measures `car+0xED0` / `car+0xEC0` against. Without a grid (the unit tests) the frame follows
    /// the slice.
    pub fn track_slices(&mut self, table: &SliceTable, grid: Option<&nfs_physics::collision::TriangleGrid>) {
        for (i, c) in self.cars.iter_mut().enumerate().filter(|(_, c)| c.active) {
            c.slice = table.find_slice(c.position, c.slice);
            let sl = &table.slices[c.slice];
            let changed = match (grid, self.bodies.get_mut(i)) {
                (Some(g), Some(b)) => b.tracker.track(g, c.position),
                _ => true,
            };
            if changed || c.frame == [Vec3::ZERO; 3] {
                c.frame = [sl.lateral, sl.up, sl.forward];
            }
        }
    }

    /// `Car_resetToSlice` 0x40F540 for a traffic car (`race-logic.md` §7): `car+0x1104 = car+0x1100
    /// = 0` (0x40F597); `car+0x540` is 0 for a traffic car, so the early return after it never
    /// fires; mode 0's "the car is fine" exit (0x40F5BF…0x40F632) is dead code for every car —
    /// it needs both `car+0x464 != 0` and `car+0x12 != 0`, and `car+0x12` is the body tracker's
    /// "no patch" byte (tracker `+0xA`, 1 only when `findPatch` failed, 0x4740B1, when the patch
    /// word `+0x24` — `car+0x2C`, whose low nibble is `car+0x464` — is 0). Then the free-slice
    /// search from the car's slice (0x40F480: a drivable patch under the slice centre and no live
    /// car of `0x5E8B34` — the racers, the cops and this set's other cars — nor any smackable of
    /// `0x5E8C24`, asleep or not, on it; `occupied` carries all of those but this set's own),
    /// stepping one slice along the route (0x4817D0), 0x49E220
    /// (re-arms `car+0xDB0`), `Car_placeAtSlice` 0x49B090 with a zero offset (0x40F6DE: the
    /// racing-line point is the opponents' only) and the direction `car+0xEAC`, the velocity
    /// zeroed (0x40F712…0x40F71E) and 0x40F400 — spin, `+0x418`, `+0x35C` and the impact record.
    pub fn reset_to_slice(&mut self, i: usize, table: &SliceTable, grid: Option<&nfs_physics::collision::TriangleGrid>, occupied: &[usize], mode: u8) {
        self.cars[i].reset_countdown = 0;
        let mut s = self.cars[i].slice;
        for _ in 0..table.lap_len.max(1) {
            let drivable = grid.is_none_or(|g| g.find_patch(table.slices[s].centre) & 0xF != 0);
            let taken = occupied.contains(&s) || self.cars.iter().enumerate().any(|(j, o)| j != i && o.active && o.slice == s);
            if drivable && !taken {
                break;
            }
            s = self.add_slices(table, s, 1);
        }
        let sl = table.slices[s];
        let dir = self.cars[i].dir;
        let (fwd, _, up) = axes(&sl, dir);
        let rest = self.cars[i].rest_height();
        self.cars[i].slice = s;
        match (grid, self.car_specs.get(i).or(self.specs.as_ref())) {
            (Some(g), Some(specs)) if i < self.bodies.len() => {
                // 0x49E220 (re-arms `car+0xDB0`, the drivetrain and the AI's forces), then
                // `Car_placeAtSlice` 0x49B090 with the zero offset and `car+0xEAC`
                self.cars[i].accel_local = Vec3::ZERO;
                self.cars[i].accel_world = Vec3::ZERO;
                self.cars[i].alive = true;
                Self::sync_in_one(&self.cars[i], &mut self.bodies[i]);
                let b = &mut self.bodies[i];
                b.reset_countdown = 0;
                b.rearm_after_reset();
                b.tracker.forget_patch();
                for w in &mut b.wheels {
                    *w = nfs_physics::vehicle::Wheel::default();
                }
                b.place_at_slice(g, specs, table.frame(s, false), Vec3::ZERO, false, dir < 0.0);
                Self::sync_out_one(&mut self.cars[i], &self.bodies[i]);
                // a fresh seat is a zone change: 0x499520 took the slice's vectors into the frame block
                self.cars[i].frame = [sl.lateral, sl.up, sl.forward];
            }
            _ => {
                let c = &mut self.cars[i];
                c.position = sl.centre + up * rest;
                c.orientation = heading(fwd, up);
            }
        }
        let c = &mut self.cars[i];
        c.alive = true;
        c.velocity = Vec3::ZERO;
        c.angular_velocity = Vec3::ZERO;
        c.speed = 0.0;
        c.lateral = 0.0;
        c.lateral_rate = 0.0;
        c.collisions = 0;
        c.cos_tilt = 1.0;
        c.off_surface = false;
        c.resets += 1;
        tracing::debug!(car = i, slice = s, mode, "traffic reset to slice");
    }

    /// `0x408750` — the sanity net at the end of every driven step, read to the instruction
    /// 2026-09-26: `vel.z > 115` (`[0x5B25FC]`, 0x408758) or `vel.x > 115` (0x40876D) — signed, no
    /// `fabs` — or the octagonal speed `car+0x35C > 115` while `car+0x7E == 0` (0x408780…0x408798;
    /// `+0x7E` is never set for a traffic car, §14.5), or the lateral `car+0xED0` past the slice's
    /// **`+0x40`** width (`width_a`, used for both sides: 0x4087B2 `fchs`, `fsub 35`; then the same
    /// word `fadd 35`, 0x4087CF) by 35 m (`[0x5B25F8]`). Then `0x40F540(car, 1, 0)`
    /// ([`Self::reset_to_slice`], mode 1 — no exit). The port used to test `|vel|` and `width_b` on
    /// the positive side, and sent the car back to purgatory instead of the in-place reset.
    pub(super) fn is_out_of_bounds(&self, i: usize, table: &SliceTable) -> bool {
        let c = &self.cars[i];
        if c.velocity.z > 115.0 || c.velocity.x > 115.0 || c.speed_estimate() > 115.0 {
            return true;
        }
        // `+0x40` is the track's own A width; the port's backwards table has swapped A and B (and
        // negated the lateral, which the symmetric test does not see), so there it is `width_b`
        // (audit 2026-09-26, `traffic.md` §34.10)
        let sl = &table.slices[c.slice];
        let w = if table.backwards { sl.width_b } else { sl.width_a };
        c.lateral < -w - 35.0 || c.lateral > w + 35.0
    }

    /// `0x407030` — within 5 slices of either end of a linear track, or more than 400 m from the
    /// reference `car+0xED4` in the octagonal metric **and** from every chase target (§10; read to the
    /// instruction 2026-09-26, 0x407030…0x4071D7): past 400 m it walks `0x5E8B10[0 … [0x5E8AB8])` in
    /// order and rebinds `car+0xED4` to the first within 400 m (0x4071B2…0x4071BF), keeping the car.
    pub(super) fn should_retire(&mut self, i: usize, table: &SliceTable, reference: Reference) -> bool {
        let c = &self.cars[i];
        if self.linear {
            let p = table.route_pos.get(c.slice).copied().unwrap_or(0) as i32;
            if p <= 5 || (table.lap_len as i32 - 1 - p) <= 5 {
                return true;
            }
        }
        let pos = c.position;
        if oct_distance(pos, self.reference_of(i, reference).position) <= DESPAWN_DISTANCE {
            return false;
        }
        let found = Self::targets_of(&self.chase_targets, reference).iter().position(|t| oct_distance(pos, t.position) <= DESPAWN_DISTANCE);
        match found {
            Some(k) => {
                self.cars[i].reference = k;
                false
            }
            None => true,
        }
    }

    /// The head of the purgatory ctor 0x40DE10: `Car_placeAtSlice(car, 0, {0, car+0x520 · 10, 0}, 1)`
    /// (0x40DE2A…0x40DE57, `[0x5B241C]` = 10; the placement clamps the slice to 1) — the car is parked
    /// `10 · slot` m above slice 1, before the delay is drawn. The placement's two `Susp_update`s
    /// draw their `Roughness` from the shared word wherever a probe finds a rough patch within 4 m
    /// (live: car 1 retired at tick 1260 took two draws before its delay, 0x499856 ×2 then
    /// 0x40DEAE; `REFERENCE-2026-10-22-PA-TRAFFIC3.md`). Without a body (the unit tests) nothing runs.
    pub(super) fn park(&mut self, i: usize, table: &SliceTable, grid: Option<&nfs_physics::collision::TriangleGrid>) {
        let y = (self.slot_base + i) as f32 * 10.0;
        self.park_at(i, table, grid, y);
    }

    /// `Car_placeAtSlice(car, 0, {0, y, 0}, 1)` on the parked car: `y` = `10 · slot` for the purgatory
    /// ctor 0x40DE10, 100 for `AIHigh_Traffic` state 0 (0x4060F6, see `ai_state`).
    pub(super) fn park_at(&mut self, i: usize, table: &SliceTable, grid: Option<&nfs_physics::collision::TriangleGrid>, y: f32) {
        let (Some(g), Some(specs)) = (grid, self.car_specs.get(i).or(self.specs.as_ref())) else { return };
        if i >= self.bodies.len() || table.slices.len() < 2 {
            return;
        }
        // the tracker on the clamped slice 1, the pose on slice 0's node
        let (s0, s1) = (table.slices[0], table.slices[1]);
        let in_world = self.cars[i].active;
        Self::sync_in_one(&self.cars[i], &mut self.bodies[i]);
        let b = &mut self.bodies[i];
        b.place_at_slice_from(g, specs, s1.centre, nfs_physics::vehicle::SliceFrame { centre: s0.centre, forward: s1.forward, raw: [s0.lateral, s0.up, s0.forward], end: None }, Vec3::new(0.0, y, 0.0), nfs_physics::vehicle::PlaceFlags { opponent: false, flip: false, in_world });
        Self::sync_out_one(&mut self.cars[i], &self.bodies[i]);
        // the placement's tracker 0x49AF70 (0x49B090 calls it, `car+0x7F` still set: the purgatory ctor clears it only
        // after, 0x40DE60) runs 0x417190 (0x49AF99): `car+0x78` = the octagonal distance from the parked pose to the
        // nearest racer, from 1000 — what the purgatory's AI-pass gate reads until the respawn. Live, PHYS-SCEN3 night:
        // traffic eden4 retired at 1542 49 m from a racer, its `car+0x78` became 577.2 (the parked pose), its passes
        // went to 4 Hz with a step of 8, and it respawned at 1606; the port kept the 49 m, stepped by 4 at 8 Hz and
        // respawned at 1598
        if in_world && !self.racer_positions.is_empty() {
            let c = &mut self.cars[i];
            c.racer_distance = self.racer_positions.iter().map(|&r| oct_distance(c.position, r)).fold(1000.0, f32::min);
        }
    }

    pub(super) fn retire(&mut self, i: usize, table: &SliceTable, grid: Option<&nfs_physics::collision::TriangleGrid>) {
        self.park(i, table, grid);
        let delay = RESPAWN_TABLE[self.cars.len().min(RESPAWN_TABLE.len() - 1)];
        // (no bus multiplier, see the purgatory ctor above)
        let d = 1 + self.rng.below(delay) as i32;
        let c = &mut self.cars[i];
        c.active = false;
        // a new `AIState_Purgatory`, state 1, from state 2 or 3 alike (0x40618A / 0x4063F9); the
        // spawn gives it a new `AIState_Normal`, state 2
        c.stopped = None;
        // the purgatory ctor: `car+0xED4 = 0x5E8B34[0]`, the human (0x40DE6D…0x40DE73)
        c.reference = 0;
        // `car+0x7F = 0` (0x40DE60), so 0x4169B0 stores `car+0xAF8 = 0` (0x416AAC)
        c.progress = 0.0;
        // the velocity `car+0x33C` is left as it was (live: car 1 parked at 1260 keeps its 7.16 m/s;
        // nothing moves a car with `car+0x7F == 0`), and so is `car+0xEC0`: no write of it is on the way
        // (its writers are the spawns 0x407868…0x407B67, the drive 0x408B07…0x408D11, 0x417800's 0x4178E6 for a driven car
        // and the AI's ctor 0x406DDA). Live: traffic eden4 parked at 1078 keeps its −8.708868 until its respawn
        // (PHYS-SCEN3 night); the port zeroed it
        c.respawn_ticks = d;
        tracing::debug!(car = i, delay = d, "traffic retire");
    }

    /// `Traffic_spawn` 0x407820 (§9.3–§9.6), in the original's order.
    pub(super) fn spawn(&mut self, i: usize, table: &SliceTable, reference: Reference, grid: Option<&nfs_physics::collision::TriangleGrid>) {
        // The draws in the original's order (audit 2026-09-26, `traffic.md` §34.2): every one of them
        // is taken whatever it is then used for — the port used to skip four.
        self.rng.rand16(); // 0x407820 steps the LCG once and discards it
        // 0x403000: `car+0xEC8 = pers[0xC + 4·(rand >> 8 & 3)]` — the personality's lane offset, all
        // the car's `prsonal.bin` row (zero for rows 0 / 1; the trace's slot 2 drew 1.0 of row 2)
        let lane_offset = PERSONALITIES[self.personality_row(i)].lane_offsets[(self.rng.rand16() & 3) as usize];

        // 0x40B330: the per-spawn speed factor
        let factor = [1.0f32, 0.9, 0.8, 0.7][(self.rng.rand16() & 3) as usize];

        // The purgatory's exit 0x40DFB0 ran first (0x406146 → `[vtable+4]`): `car+0xED4` = the chase
        // target that leads the race order — `0x5E8B88` walked down from the top, the first with
        // `car+0x52C & 0x100` (0x40E00F…0x40E048). The spawn's step 1 overwrites it at once.
        let targets = Self::targets_of(&self.chase_targets, reference);
        let order = Self::race_order(&targets);
        // 0x407290 step 1 (0x407293…0x4072D4): `car+0xED4 = 0x5E8B10[(rand16 · [0x5E8AB8]) >> 16]`, a
        // random chase target (the human alone unless `COPS`)
        let mut r = self.rng.below(targets.len() as u32) as usize;
        // step 2: the group basis direction — the coin is **always** drawn (0x4072DA…0x40733E), then
        // a reference faster than 30 m/s (`[0x5B2408]`) overrides it with its own `car+0xEB0`
        let coin = if self.rng.below(1000) >= 500 { 1.0 } else { -1.0 };
        let b = if targets[r].speed.abs() > 30.0 { targets[r].dir } else { coin };
        // step 3 (0x407360…0x407493): from the reference's place in the race order (`ref+0x528`)
        // step through `0x5E8B88` in direction `b`, wrapping, once round; a chase target other than
        // the car and the current `car+0xED4` becomes the reference while it lies within 360 m
        // (`[0x5B25CC]`, octagonal) of the slice 66 slices from the current reference in direction
        // `b`, and on that side of it (`0x40E6E0(o, ref) · b > 0`); the first that fails ends the walk.
        // Only the chase targets' cyclic order matters, the other cars being skipped.
        let m = order.len() as i32;
        let start = order.iter().position(|&k| k == r).unwrap_or(0) as i32;
        for k in 1..m {
            let o = order[(start + k * b as i32).rem_euclid(m) as usize];
            if o == r {
                continue;
            }
            let s2 = self.add_slices(table, targets[r].slice, 66 * b as i32);
            if oct_distance(table.slices[s2].centre, targets[o].position) > 360.0 {
                break;
            }
            if crate::lanes::gap_between(table, targets[o].slice, targets[r].slice) * b <= 0.0 {
                break;
            }
            r = o;
        }
        self.cars[i].reference = r;
        tracing::debug!(car = i, reference = r, of = targets.len(), "traffic car's reference (0x4072B1)");
        let reference = targets[r];
        // step 4: the car's own direction of travel — an independent coin flip, **always** drawn
        // (0x407499…0x4074F3), then overridden on a one-way road (0x4074F5…0x40750A)
        let coin = if self.rng.below(1000) >= 500 { 1.0 } else { -1.0 };
        let dir = if self.one_way { self.race_dir } else { coin };
        // step 5: the slice, 60..65 ahead or behind
        let gap = (SPAWN_GAP.0 + self.rng.below(SPAWN_GAP.1)) as f32;
        let mut slice = self.add_slices(table, reference.slice, (gap * b) as i32);
        if slice == reference.slice {
            slice = table.route[2.min(table.lap_len - 1)];
        }

        // 0x4075A0: the lane and the lateral target
        let sl = table.slices[slice];
        let lateral = (if dir == 1.0 {
            let k = 1 + self.rng.below(sl.lanes_b.max(1));
            sl.lane_width_b * (k as f32 - 0.25)
        } else {
            let k = 1 + self.rng.below(sl.lanes_a.max(1));
            sl.lane_width_a * (0.5 - k as f32)
        }) + lane_offset; // 0x40766f…0x407683: `car+0xEB4 += car+0xEC8`, then `car+0x1074 = car+0xEB4`

        let target = target_speed(dir, self.race_dir, reference.speed, factor).abs();
        let (fwd, lat_axis, up) = axes(&sl, dir);
        let c = &mut self.cars[i];
        c.slice = slice;
        c.dir = dir;
        c.speed_factor = factor;
        c.lateral_target = lateral;
        c.lateral = lateral;
        c.lateral_rate = 0.0;
        c.target_speed = target * dir;
        c.speed = target * dir; // `car+0xEC0 = car+0xEB8` — a traffic car spawns already at speed
        // `car+0xD4C…` / `car+0xD40…` (the AI's force and its world image) are NOT cleared here: the spawn's pose
        // 0x407690 calls 0x49E220 (the only zeroing of them) only for `car+0x52C & 4`, which a traffic car does
        // not carry, so the previous life's values reach the placement's two `Susp_update`s, whose roll / dive
        // filters `car+0xDC8` / `+0xDC4` take `accel_local` (live, PA-VYBLIP: tick 1292, `-4.371` against 0 here;
        // `RE/notes/REFERENCE-2026-10-24-PA-VYBLIP.md`)
        match (grid, self.car_specs.get(i).or(self.specs.as_ref())) {
            (Some(g), Some(specs)) if i < self.bodies.len() => {
                // 0x407690 (§9.6): `Car_placeAtSlice` 0x49B090 (car, slice, {car+0xEB4, 1.0, 0},
                // car+0xEB0) — the slice-local offset in the frame the tracker's patch normal
                // gives, then the body dropped by `BodyHeight` onto that patch
                // (`Vehicle::place_at_slice`); the velocity `|car+0xEC0| · car.forward` after it
                Self::sync_in_one(&self.cars[i], &mut self.bodies[i]);
                let b = &mut self.bodies[i];
                b.rearm_after_reset();
                for w in &mut b.wheels {
                    *w = nfs_physics::vehicle::Wheel::default();
                }
                b.place_at_slice(g, specs, table.frame(slice, false), Vec3::new(lateral, 1.0, 0.0), false, dir < 0.0);
                Self::sync_out_one(&mut self.cars[i], &self.bodies[i]);
                let c = &mut self.cars[i];
                c.velocity = c.orientation.row(2) * target;
            }
            _ => {
                let c = &mut self.cars[i];
                c.position = sl.centre + lat_axis * lateral + up;
                c.orientation = heading(fwd, up);
                // `fwd` already carries the direction, so the magnitude goes in here
                c.velocity = fwd * target;
            }
        }
        let c = &mut self.cars[i];
        // the placement refreshed the stored world points (0x49B4EC) and seated the tracker: the frame
        // block holds the placed slice's vectors (0x499520)
        c.point_rows = None;
        c.frame = [sl.lateral, sl.up, sl.forward];
        // 0x4077EA…0x4077FB: `car+0x1074 = car+0xEB4 = car+0xED0 = 0x4173C0(car)` — the lateral target
        // and the lateral are re-derived from where the placement actually put the body
        let lat = (c.position - sl.centre).dot(lat_axis);
        c.lateral = lat;
        c.lateral_target = lat;
        // 0x407802: `car+0x538 = 0x417680(car)` against the placed rows and the frame block
        c.half_span = crate::lanes::road_half_span(c.frame[0], c.orientation, c.half_extents);
        // 0x406CD0 (0x4077E4): the spin `car+0x388` zeroed, the gear `car+0x104C = 1` and its timers
        // `car+0x1050` / `car+0x1048` cleared (0x406CF9…0x406D2E) — `car+0x1080` is not touched. The
        // port kept a retired car's gear, so one that went to purgatory reversing came back reversing.
        c.angular_velocity = Vec3::ZERO;
        c.gear.sense = 1.0;
        c.gear.since = 0;
        c.gear.period = 0;
        // `car+0xAF8` keeps the purgatory's 0 until 0x4169B0 runs at Sc64, after this AI pass — so
        // the lane pass and the script triggers of the call that places the car see 0 m
        c.active = true;
        // `0x406CD0` clears the collision counter on every (re)spawn (§21.7)
        c.collisions = 0;
        // the purgatory's exit 0x40DFB0 stores `car+0x1100 = 0` (0x40DFBA)
        c.reset_countdown = 0;
        c.off_surface = false;
        c.cos_tilt = 1.0;
        tracing::debug!(car = i, slice, dir, lateral, lane = lane_of(&sl, lateral), speed = target, "traffic spawn");
    }
}
