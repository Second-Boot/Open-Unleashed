//! The receiver: listens, shows a one-time code, takes the files into a staging folder, validates and installs them.
//!
//! The same class runs the device's receive screen and the desktop `--receive`. It only ever writes into the staging
//! folder beside the destination; the files reach the destination through [`crate::install::finish_install`].

use crate::dataset::{OPTIONAL_ROOT_FILES, Report, TOP_DIRS};
use crate::install::{finish_install, join_rel, staging_dir};
use crate::wire::{COMPLETE, FrameReader, MAX_WRONG_CODES, ManifestEntry, Msg, PROTOCOL_VERSION, auth_digest, write_msg};
use crate::{CancelToken, DEFAULT_PORT, Error, Meter, Phase, Progress, Result, random_u64};
use sha2::{Digest, Sha256};
use std::cell::RefCell;
use std::collections::HashSet;
use std::io::{Read, Seek, SeekFrom, Write};
use std::net::{SocketAddr, TcpListener, TcpStream};
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

/// How long a connection has for each message before the code is proven. A sender has the code ready when it connects, and until it
/// has proven it nobody else is served.
const HANDSHAKE_LIMIT: Duration = Duration::from_secs(5);
/// The wait after a wrong code.
const WRONG_CODE_PAUSE: Duration = Duration::from_secs(1);

#[derive(Debug, Clone)]
pub struct ReceiverConfig {
    /// where the data is installed (the game root); its staging folder is a sibling
    pub dest: PathBuf,
    /// shown to senders ("Living room TV")
    pub device_name: String,
    /// TCP port; 0 = [`DEFAULT_PORT`], and any free port when that one is taken
    pub port: u16,
    /// how long a silent sender is waited for
    pub idle_timeout: Duration,
}

impl ReceiverConfig {
    pub fn new(dest: impl Into<PathBuf>, device_name: impl Into<String>) -> Self {
        Self { dest: dest.into(), device_name: device_name.into(), port: 0, idle_timeout: Duration::from_secs(30) }
    }
}

/// What the receive screen shows and reacts to.
#[derive(Debug, Clone)]
pub enum Event {
    /// ready: show the device name, `code` and the addresses with `port`
    Listening { port: u16, code: String },
    /// too many wrong tries: show this code instead
    CodeChanged { code: String },
    /// a sender got the code right
    SenderConnected { peer: SocketAddr, name: String },
    /// a sender tried a wrong code
    WrongCode { tries_left: u32 },
    /// the manifest arrived; `already_there` bytes of it are in the staging folder from an earlier try
    Manifest { files: usize, bytes: u64, already_there: u64 },
    Progress(Progress),
    /// a transfer ended without installing (cut connection, cancel of the sender, bad code ...); the receiver keeps
    /// listening and keeps the partial files for a resume. `lost`: the connection itself went (closed, reset, timed out), not a refusal or a damaged file
    TransferFailed { message: String, lost: bool },
}

pub struct Receiver {
    listener: TcpListener,
    cfg: ReceiverConfig,
    code: String,
    wrong: u32,
    port: u16,
}

fn new_code() -> String {
    format!("{:04}", random_u64() % 10_000)
}

/// Validates the manifest the sender sent: dataset paths only, no tricks, no duplicates, sane totals.
fn check_manifest(m: &[ManifestEntry]) -> Result<u64> {
    if m.is_empty() || m.len() > 200_000 {
        return Err(Error::Protocol(format!("a manifest of {} files", m.len())));
    }
    let mut seen = HashSet::new();
    let mut total = 0u64;
    for e in m {
        let ok_dir = TOP_DIRS.iter().any(|t| e.path.len() > t.len() + 1 && e.path.starts_with(t) && e.path.as_bytes()[t.len()] == b'/');
        let ok_root = OPTIONAL_ROOT_FILES.contains(&e.path.as_str());
        if !(ok_dir || ok_root) {
            return Err(Error::Protocol(format!("a file outside the game data: {:?}", e.path)));
        }
        join_rel(Path::new("x"), &e.path)?;
        if !seen.insert(e.path.to_ascii_lowercase()) {
            return Err(Error::Protocol(format!("{:?} twice", e.path)));
        }
        total = total.saturating_add(e.size);
    }
    if total > 16 << 30 {
        return Err(Error::Protocol("more than 16 GB".into()));
    }
    Ok(total)
}

fn part_path(final_path: &Path) -> PathBuf {
    let mut n = final_path.file_name().unwrap_or_default().to_os_string();
    n.push(".part");
    final_path.with_file_name(n)
}

fn hash_file(p: &Path) -> Result<[u8; 32]> {
    let mut f = std::fs::File::open(p)?;
    Ok(crate::sha256_reader(&mut f, &mut vec![0u8; 1 << 20], &mut |_| Ok(()))?.0)
}

/// Deletes from the staging folder what `keep` does not name: the rest of an earlier try with other data would be installed too.
fn prune(dir: &Path, keep: &HashSet<PathBuf>) {
    for e in std::fs::read_dir(dir).into_iter().flatten().flatten() {
        let p = e.path();
        if e.file_type().is_ok_and(|t| t.is_dir()) {
            prune(&p, keep);
            // gone when nothing is left in it
            let _ = std::fs::remove_dir(&p);
        } else if !keep.contains(&p) {
            let _ = std::fs::remove_file(&p);
        }
    }
}

struct Active {
    index: usize,
    part: PathBuf,
    file: std::fs::File,
    hasher: Sha256,
    written: u64,
}

impl Receiver {
    /// Opens the listening socket (not yet accepting: call [`Receiver::run`]).
    pub fn bind(cfg: ReceiverConfig) -> Result<Self> {
        let want = if cfg.port == 0 { DEFAULT_PORT } else { cfg.port };
        let listener = match TcpListener::bind(("0.0.0.0", want)) {
            Ok(l) => l,
            Err(e) if cfg.port == 0 && e.kind() == std::io::ErrorKind::AddrInUse => TcpListener::bind(("0.0.0.0", 0))?,
            Err(e) => return Err(e.into()),
        };
        listener.set_nonblocking(true)?;
        let port = listener.local_addr()?.port();
        Ok(Self { listener, cfg, code: new_code(), wrong: 0, port })
    }

    pub fn port(&self) -> u16 {
        self.port
    }
    /// The one-time code to show.
    pub fn code(&self) -> &str {
        &self.code
    }
    pub fn device_name(&self) -> &str {
        &self.cfg.device_name
    }

    /// Accepts senders until one transfer has been received, validated and installed; returns its report. A failed
    /// transfer is reported through `on_event` and the receiver keeps listening. Returns `Err(Cancelled)` on cancel.
    pub fn run(&mut self, on_event: &mut dyn FnMut(Event), cancel: &CancelToken) -> Result<Report> {
        let on_event = RefCell::new(on_event);
        (on_event.borrow_mut())(Event::Listening { port: self.port, code: self.code.clone() });
        loop {
            if cancel.is_cancelled() {
                return Err(Error::Cancelled);
            }
            let (stream, peer) = match self.listener.accept() {
                Ok(x) => x,
                Err(e) if e.kind() == std::io::ErrorKind::WouldBlock => {
                    std::thread::sleep(Duration::from_millis(50));
                    continue;
                }
                Err(e) => return Err(e.into()),
            };
            match self.serve(stream, peer, &on_event, cancel) {
                Ok(report) => return Ok(report),
                Err(Error::Cancelled) => return Err(Error::Cancelled),
                Err(e) => {
                    tracing::info!(%peer, error = %e, "a transfer ended without installing");
                    let guess = matches!(e, Error::BadCode { .. } | Error::TooManyTries);
                    let lost = e.is_lost();
                    (on_event.borrow_mut())(Event::TransferFailed { message: e.to_string(), lost });
                    if guess {
                        // senders are served one at a time, so this slows every guesser of the code at once
                        std::thread::sleep(WRONG_CODE_PAUSE);
                    }
                }
            }
        }
    }

    /// The next message: an error when nothing arrives for `idle`, or when it is not whole after `limit`.
    fn next(&self, rd: &mut FrameReader<TcpStream>, out: &mut TcpStream, cancel: &CancelToken, idle: Duration, limit: Option<Duration>) -> Result<Msg> {
        let start = Instant::now();
        let (mut moved, mut received) = (start, rd.received());
        loop {
            if cancel.is_cancelled() {
                let _ = write_msg(out, &Msg::Cancel { reason: "cancelled on the device".into() });
                return Err(Error::Cancelled);
            }
            match rd.poll()? {
                Some(Msg::Cancel { reason }) => return Err(Error::PeerCancelled(reason)),
                Some(m) => return Ok(m),
                None => {
                    if rd.received() != received {
                        (moved, received) = (Instant::now(), rd.received());
                    }
                    if moved.elapsed() > idle || limit.is_some_and(|l| start.elapsed() > l) {
                        return Err(Error::Timeout);
                    }
                }
            }
        }
    }

    fn serve(&mut self, stream: TcpStream, peer: SocketAddr, events: &RefCell<&mut dyn FnMut(Event)>, cancel: &CancelToken) -> Result<Report> {
        // an accepted socket may inherit the listener's non-blocking mode
        stream.set_nonblocking(false)?;
        stream.set_nodelay(true)?;
        stream.set_read_timeout(Some(Duration::from_millis(200)))?;
        stream.set_write_timeout(Some(self.cfg.idle_timeout))?;
        let mut out = stream.try_clone()?;
        let mut rd = FrameReader::new(stream);
        let idle = self.cfg.idle_timeout;
        let r = self.serve_inner(&mut rd, &mut out, peer, events, cancel, idle);
        if let Err(e) = &r {
            // tell the sender why, unless it is the one who ended it
            match e {
                // a wrong code has been answered already
                Error::PeerCancelled(_) | Error::Cancelled | Error::BadCode { .. } | Error::TooManyTries => {}
                e if e.is_lost() => {}
                _ => {
                    let _ = write_msg(&mut out, &Msg::Cancel { reason: e.to_string() });
                }
            }
        }
        r
    }

    fn serve_inner(
        &mut self,
        rd: &mut FrameReader<TcpStream>,
        out: &mut TcpStream,
        peer: SocketAddr,
        events: &RefCell<&mut dyn FnMut(Event)>,
        cancel: &CancelToken,
        idle: Duration,
    ) -> Result<Report> {
        let emit = |e: Event| (events.borrow_mut())(e);
        // handshake
        let Msg::Hello { proto, name } = self.next(rd, out, cancel, idle, Some(HANDSHAKE_LIMIT))? else {
            return Err(Error::Protocol("not a hello".into()));
        };
        if proto != PROTOCOL_VERSION {
            let _ = write_msg(out, &Msg::Reject { message: format!("protocol version {proto} is not {PROTOCOL_VERSION}: update the app on one side") });
            return Err(Error::Version { ours: PROTOCOL_VERSION, theirs: proto });
        }
        let mut nonce = [0u8; 16];
        nonce[..8].copy_from_slice(&random_u64().to_le_bytes());
        nonce[8..].copy_from_slice(&random_u64().to_le_bytes());
        write_msg(out, &Msg::Challenge { proto: PROTOCOL_VERSION, name: self.cfg.device_name.clone(), nonce })?;
        let Msg::Auth { digest } = self.next(rd, out, cancel, idle, Some(HANDSHAKE_LIMIT))? else {
            return Err(Error::Protocol("no code".into()));
        };
        if digest != auth_digest(&nonce, &self.code) {
            self.wrong += 1;
            if self.wrong >= MAX_WRONG_CODES {
                self.wrong = 0;
                self.code = new_code();
                write_msg(out, &Msg::AuthFail { tries_left: 0, new_code: true })?;
                emit(Event::CodeChanged { code: self.code.clone() });
                return Err(Error::TooManyTries);
            }
            let tries_left = MAX_WRONG_CODES - self.wrong;
            write_msg(out, &Msg::AuthFail { tries_left, new_code: false })?;
            emit(Event::WrongCode { tries_left });
            return Err(Error::BadCode { tries_left });
        }
        write_msg(out, &Msg::AuthOk)?;
        // the name goes on a screen: no more of it than fits one
        emit(Event::SenderConnected { peer, name: name.chars().filter(|c| !c.is_control()).take(64).collect() });

        // manifest and plan
        let Msg::Manifest(manifest) = self.next(rd, out, cancel, Duration::from_secs(600), None)? else {
            return Err(Error::Protocol("no manifest".into()));
        };
        let total = match check_manifest(&manifest) {
            Ok(t) => t,
            Err(e) => {
                let _ = write_msg(out, &Msg::Reject { message: e.to_string() });
                return Err(e);
            }
        };
        let staging = staging_dir(&self.cfg.dest);
        std::fs::create_dir_all(&staging)?;
        let mut progress_cb = |p: &Progress| emit(Event::Progress(p.clone()));
        let mut meter = Meter::new(&mut progress_cb, Phase::Preparing, manifest.len(), total);
        let plan = self.make_plan(&staging, &manifest, &mut meter, cancel)?;
        let already: u64 = plan.iter().zip(&manifest).map(|(&h, e)| if h == COMPLETE { e.size } else { h }).sum();
        write_msg(out, &Msg::Plan(plan.clone()))?;
        emit(Event::Manifest { files: manifest.len(), bytes: total, already_there: already });
        meter.phase(Phase::Copying, manifest.len(), total);
        meter.skip_bytes(already);

        // data
        let mut complete: Vec<bool> = plan.iter().map(|&h| h == COMPLETE).collect();
        let mut active: Option<Active> = None;
        loop {
            match self.next(rd, out, cancel, idle, None)? {
                Msg::FileStart { index, offset } => {
                    if active.is_some() {
                        return Err(Error::Protocol("a file started inside a file".into()));
                    }
                    let i = index as usize;
                    let e = manifest.get(i).ok_or_else(|| Error::Protocol("a file index out of range".into()))?;
                    if offset > e.size {
                        return Err(Error::Protocol("an offset beyond the file".into()));
                    }
                    meter.set_current(&e.path);
                    let part = part_path(&join_rel(&staging, &e.path)?);
                    if let Some(parent) = part.parent() {
                        std::fs::create_dir_all(parent)?;
                    }
                    let mut file = std::fs::OpenOptions::new().create(true).read(true).write(true).truncate(offset == 0).open(&part)?;
                    let mut hasher = Sha256::new();
                    if offset > 0 {
                        if file.metadata()?.len() < offset {
                            return Err(Error::Protocol("the sender continues beyond what is here".into()));
                        }
                        file.set_len(offset)?;
                        let mut left = offset;
                        let mut buf = vec![0u8; 1 << 20];
                        while left > 0 {
                            let n = file.read(&mut buf[..left.min(1 << 20) as usize])?;
                            if n == 0 {
                                return Err(Error::Protocol("a partial file shrank".into()));
                            }
                            hasher.update(&buf[..n]);
                            left -= n as u64;
                        }
                        file.seek(SeekFrom::Start(offset))?;
                    }
                    active = Some(Active { index: i, part, file, hasher, written: offset });
                }
                Msg::Chunk(data) => {
                    let a = active.as_mut().ok_or_else(|| Error::Protocol("data outside a file".into()))?;
                    if a.written + data.len() as u64 > manifest[a.index].size {
                        return Err(Error::Protocol("more data than the file's size".into()));
                    }
                    a.file.write_all(&data)?;
                    a.hasher.update(&data);
                    a.written += data.len() as u64;
                    meter.add_bytes(data.len() as u64);
                }
                Msg::FileEnd { index } => {
                    let a = active.take().ok_or_else(|| Error::Protocol("a file ended that did not start".into()))?;
                    if a.index != index as usize {
                        return Err(Error::Protocol("a different file ended".into()));
                    }
                    let e = &manifest[a.index];
                    let Active { part, file, hasher, written, .. } = a;
                    drop(file);
                    let good = written == e.size && <[u8; 32]>::from(hasher.finalize()) == e.sha256;
                    if good {
                        let final_path = join_rel(&staging, &e.path)?;
                        let _ = std::fs::remove_file(&final_path);
                        std::fs::rename(&part, &final_path)?;
                        complete[index as usize] = true;
                        meter.file_done();
                    } else {
                        let _ = std::fs::remove_file(&part);
                        meter.sub_bytes(e.size);
                    }
                }
                Msg::Done => {
                    if active.is_some() {
                        return Err(Error::Protocol("done inside a file".into()));
                    }
                    let failed: Vec<u32> = complete.iter().enumerate().filter(|&(_, &c)| !c).map(|(i, _)| i as u32).collect();
                    write_msg(out, &Msg::Result { failed: failed.clone() })?;
                    if failed.is_empty() {
                        break;
                    }
                }
                other => return Err(Error::Protocol(format!("unexpected {other:?} while receiving"))),
            }
        }

        // validate and install
        match finish_install(&staging, &self.cfg.dest, &mut meter, cancel) {
            Ok(report) => {
                // the data is in place: a sender that has gone away meanwhile does not change that
                let _ = write_msg(out, &Msg::Installed { ok: true, message: String::new() });
                Ok(report)
            }
            Err(e) => {
                let _ = write_msg(out, &Msg::Installed { ok: false, message: e.to_string() });
                // what failed validation is not worth resuming from
                let _ = std::fs::remove_dir_all(&staging);
                Err(e)
            }
        }
    }

    /// What the staging folder already holds of each manifest entry (see [`Msg::Plan`]).
    fn make_plan(&self, staging: &Path, manifest: &[ManifestEntry], meter: &mut Meter<'_>, cancel: &CancelToken) -> Result<Vec<u64>> {
        let mut keep = HashSet::with_capacity(manifest.len() * 2);
        for e in manifest {
            let p = join_rel(staging, &e.path)?;
            keep.insert(part_path(&p));
            keep.insert(p);
        }
        prune(staging, &keep);
        let mut plan = Vec::with_capacity(manifest.len());
        for e in manifest {
            if cancel.is_cancelled() {
                return Err(Error::Cancelled);
            }
            let final_path = join_rel(staging, &e.path)?;
            let part = part_path(&final_path);
            let mut have = 0u64;
            if let Ok(md) = std::fs::metadata(&final_path) {
                if md.is_file() && md.len() == e.size && hash_file(&final_path).is_ok_and(|h| h == e.sha256) {
                    have = COMPLETE;
                } else {
                    let _ = std::fs::remove_file(&final_path);
                }
            }
            if have == 0
                && let Ok(md) = std::fs::metadata(&part)
            {
                if md.is_file() && md.len() < e.size {
                    have = md.len();
                } else {
                    let _ = std::fs::remove_file(&part);
                }
            }
            plan.push(have);
            meter.add_bytes(e.size);
            meter.file_done();
        }
        Ok(plan)
    }
}
