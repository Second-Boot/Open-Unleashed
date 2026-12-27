//! A screen's sprites (`LayoutScreen::sprites`).

use super::*;

impl LayoutScreen {
    /// Draw the flourish of `glint_pieces` at the widget's origin, on the widget's own timer
    /// ([`glints::Flourish`]): a run of `rand() % 32 + 64` ticks, then `rand() % 256 + 256` of
    /// rest (0x51FE6C, 0x51FEC2), the variant redrawn each run for `animate` 5 (0x51FE8E), and a
    /// run starts only when the caller's `may_start` says so. `built` is the tick the object was
    /// made at — the screen's open for the ones a bind builds, the first draw for the combo
    /// family's, which its draw builds (0x4C5937).
    pub(super) fn glinty_flourish(&self, spot: GlintySpot, built: Option<i64>, may_start: &dyn Fn(&mut glints::Flourish) -> bool, animate: i32, out: &mut Vec<Sprite>, aspect: f32) {
        let GlintySpot { i, x: px, y: py, w, h } = spot;
        let now = self.ticks() as i64;
        let run = self.step_glint(
            i,
            now,
            || glints::Glint::Flourish(glints::Flourish::new(built.unwrap_or(now))),
            |g, t, _| match g {
                glints::Glint::Flourish(f) => {
                    let ok = may_start(f);
                    f.step(t, ok, animate)
                }
                _ => None,
            },
        );
        let Some((elapsed, duration, variant)) = run else { return };
        if w < 2 || h < 2 {
            return;
        }
        let band = glint_band(w, h);
        if band <= 0 {
            return;
        }
        // 0x51FF32…0x51FF4D: `(band + w + h)·elapsed / duration − band`, a signed `idiv`
        let p = ((band + w + h) as i64 * elapsed / duration) as i32 - band;
        for g in glint_pieces(w, h, p, band, variant) {
            let (a, b) = (tint(g.c0), tint(g.c1));
            let (x, y) = (px + g.x, py + g.y);
            let pts = [[x, y], [x + g.w, y], [x, y + g.h], [x + g.w, y + g.h]];
            let cols = if g.along_x { [a, b, a, b] } else { [a, a, b, b] };
            self.gouraud(out, aspect, pts, cols);
        }
    }

    /// Every sprite of the screen, back to front in file order. `accessor` resolves an
    /// `NFS5.AccessorWatch`'s `accessor` name to the text it shows; a watch it cannot resolve is
    /// counted as unrendered instead of being filled with something invented.
    pub fn sprites(&self, aspect: f32, strings: &Strings, selected: Option<usize>, accessor: &dyn Fn(&str) -> Option<String>) -> Vec<Sprite> {
        self.sprites_reporting(aspect, strings, selected, accessor, &mut Vec::new())
    }

    /// Every widget that produced **no sprite at all** — its class and the source it names. This is
    /// the port's own measure of what it does not draw: a widget whose content the original places
    /// from code, and for which the file carries neither a shape nor a string, leaves nothing
    /// behind here. `examples/layout_sweep.rs` runs it over every `.lay` in the game.
    pub fn blank_widgets(&self, aspect: f32, strings: &Strings, accessor: &dyn Fn(&str) -> Option<String>) -> Vec<(String, String)> {
        let mut blank = Vec::new();
        self.sprites_reporting(aspect, strings, None, accessor, &mut blank);
        blank
    }

    /// The screen **without** the background screen it names — how a screen draws when it is
    /// one layer of several: the front end's draw 0x4D2F30 paints the one background object
    /// `[fe+0xE4]` (the top screen's `data.screen`, swapped by 0x4D1BD0) and then the layers'
    /// screens, bottom first (0x4D30F8, 0x4D323E), so a covered screen shows between the two.
    pub fn sprites_own(&self, aspect: f32, strings: &Strings, selected: Option<usize>, accessor: &dyn Fn(&str) -> Option<String>) -> Vec<Sprite> {
        self.sprites_reporting_bg(aspect, strings, selected, accessor, &mut Vec::new(), false)
    }

    /// The background screen alone (`[fe+0xE4]`), empty when the screen names none.
    pub fn background_sprites(&self, aspect: f32, strings: &Strings, accessor: &dyn Fn(&str) -> Option<String>) -> Vec<Sprite> {
        self.background.as_ref().map(|bg| bg.sprites(aspect, strings, None, accessor)).unwrap_or_default()
    }

    pub(super) fn sprites_reporting(&self, aspect: f32, strings: &Strings, selected: Option<usize>, accessor: &dyn Fn(&str) -> Option<String>, blank: &mut Vec<(String, String)>) -> Vec<Sprite> {
        self.sprites_reporting_bg(aspect, strings, selected, accessor, blank, true)
    }

    pub(super) fn sprites_reporting_bg(&self, aspect: f32, strings: &Strings, selected: Option<usize>, accessor: &dyn Fn(&str) -> Option<String>, blank: &mut Vec<(String, String)>, with_bg: bool) -> Vec<Sprite> {
        let mut out = Vec::new();
        if let Some(bg) = self.background.as_ref().filter(|_| with_bg) {
            // the background's own gaps are not this screen's: every background layout is one of
            // the 98 in `FEData/Layouts` and the sweep measures it in its own right, so reporting
            // it here would count it once per screen that sits on it
            out.extend(bg.sprites_reporting(aspect, strings, None, accessor, &mut Vec::new()));
        }
        // `FEEndOfEraCallBackList`'s slot 15 (0x4FF1F0) is the screen's whole draw: it does not
        // call `Window::draw` (0x528760), so neither the fill of section 0 nor any child is painted
        if let Some(e) = &self.end_of_era {
            self.end_of_era_sprites(e, aspect, &mut out);
            // the pointer is the front end's own, drawn over every screen (§4.152)
            self.cursor_sprite(&mut out, aspect, None);
            return out;
        }
        // which widget the pointer is over, once for the whole screen (§4.39)
        let hovered = self.hovered();
        // `FeComboBox` paints an open drop-down from **slot 17** (0x4C6A88), the pass after the
        // ordinary draw, and steps the sprite depth for it (0x4DAA10 / 0x4DAAC0) — so it lands over
        // every widget on the screen. The port collects it here and appends it at the end.
        let mut overlay: Vec<Sprite> = Vec::new();
        self.overlay_mask.set(None);
        // **The draw order is the section order, backwards** — `RE/notes/controls.md` §4.67.
        // `Window::load` (slot 20, 0x5282E0) walks the layout's sections **1 … count-1 forwards**
        // and `Window::addChild` (slot 22, 0x528120) is a `push_back`, so the child vector is in
        // section order; `Window::draw` (slot 15, 0x528760) then walks it from `_Last` down to
        // `_First` (0x528785…0x528799). So the **last** section is painted first and **section 1
        // is on top**. Section **0** is not a child at all: 0x5285D3 reads it once for the screen
        // descriptor, and it is the screen's own fill, painted before everything.
        for i in std::iter::once(0).chain((1..self.layout.elements.len()).rev()) {
            let e = &self.layout.elements[i];
            let ((tdx, tdy), talpha) = self.transition_of(e);
            let (x, y) = self.position_of(e);
            let (x, y) = (x + tdx, y + tdy);
            let (w, h) = self.box_of(e, 0);
            let first = out.len();
            // the widget's `state` selects a part list that draws nothing at all — it is erased,
            // not undrawn, so it is not counted as a gap either
            if self.state_draws_nothing(e) || (self.hidden_flags.contains(&i) && !draws_when_hidden(self.classes[i])) {
                continue;
            }
            let mut closed = false;
            // what every per-class draw in `layout/widgets.rs` reads
            let d = WidgetDraw { i, e, x, y, w, h, talpha, aspect, strings, selected, hovered, accessor };
            match self.classes[i] {
                WidgetClass::ScreenFill => self.draw_screen_fill(d, &mut out),
                WidgetClass::GouraudBox => self.draw_gouraud_box(d, &mut out),
                WidgetClass::GouraudIndicatorBar => self.draw_gouraud_indicator_bar(d, &mut out),
                WidgetClass::GlintyRectangle => self.draw_glinty_rectangle(d, &mut out),
                WidgetClass::Panel => {
                    closed = self.draw_panel(d, &mut out, blank);
                }
                WidgetClass::Car3d => self.draw_3d_car(d, &mut out),
                WidgetClass::DeadZone => {
                    closed = self.draw_deadzone(d, &mut out);
                }
                WidgetClass::InputBox | WidgetClass::ChatInputBox | WidgetClass::ChatDisplayBox
                | WidgetClass::CharVectAccessorInputBox | WidgetClass::ControllerSetup => self.draw_text_boxes(d, &mut out),
                WidgetClass::ListBox => self.draw_list_box(d, &mut out),
                WidgetClass::RadioGroup => self.draw_radio_group(d, &mut out, blank),
                WidgetClass::TrackSmall2dSpline => self.draw_track_small_spline(d, &mut out),
                WidgetClass::PrizeRaceMap | WidgetClass::FactoryMap => self.draw_race_or_factory_map(d, &mut out),
                WidgetClass::PlayerPicture | WidgetClass::MiniPlayerPicture | WidgetClass::Badge | WidgetClass::MiniBadge | WidgetClass::FactoryPic | WidgetClass::Hud => self.draw_pack_pictures(d, &mut out),
                WidgetClass::MovieBox | WidgetClass::MovieCircle => self.draw_movie(d, &mut out),
                WidgetClass::AccountThing => self.draw_account_thing(d, &mut out),
                WidgetClass::AnimShowcasePicture => self.draw_anim_showcase_picture(d, &mut out),
                WidgetClass::ChroniclePictureIcon | WidgetClass::ShowcasePicture | WidgetClass::ChroniclePicture => self.draw_chronicle_or_showcase_picture(d, &mut out),
                WidgetClass::CarLogo => self.draw_car_logo(d, &mut out),
                WidgetClass::KnockoutTrackList => self.draw_knockout_track_list(d, &mut out),
                WidgetClass::ChronicleMainBoxControl => self.draw_chronicle_main_box(d, &mut out),
                WidgetClass::AnimatingPicture => self.draw_animating_picture(d, &mut out),
                WidgetClass::Header | WidgetClass::SubHeader
                | WidgetClass::RealLabel | WidgetClass::Picture | WidgetClass::NonLocalizedLabel | WidgetClass::ExtraCircle
                | WidgetClass::OutlineRectangle | WidgetClass::Rectangle | WidgetClass::BeveledOptionBox | WidgetClass::GlintyLine => {
                    closed = self.draw_template_classes(d, &mut out);
                }
                WidgetClass::CheckBox => self.draw_check_box(d, &mut out),
                // `NFS5.CHRONICLESLIDER` is the same helper (0x4D0B90, `[helper+0x130] == 0`)
                WidgetClass::CarSettingSlider | WidgetClass::ChronicleSlider => self.draw_car_setting_slider(d, &mut out),
                WidgetClass::ComboBoxSlider | WidgetClass::ColorBox => self.draw_combo(d, &mut out, &mut overlay),
                WidgetClass::GotoButton => self.draw_goto_button(d, &mut out),
                WidgetClass::BottomBarButton | WidgetClass::GraphicTabButton => self.draw_bar_or_graphic_tab(d, &mut out),
                WidgetClass::TabButton | WidgetClass::CameraSelect | WidgetClass::CameraPicture => self.draw_tab_or_camera(d, &mut out),
                _ => {
                    closed = self.draw_default(d, &mut out);
                }
            }
            // every sprite this widget produced fades with it (0x4C8840)
            if talpha < 1.0 {
                for s in &mut out[first..] {
                    s.color[3] *= talpha;
                    // a per-corner triangle carries its own colours
                    if let Some((_, cols)) = s.tri.as_mut() {
                        for c in cols {
                            c[3] *= talpha;
                        }
                    }
                }
            }
            // the first block is the screen's own descriptor, not a widget: it is the one that
            // carries `screen=`, `room=`, `musicfile=` and `callbacklist=`, and its class
            // (`REAL.BLACK_640x480`) brings a `color` and a `size` with it. Painting that colour
            // would cover the background layout the same block names, which every screen visibly
            // has, so it is metadata and not counted as undrawn.
            // **`NFS5.3DCAR` is never a sprite, in either build.** Its draw, `FECar3DControl`'s
            // slot 15 = **0x4C0990**, calls none of the painter family: 0x4C09A3 places the car
            // through 0x4C0D10 and the only other thing it can do is 0x4E1E50(7), a sound, when
            // the widget is hovered (0x4C7DD0) and its accessor answers (0x4F09C0). The car
            // itself belongs to the 3D pass — `positiontype` 0 hands it to the screen's room
            // (0x4BFEEC) and 1…3 place one of the widget's own at a fixed camera-relative spot
            // (`RE/notes/frontend-3d.md` §4). This port puts that car into an offscreen view so
            // it lands in the right place in the 2D layering, which is a porting device and not
            // something the original does; a sweep that counts 2D sprites therefore has nothing
            // to see here, the same way `deadzone.lay`'s axis bars have nothing to show without
            // a pad. Reported on its own line rather than as a blank.
            if out.len() == first && i > 0 && !closed && self.classes[i] != WidgetClass::Car3d {
                blank.push((e.class.clone(), source_of(e)));
            }
        }
        // the tooltip last of all: the original builds it in the widget's own tick, and it has to
        // be over the screen it describes
        if let Some(h) = hovered
            && let Some(e) = self.layout.elements.get(h)
        {
            self.tooltip(&mut overlay, aspect, e, strings);
        }
        // the drop-down's depth mask is stepped here, after every widget's own draw, where its
        // sprites go (0x4DAA10 at 0x4C6516 in the later pass)
        if let Some((a, b, c)) = self.overlay_mask.take() {
            let m = fe_depth::mask_begin();
            fe_depth::apply(&mut overlay[a..b], m.stencil);
            fe_depth::apply(&mut overlay[b..c], m.inside);
        }
        out.append(&mut overlay);
        // last of all, over the tooltip and the drop-down alike
        self.cursor_sprite(&mut out, aspect, hovered);
        out
    }
}
