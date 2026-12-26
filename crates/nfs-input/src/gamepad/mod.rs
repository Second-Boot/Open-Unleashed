//! Joystick input via SDL3 (`sdl3-sys`, SDL built from source and linked statically; joystick /
//! gamepad / haptic subsystems only — no window, events polled from the game thread). Mapped onto the
//! same logical actions as the keyboard. `RE/notes/controls.md` §SDL3 has the move from SDL2.
//!
//! The dead zone comes from the front end's own `XAxis.Min`, as the original's does. The binding
//! builder around 0x51CC70 switches on the axis index through the jump table at 0x51D028, looks
//! `<Axis>.Min` and `<Axis>.Max` up by name (0x4B7AB0 plus a `dynamic_cast` to 0x5DD3D8) and bakes
//! them into the binding descriptor as two bytes about the centre **0x80**:
//!
//! ```text
//! 0x51CEA4  lo = max(min * dir + 0x80, 0)
//! 0x51CED1  hi = min(max * dir + 0x80, 0xFF)
//! 0x51CEFD  descriptor = ((((dev << 4 | axis) << 8 | lo) << 8 | hi) << 8) | flags
//! ```
//!
//! so on a 0…0xFF axis centred at 0x80, `min` is the **dead-zone half-width** and `max` the
//! **saturation** one — which is what the mirrored bar on `deadzone.lay` draws. The factory value
//! is **0** (0x51E546), so out of the box the original has no dead zone at all and the player sets
//! one on that screen; this port used to invent 0.12 instead.
//!
//! **And the band is a rescale, not a cut.** At race time the descriptor's `Analog` reader
//! **0x411B80** answers 0…255 from the axis's raw DirectInput value `v` (0…65535 — the image sets
//! no `DIPROP_RANGE`) and the two bytes as `L = lo·256`, `H = hi·256`:
//!
//! ```text
//! L < H:  v < L -> 0;  v > H -> 255;  else (v − L)·255 / (H − L)
//! L > H:  v > L -> 0;  v < H -> 255;  else (L − v)·255 / (L − H)
//! L = H:  0
//! ```
//!
//! and the packer 0x412E70 makes steering `(C1_RIGHT − C1_LEFT) / 4` (0x412F39…0x412F4B, `cdq /
//! and 3 / sar 2`, truncating). Steering is those two directional bindings on one axis, `dir` +1
//! and −1, so with the factory 0 / 0x80 the right half runs 0x80…0xFF and the left 0x80…0x00.
//! A pad drives the car only through its bindings (PORT-DEVIATION D44, PAD-MODERN: the port's own
//! fixed in-race pad map is gone). *(Corrected 2026-09-25: this said the original's pad bindings were `fe.txt`'s
//! commented examples only. `DEFAULTCONTROLS`' 0x51D1D0 binds a pad's X and Y axes and six of its
//! buttons, and the front end's factory runs it on the first pad at start-up —
//! `RE/notes/controls.md` §4.103a, `bindings::default_bindings`.)*

mod axis;
mod photo;
mod record;
mod rumble;

pub use photo::{photo_deadzone, PhotoPad};
pub use record::{pad_record, raw_record, PadAxisSet, PadSnapshot, RawSnapshot, BUTTON_ORDER};

use axis::unit;
use rumble::RumbleTest;

use crate::InputState;
use crate::bindings::PadRecord;
use sdl3_sys::events::*;
use sdl3_sys::gamepad::*;
use sdl3_sys::haptic::{SDL_IsJoystickHaptic, SDL_OpenHapticFromJoystick};
use sdl3_sys::hints::*;
use sdl3_sys::init::*;
use sdl3_sys::joystick::*;
use std::ffi::CStr;

/// The port's own names for a standard pad's buttons (the layout `gilrs` used to call
/// `South` … `RightThumb`; SDL's gamepad buttons map onto them in `Device::open` / [`face_buttons`]).
/// `C`, `Z` and, since PAD-MODERN, `LeftTrigger2` / `RightTrigger2` are never pressed and not in the
/// record's button mask: they only keep the numbers of the buttons after them (PORT-DEVIATION D25)
/// so a profile's `Select` … `RightThumb` bindings still read the same button. `LeftTrigger` /
/// `RightTrigger` are the **shoulder** buttons LB / RB.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Button {
    South,
    East,
    North,
    West,
    C,
    Z,
    LeftTrigger,
    RightTrigger,
    LeftTrigger2,
    RightTrigger2,
    Select,
    Start,
    Mode,
    LeftThumb,
    RightThumb,
}

/// The port's own `Gamepads` state (the SDL context lives in [`Devices`]).
pub struct Gamepads {
    /// PLATFORM GLUE: a pad on the touch screen (the application's), read as a standard pad
    virtual_pad: Option<PadSnapshot>,
    devices: Option<Devices>,
    /// the left stick's X / Y, the right stick's Y past [`MENU_STICK`] and the left / right trigger past
    /// [`MENU_TRIGGER`] at the last motion event (the front end's keys)
    stick_latch: [bool; 5],
    /// the held direction / shoulder key of the front end's pad scheme (PAD-SLIDERS)
    menu_hold: crate::MenuHold,
    rumbler: crate::ff::Rumbler,
    rumble_test: Option<RumbleTest>,
    /// ENHANCEMENT E54: the impulse-trigger rumble switch as last set (kept without devices too, for the test log)
    trigger_rumble: bool,
    /// the pads' records of the frame, reused (`poll` runs every frame)
    records_buf: Vec<PadRecord>,
    /// set by [`Gamepads::haptic_arm`]: the race's force feedback goes to the haptic device
    haptic_armed: bool,
    /// set by [`Gamepads::poll`] when a device that can rumble or has SDL haptic effects was
    /// connected; taken by [`Gamepads::take_ff_hotplug`]
    ff_hotplug: bool,
    /// set by [`Gamepads::poll`] when any device was connected; taken by [`Gamepads::take_pad_hotplug`]
    pad_hotplug: bool,
    /// the standard pad that sent the latest button or stick input (SDL instance id), for [`Gamepads::pad_kind`]
    last_pad: Option<SDL_JoystickID>,
}

/// The last SDL error, for the log.
pub(crate) fn sdl_error() -> String {
    // SAFETY: SDL_GetError returns a valid, NUL-terminated string (possibly empty)
    unsafe { CStr::from_ptr(sdl3_sys::error::SDL_GetError()) }.to_string_lossy().into_owned()
}

/// One opened SDL joystick. The handles are SDL's own and are closed on drop.
struct Device {
    /// the joystick instance id (SDL3: stable for the device's connection)
    id: SDL_JoystickID,
    joy: *mut SDL_Joystick,
    /// the gamepad view of the same device, opened only for a **standard pad** (see
    /// [`Devices::open`]); null for wheels, sticks, pedals and anything SDL has no gamepad
    /// mapping for, which are read raw
    pad: *mut SDL_Gamepad,
    /// SDL's gamepad buttons for the port's `South`, `East`, `North`, `West` ([`face_buttons`])
    face: [SDL_GamepadButton; 4],
    /// the pad's kind for the menu icons (PORT-DEVIATION D64), [`PadKind::Xbox`] for a raw device
    kind: PadKind,
    /// the force-feedback device of a non-pad joystick SDL can drive ([`crate::ff::HapticWheel`])
    haptic: Option<crate::ff::HapticWheel>,
    name: String,
    /// PLATFORM GLUE (Android TV): a device with fewer than two axes and no hat (the TV's remote, its IR receiver, the virtual remote and
    /// search devices, which Android lists as pads); kept behind every other device, see [`Devices::open`]
    trailing: bool,
}

impl Drop for Device {
    fn drop(&mut self) {
        self.haptic = None;
        // SAFETY: both handles were opened by `Devices::open` and are closed once, here
        unsafe {
            if !self.pad.is_null() {
                SDL_CloseGamepad(self.pad);
            }
            SDL_CloseJoystick(self.joy);
        }
    }
}

/// The SDL joystick / gamepad (and, if it starts, haptic) subsystems — the window's video subsystem is
/// `nfs-window`'s — and the devices they have opened, in connection order. Everything runs on the thread
/// that created it (the game's main thread).
pub struct Devices {
    list: Vec<Device>,
    haptic: bool,
}

const SUBSYSTEMS: SDL_InitFlags = SDL_InitFlags(SDL_INIT_JOYSTICK.0 | SDL_INIT_GAMEPAD.0);

impl Devices {
    fn new() -> Result<Self, String> {
        // SAFETY: plain SDL calls with valid NUL-terminated strings, on the thread that owns SDL
        unsafe {
            // a game in the background still reads its pad; no signal handlers of SDL's own
            SDL_SetHint(SDL_HINT_JOYSTICK_ALLOW_BACKGROUND_EVENTS, c"1".as_ptr());
            SDL_SetHint(SDL_HINT_NO_SIGNAL_HANDLERS, c"1".as_ptr());
            // macOS: SDL's own HID drivers (HIDAPI) take the Xbox / PlayStation / Switch pads they
            // know, the GameController framework (SDL's MFi driver) the rest, the IOKit joystick
            // driver wheels and pedals. PAD-FF (2026-10-27): with HIDAPI off every pad went through
            // the MFi driver, whose rumble is CoreHaptics (four `CHHapticEngine`s, two
            // `sendParameters` a call) — late and smeared on an Xbox pad, where HIDAPI
            // writes the pad's own rumble report at once.
            if !SDL_Init(SUBSYSTEMS) {
                return Err(sdl_error());
            }
            let haptic = SDL_InitSubSystem(SDL_INIT_HAPTIC);
            if !haptic {
                tracing::warn!(error = %sdl_error(), "SDL haptic subsystem unavailable (no wheel force feedback)");
            }
            let mut d = Self { list: Vec::new(), haptic };
            let mut n = 0;
            let ids = SDL_GetJoysticks(&mut n);
            if !ids.is_null() {
                for i in 0..n.max(0) as usize {
                    d.open(*ids.add(i));
                }
                sdl3_sys::stdinc::SDL_free(ids.cast());
            }
            let v = sdl3_sys::version::SDL_GetVersion();
            tracing::info!(sdl = format!("{}.{}.{}", v / 1_000_000, v / 1000 % 1000, v % 1000).as_str(), joysticks = d.list.len(), haptic, "SDL joystick layer started");
            Ok(d)
        }
    }

    /// Open the joystick with SDL instance id `id`. A device is read through the gamepad mapping
    /// only when SDL classes it as a **gamepad** (`SDL_JOYSTICK_TYPE_GAMEPAD`, SDL2's
    /// `GAMECONTROLLER`) and has a mapping (`SDL_IsGamepad`); a wheel, flight stick, throttle or
    /// pedal set — even one the controller database knows — is read raw, so every axis and slider
    /// stays visible (`RE/notes/controls.md`, PA-SDL). A non-pad device SDL can drive force feedback
    /// on gets its haptic device opened too.
    fn open(&mut self, id: SDL_JoystickID) {
        if self.list.iter().any(|d| d.id == id) {
            return;
        }
        // SAFETY: `id` comes from SDL (the device list or an added event); every handle is checked
        unsafe {
            let joy = SDL_OpenJoystick(id);
            if joy.is_null() {
                tracing::warn!(error = %sdl_error(), "joystick not opened");
                return;
            }
            let ty = SDL_GetJoystickType(joy);
            let standard = ty == SDL_JOYSTICK_TYPE_GAMEPAD && SDL_IsGamepad(id);
            let pad = if standard { SDL_OpenGamepad(id) } else { std::ptr::null_mut() };
            let face = if pad.is_null() {
                DEFAULT_FACE
            } else {
                face_buttons([SDL_GAMEPAD_BUTTON_SOUTH, SDL_GAMEPAD_BUTTON_EAST, SDL_GAMEPAD_BUTTON_WEST, SDL_GAMEPAD_BUTTON_NORTH].map(|b| SDL_GetGamepadButtonLabel(pad, b)))
            };
            let kind = if pad.is_null() { PadKind::Xbox } else { pad_kind_of(SDL_GetGamepadType(pad), SDL_GetGamepadButtonLabel(pad, SDL_GAMEPAD_BUTTON_SOUTH)) };
            let name = {
                let p = SDL_GetJoystickName(joy);
                if p.is_null() { String::new() } else { CStr::from_ptr(p).to_string_lossy().into_owned() }
            };
            let haptic = if pad.is_null() && self.haptic && SDL_IsJoystickHaptic(joy) {
                let h = SDL_OpenHapticFromJoystick(joy);
                if h.is_null() {
                    tracing::warn!(name = name.as_str(), error = %sdl_error(), "haptic device not opened");
                    None
                } else {
                    let w = crate::ff::HapticWheel::new(h, ty == SDL_JOYSTICK_TYPE_WHEEL);
                    (w.features & crate::ff::FEAT_ANY != 0).then_some(w)
                }
            } else {
                None
            };
            let count = |n: i32| n.max(0);
            let path = SDL_GetJoystickPath(joy);
            let path = if path.is_null() { String::new() } else { std::ffi::CStr::from_ptr(path).to_string_lossy().into_owned() };
            tracing::info!(
                name = name.as_str(),
                path = path.as_str(),
                axes = count(SDL_GetNumJoystickAxes(joy)),
                hats = count(SDL_GetNumJoystickHats(joy)),
                buttons = count(SDL_GetNumJoystickButtons(joy)),
                mapped_pad = !pad.is_null(),
                haptic = haptic.as_ref().map_or(0, |h| h.features),
                wheel = ty == SDL_JOYSTICK_TYPE_WHEEL,
                "joystick connected"
            );
            // PLATFORM GLUE (Android TV): the TV lists its remote and its system input devices as pads, ahead of a real one,
            // and the race's bindings name a device by its place in this list (the first pad's at the defaults): such a
            // device (fewer than two axes, no hat: the Xiaomi remote's consumer-control device reports one axis) goes behind the others, so a real pad plugged in later is still the first; the
            // remote stays a device (its keys still move through the menus)
            let trailing = cfg!(target_os = "android") && SDL_GetNumJoystickAxes(joy) < 2 && SDL_GetNumJoystickHats(joy) <= 0;
            let at = self.list.iter().position(|d| d.trailing).filter(|_| !trailing).unwrap_or(self.list.len());
            self.list.insert(at, Device { id, joy, pad, face, kind, haptic, name, trailing });
        }
    }

    /// The record index (`records` order) of the standard pad with SDL instance id `which`.
    fn pad_index(&self, which: SDL_JoystickID) -> Option<usize> {
        self.list.iter().position(|x| x.id == which && !x.pad.is_null())
    }

    fn pad_index_of(&self, which: SDL_JoystickID) -> Option<usize> {
        self.pad_index(which)
    }

    /// The name of the first open device that can rumble.
    pub(crate) fn rumble_device_name(&self) -> Option<&str> {
        self.list.iter().find(|d| d.can_rumble()).map(|d| d.name.as_str())
    }

    /// `SDL_RumbleGamepad` (`SDL_RumbleJoystick` on a raw device) on the first device that can:
    /// `low` / `high` are the strong / weak motors, 0…65535, for `ms`.
    pub(crate) fn rumble(&mut self, low: u16, high: u16, ms: u32) -> bool {
        match self.list.iter().find(|d| d.can_rumble()) {
            // SAFETY: the handles are open for as long as the device is in the list
            Some(d) if !d.pad.is_null() => unsafe { SDL_RumbleGamepad(d.pad, low, high, ms) },
            Some(d) => unsafe { SDL_RumbleJoystick(d.joy, low, high, ms) },
            None => false,
        }
    }

    /// `SDL_RumbleGamepadTriggers` on the first pad that can rumble and has impulse triggers
    /// (`SDL_PROP_GAMEPAD_CAP_TRIGGER_RUMBLE_BOOLEAN`); false (quietly) when there is none or SDL refuses.
    pub(crate) fn rumble_triggers(&mut self, left: u16, right: u16, ms: u32) -> bool {
        match self.list.iter().find(|d| d.can_rumble() && d.can_rumble_triggers()) {
            // SAFETY: the handle is open for as long as the device is in the list
            Some(d) => unsafe { SDL_RumbleGamepadTriggers(d.pad, left, right, ms) },
            None => false,
        }
    }

    /// The first device with an SDL haptic device (a wheel, …).
    fn haptic_device(&mut self) -> Option<(&str, &mut crate::ff::HapticWheel)> {
        self.list.iter_mut().find_map(|d| d.haptic.as_mut().map(|h| (d.name.as_str(), h)))
    }
}

impl Drop for Devices {
    fn drop(&mut self) {
        self.list.clear();
        // SAFETY: balances the `SDL_Init` / `SDL_InitSubSystem` of `Devices::new`
        unsafe {
            if self.haptic {
                SDL_QuitSubSystem(SDL_INIT_HAPTIC);
            }
            SDL_QuitSubSystem(SUBSYSTEMS);
        }
    }
}

impl Device {
    /// `SDL_PROP_GAMEPAD_CAP_TRIGGER_RUMBLE_BOOLEAN` (Xbox One / Series impulse triggers); false for a raw joystick.
    fn can_rumble_triggers(&self) -> bool {
        if self.pad.is_null() {
            return false;
        }
        // SAFETY: the gamepad is open; the property name is SDL's own constant
        unsafe { sdl3_sys::properties::SDL_GetBooleanProperty(SDL_GetGamepadProperties(self.pad), SDL_PROP_GAMEPAD_CAP_TRIGGER_RUMBLE_BOOLEAN, false) }
    }

    /// `SDL_PROP_JOYSTICK_CAP_RUMBLE_BOOLEAN` (SDL2's `SDL_JoystickHasRumble`).
    fn can_rumble(&self) -> bool {
        // SAFETY: the joystick is open; the property name is SDL's own constant
        unsafe { sdl3_sys::properties::SDL_GetBooleanProperty(SDL_GetJoystickProperties(self.joy), SDL_PROP_JOYSTICK_CAP_RUMBLE_BOOLEAN, false) }
    }
}

/// SDL3's buttons for the port's `South`, `East`, `North`, `West` on a pad that reports no labels
/// (or one whose labels match the positions — Xbox, PlayStation): the positions.
const DEFAULT_FACE: [SDL_GamepadButton; 4] = [SDL_GAMEPAD_BUTTON_SOUTH, SDL_GAMEPAD_BUTTON_EAST, SDL_GAMEPAD_BUTTON_NORTH, SDL_GAMEPAD_BUTTON_WEST];

/// The SDL3 face buttons that are the port's `South`, `East`, `North`, `West` (`BUTTON_ORDER` 0…3),
/// from the labels SDL reports for the south, east, west and north positions.
///
/// The port's numbering came from SDL2's game-controller names `A B Y X`, and SDL2 (2.26, the
/// bundled one until SDL3) named a Nintendo layout's buttons **by their labels**
/// (`SDL_GAMECONTROLLER_USE_BUTTON_LABELS`, on by default: `A` was the right-hand button labelled
/// A). SDL3's buttons are positional (`SOUTH` is the bottom one whatever it reads), so each of `A B
/// Y X` is looked up by its label to keep a Switch-style pad's bindings and the front end's A / B
/// where they were; PlayStation's ✕ ○ △ □ are `A B Y X`; a pad without labels keeps the positions.
pub fn face_buttons(labels: [SDL_GamepadButtonLabel; 4]) -> [SDL_GamepadButton; 4] {
    use SDL_GamepadButtonLabel as L;
    let positions = [SDL_GAMEPAD_BUTTON_SOUTH, SDL_GAMEPAD_BUTTON_EAST, SDL_GAMEPAD_BUTTON_WEST, SDL_GAMEPAD_BUTTON_NORTH];
    let wanted = [[L::A, L::CROSS], [L::B, L::CIRCLE], [L::Y, L::TRIANGLE], [L::X, L::SQUARE]];
    let mut out = DEFAULT_FACE;
    for (slot, w) in wanted.iter().enumerate() {
        if let Some(n) = labels.iter().position(|l| w.contains(l)) {
            out[slot] = positions[n];
        }
    }
    // a partial or odd label set that would bind one SDL button twice keeps the positions
    if (0..4).any(|i| (i + 1..4).any(|j| out[i] == out[j])) { DEFAULT_FACE } else { out }
}
/// `Analog`'s reader **0x411B80**: raw axis `v` (0…65535) against the descriptor's `lo`/`hi`
/// bytes, 0…255. Integer arithmetic as the original's (`idiv`, truncating).
pub fn analog_read(v: i32, lo: i32, hi: i32) -> i32 {
    let (l, h) = (lo << 8, hi << 8);
    if l < h {
        if v < l {
            0
        } else if v > h {
            255
        } else {
            (v - l) * 255 / (h - l)
        }
    } else if l > h {
        if v > l {
            0
        } else if v < h {
            255
        } else {
            (l - v) * 255 / (l - h)
        }
    } else {
        0
    }
}

/// One directional binding's two bytes, as 0x51CEA1…0x51CEDE bake them: `min·dir + 0x80` floored
/// at 0, `max·dir + 0x80` capped at 0xFF.
pub fn axis_band(min: i32, max: i32, dir: i32) -> (i32, i32) {
    ((min * dir + 0x80).max(0), (max * dir + 0x80).min(0xFF))
}

/// The packet's steering from a stick at `x` (−1…1): the raw value DirectInput would report,
/// read once for `C1_RIGHT` (`dir` +1) and once for `C1_LEFT` (−1), then `(right − left) / 4`
/// (0x412F39). −63…63, the packet byte.
pub fn stick_steer(x: f32, min: i32, max: i32) -> i32 {
    let v = (((x.clamp(-1.0, 1.0) + 1.0) * 0.5) * 65535.0).round() as i32;
    let (rl, rh) = axis_band(min, max, 1);
    let (ll, lh) = axis_band(min, max, -1);
    (analog_read(v, rl, rh) - analog_read(v, ll, lh)) / 4
}

impl Gamepads {
    pub fn new() -> Self {
        let devices = match Devices::new() {
            Ok(d) => Some(d),
            Err(e) => {
                tracing::warn!(error = %e, "joystick support unavailable");
                None
            }
        };
        Self::with_devices(devices)
    }

    /// The pads' state over `devices` (`None`: no device layer), nothing latched, armed or queued yet.
    fn with_devices(devices: Option<Devices>) -> Self {
        Self { devices, stick_latch: [false; 5], menu_hold: Default::default(), rumbler: Default::default(), rumble_test: None, trigger_rumble: false, records_buf: Vec::new(), haptic_armed: false, ff_hotplug: false, pad_hotplug: false, virtual_pad: None, last_pad: None }
    }

    /// TOOLING (the server's headless re-simulation): no device layer at all, as on a machine where SDL's joystick support is
    /// unavailable ([`Self::new`] after a failure) - nothing is opened, no thread started.
    pub fn none() -> Self {
        Self::with_devices(None)
    }

    /// PLATFORM GLUE: the application's event loop pumps SDL and hands the pads' events over ([`Self::feed`]) from now
    /// on; [`Self::poll`] then never pumps SDL itself, which would take the window's events. Call once on the main thread.
    pub fn events_from_loop(&mut self) {
        crate::sdl_queue::set_fed();
    }

    /// One SDL event that is not the window's, from the application's loop (in SDL's order), for the next [`Self::poll`].
    pub fn feed(&mut self, ev: &SDL_Event) {
        if self.devices.is_some() {
            crate::sdl_queue::push(*ev);
        }
    }

    /// Whether a device that can rumble or has SDL haptic effects was connected since the last call
    /// (PAD-HANG): the race arms force feedback once, at its start (0x4121B0), so a pad that
    /// arrives later — a Bluetooth pad whose GameController discovery ends after the arm, one the
    /// player switches on mid-race — would otherwise never rumble.
    pub fn take_ff_hotplug(&mut self) -> bool {
        std::mem::take(&mut self.ff_hotplug)
    }

    /// Whether a device was connected since the last call (PORT-DEVIATION D44 item 9: the caller
    /// gives untouched keyboard rows the pad's layout).
    pub fn take_pad_hotplug(&mut self) -> bool {
        std::mem::take(&mut self.pad_hotplug)
    }

    /// PORT-DEVIATION D64 (pad button icons): the kind of the standard pad the menus should show icons
    /// for — the one that sent the latest input, else the first connected standard pad; `None` with no
    /// standard pad (raw devices — wheels, sticks — get no icons).
    pub fn pad_kind(&self) -> Option<PadKind> {
        let d = self.devices.as_ref()?;
        self.last_pad
            .and_then(|id| d.pad_index_of(id))
            .or_else(|| d.list.iter().position(|x| !x.pad.is_null()))
            .map(|i| d.list[i].kind)
    }

    /// The first standard pad's state in SDL's units (sticks, triggers, d-pad, the port's 15
    /// buttons), `None` without one — for code that reads a pad directly rather than through the
    /// bindings.
    pub fn pad_snapshot(&self) -> Option<PadSnapshot> {
        let real = self.devices.as_ref().and_then(|d| d.list.iter().find_map(Device::snapshot));
        let Some(v) = self.virtual_pad else { return real };
        // the touch screen's pad beside a real one: either's controls press, as in `records_into`
        let mut p = real.unwrap_or_default();
        for (a, b) in p.sticks.iter_mut().zip(v.sticks) {
            if b != 0 {
                *a = b;
            }
        }
        for (a, b) in p.triggers.iter_mut().zip(v.triggers) {
            *a = (*a).max(b);
        }
        for (a, b) in p.dpad.iter_mut().zip(v.dpad) {
            *a |= b;
        }
        for (a, b) in p.buttons.iter_mut().zip(v.buttons) {
            *a |= b;
        }
        Some(p)
    }

    /// Drain SDL's events, open / drop hot-plugged devices, queue the front end's pad keys
    /// ([`crate::MenuNav`]) and hand every device's record to the bindings (`InputState::set_pads`).
    /// Call once per frame (on the game thread: the pump belongs to the thread that initialised SDL).
    ///
    /// PORT-DEVIATION D44 (PAD-MODERN): in a race a pad works **only through its bindings**, as the
    /// original's packer 0x412E70 reads a pad (`Analog` 0x411B80, `Button` 0x411A50, `Pov`
    /// 0x411AC0). The port's own fixed pad map (A throttle, B brake, the triggers as gas / brake,
    /// the left stick steering for a control no binding read) is gone; only the front end's
    /// navigation keys stay the port's own (PORT-DEVIATION D10).
    pub fn poll(&mut self, input: &mut InputState) {
        if self.devices.is_none() && self.virtual_pad.is_some() {
            let mut records = std::mem::take(&mut self.records_buf);
            self.records_into(&mut records);
            input.set_pads(&records);
            self.records_buf = records;
        }
        let Some(d) = self.devices.as_mut() else { return };
        // the application's loop pumps SDL and parks the pads' events (`feed`); a program without it (the tools, the
        // tests) pumps here
        if !crate::sdl_queue::fed() {
            crate::sdl_queue::pump();
        }
        let next_event = crate::sdl_queue::next;
        // SAFETY (below): each arm reads the union member its type names
        while let Some(ev) = next_event() {
            let ty = SDL_EventType(unsafe { ev.r#type });
            if ty == SDL_EVENT_JOYSTICK_ADDED {
                let which = unsafe { ev.jdevice.which };
                d.open(which);
                self.pad_hotplug = true;
                // a force-feedback device arriving (a Bluetooth pad's MFi discovery finishes after
                // the race has armed, or the player connects one mid-race): the caller re-arms
                if d.list.iter().any(|x| x.id == which && (x.haptic.is_some() || x.can_rumble())) {
                    self.ff_hotplug = true;
                }
            } else if ty == SDL_EVENT_JOYSTICK_REMOVED {
                let which = unsafe { ev.jdevice.which };
                if let Some(i) = d.list.iter().position(|x| x.id == which) {
                    tracing::info!(name = d.list[i].name.as_str(), "joystick disconnected");
                    d.list.remove(i);
                }
                if self.last_pad == Some(which) {
                    self.last_pad = None;
                }
            } else if ty == SDL_EVENT_GAMEPAD_BUTTON_DOWN {
                // the front end's pad keys (D10): a standard pad's d-pad, A and B, and the left
                // stick past 0.6 of its travel (latched, one key per push)
                let b = unsafe { ev.gbutton };
                if d.pad_index(b.which).is_some() {
                    self.last_pad = Some(b.which);
                }
                if let Some(i) = d.pad_index(b.which)
                    && let Some(k) = menu_button(SDL_GamepadButton(i32::from(b.button)), &d.list[i].face)
                {
                    input.pad_menu.push(k);
                    self.menu_hold.press(k, std::time::Instant::now());
                }
            } else if ty == SDL_EVENT_GAMEPAD_BUTTON_UP {
                let b = unsafe { ev.gbutton };
                if let Some(i) = d.pad_index(b.which)
                    && let Some(k) = menu_button(SDL_GamepadButton(i32::from(b.button)), &d.list[i].face)
                {
                    self.menu_hold.release(k);
                }
            } else if ty == SDL_EVENT_GAMEPAD_AXIS_MOTION {
                let a = unsafe { ev.gaxis };
                if d.pad_index(a.which).is_none() {
                    continue;
                }
                let axis = SDL_GamepadAxis(i32::from(a.axis));
                // ISS8-LISTPAGE (D54): the right stick's Y is the lists' fast scroll, the triggers their page up / down
                // (a trigger runs 0…1, so its "negative" key never comes)
                let (i, neg, pos, past) = if axis == SDL_GAMEPAD_AXIS_LEFTX {
                    (0, crate::MenuNav::Left, crate::MenuNav::Right, MENU_STICK)
                } else if axis == SDL_GAMEPAD_AXIS_LEFTY {
                    (1, crate::MenuNav::Up, crate::MenuNav::Down, MENU_STICK)
                } else if axis == SDL_GAMEPAD_AXIS_RIGHTY {
                    (2, crate::MenuNav::ScrollUp, crate::MenuNav::ScrollDown, MENU_STICK)
                } else if axis == SDL_GAMEPAD_AXIS_LEFT_TRIGGER {
                    (3, crate::MenuNav::PageUp, crate::MenuNav::PageUp, MENU_TRIGGER)
                } else if axis == SDL_GAMEPAD_AXIS_RIGHT_TRIGGER {
                    (4, crate::MenuNav::PageDown, crate::MenuNav::PageDown, MENU_TRIGGER)
                } else {
                    continue;
                };
                let v = unit(a.value);
                let now = v.abs() > past;
                if now {
                    self.last_pad = Some(a.which);
                }
                if now && !self.stick_latch[i] {
                    let k = if v < 0.0 { neg } else { pos };
                    input.pad_menu.push(k);
                    self.menu_hold.press(k, std::time::Instant::now());
                } else if !now && self.stick_latch[i] {
                    self.menu_hold.release(neg);
                    self.menu_hold.release(pos);
                }
                self.stick_latch[i] = now;
            }
        }
        input.pad_menu_repeat.extend(self.menu_hold.due(std::time::Instant::now()));
        // a sustained rumble change held back by the rate limit goes out once its interval is over
        self.rumbler.flush(d);
        let mut records = std::mem::take(&mut self.records_buf);
        self.records_into(&mut records);
        input.set_pads(&records);
        self.records_buf = records;
    }
}

/// PORT-DEVIATION D64: which icon set a pad's menu icons take.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default)]
pub enum PadKind {
    /// letters A B X Y; Start, View, LB, RB (Xbox pads, and the standard pads SDL has no brand for)
    #[default]
    Xbox,
    /// cross, circle, square, triangle; Options, Share, L1, R1 (PS3 / PS4 / PS5)
    PlayStation,
    /// letters by the labels SDL reports; + and − , L, R (Switch Pro, Joy-Cons, GameCube)
    Nintendo,
}

impl PadKind {
    /// The kind named by `NFS_PAD_KIND` (TEST GLUE): `xbox`, `ps`, `nintendo`.
    pub fn from_name(s: &str) -> Option<Self> {
        match s.trim().to_ascii_lowercase().as_str() {
            "xbox" => Some(Self::Xbox),
            "ps" | "playstation" => Some(Self::PlayStation),
            "nintendo" | "switch" => Some(Self::Nintendo),
            _ => None,
        }
    }
}

/// PORT-DEVIATION D64: a pad's icon set from SDL's gamepad type, with the label of the south button as
/// the second opinion for a pad SDL has no type for (cross / circle labels = PlayStation).
pub fn pad_kind_of(ty: SDL_GamepadType, south: SDL_GamepadButtonLabel) -> PadKind {
    if ty == SDL_GAMEPAD_TYPE_PS3 || ty == SDL_GAMEPAD_TYPE_PS4 || ty == SDL_GAMEPAD_TYPE_PS5 {
        PadKind::PlayStation
    } else if ty == SDL_GAMEPAD_TYPE_NINTENDO_SWITCH_PRO
        || ty == SDL_GAMEPAD_TYPE_NINTENDO_SWITCH_JOYCON_LEFT
        || ty == SDL_GAMEPAD_TYPE_NINTENDO_SWITCH_JOYCON_RIGHT
        || ty == SDL_GAMEPAD_TYPE_NINTENDO_SWITCH_JOYCON_PAIR
        || ty == SDL_GAMEPAD_TYPE_GAMECUBE
    {
        PadKind::Nintendo
    } else if ty == SDL_GAMEPAD_TYPE_XBOX360 || ty == SDL_GAMEPAD_TYPE_XBOXONE {
        PadKind::Xbox
    } else if south == SDL_GAMEPAD_BUTTON_LABEL_CROSS {
        PadKind::PlayStation
    } else {
        PadKind::Xbox
    }
}

/// The left stick's travel past which the front end takes a direction key (D10); the right stick's scroll too (D54).
const MENU_STICK: f32 = 0.6;
/// A trigger's travel past which the front end takes a page key (ISS8-LISTPAGE, D54).
const MENU_TRIGGER: f32 = 0.5;

/// A standard pad's button as a front-end key (PORT-DEVIATION D10; the original's front end reads
/// no pad, `RE/notes/controls.md` §4.169.5): the d-pad moves, A (the port's `South`) selects, B
/// (`East`) goes back. `face` is the pad's [`face_buttons`].
pub fn menu_button(b: SDL_GamepadButton, face: &[SDL_GamepadButton; 4]) -> Option<crate::MenuNav> {
    use crate::MenuNav::*;
    Some(if b == SDL_GAMEPAD_BUTTON_DPAD_UP {
        Up
    } else if b == SDL_GAMEPAD_BUTTON_DPAD_DOWN {
        Down
    } else if b == SDL_GAMEPAD_BUTTON_DPAD_LEFT {
        Left
    } else if b == SDL_GAMEPAD_BUTTON_DPAD_RIGHT {
        Right
    } else if b == face[0] {
        Select
    } else if b == face[1] {
        Back
    } else if b == face[2] {
        Alt
    } else if b == face[3] {
        Aux
    } else if b == SDL_GAMEPAD_BUTTON_START {
        // PORT-DEVIATION D54 (the front end's pad scheme): Start races, View exits, the shoulders turn the tabs
        Start
    } else if b == SDL_GAMEPAD_BUTTON_BACK {
        View
    } else if b == SDL_GAMEPAD_BUTTON_LEFT_SHOULDER {
        Prev
    } else if b == SDL_GAMEPAD_BUTTON_RIGHT_SHOULDER {
        Next
    } else {
        return None;
    })
}

impl Default for Gamepads {
    fn default() -> Self {
        Self::new()
    }
}

impl Device {
    /// A standard pad's state, `None` for a raw device.
    fn snapshot(&self) -> Option<PadSnapshot> {
        if self.pad.is_null() {
            return None;
        }
        let c = self.pad;
        // SAFETY: the gamepad is open for as long as the device is in the list
        let axis = |a: SDL_GamepadAxis| unsafe { SDL_GetGamepadAxis(c, a) };
        let button = |b: SDL_GamepadButton| unsafe { SDL_GetGamepadButton(c, b) };
        let mut p = PadSnapshot {
            sticks: [SDL_GAMEPAD_AXIS_LEFTX, SDL_GAMEPAD_AXIS_LEFTY, SDL_GAMEPAD_AXIS_RIGHTX, SDL_GAMEPAD_AXIS_RIGHTY].map(axis),
            // SDL3: 0…32767, as SDL2's
            triggers: [SDL_GAMEPAD_AXIS_LEFT_TRIGGER, SDL_GAMEPAD_AXIS_RIGHT_TRIGGER].map(axis),
            dpad: [SDL_GAMEPAD_BUTTON_DPAD_UP, SDL_GAMEPAD_BUTTON_DPAD_RIGHT, SDL_GAMEPAD_BUTTON_DPAD_DOWN, SDL_GAMEPAD_BUTTON_DPAD_LEFT].map(button),
            buttons: [false; 15],
        };
        for (n, b) in BUTTON_ORDER.iter().enumerate() {
            if let Some(sdl) = sdl_button(*b, &self.face) {
                p.buttons[n] = button(sdl);
            }
        }
        Some(p)
    }

    fn record(&self) -> PadRecord {
        if let Some(p) = self.snapshot() {
            return pad_record(&p);
        }
        let j = self.joy;
        // SAFETY: the joystick is open for as long as the device is in the list
        let snap = unsafe {
            RawSnapshot {
                axes: (0..SDL_GetNumJoystickAxes(j).max(0)).map(|i| SDL_GetJoystickAxis(j, i)).collect(),
                // SDL's hat bits are SDL2's: up 1 | right 2 | down 4 | left 8
                hats: (0..SDL_GetNumJoystickHats(j).max(0)).map(|i| SDL_GetJoystickHat(j, i)).collect(),
                buttons: (0..SDL_GetNumJoystickButtons(j).max(0)).map(|i| SDL_GetJoystickButton(j, i)).collect(),
            }
        };
        raw_record(&snap)
    }
}

/// The SDL3 gamepad button that is the port's button `b` on a pad whose face buttons are `face`
/// ([`face_buttons`]); `None` for the slots a standard pad has not (`C`, `Z`, the trigger slots).
/// The rest are SDL2's game-controller names, one for one: LB / RB `LEFT_SHOULDER` /
/// `RIGHT_SHOULDER`, `BACK`, `START`, `GUIDE`, `LEFT_STICK`, `RIGHT_STICK`.
pub fn sdl_button(b: Button, face: &[SDL_GamepadButton; 4]) -> Option<SDL_GamepadButton> {
    Some(match b {
        Button::South => face[0],
        Button::East => face[1],
        Button::North => face[2],
        Button::West => face[3],
        Button::LeftTrigger => SDL_GAMEPAD_BUTTON_LEFT_SHOULDER,
        Button::RightTrigger => SDL_GAMEPAD_BUTTON_RIGHT_SHOULDER,
        Button::Select => SDL_GAMEPAD_BUTTON_BACK,
        Button::Start => SDL_GAMEPAD_BUTTON_START,
        Button::Mode => SDL_GAMEPAD_BUTTON_GUIDE,
        Button::LeftThumb => SDL_GAMEPAD_BUTTON_LEFT_STICK,
        Button::RightThumb => SDL_GAMEPAD_BUTTON_RIGHT_STICK,
        Button::C | Button::Z | Button::LeftTrigger2 | Button::RightTrigger2 => return None,
    })
}

impl Gamepads {
    /// Every input device the layer enumerates, with the flag that says whether it is a **pad**.
    ///
    /// The original builds `Controller.AllControllers` and `Controller.AllPads` at 0x511809 from
    /// exactly this: `0x51F050()` — `0x532E10(0, 1)`, the count at `[0x69CB0C]` — then for each
    /// index `0x51F0C0(i)` to skip a device, `0x51F060(i)` for its name (the descriptor
    /// `0x532E10(i, 2)` returns, name at **+0x14**) and `0x51F080(i)` to decide whether the name
    /// also goes on the pads' list. `RE/notes/controls.md` §4.103.
    ///
    /// That enumeration is DirectInput's, and it carries the keyboard too; SDL's joystick list has
    /// only game devices (pads, wheels, sticks, pedals), so here every device is a pad and the two
    /// lists come out the same.
    pub fn devices(&self) -> Vec<(String, bool)> {
        let mut v: Vec<(String, bool)> = self.devices.as_ref().map_or_else(Vec::new, |d| d.list.iter().map(|x| (x.name.clone(), true)).collect());
        // it folds into a real standard pad when there is one (`records_into`)
        if self.virtual_pad.is_some() && !self.real_pad() {
            v.push(("Touch screen".to_string(), true));
        }
        v
    }

    /// Every device's reading as the original's device record (`bindings::PadRecord`): see
    /// [`pad_record`] (standard pads) and [`raw_record`] (everything else). DirectInput numbers a
    /// device's buttons in its own HID order; a standard pad's numbering is `BUTTON_ORDER`, a raw
    /// device's is SDL's button index (PORT-DEVIATION D25). The capture and the reader use the same
    /// order, so what is bound is what is read.
    pub fn records(&self) -> Vec<PadRecord> {
        let mut out = Vec::new();
        self.records_into(&mut out);
        out
    }

    /// [`records`](Self::records) into `out`, which is cleared first (the per-frame path reuses one
    /// buffer).
    pub fn records_into(&self, out: &mut Vec<PadRecord>) {
        out.clear();
        if let Some(d) = self.devices.as_ref() {
            out.extend(d.list.iter().map(Device::record));
        }
        let Some(v) = self.virtual_pad.as_ref() else { return };
        let touch = pad_record(v);
        // a real pad beside it: one pad to the bindings, either's controls press
        match out.iter_mut().find(|r| r.standard) {
            Some(r) => {
                for (slot, on) in [(0, v.sticks[0] != 0), (1, v.sticks[1] != 0), (2, v.triggers[0] != 0), (3, v.sticks[2] != 0), (4, v.sticks[3] != 0), (5, v.triggers[1] != 0)] {
                    if on {
                        r.axes[slot] = touch.axes[slot];
                    }
                }
                for (b, t) in r.buttons.iter_mut().zip(touch.buttons) {
                    *b |= t;
                }
            }
            None => out.push(touch),
        }
    }

    /// PLATFORM GLUE: a real standard pad is connected, and the touch screen's has no need to show. Standard pads only: iOS can list
    /// the phone's own accelerometer as a joystick.
    pub fn real_pad(&self) -> bool {
        self.devices.as_ref().is_some_and(|d| d.list.iter().any(|x| x.record().standard))
    }

    /// PLATFORM GLUE: what the pad on the touch screen presses now. Its first call connects it, as a pad's hot plug does.
    pub fn set_virtual_pad(&mut self, pad: PadSnapshot) {
        if self.virtual_pad.is_none() {
            self.pad_hotplug = true;
        }
        self.virtual_pad = Some(pad);
    }

    /// The connected devices' axis sets, in connection order — what `NFS5.DEADZONE` draws from.
    /// `[rec+4+4n]` is the **device's** own reading, not the accessor's: the image sets no
    /// `DIPROP_RANGE` (0x56FD70's only `SetProperty` is `DIPROP_BUFFERSIZE`), so an absolute axis
    /// keeps DirectInput's default 0…65535 with the centre at 32767, the range `NFS5.DEADZONE`'s
    /// marker divides by 65536 (0x51B819). `DEFAULTCONTROLS` puts `Accel` on Y **−1** and `Brake` on
    /// Y **+1** (0x51D60A…0x51D6EB), which is stick forward to accelerate only with a Y that grows
    /// downward — SDL's does, as DirectInput's.
    pub fn axis_sets(&self) -> Vec<PadAxisSet> {
        let Some(d) = self.devices.as_ref() else { return Vec::new() };
        d.list
            .iter()
            .map(|x| {
                let r = x.record();
                PadAxisSet { mask: r.mask, values: r.axes.map(|v| v.clamp(0, 0xFFFF)) }
            })
            .collect()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// 0x411B80 over the factory band (0 / 0x80): centred reads nothing, either end reads full
    /// lock, and the two halves are the original's slightly different spans (0x80…0xFF right,
    /// 0x80…0x00 left).
    #[test]
    fn the_hat_table_is_the_original_match() {
        for bits in 0..16usize {
            let (u, rt, d, l) = (bits & 1 != 0, bits & 2 != 0, bits & 4 != 0, bits & 8 != 0);
            let old = match (u, rt, d, l) {
                (true, false, false, false) => 0,
                (true, true, false, false) => 4500,
                (false, true, false, false) => 9000,
                (false, true, true, false) => 13500,
                (false, false, true, false) => 18000,
                (false, false, true, true) => 22500,
                (false, false, false, true) => 27000,
                (true, false, false, true) => 31500,
                _ => -1,
            };
            assert_eq!(record::hat_of(u, rt, d, l), old, "buttons {bits:04b}");
        }
    }

    #[test]
    fn the_stick_reads_through_0x411b80() {
        assert_eq!(axis_band(0, 0x80, 1), (0x80, 0xFF));
        assert_eq!(axis_band(0, 0x80, -1), (0x80, 0x00));
        assert_eq!(stick_steer(0.0, 0, 0x80), 0);
        assert_eq!(stick_steer(1.0, 0, 0x80), 63);
        assert_eq!(stick_steer(-1.0, 0, 0x80), -63);
        // a rescale, not a cut: half-way right is about half lock
        assert_eq!(stick_steer(0.5, 0, 0x80), 32);
        // a dead zone of 0x20 reads nothing inside it and still reaches full lock at the end
        assert_eq!(stick_steer(0.2, 0x20, 0x80), 0);
        assert_eq!(stick_steer(1.0, 0x20, 0x80), 63);
        // L = H answers 0
        assert_eq!(analog_read(40000, 0x90, 0x90), 0);
    }

    /// A steering wheel with its pedals on separate axes and a clutch / dial on two sliders:
    /// SDL axis `n` is DirectInput axis `n`, the 7th and 8th are the sliders (bits 6, 7).
    #[test]
    fn a_wheel_with_pedals_and_sliders_keeps_every_axis() {
        let s = RawSnapshot {
            // wheel, gas, brake, clutch (Rx), Ry, Rz, slider0, slider1, and one too many
            axes: vec![-32768, 0, 32767, 100, -100, 0, 20000, -20000, 5],
            hats: vec![0, 2, 4, 8, 1],
            buttons: (0..40).map(|n| n == 3 || n == 33).collect(),
        };
        let r = raw_record(&s);
        assert_eq!(r.mask, 0xFF);
        assert_eq!(r.axes[0], 0);
        assert_eq!(r.axes[1], 32768);
        assert_eq!(r.axes[2], 65535);
        assert_eq!(r.axes[6], 52768);
        assert_eq!(r.axes[7], 12768);
        // centred, right, down, left; the fifth hat does not fit
        assert_eq!(r.pov, [-1, 9000, 18000, 27000]);
        assert_eq!(r.button_mask, u32::MAX);
        assert!(r.buttons[3] && !r.buttons[2]);
        // a combined-axis wheel (steering + one pedal axis) has three bits only
        let two = raw_record(&RawSnapshot { axes: vec![0, 0, 0], ..Default::default() });
        assert_eq!(two.mask, 0b111);
        assert_eq!(two.button_mask, 0);
    }

    /// Moving a pedal axis of such a wheel is captured as an axis binding, in the direction it
    /// moved (0x51F3B0), and the binding then reads it back.
    #[test]
    fn a_pedal_axis_can_be_captured_and_read() {
        use crate::bindings::{BindingKind, axis_read, capture};
        let mut s = RawSnapshot { axes: vec![0; 4], ..Default::default() };
        s.axes[0] = 0;
        let base = raw_record(&s);
        s.axes[2] = 30000;
        let cur = raw_record(&s);
        let b = capture(&[base], &[cur]).expect("the moved axis is captured");
        assert_eq!(b.kind_class(), BindingKind::Axis);
        let bands = [[0, 0x80]; 8];
        assert!(axis_read(&b, &[cur], &bands) > 0x80);
        assert_eq!(axis_read(&b, &[base], &bands), 0);
    }

    /// PORT-DEVIATION D64: the icon set follows SDL's gamepad type; an untyped pad is told by its south label.
    #[test]
    fn the_pad_kind_follows_sdl_type() {
        use SDL_GamepadButtonLabel as L;
        let k = |t, l| pad_kind_of(t, l);
        assert_eq!(k(SDL_GAMEPAD_TYPE_XBOXONE, L::A), PadKind::Xbox);
        assert_eq!(k(SDL_GAMEPAD_TYPE_XBOX360, L::A), PadKind::Xbox);
        assert_eq!(k(SDL_GAMEPAD_TYPE_PS4, L::CROSS), PadKind::PlayStation);
        assert_eq!(k(SDL_GAMEPAD_TYPE_PS5, L::CROSS), PadKind::PlayStation);
        assert_eq!(k(SDL_GAMEPAD_TYPE_PS3, L::UNKNOWN), PadKind::PlayStation);
        assert_eq!(k(SDL_GAMEPAD_TYPE_NINTENDO_SWITCH_PRO, L::B), PadKind::Nintendo);
        assert_eq!(k(SDL_GAMEPAD_TYPE_NINTENDO_SWITCH_JOYCON_PAIR, L::B), PadKind::Nintendo);
        assert_eq!(k(SDL_GAMEPAD_TYPE_STANDARD, L::A), PadKind::Xbox);
        assert_eq!(k(SDL_GAMEPAD_TYPE_UNKNOWN, L::UNKNOWN), PadKind::Xbox);
        assert_eq!(k(SDL_GAMEPAD_TYPE_STANDARD, L::CROSS), PadKind::PlayStation);
        assert_eq!(PadKind::from_name("PS"), Some(PadKind::PlayStation));
        assert_eq!(PadKind::from_name("nintendo"), Some(PadKind::Nintendo));
        assert_eq!(PadKind::from_name("x"), None);
    }

    /// PAD-MODERN (D44): a standard pad's record has the six axes, LT on `lZ` and RT on `lRz`
    /// resting at the centre, the trigger slots 8 / 9 never pressed nor in the mask, the d-pad as
    /// the first hat.
    #[test]
    fn a_standard_pad_has_two_trigger_axes() {
        let mut p = PadSnapshot::default();
        let rest = pad_record(&p);
        assert!(rest.standard);
        assert_eq!(rest.mask, 0x3F);
        assert_eq!(rest.button_mask, 0x7FFF & !0x30 & !0x300);
        assert_eq!((rest.axes[2], rest.axes[5]), (0x8000, 0x8000));
        assert_eq!(rest.pov[0], -1);
        p.sticks = [32767, -32768, 0, 32767];
        p.triggers = [32767, 16384];
        p.dpad = [true, true, false, false];
        p.buttons[0] = true;
        p.buttons[8] = true; // whatever the snapshot says, slot 8 is no button any more
        let r = pad_record(&p);
        assert_eq!((r.axes[0], r.axes[1], r.axes[3], r.axes[4]), (65535, 0, 32768, 65535));
        assert_eq!((r.axes[2], r.axes[5]), (0xFFFF, 0x8000 + 16384));
        assert!(r.buttons[0] && !r.buttons[8] && !r.buttons[9]);
        assert_eq!(r.pov[0], 4500);
        // a raw device is not a standard pad
        assert!(!raw_record(&RawSnapshot::default()).standard);
    }

    /// PAD-MODERN: a trigger under a `dir` +1 binding reads 0 released and 255 fully pressed through
    /// 0x411B80, in proportion between, with the factory band (0 / 127) and with a dead zone; and
    /// gas / brake on the two triggers are analogue, unramped (0x51CC00: kind 1) and both readable
    /// at once.
    #[test]
    fn a_trigger_axis_reads_0_at_rest_and_255_pressed() {
        use crate::bindings::{Binding, axis_read, id};
        let gas = Binding { kind: 1, device: 0, index: 5, dir: 1, pov: 0, key: 0 };
        let brake = Binding { kind: 1, device: 0, index: 2, dir: 1, pov: 0, key: 0 };
        let factory = [[0, 127]; 8];
        let rec = |lt: i16, rt: i16| pad_record(&PadSnapshot { triggers: [lt, rt], ..Default::default() });
        assert_eq!(axis_read(&gas, &[rec(0, 0)], &factory), 0);
        assert_eq!(axis_read(&gas, &[rec(0, 32767)], &factory), 255);
        assert_eq!(axis_read(&brake, &[rec(32767, 0)], &factory), 255);
        assert_eq!(axis_read(&brake, &[rec(0, 32767)], &factory), 0);
        let half = axis_read(&gas, &[rec(0, 16384)], &factory);
        assert!((126..=130).contains(&half), "half travel reads {half}");
        // a dead zone of 0x10 on the released end: a light touch reads nothing, full still 255
        let dz = [[0x10, 127]; 8];
        assert_eq!(axis_read(&gas, &[rec(0, 0x0F00)], &dz), 0);
        assert_eq!(axis_read(&gas, &[rec(0, 32767)], &dz), 255);
        let mut st = InputState { axis_bands: factory, ..Default::default() };
        st.bindings.by_id.insert(id::C1_GAS, gas);
        st.bindings.by_id.insert(id::C1_BRAKE, brake);
        assert_eq!(st.ramps(), (true, false, false), "gas and brake on axes are not ramped");
        st.set_pads(&[rec(32767, 16384)]);
        assert_eq!(st.brake(), 1.0);
        assert!((0.49..0.52).contains(&st.throttle()), "throttle {}", st.throttle());
        // released: nothing, so a held brake at a standstill (`brake_raw > 0x80`, throttle 0,
        // drivetrain 0x49DD92…) still reaches the reverse
        st.set_pads(&[rec(32767, 0)]);
        assert_eq!(st.throttle(), 0.0);
        assert!(((st.brake() * 126.0) as u8).min(0x7E) * 2 > 0x80);
    }

    /// PAD-MODERN: the front end's pad keys (D10) are the d-pad, A and B (Y and X are the race's dialog keys, PAD-END2).
    #[test]
    fn the_front_end_pad_keys() {
        use crate::MenuNav;
        let f = DEFAULT_FACE;
        assert_eq!(menu_button(SDL_GAMEPAD_BUTTON_DPAD_UP, &f), Some(MenuNav::Up));
        assert_eq!(menu_button(SDL_GAMEPAD_BUTTON_DPAD_LEFT, &f), Some(MenuNav::Left));
        assert_eq!(menu_button(SDL_GAMEPAD_BUTTON_SOUTH, &f), Some(MenuNav::Select));
        assert_eq!(menu_button(SDL_GAMEPAD_BUTTON_EAST, &f), Some(MenuNav::Back));
        // PAD-END2: Y and X are the in-race dialogs' second answer and the replay bar's save
        assert_eq!(menu_button(SDL_GAMEPAD_BUTTON_NORTH, &f), Some(MenuNav::Alt));
        assert_eq!(menu_button(SDL_GAMEPAD_BUTTON_WEST, &f), Some(MenuNav::Aux));
        // D54: Start / View and the shoulders are the front end's bottom-bar and tab keys
        assert_eq!(menu_button(SDL_GAMEPAD_BUTTON_START, &f), Some(MenuNav::Start));
        assert_eq!(menu_button(SDL_GAMEPAD_BUTTON_BACK, &f), Some(MenuNav::View));
        assert_eq!(menu_button(SDL_GAMEPAD_BUTTON_LEFT_SHOULDER, &f), Some(MenuNav::Prev));
        assert_eq!(menu_button(SDL_GAMEPAD_BUTTON_RIGHT_SHOULDER, &f), Some(MenuNav::Next));
        assert_eq!(menu_button(SDL_GAMEPAD_BUTTON_LEFT_STICK, &f), None);
    }

    /// SDL3: the port's `A B Y X` (South, East, North, West) are found by the labels SDL reports, as
    /// SDL2's label-named buttons were: an Xbox or PlayStation pad keeps the positions, a Nintendo
    /// layout (B at the bottom, A on the right) has the port's `South` on SDL3's `EAST`.
    #[test]
    fn the_face_buttons_follow_sdl2s_names() {
        use SDL_GamepadButtonLabel as L;
        // labels of the south, east, west, north positions
        assert_eq!(face_buttons([L::A, L::B, L::X, L::Y]), DEFAULT_FACE);
        assert_eq!(face_buttons([L::CROSS, L::CIRCLE, L::SQUARE, L::TRIANGLE]), DEFAULT_FACE);
        assert_eq!(face_buttons([L::UNKNOWN; 4]), DEFAULT_FACE);
        let nintendo = face_buttons([L::B, L::A, L::Y, L::X]);
        assert_eq!(nintendo, [SDL_GAMEPAD_BUTTON_EAST, SDL_GAMEPAD_BUTTON_SOUTH, SDL_GAMEPAD_BUTTON_WEST, SDL_GAMEPAD_BUTTON_NORTH]);
        assert_eq!(menu_button(SDL_GAMEPAD_BUTTON_EAST, &nintendo), Some(crate::MenuNav::Select));
        // a label set that would read one button twice keeps the positions
        assert_eq!(face_buttons([L::A, L::A, L::X, L::Y]), DEFAULT_FACE);
    }

    /// The port's 15 buttons on SDL3's gamepad buttons (SDL2's `A B Y X LB RB Back Start Guide LS RS`),
    /// the four placeholder slots on none.
    #[test]
    fn the_port_buttons_on_sdl3() {
        let f = DEFAULT_FACE;
        let got: Vec<_> = BUTTON_ORDER.iter().map(|b| sdl_button(*b, &f)).collect();
        assert_eq!(
            got,
            [
                Some(SDL_GAMEPAD_BUTTON_SOUTH),
                Some(SDL_GAMEPAD_BUTTON_EAST),
                Some(SDL_GAMEPAD_BUTTON_NORTH),
                Some(SDL_GAMEPAD_BUTTON_WEST),
                None,
                None,
                Some(SDL_GAMEPAD_BUTTON_LEFT_SHOULDER),
                Some(SDL_GAMEPAD_BUTTON_RIGHT_SHOULDER),
                None,
                None,
                Some(SDL_GAMEPAD_BUTTON_BACK),
                Some(SDL_GAMEPAD_BUTTON_START),
                Some(SDL_GAMEPAD_BUTTON_GUIDE),
                Some(SDL_GAMEPAD_BUTTON_LEFT_STICK),
                Some(SDL_GAMEPAD_BUTTON_RIGHT_STICK),
            ]
        );
        let p = PadSnapshot { buttons: std::array::from_fn(|n| n == 7), ..Default::default() };
        assert!(p.button(Button::RightTrigger) && !p.button(Button::South));
    }
}
