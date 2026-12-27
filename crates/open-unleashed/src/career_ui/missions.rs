//! Factory Driver: the mission's launch, its opponent, its result and the text view's page (`CareerUi`).

use super::*;

impl CareerUi {
    /// Start the current Factory Driver mission (or accept a due promotion).
    pub fn activate_mission(&mut self) -> Option<StartRequest> {
        if self.career.promotion_due(&self.tables).is_some() {
            if let Some(car) = self.career.accept_promotion(&self.tables) {
                self.message = format!(
                    "PRIZE CAR ACCEPTED: {}",
                    self.tables
                        .car(car)
                        .map(|c| c.display_name.to_string())
                        .unwrap_or_default()
                );
            }
            return None;
        }
        // every mission done: none — unless `NFS_MISSION` names one (`mission_request`)
        let idx = match self.career.current_mission(&self.tables) {
            Some(i) => i,
            None if nfs_game::config::cfg().nfs_mission.as_str().is_some() => 0,
            None => return None,
        };
        self.mission_request(idx)
    }

    /// The livery `FECar::init` 0x4EEBA0 stores for mission `m`'s car (0x51AA50, see `mission_request`):
    /// the paint and the decal number (`+0xBE`, signed). Both the race car and the factory-drive
    /// screen's one FE car (`[0x69C8C8]`, built by 0x51AA60 → 0x4EE3B0 from the same block;
    /// `FactoryDriver.Car`'s slots 29…34 read it back from `FECar+0x674…0x688`) wear it.
    pub fn mission_livery_of(m: &nfs_formats::career::Mission) -> (nfs_assets::car::Paint, i8) {
        let rgb = |c: [u8; 4]| [c[1], c[2], c[3]];
        let stripe = rgb((m.colour_index_bc as i32 as u32).to_be_bytes());
        let paint = rgb(m.colours[0]);
        let livery = nfs_assets::car::Paint { exterior: paint, stripe1: stripe, stripe2: stripe, interior: rgb(m.colours[4]), package: 0 };
        (livery, m.colour_index_be as i8)
    }

    /// Mission `idx`'s race as the type-9 launch builds it (0x4EB470 / 0x4ECDF0 / 0x4EC040 /
    /// 0x4ECF00 over the record 0x51AE80 returns), marked pending. `NFS_MISSION=<idx>` overrides the
    /// mission (smoke runs).
    pub fn mission_request(&mut self, idx: usize) -> Option<StartRequest> {
        let idx = nfs_game::config::cfg().nfs_mission
            .as_str()
            .and_then(|v| v.parse::<usize>().ok())
            .filter(|i| *i < self.tables.missions.len())
            .unwrap_or(idx);
        let m = self.tables.missions.get(idx)?.clone();
        let car = self.tables.car_or_first(m.car_id as u16)?.clone();
        if car.sim.is_empty() {
            self.message = "MISSION CAR HAS NO SIMULATION DATA".into();
            return None;
        }
        let Some(track) = self.tables.track(m.track_id) else {
            self.message = format!("UNKNOWN TRACK {}", m.track_id);
            return None;
        };
        // 0x51AA50 (0x51AAB9…0x51AB62) hands the car constructor 0x4EE3B0 → FECar::init 0x4EEBA0 the
        // record's dwords byte-swapped (`b0<<24|b1<<16|b2<<8|b3`, i.e. 0xAARRGGBB with the file's byte 0
        // the alpha): ExtColour = `+0xA0`, IntColour = `+0xB0`, S1 = S2 = the sign-extended i16
        // `+0xBC`, PackageNum literal 0, DecalNum = the sign-extended i16 `+0xBE`; 0x4EEBA0 stores
        // them at FECar+0x674…0x688 untouched (no "default" test: `ff000000` is a black paint).
        let (livery, decal) = Self::mission_livery_of(&m);
        let parts: Vec<Part> = m
            .parts
            .iter()
            .filter_map(|id| self.tables.parts.iter().find(|p| p.id == *id).cloned())
            .collect();
        // The mission opponents' own cars are built through the same constructor as a used-car-market
        // car (`0x4EC1A0` read 2026-09-27: `call 0x4f4360` for the record, then the identical paint
        // set / interior / package / decal draw as `0x4F82C0` — `nfs_game::career::used_car_trim`,
        // `career.md` §10.5a). 0x4EC1A0 draws the paint set and interior from the front end's
        // 0x538040 (`FeRng`) and the package/decal rolls from the CRT `rand()` 0x5A17C9
        // (`glints::crt_rand`), each from its own stream as here. Both are clock-seeded in the
        // original (0x4E3182 / 0x418100), so the values are unobservable; the streams are a fresh
        // clock-seeded `FeRng` per call and the layout's shared CRT state.
        let mut fe_rng = nfs_game::opponents::FeRng::from_clock();
        let mut rand = move || fe_rng.next_u32();
        let mut crt_draw = || nfs_game::layout::glints::crt_rand() as u32;
        let opponents: Vec<CareerOpponent> = m
            .opponents
            .iter()
            .filter_map(|(per, car_id)| self.mission_opponent(*per, *car_id, &mut rand, &mut crt_draw))
            .collect();
        let scene_suffix = m
            .scene_file(&track.file)
            .map(|f| f[track.file.len()..].to_string());
        self.pending = Some(PendingEvent {
            tournament: 0,
            event: 0,
            finale: false,
            garage_idx: None,
            mission: Some(idx),
            layout: false,
        });
        tracing::info!(
            mission = m.code,
            track = track.file,
            scene = ?scene_suffix,
            car = car.model,
            opponents = opponents.len(),
            // drawn per opponent (`0x4EC1A0` → `used_car_trim`, `career.md` §10.5a), not fixed
            decals = ?opponents.iter().map(|o| o.decal).collect::<Vec<_>>(),
            "mission start"
        );
        Some(StartRequest {
            track_file: track.file.clone(),
            car,
            paint: livery.exterior,
            laps: m.laps.max(1) as u32,
            backwards: m.backwards,
            mirror: false,
            opponents,
            parts,
            mission: Some(MissionStart {
                index: idx,
                mission: m.clone(),
                scene_suffix,
            }),
            traffic: CAREER_TRAFFIC[(m.traffic_level.max(0) as usize).min(3)],
            traffic_ids: None,
            player_grid: None,
            player_livery: Some((livery, decal)),
            skill: m.skill.clamp(0, 2) as u8,
        })
    }

    /// One mission opponent's car — `0x4EC1A0` (read 2026-09-27): the record from `0x4f4360`, then
    /// the same paint set / interior / package / decal draw as a used-car-market car (`0x4F82C0`,
    /// `nfs_game::career::used_car_trim`, `career.md` §10.5a), in that order. `rand` is the front
    /// end's `0x538040` (the paint set and interior), `crt` the C runtime's `rand()` 0x5A17C9 (the
    /// package and decal rolls) — the original's two generators (0x4F82EA…0x4F8452).
    pub(super) fn mission_opponent(&self, per: i16, car_id: i16, rand: &mut impl FnMut() -> u32, crt: &mut impl FnMut() -> u32) -> Option<CareerOpponent> {
        let car = self.tables.car_or_first(car_id as u16)?.clone();
        if car.sim.is_empty() {
            return None;
        }
        let skill = self
            .tables
            .personalities
            .iter()
            .find(|p| p.id == per)
            .map(|p| p.skill)
            .unwrap_or([[1.0, 0.0]; 4]);
        let (paint_set, trim) = nfs_game::career::used_car_trim(car.paint_sets.len(), car.interior_colours.len(), self.tables.package_count, rand, crt);
        let paint = car.paint_sets.get(paint_set as usize).map(|p| p.colours[0]).unwrap_or([0x20, 0x40, 0xC0]);
        let livery = Some(nfs_assets::car::Paint::drawn(&car, paint_set as usize, trim.interior as usize, trim.package as u32));
        Some(CareerOpponent {
            car,
            paint,
            livery,
            name: self.tables.driver_name(per),
            difficulty: 1.0,
            skill,
            grid: None,
            personality: per,
            parts: Vec::new(),
            decal: trim.decal as i32,
        })
    }

    /// Mission over: `passed` from `SkillTest::evaluate` / the race position.
    /// `text` is the result line the race's `HMissionSummary` chose (0x4293F0), and `driver` the
    /// name its `%s` takes.
    pub fn finish_mission(&mut self, idx: usize, outcome: MissionOutcome<'_>, text: Option<u32>, driver: &str) {
        let MissionOutcome { passed, time_ticks, cones, zones } = outcome;
        self.pending = None;
        let m = self.tables.missions[idx].clone();
        let pick = text;
        let promotion = self.career.record_mission(&self.tables, idx, passed);
        // 0x51AEF0's other three stores (0x51AF2B…0x51AF3E): time, average damage, smackables
        self.career.set_mission_stats(&self.tables, idx, Career::mission_stats_of(time_ticks, zones, cones));
        let secs = time_ticks as f32 / crate::TICKS_PER_SEC_F32;
        let mut msg = format!(
            "{}: {}  ({}:{:05.2}, {} CONES)  ",
            if passed { "PASSED" } else { "FAILED" },
            m.code.to_string(),
            (secs / 60.0) as u32,
            secs % 60.0,
            cones
        );
        if let Some(id) = pick {
            msg += &self.tables.strings.text(id).replacen("%s", driver, 1);
        }
        if let Some(stage) = promotion {
            msg += &format!("   STAGE {stage} COMPLETE: PROMOTION!");
        }
        self.message = msg;
    }

    pub(super) fn factory_sprites(&self, f: &BitmapFont, active: Option<u8>, out: &mut Vec<Sprite>) {
        let grey = [0.85, 0.85, 0.85, 1.0];
        let dim = [0.55, 0.55, 0.55, 1.0];
        let sel = |r: u8| {
            if active == Some(r) {
                [1.0, 0.75, 0.1, 1.0]
            } else {
                grey
            }
        };
        let done = self.career.missions.iter().filter(|r| **r == 1).count();
        let titles = [
            "JUNIOR TEST DRIVER",
            "TEST DRIVER",
            "CHIEF TEST DRIVER",
            "ACE TEST DRIVER",
        ];
        let rank = self.career.prize_taken.iter().filter(|t| **t).count().min(3);
        out.extend(f.sprites(
            &format!(
                "FACTORY DRIVER   {}   {}/{} MISSIONS",
                titles[rank],
                done,
                self.tables.missions.len()
            ),
            [0.08, 0.20],
            0.04,
            [0.9, 0.9, 1.0, 1.0],
        ));
        if let Some(p) = self.career.promotion_due(&self.tables) {
            let car = self
                .tables
                .car_or_first(p.prize_car as u16)
                .map(|c| c.display_name.to_string())
                .unwrap_or_default();
            out.extend(f.sprites(
                &format!("PROMOTION  < ACCEPT THE {car} >"),
                [0.08, 0.30],
                0.045,
                sel(0),
            ));
            for (i, line) in wrap(
                &self
                    .tables
                    .strings
                    .text(p.promotion_string_id)
                    .replace("%s", "DRIVER"),
                66,
            )
            .iter()
            .take(7)
            .enumerate()
            {
                out.extend(f.sprites(
                    line,
                    [0.08, 0.37 + i as f32 * 0.036],
                    0.026,
                    dim,
                ));
            }
        } else if let Some(idx) = self.career.current_mission(&self.tables) {
            let m = &self.tables.missions[idx];
            let title = self.tables.strings.text(m.title_string_id());
            out.extend(f.sprites(
                &format!(
                    "MISSION {}  < {} >",
                    m.code.to_string(),
                    title.to_string()
                ),
                [0.08, 0.30],
                0.045,
                sel(0),
            ));
            let car = self
                .tables
                .car_or_first(m.car_id as u16)
                .map(|c| c.display_name.to_string())
                .unwrap_or_default();
            let mut rules = vec![format!(
                "{} - {}",
                self.tables.track_name(m.track_id).to_string(),
                car
            )];
            if let Some(t) = m.time_limit_s {
                rules.push(format!("GOAL TIME {}:{:02}", t / 60, t % 60));
            }
            if let Some(ConeRule::PenaltySeconds(s)) = m.cone_rule {
                rules.push(format!("+{s} S PER CONE"));
            }
            if let Some(ConeRule::Limit(n)) = m.cone_rule {
                rules.push(format!("MAX {n} CONES"));
            }
            if let Some(d) = m.damage_limit_pct {
                rules.push(format!("DAMAGE UNDER {d}%"));
            }
            if let Some(r) = m.min_rank {
                rules.push(format!(
                    "FINISH {}",
                    if r == 1 {
                        "1ST".to_string()
                    } else {
                        format!("TOP {r}")
                    }
                ));
            }
            if m.laps > 1 {
                rules.push(format!("{} LAPS", m.laps));
            }
            let rule_lines = wrap(&rules.join("   "), 70);
            for (i, line) in rule_lines.iter().take(2).enumerate() {
                out.extend(f.sprites(line, [0.12, 0.36 + i as f32 * 0.035], 0.028, dim));
            }
            let y0 = 0.36 + rule_lines.len().min(2) as f32 * 0.035 + 0.02;
            out.extend(f.sprites(
                &format!("{}:", self.narrator_name(m.narrator).to_string()),
                [0.08, y0],
                0.028,
                grey,
            ));
            for (i, line) in wrap(
                &self
                    .tables
                    .strings
                    .text(m.intro_string_id)
                    .replace("%s", "DRIVER"),
                66,
            )
            .iter()
            .take(7)
            .enumerate()
            {
                out.extend(f.sprites(
                    line,
                    [0.08, y0 + 0.04 + i as f32 * 0.036],
                    0.026,
                    dim,
                ));
            }
        } else {
            out.extend(f.sprites("ALL MISSIONS COMPLETE", [0.08, 0.30], 0.045, sel(0)));
        }
        if !self.message.is_empty() {
            for (i, line) in wrap(&self.message, 70).iter().take(4).enumerate() {
                out.extend(f.sprites(
                    line,
                    [0.08, 0.72 + i as f32 * 0.033],
                    0.026,
                    [0.4, 1.0, 0.5, 1.0],
                ));
            }
        }
    }
}
