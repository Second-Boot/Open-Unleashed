//! **PLATFORM GLUE** (iOS): what the setup screen needs of UIKit, called from Rust through `objc2` (all of it on the main thread,
//! where the screen's loop runs inside `SDL_RunApp`'s main function):
//!
//! * **The system's picker** (`UIDocumentPickerViewController`, opened in place, not copied): a ZIP / ISO (`public.zip-archive`,
//!   `public.iso-image`, `public.disk-image`, `public.data` for a file the system types as nothing better) or a folder
//!   (`public.folder`). The picked URL is security-scoped: its access is started on the pick and kept until the next pick or the
//!   end of the screen ([`stop_access`]); the import reads the path in place (`nfs_transfer::dataset::open_any`), nothing is copied
//!   first. The delegate is a class defined at run time; its answers go into a queue the screen takes each frame, as on Android.
//! * **The device's name**: `UIDevice.currentDevice.name` (iOS 16+ gives the model's name, "iPhone", without a special
//!   entitlement: that is what the screen shows).
//!
//! The announcement on the network is `dnssd.rs`.

use super::model::Msg;
use objc2::rc::{Allocated, Retained};
use objc2::runtime::{AnyClass, AnyObject, AnyProtocol, NSObject, NSObjectProtocol};
use objc2::{AnyThread, ClassType, MainThreadMarker, define_class, msg_send};
use std::cell::RefCell;
use std::ffi::{CStr, c_char};
use std::sync::Mutex;

// `UTType` (iOS 14+)
#[link(name = "UniformTypeIdentifiers", kind = "framework")]
unsafe extern "C" {}

static RESULTS: Mutex<Vec<Msg>> = Mutex::new(Vec::new());

thread_local! {
    /// the picker's delegate (the picker holds it weakly) and the picked URL whose security-scoped access is open
    static DELEGATE: RefCell<Option<Retained<PickerDelegate>>> = const { RefCell::new(None) };
    static ACCESS: RefCell<Option<(Retained<AnyObject>, bool)>> = const { RefCell::new(None) };
}

fn push(m: Msg) {
    RESULTS.lock().unwrap_or_else(|e| e.into_inner()).push(m);
}

define_class!(
    // SAFETY: NSObject has no subclassing requirements; the class has no Drop
    #[unsafe(super(NSObject))]
    #[name = "OUSetupPickerDelegate"]
    struct PickerDelegate;

    impl PickerDelegate {
        #[unsafe(method(documentPicker:didPickDocumentsAtURLs:))]
        fn did_pick(&self, _picker: *mut AnyObject, urls: *mut AnyObject) {
            picked(urls);
        }

        #[unsafe(method(documentPickerWasCancelled:))]
        fn was_cancelled(&self, _picker: *mut AnyObject) {
            push(Msg::PickCancelled);
        }
    }

    unsafe impl NSObjectProtocol for PickerDelegate {}
);

impl PickerDelegate {
    fn new() -> Retained<Self> {
        let cls = Self::class();
        // the picker asks its delegate by selector; the conformance is declared too, for any check by protocol
        if let Some(p) = AnyProtocol::get(c"UIDocumentPickerDelegate") {
            // SAFETY: our own class, a protocol of the runtime; adding twice is refused harmlessly
            unsafe { objc2::ffi::class_addProtocol((cls as *const AnyClass).cast_mut(), p) };
        }
        let this = Self::alloc().set_ivars(());
        // SAFETY: NSObject's init
        unsafe { msg_send![super(this), init] }
    }
}

fn nsstring(s: &CStr) -> *mut AnyObject {
    // SAFETY: a NUL-terminated UTF-8 string; an autoreleased NSString comes back
    unsafe { msg_send![objc2::class!(NSString), stringWithUTF8String: s.as_ptr()] }
}

/// The delegate's answer: the first URL, its access opened, its path to the import.
fn picked(urls: *mut AnyObject) {
    stop_access();
    // SAFETY: an NSArray of NSURL from UIKit, on the main thread
    let url: *mut AnyObject = unsafe { msg_send![urls, firstObject] };
    let Some(url) = (unsafe { Retained::retain(url) }) else {
        push(Msg::PickCancelled);
        return;
    };
    // SAFETY: NSURL's methods
    let ok: bool = unsafe { msg_send![&*url, startAccessingSecurityScopedResource] };
    let fsr: *const c_char = unsafe { msg_send![&*url, fileSystemRepresentation] };
    let path = (!fsr.is_null()).then(|| unsafe { CStr::from_ptr(fsr) }.to_string_lossy().into_owned());
    ACCESS.with(|a| *a.borrow_mut() = Some((url, ok)));
    match path {
        Some(p) => {
            tracing::info!(path = p.as_str(), scoped = ok, "setup: picked");
            push(Msg::Picked(p.into(), None));
        }
        None => push(Msg::PickFailed(2)),
    }
}

/// Which pickers there are: both (`UIDocumentPickerViewController` is on every supported iOS).
pub(crate) fn pickers() -> (bool, bool) {
    (true, true)
}

/// Shows the system's picker over the screen's window (`view`: the window's `UIView`).
pub(crate) fn pick(view: *mut AnyObject, dir: bool) {
    stop_access();
    if !present(view, dir) {
        push(Msg::PickFailed(3));
    }
}

fn present(view: *mut AnyObject, dir: bool) -> bool {
    let Some(_mtm) = MainThreadMarker::new() else { return false };
    let Some(utt) = AnyClass::get(c"UTType") else { return false };
    let ids: &[&CStr] = if dir { &[c"public.folder"] } else { &[c"public.zip-archive", c"public.iso-image", c"public.disk-image", c"public.data"] };
    // SAFETY (the block below): UIKit's and Foundation's methods with their own argument types, on the main thread
    unsafe {
        let types: Vec<*mut AnyObject> = ids
            .iter()
            .map(|id| -> *mut AnyObject { msg_send![utt, typeWithIdentifier: nsstring(id)] })
            .filter(|t| !t.is_null())
            .collect();
        if types.is_empty() || view.is_null() {
            return false;
        }
        let arr: *mut AnyObject = msg_send![objc2::class!(NSArray), arrayWithObjects: types.as_ptr(), count: types.len()];
        let a: Allocated<AnyObject> = msg_send![objc2::class!(UIDocumentPickerViewController), alloc];
        let picker: Option<Retained<AnyObject>> = msg_send![a, initForOpeningContentTypes: arr, asCopy: false];
        let Some(picker) = picker else { return false };
        let d = PickerDelegate::new();
        let _: () = msg_send![&*picker, setDelegate: &*d];
        let _: () = msg_send![&*picker, setAllowsMultipleSelection: false];
        DELEGATE.with(|c| *c.borrow_mut() = Some(d));
        let window: *mut AnyObject = msg_send![view, window];
        if window.is_null() {
            return false;
        }
        let mut vc: *mut AnyObject = msg_send![window, rootViewController];
        if vc.is_null() {
            return false;
        }
        // over whatever is already shown
        loop {
            let top: *mut AnyObject = msg_send![vc, presentedViewController];
            if top.is_null() {
                break;
            }
            vc = top;
        }
        let none: Option<&block2::Block<dyn Fn()>> = None;
        let _: () = msg_send![vc, presentViewController: &*picker, animated: true, completion: none];
    }
    true
}

/// The picker's answers since the last call.
pub(crate) fn take_results() -> Vec<Msg> {
    std::mem::take(&mut *RESULTS.lock().unwrap_or_else(|e| e.into_inner()))
}

/// Ends the access to the last picked file / folder (once its import is over: the next pick or the end of the screen).
pub(crate) fn stop_access() {
    if let Some((url, ok)) = ACCESS.with(|a| a.borrow_mut().take())
        && ok
    {
        // SAFETY: the URL whose access `picked` started
        let _: () = unsafe { msg_send![&*url, stopAccessingSecurityScopedResource] };
    }
}

#[link(name = "Foundation", kind = "framework")]
unsafe extern "C" {
    static NSURLIsExcludedFromBackupKey: *mut AnyObject;
}

/// PLATFORM GLUE: the installed game data (about 510 MB the player can bring again) is left out of the device's iCloud /
/// computer backups (`NSURLIsExcludedFromBackupKey` on its folder: Apple's rule for re-creatable data). A failure is logged only.
pub(crate) fn exclude_from_backup(dir: &std::path::Path) {
    let Ok(c) = std::ffi::CString::new(dir.as_os_str().as_encoded_bytes()) else { return };
    // SAFETY: Foundation calls with live arguments; every object is autoreleased or a constant, nothing is kept
    let ok: bool = unsafe {
        let path: *mut AnyObject = msg_send![objc2::class!(NSString), stringWithUTF8String: c.as_ptr()];
        if path.is_null() {
            return;
        }
        let url: *mut AnyObject = msg_send![objc2::class!(NSURL), fileURLWithPath: path, isDirectory: true];
        let yes: *mut AnyObject = msg_send![objc2::class!(NSNumber), numberWithBool: true];
        if url.is_null() || yes.is_null() {
            return;
        }
        let mut err: *mut AnyObject = std::ptr::null_mut();
        msg_send![url, setResourceValue: yes, forKey: NSURLIsExcludedFromBackupKey, error: &mut err]
    };
    if ok {
        tracing::info!(dir = %dir.display(), "setup: the game data is left out of the backups");
    } else {
        tracing::warn!(dir = %dir.display(), "setup: the game data could not be left out of the backups");
    }
}

/// The first of `NSLocale.preferredLanguages` ("ru-RU", "en-GB" ...): the player's language list, whatever languages the
/// bundle declares (Foundation, any thread).
pub(crate) fn preferred_language() -> Option<String> {
    // SAFETY: NSLocale's class method and NSArray / NSString reads; the UTF-8 copy is made before the autoreleased string can go
    unsafe {
        let list: *mut AnyObject = msg_send![objc2::class!(NSLocale), preferredLanguages];
        if list.is_null() {
            return None;
        }
        let first: *mut AnyObject = msg_send![list, firstObject];
        if first.is_null() {
            return None;
        }
        let s: *const c_char = msg_send![first, UTF8String];
        (!s.is_null()).then(|| CStr::from_ptr(s).to_string_lossy().trim().to_string()).filter(|s| !s.is_empty())
    }
}

/// `UIDevice.currentDevice.name` (main thread only; `None` elsewhere).
pub(crate) fn device_name() -> Option<String> {
    MainThreadMarker::new()?;
    // SAFETY: UIDevice's methods on the main thread; the UTF-8 copy is made before the autoreleased string can go
    unsafe {
        let dev: *mut AnyObject = msg_send![objc2::class!(UIDevice), currentDevice];
        if dev.is_null() {
            return None;
        }
        let name: *mut AnyObject = msg_send![dev, name];
        if name.is_null() {
            return None;
        }
        let s: *const c_char = msg_send![name, UTF8String];
        (!s.is_null()).then(|| CStr::from_ptr(s).to_string_lossy().trim().to_string()).filter(|s| !s.is_empty())
    }
}
