//! The phone as the steering wheel: the accelerometer's reading as the steering.

use super::*;

/// PLATFORM GLUE (GitHub #39): the tilt's full turn and dead zone, in degrees.
const TILT_FULL: f32 = 30.0;
const TILT_DEAD: f32 = 2.0;
/// How fast the steering follows the reading: the time constant in seconds.
const TILT_TAU: f32 = 0.0387;
/// The parts of the gravity that tell which edge of the device is up: at least this much along its axis, at most this across it
/// (a phone lying flat or on end tells nothing).
const SIDE_MIN: f32 = 0.35;
const SIDE_MAX: f32 = 0.8;
/// The gravity in the screen's plane this close to a device's axis (the cosine of 30 degrees) tells that this axis stands upright.
const AXIS_COS: f32 = 0.866;
/// The other axis must stand upright this long (seconds) to be taken for it: a hard turn does not last so long, an opened foldable does.
const AXIS_HOLD: f32 = 2.0;
/// A reading weaker than this (m/s^2) is no gravity.
const GRAVITY_MIN: f32 = 1.0;

/// The accelerometer as the steering wheel (the tilt).
#[derive(Default)]
pub(super) struct Tilt {
    /// SDL's sensor, opened at the first use (0: none on this device, or not tried)
    sensor: usize,
    tried: bool,
    up: Up,
    /// the smoothed steering, -1..1
    pub(super) value: f32,
}

/// GitHub #52: which edge of the device is up, on the sensor's axes. A phone in landscape stands on its long side, so x is upright; a
/// foldable opened into landscape and a tablet whose natural orientation is landscape stand with y upright. No system call tells them
/// apart (SDL calls every iPhone's natural orientation portrait), the gravity does.
#[derive(Default, Clone, Copy, Debug)]
struct Up {
    /// y is the upright axis, not x; none until the gravity told it
    y: Option<bool>,
    /// the upright axis's end that is up, 1 or -1
    side: Option<f32>,
    /// how long the other axis has stood upright
    other: f32,
}

impl Up {
    /// The gravity `(x, y)` (parts of the whole) after `dt` seconds; true when the axis changed.
    fn feed(&mut self, x: f32, y: f32, dt: f32) -> bool {
        let plane = x.hypot(y);
        let told = (plane > SIDE_MIN && x.abs().max(y.abs()) > plane * AXIS_COS).then_some(y.abs() > x.abs());
        let changed = match (self.y, told) {
            (None, Some(_)) => true,
            (Some(a), Some(b)) if a != b => {
                self.other += dt;
                self.other >= AXIS_HOLD
            }
            _ => {
                self.other = 0.0;
                false
            }
        };
        if changed {
            *self = Up { y: told, side: None, other: 0.0 };
        }
        let (along, across) = if self.y == Some(true) { (y, x) } else { (x, y) };
        if along.abs() > SIDE_MIN && across.abs() < SIDE_MAX {
            self.side = Some(along.signum());
        }
        changed
    }

    /// The screen's horizontal edge off the horizon in degrees, clockwise positive.
    fn degrees(&self, x: f32, y: f32) -> f32 {
        let across = if self.y == Some(true) { -x } else { y };
        across.clamp(-1.0, 1.0).asin().to_degrees() * self.side.unwrap_or(1.0)
    }
}

/// The steering, -1..1, for the screen's edge `degrees` off the horizon.
fn steering(degrees: f32) -> f32 {
    ((degrees.abs() - TILT_DEAD) / (TILT_FULL - TILT_DEAD)).clamp(0.0, 1.0) * degrees.signum()
}

/// `value` after `dt` seconds on its way to `to`: the same turn at any frame rate.
fn follow(value: f32, to: f32, dt: f32) -> f32 {
    value + (to - value) * (1.0 - (-dt.max(0.0) / TILT_TAU).exp())
}

impl App {
    /// PLATFORM GLUE (GitHub #39): the accelerometer's reading as the steering, once a frame while driving. The
    /// angle is the screen's horizontal edge against the horizon: straight is level, however far the phone leans back, and nothing is
    /// remembered. SDL's axes are the device's (x right, y up in its natural, upright orientation; at rest the reading points up), so
    /// [`Up`] first tells which of them stands upright in the player's hands.
    pub(super) fn touch_tilt_frame(&mut self) {
        let dt = self.frame_dt;
        use nfs_window::sdl3_sys::{init, sensor, video};
        let t = &mut self.touch.tilt;
        if !t.tried {
            t.tried = true;
            // SAFETY: SDL is up (the window exists); the list SDL returns is freed with SDL_free, the sensor stays open for the run
            unsafe {
                if init::SDL_InitSubSystem(init::SDL_INIT_SENSOR) {
                    let mut n = 0;
                    let ids = sensor::SDL_GetSensors(&mut n);
                    if !ids.is_null() {
                        for i in 0..n.max(0) as usize {
                            let id = *ids.add(i);
                            if sensor::SDL_GetSensorTypeForID(id) == sensor::SDL_SENSOR_ACCEL {
                                t.sensor = sensor::SDL_OpenSensor(id) as usize;
                                break;
                            }
                        }
                        nfs_window::sdl3_sys::stdinc::SDL_free(ids.cast());
                    }
                }
            }
            tracing::info!(found = t.sensor != 0, "touch pad: the accelerometer for the tilt");
        }
        if t.sensor == 0 {
            return;
        }
        let mut d = [0.0f32; 3];
        // SAFETY: the sensor was opened above and is never closed; three floats are asked into a buffer of three
        let ok = unsafe { sensor::SDL_GetSensorData(t.sensor as *mut sensor::SDL_Sensor, d.as_mut_ptr(), 3) };
        let g = d[0].hypot(d[1]).hypot(d[2]);
        if !ok || g < GRAVITY_MIN {
            return;
        }
        let (x, y) = (d[0] / g, d[1] / g);
        if t.up.feed(x, y, dt) {
            tracing::info!(x = d[0], y = d[1], z = d[2], up = if t.up.y == Some(true) { "y" } else { "x" }, "touch pad: the tilt's upright axis");
        }
        if t.up.side.is_none() {
            // lying flat: the display's own orientation says it
            // SAFETY: SDL's video is up (the window exists)
            let o = unsafe { video::SDL_GetCurrentDisplayOrientation(video::SDL_GetPrimaryDisplay()) };
            t.up.side = Some(if o == video::SDL_ORIENTATION_LANDSCAPE_FLIPPED { -1.0 } else { 1.0 });
        }
        let sign = if nfs_game::config::cfg().nfs_tilt_invert.is_set() { -1.0 } else { 1.0 };
        let to = steering(t.up.degrees(x, y)) * sign;
        t.value = follow(t.value, to, dt);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_tilt_turns_alike_at_any_frame_rate() {
        let after = |fps: u32| (0..fps / 10).fold(0.0, |v, _| follow(v, 1.0, 1.0 / fps as f32));
        for fps in [30, 120] {
            assert!((after(fps) - after(60)).abs() < 1.0e-4, "{fps}");
        }
        // 60 frames a second take 0.35 of the way each
        assert!((follow(0.0, 1.0, 1.0 / 60.0) - 0.35).abs() < 0.002);
    }

    /// The device turned `deg` clockwise from standing on the edge opposite to `up` (its axes' up direction).
    fn held(up: (f32, f32), deg: f32) -> (f32, f32) {
        // turned clockwise, the world's up turns the other way on the device's axes
        let (s, c) = deg.to_radians().sin_cos();
        (up.0 * c - up.1 * s, up.0 * s + up.1 * c)
    }

    /// GitHub #52: whichever axis of the sensor stands upright, a turn to the right steers right by the same angle.
    #[test]
    fn the_tilt_steers_alike_on_every_edge() {
        for edge in [(1.0, 0.0), (-1.0, 0.0), (0.0, 1.0), (0.0, -1.0)] {
            let mut up = Up::default();
            let (x, y) = held(edge, 0.0);
            assert!(up.feed(x, y, 0.016));
            for deg in [-50.0, -20.0, 0.0, 20.0, 50.0] {
                let (x, y) = held(edge, deg);
                assert!(!up.feed(x, y, 0.016));
                assert!((up.degrees(x, y) - deg).abs() < 0.01, "{edge:?} {deg} {}", up.degrees(x, y));
            }
        }
    }

    #[test]
    fn a_hard_turn_keeps_the_upright_axis_and_an_opened_foldable_changes_it() {
        let mut up = Up::default();
        // lying flat tells nothing
        assert!(!up.feed(0.05, 0.1, 0.016) && up.y.is_none());
        up.feed(0.9, 0.0, 0.016);
        for _ in 0..60 {
            let (x, y) = held((1.0, 0.0), 80.0);
            assert!(!up.feed(x, y, 0.016));
            assert_eq!(steering(up.degrees(x, y)), 1.0);
        }
        // back to level: the count starts anew
        up.feed(0.9, 0.0, 0.016);
        assert_eq!((up.y, up.other), (Some(false), 0.0));
        assert!((0..130).any(|_| up.feed(0.0, 0.9, 0.016)));
        assert_eq!((up.y, up.side), (Some(true), Some(1.0)));
    }

    #[test]
    fn the_tilt_has_a_dead_zone_and_a_full_turn() {
        assert_eq!([0.0, 1.9, -1.9, 30.0, 45.0, -45.0].map(steering), [0.0, 0.0, 0.0, 1.0, 1.0, -1.0].map(|v: f32| v));
        assert!((steering(16.0) - 0.5).abs() < 1.0e-6);
    }
}
