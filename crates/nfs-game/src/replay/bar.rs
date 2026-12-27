//! The replay's control bar: its cells, events, fades and tooltips (0x42D1E0, 0x42D880).

use super::*;

/// One cell of the bar: which `DashHud/replay.fsh` glyph it shows and the **box** the original
/// centres that glyph in. The box is not the glyph's own size — three of the seven disagree with the
/// file, and these are the numbers 0x42C910 passes to `0x422DF0` (`hud.md` §5.2).
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct BarCell {
    /// index into `replay.fsh`; the name is the file's own four-character tag
    pub glyph: usize,
    pub name: &'static str,
    pub box_w: f32,
    pub box_h: f32,
}

/// The seven cells, left to right, in the order 0x42DEF0 lays their positions out. Two of them have
/// alternatives the state picks between: cell 2 is `paus` or `next` by the ctor's byte argument and
/// `play` when playback is stopped (`this+0xC8` / `this+0xCC` share `+0x13C`), and cell 4 is one of
/// the four speed glyphs (`this+0xD8 … +0xE4` all share `+0x14C`).
pub const BAR: [BarCell; 7] = [
    BarCell { glyph: 0, name: "cam", box_w: 14.0, box_h: 12.0 },
    BarCell { glyph: 3, name: "rest", box_w: 11.0, box_h: 9.0 },
    BarCell { glyph: 1, name: "paus", box_w: 8.0, box_h: 9.0 },
    BarCell { glyph: 2, name: "quit", box_w: 9.0, box_h: 10.0 },
    BarCell { glyph: 5, name: "I.1X", box_w: 16.0, box_h: 13.0 },
    BarCell { glyph: 4, name: "Irac", box_w: 14.0, box_h: 13.0 },
    BarCell { glyph: 9, name: "save", box_w: 14.0, box_h: 13.0 },
];

/// The alternative glyphs cells 2 and 4 swap in: `play` 0xB and `next` 0xA for the pause cell, and
/// the four speed steps for cell 4 in the file's own order — `I.1X`, `I.2X`, `I.25`, `I.5`.
pub const BAR_PLAY: usize = 0xB;
pub const BAR_NEXT: usize = 0xA;
pub const BAR_SPEEDS: [usize; 4] = [5, 6, 7, 8];

/// The cell, `[0x5B2EF0]` × `[0x5B2EF4]`.
pub const BAR_CELL: (f32, f32) = (21.0, 18.0);
/// Cell pitch: `+0x15 + 0x1E` at 0x42DF4C and its five twins.
pub const BAR_PITCH: f32 = 21.0 + 30.0;

/// **Where the bar goes** — `0x42DEF0`, which is the only thing that sets `this+0x12C … +0x160`.
///
/// ```text
/// 0x42DEFA  total = 8·cell − cell + 0xB4 = 7·21 + 180 = 327      ; and 6·pitch + cell is 327 too
/// 0x42DF0D  x0    = [0x619784]/2 − total/2                       ; screen width, halved signed
/// 0x42DF21  y     = [0x619788] − 0x1E                            ; thirty up from the bottom
/// 0x42DF34  cell i at (x0 + i·(cell + 30), y)
/// 0x42DFC4  the bar's own frame at (x0 − 3, y − 3)
/// ```
///
/// Every halving is `cdq ; sub ; sar 1` — signed, so an odd screen width biases the bar left by one
/// rather than wrapping. Returns the seven cell origins and the frame origin.
pub fn control_bar(screen_w: f32, screen_h: f32) -> ([(f32, f32); 7], (f32, f32)) {
    let half = |v: f32| ((v as i32) - if (v as i32) < 0 { 1 } else { 0 }) >> 1;
    let total = 7.0 * BAR_CELL.0 + 180.0;
    let x0 = (half(screen_w) - half(total)) as f32;
    let y = screen_h - 30.0;
    let mut out = [(0.0, 0.0); 7];
    for (i, c) in out.iter_mut().enumerate() {
        *c = (x0 + i as f32 * BAR_PITCH, y);
    }
    (out, (x0 - 3.0, y - 3.0))
}

/// Where one glyph lands inside its cell: `x = (21 − w)/2 + cellX + 1`, `y = (18 − h)/2 + cellY + 1`
/// (0x42C993 and its eleven twins), the halving signed again.
pub fn cell_glyph_origin(cell: (f32, f32), box_w: f32, box_h: f32) -> (f32, f32) {
    let half = |v: f32| ((v as i32) - if (v as i32) < 0 { 1 } else { 0 }) >> 1;
    (half(BAR_CELL.0 - box_w) as f32 + cell.0 + 1.0, half(BAR_CELL.1 - box_h) as f32 + cell.1 + 1.0)
}

/// What a press on one of the bar's cells asks for — `HReplay`'s slot 9, **0x42D880**(x, y, event),
/// settled from the code (read 2026-09-26). Each cell is hit-tested against its own position field
/// (the same `+0x12C…+0x160` pairs 0x42DEF0 lays out), `x` in `[cx, cx + 21]` and `y` in
/// `[cy, cy + 18]` — `jl` / `jg` on integers, so both edges are inside — and answers only **event
/// 2**, the left button going down (`WM_LBUTTONDOWN` → 0x435180), once per press: a latch per
/// cell `[0x60CB50 + i]` is set by the answer and cleared by any other event with the pointer in
/// that cell. The answers, by cell (left to right, 0x42DEF0's order):
///
/// | cell | field | answer |
/// |---|---|---|
/// | 0 `cam` | `+0x12C` | **6** (0x42D8FC) → `RaceFrame` command 8, the next camera |
/// | 1 `rest` | `+0x134` | **7** with `+0x174 = 5` (0x42D984…0x42D98E) — or **0x17** when `+0x198` |
/// | 2 `paus` / `play` | `+0x13C` | **8** with `+0x199` flipped (0x42DA24…0x42DA34) — or **0x16** when `+0x198` |
/// | 3 `quit` | `+0x144` | **9** (0x42DB45), only without `+0x198` |
/// | 4 speed | `+0x14C` | `+0x174` stepped, then **0xA…0xD** (0x42DBCF…0x42DC2C), only without `+0x198` |
/// | 5 `Irac` | `+0x154` | **0xE** (0x42DABD) |
/// | 6 `save` | `+0x15C` | **0xF** (0x42DCA6), only without `+0x198` |
///
/// `+0x198` is the constructor's byte, 1 only for a network race (`FEGAME_TYPE 3`, 0x424F7B…
/// 0x424F90): there cell 2 shows `next` and the two cells step the car (0x16 → command 9, 0x17 →
/// command 10), and quit, speed and save are neither drawn (0x42D3CD) nor tested (0x42DAFC). The
/// in-race action table (`[0x415D9C + event − 1]`, 0x415520) maps 6 → 8, 7 → 1, 8 → 3, 9 → 2,
/// 0xA…0xD → 4…7, 0x16 → 9, 0x17 → 10; 0xE and 0xF reach no command — the HUD's pump takes them
/// (0x42664B, 0x4264EE), and it takes 7 as well before passing it on (0x4266BD).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum BarEvent {
    /// 6 → command 8
    Camera,
    /// 7 → command 1: quit with `[0x657428] = 1`, which the session loop reads as "play it again"
    Restart,
    /// 8 → command 3, the pause toggle
    Pause,
    /// 9 → command 2, quit
    Quit,
    /// 0xA…0xD → command 4…7
    Speed(Speed),
    /// 0xE: the result pages again
    Results,
    /// 0xF: `HReplaySave`
    Save,
    /// 0x16 → command 9 (network only)
    NextCar,
    /// 0x17 → command 10 (network only)
    PrevCar,
}

impl BarEvent {
    /// The event number the slot returns.
    pub fn code(self) -> u8 {
        match self {
            BarEvent::Camera => 6,
            BarEvent::Restart => 7,
            BarEvent::Pause => 8,
            BarEvent::Quit => 9,
            BarEvent::Speed(Speed::Normal) => 0xA,
            BarEvent::Speed(Speed::Double) => 0xB,
            BarEvent::Speed(Speed::Quarter) => 0xC,
            BarEvent::Speed(Speed::Half) => 0xD,
            BarEvent::Results => 0xE,
            BarEvent::Save => 0xF,
            BarEvent::NextCar => 0x16,
            BarEvent::PrevCar => 0x17,
        }
    }
}

/// Which cell the pointer `(x, y)` (whole pixels, the HUD's 640 × 480) is on — 0x42D8CD…0x42D8EA
/// and its six twins: `x < cx` or `x > cx + 21` misses (`jl` / `jg`), the same for `y` with 18.
/// The cells are 30 apart, so at most one matches. The draw 0x42D4C0 lights a cell's outline by
/// the same test (0x42D6B0…0x42D6D3).
/// The cells the network bar (`+0x198`, built for `FEGAME_TYPE 3`, 0x424F7B) neither draws (0x42D3CD…0x42D3D5 jumps over
/// their draws to 0x42D476) nor tests (0x42D880's `+0x198` tests, 0x42D97A / 0x42DA1A / 0x42DAFC…): quit, speed and save
/// — so their hover counts stay at the constructor's 0 and no tooltip comes for them.
pub fn is_cell_off_in_network(cell: usize) -> bool {
    matches!(cell, 3 | 4 | 6)
}

pub fn bar_cell_at(cells: &[(f32, f32); 7], x: i32, y: i32) -> Option<usize> {
    cells.iter().position(|&(cx, cy)| {
        let (cx, cy) = (cx as i32, cy as i32);
        x >= cx && x <= cx + BAR_CELL.0 as i32 && y >= cy && y <= cy + BAR_CELL.1 as i32
    })
}

/// A press on `cell` (0x42D880 with event 2): the answer, given the bar's own state and `network`
/// (`+0x198`). The `rest` cell puts the speed step `+0x174` back to 5 (0x42D984) and the speed
/// cell steps it (0x42DBCF), both on the bar ([`BarState`]). See [`BarEvent`]. (history: `game-history.md` §20.4)
pub fn bar_event(cell: usize, bar: &mut BarState, network: bool) -> Option<BarEvent> {
    match (cell, network) {
        (0, _) => Some(BarEvent::Camera),
        (1, false) => {
            bar.step = 5;
            Some(BarEvent::Restart)
        }
        (1, true) => Some(BarEvent::PrevCar),
        (2, false) => Some(BarEvent::Pause),
        (2, true) => Some(BarEvent::NextCar),
        (3, false) => Some(BarEvent::Quit),
        (4, false) => Some(BarEvent::Speed(bar.press_speed())),
        (5, _) => Some(BarEvent::Results),
        (6, false) => Some(BarEvent::Save),
        _ => None,
    }
}

/// The bar's frame box for the auto-hide test, `+0x24 / +0x28` and `+0x10 / +0x14`: the tray's
/// origin is the frame origin of [`control_bar`] (0x42DFEC…0x42DFFC → 0x4342E0 → 0x434310) and its
/// size the constructor's `[0x60CB48]` × `[0x60CB4C]` (333 × 24, 0x42C96A → 0x42DEF0 → 0x4340A0).
pub const BAR_FRAME: (f32, f32) = (6.0 * BAR_PITCH + BAR_CELL.0 + 6.0, BAR_CELL.1 + 6.0);

/// `HReplay`'s own state beyond its cells — built once per **session** by the HUD factory (0x424F90
/// / 0x424FA6 → 0x42C910; a restart and the automatic replay keep it), read 2026-09-27:
///
/// * `step` is `+0x174`, the speed cell's step 5…8 (0x42D0B3 sets 5): the draw shows glyph
///   `+0xDC + 4·step` (0x42D40A…0x42D42F, the four speed widgets `+0xD8…+0xE4` copied to `+0xF0…`,
///   0x42D095…0x42D0C9) and a press steps it (0x42DBCF…0x42DBE3) and answers by it (table 0x42DCF8)
///   — **not** by the playback's speed `[0x606864]`, which a playback start puts back to normal
///   (0x413ECF) without touching `+0x174`. The `rest` cell puts it back to 5 (0x42D984).
/// * `away` is `+0x124`: slot 9 (0x42D880, the pump's call once per `RaceFrame`, 0x415520 →
///   0x4264CC) zeroes it with the pointer inside the bar's frame box (0x4344B0, edges inside) and
///   otherwise counts it up to 0x28 (0x42D8A0…0x42D8BB).
/// * `hover[i]` are `+0x108 + 4i` (cleared by the constructor, 0x42D076…0x42D093): the same count
///   per cell, the pointer in the cell (0x42D911…0x42D931 and its six twins) — the tooltip's
///   (0x42DE1D: drawn from 0x28 on).
/// * `pinned` is `+0x178`: the HUD's frame 0x425950 sets it while a dialog is queued
///   (`[0x60C9C4]` not empty, 0x425CF5…0x425D0C) and, once the queue is empty, clears it with
///   `away` (0x42D4A0 at 0x425D22).
/// * `state` / `stamp` are the tray's `+0xC` and `+0xB4`. The draw (0x42D22F…0x42D282) closes the
///   bar — slot 5(2) — when `away >= 0x28` and not `pinned` and the state is 3 or 1, and opens it —
///   slot 5(1) — otherwise when the state is 0 or 2; slot 5 stamps `[0x606AC8]` (0x434490). The
///   bar is built with `+0xBC = 1` (0x42C919), so its tray **fades** (slot 14 0x4349F0: `pct =
///   min((clock − stamp)·100 / 48, 100)`, signed `idiv`) and nothing moves it to 3 or 0 — only
///   the slide (0x4346A0, for `+0xBC == 0`) does that. So after its first opening the bar lives in
///   states 1 (fading in, then held at 100) and 2 (fading out, then held at 0).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct BarState {
    pub step: u8,
    pub away: i32,
    pub hover: [i32; 7],
    pub pinned: bool,
    pub state: u8,
    pub stamp: u64,
}

impl Default for BarState {
    fn default() -> Self {
        Self::new()
    }
}

impl BarState {
    /// The constructor 0x42C910: `+0x174 = 5` (0x42D0B3), `+0x178 = 0`, the counters 0
    /// (0x42D076…), the tray in state 0 with stamp 0 (0x42A369, 0x433FDD).
    pub fn new() -> Self {
        Self { step: 5, away: 0, hover: [0; 7], pinned: false, state: 0, stamp: 0 }
    }

    /// The speed the step stands for, through 0x42DCF8: 5 → 0xA normal, 6 → 0xB double, 7 → 0xC
    /// quarter, 8 → 0xD half (`RaceFrame`'s commands 4…7).
    pub fn speed(&self) -> Speed {
        match self.step {
            6 => Speed::Double,
            7 => Speed::Quarter,
            8 => Speed::Half,
            _ => Speed::Normal,
        }
    }

    /// Which of the four speed glyphs cell 4 shows: widget `+0xDC + 4·step` (0x42D413), i.e.
    /// `+0xD8…+0xE4` for 5…8, which the constructor built from `replay.fsh` entries 5, 6, 7, 8
    /// (0x42CC8E, 0x42CD01, 0x42CD74, 0x42CDE7) — `I.1X`, `I.2X`, `I.25`, `I.5`.
    pub fn glyph(&self) -> usize {
        BAR_SPEEDS[usize::from(self.step.clamp(5, 8) - 5)]
    }

    /// A press on the speed cell (0x42DBCF…0x42DBE3): `++step`, above 8 back to 5; the answer is
    /// the new step's.
    pub fn press_speed(&mut self) -> Speed {
        self.step += 1;
        if self.step > 8 {
            self.step = 5;
        }
        self.speed()
    }

    /// Slot 9's counting (0x42D892…0x42D8BB and 0x42D8C1…0x42DCE2), run once per frame with the
    /// pointer in whole pixels, or `None` when the port has none (the pointer off the window —
    /// counted as off the bar). The cells' latches are [`bar_cell_at`]'s caller's.
    pub fn count(&mut self, cells: &[(f32, f32); 7], frame: (f32, f32), pointer: Option<(i32, i32)>, network: bool) {
        let inside = pointer.is_some_and(|(x, y)| {
            let (fx, fy) = (frame.0 as i32, frame.1 as i32);
            x >= fx && x <= fx + BAR_FRAME.0 as i32 && y >= fy && y <= fy + BAR_FRAME.1 as i32
        });
        self.away = if inside { 0 } else { (self.away + 1).min(0x28) };
        let over = pointer.and_then(|(x, y)| bar_cell_at(cells, x, y)).filter(|&i| !(network && is_cell_off_in_network(i)));
        for (i, h) in self.hover.iter_mut().enumerate() {
            *h = if over == Some(i) { (*h + 1).min(0x28) } else { 0 };
        }
    }

    /// The draw's transition (0x42D22F…0x42D282) at `[0x606AC8]` = `clock`.
    pub fn transition(&mut self, clock: u64) {
        let target = if self.away >= 0x28 && !self.pinned {
            matches!(self.state, 3 | 1).then_some(2)
        } else {
            matches!(self.state, 0 | 2).then_some(1)
        };
        if let Some(s) = target {
            self.state = s;
            self.stamp = clock;
        }
    }

    /// The HUD frame's pin (0x425CF5…0x425D22), after the draw: a dialog queued pins the bar; the
    /// queue empty again unpins it and zeroes `away`.
    pub fn pin(&mut self, dialog_queued: bool) {
        if dialog_queued {
            self.pinned = true;
        } else if self.pinned {
            self.away = 0;
            self.pinned = false;
        }
    }

    /// The fade in per cent the draw scales everything by (0x42D29B…0x42D2D2): slot 14 in state
    /// 1, `100 − ` it in state 2; `None` in state 0 (0x42D28E: not drawn). State 3 would read a
    /// local the draw never wrote (0x42D2CE, the `push ecx` slot, i.e. `this`) — unreachable, see
    /// the struct.
    pub fn pct(&self, clock: u64) -> Option<i32> {
        let slot14 = || ((clock as i64 - self.stamp as i64) * 100 / 48).min(100) as i32;
        match self.state {
            1 => Some(slot14()),
            2 => Some(100 - slot14()),
            3 => Some(100),
            _ => None,
        }
    }
}

/// The tooltips 0x42DD10 (drawn at the end of the bar's draw, 0x42D478): the FE string of each
/// cell (`hud.loc` through 0x41E160 → 0x536DA0), `+0x17C…+0x194` rebuilt every draw — cell 2 is
/// 18149 (0x46E5) while `+0x199` is clear and 18173 (0x46FD) while it is set.
///
/// **The network bar** (`+0x198`, 0x42DD3A…0x42DD80): cell 1 reads 18163 (0x46F3) in place of 18148 and cell 2 reads 18164
/// (0x46F4) whatever `+0x199` says — «previous / next car»'s strings.
pub fn bar_tooltip(cell: usize, paused: bool, network: bool) -> u32 {
    match cell {
        0 => 18147,
        1 if network => 18163,
        1 => 18148,
        2 if network => 18164,
        2 if paused => 18173,
        2 => 18149,
        3 => 18194,
        4 => 18150,
        5 => 18151,
        _ => 18152,
    }
}
