//! Where the pad's controls stand. The lengths are in hundredths of the screen's height, a control is `(x, y, radius)`: `x` from the
//! safe area's edge on its side, `y` from the top.

use super::*;

type Place = (f32, f32, f32);

/// A touch in this left part of the screen, below [`STICK_TOP`], steers; the stick appears where it came down.
pub(super) const STICK_ZONE: f32 = 0.50;
pub(super) const STICK_TOP: f32 = 0.18;
/// Where the race panel ends on a touch screen (the share of the height): above the sticks, the steering buttons and the tilt's brake.
pub(crate) const PANEL_BOTTOM: f32 = 0.59;
/// The fixed stick's centre from the screen's own left and bottom edges (the cut-out may lie under the ring, the thumb is what matters):
/// far enough from the edge that a full turn to the left does not fold the thumb.
const FIXED_STICK: (f32, f32) = (29.0, 21.0);
/// How far outside its drawn circle a control still takes a finger, as a multiple of the radius: the drawn ones are small so as not to
/// cover the road, and a thumb does not look where it lands.
const REACH_PEDAL: f32 = 1.5;
const REACH_BUTTON: f32 = 1.3;

// the race, from the right
const GAS: Place = (14.0, 80.0, 12.0);
const BRAKE: Place = (41.0, 84.0, 10.5);
const HAND: Place = (41.0, 63.0, 6.5);
/// The raised gauges take the right edge above the gas: the gearbox goes left of them.
const GEAR_UP: Place = (60.0, 36.0, 6.0);
const GEAR_DOWN: Place = (60.0, 51.0, 6.0);
/// On a narrow screen (a foldable, a tablet) those would stand before the car: closer to the handbrake, under the small buttons.
const GEAR_UP_NARROW: Place = (53.6, 50.5, 6.0);
const GEAR_DOWN_NARROW: Place = (53.6, 63.5, 6.0);
/// Half of the car on the screen, and a gap: the controls stay out of it.
const CAR_HALF: f32 = 13.0;
// from the left: the tilt leaves the left thumb free, the brake and the handbrake beside it are its, their lower edges level
const TILT_BRAKE: Place = (16.0, 80.0, 12.0);
const TILT_HAND: Place = (38.0, 85.5, 6.5);
const STEER_L: Place = (14.0, 78.0, 11.0);
const STEER_R: Place = (40.0, 78.0, 11.0);

// photo mode, from the right but the exit
const SHOT: Place = (14.0, 80.0, 12.0);
const RISE: Place = (10.0, 44.0, 6.0);
const SINK: Place = (10.0, 60.0, 6.0);
const ZOOM_IN: Place = (25.0, 44.0, 6.0);
const ZOOM_OUT: Place = (25.0, 60.0, 6.0);
const HUD: Place = (8.0, 9.0, 5.5);
const EXIT: Place = (8.0, 9.0, 5.5);

/// The small buttons at the top, between the HUD's trays and the mirror, measured from the screen's edges as the HUD is: their radius,
/// the first one's `y`, the step to the second.
const SMALL: f32 = 5.5;
const SMALL_Y: f32 = 8.0;
const SMALL_STEP: f32 = 13.0;
/// The first one's `x` where the map stands beside the damage.
const SMALL_X: f32 = 7.0;
/// What the HUD's trays take of the top corners, half of the mirror and its lower edge, in HUD pixels (their size on the screen follows
/// the HUD's scale).
const TRAY_L: f32 = 130.0;
const TRAY_R: f32 = 216.0;
const MIRROR_HALF: f32 = 125.0;
const MIRROR_BOTTOM: f32 = 88.0;
/// The steering's switch, smaller than the rest.
const TINY: f32 = 4.0;

/// The race panel's buttons: their radius, the columns' step, the first one's distance from the panel, and the rows' `y`.
const PANEL_R: f32 = 6.5;
const PANEL_COL: f32 = 14.5;
const PANEL_GAP: f32 = 8.5;
const PANEL_Y_TOP: f32 = 28.0;
const PANEL_Y_UP: f32 = 52.0;
const PANEL_Y_DOWN: f32 = 66.5;
const PANEL_Y_LEVEL: f32 = 81.0;

/// Above this `y` a place is counted from the top, below it from the bottom.
const TOP_PART: f32 = 30.0;

/// A button on the screen: its centre and radius in the window's pixels.
pub(super) struct Spot {
    pub(super) c: Control,
    pub(super) x: f32,
    pub(super) y: f32,
    pub(super) r: f32,
}

/// The screen in the layout's units.
struct Page {
    /// pixels a unit
    u: f32,
    /// the safe area's left and right edges
    left: f32,
    right: f32,
    /// the screen's width
    wide: f32,
    /// a HUD pixel
    hud: f32,
    /// the screen's height: 100, but on an iPhone Duo, whose unit is a phone's
    tall: f32,
}

impl Page {
    /// A `y` of the lower part, which keeps its distance from the bottom.
    fn low(&self, y: f32) -> f32 {
        if y > TOP_PART { y + self.tall - 100.0 } else { y }
    }

    /// At `x`, `y` units from the screen's own top left corner.
    fn at(&self, c: Control, x: f32, y: f32, r: f32) -> Spot {
        Spot { c, x: x * self.u, y: y * self.u, r: r * self.u }
    }

    fn from_right(&self, c: Control, (x, y, r): Place) -> Spot {
        self.at(c, self.right - x, self.low(y), r)
    }

    fn from_left(&self, c: Control, (x, y, r): Place) -> Spot {
        self.at(c, self.left + x, self.low(y), r)
    }

    /// The places of two small buttons beside a tray `tray` HUD pixels wide: in a row where the gap to the mirror holds them, else in a
    /// column, which starts under the mirror where the gap does not hold even one.
    fn small_pair(&self, tray: f32) -> [(f32, f32); 2] {
        let x = tray * self.hud + SMALL + 1.5;
        let mirror = self.wide / 2.0 - MIRROR_HALF * self.hud;
        if x + SMALL_STEP + SMALL < mirror {
            return [(x, SMALL_Y), (x + SMALL_STEP, SMALL_Y)];
        }
        let y = if x + SMALL < mirror { SMALL_Y } else { MIRROR_BOTTOM * self.hud + 1.0 + SMALL };
        [(x, y), (x, y + SMALL_STEP)]
    }

    /// The left corner's pause, race panel and steering switch: under the damage where the map stands `beside` it, else as on the right.
    fn corner(&self, beside: bool) -> [(f32, f32); 3] {
        if !beside {
            let [l1, l2] = self.small_pair(TRAY_L);
            return [l1, l2, (l2.0, l2.1 + SMALL + 2.0 + TINY)];
        }
        let (damage_w, damage_h) = (crate::hud::TOUCH_DAMAGE.0 * self.hud, crate::hud::TOUCH_DAMAGE.1 * self.hud);
        let map_h = crate::hud::TOUCH_MAP_H * self.hud;
        let x2 = SMALL_X + SMALL_STEP;
        // a small HUD's map, lower than the damage, stands over the second button
        let y = if x2 + SMALL > damage_w { damage_h.max(map_h) } else { damage_h } + 1.0 + SMALL;
        // the switch away from the thumbs, level with the others' lower edge, clear of the map
        [(SMALL_X, y), (x2, y), (x2 + SMALL + 2.0 + TINY, (y + SMALL - TINY).max(map_h + 1.0 + TINY))]
    }

    /// The gear buttons' places.
    fn gears(&self) -> [Place; 2] {
        if self.wide / 2.0 < GEAR_UP.0 + GEAR_UP.2 + CAR_HALF { [GEAR_UP_NARROW, GEAR_DOWN_NARROW] } else { [GEAR_UP, GEAR_DOWN] }
    }

    /// How much of a cut-out's inset the pedals and the steering step out of: all of it, but on a narrow screen (whose camera is in a
    /// corner) no further than the car in the middle.
    fn inset(&self, inset: f32, manual: bool) -> f32 {
        let brake = BRAKE.0 + BRAKE.2;
        let [up, _] = self.gears();
        let reach = if manual { brake.max(up.0 + up.2) } else { brake };
        inset.min((self.wide / 2.0 - CAR_HALF - reach).max(0.0))
    }
}

impl App {
    /// The fixed stick's centre.
    pub(super) fn touch_stick_home(&self) -> (f32, f32) {
        if duo::here() {
            return self.touch_duo_stick();
        }
        let (_, h, _, _) = self.touch_geometry();
        let u = h / 100.0;
        (FIXED_STICK.0 * u, h - FIXED_STICK.1 * u)
    }

    /// The controls on the screen now.
    pub(super) fn touch_spots(&self) -> Vec<Spot> {
        let (w, h, left, right) = self.touch_geometry();
        let u = duo::unit(h);
        let mut page = Page { u, left: left / u, right: (w - right) / u, wide: w / u, hud: self.hud_geometry().2 / u, tall: h / u };
        if self.touch_photo() {
            let mut v: Vec<Spot> = [(Control::Shot, SHOT), (Control::Rise, RISE), (Control::Sink, SINK), (Control::ZoomIn, ZOOM_IN), (Control::ZoomOut, ZOOM_OUT), (Control::Hud, HUD)]
                .map(|(c, p)| page.from_right(c, p))
                .into();
            v.push(page.from_left(Control::Exit, EXIT));
            return v;
        }
        let steer = self.touch_steer();
        if duo::here() {
            let mut v = self.touch_duo_spots();
            if self.panel.open {
                self.touch_panel_spots(&page, steer, &mut v);
            }
            return v;
        }
        let manual = !self.player_automatic();
        page.left = page.inset(left / u, false);
        page.right = page.wide - page.inset(right / u, manual);
        let mut v = vec![page.from_right(Control::Gas, GAS)];
        if steer == TouchSteer::Tilt {
            v.push(page.from_left(Control::Brake, TILT_BRAKE));
            v.push(page.from_left(Control::Hand, TILT_HAND));
        } else {
            v.push(page.from_right(Control::Brake, BRAKE));
            v.push(page.from_right(Control::Hand, HAND));
        }
        if manual {
            let [up, down] = page.gears();
            v.push(page.from_right(Control::Up, up));
            v.push(page.from_right(Control::Down, down));
        }
        let [r1, r2] = page.small_pair(TRAY_R);
        v.push(page.at(Control::Camera, page.wide - r1.0, r1.1, SMALL));
        v.push(page.at(Control::Reset, page.wide - r2.0, r2.1, SMALL));
        if self.panel.open {
            self.touch_panel_spots(&page, steer, &mut v);
        } else {
            self.touch_corner_spots(&page, &mut v);
        }
        if steer == TouchSteer::Buttons {
            v.push(page.from_left(Control::SteerL, STEER_L));
            v.push(page.from_left(Control::SteerR, STEER_R));
        }
        v
    }

    /// The open race panel covers the left side: its buttons stand against its right edge, under the mirror (on a narrow screen also
    /// right of what steers): close and pause, then apart from them the row's choice as a cross (up and down over the two level buttons).
    fn touch_panel_spots(&self, page: &Page, steer: TouchSteer, v: &mut Vec<Spot>) {
        let taken = match steer {
            _ if duo::here() => self.touch_duo_steer_right() / page.u + 1.0,
            TouchSteer::Floating => 0.0,
            TouchSteer::Fixed => FIXED_STICK.0 + STICK_REACH + 1.0,
            TouchSteer::Buttons => page.left + STEER_R.0 + STEER_R.2 + 1.0,
            TouchSteer::Tilt => page.left + TILT_HAND.0 + TILT_HAND.2 + 1.0,
        };
        let x = (self.panel.right.get() / page.u).max(taken) + PANEL_GAP;
        for (c, col, y) in [
            (Control::Panel, 0.0, PANEL_Y_TOP),
            (Control::Pause, 1.0, PANEL_Y_TOP),
            (Control::PanelUp, 0.5, PANEL_Y_UP),
            (Control::PanelDown, 0.5, PANEL_Y_DOWN),
            (Control::LvlDown, 0.0, PANEL_Y_LEVEL),
            (Control::LvlUp, 1.0, PANEL_Y_LEVEL),
        ] {
            v.push(page.at(c, x + col * PANEL_COL, if y > TOP_PART { page.low(y) } else { y.max(MIRROR_BOTTOM * page.hud + 1.0 + PANEL_R) }, PANEL_R));
        }
    }

    /// The left corner's buttons ([`Page::corner`]).
    fn touch_corner_spots(&self, page: &Page, v: &mut Vec<Spot>) {
        let (w, _, hs) = self.hud_geometry();
        let [pause, panel, steer] = page.corner(self.touch_hud() == TouchHud::Raised && Hud::touch_map_top(w as f32 / hs));
        v.push(page.at(Control::Pause, pause.0, pause.1, SMALL));
        v.push(page.at(Control::Panel, panel.0, panel.1, SMALL));
        v.push(page.at(Control::Steer, steer.0, steer.1, TINY));
    }

    /// The control under a finger.
    pub(super) fn touch_hit(&self, x: f32, y: f32) -> Option<Control> {
        let spots = self.touch_spots();
        // the nearest whose generous circle holds the finger
        spots
            .iter()
            .map(|s| (s, ((x - s.x).powi(2) + (y - s.y).powi(2)).sqrt() / s.r))
            .filter(|(s, d)| {
                *d < match s.c {
                    // never by a near miss
                    Control::Steer => 1.0,
                    c if c.pedal() => REACH_PEDAL,
                    _ => REACH_BUTTON,
                }
            })
            .min_by(|a, b| a.1.total_cmp(&b.1))
            .map(|(s, _)| s.c)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A screen `w` x `h` with the HUD `scale` pixels a HUD pixel.
    fn page(w: f32, h: f32, scale: f32) -> Page {
        let u = h / 100.0;
        Page { u, left: 0.0, right: w / u, wide: w / u, hud: scale / u, tall: 100.0 }
    }

    /// The circle `(x, y, r)` against the rectangle `(x0, y0, x1, y1)`.
    fn clear((x, y, r): Place, (x0, y0, x1, y1): (f32, f32, f32, f32)) -> bool {
        (x - x.clamp(x0, x1)).hypot(y - y.clamp(y0, y1)) >= r
    }

    /// GitHub #52: whatever the HUD's size, the small buttons and the gears stand clear of the trays, the map, the mirror and each other.
    #[test]
    fn the_small_buttons_stand_clear_of_the_hud() {
        // a foldable's inner screen at 100, 125 and 150 %, its outer one, a tablet at both ends, a phone
        for (w, h, scale) in [(2853.0, 2007.0, 3.0), (2853.0, 2007.0, 3.75), (2853.0, 2007.0, 4.181), (1000.0, 694.0, 1.4458), (2388.0, 1668.0, 2.0), (2388.0, 1668.0, 3.475), (2556.0, 1179.0, 2.456)] {
            let p = page(w, h, scale);
            let (wide, hud) = (p.wide, p.hud);
            let mirror = (wide / 2.0 - 122.0 * hud, 0.0, wide / 2.0 + 122.0 * hud, 87.0 * hud);
            let beside = Hud::touch_map_top(w / scale);
            let map = if beside { (128.0 * hud, 0.0, 249.0 * hud, 121.0 * hud) } else { (0.0, 110.0 * hud, 121.0 * hud, 231.0 * hud) };
            let damage = (0.0, 0.0, 127.0 * hud, 105.0 * hud);
            let times = (wide - 213.0 * hud, 0.0, wide, 69.0 * hud);
            let [pause, panel, steer] = p.corner(beside);
            let [view, reset] = p.small_pair(TRAY_R).map(|(x, y)| (wide - x, y, SMALL));
            let [up, down] = p.gears().map(|(x, y, r)| (wide - x, y, r));
            let all = [(pause.0, pause.1, SMALL), (panel.0, panel.1, SMALL), (steer.0, steer.1, TINY), view, reset, up, down, (wide - HAND.0, HAND.1, HAND.2)];
            for (i, a) in all.iter().enumerate() {
                for (k, r) in [mirror, map, damage, times].into_iter().enumerate() {
                    assert!(clear(*a, r), "{w}x{h} @{scale}: button {i} {a:?} on tray {k} {r:?}");
                }
                for b in &all[i + 1..] {
                    assert!((a.0 - b.0).hypot(a.1 - b.1) >= a.2 + b.2, "{w}x{h} @{scale}: {a:?} on {b:?}");
                }
            }
        }
    }

    /// GitHub #52: a corner camera's inset does not push the controls over the car; a phone's is taken in full.
    #[test]
    fn the_inset_stops_at_the_car() {
        let duo = page(1000.0, 694.0, 1.4458);
        for manual in [false, true] {
            let i = duo.inset(19.0, manual);
            assert!((0.0..19.0).contains(&i) && duo.wide / 2.0 - (STEER_R.0 + STEER_R.2 + i) >= CAR_HALF, "{i}");
        }
        assert_eq!(page(2556.0, 1179.0, 2.456).inset(15.0, true), 15.0);
    }
}
