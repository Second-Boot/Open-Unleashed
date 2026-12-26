//! The native handles of the window, from SDL's window properties, for wgpu's surface (raw-window-handle 0.6):
//! macOS the NSWindow's content view (wgpu puts its own `CAMetalLayer` on it, raw-window-metal's sublayer), Windows the
//! HWND, X11 the window and the Xlib display, Wayland the `wl_surface` and the `wl_display`, iOS SDL's Metal view, Android the
//! `ANativeWindow` of SDL's surface view (a new one after the background: SDL's property follows it, so a surface made again
//! from the window takes the new one).

use crate::window::Window;
use raw_window_handle::{DisplayHandle, HandleError, HasDisplayHandle, HasWindowHandle, RawDisplayHandle, RawWindowHandle, WindowHandle};
#[allow(unused_imports)]
use sdl3_sys::properties::{SDL_GetNumberProperty, SDL_GetPointerProperty};
#[allow(unused_imports)]
use sdl3_sys::video::*;
#[allow(unused_imports)]
use std::ptr::NonNull;

impl Window {
    fn props(&self) -> sdl3_sys::properties::SDL_PropertiesID {
        // SAFETY: a live window
        unsafe { SDL_GetWindowProperties(self.raw) }
    }

    #[allow(dead_code)]
    fn video_driver() -> String {
        // SAFETY: SDL returns a static string or NULL
        let p = unsafe { SDL_GetCurrentVideoDriver() };
        if p.is_null() { String::new() } else { unsafe { std::ffi::CStr::from_ptr(p) }.to_string_lossy().into_owned() }
    }

    fn raw_window(&self) -> Result<RawWindowHandle, HandleError> {
        let props = self.props();
        #[cfg(target_os = "macos")]
        {
            use objc2::msg_send;
            use objc2::runtime::AnyObject;
            // SAFETY: SDL's NSWindow for this window; `contentView` is a plain getter on the main thread
            let nswindow = unsafe { SDL_GetPointerProperty(props, SDL_PROP_WINDOW_COCOA_WINDOW_POINTER, std::ptr::null_mut()) } as *mut AnyObject;
            let Some(nswindow) = NonNull::new(nswindow) else { return Err(HandleError::Unavailable) };
            let view: *mut AnyObject = unsafe { msg_send![nswindow.as_ref(), contentView] };
            let view = NonNull::new(view.cast()).ok_or(HandleError::Unavailable)?;
            return Ok(RawWindowHandle::AppKit(raw_window_handle::AppKitWindowHandle::new(view)));
        }
        #[cfg(windows)]
        {
            // SAFETY: SDL's HWND / HINSTANCE for this window
            let hwnd = unsafe { SDL_GetPointerProperty(props, SDL_PROP_WINDOW_WIN32_HWND_POINTER, std::ptr::null_mut()) } as isize;
            let hinstance = unsafe { SDL_GetPointerProperty(props, SDL_PROP_WINDOW_WIN32_INSTANCE_POINTER, std::ptr::null_mut()) } as isize;
            let hwnd = std::num::NonZeroIsize::new(hwnd).ok_or(HandleError::Unavailable)?;
            let mut h = raw_window_handle::Win32WindowHandle::new(hwnd);
            h.hinstance = std::num::NonZeroIsize::new(hinstance);
            return Ok(RawWindowHandle::Win32(h));
        }
        #[cfg(target_os = "ios")]
        {
            // SDL's Metal view (its layer is a `CAMetalLayer`, which wgpu takes as it is)
            let _ = props;
            let view = NonNull::new(self.metal_view.cast()).ok_or(HandleError::Unavailable)?;
            return Ok(RawWindowHandle::UiKit(raw_window_handle::UiKitWindowHandle::new(view)));
        }
        #[cfg(target_os = "android")]
        {
            // SAFETY: SDL's ANativeWindow for this window (NULL while the activity has no surface: in the background)
            let w = unsafe { SDL_GetPointerProperty(props, SDL_PROP_WINDOW_ANDROID_WINDOW_POINTER, std::ptr::null_mut()) };
            let w = NonNull::new(w).ok_or(HandleError::Unavailable)?;
            return Ok(RawWindowHandle::AndroidNdk(raw_window_handle::AndroidNdkWindowHandle::new(w)));
        }
        #[cfg(all(unix, not(any(target_os = "macos", target_os = "ios", target_os = "android"))))]
        {
            if Self::video_driver() == "wayland" {
                // SAFETY: SDL's wl_surface for this window
                let s = unsafe { SDL_GetPointerProperty(props, SDL_PROP_WINDOW_WAYLAND_SURFACE_POINTER, std::ptr::null_mut()) };
                let s = NonNull::new(s).ok_or(HandleError::Unavailable)?;
                return Ok(RawWindowHandle::Wayland(raw_window_handle::WaylandWindowHandle::new(s)));
            }
            // SAFETY: SDL's X11 window number for this window
            let xw = unsafe { SDL_GetNumberProperty(props, SDL_PROP_WINDOW_X11_WINDOW_NUMBER, 0) };
            if xw == 0 {
                return Err(HandleError::Unavailable);
            }
            return Ok(RawWindowHandle::Xlib(raw_window_handle::XlibWindowHandle::new(xw as std::ffi::c_ulong)));
        }
        #[allow(unreachable_code)]
        {
            let _ = props;
            Err(HandleError::NotSupported)
        }
    }

    fn raw_display(&self) -> Result<RawDisplayHandle, HandleError> {
        #[cfg(target_os = "macos")]
        {
            return Ok(RawDisplayHandle::AppKit(raw_window_handle::AppKitDisplayHandle::new()));
        }
        #[cfg(windows)]
        {
            return Ok(RawDisplayHandle::Windows(raw_window_handle::WindowsDisplayHandle::new()));
        }
        #[cfg(target_os = "ios")]
        {
            return Ok(RawDisplayHandle::UiKit(raw_window_handle::UiKitDisplayHandle::new()));
        }
        #[cfg(target_os = "android")]
        {
            return Ok(RawDisplayHandle::Android(raw_window_handle::AndroidDisplayHandle::new()));
        }
        #[cfg(all(unix, not(any(target_os = "macos", target_os = "ios", target_os = "android"))))]
        {
            let props = self.props();
            if Self::video_driver() == "wayland" {
                // SAFETY: SDL's wl_display
                let d = unsafe { SDL_GetPointerProperty(props, SDL_PROP_WINDOW_WAYLAND_DISPLAY_POINTER, std::ptr::null_mut()) };
                let d = NonNull::new(d).ok_or(HandleError::Unavailable)?;
                return Ok(RawDisplayHandle::Wayland(raw_window_handle::WaylandDisplayHandle::new(d)));
            }
            // SAFETY: SDL's Xlib display and screen
            let d = unsafe { SDL_GetPointerProperty(props, SDL_PROP_WINDOW_X11_DISPLAY_POINTER, std::ptr::null_mut()) };
            let screen = unsafe { SDL_GetNumberProperty(props, SDL_PROP_WINDOW_X11_SCREEN_NUMBER, 0) };
            return Ok(RawDisplayHandle::Xlib(raw_window_handle::XlibDisplayHandle::new(NonNull::new(d), screen as i32)));
        }
        #[allow(unreachable_code)]
        Err(HandleError::NotSupported)
    }
}

impl HasWindowHandle for Window {
    fn window_handle(&self) -> Result<WindowHandle<'_>, HandleError> {
        let raw = self.raw_window()?;
        // SAFETY: the handle stays valid for as long as the window, which the borrow ties it to
        Ok(unsafe { WindowHandle::borrow_raw(raw) })
    }
}

impl HasDisplayHandle for Window {
    fn display_handle(&self) -> Result<DisplayHandle<'_>, HandleError> {
        let raw = self.raw_display()?;
        // SAFETY: the display connection is SDL's and lives as long as its video subsystem, longer than the window
        Ok(unsafe { DisplayHandle::borrow_raw(raw) })
    }
}
