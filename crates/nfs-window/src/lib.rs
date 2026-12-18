//! **PLATFORM GLUE** (not the original's: its window is a Win32 window, `nfs5.exe` 0x53BB00, and its input DirectInput /
//! the window's message queue): the port's one window, its event loop and its keyboard / mouse / text input, on SDL3's
//! video subsystem. The same SDL that reads the pads (`nfs-input`) owns the loop, so one pump serves both
//! (`ApplicationHandler::sdl_event` hands the non-window events on).
//!
//! The shapes are the ones the application was written against (a window event enum, physical keys, an application
//! handler with `resumed` / `window_event` / `device_event` / `exiting`), so the game code keeps reading the same events:
//! * sizes in **pixels** ([`dpi::PhysicalSize`]); [`window::Window::scale_factor`] is SDL's display scale (pixels per
//!   logical unit: 2 on a Retina Mac, 1.5 at 150 % on Windows or under X11 / Wayland fractional scaling); the pointer's
//!   position is in pixels too;
//! * keys by position ([`keyboard::KeyCode`] = SDL scancodes), the logical key of a press from SDL's text input for
//!   that press ([`event::KeyEvent::logical_key`]);
//! * a redraw asked for with [`window::Window::request_redraw`] arrives as [`event::WindowEvent::RedrawRequested`]
//!   once the pending events are handled, as often as the application asks (the loop never blocks while one is due).

pub mod dpi;
pub mod event;
pub mod event_loop;
pub mod keyboard;
mod raw;
pub mod window;

pub use event_loop::{ActiveEventLoop, ApplicationHandler, EventLoop, EventLoopOptions};
#[cfg(target_os = "ios")]
pub use event_loop::{run_main, spawned};
pub use sdl3_sys;
pub use window::{Window, WindowAttributes, WindowId};

/// SDL's last error message.
pub(crate) fn sdl_error() -> String {
    // SAFETY: SDL_GetError returns a valid NUL-terminated string (possibly empty)
    unsafe { std::ffi::CStr::from_ptr(sdl3_sys::error::SDL_GetError()) }.to_string_lossy().into_owned()
}

/// An SDL call that failed.
#[derive(Debug, Clone)]
pub struct Error(pub String);

impl std::fmt::Display for Error {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(&self.0)
    }
}

impl std::error::Error for Error {}
