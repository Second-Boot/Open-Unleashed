//! A frame of the race: the pad, the pause, the game ticks the frame's time covers, the draw.

use super::*;

impl App {
    /// A redraw in a race.
    pub(super) fn race_frame(&mut self, event_loop: &LoopCtl) {
        self.gamepads.poll(&mut self.input);
        if self.gamepads.take_pad_hotplug() {
            self.pad_layout_if_untouched();
        }
        // PAD-HANG: a force-feedback device connected after the race armed (a Bluetooth
        // pad's discovery ends after the arm, or the player switches one on) is armed now
        if self.gamepads.take_ff_hotplug() && super::super::force_feedback::ff_rearm_wanted(self.vehicle.is_some(), self.ff.as_ref(), self.gamepads.haptic_armed(), self.gamepads.haptic_device().is_some()) {
            self.ff_arm();
        }
        if self.race_pad_keys(event_loop) {
            return;
        }
        if nfs_game::config::cfg().nfs_ff_test.is_set() {
            self.gamepads.rumble_test_tick();
        }
        self.pace_frame();
        let now = Instant::now();
        self.frame_dt = (now - self.pace.last_frame).as_secs_f32();
        // the replay pause freezes the frame as the pause menu does: `[0x606A98]` makes
        // `RaceFrame` render only (0x415C69) and pauses the audio (0x4AB150 / 0x4AB200,
        // 0x41581A…0x415849)
        // diagnostic `NFS_HUD_KEYS=tick:pause`: the pause menu's continue after 64 pause ticks
        // (or, `tick:pauserestart`, its restart instead — `replay.md` §18.12)
        if self.hud_state.scripted_hud.pause && self.pause_ticks >= 64.0 {
            self.end_scripted_pause(event_loop);
        }
        let halted = self.paused || self.replay.frozen;
        if !self.paused {
            self.pause_offset += self.pause_ticks;
        }
        self.pause_ticks = if self.paused { self.pause_ticks + self.frame_dt as f64 * TICKS_PER_SEC_F64 } else { 0.0 };
        // **The race pause 0x4AB150** (0x4151C8, 0x41554B, 0x415A2C: the pause menu; 0x415830:
        // the replay's freeze), skipped with `[0x657C94]`: the speech phrase's voices and the
        // voice table to volume 0 (0x4AF900(0, 0), 0x4AB16A…0x4AB18A) — they run on silent —
        // (0x4AF900's hard stop of `0x656AE8` / `0x656AEC` finds nothing: they are the radio
        // static under a phrase, `kStatic` 161…164 by 0x4AF7C0, started only for a speech
        // entry whose `+0x1F` is above 0 (0x4B0BEA) — and no request ever sets it, so the
        // port has nothing to stop there)
        // `MusicStop(0)` 0x4AE3C0, the tunnel reverb's buses to 0 (0x4AB193…0x4AB1B3), the
        // player's engine layers and start / stop samples hard-stopped (0x4AD510), and the live
        // levels from the registry (0x4AB1BF…0x4AB1F1). Nothing runs the audio update while
        // paused (`RaceFrame` renders only), but the library's service does: a released voice
        // ramps out. **The resume 0x4AB200** (0x415701, 0x41583E): the music at its level and
        // `MusicPlay(NULL, 0)` — a fresh pick — and the registry from the live levels; the
        // loops, the AI engines, the ambience and the player's engine come back with the next
        // audio update's `setVolume`s and starts; a one-shot, the phrase and a held horn stay
        // silent to their end. Before the pause menu's own sound 4 (0x41ADD0), as 0x4AB150
        // runs before the menu opens. *(Until 2026-09-27 the port held the whole mix at 0 —
        // the one-shots and the phrase then came back — and the pause key hard-stopped the
        // SFX loops.)*
        self.sync_audio_pause();
        self.billboard_key_frame();
        self.pace.accumulator += now - self.pace.last_frame;
        self.pace.last_frame = now;
        if self.pace.accumulator > Duration::from_millis(250) {
            self.pace.accumulator = Duration::from_millis(250);
        }
        if halted {
            self.pace.accumulator = Duration::ZERO;
            self.ff_stop_all();
        }
        self.race_ticks(now, halted, event_loop);
        if self.race_frame_epilogue(event_loop) {
            return;
        }
        self.draw_frame();
    }

    /// The pad's keys for the pause menu, the interface and the dialogs; `true` when an answer ended the frame.
    fn race_pad_keys(&mut self, event_loop: &LoopCtl) -> bool {
        // PAD-HANG: a pad-bound interface control (Start on the pause row under D44's
        // layout) is read here, once a frame — the keyboard's run on its key events. On the
        // pause menu the pad's d-pad / left stick and A pick and answer as the arrows and
        // Enter do (D10); a key that answered starts the next frame afresh, as the
        // keyboard's handler returns
        if self.vehicle.is_some() {
            // PORT-DEVIATION D46: photo mode reads the pad itself (A shoots, B leaves): its menu keys never reach
            // the pause menu hidden under it
            if self.photo.active {
                self.input.pad_menu.clear();
            }
            if self.paused && !self.input.pad_menu.is_empty() {
                for k in std::mem::take(&mut self.input.pad_menu) {
                    // B: the question's "no" / the menu's "continue" (PAD-END2, D10)
                    let Some(key) = MenuKey::from_pad(k, true) else { continue };
                    self.pause_menu_key(key, event_loop);
                    if !self.paused || self.vehicle.is_none() {
                        break;
                    }
                }
                if !self.paused || self.vehicle.is_none() {
                    if let Some(w) = &self.window {
                        w.request_redraw();
                    }
                    return true;
                }
            }
            self.race_interface_keys(event_loop);
        }
        // PAD-END: A answers the HUD's dialogs as Space does (after the interface keys,
        // as the keyboard's handler orders them); the frame ends on an answer
        if self.pad_race_accept(event_loop) {
            if let Some(w) = &self.window {
                w.request_redraw();
            }
            return true;
        }
        false
    }

    /// The game ticks this frame runs: the accumulated time's, or the network clock's.
    fn race_ticks(&mut self, now: Instant, halted: bool, event_loop: &LoopCtl) {
        // **An input-exchange race's frame driver** (0x415455…0x415495, 0x415BD4): the ticks that
        // run are the ones the frames received and the host-synchronised clock allow, not the
        // local time's
        // the HUD tick's `HInfo` (0x425E0B): the network notices, once a frame
        self.net_race_notice();
        let exchange = self.net.session.as_ref().is_some_and(|n| n.clocked());
        if exchange && halted {
            let _ = self.net_exchange_gate();
        }
        let mut ran = 0;
        while if exchange { !halted && ran < 16 && self.net_exchange_gate() } else { self.pace.accumulator >= GAME_TICK } {
            ran += 1;
            // a scripted pause (`NFS_HUD_KEYS`) taken inside a tick ends the frame's ticks,
            // as the pause key between two frames does
            if self.hud_state.scripted_hud.pause {
                self.pace.accumulator = Duration::ZERO;
                break;
            }
            if exchange {
                self.exchange_tick_at = Instant::now();
            } else {
                self.pace.accumulator -= GAME_TICK;
            }
            // replay.md §5.1: playback speed is tick *decimation* inside the catch-up
            // loop — never a `dt` scale. Every iteration still renders.
            let n = match &self.replay.stream {
                Some(r) if r.mode == nfs_game::replay::Mode::Playing => {
                    self.replay.speed.ticks_at(self.replay.loop_count)
                }
                _ => 1,
            };
            self.replay.loop_count += 1;
            // TEST GLUE `NFS_TEST_IDLE=<tick>`: from that game tick on the self-driving window race lets go of the throttle
            // and holds the handbrake (the car comes to a stand where it is)
            let idle_from = nfs_game::config::cfg().nfs_test_idle.as_str().and_then(|v| v.trim().parse::<u64>().ok());
            for _ in 0..n {
                // **TEST GLUE** (not in the original): `--follow` without `--autotest` drives a windowed race itself (the scripted
                // pursuit steers, the throttle is held), so a live frame-time measurement has a moving car
                if self.follow_road && self.glue.autotest.is_none() {
                    if idle_from.is_some_and(|t| self.tick >= t) {
                        self.input.release(Action::Throttle);
                        self.input.press(Action::Handbrake);
                    } else {
                        self.input.press(Action::Throttle);
                    }
                }
                self.simulate();
                // race over ends `RaceFrame` (0x415D17) and the session loop restarts
                // the race as its replay
                if self.start_auto_replay_if_due(event_loop) {
                    break;
                }
            }
        }
        if exchange {
            // the render's interpolation runs on the time since the last tick
            self.pace.accumulator = now.saturating_duration_since(self.exchange_tick_at).min(GAME_TICK);
        }
    }
}
