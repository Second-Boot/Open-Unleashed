//! The window: an `SDL_Window` with a high pixel density back buffer (a Retina window's surface is its pixel size).

use crate::dpi::{LogicalSize, PhysicalSize};
use crate::{Error, sdl_error};
use sdl3_sys::video::*;
use std::ffi::CString;
use std::sync::Mutex;

/// The windows whose redraw is due (SDL window ids), drained by the loop after the pending events.
pub(crate) static PENDING_REDRAW: Mutex<Vec<u32>> = Mutex::new(Vec::new());

/// Queue a redraw of window `id` (once: a second request before the redraw is the same one).
pub(crate) fn request_redraw_of(id: u32) {
    let mut p = PENDING_REDRAW.lock().unwrap_or_else(|e| e.into_inner());
    if !p.contains(&id) {
        p.push(id);
    }
}

/// A window's id (SDL's window id), the one its events carry.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct WindowId(pub u32);

/// The window's place in the stacking order.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum WindowLevel {
    #[default]
    Normal,
    AlwaysOnTop,
}

/// The window's icon: 8-bit RGBA, row by row.
#[derive(Debug, Clone)]
pub struct Icon {
    rgba: Vec<u8>,
    width: u32,
    height: u32,
}

impl Icon {
    pub fn from_rgba(rgba: Vec<u8>, width: u32, height: u32) -> Result<Self, Error> {
        if rgba.len() as u64 != u64::from(width) * u64::from(height) * 4 || width == 0 || height == 0 {
            return Err(Error(format!("icon: {} bytes for {width}x{height}", rgba.len())));
        }
        Ok(Self { rgba, width, height })
    }
}

/// How the window is created.
#[derive(Debug, Clone)]
pub struct WindowAttributes {
    pub title: String,
    pub icon: Option<Icon>,
    /// the inner size in logical units: the window is made this size times the display scale in pixels
    pub inner_size: LogicalSize<u32>,
    /// shown and made the active window when created (`false`: never takes the focus, see [`Self::with_active`])
    pub active: bool,
    pub level: WindowLevel,
    pub visible: bool,
    pub resizable: bool,
    /// borderless desktop full screen from the start
    pub fullscreen: bool,
}

impl Default for WindowAttributes {
    fn default() -> Self {
        Self {
            title: String::new(),
            icon: None,
            inner_size: LogicalSize::new(800, 600),
            active: true,
            level: WindowLevel::Normal,
            visible: true,
            resizable: true,
            fullscreen: false,
        }
    }
}

impl WindowAttributes {
    pub fn with_title(mut self, t: impl Into<String>) -> Self {
        self.title = t.into();
        self
    }
    pub fn with_window_icon(mut self, icon: Option<Icon>) -> Self {
        self.icon = icon;
        self
    }
    pub fn with_inner_size(mut self, s: LogicalSize<u32>) -> Self {
        self.inner_size = s;
        self
    }
    /// `false`: the window is never activated (SDL's `WINDOW_ACTIVATE_WHEN_SHOWN` off) and cannot take the keyboard
    /// focus (`SDL_WINDOW_NOT_FOCUSABLE`) — a scripted run's window must never take the focus from the user.
    pub fn with_active(mut self, a: bool) -> Self {
        self.active = a;
        self
    }
    pub fn with_window_level(mut self, l: WindowLevel) -> Self {
        self.level = l;
        self
    }
    pub fn with_visible(mut self, v: bool) -> Self {
        self.visible = v;
        self
    }
    pub fn with_fullscreen(mut self, f: bool) -> Self {
        self.fullscreen = f;
        self
    }
}

/// A video mode a display can run at: its size in pixels and its bits per pixel.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct VideoMode {
    size: PhysicalSize<u32>,
    bit_depth: u16,
    refresh_millihertz: u32,
}

impl VideoMode {
    pub fn size(&self) -> PhysicalSize<u32> {
        self.size
    }
    pub fn bit_depth(&self) -> u16 {
        self.bit_depth
    }
    pub fn refresh_rate_millihertz(&self) -> u32 {
        self.refresh_millihertz
    }

    /// SAFETY: `m` is a mode SDL handed out.
    unsafe fn from_sdl(m: &SDL_DisplayMode) -> Self {
        let d = if m.pixel_density > 0.0 { m.pixel_density } else { 1.0 };
        let px = |v: i32| (v.max(0) as f32 * d).round() as u32;
        let bytes = sdl3_sys::pixels::SDL_BYTESPERPIXEL(m.format);
        Self { size: PhysicalSize::new(px(m.w), px(m.h)), bit_depth: u16::from(bytes) * 8, refresh_millihertz: refresh_mhz(m) }
    }
}

fn refresh_mhz(m: &SDL_DisplayMode) -> u32 {
    if m.refresh_rate_numerator > 0 && m.refresh_rate_denominator > 0 {
        (i64::from(m.refresh_rate_numerator) * 1000 / i64::from(m.refresh_rate_denominator)) as u32
    } else {
        (m.refresh_rate.max(0.0) * 1000.0).round() as u32
    }
}

/// A display (SDL's display id).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct MonitorHandle(pub SDL_DisplayID);

impl MonitorHandle {
    /// The display's refresh rate now, in millihertz (`None` when SDL does not know it).
    pub fn refresh_rate_millihertz(&self) -> Option<u32> {
        // SAFETY: a valid display id or 0 (SDL returns NULL for one it does not know)
        let m = unsafe { SDL_GetCurrentDisplayMode(self.0) };
        // SAFETY: a mode SDL owns, read at once
        (!m.is_null()).then(|| refresh_mhz(unsafe { &*m })).filter(|&r| r > 0)
    }

    /// The display's full-screen modes (SDL's list, largest first).
    pub fn video_modes(&self) -> Vec<VideoMode> {
        let mut n = 0;
        // SAFETY: SDL returns an array of `n` mode pointers (freed below) or NULL
        unsafe {
            let list = SDL_GetFullscreenDisplayModes(self.0, &mut n);
            if list.is_null() {
                return Vec::new();
            }
            let out = (0..n.max(0) as usize).filter_map(|i| (*list.add(i)).as_ref()).map(|m| VideoMode::from_sdl(m)).collect();
            sdl3_sys::stdinc::SDL_free(list.cast());
            out
        }
    }

    /// The desktop's own mode (the size the display runs at).
    pub fn desktop_mode(&self) -> Option<VideoMode> {
        // SAFETY: as `refresh_rate_millihertz`
        let m = unsafe { SDL_GetDesktopDisplayMode(self.0) };
        // SAFETY: a mode SDL owns, read at once
        (!m.is_null()).then(|| unsafe { VideoMode::from_sdl(&*m) })
    }

    /// The display's content scale (the system's UI scale for it).
    pub fn content_scale(&self) -> f32 {
        // SAFETY: plain query
        unsafe { SDL_GetDisplayContentScale(self.0) }
    }

    pub fn name(&self) -> String {
        // SAFETY: SDL returns a string it owns, or NULL
        let p = unsafe { SDL_GetDisplayName(self.0) };
        if p.is_null() { String::new() } else { unsafe { std::ffi::CStr::from_ptr(p) }.to_string_lossy().into_owned() }
    }
}

/// The window.
pub struct Window {
    pub(crate) raw: *mut SDL_Window,
    id: WindowId,
    /// iOS: SDL's Metal view over the whole window, whose `CAMetalLayer` wgpu draws on (`raw.rs`)
    #[cfg(target_os = "ios")]
    pub(crate) metal_view: sdl3_sys::metal::SDL_MetalView,
}

// SAFETY: every SDL video call on the window is made from the main thread, which created it (the application's only
// thread that touches the window; wgpu reads the raw handles while creating the surface on that thread too). The
// pointer itself is only an id for SDL.
unsafe impl Send for Window {}
// SAFETY: see `Send`
unsafe impl Sync for Window {}

impl std::fmt::Debug for Window {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Window").field("id", &self.id).finish()
    }
}

impl Window {
    /// The attributes a window starts from (see [`WindowAttributes`]).
    pub fn default_attributes() -> WindowAttributes {
        WindowAttributes::default()
    }

    /// Create the window (SDL's video subsystem is up: [`crate::EventLoop::new`]).
    pub(crate) fn create(attrs: WindowAttributes) -> Result<Self, Error> {
        let title = CString::new(attrs.title.replace('\0', "")).unwrap_or_default();
        let mut flags = SDL_WINDOW_HIGH_PIXEL_DENSITY | SDL_WINDOW_HIDDEN;
        if attrs.resizable {
            flags |= SDL_WINDOW_RESIZABLE;
        }
        // macOS: a window for Metal (without a graphics flag SDL makes it an OpenGL one and loads OpenGL); the surface
        // is wgpu's own layer on the window's content view (`raw.rs`), as before. Elsewhere no flag: wgpu makes the
        // Vulkan / Direct3D / OpenGL surface from the native handles.
        #[cfg(target_os = "macos")]
        {
            flags |= SDL_WINDOW_METAL;
        }
        // iOS: the window is the screen, without the status bar (SDL's view controller also defers the system's edge
        // gestures for such a window, and dims the home indicator); its surface is SDL's Metal view
        #[cfg(target_os = "ios")]
        {
            flags |= SDL_WINDOW_METAL | SDL_WINDOW_FULLSCREEN | SDL_WINDOW_BORDERLESS;
        }
        // Android: the window is the screen too (SDL's activity hides the status and navigation bars, immersive, for a
        // full-screen window); a Vulkan one, so that SDL makes no EGL surface of its own on the native window wgpu draws on
        #[cfg(target_os = "android")]
        {
            flags |= SDL_WINDOW_VULKAN | SDL_WINDOW_FULLSCREEN | SDL_WINDOW_BORDERLESS;
        }
        if attrs.level == WindowLevel::AlwaysOnTop {
            flags |= SDL_WINDOW_ALWAYS_ON_TOP;
        }
        if !attrs.active {
            flags |= SDL_WINDOW_NOT_FOCUSABLE;
        }
        let (lw, lh) = (attrs.inner_size.width.max(1) as i32, attrs.inner_size.height.max(1) as i32);
        // SAFETY: plain SDL calls on the main thread with valid strings; the window is checked before use
        unsafe {
            let activate = if attrs.active { c"1" } else { c"0" };
            sdl3_sys::hints::SDL_SetHint(sdl3_sys::hints::SDL_HINT_WINDOW_ACTIVATE_WHEN_SHOWN, activate.as_ptr());
            sdl3_sys::hints::SDL_SetHint(sdl3_sys::hints::SDL_HINT_WINDOW_ACTIVATE_WHEN_RAISED, activate.as_ptr());
            let raw = SDL_CreateWindow(title.as_ptr(), lw, lh, flags);
            if raw.is_null() {
                return Err(Error(sdl_error()));
            }
            #[cfg(target_os = "ios")]
            let metal_view = {
                let v = sdl3_sys::metal::SDL_Metal_CreateView(raw);
                if v.is_null() {
                    let e = sdl_error();
                    SDL_DestroyWindow(raw);
                    return Err(Error(e));
                }
                v
            };
            let w = Self {
                raw,
                id: WindowId(SDL_GetWindowID(raw).0),
                #[cfg(target_os = "ios")]
                metal_view,
            };
            // a new window is drawn once without being asked (the system's first paint), as is one exposed or resized
            // (`event_loop.rs`): the application's frames ask for the rest
            w.request_redraw();
            // The size is asked in logical units: `lw x lh` times the display scale in pixels. Where SDL's window units
            // are pixels (Windows, X11) that is a larger window at a scale above 1; where they are points (macOS,
            // Wayland) the window units already are the logical ones (the ratio is 1)
            let ratio = f64::from(SDL_GetWindowDisplayScale(raw)) / f64::from(SDL_GetWindowPixelDensity(raw).max(0.01));
            if ratio.is_finite() && (ratio - 1.0).abs() > 0.01 {
                SDL_SetWindowSize(raw, (f64::from(lw) * ratio).round() as i32, (f64::from(lh) * ratio).round() as i32);
            }
            // a resizable window is never smaller than the original's smallest mode, 640 x 480 logical: a front end squeezed
            // below that drew its widgets past the edges. (A 4:3 minimum aspect through SDL_SetWindowAspectRatio crashes the
            // macOS build on a drag, an Objective-C exception out of the resize loop: not used.)
            if attrs.resizable && cfg!(not(any(target_os = "ios", target_os = "android"))) {
                let r = if ratio.is_finite() { ratio } else { 1.0 };
                SDL_SetWindowMinimumSize(raw, (640.0 * r).round() as i32, (480.0 * r).round() as i32);
            }
            if let Some(icon) = &attrs.icon {
                w.set_icon(icon);
            }
            if attrs.fullscreen {
                w.set_fullscreen(true);
            }
            if attrs.visible {
                SDL_ShowWindow(raw);
            }
            // the name boxes and the replay name take SDL's text input; on all the time (a desktop shows no on-screen
            // keyboard for it), so a press's text arrives with the press (`event_loop.rs`). iOS / Android: starting it shows
            // the on-screen keyboard, so there the application switches it ([`Self::set_text_input`])
            #[cfg(not(any(target_os = "ios", target_os = "android")))]
            sdl3_sys::keyboard::SDL_StartTextInput(raw);
            SDL_SyncWindow(raw);
            // HiDPI (GitHub #6, X11 fractional scaling): what SDL reports for the window and its display
            let (mut ww, mut wh) = (0, 0);
            SDL_GetWindowSize(raw, &mut ww, &mut wh);
            let px = w.inner_size();
            let mon = w.current_monitor();
            tracing::info!(
                window_units = format!("{ww}x{wh}").as_str(),
                pixels = format!("{}x{}", px.width, px.height).as_str(),
                pixel_density = w.pixel_density(),
                display_scale = w.scale_factor(),
                content_scale = mon.map_or(0.0, |m| m.content_scale()),
                display = mon.map(|m| m.name()).unwrap_or_default().as_str(),
                desktop = mon.and_then(|m| m.desktop_mode()).map(|m| format!("{}x{}", m.size().width, m.size().height)).unwrap_or_default().as_str(),
                fullscreen = w.is_fullscreen(),
                state = w.fullscreen_state().as_str(),
                "window created"
            );
            Ok(w)
        }
    }

    fn set_icon(&self, icon: &Icon) {
        // SAFETY: the surface borrows `icon.rgba` only for the call; SDL copies it into the window's icon
        unsafe {
            let s = sdl3_sys::surface::SDL_CreateSurfaceFrom(
                icon.width as i32,
                icon.height as i32,
                sdl3_sys::pixels::SDL_PIXELFORMAT_ABGR8888,
                icon.rgba.as_ptr() as *mut _,
                icon.width as i32 * 4,
            );
            if !s.is_null() {
                SDL_SetWindowIcon(self.raw, s);
                sdl3_sys::surface::SDL_DestroySurface(s);
            }
        }
    }

    pub fn id(&self) -> WindowId {
        self.id
    }

    /// Ask for a [`crate::event::WindowEvent::RedrawRequested`] once the pending events are handled.
    pub fn request_redraw(&self) {
        request_redraw_of(self.id.0);
    }

    /// The drawable size in pixels (the surface's size).
    pub fn inner_size(&self) -> PhysicalSize<u32> {
        let (mut w, mut h) = (0, 0);
        // SAFETY: a live window
        unsafe { SDL_GetWindowSizeInPixels(self.raw, &mut w, &mut h) };
        PhysicalSize::new(w.max(0) as u32, h.max(0) as u32)
    }

    /// Text input on / off. On a desktop it is always on (see `create`); on iOS / Android this shows / hides the on-screen keyboard.
    pub fn set_text_input(&self, on: bool) {
        // SAFETY: a live window
        unsafe {
            if on {
                sdl3_sys::keyboard::SDL_StartTextInput(self.raw);
            } else {
                sdl3_sys::keyboard::SDL_StopTextInput(self.raw);
            }
        }
    }

    /// The part of the window that no rounded corner, camera cut-out or home indicator covers, in pixels: `(x, y, width,
    /// height)` from the window's top-left (the whole window on a desktop).
    pub fn safe_area(&self) -> (u32, u32, u32, u32) {
        let mut r = sdl3_sys::rect::SDL_Rect::default();
        let d = self.pixel_density();
        let px = |v: i32| (f64::from(v.max(0)) * d).round() as u32;
        // SAFETY: a live window
        if unsafe { SDL_GetWindowSafeArea(self.raw, &mut r) } && r.w > 0 && r.h > 0 {
            (px(r.x), px(r.y), px(r.w), px(r.h))
        } else {
            let s = self.inner_size();
            (0, 0, s.width, s.height)
        }
    }

    /// The display scale: pixels per logical unit (SDL's window display scale: the pixel density times the system's
    /// content scale).
    pub fn scale_factor(&self) -> f64 {
        // SAFETY: a live window
        let s = unsafe { SDL_GetWindowDisplayScale(self.raw) };
        if s > 0.0 { f64::from(s) } else { 1.0 }
    }

    /// Pixels per SDL window unit (2 on a Retina Mac, 1 where the window units are pixels).
    pub fn pixel_density(&self) -> f64 {
        // SAFETY: a live window
        let d = unsafe { SDL_GetWindowPixelDensity(self.raw) };
        if d > 0.0 { f64::from(d) } else { 1.0 }
    }

    pub fn set_title(&self, t: &str) {
        let t = CString::new(t.replace('\0', "")).unwrap_or_default();
        // SAFETY: a live window and a valid string
        unsafe { SDL_SetWindowTitle(self.raw, t.as_ptr()) };
    }

    /// Show or hide the system pointer while it is over the window (SDL's cursor; a pointer outside the window is the
    /// desktop's).
    pub fn set_cursor_visible(&self, visible: bool) {
        // SAFETY: plain SDL calls on the main thread
        unsafe {
            if visible {
                sdl3_sys::mouse::SDL_ShowCursor();
            } else {
                sdl3_sys::mouse::SDL_HideCursor();
            }
        }
    }

    pub fn is_minimized(&self) -> Option<bool> {
        // SAFETY: a live window
        Some(unsafe { SDL_GetWindowFlags(self.raw) }.0 & SDL_WINDOW_MINIMIZED.0 != 0)
    }

    /// The display the window is on.
    pub fn current_monitor(&self) -> Option<MonitorHandle> {
        // SAFETY: a live window
        let d = unsafe { SDL_GetDisplayForWindow(self.raw) };
        (d.0 != 0).then_some(MonitorHandle(d))
    }

    /// **Borderless desktop full screen** on / off: the window covers its display at the desktop's own mode (SDL's
    /// full-screen mode NULL; no video-mode switch). On macOS that is the system's own full screen (a Space of its own,
    /// what the green button and Cmd+Ctrl+F do). `false` when SDL refused.
    pub fn set_fullscreen(&self, on: bool) -> bool {
        // iOS / Android: the window is the screen, always (`create`)
        if cfg!(any(target_os = "ios", target_os = "android")) {
            return true;
        }
        // SAFETY: a live window
        unsafe {
            if on {
                SDL_SetWindowFullscreenMode(self.raw, std::ptr::null());
            }
            SDL_SetWindowFullscreen(self.raw, on)
        }
    }

    /// Diagnostics of the window's full screen for the log: SDL's flags, and on macOS the app's and the NSWindow's own state
    /// (active, visible, key, the style mask's full-screen bit, the collection behaviour).
    pub fn fullscreen_state(&self) -> String {
        // SAFETY: a live window
        let flags = unsafe { SDL_GetWindowFlags(self.raw) }.0;
        #[cfg_attr(not(target_os = "macos"), allow(unused_mut))] // only the macOS block below appends
        let mut s = format!("sdl_fullscreen={} sdl_hidden={} sdl_focus={}", flags & SDL_WINDOW_FULLSCREEN.0 != 0, flags & SDL_WINDOW_HIDDEN.0 != 0, flags & sdl3_sys::video::SDL_WINDOW_INPUT_FOCUS.0 != 0);
        #[cfg(target_os = "macos")]
        {
            use objc2::msg_send;
            use objc2::runtime::{AnyClass, AnyObject};
            // SAFETY: plain getters on the main thread on SDL's NSWindow and the shared NSApplication
            unsafe {
                let props = SDL_GetWindowProperties(self.raw);
                let nswindow = sdl3_sys::properties::SDL_GetPointerProperty(props, sdl3_sys::video::SDL_PROP_WINDOW_COCOA_WINDOW_POINTER, std::ptr::null_mut()) as *mut AnyObject;
                if let Some(app) = AnyClass::get(c"NSApplication").and_then(|c| { let a: *mut AnyObject = msg_send![c, sharedApplication]; a.as_ref() }) {
                    let active: bool = msg_send![app, isActive];
                    let running: bool = msg_send![app, isRunning];
                    let policy: isize = msg_send![app, activationPolicy];
                    s += &format!(" app_active={active} app_running={running} app_policy={policy}");
                }
                if let Some(w) = nswindow.as_ref() {
                    let visible: bool = msg_send![w, isVisible];
                    let key: bool = msg_send![w, isKeyWindow];
                    let mask: usize = msg_send![w, styleMask];
                    let behaviour: usize = msg_send![w, collectionBehavior];
                    s += &format!(" ns_visible={visible} ns_key={key} ns_fullscreen={} ns_behaviour={behaviour:#x}", mask & (1 << 14) != 0);
                }
            }
        }
        s
    }

    /// Whether the window is full screen now (any way it got there).
    pub fn is_fullscreen(&self) -> bool {
        // SAFETY: a live window
        unsafe { SDL_GetWindowFlags(self.raw) }.0 & SDL_WINDOW_FULLSCREEN.0 != 0
    }
}

impl Drop for Window {
    fn drop(&mut self) {
        // SAFETY: the window is live until here and destroyed once
        unsafe {
            sdl3_sys::keyboard::SDL_StopTextInput(self.raw);
            #[cfg(target_os = "ios")]
            sdl3_sys::metal::SDL_Metal_DestroyView(self.metal_view);
            SDL_DestroyWindow(self.raw);
        }
    }
}
