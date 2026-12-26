//! The front end with a pad (or the arrow keys) alone — PORT-DEVIATION D54, extending D10.
//!
//! The original's front end is pointer-only (`RE/notes/controls.md` §4.38, §4.169.5: its event pump
//! builds key events from the keyboard ring alone, and its key slot 0x4D2970 knows ESC, `b` and `=`).
//! The port's keys therefore drive a **virtual pointer**: a direction key moves it to the next place
//! a click would land ([`nfs_game::layout::pad::pad_pick`]), and A presses and releases the left button
//! there through the very code the real mouse runs ([`App::fe_left_button`]) — so a combo opens, a
//! drop-down row commits, a tab switches, a list row selects, an accessor updates, exactly as for a
//! click. B is the keyboard's `b`, Start the bottom bar's "race", Y its "options", View the Escape
//! path, and the shoulders turn the tabs. Nothing of the original's front end is changed; no key
//! pressed means no change.

use crate::*;
use nfs_game::layout::pad::{DEADZONE_PAD_STEP, PICKER_LUM_STEP, PICKER_PAD_STEP, PadDir, PadKind, PadTarget, bar_fraction, bar_step_index, pad_after_scroll, pad_page_rows, pad_rows_moved, pad_start, pad_step, PadStep, pad_quick_buttons};

impl App {
    /// A front-end key the pad scheme takes. `true` when it did; `false` leaves the key to the
    /// layout screen's older handling (a keyboard Enter with no pointer placed, `layout_sel`).
    pub(crate) fn pad_menu_key(&mut self, key: MenuKey, event_loop: &LoopCtl) -> bool {
        if self.fe.layout_preview.is_none() {
            return false;
        }
        // a screen that slides, a busy room: the front end drops the keys (0x4D2850)
        if self.fe_input_swallowed() {
            return true;
        }
        self.pad_come_back();
        // the colour editor is up (PAD-SLIDERS): the d-pad moves the picked point over the wheel — Left / Right the hue,
        // Up / Down the saturation, a thirty-second of the wheel a press —, the shoulders the brightness (a twentieth of
        // the ramp), as the pointer's drag does it (`picker_press`'s tail: the well is written, the accessor told);
        // A takes the colour as it stands ("ok") and B leaves ("cancel"), through the editor's own two buttons
        if let Some((ok, cancel)) = self.fe.layout_preview.as_ref().and_then(|l| l.picker_button_centres()) {
            let step = match key {
                MenuKey::Left => Some((-PICKER_PAD_STEP, 0.0, 0.0)),
                MenuKey::Right => Some((PICKER_PAD_STEP, 0.0, 0.0)),
                MenuKey::Up => Some((0.0, PICKER_PAD_STEP, 0.0)),
                MenuKey::Down => Some((0.0, -PICKER_PAD_STEP, 0.0)),
                MenuKey::TabPrev => Some((0.0, 0.0, -PICKER_LUM_STEP)),
                MenuKey::TabNext => Some((0.0, 0.0, PICKER_LUM_STEP)),
                _ => None,
            };
            if let Some((dh, ds, dl)) = step {
                if self.fe.layout_preview.as_mut().is_some_and(|l| l.picker_step(dh, ds, dl)) {
                    self.store_picker_wells();
                    self.picker_tell_accessor();
                }
                return true;
            }
            let at = match key {
                MenuKey::Enter => Some(ok),
                MenuKey::Back => Some(cancel),
                _ => None,
            };
            if let Some(p) = at {
                self.fe.cursor = Some(p);
                self.fe_pointer_moved();
                self.fe_left_button(event_loop, true);
                self.fe_left_button(event_loop, false);
            }
            return true;
        }
        // the older Enter (the mouse's release on a button, `goto:`) is not the pad's
        if key == MenuKey::Enter && self.fe.pad_target.is_none() && !self.fe.dialog.as_ref().is_some_and(|(d, _)| !d.gone()) {
            return false;
        }
        // a dialog is up: its buttons are all there is
        if self.fe.dialog.as_ref().is_some_and(|(d, _)| !d.gone()) {
            self.pad_dialog_key(key);
            return true;
        }
        // PAD-SLIDERS: on a widget a drag sets, Left / Right adjust its value
        if matches!(key, MenuKey::Left | MenuKey::Right)
            && let Some(t) = self.pad_current().filter(|t| t.kind.adjustable())
        {
            self.pad_adjust(&t, if key == MenuKey::Right { 1 } else { -1 });
            return true;
        }
        match key {
            MenuKey::Up => self.pad_move(PadDir::Up, false),
            MenuKey::Down => self.pad_move(PadDir::Down, false),
            MenuKey::Left => self.pad_move(PadDir::Left, false),
            MenuKey::Right => self.pad_move(PadDir::Right, false),
            // ISS8-LISTPAGE: the triggers page the list / open drop-down the pad stands in, the right stick scrolls it a row
            // (both stop at its ends); off a list they do nothing
            MenuKey::PageUp => self.pad_page(PadDir::Up),
            MenuKey::PageDown => self.pad_page(PadDir::Down),
            MenuKey::ScrollUp => self.pad_scroll(PadDir::Up),
            MenuKey::ScrollDown => self.pad_scroll(PadDir::Down),
            // in the parts lists the shoulders press the part's buttons (GitHub #37); the triggers page there
            MenuKey::TabPrev | MenuKey::TabNext if self.pad_quick_list().is_some() => self.pad_quick(usize::from(key == MenuKey::TabNext), event_loop),
            // ... and the shoulders page too where they turn no tab: in an open drop-down (it holds the pad whole), or in a
            // list on a screen without a tab strip
            MenuKey::TabPrev if self.pad_shoulders_page() => self.pad_page(PadDir::Up),
            MenuKey::TabNext if self.pad_shoulders_page() => self.pad_page(PadDir::Down),
            MenuKey::Enter => {
                let Some((index, row)) = self.fe.pad_target else { return false };
                match self.pad_find(index, row) {
                    // a dead-zone bar has no click: A takes the other handle pair
                    Some(t) if t.kind == PadKind::DeadZone => {
                        if let Some(l) = self.fe.layout_preview.as_mut() {
                            l.deadzone_pad_toggle();
                        }
                        self.pad_reaim(&t);
                    }
                    // the other sliders and bars have nothing to press
                    Some(t) if t.kind.adjustable() => {}
                    Some(t) => self.pad_click(&t, event_loop),
                    None => self.fe.pad_target = None,
                }
            }
            MenuKey::Back => self.pad_back(event_loop),
            MenuKey::Play => self.pad_bottom("ID_PLAYGAMEBUTTON", event_loop),
            MenuKey::Options => self.pad_bottom("ID_OPTIONSBUTTON", event_loop),
            // View: the Escape path, the original's exit question (`fe_manager_key` 0x1B)
            MenuKey::Quit => self.fe_key_code(0x1B, event_loop),
            MenuKey::TabPrev => self.pad_tab(-1, event_loop),
            MenuKey::TabNext => self.pad_tab(1, event_loop),
        }
        true
    }

    /// Whether a held key's repeat (`MenuHold`) means something now: the colour editor takes all six keys, a widget a
    /// drag sets takes Left / Right (PAD-SLIDERS); a direction repeats its move from wherever the pad stands, a page and the
    /// right stick's scroll in a list or an open drop-down, the shoulders where they page (ISS8-REPEAT, ISS8-LISTPAGE). A
    /// shoulder that turns a tab and a dialog's keys never repeat.
    pub(crate) fn pad_repeat_ok(&self, key: MenuKey) -> bool {
        if self.fe.layout_preview.is_none() || self.fe.dialog.as_ref().is_some_and(|(d, _)| !d.gone()) {
            return false;
        }
        if self.fe.layout_preview.as_ref().is_some_and(|l| l.picker_button_centres().is_some()) {
            return matches!(key, MenuKey::Up | MenuKey::Down | MenuKey::Left | MenuKey::Right | MenuKey::TabPrev | MenuKey::TabNext);
        }
        match key {
            MenuKey::Up | MenuKey::Down | MenuKey::Left | MenuKey::Right => self.pad_current().is_some(),
            MenuKey::PageUp | MenuKey::PageDown | MenuKey::ScrollUp | MenuKey::ScrollDown => self.pad_in_rows().is_some(),
            MenuKey::TabPrev | MenuKey::TabNext => self.pad_shoulders_page(),
            _ => false,
        }
    }

    /// A held key's repeat ([`Self::pad_repeat_ok`] said yes): a direction moves as a press would but never wraps round the
    /// screen nor runs out of a list (ISS8-REPEAT: hold Down in a list and it stops on the last row; a fresh press goes
    /// on); an adjusting Left / Right, the colour editor's keys and the pages are the press itself.
    pub(crate) fn pad_repeat_key(&mut self, key: MenuKey, event_loop: &LoopCtl) {
        let editor = self.fe.layout_preview.as_ref().is_some_and(|l| l.picker_button_centres().is_some());
        let adjusts = matches!(key, MenuKey::Left | MenuKey::Right) && self.pad_current().is_some_and(|t| t.kind.adjustable());
        let dir = match key {
            MenuKey::Up => Some(PadDir::Up),
            MenuKey::Down => Some(PadDir::Down),
            MenuKey::Left => Some(PadDir::Left),
            MenuKey::Right => Some(PadDir::Right),
            _ => None,
        };
        match dir {
            Some(d) if !editor && !adjusts => {
                if !self.fe_input_swallowed() {
                    self.pad_move(d, true);
                }
            }
            _ => self.menu_key(key, event_loop),
        }
    }

    /// The list row or open drop-down row the pad stands on, if it does.
    fn pad_in_rows(&self) -> Option<PadTarget> {
        self.pad_current().filter(|t| matches!(t.kind, PadKind::ListRow | PadKind::ComboRow))
    }

    /// Do LB / RB page (ISS8-LISTPAGE) rather than turn a tab (D54)? In an open drop-down — whose rows are all the pad can
    /// reach, so no tab could be turned — and in a list on a screen with no tab strip. Elsewhere they keep the tabs.
    fn pad_shoulders_page(&self) -> bool {
        match self.pad_in_rows() {
            Some(t) if t.kind == PadKind::ComboRow => true,
            Some(_) if self.pad_quick_list().is_some() => false,
            Some(_) => self.fe.layout_preview.as_ref().is_some_and(|l| l.tab_strips().is_empty()),
            None => false,
        }
    }

    /// The parts list row the pad stands on, with the buttons LB and RB press for it ([`pad_quick_buttons`]).
    pub(crate) fn pad_quick_list(&self) -> Option<(PadTarget, [&'static [&'static str]; 2])> {
        let t = self.pad_in_rows().filter(|t| t.kind == PadKind::ListRow)?;
        let accessor = self.fe.layout_preview.as_ref()?.widget_accessor(t.index)?;
        Some((t, pad_quick_buttons(&accessor)?))
    }

    /// LB (`which` 0) / RB (1) on a parts list row (PORT-DEVIATION D54, GitHub #37): a click on the row, which makes it the list's
    /// current one, then one on the button that is live for it, and the pad back on the row's place in the list — all three by the
    /// mouse's own path, so the rules are the buttons'. A section header of the shop's list, whose click folds the section, is left
    /// alone.
    fn pad_quick(&mut self, which: usize, event_loop: &LoopCtl) {
        let Some((row, buttons)) = self.pad_quick_list() else { return };
        let names = buttons[which];
        if names.is_empty() {
            return;
        }
        let accessor = self.fe.layout_preview.as_ref().and_then(|l| l.widget_accessor(row.index));
        if accessor.as_deref() == Some("Parts.AllParts") && (row.row == 0 || row.row == self.parts_header_b()) {
            return;
        }
        self.pad_click(&row, event_loop);
        let button = self.fe.layout_preview.as_ref().and_then(|l| {
            let named = l.widgets_named(names);
            l.pad_targets().into_iter().find(|t| t.kind == PadKind::Button && named.iter().any(|(i, _)| *i == t.index))
        });
        let Some(button) = button else { return };
        let (name, serial) = (self.fe.layout_name.clone(), self.fe.pad_serial);
        self.pad_click(&button, event_loop);
        if self.fe.pad_serial != serial || self.fe.layout_name != name {
            self.pad_remember(name, &row);
            return;
        }
        // the list may be shorter now: the row nearest to where the pad stood, else the pad stays on the button
        let off = |t: &PadTarget| (t.centre().1 - row.centre().1).abs();
        let back = self.fe.layout_preview.as_ref().and_then(|l| {
            l.pad_targets().into_iter().filter(|t| t.index == row.index && t.kind == PadKind::ListRow).min_by(|a, b| off(a).total_cmp(&off(b)))
        });
        if let Some(t) = back {
            self.pad_stand(&t);
            self.pad_aim(&t);
            // the description's screen may open only once this one has gone out: back on the row when it closes
            self.pad_remember(name, &t);
        }
    }

    /// Where the pad goes back to on the screen `name` after the screen a click there opens.
    fn pad_remember(&mut self, name: Option<String>, t: &PadTarget) {
        self.fe.pad_return = name.map(|n| (n, (t.index, t.row), t.centre()));
    }

    /// Back on a screen the pad left for another one it opened (`pad_return`): it stands where it stood.
    fn pad_come_back(&mut self) {
        if self.fe.pad_target.is_some() || self.fe.pad_return.as_ref().is_none_or(|(n, ..)| self.fe.layout_name.as_ref() != Some(n)) {
            return;
        }
        let Some((_, at, centre)) = self.fe.pad_return.take() else { return };
        (self.fe.pad_target, self.fe.pad_centre) = (Some(at), centre);
        let targets = self.fe.layout_preview.as_ref().map(|l| l.pad_targets()).unwrap_or_default();
        match self.pad_resolve(&targets) {
            Some(i) => {
                self.pad_stand(&targets[i]);
                self.pad_aim(&targets[i]);
            }
            None => self.fe.pad_target = None,
        }
    }

    /// A page up / down in the list or open drop-down the pad stands in (ISS8-LISTPAGE): as many row steps as the list
    /// shows rows, less one — so the row at the bottom comes to the top and one row of the old page stays in sight, the
    /// usual list-box page —, each scrolling at the end like a held Down, stopping at the list's first / last row. The
    /// original's lists take no key at all (`ListBox` / `FeComboBox` key slot 0x4D1B40, `controls.md` §4.171.8), so the
    /// rule is the port's own; the steps are the pad's row walk, whose scroll is the list's own (`scroll_list`,
    /// `set_combo_scroll_pos`).
    fn pad_page(&mut self, dir: PadDir) {
        let Some(t) = self.pad_in_rows() else { return };
        let shown = self.fe.layout_preview.as_ref().map_or(0, |l| l.pad_targets().iter().filter(|x| x.index == t.index && x.kind == t.kind).count());
        for _ in 0..pad_page_rows(shown) {
            let at = (self.fe.pad_target, self.fe.pad_centre);
            self.pad_move(dir, true);
            if (self.fe.pad_target, self.fe.pad_centre) == at {
                break;
            }
        }
    }

    /// The right stick's row in the list or open drop-down the pad stands in (ISS8-LISTPAGE): a row step that stops at the
    /// ends; held, it repeats fast (`MenuHold::FAST_EVERY`).
    fn pad_scroll(&mut self, dir: PadDir) {
        if self.pad_in_rows().is_some() {
            self.pad_move(dir, true);
        }
    }

    /// The target the pad stands on (or, for a mouse user, the one under the pointer).
    fn pad_current(&self) -> Option<PadTarget> {
        let l = self.fe.layout_preview.as_ref()?;
        let targets = l.pad_targets();
        let i = self.pad_resolve(&targets).or_else(|| l.hovered().and_then(|h| targets.iter().position(|t| t.index == h)))?;
        targets.get(i).cloned()
    }

    /// Left (-1) / Right (+1) on a widget a drag sets (PORT-DEVIATION D54, PAD-SLIDERS): the value moves through the
    /// code the mouse takes to the same place — the arrow buttons' `set_accessor` for a car set-up slider (one index a
    /// press, as the `CARSETTINGBUTTON` beside it), `set_accessor_fraction` for an indicator bar (a twentieth of its
    /// values, [`bar_step_index`]), the dead-zone setter's clamp for a handle, the chronicle slider's year index.
    fn pad_adjust(&mut self, t: &PadTarget, dir: i32) {
        match t.kind {
            PadKind::CarSlider => {
                if let Some(name) = self.fe.layout_preview.as_ref().and_then(|l| l.widget_accessor(t.index)) {
                    self.set_accessor(&name, dir);
                    self.bind_after_accessor();
                }
            }
            PadKind::Bar => {
                if let Some(name) = self.fe.layout_preview.as_ref().and_then(|l| l.widget_accessor(t.index)) {
                    let base = name.split_once('(').map(|(b, _)| b.trim()).unwrap_or(&name).to_string();
                    if let Some((v, lo, hi)) = self.range_value(&base) {
                        let n = (hi - lo + 1).max(1);
                        let to = bar_step_index(n, v - lo, dir);
                        self.set_accessor_fraction(&name, bar_fraction(n, to));
                        self.bind_indicator_bars();
                    }
                }
            }
            PadKind::DeadZone => {
                if self.fe.layout_preview.as_mut().is_some_and(|l| l.deadzone_pad_step(t.index, dir * DEADZONE_PAD_STEP)) {
                    self.pad_reaim(t);
                }
            }
            PadKind::ChronicleSlider => {
                let (cur, count) = self.chronicle_year_index();
                let want = (cur + dir).clamp(0, (count - 1).max(0));
                if want != cur {
                    self.fe.chronicle_year_idx = Some(want);
                    self.bind_chronicle_group();
                }
            }
            _ => {}
        }
    }

    /// The target again, from the current screen (its click point moved with a handle), and the pointer on it.
    fn pad_reaim(&mut self, t: &PadTarget) {
        let now = self.fe.layout_preview.as_ref().map(|l| l.pad_targets()).unwrap_or_default();
        if let Some(n) = now.iter().find(|x| x.index == t.index && x.kind == t.kind && (x.centre().0 - t.centre().0).abs() < 1.5 && (x.centre().1 - t.centre().1).abs() < 1.5).cloned() {
            self.pad_stand(&n);
            self.pad_aim(&n);
        }
    }

    /// The pad stands on `t`.
    fn pad_stand(&mut self, t: &PadTarget) {
        self.fe.pad_target = Some((t.index, t.row));
        self.fe.pad_centre = t.centre();
        // the pad has moved on here since the click that may have opened another screen
        if self.fe.pad_return.as_ref().is_some_and(|(n, ..)| self.fe.layout_name.as_ref() == Some(n)) {
            self.fe.pad_return = None;
        }
        if let Some(l) = self.fe.layout_preview.as_mut() {
            l.set_pad_mark(true);
        }
    }

    fn pad_find(&self, index: usize, row: usize) -> Option<PadTarget> {
        let targets = self.fe.layout_preview.as_ref()?.pad_targets();
        let i = self.pad_resolve(&targets)?;
        let _ = (index, row);
        targets.get(i).cloned()
    }

    /// Where the pad stands among `targets`: the same index and row **at the same place** — a tab click that
    /// opens a panel shifts the flattened indices of the widgets after it, so the place is what is kept — else
    /// the nearest target of the same kind within a couple of pixels.
    fn pad_resolve(&self, targets: &[PadTarget]) -> Option<usize> {
        let (index, row) = self.fe.pad_target?;
        let (px, py) = self.fe.pad_centre;
        let near = |t: &PadTarget| {
            let (x, y) = t.centre();
            (x - px).abs() < 1.5 && (y - py).abs() < 1.5
        };
        targets
            .iter()
            .position(|t| t.index == index && t.row == row && near(t))
            .or_else(|| targets.iter().position(|t| t.row == row && near(t)))
    }

    /// Put the virtual pointer on a target: the first of a few points inside it that the hit test
    /// really gives to the target (a widget drawn over part of it takes the others), else its click point.
    fn pad_aim(&mut self, t: &PadTarget) {
        let inset = |v: f32, a: f32| v + a.min(t.w.min(t.h) * 0.25);
        let points = [
            t.click,
            t.centre(),
            (inset(t.x, 4.0), inset(t.y, 4.0)),
            (t.x + t.w - 4.0f32.min(t.w * 0.25), inset(t.y, 4.0)),
            (inset(t.x, 4.0), t.y + t.h - 4.0f32.min(t.h * 0.25)),
            (t.x + t.w - 4.0f32.min(t.w * 0.25), t.y + t.h - 4.0f32.min(t.h * 0.25)),
        ];
        // rows of a drop-down lie outside the combo's own box: the row walk finds them, not the hit scan
        // and the timeline's cells by their own grid (`chronicle_cell`)
        let by_hit = !matches!(t.kind, PadKind::ComboRow | PadKind::ChronicleCell);
        let mut at = points[0];
        for p in points {
            self.fe.cursor = Some(p);
            self.fe_pointer_moved();
            if !by_hit || self.fe.layout_preview.as_ref().and_then(|l| l.hovered()) == Some(t.index) {
                at = p;
                break;
            }
        }
        if self.fe.cursor != Some(at) {
            self.fe.cursor = Some(at);
            self.fe_pointer_moved();
        }
        // and the old keyboard cursor follows, so a plain Enter after the pad lands on the same control
        if let Some(l) = self.fe.layout_preview.as_ref()
            && let Some(n) = l.controls().iter().position(|c| c.index == t.index)
        {
            self.fe.layout_sel = n;
        }
    }

    /// A click on a target: aim, press, release — the mouse's own path.
    fn pad_click(&mut self, t: &PadTarget, event_loop: &LoopCtl) {
        let serial = self.fe.pad_serial;
        let name = self.fe.layout_name.clone();
        self.pad_aim(t);
        // the target is taken away while the click runs, so the release's own `layout_key(Enter)` takes the
        // button's legacy path instead of clicking again
        self.fe.pad_target = None;
        self.fe_left_button(event_loop, true);
        self.fe_left_button(event_loop, false);
        // the screen is still the same one: the pointer stays where it was, and so does the pad
        if self.fe.pad_serial == serial && self.fe.layout_name == name && self.fe.layout_preview.is_some() {
            self.pad_stand(t);
            // a click that opened a panel shifted the indices after it: stand where the target now is
            let now = self.fe.layout_preview.as_ref().map(|l| l.pad_targets()).unwrap_or_default();
            match self.pad_resolve(&now) {
                Some(i) => self.pad_stand(&now[i]),
                // a drop-down's row was taken and the list closed: back on the combo itself
                None if t.kind == PadKind::ComboRow => match now.iter().find(|x| x.index == t.index && x.kind == PadKind::Combo).cloned() {
                    Some(c) => {
                        self.pad_stand(&c);
                        self.pad_aim(&c);
                    }
                    None => self.fe.pad_target = None,
                },
                None => self.fe.pad_target = None,
            }
            // a combo the click opened has its rows now: stand on the one it shows selected, else the first
            if self.fe.layout_preview.as_ref().is_some_and(|l| l.pad_targets().iter().any(|x| x.kind == PadKind::ComboRow)) {
                self.pad_enter_rows();
            }
        } else {
            self.fe.pad_target = None;
        }
        if t.kind == PadKind::ChronicleCell {
            self.pad_remember(name, t);
        }
    }

    /// An open drop-down just opened: the pad stands on its first visible row.
    fn pad_enter_rows(&mut self) {
        let Some(l) = self.fe.layout_preview.as_ref() else { return };
        let rows: Vec<PadTarget> = l.pad_targets().into_iter().filter(|t| t.kind == PadKind::ComboRow).collect();
        // the row the accessor has selected, when it is among the visible ones
        let current = rows.first().and_then(|t| l.list_current(t.index));
        let pick = rows.iter().find(|t| Some(t.row) == current).or(rows.first()).cloned();
        if let Some(t) = pick {
            self.pad_stand(&t);
            self.pad_aim(&t);
        }
    }

    /// A direction key: the neighbour in that direction ([`pad_step`]); inside a list or an open drop-down the rows
    /// first, scrolling at the ends. `held` (a repeat, a page): no wrap round the screen, no leaving a list at its end.
    fn pad_move(&mut self, dir: PadDir, held: bool) {
        let Some(l) = self.fe.layout_preview.as_ref() else { return };
        let targets = l.pad_targets();
        if targets.is_empty() {
            return;
        }
        let hovered = l.hovered();
        let cur = self
            .pad_resolve(&targets)
            // a mouse user's pointer counts as where the pad stands
            .or_else(|| hovered.and_then(|h| targets.iter().position(|t| t.index == h)));
        let Some(cur) = cur else {
            // nowhere yet: the first place in reading order
            if let Some(i) = pad_start(&targets) {
                let t = targets[i].clone();
                self.pad_stand(&t);
                self.pad_aim(&t);
            }
            return;
        };
        let from = targets[cur].clone();
        let strips = if from.kind == PadKind::Tab { self.fe.layout_preview.as_ref().map(|l| l.tab_strips()).unwrap_or_default() } else { Vec::new() };
        let next: Option<PadTarget> = match pad_step(&targets, &strips, cur, dir, held) {
            PadStep::To(t) => Some(t),
            PadStep::Stay => None,
            PadStep::ScrollRows { step, first, before } => {
                // an end: scroll a row at a time until a new row comes in (rows of unequal height — the car drop-down's
                // pictures — can take more than one), and stand on it
                let rows_now = |app: &Self| -> Vec<PadTarget> {
                    app.fe
                        .layout_preview
                        .as_ref()
                        .map(|l| l.pad_targets().into_iter().filter(|t| t.index == from.index && t.kind == from.kind).collect())
                        .unwrap_or_default()
                };
                let span = |v: &[PadTarget]| (v.first().map(|t| t.row), v.last().map(|t| t.row));
                let (mut after, mut moved, mut scrolled, mut prev) = (Vec::new(), false, 0, before);
                while scrolled < 64 {
                    if let Some(l) = self.fe.layout_preview.as_mut() {
                        if from.kind == PadKind::ComboRow {
                            l.set_combo_scroll_pos(from.index, (first + (scrolled + 1) * step).max(0));
                        } else {
                            l.scroll_list(from.index, step);
                        }
                    }
                    after = rows_now(self);
                    if span(&after) == prev {
                        // the scroll held (the list's end): nothing changed
                        break;
                    }
                    scrolled += 1;
                    moved = pad_rows_moved(before, &after, step);
                    if moved || after.is_empty() {
                        break;
                    }
                    prev = span(&after);
                }
                if !moved && (scrolled > 0 || from.kind == PadKind::ComboRow) {
                    // scrolled past the last row (the scrollbar's range runs one over: no row came in, or none is left): back
                    if let Some(l) = self.fe.layout_preview.as_mut() {
                        if from.kind == PadKind::ComboRow {
                            l.set_combo_scroll_pos(from.index, first);
                        } else {
                            for _ in 0..scrolled {
                                l.scroll_list(from.index, -step);
                            }
                        }
                    }
                }
                pad_after_scroll(&targets, &from, dir, moved, &after, held)
            }
        };
        if let Some(t) = next {
            self.pad_stand(&t);
            self.pad_aim(&t);
        }
    }

    /// B: the keyboard's `b` — the bottom bar's back where it is enabled; a dialog's "no" and an open
    /// drop-down's closing come first, and a screen whose bottom bar has no back falls to its own
    /// leaving button (one with the `GOBACK` callback, `GOBACKNOVALIDATION` on the car set-up's part description, or a destination with a negative `offset`: the overlay's close).
    fn pad_back(&mut self, event_loop: &LoopCtl) {
        // an open drop-down closes unchanged, as a click away from it does (0x4C6E2E: sound 3)
        let open = self.fe.layout_open_combo.or_else(|| self.fe.layout_preview.as_ref().and_then(|l| l.open_combo()));
        if let Some(i) = open {
            self.fe_sound(3);
            self.fe.layout_open_combo = None;
            if let Some(l) = self.fe.layout_preview.as_mut() {
                l.set_open_combo(None);
            }
            if let Some(t) = self.fe.layout_preview.as_ref().and_then(|l| l.pad_targets().into_iter().find(|t| t.index == i && t.kind == PadKind::Combo)) {
                self.pad_stand(&t);
                self.pad_aim(&t);
            }
            return;
        }
        if self.fe_callback_key(0x62) || self.fe_manager_key(0x62, event_loop) {
            return;
        }
        let Some(l) = self.fe.layout_preview.as_ref() else { return };
        let controls = l.controls();
        let usable = |c: &&nfs_game::layout::Control| !l.widget_disabled(c.index);
        // the screen's own back button first, then a button that closes its layer
        let leave = controls
            .iter()
            .filter(usable)
            .find(|c| matches!(c.callback.as_deref(), Some("GOBACK" | "GOBACKNOVALIDATION")))
            .or_else(|| controls.iter().filter(usable).find(|c| c.destination.is_some() && c.offset < 0))
            .cloned();
        if let Some(c) = leave
            && let Some(t) = l.pad_targets().into_iter().find(|t| t.index == c.index)
        {
            self.pad_click(&t, event_loop);
        }
    }

    /// A bottom-bar key (Start, Y): the button by its name, when the bar has it enabled — and, for the
    /// race, when the screen can start one.
    fn pad_bottom(&mut self, name: &str, event_loop: &LoopCtl) {
        let Some(b) = self.fe.layout_bottom.as_ref() else { return };
        let Some((index, _)) = b.widgets_named(&[name]).first().copied() else { return };
        if b.widget_disabled(index) {
            return;
        }
        let Some(c) = b.controls().into_iter().find(|c| c.index == index) else { return };
        if name == "ID_PLAYGAMEBUTTON" && !self.fe.layout_preview.as_ref().is_some_and(|l| l.can_play()) {
            return;
        }
        self.fe_bottom_callback(c.callback.as_deref(), event_loop);
    }

    /// LB / RB: the previous / next tab of the strip the pad stands in (else the outermost strip).
    ///
    /// PORT-DEVIATION D54 (ISS8-LBRB): a press while a tab change is still under way (the old panel going out, the new
    /// tab pending) first finishes that change at once ([`nfs_game::layout::LayoutScreen::finish_tab_change`]: the old
    /// panel down, the new one current and coming in), then turns from the new tab — so RB pressed three times quickly
    /// moves three tabs. Without the cut the press would find the old tab still current and send its panel out again
    /// (0x4CFF30). A mouse click on a tab and the keyboard keep the original's timing.
    fn pad_tab(&mut self, step: i32, event_loop: &LoopCtl) {
        if self.fe.layout_preview.as_mut().is_some_and(|l| l.finish_tab_change()) {
            tracing::debug!(step, "front end: pad tab press finished the tab change under way");
        }
        let Some(l) = self.fe.layout_preview.as_ref() else { return };
        let strips = l.tab_strips();
        let stand = self.fe.layout_preview.as_ref().and_then(|l| self.pad_resolve(&l.pad_targets())).map(|i| l.pad_targets()[i].index);
        // the strip the pad stands on; off the tabs, the innermost strip on show (the graphics panel's sub-tabs
        // while the pad is in the panel); the outer strip again once the pad is back on one of its tabs
        let by_tab = strips.iter().find(|s| stand.is_some_and(|x| s.tabs.contains(&x)));
        let Some(strip) = by_tab.or_else(|| strips.iter().max_by_key(|s| s.depth)).cloned() else { return };
        let tabs = strip.tabs;
        let at = strip.current.or_else(|| tabs.iter().position(|t| Some(*t) == stand)).unwrap_or(0) as i32;
        let to = at + step;
        if to < 0 || to as usize >= tabs.len() {
            return;
        }
        let want = tabs[to as usize];
        if let Some(t) = l.pad_targets().into_iter().find(|t| t.index == want) {
            self.pad_click(&t, event_loop);
        }
    }

    /// A key while a dialog is up: Up / Down (and Left / Right) walk its buttons, A presses the one the pointer
    /// is on — the only button of a one-button dialog needs no walk —, B presses the last (the "no" /
    /// "cancel"). Through the pointer, like the mouse: the dialog's slot 8 hovers, its slot 9 answers.
    fn pad_dialog_key(&mut self, key: MenuKey) {
        let Some(l) = self.fe.layout_preview.as_ref().or(self.fe.layout_bottom.as_ref()) else { return };
        let Some((d, _)) = self.fe.dialog.as_ref() else { return };
        let th = l.dialog_text_height(&d.text);
        let n = d.buttons.len();
        if n == 0 {
            return;
        }
        let hovered = d.buttons.iter().position(|b| b.hovered);
        let centres: Vec<(f32, f32)> = (0..n)
            .map(|i| {
                let (x, y, w, h) = d.button_rect(i, th);
                (x + w * 0.5, y + h * 0.5)
            })
            .collect();
        let aim = |app: &mut Self, i: usize| {
            app.fe.cursor = Some(centres[i]);
            app.fe_pointer_moved();
        };
        match key {
            MenuKey::Up | MenuKey::Left | MenuKey::Down | MenuKey::Right => {
                let back = matches!(key, MenuKey::Up | MenuKey::Left);
                let to = match hovered {
                    // the first key lands on the safe answer: the last button ("no" / "cancel")
                    None => n - 1,
                    Some(h) if back => (h + n - 1) % n,
                    Some(h) => (h + 1) % n,
                };
                aim(self, to);
            }
            MenuKey::Enter => {
                if let Some(i) = hovered.or((n == 1).then_some(0)) {
                    aim(self, i);
                    self.pad_press_release();
                }
            }
            MenuKey::Back => {
                aim(self, n - 1);
                self.pad_press_release();
            }
            _ => {}
        }
    }

    /// A press and a release of the left button where the virtual pointer stands (a dialog's, which has
    /// no event loop of its own to hand on).
    fn pad_press_release(&mut self) {
        // the dialog's release (slot 9, 0x515130) is all that runs: `fe_left_button` hands it the event first
        if let Some((d, _)) = self.fe.dialog.as_mut()
            && let Some(s) = d.release()
        {
            self.fe_sound(s as usize);
        }
    }
}

impl App {
    /// The widgets' side of a pointer move, from `self.fe.cursor`: the hover (and its sound), the dialog's
    /// buttons, the scrollbar drags. The real `CursorMoved` runs it, and so does the pad's virtual pointer.
    pub(crate) fn fe_pointer_moved(&mut self) {
        // **`FEControl::onMouseEnter` 0x4C7B90 plays sound 6** through slot 23 (0x4C7A30):
        // on entering a widget whose state is now `"hover"` (the string compare at
        // 0x4C7BD9), that was not hovered already (0x4C7BA5) and is not disabled (bit 0x10,
        // 0x4C7C18). Not carried: 0x4C7C1C's accessor-driven disable (0x4E08E0), which
        // this port does not model (§4.110).
        // the move event is 0x4D2850's to drop as well: while it does, only the cursor
        // sprite follows the device (0x4D32DB); the widgets keep the pointer they had
        if self.fe_input_swallowed() {
            let at = self.fe.cursor;
            if let Some(l) = self.fe.layout_preview.as_mut() {
                l.set_pointer(at);
            }
            if let Some(b) = self.fe.layout_bottom.as_mut() {
                b.set_pointer(at);
            }
            return;
        }
        if let (Some(l), Some((cx, cy))) = (self.fe.layout_preview.as_mut(), self.fe.cursor) {
            l.set_cursor(Some((cx, cy)));
        }
        // a dialog's buttons take the pointer too (slot 8, 0x515060)
        if let (Some((d, _)), Some((cx, cy)), Some(l)) = (self.fe.dialog.as_mut(), self.fe.cursor, self.fe.layout_preview.as_ref().or(self.fe.layout_bottom.as_ref())) {
            let th = l.dialog_text_height(&d.text);
            let sounds = d.pointer(cx, cy, th);
            for s in sounds {
                self.fe_sound(s as usize);
            }
        }
        let now = self.fe.layout_preview.as_ref().and_then(|l| l.hovered());
        if now != self.fe.last_hover {
            self.fe.last_hover = now;
            if let (Some(i), Some(l)) = (now, self.fe.layout_preview.as_ref()) {
                let controls = l.controls();
                // same gate as `fe_sprites`'s `sel`: the keyboard cursor is not the
                // original's `selected` flag until Up/Down has actually moved it
                let sel = controls
                    .get(self.fe.layout_sel.min(controls.len().saturating_sub(1)))
                    .map(|c| c.index)
                    .filter(|_| self.fe.layout_nav_used);
                if l.state_name(i, sel).as_deref() == Some("hover") && !l.widget_disabled(i) {
                    self.fe_sound(6);
                }
            }
        }
        // The knob drag of an open combo's or a list box's `FeListScrollBar` — `FeScrollBar`'s slot 8
        // 0x4D0F20 arithmetic on `combo_scroll_track`'s numbers (§4.90's bar, not `NFS5.VerticalSlider`'s).
        // User report 2026-09-30 (b). Shared with the `NFS_FE_CLICKS=drag:…` diagnostic.
        self.fe_apply_combo_drag();
        // `NFS5.ColorBox`'s slot 8, 0x4C4830: while the editor is up the widget holds the
        // capture, so every move reaches it, and it drags the hue, the saturation or the
        // luminance whenever a button is held (§4.66)
        if let (Some(l), Some((cx, cy))) = (self.fe.layout_preview.as_mut(), self.fe.cursor) {
            l.picker_move(cx, cy);
            l.deadzone_drag(cx, cy);
        }
        if self.fe.layout_preview.as_ref().is_some_and(|l| l.open_picker().is_some()) {
            self.store_picker_wells();
            // slot 8 (0x4C4830) reaches the same tail as the press, only while a button
            // is held (0x5299C0), and tells the accessor again (0x4C493B)
            if self.fe.mouse_down {
                self.picker_tell_accessor();
            }
        }
        // the open drop-down's scrollbar tracks the pointer so its arrows can show their
        // hovered frame — `[this+0xEC]`, which 0x4DB2F0 writes on every move (§4.101)
        if let Some((cx, cy)) = self.fe.cursor {
            let at = self.fe.layout_preview.as_ref().and_then(|l| l.combo_scroll_at(cx, cy));
            let held = self.fe.mouse_down;
            if let Some(l) = self.fe.layout_preview.as_mut() {
                l.set_combo_scroll(at.map(|(i, r)| (i, r, held)));
            }
        }
        if let Some((cx, cy)) = self.fe.cursor
            && let Some(l) = self.fe.layout_preview.as_mut()
        {
            l.picture_drag_to(cx, cy);
        }
        if self.fe.bar_grab.is_some()
            && let Some((cx, cy)) = self.fe.cursor
            && let Some((_, name, f)) = self.fe.layout_preview.as_ref().and_then(|l| l.bar_at(cx, cy))
        {
            self.set_accessor_fraction(&name, f);
            // the bar's draw reads its accessor every frame (0x4CA724); the port's fill is set
            // at bind time, so set it again
            self.bind_indicator_bars();
        }
    }
}
