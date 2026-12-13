//! Replays: recording, saving, playback and the replay bar.

use crate::*;

impl App {
    /// The replay's per-tick housekeeping: save the recording when the race ends the way
    /// `Replay_saveDefault` 0x413FD0 does from the de-init chain.
    pub(crate) fn replay_tick(&mut self) {
        use nfs_game::replay::Mode;
        let Some(r) = self.replay.stream.as_ref() else {
            return;
        };
        if matches!(r.mode, Mode::Recording | Mode::Full) {
            let done = self.race.as_ref().map(|r| r.finished).unwrap_or(false) || self.ko.player_eliminated;
            if done && !self.replay.saved {
                self.save_replay();
            }
        }
    }

    /// **The end of a playback** — `RaceFrame` 0x4152E0 tests it **once per frame, after the
    /// catch-up loop** (0x415CB3), so the frame's remaining ticks still run (and draw); the callers
    /// make it the frame's last step. Two ways end a playback's race loop (`[0x606A8C] = 1`,
    /// tested at 0x415D17):
    ///
    /// * the stream has run out (`[0x5E99F4] == 3`, 0x4144E7) and `gGameTick [0x606AC4] > 0x40`
    ///   (0x415CBB `jle 0x415CE8`): `[0x606A8C] = 1`, `REPLAY [0x657424] = 3` (0x415CD8…0x415CE2);
    /// * race over, 0x417010 — it has **no** replay test (0x417010…0x41714F): a playback whose
    ///   humans are all past `+0xB14 + 0x140` (0x280 while the announcer talks) before the
    ///   stream runs out ends there, `REPLAY` still 2 (`Playback::race_over`).
    ///
    /// Either way the session loop takes its exit: `REPLAY > 1` and `[0x657428] == 0`
    /// (0x4B6ED5…0x4B6EE6) → 0x4B6F1D, and with `[0x606A88]` clear (0x4B6F29) the sim shutdown
    /// 0x4B68F0 (0x4B6F2F), which saves the replay (0x413FD0 at 0x4B69F1). Then the front end
    /// comes back while `FE [0x65B298]` is on (0x4B6FAF → 0x4B6C0C, 0x4D3420): a `STARTREPLAY`
    /// playback (`[0x699FC9]`, 0x50C120 at 0x4D3EB2) to `gamesetup` + `loadreplay` with no race
    /// end 0x4EDD00, an automatic replay through the race end. **With the front end off** (the
    /// port's `--replay` and every race started from the command line) main leaves its loop at
    /// 0x4B6FB5 and the program ends (0x4B6FC0…0x4B6FE5, `return 0`). *(Until 2026-09-27 the port
    /// dropped the stream there and drove on as a live race.)* `true` when the program is ending.
    pub(crate) fn replay_exit_check(&mut self, event_loop: &LoopCtl) -> bool {
        use nfs_game::replay::Mode;
        let Some(r) = self.replay.stream.as_ref() else {
            return false;
        };
        let playback = matches!(r.mode, Mode::Playing | Mode::Exhausted);
        let exhausted = nfs_game::replay::playback_over(r.mode, self.tick);
        let escaped = self.replay.escaped;
        if !(playback && (exhausted || self.replay.race_over || escaped.is_some())) {
            return false;
        }
        self.replay.escaped = None;
        tracing::info!(tick = self.tick, exhausted, race_over = self.replay.race_over, ?escaped, automatic = self.results.is_some(), "replay finished (0x415CB3 / 0x417010 / Esc 0x415299): the race loop is left");
        // after a race's automatic replay that is the end of a race run to its end, filed from
        // the records; a replay started on its own has none and goes back as `STARTREPLAY`'s.
        // An Esc by gGameTick 0x20 set the aborted flag `[0x657E34]` (0x415292): the quit's abort
        let left = if self.results.is_some() && escaped != Some(true) { self.end_finished_race() } else { self.leave_race() };
        if left {
            return false;
        }
        // no front end: 0x4B68F0 (the replay saved at 0x4B69F1), then out of main
        self.save_replay();
        self.stop_race_audio();
        self.sim_shutdown();
        tracing::info!("no front end (FE [0x65B298] = 0): the program ends (0x4B6FAF → 0x4B6FC0)");
        event_loop.exit();
        true
    }

    /// **Esc in a playback** — the race's automatic replay (its result pages up or not) or a loaded replay. The pause
    /// action 0x415110 tests `[0x5E99F4] >= 2` first (0x415110…0x415121) and goes to 0x415201: on the press
    /// (`0x4138D0(8, 1)`, or `[0x5E9400]`) outside a network game (0x415223…0x41522F) it asks 0x50DD60 — `xor al, al`,
    /// always 0 — then by gGameTick 0x20 sets `[0x657E34]` (aborted, 0x415289…0x415292), and leaves: 0x4AB270 (the
    /// race audio, `MusicStop(0)`), 0x4120F0, `[0x606A90] = 0`, `[0x606A8C] = 1`, `[0x606A88] = 0`; in a playback no
    /// `Race_finalize` (0x4152AE `jge`). No pause menu and no dialog test: the queue `[0x60C9C4]` is not read on this
    /// arm, so a result page up does not hold it. `[0x606A8C]` ends the race loop as the stream's end does
    /// ([`Self::replay_exit_check`]). Seen on the running original (`REFERENCE-2026-12-06-ISS4C.md`): Esc on the
    /// summary page and Esc after the pages both went straight back to the menu (`MusicStop(0)` from 0x4AB2BD, no
    /// 0x4AB150). *(Until ISS4C the port opened its pause menu there, and took no Esc with a page up.)*
    pub(crate) fn playback_escape(&mut self) {
        let aborted = self.tick <= 0x20;
        tracing::info!(tick = self.tick, aborted, pages_up = self.results.is_some() && (self.hud_state.pages.page as usize) < self.result_pages().len(), "Esc in a playback (0x415201 → 0x415299): the race loop is left");
        self.replay.escaped = Some(aborted);
    }

    /// **The end of a race frame**, one for the windowed frame (`RedrawRequested`) and for a scripted run's iteration
    /// (`run_scripted_race`), so the two cannot drift apart: the played-back stream's end ([`Self::replay_exit_check`]),
    /// the replay bar's scripted press and its frame, and the diagnostic `NFS_REPLAY_TYPE`, typed into `HReplaySave`'s
    /// name once the bar's scripted press (or a real one) has just opened it (0x430E10, `replay_save_click` reads it from
    /// the field the same way). `true` when the program is ending: the caller returns.
    pub(crate) fn race_frame_epilogue(&mut self, event_loop: &LoopCtl) -> bool {
        // 0x415CB3: the played-back stream's end, after the catch-up loop
        if self.replay_exit_check(event_loop) {
            return true;
        }
        let bar_save_was_up = self.replay_save.up;
        self.run_bar_script();
        // ISS4B-HUDDRAG: the pump hands the mailbox to the trays first (0x425F26…0x425F66), then to the
        // dialog on top and the bar
        self.run_drag_script();
        self.hud_tray_pump();
        self.replay_bar_frame(event_loop);
        // diagnostic: `NFS_REPLAY_TYPE`
        if !bar_save_was_up
            && self.replay_save.up
            && let Some(name) = nfs_game::config::cfg().nfs_replay_type.as_str()
        {
            for c in name.chars() {
                self.replay_save.type_char(c);
            }
        }
        false
    }

    /// Write the port's replay file (`replay.md` §6.2 saves `replay.rpl` after every race; §14.5
    /// explains why this is the port's own format and not the original's 118 312-byte dump).
    /// `Replay_saveDefault` 0x413FD0 has no condition at all: an empty recording and a playback
    /// are written too, the latter as the stream it played. *(Until the audit of 2026-09-26 the
    /// port skipped the save when nothing had been written, which also skipped every playback.)*
    pub(crate) fn save_replay(&mut self) {
        self.replay.saved = true;
        let Some(r) = self.replay.stream.as_mut() else {
            return;
        };
        if r.mode == nfs_game::replay::Mode::Recording {
            r.final_tick = self.tick;
        }
        let path = self.replay.path.clone();
        self.write_replay(&path);
    }

    /// The stream as the port's own file at `path` and the original's `.rpl` beside it.
    fn write_replay(&self, path: &std::path::Path) {
        let Some(r) = self.replay.stream.as_ref() else {
            return;
        };
        let file = nfs_game::replay::ReplayFile {
            setup: self.replay.setup.clone(),
            final_tick: r.final_tick,
            stream: r.stream().to_vec(),
        };
        let bytes = file.write();
        let res = std::fs::create_dir_all(path.parent().unwrap_or(path))
            .and_then(|_| std::fs::write(path, bytes));
        // …and the original's own format beside it (`replay.md` §6.1 + §16): the registry snapshot
        // with the fields the port has values for, the final tick and the same stream
        // `NUMCARS` = cops + players + opponents + traffic (0x4ECF00), the traffic cut to fit nine
        // as the race set it up (0x4ED382…0x4ED399)
        let cops = if self.road.cops_enabled { self.road.cop_count } else { 0 };
        let traffic = self.road.traffic_count.min(9u32.saturating_sub(1 + self.num_opponents + cops));
        let num_cars = cops + 1 + self.num_opponents + traffic;
        // a network race's (`NetSetup` in the setup): the humans and the host's traffic cars kept
        let num_cars = if let Some(n) = file.setup.net.as_ref() { 1 + n.seats.len() as u32 + n.traffic.len() as u32 } else { num_cars };
        // the catalogue's model / sim of an opponent's `.TYPE` for its `.FILENAME` / `.SPECNAME`
        let catalogue = super::race_end::car_catalog(&self.paths);
        let names = |id: u16| catalogue.iter().find(|c| c.id == id).map(|c| (c.model.clone(), c.sim.clone()));
        // the player's slot as 0x4EEDA0 / 0x4EB710 filled it from the race car's own record (a profile's add-on car's
        // included): its names, needles and dial words, which the original's playback builds the car from
        let rec = self.player_car_rec.as_deref().filter(|r| r.id == file.setup.car_id).or_else(|| catalogue.iter().find(|c| c.id == file.setup.car_id));
        // the block's `SPEEDUNITS` (a playback's re-save writes the recording's back, `Replay_saveDefault` 0x413FD0)
        let mph = self.replay.setup.speed_units.map_or_else(|| self.session_mph(), |u| u != 0);
        let rc = rec.map(|rec| {
            let mut rc = nfs_game::replay::RplCar::from_record(rec, mph);
            // the model and sim the race loaded, the names `put_car_names` writes for the slot
            rc.model.clone_from(&file.setup.car);
            rc.sim.clone_from(&file.setup.sim);
            rc
        });
        let rpl = nfs_game::replay::original_rpl_car(&file.setup, file.final_tick, &file.stream, r.ramp, num_cars, &names, rc.as_ref());
        if let Err(e) = std::fs::write(path.with_extension("rpl"), rpl) {
            tracing::debug!(error = %e, "writing the original-format .rpl failed");
        }
        match res {
            Ok(()) => {
                tracing::info!(path = %path.display(), ticks = file.final_tick, bytes = r.written(), "replay saved")
            }
            Err(e) => tracing::warn!(error = %e, "replay save failed"),
        }
    }

    /// `RebuildReplayList` — `%s*.rpl` from the replay directory (0x4E5E1B, and again at
    /// 0x50D45A after a delete), by name.
    pub(crate) fn replay_names(&self) -> Vec<String> {
        let Some(dir) = self.replay.path.parent() else { return Vec::new() };
        let mut names: Vec<String> = std::fs::read_dir(dir)
            .into_iter()
            .flatten()
            .flatten()
            .filter(|e| e.path().extension().is_some_and(|x| x.eq_ignore_ascii_case("rpl")))
            .filter_map(|e| e.path().file_stem().map(|s| s.to_string_lossy().to_string()))
            .collect();
        names.sort();
        names
    }

    /// A playback is running (`REPLAY == 2`, [`nfs_game::replay::Mode::Playing`] or the exhausted frames after it).
    pub(crate) fn playback_running(&self) -> bool {
        self.replay.stream.as_ref().is_some_and(|r| matches!(r.mode, nfs_game::replay::Mode::Playing | nfs_game::replay::Mode::Exhausted))
    }

    /// `Display.SpeedUnits` (registered with id 0x5D, `SPEEDUNITS`, at 0x4E4FFA): the units the accessor dump
    /// (0x4ED653) writes into `[0x657DC0]` at a launch; mph when non-zero.
    pub(crate) fn session_mph(&self) -> bool {
        self.choice_index(choice::DISPLAY_SPEED_UNITS).is_some_and(|(i, _)| i != 0)
    }

    /// `SPEEDUNITS [0x657DC0]` as the race's HUD reads it (HSpeed 0x42E593, HSpeedometer 0x42E741 / 0x42E7D6 /
    /// 0x42E857): in a playback the recording's — `Replay_begin` 0x413CF0's bulk copy (0x413DB6…0x413DCF) restores
    /// it and does not put the session's back (its saved-aside words are 0x657A48…0x657A50, 0x657C84…0x657D5C,
    /// 0x657D5C…0x657D9C and 0x657DB4) — until the next launch's 0x4B4DA0 clears the block and the accessor dump
    /// writes the session's again; otherwise the session's. A file without the word plays in the session's.
    pub(crate) fn hud_mph(&self) -> bool {
        match self.replay.setup.speed_units.filter(|_| self.playback_running()) {
            Some(u) => u != 0,
            None => self.session_mph(),
        }
    }

    /// The fifteen Display globals `0x657DB8…0x657DF0` (ids 0x5B…0x69, `ReplaySetup::display`) as the launch leaves
    /// them in the block: the accessor dump (0x4ED653) writes the value of each one with an accessor — the globals,
    /// as the HUD reads them ([`App::choice_global`]: a `fe = 0` launch has the option file's) — and `DRIVERSNAPSHOT`
    /// 0x67, which no accessor holds, keeps the option file's (`driversnapshot`). `SPEEDUNITS` is the race's
    /// ([`App::session_mph`], what `ReplaySetup::speed_units` records).
    pub(crate) fn session_display(&self) -> [u32; nfs_game::replay::DISPLAY_COUNT] {
        const NAMES: [&str; nfs_game::replay::DISPLAY_COUNT] = [
            choice::DISPLAY_SCREEN_LAYOUT,
            choice::DISPLAY_SPEEDOMETER,
            choice::DISPLAY_SPEED_UNITS,
            choice::DISPLAY_TACH,
            choice::DISPLAY_DAMAGE,
            choice::DISPLAY_MAP,
            choice::DISPLAY_MAP_SCALE,
            choice::DISPLAY_OPP_LIST,
            choice::DISPLAY_SPLIT_TIMES,
            choice::DISPLAY_DISP_COLS,
            // DRIVERSNAPSHOT 0x67: no accessor
            "",
            choice::DISPLAY_TRANSLUCENCY,
            choice::DISPLAY_REAR_VIEW,
            "Display.RecordTime",
            choice::DISPLAY_GEAR,
        ];
        NAMES.map(|name| match name {
            choice::DISPLAY_SPEED_UNITS => u32::from(self.session_mph()),
            "" => self.registry.u32("driversnapshot", 0),
            _ => self.choice_global(name).map_or(0, |(i, _)| i as u32),
        })
    }

    /// The recording's Display globals while a playback runs (`Replay_begin` 0x413CF0's bulk copy 0x413DB6…0x413DCF
    /// restores `0x657DB8…0x657DF0` and puts none back; the next launch's 0x4B4DA0 clears the block and the
    /// accessor dump writes the session's again). `None` otherwise, or for a file that carries none.
    pub(crate) fn playback_display(&self) -> Option<&[u32; nfs_game::replay::DISPLAY_COUNT]> {
        self.replay.setup.display.as_ref().filter(|_| self.playback_running())
    }

    /// `SCREENLAYOUT [0x657DB8]` as the race's HUD takes it: the HUD's setup 0x424460 passes the global to
    /// `HUD_init` 0x41E170 (0x424478), whose 0x41F7A0 makes the record named "Config <n+1>" (table 0x5CCB38) at the
    /// screen's size the current one — its element positions and its cfg2 options (the in-race options rebuild
    /// 0x4267A0 → 0x41E2B0 takes the global again). The session 0x4B67B0 calls the setup (0x4B6878) after
    /// `Replay_begin` (0x4B67CC), so a playback's is the recording's ([`App::playback_display`]); otherwise
    /// `Display.ScreenLayout`.
    pub(crate) fn hud_layout(&self) -> usize {
        match self.playback_display() {
            Some(d) => d[nfs_game::replay::DISPLAY_SCREENLAYOUT] as usize,
            None => self.choice_index(choice::DISPLAY_SCREEN_LAYOUT).map_or(0, |(i, _)| i),
        }
        .min(3)
    }

    /// The trays' box at the HUD's setup: `TRANSLUCENCY [0x657DE4]` 0 (0x425298 → 0x41E540, the cfg1 `+0x14` top
    /// byte 0x80) — the recording's in a playback (as [`App::hud_layout`]: the setup runs after `Replay_begin`).
    pub(crate) fn hud_boxes_at_setup(&self) -> bool {
        match self.playback_display() {
            Some(d) => d[nfs_game::replay::DISPLAY_TRANSLUCENCY] == 0,
            None => self.choice_index(choice::DISPLAY_TRANSLUCENCY).is_none_or(|(i, _)| i == 0),
        }
    }

    /// The horn button as the car reads it (`human+0xD86`, bit 1 of the packet `[0x5E9664]`,
    /// copied by 0x4991E0 and read by the horn sound 0x4A7660 / 0x4A7080): in a playback the
    /// packet is the stream's (`Replay_playbackInput` 0x4144B0 overwrites it), so the key held
    /// now is not read — PAD-END; the stream's own horn bit is (PAD-END2: the port's streams carry it
    /// since the recorder stores the whole byte as 0x4143F0 does; an older stream has none).
    pub(crate) fn live_horn(&self) -> bool {
        if self.playback_running() {
            return self.replay.stream.as_ref().is_some_and(|r| r.horn);
        }
        self.input.held(Action::Horn)
    }

    /// **`STARTREPLAY`** (slot 51, 0x50D390): `[0x699FC9] = 1` — "this is a replay playback" —
    /// then `PLAYGAME`. The launch (0x4D5372…0x4D5425) sends option 0x97 = 2 and 0x110 =
    /// `"%s.rpl"` over `Replay.List`'s current name, and the start check 0x4D5730 skips the
    /// game-type switch and the car checks for it (0x4D5786). Here: that file read, the stream set
    /// playing, the race set up from its snapshot, and the race started.
    pub(crate) fn start_replay(&mut self, event_loop: &LoopCtl) {
        let names = self.replay_names();
        let Some(name) = names.get(self.fe.replay_sel.min(names.len().saturating_sub(1))).cloned() else { return };
        let Some(dir) = self.replay.path.parent().map(|d| d.to_path_buf()) else { return };
        let path = dir.join(format!("{name}.rpl"));
        // the port's own file beside the listed `.rpl` is read first (`replay.md` §17): it names the car's
        // body style and carries a network race's humans (§18.15), which the single-car `.rpl` cannot
        // an original-format file's slot carries the race car's own names, needles and dial words (`RplCar`)
        let mut rpl_car = None;
        let Some(f) = std::fs::read(path.with_extension("prpl"))
            .ok()
            .and_then(|d| nfs_game::replay::ReplayFile::parse(&d))
            .or_else(|| {
                let d = std::fs::read(&path).ok()?;
                rpl_car = original_rpl_car_of(&d);
                read_replay_file(&d)
            })
        else {
            tracing::warn!(path = %path.display(), "not a replay file");
            return;
        };
        // `STARTREPLAY` is `PLAYGAME` with `[0x699FC9]` set (0x50D390): the hand-off and the front
        // end's exit (0x4D5B53, 0x4D2DE0) come before the race's load
        self.fe_launch_handoff();
        let mut setup = f.setup.clone();
        resolve_replay_car(&self.paths, &mut setup);
        let req = AssetRequest { track: &setup.track, derby: false, model: &setup.car, style: None, sim: &setup.sim, sim_default: true, failed: "replay load failed" };
        let Some((mut track, c, sim)) = self.load_assets(req) else { return };
        let car = (c, sim);
        tracing::info!(path = %path.display(), track = setup.track, car = setup.car, "front end: start replay");
        let race_class = super::race_start::race_class(&setup.sim);
        self.specs = CarSpecs::from_sim(&car.1, race_class);
        // `.TINYCAR` (cheat bit 1) at the `.sim` load, 0x49C9B2
        if self.cheat_bits & CHEAT_TINY != 0 {
            self.specs.apply_tinycar();
        }
        // 0x49CB50 folds the car's stock parts (0x4EE9A0) and the neutral sliders (0x4EED2D) — the
        // replay file carries neither a part list nor sliders of its own here, so the car is a fresh
        // catalogue car (`fold_fresh_car`)
        let (entry, has_own) = replay_car_record(&self.paths, &setup, rpl_car.as_ref());
        if let Some(e) = &entry {
            let table = self.fe_parts_table();
            // `.TRANSMISSION` is the recording's (`carinfo+0xC` of the restored block, `player_automatic`); a file
            // from before the field takes the session's option (PORT-DEVIATION D22, logged below)
            let automatic = setup.transmission.unwrap_or_else(|| {
                tracing::info!("replay: no .TRANSMISSION in the setup, the session's Car.Transmission option is used (PORT-DEVIATION D22)");
                self.player_automatic()
            });
            // the car-info record of slot 0 `Replay_begin` 0x413CF0 restored: `.PARTINDEX`, `.PARTDAMAGE`, the
            // sliders (0x49C4C0 builds `car+0x768` from them, 0x49CB50 / 0x49D290 fold them in, parts first)
            match setup.player.as_ref().and_then(|c| c.parts.as_ref().map(|ids| (c, ids))) {
                Some((c, ids)) => {
                    let parts: Vec<&nfs_formats::career::Part> = ids.iter().filter_map(|id| table.iter().find(|p| p.id == *id)).collect();
                    self.specs.apply_parts(&parts, &e.sim_family);
                    self.specs.parts = parts
                        .iter()
                        .enumerate()
                        .map(|(i, p)| nfs_physics::specs::InstalledPart::new(p.kind, p.zone_mask.map(|b| b != 0), p.condition, c.part_damage.get(i).copied().unwrap_or(p.state as f32)))
                        .collect();
                    self.specs.apply_setup(&c.setup.unwrap_or(nfs_game::career::CAR_SETUP_DEFAULT), automatic);
                }
                None => {
                    tracing::info!("replay: no car record in the setup, the car is a fresh catalogue car (PORT-DEVIATION D22)");
                    nfs_game::career::fold_fresh_car(&mut self.specs, &e.stock_parts, &table, &e.sim_family, automatic);
                }
            }
        }
        // `SCENENUMBER` 0x1C (`fac+0x24`): the skill test's scene the recorded race ran in (its cones and smackables
        // are bodies the car met), loaded with the track as the launch does (0x4ECDF0)
        self.skill = None;
        if let Some(n) = setup.scene.filter(|n| *n > 0) {
            let suffix = format!("_st{n}.scn");
            match track.load_scene(&suffix) {
                Ok(Some(scene)) => {
                    // the scene's triggers are the test (start pose 0x410430, arrows, cones, finish): `SkillTest`
                    self.skill = Some(SkillTest::from_scene(&scene, &track.name));
                    track.extra_scenes.push(scene);
                }
                other => tracing::error!(suffix, result = ?other.err(), "replay: the recorded skill-test scene is missing"),
            }
        }
        // the car slot is the recording's (`Replay_begin` 0x413CF0 copies the whole recorded block
        // over `0x6573E8`, `.TYPE` among it): its record's engine sound set, dials and `nfs5.car`
        // id — until 2026-10-01 a playback kept the last race's three (EV1 audit)
        self.player_car_id = entry.as_ref().map(|e| e.id);
        // a recorded own record (or an `.rpl`'s own fields) is the race car's record again (the needles, the
        // track records' family); a catalogue car's is looked up by id as before
        self.player_car_rec = entry.as_ref().filter(|_| has_own).map(|e| Box::new(e.clone()));
        if let Some(e) = &entry {
            self.snd.sound_set = e.sound_set.clone();
            self.dials = Some((e.dial_kmh, e.dial_mph, e.dial_tach));
        }
        self.apply_replay_launch_block(&setup);
        // the mission the recorded block describes (its launch words): the HUD's time trays and the rest of the
        // mission arms run as in the recorded race; none for a plain race (a mission left over from the last race
        // is not the recording's)
        self.mission = setup.mission.as_ref().and_then(|w| {
            let m = career_ui::MissionStart::from_replay_words(&self.paths, w, setup.scene);
            if m.is_none() {
                tracing::info!("replay: the recorded mission matches no nfs5.fac record, no mission HUD (PORT-DEVIATION D22)");
            }
            m
        });
        self.track = track;
        // the catalogue record's body style and roof, as the live race's car had them
        self.car = match &entry {
            Some(e) => car.0.with_style(e.variant).with_cabrio(e.cabrio),
            None => car.0,
        };
        self.sim_name = setup.sim.clone();
        // the recorded block's race options (`RaceSetup::replay`); `RACE_TYPE` / `FEGAME_TYPE`'s three
        // are `apply_replay_launch_block`'s above, the grid `apply_replay_net`'s below
        let rs = RaceSetup::replay(&setup, self.race_setup());
        self.apply_race_setup(rs);
        self.traffic_seed = setup.seed;
        self.replay.stream = Some(nfs_game::replay::Replay::playing(f.stream, f.final_tick));
        self.replay.setup = setup;
        self.apply_replay_net();
        // the menu comes back when the playback ends (`leave_race`)
        self.fe.after_replay = true;
        self.fe_hand_over(self.fe.game_type, event_loop);
    }

    /// The launch-block words of a recording a playback takes from it (`Replay_begin` 0x413CF0's bulk
    /// restore over `0x6573E8`; replay.md 2026-10-01): `RACE_TYPE` 0x10 (+0x04) decides the lap
    /// knockout (3, the race's `quick_knockout`), the cops race (1: `cops_race`, four cops, 0x4ED0BC...
    /// 0x4ED282) and the rest of what the race reads of it; `FEGAME_TYPE` 0x30 (+0x00) is read by
    /// [`App::block_game_type`] (and a mission's two cops, 0x4ED0A5...0x4ED0E7); `.CAMERA` 0x148 is
    /// slot 0's list (+0xCA4 +0x208), the four views the race's camera cycles. A field the file does
    /// not carry (a `.prpl` from before them) falls back and says so: single race (not a lap knockout),
    /// the front end's current `Game.GameType`, the last launch's camera list (PORT-DEVIATION D22).
    pub(crate) fn apply_replay_launch_block(&mut self, setup: &nfs_game::replay::ReplaySetup) {
        self.ko.quick_knockout = setup.race_type == Some(3);
        self.road.cops_race = setup.race_type == Some(1);
        self.road.cop_count = if setup.fegame_type == Some(9) { 2 } else { 4 };
        match setup.camera.as_ref().filter(|c| !c.is_empty()) {
            Some(c) => self.camera_cycle = c.iter().map(|&v| v as u16).collect(),
            None => tracing::info!(cycle = ?self.camera_cycle, "replay: no camera list in the setup, the last launch's stays (PORT-DEVIATION D22)"),
        }
        // `DERBY` 0x1B and `NOCOLLISION` 0x29 are block words too: the smash-up cheat the race ran under (the
        // session's own bit comes back when the playback is left) and a positional network race's car-car pass
        if let Some(d) = setup.derby {
            let live = *self.cheat_bits_live.get_or_insert(self.cheat_bits);
            self.cheat_bits = if d { live | CHEAT_DERBY } else { live & !CHEAT_DERBY };
            self.net_launch.derby = d && setup.net.is_some();
        }
        if let Some(nc) = setup.nocollision {
            self.net_launch.nocollision = nc && setup.net.is_some();
        }
        if setup.race_type.is_none() || setup.fegame_type.is_none() {
            tracing::info!(race_type = ?setup.race_type, fegame_type = ?setup.fegame_type, "replay: no RACE_TYPE / FEGAME_TYPE in the setup, a single race under the current Game.GameType (PORT-DEVIATION D22)");
        }
    }

    /// **0x50D3C0**, the "yes" to 808: `"%s%s.rpl"` over the replay directory and `Replay.List`'s
    /// current name (0x50D402), removed when it exists (0x50D412…0x50D425), then the list rebuilt.
    /// The directory is this port's own save directory, never the game's.
    pub(crate) fn kill_selected_replay(&mut self) {
        let names = self.replay_names();
        let Some(name) = names.get(self.fe.replay_sel.min(names.len().saturating_sub(1))) else { return };
        if let Some(dir) = self.replay.path.parent() {
            let path = dir.join(format!("{name}.rpl"));
            match std::fs::remove_file(&path) {
                Ok(()) => tracing::info!(path = %path.display(), "replay deleted"),
                Err(e) => tracing::warn!(path = %path.display(), error = %e, "replay delete failed"),
            }
        }
        let n = self.replay_names().len();
        self.fe.replay_sel = self.fe.replay_sel.min(n.saturating_sub(1));
        self.bind_lists();
    }

    /// **The button going down over the replay bar** — `WM_LBUTTONDOWN`, 0x42D8EC's event 2. The
    /// original never answers it here: the message pump only drops it into the single mailbox
    /// `[0x610A6C]` (0x435180); `RaceFrame`'s own pump (0x425EF0, called once per frame at
    /// 0x415520) is its only reader, at 0x4264B5…0x4264CC — so a press taken between two pump
    /// calls waits for the next one. *(Until 2026-09-27 the port answered the press right here, on
    /// the button's down event, up to one frame before the original would — `replay.md` §18.11's
    /// gap.)* This only latches the position (a hit test against the seven cells, no state
    /// change — `bar_event` steps `BarState` and is left for [`App::replay_bar_apply_press`], the
    /// pump's own call); a second press before the first is consumed overwrites it, as the one
    /// mailbox slot does.
    pub(crate) fn replay_bar_latch(&mut self) -> bool {
        use nfs_game::replay::bar_cell_at;
        // `REPLAY == 2` (0x426463): through the exhausted frames too
        if !self.replay.stream.as_ref().is_some_and(|r| matches!(r.mode, nfs_game::replay::Mode::Playing | nfs_game::replay::Mode::Exhausted)) || self.hud.is_none() {
            return false;
        }
        let Some((cx, cy)) = self.fe.cursor else { return false };
        let (cells, _) = Hud::bar_geometry();
        if bar_cell_at(&cells, cx.floor() as i32, cy.floor() as i32).is_none() {
            return false;
        }
        self.hud_state.bar_press = Some((cx, cy));
        true
    }

    /// **A press on the replay bar, answered** — `HReplay`'s slot 9 0x42D880, called from
    /// [`App::replay_bar_frame`] with the mailbox's latched position (or, for the scripted
    /// diagnostics that call it directly, the pointer put there for one script step). While
    /// `REPLAY == 2` (0x426463…0x4264CC) whenever the dialog on top answered nothing, which a press
    /// always is (the dialogs act on the release). The answer ([`nfs_game::replay::BarEvent`]) goes
    /// through the pump (7, 0xE, 0xF, 0x4264D1…0x4264E8) and then `RaceFrame`'s action switch
    /// (0x415520 → 0x414850):
    ///
    /// * 6 → command 8, the next camera (0x414901…): stepped here at once, as `RaceFrame` does it
    ///   within the frame, frozen or not;
    /// * 7 → the pump sets `[0x60CA10] = 1` and `MusicPlay(0, 0)` (0x4266BD; a playback has no race
    ///   music, not carried), then command 1: `[0x606868] = 1`, `[0x657428] = 1`, and the session
    ///   loop plays the stream again from the start (0x4B6EF4…) — whose `0x426A80(1)` finds
    ///   `[0x60CA10]` and queues **no** pages, clearing it (0x426C1C, 0x426C6C);
    /// * 8 → command 3, the pause toggle `[0x606860] ^= 1`;
    /// * 9 → command 2, quit: `[0x606868] = 1`, the session loop's exit with `REPLAY` 2 (as the
    ///   playback running out, `App::replay_tick`);
    /// * 0xA…0xD → commands 4…7, the speed;
    /// * 0xE → every dialog closed and popped, then — unless aborted `[0x657E34]`, `[0x60C9B4]` or
    ///   `DERBY` — `0x426C90(1)`: the result pages again, **without** the race's `HCongrats` (its
    ///   argument skips it, 0x426CF2) (0x42664B…0x4266AB);
    /// * 0xF → `HReplaySave` (0x4264EE…0x42663C).
    ///
    /// Not carried: the network variant (`+0x198`). *(The tooltips 0x42DD10 and the auto-hide
    /// `+0x124` are ported since 2026-09-27: `Hud::replay_bar`, `App::replay_bar_frame`.)*
    fn replay_bar_apply_press(&mut self, cx: f32, cy: f32, event_loop: &LoopCtl) -> bool {
        use nfs_game::replay::bar_cell_at;
        if !self.replay.stream.as_ref().is_some_and(|r| matches!(r.mode, nfs_game::replay::Mode::Playing | nfs_game::replay::Mode::Exhausted)) || self.hud.is_none() {
            return false;
        }
        let (cells, _) = Hud::bar_geometry();
        let Some(cell) = bar_cell_at(&cells, cx.floor() as i32, cy.floor() as i32) else { return false };
        self.replay_bar_cell(cell, 1, event_loop)
    }

    /// **A pad key on the replay bar** (PAD-END2, PORT-DEVIATION D10: the original's bar is the pointer's
    /// alone, `replay_bar_apply_press`): the key presses the cell its meaning is, as a click would, and
    /// the bar is shown (`away` = 0, 0x42D8A0). A play / pause, d-pad right / left the speed step up / down,
    /// d-pad up the result pages again, d-pad down the restart (a network replay's previous car), X the
    /// save dialog, B quit; Y is the camera already (the bindings' `CameraView`, D44). `true` when the key
    /// pressed a cell.
    pub(crate) fn pad_replay_bar_key(&mut self, k: nfs_input::MenuNav, event_loop: &LoopCtl) -> bool {
        use nfs_input::MenuNav as N;
        // the bar's cells (`BAR` order): 1 rest, 2 paus / next car, 3 quit, 4 speed, 5 Irac, 6 save; the
        // speed cell steps up (`+0x174` 5 → 6 → 7 → 8 → 5), so "down" is three steps and the last answers
        let (cell, presses) = match k {
            N::Select => (2, 1),
            N::Right => (4, 1),
            N::Left => (4, 3),
            N::Up => (5, 1),
            N::Down => (1, 1),
            N::Aux => (6, 1),
            N::Back => (3, 1),
            // D54's front-end keys (Start, View, the shoulders) mean nothing here
            N::Alt | N::Start | N::View | N::Prev | N::Next | N::PageUp | N::PageDown | N::ScrollUp | N::ScrollDown => return false,
        };
        if !self.replay.stream.as_ref().is_some_and(|r| matches!(r.mode, nfs_game::replay::Mode::Playing | nfs_game::replay::Mode::Exhausted)) || self.hud.is_none() {
            return false;
        }
        self.hud_state.replay_bar.away = 0;
        self.replay_bar_cell(cell, presses, event_loop)
    }

    /// The replay-save dialog's pad keys (PAD-END2, D10): A saves — under the name typed, else the first
    /// free default (the original's field starts empty, 0x42E040; the pad cannot type) — and B closes it
    /// (the second button, 0x12). Both go through the click's path (`replay_save_click`).
    pub(crate) fn pad_replay_save_key(&mut self, k: nfs_input::MenuNav) -> bool {
        use nfs_input::MenuNav as N;
        match k {
            N::Select => {
                if self.replay_save.name.is_empty() {
                    self.replay_save.name = self.default_replay_name();
                }
                self.replay_save_click(0);
                true
            }
            N::Back => {
                self.replay_save_click(1);
                true
            }
            _ => false,
        }
    }

    /// The overwrite question's pad keys (PAD-END2, D10): the d-pad picks yes / no (the question opens on
    /// "no"), A answers the pick, B is "no" (`replay_overwrite_click`).
    pub(crate) fn pad_overwrite_key(&mut self, k: nfs_input::MenuNav) -> bool {
        use nfs_input::MenuNav as N;
        match k {
            N::Up | N::Left => self.replay_save.sel = 0,
            N::Down | N::Right => self.replay_save.sel = 1,
            N::Select => self.replay_overwrite_click(usize::from(self.replay_save.sel)),
            N::Back => self.replay_overwrite_click(1),
            _ => return false,
        }
        true
    }

    /// The first free `Replay<n>` (n from 1) among the saved replays: the pad's save name when the field
    /// is empty. A port-side name (the original pre-fills nothing; its own default is `replay.rpl`, the
    /// automatic save of every race, which a manual save must not overwrite unasked).
    fn default_replay_name(&self) -> String {
        (1..)
            .map(|n| format!("Replay{n}"))
            .find(|name| !self.replay_file(name).exists() && !self.replay_file(name).with_extension("rpl").exists())
            .unwrap_or_default()
    }

    /// A press on bar cell `cell` (0x42D880's answer): `presses` > 1 steps the speed cell's counter that
    /// many times and answers the last (a pad's "slower" is three steps of the cycle).
    fn replay_bar_cell(&mut self, cell: usize, presses: usize, event_loop: &LoopCtl) -> bool {
        use nfs_game::replay::{bar_event, BarEvent};
        // `+0x198`, built for `FEGAME_TYPE 3` only (0x424F7B): a network race's replay has the network bar
        for _ in 1..presses {
            let _ = bar_event(cell, &mut self.hud_state.replay_bar, self.replay_net.is_some());
        }
        let Some(ev) = bar_event(cell, &mut self.hud_state.replay_bar, self.replay_net.is_some()) else { return false };
        tracing::info!(tick = self.tick, cell, event = ev.code(), "replay bar (0x42D880)");
        match ev {
            BarEvent::Camera => {
                let skidpad = self.track.name.eq_ignore_ascii_case("skidpad");
                self.replay.camera = nfs_game::replay::next_camera(self.replay.camera as usize, skidpad) as u8;
            }
            BarEvent::Restart => {
                // command 1 is the only writer of `[0x657428]` (0x4148A0): the same frame's pause plumbing
                // (0x4157DE → 0x4157F2) runs 0x4AB360, whose `MusicStop(0)` (0x4AB3EF → 0x4AE3C0) stops the
                // song at once — the race's jingle, say — where the replay pass's own `AudioLoadTrack`
                // (`MusicStop(1500)`) would fade it (the network bar keeps this cell, 0x42D3CD)
                tracing::info!(tick = self.tick, playing = self.snd.music.is_some(), "MusicStop(0) (0x4AB3EF, [0x657428] set by the bar's restart)");
                if let (Some(a), Some(m)) = (&self.snd.audio, self.snd.music.as_mut()) {
                    m.stop(a);
                }
                self.replay_again(event_loop, false)
            }
            // `+0x199` flips with `[0x606860]` unconditionally (0x42DA24…0x42DA34, no `[0x606A90]`
            // test); the actual freeze/resume — 0x4157CE's plumbing, gated on the pause menu being
            // down — is `App::sync_audio_pause`'s edge on `self.paused || self.replay.frozen`
            // (`replay.md` §18.11's second gap: re-checked 2026-09-27, already matched — flipping
            // `frozen` here has no visible effect while `self.paused` already holds the race
            // frozen, and the deferred toggle takes hold exactly when the pause menu closes, since
            // `frozen` itself carries it through)
            BarEvent::Pause => self.replay.frozen = !self.replay.frozen,
            BarEvent::Quit => {
                let left = if self.results.is_some() { self.end_finished_race() } else { self.leave_race() };
                if !left {
                    event_loop.exit();
                }
            }
            BarEvent::Speed(sp) => self.replay.speed = sp,
            BarEvent::Results => {
                self.paused = false;
                self.hud_state.pause_confirm = None;
                self.replay_save.up = false;
                self.replay_save.overwrite = false;
                // the gates `[0x657E34]` (aborted — such a race is left, never replayed here),
                // `[0x60C9B4]` (not in this port) and `DERBY` (0x4266A0: `[0x657400] == 0`) — the Smash Up
                // cheat closes the dialogs and queues nothing
                if self.cheat_bits & CHEAT_DERBY == 0
                    && let Some(r) = self.results.as_mut()
                {
                    // `0x426C90(1)`: the queue from its start, no `HCongrats`
                    r.congrats = false;
                    self.hud_state.pages.page = 0;
                    self.hud_state.pages.tick = self.tick;
                    self.hud_state.pages.seen = None;
                    self.hud_state.pages.open_tick = None;
                    self.hud_state.pages.closing = None;
                }
            }
            BarEvent::Save => self.open_replay_save(),
            // 0x42D8FC…: `[0x606858]` steps (wrapping in `[0, [0x5E8BFC])`) and the camera is applied to
            // the new viewed car — a network replay's humans, by race index
            BarEvent::NextCar | BarEvent::PrevCar => {
                if let Some(rn) = self.replay_net.as_ref() {
                    let n = rn.seats.iter().filter(|i| **i != u32::MAX).count() + 1;
                    self.replay_view = if ev == BarEvent::NextCar { (self.replay_view + 1) % n } else { (self.replay_view + n - 1) % n };
                    tracing::info!(view = self.replay_view, "network replay bar: the viewed car (0x42D8FC)");
                }
            }
        }
        true
    }

    /// **The bar's frame** (`nfs_game::replay::BarState`), once per `RaceFrame` of a playback — the
    /// original's order: the pump's slot-9 call first (0x415520 → 0x4264CC: the mailbox's press,
    /// if any, answered — 0x4264B5…0x4264CC — then `away` and the cells' hover counts,
    /// 0x42D892…0x42DCE2; the pump calls it whenever the top dialog answered 0, which the port's
    /// dialogs always do between presses), then the draw's open / close (0x42D22F…0x42D282, at
    /// `[0x606AC8]`), then the HUD frame's pin (0x425CF5…0x425D22: any dialog queued — the pause
    /// menu or its question, a result page, `HReplaySave` or its overwrite question).
    pub(crate) fn replay_bar_frame(&mut self, event_loop: &LoopCtl) {
        // the mailbox is taken and cleared here whatever the guard below finds — 0x435410 runs
        // unconditionally at the pump's head, before any `REPLAY` test
        if let Some((cx, cy)) = self.hud_state.bar_press.take() {
            self.replay_bar_apply_press(cx, cy, event_loop);
        }
        if !self.replay.stream.as_ref().is_some_and(|r| matches!(r.mode, nfs_game::replay::Mode::Playing | nfs_game::replay::Mode::Exhausted)) || self.hud.is_none() {
            return;
        }
        let (cells, frame) = Hud::bar_geometry();
        let pointer = self.fe.cursor.map(|(x, y)| (x.floor() as i32, y.floor() as i32));
        self.hud_state.replay_bar.count(&cells, frame, pointer, self.replay_net.is_some());
        let clock = self.hud_clock();
        self.hud_state.replay_bar.transition(clock);
        let page_up = self.results.is_some() && usize::from(self.hud_state.pages.page) < self.result_pages().len();
        let queued = self.paused || self.replay_save.up || self.replay_save.overwrite || page_up;
        self.hud_state.replay_bar.pin(queued);
    }

    /// The bar's 0xF, in the pump (0x4264EE…0x42663C): the dialog on top closed (slot 5(0)) and
    /// **every** queued dialog popped — the result pages and the pause menu go — then
    /// `HReplaySave` queued and opened (slot 5(1)), the typed-key queue emptied (0x435060), and,
    /// unless the bar's `+0x199` is already set (0x42E010), `+0x199 = 1` (0x42E020) and event 8
    /// returned — command 3, the replay paused.
    fn open_replay_save(&mut self) {
        self.paused = false;
        self.hud_state.pause_confirm = None;
        self.hud_state.pages.page = self.result_pages().len() as u8;
        self.replay_save.up = true;
        self.replay_save.overwrite = false;
        self.replay_save.opened = Some(Instant::now());
        if !self.replay.frozen {
            self.replay.frozen = true;
        }
    }

    /// `HReplaySave`'s answer to a click (slot 9, 0x42E310, only while fully open, 0x42E325): the
    /// first button with a name typed (0x430E20) — `"%s%s.rpl"` (0x5CCEC4) over the save
    /// directory `[0x65B360]`, and 0x59DC30: when that file exists, **0x11**; otherwise
    /// `Replay_saveAs("%s.rpl")` 0x414660 and **0x10**; the second button **0x12**. The pump
    /// (0x425FA6, table 0x426718): 0x10 and 0x12 close it (slot 5(2)) and clear the bar's `+0x199`
    /// (0x42E030) with event 8 — the replay goes on (0x4263BB / 0x426446…0x42645E); 0x11 closes it
    /// and raises `HYesNoOverlay` with 18139 / 18140, `[0x60CA9D] = 1` (0x4263D1…0x42643D).
    pub(crate) fn replay_save_click(&mut self, button: usize) {
        if !self.replay_save.up || self.replay_save.overwrite {
            return;
        }
        match button {
            0 if !self.replay_save.name.is_empty() => {
                if self.replay_file(&self.replay_save.name).with_extension("rpl").exists() {
                    tracing::info!(name = %self.replay_save.name, "replay save: the file exists (0x11)");
                    self.replay_save.overwrite = true;
                    self.replay_save.sel = 1;
                } else {
                    self.replay_save_as(&self.replay_save.name.clone());
                    self.close_replay_save();
                }
            }
            1 => self.close_replay_save(),
            _ => {}
        }
    }

    /// The overwrite question's answer (`HYesNoOverlay` 0x437770): yes 0x1C with `[0x60CA9D]` —
    /// the flag cleared, `0x42E480(1)` (the save, forced), 0x42E030, the question closed, event 8
    /// (0x4261BF…0x4261FE); no 0x1D — the question closed and `HReplaySave` queued again with its
    /// name (0x426272…0x4262D8).
    pub(crate) fn replay_overwrite_click(&mut self, button: usize) {
        if !self.replay_save.up || !self.replay_save.overwrite {
            return;
        }
        self.replay_save.overwrite = false;
        if button == 0 {
            self.replay_save_as(&self.replay_save.name.clone());
            self.close_replay_save();
        } else {
            self.replay_save.opened = Some(Instant::now());
        }
    }

    /// 0x10 / 0x12 / the yes: the dialog closed and the bar's `+0x199` cleared (0x42E030), and event
    /// 8 — command 3, which **toggles** `[0x606860]` (0x4148BB).
    fn close_replay_save(&mut self) {
        self.replay_save.up = false;
        self.replay_save.overwrite = false;
        self.replay.frozen = !self.replay.frozen;
    }

    /// `<save dir>/<name>` — `[0x65B360]` is `SaveData\` (`career.md` §1); this port's own save
    /// directory, never the game's.
    pub(crate) fn replay_file(&self, name: &str) -> std::path::PathBuf {
        self.replay.path.parent().map(|d| d.join(format!("{name}.prpl"))).unwrap_or_else(|| format!("{name}.prpl").into())
    }

    /// **`Replay_saveAs`** 0x414660 — 0x413FD0 with the name: the final tick taken from the clock
    /// only while recording (`[0x5E99F4] == 0`), the snapshot with `REPLAY = 2`, the tick and the
    /// stream, written to `"%s%s"` over `[0x65B360]` and `"%s.rpl"` of the name (0x42E410…0x42E430).
    /// The port writes its own file and the original's `.rpl` beside it, as its default save does.
    fn replay_save_as(&mut self, name: &str) {
        if let Some(r) = self.replay.stream.as_mut()
            && r.mode == nfs_game::replay::Mode::Recording
        {
            r.final_tick = self.tick;
        }
        let path = self.replay_file(name);
        self.write_replay(&path);
    }

    /// **The automatic replay** — the session loop after a race that reached race over
    /// (0x4B6ECD…0x4B6F18, `replay.md` §10): not network (`FEGAME_TYPE 3`), `REPLAY <= 1`, and
    /// `[0x606A88]` clear (no "race again" pending) → `REPLAY = 2`, 0x412030 (stops the force
    /// feedback effects, which this port does not have), `[0x5E99F4] = 2`, `[0x657428] = 0`, and
    /// back to 0x4B6D9F: the same race set up again (0x4ACB80, 0x4A88A0, 0x471B60, 0x414EB0,
    /// 0x4640B0, 0x413EA0) with no reload, played from the buffer still in memory. Its `RaceFrame`
    /// opens with `0x426A80(REPLAY == 2)` (0x41533A), whose `true` arm reopens the result pages
    /// from the records (0x426B50…0x426C63). The port's race start reloads the track, as its
    /// "race again" does. What the restart does not touch survives it: the records, the track
    /// record already entered, the mission's verdict and the records page.
    pub(crate) fn start_auto_replay(&mut self, event_loop: &LoopCtl) {
        self.auto_replay_due = false;
        if !self.replay.stream.as_ref().is_some_and(|r| matches!(r.mode, nfs_game::replay::Mode::Recording | nfs_game::replay::Mode::Full)) {
            return;
        }
        self.replay_again(event_loop, true);
    }

    /// Race over ends `RaceFrame` (0x415D17) and the session loop restarts the race as its replay: after a tick,
    /// the automatic replay when [`App::simulate`] asked for it. The windowed frame stops its catch-up loop
    /// on `true`, a scripted run's iteration goes on to its own checks.
    pub(crate) fn start_auto_replay_if_due(&mut self, event_loop: &LoopCtl) -> bool {
        if !self.auto_replay_due {
            return false;
        }
        self.start_auto_replay(event_loop);
        true
    }

    /// The session loop's "play it (again)" arm (0x4B6EF4…0x4B6F18): `REPLAY = 2`, `[0x5E99F4] = 2`,
    /// `[0x657428] = 0`, back to 0x4B6D9F. `pages` is whether the replay's `0x426A80(1)` queues the
    /// result pages — not after the bar's restart, which set `[0x60CA10]` (0x426C1C).
    pub(crate) fn replay_again(&mut self, event_loop: &LoopCtl, pages: bool) {
        let (Some(renderer), Some(window)) = (self.renderer.take(), self.window.take()) else { return };
        if let Some(r) = self.replay.stream.as_mut() {
            r.replay_in_place();
        }
        tracing::info!(tick = self.tick, "automatic replay (0x4B6EFB): the race again from the recorded stream");
        let results = self.results.take();
        let hud_records = self.hud_state.hud_records.take();
        let mission_result = self.mission_result.take();
        let replay_saved = self.replay.saved;
        self.stop_race_audio();
        self.paused = false;
        // `[0x606AC8]` runs on through the pass (`hud_clock_base`)
        self.hud_state.hud_clock_base += self.tick as f64;
        self.tick = 0;
        self.race_pass = true;
        self.start_race(renderer, Some(window), event_loop);
        self.hud_state.hud_records = hud_records;
        self.mission_result = mission_result;
        self.replay.saved = replay_saved;
        self.results = results.map(|r| RaceResults { opened: self.tick, congrats: pages, ..r });
        // TEST GLUE: `NFS_HUD_KEYS_REPLAY`, the scripted keys of the replay's pass, whose ticks count from 0 again
        if let Some(s) = nfs_game::config::env_indexed("NFS_HUD_KEYS_", "REPLAY") {
            self.hud_state.hud_key_script = super::glue::scripted::parse_hud_keys(&s).into();
        }
        if pages {
            self.open_result_pages();
        } else {
            // `[0x60CA10]`: nothing queued (0x426C1C), the flag cleared (0x426C6C)
            self.hud_state.pages.page = self.result_pages().len() as u8;
        }
        tracing::info!(pages = ?self.result_pages(), queued = pages, "result pages over the replay (0x426A80(1))");
    }
}

/// **`HReplaySave`** — built once per race by the HUD's init (0x424EA4 → `[0x60C9B0]`), so its
/// name field keeps what was typed until the race is set up again; on the queue while `up`.
#[derive(Default)]
pub(crate) struct ReplaySave {
    pub(crate) up: bool,
    /// the field's buffer `+0x108`, at most `+0x14C` = 11 characters (0x42E0FA, 0x430D30)
    pub(crate) name: String,
    /// the overwrite question: `HYesNoOverlay` `[0x60C9AC]` with 18139 / 18140 (0x4263D1…0x42643D)
    /// and `[0x60CA9D] = 1`, raised in the dialog's place when the name exists
    pub(crate) overwrite: bool,
    /// the overwrite question's picked button, 0 yes / 1 no (the port's own, like the pause menu's
    /// `pause_confirm`: the pointer moves it, the pad's d-pad too; PAD-END2)
    pub(crate) sel: u8,
    /// when the dialog opened, for the caret's blink (`[0x606AC8]` runs on through the pause)
    pub(crate) opened: Option<Instant>,
}

impl ReplaySave {
    /// `0x435630`'s filter on a `WM_CHAR` (0x43567B…0x4356B7): below 0x20 only backspace, and none
    /// of `\ / : * ? " < > | %`; then 0x42E397: backspace drops the last character (0x430D60), any
    /// other goes on the end while the length is short of 11 (0x430D30).
    pub(crate) fn type_char(&mut self, c: char) -> bool {
        let u = c as u32;
        if c == '\u{8}' {
            self.name.pop();
            return true;
        }
        if u < 0x20 || u > 0xFF || matches!(c, '\\' | '/' | ':' | '*' | '?' | '"' | '<' | '>' | '|' | '%') {
            return false;
        }
        if self.name.chars().count() < 11 {
            self.name.push(c);
        }
        true
    }
}

/// Replay, split out of [`App`] on 2026-09-21. The fields dropped their redundant `replay_`
/// prefix: `self.replay` is `self.replay.stream`, `self.replay_speed` is `self.replay.speed`,
/// and `replay_loop` became `loop_count`.
pub(crate) struct Playback {
    /// Input recording / playback (`RE/notes/replay.md`): the original records the four-byte
    /// controller packet per 32 Hz frame and re-simulates everything else.
    pub(crate) stream: Option<nfs_game::replay::Replay>,
    pub(crate) speed: nfs_game::replay::Speed,
    pub(crate) setup: nfs_game::replay::ReplaySetup,
    pub(crate) path: std::path::PathBuf,
    pub(crate) saved: bool,
    /// Loop-iteration counter the playback-speed decimation of `replay.md` §5.1 indexes.
    pub(crate) loop_count: u64,
    /// `[0x60686C]` — the index into `replay::CAMERA_IDS` playback cycles through (`replay.md` §8).
    pub(crate) camera: u8,
    /// The replay pause `[0x606860]` (command 3 toggles it, 0x4148BB) and with it the frozen flag
    /// `[0x606A98]` the frame driver follows (0x415819…0x415824): `RaceFrame` then only renders
    /// (0x415C69) and the audio is paused (0x4AB150). The bar's `+0x199` flips with it. Cleared as a
    /// playback starts (0x413ECB, and 0x42E030 from 0x426A89).
    pub(crate) frozen: bool,
    /// Race over (0x417010) reached in a playback: `[0x606A8C] = 1` with `REPLAY` still 2, so the
    /// frame's end leaves the race as the stream's end does (`App::replay_exit_check`). Cleared
    /// with the rest of the race state as a race starts (0x414EB0 zeroes `[0x606A8C]`).
    pub(crate) race_over: bool,
    /// Esc in a playback (0x415110's playback arm, [`App::playback_escape`]): `[0x606A8C] = 1`, so the frame's
    /// end leaves the race as the stream's end does; `Some(true)` when it came by gGameTick 0x20, which also sets
    /// the front end's aborted flag `[0x657E34]` (0x415289…0x415292). Cleared as a race starts.
    pub(crate) escaped: Option<bool>,
}

/// A replay file in either format: the port's own, or an original `.rpl` (§6.1 + §16) — the setup
/// snapshot, the final tick and the same stream, played back as far as the port's simulation
/// matches.
pub(crate) fn read_replay_file(d: &[u8]) -> Option<nfs_game::replay::ReplayFile> {
    nfs_game::replay::ReplayFile::parse(d).or_else(|| {
        let (setup, final_tick, stream) = nfs_game::replay::parse_original_rpl(d)?;
        tracing::info!(track = setup.track, "original-format .rpl");
        Some(nfs_game::replay::ReplayFile { setup, final_tick, stream })
    })
}

/// The slot's own car fields of an original-format `.rpl` `d` (`RplCar`); `None` for the port's own file or an
/// `.rpl` the port wrote before the fields.
pub(crate) fn original_rpl_car_of(d: &[u8]) -> Option<nfs_game::replay::RplCar> {
    nfs_game::replay::rpl_car(d).filter(|_| nfs_game::replay::ReplayFile::parse(d).is_none())
}

/// The race car's record of a playback, for the front end's `STARTREPLAY` ([`App::start_replay`]) and the
/// scripted `--replay <file>` alike, and whether it is the recording's own (then it is the race's
/// `player_car_rec`). `Replay_begin` 0x413CF0 copies the whole recorded block over `0x6573E8`, and the race
/// builds the car from the restored slot: model, sim, family, sound set, body style, needles, dials.
/// * The port's file carries the recorded car's own record when the catalogue's of the id is another (a mod
///   car, `ReplaySetup::car_record`): the block was written from it.
/// * Otherwise the catalogue's record of the port's `.TYPE` id (PORT-DEVIATION D22: the original's `.TYPE` is
///   0xB), else the first with the recorded sim.
/// * An original-format `.rpl` `rpl_car`: the original's playback never looks a record up (`RplCar`), so the
///   slot's own fields replace that record's; an id the catalogue lacks (an add-on car with an id of its own)
///   starts from an empty record, which only carries them (PORT-DEVIATION D22: the port's car build takes a
///   record).
pub(crate) fn replay_car_record(
    paths: &GamePaths,
    setup: &nfs_game::replay::ReplaySetup,
    rpl_car: Option<&nfs_game::replay::RplCar>,
) -> (Option<nfs_formats::fedata::CarCatalogEntry>, bool) {
    let own = setup.car_record.as_deref().and_then(|r| nfs_formats::fedata::parse_car_catalog(r).ok()).and_then(|mut v| v.pop());
    let has_own = own.is_some() || rpl_car.is_some();
    let mut entry = own.or_else(|| {
        let cat = super::race_end::car_catalog(paths);
        let by_id = cat.iter().position(|c| setup.car_id != 0 && c.id == setup.car_id);
        let by_sim = || cat.iter().position(|c| !setup.sim.is_empty() && c.sim.eq_ignore_ascii_case(&setup.sim));
        by_id.or_else(by_sim).map(|i| cat[i].clone())
    });
    if let Some(rc) = rpl_car {
        let mut e = entry.take().or_else(|| {
            nfs_formats::fedata::parse_car_catalog(&[0u8; nfs_formats::fedata::CAR_RECORD_SIZE]).ok().and_then(|mut v| v.pop()).map(|mut e| {
                e.id = setup.car_id;
                e
            })
        });
        if let Some(e) = e.as_mut() {
            rc.apply(e);
            tracing::info!(model = e.model, sim = e.sim, family = e.sim_family, sound = e.sound_set, "replay: the .rpl's own car (0x4EEDA0's slot fields, restored by 0x413CF0)");
        }
        entry = e;
    }
    (entry, has_own)
}

/// The car of a replay file that names none yet (an original-format `.rpl`). The original's race loads
/// `GameData/CarModel/<.FILENAME>` and the `.SPECNAME` sim of the slot `Replay_begin` 0x413CF0 restored and never a
/// record (`nfs_game::replay::RplCar`), so the file's names win; the catalogue's record of the port's `.TYPE` id
/// (PORT-DEVIATION D22: the original's `.TYPE` is 0xB) only fills a file without them. The paint stands in as that
/// record's first paint, or red.
pub(crate) fn resolve_replay_car(paths: &GamePaths, rs: &mut nfs_game::replay::ReplaySetup) {
    if !rs.car.is_empty() {
        return;
    }
    let cat = if rs.car_id != 0 {
        std::fs::read(paths.fe_data().join("Data").join("nfs5.car"))
            .map_err(|e| tracing::warn!(error = %e, "nfs5.car"))
            .ok()
            .and_then(|d| nfs_formats::fedata::parse_car_catalog(&d).ok())
            .and_then(|entries| entries.into_iter().find(|c| c.id == rs.car_id))
    } else {
        None
    };
    if let Some((model, sim)) = rs.file_car.clone() {
        // `default` for an empty `.SPECNAME` (an `fe = 0` race's slot)
        rs.car = model;
        rs.sim = if sim.is_empty() { "default".into() } else { sim };
    } else if let Some(e) = &cat {
        rs.car = e.model.clone();
        rs.sim = e.sim.clone();
    } else {
        return;
    }
    rs.paint = cat.as_ref().map_or(super::race_setup::FALLBACK_PAINT, |e| super::race_setup::exterior_paint(e, 0));
}
