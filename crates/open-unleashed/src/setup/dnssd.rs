//! **PLATFORM GLUE** (iOS): the announcement of the receiver on the network through the system's own DNS-SD service (`dns_sd.h`,
//! `DNSServiceRegister` of libSystem) instead of `mdns-sd`. Why: a raw multicast socket on UDP 5353 needs the restricted
//! `com.apple.developer.networking.multicast` entitlement on iOS, while the system's responder publishes for the app with only
//! `NSBonjourServices` / `NSLocalNetworkUsageDescription` in its Info.plist. The record is the one `nfs_transfer::discovery`
//! publishes on the desktops (service `_openunleashed._tcp`, the instance named after the device, TXT `v` / `name`), so a
//! sender's `mdns-sd` browse finds it the same way. Built on macOS too, for its test only.

use std::ffi::{CString, c_char, c_void};
use std::sync::atomic::{AtomicI32, Ordering};

type DNSServiceRef = *mut c_void;
type DNSServiceRegisterReply = unsafe extern "C" fn(DNSServiceRef, u32, i32, *const c_char, *const c_char, *const c_char, *mut c_void);

const NO_ERROR: i32 = 0;
/// `kDNSServiceErr_PolicyDenied`: the player said no to the local network (iOS 14+)
const POLICY_DENIED: i32 = -65570;

// libSystem's DNS-SD client (`/usr/include/dns_sd.h`): nothing to link besides libSystem itself
unsafe extern "C" {
    #[allow(clippy::too_many_arguments)]
    fn DNSServiceRegister(
        sd_ref: *mut DNSServiceRef,
        flags: u32,
        interface_index: u32,
        name: *const c_char,
        regtype: *const c_char,
        domain: *const c_char,
        host: *const c_char,
        port: u16,
        txt_len: u16,
        txt_record: *const c_void,
        callback: Option<DNSServiceRegisterReply>,
        context: *mut c_void,
    ) -> i32;
    fn DNSServiceRefSockFD(sd_ref: DNSServiceRef) -> i32;
    fn DNSServiceProcessResult(sd_ref: DNSServiceRef) -> i32;
    fn DNSServiceRefDeallocate(sd_ref: DNSServiceRef);
}

/// The registration's answer, written by [`reply`] (only ever called inside `DNSServiceProcessResult` on the registering thread).
unsafe extern "C" fn reply(_r: DNSServiceRef, _flags: u32, err: i32, _name: *const c_char, _ty: *const c_char, _dom: *const c_char, ctx: *mut c_void) {
    // SAFETY: `ctx` is the `AtomicI32` of `announce`, alive across the `DNSServiceProcessResult` that calls this
    unsafe { &*(ctx as *const AtomicI32) }.store(err, Ordering::SeqCst);
}

/// The live registration (dropped = withdrawn from the network).
pub(crate) struct Registration(DNSServiceRef);

// SAFETY: the reference is only used again by `Drop` (DNSServiceRefDeallocate may be called from any one thread, once)
unsafe impl Send for Registration {}

impl Drop for Registration {
    fn drop(&mut self) {
        // SAFETY: the reference `DNSServiceRegister` made, deallocated once
        unsafe { DNSServiceRefDeallocate(self.0) };
    }
}

/// A TXT record: each entry a length byte and `key=value` (cut to 255 bytes).
fn txt(entries: &[(&str, &str)]) -> Vec<u8> {
    let mut out = Vec::new();
    for (k, v) in entries {
        let mut e = format!("{k}={v}").into_bytes();
        e.truncate(255);
        out.push(e.len() as u8);
        out.extend_from_slice(&e);
    }
    out
}

/// A DNS label is at most 63 bytes: the name cut on a character boundary.
fn label(name: &str) -> String {
    let mut s = String::new();
    for c in name.chars().filter(|c| *c != '\0') {
        if s.len() + c.len_utf8() > 63 {
            break;
        }
        s.push(c);
    }
    if s.is_empty() { "OpenUnleashed".into() } else { s }
}

/// Registers `_openunleashed._tcp` on `port` as `name`. Waits up to two seconds for the daemon's answer: an error (the local
/// network refused, a name clash it could not settle) = `None`; no answer yet (iOS asks the player about the local network first)
/// keeps the registration, which the daemon completes once allowed.
pub(crate) fn announce(name: &str, port: u16, proto: u32) -> Option<Registration> {
    let inst = CString::new(label(name)).ok()?;
    let proto = proto.to_string();
    let record = txt(&[("v", &proto), ("name", name)]);
    let answer = Box::new(AtomicI32::new(1));
    let mut r: DNSServiceRef = std::ptr::null_mut();
    // SAFETY: NUL-terminated strings and a TXT buffer alive for the call; `answer` outlives every `DNSServiceProcessResult` below
    // (the reference is deallocated on the paths that drop it, and a kept registration is never processed again)
    let err = unsafe {
        DNSServiceRegister(
            &mut r,
            0,
            0,
            inst.as_ptr(),
            c"_openunleashed._tcp".as_ptr(),
            std::ptr::null(),
            std::ptr::null(),
            port.to_be(),
            record.len() as u16,
            record.as_ptr().cast(),
            Some(reply),
            (&*answer as *const AtomicI32).cast_mut().cast(),
        )
    };
    if err != NO_ERROR || r.is_null() {
        tracing::warn!(err, "setup: DNSServiceRegister refused");
        return None;
    }
    let reg = Registration(r);
    // SAFETY: the registration's socket, polled for its first answer
    let fd = unsafe { DNSServiceRefSockFD(r) };
    let mut p = libc::pollfd { fd, events: libc::POLLIN, revents: 0 };
    // SAFETY: one pollfd
    let ready = fd >= 0 && unsafe { libc::poll(&mut p, 1, 2000) } > 0;
    if !ready {
        tracing::info!(port, "setup: announced (the system has not answered yet)");
        // the context must stay valid if a later call processes the answer: none does, but never leave it dangling
        std::mem::forget(answer);
        return Some(reg);
    }
    // SAFETY: the socket is readable: the answer is read and `reply` called with `answer`
    let perr = unsafe { DNSServiceProcessResult(r) };
    let got = answer.load(Ordering::SeqCst);
    if perr != NO_ERROR || got != NO_ERROR {
        if got == POLICY_DENIED {
            tracing::warn!("setup: not announced: the local network is not allowed for the app (Settings > Privacy > Local Network)");
        } else {
            tracing::warn!(perr, got, "setup: not announced");
        }
        return None;
    }
    tracing::info!(port, name = inst.to_string_lossy().as_ref(), "setup: announced as _openunleashed._tcp");
    Some(reg)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn txt_record_and_label() {
        assert_eq!(txt(&[("v", "1"), ("name", "Ab")]), b"\x03v=1\x07name=Ab".to_vec());
        assert_eq!(label(&"é".repeat(40)).len(), 62);
        assert_eq!(label(""), "OpenUnleashed");
    }

    /// The registration through the system's daemon (macOS has the same `dns_sd.h`): registered, then withdrawn.
    #[test]
    fn registers_with_the_system_responder() {
        let r = announce("setup-dnssd-test", 9461, 1);
        assert!(r.is_some(), "mDNSResponder refused the registration");
    }
}
