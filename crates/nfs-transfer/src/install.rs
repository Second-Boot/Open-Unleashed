//! Installing a set into a game root: extract into a staging folder beside the destination, validate it there, then
//! rename into place. A cancelled or failed import never leaves a half tree where the engine looks for the data.

use crate::dataset::{DirSource, Report, Source, SourceFile, validate};
use crate::{CancelToken, Error, Meter, Phase, ProgressFn, Result};
use std::io::{Read, Write};
use std::path::{Path, PathBuf};

/// The staging folder of a destination: a sibling, so the final rename stays on one file system.
pub fn staging_dir(dest: &Path) -> PathBuf {
    let mut name = dest.file_name().map(|n| n.to_os_string()).unwrap_or_else(|| "game".into());
    name.push(".incoming");
    dest.with_file_name(name)
}

/// What a swap that died half-way (a crash, a power cut) left in `dest`: an old entry set aside as `<name>.old-xxxxxxxx` goes back
/// when nothing took its place, and is deleted when something did.
fn settle_aside(dest: &Path) {
    for e in std::fs::read_dir(dest).into_iter().flatten().flatten() {
        let Ok(name) = e.file_name().into_string() else { continue };
        let Some((base, tag)) = name.rsplit_once(".old-") else { continue };
        if base.is_empty() || tag.len() != 8 || !tag.bytes().all(|b| b.is_ascii_hexdigit()) {
            continue;
        }
        let target = dest.join(base);
        if target.exists() {
            remove_any(&e.path());
        } else {
            let _ = std::fs::rename(e.path(), target);
        }
    }
}

fn remove_any(p: &Path) {
    let _ = std::fs::remove_dir_all(p).or_else(|_| std::fs::remove_file(p));
}

/// A name Windows gives to a device or silently changes (`con`, `nul.txt`, a trailing dot or space); refused everywhere, the
/// game's data has none.
fn windows_special(c: &str) -> bool {
    let stem = c.split('.').next().unwrap_or(c).trim_end().to_ascii_lowercase();
    let numbered = |p: &str| stem.strip_prefix(p).is_some_and(|n| n.len() == 1 && n.as_bytes()[0].is_ascii_digit());
    c.ends_with(['.', ' ']) || matches!(stem.as_str(), "con" | "prn" | "aux" | "nul") || numbered("com") || numbered("lpt")
}

/// `path` + the dataset path `rel` (`/`-separated), checked to stay inside `base`.
pub(crate) fn join_rel(base: &Path, rel: &str) -> Result<PathBuf> {
    let mut p = base.to_path_buf();
    for c in rel.split('/') {
        if c.is_empty() || c == "." || c == ".." || c.contains(['\\', ':', '\0']) || windows_special(c) {
            return Err(Error::Protocol(format!("unsafe path {rel:?}")));
        }
        p.push(c);
    }
    Ok(p)
}

fn check(report: &Report, what: &str) -> Result<()> {
    if report.is_ok() {
        Ok(())
    } else {
        Err(Error::Invalid(format!("{what}: {}", report.errors.join("; "))))
    }
}

/// Writes every file of `src` below `staging`. Progress counts bytes written. `staging` must not exist yet or be empty.
pub(crate) fn copy_to_staging(src: &dyn Source, staging: &Path, meter: &mut Meter<'_>, cancel: &CancelToken) -> Result<()> {
    let mut buf = vec![0u8; 1 << 20];
    for f in src.files() {
        if cancel.is_cancelled() {
            return Err(Error::Cancelled);
        }
        meter.set_current(&f.path);
        copy_one(src, f, staging, &mut buf, meter, cancel)?;
        meter.file_done();
    }
    Ok(())
}

fn copy_one(src: &dyn Source, f: &SourceFile, staging: &Path, buf: &mut [u8], meter: &mut Meter<'_>, cancel: &CancelToken) -> Result<()> {
    let target = join_rel(staging, &f.path)?;
    if let Some(parent) = target.parent() {
        std::fs::create_dir_all(parent)?;
    }
    let mut out = std::io::BufWriter::with_capacity(1 << 16, std::fs::File::create(&target)?);
    // one byte past the size is enough to see an entry that unpacks to more than it says (a ZIP bomb must not fill the disk)
    let mut input = src.open(f, 0)?.take(f.size.saturating_add(1));
    let mut written = 0u64;
    loop {
        if cancel.is_cancelled() {
            return Err(Error::Cancelled);
        }
        let n = input.read(buf).map_err(|e| match e.kind() {
            std::io::ErrorKind::InvalidData | std::io::ErrorKind::UnexpectedEof => Error::Corrupt { path: f.path.clone(), why: e.to_string() },
            _ => Error::from(e),
        })?;
        if n == 0 {
            break;
        }
        out.write_all(&buf[..n])?;
        written += n as u64;
        meter.add_bytes(n as u64);
    }
    out.flush()?;
    if written != f.size {
        return Err(Error::Corrupt { path: f.path.clone(), why: format!("{written} bytes instead of {}", f.size) });
    }
    Ok(())
}

/// Validates the staged tree and moves it into `dest`: every top-level entry of the staging folder replaces the
/// same-named entry of `dest` (the old one is set aside and deleted only after all of them are in place; on a failure the
/// old ones come back). Other things in `dest` (the player's own files, an HD pack) are left alone. Removes the staging folder.
pub(crate) fn finish_install(staging: &Path, dest: &Path, meter: &mut Meter<'_>, cancel: &CancelToken) -> Result<Report> {
    meter.phase(Phase::Verifying, 0, 0);
    let staged = DirSource::scan(staging)?;
    let report = validate(&staged);
    check(&report, "the received data is not complete")?;
    if cancel.is_cancelled() {
        return Err(Error::Cancelled);
    }
    meter.phase(Phase::Installing, 0, 0);
    swap_in(staging, dest)?;
    meter.finish();
    Ok(report)
}

fn swap_in(staging: &Path, dest: &Path) -> Result<()> {
    if let Some(parent) = dest.parent().filter(|p| !p.as_os_str().is_empty()) {
        std::fs::create_dir_all(parent)?;
    }
    if !dest.exists() {
        std::fs::rename(staging, dest)?;
        return Ok(());
    }
    if !dest.is_dir() {
        return Err(Error::Invalid(format!("{} exists and is not a folder", dest.display())));
    }
    settle_aside(dest);
    let tag = format!("{:08x}", crate::random_u64() as u32);
    let mut moved: Vec<(PathBuf, PathBuf)> = Vec::new(); // (old entry set aside, its place)
    let mut placed: Vec<PathBuf> = Vec::new();
    let result = (|| -> Result<()> {
        for e in std::fs::read_dir(staging)?.flatten() {
            let name = e.file_name();
            let target = dest.join(&name);
            if target.exists() {
                let mut aside = name.clone();
                aside.push(format!(".old-{tag}"));
                let aside = dest.join(aside);
                std::fs::rename(&target, &aside)?;
                moved.push((aside, target.clone()));
            }
            std::fs::rename(e.path(), &target)?;
            placed.push(target);
        }
        Ok(())
    })();
    if let Err(e) = result {
        for p in placed.iter().rev() {
            remove_any(p);
        }
        for (aside, target) in moved.iter().rev() {
            let _ = std::fs::rename(aside, target);
        }
        return Err(e);
    }
    for (aside, _) in &moved {
        remove_any(aside);
    }
    let _ = std::fs::remove_dir_all(staging);
    Ok(())
}

/// The whole import of a folder / ZIP / ISO: validate the source, extract into staging, validate the staging tree, swap
/// into `dest`. A failure or a cancel removes the staging folder and leaves `dest` as it was.
pub fn import(src: &dyn Source, dest: &Path, progress: ProgressFn<'_>, cancel: &CancelToken) -> Result<Report> {
    let source_report = validate(src);
    check(&source_report, &format!("the {} does not hold the game data", src.describe()))?;
    let staging = staging_dir(dest);
    let _ = std::fs::remove_dir_all(&staging);
    std::fs::create_dir_all(&staging)?;
    let mut meter = Meter::new(progress, Phase::Copying, src.files().len(), src.total_bytes());
    let r = copy_to_staging(src, &staging, &mut meter, cancel).and_then(|()| finish_install(&staging, dest, &mut meter, cancel));
    if r.is_err() {
        let _ = std::fs::remove_dir_all(&staging);
    }
    r
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;

    /// A minimal valid set written into `root`: the key files with their magic, in a mix of case.
    pub fn write_min_set(root: &Path, extra: usize) {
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
        for i in 0..extra {
            put(&format!("GameData/Track/extra{i}.bin"), b"e", 10_000 + i * 7);
        }
    }

    pub fn scratch(name: &str) -> PathBuf {
        let p = std::env::temp_dir().join(format!("nfs-transfer-{}-{name}", std::process::id()));
        let _ = std::fs::remove_dir_all(&p);
        std::fs::create_dir_all(&p).unwrap();
        p
    }

    #[test]
    fn a_folder_with_a_prefix_imports_and_replaces_in_place() {
        let tmp = scratch("imp");
        let src_root = tmp.join("disc/Porsche");
        write_min_set(&src_root, 3);
        std::fs::write(src_root.join("nfs5.exe"), b"MZ").unwrap();
        let dest = tmp.join("out/game");
        // an older install with a stray file and a player's own file
        std::fs::create_dir_all(dest.join("GameData")).unwrap();
        std::fs::write(dest.join("GameData/old.bin"), b"old").unwrap();
        std::fs::write(dest.join("mine.txt"), b"keep").unwrap();
        let src = DirSource::scan(&tmp.join("disc")).unwrap();
        let mut last = None;
        let rep = import(&src, &dest, &mut |p| last = Some(p.clone()), &CancelToken::new()).unwrap();
        assert!(rep.is_ok());
        assert!(dest.join("GameData/Track/alps.crp").is_file());
        assert!(!dest.join("GameData/old.bin").exists(), "the old GameData is replaced, not merged");
        assert_eq!(std::fs::read(dest.join("mine.txt")).unwrap(), b"keep");
        assert!(!dest.join("nfs5.exe").exists());
        assert!(!staging_dir(&dest).exists());
        assert!(std::fs::read_dir(&dest).unwrap().flatten().all(|e| !e.file_name().to_string_lossy().contains(".old-")));
        let l = last.unwrap();
        assert_eq!(l.bytes_done, l.bytes_total);
        std::fs::remove_dir_all(tmp).unwrap();
    }

    #[test]
    fn what_a_dead_swap_left_is_put_back_or_removed() {
        let tmp = scratch("aside");
        std::fs::create_dir_all(tmp.join("GameData.old-0123abcd")).unwrap();
        std::fs::create_dir_all(tmp.join("FEData")).unwrap();
        std::fs::create_dir_all(tmp.join("FEData.old-0123abcd")).unwrap();
        std::fs::write(tmp.join("notes.old-mine"), b"keep").unwrap();
        settle_aside(&tmp);
        let mut left: Vec<String> = std::fs::read_dir(&tmp).unwrap().flatten().map(|e| e.file_name().into_string().unwrap()).collect();
        left.sort();
        assert_eq!(left, ["FEData", "GameData", "notes.old-mine"]);
        std::fs::remove_dir_all(tmp).unwrap();
    }

    #[test]
    fn unsafe_names_are_refused() {
        let b = Path::new("x");
        for bad in ["a/../b", "/a", "a//b", "a\\b", "c:/a", "GameData/CON", "GameData/nul.txt", "GameData/com1.fsh", "GameData/a.", "GameData/a "] {
            assert!(join_rel(b, bad).is_err(), "{bad}");
        }
        for good in ["GameData/Track/alps.crp", "GameData/console.x", "GameData/com10.x", "GameData/..a"] {
            assert!(join_rel(b, good).is_ok(), "{good}");
        }
    }

    /// A file that gives more than its size says, as a crafted ZIP entry does, stops one byte past it.
    #[test]
    fn a_file_longer_than_it_says_is_cut_off() {
        struct Endless(Vec<SourceFile>);
        impl Source for Endless {
            fn files(&self) -> &[SourceFile] {
                &self.0
            }
            fn open(&self, _: &SourceFile, _: u64) -> Result<Box<dyn Read + Send + '_>> {
                Ok(Box::new(std::io::repeat(7)))
            }
            fn describe(&self) -> String {
                "endless".into()
            }
        }
        let tmp = scratch("bomb");
        let src = Endless(vec![SourceFile { path: "GameData/a.bin".into(), size: 10, idx: 0 }]);
        let mut cb = |_: &crate::Progress| {};
        let mut meter = Meter::new(&mut cb, Phase::Copying, 1, 10);
        let e = copy_to_staging(&src, &tmp, &mut meter, &CancelToken::new()).unwrap_err();
        assert!(matches!(e, Error::Corrupt { .. }), "{e}");
        assert!(std::fs::metadata(tmp.join("GameData/a.bin")).unwrap().len() <= 11);
        std::fs::remove_dir_all(tmp).unwrap();
    }

    #[test]
    fn an_incomplete_source_is_refused_and_touches_nothing() {
        let tmp = scratch("bad");
        write_min_set(&tmp.join("src"), 0);
        std::fs::remove_file(tmp.join("src/FEData/Locale/festrings.loc")).unwrap();
        let src = DirSource::scan(&tmp.join("src")).unwrap();
        let dest = tmp.join("dest");
        let e = import(&src, &dest, &mut |_| {}, &CancelToken::new()).unwrap_err();
        assert!(e.to_string().contains("festrings.loc"), "{e}");
        assert!(!dest.exists() && !staging_dir(&dest).exists());
        std::fs::remove_dir_all(tmp).unwrap();
    }

    /// A source that cancels when its fifth file is opened.
    struct CancelAt<'a>(&'a DirSource, CancelToken, std::sync::atomic::AtomicUsize);
    impl Source for CancelAt<'_> {
        fn files(&self) -> &[SourceFile] {
            self.0.files()
        }
        fn open(&self, f: &SourceFile, off: u64) -> Result<Box<dyn Read + Send + '_>> {
            if self.2.fetch_add(1, std::sync::atomic::Ordering::SeqCst) == 40 {
                self.1.cancel();
            }
            self.0.open(f, off)
        }
        fn describe(&self) -> String {
            self.0.describe()
        }
    }

    #[test]
    fn a_cancel_leaves_no_half_tree() {
        let tmp = scratch("cancel");
        write_min_set(&tmp.join("src"), 60);
        let dir = DirSource::scan(&tmp.join("src")).unwrap();
        let cancel = CancelToken::new();
        let src = CancelAt(&dir, cancel.clone(), Default::default());
        let dest = tmp.join("dest");
        let e = import(&src, &dest, &mut |_| {}, &cancel).unwrap_err();
        assert!(matches!(e, Error::Cancelled), "{e}");
        assert!(!dest.exists() && !staging_dir(&dest).exists());
        std::fs::remove_dir_all(tmp).unwrap();
    }

    #[test]
    fn the_validator_flags_a_broken_key_file() {
        let tmp = scratch("val");
        write_min_set(&tmp.join("s"), 0);
        std::fs::write(tmp.join("s/GameData/Render/common.fsh"), vec![0u8; 5000]).unwrap();
        let r = validate(&DirSource::scan(&tmp.join("s")).unwrap());
        assert!(!r.is_ok());
        assert!(r.errors.iter().any(|e| e.contains("common.fsh")), "{:?}", r.errors);
        assert!(!r.warnings.is_empty(), "the folders are far from full");
        assert_eq!(r.version.as_deref(), Some("3.2"));
        std::fs::remove_dir_all(tmp).unwrap();
    }
}
