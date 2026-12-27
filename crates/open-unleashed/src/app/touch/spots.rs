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
/// What the HUD's trays take of the top corners, and half of the mirror.
const TRAY_L: f32 = 27.0;
const TRAY_R: f32 = 45.0;
const MIRROR_HALF: f32 = 26.0;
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
}

impl Page {
    /// At `x`, `y` units from the screen's own top left corner.
    fn at(&self, c: Control, x: f32, y: f32, r: f32) -> Spot {
        Spot { c, x: x * self.u, y: y * self.u, r: r * self.u }
    }

    fn from_right(&self, c: Control, (x, y, r): Place) -> Spot {
        self.at(c, self.right - x, y, r)
    }

    fn from_left(&self, c: Control, (x, y, r): Place) -> Spot {
        self.at(c, self.left + x, y, r)
    }

    /// The places of two small buttons beside a tray `tray` wide: in a row where the gap to the mirror holds them, else in a column.
    fn small_pair(&self, tray: f32) -> [(f32, f32); 2] {
        let x = tray + SMALL + 1.5;
        if x + SMALL_STEP + SMALL < self.wide / 2.0 - MIRROR_HALF { [(x, SMALL_Y), (x + SMALL_STEP, SMALL_Y)] } else { [(x, SMALL_Y), (x, SMALL_Y + SMALL_STEP)] }
    }
}

impl App {
    /// The fixed stick's centre.
    pub(super) fn touch_stick_home(&self) -> (f32, f32) {
        let (_, h, _, _) = self.touch_geometry();
        let u = h / 100.0;
        (FIXED_STICK.0 * u, h - FIXED_STICK.1 * u)
    }

    /// The controls on the screen now.
    pub(super) fn touch_spots(&self) -> Vec<Spot> {
        let (w, h, left, right) = self.touch_geometry();
        let u = h / 100.0;
        let page = Page { u, left: left / u, right: (w - right) / u, wide: w / u };
        if self.touch_photo() {
            let mut v: Vec<Spot> = [(Control::Shot, SHOT), (Control::Rise, RISE), (Control::Sink, SINK), (Control::ZoomIn, ZOOM_IN), (Control::ZoomOut, ZOOM_OUT), (Control::Hud, HUD)]
                .map(|(c, p)| page.from_right(c, p))
                .into();
            v.push(page.from_left(Control::Exit, EXIT));
            return v;
        }
        let steer = self.touch_steer();
        let mut v = vec![page.from_right(Control::Gas, GAS)];
        if steer == TouchSteer::Tilt {
            v.push(page.from_left(Control::Brake, TILT_BRAKE));
            v.push(page.from_left(Control::Hand, TILT_HAND));
        } else {
            v.push(page.from_right(Control::Brake, BRAKE));
            v.push(page.from_right(Control::Hand, HAND));
        }
        if !self.player_automatic() {
            v.push(page.from_right(Control::Up, GEAR_UP));
            v.push(page.from_right(Control::Down, GEAR_DOWN));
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
            v.push(page.at(c, x + col * PANEL_COL, y, PANEL_R));
        }
    }

    /// The left corner: the pause, the race panel and the steering's switch, under the damage where the map stands beside it, else at the
    /// top as on the right.
    fn touch_corner_spots(&self, page: &Page, v: &mut Vec<Spot>) {
        // the HUD's pixels in units
        let (w, _, hs) = self.hud_geometry();
        let hud = hs / page.u;
        let beside = Hud::touch_map_top(w as f32 / hs);
        let [l1, l2] = if beside {
            let y = crate::hud::TOUCH_DAMAGE.1 * hud + 1.0 + SMALL;
            [(SMALL_X, y), (SMALL_X + SMALL_STEP, y)]
        } else {
            page.small_pair(TRAY_L)
        };
        v.push(page.at(Control::Pause, l1.0, l1.1, SMALL));
        v.push(page.at(Control::Panel, l2.0, l2.1, SMALL));
        // the switch away from the thumbs, level with the others' lower edge, clear of the map
        let (x, y) = if beside {
            (l2.0 + SMALL + 2.0 + TINY, (l2.1 + SMALL - TINY).max(crate::hud::TOUCH_MAP_H * hud + 1.0 + TINY))
        } else {
            (l2.0, l2.1 + SMALL + 2.0 + TINY)
        };
        v.push(page.at(Control::Steer, x, y, TINY));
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
