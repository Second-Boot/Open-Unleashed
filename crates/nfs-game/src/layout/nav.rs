//! The front end's screen manager — the vector of **layers** at `[fe+0xD8]` and the history each
//! layer keeps (`RE/notes/controls.md` §4.166).
//!
//! A layer is a 0x14-byte record (allocated at 0x4D21D1): `+0` the screen on show, `+4` the one
//! waiting to replace it, `+8` a `vector<string>` — the **history**. 0x4D3420 builds the vector
//! afresh on every entry with one empty layer (0x4D6520(0) is `&vec[0]`).
//!
//! ```text
//! 0x4D5DF0(layer, name, record)   show: nothing while +4 is set; +4 = the screen (0x4E0F90);
//!                                 record → push name onto the history (0x4D5E48…0x4D5EA8);
//!                                 +0 set → close it (slot 0x7C) and swap at the tick, else swap now
//! 0x4D5BE0(layer, name)           push name onto the history alone (0x4D5C41…0x4D5C60)
//! 0x4D2100(name, offset, record)  offset > 0: a new empty layer appended (0x4D21D1…0x4D2233),
//!                                            then 0x4D5DF0(new, name, record)
//!                                 offset < 0 and two layers or more (0x4D22DD): the top one's
//!                                            screen closed (slot 0x7C, 0x4D22FC), then
//!                                            0x4D5DF0(vec[-2], name, record)
//!                                 else:      0x4D5DF0(vec[-1], name, record)
//!                                 then 0x4D1E70, sound 0 (0x4D23D0), 0x4D1BD0
//! 0x4D23F0(arg)                   arg == −1: the top layer's history emptied (0x4D24F5…0x4D2529),
//!                                            sound 4, its screen closed (0x4D2539)
//!                                 else 0x4D5FB0(top), then 0x4D1BD0, 0x4D1E70
//! 0x4D5FB0(layer)                 history empty → nothing (0x4D5FD2);
//!                                 pop the last name (0x4D5FF4); one left → show it (0x4D6096,
//!                                 not recorded again) with sound 1, else sound 4 (0x4D610E);
//!                                 either way the screen on show closes (slot 0x7C)
//! 0x4D2570 (tick)                 a closed screen gives way to +4; a top layer with neither
//!                                 (+0 and +4 empty) is freed and popped (0x4D263C…0x4D26B1),
//!                                 then 0x4D1E70 and the bottom bar's 0x4D81C0
//! 0x4D1E70                        every layer but the top covered (0x4E08C0, `[+0x261]` = 1),
//!                                 the top one uncovered; the bottom bar covered when there is
//!                                 more than one layer (0x4D1F4C)
//! 0x4D6320 (BACK enabled)         !lock [+0x17C] and (one layer whose history is not exactly
//!                                 one name, or the race's options entry [+0x178] == 1)
//! 0x4D63A0                        exactly one layer (OPTIONS' second test)
//! ```
//!
//! **The out transitions (`controls.md` §4.166.1, read 2026-11-23).** None of the above is
//! immediate: 0x4D5DF0 puts the new screen on `+4` and sends the one on `+0` out (its slot 0x7C,
//! 0x4E09C0: state 3; the clock 0x4E09E0 waits three frames, then runs 512 units over 64 ticks of
//! the 128 Hz timer). The screen on `+0` stays on show — drawn sliding / fading by its
//! `transoff`, and, on the top layer, swallowing every event (0x4D2850 at 0x4D28CA: 0x4E0DE0,
//! state 1 or 3) — until the tick **0x4D2570** finds it down (0x4E0E10: `[+0x12C]` = 0) and moves
//! `+4` onto `+0` (0x4D25A0…0x4D25C3: the old one's slot 0x70 `NOTINUSE`, the new one's 0x74
//! build, 0x6C `INUSE`, 0x78 in). A layer whose screen went out with nothing on `+4` is left with
//! neither and popped by the same tick. This model keeps `+4` ([`Layer::pending`]) and which `+0`
//! was sent out ([`Layer::going`]); the caller runs the screens' clocks and calls [`Nav::swap`] /
//! [`Nav::pop_empty`] when a screen is down, as the tick does.

/// One entry of `[fe+0xD8]`.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Layer {
    /// `+0` — the screen on show; `None` once it has gone out with nothing to follow it
    pub screen: Option<String>,
    /// `+4` — the screen waiting for `+0` to finish going out (0x4D5DF0 / 0x4D5FB0)
    pub pending: Option<String>,
    /// `+0` was sent out (its slot 0x7C): the tick swaps `+4` in once it is down
    pub going: bool,
    /// `+8` — the names 0x4D5DF0 recorded and 0x4D5BE0 pushed, oldest first
    pub history: Vec<String>,
}

/// What a navigation leaves on show once the screens sent out have gone.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Shown {
    /// this screen is now on show (on the top layer)
    Screen(String),
    /// nothing on show on the top layer
    Nothing,
    /// the last layer closed: the front end is over (the vector is empty)
    Ended,
}

/// What one call of 0x4D2100 / 0x4D23F0 did to the layers, for the caller to act on.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Step {
    /// the layers whose screen was sent out (slot 0x7C), in the order the call sent them
    pub out: Vec<usize>,
    /// a new layer was appended (`offset > 0`, 0x4D21D1…0x4D2233)
    pub pushed: bool,
    /// a screen put on an empty layer at once (0x4D5DF0's `+0`-empty arm, slots 0x74 / 0x6C / 0x78 at 0x4D5EE1…0x4D5F39)
    pub now: Option<String>,
    /// 0x4D5DF0 found a swap pending on the layer (`[+4]` set) and did nothing — not even the
    /// history push (0x4D5DFB)
    pub ignored: bool,
    /// the back named a screen to show again (0x4D5FB0 with a name left: sound 1)
    pub back_to: Option<String>,
    /// nothing to do (0x4D5FB0 on an empty history)
    pub nothing: bool,
    /// the last layer is closing: the front end ends (the port leaves at once, see [`Nav::back`])
    pub ended: bool,
}

/// The manager's vector and the two bytes its tests read.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Nav {
    pub layers: Vec<Layer>,
    /// `[fe+0x178]` == 1 — the front end entered from the race's options (0x4155B4). Never true
    /// in the original either: no HUD page answers the pump's event 1 that leads there
    /// (`controls.md` §4.169.1), so it stays false; the tests keep the arm 0x4D6320 reads.
    pub options_entry: bool,
    /// `[fe+0x17C]` — the back lock (0x4D5BA0 / 0x4D5BC0)
    pub back_lock: bool,
}

impl Default for Nav {
    fn default() -> Self {
        Self::new()
    }
}

impl Nav {
    /// A fresh manager: one empty layer (0x4D3420).
    pub fn new() -> Self {
        Self { layers: vec![Layer::default()], options_entry: false, back_lock: false }
    }

    /// A fresh manager with `screen` shown on its one layer and recorded — how 0x4D3420 opens
    /// the entry screen when nothing else is to be rebuilt (0x4D4035: `0x4D5DF0(vec[0], E, 1)`).
    pub fn with_screen(screen: &str) -> Self {
        let mut n = Self::new();
        n.show(0, screen, true, &mut Step::default());
        n
    }

    /// **0x4D5DF0** on layer `i`: nothing at all while `+4` is set (0x4D5DFB); else the name
    /// recorded when asked, and `+4` = the screen with `+0` sent out — or, on an empty layer, the
    /// new screen on `+0` at once.
    fn show(&mut self, i: usize, name: &str, record: bool, step: &mut Step) {
        let l = &mut self.layers[i];
        if l.pending.is_some() {
            step.ignored = true;
            return;
        }
        if record {
            l.history.push(name.to_string());
        }
        if l.screen.is_some() {
            l.pending = Some(name.to_string());
            l.going = true;
            step.out.push(i);
        } else {
            l.screen = Some(name.to_string());
            step.now = Some(name.to_string());
        }
    }

    /// `+0`'s slot 0x7C on layer `i` (0x4D22FC, 0x4D2539, 0x4D60D0 / 0x4D6103 / 0x4D611C).
    fn send_out(&mut self, i: usize, step: &mut Step) {
        if self.layers[i].screen.is_some() {
            self.layers[i].going = true;
            step.out.push(i);
        }
    }

    /// 0x4D5BE0 on `vec[0]` — the post-race rebuild's pushes.
    pub fn push_history(&mut self, name: &str) {
        if self.layers.is_empty() {
            self.layers.push(Layer::default());
        }
        self.layers[0].history.push(name.to_string());
    }

    /// 0x4D5DF0 on `vec[0]` with `record` 1 — the rebuild's closing open.
    pub fn show_first(&mut self, name: &str) -> Step {
        if self.layers.is_empty() {
            self.layers.push(Layer::default());
        }
        let mut step = Step::default();
        self.show(0, name, true, &mut step);
        step
    }

    /// **0x4D2100(`name`, `offset`, `record`)**.
    pub fn open(&mut self, name: &str, offset: i32, record: bool) -> Step {
        let mut step = Step::default();
        if self.layers.is_empty() {
            self.layers.push(Layer::default());
        }
        if offset > 0 {
            self.layers.push(Layer::default());
            step.pushed = true;
            let top = self.layers.len() - 1;
            self.show(top, name, record, &mut step);
        } else if offset < 0 && self.layers.len() >= 2 {
            // the top layer's screen out (0x4D22FC) — the layer goes when the tick finds it empty
            // — then the open on the layer under it
            let top = self.layers.len() - 1;
            self.send_out(top, &mut step);
            self.show(top - 1, name, record, &mut step);
        } else {
            let top = self.layers.len() - 1;
            self.show(top, name, record, &mut step);
        }
        step
    }

    /// **0x4D23F0(`arg`)** — the back. The last layer closing ends the front end; the port has
    /// no main loop around it to go back to, so that one is reported at once (`ended`).
    pub fn back(&mut self, arg: i32) -> Step {
        let mut step = Step::default();
        let Some(top) = self.layers.len().checked_sub(1) else {
            step.ended = true;
            return step;
        };
        if arg == -1 {
            // 0x4D24F5…0x4D2529, then the screen's slot 0x7C (0x4D2539)
            self.layers[top].history.clear();
            self.send_out(top, &mut step);
            step.ended = self.layers.len() == 1;
            self.end_if_last(&mut step);
            return step;
        }
        // 0x4D5FB0
        let l = &mut self.layers[top];
        if l.history.is_empty() {
            step.nothing = true;
            return step;
        }
        l.history.pop();
        match l.history.last().cloned() {
            Some(prev) => {
                // `+4` = the name before (0x4D6096) — written whatever `+4` held
                l.pending = Some(prev.clone());
                step.back_to = Some(prev);
            }
            None => step.ended = self.layers.len() == 1,
        }
        self.send_out(top, &mut step);
        self.end_if_last(&mut step);
        step
    }

    /// The last layer closing: the port leaves at once, so the vector is emptied now (the
    /// original's tick would pop it after the out, 0x4D263C).
    fn end_if_last(&mut self, step: &mut Step) {
        if step.ended {
            self.layers.clear();
            step.out.clear();
        }
    }

    /// **0x4D2570**'s swap on layer `i`, once its screen is down (0x4E0E10): `+0` = `+4`, `+4` =
    /// 0 (0x4D25A7…0x4D25AF). The screen now on `+0`, if any.
    pub fn swap(&mut self, i: usize) -> Option<String> {
        let l = self.layers.get_mut(i)?;
        l.going = false;
        l.screen = l.pending.take();
        l.screen.clone()
    }

    /// **0x4D2570**'s second loop: while the top layer has neither `+0` nor `+4` it is freed and
    /// popped (0x4D263C…0x4D26B1). How many were popped.
    pub fn pop_empty(&mut self) -> usize {
        let mut n = 0;
        while self.layers.last().is_some_and(|l| l.screen.is_none() && l.pending.is_none()) {
            self.layers.pop();
            n += 1;
        }
        n
    }

    /// Every screen sent out finished — the tick run until nothing is going out. For the tests.
    pub fn settle(&mut self) -> Shown {
        for i in 0..self.layers.len() {
            if self.layers[i].going {
                self.swap(i);
            }
        }
        self.pop_empty();
        self.shown()
    }

    /// Any layer's screen is going out.
    pub fn any_going(&self) -> bool {
        self.layers.iter().any(|l| l.going)
    }

    /// The bottom layer's pending-else-current screen — the one 0x4D1BD0 (0x4D1BDA…0x4D1BEB) and
    /// the tick (0x4D26E7…0x4D26F8) take the room, the background, the callback list and the
    /// music from.
    pub fn base_next(&self) -> Option<&str> {
        let l = self.layers.first()?;
        l.pending.as_deref().or(l.screen.as_deref())
    }

    /// The screen on show on the top layer.
    pub fn shown(&self) -> Shown {
        match self.layers.last() {
            None => Shown::Ended,
            Some(l) => l.screen.clone().map_or(Shown::Nothing, Shown::Screen),
        }
    }

    /// The screen on show, by name.
    pub fn current(&self) -> Option<&str> {
        self.layers.last().and_then(|l| l.screen.as_deref())
    }

    /// **0x4D6320** — BACK's enable.
    pub fn back_enabled(&self) -> bool {
        if self.back_lock {
            return false;
        }
        match self.layers.as_slice() {
            [one] if one.history.len() != 1 => true,
            _ => self.options_entry,
        }
    }

    /// **0x4D63A0** — exactly one layer.
    pub fn one_layer(&self) -> bool {
        self.layers.len() == 1
    }

    /// 0x4D1E70 for the bottom bar: covered while more than one layer is open (0x4D1F4C).
    pub fn bottom_covered(&self) -> bool {
        self.layers.len() > 1
    }

    /// The whole state in one line, for logs: each layer's history, `*` before its screen (`~`
    /// after it while it goes out), `>` before the one waiting for it.
    pub fn describe(&self) -> String {
        self.layers
            .iter()
            .map(|l| {
                let next = l.pending.as_deref().map(|p| format!(" >{p}")).unwrap_or_default();
                format!("[{}] *{}{}{next}", l.history.join(" "), l.screen.as_deref().unwrap_or("-"), if l.going { "~" } else { "" })
            })
            .collect::<Vec<_>>()
            .join(" | ")
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn s(n: &str) -> Shown {
        Shown::Screen(n.to_string())
    }

    /// 0x4D2100 then the tick run until the screens sent out are down.
    fn open(n: &mut Nav, name: &str, offset: i32, record: bool) -> Shown {
        n.open(name, offset, record);
        n.settle()
    }

    fn back(n: &mut Nav, arg: i32) -> Shown {
        let st = n.back(arg);
        if st.ended {
            return Shown::Ended;
        }
        if st.nothing {
            return Shown::Nothing;
        }
        n.settle()
    }

    #[test]
    fn offset_zero_keeps_history() {
        let mut n = Nav::with_screen("gamesetup");
        assert!(!n.back_enabled(), "one name on one layer");
        assert_eq!(open(&mut n, "singleplayer", 0, true), s("singleplayer"));
        assert!(n.back_enabled());
        assert_eq!(open(&mut n, "quickrace", 0, true), s("quickrace"));
        assert_eq!(n.layers[0].history, ["gamesetup", "singleplayer", "quickrace"]);
        assert_eq!(back(&mut n, 0), s("singleplayer"));
        assert_eq!(back(&mut n, 0), s("gamesetup"));
        assert!(!n.back_enabled());
        // one name left: 0x4D5FB0 pops it and closes the only layer
        assert_eq!(back(&mut n, 0), Shown::Ended);
    }

    #[test]
    fn offset_one_opens_a_layer_without_back() {
        let mut n = Nav::with_screen("gamesetup");
        open(&mut n, "tournament", 0, true);
        open(&mut n, "garage", 0, true);
        assert_eq!(open(&mut n, "carsetup", 1, true), s("carsetup"));
        assert!(!n.one_layer() && !n.back_enabled() && n.bottom_covered());
        open(&mut n, "carsetupdesc", 0, true);
        // the layer's own history: carsetupdesc → carsetup
        assert_eq!(back(&mut n, 0), s("carsetup"));
        // its last name: the layer closes and garage is on top again
        assert_eq!(back(&mut n, 0), s("garage"));
        assert!(n.one_layer() && n.back_enabled());
        assert_eq!(n.layers[0].history, ["gamesetup", "tournament", "garage"]);
    }

    #[test]
    fn offset_minus_one_closes_the_layer_and_opens_below() {
        let mut n = Nav::with_screen("prerace");
        open(&mut n, "repair", 1, true);
        let st = n.open("advancedrepair", -1, true);
        // both screens go out: the top layer's and the one under it, which `advancedrepair` waits for
        assert_eq!(st.out, [1, 0]);
        assert_eq!(n.layers.len(), 2, "the layer stays until its screen is down");
        assert_eq!(n.settle(), s("advancedrepair"));
        assert!(n.one_layer());
        assert_eq!(n.layers[0].history, ["prerace", "advancedrepair"]);
        // with one layer, offset −1 is a plain open (0x4D22DD falls to 0x4D235F)
        assert_eq!(open(&mut n, "x", -1, true), s("x"));
        assert_eq!(n.layers.len(), 1);
    }

    #[test]
    fn unrecorded_open_and_minus_one_back() {
        let mut n = Nav::with_screen("gamesetup");
        // SETTYPECAREERMODE's first time: careerfirst, not recorded
        open(&mut n, "careerfirst", 0, false);
        assert_eq!(n.current(), Some("careerfirst"));
        assert!(!n.back_enabled());
        open(&mut n, "tournament", 0, true);
        assert_eq!(back(&mut n, 0), s("gamesetup"));
        // 0x4D23F0(−1) empties the top layer's history and closes it
        let mut m = Nav::with_screen("gamesetup");
        open(&mut m, "selectname", 1, true);
        open(&mut m, "createplayer", 0, true);
        assert_eq!(back(&mut m, -1), s("gamesetup"));
        assert!(m.one_layer());
        // an empty history: 0x4D5FB0 does nothing
        let mut e = Nav::new();
        e.open("a", 0, false);
        assert_eq!(back(&mut e, 0), Shown::Nothing);
    }

    /// The swap waits for the out (0x4D2570), and a second open on the layer while `+4` is set is
    /// dropped whole (0x4D5DFB) — the history push with it.
    #[test]
    fn the_pending_screen_waits_for_the_out() {
        let mut n = Nav::with_screen("gamesetup");
        let st = n.open("singleplayer", 0, true);
        assert_eq!(st.out, [0]);
        assert_eq!(n.current(), Some("gamesetup"), "+0 stays on show while it goes out");
        assert_eq!(n.base_next(), Some("singleplayer"));
        assert!(n.open("quickrace", 0, true).ignored);
        assert_eq!(n.layers[0].history, ["gamesetup", "singleplayer"]);
        assert_eq!(n.swap(0).as_deref(), Some("singleplayer"));
        assert!(!n.any_going());
        // a layer closed by its back keeps its place until the screen is down
        open(&mut n, "settings", 1, true);
        let st = n.back(0);
        assert_eq!((st.out.as_slice(), st.back_to.as_deref(), st.ended), (&[1][..], None, false));
        assert_eq!(n.layers.len(), 2);
        assert_eq!(n.pop_empty(), 0, "not yet: +0 is still there");
        assert_eq!(n.swap(1), None);
        assert_eq!(n.pop_empty(), 1);
        assert_eq!(n.current(), Some("singleplayer"));
    }

    #[test]
    fn options_entry_and_lock() {
        let mut n = Nav::with_screen("options");
        n.options_entry = true;
        assert!(n.back_enabled());
        n.back_lock = true;
        assert!(!n.back_enabled());
    }
}
