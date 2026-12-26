//! Starting a race: the front end's launch paths, the test drive, the career race and `start_race`.

use crate::*;

/// What [`App::load_assets`] loads: the track (`derby`: through [`App::derby_track`], which the cheat can turn into the skid pad), the
/// car's model with its body style (`variant`, `cabrio`, the parts' style overlay — `None`: the model as it comes) and the `.sim`
/// (`sim_default`: the empty name loads `"default"`); `failed` is the log text when one of the three is missing.
pub(crate) struct AssetRequest<'a> {
    pub(crate) track: &'a str,
    pub(crate) derby: bool,
    pub(crate) model: &'a str,
    pub(crate) style: Option<(i16, bool, Vec<[i16; 3]>)>,
    pub(crate) sim: &'a str,
    pub(crate) sim_default: bool,
    pub(crate) failed: &'static str,
}


pub(crate) use nfs_physics::specs::race_class;
impl App {
    /// Start the race the front end's own settings describe (the same path the text menu takes).
    /// The "evenstvn" name-box code, cheat bit 3: the launch's per-car routine 0x4EEDA0 sends every
    /// car but a traffic one (kind 4) `.SIM` 0x13E = `"993coupe36"` and the model 0x13F = `"993"`
    /// in place of the record's own `+0xB5` / `+0x119` (0x4EEE9B…0x4EEEC6) — the player's car, the
    /// opponents and the cops all become 993 coupés; everything else of the record stays.
    pub(crate) fn cheat_993(&self, mut car: nfs_formats::fedata::CarCatalogEntry) -> nfs_formats::fedata::CarCatalogEntry {
        if self.cheat_bits & CHEAT_993 != 0 {
            car.model = "993".to_string();
            car.sim = "993coupe36".to_string();
        }
        car
    }

    /// The "Smash Up" name-box code, cheat bit 7 (`nfs_game::cheats`): after every mode's own
    /// options the launch appends `DERBY` 0x1B = 1, `LINEAR_TRACK` 0x1D = 0, `RACE_TYPE` 0x10 = **3**
    /// (the lap knockout), `TRACK_NAME` 0x10F = `"Skidpad"`, `DAMAGE` 0x20 = 1 and `NOCOLLISION`
    /// 0x29 = 0 (0x4ED7D9…0x4ED841), so whatever was chosen runs as a lap knockout on the skid pad
    /// with the mode's own lap count. `DERBY` itself is read by the network grid spacing
    /// (`modes.md` §1), by `Damage` 0x494500 (×1.5 instead of ×0.5, 0x49452F — `Vehicle::derby`),
    /// by the lap-knockout pass 0x416407 (a car with all eight ring zones over 30 is out — not
    /// carried) and by `HPosition` 0x42B2D5 (not carried); this port's races always take damage.
    /// *(Corrected 2026-09-26: this said the grid was its only reader.)*
    pub(crate) fn derby_track(&mut self, track: &str) -> String {
        if self.cheat_bits & CHEAT_DERBY == 0 {
            return track.to_string();
        }
        self.ko.quick_knockout = true;
        "skidpad".to_string()
    }

    /// **The track, the car and its `.sim`, loaded in the order every launch path loads them** (the track through
    /// [`App::derby_track`] when `derby`, then the car's model with its body style, then the `.sim`), logging
    /// the three results under `failed` when any of them is missing: `None` then. `derby_track` is the only
    /// write to `self`.
    pub(crate) fn load_assets(&mut self, req: AssetRequest<'_>) -> Option<(TrackAssets, CarAssets, nfs_formats::sim::CarSim)> {
        let track = if req.derby { let derby = self.derby_track(req.track); TrackAssets::load(&self.paths, &derby) } else { TrackAssets::load(&self.paths, req.track) };
        let car = CarAssets::load(&self.paths, req.model).map(|c| match req.style {
            Some((variant, cabrio, overlay)) => c.with_style(variant).with_cabrio(cabrio).with_style_overlay(overlay),
            None => c,
        });
        let sim = CarAssets::load_sim(&self.paths, if req.sim_default && req.sim.is_empty() { "default" } else { req.sim });
        match (track, car, sim) {
            (Ok(t), Ok(c), Ok(sim)) => Some((t, c, sim)),
            (t, c, s) => {
                tracing::error!(track = ?t.err(), car = ?c.err(), sim = ?s.err(), "{}", req.failed);
                None
            }
        }
    }

    /// The tail every launch path ends on: the renderer and the window go to [`App::start_race`] (the clock at 0). The
    /// launch is called from the event loop with both in `self`; without them (a bug elsewhere) it logs and stops
    /// where it used to panic on an `unwrap`.
    pub(crate) fn hand_over_to_race(&mut self, event_loop: &LoopCtl) {
        let (Some(renderer), Some(window)) = (self.renderer.take(), self.window.take()) else {
            tracing::error!("race launch without a renderer / window");
            return;
        };
        self.tick = 0;
        self.start_race(renderer, Some(window), event_loop);
    }

    /// **The start check 0x4D5730(0) for `Game.GameType` 5** (`TESTDRIVE` 0x5060D0, called at
    /// 0x506119): its tests in its order, each refusal returning 0, no launch:
    ///
    /// * **825** (0x4D57E2…0x4D586D): `zMergedList.Car`'s record not on the racing list
    ///   (0x4F4450); `id` is the record this port's test drive races for it (the garage
    ///   selection, `start_test_drive`);
    /// * **813** (0x4D59EA → 0x4D59F3…0x4D5A9A): `OwnedCars.Car`'s id (slot 0x90, `movsx` of word
    ///   `+0`) not among the selected tournament's (0x503310) eligible ids (0x504A70) →
    ///   `Game.GameType` = 4 (0x4D5A5F), one-button **813**;
    /// * **858** (0x4D5AA3…0x4D5B06): another tournament part-way through (0x504B60) and
    ///   `[screen+0x174]` clear → two-button **858** kept at `[screen+0x170]`. Its "yes" (the
    ///   screen's tick 0x4D2C72…0x4D2CA3) sets `+0x174`, runs 0x504BD0 and the check again, with
    ///   `Game.GameType` 4 by then (0x5060D0 put it back at 0x506128): a tournament race, not the
    ///   test drive, which is the port's `DialogFor::TournamentReset` answer.
    ///
    /// Passed, type 5 goes to the launch with no fee test and no 0x503940 (0x4D58FB: type 4 only).
    fn start_check_test_drive(&mut self, id: u16) -> bool {
        if !self.start_check_825(id) {
            return false;
        }
        let Some(cu) = self.career.as_ref() else { return true };
        let Some(t) = cu.current() else { return true };
        let sel = garage_sel(cu);
        let restricted = !cu.career.eligible_garage(t).contains(&sel);
        let partial = !cu.reset_confirmed && cu.career.partial_elsewhere(&cu.tables, t.id);
        use nfs_game::dialog::DialogKind;
        if restricted {
            tracing::info!("start check 0x4D5730 (type 5): the car does not meet the tournament's restrictions (0x504A70) - notice 813, no launch");
            self.fe_raise_dialog(DialogKind::One, 813, [0, 0], DialogFor::Notice);
            return false;
        }
        if partial {
            tracing::info!("start check 0x4D5730 (type 5): another tournament is part-way through (0x504B60) - dialog 858, no launch");
            self.fe_raise_dialog(DialogKind::Two, 858, [0, 0], DialogFor::TournamentReset);
            return false;
        }
        true
    }

    /// A test drive, `Game.GameType` 6 / 7 / 8. The car is 0x4EB710's per type — 6 a new
    /// `DealerCar.Car`, built fresh (0x4EB7C3…0x4EB859), 7 `UsedCar.Car` and 8 `OwnedCars.Car`,
    /// each the record as it stands (0x4EB7A6, 0x4EB85E → 0x4EB727); the race is 0x4FC0B0's for
    /// 6…8 — `Track1.Track`, one lap, forward, **five** traffic cars — with **no** opponents
    /// (0x4ECF00) and no cops.
    pub(crate) fn start_test_drive(&mut self, game_type: u8, event_loop: &LoopCtl) {
        if self.fe.menu.is_none() {
            return;
        }
        // `prerace.lay`'s `TESTDRIVE` (0x5060D0) runs the start check 0x4D5730(0) at 0x506119
        // before the launch; refused, it puts `Game.GameType` back to 4 (0x506122), which the
        // port's front end never left. APPROXIMATION: the 825 test takes the garage record type 5 races
        // (below) in place of `zMergedList.Car`'s record (0x4D57E2), which the port does not keep for type 5.
        if game_type == game_type::TOURNAMENT_TEST_DRIVE {
            let id = self.career.as_ref().and_then(|c| c.career.garage.get(garage_sel(c))?.record(&c.tables).map(|r| r.id));
            if let Some(id) = id
                && !self.start_check_test_drive(id)
            {
                return;
            }
        }
        let Some(m) = self.fe.menu.as_ref() else { return };
        // 0x4FC0B0's arms for the two tournament drives (`modes.md` §2): 5 is `prerace.lay`'s
        // `TESTDRIVE` (0x5060D0) on the event `Tournament.RemainingTracks` has selected, and 11 is
        // `VictoryRoom.lay`'s (0x506C70) on the finale's event (0x504990) — the track, its laps
        // (0 → 1), `evt+0x3A4` / `+0x3A5` reverse / mirror; traffic none for 5 and for 11 the
        // tournament's, as a mode-4 race takes it (count of `trn+0x382` if `trn+0x380`, else
        // `{0, 2, 4, 8}[trn+0xE0]`); no opponents for either (0x4ECF00)
        let event: Option<(String, u32, bool, bool, u32, Option<Vec<u16>>)> = match game_type {
            game_type::TOURNAMENT_TEST_DRIVE | game_type::FINALE_TEST_DRIVE => self.career.as_ref().and_then(|c| {
                let t = if game_type == game_type::FINALE_TEST_DRIVE { c.career.finale_tournament(&c.tables)? } else { c.current()? };
                let done = c.career.tournaments.get(&t.id).map_or(0, |s| s.events.len());
                let ev = if game_type == game_type::FINALE_TEST_DRIVE {
                    t.events.get(done.min(t.events.len().saturating_sub(1)))?
                } else {
                    // `[0x691E7C]`, which 0x504F00 set to the row's undone event
                    t.events.get(c.career.remaining_event(t, self.fe.remaining_sel)?)?
                };
                let file = c.tables.track(ev.track_id)?.file.clone();
                let (traffic, ids) = if game_type == game_type::TOURNAMENT_TEST_DRIVE {
                    (0, None)
                } else {
                    match &t.custom_traffic {
                        Some(ids) => (ids.len() as u32, Some(ids.iter().map(|id| *id as u16).collect())),
                        None => (career_ui::CAREER_TRAFFIC[(t.traffic_level as usize).min(3)], None),
                    }
                };
                Some((file, ev.laps.max(1) as u32, ev.backwards, ev.direction_flag != 0, traffic, ids))
            }),
            _ => None,
        };
        if matches!(game_type, game_type::TOURNAMENT_TEST_DRIVE | game_type::FINALE_TEST_DRIVE) && event.is_none() {
            return;
        }
        let track_name = event.as_ref().map_or_else(|| m.track().to_string(), |e| e.0.clone());
        let (car, owned) = match game_type {
            // the finale is driven in its loaned prize car (0x4EB710 modes 10 / 11)
            game_type::FINALE_TEST_DRIVE => {
                let Some(car) = self.career.as_ref().and_then(|c| {
                    let t = c.career.finale_tournament(&c.tables)?;
                    c.tables.car_or_first(t.prize_car as u16).cloned()
                }) else { return };
                (car, None)
            }
            // a new car's test drive is the dealership's car in a career, in the rows chosen on it
            game_type::DEALER_TEST_DRIVE => {
                let Some(car) = self.dealer_car().or(m.car()).cloned() else { return };
                (car, None)
            }
            game_type::USED_TEST_DRIVE => {
                let Some(o) = self.used_car().cloned() else { return };
                let Some(car) = self.career.as_ref().and_then(|c| o.record(&c.tables)).cloned() else { return };
                (car, Some(o))
            }
            _ => {
                let Some(c) = self.career.as_ref() else { return };
                let Some(o) = c.career.garage.get(c.car_sel).cloned() else { return };
                // the garage object's own record (0x4EB710 hands 0x4EEDA0 the `FECar`, 0x4EB8A2)
                let Some(car) = o.record(&c.tables).cloned() else { return };
                (car, Some(o))
            }
        };
        let dealer = (game_type == game_type::DEALER_TEST_DRIVE && self.dealer_cars().is_some()).then_some(self.fe.dealer);
        let paint_set = owned.as_ref().map_or(dealer.map_or(m.paint_idx, |d| d.paint), |o| o.paint_set as usize);
        let mut look = PlayerLook {
            paint: super::race_setup::exterior_paint(&car, paint_set),
            owned_paint: match (owned.as_ref(), dealer) {
                (Some(o), _) if !car.paint_sets.is_empty() => Some(Self::paint_of(&car, o)),
                (None, Some(d)) if !car.paint_sets.is_empty() => Some(Paint::owned(&car, d.paint, d.interior, 0, 0, 0)),
                (None, None) => Self::menu_custom_paint(m, &car),
                _ => None,
            },
            owned_decal: owned.as_ref().map(|o| o.trim.decal),
        };
        // a colour that is not a row (`OwnedCar::custom`) is the paint the race compares against
        if let Some(p) = look.owned_paint {
            look.paint = p.exterior;
        }
        let event = event.map(|(_, laps, rev, mir, traffic, ids)| (laps, rev, mir, traffic, ids));
        let rs = RaceSetup::test_drive(event, look, self.race_setup());
        self.apply_race_setup(rs);
        // the player's `nfs5.car` record is the car 0x4EB710 took for this type — what the dash
        // calibration and the replay's car read (`player_car_id`); until 2026-10-01 a test drive
        // kept the last race's record here (EV1 audit)
        self.set_player_car(&car);
        // `RACE_TYPE` 0 for 5…8 and 11: `Game.Difficutly` / `Game.Damage` (0x4EB56C), the camera list
        self.launch_skill_damage(game_type, self.race_skill, false);
        let car = self.cheat_993(car);
        // a record car's parts write the style overlay (0x49C5F7), as in a career race
        let swaps: Vec<[i16; 3]> = match (owned.as_ref(), self.career.as_ref()) {
            (Some(o), Some(cu)) => o.parts.iter().filter_map(|id| cu.tables.parts.iter().find(|p| p.id == *id)).flat_map(|p| p.geometry_swaps.iter().copied()).collect(),
            _ => Vec::new(),
        };
        // the start check said yes: the hand-off and the front end's exit (0x4D5B53, 0x4D2DE0)
        self.fe_launch_handoff();
        // 0x4D52EA: the launch saves the profile once the start check said yes
        self.launch_save();
        tracing::info!(track = track_name, car = car.model, game_type, "front end: test drive");
        let req = AssetRequest { track: &track_name, derby: true, model: &car.model, style: Some((car.variant, car.cabrio, swaps.clone())), sim: &car.sim, sim_default: true, failed: "test drive load failed" };
        let Some((t, c, sim)) = self.load_assets(req) else { return };
        self.track = t;
        self.car = c;
        self.specs = self.player_specs(&sim, &car.sim);
        // a record car brings its parts, their wear and its setup, as a career race does
        if let (Some(o), Some(cu)) = (owned.as_ref(), self.career.as_ref()) {
            let parts: Vec<&nfs_formats::career::Part> = o.parts.iter().filter_map(|id| cu.tables.parts.iter().find(|p| p.id == *id)).collect();
            self.specs.apply_parts(&parts, &car.sim_family);
            self.specs.parts = nfs_game::career::installed_parts(&parts, Some(o));
            self.specs.apply_setup(&o.setup, self.player_automatic());
        } else {
            // no owned/career state: a freshly built catalogue car — its stock parts
            // (0x4EE9A0) and the constructor's neutral sliders (0x4EED2D) through 0x49CB50
            let table = self.fe_parts_table();
            let automatic = self.player_automatic();
            nfs_game::career::fold_fresh_car(&mut self.specs, &car.stock_parts, &table, &car.sim_family, automatic);
        }
        self.snd.sound_set = car.sound_set.clone();
        self.sim_name = car.sim.clone();
        self.dials = Some((car.dial_kmh, car.dial_mph, car.dial_tach));
        self.fe.test_drive = Some((game_type, owned));
        // `prerace`'s 0x5060D0 and `VictoryRoom`'s 0x506C70 write `Game.GameType` (5, 11);
        // 6…8 are the override `[0x5DC1C0]` the launch reads (0x50C110) — whether the
        // front end's own value keeps them afterwards is not read, so it is left alone
        if matches!(game_type, game_type::TOURNAMENT_TEST_DRIVE | game_type::FINALE_TEST_DRIVE) {
            self.fe.game_type = game_type;
        }
        self.fe.race_game_type = Some(game_type);
        self.fe.menu_template = self.fe.menu.take();
        self.fe.layout_preview = None;
        self.fe.layout_name = None;
        self.hand_over_to_race(event_loop);
    }

    /// The player's car-info record as the launch left it (`.TYPE`, the paint, the installed parts and their wear, the
    /// seventeen sliders): what [`CarSpecs::apply_parts`] / [`CarSpecs::apply_setup`] were last given for this
    /// race's car and `Car_raceInit`'s copy of `.PARTDAMAGE` (0x41085F). `None` for a network race (its own
    /// launch words ride in [`nfs_game::replay::NetSetup`]) and for a car no launch path folded.
    pub(crate) fn launch_player_record(&self) -> Option<nfs_game::replay::CarRecord> {
        if self.net.session.is_some() || self.replay_net.is_some() || (self.specs.applied_setup.is_none() && self.specs.applied_part_ids.is_empty()) {
            return None;
        }
        Some(nfs_game::replay::CarRecord {
            car_id: self.player_car_id.unwrap_or(self.car_id),
            paint: self.paint,
            name: self.player_name.clone(),
            decal: -1,
            parts: Some(self.specs.applied_part_ids.clone()),
            part_damage: self.specs.parts.iter().map(|p| p.carried).collect(),
            setup: self.specs.applied_setup,
            ..Default::default()
        })
    }

    /// A career race's setup from its [`career_ui::StartRequest`] — a tournament event, a
    /// finale or a Factory Driver mission — up to the point the race starts: the options 0x4ED5D0
    /// sends (laps, direction, traffic, grid, skill, the opponents), then the track, the car with
    /// its parts' style overlay, the `.sim` with the parts, their wear and the setup. `false` when
    /// the assets do not load; the event is no longer pending then. The callers start the race.
    pub(crate) fn load_career_race(&mut self, req: career_ui::StartRequest) -> bool {
        // the event's options, career police among them (`RaceSetup::career`; this path used to leave
        // `cops_enabled` at whatever the last menu race had)
        let rs = RaceSetup::career(&req, self.race_setup());
        self.apply_race_setup(rs);
        // the dials' calibration is the player's own `nfs5.car` record (a quick race's choice
        // used to linger here)
        self.set_player_car(&req.car);
        let car = self.cheat_993(req.car.clone());
        self.mission = req.mission.clone();
        self.skill = None;
        let overlay = req.parts.iter().flat_map(|p| p.geometry_swaps.iter().copied()).collect();
        let asset_req = AssetRequest { track: &req.track_file, derby: true, model: &car.model, style: Some((car.variant, car.cabrio, overlay)), sim: &car.sim, sim_default: false, failed: "career event load failed" };
        let Some((mut t, c, sim)) = self.load_assets(asset_req) else {
            if let Some(cu) = self.career.as_mut() {
                cu.pending = None;
            }
            self.career_opponents = None;
            return false;
        };
        if let Some(ms) = &req.mission
            && let Some(suffix) = &ms.scene_suffix
        {
            match t.load_scene(suffix) {
                Ok(Some(scene)) => {
                    self.skill = Some(SkillTest::from_scene(&scene, &t.name));
                    t.extra_scenes.push(scene);
                }
                other => {
                    tracing::error!(suffix, result = ?other.err(), "skill-test scene missing")
                }
            }
        }
        self.track = t;
        self.car = c;
        self.specs = self.player_specs(&sim, &car.sim);
        // the purchased parts, then the setup sliders — the order 0x49CB50 runs
        // them in, and both of them before anything reads the block
        // A car with no garage record behind it and no parts of its own (the era finale's
        // loaned prize car) is a freshly built `FECar`: its stock parts (0x4EE9A0) and the
        // neutral sliders (0x4EED2D) go through 0x49CB50 — `fold_fresh_car`.
        let fresh_stock = req.parts.is_empty()
            && self.career.as_ref().is_some_and(|cu| cu.pending.as_ref().is_none_or(|p| p.garage_idx.is_none()));
        let grip_ratio = if fresh_stock {
            0.0
        } else {
            self.specs.apply_parts(&req.parts.iter().collect::<Vec<_>>(), &car.sim_family)
        };
        tracing::debug!(parts = req.parts.len(), grip_ratio, "parts applied");
        if fresh_stock {
            let table = self.fe_parts_table();
            let automatic = self.player_automatic();
            nfs_game::career::fold_fresh_car(&mut self.specs, &car.stock_parts, &table, &car.sim_family, automatic);
        } else if let Some(cu) = &self.career {
            // the installed-part list `car+0x768` the damage getters walk, each part
            // with its own zone mask and the damage it carries from earlier races
            let owned = cu
                .pending
                .as_ref()
                .and_then(|p| p.garage_idx)
                .and_then(|i| cu.career.garage.get(i));
            self.specs.parts = nfs_game::career::installed_parts(
                &req.parts.iter().collect::<Vec<_>>(),
                owned,
            );
            // …and the car-setup screen's seventeen sliders reach the block
            // here, as 0x49D290 folds them in out of the per-player record — the owned
            // car's own, else the constructor's neutral ones (a mission's car is a fresh
            // `FECar`, 0x4EED2D). `automatic` is `carinfo+0xC`, the manual ×1.05 of 0x49D733
            self.specs.apply_setup(owned.map_or(&nfs_game::career::CAR_SETUP_DEFAULT, |o| &o.setup), self.player_automatic());
        }
        self.snd.sound_set = car.sound_set.clone();
        self.sim_name = car.sim.clone();
        self.dials = Some((car.dial_kmh, car.dial_mph, car.dial_tach));
        true
    }

    /// **`PLAYGAME` for `Game.GameType` 4 on the layout front end** (`prerace.lay`,
    /// `tournament.lay`): the start check 0x4D5730 and the fee (`CareerUi::start_selected_event`,
    /// its dialogs raised by `fe_career_dialog`), then the race 0x4ED5D0 builds for the selected
    /// tournament's event in the garage car `OwnedCars.Car` — the car the race end credits
    /// (0x4EDE7A…0x4EDEA3) and whose own paint, trim and race number it wears, as a type-8 test
    /// drive's does. The front end is kept for the way back (`fe_after_race`), whose type-4
    /// branch reads the flags the launch and the filing leave (`CareerUi::race_flags`).
    /// Returns whether a race started.
    /// The era finale's launch from `VictoryRoom` (game type 10): the loaned prize car in its
    /// first paint set (0x4EB710), no garage car (`[0x690ADC] = 0`, 0x4EDEAA).
    fn start_finale_from_layout(&mut self, event_loop: &LoopCtl) -> bool {
        // the side state for the launch's save, which `start_finale` makes (0x4D52EA)
        self.sync_save_side_state();
        let Some(cu) = self.career.as_mut() else { return false };
        let Some(req) = cu.start_finale() else { return false };
        let skill = req.skill;
        // the start check said yes: the hand-off and the front end's exit (0x4D5B53, 0x4D2DE0)
        self.fe_launch_handoff();
        if !self.load_career_race(req) {
            return false;
        }
        self.launch_skill_damage(game_type::FINALE, skill, false);
        self.fe_hand_over(game_type::FINALE, event_loop)
    }

    pub(crate) fn start_tournament_from_layout(&mut self, event_loop: &LoopCtl) -> bool {
        // the side state for the launch's save, which `start_selected_event` makes (0x4D52EA)
        self.sync_save_side_state();
        let Some(cu) = self.career.as_mut() else { return false };
        if cu.career.garage.is_empty() {
            return false;
        }
        let g = garage_sel(cu);
        let row = self.fe.remaining_sel;
        let Some(req) = cu.start_selected_event(g, row) else { return false };
        let owned = cu.career.garage.get(g).cloned();
        let entry = owned.as_ref().and_then(|o| o.record(&cu.tables)).cloned();
        let skill = req.skill;
        // the start check said yes (813 / 858 / 857 passed, the fee paid): the hand-off and the
        // front end's exit (0x4D5B53, 0x4D2DE0)
        self.fe_launch_handoff();
        if !self.load_career_race(req) {
            return false;
        }
        self.launch_skill_damage(4, skill, false);
        if let (Some(o), Some(e)) = (owned.as_ref(), entry.as_ref())
            && !e.paint_sets.is_empty()
        {
            self.owned_paint = Some(Self::paint_of(e, o));
            self.owned_decal = Some(o.trim.decal);
        }
        self.fe_hand_over(game_type::TOURNAMENT, event_loop)
    }

    /// **`PLAYGAME` for `Game.GameType` 9** (`factorydriver.lay`, `factdone.lay`, both
    /// `canplaygame=1`): 0x4D5730 lets type 9 through without a check (0x4D57AA → 0x4D59EA →
    /// 0x4D5AA3, whose test is types 4 / 5 only) and the launch builds the mission 0x51AE80 picks —
    /// the first record whose result `+0xE8` is 0 (0x51AE99), **record 0 when every one is
    /// passed** (0x51AEAA) — in `FactoryDriver.Car` (0x4EB710), with 0x4EC040's mission options
    /// (`CareerUi::mission_request`, `load_career_race`). *(Until 2026-10-01 the layout front end
    /// had no type-9 launch: `PLAYGAME` on these screens raced the Quick Race's settings.)*
    fn start_mission_from_layout(&mut self, event_loop: &LoopCtl) -> bool {
        if self.career.is_none() {
            return false;
        }
        self.launch_save();
        let Some(cu) = self.career.as_mut() else { return false };
        let idx = cu.career.current_mission(&cu.tables).unwrap_or(0);
        let Some(req) = cu.mission_request(idx) else { return false };
        let skill = req.skill;
        // type 9 passes the start check unasked: the hand-off and the front end's exit (0x4D5B53, 0x4D2DE0)
        self.fe_launch_handoff();
        // 0x4EB51C…0x4EB544: `RACE_TYPE` 0 when any of the five `+0xD4` words is set, else 4
        let opponents = req.mission.as_ref().is_some_and(|m| m.mission.opponents.iter().any(|(per, _)| *per != 0));
        if !self.load_career_race(req) {
            return false;
        }
        self.launch_skill_damage(game_type::MISSION, skill, opponents);
        self.fe_hand_over(game_type::MISSION, event_loop)
    }

    /// **The front end hands over to the race it has just set up** — the career launches and a
    /// replay's: the menu kept aside for the way back (`leave_race`, `fe_after_race`), the race's
    /// `FEGAME_TYPE` (`race_game_type`), the layout screen dropped, then [`App::start_race`] on the
    /// window. `false` (nothing started) when the window is not here to take.
    pub(crate) fn fe_hand_over(&mut self, race_game_type: u8, event_loop: &LoopCtl) -> bool {
        self.fe.menu_template = self.fe.menu.take();
        self.fe.race_game_type = Some(race_game_type);
        self.fe.layout_preview = None;
        self.fe.layout_name = None;
        let (Some(renderer), Some(window)) = (self.renderer.take(), self.window.take()) else { return false };
        self.tick = 0;
        self.start_race(renderer, Some(window), event_loop);
        true
    }

    /// **0x4D52DE…0x4D52EA: the launch saves the profile** — `SaveInfo(getPlayerName(), picture)`
    /// on the way out of the front end after 0x4D5730 said yes, for **every** game type (the only
    /// branch before it is the knockout start, 0x4D52CB). The side state (series, playlist,
    /// settings) goes in as it stands. *(Until 2026-10-01 a test drive and a mission saved nothing,
    /// and a tournament or finale launch saved the career without the side state.)*
    pub(crate) fn launch_save(&mut self) {
        self.sync_save_side_state();
        if let Some(c) = self.career.as_mut() {
            c.save();
        }
    }

    /// **The quit saves the profile too** (`savegame.md` "ISS4-CAMSAVE"). The save of 0x4D52EA is
    /// not the launch's own: it sits in `FEApplication::run` 0x4D3420's tail, after the front-end
    /// loop 0x4D2DE0 (called at 0x4D5290) returns, and that loop ends for **every** hand-off
    /// `0x4D56E0(flag)` makes (`[fe+0xD4]` slot 4, `[fe+0xF4] = flag ? 0 : 1`). Every entry
    /// dispatch of 0x4D3420 jumps to 0x4D5207, and from there to 0x4D52EA the only branch is the
    /// knockout start (0x4D52CB `Game.GameType == 2`, 0x4DDF00 not running → 0x4DDF30); nothing
    /// tests `[fe+0xF4]` until the return (0x4D5594 … 0x4D55A0 `mov eax, [eax]`). Main (0x4B6C5B)
    /// quits on 1 (0x4B6C72 `cmp ebp, 1; je 0x4B6F68`). So `QUIT`'s yes (0x50CC53 → 0x4D56E0(0)),
    /// `REGISTERUSER` (0x51099F) and the update question's yes (0x4A596C) all write the profile —
    /// every option screen's state with it — before the program ends. *(The notes had 0x4D52EA as
    /// "the race launch" only, and the port's quit wrote nothing: an option changed and the game
    /// quit without a race was lost.)* The empty name (the chooser not answered) writes nothing
    /// (`CareerUi::name_loaded`, 0x4DEDB9). Only from the front end, once.
    pub(crate) fn fe_quit_save(&mut self) {
        if self.fe.quit_saved || self.vehicle.is_some() || self.fe.menu.is_none() {
            return;
        }
        self.fe.quit_saved = true;
        // 0x4D52CB…0x4D52D9: `Game.GameType` 2 with no series running starts one, quit or not
        if self.fe.game_type == game_type::KNOCKOUT && !self.ko.knockout.as_ref().is_some_and(|k| k.state.active) {
            // the draw 0x4E3160 reads `Game.Difficutly`, as at the launch
            if let Some(m) = self.fe.menu.as_ref() {
                self.race_skill = m.difficulty.min(2);
            }
            self.knockout_start();
        }
        tracing::info!("front end: the quit saves the profile (0x4D52EA)");
        self.launch_save();
    }

    /// **PLATFORM GLUE** — the host's quits the original did not have (its only way out was the
    /// menu's `QUIT`, and the start-up movies came before the front end): the window's close
    /// button, Cmd+Q, the system's termination. While a front-end screen is up they are that
    /// quit and save as it does ([`Self::fe_quit_save`]); in a race, a replay or the start-up
    /// movies nothing is written — the launch already saved what the front end had.
    pub(crate) fn host_quit_save(&mut self) {
        if self.intro.is_some() || self.fe.layout_preview.is_none() {
            return;
        }
        self.fe_quit_save();
    }

    /// **0x4EB470's `SKILL` (0x12) and `DAMAGE` (0x20)**, and the player car's camera list — what
    /// every launch writes afresh. The launch fills a new option buffer for every race (0x4ED5D0 →
    /// 0x4EB470 → 0x4ECDF0 → 0x4ECF00), so nothing of the last race's options survives in the
    /// original; the port's launch paths each write the fields themselves, and these three were
    /// written by the single-race path alone (EV1, 2026-10-01: an Evolution race after a Quick Race
    /// with damage off ran without damage, a test drive kept the last race's skill).
    ///
    /// `RACE_TYPE` by `Game.GameType` (jump table 0x4EB6C0: 0 → 0, 1 with cheat 5 at 0x4EB4FD;
    /// 1 → 3; 2, 4 → 2; 9 → 0 with opponents else 4, 0x4EB51C; 3, 5…8, 10, 11 → 0), then by
    /// `RACE_TYPE` (bytes 0x4EB704 → table 0x4EB6F0):
    /// * 0, 1, 3 — **0x4EB56C**: `SKILL` = type 9 ? mission `+0x56` (0x4EB57A) : `Game.Difficutly`
    ///   (0x4EB5A8); `DAMAGE` = `Game.Damage` (0x4EB5D5) — the finale (10) and every test drive too;
    /// * 2 — **0x4EB5DF**: type 2 `Game.Damage` / `Game.Difficutly`, else (type 4) the tournament's
    ///   `+0xE6` (0x4EB64F) and `DAMAGE` 1 (0x4EB659);
    /// * 4 — **0x4EB66B**: mission `+0x56`, `DAMAGE` 1.
    ///
    /// The 1648 bytes of the race car's own record (`player_car_rec`) when the catalogue's record of
    /// its id is not the same — a profile car carrying an edited or add-on record (`savegame.md`
    /// §4.7b), found among the loaded cars by its parsed record. `None` for a catalogue car.
    pub(crate) fn player_record_image(&self) -> Option<Vec<u8>> {
        use nfs_formats::fedata::CAR_RECORD_SIZE;
        use nfs_game::save::car::RECORD;
        let rec = self.player_car_rec.as_deref()?;
        let c = self.career.as_ref()?;
        if c.tables.car(rec.id) == Some(rec) {
            return None;
        }
        c.career.garage.iter().chain(&c.career.market).filter_map(|o| o.saved.as_deref()).find(|s| s.record == *rec)?.car.image.get(RECORD..RECORD + CAR_RECORD_SIZE).map(<[u8]>::to_vec)
    }

    /// The player car's specs from its `.sim` `sim` (named `sim_name`): `CarSpecs::from_sim` with the grip column of
    /// [`race_class`], then `.TINYCAR` (cheat bit 1) at the `.sim` load, 0x49C9B2.
    pub(crate) fn player_specs(&self, sim: &nfs_formats::sim::CarSim, sim_name: &str) -> CarSpecs {
        let mut specs = CarSpecs::from_sim(sim, race_class(sim_name));
        if self.cheat_bits & CHEAT_TINY != 0 {
            specs.apply_tinycar();
        }
        specs
    }

    /// The player car's `.CABRIODOWN` (`carinfo+0x50C`, id 0x24B) — the one word the race model's slot 19 roof
    /// line (`CarUpload::race_roof`, 0x43AE8E), the body `car_body` reads and the open-car test 0x443EE0
    /// ([`Self::player_car_open`]) all take.
    ///
    /// **Every front-end launch** (quick race, knockouts, Evolution, test drives, Factory Driver, network): its only
    /// writer is the launch's accessor dump (0x4ED5D0 → 0x4B7F10 at 0x4ED653 → slot 1 0x4BC3D0), which sends the
    /// **global** `Car.Roof` accessor (registered with 0x24B at 0x4F2666…0x4F2672; one value in the profile, not
    /// one per car) through its predicate 0x4F1E40: the car `CARSETTINGS.CAR` names (0x4B7AB0, slot 0x90) must
    /// have the convertible byte `+0x1BF`, else 0 is sent (no car: 0 too, 0x4F1E70). `CARSETTINGS.CAR` forwards by
    /// `Game.GameType` (0x4B88F0): 4 `OwnedCars.Car`, 9 `FactoryDriver.Car`, any other type `zMergedList.Car`
    /// ([`Self::car_settings_car`]) — so a dealer / used-car test drive (6 / 7 ride on the launch override 0x50C110,
    /// `Game.GameType` stays as the screens set it, 4 in Evolution) is gated on the garage car, not the car driven. 0x4EEDA0 sends 0x24B = 0 for every other car (kind ≠ 1,
    /// 0x4EEF0C…0x4EEF1A) and never for the player's; the mission record writes `.PASSENGER` 0x24C, not this.
    ///
    /// **A playback** runs the recording's word (`Replay_begin` 0x413CF0 copies the block back over `0x6573E8`).
    /// A file without it, and a launch with no front end (`fe = 0`, the command line and its `--career` /
    /// `--mission` glue: no dump, `.CABRIODOWN` stays what `fe.txt` names) take `Car.Roof`'s row (`NFS_CHOICE`)
    /// for a car whose own record has the convertible byte (TEST GLUE, what the port did for every race before).
    pub(crate) fn race_roof(&self) -> u32 {
        let playback = self.playback_running();
        let launch = match self.fe.race_game_type {
            Some(_) if !playback => RoofLaunch::FrontEnd { car_settings_convertible: self.car_settings_car().is_some_and(|e| e.cabrio) },
            _ => RoofLaunch::Glue { own_record_convertible: self.car.cabrio },
        };
        let recorded = if playback { self.replay.setup.cabrio_down } else { None };
        cabrio_down(recorded, launch, self.choice_index(choice::CAR_ROOF).map_or(0, |(i, _)| i as u32))
    }

    /// The car record `CARSETTINGS.CAR` answers with (`FECarSettingsCarAccessor`, slot 0x90 through the delegate
    /// 0x4B88F0 picks by `Game.GameType`, [`Self::car_settings_delegate`]). During the race the front end's menu is
    /// the one kept for the way back (`menu_template`).
    pub(crate) fn car_settings_car(&self) -> Option<&nfs_formats::fedata::CarCatalogEntry> {
        match self.car_settings_delegate() {
            "zMergedList.Car" => {
                let m = self.fe.menu.as_ref().or(self.fe.menu_template.as_ref())?;
                // the merged index in the garage half is the garage car (0x4F4DF0, as `logo_car`)
                if m.car_garage { self.garage_car().map(|(e, _)| e) } else { m.cars.get(m.car_idx) }
            }
            name => self.logo_car(Some(name), None),
        }
    }

    /// The player car's `.PASSENGER` (`carinfo+0x520`, id 0x24C) for slot 19's slot 59 (0x43AEC4…0x43AECC):
    /// 0x4EEDA0 writes it for the player (kind 1) in a Factory Driver mission only (`[esp+0x14C] == 9`), as
    /// `movzx byte [0x51AE80()+0x2A]`, the current mission record's byte (0x4EEF39…0x4EEF5A); otherwise the
    /// launch leaves the cleared block's 0. A playback runs the recording's word (0 for a file without it).
    pub(crate) fn race_passenger(&self) -> u32 {
        if self.playback_running() {
            return self.replay.setup.passenger.unwrap_or(0);
        }
        self.mission.as_ref().map_or(0, |m| u32::from(m.mission.passenger))
    }

    /// `0x443EE0` for the race's player car ([`nfs_game::camera::car_is_open`]): its `.tpg`
    /// `noroof` (`R3DCar+0x2BC`) or the `.CABRIODOWN` the race model was built with ([`Self::race_roof`]).
    pub(crate) fn player_car_open(&self) -> bool {
        nfs_game::camera::car_is_open(self.car.no_roof(), self.race_roof())
    }

    /// The race's player car: its id (`player_car_id`) and the record itself (`player_car_rec`) —
    /// the object 0x4EB710 hands 0x4EEDA0, whose own record the needles are read off.
    pub(crate) fn set_player_car(&mut self, car: &nfs_formats::fedata::CarCatalogEntry) {
        self.player_car_id = Some(car.id);
        self.player_car_rec = Some(Box::new(car.clone()));
    }

    /// The race car's own record ([`Self::set_player_car`]) while it is still the one of `player_car_id`;
    /// `None` when an id was set without it (then the catalogue's record of the id is the car's).
    pub(crate) fn player_record(&self) -> Option<&nfs_formats::fedata::CarCatalogEntry> {
        self.player_car_rec.as_deref().filter(|r| Some(r.id) == self.player_car_id)
    }

    /// The camera list: 0x4EB710 → 0x4EEDA0 appends `.CAMERA` from `Camera.1…4` for slot 0 at every
    /// launch (0x4EF02A…0x4EF0F5), whatever the type (`start_from_layout`'s own comment).
    pub(crate) fn launch_skill_damage(&mut self, game_type: u8, own_skill: u8, opponents: bool) {
        let menu = self.fe.menu.as_ref().or(self.fe.menu_template.as_ref());
        let (difficulty, damage) = menu.map_or((self.race_skill, self.road.damage_on), |m| (m.difficulty.min(2), m.damage));
        (self.race_skill, self.road.damage_on) = match game_type {
            game_type::TOURNAMENT => (own_skill, true),
            game_type::MISSION if opponents => (own_skill, damage),
            game_type::MISSION => (own_skill, true),
            _ => (difficulty, damage),
        };
        self.camera_cycle = self.fe.camera_list.iter().map(|&v| v as u16).collect();
    }

    /// `PLAYGAME` from the front end: in a hosted network game the host's room announces the start
    /// to the players first (0x48BF10, `0xB3`), then the launch goes on as any other, with 0x4B4DA0's
    /// network half (`net_launch_sync`) in front of it. **The order is the original's**: `0xB3`, then
    /// the stream (`0xBC`), then the barrier (`0xBD`).
    pub(crate) fn fe_start_game(&mut self, event_loop: &LoopCtl) {
        // the original's order (`network.md` §11.7): the room's `0xB3` (0x48BF10) first, then each
        // machine's launch - 0x4B4DA0 sends the stream and runs the barrier 0x48D6A0
        if !self.net_playgame() {
            return;
        }
        self.fe_net_launch(event_loop);
    }

    /// A launch past the room's checks (`net_playgame`): with a live link the hand-off and the front
    /// end's exit come first (0x4D5730 sends type 3 straight to 0x4D5B53, and 0x4B4DA0's stream and
    /// barrier run after the front end is over), then `net_launch_sync`, then the launch.
    pub(crate) fn fe_net_launch(&mut self, event_loop: &LoopCtl) {
        // the start check 0x4D5730's car tests (825 / 814), before its hand-off 0x4D5B53
        if !self.start_check_cars() {
            return;
        }
        if self.net.session.as_ref().is_some_and(|n| n.established()) {
            self.fe_launch_handoff();
        }
        self.net_launch_sync();
        self.start_from_layout(event_loop);
    }

    pub(crate) fn start_from_layout(&mut self, event_loop: &LoopCtl) {
        // `Game.GameType` 10 — `VictoryRoom`'s `PLAYGAME` — is the era finale (0x4D5730's type-10
        // arm to the launch, `CareerUi::start_finale`). *(Until 2026-09-27 the port ran the quick
        // race's single race here, so the finale could not be raced from the layout front end.)*
        if self.fe.game_type == game_type::FINALE && self.career.is_some() {
            self.start_finale_from_layout(event_loop);
            return;
        }
        // **Every `PLAYGAME` runs one start check, 0x4D5730, keyed on `Game.GameType`**
        // (`[0x690AAC]` through the accessor, 0x4D5750…0x4D577B): the handler 0x50CE90 calls it at
        // 0x50D274 whichever button was pressed — and the only `PLAYGAME` button the shipped
        // layouts carry is the bottom bar's (`bottombar.lay` `ID_PLAYGAMEBUTTON`). Type 4 (0x4D578C)
        // is the selected tournament's event in `OwnedCars.Car`, type 9 (0x4D57A7) the current
        // Factory Driver mission. *(Until 2026-10-01 only a press on a layout control took type 4
        // here, and nothing took type 9: the bottom bar's button on `tournament` / `prerace` raced
        // the Quick Race's track, car and opponents — user report EV1.)*
        if self.career.is_some() {
            match self.fe.game_type {
                game_type::TOURNAMENT => {
                    self.start_tournament_from_layout(event_loop);
                    return;
                }
                game_type::MISSION => {
                    self.start_mission_from_layout(event_loop);
                    return;
                }
                _ => {}
            }
        }
        if self.fe.menu.is_none() {
            return;
        }
        // `zMergedList.Car`'s own car — the garage half's own record while `car_garage` holds
        let Some(car) = self.logo_car(Some("zMergedList.Car"), None).cloned() else { return };
        // types 0…3 past the start check's car test (`start_check_cars`, 0x4D57E2 / 0x4D587F, run
        // by `fe_net_launch`): the hand-off and the front end's exit (0x4D5B53, 0x4D2DE0) — before
        // the knockout start and the save of the run's tail
        self.fe_launch_handoff();
        let Some(m) = self.fe.menu.as_ref() else { return };
        // **the car's camera list** — the launch chain's first per-car routine (0x4EB710 → 0x4EEDA0,
        // 0x4EBA4D) appends `.CAMERA` 0x148 for slot 0 from `Camera.1 … Camera.4` (0x4EF02A…0x4EF0F5),
        // after `fe.txt`'s `car[0].camera`, and 0x4B6560 keeps the last record of an id, so the list
        // the race's camera reads — `car[slot].camera[0…3]` at `[0x658294 + slot·0x580]`, slot 0:
        // 0x462F30 (0x46321B), 0x465790 (0x465827), 0x465A60 (0x465B72, `0x415AF2` passes 0) —
        // is the four accessors, not the file's four names. `network.md` §11.12c.
        self.camera_cycle = self.fe.camera_list.iter().map(|&v| v as u16).collect();
        // **0x4ED5D0 by `Game.GameType`** (`modes.md` §1, §2): 2 the knockout series' round, 1 the
        // Quick Knockout, anything else the single race. *(Until 2026-09-26 every layout launch
        // was a single race, so `knockout.lay` and `quickknockout.lay` raced as `QuickRace.lay`.)*
        let game_type = self.fe.game_type;
        // 0x4EBBA0's arm for 0 and 1: `OpponentCar.Car`'s choice and the player's
        // `zMergedList.Car` record feed 0x4F4FA0 (`quick_opponents` in the race set-up)
        self.opp_choice = m.opp_car as u32;
        // 0x4EB470: `SKILL = Game.Difficutly` for `RACE_TYPE` 0, 1, 3 outside mode 9 and for the
        // knockout series (mode 2) — every game type this launch takes. Before the series start,
        // whose driver draw 0x4E3160 reads it.
        self.race_skill = m.difficulty.min(2);
        self.set_player_car(&car);
        let track_name = match game_type {
            game_type::KNOCKOUT => {
                // 0x4D52CB: a series is started unless one is running (0x4DDF00 / 0x4DDF30)
                if !self.ko.knockout.as_ref().is_some_and(|k| k.state.active) {
                    self.knockout_start();
                }
                let Some(t) = self.knockout_round() else { return };
                t
            }
            _ => {
                let m = self.fe.menu.as_ref().expect("menu");
                let (t, rs) = if game_type == game_type::QUICK_KNOCKOUT {
                    // 1: `LoopedTrack.Track`, `RACE_TYPE` 3, `NUM_LAPS` = `NUMOPPONENTRACECARS` =
                    // `Game.NumKOOpponents` (0x4ECDF0 / 0x4ECF00, §4); no cops
                    let t = m.looped_track().to_string();
                    let rs = RaceSetup {
                        opponents: m.ko_opponents,
                        laps: m.ko_opponents.max(1),
                        cops_race: false,
                        cops_enabled: false,
                        quick_knockout: true,
                        ..RaceSetup::menu(m, self.race_setup())
                    };
                    (t, rs)
                } else {
                    let t = m.track().to_string();
                    // the single race, game type 0: the Fuzzyfuz code (bit 5) makes it the cops
                    // race — `RACE_TYPE` 1 (0x4EB4FD) and four cop cars (0x4ED0BC…0x4ED282)
                    // PORT-DEVIATION D72: or the Quick Race screen's police row (`Game.Police`) — the same path, ORed with the code
                    let cops_race = self.cheat_bits & CHEAT_COPS != 0 || (m.police && game_type == 0);
                    let rs = RaceSetup {
                        opponents: m.opponents,
                        laps: fe_laps(&m.circuits, &t, m.laps),
                        cops_race,
                        cops_enabled: m.cops || cops_race,
                        quick_knockout: false,
                        ..RaceSetup::menu(m, self.race_setup())
                    };
                    (t, rs)
                };
                self.apply_race_setup(rs);
                t
            }
        };
        let track_name = self.net_race_apply(track_name);
        // **0x4D52DE…0x4D52EA: the launch saves the profile** — `SaveInfo(getPlayerName(),
        // picture)` after the knockout start and before the front end hands over, so the file
        // carries the running series (and a tournament's running event, 0x503940)
        self.launch_save();
        let Some(m) = self.fe.menu.as_ref() else { return };
        let mut look = PlayerLook::from_menu(m, &car);
        // **A garage car brings its own colours and number** — 0x4EB710 hands 0x4EEDA0 the owned `FECar`
        // itself for `zMergedList.Car`'s garage half (0x4F4DF0 true → slot 0x8C, 0x4EB87A…0x4EB8A9), and
        // 0x4EEDA0 reads `.COLORCONFIG` / `.STRIPEPACKAGE` / `.RACENUMBER` from `FECar+0x674…0x688`
        // (0x4EEFBA, 0x4EF0FA…0x4EF13C), not from the colour combo a catalogue car's fresh `FECar` takes
        if m.car_garage
            && let Some((e, o)) = self.garage_car().filter(|(e, _)| !e.paint_sets.is_empty())
        {
            let p = Self::paint_of(&e, &o);
            look.paint = p.exterior;
            look.owned_paint = Some(p);
            look.owned_decal = Some(o.trim.decal);
        }
        self.apply_player_look(look);
        // (`quick_knockout` is the arm's own above — 1 true, 0 and 2 false —, and `derby_track`'s
        // Smash Up code sets it at the track load below; a `false` here, as it stood until
        // 2026-10-01, turned the Quick Knockout's lap cut off in every layout launch of type 1:
        // `racecfg` said `game_type=1 quick_knockout=false`)
        let car = self.cheat_993(car);
        // **A garage car in a layout race** (`Game.GameType` 0, 1, 2, 3): 0x4EB710 takes the owned
        // `FECar` itself for `zMergedList.Car`'s garage half (0x4F4DF0 true → slot 0x8C), not a
        // fresh one built from the catalogue record (0x4EE3B0), and 0x4EEDA0 kind 1 streams its
        // set-up `+0x6D0…` (0x4EF179…0x4EF32F) and its installed parts `+0x758` (`.PARTINDEX`,
        // 0x4EF3F3) exactly as for a career race — `.PARTDAMAGE` / `.DAMAGEZONES` are 0 for these
        // types (0x4EF3E6…0x4EF445). A catalogue car keeps what it had.
        let garage = if self.fe.menu.as_ref().is_some_and(|m| m.car_garage) {
            self.garage_car().zip(self.career.as_ref()).map(|((_, o), cu)| {
                let parts: Vec<nfs_formats::career::Part> = o.parts.iter().take(20).filter_map(|id| cu.tables.parts.iter().find(|p| p.id == *id)).cloned().collect();
                (parts, o.setup)
            })
        } else {
            None
        }
        .filter(|(parts, _)| !parts.is_empty());
        let swaps: Vec<[i16; 3]> = garage.iter().flat_map(|(parts, _)| parts.iter().flat_map(|p| p.geometry_swaps.iter().copied())).collect();
        tracing::info!(track = track_name, car = car.model, "front end: start race");
        let req = AssetRequest { track: &track_name, derby: true, model: &car.model, style: Some((car.variant, car.cabrio, swaps.clone())), sim: &car.sim, sim_default: true, failed: "load failed" };
        let Some((t, c, sim)) = self.load_assets(req) else { return };
        self.track = t;
        self.car = c;
        self.specs = self.player_specs(&sim, &car.sim);
        // the garage car's parts, then its sliders — 0x49CB50's order (`loaders.md` §1.3,
        // `physics.md` §3a), both before anything reads the block
        if let Some((parts, setup)) = &garage {
            let refs: Vec<&nfs_formats::career::Part> = parts.iter().collect();
            let before = (self.specs.top_speed, self.specs.final_drive, self.specs.grip, self.specs.gear_ratio[2]);
            let grip_ratio = self.specs.apply_parts(&refs, &car.sim_family);
            self.specs.parts = nfs_game::career::layout_race_parts(&refs);
            self.specs.apply_setup(setup, self.player_automatic());
            tracing::info!(
                parts = ?parts.iter().map(|p| p.id).collect::<Vec<_>>(), grip_ratio,
                setup = ?setup.map(|v| (v * 100.0).round() / 100.0),
                top_speed_before = before.0, final_drive_before = before.1, grip_before = before.2, first_gear_before = before.3,
                top_speed = self.specs.top_speed, final_drive = self.specs.final_drive, grip = self.specs.grip,
                first_gear = self.specs.gear_ratio[2],
                "layout race: the garage car's installed parts and set-up applied (0x4EEDA0 kind 1, 0x49CB50)"
            );
        }
        // **A network race's own catalogue car goes through the fold every other machine puts its
        // copy through.** 0x49CB50 folds the car's parts and its `carinfo` set-up into the block for
        // every car of the race, the player's included; the seat build in `start_race` does it from the
        // record the owner sent, and this is that build for the owner's own copy — from the record it
        // sent (`launch.cars` at its own index). Two machines then race one set of numbers per car,
        // which the input exchange needs (`network.md` §11.17). A single-player race's catalogue car takes
        // the same fold from the neutral record (the `else if` below, §11.12c); a garage car took its own above.
        if garage.is_none()
            && let Some(n) = self.net.session.as_ref()
            && n.in_race != 0
            && let Some(idx) = n.local_race_index()
            && let Some(rec) = n.launch.cars.get(&idx).cloned()
        {
            use nfs_net::launchcar::id as cid;
            let parts_table = self.fe_parts_table();
            let before = (self.specs.grip, self.specs.transfer_div, self.specs.roll_gain);
            // the same single fold the seat build makes of a record (`start_race`'s `fold_list`): the
            // record's `.PARTINDEX` when it is not the car's stock list, else the stock list itself
            let ids: Vec<i16> = rec.parts().into_iter().map(|p| p as i16).collect();
            // **TEST GLUE** `NFS_TEST_CHEAT_PARTS=<ids,...>` (tooling, LOBBY-AC3): this machine's OWN car is built from these parts while
            // the record it sent (and every other machine, and the lobby server, saw) says what `rec` says: a client that lies about
            // its install, for the server's anti-cheat to catch. Not the original's.
            let ids: Vec<i16> = nfs_game::config::cfg().nfs_test_cheat_parts.as_str().map_or(ids, |v| v.split(',').filter_map(|p| p.trim().parse::<i16>().ok()).collect());
            if !ids.is_empty() && ids != car.stock_parts {
                let owned: Vec<&nfs_formats::career::Part> = ids.iter().filter_map(|id| parts_table.iter().find(|p| p.id == *id)).collect();
                self.specs.apply_parts(&owned, &car.sim_family);
                self.specs.parts = nfs_game::career::installed_parts(&owned, None);
            } else {
                let stock: Vec<&nfs_formats::career::Part> = car.stock_parts.iter().filter_map(|id| parts_table.iter().find(|p| p.id == *id)).collect();
                self.specs.apply_parts(&stock, &car.sim_family);
                self.specs.parts = nfs_physics::specs::stock_parts(&car.stock_parts, &parts_table);
            }
            let automatic = rec.num(cid::TRANSMISSION).is_none_or(|v| v == 1);
            if let Some(setup) = rec.setup() {
                self.specs.apply_setup(&setup, automatic);
            }
            tracing::info!(
                target: "netplay", grip_before = before.0, grip = self.specs.grip, transfer_div_before = before.1, transfer_div = self.specs.transfer_div,
                roll_gain_before = before.2, roll_gain = self.specs.roll_gain,
                "network race: the player's own car folded from its own record, as its copies on the other machines are (0x49CB50)"
            );
        } else if garage.is_none() {
            // **A single-player layout race's catalogue car** (QuickRace, Knockout, a series'
            // round): 0x4EB710's default arm builds a fresh `FECar` from the record (0x4EE3B0),
            // so it carries the stock parts (0x4EE9A0) and the neutral sliders (0x4EED2D),
            // and 0x49CB50 folds both — `network.md` §11.12b.
            let table = self.fe_parts_table();
            let before = (self.specs.grip, self.specs.transfer_div, self.specs.roll_gain);
            let automatic = self.player_automatic();
            nfs_game::career::fold_fresh_car(&mut self.specs, &car.stock_parts, &table, &car.sim_family, automatic);
            tracing::info!(
                grip_before = before.0, grip = self.specs.grip, transfer_div_before = before.1, transfer_div = self.specs.transfer_div,
                roll_gain_before = before.2, roll_gain = self.specs.roll_gain,
                "layout race: the catalogue car's stock parts and neutral set-up folded (0x4EE9A0, 0x4EED2D, 0x49CB50)"
            );
        }
        self.snd.sound_set = car.sound_set.clone();
        self.sim_name = car.sim.clone();
        self.dials = Some((car.dial_kmh, car.dial_mph, car.dial_tach));
        // the join screen's destructor 0x50A260 runs as the race takes over
        if self.fe.layout_name.as_deref().is_some_and(|n| n.eq_ignore_ascii_case("joingame")) {
            self.net_join_screen_gone();
        }
        self.fe.layout_preview = None;
        self.fe.layout_name = None;
        // kept for the way back, as the other launches keep it: without it neither the
        // pause menu's quit (`leave_race`) nor the last results page had a front end to
        // return to, and the quit closed the program
        self.fe.menu_template = self.fe.menu.take();
        // the race's `FEGAME_TYPE [0x6573E8]` is `Game.GameType`, which the `SETTYPE*` button
        // wrote on the way in (0 quick race, 1 quick knockout, 2 knockout, 3 multiplayer …);
        // a direct `--fe=peertopeerip` / `--fe=udpip` entry never passed that button (test glue),
        // so a race with an established link says 3 itself. *(The 2026-09-30 change wrote
        // 3 for every layout race — a quick race's P then took the network rule 0x415110 and left.)*
        let net_link = self.net.session.as_ref().is_some_and(|n| n.established());
        self.fe.race_game_type = Some(if net_link { game_type::NETWORK } else { self.fe.game_type });
        self.hand_over_to_race(event_loop);
    }

    pub(crate) fn start_race(
        &mut self,
        mut renderer: Renderer,
        window: Option<Arc<Window>>,
        event_loop: &LoopCtl,
    ) {
        // ISS36-VRAM-LEAK: the last pass's resources go back, and what this race makes from here is recorded as the race's
        // (`gpu_owned.rs`)
        crate::app::glue::res_probe::mark();
        self.race_gpu_begin(&mut renderer, self.race_pass);
        // ENHANCEMENT ENH-AUTO: the menu's reference scene is drawn at the menu's window size (`enh_auto.rs`)
        if self.enh_ref.is_none() {
            self.enter_race_mode(&mut renderer);
        }
        // PORT-DEVIATION D63: the race panel starts closed
        self.panel_close();
        // the launch dump 0x4B4DA0 (0x4B5179): `[0x657CA0]` = the `Audio.MusicLevel` accessor
        self.snd.registry_music_level = self.snd.audio_settings.music_level;
        // `Replay_startRace` 0x413EA0 + `0x414EB0`: rewind the stream and seed the shared RNG from
        // the race's seed, which is what makes a replay re-simulate the same race (replay.md §11).
        let playing = self
            .replay.stream
            .as_ref()
            .is_some_and(|r| r.mode == nfs_game::replay::Mode::Playing);
        // the player's typed name is the car's `carinfo+0x17C`, which the specs' tail compares
        // with the two cheat names (0x49D6E7…0x49D875), in the gear loop beside the manual ×1.05
        let name = if playing && !self.replay.setup.driver_name.is_empty() {
            // `Replay_begin` 0x413CF0's bulk `memcpy(0x6573E8, 0x5E9A20, …)` restores the whole
            // recorded car-slot block on playback, `.DRIVERNAME` (+0x17C, `replay.md` §16.2)
            // among it, before the race is built — so a playback of an original `.rpl` (or the
            // port's own `.prpl`, once it carries the field) shows the recording's driver, not
            // the profile up now. *(Until 2026-09-28 the port's reader dropped the field, so
            // playback kept whatever `self.player_name` already was — the live profile's, or the
            // start-up one for a CLI `--replay` with no career.)*
            Some(self.replay.setup.driver_name.clone())
        } else {
            self.career.as_ref().map(|c| c.profile.name.clone())
        };
        // A launch with no front end (`fe = 0`) never runs the per-car set-up 0x4EEDA0 (the only writer
        // of `.DRIVERNAME` 0x13B at 0x4EEDF1 and `.LICENSE` 0x13C at 0x4EEE7E, both from its one name
        // argument), so the registry's own `car[0].drivername` / `car[0].license` stand: the shipped
        // fe.txt's `driver` and `I8A4RE` (`hud.md` §5, "fe = 0 identity")
        let name = if self.fe0 { self.registry.get("car[0].drivername").map(|v| v.trim().to_string()).filter(|v| !v.is_empty()).or(name) } else { name };
        if let Some(name) = name {
            let automatic = self.player_automatic();
            self.specs.apply_driver_name(&name, automatic);
            // …and the same field is `.DRIVERNAME` 0x13B, which every name the race shows reads:
            // the standings / summary / position rows (`[car+0x558]+0x17C`, 0x431D6E…0x431D90,
            // `hud.md` §5) and the plate (`.LICENSE`, the same argument). The launch's per-car
            // set-up 0x4EEDA0 writes it (0x4EEDF1) from its fourth argument, the profile name
            // 0x501270 `[0x691DC8]` for the player (0x4EBA2E) — the profile up **now**, not the one
            // `player.lst` named when the program started (or, on a playback, the snapshot's,
            // above). *(Until 2026-09-27 `player_name` was read once at start-up, so a career
            // created at `CREATEPLAYERDONE` (or a profile loaded) raced as the start-up profile
            // — "DRIVER" on a fresh install.)*
            self.player_name = name;
        }
        if let Some(r) = self.replay.stream.as_mut() {
            r.start_race();
        }
        if playing {
            tracing::info!(driver = %self.player_name, from_snapshot = !self.replay.setup.driver_name.is_empty(), "playback: .DRIVERNAME resolved");
            // `Replay_startRace` 0x413EA0 opens playback on the **first** entry of the cycle
            // table, `DirectorsCam` (0x14) — "whichever track-side camera the viewed car is
            // currently passing", the classic NFS director's cut. Playback does not cycle the
            // car's own camera list at all: it has its own nine ids (`replay.md` §8).
            self.replay.camera = 0;
            // …and at normal speed, `[0x606864] = 2` (0x413ECF), whatever the last playback was
            // left at. *(Until the audit of 2026-09-26 the speed carried over.)*
            self.replay.speed = nfs_game::replay::Speed::Normal;
        }
        // not paused: `[0x606860] = 0` (0x413ECB) and the bar's `+0x199` too (0x42E030, 0x426A89)
        self.replay.frozen = false;
        self.replay.race_over = false;
        self.replay.escaped = None;
        // the camera slots (0x4640B0 at 0x4B6DB9)
        self.camera_slot_reset();
        let race_pass = std::mem::take(&mut self.race_pass);
        // a new session's timer starts `[0x5E99B8]`, and so `[0x606AC8]`, at 0 (0x4A4752)
        if !race_pass {
            // the session's HUD (0x4B6878 → 0x424460 → `HUD_init` 0x41E170): live, the options'
            // MAP / MAPSCALE / REARVIEWMIRRROR, TRANSLUCENCY's box (0x425298), the map's suspend
            // cleared; a pass keeps them (`HudKeys`). A playback's layout record and box are the
            // recording's (`hud_layout`, `hud_boxes_at_setup`: the setup runs after `Replay_begin`)
            self.hud_state.hud_keys = HudKeys::new(
                self.choice_index(choice::DISPLAY_MAP).map_or(1, |(i, _)| i),
                self.choice_index(choice::DISPLAY_MAP_SCALE).map_or(4, |(i, _)| i.min(4)),
                self.choice_index(choice::DISPLAY_REAR_VIEW).is_some_and(|(i, _)| i != 0),
                self.hud_boxes_at_setup(),
            );
            self.hud_state.slides.map = (0, 0);
            self.hud_state.slides.mirror = (0, 0);
            // the factory makes the trays at their record's places (0x424460): no drag carried over
            crate::hud::drag::reset_session();
            self.hud_state.tray_grabs.clear();
            self.hud_state.tray_event = None;
            // `HReplay` 0x42C910, built by the same factory (0x424F90 / 0x424FA6)
            self.hud_state.replay_bar = nfs_game::replay::BarState::new();
            self.hud_state.hud_clock_base = -(self.pause_offset + self.pause_ticks);
            // `car+0xB54`, the metres: a session's race init allocates every car afresh and
            // zero-fills it (`Cars_create` 0x411130: `rep stosd` over 0x495 dwords, 0x4111B0…
            // 0x4111B9), and nothing but 0x4170A2 writes it — so they are 0 until the first
            // `tick % 64 == 1` of a new session, and a pass (restart, replay) keeps the last ones
            // (neither `Car_reset` 0x410730 nor the HUD's init 0x424460 touches them). *(Until
            // 2026-09-26 the port showed the last session's until that tick.)*
            self.hud_state.hud_metres.clear();
        }
        // `Cars_resetAll` 0x4110A0 (0x414F12, every pass of the session loop): both race-order
        // arrays `0x5E8B88[]` / `0x5E8BAC[]` back to the registration order `0x5E8B34[]` over
        // `NUMCARS` (0x4110AC…0x4110C4) before any car is reset. *(Until 2026-09-26 the port
        // started afresh only on a different car count, so a race with as many cars as the last
        // began from the order the last one ended in — ties and all.)*
        self.race_order = Default::default();
        if playing {
        }
        if !playing {
            // **`RAND_SEED` `[0x657A34]`** is what 0x414EB0 hands `Rand_seed` 0x4A4780 (0x414EE9) at
            // every race start, restart and replay. Nothing in the program writes it but the
            // registry: no store names the global (only the reads 0x414EE9 / 0x414EF4) and no
            // front-end `0x4EDB20` call passes its id, so it is `fe.txt`'s `rand_seed` (8165
            // shipped; `fe_out.txt` keeps 8165), which the session loop applies afresh before
            // every race (0x4B6660 reads `fe.txt` at 0x4B6C1C, 0x4B4B80 applies each line at
            // 0x4B6C83) — or a loaded replay's block (0x413CF0). Every live race of every session
            // draws the same stream. *(Until 2026-09-26 the port seeded each race from the clock.)*
            // `NFS_TRAFFIC_SEED` pins another value (diagnostic).
            self.traffic_seed = env_traffic_seed()
                .unwrap_or_else(|| self.net_launch.fe_txt.get("rand_seed").copied().unwrap_or_else(|| self.registry.u32("rand_seed", 0)));
            self.replay.setup = nfs_game::replay::ReplaySetup {
                track: self.track.name.clone(),
                car: self.car.model.clone(),
                sim: self.sim_name.clone(),
                // the catalogue record the race's car is (`start_from_layout`'s `player_car_id`), which a
                // replay resolves the model's body style and roof from; the start-up default otherwise
                car_id: self.player_car_id.unwrap_or(self.car_id),
                file_car: None,
                paint: self.paint,
                laps: self.num_laps,
                opponents: self.num_opponents,
                traffic: TRAFFIC_COUNT
                    .iter()
                    .position(|c| *c == self.road.traffic_count)
                    .unwrap_or(0) as u32,
                cops: self.road.cops_enabled,
                damage: self.road.damage_on,
                backwards: self.backwards,
                mirror: self.mirror,
                seed: self.traffic_seed,
                skill: self.race_skill,
                // the name this race is recorded under (§16.2 / §18.11): a later playback of this
                // same setup (the automatic replay-in-place, or a saved `.prpl`) shows it back
                driver_name: self.player_name.clone(),
                net: self.replay_net_snapshot(),
                // the launch block's words a playback gets back (`Replay_begin` 0x413CF0 restores the whole
                // block): `RACE_TYPE` 0x10, `FEGAME_TYPE` 0x30 (0x4EB470) and the car's `.CAMERA` list (0x4EF02A...)
                race_type: Some(self.launch_race_type()),
                fegame_type: Some(self.race_fegame_type()),
                camera: Some(self.camera_cycle.iter().take(4).map(|&c| u32::from(c)).collect()),
                // the car-info records (`Replay_begin` restores slot 0 ... 8): the player's here (its start damage is
                // filled in where the car is built), the opponents' where the plan is made (`race_stage_grid`)
                player: self.launch_player_record(),
                opponent_cars: None,
                // `SCENENUMBER` 0x1C (`fac+0x24`, 0 outside a skill test), `DERBY` 0x1B, `NOCOLLISION` 0x29
                scene: Some(self.mission.as_ref().map_or(0, |m| m.mission.scene)),
                derby: Some(self.cheat_bits & CHEAT_DERBY != 0 || self.net_launch.derby),
                nocollision: Some(self.net_launch.nocollision),
                // `.TRANSMISSION` 0x221 (`carinfo+0xC`), the word the car is built with: a playback restores it
                transmission: Some(self.player_automatic()),
                opponent_transmission: Some(self.option_automatic()),
                // `.CABRIODOWN` 0x24B and `.PASSENGER` 0x24C of slot 0 (`carinfo+0x50C` / `+0x520`), the words the
                // model, the body and the open-car test were built from: a playback restores them with the block
                cabrio_down: Some(self.race_roof()),
                passenger: Some(self.race_passenger()),
                // the mission's launch words (0x4EC040), the block's copy a playback runs the HUD from
                mission: self.mission.as_ref().map(|m| nfs_game::replay::mission_words(&m.mission)),
                // the player's own record when the catalogue's of its id is another (a mod car): the block
                // 0x4EEDA0 wrote holds that record's sound set, body style and needles
                car_record: self.player_record_image(),
                // `SPEEDUNITS` 0x5D, the accessor dump's (0x4ED653): a playback restores it with the block
                speed_units: Some(u32::from(self.session_mph())),
                // the Display globals 0x5B…0x69 the dump left in the block: a playback restores them with it
                display: Some(self.session_display()),
            };
        }
        self.replay.setup.seed = self.traffic_seed;
        // **TEST GLUE** (`RUST_LOG=racecfg=info`): what this race was set up with, so a race of a
        // scripted session can be compared with the same race in a fresh process
        tracing::info!(
            target: "racecfg",
            game_type = ?self.fe.race_game_type,
            fe_game_type = self.fe.game_type,
            track = self.track.name,
            car = self.car.model,
            car_id = ?self.player_car_id,
            sound_set = self.snd.sound_set,
            dials = ?self.dials,
            laps = self.num_laps,
            opponents = self.num_opponents,
            career_opponents = ?self.career_opponents.as_ref().map(|o| o.len()),
            career_opponent_cars = ?self.career_opponents.as_ref().map(|o| o.iter().map(|o| (o.name.as_str(), o.car.display_name.as_str(), o.grid)).collect::<Vec<_>>()),
            net_seat_grids = ?self.net_launch.seat_grids,
            net_traffic = self.net_launch.traffic.len(),
            grid = ?self.ko.player_grid_override,
            backwards = self.backwards,
            mirror = self.mirror,
            traffic = self.road.traffic_count,
            traffic_ids = ?self.road.traffic_ids.as_ref().map(|t| t.len()),
            cops = self.road.cops_enabled,
            cop_count = self.road.cop_count,
            cops_race = self.road.cops_race,
            damage = self.road.damage_on,
            skill = self.race_skill,
            quick_knockout = self.ko.quick_knockout,
            mission = ?self.mission.as_ref().map(|m| m.index),
            skill_test = self.skill.is_some(),
            camera_cycle = ?self.camera_cycle,
            block_game_type = ?self.block_game_type(),
            setup_race_type = ?self.replay.setup.race_type,
            paint = ?self.paint,
            seed = self.traffic_seed,
            "race settings"
        );
        // **`srand(time(0))`** (0x418100, `HMissionSummary`'s constructor — a race load): the C
        // runtime's state for everything up to the next race load
        self.crt_rand = nfs_game::movie_overlay::CRand::new(std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_or(1, |d| d.as_secs() as u32));
        if self.net.session.is_some() {
            let time = self.net_launch.fe_txt.get("time").copied().unwrap_or_else(|| self.registry.u32("time", 0));
            tracing::info!(target: "netplay", rand_seed = self.traffic_seed, time, weather = 0, car_car_pass_skipped = self.net_launch.nocollision, "network race: the option values in force (0x414EE9 RAND_SEED, TIME; WEATHER is stored 0 by 0x414DF9; 0x498FF0's car-car half skipped when COMMSPOSITIONAL && NOCOLLISION)");
        }
        self.replay.saved = false;
        self.replay.loop_count = 0;
        nfs_game::rng::seed(self.traffic_seed);
        // PERF (not in the original): the race's mesh pipeline sets are built on the renderer's own thread while the track loads
        renderer.prewarm_pipelines();
        // 0x4A4A70(0) as the front end hands over (main 0x4B6CCA)
        self.race_loading_frame(&mut renderer, 0);
        // 0x427A60, the race load 0x4B67B0's first call (before its steps 1 and 2): `pic16.fsh` from
        // the HUD folder posted as file type 0, for the others' `HLeader` and their loading screen's
        // rows (the port posted it with the seats, after step 5)
        if let Some(n) = self.net.session.as_mut()
            && let Some(b) = GamePaths::find_file(&self.paths.game_data().join("DashHud"), "pic16.fsh").and_then(|p| std::fs::read(p).ok())
        {
            n.post_picture(&b);
        }
        // 0x4B67D8 / 0x4B67DF: steps 1 and 2 straight after 0x427A60, with nothing between them
        self.race_loading_frame(&mut renderer, 1);
        self.race_loading_frame(&mut renderer, 2);
        // the start scene the race loads (0x46D600) decides whose GEOM elements stand
        self.track.reverse = self.backwards;
        // the texture pixels are read again for a restart / replay pass (released after the last upload)
        self.track.ensure_textures().expect("track textures");
        // ISS36-VRAM-REUSE (port-side resource management): a pass of the same race (the automatic replay, a restart) takes the last
        // pass's identical uploads back (`race_upload_memo_begin`)
        Self::race_upload_memo_begin(&mut renderer, &mut self.draws.track_memo, &self.track.name, self.backwards);
        let world = TrackWorld::upload(&mut renderer, &self.track);
        Self::race_upload_memo_end(&mut renderer, &mut self.draws.track_memo, &self.track.name, self.backwards, "track");
        let mut world = world.expect("track");
        // ENHANCEMENT E32: the bounce light read (or baked once per track) while the loading screen is up
        // (not for the menu's ENH-AUTO reference scene: its measurement never draws E32, `enh_auto.rs`)
        world.gi_prepare(&mut renderer, if self.enh_ref.is_some() { 0 } else { self.enh.level(nfs_renderer::E32) });
        // …and are on the GPU now: the CPU copies (a track's whole mip chains) go
        self.track.release_textures();
        // 0x469065: step 3 inside the track load 0x468FB0, right after `RdrKeys` (0x44FAE0) — the track's
        // data and keys are in; the sky and the weather (0x45DBD0, 0x458B80) still follow there
        self.race_loading_frame(&mut renderer, 3);
        // 0x4A17F0 / `Cars_resetAll` at every race's start: the smackables' car records afresh
        self.smackables = Default::default();
        // Each `RMth` pass carries an option mask (`+8` of its sixteen-byte record from `+0x1C`),
        // and 0x44BF70 builds a pass only when that mask is 0 or meets the render flags
        // `[0x6197F8]` (0x44C185). `Graphics.Headlights` = Projected (1) is what sets bit 8 of
        // those flags (0x44EDB7); the night `Opaque` method's second pass, the `HEAD` decal's
        // `LayerUVLight` ops, has the mask 8. So the decal is drawn only for Projected, and not at
        // the shipped Vertex (0) (`RE/notes/lighting.md` §5.3).
        if self.choice_index(choice::GRAPHICS_HEADLIGHTS).is_none_or(|(i, _)| i != 1) {
            world.clear_uv_lit();
        }
        // `Graphics.CarChrome` below Medium leaves bit 2 out of `[0x6197F8]` (0x44EF7E), and the
        // `CarExtEnv` / `CarExtEnvNS` passes that carry the reflection layers have the mask 2
        // (`lighting.md` §5.3): at the shipped Low (0) the paint has no reflection pass
        // and the specular layer draws with `SPC1…SPC3` of `carcmn.fsh`, whatever the option (0x441AB2)
        let car_env = nfs_game::world::CarEnv {
            specular: nfs_game::world::car_specular_maps(&mut renderer, &self.paths, false),
            chrome_passes: self.choice_index(choice::GRAPHICS_CAR_CHROME).is_some_and(|(i, _)| i >= 1),
            rs_bias: true,
        };
        // the car shadow projectors' texture, `[0x6115CC]+0x18C` (`crp-geometry.md` §8)
        renderer.set_projector_texture(world.projector_texture);
        self.car.tiny = self.cheat_bits & CHEAT_TINY != 0;
        let player_paint = self.race_player_paint();
        // `.DRIVER` 0x23D: 0x4EEDA0 draws `rand() & 7` for every car it launches (0x4EEDAC…
        // 0x4EEDE2), in 0x4ECF00's order — the player (0x4EBA4D), the opponents (0x4EBCBF /
        // 0x4EBF06 / 0x4EC3FF / 0x4DE213), the cops one per car (0x4ED174 / 0x4ED25E), then the
        // traffic (0x4ED460 / 0x4ED56E, unused: slot 9 = 0 at 0x43AED4). The player's draw is
        // made and thrown away: kind 1 (0x4EEDBD) sends `[0x5DB748]`, the profile's picture
        // (0x5024E0; 8 until a profile is loaded or created, `savegame.md` §2), instead.
        // The original draws from the program's C `rand`, seeded from the clock (0x418100) and
        // shared with everything else, so no two launches agree (unobservable):
        // this is a generator of the race's own on its seed. The C `rand` draws 0x4F4FA0 makes
        // between the player's and the opponents' (package / decal, 0x4F5153…) come from
        // `quick_opponents`' own generator, so this sequence is not advanced by them — only the
        // count of draws between them differs, on a clock-seeded stream (`car-model.md`, `.DRIVER`)
        let mut driver_rand = nfs_game::movie_overlay::CRand::new(self.traffic_seed);
        let factory_driver = self.mission.is_some();
        let _player_draw = driver_rand.next();
        // A launch with no front end (`fe = 0`) never reaches 0x4EEDA0 either: `carinfo+0x150` keeps
        // what the registry's `car[0].driver` says, and the shipped fe.txt has no such key, so the
        // `.data` zero of 0x6581DC stays — `.DRIVER` 0, the arm and hand variants 2 / 1 of slot 19's
        // `.DRIVER < 8` arm (0x43AF51), which the original's own cockpit frames show (hands on the wheel).
        let picture = if self.fe0 {
            self.registry.u32("car[0].driver", 0) as u8
        } else {
            self.career.as_ref().map_or(nfs_game::save::DEFAULT_PICTURE, |c| c.profile.picture)
        };
        self.car.driver = nfs_assets::car::DriverSeat { driver: picture as u32, no_driver: false, factory_driver, passenger: self.race_passenger() };
        let car = CarModel::upload_with_env(
            &mut renderer,
            &self.car,
            &self.paths,
            1,
            player_paint,
            nfs_game::world::CarUpload {
                env: car_env,
                night: self.track.is_night(),
                // `.CABRIODOWN` 0x24B: the player's car (kind 1) keeps `Car.Roof`, which 0x4F1E40
                // forces to 0 on a car without the convertible flag; every other car is sent 0
                // (0x4EEF0C…0x4EEF1A)
                race_roof: Some(self.race_roof()),
                skidpad: self.skidpad_rule(),
            },
        );
        // PLATFORM GLUE: a model whose `.crp` reads but whose geometry does not parse (a broken
        // mod file) has no counterpart in the original, which would read past the table; a missing
        // or unreadable `.crp` already became `eden2` in `CarAssets::load` (0x442358). The race is
        // not started: the error names the file, and the game goes back to the menu, or ends when
        // it was started straight into a race.
        let car = match car {
            Ok(car) => car,
            Err(e) => {
                tracing::error!(file = %format!("{}.crp", self.car.model), dir = %self.paths.car_model_dir().display(), error = %e, "the player's car model failed to load; the race is not started");
                self.renderer = Some(renderer);
                self.window = window;
                if !self.leave_race() {
                    event_loop.exit();
                }
                return;
            }
        };
        let sky_level = nfs_game::sky::forced_level().unwrap_or_else(|| self.choice_index(choice::GRAPHICS_SKY_RENDERING).map_or(0, |(i, _)| i));
        // a new session's race load reseeds 0x538040 at the HUD's init (`HMissionSummary`'s
        // constructor, 0x428C2D; see `fe_rng`), which comes before the loop's pass remakes the sky
        // (0x4B6878 before 0x4B6DB4 → 0x4690A0 → 0x45DD00): the pass's sky and weather draw from
        // it. `NFS_FE_TIME=<seconds>` pins `time(0)` (diagnostic).
        // the launch's traffic colours come first: 0x4ECF00 draws them in the front end, before this load
        self.launch_traffic_colours(race_pass);
        if !race_pass {
            let t = nfs_game::config::cfg().nfs_fe_time.as_str().and_then(|v| v.trim().parse::<u32>().ok()).unwrap_or_else(|| {
                std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_or(0, |d| d.as_secs() as u32)
            });
            self.fe_rng = nfs_game::opponents::FeRng::new(t);
        }
        // 0x4B6827 / 0x4B682E: steps 4 and 5 straight after the whole track load 0x468FB0 (the sky and
        // the weather were its last parts), the track picture drawn at 5
        self.race_loading_frame(&mut renderer, 4);
        self.race_loading_frame(&mut renderer, 5);
        // a night track switches the dials to their `*N` faces and needles (`hud.md` §3.2)
        let night = self.track.is_night();
        if night {
            tracing::info!(track = self.track.name, "night track");
        }
        // `SPEEDUNITS [0x657DC0]` picks HSpeedometer's face group (0x42E741 / 0x42E7D6): a playback's is the recording's
        let mph = self.hud_mph();
        // ENHANCEMENT E53 (open font): the HUD's fonts are rasterised at its own scale (physical / logical pixels)
        let hud_px = self.hud_geometry_on(&renderer).2;
        self.hud = Hud::load(&mut renderer, &self.paths, self.dials, night, mph, hud_px);
        self.hud_state.wrong_way_blink = (0, 0, true);
        // the race pointer's place now and no ticks left (0x425281…0x4252A8)
        self.hud_state.race_pointer.reset(self.fe.cursor);
        if let (Some(h), Some(t)) = (
            self.hud.as_mut(),
            SliceTable::from_crp(&self.track.crp, &self.track.crp_data).ok(),
        ) {
            h.set_map(
                &mut renderer,
                &if self.backwards { t.reversed() } else { t },
            );
        }
        // **The camera manager 0x471B70** (`WTrack::load`): moved ahead of the audio load so that its step 6
        // (0x4B683F) comes before step 7 (0x4B6855) as in 0x4B67B0 — the data depends on the track alone.
        // the trackside cameras and their triggers travel with the track (`race-logic.md` §3.3)
        self.track_cameras = self
            .track
            .cameras
            .as_ref()
            .map(nfs_game::cameras::TrackCameras::from_scene);
        // the `CmAn` camera paths (0x471850 from `WTrack::load`, 0x48779C)
        self.cam_anims = nfs_game::camera::anim_cam::load(&self.track.crp, &self.track.crp_data);
        self.race_loading_frame(&mut renderer, 6);
        self.race_stage_audio(playing, &mut world);
        // the sky after the pick: the pass draws the pick (`AudioLoadTrack` 0x4A88A0, 0x4A8A6D) before
        // its sky remake (0x414EB0 → 0x4690A0 → 0x45DBD0, 0x414F21), race_stages.rs; the sky's
        // jitter draws from the same generator (0x5561D0 → 0x538040)
        // ISS36-VRAM-REUSE: the sky's identical uploads too (its jitter draws from `fe_rng`: what came out different is uploaded)
        Self::race_upload_memo_begin(&mut renderer, &mut self.draws.sky_memo, &self.track.name, self.backwards);
        self.sky = Sky::upload(&mut renderer, &self.track, sky_level, &mut self.fe_rng);
        Self::race_upload_memo_end(&mut renderer, &mut self.draws.sky_memo, &self.track.name, self.backwards, "sky");
        // 0x4B6855: step 7 after `SND_coll` 0x4A8CD0 (the collision sounds, `CollisionSfx` above)
        self.race_loading_frame(&mut renderer, 7);
        // 0x414E63: step 8 in the race init 0x414DB0, before `Cars_create` 0x411130 (0x414E68) makes the cars
        self.race_loading_frame(&mut renderer, 8);
        let (table, rot, grid_place, opp_places) = self.race_stage_grid(&mut renderer, &mut world, car_env, &mut driver_rand, factory_driver);
        // **`srand(time(0))`** (0x418100, `H321Go`'s constructor, built with the HUD after the cars):
        // the shared state the front end draws from after this race — the next opponents' rolls
        // (0x4F4FA0), the market, the glints
        nfs_game::layout::glints::crt_srand(std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_or(1, |d| d.as_secs() as u32));
        if let Some(h) =
            world
                .collision
                .ground(self.car_pos.x, self.car_pos.y + 5.0, self.car_pos.z, 50.0)
        {
            self.car_pos.y = h.point.y + car.wheel_radius;
        }
        self.car_rot = Quat::from_mat3(&rot.transpose()).normalize();
        let mut rot = rot;
        // the skill test's start (0x410430), placed on the vehicle below
        // (the same pick as the grid stage's, which holds it across its own `self` writes)
        let start_scene = if self.backwards { self.track.start_backward.as_ref().or(self.track.start_forward.as_ref()) } else { self.track.start_forward.as_ref() };
        let mut skill_start: Option<(Vec3, Vec3)> = None;
        if let Some(sk) = self.skill.as_mut() {
            // a restarted race (`restart_race`) finds the last attempt's progress: the original
            // reads the scene afresh and starts at checkpoint id 1 (0x4876E0 / 0x410890)
            sk.reset();
            // skill test: start pose from the type-2 trigger (0x410430), first arrow shown
            if let Some((pos, fwd)) = sk.start_pose() {
                skill_start = Some((pos, fwd));
                // a provisional frame for `Vehicle::new`; `place_at_trigger` sets the real one
                let right = Vec3::Y.cross(fwd).normalize_or_zero();
                let up = fwd.cross(right).normalize_or_zero();
                rot = glam::Mat3::from_cols(right, up, fwd.normalize_or_zero()).transpose();
                self.car_pos = pos;
                self.car_rot = Quat::from_mat3(&rot.transpose()).normalize();
                if let Some(r) = self.race.as_mut()
                    && let Some(t) = &table
                {
                    let linear = r.linear.is_some();
                    *r = RaceProgress::new(t.find_slice(pos, 0), t);
                    if linear {
                        r.set_linear(t, nfs_game::race::finish_slice(t, start_scene));
                    }
                }
            }
            let shown: Vec<usize> = sk.initial_arrow().into_iter().collect();
            world.set_shown(&sk.arrows, &shown);
            // laps never end a skill test: the finish trigger does
            self.num_laps = 99;
            tracing::info!(
                checkpoints = sk.checkpoints.len(),
                cones = sk.cones.len(),
                arrows = sk.arrows.len(),
                "skill test loaded"
            );
        }
        self.prev_car_pos = self.car_pos;
        self.slices = table;
        // "Loading track sounds..." 0x4AF5C0 (after `AudioLoadTrack` 0x4A88A0) warms the track-bank registry with the audio
        // elements near slice 0's centre, before the first tick
        if let (Some(amb), Some(s0)) = (self.snd.ambience.as_mut(), self.slices.as_ref().and_then(|t| t.slices.first())) {
            amb.preload([s0.centre.x, s0.centre.z]);
        }
        self.car_half_width = (car.bbox_max.x - car.bbox_min.x).abs() * 0.5;
        let mut vehicle = Vehicle::new(
            self.car_pos,
            rot,
            &self.specs,
            car.half_track,
            car.wheel_radius,
        );
        // `.TRANSMISSION` 0x221 → `carinfo+0xC` (0x4EEF9F): `Car.Transmission`'s index, 1 being
        // 561 "automatic" — the value 0x49DDD5 and 0x49DEDC compare with 1
        vehicle.automatic = self.player_automatic();
        // `.TRACTION` for the player's car: set only in Factory Driver mission 0xE
        // (0x4EB9D2…0x4EB9D7 → 0x4EEFDB…0x4EEFF1); `Car.Traction` itself is overwritten by the
        // per-car routine's later entry (`physics.md` §5.4)
        vehicle.tcs = self.mission.as_ref().is_some_and(|m| m.index == 0xE);
        // **The damage the car brings with it.** `Car_raceInit` 0x41083A copies ten dwords from
        // `carInfo+0xC8 … +0xEC` into `car+0x4E4`, the per-zone body damage, and 0x41085F copies
        // twenty more from `carInfo+0x78 … +0xC4` into each installed part's `+0x164`. The port had
        // the second half — `installed_parts` puts those states into `CarSpecs::parts` — and started
        // every race with an undented body whatever the garage said.
        // a playback starts from the recording's own `.DAMAGEZONES` (`Replay_begin` 0x413CF0 restores slot 0's record)
        let recorded_damage = if self.playback_running() { self.replay.setup.player.as_ref().map(|c| c.damage) } else { None };
        if let Some(z) = recorded_damage {
            vehicle.damage = z;
        } else if let Some(owned) = self
            .career
            .as_ref()
            .and_then(|cu| cu.pending.as_ref().and_then(|p| p.garage_idx).and_then(|i| cu.career.garage.get(i)))
            .or(self.fe.test_drive.as_ref().and_then(|(_, o)| o.as_ref()))
        {
            vehicle.damage = owned.damage;
            tracing::info!(damage = ?owned.damage, "body damage carried into the race");
        }
        // …and the launch record keeps what the car came in with (`.DAMAGEZONES` 0x14D)
        if !self.playback_running()
            && let Some(c) = self.replay.setup.player.as_mut()
        {
            c.damage = vehicle.damage;
        }
        // …and then **0x493CF0(car, 1)** (0x41088B): each part of type 1…10 takes back the fold
        // of the zones it came in with — the saved `+0x164` already holds it — so the getters
        // during the race and the race-over fold count those zones once. Every pass runs it
        // (`Car_raceInit` from `Cars_resetAll` 0x4110D7) from the unchanged `carInfo` record, so a
        // restart and the automatic replay start from the same states (`InstalledPart::carried`).
        for p in self.specs.parts.iter_mut() {
            p.unfold(vehicle.part_damage(&p.mask));
        }
        if self.specs.parts.iter().any(|p| p.state != p.carried) {
            tracing::info!(states = ?self.specs.parts.iter().map(|p| (p.kind, p.carried, p.state)).collect::<Vec<_>>(), "0x493CF0(car, 1): the carried zones unfolded from the parts");
        }
        // the body the car actually collides with (`BndP`, `RE/notes/car-model.md` §12), under slot 19's
        // race style: the roof is the upload's `.CABRIODOWN`
        let race_roof = self.race_roof();
        let (pts, half) = nfs_game::world::car_body(&self.car, self.cheat_bits & CHEAT_TINY != 0, race_roof);
        vehicle.set_car_body(pts, half);
        // `Car_raceInit` 0x410730 → `Car_placeAtSlice` 0x49B090 (0x41095C) with `Grid_slot`'s
        // slice and offset; the human is not an opponent (`car+0x52C & 8` clear), dir +1 (the
        // reversed table turns the slices). A skill test takes 0x410430's trigger pose instead
        // (0x4108B2, which jumps past 0x49B090): the trigger's position and `+0xC8`, the frame
        // on the patch normal and one `Susp_update` drop (`Vehicle::place_at_trigger`).
        if let Some((pos, fwd)) = skill_start {
            vehicle.game_tick = self.tick;
            vehicle.place_at_trigger(&world.collision, &self.specs, pos, fwd);
            self.car_pos = vehicle.draw_origin();
            self.car_rot = Quat::from_mat3(&vehicle.orientation.transpose()).normalize();
            self.prev_car_pos = self.car_pos;
        } else if self.skill.is_none()
            && let (Some((slice, _, off)), Some(t)) = (grid_place, &self.slices)
        {
            vehicle.game_tick = self.tick;
            vehicle.place_at_slice(&world.collision, &self.specs, t.frame(slice, false), off, false, false);
            self.car_pos = vehicle.draw_origin();
            self.prev_car_pos = self.car_pos;
        }
        // `Car_reset`'s wheel clear after either placement (0x410B29…0x410C21)
        vehicle.clear_wheels();
        // …then the opponents' (`Cars_resetAll` 0x4110A0: `Car_reset(racer[i], i)` in registration
        // order, the human first): `Car_placeAtSlice` 0x49B090 with dir +1 — the port's reversed
        // table already turns the slices round. An opponent (`car+0x52C & 8`) on the race's first
        // tick, so the offset is slice-local (0x49B0FB). Each placement's two `Susp_update`s draw
        // from the shared word (measured: the stream stands 8 draws past `Rand_seed` at the first
        // `GameTick` of a one-car race, `REFERENCE-2026-10-22-PA-TRACE.md`), so the order counts.
        if let Some(t) = &self.slices {
            for &(k, sl, _, off) in &opp_places {
                if let Some(o) = self.road.opponents.get_mut(k) {
                    o.vehicle.game_tick = self.tick;
                    o.vehicle.place_at_slice(&world.collision, &o.specs, t.frame(sl, false), off, true, false);
                    o.vehicle.clear_wheels();
                }
            }
        }
        // …and the traffic cars', registered after the racers (`traffic.md` §8): `Cars_resetAll` resets
        // them too (`Car_reset` 0x410730 → `Grid_slot` 0x410580 → `Car_placeAtSlice` 0x49B090, read live
        // on alps: slot 1 `STARTINGPOS` 1 / slot 2 `STARTINGPOS` 2, `[0x5E8AE8]` = 1 racer, both on
        // `addSlices(43, 1)` = slice 44, sides `g & 1`), so each placement's two `Susp_update`s draw their
        // `Roughness` 0x499730 from the shared word wherever the wheels stand on a surface that draws
        // (on a road patch all 8). `TrafficSet::place_at_race_init` runs the real placement on each
        // car's own body at its slot's `Grid_slot` slice. The pose is thrown away by the first AI pass
        // (the purgatory park 0x40DE10) and the respawn (0x49E220). `.STARTINGPOS` of a traffic slot is
        // what 0x4ECF00 never wrote (it fills the players' and opponents' slots only): 0 in a fresh
        // process, `fe.txt`'s key in an `fe = 0` race (TEST GLUE). APPROXIMATION: a stale value an
        // earlier race of the same process left in the slot array is not carried.
        // (the cops first: registered before the traffic, `traffic.md` §8)
        if let (Some(pol), Some(t)) = (self.road.police.as_mut(), &self.slices) {
            pol.place_at_race_init(t, &world.collision, self.tick);
        }
        if let (Some(tr), Some(t)) = (self.road.traffic.as_mut(), &self.slices)
            && let Some(init) = tr.grid_init.clone()
        {
            tr.place_at_race_init(t, &world.collision, &init, self.tick);
        }
        self.vehicle = Some(vehicle);
        // (the menu's ENH-AUTO reference scene never runs a tick: no force feedback, `enh_auto.rs`)
        if self.enh_ref.is_none() {
            self.ff_arm();
        }
        // `Car_init` 0x410C74: the lamp byte `car+0xD87` starts at 3 (the headlights) on a night
        // track, else 0; the headlights' ramp starts at that level (`HeadRamp::at_start`)
        self.lamp_bits = if self.track.is_night() { 3 } else { 0 };
        self.head_ramp = HeadRamp::at_start(self.track.is_night());
        self.hud_hidden = false;
        tracing::info!(pos = ?self.car_pos, "car placed");
        // 0x414E74: step 9 right after `Cars_create`; the HUD factory 0x424460 and the rest of the race
        // set-up (0x4690D0, 0x434A90, 0x415DC0, 0x4121B0) follow it in 0x4B67B0, as here
        self.race_loading_frame(&mut renderer, 9);
        // 0x426A80(0): every racer's damage total as it lines up, garage damage included
        self.start_damage = [0; 8];
        if let Some(v) = &self.vehicle {
            self.start_damage[0] = nfs_game::career::damage_sum(&v.damage);
        }
        for (i, o) in self.road.opponents.iter().take(7).enumerate() {
            self.start_damage[i + 1] = nfs_game::career::damage_sum(&o.vehicle.damage);
        }
        self.race_stage_pools(&mut renderer);
        self.race_stage_finish(renderer, window, world, car, race_pass, event_loop);
    }

    /// The player's paint (the catalogue record's stripe and interior colours, the garage's own paint, an `fe = 0` launch's registry colours),
    /// the plate and race number on `self.car.page_text`: the block of `start_race` that precedes the car's model upload, moved out whole.
    fn race_player_paint(&mut self) -> Paint {
        // the driven car's catalogue record gives the stripe and interior colours that go with
        // the paint (0x443DB0, `car-model.md` §5.0a)
        let player_paint = super::race_end::car_catalog(&self.paths)
            .iter()
            .find(|c| c.sim.eq_ignore_ascii_case(&self.sim_name) && c.model.eq_ignore_ascii_case(&self.car.model))
            .map(|c| Paint::matching(c, self.paint))
            .unwrap_or(self.paint.into());
        let player_paint = self.owned_paint.filter(|p| p.exterior == self.paint).unwrap_or(player_paint);
        // A launch with no front end (`fe = 0`) never runs 0x4EEDA0, so the car's four colours are
        // the registry's own `car[0].colorconfig` (`.COLORCONFIG` 0x149 → `carinfo+0x218`, the
        // registry triple 0x4B2FD7…0x4B3013): exterior, stripe 1, stripe 2, **interior** (`+0x224`),
        // each `0xAARRGGBB` as a signed decimal, and `.STRIPEPACKAGE` (absent: 0). The shipped
        // fe.txt's `-65536 ×3, -3757195` is a red paint with the interior 0xC6AB75 — the grey-beige
        // cabin of the original's own frames (`REFERENCE-2026-10-02-SRVF.md`), not the catalogue's
        // first set's interior the port took (brown).
        let player_paint = match self.registry.get("car[0].colorconfig").map(|v| v.split(',').filter_map(|x| x.trim().parse::<i64>().ok()).collect::<Vec<_>>()) {
            Some(cc) if self.fe0 && cc.len() >= 4 => {
                let rgb = |c: i64| [(c >> 16) as u8, (c >> 8) as u8, c as u8];
                Paint { exterior: rgb(cc[0]), stripe1: rgb(cc[1]), stripe2: rgb(cc[2]), interior: rgb(cc[3]), package: self.registry.u32("car[0].stripepackage", 0) }
            }
            _ => player_paint,
        };
        // TEST GLUE (`NFS_TEST_PAINT=r,g,b`): the player's body in that paint, the catalogue's stripes and interior kept (stills of
        // the paint and the coat in other colours); unset or malformed = the launch's own colour
        let player_paint = match nfs_game::config::cfg().nfs_test_paint.as_str().map(|v| v.split(',').filter_map(|x| x.trim().parse::<u8>().ok()).collect::<Vec<_>>()) {
            Some(c) if c.len() == 3 => {
                self.paint = [c[0], c[1], c[2]];
                Paint { exterior: self.paint, ..player_paint }
            }
            _ => player_paint,
        };
        // The HUD reads the same word as the body: the map's blips (0x4333A0 `[[car+0x558]+0x218]`, hud.md
        // "Audit 2026-09-26") and the opponent list's swatch take `carinfo+0x218`, which in a `fe = 0` launch is
        // the registry's `car[0].colorconfig` (above), not the catalogue's first set (the port's `self.paint`
        // default: yellow for the 901 RS 2.7 where the original's blip and body are the fe.txt's red).
        if self.fe0 && self.registry.get("car[0].colorconfig").is_some() && player_paint.exterior != self.paint {
            self.paint = player_paint.exterior;
        }
        // the plate is `.LICENSE` (0x13C): in a `fe = 0` launch the registry's `car[0].license`, in a
        // front-end launch the name argument 0x4EEDA0 sends to both (0x4EEDF1 / 0x4EEE7E)
        let plate = if self.fe0 { self.registry.get("car[0].license").map(|v| v.trim().to_string()).filter(|v| !v.is_empty()) } else { None };
        let mut text = self.page_text(0, plate.as_deref().unwrap_or(&self.player_name), None);
        text.race_number = player_base_race_number(self.fe0, text.race_number);
        // a garage car brings its own race number (the front end's 0x4D1800 from `DecalNum`)
        if let (Some(n), true) = (self.owned_decal, self.owned_paint.is_some_and(|p| p.exterior == self.paint)) {
            text.race_number = n as i32;
        }
        self.car.page_text = Some(text);
        player_paint
    }

    /// Stage "finish" — the end of `start_race`: the weather layer a pass keeps, the skid marks' tree, the trackside cameras, the player's
    /// model and dash, the damage option on every car, the load barrier, the first scene and the scripted run or still that waits for it
    /// (moved out whole; nothing follows it in `start_race`).
    fn race_stage_finish(&mut self, mut renderer: Renderer, window: Option<Arc<Window>>, mut world: TrackWorld, car: CarModel, race_pass: bool, event_loop: &LoopCtl) {
        // **A pass keeps the weather layer.** The session's track load makes it (0x469092 →
        // 0x458B80 → 0x458C90) and the session's end deletes it (0x4690F0 → 0x458BB0); every pass
        // in between — the race, a restart, the automatic replay — only runs 0x4690A0 from 0x414EB0,
        // which primes the same object again (0x4690AF → 0x459260). This port reloads the track
        // for a pass, so the layer is carried over and primed on the first update below; what the
        // prime does not touch runs on from where the last pass left it — the emitters' gust
        // `+0x85C4` / `+0x85C8` and last view `+0x85CC…+0x85FC`, the drops' plane (the car's `Wndo`
        // once attached), their colours, last eye and flags. *(Until 2026-09-26 every pass made
        // the layer afresh.)*
        self.ambient.weather_kept = if race_pass { self.ambient.weather.take() } else { None };
        self.ambient.weather = None;
        // the skid marks' cells (0x479900) are cut from the world's fitted tree (`WTrack+0x10`,
        // `nfs_game::fitted_tree`): its root is the union of the eight box corners every placed item
        // answers (`getBounds`, 0x47B6C6…0x47B89C — the corners moved through the item's matrix
        // where its bundle has one, so a rotated article widens the box, 0x4893A0's `this[1]` branch
        // read 2026-09-30), and it is split by the vertices of the items' first-LOD `vt` parts
        // (0x47B762…0x47B88B → 0x47BE30) — `nfs_game::world::tree_population`. The same tree
        // feeds the track walk's node pass ([`nfs_game::world::TrackWorld::article_draws`]).
        self.skid = nfs_game::skidmarks::SkidMarks::for_tree(world.fitted.clone());
        // a replay about to play opens on the track's flagged camera: `Replay_startRace` 0x413EA0
        // (`[0x5E99F4] >= 2`, camera elements present) sets every car's `+0x10E4` to 0x46D890()
        // and switches to it (0x413F08…0x413F37) — except in a factory-driver replay
        // (`[0x6573E8] == 9`, 0x413EF4), which takes view 0x0A instead (not carried here)
        let playing = self.replay.stream.as_ref().is_some_and(|r| matches!(r.mode, nfs_game::replay::Mode::Playing | nfs_game::replay::Mode::Exhausted));
        if playing
            && self.skill.is_none()
            && let Some(t) = self.track_cameras.as_mut()
            && !t.cameras.is_empty()
        {
            t.open_replay(self.backwards);
        }
        if let Some(t) = &self.track_cameras {
            tracing::info!(
                cameras = t.cameras.len(),
                triggers = t.triggers.len(),
                "trackside cameras"
            );
        }
        // the headlight projector's bitmap, loaded on a night track as `Headlights_init` 0x452590
        // does (`RE/notes/lighting.md` §5)
        if self.track.is_night()
            && let Some(m) = nfs_assets::track::night_map(&self.paths)
        {
            renderer.set_headlight_map(&m);
            world.set_head_map(&m);
        }
        self.world = Some(world);
        let mut car = car;
        // `.TINYCAR`: the model at 0.4 (0x4433D2)
        if self.cheat_bits & CHEAT_TINY != 0 {
            car.scale = 0.4;
        }
        // the dash needles' calibration, off the player's `nfs5.car` record (the same pick as the
        // grid's: the chosen car id, else the model's first record with a sim)
        let catalog = super::race_end::car_catalog(&self.paths);
        if let Some(e) = self
            .player_record()
            .or_else(|| self.player_car_id.and_then(|id| catalog.iter().find(|c| c.id == id)))
            .or_else(|| catalog.iter().find(|c| c.model.eq_ignore_ascii_case(&self.car.model) && !c.sim.is_empty()))
        {
            car.set_dash(e.dash[0], e.dash[1], e.dash[2], e.dash[3]);
        }
        self.car_model = Some(car);
        // the cockpit view's eye point, for the car's own body style
        // `drivercamposstyle<N>` is keyed on the **raw 0-based** style number — `550.tpg` has a
        // `drivercamposstyle0` — where `[styleN]` is 1-based. This passed a flat 1.
        self.driver_cam = nfs_assets::car::DriverCam::from_tpg(&self.car.tpg, self.car.style_index)
            .map(|dc| if self.mirror { dc.mirrored() } else { dc });
        // `Game.Damage` `[0x657A2C]` over every car record of the race — `Damage` 0x494500 reads
        // the global (0x49451B), whichever car it is called for. *(Until 2026-09-26 the port's
        // bodies were built with the flag on and nothing read the option.)*
        let damage_on = self.road.damage_on;
        if let Some(v) = self.vehicle.as_mut() {
            v.damage_enabled = damage_on;
        }
        for o in &mut self.road.opponents {
            o.vehicle.damage_enabled = damage_on;
        }
        if let Some(p) = self.road.police.as_mut() {
            for c in &mut p.cars {
                c.body.damage_enabled = damage_on;
            }
        }
        if let Some(tr) = self.road.traffic.as_mut() {
            for b in &mut tr.bodies {
                b.damage_enabled = damage_on;
            }
        }
        for sm in &mut self.smackables.props {
            sm.body.damage_enabled = damage_on;
        }
        // 0x4A4A70(10), the screen down (0x4B68CB), after the barrier
        // 0x4B68C4: the barrier between them, the loading screen redrawn while it waits
        self.net_load_barrier(&mut renderer);
        self.race_loading_frame(&mut renderer, 10);
        // TEST GLUE (`NFS_RES_PROBE`): what the GPU side holds with the race loaded
        crate::app::glue::res_probe::probe(&mut renderer, "race start");
        self.renderer = Some(renderer);
        self.window = window;
        self.rebuild_scene();
        // ENHANCEMENT ENH-AUTO: the first run's enhancement set measured on this scene, the loading screen still up (`enh_auto.rs`)
        self.enh_auto_measure();
        // ENHANCEMENT ENH-AUTO: the menu's reference scene ends with its measurement (`enh_auto_reference` tears it down)
        if self.enh_ref.is_some() {
            return;
        }
        // the session loop's barriers and the race frame's `0xC5` round (`net_race_go`)
        self.net_race_go();
        // …and the exchange's own race-frame step (`net_exchange_begin`: the seats are human cars, the state dump)
        self.net_exchange_begin();
        self.pace.last_frame = Instant::now();
        self.pace.fps_timer = Instant::now();
        if let Some(secs) = self.glue.autotest.take()
            && self.run_scripted_race(secs, event_loop)
        {
            return;
        }
        // with `NFS_RESULTS_STOP` the still waits for the scripted run to reach its page: the
        // automatic replay's pass (started inside that run) does not take it at its first frame
        let results_stop_pass = race_pass && nfs_game::config::cfg().nfs_results_stop.is_set();
        if !results_stop_pass
            && let Some(path) = self.glue.screenshot.take()
        {
            self.take_screenshot(path, event_loop);
        }
    }

    /// **TEST GLUE** (not in the original): the `NFS_HUD_KEYS` script armed afresh for the next race
    /// of a scripted session (`NFS_AUTOTEST_RACES`) — from `NFS_HUD_KEYS_<k>` for race `k`
    /// (1-based) when set, else `NFS_HUD_KEYS` again — so every race of the session is driven alike.
    pub(crate) fn rearm_hud_keys(&mut self) {
        self.hud_state.scripted_hud.race_no += 1;
        let k = self.hud_state.scripted_hud.race_no + 1;
        // (`NFS_HUD_KEYS_<k>` is a per-race name, read here; the plain `NFS_HUD_KEYS` is the snapshot's)
        self.hud_state.hud_key_script = nfs_game::config::env_indexed("NFS_HUD_KEYS_", k)
            .or_else(|| nfs_game::config::cfg().nfs_hud_keys.as_str().map(str::to_owned))
            .map(|s| parse_hud_keys(&s).into())
            .unwrap_or_default();
    }

    pub(crate) fn restart_race(&mut self, event_loop: &LoopCtl) {
        // The pause menu's restart (command 3, 0x415721) resets the race audio through 0x4AB360
        // (a hard stop), never through the resume 0x4AB200 — there is no shared "paused" flag on
        // the original's side to desync. The port tracks pause/resume with `audio_paused`
        // (checked once a frame by `sync_audio_pause` against `self.paused`); clearing it here
        // keeps the next frame's check a no-op, so only `start_race`'s own race-start pick
        // (`AudioLoadTrack`'s `MusicPlay(NULL, 0)`, 0x4A8A4A) runs. *(Until this port pass, a
        // restart from the pause menu left `audio_paused` set, so the next frame's
        // `sync_audio_pause` also ran the resume's pick, `play_next` — an extra draw from
        // `App::fe_rng` after the race-start pick already made one — recorded 2026-09-27 as a
        // divergence, now matched: one pick, the race-start one.)*
        self.audio_paused = false;
        self.audio_halt_by_photo = false;
        self.stop_race_audio();
        // 0x4AB360's own `MusicStop(0)` (0x4AB3EF, after its voice sweep): the song stops at once —
        // already the case after the pause menu's 0x4AB18E, so it does nothing there, but a
        // restart that finds a song chosen cuts it instead of fading it over the race start's 1500
        // 
        if let (Some(a), Some(m)) = (&self.snd.audio, self.snd.music.as_mut()) {
            m.stop(a);
        }
        self.replay.stream = Some(nfs_game::replay::Replay::new());
        // **The pump's answer 3** (0x425EF0, switch case 3): outside game types 2, 4 and 10
        // (0x426011…0x42602B) the top dialog's slot 5(0) is called (0x42604B) and every queued
        // dialog popped — `[0x60C9C4]`'s end stepped back 8 a dialog (0x426053…0x426061) — before
        // 0x426A80(0). A restart from `HMissionSummary`'s "race again" (type 9) thus leaves no result
        // page queued: the page's stand-in [`App::results_billboard`] goes, so the restarted race
        // has no dialog up ([`App::hud_dialog_up`]); the frame's `billboard_key` follows it as for
        // the pause menu's restart. (Types 2 / 4 / 10 reach a restart only from the pause menu,
        // which keeps no result page.)
        self.results_billboard = None;
        let (Some(renderer), Some(window)) = (self.renderer.take(), self.window.take()) else { return };
        // `[0x606AC8]` runs on through the pass (`hud_clock_base`)
        self.hud_state.hud_clock_base += self.tick as f64;
        self.tick = 0;
        self.race_pass = true;
        self.start_race(renderer, Some(window), event_loop);
    }
}

/// A colour accessor's dword — the record's bytes byte-swapped, `b0<<24 | b1<<16 | b2<<8 | b3` —
/// as `[r, g, b, a]`: `b1 b2 b3` the colour, `b0` the alpha (0xFF in every shipped entry).
/// The `.STARTINGPOS` a `grid_pos` (`g − 1`, `u32::MAX` for the network draw's 0) stands for, for logs.
pub(crate) fn g_log(grid_pos: Option<u32>) -> String {
    grid_pos.map_or_else(|| "-".to_string(), |g| (g as i32 + 1).to_string())
}

/// `NUM_LAPS` for a track the front end chose. 0x4FC0B0 reads the row's `Laps` accessor **only when
/// the track is a circuit** (`nfs5.trk +0x6E == 1`, tested at 0x4FC17F for the single race and at
/// 0x4FC2E7 for a knockout round) and otherwise writes a flat **1** (0x4FC1C8 / 0x4FC32C). So a
/// point-to-point track always runs a single lap, whatever the lap combo box was left on.
/// CONFIRMED.
pub(crate) fn fe_laps(circuits: &[String], track: &str, laps: u32) -> u32 {
    if circuits.iter().any(|c| c.eq_ignore_ascii_case(track)) { laps.max(1) } else { 1 }
}

/// `TRAFFIC_DENSITY` 0..3 → number of traffic cars for a single race, quick knockout and knockout:
/// `_ftol(index · 2.5)` (0x4FC13B, `traffic.md` §1). Career events use `{0, 2, 4, 8}` instead.
pub(crate) const TRAFFIC_COUNT: [u32; 4] = [0, 2, 5, 7];

/// How the player car's `.CABRIODOWN` reaches the race ([`App::race_roof`]).
#[derive(Clone, Copy, Debug)]
pub(crate) enum RoofLaunch {
    /// A front-end launch: the accessor dump (0x4ED653) sends `Car.Roof` through 0x4F1E40, which tests the car
    /// `CARSETTINGS.CAR` names (by `Game.GameType`, 0x4B88F0) for the convertible byte `+0x1BF`.
    FrontEnd { car_settings_convertible: bool },
    /// A launch with no front end (`fe = 0`, the command line, a playback of a file without the word): TEST GLUE, the
    /// race car's own record's byte.
    Glue { own_record_convertible: bool },
}

/// `.CABRIODOWN` (`carinfo+0x50C`): a playback's recorded word when the file has one (`Replay_begin` 0x413CF0 restores
/// the block), else `Car.Roof`'s row `roof_row` through the convertible test of `launch` (0 when the car fails it:
/// 0x4F1E7F…0x4F1E89 writes 0 and returns 1, the dump pushes the 0).
pub(crate) fn cabrio_down(recorded: Option<u32>, launch: RoofLaunch, roof_row: u32) -> u32 {
    if let Some(v) = recorded {
        return v;
    }
    let convertible = match launch {
        RoofLaunch::FrontEnd { car_settings_convertible } => car_settings_convertible,
        RoofLaunch::Glue { own_record_convertible } => own_record_convertible,
    };
    if convertible { roof_row } else { 0 }
}

#[cfg(test)]
mod cabrio_down_tests {
    use super::{cabrio_down, RoofLaunch};

    /// One rule for every front-end launch: `Car.Roof` (one value in the profile) when the `CARSETTINGS.CAR` car is a
    /// convertible, 0 otherwise — an Evolution race in an owned cabriolet with the roof down is 1, a dealer test drive of
    /// a cabriolet while the garage car is a coupé is 0 (0x4B88F0 still forwards to `OwnedCars.Car` under type 4).
    /// A playback takes the recording's word whatever the session's `Car.Roof` is.
    #[test]
    fn the_roof_word_follows_the_dump_and_a_playback_the_recording() {
        let fe = |c| RoofLaunch::FrontEnd { car_settings_convertible: c };
        assert_eq!(cabrio_down(None, fe(true), 1), 1);
        assert_eq!(cabrio_down(None, fe(true), 0), 0);
        assert_eq!(cabrio_down(None, fe(false), 1), 0);
        assert_eq!(cabrio_down(Some(1), fe(false), 0), 1);
        assert_eq!(cabrio_down(Some(0), fe(true), 1), 0);
        let glue = |c| RoofLaunch::Glue { own_record_convertible: c };
        assert_eq!(cabrio_down(None, glue(true), 1), 1);
        assert_eq!(cabrio_down(None, glue(false), 1), 0);
    }
}

/// The player's `.RACENUMBER` (`FECar+0x688`, key 0x24D streamed at 0x4EF15D) before a garage car's own number replaces it.
///
/// A front-end launch builds the player's `FECar` for a catalogue car at 0x4EB8D5…0x4EB90E: 0x4EB710 hands the accessor slots
/// 34, 33, 32, 31, 30, 29, 36 to the constructor 0x4EE3B0 → `FECar::init` 0x4EEBA0, and slot 34 of a catalogue car is 0x502710,
/// which answers **−1** ("none", `controls.md` §4.137: a quick race has package 0 and no decal); −1 prints nothing. Only a launch
/// with no front end (`fe = 0`) reads the registry's `car[0].racenumber`; a missing key stays 0 there as in the original, whose
/// 0x4B4DA0 clears the option block 0x6573E8 (0x3E24 bytes, 0x4B4DAA…0x4B4DB6; `.RACENUMBER` is 0x65859C) before the keys
/// are applied — which is why the shipped `fe.txt` carries −1.
fn player_base_race_number(fe0: bool, registry_value: i32) -> i32 {
    if fe0 { registry_value } else { -1 }
}

#[cfg(test)]
mod player_race_number_tests {
    use super::player_base_race_number;

    /// A quick race from the front end prints no number whatever the registry holds (a Windows user without
    /// `car[0].racenumber` read 0 and got "00"); an `fe = 0` launch keeps the registry's value.
    #[test]
    fn a_front_end_catalogue_car_has_no_number() {
        assert_eq!(player_base_race_number(false, 0), -1);
        assert_eq!(player_base_race_number(false, 7), -1);
        assert_eq!(player_base_race_number(true, 0), 0);
        assert_eq!(player_base_race_number(true, -1), -1);
    }
}
