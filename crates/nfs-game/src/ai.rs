//! Opponent driver reconstructed from `AIState_Racing` (`RE/notes/ai.md` §3, CONFIRMED unless noted):
//! target speed from the summed heading deviation over a speed-dependent lookahead (`.ais` tables),
//! throttle from `ratio·vTarget` and the brake from the rpm error (0x40C02F…0x40C10A), steering toward the mean
//! of four racing-line points ahead.
//!
//! The junction branch choice of `race-logic.md` §10.4 is in: once per junction the lookahead reaches,
//! the car draws from the original's single global stream and picks a link, which every road preview
//! then follows (the tracker's `preferredSection` is passed on to `RaceProgress::update_tracked`).
//! Avoidance (§3.2) follows the notes for the two cars directly after this one in race order, and
//! the finish states (2 finished, 3 knocked out) are 0x40C5EE's.
//!
//! Re-read against 0x40CA20 / 0x40B650 / 0x40BFE0 instruction by instruction on 2026-09-26
//! (`ai.md` "audit 2026-09-26"). Known gaps: the draws `Car_simulate` takes inside the physics crate
//! other than the misfire and start-gear rolls use the vehicle's own stream; the race order is
//! sorted this tick rather than at the end of the previous even tick (ties in registration order).

use crate::race::{RaceProgress, SliceTable};
use crate::track_id::{FamilyKey, TrackId};
use glam::Vec3;
use nfs_formats::ais::{AiCarData, RacingLine};
use nfs_physics::specs::{CarSpecs, GRIP_DRY, GRIP_WET};
use nfs_physics::vehicle::{Controls, RaceState, Vehicle};

/// One car of the race-order array `0x5E8B88[]` directly ahead of an opponent, as the avoidance
/// of 0x40BFE0 reads it ([`AiDriver::controls`]).
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct AheadCar {
    /// The car's position (`o+0x330`, read live for an opponent).
    pub position: Vec3,
    /// Its slice.
    pub slice: usize,
    /// Its longitudinal speed (`o+0xD60`, read live for an opponent).
    pub v_long: f32,
    /// Its half width (`car+0x3A8`, the model box's).
    pub half_width: f32,
    /// Whether it is the human's car.
    pub human: bool,
}

pub struct AiDriver {
    pub data: AiCarData,
    /// The `.ais` bend-speed curve as it was parsed, before `0x4A2DC0`'s per-track × per-tier
    /// factor is applied to it — kept so `set_track` can re-scale from the original rather than
    /// compound onto an already-scaled curve.
    bend_speed_base: [f32; 40],
    /// `car+0x10D8` as the `.ais` loader reads it: the grip ratio `CarSim_applyParts` leaves there,
    /// `grip_after / grip_before` (0x49CC93, 0x49D272) — 1.0 for a car without parts, which is every
    /// opponent this port fields
    pub grip_ratio: f32,
    /// carSpecs[0x13C]/[0x140]/[0x144] (raw `.sim` +0x13C..+0x144, i.e. `unknown_tail[19..22]`)
    pub k_lookahead: f32,
    pub k_steer: f32,
    pub k_angle: f32,
    pub stuck_ticks: u32,
    /// `car+0xD8B = 5` — the reset request of any of the three arms (0x40C959…0x40CA11)
    pub wrong_way: bool,
    /// which arm raised it, for the log: "wrong way" (facing back, under 10 m/s), "stuck 5 s"
    /// (`car+0xEA4 >= 0xA0`) or "dead car" (`car+0x1100 < 0x40`)
    pub reset_why: Option<&'static str>,
    pub target_speed: f32,
    /// `.SKILL{SLOW,MEDIUM,FAST,DEFAULT}` means and `.SKILLRANGE*` half-ranges (§3.1); quick race
    /// uses 1.0 / 0 (fe.txt), career events `difficulty × per.mean[k]` / `per.range[k]` (0x4EBDA0).
    pub skill_mean: [f32; 4],
    pub skill_range: [f32; 4],
    /// `car+0xE9C`, the current bend class (0 slow, 1 medium, 2 fast) — 0 from `0x406D50` at car
    /// creation (0x406EE2), so a car whose first bend is slow keeps `car+0xEA0`'s initial 1.0
    pub band: u8,
    /// `SKILL [0x6573F4]` 0..2 — the difficulty the catch-up band is keyed on
    pub skill: u8,
    /// `car+0xE94` — the junction node a branch was last chosen at, so it is chosen only once
    last_node: Option<usize>,
    /// `car+0xE98` — the chosen link inside that node, passed to every road lookahead
    pub link: Option<usize>,
    /// `car+0x0C` — the tracker's preferred segment, the branch's segment index
    pub preferred_segment: Option<usize>,
    /// the human's progress in laps and average pace, for the catch-up band (§5.2 rule 1)
    catchup: Option<(f32, f32)>,
    /// `car+0xEA0`, the personal speed factor — 1.0 from `0x406D50` (0x406EA8)
    pub speed_factor: f32,
    /// The start-gear draw of this tick (0x40C051…0x40C09E), for `Vehicle::shift_roll`: taken from
    /// the shared stream *here*, between the target-speed draws and `Car_simulate`'s misfire roll
    pub shift_roll: Option<u32>,
    /// `car+0x1078`, the knocked-out car's pull-over offset (metres, the original's slice frame) —
    /// 0 from `0x406D50` (0x406D9A)
    pull_over: f32,
    /// The wet arm of the surface factor, set by the caller each tick: `[0x606AE0]` (the race load
    /// 0x414DB0 sets it for `autobahn` only) and nothing overhead, `0x473330(car+8, car+0x330, 0) == 0`
    /// (0x40BAF0…0x40BB13)
    pub wet: bool,
    /// Road-width normaliser `[0x5E6E34]`: 12 by default, 10 on castle, 9 on forest (§10.4).
    pub wf_div: f32,
    /// Track name and direction for the per-track speed zones (`crate::zones`, 0x4A2DC0).
    /// `sim` tail 20 before the per-track steering factor is applied
    k_steer_base: f32,
    pub track: String,
    /// [`track`](Self::track) parsed once by [`set_track`](Self::set_track)
    track_id: Option<TrackId>,
    pub backwards: bool,
    /// Debug: slices ahead of the last steering target and its lateral offset from the centreline.
    pub dbg_n: i32,
    pub dbg_offset: f32,
    pub dbg_dot: f32,
    /// Diagnostic: `dot(slice forward, car forward)` as the wrong-way test reads it.
    pub dbg_facing: f32,
}

/// The steering factor `carSpecs[0x140]` is multiplied by (0x49CB16 → 0x4A2950): a table over the
/// **track** and the car's family key (`nfs5.car` +0x115, compared case-insensitively). Everything
/// the table does not name keeps 1.0 — which is most of the grid on most of the tracks; the 0.85
/// the port used to apply everywhere is only one entry of it. CONFIRMED.
///
/// | track | family | factor |
/// |---|---|---|
/// | `autobahn` | `935` `GT1` `GT2` `GT3` | 0.85 |
/// | `castle` | `935` `GT1` `GT2` `GT3` | 0.80 |
/// | `castle` | `993T` `996T` | 0.85 |
/// | `castle` | `993` `996` `boxster` | 0.90 |
/// | `monaco1` **backwards only** | as `autobahn` | 0.85 |
/// | `monaco2` | `935` `GT1` `GT2` `GT3` | 0.85 |
/// | `monaco2` | `928` | 0.925 |
/// | `monaco3` **backwards only** | `930T` `965T` | 1.10 |
pub fn steer_factor(track: &str, family: &str, backwards: bool) -> f32 {
    steer_factor_for(TrackId::from_name(track), FamilyKey::from_name(family), backwards)
}

/// [`steer_factor`] for a track / family parsed once.
fn steer_factor_for(track: Option<TrackId>, family: FamilyKey, backwards: bool) -> f32 {
    use FamilyKey::*;
    let race = family.is_race();
    match track {
        Some(TrackId::Autobahn) => {
            if race {
                0.85
            } else {
                1.0
            }
        }
        // monaco1 only has a table when it is driven backwards, and then it is the autobahn's
        Some(TrackId::Monaco1) if backwards => {
            if race {
                0.85
            } else {
                1.0
            }
        }
        Some(TrackId::Castle) => {
            if race {
                0.80
            } else if matches!(family, F993T | F996T) {
                0.85
            } else if matches!(family, F993 | F996 | Boxster) {
                0.90
            } else {
                1.0
            }
        }
        Some(TrackId::Monaco2) => {
            if race {
                0.85
            } else if family == F928 {
                0.925
            } else {
                1.0
            }
        }
        Some(TrackId::Monaco3) if backwards => {
            if matches!(family, F930T | F965T) {
                1.10
            } else {
                1.0
            }
        }
        _ => 1.0,
    }
}

/// The car's **class tier**, 1…5 — `0x4A2BC0(family)`, compared against `carInfo+0x2A8`, the
/// `nfs5.car +0x115` family key. Anything the chain does not name falls through to the `edi = 5`
/// the function seeds at 0x4A2BCC.
///
/// The two `alps` rows are the original's: 935 and GT2 drop to tier 1 **on that track only**
/// (0x4A2C1F and 0x4A2C4B each guard their family's tier-1 exit with a second `strcmp`).
#[cfg(test)]
fn class_tier(family: &str, track: &str) -> u32 {
    class_tier_for(FamilyKey::from_name(family), TrackId::from_name(track) == Some(TrackId::Alps))
}

fn class_tier_for(family: FamilyKey, alps: bool) -> u32 {
    use FamilyKey::*;
    match family {
        F356 | F356A | F356B => 1,
        F935 if alps => 1,
        Gt2 if alps => 1,
        F550A | F928 | F930T | F964 => 2,
        F914 | F944 | F959 | F965T => 3,
        F993 | F993T | F996 | F996T | Gt2 | Gt3 | Boxster => 4,
        _ => 5,
    }
}

/// `0x4A2DC0`'s return value: the factor the **whole `.ais` bend-speed curve** is multiplied by,
/// per track and per class tier (applied at 0x49CAF5, inside the 40-entry loop).
///
/// Rows verified instruction by instruction against the binary: **monaco1** (0x4A2F7C…0x4A2FB8),
/// **alps** (0x4A37F5…0x4A384E), **autobahn** (0x4A3A9F…0x4A3AC6) and **industrial**
/// (0x4A45AC…0x4A45BB). The rest come from a single reading pass over the same ladders and are
/// marked HIGH rather than CONFIRMED in `ai.md`. The ladders mix `jne` and `jl`, which is how a
/// tier can share its neighbour's value — alps gives tiers 3 and 4 both 1.2 through the `jl` at
/// 0x4A3839.
///
/// An unknown track returns **1.0** (0x4A45C5 hands back the argument slot 0x4A2E0E seeded with
/// 1.0), which is also what the port did for every track before this was read.
const CURVE_ROWS: [[f32; 5]; 14] = [
    [1.175, 1.22, 1.275, 1.325, 1.5], // monaco1
    [1.175, 1.2, 1.275, 1.325, 1.6],  // monaco2
    [1.2, 1.225, 1.275, 1.325, 1.6],  // monaco3
    [1.2, 1.2, 1.275, 1.325, 1.375],  // monaco4
    [1.2, 1.2, 1.275, 1.325, 1.5],    // monaco5
    [1.0, 1.15, 1.2, 1.2, 1.3],       // alps
    [1.0, 1.1, 1.1, 1.2, 1.3],        // autobahn
    [1.1, 1.1, 1.15, 1.15, 1.2],      // canyon
    [1.0, 1.0, 1.05, 1.1, 1.1],       // castle
    [1.1, 1.1, 1.2, 1.2, 1.3],        // coastal
    [1.0, 1.0, 1.05, 1.1, 1.2],       // farmland
    [1.2, 1.2, 1.25, 1.3, 1.4],       // foothills
    [1.0, 1.0, 1.05, 1.15, 1.25],     // forest
    [1.0, 1.0, 1.0, 1.0, 1.1],        // industrial
];

#[cfg(test)]
fn curve_factor(track: &str, family: &str) -> f32 {
    curve_factor_for(TrackId::from_name(track), FamilyKey::from_name(family))
}

fn curve_factor_for(track: Option<TrackId>, family: FamilyKey) -> f32 {
    let tier = class_tier_for(family, track == Some(TrackId::Alps)) as usize;
    // tiers 1…5; a name that is not a track keeps the seeded 1.0
    let row = track.map_or([1.0; 5], |t| CURVE_ROWS[t.index()]);
    row[tier - 1]
}

/// `monaco3` is the one track whose factor depends on the direction — its two ladders are at
/// 0x4A311A (backwards) and 0x4A3258 (forwards).
#[cfg(test)]
fn curve_factor_dir(track: &str, family: &str, backwards: bool) -> f32 {
    curve_factor_dir_for(TrackId::from_name(track), FamilyKey::from_name(family), backwards)
}

fn curve_factor_dir_for(track: Option<TrackId>, family: FamilyKey, backwards: bool) -> f32 {
    if backwards && track == Some(TrackId::Monaco3) {
        // (the old call passed `track` here too: this track is not alps)
        let tier = class_tier_for(family, false) as usize;
        return [1.15, 1.15, 1.2, 1.325, 1.6][tier - 1];
    }
    curve_factor_for(track, family)
}

impl AiDriver {
    pub fn new(data: AiCarData, sim_tail: &[f32; 22]) -> Self {
        Self {
            // The curve factor is per track *and* per car class, so it cannot be applied here
            // — `set_track` does it, over a pristine copy of the curve so that re-entering a
            // track does not compound it.
            bend_speed_base: data.bend_speed,
            data,
            grip_ratio: 1.0,
            k_lookahead: sim_tail[19],
            k_steer: sim_tail[20],
            k_steer_base: sim_tail[20],
            k_angle: sim_tail[21],
            stuck_ticks: 0,
            wrong_way: false,
            reset_why: None,
            target_speed: 0.0,
            skill_mean: [1.0; 4],
            skill_range: [0.0; 4],
            band: 0,
            skill: 0,
            catchup: None,
            last_node: None,
            link: None,
            preferred_segment: None,
            speed_factor: 1.0,
            shift_roll: None,
            pull_over: 0.0,
            wet: false,
            wf_div: 12.0,
            track: String::new(),
            track_id: None,
            backwards: false,
            dbg_n: 0,
            dbg_offset: 0.0,
            dbg_dot: 0.0,
            dbg_facing: 0.0,
        }
    }

    /// Per-track road-width normaliser and speed zones (0x4A2DC0).
    pub fn set_track(&mut self, track: &str, backwards: bool, family: &str) {
        self.wf_div = crate::zones::width_divisor(TrackId::from_name(track));
        self.track = track.to_ascii_lowercase();
        self.backwards = backwards;
        // `carSpecs[0x140] *= 0x4A2950(family)` (0x49CB16) — the steering factor is per track and
        // per car family, and 1.0 unless the table names the pair
        let (track_id, family_key) = (TrackId::from_name(track), FamilyKey::from_name(family));
        self.track_id = track_id;
        self.k_steer = self.k_steer_base * steer_factor_for(track_id, family_key, backwards);
        // …and `0x4A2DC0`'s return value scales the whole bend-speed curve (0x49CAF5)
        // — after the loader's rescale about the curve's floor: `mn = min(200, min f[24..64))`,
        // `f[i] = (f[i] − mn)·ratio + mn` (0x49CAD7), then the factor
        let f = curve_factor_dir_for(track_id, family_key, backwards);
        let mn = self.bend_speed_base.iter().fold(200.0f32, |m, &v| m.min(v));
        for (v, base) in self.data.bend_speed.iter_mut().zip(self.bend_speed_base.iter()) {
            *v = ((base - mn) * self.grip_ratio + mn) * f;
        }
    }

    /// Speed estimate `car+0x35C = max(|vx|,|vz|) + 0.25·min(|vx|,|vz|)` used by the AI — of the
    /// **world** velocity `car+0x33C/+0x344` (0x49BEA9…0x49BF02), which is
    /// [`Vehicle::horizontal_speed`]. (history: `game-history.md` §3.1)
    fn speed_est(v: &Vehicle) -> f32 {
        v.horizontal_speed()
    }

    /// Career opponents: `SKILL[k] = difficulty × mean[k]`, `RANGE[k] = range[k]` (0x4EBDA0, CONFIRMED).
    pub fn set_skill(&mut self, difficulty: f32, pairs: [[f32; 2]; 4]) {
        for k in 0..4 {
            self.skill_mean[k] = difficulty * pairs[k][0];
            self.skill_range[k] = pairs[k][1];
        }
    }

    /// Personal speed factor `car+0xEA0`: redrawn whenever the bend class changes (§3.1).
    /// Catch-up rubber band (`ai.md` §3.1 tail / §5.2 rule 1, CONFIRMED). `player_progress` is the
    /// human's progress in laps (`car+0xAF8`), `pace` the `(progress − start)·640000/tick` term.
    /// At `SKILL` 0 the multiplier is 1.0, so the band does nothing.
    pub fn set_catchup(&mut self, skill: u8, player_progress: f32, pace: f32) {
        self.skill = skill.min(2);
        self.catchup = Some((player_progress, pace));
    }

    /// `0x5CC384` — how far in laps the opponent must be **ahead** of the human for the band to apply.
    const LAP_BAND: [f32; 3] = [1.0, 0.07, 0.03];
    /// `0x5CC378` — the target-speed multiplier once it does.
    const BAND_MULT: [f32; 3] = [1.0, 0.98, 0.95];

    /// `mean + range·U(−1, 1)` exactly as 0x40BC70…0x40BCB3 builds it:
    /// `(mean − range) + rand16 · 2·range · 2⁻¹⁶`, one draw from the game's single stream.
    fn skill_draw(mean: f32, range: f32) -> f32 {
        (mean - range) + crate::rng::rand16() as f32 * (range + range) * crate::rng::RAND16_TO_UNIT
    }

    /// The personal speed factor `car+0xEA0` (0x40BC61…0x40BF1D, audit 2026-09-26). `c3` is the
    /// **unrounded** `min(angle, 115)·⅓` (`[ebp−0x14]`): the band tests are `> 20` (0x40BCBD) and
    /// `> 10` (0x40BDA0) on it.
    ///
    /// ```text
    /// base = SKILLDEFAULT + SKILLRANGEDEFAULT·U        ; drawn EVERY tick (0x40BC61), used or not
    /// band = c3 > 20 ? 0 : c3 > 10 ? 1 : 2
    /// if band != car+0xE9C:
    ///     r = rand16/65536                           ; 0x40BCDC / 0x40BDC0 / 0x40BE81
    ///     car+0xEA0 = r <= SKILL[band] ? base        ; 0x40BD19 `test ah,0x41 / jne` -> 0x40BD85
    ///                 : SKILL[band] + SKILLRANGE[band]·U        ; a third draw
    ///     car+0xE9C = band
    /// ```
    ///
    /// All three draws are the global stream `[0x5D1028]` (`crate::rng`), the one the branch
    /// choice and `Car_simulate` pull from. (history: `game-history.md` §3.2) With the
    /// quick race's `SKILL* = 1.0` and ranges 0 every arm yields 1.0, so only the stream moves.
    fn update_speed_factor(&mut self, c3: f32) {
        let base = Self::skill_draw(self.skill_mean[3], self.skill_range[3]);
        let band = if c3 > 20.0 {
            0
        } else if c3 > 10.0 {
            1
        } else {
            2
        };
        if self.band != band {
            let b = band as usize;
            let r = crate::rng::rand01();
            self.speed_factor = if r <= self.skill_mean[b] { base } else { Self::skill_draw(self.skill_mean[b], self.skill_range[b]) };
            self.band = band;
        }
    }

    /// `0x5CC390..0x5CC3A4` — the fixed fork thresholds for the two easier difficulties.
    const FORK_T2: [f32; 2] = [0.55, 0.70];
    const FORK_A: [f32; 2] = [0.40, 0.50];
    const FORK_B: [f32; 2] = [0.70, 0.80];

    /// The branch choice of `race-logic.md` §10.4, run once per junction the lookahead reaches.
    ///
    /// On the hardest difficulty the `.jnc` weights *are* the probabilities; on the two easier ones a
    /// fork is re-weighted by fixed thresholds against the weight buckets 0.5 / 0.4 / 0.3, which the
    /// shipped data is authored around (every two-way fork is 0.85/0.15 and every three-way one
    /// 0.6/0.3/0.1). Choosing sets the link every road lookahead then follows and the segment the
    /// tracker prefers.
    fn choose_branch(&mut self, table: &SliceTable, slice: usize, lookahead: i32) {
        let Some(node) = table.junction_within(slice, lookahead) else { return };
        if self.last_node == Some(node) {
            return;
        }
        self.last_node = Some(node);
        // the branch draw comes from the original's single global stream, not the car's own
        let r = crate::rng::rand01();
        let want = table.graph_want();
        let links = &table.junctions.nodes[node].links;
        let mode = self.skill.min(2) as usize;
        let matches = links.iter().filter(|l| l.dir() == want).count();
        let mut cum = 0.0;
        for (i, l) in links.iter().enumerate() {
            if l.dir() != want {
                continue;
            }
            let w = table.junctions.segments[l.segment].weight[l.end];
            let take = if mode >= 2 {
                cum += w;
                // 0x40B7E6 `fld r / fcomp cum / test ah,0x41 / jne take` — taken on `r <= cum`
                r <= cum
            } else {
                match matches {
                    2 => (r <= Self::FORK_T2[mode]) == (w >= 0.5),
                    3 => {
                        if r <= Self::FORK_A[mode] {
                            w >= 0.4
                        } else if r <= Self::FORK_B[mode] {
                            (0.3..0.4).contains(&w)
                        } else {
                            w < 0.3
                        }
                    }
                    // one match, or a fork shape the thresholds do not cover: take the first
                    _ => true,
                }
            };
            if take {
                tracing::debug!(node, link = i, segment = l.segment, weight = w, r, matches, mode, "AI takes a branch");
                self.link = Some(i);
                self.preferred_segment = Some(l.segment);
                return;
            }
        }
        // nothing matched: the previous branch stands
    }

    /// The road-width factor of both decisions (0x40B68F…0x40B6B1, 0x40C119…0x40C13B): `(wa + wb) / [0x5E6E34]` in the register,
    /// 1.0 when that is 1 or more (`fld 1; fcomp; jne`), else stored as `f32`.
    fn width_factor(sl: &crate::race::Slice, div: f32) -> f32 {
        let w = (f64::from(sl.width_a) + f64::from(sl.width_b)) / f64::from(div);
        if 1.0 <= w { 1.0 } else { w as f32 }
    }

    /// Target speed 0x40B650 (m/s).
    pub fn target_speed(&mut self, table: &SliceTable, race: &RaceProgress, v: &Vehicle, specs: &CarSpecs) -> f32 {
        let s0 = race.slice;
        let sl0 = &table.slices[s0];
        let fwd0 = sl0.forward;
        let wf = Self::width_factor(sl0, self.wf_div);
        let speed = Self::speed_est(v);
        // round-to-nearest (fistp, ties to even), lookahead in slices, heading loop inclusive (§10.5);
        // `speed·0.2f·k` one chain, stored (0x40B6B8…0x40B6D0), capped at 23, then `fistp`
        let idx = (((f64::from(speed) * f64::from(0.2f32) * f64::from(self.k_lookahead)) as f32).min(23.0).round_ties_even() as usize).min(23);
        // `L = fistp(f[idx])` (0x40B700); a lookahead under 2 runs no heading step at all
        // (0x40B938 `cmp L, 2 / jl` skips the loop) — the port used to force one at k = 2
        let lookahead = self.data.lookahead[idx].round_ties_even() as i32;
        let (mut max_l, mut max_r) = (0f32, 0f32);
        // §10.4: pick a branch once per junction, then let every road preview follow it
        self.choose_branch(table, s0, lookahead);
        let link = self.link;
        for k in 2..=lookahead {
            let s = table.add_graph(s0, k, link);
            let sl = &table.slices[s];
            // `acos(dot) · [0x5B2688]` (0x40B9F0…0x40B9F5), and that double is **57.29**, not
            // 180/π = 57.2958 — the original's own truncated constant
            // PORT-DEVIATION D1 (RE/notes/PORT-DEVIATIONS.md): portable acos, not std; original CRT acos 0x5A1060 called at 0x40B9F0.
            // the dot 0x532910 (0x40B9E8 / 0x40BA12) goes to `acos` straight from the register, unrounded
            let a = (nfs_math::portable::acos(nfs_physics::x87::dot_x87_wide(sl.forward, fwd0).clamp(-1.0, 1.0)) * f64::from_bits(0x404C_A51E_C000_0000)) as f32;
            // 0x40B9AE…0x40B9DE: the side test is the same dot against 0, from the register
            if nfs_physics::x87::dot_x87_wide(sl.lateral, fwd0) < 0.0 {
                max_r = max_r.max(a);
            } else {
                max_l = max_l.max(a);
            }
        }
        // per-track zone multiplier on the bend angle (0x4A2DC0 zones, ai.md §2.3)
        let zone = crate::zones::zone_mult_of(self.track_id, self.backwards, s0);
        // 0x40BA4F…0x40BAA8: `(max_l + max_r)·k·zone`, capped at 115, then `·1/3` — one register chain, stored once
        let ang = ((f64::from(max_l) + f64::from(max_r)) * f64::from(self.k_angle) * f64::from(zone)).min(115.0);
        // the curve index is `fistp(ang · [0x5B2680])` (0x40BAA8…0x40BAB4), [0x5B2680] = 0.33333334
        // — rounded to nearest, not truncated: an angle of 13.6° reads f[24 + 5], not f[24 + 4]
        let c3f = (ang * f64::from(nfs_physics::x87::ONE_THIRD_F32)) as f32;
        let c3 = c3f.round_ties_even() as usize;
        let mut vt = self.data.bend_speed[c3.min(39)];
        // the car's own steering damage slows it through the bend: `vt /= 1 + 0x493960(car) · [0x5B267C]`
        // (0x40BACE…0x40BAEA, `[0x5B267C]` = 0.0066667 = 1/150, `[0x5B24A8]` = 1.0) — the steering
        // figure `(zone2 + zone0)·0.5`, not the body mean `ai.md` §3 called it
        // (one chain: `vt / (dmg·k + 1)`, stored once at 0x40BAEA)
        vt = (f64::from(vt) / (f64::from(v.steering_damage()) * f64::from(f32::from_bits(0x3BDA_740E)) + 1.0)) as f32;
        // surface factor (0x40BAF0…0x40BC5B): the table row is the body's surface `car+0x464`
        // (0x40BB1F / 0x40BBC2 — not a wheel's, which the port read until this audit), the column
        // the tyre class `carSpecs+0x1C0`; the dry table 0x5D0D50 or, on the wet autobahn, 0x5D0E4C.
        // Clamped to `[lo, 1]`, and the floor is per table and class (0x40BC37 0.8 dry, 0x40BBF7 0.6
        // dry class 2, 0x40BB9B 0.7 wet, 0x40BB54 0.5 wet class 2) — the port had only the ceiling
        let surface = v.surface_nibble() & 0xF;
        let class = specs.class.min(2);
        let (row, lo) = match (self.wet, class == 2) {
            (false, false) => (&GRIP_DRY[surface], 0.8),
            (false, true) => (&GRIP_DRY[surface], 0.6),
            (true, false) => (&GRIP_WET[surface], 0.7),
            (true, true) => (&GRIP_WET[surface], 0.5),
        };
        vt *= row[class].clamp(lo, 1.0);
        // personal speed factor per bend class (slow > 20, medium 10..20, fast ≤ 10)
        self.update_speed_factor(c3f);
        // 0x40BF27…0x40BF36: `(speed_factor · vt) · wf` in the register, stored once
        let mut vt = (f64::from(self.speed_factor) * f64::from(vt) * f64::from(wf)) as f32;
        // catch-up (0x40BF42…0x40BFC4, re-read 2026-09-26): an opponent that is **ahead** of the
        // human by **more** than the lap band, while the human's average pace is **over** 35, is
        // held back. Each test jumps past the multiply on `test ah,0x41 / jne`, i.e. when C0 or C3
        // is set: 0x40BF85 skips when `|own − P| <= band`, 0x40BFAA when `pace <= 35`, and
        // 0x40BFB7 (the signed `own − P` still on the stack, against 0) when `own − P <= 0`.
        // *(The notes and the port had all three the other way round — "within the band, pace
        // under 35, either side".)* Not in a network race (`[0x6573E8] == 3`, 0x40BF47), which
        // runs no AI opponents in this port.
        if let Some((player_progress, pace)) = self.catchup {
            let d = race.progress - player_progress;
            let k = self.skill as usize;
            if d.abs() > Self::LAP_BAND[k] && pace > 35.0 && d > 0.0 {
                vt *= Self::BAND_MULT[k];
            }
        }
        vt
    }

    /// Steering / throttle / brake 0x40BFE0. `ahead` = up to two cars directly ahead in race order.
    pub fn controls(&mut self, table: &SliceTable, line: Option<&RacingLine>, race: &RaceProgress, v: &Vehicle, specs: &CarSpecs, tick: u64, ahead: &[AheadCar], half_width: f32) -> Controls {
        let vt = self.target_speed(table, race, v, specs);
        self.target_speed = vt;
        let g = v.gear.max(2).min(specs.gear_slots - 1);
        // 0x40C051…0x40C0AB: still in neutral or reverse past tick 0x1C0, the car is put into 1st
        // with a shift timer of `4 + (rand16·8 >> 16)` — one draw from the shared stream, taken
        // after the pedal law and before the steering. `Vehicle::process_input` applies it.
        self.shift_roll = (v.gear <= 1 && tick > 0x1C0).then(crate::rng::rand16);
        let ratio = specs.ratio_rpm_per_mps[g];
        // **The pedal law, 0x40C008…0x40C10A** (x87, 53-bit): `fld r; fmul [car+0xEB8]` (r·vt),
        // `fld r; fmul [car+0xD60]` (r·v), `fsubr st(0), st(1)` (`D8 E9`: st0 = r·vt − r·v), and
        // `fstp [ebp+8]` **stores the error and pops it** — so the `fdiv [specs+0x94]` / `fmul 256` /
        // `_ftol` that follow work on what is left, **r·vt**: the throttle byte is
        // `min(trunc(r·vt / redline · 256), 254)`, the car's speed does not enter it. The error (as
        // the f32 it was stored as) only feeds the brake: below 0, `brake = min(trunc(|2·err| /
        // redline · 256), 254)` and a non-zero brake zeroes the throttle (0x40C0B2…0x40C103).
        // *(The port had taken the throttle from the error, `r·(vt − v)/redline`: the s4 trace's AI
        // car held 254 in 4th at 846 where the port's gave 222, `REFERENCE-2026-10-22-PA-TRAFFIC.md`.)*
        let (r64, vt64, redline64) = (ratio as f64, vt as f64, specs.redline as f64);
        let err = (r64 * vt64 - r64 * v.v_long() as f64) as f32;
        let mut throttle = ((r64 * vt64 / redline64 * 256.0).trunc().clamp(-2147483648.0, 254.0) as i32) as u8;
        let mut brake = 0u8;
        if err < 0.0 {
            brake = ((2.0 * (err as f64).abs() / redline64 * 256.0).trunc().min(254.0) as i32) as u8;
            if brake > 0 {
                throttle = 0;
            }
        }
        // steering target: mean of four racing-line points N..N+3 slices ahead
        let s0 = race.slice;
        let sl0 = &table.slices[s0];
        let wf = Self::width_factor(sl0, self.wf_div);
        // 0x40C148…0x40C1A6: `|k·vz| · [0x5B26AC]` (the `f32` 4/21) in the register, `·wf` and at least 2 on a narrow road, at
        // least 4 otherwise; the slow-car scale below joins the same chain, and `_ftol` (0x40C1D9) truncates it
        let mut n = (f64::from(self.k_steer) * f64::from(v.v_long())).abs() * f64::from(f32::from_bits(0x3E43_0C31));
        n = if wf < 1.0 { (n * f64::from(wf)).max(2.0) } else { n.max(4.0) };
        let speed = Self::speed_est(v);
        // **below** 16 m/s, not above (audit 2026-09-26): 0x40C1AC `fld [car+0x35C]`,
        // 0x40C1B2 `fcomp [0x5B26A8]` = 16.0, 0x40C1BA `test ah, 1` / 0x40C1BD `je 0x40C1D9` —
        // the jump *past* the multiply is taken when C0 is clear, i.e. when the speed is 16 or
        // more. So a slow car (after tick 0x380, 0x40C1BF `jle`) pulls its aim point in by
        // `speed/16`; a fast one keeps `N`
        if speed < 16.0 && tick > 0x380 {
            n *= f64::from(speed) * 0.0625;
        }
        let n = n as i32;
        let point = |s: usize| -> Vec3 {
            let sl = &table.slices[s];
            match line.and_then(|l| l.points.get(s)) {
                Some(p) => Vec3::new(p[0], sl.centre.y, p[1]),
                None => sl.centre,
            }
        };
        // 0x40C273…0x40C2C7: `T.x = line.x + T.x`, `T.y = (slice.y + T.y) + 1` (0x40C288…0x40C2A6, one register chain, one
        // `fstp`), `T.z = line.z + T.z`, each stored to `f32`; then `T = 0.25·T` (0x532360)
        let mut target = Vec3::ZERO;
        for i in 0..4 {
            let p = point(table.add_graph(s0, n + i, self.link));
            target.x += p.x;
            target.y = ((f64::from(p.y) + f64::from(target.y)) + 1.0) as f32;
            target.z += p.z;
        }
        target *= 0.25;
        // **The avoidance block 0x40C2CC…0x40C5E8** (`ai.md` §10.2): the cars `0x5E8B88[j]` for `j = min(idx + 2, n − 1)` down to
        // `idx + 1` (`ebx −= 4`, the car directly ahead last), skipping this car. The driven car is a racer (`car+0x52C & 1`, set for
        // the human and every opponent by 0x40F160 — the only cars this routine runs for, its callers being 0x40CA39 and 0x49922D),
        // so only the racer arm 0x40C49A…0x40C5D2 runs; the other arm 0x40C369…0x40C495 (the racing-line shift that reads the other
        // car's slice lateral `+0x28` at 0x40C3E8) is for a car without bit 0, which never gets here. Every vector helper rounds to
        // `f32` per component: `sub` 0x532330, `add` 0x532300, `scale` 0x532360, `normalize` 0x5328D0, `0x532970(a, s) = s·normalize(a)`.
        for &AheadCar { position: opos, v_long: ovlong, half_width: ohalf, .. } in ahead.iter().take(2).rev() {
            use nfs_physics::x87::{dot_x87, normalize_x87, wide};
            // 0x40C313…0x40C35E: `d1 = o.pos − pos`, `dir = normalize(T − pos)` (T as this loop left it), `along = d1·dir` stored
            let d1 = opos - v.position;
            let dir = normalize_x87(target - v.position);
            let along = dot_x87(d1, dir);
            // 0x40C49A…0x40C4EB: `−1 < along` and (`along < 11`, or `along < 20` and `v_long − 3 > o.v_long` in the register)
            if -1.0 < along && (along < 11.0 || (along < 20.0 && wide(v.v_long()) - 3.0 > wide(ovlong))) {
                // 0x40C4F1…0x40C510: `sep = along·normalize(dir) − d1` (0x532970 normalises the unit `dir` again)
                let sep = normalize_x87(dir) * along - d1;
                // 0x40C51E…0x40C583: `k = along·0.05 + 1.15` in the register, `2` unless `2 > k` (`test ah, 0x41; je`), then
                // `(o.hw + hw)·k` one `fstp`
                let mut k = wide(along) * wide(0.05) + wide(1.15);
                if !(2.0 > k) {
                    k = 2.0;
                }
                let t = ((wide(ohalf) + wide(half_width)) * k) as f32;
                // 0x40C588…0x40C598: `|sep|` (0x532B20, `sqrt(x² + y² + z²)` left in the register) `< t`
                let (sx, sy, sz) = (wide(sep.x), wide(sep.y), wide(sep.z));
                if (sx * sx + sy * sy + sz * sz).sqrt() < wide(t) {
                    // 0x40C59A…0x40C5CA: `sep` normalised in place, then `t·normalize(sep)` (0x532970), `T = o.pos + that`
                    target = opos + normalize_x87(normalize_x87(sep)) * t;
                }
            }
        }
        // the finish states `car+0xB50` (0x40C5EE…0x40C850), after the avoidance and before the
        // steering byte: 2 (finished) holds the brake; 3 (knocked out) pulls over
        match v.race_state {
            RaceState::Finished => {
                throttle = 0;
                brake = 0xFF;
            }
            RaceState::Out => {
                target = self.pull_over_target(table, s0, v);
                throttle = 0;
                brake = 0x28;
            }
            RaceState::Racing => {}
        }
        // 0x40C865…0x40C8D0: `target − pos` (0x532330), normalised (0x5328D0), dotted with `car+0x364` (0x532910) and
        // `·256` in the register, stored to `f32`, then `fistp` (round to nearest, ties to even) and clamped to ±126
        let dir = nfs_physics::x87::normalize_x87(target - v.position);
        let right = v.orientation.row(0);
        let steer = ((nfs_physics::x87::dot_x87_wide(dir, right) * 256.0) as f32).round_ties_even().clamp(-126.0, 126.0) as i32;
        self.dbg_n = n;
        self.dbg_dot = dir.dot(right);
        {
            let ts = table.find_slice(target, s0);
            let sl = &table.slices[ts];
            self.dbg_offset = (target - sl.centre).dot(sl.lateral);
        }
        // the stuck counter `car+0xEA4` (0x40C934): one tick per control tick under 2 m/s once the
        // race has started, cleared otherwise — and cleared for a racing car (`car+0x52C & 1`,
        // every opponent) that has finished or is out, `car+0xB50 >= 2` (0x40C922…0x40C932).
        // Only the **alive** arm below reads it.
        if v.v_long() < 2.0 && v.race_started && v.race_state == RaceState::Racing {
            self.stuck_ticks += 1;
        } else {
            self.stuck_ticks = 0;
        }
        // **The reset request is `AIState_Racing`'s, and it is a slow car facing backwards**
        // (0x40C959…0x40CA17, read instruction by instruction 2026-09-23; `ai.md` §3.2):
        //
        // ```text
        // if car+0xDB0 != 0:                                   ; alive
        //     d = dot(car+0x37C /*forward*/, car+0x3D0 /*slice forward*/)      ; 0x532910
        //     if ([0x657430] == 0 ? d < -0.707 : d > +0.707)    ; [0x5B269C] / [0x5B2698]
        //        and car+0x35C < [0x5B241C] = 10.0:  car+0xD8B = 5
        //     elif car+0xEA4 >= 0xA0:                car+0xEA4 = 0, car+0xD8B = 5
        // else:  if car+0x1100 < 0x40:               car+0xD8B = 5
        // ```
        //
        // Two corrections to what this port had (both my own earlier claims, overturned by the
        // instructions):
        //
        // * the speed test is `< 10 m/s`, **not** `> 10`: 0x40C999 compares `car+0x35C` with 10.0
        //   and 0x40C9A4's `jne` takes the reset arm when C0 is set, i.e. when the speed is
        //   *below* it. So the original resets a car that has swapped ends and **stopped**, not
        //   one sliding backwards at speed.
        // * `AIHigh::check` 0x403990, which 03e6b83 wired in here, is **not** this trigger: its
        //   types land in `AIHigh+0x78`, and the two `Car_resetToSlice(car, 1, 1)` calls that
        //   depend on that state (0x4048FC, 0x404B0A) are gated on `AIState+0x54 == 1` — a field
        //   nothing in the image ever sets to anything but 0, so those calls are dead code in this
        //   build (`ai.md` §2.9a). The types are a violation report, not a reset.
        //
        // The direction needs no multiplier here: `SliceTable::reversed` negates every slice's
        // `forward`, so the dot below is already signed by the race's own direction and the
        // `[0x657430]` arm is that same test (cb1ad65).
        let fwd = table.slices[s0].forward.normalize_or_zero();
        self.dbg_facing = fwd.dot(v.forward());
        // No race-start gate on the request itself (the counter has one, above): 0x40C959 goes
        // straight to the arms. Its consumer 0x40F7EB wants the tick past 0x300, long after the
        // start at 0x1C0, so nothing earlier can act on it.
        self.reset_why = if v.engine_alive == 0 {
            // the dead-car arm reads the same countdown 0x40F740 runs, which the port carries
            (v.reset_countdown < 0x40).then_some("dead car")
        } else if self.dbg_facing < -0.707 && v.horizontal_speed() < 10.0 {
            Some("wrong way")
        } else if self.stuck_ticks >= 0xA0 {
            // the stuck arm is the `elif`, the alive car's only, and **it alone** clears the
            // counter (0x40C9F1), whether or not the request then goes through
            self.stuck_ticks = 0;
            Some("stuck 5 s")
        } else {
            None
        };
        self.wrong_way = self.reset_why.is_some();
        Controls { throttle, brake, steer, handbrake: false, command: 0 }
    }

    /// A knocked-out car's aim point, `car+0xB50 == 3` (0x40C615…0x40C846, read 2026-09-26):
    ///
    /// ```text
    /// n = clamp(fistp(car+0x35C) / 2, 1, 15)            ; the division truncates (cdq/sub/sar)
    /// s = addSlices(s0, backwards ? -n : n, car+0xE98)
    /// if car+0x1078 > 0:  car+0x1078 = max(car+0x1078, +0x4C·+0x3C of s)          ; side B
    /// elif car+0x1078 < 0: car+0x1078 = min(car+0x1078, −(+0x48·+0x38) of s)      ; side A
    /// else:  c = cross(lat[s0], lat[s]).y · (backwards ? −1 : 1)                   ; 0x532880 = a × b
    ///        e = c < 0 ? +0x4C·+0x3C : −(+0x48·+0x38)
    ///        car+0x1078 = |e| <= 5 ? e·10/|e| : 2·e                              ; 0x40C7E3 / 0x40C7F0
    /// T = slice[s].pos + car+0x1078 · normalize(slice[s].lat)
    /// ```
    ///
    /// `car+0x1078` is 0 from `0x406D50` (0x406D9A), so the side is chosen once, on the first
    /// knocked-out tick, and only ever widened. The formula is in the original's slice frame;
    /// the port's reversed table negates `lateral` and swaps the A/B fields, which is undone here.
    /// *(`ai.md` §3.2 had the scale the other way round — "~10 m, 2× if edge ≤ 5".)*
    fn pull_over_target(&mut self, table: &SliceTable, s0: usize, v: &Vehicle) -> Vec3 {
        pull_over_target(table, s0, self.link, self.backwards, v.horizontal_speed(), &mut self.pull_over)
    }

    /// Every reset clears the branch latch, as the original's do: `car+0xE94 = 0` (the node a branch
    /// was last chosen at) and `car+0xC = -1` (the tracker's `preferredSection`) at 0x49E421,
    /// 0x4A03A3 and 0x4A047F. Without it a car keeps a **stale** preferred segment, and
    /// `Tracker::update` 0x474440 then never falls back to `findSlice` (0x474460 takes that path
    /// only when there is no preference), so its slice stays pinned to a segment it has driven off —
    /// on industrial backwards that pinned five cars 120 m from their own slice with 9–15 resets
    /// each (`tools/sweep/README.md`). The `last_node` half is the same latch the original clears:
    /// with it stale, `choose_branch` refuses to choose again at the node it is standing on.
    pub fn clear_branch(&mut self) {
        self.last_node = None;
        self.link = None;
        self.preferred_segment = None;
    }

    pub fn wants_reset(&mut self) -> bool {
        if self.wrong_way {
            // `car+0xD8B = 0` at the next pass (0x40C946…0x40C952); the counter is not touched
            // here — only the stuck arm clears it (0x40C9F1). (history: `game-history.md` §3.3)
            self.wrong_way = false;
            true
        } else {
            false
        }
    }
}

/// [`AiDriver::pull_over_target`]'s arithmetic, with `car+0x35C` as `speed` and `car+0x1078` as
/// `offset`.
fn pull_over_target(table: &SliceTable, s0: usize, link: Option<usize>, bw: bool, speed: f32, offset: &mut f32) -> Vec3 {
    let n = ((speed.round_ties_even() as i32) / 2).clamp(1, 15);
    let s = table.add_graph(s0, n, link);
    let (sl0, sl) = (&table.slices[s0], &table.slices[s]);
    // the original's side A / side B of slice `s`
    let (lanes_a, lanes_b, lw_a, lw_b) = if bw { (sl.lanes_b, sl.lanes_a, sl.lane_width_b, sl.lane_width_a) } else { (sl.lanes_a, sl.lanes_b, sl.lane_width_a, sl.lane_width_b) };
    let side_b = lw_b * lanes_b as f32;
    let side_a = -(lw_a * lanes_a as f32);
    if *offset > 0.0 {
        *offset = offset.max(side_b);
    } else if *offset < 0.0 {
        *offset = offset.min(side_a);
    } else {
        // the cross product is the same in both frames (both laterals are negated)
        let c = sl0.lateral.cross(sl.lateral).y * if bw { -1.0 } else { 1.0 };
        let e = if c < 0.0 { side_b } else { side_a };
        *offset = if e.abs() <= 5.0 { e * (10.0 / e.abs()) } else { e * 2.0 };
    }
    // back into the port's frame: the original's lateral is the port's negated when backwards
    let lat_o = if bw { -sl.lateral } else { sl.lateral };
    sl.centre + lat_o.normalize_or_zero() * *offset
}

#[cfg(test)]
mod steer_factor_tests {
    use super::steer_factor;

    /// The table at 0x4A2950. Everything it does not name is 1.0 — including every car on every
    /// track it has no entry for, which is what the port used to get wrong by applying 0.85
    /// everywhere.
    #[test]
    fn the_table_is_only_a_handful_of_pairs() {
        // the common case
        assert_eq!(steer_factor("alps", "993", false), 1.0);
        assert_eq!(steer_factor("autobahn", "993", false), 1.0);
        assert_eq!(steer_factor("castle", "356", false), 1.0);

        // the race cars, per track
        assert_eq!(steer_factor("autobahn", "GT2", false), 0.85);
        assert_eq!(steer_factor("castle", "GT2", false), 0.80);
        assert_eq!(steer_factor("monaco2", "935", false), 0.85);

        // castle's three tiers of road car
        assert_eq!(steer_factor("castle", "996T", false), 0.85);
        assert_eq!(steer_factor("castle", "996", false), 0.90);
        // the family key is compared case-insensitively, so the catalogue's `boxster` matches
        assert_eq!(steer_factor("castle", "boxster", false), 0.90);
        assert_eq!(steer_factor("CASTLE", "BOXSTER", false), 0.90);

        assert_eq!(steer_factor("monaco2", "928", false), 0.925);

        // two entries only exist when the track is driven backwards
        assert_eq!(steer_factor("monaco1", "GT1", false), 1.0);
        assert_eq!(steer_factor("monaco1", "GT1", true), 0.85);
        assert_eq!(steer_factor("monaco3", "930T", false), 1.0);
        assert_eq!(steer_factor("monaco3", "930T", true), 1.10);
        assert_eq!(steer_factor("monaco3", "993", true), 1.0);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_catchup_band_only_bites_above_skill_0() {
        // the constants of 0x5CC378 / 0x5CC384: no effect at beginner, 2 % at medium, 5 % at hard
        assert_eq!(AiDriver::BAND_MULT[0], 1.0);
        assert_eq!(AiDriver::LAP_BAND[0], 1.0);
        assert!((AiDriver::BAND_MULT[1] - 0.98).abs() < 1e-6);
        assert!((AiDriver::BAND_MULT[2] - 0.95).abs() < 1e-6);
        // and the window tightens as the difficulty rises
        assert!(AiDriver::LAP_BAND[2] < AiDriver::LAP_BAND[1], "the window tightens as the difficulty rises");
    }
}

#[cfg(test)]
mod curve_factor_tests {
    use super::{class_tier, curve_factor, curve_factor_dir};

    /// `0x4A2BC0`'s five tiers, including the two families that drop a tier on alps only.
    #[test]
    fn the_class_tiers_are_the_five_the_chain_assigns() {
        for f in ["356", "356A", "356B"] {
            assert_eq!(class_tier(f, "canyon"), 1, "{f}");
        }
        for f in ["550A", "928", "930T", "964"] {
            assert_eq!(class_tier(f, "canyon"), 2, "{f}");
        }
        for f in ["914", "944", "959", "965T"] {
            assert_eq!(class_tier(f, "canyon"), 3, "{f}");
        }
        for f in ["993", "993T", "996", "996T", "GT2", "GT3", "BOXSTER"] {
            assert_eq!(class_tier(f, "canyon"), 4, "{f}");
        }
        // unnamed families take the seeded 5 — the GT1 and the 935 among them
        assert_eq!(class_tier("GT1", "canyon"), 5);
        assert_eq!(class_tier("935", "canyon"), 5);
        // …but 935 and GT2 are tier 1 on alps, and nowhere else (0x4A2C1F / 0x4A2C4B)
        assert_eq!(class_tier("935", "alps"), 1);
        assert_eq!(class_tier("GT2", "alps"), 1);
        assert_eq!(class_tier("GT2", "monaco1"), 4);
    }

    /// The four rows read instruction by instruction, and the unknown-track default.
    #[test]
    fn the_verified_rows_match_the_ladders() {
        // monaco1, 0x4A2F7C…0x4A2FB8
        assert_eq!(curve_factor("monaco1", "356"), 1.175);
        assert_eq!(curve_factor("monaco1", "964"), 1.22);
        assert_eq!(curve_factor("monaco1", "944"), 1.275);
        assert_eq!(curve_factor("monaco1", "993"), 1.325);
        assert_eq!(curve_factor("monaco1", "GT1"), 1.5);
        // alps, 0x4A37F5…0x4A384E — the `jl` at 0x4A3839 gives tiers 3 and 4 the same value
        assert_eq!(curve_factor("alps", "356"), 1.0);
        assert_eq!(curve_factor("alps", "964"), 1.15);
        assert_eq!(curve_factor("alps", "944"), 1.2);
        assert_eq!(curve_factor("alps", "993"), 1.2);
        assert_eq!(curve_factor("alps", "GT1"), 1.3);
        // and on alps a 935 is tier 1, so it gets the slowest row
        assert_eq!(curve_factor("alps", "935"), 1.0);
        // autobahn, 0x4A3A9F…0x4A3AC6 — the `jl` puts tiers 2 and 3 together
        assert_eq!(curve_factor("autobahn", "964"), 1.1);
        assert_eq!(curve_factor("autobahn", "944"), 1.1);
        assert_eq!(curve_factor("autobahn", "993"), 1.2);
        // industrial, 0x4A45AC — only tier 5 is not 1.0
        assert_eq!(curve_factor("industrial", "993"), 1.0);
        assert_eq!(curve_factor("industrial", "GT1"), 1.1);
        // an unknown track is 1.0 for everyone (0x4A45C5)
        assert_eq!(curve_factor("skidpad", "GT1"), 1.0);
    }

    /// Only monaco3 changes with the direction (0x4A311A backwards, 0x4A3258 forwards).
    #[test]
    fn only_monaco3_is_direction_dependent() {
        for t in ["monaco1", "alps", "canyon", "industrial"] {
            for f in ["356", "993", "GT1"] {
                assert_eq!(curve_factor_dir(t, f, false), curve_factor_dir(t, f, true), "{t}/{f}");
            }
        }
        assert_eq!(curve_factor_dir("monaco3", "356", false), 1.2);
        assert_eq!(curve_factor_dir("monaco3", "356", true), 1.15);
        assert_eq!(curve_factor_dir("monaco3", "944", true), 1.2);
    }
}

#[cfg(test)]
mod pull_over_tests {
    use super::pull_over_target;
    use crate::race::SliceTable;
    use crate::test_support::Road;
    use glam::Vec3;

    /// A straight road along +z, side A narrow (1 lane of 2 m) and side B wide (2 lanes of 4 m).
    fn straight() -> SliceTable {
        let road = Road { lane_mask: 0, lanes_a: 1, lanes_b: 2, width_a: 6.0, width_b: 11.0, lane_width_a: 2.0, lane_width_b: 4.0 };
        crate::test_support::straight_of(64, road)
    }

    /// On a straight the cross product is 0, so the car goes to side A — and side A's 2 m is
    /// under 5, so the offset is scaled to 10 m (0x40C7F8…0x40C809), not doubled.
    #[test]
    fn a_straight_pulls_over_to_side_a_at_ten_metres() {
        let t = straight();
        let mut off = 0.0;
        // 20 m/s → n = 10 slices ahead
        let p = pull_over_target(&t, 5, None, false, 20.0, &mut off);
        assert_eq!(off, -10.0);
        let s = t.add_graph(5, 10, None);
        assert!((p - (t.slices[s].centre - Vec3::new(10.0, 0.0, 0.0))).length() < 1e-4, "{p}");
        // the chosen side is then only widened: side A is −2, so min(−10, −2) keeps −10
        pull_over_target(&t, 5, None, false, 20.0, &mut off);
        assert_eq!(off, -10.0);
    }

    /// A positive offset grows to side B (0x40C6C6…0x40C6E7).
    #[test]
    fn an_offset_only_widens() {
        let t = straight();
        let mut off = 3.0;
        pull_over_target(&t, 5, None, false, 0.0, &mut off);
        assert_eq!(off, 8.0, "max(3, 4·2)");
    }

    /// Backwards the port's table is reversed (lateral negated, A/B swapped), so the original's
    /// side A of a slice is the port's side B: the same world point comes out.
    #[test]
    fn backwards_lands_on_the_originals_side() {
        let t = straight().reversed();
        let mut off = 0.0;
        // c = 0·(−1) = −0: not below 0, so the original's side A — its 1 lane of 2 m → −10
        let s0 = 40;
        let p = pull_over_target(&t, s0, None, true, 20.0, &mut off);
        assert_eq!(off, -10.0);
        // the original's lateral is +x, so the point is 10 m to −x of the slice 10 ahead
        let s = t.add_graph(s0, 10, None);
        assert!((p - (t.slices[s].centre - Vec3::new(10.0, 0.0, 0.0))).length() < 1e-4, "{p}");
    }
}

/// Refactor guard (written before the `TrackId` / `FamilyKey` refactor): the whole
/// cross product track x family x direction through the public string APIs, hashed on the f32
/// bits. Includes mixed case, an unknown track / family and the empty string.
#[cfg(test)]
mod track_family_table_pin {
    use super::{curve_factor_dir, steer_factor};
    use crate::zones::{width_divisor, zone_mult, zones_for};

    pub const TRACKS: &[&str] = &[
        "monaco1", "monaco2", "monaco3", "monaco4", "monaco5", "alps", "autobahn", "canyon", "castle", "coastal", "farmland", "foothills", "forest", "industrial",
        "ALPS", "Castle", "MoNaCo3", "skidpad", "", "castle2", "forestx", "monaco6", "alp",
    ];
    pub const FAMILIES: &[&str] = &[
        "356", "356A", "356B", "935", "GT1", "GT2", "GT3", "550A", "928", "930T", "964", "914", "944", "959", "965T", "993", "993T", "996", "996T", "boxster", "BOXSTER", "Boxster",
        "gt2", "930t", "911", "", "xyz", "3560",
    ];

    pub fn fnv(h: &mut u64, bytes: &[u8]) {
        for b in bytes {
            *h = (*h ^ *b as u64).wrapping_mul(0x0100_0000_01b3);
        }
    }

    #[test]
    fn the_track_family_tables_are_pinned() {
        let mut h: u64 = 0xcbf2_9ce4_8422_2325;
        for t in TRACKS {
            for f in FAMILIES {
                for back in [false, true] {
                    fnv(&mut h, &steer_factor(t, f, back).to_bits().to_le_bytes());
                    fnv(&mut h, &curve_factor_dir(t, f, back).to_bits().to_le_bytes());
                }
            }
            fnv(&mut h, &width_divisor(crate::track_id::TrackId::from_name(t)).to_bits().to_le_bytes());
            for back in [false, true] {
                fnv(&mut h, &(zones_for(t, back).len() as u32).to_le_bytes());
                for s in 0..3000usize {
                    fnv(&mut h, &zone_mult(t, back, s).to_bits().to_le_bytes());
                }
            }
        }
        assert_eq!(h, 15609029976206145371, "pinned hash of the track / family tables (width_divisor for \"castle2\" / \"forestx\" is 12: 0x4A2DC0 compares whole names)");
    }
}
