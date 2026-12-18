//! The sender: hashes the set, connects to a receiver, proves the code, sends what the receiver does not have.

use crate::dataset::{Source, validate};
use crate::wire::{COMPLETE, CHUNK, FrameReader, ManifestEntry, Msg, PROTOCOL_VERSION, auth_digest, write_chunk, write_msg};
use crate::{CancelToken, DEFAULT_PORT, Error, Meter, Phase, ProgressFn, Result};
use std::io::Read;
use std::net::{SocketAddr, TcpStream, ToSocketAddrs};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{Receiver, RecvTimeoutError, channel};
use std::time::{Duration, Instant};

#[derive(Debug, Clone)]
pub struct SendOptions {
    /// shown on the receiver: "PC of Anna"
    pub sender_name: String,
    pub connect_timeout: Duration,
    /// how long a silent peer is waited for
    pub idle_timeout: Duration,
}

impl Default for SendOptions {
    fn default() -> Self {
        Self { sender_name: "computer".into(), connect_timeout: Duration::from_secs(6), idle_timeout: Duration::from_secs(30) }
    }
}

#[derive(Debug, Clone)]
pub struct SendReport {
    pub files: usize,
    pub bytes: u64,
    /// bytes the receiver already held (a resumed transfer)
    pub already_there: u64,
    /// files that had to be sent again after a failed hash check
    pub resent_files: usize,
    pub elapsed: Duration,
}

/// `host`, `host:port` or `[v6]:port` to addresses; the default port when none is given.
pub fn resolve(text: &str) -> Result<Vec<SocketAddr>> {
    let text = text.trim();
    let with_port = if text.parse::<SocketAddr>().is_ok()
        || text.starts_with('[')
        || text.rsplit_once(':').is_some_and(|(h, p)| !h.contains(':') && p.chars().all(|c| c.is_ascii_digit()) && !p.is_empty())
    {
        text.to_string()
    } else if text.parse::<std::net::Ipv6Addr>().is_ok() {
        format!("[{text}]:{DEFAULT_PORT}")
    } else {
        format!("{text}:{DEFAULT_PORT}")
    };
    let v: Vec<SocketAddr> = with_port.to_socket_addrs().map_err(|e| Error::Invalid(format!("cannot resolve {text:?}: {e}")))?.collect();
    if v.is_empty() { Err(Error::Invalid(format!("no address for {text:?}"))) } else { Ok(v) }
}

/// SHA-256 of every file of the set, in the set's order. Progress counts bytes read.
pub(crate) fn build_manifest(src: &dyn Source, meter: &mut Meter<'_>, cancel: &CancelToken) -> Result<Vec<ManifestEntry>> {
    let mut buf = vec![0u8; 1 << 20];
    let mut out = Vec::with_capacity(src.files().len());
    for f in src.files() {
        meter.set_current(&f.path);
        // one byte past the size is enough to see an entry that unpacks to more than it says
        let mut r = src.open(f, 0)?.take(f.size.saturating_add(1));
        let (sha256, n_total) = crate::sha256_reader(&mut r, &mut buf, &mut |n| {
            meter.add_bytes(n);
            if cancel.is_cancelled() { Err(Error::Cancelled) } else { Ok(()) }
        })?;
        if n_total != f.size {
            return Err(Error::Corrupt { path: f.path.clone(), why: format!("{n_total} bytes read, {} expected", f.size) });
        }
        out.push(ManifestEntry { path: f.path.clone(), size: f.size, sha256 });
        meter.file_done();
    }
    Ok(out)
}

/// Frames from the receiver, read by a thread so that a cancel from the other side is seen while we are sending.
struct Inbox {
    rx: Receiver<Result<Msg>>,
    stop: Arc<AtomicBool>,
}

impl Drop for Inbox {
    fn drop(&mut self) {
        self.stop.store(true, Ordering::SeqCst);
    }
}

impl Inbox {
    fn spawn(stream: TcpStream) -> Result<Self> {
        stream.set_read_timeout(Some(Duration::from_millis(200)))?;
        let (tx, rx) = channel();
        let stop = Arc::new(AtomicBool::new(false));
        let stop2 = stop.clone();
        std::thread::Builder::new()
            .name("transfer-inbox".into())
            .spawn(move || {
                let mut r = FrameReader::new(stream);
                while !stop2.load(Ordering::SeqCst) {
                    match r.poll() {
                        Ok(Some(m)) => {
                            if tx.send(Ok(m)).is_err() {
                                break;
                            }
                        }
                        Ok(None) => {}
                        Err(e) => {
                            let _ = tx.send(Err(e));
                            break;
                        }
                    }
                }
            })
            .map_err(Error::Io)?;
        Ok(Self { rx, stop })
    }

    fn lift(m: Result<Msg>) -> Result<Msg> {
        match m? {
            Msg::Cancel { reason } => Err(Error::PeerCancelled(reason)),
            Msg::Reject { message } => Err(Error::Rejected(message)),
            m => Ok(m),
        }
    }

    /// Anything the receiver has said meanwhile (only cancels / errors are expected during a send).
    fn check(&self) -> Result<()> {
        match self.rx.try_recv() {
            Ok(m) => Self::lift(m).and_then(|m| Err(Error::Protocol(format!("unexpected message {m:?}")))),
            Err(_) => Ok(()),
        }
    }

    fn wait(&self, stream: &mut TcpStream, cancel: &CancelToken, idle: Duration) -> Result<Msg> {
        let start = Instant::now();
        loop {
            match self.rx.recv_timeout(Duration::from_millis(100)) {
                Ok(m) => return Self::lift(m),
                Err(RecvTimeoutError::Timeout) => {
                    if cancel.is_cancelled() {
                        let _ = write_msg(stream, &Msg::Cancel { reason: "cancelled by the sender".into() });
                        return Err(Error::Cancelled);
                    }
                    if start.elapsed() > idle {
                        return Err(Error::Timeout);
                    }
                }
                Err(RecvTimeoutError::Disconnected) => return Err(Error::Io(std::io::Error::new(std::io::ErrorKind::ConnectionAborted, "the connection was closed"))),
            }
        }
    }
}

fn connect(addrs: &[SocketAddr], timeout: Duration, cancel: &CancelToken) -> Result<TcpStream> {
    let mut last = None;
    // a device with several addresses (a VPN, Docker): do not wait long on one this computer cannot reach
    let timeout = if addrs.len() > 1 { timeout.min(Duration::from_secs(3)) } else { timeout };
    for a in addrs {
        if cancel.is_cancelled() {
            return Err(Error::Cancelled);
        }
        match TcpStream::connect_timeout(a, timeout) {
            Ok(s) => return Ok(s),
            Err(e) => last = Some(e),
        }
    }
    Err(match last {
        Some(e) if e.kind() == std::io::ErrorKind::TimedOut => Error::Invalid("nothing answers at that address (is the receive screen open, and are both on the same network?)".into()),
        Some(e) if e.kind() == std::io::ErrorKind::ConnectionRefused => Error::Invalid("the device refuses the connection (is the receive screen open? check the port)".into()),
        Some(e) => Error::Io(e),
        None => Error::Invalid("no address to connect to".into()),
    })
}

/// Sends the set in `src` to the receiver at one of `addrs`. Blocks until the receiver has installed it (or an error).
///
/// The source is validated first (an incomplete set is not worth sending). A cut connection is an error here; run the
/// call again and the receiver's [`Plan`](Msg::Plan) makes it continue where it stopped.
pub fn send(src: &dyn Source, addrs: &[SocketAddr], code: &str, opts: &SendOptions, progress: ProgressFn<'_>, cancel: &CancelToken) -> Result<SendReport> {
    let started = Instant::now();
    let report = validate(src);
    if !report.is_ok() {
        return Err(Error::Invalid(format!("the data to send is not complete: {}", report.errors.join("; "))));
    }
    let mut stream = connect(addrs, opts.connect_timeout, cancel)?;
    stream.set_nodelay(true)?;
    stream.set_write_timeout(Some(opts.idle_timeout))?;
    let inbox = Inbox::spawn(stream.try_clone()?)?;

    // handshake
    write_msg(&mut stream, &Msg::Hello { proto: PROTOCOL_VERSION, name: opts.sender_name.clone() })?;
    let Msg::Challenge { proto, nonce, .. } = inbox.wait(&mut stream, cancel, opts.idle_timeout)? else {
        return Err(Error::Protocol("the device did not answer like an OpenUnleashed receiver".into()));
    };
    if proto != PROTOCOL_VERSION {
        return Err(Error::Version { ours: PROTOCOL_VERSION, theirs: proto });
    }
    write_msg(&mut stream, &Msg::Auth { digest: auth_digest(&nonce, code.trim()) })?;
    match inbox.wait(&mut stream, cancel, opts.idle_timeout)? {
        Msg::AuthOk => {}
        Msg::AuthFail { new_code: true, .. } => return Err(Error::TooManyTries),
        Msg::AuthFail { tries_left, .. } => return Err(Error::BadCode { tries_left }),
        m => return Err(Error::Protocol(format!("unexpected {m:?} after the code"))),
    }

    // the manifest
    let total_bytes = src.total_bytes();
    let manifest = {
        let mut meter = Meter::new(progress, Phase::Preparing, src.files().len(), total_bytes);
        build_manifest(src, &mut meter, cancel)?
    };
    let files = src.files().to_vec();
    write_msg(&mut stream, &Msg::Manifest(manifest))?;
    let Msg::Plan(plan) = inbox.wait(&mut stream, cancel, opts.idle_timeout * 4)? else {
        return Err(Error::Protocol("no plan from the receiver".into()));
    };
    if plan.len() != files.len() {
        return Err(Error::Protocol("the plan does not fit the manifest".into()));
    }
    let already: u64 = plan.iter().zip(&files).map(|(&h, f)| if h == COMPLETE { f.size } else { h.min(f.size) }).sum();

    // the data, round by round
    let mut meter = Meter::new(progress, Phase::Copying, files.len(), total_bytes);
    meter.skip_bytes(already);
    let mut todo: Vec<(u32, u64)> = plan.iter().enumerate().filter(|&(_, &h)| h != COMPLETE).map(|(i, &h)| (i as u32, h.min(files[i].size))).collect();
    let mut buf = vec![0u8; CHUNK];
    let mut scratch = Vec::with_capacity(CHUNK + 5);
    let mut resent = 0usize;
    for round in 0..3 {
        for &(index, offset) in &todo {
            let f = &files[index as usize];
            meter.set_current(&f.path);
            write_msg(&mut stream, &Msg::FileStart { index, offset })?;
            let mut r = src.open(f, offset)?;
            let mut left = f.size - offset;
            while left > 0 {
                if cancel.is_cancelled() {
                    let _ = write_msg(&mut stream, &Msg::Cancel { reason: "cancelled by the sender".into() });
                    return Err(Error::Cancelled);
                }
                inbox.check()?;
                let want = left.min(CHUNK as u64) as usize;
                r.read_exact(&mut buf[..want]).map_err(|e| Error::Corrupt { path: f.path.clone(), why: e.to_string() })?;
                write_chunk(&mut stream, &mut scratch, &buf[..want])?;
                left -= want as u64;
                meter.add_bytes(want as u64);
            }
            write_msg(&mut stream, &Msg::FileEnd { index })?;
            meter.file_done();
        }
        write_msg(&mut stream, &Msg::Done)?;
        let Msg::Result { failed } = inbox.wait(&mut stream, cancel, opts.idle_timeout * 4)? else {
            return Err(Error::Protocol("no result from the receiver".into()));
        };
        if failed.is_empty() {
            break;
        }
        if round == 2 {
            let path = files.get(failed[0] as usize).map(|f| f.path.clone()).unwrap_or_default();
            let _ = write_msg(&mut stream, &Msg::Cancel { reason: "a file keeps arriving damaged".into() });
            return Err(Error::HashMismatch { path, tries: 3 });
        }
        resent += failed.len();
        tracing::warn!(files = failed.len(), "the receiver found damaged files, sending them again");
        for &i in &failed {
            let size = files.get(i as usize).map_or(0, |f| f.size);
            meter.sub_bytes(size);
        }
        todo = failed.iter().map(|&i| (i, 0)).collect();
    }
    meter.phase(Phase::Installing, 0, 0);
    match inbox.wait(&mut stream, cancel, Duration::from_secs(300))? {
        Msg::Installed { ok: true, .. } => {}
        Msg::Installed { ok: false, message } => return Err(Error::Invalid(format!("the device could not install the data: {message}"))),
        m => return Err(Error::Protocol(format!("unexpected {m:?} at the end"))),
    }
    meter.finish();
    Ok(SendReport { files: files.len(), bytes: total_bytes, already_there: already, resent_files: resent, elapsed: started.elapsed() })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn addresses_resolve_with_the_default_port() {
        assert_eq!(resolve("127.0.0.1").unwrap()[0].port(), DEFAULT_PORT);
        assert_eq!(resolve("127.0.0.1:1234").unwrap()[0].port(), 1234);
        assert_eq!(resolve(" localhost:99 ").unwrap().iter().all(|a| a.port() == 99), true);
        assert!(resolve("[::1]:5").unwrap()[0].is_ipv6());
        assert_eq!(resolve("::1").unwrap()[0].port(), DEFAULT_PORT);
    }
}
