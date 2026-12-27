//! The per-frame session driver: `resume_inner`, the session step and the camera / race restart glue.

use crate::*;

mod front_end;

impl App {
    pub(crate) fn resume_inner(&mut self, event_loop: &LoopCtl) {
        let scripted = NO_FOCUS.load(std::sync::atomic::Ordering::Relaxed);
        let played = self.intro_done.is_some();
        let (window, mut renderer) = match self.intro_done.take() {
            Some(wr) => wr,
            None => self.open_race_window(event_loop, scripted),
        };
        // **The start-up movies**, 0x4DD600 (main 0x4B6C42, once, on the first entry to the front
        // end): `NOINTROMOVIES` `[0x65743C]` — `fe.txt`'s `nointromovies`, 0 in the shipped file —
        // is the original's own skip, and it skips the loading mosaic with them. A scripted run
        // (`--autotest`, `--screenshot`, `--layout-sweep`, `--record`, `NFS_NO_FOCUS`) never plays
        // them, nor does the port's text menu, which has no front end to enter — unless
        // `NFS_PLAY_INTRO=1` asks to keep them anyway, so a scripted check can walk the intro →
        // front-end handoff a real interactive launch takes (`PLAY_INTRO`).
        // `RE/notes/mad.md` §12.
        if !played
            && (!scripted || PLAY_INTRO.load(std::sync::atomic::Ordering::Relaxed))
            && self.fe.menu.is_some()
            && self.fe.layout_name.is_some()
            && !self.registry.bool("nointromovies", false)
            // `nfs5.ini` `NoMovies` (dll 0x10002477): 0x4DD611, the top of 0x4DD600, jumps to 0x4DD70B — over the
            // two movie players (0x4DC850 for `earts-av.mad` and the second, 0x4DD4A0) but not over the loading
            // mosaic below, which the block further down still draws
            && !self.ini.no_movies
        {
            if self.snd.audio.is_none() {
                self.snd.audio = nfs_audio::AudioOutput::new().map_err(|e| tracing::warn!(error = %e, "audio disabled")).ok();
            }
            // the sound is open and configured for `AUDIOQUALITY` before the movies: main 0x4B6A50
            // calls 0x4A6840 (→ 0x4A66B0 at 0x4A68A2, the voice budget, mixing rate and driver
            // sleep) at 0x4B6B09, the movies 0x4DD600 only at 0x4B6C42. *(Until 2026-10-09 the
            // movies played on the library's defaults and the front end's first sound configured
            // it — AUDIO-START.)*
            self.apply_audio_quality();
            // PERF (FE-PREWARM, PORT-DEVIATION D69, not in the original): the front end's first 3-D frame's pipeline sets are built on
            // the renderer's builder thread while the movies play (a cold system shader cache made that frame compile them itself)
            renderer.prewarm_front_end();
            let mut intro = intro_run::IntroRun::new(window, renderer, &self.paths);
            intro.hold = self.fullscreen_start_pending.then(std::time::Instant::now);
            self.intro = Some(intro);
            return;
        }
        if let Some(m) = self.fe.menu.as_mut() {
            let dir = self.paths.fe_data().join("Art");
            m.font = GamePaths::find_file(&dir, "Univers14b.ffn")
                .and_then(|p| std::fs::read(p).ok())
                .and_then(|d| nfs_formats::fnt::Font::parse(&d).ok())
                .map(|f| BitmapFont::upload(&mut renderer, f));
        }
        if self.fe.menu.is_some() {
            self.enter_front_end(window, renderer, event_loop);
            return;
        }
        self.start_race(renderer, Some(window), event_loop);
    }

    /// "race again" — command 3 at 0x415721: the race audio is reset (0x4AB360), the simulation is
    /// set up again (0x412090) with the same options, `REPLAY [0x657424]` and `[0x5E99F4]` are
    /// cleared so the new run records afresh, and the frame loop carries on — no front-end round
    /// trip. Here that is `start_race` again on the loaded track and car.
    /// diagnostic: the next step of a scripted session (`NFS_AUTOTEST_RACES`), run where an
    /// `--autotest` race's ticks are over. First the race's automatic replay (the session loop's
    /// arm 0x4B6EF4…0x4B6F18, here without waiting for race over), `secs` of it; then the race is
    /// left and the next one started: through the front end when one launched it
    /// ([`App::end_finished_race`], then `PLAYGAME` again), else as the session loop's next pass
    /// from the same arguments would (0x4B6F2F → 0x4B68F0, 0x4B6C0C … 0x4B67B0). `true` when it
    /// took over (the next run is under way and has returned).
    /// **TEST GLUE** — the next race of a scripted session from the front end the last one went
    /// back to: `NFS_SESSION_FE_KEYS_<k>` (`k` the next race's number, as `NFS_HUD_KEYS_<k>`) runs
    /// its `NFS_FE_KEYS` tokens there — a player's way through the menus, ending in `playgame`
    /// (the bottom bar's button); without it `PLAYGAME` is pressed again for the same game type.
    pub(crate) fn session_next_from_fe(&mut self, game_type: u8, event_loop: &LoopCtl) {
        let k = self.hud_state.scripted_hud.race_no + 1;
        if let Some(spec) = nfs_game::config::env_indexed("NFS_SESSION_FE_KEYS_", k) {
            for t in spec.split(',').map(str::trim).filter(|t| !t.is_empty()) {
                self.fe_scripted_key(t, event_loop);
            }
            return;
        }
        self.fe.game_type = game_type;
        self.start_from_layout(event_loop);
    }

    pub(crate) fn session_step(&mut self, event_loop: &LoopCtl, secs: f32) -> bool {
        if self.glue.session_races <= 1 {
            return false;
        }
        // the script's own keys are let go, as a player's would be between the runs
        self.input.release(Action::Throttle);
        self.input.release(Action::SteerRight);
        let recorded = self.replay.stream.as_ref().is_some_and(|r| matches!(r.mode, nfs_game::replay::Mode::Recording | nfs_game::replay::Mode::Full));
        if !self.session_replayed && recorded {
            self.session_replayed = true;
            tracing::info!(left = self.glue.session_races, "session: the automatic replay");
            self.glue.autotest = Some(secs);
            self.replay_again(event_loop, true);
            return true;
        }
        self.session_replayed = false;
        self.glue.session_races -= 1;
        tracing::info!(left = self.glue.session_races, "session: leave, next race");
        self.rearm_hud_keys();
        self.glue.autotest = Some(secs);
        if self.fe.menu_template.is_some() {
            let game_type = self.fe.race_game_type.unwrap_or(self.fe.game_type);
            self.end_finished_race();
            self.session_next_from_fe(game_type, event_loop);
        } else {
            self.save_replay();
            self.stop_race_audio();
            self.replay_session_end();
            self.sim_shutdown();
            let (Some(renderer), Some(window)) = (self.renderer.take(), self.window.take()) else { return true };
            self.tick = 0;
            self.start_race(renderer, Some(window), event_loop);
        }
        true
    }
}
