//! Keyboard, gamepad and mouse input: the menu and layout keys and the front end's mouse handling.

use crate::*;

mod callbacks;
mod mouse;

impl App {
    /// Menu navigation shared by the keyboard and the gamepad.
    /// The keyboard's and the gamepad's menu keys go to the layout screen on show
    /// ([`Self::layout_key`]), else to the developer text menu ([`Self::text_menu_key`]).
    pub(crate) fn menu_key(&mut self, key: MenuKey, event_loop: &LoopCtl) {
        // `--layout` browse mode: the screens navigate each other through their own `destination` fields
        if self.fe.layout_preview.is_some() {
            self.layout_key(key, event_loop);
            return;
        }
        self.text_menu_key(key, event_loop);
    }

    /// Navigate the previewed front-end screen: the buttons carry the name of the screen they lead to.
    pub(crate) fn layout_key(&mut self, key: MenuKey, event_loop: &LoopCtl) {
        // PORT-DEVIATION D54: the arrows, the pad and a pointer-placed Enter run on the virtual pointer
        // (`pad/menu.rs`); what it leaves is the older Enter on `layout_sel`, which the mouse's release uses
        if self.pad_menu_key(key, event_loop) {
            return;
        }
        self.layout_key_sel(key, event_loop);
    }

    /// [`Self::layout_key`] on `layout_sel`, past the pointer's and the sliding screen's turn.
    pub(crate) fn layout_key_sel(&mut self, key: MenuKey, event_loop: &LoopCtl) {
        let Some(l) = self.fe.layout_preview.as_ref() else {
            return;
        };
        let controls = l.controls();
        if controls.is_empty() {
            if key == MenuKey::Back {
                self.fe_back(0, event_loop);
            }
            return;
        }
        let sel = self.fe.layout_sel.min(controls.len() - 1);
        match key {
            // the arrows and the pad's keys never get here: `pad_menu_key` took them (D54)
            MenuKey::Up | MenuKey::Down | MenuKey::Play | MenuKey::Options | MenuKey::Quit | MenuKey::TabPrev | MenuKey::TabNext | MenuKey::PageUp | MenuKey::PageDown | MenuKey::ScrollUp | MenuKey::ScrollDown => {}
            // A key reaches **no combo** (`controls.md` §4.171.8, CONFIRMED). A key is a type-2
            // event; 0x5289B0 hands it to the capture or the widget under the pointer, whose
            // slot 3 0x525F80 sends type 2 to slot 4, and `FeComboBox`'s (0x5B5C24 + 0x10) and
            // `NFS5.ColorBox`'s (0x5B5BA8 + 0x10) slot 4 is 0x4D1B40 (`xor al, al; ret 4`); the
            // front end's own slot 4 0x4D2970 knows ESC, `b` and `=` alone, and no pad reaches the
            // front end (§4.169.5). The wrapping pair 0x4BC660 / 0x4BC690 is reached by the
            // caption-strip release (slot 21 only, `combo_strip_release`) and by
            // `NFS5.AccessorIterator`'s two buttons (0x4BCE00, no shipped widget). The port's
            // earlier Left / Right stepping of a combo through `set_accessor(∓1)` was its own
            // invention and is **removed** (NH, 2026-10-02): a combo ignores both keys.
            //
            // **And no other class steps its accessor by a key either** (NM, read 2026-09-30,
            // `controls.md` §4.171.8): the slot 4 (vtable `+0x10`) of every accessor-bearing class in the
            // shipped layouts is 0x4D1B40, the same `xor al, al; ret 4` — `NFS5.AccessorWatch`,
            // `WORDWRAPACCESSORWATCH`, `CARSETTINGBUTTON`, `CarSettingSlider`, `GouraudIndicatorBar`,
            // `ListBox`, `CarLogo`, `3DCAR`, `CHATDISPLAYBOX`, `CHRONICLESLIDER` — except the four that
            // take **characters**: `NFS5.INPUTBOX` / `CHARVECTACCESSORINPUTBOX` (0x4CCC20, 0x4C2120,
            // 0x525A90), `CHATINPUTBOX` (0x4C3310: Enter, else 0x4CCC20) and `CONTROLLERSETUP`
            // (0x51C610: the pressed key becomes the binding). None of them reads a Left / Right as a
            // step. So the two arrows do nothing on a layout screen; the accessors move through the
            // widgets' own mouse slots (`combo_strip_release`, the drop-down, the list's rows, the sliders'
            // drags) and the front end's key slot 4 0x4D2970 knows ESC, `b` and `=` alone.
            MenuKey::Left | MenuKey::Right => {}
            MenuKey::Enter => {
                let c = controls[sel].clone();
                if self.layout_comms_button(&c, event_loop)
                    || self.layout_garage_button(&c)
                    || self.layout_game_type_button(&c)
                    || self.layout_screen_button(&c, event_loop)
                    || self.layout_market_button(&c)
                    || self.layout_start_button(&c, event_loop)
                {
                    return;
                }
                let Some(dest) = c.destination else { return };
                // **`data.offset` is what the button does to the screen stack.** Its slot 9 hands
                // the attribute's int to `0x4D2100(destination, offset, 1)` (0x4C94BD…0x4C94CF),
                // and that function branches on it three ways over the vector at `[mgr+0xD8]`:
                //
                // * **> 0** — a new **layer** is made and appended (0x4D21A5…0x4D2229), so the
                //   screen it was clicked on stays underneath, covered;
                // * **0** — the top layer's screen becomes `destination`
                //   (0x4D235F → `0x4D5DF0(end[-1], …)`), and the depth does not change;
                // * **< 0** — only when the vector holds **at least two** layers (0x4D22DD), the
                //   top one is closed through its slot 31 (0x4D22FC) and the one under it takes
                //   `destination` (`0x4D5DF0(end[-2], …)`); with one layer it is the 0 arm.
                //
                // Every arm passes the button's 1, so 0x4D5DF0 records `destination` in that
                // layer's history (0x4D5E48), which the back 0x4D5FB0 walks (§4.166,
                // `nfs_game::layout::nav`). Of the 153 shipped `NFS5.GOTOBUTTON`s, 109 are the
                // 0 arm (the key absent or 0), 25 push a layer and 19 close one.
                self.fe_open(&dest, c.offset, true);
                // `selectname.lay`'s `CREATEPLAYERENTER` (0x510780, `FEMainScreen` slot 0xE4) runs
                // before this `destination=createplayer`: the global `UserList.NameInput`'s clear
                // (`vt[0x44]`, 0x4BC9C0) and `[0x5D8F2C] = 8` (0x4CF790), so the new screen opens
                // with none of its eight pictures (`ournumber` 0…7) chosen. This port's name buffer
                // belongs to the box on the opened screen, so the clear lands there. §4.161, §4.162.
                if c.callback.as_deref() == Some("CREATEPLAYERENTER") {
                    self.fe.driver_picture = nfs_game::save::DEFAULT_PICTURE as i32;
                    if let Some(l) = self.fe.layout_preview.as_mut() {
                        l.clear_input("UserList.NameInput");
                        l.driver_picture = self.fe.driver_picture;
                    }
                }
            }
            // 0x4D23F0(0)
            MenuKey::Back => self.fe_back(0, event_loop),
        }
    }

    /// A key the screen's widgets did not take: the callback list's slot 4 first (`careerfirst`'s
    /// 0x506170 and the end-of-era show's 0x500770 take 0x1B — the movie circle's tick 0x4CD410
    /// then sees ESC down and opens `tournament`; the show's tick goes back), then 0x4D2970.
    pub(crate) fn fe_key_code(&mut self, code: u8, event_loop: &LoopCtl) {
        if !self.fe_callback_key(code) {
            self.fe_manager_key(code, event_loop);
        }
    }

    /// The callback list's slot 4 — `[fe+0xE0]`, which 0x4D2850 hands every event **first**
    /// (0x4D285B…0x4D286B), before any transition test. Whether it took the key.
    pub(crate) fn fe_callback_key(&mut self, code: u8) -> bool {
        if code == 0x1B && self.fe.layout_name.as_deref() == Some("careerfirst") {
            self.fe_open("tournament", 0, true);
            true
        } else {
            // taken; the show's tick leaves (`end_of_era_leave`)
            code == 0x1B && self.fe.layout_preview.as_ref().is_some_and(|l| l.end_of_era_key(0x1B))
        }
    }

    /// **0x4D2850**, `FEApplication`'s slot 3 — the front end's input dispatch, which every event
    /// the pump drains reaches (key 2, button 4 / 8, move 7; §4.40). After the callback list
    /// `[fe+0xE0]` has seen it, it answers 0 — the event is **dropped** — while
    ///
    /// * the background screen `[fe+0xE4]` is in transition (0x4D2877: 0x4E0DE0, state 1 or 3),
    /// * the room `[fe+0xE8]` is busy (0x4D2892: 0x4E7850, `[room+0x264]` — the dealership's
    ///   car slide, 0x4E961F / 0x4E93FF, and the track room's wall turn, 0x4EAB0E / 0x4EAC66),
    /// * or the top layer's screen `[[fe+0xD8].back()]` is in transition (0x4D28CA, 0x4E0DE0).
    ///
    /// Only then does a dialog take it (0x512170 → 0x512120), then the bottom bar `[fe+0xDC]`
    /// (unless the callback list took it), the top layer's screen, the background and the
    /// manager's own keys 0x525F80 → slot 4 0x4D2970. So keys, clicks and the widgets' hover all
    /// stop while a screen slides; the pointer itself does not — the cursor draw reads the
    /// device (0x4D32DB). `RE/notes/controls.md` §4.171.
    pub(crate) fn fe_input_swallowed(&self) -> bool {
        let Some(l) = self.fe.layout_preview.as_ref() else { return false };
        let room_busy = self.fe.room_obj.is_some()
            && (self.fe.dealer_row.is_some_and(|r| r.busy) || self.fe.track_room.as_ref().is_some_and(|t| t.busy));
        l.in_transition() || room_busy
    }

    /// **0x4D2970**, the front end's own keys once nothing on the screen took them (the key code
    /// is the character, `controls.md` §4.166): `0x1B` (ESC) presses `ID_EXITBUTTON`'s callback,
    /// slot 0xBC — `QUIT`, 0x50CC10: the exit dialog — unless that button is disabled; `0x62`
    /// (`b`) goes back through slot 0xB4 when `ID_BACKBUTTON` is not disabled, the back lock
    /// `[+0x17C]` is clear and 0x4D6320's layer test passes (0x4D29FD…0x4D2A55). Returns whether
    /// the key was taken.
    pub(crate) fn fe_manager_key(&mut self, code: u8, event_loop: &LoopCtl) -> bool {
        let button_enabled = |b: &Option<nfs_game::layout::LayoutScreen>, name: &str| {
            b.as_ref().and_then(|b| b.widgets_named(&[name]).first().map(|(i, _)| !b.widget_disabled(*i))).unwrap_or(false)
        };
        match code {
            0x1B => {
                if !button_enabled(&self.fe.layout_bottom, "ID_EXITBUTTON") {
                    return false;
                }
                // `carsetup`'s slot 0xBC 0x4F1D00 is gated on 0x502420 like its back
                if self.fe.dialog.is_none() && !self.fe_carsetup_blocked() {
                    self.fe_raise_dialog(nfs_game::dialog::DialogKind::Two, 811, [0, 0], DialogFor::Quit);
                }
                true
            }
            0x62 => {
                if !button_enabled(&self.fe.layout_bottom, "ID_BACKBUTTON") || !self.fe.nav.back_enabled() {
                    return false;
                }
                self.fe_back_callback(event_loop);
                true
            }
            _ => false,
        }
    }

    /// One printable key into input box `i`: the key as the byte `WM_CHAR` would have delivered
    /// (`nfs_formats::locale::typed_char`), then the box's own filter (0x4CCC20 / 0x4BCA90,
    /// `LayoutScreen::type_char`). Shared by the real keyboard path and `NFS_FE_KEYS=keys:…`.
    pub(crate) fn fe_input_key(&mut self, i: usize, c: char) -> bool {
        let Some(c) = nfs_formats::locale::typed_char(c) else { return false };
        self.fe.layout_preview.as_mut().is_some_and(|l| l.type_char(i, c))
    }

    /// The open combo's own scrollbar drag, one step — `FeListScrollBar`'s mouse-move slot 8,
    /// **0x4DB9B0** (vtable 0x5B6A64, §4.101), not `NFS5.VerticalSlider`'s 0x4D0F20:
    ///
    /// ```text
    /// 0x4DB9C2  0x4DB2F0(ev.x, ev.y)                       ; hit test -> [+0xF0]
    /// 0x4DB9C7  [+0xEC] == 3 (the press latched the knob)  ; else return 0
    /// 0x4DB9D6  [+0xF0] == 3 || [+0xF0] == 4               ; the pointer on the knob or trough
    /// 0x4DBA24  pos = [+0xE8] + (ev.y − [+0xE4]) · count / travel
    /// 0x4DBA29  model->slot11(pos); 0x4DBA30 this->slot11()   ; set, then re-place the knob
    /// ```
    ///
    /// so the step divides by the count (`combo_drag_pos`, the inverse of 0x4DB220's placement)
    /// and **does nothing while the pointer is off the bar or over an arrow** — the drag stays
    /// latched (`[+0xEC]` is cleared only by the release, 0x4DB1B8) and resumes when the pointer
    /// comes back. Called from the real `CursorMoved` handler, from the press on the trough (arm
    /// 4's reposted move, 0x4DB119) and from the `NFS_FE_CLICKS=drag:…` diagnostic below, so a
    /// scripted drag steps the model exactly the way a real one does.
    pub(crate) fn fe_apply_combo_drag(&mut self) {
        // `NFS5.CHRONICLESLIDER`'s knob (0x4D0F20) rides the same move events
        self.chronicle_slider_move();
        self.carsetup_slider_move();
        if let (Some((index, gy, at)), Some((cx, cy))) = (self.fe.combo_drag, self.fe.cursor) {
            let Some(l) = self.fe.layout_preview.as_ref() else { return };
            if !matches!(l.combo_scroll_at(cx, cy), Some((i, 3 | 4)) if i == index) {
                return;
            }
            if let Some((travel, positions)) = l.combo_scroll_track(index)
                && let Some(pos) = nfs_game::layout::combo_drag_pos(cy, gy, at, positions, travel)
                && let Some(l) = self.fe.layout_preview.as_mut()
            {
                l.set_combo_scroll_pos(index, pos);
            }
        }
    }
}
