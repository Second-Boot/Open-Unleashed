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

/// TEST GLUE `NFS_E14_PART=<part>` (ENHANCEMENT E14, E14-PERF): which parts of the corner shading run, to time them one at a
/// time (`split`: the pass split and the depth conversion alone, no occlusion work; `ao`: also the occlusion pass; `blur`: also
/// its two blur steps; none of the three applies anything) and the A/B of the apply's forms: unset / `fold` = E14's path since
/// E14-PERF (the multiply drawn as the first draw of the split pass's blended half, the same picture as `pass`); `foldz`: the
/// same, its draw kept by the depth test to the samples nearer than the fade's end (up to 1 LSB at the fade's end); `pass`: the
/// multiply in a pass of its own, as before E14-PERF (kept for the A/B until decided).
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub(crate) enum AoPart {
    #[default]
    Full,
    Split,
    Ao,
    Blur,
    Fold,
    FoldZ,
    Pass,
}

impl AoPart {
    fn parse(v: Option<&str>) -> Self {
        match v {
            Some("split") => Self::Split,
            Some("ao") => Self::Ao,
            Some("blur") => Self::Blur,
            Some("fold") => Self::Fold,
            Some("foldz") => Self::FoldZ,
            Some("pass") => Self::Pass,
            _ => Self::Full,
        }
    }

    /// The multiply drawn inside the blended half's pass (E14-PERF: the default; `pass` = the pass of its own, as before).
    pub(crate) fn folded(self) -> bool {
        matches!(self, Self::Full | Self::Fold | Self::FoldZ)
    }

    /// The folded multiply's draw bounded by the depth test to the samples nearer than the fade's end (E14-PERF candidate).
    pub(crate) fn bounded(self) -> bool {
        self == Self::FoldZ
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
    /// TEST GLUE `NFS_REFL_DEPTH=0` (ENHANCEMENT E49): off = the plain lookup of the player's coat (each face read from the cube
    /// centre's direction, no distance layers), for A/B stills; unset or anything else = E49's depth-reprojected lookup (each face of
    /// the player's own layers keeps its distances, `gpu/refl.rs` `refl_dist`, layers [`crate::classes::NEAR_DIST_LAYER`]..; the
    /// coat finds the reflected hit in them, `shader.wgsl` `near_hit`)
    pub refl_depth: bool,
    /// ENHANCEMENT E14 TEST GLUE `NFS_E14_PART=<part>` ([`AoPart`])
    pub ao_part: AoPart,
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
            fsr_passthrough: std::env::var_os("NFS_FSR_PASSTHROUGH").is_some(),
            temporal_debug: std::env::var("NFS_TEMPORAL_DEBUG").ok(),
            near_debug: NearDebug::from_level(std::env::var("NFS_NEAR_DEBUG").ok().and_then(|v| v.parse().ok()).unwrap_or(0)),
            #[cfg(target_os = "macos")]
            edr_headroom: std::env::var("NFS_EDR_HEADROOM").ok().and_then(|v| v.parse().ok()),
            eye_dt: std::env::var("NFS_EYE_DT").ok().and_then(|v| v.parse().ok()),
            refl_depth: !std::env::var("NFS_REFL_DEPTH").is_ok_and(|v| v.trim() == "0"),
            ao_part: AoPart::parse(std::env::var("NFS_E14_PART").ok().as_deref()),
        }
    }
}

static FLAGS: OnceLock<Flags> = OnceLock::new();

/// The process-wide snapshot (taken on the first call).
pub(crate) fn flags() -> &'static Flags {
    FLAGS.get_or_init(Flags::from_env)
}
