//! The pointer over a screen: a widget's drawn state, the hover's scan, the claims between the embedded layouts (`LayoutScreen`).

use super::*;

impl LayoutScreen {
    /// The state whose part list a draw ending in **0x525830** walks (`[[this+0xD4]] +
    /// 0x525570()·4`, 0x525876…0x525886): [`state_for`](Self::state_for) when the template
    /// carries that state. Settled 2026-09-28: a name the template lacks (the port's keyboard
    /// `selected` on a class with no `[state.selected]`) leaves the list as it was — 0x5271F0
    /// finds no entry and copies nothing (0x527214, confirmed by reading it: the "not found" arm
    /// jumps straight past the `memmove` at 0x527216…0x527263) — so the object goes on drawing
    /// whichever state it last *did* find an entry for, however many ticks ago that was, not the
    /// `.lay` block's static `state=`. `last_drawn_state` is that per-widget memory; before the
    /// first successful match it falls back to the `.lay` block's `state=`, since that is what a
    /// freshly-bound widget's part list holds before any draw has run.
    pub(super) fn drawn_state(&self, e: &nfs_formats::lay::Element, i: usize, selected: Option<usize>, hovered: Option<usize>) -> String {
        let live = self.state_for(e, i, selected, hovered);
        match self.controls.get(&e.class) {
            Some(c) if c.has_state(live) => {
                self.last_drawn_state.borrow_mut().insert(i, live.to_string());
                live.to_string()
            }
            _ => self
                .last_drawn_state
                .borrow()
                .get(&i)
                .cloned()
                .unwrap_or_else(|| e.get("state").unwrap_or("normal").to_string()),
        }
    }

    /// `focused` is reached here by holding the button down over a widget whose class takes focus
    /// on the press (§4.40, `can_press_at`) — for `NFS5.CARSETTINGBUTTON` that is `picseldown` at
    /// `data.seldownindex`, the pressed art. `focusedhover` needs `[+0x110] & 0x80`, which no
    /// shipped template of those three sets, so the cascade falls to `focused`.
    pub(super) fn state_for<'a>(&self, e: &'a nfs_formats::lay::Element, i: usize, selected: Option<usize>, hovered: Option<usize>) -> &'a str {
        // a widget that has the mouse keeps its pressed look wherever the pointer goes (§4.57)
        let hot = hovered == Some(i) || self.capture == Some(i);
        // 0x4C831E comes second, after `hidden` and before everything else (§4.110), and a
        // disabled widget shows `[state.disabled]` whatever the pointer is doing
        // a covered screen (§4.147) disables it the same way — but `hidden` is tested first, so a
        // widget the screen has hidden stays hidden under a dialog
        if (self.disabled_flags.contains(&i) || (self.covered && !self.is_hidden(i)))
            && self.controls.get(&e.class).is_some_and(|c| c.has_state("disabled"))
        {
            return "disabled";
        }
        // `data.alwaysfocused` (read at 0x4CC537 into `[this+0x156]`): the input box's bind calls
        // `setFocused` outright when it is set (0x4CC56E…0x4CC570), so the box is focused with no
        // pointer involved at all. Two shipped screens use it, `accountlogin` and `createplayer`.
        if self.attr_num(e, "alwaysfocused").unwrap_or(0.0) != 0.0 || self.open_combo == Some(i) || self.focused.contains(&i) {
            // 0x4C835E comes before 0x4C839A: a focused widget that is also hovered takes
            // `focusedhover` when its template has one (§4.110)
            if hot && self.controls.get(&e.class).is_some_and(|c| c.has_state("focusedhover")) {
                return "focusedhover";
            }
            return "focused";
        }
        // **`NFS5.CAMERASELECT` highlights the camera that is on.** Its bind takes three
        // accessors, not one: `data.accessornum` into `[this+0x14C]` (0x4BF2C7), `Camera.Current`
        // into `[+0x140]` (0x4BF2DB) and `Camera.<accessornum + 1>` into `[+0x144]` — the four
        // arms at 0x4BF2F8, 0x4BF32C, 0x4BF35F and 0x4BF392. Its draw 0x4BF410 then asks the
        // first of those for its value and compares:
        //
        // ```text
        // 0x4BF428  v = [this+0x140]->slot10()
        // 0x4BF42B  v == [this+0x14C] -> setState("highlighty")   (0x4BF433, 0x4C7970)
        // 0x4BF441  else the ordinary state
        // ```
        //
        // and `CameraSelect.ctr`'s `[state.highlighty]` swaps `bg` for `hbg`. The four shipped
        // widgets are `cameras.lay`'s, carrying `accessornum` 0…3 and `text` 1…4. §4.89.
        if self.classes[i] == WidgetClass::CameraSelect
            && self.attr_num(e, "accessornum").unwrap_or(-1.0) == self.camera_current as f64
            && self.controls.get(&e.class).is_some_and(|c| c.has_state("highlighty"))
        {
            return "highlighty";
        }
        // **`NFS5.CAMERAPICTURE`'s draw 0x4BF870**: `[this+0x144]` (`data.picturenum`) is compared
        // with each of `Camera.1 … Camera.4` (the loop 0x4BF883…0x4BF89D over `[this+0x154 … 0x160]`,
        // slot 10) and, when any one holds it and the widget is not focused (0x4BF8A5 `0x4C7DD0`,
        // `[+0x10C] & 0x40` — set only by 0x4C7D70 for a widget whose `[+0x110]` has 0x40, which
        // the base ctor 0x4C7480 clears and the base bind 0x4C7530 never sets), the state is
        // `highlighty` (0x4BF8AE, `0x4C7970` at 0x4BF8B5); otherwise the ordinary one (0x4BF8BE
        // `0x4C7B70`, 0x4BF8C9 `0x4C7A00`)
        if self.classes[i] == WidgetClass::CameraPicture
            && self.camera_list.iter().any(|&v| f64::from(v) == self.attr_num(e, "picturenum").unwrap_or(-1.0))
            && self.controls.get(&e.class).is_some_and(|c| c.has_state("highlighty"))
        {
            return "highlighty";
        }
        if hot && self.pressed && self.can_press_at(i) {
            if self.controls.get(&e.class).is_some_and(|c| c.has_state("focusedhover")) {
                return "focusedhover";
            }
            return "focused";
        }
        // 0x4C83C1 and 0x4C83EE: the `selected` flag, `[this+0x10C] & 8`. The port's own
        // keyboard cursor stands in for it where nothing else sets it (§4.110).
        if selected == Some(i) || self.selected_flags.contains(&i) {
            if hot && self.controls.get(&e.class).is_some_and(|c| c.has_state("selectedhover")) {
                return "selectedhover";
            }
            return "selected";
        }
        if hot && self.can_hover_at(i) {
            return "hover";
        }
        match e.get("state").unwrap_or("normal") {
            "selected" if self.unselected.contains(&i) => "normal",
            s => s,
        }
    }

    /// A release on a tab button — `FERadioItem`'s slot 9, **0x4D0290**: the widget's window's
    /// own parent (`[[this+0xD0]+0xD0]`) cast to `FERadioGroup` (0x5A134B with 0x5D9030) and, when
    /// it is one, its slot 29 **0x4CFF30** with this button; then sound 5 (0x4AADB0) whatever the
    /// cast gave — the caller plays it. Answers whether `index` is a tab button.
    ///
    /// 0x4CFF30: the button already current (`[group+0x154]`) does nothing; otherwise the current
    /// one's slot 28 **0x4D0310** hides its panel (0x4CEC50) and the button becomes the pending one
    /// `[group+0x158]`, which the group's tick **0x4CFEB0** makes current — its slot 27 **0x4D02E0**:
    /// the `selected` flag (0x4C7D00), the panel's load (+0x6C, 0x4CEA90) and show (0x4CEC60) —
    /// once the old button is no longer selected and the panel's screen is neither going out
    /// (0x4E0E00 ≠ 3) nor closed (0x4E0E10) — `tick_panels`. So the old panel goes out and only
    /// then does the new one come in. (history: `game-history.md` §21.3)
    /// A button's `panel` names a `NFS5.PANEL` of the screen that holds the strip
    /// (0x4D01F0 looks it up three windows up).
    pub fn tab_click(&mut self, r: &mut Renderer, paths: &GamePaths, index: usize) -> bool {
        // ISS36-VRAM-LEAK: what it makes is the screen's own (given back when the screen is dropped)
        self.own(r, |s, r| s.tab_click_owned(r, paths, index))
    }

    pub(super) fn tab_click_owned(&mut self, r: &mut Renderer, paths: &GamePaths, index: usize) -> bool {
        let Some((k, j)) = self.route(index) else { return false };
        let is_tab = |c: &str| c == "NFS5.TABBUTTON" || c == "NFS5.GRAPHICTABBUTTON";
        let strip_here = self.layout.elements.get(k).is_some_and(|e| e.class == "NFS5.RADIOGROUP")
            && self.groups.get(&k).is_some_and(|g| g.layout.elements.get(j).is_some_and(|e| is_tab(&e.class)));
        if !strip_here {
            // deeper: a strip inside a panel this screen holds
            return match self.groups.get_mut(&k) {
                Some(g) => g.tab_click(r, paths, j),
                None => false,
            };
        }
        let (old, new_panel, old_panel) = {
            let g = &self.groups[&k];
            let current = g.layout.elements.iter().enumerate().find(|(n, e)| {
                is_tab(&e.class) && (g.selected_flags.contains(n) || (e.get("state") == Some("selected") && !g.unselected.contains(n)))
            });
            let old = current.map(|(n, _)| n);
            if old == Some(j) {
                return true;
            }
            let panel_of = |n: usize| g.layout.elements.get(n).and_then(|e| e.get("panel")).filter(|p| !p.is_empty()).map(str::to_string);
            (old, panel_of(j), old.and_then(panel_of))
        };
        // 0x4CFF30: the current button's slot 28, 0x4D0310, hides its panel (0x4CEC50, the
        // sub-screen's +0x7C: out), and the button becomes the pending one
        if let Some(i) = old_panel.and_then(|p| self.panel_index(&p))
            && !self.closed.contains(&i)
            && let Some(p) = self.groups.get_mut(&i)
        {
            p.transition_out();
        }
        self.pending_tab = Some((k, j));
        // the new panel's layout, loaded now so the strip's tick can open it (0x4CEA90)
        if let Some(p) = new_panel
            && let Some(i) = self.panel_index(&p)
            && !self.groups.contains_key(&i)
        {
            self.set_panel(r, paths, &p, true);
            self.closed.insert(i);
        }
        let _ = old;
        true
    }

    /// Put the pointer somewhere, in design coordinates, or take it away.
    ///
    /// `RE/notes/controls.md` §4.39: the front end is mouse-driven, and hover is a **flag** —
    /// bit **0x04** of `[widget+0x10C]`, set by the base vtable's slot 6 (0x4C7B90) and cleared by
    /// slot 7 (0x4C7C50), each of which then re-runs `updateState` (0x4C82A0) to turn the flags
    /// into the state name the widget draws.
    /// Tooling: move the pointer for a scripted click (`NFS_FE_CLICKS`), even while
    /// `NFS_FE_CURSOR` parks the live one.
    pub fn script_cursor(&mut self, at: Option<(f32, f32)>) {
        self.pointer = None;
        self.place_cursor(at);
    }

    pub fn set_cursor(&mut self, at: Option<(f32, f32)>) {
        // a still parked its own pointer with `NFS_FE_CURSOR`; the live one must not clobber it
        if crate::config::cfg().nfs_fe_cursor.as_str().is_some() {
            return;
        }
        self.pointer = None;
        self.place_cursor(at);
    }

    /// PORT-DEVIATION D54: whether the pointer is the pad's virtual one (`FeState::pad_target`).
    pub fn set_pad_mark(&mut self, on: bool) {
        self.pad_mark = on;
        for g in self.groups.values_mut() {
            g.set_pad_mark(on);
        }
    }

    /// Move only the cursor sprite: the widgets keep the pointer they last saw. What the front end
    /// does while 0x4D2850 swallows its input (a screen in transition, the room busy): the move
    /// events never reach the windows, whose hover `[+0x110]` / `[+0x114]` stay put (0x5289D9),
    /// while the cursor draw reads the device (0x4D32DB).
    pub fn set_pointer(&mut self, at: Option<(f32, f32)>) {
        if crate::config::cfg().nfs_fe_cursor.as_str().is_some() {
            return;
        }
        self.pointer = Some(at);
    }

    /// 0x4E0DE0 — `[+0x12C]` is 1 or 3: this screen, or the background it carries (`[fe+0xE4]`
    /// in the original, which the port keeps per screen), is sliding in or out.
    pub fn in_transition(&self) -> bool {
        let moving = |t: Transition| matches!(t, Transition::In { .. } | Transition::Out { .. });
        moving(self.transition) || self.background.as_ref().is_some_and(|b| moving(b.transition))
    }

    /// Hand every group the pointer in **its own** coordinates. `embedded` draws a panel's
    /// sub-layout offset by the panel's position, because 0x4CEBC0 hands the loaded screen the
    /// panel's place (§4.12) — so the hit test inside it has to move the same way.
    pub(super) fn place_cursor(&mut self, at: Option<(f32, f32)>) {
        self.cursor = at;
        let offsets: Vec<(usize, (f32, f32))> = self
            .groups
            .keys()
            .copied()
            .filter_map(|k| self.layout.elements.get(k).map(|e| (k, self.position_of(e))))
            .collect();
        for (k, (gx, gy)) in offsets {
            let inner = at.map(|(x, y)| (x - gx, y - gy));
            if let Some(g) = self.groups.get_mut(&k) {
                g.place_cursor(inner);
            }
        }
        self.claim_pointer();
    }

    /// Hand the pointer to the one panel the window's hit test picked and take it from the
    /// others — `place_cursor`'s tail, and run every frame too (`advance_transition`), because a
    /// still parks the pointer in every group as it is built and `set_cursor` then never runs.
    pub(super) fn claim_pointer(&mut self) {
        // **Only the child the window's hit test picked sees the pointer** (EV3, 2026-10-01).
        // `Window::handleEvent`'s move arm 0x5289D9 asks `hitTest` 0x528C00 (the **first** child
        // whose slot 19 says it contains the point; a panel's is 0x4CEE70, "any of my children
        // does") and sends the enter (type 5, 0x528A51…0x528A70) and then the move itself
        // (0x528AB3…0x528AC8) to **that child alone** — every later sibling gets neither, so a
        // panel that comes after the hit one never hovers anything under the same point. The group
        // loop above handed each panel the pointer in its own coordinates whatever its siblings
        // held, so `Options`' tab strip (`optiontabs`, a later section than the five panels) lit
        // the oval wedge under a sub-tab button of the graphics panel that had the hit — and the
        // click, which goes to the hit (`hovered`), landed on the button.
        //
        // A panel that holds the window's capture (an open combo 0x528CB0, a drag, a held
        // `NFS5.DEADZONE`) keeps receiving the move: 0x528AB3 sends it to the captured widget
        // first (`[this+0x120]`, §4.57).
        //
        // **The leave (type 6) to the former hit IS forwarded** (N04, read 2026-10-02, replaces
        // the earlier reading that said it was not): 0x5289B0's move arm sends type 6 to the old
        // `[window+0x110]` through its slot 3 (0x528A16…0x528A2D); for a panel that is
        // `FEPanel::handleEvent` **0x4CEB30** — types 5 and 6 (0x4CEB51…0x4CEB59) take the
        // sub-window's stored pointer `[sub+0x114]` (0x529030), hit-test it (0x528C00, the first
        // child whose slot 19 contains it) and hand the event to **that child** (0x4CEB80), which
        // is the child that hovered (the pointer was stored by the same move that set it); a child
        // that is itself a panel does the same one level down, and with no child there it goes to
        // the base 0x525F80 (0x4CEB8E). 0x525F80's type-6 arm calls slot 7 (0x4C7C50, +0x1C),
        // the hover clear. So the former hit's children lose their hover — which is what `denied`
        // does (the panel keeps the pointer it was handed but hovers nothing, nested panels
        // included, `hovered_scan_owner`). The one thing the original leaves behind is the
        // sub-window's own `[+0x110]`, which only suppresses an enter to the same child on the
        // next move; the panel's own enter (type 5, same forward) re-sets it, so no draw differs.
        if self.cursor.is_some() {
            // the scan must see every panel's own answer, not last frame's denial of it
            self.clear_denied();
            let owner = self.hovered_scan_owner().and_then(|(_, g)| g);
            for (k, g) in self.groups.iter_mut() {
                g.denied = Some(*k) != owner && !g.holds_pointer();
            }
        }
    }

    /// Diagnostic for over a grid of design-space points, where the first-hit
    /// widget changes between the old hoverable-only stand-in (`narrow_hit`) and the scan as the
    /// original runs it (every class by its own slot 19, 0x528C00 / 0x4CEE70), as `class -> class`
    /// pairs with a count and one sample point.
    pub fn hit_sweep(&mut self) -> Vec<String> {
        fn set_narrow(s: &mut LayoutScreen, n: bool) {
            s.narrow_hit = n;
            for g in s.groups.values_mut() {
                set_narrow(g, n);
            }
        }
        fn class_at(s: &LayoutScreen, i: usize) -> String {
            if i < s.layout.elements.len() {
                return s.layout.elements[i].class.clone();
            }
            let mut keys: Vec<usize> = s.groups.keys().copied().collect();
            keys.sort_unstable();
            let mut base = s.layout.elements.len();
            for k in keys {
                let span = s.groups[&k].span();
                if i < base + span {
                    return class_at(&s.groups[&k], i - base);
                }
                base += span;
            }
            "?".into()
        }
        let mut seen: std::collections::BTreeMap<String, (usize, (i32, i32))> = Default::default();
        let mut y = 0;
        while y <= 480 {
            let mut x = 0;
            while x <= 640 {
                self.place_cursor(Some((x as f32, y as f32)));
                set_narrow(self, true);
                let a = self.hovered_scan_owner().map(|(i, _)| i);
                set_narrow(self, false);
                let b = self.hovered_scan_owner().map(|(i, _)| i);
                if a != b {
                    let ca = a.map_or("-".to_string(), |i| class_at(self, i));
                    let cb = b.map_or("-".to_string(), |i| class_at(self, i));
                    seen.entry(format!("{ca} -> {cb}")).or_insert((0, (x, y))).0 += 1;
                }
                x += 2;
            }
            y += 2;
        }
        seen.into_iter().map(|(k, (n, (x, y)))| format!("{k}  x{n} e.g. ({x},{y})")).collect()
    }

    /// Lift every panel's denial, nested ones included.
    pub(super) fn clear_denied(&mut self) {
        for g in self.groups.values_mut() {
            g.denied = false;
            g.clear_denied();
        }
    }

    /// Whether this screen has taken the window's capture — an open combo, a held press on a
    /// widget that takes focus (the capture is the focus, §4.57), a scrollbar or picture drag —
    /// so that its pointer events do not depend on the hit test.
    pub(super) fn holds_pointer(&self) -> bool {
        self.capture.is_some()
            || self.any_open_combo().is_some()
            || self.combo_scroll.is_some()
            || self.picture_drag.is_some()
            || self.groups.values().any(|g| g.holds_pointer())
    }

    /// Whether this class can hover at all: 0x4C7B90 sets the bit only when `[this+0x110] & 4`,
    /// and that mask is built from the template's own state list (0x4C7784, 0x4C7800) — so it is
    /// exactly "the `.ctr` has a `[state.hover]`". Checked against the classes whose draws gate
    /// something on hover: all seven have one, and `BevelOptionBox.ctr`, whose bevel is *not*
    /// gated, has none.
    pub(super) fn can_hover_at(&self, i: usize) -> bool {
        self.hoverable[i]
    }

    /// Hold the left button down, or let it up.
    ///
    /// `RE/notes/controls.md` §4.40: `EventPump::poll` 0x529700 stamps a `MouseButtonEvent` with
    /// type **4** when the button goes down and **8** when it comes up (0x529806), and
    /// `Control::handleEvent` 0x525F80 sends them to **slot 5** and **slot 9**.
    pub fn set_pressed(&mut self, down: bool) {
        self.pressed = down;
        // §4.57: a widget that takes focus takes the mouse with it (0x4C8486 → 0x528CB0), and
        // `Window::handleEvent`'s button arm then hands it every button event wherever the pointer
        // is (0x528AD5). The classes that take focus on the press are §4.40's three.
        self.capture = if down {
            self.hovered().filter(|i| self.layout.elements.get(*i).is_some_and(|_| self.can_press_at(*i)))
        } else {
            None
        };
        for g in self.groups.values_mut() {
            g.set_pressed(down);
        }
    }

    /// The classes that take **focus on the press** — the ones whose slot 5 calls
    /// `FeWidget::setFocused` 0x4C7D70, which is what makes the held-down art appear:
    /// `NFS5.CARSETTINGBUTTON` at 0x4C1F6C, `NFS5.DEADZONE` at 0x51BB83 and
    /// `NFS5.GouraudIndicatorBar` at 0x4CA556. The other three callers
    /// (`NFS5.CAMERAPICTURE` 0x4BF9BF, `NFS5.3DCAR` 0x4C1002, `NFS5.CONTROLLERSETUP` 0x51C5F0)
    /// take it in **slot 9**, on the release, and keep it — that is a selection, not a press, and
    /// the port does not raise it.
    /// Whether this widget shows a held-down state: its class must set focus on the press, and
    /// `setFocused` only sets the bit when `[this+0x110] & 0x40`, the mask bit the template's own
    /// `[state.focused]` puts there.
    pub(super) fn can_press_at(&self, i: usize) -> bool {
        self.classes[i].takes_focus_on_press() && self.controls.get(&self.layout.elements[i].class).is_some_and(|c| c.has_state("focused"))
    }

    /// The widget the pointer is over — the **first** section whose box contains it and whose
    /// class can hover, **unless** an open combo has the window's capture, in which case only the
    /// combo itself can ever hover.
    ///
    /// `Window::handleEvent`'s move arm **0x5289D9** (§4.56) is the enter/leave machine, and it is
    /// capture-aware in a way this file had not read until it was reported: after the raw hit
    /// test (`0x528C00`) it does not always send the **enter** (type 5) to what it found —
    ///
    /// ```text
    /// 0x528a3a  [this+0x110] = hit                       ; tracked regardless, for the next leave
    /// 0x528a38  if (captured == 0)                 -> send enter to hit
    /// 0x528a46      al = captured->slot18()             ; "accepts mouse input" (§4.38)
    /// 0x528a49      if (!al)                       -> send enter to hit
    /// 0x528a4d      if (captured == hit)           -> send enter to hit (to itself)
    /// 0x528a4f      else                           -> **no enter sent at all**
    /// ```
    ///
    /// (read directly from the image, `fn.py --asm 0x5289d9`, since the prose notes stopped short
    /// of the exact branch). `[window+0x120]` is the **captured** widget — the one holding focus,
    /// which a widget takes and keeps for as long as it is focused (§4.57's `setCapture` /
    /// `releaseCapture`) — and **slot 18** is *accepts mouse input*: the base answers false
    /// (0x50DD60), `NFS5.DEADZONE` and `NFS5.ComboBoxSlider`/`NFS5.ColorBox` answer true (0x510E90,
    /// §4.38). A combo's list is open exactly while it holds focus (§4.43), so **while any combo
    /// is open, it holds the window's capture and its slot 18 is true — and no other widget's
    /// hover flag is ever set**, anywhere on the screen, until it closes. The combo's own internal
    /// row highlight (§4.42, `combo_row_at`) is unrelated machinery and keeps working underneath
    /// this — only the *window-level* `[state.hover]` this function drives is gated.
    ///
    /// *(User report, 2026-09-30 (c): hovering a row of an open drop-down also hovered whatever was
    /// underneath it, including through a tab panel's own drop-down — the raw scan below is
    /// unchanged and still finds that widget, so the fix is the capture filter `hovered` applies
    /// to its answer.)*
    pub fn hovered(&self) -> Option<usize> {
        let hit = self.hovered_scan();
        match self.any_open_combo() {
            // the combo itself is exempt (0x528a4d: captured == hit still sends the enter) —
            // harmless either way, since ComboBox.ctr's `[state.hover]` draws exactly what
            // `[state.normal]` does (§4.4, item (d) below)
            Some(oc) => hit.filter(|h| *h == oc),
            None => hit,
        }
    }

    /// The combo whose drop-down is open, here or in a visible embedded screen, by its flattened
    /// index — `None` while nothing is open. The same routing `combo_row_at` and
    /// `combo_scroll_at` use for a nested panel's own combo.
    pub(super) fn any_open_combo(&self) -> Option<usize> {
        if let Some(i) = self.open_combo {
            return Some(i);
        }
        let mut keys: Vec<usize> = self.groups.keys().copied().collect();
        keys.sort_unstable();
        let mut base = self.layout.elements.len();
        for k in keys {
            if !self.closed.contains(&k)
                && let Some(j) = self.groups[&k].any_open_combo()
            {
                return Some(base + j);
            }
            base += self.groups[&k].span();
        }
        None
    }

    /// `hovered`'s own raw scan, before the capture filter above — the **first** section whose box
    /// contains it and whose class can hover.
    ///
    /// `Window::hitTest` **0x528C00** walks the child vector forwards and returns the **first**
    /// child that contains the point, and that vector is in section order (§4.67) with the draw
    /// walking it backwards — so the first section is both the topmost and the first tested.
    ///
    /// The box is the widget's own, the same `0x4C8670` gives the original. A widget with no size
    /// of its own has a box of (0, 0) here (§4.37) and so can never be hit; those are the 27
    /// bottom-bar buttons and graphic tabs, whose classes carry no hover state anyway.
    pub(super) fn hovered_scan(&self) -> Option<usize> {
        self.hovered_scan_owner().map(|(i, _)| i)
    }

    /// [`hovered_scan`](Self::hovered_scan)'s answer together with the panel it lies in — the
    /// key of the embedded group, `None` for a widget of this screen itself.
    pub(super) fn hovered_scan_owner(&self) -> Option<(usize, Option<usize>)> {
        if self.denied {
            return None;
        }
        let (cx, cy) = self.cursor?;
        // the bases the flattened index space gives each embedded screen, by the element the
        // panel sits at, so a sub-layout is tested exactly where the draw reaches it
        // (most screens embed nothing: then there is nothing to build, P7)
        let bases: std::collections::HashMap<usize, usize> = if self.groups.is_empty() {
            std::collections::HashMap::new()
        } else {
            let mut keys: Vec<usize> = self.groups.keys().copied().collect();
            keys.sort_unstable();
            let mut base = self.layout.elements.len();
            let mut m = std::collections::HashMap::new();
            for k in keys {
                m.insert(k, base);
                base += self.groups[&k].span();
            }
            m
        };
        for (i, e) in self.layout.elements.iter().enumerate().skip(1) {
            // a panel draws a whole screen of its own here, at the panel's own depth
            if let Some(base) = bases.get(&i) {
                // a hidden panel takes no pointer either
                if !self.closed.contains(&i)
                    && let Some(j) = self.groups[&i].hovered()
                {
                    return Some((base + j, Some(i)));
                }
                continue;
            }
            // A panel or radio group with no embedded layout built (a tab's panel that is not up, or a
            // file that did not load) answers its slot 19 with false: 0x4CEE70 tests the children of
            // `[this+0x14C]`, and that is null (RE/notes/controls.md). Its own box is never
            // tested, so it takes no pointer here.
            if matches!(e.class.as_str(), "NFS5.PANEL" | "NFS5.RADIOGROUP") {
                continue;
            }
            // The window's hit test 0x528C00 asks every child's **slot 19** (`containsPoint`), and
            // the first child that answers true takes the hit. Read 2026-10-18 from the vtables in
            // nfs5.exe (slot 19 = vtable + 0x4C): `Control::containsPoint` 0x525A90 — the box from
            // slot 13 (0x4C8670 = computeBox 0x5253C0), inclusive on both edges — for
            // `NFS5.GlintyRectangle` (0x5BADA4), `NFS5.ListBox` (0x5B611C), `NFS5.3DCAR` (0x5B5878),
            // `NFS5.BEVELEDOPTIONBOX` (0x5BAD34), `NFS5.GLINTYLINE` (0x5BAE14), and every other
            // registered shipped vtable (the 41 of RE/notes/controls.md §4.19 and the rest of the
            // layouts' classes: `pictures`, `badges`, `movie`, `text-entry`, ... — all 0x525A90).
            // The classes that override it: `NFS5.GRAPHICTABBUTTON` 0x4CABA0 (the slanted test,
            // `tab_slant`, applied below) and `NFS5.PANEL` / `NFS5.RADIOGROUP` 0x4CEE70 (any child
            // of the embedded layout, the groups above).
            // A class with no code of its own (`NFS5.ExtraCircle` and the other template-only ids)
            // is built by the factory fallback 0x4C73C0, which stores vtable `FEControl` 0x5B5CA0
            // (0x4C745A) — its slot 19 is 0x525A90 as well (0x5B5CEC).
            // So no class is filtered by its kind: the box decides, as in 0x525A90. The box itself is
            // `Control::getBox` 0x4C86F0 (slot 13), which returns four zeros when `[this+0x125]` is set
            // — `data.nosize` — or when the widget is hidden (`[this+0x10C] & 0x20`); 0x525A90 fails an
            // empty box (`left == right`, 0x525AAF). The templates of PICTURE, ExtraCircle, REAL.LABEL,
            // Rectangle, OutlineRectangle, GlintyRectangle, MovieBox, OvalThing, the factory pictures,
            // HudDControl and AccessorWatch set `nosize.value=1`, so those never take the pointer
            // (RE/notes/REFERENCE-2026-10-18-srv-hit.md: measured on the original, GameSetup, GameCtrl,
            // Options). `nosize` is the widget's own `.lay` key, else the template default.
            //
            // **Settled 2026-10-22 (was an approximation).** A widget whose state draws no part at all
            // needs no skip of its own: an autosizing one has the empty union as its box (0x5253C0),
            // which 0x525A90 fails, and a fixed-size one (`autosize = 0`) keeps its `size.value` in
            // the original — the only state that zeroes the box regardless of size is `hidden`
            // (`[+0x10C] & 0x20`, 0x4C86F0 / 0x4C7820…0x4C78B2, `state_is_hidden`). Swept over the 98
            // shipped layouts: exactly three widgets have a draw-nothing state (`carsetup` §77,
            // `carsetupdesc` §11, `usedcars` §19), all `NFS5.PANEL` with `state=hidden` — skipped
            // above as panels, and hidden here — so no fixed-size widget with a draw-nothing state
            // other than `hidden` exists to be affected.
            //
            // `narrow_hit` (diagnostic only, `hit_sweep`) keeps the old stand-in: a hoverable class
            // or one of the three text-entry classes (their click goes to slot 9, 0x4CCB70 / 0x4C2220).
            let takes_click = self.classes[i].takes_click();
            let nosize = self.attr_num(e, "nosize").is_some_and(|v| v != 0.0);
            if (self.narrow_hit && !(self.can_hover_at(i) || takes_click)) || nosize || self.state_is_hidden(e) {
                continue;
            }
            // **A hidden widget contributes no box** (`[this+0x10C] & 0x20`, the bit 0x50D910's helper
            // sets through 0x4C7E80): slot 13 (0x4C86F0) writes four zeros for it, and 0x525A90 fails on
            // an empty box (`left == right`, 0x525AAF). So the garage button `ID_MERGEDLISTCARSETUP`
            // hidden under the paint box `ID_MERGEDLISTCOLOR` (same `pos`, and the earlier section, so
            // the first the hit test tries) takes no pointer. (history: `game-history.md` §34.2)
            if self.hidden_flags.contains(&i) {
                continue;
            }
            let (x, y) = self.position_of(e);
            let (w, h) = self.box_hit(e);
            // `Control::containsPoint` 0x525A90 takes the widget's box (slot 13 → 0x4C8670) and
            // fails only on `x < left`, `x > right`, `y < top` or `y > bottom` — so both edges are
            // **inclusive** (§4.56), where this port used to be half-open.
            if w >= 1.0 && h >= 1.0 && cx >= x && cx <= x + w && cy >= y && cy <= y + h && self.tab_slant(e, cx, cy) {
                return Some((i, None));
            }
        }
        None
    }

    /// `NFS5.GRAPHICTABBUTTON`'s own hit test, **0x4CABA0** — the one class whose clickable area is
    /// not its box. Its bind takes four ints (0x4CAB40): `data.TLoffsetx` into `[this+0x15C]`,
    /// `TRoffsetx` into `[+0x160]`, `BLoffsetx` into `[+0x164]` and `BRoffsetx` into `[+0x168]`,
    /// and the test slants each vertical edge between the top value and the bottom one:
    ///
    /// ```text
    /// 0x4CABCD  y outside the box -> false
    /// 0x4CABDE  dx = TL ? (h - dy)·TL / h : BL·dy / h        ; the left edge
    /// 0x4CAC09  x <  box.l + dx -> false
    /// 0x4CAC19  dx = TR ? (h - dy)·TR / h : BR·dy / h        ; the right edge
    /// 0x4CAC3C  x >  box.r + dx -> false
    /// ```
    ///
    /// so each side is a straight line from `top ± T` to `bottom ± B`, and a zero at the top means
    /// "take the bottom one" rather than "no slant". All five shipped buttons are on
    /// `optiontabs.lay` and they carry the pairs (0, −60, 94, 0), (0, −20, 60, 0), (0, 0, 20, −20),
    /// (20, 0, 0, −60) and (60, 0, 0, −94) — a strip of parallelograms whose rectangles overlap,
    /// which is why the box alone picks the wrong tab. §4.82.
    pub(super) fn tab_slant(&self, e: &nfs_formats::lay::Element, cx: f32, cy: f32) -> bool {
        if e.class != "NFS5.GRAPHICTABBUTTON" {
            return true;
        }
        let (x, y) = self.position_of(e);
        let (w, h) = self.box_hit(e);
        let (h, dy) = (h as i64, (cy - y) as i64);
        if h <= 0 {
            return true;
        }
        let at = |top: &str, bottom: &str| {
            let t = self.attr_num(e, top).unwrap_or(0.0) as i64;
            if t != 0 { (h - dy) * t / h } else { self.attr_num(e, bottom).unwrap_or(0.0) as i64 * dy / h }
        };
        let cx = cx as i64;
        cx >= x as i64 + at("TLoffsetx", "BLoffsetx") && cx <= (x + w) as i64 + at("TRoffsetx", "BRoffsetx")
    }

    /// The glint that sweeps the screen, shared by `NFS5.HEADER` (0x4CB024…0x4CB0F6) and
    /// `NFS5.CarLogo` (0x4C1CE0…0x4C1DAF) — `RE/notes/controls.md` §4.25. Both take the travel
    /// from 0x4E3550 — `[0x6907E0]`, set to **640.0f** by 0x4D35B4 — and keep their own timer and
    /// random wait ([`glints::Sweep`]): the header's `rand() % 128 + 128`, the logo's
    /// `rand() % 128`. The sprite's **x is the elapsed tick count itself**, at 128 Hz, so it
    /// crosses the whole screen at a pixel a tick, and its y is the widget's own. The header's
    /// timer only runs with the fade at 0 (0x4CB01C); the logo's always does.
    pub(super) fn sweep_glint(&self, i: usize, logo: bool, out: &mut Vec<Sprite>, aspect: f32, y: f32, alpha: f32) {
        if !logo && self.widget_progress() * 255 / TRANS_FULL != 0 {
            return;
        }
        let now = self.ticks() as i64;
        let elapsed = self.step_glint(
            i,
            now,
            || glints::Glint::Sweep(glints::Sweep::new(0, logo)),
            |g, t, _| match g {
                glints::Glint::Sweep(s) => s.step(t),
                _ => None,
            },
        );
        let Some(elapsed) = elapsed else { return };
        let Some(n) = self.glint else { return };
        let Some(&(tex, aw, ah)) = self.shapes.get(&("weeicons.fsh".to_string(), n)) else { return };
        let (pos, size) = self.place(aspect, elapsed as f32, y, aw, ah);
        out.push(Sprite { texture: tex, pos, size, uv_min: [0.0, 0.0], uv_max: [1.0, 1.0], color: [1.0, 1.0, 1.0, alpha], rotation: 0.0, pivot: [0.5, 0.5], tri: None, corner_colors: None, depth: None });
    }
}
