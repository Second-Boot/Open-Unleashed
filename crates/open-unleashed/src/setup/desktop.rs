//! **PLATFORM GLUE** (macOS, Windows, Linux): the setup screen's pickers on a desktop — SDL's file dialogs
//! (`SDL_ShowOpenFileDialog` / `SDL_ShowOpenFolderDialog`: an `NSOpenPanel` on macOS, the common item dialog on Windows,
//! the desktop portal or zenity on Linux). The dialog answers through a callback (on some systems on another thread,
//! on Linux while the screen's loop pumps SDL's events); its answer goes into a queue the screen takes each frame, as on
//! Android and iOS. The picked path is imported in place, as a drop on the window is.
//!
//! A Linux desktop with neither a portal nor zenity has no dialog: the first failed pick says so ("no picker here") and the
//! buttons are hidden from then on ([`available`]); the drop and the network stay.

use super::model::Msg;
use nfs_window::sdl3_sys::dialog::{SDL_DialogFileFilter, SDL_ShowOpenFileDialog, SDL_ShowOpenFolderDialog};
use std::ffi::{CStr, c_char, c_int, c_void};
use std::sync::Mutex;
use std::sync::atomic::{AtomicBool, Ordering};

static RESULTS: Mutex<Vec<Msg>> = Mutex::new(Vec::new());
/// false once a dialog could not be shown on this machine
static AVAILABLE: AtomicBool = AtomicBool::new(true);

fn push(m: Msg) {
    if let Ok(mut q) = RESULTS.lock() {
        q.push(m);
    }
}

/// What the dialogs answered since the last frame.
pub fn take_results() -> Vec<Msg> {
    RESULTS.lock().map(|mut q| std::mem::take(&mut *q)).unwrap_or_default()
}

/// Whether the pickers are offered (both, or neither: SDL has the two or none).
pub fn available() -> bool {
    AVAILABLE.load(Ordering::Relaxed)
}

unsafe extern "C" fn answered(_userdata: *mut c_void, filelist: *const *const c_char, _filter: c_int) {
    if filelist.is_null() {
        // SAFETY: SDL_GetError returns SDL's own NUL-terminated string
        let why = unsafe { CStr::from_ptr(nfs_window::sdl3_sys::error::SDL_GetError()) }.to_string_lossy().into_owned();
        tracing::warn!(error = %why, "setup: the system's file dialog could not be shown");
        // SDL's words for "neither a portal nor zenity" (`SDL_unixdialog.c`); any other failure may pass, so the buttons stay
        if why.contains("driver unsupported") {
            AVAILABLE.store(false, Ordering::Relaxed);
            push(Msg::PickFailed(3));
        } else {
            push(Msg::PickFailed(5));
        }
        return;
    }
    // SAFETY: a non-null list is SDL's NULL-terminated array of UTF-8 paths, valid during the callback
    let first = unsafe { *filelist };
    if first.is_null() {
        push(Msg::PickCancelled);
        return;
    }
    let p = super::path_of(unsafe { CStr::from_ptr(first) });
    tracing::info!(path = %p.display(), "setup: picked");
    push(Msg::Picked(p, None));
}

/// The file dialog's filter: SDL keeps the pointer until the dialog has answered, so it lives for the whole run.
struct Filters([SDL_DialogFileFilter; 1]);
// SAFETY: two pointers to static C strings, never written
unsafe impl Sync for Filters {}
static FILTERS: Filters = Filters([SDL_DialogFileFilter { name: c"ZIP / ISO".as_ptr(), pattern: c"zip;iso".as_ptr() }]);

/// Opens the system's dialog for a file (`folder` false: a ZIP / ISO) or a folder; the answer comes through [`take_results`].
pub fn pick(folder: bool) {
    // SAFETY: the callback and the static filter outlive the dialog; the window is left unset (the dialog is the system's own
    // window; SDL takes a null window)
    unsafe {
        if folder {
            SDL_ShowOpenFolderDialog(Some(answered), std::ptr::null_mut(), std::ptr::null_mut(), std::ptr::null(), false);
        } else {
            let f = &FILTERS.0;
            SDL_ShowOpenFileDialog(Some(answered), std::ptr::null_mut(), std::ptr::null_mut(), f.as_ptr(), f.len() as c_int, std::ptr::null(), false);
        }
    }
}
