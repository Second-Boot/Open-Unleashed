//! A key of the window: who takes it, in the original's order (the binding row, the text fields, the front end, the race's dialogs).

use super::*;

impl App {
    /// A keyboard event of the window.
    pub(super) fn window_key(&mut self, event: &nfs_window::event::KeyEvent, event_loop: &LoopCtl) {
        // PORT-DEVIATION D63: the race panel's keys come first - photo mode's included, which would take them otherwise
        if self.panel_key_event(event) {
            return;
        }
        // PORT-DEVIATION D46: F11 / K enter photo mode (pause menu, replay), and every key is its own while it is up
        if self.photo_key_event(event) {
            return;
        }
        self.input.key_event(event);
        // ENHANCEMENT framework: `0` = every enhancement on <-> off, live (`App::enh_key`)
        if let nfs_window::keyboard::PhysicalKey::Code(code) = event.physical_key {
            self.enh_key(code, event.state == nfs_window::event::ElementState::Pressed, event.repeat);
        }
        // 0x4D2850: the callback list sees the key, then a screen or the background in
        // transition, or a busy room, drops it (`fe_input_swallowed`)
        if self.fe_input_swallowed() {
            if event.state == nfs_window::event::ElementState::Pressed {
                use nfs_window::keyboard::{Key, NamedKey};
                if matches!(event.logical_key.as_ref(), Key::Named(NamedKey::Escape)) {
                    self.fe_callback_key(0x1B);
                }
            }
            self.input.end_tick();
            return;
        }
        if self.binding_row_key(event) || self.text_field_key(event) {
            return;
        }
        // PLATFORM GLUE: text that came with no key press (an input method's commit, `nfs-window`'s text event) is
        // only the text fields' above; a key press carries its own text
        if event.physical_key == nfs_window::keyboard::PhysicalKey::Unidentified {
            return;
        }
        if self.fe_window_key(event, event_loop) {
            return;
        }
        // the interface bits read on the press (pause, the orbit's steps, the HUD, the sound)
        self.race_interface_keys(event_loop);
        // The playback speeds (replay.md §7 commands 4…7), the replay's pause (3) and quit
        // (1 / 2) have no key: `RaceFrame`'s action switch (table 0x415D9C) takes its
        // action from 0x425EF0, the top HUD dialog's answer — the replay bar's cells, by
        // the pointer (`replay_bar_apply_press`). *(Corrected 2026-09-26: the port put the four
        // speeds on the digits 1…4; 1 and 2 are `I_CYCLEHUD` / `I_CYCLEMAP`.)*
        // `HPauseMenu` 0x42A440: continue (0x46BC) answers 2 and closes it, race again (0x46BD)
        // answers 3 — command 3, the in-place restart 0x415721 — and quit (0x46BE) answers
        // 0x1A, the "Are you sure you want to exit?" question (0x46FB); its yes sets
        // `[0x657E34] = 1` (aborted, 0x426182) and issues command 4, the exit
        self.race_dialog_key(event, event_loop);
    }

    /// The controls screen's row that waits for a key.
    fn binding_row_key(&mut self, event: &nfs_window::event::KeyEvent) -> bool {
        // **A binding row waiting for a control takes every key** — its slot 4, 0x51C610,
        // answers true whatever it does, so nothing else on the screen sees the key (not
        // even Esc). It takes one only when exactly **one** key is down (the walk of the
        // key-down table 0x5DE028 at 0x51C623), and 0x51D0A0 then drops any key 0x51C050
        // cannot name — the row keeps waiting. A named key becomes `{3, 0, scancode, 0, 0,
        // code}`, is committed as `Bindings::assign` describes, and focus goes (0x51C65C).
        // `CameraView` and `LookBehind` are `I_*` bindings this port does not read, so
        // their rows only let focus go.
        if event.state == nfs_window::event::ElementState::Pressed
            && let Some((i, acc)) = self.fe.layout_preview.as_ref().and_then(|l| l.focused_binding_row())
        {
            if let nfs_window::keyboard::PhysicalKey::Code(k) = event.physical_key
                && let Some(sc) = nfs_input::scancode(k)
                && self.input.keys_down_count() == 1
            {
                let code = nfs_input::bindings::display_code(sc);
                let (name, arc) = nfs_game::keyname::key_name(code, &self.fe.strings);
                if !name.is_empty() || arc.is_some() {
                    if let Some(id) = accessors::controller_action(&acc).and_then(nfs_input::binding_id) {
                        let b = nfs_input::bindings::Binding { kind: 3, device: 0, index: sc as u32, dir: 0, pov: 0, key: code };
                        self.input.bindings.assign(id, b);
                        tracing::info!(row = %acc, scancode = sc, "control rebound");
                    }
                    if let Some(l) = self.fe.layout_preview.as_mut() {
                        l.release_focus(i);
                    }
                }
            }
            return true;
        }
        false
    }

    /// The fields that take typed characters: the replay's name, a dialog's field, the screen's input box.
    fn text_field_key(&mut self, event: &nfs_window::event::KeyEvent) -> bool {
        // **`HReplaySave`'s field takes the typed characters** (0x42E375 → 0x435630, the
        // window's `WM_CHAR` queue) — only while it is the dialog up
        if event.state == nfs_window::event::ElementState::Pressed
            && self.replay_save.up
            && !self.replay_save.overwrite
            && !self.paused
        {
            use nfs_window::keyboard::{Key, NamedKey};
            let took = match event.logical_key.as_ref() {
                Key::Named(NamedKey::Backspace) => self.replay_save.type_char('\u{8}'),
                Key::Named(NamedKey::Space) => self.replay_save.type_char(' '),
                Key::Character(t) => t.chars().fold(false, |a, c| self.replay_save.type_char(c) || a),
                _ => false,
            };
            if took {
                return true;
            }
        }
        // **An input dialog's field takes the keyboard first** (its key handler 0x514C60)
        if event.state == nfs_window::event::ElementState::Pressed
            && let Some((d, _)) = self.fe.dialog.as_mut()
            && d.up
            && d.field.is_some()
        {
            use nfs_window::keyboard::{Key, NamedKey};
            let sound = match event.logical_key.as_ref() {
                Key::Named(NamedKey::Enter) => d.enter(),
                Key::Named(NamedKey::Backspace) => d.backspace(),
                Key::Named(NamedKey::Space) => d.type_char(' '),
                Key::Character(t) => t.chars().next().and_then(|c| d.type_char(c)),
                _ => None,
            };
            if let Some(s) = sound {
                self.fe_sound(s as usize);
                return true;
            }
        }
        // **A focused input box swallows the keyboard.** 0x4CCC20 is slot 4 of the three
        // input classes, and it returns *true* for every key it takes, which is what stops
        // the screen's own arrows and Enter from seeing it. Return commits, backspace
        // erases, and everything printable but `'%'` goes in — the filter itself lives in
        // `LayoutScreen::type_char`, beside the addresses it came from.
        if event.state == nfs_window::event::ElementState::Pressed
            && let Some(i) = self.fe.layout_preview.as_ref().and_then(|l| l.focused_input())
        {
            use nfs_window::keyboard::{Key, NamedKey};
            let mut took = false;
            match event.logical_key.as_ref() {
                // the chat box's own Return, 0x4C3310 (`netplay::NetPlay::say`)
                Key::Named(NamedKey::Enter)
                    if let Some(text) = self.fe.layout_preview.as_mut().and_then(|l| l.take_chat(i)) =>
                {
                    let empty = self.fe.strings.get(287).unwrap_or_default().to_string();
                    if let Some(n) = self.net.session.as_mut() {
                        n.say(&text, &empty);
                    }
                    took = true;
                }
                // `NFS5.CHARVECTACCESSORINPUTBOX`'s own Return, slot 4 **0x4C2120** (in
                // place of 0x4CCC20): a non-empty string goes into the list accessor at
                // row 0 (0x4B8B70 with 0, the list's front) and the list selects row 0
                // (slot 0x2C(0), 0x4C21B8); then `data.callback` when there is one
                // (0x50D6D0 — empty on both shipped boxes), else the string's commit
                // (slot 0x0C); focus off (0x4C7DA0), the update, and **no sound**. The
                // port's `Comms.IPList` is the lobby's own list, whose row 0 is the typed
                // address — so the address becomes `Comms.IP` and the selection 0.
                Key::Named(NamedKey::Enter)
                    if self.fe.layout_preview.as_ref().and_then(|l| l.class_of(i)).as_deref() == Some("NFS5.CHARVECTACCESSORINPUTBOX") =>
                {
                    self.fe_charvect_return(i);
                    return true;
                }
                Key::Named(NamedKey::Enter) => {
                    if let Some(l) = self.fe.layout_preview.as_mut()
                        && let Some((name, text)) = l.commit_input(i)
                    {
                        tracing::info!(accessor = %name, value = %text, "input box committed");
                        took = true;
                    }
                }
                Key::Named(NamedKey::Backspace) => {
                    took = self.fe.layout_preview.as_mut().is_some_and(|l| l.backspace(i));
                }
                Key::Character(t) => {
                    if let Some(c) = t.chars().next() {
                        took = self.fe_input_key(i, c);
                    }
                }
                Key::Named(NamedKey::Space) => {
                    took = self.fe.layout_preview.as_mut().is_some_and(|l| l.type_char(i, ' '));
                }
                _ => {}
            }
            // Every accepted path in 0x4CCC20 ends at `0x4AADB0(9)`.
            if took {
                self.fe_sound(9);
                // the name field's text gates `ID_CREATEPLAYEROKBUTTON`
                self.bind_player_buttons();
                return true;
            }
        }
        false
    }

    /// The front end's keys.
    fn fe_window_key(&mut self, event: &nfs_window::event::KeyEvent, event_loop: &LoopCtl) -> bool {
        // **The front end's ESC and `b`.** The key code is the character (§4.166): the
        // callback list's slot 4 sees it first — `careerfirst`'s 0x506170 and the
        // end-of-era show's 0x500770 take 0x1B (the movie circle's tick 0x4CD410 then sees
        // ESC down and opens `tournament`; the show's tick goes back) — and what nothing
        // took reaches the manager's 0x4D2970 (`fe_manager_key`).
        if self.fe.layout_preview.is_some() && self.fe.dialog.is_none() && event.state == nfs_window::event::ElementState::Pressed {
            use nfs_window::keyboard::{Key, NamedKey};
            let code = match event.logical_key.as_ref() {
                Key::Named(NamedKey::Escape) => Some(0x1Bu8),
                Key::Character("b") => Some(0x62),
                _ => None,
            };
            if let Some(code) = code {
                self.fe_key_code(code, event_loop);
                self.input.end_tick();
                return true;
            }
        }
        // PORT-DEVIATION D10 (PORT-DEVIATIONS.md) [the FE key slot 0x4D2970 knows ESC, `b`, `=` alone]: arrows / Enter drive the menus
        if self.fe.menu.is_some() && event.state == nfs_window::event::ElementState::Pressed {
            use nfs_window::keyboard::{KeyCode, PhysicalKey};
            let key = match event.physical_key {
                PhysicalKey::Code(KeyCode::ArrowUp) => Some(MenuKey::Up),
                PhysicalKey::Code(KeyCode::ArrowDown) => Some(MenuKey::Down),
                PhysicalKey::Code(KeyCode::ArrowLeft) => Some(MenuKey::Left),
                PhysicalKey::Code(KeyCode::ArrowRight) => Some(MenuKey::Right),
                PhysicalKey::Code(KeyCode::Enter) => Some(MenuKey::Enter),
                // the text menu's own back; on a layout screen the original's backspace (8)
                // is only an input box's (0x4CCC20) — the back key is `b`, above
                PhysicalKey::Code(KeyCode::Backspace) if self.fe.layout_preview.is_none() => Some(MenuKey::Back),
                _ => None,
            };
            if let Some(k) = key {
                self.menu_key(k, event_loop);
            }
            self.input.end_tick();
            return true;
        }
        false
    }

    /// The keys of the race's dialogs: the pause menu, the failed mission's summary, the pages.
    fn race_dialog_key(&mut self, event: &nfs_window::event::KeyEvent, event_loop: &LoopCtl) {
        // PORT-DEVIATION D10 (PORT-DEVIATIONS.md) [HButtonVisual picks by the cursor only, 0x41B3BA…0x41B3CE]: the arrows and Enter pick and answer the pause menu's buttons
        if self.paused && event.state == nfs_window::event::ElementState::Pressed {
            use nfs_window::keyboard::{KeyCode, PhysicalKey};
            let key = match event.physical_key {
                PhysicalKey::Code(KeyCode::ArrowUp | KeyCode::ArrowLeft) => Some(MenuKey::Up),
                PhysicalKey::Code(KeyCode::ArrowDown | KeyCode::ArrowRight) => Some(MenuKey::Down),
                PhysicalKey::Code(KeyCode::Enter) => Some(MenuKey::Enter),
                _ => None,
            };
            if let Some(k) = key {
                self.pause_menu_key(k, event_loop);
            }
            self.input.end_tick();
            return;
        }
        // `HMissionSummary`'s input slot 0x429390: a click on its "race again" button answers
        // event 3 — the pause menu's restart — but **only when the mission failed**
        // (`[0x657834] == 0`, 0x4293BB); otherwise it falls through to the billboard's Space.
        // The click is `hud_click`; Enter does the same here, a key of this port's
        // (PORT-DEVIATION D10 (PORT-DEVIATIONS.md) [0x429390, 0x4293BB], as the pause menu's keys are)
        if event.state == nfs_window::event::ElementState::Pressed
            && event.physical_key
                == nfs_window::keyboard::PhysicalKey::Code(nfs_window::keyboard::KeyCode::Enter)
            && self.results.is_some()
            && self.result_pages().get(self.hud_state.pages.page as usize) == Some(&ResultPage::MissionSummary)
            && self.mission_result.is_some_and(|(passed, _)| !passed)
        {
            self.restart_race(event_loop);
            self.input.end_tick();
            return;
        }
        // Space answers the HUD's dialogs (the billboard's slot 0x42A3D0): `race_accept`
        if event.state == nfs_window::event::ElementState::Pressed
            && event.physical_key == nfs_window::keyboard::PhysicalKey::Code(nfs_window::keyboard::KeyCode::Space)
            && self.race_accept()
        {
            self.input.end_tick();
        }
    }
}
