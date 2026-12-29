//! PLATFORM GLUE (iOS, Android): the touch screen. **Not the original's**, which reads a keyboard, a mouse and DirectInput. UI only:
//! nothing here reaches the simulation but through the controls it presses.
//!
//! * **In a race** the virtual pad, kept out of the picture: the left half of the screen is an invisible steering stick (it shows only
//!   under the thumb), the right thumb has two small pedals and the handbrake, and the corners three tiny buttons. It is a
//!   standard pad to the game (`Gamepads::set_virtual_pad`): the player's bindings read it as they read a real one
//!   (`nfs_input::bindings::MODERN_PAD_DEFAULTS`), a real pad keeps working beside it, and the replays record what the bindings read.
//! * **In photo mode** the same pad with the free camera's controls (`photo_pad` reads it as it reads a real one): the left half of the
//!   screen moves, the right half looks, and buttons take a still, rise, sink, zoom, switch the HUD and leave.
//! * **With a real pad connected** neither shows: the fingers are the mouse everywhere, and the pad comes back when that pad goes.
//! * **Everywhere else** (and on a touch that misses the pad's controls in a race) one finger is the mouse: the original's front end is
//!   a mouse interface, so a tap is a move, a press and a release, and a drag drags.
//! * **The keyboard**: the phone's own, shown while a text field has the focus (SDL's text input on / off); what it types arrives as
//!   SDL's text, its Return and Backspace as keys.
//! * **Android** is SDL's there too (`SDLActivity`): the fingers, the keyboard and a real pad come as on iOS; the system's back is the
//!   Escape key (`nfs-window`).
//!
//! `NFS_TOUCH_PAD=1` turns the pad on elsewhere, to look at it on a desktop (**TEST GLUE**).

use crate::*;
use nfs_game::enhanced::{self, TouchHud, TouchSteer};
use nfs_input::gamepad::{BUTTON_ORDER, Button, PadSnapshot};
use std::collections::HashMap;
use nfs_window::event::{Touch, TouchPhase};

mod draw;
pub(crate) mod duo;
mod keyboard;
mod life;
mod spots;
mod tilt;
#[cfg(target_os = "ios")]
pub(crate) use life::ios_setup;
pub(crate) use spots::PANEL_BOTTOM;
use spots::{STICK_TOP, STICK_ZONE};
use tilt::Tilt;

/// The stick's reach, in the layout's units ([`duo::unit`], hundredths of the screen's height): this far from where the thumb came down is a full turn.
const STICK_REACH: f32 = 18.0;
/// The part of the reach around the centre that steers nothing.
const STICK_DEAD: f32 = 0.06;
/// The stick's curve: finer near the centre.
const STICK_CURVE: f32 = 1.7;
/// A fixed stick takes a finger this many reaches from its centre.
const STICK_GRAB: f32 = 1.6;
/// A pad's axis or trigger at its end.
const FULL: i16 = i16::MAX;
/// A tap's press stands for this many frames.
const TAP_FRAMES: u64 = 2;

/// A control of the pad. The pedals can be slid between; the others keep the touch that pressed them.
#[derive(Clone, Copy, PartialEq, Eq, Hash, Debug)]
enum Control {
    Gas,
    Brake,
    Hand,
    Up,
    Down,
    Camera,
    Reset,
    Pause,
    // photo mode's
    Exit,
    Shot,
    Hud,
    Rise,
    Sink,
    ZoomIn,
    ZoomOut,
    // PLATFORM GLUE (GitHub #39): the steering buttons, the race panel's button and, while it is open, its
    // row and level buttons
    SteerL,
    SteerR,
    Panel,
    PanelUp,
    PanelDown,
    LvlDown,
    LvlUp,
    // the steering's small switch: acts when the finger is lifted on it
    Steer,
}

impl Control {
    fn pedal(self) -> bool {
        self.slide().is_some()
    }

    /// The controls a thumb slides between without lifting: the two pedals, the two steering buttons.
    fn slide(self) -> Option<u8> {
        match self {
            Control::Gas | Control::Brake => Some(0),
            Control::SteerL | Control::SteerR => Some(1),
            _ => None,
        }
    }

    /// The label `[English, Russian]`; the race panel's button (`Panel`) closes it while it is open.
    fn label(self, panel_open: bool) -> [&'static str; 2] {
        match self {
            Control::Gas => ["GAS", "ГАЗ"],
            Control::Brake => ["BRAKE", "ТОРМОЗ"],
            Control::Hand => ["HAND", "РУЧНИК"],
            Control::Up | Control::Rise => ["UP", "ВВЕРХ"],
            Control::Down | Control::Sink => ["DOWN", "ВНИЗ"],
            Control::Camera => ["VIEW", "ВИД"],
            Control::Reset => ["RESET", "СБРОС"],
            Control::Pause => ["PAUSE", "ПАУЗА"],
            Control::Exit => ["EXIT", "ВЫХОД"],
            Control::Shot => ["PHOTO", "СНИМОК"],
            Control::Hud => ["HUD", "HUD"],
            Control::ZoomIn => ["ZOOM IN", "БЛИЖЕ"],
            Control::ZoomOut => ["ZOOM OUT", "ДАЛЬШЕ"],
            Control::SteerL => ["LEFT", "ВЛЕВО"],
            Control::SteerR => ["RIGHT", "ВПРАВО"],
            Control::Panel if panel_open => ["CLOSE", "ЗАКРЫТЬ"],
            Control::Panel => ["PANEL", "ПАНЕЛЬ"],
            Control::PanelUp => ["UP", "ВЫШЕ"],
            Control::PanelDown => ["DOWN", "НИЖЕ"],
            // drawn as signs (`draw.rs`)
            Control::LvlDown | Control::LvlUp => ["", ""],
            Control::Steer => ["STEER", "РУЛЬ"],
        }
    }

    /// A press that acts once (the race panel's), not a button held on the pad.
    fn one_shot(self) -> bool {
        matches!(self, Control::Panel | Control::PanelUp | Control::PanelDown | Control::LvlDown | Control::LvlUp | Control::Steer)
    }
}

/// One finger on the pad.
#[derive(Clone, Copy)]
enum Finger {
    /// where it came down, and where it is now
    Stick { x0: f32, y0: f32, x: f32, y: f32 },
    /// the right half in photo mode: the same, for the camera's look
    Look { x0: f32, y0: f32, x: f32, y: f32 },
    Button(Control),
}

#[derive(Default)]
pub(crate) struct TouchPad {
    fingers: HashMap<u64, Finger>,
    /// the finger that is the mouse
    pointer: Option<u64>,
    /// a release held back until the frame after its press (the frame it is due): the HUD's dialogs read the hover from the
    /// frame's pass (`hud_hover`), and a tap's press and release can arrive between two frames
    release_due: Option<u64>,
    frame: u64,
    press_frame: u64,
    /// the keyboard is up
    keyboard: bool,
    /// the box whose keyboard was put away: a box the layout starts focused stays the focused one, and a click on it brings it back
    kb_away: Option<usize>,
    /// a dialog's field (a save name, a question with a text box): its keyboard was put away, and it may hide the dialog's own buttons
    kb_modal_away: bool,
    /// the race was being driven at the last look: its start binds the pad's layout
    driving: bool,
    /// photo mode was up at the last look
    photo: bool,
    /// the on-screen keyboard's Return is being handled as Return (`window_event`), before the keyboard goes
    pub(crate) in_return: bool,
    /// the race's pause for the time away: pressed on the first frame back (after the focus events, whose `release_all` clears a
    /// press made earlier), released on the next
    pause_due: PauseDue,
    /// the steering keys the steering buttons hold now (left, right)
    steer_keys: (bool, bool),
    tilt: Tilt,
    /// the steering chosen in this run ([`App::touch_steer`])
    steer: Option<TouchSteer>,
    /// the race display's places chosen in this run ([`App::touch_hud`])
    hud: Option<TouchHud>,
}

#[derive(Default, Clone, Copy, PartialEq, Eq)]
enum PauseDue {
    #[default]
    None,
    Press,
    Release,
}

/// A phone build (iOS, Android): the touch screen is the pad and the mouse, the on-screen keyboard comes and goes, and the HUD fits the
/// screen's height.
pub(crate) const MOBILE: bool = cfg!(any(target_os = "ios", target_os = "android"));

pub(crate) fn enabled() -> bool {
    static ON: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    *ON.get_or_init(|| MOBILE || nfs_game::config::cfg().nfs_touch_pad.is_set())
}

/// The window's pixels per HUD pixel. The HUD is laid out on a 640x480 design screen centred in `physical / scale` pixels, and a phone's
/// 393 points in landscape would cut its top and bottom off: there the height is 480 (and the width follows).
pub(crate) fn hud_scale(w: &nfs_window::Window) -> f64 {
    if MOBILE {
        w.scale_factor().min(w.inner_size().height as f64 / 480.0).max(0.1)
    } else {
        w.scale_factor()
    }
}

/// The button's slot in [`PadSnapshot::buttons`].
fn slot(b: Button) -> usize {
    BUTTON_ORDER.iter().position(|o| *o == b).unwrap_or(0)
}

impl App {
    /// The player is at the wheel: the pad is up.
    fn touch_driving(&self) -> bool {
        enabled()
            && !self.gamepads.real_pad()
            && self.vehicle.is_some()
            && self.race.is_some()
            && !self.paused
            && !self.photo.active
            && !self.playback_running()
            && !self.replay.race_over
            && !self.replay_save.up
            && self.fe.dialog.as_ref().is_none_or(|(d, _)| !d.up)
    }

    /// The window's pixels and the safe area's insets (left, right) on them: the rounded corners and the camera's cut-out.
    fn touch_geometry(&self) -> (f32, f32, f32, f32) {
        let (w, h, _) = self.hud_geometry();
        let (w, h) = (w as f32, h as f32);
        let (mut left, mut right) = (0.0, 0.0);
        if let Some(win) = &self.window {
            let (x, _, sw, _) = win.safe_area();
            left = x as f32;
            right = (w - x as f32 - sw as f32).max(0.0);
        }
        // TEST GLUE: `NFS_TOUCH_INSETS=<left>,<right>` (pixels) stands for a phone's cut-out on a desktop
        if let [l, r] = nfs_game::config::cfg().nfs_touch_insets.list()[..] {
            (left, right) = (l, r);
        }
        (w, h, left, right)
    }

    /// PLATFORM GLUE (GitHub #39): what the camera's cut-out takes at the left and right edges, on a HUD `hud_w` pixels wide. iOS insets
    /// both edges alike; the camera is at the device's top, and the display's orientation says which edge that is.
    pub(crate) fn touch_cutout(&self, hud_w: u32) -> (f32, f32) {
        let (w, _, left, right) = self.touch_geometry();
        let k = hud_w as f32 / w.max(1.0);
        let (mut l, mut r) = (left * k, right * k);
        // the iPhone Duo's is at the top left or at the bottom right, where nothing of the raised display is
        if duo::here() {
            return (l.round(), 0.0);
        }
        if cfg!(target_os = "ios") {
            use nfs_window::sdl3_sys::video;
            // SAFETY: SDL's video is up (the window exists)
            match unsafe { video::SDL_GetCurrentDisplayOrientation(video::SDL_GetPrimaryDisplay()) } {
                video::SDL_ORIENTATION_LANDSCAPE => r = 0.0,
                video::SDL_ORIENTATION_LANDSCAPE_FLIPPED => l = 0.0,
                _ => {}
            }
        }
        (l.round(), r.round())
    }

    /// Photo mode is up on a touch screen.
    fn touch_photo(&self) -> bool {
        enabled() && self.photo.active && !self.gamepads.real_pad()
    }

    /// PLATFORM GLUE (GitHub #39): how the touch screen steers (a row of the enhancements' settings, [`enhanced::VRow::TouchSteer`]).
    pub(crate) fn touch_steer(&self) -> TouchSteer {
        // the player's stored choice; TEST GLUE: `NFS_TOUCH_STEER=<n>` stands for it (scripted stills)
        static START: std::sync::OnceLock<TouchSteer> = std::sync::OnceLock::new();
        self.touch.steer.unwrap_or_else(|| {
            *START.get_or_init(|| {
                let glue = nfs_game::config::cfg().nfs_touch_steer.as_str().and_then(|v| v.parse().ok()).and_then(TouchSteer::from_index);
                glue.unwrap_or_else(|| enhanced::touch_choices().0)
            })
        })
    }

    /// The settings row's step; the choice is stored at once.
    pub(crate) fn touch_steer_step(&mut self, delta: i32) {
        let steer = self.touch_steer().step(delta);
        self.touch.steer = Some(steer);
        // the gas stays where it is in every layout, the other fingers' controls move
        self.touch.fingers.retain(|_, f| matches!(f, Finger::Button(Control::Gas)));
        self.touch.tilt.value = 0.0;
        self.touch_pad_changed();
        enhanced::save_touch(steer, self.touch_hud());
        tracing::info!(?steer, "touch pad: the steering chosen");
    }

    /// PLATFORM GLUE (GitHub #52): where the race display stands beside the pad (a row like the steering's, [`enhanced::VRow::TouchHud`]).
    pub(crate) fn touch_hud(&self) -> TouchHud {
        // the player's stored choice; TEST GLUE: `NFS_TOUCH_HUD=<n>` stands for it (scripted stills)
        static START: std::sync::OnceLock<TouchHud> = std::sync::OnceLock::new();
        self.touch.hud.unwrap_or_else(|| {
            *START.get_or_init(|| {
                let glue = nfs_game::config::cfg().nfs_touch_hud.as_str().and_then(|v| v.parse().ok()).and_then(TouchHud::from_index);
                glue.unwrap_or_else(|| enhanced::touch_choices().1)
            })
        })
    }

    /// The settings row's step; the choice is stored at once.
    pub(crate) fn touch_hud_step(&mut self, delta: i32) {
        let hud = self.touch_hud().step(delta);
        self.touch.hud = Some(hud);
        enhanced::save_touch(self.touch_steer(), hud);
        tracing::info!(?hud, "touch pad: the race display's places chosen");
    }

    /// The touch pad may be up (a touch screen, no real pad in use).
    pub(crate) fn touch_pad_in_use(&self) -> bool {
        enabled() && !self.gamepads.real_pad()
    }

    /// What the fingers on the pad press now, for the bindings.
    fn touch_snapshot(&self) -> PadSnapshot {
        let u = duo::unit(self.touch_geometry().1);
        let mut p = PadSnapshot::default();
        for f in self.touch.fingers.values() {
            match *f {
                Finger::Button(c) if c.one_shot() || matches!(c, Control::SteerL | Control::SteerR) => {}
                Finger::Stick { x0, y0, x, y } => {
                    p.sticks[0] = stick_axis(x - x0, u);
                    // the race steers with x alone; the free camera also moves with y
                    if self.photo.active {
                        p.sticks[1] = stick_axis(y - y0, u);
                    }
                }
                Finger::Look { x0, y0, x, y } => {
                    p.sticks[2] = stick_axis(x - x0, u);
                    p.sticks[3] = stick_axis(y - y0, u);
                }
                Finger::Button(Control::Gas) => p.triggers[1] = FULL,
                Finger::Button(Control::Brake | Control::Sink) => p.triggers[0] = FULL,
                Finger::Button(Control::Rise) => p.triggers[1] = FULL,
                Finger::Button(Control::ZoomIn) => p.dpad[0] = true,
                Finger::Button(Control::ZoomOut) => p.dpad[2] = true,
                Finger::Button(c) => {
                    let b = match c {
                        Control::Hand | Control::Shot => Button::South,
                        Control::Exit => Button::East,
                        Control::Hud => Button::North,
                        Control::Up => Button::RightTrigger,
                        Control::Down => Button::LeftTrigger,
                        Control::Camera => Button::North,
                        Control::Reset => Button::West,
                        _ => Button::Start,
                    };
                    p.buttons[slot(b)] = true;
                }
            }
        }
        // the tilt steers where no stick does
        if self.touch_driving() && self.touch_steer() == TouchSteer::Tilt && p.sticks[0] == 0 {
            p.sticks[0] = (self.touch.tilt.value * f32::from(FULL)) as i16;
        }
        p
    }

    fn touch_pad_changed(&mut self) {
        let p = self.touch_snapshot();
        self.gamepads.set_virtual_pad(p);
        // the steering buttons hold the steering keys: the keyboard's own steering
        let held = |c: Control| self.touch.fingers.values().any(|f| matches!(f, Finger::Button(b) if *b == c));
        let keys = (held(Control::SteerL), held(Control::SteerR));
        for (was, now, a) in [(self.touch.steer_keys.0, keys.0, Action::SteerLeft), (self.touch.steer_keys.1, keys.1, Action::SteerRight)] {
            if now && !was {
                self.input.press(a);
            } else if was && !now {
                self.input.release(a);
            }
        }
        self.touch.steer_keys = keys;
    }

    /// A one-shot control's press: the race panel's.
    fn touch_one_shot(&mut self, c: Control) {
        match c {
            Control::Panel => self.panel_set_open(!self.panel.open),
            Control::PanelUp => self.panel_move(-1),
            Control::PanelDown => self.panel_move(1),
            Control::LvlDown => self.panel_step(-1),
            Control::LvlUp => self.panel_step(1),
            _ => {}
        }
    }

    /// A finger's event. The mouse's half goes back through `window_event` as the mouse's own events.
    pub(crate) fn touch_event(&mut self, el: &ActiveEventLoop, id: WindowId, t: Touch) {
        let (x, y) = (t.location.x as f32, t.location.y as f32);
        match t.phase {
            TouchPhase::Started => {
                // photo mode: every touch is the camera's; nothing may reach the pause menu hidden under it
                if self.touch_photo() {
                    let (w, _, _, _) = self.touch_geometry();
                    let f = match self.touch_hit(x, y) {
                        Some(c) => Finger::Button(c),
                        None if x < w * STICK_ZONE => Finger::Stick { x0: x, y0: y, x, y },
                        None => Finger::Look { x0: x, y0: y, x, y },
                    };
                    self.touch.fingers.insert(t.id, f);
                    self.touch_pad_changed();
                    return;
                }
                if self.touch_driving() {
                    let (w, h, _, _) = self.touch_geometry();
                    if let Some(c) = self.touch_hit(x, y) {
                        if c.one_shot() && c != Control::Steer {
                            self.touch_one_shot(c);
                        }
                        self.touch.fingers.insert(t.id, Finger::Button(c));
                        self.touch_pad_changed();
                        return;
                    }
                    // a second finger does not steer
                    let free = !self.touch.fingers.values().any(|f| matches!(f, Finger::Stick { .. }));
                    let from = match self.touch_steer() {
                        // a touch near it grabs it, the turn counts from its centre
                        TouchSteer::Fixed => Some(self.touch_stick_home()).filter(|(cx, cy)| (x - cx).hypot(y - cy) < STICK_REACH * duo::unit(h) * STICK_GRAB),
                        TouchSteer::Floating => (x < w * STICK_ZONE && y > h * STICK_TOP).then_some((x, y)),
                        TouchSteer::Buttons | TouchSteer::Tilt => None,
                    };
                    if let Some((x0, y0)) = from.filter(|_| free) {
                        self.touch.fingers.insert(t.id, Finger::Stick { x0, y0, x, y });
                        self.touch_pad_changed();
                        return;
                    }
                }
                if self.touch.pointer.is_none() {
                    self.touch_flush_release(el, id);
                    // a tap away from a text field puts the keyboard away; one on the field takes the focus right back below
                    if self.touch_modal_text() {
                        self.touch.kb_modal_away = !self.touch.kb_modal_away;
                    } else if self.touch.keyboard {
                        self.touch_keyboard_away();
                    }
                    self.touch.pointer = Some(t.id);
                    self.touch.press_frame = self.touch.frame;
                    self.window_event(el, id, WindowEvent::CursorMoved { position: t.location });
                    self.window_event(el, id, WindowEvent::MouseInput { state: ElementState::Pressed, button: MouseButton::Left });
                }
            }
            TouchPhase::Moved => {
                if let Some(f) = self.touch.fingers.get(&t.id).copied() {
                    match f {
                        Finger::Stick { x0, y0, .. } => {
                            self.touch.fingers.insert(t.id, Finger::Stick { x0, y0, x, y });
                        }
                        Finger::Look { x0, y0, .. } => {
                            self.touch.fingers.insert(t.id, Finger::Look { x0, y0, x, y });
                        }
                        // a thumb rocks from one pedal to the other without lifting
                        Finger::Button(c) if c.pedal() => {
                            if let Some(n) = self.touch_hit(x, y).filter(|n| n.slide() == c.slide()) {
                                self.touch.fingers.insert(t.id, Finger::Button(n));
                            }
                        }
                        Finger::Button(_) => {}
                    }
                    self.touch_pad_changed();
                } else if self.touch.pointer == Some(t.id) {
                    self.window_event(el, id, WindowEvent::CursorMoved { position: t.location });
                }
            }
            TouchPhase::Ended | TouchPhase::Cancelled => {
                if let Some(f) = self.touch.fingers.remove(&t.id) {
                    if t.phase == TouchPhase::Ended && matches!(f, Finger::Button(Control::Steer)) && self.touch_hit(x, y) == Some(Control::Steer) {
                        self.touch_steer_step(1);
                        let ids = enhanced::VROW_LEVELS.iter().find(|(v, _)| *v == enhanced::VRow::TouchSteer);
                        if let Some([en, ru]) = ids.and_then(|(_, l)| l.get(self.touch_steer() as usize)) {
                            self.panel.toast = Some((self.panel_str(&format!("steering: {en}"), &format!("руление: {ru}")), Instant::now()));
                        }
                    }
                    self.touch_pad_changed();
                } else if self.touch.pointer == Some(t.id) {
                    self.touch.pointer = None;
                    self.touch.release_due = Some(self.touch.press_frame + TAP_FRAMES);
                    self.touch_flush_due(el, id);
                }
            }
        }
    }

    fn touch_flush_due(&mut self, el: &ActiveEventLoop, id: WindowId) {
        if self.touch.release_due.is_some_and(|at| self.touch.frame >= at) {
            self.touch_flush_release(el, id);
        }
    }

    fn touch_flush_release(&mut self, el: &ActiveEventLoop, id: WindowId) {
        if self.touch.release_due.take().is_some() {
            self.window_event(el, id, WindowEvent::MouseInput { state: ElementState::Released, button: MouseButton::Left });
            // no finger, no pointer: nothing stays lit under where it was
            self.window_event(el, id, WindowEvent::CursorLeft {});
        }
    }

    /// Once a frame, before it: the release held back, the keyboard, and the pad's layout when a race starts.
    pub(crate) fn touch_frame(&mut self, el: &ActiveEventLoop, id: WindowId) {
        if !enabled() {
            return;
        }
        // the pad is connected from the start: the front end's controls screens list it
        if self.touch.frame == 0 {
            self.touch_pad_changed();
        }
        self.touch.frame += 1;
        match self.touch.pause_due {
            PauseDue::Press if self.touch_driving() => {
                self.input.press(Action::Pause);
                self.touch.pause_due = PauseDue::Release;
            }
            PauseDue::Release => {
                self.input.release(Action::Pause);
                self.touch.pause_due = PauseDue::None;
            }
            _ => self.touch.pause_due = PauseDue::None,
        }
        self.touch_flush_due(el, id);
        let driving = self.touch_driving();
        if driving && self.touch_steer() == TouchSteer::Tilt {
            self.touch_tilt_frame();
            self.touch_pad_changed();
        }
        if driving != self.touch.driving {
            self.touch.driving = driving;
            self.touch.tilt.value = 0.0;
            // fingers left on a pad that went away press nothing; a profile loaded since has the keyboard's rows
            self.touch.fingers.clear();
            self.touch_pad_changed();
            if driving {
                self.pad_layout_if_untouched();
            }
        }
        let photo = self.touch_photo();
        if photo != self.touch.photo {
            self.touch.photo = photo;
            // the leaving finger presses nothing in the pause menu underneath, and the key list means nothing on a phone
            self.touch.fingers.clear();
            self.touch_pad_changed();
            if photo {
                self.photo.hint = false;
            }
        }
        let want = self.touch_text_wanted();
        if want != self.touch.keyboard {
            self.touch.keyboard = want;
            // (a desktop's text input is always on: `nfs-window`)
            if MOBILE
                && let Some(w) = &self.window
            {
                w.set_text_input(want);
            }
        }
    }
}

/// A thumb's offset from where it came down as a pad's axis: finer near the centre, a thumb on glass has no spring to feel.
fn stick_axis(d: f32, u: f32) -> i16 {
    let v = (d / (STICK_REACH * u)).clamp(-1.0, 1.0);
    let m = ((v.abs() - STICK_DEAD) / (1.0 - STICK_DEAD)).max(0.0);
    (m.powf(STICK_CURVE) * v.signum() * f32::from(FULL)) as i16
}
