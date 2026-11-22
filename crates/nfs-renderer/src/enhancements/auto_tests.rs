//! ENH-AUTO: the greedy choice on synthetic timings.
use super::*;

/// The steps add up to the full defaults, their light part to the light preset, and none turns on a scale / upscaler.
#[test]
fn the_auto_steps_add_up_to_the_presets() {
    let mut e = Enhancements::ORIGINAL;
    for (i, step) in AUTO_STEPS.iter().enumerate() {
        e = auto_with(e, step);
        if i + 1 == AUTO_LITE_STEPS {
            assert_eq!(e, Enhancements::lite(), "the first {AUTO_LITE_STEPS} steps are the light preset");
        }
        for s in [E3, E34, E37, E38] {
            assert_eq!(e.level(s), 0, "step {} sets {}", step.name, s.token());
        }
    }
    assert_eq!(e, auto_full(), "all the steps are the full defaults");
    assert_eq!(auto_full(), Enhancements::all(), "the defaults have no scale / upscaler on");
}

#[test]
fn the_auto_budget_is_the_capped_refresh_with_headroom() {
    let near = |a: f64, b: f64| (a - b).abs() < 0.01;
    assert!(near(auto_budget_ms(Some(60.0)), 13.333));
    assert!(near(auto_budget_ms(Some(144.0)), 13.333));
    assert!(near(auto_budget_ms(Some(30.0)), 26.667));
    assert!(near(auto_budget_ms(None), 13.333));
    assert!(near(auto_budget_ms(Some(0.0)), 13.333));
}

/// Run the chooser against a synthetic machine: a set's frame time is `base` plus each switch's cost at its level.
fn run_auto(budget: f64, base: f64, cost: &dyn Fn(Switch, u8) -> f64) -> AutoChooser {
    let mut c = AutoChooser::new(budget);
    let mut n = 0;
    while let Some(e) = c.next() {
        let ms = base + (0..REGISTRY.len()).map(|i| cost(Switch(i as u8), e.level(Switch(i as u8)))).sum::<f64>();
        c.record(ms);
        n += 1;
        assert!(n < 40, "the chooser does not end");
    }
    c
}

/// The ENH-LITE ablation's costs (Ice Lake GT1, 1080p, ms), scaled by `k`; every other entry 0.1 ms.
fn ablation(k: f64) -> impl Fn(Switch, u8) -> f64 {
    move |s, l| {
        if l == 0 {
            return 0.0;
        }
        let ms = match s {
            x if x == E7 => 1.7,
            x if x == E1 => {
                if l == 1 {
                    3.3
                } else {
                    4.1
                }
            }
            x if x == E9 => 8.4,
            x if x == E14 => 14.1,
            x if x == E13 => 3.1,
            x if x == E10 => 5.4,
            x if x == E36 => 4.3,
            x if x == E8 => 1.9,
            x if x == E15 => 11.0,
            x if x == E23 => {
                if l == 1 {
                    5.6
                } else {
                    6.8
                }
            }
            x if x == E2 => 0.3,
            _ => 0.1,
        };
        k * ms
    }
}

#[test]
fn a_strong_gpu_gets_the_full_defaults_in_two_probes() {
    let c = run_auto(13.33, 2.0, &ablation(0.1));
    assert_eq!(c.chosen(), auto_full());
    assert_eq!(c.probes.len(), 2);
    assert!(c.probes.iter().all(|p| p.taken));
}

#[test]
fn a_weak_gpu_gets_the_original_plus_the_cheap_entries() {
    // the original at 7.5 ms (about the HD 620 at 1080p), the ablation's costs as they are
    let c = run_auto(13.33, 7.5, &ablation(1.0));
    let e = c.chosen();
    // the cheap step (~1.1 ms), the HDR base (~2.1), the coat (~2.1) are taken; MSAA 2x (+3.3) no longer fits
    assert!(e.is_on(E2) && e.is_on(E7) && e.is_on(E8), "{}", e.describe());
    assert!(!e.is_on(E1) && !e.is_on(E9) && !e.is_on(E14) && !e.is_on(E10), "{}", e.describe());
    assert!(c.chosen_ms().unwrap() <= 13.33);
    // a costly step is skipped and the later ones still tried
    assert!(c.probes.iter().any(|p| p.name == "lamps" && !p.taken));
    assert!(c.probes.iter().any(|p| p.name == "bloom"));
}

#[test]
fn a_cheap_later_step_fits_after_a_costly_one_was_skipped() {
    // only MSAA is expensive here: everything else is taken around it
    let cost = |s: Switch, l: u8| if l == 0 { 0.0 } else if s == E1 { 50.0 } else { 0.05 };
    let c = run_auto(13.33, 5.0, &cost);
    let e = c.chosen();
    assert!(!e.is_on(E1));
    assert!(e.is_on(E9) && e.is_on(E14) && e.is_on(E23), "{}", e.describe());
}

#[test]
fn a_middle_gpu_starts_from_the_light_preset() {
    // the light preset fits (5 + ~14.2 * 0.4 = 10.7 ms), the full defaults do not
    let c = run_auto(13.33, 5.0, &ablation(0.4));
    assert_eq!(c.probes[2].name, "lite");
    assert!(c.probes[2].taken);
    let e = c.chosen();
    assert!(e.is_on(E7) && e.is_on(E1) && e.is_on(E23), "{}", e.describe());
    assert!(!c.probes.iter().any(|p| ["cheap", "hdr", "coat", "msaa2", "lamps"].contains(&p.name)), "{}", c.describe_probes());
    assert!(c.chosen_ms().unwrap() <= 13.33);
    assert_ne!(e, auto_full());
}

#[test]
fn a_machine_too_slow_for_the_original_gets_nothing() {
    let c = run_auto(13.33, 20.0, &ablation(1.0));
    assert_eq!(c.chosen(), Enhancements::ORIGINAL);
    assert_eq!(c.probes.len(), 1);
}

#[test]
fn a_stopped_choice_keeps_what_was_taken() {
    let mut c = AutoChooser::new(13.33);
    c.next();
    c.record(5.0);
    c.next();
    c.record(40.0);
    c.next();
    c.record(30.0); // the light preset
    let e = c.next().expect("the first step");
    c.record(6.0);
    c.next();
    c.stop();
    assert!(c.stopped);
    assert_eq!(c.chosen(), e);
    assert_eq!(c.next(), None);
}
