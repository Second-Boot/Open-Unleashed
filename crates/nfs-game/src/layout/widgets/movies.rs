//! The movies, the maps, the stencils and the credits.

use super::*;

impl LayoutScreen {
    // the tab strip this group embeds, drawn at the group's own place. Its `pos` is
    // 0,0 on all four screens that use one, so the strip lands in the screen's own
    // coordinates.
    pub(in crate::layout) fn draw_radio_group(&self, d: WidgetDraw<'_>, out: &mut Vec<Sprite>, blank: &mut Vec<(String, String)>) {
        let WidgetDraw { i, .. } = d;
        let Some(g) = self.groups.get(&i) else { return };
        out.extend(self.embedded(g, d, blank));
    }

    // `FETrackSmall2dSpline::draw` (0x4FCD80). The widget cycles through the events of
    // the tournament its accessor names: `update` (0x4FCB50) divides the **128 Hz ticks**
    // (`TIMER_getTicks` 0x53C2E0 minus `[+0xD6C]`, set to the same clock by the constructor
    // at 0x4FCA67 — 256 ticks = 2 s per event, not 256 ms) since the list was built by 256 for the index and restarts when that reaches the
    // count, and keeps a second counter for the fade — `m = elapsed % 256`, `m*8` while
    // `m < 0x20`, `0x7FF - m*8` while `m > 0xE0`, untouched in between, so it holds at
    // 0xF8 for the middle of each step (0x4FCB5D…0x4FCB91).
    //
    // Each step draws three things: the map, in amber (`0x4D87C0` is
    // `(alpha << 24) | 0xFFBB00`) at the fade's alpha; **one** marker, in white
    // (`0x4D87D0`, `0xFFFFFF`) at the widget's own alpha; and beside them the whole
    // event list, `"-"` at x=352 and the track's name at x=356, 15 pixels apart from
    // y=280, the current one amber and the rest white (0x4FCF20…0x4FCFE9). The map and
    // the marker take their positions from the `.fsh` entry, not from the `.lay`.
    pub(in crate::layout) fn draw_track_small_spline(&self, d: WidgetDraw<'_>, out: &mut Vec<Sprite>) {
        let WidgetDraw { i, e, talpha, aspect, .. } = d;
        let Some(evs) = self.track_maps.get(&i).filter(|e| !e.is_empty()) else { return };
        let (cur, ramp) = track_cycle(self.ticks(), evs.len());
        let ev = &evs[cur];
        let picture = |out: &mut Vec<Sprite>, art: Option<(TextureId, f32, f32, f32, f32)>, color: [f32; 4]| {
            let Some((tex, aw, ah, ax, ay)) = art else { return };
            let (pos, size) = self.place(aspect, ax, ay, aw, ah);
            out.push(Sprite { texture: tex, pos, size, uv_min: [0.0, 0.0], uv_max: [1.0, 1.0], color, rotation: 0.0, pivot: [0.5, 0.5], tri: None, corner_colors: None, depth: None });
        };
        picture(out, ev.map, [1.0, 0xBB as f32 / 255.0, 0.0, talpha * ramp as f32 / 255.0]);
        picture(out, ev.marker, [1.0, 1.0, 1.0, talpha]);
        if let Some(f) = self.font_for(e) {
            for (row, ev) in evs.iter().enumerate() {
                let ry = 280.0 + 15.0 * row as f32;
                let c = if row == cur { [1.0, 0xBB as f32 / 255.0, 0.0, talpha] } else { [1.0, 1.0, 1.0, talpha] };
                self.text(out, aspect, f, "-", 352.0, ry, 0.0, 0, c);
                self.text(out, aspect, f, &ev.name, 356.0, ry, 0.0, 0, c);
            }
        }
    }

    // `NFS5.PRIZERACEMAP` and `NFS5.FACTORYMAP` share one draw (0x51A360, both vtables
    // at +0x3C): entry 0 of the pack the widget loaded, at the widget's own place and
    // the art's own size, in white at the transition alpha. Which pack that is comes
    // from the setter — the era for the prize map (0x506430: `mclass`, `mgold` or
    // `mmod` by the current tournament's `+4`, 0x504800) and the mission code at
    // `fac+0x3F` for the factory map (0x51A310, the first mission whose `+0xE8` is 0).
    pub(in crate::layout) fn draw_race_or_factory_map(&self, d: WidgetDraw<'_>, out: &mut Vec<Sprite>) {
        let WidgetDraw { i, x, y, talpha, aspect, .. } = d;
        let Some(key) = self.logos.get(&i) else { return };
        let Some(&(tex, aw, ah)) = self.shapes.get(key) else { return };
        let (pos, size) = self.place(aspect, x, y, aw, ah);
        out.push(Sprite { texture: tex, pos, size, uv_min: [0.0, 0.0], uv_max: [1.0, 1.0], color: [1.0, 1.0, 1.0, talpha], rotation: 0.0, pivot: [0.5, 0.5], tri: None, corner_colors: None, depth: None });
    }

    // a widget that is only a place, with its picture put there from code: one entry
    // of a `.fsh` pack — see [`set_pack_picture`](Self::set_pack_picture)
    // The player's portrait and the Factory Driver licence card. `NFS5.PLAYERPICTURE`
    // (0x4CFC00) and `NFS5.BADGE` (0x4CF3E0) put their art down at the widget box's
    // top-left corner at the art's own size; the two `MINI` classes (0x4CFC90,
    // 0x4CF610) call the blit's eight-argument form (0x4D9B30) with the box's own
    // width and height instead, so they stretch. All four take the widget's box from
    // 0x4C8670, which answers `(x1, y1, x2, y2)`.
    // `NFS5.FACTORYPIC` (0x51A210) joins them: one face from `FactoryPeople.fsh` at the
    // widget's own place and the art's size.
    // `NFS5.HUD` (0x4CB970) joins them for its first piece: entry 0 of `hud.fsh`, the
    // 240×180 `disp` schematic, at the widget box's top-left at its own size.
    pub(in crate::layout) fn draw_pack_pictures(&self, d: WidgetDraw<'_>, out: &mut Vec<Sprite>) {
        let WidgetDraw { i, e, x, y, w, h, talpha, aspect, .. } = d;
        let Some(key) = self.logos.get(&i) else { return };
        let Some(&(tex, aw, ah)) = self.shapes.get(key) else { return };
        let stretch = e.class.starts_with("NFS5.MINI");
        let (dw, dh) = if stretch && w > 0.0 && h > 0.0 { (w, h) } else { (aw, ah) };
        let (pos, size) = self.place(aspect, x, y, dw, dh);
        out.push(Sprite { texture: tex, pos, size, uv_min: [0.0, 0.0], uv_max: [1.0, 1.0], color: [1.0, 1.0, 1.0, talpha], rotation: 0.0, pivot: [0.5, 0.5], tri: None, corner_colors: None, depth: None });
        // `NFS5.HUD`'s pieces, 0x4CBC27…0x4CC312: each one `0x4D9E70(piece, ox + fx·240, oy + fy·180,
        // piece.w · 640/W, piece.h · 480/H)` on the schematic's origin, in the order the draw tests
        // the options (the application hands them over in that order)
        if self.classes[i] == WidgetClass::Hud {
            let (pieces, kx, ky) = &self.hud_preview;
            for &(entry, fx, fy) in pieces {
                let Some(&(t, pw, ph)) = self.shapes.get(&("hud.fsh".to_string(), entry)) else { continue };
                let (pos, size) = self.place(aspect, x + fx, y + fy, pw * kx, ph * ky);
                out.push(Sprite { texture: t, pos, size, uv_min: [0.0, 0.0], uv_max: [1.0, 1.0], color: [1.0, 1.0, 1.0, talpha], rotation: 0.0, pivot: [0.5, 0.5], tri: None, corner_colors: None, depth: None });
            }
        }
        // **`NFS5.MINIBADGE` is the card alone.** Its draw 0x4CF610 has one blit, the eight-argument
        // 0x4D9B30 at 0x4CF6A8 with the box's own size, and returns at 0x4CF6B7: no shadow, no name,
        // no rank — those are `NFS5.BADGE`'s own draw 0x4CF3E0 (0x4CF468…0x4CF5F9). The port drew
        // all three for both classes, so `factorydriver.lay`'s mini card (560,8 73×40) carried the
        // player's name at x+122 — past the 640 frame's right edge — and the shadow beside it.
        if self.classes[i] == WidgetClass::MiniBadge {
            return;
        }
        let Some((name, rank, colour)) = self.badges.get(&i) else { return };
        // the shadow: entry 0 at x+244 and entry 1 at y+131 (0x4CF499, 0x4CF4C4). The
        // original also gates it on the machine (0x4E35D0: at least 0x2100000 bytes of
        // total physical memory, `GlobalMemoryStatus` at 0x53C3D0 — not a start-up
        // timer, as this said until 2026-09-26), on the low-end-card gate `[0x5D9D38]`
        // and on the `FENOUSELESSART` option `[0x657E60]`; a default install on a machine
        // with memory to spare passes all three, so the shadow is always drawn.
        for (entry, dx, dy) in [(0usize, 244.0, 0.0), (1, 0.0, 131.0)] {
            let Some(&(t, sw, sh)) = self.shapes.get(&(LICENSE_SHADOW.to_string(), entry)) else { continue };
            let (pos, size) = self.place(aspect, x + dx, y + dy, sw, sh);
            out.push(Sprite { texture: t, pos, size, uv_min: [0.0, 0.0], uv_max: [1.0, 1.0], color: [1.0, 1.0, 1.0, talpha], rotation: 0.0, pivot: [0.5, 0.5], tri: None, corner_colors: None, depth: None });
        }
        // the name, centred (the fourth argument of 0x4DA350 is the alignment: 1 pulls
        // back half the text's width, 2 the whole of it — 0x4DA3D7…0x4DA405) at
        // x+122, y+11 (0x4CF513, 0x4CF522), and the rank at x+98, y+50 in black
        // (0x4CF5C1, 0x4CF5C4, 0x4CF5D0)
        let mut c = *colour;
        c[3] *= talpha;
        if let Some(f) = self.fonts.get(BADGE_NAME_FONT).or_else(|| self.font_for(e)) {
            self.text(out, aspect, f, name, x + 122.0, y + 11.0, 0.0, 1, c);
        }
        if let Some(f) = self.fonts.get(BADGE_RANK_FONT).or_else(|| self.font_for(e)) {
            self.text(out, aspect, f, rank, x + 98.0, y + 50.0, 0.0, 0, [0.0, 0.0, 0.0, talpha]);
        }
    }

    // `NFS5.MOVIEBOX` (0x4CD640) hands the drawing to the player object at `+0x1BC`;
    // the picture goes at the widget's own box.
    // `NFS5.MOVIECIRCLE` plays one too, and its draw **0x4CDAE0** puts it in the same
    // place: it adds `[this+0x22C]` and `[this+0x230]` — the widget's own `pos`,
    // which its bind reads at 0x4CDA61 — to the screen offset, and hands the box to
    // the player at `[this+0x1C4]`. `RE/notes/controls.md` §4.33.
    pub(in crate::layout) fn draw_movie(&self, d: WidgetDraw<'_>, out: &mut Vec<Sprite>) {
        let WidgetDraw { i, e, x, y, talpha, aspect, .. } = d;
        // **`NFS5.MOVIECIRCLE`'s draw 0x4CDAE0 is a depth mask** (`RE/notes/layouts.md` "Clip = a
        // depth mask"): 0x4DAA10 steps the kit's depth `[0x65B954]` nearer and the nine
        // `stencilshape` parts are painted there (vtable +0x14, 0x4CDB2C…0x4CDB57), writing depth
        // where the alpha test keeps them; 0x4DAAC0 flushes, sets `ZFUNC` `GREATEREQUAL` (Thrash
        // 0x28 ← 6 through 0x537830) and steps the depth 0.001 back; then the clip (0x4CDB61 →
        // 0x4CD640), the overlay and the credits roll (0x4CDB72 → 0x4CDF40) land only where the
        // parts wrote depth; 0x4DAB00 puts the compare back. The rest of the frame's 2D draws sit
        // at 0.99998 over a depth cleared to 1.0 (0x4DA890), both behind the mask — the port's
        // plain sprites write no depth, which leaves the 1.0 and gives the same test.
        // `NFS5.MOVIEBOX` has no parts and no mask.
        let circle = self.classes[i] == WidgetClass::MovieCircle;
        // the kit's depth stepped for this mask from where the frame's earlier masks left it, and
        // the device's alpha test as it stands (`layout::fe_depth`: 10 as the frame's room left it,
        // 1 after a list box — the credits' first port took the device's initial 0)
        let mask = circle.then(super::super::fe_depth::mask_begin);
        let c = e.color("tint").map(tint).unwrap_or([1.0, 1.0, 1.0, 1.0]);
        if let Some(m) = mask {
            let start = out.len();
            self.draw_stencil_parts(e, x, y, aspect, c, out);
            super::super::fe_depth::apply(&mut out[start..], m.stencil);
        }
        let start = out.len();
        if let Some(m) = self.movies.get(&i) {
            // the box is the widget's `size` (0x4CD034…0x4CD05E into `[+0x14C]`, `[+0x150]`,
            // handed to the player's constructor 0x4E1EB0 as its `[+4]`, `[+8]`) — the **size
            // attribute**, read directly at bind time, not `Control::computeBox`'s box: both
            // classes autosize (`MovieBox.ctr`/`MovieCircle.ctr`), so `w`/`h` here (`box_of` at
            // depth 0, §4.62) are the union of the parts the current state draws, which is not
            // what 0x4CD034 reads. `box_of(e, 1)` is the attribute (§4.64's recursion-guarded
            // fallback for a nested `control.size.*`, the same one the wrap classes need above).
            // A widget with no size falls back on the clip's own (the port's; no shipped widget
            // lacks one).
            let (bw, bh) = self.box_of(e, 1);
            let (dw, dh) = (if bw > 0.0 { bw } else { m.size.0 }, if bh > 0.0 { bh } else { m.size.1 });
            let v_max = movie_blit_v(dw, dh, m.size);
            let (pos, size) = self.place(aspect, x, y, dw, dh);
            // **`data.tint`** is the widget base's own colour, `[this+0x120]`, bound at
            // 0x4C7652 and read back by the getter 0x528C90 that ten draws call —
            // `NFS5.MOVIEBOX`'s among them, at 0x4CD644. Its default when the
            // attribute is absent is `0x4D87D0(0xFF)`, **opaque white** (0x4C7632), so
            // it changes nothing for the widgets that do not carry it. Six do, all of
            // them movie widgets, and five of those carry `0xFFFFFFFF` — the default
            // written out. **One** differs: `credits.lay`'s `ID_MOVIECIRCLE` at
            // `0xff55afbe`, a pale blue over the credits clip. §4.83.
            out.push(Sprite { texture: m.tex, pos, size, uv_min: [0.0, 0.0], uv_max: [1.0, v_max], color: [c[0], c[1], c[2], c[3] * talpha], rotation: 0.0, pivot: [0.5, 0.5], tri: None, corner_colors: None, depth: None });
        }
        if let Some(m) = mask {
            // the overlay's lines, flashes and runs, then the credits roll last (0x4CE0CD)
            self.draw_movie_overlay(i, e, talpha, aspect, out);
            let credits = self.layout.elements.iter().any(|x| x.get("callbacklist").is_some_and(|c| c.eq_ignore_ascii_case("ID_CREDITS")));
            if credits {
                let ((px, py), (pw, ph)) = (e.position(), e.size());
                let b = crate::movie_overlay::Box4 { left: px as i32, top: py as i32, right: (px + pw) as i32, bottom: (py + ph) as i32 };
                self.draw_credits_roll(b, self.ticks() as i64, talpha, aspect, out);
            }
            super::super::fe_depth::apply(&mut out[start..], m.inside);
        }
    }

    /// `NFS5.MOVIECIRCLE`'s nine `stencilshape` parts, the widget at `(x, y)`, in the draw's
    /// order: `[+0x1C4]` (`stencilshape1`) first, then `[+0x1C8…+0x1E4]` (0x4CDB2C…0x4CDB57; bound
    /// by name 0x4CD898…0x4CDA4D). The part list is fixed — not the `.lay` block's state nor the
    /// live one (all three shipped circles say `test1`, which lists the nine). `stencilshape1` is
    /// a `RECT` (`0xFF000000`, 256 × 232), the other eight `SHAPE`s of `movieoval.fsh` (alpha 0 /
    /// 255), a part's `flip` mirroring its art (bit 0 across, bit 1 down). **Both kinds take the
    /// widget's fade** (read 2026-09-27): `FEShapePart`'s paint (vtable 0x5B6E64 slot 5, 0x4E6F60)
    /// draws in the widget's tint — `0x528C90`, `tint_c` — with its alpha times 0x4C8840's fade
    /// over 255 (0x4E6F89…0x4E6FBF, while 0x4E3660 — `[0x657E58]`, 0 — allows it), and
    /// `FERectPart`'s (vtable 0x5B6E0C slot 5, 0x4E68C0) its own colour the same way unless the
    /// fade is 0xFF (0x4E68CB…0x4E6915): the screen loop's `talpha`. So a fading circle's stencil
    /// thins with it, and the alpha test stops it writing depth as it goes.
    pub(super) fn draw_stencil_parts(&self, e: &nfs_formats::lay::Element, x: f32, y: f32, aspect: f32, tint_c: [f32; 4], out: &mut Vec<Sprite>) {
        if let Some(c) = self.controls.get(&e.class) {
            for p in (1..=9).filter_map(|k| c.part(&format!("stencilshape{k}"))) {
                if p.kind() != nfs_formats::ctr::PartKind::Rect {
                    continue;
                }
                let at = |key: &str| self.part_attr(e, p, key).and_then(|v| self.ev_pair(e, v, 0));
                let (Some((px, py)), Some((pw, ph)), Some(col)) = (at("pos"), at("size"), self.part_colour(e, p, "color")) else { continue };
                out.push(self.quad(aspect, x + px as f32, y + py as f32, pw as f32, ph as f32, tint(col)));
            }
        }
        for (px, py, file, index, flip) in self.shape_parts_in(e, &stencil_parts(), None) {
            let Some(&(tex, aw, ah)) = self.shapes.get(&(file, index)) else { continue };
            let (pos, size) = self.place(aspect, x + px, y + py, aw, ah);
            let (u0, u1) = if flip & 1 != 0 { (1.0, 0.0) } else { (0.0, 1.0) };
            let (v0, v1) = if flip & 2 != 0 { (1.0, 0.0) } else { (0.0, 1.0) };
            out.push(Sprite { texture: tex, pos, size, uv_min: [u0, v0], uv_max: [u1, v1], color: tint_c, rotation: 0.0, pivot: [0.5, 0.5], tri: None, corner_colors: None, depth: None });
        }
    }

    /// **0x4CDF40**, after the clip and the oval: the overlay's lines, flashes and runs in three
    /// tints — 0x4CFFFFFF, 0xA0FFFFFF, 0x30FFFFFF, or on the credits screen (`ID_CREDITS`, the one
    /// screen class whose slot 0x2C answers true, 0x510E90) 0x26FAB400, 0x50FAB400, 0x18FAB400 —
    /// each through 0x4D87F0 with the widget's fade. The box is the widget's own `pos` and `size`
    /// (0x4CDC9A). `crate::movie_overlay` has the objects.
    pub(super) fn draw_movie_overlay(&self, i: usize, e: &nfs_formats::lay::Element, talpha: f32, aspect: f32, out: &mut Vec<Sprite>) {
        use crate::movie_overlay::{Box4, Draw, MovieOverlay, RUN_TEXT};
        let ((px, py), (pw, ph)) = (e.position(), e.size());
        let b = Box4 { left: px as i32, top: py as i32, right: (px + pw) as i32, bottom: (py + ph) as i32 };
        let now = self.ticks() as i64;
        let mut map = self.movie_overlays.borrow_mut();
        let o = map.entry(i).or_insert_with(|| MovieOverlay::new(b, 0, 1));
        o.advance(now);
        let credits = self.layout.elements.iter().any(|x| x.get("callbacklist").is_some_and(|c| c.eq_ignore_ascii_case("ID_CREDITS")));
        let argb = |v: u32| [(v >> 16) as u8, (v >> 8) as u8, v as u8, (v >> 24) as u8];
        let (line, flash, run) = if credits { (0x26FAB400, 0x50FAB400, 0x18FAB400) } else { (0x4CFFFFFF, 0xA0FFFFFF, 0x30FFFFFF) };
        let faded = |v: u32| {
            let mut c = tint(argb(v));
            c[3] *= talpha;
            c
        };
        let (line_c, flash_c) = (faded(line), faded(flash));
        for d in o.draws() {
            match d {
                Draw::Bar { x, y, w, h } => out.push(self.quad(aspect, x, y, w, h, line_c)),
                Draw::Sweep { horizontal, cross, s_lo, len, along, width, forward } => {
                    // the sweep's bright end is 0xDDFFFFFF through the line tint's alpha (0x51FBA1)
                    if let Some((s, l, c0, c1)) = crate::layout::glint_sweep(len, along, width, forward) {
                        let k = line_c[3];
                        let (a, bcol) = (tint(c0), tint(c1));
                        let (a, bcol) = ([a[0], a[1], a[2], a[3] * k], [bcol[0], bcol[1], bcol[2], bcol[3] * k]);
                        let (qx, qy, qw, qh) = if horizontal { (s_lo + s, cross, l, 1.0) } else { (cross, s_lo + s, 1.0, l) };
                        let pts = [[qx, qy], [qx + qw, qy], [qx, qy + qh], [qx + qw, qy + qh]];
                        let cols = if horizontal { [a, bcol, a, bcol] } else { [a, a, bcol, bcol] };
                        self.gouraud(out, aspect, pts, cols);
                    }
                }
                Draw::Flash { frame, cx, cy } => {
                    let Some(&(tex, fw, fh)) = self.shapes.get(&(crate::layout::MOVIE_FLASHES.to_string(), frame)) else { continue };
                    let (pos, size) = self.place(aspect, cx - (fw / 2.0).trunc(), cy - (fh / 2.0).trunc(), fw, fh);
                    out.push(Sprite { texture: tex, pos, size, uv_min: [0.0, 0.0], uv_max: [1.0, 1.0], color: flash_c, rotation: 0.0, pivot: [0.5, 0.5], tri: None, corner_colors: None, depth: None });
                }
                d @ Draw::Run { .. } => self.draw_run(out, aspect, &d, RUN_TEXT, faded(run)),
            }
        }
    }

    /// One text run of 0x5208E0 (`movie_overlay::Draw::Run`) spelling `text` in `tint`.
    pub(super) fn draw_run(&self, out: &mut Vec<Sprite>, aspect: f32, d: &crate::movie_overlay::Draw, text: &str, tint: [f32; 4]) {
        let crate::movie_overlay::Draw::Run { font, x, y, alpha, gap, align, vertical } = *d else { return };
        let Some(f) = self.fonts.get(crate::layout::RUN_FONTS[font.min(1)]) else { return };
        // 0x520A9A: the run tint's own alpha scaled by the fade the run computed, then
        // the widget's
        let mut c = tint;
        c[3] *= alpha as f32 / 255.0;
        // 0x522050: a letter at a time, each advancing by its own 0x536970 measure —
        // the width across, the height (the glyph's own span) down — plus the gap
        let sizes: Vec<f32> = text.chars().map(|ch| {
            let (w, h) = f.measure(&ch.to_string());
            if vertical { h } else { w }
        }).collect();
        let total: f32 = sizes.iter().sum::<f32>() + (text.chars().count() as i32 * gap) as f32;
        let (mut cx, mut cy) = (x, y);
        let shift = match align {
            1 => total,
            2 => total * 0.5,
            _ => 0.0,
        };
        if vertical {
            cy = (cy - shift).trunc();
        } else {
            cx = (cx - shift).trunc();
        }
        for (ch, sz) in text.chars().zip(sizes) {
            // every letter (0x522050 has no box test); the caller's depth mask cuts them
            self.text(out, aspect, f, &ch.to_string(), cx, cy, 0.0, 0, c);
            if vertical {
                cy = (cy + sz + gap as f32).trunc();
            } else {
                cx = (cx + sz + gap as f32).trunc();
            }
        }
    }

    /// **0x4CE0F0**, the credits roll: `FEStrings` 6000 … 6467 down the box, centred, from the
    /// string `[+0x23C]` less `[+0x244]` pixels. The speed is the credits screen's `[0x5D8BEC]` —
    /// −3 while `ID_CREDSBACK` is hovered, +3 on `ID_CREDSFWD`, 1 otherwise (0x50EB0D…0x50EB38). A
    /// line starting `#` or `!` drops the marker and takes the heading font 3 px lower and 2 px
    /// taller, `*` drops it and takes the body font, the rest take the body font; each line is
    /// `max(height + 2, 12)` tall (0x4CE47B…0x4CE495, `pitch` below). With the yraGyraG code the line
    /// `"Gary Steinke"` is 10 taller and has `"(my cat's name is mittens)"` 13 below it, in the
    /// heading font at 0xC0 of the colour (0x4CE348…0x4CE3B7). The colour is white at the widget's
    /// fade (0x4D87D0).
    ///
    /// A line's height is 0x536970's fourth output, 0x53ECE0's `maxY − minY` of the string's glyph
    /// quads (`BitmapFont::measure().1`) — not the font's line step.
    ///
    /// **Every** line the loop reaches is drawn, whether it starts above the box (the one
    /// scrolled part way off the top) or ends below it (the last): the loop runs while the lines'
    /// sum is short of the box's height (0x4CE4A0) and has no test of its own. What cuts them is
    /// the movie circle's depth mask (0x4DAAC0 … 0x4DAB00, `draw_movie`): a glyph shows only over
    /// the pixels the nine `stencilshape` parts wrote depth to — the oval, 113…527 × 94…454 on the
    /// credits screen, which is not the widget's box.
    pub(super) fn draw_credits_roll(&self, b: crate::movie_overlay::Box4, now: i64, talpha: f32, aspect: f32, out: &mut Vec<Sprite>) {
        use crate::movie_overlay::{credits_wrap, CreditsRoll};
        let (Some(body), Some(head)) = (self.fonts.get(crate::layout::ROLL_FONTS[0]), self.fonts.get(crate::layout::ROLL_FONTS[1])) else { return };
        let gary = self.cheat_bits & (1 << 6) != 0;
        let text = |id: i32| self.fe_strings.get(id as u32).unwrap_or_default().to_string();
        // A line's pitch is `max(round(h) + 2, 12)` — `fistp`, round to nearest (0x4CE1FF,
        // 0x4CE47E) — with `h` 0x536970's height of the string in the line's font (+2 for a
        // heading, +10 for Gary under bit 6). The two measures differ in one thing: the step
        // (0x4CE16B…0x4CE1F9) drops a heading's `#` / `!` before measuring (`inc edi` at
        // 0x4CE1E8), the row loop (0x4CE3FC…0x4CE478) measures the string **as stored**, marker
        // and all — and neither drops a `*` (the draw alone skips it, 0x4CE2D7).
        let pitch = |id: i32, drop_heading_marker: bool| -> i32 {
            let t = text(id);
            let h = if t.starts_with('#') || t.starts_with('!') {
                head.measure(if drop_heading_marker { &t[1..] } else { &t }).1 + 2.0
            } else if gary && t == "Gary Steinke" {
                body.measure(&t).1 + 10.0
            } else {
                body.measure(&t).1
            };
            (h.round_ties_even() as i32 + 2).max(12)
        };
        let hovered = self.hovered().and_then(|k| self.layout.elements.get(k)).and_then(|e| e.get("name")).unwrap_or("");
        let speed = match hovered {
            "ID_CREDSBACK" => -3,
            "ID_CREDSFWD" => 3,
            _ => 1,
        };
        let mut slot = self.credits_roll.borrow_mut();
        let roll = slot.get_or_insert_with(|| CreditsRoll::new(0));
        roll.advance(now, speed, |id| pitch(id, true));
        let white = [1.0, 1.0, 1.0, talpha];
        let centre = ((b.right - b.left) / 2 + b.left) as f32;
        let mut acc = 0;
        let mut id = roll.id;
        while acc < b.bottom - b.top {
            id = credits_wrap(id);
            let t = text(id);
            let y = (b.top - roll.offset + acc) as f32;
            if let Some(rest) = t.strip_prefix('#').or_else(|| t.strip_prefix('!')) {
                self.text(out, aspect, head, rest, centre, y + 3.0, 0.0, 1, white);
            } else if let Some(rest) = t.strip_prefix('*') {
                self.text(out, aspect, body, rest, centre, y, 0.0, 1, white);
            } else {
                self.text(out, aspect, body, &t, centre, y, 0.0, 1, white);
                if gary && t == "Gary Steinke" {
                    let c = [1.0, 1.0, 1.0, talpha * 0xC0 as f32 / 255.0];
                    self.text(out, aspect, head, "(my cat's name is mittens)", centre, y + 13.0, 0.0, 1, c);
                }
            }
            acc += pitch(id, false);
            id += 1;
        }
    }

    // **`NFS5.ACCOUNTTHING`** is the bottom bar's money readout, and it is its own
    // class because it sets the characters by hand. `FEAccountThing`'s bind 0x4BD550
    // takes the font **`Univers7b`** (0x4DBEB0) into `[this+0x148]` and the
    // `Tournament.Data` accessor into `[this+0x140]`; the draw 0x4BD5A0 runs the
    // template's parts first (0x4C8260), asks the accessor for `"CASH"` — which
    // 0x506250 answers with `0x4DBF80(0x5012D0())`, the money with its commas — and
    // then walks the string **backwards** from `box.right − 1`:
    //
    // ```text
    // 0x4BD652  x = box.right - 1                     ; [eax+8], less one
    // 0x4BD66C  for i = strlen - 1 down to 0:
    // 0x4BD675    the single character into a two-byte buffer
    // 0x4BD6BA    y = box.top + 3
    // 0x4BD6DB    0x4DA530(font, x, y, 2, 0x4D87D0(tint), &ch)   ; right-aligned
    // 0x4BD6EF    x -= (ch == ',') ? 3 : 9
    // ```
    //
    // so it is a fixed pitch of **9** a glyph and **3** a comma, in white at the
    // widget's own fade. §4.128.
    //
    // **`box.right`, corrected 2026-09-29**: `AccountThing.ctr`'s `[control]` block carries
    // `autosize.value=1` (`Controls/AccountThing.ctr` line 30) and is *not* one of the eight
    // templates §4.62 found with `autosize=0` (`BottomBarButton`, `ColorBox`, `ComboBox`,
    // `GoToButton`, `Graphic Tab Button`, `MultiAccessor`, `OvalThing`, `Radio Group`) — so
    // `Control::computeBox` 0x5253C0 takes the branch that unions the state's parts and never
    // reads the `size` attribute at all, from *any* source: not the template's own
    // `size.value=50,150`, and not `bottombar.lay` §1's own literal `size=50,150` override
    // either (0x4BD603's `0x4C8670` call is exactly that `computeBox`). `state.normal`'s two
    // parts are `data` (the attribute block, skipped — §4.62's trap, it is not a rect) and
    // `picture` — a `SHAPE` part, `pos.value=0,0`, pointed at `weeicons.fsh` shape index 17
    // (`AccountThing.ctr` lines 68–76), which is the file's 18th directory entry, name `acco`,
    // **91×16** (dumped with `asset-inspector … weeicons.fsh`, cross-checked against the .lay's
    // own `ID_CASHBKGD` `pos=195,459`). So the true box is `(195, 459)–(286, 475)`, 41 design
    // units wider than the `.lay`'s declared 50 — enough for a 7-character comma-formatted sum at
    // this fixed pitch (57 units) to clear the `ID_ACCOUNTTHINGY` label (`pos=191,464`,
    // right-aligned at `align=2`, ending at `x=191`) with room to spare, which is why the
    // original never overlaps it. **`box_of` now takes the union unconditionally** (§4.62/§4.64,
    // `layout.rs::box_of`, 2026-09-30) — `d.w` below is already this widget's true 91px box, so
    // this no longer needs its own `parts_union` call the way it did when `box_of` still guarded
    // the union on the `.lay` block carrying no `size=` of its own.
    pub(in crate::layout) fn draw_account_thing(&self, d: WidgetDraw<'_>, out: &mut Vec<Sprite>) {
        let WidgetDraw { i, e, x, y, w, talpha, aspect, strings, selected, hovered, accessor, .. } = d;
        self.template_widget(out, aspect, TemplateSpot { e, state: self.state_for(e, i, selected, hovered), x, y }, strings);
        let Some(f) = self.fonts.get("univers7b.ffn").or_else(|| self.font_for(e)) else { return };
        let Some(v) = accessor("Tournament.Data(CASH)") else { return };
        let mut cx = x + w - 1.0;
        for ch in v.chars().rev() {
            self.text(out, aspect, f, &ch.to_string(), cx, y + 3.0, 0.0, 2, [1.0, 1.0, 1.0, talpha]);
            cx -= if ch == ',' { 3.0 } else { 9.0 };
        }
    }

    // `NFS5.CONTROLLERSETUP`'s row, 0x51C670 up to the box. The class's constructor
    // loads its own font, `"%sunivers8b.ffn"`, into `[this+0x140]` (0x51C420), and
    // the row's text ignores the `.lay`'s `align` and colours alike:
    //
    // ```text
    // 0x51C6DC  focused (0x4C7DD0) -> FEStrings[0x25B] and straight to the draw, arc -1
    // 0x51C722  otherwise by the binding's kind [binding+0x14]; a keyboard key (kind 3,
    //           0x51C73B) is FEStrings[0xD0] "keyboard %s" over 0x51C050's name and arc
    // 0x51C9A9  box = 0x4C8670 (left, top, right, bottom)
    // 0x51C9D5  arc != -1: sprite = weeicons.fsh "arc<n>" (0x4D7B20)
    // 0x51CA4C    0x4D9AF0(sprite, x + (right-left) - sprite.w - 4, y + 2,
    //                      0x4D87F0(0x4D87D0(fade), 0xD0))
    // 0x51CA60    and the text's right edge moves in by sprite.w + 4
    // 0x51CAB2  0x4DA530(font, x + (right-left) - 4 [- sprite.w - 4], y + 2, 2,
    //                    0x4D87D0(fade), buffer)                 ; right-aligned, white
    // ```
    //
    // A focused row asks for a key instead of showing one — `FEStrings[0x25B]`, 603,
    // "Please enter new control..." (0x51C6E5). §4.117. The arc of a key binding is the
    // arrow's direction around the circle: up 0, right 2, down 4, left 6 (0x51C173,
    // 0x51C1A3, 0x51C1C6, 0x51C18D), in place of a name, which 0x51C050 leaves empty.
    pub(super) fn controller_setup_row(&self, d: WidgetDraw<'_>, state: &str, out: &mut Vec<Sprite>) {
        let WidgetDraw { e, x, y, w, talpha, aspect, strings, accessor, .. } = d;
        let acc = e.get("accessor").filter(|a| !a.is_empty());
        let (v, arc) = if state == "focused" {
            (strings.get(603).unwrap_or_default().to_string(), None)
        } else {
            let v = acc.and_then(accessor).unwrap_or_default();
            let arc = acc.and_then(|a| accessor(&format!("{a}(ARC)"))).and_then(|n| n.parse::<usize>().ok());
            (v, arc)
        };
        let mut right = x + w - 4.0;
        if let Some(n) = arc
            && let Some(slot) = self.arcs.and_then(|a| a.get(n).copied())
            && let Some(&(tex, sw, sh)) = self.shapes.get(&("weeicons.fsh".to_string(), slot))
        {
            let (pos, size) = self.place(aspect, x + w - sw - 4.0, y + 2.0, sw, sh);
            let color = [1.0, 1.0, 1.0, talpha * 0xD0 as f32 / 255.0];
            out.push(Sprite { texture: tex, pos, size, uv_min: [0.0, 0.0], uv_max: [1.0, 1.0], color, rotation: 0.0, pivot: [0.5, 0.5], tri: None, corner_colors: None, depth: None });
            right -= sw + 4.0;
        }
        let Some(f) = self.fonts.get("univers8b.ffn").or_else(|| self.font_for(e)) else { return };
        self.text(out, aspect, f, &v, right, y + 2.0, 0.0, 2, [1.0, 1.0, 1.0, talpha]);
    }
}
