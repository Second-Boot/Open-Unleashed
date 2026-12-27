//! The picture widgets: the showcase, the chronicle, the logos, the knockout's tracks.

use super::*;

impl LayoutScreen {
    // **`NFS5.ANIMSHOWCASEPICTURE`** cycles the four pictures of `show.fsh`, each
    // beside its own label. `FEAnimShowcasePicture`'s bind 0x4BDB90 allocates two
    // four-entry arrays — `[this+0x140]` from entries **0…3** and `[this+0x144]` from
    // **4…7** of `"%sshow.fsh"` (0x4BDBC5) — and the draw 0x4BDDC0 runs a two-state
    // machine off `TIMER_getTicks` (0x53C2E0):
    //
    // ```text
    // 0x4BDFDC  resting ([+0x150] == 0): when now - [+0x154] passes [+0x158],
    //           [+0x14C] = ([+0x148] + 1) % 4, [+0x150] = 1, [+0x158] = 0x40
    // 0x4BE059  and it draws [+0x140][[+0x148]] at full alpha
    // 0x4BDE17  fading: t = (now - [+0x154]) * 255 / [+0x158]
    // 0x4BDE97  [+0x140][[+0x14C]] at alpha t, [+0x140][[+0x148]] at 255 - t
    // 0x4BDF94  when it passes, [+0x148] = [+0x14C], [+0x150] = 0, [+0x158] = 0x80
    // ```
    //
    // so a frame rests for **0x80 = 128 ticks** and cross-fades for **0x40 = 64** —
    // one second and a half at the front end's 128 Hz. The label goes at
    // `x + picture.width` (0x4BDF72 adds the entry's `+0x14`), the same side-by-side
    // pair `NFS5.CarLogo` draws. §4.127.
    pub(in crate::layout) fn draw_anim_showcase_picture(&self, d: WidgetDraw<'_>, out: &mut Vec<Sprite>) {
        let WidgetDraw { i, e, x, y, talpha, aspect, strings, .. } = d;
        // **A depth mask** (read 2026-09-27): 0x4DAA10 (0x4BDE12) before the pictures, which are
        // its stencil (0x4BDE97…0x4BE0A8, white at the fade and the cross-fade's alpha), then
        // 0x4DAAC0 (0x4BE0B0) and the widget's text runs (below), 0x4DAB00 (0x4BE10C).
        let mask = super::super::fe_depth::mask_begin();
        let stencil = out.len();
        const REST: i64 = 0x80;
        const FADE: i64 = 0x40;
        let ticks = (self.clock_ms as u64 * 128 / 1000) as i64;
        let phase = ticks.rem_euclid(REST + FADE);
        let frame = (ticks.div_euclid(REST + FADE)).rem_euclid(4) as usize;
        let draw = |out: &mut Vec<Sprite>, n: usize, a: f32| {
            let Some(&(tex, aw, ah)) = self.shapes.get(&(SHOWCASE_ANIM.to_string(), n)) else { return };
            let Some(&(lt, lw, lh)) = self.shapes.get(&(SHOWCASE_ANIM.to_string(), n + 4)) else { return };
            for (t, dx, w2, h2) in [(tex, 0.0, aw, ah), (lt, aw, lw, lh)] {
                let (pos, size) = self.place(aspect, x + dx, y, w2, h2);
                out.push(Sprite { texture: t, pos, size, uv_min: [0.0, 0.0], uv_max: [1.0, 1.0], color: [1.0, 1.0, 1.0, a * talpha], rotation: 0.0, pivot: [0.5, 0.5], tri: None, corner_colors: None, depth: None });
            }
        };
        if phase < REST {
            draw(out, frame, 1.0);
        } else {
            let t = (phase - REST) as f32 * 255.0 / FADE as f32 / 255.0;
            draw(out, frame, 1.0 - t);
            draw(out, (frame + 1) % 4, t);
        }
        super::super::fe_depth::apply(&mut out[stencil..], mask.stencil);
        // Inside the mask, the `[+0x15C]` = **five** text runs of 0x5208E0 — the same objects as
        // `NFS5.MOVIECIRCLE`'s "NEED FOR SPEED" runs (`movie_overlay`), built by the bind over the
        // box `{200, 0, 400, 200}` (0x4BDCE2…0x4BDD2B) in `Univers7b` / `Univers11b` (0x4BDD48,
        // 0x4BDD5E; `[+0x1CC]` = 2) — each spelling **the widget's `label` string**, which the bind
        // copies to `[+0x164]` (0x4C8B60 `"label"`, 0x4E7310, 0x4BDCC4…0x4BDCEA), in
        // `0x4D87F0(0xA0FFFFFF, fade)` (0x4BE0B6): so the caption drifts across the pictures, cut
        // to their opaque texels. Not drawn by the port before. PORT-DEVIATION D21, as the circle's
        // runs: a generator of their own (seed 1) and one-tick steps.
        let text = e.string_id().filter(|n| *n != 0).and_then(|n| strings.get(n)).unwrap_or_default().to_string();
        if !text.is_empty() {
            let b = crate::movie_overlay::Box4 { left: 200, top: 0, right: 400, bottom: 200 };
            let now = self.ticks() as i64;
            let draws = {
                let mut map = self.movie_overlays.borrow_mut();
                let o = map.entry(i).or_insert_with(|| crate::movie_overlay::MovieOverlay::runs_only(b, 5, 0, 1));
                o.advance(now);
                o.draws()
            };
            let inside = out.len();
            for d in &draws {
                self.draw_run(out, aspect, d, &text, [1.0, 1.0, 1.0, 0xA0 as f32 / 255.0]);
            }
            super::super::fe_depth::apply(&mut out[inside..], mask.inside);
        }
    }

    // `NFS5.ChroniclePicture` (0x508310) lays the grid out at the widget's position, each
    // tile at **its own size** and clipped to the widget's box by 0x4D9E70, offset by the
    // pan the drag keeps at `+0x14C` / `+0x150` (clamped, `chronicle_pan`). The port
    // composes the grid into one texture (`set_chronicle_picture`) and clips that. The
    // box is 458×286 on both screens, and so is the picture in 140 of the 183 packs — but
    // 43 are bigger (`MA601a.fsh` is five rows, 458×650; `MC951a.fsh` 626 wide), and those
    // the original shows a box-sized window of and lets the player drag, where this port
    // used to squeeze the whole picture into the box.
    //
    // 0x4D9E70 is the front end's clipped blit (ten callers): `(entry, x, y, w, h, clip
    // l, t, r, b, colour, flip, flag)`. Per axis it cuts what lies past the far edge
    // (`x + entry.w > r` → visible `r − x`, 0x4D9EAB…0x4D9ECE) and before the near one
    // (`x < l` → cut `l − x`, `x = l`, 0x4D9ED6…0x4D9EFA), rejects the tile when the
    // visible extent is negative or the cut exceeds `w` (0x4D9F5D…0x4D9FAD), and takes the
    // texture coordinates in the same proportions (`u0 + du·cut/w`, `u0 + du·visible/w`,
    // 0x4DA14D…0x4DA1FE). Unlike 0x4D9B30 it applies no 1/512 inset. The colour is the
    // widget's tint (0x528C90, opaque white on both screens) with the transition's fade
    // (0x4C8840) folded in by 0x4D87F0 at 0x508361.
    pub(in crate::layout) fn draw_chronicle_or_showcase_picture(&self, d: WidgetDraw<'_>, out: &mut Vec<Sprite>) {
        // `talpha` (the transition fade) is not read directly by this function: both arms below
        // fold it in exactly once, through `layout.rs`'s generic per-widget post-multiply alone
        // (see the two comments below citing 0x4C8840/0x4D87F0) — an explicit second fold here
        // would double it, per this pass's fix.
        let WidgetDraw { i, e, x, y, w, h, aspect, hovered, .. } = d;
        let Some(key) = self.logos.get(&i) else { return };
        if self.classes[i] == WidgetClass::ChroniclePicture {
            let Some(&(tex, _, _)) = self.shapes.get(key) else { return };
            let Some((px, py, pw, ph)) = self.chronicle_pan(i) else { return };
            // the picture moves with the transition (0x4C8760 on the position, 0x50834A), the
            // clip rectangle does not (0x4C8670)
            let (cx, cy) = self.position_of(e);
            let (l, t) = (x - px, y - py);
            let (x0, x1) = (l.max(cx), (l + pw).min(cx + w));
            let (y0, y1) = (t.max(cy), (t + ph).min(cy + h));
            if x1 <= x0 || y1 <= y0 {
                return;
            }
            let (pos, size) = self.place(aspect, x0, y0, x1 - x0, y1 - y0);
            // Fade, corrected 2026-09-30 ("possible defect", 367b9d46):
            // `NFS5.ChroniclePicture`'s own draw (vtable "draw" slot,
            // **0x508310**, 816 B — `COVERAGE-2026-09-26.md` §4.30's class table) re-disassembled
            // to the instruction confirms the comment two lines above this function: at
            // 0x508351…0x508366 it calls the tint getter (0x528C90), then the transition fade
            // (0x4C8840), then folds them with 0x4D87F0 at 0x508361 — byte-for-byte the same
            // `tint × fade` idiom `0x508DB0` (`NFS5.ShowcasePicture`'s own draw,
            // 367b9d46) uses, and the composed colour feeds the clipped blit `0x4D9E70` as its
            // `colour` argument (the comment above this function). That is the *same* per-widget
            // transition fade `layout.rs`'s generic post-multiply (~7692, its own comment citing
            // the identical `0x4C8840`) already applies to every sprite each widget's draw
            // produces — so a literal `talpha` here folds it in **twice** (talpha²), fading the
            // picture out faster than every other sprite on the same widget/screen during a
            // transition. `NFS5.ShowcasePicture`'s arm below already uses the literal `1.0` for
            // exactly this reason; this arm did not and is now brought into line with it.
            let color = [1.0, 1.0, 1.0, 1.0];
            out.push(Sprite {
                texture: tex,
                pos,
                size,
                uv_min: [(x0 - l) / pw, (y0 - t) / ph],
                uv_max: [(x1 - l) / pw, (y1 - t) / ph],
                color,
                rotation: 0.0,
                pivot: [0.5, 0.5],
                tri: None, corner_colors: None,
                depth: None,
            });
            return;
        }
        // `NFS5.ChroniclePictureIcon` keeps **two** entries, 0 and 1, and 0x508819
        // picks between them on 0x4C7C90 — `[this+0x10C] & 4`, which is bit 2 of the
        // state mask, **hover** (§4.109). Entry 1 is therefore the hovered frame, not
        // "the entry the reader is on"; the host binds entry 0 and the next one is
        // taken here, exactly as `NFS5.CarLogo`'s pair is.
        let key = &if self.classes[i] == WidgetClass::ChroniclePictureIcon && hovered == Some(i) && self.shapes.contains_key(&(key.0.clone(), key.1 + 1)) {
            (key.0.clone(), key.1 + 1)
        } else {
            key.clone()
        };
        let Some(&(tex, aw, ah)) = self.shapes.get(key) else { return };
        let (dw, dh) = (if w > 0.0 { w } else { aw }, if h > 0.0 { h } else { ah });
        let (pos, size) = self.place(aspect, x, y, dw, dh);
        // `NFS5.ShowcasePicture`'s own draw, **0x508DB0** (re-read in
        // full): reads the widget's tint (0x528C90, opaque white on both
        // screens) and folds in the transition's fade via `0x4C8840` (the alpha-multiply idiom
        // at 0x508E08…0x508E2C, `a = base_a * fade / 255`) when not in the software-render
        // fallback (`![0x657E58]`, the branch the port always takes). This is exactly the same
        // "every sprite this widget produced fades with it (0x4C8840)" fold the caller already
        // applies generically to every widget's whole sprite batch, `talpha < 1.0` below — so the
        // literal `1.0` here is correct as written: doubling it in would fold the transition
        // fade in twice (talpha²). Confirmed PORTED_ALREADY, not a gap.
        out.push(Sprite { texture: tex, pos, size, uv_min: [0.0, 0.0], uv_max: [1.0, 1.0], color: [1.0, 1.0, 1.0, 1.0], rotation: 0.0, pivot: [0.5, 0.5], tri: None, corner_colors: None, depth: None });
        // `NFS5.ChroniclePictureIcon`'s draw ends with the bevel over **the art's own
        // size** — 0x508906 and 0x508910 read `[entry+0x18]` and `[entry+0x14]`, the
        // height and width of the `.fsh` entry it just drew, not the widget's box —
        // at the widget's position, thickness 3, ungated (0x508927). Its two
        // neighbours here have draws of their own that never call the painter.
        // — and when it is *not* pressed, the **drop shadow** instead: 0x508931's arm
        // puts 0x520F00 at (4, 4) over that same art-sized box (0x508954), which is
        // the other half of a tail §4.23 read only the first half of. §4.78.
        if self.classes[i] == WidgetClass::ChroniclePictureIcon {
            if self.pressed_on(i, hovered) {
                self.bevel(out, aspect, FeRect::new(x, y, aw, ah), 3.0);
            } else {
                self.drop_shadow(out, aspect, FeRect::new(x, y, aw, ah), 4.0, 4.0);
            }
        }
    }

    pub(in crate::layout) fn draw_car_logo(&self, d: WidgetDraw<'_>, out: &mut Vec<Sprite>) {
        let WidgetDraw { i, e, x, y, h, aspect, .. } = d;
        // `NFS5.CarLogo::draw` 0x4C1B70, CONFIRMED: the pair is drawn side by side —
        // the first entry at the anchor, the second immediately to its right — and the
        // whole thing is vertically centred in the widget's own box. `align` moves the
        // anchor the same way the text rule does: 0 keeps `pos`, 1 pulls back half the
        // combined width, 2 the full width (0x4C1BE9…0x4C1C22). A second entry only one
        // pixel high is a placeholder: the original zeroes its width and skips it
        // (0x4C1BDC). Nothing is drawn until the port has bound a car to the widget.
        let Some((file, base)) = self.logos.get(&i) else { return };
        let Some(&(ta, aw, ah)) = self.shapes.get(&(file.clone(), *base)) else { return };
        let b = self.shapes.get(&(file.clone(), base + 1)).copied();
        let (bw, bh, tb) = match b {
            Some((t, w, h)) if h != 1.0 => (w, h, Some(t)),
            _ => (0.0, 0.0, None),
        };
        let left = match e.int("align").unwrap_or(0) {
            1 => x - ((aw + bw) * 0.5).trunc(),
            2 => x - (aw + bw),
            _ => x,
        };
        // **The box this centres against is not the `.lay`'s `size=100,60`.** `CarLogo.ctr`
        // sets `autosize.value=1` and is not one of §4.62's eight `autosize=0` exceptions, so
        // `Control::computeBox` 0x5253C0 always takes the parts-union branch (0x52540a…0x525516:
        // `[[this+0xF0]+0x38]` nonzero) and never reads `[this+0xE4]`'s literal `size` — from
        // *any* source, the `.lay` block's own `size=100,60` included. `CarLogo.ctr`'s
        // `[state.normal]` draws only `area` (`RECT pos=0,0 size=1,20`), so the true box is 20
        // tall, not 60. Centring on the old, too-tall 60px box put the pair's vertical middle at
        // `426+30=456` — design `y=456`, exactly `bottombar.lay` §7's own top edge — so any art
        // over 0px tall had its lower half painted (then covered by the bar drawn after,
        // `App::fe_sprites`) regardless of the art's real height; the default car's own badge
        // (`Finallogos2.fsh` pair 19, both halves 66×36/67×36, dumped directly) lost its whole
        // `SUPER` line this way (33d21f13). **`box_of` now takes the union unconditionally**
        // (§4.62/§4.64, `layout.rs::box_of`, 2026-09-30) — `h` above is already this widget's
        // true 20px box, so this no longer needs its own `parts_union` call.
        let top = y + ((h - ah) * 0.5).trunc();
        // **A depth mask** (0x4C1BCB 0x4DAA10 … 0x4C1CE0 0x4DAAC0 … 0x4C1D6B / 0x4C1DB2 0x4DAB00):
        // the two logo entries are the stencil — drawn in `0x4D87D0(fade)`, white at the
        // widget's fade (0x4C1C7E, 0x4C1CAC), so they write depth wherever their art's alpha
        // passes the test — and the glint is drawn inside it: the sweep shows **on the logo
        // alone**, not across the screen.
        let mask = super::super::fe_depth::mask_begin();
        let stencil = out.len();
        let (pos, size) = self.place(aspect, left, top, aw, ah);
        out.push(Sprite { texture: ta, pos, size, uv_min: [0.0, 0.0], uv_max: [1.0, 1.0], color: [1.0, 1.0, 1.0, 1.0], rotation: 0.0, pivot: [0.5, 0.5], tri: None, corner_colors: None, depth: None });
        if let Some(tb) = tb {
            let (pos, size) = self.place(aspect, left + aw, top, bw, bh);
            out.push(Sprite { texture: tb, pos, size, uv_min: [0.0, 0.0], uv_max: [1.0, 1.0], color: [1.0, 1.0, 1.0, 1.0], rotation: 0.0, pivot: [0.5, 0.5], tri: None, corner_colors: None, depth: None });
        }
        // The glint, 0x4C1CE0…0x4C1DAF, and it is the **same sweep the header has**
        // (§4.25): the `GLNT` entry of `weeicons.fsh` that the activate looks up by
        // tag at 0x4C13E3, at x = the elapsed tick count (0x4C1D35 stores it in the
        // local the sprite's first argument reads at 0x4C1DA1) and y = the widget's
        // own (0x4C1BBB). One difference: the colour goes through 0x4D87F0 a second
        // time with **0x40** (0x4C1D7E), so the logo's sweep is a quarter as strong as
        // the header's.
        let glint = out.len();
        super::super::fe_depth::apply(&mut out[stencil..glint], mask.stencil);
        self.sweep_glint(i, true, out, aspect, y, 0x40 as f32 / 255.0);
        super::super::fe_depth::apply(&mut out[glint..], mask.inside);
    }

    // `FEKnockoutTrackList::draw` (0x4FA190) is a **seven-slot** strip: the widget's box
    // is divided by the `1/7` at 0x5B7E78 (0x4FA241), and the first `n` slots — `n` from
    // the accessor's vtable `+0x6C`, the opponent count — are filled with the literal
    // `0x80FEDD81` the draw pushes at 0x4FA1FA, which is also what the `.lay` block's
    // own `color` says. The row `Knockout.TrackNumber` is on is redrawn in the menu
    // amber `0x4D87C0` gives (0x4FA296), and half-alpha black rules (`0x4D87E0` at
    // `0x80`) separate the rows and mark **four** columns, at `x + 0x0B`, `x + 0x71`,
    // `x + 0xA4` and `x + 0xCC` (0x4FA35B, 0x4FA39F, 0x4FA3D5, 0x4FA424), each the filled
    // height tall; last, the filled strip is outlined in full-fade black, 0x4D9200 of
    // `0x4D87E0(fade)` over `(x, y, w, n·h/7)` (0x4FA43A…0x4FA45A). (history: `game-history.md` §22.6)
    // A `Knockout.TrackNumber` at or past
    // `n` is put back on row 0 by the draw itself (0x4FA27B…0x4FA28C) — the binding does it.
    pub(in crate::layout) fn draw_knockout_track_list(&self, d: WidgetDraw<'_>, out: &mut Vec<Sprite>) {
        let WidgetDraw { i, x, y, w, h, talpha, aspect, .. } = d;
        let Some(&(rows, current)) = self.ko_strip.get(&i) else { return };
        if rows == 0 || w <= 0.0 || h <= 0.0 {
            return;
        }
        let slot = h / 7.0;
        let filled = slot * rows as f32;
        let half = talpha * 128.0 / 255.0;
        let fill = [0xFE as f32 / 255.0, 0xDD as f32 / 255.0, 0x81 as f32 / 255.0, half];
        out.push(self.quad(aspect, x, y, w, filled, fill));
        if current < rows {
            out.push(self.quad(aspect, x, y + slot * current as f32, w, slot, [1.0, 0xBB as f32 / 255.0, 0.0, talpha]));
        }
        let rule = [0.0, 0.0, 0.0, half];
        for r in 1..rows {
            out.push(self.quad(aspect, x, y + slot * r as f32, w, 1.0, rule));
        }
        for dx in [11.0, 113.0, 164.0, 204.0] {
            out.push(self.quad(aspect, x + dx, y, 1.0, filled, rule));
        }
        let black = [0.0, 0.0, 0.0, talpha];
        for (bx, by, bw, bh) in [(x, y, w, 1.0), (x, y + filled - 1.0, w, 1.0), (x, y, 1.0, filled), (x + w - 1.0, y, 1.0, filled)] {
            out.push(self.quad(aspect, bx, by, bw, bh, black));
        }
    }

    // `FEChronicleMainBoxControl::draw` (0x507990) starts with five bars, in this
    // order, all 454 wide from the widget box's own left edge and all but the outline
    // at half alpha (0x4D87F0 scales by the 0x80 pushed at 0x5079FB, 0x507A62,
    // 0x507AA7 and 0x507AEC):
    //
    // | y | size | what |
    // |---|---|---|
    // | +0x26 | 454×16 | white (0x4D87D0) |
    // | +0x26 | 455×16 | the outline of that bar, black (0x4D87E0 is `alpha << 24`), 0x4D9200 |
    // | +0x10 | 454×20 | 0xBC0000 (0x4D87B0) |
    // | +0x26 | 454×60 | 0xBC0000 |
    // | +0x64 | 454×60 | 0xBC0000 |
    //
    // Then the timeline over them. 0x507B4F walks the years from the accessor's
    // own (`(value − 0x76C) % 100`, so `+0x76C` is 1900), prints each as `"%d"` at
    // `x + col + 0x2D` (0x507BDF), outlines a 90×20 box per year (0x507C1A) and asks
    // 0x507340 for up to three chronicle entries a year to put icons in it — drawn at
    // the end of this method off `chronicle_columns` (§4.122). *(This block said "not
    // drawn … the port has no chronicle year index to walk" until 2026-09-21, ten lines
    // above the code that draws it.)*
    pub(in crate::layout) fn draw_chronicle_main_box(&self, d: WidgetDraw<'_>, out: &mut Vec<Sprite>) {
        let WidgetDraw { e, x, y, talpha, aspect, .. } = d;
        let half = |c: [f32; 3]| [c[0], c[1], c[2], talpha * 128.0 / 255.0];
        let red = [0xBC as f32 / 255.0, 0.0, 0.0];
        out.push(self.quad(aspect, x, y + 38.0, 454.0, 16.0, half([1.0, 1.0, 1.0])));
        let black = [0.0, 0.0, 0.0, talpha];
        for (bx, by, bw, bh) in [(x, y + 38.0, 455.0, 1.0), (x, y + 38.0 + 15.0, 455.0, 1.0), (x, y + 38.0, 1.0, 16.0), (x + 454.0, y + 38.0, 1.0, 16.0)] {
            out.push(self.quad(aspect, bx, by, bw, bh, black));
        }
        out.push(self.quad(aspect, x, y + 16.0, 454.0, 20.0, half(red)));
        out.push(self.quad(aspect, x, y + 38.0, 454.0, 60.0, half(red)));
        out.push(self.quad(aspect, x, y + 100.0, 454.0, 60.0, half(red)));
        // **and the timeline over them**, 0x507B4F. One cell per column, 90 wide at a
        // pitch of 91 and 61 apart down from `+0x26` — the two numbers §4.120's hit
        // test divides by. The year goes in centred (`push 1`, the align, at
        // 0x507BCA) at `x + col + 0x2D` over 0x4DA530 (0x507BF3), and the 90x20
        // outline goes 0x10 below it through 0x4D9200 (0x507C09, 0x507C15 pushes
        // 20.0 and 0x507C1A 90.0). §4.122.
        if let Some(f) = self.font_for(e) {
            let hot = self.cursor.filter(|_| !self.denied).and_then(|(px, py)| chronicle_cell(px, py, x, y));
            // The caption's own font, `Univers7b.ffn` — distinct from the year's `Univers8b.ffn`
            // (`f` above) — 0x507F10's bind, §4.173.
            let cf = self.fonts.get("univers7b.ffn");
            for (col, (year, _)) in self.chronicle_columns.iter().take(5).enumerate() {
                let cx = x + col as f32 * 91.0;
                // the year, centred in its column, and the 90x20 cell 0x10 under it
                // — which lands on the 454x20 bar the draw put at `+0x10` (§4.123)
                self.text(out, aspect, f, &format!("{}", 1900 + year), cx + 45.0, y + 2.0, 0.0, 1, black);
                for (bx, by, bw, bh) in [(cx, y + 16.0, 90.0, 1.0), (cx, y + 35.0, 90.0, 1.0), (cx, y + 16.0, 1.0, 20.0), (cx + 89.0, y + 16.0, 1.0, 20.0)] {
                    out.push(self.quad(aspect, bx, by, bw, bh, black));
                }
                // The caption — "356 ROADSTER NO.1" at 1948, "356" at 1950, and so on — the
                // `фото`-row (kind 0) entry's own name, one column's worth of the FSH pack's
                // `0x6F` text attachment (`nfs_formats::fsh::entry_caption`). Read in full at
                // 0x507C37…0x507D08: centred one pixel right of the year (`+0x2E` against the
                // year's `+0x2D`) and 17px (`0x11`) above the icon row directly under it — the
                // very `y + 38.0` the photo/media rows start at, two lines below — in white
                // tinted by the screen's own fade (0x4D87D0, the same helper the photo icon uses,
                // not the year/box's black 0x4D87E0). §4.173.
                if let Some(cf) = cf
                    && let Some(cap) = self.chronicle_captions.get(col).and_then(|c| c.as_deref())
                {
                    self.text_in(out, aspect, cf, cap, cx + 46.0, y + 21.0, (y + 16.0, 20.0), 0.0, 1, [1.0, 1.0, 1.0, talpha]);
                }
                // and **two** icon cells of 90 x 60, 0x3E apart (0x507DD8), which is
                // where the two 454x60 bars are; the icon goes in at (+1, +1)
                for r in 0..2 {
                    let by = y + 38.0 + r as f32 * 62.0;
                    let on = hot == Some((col, r));
                    if let Some((rest, over)) = self.chronicle_icons.1.get(&(col, r))
                        && let Some(&(tex, aw, ah)) = self.shapes.get(&(self.chronicle_icons.0.clone(), if on { *over } else { *rest }))
                    {
                        let (pos, size) = self.place(aspect, cx + 1.0, by + 1.0, aw, ah);
                        out.push(Sprite { texture: tex, pos, size, uv_min: [0.0, 0.0], uv_max: [1.0, 1.0], color: [1.0, 1.0, 1.0, talpha], rotation: 0.0, pivot: [0.5, 0.5], tri: None, corner_colors: None, depth: None });
                    }
                    for (bx, by, bw, bh) in [(cx, by, 90.0, 1.0), (cx, by + 59.0, 90.0, 1.0), (cx, by, 1.0, 60.0), (cx + 89.0, by, 1.0, 60.0)] {
                        out.push(self.quad(aspect, bx, by, bw, bh, black));
                    }
                }
            }
        }
    }

    // `NFS5.AnimatingPicture`'s own tick, **0x4BD8F0** (§4.53): a frame out of the run
    // its bind read — `data.start_frame` into `[+0x144]`, `data.end_frame` into
    // `[+0x148]`, `data.numticks` into `[+0x154]` (forced to 1 when it is 0) and
    // `data.mindelay` / `data.maxdelay` into `[+0x15C]` / `[+0x160]`.
    //
    // The class alternates between waiting and playing. Idle, it starts once the tick
    // passes `[+0x150] + [+0x158]`, the delay it is sitting out; playing, it runs until
    // the tick passes `[+0x150] + [+0x154]` and then draws a new delay,
    // `mindelay + rand() % (maxdelay - mindelay)` (0x4BD981), and goes back to idle.
    // While it plays the frame is
    // `start + (tick - started) · (end - start) / numticks` clamped to the pair
    // (0x4BD9DD…0x4BDA1E).
    //
    // **All five shipped ones are the same**: `logoAn.fsh`, frames 0…29 over 256 ticks
    // — two seconds at 128 Hz — with `mindelay` and `maxdelay` both 0, so there is no
    // wait at all and the run simply repeats. That is what the port draws, and it is
    // the whole of the class's shipped use.
    //
    // **Position and size, corrected 2026-09-29**: this used to hand-roll its own sprite from
    // the widget's own `.lay` `size=` (`w,h` here) — but `AnimatingPicture.ctr`'s `picture` part
    // carries `size.flags=HIDDEN|READONLY` with no `size.value` at all (a `SHAPE` part with no
    // size override is always drawn at its **art's** size, `controls.md` §4.53/`shape_parts_in`'s
    // own comment) and `pos.value=-(picture.size.x/2),-(picture.size.y/2)` — centred on the
    // widget's own `pos`, not anchored at its top-left. All five shipped ones carry an explicit
    // `size=50,150` in the `.lay` block anyway (`chronicle`/`chroniclepicture`/`chroniclemedia`/
    // `chroniclemovie`/`chroniclemoviemain`, all `ID_ANIMATINGPICTURE` at `pos=590,27`), and the
    // control being `autosize=1` means the original ignores that `size=` outright — `box_of`'s own
    // comment on `Control::getSize` 0x525360 / `computeBox` 0x5253C0: "when \[autosize\] is set the
    // box is the union of the parts... only seven of the seventy shipped templates set it to 0...
    // and only those seven have a `size.value` the original ever evaluates" — `AnimatingPicture`
    // is not one of the seven. Stretching `logoAn.fsh`'s 100×75 frames into the declared 50×150
    // box (this function's old `if w>0.0 {w} else {aw}`) squashed the Porsche crest into a
    // near-invisible vertical sliver — confirmed by screenshot, `RE/reference/2026-09-28/
    // cmp_chronicle.jpg` top right vs. the port's `chronicle.png` before this fix. The general
    // `shape_parts_at`/`template_widget_at` machinery (already used for `NFS5.BOTTOMBARBUTTON`'s
    // own frame-cycling picture parts) already gets both of these right, so this now goes through
    // it with the frame this clock picked, instead of building the sprite by hand.
    pub(in crate::layout) fn draw_animating_picture(&self, d: WidgetDraw<'_>, out: &mut Vec<Sprite>) {
        let WidgetDraw { i, e, x, y, aspect, strings, selected, hovered, .. } = d;
        let a = e.int("start_frame").unwrap_or(0).max(0) as usize;
        let b = e.int("end_frame").unwrap_or(0).max(0) as usize;
        // the widget's own clock (`glints::Anim`, bind 0x4BD8BE, tick 0x4BD8F0): its wait
        // `mindelay + rand() % (maxdelay − mindelay)` when `maxdelay > mindelay`, the run until the
        // tick passes `numticks`, and with `maxdelay` 0 the run simply starts again
        let n = e.int("numticks").filter(|v| *v > 0).unwrap_or(1);
        let lo = e.int("mindelay").unwrap_or(0);
        let hi = e.int("maxdelay").unwrap_or(0);
        let now = self.ticks() as i64;
        let frame = self.step_glint(
            i,
            now,
            || crate::layout::glints::Glint::Anim(crate::layout::glints::Anim::new(0, lo, hi)),
            |g, t, _| match g {
                crate::layout::glints::Glint::Anim(an) => an.step(t, a as i64, b as i64, n, lo, hi),
                _ => a as i64,
            },
        )
        .max(0) as usize;
        let state = self.drawn_state(e, i, selected, hovered);
        self.template_widget_at(out, aspect, TemplateSpot { e, state: &state, x, y }, strings, Some(frame));
    }

    // **None of these four is a registered class.** The only `*Rectangle*` string in
    // the whole executable is `NFS5.GlintyRectangle` (0x5DD847) — there is no
    // `NFS5.Rectangle` and no `NFS5.OutlineRectangle`, and no `NFS5.GLINTYLINE`
    // registration either beyond 0x5222E0's, whose class does nothing but the parts.
    // CONFIRMED by exhaustion: they are drawn by the template and nothing else.
    //
    // Which settles `NFS5.OutlineRectangle`, and the port had it **backwards**:
    // `OutlineRectangle.ctr`'s `area` is the whole box with `color.value=0x8000ff00`
    // and **no flags**, so the block's `color` fills the interior, while `top`,
    // `bottom`, `left` and `right` are one-pixel bars at `0xff000000`
    // `HIDDEN|READONLY` — always **black**. The port was drawing four hairlines in
    // the widget's colour and no fill. All 195 shipped ones carry a colour, and they
    // are fills: 82 a 30 % white wash, 31 fully transparent, 16 half grey, 12 amber,
    // 11 the dark red. `NFS5.BEVELEDOPTIONBOX` is the same shape.
    // The same exhaustion settles four more, 811 widgets between them: neither
    // `REAL.LABEL` (306), `NFS5.PICTURE` (484), `NFS5.NonLocalizedLabel` (11) nor
    // `NFS5.ExtraCircle` (10) is a registered class, so each is its template and
    // nothing else.
    //
    // `Label.ctr` is one `LOCALIZEDTEXT` part at
    // **`pos.value=(0-label.size.width)/2*data.align,0`** in `univers8b.ffn` and
    // `0xffffffff`, all three overridable — and that expression *is* the alignment
    // rule, written out: `align` 0 keeps the position, 1 pulls back half the string's
    // width, 2 the whole width. This port used to reproduce it by anchoring in a box,
    // which only agreed because the box came out zero; now it is the template's own
    // arithmetic over the measured extent. All 306 carry `stringID`, `align` and
    // `foreColor`; all 11 non-localised labels carry `text` and `foreColor`.
    // `NFS5.HEADER` (41) and `NFS5.SUBHEADER` (5) are their template's one
    // `LOCALIZEDTEXT` part as well: `Header.ctr` puts the class at `pos.value=6,4` and
    // the label at `0,0` in `Univers17b.ffn` and `0xffffffff`, and the class's own
    // slot 20 (0x4CAE60) does nothing but bind that part. Its slot 21 (0x4CADC0) loads
    // a glint — see `RE/notes/controls.md` §4.11 — which is not drawn here.
    //
    // Returns whether the widget is **erased** rather than undrawn (the two cases at the end), so
    // the screen loop does not report it as a gap. `first` is `out`'s length on entry — the same
    // value the loop takes before the class match, since nothing is pushed in between.
    pub(in crate::layout) fn draw_template_classes(&self, d: WidgetDraw<'_>, out: &mut Vec<Sprite>) -> bool {
        let WidgetDraw { i, e, x, y, w, h, aspect, strings, selected, hovered, .. } = d;
        let first = out.len();
        let mut closed = false;
        let state = self.state_for(e, i, selected, hovered);
        // **`NFS5.HEADER`'s draw 0x4CAEA0 is a depth mask**: 0x4DAA10 (0x4CAEB6) before its text
        // (0x4DA350 at 0x4CAFD8, or the spaced run 0x522050 at 0x4CB007 while it slides in), so
        // the letters are the stencil, written wherever their glyphs' alpha passes the test; then
        // — only at rest, the fade 0 (0x4CB01C) — 0x4DAAC0 (0x4CB024) and the glint, which lands
        // **on the letters alone**; 0x4DAB00 (0x4CB0B4 / 0x4CB0F9). Off rest the draw leaves by
        // 0x4DA9D0 without the second half (0x4CB0FE), the depth stepped all the same.
        let header = (self.classes[i] == WidgetClass::Header).then(super::super::fe_depth::mask_begin);
        self.template_widget(out, aspect, TemplateSpot { e, state, x, y }, strings);
        // The header's glint, **0x4CB024…0x4CB0F6** — its colour is 0x4D87D0 of
        // the fade, so white at full (§4.25).
        if let Some(m) = header {
            super::super::fe_depth::apply(&mut out[first..], m.stencil);
            let glint = out.len();
            self.sweep_glint(i, false, out, aspect, y, 1.0);
            super::super::fe_depth::apply(&mut out[glint..], m.inside);
        }
        // `NFS5.GLINTYLINE`'s sweep, on top of the bar its template just drew
        // (§4.28, §4.29). The long axis is the one the sweep runs along: `x` when
        // `data.horizontal` is set — the class's own test is `!= 0`, so its 2 counts
        // as set — and `y` when it is not.
        if self.classes[i] == WidgetClass::GlintyLine {
            // The sweep's own timer and draws (`glints::Line`, 0x51FB0A…0x51FC24): a run of
            // `rand() % 3 + 3` pixels a tick in a coin's direction, from one width outside one end
            // to one width past the other, then `rand() % 128` ticks of rest.
            let horizontal = self.attr_num(e, "horizontal").unwrap_or(1.0) != 0.0;
            let len = if horizontal { w } else { h };
            let now = self.ticks() as i64;
            let run = self.step_glint(
                i,
                now,
                || {
                    let short = if horizontal { h } else { w };
                    crate::layout::glints::Glint::Line(crate::layout::glints::Line::new(0, short as i32, len as i64))
                },
                |g, t, _| match g {
                    crate::layout::glints::Glint::Line(l) => l.step(t).map(|p| (p, l.width, l.dir)),
                    _ => None,
                },
            );
            if let Some((along, width, dir)) = run
                && width >= 1
                    && let Some((s, l, c0, c1)) = glint_sweep(len, along as f32, width as f32, dir == 1)
                {
                    let (a, b) = (tint(c0), tint(c1));
                    let (px, py, pw, ph) = if horizontal { (x + s, y, l, 1.0) } else { (x, y + s, 1.0, l) };
                    let pts = [[px, py], [px + pw, py], [px, py + ph], [px + pw, py + ph]];
                    let cols = if horizontal { [a, b, a, b] } else { [a, a, b, b] };
                    self.gouraud(out, aspect, pts, cols);
                }
        }
        // `NFS5.BEVELEDOPTIONBOX` is the one class whose draw is the vtable's own
        // 0x520E50: the template's parts (0x4C8260 at 0x520E5E) and then the shared
        // bevel 0x521050 with a thickness of **3** (0x520EBD), over the widget's box
        // (0x4C8670) in its fade colour. So it is its amber fill and black frame with
        // a sunken bevel inside them, not the fill alone.
        if self.classes[i] == WidgetClass::BeveledOptionBox {
            self.bevel(out, aspect, FeRect::new(x, y, w, h), 3.0);
        }
        // Erased, not undrawn, in two cases the original agrees with:
        //
        // * a box whose every rectangle is **fully transparent** — four of the 362
        //   `NFS5.Rectangle`s carry an alpha of zero;
        // * a label whose `stringID` the shipped table carries **empty** — 12300 and
        //   19809, the two `REAL.LABEL`s of `RE/AUDIT.md` F.
        if out.len() == first
            && let Some(c) = self.controls.get(&e.class)
        {
            let parts = c.state_parts(state);
            let rects = parts.iter().filter_map(|n| c.part(n)).any(|p| p.kind() == nfs_formats::ctr::PartKind::Rect);
            let blank_string = e.string_id().is_some_and(|id| strings.get(id) == Some(""));
            if rects || blank_string {
                closed = true;
            }
        }
        closed
    }
}
