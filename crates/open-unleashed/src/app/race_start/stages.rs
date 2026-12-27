//! The stages of `App::start_race`: the driver, the session's HUD, the launch block, the start poses, the damage and the grid.

use super::*;

impl App {
    /// The driver's name this race runs under: the specs' tail and `.DRIVERNAME`.
    pub(super) fn race_driver_name(&mut self, playing: bool) {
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
    }

    /// A new session's HUD state (a restart and the automatic replay keep the last one's).
    pub(super) fn race_session_hud(&mut self) {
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

    /// A live race's seed and its launch block, which a playback of this race runs from.
    pub(super) fn race_setup_record(&mut self) {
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

    /// The race's settings in the log.
    pub(super) fn race_setup_log(&self) {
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
    }

    /// A skill test starts afresh: its first arrow shown, and the pose of its start trigger (`rot` and the car's own take it).
    pub(super) fn race_skill_start(&mut self, world: &mut TrackWorld, table: Option<&SliceTable>, rot: &mut glam::Mat3) -> Option<(Vec3, Vec3)> {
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
                *rot = glam::Mat3::from_cols(right, up, fwd.normalize_or_zero()).transpose();
                self.car_pos = pos;
                self.car_rot = Quat::from_mat3(&rot.transpose()).normalize();
                if let Some(r) = self.race.as_mut()
                    && let Some(t) = table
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
        skill_start
    }

    /// What the car brings from the garage: the body's damage, and the parts' states unfolded from it.
    pub(super) fn race_carried_damage(&mut self, vehicle: &mut Vehicle) {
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
    }

    /// `Cars_resetAll`: every car on its place, in the registration order (the placements draw from the shared stream).
    pub(super) fn race_place_cars(&mut self, vehicle: &mut Vehicle, world: &TrackWorld, skill_start: Option<(Vec3, Vec3)>, grid_place: Option<(usize, Vec3, Vec3)>, opp_places: &[(usize, usize, Vec3, Vec3)]) {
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
            for &(k, sl, _, off) in opp_places {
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
    }
}
