//! One frame's drawing.

use crate::*;

impl App {
    /// Advance the screens, rebuild the scene and present it. **Both** redraw arms end here: the
    /// menu arm used to handle its keys and then ask for another redraw without ever drawing, which
    /// left the window blank for the whole front end.
    // PORT-DEVIATION D5 (RE/notes/PORT-DEVIATIONS.md): NFS_RENDER_THREAD=1 moves encode/submit/present to a thread, off by default; the original renders through dx7z.dll on its main thread.
    pub(crate) fn draw_frame(&mut self) {
        // the encode / submit / present of each frame on a render thread of its own (`nfs-renderer`'s
        // `front.rs`), from the first live frame on: `NFS_RENDER_THREAD=1` on (default off: on a
        // 120 Hz vsync-bound machine it adds frame-time jitter and gains nothing, `RE/notes/PERF.md` PH)
        if let Some(r) = self.renderer.as_mut()
            && !r.render_thread()
            && nfs_game::config::cfg().nfs_render_thread.as_str().is_some_and(|v| v.trim() != "0")
        {
            r.enable_render_thread();
        }
        // PORT-DEVIATION D63: the race panel's frame statistics (nothing while it is closed)
        self.panel_frame_mark();
        self.sync_save_side_state();
        // ENHANCEMENT ENH-UPSCALER: the options panel's rebuild after a change of the set (before the screens are drawn)
        self.enh_panel_refresh();
        // ENHANCEMENT ENH-LIVETEX: the HD textures / refined meshes a live change of E41 / E42 asks for, a few ms of work per frame
        self.enh_live_step(Some(25));
        // PORT-DEVIATION D46: the photo mode's free camera's move of this frame
        self.photo_step();
        // the front end's screens slide and fade in over half a second (`RE/notes/controls.md` §6)
        // whole milliseconds, the fraction carried to the next frame so the clock's rate does not
        // depend on the display's frame rate (the original reads a free-running timer, 0x53C2E0)
        let (dt_ms, carry) = fe_step_ms(self.frame_dt, self.fe_ms_carry);
        self.fe_ms_carry = carry;
        self.fe.ms += dt_ms as u64;
        // the cars' real-time animation clocks take the same step (`update_damage_decals`)
        self.anim_ms = dt_ms;
        self.fe_frame_tick(dt_ms);
        self.rebuild_scene();
        self.update_damage_decals(dt_ms);
        // the mip filter's promotion `[0x69DD1D]`: the race's 0x44ED10 sets it at `SPECIALFX` 3
        // only (0x44EDD1 clears, 0x44EF04 sets), the front end's 0x44F020 clears it (0x44F080)
        let fx_level = self.race.is_some().then(|| self.special_fx_level());
        let trilinear = fx_level.is_some_and(|l| l >= 3);
        let fakesort_mode = self.fakesort_mode(fx_level);
        if let Some(r) = self.renderer.as_mut() {
            r.set_trilinear(trilinear);
            r.set_fakesort_mode(fakesort_mode);
        }
        self.render_mirror();
        // ENHANCEMENT E8: the environment faces for this frame (`reflections.rs`), `scene.refl` = 0 otherwise
        self.render_reflections();
        // the front end's idle redraw (`idle.rs`): the frame the window already shows is not
        // rendered or presented again
        let idle = self.fe_frame_unchanged();
        if nfs_game::config::cfg().nfs_fe_idle_verify.is_set() {
            self.fe_idle_verify(idle);
        }
        // ENHANCEMENT E29: the camera that is drawn (the shaken one while a shake runs)
        let render_cam = self.render_camera();
        self.temporal_cut_check();
        // **TEST GLUE** (PORT-DEVIATION D63) `NFS_OFFSCREEN_FRAMES=1`: the frame is drawn into an image of the window's size instead of the
        // window's surface (a window that nothing shows - a scripted run's, a locked screen's - gives no drawable and the loop would draw nothing),
        // so a windowed run times real frames; the image is read back, which adds to the frame time
        let offscreen = nfs_game::config::cfg().nfs_offscreen_frames.is_set();
        let anim_log = nfs_game::config::cfg().nfs_fe_anim_log.as_str().map(str::to_string);
        let mut frame_px: Option<(u32, u32, Vec<u8>)> = None;
        // **TEST GLUE** `NFS_WINDOW_SHOT`: this frame is the one to keep (see [`Self::window_shot_due`])
        let window_shot = if idle { None } else { self.window_shot_due() };
        if !idle
            && let Some(r) = self.renderer.as_mut()
        {
            let drawn = if offscreen {
                let (w, h) = r.size();
                r.render_to_image(&self.scene, &render_cam, w, h).map(|px| {
                    if anim_log.is_some() || window_shot.is_some() {
                        frame_px = Some((w, h, px));
                    }
                })
            } else {
                r.render(&self.scene, &render_cam)
            };
            if let Err(e) = drawn {
                tracing::error!(error = %e, "render failed");
            }
        }
        if let Some((out, last)) = window_shot {
            self.window_shot_write(&out, last, frame_px.take(), &render_cam);
        }
        // **TEST GLUE** `NFS_FE_ANIM_LOG=<dir>[:<ms>[:<every ms>]]`: this frame's animation phases, and the stills at wall-time marks
        if let Some(spec) = anim_log.as_deref() {
            self.fe_anim_log(spec, idle, frame_px);
        }
        // PORT-DEVIATION D46: a photo-mode still asked for this frame, taken from the scene just drawn
        self.photo_after_frame();
        self.mirror_sky_update();
        self.mirror_weather_step();
        // ENHANCEMENT E55: the slot's own camera back before the simulation, the sound or the next frame reads it
        self.orbit_restore();
        self.pace.frames += 1;
        // TEST GLUE NFS_FRAME_STATS=1: this frame's time, for the mean / p99 / max below
        if nfs_game::config::cfg().nfs_frame_stats.is_set() {
            self.pace.frame_times.push(self.frame_dt * 1000.0);
        }
        if self.pace.fps_timer.elapsed() >= Duration::from_secs(1) {
            tracing::info!(fps = self.pace.frames, tick = self.tick, "frame stats");
            if !self.pace.frame_times.is_empty() {
                let t = &mut self.pace.frame_times;
                t.sort_by(|a, b| a.total_cmp(b));
                let mean = t.iter().sum::<f32>() / t.len() as f32;
                let p99 = t[((t.len() as f32 * 0.99) as usize).min(t.len() - 1)];
                tracing::info!(frames = t.len(), mean_ms = mean, p99_ms = p99, max_ms = t[t.len() - 1], "frame times");
                t.clear();
            }
            // **PLATFORM GLUE** (not in the original): `NFS_DEMO=1` shows the frame rate, the GPU / graphics API and the
            // platform in the window title, for demo recordings (and keeps the window on top, `session.rs`)
            if nfs_game::config::cfg().nfs_demo.is_set()
                && let Some(w) = &self.window
            {
                let gpu = nfs_renderer::ADAPTER_LABEL.get().map_or("", String::as_str);
                let os = match std::env::consts::OS { "macos" => "macOS", "windows" => "Windows", "linux" => "Linux", o => o };
                let arch = match std::env::consts::ARCH { "aarch64" => "arm64", a => a };
                w.set_title(&format!("{} — {} fps · {gpu} · {os} {arch}", crate::brand::TITLE, self.pace.frames));
            }
            self.pace.frames = 0;
            self.pace.fps_timer = Instant::now();
        }
        if idle {
            self.idle_wait();
        }
        if let Some(w) = &self.window {
            w.request_redraw();
        }
    }

    /// **The front end's part of a frame**, in the order the frame has always run it: the screens'
    /// own ticks, the front end's music and speech, the career's dialogs, the controls screens, the
    /// widgets' clocks and pointer, then the network screens. It runs during a race too: the
    /// layout screens are gone then, but the bottom bar, the layers under it, the comm state
    /// machine and the update check are not (`fe_frame_net`).
    fn fe_frame_tick(&mut self, dt_ms: u32) {
        self.fe_screen_ticks();
        self.fe_frame_audio();
        self.fe_career_dialog();
        self.fe_offer_check();
        self.fe_frame_controls();
        self.fe_frame_widgets(dt_ms);
        self.fe_frame_net();
    }

    /// The screens' own per-frame ticks: the button states each screen re-decides every frame.
    fn fe_screen_ticks(&mut self) {
        // the six screen ticks below each return first thing when no layout screen is on show (a
        // race, the text menu), and none of them opens one — so without a screen they are not
        // called at all
        if self.fe.layout_preview.is_some() {
            // the garage screen's tick re-decides its buttons every frame (0x50F970), and the player
            // screens' tick theirs (0x510210)
            self.bind_garage();
            // carsetup's own tick, 0x4F1AC0, re-decides the gear-ratio panel every frame too
            self.bind_carsetup_gearratio();
            // the same 0x50CC30 helper decides `ID_LAPSSELECTOR`'s disabled state every frame too
            self.bind_laps_selector();
            // and, on `settings` / `settingsMP` (the base `FECallBackList`, whose tick it is), the damage, car and collision rows
            self.bind_settings_rows();
            self.bind_player_buttons();
            // and the bottom bar's tick (0x4D8250) with its refresh (0x4D81C0) — the button states
            self.bind_bottom_bar();
            self.fe_career_first_tick();
        }
        // the dialog's tick (0x512980 and the kind's own), and the covering the manager keeps
        // while it is up (0x4D2000 on the raise, 0x4D1E70 on the dismiss)
        self.fe_dialog_step();
        self.fe_main_screen_music_tick();
    }

    /// The front end's music and speech: the CD player's advance, the end-of-era sting, the
    /// speech queue — none of it in a race.
    fn fe_frame_audio(&mut self) {
        // the CD player's Title accessor update, 0x4BF0F0 -> the setter 0x4BEDC0: starts the shown title
        self.cd_title_frame();
        // the front end's music, when the CD player started some: the end-of-stream advance
        // (0x4ADD6D) the race's audio update runs
        if self.vehicle.is_none()
            && let (Some(a), Some(m)) = (&self.snd.audio, self.snd.music.as_mut())
        {
            // the shuffled advance's `0x538040() + GetTickCount()` (0x4ADDA0…0x4ADDA7): the shared
            // generator `fe_rng` and the wall clock's milliseconds — PORT-DEVIATION D20 for the time
            // since Windows started (as `I_MUSIC`'s pick)
            let rng = &mut self.fe_rng;
            let ms = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_or(0, |d| d.as_millis() as u32);
            m.update(a, &mut || rng.next_u32().wrapping_add(ms));
        }
        // the end-of-era show's sting, once, 128 ticks in (0x4FFA7C): `0x4A6270(k)` queues speech
        // id 4 + k — `Era-ClassictoGolden`, `Era-GoldentoModern`, `Era-CEvoModecomplet`
        // (`RE/notes/sfx.md` §7.1)
        if self.vehicle.is_none()
            && let Some(k) = self.fe.layout_preview.as_ref().and_then(|l| l.take_end_of_era_sting())
        {
            if self.snd.speech.is_none() {
                self.snd.speech = nfs_audio::speech::Speech::load(&self.paths.game_data().join("Speech"))
                    .map_err(|e| tracing::warn!(error = %e, "speech unavailable"))
                    .ok();
            }
            const ERA_STING: [&str; 3] = ["Era-ClassictoGolden.bnk", "Era-GoldentoModern.bnk", "Era-CEvoModecomplet.bnk"];
            if let (Some(a), Some(sp)) = (&self.snd.audio, &self.snd.speech) {
                sp.say(a, ERA_STING[k.clamp(0, 2) as usize]);
            }
        }
        if self.vehicle.is_none()
            && let (Some(a), Some(sp)) = (&self.snd.audio, &self.snd.speech)
        {
            sp.set_level(self.snd.audio_settings.speech_level);
            sp.update(a, false);
        }
    }

    /// The controls screens: the steering band the dead-zone screen sets, and a binding row
    /// waiting for a control.
    fn fe_frame_controls(&mut self) {
        // every axis binding's band is the front end's own `<Axis>.Min` / `<Axis>.Max`, not a
        // constant of this port's (`nfs-input/src/gamepad.rs`)
        if let Some(v) = self.fe.layout_preview.as_ref().filter(|l| l.has_deadzone()).map(|l| l.deadzone_all()).filter(|v| !v.is_empty()) {
            if v != self.fe.deadzone {
                tracing::debug!(pad0 = ?v.first(), "dead-zone values changed on the screen");
            }
            self.fe.deadzone = v;
        }
        let dz = &self.fe.deadzone;
        self.input.axis_bands = dz.get(self.fe.pads_sel).or(dz.first()).copied().unwrap_or(nfs_game::layout::DEADZONE_DEFAULT);
        // **A binding row waiting for a control polls the pads** — slot 1, 0x51C4E0, every frame
        // while it has focus: 0x51F3B0 against the baseline taken when it got it, and on a find
        // the same commit as a key's (`Bindings::assign`) and focus goes (0x51C5DE).
        match self.fe.layout_preview.as_ref().and_then(|l| l.focused_binding_row()) {
            Some((i, acc)) => {
                if let Some(base) = self.fe.binding_base.as_ref()
                    && let Some(b) = nfs_input::bindings::capture(base, &self.input.pads)
                {
                    if let Some(id) = accessors::controller_action(&acc).and_then(nfs_input::binding_id) {
                        self.input.bindings.assign(id, b);
                        tracing::info!(row = %acc, kind = b.kind, device = b.device, index = b.index, dir = b.dir, pov = b.pov, "control rebound");
                    }
                    if let Some(l) = self.fe.layout_preview.as_mut() {
                        l.release_focus(i);
                    }
                    self.fe.binding_base = None;
                }
            }
            None => self.fe.binding_base = None,
        }
    }

    /// The widgets' clocks and pointer: the room object, every layer's transition, the bottom
    /// bar, the held arrows, the movies and the cursor.
    fn fe_frame_widgets(&mut self, dt_ms: u32) {
        // the pads and the HUD preview are handed to the screen on show only, so without one (a
        // race, the text menu) they are not built — two lists and eight option lookups a frame.
        // Nothing between here and the hand-over opens a screen (the room object and the layers'
        // transitions do not), so "a screen now" is "a screen there".
        let for_screen = self.fe.layout_preview.is_some().then(|| self.fe_pads());
        // `Camera.Current` — the slot `NFS5.CAMERASELECT` highlights (§4.89)
        let cam_cur = self.fe.camera_current;
        let cam_list = self.fe.camera_list;
        let for_screen = for_screen.map(|pads| (pads, self.hud_preview_pieces()));
        self.fe_room_tick(dt_ms);
        // 0x4D2570: a screen whose out is over gives way to the one waiting for it, or its layer
        // is popped; then **every** layer's screen advances (+0x80, 0x4D25EB, bottom first), not
        // only the top one: a covered screen still finishes its fade — and the bar and the layers
        // above take the first layer's (0x4D63C0 / 0x4D6300), so a frozen one would hold them
        self.fe_layers_tick(dt_ms);
        // while 0x4D2850 drops the moves the widgets keep their pointer (`fe_input_swallowed`)
        let swallowed = self.fe_input_swallowed();
        if let Some(l) = self.fe.layout_preview.as_mut() {
            // hand the screen the pointer, so its widgets can pick their `hover` state (§4.39)
            if swallowed {
                l.set_pointer(self.fe.cursor);
            } else {
                l.set_cursor(self.fe.cursor);
            }
            l.set_pad_mark(self.fe.pad_target.is_some());
            if let Some((pads, hud_preview)) = for_screen {
                l.set_pads(pads, self.fe.pads_sel);
                l.set_camera_current(cam_cur);
                l.set_camera_list(cam_list);
                l.set_hud_preview(hud_preview.0, hud_preview.1, hud_preview.2);
            }
        }
        // the bottom bar is a screen of its own (0x4D39D3) and its four buttons hover and animate
        // like any other (§4.53), so it needs the clock and the pointer too. Its transition moves
        // **once** a frame: the front end's tick 0x4D2B80 runs 0x4D2570, which advances the
        // layers' screens (+0x80, 0x4D25EB) and then the bar's (0x4D260E) — the only call of the
        // bar's +0x80. (Until 2026-09-27 the port advanced it here and again before the scene
        // was rebuilt, so its clock ran double.)
        if let Some(b) = self.fe.layout_bottom.as_mut() {
            b.advance_transition(dt_ms);
            if swallowed {
                b.set_pointer(self.fe.cursor);
            } else {
                b.set_cursor(self.fe.cursor);
            }
        }
        self.fe_held_repeats(dt_ms);
        // and the movies on it, which need the renderer to put each frame in its texture
        if let (Some(l), Some(r)) = (self.fe.layout_preview.as_mut(), self.renderer.as_mut()) {
            l.advance_movies(r, dt_ms, self.snd.audio.as_ref(), self.snd.registry_music_level);
        }
        // the front end's own pointer (`controls.md` §4.152), and where the turntable stands,
        // which is what a hovered `NFS5.3DCAR` picks its cursor by (§4.153)
        let spin = self.fe_room_of().map(|r| r.spin_turns(self.fe.ms)).unwrap_or(0.0);
        if let Some(l) = self.fe.layout_preview.as_mut() {
            l.advance_cursor(dt_ms, self.fe.mouse_down);
            l.set_car_spin(spin);
        }
    }

    /// The held scrollbar, combo and car-setting arrows, each on its 150 ms repeat.
    fn fe_held_repeats(&mut self, dt_ms: u32) {
        // A held scrollbar arrow repeats. 0x4D0A97: the press starts `0x529220(this, 0x96, 1)` —
        // a **150 ms** repeating timer, the same one `NFS5.CARSETTINGBUTTON` uses (§4.40) — and
        // slot 10 (0x4D0B40) steps the position each time it fires.
        if let Some((index, delta, ref mut acc)) = self.fe.list_repeat {
            *acc += dt_ms;
            let steps = *acc / SCROLL_REPEAT_MS;
            *acc %= SCROLL_REPEAT_MS;
            if steps > 0 && let Some(l) = self.fe.layout_preview.as_mut() {
                l.scroll_list(index, delta * steps as i32);
            }
        }
        // and so does a held open combo's **own** scrollbar arrow — `FeListScrollBar` slot 19
        // fires again each time `0x4DB1D0`'s `[+0xEC] == [+0xF0]` (the same 150 ms timer), off
        // the direction the press already latched (`[+0xDC]`); the release (0x4DB180) is
        // `combo_arrow_repeat = None` below, at the button-up handler that already clears
        // `list_repeat`/`combo_drag`. `combo_scroll_press` itself is the one-step body (§4.101),
        // reused here exactly as the press already calls it once immediately.
        if let Some((index, region, ref mut acc)) = self.fe.combo_arrow_repeat {
            let (steps, new_acc) = nfs_game::layout::repeat_steps(*acc, dt_ms, SCROLL_REPEAT_MS);
            *acc = new_acc;
            if let Some(l) = self.fe.layout_preview.as_mut() {
                for _ in 0..steps {
                    l.combo_scroll_press(index, region);
                }
            }
        }
        // and so does a held car-setting arrow, off the very same timer (0x4C1F55, 0x4C1F80).
        // Same fix as the press (above): re-bind the full
        // `bind_after_accessor()` set, not a hand-picked subset of it — this used to be an even
        // smaller four than the press's six, so a held arrow refreshed even less than a tap did.
        if let Some((name, step, acc)) = self.fe.setting_repeat.take() {
            let acc = acc + dt_ms;
            let steps = acc / SCROLL_REPEAT_MS;
            self.fe.setting_repeat = Some((name.clone(), step, acc % SCROLL_REPEAT_MS));
            for _ in 0..steps {
                self.set_accessor(&name, step);
            }
            if steps > 0 {
                self.bind_after_accessor();
            }
        }
    }

    /// The network screens' part of the frame: the session's lobby drain, the comm state machine,
    /// the update check and the browse screens.
    fn fe_frame_net(&mut self) {
        // a session open on the front end's lobby screens is drained here, the race's
        // `net_step` being idle — the room's players and chat arrive this way
        if self.vehicle.is_none() && self.net.session.as_mut().is_some_and(|n| n.poll_lobby()) {
            self.bind_lists();
        }
        self.net_lobby_step();
        // the session's voice chat (0x493350), on the front end and in the race alike
        if let Some(n) = self.net.session.as_mut() {
            n.voice_tick(self.snd.audio.as_ref());
        }
        if self.vehicle.is_none() && self.race.is_none() {
            self.net_sync_options();
        }
        // the comm state machine's notices (0x509550), from the screens' ticks
        self.comm_tick();
        // `FEMainScreen`'s tick 0x5103F0: the update thread's state and dialog 78
        self.update_check_tick();
        // and each comms screen's own tick rules (0x50AB40, 0x50B760, 0x50B4E0, 0x50B270, 0x50AEF0)
        self.net_browse_step();
        // the host's `0xB3` (0x48F82F) came in on a lobby screen: 0x48F853 clears `[net+0xBC]`, and
        // the screen's tick then calls its slot 53 — PLAYGAME's own handler 0x50CE90 — when that
        // byte is 0 (0x50A8C3…0x50A8E1 on the join screen, the same tail on the others). The launch
        // itself needs the event loop, so it waits for the caller below.
        if self.vehicle.is_none() && self.race.is_none() && self.net.session.as_mut().is_some_and(|n| n.take_start()) {
            self.net.start_due = true;
        }
        // a network screen probes once a second and refills its lists from the answers
        if self.net.lobby.is_some() {
            let before = self.net.lobby.as_ref().map(|l| l.found.len());
            if let Some(l) = self.net.lobby.as_mut() {
                l.poll();
            }
            if before != self.net.lobby.as_ref().map(|l| l.found.len()) {
                self.bind_lists();
            self.bind_checks();
            }
        }
    }
}

thread_local! {
    /// **TEST GLUE** `NFS_WINDOW_SHOT`: how many of its ticks have been written
    static WINDOW_SHOTS_DONE: std::cell::Cell<usize> = const { std::cell::Cell::new(0) };
}

impl App {
    /// **TEST GLUE** (not the original's) `NFS_WINDOW_SHOT=<prefix>@<t1>,<t2>,…` (ascending game ticks; with `--follow` and no
    /// `--autotest`, a windowed race that drives itself): the windowed loop's own frame drawn at the first frame whose game tick
    /// reached each `t`, written as `<prefix>.w<tick>.png` — the reference a scripted still of the same tick (`--screenshot`,
    /// `NFS_SHOT_TICKS`) is compared with; the process ends after the last one. With `NFS_OFFSCREEN_FRAMES=1` it is the very
    /// image the frame drew (a hidden scripted window gives no drawable); without it the frame's scene drawn once more into an
    /// image of the window's size right after the frame. Not during a replay. `Some((path, last))` when this frame is one.
    fn window_shot_due(&self) -> Option<(String, bool)> {
        let spec = nfs_game::config::cfg().nfs_window_shot.as_str()?;
        let (prefix, ticks) = spec.rsplit_once('@')?;
        let ticks: Vec<u64> = ticks.split(',').filter_map(|t| t.trim().parse().ok()).collect();
        let replaying = self.replay.stream.as_ref().is_some_and(|r| matches!(r.mode, nfs_game::replay::Mode::Playing | nfs_game::replay::Mode::Exhausted));
        if self.vehicle.is_none() || self.race.is_none() || replaying {
            return None;
        }
        let done = WINDOW_SHOTS_DONE.with(std::cell::Cell::get);
        let due = ticks.get(done).is_some_and(|&t| self.tick >= t);
        due.then(|| (format!("{prefix}.w{}.png", self.tick), done + 1 >= ticks.len()))
    }

    /// **TEST GLUE** `NFS_WINDOW_SHOT`: writes this frame's image (`px`, the offscreen frame's own) or, without one, the frame's
    /// scene drawn again at the window's size; ends the process after the last.
    fn window_shot_write(&mut self, out: &str, last: bool, px: Option<(u32, u32, Vec<u8>)>, cam: &Camera) {
        WINDOW_SHOTS_DONE.with(|c| c.set(c.get() + 1));
        let px = px.or_else(|| {
            let r = self.renderer.as_mut()?;
            let (w, h) = r.size();
            r.render_to_image(&self.scene, cam, w, h).ok().map(|px| (w, h, px))
        });
        if let Some((w, h, px)) = px {
            let _ = image::save_buffer(out, &px, w, h, image::ColorType::Rgba8);
            tracing::info!(path = out, tick = self.tick, w, h, eye = ?cam.position, target = ?cam.target, "NFS_WINDOW_SHOT: the window's frame written");
        }
        if last {
            std::process::exit(0);
        }
    }
}

/// **TEST GLUE** state of `NFS_FE_ANIM_LOG` (one windowed run, one thread).
struct FeAnimLog {
    start: Instant,
    csv: std::io::BufWriter<std::fs::File>,
    next_mark: u64,
    stills: Vec<(u64, u32, u32, Vec<u8>)>,
}

thread_local! {
    static FE_ANIM_LOG: std::cell::RefCell<Option<FeAnimLog>> = const { std::cell::RefCell::new(None) };
}

impl App {
    /// **TEST GLUE** (not the original's): the front end's animation phases of every frame against the wall clock,
    /// `<dir>/phases.csv`, and with `NFS_OFFSCREEN_FRAMES=1` the first drawn frame after each `<every>` ms of wall time
    /// (`<dir>/w<ms>.png`, kept in memory and written at the end so the run's pacing is not disturbed). The log starts
    /// on the first frame with a screen on show and ends the process after `<ms>` (default 10 000, every 250). For the
    /// 60 / 120 fps comparison of the front end's clocks (`NFS_FPS_CAP`, `RE/notes/timing.md`).
    fn fe_anim_log(&mut self, spec: &str, idle: bool, px: Option<(u32, u32, Vec<u8>)>) {
        use std::io::Write;
        let mut it = spec.split(':');
        let dir = it.next().unwrap_or(".").to_string();
        let total: u64 = it.next().and_then(|v| v.parse().ok()).unwrap_or(10_000);
        let every: u64 = it.next().and_then(|v| v.parse().ok()).unwrap_or(250).max(1);
        if self.fe.layout_preview.is_none() {
            return;
        }
        let row = {
            let l = self.fe.layout_preview.as_ref().expect("screen");
            let (movies, cursor_ms) = l.anim_probe();
            let spin = self.fe_room_of().map_or(0.0, |r| r.spin_turns(self.fe.ms));
            let tr = self.fe.track_room.as_ref().map_or(String::from(","), |t| format!("{:.5},{}", t.yrot, t.frame));
            let dealer = self.fe.dealer_row.as_ref().map_or(0.0, |d| d.progress);
            let movies = movies.iter().map(|n| n.to_string()).collect::<Vec<_>>().join("/");
            (
                self.frame_dt * 1000.0,
                self.fe.ms,
                l.ticks(),
                self.fe.layout_name.clone().unwrap_or_default(),
                movies,
                cursor_ms,
                spin,
                l.transition().progress(),
                tr,
                dealer,
            )
        };
        FE_ANIM_LOG.with(|cell| {
            let mut g = cell.borrow_mut();
            if g.is_none() {
                let _ = std::fs::create_dir_all(&dir);
                let Ok(f) = std::fs::File::create(format!("{dir}/phases.csv")) else { return };
                let mut csv = std::io::BufWriter::new(f);
                let _ = writeln!(csv, "wall_ms,frame_dt_ms,fe_ms,screen_ticks,screen,movie_chunks,cursor_ms,spin_turns,transition,track_yrot,track_frame,dealer_progress,idle");
                *g = Some(FeAnimLog { start: Instant::now(), csv, next_mark: 0, stills: Vec::new() });
            }
            let s = g.as_mut().expect("log");
            let wall = s.start.elapsed().as_secs_f64() * 1000.0;
            let (dt, fe_ms, ticks, screen, movies, cursor_ms, spin, trans, tr, dealer) = row;
            let _ = writeln!(s.csv, "{wall:.2},{dt:.3},{fe_ms},{ticks},{screen},{movies},{cursor_ms},{spin:.5},{trans},{tr},{dealer:.4},{}", idle as u8);
            if wall as u64 >= s.next_mark
                && let Some((w, h, px)) = px
            {
                s.stills.push((s.next_mark, w, h, px));
                s.next_mark += every;
            }
            if wall as u64 >= total {
                let _ = s.csv.flush();
                for (mark, w, h, px) in s.stills.drain(..) {
                    let _ = image::save_buffer(format!("{dir}/w{mark:05}.png"), &px, w, h, image::ColorType::Rgba8);
                }
                tracing::info!(dir, "NFS_FE_ANIM_LOG written");
                std::process::exit(0);
            }
        });
    }
}

/// One frame's front-end clock step in whole milliseconds, with the fraction carried over:
/// `(step, new carry)`. The step is capped at 250 ms as before.
pub(crate) fn fe_step_ms(frame_dt: f32, carry: f32) -> (u32, f32) {
    let want = frame_dt * 1000.0 + carry;
    let ms = want.floor().clamp(0.0, 250.0) as u32;
    (ms, (want - ms as f32).clamp(0.0, 1.0))
}

#[cfg(test)]
mod fe_step_tests {
    use super::fe_step_ms;

    /// One second of wall time advances the front end's clock by 1000 ms at any frame rate
    /// (the original's clock is the free-running 128 Hz timer, 0x53C2E0).
    #[test]
    fn clock_rate_is_frame_rate_independent() {
        for fps in [30.0f32, 60.0, 75.0, 120.0, 144.0, 240.0] {
            let (mut total, mut carry) = (0u32, 0.0f32);
            for _ in 0..(fps as u32 * 10) {
                let (ms, c) = fe_step_ms(1.0 / fps, carry);
                total += ms;
                carry = c;
            }
            assert!((9_995..=10_005).contains(&total), "{fps} fps: {total} ms in 10 s");
        }
    }
}
