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
use super::race_panel::Pen;
use nfs_input::gamepad::{BUTTON_ORDER, Button, PadSnapshot};
use std::collections::HashMap;
use nfs_window::event::{Touch, TouchPhase};
use nfs_window::event::KeyEvent;
use nfs_window::keyboard::{Key, NamedKey};

/// The stick's reach, in hundredths of the screen's height: this far from where the thumb came down is a full turn.
const STICK_REACH: f32 = 18.0;
/// The part of the reach around the centre that steers nothing.
const STICK_DEAD: f32 = 0.06;
/// A touch in this left part of the screen, below [`STICK_TOP`], steers; the stick appears where it came down.
const STICK_ZONE: f32 = 0.50;
const STICK_TOP: f32 = 0.18;
/// The small mark that says where the stick is when no thumb is on it: hundredths of the height from the safe area's left and the
/// screen's bottom, and its radius.
const STICK_HOME: (f32, f32, f32) = (16.0, 22.0, 5.0);
/// How far outside its drawn circle a control still takes a finger, as a multiple of the radius: the drawn ones are small so as not to
/// cover the road, and a thumb does not look where it lands.
const REACH_PEDAL: f32 = 1.5;
const REACH_BUTTON: f32 = 1.3;

/// A control of the pad. `Pedal`s can be slid between; the others keep the touch that pressed them.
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
}

impl Control {
    fn pedal(self) -> bool {
        matches!(self, Control::Gas | Control::Brake)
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

/// A button on the screen: its centre and radius in the window's pixels, and its label.
struct Spot {
    c: Control,
    x: f32,
    y: f32,
    r: f32,
    en: &'static str,
    ru: &'static str,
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
    *ON.get_or_init(|| MOBILE || std::env::var_os("NFS_TOUCH_PAD").is_some())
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

/// What iOS asks of a game at its start. The screen stays on while the game is in front (a replay, a movie and a race have long
/// stretches without a touch; SDL's screen saver switch is UIKit's idle timer, and iOS restores it when the game leaves), and the sound
/// does not follow the ring / silent switch: `cpal` leaves the session at its default category, which that switch silences.
#[cfg(target_os = "ios")]
pub(crate) fn ios_setup() {
    use objc2::runtime::AnyObject;
    use objc2::{class, msg_send};
    #[link(name = "AVFAudio", kind = "framework")]
    unsafe extern "C" {
        static AVAudioSessionCategoryPlayback: *mut AnyObject;
    }
    // SAFETY: called on the main thread (window creation, SDL's video is up); the session's `setCategory:error:` takes the
    // framework's constant and a null error pointer
    unsafe {
        nfs_window::sdl3_sys::video::SDL_DisableScreenSaver();
        let session: *mut AnyObject = msg_send![class!(AVAudioSession), sharedInstance];
        let error: *mut *mut AnyObject = std::ptr::null_mut();
        let ok: bool = msg_send![session, setCategory: AVAudioSessionCategoryPlayback, error: error];
        tracing::info!(ok, "audio session: playback");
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
        (w, h, left, right)
    }

    /// Photo mode is up on a touch screen.
    fn touch_photo(&self) -> bool {
        enabled() && self.photo.active && !self.gamepads.real_pad()
    }

    fn touch_spots(&self) -> Vec<Spot> {
        let (w, h, _, right) = self.touch_geometry();
        let u = h / 100.0;
        let edge = w - right;
        let spot = |c, x: f32, y: f32, r: f32, en, ru| Spot { c, x: edge - x * u, y: y * u, r: r * u, en, ru };
        if self.touch_photo() {
            return vec![
                spot(Control::Shot, 14.0, 80.0, 12.0, "PHOTO", "СНИМОК"),
                spot(Control::Rise, 10.0, 44.0, 6.0, "UP", "ВВЕРХ"),
                spot(Control::Sink, 10.0, 60.0, 6.0, "DOWN", "ВНИЗ"),
                spot(Control::ZoomIn, 25.0, 44.0, 6.0, "ZOOM +", "ЗУМ +"),
                spot(Control::ZoomOut, 25.0, 60.0, 6.0, "ZOOM -", "ЗУМ -"),
                spot(Control::Hud, 8.0, 9.0, 5.5, "HUD", "HUD"),
            ];
        }
        let mut v = vec![
            spot(Control::Gas, 14.0, 80.0, 12.0, "GAS", "ГАЗ"),
            spot(Control::Brake, 41.0, 84.0, 10.5, "BRAKE", "ТОРМОЗ"),
            spot(Control::Hand, 41.0, 63.0, 6.5, "HAND", "РУЧНИК"),
            spot(Control::Camera, 8.0, 9.0, 5.5, "VIEW", "ВИД"),
            spot(Control::Reset, 23.0, 9.0, 5.5, "RESET", "СБРОС"),
        ];
        // an automatic gearbox has no use for them
        if !self.player_automatic() {
            v.push(spot(Control::Up, 10.0, 57.0, 6.0, "UP", "ВВЕРХ"));
            v.push(spot(Control::Down, 25.0, 59.0, 6.0, "DOWN", "ВНИЗ"));
        }
        v
    }

    /// The pause button sits on the other side, away from the fingers that drive.
    fn touch_pause_spot(&self) -> Spot {
        let (_, h, left, _) = self.touch_geometry();
        let u = h / 100.0;
        let (c, en, ru) = if self.touch_photo() { (Control::Exit, "EXIT", "ВЫХОД") } else { (Control::Pause, "PAUSE", "ПАУЗА") };
        Spot { c, x: left + 8.0 * u, y: 9.0 * u, r: 5.5 * u, en, ru }
    }

    fn touch_hit(&self, x: f32, y: f32) -> Option<Control> {
        let mut spots = self.touch_spots();
        spots.push(self.touch_pause_spot());
        // the nearest whose generous circle holds the finger
        spots
            .iter()
            .map(|s| (s, ((x - s.x).powi(2) + (y - s.y).powi(2)).sqrt() / s.r))
            .filter(|(s, d)| *d < if s.c.pedal() { REACH_PEDAL } else { REACH_BUTTON })
            .min_by(|a, b| a.1.total_cmp(&b.1))
            .map(|(s, _)| s.c)
    }

    /// What the fingers on the pad press now, for the bindings.
    fn touch_snapshot(&self) -> PadSnapshot {
        let (_, h, _, _) = self.touch_geometry();
        let mut p = PadSnapshot::default();
        for f in self.touch.fingers.values() {
            match *f {
                Finger::Stick { x0, y0, x, y } => {
                    p.sticks[0] = stick_axis(x - x0, h);
                    // the race steers with x alone; the free camera also moves with y
                    if self.photo.active {
                        p.sticks[1] = stick_axis(y - y0, h);
                    }
                }
                Finger::Look { x0, y0, x, y } => {
                    p.sticks[2] = stick_axis(x - x0, h);
                    p.sticks[3] = stick_axis(y - y0, h);
                }
                Finger::Button(Control::Gas) => p.triggers[1] = 32767,
                Finger::Button(Control::Brake | Control::Sink) => p.triggers[0] = 32767,
                Finger::Button(Control::Rise) => p.triggers[1] = 32767,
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
        p
    }

    fn touch_pad_changed(&mut self) {
        let p = self.touch_snapshot();
        self.gamepads.set_virtual_pad(p);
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
                        self.touch.fingers.insert(t.id, Finger::Button(c));
                        self.touch_pad_changed();
                        return;
                    }
                    if x < w * STICK_ZONE && y > h * STICK_TOP && !self.touch.fingers.values().any(|f| matches!(f, Finger::Stick { .. })) {
                        self.touch.fingers.insert(t.id, Finger::Stick { x0: x, y0: y, x, y });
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
                            if let Some(n) = self.touch_hit(x, y).filter(|n| n.pedal()) {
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
                if self.touch.fingers.remove(&t.id).is_some() {
                    self.touch_pad_changed();
                } else if self.touch.pointer == Some(t.id) {
                    self.touch.pointer = None;
                    self.touch.release_due = Some(self.touch.press_frame + 2);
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
        if driving != self.touch.driving {
            self.touch.driving = driving;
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

    /// A text field has the focus, and its keyboard was not put away.
    fn touch_text_wanted(&mut self) -> bool {
        if self.touch_modal_text() {
            return !self.touch.kb_modal_away;
        }
        self.touch.kb_modal_away = false;
        let Some(l) = self.fe.layout_preview.as_ref() else { return false };
        let Some(i) = l.focused_input() else {
            self.touch.kb_away = None;
            return false;
        };
        if self.touch.kb_away == Some(i) && l.input_clicked(i) {
            self.touch.kb_away = None;
        }
        self.touch.kb_away != Some(i)
    }

    /// A dialog with a text field is up: it has no widget of the screen's to tap, so a tap anywhere switches its keyboard.
    pub(crate) fn touch_modal_text(&self) -> bool {
        self.replay_save.up && !self.replay_save.overwrite || self.fe.dialog.as_ref().is_some_and(|(d, _)| d.up && d.field.is_some())
    }

    /// The screen's text field keeps what was typed and lets the keyboard go.
    fn touch_keyboard_away(&mut self) {
        if let Some(l) = self.fe.layout_preview.as_mut()
            && let Some(i) = l.focused_input()
        {
            l.blur_input(i);
            self.touch.kb_away = Some(i);
        }
    }

    /// The on-screen keyboard's Return: it is handled as Return first (the field commits, a dialog takes it: `window_event`), then this.
    pub(crate) fn touch_keyboard_return(&self, k: &KeyEvent) -> bool {
        self.touch.keyboard && !self.touch.in_return && k.state == ElementState::Pressed && matches!(k.logical_key, Key::Named(NamedKey::Enter))
    }

    /// After the on-screen keyboard's Return (`modal`: a dialog's field had it): the keyboard goes, whatever Return did (an untouched
    /// box has no text to commit), and the field keeps the focus.
    pub(crate) fn touch_return(&mut self, modal: bool) {
        if modal {
            self.touch.kb_modal_away = true;
        } else {
            self.touch_keyboard_away();
        }
    }

    /// The app leaves the screen. iOS stops a background app's GPU work and may end it at any time, so frames stop here, a race
    /// pauses, and an end from now on is a normal one, not a crash for the start-up guard.
    pub(crate) fn touch_suspended(&mut self) {
        self.touch.fingers.clear();
        // a finger held down as the mouse may never report its end: let go at the next frame
        if self.touch.pointer.take().is_some() {
            self.touch.release_due = Some(self.touch.frame);
        }
        self.touch_pad_changed();
        if self.touch_driving() && self.net.session.is_none() {
            self.touch.pause_due = PauseDue::Press;
        }
        crate::guard::end();
        // Android: the game's thread stops right after this (SDL blocks its pump until the resume), and the process may be ended
        // in the background: the sound stops and the pipelines built so far are kept
        #[cfg(target_os = "android")]
        {
            if let Some(a) = &self.snd.audio {
                a.set_device_paused(true);
            }
            nfs_renderer::shader_cache_save();
        }
    }

    /// The app comes back: the frames go on.
    pub(crate) fn touch_resumed(&mut self) {
        if !enabled() {
            return;
        }
        // Android destroyed the window's native surface in the background (iOS keeps its layer): the renderer drawing now (the
        // start-up movies have it while they play) makes a new one of SDL's new `ANativeWindow`
        #[cfg(target_os = "android")]
        {
            if let Some(r) = self.intro.as_mut().map(|i| &mut i.renderer).or(self.renderer.as_mut()) {
                r.recreate_surface();
            }
            if let Some(a) = &self.snd.audio {
                a.set_device_paused(false);
            }
        }
        if let Some(w) = &self.window {
            w.request_redraw();
        }
        if let Some(i) = &self.intro {
            i.window.request_redraw();
        }
    }

    /// The pad on the screen, over everything of the race's.
    pub(crate) fn touch_overlay(&mut self) {
        let photo = self.touch_photo();
        if !photo && !self.touch_driving() {
            return;
        }
        self.panel_font_ready();
        let mut spots = self.touch_spots();
        spots.push(self.touch_pause_spot());
        let (w, h, left, _) = self.touch_geometry();
        let u = h / 100.0;
        let (Some(font), Some(white)) = (self.panel.font.as_ref(), self.panel.white) else { return };
        let pen = Pen { font, white, w, h };
        let mut out = Vec::new();
        let held = |c: Control| self.touch.fingers.values().any(|f| matches!(f, Finger::Button(b) if *b == c));
        for s in &spots {
            let tint = match s.c {
                Control::Gas => [0.35, 1.0, 0.45],
                Control::Brake => [1.0, 0.35, 0.3],
                _ => [1.0, 1.0, 1.0],
            };
            let on = held(s.c);
            // an outline at rest, so the road shows through
            if on {
                disc(&pen, &mut out, s.x, s.y, s.r, [tint[0], tint[1], tint[2], 0.4]);
            }
            ring(&pen, &mut out, s.x, s.y, s.r, (s.r * 0.05).max(1.5), [tint[0], tint[1], tint[2], if on { 0.8 } else { 0.4 }]);
            let t = self.panel_str(s.en, s.ru);
            let size = (s.r * 0.42).clamp(9.0, 4.0 * u);
            let tw = pen.width(&t, size);
            pen.text(&mut out, &t, (s.x - tw / 2.0).round(), (s.y - size / 2.0).round(), size, [1.0, 1.0, 1.0, if on { 0.9 } else { 0.55 }]);
        }
        // the sticks: under the thumb, else only a small mark of where the race's is
        let reach = STICK_REACH * u;
        let mut any = false;
        for f in self.touch.fingers.values() {
            if let Finger::Stick { x0, y0, x, y } | Finger::Look { x0, y0, x, y } = *f {
                any = true;
                let ky = if photo { y.clamp(y0 - reach, y0 + reach) } else { y0 };
                ring(&pen, &mut out, x0, y0, reach, (reach * 0.03).max(1.5), [1.0, 1.0, 1.0, 0.3]);
                disc(&pen, &mut out, x.clamp(x0 - reach, x0 + reach), ky, reach * 0.3, [1.0, 1.0, 1.0, 0.35]);
            }
        }
        if !any && !photo {
            ring(&pen, &mut out, left + STICK_HOME.0 * u, h - STICK_HOME.1 * u, STICK_HOME.2 * u, 1.5, [1.0, 1.0, 1.0, 0.25]);
        }
        self.scene.sprites.extend(out);
    }
}

/// A thumb's offset from where it came down as a pad's axis: finer near the centre, a thumb on glass has no spring to feel.
fn stick_axis(d: f32, h: f32) -> i16 {
    let v = (d / (STICK_REACH * h / 100.0)).clamp(-1.0, 1.0);
    let m = ((v.abs() - STICK_DEAD) / (1.0 - STICK_DEAD)).max(0.0);
    (m.powf(1.7) * v.signum() * 32767.0) as i16
}

const SIDES: usize = 40;

fn tri(pen: &Pen, out: &mut Vec<Sprite>, a: [f32; 2], b: [f32; 2], c: [f32; 2], color: [f32; 4]) {
    let at = |p: [f32; 2]| [p[0] / pen.w, p[1] / pen.h];
    out.push(Sprite {
        texture: pen.white,
        pos: [0.0, 0.0],
        size: [0.0, 0.0],
        uv_min: [0.0, 0.0],
        uv_max: [1.0, 1.0],
        color,
        rotation: 0.0,
        pivot: [0.0, 0.0],
        tri: Some(([at(a), at(b), at(c)], [color; 3])),
        corner_colors: None,
        depth: None,
    });
}

fn on_circle(x: f32, y: f32, r: f32, i: usize) -> [f32; 2] {
    let t = i as f32 / SIDES as f32 * std::f32::consts::TAU;
    [x + r * t.cos(), y + r * t.sin()]
}

fn disc(pen: &Pen, out: &mut Vec<Sprite>, x: f32, y: f32, r: f32, color: [f32; 4]) {
    for i in 0..SIDES {
        tri(pen, out, [x, y], on_circle(x, y, r, i), on_circle(x, y, r, i + 1), color);
    }
}

fn ring(pen: &Pen, out: &mut Vec<Sprite>, x: f32, y: f32, r: f32, width: f32, color: [f32; 4]) {
    for i in 0..SIDES {
        let (a, b) = (on_circle(x, y, r, i), on_circle(x, y, r, i + 1));
        let (c, d) = (on_circle(x, y, r - width, i), on_circle(x, y, r - width, i + 1));
        tri(pen, out, a, b, c, color);
        tri(pen, out, b, d, c, color);
    }
}
