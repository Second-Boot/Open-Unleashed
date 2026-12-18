//! TEST GLUE (measurement; not the original's): `NFS_PERF_LOG=<seconds>` logs one `perf:` line per period with the windowed
//! frames' numbers: fps, the frame interval (start of a redraw to the start of the next) as mean / p50 / p95 / worst, the CPU time
//! of the redraw itself (the event handler, the presentation's wait included), and the GPU total of the frame's timed passes when
//! `NFS_PERF_GPU=1` turns the renderer's live timestamps on (the race panel's, `nfs_renderer::live_stats`: no CPU wait). Off
//! by default; a debug build of the Android app sets it to 5 s, its log is read over `adb` (`packaging/android/README.md`). Reads nothing the
//! game computes.

use std::sync::Mutex;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::{Duration, Instant};

struct Perf {
    every: Duration,
    since: Instant,
    last_begin: Option<Instant>,
    frame_ms: Vec<f32>,
    cpu_ms: Vec<f32>,
    gpu_ms: Vec<f32>,
    scene: &'static str,
    size: (u32, u32),
}

static PERF: Mutex<Option<Perf>> = Mutex::new(None);
/// Set with [`PERF`]: a redraw without the log takes no lock.
static ON: AtomicBool = AtomicBool::new(false);

pub(crate) fn enabled() -> bool {
    ON.load(Ordering::Relaxed)
}

fn period() -> Option<Duration> {
    let v = std::env::var("NFS_PERF_LOG").ok();
    let secs = match v.as_deref() {
        Some("0") | Some("off") => return None,
        Some(s) => s.parse::<f32>().ok().filter(|s| *s > 0.0).unwrap_or(5.0),
        None => return None,
    };
    Some(Duration::from_secs_f32(secs))
}

/// Read the switches once (after the renderer exists: `NFS_PERF_GPU=1` turns its live timestamps on).
pub(crate) fn init() {
    let Some(every) = period() else { return };
    if std::env::var("NFS_PERF_GPU").is_ok_and(|v| v == "1") {
        nfs_renderer::live_set(true);
    }
    tracing::info!(every_s = every.as_secs_f32(), gpu = nfs_renderer::timestamps_supported(), "perf: log on (NFS_PERF_LOG)");
    *PERF.lock().unwrap_or_else(|e| e.into_inner()) = Some(Perf {
        every,
        since: Instant::now(),
        last_begin: None,
        frame_ms: Vec::new(),
        cpu_ms: Vec::new(),
        gpu_ms: Vec::new(),
        scene: "?",
        size: (0, 0),
    });
    ON.store(true, Ordering::Relaxed);
}

/// What is on the screen (the line's `scene=`) and the surface's size, noted once a frame by the application.
pub(crate) fn note(scene: &'static str, size: (u32, u32)) {
    if let Ok(mut g) = PERF.lock()
        && let Some(p) = g.as_mut()
    {
        p.scene = scene;
        p.size = size;
    }
}

/// One redraw: made at its start, recorded when dropped (its end).
pub(crate) struct Frame(Option<Instant>);

impl Frame {
    pub(crate) fn begin(redraw: bool) -> Self {
        if !redraw || !enabled() {
            return Self(None);
        }
        let now = Instant::now();
        let mut g = PERF.lock().unwrap_or_else(|e| e.into_inner());
        let Some(p) = g.as_mut() else { return Self(None) };
        if let Some(l) = p.last_begin.replace(now) {
            p.frame_ms.push((now - l).as_secs_f32() * 1000.0);
        }
        Self(Some(now))
    }
}

fn pct(v: &mut [f32], q: f32) -> f32 {
    if v.is_empty() {
        return 0.0;
    }
    v.sort_by(f32::total_cmp);
    v[((v.len() - 1) as f32 * q).round() as usize]
}

impl Drop for Frame {
    fn drop(&mut self) {
        let Some(t0) = self.0 else { return };
        let mut g = PERF.lock().unwrap_or_else(|e| e.into_inner());
        let Some(p) = g.as_mut() else { return };
        p.cpu_ms.push(t0.elapsed().as_secs_f32() * 1000.0);
        if let Some(ms) = nfs_renderer::live_stats().gpu_total_ms {
            p.gpu_ms.push(ms as f32);
        }
        let span = p.since.elapsed();
        if span < p.every {
            return;
        }
        let n = p.frame_ms.len();
        let mean = |v: &[f32]| if v.is_empty() { 0.0 } else { v.iter().sum::<f32>() / v.len() as f32 };
        let fps = n as f32 / span.as_secs_f32();
        let (fm, cm, gm) = (mean(&p.frame_ms), mean(&p.cpu_ms), mean(&p.gpu_ms));
        let (f50, f95, fmax) = (pct(&mut p.frame_ms, 0.5), pct(&mut p.frame_ms, 0.95), pct(&mut p.frame_ms, 1.0));
        let c95 = pct(&mut p.cpu_ms, 0.95);
        let gpu = if p.gpu_ms.is_empty() { "n/a".to_string() } else { format!("{gm:.2}") };
        tracing::info!(
            "perf: scene={} size={}x{} fps={fps:.1} frame_ms mean={fm:.2} p50={f50:.2} p95={f95:.2} max={fmax:.2} cpu_ms mean={cm:.2} p95={c95:.2} gpu_ms={gpu} frames={n}",
            p.scene,
            p.size.0,
            p.size.1
        );
        p.frame_ms.clear();
        p.cpu_ms.clear();
        p.gpu_ms.clear();
        p.since = Instant::now();
    }
}
