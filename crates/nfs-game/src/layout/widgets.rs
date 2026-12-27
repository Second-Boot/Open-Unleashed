//! One method per widget class — the arms of `LayoutScreen::sprites_reporting`'s class match,
//! moved out of it one at a time (2026-09-21) so that a class's draw and the addresses it was read
//! from sit together and can be found by name.
//!
//! Each arm moved **byte for byte** apart from three mechanical changes: its indentation drops by
//! twelve spaces (it is a method now, not a match arm inside a loop), the labelled break out of
//! the arm becomes `return`, and the arm's mutable borrow of the screen's sprite list becomes the
//! `out` parameter, which is already a `&mut Vec<Sprite>`. The
//! comment block that stood above the arm stands above the method. Every move is checked against
//! 97 golden screenshots of the shipped layouts, byte for byte.
use super::text_draw::TextBox;
use super::*;
mod combo;
mod pictures;
mod movies;
mod boxes;

/// Everything one widget's draw reads from the loop in `sprites_reporting`: which widget, where
/// it is this frame (transition offset included) and how big, the transition alpha, and the
/// screen-wide inputs the loop was called with.
#[derive(Clone, Copy)]
pub(super) struct WidgetDraw<'a> {
    pub(super) i: usize,
    pub(super) e: &'a nfs_formats::lay::Element,
    pub(super) x: f32,
    pub(super) y: f32,
    pub(super) w: f32,
    pub(super) h: f32,
    pub(super) talpha: f32,
    pub(super) aspect: f32,
    pub(super) strings: &'a Strings,
    pub(super) selected: Option<usize>,
    pub(super) hovered: Option<usize>,
    pub(super) accessor: &'a dyn Fn(&str) -> Option<String>,
}

/// The `FETrackSmall2dSpline::update` cycle (0x4FCB40…0x4FCBA9): `elapsed` is
/// `TIMER_getTicks() − [+0xD6C]` in 128 Hz ticks; the shown event is `elapsed / 256` (restarting
/// at 0 past the count, 0x4FCBC9) and the fade is `m*8` for `m = elapsed % 256 < 0x20`,
/// `0x7FF − m*8` for `m > 0xE0`, else the previous value, which holds 0xF8 (the ramp's value at
/// `m = 0x1F`). Returns (event index, fade 0..=0xFF).
pub(super) fn track_cycle(ticks: u32, count: usize) -> (usize, u32) {
    let cur = (ticks / 256) as usize % count.max(1);
    let m = ticks % 256;
    let ramp = if m < 0x20 {
        m * 8
    } else if m > 0xE0 {
        0x7FF - m * 8
    } else {
        0xF8
    };
    (cur, ramp)
}

impl LayoutScreen {
    // `FEGouraudIndicatorBar::draw` (0x4CA690) asks its source for a number, then at
    // 0x4CA71A picks the span it paints: with `goingleft` clear it is `0 ..= value`,
    // and with it set `100 - value ..= 100`, so the mirrored column of the car-compare
    // screen fills from its right edge. The value is a per cent because the widget's
    // own colour stops are named `c0`, `c50` and `c100`.
    pub(super) fn draw_gouraud_indicator_bar(&self, d: WidgetDraw<'_>, out: &mut Vec<Sprite>) {
        let WidgetDraw { i, e, x, y, w, h, aspect, .. } = d;
        let Some(&value) = self.bars.get(&i) else { return };
        let value = value.clamp(0, 100) as f32;
        let going_left = e.get("goingleft").is_some_and(|v| v.trim() != "0");
        let (lo, hi) = if going_left { (100.0 - value, 100.0) } else { (0.0, value) };
        if hi <= lo {
            return;
        }
        // The three stops are the colour at 0, 50 and 100 per cent of the **box**, not
        // of the filled part, and the span really is split at fifty: the shared bar
        // painter **0x521CB0** draws it as two gouraud pieces, `c0`→`c50` up to the
        // 50.0f at [0x5B251C] and `c50`→`c100` past it, each clamped to the filled
        // part (0x521D5A…0x521E3D). CONFIRMED against 0x4CA690, which hands 0x521CB0
        // the box, the span and the three colours, and against the bind 0x4CA1C0.
        //
        // One rule the shipped screens never exercise, kept because it is the class's:
        // if the widget gives **no `c50`** the bind promotes the third stop into the
        // second and clears the third (0x4CA227…0x4CA23D), and 0x521CB0's `test ebx,
        // ebx` at 0x521CE1 then takes the two-stop path, blending its own midpoint
        // with `0x4D8850(c0, c100, 0x80)` — half way. All 42 shipped bars carry all
        // three, so this is the port being right rather than lucky.
        let stop = |k: &str| e.color(k).map(tint);
        let c0 = stop("c0").unwrap_or([1.0; 4]);
        // the promotion: no `c50` and the third stop becomes the second, leaving two
        let (c50, c100) = match (stop("c50"), stop("c100")) {
            (Some(a), Some(b)) => (a, Some(b)),
            (None, Some(b)) | (Some(b), None) => (b, None),
            (None, None) => (c0, None),
        };
        let at = |p: f32| -> [f32; 4] {
            // two stops left: one ramp end to end, which is what blending the middle
            // one half way (`0x80`) comes to
            let Some(c100) = c100 else {
                return std::array::from_fn(|j| c0[j] + (c50[j] - c0[j]) * (p / 100.0));
            };
            let (a, b, t) = if p < 50.0 { (c0, c50, p / 50.0) } else { (c50, c100, (p - 50.0) / 50.0) };
            std::array::from_fn(|j| a[j] + (b[j] - a[j]) * t)
        };
        // 41 of the 42 shipped bars carry `hasshadow=1` and the template's own value
        // is 1, so all but the one with an empty value throw a shadow (§4.79)
        let shade = (self.attr_num(e, "hasshadow").unwrap_or(0.0) != 0.0).then_some(going_left);
        self.gouraud_bar(out, aspect, FeRect::new(x, y, w, h), lo, hi, &at, shade);
    }
}

/// How much of `FeComboBox`'s draw (0x4C5810) follows the value: see [`LayoutScreen::combo_value`].
#[derive(Clone, Copy, PartialEq, Eq)]
enum ComboTail {
    /// nothing (the port has no font for the value)
    Stop,
    /// the glass / raised bevel only — the `nolabel == 4` arm (0x4C5DBC…0x4C5E6F)
    Glass,
    /// the common tail 0x4C623F: glass / bevel, then the outline (0x4C637F…0x4C64F6)
    Full,
}

impl LayoutScreen {
    // A `NFS5.GOTOBUTTON` is a **dark-red pill with white text**, not red text on
    // nothing. `GoToButton.ctr` says so outright and every one of the 153 shipped
    // buttons carries the colour:
    //
    // * `[state.normal] parts=bg,label,mediumlabel,smalllabel,data`, and `bg` is a
    //   RECT at `1,1` sized `data.width-2,data.height-2` filled with `data.maincolor`
    //   — whose default is `0xFFBC0000` and whose value in the files is that same dark
    //   red on 150 of the 153 (two carry `0x00000000`, which is transparent);
    // * `[state.selected]` and `[state.hover]` swap `bg` for `hoverbg`, the same
    //   rectangle filled with `data.hovercolor` — default `0xffffBB00`, amber. That is
    //   what the original highlights with, so this port no longer has to invent one;
    // * the caption is drawn **three times**, at three places in three fonts, and
    //   `data.medium` picks which one is opaque: `label` at `5,2` in `Universc11b` is
    //   `data.medium?0x00000000:0xffffffff`, `mediumlabel` centred in
    //   `Universc11m` is `(data.medium&1)?0xffffffff:0x00000000`, and `smalllabel` in
    //   `univers8b` — at `5,2` when `medium&4`, centred otherwise — is
    //   `(data.medium&4)?0xffffffff:(data.medium&2)?0xffffffff:0x00000000`. The
    //   shipped `medium` values are 0 (96), 1 (50) and 4 (6).
    //
    // An alpha of zero is invisible, which is how two of the three labels stay out of
    // the way; `BottomBarButton.ctr`'s labels, which really are coloured, all carry a
    // `0xff` alpha instead.
    //
    // Its draw, **0x4C90C0**, puts three more things round that pill, and this port
    // now draws two of them (`RE/notes/controls.md` §4.22). In order:
    //
    // * `dropshadow == 2` — six of the 153 — gets **0x521900** *under* the parts
    //   (0x4C914A). Not reversed, so not drawn;
    // * the template's parts, through 0x4C8260 (0x4C918E);
    // * the **bevel** 0x521050 with a thickness of 3 (0x4C91E4) — ungated: every
    //   button that is fully shown and not mid-transition gets it;
    // * `dropshadow == 1` — the template's own default, and what 132 of the 153 carry
    //   — gets the **drop shadow** 0x520F00 at an offset of (4, 4) (0x4C91FE).
    //
    // `dropshadow` reaches two separate bytes: 1 sets `[this+0x14C]` and 2 sets
    // `[this+0x14D]` (0x4C8F8C…0x4C8FBA), which is why the two are different draws.
    pub(super) fn draw_goto_button(&self, d: WidgetDraw<'_>, out: &mut Vec<Sprite>) {
        let WidgetDraw { i, e, x, y, w, h, aspect, strings, selected, hovered, .. } = d;
        let state = self.state_for(e, i, selected, hovered);
        // `dropshadow == 2` — six of the 153 — gets **0x521900** *under* the parts
        // (0x4C914A), and that is `0x4D96B0(x+1, y+1, w−2, h−2, …)` with the four
        // corners **bright, dark, bright, dark** — 0xFFE00C0C at the left edge and
        // 0xFF820000 at the right (0x52192B…0x52195D), a horizontal red ramp inset by
        // a pixel. Which corner each colour belongs to is settled by 0x4D96B0 itself:
        // it lays the four vertices out (x, y), (x+w, y), (x+w, y+h), (x, y+h) and
        // copies the colours in the order c0, c1, c3, c2 (0x4D973C…0x4D97AF), so the
        // argument order is upper-left, upper-right, **bottom-left**, bottom-right.
        if self.attr_num(e, "dropshadow") == Some(2.0) {
            let (l, r) = (tint([0xe0, 0x0c, 0x0c, 0xff]), tint([0x82, 0, 0, 0xff]));
            let (x0, y0, x1, y1) = (x + 1.0, y + 1.0, x + w - 1.0, y + h - 1.0);
            self.gouraud(out, aspect, [[x0, y0], [x1, y0], [x0, y1], [x1, y1]], [l, r, l, r]);
        }
        self.template_widget(out, aspect, TemplateSpot { e, state, x, y }, strings);
        if self.pressed_on(i, hovered) {
            self.bevel(out, aspect, FeRect::new(x, y, w, h), 3.0);
        } else if self.attr_num(e, "dropshadow") == Some(2.0) {
            // the six `dropshadow == 2` buttons take 0x521970 instead (0x4C9291) —
            // §4.77's raised bevel, thickness 3
            self.bevel_up(out, aspect, FeRect::new(x, y, w, h), 3.0);
        } else {
            // and the second half of the tail (0x4C923F…0x4C92D9): a button that is
            // **not** pressed takes the inset highlight 0x521810 over its own box —
            // unless `[this+0x14D]`, `data.dropshadow == 2`, which sends it to
            // 0x521970 instead (0x4C9291). Six of the 153 go that way; the other 147
            // get this. §4.75.
            self.glass(out, aspect, FeRect::new(x, y, w, h), &tint);
        }
        if self.attr_num(e, "dropshadow") == Some(1.0) {
            self.drop_shadow(out, aspect, FeRect::new(x, y, w, h), 4.0, 4.0);
        }
        // **and the last of 0x4C90C0's tail.** A button that is **hovered**
        // (0x4C92DE → 0x4C7C90, `[this+0x10C] & 4` — bit 2 of the state mask, §4.109,
        // where this note used to say "selected") and carries `data.dropshadow == 2`
        // (`[this+0x14D]`, 0x4C92E7) gets a one-pixel outline around its own box in
        // **white at the widget's fade** — 0x4D87D0 at 0x4C92F6 through the four-bar
        // 0x4D9200 at 0x4C932F. Six buttons can ever show it, the same six §4.77's
        // raised bevel belongs to. §4.99.
        if hovered == Some(i) && self.attr_num(e, "dropshadow") == Some(2.0) {
            let white = tint([0xff, 0xff, 0xff, 0xff]);
            for (bx, by, bw, bh) in [(x, y, w, 1.0), (x, y + h - 1.0, w, 1.0), (x, y, 1.0, h), (x + w - 1.0, y, 1.0, h)] {
                out.push(self.quad(aspect, bx, by, bw.max(1.0), bh.max(1.0), white));
            }
        }
        // **The stems** (0x4C9341…0x4C93D9), the thin verticals that hang off the ends
        // of a menu button and join it to the next: two calls to the one-bar primitive
        // 0x4D9280, each **one pixel wide**, at the button's left edge and at
        // `left + width` (0x4C93B4 differences the box and adds the widget's own x
        // back), starting at the widget's `y` and running
        // `stemleftheight + height` / `stemrightheight + height` down — the draw
        // spells that `stem − box.top + box.bottom` (0x4C9362, 0x4C939B). The colour
        // is 0x4D87E0 of the fade, which is `fade << 24`: **black**.
        //
        // They are drawn when `[this+0x150]` is set, and the activate (0x4C9030) sets
        // it exactly when `data.glintybox` is not −1 (0x4C9048). None of the 153
        // shipped buttons carries −1 — 66 carry 1, 40 carry 2, 35 carry 5 and 12
        // leave it empty, which is the template's own 1 — so all of them have stems.
        //
        // `[this+0x150]` is not a flag, though: it is a **glinty rectangle of the
        // button's own box** (§4.60), and the button's draw paints it at 0x4C9461 — a
        // black one-pixel outline and §4.27's corner flourish. It is not drawn here
        // because 0x51FDE0 returns at once unless a device byte is set, and which way
        // that falls needs the original running (`RE/AUDIT.md` §E).
        // `stemleftheight` and `stemrightheight` default to 0, and 0 still draws: the
        // bar is then the button's own height.
        if self.attr_num(e, "glintybox").unwrap_or(1.0) != -1.0 {
            let stem = tint([0, 0, 0, 0xff]);
            let at = |k: &str| self.attr_num(e, k).unwrap_or(0.0) as f32 + h;
            out.push(self.quad(aspect, x, y, 1.0, at("stemleftheight"), stem));
            out.push(self.quad(aspect, x + w, y, 1.0, at("stemrightheight"), stem));
        }
        // and the glinty box itself, which is the last thing the draw does (0x4C9461)
        self.glinty_box(d, out, tint);
    }

    // Two more that are only their template, and both had their caption in the wrong
    // place because the template puts it relative to a **part**, which needs the
    // measured extents of §2:
    //
    // * `BottomBarButton.ctr` (22): `label` sits at `picture.size.width+data.space,8`
    //   — to the right of the `logoAn.fsh` icon the button carries as `startframe`,
    //   by the block's own `space`, and eight pixels down. `bg` is `0x00000000`, so
    //   there is no bar behind it;
    // * `Graphic Tab Button.ctr` (5): `label` is
    //   `((selectedbg.size.width-label.size.width)/2)+data.textoffsetx,data.textoffsety`
    //   — centred over the tab's own highlight art and then nudged by the two offsets
    //   the block carries (`textoffsetx` is 24, 3, 0, −1 and −22 on the five shipped tabs).
    pub(super) fn draw_bar_or_graphic_tab(&self, d: WidgetDraw<'_>, out: &mut Vec<Sprite>) {
        let WidgetDraw { i, e, x, y, aspect, strings, selected, hovered, .. } = d;
        let state = self.state_for(e, i, selected, hovered);
        let frame = (self.classes[i] == WidgetClass::BottomBarButton).then(|| self.bar_button_frame(e, self.widget_disabled(i), hovered == Some(i), self.pressed_on(i, hovered))).flatten();
        let first = out.len();
        self.template_widget_at(out, aspect, TemplateSpot { e, state, x, y }, strings, frame);
        if e.class != "NFS5.BOTTOMBARBUTTON" {
            return;
        }
        // **`NFS5.BOTTOMBARBUTTON`'s draw 0x4C9B30 is a depth mask with a hover glint in it**
        // (read 2026-09-27): the icon (`[+0x178]`, 0x4C9C1A) first, outside it; 0x4DAA10
        // (0x4C9C22); the caption — the part of the state, `[+0x174]` disabled, `[+0x170]`
        // hovered, `[+0x16C]` otherwise, painted through its vtable +0x14 (0x4C9C5A) — as the
        // stencil; 0x4DAAC0 (0x4C9C5D); then, only while the button is hovered (0x4C7C90), not
        // disabled (0x4C7E40), not hidden (0x4C7ED0), at rest (0x4C8820 = 0) and 0x4E35C0 false,
        // the `weeicons.fsh` `GLNT` entry the bind looked up (0x4C95E4…0x4C95FE → `[+0x1DC]`) at
        // x = the ticks since the sweep started, y = the button's own, in 0x4D87D0 of the fade
        // (0x4C9D40…0x4C9D65); 0x4DAB00. Its timer (`[+0x276]` running, `[+0x278]` stamp,
        // `[+0x27C]` wait) is the car logo's: a wait of `rand() % 128` (0x4C9D1A, the bind's
        // 0x4C9616), a run of 640 ticks (0x4E3550) — `glints::Sweep` with `logo` — and it only
        // moves while those gates pass. So the sweep shows on the caption's letters alone.
        // 0x4C9616 is this class's own INUSE activate (its slot list carries 21, `controls.md`
        // §1350, the same slot the other four `activate_glints` rows answer), so *within its own
        // screen* it belongs in that same widget-order pass, not on the first hovered draw —
        // `LayoutScreen::activate_glints` now makes the four `NFS5.BOTTOMBARBUTTON` sweeps there
        // (`Sweep::new(0, true)`, the car logo's convention) instead of lazily on first hover.
        // *(Tried and reverted 2026-09-28, moving only this one call: the bottom bar was still a
        // second, known-late offender then — `main.rs` built it after the target screen's own
        // load (`bar_oval.rs`'s marker) — so the four buttons' activates still landed after the
        // target screen's, and every later screen's `crt_rand()` draws shifted by four calls that
        // had not shifted before (48/97 goldens differed). Fixed together with that marker:
        // `open_layout` and the `--layout` start-up path now build the bar — and so bind these
        // four sweeps — before loading the opened screen, matching 0x4D3420's own order (the bar's
        // constructor 0x4D7E70 at 0x4D39C4, the first layout 0x4D67D0 only after).)*
        let rects = self.state_rects(e, state).len();
        let shapes = self.shape_parts_at(e, state, frame).into_iter().filter(|(_, _, f, n, _)| self.shapes.contains_key(&(f.clone(), *n))).count();
        let mask = super::fe_depth::mask_begin();
        let caption = (first + rects + shapes).min(out.len());
        // **A disabled button's icon is drawn at half alpha.** The colour 0x4C9C1A hands
        // 0x4D9AF0 is 0x4D87F0(0x4D87D0(fade), k) — white at the fade's alpha, scaled by
        // `k / 255` — where 0x4C9BBA…0x4C9BC9 make `k` **0x80** when 0x4C7E40 (disabled, or the
        // screen covered) holds and 0xFF otherwise (`neg al; sbb eax, eax; and al, 0x81;
        // add eax, 0xFF`). Over the bar's black that is the dim RACE and the dark back arrow of
        // the main menu and the garage, both `canplaygame` 0 / no history to go back to.
        if self.widget_disabled(i) {
            let icons = (first + rects).min(caption);
            for s in &mut out[icons..caption] {
                s.color[3] = s.color[3] * 128.0 / 255.0;
            }
        }
        super::fe_depth::apply(&mut out[caption..], mask.stencil);
        if hovered == Some(i) && state != "disabled" && self.widget_progress() * 255 / TRANS_FULL == 0 {
            let glint = out.len();
            self.sweep_glint(i, true, out, aspect, y, 1.0);
            super::fe_depth::apply(&mut out[glint..], mask.inside);
        }
    }

    // The same shape three more times, 19 widgets: a `0xFFBC0000` box inside four
    // one-pixel black bars, with a white caption. `Tab Button.ctr` puts its
    // `LOCALIZEDTEXT` at `5,2` in `Universc11b.ffn` and swaps `bg` for `hoverbg`
    // (`0xffffbb00`) when it is the open tab; `CameraSelect.ctr` centres a `TEXT`
    // part in `Univers7b.ffn` — the camera number the block carries as `text` — and
    // `CameraPicture.ctr` adds `optart.fsh` entry `data.picturenum` over the box.
    pub(super) fn draw_tab_or_camera(&self, d: WidgetDraw<'_>, out: &mut Vec<Sprite>) {
        let WidgetDraw { i, e, x, y, w, h, talpha, aspect, strings, selected, hovered, .. } = d;
        let state = self.state_for(e, i, selected, hovered);
        // **`NFS5.CAMERAPICTURE` draws a part no state lists.** Its bind 0x4BF81E
        // looks `"shp"` up by name (0x525620, 0x525600) and keeps its art in
        // `[this+0x14C]` (0x4BF849), and the draw puts it at the widget's own place
        // through 0x4D9B30 (0x4BFA9B) **before** it runs the template's parts
        // (0x4BFAA6). `CameraPicture.ctr` gives `shp` `shapePathName=optart.fsh` and
        // `shapeIndex=data.picturenum`, and it is in none of the six state lists — so
        // the part walk never reaches it and only this arm can. `cameras.lay`'s four
        // widgets carry `picturenum` 1…4. §4.129.
        if self.classes[i] == WidgetClass::CameraPicture
            && let Some(n) = self.attr_num(e, "picturenum")
            && let Some(&(tex, aw, ah)) = self.shapes.get(&(CAMERA_PICTURES.to_string(), n.max(0.0) as usize))
        {
            let (pos, size) = self.place(aspect, x, y, aw, ah);
            out.push(Sprite { texture: tex, pos, size, uv_min: [0.0, 0.0], uv_max: [1.0, 1.0], color: [1.0, 1.0, 1.0, talpha], rotation: 0.0, pivot: [0.5, 0.5], tri: None, corner_colors: None, depth: None });
        }
        self.template_widget(out, aspect, TemplateSpot { e, state, x, y }, strings);
        if self.classes[i] == WidgetClass::TabButton {
            self.glinty_box(d, out, tint);
        }
        // The tab buttons' draw 0x4D0350 draws the parts first (0x4D036D) and then,
        // **when `data.dropshadow` is set** (`[this+0x144]`, bound at 0x4D00E0), the
        // bevel 0x521050 over its own box with a thickness of 3 — that in the steady
        // state, 0x4D0440; a tab that is still fading gets 0x520F00 with (4, 4)
        // instead, at 0x4D048D, which this port has no transition state to reach.
        // `Tab Button.ctr` carries `dropshadow.value=1` `HIDDEN|READONLY`, so all 11
        // get it; `Graphic Tab Button.ctr` carries 0, so none of its 5 do.
        //
        // The two camera classes have draws of their own and both end the same way,
        // with the bevel and **no** `dropshadow` to gate it — only the two visibility
        // tests every caller makes. `NFS5.CAMERASELECT` (0x4BF610) gives it the
        // widget's own box (0x4BF69D…0x4BF6CA); `NFS5.CAMERAPICTURE` (0x4BFA20) gives
        // it a fixed **15 x 13**, the two float constants 0x41700000 and 0x41500000
        // pushed at 0x4BFAC8 and 0x4BFACD.
        // **A tab button at rest gets the drop shadow, not nothing.** 0x4D03D6 gates
        // the whole tail on `data.dropshadow`; then 0x4D03E6 asks 0x4C7CB0 — hovered
        // with the button held (§4.55) — and 0x4D03F1 asks 0x4C7E40, which is
        // `isDisabled` and **not** "transitioning" as this comment used to say. The
        // pressed, enabled tab gets the bevel at 0x4D0440; every other tab gets
        // 0x520F00 with (4, 4) at 0x4D044A. `Tab Button.ctr` carries
        // `dropshadow.value=1 HIDDEN|READONLY`, so all 11 have one.
        if self.classes[i] == WidgetClass::TabButton
            && self.attr_num(e, "dropshadow").is_some_and(|v| v != 0.0)
            && !self.pressed_on(i, hovered)
        {
            self.drop_shadow(out, aspect, FeRect::new(x, y, w, h), 4.0, 4.0);
        }
        // All three end the same way: pressed takes §4.21's bevel, anything else
        // takes the inset highlight 0x521810 over the same box — 0x4D04A8 for a tab
        // (still inside `data.dropshadow`'s own gate at 0x4D03D6), 0x4BF711 for
        // `NFS5.CAMERASELECT` and 0x4BFB0B for `NFS5.CAMERAPICTURE`, whose box is the
        // fixed 15 x 13 either way. §4.75.
        let down = self.pressed_on(i, hovered);
        match e.class.as_str() {
            "NFS5.TABBUTTON" if self.attr_num(e, "dropshadow").is_some_and(|v| v != 0.0) => {
                if down {
                    self.bevel(out, aspect, FeRect::new(x, y, w, h), 3.0);
                } else {
                    self.glass(out, aspect, FeRect::new(x, y, w, h), &tint);
                }
            }
            "NFS5.CAMERASELECT" => {
                if down {
                    self.bevel(out, aspect, FeRect::new(x, y, w, h), 3.0);
                } else {
                    self.glass(out, aspect, FeRect::new(x, y, w, h), &tint);
                }
            }
            "NFS5.CAMERAPICTURE" => {
                if down {
                    self.bevel(out, aspect, FeRect::new(x, y, 15.0, 13.0), 3.0);
                } else {
                    self.glass(out, aspect, FeRect::new(x, y, 15.0, 13.0), &tint);
                }
            }
            _ => {}
        }
    }
}

impl LayoutScreen {
    // the screen itself: a full-screen fill
    pub(super) fn draw_screen_fill(&self, d: WidgetDraw<'_>, out: &mut Vec<Sprite>) {
        let WidgetDraw { e, aspect, .. } = d;
        // **The screen's own `color` is dead**, and the template says so rather than
        // the port guessing it: `Black Screen 640x480.scr` gives the class one drawn
        // part, `[part.canvas]`, a `RECT` at `0,0` sized
        // `control.size.width,control.size.height` — `size.value=640,480` — whose
        // `color.value` is the literal **`0xff000000`**, and its `data` part's
        // `attributes.value` is exactly `screen,room,callbacklist,musicfile,
        // canplaygame`. `color` is not among them, so the `0xff0000ff` and
        // `0xff004080` three of the 98 shipped `[section.0]` blocks carry are editor
        // leftovers that nothing reads. CONFIRMED, where this used to be an
        // approximation argued from the files looking the same.
        //
        // Only the bottom-most screen fills, and only when there is nothing behind it:
        // a screen with a 3D room behind it (`RE/notes/frontend-3d.md`) would
        // otherwise paint the room out. That part is still the port's own rule —
        // `Window::load` builds the descriptor at `[window+0x11C]` (0x52862F) and
        // binds it (0x528651), but the widget loop starts at **section 1** and
        // `Window::draw` walks `[window+0x10C]` alone, so nothing in the window paints
        // this canvas.
        if self.background.is_none() && !self.overlay {
            let c = self
                .controls
                .get(&e.class)
                .and_then(|c| c.part("canvas"))
                .and_then(|p| p.value("color"))
                .and_then(parse_color)
                .map(tint)
                .unwrap_or([0.0, 0.0, 0.0, 1.0]);
            out.push(self.quad(aspect, 0.0, 0.0, DESIGN.0, DESIGN.1, c));
        }
    }

    // Every class without a method of its own: the art its template places, else the
    // widget's own picture, then its string or accessor value. Returns whether the widget
    // is erased rather than undrawn — the blank-string case near the end.
    pub(super) fn draw_default(&self, d: WidgetDraw<'_>, out: &mut Vec<Sprite>) -> bool {
        let WidgetDraw { i, e, x, y, w, h, aspect, strings, selected, hovered, accessor, .. } = d;
        let mut closed = false;
        // Not drawn here: the template's `RECT` parts. They are the widget's regions,
        // not its paint — `GoToButton.ctr`'s `bg` is `data.maincolor` over the whole
        // box, which is the colour the button's *text* uses, and filling it puts a
        // solid red bar behind every label on `QuickRace.lay`. A class that really is
        // a box draws its rects from its own arm, as `NFS5.CONTROLLERSETUP` does.
        // the art the widget's class template carries, at the places the template puts
        // it — `NFS5.CARSETTINGBUTTON`'s arrows, the popup circles, the tab buttons — from
        // the part list of the state the widget is in **now**: every class that reaches this
        // arm and whose states list different art draws through 0x4C8260 → 0x525830 —
        // `NFS5.CARSETTINGBUTTON` (slot 15 of 0x5B5970 is 0x4C8260: `picnonsel` / `picsel` on
        // hover / `picseldown` focused), `NFS5.PLAYERDRIVERPICTURE` (0x4CF7C0 → 0x4CF7CE),
        // `NFS5.CHRONICLESLIDER` (0x4C8260) and the pure-template `NFS5.POPUPCIRCLE` (the base
        // draw 0x520E50 → 0x520E5E). Until 2026-09-27 this took the `.lay` block's `state=`,
        // so no car-setting arrow ever showed its hover or pressed art.
        let mut from_template = false;
        for (px, py, file, index, flip) in self.shape_parts_at(e, &self.drawn_state(e, i, selected, hovered), None) {
            let Some(&(tex, aw, ah)) = self.shapes.get(&(file, index)) else { continue };
            let (pos, size) = self.place(aspect, x + px, y + py, aw, ah);
            let (u0, u1) = if flip & 1 != 0 { (1.0, 0.0) } else { (0.0, 1.0) };
            let (v0, v1) = if flip & 2 != 0 { (1.0, 0.0) } else { (0.0, 1.0) };
            out.push(Sprite { texture: tex, pos, size, uv_min: [u0, v0], uv_max: [u1, v1], color: [1.0, 1.0, 1.0, 1.0], rotation: 0.0, pivot: [0.5, 0.5], tri: None, corner_colors: None, depth: None });
            from_template = true;
        }
        // anything with a picture draws it; anything with a string draws that.
        // Only when the class template placed none — otherwise the same art twice.
        if !from_template
            && let Some((file, index)) = e.shape()
            && let Some(&(tex, aw, ah)) = self.shapes.get(&(file.to_string(), index))
        {
            // A picture is drawn at its art's own size: every piece of the oval frames
            // carries `size=50,150` in the file while the `.fsh` entries are 256×256,
            // 89×82 … and each entry's own signed offset is exactly minus the widget's
            // `pos` (`CnstLyr.fsh` entry 4 is at (−131, −120), its widget at 131,120).
            // HIGH, from the data.
            let (pos, size) = self.place(aspect, x, y, aw, ah);
            // `flip` mirrors the art: bit 0 in x, bit 1 in y. The attribute is the `SHAPE`
            // part's int property (`[part+0x12C]`, built at 0x52AA4E over the whole signed
            // range 0x80000000…0x7FFFFFFF); the part's draw 0x4E6F60 hands `[part+0x164]` to
            // 0x4D9AF0 → 0x4D9B30, which tests `flip & 1` (0x4D9C79) for the u pair and
            // `flip & 2` (0x4D9CA8) for the v pair — bits, not a 0…3 value, so the three
            // `flip=-1` corners (`firstlicense`, `levelbadge`, `teamprofile`, `FDmaps.fsh` at
            // 470,275) mirror in both, like the `flip=3` corners elsewhere. *(Until 2026-11-17
            // the port clamped −1 to 0 and drew that corner unmirrored, a grey block right of
            // the oval.)*
            let flip = e.int("flip").unwrap_or(0);
            let (u0, u1) = if flip & 1 != 0 { (1.0, 0.0) } else { (0.0, 1.0) };
            let (v0, v1) = if flip & 2 != 0 { (1.0, 0.0) } else { (0.0, 1.0) };
            out.push(Sprite { texture: tex, pos, size, uv_min: [u0, v0], uv_max: [u1, v1], color: [1.0, 1.0, 1.0, 1.0], rotation: 0.0, pivot: [0.5, 0.5], tri: None, corner_colors: None, depth: None });
        }
        // `NFS5.PLAYERDRIVERPICTURE`'s draw **0x4CF7C0**, after the template's picture
        // (0x4C8260): the box is `0x4C8670`'s — this class autosizes (§4.62), so it is the
        // union of its parts, the 54×64 `ALLdrivr.fsh` entry, and not the `size=50,150` the
        // `.lay` blocks carry (which the port drew the shadow over until 2026-09-25).
        //
        // 1. `[0x5D8F2C] == data.ournumber` (0x4CF83B; `[this+0x140]`, bound at 0x4CF7A8): the
        //    chosen picture's frame 0x521B60 with a thickness of **5** (0x4CF84B).
        // 2. pressed (0x4CF886 0x4C7C90, 0x4CF88F 0x5299C0): the bevel 0x521050 with 3, and
        //    the draw ends (0x4CF8DE).
        // 3. otherwise, unless it is the chosen one (0x4CF8E1), the drop shadow 0x520F00 with
        //    (4, 4) at 0x4CF92A. §4.126, §4.162.
        if e.class == "NFS5.PLAYERDRIVERPICTURE" {
            let (bw, bh) = self.box_hit(e);
            let chosen = self.attr_num(e, "ournumber").unwrap_or(0.0) as i32 == self.driver_picture;
            if chosen {
                self.picture_frame(out, aspect, FeRect::new(x, y, bw, bh), 5.0);
            }
            if self.pressed_on(i, hovered) {
                self.bevel(out, aspect, FeRect::new(x, y, bw, bh), 3.0);
            } else if !chosen {
                self.drop_shadow(out, aspect, FeRect::new(x, y, bw, bh), 4.0, 4.0);
            }
        }
        if code_placed(&e.class) {
            return closed;
        }
        let Some(f) = self.font_for(e) else { return closed };
        // (A `NFS5.ComboBoxSlider` never reaches here — §4.14 gave it its own arm,
        // which places its value the way the code does, at `x + width - 12`.)
        // an accessor watch shows a value, everything else its own `stringID`
        // case-insensitively: the class is `NFS5.AccessorWatch` on most screens but
        // `NFS5.WORDWRAPACCESSORWATCH` where the text has to wrap, and a `contains`
        // that respected case never matched the second one
        let text = if e.class.to_ascii_lowercase().contains("accessorwatch") {
            match e.get("accessor").filter(|a| !a.is_empty()).and_then(accessor) {
                Some(v) => v,
                None => return closed,
            }
        } else if let Some(t) = e.get("text").filter(|t| !t.is_empty()) {
            // a literal string in the file rather than a `FEStrings` id.
            // `Non-Localized Label.ctr` is nothing but a `TEXT` part whose `text.value`
            // is the placeholder "Put Text Here", which the widget's own `text` key
            // replaces — `audioreal.lay`'s per-cent signs are `text=%`.
            t.to_string()
        } else {
            // `stringID=0` is the shipped "Hello, World!" placeholder (marked DO NOT
            // TRANSLATE in `FEStrings.csv`): those widgets get their text from code.
            match e.string_id().filter(|id| *id != 0).and_then(|id| strings.get(id)) {
                Some(t) if !t.is_empty() => t.to_string(),
                // the table **has** the id and its text is blank: the shipped
                // `FEStrings.csv` leaves 11110, 12300 and 19809 empty in every
                // language column, so those four widgets draw nothing in the original
                // too. Erased, not undrawn.
                Some(_) => {
                    closed = true;
                    return closed;
                }
                None => return closed,
            }
        };
        // `FEWordWrapControl::bind` **0x522860** sprintfs the widget's own `stringID`
        // text against the player's own name unconditionally, on every instance of the
        // class — not through an `accessor=` attribute a `.lay` block carries (none of
        // the four shipped `NFS5.WORDWRAPCONTROL` blocks has one): 0x5228ff calls
        // **0x501270**, which answers `[0x691DC8]` — the same global the race-plate
        // driver name (main.rs, `used_cars`'s doc) and the mission-result `%s` line
        // (`App::mission_text_lines`'s `.replacen("%s", &self.player_name, 1)`) already
        // read. `factfirst.lay`'s own block (`stringID=3000`, "Привет, %s, добро
        // пожаловать...") is the only shipped one whose text actually carries a `%s`;
        // the other three (`accountlogin`/`factdone`/`factwelcome`) have none, so the
        // substitution is a silent no-op there — matching a `sprintf` with no format
        // specifier left to fill.
        let text = if e.class.eq_ignore_ascii_case("NFS5.WORDWRAPCONTROL") && text.contains("%s") {
            text.replacen("%s", &accessor("Player.Name").unwrap_or_default(), 1)
        } else {
            text
        };
        // the highlighted button uses its own `hovercolor`, as the original does
        let color = if selected == Some(i) {
            // a widget with no `hovercolor` of its own is highlighted anyway, so the
            // player can see where the selection is — PORT-DEVIATION D10 (PORT-DEVIATIONS.md) [0x5077D0]
            e.color("hovercolor").or_else(|| e.color("maincolor")).map(tint).unwrap_or([1.0, 0.85, 0.2, 1.0])
        } else {
            e.color("foreColor")
                .or_else(|| e.color("maincolor"))
                .or_else(|| e.color("color"))
                .or_else(|| self.part_value(e, "foreColor").and_then(parse_color))
                .map(tint)
                .unwrap_or([1.0, 1.0, 1.0, 1.0])
        };
        // a widget with no box of its own anchors on its own text (align 0 then works
        // out to the position in the file, which is what the button classes carry)
        //
        // **The wrap classes are the one exception**, and they need to source their width
        // differently even after `box_of`'s autosize fix (`layout.rs::box_of`, §4.62/§4.64):
        // `WordWrapControl.ctr`/`WordWrapAccessorWatch.ctr` both autosize, and their `area`
        // `RECT` part's `size.value=control.size.width,control.size.height` — the widget's own
        // **size attribute**, not its box (§4.64) — is exactly what the wrap engine itself
        // measures to lay out lines (bind 0x522860 → `0x4E2B90` on that part). `box_of`'s
        // depth-0 answer for these two classes is the **union of the parts**, which includes
        // the unwrapped `label` part at its raw single-line width — the whole paragraph, not
        // the box — so reading `w` here after the fix would hand `wrapped_text` a width that
        // never wraps. `box_of(e, 1)` is the attribute (the same recursion-guarded fallback
        // §4.64 already uses for a nested `control.size.*` term), matching what the original
        // measures.
        let box_w = if e.class.to_ascii_lowercase().contains("wordwrap") {
            self.box_of(e, 1).0
        } else if w > 0.0 {
            w
        } else {
            0.0
        };
        // The text sits at the widget's own `pos`, not centred in its box. The files
        // say so: on `tournament.lay` every value and its label share a `y` — the
        // `REAL.LABEL` at 299,114 and the `NFS5.AccessorWatch` at 302,114, and so on
        // down the panel — and the labels carry no `size` at all. Centring a watch in
        // its `size=100,30` box pushed every value a row below its label, while
        // `PRIZEMONEY`, whose box is `43,11` and so too short to centre in, lined up.
        let _ = h;
        // An accessor watch is its template's one `TEXT` part, and the class's only
        // job is to keep that part's string up to date: `FEAccessorWatch::tick`
        // **0x4BD230** updates the accessor (vtable +8), asks it for the plain text
        // (+0x10) or, when the widget carries a modifier, the modified one (+0x14),
        // and writes the answer into the part's `text` attribute with 0x526980 —
        // which is why `accessor Watch.ctr` marks that attribute `HIDDEN|READONLY`
        // and gives it the placeholder `WATCH`. An accessor that answers **null**
        // gets the literal `CANTFINDSTRING` (0x4BD2B0); one that answers an empty
        // string gets nothing, which is the knockout rows' case.
        //
        // So its position is the template's, `(0-label.size.width)/2*data.align,0`,
        // over the width of the string it is showing *now* — the same expression
        // `Label.ctr` carries (§4.8), and the same integer division. Everything else
        // keeps the port's own anchor.
        let watch_pos = self
            .controls
            .get(&e.class)
            .filter(|_| {
                let c = e.class.to_ascii_lowercase();
                // not the wrapping one: `WordWrapAccessorWatch.ctr` pins its label at
                // `0,0` and the wrap is the whole point of the class
                c.contains("accessorwatch") && !c.contains("wordwrap")
            })
            .and_then(|c| c.state_parts(e.get("state").unwrap_or("normal")).iter().filter_map(|n| c.part(n)).find(|p| p.kind() == nfs_formats::ctr::PartKind::Text))
            .and_then(|p| {
                // the tick's write (0x4BD32C) is what the part measures from now on (0x4E7160)
                if self.watch_text.borrow_mut().insert(i, text.clone()).as_ref() != Some(&text) {
                    self.eval_memo_clear();
                }
                // 0x536970's width, truncated (`_ftol` at 0x4E7280) — not the pen's advance
                let tw = f.measure(&text).0.trunc();
                let v = p.value("pos")?;
                nfs_formats::ctr::eval_pair(v, &|n| match n {
                    "label.size.width" => nfs_formats::ctr::Macro::Text((tw as i32).to_string()),
                    other => self.reference(e, other, 0),
                })
            });
        if let Some((px, py)) = watch_pos {
            self.text(out, aspect, f, &text, x + px as f32, y + py as f32, 0.0, 0, color);
        } else if e.class.eq_ignore_ascii_case("NFS5.WORDWRAPACCESSORWATCH") {
            // the change fade and the typing's restart (`WrapWatch`, 0x522EC0 / 0x522D60)
            let now = self.ticks() as i64;
            let animating = self.attr_num(e, "animating").unwrap_or(0.0) != 0.0;
            let mut watches = self.wrap_watch.borrow_mut();
            let w = watches.entry(i).or_insert_with(|| crate::layout::WrapWatch { text: text.clone(), changing: None, restart: None });
            let before = w.restart;
            w.tick(&text, now, animating);
            // a rebuild restamps the typing (0x52301A) and leaves its wait as it was
            let budget = self.typewriter(i, e, w.restart.filter(|_| w.restart != before));
            let mut color = color;
            color[3] *= w.fade(now);
            if budget.is_none_or(|(n, _)| n != 0) {
                self.wrapped_text(out, aspect, f, &w.text, TextBox { x, y, w: box_w, align: e.int("align").unwrap_or(0), color }, budget);
            }
        } else if e.class.to_ascii_lowercase().contains("wordwrap") {
            let budget = self.typewriter(i, e, None);
            if budget.is_none_or(|(n, _)| n != 0) {
                self.wrapped_text(out, aspect, f, &text, TextBox { x, y, w: box_w, align: e.int("align").unwrap_or(0), color }, budget);
            }
        } else {
            self.text(out, aspect, f, &text, x, y, box_w, e.int("align").unwrap_or(0), color);
        }
        closed
    }
}

/// `NFS5.MOVIECIRCLE`'s nine stencil parts in the order its draw holds them — `[+0x1C4]` then
/// `[+0x1C8…+0x1E4]`, bound by name at 0x4CD898…0x4CDA4D and painted whatever the state
/// (0x4CDB2C…0x4CDB57).
fn stencil_parts() -> Vec<String> {
    (1..=9).map(|k| format!("stencilshape{k}")).collect()
}

/// `FEMovie`'s frame blit **0x4E2820** (slot 1, vtable 0x5B6BE4), after the upload 0x536510: the
/// frame goes at `origin + ([+0x14], [+0x18])` — the widget's `pos` — and
///
/// * when the box is **shorter** than the clip and **wider** than it (`[+8] < [+0x10]` and
///   `[+4] > [+0xC]`, signed, 0x4E2885 / 0x4E28A3) through the clipped blit 0x4D9E70 at
///   `w × clip height`, cut to the rectangle `ftol(x), ftol(y), ftol(x + w), ftol(y + h)` — the
///   frame stretched across and shown 1:1 down to the box's foot, its texture cut in proportion;
/// * otherwise through 0x4D9B30 at the box's `w × h` — the frame stretched to the box.
///
/// The entry covers the clip's own `width/256 × height/256` of the 256×256 surface
/// (0x4E219C…0x4E21B3), so `v = 1` is the frame's last row. Returns the `v` the quad of height
/// `box_h` reaches: 1, or `box_h / clip height` on the clipped arm. The 454×280 and 416×348 boxes
/// are at least their clips (192×144, 208×144) both ways, so they stretch; `chronicle.lay`'s
/// 454×46 strip (`othersource=chroniclemain`, the group's `ch*.mad`) is shorter and wider, so it
/// shows the clip's top 46 rows stretched across — not the whole frame squeezed into the strip.
fn movie_blit_v(box_w: f32, box_h: f32, clip: (f32, f32)) -> f32 {
    if box_h < clip.1 && box_w > clip.0 { box_h / clip.1 } else { 1.0 }
}

#[cfg(test)]
mod movie_blit_tests {
    #[test]
    fn a_movie_box_stretches_unless_it_is_shorter_and_wider_than_the_clip() {
        assert_eq!(super::movie_blit_v(454.0, 280.0, (192.0, 144.0)), 1.0);
        assert_eq!(super::movie_blit_v(416.0, 348.0, (192.0, 144.0)), 1.0);
        // shorter and wider: 1:1 rows, cut at the box's foot
        assert_eq!(super::movie_blit_v(454.0, 46.0, (192.0, 144.0)), 46.0 / 144.0);
        // shorter but not wider: 0x4E28A9's `jle` takes the stretch
        assert_eq!(super::movie_blit_v(192.0, 46.0, (192.0, 144.0)), 1.0);
    }
}

#[cfg(test)]
mod track_cycle_tests {
    use super::track_cycle;

    /// 0x4FCB5B..0x4FCBA9: one event per 256 ticks of the 128 Hz clock = 2 s, wrapping at the count.
    #[test]
    fn one_event_per_256_ticks() {
        assert_eq!(track_cycle(0, 3), (0, 0));
        assert_eq!(track_cycle(255, 3).0, 0);
        assert_eq!(track_cycle(256, 3).0, 1);
        assert_eq!(track_cycle(3 * 256, 3).0, 0);
        assert_eq!(track_cycle(0x10, 3).1, 0x80);
        assert_eq!(track_cycle(0x80, 3).1, 0xF8);
        assert_eq!(track_cycle(0xE8, 3).1, 0x7FF - 0xE8 * 8);
    }
}

/// How far in from the row's x `Parts.AllParts`' row draw 0x515620 puts the tree line, the tick and a
/// category heading: it keeps `x + 7.0` (0x51567F...0x515697, the 7.0 at 0x5B3090) and hands that to
/// 0x515A85, 0x515AB0, 0x515A1C and 0x518DE0 (`ebp`, 0x515A6E). The bars stay at x (0x515AE2).
const PARTS_TREE_X: f32 = 7.0;

/// How far past the list's own inset a `Parts.AllParts` part's name is written: 0x515AFA...0x515B15 adds
/// 15.0 (0x5B243C) to `x + inset`, past the tree line and its tick (`PARTS_TREE_X` + 8).
const PARTS_TEXT_X: f32 = 15.0;

/// Whether row `n` of `Parts.AllParts` is one of its two section headers, the only rows the
/// original fills with the red bar: row 0, and the row the second section starts on (0x5152E0).
/// Every other header is a category heading.
pub(crate) fn parts_section_header(n: usize, split: Option<usize>) -> bool {
    n == 0 || split == Some(n)
}

#[cfg(test)]
mod parts_bar_tests {
    use super::parts_section_header;

    #[test]
    fn only_the_two_section_headers_are_red() {
        // header at 0, ENGINE heading at 1, parts, the inventory header at 10
        assert!(parts_section_header(0, Some(10)));
        assert!(parts_section_header(10, Some(10)));
        for n in [1, 2, 5, 9, 11, 15] {
            assert!(!parts_section_header(n, Some(10)));
        }
    }

    #[test]
    fn a_closed_first_section_puts_the_second_header_on_row_one() {
        assert!(parts_section_header(1, Some(1)));
        assert!(!parts_section_header(2, Some(1)));
    }
}
