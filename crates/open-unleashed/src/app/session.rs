//! The per-frame session driver: `resume_inner`, the session step and the camera / race restart glue.

use crate::*;

impl App {
    pub(crate) fn resume_inner(&mut self, event_loop: &LoopCtl) {
        let scripted = NO_FOCUS.load(std::sync::atomic::Ordering::Relaxed);
        let played = self.intro_done.is_some();
        let (window, mut renderer) = match self.intro_done.take() {
            Some(wr) => wr,
            None => {
                let attrs = Window::default_attributes()
                    .with_title(crate::brand::TITLE)
                    .with_window_icon(crate::brand::window_icon())
                    .with_inner_size({
                        // **TEST GLUE**: `NFS_SHOT_SIZE` also shapes the window (its aspect is the still's)
                        let (w, h, _) = shot_geometry();
                        nfs_window::dpi::LogicalSize::new(w, h)
                    })
                    // PORT-DEVIATION D67: borderless desktop full screen at start unless the player left it (`display.json`); a
                    // scripted run never (`app/fullscreen.rs`); a played start is watched for its first seconds (`start_watch_step`)
                    .with_fullscreen(super::fullscreen::start_fullscreen())
                    // a scripted run's window is never made the key window (see `main`)...
                    .with_active(!scripted)
                    // **PLATFORM GLUE** (not in the original): `NFS_DEMO=1` keeps the window above the others without taking the
                    // focus, so a demo recording of it is never covered (macOS does not draw a covered window)
                    .with_window_level(if nfs_game::config::cfg().nfs_demo.is_set() { nfs_window::window::WindowLevel::AlwaysOnTop } else { nfs_window::window::WindowLevel::Normal })
                    // ...and, tooling only (not a game rule): never shown on screen at all. The
                    // window still exists and keeps its real 1280x800 inner size (the goldens
                    // depend on that resolution), so `Renderer::new` still creates a real Metal
                    // surface of the same size and every draw still presents to it exactly as
                    // before — an invisible NSWindow's CAMetalLayer still takes drawables and
                    // presents, it is just never composited to the display. `--screenshot`
                    // doesn't even read that surface: it renders into its own offscreen texture
                    // (`render_to_image`, `gpu.rs`), fully decoupled from what the window shows.
                    // `--record`'s CSV comes from simulation state, not pixels. So hiding the
                    // window changes nothing any golden or CSV can see; it only stops a scripted
                    // run's window from popping up in front of the user (a report of
                    // 2026-09-29: the `NFS_PLAY_INTRO=1` walk left one up ~10s). `NFS_DEMO=1` shows it (above the others, still not
                    // made key): a recording, or the race panel's frames shown (a hidden window presents nothing: the surface is occluded)
                    .with_visible(!scripted || nfs_game::config::cfg().nfs_demo.is_set());
                let window = Arc::new(event_loop.create_window(attrs).expect("window"));
                // PLATFORM GLUE: the sound past the silent switch (the window is the screen there already: `nfs-window`)
                #[cfg(target_os = "ios")]
                super::touch::ios_setup();
                self.fullscreen_start_pending = !scripted && super::fullscreen::start_fullscreen();
                let mut renderer = Renderer::new(window.clone()).expect("renderer");
                crate::perf_log::init();
                super::fe_choices::set_low_end(nfs_game::enhanced::auto_set(renderer.gpu_class()).1);
                // ENH-LITE: no stored choice and no `NFS_ENH` = the first run: a weak GPU (integrated, not
                // Apple Silicon; or software) gets the light preset, any other the full defaults. Logged once;
                // nothing is written (the file appears at the first change in the panel), so it is the same
                // choice every start until the player picks one.
                // ENH-OPTIN (the enhancements are tried on little hardware so far: the player turns them on knowingly): that set is the
                // player's to come back to, and the first run shows the original's look (the ENH-VIEW view): the `0` key or the
                // panel's «графика» row turns the set on, and from then on `enhancements.json` keeps the choice.
                if nfs_game::enhanced::auto_pending() && self.enh_mode == nfs_game::enhanced::Mode::Normal {
                    let (set, class) = nfs_game::enhanced::auto_set(renderer.gpu_class());
                    tracing::info!(gpu_class = ?class, enhancements = %set.describe(), "first run: enhancement set chosen by the GPU class, shown off until the player turns it on");
                    // ENH-AUTO: that set stands in until the first race's load has measured this machine (`enh_auto.rs`)
                    self.enh_auto_pending = !crate::guard::safe();
                    if set.any_on() && !crate::guard::safe() {
                        self.enh_stash = Some(set);
                        self.enh = nfs_renderer::Enhancements::ORIGINAL;
                    } else {
                        self.enh = set;
                    }
                }
                renderer.set_enhancements(self.enh);
                // PERF (PERF-D): a scripted run's frames (a still, an autotest) wait for the pipeline sets their lights want; a live
                // frame draws a stand-in with the same picture until they are built
                if self.glue.screenshot.is_some() || self.glue.scripted {
                    renderer.set_exact_pipelines(true);
                }
                // ENHANCEMENT ENH-UPSCALER: the options panel is generated from this set
                nfs_game::enhanced::set_panel_state(self.enh_stash.unwrap_or(self.enh));
                (window, renderer)
            }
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
            // **0x4DD600** (main 0x4B6C42, once, on the first entry to the front end and unless
            // NOINTROMOVIES `[0x65743C]`): the intro movies, then `loadscrn.fsh`, flipped six
            // times — it stays on screen while 0x4D3420's first load runs, which draws no
            // 0x4DDA00 of its own (§4.165.3). `controls.md` §4.168.
            if self.fe.layout_name.is_some() && !self.registry.bool("nointromovies", false) {
                let l = nfs_game::layout::loading::LoadingScreen::startup(&mut renderer, &self.paths);
                let scene = Scene { sprites: l.mosaic_sprites(renderer.aspect()), clear_color: [0.0, 0.0, 0.0, 1.0], ..Scene::default() };
                if let Err(e) = renderer.render(&scene, &self.camera) {
                    tracing::error!(error = %e, "start-up loading screen render failed");
                }
                if nfs_game::config::cfg().nfs_fe_loadscrn.as_str().is_some() {
                    self.fe.startup_still = Some(l);
                }
            }
            // `--layout <name>`: draw the original front-end screen instead of the text menu
            if let Some(name) = self.fe.layout_name.clone() {
                // the bar's construction (0x4D7E70) precedes the first layout's (0x4D67D0) —
                // `open_layout`'s own note — so it is built, and its glints bound, before `name`
                self.fe.layout_bottom = nfs_game::layout::LayoutScreen::load(
                    &mut renderer,
                    &self.paths,
                    "bottombar",
                )
                .ok();
                if let Some(b) = self.fe.layout_bottom.as_mut() {
                    b.set_overlay(true);
                    b.load_bar_oval(&mut renderer, &self.paths);
                    b.load_career_tabs(&mut renderer, &self.paths);
                }
                match nfs_game::layout::LayoutScreen::load(&mut renderer, &self.paths, &name) {
                    Ok(mut l) => {
                        l.cheat_bits = self.cheat_bits;
                        l.driver_picture = self.fe.driver_picture;
                        self.fe.layout_preview = Some(l);
                        // the entry screen on the fresh manager's one layer, recorded
                        // (0x4D4035: `0x4D5DF0(vec[0], E, 1)`) — so BACK starts disabled
                        self.fe.nav = nfs_game::layout::nav::Nav::with_screen(&name);
                        // **`selectname` is never its own base layer in the original — it is
                        // always `gamesetup` (the entry screen) with `selectname` pushed as a
                        // *second* layer over it** (`0x4D3E1D`: "the entry screen recorded, then
                        // `selectname` on a second layer", the same shape `fe_select_name`
                        // (`main.rs:8452`) gives a real "no loadable profile" entry or
                        // `--fe=gamesetup`'s own start-up path). A bare `--fe=selectname` used to
                        // start with *nothing* under it, so `CREATEPLAYERDONE`'s `0x4D23F0(−1)`
                        // (`fe_back(-1, …)`, already correct — `Nav::back`'s own test proves an
                        // emptied layer reveals the one under it) had no layer to reveal and
                        // closed the front end instead — the only thing keeping a scripted
                        // `NFS_FE_KEYS=cb:CREATEPLAYERENTER,type:UserList.NameInput=…,
                        // cb:CREATEPLAYERDONE` run from chaining a further key onto the profile it
                        // just made. Loading `gamesetup` underneath and re-opening `selectname` as
                        // its own layer over it, the one shape `selectname` can ever have, fixes
                        // the scripted path without touching the manager itself.
                        if name.eq_ignore_ascii_case("selectname")
                            && let Ok(mut under) = nfs_game::layout::LayoutScreen::load(&mut renderer, &self.paths, FE_ENTRY)
                        {
                            under.cheat_bits = self.cheat_bits;
                            under.set_covered(true);
                            under.set_cursor(None);
                            self.fe.layout_under.push((FE_ENTRY.to_string(), under));
                            self.fe.nav = nfs_game::layout::nav::Nav::with_screen(FE_ENTRY);
                            self.fe.nav.open("selectname", 1, true);
                        }
                        // the same as `open_layout`: the device list before the first draw
                        let pads = self.fe_pads();
                        if let Some(dz) = Self::fe_deadzone() {
                            self.fe.deadzone[0] = dz;
                        }
                        if let Some(l) = self.fe.layout_preview.as_mut() {
                            l.set_pads(pads, self.fe.pads_sel);
                            l.set_deadzone_all(self.fe.deadzone.clone());
                        }
                    }
                    Err(e) => tracing::error!(error = %e, name, "layout unavailable"),
                }
            }
            // the dll's SetMode cells for the first window (`camera::set_mode`)
            let (w, h) = renderer.size();
            nfs_game::camera::set_mode(w, h);
            self.renderer = Some(renderer);
            self.window = Some(window);
            // `Graphics.Resolutions`' stored pick, committed before any race as the `.sav` load leaves it (D11, `display.json`)
            self.restore_race_mode();
            self.pace.last_frame = Instant::now();
            self.pace.fps_timer = Instant::now();
            // `--layout serverlist` and friends start straight on a network screen, which needs a
            // browsing socket just as `open_layout` gives one
            if let Some(name) = self.fe.layout_name.as_deref()
                && is_network_layout(name)
            {
                self.net.lobby = netplay::Lobby::open(self.profile_name())
                    .map_err(|e| tracing::warn!(error = %e, "cannot open a browsing socket"))
                    .ok();
                // `Comms.Positional`'s default row is the games screen's (`fe_bind_screen`)
                if let Some(row) = games_screen_positional_row(name) {
                    self.net.comms_positional = row;
                }
            }
            // 0x505570 at 0x4D5267 (the start-up's own entry), before the lists are bound
            if self.fe.layout_preview.is_some() {
                self.fe_tournament_refresh();
            }
            self.bind_car_logos();
            self.bind_lists();
            self.bind_checks();
            self.bind_indicator_bars();
            self.bind_chronicle_icons();
            self.bind_chronicle_group();
            self.bind_repair_bars();
            self.bind_usedcars_panels();
            self.bind_garage();
            self.bind_carsetup_gearratio();
            self.bind_laps_selector();
            self.bind_player_buttons();
            self.bind_parts_buttons();
            self.bind_mergedlist_panel();
            self.bind_showcase_pictures();
            self.bind_track_maps();
            self.bind_player_pictures();
            self.bind_end_of_era();
            // the front end's start-up ends in 0x4D1BD0 (0x4D5209): the first screen's music
            let list_swapped = self.fe_apply_music();
            // and 0x4D6130 → 0x4D81C0 (0x4D5210): the bottom bar's buttons
            self.bind_bottom_bar();
            // the entry's last step before its loop: 0x4D5273 + 0x4D5289 (`fe_music_restart`)
            self.fe_music_restart();
            // the first screen was constructed like any other (0x4E0F90): its callback list's
            // constructor (`fe_screen_built`, §4.169.2)
            if self.fe.layout_preview.is_some()
                && list_swapped
                && let Some((name, offset)) = self.fe_screen_built()
            {
                self.fe_open(name, offset, true);
            }
            // **The first entry always asks for a profile** (§4.169.3): with `[0x5D9158]` set
            // 0x4D3B50 skips the profile load and 0x4D3B69 goes on — `[+0x178]` is never 1 —
            // through 0x4DE880 (`SaveInfo("XXDefXX", −1)`) and the lobby launch test to 0x4D3E1D:
            // the entry screen recorded, then `selectname` on a second layer. Main enters with
            // `"gamesetup"` (0x4B6C52), so a start on that screen is the original's; any other
            // `--fe` screen is a diagnostic start in the middle of the front end.
            if self.fe.layout_name.as_deref().is_some_and(|n| n.eq_ignore_ascii_case(FE_ENTRY)) {
                // …and the career is 0x501340's blank until it is answered (0x4D3B4A skips the
                // `LoadInfo`, N03): the chooser's continue loads the profile
                if let Some(c) = self.career.as_mut() {
                    c.blank_before_chooser();
                }
                self.fe_select_name();
            }
            // diagnostic: `NFS_FE_KEYS=<k>[,…]` presses keys on start-up:
            // `b` and `esc` through the front end's key path (`fe_key_code`), `goto:<n>` presses
            // the n-th control as ENTER would, `open:<name>:<offset>` runs 0x4D2100 directly,
            // `pick:<widget>:<row>` commits a drop-down row as a release on it does,
            // `strip:<widget>` steps a combo as a release in its caption strip does, `cb:<name>`
            // presses the current screen's control with that callback, `type:<accessor>=<text>`
            // types into that input box
            if self.fe.layout_preview.is_some()
                && let Some(spec) = nfs_game::config::cfg().nfs_fe_keys.as_str()
            {
                for k in spec.split(',').map(str::trim) {
                    self.fe_scripted_key(k, event_loop);
                }
            }
            // diagnostic: `NFS_FE_PLAYGAME=<Game.GameType>` sets the type and presses `PLAYGAME` on
            // start-up — with `--autotest N` the race runs headless and the log shows where the
            // front end comes back to (`fe_after_race`)
            if self.fe.layout_preview.is_some()
                && let Some(t) = nfs_game::config::cfg().nfs_fe_playgame.as_str().and_then(|v| v.trim().parse::<u8>().ok())
            {
                // the keys' last screen in place first (FE-OUTTRANS)
                self.fe_settle_outs();
                self.fe.game_type = t;
                let started = if t == game_type::TOURNAMENT && self.career.is_some() {
                    self.start_tournament_from_layout(event_loop)
                } else {
                    self.fe_start_game(event_loop);
                    self.race.is_some()
                };
                if started {
                    return;
                }
                // a start check that said no raised its dialog (`CareerUi::dialog`)
                if let Some((id, _)) = self.career.as_ref().and_then(|c| c.dialog) {
                    tracing::info!(dialog = id, "front end: PLAYGAME refused");
                }
                // a scripted run has nobody to answer it
                if self.glue.autotest.is_some() {
                    event_loop.exit();
                    return;
                }
            }
            if let Some(l) = self.fe.layout_preview.as_ref() {
                for (c, n) in l.unrendered() {
                    tracing::info!(
                        class = c,
                        count = n,
                        "layout widget placed by code, not drawn"
                    );
                }
                for (c, src) in l.unrendered_sources() {
                    tracing::info!(class = c, source = src, "unbound widget source");
                }
            }
            if self.glue.layout_sweep {
                self.glue.layout_sweep = false;
                self.run_layout_sweep();
                event_loop.exit();
                return;
            }
            // (tooling: `NFS_SHOT_IN_RACE=1` leaves the still for the race that follows, so a
            // network joiner — which the host's `0xB3` starts — can be photographed in its race)
            if !nfs_game::config::cfg().nfs_shot_in_race.is_set()
                && let Some(path) = self.glue.screenshot.take()
            {
                // a screen fades in over half a second (`RE/notes/controls.md` §6), so a shot taken
                // on the first frame catches every faded widget at alpha 0 and looks empty. Let the
                // transition finish first.
                // the frames run, for the room object's own transition (`fe_room_tick`), which
                // runs alongside the screen's
                // a screen the start-up keys sent out gives way first (FE-OUTTRANS)
                self.fe_settle_outs();
                let mut ran = 0;
                let mut tab_clicked = false;
                if let (Some(l), Some(r)) = (self.fe.layout_preview.as_mut(), self.renderer.as_mut()) {
                    // a movie starts on a black frame and runs at fifteen a second, so a screen
                    // with one gets the same half second the fade does, whether or not the fade
                    // has already settled. A screenshot of a playing movie catches whatever frame
                    // its clock is on; this picks a consistent one.
                    let least = if l.has_movies() { 32 } else { 0 };
                    // diagnostic: `NFS_FE_FRAMES=<n>` stops after n frames, for a still part way
                    // through the screen's transition
                    let frames: Option<usize> = nfs_game::config::cfg().nfs_fe_frames.as_str().and_then(|v| v.parse().ok());
                    for i in 0..frames.unwrap_or(120) {
                        l.advance_movies(r, 16, self.snd.audio.as_ref(), self.snd.registry_music_level);
                        ran += 1;
                        // every layer's screen, as 0x4D2570 does (0x4D25EB)
                        for (_, u) in self.fe.layout_under.iter_mut() {
                            u.advance_transition(16);
                        }
                        if l.advance_transition(16) && i >= least && frames.is_none() {
                            break;
                        }
                    }
                    // diagnostic: `NFS_FE_TAB=<widget name>[@nth]:<n>[,<widget name>[@nth]:<n>…]` clicks that
                    // tab button once the screen has settled and takes the still n frames later. `@nth`
                    // (0-based) picks which widget of that name when a tab strip reuses one name
                    // for every button (`controllertabs.lay`, `graphicstabs.lay` — see
                    // `flat_index_of`); omitted, it is the first (`@0`), which is enough for the
                    // strips that name each button uniquely (`showcasetabs.lay`,
                    // `optiontabs.lay`).
                    // A chain `A:60,B:60` clicks tab A, runs 60 frames, then clicks tab B (looked
                    // up in the layout as it is *then*, so a tab strip that only exists inside the
                    // panel A loaded — Options' "controllers" panel embeds `Controllers.lay` with its
                    // own strip — is reached through its real parent), and so on; the single form
                    // `A:60` is a chain of one. A step whose widget is not found ends the chain.
                    if let Some(chain) = nfs_game::config::cfg().nfs_fe_tab.as_str() {
                        for step in chain.split(',') {
                            let Some((spec, n)) = step.split_once(':').map(|(a, b)| (a, b.parse::<usize>().unwrap_or(0))) else {
                                break;
                            };
                            let (name, nth) = spec.split_once('@').map_or((spec, 0), |(a, b)| (a, b.parse::<usize>().unwrap_or(0)));
                            let Some(hit) = l.flat_index_of(name, nth) else {
                                break;
                            };
                            l.tab_click(r, &self.paths, hit);
                            tab_clicked = true;
                            for _ in 0..n {
                                l.advance_transition(16);
                                ran += 1;
                            }
                        }
                    }
                }
                for _ in 0..ran {
                    self.fe_room_tick(16);
                }
                // same re-bind `tab_click`'s real-click handler does above — the diagnostic path
                // loads a new panel too, and every picture-from-code / accessor-bound widget
                // class that can sit in one (the HUD preview, `showcase.lay`'s
                // `glancestats`/`chassis`/`performance` panels' own `NFS5.ShowcasePicture`s, a
                // `Controllers.lay`/`graphics.lay` panel's `NFS5.GouraudIndicatorBar`…) needs
                // `bind_screen_widgets()` run again now that the panel exists
                if tab_clicked {
                    self.bind_screen_widgets();
                }
                // **TEST GLUE** (PORT-DEVIATION D47, not the original's): `NFS_DISPLAY_LIVE=<token>:<delta>[,…]` steps display options
                // (`E1:1` MSAA, `E3:-1` render scale) as a click on their rows of the enhancements panel would (`enh_step`: renderer,
                // `enhancements.json`, the combos' text), so a scripted run can check the live path without a pointer; the token `enh`
                // is the enhancements' key (`0`, `App::enh_key`)
                if let Some(v) = nfs_game::config::cfg().nfs_display_live.as_str().filter(|v| !v.is_empty()) {
                    for part in v.split(',') {
                        if part.trim().eq_ignore_ascii_case("enh") {
                            self.enh_toggle_all();
                        } else if let Some((tok, d)) = part.split_once(':').and_then(|(t, d)| Some((t.trim(), d.trim().parse::<i32>().ok()?))) {
                            self.enh_step(&format!("{}{tok}", nfs_game::enhanced::ACCESSOR_PREFIX), d);
                        }
                    }
                }
                // diagnostic (tooling): `NFS_FE_CLICKS=x,y;x,y;…` presses and releases the left
                // button at each design point in turn, through the same handler a real click takes
                // (`fe_left_button`), letting the screen run four frames after each. A token of the
                // shape `drag:x1,y1>x2,y2` instead presses at the first point, steps the pointer to
                // the second over several moves (through `fe_apply_combo_drag` and
                // `picture_drag_to`, the same calls a real `CursorMoved` drag runs — main.rs's
                // own `WindowEvent::CursorMoved` arm), and releases there — for exercising the
                // open combo's own scrollbar knob, or `NFS5.ChroniclePicture`'s drag (0x5082A0/
                // 0x5082F0, `Layout::picture_drag_to`), without a live mouse. Added for user
                // report 2026-09-30 (b); there is no `wheel:` token, because the original drops
                // the wheel entirely (`RE/notes/controls.md` §4.40, NOT A BUG — nothing to script).
                if let Some(v) = nfs_game::config::cfg().nfs_fe_clicks.as_str() {
                    for p in v.split(';') {
                        if let Some(rest) = p.strip_prefix("drag:")
                            && let Some((p1, p2)) = rest.split_once('>')
                            && let Some((x1, y1)) = p1.split_once(',').and_then(|(a, b)| Some((a.trim().parse::<f32>().ok()?, b.trim().parse::<f32>().ok()?)))
                            && let Some((x2, y2)) = p2.split_once(',').and_then(|(a, b)| Some((a.trim().parse::<f32>().ok()?, b.trim().parse::<f32>().ok()?)))
                        {
                            self.fe.cursor = Some((x1, y1));
                            if let Some(l) = self.fe.layout_preview.as_mut() {
                                l.script_cursor(Some((x1, y1)));
                                for _ in 0..60 {
                                    l.advance_transition(16);
                                }
                            }
                            self.fe_left_button(event_loop, true);
                            const STEPS: i32 = 12;
                            for step in 1..=STEPS {
                                let t = step as f32 / STEPS as f32;
                                let (x, y) = (x1 + (x2 - x1) * t, y1 + (y2 - y1) * t);
                                self.fe.cursor = Some((x, y));
                                if let Some(l) = self.fe.layout_preview.as_mut() {
                                    l.script_cursor(Some((x, y)));
                                    l.picture_drag_to(x, y);
                                    l.deadzone_drag(x, y);
                                }
                                self.fe_apply_combo_drag();
                            }
                            let dest = self.fe.layout_preview.as_ref().and_then(|l| l.combo_scroll_at(x2, y2));
                            let dragging = self.fe.layout_preview.as_ref().and_then(|l| l.dragging_picture());
                            self.fe_left_button(event_loop, false);
                            tracing::info!(x1, y1, x2, y2, ?dest, ?dragging, "NFS_FE_CLICKS drag");
                            for _ in 0..4 {
                                if let Some(l) = self.fe.layout_preview.as_mut() {
                                    l.advance_transition(16);
                                }
                            }
                            continue;
                        }
                        let Some((x, y)) = p.split_once(',').and_then(|(a, b)| Some((a.trim().parse::<f32>().ok()?, b.trim().parse::<f32>().ok()?))) else { continue };
                        self.fe_scripted_click(x, y, event_loop);
                    }
                }
                // and a room that is still changing — the last screen's going out, then this one's
                // coming in (`fe_room_tick`) — is let settle too, the screen's clock running with it
                let settle = nfs_game::config::cfg().nfs_fe_frames.as_str().is_none() && nfs_game::config::cfg().nfs_fe_tab.as_str().is_none();
                // a click above that sent a screen out: the swap and the next screen's in
                if settle && self.fe.nav.any_going() {
                    self.fe_settle_outs();
                    for _ in 0..60 {
                        self.fe_layers_tick(16);
                    }
                }
                for _ in 0..240 {
                    if !settle || self.fe.room_obj.is_none_or(|(_, t)| matches!(t, nfs_game::layout::Transition::Idle)) {
                        break;
                    }
                    self.fe_room_tick(16);
                    self.fe_layers_tick(16);
                }
                // a network screen is taken on its first frame, before any `'d'` has had time to
                // come back, so give the probe half a second — otherwise the shot shows an empty
                // list that says nothing about the screen
                if self.net.lobby.is_some() {
                    let until = Instant::now() + Duration::from_millis(500);
                    while Instant::now() < until {
                        if let Some(l) = self.net.lobby.as_mut() {
                            l.poll();
                        }
                        std::thread::sleep(Duration::from_millis(20));
                    }
                    self.bind_lists();
                    self.bind_checks();
                }
                // a dialog a scripted network run raised (`comm_tick`'s notices) is stepped here, which a still otherwise never reaches
                if self.fe.dialog.is_some() {
                    self.fe_dialog_step();
                }
                // **TEST GLUE** `NFS_FE_SEQ`: consecutive frames instead of the one still (`fe_seq.rs`)
                if self.fe_sequence(event_loop) {
                    return;
                }
                // the same scene the front end draws every frame, so a screenshot shows the 3D room too
                self.rebuild_scene();
                let scene = self.scene.clone();
                self.sync_gamma();
                // **TEST GLUE** `--perf-bench <frames>`: the front end's frame timed too, before the still (the race's in `take_screenshot`)
                let bench = crate::app::glue::scripted::PERF_BENCH.load(std::sync::atomic::Ordering::Relaxed);
                if bench > 0 {
                    self.run_perf_bench(bench);
                }
                let rgba = self
                    .renderer
                    .as_mut()
                    .unwrap()
                    .render_to_image(&scene, &self.camera, shot_geometry().0, shot_geometry().1)
                    .expect("render");
                image::save_buffer(&path, &rgba, shot_geometry().0, shot_geometry().1, image::ColorType::Rgba8).expect("png");
                event_loop.exit();
            }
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
