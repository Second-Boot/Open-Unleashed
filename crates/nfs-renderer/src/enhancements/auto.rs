//! ENHANCEMENT ENH-AUTO: the player's first enhancement set chosen from measurements of this machine (`RE/notes/ENHANCEMENTS.md`
//! "Light preset (ENH-LITE)", ENH-AUTO). Not the original's: render-only like every enhancement.
//!
//! The rule (pure data here, the measuring is the application's): the target is the frame time of `min(refresh, 60)` fps with
//! [`AUTO_HEADROOM`] to spare ([`auto_budget_ms`]). The original's frame is measured first; when even it does not fit, nothing is
//! added. Then the full defaults ([`auto_full`]): when they fit (a strong GPU) they are the choice. Otherwise the light preset
//! ([`Enhancements::lite`]): when it fits, the [`AUTO_STEPS`] past it are tried, else the light preset's own steps from the original
//! (one probe instead of five on either side). The steps are tried in their order of value, each one added to what was taken so
//! far and kept when the frame with it still fits (greedy: a step that does not fit is skipped and a later, cheaper one may still
//! fit). The first five steps are the light preset
//! ([`super::LITE_PRESET`]) cut by the ENH-LITE ablation's costs, the rest bring it up to the full defaults; so a strong GPU ends on
//! the full defaults, a weak one on the original plus the cheap entries. No render scale (E3) and no upscaler (E34 / E37 / E38).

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

/// How many of [`AUTO_STEPS`] make the light preset ([`Enhancements::lite`]); a unit test holds the two together.
pub const AUTO_LITE_STEPS: usize = 5;

/// The steps in their order of value. The light part follows the ENH-LITE ablation (Ice Lake GT1, 1080p): the free / near-free
/// entries first, the HDR base the others need, the car's paint, MSAA 2x (+3 ms), the street lamps (0 by day, +5.6 ms on a night
/// street); then the rest of the full defaults by cost per visible gain: bloom (+5.5), the sun shadows (+8), shafts and haze
/// (+3 / +4), the headlight spots (+11 at night), MSAA 4x and the lamps' normal level, the corner shading (+14) last. E41 (the HD
/// textures, a load-time switch the measurement cannot load) and E39 (the upscaler's sharpness, inert without one) come with the last.
pub const AUTO_STEPS: &[AutoStep] = &[
    AutoStep { name: "cheap", levels: &[(E2, 3), (E5, 2), (E12, 1), (E17, 1), (E24, 1), (E26, 1), (E32, 2), (E42, 1), (E52, 1)] },
    AutoStep { name: "hdr", levels: &[(E7, 1), (E18, 1), (E19, 1), (E21, 1), (E44, 1)] },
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

/// `e` with `step`'s entries raised to its levels (an entry the platform has no backend for is left alone).
pub fn auto_with(mut e: Enhancements, step: &AutoStep) -> Enhancements {
    for &(s, l) in step.levels {
        if REGISTRY[s.0 as usize].available() {
            e.set_level(s, e.level(s).max(l));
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
    pub ms: f64,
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
}

impl AutoChooser {
    pub fn new(budget_ms: f64) -> Self {
        Self { budget: budget_ms, phase: Phase::Original, chosen: Enhancements::ORIGINAL, chosen_ms: f64::INFINITY, pending: None, probes: Vec::new(), stopped: false }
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
                if cand == self.chosen || cand == full {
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
    pub fn record(&mut self, ms: f64) {
        let Some((name, e)) = self.pending.take() else { return };
        let fits = ms <= self.budget;
        self.probes.push(AutoProbe { name, ms, taken: fits });
        self.phase = match self.phase {
            Phase::Original => {
                self.chosen_ms = ms;
                if fits { Phase::Full } else { Phase::Done }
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

    /// The probes as `name=ms[+]` (`+` = taken), for the log.
    pub fn describe_probes(&self) -> String {
        self.probes.iter().map(|p| format!("{}={:.2}{}", p.name, p.ms, if p.taken { "+" } else { "" })).collect::<Vec<_>>().join(" ")
    }
}
