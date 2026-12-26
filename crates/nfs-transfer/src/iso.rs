//! An ISO9660 image reader (2048-byte sectors): the Joliet tree when the image has one (long names, mixed case, what a
//! Windows disc of 2000 carries), else the primary tree with its `;1` version suffixes stripped. No Rock Ridge, no
//! multi-extent files, no raw 2352-byte sectors (a CUE/BIN has to be converted to ISO first).

use crate::dataset::{Source, SourceFile, select};
use crate::{Error, Result};
use std::fs::File;
use std::io::{Read, Seek, SeekFrom};
use std::path::{Path, PathBuf};
use std::sync::Arc;

const SECTOR: u64 = 2048;

pub struct IsoSource {
    path: PathBuf,
    /// the image, opened once: a picked document may not be opened again by its path
    file: Arc<File>,
    /// (byte offset, size) per file of the set, by `SourceFile::idx`
    extents: Vec<(u64, u64)>,
    files: Vec<SourceFile>,
    joliet: bool,
}

fn not_iso(why: &str) -> Error {
    Error::Invalid(format!("not an ISO9660 image: {why}"))
}

struct Rec {
    name: Vec<u8>,
    extent: u64,
    size: u64,
    dir: bool,
    multi: bool,
}

fn parse_dir(buf: &[u8]) -> Vec<Rec> {
    let mut out = Vec::new();
    let mut o = 0usize;
    while o < buf.len() {
        let len = buf[o] as usize;
        if len == 0 {
            // records do not cross a sector: the rest of the sector is padding
            o = (o / SECTOR as usize + 1) * SECTOR as usize;
            continue;
        }
        if o + len > buf.len() || len < 34 {
            break;
        }
        let r = &buf[o..o + len];
        let nlen = r[32] as usize;
        if 33 + nlen <= len {
            let flags = r[25];
            out.push(Rec {
                name: r[33..33 + nlen].to_vec(),
                extent: u32::from_le_bytes(r[2..6].try_into().unwrap()) as u64,
                size: u32::from_le_bytes(r[10..14].try_into().unwrap()) as u64,
                dir: flags & 2 != 0,
                multi: flags & 0x80 != 0,
            });
        }
        o += len;
    }
    out
}

fn decode_name(raw: &[u8], joliet: bool) -> String {
    let mut s: String = if joliet {
        let u: Vec<u16> = raw.chunks_exact(2).map(|c| u16::from_be_bytes([c[0], c[1]])).collect();
        String::from_utf16_lossy(&u)
    } else {
        raw.iter().map(|&b| b as char).collect()
    };
    // `NAME.EXT;1`, and the trailing dot of a name without extension
    if let Some(i) = s.rfind(';') {
        s.truncate(i);
    }
    if s.ends_with('.') && s.len() > 1 {
        s.pop();
    }
    s
}

impl IsoSource {
    pub fn open(path: &Path) -> Result<Self> {
        Self::from_file(File::open(path)?, path)
    }

    /// An image already open (a descriptor the platform's picker handed over); `label` names it in messages.
    pub fn from_file(mut f: File, label: &Path) -> Result<Self> {
        let path = label;
        let len = f.metadata()?.len();
        // volume descriptors from sector 16: 1 = primary, 2 = supplementary (Joliet has the escape `%/@`, `%/C` or `%/E`), 255 = end
        let mut primary: Option<[u8; 34]> = None;
        let mut joliet: Option<[u8; 34]> = None;
        for sec in 16..16 + 32u64 {
            if (sec + 1) * SECTOR > len {
                break;
            }
            f.seek(SeekFrom::Start(sec * SECTOR))?;
            let mut d = [0u8; 2048];
            f.read_exact(&mut d)?;
            if &d[1..6] != b"CD001" {
                if sec == 16 {
                    return Err(not_iso("no volume descriptor"));
                }
                break;
            }
            match d[0] {
                1 if primary.is_none() => primary = Some(d[156..190].try_into().unwrap()),
                2 if joliet.is_none() && d[88] == b'%' && d[89] == b'/' && matches!(d[90], b'@' | b'C' | b'E') => joliet = Some(d[156..190].try_into().unwrap()),
                255 => break,
                _ => {}
            }
        }
        let use_joliet = joliet.is_some();
        let root = joliet.or(primary).ok_or_else(|| not_iso("no primary volume descriptor"))?;
        let root_extent = u32::from_le_bytes(root[2..6].try_into().unwrap()) as u64;
        let root_size = u32::from_le_bytes(root[10..14].try_into().unwrap()) as u64;

        let mut raw: Vec<(String, u64, usize)> = Vec::new();
        let mut extents: Vec<(u64, u64)> = Vec::new();
        let mut stack = vec![(root_extent, root_size, String::new(), 0u32)];
        let mut visited = std::collections::HashSet::new();
        // a crafted image can point thousands of records at overlapping directories: the whole tree has a budget
        let mut dir_bytes = 0u64;
        while let Some((ext, size, prefix, depth)) = stack.pop() {
            if depth > 24 || size > 64 << 20 || ext.checked_mul(SECTOR).is_none_or(|o| o + size > len) || !visited.insert(ext) {
                continue;
            }
            dir_bytes += size;
            if dir_bytes > 256 << 20 || raw.len() > 500_000 {
                return Err(not_iso("the directory tree is too large"));
            }
            f.seek(SeekFrom::Start(ext * SECTOR))?;
            let mut buf = vec![0u8; size as usize];
            f.read_exact(&mut buf)?;
            for r in parse_dir(&buf) {
                if r.name == [0] || r.name == [1] {
                    continue;
                }
                let name = decode_name(&r.name, use_joliet);
                let rel = if prefix.is_empty() { name } else { format!("{prefix}/{name}") };
                if r.dir {
                    stack.push((r.extent, r.size, rel, depth + 1));
                } else {
                    if r.multi {
                        return Err(Error::Unsupported(format!("{rel} is stored in several extents (a file over 4 GB): not supported")));
                    }
                    if (r.extent * SECTOR).checked_add(r.size).is_none_or(|e| e > len) {
                        return Err(not_iso(&format!("{rel} lies beyond the end of the image: a cut-off download?")));
                    }
                    raw.push((rel, r.size, extents.len()));
                    extents.push((r.extent * SECTOR, r.size));
                }
            }
        }
        let files = select(raw);
        Ok(Self { path: path.to_path_buf(), file: Arc::new(f), extents, files, joliet: use_joliet })
    }

    /// Whether the long (Joliet) names were used; without them the names of the data would be cut to 8.3.
    #[cfg(test)]
    fn has_joliet(&self) -> bool {
        self.joliet
    }
}

impl Source for IsoSource {
    fn files(&self) -> &[SourceFile] {
        &self.files
    }
    fn open(&self, file: &SourceFile, offset: u64) -> Result<Box<dyn Read + Send + '_>> {
        let (start, size) = self.extents[file.idx];
        let r = crate::at::At::new(self.file.clone(), start + offset.min(size));
        Ok(Box::new(r.take(size.saturating_sub(offset))))
    }
    fn describe(&self) -> String {
        format!("disc image {}{}", self.path.display(), if self.joliet { "" } else { " (no Joliet tree: file names are in the primary tree's capitals)" })
    }
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;

    /// A tiny ISO9660 writer: a flat list of `(path, data)`; directories are made from the paths. `joliet`: also write
    /// the supplementary tree with UCS-2 names; the primary tree always holds level-1 style names (`NAME;1`, upper case).
    pub fn make_iso(files: &[(&str, &[u8])], joliet: bool) -> Vec<u8> {
        use std::collections::BTreeMap;
        #[derive(Default)]
        struct Node {
            dirs: BTreeMap<String, Node>,
            files: BTreeMap<String, usize>,
            extent: u32,
            size: u32,
        }
        let mut root = Node::default();
        for (i, (p, _)) in files.iter().enumerate() {
            let parts: Vec<&str> = p.split('/').collect();
            let mut n = &mut root;
            for d in &parts[..parts.len() - 1] {
                n = n.dirs.entry(d.to_string()).or_default();
            }
            n.files.insert(parts[parts.len() - 1].to_string(), i);
        }
        // layout: 16 system area, 17 primary, 18 joliet?, 19 terminator, then directories (primary, each its own sectors), then files
        fn rec(name: &[u8], extent: u32, size: u32, dir: bool) -> Vec<u8> {
            let mut len = 33 + name.len();
            if len % 2 == 1 {
                len += 1;
            }
            let mut r = vec![0u8; len];
            r[0] = len as u8;
            r[2..6].copy_from_slice(&extent.to_le_bytes());
            r[6..10].copy_from_slice(&extent.to_be_bytes());
            r[10..14].copy_from_slice(&size.to_le_bytes());
            r[14..18].copy_from_slice(&size.to_be_bytes());
            r[25] = if dir { 2 } else { 0 };
            r[32] = name.len() as u8;
            r[33..33 + name.len()].copy_from_slice(name);
            r
        }
        fn enc(name: &str, joliet: bool, dir: bool) -> Vec<u8> {
            if joliet {
                name.encode_utf16().flat_map(|c| c.to_be_bytes()).collect()
            } else {
                let mut s = name.to_ascii_uppercase();
                if !dir {
                    s.push_str(";1");
                }
                s.into_bytes()
            }
        }
        // assign extents: directories first (one sector each is enough for the tests), then file data
        let mut next = 20u32;
        fn assign(n: &mut Node, next: &mut u32) {
            n.extent = *next;
            n.size = 2048;
            *next += 1;
            for d in n.dirs.values_mut() {
                assign(d, next);
            }
        }
        // two trees (primary / joliet) with their own directory sectors, same file data
        let mut root2 = Node::default();
        let mut prim_next = next;
        assign(&mut root, &mut prim_next);
        next = prim_next;
        // clone the shape for joliet
        fn clone_shape(n: &Node) -> Node {
            Node { dirs: n.dirs.iter().map(|(k, v)| (k.clone(), clone_shape(v))).collect(), files: n.files.clone(), extent: 0, size: 0 }
        }
        if joliet {
            root2 = clone_shape(&root);
            assign(&mut root2, &mut next);
        }
        let mut data_at = vec![0u32; files.len()];
        let mut cur = next;
        for (i, (_, d)) in files.iter().enumerate() {
            data_at[i] = cur;
            cur += (d.len() as u32).div_ceil(2048).max(1);
        }
        let total = cur as usize * 2048;
        let mut img = vec![0u8; total];
        fn write_dir(img: &mut [u8], n: &Node, parent: u32, files: &[(&str, &[u8])], data_at: &[u32], joliet: bool) {
            let mut buf = Vec::new();
            buf.extend(rec(&[0], n.extent, 2048, true));
            buf.extend(rec(&[1], parent, 2048, true));
            for (name, d) in &n.dirs {
                buf.extend(rec(&enc(name, joliet, true), d.extent, 2048, true));
            }
            for (name, &i) in &n.files {
                buf.extend(rec(&enc(name, joliet, false), data_at[i], files[i].1.len() as u32, false));
            }
            assert!(buf.len() <= 2048);
            img[n.extent as usize * 2048..][..buf.len()].copy_from_slice(&buf);
            for d in n.dirs.values() {
                write_dir(img, d, n.extent, files, data_at, joliet);
            }
        }
        write_dir(&mut img, &root, root.extent, files, &data_at, false);
        if joliet {
            write_dir(&mut img, &root2, root2.extent, files, &data_at, true);
        }
        for (i, (_, d)) in files.iter().enumerate() {
            img[data_at[i] as usize * 2048..][..d.len()].copy_from_slice(d);
        }
        let mut vd = |sector: usize, ty: u8, root: &Node, jol: bool| {
            let s = &mut img[sector * 2048..(sector + 1) * 2048];
            s[0] = ty;
            s[1..6].copy_from_slice(b"CD001");
            s[6] = 1;
            if jol {
                s[88..91].copy_from_slice(b"%/E");
            }
            s[156..190].copy_from_slice(&rec(&[0], root.extent, 2048, true)[..34]);
            s[156] = 34;
        };
        vd(16, 1, &root, false);
        let term = if joliet {
            vd(17, 2, &root2, true);
            18
        } else {
            17
        };
        img[term * 2048] = 255;
        img[term * 2048 + 1..term * 2048 + 6].copy_from_slice(b"CD001");
        img
    }

    fn temp(name: &str, bytes: &[u8]) -> PathBuf {
        let p = std::env::temp_dir().join(format!("nfs-transfer-iso-{}-{name}", std::process::id()));
        std::fs::write(&p, bytes).unwrap();
        p
    }

    #[test]
    fn joliet_tree_keeps_long_names_and_case() {
        let big: Vec<u8> = (0..5000u32).map(|i| i as u8).collect();
        let img = make_iso(&[("Porsche/GameData/Track/Alps_backwards.key", &big), ("Porsche/FEData/Locale/festrings.loc", b"LOCH1"), ("Porsche/VERSION.TXT", b"3.2")], true);
        let p = temp("j.iso", &img);
        let s = IsoSource::open(&p).unwrap();
        assert!(s.has_joliet());
        let names: Vec<_> = s.files().iter().map(|f| f.path.as_str()).collect();
        assert_eq!(names, ["FEData/Locale/festrings.loc", "GameData/Track/Alps_backwards.key", "version.txt"]);
        let f = s.find("GameData/Track/Alps_backwards.key").unwrap().clone();
        let mut v = Vec::new();
        s.open(&f, 4000).unwrap().read_to_end(&mut v).unwrap();
        assert_eq!(v, &big[4000..]);
        std::fs::remove_file(p).unwrap();
    }

    #[test]
    fn the_primary_tree_is_used_without_joliet_and_version_suffixes_go() {
        let img = make_iso(&[("GAMEDATA/TRACK/ALPS.CRP", b"abc"), ("FEDATA/DATA/NFS5.CAR", b"def")], false);
        let p = temp("p.iso", &img);
        let s = IsoSource::open(&p).unwrap();
        assert!(!s.has_joliet());
        // the known directories get the retail spelling
        let names: Vec<_> = s.files().iter().map(|f| f.path.as_str()).collect();
        assert_eq!(names, ["FEData/Data/NFS5.CAR", "GameData/Track/ALPS.CRP"]);
        std::fs::remove_file(p).unwrap();
    }

    #[test]
    fn a_non_iso_is_refused() {
        let p = temp("n.iso", &vec![7u8; 100_000]);
        assert!(IsoSource::open(&p).is_err());
        std::fs::remove_file(p).unwrap();
    }
}
