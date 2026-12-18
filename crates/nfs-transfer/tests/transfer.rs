//! The protocol over loopback: success, wrong code, resume after a cut connection, a corrupted chunk, cancel.

use nfs_transfer::dataset::{DirSource, Source, validate};
use nfs_transfer::recv::{Event, Receiver, ReceiverConfig};
use nfs_transfer::send::{SendOptions, send};
use nfs_transfer::{CancelToken, Error};
use std::io::{Read, Write};
use std::net::{SocketAddr, TcpListener, TcpStream};
use std::path::{Path, PathBuf};
use std::sync::mpsc::{Receiver as Rx, channel};
use std::thread::JoinHandle;
use std::time::Duration;

fn scratch(name: &str) -> PathBuf {
    let p = std::env::temp_dir().join(format!("nfs-transfer-it-{}-{name}", std::process::id()));
    let _ = std::fs::remove_dir_all(&p);
    std::fs::create_dir_all(&p).unwrap();
    p
}

/// A minimal valid set plus one big pseudo-random file.
fn write_set(root: &Path, big: usize) {
    let put = |rel: &str, head: &[u8], len: usize| {
        let p = root.join(rel);
        std::fs::create_dir_all(p.parent().unwrap()).unwrap();
        let mut v = head.to_vec();
        v.resize(len.max(head.len()), 0x5A);
        std::fs::write(p, v).unwrap();
    };
    put("GameData/Render/common.fsh", b"SHPI", 2000);
    put("GameData/CarModel/carcmn.fsh", b"SHPI", 2000);
    put("GameData/CarModel/993.crp", &[0x10, 0xFB, 0, 0], 2000);
    put("GameData/CarModel/993.tpg", b"x", 200);
    put("GameData/Track/alps.crp", &[0x10, 0xFB, 0, 0], 3000);
    put("GameData/Track/alps.fsh", b"SHPI", 3000);
    put("GameData/Track/alps.edg", b"x", 200);
    put("GameData/Simulation/CarData/356Acabrio13.sim", b"1956", 200);
    put("GameData/Simulation/AI/TRAFCFG.DAT", b"x", 108);
    put("GameData/Sounds/356Acabrio13.spl", b"x", 52);
    put("FEData/Data/nfs5.car", b"L", 2000);
    put("FEData/Data/NFS5.CRP", b"P", 2000);
    put("FEData/Locale/festrings.loc", b"LOCH", 2000);
    put("FEData/Layouts/Audio.lay", b"x", 100);
    put("FEData/Movies/ch1.mad", b"MADk", 2000);
    put("version.txt", b"3.2", 3);
    put("GameData/Track/empty.bin", b"", 0);
    let mut x = 0x9E3779B97F4A7C15u64;
    let v: Vec<u8> = (0..big)
        .map(|_| {
            x ^= x << 13;
            x ^= x >> 7;
            x ^= x << 17;
            (x >> 24) as u8
        })
        .collect();
    std::fs::create_dir_all(root.join("GameData/Music")).unwrap();
    std::fs::write(root.join("GameData/Music/big.bin"), v).unwrap();
}

fn tree(root: &Path) -> Vec<(String, Vec<u8>)> {
    let src = DirSource::scan(root).unwrap();
    src.files()
        .iter()
        .map(|f| {
            let mut v = Vec::new();
            src.open(f, 0).unwrap().read_to_end(&mut v).unwrap();
            (f.path.clone(), v)
        })
        .collect()
}

struct Running {
    port: u16,
    code: String,
    events: Rx<Event>,
    cancel: CancelToken,
    handle: JoinHandle<Result<nfs_transfer::dataset::Report, Error>>,
}

fn start_receiver(dest: &Path) -> Running {
    start_receiver_with(dest, false)
}

/// `cancel_at_manifest`: the receiver cancels itself the moment the manifest has arrived (a deterministic "cancel on the device").
fn start_receiver_with(dest: &Path, cancel_at_manifest: bool) -> Running {
    let mut rx = Receiver::bind(ReceiverConfig::new(dest, "Test device")).unwrap();
    let (port, code) = (rx.port(), rx.code().to_string());
    let (tx, events) = channel();
    let cancel = CancelToken::new();
    let c2 = cancel.clone();
    let c3 = cancel.clone();
    let handle = std::thread::spawn(move || {
        rx.run(
            &mut |e| {
                if cancel_at_manifest && matches!(e, Event::Manifest { .. }) {
                    c3.cancel();
                }
                drop(tx.send(e))
            },
            &c2,
        )
    });
    Running { port, code, events, cancel, handle }
}

fn addr(port: u16) -> Vec<SocketAddr> {
    vec![SocketAddr::from(([127, 0, 0, 1], port))]
}

/// What the proxy does to the sender -> receiver bytes of its first connection.
#[derive(Clone, Copy)]
enum Fault {
    None,
    /// close both sides after this many bytes
    Cut(usize),
    /// flip one bit of the byte at this offset
    Flip(usize),
}

/// A TCP proxy to `target` that applies `fault` to the first connection and is transparent afterwards.
fn proxy(target: u16, fault: Fault) -> u16 {
    let l = TcpListener::bind("127.0.0.1:0").unwrap();
    let port = l.local_addr().unwrap().port();
    std::thread::spawn(move || {
        let mut first = true;
        for c in l.incoming() {
            let Ok(client) = c else { break };
            let fault = if first { fault } else { Fault::None };
            first = false;
            let server = TcpStream::connect(("127.0.0.1", target)).unwrap();
            let (mut c_r, mut s_w) = (client.try_clone().unwrap(), server.try_clone().unwrap());
            let (mut s_r, mut c_w) = (server.try_clone().unwrap(), client.try_clone().unwrap());
            let (c_all, s_all) = (client, server);
            std::thread::spawn(move || {
                let mut seen = 0usize;
                let mut buf = vec![0u8; 16 * 1024];
                loop {
                    let n = match c_r.read(&mut buf) {
                        Ok(0) | Err(_) => break,
                        Ok(n) => n,
                    };
                    match fault {
                        Fault::Cut(at) if seen + n >= at => {
                            let _ = s_w.write_all(&buf[..at - seen]);
                            let _ = c_all.shutdown(std::net::Shutdown::Both);
                            let _ = s_all.shutdown(std::net::Shutdown::Both);
                            return;
                        }
                        Fault::Flip(at) if seen <= at && at < seen + n => buf[at - seen] ^= 0x10,
                        _ => {}
                    }
                    seen += n;
                    if s_w.write_all(&buf[..n]).is_err() {
                        break;
                    }
                }
                let _ = s_w.shutdown(std::net::Shutdown::Write);
            });
            std::thread::spawn(move || {
                let mut buf = vec![0u8; 16 * 1024];
                while let Ok(n) = s_r.read(&mut buf) {
                    if n == 0 || c_w.write_all(&buf[..n]).is_err() {
                        break;
                    }
                }
                let _ = c_w.shutdown(std::net::Shutdown::Write);
            });
        }
    });
    port
}

fn opts() -> SendOptions {
    SendOptions { sender_name: "test sender".into(), connect_timeout: Duration::from_secs(3), idle_timeout: Duration::from_secs(10) }
}

fn wait_event(rx: &Rx<Event>, pred: impl Fn(&Event) -> bool) -> Event {
    loop {
        let e = rx.recv_timeout(Duration::from_secs(20)).expect("an event");
        if pred(&e) {
            return e;
        }
    }
}

#[test]
fn a_set_arrives_byte_identical_and_validates() {
    let tmp = scratch("ok");
    write_set(&tmp.join("src"), 3_000_000);
    let src = DirSource::scan(&tmp.join("src")).unwrap();
    let dest = tmp.join("dest/game");
    let r = start_receiver(&dest);
    let mut last = None;
    let rep = send(&src, &addr(r.port), &r.code, &opts(), &mut |p| last = Some(p.clone()), &CancelToken::new()).unwrap();
    assert_eq!(rep.files, src.files().len());
    assert_eq!(rep.already_there, 0);
    assert_eq!(rep.resent_files, 0);
    let installed = r.handle.join().unwrap().unwrap();
    assert!(installed.is_ok());
    assert_eq!(tree(&dest), tree(&tmp.join("src")));
    assert!(validate(&DirSource::scan(&dest).unwrap()).is_ok());
    let l = last.unwrap();
    assert_eq!(l.bytes_done, l.bytes_total);
    assert!(!dest.with_file_name("game.incoming").exists());
    std::fs::remove_dir_all(tmp).unwrap();
}

#[test]
fn a_wrong_code_is_refused_five_times_then_the_code_changes() {
    let tmp = scratch("code");
    write_set(&tmp.join("src"), 1000);
    let src = DirSource::scan(&tmp.join("src")).unwrap();
    let dest = tmp.join("dest");
    let r = start_receiver(&dest);
    let wrong = if r.code == "0000" { "1111" } else { "0000" };
    for left in (1..=4).rev() {
        match send(&src, &addr(r.port), wrong, &opts(), &mut |_| {}, &CancelToken::new()) {
            Err(Error::BadCode { tries_left }) => assert_eq!(tries_left, left),
            other => panic!("{other:?}"),
        }
    }
    assert!(matches!(send(&src, &addr(r.port), wrong, &opts(), &mut |_| {}, &CancelToken::new()), Err(Error::TooManyTries)));
    let Event::CodeChanged { code: new_code } = wait_event(&r.events, |e| matches!(e, Event::CodeChanged { .. })) else { unreachable!() };
    assert_eq!(new_code.len(), 4);
    // the old code works no more (unless the new one happens to be the same), the new one does
    if new_code != r.code {
        assert!(matches!(send(&src, &addr(r.port), &r.code, &opts(), &mut |_| {}, &CancelToken::new()), Err(Error::BadCode { .. })));
    }
    send(&src, &addr(r.port), &new_code, &opts(), &mut |_| {}, &CancelToken::new()).unwrap();
    r.handle.join().unwrap().unwrap();
    assert!(dest.join("GameData").is_dir());
    std::fs::remove_dir_all(tmp).unwrap();
}

#[test]
fn a_cut_connection_resumes_from_the_partial_file() {
    let tmp = scratch("resume");
    write_set(&tmp.join("src"), 3_000_000);
    let src = DirSource::scan(&tmp.join("src")).unwrap();
    let dest = tmp.join("dest");
    let r = start_receiver(&dest);
    let p = proxy(r.port, Fault::Cut(1_500_000));
    let e = send(&src, &addr(p), &r.code, &opts(), &mut |_| {}, &CancelToken::new()).unwrap_err();
    assert!(matches!(e, Error::Io(_) | Error::Timeout | Error::Protocol(_)), "{e:?}");
    wait_event(&r.events, |e| matches!(e, Event::TransferFailed { .. }));
    assert!(!dest.exists(), "nothing is installed from a cut transfer");
    let part = std::fs::metadata(tmp.join("dest.incoming/GameData/Music/big.bin.part")).map(|m| m.len()).unwrap_or(0);
    assert!(part > 1_000_000, "the partial file is kept ({part} bytes)");
    // again, directly
    let rep = send(&src, &addr(r.port), &r.code, &opts(), &mut |_| {}, &CancelToken::new()).unwrap();
    assert!(rep.already_there >= part, "{} < {part}", rep.already_there);
    r.handle.join().unwrap().unwrap();
    assert_eq!(tree(&dest), tree(&tmp.join("src")));
    std::fs::remove_dir_all(tmp).unwrap();
}

#[test]
fn a_corrupted_chunk_is_sent_again() {
    let tmp = scratch("flip");
    write_set(&tmp.join("src"), 3_000_000);
    let src = DirSource::scan(&tmp.join("src")).unwrap();
    let dest = tmp.join("dest");
    let r = start_receiver(&dest);
    let p = proxy(r.port, Fault::Flip(900_000));
    let rep = send(&src, &addr(p), &r.code, &opts(), &mut |_| {}, &CancelToken::new()).unwrap();
    assert_eq!(rep.resent_files, 1);
    r.handle.join().unwrap().unwrap();
    assert_eq!(tree(&dest), tree(&tmp.join("src")));
    std::fs::remove_dir_all(tmp).unwrap();
}

/// A source that cancels when the big file is opened the second time (the first is the manifest's hashing pass, the
/// second the data phase): a deterministic "cancel in the middle of the transfer".
struct CancelOnSecondOpen<'a> {
    inner: &'a DirSource,
    cancel: CancelToken,
    opens: std::sync::atomic::AtomicUsize,
}

impl Source for CancelOnSecondOpen<'_> {
    fn files(&self) -> &[nfs_transfer::dataset::SourceFile] {
        self.inner.files()
    }
    fn open(&self, f: &nfs_transfer::dataset::SourceFile, off: u64) -> nfs_transfer::Result<Box<dyn Read + Send + '_>> {
        if f.path.ends_with("big.bin") && self.opens.fetch_add(1, std::sync::atomic::Ordering::SeqCst) == 1 {
            self.cancel.cancel();
        }
        self.inner.open(f, off)
    }
    fn describe(&self) -> String {
        self.inner.describe()
    }
}

#[test]
fn the_sender_can_cancel_and_the_receiver_keeps_listening() {
    let tmp = scratch("cancel-s");
    write_set(&tmp.join("src"), 6_000_000);
    let dir = DirSource::scan(&tmp.join("src")).unwrap();
    let dest = tmp.join("dest");
    let r = start_receiver(&dest);
    let cancel = CancelToken::new();
    let src = CancelOnSecondOpen { inner: &dir, cancel: cancel.clone(), opens: Default::default() };
    let e = send(&src, &addr(r.port), &r.code, &opts(), &mut |_| {}, &cancel).unwrap_err();
    assert!(matches!(e, Error::Cancelled), "{e:?}");
    let Event::TransferFailed { message, .. } = wait_event(&r.events, |e| matches!(e, Event::TransferFailed { .. })) else { unreachable!() };
    assert!(message.contains("cancel"), "{message}");
    assert!(!dest.exists());
    // the receiver is still there
    send(&dir, &addr(r.port), &r.code, &opts(), &mut |_| {}, &CancelToken::new()).unwrap();
    r.handle.join().unwrap().unwrap();
    assert!(dest.join("GameData").is_dir());
    std::fs::remove_dir_all(tmp).unwrap();
}

#[test]
fn the_receiver_can_cancel_and_the_sender_hears_of_it() {
    let tmp = scratch("cancel-r");
    write_set(&tmp.join("src"), 40_000_000);
    let src = DirSource::scan(&tmp.join("src")).unwrap();
    let dest = tmp.join("dest");
    let r = start_receiver_with(&dest, true);
    let e = send(&src, &addr(r.port), &r.code, &opts(), &mut |_| {}, &CancelToken::new()).unwrap_err();
    assert!(matches!(e, Error::PeerCancelled(_) | Error::Io(_)), "{e:?}");
    assert!(matches!(r.handle.join().unwrap(), Err(Error::Cancelled)));
    assert!(!dest.exists());
    std::fs::remove_dir_all(tmp).unwrap();
}

#[test]
fn an_incomplete_set_is_not_sent() {
    let tmp = scratch("incomplete");
    write_set(&tmp.join("src"), 1000);
    std::fs::remove_file(tmp.join("src/FEData/Locale/festrings.loc")).unwrap();
    let src = DirSource::scan(&tmp.join("src")).unwrap();
    let r = start_receiver(&tmp.join("dest"));
    let e = send(&src, &addr(r.port), &r.code, &opts(), &mut |_| {}, &CancelToken::new()).unwrap_err();
    assert!(matches!(e, Error::Invalid(_)), "{e:?}");
    r.cancel.cancel();
    assert!(matches!(r.handle.join().unwrap(), Err(Error::Cancelled)));
    std::fs::remove_dir_all(tmp).unwrap();
}

#[test]
fn a_hostile_manifest_is_rejected() {
    use nfs_transfer::wire::{ManifestEntry, Msg, PROTOCOL_VERSION, auth_digest, write_msg, FrameReader};
    let tmp = scratch("evil");
    let r = start_receiver(&tmp.join("dest"));
    let mut s = TcpStream::connect(("127.0.0.1", r.port)).unwrap();
    s.set_read_timeout(Some(Duration::from_millis(200))).unwrap();
    let mut rd = FrameReader::new(s.try_clone().unwrap());
    let next = |rd: &mut FrameReader<TcpStream>| loop {
        if let Some(m) = rd.poll().unwrap() {
            return m;
        }
    };
    write_msg(&mut s, &Msg::Hello { proto: PROTOCOL_VERSION, name: "evil".into() }).unwrap();
    let Msg::Challenge { nonce, .. } = next(&mut rd) else { panic!() };
    write_msg(&mut s, &Msg::Auth { digest: auth_digest(&nonce, &r.code) }).unwrap();
    assert_eq!(next(&mut rd), Msg::AuthOk);
    write_msg(&mut s, &Msg::Manifest(vec![ManifestEntry { path: "GameData/../../escape".into(), size: 1, sha256: [0; 32] }])).unwrap();
    assert!(matches!(next(&mut rd), Msg::Reject { .. }));
    assert!(!tmp.join("escape").exists());
    r.cancel.cancel();
    let _ = r.handle.join();
    std::fs::remove_dir_all(tmp).unwrap();
}

/// A peer that sends a byte now and then, and one that says nothing, hold the receiver for a few seconds only; a cancel is heard meanwhile.
#[test]
fn a_dripping_peer_does_not_hold_the_receiver() {
    let tmp = scratch("drip");
    let dest = tmp.join("dest");
    let r = start_receiver(&dest);
    let port = r.port;
    let drip = std::thread::spawn(move || {
        let mut s = TcpStream::connect(("127.0.0.1", port)).unwrap();
        // a header that announces 8 MB, then a byte every 50 ms
        let _ = s.write_all(&[1, 0, 0, 0x7F, 0]);
        let t = std::time::Instant::now();
        while t.elapsed() < Duration::from_secs(20) && s.write_all(&[0]).is_ok() {
            std::thread::sleep(Duration::from_millis(50));
        }
        t.elapsed()
    });
    wait_event(&r.events, |e| matches!(e, Event::TransferFailed { lost: true, .. }));
    assert!(drip.join().unwrap() < Duration::from_secs(10));
    // a second one, and the cancel while it drips
    let mut s = TcpStream::connect(("127.0.0.1", port)).unwrap();
    s.write_all(&[1, 0, 0, 0x7F, 0]).unwrap();
    std::thread::sleep(Duration::from_millis(300));
    let t = std::time::Instant::now();
    r.cancel.cancel();
    assert!(matches!(r.handle.join().unwrap(), Err(Error::Cancelled)));
    assert!(t.elapsed() < Duration::from_secs(2));
    std::fs::remove_dir_all(tmp).unwrap();
}

/// What an earlier try with other data left in the staging folder is not installed.
#[test]
fn the_rest_of_another_set_is_not_installed() {
    let tmp = scratch("stale");
    write_set(&tmp.join("src"), 1000);
    let src = DirSource::scan(&tmp.join("src")).unwrap();
    let dest = tmp.join("dest");
    let staging = nfs_transfer::install::staging_dir(&dest);
    std::fs::create_dir_all(staging.join("GameData/Other")).unwrap();
    std::fs::write(staging.join("GameData/Other/left.bin"), b"old").unwrap();
    std::fs::write(staging.join("GameData/Other/left2.bin.part"), b"old").unwrap();
    let r = start_receiver(&dest);
    send(&src, &addr(r.port), &r.code, &opts(), &mut |_| {}, &CancelToken::new()).unwrap();
    r.handle.join().unwrap().unwrap();
    assert_eq!(tree(&dest), tree(&tmp.join("src")));
    assert!(!dest.join("GameData/Other").exists());
    std::fs::remove_dir_all(tmp).unwrap();
}
