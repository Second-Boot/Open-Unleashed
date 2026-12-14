//! Which copy of the game data the tests run on (TEST GLUE, nothing here is a rule of the original).
//!
//! The data tests pin values read out of the shipped files: hashes of decoded textures, string
//! counts, the car catalogue's first record, the front end's helptext keys. Those values belong to
//! one copy of the data. The reference is the **retail** disc data (USA 2000, English, the same bytes
//! as the 2002 rerelease). The other known sets:
//!
//! * a modded 2008 Russian **repack**, as many installs are (87 files differ: every car texture,
//!   `carcmn.fsh`, the front end's art and fonts, `nfs5.car`, two `.sim`, the bonus cars, the Russian
//!   strings, a Graphics screen without the wide-screen combo);
//! * the **German European 3.0** disc (`De30`): the retail data but 14 files ([`DE30_DIFFERS`]: the German
//!   speech bank, the chapter movies' sound, its own build of the front end's 17 pt font, the European
//!   start-up picture, the race button's LOS!, the unread `nfs5.crp`; `RE/notes/data-sets.md`). Its strings are the
//!   retail multi-language tables.
//!
//! A test whose expected value differs between sets takes it from [`DataSet::pick`] with a
//! [`per_set!`] value, every set by name; a German 3.0 value not given is the retail one, as the
//! German data is the retail data outside [`DE30_DIFFERS`].
//!
//! Any other data (another language, a mod) is **not skipped**: [`need_data_set!`] fails the test and
//! names every fingerprint file that matched no known set, with its hash, so a new variant is examined
//! and added here by hand. No game data at all still skips, as [`need_game!`].
//!
//! The fingerprint is a handful of small files, one per family the pinned tests read, plus the
//! names of the car-model and track folders (the repack's bonus cars are extra files). A variant that
//! matches the fingerprint and differs elsewhere fails the pinned test itself: add a file of that
//! family to [`FINGERPRINT`] when it happens.

use std::path::{Path, PathBuf};
use std::sync::OnceLock;

/// A known copy of the game data.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum DataSet {
    /// The retail disc data (USA 2000, English): the reference.
    Retail,
    /// The modded 2008 Russian repack (87 files differ from the retail data).
    Repack,
    /// The German European 3.0 disc (redump 41153, serial EAG08903050D, `version.txt` 3.0): the retail data
    /// but the 14 files of [`DE30_DIFFERS`]. Every value a test does not give for it is the retail one
    /// ([`PerSet::de30`]).
    De30,
}

/// The files of the German 3.0 data that are not byte-identical to the retail data; every other file is (the
/// retail copy also carries an `nfs5.exe`, the German data none). Names as on the disc.
pub const DE30_DIFFERS: [&str; 14] = [
    "FEData/Art/loadscrn.fsh",
    "FEData/Art/racebutton.fsh",
    "FEData/Art/Univers17b.ffn",
    "FEData/Art/vssver.scc",
    "FEData/Data/nfs5.crp",
    "FEData/Layouts/vssver.scc",
    "FEData/Movies/ch1.mad",
    "FEData/Movies/ch2.mad",
    "FEData/Movies/ch3.mad",
    "FEData/Movies/ch4.mad",
    "FEData/Movies/ch5.mad",
    "GameData/Speech/zzzxeng.viv",
    "readme.txt",
    "version.txt",
];

/// One expected value per known data set, by name; written with [`per_set!`].
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct PerSet<T> {
    pub retail: T,
    pub repack: T,
    /// The German 3.0 data's value; `None` = the retail value, which holds for everything read outside
    /// [`DE30_DIFFERS`]. A test reading one of those files gives its own.
    pub de30: Option<T>,
}

/// A [`PerSet`] by name: `per_set!(retail: a, repack: b)` (the German 3.0 data takes the retail value) or
/// `per_set!(retail: a, repack: b, de30: c)`. Usable in `const` items.
#[macro_export]
macro_rules! per_set {
    (retail: $r:expr, repack: $p:expr $(,)?) => {
        $crate::PerSet { retail: $r, repack: $p, de30: None }
    };
    (retail: $r:expr, repack: $p:expr, de30: $d:expr $(,)?) => {
        $crate::PerSet { retail: $r, repack: $p, de30: Some($d) }
    };
}

impl DataSet {
    /// Every known set, in identification order.
    pub const ALL: [DataSet; 3] = [DataSet::Retail, DataSet::Repack, DataSet::De30];

    /// The value this data set expects.
    pub fn pick<T>(self, v: PerSet<T>) -> T {
        match self {
            DataSet::Retail => v.retail,
            DataSet::Repack => v.repack,
            DataSet::De30 => v.de30.unwrap_or(v.retail),
        }
    }

    /// The set's name in reports.
    pub fn name(self) -> &'static str {
        match self {
            DataSet::Retail => "retail",
            DataSet::Repack => "repack",
            DataSet::De30 => "German 3.0",
        }
    }
}

/// One fingerprint item: a file (or, ending in `/`, a folder's sorted lower-case file names) and its
/// FNV-1a 64 on each known set. Names are matched without regard to case.
pub const FINGERPRINT: &[(&str, PerSet<u64>)] = &[
    ("FEData/Data/nfs5.car", per_set!(retail: 0x5cec_407e_7029_6aa1, repack: 0xf170_5360_3994_bf8f)),
    ("FEData/Locale/FEStrings.loc", per_set!(retail: 0x73b9_d268_091a_23ce, repack: 0xf06a_9cf6_e97b_54cb)),
    ("FEData/Locale/FEStrings.csv", per_set!(retail: 0x066f_ac4b_2236_b905, repack: 0x3a1a_3fae_4f5d_a1ff)),
    ("GameData/DashHud/hud.loc", per_set!(retail: 0x4010_cb4b_ed18_9384, repack: 0x2b71_627e_7d99_1f5e)),
    ("FEData/Layouts/graphicsettings.lay", per_set!(retail: 0x5865_4897_4330_1e6e, repack: 0x6952_ac63_1fbb_f4ca)),
    ("FEData/Art/Univers17b.ffn", per_set!(retail: 0x8e4b_200d_cdcf_2055, repack: 0x43d4_f97c_5fda_ae96, de30: 0x8320_025a_6078_9844)),
    ("GameData/DashHud/UniversC12b.ffn", per_set!(retail: 0x8978_9f12_d02f_8ac3, repack: 0x4106_2291_8852_eb37)),
    ("GameData/CarModel/356_1D.fsh", per_set!(retail: 0xc7fa_a888_843a_a433, repack: 0xd3b9_46b0_1a63_9a79)),
    ("GameData/CarModel/carcmn.fsh", per_set!(retail: 0x0544_f2fe_266c_dc7f, repack: 0x6dd8_fd3c_2dbc_9c06)),
    ("GameData/Speech/zzzxeng.viv", per_set!(retail: 0x51eb_ccd9_f971_a7a3, repack: 0x1dbb_3b80_e21c_02a9, de30: 0x75ee_bb40_cd59_67ed)),
    ("GameData/Simulation/CarData/959coupe29.sim", per_set!(retail: 0xca92_88cf_4dc2_302c, repack: 0x3ceb_bafe_c517_f5bb)),
    ("GameData/CarModel/", per_set!(retail: 0x3f99_6b3f_9e91_457c, repack: 0xaf53_c4f4_0a77_9f37)),
    ("GameData/Track/", per_set!(retail: 0x5789_cc98_e4c7_9e33, repack: 0x5789_cc98_e4c7_9e33)),
];

fn fnv(h: &mut u64, b: &[u8]) {
    for &x in b {
        *h = (*h ^ x as u64).wrapping_mul(0x0100_0000_01b3);
    }
}

/// `rel` under `root`, each component matched without regard to case.
fn find(root: &Path, rel: &str) -> Option<PathBuf> {
    let mut cur = root.to_path_buf();
    for part in rel.split('/').filter(|p| !p.is_empty()) {
        let hit = std::fs::read_dir(&cur).ok()?.flatten().find(|e| e.file_name().to_string_lossy().eq_ignore_ascii_case(part))?;
        cur = hit.path();
    }
    Some(cur)
}

/// The hash of one fingerprint item, `None` when it is missing.
fn item_hash(root: &Path, rel: &str) -> Option<u64> {
    let path = find(root, rel)?;
    let mut h = 0xcbf2_9ce4_8422_2325u64;
    if rel.ends_with('/') {
        let mut names: Vec<String> = std::fs::read_dir(&path).ok()?.flatten().filter(|e| e.path().is_file()).map(|e| e.file_name().to_string_lossy().to_lowercase()).collect();
        names.sort();
        for n in names {
            fnv(&mut h, n.as_bytes());
            fnv(&mut h, b"\n");
        }
    } else {
        fnv(&mut h, &std::fs::read(&path).ok()?);
    }
    Some(h)
}

/// Identify the data under `root`: the known set every fingerprint item matches, or the report of
/// the items that match no known set.
pub fn identify(root: &Path) -> Result<DataSet, String> {
    let got: Vec<Option<u64>> = FINGERPRINT.iter().map(|(rel, _)| item_hash(root, rel)).collect();
    for set in DataSet::ALL {
        if FINGERPRINT.iter().zip(&got).all(|(&(_, v), g)| *g == Some(set.pick(v))) {
            return Ok(set);
        }
    }
    let mut report = format!("UNKNOWN GAME DATA SET at {}: it is none of the known sets (retail, repack, German 3.0). The data tests pin values per known set; examine this variant and add it to nfs-devdata `data_set.rs`. Fingerprint:\n", root.display());
    for (&(rel, v), g) in FINGERPRINT.iter().zip(&got) {
        let what = match g {
            None => "MISSING".to_string(),
            Some(h) => {
                let sets: Vec<&str> = DataSet::ALL.iter().filter(|s| s.pick(v) == *h).map(|s| s.name()).collect();
                if sets.is_empty() {
                    let known: Vec<String> = DataSet::ALL.iter().map(|s| format!("{} {:#018x}", s.name(), s.pick(v))).collect();
                    format!("{h:#018x} (UNKNOWN; {})", known.join(", "))
                } else {
                    format!("{h:#018x} ({})", sets.join(", "))
                }
            }
        };
        report.push_str(&format!("  {rel}: {what}\n"));
    }
    Err(report)
}

/// The developer's data root and its data set; `None` without game data. Panics on unknown data
/// (identified once per process).
pub fn known_data_set() -> Option<(PathBuf, DataSet)> {
    static CACHE: OnceLock<Option<(PathBuf, Result<DataSet, String>)>> = OnceLock::new();
    let (root, set) = CACHE.get_or_init(|| crate::dev_game_root().map(|r| {
        let s = identify(&r);
        (r, s)
    })).as_ref()?;
    match set {
        Ok(s) => Some((root.clone(), *s)),
        Err(report) => panic!("{report}"),
    }
}

/// `(root, data set)`, or print `skipping: original game data not found` and `return` from the calling
/// test; **fails** the test on data that is no known set ([`known_data_set`]).
#[macro_export]
macro_rules! need_data_set {
    () => {
        match $crate::known_data_set() {
            Some(r) => r,
            None => {
                eprintln!("skipping: original game data not found");
                return;
            }
        }
    };
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Data that is no known set is reported item by item, never taken for a known one.
    #[test]
    fn an_unknown_copy_is_reported_not_identified() {
        let dir = std::env::temp_dir().join(format!("nfs-devdata-unknown-{}", std::process::id()));
        std::fs::create_dir_all(dir.join("FEData/Data")).unwrap();
        std::fs::write(dir.join("FEData/Data/NFS5.CAR"), b"not the catalogue").unwrap();
        let report = identify(&dir).unwrap_err();
        std::fs::remove_dir_all(&dir).unwrap();
        assert!(report.starts_with("UNKNOWN GAME DATA SET"));
        // the file is found whatever its case, and its hash is named; a missing one says so
        assert!(report.contains("FEData/Data/nfs5.car: 0x") && report.contains("(UNKNOWN; retail 0x"), "{report}");
        assert!(report.contains("GameData/Speech/zzzxeng.viv: MISSING"), "{report}");
    }

    /// Every two known sets' fingerprints differ (some item tells them apart).
    #[test]
    fn the_known_sets_are_told_apart() {
        for (i, a) in DataSet::ALL.iter().enumerate() {
            for b in &DataSet::ALL[i + 1..] {
                assert!(FINGERPRINT.iter().any(|&(_, v)| a.pick(v) != b.pick(v)), "{a:?} / {b:?}");
            }
        }
    }

    /// A German 3.0 value not given is the retail one; a given one wins.
    #[test]
    fn de30_takes_the_retail_value_unless_given() {
        assert_eq!(DataSet::De30.pick(per_set!(retail: 1, repack: 2)), 1);
        assert_eq!(DataSet::De30.pick(per_set!(retail: 1, repack: 2, de30: 3)), 3);
        assert_eq!(DataSet::Repack.pick(per_set!(retail: 1, repack: 2, de30: 3)), 2);
    }

    /// The German 3.0 fingerprint differs from the retail one only in files of [`DE30_DIFFERS`].
    #[test]
    fn de30_fingerprint_differs_only_in_its_files() {
        for &(rel, v) in FINGERPRINT {
            if v.de30.is_some_and(|d| d != v.retail) {
                assert!(DE30_DIFFERS.iter().any(|f| f.eq_ignore_ascii_case(rel)), "{rel}");
            }
        }
    }
}
