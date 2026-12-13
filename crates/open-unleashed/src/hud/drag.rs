//! **ISS4B-HUDDRAG — the race HUD's trays moved with the mouse** (`RE/notes/hud.md` §2.4, read 2026-12-05).
//!
//! The race's window handlers queue `WM_LBUTTONDOWN` as event **2** and `WM_LBUTTONUP` as **1**, with the
//! pointer, into the one mailbox `[0x610A6C]` / `[0x610A70]` / `[0x610A74]` (0x435180 / 0x435200, while
//! `[0x5CD1E4]`). Once a frame `RaceFrame` (0x4152E0, at 0x415520, unless the race is being left,
//! `[0x606A8C]`) runs the HUD pump 0x425EF0, which takes the mailbox (0x435410; no event: the pointer's
//! place now, 0x5372A0(6) `+4` / `+8`) and, **before** the top dialog sees it, hands `(x, y, event)` to
//! slot 9 of every element of the HUD list `[0x60C9F4]` whose `+4` byte is set (0x425F26…0x425F66) —
//! all thirteen trays (the factory 0x424460 makes them all, every one in the list with `+4` = 1), and
//! every one of them has `HTray`'s slot 9, **0x4344F0**:
//!
//! ```text
//! 0x4344FD  x in [+0x24, +0x24 + w] and y in [+0x28, +0x28 + h]  (both ends in)    else -> 0x434571
//! 0x43451D    event 2 and not held [+0x18]: held = 1, [+0x1C] = x − +0x24, [+0x20] = y − +0x28
//! 0x434544    event 1: held and REPLAY [0x657424] == 0 and state (0x42A400) == 3 -> 0x41EA50 (save)
//! 0x43456A             held = 0
//! 0x434571  held: nx = x − [+0x1C], ny = y − [+0x20]; nx <= 0 -> 0; ny <= 0 -> 0;
//!           nx + w >= W [0x619784] -> W − w; ny + h >= H [0x619788] -> H − h;
//!           [+0x2C] = nx, [+0x30] = ny; slot 12 (nx, ny)    ; the element's place and its pixel global
//! ```
//!
//! So the left button grabs every tray under the pointer, the tray follows the pointer each frame while
//! held (the press point kept, clamped to the screen), and a release **inside** the tray lets go — in a
//! live race (not a replay) with the tray fully in (state 3) it also saves; a release outside (the
//! pointer carried off a tray pinned at an edge) leaves it held. `+0x2C` / `+0x30` is the place the
//! slide (0x4346A0) aims at, so the tray stays where it was put through the pause's slide out and in.
//! The save 0x41EA50 first runs **0x41FED0** — every element the record's options show has its pixel
//! global (`[0x60C828]…[0x60C88C]`, the setters 0x420660…0x4207E0 its slot 12 calls) stored into the
//! record in use `[0x60C95C]` as `float(px / W)`, `float(py / H)` ([`hud_cfg::position_saved`]) — and then
//! writes both tables to `SaveData\<DRIVERNAME>1.hud` / `2.hud` (`XXhud1XX.hud` / `XXhud2XX.hud` when the
//! profile has none, 0x59DC30). The next race reads them back (0x41F7A0 / 0x41FB40: `ftol(frac · W)`).

use std::cell::RefCell;

/// The mailbox's events (0x435180 / 0x435200): none (the pointer's place only), the left button's release, its press.
pub(crate) const EVENT_NONE: u8 = 0;
pub(crate) const EVENT_RELEASE: u8 = 1;
pub(crate) const EVENT_PRESS: u8 = 2;

/// An element as the draw code names it: its 640×480 design `(x, y, width)` ([`super::Hud::element_rects`]).
pub(crate) type TrayKey = (f32, f32, f32);

/// A tray the last HUD draw placed: `rect` = `+0x24`, `+0x28`, `+0x10`, `+0x14` in pixels of the render
/// target (slid), `state` its `+0xC`.
#[derive(Debug, Clone, Copy, PartialEq)]
pub(crate) struct DrawnTray {
    pub(crate) key: TrayKey,
    pub(crate) rect: (i32, i32, i32, i32),
    pub(crate) state: u8,
}

/// What 0x4344F0 leaves for one tray ([`slot9`]): the new hold (the press point inside the tray), the new place
/// when held (slot 12's argument), and whether the save 0x41EA50 runs.
pub(crate) type Slot9 = (Option<(i32, i32)>, Option<(i32, i32)>, bool);

/// A held tray: `+0x18` set, the press point inside it `+0x1C` / `+0x20`, and its size.
#[derive(Debug, Clone, Copy, PartialEq)]
pub(crate) struct Grab {
    pub(crate) key: TrayKey,
    pub(crate) off: (i32, i32),
    pub(crate) size: (i32, i32),
}

thread_local! {
    /// The trays the last HUD draw placed ([`DrawnTray`]), refilled every draw.
    static DRAWN: RefCell<Vec<DrawnTray>> = const { RefCell::new(Vec::new()) };
    /// Where a drag left each moved tray this session (`+0x2C` / `+0x30`, pixels).
    static LIVE: RefCell<Vec<(TrayKey, (i32, i32))>> = const { RefCell::new(Vec::new()) };
}

/// The HUD draw starts: the trays it places are recorded anew.
pub(crate) fn begin_draw() {
    DRAWN.with(|d| d.borrow_mut().clear());
}

/// One tray placed by the draw ([`super::Hud::slide_passes`]).
pub(crate) fn drawn(t: DrawnTray) {
    DRAWN.with(|d| {
        let mut d = d.borrow_mut();
        d.retain(|e| e.key != t.key);
        d.push(t);
    });
}

/// The trays the last draw placed.
pub(crate) fn drawn_trays() -> Vec<DrawnTray> {
    DRAWN.with(|d| d.borrow().clone())
}

/// A moved tray's place this session, in pixels.
pub(crate) fn live_position(key: TrayKey) -> Option<(i32, i32)> {
    LIVE.with(|l| l.borrow().iter().find(|e| e.0 == key).map(|e| e.1))
}

fn set_live(key: TrayKey, p: (i32, i32)) {
    LIVE.with(|l| {
        let mut l = l.borrow_mut();
        match l.iter_mut().find(|e| e.0 == key) {
            Some(e) => e.1 = p,
            None => l.push((key, p)),
        }
    });
}

/// A new session's HUD (the factory 0x424460 makes the elements at their record's places): nothing moved,
/// nothing held, nothing drawn yet.
pub(crate) fn reset_session() {
    LIVE.with(|l| l.borrow_mut().clear());
    DRAWN.with(|d| d.borrow_mut().clear());
}

/// **0x4344F0** for one tray: `held` its `+0x18` / `+0x1C` / `+0x20`, `rect` its place and size, `(x, y)`
/// the pointer, `event` 0 / 1 (release) / 2 (press), `live_race` REPLAY == 0, `state` its `+0xC`,
/// `(sw, sh)` the screen. Returns the new hold, the new place when held (slot 12's argument), and
/// whether the save 0x41EA50 runs.
#[allow(clippy::too_many_arguments)]
pub(crate) fn slot9(
    held: Option<(i32, i32)>,
    rect: (i32, i32, i32, i32),
    (x, y): (i32, i32),
    event: u8,
    live_race: bool,
    state: u8,
    (sw, sh): (i32, i32),
) -> Slot9 {
    let (rx, ry, w, h) = rect;
    let mut held = held;
    let mut save = false;
    // 0x434500…0x43451B: inside on all four sides, both ends included (`jl` / `jg`)
    if x >= rx && x <= rx + w && y >= ry && y <= ry + h {
        match event {
            // 0x43451D…0x434542
            EVENT_PRESS if held.is_none() => held = Some((x - rx, y - ry)),
            // 0x434544…0x43456A
            EVENT_RELEASE => {
                save = held.is_some() && live_race && state == super::TraySlide::IN_PLACE;
                held = None;
            }
            _ => {}
        }
    }
    // 0x434571…0x4345C0
    let place = held.map(|(ox, oy)| {
        let (mut nx, mut ny) = (x - ox, y - oy);
        if nx <= 0 {
            nx = 0;
        }
        if ny <= 0 {
            ny = 0;
        }
        if w + nx >= sw {
            nx = sw - w;
        }
        if h + ny >= sh {
            ny = sh - h;
        }
        (nx, ny)
    });
    (held, place, save)
}

/// The pump's pass over the trays (0x425F26…0x425F66) with the pointer `(x, y)` and `event`: every tray
/// the last draw placed gets slot 9; a held tray the draw did not place (its slide ended out, state 0)
/// is not hit-tested but still follows the pointer. `grabs` is updated, the moved trays' places are set;
/// `true` when a release asks for the save.
pub(crate) fn pump(grabs: &mut Vec<Grab>, (x, y): (i32, i32), event: u8, live_race: bool, screen: (i32, i32)) -> bool {
    DRAWN.with(|drawn| pump_over(&drawn.borrow(), grabs, (x, y), event, live_race, screen))
}

fn pump_over(drawn: &[DrawnTray], grabs: &mut Vec<Grab>, (x, y): (i32, i32), event: u8, live_race: bool, screen: (i32, i32)) -> bool {
    let mut save = false;
    for d in drawn {
        let i = grabs.iter().position(|g| g.key == d.key);
        let (held, place, s) = slot9(i.map(|i| grabs[i].off), d.rect, (x, y), event, live_race, d.state, screen);
        save |= s;
        match (i, held) {
            (Some(i), None) => {
                grabs.remove(i);
            }
            (None, Some(off)) => grabs.push(Grab { key: d.key, off, size: (d.rect.2, d.rect.3) }),
            _ => {}
        }
        if let Some(p) = place {
            set_live(d.key, p);
        }
    }
    for g in grabs.iter().filter(|g| !drawn.iter().any(|d| d.key == g.key)) {
        // APPROXIMATION: the original hit-tests such a tray at the place its slide left it (off the
        // screen's edge); here it only follows the pointer
        let (_, place, _) = slot9(Some(g.off), (i32::MIN / 2, i32::MIN / 2, g.size.0, g.size.1), (x, y), EVENT_NONE, false, 0, screen);
        if let Some(p) = place {
            set_live(g.key, p);
        }
    }
    save
}

#[cfg(test)]
mod tests {
    use super::*;

    const SCREEN: (i32, i32) = (640, 480);

    /// 0x4344F0: a press inside grabs and keeps the press point, the tray follows the pointer clamped to
    /// the screen (`<= 0` → 0, `+ w >= W` → `W − w`), a release inside lets go and saves only in a live
    /// race with the tray in state 3; a press outside or a release outside does nothing.
    #[test]
    fn slot9_grabs_moves_clamps_and_saves() {
        let rect = (427, 33, 73, 35);
        // a press outside: nothing
        assert_eq!(slot9(None, rect, (426, 40), 2, true, 3, SCREEN), (None, None, false));
        // both edges are in
        assert_eq!(slot9(None, rect, (427, 33), 2, true, 3, SCREEN).0, Some((0, 0)));
        assert_eq!(slot9(None, rect, (500, 68), 2, true, 3, SCREEN).0, Some((73, 35)));
        // the press: held at (10, 5) inside, the place unchanged this frame
        let (held, place, save) = slot9(None, rect, (437, 38), 2, true, 3, SCREEN);
        assert_eq!((held, place, save), (Some((10, 5)), Some((427, 33)), false));
        // a move (no event): the pointer minus the press point
        assert_eq!(slot9(held, rect, (300, 200), 0, true, 3, SCREEN), (held, Some((290, 195)), false));
        // clamped: to 0 at the low edges, to W − w / H − h at the far ones
        assert_eq!(slot9(held, rect, (5, 2), 0, true, 3, SCREEN).1, Some((0, 0)));
        assert_eq!(slot9(held, rect, (639, 479), 0, true, 3, SCREEN).1, Some((567, 445)));
        // a release outside the tray leaves it held
        assert_eq!(slot9(held, (290, 195, 73, 35), (100, 100), 1, true, 3, SCREEN).0, held);
        // a release inside: let go, saved in a live race with the tray in
        assert_eq!(slot9(held, (290, 195, 73, 35), (300, 200), 1, true, 3, SCREEN), (None, None, true));
        assert_eq!(slot9(held, (290, 195, 73, 35), (300, 200), 1, false, 3, SCREEN), (None, None, false), "a replay");
        assert_eq!(slot9(held, (290, 195, 73, 35), (300, 200), 1, true, 1, SCREEN), (None, None, false), "sliding in");
        // a release with nothing held saves nothing
        assert_eq!(slot9(None, rect, (437, 38), 1, true, 3, SCREEN), (None, None, false));
        // a second press while held keeps the first press point
        assert_eq!(slot9(held, rect, (480, 60), 2, true, 3, SCREEN).0, held);
    }

    /// The pump: a press grabs every drawn tray under the pointer, a move takes them along, the release
    /// lets go and asks for the save; the place lasts until the session's HUD is made again.
    #[test]
    fn the_pump_drags_overlapping_trays_together() {
        reset_session();
        let a = (427.0, 33.0, 73.0);
        let b = (460.0, 444.0, 73.0);
        let draw = |pa: (i32, i32)| {
            begin_draw();
            drawn(DrawnTray { key: a, rect: (pa.0, pa.1, 73, 35), state: 3 });
            drawn(DrawnTray { key: b, rect: (460, 444, 73, 35), state: 3 });
        };
        let mut grabs = Vec::new();
        draw((427, 33));
        assert!(!pump(&mut grabs, (430, 40), 2, true, SCREEN));
        assert_eq!(grabs.len(), 1);
        assert!(!pump(&mut grabs, (100, 300), 0, true, SCREEN));
        assert_eq!(live_position(a), Some((97, 293)));
        assert_eq!(live_position(b), None);
        draw((97, 293));
        assert!(pump(&mut grabs, (100, 300), 1, true, SCREEN));
        assert!(grabs.is_empty());
        assert_eq!(live_position(a), Some((97, 293)));
        reset_session();
        assert_eq!(live_position(a), None);
    }
}
