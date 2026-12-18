//! Getting the player's own game data onto a device (PLATFORM GLUE: host integration, not the original's behaviour).
//!
//! The engine never ships or downloads the original's data. Two ways bring it to a phone / TV / second computer:
//!
//! 1. **Import** of a folder, a ZIP or an ISO9660 image the player already has ([`dataset`], [`zip`], [`iso`], [`install`]).
//! 2. **Transfer** over the local network from a sender (the desktop binary's `--send`) to a receiver
//!    (the device's receive screen; the desktop reference is `--receive`) ([`send`], [`recv`], [`wire`]), found
//!    through [`discovery`] or by typing `host:port`.
//!
//! Everything here is pure Rust and platform-neutral: no window, no stdin / stdout. A UI drives it through
//! callbacks ([`Progress`], [`recv::Event`]) and a [`CancelToken`]. Design and the mobile screens' calls:
//! `RE/notes/mobile-data-import.md`.

mod at;
pub mod dataset;
pub mod discovery;
pub mod install;
pub mod iso;
pub mod recv;
pub mod send;
pub mod wire;
pub mod zip;

use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::{Duration, Instant};

/// The default TCP port of a receiver (not the game's own UDP 9442). A busy port makes the receiver take a free one
/// and announce it (`recv::Receiver::port`, the discovery record).
pub const DEFAULT_PORT: u16 = 9460;

/// Shared flag a UI sets to stop a running operation; every long call polls it between chunks.
#[derive(Debug, Clone, Default)]
pub struct CancelToken(Arc<AtomicBool>);

impl CancelToken {
    pub fn new() -> Self {
        Self::default()
    }
    pub fn cancel(&self) {
        self.0.store(true, Ordering::SeqCst);
    }
    pub fn is_cancelled(&self) -> bool {
        self.0.load(Ordering::SeqCst)
    }
}

#[derive(Debug, thiserror::Error)]
pub enum Error {
    #[error("{0}")]
    Io(std::io::Error),
    #[error("not enough free space on the device")]
    NoSpace,
    #[error("cancelled")]
    Cancelled,
    #[error("the other side cancelled: {0}")]
    PeerCancelled(String),
    #[error("wrong code ({tries_left} tries left)")]
    BadCode { tries_left: u32 },
    #[error("too many wrong codes: the receiver made a new code, read it from its screen")]
    TooManyTries,
    #[error("the two sides speak different protocol versions (ours {ours}, theirs {theirs}): update the older one")]
    Version { ours: u16, theirs: u16 },
    #[error("protocol error: {0}")]
    Protocol(String),
    #[error("the other side refused: {0}")]
    Rejected(String),
    #[error("timed out waiting for the other side")]
    Timeout,
    #[error("not a game data set: {0}")]
    Invalid(String),
    #[error("unsupported archive: {0}")]
    Unsupported(String),
    #[error("{path}: {why}")]
    Corrupt { path: String, why: String },
    #[error("{path} would not arrive intact after {tries} tries")]
    HashMismatch { path: String, tries: u32 },
}

impl Error {
    /// The connection itself went (closed, reset, timed out), as opposed to a refusal, a damaged file or a local failure.
    pub fn is_lost(&self) -> bool {
        use std::io::ErrorKind as K;
        match self {
            Error::Timeout => true,
            Error::Io(e) => matches!(e.kind(), K::UnexpectedEof | K::ConnectionReset | K::ConnectionAborted | K::BrokenPipe | K::TimedOut | K::NotConnected),
            _ => false,
        }
    }
}

pub type Result<T> = std::result::Result<T, Error>;

impl From<std::io::Error> for Error {
    /// A timeout of a socket is reported by the OS as one of two kinds; a full disk has its own message.
    fn from(e: std::io::Error) -> Self {
        match e.kind() {
            std::io::ErrorKind::WouldBlock | std::io::ErrorKind::TimedOut => Error::Timeout,
            std::io::ErrorKind::StorageFull => Error::NoSpace,
            _ => Error::Io(e),
        }
    }
}

/// What a long operation is doing, for a progress screen.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Phase {
    /// reading the source / hashing the files (sender), checking what is already there (receiver)
    Preparing,
    /// bytes are moving
    Copying,
    /// checking the result
    Verifying,
    /// putting the staged tree into place
    Installing,
}

/// One progress report. Reports are throttled (about 10 per second) and a last one with all bytes is always sent.
#[derive(Debug, Clone)]
pub struct Progress {
    pub phase: Phase,
    pub files_done: usize,
    pub files_total: usize,
    pub bytes_done: u64,
    pub bytes_total: u64,
    /// the file in flight (dataset path), when there is one
    pub current: Option<String>,
    /// smoothed throughput over the last seconds, 0 while unknown
    pub bytes_per_sec: f64,
}

impl Progress {
    /// Seconds left at the current speed, `None` while the speed is unknown.
    pub fn eta_secs(&self) -> Option<f64> {
        (self.bytes_per_sec > 1.0).then(|| self.bytes_total.saturating_sub(self.bytes_done) as f64 / self.bytes_per_sec)
    }
    pub fn fraction(&self) -> f64 {
        if self.bytes_total == 0 { 0.0 } else { (self.bytes_done as f64 / self.bytes_total as f64).min(1.0) }
    }
}

/// The progress callback every long call takes. `&mut dyn FnMut` so a UI can keep its own state in the closure.
pub type ProgressFn<'a> = &'a mut dyn FnMut(&Progress);

/// Counts bytes / files, smooths the speed and throttles the callback. Shared by the import and both sides of the protocol.
pub(crate) struct Meter<'a> {
    cb: ProgressFn<'a>,
    p: Progress,
    start: Instant,
    last_emit: Option<Instant>,
    /// (time, bytes_done) samples of the last ~3 seconds
    samples: std::collections::VecDeque<(Instant, u64)>,
}

impl<'a> Meter<'a> {
    pub fn new(cb: ProgressFn<'a>, phase: Phase, files_total: usize, bytes_total: u64) -> Self {
        let now = Instant::now();
        let mut m = Self {
            cb,
            p: Progress { phase, files_done: 0, files_total, bytes_done: 0, bytes_total, current: None, bytes_per_sec: 0.0 },
            start: now,
            last_emit: None,
            samples: Default::default(),
        };
        m.emit(true);
        m
    }
    pub fn phase(&mut self, phase: Phase, files_total: usize, bytes_total: u64) {
        self.p = Progress { phase, files_done: 0, files_total, bytes_done: 0, bytes_total, current: None, bytes_per_sec: 0.0 };
        self.start = Instant::now();
        self.samples.clear();
        self.emit(true);
    }
    pub fn set_current(&mut self, name: &str) {
        self.p.current = Some(name.to_string());
    }
    pub fn add_bytes(&mut self, n: u64) {
        self.p.bytes_done += n;
        self.emit(false);
    }
    /// Account for bytes already there (a resumed file): counted, but not into the speed.
    pub fn skip_bytes(&mut self, n: u64) {
        self.p.bytes_done += n;
        self.samples.clear();
        self.emit(false);
    }
    pub fn file_done(&mut self) {
        self.p.files_done += 1;
        self.emit(false);
    }
    pub fn finish(&mut self) {
        self.p.current = None;
        self.emit(true);
    }
    /// Take back bytes that were counted but have to be sent again (a file that failed its hash check).
    pub fn sub_bytes(&mut self, n: u64) {
        self.p.bytes_done = self.p.bytes_done.saturating_sub(n);
        self.samples.clear();
    }
    fn emit(&mut self, force: bool) {
        let now = Instant::now();
        if !force && self.last_emit.is_some_and(|t| now.duration_since(t) < Duration::from_millis(100)) {
            return;
        }
        self.last_emit = Some(now);
        self.samples.push_back((now, self.p.bytes_done));
        while self.samples.len() > 2 && now.duration_since(self.samples[0].0) > Duration::from_secs(3) {
            self.samples.pop_front();
        }
        if let (Some(&(t0, b0)), true) = (self.samples.front(), self.samples.len() >= 2) {
            let dt = now.duration_since(t0).as_secs_f64();
            if dt > 0.2 {
                self.p.bytes_per_sec = (self.p.bytes_done.saturating_sub(b0)) as f64 / dt;
            }
        } else if self.p.bytes_done > 0 {
            let dt = now.duration_since(self.start).as_secs_f64();
            if dt > 0.2 {
                self.p.bytes_per_sec = self.p.bytes_done as f64 / dt;
            }
        }
        (self.cb)(&self.p);
    }
}

/// SHA-256 and length of everything `r` gives; `each` hears of every piece read and may stop the work.
pub(crate) fn sha256_reader(r: &mut dyn std::io::Read, buf: &mut [u8], each: &mut dyn FnMut(u64) -> Result<()>) -> Result<([u8; 32], u64)> {
    use sha2::{Digest, Sha256};
    let mut h = Sha256::new();
    let mut total = 0u64;
    loop {
        let n = r.read(buf)?;
        if n == 0 {
            return Ok((h.finalize().into(), total));
        }
        h.update(&buf[..n]);
        total += n as u64;
        each(n as u64)?;
    }
}

/// Lower-case hex of bytes.
pub fn hex(b: &[u8]) -> String {
    use std::fmt::Write;
    let mut s = String::with_capacity(b.len() * 2);
    for x in b {
        let _ = write!(s, "{x:02x}");
    }
    s
}

/// A number not guessable from the clock: `std`'s hasher with its random key (seeded by the OS) over the time (no extra dependency).
pub(crate) fn random_u64() -> u64 {
    use std::hash::{BuildHasher, Hasher};
    let mut h = std::collections::hash_map::RandomState::new().build_hasher();
    h.write_u128(std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_or(0, |d| d.as_nanos()));
    h.finish()
}
