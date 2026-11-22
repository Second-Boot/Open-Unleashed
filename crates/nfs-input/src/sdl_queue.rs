//! PLATFORM GLUE: the pads' SDL events, parked until the frame reads them.
//!
//! SDL has one event queue for the window and the pads. The application's event loop (`nfs-window`) pumps it once per
//! pass and hands every event that is not the window's to `Gamepads::feed` ([`push`]); `Gamepads::poll` consumes them at
//! the frame, as it always read the pads, so the pad's keys, the 32 Hz latch and the values read per tick are
//! unchanged. A program without that loop (the tools, the tests) has `Gamepads::poll` pump SDL itself ([`pump`]).
//!
//! *(Until the window moved to SDL the pump ran in a macOS run-loop observer of its own: SDL's HIDAPI detect runs the
//! main run loop (`CFRunLoopRunInMode` in `hidapi/mac/hid.c`), and inside winit's handler that ran winit's queued Cocoa
//! blocks re-entrantly, which winit's guard turned into a panic. SDL's own pump has no such guard and the game's
//! handlers run after it returns, so the observer is gone.)*

use sdl3_sys::events::{SDL_EVENT_GAMEPAD_AXIS_MOTION, SDL_EVENT_JOYSTICK_AXIS_MOTION, SDL_Event, SDL_EventType, SDL_PollEvent};
use std::cell::{Cell, RefCell};
use std::collections::VecDeque;

thread_local! {
    /// the events handed over, in SDL's order; consumed by `Gamepads::poll`
    static QUEUE: RefCell<VecDeque<SDL_Event>> = const { RefCell::new(VecDeque::new()) };
    /// the application's loop feeds the queue ([`set_fed`]): `Gamepads::poll` then never pumps SDL itself (that would
    /// take the window's events)
    static FED: Cell<bool> = const { Cell::new(false) };
}

/// The application's event loop hands SDL's events over from now on (call on the main thread).
pub(crate) fn set_fed() {
    FED.with(|f| f.set(true));
}

/// Whether the application's loop feeds the queue.
pub(crate) fn fed() -> bool {
    FED.with(Cell::get)
}

/// Most events the queue keeps while no frame drains it (PLATFORM GLUE). A pad sends about 1000 axis
/// events a second, and 4096 is about four seconds of them: far more than a frame gap (~17 ms at
/// 60 Hz) or a stall of the loop, so a live queue is never trimmed. Beyond it the oldest axis
/// motion is dropped (see [`cap_queue`]); at 128 bytes an event the cap bounds the axis backlog to
/// about 512 KB, where an unbounded queue grew for as long as the intro movies or a hidden window ran.
pub(crate) const QUEUE_CAP: usize = 4096;

/// Whether an event is axis motion (a stick or trigger sample): the only kind [`cap_queue`] may drop.
/// Device added / removed and button events are never dropped: the pad list and the presses must
/// stay right however long the queue waited.
fn is_axis_motion(ev: &SDL_Event) -> bool {
    // SAFETY: the type field is valid in every union member
    let ty = SDL_EventType(unsafe { ev.r#type });
    ty == SDL_EVENT_GAMEPAD_AXIS_MOTION || ty == SDL_EVENT_JOYSTICK_AXIS_MOTION
}

/// Trim `q` to at most `cap` entries by dropping the **oldest** axis-motion entries first, keeping
/// the order of what stays. Entries that `is_axis` rejects are never dropped, so the queue may stay
/// longer than `cap` when it holds nothing else to drop. Only a backlog of over `cap` events is
/// trimmed (seconds of samples), so the newest samples survive; an axis whose last sample is older
/// than all the dropped ones can lose it — the race reads the pad's axis state from SDL, not from
/// these events. Returns how many entries were dropped.
fn cap_queue<T>(q: &mut VecDeque<T>, cap: usize, is_axis: impl Fn(&T) -> bool) -> usize {
    if q.len() <= cap {
        return 0;
    }
    let mut excess = q.len() - cap;
    let mut dropped = 0;
    // `retain` visits the entries front (oldest) to back, so the oldest axis entries go first
    q.retain(|e| {
        if excess > 0 && is_axis(e) {
            excess -= 1;
            dropped += 1;
            false
        } else {
            true
        }
    });
    dropped
}

/// One event from the application's loop.
pub(crate) fn push(ev: SDL_Event) {
    QUEUE.with(|q| {
        let mut q = q.borrow_mut();
        q.push_back(ev);
        cap_queue(&mut q, QUEUE_CAP, is_axis_motion);
    });
}

/// Drain SDL's event queue into ours (a program without the application's loop).
pub(crate) fn pump() {
    let mut ev = SDL_Event::default();
    // SAFETY: SDL_PollEvent fills `ev`; the borrow is taken per push, not across SDL_PollEvent
    while unsafe { SDL_PollEvent(&mut ev) } {
        QUEUE.with(|q| q.borrow_mut().push_back(ev));
    }
    QUEUE.with(|q| cap_queue(&mut q.borrow_mut(), QUEUE_CAP, is_axis_motion));
}

/// The next parked event.
pub(crate) fn next() -> Option<SDL_Event> {
    QUEUE.with(|q| q.borrow_mut().pop_front())
}

#[cfg(test)]
mod tests {
    use super::*;
    use sdl3_sys::events::{SDL_EVENT_GAMEPAD_ADDED, SDL_EVENT_GAMEPAD_BUTTON_DOWN, SDL_EVENT_JOYSTICK_ADDED, SDL_EVENT_JOYSTICK_REMOVED};

    /// (is an axis sample, a tag for the order checks)
    fn ev(axis: bool, tag: u32) -> (bool, u32) {
        (axis, tag)
    }

    #[test]
    fn a_queue_within_the_cap_is_untouched() {
        let mut q: VecDeque<_> = (0..10).map(|i| ev(true, i)).collect();
        assert_eq!(cap_queue(&mut q, 10, |e| e.0), 0);
        assert_eq!(q.len(), 10);
    }

    #[test]
    fn the_oldest_axis_samples_go_first_and_the_order_is_kept() {
        let mut q: VecDeque<_> = (0..10).map(|i| ev(true, i)).collect();
        assert_eq!(cap_queue(&mut q, 4, |e| e.0), 6);
        let tags: Vec<u32> = q.iter().map(|e| e.1).collect();
        assert_eq!(tags, vec![6, 7, 8, 9]);
    }

    #[test]
    fn events_that_are_not_axis_motion_are_never_dropped() {
        // buttons / device events at the front (the oldest) and between the axis samples
        let mut q: VecDeque<_> = VecDeque::new();
        q.push_back(ev(false, 100)); // oldest: a press
        for i in 0..6 {
            q.push_back(ev(true, i));
            if i == 2 {
                q.push_back(ev(false, 200)); // a device added in the middle
            }
        }
        // 8 entries, cap 4: 4 axis samples must go, the two non-axis entries stay
        assert_eq!(cap_queue(&mut q, 4, |e| e.0), 4);
        let tags: Vec<u32> = q.iter().map(|e| e.1).collect();
        assert_eq!(tags, vec![100, 200, 4, 5]);
    }

    #[test]
    fn a_queue_of_only_other_events_stays_long() {
        let mut q: VecDeque<_> = (0..10).map(|i| ev(false, i)).collect();
        assert_eq!(cap_queue(&mut q, 4, |e| e.0), 0);
        assert_eq!(q.len(), 10);
    }

    #[test]
    fn only_axis_motion_events_are_droppable() {
        let mut e = SDL_Event::default();
        let mut kind = |t: SDL_EventType| {
            e.r#type = t.0;
            is_axis_motion(&e)
        };
        assert!(kind(SDL_EVENT_GAMEPAD_AXIS_MOTION));
        assert!(kind(SDL_EVENT_JOYSTICK_AXIS_MOTION));
        assert!(!kind(SDL_EVENT_GAMEPAD_BUTTON_DOWN));
        assert!(!kind(SDL_EVENT_GAMEPAD_ADDED));
        assert!(!kind(SDL_EVENT_JOYSTICK_ADDED));
        assert!(!kind(SDL_EVENT_JOYSTICK_REMOVED));
    }
}
