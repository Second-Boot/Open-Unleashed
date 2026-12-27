use super::*;
use crate::test_support::Road;

fn ring(n: usize) -> SliceTable {
    crate::test_support::ring_of(n, Road::two_lanes(8.0))
}

fn models(n: usize) -> Vec<TrafficSpec> {
    crate::test_support::traffic_models(n)
}

#[test]
fn the_early_race_boost_follows_rule_3() {
    // §5.2 rule 3 / 0x40AEF0: only with more than one opponent, one human, inside the first 30 s
    // and while the human is behind the car
    assert_eq!(early_boost(5, 100, 1, 0.1, 0.5, 0) as f32, 2.0);
    assert_eq!(early_boost(1, 100, 1, 0.1, 0.5, 0), 1.0, "a single opponent");
    assert_eq!(early_boost(5, 0x780, 1, 0.1, 0.5, 0), 1.0, "after 30 s");
    assert_eq!(early_boost(5, 100, 2, 0.1, 0.5, 0), 1.0, "two humans");
    assert_eq!(early_boost(5, 100, 1, 0.9, 0.5, 0), 1.0, "the human is ahead");
    // the ordinal shrinks it; a traffic car's is 0, an opponent's is its place in the flag-8 loop
    assert!((early_boost(5, 100, 1, 0.1, 0.5, 3) - 1.4).abs() < 1e-6);
}

#[test]
fn the_drive_gate_halves_the_rate_past_160_metres_from_a_racer() {
    // 0x414B10 row 1: inside 160 m of the nearest racer every 32 Hz tick drives the car, one
    // 32 Hz tick at a time; the distance is truncated, not rounded, so 159.9 m is still lod 9
    assert_eq!(drive_due(50.0, false, 1000, 7), Some((AI_DT, 1)));
    assert_eq!(drive_due(159.9, false, 1001, 7), Some((AI_DT, 1)));
    // beyond it every other 32 Hz tick, with twice the timestep and two ticks' worth of counters
    let far: Vec<_> = (1000..1016).filter_map(|t| drive_due(160.0, false, t, 7)).collect();
    assert_eq!(far.len(), 8, "eight of sixteen 64 Hz ticks");
    assert!(far.iter().all(|(dt, n)| (*dt - 1.0 / 16.0).abs() < 1e-6 && *n == 2));
    // the phase is the slot (`car+0 = slot | 0x100`): due when `slot + tick/2` is odd
    assert_eq!(drive_due(200.0, false, 1000, 7), Some((1.0 / 16.0, 2)));
    assert_eq!(drive_due(200.0, false, 1000, 6), None);
    assert_eq!(drive_due(200.0, false, 1002, 6), Some((1.0 / 16.0, 2)));
    // a racer's force flag is lod 0; the first 15 game ticks always pass
    assert_eq!(drive_due(5000.0, true, 1000, 6), Some((AI_DT, 1)));
    assert_eq!(drive_due(400.0, false, 14, 6), Some((AI_DT, 1)));
}

#[test]
fn a_traffic_car_sits_on_the_ground_under_it() {
    use nfs_physics::collision::{Triangle, TriangleGrid};
    // a plane through the slice plane, rising 1 m over 10 m in +x
    let h = |x: f32| 0.1 * x;
    let tri = |a: Vec3, b: Vec3, c: Vec3| Triangle::new(a, b, c, 1);
    let (p0, p1, p2, p3) = (Vec3::new(-20.0, h(-20.0), -20.0), Vec3::new(20.0, h(20.0), -20.0), Vec3::new(20.0, h(20.0), 20.0), Vec3::new(-20.0, h(-20.0), 20.0));
    let grid = TriangleGrid::build(vec![tri(p0, p1, p2), tri(p0, p2, p3)], 10.0);

    let t = ring(400);
    let mut set = TrafficSet::new(&models(7), &t, 1.0, false, 1);
    // the `BndP` body points as `RCar::load` leaves them: the wheel quad `RIDE_HEIGHT` under
    // the model's ground, lowered by `car+0x3AC` (`half_extents.y`)
    let half = set.cars[0].half_extents;
    let quad = [(-0.8, 1.3), (0.8, 1.3), (-0.8, -1.3), (0.8, -1.3)].map(|(x, z)| Vec3::new(x, -(half.y + RIDE_HEIGHT), z));
    set.set_bodies(&crate::police::test_specs(), &[quad.to_vec()]);
    // put one car on the plane as the spawn does (`Car_placeAtSlice` 0x49B090 with the slice
    // centre at x = 5 and a 1 m lift); the spawner itself is exercised by the other tests
    let c = &mut set.cars[0];
    c.active = true;
    c.slice = 0;
    c.orientation = Mat3::IDENTITY;
    c.velocity = Vec3::ZERO;
    c.angular_velocity = Vec3::ZERO;
    set.sync_in(0);
    let specs = crate::police::test_specs();
    set.bodies[0].place_at_slice(&grid, &specs, nfs_physics::vehicle::SliceFrame { centre: Vec3::new(5.0, h(5.0), 0.0), forward: Vec3::Z, raw: [Vec3::X, Vec3::Y, Vec3::Z], end: None }, Vec3::new(0.0, 1.0, 0.0), false, false);
    set.sync_out(0);
    // `Car_ground` at 32 Hz and the integrators at 64 Hz, until the body has settled
    for tick in 0..256u64 {
        if tick % 2 == 0 {
            set.ground(&grid, tick);
        }
        set.integrate_on(&t, 1.0 / 64.0, Some(&grid));
    }
    let c = &set.cars[0];
    // the origin `car+0x330` rests about `RIDE_HEIGHT + car+0x3AC` along the normal above the
    // plane, and the model is drawn with its ground plane on the surface
    let n = Vec3::new(-0.1, 1.0, 0.0).normalize();
    let d = c.draw_origin();
    let gap = (d - Vec3::new(d.x, h(d.x), d.z)).dot(n);
    assert!(gap.abs() < 0.05, "model ground on the plane: {gap} (origin {:?})", c.position);
    // the body leans with the surface instead of staying world-up
    let up = c.orientation.row(1);
    assert!(up.y > 0.9 && up.x.abs() + up.z.abs() > 0.02, "body up {up:?}");
    assert!(c.cos_tilt > 0.9 && !c.off_surface, "tilt {} off {}", c.cos_tilt, c.off_surface);
    // without a grid it falls back to the slice height, as it did before
    set.cars[0].position = Vec3::new(5.0, 0.0, 0.0);
    set.integrate_on(&t, 1.0 / 64.0, None);
    let c = &set.cars[0];
    assert!((c.position.y - (t.slices[c.slice].centre.y + c.rest_height())).abs() < 1e-3);
}

#[test]
fn cars_spawn_around_the_reference_and_retire_behind_it() {
    let t = ring(400);
    let mut set = TrafficSet::new(&models(7), &t, 1.0, false, 12345);
    let r = Reference { position: t.slices[0].centre, slice: 0, laps: 0, speed: 20.0, dir: 1.0, honking: false };
    // nothing spawns before the race is under way
    set.update(&t, 100, r, &[]);
    assert_eq!(set.active_count(), 0);
    for tick in 961..3000 {
        set.update(&t, tick, r, &[]);
        set.integrate(&t, 1.0 / 64.0);
    }
    assert!(set.active_count() > 0 && set.active_count() <= MAX_ACTIVE);
    for c in set.cars.iter().filter(|c| c.active) {
        let d = c.slice as i32;
        let gap = d.min(400 - d);
        assert!(gap <= 70, "spawned {gap} slices from the reference and stayed near it");
        assert!(c.speed.abs() > 8.0, "cruising at {}", c.speed);
        assert!(c.lateral.abs() > 0.5 && c.lateral.abs() < 12.0, "lane offset {}", c.lateral);
        assert!((c.position - t.slices[c.slice].centre).length() < 14.0, "stays on the road");
    }
    // moving the reference to the far side of the ring retires every one of them; a car whose
    // purgatory delay has already expired may spawn again in the same tick, but near the new
    // reference, never at the old place. The AI pass's gate (`ai_pass_due`) runs each car on one
    // 32 Hz tick in four, so give it a whole cycle.
    let far = Reference { position: t.slices[200].centre, slice: 200, laps: 0, speed: 20.0, dir: 1.0, honking: false };
    for tick in (3000..3008).step_by(2) {
        set.update(&t, tick, far, &[]);
    }
    for c in &set.cars {
        if c.active {
            assert!(oct_distance(c.position, far.position) < DESPAWN_DISTANCE);
        }
    }
}

#[test]
fn the_ai_pass_gate_is_8_hz_near_a_racer_and_4_hz_past_240_metres() {
    // 0x414B10 row 0: a traffic car in slot 5 inside 240 m is due on one even tick in four
    let due = |d: f32, force: bool, slot: usize| (1000u64..1064).step_by(2).filter_map(|t| ai_pass_due(d, force, t, slot)).collect::<Vec<_>>();
    assert_eq!(due(239.9, false, 5), vec![4; 8]);
    assert_eq!(due(240.0, false, 5), vec![8; 4]);
    // a racer's force flag maps to lod 0, which row 0 still makes 8 Hz
    assert_eq!(due(5000.0, true, 0), vec![4; 8]);
    // the phase is the slot: due when `(slot | 0x100) + tick/2 ≡ 3 (mod 4)`; 0x100 + 500 ≡ 0
    assert_eq!(ai_pass_due(0.0, false, 1000, 3), Some(4));
    assert_eq!(ai_pass_due(0.0, false, 1000, 2), None);
    // the first 15 game ticks always pass, covering one 32 Hz tick
    assert_eq!(ai_pass_due(1000.0, false, 14, 2), Some(1));
}

#[test]
fn the_spawn_gate_is_asked_before_the_countdown_steps() {
    // 0x406020 state 1: the gate 0x40E060 tests `car+0xEE8 > 0` first, and only a car it turns
    // away runs the countdown 0x40E140 — so a delay that runs out is acted on at the next update
    let t = ring(400);
    let mut set = TrafficSet::new(&models(1), &t, 1.0, false, 3);
    // (the first update's purgatory draw taken already, on the test's own stream)
    set.rng = SharedRng::Own(Lcg::new(3));
    set.cars.iter_mut().for_each(|c| c.purgatory_pending = false);
    let r = Reference { position: t.slices[0].centre, slice: 0, laps: 0, speed: 20.0, dir: 1.0, honking: false };
    set.cars[0].respawn_ticks = 3;
    // slot 0 is due when `0x100 + tick/2 ≡ 3 (mod 4)`: ticks 1030, 1038, …
    set.ai(&t, 1030, r, &[]);
    assert!(!set.cars[0].active);
    assert_eq!(set.cars[0].respawn_ticks, -1, "stepped by 4, with no floor");
    set.ai(&t, 1038, r, &[]);
    assert!(set.cars[0].active, "placed on the next update");
    // a retire takes the first countdown step in the same call (0x4061C3)
    let far = Reference { position: t.slices[200].centre, slice: 200, ..r };
    // the purgatory ctor's draw, `1 + rand_below(0x5CC4A0[1] = 50)`
    let armed = 1 + Lcg(set.rng.word()).below(RESPAWN_TABLE[1]) as i32;
    set.ai(&t, 1046, far, &[]);
    assert!(!set.cars[0].active);
    assert_eq!(set.cars[0].respawn_ticks, armed - 4, "armed and stepped once");
    // before 0x3C0 nothing counts down
    let mut early = TrafficSet::new(&models(1), &t, 1.0, false, 3);
    // (the first update's purgatory draw taken already, on the test's own stream)
    early.rng = SharedRng::Own(Lcg::new(3));
    early.cars.iter_mut().for_each(|c| c.purgatory_pending = false);
    early.cars[0].respawn_ticks = 3;
    early.ai(&t, 0x3BE, r, &[]);
    assert_eq!(early.cars[0].respawn_ticks, 3);
}

#[test]
fn a_traffic_cars_progress_is_the_bare_lap_fraction() {
    // 0x4169B0: `car+0xAF8 = frac(slice)` with no lap count, 0 while `car+0x7F == 0`; 0x40E9E0
    // turns it into metres from the lap's start
    let t = ring(400);
    let mut set = TrafficSet::new(&models(1), &t, 1.0, false, 3);
    // (the first update's purgatory draw taken already, on the test's own stream)
    set.rng = SharedRng::Own(Lcg::new(3));
    set.cars.iter_mut().for_each(|c| c.purgatory_pending = false);
    let r = Reference { position: t.slices[0].centre, slice: 0, laps: 2, speed: 20.0, dir: 1.0, honking: false };
    set.cars[0].respawn_ticks = 0;
    set.ai(&t, 1030, r, &[]);
    assert!(set.cars[0].active);
    assert_eq!(set.cars[0].progress, 0.0, "the purgatory's 0 until the Sc64 pass");
    set.integrate(&t, 1.0 / 64.0);
    let c = &set.cars[0];
    assert_eq!(c.progress, t.frac(c.slice), "no laps, whatever the reference has done");
    assert!((metres(&t, c.progress) - t.route_pos[c.slice] as f32 * 6.0).abs() < 1e-2);
    // retiring it parks it at 0 again
    let far = Reference { position: t.slices[200].centre, slice: 200, ..r };
    set.ai(&t, 1038, far, &[]);
    assert!(!set.cars[0].active);
    assert_eq!(set.cars[0].progress, 0.0);
}

#[test]
fn no_traffic_is_placed_while_the_player_is_in_a_tunnel_window() {
    // 0x40E0AD…0x40E134: the name's first four bytes `| 0x20202020`
    assert_eq!(no_spawn_windows("canyon"), &[(0x6B1, 0x6EA), (0x732, 0x756)]);
    assert_eq!(no_spawn_windows("Industrial").len(), 4);
    assert!(no_spawn_windows("coastal").is_empty());
    assert!(no_spawn_windows("ind").is_empty(), "a NUL | 0x20 is a space");
    let t = ring(2600);
    let mut set = TrafficSet::new(&models(1), &t, 1.0, false, 3);
    // (the first update's purgatory draw taken already, on the test's own stream)
    set.rng = SharedRng::Own(Lcg::new(3));
    set.cars.iter_mut().for_each(|c| c.purgatory_pending = false);
    set.set_track("canyon");
    let at = |slice: usize| Reference { position: t.slices[slice].centre, slice, laps: 0, speed: 20.0, dir: 1.0, honking: false };
    set.cars[0].respawn_ticks = 0;
    // slot 0 is due on ticks 1030, 1038, …; inside the window the gate says no without
    // re-arming, and the purgatory countdown goes on stepping
    set.ai(&t, 1030, at(0x6EA), &[]);
    assert!(!set.cars[0].active);
    assert_eq!(set.cars[0].respawn_ticks, -4);
    set.ai(&t, 1038, at(0x732), &[]);
    assert!(!set.cars[0].active);
    set.ai(&t, 1046, at(0x6EB), &[]);
    assert!(set.cars[0].active, "just past the first window");
}

#[test]
fn the_box_sets_the_mass() {
    // the measured eas1 box, against the density that reproduces authored kerb masses
    let s = TrafficSpec { model: 0, bus: false, half_extents: Vec3::new(0.818, 0.545, 2.200) };
    assert!((s.mass() - 1130.0).abs() < 10.0, "{}", s.mass());
    // the Tbus box is four times heavier again
    let bus = TrafficSpec { model: 0, bus: true, half_extents: Vec3::new(1.013, 1.174, 4.227) };
    assert!((bus.mass() - 5791.0).abs() < 30.0, "{}", bus.mass());
}

#[test]
fn one_way_roads_have_no_oncoming_traffic() {
    let mut t = ring(200);
    for s in &mut t.slices {
        s.lanes_a = 0;
    }
    let mut set = TrafficSet::new(&models(6), &t, 1.0, false, 7);
    let r = Reference { position: t.slices[0].centre, slice: 0, laps: 0, speed: 10.0, dir: 1.0, honking: false };
    for tick in 961..2000 {
        set.update(&t, tick, r, &[]);
        set.integrate(&t, 1.0 / 64.0);
    }
    assert!(set.active_count() > 0);
    assert!(set.cars.iter().filter(|c| c.active).all(|c| c.dir > 0.0));
}

/// `[0x5E7544]` is slice 1's lanesA in the track's own frame, so a backwards race on the same
/// road keeps it: the reversed table carries that count in `lanes_b`.
#[test]
fn the_one_way_flag_survives_a_backwards_race() {
    let mut t = ring(200);
    t.slices[1].lanes_a = 0;
    assert!(TrafficSet::new(&models(2), &t, 1.0, false, 7).one_way);
    assert!(TrafficSet::new(&models(2), &t.reversed(), 1.0, false, 7).one_way);
    t.slices[1].lanes_a = 2;
    t.slices[1].lanes_b = 0;
    assert!(!TrafficSet::new(&models(2), &t, 1.0, false, 7).one_way);
    assert!(!TrafficSet::new(&models(2), &t.reversed(), 1.0, false, 7).one_way);
}

#[test]
fn both_directions_appear_on_a_two_way_road() {
    let t = ring(600);
    let mut set = TrafficSet::new(&models(7), &t, 1.0, false, 99);
    let r = Reference { position: t.slices[0].centre, slice: 0, laps: 0, speed: 10.0, dir: 1.0, honking: false };
    let (mut same, mut onc) = (0, 0);
    for tick in 961..6000 {
        set.update(&t, tick, r, &[]);
        set.integrate(&t, 1.0 / 64.0);
        for c in set.cars.iter().filter(|c| c.active) {
            if c.dir > 0.0 {
                same += 1;
            } else {
                onc += 1;
            }
        }
    }
    assert!(same > 0 && onc > 0, "same={same} oncoming={onc}");
    // an oncoming car drives on the negative side, a same-direction car on the positive side
    for c in set.cars.iter().filter(|c| c.active) {
        assert_eq!(c.lateral_target > 0.0, c.dir > 0.0);
    }
}

#[test]
fn linear_tracks_retire_cars_at_both_ends() {
    let t = ring(120);
    let mut set = TrafficSet::new(&models(3), &t, 1.0, true, 5);
    let r = Reference { position: t.slices[3].centre, slice: 3, laps: 0, speed: 5.0, dir: 1.0, honking: false };
    for tick in 961..1400 {
        set.update(&t, tick, r, &[]);
        set.integrate(&t, 1.0 / 64.0);
    }
    for c in set.cars.iter().filter(|c| c.active) {
        let p = t.route_pos[c.slice] as i32;
        assert!(p > 5 && p < 114, "slice {p} is too near an end of a linear track");
    }
}

/// Places car 0 on slice 10 of a ring, driving along the route, as `spawn` would.
#[test]
fn a_cop_within_75_metres_stops_most_traffic() {
    // 0x406020 state 2 / 0x405ED0: a moving cop 30 m away; the roll `(rand16·10) >> 16` stops
    // one car in ten dead, pulls seven over to `laneWidthB · lanesB` and lets two drive on
    let t = ring(300);
    let r = Reference { position: t.slices[0].centre, slice: 0, laps: 0, speed: 10.0, dir: 1.0, honking: false };
    let cop = |slice: usize, speed: f32, has_target: bool| CopView { slice, speed, in_world: true, has_target };
    let (mut dead, mut pulled, mut ignored) = (0, 0, 0);
    for seed in 0..400 {
        let mut set = TrafficSet::new(&models(1), &t, 1.0, false, seed);
        // (the first update's purgatory draw taken already, on the test's own stream)
        set.rng = SharedRng::Own(Lcg::new(seed));
        set.cars.iter_mut().for_each(|c| c.purgatory_pending = false);
        placed(&mut set, &t, 10);
        set.cars[0].racer_distance = 100.0;
        set.cops = vec![cop(15, 12.0, false)];
        set.ai(&t, 1030, r, &[]);
        let c = &set.cars[0];
        match c.stopped {
            Some(StopMode::Dead) => {
                dead += 1;
                assert_eq!(c.target_speed, 0.0);
                assert_eq!(c.lateral_target, c.lateral);
            }
            Some(StopMode::PullOver(x)) => {
                pulled += 1;
                assert_eq!(x, 4.0 * 2.0, "laneWidthB · lanesB");
                assert_eq!(c.lateral_target, x);
                // more than a metre off: 0x40AF70's speed at a quarter
                assert!((c.target_speed - target_speed(1.0, 1.0, 10.0, c.speed_factor) * 0.25).abs() < 1e-5);
            }
            None => {
                assert!(c.ignore_cops);
                ignored += 1;
            }
        }
    }
    assert!(dead > 20 && dead < 70, "{dead}");
    assert!(pulled > 240 && pulled < 320, "{pulled}");
    assert!(ignored > 50 && ignored < 110, "{ignored}");

    // no cop near: a stopped car drives on in the same call, and the latch clears
    let mut set = TrafficSet::new(&models(1), &t, 1.0, false, 1);
    // (the first update's purgatory draw taken already, on the test's own stream)
    set.rng = SharedRng::Own(Lcg::new(3));
    set.cars.iter_mut().for_each(|c| c.purgatory_pending = false);
    placed(&mut set, &t, 10);
    set.cars[0].stopped = Some(StopMode::Dead);
    set.cars[0].ignore_cops = true;
    set.ai(&t, 1030, r, &[]);
    assert_eq!(set.cars[0].stopped, None);
    assert!(set.cars[0].target_speed > 0.0);
    set.ai(&t, 1038, r, &[]);
    assert!(!set.cars[0].ignore_cops);

    // which cops count: 75 m, and a cop at 2 m/s or slower only with a perp claimed
    let mut set = TrafficSet::new(&models(1), &t, 1.0, false, 1);
    // (the first update's purgatory draw taken already, on the test's own stream)
    set.rng = SharedRng::Own(Lcg::new(3));
    set.cars.iter_mut().for_each(|c| c.purgatory_pending = false);
    placed(&mut set, &t, 10);
    for (c, near) in [
        (cop(22, 12.0, false), true),
        (cop(23, 12.0, false), false),
        (cop(12, 1.0, false), false),
        (cop(12, 1.0, true), true),
        (cop(12, 2.0, true), false),
        (CopView { in_world: false, ..cop(12, 12.0, false) }, false),
    ] {
        set.cops = vec![c];
        assert_eq!(set.cop_near(0, &t), near, "{c:?}");
    }
    // the nearest cop decides, even when it does not count
    set.cops = vec![cop(20, 12.0, false), cop(12, 1.0, false)];
    assert!(!set.cop_near(0, &t));
}

#[test]
fn the_reference_is_a_chase_target_the_spawn_walks_to_the_front_and_the_retire_rebinds() {
    // `COPS`: the opponents are chase targets too (0x40F336). 0x407290 moves the reference to the
    // chase target ahead in direction `b` while it is within 360 m of the slice 66 on
    let t = ring(400);
    let human = ChaseTarget { position: t.slices[0].centre, slice: 0, speed: 35.0, dir: 1.0, place: 0 };
    let opp = ChaseTarget { position: t.slices[50].centre, slice: 50, speed: 35.0, dir: 1.0, place: 1 };
    let r = Reference { position: human.position, slice: 0, laps: 0, speed: 35.0, dir: 1.0, honking: false };
    for seed in 0..40 {
        let mut set = TrafficSet::new(&models(1), &t, 1.0, false, seed);
        set.chase_targets = vec![human, opp];
        set.spawn(0, &t, r, None);
        let c = &set.cars[0];
        assert_eq!(c.reference, 1, "the walk ends on the opponent ahead");
        assert!((110..=115).contains(&c.slice), "60..65 slices past the opponent: {}", c.slice);
    }
    // 0x407030: past 400 m from its reference the car rebinds to the first chase target within
    // 400 m and stays; from none of them, it retires
    let mut set = TrafficSet::new(&models(1), &t, 1.0, false, 1);
    set.chase_targets = vec![human, ChaseTarget { position: t.slices[200].centre, slice: 200, ..opp }];
    placed(&mut set, &t, 205);
    set.cars[0].reference = 0;
    assert!(!set.should_retire(0, &t, r));
    assert_eq!(set.cars[0].reference, 1);
    set.chase_targets[1] = ChaseTarget { position: t.slices[100].centre, slice: 100, ..opp };
    assert!(set.should_retire(0, &t, r));
}

#[test]
fn triggers_4_and_5_are_the_order_swaps_of_0x417710_not_collisions() {
    // 0x417783…0x4177F9: both cars of a swap record each other (+0x550) and the tick (+0x554)
    let t = ring(600);
    let mut set = TrafficSet::new(&models(2), &t, 1.0, false, 3);
    // (the first update's purgatory draw taken already, on the test's own stream)
    set.rng = SharedRng::Own(Lcg::new(3));
    set.cars.iter_mut().for_each(|c| c.purgatory_pending = false);
    set.overtakes(&[0.30, 0.40, 0.35], 100, 1);
    assert_eq!(set.overtake_order, vec![0, 2, 1]);
    assert_eq!(set.swap_partner, vec![None, Some(2), Some(1)]);
    // the human (key 0.45) passes both traffic cars in one sort: it bubbles up past each, and
    // its last partner is the higher of them
    set.overtakes(&[0.45, 0.40, 0.35], 102, 1);
    assert_eq!(set.overtake_order, vec![2, 1, 0]);
    assert_eq!(set.swap_partner[0], Some(1));
    assert_eq!(set.swap_tick[2], Some(102));

    // the trigger: script 4 of row 0 made visible, the car past 800 m of the lap, the human's
    // last swap with it inside 15 ticks — and no collision at all
    set.scripts.table[4 * 8] = nfs_formats::scripts::action::HONK_HORN;
    set.scripts.table[4 * 8 + 4] = 2;
    set.scripts.table[5 * 8] = nfs_formats::scripts::action::HONK_HORN;
    set.scripts.table[5 * 8 + 4] = 2;
    placed(&mut set, &t, 200);
    set.cars[0].progress = t.frac(200);
    set.cars[0].racer_distance = 24.0;
    let r = Reference { position: t.slices[260].centre, slice: 260, laps: 0, speed: 10.0, dir: 1.0, honking: false };
    let human = LaneCar { slice: 260, lane: 8, lane_mask: lane_bit_for(8), speed: 10.0, speed_est: 10.0, half_len: 2.1, lateral: 6.0, half_span: 0.9, is_human: true, is_racer: true };
    set.ai(&t, 110, r, &[human]);
    set.ai(&t, 118, r, &[human]);
    assert!(set.cars[0].script.query(nfs_formats::scripts::mask::HONK_HORN).is_some(), "an overtake within 15 ticks");
    // 15 ticks on, nothing new
    let mut set2 = TrafficSet::new(&models(2), &t, 1.0, false, 3);
    // (the first update's purgatory draw taken already, on the test's own stream)
    set2.rng = SharedRng::Own(Lcg::new(3));
    set2.cars.iter_mut().for_each(|c| c.purgatory_pending = false);
    set2.scripts = set.scripts.clone();
    set2.overtakes(&[0.30, 0.40, 0.35], 100, 1);
    set2.overtakes(&[0.45, 0.40, 0.35], 102, 1);
    placed(&mut set2, &t, 200);
    set2.cars[0].progress = t.frac(200);
    set2.cars[0].racer_distance = 24.0;
    set2.ai(&t, 126, r, &[human]);
    set2.ai(&t, 134, r, &[human]);
    assert!(set2.cars[0].script.query(nfs_formats::scripts::mask::HONK_HORN).is_none());
}

fn lane_bit_for(l: i32) -> u32 {
    1 << l
}

fn placed(set: &mut TrafficSet, t: &SliceTable, slice: usize) {
    let sl = t.slices[slice];
    let (fwd, _, up) = axes(&sl, 1.0);
    let c = &mut set.cars[0];
    c.active = true;
    c.slice = slice;
    c.dir = 1.0;
    c.position = sl.centre + up * c.rest_height();
    c.orientation = heading(fwd, up);
    c.velocity = fwd * 10.0;
    c.speed = 10.0;
    c.target_speed = 10.0;
    c.alive = true;
}

#[test]
fn the_crash_countdown_runs_out_only_for_a_dead_or_tilted_car() {
    // 0x40FB13…0x40FBA2: an upright, alive car clears the countdown at once; a dead one
    // counts it down, nine a tick off the surface, and is reset in place at zero
    let t = ring(300);
    let mut set = TrafficSet::new(&models(1), &t, 1.0, false, 3);
    placed(&mut set, &t, 10);
    set.cars[0].reset_countdown = 0xC0;
    set.post_impact(&t, None, &[]);
    assert_eq!(set.cars[0].reset_countdown, 0, "upright and alive: cleared");
    assert_eq!(set.cars[0].resets, 0);
    // `Damage` past 120 killed it: 0xC0 ticks to the reset on the surface
    set.cars[0].alive = false;
    set.cars[0].reset_countdown = 0xC0;
    for _ in 0..0xBF {
        set.post_impact(&t, None, &[]);
    }
    assert_eq!(set.cars[0].reset_countdown, 1);
    assert_eq!(set.cars[0].resets, 0);
    set.post_impact(&t, None, &[]);
    assert_eq!(set.cars[0].resets, 1, "reset at zero");
    assert!(set.cars[0].alive, "0x49E220 re-arms car+0xDB0");
    assert_eq!(set.cars[0].velocity, Vec3::ZERO);
    assert_eq!(set.cars[0].reset_countdown, 0);
    // off the surface the countdown loses nine a tick and 0x40FBA2 re-arms it at once
    set.cars[0].alive = false;
    set.cars[0].off_surface = true;
    set.post_impact(&t, None, &[]);
    assert_eq!(set.cars[0].reset_countdown, 0xC0, "armed by the off-surface test");
    set.post_impact(&t, None, &[]);
    assert_eq!(set.cars[0].reset_countdown, 0xC0 - 9);
}

#[test]
fn a_reset_takes_the_next_free_slice_along_the_route() {
    // 0x40F480 walks the live cars for `+8 == s`; 0x4817D0 steps one slice on
    let t = ring(300);
    let mut set = TrafficSet::new(&models(2), &t, 1.0, false, 3);
    placed(&mut set, &t, 10);
    set.cars[1].active = true;
    set.cars[1].slice = 11;
    set.reset_to_slice(0, &t, None, &[10, 12], 1);
    assert_eq!(set.cars[0].slice, 13, "10 and 12 are racers', 11 is the other traffic car's");
    assert_eq!(set.cars[0].resets, 1);
    assert_eq!(set.cars[0].collisions, 0, "0x40F400 clears car+0x418");
    let sl = &t.slices[13];
    assert!((set.cars[0].position - sl.centre).dot(sl.lateral.normalize()).abs() < 1e-4, "on the centre line");
    assert!(set.cars[0].orientation.row(2).dot(sl.forward.normalize()) > 0.999, "heading along the slice");
    // an oncoming car is placed facing the other way (`car+0xEAC`, the flip of 0x49B0B9)
    set.cars[0].dir = -1.0;
    set.reset_to_slice(0, &t, None, &[], 0);
    assert!(set.cars[0].orientation.row(2).dot(t.slices[13].forward.normalize()) < -0.999);
}

#[test]
fn the_insane_net_resets_in_place_instead_of_retiring() {
    // 0x408750 at the end of the driven step: 35 m past the slice's `+0x40` width, or a
    // velocity component past 115 (signed — a car flung backwards is caught by `+0x35C`)
    let t = ring(300);
    let mut set = TrafficSet::new(&models(1), &t, 1.0, false, 3);
    placed(&mut set, &t, 10);
    set.cars[0].lateral = -8.0 - 35.5;
    assert!(set.is_out_of_bounds(0, &t));
    set.cars[0].lateral = 8.0 + 34.5;
    assert!(!set.is_out_of_bounds(0, &t));
    set.cars[0].lateral = 0.0;
    set.cars[0].velocity = Vec3::new(-200.0, 0.0, 0.0);
    assert!(set.is_out_of_bounds(0, &t), "the octagonal speed catches the sign the axis test misses");
    let r = Reference { position: t.slices[0].centre, slice: 0, laps: 0, speed: 10.0, dir: 1.0, honking: false };
    set.cars[0].racer_distance = 50.0;
    set.drive(&t, 1000, r, None, &[]);
    assert!(set.cars[0].active, "still in the world");
    assert_eq!(set.cars[0].resets, 1);
    assert_eq!(set.cars[0].velocity, Vec3::ZERO);
}

#[test]
fn the_human_honk_asks_for_script_6_within_thirty_metres() {
    // 0x401713…0x40174E: `d < 30`, `human+0xD86`, `[0x657A30] == 0`; past the 800 m gate
    let t = ring(600);
    let mut set = TrafficSet::new(&models(1), &t, 1.0, false, 3);
    // a trigger 6 script that does something, so the runner shows the request: row 0's is
    // `END` in the shipped file, which the runner drops at once
    set.scripts.table[6 * 8] = nfs_formats::scripts::action::HONK_HORN;
    set.scripts.table[6 * 8 + 4] = 2;
    placed(&mut set, &t, 200);
    set.cars[0].progress = t.frac(200);
    let human = |slice: usize| {
        let sl = &t.slices[slice];
        LaneCar { slice, lane: lane_of(sl, 2.0), lane_mask: lane_span(sl, 2.0, 0.9), speed: 10.0, speed_est: 10.0, half_len: 2.1, lateral: 2.0, half_span: 0.9, is_human: true, is_racer: true }
    };
    let r = |honking: bool| Reference { position: t.slices[196].centre, slice: 196, laps: 0, speed: 10.0, dir: 1.0, honking };
    set.cars[0].racer_distance = 24.0;
    set.ai(&t, 1030, r(false), &[human(196)]);
    assert!(set.cars[0].script.query(nfs_formats::scripts::mask::HONK_HORN).is_none(), "no horn, no request");
    set.ai(&t, 1038, r(true), &[human(196)]);
    // 0x40B4D0 steps the runner before the update that raises the request, so the script
    // starts on the car's next AI update
    assert!(set.cars[0].script.query(nfs_formats::scripts::mask::HONK_HORN).is_none(), "requested, not yet started");
    set.ai(&t, 1046, r(false), &[human(196)]);
    assert!(set.cars[0].script.query(nfs_formats::scripts::mask::HONK_HORN).is_some(), "the honk within 24 m");
    // `TIME` set: never
    let mut set2 = TrafficSet::new(&models(1), &t, 1.0, false, 3);
    set2.scripts = set.scripts.clone();
    set2.time_mode = true;
    placed(&mut set2, &t, 200);
    set2.cars[0].progress = t.frac(200);
    set2.cars[0].racer_distance = 24.0;
    set2.ai(&t, 1030, r(true), &[human(196)]);
    set2.ai(&t, 1038, r(true), &[human(196)]);
    assert!(set2.cars[0].script.query(nfs_formats::scripts::mask::HONK_HORN).is_none());
    // 36 m away: not
    let mut set3 = TrafficSet::new(&models(1), &t, 1.0, false, 3);
    set3.scripts = set.scripts.clone();
    placed(&mut set3, &t, 200);
    set3.cars[0].progress = t.frac(200);
    set3.cars[0].racer_distance = 36.0;
    let far = Reference { position: t.slices[194].centre, slice: 194, laps: 0, speed: 10.0, dir: 1.0, honking: true };
    set3.ai(&t, 1030, far, &[human(194)]);
    set3.ai(&t, 1038, far, &[human(194)]);
    assert!(set3.cars[0].script.query(nfs_formats::scripts::mask::HONK_HORN).is_none());
}

#[test]
fn a_remote_humans_horn_asks_for_script_6_too() {
    // a positional race's lists carry every human, `human_views[hi]` the horn of *that* human;
    // the local car (the reference) is silent and far, the second human honks within 24 m
    let t = ring(600);
    let mut set = TrafficSet::new(&models(1), &t, 1.0, false, 3);
    set.scripts.table[6 * 8] = nfs_formats::scripts::action::HONK_HORN;
    set.scripts.table[6 * 8 + 4] = 2;
    placed(&mut set, &t, 200);
    set.cars[0].progress = t.frac(200);
    let human = |slice: usize| {
        let sl = &t.slices[slice];
        LaneCar { slice, lane: lane_of(sl, 2.0), lane_mask: lane_span(sl, 2.0, 0.9), speed: 10.0, speed_est: 10.0, half_len: 2.1, lateral: 2.0, half_span: 0.9, is_human: true, is_racer: true }
    };
    let r = Reference { position: t.slices[185].centre, slice: 185, laps: 0, speed: 10.0, dir: 1.0, honking: false };
    set.cars[0].racer_distance = 24.0;
    let humans = [human(185), human(196)];
    set.human_views = vec![HumanView { laps: 0, honking: false, position: Vec3::ZERO }, HumanView { laps: 0, honking: true, position: Vec3::ZERO }];
    set.ai(&t, 1030, r, &humans);
    set.ai(&t, 1038, r, &humans);
    set.ai(&t, 1046, r, &humans);
    assert!(set.cars[0].script.query(nfs_formats::scripts::mask::HONK_HORN).is_some(), "the remote human's horn is read");
    // silent remote: nothing
    let mut quiet = TrafficSet::new(&models(1), &t, 1.0, false, 3);
    quiet.scripts = set.scripts.clone();
    placed(&mut quiet, &t, 200);
    quiet.cars[0].progress = t.frac(200);
    quiet.cars[0].racer_distance = 24.0;
    quiet.human_views = vec![HumanView { laps: 0, honking: false, position: Vec3::ZERO }, HumanView { laps: 0, honking: false, position: Vec3::ZERO }];
    quiet.ai(&t, 1030, r, &humans);
    quiet.ai(&t, 1038, r, &humans);
    quiet.ai(&t, 1046, r, &humans);
    assert!(quiet.cars[0].script.query(nfs_formats::scripts::mask::HONK_HORN).is_none());
}
