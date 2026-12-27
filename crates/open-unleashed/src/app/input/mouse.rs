//! The front end's left button: who takes the press or the release, in the original's order.

use super::*;

impl App {
    /// The front end's left button, press or release — `window_event`'s own arm, and the
    /// `NFS_FE_CLICKS` screenshot diagnostic (tooling: a scripted click through the same path).
    pub(crate) fn fe_left_button(&mut self, event_loop: &LoopCtl, down: bool) {
        if let Some(l) = self.fe.layout_preview.as_mut() {
            l.set_pressed(down);
        }
        self.fe.mouse_down = down;
        // ISS4B-HUDDRAG: in a race the button also goes into the HUD's mailbox for the trays (0x435180 /
        // 0x435200), whatever a dialog does with it
        self.hud_tray_button(down);
        if !down && self.hud_click(event_loop) {
            return;
        }
        // `HReplay` latches the press, event 2 (0x42D8EC), where the dialogs answer the
        // release; the pump answers it once per `RaceFrame` (`App::replay_bar_frame`), not
        // here — moving the down event straight into an answer used to act up to one frame
        // before the original's own pump would (`replay.md` §18.11's gap)
        if down && self.replay_bar_latch() {
            return;
        }
        // 0x4D2850 drops the button, down and up alike, while a screen slides or the room
        // is busy — before the dialog and the bar see it (`fe_input_swallowed`)
        if self.fe_input_swallowed() {
            return;
        }
        // a dialog's input slot 3 (0x512F10) hands the event to its buttons first, and
        // stops at the one that takes it (slot 9, 0x515130)
        if !down && let Some((d, _)) = self.fe.dialog.as_mut() && let Some(s) = d.release() {
            self.fe_sound(s as usize);
            return;
        }
        // the bottom bar is a screen of its own, and its buttons navigate on the release
        if !down && self.fe_bottom_click(event_loop) {
            return;
        }
        if self.fe_drag_button(down) || self.fe_picker_button(down) {
            return;
        }
        // A release on a row of an open drop-down is the combo commit, `FeComboBox`'s
        // slot 9 0x4C6CDD…0x4C6E2B, for every combo alike (§4.171.7):
        //
        // * inside the selection box (0x4E2970 on `[+0x178]`) the row `[+0x1A8]` — the
        //   last one the move handler 0x4C6F60 found under the pointer — goes to the
        //   accessor's **slot 11** `SetSelection` (0x4C6D82, `combo_select`); the
        //   `data.selectmode == 1` re-select arm (0x4C6D12, slot 16) is a list box's —
        //   `ComboBox.ctr` / `ColorBox.ctr` declare no `selectmode`;
        // * a colour box first asks 0x4B94B0 whether the row is **at** the colour count:
        //   then the editor's latch 0x4C39F0 goes up instead, and slot 28 (0x4C46F0)
        //   keeps the focus (§4.171.1); a saved colour's row carries its RGBA (§4.171.6);
        // * then sound 5, gated at 0x4C6D85…0x4C6DAA on an `IntAttribute`
        //   `data.disablesound` (0x5258C0 → 0x5A134B): `ListBox.ctr` declares it,
        //   `ComboBox.ctr` and `ColorBox.ctr` do not, so every drop-down clicks;
        // * then, not a list box and focused, the unfocus 0x4C7DA0 — the list closes —,
        //   0x4D61A0's synthetic move (type 7) so the hover is found again, the refresh
        //   0x4C53A0 and the stamp `[+0x1D4]`.
        //
        // *(Until 2026-09-27 only a colour list committed; any other drop-down's row
        // closed the list and changed nothing.)*
        if !down
            && let Some((cx, cy)) = self.fe.cursor
            && let Some((i, row)) = self.fe.layout_preview.as_ref().and_then(|l| l.combo_row_at(cx, cy))
            && self.combo_commit(i, row)
        {
            return;
        }
        // the press moves the screen's current widget onto whatever is under the pointer,
        // and the release runs it
        // The open combo takes the release before anything else once its rows (above)
        // did not: 0x4C6E2E plays sound **3** (not a list box) and lets go (0x4C7DA0);
        // a release outside the widget's own box (0x4C8670) is then handed on to the
        // root's slot 3 (0x4C6E93…0x4C6EB2) — so it still reaches the widget under the
        // pointer, and a release on another combo opens that one (below).
        let was_open = self.fe.layout_open_combo;
        if !down && was_open.is_some() {
            self.fe_sound(3);
            self.fe.layout_open_combo = None;
            if let Some(l) = self.fe.layout_preview.as_mut() {
                l.set_open_combo(None);
            }
        }
        if self.fe_list_button(down) {
            return;
        }
        if let Some(hit) = self.fe.layout_preview.as_ref().and_then(|l| l.hovered()) {
            if !down && (self.fe_widget_release(hit) || self.fe_named_button(hit, event_loop)) {
                return;
            }
            let controls = self.fe.layout_preview.as_ref().map(|l| l.controls()).unwrap_or_default();
            // a combo takes focus on the **release** (0x4C6CC1, after sound 2 at
            // 0x4C6C97), and focus is what opens its list (0x4C53A0) — clicking the open
            // one again gives the focus back
            //
            // An open one was closed above (`was_open`); a release on it again only
            // closes it. On a closed combo, 0x4C6B7E…0x4C6C3D comes first: a release in
            // the **caption strip** (`in_combo_strip`, `x < backrect.left + [+0x1F0]`)
            // runs `data.callback` (0x50D6D0) or goes to `data.destination` (0x4D2100
            // with `data.offset`) — no shipped combo carries either — and with both
            // empty (0x4C6C07…0x4C6C29) steps the accessor **forward** through slot 21
            // 0x4BC690 (0x4C6C33) and plays sound **5** (0x4C6C38); it does not open.
            // Anywhere else in `backrect` it opens on sound **2** (0x4C6C97), only with
            // rows to show (slot 9 ≠ 0, 0x4C6C4F).
            // **A disabled combo takes no release at all** (`FeComboBox` slot 9 0x4C6AF0 opens with 0x4C7E40, the disabled test, and
            // `xor al, al; ret` at 0x4C6AF9…0x4C6B05; the press, slot 5 0x4C6AB0, has the same guard at 0x4C6AB3): neither the strip's
            // step nor the drop-down. Every combo, not only the «Улучшения» panel's inactive rows (ENHANCEMENT ENH-UPSCALER).
            let combos: Vec<_> = self.fe.layout_preview.as_ref().map(|l| l.combo_sliders()).unwrap_or_default();
            // the click stays the disabled combo's (slot 9 answers 0): it must not fall through to the control arm
            // below, whose release on a non-combo control is Enter (the screen's accept: a race launch here)
            if combos.iter().any(|c| c.index == hit) && self.fe.layout_preview.as_ref().is_some_and(|l| l.widget_disabled_routed(hit)) {
                return;
            }
            let strip = !down
                && was_open != Some(hit)
                && self.fe.cursor.is_some_and(|(cx, cy)| self.fe.layout_preview.as_ref().is_some_and(|l| l.in_combo_strip(hit, cx, cy)));
            if strip && combos.iter().any(|c| c.index == hit) {
                self.combo_strip_release(hit);
            } else if !down
                && was_open != Some(hit)
                && let Some(c) = combos.iter().find(|c| c.index == hit)
                && c.accessor.as_deref().and_then(|a| self.combo_rows(a)).is_none_or(|(rows, _)| !rows.is_empty())
            {
                self.fe_sound(2);
                self.fe.layout_open_combo = Some(hit);
                if let Some(l) = self.fe.layout_preview.as_mut() {
                    l.set_open_combo(Some(hit));
                }
            }
            // `NFS5.CheckBox` is no button and carries no `accessor`, so it is not in
            // `controls()` at all — its tick comes off the hit itself. `repair.lay`'s ten
            // are the only ones in the front end, each naming a `QUICKFIX.*` bool (§4.95).
            // It ticks on the **release**: its handler is slot 9, **0x4C3770** — the
            // `checkBoxPic` part's rect at the widget box's corner (0x4C8670, 0x4E2970:
            // `left ≤ x < right`, `top ≤ y < bottom`) against the event's point, then the
            // accessor's slot 0x74 (the toggle), slot 0x6C read back into `[+0x141]` and the
            // update (slot 14). The part sits at `0,0` and the box autosizes round it, so
            // the rect is the widget's own. *(Until 2026-09-26 this ticked on the press.)*
            if !down
                && let Some(name) = self
                    .fe.layout_preview
                    .as_ref()
                    .and_then(|l| l.check_boxes().into_iter().find(|(i, _)| *i == hit).map(|(_, a)| a))
                && let Some(n) = name.strip_prefix("QUICKFIX.")
                && let Some(k) = QUICKFIX_NAMES.iter().find(|k| **k == n)
            {
                if !self.fe.repair_ticks.remove(*k) {
                    self.fe.repair_ticks.insert(k);
                }
                // the screen's tick 0x50F3F0 then clears the nine under OVERALL and shows the ticked rows' bands
                overall_clears_the_rest(&mut self.fe.repair_ticks);
                self.bind_checks();
                self.bind_repair_bars();
                return;
            }
            if let Some(n) = controls.iter().position(|c| c.index == hit) {
                self.fe.layout_sel = n;
                // `NFS5.CARSETTINGBUTTON` steps its accessor on the **press**, not the
                // release: slot 5 (0x4C1F6C) takes focus and slot 27 (0x4C1F20) hands
                // `data.step` — `[this+0x144]`, bound at 0x4C1ED7 — to the accessor.
                // Seventeen of the 34 carry 1 and seventeen −1, so the arrow that points
                // left really does subtract. §4.84.
                if down
                    && controls[n].step != 0
                    && let Some(a) = controls[n].accessor.clone()
                {
                    let step = controls[n].step;
                    self.fe.setting_repeat = Some((a.clone(), step, 0));
                    self.set_accessor(&a, step);
                    // Every other `set_accessor` call runs the full `bind_after_accessor()`
                    // (`combo_commit`, `combo_strip_release`, `layout_key`'s Left/Right) —
                    // this arm used to re-bind a hand-picked six of its seventeen instead,
                    // missing `bind_carsetup_gearratio` among others (this button's own
                    // screen, `carsetup.lay`, is the *only* shipped `.lay` carrying
                    // `NFS5.CARSETTINGBUTTON`). The 34 shipped buttons'
                    // screen has no `NFS5.CarLogo`/chronicle/showcase/track-map/player-
                    // picture widgets at all, so those binds in the full set are a cheap
                    // widget-list scan away from a no-op here; every texture-backed one
                    // (`set_car_logo`/`set_pack_picture`) is already gated on the resolved
                    // file+entry actually changing, so the 150 ms repeat below never
                    // re-decodes or re-uploads anything already current.
                    self.bind_after_accessor();
                    return;
                }
                if !down && !combos.iter().any(|c| c.index == hit) {
                    self.layout_key(MenuKey::Enter, event_loop);
                }
            }
        }
    }

    /// What drags takes the button first: the chronicle's and the set-up's sliders, a picture, a scrollbar, the dead zone's handles, a bar.
    fn fe_drag_button(&mut self, down: bool) -> bool {
        if down {
            self.chronicle_slider_press();
            self.carsetup_slider_press();
        } else {
            self.fe.chronicle_slider_drag = None;
            self.fe.carsetup_slider_drag = None;
        }
        // `NFS5.ChroniclePicture` drags its picture about: slot 5 takes hold, slot 8
        // pans, slot 9 lets go (§4.119)
        if let Some((cx, cy)) = self.fe.cursor {
            let hit = self
                .fe.layout_preview
                .as_ref()
                .and_then(|l| l.hovered())
                .filter(|i| self.fe.layout_preview.as_ref().and_then(|l| l.class_of(*i)).as_deref() == Some("NFS5.ChroniclePicture"));
            if let Some(l) = self.fe.layout_preview.as_mut() {
                match (down, hit) {
                    (true, Some(i)) => l.picture_press(i, cx, cy),
                    (false, _) => l.picture_release(),
                    _ => {}
                }
            }
        }
        if !down {
            // 0x4C1FB0: the release hands `[this+0x14C]` to 0x5292D0 and zeroes it
            self.fe.setting_repeat = None;
            // 0x4DB180: same shape, for the combo drop-down's own scrollbar arrow — unconditional
            // like `setting_repeat` above, so a release with the pointer carried
            // off the arrow entirely (where `combo_scroll_at` below finds nothing) still stops it.
            self.fe.combo_arrow_repeat = None;
        }
        // A scrollbar drag holds the combo's own focus and, with it, the window's capture
        // (§4.57) — every event until the release is the scrollbar's, not whatever the pointer
        // now sits over, so the release ends the drag right here even when it has carried the
        // pointer off the bar entirely (where `combo_scroll_at` below would find nothing).
        if !down && self.fe.combo_drag.take().is_some() {
            if let Some(l) = self.fe.layout_preview.as_mut() {
                l.set_combo_scroll(None);
            }
            return true;
        }
        // `FeListScrollBar::onPress` 0x4DB040: the hit test first, then the jump table at
        // 0x4DB164. Arms 1 and 2 step the list and swallow the press — the drop-down must
        // not close under the pointer (§4.101). Arms 3 and 4 (the knob and the track) start a
        // drag instead of stepping once — the same grab/move/release shape §4.46 already ports
        // against this bar's own numbers
        // (§4.90's `FeListScrollBar`, not `NFS5.VerticalSlider`). *(User report, 2026-09-30 (b):
        // until this fix the open combo's scrollbar had no drag at all — only the arrows moved
        // it.)* A list box's bar is the same object (`combo_scroll_at` finds it, ISS26-SCROLL-TRACK).
        if let Some((cx, cy)) = self.fe.cursor
            && let Some((i, region)) = self.fe.layout_preview.as_ref().and_then(|l| l.combo_scroll_at(cx, cy))
        {
            // arms 1 and 2 play click 8 through 0x4AADB0 whether or not the list moves
            // (0x4DB08B, 0x4DB0A1)
            if down && matches!(region, 1 | 2) {
                self.fe_sound(8);
            }
            if let Some(l) = self.fe.layout_preview.as_mut() {
                l.set_combo_scroll(Some((i, region, down)));
                if down {
                    match region {
                        1 | 2 => {
                            l.combo_scroll_press(i, region);
                        }
                        3 | 4 => {
                            self.fe.combo_drag = l.combo_scroll_grab(i, region, cy);
                        }
                        _ => {}
                    }
                }
            }
            // an arrow (1 or 2) auto-repeats every 150 ms while held — `FeListScrollBar::onPress`
            // 0x4DB040 arms `0x529220(this, 0x96, 1)` right after the immediate step above; the
            // unconditional release clear above (`!down`) kills it the way 0x4DB180 does.
            if down && matches!(region, 1 | 2) {
                self.fe.combo_arrow_repeat = Some((i, region, 0));
            }
            // arm 4 reposts a move (0x4DB101 `bl = 1` → 0x4D6140 at 0x4DB119), which the drag
            // slot 0x4DB9B0 takes at once: the list jumps by the pointer's distance from the knob
            if down && region == 4 {
                self.fe_apply_combo_drag();
            }
            return true;
        }
        // `NFS5.DEADZONE` takes the button before anything else on its screen: its slot 5
        // (0x51BB60) hit-tests its four handles, takes focus and sets the value, its slot
        // 8 (0x51BCD0) drags while one is held and its slot 9 (0x51BCB0) lets go.
        if let Some((cx, _)) = self.fe.cursor
            && !down
            && let Some(l) = self.fe.layout_preview.as_mut()
        {
            let _ = cx;
            l.deadzone_release();
        }
        if let (Some((cx, cy)), true) = (self.fe.cursor, down)
            && let Some(l) = self.fe.layout_preview.as_mut()
            && l.deadzone_press(cx, cy)
        {
            return true;
        }
        // `NFS5.GouraudIndicatorBar`'s slot 5 (0x4CA470) takes the button when the bar is
        // `data.changeable` and the pointer is on it, and sets the accessor straight from
        // where the pointer landed. Its slot 8 (0x4CA590) then drags, gated on the focus
        // the press granted (0x4C7DD0) and on the pointer still being over the part.
        // §4.81.
        if !down {
            self.fe.bar_grab = None;
        }
        if let (Some((cx, cy)), true) = (self.fe.cursor, down)
            && let Some((_, name, f)) = self.fe.layout_preview.as_ref().and_then(|l| l.bar_at(cx, cy))
        {
            self.fe.bar_grab = Some(name.clone());
            self.set_accessor_fraction(&name, f);
            // the bar's draw reads its accessor every frame (0x4CA724); the port's fill is set
            // at bind time, so set it again
            self.bind_indicator_bars();
            return true;
        }
        false
    }

    /// The colour editor's, while it is up.
    fn fe_picker_button(&mut self, down: bool) -> bool {
        // The colour editor eats the button while it is up: its slots 5 and 9 return
        // without ever reaching the combo's own (0x4C4730, 0x4C4980 fall through to the
        // base only when the widget has **lost** focus or the latch is down) — §4.66.
        if let (Some(open), Some((cx, cy))) = (self.fe.layout_preview.as_ref().and_then(|l| l.open_picker()), self.fe.cursor) {
            // `[this+0x218]`, the region the release lands in: 3 is ok, 4 cancel (0x4C4993…0x4C49D3)
            let region = self.fe.layout_preview.as_ref().map_or(5, |l| l.picker_region());
            let base = self.picker_accessor();
            let closed = if let Some(l) = self.fe.layout_preview.as_mut() {
                if down {
                    l.picker_press(cx, cy);
                    false
                } else {
                    l.picker_release(cx, cy)
                }
            } else {
                false
            };
            // a press writes the selected well, cancel all eight — both the global's
            self.store_picker_wells();
            if down {
                // …and tells the accessor which well (slot 27, 0x4C480E)
                self.picker_tell_accessor();
            } else if closed && let Some(base) = base {
                // ok hands the accessor back its own row (slot 0x28 into slot 11, 0x4C49AD…0x4C49BF);
                // cancel the row it had when the editor came up, `[this+0x29C]`, after the wells
                // are back (0x4C49E6…0x4C4A11)
                if region == 4
                    && let Some(prev) = self.fe.picker_prev.take()
                {
                    match prev {
                        Ok(row) if (base.starts_with("OwnedCar.") && self.garage_car().is_some()) || self.generic_colour_has_row(&base) => self.colour_select(&base, row),
                        _ => self.colour_assign(&base, prev),
                    }
                } else {
                    let row = self.colour_row_of(&base).unwrap_or(0);
                    self.colour_select(&base, row);
                }
                self.bind_after_accessor();
            }
            if closed {
                // "ok" and "cancel" both play sound 5 (0x4C49C4, 0x4C4A16)
                self.fe_sound(5);
                self.fe.layout_open_combo = None;
                if let Some(l) = self.fe.layout_preview.as_mut() {
                    l.set_open_combo(None);
                }
            }
            let _ = open;
            return true;
        }
        false
    }

    /// The lists' rows on the press; the chronicle's timeline on the release.
    fn fe_list_button(&mut self, down: bool) -> bool {
        if down && let (Some(l), Some((cx, cy))) = (self.fe.layout_preview.as_ref(), self.fe.cursor) {
            // A click on one of `Parts.AllParts`'s two section headers opens or closes it.
            // `FePartsAllPartsAccessor`'s slot 11, 0x515440, decodes the row (0x5152E0) and
            // for a **header** flips `[this+0x2C]` or `[this+0x2D]` with a `sete`
            // (0x51548B, 0x5154B2) before refreshing. The second header's row is 1 while
            // the first section is closed and `1 + <its rows>` while it is open.
            let mut picked_part = None;
            let section = l
                .list_boxes()
                .into_iter()
                .find(|w| w.accessor.as_deref() == Some("Parts.AllParts"))
                .and_then(|w| l.list_row_at(w.index, cx, cy))
                .and_then(|row| match row {
                    0 => Some(0usize),
                    r if r == self.parts_header_b() => Some(1),
                    // any other row is a part, and clicking it moves the accessor's own
                    // index — which is what 0x4F1ADE reads back (§4.114)
                    r => {
                        picked_part = Some(r);
                        None
                    }
                });
            if let Some(sec) = section {
                self.fe.parts_open[sec] = !self.fe.parts_open[sec];
                // the two headers move the second one's row, so the picked part goes with
                // the list rather than staying on a row that is no longer a part
                self.fe.parts_sel = None;
                self.bind_lists();
                self.bind_checks();
                self.bind_parts_buttons();
                return true;
            }
            if let Some(r) = picked_part {
                // 0x515532...0x515565: a part already in the basket is dropped again at once
                let in_basket = self.career.as_ref().and_then(|c| parts_shop::PartsShop::all_parts_rows(c, &self.fe.strings, self.fe.parts_open)).is_some_and(|(_, kinds)| !self.fe.shop.all_parts_selectable(&kinds, r));
                self.fe.parts_sel = (!in_basket).then_some(r);
                self.bind_lists();
                self.bind_parts_buttons();
                return true;
            }
            // a click on `Replay.List` puts its accessor on that row (FeListBox slot 9 →
            // the accessor's slot 11)
            if let Some(row) = self.fe.layout_preview.as_ref().and_then(|l| {
                l.list_boxes().into_iter().find(|w| w.accessor.as_deref() == Some("Replay.List")).and_then(|w| l.list_row_at(w.index, cx, cy))
            }) {
                self.fe.replay_sel = row;
                self.bind_lists();
                return true;
            }
            // the CD player's two lists keep their own selected rows. Both carry
            // `data.selectmode = 1`, so a click on the row already selected clears the
            // selection (0x4C6D12…0x4C6D2E: accessor slot 16, 0x4BC610) instead of setting
            // it again
            for (acc, avail) in [("CDPlayer.AvailableList", true), ("CDPlayer.SelectedList", false)] {
                if let Some(row) = self.fe.layout_preview.as_ref().and_then(|l| {
                    l.list_boxes().into_iter().find(|w| w.accessor.as_deref() == Some(acc)).and_then(|w| l.list_row_at(w.index, cx, cy))
                }) {
                    let sel = if avail { &mut self.fe.cd_available } else { &mut self.fe.cd_selected };
                    *sel = if *sel == Some(row) { None } else { Some(row) };
                    self.bind_lists();
                    return true;
                }
            }
            // the shop's basket and the repair screen's two lists keep their own current
            // rows (§4.160)
            if let Some((acc, row)) = self.fe.layout_preview.as_ref().and_then(|l| {
                l.list_boxes().into_iter().find_map(|w| Some((w.accessor.clone()?, l.list_row_at(w.index, cx, cy)?)))
            }) && self.fe.shop.click(self.career.as_ref(), &self.fe.strings, &acc, row)
            {
                self.bind_lists();
                self.bind_parts_buttons();
                return true;
            }
            // and one on `UserList.UserList` selects that profile's row
            if let Some(row) = self.fe.layout_preview.as_ref().and_then(|l| {
                l.list_boxes().into_iter().find(|w| w.accessor.as_deref() == Some("UserList.UserList")).and_then(|w| l.list_row_at(w.index, cx, cy))
            }) {
                self.fe.user_sel = Some(row);
                self.bind_lists();
                return true;
            }

        }
        // a click on a timeline cell (the main box takes neither hover nor press itself — slots 5 / 6
        // return 0, 0x508000 — so this is reached with no widget under the pointer) — `FEChronicleMainBoxControl`'s slot 9,
        // 0x5080C0: row 0 opens `chroniclepicture` and row 1 `chroniclemedia`, each
        // for the column's own year and variant, and only when 0x5074A0 finds files
        // there (§4.120)
        if !down
            && let Some((cx, cy)) = self.fe.cursor
            && let Some((col, row)) = self.fe.layout_preview.as_ref().and_then(|l| l.chronicle_cell_at(cx, cy))
        {
            self.fe.chronicle_col = Some(col);
            // 0x5074A0 frees and rebuilds `[0x699C84]` and zeroes `[0x699CFC]` (0x50749B…)
            self.fe.chronicle_sel = 0;
            self.bind_chronicle_icons();
            self.bind_lists();
            if row < 2 && !self.chronicle_media_for(row).is_empty() {
                // `0x4D2100(name, 0, 1)` (0x50810F / 0x50814E)
                self.fe_open(if row == 0 { "chroniclepicture" } else { "chroniclemedia" }, 0, true);
            }
            return true;
        }
        false
    }

    /// The release on the widget `hit`, by its class (the slot 9 of each); `true` ends the button's walk.
    fn fe_widget_release(&mut self, hit: usize) -> bool {
        // An input box takes focus when it is activated — `FeInputBox`'s slot 9,
        // 0x4CCB70, which the base's release path reaches through the `"CLICKED"`
        // message (§4.40). Three classes share that slot. §4.109.
        let Some(l) = self.fe.layout_preview.as_mut() else { return false };
        let class = l.class_of(hit).unwrap_or_default();
        // `NFS5.CONTROLLERSETUP`'s slot 9 is **0x51C5F0**, three calls: take
        // focus (0x4C7D70), then 0x51F000 and 0x51F310 — the input layer's
        // "start listening for the next control". §4.117.
        if matches!(class.as_str(), "NFS5.INPUTBOX" | "NFS5.CHATINPUTBOX" | "NFS5.CHARVECTACCESSORINPUTBOX" | "NFS5.CONTROLLERSETUP") {
            l.focus_input(hit);
        }
        if class == "NFS5.CONTROLLERSETUP" {
            self.fe.binding_base = Some(self.input.pads.clone());
        }
        // `NFS5.GOTOBUTTON`'s slot 9, 0x4C9470: unless disabled (0x4C7E40), sound 5
        // before the transition
        if class == "NFS5.GOTOBUTTON" && !l.widget_disabled(hit) {
            self.fe_sound(5);
        }
        // `NFS5.CAMERASELECT`'s slot 9, **0x4BF5F0**: `Camera.Current` takes the
        // widget's `accessornum` — this port's view index is that selection (§4.89)
        if let Some(n) = self.fe.layout_preview.as_ref().and_then(|l| l.camera_select_of(hit)) {
            self.fe.camera_current = n as usize;
        }
        // `NFS5.CAMERAPICTURE`'s slot 9, **0x4BF920**: not focused (0x4BF923 `0x4C7DD0`,
        // `[+0x10C] & 0x40` — set only by 0x4C7D70 for a widget whose `[+0x110]` has 0x40,
        // which the base ctor 0x4C7480 clears and the base bind 0x4C7530 never sets), and
        // `[0x5DEB48] / 2` — half a second — since the widget's last release (0x4BF969…
        // 0x4BF984: the game timer 0x53C2E0 less `[this+0x140]`, `jge 0x4BF9CA`): the time
        // is taken (0x4BF9E3…0x4BF9EE) and `Camera.<Camera.Current + 1>` (the accessor at
        // `[this + 0x154 + 4·Camera.Current]`, 0x4BF9E8…0x4BF9F9) gets
        // `SetSelection(data.picturenum)` (slot 0x2C, 0x4BFA0B). A quicker second release
        // only clears the time (0x4BF99B `[this+0x140] = 0`), redraws (0x4C8AC0), plays 0x528850
        // (a sound call, not read) and puts the number in `[0x5D7A20]`, a cell only this
        // widget's draw and release read; no accessor is written.
        if let Some(pic) = self.fe.layout_preview.as_ref().and_then(|l| l.camera_picture_of(hit)) {
            let now = Instant::now();
            if self.fe.camera_pic_click.get(&hit).is_none_or(|t| now.duration_since(*t) >= Duration::from_millis(500)) {
                self.fe.camera_pic_click.insert(hit, now);
                if let Some(slot) = self.fe.camera_list.get_mut(self.fe.camera_current) {
                    *slot = pic;
                }
            } else {
                self.fe.camera_pic_click.remove(&hit);
            }
        }
        // the accessors' new values reach the screen's draw at once, as the next frame's
        // read of them would (the frame hook does the same on every tick)
        if let Some(l) = self.fe.layout_preview.as_mut() {
            l.set_camera_current(self.fe.camera_current);
            l.set_camera_list(self.fe.camera_list);
        }
        // `NFS5.KNOCKOUTTRACKLIST`'s slot 9, **0x4FA470**: the row under the
        // pointer becomes `Knockout.TrackNumber`'s selection when it is below the
        // opponent count
        if let Some((_, cy)) = self.fe.cursor
            && let Some(row) = self.fe.layout_preview.as_ref().and_then(|l| l.ko_row_at(hit, 0.0, cy))
            && let Some(m) = self.fe.menu.as_mut()
        {
            m.ko_sel = row;
            self.bind_indicator_bars();
            self.bind_lists();
        }
        // the tab buttons' slot 9, **0x4D0290**: the strip's group selects this
        // one (0x4CFF30), and sound 5 either way (0x4D02C2)
        if matches!(class.as_str(), "NFS5.TABBUTTON" | "NFS5.GRAPHICTABBUTTON") {
            if let (Some(l), Some(r)) = (self.fe.layout_preview.as_mut(), self.renderer.as_mut()) {
                l.tab_click(r, &self.paths, hit);
            }
            // `set_panel` (0x4CEA90, called from `tab_click`) loads the new panel's
            // widgets — `display.lay`'s `NFS5.HUD` among them, one of `Options`'s
            // five tab panels — after the screen's own open-time bind already ran
            // once, so a widget in a panel reached only by a tab switch never got
            // its content. Re-bind now that the panel exists, the same way
            // `SHOWPLAYLISTPANEL`/`HIDEPLAYLISTPANEL` re-bind their lists after
            // `set_panel` above.
            //
            // Audited every shipped RADIOGROUP+PANEL screen for the same shape of
            // gap (2026-09-29): `showcase.lay`'s four
            // panels (`ID_general_panel`/`ID_glancestats_panel`/`ID_chassis_panel`/
            // `ID_performance_panel`) were the first found, fixed with a
            // `bind_player_pictures`+`bind_showcase_pictures` pair; that pair missed
            // `Controllers.lay`'s `forcefeedback`/`gamectrl` panels and
            // `graphics.lay`'s `advgraphics` panel, whose `NFS5.GouraudIndicatorBar`
            // meters and `NFS5.CarSettingSlider` knobs (`bind_indicator_bars`, set
            // by `set_bar`/`set_knob` from an accessor — never re-run by either tab
            // re-bind site) stayed blank on first click. A hand-picked pair only
            // ever catches the one widget class someone happened to look for, so
            // this now runs `bind_screen_widgets()` — the same full set
            // `fe_bind_screen` runs on screen open — instead: every bind in it fires
            // the same way regardless of which panel a widget lives in, so the
            // original's own re-evaluation is never gated on which tab was already
            // open, and there is no cheaper subset that is provably still complete
            // the next time a `.lay` grows a new tab panel.
            self.bind_screen_widgets();
            self.fe_sound(5);
        }
        // `FEChroniclePictureIconControl`'s slot 9, **0x5089C0**: `if ([this+0x144] == 0)
        // return 0; [0x699CFC] = [this+0x140]` — the release of a thumbnail that has
        // art (0x5087EB, so `data.number` is inside the media list) makes its record the
        // one the big picture and the badge draw (0x508310, 0x4C16AE), at once
        if class == "NFS5.ChroniclePictureIcon"
            && let Some(n) = self.fe.layout_preview.as_ref().and_then(|l| l.numbered_widgets("NFS5.ChroniclePictureIcon").into_iter().find(|(i, _)| *i == hit).map(|(_, n)| n))
            && n >= 0
            && (n as usize) < self.chronicle_media().len()
        {
            self.fe.chronicle_sel = n as usize;
            self.bind_car_logos();
        }
        // `NFS5.3DCAR`'s slot 9, 0x4C0EB0: a click opens or closes the part under
        // the pointer (§4.153)
        let l = match self.fe.layout_preview.as_mut() {
            Some(l) => l,
            None => return true,
        };
        if class == "NFS5.3DCAR" {
            let events = l.car_click(hit);
            self.fe_car_part_events(hit, &events);
        }
        // `NFS5.PLAYERDRIVERPICTURE`'s slot 9, 0x4CF940: `[0x5D8F2C]` takes the
        // released picture's `data.ournumber`; nothing else, no sound
        if let Some(n) = self.fe.layout_preview.as_ref().and_then(|l| l.driver_picture_of(hit)) {
            self.fe.driver_picture = n;
            if let Some(l) = self.fe.layout_preview.as_mut() {
                l.driver_picture = n;
            }
        }
        false
    }

    /// The release on a button known by its name or its panel: the used cars' two, the chronicle's groups, the enhancements' own.
    fn fe_named_button(&mut self, hit: usize, event_loop: &LoopCtl) -> bool {
        // `usedcars.lay`'s two panel buttons flip `[FEUsedCarsScreen + 0x290]`
        // through the `SHOWPARTS` and `SHOWDAMAGE` callbacks the constructor
        // registers at 0x4F71C0 and 0x4F71D1 (§4.113)
        if let Some(which) = self
                .fe.layout_preview
                .as_ref()
                .and_then(|l| l.widgets_named(&["ID_SHOWPARTSBUTTON", "ID_SHOWDAMAGEBUTTON"]).into_iter().find(|(i, _)| *i == hit).map(|(_, k)| k))
        {
            self.fe.usedcars_showparts = which == 0;
            self.bind_usedcars_panels();
            return true;
        }
        // and a click on one of `chronicle.lay`'s five model-group buttons moves
        // `[0x5DBA44]` — 0x506E68, 0x506EA6 and the three arms after them each write
        // the group their button stands for and then reload the screen (§4.111)
        if let Some(which) = self
                .fe.layout_preview
                .as_ref()
                .and_then(|l| l.widgets_named(&CHRONICLE_GROUP_BUTTONS).into_iter().find(|(i, _)| *i == hit).map(|(_, k)| k))
        {
            self.fe.chronicle_group = which;
            // 0x507690 and its siblings: `Chronicle.Year` back to the group's earliest year
            self.fe.chronicle_year_idx = None;
            self.bind_chronicle_group();
            self.bind_chronicle_icons();
            self.bind_lists();
            return true;
        }
        // ENHANCEMENT framework (`nfs_game::enhanced`): the buttons of the «Улучшения» panel live in a
        // panel, which `controls()` does not list — the release on one runs its port-own callback
        if let Some(cb) = self.fe.layout_preview.as_ref().and_then(|l| l.callback_at(hit)).filter(|cb| cb.starts_with("ENH"))
        {
            self.enh_panel_callback(&cb, event_loop);
            return true;
        }
        false
    }
}
