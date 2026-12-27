use super::{ChannelEase, KeyPlayer, REVERSE_ON, siren_turn};

/// The frames' steps the app hands slot 9 (`open-unleashed` `fe_step_ms`): the real time of each
/// frame in whole ms, the fraction carried to the next — a millisecond clock read every frame.
fn steps(fps: f32, secs: f32) -> Vec<u32> {
    let mut carry = 0.0f32;
    (0..(fps * secs).round() as u32)
        .map(|_| {
            let want = 1000.0 / fps + carry;
            let ms = want.floor().clamp(0.0, 250.0) as u32;
            carry = (want - ms as f32).clamp(0.0, 1.0);
            ms
        })
        .collect()
}

/// The state of the siren, the wing, the pop-up lamps and a driver gesture after `secs` of frames
/// at `fps`, each frame advanced by `step(fps)` ms.
fn state(fps: f32, secs: f32, fixed: Option<u32>) -> (u64, f32, f32, f32, (u32, u32, f32)) {
    let (mut clock, mut wing, mut lamp, mut gesture) = (0u64, ChannelEase::default(), ChannelEase::default(), KeyPlayer::default());
    let (mut w, mut l) = (0.0, 0.0);
    // a gesture's table over a long travel (2400 ms), so it is still running at every sample
    gesture.start(REVERSE_ON[2], 0, 2400);
    let frames = steps(fps, secs);
    for ms in frames.iter().map(|&ms| fixed.unwrap_or(ms)) {
        clock += ms as u64;
        // 30 m/s, over the 80 km/h gate: the wing rises toward animation 2's length 6 over 2000 ms
        w = wing.wing_step(ms, 30.0, 6.0);
        l = lamp.lamp_step(ms, true);
        gesture.step(clock);
    }
    (clock, siren_turn(clock), w, l, (gesture.frame, gesture.next, gesture.frac))
}

/// The same real time gives the same animation state at any frame rate (the
/// original's clocks are `GetTickCount`, `rdtsc` and the 128 Hz timer, `car-model.md` "Slot 9's
/// clock"); the old fixed 16 ms a frame ran them at fps / 62.5.
#[test]
fn slot_9_clocks_are_frame_rate_independent() {
    for secs in [1.0f32 / 3.0, 2.0 / 3.0, 1.0, 4.0 / 3.0] {
        let (c0, s0, w0, l0, g0) = state(60.0, secs, None);
        for fps in [30.0f32, 60.0, 75.0, 120.0, 144.0, 240.0] {
            let (c, s, w, l, g) = state(fps, secs, None);
            assert!(c.abs_diff((secs * 1000.0).round() as u64) <= 2, "{fps} fps {secs} s: clock {c}");
            assert!(c.abs_diff(c0) <= 2, "{fps} fps {secs} s: clock {c} vs {c0}");
            let ds = (s - s0).abs();
            assert!(ds.min(1.0 - ds) <= 2.0 / 128.0 + 1e-6, "{fps} fps {secs} s: siren {s} vs {s0}");
            // the easers start on the frame that re-arms them (`start = GetTickCount()` that frame,
            // 0x438A50…0x438A55), so their travel trails the clock by one frame: within that frame and 2 ms
            let lag = 1000.0 / fps.min(60.0) + 2.0;
            assert!((w - w0).abs() <= 6.0 * lag / 2000.0 + 1e-4, "{fps} fps {secs} s: wing {w} vs {w0}");
            assert!((l - l0).abs() <= lag / 1000.0 + 1e-4, "{fps} fps {secs} s: lamps {l} vs {l0}");
            // the gesture: the same key pair, the fraction within 2 ms of travel (2 keys over 2400 ms)
            assert!(g.0 == g0.0 && g.1 == g0.1 && (g.2 - g0.2).abs() <= 2.0 * 2.0 / 2400.0 + 1e-4, "{fps} fps {secs} s: gesture {g:?} vs {g0:?}");
        }
    }
    // the defect it replaces: 16 ms a frame at 120 fps ran 1.92 s of animation in 1 s
    assert_eq!(state(120.0, 1.0, Some(16)).0, 1920);
}

/// The numeric trace of the report (`cargo test -p nfs-game slot_9_trace -- --nocapture`): the
/// siren's phase, the wing and the lamps over the same real time, the old fixed step against the
/// real one, at 60 and 120 fps.
#[test]
fn slot_9_trace() {
    eprintln!("  t s  | fps | step  | clock ms | siren turn | wing (0..6) | lamps (0..1)");
    for secs in [0.25f32, 0.5, 1.0] {
        for fps in [60.0f32, 120.0] {
            for (name, fixed) in [("16 ms", Some(16)), ("real", None)] {
                let (c, s, w, l, _) = state(fps, secs, fixed);
                eprintln!("  {secs:4.2} | {fps:3} | {name:5} | {c:8} | {s:10.4} | {w:11.3} | {l:.3}");
            }
        }
    }
}
