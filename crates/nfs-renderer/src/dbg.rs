//! The renderer's `NFS_*` diagnostics and test switches, read **once**: [`flags`] snapshots them on first use into one
//! [`Flags`] (`std::env::var` takes the process's environment lock and allocates; `NFS_EDR_PROBE` is asked every frame of an
//! occluded window). They are not meant to be toggled while the game runs: the only writer of the environment is `main`,
//! before the renderer exists. Every `NFS_*` the renderer reads is here (the test-only `WGSL_DUMP` of `wgsl.rs` aside).

use std::sync::OnceLock;

/// TEST GLUE `NFS_NEAR_DEBUG=<level>` (ENHANCEMENT E49), the level decoded: `1` shows the reflection alone on the paint, `2` also without
/// the proxy box (the plain lookup), `3` / `4` the same as a mirror (mip 0, with / without the box), `5` (NEAR-REFL2) the sphere-map
/// overlay's geometry weights alone; a higher level reads like `3` (odd) or `4` (even).
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub(crate) enum NearDebug {
    #[default]
    Off,
    Refl,
    ReflPlain,
    Sharp,
    SharpPlain,
    Overlay,
}

impl NearDebug {
    fn from_level(level: u8) -> Self {
        match level {
            0 => Self::Off,
            1 => Self::Refl,
            2 => Self::ReflPlain,
            5 => Self::Overlay,
            n if n.is_multiple_of(2) => Self::SharpPlain,
            _ => Self::Sharp,
        }
    }

    /// The lookup without the proxy box (the even levels).
    pub(crate) fn plain(self) -> bool {
        matches!(self, Self::ReflPlain | Self::SharpPlain)
    }
}

/// The snapshot.
#[derive(Debug, Clone, Default)]
pub(crate) struct Flags {
    /// ENHANCEMENT E33 diagnostic `NFS_EDR_PROBE=<path prefix>` (`var(..).ok()`; the occluded-window check asks
    /// `var_os(..).is_some()`, which [`Flags::edr_probe_set`] keeps)
    #[cfg(target_os = "macos")]
    pub edr_probe: Option<String>,
    #[cfg(target_os = "macos")]
    pub edr_probe_set: bool,
    /// TEST GLUE `NFS_GPU_PROFILE` (`prof.rs`): `minimal` = the plain device, anything else but `0` = the per-pass timer
    pub gpu_profile: Option<String>,
    /// diagnostic `NFS_GPU_TIME`: the frame's encode + GPU time logged
    pub gpu_time: bool,
    /// TEST GLUE `NFS_TEST_GPU_ERROR`: one invalid texture at start-up (the uncaptured-error path)
    pub test_gpu_error: bool,
    /// TEST GLUE `NFS_TEST_GPU_LOST=<seconds>` (PORT-DEVIATION D76): the device is destroyed that long after it was made
    pub test_gpu_lost: Option<f32>,
    /// TEST GLUE `NFS_TEST_PI5_LIMITS=1`: the device asked with a Raspberry Pi 5's inter-stage and texture size limits
    pub test_pi5_limits: bool,
    /// TEST GLUE `NFS_TEST_MESH_OOM=<n>[+]` (PORT-DEVIATION D73, ISS36-ARENA-OOM): the `n`-th mesh buffer pair the core makes (an arena
    /// chunk or a dynamic mesh, counted from 1) is asked at a size the device refuses, so wgpu hands back invalid buffers as it does
    /// when video memory is exhausted: on the first try only (the retry succeeds), or with `+` on every try from the `n`-th on
    pub test_mesh_oom: Option<(u32, bool)>,
    /// ENHANCEMENT E37 `NFS_FSR_PASSTHROUGH` (Vulkan): FSR's own SPIR-V through wgpu's passthrough shaders
    pub fsr_passthrough: bool,
    /// ENHANCEMENT ENH-TEMPORAL diagnostic `NFS_TEMPORAL_DEBUG=<view>` (`temporal::Config::from_env`)
    pub temporal_debug: Option<String>,
    /// TEST GLUE `NFS_NEAR_DEBUG=<level>` (ENHANCEMENT E49): the paint shows the reflection alone, 0 = off
    pub near_debug: NearDebug,
    /// ENHANCEMENT E33 diagnostic `NFS_EDR_HEADROOM=<x>`: the display's headroom pretended
    #[cfg(target_os = "macos")]
    pub edr_headroom: Option<f32>,
    /// ENHANCEMENT E21 TEST GLUE `NFS_EYE_DT=<s>`: the eye adaptation's step fixed (stills independent of the frame rate)
    pub eye_dt: Option<f32>,
    /// TEST GLUE `NFS_E9_RECV=<parts>` (ENHANCEMENT E9, E9-RECV A/B and attribution), [`E9Recv`]
    pub e9_recv: E9Recv,
    /// TEST GLUE `NFS_E50_PERF=<parts>` (ENHANCEMENT E50, E50-PERF A/B), [`E50Perf`]
    pub e50_perf: E50Perf,
    /// TEST GLUE `NFS_CPU_FRAME=1` (CPU-FRAME, with `--perf-bench`): the CPU time of the frame's stages and its command counts
    /// logged (`prof::cpu_span`), on from the start
    pub cpu_frame: bool,
    /// TEST GLUE `NFS_E15_SHAPE=wide` (ENHANCEMENT E15, ISS32-ENH-OVERLAP variant B, for comparison stills): the round cone made wider
    /// instead of the oval one; unset = the oval (variant A)
    pub e15_wide: bool,
    /// TEST GLUE `NFS_E15_GAIN=<x>` (ENHANCEMENT E15, ISS32-ENH-OVERLAP): the spots' strength in place of the shape's own, for tuning
    pub e15_gain: Option<f32>,
    /// TEST GLUE `NFS_E15_NEAR=<floor>,<metres>` (ENHANCEMENT E15, ISS32-ENH-OVERLAP): the foreground taper, for tuning
    pub e15_near: Option<(f32, f32)>,
}

/// TEST GLUE `NFS_E50_PERF=<comma-separated parts>` (ENHANCEMENT E50, E50-PERF): each part puts one of E50-PERF's renderer changes
/// back as it was, for A/B timings in one binary: `nosort` the covered boxes in no order, `nolean` no lean receiver variant in a moon
/// frame, `norecv` no receiver-based caster cull in a moon frame (unset = E50-PERF's path); an experiment that changes the picture:
/// `casc<n>` the moon's frame keeps the level's first `n` cascades only (the far ones read as lit, faded out by the last kept one's
/// end). The app's half (the moon's shorter
/// mouth reach, `app/cover.rs` `MOON_OPEN_VIEW`) is put back by the part `nogate`, read there.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub(crate) struct E50Perf {
    pub nosort: bool,
    pub nolean: bool,
    pub norecv: bool,
    /// 0 = the level's cascades
    pub casc: usize,
}

impl E50Perf {
    pub(crate) fn parse(v: &str) -> Self {
        let mut r = Self::default();
        for p in v.split(',').map(str::trim) {
            match p {
                "nosort" => r.nosort = true,
                "nolean" => r.nolean = true,
                "norecv" => r.norecv = true,
                _ => {
                    if let Some(n) = p.strip_prefix("casc").and_then(|n| n.parse().ok()) {
                        r.casc = n;
                    }
                }
            }
        }
        r
    }
}

/// TEST GLUE `NFS_E9_RECV=<comma-separated parts>` (ENHANCEMENT E9, E9-RECV): the sun shadow's receiver (`shader.wgsl` `csm_split` /
/// `csm_tap`) cut or cheapened, emitted as the shader's `E9R_*` constants (`classes::e9_recv_wgsl`; unset = the constants that keep
/// the shader's own path). Attribution cuts (the picture is wrong with them, only the time counts): `norecv` no receiver reads the
/// map, `lit<k>` cascades `k..` read as lit without a tap, `nocover` no covered box, `nocar` E51's cars-only lookup lit, `folskip` /
/// `solidskip` the cut-out entries (`fs_opaque_a2c`, `fs_main`, `fs_layers`) / the opaque ones (`fs_opaque_solid`, `fs_opaque`) read
/// no map. Cheaper variants (a picture change): `one<k>` cascades `k..` one hardware-bilinear compare at the centre instead of the
/// four corners, `c0four` cascade 0 the four corners alone (no 3 x 3 where they disagree), `fol1` the cut-out entries one tap,
/// `noblend` no blend band, `band<n>` the band over the last 1/n of a cascade (8 = the shader's own).
#[derive(Debug, Clone, Copy, PartialEq)]
pub(crate) struct E9Recv {
    pub norecv: bool,
    pub lit_from: u32,
    pub nocover: bool,
    pub nocar: bool,
    pub folskip: bool,
    pub solidskip: bool,
    pub one_from: u32,
    pub c0four: bool,
    pub fol1: bool,
    pub band: u32,
}

impl Default for E9Recv {
    fn default() -> Self {
        Self { norecv: false, lit_from: 9, nocover: false, nocar: false, folskip: false, solidskip: false, one_from: 9, c0four: false, fol1: false, band: 8 }
    }
}

impl E9Recv {
    pub(crate) fn parse(v: &str) -> Self {
        let mut r = Self::default();
        for p in v.split(',').map(str::trim) {
            let num = |pre: &str| p.strip_prefix(pre).and_then(|n| n.parse::<u32>().ok());
            match p {
                "norecv" => r.norecv = true,
                "nocover" => r.nocover = true,
                "nocar" => r.nocar = true,
                "folskip" => r.folskip = true,
                "solidskip" => r.solidskip = true,
                "c0four" => r.c0four = true,
                "fol1" => r.fol1 = true,
                "noblend" => r.band = 0,
                _ => {
                    if let Some(k) = num("lit") {
                        r.lit_from = k;
                    } else if let Some(k) = num("one") {
                        r.one_from = k;
                    } else if let Some(n) = num("band") {
                        r.band = n;
                    }
                }
            }
        }
        r
    }
}

impl Flags {
    fn from_env() -> Self {
        Self {
            #[cfg(target_os = "macos")]
            edr_probe: std::env::var("NFS_EDR_PROBE").ok(),
            #[cfg(target_os = "macos")]
            edr_probe_set: std::env::var_os("NFS_EDR_PROBE").is_some(),
            gpu_profile: std::env::var("NFS_GPU_PROFILE").ok(),
            gpu_time: std::env::var("NFS_GPU_TIME").is_ok(),
            test_gpu_error: std::env::var_os("NFS_TEST_GPU_ERROR").is_some(),
            test_gpu_lost: std::env::var("NFS_TEST_GPU_LOST").ok().and_then(|v| v.trim().parse().ok()).filter(|s: &f32| s.is_finite() && *s >= 0.0),
            test_pi5_limits: std::env::var("NFS_TEST_PI5_LIMITS").is_ok_and(|v| v.trim() == "1"),
            test_mesh_oom: std::env::var("NFS_TEST_MESH_OOM").ok().and_then(|v| {
                let v = v.trim();
                let (n, all) = v.strip_suffix('+').map_or((v, false), |n| (n, true));
                Some((n.trim().parse().ok().filter(|&n| n > 0)?, all))
            }),
            fsr_passthrough: std::env::var_os("NFS_FSR_PASSTHROUGH").is_some(),
            temporal_debug: std::env::var("NFS_TEMPORAL_DEBUG").ok(),
            near_debug: NearDebug::from_level(std::env::var("NFS_NEAR_DEBUG").ok().and_then(|v| v.parse().ok()).unwrap_or(0)),
            #[cfg(target_os = "macos")]
            edr_headroom: std::env::var("NFS_EDR_HEADROOM").ok().and_then(|v| v.parse().ok()),
            eye_dt: std::env::var("NFS_EYE_DT").ok().and_then(|v| v.parse().ok()),
            e9_recv: std::env::var("NFS_E9_RECV").map(|v| E9Recv::parse(&v)).unwrap_or_default(),
            e50_perf: std::env::var("NFS_E50_PERF").map(|v| E50Perf::parse(&v)).unwrap_or_default(),
            cpu_frame: std::env::var("NFS_CPU_FRAME").is_ok_and(|v| matches!(v.trim(), "1" | "2")),
            e15_wide: std::env::var("NFS_E15_SHAPE").is_ok_and(|v| v.trim() == "wide"),
            e15_gain: std::env::var("NFS_E15_GAIN").ok().and_then(|v| v.trim().parse().ok()),
            e15_near: std::env::var("NFS_E15_NEAR").ok().and_then(|v| {
                let (a, b) = v.split_once(',')?;
                Some((a.trim().parse().ok()?, b.trim().parse().ok()?))
            }),
        }
    }
}

static FLAGS: OnceLock<Flags> = OnceLock::new();

/// The process-wide snapshot (taken on the first call).
pub(crate) fn flags() -> &'static Flags {
    FLAGS.get_or_init(|| {
        let f = Flags::from_env();
        // TEST GLUE (CPU-FRAME): the stage timers run from the first frame on
        if f.cpu_frame {
            crate::prof::cpu_set(true);
        }
        f
    })
}
