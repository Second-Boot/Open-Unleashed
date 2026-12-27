//! The text boxes, the lists and the panels.

use super::*;

impl LayoutScreen {
    // `FEGouraudBox::draw` **0x4C9F60…0x4CA095**. It is one gouraud-shaded quad whose
    // four corners are placed **independently**, and the port had been drawing an
    // axis-aligned rectangle — wrong for the 270-odd of the 576 shipped boxes that
    // carry a corner offset.
    //
    // The draw takes the widget's position (0x525360) and box, and its fade
    // (0x4C8840), then pushes four `(colour, x, y)` triples to the quad primitive
    // 0x4D98D0 — bottom-right first, then bottom-left, top-right, top-left:
    //
    // ```text
    //   UL = (x + ULoffX,     y + ULoffY)          colour cUL   [this+0x150/0x154]
    //   UR = (x + URoffX + w, y + URoffY)                 cUR   [this+0x158/0x15C]
    //   BL = (x + BLoffX,     y + BLoffy + h)             cBL   [this+0x160/0x164]
    //   BR = (x + BRoffX + w, y + BRoffY + h)             cBR   [this+0x168/0x16C]
    // ```
    //
    // — the eight offsets bound at 0x4C9E8A…0x4C9F1A, and the file really does spell
    // the third one `BLoffy` with a small `y` (the string at 0x5D865C). Each colour
    // goes through 0x4D87F0 first, which leaves it alone at a fade of 0xFF and
    // otherwise scales *its own alpha byte* by the fade — the same thing this port
    // does to every sprite after the fact.
    //
    // Drawn as the primitive's two per-corner triangles (`gouraud`); this port stepped it
    // into a 16 × 16 grid of flat cells until 2026-09-24.
    pub(in crate::layout) fn draw_gouraud_box(&self, d: WidgetDraw<'_>, out: &mut Vec<Sprite>) {
        let WidgetDraw { e, x, y, w, h, aspect, .. } = d;
        let c = |k: &str| e.color(k).map(tint).unwrap_or([0.0, 0.0, 0.0, 0.0]);
        let (ul, ur, bl, br) = (c("cUL"), c("cUR"), c("cBL"), c("cBR"));
        let off = |k: &str| e.int(k).unwrap_or(0) as f32;
        let corner = [
            [x + off("ULoffX"), y + off("ULoffY")],
            [x + off("URoffX") + w, y + off("URoffY")],
            [x + off("BLoffX"), y + off("BLoffy") + h],
            [x + off("BRoffX") + w, y + off("BRoffY") + h],
        ];
        self.gouraud(out, aspect, corner, [ul, ur, bl, br]);
    }

    // `FEGlintyRectangle`'s constructor (0x522530) reads **`width`, `height`, `col` and
    // `animate`** — not `size` and `color`, which is why one of these draws nothing when
    // it is read like a plain rectangle. It hands them to 0x51FDA0 in that order, and
    // the draw (0x51FDE0) passes the widget's own position and that width and height to
    // **0x4D9200, which is an outline**: four calls to the one-bar primitive 0x4D9280
    // with a thickness of `1.0f` — top, bottom, left and right. So this is a one-pixel
    // frame, which is what makes it a frame around each bar of `repair.lay` (92×8 over
    // a 90×6 bar) and around the whole list (261×163 over the panel), rather than a
    // fill that would bury them.
    //
    // The outline is **verified** against the code: `FEGlintyRectangle::draw` 0x51FDE0
    // blends `col` with the fade (0x4D87F0) and hands the widget's position and that
    // width and height to **0x4D9200**, which is four calls to the one-bar primitive
    // 0x4D9280 — `(x, y, w, 1)`, `(x, y + h − 1, w, 1)`, `(x, y, 1, h)` and
    // `(x + w − 1, y, 1, h)`, the inset coming from the 1.0f at [0x5B24A8]. That is
    // this arm, bar for bar.
    //
    // Not drawn: the flourish. Its **timing** is settled — 0x51FE65…0x51FEDA: when it
    // is not running and `now − [this+0x14] > [this+0x18]` it starts, runs for
    // `rand()%32 + 64` ticks, then waits `rand()%256 + 256` before the next. `animate`
    // picks which of four to play and **5 means a fresh random one of the four each
    // time** (0x51FE8E) — which is what 93 of the 181 shipped ones carry. The four
    // flourishes' own shapes were not traced, so they are left out rather than guessed
    // at, exactly as the `NFS5.CarLogo` glint is.
    //
    // One more thing the draw does that this port does not: 0x51FDE9 returns before
    // **anything** when 0x4E35E0 answers true — `[0x6197AA] == 0`, a global that also
    // gates the glinty line (0x51FAA9) and the bar primitives. With it clear the whole
    // widget disappears, outline and all.
    pub(in crate::layout) fn draw_glinty_rectangle(&self, d: WidgetDraw<'_>, out: &mut Vec<Sprite>) {
        let WidgetDraw { i, e, x, y, aspect, .. } = d;
        // exactly the three keys the ctor reads, and no fallback: `col`, `width` and
        // `height`. All 181 shipped ones carry those three and **none** carries
        // `color` or `size`, so a fallback could only ever disagree with the class.
        let Some(c) = e.color("col") else { return };
        let gw = e.int("width").map(|v| v as f32).unwrap_or(0.0).max(1.0);
        let gh = e.int("height").map(|v| v as f32).unwrap_or(0.0).max(1.0);
        let (c, t) = (tint(c), 1.0);
        out.push(self.quad(aspect, x, y, gw, t, c));
        out.push(self.quad(aspect, x, y + gh - t, gw, t, c));
        out.push(self.quad(aspect, x, y, t, gh, c));
        out.push(self.quad(aspect, x + gw - t, y, t, gh, c));
        // and the flourish that runs round that outline (§4.27). `animate` is 0 for
        // "none" (0x51FE31), 1…4 for which corner, and **5 for a fresh `rand() % 4 + 1`
        // every run** (0x51FE8E) — 93 of the 181 ask for 5. The draw is the shared C `rand()`
        // (0x5A17C9, `glints::crt_rand`) in [`glints::Flourish::step`]: `rand() % 4 + 1` at the start
        // of each run, after `rand() % 32 + 64` for its duration (0x51FE6C), as 0x51FE71…0x51FE9F
        // read to the instruction. (The earlier widget-index spread is gone.)
        // A run may start only with the fade at 0 (0x522622…0x52262C); the object is built by
        // the bind, at the screen's open.
        let fade_zero = self.widget_progress() * 255 / TRANS_FULL == 0;
        match self.attr_num(e, "animate").unwrap_or(0.0) as i32 {
            v @ 1..=5 => self.glinty_flourish(GlintySpot { i, x, y, w: gw as i32, h: gh as i32 }, Some(0), &|_| fade_zero, v, out, aspect),
            _ => {}
        }
    }

    // A panel draws **only** the layout its `filename` names, in the panel's own place.
    // Its slot-4 0x4CEBC0 — the same slot that is `FeListBox`'s combined tick-and-draw
    // 0x4C5460…0x4C691B — returns at once when `[panel+0x14C]` is null and otherwise
    // ticks the loaded screen, runs its draw and unloads it once it is down
    // (0x4E0E10 → `[panel+0x70]` = 0x4CEB00). It never reaches the base part draw, so
    // the `area` RECT of `Panel.ctr` is not painted — which the files agree with:
    // 22 of the 24 shipped panels carry the template's own `color.value=0x8000ff00`
    // unchanged, a half-transparent green that is nowhere on screen in the game.
    pub(in crate::layout) fn draw_panel(&self, d: WidgetDraw<'_>, out: &mut Vec<Sprite>, blank: &mut Vec<(String, String)>) -> bool {
        let WidgetDraw { i, .. } = d;
        // a closed panel — a tab not selected, or one the screen hid (0x4CEC50) after it was
        // loaded — draws nothing and is not a gap
        if self.closed.contains(&i) {
            return true;
        }
        let Some(g) = self.groups.get(&i) else { return false };
        out.extend(self.embedded(g, d, blank));
        false
    }

    // `NFS5.3DCAR`'s car is an offscreen view the size of the screen, not a sprite:
    // where the car sits in that view comes from the camera, not from the widget's
    // rectangle. It is drawn **here**, in the widget's own place in the section order,
    // which is where the original draws it — the class has no special pass.
    //
    // It used to be appended after the whole screen instead, because on
    // `carcompare.lay` the two `DarkOval.fsh` pictures (sections 89 and 90) would
    // otherwise cover the two cars (sections 64 and 65). They do not: the later
    // section is painted **first** (§4.67), so the ovals go under the cars. That
    // reading was an artefact of the inverted draw order.
    pub(in crate::layout) fn draw_3d_car(&self, d: WidgetDraw<'_>, out: &mut Vec<Sprite>) {
        let WidgetDraw { i, talpha, aspect, .. } = d;
        if let Some(&tex) = self.car_views.get(&i) {
            let design = DESIGN.0 / DESIGN.1;
            let (fw, x0) = if aspect > design { (design / aspect, (1.0 - design / aspect) * 0.5) } else { (1.0, 0.0) };
            out.push(Sprite { texture: tex, pos: [x0, 0.0], size: [fw * aspect, 1.0], uv_min: [0.0, 0.0], uv_max: [1.0, 1.0], color: [1.0, 1.0, 1.0, talpha], rotation: 0.0, pivot: [0.5, 0.5], tri: None, corner_colors: None, depth: None });
        }
    }

    // `deadzone.lay`'s eight axis bars. The class draws through its own slot 15
    // (0x51B5F0) and **that draw returns before it paints anything when no analogue
    // controller is enumerated**: 0x51B606 calls 0x51F2B0, which walks the device list
    // (0x532E10), and `je 0x51BB08` leaves — so with no pad, drawing nothing here is the
    // original's own behaviour rather than a gap, and this method says so by returning
    // `true`. With a pad, `deadzone_bars` draws what `RE/notes/controls.md` §4.17 reads —
    // the two gradient bands through 0x521CB0 and the bars over them — off the devices
    // the port enumerates (`AUDIT.md` §F row 10). *(This block said "this port has no pad
    // enumeration behind the front end … read and not ported" until 2026-09-21, directly
    // above the call that draws them.)*
    //
    // Its own `area` RECT is the `0x8000ff00` placeholder, and it paints none of its
    // template anyway (slot 15 never chains to the base part walk at 0x520E50). The
    // dark track that is visible on the screen is a separate `NFS5.Rectangle` of
    // `0x66000000` that the layout puts over the same 300x9 box in the next section.
    pub(in crate::layout) fn draw_deadzone(&self, d: WidgetDraw<'_>, out: &mut Vec<Sprite>) -> bool {
        let WidgetDraw { e, x, y, w, h, aspect, .. } = d;
        self.deadzone_bars(out, aspect, e, x, y, w, h, tint);
        // with no analogue device the draw returns before painting anything
        // (0x51B60D), which is not a gap
        !self.any_analogue()
    }

    // The text boxes: `InputBox.ctr`'s `state.normal` is `unselbkgd` — a
    // `data.width`×14 rect filled `0xFFBC0000`, the same dark red `ControllerSetup.ctr`
    // gives its rows as `regcolor` — four one-pixel black `bgoutline` rects, and
    // `untext`, whose text is the widget's accessor. The chat boxes are built the same
    // way. Their `state.focused` swaps in `selbkgd`/`hitext` and a `cursor`: focus is the
    // flag of `RE/notes/controls.md` §4.109, and the caret is drawn near the end of this
    // method (§4.155). *(This said "which this port has no focus or caret for" until
    // 2026-09-21.)*
    pub(in crate::layout) fn draw_text_boxes(&self, d: WidgetDraw<'_>, out: &mut Vec<Sprite>) {
        let WidgetDraw { i, e, x, y, w, h, talpha, aspect, strings: _, selected, hovered, accessor } = d;
        let state = self.state_for(e, i, selected, hovered);
        for (px, py, pw, ph, c) in self.rect_parts_in(e, state) {
            out.push(self.quad(aspect, x + px, y + py, pw.max(1.0), ph.max(1.0), tint(c)));
        }
        // **`NFS5.CHATDISPLAYBOX` is a list.** Its bind 0x4C2B60 takes the font
        // `Univers8b` into `[this+0x140]`, `data.spacing` into `[+0x144]` and
        // **`data.height / data.spacing`** into `[+0x148]` (0x4C2BD7's `idiv`) — the
        // number of rows that fit — and the draw 0x4C2F50 walks them:
        //
        // ```text
        // 0x4C2FCC  first = [this+0x150]->slot10()        ; the accessor's index
        // 0x4C2FEC  for i = first .. first + [+0x148]:
        // 0x4C3000    y = (i - first) * [+0x144] + box.top + 2
        // 0x4C303A    x = box.left + 1 + 3.0               ; [0x5B2600]
        // 0x4C304F    0x4DA350(font, x, y, 0, 0x4D87E0(fade), row, 1.0, 1.0)
        // ```
        //
        // so the rows are **black** at the widget's fade, `spacing` apart. They are the
        // chat's lines, `[0x65B6A8]` (0x4C2FD1), which `set_chat_lines` puts here — not
        // `Comms.PlayerList`, which the box only asks for names. §4.131, §4.151.
        if self.classes[i] == WidgetClass::ChatDisplayBox
            && let Some(cf) = self.fonts.get("univers8b.ffn").or_else(|| self.font_for(e))
            && let Some((rows, cur)) = self.lists.get(&i)
        {
            let spacing = self.attr_num(e, "spacing").unwrap_or(14.0) as f32;
            let fit = if spacing > 0.0 { (self.attr_num(e, "height").unwrap_or(0.0) as f32 / spacing) as usize } else { 0 };
            let first = cur.unwrap_or(0);
            for (k, row) in rows.iter().skip(first).take(fit).enumerate() {
                if let ListRow::Text(t) = row {
                    self.text(out, aspect, cf, t, x + 4.0, y + 2.0 + k as f32 * spacing, 0.0, 0, [0.0, 0.0, 0.0, talpha]);
                }
            }
            // **And its scrollbar, ported 2026-09-21 (§4.131).** 0x4C2F91 asks the
            // accessor — the box's own `SliderBar` range, `0 … max(0, rows − fit)` — for
            // its count and 0x4C2F94's `cmp eax, 1 ; jle` skips the bar unless that is
            // **more than one**, i.e. unless the lines overflow the box *(corrected
            // 2026-09-25: this tested the row count itself)*; 0x4C2FA6 then calls 0x4DB530
            // with `x = y = 0` (both `xor`ed at 0x4C2F8B and 0x4C2F8D), so the
            // sub-object's rectangles are already absolute.
            //
            // Those rectangles come from the same layout the combo's do: the chat box
            // builds the sub-object at 0x4C2C85 through **0x4DADB0**, which installs
            // `FeListScrollBar`'s vtable 0x5B6A64 and calls **0x4DAF10** at 0x4DADF9 —
            // the constructor §4.75 reads out, with its own literals 13 (the arrow) and
            // 16 (the width). 0x4C2C74 takes that 16 off the list's width through
            // 0x4DB030 (`edi -= eax` at 0x4C2C79), so the bar owns the rightmost
            // sixteen pixels of the box over its whole height — exactly the combo's
            // arrangement, which is why `combo_scrollbar` serves both.
            let count = rows.len().saturating_sub(fit) + 1;
            if count > 1 {
                self.combo_scrollbar(out, aspect, i, x + w - LIST_SCROLLBAR_W, y, h, count, first, &tint);
            }
        }
        // The three input boxes share one class — `NFS5.INPUTBOX`,
        // `NFS5.CHATINPUTBOX` and `NFS5.CHARVECTACCESSORINPUTBOX` all write vtable
        // 0x5B60AC — and its draw **0x4CC950** puts a drop shadow at (4, 4) over the
        // box (0x4CCA6F…0x4CCAA2) unless `data.noshadow` is set, which the bind reads
        // into `[this+0x155]` (0x4CC4DD) and leaves **0** by default. Of the eight
        // shipped ones three carry `noshadow=0`, three leave it absent and two — the
        // `NFS5.CHARVECTACCESSORINPUTBOX`es — carry 1, so six get it.
        //
        // The caret of 0x4CC9D7 **is** drawn, below: it blinks on
        // `TIMER_getTicks() & 0x3F < 0x20` and only while the box has focus
        // (0x4C7DD0, flag 0x40), and this port has both — the front end's clock and
        // §4.109's focus flag. *(This comment said "this port has neither" until
        // 2026-09-21, ninety lines above the code that draws it.)*
        // `NFS5.CHATDISPLAYBOX` is a different class (vtable 0x5B5A58, draw
        // 0x4C2F50) and has no shadow.
        // **`NFS5.CHATINPUTBOX` is not one of them.** It writes vtable 0x5B5AC8 and
        // has a draw of its own, **0x4C33C0**, whose whole tail is one test: focused
        // (0x4C7DD0) **or** pressed (0x4C7C90 and 0x5299C0) gets §4.21's bevel over
        // the box with a thickness of 3 (0x4C34F8), and anything else gets nothing —
        // no shadow and no highlight. This port has no focus in the front end, so
        // only the pressed half of that test is here.
        if self.classes[i] == WidgetClass::ChatInputBox {
            // 0x4C34A0…0x4C34F8: **focused or pressed** takes the bevel, and nothing
            // else takes anything. Focus is a runtime flag now (§4.109), so the
            // first half of that test is drawn as well.
            if state == "focused" || self.pressed_on(i, hovered) {
                self.bevel(out, aspect, FeRect::new(x, y, w, h), 3.0);
            }
        } else if matches!(e.class.as_str(), "NFS5.INPUTBOX" | "NFS5.CHARVECTACCESSORINPUTBOX") {
            // and 0x4CC950's own tail is a three-way. A box that is **pressed** —
            // hovered (`[this+0x10C] & 4` — bit 2, §4.109 — 0x4C7C90) with a button down
            // (`[0x69CAE8]`, 0x5299C0, which the pump sets at 0x5297E3) — takes the
            // bevel at 0x4CCAF5 and returns. Otherwise it puts down the drop shadow
            // unless `data.noshadow` (0x4CCA57) and then, **always**, the inset
            // highlight 0x521810 at 0x4CCAE3.
            if self.pressed_on(i, hovered) {
                self.bevel(out, aspect, FeRect::new(x, y, w, h), 3.0);
            } else {
                if self.attr_num(e, "noshadow").unwrap_or(0.0) == 0.0 {
                    self.drop_shadow(out, aspect, FeRect::new(x, y, w, h), 4.0, 4.0);
                }
                self.glass(out, aspect, FeRect::new(x, y, w, h), &tint);
            }
        }
        // `NFS5.CONTROLLERSETUP`'s own draw, **0x51C670**, ends like the buttons':
        // the bevel 0x521050 over the widget's box with a thickness of 3 (0x51CB16),
        // ungated but for the two visibility tests at 0x51CACE and 0x51CAD9. Its box
        // comes from 0x4C8670 at 0x51C9B0 and its position from the `pos + offset`
        // pair of 0x51C6B3. Eighteen widgets, and the only class in this arm that is
        // registered at all — the text boxes are their template and nothing more.
        // — and, when it is *not* pressed, the inset highlight 0x521810 over the
        // same box (0x51CB64, the arm 0x51CACE and 0x51CAD9 jump to). §4.75.
        // The gate is **focused or pressed**, and not disabled — 0x51CABC asks
        // 0x4C7DD0 first and only falls to 0x4C7CB0 when that says no (0x51CAC5),
        // and 0x51CAD2 sends a disabled row to the highlight arm too. §4.117.
        if self.classes[i] == WidgetClass::ControllerSetup {
            // the text and the arc come first (0x51C9A9…0x51CAB2), the box over them
            self.controller_setup_row(d, state, out);
            let lit = (state == "focused" || self.pressed_on(i, hovered)) && state != "disabled";
            if lit {
                self.bevel(out, aspect, FeRect::new(x, y, w, h), 3.0);
            } else {
                self.glass(out, aspect, FeRect::new(x, y, w, h), &tint);
            }
            // and 0x51C670 returns there: no caret, which is the input boxes' (0x4CC9D7)
            return;
        }
        // `NFS5.CHATDISPLAYBOX`'s draw 0x4C2F50 is the chat's rows and its scrollbar, above, and
        // nothing else — its `data.accessor` (`Comms.PlayerList`) only names players. (history: `game-history.md` §22.7)
        if self.classes[i] == WidgetClass::ChatDisplayBox {
            return;
        }
        let Some(f) = self.font_for(e) else { return };
        // an unanswered accessor is an empty box, not a missing one — the caret still
        // blinks in it, which is what a name field waiting to be typed into looks like
        let v = match self.edited(i) {
            Some(t) => t.to_string(),
            None => e.get("accessor").filter(|a| !a.is_empty()).and_then(accessor).unwrap_or_default(),
        };
        // **`data.showstars` masks the value.** The bind reads the attribute's int
        // into `[this+0x154]` (0x4CC4C1, default 0 at 0x4CC495) and the draw, when it
        // is set, walks the accessor's string `[[this+0x144]+0x3C]` and writes
        // **0x2A**, `'*'`, once per character into its own buffer
        // (0x4CC880…0x4CC8B5). One of the eight shipped boxes carries it:
        // `accountlogin.lay`'s `COMMS.PASSWORD`. §4.88.
        let v = if self.attr_num(e, "showstars").unwrap_or(0.0) != 0.0 {
            "*".repeat(v.chars().count())
        } else {
            v
        };
        // `[state.normal]` draws `untext`, white; `[state.focused]` draws `hitext`,
        // `0xFF000000` — black over the amber `selbkgd`
        let ink = match self.controls.get(&e.class).and_then(|c| c.part(if state == "focused" { "hitext" } else { "untext" })).and_then(|p| p.value("foreColor")).and_then(parse_color) {
            Some(c) => tint(c),
            None => [1.0, 1.0, 1.0, 1.0],
        };
        // **The text is the template's own `untext` / `hitext` part, placed by the template**
        // (COVERAGE 14.93: the running original centres `Comms.IP`'s text in the box).
        // 0x4CC950 draws nothing of the text itself — its first call 0x4C8260 draws the state's
        // parts, and `[state.normal]` lists `untext`, `[state.focused]` `hitext` (both TEXT parts
        // with the string `%hitext.text%`, the accessor's value, in univers8b.ffn). Their `pos` is
        // `(data.width - <part>.size.width)/2,2` in `InputBox.ctr` and `CharVectInputBox.ctr`
        // (centred, two pixels down) and `4,2` in `ChatInputBox.ctr` (left, two down); the part's
        // own `size.width` is the width of the string it shows. None of the eight shipped boxes
        // carries an `align` (this arm used to read one, default 0 = left at the box's top edge).
        let text_name = if state == "focused" { "hitext" } else { "untext" };
        let tw = f.place(&v).1;
        let (tx, ty) = self
            .controls
            .get(&e.class)
            .and_then(|c| c.part(text_name))
            .and_then(|p| p.value("pos"))
            .and_then(|expr| {
                nfs_formats::ctr::eval_pair(expr, &|n: &str| match n {
                    "hitext.size.width" | "untext.size.width" => nfs_formats::ctr::Macro::Text((tw as i32).to_string()),
                    _ => self.reference(e, n, 0),
                })
            })
            .map_or((0.0, 0.0), |(a, b)| (a as f32, b as f32));
        self.text(out, aspect, f, &v, x + tx, y + ty, 0.0, 0, ink);
        // The caret, 0x4CC9D7: while the box has focus (0x4C7DD0) and
        // `TIMER_getTicks() & 0x3F < 0x20` — half of a 64-tick period at the front
        // end's 128 Hz, so 1 Hz on, 1 Hz off — the draw calls the part the bind
        // resolved into `[this+0x14C]` (0x4CC50B, the part named **`cursor`**) at the
        // widget's own place. `InputBox.ctr` puts that part at
        // `((data.width - hitext.size.width)/2)+hitext.size.width+1, 3`, one pixel
        // wide and `data.height-6` tall, in `0xff000000`.
        //
        // **All three classes draw it, and two of them draw an underscore, not a
        // bar.** `NFS5.CHATINPUTBOX` has a draw of its own, 0x4C33C0, and its tail
        // 0x4C343D…0x4C3489 is the same block instruction for instruction — the same
        // `isFocused`, the same `and eax, 0x8000003F` / `cmp eax, 0x20`, the same
        // `[this+0x14C]` — because its bind 0x4C32D3 starts by calling the input
        // box's own 0x4CC430, which is where that field is resolved. So the part each
        // class names is whatever **its** `.ctr` calls `cursor`, and the three differ:
        //
        // | template | `cursor` | `pos` |
        // |---|---|---|
        // | `InputBox.ctr` | `RECT`, `1 x data.height-6`, `0xff000000` | `((data.width - hitext.size.width)/2)+hitext.size.width+1, 3` |
        // | `CharVectInputBox.ctr` | `TEXT` `_` in `univers8b.ffn`, `0xFF000000` | the same x, `2` |
        // | `ChatInputBox.ctr` | `TEXT` `_` in `univers8b.ffn`, `0xFF000000` | `4+hitext.size.width+1, 2` |
        //
        // and all three reduce to **one pixel past the right edge of the text**: each
        // template's `cursor.pos.x` is its own `hitext.pos.x` plus `hitext.size.width`
        // plus one (`hitext` is at `(data.width - hitext.size.width)/2` on the first
        // two and at `4` on the chat box). So the caret is placed off the string this
        // port has just drawn rather than off a formula, which keeps it against the
        // text whatever alignment the widget ends up with; everything else — the
        // shape, the colour, the size and the `y` — is read out of the part.
        if state == "focused" && (self.clock_ms * 128 / 1000) & 0x3F < 0x20 {
            let Some(p) = self.controls.get(&e.class).and_then(|c| c.part("cursor")).cloned() else { return };
            // `hitext.size.width` is the width of the string just drawn, not the
            // template's `"Text Here"` placeholder, so it is answered here; every
            // other name goes to the normal resolver.
            let at = |expr: &str| {
                nfs_formats::ctr::eval_pair(expr, &|n: &str| match n {
                    "hitext.size.width" => nfs_formats::ctr::Macro::Text((tw as i32).to_string()),
                    _ => self.reference(e, n, 0),
                })
            };
            // the caret sits one pixel past the end of the string drawn above (`left` is the
            // text's own x, `text` rounds it the same way)
            let left = (x + tx).round();
            let cx = left + tw + 1.0;
            let cy = y + p.value("pos").and_then(&at).map(|(_, b)| b as f32).unwrap_or(3.0);
            match p.kind() {
                nfs_formats::ctr::PartKind::Text => {
                    let cf = p.value("fontPathName").and_then(|n| self.fonts.get(&n.to_ascii_lowercase())).unwrap_or(f);
                    let ink = p.value("foreColor").and_then(parse_color).map(&tint).unwrap_or([0.0, 0.0, 0.0, 1.0]);
                    self.text(out, aspect, cf, p.value("text").unwrap_or("_"), cx, cy, 0.0, 0, ink);
                }
                _ => {
                    let (cw, ch) = p.value("size").and_then(&at).unwrap_or((1, 8));
                    let colour = p.value("color").and_then(parse_color).unwrap_or([0, 0, 0, 255]);
                    out.push(self.quad(aspect, cx, cy, (cw as f32).max(1.0), (ch as f32).max(1.0), tint(colour)));
                }
            }
        }
    }

    pub(in crate::layout) fn draw_list_box(&self, d: WidgetDraw<'_>, out: &mut Vec<Sprite>) {
        let WidgetDraw { i, e, x, y, aspect, .. } = d;
        // `FeListBox::draw` 0x4C64FE…0x4C691B with `ListBox.ctr`. The panel is the
        // template's `selectionbox` part — `pos=0,1`, `size=data.width,
        // data.selectionboxmaxheight` — filled with 0x10FFFFFF (0x4C6636). When the
        // rows are taller than it (0x4C53F3) a scrollbar appears and takes 16 px off
        // the rect's width (0x4C5421 with 0x4DB030). Rows are the accessor's own: 14 px each
        // (0x4BC700), the string at (+3, +2) over a bar of the row's colour
        // (0x4BC350). The row loop's own test is at its foot (§4.49), so the row that
        // crosses the bottom edge is drawn — and cut there by the depth mask below.
        let Some((rows, current)) = self.lists.get(&i) else { return };
        let Some(f) = self.font_for(e) else { return };
        let max_h = self.attr_num(e, "selectionboxmaxheight").unwrap_or(0.0) as f32;
        let full: f32 = rows.iter().map(|r| r.height()).sum();
        // **The panel is the `selectionbox` part's own rect and keeps its full
        // height.** `refreshRows` 0x4C53A0 clamps `[this+0x1C4]`, which is the height
        // of the *rows*, and the only geometry it ever changes is the rect's **width**
        // — 0x4C542D / 0x4C544A call 0x4E2BF0, which reads the old size pair and
        // replaces the width alone. So a short list still paints the whole box. (An
        // earlier reading of §4.16 clamped the panel too; that was wrong.)
        let scrolls = full >= max_h;
        let width = self.attr_num(e, "width").unwrap_or(0.0) as f32;
        let panel_h = max_h;
        let mut panel_w = width;
        if scrolls {
            panel_w -= LIST_SCROLLBAR_W;
        }
        let (px, py) = match self.controls.get(&e.class).and_then(|c| c.part("selectionbox")).and_then(|p| p.value("pos")) {
            Some(v) => self.ev_pair(e, v, 0).map(|(a, b)| (x + a as f32, y + b as f32)).unwrap_or((x, y)),
            None => (x, y),
        };
        // 0x4C6617…0x4C667B: `0x4D9280(x, y, width + 16 when it scrolls, height,
        // 0x10FFFFFF)` — the 16 the rect gave up is taken back for the fill, so the
        // bar spans the whole widget and the scrollbar is drawn over its right edge.
        //
        // **And that fill is a depth mask's stencil** (read 2026-09-27): 0x4DAA10 (0x4C6516)
        // before it, then `THRASH_setstate(0x24, 0)` (0x4C6683) — the alpha test **off** for the
        // flush 0x4DAAC0 (0x4C668D) does, so the 16-alpha fill writes depth over its whole rect —
        // then `THRASH_setstate(0x24, 1)` (0x4C6696): the rows, and the scrollbar (0x4DB530 at
        // 0x4C693D), are drawn `GREATEREQUAL` with the test at 1 until 0x4DAB00 (0x4C6942). **So the
        // row that overhangs the box is cut at its bottom edge** — by the mask, not by the loop,
        // which has no test of its own (§4.49). And the reference stays 1 for the rest of the
        // frame (`fe_depth`).
        let mask = super::super::fe_depth::mask_begin();
        let stencil = out.len();
        out.push(self.quad(aspect, px, py, width, panel_h, [1.0, 1.0, 1.0, 16.0 / 255.0]));
        super::super::fe_depth::apply(&mut out[stencil..], nfs_renderer::SpriteDepth { alpha_test: None, ..mask.stencil });
        super::super::fe_depth::set_alpha_test(Some(1));
        let inside_from = out.len();
        let inside = nfs_renderer::SpriteDepth { alpha_test: Some(1), ..mask.inside };
        // The scrollbar the list grows when it clamps is `FeComboBox`'s own `FeListScrollBar` `[this+0x1B8]` (0x4C516A
        // builds it with 0x4DADB0), painted by 0x4DB530 at 0x4C693D — the combo drop-down's and the chat box's bar
        // (`combo_scrollbar`): a trough of 0x80FEDD81 with §4.21's bevel, the `WeeIcons.fsh` arrows by tag and the
        // pale blue-over-cream knob. *(Until ISS26-SCROLL-TRACK, 2026-12-16, this read `VerticalSlider.ctr`'s amber
        // `0xffffbb00` track and 15-pixel white knob; no shipped layout names that class, and the original's list
        // shows the pale trough.)* It lives in the sixteen pixels the panel gave up: 0x4C5421 takes exactly 0x4DB030's
        // **16** off the selection box's width and leaves its x alone, so the strip freed is the one to its right
        // (`list_scroll_geom`; position trace `RE/notes/game-history.md` §33.4).
        // The draw order is the original's: the row loop (0x4C670B...0x4C6917, its foot test at
        // 0x4C6915), then the scrollbar `0x4DB530` at 0x4C693D - it covers the rows in its strip.
        // `textcolor` is black and the two highlights amber and dark red, all three
        // straight out of `ListBox.ctr`; a highlighted row's own text turns white
        // (0x4C67A6 → 0x4D87D0).
        let text_c = self.attr(e, "textcolor").and_then(parse_color).map(|c| [c[0], c[1], c[2], 255]).unwrap_or([0, 0, 0, 255]);
        let sel_c = self.attr(e, "highlightcolorselected").and_then(parse_color).map(|c| [c[0], c[1], c[2], 255]).unwrap_or([0xBC, 0, 0, 255]);
        let hov_c = self.attr(e, "highlightcolorhover").and_then(parse_color).map(|c| [c[0], c[1], c[2], 255]);
        // The hovered row. `FeListBox`'s slot 8 — its mouse-move handler, 0x4C6F60 —
        // box-tests the pointer (0x4E2970), then walks the rows accumulating each
        // one's height (`accessor->slot26`, 0x4C6FF6) and takes the **first** row whose
        // running bottom is past the pointer's y (0x4C7013), leaving it in
        // `[this+0x1A8]` with `[this+0x1A4]` as "there is one". The draw asks those two
        // *before* it asks about the selected row (0x4C674C jumps past 0x4C677C), so
        // **hover wins over selection**, and its bar is `data.highlightcolorhover`
        // with the row's text turned white (0x4C676A, 0x4C6772).
        //
        // The original measures from the widget's own box (0x4C8670); the port
        // measures from the selection box, one pixel below it.
        let hover_row = self.list_hover_row(i, rows, px, py, panel_w, panel_h);
        // The row loop starts at the scrollbar's own position — 0x4C66E8 takes
        // `[this+0x1BC]->slot10()` for its first row (§4.45)
        let first = self.scroll.get(&i).copied().unwrap_or(0).min(rows.len().saturating_sub(1));
        // **The loop does not stop at the edge.** Its test is at its *foot*, 0x4C6915:
        // a row is drawn, its height added, and only then is the running total compared
        // with `[this+0x1C4]` — so the row that crosses the bottom edge is drawn. The port
        // used to stop one row early. (history: `game-history.md` §22.8)
        let mut acc = 0.0f32;
        let mut ry = py;
        // `Parts.AllParts` overrides the row draw (0x515620, slot 15 of vtable
        // 0x5BA270) and its tail is the same two-arm one every button here has: a
        // row that is **pressed** — selected with a mouse button down, 0x51570D and
        // 0x515711 — takes §4.21's bevel (0x51572C), and every other row takes the
        // inset highlight 0x521810 (0x515746), over the row's own 13-pixel bar. This
        // port has no pressed row in a list, so only the second arm is here. §4.75.
        let parts_glass = e.get("accessor").is_some_and(|a| a.starts_with("Parts.AllParts"));
        // `FEAllPartsAccessor::drawRow` 0x515620 puts a **one-pixel, 14-tall black
        // rule** at the `ID_PRICEPOS` anchor on every row, before it looks at the
        // section at all: 0x515641 finds the widget by name through 0x4D63E0,
        // 0x51569B takes `0x4D87E0(fade)` — black — and 0x5156AC pushes 14.0 and
        // 1.0 into 0x4D9280. It is the column the price is written against. §4.124.
        let price_x = parts_glass.then(|| self.anchor_x("ID_PRICEPOS")).flatten();
        // Only kind 0 rows, the two **section** headers, take the 13 px dark red bar
        // (0x515620). A part is a plain row with a tree line at its left and a bar only when
        // hovered or selected, and a category heading is `drawPartsHeading`'s centred name
        // between two rules (below). Which header is a section header comes from 0x5152E0's walk
        // over the whole list (row 0 and the second section's row), never from the rows on
        // screen: the port used to count the headers it had drawn, so the bars came and went as
        // the list scrolled.
        let split = self.list_splits.get(&i).copied();
        for (n, row) in rows.iter().enumerate().skip(first) {
            if acc > panel_h {
                break;
            }
            acc += row.height();
            // a spare already in the basket comes greyed (its cells at `BASKETED_FADE`,
            // `grey_basketed`), and 0x515ABE then skips its bar even under the pointer (0x515B6A)
            let greyed = parts_glass && matches!(row, ListRow::Columns(cells) if cells.iter().any(|c| c.fade == super::super::BASKETED_FADE));
            let (bar, fg) = match (hover_row == Some(n) && !greyed, *current == Some(n)) {
                (true, _) if hov_c.is_some() => (hov_c, [1.0, 1.0, 1.0, 1.0]),
                (_, true) => (Some(sel_c), [1.0, 1.0, 1.0, 1.0]),
                _ => (None, tint(text_c)),
            };
            match row {
                ListRow::Text(t) => {
                    if let Some(c) = bar {
                        out.push(self.quad(aspect, px, ry, panel_w, LIST_ROW_H, tint(c)));
                    }
                    if parts_glass {
                        if bar.is_none() {
                            out.push(self.quad(aspect, px, ry, panel_w, 13.0, tint([0xBC, 0, 0, 0xFF])));
                        }
                        self.glass(out, aspect, FeRect::new(px, ry, panel_w, 13.0), &tint);
                    }
                    self.text_row(out, aspect, f, t, px + 3.0, ry + 2.0, (ry, if parts_glass { 13.0 } else { LIST_ROW_H }), 0.0, 0, fg);
                }
                // a columned row draws no bar of its own — `Track.Records` reduces the
                // colour it is handed to its alpha alone (0x4FB328) and places each
                // column at another widget's x, at the row's own y (no +2)
                ListRow::Columns(cells) | ListRow::Racer(cells, _) => {
                    if parts_glass {
                        // a part's tree line, in the row's fade (0x515A72...0x515AB0), 7 in from the
                        // row's x: 0x515620 keeps `x + 7.0` (0x51567F...0x515697, the 7.0 at
                        // 0x5B3090; `ebp` at 0x515A6E) for a 1 x 14 line (0x515A85) and an 8 x 1
                        // tick at y + 7 (0x515AB0)
                        let black = [0.0, 0.0, 0.0, 1.0];
                        let tx = px + PARTS_TREE_X;
                        out.push(self.quad(aspect, tx, ry, 1.0, 14.0, black));
                        out.push(self.quad(aspect, tx, ry + 7.0, 8.0, 1.0, black));
                        // and its bar only in the colour the caller hands it, hovered or
                        // selected (0x515AE2, `[esp+0xcc]` from 0x4C672E...0x4C67A6), 13 tall
                        if let Some(c) = bar {
                            out.push(self.quad(aspect, px, ry, panel_w, 13.0, tint(c)));
                        }
                    } else if let Some(c) = bar {
                        out.push(self.quad(aspect, px, ry, panel_w, row.height(), tint(c)));
                    }
                    for cell in cells {
                        // a cell with no anchor of its own sits at the panel's left edge; a
                        // `Parts.AllParts` part's name sits past its tree line: 0x515AFA...0x515B15
                        // writes it at x + the list's inset (the 3.0 0x4C688F hands every row draw,
                        // the cell's `dx`) + 15.0 (0x5B243C)
                        let ax = if cell.anchor.is_empty() {
                            px + if parts_glass { PARTS_TEXT_X } else { 0.0 }
                        } else {
                            self.anchor_x(&cell.anchor).unwrap_or(px)
                        };
                        let align = cell.align.map_or(if cell.dx.is_sign_negative() { 2 } else { 0 }, i64::from);
                        // a hovered or selected part's text is the colour the list hands the row
                        // draw with its bar (`[esp+0xc8]`, white: 0x4C676A, 0x4C6772), which
                        // 0x515AE7 takes for both its strings
                        let mut c = if parts_glass && bar.is_some() { [0xFF, 0xFF, 0xFF, text_c[3]] } else { text_c };
                        if cell.fade != 0xFF {
                            c[3] = ((c[3] as u32 * cell.fade as u32) / 255) as u8;
                        }
                        self.text_row(out, aspect, f, &cell.text, ax + cell.dx, ry, (ry, row.height().min(LIST_ROW_H)), 0.0, align, tint(c));
                    }
                    // the car colour's swatch (0x4BC0C8…0x4BC116): 15 × 10 at the row's own y, a
                    // black one-pixel outline over it
                    if let ListRow::Racer(_, Some((anchor, dx, rgba))) = row {
                        let sx = self.anchor_x(anchor).unwrap_or(px) + dx;
                        let (sw, sh) = (15.0, 10.0);
                        out.push(self.quad(aspect, sx, ry, sw, sh, tint(*rgba)));
                        for (bx, by, bw, bh) in [(sx, ry, sw, 1.0), (sx, ry + sh - 1.0, sw, 1.0), (sx, ry, 1.0, sh), (sx + sw - 1.0, ry, 1.0, sh)] {
                            out.push(self.quad(aspect, bx, by, bw, bh, tint([0, 0, 0, 0xFF])));
                        }
                    }
                }
                // `drawPartsHeading` 0x518DE0: a black rule at the top and another 13
                // pixels down, with the name centred two pixels below the first — **unless**
                // this is `Parts.AllParts`'s own row draw (0x515620), which does not call
                // `drawPartsHeading` at all: its two section headers (`parts.lay` only) take
                // the same dark-red 0xBC0000 bar + bevel every other row of that accessor gets
                // (0x5156DE/0x5156FE/0x515746, the `parts_glass` arms above), plus a `+`/`−`
                // icon from `weeicons.fsh` at the row's left edge (0x5151D9…0x515214's cache,
                // 0x5157DE…0x51582B's pick — `parts_glyphs`'s own doc has the addresses) and
                // left-aligned text after it, not centred.
                //
                // The pick's second flag, traced 2026-09-29 (§4.124's own list closed): the row
                // draw is called from the base list box's row loop, 0x4C64FE, through the
                // accessor's own vtable slot 15 (`call dword ptr [eax+0x3C]` at 0x4C68F5) — a
                // thiscall of exactly 8 stack args (`0x515620` itself ends `ret 0x20`, 0x20 = 8
                // dwords, confirming the count). The **first**-pushed (= 8th, `[esp+0xCC]`) arg
                // is `ebx`, set at 0x4C672E (`xor ebx,ebx`, the default **0**) and overwritten
                // in exactly the two cases this port already tracks for a row's highlight bar:
                // selected-and-focused (0x4C674C `cmp edi,[esi+0x1A8]` + 0x4C6754 `[esi+0x1A4]`,
                // `ebx` <- a blended colour, 0x4C6770) or hovered (0x4C678E, the accessor's own
                // *vtable slot 10* hover-row query, `cmp eax,edi`; `ebx` <- `[esi+0x1EC]` ORed
                // with the fade). `0x515620` then only ever tests this value against zero
                // (0x5156D3 for the bar's own colour, 0x515703 for the bevel-vs-glass tail,
                // 0x5157DE…0x51580D for this glyph pick) — never its actual colour bits — so the
                // port's own `bar.is_some()` (computed above from the same two conditions,
                // `hover_row == Some(n)` with a `highlightcolorhover` and `*current == Some(n)`)
                // is exactly this flag: `pls1`/`min4` (closed/open) when neither holds, `pls2`/
                // `pls3` when either does.
                ListRow::Header(t, open) => {
                    if parts_glass && parts_section_header(n, split) {
                        out.push(self.quad(aspect, px, ry, panel_w, PART_HEADER_H, tint([0xBC, 0, 0, 0xFF])));
                        self.glass(out, aspect, FeRect::new(px, ry, panel_w, PART_HEADER_H), &tint);
                        let mut tx = px;
                        let pair = if bar.is_some() { 2 } else { 0 };
                        if let Some(idx) = self.parts_glyphs.map(|g| g[pair + if *open { 1 } else { 0 }])
                            && let Some(&(tex, sw, sh)) = self.shapes.get(&("weeicons.fsh".to_string(), idx))
                        {
                            let (pos, size) = self.place(aspect, px, ry, sw, sh);
                            out.push(Sprite { texture: tex, pos, size, uv_min: [0.0, 0.0], uv_max: [1.0, 1.0], color: [1.0, 1.0, 1.0, 1.0], rotation: 0.0, pivot: [0.5, 0.5], tri: None, corner_colors: None, depth: None });
                            tx += sw + 3.0;
                        }
                        self.text_in(out, aspect, f, t, tx, ry + 2.0, (ry, PART_HEADER_H), panel_w, 0, tint([0xFF, 0xFF, 0xFF, 0xFF]));
                    } else {
                        let black = [0.0, 0.0, 0.0, 1.0];
                        // `Parts.AllParts` has no heading rows of its own: a part row whose
                        // category differs from the previous row's (0x5159E4...0x515A03, the
                        // category is 0x518D60) draws the heading first, at the top of its own
                        // row. That is the tree line's 1 x 14 (0x515A1C), then 0x518DE0 across
                        // `w - 7` (0x515A2B...0x515A42), both at the kept `x + 7.0` (`ebp`, see the
                        // part row above); the part follows 13 lower (0x518EA0). The port lists the
                        // heading as a row of its own.
                        let (hx, hw) = if parts_glass {
                            out.push(self.quad(aspect, px + PARTS_TREE_X, ry, 1.0, 14.0, black));
                            (px + PARTS_TREE_X, panel_w - PARTS_TREE_X)
                        } else {
                            (px, panel_w)
                        };
                        out.push(self.quad(aspect, hx, ry, hw, 1.0, black));
                        out.push(self.quad(aspect, hx, ry + PART_HEADER_H, hw, 1.0, black));
                        // and over it 0x521400's bevel, `(x, y, w, 13.0, fade, 2)` (0x518E7F…); E53 centres the name inside it
                        let bevel = FeRect::new(hx, ry, hw, PART_HEADER_H);
                        self.text_in(out, aspect, f, t, hx, ry + 2.0, Self::bevel_cell(bevel, 2.0), hw, 1, tint(text_c));
                        self.bevel_heading(out, aspect, bevel, 2.0);
                    }
                }
                // the garage list's grouping heading (§4.144): the same two rules 13
                // apart, but drawn by the row painter itself — 0x4F5D67 puts a bar at
                // the row's y and 0x4F5D8D another at `y + [0x5B7734]` (13.0), with
                // `FEStrings[era or class]` between them at 0x4F5DB3
                // `FEColourAccessor`'s rows (0x4B9390): the bar, then the swatch or the
                // custom row's string — a list box hands the same 3.0 inset (0x4C688F)
                ListRow::Swatch(_) | ListRow::CustomColour(_) => {
                    if let Some(c) = bar {
                        out.push(self.quad(aspect, px, ry, panel_w, row.height(), tint(c)));
                    }
                    self.colour_row(out, aspect, f, row, px, ry, 3.0, &tint);
                }
                // a car accessor's row (no shipped list box holds one — every car accessor sits
                // in a `ComboBoxSlider` — but the row loop calls the same slot 15)
                ListRow::Car(c) => {
                    let paint = super::super::picker::CarRowPaint { r: FeRect::new(px, ry, panel_w, row.height()), text: fg, bar: bar.map(&tint) };
                    self.car_row(out, aspect, f, c, paint, &tint);
                }
                ListRow::GroupHeading(t) => {
                    let black = [0.0, 0.0, 0.0, 1.0];
                    out.push(self.quad(aspect, px, ry, panel_w, 1.0, black));
                    out.push(self.quad(aspect, px, ry + PART_HEADER_H, panel_w, 1.0, black));
                    // and 0x521400's bevel one pixel down, `(x, y + 1, w, 12.0, fade, 2)`
                    // (0x4F5DF1…0x4F5E0C); E53 centres the name inside it
                    let bevel = FeRect::new(px, ry + 1.0, panel_w, 12.0);
                    self.text_in(out, aspect, f, t, px, ry + 2.0, Self::bevel_cell(bevel, 2.0), panel_w, 1, tint(text_c));
                    self.bevel_heading(out, aspect, bevel, 2.0);
                }
            }
            if let Some(cx) = price_x {
                out.push(self.quad(aspect, cx, ry, 1.0, 14.0, tint([0, 0, 0, 0xFF])));
            }
            ry += row.height();
        }
        if scrolls && let Some((sx, sy, sh, positions, first)) = self.list_scroll_geom(i) {
            self.combo_scrollbar(out, aspect, i, sx, sy, sh, positions, first, &tint);
        }
        super::super::fe_depth::apply(&mut out[inside_from..], inside);
    }

    /// The hovered row of list `i` (`FeListBox`'s slot 8, 0x4C6F60; see [`Self::draw_list_box`]):
    /// the first row whose running bottom is past the pointer, the last one kept while the pointer
    /// is on the list's own scrollbar.
    pub(super) fn list_hover_row(&self, i: usize, rows: &[ListRow], px: f32, py: f32, panel_w: f32, panel_h: f32) -> Option<usize> {
        self.cursor.and_then(|(cx, cy)| {
            if !(cx >= px && cx < px + panel_w && cy >= py && cy < py + panel_h) {
                // off the list. 0x4C6F00 clears the row *unless* the pointer has
                // landed on this list's own scrollbar, so keep the last one then.
                return match (self.combo_scroll, self.combo_hover.get()) {
                    (Some((c, _, _)), Some((h, n))) if c == i && h == i => Some(n),
                    _ => {
                        self.combo_hover.set(None);
                        None
                    }
                };
            }
            let mut acc = py;
            let first = self.scroll.get(&i).copied().unwrap_or(0);
            let n = rows.iter().skip(first).position(|r| {
                acc += r.height();
                cy < acc
            }).map(|n| n + first);
            self.combo_hover.set(n.map(|n| (i, n)));
            n
        })
    }
}
