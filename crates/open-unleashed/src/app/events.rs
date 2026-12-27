//! The window's event handlers (`nfs-window`, SDL): window events, the intro's event path and the application handler.

use crate::*;

mod fe_frame;
mod keys;
mod race_frame;

impl App {
    /// The window's events while the start-up movies play: the player reads the keyboard ring for
    /// Esc (0x55FF60) and the mouse's buttons (0x5372A0(6)); nothing else is listening yet.
    fn intro_event(&mut self, event_loop: &LoopCtl, event: WindowEvent) {
        // PORT-DEVIATION D10 (INTRO-PAD): a standard pad's A / B / Start / View skips a movie as Esc does (the original's player reads
        // the keyboard ring and the mouse's buttons only, 0x55FF60 / 0x5372A0(6))
        let pad_skip = matches!(event, WindowEvent::RedrawRequested) && self.intro.is_some() && {
            self.gamepads.poll(&mut self.input);
            std::mem::take(&mut self.input.pad_menu)
                .iter()
                .any(|k| matches!(k, nfs_input::MenuNav::Select | nfs_input::MenuNav::Back | nfs_input::MenuNav::Start | nfs_input::MenuNav::View))
        };
        let Some(run) = self.intro.as_mut() else { return };
        match event {
            WindowEvent::CloseRequested => event_loop.exit(),
            WindowEvent::Resized(size) => run.renderer.resize(size.width, size.height),
            WindowEvent::KeyboardInput { event, .. } if event.state == ElementState::Pressed && !event.repeat => {
                run.key(event.logical_key == nfs_window::keyboard::Key::Named(nfs_window::keyboard::NamedKey::Escape));
            }
            WindowEvent::MouseInput { state, button, .. } => {
                let i = match button {
                    MouseButton::Left => 0,
                    MouseButton::Right => 1,
                    MouseButton::Middle => 2,
                    _ => 3,
                };
                run.button(i, state == ElementState::Pressed);
            }
            WindowEvent::RedrawRequested => {
                if pad_skip {
                    run.key(true);
                }
                // `NFS_PLAY_INTRO` on a scripted run: hold Esc down the way an impatient player
                // would, through the same key path (`run.key`), so the walk reaches the front end
                // without sitting through the whole movie.
                // (TEST GLUE `NFS_INTRO_LOG=<csv>:<ms>`: only once the movies have played that long)
                if NO_FOCUS.load(std::sync::atomic::Ordering::Relaxed) && PLAY_INTRO.load(std::sync::atomic::Ordering::Relaxed) && run.age_ms() >= crate::intro_run::scripted_skip_after_ms() {
                    run.key(true);
                }
                if run.frame(self.snd.audio.as_ref(), &self.camera) {
                    let run = self.intro.take().expect("intro");
                    if self.idle_movie_running {
                        // 0x4DC140 returned: back to the screen, `MusicPlay("Menu*", 0)`, the stamp
                        self.idle_movie_running = false;
                        run.window.request_redraw();
                        self.window = Some(run.window);
                        self.renderer = Some(run.renderer);
                        self.finish_idle_movie();
                        return;
                    }
                    self.intro_done = Some((run.window, run.renderer));
                    self.resume_inner(event_loop);
                    // the window outlives the movies, so the loop sends no first redraw of its own
                    // for the front end — without this request the loading still stays forever
                    if let Some(w) = &self.window {
                        w.request_redraw();
                    }
                }
            }
            _ => {}
        }
    }

    /// A key on the pause menu (PORT-DEVIATION D10: the arrows and Enter, and a standard pad's
    /// d-pad / left stick and A, pick and answer its buttons; `HButtonVisual` picks by the cursor
    /// only, 0x41B3BA…0x41B3CE).
    pub(crate) fn pause_menu_key(&mut self, key: MenuKey, event_loop: &LoopCtl) {
        match key {
            MenuKey::Up | MenuKey::Left => match self.hud_state.pause_confirm.as_mut() {
                Some(c) => *c = 0,
                None => self.hud_state.pause_sel = self.hud_state.pause_sel.saturating_sub(1),
            },
            MenuKey::Down | MenuKey::Right => match self.hud_state.pause_confirm.as_mut() {
                Some(c) => *c = 1,
                // PORT-DEVIATION D46: down to the photo-mode item when the menu has it
                None => self.hud_state.pause_sel = (self.hud_state.pause_sel + 1).min(self.pause_items() as u8 - 1),
            },
            MenuKey::Enter => match (self.hud_state.pause_confirm, self.hud_state.pause_sel) {
                (Some(0), _) => {
                    self.paused = false;
                    self.hud_state.pause_confirm = None;
                    if !self.leave_race() {
                        event_loop.exit();
                    }
                }
                (Some(_), _) => self.hud_state.pause_confirm = None,
                (None, 0) => self.paused = false,
                (None, 1) => {
                    // 0x426011…0x42602B: no restart in game types 2, 4, 10 — the menu stays up
                    if self.pause_restart_allowed() {
                        self.paused = false;
                        self.restart_race(event_loop);
                    }
                }
                (None, 3) => {
                    // PORT-DEVIATION D46: the pause menu's photo-mode item
                    self.photo_enter();
                }
                _ => self.hud_state.pause_confirm = Some(1),
            },
            // PAD-END2 (D10), the pad's B: the quit question's "no", the menu's "continue"
            MenuKey::Back => match self.hud_state.pause_confirm {
                Some(_) => self.hud_state.pause_confirm = None,
                None => self.paused = false,
            },
            // the front end's pad keys (D54) are not the race's
            MenuKey::Play | MenuKey::Options | MenuKey::Quit | MenuKey::TabPrev | MenuKey::TabNext | MenuKey::PageUp | MenuKey::PageDown | MenuKey::ScrollUp | MenuKey::ScrollDown => {}
        }
    }

    /// **Space on the HUD's dialogs**, one answer per call; `true` when it answered one.
    /// * Space on the pause action's `HInfo` 18190 (`[0x60C9FC]`, Spacebar byte 1): the billboard's
    ///   slot 9 answers 0x19 and the notice slides out (0x42A3D0, 0x4261ED).
    /// * Space closes the page on top and the queue shows the next (0x4272FF): the billboard's
    ///   input slot 0x42A3D0 answers event 0x19 on the key-down edge of `[0x5DE028 + DIK_SPACE]`
    ///   while its enable byte is set, and 0x4261ED slides the current page out.
    /// * The last page closes the same way and **the automatic replay plays on** under the replay
    ///   bar: 0x19 is only the slide-out (0x4261ED, `RaceFrame`'s switch at 0x415537 has no arm for
    ///   it, table 0x415D9C → the default 0x4157CE), and with no page up Space reaches nothing. The
    ///   race is left by Esc (0x415110's playback arm, [`Self::playback_escape`]), the bar's quit or
    ///   the stream running out. Seen on the running original (`REFERENCE-2026-12-06-ISS4C.md`):
    ///   two Spaces closed the summary and the records, the replay went on, the next Spaces did
    ///   nothing. *(Until ISS4C the port left the race on the last page's Space.)*
    ///
    /// PORT-DEVIATION D10 (PAD-END): the original reads only the key-down table here (no pad
    /// button reaches 0x42A3D0), so the pad's A (`MenuNav::Select`) calls this as Space.
    pub(crate) fn race_accept(&mut self) -> bool {
        if self.vehicle.is_some() && self.net_notice.is_some() && self.net_notice_space {
            self.net_notice = None;
            self.net_notice_space = false;
            return true;
        }
        if self.results.is_some() && (self.hud_state.pages.page as usize) < self.result_pages().len() {
            self.close_results_page();
            return true;
        }
        false
    }

    /// **The pad on the race's dialogs** (PAD-END, PAD-END2; PORT-DEVIATION D10): a standard pad's
    /// edge-triggered keys (`Gamepads::poll` queues one per button-down, never per frame held) answer
    /// the dialog that is up, **once per frame** (the first key that answered ends the frame, so one
    /// press never answers two dialogs; the rest are dropped); `true` when one did. The pause menu
    /// has its own handler (`pause_menu_key`). The keys apply only while a dialog or the replay bar is
    /// up — never to the driving, whose pad is the bindings' (D44):
    /// * the replay-save dialog: A saves (the typed name, else the first free `Replay<n>`), B closes;
    ///   its overwrite question: d-pad picks, A answers, B is "no";
    /// * a billboard page or the network notice: A as Space ([`Self::race_accept`]); on the failed
    ///   mission's summary Y is its "race again" (0x429390);
    /// * a playback with no page up: the replay bar's cells ([`Self::pad_replay_bar_key`]).
    ///
    /// The race over its replay is left as with the keyboard's Esc: the pad's pause control (D44) is
    /// Esc there ([`Self::playback_escape`]), and the bar's B quits.
    pub(crate) fn pad_race_accept(&mut self, event_loop: &LoopCtl) -> bool {
        let keys = std::mem::take(&mut self.input.pad_menu);
        keys.into_iter().any(|k| self.pad_race_key(k, event_loop))
    }

    fn pad_race_key(&mut self, k: nfs_input::MenuNav, event_loop: &LoopCtl) -> bool {
        use nfs_input::MenuNav as N;
        if self.paused {
            return false;
        }
        if self.replay_save.up {
            return if self.replay_save.overwrite { self.pad_overwrite_key(k) } else { self.pad_replay_save_key(k) };
        }
        let notice = self.vehicle.is_some() && self.net_notice.is_some() && self.net_notice_space;
        let page = self.results.is_some() && (self.hud_state.pages.page as usize) < self.result_pages().len();
        if notice || page {
            return match k {
                N::Select => self.race_accept(),
                // `HMissionSummary`'s "race again" (0x429390 → event 3, only for a failed mission, 0x4293BB)
                N::Alt if page
                    && self.result_pages().get(self.hud_state.pages.page as usize) == Some(&ResultPage::MissionSummary)
                    && self.mission_result.is_some_and(|(passed, _)| !passed) =>
                {
                    self.restart_race(event_loop);
                    true
                }
                _ => false,
            };
        }
        if self.playback_running() {
            return self.pad_replay_bar_key(k, event_loop);
        }
        false
    }

    /// **The enhancements' A/B key** (ENHANCEMENT framework, PORT-DEVIATION D63): the physical **`0`** flips every
    /// enhancement between the player's set and the original's look (`enh_toggle_all`), in a race and in the menus.
    /// Not an original key: `0` (scan code 0x0B) is free in every table of the original — 0x411760's 25 race
    /// bindings (Escape, Tab, F1…F12, `1`, keypad − / +, Alt+P, the arrows / Enter of `I_UP`…`I_SELECT`),
    /// 0x51D1D0's nineteen default rows (arrows, Space, A, Z, H, L, R, C, P, W, E, T, Y, I, U, B; the AZERTY /
    /// QWERTZ variants Q / W / Y / Z), the shipped `fe.txt` (Q, D, the `PSX_*` keys W S A D Space Enter End Del
    /// PgDn Home LShift Ctrl, `2` — which 0x411760 overwrites), the direct key reads (Space 0x42A3D0, Tab 0x41194A,
    /// Ctrl + Alt 0x48EEB5) and the front end's key codes (Esc, `b`, `=`, 0x4D2970) — and in the port (the race
    /// panel's `` ` `` `[ ] , .`, photo mode's K). F1…F12 are all the original's now, so no function key is free.
    /// `0` sits at the top row's right end, away from the arrows and the letters the car is driven with, and is on
    /// every keyboard (a laptop has no Home / End / Pause). Since it types a digit, it is left to whatever takes
    /// typed characters: a binding row waiting for a key, a front-end input box or dialog field, the replay-save
    /// name (`typing_takes_keys`).
    pub(crate) fn enh_key(&mut self, code: nfs_window::keyboard::KeyCode, pressed: bool, repeat: bool) {
        if pressed && !repeat && code == ENH_KEY && !self.typing_takes_keys() {
            self.enh_toggle_all();
        }
    }

    /// Whether a typed character goes to a text field or a binding row now (the keys [`Self::enh_key`] leaves alone).
    pub(crate) fn typing_takes_keys(&self) -> bool {
        let layout = self.fe.layout_preview.as_ref();
        layout.is_some_and(|l| l.focused_binding_row().is_some() || l.focused_input().is_some())
            || self.fe.dialog.as_ref().is_some_and(|(d, _)| d.up && d.field.is_some())
            || (self.replay_save.up && !self.replay_save.overwrite && !self.paused)
    }

    /// The interface bits `RaceFrame` reads on the press (0x4138D0, the packer's ring `0x5E954C`):
    /// the pause (bit 8), the pause orbit's steps, the screenshot, the HUD hide, the view distance,
    /// the horizon, the HUD toggles and the map's zoom, the sound and the music — the keys 0x411760
    /// binds (`nfs_input::bindings::RACE_FIXED`). Run on every key event and, for a pad-bound control
    /// (PAD-HANG: Start on the pause row never reached this code, which ran on key events only), once
    /// a race frame after `Gamepads::poll`.
    pub(crate) fn race_interface_keys(&mut self, event_loop: &LoopCtl) {
        // `I_PAUSE` (Escape, 0x411760's `[0x5E9908]` = 0x103; and a pad control on the pause row,
        // PORT-DEVIATION D44 — the original has no pad pause): pause. The pause action (`0x4138D0(8, 1)`, 0x415170) opens the
        // pause menu (0x461740, 0x426800) only while the HUD's dialog queue is empty —
        // 0x41518C tests it with 0x426A60 first — and with a dialog up it goes to
        // 0x4151ED, which acts only in a network game (`[0x6573E8] == 3` → 0x41523A, the
        // resume). So in a single-player live race the key does nothing while the pause menu
        // or its quit question is up: the menu is left through its own buttons (0x42A6A0),
        // and leaving the race through quit and its question, as 0x426154 does. *(Until
        // 2026-09-26 the port's pause key backed out of the question or resumed — an
        // approximation of a key the original does not have.)* **In a playback**
        // (`[0x5E99F4] >= 2`: the race's automatic replay — the only place the result pages are
        // up — or a loaded replay) 0x415110 takes the other arm (0x415121 → 0x415201): no pause
        // menu and no dialog test, the race is left at once ([`Self::playback_escape`]).
        // *(Until ISS4C the port ignored Esc under a page and opened its pause menu after them.)*
        // TEST GLUE: `NFS_HUD_KEYS`'s `esc`
        if std::mem::take(&mut self.hud_state.scripted_hud.esc) {
            self.input.pulse(Action::Pause);
        }
        let dialog_up = self.paused || (self.results.is_some() && self.result_pages().get(self.hud_state.pages.page as usize).is_some());
        if self.vehicle.is_some() && self.fe.race_game_type == Some(game_type::NETWORK) {
            // a network race (`[0x6573E8] == 3`): 0x415110's own rules, not the single-player pause
            if self.input.take_pressed(Action::Pause) {
                self.net_pause_action(event_loop);
            }
        } else if self.vehicle.is_some() && self.playback_running() && !self.paused {
            if self.input.take_pressed(Action::Pause) {
                self.playback_escape();
            }
        } else if dialog_up {
            let _ = self.input.take_pressed(Action::Pause);
        } else if self.input.take_pressed(Action::Pause) {
            if self.vehicle.is_some() {
                self.paused = true;
                // 0x4151E3 → 0x461740: the orbit's yaw and step start at 0
                self.cam.orbit = Orbit::default();
                self.hud_state.pause_sel = 0;
                self.hud_state.pause_confirm = None;
            } else {
                event_loop.exit();
            }
        }
        // the pause orbit's step keys, read on the press only while a dialog is up outside
        // a replay (0x415855…0x41589D, in this order, so the last wins): `I_ROTCAMCCLOCK`
        // (F4, bit 0x0A) +3 (0x461790), `I_ROTCAMCLOCK` (F2, 0x0C) −3 (0x4617A0),
        // `I_ROTCAMSTOP` (F3, 0x0B) 0 (0x4617B0)
        if self.vehicle.is_some()
            && self.hud_dialog_up()
            && !self.replay.stream.as_ref().is_some_and(|r| matches!(r.mode, nfs_game::replay::Mode::Playing | nfs_game::replay::Mode::Exhausted))
        {
            for (a, step) in [(Action::RotCamCounter, 3), (Action::RotCamClock, -3), (Action::RotCamStop, 0)] {
                if self.input.take_pressed(a) {
                    self.cam.orbit.step = step;
                }
            }
        }
        // `I_SCREENSHOT` (Alt+P, bit 0x0D): 0x4158A2 reads it on the press whatever the pause, before
        // F1 (`race_shot.rs`)
        if self.input.take_pressed(Action::Screenshot) && self.vehicle.is_some() {
            self.race_screenshot();
        }
        // `I_TOGGLEPAUSEMENU` (F1): 0x41596E reads bit 0x0E on the press whatever the pause,
        // and 0x425750 flips `[0x60CA00]` only with a dialog up
        if self.input.take_pressed(Action::TogglePauseMenu) && self.vehicle.is_some() && self.hud_dialog_up() {
            self.hud_hidden = !self.hud_hidden;
        }
        // the rest are read while the pause is off (`[0x606A90]`, 0x415982), on the press:
        // `I_VIEWDISTANCE` (F11, bit 0x0F) → 0x44F220, `ADJUSTABLEVIEWDISTANCE` `[0x657D70]` 0 → 1 → 2 →
        // 3 → 0, which 0x44F1A0 turns into the draw distance's factor every frame (0x468A63)
        if self.input.take_pressed(Action::ViewDistance) && self.vehicle.is_some() && !self.paused {
            self.view_distance = (self.view_distance + 1) % 4;
            self.detail = super::race_stages::VIEW_DISTANCE_SCALE[self.view_distance];
            tracing::info!(view_distance = self.view_distance, factor = self.detail, "I_VIEWDISTANCE (0x44F220)");
        }
        // `I_HORIZON` (F12, bit 0x10) → 0x45DBB0 / 0x45DB90 on the sky manager (`Sky::toggle_horizon`)
        if self.input.take_pressed(Action::Horizon)
            && self.vehicle.is_some()
            && !self.paused
            && let Some(sky) = self.sky.as_mut()
        {
            sky.toggle_horizon();
            tracing::info!(on = sky.horizon(), "I_HORIZON (0x45DBB0 / 0x45DB90)");
        }
        // the HUD toggles and the map's zoom, in `RaceFrame`'s order (0x4159C9…0x415A8E): F5 0x18,
        // Tab 0x1C, keypad − 0x1D, (`1` 0x19: 0x427AC0 answers 0, nothing), F6 0x1A, F7 0x1B, keypad
        // + 0x1E, F8 0x1F
        for a in [Action::ToggleHud, Action::CycleMap, Action::ZoomInMap, Action::ToggleRearView, Action::ToggleMap, Action::ZoomOutMap, Action::HudTransparency] {
            if self.input.take_pressed(a) && self.vehicle.is_some() && !self.paused {
                self.hud_key(a);
            }
        }
        // `I_SFX` (F10, bit 0x11) → 0x4AB4E0 and `I_MUSIC` (F9, bit 0x12) → 0x4AD790, read
        // on the press by `RaceFrame` whatever the pause (0x415A93…0x415AB6), both only with
        // the audio up (`[0x657C94]` clear, 0x4AB4E0; `[0x656AB4]`, 0x4AD790)
        if self.input.take_pressed(Action::Sfx)
            && self.vehicle.is_some()
            && let Some(a) = &self.snd.audio
        {
            if self.snd.sfx_saved.is_none() {
                a.silence_voices();
            }
            self.snd.audio_settings.toggle_effects(&mut self.snd.sfx_saved);
            tracing::info!(on = self.snd.sfx_saved.is_none(), "I_SFX (0x4AB4E0)");
        }
        if self.input.take_pressed(Action::Music)
            && self.vehicle.is_some()
            && let (Some(a), Some(m)) = (&self.snd.audio, self.snd.music.as_mut())
        {
            // the pick is `0x538040() + timeGetTime()` (0x4AD87E…0x4AD88B); the port's
            // clock is the wall clock's milliseconds — PORT-DEVIATION D20 for the time since
            // Windows started
            let rng = &mut self.fe_rng;
            let ms = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_or(0, |d| d.as_millis() as u32);
            m.toggle(a, &mut || rng.next_u32().wrapping_add(ms));
            tracing::info!(playing = ?m.now_playing(), "I_MUSIC (0x4AD790)");
        }
    }
}

impl App {
    /// **The system pointer** (`controls.md` §4.152.1). The original never shows the Windows pointer over its
    /// window and draws its own `Pointer.fsh` shapes instead (§4.152): the window's creation 0x53BB00 calls
    /// `SetCursor(NULL)` (0x53BC58) and, full screen (`[win+0x461]`), `ShowCursor(FALSE)` (0x53BC6A); every
    /// activation (`WM_ACTIVATEAPP`, 0x1C, handler 0x4B0EE0 registered at 0x4B0ED1) and every display-mode set
    /// (0x468030) calls `ShowCursor(FALSE)` until the count is negative (0x4B0F0B…0x4B0F1F, 0x4680A5…0x4680BC);
    /// a deactivation (`WM_ACTIVATE`, 6, 0x53B050) calls `ShowCursor(TRUE)` (0x53B113), and so does the abort
    /// box (0x565426). So: hidden while the game is the active application, in the front end, the race and the
    /// movies alike; shown when it is not.
    ///
    /// **PLATFORM GLUE**: SDL's hidden cursor (`Window::set_cursor_visible(false)`) is hidden only while it is over the
    /// window (macOS: an invisible cursor rectangle over the view; Windows: the cursor of the client area
    /// while focused; X11 / Wayland: an invisible cursor on the window's surface), so a windowed game does not
    /// take the pointer from the rest of the desktop. Focus lost shows it again (0x53B113), focus regained
    /// hides it (0x4B0EE0); the process's end gives it back with the window. Port-only exceptions: the
    /// developer text menu (`--debug-menu`), which draws no `Pointer.fsh`, keeps the pointer while it is on show,
    /// and a scripted run (`NFS_NO_FOCUS`) never touches it.
    pub(crate) fn sync_system_pointer(&mut self) {
        if NO_FOCUS.load(std::sync::atomic::Ordering::Relaxed) {
            return;
        }
        let text_menu = self.debug_menu && self.intro.is_none() && self.race.is_none() && self.fe.layout_preview.is_none();
        let hidden = self.pace.window_focused && !text_menu;
        if self.pointer_hidden == Some(hidden) {
            return;
        }
        let Some(w) = self.window.as_ref().or(self.intro.as_ref().map(|r| &r.window)) else { return };
        w.set_cursor_visible(!hidden);
        self.pointer_hidden = Some(hidden);
    }

    /// The pointer moved to `position` (the window's pixels).
    fn pointer_moved(&mut self, position: nfs_window::dpi::PhysicalPosition<f64>) {
        // in a race the pointer is in the HUD's own pixels: the window's logical point minus the
        // design screen's origin ([`Hud::origin`]); the front end keeps its letterboxed design space
        let race_hud = self.hud.is_some() && self.race.is_some();
        let scale = self.window.as_ref().map_or(1.0, |w| {
            let size = w.inner_size();
            // ENHANCEMENT E57: the HUD's pixels as it is drawn now
            self.hud_px_scale(super::touch::hud_scale(w) as f32, size.width, size.height) as f64
        });
        self.fe.pointer_px = Some(((position.x / scale) as f32, (position.y / scale) as f32));
        self.fe.cursor = if race_hud {
            let (ox, oy) = Hud::origin();
            Some(((position.x / scale) as f32 - ox, (position.y / scale) as f32 - oy))
        } else { self.window.as_ref().map(|w| {
            let size = w.inner_size();
            let (sw, sh) = (size.width.max(1) as f32, size.height.max(1) as f32);
            let (u, v) = (position.x as f32 / sw, position.y as f32 / sh);
            nfs_game::layout::design_unplace(sw / sh, u, v)
        }) };
        // the widgets' side of a pointer move: `fe_pointer_moved` (the pad's virtual pointer runs it too, D54)
        self.fe.pad_target = None;
        self.fe.pad_return = None;
        self.fe_pointer_moved();
    }
}

impl ApplicationHandler for App {
    fn resumed(&mut self, el: &ActiveEventLoop) {
        let event_loop = &LoopCtl::real(el);
        // the loop pumps SDL once for the window and the pads: the pads' events come through `sdl_event`
        self.gamepads.events_from_loop();
        // `self.window` stays `None` for as long as the intro plays (`resume_inner`'s intro branch
        // returns before setting it) — a second `resumed` (a suspend/resume platform's loop can send
        // more than one) during the movies would otherwise fall through to
        // `resume_inner`'s `None` arm and build a second window under the first's nose. Tooling
        // hardening only, not a game rule: the original has no such lifecycle to diverge from.
        if self.window.is_some() || self.intro.is_some() {
            return;
        }
        self.resume_inner(event_loop);
    }

    /// PLATFORM GLUE: the app leaves the screen (iOS; the desktops never suspend). The loop draws nothing until `foreground`.
    fn suspended(&mut self, _el: &ActiveEventLoop) {
        tracing::info!("the app leaves the screen (suspended)");
        self.touch_suspended();
    }

    /// PLATFORM GLUE: back on the screen (iOS)
    fn foreground(&mut self, _el: &ActiveEventLoop) {
        tracing::info!("the app is back on the screen (foreground)");
        self.touch_resumed();
    }

    /// The process ends inside a leave's wait: finish it here (the original's wait blocks, so nothing ends
    /// before it).
    fn exiting(&mut self, _event_loop: &ActiveEventLoop) {
        // PLATFORM GLUE: Cmd+Q, the Dock's Quit, a log-out — the host ends the program without a
        // window event; on the front end that is the quit, which saves (0x4D52EA, `fe_quit_save`).
        // A scripted run's own exits are tooling, not a quit: they save nothing.
        if !NO_FOCUS.load(std::sync::atomic::Ordering::Relaxed) && self.glue.autotest.is_none() {
            self.host_quit_save();
        }
        // PORT-DEVIATION D46: a photo-mode still still being written
        self.photo.finish_writers();
        while !self.net.leaving.is_empty() {
            self.net_leaving_step();
            std::thread::sleep(Duration::from_millis(2));
        }
    }

    /// The pads' SDL events (and any other that is not the window's), parked for `Gamepads::poll` at the frame.
    fn sdl_event(&mut self, _el: &ActiveEventLoop, event: &nfs_window::sdl3_sys::events::SDL_Event) {
        self.gamepads.feed(event);
    }

    fn device_event(&mut self, _el: &ActiveEventLoop, _id: DeviceId, event: DeviceEvent) {
        if let DeviceEvent::MouseMotion { delta } = event {
            self.input.mouse_motion(delta.0, delta.1);
        }
    }

    fn window_event(&mut self, el: &ActiveEventLoop, _id: WindowId, event: WindowEvent) {
        // TEST GLUE `NFS_PERF_LOG` (`perf_log.rs`): the redraw's numbers, recorded when this handler returns
        let _perf = crate::perf_log::Frame::begin(matches!(event, WindowEvent::RedrawRequested));
        if crate::perf_log::enabled() && matches!(event, WindowEvent::RedrawRequested) {
            let size = self.window.as_ref().or(self.intro.as_ref().map(|i| &i.window)).map_or((0, 0), |w| (w.inner_size().width, w.inner_size().height));
            crate::perf_log::note(if self.intro.is_some() { "intro" } else if self.race.is_some() { "race" } else { "menu" }, size);
        }
        // PLATFORM GLUE: the touch screen is the pad and the mouse (`touch.rs`), and the on-screen keyboard's Return puts it away
        if super::touch::enabled() {
            if let WindowEvent::Touch(t) = event {
                self.touch_event(el, _id, t);
                return;
            }
            if let WindowEvent::KeyboardInput { event: k } = &event
                && self.touch_keyboard_return(k)
            {
                let modal = self.touch_modal_text();
                self.touch.in_return = true;
                self.window_event(el, _id, event);
                self.touch.in_return = false;
                self.touch_return(modal);
                return;
            }
            if matches!(event, WindowEvent::RedrawRequested) {
                self.touch_frame(el, _id);
            }
        }
        // PORT-DEVIATION D76: nothing can be drawn any more: the run ends (saved as a quit does), `main` shows the reason
        if matches!(event, WindowEvent::RedrawRequested) && nfs_renderer::device_lost() {
            if !el.exiting() {
                self.host_quit_save();
                el.exit();
            }
            return;
        }
        let event_loop = &LoopCtl::real(el);
        self.net_leaving_step();
        if self.idle_movie_due && self.intro.is_none() {
            self.start_idle_movie();
        }
        if matches!(event, WindowEvent::RedrawRequested) {
            self.sync_gamma();
            // TEST GLUE `NFS_FULLSCREEN_TEST` (D67)
            self.fullscreen_test_step();
            self.start_watch_step();
        }
        if let WindowEvent::Occluded(o) = event {
            if o != self.pace.occluded {
                tracing::info!(occluded = o, "window occlusion changed (race frame cap 30 fps while hidden)");
            }
            self.pace.occluded = o;
        }
        if let WindowEvent::Focused(f) = event {
            self.pace.window_focused = f;
            if self.fullscreen_start_pending {
                tracing::info!(focused = f, "window focus (first after the start, D67)");
            }
            if f {
                self.start_when_focused();
            }
        }
        self.sync_system_pointer();
        // PORT-DEVIATION D67: Alt+Enter is the full-screen key everywhere (the movies, the menus, a race), and the window's
        // full screen however it changed is remembered
        if let WindowEvent::Fullscreen(on) = event {
            self.fullscreen_changed(on);
            return;
        }
        if let WindowEvent::KeyboardInput { event: k } = &event
            && self.fullscreen_key(k)
        {
            return;
        }
        if self.intro.is_some() {
            self.intro_event(event_loop, event);
            return;
        }
        // `FEApplication`'s event dispatch 0x4D2850 hands every front-end event to the callback list
        // `[fe+0xE0]` first (slot 3, 0x4D2868) — `FEMainScreen`'s is 0x510EA0, which stamps `[+0x290]`
        // with `TIMER_getTicks()` and lets the event go on (returns 0) — so the main screen's minute
        // (0x510210) counts from the last key, button or pointer move, not from the screen's entry
        // (REFERENCE-2026-10-02-SRVB.md §2)
        if matches!(event, WindowEvent::KeyboardInput { .. } | WindowEvent::MouseInput { .. } | WindowEvent::CursorMoved { .. })
            && self.fe.menu.is_some()
            && self.vehicle.is_none()
            && self.fe_list_is("ID_MAINSCREEN")
        {
            self.fe.main_music_stamp = self.fe_timer_ticks();
        }
        // PORT-DEVIATION D46: while photo mode is up the mouse (the wheel zooms, the right button looks) is its own
        if self.photo.active {
            match &event {
                WindowEvent::MouseInput { state, button, .. } if self.photo_mouse_button(*button, *state) => return,
                WindowEvent::MouseWheel { delta, .. } if self.photo_wheel(delta) => return,
                _ => {}
            }
        }
        match event {
            WindowEvent::CloseRequested => {
                // PLATFORM GLUE: the window's close button is the host's quit; on the front end it
                // saves as the original's only quit, `QUIT` → 0x4D56E0(0) → 0x4D52EA, does
                self.host_quit_save();
                event_loop.exit();
            }
            // Focus lost = the original's WM_ACTIVATE deactivation (0x53B050, registered for message 6 at 0x53AD66):
            // LOWORD(wParam) == 0 or HIWORD != 0 -> ShowCursor(1) (0x53B113) and memset(0x5DE028, 0, 0x80)
            // (0x53B119..0x53B125) = the key-down table forgets every key. Focus regained: the original
            // clears nothing (0x53B07F..0x53B0CC only re-hooks the Windows key); the port clears again there
            // because macOS (Cmd+Shift+5 overlay) can hand back a synthetic press for a key whose release was
            // swallowed — PORT-DEVIATION D17 (remainder, FOCUS-INPUT).
            WindowEvent::Focused(_) => {
                self.input.release_all();
                // PORT-DEVIATION D46: photo mode's own held keys too
                self.photo_release_keys();
            }
            WindowEvent::KeyboardInput { event, .. } => self.window_key(&event, event_loop),
            WindowEvent::Resized(size) => {
                tracing::info!(pixels = format!("{}x{}", size.width, size.height).as_str(), "window resized");
                if let Some(r) = self.renderer.as_mut() {
                    r.resize(size.width, size.height);
                }
                // a new mode: the dll's SetMode cells (`camera::set_mode`)
                nfs_game::camera::set_mode(size.width, size.height);
                // ENHANCEMENT E53 / E57: the HUD's scale follows the window (its size, the screen's scale factor)
                self.enh_refresh_fonts();
            }
            // The pointer, mapped back through `place`: the design area keeps 4:3 and is centred
            // in a wider window, so the inverse is `(u - x0) / fw * 640` across and `v * 480` down.
            WindowEvent::CursorMoved { position, .. } => self.pointer_moved(position),
            WindowEvent::CursorLeft { .. } => {
                self.fe.cursor = None;
                self.fe.pointer_px = None;
            }
            // `RE/notes/controls.md` §4.40: the pump stamps a `MouseButtonEvent` type **4** on the
            // press and **8** on the release (0x529806). The base's slot 5, 0x5258B0, fires the
            // widget's `"CLICKED"` message — the one reference to that string in the whole image —
            // and `NFS5.GOTOBUTTON` overrides only slot 9 (0x4C9470), where it plays sound 5 and
            // runs the screen transition: **a button navigates on the release, not the press**.
            WindowEvent::MouseInput { state, button: MouseButton::Left, .. } => {
                self.fe_left_button(event_loop, state == ElementState::Pressed);
            }
            WindowEvent::RedrawRequested if self.fe.menu.is_some() => self.fe_frame(event_loop),
            // the program is ending (a playback's end with no front end, `replay_exit_check`):
            // no more race frames
            WindowEvent::RedrawRequested if event_loop.exiting() => {}
            WindowEvent::RedrawRequested => self.race_frame(event_loop),
            _ => {}
        }
    }
}
