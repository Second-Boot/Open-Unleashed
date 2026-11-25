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
    /// TEST GLUE `NFS_TL_OLD=1` (ENHANCEMENT E23 / E15, TUNNEL-LIGHTS A/B): the lights' loops of the mesh shader over every light
    /// of the frame, as before the per-item masks (`classes::tunnel_lights_variant`)
    pub tl_old: bool,
    /// TEST GLUE `NFS_TL_MASK=<bits>` (TUNNEL-LIGHTS A/B): which masks are narrowed per item (`gpu/light_mask.rs`): 1 the lamps', 2
    /// the spots'; 3 (unset) both, 0 every item's masks hold every light of the frame
    pub tl_mask: u32,
    /// TEST GLUE `NFS_TL_ATTR=<bits>` (TUNNEL-LIGHTS attribution, `classes::tl_attr`): parts of the lights' loops cut; 0 = none
    pub tl_attr: u32,
    /// TEST GLUE `NFS_TL_STATS=1` (TUNNEL-LIGHTS): the receivers' mean mask sizes logged (`gpu/light_mask.rs`)
    pub tl_stats: bool,
    /// TEST GLUE `NFS_TL_VAR=0` (TUNNEL-LIGHTS A/B): no per-item shader variants by the lights' masks (`gpu/fill.rs` `ItemVariant`)
    pub tl_var: bool,
    /// TEST GLUE `NFS_TL_ENV=1` (TUNNEL-LIGHTS diagnosis): the masks narrowed in the environment faces' passes too (unset: every
    /// light there; narrowed, the car's coat differed from the full lights' by up to 20 / 255 in one frame of monaco1's sequence)
    pub tl_env: bool,
    /// TEST GLUE `NFS_ML_ATTR=<bits>` (ENHANCEMENT E23 / E15 / E47, MONACO-LAMPS attribution and diagnosis, `classes::ml_attr`):
    /// parts of the lights' work cut or kept but never run, the shadow maps' draws skipped, or the per-pixel light-count view; 0 = none
    pub ml_attr: u32,
    /// TEST GLUE `NFS_E13_PART=<parts>` (ENHANCEMENT E13, E13-RESOLVE A/B and attribution), [`E13Part`]
    pub e13_part: E13Part,
    /// TEST GLUE `NFS_E36_PART=<parts>` (ENHANCEMENT E36, E36-FOLD A/B and attribution), [`E36Part`]
    pub e36_part: E36Part,
    /// TEST GLUE `NFS_E9_RECV=<parts>` (ENHANCEMENT E9, E9-RECV A/B and attribution), [`E9Recv`]
    pub e9_recv: E9Recv,
    /// TEST GLUE `NFS_E9_RECV_STATS=1` (ENHANCEMENT E9, E9-RECV): the casters per cascade pass logged every 60 frames
    pub e9_recv_stats: bool,
}

/// TEST GLUE `NFS_E9_RECV=<comma-separated parts>` (ENHANCEMENT E9, E9-RECV): the sun shadow's receiver (`shader.wgsl` `csm_split` /
/// `csm_tap`) cut or cheapened, emitted as the shader's `E9R_*` constants (`classes::e9_recv_wgsl`; unset = the constants that keep
/// the shader's own path). Attribution cuts (the picture is wrong with them, only the time counts): `norecv` no receiver reads the
/// map, `lit<k>` cascades `k..` read as lit without a tap, `nocover` no covered box, `nocar` E51's cars-only lookup lit, `folskip` /
/// `solidskip` the cut-out entries (`fs_opaque_a2c`, `fs_main`, `fs_layers`) / the opaque ones (`fs_opaque_solid`, `fs_opaque`) read
/// no map. Cheaper variants (a picture change): `one<k>` cascades `k..` one hardware-bilinear compare at the centre instead of the
/// four corners, `c0four` cascade 0 the four corners alone (no 3 x 3 where they disagree), `fol1` the cut-out entries one tap,
/// `noblend` no blend band, `band<n>` the band over the last 1/n of a cascade (8 = the shader's own). CPU side: `oldcpu` the shadow
/// passes as before E9-RECV (every caster the cascade's box reaches, one draw per caster with its own buffer slices bound), for
/// attribution: the default since E9-RECV culls the casters to the cascade's readers (`gpu/csm/recv.rs`) and draws them with an
/// arena's buffers bound once and consecutive casters of one mesh in one instanced draw (`shadowmap.rs`), the same picture.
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
    pub oldcpu: bool,
}

impl Default for E9Recv {
    fn default() -> Self {
        Self { norecv: false, lit_from: 9, nocover: false, nocar: false, folskip: false, solidskip: false, one_from: 9, c0four: false, fol1: false, band: 8, oldcpu: false }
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
                "oldcpu" => r.oldcpu = true,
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

/// TEST GLUE `NFS_E36_PART=<comma-separated parts>` (ENHANCEMENT E36, E36-FOLD): `old` = the path before E36-FOLD (the second depth
/// conversion run for the haze and read by it, the composite's depth read at every pixel); `conv` = the new path with the second
/// conversion still run and read by the haze; `noskip` = the new path with the composite's depth read at every pixel (no skip of the
/// pixels whose four march texels are all black); the attribution's cuts (the picture is wrong with them, only the time counts):
/// `nomarch` the march pass only clears its image, `nocomp` the composite pass is recorded without its draw (its load / store kept),
/// `nopass` no composite pass at all.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub(crate) struct E36Part {
    pub old: bool,
    pub conv: bool,
    pub noskip: bool,
    pub nomarch: bool,
    pub nocomp: bool,
    pub nopass: bool,
}

impl E36Part {
    fn parse(v: &str) -> Self {
        let has = |t: &str| v.split(',').any(|p| p.trim() == t);
        Self { old: has("old"), conv: has("conv"), noskip: has("noskip"), nomarch: has("nomarch"), nocomp: has("nocomp"), nopass: has("nopass") }
    }
}

/// TEST GLUE `NFS_E13_PART=<comma-separated parts>` (ENHANCEMENT E13, E13-RESOLVE): `old` = the unfolded path (the light
/// shafts' composite always in a pass of its own, the second depth conversion also where nothing read it, the rays' taps on the
/// multisampled depth); `nomask` = the new path with the taps on the depth instead of the sky mask; the attribution's cuts (the
/// picture is wrong with them, only the time counts): `norays` the rays pass only clears its image, `nocomp` the composite pass is
/// recorded without its draw (its load / store / resolve kept), `nopass` no composite pass at all, `noconv` with `old`: the
/// unread second depth conversion skipped.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub(crate) struct E13Part {
    pub old: bool,
    pub nomask: bool,
    pub norays: bool,
    pub nocomp: bool,
    pub nopass: bool,
    pub noconv: bool,
}

impl E13Part {
    fn parse(v: &str) -> Self {
        let has = |t: &str| v.split(',').any(|p| p.trim() == t);
        Self { old: has("old"), nomask: has("nomask"), norays: has("norays"), nocomp: has("nocomp"), nopass: has("nopass"), noconv: has("noconv") }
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
            fsr_passthrough: std::env::var_os("NFS_FSR_PASSTHROUGH").is_some(),
            temporal_debug: std::env::var("NFS_TEMPORAL_DEBUG").ok(),
            near_debug: NearDebug::from_level(std::env::var("NFS_NEAR_DEBUG").ok().and_then(|v| v.parse().ok()).unwrap_or(0)),
            #[cfg(target_os = "macos")]
            edr_headroom: std::env::var("NFS_EDR_HEADROOM").ok().and_then(|v| v.parse().ok()),
            eye_dt: std::env::var("NFS_EYE_DT").ok().and_then(|v| v.parse().ok()),
            refl_depth: !std::env::var("NFS_REFL_DEPTH").is_ok_and(|v| v.trim() == "0"),
            tl_old: std::env::var("NFS_TL_OLD").is_ok_and(|v| v.trim() == "1"),
            tl_mask: std::env::var("NFS_TL_MASK").ok().and_then(|v| v.trim().parse().ok()).unwrap_or(3),
            tl_attr: std::env::var("NFS_TL_ATTR").ok().and_then(|v| v.trim().parse().ok()).unwrap_or(0),
            tl_stats: std::env::var("NFS_TL_STATS").is_ok_and(|v| v.trim() == "1"),
            tl_var: !std::env::var("NFS_TL_VAR").is_ok_and(|v| v.trim() == "0"),
            tl_env: std::env::var("NFS_TL_ENV").is_ok_and(|v| v.trim() == "1"),
            ml_attr: std::env::var("NFS_ML_ATTR").ok().and_then(|v| v.trim().parse().ok()).unwrap_or(0),
            e13_part: std::env::var("NFS_E13_PART").map(|v| E13Part::parse(&v)).unwrap_or_default(),
            e36_part: std::env::var("NFS_E36_PART").map(|v| E36Part::parse(&v)).unwrap_or_default(),
            e9_recv: std::env::var("NFS_E9_RECV").map(|v| E9Recv::parse(&v)).unwrap_or_default(),
            e9_recv_stats: std::env::var("NFS_E9_RECV_STATS").is_ok_and(|v| v.trim() == "1"),
        }
    }
}

static FLAGS: OnceLock<Flags> = OnceLock::new();

/// The process-wide snapshot (taken on the first call).
pub(crate) fn flags() -> &'static Flags {
    FLAGS.get_or_init(Flags::from_env)
}
