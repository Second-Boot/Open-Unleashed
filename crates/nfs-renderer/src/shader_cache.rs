//! PLATFORM GLUE (start-up time, no visual change; `RE/notes/shader-cache.md`): the game's own on-disk cache of built pipelines
//! and compiled shaders, so a later start does not compile again what an earlier one did.
//!
//! * Vulkan: one wgpu `PipelineCache` (`Features::PIPELINE_CACHE`) handed to every pipeline the renderer builds, loaded from
//!   `vulkan/<wgpu::util::pipeline_cache_key>.bin` and written back (`save`) when the pipeline builder thread runs out of sets
//!   and when the renderer closes. The file is the game's header (magic, length, a checksum of the rest: wgpu's header has no
//!   hash of the data, and a damaged blob would reach the driver) and wgpu's data; wgpu checks its own header (its cache format,
//!   the adapter, the driver's cache UUID). A file failing either is dropped and the cache starts empty.
//! * Direct3D 12: wgpu's backend has no pipeline cache; DXC runs for every pipeline stage on every start. The vendored
//!   wgpu-hal (`third_party/wgpu-hal`, `dx12/disk_cache.rs`) keeps the compiler's output in `dx12/`, keyed by a hash of the
//!   exact HLSL, entry point, profile, arguments and compiler; a damaged or foreign file is removed and the stage compiled.
//! * Metal and OpenGL: nothing (Metal keeps its own compiled-shader cache; wgpu has no pipeline cache there).
//!
//! The folder is the application's ([`set_shader_cache_dir`]: `shader-cache` in the port's data directory, inside
//! `NFS5_SAVE_DIR` when that is set; `NFS_SHADER_CACHE=0` turns it off, `NFS_SHADER_CACHE_DIR` moves it). A missing or
//! unwritable folder only means no cache.

use std::path::PathBuf;
use std::sync::Mutex;

/// The largest Vulkan cache file kept: a cache that grows past it is not written and its file removed (the next start begins
/// empty again).
const VK_MAX_BYTES: usize = 256 << 20;
/// The Direct3D 12 folder's size limit (the least recently used files go first).
#[cfg(windows)]
const DX12_MAX_BYTES: u64 = 256 << 20;

static DIR: Mutex<Option<PathBuf>> = Mutex::new(None);

/// The folder of the cache (`None`: no cache, the default). Read when the renderer makes its device, so call it before
/// `Renderer::new`.
pub fn set_shader_cache_dir(dir: Option<PathBuf>) {
    if let Ok(mut d) = DIR.lock() {
        *d = dir;
    }
}

fn dir() -> Option<PathBuf> {
    DIR.lock().ok()?.clone()
}

struct VkCache {
    device: wgpu::Device,
    cache: wgpu::PipelineCache,
    path: PathBuf,
    /// the length of the data last read or written (a save with the same length writes nothing: a Vulkan cache only grows)
    saved_len: usize,
}

static VK: Mutex<Option<VkCache>> = Mutex::new(None);

/// The Vulkan cache file's own header: magic, the data's length, its checksum.
const VK_MAGIC: &[u8; 8] = b"OUVKPC01";
const VK_HEADER: usize = 8 + 8 + 8;

fn checksum(data: &[u8]) -> u64 {
    use std::hash::Hasher;
    // (SipHash with fixed keys: the same in every run of one build; a later Rust changing it only makes old files refused)
    let mut h = std::hash::DefaultHasher::new();
    h.write(data);
    h.finish()
}

/// The file of the cache data `data`.
fn wrap_file(data: &[u8]) -> Vec<u8> {
    let mut out = Vec::with_capacity(VK_HEADER + data.len());
    out.extend_from_slice(VK_MAGIC);
    out.extend_from_slice(&(data.len() as u64).to_le_bytes());
    out.extend_from_slice(&checksum(data).to_le_bytes());
    out.extend_from_slice(data);
    out
}

/// The cache data of a file, when its magic, length and checksum hold.
fn unwrap_file(file: &[u8]) -> Option<&[u8]> {
    if file.len() < VK_HEADER || &file[..8] != VK_MAGIC {
        return None;
    }
    let len = u64::from_le_bytes(file[8..16].try_into().ok()?);
    let sum = u64::from_le_bytes(file[16..24].try_into().ok()?);
    let data = &file[VK_HEADER..];
    (data.len() as u64 == len && checksum(data) == sum).then_some(data)
}

/// Before the instance is made: the Direct3D 12 compiled-shader folder (Windows only).
pub(crate) fn before_instance() {
    #[cfg(windows)]
    {
        let d = dir().map(|d| d.join("dx12"));
        tracing::info!(dir = ?d, "Direct3D 12 compiled-shader disk cache");
        wgpu_hal::dx12::set_disk_shader_cache(d, DX12_MAX_BYTES);
    }
}

/// The device features the cache asks for on this adapter (`PIPELINE_CACHE` on Vulkan when the cache is on).
pub(crate) fn features(adapter: &wgpu::Adapter) -> wgpu::Features {
    if dir().is_some() && wgpu::util::pipeline_cache_key(&adapter.get_info()).is_some() {
        adapter.features() & wgpu::Features::PIPELINE_CACHE
    } else {
        wgpu::Features::empty()
    }
}

/// After the device is made: the Vulkan pipeline cache from its file (an empty one when there is none or wgpu refuses it).
pub(crate) fn open(device: &wgpu::Device, adapter: &wgpu::Adapter) {
    if !device.features().contains(wgpu::Features::PIPELINE_CACHE) {
        return;
    }
    let (Some(dir), Some(key)) = (dir(), wgpu::util::pipeline_cache_key(&adapter.get_info())) else { return };
    let dir = dir.join("vulkan");
    if let Err(e) = std::fs::create_dir_all(&dir) {
        tracing::warn!(dir = %dir.display(), error = %e, "pipeline cache: cannot make the folder; no cache");
        return;
    }
    let path = dir.join(key).with_extension("bin");
    let data = std::fs::read(&path).ok().filter(|d| d.len() <= VK_MAX_BYTES + VK_HEADER).and_then(|file| match unwrap_file(&file) {
        Some(d) => Some(d.to_vec()),
        None => {
            tracing::warn!(path = %path.display(), bytes = file.len(), "Vulkan pipeline cache file damaged (its checksum): removed, starting empty");
            let _ = std::fs::remove_file(&path);
            None
        }
    });
    let make = |data: Option<&[u8]>| {
        let scope = device.push_error_scope(wgpu::ErrorFilter::Validation);
        // SAFETY: `data` is what `PipelineCache::get_data` returned on an earlier start, unchanged (the file's checksum); wgpu checks
        // its header and the driver its own: a file of another device, driver or wgpu is refused, `fallback` makes an empty cache for a stale one
        let cache = unsafe { device.create_pipeline_cache(&wgpu::PipelineCacheDescriptor { label: Some("pipeline cache"), data, fallback: true }) };
        match pollster::block_on(scope.pop()) {
            None => Some(cache),
            Some(e) => {
                tracing::warn!(error = %e, "pipeline cache refused");
                None
            }
        }
    };
    let loaded = data.as_ref().map_or(0, |d| d.len());
    let cache = match make(data.as_deref()) {
        Some(c) => c,
        None => {
            let _ = std::fs::remove_file(&path);
            match make(None) {
                Some(c) => c,
                None => return,
            }
        }
    };
    // wgpu falls back to an empty cache without a word when the data is damaged or stale (its hash, wgpu's version, the driver's
    // cache UUID): the data the new cache gives back is then far shorter than the file, which is written again at the next save
    let kept = if loaded > 0 { cache.get_data().map_or(0, |d| d.len()) } else { 0 };
    let saved_len = if kept < loaded / 2 {
        if loaded > 0 {
            tracing::warn!(path = %path.display(), loaded_bytes = loaded, kept_bytes = kept, "Vulkan pipeline cache file refused (damaged or stale): starting empty");
        }
        0
    } else {
        loaded
    };
    tracing::info!(path = %path.display(), loaded_bytes = loaded, kept_bytes = kept, "Vulkan pipeline cache");
    if let Ok(mut g) = VK.lock() {
        *g = Some(VkCache { device: device.clone(), cache, path, saved_len });
    }
}

/// The pipeline cache to build `device`'s pipelines with (`None`: none).
pub(crate) fn pipeline_cache(device: &wgpu::Device) -> Option<wgpu::PipelineCache> {
    let g = VK.lock().ok()?;
    g.as_ref().filter(|c| &c.device == device).map(|c| c.cache.clone())
}

/// Writes the Vulkan cache when it grew since the last write (a temporary file renamed into place).
pub(crate) fn save() {
    // one write at a time; the cache's data is read outside `VK`'s lock, so a pipeline being made meanwhile does not wait for it
    static SAVING: Mutex<()> = Mutex::new(());
    let Ok(_one) = SAVING.lock() else { return };
    let Some((cache, path, saved_len)) = VK.lock().ok().and_then(|g| g.as_ref().map(|c| (c.cache.clone(), c.path.clone(), c.saved_len))) else { return };
    let t0 = std::time::Instant::now();
    let Some(data) = cache.get_data() else { return };
    if data.len() == saved_len {
        return;
    }
    let done = |len: usize| {
        if let Ok(mut g) = VK.lock()
            && let Some(c) = g.as_mut()
        {
            c.saved_len = len;
        }
    };
    if data.len() > VK_MAX_BYTES {
        tracing::warn!(bytes = data.len(), "pipeline cache over its size limit: not kept (the next start begins empty)");
        let _ = std::fs::remove_file(&path);
        done(data.len());
        return;
    }
    let tmp = path.with_extension(format!("{}.tmp", std::process::id()));
    match std::fs::write(&tmp, wrap_file(&data)).and_then(|()| std::fs::rename(&tmp, &path)) {
        Ok(()) => {
            done(data.len());
            tracing::info!(bytes = data.len(), ms = crate::prof::elapsed_ms(t0) as f32, "pipeline cache written");
        }
        Err(e) => {
            let _ = std::fs::remove_file(&tmp);
            tracing::warn!(path = %path.display(), error = %e, "pipeline cache not written");
        }
    }
}

/// The renderer closes: the last write, and the device is let go.
pub(crate) fn close() {
    save();
    if let Ok(mut g) = VK.lock() {
        *g = None;
    }
}

/// A line of the Direct3D 12 compiled-shader cache's counters for the log (`None` off Windows).
pub(crate) fn dx12_stats() -> Option<String> {
    #[cfg(windows)]
    {
        let s = wgpu_hal::dx12::disk_shader_cache_stats();
        Some(format!("hits={} compiled={} stored={} rejected={} compile_ms={:.0} hlsl_ms={:.0} load_ms={:.0}", s.hits, s.compiled, s.stored, s.rejected, s.compile_ns as f64 / 1e6, s.hlsl_ns as f64 / 1e6, s.load_ns as f64 / 1e6))
    }
    #[cfg(not(windows))]
    {
        None
    }
}

#[cfg(test)]
mod tests {
    use super::{unwrap_file, wrap_file};

    /// A Vulkan cache file is taken back only as written: a flipped byte, a cut or a foreign file is refused.
    #[test]
    fn the_vulkan_cache_file_is_checked() {
        let data: Vec<u8> = (0..5000u32).map(|i| (i * 7 % 251) as u8).collect();
        let file = wrap_file(&data);
        assert_eq!(unwrap_file(&file), Some(&data[..]));
        let mut flipped = file.clone();
        flipped[2500] ^= 1;
        assert_eq!(unwrap_file(&flipped), None);
        assert_eq!(unwrap_file(&file[..file.len() - 1]), None);
        assert_eq!(unwrap_file(&data), None);
        assert_eq!(unwrap_file(&wrap_file(&[])), Some(&[][..]));
    }
}
