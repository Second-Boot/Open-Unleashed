//! The phone as the steering wheel: the accelerometer's reading as the steering.

use super::*;

/// PLATFORM GLUE (GitHub #39): the tilt's full turn and dead zone, in degrees.
const TILT_FULL: f32 = 30.0;
const TILT_DEAD: f32 = 2.0;
/// How fast the steering follows the reading: the time constant in seconds.
const TILT_TAU: f32 = 0.0387;
/// The parts of the gravity that tell which long side is up: at least this much along the short side, at most this along the long one
/// (a phone lying flat or on end tells nothing).
const SIDE_MIN: f32 = 0.35;
const SIDE_MAX: f32 = 0.8;
/// A reading weaker than this (m/s^2) is no gravity.
const GRAVITY_MIN: f32 = 1.0;

/// The accelerometer as the steering wheel (the tilt).
#[derive(Default)]
pub(super) struct Tilt {
    /// SDL's sensor, opened at the first use (0: none on this device, or not tried)
    sensor: usize,
    tried: bool,
    /// which long edge of the device is up: 1 its right side, -1 its left one
    side: Option<f32>,
    /// the smoothed steering, -1..1
    pub(super) value: f32,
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
    /// remembered. SDL's axes are the device's (x right, y up in its natural, upright orientation; at rest the reading points up), so in
    /// landscape that edge is y, and x says which long side is up.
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
        if x.abs() > SIDE_MIN && y.abs() < SIDE_MAX {
            t.side = Some(x.signum());
        } else if t.side.is_none() {
            // lying flat: the display's own orientation says it
            // SAFETY: SDL's video is up (the window exists)
            let o = unsafe { video::SDL_GetCurrentDisplayOrientation(video::SDL_GetPrimaryDisplay()) };
            t.side = Some(if o == video::SDL_ORIENTATION_LANDSCAPE_FLIPPED { -1.0 } else { 1.0 });
        }
        let sign = if nfs_game::config::cfg().nfs_tilt_invert.is_set() { -1.0 } else { 1.0 };
        let to = steering(y.clamp(-1.0, 1.0).asin().to_degrees() * t.side.unwrap_or(1.0)) * sign;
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

    #[test]
    fn the_tilt_has_a_dead_zone_and_a_full_turn() {
        assert_eq!([0.0, 1.9, -1.9, 30.0, 45.0, -45.0].map(steering), [0.0, 0.0, 0.0, 1.0, 1.0, -1.0].map(|v: f32| v));
        assert!((steering(16.0) - 0.5).abs() < 1.0e-6);
    }
}
