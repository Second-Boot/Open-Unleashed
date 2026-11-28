//! Open Unleashed addition (not upstream wgpu-hal): the compiled shaders of the Direct3D 12 backend kept on disk.
//!
//! wgpu-hal's Direct3D 12 backend turns every pipeline stage into HLSL (naga) and compiles it with DXC (or FXC) on every
//! start; its own cache (`ShaderCache`) lives only in memory. This keeps the compiler's output in a folder the application
//! names ([`set_disk_shader_cache`]): one file per compiled stage, named by a 128-bit hash of everything the compiler is given
//! (the HLSL source, the entry point, the target profile, the extra arguments) and of the compiler itself (DXC's version and
//! its DLL's size / time, or FXC), so a different source, compiler or wgpu-hal never meets an old entry.
//!
//! A file is used only when its header, its key, its length and the checksum of its contents all match and the contents
//! start like a shader container (`DXBC`); anything else is removed and the stage is compiled as without the cache. Nothing
//! here can fail a pipeline: every I/O error only means "not cached".

use alloc::{format, string::String, vec::Vec};
use core::hash::Hasher;
use core::sync::atomic::{AtomicU64, Ordering};
use std::{
    hash::DefaultHasher,
    io::Write as _,
    path::{Path, PathBuf},
    sync::Mutex,
    time::SystemTime,
};

/// The file format; bump on any change of the layout or of what goes into the key.
const FORMAT: u32 = 1;
const MAGIC: &[u8; 4] = b"OUSC";
/// magic, format, 16-byte key, payload length, payload checksum
const HEADER: usize = 4 + 4 + 16 + 8 + 8;
const EXT: &str = "dxbc";

struct Config {
    dir: PathBuf,
    max_bytes: u64,
}

static CONFIG: Mutex<Option<Config>> = Mutex::new(None);

/// Counters of the disk cache since the start of the process ([`disk_shader_cache_stats`]).
#[derive(Clone, Copy, Debug, Default)]
pub struct DiskShaderCacheStats {
    /// stages taken from disk
    pub hits: u64,
    /// stages compiled (not on disk, or the cache is off)
    pub compiled: u64,
    /// stages written to disk
    pub stored: u64,
    /// files found but refused (corrupt, truncated, another key) and removed
    pub rejected: u64,
    /// time spent in the shader compiler (DXC / FXC), nanoseconds
    pub compile_ns: u64,
    /// time spent writing HLSL with naga, nanoseconds (every pipeline stage pays it, cached or not)
    pub hlsl_ns: u64,
    /// time spent reading / checking the cached files, nanoseconds
    pub load_ns: u64,
}

static HITS: AtomicU64 = AtomicU64::new(0);
static COMPILED: AtomicU64 = AtomicU64::new(0);
static STORED: AtomicU64 = AtomicU64::new(0);
static REJECTED: AtomicU64 = AtomicU64::new(0);
static COMPILE_NS: AtomicU64 = AtomicU64::new(0);
pub(super) static HLSL_NS: AtomicU64 = AtomicU64::new(0);
static LOAD_NS: AtomicU64 = AtomicU64::new(0);
/// bytes written since the last pruning
static WRITTEN: AtomicU64 = AtomicU64::new(0);
static TMP_SERIAL: AtomicU64 = AtomicU64::new(0);

/// Turns the disk cache on (`Some(dir)`: the folder, made when missing) or off (`None`, the default) for the devices
/// created after the call, and prunes the folder to `max_bytes` (the oldest files first). Call it before the device is made.
pub fn set_disk_shader_cache(dir: Option<PathBuf>, max_bytes: u64) {
    let cfg = dir.and_then(|dir| match std::fs::create_dir_all(&dir) {
        Ok(()) => Some(Config { dir, max_bytes }),
        Err(e) => {
            log::warn!("DX12 shader disk cache: cannot make {}: {e}; the cache is off", dir.display());
            None
        }
    });
    if let Some(c) = &cfg {
        prune(&c.dir, c.max_bytes);
    }
    if let Ok(mut g) = CONFIG.lock() {
        *g = cfg;
    }
}

/// The counters so far.
pub fn disk_shader_cache_stats() -> DiskShaderCacheStats {
    DiskShaderCacheStats {
        hits: HITS.load(Ordering::Relaxed),
        compiled: COMPILED.load(Ordering::Relaxed),
        stored: STORED.load(Ordering::Relaxed),
        rejected: REJECTED.load(Ordering::Relaxed),
        compile_ns: COMPILE_NS.load(Ordering::Relaxed),
        hlsl_ns: HLSL_NS.load(Ordering::Relaxed),
        load_ns: LOAD_NS.load(Ordering::Relaxed),
    }
}

/// A device's view of the cache: the folder (taken when the device was made) and the compiler's identity.
pub(super) struct DiskCache {
    dir: PathBuf,
    max_bytes: u64,
    compiler: String,
}

impl DiskCache {
    /// The cache for a device whose compiler is `compiler` (`CompilerContainer::identity`), `None` when it is off.
    pub(super) fn for_device(compiler: String) -> Option<Self> {
        let g = CONFIG.lock().ok()?;
        let c = g.as_ref()?;
        Some(Self { dir: c.dir.clone(), max_bytes: c.max_bytes, compiler })
    }

    /// The key of one compile.
    pub(super) fn key(&self, source: &str, entry_point: &str, full_stage: &str, args: &str) -> [u8; 16] {
        let half = |salt: u8| {
            let mut h = DefaultHasher::new();
            h.write_u8(salt);
            for part in [env!("CARGO_PKG_VERSION"), self.compiler.as_str(), full_stage, entry_point, args, source] {
                h.write_usize(part.len());
                h.write(part.as_bytes());
            }
            h.write_u32(FORMAT);
            h.finish().to_le_bytes()
        };
        let mut k = [0u8; 16];
        k[..8].copy_from_slice(&half(0xA5));
        k[8..].copy_from_slice(&half(0x5A));
        k
    }

    fn path(&self, key: &[u8; 16]) -> PathBuf {
        let mut name = String::with_capacity(40);
        for b in key {
            name.push_str(&format!("{b:02x}"));
        }
        self.dir.join(name).with_extension(EXT)
    }

    /// The cached shader of `key`, checked; a file that fails a check is removed.
    pub(super) fn load(&self, key: &[u8; 16]) -> Option<Vec<u8>> {
        let t0 = std::time::Instant::now();
        let path = self.path(key);
        let data = std::fs::read(&path).ok()?;
        let r = match check(&data, key) {
            Some(payload) => {
                HITS.fetch_add(1, Ordering::Relaxed);
                // the file's time is its last use: pruning removes the least recently used first
                if let Ok(f) = std::fs::File::options().write(true).open(&path) {
                    let _ = f.set_modified(SystemTime::now());
                }
                Some(payload.to_vec())
            }
            None => {
                REJECTED.fetch_add(1, Ordering::Relaxed);
                log::warn!("DX12 shader disk cache: {} is damaged or stale, removed (the stage is compiled)", path.display());
                let _ = std::fs::remove_file(&path);
                None
            }
        };
        LOAD_NS.fetch_add(t0.elapsed().as_nanos() as u64, Ordering::Relaxed);
        r
    }

    /// Notes one compile (`ns` in the compiler).
    pub(super) fn note_compiled(ns: u64) {
        COMPILED.fetch_add(1, Ordering::Relaxed);
        COMPILE_NS.fetch_add(ns, Ordering::Relaxed);
    }

    /// Writes the compiled `shader` of `key` (a temporary file renamed into place, so a reader never sees half a file).
    pub(super) fn store(&self, key: &[u8; 16], shader: &[u8]) {
        if !shader.starts_with(b"DXBC") {
            return;
        }
        let path = self.path(key);
        let tmp = self.dir.join(format!("{}.{}.{}.tmp", path.file_stem().and_then(|s| s.to_str()).unwrap_or("x"), std::process::id(), TMP_SERIAL.fetch_add(1, Ordering::Relaxed)));
        let mut out = Vec::with_capacity(HEADER + shader.len());
        out.extend_from_slice(MAGIC);
        out.extend_from_slice(&FORMAT.to_le_bytes());
        out.extend_from_slice(key);
        out.extend_from_slice(&(shader.len() as u64).to_le_bytes());
        out.extend_from_slice(&checksum(shader).to_le_bytes());
        out.extend_from_slice(shader);
        let written = std::fs::File::create(&tmp).and_then(|mut f| f.write_all(&out)).and_then(|()| std::fs::rename(&tmp, &path));
        match written {
            Ok(()) => {
                STORED.fetch_add(1, Ordering::Relaxed);
                if WRITTEN.fetch_add(out.len() as u64, Ordering::Relaxed) + out.len() as u64 > self.max_bytes / 4 {
                    WRITTEN.store(0, Ordering::Relaxed);
                    prune(&self.dir, self.max_bytes);
                }
            }
            Err(e) => {
                let _ = std::fs::remove_file(&tmp);
                log::warn!("DX12 shader disk cache: cannot write {}: {e}", path.display());
            }
        }
    }
}

fn checksum(data: &[u8]) -> u64 {
    let mut h = DefaultHasher::new();
    h.write_u8(0xC3);
    h.write(data);
    h.finish()
}

/// The payload of a cache file when every check passes.
fn check<'a>(data: &'a [u8], key: &[u8; 16]) -> Option<&'a [u8]> {
    if data.len() < HEADER || &data[..4] != MAGIC || data[4..8] != FORMAT.to_le_bytes() || data[8..24] != key[..] {
        return None;
    }
    let len = u64::from_le_bytes(data[24..32].try_into().ok()?);
    let sum = u64::from_le_bytes(data[32..40].try_into().ok()?);
    let payload = &data[HEADER..];
    (payload.len() as u64 == len && checksum(payload) == sum && payload.starts_with(b"DXBC")).then_some(payload)
}

/// Removes the least recently used cache files until the folder holds at most three quarters of `max_bytes` (only when it
/// holds more than `max_bytes`), and stale temporary files.
fn prune(dir: &Path, max_bytes: u64) {
    let Ok(rd) = std::fs::read_dir(dir) else { return };
    let mut files: Vec<(SystemTime, u64, PathBuf)> = Vec::new();
    let mut total = 0u64;
    for e in rd.flatten() {
        let p = e.path();
        let Ok(m) = e.metadata() else { continue };
        if !m.is_file() {
            continue;
        }
        let t = m.modified().unwrap_or(SystemTime::UNIX_EPOCH);
        match p.extension().and_then(|x| x.to_str()) {
            Some(x) if x == EXT => {
                total += m.len();
                files.push((t, m.len(), p));
            }
            // a temporary file older than an hour was left by a killed process
            Some("tmp") if t.elapsed().map_or(false, |a| a.as_secs() > 3600) => {
                let _ = std::fs::remove_file(&p);
            }
            _ => {}
        }
    }
    if total <= max_bytes {
        return;
    }
    files.sort();
    let target = max_bytes / 4 * 3;
    let mut removed = 0usize;
    for (_, len, p) in files {
        if total <= target {
            break;
        }
        if std::fs::remove_file(&p).is_ok() {
            total -= len;
            removed += 1;
        }
    }
    log::info!("DX12 shader disk cache: pruned {removed} files, {total} bytes kept");
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_file_is_used_only_when_every_check_passes() {
        let dir = std::env::temp_dir().join(format!("ou-dx12-cache-test-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let c = DiskCache { dir: dir.clone(), max_bytes: 1 << 20, compiler: "test".into() };
        let k = c.key("float4 main() : SV_Target { return 1; }", "main", "ps_6_0", "");
        assert_ne!(k, c.key("float4 main() : SV_Target { return 0; }", "main", "ps_6_0", ""));
        assert_ne!(k, c.key("float4 main() : SV_Target { return 1; }", "main", "ps_6_5", ""));
        assert!(c.load(&k).is_none());
        let shader = b"DXBC0123456789abcdef".to_vec();
        c.store(&k, &shader);
        assert_eq!(c.load(&k).as_deref(), Some(&shader[..]));
        // a flipped byte in the payload: refused and removed
        let p = c.path(&k);
        let mut d = std::fs::read(&p).unwrap();
        *d.last_mut().unwrap() ^= 1;
        std::fs::write(&p, &d).unwrap();
        assert!(c.load(&k).is_none());
        assert!(!p.exists());
        // truncated
        c.store(&k, &shader);
        let d = std::fs::read(&p).unwrap();
        std::fs::write(&p, &d[..d.len() - 3]).unwrap();
        assert!(c.load(&k).is_none());
        // the right file under another key's name
        c.store(&k, &shader);
        let k2 = c.key("x", "main", "ps_6_0", "");
        std::fs::copy(&p, c.path(&k2)).unwrap();
        assert!(c.load(&k2).is_none());
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn pruning_keeps_the_folder_under_its_limit() {
        let dir = std::env::temp_dir().join(format!("ou-dx12-cache-prune-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        for i in 0..10 {
            std::fs::write(dir.join(format!("{i:032x}.{EXT}")), [0u8; 100]).unwrap();
        }
        std::fs::write(dir.join("other.txt"), [0u8; 1000]).unwrap();
        prune(&dir, 2000);
        assert_eq!(std::fs::read_dir(&dir).unwrap().count(), 11);
        prune(&dir, 500);
        let left: u64 = std::fs::read_dir(&dir).unwrap().flatten().filter(|e| e.path().extension().is_some_and(|x| x == EXT)).map(|e| e.metadata().unwrap().len()).sum();
        assert!(left <= 375 && left > 0, "{left}");
        assert!(dir.join("other.txt").exists());
        let _ = std::fs::remove_dir_all(&dir);
    }
}
