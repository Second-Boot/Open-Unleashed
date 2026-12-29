//! PLATFORM GLUE (GitHub #52): the pad's places on the iPhone Duo. Its two screens are nearly square and the opened one is much taller than
//! a phone's, so places in hundredths of the height ([`super::spots`]) made buttons twice a thumb's size that covered the car and the race
//! display. Here the lengths are in points (a finger's, the same on both screens), counted from the corners:
//!
//! * the pedals and what steers stand in the lower corners, or over the gauges and the map where those have the original's places;
//! * pause, panel, view, reset and the steering's switch are one block between the damage and the mirror;
//! * the outer screen's camera is in a corner: at the top left (nothing of the pad is there) or, the phone turned over, at the bottom
//!   right, where the pedals and the handbrake stand over it, in the same shape.

use super::*;

/// The model's name.
const MODEL: &str = "iPhone19,4";
/// Pixels a point, on both screens.
const PT: f32 = 3.0;
/// The unit of what the other phones' layout keeps in hundredths of the height (the sticks, photo mode, the panel's buttons): an
/// iPhone 16's, in points.
const UNIT: f32 = 3.93;
/// The opened screen is longer than this (points): 951 x 669 against the outer 678 x 466.
const INNER_LONG: f32 = 800.0;
/// The gaps: to the screen's edge, between two controls, to a tray.
const EDGE: f32 = 12.0;
const GAP: f32 = 14.0;
const TRAY_GAP: f32 = 8.0;
/// The outer camera's reach from the bottom of the screen, with a margin (measured on the player's photographs).
const CAMERA: f32 = 73.0;
/// The small buttons' step over their size.
const SMALL_GAP: f32 = 6.0;

/// The radii.
struct Sizes {
    gas: f32,
    brake: f32,
    hand: f32,
    turn: f32,
    small: f32,
    gear: f32,
}

const INNER: Sizes = Sizes { gas: 46.0, brake: 38.0, hand: 26.0, turn: 42.0, small: 20.0, gear: 24.0 };
const OUTER: Sizes = Sizes { gas: 44.0, brake: 36.0, hand: 24.0, turn: 40.0, small: 19.0, gear: 22.0 };

/// The game runs on an iPhone Duo. TEST GLUE: `NFS_TOUCH_DUO=1` says so on a desktop.
pub(crate) fn here() -> bool {
    static ON: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    *ON.get_or_init(|| {
        let on = model().as_deref() == Some(MODEL) || nfs_game::config::cfg().nfs_touch_duo.is_set();
        if on {
            tracing::info!("touch pad: the iPhone Duo's layout");
        }
        on
    })
}

#[cfg(target_os = "ios")]
fn model() -> Option<String> {
    use std::ffi::{CStr, c_char, c_int, c_void};
    unsafe extern "C" {
        fn sysctlbyname(name: *const c_char, old: *mut c_void, old_len: *mut usize, new: *mut c_void, new_len: usize) -> c_int;
    }
    let mut buf = [0u8; 64];
    let mut n = buf.len();
    // SAFETY: a NUL-terminated name, a buffer with its length, nothing is set
    let rc = unsafe { sysctlbyname(c"hw.machine".as_ptr(), buf.as_mut_ptr().cast(), &mut n, std::ptr::null_mut(), 0) };
    (rc == 0).then(|| CStr::from_bytes_until_nul(&buf).ok()?.to_str().ok().map(str::to_owned)).flatten()
}

#[cfg(not(target_os = "ios"))]
fn model() -> Option<String> {
    None
}

/// Pixels a unit of the sticks', photo mode's and the panel buttons' lengths on a screen `h` pixels high.
pub(super) fn unit(h: f32) -> f32 {
    if here() { UNIT * PT } else { h / 100.0 }
}

/// What the small buttons need between the map and the mirror, in HUD pixels on a HUD `w` pixels wide: the map stands beside the
/// damage only where that is left.
pub(crate) fn block(w: f32) -> f32 {
    if here() { block_on(w) } else { 0.0 }
}

fn block_on(w: f32) -> f32 {
    // (only the opened screen has room for the map there)
    (4.0 * INNER.small + 2.0 * SMALL_GAP) * w / 951.0
}

/// One frame's screen, in points.
pub(super) struct Duo {
    pub(super) w: f32,
    pub(super) h: f32,
    /// a HUD pixel
    pub(super) hud: f32,
    /// the gauges and the map have the original's places, in the lower corners
    pub(super) original: bool,
    /// the map stands beside the damage
    pub(super) beside: bool,
    /// the camera is in the bottom right corner
    pub(super) camera: bool,
    /// the race panel is open: it covers the left side above what steers, and the small buttons' place
    pub(super) panel: bool,
    pub(super) steer: TouchSteer,
    pub(super) manual: bool,
}

type At = (Control, f32, f32, f32);

impl Duo {
    fn sizes(&self) -> &'static Sizes {
        if self.w > INNER_LONG { &INNER } else { &OUTER }
    }

    /// What the lower left corner's map takes of the height.
    fn left_foot(&self) -> f32 {
        if self.original && !self.panel { crate::hud::TOUCH_MAP_H * self.hud + TRAY_GAP } else { GAP }
    }

    /// The fixed stick's centre (and the floating one's mark).
    fn stick(&self) -> (f32, f32) {
        let reach = STICK_REACH * UNIT;
        (reach + 2.0 * EDGE, self.h - self.left_foot() - reach)
    }

    /// How far right what steers reaches.
    fn steer_right(&self) -> f32 {
        match self.steer {
            TouchSteer::Floating => 0.0,
            TouchSteer::Fixed => self.stick().0 + STICK_REACH * UNIT,
            TouchSteer::Buttons | TouchSteer::Tilt => EDGE * 2.0 + self.sizes().turn * 4.0,
        }
    }

    /// The driving controls and the small ones.
    fn spots(&self) -> Vec<At> {
        let s = self.sizes();
        let tilt = self.steer == TouchSteer::Tilt;
        // the gas at the edge: in the corner, over the camera, over the tachometer (its layout top is 173 HUD pixels over the bottom)
        let foot = if self.original {
            173.0 * self.hud + TRAY_GAP
        } else if self.camera {
            CAMERA
        } else {
            GAP
        };
        let gas = (self.w - EDGE - s.gas, self.h - foot - s.gas);
        let mut v = vec![(Control::Gas, gas.0, gas.1, s.gas)];
        // the brake left of it and lower, the same way over the camera; clear of the speedometer (128 HUD pixels) and of the
        // tachometer's circle
        let bx = gas.0 - s.gas - GAP - s.brake;
        let mut by = self.h - s.brake - if self.original { 128.0 * self.hud + TRAY_GAP } else { foot - GAP + EDGE };
        if self.original {
            let (r, need) = (64.0 * self.hud, 64.0 * self.hud + s.brake + TRAY_GAP);
            let dx = bx - (self.w - r);
            by = by.min(self.h - 109.0 * self.hud - (need * need - dx * dx).max(0.0).sqrt());
        }
        // the handbrake in the notch over the two
        let hand = ((gas.0 + bx) / 2.0 - TRAY_GAP, gas.1.min(by) - s.gas * 0.62 - s.hand - 4.0);
        if tilt {
            // the left thumb is free: the brake and the handbrake are its
            let y = self.h - self.left_foot();
            v.push((Control::Brake, EDGE + s.turn, y - s.turn, s.turn));
            v.push((Control::Hand, EDGE * 2.0 + s.turn * 2.0 + s.hand, y - s.hand, s.hand));
        } else {
            v.push((Control::Brake, bx, by, s.brake));
            v.push((Control::Hand, hand.0, hand.1, s.hand));
        }
        if self.manual {
            // over the gas where nothing of the display is, else in a column left of the handbrake, or of the brake where the camera lifts
            // the pedals to the speedometer
            let step = s.gear * 2.0 + TRAY_GAP;
            let (x, down) = if self.original {
                let x = hand.0 - s.hand - s.gear - TRAY_GAP;
                // clear of the brake under it
                let need = s.brake + s.gear + SMALL_GAP;
                (x, (hand.1 + step / 2.0).min(by - (need * need - (bx - x).powi(2)).max(0.0).sqrt()))
            } else if self.camera {
                (bx - s.brake - s.gear - TRAY_GAP, by + step / 2.0)
            } else {
                (self.w - EDGE - s.gear, gas.1 - s.gas - s.gear - TRAY_GAP)
            };
            v.push((Control::Down, x, down, s.gear));
            v.push((Control::Up, x, down - step, s.gear));
        }
        if self.steer == TouchSteer::Buttons {
            let y = self.h - self.left_foot() - s.turn;
            v.push((Control::SteerL, EDGE + s.turn, y, s.turn));
            v.push((Control::SteerR, EDGE * 2.0 + s.turn * 3.0, y, s.turn));
        }
        if !self.panel {
            // between the damage (or the map beside it) and the mirror
            let left = (crate::hud::TOUCH_DAMAGE.0 + if self.beside { crate::hud::TOUCH_MAP_H } else { 0.0 }) * self.hud;
            let mirror = self.w / 2.0 - 122.0 * self.hud;
            let (cx, step) = ((left + mirror) / 2.0, s.small * 2.0 + SMALL_GAP);
            for (c, i, j) in [(Control::Pause, -0.5, 0.0), (Control::Panel, 0.5, 0.0), (Control::Camera, -0.5, 1.0), (Control::Reset, 0.5, 1.0), (Control::Steer, -0.5, 2.0)] {
                v.push((c, cx + i * step, SMALL_GAP + s.small + j * step, s.small));
            }
        }
        v
    }
}

impl App {
    /// This frame's screen: the fold, the turn of the phone and the settings act at once.
    fn touch_duo(&self) -> Duo {
        let (w, h, _, right) = self.touch_geometry();
        let hs = self.hud_geometry().2;
        let original = self.touch_hud() == TouchHud::Original;
        Duo {
            w: w / PT,
            h: h / PT,
            hud: hs / PT,
            original,
            beside: !original && Hud::touch_map_top(w / hs),
            camera: right > 0.0,
            panel: self.panel.open,
            steer: self.touch_steer(),
            manual: !self.player_automatic(),
        }
    }

    pub(super) fn touch_duo_spots(&self) -> Vec<super::spots::Spot> {
        self.touch_duo().spots().into_iter().map(|(c, x, y, r)| super::spots::Spot { c, x: x * PT, y: y * PT, r: r * PT }).collect()
    }

    /// The fixed stick's centre in pixels.
    pub(super) fn touch_duo_stick(&self) -> (f32, f32) {
        let (x, y) = self.touch_duo().stick();
        (x * PT, y * PT)
    }

    /// How far right what steers reaches, in pixels.
    pub(super) fn touch_duo_steer_right(&self) -> f32 {
        self.touch_duo().steer_right() * PT
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The race display in points: rectangles as `(x0, y0, x1, y1)`, dials as `(x, y, r)`.
    fn display(d: &Duo) -> (Vec<(f32, f32, f32, f32)>, Vec<(f32, f32, f32)>) {
        let (w, h, k) = (d.w, d.h, d.hud);
        let mut r = vec![(0.0, 0.0, 128.0 * k, 105.0 * k), (w / 2.0 - 122.0 * k, 0.0, w / 2.0 + 122.0 * k, 87.0 * k), (w - 213.0 * k, 0.0, w, 69.0 * k), (w - 138.0 * k, 0.0, w, 142.0 * k)];
        if d.original {
            r.push((0.0, h - 122.0 * k, 121.0 * k, h));
            r.push((w - 85.0 * k, h - 36.0 * k, w, h));
            return (r, vec![(w - 64.0 * k, h - 109.0 * k, 64.0 * k), (w - 184.0 * k, h - 64.0 * k, 64.0 * k)]);
        }
        r.push(if d.beside { (128.0 * k, 0.0, 249.0 * k, 121.0 * k) } else { (0.0, 110.0 * k, 121.0 * k, 231.0 * k) });
        // the gear over the speedometer; eight cars push the dials to 142
        r.push((w - 191.0 * k, 142.0 * k, w - 105.0 * k, 177.0 * k));
        (r, vec![(w - 51.0 * k, 193.0 * k, 51.0 * k), (w - 147.0 * k, 229.0 * k, 51.0 * k)])
    }

    /// Both screens, every size of the display, either way up, every way of steering and gearbox: nothing of the pad stands on the race
    /// display, on the car, on another control or outside the screen.
    #[test]
    fn nothing_stands_on_anything() {
        for (w, h, hs) in [(2853.0, 2007.0, 3.0), (2853.0, 2007.0, 3.75), (2853.0, 2007.0, 4.181), (2034.0, 1398.0, 2.9125)] {
            for original in [false, true] {
                for camera in [false, true] {
                    for steer in TouchSteer::ALL {
                        for manual in [false, true] {
                            let wide: f32 = w / hs;
                            let beside = !original && 249.0 + block_on(wide) <= wide / 2.0 - 122.0;
                            let d = Duo { w: w / PT, h: h / PT, hud: hs / PT, original, beside, camera: camera && w < 2400.0, panel: false, steer, manual };
                            let what = format!("{w}x{h} @{hs} original {original} camera {camera} {steer:?} manual {manual}");
                            let spots = d.spots();
                            let (rects, dials) = display(&d);
                            // the widest car seen from behind, 0.21 of the height each side from its roof down
                            let car = (d.w / 2.0 - 0.21 * d.h, 0.6 * d.h, d.w / 2.0 + 0.21 * d.h, d.h);
                            for (i, a) in spots.iter().enumerate() {
                                let (c, x, y, r) = *a;
                                assert!(x - r >= 0.0 && y - r >= 0.0 && x + r <= d.w && y + r <= d.h, "{what}: {c:?} off the screen");
                                for q in rects.iter().chain([&car]) {
                                    let gap = (x - x.clamp(q.0, q.2)).hypot(y - y.clamp(q.1, q.3)) - r;
                                    assert!(gap >= 0.0, "{what}: {c:?} {x} {y} on {q:?} by {gap}");
                                }
                                for q in &dials {
                                    let gap = (x - q.0).hypot(y - q.1) - r - q.2;
                                    assert!(gap >= 0.0, "{what}: {c:?} {x} {y} on the dial {q:?} by {gap}");
                                }
                                for b in &spots[i + 1..] {
                                    let gap = (x - b.1).hypot(y - b.2) - r - b.3;
                                    assert!(gap >= 2.0, "{what}: {c:?} on {:?} by {gap}", b.0);
                                }
                            }
                            // the outer camera, 50 points from the corner either way and 17 in radius, under no control
                            if d.camera {
                                assert!(spots.iter().all(|s| (s.1 - d.w + 52.0).hypot(s.2 - d.h + 50.0) >= s.3 + 17.0), "{what}");
                            }
                            if steer == TouchSteer::Fixed {
                                let ((x, y), r) = (d.stick(), STICK_REACH * UNIT);
                                assert!(rects.iter().chain([&car]).all(|q| (x - x.clamp(q.0, q.2)).hypot(y - y.clamp(q.1, q.3)) >= r), "{what}: the stick");
                            }
                        }
                    }
                }
            }
        }
    }
}
