//! The event loop: SDL's event pump on the main thread, each SDL event turned into a window / device event for the
//! application (or handed on raw: the pads' events go to `nfs-input`), then the redraws asked for.

use crate::dpi::{PhysicalPosition, PhysicalSize};
use crate::event::{DeviceEvent, DeviceId, ElementState, KeyEvent, MouseButton, MouseScrollDelta, Touch, TouchPhase, WindowEvent};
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
    /// The application leaves the screen (iOS: the background, or a call / the control centre over it; Android: the activity
    /// paused, its native window going). The loop hands out no redraws until [`Self::foreground`]: a background app's GPU work
    /// is refused there. The desktops never send it.
    fn suspended(&mut self, _event_loop: &ActiveEventLoop) {}
    /// Back on the screen after [`Self::suspended`]; the redraws asked for in between follow.
    fn foreground(&mut self, _event_loop: &ActiveEventLoop) {}
}

/// How the loop starts.
#[derive(Debug, Clone, Copy, Default)]
pub struct EventLoopOptions {
    /// A scripted run: on macOS the process stays an accessory (no Dock icon, no menu bar, never activated), so it never
    /// takes the focus from whatever the user is doing.
    pub background: bool,
    /// The application reads the touch screen's fingers itself ([`WindowEvent::Touch`]): SDL makes no mouse of them.
    pub own_touch: bool,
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
        if opts.own_touch {
            set_hint(SDL_HINT_TOUCH_MOUSE_EVENTS, c"0");
        }
        if opts.background {
            set_hint(SDL_HINT_MAC_BACKGROUND_APP, c"1");
            // a scripted run does not hold the display awake
            set_hint(SDL_HINT_VIDEO_ALLOW_SCREENSAVER, c"1");
        }
        // **PLATFORM GLUE** Android: the system's back (the key, the edge gesture) is the application's key (Escape, `dispatch`),
        // never the end of SDL's activity; the screen stays on in every run, a scripted one too (it is the phone's only screen,
        // and a run there is watched on it: SDL's activity keeps it on while the screen saver is off); landscape either way up, as
        // the manifest says (SDL would let a resizable window turn to portrait)
        #[cfg(target_os = "android")]
        {
            set_hint(SDL_HINT_ANDROID_TRAP_BACK_BUTTON, c"1");
            set_hint(SDL_HINT_VIDEO_ALLOW_SCREENSAVER, c"0");
            set_hint(SDL_HINT_ORIENTATIONS, c"LandscapeLeft LandscapeRight");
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
            // Android: nothing is drawn in the background (the redraws asked for meanwhile follow the foreground)
            let due = if background() { Vec::new() } else { std::mem::take(&mut *PENDING_REDRAW.lock().unwrap_or_else(|e| e.into_inner())) };
            for id in &due {
                app.window_event(&el, WindowId(*id), WindowEvent::RedrawRequested);
                if el.exiting() {
                    break;
                }
            }
            if due.is_empty() && batch.is_empty() {
                // nothing to draw and nothing happened: wait for the next event a little (the frames ask for their
                // redraws themselves, so a running game never waits here). Android: the wait pumps the activity's lifecycle
                // too, so the watch's sink is there as for the pump above
                #[cfg(target_os = "android")]
                let mut sink = LiveSink { app: &mut *app, el: &el };
                #[cfg(target_os = "android")]
                let _guard = LiveGuard::install(&mut sink);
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

/// **PLATFORM GLUE** iOS: the loop as UIKit wants it. SDL3's main callbacks (`SDL_EnterAppMainCallbacks`): UIKit owns the
/// main loop there (`UIApplicationMain`, entered through `SDL_RunApp`, [`run_main`]), and SDL calls the loop's iteration
/// from a `CADisplayLink`, once a display refresh, and the application's lifecycle events at once, from UIKit's own
/// notifications (SDL's README-ios / README-main-functions: iOS would rather the program returned from `main` and was
/// called for each frame). A `while` loop inside `SDL_main` also runs there, but it holds UIKit's run loop between two
/// pumps and keeps drawing while the system takes the app away.
#[cfg(target_os = "ios")]
mod ios {
    use super::*;
    use sdl3_sys::init::{SDL_APP_CONTINUE, SDL_APP_SUCCESS, SDL_AppResult};
    use std::cell::RefCell;
    use std::ffi::{c_char, c_int, c_void};

    /// The running application and the loop's state, owned by the loop for the rest of the process.
    struct Loop {
        app: Box<dyn ApplicationHandler>,
        el: ActiveEventLoop,
        st: PumpState,
        suspended: bool,
        after: fn(),
    }

    thread_local! {
        static LOOP: Cell<*mut Loop> = const { Cell::new(std::ptr::null_mut()) };
        /// the iteration is running (a lifecycle event arriving meanwhile waits for its end)
        static BUSY: Cell<bool> = const { Cell::new(false) };
        /// the events of the coming iteration, in SDL's order
        static INCOMING: RefCell<Vec<SDL_Event>> = const { RefCell::new(Vec::new()) };
        static DEFERRED: RefCell<Vec<SDL_EventType>> = const { RefCell::new(Vec::new()) };
    }

    fn with<R>(f: impl FnOnce(&mut Loop) -> R) -> Option<R> {
        let p = LOOP.with(Cell::get);
        // SAFETY: the loop is only reached on the main thread, one call at a time (`BUSY` keeps the lifecycle events out
        // of an iteration), between `spawn_app` and `finish`
        unsafe { p.as_mut() }.map(f)
    }

    fn result() -> SDL_AppResult {
        if with(|l| l.el.exiting()).unwrap_or(true) { SDL_APP_SUCCESS } else { SDL_APP_CONTINUE }
    }

    fn lifecycle(ty: SDL_EventType) -> bool {
        ty == SDL_EVENT_WILL_ENTER_BACKGROUND || ty == SDL_EVENT_DID_ENTER_BACKGROUND || ty == SDL_EVENT_WILL_ENTER_FOREGROUND || ty == SDL_EVENT_DID_ENTER_FOREGROUND || ty == SDL_EVENT_TERMINATING || ty == SDL_EVENT_LOW_MEMORY
    }

    fn on_lifecycle(ty: SDL_EventType) {
        if ty == SDL_EVENT_TERMINATING {
            tracing::info!("the system ends the app");
            finish();
            return;
        }
        with(|l| {
            if (ty == SDL_EVENT_WILL_ENTER_BACKGROUND || ty == SDL_EVENT_DID_ENTER_BACKGROUND) && !l.suspended {
                l.suspended = true;
                l.app.suspended(&l.el);
            } else if ty == SDL_EVENT_DID_ENTER_FOREGROUND && l.suspended {
                l.suspended = false;
                l.app.foreground(&l.el);
            }
        });
    }

    /// The end: the application's `exiting`, the application dropped (its files closed), then `after`.
    fn finish() {
        let p = LOOP.with(|c| c.replace(std::ptr::null_mut()));
        if p.is_null() {
            return;
        }
        // SAFETY: the box `spawn_app` leaked, taken back once (the pointer is cleared above)
        let l = unsafe { Box::from_raw(p) };
        let Loop { mut app, el, after, .. } = *l;
        app.exiting(&el);
        drop(app);
        after();
    }

    unsafe extern "C" fn app_init(_state: *mut *mut c_void, _argc: c_int, _argv: *mut *mut c_char) -> SDL_AppResult {
        with(|l| l.app.resumed(&l.el));
        result()
    }

    unsafe extern "C" fn app_event(_state: *mut c_void, ev: *mut SDL_Event) -> SDL_AppResult {
        // SAFETY: SDL hands a valid event for the call
        let ev = unsafe { *ev };
        let ty = SDL_EventType(unsafe { ev.r#type });
        if ty == SDL_EVENT_QUIT {
            with(|l| l.el.exit());
        } else if lifecycle(ty) {
            if BUSY.with(Cell::get) {
                DEFERRED.with(|d| d.borrow_mut().push(ty));
            } else {
                on_lifecycle(ty);
            }
        } else {
            INCOMING.with(|b| b.borrow_mut().push(ev));
        }
        result()
    }

    unsafe extern "C" fn app_iterate(_state: *mut c_void) -> SDL_AppResult {
        BUSY.with(|b| b.set(true));
        let batch = INCOMING.with(|b| std::mem::take(&mut *b.borrow_mut()));
        with(|l| {
            l.st.dispatch(&batch, &mut *l.app, &l.el);
            // in the background nothing is drawn: the redraws wait for the foreground
            if !l.el.exiting() && !l.suspended {
                let due = std::mem::take(&mut *PENDING_REDRAW.lock().unwrap_or_else(|e| e.into_inner()));
                for id in due {
                    l.app.window_event(&l.el, WindowId(id), WindowEvent::RedrawRequested);
                    if l.el.exiting() {
                        break;
                    }
                }
            }
        });
        BUSY.with(|b| b.set(false));
        let deferred = DEFERRED.with(|d| std::mem::take(&mut *d.borrow_mut()));
        for ty in deferred {
            on_lifecycle(ty);
        }
        result()
    }

    unsafe extern "C" fn app_quit(_state: *mut c_void, _result: SDL_AppResult) {
        // SDL then quits and ends the process (`exit`)
        finish();
    }

    impl EventLoop {
        /// Hand the application to UIKit's loop (iOS's `run_app`): `resumed` is called at once, the frames and the events
        /// follow from the display link once this returns, and the process ends when the application exits the loop
        /// (`exiting`, the application dropped, then `after`; SDL then ends the process). Returns at once: the caller
        /// returns from the main function [`run_main`] called.
        pub fn spawn_app<A: ApplicationHandler + 'static>(self, app: A, after: fn()) -> Result<(), Error> {
            let l = Box::new(Loop { app: Box::new(app), el: ActiveEventLoop { exit: Cell::new(false) }, st: PumpState::default(), suspended: false, after });
            LOOP.with(|c| c.set(Box::into_raw(l)));
            // SAFETY: on the main thread, inside `SDL_RunApp`'s main function; the callbacks are the functions above
            let rc = unsafe { sdl3_sys::main::SDL_EnterAppMainCallbacks(0, std::ptr::null_mut(), Some(app_init), Some(app_iterate), Some(app_event), Some(app_quit)) };
            if rc == 0 { Ok(()) } else { Err(Error(sdl_error())) }
        }
    }

    /// Whether [`EventLoop::spawn_app`] handed an application over (and its loop has not ended).
    pub fn spawned() -> bool {
        !LOOP.with(Cell::get).is_null()
    }

    /// The process's entry on iOS: UIKit's `UIApplicationMain` through `SDL_RunApp`, which calls `main` once UIKit has
    /// started (SDL's `postFinishLaunch`). Never returns.
    pub fn run_main(main: unsafe extern "C" fn(c_int, *mut *mut c_char) -> c_int) -> ! {
        unsafe extern "C" {
            fn _NSGetArgc() -> *mut c_int;
            fn _NSGetArgv() -> *mut *mut *mut c_char;
        }
        // SAFETY: called once, from the process's own main on the main thread; the process's own arguments (libSystem's, as
        // `std::env::args` reads them) for `UIApplicationMain`
        let rc = unsafe { sdl3_sys::main::SDL_RunApp(*_NSGetArgc(), *_NSGetArgv(), Some(main), std::ptr::null_mut()) };
        std::process::exit(rc)
    }
}

#[cfg(target_os = "ios")]
pub use ios::{run_main, spawned};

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

/// Where the live-resize watch sends its frames (and, on Android, the application's lifecycle): the handler, borrowed for one pump.
trait LiveTarget {
    fn live_frame(&mut self, id: WindowId, size: PhysicalSize<u32>);
    #[cfg_attr(not(target_os = "android"), allow(dead_code))]
    fn lifecycle(&mut self, background: bool);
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

    fn lifecycle(&mut self, background: bool) {
        lifecycle(&mut *self.app, self.el, background);
    }
}

/// Android: the application to the background / back to the foreground, once each way (the watch sees SDL's event as it is queued,
/// `dispatch` when it is read: whichever comes first).
fn lifecycle<A: ApplicationHandler + ?Sized>(app: &mut A, el: &ActiveEventLoop, background: bool) {
    if BACKGROUND.with(|b| b.replace(background)) == background {
        return;
    }
    if background {
        app.suspended(el);
    } else {
        app.foreground(el);
    }
}

/// Android: the activity is in the background (between [`ApplicationHandler::suspended`] and [`ApplicationHandler::foreground`]).
fn background() -> bool {
    BACKGROUND.with(Cell::get)
}

thread_local! {
    /// the sink of the pump running now (`None` outside SDL_PollEvent), and whether a live frame is being drawn
    static LIVE: Cell<Option<*mut dyn LiveTarget>> = const { Cell::new(None) };
    static IN_LIVE: Cell<bool> = const { Cell::new(false) };
    static BACKGROUND: Cell<bool> = const { Cell::new(false) };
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
///
/// **PLATFORM GLUE** Android: the activity's pause and resume reach the application here too, as SDL queues them (SDL's
/// README-android: the pump blocks right after the pause's events, until the resume, so the events themselves would only be
/// read after the resume): `suspended` runs before the game's thread stops, `foreground` once it runs again.
unsafe extern "C" fn live_resize_watch(_userdata: *mut std::ffi::c_void, event: *mut SDL_Event) -> bool {
    // SAFETY: SDL hands a valid event; the type field is valid in every union member
    let ev = unsafe { &*event };
    #[cfg(target_os = "android")]
    {
        let ty = SDL_EventType(unsafe { ev.r#type });
        if ty == SDL_EVENT_WILL_ENTER_BACKGROUND || ty == SDL_EVENT_DID_ENTER_FOREGROUND {
            if let Some(sink) = LIVE.with(Cell::get) {
                // SAFETY: as for the live frames below: installed only while the pump runs on this thread
                unsafe { (*sink).lifecycle(ty == SDL_EVENT_WILL_ENTER_BACKGROUND) };
            }
            return true;
        }
    }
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
    fn dispatch<A: ApplicationHandler + ?Sized>(&mut self, batch: &[SDL_Event], app: &mut A, el: &ActiveEventLoop) {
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
                #[cfg_attr(not(target_os = "android"), allow(unused_mut))]
                let mut k = unsafe { ev.key };
                // **PLATFORM GLUE** Android: the system's back (SDL's `AC_BACK`, the back button trapped: `EventLoop::new`) is
                // the Escape key: the front end's way back, a dialog's cancel, the pause in a race
                #[cfg(target_os = "android")]
                if k.scancode == sdl3_sys::scancode::SDL_SCANCODE_AC_BACK {
                    k.scancode = sdl3_sys::scancode::SDL_SCANCODE_ESCAPE;
                }
                // **PLATFORM GLUE** iOS, Android: the on-screen keyboard's characters come as SDL's made-up key presses (the
                // virtual keyboard, id 0: a press and a release for each character, Shift around a capital; Android's
                // `SDLInputConnection` makes them of every ASCII character it commits) and then the text of them all: the
                // text is what was typed, and a made-up press is no key of the player's (a `b` would be the front end's
                // Back). Only its Return and Backspace, which type no text, are keys.
                #[cfg(any(target_os = "ios", target_os = "android"))]
                if k.which.0 == 0 && !matches!(KeyCode::from_scancode(k.scancode).and_then(named_key), Some(crate::keyboard::NamedKey::Enter | crate::keyboard::NamedKey::Backspace)) {
                    continue;
                }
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
            } else if ty == SDL_EVENT_FINGER_DOWN || ty == SDL_EVENT_FINGER_MOTION || ty == SDL_EVENT_FINGER_UP || ty == SDL_EVENT_FINGER_CANCELED {
                let f = unsafe { ev.tfinger };
                // SAFETY: plain query (an unknown id is "invalid")
                if unsafe { sdl3_sys::touch::SDL_GetTouchDeviceType(f.touchID) } != sdl3_sys::touch::SDL_TOUCH_DEVICE_DIRECT {
                    continue;
                }
                let phase = match ty {
                    SDL_EVENT_FINGER_DOWN => TouchPhase::Started,
                    SDL_EVENT_FINGER_MOTION => TouchPhase::Moved,
                    SDL_EVENT_FINGER_UP => TouchPhase::Ended,
                    _ => TouchPhase::Cancelled,
                };
                // SDL's place is 0..1 of the window: in its pixels here, as the pointer's
                // SAFETY: SDL returns NULL for an id it does not know
                let w = unsafe { sdl3_sys::video::SDL_GetWindowFromID(f.windowID) };
                let (mut pw, mut ph) = (0, 0);
                if !w.is_null() {
                    // SAFETY: a live window
                    unsafe { sdl3_sys::video::SDL_GetWindowSizeInPixels(w, &mut pw, &mut ph) };
                }
                let location = PhysicalPosition::new(f64::from(f.x) * f64::from(pw), f64::from(f.y) * f64::from(ph));
                app.window_event(el, win(f.windowID), WindowEvent::Touch(Touch { id: f.fingerID.0, phase, location }));
            } else if cfg!(any(target_os = "android", target_os = "ios")) && (ty == SDL_EVENT_WILL_ENTER_BACKGROUND || ty == SDL_EVENT_DID_ENTER_FOREGROUND) {
                // **PLATFORM GLUE** Android: the lifecycle, when the watch did not see it queued (`live_resize_watch`). iOS: the
                // lifecycle of a `run_app` loop (the first-start setup screen, before the game's `spawn_app`, whose callbacks take
                // these events before any dispatch): nothing is drawn in the background
                lifecycle(app, el, ty == SDL_EVENT_WILL_ENTER_BACKGROUND);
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
