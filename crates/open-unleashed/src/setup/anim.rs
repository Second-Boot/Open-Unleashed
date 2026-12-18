//! **PLATFORM GLUE**: the setup screen's motion. Everything is a function of time (`t`, seconds, passed in: a window run uses the
//! clock, `--setup-shot` a fixed step, so the stills and videos are reproducible). `Anim` keeps what a frame needs from the frames
//! before it: the last drawn body (to fade it out when the screen changes), eased values, visibilities, text swaps, the focus ring's
//! position, the press feedback and the smoothed transfer speed. It also says whether anything still moves (`busy`): the window redraws
//! continuously only then, otherwise it idles. `scale == 0` (Android's "remove animations") makes every transition instant; the progress
//! numbers stay live.

use super::gpu::Vertex;
use super::model::Screen;
use std::collections::HashMap;

/// The enter of a screen's elements, the fade of what leaves, the delay between elements, a swap of text, a show / hide (seconds).
pub(crate) const ENTER: f32 = 0.24;
pub(crate) const LEAVE: f32 = 0.16;
pub(crate) const STAGGER: f32 = 0.055;
pub(crate) const SWAP: f32 = 0.2;
pub(crate) const SHOW: f32 = 0.22;

/// The done screen's timeline after its enter: the finishing sweep, the pause with the loading bar, then the fade into the game.
pub(crate) const DONE_SWEEP: f32 = 0.9;
pub(crate) const DONE_HOLD: f32 = 1.5;
pub(crate) const FADE_OUT: f32 = 0.3;

pub(crate) fn ease_out(x: f32) -> f32 {
    let x = x.clamp(0.0, 1.0);
    1.0 - (1.0 - x).powi(3)
}

pub(crate) fn ease_in_out(x: f32) -> f32 {
    let x = x.clamp(0.0, 1.0);
    x * x * (3.0 - 2.0 * x)
}

type Key = (&'static str, u8);

struct Swap {
    prev: String,
    cur: String,
    v: f32,
}

pub(crate) struct Anim {
    pub t: f32,
    pub dt: f32,
    /// 0 = no animation (the system's setting), 1 = normal
    pub scale: f32,
    started: bool,
    moving: bool,
    screen: Option<Screen>,
    screen_t0: f32,
    /// the body of the last frame, and of the screen that just left
    pub last_body: Vec<Vertex>,
    pub leaving: Vec<Vertex>,
    pub leave_t0: f32,
    smooth: HashMap<Key, f32>,
    vis: HashMap<Key, f32>,
    held: HashMap<Key, String>,
    starts: HashMap<Key, f32>,
    swaps: HashMap<Key, Swap>,
    /// the focus ring's rectangle, easing towards the focused button
    pub ring: Option<[f32; 4]>,
    press_seq: u32,
    press_t: f32,
    pub press_idx: usize,
    /// the transfer's speed, averaged (bytes per second)
    pub rate: Option<f32>,
    /// the fade into the game began at this time
    pub fade_t0: Option<f32>,
}

impl Anim {
    pub fn new(scale: f32) -> Self {
        Self {
            t: 0.0,
            dt: 0.0,
            scale,
            started: false,
            moving: false,
            screen: None,
            screen_t0: 0.0,
            last_body: Vec::new(),
            leaving: Vec::new(),
            leave_t0: 0.0,
            smooth: HashMap::new(),
            vis: HashMap::new(),
            held: HashMap::new(),
            starts: HashMap::new(),
            swaps: HashMap::new(),
            ring: None,
            press_seq: 0,
            press_t: -10.0,
            press_idx: 0,
            rate: None,
            fade_t0: None,
        }
    }

    /// `NFS_SETUP_ANIM=0` (set by the Android glue when the system's animator scale is 0) turns the motion off.
    pub fn scale_from_env() -> f32 {
        match std::env::var("NFS_SETUP_ANIM").ok().and_then(|s| s.trim().parse::<f32>().ok()) {
            Some(v) if v <= 0.0 => 0.0,
            _ => 1.0,
        }
    }

    pub fn on(&self) -> bool {
        self.scale > 0.0
    }

    /// Starts a frame at time `t` showing `screen`.
    pub fn begin(&mut self, t: f32, screen: Screen) {
        self.dt = if self.started { (t - self.t).clamp(0.0, 0.1) } else { 0.0 };
        self.started = true;
        self.t = t;
        self.moving = false;
        if self.screen != Some(screen) {
            if self.screen.is_some() && self.on() {
                self.leaving = std::mem::take(&mut self.last_body);
                self.leave_t0 = t;
            } else {
                self.leaving.clear();
            }
            self.screen_t0 = if self.on() { t } else { t - 100.0 };
            self.screen = Some(screen);
            self.smooth.clear();
            self.vis.clear();
            self.held.clear();
            self.starts.clear();
            self.swaps.clear();
            self.ring = None;
            self.rate = None;
        }
    }

    /// Seconds since the screen began.
    pub fn age(&self) -> f32 {
        self.t - self.screen_t0
    }

    /// The alpha and the lift of the element number `idx` entering (staggered).
    pub fn enter(&mut self, idx: usize) -> f32 {
        let x = (self.age() - idx as f32 * STAGGER) / ENTER;
        if x < 1.0 {
            self.moving = true;
        }
        ease_out(x)
    }

    /// Alpha of the leaving body (1 .. 0), and whether it is still shown.
    pub fn leaving_alpha(&mut self) -> Option<f32> {
        if self.leaving.is_empty() {
            return None;
        }
        let x = (self.t - self.leave_t0) / LEAVE;
        if x >= 1.0 {
            self.leaving.clear();
            return None;
        }
        self.moving = true;
        Some(1.0 - ease_out(x))
    }

    pub fn mark_moving(&mut self) {
        self.moving = true;
    }

    /// Whether the last frame had something still moving.
    pub fn busy(&self) -> bool {
        self.moving
    }

    /// `target` approached exponentially (`rate` per second); the first call returns `target` at once.
    pub fn smooth(&mut self, key: Key, target: f32, rate: f32) -> f32 {
        let dt = self.dt;
        let on = self.on();
        let cur = self.smooth.entry(key).or_insert(target);
        if !on || (*cur - target).abs() < 1e-3 * target.abs().max(1.0) {
            *cur = target;
        } else {
            *cur += (target - *cur) * (1.0 - (-rate * dt).exp());
            self.moving = true;
        }
        *cur
    }

    /// 0 .. 1 (eased) visibility of something shown while `cond`; fades in and out over `SHOW`. The first call snaps.
    pub fn vis(&mut self, key: Key, cond: bool) -> f32 {
        let (dt, on) = (self.dt, self.on());
        let target = if cond { 1.0 } else { 0.0 };
        let v = self.vis.entry(key).or_insert(target);
        if !on {
            *v = target;
        } else if *v != target {
            let step = dt / SHOW;
            *v = if cond { (*v + step).min(1.0) } else { (*v - step).max(0.0) };
            self.moving = true;
        }
        ease_out(*v)
    }

    /// Seconds since `cond` became true under `key` (0 while it is false); the first call with `cond` true counts from the screen's start.
    pub fn since(&mut self, key: Key, cond: bool) -> f32 {
        if !cond {
            self.starts.remove(&key);
            return 0.0;
        }
        // something there from the screen's first frame counts from the screen's start, a later arrival from now
        let from = if self.t - self.screen_t0 < 0.05 { self.screen_t0 } else { self.t };
        let t0 = *self.starts.entry(key).or_insert(from);
        let d = self.t - t0;
        if !self.on() {
            return 100.0;
        }
        if d < 1.0 {
            self.moving = true;
        }
        d
    }

    /// The last `Some` text given under `key` (what a fading-out element still shows).
    pub fn held(&mut self, key: Key, now: Option<&str>) -> String {
        if let Some(s) = now {
            self.held.insert(key, s.to_string());
        }
        self.held.get(&key).cloned().unwrap_or_default()
    }

    /// A text that changes: the old one fading out under the new one fading in, in the same place. Returns `(old, new, 0..1)`.
    pub fn swap(&mut self, key: Key, text: &str) -> (String, String, f32) {
        let (dt, on) = (self.dt, self.on());
        let s = self.swaps.entry(key).or_insert_with(|| Swap { prev: String::new(), cur: text.to_string(), v: 1.0 });
        if s.cur != text {
            s.prev = std::mem::replace(&mut s.cur, text.to_string());
            s.v = if on { 0.0 } else { 1.0 };
        }
        if s.v < 1.0 {
            s.v = (s.v + dt / SWAP).min(1.0);
            self.moving = true;
        }
        let s = &self.swaps[&key];
        (s.prev.clone(), s.cur.clone(), ease_out(s.v))
    }

    /// The phase (0 .. 1) of the repeating shimmer / sweep with the given period; marks the frame as moving.
    pub fn cycle(&mut self, period: f32) -> f32 {
        if !self.on() {
            return 0.35;
        }
        self.moving = true;
        (self.t / period).fract()
    }

    /// A press of button `idx` (`seq` is the model's press counter): the feedback starts when the counter moves.
    pub fn note_press(&mut self, seq: u32, idx: usize) {
        if seq != self.press_seq {
            self.press_seq = seq;
            self.press_t = self.t;
            self.press_idx = idx;
        }
    }

    /// 1 at the press, 0 after 0.2 s.
    pub fn press_amount(&mut self) -> f32 {
        let x = (self.t - self.press_t) / 0.2;
        if !self.on() || !(0.0..1.0).contains(&x) {
            return 0.0;
        }
        self.moving = true;
        1.0 - ease_out(x)
    }

    /// The speed shown: the model's, averaged over about a second and a half.
    pub fn average_rate(&mut self, raw: f32) -> f32 {
        let dt = self.dt;
        let r = self.rate.get_or_insert(raw);
        if raw > 0.0 {
            *r += (raw - *r) * (1.0 - (-dt / 1.5).exp());
        }
        *r
    }

    /// 0 .. 1 of the fade into the game, `None` before it began.
    pub fn fade_amount(&mut self) -> Option<f32> {
        let t0 = self.fade_t0?;
        self.moving = true;
        Some(ease_in_out((self.t - t0) / FADE_OUT))
    }
}
