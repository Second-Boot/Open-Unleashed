//! The transfer protocol's framing and messages (`RE/notes/mobile-data-import.md` has the full description).
//!
//! A frame is `[type: u8][len: u32 LE][payload]`, payload at most [`MAX_FRAME`]. Integers are little-endian, strings
//! are `u16 len + UTF-8`. Nothing here is the game's own network protocol (that one is UDP 9442, `nfs-net`).

use crate::{Error, Result};
use sha2::{Digest, Sha256};
use std::io::{Read, Write};

/// Bumped when the messages change in a way an older peer cannot follow.
pub const PROTOCOL_VERSION: u16 = 1;
/// The largest payload a peer accepts (the manifest of a full game is about 150 KB).
pub const MAX_FRAME: usize = 8 << 20;
/// How much file data one `Chunk` carries.
pub const CHUNK: usize = 256 * 1024;
/// How many wrong codes the receiver tolerates before it makes a new one.
pub const MAX_WRONG_CODES: u32 = 5;

/// A `Plan` entry for a file the receiver already has, intact.
pub const COMPLETE: u64 = u64::MAX;

/// One file of the manifest.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ManifestEntry {
    pub path: String,
    pub size: u64,
    pub sha256: [u8; 32],
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Msg {
    /// sender -> receiver: first message
    Hello { proto: u16, name: String },
    /// receiver -> sender: the device's name and a nonce for the code proof
    Challenge { proto: u16, name: String, nonce: [u8; 16] },
    /// sender -> receiver: `SHA-256("OUXF1" || nonce || code)`
    Auth { digest: [u8; 32] },
    AuthOk,
    /// receiver -> sender: wrong code; with `new_code` the receiver has made a new one and closes
    AuthFail { tries_left: u32, new_code: bool },
    /// sender -> receiver: every file of the set
    Manifest(Vec<ManifestEntry>),
    /// receiver -> sender: per manifest entry the bytes it already holds, or [`COMPLETE`] when the file is there and verified
    Plan(Vec<u64>),
    /// sender -> receiver: the data of file `index` from `offset` on follows
    FileStart { index: u32, offset: u64 },
    Chunk(Vec<u8>),
    FileEnd { index: u32 },
    /// sender -> receiver: every file of this round has been sent
    Done,
    /// receiver -> sender: after `Done`, the files whose hash did not match (empty = all good, installing starts)
    Result { failed: Vec<u32> },
    /// receiver -> sender: the last message, after validating and installing
    Installed { ok: bool, message: String },
    /// either way: stop now
    Cancel { reason: String },
    /// receiver -> sender: not accepted (versions, a bad manifest)
    Reject { message: String },
}

mod ty {
    pub const HELLO: u8 = 1;
    pub const CHALLENGE: u8 = 2;
    pub const AUTH: u8 = 3;
    pub const AUTH_OK: u8 = 4;
    pub const AUTH_FAIL: u8 = 5;
    pub const MANIFEST: u8 = 6;
    pub const PLAN: u8 = 7;
    pub const FILE_START: u8 = 8;
    pub const CHUNK: u8 = 9;
    pub const FILE_END: u8 = 10;
    pub const DONE: u8 = 11;
    pub const RESULT: u8 = 12;
    pub const INSTALLED: u8 = 13;
    pub const CANCEL: u8 = 14;
    pub const REJECT: u8 = 15;
}

/// The proof of knowing the code without sending it in the clear (it is not a secret against someone who records the
/// exchange: four digits fall to a search in no time. The code's job is to make a sender pick the right device).
pub fn auth_digest(nonce: &[u8; 16], code: &str) -> [u8; 32] {
    let mut h = Sha256::new();
    h.update(b"OUXF1");
    h.update(nonce);
    h.update(code.as_bytes());
    h.finalize().into()
}

fn put_str(o: &mut Vec<u8>, s: &str) {
    let b = s.as_bytes();
    let b = &b[..b.len().min(u16::MAX as usize)];
    o.extend_from_slice(&(b.len() as u16).to_le_bytes());
    o.extend_from_slice(b);
}

struct Dec<'a>(&'a [u8]);

impl<'a> Dec<'a> {
    fn take(&mut self, n: usize) -> Result<&'a [u8]> {
        if self.0.len() < n {
            return Err(Error::Protocol("a message is cut short".into()));
        }
        let (a, b) = self.0.split_at(n);
        self.0 = b;
        Ok(a)
    }
    fn u8(&mut self) -> Result<u8> {
        Ok(self.take(1)?[0])
    }
    fn u16(&mut self) -> Result<u16> {
        Ok(u16::from_le_bytes(self.take(2)?.try_into().unwrap()))
    }
    fn u32(&mut self) -> Result<u32> {
        Ok(u32::from_le_bytes(self.take(4)?.try_into().unwrap()))
    }
    fn u64(&mut self) -> Result<u64> {
        Ok(u64::from_le_bytes(self.take(8)?.try_into().unwrap()))
    }
    fn str(&mut self) -> Result<String> {
        let n = self.u16()? as usize;
        Ok(String::from_utf8_lossy(self.take(n)?).into_owned())
    }
    fn arr<const N: usize>(&mut self) -> Result<[u8; N]> {
        Ok(self.take(N)?.try_into().unwrap())
    }
    fn end(&self) -> Result<()> {
        if self.0.is_empty() { Ok(()) } else { Err(Error::Protocol("a message has trailing bytes".into())) }
    }
}

impl Msg {
    /// The whole frame, header included.
    pub fn encode(&self) -> Vec<u8> {
        let mut p = Vec::new();
        let t = match self {
            Msg::Hello { proto, name } => {
                p.extend_from_slice(&proto.to_le_bytes());
                put_str(&mut p, name);
                ty::HELLO
            }
            Msg::Challenge { proto, name, nonce } => {
                p.extend_from_slice(&proto.to_le_bytes());
                put_str(&mut p, name);
                p.extend_from_slice(nonce);
                ty::CHALLENGE
            }
            Msg::Auth { digest } => {
                p.extend_from_slice(digest);
                ty::AUTH
            }
            Msg::AuthOk => ty::AUTH_OK,
            Msg::AuthFail { tries_left, new_code } => {
                p.extend_from_slice(&tries_left.to_le_bytes());
                p.push(*new_code as u8);
                ty::AUTH_FAIL
            }
            Msg::Manifest(v) => {
                p.extend_from_slice(&(v.len() as u32).to_le_bytes());
                for e in v {
                    put_str(&mut p, &e.path);
                    p.extend_from_slice(&e.size.to_le_bytes());
                    p.extend_from_slice(&e.sha256);
                }
                ty::MANIFEST
            }
            Msg::Plan(v) => {
                p.extend_from_slice(&(v.len() as u32).to_le_bytes());
                for x in v {
                    p.extend_from_slice(&x.to_le_bytes());
                }
                ty::PLAN
            }
            Msg::FileStart { index, offset } => {
                p.extend_from_slice(&index.to_le_bytes());
                p.extend_from_slice(&offset.to_le_bytes());
                ty::FILE_START
            }
            Msg::Chunk(d) => {
                p.extend_from_slice(d);
                ty::CHUNK
            }
            Msg::FileEnd { index } => {
                p.extend_from_slice(&index.to_le_bytes());
                ty::FILE_END
            }
            Msg::Done => ty::DONE,
            Msg::Result { failed } => {
                p.extend_from_slice(&(failed.len() as u32).to_le_bytes());
                for x in failed {
                    p.extend_from_slice(&x.to_le_bytes());
                }
                ty::RESULT
            }
            Msg::Installed { ok, message } => {
                p.push(*ok as u8);
                put_str(&mut p, message);
                ty::INSTALLED
            }
            Msg::Cancel { reason } => {
                put_str(&mut p, reason);
                ty::CANCEL
            }
            Msg::Reject { message } => {
                put_str(&mut p, message);
                ty::REJECT
            }
        };
        let mut out = Vec::with_capacity(5 + p.len());
        out.push(t);
        out.extend_from_slice(&(p.len() as u32).to_le_bytes());
        out.extend_from_slice(&p);
        out
    }

    pub fn decode(t: u8, payload: &[u8]) -> Result<Msg> {
        let mut d = Dec(payload);
        let m = match t {
            ty::HELLO => Msg::Hello { proto: d.u16()?, name: d.str()? },
            ty::CHALLENGE => Msg::Challenge { proto: d.u16()?, name: d.str()?, nonce: d.arr()? },
            ty::AUTH => Msg::Auth { digest: d.arr()? },
            ty::AUTH_OK => Msg::AuthOk,
            ty::AUTH_FAIL => Msg::AuthFail { tries_left: d.u32()?, new_code: d.u8()? != 0 },
            ty::MANIFEST => {
                let n = d.u32()? as usize;
                // an entry is at least 2 + 8 + 32 bytes: a count the payload cannot hold is a lie
                if n > payload.len() / 42 + 1 {
                    return Err(Error::Protocol("a manifest longer than its message".into()));
                }
                let mut v = Vec::with_capacity(n);
                for _ in 0..n {
                    v.push(ManifestEntry { path: d.str()?, size: d.u64()?, sha256: d.arr()? });
                }
                Msg::Manifest(v)
            }
            ty::PLAN => {
                let n = d.u32()? as usize;
                if n > payload.len() / 8 + 1 {
                    return Err(Error::Protocol("a plan longer than its message".into()));
                }
                Msg::Plan((0..n).map(|_| d.u64()).collect::<Result<_>>()?)
            }
            ty::FILE_START => Msg::FileStart { index: d.u32()?, offset: d.u64()? },
            ty::CHUNK => return Ok(Msg::Chunk(payload.to_vec())),
            ty::FILE_END => Msg::FileEnd { index: d.u32()? },
            ty::DONE => Msg::Done,
            ty::RESULT => {
                let n = d.u32()? as usize;
                if n > payload.len() / 4 + 1 {
                    return Err(Error::Protocol("a result longer than its message".into()));
                }
                Msg::Result { failed: (0..n).map(|_| d.u32()).collect::<Result<_>>()? }
            }
            ty::INSTALLED => Msg::Installed { ok: d.u8()? != 0, message: d.str()? },
            ty::CANCEL => Msg::Cancel { reason: d.str()? },
            ty::REJECT => Msg::Reject { message: d.str()? },
            other => return Err(Error::Protocol(format!("unknown message type {other}"))),
        };
        d.end()?;
        Ok(m)
    }
}

/// Writes one message.
pub fn write_msg(w: &mut impl Write, m: &Msg) -> Result<()> {
    w.write_all(&m.encode())?;
    w.flush()?;
    Ok(())
}

/// Writes a `Chunk` frame straight from `data` (one write, no copy into a message).
pub fn write_chunk(w: &mut impl Write, scratch: &mut Vec<u8>, data: &[u8]) -> Result<()> {
    scratch.clear();
    scratch.push(ty::CHUNK);
    scratch.extend_from_slice(&(data.len() as u32).to_le_bytes());
    scratch.extend_from_slice(data);
    w.write_all(scratch)?;
    Ok(())
}

/// Reads frames from a stream whose reads may time out: a timeout in the middle of a frame keeps what has arrived.
pub struct FrameReader<R: Read> {
    r: R,
    hdr: [u8; 5],
    hlen: usize,
    payload: Vec<u8>,
    plen: usize,
    received: u64,
}

impl<R: Read> FrameReader<R> {
    pub fn new(r: R) -> Self {
        Self { r, hdr: [0; 5], hlen: 0, payload: Vec::new(), plen: 0, received: 0 }
    }

    /// Bytes that have arrived so far: a caller sees by it whether a slow message still moves.
    pub fn received(&self) -> u64 {
        self.received
    }

    /// The next message, or `None` when the read timed out first or brought only a part of it: the caller gets to look at its
    /// cancel flag and its clock however slowly the other side sends.
    pub fn poll(&mut self) -> Result<Option<Msg>> {
        loop {
            if self.hlen < 5 {
                match self.r.read(&mut self.hdr[self.hlen..]) {
                    Ok(0) => return Err(Error::Io(std::io::Error::new(std::io::ErrorKind::UnexpectedEof, "the other side closed the connection"))),
                    Ok(n) => {
                        self.hlen += n;
                        self.received += n as u64;
                    }
                    Err(e) if matches!(e.kind(), std::io::ErrorKind::WouldBlock | std::io::ErrorKind::TimedOut) => return Ok(None),
                    Err(e) if e.kind() == std::io::ErrorKind::Interrupted => continue,
                    Err(e) => return Err(e.into()),
                }
                if self.hlen < 5 {
                    return Ok(None);
                }
                let len = u32::from_le_bytes(self.hdr[1..5].try_into().unwrap()) as usize;
                if len > MAX_FRAME {
                    return Err(Error::Protocol(format!("a message of {len} bytes is too long")));
                }
                self.payload.clear();
                self.payload.resize(len, 0);
                self.plen = 0;
            }
            let len = self.payload.len();
            if self.plen < len {
                match self.r.read(&mut self.payload[self.plen..]) {
                    Ok(0) => return Err(Error::Io(std::io::Error::new(std::io::ErrorKind::UnexpectedEof, "the other side closed the connection"))),
                    Ok(n) => {
                        self.plen += n;
                        self.received += n as u64;
                        if self.plen < len {
                            return Ok(None);
                        }
                    }
                    Err(e) if matches!(e.kind(), std::io::ErrorKind::WouldBlock | std::io::ErrorKind::TimedOut) => return Ok(None),
                    Err(e) if e.kind() == std::io::ErrorKind::Interrupted => continue,
                    Err(e) => return Err(e.into()),
                }
            }
            let m = Msg::decode(self.hdr[0], &self.payload);
            self.hlen = 0;
            return m.map(Some);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_message_round_trips() {
        let msgs = vec![
            Msg::Hello { proto: 1, name: "PC".into() },
            Msg::Challenge { proto: 1, name: "Pixel 8".into(), nonce: [7; 16] },
            Msg::Auth { digest: [9; 32] },
            Msg::AuthOk,
            Msg::AuthFail { tries_left: 3, new_code: false },
            Msg::Manifest(vec![ManifestEntry { path: "GameData/a".into(), size: 12, sha256: [1; 32] }]),
            Msg::Plan(vec![0, 5, 12]),
            Msg::FileStart { index: 2, offset: 77 },
            Msg::Chunk(vec![1, 2, 3]),
            Msg::FileEnd { index: 2 },
            Msg::Done,
            Msg::Result { failed: vec![1, 4] },
            Msg::Installed { ok: true, message: "".into() },
            Msg::Cancel { reason: "user".into() },
            Msg::Reject { message: "no".into() },
        ];
        for m in msgs {
            let b = m.encode();
            let mut r = FrameReader::new(&b[..]);
            assert_eq!(r.poll().unwrap(), Some(m));
        }
    }

    #[test]
    fn hostile_input_is_an_error_not_a_panic() {
        assert!(Msg::decode(6, &[255, 255, 255, 255]).is_err());
        assert!(Msg::decode(7, &[255, 255, 255, 255]).is_err());
        assert!(Msg::decode(99, &[]).is_err());
        assert!(Msg::decode(1, &[1]).is_err());
        let mut r = FrameReader::new(&[1u8, 255, 255, 255, 255][..]);
        assert!(r.poll().is_err());
    }

    #[test]
    fn a_frame_split_across_reads_is_assembled() {
        struct Drip<'a>(&'a [u8], bool);
        impl Read for Drip<'_> {
            fn read(&mut self, b: &mut [u8]) -> std::io::Result<usize> {
                self.1 = !self.1;
                if self.1 {
                    return Err(std::io::ErrorKind::WouldBlock.into());
                }
                let n = self.0.len().min(b.len()).min(3);
                b[..n].copy_from_slice(&self.0[..n]);
                self.0 = &self.0[n..];
                Ok(n)
            }
        }
        let b = Msg::FileStart { index: 1, offset: 2 }.encode();
        let mut r = FrameReader::new(Drip(&b, false));
        let mut got = None;
        for _ in 0..50 {
            if let Some(m) = r.poll().unwrap() {
                got = Some(m);
                break;
            }
        }
        assert_eq!(got, Some(Msg::FileStart { index: 1, offset: 2 }));
    }
}
