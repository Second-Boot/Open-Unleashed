//! **PLATFORM GLUE**: free disk space and the folder the data is installed into.

use std::path::{Path, PathBuf};

/// Free bytes on the volume that holds `path` (or its nearest existing parent); `None` when the platform does not say.
pub(crate) fn free_bytes(path: &Path) -> Option<u64> {
    let mut p = path.to_path_buf();
    while !p.exists() {
        if !p.pop() {
            return None;
        }
    }
    free_on(&p)
}

#[cfg(unix)]
fn free_on(p: &Path) -> Option<u64> {
    use std::os::unix::ffi::OsStrExt;
    let c = std::ffi::CString::new(p.as_os_str().as_bytes()).ok()?;
    // SAFETY: a NUL-terminated path and a zeroed out-structure of the C type
    unsafe {
        let mut s: libc::statvfs = std::mem::zeroed();
        if libc::statvfs(c.as_ptr(), &mut s) != 0 {
            return None;
        }
        #[allow(clippy::unnecessary_cast)]
        Some(s.f_bavail as u64 * s.f_frsize as u64)
    }
}

#[cfg(windows)]
fn free_on(p: &Path) -> Option<u64> {
    use std::os::windows::ffi::OsStrExt;
    #[link(name = "kernel32")]
    unsafe extern "system" {
        fn GetDiskFreeSpaceExW(dir: *const u16, avail: *mut u64, total: *mut u64, free: *mut u64) -> i32;
    }
    let w: Vec<u16> = p.as_os_str().encode_wide().chain(std::iter::once(0)).collect();
    let (mut a, mut t, mut f) = (0u64, 0u64, 0u64);
    // SAFETY: a NUL-terminated wide path and three out values
    (unsafe { GetDiskFreeSpaceExW(w.as_ptr(), &mut a, &mut t, &mut f) } != 0).then_some(a)
}

#[cfg(not(any(unix, windows)))]
fn free_on(_: &Path) -> Option<u64> {
    None
}

/// Where the data goes: `NFS5_GAME_PATH` when it names a folder; on Android that is the app's own external files folder (set by
/// `android.rs`); else `game/` beside the executable when it can be written there (Windows / Linux packages), else the per-user
/// `game/` of the data directory (always on macOS and iOS: the bundle is not written to; on iOS that is the container's
/// `Library/Application Support/PorscheUnleashed/game`). `GamePaths::locate` finds each of them.
pub(crate) fn install_dir() -> PathBuf {
    if let Some(p) = std::env::var_os("NFS5_GAME_PATH").filter(|v| !v.is_empty()) {
        return PathBuf::from(p);
    }
    if !cfg!(any(target_os = "macos", target_os = "ios"))
        && let Some(beside) = std::env::current_exe().ok().and_then(|e| e.parent().map(|d| d.join("game")))
        && can_install(&beside)
    {
        return beside;
    }
    nfs_assets::platform::data_dir().join("game")
}

/// Whether an install into `dir` can work: its staging folder is made beside it, and the entries are renamed inside it (a package
/// unpacked by root has an empty `game/` the player cannot write to).
fn can_install(dir: &Path) -> bool {
    dir.parent().is_some_and(writable) && (!dir.exists() || writable(dir))
}

/// Whether a file can be made in `dir` (tried: permissions, read-only mounts and Windows' ACLs all answer the same way).
fn writable(dir: &Path) -> bool {
    let probe = dir.join(format!(".ou-write-test-{}", std::process::id()));
    let ok = std::fs::File::create(&probe).is_ok();
    let _ = std::fs::remove_file(&probe);
    ok
}

#[cfg(test)]
mod tests {
    use super::*;

    #[cfg(unix)]
    #[test]
    fn a_folder_that_cannot_be_written_is_not_chosen() {
        use std::os::unix::fs::PermissionsExt;
        let root = std::env::temp_dir().join(format!("ou-space-{}", std::process::id()));
        let game = root.join("game");
        std::fs::create_dir_all(&root).unwrap();
        assert!(can_install(&game) && !game.exists(), "asking makes no folder");
        std::fs::create_dir_all(&game).unwrap();
        assert!(can_install(&game));
        std::fs::set_permissions(&game, std::fs::Permissions::from_mode(0o555)).unwrap();
        // root may write anywhere (the CI container)
        if std::fs::File::create(game.join("x")).is_err() {
            assert!(!can_install(&game));
        }
        std::fs::set_permissions(&game, std::fs::Permissions::from_mode(0o755)).unwrap();
        std::fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn free_space_of_an_existing_folder_and_of_a_missing_one_below_it() {
        let here = std::env::temp_dir();
        let a = free_bytes(&here);
        assert!(a.is_some_and(|b| b > 0));
        assert_eq!(free_bytes(&here.join("no-such-folder").join("deeper")).is_some(), true);
    }
}
