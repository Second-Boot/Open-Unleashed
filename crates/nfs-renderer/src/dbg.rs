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
    /// ENHANCEMENT E23 (E23-LOWRES) at level 2, [`LampLow`]; TEST GLUE `NFS_E23_LOWRES=0` = off (the lamps' loop everywhere)
    pub lamp_low: LampLow,
    /// TEST GLUE `NFS_E13_PART=<parts>` (ENHANCEMENT E13, E13-RESOLVE A/B and attribution), [`E13Part`]
    pub e13_part: E13Part,
    /// TEST GLUE `NFS_E36_PART=<parts>` (ENHANCEMENT E36, E36-FOLD A/B and attribution), [`E36Part`]
    pub e36_part: E36Part,
    /// TEST GLUE `NFS_IGC=<parts>` (IGPU-CHEAP A/B: the paths before it), [`IgcPart`]
    pub igc: IgcPart,
    /// TEST GLUE `NFS_E9_RECV=<parts>` (ENHANCEMENT E9, E9-RECV A/B and attribution), [`E9Recv`]
    pub e9_recv: E9Recv,
    /// TEST GLUE `NFS_E9_RECV_STATS=1` (ENHANCEMENT E9, E9-RECV): the casters per cascade pass logged every 60 frames
    pub e9_recv_stats: bool,
    /// TEST GLUE `NFS_E9_LITE=<size>:<end>,<end>...[:min<r>]` (ENHANCEMENT E9, E9-LITE candidates): level 3's map size, cascade
    /// ends (m of view depth) and the least caster radius (m) of the cascades past the first (cars always cast), [`E9Lite`]
    pub e9_lite: Option<E9Lite>,
    /// TEST GLUE `NFS_CPU_FRAME=1` (CPU-FRAME, with `--perf-bench`): the CPU time of the frame's stages and its command counts
    /// logged (`prof::cpu_span`), on from the start
    pub cpu_frame: bool,
    /// TEST GLUE `NFS_SHADOW_ORDER=items` (CPU-FRAME A/B): the shadow passes draw their casters in the items' order, as before the
    /// grouping by state (`Core::draw_shadow_casters`)
    pub shadow_items_order: bool,
    /// TEST GLUE `NFS_PAR_FINISH=1` (CPU-FRAME A/B): the finisher threads (`gpu::Finisher`); off by default, every command buffer
    /// is finished on the thread that recorded it (`gpu::FrameCmds::hand_off`): on the 8-vCPU Windows VM they made the frame
    /// 1.5-4 ms slower on Vulkan and DX12 (RE/notes/cpu-frame.md)
    pub par_finish_on: bool,
    /// ENHANCEMENT E9 (E9-FOLVAR): the lean receiver variant, on by default; TEST GLUE `NFS_E9_FOLVAR=<parts>` (`0` the path before it,
    /// and the attribution), [`E9FolVar`]
    pub e9_folvar: E9FolVar,
    /// TEST GLUE `NFS_E8_CUT=<parts>` (ENHANCEMENT E8 / E49, E8-FACE attribution), the renderer's parts, [`E8Cut`]
    pub e8_cut: E8Cut,
}

/// TEST GLUE `NFS_E9_FOLVAR=<comma-separated parts>` (ENHANCEMENT E9, E9-FOLVAR): a smaller mesh shader for the foliage / cut-out
/// items. Attribution cuts (`c<part>`, the picture is wrong where the part would act, only the time counts): the part's code
/// compiled out of the cut-out entries (`fs_opaque_a2c`, `fs_main`, `fs_layers`) by a text patch (`classes::folvar_attr_variant`;
/// unset = the shader text as it is): `cnolayer` the layer light's per-pixel block (E9's car receiver, E16's probe), `cnocover` the
/// covered boxes (every `cover_at`), `cnoband` the cascades' blend band (the second lookup), `cnocarsh` E51's cars-only lookup,
/// `cnocontact` E43's contact shadow, `cnoblob` the car blob's give-way to E9, `cnodecal` ENH-DBLSH's decal fade, `cnofogsun` E19's
/// sun glow in the fog; `call` = all of them. Bits in [`E9FolVar::cut`] ([`crate::classes::folvar`]).
/// The lean variant (the default since E9-FOLVAR, picture-identical by construction; `0` as the first part = off, the path before
/// it; `var` = on, as unset): an item whose uniform and bounds keep the cut parts from running
/// draws with a set compiled without them (`fill::ItemVariant::LEAN`, `gpu/folvar.rs`): the lean cuts of [`crate::classes::lean`]
/// plus E43's contact part and E51's cars-only part; `keeplayer` / `keepcover` / `keepband` / `keepcontact` / `keepcarsh` keep
/// that part in the lean sets (and drop its test on the CPU), `cutonly` gives the variant only to the items drawn by the cut-out
/// entries, `stats` logs the lean items and why the others are not, every 120 main-view frames.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub(crate) struct E9FolVar {
    pub cut: u32,
    /// the lean cuts the lean sets have ([`crate::classes::lean`]; 0 = no lean variant)
    pub lean: u32,
    /// the parts ([`crate::classes::feat`]) the lean sets leave out
    pub drop: u32,
    pub cut_only: bool,
    pub stats: bool,
}

impl E9FolVar {
    pub(crate) fn parse(v: &str) -> Self {
        use crate::classes::{feat, folvar as f, lean};
        let mut r = Self::DEFAULT;
        let (mut keep_lean, mut keep_feat) = (0, 0);
        for p in v.split(',').map(str::trim) {
            r.cut |= match p {
                "0" => {
                    (r.lean, r.drop) = (0, 0);
                    0
                }
                "var" => {
                    r.lean = lean::ALL;
                    r.drop = feat::CONTACT | feat::CARSH;
                    0
                }
                "keeplayer" | "keepcover" | "keepband" | "keepcontact" | "keepcarsh" | "cutonly" | "stats" => {
                    match p {
                        "keeplayer" => keep_lean |= lean::LEANL,
                        "keepcover" => keep_lean |= lean::LEANC,
                        "keepband" => keep_lean |= lean::LEANB,
                        "keepcontact" => keep_feat |= feat::CONTACT,
                        "keepcarsh" => keep_feat |= feat::CARSH,
                        "cutonly" => r.cut_only = true,
                        _ => r.stats = true,
                    }
                    0
                }
                "cnolayer" => f::LAYER,
                "cnocover" => f::COVER,
                "cnoband" => f::BAND,
                "cnocarsh" => f::CARSH,
                "cnocontact" => f::CONTACT,
                "cnoblob" => f::BLOB,
                "cnodecal" => f::DECAL,
                "cnofogsun" => f::FOGSUN,
                "call" => f::ALL,
                "" => 0,
                _ => {
                    tracing::warn!(part = p, "NFS_E9_FOLVAR: unknown part");
                    0
                }
            };
        }
        r.lean &= !keep_lean;
        r.drop &= !keep_feat;
        r
    }

    /// Unset: the lean variant on (every lean cut, E43's and E51's parts left out), no attribution cut.
    pub(crate) const DEFAULT: Self = Self { cut: 0, lean: crate::classes::lean::ALL, drop: crate::classes::feat::CONTACT | crate::classes::feat::CARSH, cut_only: false, stats: false };

    /// Whether the lean variant is on.
    pub(crate) fn var_on(&self) -> bool {
        self.lean != 0 || self.drop != 0
    }
}

/// TEST GLUE `NFS_E8_CUT=<comma-separated parts>` (ENHANCEMENT E8 / E49, E8-FACE), the renderer's parts (the app reads the others of
/// the same variable, `app/reflections.rs`); attribution cuts, the picture is wrong with them, only the time counts: `noprefilter` the
/// coat's mips of the faces drawn are not filtered again, `noprobe` E16's projection of the cube is not run, `nodist` no REFL-DEPTH
/// distances written, `nomask` no E49 geometry mask written, `nonear` the main view reads the cube without E49's lookup (the
/// near-frame globals off: the plain cube as with E49 off), `stats` the faces' draws counted in the log every 120 faces. Variants
/// (the shader's `E8F_*` constants, `classes::e8_face_wgsl`): `nohitcache` the path before E8-FACE (the player's coat runs REFL-DEPTH's
/// hit search again where the sphere-map overlay already ran it for the same point and ray; the default reuses it, `shader.wgsl`
/// `near_hit_cached`: the same inputs, the same result, the picture byte-identical); `overnohit` the
/// overlay's lookup without the REFL-DEPTH hit (the box-projected / plain one); `pfevery2` the coat's mips filtered only every other
/// frame (the faces drawn meanwhile wait one frame for theirs); `steps<n>` REFL-DEPTH's fixed-point iteration `n` steps (the shader's
/// own: 3). E8-FUSE: `nofuse` the faces' passes as before E8-FUSE (the geometry mask, the distances and the copies of a face as separate
/// passes, the coat's mips one pass per layer set and face, E16's probe before the mips; the default fuses them, the same picture;
/// one part alone: `nfresolve` the face's end, `nfpair` the mips as before, `nfcs` the mips as render passes with both layer sets per
/// pass (`coat.rs` `record_sets`) in place of the default's one compute pass (`record_sets_cs`), `nfprobe` the probe's order);
/// `facestat<k>` (attribution of
/// the downward face's readers, a picture change) paints the clear coat by the face its lookup reads: `1` the player's coat by the
/// face it finally reads, `2` the player's coat by the face of its reflected ray, `3` the player's coat magenta where any face read
/// of its lookup (the ray's, the REFL-DEPTH steps', the last) is the downward one and green elsewhere, `4` the other cars' coats by
/// the face they read (`classes::E8F_FACESTAT`, colours in `shader.wgsl` `e8f_face_colour`).
/// Unset = the default path (with the hit reused).
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub(crate) struct E8Cut {
    pub noprefilter: bool,
    pub noprobe: bool,
    pub nodist: bool,
    pub nomask: bool,
    pub nonear: bool,
    pub stats: bool,
    pub nohitcache: bool,
    pub overnohit: bool,
    pub pfevery2: bool,
    pub steps: Option<u32>,
    pub nf_resolve: bool,
    pub nf_pair: bool,
    pub nf_probe: bool,
    pub nf_cs: bool,
    pub facestat: u32,
}

impl E8Cut {
    pub(crate) fn parse(v: &str) -> Self {
        let has = |t: &str| v.split(',').any(|p| p.trim() == t);
        Self { noprefilter: has("noprefilter"), noprobe: has("noprobe"), nodist: has("nodist"), nomask: has("nomask"), nonear: has("nonear"), stats: has("stats"), nohitcache: has("nohitcache"), overnohit: has("overnohit"), pfevery2: has("pfevery2"), steps: v.split(',').find_map(|p| p.trim().strip_prefix("steps").and_then(|n| n.parse::<u32>().ok())).map(|n| n.min(8)), nf_resolve: has("nofuse") || has("nfresolve"), nf_pair: has("nofuse") || has("nfpair"), nf_probe: has("nofuse") || has("nfprobe"), nf_cs: has("nofuse") || has("nfpair") || has("nfcs"), facestat: v.split(',').find_map(|p| p.trim().strip_prefix("facestat").and_then(|n| n.parse::<u32>().ok())).map_or(0, |n| n.min(4)) }
    }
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

/// TEST GLUE `NFS_E9_LITE` (E9-LITE): a candidate for E9's level 3 (`gpu/csm/mode.rs` `LEVEL_LITE`).
#[derive(Debug, Clone, Copy, PartialEq)]
pub(crate) struct E9Lite {
    pub size: u32,
    pub ends: &'static [f32],
    pub min_radius: f32,
}

impl E9Lite {
    fn parse(v: &str) -> Option<Self> {
        let mut it = v.split(':').map(str::trim);
        let size = it.next()?.parse::<u32>().ok().filter(|s| (64..=4096).contains(s))?;
        let ends: Vec<f32> = it.next()?.split(',').filter_map(|e| e.trim().parse().ok()).collect();
        if ends.is_empty() || ends.len() > 4 {
            return None;
        }
        let min_radius = it.next().and_then(|m| m.strip_prefix("min")).and_then(|m| m.parse().ok()).unwrap_or(0.0);
        Some(Self { size, ends: Vec::leak(ends), min_radius })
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

/// TEST GLUE `NFS_IGC=<parts>` (IGPU-CHEAP, the A/B of its changes; unset = the new paths): `smask` = the light shafts' mask of a
/// multisampled depth made by the shader from the depth's samples (E13-RESOLVE's pass) on a weak GPU too, `zmask` = by the depth
/// test on any GPU,
/// `half` = the shafts' rays at half size on a weak GPU too (`shafts::rays_div`), `quarter` = at quarter size from the weak GPU's
/// size on any GPU (`zmask,quarter`: the weak GPU's path, to see its picture on another machine).
#[derive(Clone, Copy, Debug, Default)]
pub(crate) struct IgcPart {
    pub smask: bool,
    pub zmask: bool,
    pub half: bool,
    pub quarter: bool,
}

impl IgcPart {
    fn parse(v: &str) -> Self {
        let has = |t: &str| v.split(',').any(|p| p.trim() == t);
        Self { smask: has("smask"), zmask: has("zmask"), half: has("half"), quarter: has("quarter") }
    }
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
            lamp_low: std::env::var("NFS_E23_LOWRES").map(|v| LampLow::parse(&v)).unwrap_or(LampLow::DEFAULT),
            e13_part: std::env::var("NFS_E13_PART").map(|v| E13Part::parse(&v)).unwrap_or_default(),
            e36_part: std::env::var("NFS_E36_PART").map(|v| E36Part::parse(&v)).unwrap_or_default(),
            igc: std::env::var("NFS_IGC").map(|v| IgcPart::parse(&v)).unwrap_or_default(),
            e9_recv: std::env::var("NFS_E9_RECV").map(|v| E9Recv::parse(&v)).unwrap_or_default(),
            e9_recv_stats: std::env::var("NFS_E9_RECV_STATS").is_ok_and(|v| v.trim() == "1"),
            e9_lite: std::env::var("NFS_E9_LITE").ok().and_then(|v| E9Lite::parse(&v)),
            cpu_frame: std::env::var("NFS_CPU_FRAME").is_ok_and(|v| matches!(v.trim(), "1" | "2")),
            shadow_items_order: std::env::var("NFS_SHADOW_ORDER").is_ok_and(|v| v.trim() == "items"),
            par_finish_on: std::env::var("NFS_PAR_FINISH").is_ok_and(|v| v.trim() == "1"),
            e9_folvar: std::env::var("NFS_E9_FOLVAR").map(|v| E9FolVar::parse(&v)).unwrap_or(E9FolVar::DEFAULT),
            e8_cut: std::env::var("NFS_E8_CUT").map(|v| E8Cut::parse(&v)).unwrap_or_default(),
        }
    }
}

/// ENHANCEMENT E23 (E23-LOWRES, at level 2): the lamps' light of the opaque track items at quarter size, read with one bilinear sample
/// (`gpu/lamp_low.rs`), in a frame whose gate is open (the lamps' share of the view, with hysteresis). TEST GLUE `NFS_E23_LOWRES=0[,..]`
/// off (the loop everywhere), `1[,<parts>]` on (the default) with parts: `nogate` the gate always open (every frame with lamps),
/// `on<pct>` / `off<pct>` the gate's thresholds (the lamps' estimated share of the view in per cent), `div<n>` another divisor (2
/// half), `gatelog` the gate's measure logged every 60 frames
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct LampLow {
    /// 0 = off
    pub div: u32,
    pub no_gate: bool,
    pub on_pct: Option<u32>,
    pub off_pct: Option<u32>,
    pub gate_log: bool,
}

impl LampLow {
    /// unset: on, quarter size, the gate as measured
    pub(crate) const DEFAULT: Self = Self { div: 4, no_gate: false, on_pct: None, off_pct: None, gate_log: false };

    pub(crate) fn parse(v: &str) -> Self {
        let mut l = Self::DEFAULT;
        for (i, p) in v.split(',').map(str::trim).enumerate() {
            match p {
                _ if i == 0 => l.div = if p == "1" { 4 } else { 0 },
                "nogate" => l.no_gate = true,
                "gatelog" => l.gate_log = true,
                _ if p.starts_with("div") => l.div = p[3..].parse().ok().filter(|d| [2, 3, 4].contains(d)).unwrap_or(l.div),
                _ if p.starts_with("on") => l.on_pct = p[2..].parse().ok(),
                _ if p.starts_with("off") => l.off_pct = p[3..].parse().ok(),
                _ => tracing::warn!(part = p, "NFS_E23_LOWRES: unknown part"),
            }
        }
        l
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
