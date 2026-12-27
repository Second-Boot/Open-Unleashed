//! The drop-downs, check boxes and the set-up's sliders.

use super::*;

impl LayoutScreen {
    // `NFS5.CheckBox` keeps **two** entries of its pack, `onIndex` and `offIndex`,
    // and `CheckBox.ctr`'s one SHAPE part is written `shapeIndex.value=data.onIndex`
    // — the ticked one, as a default. Which is drawn is the code's:
    // `FECheckBox::refresh` **0x4C3730** asks the `boolAccessor` (`[this+0x144]`,
    // vtable +0x6C) and writes `[this+0x14C]` (`data.onIndex`) or `[this+0x150]`
    // (`data.offIndex`) into `checkBoxPic.shapeIndex` (`[this+0x148]`, through
    // 0x5271F0); 0x4C36E0 is the per-frame watch that calls it when the bool moves.
    //
    // All ten shipped boxes are on `repair.lay` with a `QUICKFIX.<category>` bool, and
    // each of those is registered with a default index of **0** — false — at
    // 0x4F2584 and its nine neighbours, so the repair screen opens with every box
    // clear. The port keeps the same basket — `repair_ticks` in `main.rs`, handed to this
    // screen as `checks` by `bind_checks` — so a box shows what the player has ticked. *(This
    // said "the port has no per-category repair basket" until 2026-09-21; it had one.)*
    pub(in crate::layout) fn draw_check_box(&self, d: WidgetDraw<'_>, out: &mut Vec<Sprite>) {
        let WidgetDraw { i, e, x, y, aspect, .. } = d;
        let on = self.checks.get(&i).copied().unwrap_or(false);
        let key = if on { "onIndex" } else { "offIndex" };
        let Some(index) = e.int(key).filter(|n| *n >= 0).map(|n| n as usize) else { return };
        let Some(file) = e.get("shapePathName").filter(|v| !v.is_empty()) else { return };
        let Some(&(tex, aw, ah)) = self.shapes.get(&(file.to_string(), index)) else { return };
        let (pos, size) = self.place(aspect, x, y, aw, ah);
        out.push(Sprite { texture: tex, pos, size, uv_min: [0.0, 0.0], uv_max: [1.0, 1.0], color: [1.0, 1.0, 1.0, 1.0], rotation: 0.0, pivot: [0.5, 0.5], tri: None, corner_colors: None, depth: None });
    }

    // `NFS5.CarSettingSlider` is the template's transparent track (`color.value` is
    // `0x00000000`) and a 6×11 knob from `weeicons.fsh` entry 8, whose `pos.value` is
    // `0,0` and `HIDDEN|READONLY` because the code moves it. The scrollbar helper the
    // class owns does that at **0x4D0C0C…0x4D0C68**, the horizontal branch of
    // `[helper+0x130] == 0`:
    //
    // ```text
    // track = width(track part)          // 0x4E2B90
    // knob  = width(knob part)
    // dx    = count > 1 ? index * (track - knob) / (count - 1) : 0
    // knob.x = knobBase.x + dx           // [helper+0x114]
    // ```
    //
    // — and the vertical branch (0x4D0BBE…0x4D0C06) is the same on `y` over
    // `height(track) - height(knob)` (0x4E2BA0) against `[helper+0x118]`. All five
    // shipped sliders are `width=90 height=13` against a 6×11 knob, so they are
    // horizontal. The index and the count come from the accessor's own registration
    // (`career::car_setup_index`).
    //
    // The knob is one of **three** parts, and the state picks which: the helper binds
    // `knob.pos`, `hoverknob.pos` and `hovermousedownknob.pos` (0x4D0831…0x4D08AA, into
    // `[helper+0xEC/+0xF0/+0xF4]`) and moves all three to the same place (0x5276E0 at
    // 0x4D0C7B, 0x4D0C8F, 0x4D0CA5); the class's draw, slot 15, **is** 0x4C8260, which walks
    // the part list of the **current** state (0x525830: `[[this+0xD4]] + 0x525570()·4`) —
    // `[state.normal]` the knob (`weeicons.fsh` 8), `[state.hover]` `hoverknob` (34),
    // `[state.focused]` `hovermousedownknob` (35) — [`drawn_state`](Self::drawn_state).
    pub(in crate::layout) fn draw_car_setting_slider(&self, d: WidgetDraw<'_>, out: &mut Vec<Sprite>) {
        let WidgetDraw { i, e, x, y, w, aspect, selected, hovered, .. } = d;
        let (idx, count) = self.knobs.get(&i).copied().unwrap_or((0, 1));
        for (px, py, file, index, _) in self.shape_parts_at(e, &self.drawn_state(e, i, selected, hovered), None) {
            let Some(&(tex, dw, dh)) = self.shapes.get(&(file, index)) else { continue };
            let dx = if count > 1 { (idx * (w - dw).max(0.0) as i32 / (count - 1)) as f32 } else { 0.0 };
            let (pos, size) = self.place(aspect, x + px + dx, y + py, dw, dh);
            out.push(Sprite { texture: tex, pos, size, uv_min: [0.0, 0.0], uv_max: [1.0, 1.0], color: [1.0, 1.0, 1.0, 1.0], rotation: 0.0, pivot: [0.5, 0.5], tri: None, corner_colors: None, depth: None });
        }
    }

    // `ComboBox.ctr` (the class is `NFS5.ComboBoxSlider`, 86 widgets) and
    // `ColorBox.ctr` (11) are the same widget, and it is a **dark-red bar**, not a
    // caption floating on the background:
    //
    // * `backrect` fills `0,0`…`data.width,data.height` with `0xFFBC0000`,
    //   `HIDDEN|READONLY` so no layout changes it — the same dark red as a
    //   `NFS5.GOTOBUTTON`'s pill (§4.3);
    // * `labelleft` puts the widget's own `stringID` at `5,2` in `universC11b.ffn`,
    //   white;
    // * `arrowbutton` is `weeicons.fsh` entry **14** at
    //   `data.width-arrowbutton.size.width-4,4`, which `shape_parts` already places;
    // * `selectionbox` is the drop-down and is not in `[state.normal]`.
    //
    // The value is the one piece the template does not settle: its `label` part is
    // `text.value=%data.accessor%` at `data.width-10-label.size.width-3,2` in
    // `universC11m.ffn` with `foreColor=0x00000000` — a **transparent** colour, so the
    // class draws the value from code (`FeComboBox`, the class `NFS5.ListBox` shares)
    // and the part is the editor's preview. Where the code puts it is read further down —
    // 0x4C6054 for the caption and 0x4C6237 for the value — and the port follows that.
    // *(This said "the port keeps its own right-aligned draw … approximation, as before"
    // until 2026-09-21, eighty lines above the reading that retired it; the two only came
    // to sit in one function when this arm was moved out of the class match.)*
    /// The caption's font `[+0x190]`: 0x4C555E picks `univers8b.ffn` (`[+0x184]`) under
    /// `data.usesmallfont`, else `[+0x188]`, `universC11b.ffn` — which is `labelleft`'s own
    /// `fontPathName` in both templates.
    pub(super) fn combo_caption_font(&self, e: &nfs_formats::lay::Element) -> Option<&BitmapFont> {
        let small = self.attr_num(e, "usesmallfont").is_some_and(|v| v != 0.0);
        (!small)
            .then(|| self.controls.get(&e.class).and_then(|c| c.part("labelleft")).and_then(|p| self.part_attr(e, p, "fontPathName")).map(|f| f.to_lowercase()))
            .flatten()
            .or_else(|| small.then(|| SMALL_FONT.to_string()))
            .and_then(|f| self.fonts.get(&f))
            .or_else(|| self.fonts.get(DEFAULT_FONT))
    }

    /// `[+0x1F0]`, the **caption strip**'s width, set by slot 1 every tick (0x4C5594…0x4C55E5):
    /// 0 unless `data.nolabel` (`[+0x1FC]`) is 0 and the `labelleft` part (`[+0x1A0]`) is there;
    /// then the caption's measured width (0x536970 in the caption font `[+0x190]`) plus 6.0,
    /// truncated (`_ftol` 0x5A0F98). Settled 2026-09-28: the string measured is `0x4C55C9`'s call
    /// to `0x4E7310`, which is just `return [part+0x19C]` — the `labelleft` part's own cached
    /// text, the same field [`part_text`](Self::part_text) documents. That field's `LOCALIZEDTEXT`
    /// load (0x4E66E0 → 0x4E06D0) already answers id 0 with the empty string 0x5E8E50 (read
    /// 2026-09-26, layout.rs §"LOCALIZEDTEXT's load"), so a combo with `stringID=0` measures an
    /// empty caption in the original too — width 0, strip 6, matching this port's own
    /// `.filter(|n| *n != 0)`.
    pub(crate) fn combo_strip(&self, e: &nfs_formats::lay::Element) -> f32 {
        if self.attr_num(e, "nolabel").unwrap_or(0.0) != 0.0 {
            return 0.0;
        }
        let text = e.string_id().filter(|n| *n != 0).and_then(|n| self.fe_strings.get(n)).unwrap_or("");
        let Some(f) = self.combo_caption_font(e) else { return 0.0 };
        (f.measure(text).0 + 6.0).trunc()
    }

    pub(in crate::layout) fn draw_combo(&self, d: WidgetDraw<'_>, out: &mut Vec<Sprite>, overlay: &mut Vec<Sprite>) {
        let WidgetDraw { i, e, x, y, w, h, aspect, selected, hovered, .. } = d;
        self.glinty_box(d, out, tint);
        let state = self.state_for(e, i, selected, hovered);
        if self.open_combo == Some(i) {
            // a colour box's list is an ordinary drop-down of swatches (§4.171); the
            // editor replaces it once the custom row has raised the latch (0x4C3D0C:
            // focus and `[0x65B710]`) — §4.66, §4.86
            if self.open_picker() == Some(i) {
                self.color_picker(overlay, aspect, FeRect::new(x, y, w, h), tint);
            } else {
                self.drop_down(overlay, aspect, e, i, x, y, tint);
            }
        }
        // **A disabled combo is dim**: 0x4C5992 `call 0x4C7E40` and, when true, the
        // bar's colour is 0x4D87F0(0x30FF0000, fade) (0x4C599C) in place of the red / amber, and
        // the two text colours take alpha 0x30 (0x4C59D0 `neg al / sbb / and al, 0x31 / add 0xFF`
        // = 0x30 disabled, 0xFF otherwise, into 0x4D87E0 / 0x4D87D0, 0x4C59E0 / 0x4C5A09). The
        // template's `[state.disabled]` lists the same parts as `normal`, so this is all code.
        //
        // **The bar's colour is the code's, not the template's** (ISS4-COMBO, read 2026-11-17): the
        // draw's prologue keeps one fill colour in a local — `[L+0x24]`, `L` the `esp` after
        // 0x4C5829's `push ebp` — written `0x4D87F0(0xFFBC0000, fade)` at 0x4C591F, then
        // overwritten with the disabled red above (0x4C59CA from 0x4C59A9) or with **amber**,
        // 0x4D87C0(fade), when the widget is **hovered** (0x4C7C90, `[+0x10C] & 4`) **or focused**
        // (0x4C7DD0, flag 0x40 — a combo holds focus exactly while its list is open, §4.43)
        // (0x4C59AD…0x4C59CA). The `nolabel != 4` arm fills the `backrect` with that local
        // (0x4C5ED3 `mov edx, [esp+0x24]` at `esp = L` → 0x4D9280 at 0x4C5F10), the `nolabel == 4`
        // arm its stencil with it (0x4C5C3E, below). The template's `backrect` `color`
        // (0xFFBC0000) is only the editor's preview: 0x4C5810 never reads the part's colour.
        let dim = state == "disabled";
        let lit = hovered == Some(i) || self.open_combo == Some(i);
        for (px, py, pw, ph, _) in self.state_rects(e, state) {
            let col = if dim {
                [0xff, 0, 0, 0x30]
            } else if lit {
                [0xff, 0xbb, 0, 0xff]
            } else {
                [0xbc, 0, 0, 0xff]
            };
            out.push(self.quad(aspect, x + px, y + py, pw.max(1.0), ph.max(1.0), tint(col)));
        }
        // `data.dropshadow == 2` replaces the `backrect`'s plain fill with §4.22's red
        // ramp, 0x521900 — the combo has its own call at 0x4C5EC9, on the
        // `data.nolabel != 4` path, over the same `backrect` box. Three of the 86
        // sliders carry 2 and all three are `nolabel=2`, so all three reach it. §4.78.
        // **Under the text**: 0x4C5EC9 comes before the stems (0x4C5F50…), the caption
        // (0x4C6054) and the value (0x4C6237). (history: `game-history.md` §22.2)
        if self.attr_num(e, "dropshadow") == Some(2.0) {
            let (l, r) = (tint([0xe0, 0x0c, 0x0c, 0xff]), tint([0x82, 0, 0, 0xff]));
            let (x0, y0, x1, y1) = (x + 1.0, y + 1.0, x + w - 1.0, y + h - 1.0);
            self.gouraud(out, aspect, [[x0, y0], [x1, y0], [x0, y1], [x1, y1]], [l, r, l, r]);
        }
        // PORT-DEVIATION D54: the box the pad stands on takes the buttons' amber over its caption strip, or
        // over the box without one. It was made on the reading that a closed combo has no hover look; it has
        // (the amber fill above, 0x4C59AD), so this now paints amber over the same amber (§4.180)
        if self.pad_mark && hovered == Some(i) && self.open_combo != Some(i) && !dim && self.attr_num(e, "nolabel") != Some(4.0) {
            let strip = self.combo_strip(e);
            let bw = if strip > 0.0 { strip } else { w };
            out.push(self.quad(aspect, x + 1.0, y + 1.0, bw - 2.0, h - 2.0, tint([0xff, 0xbb, 0, 0xff])));
        }
        // The same stems the buttons have (§4.24), from the same draw — a combo slider
        // and a colour box share `FeComboBox`'s slot 1, and 0x4C5F18…0x4C5FB2 is its
        // copy of the pair: 0x4D9280 twice, one pixel wide, in 0x4D87E0 of the fade
        // (black), each `backrect.height + stem` tall. The left one at the widget's
        // own x (0x4C5F4F), the right at `x + backrect.width` plus **one more pixel
        // when the list is scrolling** (0x4C5F93 reads the `[this+0x1DC]` flag and
        // adds its truth to the x) — a closed combo never scrolls, so the port adds
        // nothing. `backrect` is `data.width` x `data.height` in `ComboBox.ctr`.
        //
        // Unlike the buttons' pair this one is not behind `glintybox`: the draw
        // reaches it whichever way the background above it went (0x4C5E8C's two arms
        // on `dropshadow == 2` both fall into it). **It is not on the `nolabel == 4`
        // path**: 0x4C5A29 `jne 0x4C5E74` sends every other value to the background and
        // the stems, and the `nolabel == 4` arm ends at 0x4C5E6F `jmp 0x4C64FB`, past
        // them. (history: `game-history.md` §22.3)
        //
        // A third one-pixel bar follows, 0x4C5FB7…0x4C5FF6: black again, `backrect.height`
        // tall (0x4E2BA0), at `backrect.left + [+0x1F0]` — the end of the caption strip
        // (`combo_strip`), which a release on a closed combo treats as a step, not an open
        // (0x4C6BB8, `App` side).
        self.combo_stems(d, out);
        // The arrow is **not** drawn from a state's part list: the family's slot 1 / 15 / 27
        // (0x4C5460 / 0x4C6A60 / 0x4C5810) never reach 0x4C8260; the bind looks `arrowbutton`
        // up by name (0x4C535D → `[+0x19C]`) and the draw paints that part's entry itself,
        // through 0x4D9AF0, whenever the widget is not hidden (0x4C5818: 0x4C7ED0) — at
        // 0x4C5DB4 on the `nolabel == 4` path and 0x4C62BA on the other. So the part is
        // fixed, whatever the state (every non-hidden state of `ComboBox.ctr` /
        // `ColorBox.ctr` lists it anyway).
        //
        // **X, read to the instruction, 0x4C6260…0x4C629E (`nolabel != 4` only —
        // 0x4C5DA1's other arm still centres on `data.width`, untouched):** `ecx = [esi+0x19c]`
        // ("arrowbutton"'s own field), `0x4d87d0(0,0,ebx)` picks its current-state frame index,
        // `0x4e6a90(part, state)` answers that frame's entry (`edi -= [eax+0x14]`, the frame's
        // own **width** — the same `aw` this loop already reads off `self.shapes`), `0x4e2b90`
        // on `[esi+0x17c]` (`backrect`) gives `edi`'s starting value — **`backrect.width`**
        // (the same object the stems above measure) — and `lea ecx,[edi+eax-3]` is the sum:
        // `backrect.width − entry.width − 3`. The template's own `pos` (`ComboBox.ctr` /
        // `ColorBox.ctr`, `data.width−arrowbutton.size.width−4,4`) is one pixel short — the
        // 1-px shift every combo's golden shows, now closed.
        //
        // **Y, read the same range, `base` settled 2026-09-28 (mechanical stack simulator,
        // `RE/notes/layouts.md` "Combo arrow `y` base, settled"):** `H = 0x4e2ba0` on the same
        // `backrect` (its **height**, `h` below — `ComboBox.ctr`'s `backrect.size =
        // data.width,data.height`, and `h` is that same `data.height`), `eh = [ebp+0x18]` (the
        // same frame's **height**, `ah` below), `(H−eh)` halved by the `cdq`/`sub`/`sar`
        // rounding-toward-zero idiom (Rust's `i32` `/` truncates the same way), `+ base + 1`.
        // `base` is `[esp+0x2c]` at 0x4C6274 — a spill slot this draw function (0x4C5810…)
        // reuses for several unrelated locals (the stem-height floats at 0x4C610D/0x4C611B,
        // among others) across ~250 intervening instructions with no `ret`, so the *literal*
        // text `[esp+0x2c]` names a different physical slot every time a `push`/`call` in
        // between shifts the true offset — resolved with a real stack simulator
        // (`.scratch_re/esp_walk.py`, a CFG-and-esp-delta walk, not a hand trace): the write
        // that survives to 0x4C6274 is 0x4C5916 (`mov [esp+0x24], ebp`, at its own delta),
        // `ebp = 0x4e2b50(backrect, &offset)` (`backrect.pos.y` (0, `ComboBox.ctr`'s
        // `backrect.pos.value=0,0`) `+ offset.y`, `offset` = **0x4C8670(this)'s own box** —
        // the same fully-resolved box `widgets.rs`'s scrollbar code above cites, so
        // `offset.y = box.top` — **the widget's own on-screen `y`, task 1's settled chain**)
        // `+ L2`, `L2 = 0x4C8760(this)`'s vertical output seeded with this widget's own
        // `0x525310` **y** and nudged only while `0x4E3640`'s scroll-drag flag bits 8/0x10 are
        // set — a transient per-frame input state, 0 at rest (every scripted still is
        // non-dragging) — so `base = box.top = y` at rest, exactly the widget's own already-
        // resolved on-screen `y`. Ported: the fixed template `y` (`…,4`) is replaced by the
        // real formula on the `nolabel != 4` path (the scroll-drag nudge is not modelled — no
        // shipped still has a combo mid-drag).
        let arrow_at = out.len();
        self.combo_arrow(d, out);
        self.combo_caption(d, out);
        // And the value, which the class draws itself — `FeComboBox`'s own draw has
        // two text calls, and they settle both:
        //
        // * **0x4C6054** puts the caption at `(x + 5, y + 2)` with align **0** in the
        //   font at `[this+0x190]` — the template's `labelleft`, same place;
        // * **0x4C6237** puts the value with align **2** anchored at
        //   `x + width(this) - 12` (0x4C6220, over 0x4E2B90's width) at the widget's
        //   own `y`, in the second font `[this+0x194]`.
        //
        // The template's `label` part says `data.width-10-label.size.width-3,2`, which
        // is the same right edge one pixel further in and two rows down; the code is
        // what runs, so the port follows the code. That retires the approximation this
        // arm used to carry.
        //
        // **A colour box shows no value text.** Past the caption, 0x4C60FA tests the class's
        // `[this+0x1DE]` (set for `NFS5.ColorBox` alone, §4.44) and draws, in place of the
        // value, a **20 × 10 swatch** of the accessor's current colour — slot 29 0x4C4BF0 →
        // `FEColourAccessor` 0x4B94C0, `[+0x2C]` — at `(x + width − 40, y + 4)`, `width` the
        // `backrect`'s (0x4E2B90 on `[+0x17C]`, the same the value's `x + width − 12` uses),
        // filled `0x4D87F0(colour, fade)` through 0x4D9280 (0x4C6154) and outlined black
        // `0x4D87E0(fade)` through 0x4D9200 (0x4C618B); then 0x4C6193 jumps past the value
        // draw to the arrow (0x4C623F). `nolabel == 1` is tested first (0x4C6062) and keeps
        // the left-aligned value — no shipped colour box has it (all eleven carry 0). §4.171.4.
        let tail = self.combo_value(d, state, out, arrow_at);
        if tail == ComboTail::Stop {
            return;
        }
        self.combo_tail(d, tail, out);
        self.combo_bevel_or_shadow(d, out);
    }

    /// The glass / raised bevel and the outline that close `FeComboBox`'s draw (0x4C5DBC…0x4C5E6F
    /// on the `nolabel == 4` arm, 0x4C62C2…0x4C64F6 on the other), see [`Self::draw_combo`].
    pub(super) fn combo_tail(&self, d: WidgetDraw<'_>, tail: ComboTail, out: &mut Vec<Sprite>) {
        let WidgetDraw { i, e, x, y, w, h, aspect, hovered, .. } = d;
        // and last of all, over everything it has just drawn — the label included —
        // the inset highlight 0x521810 (0x4C5E6A in the closed arm, 0x4C636D in the
        // other), over the **`backrect`** part: `0x4E2B90([this+0x17C])` is
        // `[[part+4]+0x38]`, its width, and `0x4E2BA0` `[+0x3C]`, its height, and
        // `ComboBox.ctr` fixes that part at `pos=0,0` size `data.width,data.height`
        // `HIDDEN|READONLY`, so it is the widget's own box. The same (x, y) pair
        // feeds the box's own one-pixel outline at 0x4C5C31.
        //
        // Both arms skip it when the widget is pressed (0x4C5DC5/0x4C5DCE and
        // 0x4C62CB/0x4C62D4, which is where §4.58's bevel goes instead) and send
        // `data.dropshadow == 2` to 0x521970 instead — `[this+0x209]`, which the bind
        // sets at 0x4C5064 out of the same three-way split the buttons use
        // (0x4C505A…0x4C5088). Three of the 86 sliders carry 2; `ListBox.ctr` has no
        // `dropshadow` at all and `ColorBox.ctr`'s is 1, so both leave the byte 0 and
        // take this. §4.76.
        let pressed = self.pressed_on(i, hovered);
        let raised = self.attr_num(e, "dropshadow") == Some(2.0);
        if !pressed {
            if raised {
                self.bevel_up(out, aspect, FeRect::new(x, y, w, h), 3.0);
            } else {
                self.glass(out, aspect, FeRect::new(x, y, w, h), &tint);
            }
        }
        // **Then the box's one-pixel outline, black** (ISS4-COMBO, read 2026-11-17), pressed or
        // not (0x4C6377 joins at 0x4C637F): 0x4D9200(x, y, backrect.width + [+0x1DC],
        // backrect.height, 0x4D87E0(fade)) at 0x4C639F…0x4C63E8 — `x` / `y` the floats at
        // `[L+0x14]` / `[L+0x10]` (0x4C5E74…0x4C5E88), the width one more while the list scrolls,
        // which a closed combo never does. Gate 0x4C637F…0x4C639D: always when
        // `data.dropshadow != 2` (`[+0x209]` 0); a `dropshadow == 2` box takes it unless it is
        // hovered (0x4C7C90) and not pressed (0x4C7CB0) — and exactly then it gets a **white**
        // outline instead, 0x4D9200(…, 0x4D87D0(fade)) at 0x4C649C…0x4C64F6, at the plain width.
        // This black frame is what the original's every combo shows around the red bar; without
        // it the bar's own red rim (the glass is inset one pixel) read as a red outline.
        // The `nolabel == 4` arm has its own glass (0x4C5DBC…0x4C5E6A, the same two gates) and
        // then jumps past this outline (0x4C5E6F `jmp 0x4C64FB`): its frame came earlier, 0x4C5C31.
        if tail == ComboTail::Glass {
            return;
        }
        let hover_raised = raised && hovered == Some(i) && !pressed;
        let outline = if hover_raised { [0xff, 0xff, 0xff, 0xff] } else { [0, 0, 0, 0xff] };
        self.outline(out, aspect, FeRect::new(x, y, w, h), tint(outline));
    }

    /// The last block of `FeComboBox`'s draw, 0x4C6947…0x4C6A51, over everything the draw put down
    /// (both arms reach it through 0x4C64FE; a list box leaves at 0x4C6950 on `[+0x1DD]`).
    ///
    /// **Pressed** — hovered (0x4C7C90), a button held (0x5299C0) and not disabled (0x4C7E40) — it
    /// is the sunken bevel 0x521050 with thickness **3** (0x4C69DF) and the draw returns; **otherwise**,
    /// when `data.dropshadow == 1` (`[+0x208]`, 0x4C69F0; 81 of the 86 sliders and every colour
    /// box), the **drop shadow 0x520F00 at (4, 4)** (0x4C6A4C) — the same shadow a
    /// `NFS5.GOTOBUTTON` has (0x4C9235), and the dark rim right of and under every closed combo in
    /// the original's stills (ISS4-COMBO, 2026-11-17).
    ///
    /// Both take one rect. `w` is the `backrect`'s width (0x4C69BE / 0x4C6A2B); `h` the `backrect`'s
    /// height plus the `selectionbox`'s (0x4C6998 + 0x4C69A5 / 0x4C6A05 + 0x4C6A12), the latter the
    /// rows' height slot 1 sets every tick (0x4C57D5 → 0x4E2C20), **0 while the combo holds no
    /// focus** (0x4C53C4) and the clamped rows' height while its list is open (`drop_down_rect`).
    /// `x` is `0x4E2B20(selectionbox, &box)` — its `pos.x` 0 plus the 0x4C8670 box's left —
    /// plus the scroll-drag `dx` `[L+0x3C]` (0x4C6961…0x4C696E, into the argument slot `[E+4]`).
    ///
    /// **`y` is the widget's own top**, `[E−0x14]` (0x4C69CF / 0x4C6A3C), `E` the entry `esp`.
    /// With `L = E − 0x5C` (`sub esp, 0x4C`, three pushes, 0x4C5829's `push ebp`) that slot is
    /// `[L+0x48]`, written at 0x4C5846 (0x525310's `y`, at `esp = L − 4`) and 0x4C5898 (`y` plus
    /// the parent offset of the draw's argument, at `esp = L`) — 0x525310, 0x4C8760, 0x4C8670
    /// and 0x4E2B20 all end in `ret 4`, so their pushed argument is gone when they return.
    /// *(§4.58 had `y` as the box's **bottom**, `[0x4C8670()+0xC]` stored at 0x4C58D2: that store is
    /// `[L+0x58]` = `[E−4]`, a different slot; the trace that put it at `[E−0x14]` left the four
    /// callee-popped arguments on the stack. The port drew the pressed bevel one box lower
    /// until 2026-11-17.)*
    pub(super) fn combo_bevel_or_shadow(&self, d: WidgetDraw<'_>, out: &mut Vec<Sprite>) {
        let WidgetDraw { i, e, x, y, w, h, aspect, hovered, .. } = d;
        let open_h = if self.open_combo == Some(i) { self.drop_down_rect(e, i, x, y).map_or(0.0, |r| r.3) } else { 0.0 };
        let rect = FeRect::new(x, y, w, h + open_h);
        if self.pressed_on(i, hovered) {
            self.bevel(out, aspect, rect, 3.0);
        } else if self.attr_num(e, "dropshadow") == Some(1.0) {
            self.drop_shadow(out, aspect, rect, 4.0, 4.0);
        }
    }

    /// 0x4D9200: a one-pixel frame, four calls to the bar primitive 0x4D9280 —
    /// `(x, y, w, 1)`, `(x, y + h − 1, w, 1)`, `(x, y, 1, h)`, `(x + w − 1, y, 1, h)`.
    pub(super) fn outline(&self, out: &mut Vec<Sprite>, aspect: f32, r: FeRect, col: [f32; 4]) {
        let FeRect { x, y, w, h } = r;
        for (bx, by, bw, bh) in [(x, y, w, 1.0), (x, y + h - 1.0, w, 1.0), (x, y, 1.0, h), (x + w - 1.0, y, 1.0, h)] {
            out.push(self.quad(aspect, bx, by, bw, bh, col));
        }
    }

    /// The combo's stems (0x4C5F18…0x4C5FF6, see [`Self::draw_combo`]): left, right and the
    /// caption strip's end, off the `nolabel == 4` path.
    pub(super) fn combo_stems(&self, d: WidgetDraw<'_>, out: &mut Vec<Sprite>) {
        let WidgetDraw { e, x, y, aspect, .. } = d;
        if self.attr_num(e, "nolabel") != Some(4.0) {
            let stem = tint([0, 0, 0, 0xff]);
            let bh = self.attr_num(e, "height").unwrap_or(0.0) as f32;
            let bw = self.attr_num(e, "width").unwrap_or(0.0) as f32;
            let at = |k: &str| self.attr_num(e, k).unwrap_or(0.0) as f32 + bh;
            out.push(self.quad(aspect, x, y, 1.0, at("stemleftheight"), stem));
            out.push(self.quad(aspect, x + bw, y, 1.0, at("stemrightheight"), stem));
            out.push(self.quad(aspect, x + self.combo_strip(e), y, 1.0, bh, stem));
        }
    }

    /// The combo's `arrowbutton` entry (0x4C6260…0x4C629E, see [`Self::draw_combo`]).
    pub(super) fn combo_arrow(&self, d: WidgetDraw<'_>, out: &mut Vec<Sprite>) {
        let WidgetDraw { e, x, y, w, h, aspect, .. } = d;
        for (px, py, file, index, flip) in self.shape_parts_in(e, &["arrowbutton".to_string()], None) {
            let Some(&(tex, aw, ah)) = self.shapes.get(&(file, index)) else { continue };
            // the template's own `x` is `data.width − arrowbutton.size.width − 4`; 0x4C629E's
            // is one pixel further right (`nolabel == 4`'s own centring, 0x4C5DA1, is untouched)
            let px = if self.attr_num(e, "nolabel") != Some(4.0) { w - aw - 3.0 } else { px };
            let py = if self.attr_num(e, "nolabel") != Some(4.0) { 1.0 + ((h as i32 - ah as i32) / 2) as f32 } else { py };
            let (pos, size) = self.place(aspect, x + px, y + py, aw, ah);
            let (u0, u1) = if flip & 1 != 0 { (1.0, 0.0) } else { (0.0, 1.0) };
            let (v0, v1) = if flip & 2 != 0 { (1.0, 0.0) } else { (0.0, 1.0) };
            out.push(Sprite { texture: tex, pos, size, uv_min: [u0, v0], uv_max: [u1, v1], color: [1.0, 1.0, 1.0, 1.0], rotation: 0.0, pivot: [0.5, 0.5], tri: None, corner_colors: None, depth: None });
        }
    }

    /// The combo's caption, where the template's `labelleft` puts it, in the font
    /// `data.usesmallfont` picks.
    pub(super) fn combo_caption(&self, d: WidgetDraw<'_>, out: &mut Vec<Sprite>) {
        let WidgetDraw { i, e, x, y, h, aspect, strings, selected, hovered, .. } = d;
        let dim = self.state_for(e, i, selected, hovered) == "disabled";
        if let Some(c) = self.controls.get(&e.class)
            && let Some(p) = c.part("labelleft")
            && let Some(t) = e.string_id().filter(|n| *n != 0).and_then(|n| strings.get(n)).filter(|t| !t.is_empty())
            && let Some(mut col) = self.part_colour(e, p, "foreColor").filter(|c| c[3] != 0)
        {
            if dim {
                col[3] = 0x30; // 0x4C59D0: a disabled combo's text alpha, see `draw_combo`
            }
            let (px, py) = self
                .part_attr(e, p, "pos")
                .and_then(|v| self.ev_pair(e, v, 0))
                .unwrap_or((0, 0));
            // **`data.usesmallfont`** puts both strings in `univers8b.ffn`. The class
            // keeps two hard-coded fonts — `[this+0x184]` is `univers8b.ffn`
            // (0x4C4E8E) and `[this+0x188]` `universC11b.ffn` (0x4C4EC6) — and
            // 0x4C555E picks between them into the caption's slot `[this+0x190]`,
            // which is the font the caption draw reads at 0x4C604A. The value's slot
            // `[this+0x194]` takes the same `univers8b.ffn` when the flag is set and
            // the template's `label` font (0x4C532E) when it is not. Twenty-nine of
            // the 46 shipped sliders that carry the key set it.
            let small = self.attr_num(e, "usesmallfont").is_some_and(|v| v != 0.0);
            let f = (!small)
                .then(|| self.part_attr(e, p, "fontPathName").map(|f| f.to_lowercase()))
                .flatten()
                .or_else(|| small.then(|| SMALL_FONT.to_string()))
                .and_then(|f| self.fonts.get(&f))
                .or_else(|| self.fonts.get(DEFAULT_FONT));
            if let Some(f) = f {
                self.text_in(out, aspect, f, t, x + px as f32, y + py as f32, (y, h), 0.0, 0, tint(col));
            }
        }
    }

    /// The combo's value (or a colour box's swatch, see [`Self::draw_combo`]). Returns how much of
    /// the draw's tail follows: the `nolabel == 4` arm has its own glass and skips the outline
    /// (0x4C5E6F), every other arm reaches the common tail 0x4C623F (`nolabel == 1` too, through
    /// 0x4C60B7 → 0x4C6236); [`ComboTail::Stop`] only when the port has no font for the value.
    pub(super) fn combo_value(&self, d: WidgetDraw<'_>, state: &str, out: &mut Vec<Sprite>, arrow_at: usize) -> ComboTail {
        let WidgetDraw { i, e, x, y, w, aspect, strings, hovered, accessor, .. } = d;
        if self.classes[i] == WidgetClass::ColorBox && self.attr_num(e, "nolabel") != Some(1.0) {
            if let Some(c) = self.swatches.get(&i) {
                let (sx, sy, sw, sh) = (x + w - 40.0, y + 4.0, 20.0, 10.0);
                let black = tint([0, 0, 0, 0xff]);
                out.push(self.quad(aspect, sx, sy, sw, sh, tint(*c)));
                for (bx, by, bw, bh) in [(sx, sy, sw, 1.0), (sx, sy + sh - 1.0, sw, 1.0), (sx, sy, 1.0, sh), (sx + sw - 1.0, sy, 1.0, sh)] {
                    out.push(self.quad(aspect, bx, by, bw, bh, black));
                }
            }
        } else if let Some(v) = e.get("accessor").filter(|a| !a.is_empty()).and_then(accessor) {
            let f = self
                .controls
                .get(&e.class)
                .filter(|_| !self.attr_num(e, "usesmallfont").is_some_and(|v| v != 0.0))
                .and_then(|c| c.part("label"))
                .and_then(|p| self.part_attr(e, p, "fontPathName"))
                .map(|f| f.to_lowercase())
                .or_else(|| self.attr_num(e, "usesmallfont").is_some_and(|v| v != 0.0).then(|| SMALL_FONT.to_string()))
                .and_then(|f| self.fonts.get(&f))
                .or_else(|| self.font_for(e));
            let Some(f) = f else { return ComboTail::Stop };
            // **`nolabel == 4`** is a second box, and eleven of the shipped sliders
            // ask for it — all on `advgraphics.lay`, `graphicsettings.lay` and
            // `audioreal.lay`, the same eleven that carry a non-zero
            // `GraphicsSpecialCaseWidth`. `FeComboBox` takes that branch at 0x4C5A26
            // and draws, immediately to the **right** of the slider at
            // `x + data.width` (`[this+0x1C8]`, bound at 0x4C4FDE):
            //
            // * a fill that wide and the slider's own height, **0xA0444444**
            //   (0x4C5A34, through 0x4D9280 at 0x4C5A80);
            // * the same box outlined in **black** — 0x4D87E0 of the fade at
            //   0x4C5A86, through the four-bar 0x4D9200 at 0x4C5AC9;
            // * and the value **centred** in it, at
            //   `x + data.width + GraphicsSpecialCaseWidth/2` and `y + 2`, in
            //   **0xAAFFFFFF** and the same `[this+0x194]` font the ordinary draw uses
            //   (0x4C5B30…0x4C5BD0).
            //
            // and the **`"N/A"`** of `FEStrings` 299 that 0x4C5B64 puts there
            // instead when the widget is **disabled** — 0x4C5AD3 chooses between the
            // two on 0x4C7E40, `[this+0x10C] & 0x10` or the accessor's own byte
            // (§4.65, §4.112). That arm was unreachable until §4.113 gave this port a
            // disabled flag; it is drawn now. §4.125.
            let gscw = self.attr_num(e, "GraphicsSpecialCaseWidth").unwrap_or(0.0) as f32;
            // **The two text colours are the prologue's** (ISS4-COMBO, read 2026-11-17), at `L` =
            // the `esp` after 0x4C5829's `push ebp`: `[L+0x28]` = 0x4D87F0(0x4D87E0(fade), a)
            // — **black** — stored at 0x4C59F5 (after 0x4C59F0's `add esp, 8`), and `[L+0x18]` =
            // 0x4D87F0(0x4D87D0(fade), a) — **white** — stored at 0x4C5A19 (`esp = L − 8`), `a`
            // 0x30 disabled / 0xFF otherwise (0x4C59D0, 0x4C59F9). The caption reads
            // `[esp+0x20]` at `esp = L − 8` (0x4C6027) = white; the `nolabel == 1` value the same
            // (0x4C608B); **the ordinary value `[esp+0x30]` at `esp = L − 8` (0x4C61C1) — and the
            // disabled "Н/Д" `[esp+0x34]` at `L − 12` (0x4C61FB) — the black one**. So the value
            // is black on the red bar, in every state; the port drew it white (amber when
            // selected), which nothing in 0x4C5810 does. The template's `label` `foreColor`
            // `0x00000000` is the same black with alpha 0, the editor's preview.
            let a = if state == "disabled" { 0x30 as f32 / 255.0 } else { 1.0 };
            let (white, black) = ([1.0, 1.0, 1.0, a], [0.0, 0.0, 0.0, a]);
            // **`nolabel == 1`** — all fourteen of them on `display.lay`, and all
            // fourteen with `stringID=0`, so they have no caption of their own — puts
            // the **value** where the caption would go instead: 0x4C6080 takes the
            // `label` part's string, 0x4C609F its x as `x + 5` and `y + 2`, 0x4C6098
            // align **0**, and 0x4C60AE the **caption's** font `[this+0x190]` rather
            // than the value's `[this+0x194]`, before jumping into the ordinary
            // draw's last two pushes at 0x4C6236. So it is left-aligned in the
            // caption's place, not right-aligned against the arrow.
            if self.attr_num(e, "nolabel") == Some(1.0) {
                let small = self.attr_num(e, "usesmallfont").is_some_and(|q| q != 0.0);
                let cf = (!small)
                    .then(|| self.controls.get(&e.class).and_then(|c| c.part("labelleft")).and_then(|p| self.part_attr(e, p, "fontPathName")).map(|f| f.to_lowercase()))
                    .flatten()
                    .or_else(|| small.then(|| SMALL_FONT.to_string()))
                    .and_then(|f| self.fonts.get(&f))
                    .unwrap_or(f);
                // disabled-gated the same way as the ordinary value draw below (0x4C606B
                // `call 0x4C7E40`, `FEStrings` 299 "Н/Д" at 0x4C60BC) — none of the fourteen
                // shipped `nolabel=1` sliders are ever disabled in this port yet, so this had
                // no live case to miss until the ordinary arm's own gap (below) was found.
                let shown = if state == "disabled" { strings.get(299).unwrap_or_default() } else { v.as_str() };
                self.text_in(out, aspect, cf, shown, x + 5.0, y + 2.0, (y, d.h), 0.0, 0, white);
                return ComboTail::Full;
            }
            if self.attr_num(e, "nolabel") == Some(4.0) && gscw >= 1.0 {
                let bw = self.attr_num(e, "width").unwrap_or(0.0) as f32;
                let bh = self.attr_num(e, "height").unwrap_or(0.0) as f32;
                let (bx, black) = (x + bw, tint([0, 0, 0, 0xff]));
                out.push(self.quad(aspect, bx, y, gscw, bh, tint([0x44, 0x44, 0x44, 0xa0])));
                out.push(self.quad(aspect, bx, y, gscw, 1.0, black));
                out.push(self.quad(aspect, bx, y + bh - 1.0, gscw, 1.0, black));
                out.push(self.quad(aspect, bx, y, 1.0, bh, black));
                out.push(self.quad(aspect, bx + gscw - 1.0, y, 1.0, bh, black));
                let shown = match state == "disabled" {
                    true => strings.get(299).unwrap_or_default().to_string(),
                    false => v.clone(),
                };
                self.text_in(out, aspect, f, &shown, bx + (gscw / 2.0).trunc(), y + 2.0, (y, bh), 0.0, 1, tint([0xff, 0xff, 0xff, 0xaa]));
                // **Then a depth mask over the slider's own box** (read 2026-09-27): 0x4DAA10
                // (0x4C5C39); a fill one pixel inside the `backrect` (`x + 1, y + 1, w − 2, h − 2`,
                // 0x4C5C3E…0x4C5C93) as the stencil, in 0x4D87F0(0xFFBC0000, fade) — or
                // 0x4D87F0(0x30FF0000, fade) when disabled (0x4C599C), 0x4D87C0(fade) amber when
                // hovered or focused (0x4C59AD…0x4C59C2); 0x4DAAC0 (0x4C5C9B); the **same string
                // again, black** (0x4D87F0(0x4D87E0(fade), 0x30 disabled / 0xFF), 0x4C59E0…0x4C59F5)
                // at the same centre in the special box (0x4C5CA2…0x4C5D2E); 0x4DAB00 (0x4C5D36). So
                // the black copy shows only where the string reaches back into the slider's box —
                // a string wider than `GraphicsSpecialCaseWidth` (172 / 208 shipped), which none of
                // the shipped values is. Read and not added: the box's own black outline just
                // before, 0x4D9200 at 0x4C5C31 — the port paints this family's box from the
                // template's parts, which the original's 0x4C5810 never reaches (§4.35).
                // ISS4-COMBO: that outline is drawn now — 0x4D9200(x, y, backrect.width +
                // [+0x1DC], backrect.height, 0x4D87E0(fade)) at 0x4C5BE0…0x4C5C31, black at the
                // full fade (no disabled alpha here), the same frame the other arm's tail draws.
                self.outline(out, aspect, FeRect::new(x, y, bw, bh), tint([0, 0, 0, 0xff]));
                let mask = super::super::fe_depth::mask_begin();
                let disabled = state == "disabled";
                let fill = if disabled {
                    [0xff, 0, 0, 0x30]
                } else if hovered == Some(i) || self.open_combo == Some(i) {
                    [0xff, 0xbb, 0, 0xff]
                } else {
                    [0xbc, 0, 0, 0xff]
                };
                let stencil = out.len();
                out.push(self.quad(aspect, x + 1.0, y + 1.0, bw - 2.0, bh - 2.0, tint(fill)));
                super::super::fe_depth::apply(&mut out[stencil..], mask.stencil);
                let inside = out.len();
                self.text_in(out, aspect, f, &shown, bx + (gscw / 2.0).trunc(), y + 2.0, (y, bh), 0.0, 1, tint([0, 0, 0, if disabled { 0x30 } else { 0xff }]));
                super::super::fe_depth::apply(&mut out[inside..], mask.inside);
                // the arrow comes after the mask (0x4C5DB4, past 0x4DAB00): the port drew it
                // above, so the mask's draws go in under it
                let masked: Vec<Sprite> = out.drain(stencil..).collect();
                out.splice(arrow_at..arrow_at, masked);
                return ComboTail::Glass;
            }
            // **`nolabel == 2` draws no value at all**: past the caption, 0x4C6198
            // `cmp eax, 2` / `je 0x4C623F` jumps over the value's 0x4DA350 straight to
            // the arrow. The seven shipped are `audioreal.lay`'s CD player (`CDPlayer.View`,
            // `.Options`, `.Title`), `GameCtrl.lay`'s `Controller.AllControllers`,
            // `deadzone.lay`'s `Controller.AllPads`, `PeerToPeerIP.lay`'s `Comms.IPList` and
            // `modem.lay`'s `Comms.PhoneList`; a closed one reads as its caption alone.
            // (history: `game-history.md` §22.4)
            // **The ordinary (`nolabel != 1/2/4`) value draw is disabled-gated too**, just
            // past the `nolabel == 2` skip: 0x4C61A1 `call 0x4C7E40` (isDisabled) runs before
            // 0x4C61B6 reads the cached value string — disabled takes 0x4C61F1 instead,
            // `FEStrings` **0x12B = 299** ("Н/Д") in the same place, through the same
            // 0x4DA350 call at 0x4C6237. The `nolabel == 4` arm already had this (§4.125);
            // `ID_LAPSSELECTOR`'s own `круги` row (`nolabel=0`) is the first to exercise the
            // ordinary one, disabled by `App::bind_laps_selector` on a point-to-point track.
            // (history: `game-history.md` §22.5)
            // the value's pen: `x + width − 12` (0x4C61DE…0x4C61E3) and **`y + 2`** — both arms add 2 to the top before the
            // call (`add ebp, 2` at 0x4C61C5 / 0x4C6202, stored as the `y` 0x4DA350 reads at 0x4C6237), as the glass arm
            // above does. (At the widget's top it would sit 2 px high.)
            if self.attr_num(e, "nolabel") != Some(2.0) {
                let shown = if state == "disabled" { strings.get(299).unwrap_or_default() } else { v.as_str() };
                self.text_in(out, aspect, f, shown, x + w - 12.0, y + 2.0, (y, d.h), 0.0, 2, black);
            }
        }
        ComboTail::Full
    }
}
