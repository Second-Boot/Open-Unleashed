//! ENHANCEMENT ENH-AUTO: the player's first enhancement set chosen from measurements of this machine (`RE/notes/ENHANCEMENTS.md`
//! "Light preset (ENH-LITE)", ENH-AUTO). Not the original's: render-only like every enhancement.
//!
//! The rule (pure data here, the measuring is the application's): the target is the frame time of `min(refresh, 60)` fps with
//! [`AUTO_HEADROOM`] to spare ([`auto_budget_ms`]). The original's frame is measured first; when even it does not fit, nothing is
//! added. Then the full defaults ([`auto_full`]): when they fit (a strong GPU) they are the choice. Otherwise the light preset
//! ([`Enhancements::lite`]): when it fits, the [`AUTO_STEPS`] past it are tried, else the light preset's own steps from the original
//! (one probe instead of six on either side). The steps are tried in their order of value, each one added to what was taken so
//! far and kept when the frame with it still fits (greedy: a step that does not fit is skipped and a later, cheaper one may still
//! fit). The first six steps are the light preset
//! ([`super::LITE_PRESET`]) cut by the ENH-LITE ablation's costs, the rest bring it up to the full defaults; so a strong GPU ends on
//! the full defaults, a weak one on the original plus the cheap entries. No render scale (E3) and no upscaler (E34 / E37 / E38).
//!
//! ENH-AUTO-STABLE: a candidate whose quick probe lands within [`AUTO_EDGE_BAND`] of the budget is measured again over a longer
//! run of frames and decided by that sample ([`EdgeRule::Long`]), so the quick probe's noise does not decide a step at the
//! budget's edge (and every step after it).

use super::*;

/// One step of the greedy choice: a name for the log and the entries it brings (each at least at that level).
#[derive(Debug, Clone, Copy)]
pub struct AutoStep {
    pub name: &'static str,
    pub levels: &'static [(Switch, u8)],
}

/// The headroom kept under the target frame time: the budget is 80 % of the frame.
pub const AUTO_HEADROOM: f64 = 0.2;

/// The most frames a second the choice aims at (a faster display still aims at 60).
pub const AUTO_MAX_FPS: f64 = 60.0;

/// Below this many ms left under the budget no further step is tried (nothing that shows costs less).
pub const AUTO_MIN_GAIN_MS: f64 = 0.25;

/// ENH-AUTO-STABLE: a probe within this share of the budget on either side of it is measured again. The share is the 95th
/// percentile of one probe's deviation from the same candidate's median over runs on one machine (Intel Iris Plus G1, 1080p, 10
/// quiet runs on each of three tracks, 157 samples: p50 0.6 %, p90 3.4 %, p95 4.5 %, max 6.1 %; `RE/notes/ENHANCEMENTS.md`
/// ENH-AUTO-STABLE): a probe further from the budget than that is on the same side as the candidate's median.
pub const AUTO_EDGE_BAND: f64 = 0.045;

/// ENH-AUTO-STABLE, [`EdgeRule::Median`] (TEST GLUE): the most samples of a candidate at the budget's edge (decided by their
/// median: two agreeing samples decide).
pub const AUTO_EDGE_SAMPLES: usize = 3;

/// How many of [`AUTO_STEPS`] make the light preset ([`Enhancements::lite`]); a unit test holds the two together.
pub const AUTO_LITE_STEPS: usize = 6;

/// The steps in their order of value. The light part follows the ENH-LITE ablation (Ice Lake GT1, 1080p): the free / near-free
/// entries first, the HDR base the others need, the sun shadows' «light» level (E9-LITE: +1.4 ms mean on an Iris Plus G1), the car's paint, MSAA 2x (+3 ms), the street lamps (0 by day, +5.6 ms on a night
/// street); then the rest of the full defaults by cost per visible gain: bloom (+5.5), the sun shadows at «low» with the moon and the cars' dim-road shadow (+8), shafts and haze
/// (+3 / +4), the headlight spots (+11 at night), MSAA 4x and the lamps' normal level, the corner shading (+14) last. E41 (the HD
/// textures, a load-time switch the measurement cannot load) and E39 (the upscaler's sharpness, inert without one) come with the last.
pub const AUTO_STEPS: &[AutoStep] = &[
    AutoStep { name: "cheap", levels: &[(E2, 3), (E5, 2), (E12, 1), (E17, 1), (E24, 1), (E26, 1), (E32, 2), (E42, 1), (E52, 1)] },
    AutoStep { name: "hdr", levels: &[(E7, 1), (E18, 1), (E19, 1), (E21, 1), (E44, 1)] },
    // E9-LITE: the sun shadows' «light» level (one 1024² cascade to 100 m)
    AutoStep { name: "sunlite", levels: &[(E9, Enhancements::E9_LIGHT)] },
    AutoStep { name: "coat", levels: &[(E8, 2), (E16, 1), (E43, 1)] },
    AutoStep { name: "msaa2", levels: &[(E1, 1)] },
    AutoStep { name: "lamps", levels: &[(E23, 1)] },
    AutoStep { name: "bloom", levels: &[(E10, 1), (E11, 1), (E28, 1), (E22, 6), (E29, 1), (E48, 1)] },
    AutoStep { name: "shadows", levels: &[(E9, 1), (E50, 2), (E51, 1)] },
    AutoStep { name: "shafts", levels: &[(E13, 1), (E36, 2), (E40, 1)] },
    AutoStep { name: "spots", levels: &[(E15, 2), (E47, 1), (E49, 1)] },
    AutoStep { name: "msaa4", levels: &[(E1, 2), (E23, 2)] },
    AutoStep { name: "ao", levels: &[(E14, 1), (E41, 1), (E39, 2)] },
];

/// The budget, ms a frame: `1000 / min(refresh, 60)` less [`AUTO_HEADROOM`] (a refresh the platform does not give is 60).
pub fn auto_budget_ms(refresh_hz: Option<f64>) -> f64 {
    let fps = refresh_hz.filter(|hz| hz.is_finite() && *hz >= 1.0).unwrap_or(AUTO_MAX_FPS).min(AUTO_MAX_FPS);
    1000.0 / fps * (1.0 - AUTO_HEADROOM)
}

/// A set without render scale and upscaler (the auto choice never turns them on).
fn no_scaling(mut e: Enhancements) -> Enhancements {
    for s in [E3, E34, E37, E38] {
        e.set_level(s, 0);
    }
    e
}

/// The full defaults the auto choice can end on: [`Enhancements::all`] without render scale / upscaler.
pub fn auto_full() -> Enhancements {
    no_scaling(Enhancements::all())
}

/// `e` with `step`'s entries raised to its levels (an entry the platform has no backend for is left alone). Raised by the levels'
/// order of value ([`level_rank`]): E9's «light» (stored 3, E9-LITE) is below «low» (1).
pub fn auto_with(mut e: Enhancements, step: &AutoStep) -> Enhancements {
    for &(s, l) in step.levels {
        if REGISTRY[s.0 as usize].available() && level_rank(s, l) > level_rank(s, e.level(s)) {
            e.set_level(s, l);
        }
    }
    e
}

#[derive(Debug, Clone, Copy, PartialEq)]
enum Phase {
    Original,
    Full,
    Lite,
    Step(usize),
    Done,
}

/// One measured candidate, for the log line.
#[derive(Debug, Clone, PartialEq)]
pub struct AutoProbe {
    /// `original`, `full`, `lite` or a step's name
    pub name: &'static str,
    /// the frame time the decision used (one sample; at the edge the long one, or the TEST GLUE rules' largest / median)
    pub ms: f64,
    /// every sample, in the order measured (one unless the first landed at the budget's edge)
    pub samples: Vec<f64>,
    /// the frame fitted the budget (the candidate became the choice so far)
    pub taken: bool,
}

/// The greedy choice as a little state machine: [`Self::next`] gives the set to measure, [`Self::record`] takes its frame time,
/// until `next` gives `None`; [`Self::chosen`] is the result.
#[derive(Debug, Clone)]
pub struct AutoChooser {
    budget: f64,
    phase: Phase,
    chosen: Enhancements,
    chosen_ms: f64,
    pending: Option<(&'static str, Enhancements)>,
    pub probes: Vec<AutoProbe>,
    /// the measurement was cut short ([`Self::stop`])
    pub stopped: bool,
    /// the full defaults are not measured ([`Self::new_for`]): the original goes on to the light preset, and a step that would
    /// end on the full defaults is measured like any other
    skip_full: bool,
    /// the samples of the pending candidate so far
    samples: Vec<f64>,
    /// [`AUTO_EDGE_BAND`] (0: no second sample)
    band: f64,
    /// **TEST GLUE** (`NFS_ENH_AUTO_PROBE=rep=<n>`): every candidate measured at least this many times (1 = the rule)
    min_samples: usize,
    /// the edge rule ([`EdgeRule`])
    rule: EdgeRule,
}

/// ENH-AUTO-STABLE: how a candidate at the budget's edge is decided.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum EdgeRule {
    /// a sample within the band on either side is measured once more over a longer run of frames (the application's
    /// `EDGE_TIMED_MS`) and that sample alone decides: its run-to-run spread is 2.5x less than the quick probe's
    Long,
    /// **TEST GLUE** (`NFS_ENH_AUTO_PROBE=edge=both`): a sample within the band under the budget is measured once more and the
    /// candidate is taken only when that one fits too (a sample over the budget is not taken); the decision's time is the larger
    BothFit,
    /// **TEST GLUE** (`NFS_ENH_AUTO_PROBE=edge=median`): a sample within the band on either side is measured again, at most
    /// [`AUTO_EDGE_SAMPLES`] times, and decided by the samples' median
    Median,
}

impl AutoChooser {
    pub fn new(budget_ms: f64) -> Self {
        Self {
            budget: budget_ms,
            phase: Phase::Original,
            chosen: Enhancements::ORIGINAL,
            chosen_ms: f64::INFINITY,
            pending: None,
            probes: Vec::new(),
            stopped: false,
            skip_full: false,
            samples: Vec::new(),
            band: AUTO_EDGE_BAND,
            min_samples: 1,
            rule: EdgeRule::Long,
        }
    }

    /// **TEST GLUE** (`NFS_ENH_AUTO_PROBE=edge=median|both`): another edge rule.
    pub fn with_rule(mut self, rule: EdgeRule) -> Self {
        self.rule = rule;
        self
    }

    /// The edge rule (the application measures [`EdgeRule::Long`]'s second sample over its longer run of frames).
    pub fn rule(&self) -> EdgeRule {
        self.rule
    }

    /// **TEST GLUE** (`NFS_ENH_AUTO_PROBE=band=<share>,rep=<n>`): another edge band (0 = one sample a candidate, the rule before
    /// ENH-AUTO-STABLE) and every candidate measured at least `min_samples` times (the run-to-run and in-run spread measured).
    pub fn with_edge(mut self, band: f64, min_samples: usize) -> Self {
        self.band = band.max(0.0);
        self.min_samples = min_samples.max(1);
        self
    }

    /// Whether the pending candidate wants another sample: [`Self::record`] took one that did not decide it (the same set is
    /// measured again, its scene and pipelines as they are).
    pub fn wants_sample(&self) -> bool {
        self.pending.is_some() && !self.samples.is_empty()
    }

    /// Whether the samples so far decide the pending candidate (ENH-AUTO-STABLE): one sample further than the band from the
    /// budget (or, [`EdgeRule::BothFit`], over it), else the second sample; [`EdgeRule::Median`]: a majority of
    /// [`AUTO_EDGE_SAMPLES`] on one side, or all of them taken.
    fn decided(&self) -> bool {
        let n = self.samples.len();
        if n < self.min_samples {
            return false;
        }
        let edge = self.band > 0.0 && self.samples.iter().any(|x| (x - self.budget).abs() <= self.band * self.budget);
        match self.rule {
            EdgeRule::Long => return !edge || n >= 2.max(self.min_samples),
            EdgeRule::BothFit => return !edge || n >= 2.max(self.min_samples) || self.samples.iter().any(|&x| x > self.budget),
            EdgeRule::Median => {}
        }
        let most = AUTO_EDGE_SAMPLES.max(self.min_samples);
        if n >= most {
            return true;
        }
        let fit = self.samples.iter().filter(|&&x| x <= self.budget).count();
        let majority = most / 2 + 1;
        !edge || fit >= majority || n - fit >= majority
    }

    /// The choice for a GPU of `class`: on [`GpuClass::Weak`] the full defaults are not measured (they never fit an integrated GPU's
    /// budget and their probe is the longest, ~1.3 s on an Intel Iris Plus; `RE/notes/ENHANCEMENTS.md` ENH-AUTO-PROBE).
    pub fn new_for(budget_ms: f64, class: GpuClass) -> Self {
        Self { skip_full: class == GpuClass::Weak, ..Self::new(budget_ms) }
    }

    pub fn budget_ms(&self) -> f64 {
        self.budget
    }

    /// The set to measure next (`None`: the choice is made). Asking again before [`Self::record`] gives the same set.
    pub fn next(&mut self) -> Option<Enhancements> {
        if let Some((_, e)) = self.pending {
            return Some(e);
        }
        let full = auto_full();
        let (name, e) = match self.phase {
            Phase::Done => return None,
            Phase::Original => ("original", Enhancements::ORIGINAL),
            Phase::Full => ("full", full),
            Phase::Lite => ("lite", Enhancements::lite()),
            Phase::Step(mut i) => loop {
                if self.budget - self.chosen_ms < AUTO_MIN_GAIN_MS {
                    self.phase = Phase::Done;
                    return None;
                }
                let Some(step) = AUTO_STEPS.get(i) else {
                    self.phase = Phase::Done;
                    return None;
                };
                let cand = auto_with(self.chosen, step);
                // nothing new, or the full defaults that were measured already and did not fit
                if cand == self.chosen || (cand == full && !self.skip_full) {
                    i += 1;
                    self.phase = Phase::Step(i);
                    continue;
                }
                break (step.name, cand);
            },
        };
        self.pending = Some((name, e));
        Some(e)
    }

    /// The frame time of the set [`Self::next`] gave, ms.
    /// A sample at the budget's edge leaves the candidate pending ([`Self::wants_sample`]); the decision is on the last (the long)
    /// sample ([`EdgeRule::Long`]), the samples' largest ([`EdgeRule::BothFit`]) or median ([`EdgeRule::Median`]).
    pub fn record(&mut self, ms: f64) {
        let Some((name, e)) = self.pending else { return };
        self.samples.push(ms);
        if !self.decided() {
            return;
        }
        self.pending = None;
        let samples = std::mem::take(&mut self.samples);
        let ms = match self.rule {
            EdgeRule::Long => *samples.last().expect("a sample"),
            EdgeRule::BothFit => samples.iter().copied().fold(f64::NEG_INFINITY, f64::max),
            EdgeRule::Median => median(&samples),
        };
        let fits = ms <= self.budget;
        self.probes.push(AutoProbe { name, ms, samples, taken: fits });
        self.phase = match self.phase {
            Phase::Original => {
                self.chosen_ms = ms;
                match (fits, self.skip_full) {
                    (false, _) => Phase::Done,
                    (true, false) => Phase::Full,
                    (true, true) => Phase::Lite,
                }
            }
            Phase::Full => {
                if fits {
                    self.chosen = e;
                    self.chosen_ms = ms;
                    Phase::Done
                } else {
                    Phase::Lite
                }
            }
            Phase::Lite => {
                // the light preset fits: the steps past it; else the light preset's own steps from the original
                if fits {
                    self.chosen = e;
                    self.chosen_ms = ms;
                    Phase::Step(AUTO_LITE_STEPS)
                } else {
                    Phase::Step(0)
                }
            }
            Phase::Step(i) => {
                if fits {
                    self.chosen = e;
                    self.chosen_ms = ms;
                }
                Phase::Step(i + 1)
            }
            Phase::Done => Phase::Done,
        };
    }

    /// End the choice now with what was taken so far (the time cap).
    pub fn stop(&mut self) {
        if self.phase != Phase::Done {
            self.stopped = true;
        }
        self.pending = None;
        self.samples.clear();
        self.phase = Phase::Done;
    }

    /// The choice (so far): the original until something fitted.
    pub fn chosen(&self) -> Enhancements {
        self.chosen
    }

    /// The chosen set's measured frame time, ms (`None` before the original was measured).
    pub fn chosen_ms(&self) -> Option<f64> {
        self.chosen_ms.is_finite().then_some(self.chosen_ms)
    }

    /// The probes as `name=ms[+]` (`+` = taken; a candidate measured more than once `name=decided(a/b/c)[+]`), for the log.
    pub fn describe_probes(&self) -> String {
        self.probes
            .iter()
            .map(|p| {
                let more = if p.samples.len() > 1 { format!("({})", p.samples.iter().map(|x| format!("{x:.2}")).collect::<Vec<_>>().join("/")) } else { String::new() };
                format!("{}={:.2}{more}{}", p.name, p.ms, if p.taken { "+" } else { "" })
            })
            .collect::<Vec<_>>()
            .join(" ")
    }

    /// How many extra samples the edge rule took (ENH-AUTO-STABLE), for the log.
    pub fn resamples(&self) -> usize {
        self.probes.iter().map(|p| p.samples.len().saturating_sub(1)).sum()
    }
}

/// The median of `v` (non-empty; an even count: the mean of the middle two).
fn median(v: &[f64]) -> f64 {
    let mut s = v.to_vec();
    s.sort_by(|a, b| a.total_cmp(b));
    let n = s.len();
    if n == 0 {
        f64::INFINITY
    } else if n % 2 == 1 {
        s[n / 2]
    } else {
        (s[n / 2 - 1] + s[n / 2]) / 2.0
    }
}
