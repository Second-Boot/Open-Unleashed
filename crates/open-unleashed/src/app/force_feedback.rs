//! Force feedback: the original's producers ([`nfs_physics::force_feedback`], read to the
//! instruction, `RE/notes/force-feedback.md`) wired to the race loop, and the one place where their
//! DirectInput effect parameters are **approximated** onto what the rumble backend can drive (a pad's two rumble
//! motors, [`nfs_input::ff`]). The producers' output never reaches the simulation.
//!
//! What is the original's: when the driver runs (every Sc32 tick, before the player's physics
//! step, 0x4121B0 / 0x4123E0), which effect gets which parameters (`FfCommand`), the five `FF.*`
//! levels as the per-effect gains and the total, the jolt's direction / duration / magnitude and its
//! re-arm window, the pause stop (0x412030…).
//!
//! The port's choices are **PORT-DEVIATION D24** (each labelled where it is made):
//! * **A1, the device.** The original arms force feedback only when the player has a
//!   force-feedback-capable DirectInput device bound in the control config (0x4116D0, 0x411D20) and
//!   picks the *last* such device of 32. The port arms it on the **first** connected device SDL3 can
//!   drive effects on (a wheel or another non-pad joystick with an SDL haptic device,
//!   `Gamepads::haptic_device`), whatever the bindings, else on a connected pad that supports rumble
//!   (`SDL_RumbleGamepad` on every OS). The haptic device is a wheel to 0x412D5A's class test
//!   (`devtype & 0xFF00 == 0x600` — `dwDevType` of the legacy `DIDEVICEINSTANCE` (0x56FDB0, filled by `GetDeviceInfo`, returned by 0x532E10 kind 2): subtype 6 = `DIDEVTYPEJOYSTICK_WHEEL`) when SDL types it
//!   `SDL_JOYSTICK_TYPE_WHEEL`; a pad never is (an Xbox pad is GAMEPAD, subtype 4 — `force-feedback.md` §2).
//! * **A2, the effect types — a pad only.** A haptic device gets the four effects one for one
//!   ([`di_call`], `nfs_input::ff::sdl_effect`; units and millisecond rounding there). On a pad the backend has constant strong / weak motor magnitudes only (50 ms ticks).
//!   Road (a square wave of 6…17 Hz, magnitude ≤ 5000 of 10000) → the strong motor at a constant
//!   level `magnitude · gain/50 · total/50` ([`pad_level`]: the factory 50 is the effect's own
//!   magnitude, 100 doubles it up to the motor's full); engine (a sine, 10…35 Hz) → **nothing**
//!   (ISS8-PAD 2026-12-06: the original gives a pad no force feedback at all); jolt (a constant force
//!   with a polar direction and an envelope) → a pulse of **both** motors at the original's own law
//!   [`level`] (¼ of the magnitude at the factory 50 / 50, ISS8-PAD) for its duration, at least
//!   [`MIN_PULSE_MS`], split between the two motors by the contact's side ([`jolt_split`], ISS8-PAD2: the direction's
//!   lateral share, the louder motor at the level, the other at up to half of it). *(Until PAD-FF 2026-10-27 every
//!   effect took `level`: at the factory 50 / 50 a crash was a quarter of the strong motor over the
//!   engine's buzz on the weak one, the road 6…12 %, and the landing's 500 µs jolt a 1 ms call no
//!   motor spins up in — on an Xbox pad a crash was hardly felt and a landing not at all.)* The spring that
//!   carries the grip / self-aligning feel (`FfCommand::Spring`) has **no counterpart on a pad** and
//!   is not output. ENHANCEMENT E54 (off by default, ISS8-PAD2): the road effect also drives the Xbox One / Series impulse
//!   triggers ([`pad_triggers`]); nothing else does.
//! * **A3, the clock.** `[0x6559E0]`, the 128 Hz counter the jolt's re-arm window and left/right
//!   parity read, is the simulation's own: `2 · tick`, plus 1 for the collision pass (the effect
//!   only needs a monotonic counter).

use super::*;
use nfs_input::ff::{DiCall, DiSlot, Motor};
use nfs_physics::force_feedback::{FfCar, FfCommand, FfEffect, FfLevels, ForceFeedback};

/// `DICONDITION` / `dwGain` scale: a level is a percentage, the effect's magnitude a figure of 10000.
fn level(magnitude: i32, gain: i32, total: i32) -> f32 {
    (magnitude as f32 / 10000.0) * (gain as f32 / 100.0) * (total as f32 / 100.0)
}

/// A2 on a pad: the factory level 50 of both the effect's gain and the total is the effect's own
/// magnitude, capped at the motor's full (PORT-DEVIATION D24).
fn pad_level(magnitude: i32, gain: i32, total: i32) -> f32 {
    ((magnitude as f32 / 10000.0) * (gain as f32 / 50.0) * (total as f32 / 50.0)).min(1.0)
}

/// ISS8-PAD2, PORT-DEVIATION D24 A2: how much quieter the motor on the far side of a jolt runs for a hit straight from one
/// side (the contact's lateral share 1); a hit from the front or the rear keeps both at the level.
const JOLT_SIDE_DROP: f32 = 0.5;

/// ISS8-PAD2: the contact's lateral share, -1 (the car's left) ... +1 (its right), from the jolt's polar `direction`
/// (degrees, 0x412230: `dir = atan2(b.x, -b.z)` in turns x 180, `b` the contact point in the car's body frame, +x right, +z
/// forward, so `dir` is half the contact's angle from the rear and only (0, 90] (right of the axis) and (270, 360) (left)
/// occur; the landing jolt's 45 / 315 are 0x41251C's). The full angle is `2 * dir`, its sine the lateral share: a pure
/// side hit (`dir` 45 / 315) is +-1, a hit on the axis (0, 90, 180, 270, 360: the rear, the nose, the scrape's 0) is 0.
fn jolt_side(direction: i32) -> f32 {
    (2.0 * direction as f32).to_radians().sin()
}

/// ISS8-PAD2 (PORT-DEVIATION D24 A2, a pad stand-in for the force direction a pad has no axis for): the jolt's level split
/// over the two motors by the contact's side. The Xbox convention (SDL's `low_frequency_rumble` / `high_frequency_rumble`):
/// the strong motor is the **left** grip, the weak one the **right**. The motor on the contact's side runs at the original's own
/// `level`, the far one at `level * (1 - 0.5 * |side|)`: both at the level for an axial hit, 2 : 1 for a pure side hit. So no
/// motor exceeds the level of section 17 and the level law stays; a hit from the right drives the weak (high-frequency, lighter)
/// motor more, which also makes a right hit feel lighter than a left one of the same magnitude - the motors' own asymmetry.
fn jolt_split(level: f32, direction: i32) -> (f32, f32) {
    let side = jolt_side(direction);
    let far = level * (1.0 - JOLT_SIDE_DROP * side.abs());
    if side > 0.0 { (far, level) } else { (level, far) }
}

/// ENHANCEMENT E54: the share of the road rumble's motor level (`pad_level`) the impulse triggers get - modest, the triggers
/// are small motors right under the fingers.
const TRIGGER_ROAD_SHARE: f32 = 0.5;

/// A2: the shortest pulse a pad gets — a rumble motor needs about this long to spin up, and the
/// landing's jolt is 500 µs (0x41251C).
const MIN_PULSE_MS: u32 = 100;

impl App {
    /// The five `FF.*` accessors, the first dword of the original's five option globals
    /// `[0x657BC8…0x657C48]` (`forcefeedback.lay`, 0…100, default 50).
    ///
    /// Called each Sc32 tick before the producers run: it also hands ENHANCEMENT E54's level to the pad (the rumble output only,
    /// never the simulation).
    pub(crate) fn ff_levels(&mut self) -> FfLevels {
        self.gamepads.set_trigger_rumble(self.enh.is_on(nfs_renderer::E54));
        let v = |n: &str| self.range_value(n).map_or(50, |r| r.0);
        FfLevels {
            total: v("FF.TotalVolume"),
            road: v("FF.RoadVolume"),
            engine: v("FF.EngineVolume"),
            collision: v("FF.CollisionVolume"),
            grip: v("FF.RoadGripVolume"),
        }
    }

    /// 0x4121B0 / 0x412150, at a race's start: the FF state is made afresh (A1).
    pub(crate) fn ff_arm(&mut self) {
        let _ = self.gamepads.take_ff_hotplug();
        self.gamepads.rumble_stop_all();
        // A1: a device with SDL haptic effects first (0x411D20 creates the four effects and sets the
        // device gain from `FF.TotalVolume`, 0x5333A0), else a pad's rumble
        let total = self.ff_levels().total;
        if let Some(wheel) = self.gamepads.haptic_arm(total) {
            let levels = self.ff_levels();
            tracing::info!(?levels, "force feedback: armed — {}", self.gamepads.haptic_describe());
            self.ff = Some(ForceFeedback::new(true, wheel));
            return;
        }
        // TEST GLUE `NFS_FF_LOG=<csv>`: the producers run without a device and the pad levels are logged
        let enabled = self.gamepads.rumble_supported() || ff_log::on();
        let levels = self.ff_levels();
        tracing::info!(?levels, "force feedback: {} — {}", if enabled { "armed" } else { "off" }, self.gamepads.rumble_describe());
        self.ff = Some(ForceFeedback::new(enabled, false));
    }

    /// 0x412030 / 0x412090 / 0x4120F0, the pause's stop-all.
    pub(crate) fn ff_stop_all(&mut self) {
        if let Some(ff) = self.ff.as_mut() {
            let cmds = ff.stop_all();
            ff_output(&mut self.gamepads, &cmds, self.ff_levels.total);
        }
    }
}

/// PAD-HANG: whether a force-feedback device connected mid-race re-arms (0x4121B0 runs once, at the
/// race's start): in a race whose force feedback found no device, or one on a pad's rumble when a
/// device with haptic effects (a wheel) has arrived — A1's order. A second pad changes nothing.
pub(crate) fn ff_rearm_wanted(in_race: bool, ff: Option<&ForceFeedback>, haptic_armed: bool, haptic_present: bool) -> bool {
    in_race && ff.is_some_and(|f| !f.enabled || (!haptic_armed && haptic_present))
}

/// What the force-feedback driver reads of the tick besides the car: the five levels, whether a replay is
/// playing, and the game tick (the effects' 128 Hz counter, [`ff_clock`]).
#[derive(Clone, Copy)]
pub(crate) struct FfTick {
    pub(crate) levels: FfLevels,
    pub(crate) replay: bool,
    pub(crate) tick: u64,
}

/// The tick's contact for [`ff_collision`]: the contact word, the body point and the magnitude.
pub(crate) struct FfContact {
    pub(crate) kind: u32,
    pub(crate) body_point: Vec3,
    pub(crate) magnitude: f32,
}

/// The 128 Hz counter the port feeds the effects (A3).
pub(crate) fn ff_clock(tick: u64) -> i32 {
    (tick as i32).wrapping_mul(2)
}

/// The platform call as the haptic backend's [`DiCall`]: the same arguments, one for one.
pub(crate) fn di_call(c: &FfCommand) -> DiCall {
    let slot = |e: FfEffect| match e {
        FfEffect::Collision => DiSlot::Constant,
        FfEffect::Road => DiSlot::Square,
        FfEffect::Engine => DiSlot::Sine,
        FfEffect::Grip => DiSlot::Spring,
    };
    match *c {
        FfCommand::Stop(e) => DiCall::Stop(slot(e)),
        FfCommand::Periodic { effect, magnitude, period_us, gain, .. } => DiCall::Periodic { slot: slot(effect), magnitude, period_us, gain },
        FfCommand::Spring { x, y, gain } => DiCall::Spring { x: (x.offset, x.coefficient), y: (y.offset, y.coefficient), gain },
        FfCommand::Jolt { magnitude, duration_us, direction, attack_level, attack_time, fade_level, fade_time, gain } => {
            DiCall::Constant { magnitude, duration_us, direction, attack_level, attack_time, fade_level, fade_time, gain }
        }
    }
}

/// Send the platform calls to the armed haptic device, or map them onto the pad's rumble (A2).
pub(crate) fn ff_output(pads: &mut nfs_input::gamepad::Gamepads, cmds: &[FfCommand], total: i32) {
    if pads.haptic_armed() {
        for c in cmds {
            pads.haptic_call(&di_call(c));
        }
        return;
    }
    for c in cmds {
        if !matches!(c, FfCommand::Spring { .. }) {
            tracing::debug!(?c, "force feedback command");
        }
        match pad_output(c, total) {
            PadOut::Sustain(motor, l) => {
                ff_log::sustain(motor == Motor::Strong, l);
                pads.rumble_sustain(motor, l);
            }
            PadOut::Pulse(s, w, ms) => {
                ff_log::pulse(s, w, ms as i32 * 1000);
                pads.rumble_pulse(s, w, ms);
            }
            PadOut::None => {}
        }
        // ENHANCEMENT E54: the road effect on the impulse triggers (the switch is the pad's own flag, `Gamepads::set_trigger_rumble`)
        if let Some(l) = pad_triggers(c, total) {
            ff_log::trigger(if pads.trigger_rumble_enabled() { l } else { 0.0 });
            pads.rumble_triggers(l);
        }
    }
}

/// What one command becomes on a pad's two rumble motors (A2, ISS8-PAD).
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) enum PadOut {
    Sustain(Motor, f32),
    /// both motors (strong, weak), milliseconds
    Pulse(f32, f32, u32),
    None,
}

/// The pad mapping of one platform call (PORT-DEVIATION D24 A2, `force-feedback.md` §17):
/// * road (square) -> the strong motor at [`pad_level`] (unchanged since PAD-FF);
/// * engine (sine) -> **nothing** (the original gives an Xbox pad no force feedback at all and
///   a DirectInput device the sine at 11.8 % even at idle; a pad's motor buzz under everything was not wanted); its stop
///   still clears the weak motor;
/// * jolt (constant force) -> both motors at the original's own law [`level`] (magnitude · gain/100 · total/100, a quarter at the
///   factory 50 / 50), split by the contact's side ([`jolt_split`]), the original's duration, at least [`MIN_PULSE_MS`] (a motor
///   cannot spin up in the landing's 500 us);
/// * the spring has no counterpart.
pub(crate) fn pad_output(c: &FfCommand, total: i32) -> PadOut {
    match *c {
        FfCommand::Stop(FfEffect::Road) => PadOut::Sustain(Motor::Strong, 0.0),
        FfCommand::Stop(FfEffect::Engine) => PadOut::Sustain(Motor::Weak, 0.0),
        FfCommand::Periodic { effect: FfEffect::Road, magnitude, gain, .. } => PadOut::Sustain(Motor::Strong, pad_level(magnitude, gain, total)),
        FfCommand::Jolt { magnitude, duration_us, direction, gain, .. } => {
            let (strong, weak) = jolt_split(level(magnitude, gain, total), direction);
            PadOut::Pulse(strong, weak, ((duration_us.max(0) / 1000) as u32).max(MIN_PULSE_MS))
        }
        _ => PadOut::None,
    }
}

/// ENHANCEMENT E54: what one command asks of the impulse triggers: the road effect (square, 0x4128B0) at
/// [`TRIGGER_ROAD_SHARE`] of its motor level, its stop (below 2 mph, smooth asphalt, the pause) at 0; nothing for the rest.
/// Whether they are driven at all is the switch, checked in `Gamepads::rumble_triggers`.
pub(crate) fn pad_triggers(c: &FfCommand, total: i32) -> Option<f32> {
    match *c {
        FfCommand::Stop(FfEffect::Road) => Some(0.0),
        FfCommand::Periodic { effect: FfEffect::Road, magnitude, gain, .. } => Some(pad_level(magnitude, gain, total) * TRIGGER_ROAD_SHARE),
        _ => None,
    }
}

/// The driver 0x4123E0, once per Sc32 tick, before the player's physics step (priority 10 against
/// the car's 0x1E): reads the car as the previous tick left it.
pub(crate) fn ff_drive(ff: &mut Option<ForceFeedback>, pads: &mut nfs_input::gamepad::Gamepads, t: FfTick, car: &FfCar) {
    let FfTick { levels, replay, tick } = t;
    let Some(ff) = ff.as_mut() else { return };
    if !ff.enabled {
        return;
    }
    let cmds = ff.tick(car, levels, replay, ff_clock(tick));
    ff_output(pads, &cmds, levels.total);
    ff_log::row(tick, car);
}

/// **TEST GLUE** `NFS_FF_LOG=<csv>` (ISS8-RUMBLE): with no pad connected the producers still run and,
/// every Sc32 tick, the pad's sustained levels (what `SDL_RumbleGamepad` would get, quantised to
/// [`nfs_input::ff::quantise`]) are written beside the car's speed, rpm and surface nibble; jolts as
/// their own rows. Output only.
mod ff_log {
    use std::cell::RefCell;
    use std::io::Write;

    thread_local! {
        static LOG: RefCell<Option<(std::fs::File, f32, f32, f32)>> = RefCell::new(
            std::env::var_os("NFS_FF_LOG").and_then(|p| std::fs::File::create(p).ok()).map(|mut f| {
                let _ = writeln!(f, "tick,kmh,rpm,surface,strong,weak,strong_u16,weak_u16,trigger,trigger_u16,event");
                (f, 0.0, 0.0, 0.0)
            })
        );
    }

    pub(super) fn on() -> bool {
        LOG.with(|l| l.borrow().is_some())
    }

    pub(super) fn sustain(strong: bool, level: f32) {
        LOG.with(|l| {
            if let Some((_, s, w, _)) = l.borrow_mut().as_mut() {
                *(if strong { s } else { w }) = level;
            }
        });
    }

    pub(super) fn trigger(level: f32) {
        LOG.with(|l| {
            if let Some((_, _, _, t)) = l.borrow_mut().as_mut() {
                *t = level;
            }
        });
    }

    pub(super) fn pulse(strong: f32, weak: f32, duration_us: i32) {
        LOG.with(|l| {
            if let Some((f, ..)) = l.borrow_mut().as_mut() {
                let _ = writeln!(f, ",,,,,,,,,,jolt strong {strong:.3} weak {weak:.3} for {duration_us} us");
            }
        });
    }

    pub(super) fn row(tick: u64, car: &nfs_physics::force_feedback::FfCar) {
        LOG.with(|l| {
            if let Some((f, s, w, t)) = l.borrow_mut().as_mut() {
                let q = nfs_input::ff::quantise;
                let _ = writeln!(f, "{tick},{:.1},{:.0},{},{s:.4},{w:.4},{},{},{t:.4},{},", car.speed.abs() * 3.6, car.rpm, car.surface, q(*s), q(*w), q(*t));
            }
        });
    }
}

/// 0x40F740 → 0x412230, for the player's car, after the tick's contact words are final.
pub(crate) fn ff_collision(ff: &mut Option<ForceFeedback>, pads: &mut nfs_input::gamepad::Gamepads, t: FfTick, car: &FfCar, contact: FfContact) {
    let FfTick { levels, replay, tick } = t;
    let FfContact { kind, body_point, magnitude } = contact;
    let Some(ff) = ff.as_mut() else { return };
    if !ff.enabled {
        return;
    }
    tracing::debug!(kind, magnitude, "force feedback: the player's contact (0x412230)");
    let cmds = ff.collision_jolt(car, nfs_physics::force_feedback::FfImpact { kind, body_point, magnitude }, levels, replay, ff_clock(tick).wrapping_add(1));
    ff_output(pads, &cmds, levels.total);
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A2 (PAD-FF): on a pad the factory 50 / 50 is the effect's own magnitude, 100 / 100 is capped at
    /// full, 0 is off.
    #[test]
    fn a_pads_levels_are_relative_to_the_factory_fifty() {
        assert_eq!(pad_level(10000, 50, 50), 1.0);
        assert_eq!(pad_level(5000, 50, 50), 0.5);
        assert_eq!(pad_level(5000, 100, 100), 1.0);
        assert_eq!(pad_level(10000, 25, 50), 0.5);
        assert_eq!(pad_level(10000, 0, 50), 0.0);
        assert_eq!(level(10000, 50, 50), 0.25);
    }

    /// PAD-HANG: a pad arriving after the race armed with nothing is armed; one arriving beside the
    /// armed pad is not; a wheel arriving beside an armed pad takes over (A1); outside a race nothing.
    #[test]
    fn a_hot_plugged_device_rearms_force_feedback() {
        let off = ForceFeedback::new(false, false);
        let on = ForceFeedback::new(true, false);
        assert!(ff_rearm_wanted(true, Some(&off), false, false));
        assert!(!ff_rearm_wanted(true, Some(&on), false, false));
        assert!(ff_rearm_wanted(true, Some(&on), false, true));
        assert!(!ff_rearm_wanted(true, Some(&on), true, true));
        assert!(!ff_rearm_wanted(false, Some(&off), false, false));
        assert!(!ff_rearm_wanted(true, None, false, false));
    }

    fn jolt(magnitude: i32, duration_us: i32) -> FfCommand {
        FfCommand::Jolt { magnitude, duration_us, direction: 0, attack_level: 0, attack_time: 0, fade_level: 0, fade_time: 0, gain: 50 }
    }

    /// ISS8-PAD: no engine rumble on a pad at any rpm; the jolt is the original's law (¼ at 50 / 50) with the
    /// original's duration, 100 ms at least; the road is as before.
    #[test]
    fn a_pad_gets_no_engine_and_the_originals_jolt_level() {
        for m in [4710, 5020, 8000] {
            let e = FfCommand::Periodic { effect: FfEffect::Engine, magnitude: m, hz: 12, period_us: 80_000, gain: 50 };
            assert_eq!(pad_output(&e, 50), PadOut::None);
        }
        assert_eq!(pad_output(&FfCommand::Stop(FfEffect::Engine), 50), PadOut::Sustain(Motor::Weak, 0.0));
        assert_eq!(pad_output(&jolt(10000, 150_000), 50), PadOut::Pulse(0.25, 0.25, 150));
        assert_eq!(pad_output(&jolt(5000, 500_000), 50), PadOut::Pulse(0.125, 0.125, 500));
        assert_eq!(pad_output(&jolt(10000, 500), 50), PadOut::Pulse(0.25, 0.25, MIN_PULSE_MS));
        assert_eq!(pad_output(&jolt(10000, 150_000), 100), PadOut::Pulse(0.5, 0.5, 150));
        let r = FfCommand::Periodic { effect: FfEffect::Road, magnitude: 4000, hz: 12, period_us: 80_000, gain: 50 };
        assert_eq!(pad_output(&r, 50), PadOut::Sustain(Motor::Strong, 0.4));
    }

    fn jolt_gain(direction: i32, gain: i32) -> FfCommand {
        FfCommand::Jolt { magnitude: 10000, duration_us: 150_000, direction, attack_level: 0, attack_time: 0, fade_level: 0, fade_time: 0, gain }
    }

    fn jolt_at(direction: i32) -> FfCommand {
        jolt_gain(direction, 50)
    }

    fn split(direction: i32) -> (f32, f32) {
        match pad_output(&jolt_at(direction), 50) {
            PadOut::Pulse(s, w, _) => (s, w),
            o => panic!("{o:?}"),
        }
    }

    fn near(a: (f32, f32), b: (f32, f32)) {
        assert!((a.0 - b.0).abs() < 1e-5 && (a.1 - b.1).abs() < 1e-5, "{a:?} != {b:?}");
    }

    /// ISS8-PAD2: the dir the original computes for a contact point (0x4122C0...0x412330, `b` = body frame, +x right, +z forward)
    /// and the pad's split: the louder motor on the contact's side at the level (a quarter at 50 / 50), the far one at up to half of it.
    #[test]
    fn a_jolt_is_split_by_the_contacts_side() {
        let dir = |x: f64, z: f64| {
            let mut a = nfs_math::portable::atan2(x, -z) * 0.159_154_943_091_895_35;
            if a < 0.0 {
                a += 2.0;
            }
            (a * 180.0).round() as i32
        };
        // right of the car: the weak (right-grip) motor at the level, the strong one at half
        assert_eq!(dir(1.0, 0.0), 45);
        near(split(dir(1.0, 0.0)), (0.125, 0.25));
        // left: the strong (left-grip) motor at the level
        assert_eq!(dir(-1.0, 0.0), 315);
        near(split(dir(-1.0, 0.0)), (0.25, 0.125));
        // front (+z) and rear (-z): both at the level
        near(split(dir(0.0, 2.0)), (0.25, 0.25));
        near(split(dir(0.0, -2.0)), (0.25, 0.25));
        // the scrape's direction 0 and the landing jolt's 45 / 315 (0x4123AA, 0x41252B)
        near(split(0), (0.25, 0.25));
        near(split(45), (0.125, 0.25));
        near(split(315), (0.25, 0.125));
        // a front-right quarter: in between
        let (s, w) = split(dir(1.0, 1.0));
        assert!(w > s && s > 0.125 && s < 0.25, "{s} {w}");
        // never more than the level, never less than half of it
        for d in 0..=360 {
            let (s, w) = split(d);
            assert!(s.max(w) <= 0.25 + 1e-6 && s.min(w) >= 0.125 - 1e-6, "dir {d}: {s} {w}");
        }
        // the level law is untouched: 100 / 100 doubles it
        match pad_output(&jolt_gain(315, 100), 100) {
            PadOut::Pulse(s, w, 150) => near((s, w), (1.0, 0.5)),
            o => panic!("{o:?}"),
        }
    }

    /// ENHANCEMENT E54: only the road effect reaches the triggers: its level at half of the strong motor's, its stop at 0.
    #[test]
    fn only_the_road_effect_drives_the_triggers() {
        let r = FfCommand::Periodic { effect: FfEffect::Road, magnitude: 4000, hz: 12, period_us: 80_000, gain: 50 };
        assert_eq!(pad_triggers(&r, 50), Some(0.2));
        assert_eq!(pad_triggers(&r, 100), Some(0.4));
        assert_eq!(pad_triggers(&FfCommand::Stop(FfEffect::Road), 50), Some(0.0));
        let e = FfCommand::Periodic { effect: FfEffect::Engine, magnitude: 4710, hz: 12, period_us: 80_000, gain: 50 };
        assert_eq!(pad_triggers(&e, 50), None);
        assert_eq!(pad_triggers(&jolt(10000, 150_000), 50), None);
        assert_eq!(pad_triggers(&FfCommand::Stop(FfEffect::Engine), 50), None);
        // the motors are as before
        assert_eq!(pad_output(&r, 50), PadOut::Sustain(Motor::Strong, 0.4));
    }
}
