//! The set of files the engine reads from a game root, how to find it inside a folder / ZIP / ISO, and how to validate it.
//!
//! **The set** (evidence in `RE/notes/mobile-data-import.md`): everything under `GameData/` and `FEData/`, plus three
//! optional files beside them: `version.txt` (the network version string, `netplay::game_version`), `fe.txt` (the
//! original's settings file, `fetxt::Registry::load`) and `nfs5.ini` (the Verok patch's settings: the language,
//! `GamePaths::nfs5_ini`). `nfs5.exe` is read by tests only, the registry exports (`regs/`) only for the version
//! fallback, and saves live in the save directory, never here: none of them is part of the set.

use crate::{Error, Result};
use std::collections::{HashMap, HashSet};
use std::io::Read;
use std::path::{Path, PathBuf};
use std::sync::OnceLock;

/// The two directories of the set, in their canonical spelling.
pub const TOP_DIRS: [&str; 2] = ["GameData", "FEData"];
/// The optional files beside them (matched ignoring case, stored under this spelling).
pub const OPTIONAL_ROOT_FILES: [&str; 3] = ["version.txt", "fe.txt", "nfs5.ini"];

/// Every directory of the retail tree: a disc image without long names (or a ZIP made on a case-insensitive system)
/// may spell them in capitals, and the engine builds some of these paths with this exact spelling.
const CANON_DIRS: &[&str] = &[
    "FEData",
    "FEData/Art",
    "FEData/Chron",
    "FEData/Controls",
    "FEData/Data",
    "FEData/Factory",
    "FEData/Layouts",
    "FEData/Locale",
    "FEData/Models",
    "FEData/Movies",
    "FEData/Showcase",
    "FEData/TrackArt",
    "GameData",
    "GameData/CarModel",
    "GameData/DashHud",
    "GameData/Music",
    "GameData/Render",
    "GameData/Simulation",
    "GameData/Simulation/AI",
    "GameData/Simulation/AICarData",
    "GameData/Simulation/CarData",
    "GameData/Sounds",
    "GameData/Speech",
    "GameData/Track",
    "GameData/Track/Cops",
    "GameData/Track/Cops/work",
    "GameData/Track/Data",
    "GameData/Track/Sky",
    "GameData/Track/racer",
    "GameData/Track/racer/work",
];

fn canon_dirs() -> &'static HashMap<String, &'static str> {
    static M: OnceLock<HashMap<String, &'static str>> = OnceLock::new();
    M.get_or_init(|| CANON_DIRS.iter().map(|d| (d.to_ascii_lowercase(), *d)).collect())
}

/// Files of a disc / archive that are not part of the data.
fn is_junk(name: &str) -> bool {
    let n = name.to_ascii_lowercase();
    n == ".ds_store" || n == "thumbs.db" || n == "desktop.ini" || n.starts_with("._")
}

/// One file of the set: its canonical relative path (`/`-separated, the top directory spelled `GameData` / `FEData`)
/// and size. `idx` is private to the [`Source`] that made it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SourceFile {
    pub path: String,
    pub size: u64,
    pub(crate) idx: usize,
}

/// Where the files come from: a folder, a ZIP, an ISO image, or (receiver side) a staging folder.
pub trait Source: Send + Sync {
    /// The files of the set, sorted by path.
    fn files(&self) -> &[SourceFile];
    /// The content of one file from byte `offset` on.
    fn open(&self, file: &SourceFile, offset: u64) -> Result<Box<dyn Read + Send + '_>>;
    /// A short description for messages ("folder /x/y", "ZIP /x/y.zip").
    fn describe(&self) -> String;
    fn find(&self, path: &str) -> Option<&SourceFile> {
        self.files().iter().find(|f| f.path.eq_ignore_ascii_case(path))
    }
    fn total_bytes(&self) -> u64 {
        self.files().iter().map(|f| f.size).sum()
    }
}

/// Splits a raw archive path into clean components; `None` for a path that must not be trusted (`..`, drive letters).
fn components(raw: &str) -> Option<Vec<&str>> {
    let mut out = Vec::new();
    for c in raw.split(['/', '\\']) {
        if c.is_empty() || c == "." {
            continue;
        }
        if c == ".." || c.contains(':') || c.contains('\0') {
            return None;
        }
        out.push(c);
    }
    Some(out)
}

/// From the raw entries of a source (`(path inside it, size, index in the source's own table)`) the files of the set:
/// the root folder of the data is found wherever it is (a ZIP's top folder, `game_info/data/`, a disc's `Install/`),
/// as the folder that holds the most `GameData` / `FEData` files; paths are returned canonical and sorted.
pub(crate) fn select(raw: impl IntoIterator<Item = (String, u64, usize)>) -> Vec<SourceFile> {
    struct Cand {
        comps: Vec<String>,
        top: Option<usize>, // index of the GameData / FEData component
        size: u64,
        idx: usize,
    }
    let mut cands = Vec::new();
    let mut votes: HashMap<String, usize> = HashMap::new();
    for (path, size, idx) in raw {
        let Some(comps) = components(&path) else { continue };
        if comps.is_empty() || comps.contains(&"__MACOSX") || is_junk(comps[comps.len() - 1]) {
            continue;
        }
        let top = comps[..comps.len() - 1].iter().position(|c| TOP_DIRS.iter().any(|t| t.eq_ignore_ascii_case(c)));
        if let Some(t) = top {
            *votes.entry(comps[..t].join("/").to_ascii_lowercase()).or_default() += 1;
        }
        cands.push(Cand { comps: comps.iter().map(|s| s.to_string()).collect(), top, size, idx });
    }
    // most files wins; a tie goes to the shallower folder
    let Some(root) = votes.iter().max_by(|a, b| a.1.cmp(b.1).then_with(|| b.0.len().cmp(&a.0.len()))).map(|(k, _)| k.clone()) else {
        return Vec::new();
    };
    let canon = canon_dirs();
    let mut seen = HashSet::new();
    let mut out = Vec::new();
    for c in cands {
        let comps = &c.comps;
        let path = match c.top {
            Some(t) => {
                if comps[..t].join("/").to_ascii_lowercase() != root {
                    continue;
                }
                let mut p: Vec<String> = Vec::new();
                for (i, name) in comps[t..].iter().enumerate() {
                    if i + 1 < comps.len() - t {
                        // a directory: the retail spelling when it is one of the known ones
                        let key = comps[t..=t + i].join("/").to_ascii_lowercase();
                        p.push(canon.get(&key).map_or(name.as_str(), |c| c.rsplit('/').next().unwrap_or(c)).to_string());
                    } else {
                        p.push(name.clone());
                    }
                }
                p.join("/")
            }
            None => {
                if comps[..comps.len() - 1].join("/").to_ascii_lowercase() != root {
                    continue;
                }
                let name = &comps[comps.len() - 1];
                match OPTIONAL_ROOT_FILES.iter().find(|o| o.eq_ignore_ascii_case(name)) {
                    Some(o) => o.to_string(),
                    None => continue,
                }
            }
        };
        if seen.insert(path.to_ascii_lowercase()) {
            out.push(SourceFile { path, size: c.size, idx: c.idx });
        }
    }
    out.sort_by(|a, b| a.path.cmp(&b.path));
    out
}

// ---------------------------------------------------------------------------------------------------------------------
// A folder
// ---------------------------------------------------------------------------------------------------------------------

/// A folder on disk: an installed game, a copied `game/`, a mounted disc, or a staging directory.
pub struct DirSource {
    root: PathBuf,
    files: Vec<SourceFile>,
    paths: Vec<PathBuf>,
}

impl DirSource {
    /// Walks `root` (at most 12 levels, 500 000 entries: a player may pick a big folder by mistake) and finds the set inside.
    pub fn scan(root: &Path) -> Result<Self> {
        Self::scan_inner(root, false)
    }

    /// Like [`DirSource::scan`] for a folder known to be the game root (what `GamePaths::locate` returns): only its
    /// `GameData`, `FEData` and the optional root files are looked at, never the rest (an install folder may hold a
    /// Wine prefix or a whole Games library).
    pub fn scan_root(root: &Path) -> Result<Self> {
        Self::scan_inner(root, true)
    }

    fn scan_inner(root: &Path, known_root: bool) -> Result<Self> {
        if !root.is_dir() {
            return Err(Error::Invalid(format!("{} is not a folder", root.display())));
        }
        let mut raw = Vec::new();
        let mut paths = Vec::new();
        let mut stack = vec![(root.to_path_buf(), String::new(), 0u32)];
        let mut entries = 0usize;
        while let Some((dir, rel, depth)) = stack.pop() {
            let Ok(rd) = std::fs::read_dir(&dir) else { continue };
            for e in rd.flatten() {
                entries += 1;
                if entries > 500_000 {
                    return Err(Error::Invalid(format!("{} holds too many files: pick the folder of the game itself", root.display())));
                }
                let Ok(name) = e.file_name().into_string() else { continue };
                let rel2 = if rel.is_empty() { name } else { format!("{rel}/{name}") };
                let Ok(ft) = e.file_type() else { continue };
                if known_root && depth == 0 {
                    let n = rel2.as_str();
                    let wanted = if ft.is_dir() { TOP_DIRS.iter().any(|t| t.eq_ignore_ascii_case(n)) } else { OPTIONAL_ROOT_FILES.iter().any(|t| t.eq_ignore_ascii_case(n)) };
                    if !wanted {
                        continue;
                    }
                }
                if ft.is_dir() {
                    if depth < 12 {
                        stack.push((e.path(), rel2, depth + 1));
                    }
                } else if let Ok(md) = std::fs::metadata(e.path()) {
                    // a symlink to a file counts as the file
                    if md.is_file() {
                        raw.push((rel2, md.len(), paths.len()));
                        paths.push(e.path());
                    }
                }
            }
        }
        let files = select(raw);
        Ok(Self { root: root.to_path_buf(), files, paths })
    }
}

impl Source for DirSource {
    fn files(&self) -> &[SourceFile] {
        &self.files
    }
    fn open(&self, file: &SourceFile, offset: u64) -> Result<Box<dyn Read + Send + '_>> {
        use std::io::{Seek, SeekFrom};
        let mut f = std::fs::File::open(&self.paths[file.idx])?;
        if offset > 0 {
            f.seek(SeekFrom::Start(offset))?;
        }
        Ok(Box::new(f))
    }
    fn describe(&self) -> String {
        format!("folder {}", self.root.display())
    }
}

/// Opens whatever the player picked: a folder, a `.zip`, or an ISO image (anything else is tried as an ISO).
pub fn open_any(path: &Path) -> Result<Box<dyn Source>> {
    if path.is_dir() {
        return Ok(Box::new(DirSource::scan(path)?));
    }
    if !path.is_file() {
        return Err(Error::Invalid(format!("{} does not exist", path.display())));
    }
    open_file(std::fs::File::open(path)?, path)
}

/// Opens a picked file that is already open (a ZIP or an ISO image): a descriptor the platform's picker handed over may
/// not be opened again by its path, so the readers keep this one. `label` names it in messages.
pub fn open_file(f: std::fs::File, label: &Path) -> Result<Box<dyn Source>> {
    let mut magic = [0u8; 4];
    let n = (&f).read(&mut magic)?;
    if n == 4 && &magic[..2] == b"PK" {
        return Ok(Box::new(crate::zip::ZipSource::from_file(f, label)?));
    }
    match crate::iso::IsoSource::from_file(f, label) {
        Ok(s) => Ok(Box::new(s)),
        Err(Error::Unsupported(m)) => Err(Error::Unsupported(m)),
        Err(_) => Err(Error::Unsupported(format!(
            "{} is neither a folder, a ZIP nor an ISO9660 disc image (a CUE/BIN, NRG, MDF or compressed image has to be converted to ISO first)",
            label.display()
        ))),
    }
}

// ---------------------------------------------------------------------------------------------------------------------
// Validation
// ---------------------------------------------------------------------------------------------------------------------

#[derive(Clone, Copy)]
enum Magic {
    None,
    Bytes(&'static [u8]),
    /// EA's RefPack header: `0x10FB` with the flag bits of the format (`nfs_formats::refpack`)
    RefPack,
    /// a SHPI texture bundle, plain or RefPack-compressed
    ShpiOrRefPack,
}

impl Magic {
    fn ok(self, head: &[u8]) -> bool {
        let refpack = head.len() >= 2 && head[1] == 0xFB && head[0] & 0x7E == 0x10;
        match self {
            Magic::None => true,
            Magic::Bytes(b) => head.starts_with(b),
            Magic::RefPack => refpack,
            Magic::ShpiOrRefPack => head.starts_with(b"SHPI") || refpack,
        }
    }
}

/// The files without which the engine cannot start or run a race, with the first bytes they must have (read from the
/// retail disc, the German 3.0 release and the repack; the same in all three) and a lower size bound.
const REQUIRED: &[(&str, Magic, u64)] = &[
    ("GameData/Render/common.fsh", Magic::Bytes(b"SHPI"), 1000),
    ("GameData/CarModel/carcmn.fsh", Magic::Bytes(b"SHPI"), 1000),
    ("GameData/CarModel/993.crp", Magic::RefPack, 1000),
    ("GameData/CarModel/993.tpg", Magic::None, 100),
    ("GameData/Track/alps.crp", Magic::RefPack, 1000),
    ("GameData/Track/alps.fsh", Magic::ShpiOrRefPack, 1000),
    ("GameData/Track/alps.edg", Magic::None, 100),
    ("GameData/Simulation/CarData/356Acabrio13.sim", Magic::None, 100),
    ("GameData/Simulation/AI/TRAFCFG.DAT", Magic::None, 16),
    ("GameData/Sounds/356Acabrio13.spl", Magic::None, 16),
    ("FEData/Data/nfs5.car", Magic::None, 1000),
    ("FEData/Data/NFS5.CRP", Magic::None, 1000),
    ("FEData/Locale/festrings.loc", Magic::Bytes(b"LOCH"), 1000),
    ("FEData/Layouts/Audio.lay", Magic::None, 16),
    ("FEData/Movies/ch1.mad", Magic::Bytes(b"MADk"), 1000),
];

/// The retail file counts of the sub-folders (`GameData/Music` and `Speech` hold the two big files each); a folder
/// with less than 70 % of it makes a warning, not an error: a trimmed install may still run.
const EXPECTED_DIR_FILES: &[(&str, usize)] = &[
    ("FEData/Art", 85),
    ("FEData/Chron", 183),
    ("FEData/Controls", 82),
    ("FEData/Data", 11),
    ("FEData/Factory", 36),
    ("FEData/Layouts", 99),
    ("FEData/Locale", 107),
    ("FEData/Models", 17),
    ("FEData/Movies", 12),
    ("FEData/Showcase", 65),
    ("FEData/TrackArt", 48),
    ("GameData/CarModel", 193),
    ("GameData/DashHud", 38),
    ("GameData/Music", 2),
    ("GameData/Render", 11),
    ("GameData/Simulation", 125),
    ("GameData/Sounds", 133),
    ("GameData/Speech", 2),
    ("GameData/Track", 342),
];

/// A known edition, told by the hashes of a few small files. Informational only: an unknown edition is never rejected.
struct Variant {
    name: &'static str,
    /// (path, SHA-256)
    hashes: &'static [(&'static str, &'static str)],
}

const NFS5_CAR_RETAIL: &str = "637d775552fbb8601c84b07081176638ae2524aa8035012e2c5d2c760fd110a5";
const CRP_RETAIL: &str = "8369d01d035f90163832fcbc6c389e394c518945ede6c25e9cacf339861cef71";
const CARCMN_RETAIL: &str = "1a90855cd3a4849a611e8c4b51f088d62dc2125d0dea4894665f01eaf8bea105";

const VARIANTS: &[Variant] = &[
    Variant {
        name: "retail disc (USA 2000 / 2002 re-release, English)",
        hashes: &[("FEData/Data/nfs5.car", NFS5_CAR_RETAIL), ("FEData/Data/NFS5.CRP", CRP_RETAIL), ("GameData/CarModel/carcmn.fsh", CARCMN_RETAIL)],
    },
    Variant {
        name: "German release 3.0",
        hashes: &[
            ("FEData/Data/nfs5.car", NFS5_CAR_RETAIL),
            ("FEData/Data/NFS5.CRP", "7c2c8384143b1a63d1850d97574037ffa25ca2f02fcb9b394535f47874684514"),
            ("GameData/CarModel/carcmn.fsh", CARCMN_RETAIL),
        ],
    },
    Variant {
        name: "modded repack (2008)",
        hashes: &[
            ("FEData/Data/nfs5.car", "f260608b7d471b84cae22576bc12053dc34fab7047394dc959f898612a75d591"),
            ("FEData/Data/NFS5.CRP", CRP_RETAIL),
            ("GameData/CarModel/carcmn.fsh", "009c80588a19fb9e343166bd1f51ec55d7e054538ab9d19b7a2094d331951376"),
        ],
    },
];

/// The result of [`validate`].
#[derive(Debug, Clone, Default)]
pub struct Report {
    /// what is wrong: any entry means the set cannot be used
    pub errors: Vec<String>,
    /// what looks odd but may work
    pub warnings: Vec<String>,
    pub files: usize,
    pub bytes: u64,
    /// the known edition by file hashes; `None` = unknown (informational)
    pub variant: Option<&'static str>,
    /// the content of `version.txt`, when the set has one
    pub version: Option<String>,
}

impl Report {
    pub fn is_ok(&self) -> bool {
        self.errors.is_empty()
    }
}

fn read_head(src: &dyn Source, f: &SourceFile, n: usize) -> Result<Vec<u8>> {
    let mut r = src.open(f, 0)?.take(n as u64);
    let mut v = Vec::new();
    r.read_to_end(&mut v)?;
    Ok(v)
}

fn sha256_of(src: &dyn Source, f: &SourceFile) -> Result<String> {
    let mut r = src.open(f, 0)?;
    let (h, _) = crate::sha256_reader(&mut *r, &mut vec![0u8; 64 * 1024], &mut |_| Ok(()))?;
    Ok(crate::hex(&h))
}

/// Checks a set before it is installed (and the staging tree after the receiver wrote it): the key files are there,
/// non-trivial and begin like the format says, the folders are about as full as the retail ones. Reads a few KB plus
/// the few files of the variant check (about 0.9 MB), never the whole set. Source errors are reported as errors, not returned.
pub fn validate(src: &dyn Source) -> Report {
    let mut r = Report { files: src.files().len(), bytes: src.total_bytes(), ..Report::default() };
    if src.files().is_empty() {
        r.errors.push(format!("no GameData / FEData folders in the {}", src.describe()));
        return r;
    }
    for t in TOP_DIRS {
        let prefix = format!("{t}/");
        if !src.files().iter().any(|f| f.path.starts_with(&prefix)) {
            r.errors.push(format!("the {t} folder is missing"));
        }
    }
    for (path, magic, min) in REQUIRED {
        let Some(f) = src.find(path) else {
            r.errors.push(format!("missing {path}"));
            continue;
        };
        if f.size < *min {
            r.errors.push(format!("{path} is too small ({} bytes): a broken copy?", f.size));
            continue;
        }
        match read_head(src, f, 8) {
            Ok(head) if magic.ok(&head) => {}
            Ok(_) => r.errors.push(format!("{path} does not look like the original's file (a broken copy?)")),
            Err(e) => r.errors.push(format!("{path} cannot be read: {e}")),
        }
    }
    for (dir, expected) in EXPECTED_DIR_FILES {
        let prefix = format!("{dir}/");
        let n = src.files().iter().filter(|f| f.path.len() > prefix.len() && f.path[..prefix.len()].eq_ignore_ascii_case(&prefix)).count();
        if n * 10 < expected * 7 {
            r.warnings.push(format!("{dir} holds {n} files, a complete game has about {expected}"));
        }
    }
    if let Some(f) = src.find("version.txt")
        && let Ok(h) = read_head(src, f, 16)
    {
        r.version = Some(String::from_utf8_lossy(&h).trim_matches(|c: char| c.is_whitespace() || c == '\0').to_string()).filter(|v| !v.is_empty());
    }
    if r.is_ok() {
        r.variant = identify(src);
    }
    r
}

/// The known edition of a set, by the SHA-256 of three small files; `None` for an unknown one.
pub fn identify(src: &dyn Source) -> Option<&'static str> {
    for v in VARIANTS {
        let all = v.hashes.iter().all(|(p, h)| src.find(p).is_some_and(|f| sha256_of(src, f).is_ok_and(|x| x == *h)));
        if all {
            return Some(v.name);
        }
    }
    None
}

#[cfg(test)]
mod tests {
    use super::*;

    fn names(v: &[SourceFile]) -> Vec<&str> {
        v.iter().map(|f| f.path.as_str()).collect()
    }

    #[test]
    fn the_data_root_is_found_under_any_prefix_and_case() {
        let raw = vec![
            ("Porsche/gamedata/TRACK/alps.crp".to_string(), 10, 0),
            ("Porsche\\FEDATA\\Data\\NFS5.CRP".to_string(), 11, 1),
            ("Porsche/VERSION.TXT".to_string(), 3, 2),
            ("Porsche/nfs5.exe".to_string(), 99, 3),
            ("Porsche/readme.txt".to_string(), 9, 4),
            ("Porsche/Setup/GameData/x.bin".to_string(), 5, 5),
            ("__MACOSX/Porsche/GameData/._alps.crp".to_string(), 5, 6),
            ("Porsche/GameData/Thumbs.db".to_string(), 5, 7),
            ("other/GameData/a.bin".to_string(), 5, 8),
            ("Porsche/GameData/../../evil".to_string(), 5, 9),
        ];
        let got = select(raw);
        assert_eq!(names(&got), ["FEData/Data/NFS5.CRP", "GameData/Track/alps.crp", "version.txt"]);
    }

    #[test]
    fn a_tie_goes_to_the_shallower_root_and_duplicates_collapse() {
        let raw = vec![
            ("a/GameData/x".to_string(), 1, 0),
            ("a/b/GameData/x".to_string(), 1, 1),
            ("a/GameData/X".to_string(), 1, 2),
        ];
        let got = select(raw);
        assert_eq!(names(&got), ["GameData/x"]);
        assert_eq!(got[0].idx, 0);
    }

    #[test]
    fn nothing_without_the_two_folders() {
        assert!(select(vec![("a/b.txt".to_string(), 1, 0), ("version.txt".to_string(), 1, 1)]).is_empty());
    }

    #[test]
    fn magic_rules() {
        assert!(Magic::RefPack.ok(&[0x10, 0xFB, 0, 0]));
        assert!(Magic::RefPack.ok(&[0x11, 0xFB, 0, 0]));
        assert!(Magic::RefPack.ok(&[0x90, 0xFB, 0, 0]));
        assert!(!Magic::RefPack.ok(b"SHPI"));
        assert!(Magic::ShpiOrRefPack.ok(b"SHPI"));
    }
}
