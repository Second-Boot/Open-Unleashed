//! ENHANCEMENT ENH-AUTO (not the original's): the player's first enhancement set measured on this machine while the first race
//! loads. The rule is `nfs_renderer::EnhancementAutoChooser` (`enhancements/auto.rs`); this is the measuring and the caption on the
//! loading screen. Render-only: the candidates are drawn offscreen from the race's first scene (nothing of the simulation runs, nothing
//! is shown but the loading screen), the renderer and the scene are put back as they were, and nothing is written.
//!
//! The menu's «авто» (Options → graphics → enhancements) measures at once on a fixed reference scene ([`REF_TRACK`], [`REF_CAR`]):
//! [`App::enh_auto_reference`] builds it through the race load (`start_race`, which hands it back right after the measurement),
//! tears it down and puts the menu back as it was, with the chosen set applied and stored.

use crate::*;
use nfs_renderer::Enhancements;

/// Frames drawn before a candidate is timed (the first ones build the candidate's stand-in pipelines and targets).
const WARM_FRAMES: u32 = 3;
/// Frames timed per candidate, back to back (their elapsed time per frame is the candidate's frame time).
const TIMED_FRAMES: u32 = 8;
/// A last warm-up frame whose GPU time is this many times the budget decides the candidate (it cannot fit): no timed frames.
const CLEAR_MISS: f64 = 1.5;
/// The measurement ends with what it has taken when it has run this long (a measurement cut before any step was decided keeps
/// the GPU class's set).
const TIME_CAP: Duration = Duration::from_secs(8);

/// The caption beside the loading screen's progress bar while the measurement runs, `[English, Russian]`.
const CAPTION: [&str; 2] = ["Choosing graphics settings...", "Подбор настроек графики..."];

/// The caption's font (loaded for the one measurement of a run).
struct CaptionPen {
    font: Option<BitmapFont>,
}

/// The menu's reference scene: track (forest, daytime) and car (catalogue model: the 911 GT2 with its fixed wing), with
/// [`REF_OPPONENTS`] opponents and [`REF_TRAFFIC`] traffic on the grid of a one-lap single race, cops off, damage on.
const REF_TRACK: &str = "forest";
const REF_CAR: &str = "gt2";
const REF_OPPONENTS: u32 = 3;
/// A traffic level (`TRAFFIC_COUNT`'s index), the quick race's default.
const REF_TRAFFIC: usize = 2;

/// ENHANCEMENT ENH-AUTO: the menu's «авто» measuring on its reference scene (`App::enh_ref`): the caption's font, loaded with the
/// renderer before the race load takes it.
pub(crate) struct EnhAutoRef {
    font: Option<BitmapFont>,
}

/// What the reference scene's load overwrites and the menu gets back: the race's set-up and assets, the replay of the last race,
/// the front end's screen and its generators.
struct RefKept {
    track: TrackAssets,
    car: CarAssets,
    specs: CarSpecs,
    setup: RaceSetup,
    player_car_id: Option<u16>,
    opp_choice: u32,
    sim_name: String,
    sound_set: String,
    dials: Option<(nfs_formats::fedata::DialSpec, nfs_formats::fedata::DialSpec, nfs_formats::fedata::DialSpec)>,
    tick: u64,
    traffic_seed: u32,
    fe_rng: nfs_game::opponents::FeRng,
    crt_rand: nfs_game::movie_overlay::CRand,
    replay_stream: Option<nfs_game::replay::Replay>,
    replay_setup: nfs_game::replay::ReplaySetup,
    replay_saved: bool,
    replay_loop_count: u64,
    replay_camera: u8,
    race_game_type: Option<u8>,
    menu: Option<FeCatalogues>,
    menu_template: Option<FeCatalogues>,
    layout_preview: Option<nfs_game::layout::LayoutScreen>,
    layout_name: Option<String>,
}

impl App {
    /// Whether this race's load measures the first set: the first run's stand-in set is still pending (no `enhancements.json`, no
    /// `NFS_ENH`, the player changed nothing), a race is loaded, no network session waits for this machine (a networked first race
    /// leaves the measurement to the next race), and the run is not scripted — **TEST GLUE** `NFS_ENH_AUTO=1` measures in a
    /// scripted run too (a scripted run stays deterministic without it), `NFS_ENH_AUTO=0` never measures.
    fn enh_auto_wanted(&self) -> bool {
        // the menu's «авто»: asked for by the player, on its reference scene
        if self.enh_ref.is_some() {
            return self.vehicle.is_some() && self.renderer.is_some();
        }
        if !self.enh_auto_pending || self.enh_mode != nfs_game::enhanced::Mode::Normal || self.vehicle.is_none() || self.renderer.is_none() {
            return false;
        }
        if self.net.session.is_some() {
            return false;
        }
        match nfs_game::config::cfg().nfs_enh_auto.as_str().map(str::trim) {
            Some("0") => false,
            Some("1") => true,
            _ => {
                let scripted = NO_FOCUS.load(std::sync::atomic::Ordering::Relaxed) || self.glue.scripted || self.glue.screenshot.is_some() || self.glue.autotest.is_some();
                !scripted
            }
        }
    }

    /// ENHANCEMENT ENH-AUTO: measure the candidates on the race's first scene (built: `start_race` calls this after its first
    /// `rebuild_scene`, before the race's first frame), the loading screen redrawn with the caption between them, and make the set
    /// the measurement chose the player's (the one the `0` key / the panel's «графика» row turns on; ENH-OPTIN: the first run still
    /// shows the original's look). One INFO line: the method, the budget, every candidate's ms, the choice, the cost.
    pub(crate) fn enh_auto_measure(&mut self) {
        if !self.enh_auto_wanted() {
            return;
        }
        self.enh_auto_pending = false;
        let asked = self.enh_ref.is_some();
        let t_start = Instant::now();
        let refresh = self.display_refresh_hz();
        // **TEST GLUE** `NFS_ENH_AUTO_BUDGET=<ms>`: the budget itself (a weak machine simulated on a strong one)
        let forced = nfs_game::config::cfg().nfs_enh_auto_budget.as_str().and_then(|v| v.trim().parse::<f64>().ok()).filter(|b| *b > 0.0);
        let budget = forced.unwrap_or_else(|| nfs_renderer::enhancement_auto_budget_ms(Some(refresh)));
        let shown = self.enh;
        let (w, h, exact, timestamps) = {
            let r = self.renderer.as_mut().expect("renderer");
            let (w, h) = r.size();
            let exact = r.exact_pipelines();
            // PERF-D: a frame draws with the stand-in pipeline set while the candidate's own sets compile on the builder thread,
            // as a live frame does (waiting for every set the frames' lights ask for took 0.5-0.9 s a set on the M1 Pro: ~10 s);
            // the stand-in is the set with every part, so its time is at least the candidate's
            r.set_exact_pipelines(false);
            (w, h, exact, r.auto_marks(true))
        };
        let mut pen = CaptionPen { font: self.enh_ref.as_mut().and_then(|r| r.font.take()) };
        self.enh_auto_caption_frame(&mut pen, true);
        let mut chooser = nfs_renderer::EnhancementAutoChooser::new(budget);
        // each candidate's wall time (its scene, pipelines and frames), ms
        let mut probe_cost: Vec<String> = Vec::new();
        while let Some(cand) = chooser.next() {
            if t_start.elapsed() > TIME_CAP {
                chooser.stop();
                break;
            }
            // E32's bounce light is baked once per track (seconds of CPU, a file beside the saves) and costs no frame time
            // (ENH-LITE's ablation): it is not baked for a measurement. E41 / E42 are load-time switches, not loaded for one either.
            let mut probe = cand;
            probe.set_level(nfs_renderer::E32, 0);
            self.enh = probe;
            if let Some(r) = self.renderer.as_mut() {
                r.set_enhancements(probe);
            }
            let t_probe = Instant::now();
            self.rebuild_scene();
            let ms = self.enh_auto_time(w, h, budget, timestamps);
            probe_cost.push(t_probe.elapsed().as_millis().to_string());
            chooser.record(ms);
            // the loading screen is drawn with the set it was drawn with
            self.enh = shown;
            if let Some(r) = self.renderer.as_mut() {
                r.set_enhancements(shown);
            }
            self.enh_auto_caption_frame(&mut pen, false);
        }
        if let Some(r) = self.renderer.as_mut() {
            r.auto_marks(false);
            r.bench_end();
            r.set_exact_pipelines(exact);
        }
        self.rebuild_scene();
        // cut short with nothing decided past the original: the GPU class's stand-in stays
        let kept = chooser.stopped && chooser.chosen() == Enhancements::ORIGINAL && chooser.probes.len() <= 2;
        let chosen = if kept { self.enh_stash.unwrap_or(shown) } else { chooser.chosen() };
        // asked for in the menu («авто», the reference scene): the choice is the player's set now, shown and stored
        if asked {
            self.enh_apply(chosen);
            // `enh_set` stores a changed set; one equal to the shown set is stored here (the player asked for a choice)
            if !nfs_game::enhanced::env_chosen() && !crate::guard::safe() {
                nfs_game::enhanced::save(&chosen, false);
            }
        // ENH-OPTIN: the shown set stays (the original's look on a first run); the chosen one waits for the `0` key / the panel
        } else if shown.any_on() {
            self.enh_stash = None;
        } else {
            self.enh_stash = chosen.any_on().then_some(chosen);
        }
        if nfs_game::enhanced::set_panel_state(self.enh_stash.unwrap_or(self.enh)) {
            self.enh_panel_dirty = true;
        }
        let method = if timestamps { "frame throughput, 2 in flight (early miss: gpu timestamps / device wait)" } else { "frame throughput, 2 in flight (early miss: device wait, no timestamp queries)" };
        tracing::info!(
            method,
            refresh_hz = refresh,
            budget_ms = format!("{budget:.2}"),
            budget_forced = forced.is_some(),
            size = format!("{w}x{h}"),
            probes = %chooser.describe_probes(),
            chosen = %chosen.describe(),
            chosen_ms = chooser.chosen_ms().map_or("-".to_string(), |v| format!("{v:.2}")),
            time_capped = chooser.stopped,
            kept_gpu_class_set = kept,
            cost_ms = t_start.elapsed().as_millis() as u64,
            probe_cost_ms = probe_cost.join(","),
            asked_in_menu = asked,
            "enhancement set chosen from this machine's frame times: on the first run shown off until the player turns it on; asked for in the menu, applied"
        );
    }

    /// Whether the menu's «авто» can measure now: `None` when it can, else `Some` of the string id of the notice that says why
    /// (`Some(None)`: no notice — the hard original `NFS_ENH=off` and safe mode, where the menu changes nothing). Not in a network
    /// session or the lobby: the other machines wait for no one's measurement.
    pub(crate) fn enh_auto_reference_blocked(&self) -> Option<Option<u32>> {
        if self.enh_mode != nfs_game::enhanced::Mode::Normal || crate::guard::safe() {
            return Some(None);
        }
        if self.net.session.is_some() || self.net.lobby.is_some() {
            return Some(Some(nfs_game::enhanced::STR_AUTO_NET));
        }
        if self.fe.menu.is_none() || self.renderer.is_none() || self.window.is_none() || self.vehicle.is_some() {
            return Some(None);
        }
        None
    }

    /// ENHANCEMENT ENH-AUTO: the menu's «авто» — the measurement run at once on the reference scene ([`REF_TRACK`] with
    /// [`REF_CAR`]), built by the race load as a single race's start (`start_race`: the track, the sky, the cars on the grid, the
    /// first scene) under the loading screen with the measurement's caption, measured ([`Self::enh_auto_measure`]: the chosen set
    /// applied and stored), torn down (`sim_shutdown`) and the menu put back on the screen it was on, with a notice. Nothing of
    /// the reference race is kept: no tick runs, no replay is recorded (the last race's replay is put back), no record, profile
    /// or career state is touched (the profile is not saved, as a real launch saves it), no race sound or music plays and no
    /// force feedback is armed; the race set-up, the assets, the front end's generators and its screen come back as they were.
    /// One INFO line with the button's whole time.
    pub(crate) fn enh_auto_reference(&mut self, event_loop: &LoopCtl) {
        if let Some(why) = self.enh_auto_reference_blocked() {
            if let Some(id) = why {
                self.fe_raise_dialog(nfs_game::dialog::DialogKind::One, id, [0, 0], DialogFor::Notice);
            }
            tracing::info!(notice = why.is_some(), "enhancements: «авто» not available here");
            return;
        }
        let t_start = Instant::now();
        let catalog = nfs_formats::fedata::parse_car_catalog(&std::fs::read(self.paths.fe_data().join("Data").join("nfs5.car")).unwrap_or_default()).unwrap_or_default();
        let Some(car) = catalog.into_iter().find(|c| c.model.eq_ignore_ascii_case(REF_CAR) && !c.sim.is_empty()) else {
            tracing::error!(car = REF_CAR, "enhancements: «авто»: the reference car is not in the catalogue");
            return;
        };
        let (t, c, sim) = match (
            TrackAssets::load(&self.paths, REF_TRACK),
            CarAssets::load(&self.paths, &car.model).map(|c| c.with_style(car.variant).with_cabrio(car.cabrio)),
            CarAssets::load_sim(&self.paths, &car.sim),
        ) {
            (Ok(t), Ok(c), Ok(sim)) => (t, c, sim),
            (t, c, s) => {
                tracing::error!(track = ?t.err(), car = ?c.err(), sim = ?s.err(), "enhancements: «авто»: the reference scene did not load");
                return;
            }
        };
        let race_class = car.sim.to_lowercase().starts_with("gt") || car.sim.starts_with("935");
        let mut specs = CarSpecs::from_sim(&sim, race_class);
        nfs_game::career::fold_fresh_car(&mut specs, &car.stock_parts, &self.fe_parts_table(), &car.sim_family, self.player_automatic());
        let mut kept = RefKept {
            track: std::mem::replace(&mut self.track, t),
            car: std::mem::replace(&mut self.car, c),
            specs: std::mem::replace(&mut self.specs, specs),
            setup: self.race_setup(),
            player_car_id: self.player_car_id.replace(car.id),
            opp_choice: std::mem::take(&mut self.opp_choice),
            sim_name: std::mem::replace(&mut self.sim_name, car.sim.clone()),
            sound_set: std::mem::replace(&mut self.snd.sound_set, car.sound_set.clone()),
            dials: self.dials.replace((car.dial_kmh, car.dial_mph, car.dial_tach)),
            tick: self.tick,
            traffic_seed: self.traffic_seed,
            fe_rng: self.fe_rng.clone(),
            crt_rand: self.crt_rand.clone(),
            replay_stream: self.replay.stream.replace(nfs_game::replay::Replay::new()),
            replay_setup: self.replay.setup.clone(),
            replay_saved: self.replay.saved,
            replay_loop_count: self.replay.loop_count,
            replay_camera: self.replay.camera,
            // a single race (`Game.GameType` 0) for the race load's launch words
            race_game_type: self.fe.race_game_type.replace(0),
            menu: None,
            menu_template: self.fe.menu_template.take(),
            layout_preview: self.fe.layout_preview.take(),
            layout_name: self.fe.layout_name.take(),
        };
        // the race load reads the menu where a launch leaves it (`start_from_layout`), and the front end is not drawn meanwhile
        self.fe.menu_template = self.fe.menu.take();
        let paint = car.paint_sets.first().map_or([0xD4, 0x10, 0x10], |p| p.colours[0]);
        self.apply_race_setup(RaceSetup {
            opponents: REF_OPPONENTS,
            laps: 1,
            backwards: false,
            mirror: false,
            traffic_count: TRAFFIC_COUNT[REF_TRAFFIC],
            traffic_ids: None,
            cops_enabled: false,
            cops_race: false,
            cop_count: 0,
            damage: true,
            skill: 1,
            quick_knockout: false,
            career_opponents: None,
            player_grid: None,
            look: PlayerLook::plain(paint),
        });
        let dir = self.paths.fe_data().join("Art");
        let font = self.renderer.as_mut().and_then(|r| {
            GamePaths::find_file(&dir, "Univers14b.ffn")
                .and_then(|p| std::fs::read(p).ok())
                .and_then(|d| nfs_formats::fnt::Font::parse(&d).ok())
                .map(|f| BitmapFont::upload(r, f))
        });
        self.enh_ref = Some(EnhAutoRef { font });
        tracing::info!(track = REF_TRACK, car = %car.model, sim = %car.sim, opponents = REF_OPPONENTS, "enhancements: «авто» pressed, measuring on the reference scene");
        let t_load = Instant::now();
        // the race load builds the scene and measures on it (`race_stage_finish` returns right after `enh_auto_measure`)
        self.hand_over_to_race(event_loop);
        let load_and_measure_ms = t_load.elapsed().as_millis() as u64;
        self.enh_ref = None;
        // the reference race's end: what a race left for the front end drops (`leave_race_as`), and nothing it files
        self.stop_race_audio();
        self.sim_shutdown();
        self.track = kept.track;
        self.car = kept.car;
        self.specs = kept.specs;
        self.apply_race_setup(kept.setup);
        self.player_car_id = kept.player_car_id;
        self.opp_choice = kept.opp_choice;
        self.sim_name = kept.sim_name;
        self.snd.sound_set = kept.sound_set;
        self.dials = kept.dials;
        self.tick = kept.tick;
        self.traffic_seed = kept.traffic_seed;
        self.fe_rng = kept.fe_rng;
        self.crt_rand = kept.crt_rand;
        self.replay.stream = kept.replay_stream;
        self.replay.setup = kept.replay_setup;
        self.replay.saved = kept.replay_saved;
        self.replay.loop_count = kept.replay_loop_count;
        self.replay.camera = kept.replay_camera;
        self.fe.race_game_type = kept.race_game_type;
        kept.menu = self.fe.menu_template.take();
        self.fe.menu = kept.menu;
        self.fe.menu_template = kept.menu_template;
        self.fe.layout_preview = kept.layout_preview;
        self.fe.layout_name = kept.layout_name;
        self.pace.last_frame = Instant::now();
        self.fe_raise_dialog(nfs_game::dialog::DialogKind::One, nfs_game::enhanced::STR_AUTO_NOTICE, [0, 0], DialogFor::Notice);
        if let Some(w) = &self.window {
            w.request_redraw();
        }
        tracing::info!(
            enhancements = %self.enh.describe(),
            load_and_measure_ms,
            total_ms = t_start.elapsed().as_millis() as u64,
            stored = !nfs_game::enhanced::env_chosen() && !crate::guard::safe(),
            "enhancements: «авто» done, the reference scene torn down and the menu back"
        );
    }

    /// ENHANCEMENT ENH-AUTO: the measurement's caption on the race loading screen while the menu's reference scene loads.
    pub(crate) fn enh_ref_caption(&self, width: f32, height: f32, out: &mut Vec<Sprite>) {
        let Some(font) = self.enh_ref.as_ref().and_then(|r| r.font.as_ref()) else { return };
        let ru = nfs_game::photo::is_russian(&self.fe.strings);
        caption_sprites(font, &nfs_game::photo::as_game_text(CAPTION[usize::from(ru)]), width, height, out);
    }

    /// One candidate's frame time, ms. [`WARM_FRAMES`] frames as a window frame draws them (the rear-view mirror, the environment
    /// faces of the frame, the main view at the window's size into an image of its own), the device waited for after each: they
    /// build the candidate's stand-in pipelines and targets, and the last one's GPU time (the larger of the timestamps' sum and the
    /// wait for the device after the submit) decides a candidate that is clearly over ([`CLEAR_MISS`]). Then [`TIMED_FRAMES`]
    /// frames back to back with two in flight, as a window's swap chain runs them: the elapsed time per frame is the frame time a
    /// window would have (the GPU's while it is the slower side, the CPU's encode otherwise). Not the timestamps alone: on Apple GPUs a
    /// pass-boundary timestamp misses most of a tiled pass (the original's frame read 0.07 ms), and frames waited for one by one
    /// leave the GPU idle between them, so its clock drops and the times jumped up to 2x from one probe to the next (M1 Pro).
    fn enh_auto_time(&mut self, w: u32, h: u32, budget: f64, timestamps: bool) -> f64 {
        let mut last_gpu = 0.0;
        for _ in 0..WARM_FRAMES {
            let Some(r) = self.renderer.as_mut() else { return f64::INFINITY };
            let t0 = r.bench_frame_start();
            self.render_mirror();
            self.render_reflections();
            let cam = self.render_camera();
            let Some(r) = self.renderer.as_mut() else { return f64::INFINITY };
            r.bench_frame(&self.scene, &cam, w, h);
            let s = r.bench_frame_finish(t0);
            let wait = (s.wall_ms - s.cpu_ms).max(0.0);
            last_gpu = if timestamps { s.gpu_ms.unwrap_or(0.0).max(wait) } else { wait };
        }
        if last_gpu > budget * CLEAR_MISS {
            return last_gpu;
        }
        let mut inflight = std::collections::VecDeque::new();
        let t0 = Instant::now();
        for _ in 0..TIMED_FRAMES {
            self.render_mirror();
            self.render_reflections();
            let cam = self.render_camera();
            let Some(r) = self.renderer.as_mut() else { return f64::INFINITY };
            r.bench_frame(&self.scene, &cam, w, h);
            r.bench_frame_pipelined(&mut inflight, 2);
        }
        if let Some(r) = self.renderer.as_mut() {
            r.bench_wait_idle();
        }
        t0.elapsed().as_secs_f64() * 1000.0 / f64::from(TIMED_FRAMES)
    }

    /// The race's loading screen as its last step left it, with the caption, drawn and presented. **TEST GLUE**
    /// `NFS_ENH_AUTO_SHOT=<path>`: the first one is also written as a still of the scripted run's size.
    fn enh_auto_caption_frame(&mut self, pen: &mut CaptionPen, first: bool) {
        let (lw, lh) = self.hud_logical();
        let Some(r) = self.renderer.as_mut() else { return };
        if pen.font.is_none() {
            let dir = self.paths.fe_data().join("Art");
            pen.font = GamePaths::find_file(&dir, "Univers14b.ffn")
                .and_then(|p| std::fs::read(p).ok())
                .and_then(|d| nfs_formats::fnt::Font::parse(&d).ok())
                .map(|f| BitmapFont::upload(r, f));
        }
        let mut sprites = self.fe.race_loading.as_ref().map(|l| l.sprites(lw as f32, lh as f32)).unwrap_or_default();
        let ru = nfs_game::photo::is_russian(&self.fe.strings);
        let text = nfs_game::photo::as_game_text(CAPTION[usize::from(ru)]);
        if let Some(font) = pen.font.as_ref() {
            caption_sprites(font, &text, lw as f32, lh as f32, &mut sprites);
        }
        let scene = Scene { sprites, clear_color: [0.0, 0.0, 0.0, 1.0], ..Scene::default() };
        if let Err(e) = r.render(&scene, &self.camera) {
            tracing::error!(error = %e, "loading screen (auto choice caption) render failed");
        }
        if first && let Some(path) = nfs_game::config::cfg().nfs_enh_auto_shot.as_str() {
            let (sw, sh, _) = shot_geometry();
            match r.render_to_image(&scene, &self.camera, sw, sh) {
                Ok(rgba) => {
                    let _ = image::save_buffer(path, &rgba, sw, sh, image::ColorType::Rgba8);
                    tracing::info!(path, "loading screen still with the auto choice caption written (NFS_ENH_AUTO_SHOT)");
                }
                Err(e) => tracing::error!(error = %e, "auto choice caption still failed"),
            }
        }
    }
}

/// The caption on a `width x height` (logical) target: in the loading screen's 640x480 picture (centred, as the picture is,
/// `RaceLoading::sprites`), right of the progress bar's full length (x 302 + 10 steps of 12.4; `loadtext.fsh`'s word is left of
/// it) and centred on its height (y 467..473), in the bar's amber (0xFFBB00) at the front end's font.
fn caption_sprites(font: &BitmapFont, text: &str, width: f32, height: f32, out: &mut Vec<Sprite>) {
    let (ox, oy) = (((width as i32) / 2) as f32 - 320.0, ((height as i32) / 2) as f32 - 240.0);
    let size = 12.0;
    let scale = size / font.line_px();
    let (glyphs, _) = font.place(text);
    let x0 = ox + 302.0 + 10.0 * nfs_game::layout::loading::RACE_BAR_PER_STEP + 8.0;
    let y0 = oy + 470.0 - size / 2.0;
    for g in &glyphs {
        out.push(Sprite {
            texture: font.texture(),
            pos: [(x0 + g.x * scale).round() / width, (y0 + g.y * scale).round() / height],
            size: [(g.w * scale).round().max(1.0) / height, (g.h * scale).round().max(1.0) / height],
            uv_min: g.uv_min,
            uv_max: g.uv_max,
            color: [1.0, 0xBB as f32 / 255.0, 0.0, 1.0],
            rotation: 0.0,
            pivot: [0.0, 0.0],
            tri: None,
            corner_colors: None,
            depth: None,
        });
    }
}
