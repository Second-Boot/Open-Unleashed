//! Open Unleashed addition (not upstream wgpu-hal), TEST GLUE: counters of the root-argument and input-assembler calls the
//! Direct3D 12 command encoder records, to measure the redundant-call removal of `command.rs` (`update_root_elements`).
//!
//! Off unless the environment variable `WGPU_DX12_ROOT_STATS` names a file: then every encoder adds its counts to the totals
//! when it ends a command list, and about once a second (at a command list's end) one line of the running totals, with the
//! milliseconds since the first one and the presents so far, is appended to that file. Rates are the difference of two lines;
//! the calls per draw need no frame count. Nothing is recorded or written when the variable is not set.

use std::{
    io::Write as _,
    path::PathBuf,
    sync::{
        atomic::{AtomicU64, Ordering},
        Mutex, OnceLock,
    },
    time::Instant,
};

/// One encoder's counts since its last flush.
#[derive(Clone, Copy, Debug, Default)]
pub(super) struct RootCallCounts {
    /// Draws through `prepare_draw` (direct ones, and the indirect ones without a command signature of their own).
    pub draws: u64,
    /// Dispatches through `prepare_dispatch` (likewise).
    pub dispatches: u64,
    /// `Set{Graphics,Compute}Root*` calls recorded.
    pub root_calls: u64,
    /// The calls upstream wgpu-hal 30.0.2 records for the same dirty root elements (one per 32-bit special constant, one
    /// per element otherwise, the elements skipped here included).
    pub root_calls_upstream: u64,
    /// `IASetIndexBuffer` / `IASetVertexBuffers` calls recorded.
    pub ia_calls: u64,
    /// The input-assembler calls upstream records (a re-set of the same buffer counted as one call).
    pub ia_calls_upstream: u64,
}

const N: usize = 7;
/// draws, dispatches, root calls, upstream root calls, IA calls, upstream IA calls, command lists
static TOTALS: [AtomicU64; N] = [const { AtomicU64::new(0) }; N];
static PRESENTS: AtomicU64 = AtomicU64::new(0);

fn target() -> Option<&'static PathBuf> {
    static TARGET: OnceLock<Option<PathBuf>> = OnceLock::new();
    TARGET
        .get_or_init(|| std::env::var_os("WGPU_DX12_ROOT_STATS").filter(|v| !v.is_empty()).map(PathBuf::from))
        .as_ref()
}

/// (first line's time, last line's time)
static CLOCK: Mutex<Option<(Instant, Instant)>> = Mutex::new(None);

/// Add an encoder's counts to the totals and zero them; about once a second append the totals to the file.
pub(super) fn flush(c: &mut RootCallCounts) {
    if let Some(path) = target() {
        let v = [c.draws, c.dispatches, c.root_calls, c.root_calls_upstream, c.ia_calls, c.ia_calls_upstream, 1];
        for (t, v) in TOTALS.iter().zip(v) {
            t.fetch_add(v, Ordering::Relaxed);
        }
        let now = Instant::now();
        let mut clock = CLOCK.lock().unwrap_or_else(|e| e.into_inner());
        let (first, last) = clock.get_or_insert((now, now));
        let first = *first;
        if now.duration_since(*last).as_millis() >= 1000 || now == first {
            *last = now;
            drop(clock);
            let t: [u64; N] = core::array::from_fn(|i| TOTALS[i].load(Ordering::Relaxed));
            if let Ok(mut f) = std::fs::OpenOptions::new().create(true).append(true).open(path) {
                let _ = writeln!(
                    f,
                    "ms={} presents={} lists={} draws={} dispatches={} root_calls={} root_calls_upstream={} ia_calls={} ia_calls_upstream={}",
                    now.duration_since(first).as_millis(),
                    PRESENTS.load(Ordering::Relaxed),
                    t[6], t[0], t[1], t[2], t[3], t[4], t[5]
                );
            }
        }
    }
    *c = RootCallCounts::default();
}

/// Called on every present (counted for the file's lines).
pub(super) fn on_present() {
    if target().is_some() {
        PRESENTS.fetch_add(1, Ordering::Relaxed);
    }
}
