//! A frame of the front end: the pad's keys, the dialogs' answers, the draw.

use super::*;

impl App {
    /// A redraw while the front end is up.
    pub(super) fn fe_frame(&mut self, event_loop: &LoopCtl) {
        // gamepad: d-pad / left stick moves, A (cross) selects, B backs — PORT-DEVIATION D10
        // (PORT-DEVIATIONS.md) [the FE reads no pad, event pump 0x529700]
        self.gamepads.poll(&mut self.input);
        if self.gamepads.take_pad_hotplug() {
            self.pad_layout_if_untouched();
        }
        if nfs_game::config::cfg().nfs_ff_test.is_set() {
            self.gamepads.rumble_test_tick();
        }
        let (mut keys, repeats) = self.fe_pad_keys();
        self.input.end_tick();
        // the pad's keys are the port's own; they go the way 0x4D2850 sends keys — and
        // not while a binding row listens (0x51C4E0): the button is the row's capture
        if self.fe_input_swallowed() || self.fe.binding_base.is_some() {
            keys.clear();
        }
        // PAD-HANG2: a frame that ends early asks for the next one itself. The frames run as a
        // chain (each `draw_frame` asks for the next redraw), and this redraw has used up the
        // last one: a race started by the pad's A here (`menu_key` → `start_from_layout`) never
        // drew a frame — the window stood on the loading screen with the loop idling —
        // where the keyboard's Enter, handled on its own event, leaves the pending redraw alone
        let next_frame = |app: &Self| {
            if let Some(w) = &app.window {
                w.request_redraw();
            }
        };
        for k in keys {
            self.menu_key(k, event_loop);
            if self.fe.menu.is_none() {
                next_frame(self);
                return;
            }
        }
        if !self.fe_input_swallowed() && self.fe.binding_base.is_none() {
            for k in repeats {
                if self.pad_repeat_ok(k) {
                    self.pad_repeat_key(k, event_loop);
                }
            }
        }
        // the dialog's tick (0x512980 and the kind's own), its answer, and the covering
        // the manager keeps while it is up (0x4D2000 on the raise, 0x4D1E70 on the dismiss)
        if self.fe_dialog_answer(event_loop) {
            next_frame(self);
            return;
        }
        // the end-of-era show's tick (0x4FF180): back one screen when it is over
        if self.fe.layout_preview.as_ref().is_some_and(|l| l.end_of_era_leave()) {
            self.fe_back(0, event_loop);
            next_frame(self);
            return;
        }
        // the front end draws from `rebuild_scene` like everything else, so it keeps
        // animating between key presses
        self.pace_frame();
        let now = Instant::now();
        self.frame_dt = (now - self.pace.last_frame).as_secs_f32();
        self.pace.last_frame = now;
        self.draw_frame();
        // a comm-state notice's back (0x509550, states 9…12)
        self.net_notice_back(event_loop);
        if std::mem::take(&mut self.net.start_due) && self.net_playgame() {
            self.fe_net_launch(event_loop);
        }
    }

    /// The pad's keys of this frame, and those a held control repeats.
    fn fe_pad_keys(&self) -> (Vec<MenuKey>, Vec<MenuKey>) {
        // the pad's keys are a standard pad's d-pad / left stick, A and B, whatever the
        // bindings (`nfs_input::MenuNav`; PAD-MODERN, D44: they used to be the in-race
        // fixed map's actions, so a bound trigger or button also moved the menu). The
        // pad's back is the text menu's alone. **The original's front end reads no
        // pad** (`controls.md` §4.169.5): its event pump 0x529700 builds key events
        // (type 2) only from the window's keyboard ring — the two message handlers
        // 0x53B3D0 / 0x53B450 → 0x53A9E0 → 0x53AB00 → 0x55FF60 — plus the mouse and the
        // timers, so the `b` of 0x4D2970 comes from the keyboard only and no pad button
        // goes back on a layout screen. (The pad's other keys are the port's own on both.)
        let text_menu = self.fe.layout_preview.is_none();
        // PORT-DEVIATION D54 (the layout screens' pad scheme, `pad/menu.rs`): B backs, Y is the bottom
        // bar's options, Start its race, View the exit question, LB / RB the tabs. The text menu keeps
        // D10's d-pad, A and B; X is nobody's here
        let keys = self.input.pad_menu.iter().filter_map(|&k| MenuKey::from_pad(k, text_menu)).collect();
        // PAD-SLIDERS / ISS8-REPEAT (D54): a held direction, shoulder, trigger or right stick repeats (`pad_repeat_ok` says
        // where); the keyboard's arrows have their own repeat, the system's (they reach `menu_key` on every key event)
        let repeats = if text_menu {
            Vec::new()
        } else {
            self.input.pad_menu_repeat.iter().filter_map(|&k| MenuKey::from_pad(k, false)).filter(|k| k.repeats()).collect()
        };
        (keys, repeats)
    }
}
