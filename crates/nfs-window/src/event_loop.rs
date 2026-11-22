//! The event loop: SDL's event pump on the main thread, each SDL event turned into a window / device event for the
//! application (or handed on raw: the pads' events go to `nfs-input`), then the redraws asked for.

use crate::dpi::{PhysicalPosition, PhysicalSize};
use crate::event::{DeviceEvent, DeviceId, ElementState, KeyEvent, MouseButton, MouseScrollDelta, WindowEvent};
use crate::keyboard::{Key, KeyCode, Modifiers, PhysicalKey, named_key};
use crate::window::{PENDING_REDRAW, Window, WindowAttributes, WindowId};
use crate::{Error, sdl_error};
use sdl3_sys::events::*;
use sdl3_sys::keycode::{SDL_KMOD_ALT, SDL_KMOD_CTRL, SDL_KMOD_GUI, SDL_KMOD_SHIFT};
use std::cell::Cell;
use std::collections::HashMap;

/// What the application does with the loop's events.
pub trait ApplicationHandler {
    /// The loop has started: create the window here.
    fn resumed(&mut self, event_loop: &ActiveEventLoop);
    fn window_event(&mut self, event_loop: &ActiveEventLoop, window_id: WindowId, event: WindowEvent);
    fn device_event(&mut self, _event_loop: &ActiveEventLoop, _device_id: DeviceId, _event: DeviceEvent) {}
    /// An SDL event that is not the window's (the joysticks' and pads' among them), in SDL's order.
    fn sdl_event(&mut self, _event_loop: &ActiveEventLoop, _event: &SDL_Event) {}
    /// The loop ends (after [`ActiveEventLoop::exit`], or the host's quit: Cmd+Q, a log-out).
    fn exiting(&mut self, _event_loop: &ActiveEventLoop) {}
}

/// How the loop starts.
#[derive(Debug, Clone, Copy, Default)]
pub struct EventLoopOptions {
    /// A scripted run: on macOS the process stays an accessory (no Dock icon, no menu bar, never activated), so it never
    /// takes the focus from whatever the user is doing.
    pub background: bool,
}

/// SDL's video subsystem, up until the process ends.
pub struct EventLoop {
    _private: (),
}

/// The running loop, as the handler sees it.
pub struct ActiveEventLoop {
    exit: Cell<bool>,
}

impl ActiveEventLoop {
    /// End the loop once the event being handled is done.
    pub fn exit(&self) {
        self.exit.set(true);
    }

    /// Whether [`Self::exit`] was called (the loop is shutting down).
    pub fn exiting(&self) -> bool {
        self.exit.get()
    }

    pub fn create_window(&self, attrs: WindowAttributes) -> Result<Window, Error> {
        Window::create(attrs)
    }
}

fn set_hint(name: *const std::ffi::c_char, value: &std::ffi::CStr) {
    // SAFETY: SDL hint names are static strings; the value is NUL-terminated
    unsafe { sdl3_sys::hints::SDL_SetHint(name, value.as_ptr()) };
}

impl EventLoop {
    /// Start SDL's video subsystem (on the main thread).
    pub fn new(opts: EventLoopOptions) -> Result<Self, Error> {
        use sdl3_sys::hints::*;
        // the window's close button is the application's to answer (it saves first); only the host's quit (Cmd+Q, a
        // log-out) is SDL's quit event
        set_hint(SDL_HINT_QUIT_ON_LAST_WINDOW_CLOSE, c"0");
        // a click on the window while another application is active is a click (as with every Mac window of the port
        // so far), not only the activation
        set_hint(SDL_HINT_MOUSE_FOCUS_CLICKTHROUGH, c"1");
        // a full-screen window stays when the focus goes elsewhere
        set_hint(SDL_HINT_VIDEO_MINIMIZE_ON_FOCUS_LOSS, c"0");
        set_hint(SDL_HINT_NO_SIGNAL_HANDLERS, c"1");
        if opts.background {
            set_hint(SDL_HINT_MAC_BACKGROUND_APP, c"1");
            // a scripted run does not hold the display awake
            set_hint(SDL_HINT_VIDEO_ALLOW_SCREENSAVER, c"1");
        }
        // SAFETY: SDL_InitSubSystem on the main thread
        if !unsafe { sdl3_sys::init::SDL_InitSubSystem(sdl3_sys::init::SDL_INIT_VIDEO) } {
            return Err(Error(sdl_error()));
        }
        #[cfg(target_os = "macos")]
        if opts.background {
            // SDL leaves the activation policy alone with `MAC_BACKGROUND_APP` (an unbundled binary would then be a
            // regular app once it shows a window): make it an accessory, never activated
            use objc2::msg_send;
            use objc2::runtime::{AnyClass, AnyObject};
            if let Some(cls) = AnyClass::get(c"NSApplication") {
                // SAFETY: `sharedApplication` / `setActivationPolicy:` on the main thread (1 = accessory)
                unsafe {
                    let app: *mut AnyObject = msg_send![cls, sharedApplication];
                    if let Some(app) = app.as_ref() {
                        let _: bool = msg_send![app, setActivationPolicy: 1isize];
                    }
                }
            }
        }
        // SAFETY: a static string or NULL
        let driver = unsafe { sdl3_sys::video::SDL_GetCurrentVideoDriver() };
        let driver = if driver.is_null() { String::new() } else { unsafe { std::ffi::CStr::from_ptr(driver) }.to_string_lossy().into_owned() };
        tracing::info!(driver = driver.as_str(), "SDL video started");
        Ok(Self { _private: () })
    }

    /// Run the loop until the handler exits it.
    pub fn run_app<A: ApplicationHandler>(self, app: &mut A) -> Result<(), Error> {
        let el = ActiveEventLoop { exit: Cell::new(false) };
        let mut st = PumpState::default();
        app.resumed(&el);
        let mut batch: Vec<SDL_Event> = Vec::with_capacity(64);
        // SAFETY: the watch is removed before `app` / `el` go out of scope (below); it only runs inside SDL_PollEvent
        unsafe { SDL_AddEventWatch(Some(live_resize_watch), std::ptr::null_mut()) };
        while !el.exiting() {
            batch.clear();
            let mut ev = SDL_Event::default();
            {
                // a live resize (macOS / Windows run a modal loop while a window edge is dragged, inside SDL's pump) draws
                // its frames from the watch: the sink lives only for the pump
                let mut sink = LiveSink { app: &mut *app, el: &el };
                let _guard = LiveGuard::install(&mut sink);
                while poll(&mut ev) {
                    batch.push(ev);
                }
            }
            st.dispatch(&batch, app, &el);
            if el.exiting() {
                break;
            }
            let due = std::mem::take(&mut *PENDING_REDRAW.lock().unwrap_or_else(|e| e.into_inner()));
            for id in &due {
                app.window_event(&el, WindowId(*id), WindowEvent::RedrawRequested);
                if el.exiting() {
                    break;
                }
            }
            if due.is_empty() && batch.is_empty() {
                // nothing to draw and nothing happened: wait for the next event a little (the frames ask for their
                // redraws themselves, so a running game never waits here)
                // SAFETY: a NULL event only waits, it removes nothing
                unsafe { SDL_WaitEventTimeout(std::ptr::null_mut(), 2) };
            }
        }
        // SAFETY: the watch added above
        unsafe { SDL_RemoveEventWatch(Some(live_resize_watch), std::ptr::null_mut()) };
        app.exiting(&el);
        Ok(())
    }
}

/// One SDL_PollEvent. **PLATFORM GLUE** macOS: the pump runs AppKit (its event dispatch, a window edge's modal resize loop,
/// the live-resize frames drawn from the watch); an Objective-C exception thrown in there would cross the Rust frames and abort
/// the game with no word in the log. It is caught here, logged with its name, reason and AppKit's stack, and the pump goes on.
fn poll(ev: &mut SDL_Event) -> bool {
    #[cfg(target_os = "macos")]
    {
        let r = objc2::exception::catch(std::panic::AssertUnwindSafe(|| {
            // SAFETY: SDL_PollEvent fills `ev`
            unsafe { SDL_PollEvent(ev) }
        }));
        match r {
            Ok(got) => got,
            Err(e) => {
                let text = e.as_deref().map(|e| format!("{e:?}")).unwrap_or_else(|| "(nil)".to_string());
                tracing::error!(exception = text.as_str(), "an Objective-C exception out of the event pump (caught, the game goes on)");
                false
            }
        }
    }
    #[cfg(not(target_os = "macos"))]
    {
        // SAFETY: SDL_PollEvent fills `ev`
        unsafe { SDL_PollEvent(ev) }
    }
}

/// Where the live-resize watch sends its frames: the handler, borrowed for one pump.
trait LiveTarget {
    fn live_frame(&mut self, id: WindowId, size: PhysicalSize<u32>);
}

struct LiveSink<'a, A: ApplicationHandler> {
    app: &'a mut A,
    el: &'a ActiveEventLoop,
}

impl<A: ApplicationHandler> LiveTarget for LiveSink<'_, A> {
    fn live_frame(&mut self, id: WindowId, size: PhysicalSize<u32>) {
        if self.el.exiting() {
            return;
        }
        self.app.window_event(self.el, id, WindowEvent::Resized(size));
        self.app.window_event(self.el, id, WindowEvent::RedrawRequested);
    }
}

thread_local! {
    /// the sink of the pump running now (`None` outside SDL_PollEvent), and whether a live frame is being drawn
    static LIVE: Cell<Option<*mut dyn LiveTarget>> = const { Cell::new(None) };
    static IN_LIVE: Cell<bool> = const { Cell::new(false) };
}

/// The sink installed for one pump, taken away when the guard drops.
struct LiveGuard;

impl LiveGuard {
    fn install<'a>(sink: &'a mut (dyn LiveTarget + 'a)) -> Self {
        // SAFETY: the lifetime is erased for the thread-local; the guard clears it before `sink` goes (it is dropped first,
        // in the same block), and the pointer is only used inside SDL_PollEvent on this thread
        let p: *mut (dyn LiveTarget + 'a) = sink;
        let p: *mut dyn LiveTarget = unsafe { std::mem::transmute(p) };
        LIVE.with(|l| l.set(Some(p)));
        Self
    }
}

impl Drop for LiveGuard {
    fn drop(&mut self) {
        LIVE.with(|l| l.set(None));
    }
}

/// SDL's event watch (called as an event is queued): during a live resize SDL sends an exposure with `data1 = 1` from its
/// modal loop's timer (`SDL_OnWindowLiveResizeUpdate`, ~60 a second), while our pump is blocked inside SDL_PollEvent. The
/// window is drawn then — at its new pixel size — as the system's own redraws during a resize used to draw it.
unsafe extern "C" fn live_resize_watch(_userdata: *mut std::ffi::c_void, event: *mut SDL_Event) -> bool {
    // SAFETY: SDL hands a valid event; the type field is valid in every union member
    let ev = unsafe { &*event };
    if SDL_EventType(unsafe { ev.r#type }) != SDL_EVENT_WINDOW_EXPOSED || unsafe { ev.window.data1 } != 1 {
        return true;
    }
    let Some(sink) = LIVE.with(Cell::get) else { return true };
    if IN_LIVE.with(|f| f.replace(true)) {
        return true;
    }
    let id = unsafe { ev.window.windowID };
    // SAFETY: SDL returns NULL for an id it does not know
    let w = unsafe { sdl3_sys::video::SDL_GetWindowFromID(id) };
    if !w.is_null() {
        let (mut pw, mut ph) = (0, 0);
        // SAFETY: a live window
        unsafe { sdl3_sys::video::SDL_GetWindowSizeInPixels(w, &mut pw, &mut ph) };
        // SAFETY: the sink is installed only while the pump runs on this thread, and nothing else borrows the handler then
        unsafe { (*sink).live_frame(WindowId(id.0), PhysicalSize::new(pw.max(0) as u32, ph.max(0) as u32)) };
    }
    IN_LIVE.with(|f| f.set(false));
    true
}

/// What the translation remembers between events.
#[derive(Default)]
struct PumpState {
    /// the last occlusion each window reported (SDL sends exposures that are not un-occlusions)
    occluded: HashMap<u32, bool>,
}

fn pixel_density(id: sdl3_sys::video::SDL_WindowID) -> f64 {
    // SAFETY: SDL returns NULL for an id it does not know
    let w = unsafe { sdl3_sys::video::SDL_GetWindowFromID(id) };
    if w.is_null() {
        return 1.0;
    }
    // SAFETY: a live window
    let d = unsafe { sdl3_sys::video::SDL_GetWindowPixelDensity(w) };
    if d > 0.0 { f64::from(d) } else { 1.0 }
}

fn modifiers(m: sdl3_sys::keycode::SDL_Keymod) -> Modifiers {
    Modifiers { shift: m.0 & SDL_KMOD_SHIFT.0 != 0, ctrl: m.0 & SDL_KMOD_CTRL.0 != 0, alt: m.0 & SDL_KMOD_ALT.0 != 0, gui: m.0 & SDL_KMOD_GUI.0 != 0 }
}

fn text_of(ev: &SDL_Event) -> Option<String> {
    // SAFETY: called for a text input event; its text is a NUL-terminated UTF-8 string SDL owns until the next pump
    let t = unsafe { ev.text.text };
    (!t.is_null()).then(|| unsafe { std::ffi::CStr::from_ptr(t) }.to_string_lossy().into_owned()).filter(|s| !s.is_empty())
}

/// **PLATFORM GLUE** macOS, an ISO keyboard: SDL swaps the key left of `1` (virtual key code 10) and the key right of the left Shift (50) into
/// GRAVE / NONUSBACKSLASH (`SDL_cocoakeyboard.m`, `KBGetLayoutType(LMGetKbdType()) == kKeyboardISO`); the port's keys are the
/// virtual key codes as they were before SDL3 (code 50 = `Backquote`, the race panel's `` ` ``; 10 = `IntlBackslash`), so the swap
/// is undone under the same test. Elsewhere the scancode as it is.
fn iso_unswap(sc: sdl3_sys::scancode::SDL_Scancode) -> sdl3_sys::scancode::SDL_Scancode {
    #[cfg(target_os = "macos")]
    {
        use sdl3_sys::scancode::{SDL_SCANCODE_GRAVE, SDL_SCANCODE_NONUSBACKSLASH};
        #[link(name = "Carbon", kind = "framework")]
        unsafe extern "C" {
            fn LMGetKbdType() -> u8;
            fn KBGetLayoutType(keyboard_type: i16) -> u32;
        }
        /// `kKeyboardISO` = 'ISO ' (HIToolbox `Events.h`)
        const KEYBOARD_ISO: u32 = u32::from_be_bytes(*b"ISO ");
        if sc == SDL_SCANCODE_GRAVE || sc == SDL_SCANCODE_NONUSBACKSLASH {
            // SAFETY: plain HIToolbox queries of the current keyboard, as SDL makes them for the same key
            let iso = unsafe { KBGetLayoutType(i16::from(LMGetKbdType())) } == KEYBOARD_ISO;
            if iso {
                return if sc == SDL_SCANCODE_GRAVE { SDL_SCANCODE_NONUSBACKSLASH } else { SDL_SCANCODE_GRAVE };
            }
        }
    }
    sc
}

/// The key event of an SDL key event, with the text of its press (the text input event SDL queued right after it).
pub(crate) fn key_event(k: &SDL_KeyboardEvent, text: Option<String>) -> KeyEvent {
    let code = KeyCode::from_scancode(iso_unswap(k.scancode));
    let state = if k.down { ElementState::Pressed } else { ElementState::Released };
    let logical_key = match (code.and_then(named_key), &text) {
        (Some(n), _) => Key::Named(n),
        (None, Some(t)) if k.down => Key::Character(t.clone()),
        _ => Key::Unidentified,
    };
    KeyEvent {
        physical_key: code.map_or(PhysicalKey::Unidentified, PhysicalKey::Code),
        logical_key,
        text: if k.down { text } else { None },
        state,
        repeat: k.repeat,
        modifiers: modifiers(k.r#mod),
    }
}

/// The key event of text that came with no key press (an input method's commit, a character typed some other way).
pub(crate) fn text_event(text: String) -> KeyEvent {
    KeyEvent {
        physical_key: PhysicalKey::Unidentified,
        logical_key: Key::Character(text.clone()),
        text: Some(text),
        state: ElementState::Pressed,
        repeat: false,
        modifiers: Modifiers::default(),
    }
}

impl PumpState {
    fn dispatch<A: ApplicationHandler>(&mut self, batch: &[SDL_Event], app: &mut A, el: &ActiveEventLoop) {
        let mut i = 0;
        while i < batch.len() && !el.exiting() {
            let ev = &batch[i];
            i += 1;
            // SAFETY (below): each arm reads the union member its type names
            let ty = SDL_EventType(unsafe { ev.r#type });
            let win = |id: sdl3_sys::video::SDL_WindowID| WindowId(id.0);
            if ty == SDL_EVENT_QUIT {
                el.exit();
            } else if ty == SDL_EVENT_KEY_DOWN || ty == SDL_EVENT_KEY_UP {
                let k = unsafe { ev.key };
                // the press's text: SDL queues the text input event right after the key's own
                let mut text = None;
                if k.down
                    && let Some(next) = batch.get(i)
                    && SDL_EventType(unsafe { next.r#type }) == SDL_EVENT_TEXT_INPUT
                    && unsafe { next.text.windowID } == k.windowID
                {
                    text = text_of(next);
                    i += 1;
                }
                app.window_event(el, win(k.windowID), WindowEvent::KeyboardInput { event: key_event(&k, text) });
            } else if ty == SDL_EVENT_TEXT_INPUT {
                if let Some(t) = text_of(ev) {
                    app.window_event(el, win(unsafe { ev.text.windowID }), WindowEvent::KeyboardInput { event: text_event(t) });
                }
            } else if ty == SDL_EVENT_MOUSE_MOTION {
                let m = unsafe { ev.motion };
                let d = pixel_density(m.windowID);
                app.window_event(el, win(m.windowID), WindowEvent::CursorMoved { position: PhysicalPosition::new(f64::from(m.x) * d, f64::from(m.y) * d) });
                if m.xrel != 0.0 || m.yrel != 0.0 {
                    app.device_event(el, DeviceId(m.which.0), DeviceEvent::MouseMotion { delta: (f64::from(m.xrel), f64::from(m.yrel)) });
                }
            } else if ty == SDL_EVENT_MOUSE_BUTTON_DOWN || ty == SDL_EVENT_MOUSE_BUTTON_UP {
                let b = unsafe { ev.button };
                let button = match b.button {
                    1 => MouseButton::Left,
                    2 => MouseButton::Middle,
                    3 => MouseButton::Right,
                    4 => MouseButton::Back,
                    5 => MouseButton::Forward,
                    n => MouseButton::Other(u16::from(n)),
                };
                let state = if b.down { ElementState::Pressed } else { ElementState::Released };
                app.window_event(el, win(b.windowID), WindowEvent::MouseInput { state, button });
            } else if ty == SDL_EVENT_MOUSE_WHEEL {
                let w = unsafe { ev.wheel };
                let flip = if w.direction == sdl3_sys::mouse::SDL_MOUSEWHEEL_FLIPPED { -1.0 } else { 1.0 };
                app.window_event(el, win(w.windowID), WindowEvent::MouseWheel { delta: MouseScrollDelta::LineDelta(w.x * flip, w.y * flip) });
            } else if (SDL_EVENT_WINDOW_FIRST.0..=SDL_EVENT_WINDOW_LAST.0).contains(&ty.0) {
                let w = unsafe { ev.window };
                let id = w.windowID;
                let key = id.0;
                if ty == SDL_EVENT_WINDOW_EXPOSED || ty == SDL_EVENT_WINDOW_PIXEL_SIZE_CHANGED || ty == SDL_EVENT_WINDOW_SHOWN {
                    // the system wants the window painted again
                    crate::window::request_redraw_of(key);
                }
                let e = if ty == SDL_EVENT_WINDOW_CLOSE_REQUESTED {
                    Some(WindowEvent::CloseRequested)
                } else if ty == SDL_EVENT_WINDOW_PIXEL_SIZE_CHANGED {
                    Some(WindowEvent::Resized(PhysicalSize::new(w.data1.max(0) as u32, w.data2.max(0) as u32)))
                } else if ty == SDL_EVENT_WINDOW_DISPLAY_SCALE_CHANGED {
                    // SAFETY: SDL returns NULL for an id it does not know
                    let sw = unsafe { sdl3_sys::video::SDL_GetWindowFromID(id) };
                    (!sw.is_null()).then(|| WindowEvent::ScaleFactorChanged { scale_factor: f64::from(unsafe { sdl3_sys::video::SDL_GetWindowDisplayScale(sw) }) })
                } else if ty == SDL_EVENT_WINDOW_FOCUS_GAINED {
                    Some(WindowEvent::Focused(true))
                } else if ty == SDL_EVENT_WINDOW_FOCUS_LOST {
                    Some(WindowEvent::Focused(false))
                } else if ty == SDL_EVENT_WINDOW_OCCLUDED {
                    (self.occluded.insert(key, true) != Some(true)).then_some(WindowEvent::Occluded(true))
                } else if ty == SDL_EVENT_WINDOW_EXPOSED {
                    (self.occluded.insert(key, false) == Some(true)).then_some(WindowEvent::Occluded(false))
                } else if ty == SDL_EVENT_WINDOW_ENTER_FULLSCREEN {
                    Some(WindowEvent::Fullscreen(true))
                } else if ty == SDL_EVENT_WINDOW_LEAVE_FULLSCREEN {
                    Some(WindowEvent::Fullscreen(false))
                } else if ty == SDL_EVENT_WINDOW_MOUSE_ENTER {
                    Some(WindowEvent::CursorEntered {})
                } else if ty == SDL_EVENT_WINDOW_MOUSE_LEAVE {
                    Some(WindowEvent::CursorLeft {})
                } else {
                    None
                };
                if let Some(e) = e {
                    app.window_event(el, win(id), e);
                }
            } else {
                app.sdl_event(el, ev);
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::keyboard::NamedKey;
    use sdl3_sys::scancode::*;

    fn key(sc: SDL_Scancode, down: bool) -> SDL_KeyboardEvent {
        SDL_KeyboardEvent { scancode: sc, down, ..Default::default() }
    }

    #[test]
    fn a_press_takes_its_text_and_a_named_key_stays_named() {
        let e = key_event(&key(SDL_SCANCODE_B, true), Some("b".into()));
        assert_eq!(e.physical_key, PhysicalKey::Code(KeyCode::KeyB));
        assert_eq!(e.logical_key.as_ref(), Key::Character("b"));
        assert_eq!(e.state, ElementState::Pressed);
        // Space types " " but is the named key, as Enter and Backspace are
        let e = key_event(&key(SDL_SCANCODE_SPACE, true), Some(" ".into()));
        assert_eq!(e.logical_key, Key::Named(NamedKey::Space));
        let e = key_event(&key(SDL_SCANCODE_KP_ENTER, true), None);
        assert_eq!(e.logical_key, Key::Named(NamedKey::Enter));
        assert_eq!(e.physical_key, PhysicalKey::Code(KeyCode::NumpadEnter));
    }

    #[test]
    fn a_release_or_a_press_without_text_types_nothing() {
        let e = key_event(&key(SDL_SCANCODE_B, false), Some("b".into()));
        assert_eq!((e.logical_key, e.text, e.state), (Key::Unidentified, None, ElementState::Released));
        let e = key_event(&key(SDL_SCANCODE_LSHIFT, true), None);
        assert_eq!(e.logical_key, Key::Unidentified);
        let t = text_event("é".into());
        assert_eq!((t.physical_key, t.logical_key.as_ref()), (PhysicalKey::Unidentified, Key::Character("é")));
    }
}

#[cfg(all(test, target_os = "macos"))]
mod exception_tests {
    #[test]
    fn a_caught_exception_names_itself() {
        use objc2::msg_send;
        use objc2::runtime::{AnyClass, AnyObject};
        let r = objc2::exception::catch(|| unsafe {
            // NSArray objectAtIndex: past the end throws NSRangeException
            let cls = AnyClass::get(c"NSArray").unwrap();
            let a: *mut AnyObject = msg_send![cls, array];
            let _: *mut AnyObject = msg_send![a, objectAtIndex: 5usize];
        });
        let text = format!("{:?}", r.err().flatten().expect("an exception"));
        assert!(text.contains("NSRangeException"), "{text}");
    }
}
