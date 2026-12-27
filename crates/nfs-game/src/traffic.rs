//! Traffic cars — ported from `RE/notes/traffic.md` (§9 placement, §10 despawn, §13 init,
//! §14 motion, §17.6 target speed) plus `0x408D20` read directly for the lateral controller.
//!
//! A traffic car's **drive** is a point mass with a yaw degree of freedom: the AI writes its
//! velocity and yaw rate every drive tick (0x408360 → 0x409720 / 0x409C70 → 0x40A1D0, §27.2; the
//! kinematic `Traffic_driveKinematic` 0x408840 is dead code, §14.5) and the shared 64 Hz
//! integrators `0x49B7A0` / `0x49B8E0` move it. There is no tyre or engine model behind it — but
//! its **ground contact** is every car's: `Car_installHandlers` 0x410D60 leaves `car+0xE20 =
//! Car_ground` 0x49BD40 in place (§14.1), so the four wheel probes, `Susp_update` 0x499A70's
//! pitch / roll and roughness, `BodyHeight` and the resting drop run on the car's own
//! `RigidBody` — [`TrafficSet::bodies`], one `nfs_physics::vehicle::Vehicle` per car, as the
//! cops' (`police.rs`, 2026-09-26), synced in and out of the kinematic record around each use.
//!
//! Ported here:
//! * the purgatory countdown `1 + rand_below(0x5CC4A0[nTraffic])` (no bus multiplier) — §9.1;
//! * spawn 60–65 slices (360–390 m) from the reference car on a coin-flipped side, with an
//!   independent coin flip for the car's own direction of travel unless the road is one-way
//!   (`[0x5E7544] = slices[1].lanesA == 0`) — §9.4;
//! * lane choice and lateral target from the slice's lane counts and widths — §9.5;
//! * the pose `slices[s].pos + {lateral, 1.0, 0.0}` in slice-local axes, heading along the slice — §9.6;
//! * target speed 16.5 m/s, or the oncoming ladder keyed on the reference car's speed, scaled by the
//!   per-spawn factor `{1.0, 0.9, 0.8, 0.7}` with the 13.4 / 8.9 / 8.889 floors — §17.6;
//! * the longitudinal rate curve `clamp(0.25 − |v|/56, 0, 0.25)` m/s², integrated with the AI dt — §14.4;
//! * the lateral controller `0x408D20`: below 25 m/s the remaining lane error is applied to the
//!   position outright, above it as a velocity term clamped to the car's own speed;
//! * despawn at 400 m (octagonal metric) from the reference car, and near both ends of a linear
//!   track, then back to purgatory — §10.
//!
//! The lane **scoring** and lane changes of §12 are ported too, in `crate::lanes` — the blockers and
//! caps of §12.4, all six scorers of §23.1–§23.6, the pick of §12.5, the lateral target of §12.6 and
//! the speed cap of §12.7.
//!
//! The reaction to a police car (0x406020 states 2 / 3 with `0x405ED0` and `AIState_Idle` 0x40CAB0 —
//! stop dead, pull over or ignore it) is here, fed [`TrafficSet::cops`] by the caller; the cops
//! themselves are `crate::police` (§17). The reference car `car+0xED4` is a chase target of
//! [`TrafficSet::chase_targets`] — the player, and under `COPS` the opponents too (`traffic.md`
//! §34.5). Audit against the binary: `traffic.md` §34 (2026-09-26). Three things that look like gaps
//! are not: the AI level-of-detail gates of §14.3 / §17.5e **are** modelled ([`ai_pass_due`] for the
//! AI pass, [`drive_due`] for the drive), the
//! personality lane offset `car+0xEC8` follows the car's `prsonal.bin` row ([`TrafficSet::slot_personalities`]; rows 0 / 1 are all zero), and
//! the knocked-over hand-back to the rigid body (`car+0x42C == 1`, 0x4084C3) is dead code for traffic
//! (§21.7) — what replaces it, the two damping exits, is here.
//!
//! The crash reset (2026-09-26): `Car_postImpact` 0x410280 is on every car's Sc32 list at priority
//! 0x32 (0x411305) and, for a car without the smackable bit, runs 0x40A730, 0x40F740 and 0x40FFF0
//! (0x410417…0x410424) — the only gate is `car+0x7D`, which `RigidBody_init` zeroes (0x49B522) and
//! only the world-prop damper 0x4A1030 ever sets. 0x40F740's countdown `car+0x1100` therefore runs for
//! a traffic car ([`TrafficSet::post_impact`]): armed to 0xC0 by `Damage` 0x494500 on an impact past
//! 80 (0x4948E6 — the car-car solver's call 0x496F8E on the traffic car's own impact, and the wall
//! collider's; `Vehicle::crash_response` on the port's traffic body) and by 0x40FBA2 when the car's up
//! is under 0.1 along the slice's (`car+0x370 · car+0x3C4`) or it is off the drivable surface
//! (`car+0x464 == 0`); it loses 1 a tick, 9 off the surface, an upright (`car+0x3A0 > 0.75`) and
//! alive (`car+0xDB0`) car clears it, and at zero the car is reset in place — `0x40F540(car, 0, 0)`
//! ([`TrafficSet::reset_to_slice`]). `car+0xDB0` is 1 for a traffic car too — `Car_raceInit` 0x410730
//! runs for every car in `0x5E8B34` (0x4110D3…0x4110EB) and stores it at 0x410BD6 — and only an impact
//! past 120 (0x4948C1) or a body-ground contact that leaves the car upside down (0x49C01B) clear it;
//! no spawn path re-arms it (writers: 0x410BD6, 0x4948C1, 0x49C01B, 0x49DD34, 0x49E3E5), so a killed
//! traffic car stays dead through purgatory until a reset's 0x49E220. The purgatory clears the
//! countdown on its exit (0x40DFBA) and every update (0x40E145). The 0x408750 net at the end of the
//! drive (0x4086E6) resets in place the same way, `0x40F540(car, 1, 0)` — the port used to send that
//! car back to purgatory.
//!
//! (history: `game-history.md` §2.1)

use crate::aidrive::{self, AiCarState};
use crate::scripts::{ScriptRunner, Trigger};
use crate::lanes::{lane_of, lane_span, LaneCar, LanePassCtx, LaneScratch, LaneSelf, PERSONALITIES};
use crate::race::SliceTable;
use glam::{Mat3, Vec3};
mod behaviour;
mod life;

/// Same-direction cruise speed (`[0x5B2660]`).
pub const BASE_SPEED: f32 = 16.5;
/// Maximum simultaneously active traffic cars (`[0x5CC480]`, §11).
pub const MAX_ACTIVE: usize = 5;
/// Despawn distance (`[0x5B25C4]`), in the octagonal metric.
pub const DESPAWN_DISTANCE: f32 = 400.0;
/// Spawn distance in slices (`0x3C + rand_below(6)`, §9.4).
pub const SPAWN_GAP: (u32, u32) = (60, 6);
/// AI timestep — `[0x5CC750]`, the 32 Hz rate traffic runs at inside ~160 m (§14.3).
pub const AI_DT: f32 = 1.0 / 32.0;
/// The drive's timestep on the half-rate rows of `0x414B10` (every other 32 Hz tick, past 160 m
/// from a racer, [`drive_due`]) — twice [`AI_DT`].
pub const AI_DT_HALF_RATE: f32 = 1.0 / 16.0;
/// §21.7's lying-on-its-side test: a car whose up row has a `y` under this, and has never been
/// hit, is only damped ([`LYING_DAMP`]) and does not steer.
const LYING_UP_Y: f32 = 0.3;
/// §21.7's damping factor: `vel *= k` (and the same for a car whose target speed is zero).
const LYING_DAMP: f32 = 0.94;

/// `Lod_shouldUpdate` 0x414B10 as the drive `0x408360` calls it (0x408373…0x40839E) —
/// `0x414B10(1, 1, car+0x78, car+0, &[0x5E6D00], &[0x5E6D78], &[0x5E6D7C], car+0x10B8)`, read to
/// the instruction 2026-09-25 (`traffic.md` §14.3, corrected). Row 1 of the byte table `0x5CC770` is
/// `{6 ×10, 5 ×10}`; `lod = min(_ftol(dist) / 16, 19)` (0x5A0F98 truncates, the `cdq / and 0xF / sar 4`
/// divides towards zero; 0 when `force`), so `k = 6` — 32 Hz, `nTicks = 0x5CC71C[6] = 1`,
/// `dt = 0x5CC738[6] = 1/32`, mask 0 — while `car+0x78 < 160` and `k = 5` — 16 Hz, `nTicks = 2`,
/// `dt = 1/16`, mask 1 — beyond. Due when `(car+0 + gGameTick/2) & mask == mask` (0x414B83…0x414B9D),
/// `car+0` being `slot | 0x100` (`RigidBody_init` 0x49B510); in the first 15 game ticks it always
/// passes with `nTicks = [0x5CC734] = 1`, `dt = [0x5CC750] = 1/32` (0x414BA1). Returns
/// `([0x5E6D7C], [0x5E6D78])`: the AI dt and the **32 Hz** ticks it covers. `distance` is `car+0x78`
/// (0x417190: the octagonal x–z distance to the nearest racer, from 1000), `force` `car+0x10B8`
/// (`flags & 1`, a racer — never a traffic car).
pub fn drive_due(distance: f32, force: bool, tick: u64, slot: usize) -> Option<(f32, i32)> {
    if tick <= 15 {
        return Some((AI_DT, 1));
    }
    let lod = if force { 0 } else { (distance as i32 / 16).min(19) };
    let (mask, dt, n_ticks) = if lod < 10 { (0u64, AI_DT, 1) } else { (1, AI_DT_HALF_RATE, 2) };
    ((((slot | 0x100) as u64 + tick / 2) & mask) == mask).then_some((dt, n_ticks))
}
/// Purgatory delay table `0x5CC4A0`, indexed by the number of registered traffic cars (§9.1).
/// [`TrafficSet::add_slices`] on a bare table (the police's race-init placement shares it).
pub fn add_slices_on(table: &SliceTable, linear: bool, slice: usize, delta: i32) -> usize {
    if !table.junctions.segments.is_empty() {
        return table.add_graph(slice, delta, None);
    }
    if !linear {
        return table.add(slice, delta);
    }
    let n = table.lap_len as i32;
    let p = table.route_pos.get(slice).copied().unwrap_or(0) as i32;
    table.route[(p + delta).clamp(0, n - 1) as usize]
}

pub const RESPAWN_TABLE: [u32; 12] = [25, 50, 75, 100, 200, 400, 500, 800, 900, 1000, 1100, 1200];
/// The AI does not count the purgatory delay down before this tick: 0x40E140 steps it while
/// `gGameTick ≥ 0x3C0` (0x40E160).
pub const SPAWN_GATE_TICK: u64 = 0x3C0;

/// `Lod_shouldUpdate` 0x414B10 as the AI pass `0x406720` calls it (0x406745…0x406770) for an `AIHigh`
/// whose `+0x10` is 0 — the human's, a cop's and a traffic car's; only `AIHigh_Opponent`'s ctor sets
/// it (0x40593D). `0x414B10(1, 0, car+0x78, car+0, …, car+0x10B8)`: row 0 of `0x5CC770` is `{4 ×15,
/// 3 ×5}`, `lod = min(_ftol(dist) / 16, 19)` (0 when `force`), so `k = 4` — **8 Hz**, `nTicks = 4`,
/// mask 3 — inside 240 m and `k = 3` — 4 Hz, `nTicks = 8`, mask 7 — beyond; the first 15 game ticks
/// always pass with `nTicks = 1`. Due when `((car+0) + gGameTick/2) & mask == mask`, `car+0` being
/// `slot | 0x100` (`RigidBody_init` 0x49B510). Returns `[0x5E6654]`, the 32 Hz ticks the update covers
/// (`traffic.md` §17.5e). `distance` is `car+0x78` (0x417190: the octagonal x–z distance to the
/// nearest racer, from 1000; 0 for a racer), `force` is `car+0x10B8` (`flags & 1`, a racer).
pub fn ai_pass_due(distance: f32, force: bool, tick: u64, slot: usize) -> Option<i32> {
    if tick <= 15 {
        return Some(1);
    }
    let lod = if force { 0 } else { (distance as i32 / 16).min(19) };
    let (mask, n_ticks) = if lod < 15 { (3u64, 4) } else { (7, 8) };
    ((((slot | 0x100) as u64 + tick / 2) & mask) == mask).then_some(n_ticks)
}

/// Octagonal distance `max(|dx|, |dz|) + 0.25·min(|dx|, |dz|)` — the original's XZ distance
/// approximation, used for both the despawn test and `car+0xEC4` (0x40EEE5).
pub fn oct_distance(a: Vec3, b: Vec3) -> f32 {
    oct_norm(a.x - b.x, a.z - b.z)
}

fn oct_norm(x: f32, z: f32) -> f32 {
    let (x, z) = (x.abs(), z.abs());
    x.max(z) + 0.25 * x.min(z)
}

/// Target speed of a traffic car (`0x40AF70`, branch 0x40B199, §17.6). `reference_speed` is the
/// speed of the car this one is paired with; `race_dir` is −1 when the race runs backwards.
/// The result carries the sign of `dir`.
pub fn target_speed(dir: f32, race_dir: f32, reference_speed: f32, speed_factor: f32) -> f32 {
    let mut v = BASE_SPEED;
    if dir != race_dir {
        let s = reference_speed.abs();
        // the first bound the reference speed is under picks its rung, past them all the last one. The port had the
        // constants as five-digit decimals: an oncoming spawn behind a car at 13.3…26.7 m/s took 13.3333 (0x41555532)
        // and its `car+0xEB8` came out 9.3333092 for the original's 9.333333 (PHYS-SCEN3 night, traffic eden4 at 990)
        v = ONCOMING_LADDER.iter().find(|&&(bound, _)| s < bound).map_or(ONCOMING_FASTEST, |&(_, rung)| rung);
    }
    // x = max(max(v·factor, v − 13.4), 8.9) (`[0x5B2658]`, `[0x5B2654]`), then max(x·1.0, 8.888889) (`[0x5B2430]`)
    let x = (v * speed_factor).max(v - 13.4).max(8.9);
    x.max(MIN_TARGET_SPEED) * dir
}

/// The oncoming car's target-speed ladder of 0x40B1EB…0x40B2CC: `(bound, rung)` — the bounds `[0x5B2554]` 13.333333,
/// `[0x5B2650]` 26.666666, `[0x5B2410]` 40, `[0x5B264C]` 55.555557, `[0x5B2648]` 71.111115, the rungs the image's `f32`
/// 16.5, 13.333333 (0x41555555), 8.888889 (0x410E38E4), 4.4444447 (0x408E38E4), 2.2222223 (0x400E38E4).
const ONCOMING_LADDER: [(f32, f32); 5] = [
    (f32::from_bits(0x4155_5555), 16.5),
    (f32::from_bits(0x41D5_5555), f32::from_bits(0x4155_5555)),
    (40.0, f32::from_bits(0x410E_38E4)),
    (f32::from_bits(0x425E_38E4), f32::from_bits(0x408E_38E4)),
    (f32::from_bits(0x428E_38E4), f32::from_bits(0x400E_38E4)),
];
/// The ladder's last rung, past every bound: the `f32` 2.77 (0x403147AE).
const ONCOMING_FASTEST: f32 = f32::from_bits(0x4031_47AE);
/// `[0x5B2430]`, the `f32` 8.888889 (0x410E38E4): the floor of every traffic target speed.
const MIN_TARGET_SPEED: f32 = f32::from_bits(0x410E_38E4);

/// Longitudinal rate `0x4081B0(car, v)`. The speed-dependent curve `0.25 − |v|/56`, clamped to
/// `0..0.25`, is applied **only to traffic** (`car+0x52C & 0x10`, tested at 0x4081FC); every other AI
/// car — a cop above all — starts from a flat 1.0. **This function is only the base and the
/// `car+0x1098` pursuit boost**; the rest of 0x4081B0's chain — `× car+0x10DC` (a compile-time 1.0),
/// `× 0.9` under `WEATHER` (zeroed by the race load — [`TrafficSet::weather`]), `× car+0x1028` for a cop (also a compile-time 1.0), `× 1.5` while the
/// HARD_BRAKE script action is up, and `× 0x40AEF0`'s early-race boost — is applied by each caller,
/// because what each of them has to hand differs.
/// (Read 2026-09-17 while porting the chase; `ai.md` §5.2.3 quotes only the traffic column.)
pub fn accel_rate_for(is_traffic: bool, speed: f32, boost: f32) -> f32 {
    // 0x408203…0x408212: `|v| · [0x5B25EC]` (the f32 of 1/56, 0x3C924925) and `fsubr 0.25` in the register (control word
    // 0x27F), one `fstp`; then the two bounds. The port divided by 56 and rounded twice: 2 ulp off in a spawned traffic
    // car's `car+0xD4C` (PHYS-SCEN3 night, eden4 at 994)
    let base = if is_traffic {
        ((0.25 - f64::from(speed.abs()) * f64::from(f32::from_bits(0x3C92_4925))) as f32).clamp(0.0, 0.25)
    } else {
        1.0
    };
    base * boost
}

/// The traffic column of `accel_rate_for`.
pub fn accel_rate(speed: f32) -> f32 {
    accel_rate_for(true, speed, 1.0)
}

/// `0x40AEF0` — the early-race boost `0x4081B0` multiplies a Normal-state car's accel rate by
/// (`ai.md` §5.2 rule 3, CONFIRMED from the code): more than one opponent, the game mode is not 1,
/// the first 30 s (`gGameTick < 0x780`), exactly one human, **and the human is behind this car**
/// (`human+0xAF8 < car+0xAF8`). Then `1 + (opponents − car+0x10D0)·0.2`, where `car+0x10D0` is the
/// car's ordinal among the flag-8 cars — 0 for traffic and cops, which never enter that loop
/// (0x40B3EF), so they get the full `1 + opponents·0.2`.
///
/// The factor is the x87 register's (control word 0x27F): `fild (opponents − ordinal)`, `fmul [0x5B23F4]` (the f32 of
/// 0.2), `fadd 1.0` and `ret` with no store (0x40AF41…0x40AF51), so it is returned wide; 0x4081B0 multiplies it into the
/// stored rate in the register as well ([`boosted_rate`]).
pub fn early_boost(opponents: u32, tick: u64, humans: u32, human_progress: f32, car_progress: f32, ordinal: u32) -> f64 {
    if opponents <= 1 || tick >= 0x780 || humans != 1 || !(human_progress < car_progress) {
        return 1.0;
    }
    1.0 + f64::from(opponents as i32 - ordinal as i32) * f64::from(0.2f32)
}

/// 0x4082AB…0x4082D5, the tail of 0x4081B0: the stored rate as it is when the early-race boost is exactly 1.0
/// (0x4082B2 `fcomp 1.0`, `test ah, 0x40`), else `boost · rate` left in the register for the caller, whose next rounding
/// is the store of `car+0xD54` (0x40A18F; 0x409ACE multiplies by the gear sense ±1 first) — one rounding of the wide
/// product. The port's `f32` factor 1.6 (0x3FCCCCCD) for three opponents put `car+0xD54` 1 ulp off (PHYS-SCEN3 night,
/// traffic EAS3 at 1052).
pub fn boosted_rate(rate: f32, boost: f64) -> f32 {
    if boost == 1.0 { rate } else { (boost * f64::from(rate)) as f32 }
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Reference {
    pub position: Vec3,
    pub slice: usize,
    /// laps the reference car (the player) has completed: its `car+0xAF8` is `+0x530 + frac −
    /// +0x534` (0x416310), which 0x40AEF0's early-race boost and 0x401580's script triggers compare
    /// with a traffic car's bare lap fraction
    pub laps: u32,
    /// `ref+0xEC0`
    pub speed: f32,
    /// `ref+0xEB0`
    pub dir: f32,
    /// `human+0xD86` — the player's horn button, bit 1 of `[0x5E9664]` copied by 0x4991E0
    /// (`physics.md` §8); 0x401580 reads it for the `human honk` script trigger 6 (0x401724).
    pub honking: bool,
}

/// What the script triggers of 0x401580 read of one human, when there is more than one (an
/// input-exchange race, `network.md` §11.18): its own lap count and horn. [`TrafficSet::human_views`]
/// is empty in a single-player race, where the one human is the [`Reference`].
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct HumanView {
    /// the human's `car+0xAF8` laps part (0x40E9E0's argument)
    pub laps: u32,
    /// `human+0xD86`
    pub honking: bool,
    /// `human+0x330`, for 0x407C20's "a human within 360 m" ([`TrafficSet::wrong_way_honk`])
    pub position: Vec3,
}

/// What `0x405ED0` reads of one police car (`0x5E8AC4[0 … [0x5E8ABC])`, registration order).
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct CopView {
    /// `car+8`
    pub slice: usize,
    /// `car+0xEC0`
    pub speed: f32,
    /// `!(car+0xECC & 4)` — not in purgatory (the purgatory ctor sets the bit, 0x40DF3F; its exit
    /// clears it, 0x40DFDA)
    pub in_world: bool,
    /// `AIHigh_Cop+0x58 != 0` — the cop has claimed a perp
    pub has_target: bool,
}

/// `AIHigh_Traffic` state 3's `AIState_Idle` (vtable 0x5B252C, ctor 0x40B510 + `+0xC = 1`; update
/// 0x40CAB0) — what a traffic car does while a cop is near (`traffic.md` §11, §34.4).
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum StopMode {
    /// `+0xC = 1`: stop dead where it is (`car+0xEB8 = 0`, `car+0xEB4 = car+0xED0`)
    Dead,
    /// `+0xC = 0`, `+8` = the lateral to pull over to (`0x40CB40`), in the port's frame
    PullOver(f32),
}

/// One chase target, `0x5E8B10[0 … [0x5E8AB8])` — the cars with `car+0x52C & 0x100`: the human,
/// and the opponents only under `COPS [0x657414]` (`Car_register` 0x40F336, §8). A traffic car's
/// reference `car+0xED4` is always one of them (`traffic.md` §34.5).
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct ChaseTarget {
    /// `car+0x330`
    pub position: Vec3,
    /// `car+8`
    pub slice: usize,
    /// `car+0xEC0`, signed along the route
    pub speed: f32,
    /// `car+0xEB0`
    pub dir: f32,
    /// `car+0x528` — its place in the race order `0x5E8B88[]` as the previous even tick's
    /// `0x417710` left it ([`crate::race_order::RaceOrder`]; the caller writes it)
    pub place: usize,
}

impl From<Reference> for ChaseTarget {
    /// The human as a chase target; its order key is only compared with other chase targets'.
    fn from(r: Reference) -> Self {
        Self { position: r.position, slice: r.slice, speed: r.speed, dir: r.dir, place: 0 }
    }
}

/// What the caller knows about one traffic car before it is placed.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct TrafficSpec {
    /// index into the caller's model list
    pub model: usize,
    /// the catalogue entry is a bus (`Sbus` / `Tbus` sound set): only the body differs — the original's
    /// five-times-longer purgatory delay for `car+0x50C` = "SBUS" / "TBUS" never applies (§9.1)
    pub bus: bool,
    /// `car+0x3A8/0x3AC/0x3B0`, half the model's body bounding box (`traffic.md` §21.4)
    pub half_extents: Vec3,
}

impl TrafficSpec {
    /// `RigidBody_init` 0x49B5D3 overrides the sim's mass for traffic with `9 · hx·hy·hz` in units of
    /// 128 kg — a density of 1152 kg per cubic metre of full box (`traffic.md` §21.3).
    pub fn mass(&self) -> f32 {
        9.0 * self.half_extents.x * self.half_extents.y * self.half_extents.z * 128.0
    }
}

#[derive(Debug, Clone, PartialEq)]
pub struct TrafficCar {
    /// index into the caller's model list
    pub model: usize,
    /// `car+0x08`
    pub slice: usize,
    /// `car+0x528` — this car's place in `0x5E8B88[]` as the previous even tick's `0x417710` left
    /// it ([`crate::race_order::RaceOrder`]); the caller writes it before [`TrafficSet::ai_on`]
    pub place: usize,
    /// The game tick of the last oncoming honk this car drew (0x401237's `HonkPattern(car, 2,
    /// 0x20, 8)` on the even tick's AI pass); the audio update of the odd tick that follows programs
    /// the slot's honk timer from it (`nfs_audio::ai_engine::HonkTimer`)
    pub honk_tick: Option<u64>,
    /// `car+0xAF8` — for a traffic car the **bare lap fraction** of its slice, with no lap count:
    /// 0x4169B0 (Sc64 priority 0x19, even ticks) writes `frac(car+8)` for a car without the racer
    /// bit (0x416A21…0x416AA1: the section interpolation of 0x481B70, `1 − f` under `REVERSE` and a
    /// circuit's `1.0` stored as 0), and 0 while `car+0x7F == 0` (0x416AAC). 0x406020 zeroes the
    /// traffic car's `+0x530` / `+0x534` on every update, so nothing counts laps for it. Readers:
    /// `0x40E9E0` (metres = `nSlicesLap · +0xAF8 · 6`, the §12.9 800 m gate and triggers, §23.2's
    /// 600 m `late`), 0x40AEF0 (the early-race boost) and 0x417710 (the race-order sort)
    pub progress: f32,
    /// `car+0xEB0`: +1 along the route, −1 against it (oncoming)
    pub dir: f32,
    /// `car+0xEB4`: the lane pass's lateral target from the centreline, metres. The drive copies it
    /// into the aim point's `car+0x1074` every step (0x40A470(car, 1)) and trims only that copy
    /// ([`TrafficSet::drive`]); outside a drive the two are equal
    pub lateral_target: f32,
    /// `car+0xED0`: the lateral offset the car actually has
    pub lateral: f32,
    /// `car+0xEF0`: lateral rate
    pub lateral_rate: f32,
    /// `car+0x538`, the body's half extent across the road (`0x417680`, [`crate::lanes::road_half_span`]): written by
    /// 0x417800 on even ticks and by the spawn (0x407802); the lane pass's span of this car
    pub half_span: f32,
    /// `car+0x101C` — the "the lane layout changed, keep scanning" window (§23.4)
    scan: i32,
    /// `car+0xE3C` — the `scripts.bin` runner (§30)
    pub script: ScriptRunner,
    /// the tick a human last hit this car, for the collision trigger
    pub hit_by_human_tick: u64,
    /// `car+0x418` — collisions since this car was placed. `0x406CD0` clears it on every (re)spawn,
    /// and nothing else clears it for a traffic car, which is what disables the "on its roof" exit
    /// for the rest of a car's life once it has been hit (§21.7).
    pub collisions: u32,
    /// `car+0x104C` and its timers — the gear the drive model runs in (`aidrive::Gear`)
    pub gear: aidrive::Gear,
    /// `car+0xD80`, the brake-light counter (`aidrive::brake_light`)
    pub brake_light: u8,
    /// `car+0xEC0`: speed along `dir`
    pub speed: f32,
    /// `car+0xEB8`
    pub target_speed: f32,
    /// `car+0xEEC`: per-spawn speed factor
    pub speed_factor: f32,
    /// `car+0xEE8`: purgatory countdown, in 32 Hz ticks (it steps by the AI pass's `[0x5E6654]`)
    pub respawn_ticks: i32,
    /// `AIHigh_Traffic+0xC == 0`: the car's first update has not run yet. That update (state 0,
    /// 0x406020 → 0x4060D5) builds the `AIState_Purgatory` (0x40DE10), whose ctor draws the delay
    /// (0x40DEAE) — on the race's first AI pass, tick 0, in slot order, after the race init's
    /// placements (live watch: `Rand_seed`, the 8 placement draws of every car, then the traffic's
    /// delays at tick 0)
    pub purgatory_pending: bool,
    /// `car+0x7F`: out of purgatory and being drawn
    pub active: bool,
    /// `car+0x78` — the octagonal x–z distance to the nearest racer, which 0x417190 writes from the
    /// tracker 0x49AF70 (Sc32 priority 6) only while the car is in the world (0x49AF75 bails on
    /// `car+0x7F == 0`); the car record starts zeroed. [`TrafficSet::track_racers`].
    pub racer_distance: f32,
    /// the model is a bus (its respawn is not slower: §9.1 corrected 2026-10-22)
    pub bus: bool,
    /// `car+0x1100` — 0x40F740's crash countdown (module docs), in 32 Hz ticks
    pub reset_countdown: i32,
    /// `AIHigh_Traffic` state 3 — stopped for a cop (`Some`) — against state 2, driving (`None`)
    pub stopped: Option<StopMode>,
    /// `car+0xED4`, the reference car, as an index into [`TrafficSet::chase_targets`] (0 = the
    /// human, which the purgatory ctor 0x40DE73 stores). Rebound by the purgatory's exit (0x40E00F…,
    /// the leading chase target), the spawn (0x4072D4, 0x407472) and the retire test (0x4071BF).
    pub reference: usize,
    /// `AIHigh_Traffic+0x18`: the car rolled "ignore the cop" (0x406327) and keeps driving until no
    /// cop is near (0x40633D clears it). Never reset by a respawn — it lives on the `AIHigh`.
    pub ignore_cops: bool,
    /// `car+0xDB0 != 0` — the car is alive: 1 from `Car_raceInit` (0x410BD6), 0 after an impact past
    /// 120 (`Damage` 0x4948C1), re-armed only by a reset's 0x49E220 (0x49E3E5)
    pub alive: bool,
    /// `car+0x464 == 0` — no drivable patch under `car+0x330` (the body tracker's word, 0x49AFD8),
    /// which [`TrafficSet::integrate_on`] answers from the collision grid
    pub off_surface: bool,
    /// `car+0x3A0` — the up axis along the ground normal the car is seated on
    pub cos_tilt: f32,
    /// `car+0x3C4`, the body tracker's patch normal (`Tracker::normal` 0x474420, `race-logic.md`
    /// §6) — what 0x40FB6D dots the car's up with. `None` until a body has tracked a patch; the
    /// arm then uses the slice's up (the unit tests' fallback).
    pub ground_normal: Option<Vec3>,
    /// how many times 0x40F540 put this car back on its slice (diagnostic)
    pub resets: u32,
    /// `car+0xD4C…+0xD54`, the body-frame force the AI controller wrote (0x409720 / 0x409C70:
    /// lateral, 0, forward) — `Susp_update`'s dive / roll filters read it; the drive's damped
    /// exits zero it (0x4084CE…, 0x4085FF…)
    pub accel_local: Vec3,
    /// `car+0xD40…+0xD48`, the world acceleration 0x40A1D0 derives from it (0x40A236 / 0x40A27B)
    /// — `Susp_update`'s lateral term (0x49A163); the damped exits leave it alone
    pub accel_world: Vec3,
    /// collision box half-extents and the mass derived from them (§21.3, §21.4): half the LOD-1
    /// model box of 0x445090 (`[this+0xB0][0]` for `car+0x52C & 0x10`, 0x4450CC), which holds the
    /// model origin (`nfs_game::world::car_model_box`)
    pub half_extents: Vec3,
    pub mass: f32,
    /// `car+0x330`, the body origin: `half_extents.y` (`car+0x3AC`) above the model's ground
    /// plane, the model drawn back down at [`Self::draw_origin`]
    pub position: Vec3,
    pub orientation: Mat3,
    pub velocity: Vec3,
    /// turns per second
    pub angular_velocity: Vec3,
    /// `car+0x80`, the re-orthonormalisation countdown of 0x49B8E0 (0x49BA01…0x49BA1D): every
    /// rotation step decrements it and at 0 runs 0x4A4810 and reloads 0x20. The record starts at 0
    /// and nothing on the traffic path loads it, so the first re-orthonormalisation comes on the
    /// 256th step after the first spawn (live: car 2 placed at tick 994, its rows jump at 1249) and
    /// the count runs on across respawns; the step is skipped in purgatory (`car+0x7F == 0`)
    pub orient_countdown: u8,
    /// The rows the stored world collision points were last refreshed with (0x49B9FC, before the
    /// re-orthonormalisation of the same step); `None` when they equal [`Self::orientation`].
    pub point_rows: Option<glam::Mat3>,
    /// The tracker's frame block `car+0x3B8…0x3D8` (lateral, up, forward — a slice record's `+0x28`,
    /// `+0x10`, `+0x1C` as they stand): 0x499520 copies the slice's vectors in whenever the car's patch
    /// zone changes (0x49AF70 → 0x474060 → 0x499520, [`TrafficSet::track_slices`]) and the placement
    /// does too — so between zone changes it keeps the slice of the **last change**, not the current
    /// one. `0x417800` reads it for `car+0xED0` / `car+0xEC0`.
    pub frame: [Vec3; 3],
}

impl TrafficCar {
    pub fn new(spec: TrafficSpec) -> Self {
        Self {
            gear: aidrive::Gear::default(),
            brake_light: 0,
            model: spec.model,
            half_extents: spec.half_extents,
            mass: spec.mass(),
            slice: 0,
            place: 0,
            honk_tick: None,
            progress: 0.0,
            dir: 1.0,
            lateral_target: 0.0,
            lateral: 0.0,
            lateral_rate: 0.0,
            half_span: spec.half_extents.x,
            scan: 0,
            // row 0 until [`TrafficSet::slot_personalities`] says otherwise ([`TrafficSet::ai_on`])
            script: ScriptRunner::new(0),
            hit_by_human_tick: 0,
            collisions: 0,
            speed: 0.0,
            target_speed: 0.0,
            speed_factor: 1.0,
            respawn_ticks: 1,
            purgatory_pending: true,
            active: false,
            racer_distance: 0.0,
            bus: spec.bus,
            reset_countdown: 0,
            stopped: None,
            ignore_cops: false,
            reference: 0,
            alive: true,
            off_surface: false,
            cos_tilt: 1.0,
            ground_normal: None,
            resets: 0,
            accel_local: Vec3::ZERO,
            accel_world: Vec3::ZERO,
            position: Vec3::ZERO,
            orientation: Mat3::IDENTITY,
            velocity: Vec3::ZERO,
            angular_velocity: Vec3::ZERO,
            orient_countdown: 0,
            point_rows: None,
            frame: [Vec3::ZERO; 3],
        }
    }

    /// Where the model is drawn, as for every `R3DCar`: `car+0x330 − M[1]·car+0x3AC` (slot 5
    /// 0x43A410, the draw 0x443490 at 0x4434D7) — the traffic model's box being LOD 1's.
    pub fn draw_origin(&self) -> Vec3 {
        self.position - self.orientation.row(1) * self.half_extents.y
    }

    /// The origin's height above the ground plane at rest, **along the plane normal**: the `BndP`
    /// wheel quad (model `y` = −[`RIDE_HEIGHT`]) lowered by `car+0x3AC` (0x4421BE) is what
    /// `BodyHeight` 0x49A900 measures and `Car_ground`'s resting branch drops onto the plane
    /// (`pos.y −= car+0x424`, along world `y`, `suspension-collision.md` §4.2) — so on a plane of
    /// normal `n` the origin settles `rest_height / n.y` above the plane point under it.
    pub fn rest_height(&self) -> f32 {
        RIDE_HEIGHT + self.half_extents.y
    }

    /// How the drive model of §27.2 sees this car.
    pub fn as_ai_state(&self, phys: &TrafficPhysics) -> AiCarState {
        AiCarState {
            position: self.position,
            orientation: self.orientation,
            velocity: self.velocity,
            angular_velocity: self.angular_velocity,
            slice: self.slice,
            dir: self.dir,
            // `car+0xEAC`, which `AI_resetState` 0x406D50 sets equal to `car+0xEB0` and only a
            // behaviour asking for a U-turn moves. No traffic behaviour in this port does, so it
            // stays equal and 0x409AAF's gate is always open — as it is in the original for a
            // traffic car that has not been told to turn round.
            requested_dir: self.dir,
            // `car+0x104C`, the gear the oscillator of §27.2a leaves it in
            sense: self.gear.sense,
            speed: self.speed,
            speed_est: self.speed_estimate(),
            target_speed: self.target_speed,
            lateral: self.lateral,
            lateral_target: self.lateral_target,
            aim_point: Vec3::ZERO,
            max_yaw_acc: phys.max_yaw_acc,
            max_lat_acc: phys.max_lat_acc,
        }
    }

    /// `car+0xEC4` — the octagonal magnitude of the velocity (0x40EEE5).
    pub fn speed_estimate(&self) -> f32 {
        oct_norm(self.velocity.x, self.velocity.z)
    }

    /// How the lane scorers see this car.
    pub fn as_lane_car(&self, table: &SliceTable) -> LaneCar {
        let sl = &table.slices[self.slice];
        LaneCar {
            slice: self.slice,
            lane: lane_of(sl, self.lateral),
            lane_mask: lane_span(sl, self.lateral, self.half_span),
            speed: self.speed,
            speed_est: self.speed_estimate(),
            half_len: self.half_extents.z,
            lateral: self.lateral,
            half_span: self.half_span,
            is_human: false,
            is_racer: false,
        }
    }
}

/// The original's random number generator (`Rand_seed` 0x4A4780, drawn inline at e.g. 0x4010B5):
/// a 16-bit multiplicative LCG `state = (state · 123456789) mod 2^16` whose draw is bits 8..23 of
/// the full 32-bit product. `[0x5D102C]` is the multiplier, `[0x5D1028]` the state; seeding warms it
/// up `seed mod 500` times from 0x3ADE68B1.
#[derive(Debug, Clone)]
pub struct Lcg(pub u32);

impl Lcg {
    pub const MUL: u32 = 123_456_789;

    pub fn new(seed: u32) -> Self {
        let mut state: u32 = 0x3ADE_68B1;
        for _ in 0..(seed % 500) {
            state = state.wrapping_mul(Self::MUL) & 0xFFFF;
        }
        Self(state)
    }

    /// One draw: `(state·M >> 8) & 0xFFFF`, with the state kept to 16 bits.
    #[track_caller]
    pub fn rand16(&mut self) -> u32 {
        let prod = self.0.wrapping_mul(Self::MUL);
        self.0 = prod & 0xFFFF;
        (prod >> 8) & 0xFFFF
    }

    /// `(rand16 · n) >> 16` — the original's "random below n".
    #[track_caller]
    pub fn below(&mut self, n: u32) -> u32 {
        (self.rand16() * n) >> 16
    }
}

/// **The traffic's draws are the shared word `[0x5D1028]`** (`crate::rng`), not a stream of the set's
/// own: the spawn chain 0x407820 (0x407842, 0x40301F, 0x40B380, 0x4072D3, 0x407306, 0x4074C5, 0x407545,
/// 0x4075FF, 0x407657), the purgatory delay 0x40DE10 (0x40DEAE), the lane pass 0x401060 (0x4010E7,
/// 0x4011E6) all write it inline (`imul [0x5D102C]`), interleaved with every other car's draws in the
/// tick's order — live watch on the word, `REFERENCE-2026-10-22-PA-TRAFFIC.md` part 2. *(The port drew
/// them from an `Lcg` of its own seeded with the same `RAND_SEED`.)*
#[derive(Debug, Clone, Default)]
pub enum SharedRng {
    /// The race's: the shared word.
    #[default]
    Shared,
    /// **TEST GLUE** (not in the original): a stream of the set's own, for unit tests that pin a
    /// draw sequence while other tests draw from the process-wide word in parallel threads.
    Own(Lcg),
}

impl SharedRng {
    /// One draw of the shared word (or of the test's own stream).
    #[track_caller]
    pub fn rand16(&mut self) -> u32 {
        match self {
            SharedRng::Shared => crate::rng::rand16(),
            SharedRng::Own(l) => l.rand16(),
        }
    }

    /// `(rand16 · n) >> 16`.
    #[track_caller]
    pub fn below(&mut self, n: u32) -> u32 {
        (self.rand16() * n) >> 16
    }

    /// The stream's state word (reading it draws nothing).
    pub fn word(&self) -> u32 {
        match self {
            SharedRng::Shared => crate::rng::state(),
            SharedRng::Own(l) => l.0,
        }
    }
}

/// The per-car constants the drive model needs that come from the car's `.sim` (`default.sim` for a
/// traffic car, §21.1): `car+0x1084 = grip · 9.8`, the brake force behind `car+0x1014`, and the yaw
/// clamp `car+0x1088`, which is the immediate 2.6 written by 0x406F80.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct TrafficPhysics {
    pub brake_force: f32,
    pub max_lat_acc: f32,
    pub max_yaw_acc: f32,
}

impl Default for TrafficPhysics {
    fn default() -> Self {
        Self { brake_force: 8.0, max_lat_acc: 9.8, max_yaw_acc: 2.6 }
    }
}

/// Where the body's origin sits above the surface under it while a traffic car rests on the
/// ground: the model's lowest `BndP` points, at `y = −0.001` on every traffic and police model
/// (−0.002 on `eas4`, `eas10`; `nfs-game/examples/bndp.rs`), laid on the plane (history:
/// `game-history.md` §2.2). `0x80` is the smackables' flag; the traffic's is 0x10 (`ai.md` §6), so a traffic car goes through
/// `Susp_update` 0x499A70 like any other (`suspension-collision.md` §4.2). That path rests the car
/// at the same height: upright, `BodyHeight` 0x49A900 puts `+0x424` at `½(mean + min)` of the four
/// lowest body points — the `BndP` wheel quad, sorted first by 0x49ABC0 (`car-model.md` §12) — and
/// `Car_ground` 0x49BD40's resting branch drops the body by it (`pos.y −= +0x424`), so the quad sits
/// on the plane. *(2026-09-26: with [`TrafficSet::bodies`] the car runs that `Car_ground` itself —
/// the per-wheel contacts, `Susp_update`'s pitch / roll and roughness included; this constant is
/// the ride height the body is built with and the no-body fallback's rest.)*
///
/// *(2026-09-25:)* this is the height of the **model's** ground plane; the body origin
/// `car+0x330` (`TrafficCar::position`) sits `car+0x3AC` — half the LOD-1 box, `half_extents.y` —
/// higher still, because the `BndP` loader lowered every point by it (0x4421BE) — see
/// [`TrafficCar::rest_height`].
pub const RIDE_HEIGHT: f32 = 0.001;

/// `[0x5B240C]` = 12.0, the traffic brake force before the personality's factor (0x40A9D3).
const BRAKE_TRAFFIC: f32 = 12.0;

#[derive(Debug, Clone)]
pub struct TrafficSet {
    /// `[0x5E8BF8]` — how many AI opponents are in the race, for the §5.2 rule 3 boost.
    pub opponents: u32,
    /// `RACE_TYPE == 1`, the cops race of the Fuzzyfuz code: 0x40AEF0's early-race boost is skipped
    /// (`modes.md` §3).
    pub cops_race: bool,
    /// `WEATHER` (`[0x657A24] > 0`): the longitudinal rate is scaled by 0.9 (0x40825C…0x40826E,
    /// `ai.md` §5.2.3). `[0x657A24]` is the option registry's **`WEATHER`** (id 0x1E, record
    /// 0x5D1F90) — *not* the per-track night flag `word[0x628A28]`; the port used to drive it from
    /// the night flag and slowed traffic on every night track.
    ///
    /// **Always false in a race, whatever `fe.txt` says — CONFIRMED (2026-09-26, `traffic.md`
    /// §33.4).** The race load 0x4B67B0 calls 0x414DB0 (0x4B685F), which stores 0 into
    /// `[0x657A24]` (0x414DF9) after the track load 0x468FB0's one read (0x469047, the spec-file
    /// index) and before every in-race reader: this rate, the personalities' `wipeOutFreq` index
    /// (0x407E52, loaded later by the same 0x414DB0 → 0x4068F0 → 0x407EF0) and the audio preload
    /// 0x4A88A0 (0x4A89A8). The only other writers are 0x475C80's (0x475D4D / 0x475A6D, both inside
    /// the track load). So the registry's `weather` is not read here; the field stays for the tests.
    pub weather: bool,
    pub cars: Vec<TrafficCar>,
    /// `scripts.bin`, shared by every car
    pub scripts: nfs_formats::scripts::Scripts,
    /// `trafcfg.dat`'s two gain chains
    pub cfg: nfs_formats::trafcfg::TrafficConfig,
    pub phys: TrafficPhysics,
    pub rng: SharedRng,
    /// `[0x5E7544]`: `slices[1].lanesA == 0` in the track's own frame (0x40E670) — a one-way road
    /// carries no oncoming traffic. [`crate::police::one_way_road`] reads it: on the port's reversed
    /// table of a backwards race that lanesA is `lanes_b`.
    pub one_way: bool,
    /// −1 when the race runs backwards (`REVERSE [0x657430]`).
    pub race_dir: f32,
    /// `LINEAR_TRACK [0x657494]` — point-to-point, so slice arithmetic clamps and the ends despawn.
    pub linear: bool,
    /// the racer slot of car 0: traffic comes after the humans, the opponents and the cops
    /// (0x4ECF00, `traffic.md` §17.5d) — the phase of the AI pass's gate, [`ai_pass_due`]
    pub slot_base: usize,
    /// The racer slot array's `.PERSONALITY` words (`0x65808C + 0x580·i + 0x14C`, `i` = the car's
    /// registration index): `0x407EF0` (0x408086…0x4080BD) gives every car — traffic included — the
    /// `prsonal.bin` row `slot[i].PERSONALITY % 5` and the `scripts.bin` row of the same index
    /// (`traffic.md` §23.10). The caller hands in the nine words as the launch stream leaves them (`fe.txt`'s
    /// `car[k].personality`; the front end writes the id only into tournament / mission opponent slots, 0x4EC010 /
    /// 0x4EC4AD); `NUMCARS ≤ 9` (0x4ED382…0x4ED399) keeps every registration index inside the array.
    pub slot_personalities: Vec<i32>,
    /// the spawn gate's no-spawn slice windows for this track ([`no_spawn_windows`], 0x40E0AD)
    pub no_spawn: &'static [(usize, usize)],
    /// `[0x657A30] != 0`, the option registry's **`TIME`** (id 0x21, `modes.md`) — the time of
    /// day, the night word of the track spec record (`traffic.md` §33.3): the `human honk`
    /// trigger 6 is only raised while it is 0 (0x40172E). Its only other readers pick and build
    /// that spec record (0x469041, 0x475A82), whose file `Tr00.bin` is not shipped, so the honk
    /// gate is its one effect on a race. `fe.txt`'s `time` (shipped 0), set by `open-unleashed`.
    pub time_mode: bool,
    /// One `RigidBody` per car — the car record `Car_ground` 0x49BD40 (`car+0xE20`), the
    /// placement 0x49B090 and the collision pass 0x498FF0 run on; empty until
    /// [`Self::set_bodies`] (the unit tests keep none and fall back to the slice's height).
    pub bodies: Vec<nfs_physics::vehicle::Vehicle>,
    /// `default.sim` — what `Car_loadSim` 0x49C6C0 falls back to for a car with no sim name
    /// (§21.1): the suspension constants `Car_ground` reads (`specs[0x114…0x138]`).
    pub specs: Option<nfs_physics::specs::CarSpecs>,
    /// Each car's own block: `default.sim` (§21.1) with **that car's** stock parts (0x4EE9A0 → 0x49C4C0)
    /// and the neutral sliders (0x4EED2D) folded in by 0x49CB50 — `career::fold_fresh_car`. Empty (the
    /// unit tests) or short: [`Self::specs`] stands in.
    pub car_specs: Vec<nfs_physics::specs::CarSpecs>,
    /// The police cars as `0x405ED0` sees them this AI pass (the caller fills it before
    /// [`Self::ai_on`]; the cops' own AI runs earlier in the same even tick, §17.5e). Empty — no
    /// `COPS` — and no traffic car ever stops.
    pub cops: Vec<CopView>,
    /// `0x5E8B10[]` this AI pass, in registration order: the human first, then — under `COPS` only
    /// — the opponents. Empty (the unit tests): the `Reference` passed to [`Self::ai_on`] is the one.
    pub chase_targets: Vec<ChaseTarget>,
    /// `car+0x330` of each car the caller passes as `others` to [`Self::ai_on`], in the same order —
    /// for `0x40E860`'s fine step inside ±12 m (`lanes::gap_fine`). Shorter than `others` (the unit
    /// tests): the missing ones use the slice gap alone.
    pub other_positions: Vec<Vec3>,
    /// `car+0x330` of the racers `0x5E8E2C[]` (the human, then the opponents) at this AI pass, for the
    /// `car+0x78` a retiring car's parking placement measures ([`Self::park_at`]). Empty (the unit tests): no
    /// measurement.
    pub racer_positions: Vec<Vec3>,
    /// `car+0x528` of each car the caller passes as `others`, in the same order — the place
    /// `0x5E8B88[]` gave it at the end of the previous even tick ([`crate::race_order::RaceOrder`]).
    /// Shorter than `others` (the unit tests): the lane pass sorts the cars itself instead.
    pub other_places: Vec<usize>,
    /// `0x5E8BAC[]`, the second race-order array, as indices into the key list [`Self::overtakes`]
    /// takes (registration order: the human, the opponents, the cops, the traffic)
    pub overtake_order: Vec<usize>,
    /// `car+0x550` per car of that list — the car it last swapped places with
    pub swap_partner: Vec<Option<usize>>,
    /// `car+0x554` per car — the game tick of its last swap
    pub swap_tick: Vec<Option<u64>>,
    /// where this set's car 0 sits in that list
    pub overtake_base: usize,
    /// the humans of the caller's `others` list, in the same order (empty: the [`Reference`] is the one
    /// human) — 0x401580's triggers read `0x40E9E0(human)` and `human+0xD86` of **each** human it walks
    pub human_views: Vec<HumanView>,
    /// the lane pass's lists, refilled for every car of [`Self::ai_on`] (no per-car allocation)
    lane_ctx: LanePassCtx,
    /// `[0x5E6674]`, the global the lane passes share: 0x401F20 (find the blockers) writes the
    /// current lane's hard cap there (`car+0xEB8`, or the current-lane blocker's `gap·k + EC0`,
    /// 0x401F5B / 0x40212B) and nothing clears it but the race start (0x4069E0 → 0x406A8B, from
    /// 0x414F1C) — so the next car's oncoming-honk gate (0x4011A7) reads the cap of whichever car
    /// passed last. Live: car 2 (oncoming, `EB8 = −14.85`) drew its honk every 16 ticks while car 1's
    /// pass ran just before its own, and stopped once car 1 had gone to purgatory (tick 1274).
    /// The cops' lane pass writes it too (`police.rs`, the same 0x401F20): the race hands the value
    /// across with [`crate::police::Police::lane_cap`] around each set's AI pass (cops come first in
    /// the registration order, the traffic after them).
    pub lane_cap: f32,
    /// What the race-init placement ([`Self::place_at_race_init`]) needs and the grid stage knows:
    /// the start slice, the racers `[0x5E8AE8]`, the grid rule and each car's slot `.STARTINGPOS`.
    pub grid_init: Option<crate::race::GridInit>,
}

/// The spawn gate `0x40E060`'s track windows (0x40E0AD…0x40E134): `TRACK_NAME [0x657444]`'s first
/// four bytes, `| 0x20202020`, compared with `"cany"` (0x796E6163) and `"indu"` (0x75646E69); on
/// those tracks no traffic car is placed while the reference car's slice (`word [car+0xED4] + 8`)
/// lies in one of these inclusive ranges — `cmp / jl / cmp / jle` on the signed slice. Every other
/// track has none. (The windows sit on the tracks' tunnels, `traffic.md` §3 — HIGH.)
pub fn no_spawn_windows(track: &str) -> &'static [(usize, usize)] {
    const CANYON: [(usize, usize); 2] = [(0x6B1, 0x6EA), (0x732, 0x756)];
    const INDUSTRIAL: [(usize, usize); 4] = [(0x676, 0x725), (0x8DF, 0x902), (0x938, 0x96B), (0x99D, 0x9CE)];
    // the dword read takes whatever follows a shorter name, the string's NUL included; `| 0x20`
    // turns a NUL into a space, which matches neither key
    let mut key = [0u8; 4];
    for (k, b) in key.iter_mut().zip(track.bytes()) {
        *k = b;
    }
    match key.map(|b| b | 0x20) {
        [b'c', b'a', b'n', b'y'] => &CANYON,
        [b'i', b'n', b'd', b'u'] => &INDUSTRIAL,
        _ => &[],
    }
}

impl TrafficSet {
    /// `models` = one entry per traffic car the race was set up with.
    pub fn new(models: &[TrafficSpec], table: &SliceTable, race_dir: f32, linear: bool, seed: u32) -> Self {
        // `[0x5E7544]` (0x40E670): the original's slice 1 lanesA, the same flag in either direction.
        // (history: `game-history.md` §2.3)
        let one_way = crate::police::one_way_road(table);
        // (the shared word is seeded by the race start's `Rand_seed`; `seed` is not a stream any more)
        let _ = seed;
        // TEST GLUE: this crate's unit tests run in parallel threads and would race on the one shared
        // word, so under `cfg(test)` a set starts on its own stream seeded with `seed`; every build
        // that plays the game uses the shared word.
        #[cfg(test)]
        let rng = SharedRng::Own(Lcg::new(seed));
        #[cfg(not(test))]
        let rng = SharedRng::Shared;
        // no draw here: the purgatory's delay is drawn by the first `AIHigh_Traffic::update` (tick 0's
        // AI pass, state 0 → 0x40DE10, [`TrafficCar::purgatory_pending`])
        let cars = models.iter().map(|&spec| TrafficCar::new(spec)).collect();
        Self { cars, opponents: 0, cops_race: false, weather: false, scripts: nfs_formats::scripts::Scripts::default(), rng, one_way, race_dir, linear, cfg: nfs_formats::trafcfg::TrafficConfig::default(), phys: TrafficPhysics::default(), slot_base: 0, slot_personalities: Vec::new(), no_spawn: &[], time_mode: false, bodies: Vec::new(), specs: None, car_specs: Vec::new(), cops: Vec::new(), chase_targets: Vec::new(), other_positions: Vec::new(), racer_positions: Vec::new(), other_places: Vec::new(), overtake_order: Vec::new(), swap_partner: Vec::new(), swap_tick: Vec::new(), overtake_base: 0, human_views: Vec::new(), lane_ctx: LanePassCtx::default(), lane_cap: 0.0, grid_init: None }
    }

    /// The cars' bodies: `RigidBody_init` 0x49B510 for each traffic car, with `default.sim`'s
    /// constants, the model's `BndP` points less `car+0x3AC` (`points[model]`,
    /// `nfs_game::world::car_body`) and the LOD-1 half box (`TrafficSpec::half_extents`, 0x445090).
    /// `car+0x52C` bit 4 (`is_traffic`) is what `Damage_byNormal` checks before the roof zone; an
    /// AI car's human-only arms are off.
    pub fn set_bodies(&mut self, specs: &nfs_physics::specs::CarSpecs, points: &[Vec<Vec3>]) {
        self.set_bodies_each(&[], specs, points);
    }

    /// [`Self::set_bodies`] with a block per car (`per_car[i]`, else `specs`): 0x49CB50 folds each
    /// traffic car's own stock parts and the neutral sliders into its own block.
    pub fn set_bodies_each(&mut self, per_car: &[nfs_physics::specs::CarSpecs], specs: &nfs_physics::specs::CarSpecs, points: &[Vec<Vec3>]) {
        self.car_specs = per_car.to_vec();
        self.bodies = self
            .cars
            .iter()
            .enumerate()
            .map(|(i, c)| {
                let specs = per_car.get(i).unwrap_or(specs);
                let mut v = nfs_physics::vehicle::Vehicle::new(Vec3::ZERO, Mat3::IDENTITY, specs, c.half_extents.x, RIDE_HEIGHT);
                v.ai_driven = true;
                v.is_traffic = true;
                v.body_lift = 0.0;
                // `RigidBody_init` 0x49B510: `car+0x84 = 1.0`. Only the racers' `LoadTransfer`
                // 0x4A1900 (inside `Car_simulate`, which a traffic car never runs — `traffic.md`
                // §21.5) puts 1.16 there. (history: `game-history.md` §2.4)
                v.gravity_scale = 1.0;
                v.set_car_body(points.get(c.model).cloned().unwrap_or_default(), c.half_extents);
                v.position = c.position;
                v
            })
            .collect();
        self.specs = Some(specs.clone());
    }

    /// The kinematic record into car `i`'s body before the physics reads it: `car+0x330`,
    /// `+0x364`, `+0x33C`, `+0x388`, the body-frame velocity `car+0xD58…` (0x40A1D0 → 0x49F0C0),
    /// the AI's force `car+0xD4C…` and acceleration `car+0xD40`, the crash countdown `car+0x1100`
    /// and the alive flag `car+0xDB0`.
    pub fn sync_in(&mut self, i: usize) {
        let (Some(c), Some(b)) = (self.cars.get(i), self.bodies.get_mut(i)) else { return };
        Self::sync_in_one(c, b);
    }

    fn sync_in_one(c: &TrafficCar, b: &mut nfs_physics::vehicle::Vehicle) {
        b.position = c.position;
        b.orientation = c.orientation;
        b.point_rows = c.point_rows;
        b.velocity = c.velocity;
        b.angular_velocity = c.angular_velocity;
        b.v_local = c.orientation * c.velocity;
        b.accel_local = c.accel_local;
        b.accel_world = c.accel_world;
        b.half_extents = c.half_extents;
        b.reset_countdown = c.reset_countdown;
        b.engine_alive = c.alive as u32;
    }

    /// …and back out after it (the ground contact, a placement, the collision pass): the pose and
    /// velocities, `car+0x1100`, `car+0xDB0`, `car+0x3A0` (the up axis along the ground normal)
    /// and `car+0x464` (the body tracker's patch nibble — 0 off the surface).
    pub fn sync_out(&mut self, i: usize) {
        let (Some(c), Some(b)) = (self.cars.get_mut(i), self.bodies.get(i)) else { return };
        Self::sync_out_one(c, b);
    }

    fn sync_out_one(c: &mut TrafficCar, b: &nfs_physics::vehicle::Vehicle) {
        c.position = b.position;
        c.orientation = b.orientation;
        c.velocity = b.velocity;
        c.angular_velocity = b.angular_velocity;
        c.reset_countdown = b.reset_countdown;
        c.alive = b.engine_alive != 0;
        c.cos_tilt = b.cos_tilt;
        c.off_surface = b.tracker.word & 0xF == 0;
        if b.tracker.normal != Vec3::ZERO {
            c.ground_normal = Some(b.tracker.normal);
        }
    }

    /// Each car's `Car_ground` 0x49BD40 (`car+0xE20`, Sc32 priority 0x1E — after its drive):
    /// `Vehicle::ai_ground_step` — `Susp_update` 0x499A70 on the four wheel trackers, the pitch /
    /// roll rates, `BodyHeight`, then the resting branch — thinned by the ground gate's LOD rows
    /// (`nfs_physics::vehicle::ground_due`, `car+0x78` = [`TrafficCar::racer_distance`], the slot's
    /// phase). With no bodies (the unit tests) nothing runs; [`Self::integrate_on`] then holds the
    /// slice's height.
    pub fn ground(&mut self, grid: &nfs_physics::collision::TriangleGrid, tick: u64) {
        // split borrows: the specs are read in place, nothing is cloned per tick
        let Self { cars, bodies, specs, car_specs, slot_base, .. } = self;
        let Some(default_specs) = specs.as_ref() else { return };
        for i in 0..cars.len().min(bodies.len()) {
            if !cars[i].active {
                continue;
            }
            let specs = car_specs.get(i).unwrap_or(default_specs);
            let b = &mut bodies[i];
            Self::sync_in_one(&cars[i], b);
            let slot = *slot_base + i;
            b.tracker.track(grid, b.position);
            if let Some((rate_hz, n_ticks)) = nfs_physics::vehicle::ground_due(cars[i].racer_distance, false, tick, slot) {
                b.ai_ground_step(grid, specs, rate_hz, n_ticks, false);
                tracing::trace!(car = i, tick, patch = b.tracker.word & 0xF, cos_tilt = b.cos_tilt, air = b.airborne_count, h424 = b.body_height, y = b.position.y, "traffic ground");
            }
            // the call's tail refreshed the stored points with the rows it ran on
            cars[i].point_rows = None;
            Self::sync_out_one(&mut cars[i], b);
        }
    }

    /// `Cars_resetAll` 0x4110A0 for the traffic slots (registered after the racers): `Car_reset`
    /// 0x410730 places each car with `Grid_slot` 0x410580 → `Car_placeAtSlice` 0x49B090 like a
    /// racer, on its own body — the two `Susp_update`s draw their `Roughness` from the shared word
    /// wherever the wheels stand on a surface that draws (an on-road slot: all 8). `startingpos` is
    /// each car's slot `.STARTINGPOS` word (`0x658200 + 0x580·slot`; 1 = pole, 0 = what a slot
    /// 0x4ECF00 never wrote holds), `n` the racers `[0x5E8AE8]`, `start` the grid's start slice. The
    /// pose is thrown away by the first AI pass (the purgatory park, 0x40DE10) and the respawn
    /// (0x49E220), so only the draws and the wheels' state survive.
    pub fn place_at_race_init(&mut self, table: &SliceTable, grid: &nfs_physics::collision::TriangleGrid, init: &crate::race::GridInit, tick: u64) {
        let crate::race::GridInit { start, n, ref rule, ref startingpos } = *init;
        for i in 0..self.cars.len().min(self.bodies.len()) {
            let g = startingpos.get(i).copied().unwrap_or(0);
            let (slice, off) = crate::race::grid_slot_by(table, start, (g - 1) as u32, n, rule, |s, d| self.add_slices(table, s, d));
            let Some(specs) = self.car_specs.get(i).or(self.specs.as_ref()) else { continue };
            Self::sync_in_one(&self.cars[i], &mut self.bodies[i]);
            let b = &mut self.bodies[i];
            // the placement's `Susp_update`s read `[0x606AC4]` (< 2: the compression block is skipped,
            // 0x499D15); the traffic bodies keep their own counter afterwards, as before
            let held = std::mem::replace(&mut b.game_tick, tick);
            b.place_at_slice(grid, specs, table.frame(slice, false), off, false, false);
            // `Car_reset`'s wheel clear after its placement (0x410B29…0x410C21)
            b.clear_wheels();
            b.game_tick = held;
            Self::sync_out_one(&mut self.cars[i], &self.bodies[i]);
        }
    }

    /// Set the track the race runs on, for the spawn gate's windows ([`no_spawn_windows`]).
    pub fn set_track(&mut self, name: &str) {
        self.no_spawn = no_spawn_windows(name);
    }

    pub fn active_count(&self) -> usize {
        self.cars.iter().filter(|c| c.active).count()
    }

    /// Slice arithmetic, `addSlices` 0x4817D0 (`link = −1`) on the junction graph
    /// ([`SliceTable::add_graph`]): walking off a segment's end follows the node's last link in the
    /// walk's direction, a dead end with no node clamps to the segment's edge, and a node with no
    /// such link **returns the slice it was given** (0x481898 / 0x4818A6) — which is what sends the
    /// spawn of 0x407561 to slice 2 (`cmp eax, edi; jne; mov eax, 2`, 0x407566…0x40756A) behind an
    /// alps start (live: car 1 respawned on slice 2 at tick 1292; the port's route clamp had put it on
    /// slice 0). Without a graph (the unit tests): wrapping on a circuit, clamped on a linear track.
    fn add_slices(&self, table: &SliceTable, slice: usize, delta: i32) -> usize {
        add_slices_on(table, self.linear, slice, delta)
    }

    /// One 32 Hz tick: the AI pass ([`TrafficSet::ai`]) and then the drive ([`TrafficSet::drive`]),
    /// back to back — the unit tests' entry. The race runs the two halves apart, the AI with every
    /// other car's before any car's Sc32 step, as `GameTick` 0x414FF0 does (`traffic.md` §17.5d).
    pub fn update(&mut self, table: &SliceTable, tick: u64, reference: Reference, others: &[LaneCar]) {
        self.ai(table, tick, reference, others);
        self.drive(table, tick, reference, None, &[]);
    }

    /// [`Self::ai_on`] without a collision grid — a spawn then stands the car on the slice's own
    /// plane (the unit tests).
    pub fn ai(&mut self, table: &SliceTable, tick: u64, reference: Reference, others: &[LaneCar]) {
        self.ai_on(table, tick, reference, others, None)
    }

    pub fn track_racers(&mut self, racers: &[Vec3]) {
        for c in self.cars.iter_mut().filter(|c| c.active) {
            c.racer_distance = racers.iter().map(|&r| oct_distance(c.position, r)).fold(1000.0, f32::min);
        }
    }

    /// The drive half of a tick: `0x408360`, a traffic car's `car+0xE1C` on the Sc32 list at
    /// priority 0x1E (`traffic.md` §14.1, §21.5), which runs after the whole AI pass. It reads
    /// the targets [`TrafficSet::ai`] wrote and writes the velocities the 64 Hz integrators move.
    /// `grid` and `occupied` (the racers', the cops' and the smackables' slices) serve the 0x408750 net's reset
    /// ([`TrafficSet::reset_to_slice`]) at the end of a driven step (0x4086E6).
    pub fn drive(&mut self, table: &SliceTable, tick: u64, reference: Reference, grid: Option<&nfs_physics::collision::TriangleGrid>, occupied: &[usize]) {
        for i in 0..self.cars.len() {
            // a car placed by this tick's AI pass is driven too: 0x408360 only asks for
            // `car+0x7F` (0x408442), which the new `AIState_Normal`'s ctor set (0x40B605)
            if !self.cars[i].active {
                continue;
            }
            let sl = table.slices[self.cars[i].slice];
            // `0x4081B0`'s SPEED_BURST branch multiplies the rate by 1.5 (mask 4, not HARD_BRAKE)
            let burst = if self.cars[i].script.query(nfs_formats::scripts::mask::SPEED_BURST).is_some() { 1.5 } else { 1.0 };
            let max_lat_acc = self.car_specs.get(i).or(self.specs.as_ref()).map(|s| s.grip * 9.8);
            let brake_force = self.brake_force(i);
            let c = &mut self.cars[i];

            // §14.3's row-1 gate at the top of the drive 0x408360 (0x408394): 32 Hz while the car
            // is within 160 m of the nearest racer (`car+0x78`, which the tracker 0x49AF70 wrote at
            // Sc32 priority 6 this tick), 16 Hz with twice the timestep beyond, staggered by the
            // slot; in between the car keeps its last velocity. The AI pass has its own gate
            // (row 0, [`ai_pass_due`]).
            let Some((ai_dt, n_ticks)) = drive_due(c.racer_distance, false, tick, self.slot_base + i) else { continue };

            // §21.7's exits, taken before `0x408360` drives at all: a car lying on its side that has
            // never been hit, or one whose target speed is zero, is only damped — `vel *= k`,
            // `ω.y *= 0.98` — and does not steer. The damaged-out and player exits cannot fire for
            // traffic (§21.7).
            let up_y = c.orientation.row(1).y;
            let damp = if c.collisions == 0 && up_y < LYING_UP_Y {
                Some(LYING_DAMP)
            } else if c.target_speed == 0.0 {
                Some(LYING_DAMP)
            } else {
                None
            };
            if let Some(k) = damp {
                // 0x4084CE… / 0x4085FF…: the AI's force `car+0xD4C…` is zeroed on the way out
                c.accel_local = Vec3::ZERO;
                c.velocity *= k;
                c.angular_velocity.y *= 0.98;
                continue;
            }

            // §27.2: the drive model. The kinematic `0x408840` of §14.5 is dead code — `car+0x7E` is
            // never non-zero — so the car is a point mass with a yaw degree of freedom driven by two
            // P-cascades whose gains come from `trafcfg.dat`.
            // §27.2a: `AI_drive` runs the reverse trim, then asks whether the car is in trouble
            // and, if it is, flips the gear every 32 ticks. An upright car that is still inside the
            // slice's lane extent never enters this at all.
            let lane = lane_of(&sl, c.lateral);
            // `0x40A470(car, 1)` (0x40842C) copies the lane target `car+0xEB4` (the port's
            // `lateral_target`) into the one the aim point follows, `car+0x1074`, on every drive;
            // 0x408E30 then clamps `car+0xEB8` and zeroes `car+0x1074` — not `car+0xEB4` — while
            // reversing, so the lane pass's target is back on the next drive (the port overwrote
            // the lane target until 2026-10-22)
            let (trim_speed, mut aim_lateral) = aidrive::reverse_trim(&mut c.gear, tick as i64, c.lateral, c.lateral_target, c.lateral_rate, c.target_speed);
            c.target_speed = trim_speed;
            // 0x408665…0x40868A: `(int)car+0xEB0 · car+0xEC0 < 0` — moving against its own direction —
            // with the gear not reversed: `car+0x1074 = 0`, the aim on the centre line
            if c.dir * c.speed < 0.0 && c.gear.sense >= 0.0 {
                aim_lateral = 0.0;
            }
            // `car+0x1080` steps by `[0x5E6D78]` (0x40A5E7), the 32 Hz ticks this drive step covers
            if aidrive::in_trouble(&mut c.gear, lane, sl.lanes_a as i32, sl.lanes_b as i32, up_y, n_ticks) {
                aidrive::toggle_gear(&mut c.gear, tick as i64, c.speed, aidrive::GEAR_PERIOD);
            }
            let mut st = c.as_ai_state(&self.phys);
            // `car+0x1084 = carSpecs[0xF4] · 9.8` (`[0x5B25BC]`), written by 0x406EF0 (0x406F6F…
            // 0x406FA2) from the car's own sim block — the in-control lateral clamp (0x409C70) and
            // the out-of-control one (0x40996A…0x4099A2); the phys default only without a block
            st.lateral_target = aim_lateral;
            if let Some(m) = max_lat_acc {
                st.max_lat_acc = m;
            }
            let aim = aidrive::aim_direction(table, &self.cfg, &st);
            let err = aidrive::heading_error(&st, aim);
            let road = aidrive::lane_extent(&sl);
            // 0x40AF24: `human+0xAF8` (laps counted) against this car's bare lap fraction
            let boost = if self.cops_race { 1.0 } else { early_boost(self.opponents, tick, 1, reference.laps as f32 + table.frac(reference.slice), c.progress, 0) };
            // 0x4081B0's order: the base, `× 0.9` under `WEATHER` (0x408268, stored), `× 1.5` for SPEED_BURST (0x40829B,
            // stored), then the wide early-race boost (0x4082C2)
            let rate = boosted_rate(accel_rate(st.speed) * if self.weather { 0.9 } else { 1.0 } * burst, boost);
            let bend = aidrive::road_bend(table, c.slice, c.dir);
            let cmd = if aidrive::out_of_control(&st, &self.cfg.out_of_control, err, road, bend) {
                aidrive::out_of_control_command(&st, &self.cfg.out_of_control, err, rate, brake_force)
            } else {
                // `grip` is the post-collision ramp, 1.0 for an undamaged car
                let grip = aidrive::grip_factor(&st);
                aidrive::in_control_command(&st, &self.cfg.in_control, err, aim, grip, 1.0, rate, brake_force)
            };
            tracing::trace!(car = i, err, ooc = aidrive::out_of_control(&st, &self.cfg.out_of_control, err, road, bend), lat = st.lateral, lat_t = st.lateral_target, speed = st.speed, yaw = st.angular_velocity.y, cmd_lat = cmd.lateral, cmd_yaw = cmd.yaw, aim = ?aim, v = ?st.velocity, maxlat = st.max_lat_acc, "traffic drive");
            aidrive::integrate(&mut st, &cmd, ai_dt);
            // `[0x5E6D78]`: the 32 Hz ticks this drive step covers (0x409AC8 / 0x409B65 in
            // 0x409720, 0x40A0BC / 0x40A124 in 0x409C70)
            c.brake_light = aidrive::brake_light(c.brake_light, cmd.braking, n_ticks as u8);
            c.velocity = st.velocity;
            c.angular_velocity = st.angular_velocity;
            // the controller's `car+0xD4C…` (lateral, 0, forward; 0x40A18F / 0x40A1B9) and
            // 0x40A1D0's `car+0xD40…` = that force in the world (0x40A236 / 0x40A27B)
            c.accel_local = Vec3::new(cmd.lateral, 0.0, cmd.forward);
            // (0x40A20F…0x40A258: three dots 0x532910 of `car+0xD4C` with the transposed rows, one `fstp` each)
            c.accel_world = nfs_physics::x87::dot_cols_x87(c.accel_local, c.orientation);
            c.lateral_rate = c.velocity.dot(sl.lateral.normalize_or_zero());
            // 0x408750 at the end of the driven step (0x4086E6): `0x40F540(car, 1, 0)` — the two
            // damping exits above return before it (0x408529)
            if self.is_out_of_bounds(i, table) {
                tracing::debug!(car = i, vel = ?self.cars[i].velocity, lateral = self.cars[i].lateral, "traffic insane: 0x408750 reset");
                self.reset_to_slice(i, table, grid, occupied, 1);
            }
        }
    }

    /// The post-impact pass, `Car_postImpact` 0x410280 → 0x40F740 at Sc32 priority 0x32 for a
    /// traffic car (module docs): the crash countdown 0x40FB13…0x40FB6A and its arm 0x40FB6D…0x40FBA2.
    /// The countdown runs on the impact `Damage` armed it with (the port's traffic body carries that
    /// into [`TrafficCar::reset_countdown`] and [`TrafficCar::alive`] after the collision pass) and
    /// on the roof / off-surface arm here. A car in purgatory is skipped: the purgatory's update
    /// clears the countdown ([`Self::purgatory_countdown`]) faster than it can run out.
    pub fn post_impact(&mut self, table: &SliceTable, grid: Option<&nfs_physics::collision::TriangleGrid>, occupied: &[usize]) {
        for i in 0..self.cars.len() {
            if !self.cars[i].active {
                continue;
            }
            let c = &mut self.cars[i];
            let mut reset = false;
            if c.reset_countdown > 0 {
                c.reset_countdown -= 1;
                if c.off_surface {
                    c.reset_countdown -= 8;
                }
                if c.cos_tilt > 0.75 && c.alive {
                    c.reset_countdown = 0;
                } else if c.reset_countdown <= 0 {
                    reset = true;
                }
            }
            if reset {
                tracing::debug!(car = i, alive = self.cars[i].alive, off_surface = self.cars[i].off_surface, tilt = self.cars[i].cos_tilt, "traffic crash countdown: 0x40F540 reset");
                self.reset_to_slice(i, table, grid, occupied, 0);
            }
            // 0x40FB6D: `car+0x370 · car+0x3C4 < 0.1` or off the surface, read after the reset.
            // `car+0x3C4` is the body tracker's patch normal, not the slice's up (audit 2026-09-26,
            // `traffic.md` §34.13); the slice's up only without a body
            let c = &mut self.cars[i];
            if c.reset_countdown <= 0 {
                let normal = c.ground_normal.unwrap_or_else(|| table.slices[c.slice].up.normalize_or_zero());
                if c.orientation.row(1).dot(normal) < 0.1 || c.off_surface {
                    c.reset_countdown = 0xC0;
                }
            }
        }
    }

    /// The shared 64 Hz integrators (`0x49B7A0` position, `0x49B8E0` orientation) plus the
    /// slice/lateral tracking of `0x49AF70`.
    pub fn integrate(&mut self, table: &SliceTable, dt: f32) {
        self.integrate_on(table, dt, None)
    }

    /// The same step with the track's collision grid. The ground contact itself is
    /// [`Self::ground`] (`Car_ground` 0x49BD40 on the car's body, Sc32); here the shared 64 Hz
    /// integrators move the record — `0x49B7A0` the position, `0x49B8E0` the orientation by the
    /// whole `ω/64` (`nfs_physics::vehicle::orientation_step`) — and `0x49AF70` re-finds the slice.
    /// Without bodies (the unit tests) the car is held at the slice's height and yawed about the
    /// world up — a port fallback with no original counterpart.
    pub fn integrate_on(&mut self, table: &SliceTable, dt: f32, ground: Option<&nfs_physics::collision::TriangleGrid>) {
        self.integrate_tick(table, dt, ground, None)
    }

    /// [`Self::integrate_on`] with the 64 Hz game tick: `car+0xAF8` is written by `car+0xE18` =
    /// 0x4169B0 (Sc64 priority 0x19, even ticks, `traffic.md` §17.5d) **before** the integrators
    /// (priority 0x1E) move the car, from the slice the tracker found last tick — so the lap
    /// fraction the readers see (0x40E9E0's metres, the boost, the order sort) trails the move by
    /// up to two ticks. Without a tick (the unit tests) it is written every call, after the move,
    /// as the port did until 2026-09-26.
    pub fn integrate_tick(&mut self, table: &SliceTable, dt: f32, ground: Option<&nfs_physics::collision::TriangleGrid>, tick: Option<u64>) {
        let bodied = !self.bodies.is_empty() && ground.is_some();
        for (i, c) in self.cars.iter_mut().enumerate().filter(|(_, c)| c.active) {
            if let Some(t) = tick
                && t % 2 == 0
            {
                c.progress = table.frac(c.slice);
            }
            // `0x417800` (after the Sc32 list of an even tick, ahead of the Sc64 integrators):
            // `car+0xED0` = the frame's lateral · (position − the current slice's centre) and
            // `car+0xEC0` = the velocity · the frame's forward (0x4178A0, 0x4178BE…0x4178E6) —
            // the frame block of the last zone change, raw, and only on even ticks
            if let Some(t) = tick
                && t % 2 == 0
                && c.frame != [Vec3::ZERO; 3]
            {
                (c.lateral, c.speed, c.half_span) = crate::lanes::road_frame_refresh(&c.frame, table.slices[c.slice].centre, c.position, c.velocity, c.orientation, c.half_extents);
            }
            c.position += c.velocity * dt;
            // 0x49B7A0 moves the four contacts `wheel+0x40` by the same `vel/64` as the body
            // (0x49B7F5…0x49B84C; every car but a smackable) — what the skid marks read after it
            if bodied && let Some(b) = self.bodies.get_mut(i) {
                for w in &mut b.wheels {
                    w.world_pos += c.velocity * dt;
                }
            }
            if bodied {
                c.orientation = nfs_physics::vehicle::orientation_step(c.orientation, c.angular_velocity * dt);
                // 0x49B9FC refreshes the stored points with these rows, ahead of 0x4A4810
                c.point_rows = None;
                // 0x49BA01…0x49BA1D: `--car+0x80`, at 0 `0x4A4810(car+0x364)` and `car+0x80 = 0x20`
                c.orient_countdown = c.orient_countdown.wrapping_sub(1);
                if c.orient_countdown == 0 {
                    c.point_rows = Some(c.orientation);
                    c.orientation = nfs_physics::vehicle::renormalise_matrix(c.orientation);
                    c.orient_countdown = 0x20;
                }
            } else {
                // yaw about the world up, the angular velocity being in turns per second
                let yaw = c.angular_velocity.y * dt * std::f32::consts::TAU;
                if yaw != 0.0 {
                    // PORT-DEVIATION D1 (RE/notes/PORT-DEVIATIONS.md): portable rotation, not glam/std; original RotY 0x532600 (x87).
                    c.orientation = (nfs_math::portable::mat3_rotation_y(yaw) * c.orientation.transpose()).transpose();
                }
            }
            // `car+8` is re-found by the tracker 0x49AF70 only (Sc32 priority 6, even ticks,
            // [`Self::track_slices`]), not by the 64 Hz integrators; without a tick (the unit tests'
            // stand-alone stepping) it follows every step as before
            if tick.is_none() {
                c.slice = table.find_slice(c.position, c.slice);
            }
            // `car+0xAF8`, 0x4169B0's traffic arm: the bare lap fraction of the slice. The port's
            // `frac` is the slice's place on the lap route of the (already reversed) table, as for
            // the racers — on even ticks before the move (above); every call after it only without
            // a tick
            if tick.is_none() {
                c.progress = table.frac(c.slice);
            }
            let sl = &table.slices[c.slice];
            if tick.is_none() {
                // without a game tick (the unit tests) the measures follow every step, on the slice
                let lat_axis = sl.lateral.normalize_or_zero();
                c.lateral = (c.position - sl.centre).dot(lat_axis);
                c.speed = c.velocity.dot(sl.forward.normalize_or_zero());
            }
            if bodied {
                continue;
            }
            c.position.y = sl.centre.y + c.rest_height();
            c.cos_tilt = c.orientation.row(1).y;
            // `car+0x464 = car+0x2C & 0xF` (0x49AFD8): the body tracker's patch word at `car+0x330`
            // — `findPatch` 0x473240, the drivable patch whose plan contains the point. Without a
            // grid nothing can say, and the car is taken as on the surface.
            c.off_surface = ground.is_some_and(|g| g.find_patch(c.position) & 0xF == 0);
            c.velocity.y = 0.0;
        }
    }
}

/// `0x40E9E0(car)`: `nSlicesLap · car+0xAF8 · 6.0` metres (`[0x628BC0]+4`, `[0x5B2460]`).
pub fn metres(table: &SliceTable, progress: f32) -> f32 {
    table.lap_len as f32 * progress * 6.0
}

/// Slice-local axes for a car travelling in `dir`: (forward, lateral, up).
fn axes(sl: &crate::race::Slice, dir: f32) -> (Vec3, Vec3, Vec3) {
    let fwd = (sl.forward * dir).normalize_or_zero();
    (fwd, sl.lateral.normalize_or_zero(), sl.up.normalize_or_zero())
}

/// Row-major rotation with the car's forward along `fwd` and its up as close to `up` as possible.
fn heading(fwd: Vec3, up: Vec3) -> Mat3 {
    let right = up.cross(fwd).normalize_or_zero();
    let up = fwd.cross(right).normalize_or_zero();
    Mat3::from_cols(right, up, fwd).transpose()
}

#[cfg(test)]
mod tests;
