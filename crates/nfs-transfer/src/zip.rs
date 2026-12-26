//! A small ZIP reader: central directory (ZIP64 included), stored and deflated entries, CRC-32 checked while reading.
//! No encryption, no multi-disk archives, no other compression methods (a message says which one it met).

use crate::dataset::{Source, SourceFile, select};
use crate::{Error, Result};
use std::fs::File;
use std::io::{Read, Seek, SeekFrom};
use std::path::{Path, PathBuf};
use std::sync::Arc;

#[derive(Debug, Clone)]
struct Entry {
    name: String,
    method: u16,
    crc: u32,
    csize: u64,
    usize_: u64,
    local_offset: u64,
}

pub struct ZipSource {
    path: PathBuf,
    /// the archive, opened once: a picked document may not be opened again by its path
    file: Arc<File>,
    entries: Vec<Entry>,
    files: Vec<SourceFile>,
    /// `files[i]` is `entries[map[i]]`
    map: Vec<usize>,
}

fn u16le(b: &[u8], o: usize) -> u16 {
    u16::from_le_bytes([b[o], b[o + 1]])
}
fn u32le(b: &[u8], o: usize) -> u32 {
    u32::from_le_bytes([b[o], b[o + 1], b[o + 2], b[o + 3]])
}
fn u64le(b: &[u8], o: usize) -> u64 {
    u64::from_le_bytes(b[o..o + 8].try_into().unwrap())
}

fn bad(why: &str) -> Error {
    Error::Unsupported(format!("not a readable ZIP archive: {why}"))
}

/// Entry names without the UTF-8 flag are CP437 in theory and anything in practice; the data's names are ASCII.
fn decode_name(raw: &[u8], utf8: bool) -> String {
    if utf8 { String::from_utf8_lossy(raw).into_owned() } else { raw.iter().map(|&b| if b < 0x80 { b as char } else { '_' }).collect() }
}

impl ZipSource {
    pub fn open(path: &Path) -> Result<Self> {
        Self::from_file(File::open(path)?, path)
    }

    /// An archive already open (a descriptor the platform's picker handed over); `label` names it in messages.
    pub fn from_file(mut f: File, label: &Path) -> Result<Self> {
        let path = label;
        let len = f.metadata()?.len();
        if len < 22 {
            return Err(bad("too short"));
        }
        // the end-of-central-directory record is in the last 22 + 65535 bytes
        let tail_len = len.min(22 + 65535);
        f.seek(SeekFrom::Start(len - tail_len))?;
        let mut tail = vec![0u8; tail_len as usize];
        f.read_exact(&mut tail)?;
        let eocd = (0..=tail.len() - 22).rev().find(|&i| &tail[i..i + 4] == b"PK\x05\x06").ok_or_else(|| bad("no end record"))?;
        let eo = &tail[eocd..];
        let mut count = u16le(eo, 10) as u64;
        let mut cd_size = u32le(eo, 12) as u64;
        let mut cd_off = u32le(eo, 16) as u64;
        if u16le(eo, 4) != 0 || u16le(eo, 6) != 0 {
            return Err(Error::Unsupported("a multi-part ZIP archive: join the parts first".into()));
        }
        // ZIP64: the locator sits right before the end record
        if eocd >= 20 && &tail[eocd - 20..eocd - 16] == b"PK\x06\x07" {
            let z64_off = u64le(&tail, eocd - 20 + 8);
            f.seek(SeekFrom::Start(z64_off))?;
            let mut z = [0u8; 56];
            f.read_exact(&mut z)?;
            if &z[..4] != b"PK\x06\x06" {
                return Err(bad("bad ZIP64 record"));
            }
            count = u64le(&z, 32);
            cd_size = u64le(&z, 40);
            cd_off = u64le(&z, 48);
        }
        if cd_off.checked_add(cd_size).is_none_or(|e| e > len) || cd_size > 256 << 20 {
            return Err(bad("the directory is outside the file"));
        }
        f.seek(SeekFrom::Start(cd_off))?;
        let mut cd = vec![0u8; cd_size as usize];
        f.read_exact(&mut cd)?;
        let mut entries = Vec::new();
        let mut o = 0usize;
        while o + 46 <= cd.len() && &cd[o..o + 4] == b"PK\x01\x02" {
            let flags = u16le(&cd, o + 8);
            let method = u16le(&cd, o + 10);
            let crc = u32le(&cd, o + 16);
            let mut csize = u32le(&cd, o + 20) as u64;
            let mut usize_ = u32le(&cd, o + 24) as u64;
            let nlen = u16le(&cd, o + 28) as usize;
            let xlen = u16le(&cd, o + 30) as usize;
            let clen = u16le(&cd, o + 32) as usize;
            let mut local_offset = u32le(&cd, o + 42) as u64;
            let end = o + 46 + nlen + xlen + clen;
            if end > cd.len() {
                return Err(bad("the directory is cut"));
            }
            let name = decode_name(&cd[o + 46..o + 46 + nlen], flags & 0x800 != 0);
            if flags & 1 != 0 {
                return Err(Error::Unsupported("a password-protected ZIP archive".into()));
            }
            // ZIP64 extended information: the fields that are 0xFFFFFFFF, in this order
            let mut x = &cd[o + 46 + nlen..o + 46 + nlen + xlen];
            while x.len() >= 4 {
                let (id, sz) = (u16le(x, 0), u16le(x, 2) as usize);
                if x.len() < 4 + sz {
                    break;
                }
                if id == 1 {
                    let d = &x[4..4 + sz];
                    let mut p = 0;
                    for v in [&mut usize_, &mut csize] {
                        if *v == 0xFFFF_FFFF && p + 8 <= d.len() {
                            *v = u64le(d, p);
                            p += 8;
                        }
                    }
                    if local_offset == 0xFFFF_FFFF && p + 8 <= d.len() {
                        local_offset = u64le(d, p);
                    }
                }
                x = &x[4 + sz..];
            }
            entries.push(Entry { name, method, crc, csize, usize_, local_offset });
            o = end;
        }
        if (entries.len() as u64) < count.min(1 << 24) && o + 4 <= cd.len() && &cd[o..o + 4] != b"PK\x05\x06" && &cd[o..o + 4] != b"PK\x06\x06" {
            return Err(bad("the directory is damaged"));
        }
        let raw: Vec<(String, u64, usize)> = entries
            .iter()
            .enumerate()
            .filter(|(_, e)| !e.name.ends_with('/') && !e.name.ends_with('\\'))
            .map(|(i, e)| (e.name.clone(), e.usize_, i))
            .collect();
        let files = select(raw);
        // a method other than stored / deflate matters only for the files of the set
        for sf in &files {
            let e = &entries[sf.idx];
            if e.method != 0 && e.method != 8 {
                return Err(Error::Unsupported(format!("{} is compressed with ZIP method {}: re-pack the archive with the normal \"deflate\" method", sf.path, e.method)));
            }
        }
        let map = files.iter().map(|f| f.idx).collect();
        let files = files.into_iter().enumerate().map(|(i, f)| SourceFile { idx: i, ..f }).collect();
        Ok(Self { path: path.to_path_buf(), file: Arc::new(f), entries, files, map })
    }
}

/// Reads the raw bytes of one entry, deflates them if needed, and checks the CRC-32 at the end.
struct EntryReader {
    inner: Box<dyn Read + Send>,
    crc: crc32fast::Hasher,
    want: u32,
    remaining: u64,
    /// the CRC covers the whole entry: only checked when read from the start
    check: bool,
}

impl Read for EntryReader {
    fn read(&mut self, buf: &mut [u8]) -> std::io::Result<usize> {
        let n = self.inner.read(buf)?;
        if n == 0 {
            if self.check && self.remaining != 0 {
                return Err(std::io::Error::new(std::io::ErrorKind::UnexpectedEof, "the ZIP entry is cut short"));
            }
            if self.check && self.crc.clone().finalize() != self.want {
                return Err(std::io::Error::new(std::io::ErrorKind::InvalidData, "the ZIP entry's CRC-32 does not match: a damaged archive"));
            }
            return Ok(0);
        }
        self.remaining = self.remaining.saturating_sub(n as u64);
        if self.check {
            self.crc.update(&buf[..n]);
        }
        Ok(n)
    }
}

impl Source for ZipSource {
    fn files(&self) -> &[SourceFile] {
        &self.files
    }
    fn open(&self, file: &SourceFile, offset: u64) -> Result<Box<dyn Read + Send + '_>> {
        let e = &self.entries[self.map[file.idx]];
        let mut h = [0u8; 30];
        crate::at::At::new(self.file.clone(), e.local_offset).read_exact(&mut h)?;
        if &h[..4] != b"PK\x03\x04" {
            return Err(Error::Corrupt { path: file.path.clone(), why: "bad local header".into() });
        }
        let skip = 30 + u16le(&h, 26) as u64 + u16le(&h, 28) as u64;
        let raw = crate::at::At::new(self.file.clone(), e.local_offset.saturating_add(skip)).take(e.csize);
        let inner: Box<dyn Read + Send> = if e.method == 8 { Box::new(flate2::read::DeflateDecoder::new(raw)) } else { Box::new(raw) };
        let mut r = EntryReader { inner, crc: crc32fast::Hasher::new(), want: e.crc, remaining: e.usize_, check: offset == 0 };
        if offset > 0 {
            std::io::copy(&mut (&mut r).take(offset), &mut std::io::sink())?;
        }
        Ok(Box::new(r))
    }
    fn describe(&self) -> String {
        format!("ZIP {}", self.path.display())
    }
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;
    use std::io::Write;

    /// A ZIP writer for the tests (and the integration tests): `(name, data, deflate?)`.
    pub fn make_zip(entries: &[(&str, &[u8], bool)], zip64_sizes: bool) -> Vec<u8> {
        let mut out = Vec::new();
        let mut cd = Vec::new();
        for (name, data, deflate) in entries {
            let crc = crc32fast::hash(data);
            let (method, body) = if *deflate {
                let mut e = flate2::write::DeflateEncoder::new(Vec::new(), flate2::Compression::default());
                e.write_all(data).unwrap();
                (8u16, e.finish().unwrap())
            } else {
                (0u16, data.to_vec())
            };
            let off = out.len() as u32;
            out.extend_from_slice(b"PK\x03\x04");
            out.extend_from_slice(&[20, 0, 0, 0]);
            out.extend_from_slice(&method.to_le_bytes());
            out.extend_from_slice(&[0, 0, 0, 0]);
            out.extend_from_slice(&crc.to_le_bytes());
            out.extend_from_slice(&(body.len() as u32).to_le_bytes());
            out.extend_from_slice(&(data.len() as u32).to_le_bytes());
            out.extend_from_slice(&(name.len() as u16).to_le_bytes());
            out.extend_from_slice(&0u16.to_le_bytes());
            out.extend_from_slice(name.as_bytes());
            out.extend_from_slice(&body);
            cd.extend_from_slice(b"PK\x01\x02");
            cd.extend_from_slice(&[20, 0, 20, 0, 0, 0]);
            cd.extend_from_slice(&method.to_le_bytes());
            cd.extend_from_slice(&[0, 0, 0, 0]);
            cd.extend_from_slice(&crc.to_le_bytes());
            let extra: Vec<u8> = if zip64_sizes {
                let mut x = vec![1, 0, 16, 0];
                x.extend_from_slice(&(data.len() as u64).to_le_bytes());
                x.extend_from_slice(&(body.len() as u64).to_le_bytes());
                x
            } else {
                Vec::new()
            };
            let (cs, us) = if zip64_sizes { (0xFFFF_FFFF, 0xFFFF_FFFF) } else { (body.len() as u32, data.len() as u32) };
            cd.extend_from_slice(&cs.to_le_bytes());
            cd.extend_from_slice(&us.to_le_bytes());
            cd.extend_from_slice(&(name.len() as u16).to_le_bytes());
            cd.extend_from_slice(&(extra.len() as u16).to_le_bytes());
            cd.extend_from_slice(&[0u8; 10]);
            cd.extend_from_slice(&off.to_le_bytes());
            cd.extend_from_slice(name.as_bytes());
            cd.extend_from_slice(&extra);
        }
        let cd_off = out.len() as u32;
        out.extend_from_slice(&cd);
        out.extend_from_slice(b"PK\x05\x06\0\0\0\0");
        out.extend_from_slice(&(entries.len() as u16).to_le_bytes());
        out.extend_from_slice(&(entries.len() as u16).to_le_bytes());
        out.extend_from_slice(&(cd.len() as u32).to_le_bytes());
        out.extend_from_slice(&cd_off.to_le_bytes());
        out.extend_from_slice(&0u16.to_le_bytes());
        out
    }

    fn temp(name: &str, bytes: &[u8]) -> PathBuf {
        let p = std::env::temp_dir().join(format!("nfs-transfer-zip-{}-{name}", std::process::id()));
        std::fs::write(&p, bytes).unwrap();
        p
    }

    fn read_all(s: &ZipSource, path: &str, off: u64) -> Result<Vec<u8>> {
        let f = s.find(path).unwrap().clone();
        let mut v = Vec::new();
        s.open(&f, off)?.read_to_end(&mut v)?;
        Ok(v)
    }

    #[test]
    fn stored_deflated_and_zip64_entries_read_back() {
        let big: Vec<u8> = (0..100_000u32).map(|i| (i % 251) as u8).collect();
        for z64 in [false, true] {
            let z = make_zip(
                &[("Game/GameData/Track/a.crp", &big, true), ("Game/FEData/Data/b.car", b"hello", false), ("Game/version.txt", b"3.2", true), ("Game/junk.exe", b"MZ", false)],
                z64,
            );
            let p = temp(&format!("a{z64}.zip"), &z);
            let s = ZipSource::open(&p).unwrap();
            let names: Vec<_> = s.files().iter().map(|f| f.path.as_str()).collect();
            assert_eq!(names, ["FEData/Data/b.car", "GameData/Track/a.crp", "version.txt"]);
            assert_eq!(read_all(&s, "GameData/Track/a.crp", 0).unwrap(), big);
            assert_eq!(read_all(&s, "GameData/Track/a.crp", 99_000).unwrap(), &big[99_000..]);
            assert_eq!(read_all(&s, "FEData/Data/b.car", 0).unwrap(), b"hello");
            std::fs::remove_file(p).unwrap();
        }
    }

    #[test]
    fn a_damaged_entry_is_caught_by_the_crc() {
        let mut z = make_zip(&[("GameData/x.bin", b"0123456789", false)], false);
        z[30 + "GameData/x.bin".len() + 3] ^= 0xFF;
        let p = temp("crc.zip", &z);
        let s = ZipSource::open(&p).unwrap();
        let e = read_all(&s, "GameData/x.bin", 0).unwrap_err();
        assert!(e.to_string().contains("CRC"), "{e}");
        std::fs::remove_file(p).unwrap();
    }

    #[test]
    fn rubbish_is_refused() {
        let p = temp("rubbish.zip", &[0u8; 100]);
        assert!(ZipSource::open(&p).is_err());
        std::fs::remove_file(p).unwrap();
    }
}
