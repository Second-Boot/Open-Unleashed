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

/// E9-LITE: a step raises a level by the levels' order of value, never lowers one: E9's «light» (stored 3) is below «low» (1).
#[test]
fn a_step_raises_by_rank_not_by_number() {
    let lite = AutoStep { name: "t", levels: &[(E9, Enhancements::E9_LIGHT)] };
    let low = AutoStep { name: "t", levels: &[(E9, 1)] };
    let mut e = Enhancements::ORIGINAL;
    e = auto_with(e, &lite);
    assert_eq!(e.level(E9), Enhancements::E9_LIGHT);
    e = auto_with(e, &low);
    assert_eq!(e.level(E9), 1);
    assert_eq!(auto_with(e, &lite).level(E9), 1, "light does not lower low");
    e.set_level(E9, 2);
    assert_eq!(auto_with(e, &low).level(E9), 2);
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
            // E9-LITE: «light» measured on an Iris Plus G1 (`RE/notes/ENHANCEMENTS.md` E9-LITE), the other levels the ablation's
            x if x == E9 => {
                if l == Enhancements::E9_LIGHT {
                    1.5
                } else {
                    8.4
                }
            }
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
    // the cheap step (~1.1 ms), the HDR base (~2.1) and (E9-LITE) the sun shadows' «light» level (~1.5) are taken; the coat (~2.1)
    // and MSAA 2x (+3.3) no longer fit
    assert!(e.is_on(E2) && e.is_on(E7) && e.level(E9) == Enhancements::E9_LIGHT, "{}", e.describe());
    assert!(!e.is_on(E1) && !e.is_on(E8) && !e.is_on(E14) && !e.is_on(E10), "{}", e.describe());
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
    // the light preset fits (5 + ~15.7 * 0.4 = 11.3 ms), the full defaults do not
    let c = run_auto(13.33, 5.0, &ablation(0.4));
    assert_eq!(c.probes[2].name, "lite");
    assert!(c.probes[2].taken);
    let e = c.chosen();
    assert!(e.is_on(E7) && e.is_on(E1) && e.is_on(E23), "{}", e.describe());
    assert!(!c.probes.iter().any(|p| ["cheap", "hdr", "sunlite", "coat", "msaa2", "lamps"].contains(&p.name)), "{}", c.describe_probes());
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

/// Run a given chooser against a synthetic machine (as [`run_auto`]).
fn run_chooser(mut c: AutoChooser, base: f64, cost: &dyn Fn(Switch, u8) -> f64) -> AutoChooser {
    let mut n = 0;
    while let Some(e) = c.next() {
        let ms = base + (0..REGISTRY.len()).map(|i| cost(Switch(i as u8), e.level(Switch(i as u8)))).sum::<f64>();
        c.record(ms);
        n += 1;
        assert!(n < 40, "the chooser does not end");
    }
    c
}

#[test]
fn a_weak_gpu_does_not_measure_the_full_defaults_first() {
    // a weak machine: the light preset does not fit, the original does
    let c = run_chooser(AutoChooser::new_for(13.33, GpuClass::Weak), 5.0, &ablation(1.0));
    assert_eq!(c.probes[0].name, "original");
    assert!(c.probes.iter().all(|p| p.name != "full"), "{}", c.describe_probes());
    assert_eq!(c.probes[1].name, "lite");
    // the strong class still measures them second
    let s = run_chooser(AutoChooser::new_for(13.33, GpuClass::Strong), 5.0, &ablation(1.0));
    assert_eq!(s.probes[1].name, "full");
}

#[test]
fn a_weak_class_that_fits_everything_still_ends_on_the_full_defaults() {
    let c = run_chooser(AutoChooser::new_for(1000.0, GpuClass::Weak), 1.0, &|_, _| 0.1);
    assert_eq!(c.chosen(), auto_full(), "{}", c.describe_probes());
    assert!(!c.stopped);
}

/// ENH-AUTO-STABLE: a probe further than the band from the budget is decided by its one sample; one within the band on either
/// side is measured once more (the application: over a longer run of frames) and that sample decides.
#[test]
fn a_probe_at_the_budgets_edge_is_decided_by_a_long_sample() {
    let mut c = AutoChooser::new_for(13.33, GpuClass::Weak);
    assert_eq!(c.rule(), EdgeRule::Long);
    c.next();
    c.record(5.0);
    assert!(!c.wants_sample(), "far under the budget: decided");
    let lite = c.next().expect("the light preset");
    c.record(13.5); // over, within the band
    assert!(c.wants_sample());
    assert_eq!(c.next(), Some(lite), "the same set again");
    c.record(12.9); // the long sample fits: taken
    assert!(!c.wants_sample());
    assert_eq!((c.probes[1].samples.len(), c.probes[1].taken), (2, true), "{}", c.describe_probes());
    assert_eq!(c.chosen(), lite);
    assert!((c.chosen_ms().unwrap() - 12.9).abs() < 1e-9, "the long sample's time");
    // just under, the long sample over: not taken
    let step = c.next().expect("a step past the light preset");
    c.record(13.1);
    assert!(c.wants_sample());
    c.record(13.4);
    assert!(!c.probes[2].taken);
    assert_ne!(c.chosen(), step);
    assert_eq!(c.resamples(), 2);
    assert!(c.describe_probes().contains("lite=12.90(13.50/12.90)+"), "{}", c.describe_probes());
}

/// ENH-AUTO-STABLE, TEST GLUE `edge=both`: a probe just under the budget is measured again and taken only when that sample fits
/// too (the decision's time is the larger); one over it is not taken, with no second sample.
#[test]
fn the_both_fit_edge_rule() {
    let mut c = AutoChooser::new_for(13.33, GpuClass::Weak).with_rule(EdgeRule::BothFit);
    c.next();
    c.record(5.0);
    assert!(!c.wants_sample(), "far under the budget: decided");
    let lite = c.next().expect("the light preset");
    c.record(13.2); // under, within the band
    assert!(c.wants_sample());
    assert_eq!(c.next(), Some(lite), "the same set again");
    c.record(13.4); // the second over: not taken
    assert!(!c.wants_sample());
    assert_eq!((c.probes[1].samples.len(), c.probes[1].taken), (2, false), "{}", c.describe_probes());
    assert!((c.probes[1].ms - 13.4).abs() < 1e-9, "the larger sample");
    assert_eq!(c.chosen(), Enhancements::ORIGINAL);
    // just over: not taken, no second sample
    c.next();
    c.record(13.4);
    assert!(!c.wants_sample());
    assert!(!c.probes[2].taken && c.probes[2].samples.len() == 1);
    // just under twice: taken, at the larger sample
    let step = c.next().expect("the next step");
    c.record(13.0);
    assert!(c.wants_sample());
    c.record(13.2);
    assert!(c.probes[3].taken && c.chosen() == step);
    assert!((c.chosen_ms().unwrap() - 13.2).abs() < 1e-9);
    assert_eq!(c.resamples(), 2);
    assert!(c.describe_probes().contains("lite=13.40(13.20/13.40)"), "{}", c.describe_probes());
}

/// ENH-AUTO-STABLE, TEST GLUE `edge=median`: a probe at the edge on either side is measured again and decided by the samples'
/// median (two agreeing samples decide, a split takes a third).
#[test]
fn the_median_edge_rule() {
    let mut c = AutoChooser::new_for(13.33, GpuClass::Weak).with_rule(EdgeRule::Median);
    assert_eq!(c.next(), Some(Enhancements::ORIGINAL));
    c.record(5.0);
    assert!(!c.wants_sample(), "far under the budget: decided");
    let lite = c.next().expect("the light preset");
    c.record(13.2); // under, within the band
    assert!(c.wants_sample());
    assert_eq!(c.next(), Some(lite), "the same set again");
    c.record(13.5); // over: a split
    assert!(c.wants_sample());
    c.record(13.4);
    assert!(!c.wants_sample());
    let p = &c.probes[1];
    assert_eq!((p.name, p.samples.len(), p.taken), ("lite", 3, false), "{}", c.describe_probes());
    assert!((p.ms - 13.4).abs() < 1e-9, "the median");
    assert_eq!(c.chosen(), Enhancements::ORIGINAL);
    // two agreeing samples decide (just over twice: not taken; the band is symmetric)
    let step = c.next().expect("the first step");
    c.record(13.6);
    assert!(c.wants_sample());
    c.record(13.7);
    assert!(!c.wants_sample());
    assert!(!c.probes[2].taken);
    assert_ne!(c.chosen(), step);
    // just under twice: taken, at the samples' median
    let step = c.next().expect("the next step");
    c.record(13.0);
    c.record(13.2);
    assert!(c.probes[3].taken && c.chosen() == step);
    assert!((c.chosen_ms().unwrap() - 13.1).abs() < 1e-9);
    assert_eq!(c.resamples(), 4);
    assert!(c.describe_probes().contains("lite=13.40(13.20/13.50/13.40)"), "{}", c.describe_probes());
}

/// ENH-AUTO-STABLE: the band is the rule's; `band 0` (TEST GLUE) is the single sample of before, `rep` measures every candidate.
#[test]
fn the_edge_band_and_the_repeat_glue() {
    let mut c = AutoChooser::new_for(13.33, GpuClass::Weak).with_edge(0.0, 1);
    c.next();
    c.record(5.0);
    c.next();
    c.record(13.3);
    assert!(!c.wants_sample(), "no band: one sample");
    assert!(c.probes[1].taken);
    let mut c = AutoChooser::new_for(13.33, GpuClass::Weak).with_edge(AUTO_EDGE_BAND, 3);
    c.next();
    c.record(5.0);
    assert!(c.wants_sample(), "rep=3: every candidate three times");
    c.record(5.1);
    c.record(5.2);
    assert!(!c.wants_sample());
    assert_eq!(c.probes[0].samples.len(), 3);
    // the band's edges, either side of the budget
    let mut c = AutoChooser::new_for(13.33, GpuClass::Weak);
    c.next();
    c.record(13.33 * (1.0 + AUTO_EDGE_BAND) - 0.01);
    assert!(c.wants_sample(), "inside the band over: a second sample");
    let mut c = AutoChooser::new_for(13.33, GpuClass::Weak);
    c.next();
    c.record(13.33 * (1.0 + AUTO_EDGE_BAND) + 0.01);
    assert!(!c.wants_sample(), "past the band over: decided (a miss)");
    let mut c = AutoChooser::new_for(13.33, GpuClass::Weak);
    c.next();
    c.record(13.33 * (1.0 - AUTO_EDGE_BAND) - 0.01);
    assert!(!c.wants_sample(), "past the band under: decided (a fit)");
}

/// A machine whose frame times carry noise: each sample is the set's true time times `1 + sd * z` (z about unit normal, from a
/// fixed generator); a second sample of a candidate (the rule's long one) has `long_sd` instead.
fn run_noisy(mut c: AutoChooser, base: f64, cost: &dyn Fn(Switch, u8) -> f64, seed: &mut u64, sd: f64, long_sd: f64) -> AutoChooser {
    let mut uniform = || {
        *seed = seed.wrapping_mul(6364136223846793005).wrapping_add(1442695040888963407);
        (*seed >> 11) as f64 / (1u64 << 53) as f64
    };
    let mut n = 0;
    while let Some(e) = c.next() {
        let ms = base + (0..REGISTRY.len()).map(|i| cost(Switch(i as u8), e.level(Switch(i as u8)))).sum::<f64>();
        // the sum of 12 uniforms less 6: mean 0, variance 1
        let z = (0..12).map(|_| uniform()).sum::<f64>() - 6.0;
        let k = if c.wants_sample() { long_sd } else { sd };
        c.record(ms * (1.0 + k * z));
        n += 1;
        assert!(n < 80, "the chooser does not end");
    }
    c
}

/// ENH-AUTO-STABLE: a noisy machine whose sun-shadow step lands 1.5 % under the budget, the probe's noise 1.8 % a sample and the
/// long sample's 0.7 % (the Iris Plus G1 at 1080p: p95 4.5 % / 1.8 % of the 100 ms probe / the 400 ms sample, ~2.5 sd): the
/// choice differs between runs far less often with the long sample at the edge than with one probe; the median of up to three
/// probes (TEST GLUE `edge=median`) helps less, and only while the samples are independent.
#[test]
fn a_noisy_machine_gets_the_same_choice_more_often() {
    // the original 5 ms, the HDR base 2 ms, the «light» sun shadows to 1.5 % under the budget; everything else of the light preset
    // too costly to fit (the choice is the sun shadows' step taken or not)
    let budget = 13.33;
    let sun = budget * 0.985 - 7.0;
    let cost = move |s: Switch, l: u8| {
        if l == 0 {
            0.0
        } else if s == E7 {
            2.0
        } else if s == E9 {
            if l == Enhancements::E9_LIGHT { sun } else { 30.0 }
        } else if [E1, E8, E10, E13, E14, E15, E23, E36].contains(&s) {
            30.0
        } else {
            0.0
        }
    };
    let runs = 400;
    let differ = |band: f64, rule: EdgeRule, long_sd: f64| {
        let mut seed = 7u64;
        let mut taken = 0;
        let mut extra = 0;
        for _ in 0..runs {
            let c = run_noisy(AutoChooser::new_for(budget, GpuClass::Weak).with_edge(band, 1).with_rule(rule), 5.0, &cost, &mut seed, 0.018, long_sd);
            taken += usize::from(c.chosen().level(E9) == Enhancements::E9_LIGHT);
            extra += c.resamples();
        }
        (taken.min(runs - taken), extra)
    };
    let (one, _) = differ(0.0, EdgeRule::Long, 0.007);
    let (long, extra) = differ(AUTO_EDGE_BAND, EdgeRule::Long, 0.007);
    let (median, _) = differ(AUTO_EDGE_BAND, EdgeRule::Median, 0.018);
    // one probe: ~20 % of the runs choose otherwise (P(z > 0.83)); the long sample: ~2 % (P(z > 2.1)); the median: ~10 %
    assert!(one > runs / 8, "one probe differs in {one} of {runs}");
    assert!(long * 4 < one, "the long sample differs in {long} of {runs}, one probe in {one}");
    assert!(long < median && median < one, "long {long}, median {median}, one {one}");
    // the cost: one long sample per run (the sun-shadow probe; the others are far from the budget)
    assert!(extra <= runs + runs / 10, "{extra} extra samples");
}
