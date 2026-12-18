//! **PLATFORM GLUE**: the threads behind the setup screen: the receiver and the import, both on `nfs-transfer`
//! (`RE/notes/mobile-data-import.md`). They talk to the screen through a channel of [`Msg`] and stop on a [`CancelToken`].

use super::model::{Fail, Msg, classify};
use super::space::free_bytes;
use nfs_transfer::discovery::local_ipv4_addrs;
use nfs_transfer::recv::{Event, Receiver, ReceiverConfig};
use nfs_transfer::{CancelToken, Error};
use std::path::PathBuf;
use std::sync::mpsc::Sender;

/// Free space asked of a receive before the manifest is known: the retail set (about 520 MB) and a margin.
pub(crate) const MIN_FREE: u64 = 600 << 20;

/// Free space an install of `bytes` asks for: the staged copy and a margin. The old data needs none: it is renamed aside while the
/// new one is swapped in, not copied.
fn needed(bytes: u64) -> u64 {
    bytes.saturating_add(bytes / 10)
}

pub(crate) struct Worker {
    pub cancel: CancelToken,
    handle: Option<std::thread::JoinHandle<()>>,
}

impl Worker {
    /// Cancelled, and its thread has ended.
    pub fn stopped(&self) -> bool {
        self.cancel.is_cancelled() && self.handle.as_ref().is_none_or(|h| h.is_finished())
    }
    /// Cancels and waits (the threads poll the token every few hundred milliseconds).
    pub fn join(&mut self) {
        self.cancel.cancel();
        if let Some(h) = self.handle.take() {
            let _ = h.join();
        }
    }
}

fn spawn(name: &str, f: impl FnOnce(CancelToken) + Send + 'static) -> Worker {
    let cancel = CancelToken::new();
    let c = cancel.clone();
    let handle = std::thread::Builder::new().name(name.into()).spawn(move || f(c)).ok();
    Worker { cancel, handle }
}

/// What the screen shows as this device's name: the platform's (`NFS_DEVICE_NAME`: Android's activity sets it; iOS's `UIDevice`),
/// the host name.
pub(crate) fn device_name() -> String {
    #[cfg(target_os = "ios")]
    if let Some(n) = super::ios::device_name() {
        return n;
    }
    for v in ["NFS_DEVICE_NAME", "COMPUTERNAME", "HOSTNAME"] {
        if let Some(n) = std::env::var(v).ok().filter(|n| !n.trim().is_empty()) {
            return n.trim().to_string();
        }
    }
    std::process::Command::new("hostname")
        .output()
        .ok()
        .and_then(|o| String::from_utf8(o.stdout).ok())
        .map(|s| s.trim().to_string())
        .filter(|s| !s.is_empty())
        .unwrap_or_else(|| "OpenUnleashed".into())
}

/// Keeps the network announcement alive (dropped = stopped).
struct Announcement(#[allow(dead_code)] Option<Box<dyn std::any::Any + Send>>);

/// Announces `_openunleashed._tcp` on the network. Android: the system's `NsdManager` through the activity (`setup/android.rs`);
/// iOS: the system's DNS-SD (`setup/dnssd.rs`); elsewhere `mdns-sd` (`nfs_transfer::discovery`). `None` when it did not start (the screen then says to type the address).
fn announce(name: &str, port: u16) -> Option<Announcement> {
    #[cfg(target_os = "android")]
    {
        let _ = name;
        super::android::announce(port).map(|g| Announcement(Some(Box::new(g))))
    }
    #[cfg(target_os = "ios")]
    {
        super::dnssd::announce(name, port, u32::from(nfs_transfer::wire::PROTOCOL_VERSION)).map(|g| Announcement(Some(Box::new(g))))
    }
    #[cfg(not(any(target_os = "android", target_os = "ios")))]
    {
        use nfs_transfer::discovery::{Service, default_discovery};
        match default_discovery().advertise(&Service { name: name.to_string(), port, proto: nfs_transfer::wire::PROTOCOL_VERSION }) {
            Ok(a) => Some(Announcement(Some(Box::new(SendBox(a))))),
            Err(e) => {
                tracing::warn!(error = %e, "setup: not announced on the network");
                None
            }
        }
    }
}

/// `Advertisement` is `Send`; the box of `dyn Any + Send` needs `'static` + `Send` which it is.
#[cfg(not(any(target_os = "android", target_os = "ios")))]
struct SendBox(#[allow(dead_code)] Box<dyn nfs_transfer::discovery::Advertisement>);

/// The receiver: binds, announces, reports, installs into `dest`.
pub(crate) fn start_receive(dest: PathBuf, device: String, tx: Sender<Msg>) -> Worker {
    spawn("setup-receive", move |cancel| {
        let send = |m: Msg| {
            let _ = tx.send(m);
        };
        let free = free_bytes(&dest).unwrap_or(u64::MAX);
        // what an earlier try left is continued: how much is missing is known with the manifest
        if free < MIN_FREE && !nfs_transfer::install::staging_dir(&dest).exists() {
            return send(Msg::Failed(Fail::NoSpace { need: MIN_FREE, have: free }));
        }
        let mut rx = match Receiver::bind(ReceiverConfig::new(&dest, &device)) {
            Ok(r) => r,
            Err(e) => return send(Msg::Failed(classify(&e, Some(free)))),
        };
        let port = rx.port();
        let addrs: Vec<String> = local_ipv4_addrs().into_iter().map(|(_, ip)| format!("{ip}:{port}")).collect();
        let advert = announce(&device, port);
        send(Msg::Listening { port, code: rx.code().to_string(), addrs, announced: advert.is_some() });
        let no_space = std::cell::Cell::new(false);
        let r = rx.run(
            &mut |e| match e {
                Event::Listening { .. } => {}
                Event::CodeChanged { code } => send(Msg::CodeChanged(code)),
                Event::SenderConnected { name, .. } => send(Msg::SenderConnected(name)),
                Event::WrongCode { tries_left } => send(Msg::WrongCode(tries_left)),
                Event::Manifest { bytes, already_there, .. } => {
                    send(Msg::Manifest { already: already_there });
                    let need = needed(bytes).saturating_sub(already_there);
                    let have = free_bytes(&dest).unwrap_or(u64::MAX);
                    if have < need && !no_space.get() {
                        no_space.set(true);
                        send(Msg::Failed(Fail::NoSpace { need, have }));
                        cancel.cancel();
                    }
                }
                Event::Progress(p) => send(Msg::Progress(p)),
                // a cut connection is told in the player's language ("the connection was lost"), not with the system's English words
                Event::TransferFailed { lost: true, .. } => send(Msg::TransferFailed(Fail::Timeout)),
                Event::TransferFailed { message, .. } => send(Msg::TransferFailed(Fail::Other(message))),
            },
            &cancel,
        );
        drop(advert);
        match r {
            Ok(rep) => send(Msg::Installed { files: rep.files, bytes: rep.bytes, variant: rep.variant }),
            Err(Error::Cancelled) if no_space.get() => {}
            Err(Error::Cancelled) => send(Msg::Cancelled),
            Err(e) => send(Msg::Failed(classify(&e, free_bytes(&dest)))),
        }
    })
}

/// The import of a folder / ZIP / ISO into `dest`. `cleanup`: a folder to delete afterwards (a platform's copy of a picked folder).
pub(crate) fn start_import(path: PathBuf, cleanup: Option<PathBuf>, dest: PathBuf, tx: Sender<Msg>) -> Worker {
    spawn("setup-import", move |cancel| {
        let send = |m: Msg| {
            let _ = tx.send(m);
        };
        let result = (|| -> Result<(usize, u64, Option<&'static str>), Fail> {
            // a descriptor the platform's picker handed over (`/proc/self/fd/N`): read through it, never re-opened by
            // that path (Android refuses that, EACCES); the File owns it and closes it when the import is over
            #[cfg(unix)]
            let picked_fd = path.to_str().and_then(|s| s.strip_prefix("/proc/self/fd/")).and_then(|n| n.parse::<i32>().ok());
            #[cfg(not(unix))]
            let picked_fd: Option<i32> = None;
            let src = match picked_fd {
                #[cfg(unix)]
                Some(n) => {
                    use std::os::fd::FromRawFd;
                    // SAFETY: the descriptor was detached for this import alone (`setup/android.rs`), nothing else uses it
                    let f = unsafe { std::fs::File::from_raw_fd(n) };
                    nfs_transfer::dataset::open_file(f, std::path::Path::new("the picked file"))
                }
                _ => nfs_transfer::dataset::open_any(&path),
            }
            .map_err(|e| classify(&e, None))?;
            let rep = nfs_transfer::dataset::validate(&*src);
            if !rep.is_ok() {
                tracing::warn!(source = src.describe(), files = rep.files, errors = rep.errors.join("; "), "setup: the picked set is not complete");
                return Err(Fail::Invalid(rep.errors.join("; ")));
            }
            let need = needed(rep.bytes);
            let have = free_bytes(&dest).unwrap_or(u64::MAX);
            if have < need {
                return Err(Fail::NoSpace { need, have });
            }
            let r = nfs_transfer::install::import(
                &*src,
                &dest,
                &mut |p| {
                    let _ = tx.send(Msg::Progress(p.clone()));
                },
                &cancel,
            );
            match r {
                Ok(rep) => Ok((rep.files, rep.bytes, rep.variant)),
                Err(e) => Err(classify(&e, free_bytes(&dest))),
            }
        })();
        if let Some(dir) = &cleanup {
            let _ = std::fs::remove_dir_all(dir);
        }
        match result {
            Ok((files, bytes, variant)) => send(Msg::Installed { files, bytes, variant }),
            Err(Fail::Cancelled) => send(Msg::Cancelled),
            Err(f) => send(Msg::Failed(f)),
        }
    })
}
