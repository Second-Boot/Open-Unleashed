//! Who chases whom: the claims, the chase's geometry, the lane pass; the reset, the deployment and the retirement (`Police`).

use super::*;

impl Police {
    /// The rest of `0x403850` (0x4038B7…0x403937), after the roll: the cop is alongside and just
    /// ahead — `|cop+0xED0 − target+0xED0|` strictly between `target+0x3A8 + 1` and 4.0, and
    /// `0x40E860(cop, target) · cop+0xEB0` strictly between `2·(target+0x3B0 + 1)` and 12.0.
    /// `0x40E860` is `0x40E920`'s rule with the target's own position as the point ([`fine_gap`]).
    pub(super) fn alongside(&self, table: &SliceTable, i: usize, target: &ChaseTarget) -> bool {
        let c = &self.cars[i];
        let lat = (c.lateral - target.lateral).abs();
        if !(target.half_width + 1.0 < lat && lat < 4.0) {
            return false;
        }
        let lon = fine_gap(table, c.slice, c.position, target.slice, target.position) * c.dir;
        2.0 * (target.half_length + 1.0) < lon && lon < 12.0
    }

    /// `0x403BD0(slot, car, role)` on the perp, read to the instruction 2026-09-26: `+0x70[role]++`
    /// (here [`Police::claims`]), the new pair stored at `+0x44` / `+0x48` — **entry 6**, the bottom
    /// of the roster — with the cop's position `+0x4C[slot] = 5`, then `0x403C00` bubbles it up.
    /// Whatever sat in entry 6 is overwritten (with at most four cops it is always empty by then).
    /// Returns the rank.
    pub(super) fn roster_claim(&mut self, table: &SliceTable, i: usize) -> usize {
        self.roster[6] = Some(i);
        self.cars[i].roster_pos = 5;
        self.roster_bubble(table, i)
    }

    /// `0x403BA0(slot, car, role)`: `+0x70[role]--` and the cop's entry (`+0x1C + 8·pos`, entry
    /// `pos + 1`) set to −1 — a hole, which the cops below walk up through on their next state-4
    /// tick; the position itself is left as it was. Every caller tests `AIHigh+0x58` first, so it
    /// only runs for a cop that holds the perp; the target is cleared with it (`+0x58 = 0`).
    pub(super) fn release(&mut self, i: usize) {
        if self.cars[i].target.take().is_some() {
            let e = (self.cars[i].roster_pos + 1).min(6);
            self.roster[e] = None;
        }
    }

    /// `0x403C00(slot, car)` on the perp, read to the instruction 2026-09-26 (0x403C00…0x403CAD) —
    /// the insertion step that ranks the chasers. From the cop's own position `pos` (entry `pos + 1`)
    /// it looks at the entry above: an empty one (−1) it always moves past; an occupied one only
    /// when that cop is more than 12 m **behind** it, `0x40E740(thatCop, thisCop.slice) ·
    /// perp+0xEB0 < −12` (0x403C45…0x403C71). Each move swaps the two entries and their positions
    /// (0x403C73…0x403C91); it stops at position 0 (entry 1) or at the first cop it cannot pass. The
    /// answer is the position — the rank, 0 being the cop furthest ahead. Only the calling cop
    /// moves up; another is moved down only when one passes it. Called by the claim (0x403BF5), by
    /// state 2 / 3 right after it (0x404316), and by state 4 every tick (0x404610), each cop in its
    /// own update. The perp's `car+0xEB0` is the race direction, +1 on this port's table.
    pub(super) fn roster_bubble(&mut self, table: &SliceTable, i: usize) -> usize {
        let mut pos = self.cars[i].roster_pos;
        while pos > 0 {
            if let Some(j) = self.roster[pos] {
                // `· perp+0xEB0`, +1 here
                let behind = track_distance(table, self.cars[j].slice, self.cars[i].slice);
                if !(behind < -12.0) {
                    break;
                }
                self.cars[j].roster_pos = pos;
            }
            self.roster[pos + 1] = self.roster[pos];
            self.roster[pos] = Some(i);
            pos -= 1;
            self.cars[i].roster_pos = pos;
        }
        pos
    }

    /// State 2 → 4 (0x4043A8) / 3 → 4 (0x404E4B): a new `AIState_Chase`, ctor 0x40CB60 read to the
    /// instruction 2026-09-26 — the tracker `0x403620` with the gain `0x5CBEDC[SKILL]`, the boost
    /// budget `+0x7C` from `0x5CBEA0[lvl]+0x10`, then `0x40CCA0(target, 0x5CBEE8[lvl][rank])` (the
    /// formation latch, which runs `0x40CD70` — a tracker step and the geometry), then `car+0x1098`
    /// / `+0x109C = 1.0` (0x40CBA6), the blackout `+0x8C = 0` (0x40CBD8), `+0x44 = 0` and the stuck
    /// timer `+0x90 = 0` (0x40CBF1). The lights are not touched: they come on at the next tick's
    /// state-4 head. The state then runs the chase's update the same tick (0x405092), whose own
    /// `0x40CD70` steps the tracker a second time.
    pub(super) fn build_chase(&mut self, table: &SliceTable, i: usize, target: &ChaseTarget, tick: u64, ai_ticks: i32) {
        let k = TRACKER_GAIN[(self.skill as usize).min(2)];
        let tracker = ChaseTracker::new(table, k, &self.cars[i], target);
        let c = &mut self.cars[i];
        c.chasing = true;
        c.parked = false;
        c.tracker = tracker;
        c.boost_budget = BOOST_BUDGET[c.level.min(2)];
        let offset = FORMATION[c.level.min(2)][c.rank.min(5)];
        self.retarget(table, i, target, offset, tick, ai_ticks);
        let c = &mut self.cars[i];
        c.boost_engine = 1.0;
        c.boost_speed = 1.0;
        c.blackout_until = 0;
        c.stuck_ticks = 0;
    }

    /// `0x40CCA0(chase, target, &offset)`, read to the instruction 2026-09-26: a different target
    /// resets the tracker (0x403650 — never in this port, where only the human is ever claimed and
    /// the chase is rebuilt for it); the offset is latched at `chase+0x4C`, its sectors worked out
    /// against the target's half width / length (`+0x5C`: `x < −hw` → −1, `x > hw` → +1; `+0x58` the
    /// same for `z` and `hl`, all strict), the ram mode, its deadline and the slot timer cleared
    /// (`+0x70`, `+0x74`, `+0x78`), and `0x40CD70` run.
    pub(super) fn retarget(&mut self, table: &SliceTable, i: usize, target: &ChaseTarget, offset: [f32; 3], tick: u64, ai_ticks: i32) {
        let c = &mut self.cars[i];
        c.formation = offset;
        c.want_lat = sector(offset[0], -target.half_width, target.half_width);
        c.want_lon = sector(offset[2], -target.half_length, target.half_length);
        c.ram = false;
        c.ram_until = 0;
        c.slot_ticks = 0;
        self.chase_geometry(table, i, target, tick, ai_ticks);
    }

    /// `0x40CD70(chase)`, read to the instruction 2026-09-26 (0x40CD70…0x40CE7B): the tracker step
    /// (`0x4036F0`), `chase+0x6C = cop+0xED0 − chase+0x38`, `chase+0x68 = 0x40E920(cop, chase+0x18,
    /// chase+0x28)`, the aim point `car+0x1064…0x1070` zeroed, the ram mode lapsed once `gGameTick >=
    /// chase+0x74`, and the boost the last update left on charged and reset (0x40CE36…0x40CE72,
    /// [`Police::spend_boost`]). (`chase+0x60` / `+0x64`, the two direction signs, are read off the
    /// tracker and the car where the dispatch needs them.)
    pub(super) fn chase_geometry(&mut self, table: &SliceTable, i: usize, target: &ChaseTarget, tick: u64, ai_ticks: i32) {
        let mut tr = self.cars[i].tracker;
        tr.step(table, &self.cars[i], target);
        let c = &mut self.cars[i];
        c.tracker = tr;
        c.chase_lat_err = c.lateral - tr.lateral;
        c.chase_gap = fine_gap(table, c.slice, c.position, tr.slice, tr.point);
        c.aim_point = Vec3::ZERO;
        c.aim_lateral = 0.0;
        // 0x40CE68 / 0x40CE72: `car+0x1078 = car+0x107C = 1.0` — a 1 m offset in the track's own
        // frame (the port's backwards table mirrors the lateral axis) at a bias of 1
        c.lane_override = if table.backwards { -1.0 } else { 1.0 };
        c.lane_bias = 1.0;
        if c.ram && tick >= c.ram_until {
            c.ram = false;
            c.ram_until = 0;
        }
        self.spend_boost(i, ai_ticks);
    }

    /// State 4 → 2 (0x4047D9): the target is gone, an `AIState_Normal` replaces the chase, whose
    /// deleting dtor 0x40CC10 zeroes `car+0x1064…0x1070`, `+0x1078`, `+0x107C` and puts
    /// `car+0x1098` / `+0x109C` back to 1.0. `car+0xEAC` is not written (the 0x4047CA store sits on
    /// the dead order branch), and the lights are left to state 2's head next tick.
    pub(super) fn drop_chase(&mut self, i: usize) {
        self.release(i);
        let c = &mut self.cars[i];
        c.chasing = false;
        c.ram = false;
        c.lane_override = 0.0;
        c.lane_bias = 0.0;
        c.mode = None;
        c.aim_point = Vec3::ZERO;
        c.boost_engine = 1.0;
        c.boost_speed = 1.0;
    }

    /// The §12/§23 scorers. `chase` adds `0x40DA00` (§27.10), which only `AIState_Chase`'s three
    /// behaviours call, and which is also what counts `chase+0x90`.
    pub(super) fn lane_pass(&mut self, table: &SliceTable, i: usize, target: &ChaseTarget, others: &[LaneCar], chase: bool, ai_ticks: i32) {
        let sl = table.slices[self.cars[i].slice.min(table.slices.len() - 1)];
        // the lists of the pass (`car+0x528` of each entry when the caller gave the others': the race
        // gives them, the unit tests do not and the walk sorts the cars itself; and the world
        // positions for 0x40E860's fine step, `traffic.md` section 34.6; history: `game-history.md`
        // §1.35) — the same builder as `TrafficSet::ai_on`'s
        // 0x401060's head (0x401081…0x401116): a car with none of `car+0x52C & 4 / 8 / 0x10` — a cop, 0x22 —
        // takes the re-roll draw on every pass, `(rand16 · pers[+0x1C]) >> 16 == 1` (0x4010E7), and then the
        // lane offset's draw (0x401109); the offset itself is read again only by an opponent's lane pass
        let row = self.personality_row(i);
        if self.rng.below(crate::lanes::PERSONALITIES[row].reroll) == 1 {
            let _ = self.rng.rand16();
        }
        let mut ctx = std::mem::take(&mut self.lane_ctx);
        ctx.fill(others, &self.other_places, &self.other_positions, self.cars.iter().enumerate().filter(|(j, o)| *j != i && o.active).map(|(_, o)| (o.as_lane_car(table), o.place, o.position)));
        let c = &self.cars[i];
        let me = LaneSelf {
            slice: c.slice,
            lane: lane_of(&sl, c.lateral),
            lateral: c.lateral,
            dir: c.dir,
            speed: c.speed,
            target_speed: c.target_speed,
            half_width: c.half_extents.x,
            half_len: c.half_extents.z,
            // a cop is `car+0x52C & 0x20`, not `& 0x10`: it pays the opponent's penalties, not traffic's
            is_traffic: false,
            travelled: 1000.0,
        };
        let mut sc = LaneScratch::default();
        let mut scan = c.scan;
        ctx.find_blockers(&mut sc, table, &me, c.position, c.place, &crate::lanes::PERSONALITIES[row]);
        // 0x401F5B / 0x40212B leave the current lane's hard cap in `[0x5E6674]` (same routine as the traffic's)
        self.lane_cap = sc.hard[1];
        // 0x401A00 returns at once for a car with `car+0xECC & 2` (0x401A58: the lights on — a chasing cop) — live,
        // alps: the cop's own-side scores are (−4, 0, −114) unlit and (0, 0, −114) from tick 1002 on, which lets
        // the held offset of 0x402790 win at 1090
        sc.score_own_side(&me, self.one_way, !self.cars[i].lights);
        // §27.10 `0x40DA00`: +15 to whichever side the target is on (`0x401380` × 3), but only when
        // the lane corridor between the two cars is broken at the target's slice and whole at the
        // cop's; the stuck timer counts while it is broken at both. `chase+0x68` is the longitudinal
        // gap 0x40CD70 measured this tick (`CopCar::chase_gap`).
        let mut stuck = self.cars[i].stuck_ticks;
        if chase {
            let gap = self.cars[i].chase_gap;
            match lane_bias(table, me.slice, me.lane, target.slice, target.lane, gap) {
                LaneBias::Skip => {}
                LaneBias::Clear => stuck = 0,
                LaneBias::Blocked => stuck += ai_ticks,
                LaneBias::Toward => {
                    stuck = 0;
                    match target.lane.cmp(&me.lane) {
                        std::cmp::Ordering::Greater => sc.score[2] += 15.0,
                        std::cmp::Ordering::Less => sc.score[0] += 15.0,
                        std::cmp::Ordering::Equal => {}
                    }
                }
            }
        }
        sc.score_blockers(&me);
        sc.score_abreast(table, &me, &ctx.cars);
        sc.score_lane_exists(table, &me, &mut scan, ai_ticks);
        sc.score_narrowing(table, &me);
        sc.score_shoulders(table, &me, &ctx.cars);
        let (slot, lane) = sc.pick(&me);
        // 0x402A5A…0x402A7D: a positive `car+0x107C` first tries the held offset `car+0x1078`
        // (`0x402790`), which bypasses the squeeze-past and the lane centre when it wins
        let (held, bias) = (self.cars[i].lane_override, self.cars[i].lane_bias);
        let lateral_target = if bias > 0.0 && sc.override_holds(table, &me, held, bias) { held } else { sc.lateral_target(table, &me, lane, slot, &ctx.cars) };
        let capped = sc.capped_target(&me, lane, lateral_target, 0.0, &ctx.cars);
        let c = &mut self.cars[i];
        c.scan = scan;
        c.stuck_ticks = stuck;
        // `car+0xEB4` is written whatever the aim point; the drive's `0x4090C0` takes `car+0x1070`
        // instead when there is an explicit one. (history: `game-history.md` §1.36)
        c.lateral_target = lateral_target;
        c.target_speed = capped;
        self.lane_ctx = ctx;
    }

    /// State 1's type-1 arm (0x40419B…0x4042BE): the cop is placed (0x407890) in **state 2**
    /// (`AIState_Normal`, a rolling record) or **state 3** (`AIState_Stop` mode 1, a parked one), with
    /// its lights off (0x403F4A), and runs that state's update this tick — never state 4. `chasing`
    /// says whether the perp is wanted (`AIHigh_Perp+0x78`, as `set_wanted`); a wanted perp is
    /// acquired on the cop's next tick, whose chase update runs unlit, and the tick after that lights
    /// it (§17.5b). (history: `game-history.md` §1.37)
    ///
    /// `grid` is the track's collision grid for `Car_placeAtSlice` 0x49B090; without one (the unit
    /// tests) the placement is taken against the slice's own plane (port fallback).
    pub fn deploy_as(&mut self, table: &SliceTable, i: usize, record: usize, tick: u64, chasing: bool, grid: Option<&TriangleGrid>) -> bool {
        let Some((slice, lateral, moving)) = self.manager.placement(table, record, self.route_dir) else { return false };
        let sl = &table.slices[slice.min(table.slices.len() - 1)];
        let dir = self.route_dir;
        let fwd = (sl.forward * dir).normalize_or_zero();
        let up = sl.up.normalize_or_zero();
        let right = up.cross(fwd).normalize_or_zero();
        let speed = if moving { crate::traffic::target_speed(dir, self.route_dir, 0.0, 1.0) } else { 0.0 };
        let c = &mut self.cars[i];
        c.slice = slice;
        c.dir = dir;
        c.requested_dir = dir;
        c.lateral = lateral;
        c.lateral_target = lateral;
        c.speed = speed;
        c.target_speed = speed;
        // 0x407690: `car+0x7F = 1`, 0x40A990, then `Car_placeAtSlice` 0x49B090 (car, car+8,
        // {car+0xEB4, 1.0, 0}, car+0xEB0) (0x4076BC…0x4076E8) — a cop is not an opponent
        // (`car+0x52C & 8` clear), so the offset is slice-local: the placement point is `centre +
        // lateral·L + 1.0·N` in the frame the **tracker's patch normal** gives (0x49B22F…), the
        // trackers seated on the slice centre, and the body is then dropped by `BodyHeight`'s
        // `car+0x424` against that patch (0x49B493…0x49B4C7, `Vehicle::place_at_slice`). (history: `game-history.md` §1.38)
        match grid {
            Some(g) => {
                c.body.rearm_after_reset();
                for w in &mut c.body.wheels {
                    *w = nfs_physics::vehicle::Wheel::default();
                }
                c.sync_body_in();
                c.body.place_at_slice(g, &c.specs, table.frame(slice.min(table.slices.len() - 1), false), Vec3::new(lateral, 1.0, 0.0), false, dir < 0.0);
                c.sync_body_out();
                c.frame = [sl.lateral, sl.up, sl.forward];
                c.lateral = (c.position - sl.centre).dot(sl.lateral.normalize_or_zero());
                c.lateral_target = c.lateral;
                // 0x407802: `car+0x538 = 0x417680(car)` against the placed rows and the frame block
                c.half_span = crate::lanes::road_half_span(c.frame[0], c.orientation, c.half_extents);
            }
            None => {
                c.position = sl.centre + sl.lateral.normalize_or_zero() * lateral + Vec3::Y * (c.rest_height() / up.y.max(0.1));
                c.orientation = Mat3::from_cols(right, fwd.cross(right).normalize_or_zero(), fwd).transpose();
                c.body.tracker = nfs_physics::collision::PatchTracker::new(c.position);
                c.sync_body_in();
            }
        }
        // 0x4076ED…: the velocity along the car's forward row `car+0x37C` while `car+0xEC0 != 0`
        c.velocity = c.orientation.row(2) * speed.abs();
        c.angular_velocity = Vec3::ZERO;
        c.body.velocity = c.velocity;
        c.body.angular_velocity = Vec3::ZERO;
        c.accel_local = Vec3::ZERO;
        c.accel_world = Vec3::ZERO;
        c.active = true;
        c.chasing = false;
        // state 1 releases any claim before it places the car (0x4041E6 → 0x403BA0) — the
        // give-up that sent it to purgatory already did
        c.parked = !moving;
        c.placed = true;
        c.lights = false;
        c.aim_point = Vec3::ZERO;
        c.stuck_ticks = 0;
        c.goto_slice = None;
        // the spawn's 0x406CD0 (§13, through 0x407890): `word car+0x418 = 0`; the record is a
        // fresh car — no damage flag, no countdown
        c.body.airborne_count = 0;
        c.body.knocked_over = false;
        c.body.reset_countdown = 0;
        c.body.impact = 0.0;
        // the purgatory dtor 0x40DFB0 run by the placement: `car+0xED4` := the top racer of `0x5E8B88`
        let leader = self.leading_racer();
        let c = &mut self.cars[i];
        c.reference = leader;
        // `0x5CBEA0[level]+0x10` — the boost budget in 32 Hz ticks, 16 / 16 / 32 s
        c.boost_budget = BOOST_BUDGET[c.level.min(2)];
        c.blackout_until = tick;
        self.wanted = chasing;
        tracing::debug!(cop = i, slice, lateral, moving, "police deployed");
        true
    }

    pub(super) fn retire(&mut self, i: usize) {
        // the give-ups release the slot (0x404402 / 0x404942)
        self.release(i);
        let c = &mut self.cars[i];
        c.active = false;
        c.ram = false;
        c.lane_override = 0.0;
        c.lane_bias = 0.0;
        c.lights = false;
        c.velocity = Vec3::ZERO;
        c.angular_velocity = Vec3::ZERO;
        c.mode = None;
        tracing::debug!(cop = i, "police gave up");
    }

    /// `Car_resetToSlice` 0x40F540 (car, mode 1 or 0 past its exits, 0) for cop `i`, read to the
    /// instruction (0x40F540…0x40F733): `car+0x1104 = car+0x1100 = 0` (0x40F597…0x40F59D; a cop's
    /// `car+0x540` is 0, so no early return); the slice is the car's own `car+8`
    /// (0x40F654) or, while 0x40F480 says it is taken, the next along the race (0x4817D0 with
    /// `[0x657430] ? −1 : 1` — +1 on this port's table, 0x40F666…0x40F691). 0x40F480: the slice
    /// centre is over a drivable patch (the car's tracker, `updateZone(centre, 1)`, then
    /// `car+0x2C & 0xF`, 0x40F4BF…0x40F4C8) and no other live car of `0x5E8B34[]` (0x40F4D3…0x40F500)
    /// and no smackable (0x40F502…0x40F523 — not carried, this port's props keep no slice) has
    /// `car+8 == s`. Then 0x49E220 (the drivetrain and the AI's forces / velocities: `car+0xD40…`,
    /// `+0xD4C…`, `+0xD58…`, `+0xD64…`, `+0xD7F` / `+0xD80` — `Vehicle::rearm_after_reset` and
    /// the fields the port's cop has), the offset `{0, 0, 0}` (a cop is not an opponent,
    /// 0x40F6A2) into `Car_placeAtSlice` 0x49B090 with `car+0xEAC` as the direction (0x40F6E6),
    /// `car+0x33C…+0x344 = 0` (0x40F712…0x40F71E) and 0x40F400: `car+0x388…` = 0, `+0xD64…`,
    /// `+0xD4C…`, `word +0x418`, `+0x42C`, `+0x450`, `+0x430`, `+0x434`, `+0x43C`, `+0x420`,
    /// `+0x35C`, `+0x1104`, `+0x40C` = 0. The camera call 0x4618B0 is the human's (`car+0x520 ==
    /// [0x65741C]`). The original searches without end; the port stops after one lap (a guard).
    pub(super) fn reset_at(&mut self, table: &SliceTable, grid: &TriangleGrid, i: usize, occupied: &[usize]) {
        let others: Vec<usize> = self.cars.iter().enumerate().filter(|(j, o)| *j != i && o.active).map(|(_, o)| o.slice).collect();
        let mut s = self.cars[i].slice.min(table.slices.len() - 1);
        for _ in 0..table.lap_len.max(1) {
            if grid.find_patch(table.slices[s].centre) & 0xF != 0 && !occupied.contains(&s) && !others.contains(&s) {
                break;
            }
            s = table.add(s, 1);
        }
        let c = &mut self.cars[i];
        c.body.reset_countdown = 0;
        // 0x49E220
        c.body.rearm_after_reset();
        c.accel_local = Vec3::ZERO;
        c.accel_world = Vec3::ZERO;
        c.brake_light = 0;
        for w in &mut c.body.wheels {
            *w = nfs_physics::vehicle::Wheel::default();
        }
        // 0x49B090 with `car+0xEAC`
        let sl = &table.slices[s];
        c.slice = s;
        c.sync_body_in();
        c.body.place_at_slice(grid, &c.specs, table.frame(s, false), Vec3::ZERO, false, c.requested_dir < 0.0);
        c.sync_body_out();
        c.frame = [sl.lateral, sl.up, sl.forward];
        c.body.point_rows = None;
        // vel = 0 and 0x40F400
        c.velocity = Vec3::ZERO;
        c.angular_velocity = Vec3::ZERO;
        c.body.velocity = Vec3::ZERO;
        c.body.angular_velocity = Vec3::ZERO;
        c.body.v_local = Vec3::ZERO;
        c.body.w_local = Vec3::ZERO;
        c.body.airborne_count = 0;
        c.body.knocked_over = false;
        c.body.impact = 0.0;
        c.lateral = (c.position - sl.centre).dot(sl.lateral.normalize_or_zero());
        c.speed = 0.0;
        tracing::debug!(cop = i, slice = s, pos = ?c.position, "cop reset to slice (0x40F540)");
    }
}
