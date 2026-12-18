//! **PLATFORM GLUE** (Android): the two things the setup screen cannot do from Rust, done by the activity (`UnleashedActivity.java`)
//! and reached with SDL's own message channel, so no JNI string or class calls are needed here:
//!
//! * **The system's picker** (Storage Access Framework): `SDL_SendAndroidMessage(0x8001 | 0x8002)` makes the activity start
//!   `ACTION_OPEN_DOCUMENT` (a ZIP / ISO) or `ACTION_OPEN_DOCUMENT_TREE` (a folder). The answer comes back through
//!   `nativePicked(kind, value)`: a file as a detached descriptor (the import reads through it; re-opening `/proc/self/fd/N` is refused), a folder as a copy the
//!   activity made of just the game's folders into `NFS_SETUP_TMP` (a `content://` tree has no paths to read).
//! * **The announcement on the network**: `NsdManager` (the activity registers `_openunleashed._tcp` with the receiver's port: message
//!   `0x8004`, stop `0x8005`) instead of `mdns-sd`. Why: the system's own mDNS responder already owns UDP 5353 on current Android, so a
//!   second one in the app is fragile; `mdns-sd` also needs a `WifiManager.MulticastLock` taken through JNI first, while `NsdManager`
//!   needs nothing of that, is the API Android TV expects, and publishes the same DNS-SD record (service type, port, TXT `v` / `name`)
//!   a sender's `mdns-sd` browse reads. The TCP side is unchanged.

use super::model::{Fail, Msg};
use std::ffi::c_void;
use std::sync::Mutex;
use std::sync::atomic::{AtomicI32, Ordering};

const MSG_PICK_FILE: u32 = 0x8001;
const MSG_PICK_DIR: u32 = 0x8002;
const MSG_NSD_START: u32 = 0x8004;
const MSG_NSD_STOP: u32 = 0x8005;

static RESULTS: Mutex<Vec<Msg>> = Mutex::new(Vec::new());
/// the activity's answer to the announcement: -1 not yet, 0 failed, 1 registered
static NSD: AtomicI32 = AtomicI32::new(-1);

fn send(cmd: u32, param: i32) -> bool {
    // SAFETY: SDL's own call; the commands are the activity's custom ones (>= 0x8000)
    unsafe { nfs_window::sdl3_sys::system::SDL_SendAndroidMessage(cmd, param) }
}

/// Which pickers the device has (the activity checked that an activity resolves each intent: many TVs have none).
pub(crate) fn pickers() -> (bool, bool) {
    let on = |k: &str| std::env::var(k).is_ok_and(|v| v == "1");
    (on("NFS_SETUP_PICK_FILE"), on("NFS_SETUP_PICK_DIR"))
}

pub(crate) fn pick(dir: bool) {
    if !send(if dir { MSG_PICK_DIR } else { MSG_PICK_FILE }, 0) {
        RESULTS.lock().unwrap_or_else(|e| e.into_inner()).push(Msg::PickFailed(3));
    }
}

/// The picker's answers since the last call.
pub(crate) fn take_results() -> Vec<Msg> {
    std::mem::take(&mut *RESULTS.lock().unwrap_or_else(|e| e.into_inner()))
}

pub(crate) struct Announce;

impl Drop for Announce {
    fn drop(&mut self) {
        send(MSG_NSD_STOP, 0);
    }
}

/// Registers the service through `NsdManager`; waits up to two seconds for the system's answer.
pub(crate) fn announce(port: u16) -> Option<Announce> {
    NSD.store(-1, Ordering::SeqCst);
    if !send(MSG_NSD_START, i32::from(port)) {
        return None;
    }
    for _ in 0..40 {
        match NSD.load(Ordering::SeqCst) {
            1 => return Some(Announce),
            0 => return None,
            _ => std::thread::sleep(std::time::Duration::from_millis(50)),
        }
    }
    // no answer in time: the screen then says it is not announced and shows the address
    send(MSG_NSD_STOP, 0);
    None
}

/// The activity's answer to a picker: `kind` 0 cancelled, 1 a file (`value` = its descriptor), 2 a folder copied into `NFS_SETUP_TMP`,
/// 3 not enough space (`value` = MB needed), 4 failed (`value` = a code), 5 progress of the folder copy (`value` = per mille).
///
/// # Safety
/// Called by the JVM only, with a live `JNIEnv*` and the class (neither is used).
#[unsafe(no_mangle)]
pub unsafe extern "system" fn Java_com_fussraider_openunleashed_UnleashedActivity_nativePicked(_env: *mut c_void, _cls: *mut c_void, kind: i32, value: i32) {
    let m = match kind {
        0 => Msg::PickCancelled,
        1 => Msg::Picked(format!("/proc/self/fd/{value}").into(), None),
        2 => match std::env::var_os("NFS_SETUP_TMP") {
            Some(d) => Msg::Picked(std::path::PathBuf::from(&d), Some(std::path::PathBuf::from(d))),
            None => Msg::PickFailed(4),
        },
        3 => Msg::Failed(Fail::NoSpace { need: (value.max(0) as u64) << 20, have: super::space::free_bytes(&super::space::install_dir()).unwrap_or(0) }),
        5 => Msg::PickProgress(value.clamp(0, 1000) as u32),
        _ => Msg::PickFailed(value.clamp(1, 4) as u32),
    };
    RESULTS.lock().unwrap_or_else(|e| e.into_inner()).push(m);
}

/// The activity's answer to the announcement: 1 registered, 0 failed.
///
/// # Safety
/// Called by the JVM only (nothing of the arguments is used).
#[unsafe(no_mangle)]
pub unsafe extern "system" fn Java_com_fussraider_openunleashed_UnleashedActivity_nativeNsd(_env: *mut c_void, _cls: *mut c_void, ok: i32) {
    NSD.store(ok, Ordering::SeqCst);
}
