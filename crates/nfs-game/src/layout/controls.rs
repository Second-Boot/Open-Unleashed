//! The controls of a screen: what can be pressed, their boxes, the tooltips (`LayoutScreen`).

use super::*;

impl LayoutScreen {
    /// `canplaygame` on the screen block: the bottom bar's PLAYGAME button is live on this screen.
    /// (The shipped files carry 0, 1, 2 or nothing; 0x4D3410 hands the value to the background
    /// chooser, so it is per-screen state, HIGH.)
    pub fn can_play(&self) -> bool {
        self.layout.screen().and_then(|s| s.int("canplaygame")).unwrap_or(0) != 0
    }

    /// The widgets a player can operate, in reading order: the buttons that lead somewhere and the
    /// combo sliders, each with the accessor it edits.
    pub fn controls(&self) -> Vec<Control> {
        let mut out: Vec<Control> = Vec::new();
        for (i, e) in self.layout.elements.iter().enumerate() {
            let (x, y) = e.position();
            let dest = e.get("destination").filter(|d| !d.is_empty()).map(str::to_string);
            let callback = e.get("callback").filter(|c| !c.is_empty()).map(str::to_string);
            let accessor = e.get("accessor").filter(|a| !a.is_empty()).map(str::to_string);
            let is_button = e.class.contains("BUTTON");
            if !(is_button || e.class == "NFS5.ComboBoxSlider") {
                continue;
            }
            if dest.is_none() && callback.is_none() && accessor.is_none() {
                continue;
            }
            let offset = self.attr_num(e, "offset").unwrap_or(0.0) as i32;
            let step = e.int("step").unwrap_or(0) as i32;
            out.push(Control { index: i, x, y, destination: dest, callback, accessor, string_id: e.string_id(), offset, step });
        }
        // an open embedded screen's buttons are this screen's too, under their routed index —
        // `Controllers.lay`'s `gamectrl` panel holds `DEFAULTCONTROLS`, which a click could not
        // reach while only the outer screen's own elements were listed
        let mut keys: Vec<usize> = self.groups.keys().copied().collect();
        keys.sort_unstable();
        let mut base = self.layout.elements.len();
        for k in keys {
            let g = &self.groups[&k];
            if !self.closed.contains(&k) {
                out.extend(g.controls().into_iter().map(|c| Control { index: c.index + base, ..c }));
            }
            base += g.span();
        }
        out.sort_by(|a, b| (a.y, a.x).partial_cmp(&(b.y, b.x)).unwrap_or(std::cmp::Ordering::Equal));
        out
    }

    /// The elements that name another screen in `destination` — the screen's navigation.
    pub fn buttons(&self) -> Vec<usize> {
        self.layout
            .elements
            .iter()
            .enumerate()
            .filter(|(_, e)| e.get("destination").is_some_and(|d| !d.is_empty()) && e.string_id().is_some())
            .map(|(i, _)| i)
            .collect()
    }

    pub fn destination(&self, index: usize) -> Option<&str> {
        self.layout.elements.get(index)?.get("destination")
    }

    pub fn label(&self, index: usize, strings: &Strings) -> String {
        self.layout.elements.get(index).and_then(|e| e.string_id()).and_then(|id| strings.get(id)).unwrap_or("").to_string()
    }

    /// The screen's music pattern (`musicfile=menu*`), for `MusicPlayer::play_pattern`.
    pub fn music_pattern(&self) -> Option<&str> {
        self.layout.screen().and_then(|s| s.get("musicfile")).filter(|s| !s.is_empty())
    }

    /// Map a design-space rectangle into sprite coordinates, letterboxing the 4:3 design inside a
    /// window of aspect `aspect`.
    pub(super) fn place(&self, aspect: f32, x: f32, y: f32, w: f32, h: f32) -> ([f32; 2], [f32; 2]) {
        design_place(aspect, x, y, w, h)
    }

    pub(super) fn quad(&self, aspect: f32, x: f32, y: f32, w: f32, h: f32, color: [f32; 4]) -> Sprite {
        let (pos, size) = self.place(aspect, x, y, w, h);
        Sprite { texture: self.white, pos, size, uv_min: [0.0, 0.0], uv_max: [1.0, 1.0], color, rotation: 0.0, pivot: [0.5, 0.5], tri: None, corner_colors: None, depth: None }
    }

    /// One gouraud quad of the front end's own primitive **0x4D98D0**, whose four `(x, y, colour)`
    /// triples arrive in the order upper-left, upper-right, lower-left, lower-right (§4.7).
    ///
    /// **The node's own stored order, read to the instruction (2026-09-27):** 0x4D98D0 does not
    /// draw — it copies its twelve floats into a node and inserts it into a sorted `_Rb_tree`
    /// rooted at `[0x65B958]` (compare 0x4D9450, node alloc 0x4DAD30, insert 0x4314C0). Its own
    /// fill (0x4D993F…0x4D99DA) does **not** keep the caller's four corners — bottom-right,
    /// bottom-left, top-right, top-left (controls.md §4.7) — in that order: it swaps the last two,
    /// storing pos/colour slot 0 = the caller's corner 0 (BR), slot 1 = corner 1 (BL), slot 2 =
    /// corner **3** (TL), slot 3 = corner **2** (TR) — traced by which argument offset (`[esp+…]`)
    /// feeds which output slot. The flush **0x4DA5F0** copies a node's 64 B pos / 16 B colour / 32 B
    /// uv blocks verbatim (0x4DA79E/0x4DA7BD/0x4DA7D1) into the batch arrays, so this is also the
    /// order the device sees: **BR, BL, TL, TR**.
    ///
    /// **The diagonal.** Which two triangles the device call actually cuts from those four
    /// vertices was still not read this pass — past the batch-array copy the call goes through an
    /// `EAGL::Material` (`[0x65B978]`, vtable 0x5B3C94) whose own "apply" (0x53F1B0) only stages a
    /// render-context and walks a chain of state-layer objects (`LayerColours` 0x5B3BF0 among
    /// them), and the actual `DrawPrimitive` is somewhere past that chain or inside `dx7z.dll`
    /// itself — unread. But the stored order settles it anyway: a **strip** split (`(v0,v1,v2)` +
    /// `(v1,v2,v3)`) of BR, BL, TL, TR shares the edge BL–TL, which is a side of the quad, not a
    /// diagonal — the two triangles would overlap and not tile the quad at all (checked against
    /// coordinates). Only a split that shares **v0–v2** (a fan, or any index pattern built on that
    /// diagonal) tiles the quad correctly for this vertex order — the **BR–TL** diagonal, not the
    /// BL–TR one this port drew before. (history: `game-history.md` §21.2)
    /// This port used to step the quad into a grid of flat cells (up to 8 × 8), since its sprites had
    /// one colour a quad; the renderer's per-corner triangles make that unnecessary.
    pub(super) fn gouraud(&self, out: &mut Vec<Sprite>, aspect: f32, p: [[f32; 2]; 4], c: [[f32; 4]; 4]) {
        let (fw, x0) = design_pillarbox(aspect);
        let at = |k: usize| [x0 + p[k][0] / DESIGN.0 * fw, p[k][1] / DESIGN.1];
        let tri = |a: usize, b: usize, d: usize| Sprite {
            texture: self.white,
            pos: [0.0; 2],
            size: [0.0; 2],
            uv_min: [0.0, 0.0],
            uv_max: [1.0, 1.0],
            color: [1.0; 4],
            rotation: 0.0,
            pivot: [0.5, 0.5],
            tri: Some(([at(a), at(b), at(d)], [c[a], c[b], c[d]])), corner_colors: None,
            depth: None,
        };
        // UL 0, UR 1, BL 2, BR 3 — 0x4D98D0's node stores them BR, BL, TL, UR (swapping the
        // caller's TR/TL), which tiles the quad only along the BR–UL diagonal: (BR, BL, UL) and
        // (BR, UL, UR).
        out.push(tri(3, 2, 0));
        out.push(tri(3, 0, 1));
    }

    /// The state a widget draws in, which `FeWidget::updateState` **0x4C82A0** decides from its
    /// flag word `[this+0x10C]` and the mask `[this+0x110]` of states its template defines. The
    /// cascade is first-match-wins, each arm jumping to the end at 0x4C842E:
    ///
    /// | | condition | state |
    /// |---|---|---|
    /// | 0x4C82E5 | flags & 0x02 | keep whatever it has — no update |
    /// | 0x4C82FA | flags & 0x20 | `hidden` |
    /// | 0x4C831E | flags & 0x10, or `[+0x114]` set with `[+0x110] & 0x10` | `disabled` |
    /// | 0x4C835E | `[+0x110] & 0x80` and flags & 0x40 and flags & 0x04 | `focusedhover` |
    /// | 0x4C839A | flags & 0x40 | `focused` |
    /// | 0x4C83C1 | `[+0x110] & 0x100` and flags & 0x08 and flags & 0x04 | `selectedhover` |
    /// | 0x4C83EE | flags & 0x08 | `selected` |
    /// | 0x4C840F | flags & 0x04 | `hover` |
    /// | | otherwise | `normal` |
    ///
    /// So **0x04 is hover, 0x08 selected and 0x40 focused**, and hover is the weakest of the
    /// three — it only combines with the other two when the template names the combination.
    ///
    /// The glinty box a widget builds out of `data.glintybox` — `RE/notes/controls.md` §4.60.
    ///
    /// `0x51FDA0(0xFF000000, data.width, data.height, data.glintybox)` (0x4C9077 for a button,
    /// from the three the bind read at 0x4C8FCF…0x4C8FF5) and `0x51FDE0` draws it: a one-pixel
    /// outline of the box in that colour through the fade, and then §4.27's flourish with the
    /// style — 1…4 a fixed corner and **5 a fresh `rand() % 4 + 1` each run** (0x51FE86).
    ///
    /// It is the same painter, behind the same `THRASH_setstate(0x1C3, 0)` gate (§4.61), that
    /// `NFS5.GlintyRectangle` uses for its own 181 widgets — and this port draws those. Drawing
    /// one set and not the other would be the port disagreeing with itself, so it draws both; the
    /// gate is one uncertainty, not two, and it is `RE/AUDIT.md` §E's.
    pub(super) fn glinty_box(&self, d: WidgetDraw<'_>, out: &mut Vec<Sprite>, tint: impl Fn([u8; 4]) -> [f32; 4]) {
        let WidgetDraw { i, e, x, y, aspect, selected, hovered, .. } = d;
        let style = match self.attr_num(e, "glintybox") {
            Some(v) if v as i32 != -1 => v as i32,
            _ => return,
        };
        // each class sizes its box its own way, and all three read the same three arguments into
        // `0x51FDA0(0xFF000000, w, h, style)`:
        //
        // * `NFS5.GOTOBUTTON` — `data.width` by `data.height` (0x4C8FEA, 0x4C8FF5);
        // * the tab buttons — `data.width` by the literal **18**, `0x12` at 0x4D0108;
        // * the combo family — **`data.width`** (`[this+0x1C8]`, 0x4C593B) by the
        //   `backrect`'s height, which is `data.height` (0x4C594B on `[this+0x17C]`), and it is
        //   built lazily in the draw, only once `[+0x20C]` is still null (0x4C5937).
        let (gw, gh) = match e.class.as_str() {
            "NFS5.TABBUTTON" | "NFS5.GRAPHICTABBUTTON" => (self.attr_num(e, "width").unwrap_or(0.0) as f32, 18.0),
            "NFS5.ComboBoxSlider" | "NFS5.ColorBox" | "NFS5.ListBox" => (
                // `[this+0x1C8]` is `data.width`, not `data.selectionboxwidth`: 0x4C4FCB…0x4C5002
                // pushes each attribute name *before* storing the previous call's answer, so the
                // whole run is one slot along from what an earlier reading of it had. With
                // `selectionboxwidth` here the box came out too narrow for 43 of the 86 combo
                // sliders and had **no width at all** for the 11 colour boxes, which all carry 0.
                self.attr_num(e, "width").unwrap_or(0.0) as f32,
                self.attr_num(e, "height").unwrap_or(0.0) as f32,
            ),
            _ => (self.attr_num(e, "width").unwrap_or(0.0) as f32, self.attr_num(e, "height").unwrap_or(0.0) as f32),
        };
        if gw < 1.0 || gh < 1.0 {
            return;
        }
        let c = tint([0, 0, 0, 0xff]);
        for (bx, by, bw, bh) in [(x, y, gw, 1.0), (x, y + gh - 1.0, gw, 1.0), (x, y, 1.0, gh), (x + gw - 1.0, y, 1.0, gh)] {
            out.push(self.quad(aspect, bx, by, bw, bh, c));
        }
        // the buttons' *may start* — the latch of 0x4C93DC / 0x4D04C0 / 0x4C6415 over the
        // widget's flags: disabled (0x4C7E40), hovered (0x4C7C90), selected (0x4C7D50), focused
        // (0x4C7DD0), and the fade (0x4C8820)
        let disabled = self.disabled_flags.contains(&i)
            || e.get("state") == Some("disabled")
            || (self.covered && self.controls.get(&e.class).is_some_and(|c| c.has_state("disabled")));
        let hot = hovered == Some(i);
        let sel = selected == Some(i) || self.selected_flags.contains(&i) || (e.get("state") == Some("selected") && !self.unselected.contains(&i));
        let focus = self.attr_num(e, "alwaysfocused").unwrap_or(0.0) != 0.0 || self.open_combo == Some(i) || self.focused.contains(&i);
        let fade_zero = self.widget_progress() * 255 / TRANS_FULL == 0;
        // the combo family builds its object in its draw (0x4C5937), the others in their bind
        let combo = !matches!(e.class.as_str(), "NFS5.GOTOBUTTON" | "NFS5.TABBUTTON" | "NFS5.GRAPHICTABBUTTON");
        let may = |f: &mut glints::Flourish| f.button_may_start(disabled, hot, sel, focus, fade_zero);
        if (1..=5).contains(&style) {
            self.glinty_flourish(GlintySpot { i, x, y, w: gw as i32, h: gh as i32 }, if combo { None } else { Some(0) }, &may, style, out, aspect);
        }
    }

    /// `FeWidget::hoveredWithButtonDown`, **0x4C7CB0** — the test almost every decoration in the
    /// front end hangs off, and which these notes read wrong until §4.55.
    ///
    /// It is `flags & 0x04` (hover) **and** `0x5299C0`, which is one byte, `[0x69CAE8]`, written in
    /// exactly one place — `EventPump::poll` at 0x5297E5, with whether the button that just
    /// changed is now **down** — and read in exactly one place, 0x5299C1. So the test is
    /// *hovered while a mouse button is held*, not "hovered and the screen settled", and the last
    /// three conditions are the ordinary ones: not hidden (0x20), not disabled (0x10), and not
    /// disabled by its accessor (0x4E08E0 on `[+0x114]`).
    pub(super) fn pressed_on(&self, i: usize, hovered: Option<usize>) -> bool {
        (hovered == Some(i) || self.capture == Some(i)) && self.pressed && !self.state_hidden_or_disabled(i)
    }

    /// The last two arms of 0x4C7CB0 — hidden (0x20) and disabled (0x10).
    ///
    /// **Both are read out of `[this+0x10C]`, the live flag word, not out of the file**: 0x4C7CC5
    /// loads that dword and 0x4C7CCB / 0x4C7CCF test it. A `.lay` block's `state=` is only how the
    /// word *starts*; 0x50D910 sets and clears the hidden bit by name at fifty-one call sites and
    /// 0x4C7E80 / 0x4C7EB0 do it directly (§4.112), and the port keeps both as
    /// [`Self::hidden_flags`] and [`Self::disabled_flags`]. Reading the attribute alone left a
    /// widget the screen had hidden at run time still pressable. *(The comment here used to say
    /// "nothing in this port disables a widget", which `disabled_flags` and `state_for`'s own
    /// first arm had already made false. Corrected 2026-09-21.)*
    ///
    /// Not covered: 0x4C7CD3's third way out — `[this+0x114]` set, the template carrying a
    /// `disabled` state (`[this+0x110] & 0x10`) and 0x4E08E0 agreeing — the accessor-driven
    /// disable, which is the same condition §4.110 reads at 0x4C831E.
    /// The state a widget is drawn in right now, by name — what `FEControl::onMouseEnter`
    /// 0x4C7BC3…0x4C7BFC compares with `"hover"`. `None` off this screen's own widgets.
    pub fn state_name(&self, i: usize, selected: Option<usize>) -> Option<String> {
        let e = self.layout.elements.get(i)?;
        Some(self.state_for(e, i, selected, self.hovered()).to_string())
    }

    /// 0x4C7E40 — the disabled bit (0x10) of the live flag word, or a `.lay` block that starts
    /// `state=disabled`.
    pub fn widget_disabled(&self, i: usize) -> bool {
        self.disabled_flags.contains(&i)
            || self.layout.elements.get(i).and_then(|e| e.get("state")).is_some_and(|s| s == "disabled")
            || self.covered_disables(i)
    }

    /// 0x4C7E4C…0x4C7E62, `isDisabled`'s third arm: the owning screen is covered and the
    /// widget's template has a `disabled` state.
    pub(super) fn covered_disables(&self, i: usize) -> bool {
        self.covered
            && self.layout.elements.get(i).is_some_and(|e| self.controls.get(&e.class).is_some_and(|c| c.has_state("disabled")))
    }

    /// Cover or uncover this screen (`[+0x261]`, 0x4E08C0 / 0x4E08A0).
    pub fn set_covered(&mut self, on: bool) {
        self.covered = on;
    }

    pub(super) fn state_hidden_or_disabled(&self, i: usize) -> bool {
        if self.is_hidden(i) || self.disabled_flags.contains(&i) {
            return true;
        }
        self.layout
            .elements
            .get(i)
            .and_then(|e| e.get("state"))
            .is_some_and(|s| s == "hidden" || s == "disabled")
    }

    /// The entry a `NFS5.BOTTOMBARBUTTON` shows — its tick, **0x4C9980** (§4.53).
    ///
    /// It keeps **three** six-field blocks, laid out `start, end, totalticks, delay, mindelay,
    /// maxdelay` and bound at 0x4C9778 onwards: the plain one at `[this+0x18C]`, the hover one at
    /// `[+0x1A4]` and the hovermousedown one at `[+0x1BC]`. The tick picks between them at
    /// 0x4C99C7: when `data.seperatehovermousedown` (`[+0x180]`) is set **and** 0x4C7CB0 says the
    /// widget is hovered and the screen settled, the **hovermousedown** block; otherwise, when the
    /// plain hover flag is up (0x4C7C90), the hover block; otherwise the plain one. All four
    /// shipped buttons carry `seperatehovermousedown=1`, so hovering shows the *hovermousedown*
    /// run and the `hover…` one is only reached while a screen is still moving.
    ///
    /// Within a block the machine is `NFS5.AnimatingPicture`'s, and a `totalticks` of 0 is forced
    /// to **1** at 0x4C97DF, which with `start == end` is simply a still frame — which is what
    /// three of the four are at rest.
    ///
    /// **A disabled button does not run the machine.** The tick asks 0x4C7E40 (the disabled
    /// bit, or the covered screen) at 0x4C9997 before anything else; when it holds,
    /// 0x4C99A0…0x4C99AD hands the picture part (`[+0x17C]`) the plain block's **start**
    /// (`[+0x18C]`, `data.startframe`) through 0x5271F0 and returns — a still of the first
    /// frame. That is `racebutton.fsh` entry 0, the dim RACE of every screen whose
    /// `canplaygame` disables it (the main menu, the garage); the port used to run the 0…29
    /// pulse there (`RE/notes/REFERENCE-2026-11-17-ISS4.md`, "Other differences" 2).
    pub(super) fn bar_button_frame(&self, e: &nfs_formats::lay::Element, disabled: bool, hot: bool, down: bool) -> Option<usize> {
        if disabled {
            return Some(e.int("startframe").unwrap_or(0).max(0) as usize);
        }
        let sep = self.attr_num(e, "seperatehovermousedown").unwrap_or(0.0) != 0.0;
        let p = match (hot, down && sep) {
            (_, true) => "hovermousedown",
            (true, false) => "hover",
            _ => "",
        };
        let key = |k: &str| e.int(&format!("{p}{k}")).unwrap_or(0).max(0);
        let (a, b) = (key("startframe"), key("endframe"));
        let n = e.int(&format!("{p}totalticks")).filter(|v| *v > 0).unwrap_or(1);
        let lo = key("mindelay");
        let hi = key("maxdelay").max(lo);
        let ticks = (self.clock_ms as u64 * 128 / 1000) as i64;
        let period = n + (lo + hi) / 2;
        let t = if period > 0 { ticks.rem_euclid(period) } else { 0 };
        Some((a + (t.min(n) * (b - a) / n)).clamp(a.min(b), a.max(b)) as usize)
    }

    /// The tooltip a widget with `data.helptext` puts up when the pointer rests on it —
    /// `FeWidget`'s tick, 0x4C7FE2…0x4C8226 (`RE/notes/controls.md` §4.52).
    ///
    /// ```text
    /// 0x4C7FE2  no `[this+0x128]` (the string id) -> nothing
    /// 0x4C7FEE  not hovered -> nothing, and 0x4C824D restamps `[this+0x12C]` with the tick
    /// 0x4C8000  hovered for fewer than 0x80 ticks — **one second** at 128 Hz -> nothing
    /// 0x4C8057  wrap `FEStrings[[+0x128]]` to **310.0f** in `Univers8b.ffn` (0x4C72B1)
    /// 0x4C808A  take the pointer from the mouse device (0x5372A0(6), x at +4 and y at +8)
    /// 0x4C80C7  x = pointer.x, pushed to 636 - width when x + width + 8 would pass 640
    /// 0x4C80EE  y = pointer.y - height - 4, floored at 0
    /// 0x4C8112  a = clamp((tick - [+0x12C] - 0x80) * 4, 0, 255) — half a second of fade-in
    /// 0x4C8193  a **white** panel, `width + 8` by `height + 4`, at `a · 0xC0 / 255`
    /// 0x4C81E0  the same box outlined black at `a`
    /// 0x4C8226  the wrapped text at (+4, +2), black at `a`
    /// ```
    pub(super) fn tooltip(&self, out: &mut Vec<Sprite>, aspect: f32, e: &nfs_formats::lay::Element, strings: &Strings) {
        let Some((mx, my)) = self.cursor else { return };
        let id = self.attr_num(e, "helptext").unwrap_or(0.0) as u32;
        if id == 0 {
            return;
        }
        // the port counts milliseconds where the original counts 128 Hz ticks
        let ticks = self.hover_ms() * 128 / 1000;
        if ticks < 0x80 {
            return;
        }
        let Some(text) = strings.get(id) else { return };
        let Some(f) = self.fonts.get(SMALL_FONT) else { return };
        let lines = wrap_lines(f, text, 310.0);
        if lines.is_empty() {
            return;
        }
        // 0x4C809A: 0x523260's `[+8]`, `_ftol` — the widest **measured** line, and only of the
        // lines that fit: 0x5237A3 raises it on the `<` branch alone, so a word too long for the
        // box (taken whole at 0x52379F) does not count
        let tw = lines.iter().map(|l| f.measure(l).0).filter(|w| *w < 310.0).fold(0.0f32, f32::max).trunc();
        // 0x4C80AF: 0x523250's total, `_ftol`; the lines step by the last one's pitch (0x523290)
        let (pitch, total) = wrap_metrics(f, &lines);
        let th = total.trunc();
        let x = if mx + tw + 8.0 > 640.0 { 636.0 - tw } else { mx };
        let y = (my - th - 4.0).max(0.0);
        let a = (((ticks - 0x80) * 4).min(255) as f32) / 255.0;
        out.push(self.quad(aspect, x, y, tw + 8.0, th + 4.0, [1.0, 1.0, 1.0, a * 192.0 / 255.0]));
        for (bx, by, bw, bh) in [(x, y, tw + 8.0, 1.0), (x, y + th + 3.0, tw + 8.0, 1.0), (x, y, 1.0, th + 4.0), (x + tw + 7.0, y, 1.0, th + 4.0)] {
            out.push(self.quad(aspect, bx, by, bw.max(1.0), bh.max(1.0), [0.0, 0.0, 0.0, a]));
        }
        let mut ly = y + 2.0;
        // ENHANCEMENT E53 (alignment): a one-line tip centred in its box
        let one = (lines.len() == 1).then_some((y, th + 4.0));
        for l in &lines {
            match one {
                Some(bx) => self.text_in(out, aspect, f, l, x + 4.0, ly, bx, 0.0, 0, [0.0, 0.0, 0.0, a]),
                None => self.text_wrapped(out, aspect, f, l, x + 4.0, ly, 0.0, 0, [0.0, 0.0, 0.0, a]),
            }
            ly += pitch;
        }
    }

    /// How long the pointer has rested where it is. A still parks the pointer with
    /// `NFS_FE_CURSOR`, and then the screen clock is the rest — so `NFS_FE_CLOCK=1500` with a
    /// parked pointer shows the tooltip half way through its fade.
    pub(super) fn hover_ms(&self) -> u32 {
        if crate::config::cfg().nfs_fe_cursor.as_str().is_some() { self.clock_ms } else { self.hover_ms }
    }

    /// The `callback=` of the widget at the flattened index (a panel's included), if it names one.
    pub fn callback_at(&self, index: usize) -> Option<String> {
        if let Some((k, j)) = self.route(index) {
            return self.groups.get(&k)?.callback_at(j);
        }
        self.layout.elements.get(index)?.get("callback").filter(|c| !c.is_empty()).map(str::to_string)
    }

    /// The class of the widget at the flattened index, following a group the same way the hit
    /// tests do.
    pub fn class_of(&self, index: usize) -> Option<String> {
        if let Some((k, j)) = self.route(index) {
            return self.groups.get(&k)?.class_of(j);
        }
        self.layout.elements.get(index).map(|e| e.class.clone())
    }

    /// `NFS5.PLAYERDRIVERPICTURE`'s slot 9, **0x4CF940** — the release on one of
    /// `createplayer.lay`'s eight pictures answers its `data.ournumber` (`[this+0x140]`, bound by
    /// slot 20 0x4CF7A0 through 0x4C8B00), which the caller stores in `[0x5D8F2C]`. No sound, no
    /// other state; the slot returns 1. `None` for any other widget.
    pub fn driver_picture_of(&self, index: usize) -> Option<i32> {
        if let Some((k, j)) = self.route(index) {
            return self.groups.get(&k)?.driver_picture_of(j);
        }
        let e = self.layout.elements.get(index)?;
        (e.class == "NFS5.PLAYERDRIVERPICTURE").then(|| self.attr_num(e, "ournumber").unwrap_or(0.0) as i32)
    }

    /// `NFS5.CAMERASELECT`'s slot 9, **0x4BF5F0** — the release hands `Camera.Current` (`[this+
    /// 0x140]`, bound at 0x4BF2DB) its `SetSelection`, slot 0x2C, with the widget's own
    /// `data.accessornum` (`[this+0x14C]`, 0x4BF2C7), and answers 1. No hit test, no sound. The
    /// number, for any other widget `None`.
    pub fn camera_select_of(&self, index: usize) -> Option<i32> {
        if let Some((k, j)) = self.route(index) {
            return self.groups.get(&k)?.camera_select_of(j);
        }
        let e = self.layout.elements.get(index)?;
        (e.class == "NFS5.CAMERASELECT").then(|| self.attr_num(e, "accessornum").unwrap_or(0.0) as i32)
    }

    /// `NFS5.CAMERAPICTURE`'s `data.picturenum` (`[this+0x144]`, bound at 0x4BF730) — what its slot 9
    /// **0x4BF920** hands `Camera.<Camera.Current + 1>`'s `SetSelection` when the release is the
    /// first of its widget for half a second. The number, for any other widget `None`.
    pub fn camera_picture_of(&self, index: usize) -> Option<i32> {
        if let Some((k, j)) = self.route(index) {
            return self.groups.get(&k)?.camera_picture_of(j);
        }
        let e = self.layout.elements.get(index)?;
        (e.class == "NFS5.CAMERAPICTURE").then(|| self.attr_num(e, "picturenum").unwrap_or(0.0) as i32)
    }

    /// PORT-DEVIATION D64 (pad button icons): the design rectangle `(x, y, w, h)` of the named widget's hit
    /// box — a bar button's icon and caption — when it is on show and enabled (not hidden, not disabled),
    /// else `None`. Where the pad's icon goes beside it.
    pub fn live_widget_rect(&self, name: &str) -> Option<(f32, f32, f32, f32)> {
        let (i, _) = *self.widgets_named(&[name]).first()?;
        if self.widget_disabled(i) {
            return None;
        }
        self.shown_widget_rect(name)
    }

    /// [`Self::live_widget_rect`] of a widget that is on show, enabled or not.
    pub fn shown_widget_rect(&self, name: &str) -> Option<(f32, f32, f32, f32)> {
        let (i, _) = *self.widgets_named(&[name]).first()?;
        let e = self.layout.elements.get(i)?;
        if self.state_is_hidden(e) || self.hidden_flags.contains(&i) {
            return None;
        }
        let (x, y) = self.position_of(e);
        let (w, h) = self.box_hit(e);
        (w >= 1.0 && h >= 1.0).then_some((x, y, w, h))
    }

    /// The flattened indices of the widgets whose `.lay` `name` is one of `names`, with the
    /// position of the name that matched — what 0x50D9A0's `FeScreen::findWidget` does.
    pub fn widgets_named(&self, names: &[&str]) -> Vec<(usize, usize)> {
        let mut out: Vec<(usize, usize)> = self
            .layout
            .elements
            .iter()
            .enumerate()
            .filter_map(|(i, e)| {
                let n = e.get("name")?;
                names.iter().position(|w| w.eq_ignore_ascii_case(n)).map(|k| (i, k))
            })
            .collect();
        for (base, g) in self.group_spans() {
            out.extend(g.widgets_named(names).into_iter().map(|(i, k)| (i + base, k)));
        }
        out
    }
}
