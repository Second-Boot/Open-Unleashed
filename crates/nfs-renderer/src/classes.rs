//! The per-object class numbers the Rust side writes into [`crate::gpu::ObjectUniform`] and `shader.wgsl` tests.
//! One list, [`WGSL`], feeds both sides: the Rust code uses the constants below, and the mesh shader's source is
//! [`WGSL`] emitted as WGSL `const`s ([`wgsl_consts`]) in front of `shader.wgsl` (`gpu/init.rs`), so a number cannot drift
//! between the two. The values are the ones the code always used; the shader keeps its half-way thresholds (`> C - 0.5`,
//! `< C + 0.5`), only spelled with the names.
//!
//! Every class here is ENHANCEMENT data: with [`crate::Enhancements::ORIGINAL`] the fields that carry them are 0 or are not
//! read (`gpu/fill.rs`, `original_objects_are_masters`).

/// `ObjectUniform::refl.x` — ENHANCEMENT E8: the material's own reflection class ([`crate::Reflect::class`]): none.
pub(crate) const REFL_NONE: f32 = 0.0;
/// ENHANCEMENT E8: a car's body paint (`CarExtEnv`), the clear coat.
pub(crate) const REFL_PAINT: f32 = crate::Reflect::PAINT as f32;
/// ENHANCEMENT E8: a car's glass (`CarWindow`).
pub(crate) const REFL_GLASS: f32 = crate::Reflect::GLASS as f32;
/// ENHANCEMENT E17: a horizontal water item while the switch and the sky are there.
pub(crate) const REFL_WATER: f32 = 3.0;
/// ENHANCEMENT E26: a wet road part (`refl.w` its wetness).
pub(crate) const REFL_WET_ROAD: f32 = 4.0;
/// ENHANCEMENT E26: a skid strip on a wet road part.
pub(crate) const REFL_SKID: f32 = 5.0;

/// `ObjectUniform::lit_d.w` (ENHANCEMENT E9) and `soft.z` (ENHANCEMENT E15 / E23): what the item does with the sun's
/// shadow / the spots — none.
pub(crate) const RECV_NONE: f32 = 0.0;
/// a car: its direct term takes the shadow / the spots
pub(crate) const RECV_CAR: f32 = 1.0;
/// a track item (or a front-end room piece): its baked colour does
pub(crate) const RECV_TRACK: f32 = 2.0;
/// `lit_d.w` only, ENHANCEMENT ENH-DBLSH: a track `sh80` decal under a caster (the shader fades it out with the shadow)
pub(crate) const RECV_DECAL: f32 = 3.0;
/// ENHANCEMENT E9 (GATE-REL): added to `lit_d.w`'s [`RECV_TRACK`] for a drivable-ground item (it receives and does not cast): the
/// relative gate takes the ground's own lit level there. The class tests compare with half steps, so the mark leaves them alone.
pub(crate) const RECV_GROUND_MARK: f32 = 0.25;
/// ENHANCEMENT E9 (GATE-REL): the least lit level the relative gate divides by.
pub(crate) const MIN_BAKE_LIT: f32 = 0.05;

/// `ObjectUniform::soft.w` — ENHANCEMENT ENH-TEMPORAL: the item's role for the masks: an opaque-like item.
pub(crate) const ROLE_OPAQUE: f32 = 0.0;
/// a translucent effect (reactive coverage)
pub(crate) const ROLE_EFFECT: f32 = 1.0;
/// a sky layer (writes the vector, no mask)
pub(crate) const ROLE_SKY: f32 = 2.0;

/// `ObjectUniform::soft.y` — ENHANCEMENT E12: how a soft sprite fades: its alpha only.
pub(crate) const SOFT_FADE_ALPHA: f32 = 0.0;
/// its colour toward black (the shader's branch; no item sets it today)
pub(crate) const SOFT_FADE_BLACK: f32 = 1.0;
/// its colour toward white: the multiplying pair (blend pair 3)
pub(crate) const SOFT_FADE_WHITE: f32 = 2.0;

/// `ObjectUniform::hdr.z` — ENHANCEMENT E18: a lit particle by its centre ([`crate::PARTICLE_LIT`]).
pub(crate) const PART_LIT: f32 = crate::PARTICLE_LIT as f32;
/// a lit particle per fragment ([`crate::PARTICLE_LIT_WORLD`]).
pub(crate) const PART_LIT_WORLD: f32 = crate::PARTICLE_LIT_WORLD as f32;

/// `Csm::misc.y` — ENHANCEMENT E9 (SHADOW-REFACTOR): the frame's shadow mode (`gpu/csm/mode.rs` `ShadowMode`): the race's sun (the
/// sky's, a sunless track's data sun, E51's cars-only frame). 0, so a zeroed uniform reads as no special mode.
pub(crate) const SHADOW_SUN: f32 = 0.0;
// 1.0 was E25's overcast light (removed 2026-11-16, SHADOW-OVERCAST); the other values keep theirs
/// ENHANCEMENT E50: the moon (its soft disc, the turned-round gate, the cars' cold term)
pub(crate) const SHADOW_MOON: f32 = 2.0;
/// ENHANCEMENT ENH-FE3D: a front-end car's focus shadow (the jittered disc, no "baked dark" gate, the `FESH` blob's own fade)
pub(crate) const SHADOW_FOCUS: f32 = 3.0;

/// SHADOW-REFACTOR: numbers both sides use (not classes, but the same reason to have them once). ENHANCEMENT E9 / E51: a cascade's
/// view-depth range blends into the next one's over its last eighth (`shader.wgsl` `csm_split`, `gpu/carsun.rs` per car).
pub(crate) const CASCADE_BLEND: f32 = 0.125;
pub(crate) const CASCADE_BLEND_START: f32 = 0.875;
/// ENHANCEMENT E23 / E47: a street lamp's downward cone, `smoothstep(start, end, l.y)` of the direction to the lamp (`shader.wgsl`
/// `lamp_light`, `gpu/lamps.rs` `lamp_score`).
pub(crate) const LAMP_CONE_START: f32 = 0.1;
pub(crate) const LAMP_CONE_END: f32 = 0.55;

/// `GlobalsUniform::near.x` — ENHANCEMENT E49: what the player's sphere-map overlay's sky parts show (`Scene::near_sky`, 0 = the
/// near lookup off): the original's painted sky (NEAR-REFL2: only the geometry parts are live; the shader's other arm, not emitted).
pub(crate) const NEAR_SKY_ORIGINAL: f32 = 1.0;
/// NEAR-REFL3, a night track: the live sky, its strength scaled by its brightness
pub(crate) const NEAR_SKY_NIGHT: f32 = 2.0;
/// NEAR-REFL4, a day / dusk track: the live sky's hue at the painted texel's strength and luminance
pub(crate) const NEAR_SKY_HUE: f32 = 3.0;
/// `near.w` — TEST GLUE (`NFS_NEAR_DEBUG`): the paint shows the reflection alone (this level and [`NEAR_DEBUG_SHARP`]), read at
/// mip 0 (from [`NEAR_DEBUG_SHARP`] on), the overlay's weights as a colour (from [`NEAR_DEBUG_OVERLAY`] on)
pub(crate) const NEAR_DEBUG_REFL: f32 = 1.0;
pub(crate) const NEAR_DEBUG_SHARP: f32 = 2.0;
pub(crate) const NEAR_DEBUG_OVERLAY: f32 = 3.0;

/// ENHANCEMENT E49: the player's own six faces (the near cars drawn in) follow E8's six in the cube's layers.
pub(crate) const NEAR_OWN_LAYER: u32 = 6;
/// ENHANCEMENT E49 (REFL-DEPTH): the player's six faces' distances (`.r` = the view depth along
/// the face's axis in metres, 0 = nothing drawn: the sky) follow the player's faces, layers 12..17 of an eighteen-layer cube.
pub(crate) const NEAR_DIST_LAYER: u32 = 12;

/// ENHANCEMENT E23 / E47: the street lamps' shadow slots, one depth layer each (`gpu/lamps.rs`, `Lamps::smat` / `sinfo`).
pub(crate) const LAMP_SHADOW_SLOTS: usize = 4;

/// Every class constant by its WGSL name (the same as the Rust name).
pub(crate) const WGSL: &[(&str, f32)] = &[
    ("REFL_NONE", REFL_NONE),
    ("REFL_PAINT", REFL_PAINT),
    ("REFL_GLASS", REFL_GLASS),
    ("REFL_WATER", REFL_WATER),
    ("REFL_WET_ROAD", REFL_WET_ROAD),
    ("REFL_SKID", REFL_SKID),
    ("RECV_NONE", RECV_NONE),
    ("RECV_CAR", RECV_CAR),
    ("RECV_TRACK", RECV_TRACK),
    ("RECV_DECAL", RECV_DECAL),
    ("RECV_GROUND_MARK", RECV_GROUND_MARK),
    ("MIN_BAKE_LIT", MIN_BAKE_LIT),
    ("ROLE_OPAQUE", ROLE_OPAQUE),
    ("ROLE_EFFECT", ROLE_EFFECT),
    ("ROLE_SKY", ROLE_SKY),
    ("SOFT_FADE_ALPHA", SOFT_FADE_ALPHA),
    ("SOFT_FADE_BLACK", SOFT_FADE_BLACK),
    ("SOFT_FADE_WHITE", SOFT_FADE_WHITE),
    ("PART_LIT", PART_LIT),
    ("PART_LIT_WORLD", PART_LIT_WORLD),
    ("SHADOW_SUN", SHADOW_SUN),
    ("SHADOW_MOON", SHADOW_MOON),
    ("SHADOW_FOCUS", SHADOW_FOCUS),
    ("CASCADE_BLEND", CASCADE_BLEND),
    ("CASCADE_BLEND_START", CASCADE_BLEND_START),
    ("LAMP_CONE_START", LAMP_CONE_START),
    ("LAMP_CONE_END", LAMP_CONE_END),
    ("BAKED_SHADOW_MAX", crate::BAKED_SHADOW_MAX),
    ("NEAR_SKY_NIGHT", NEAR_SKY_NIGHT),
    ("NEAR_SKY_HUE", NEAR_SKY_HUE),
    ("NEAR_DEBUG_REFL", NEAR_DEBUG_REFL),
    ("NEAR_DEBUG_SHARP", NEAR_DEBUG_SHARP),
    ("NEAR_DEBUG_OVERLAY", NEAR_DEBUG_OVERLAY),
    // ENHANCEMENT ENH-COAT: the cube's last mip (`coat_lod`'s ceiling)
    ("COAT_LAST_MIP", (crate::coat::MIPS - 1) as f32),
];

/// The array sizes and layer numbers both sides use, by their WGSL name (`u32` constants: the uniforms' arrays, the cube's layers).
pub(crate) const WGSL_SIZES: &[(&str, usize)] = &[
    // ENHANCEMENT E15: `Spots::pos` / `dir` (`gpu/spot.rs` `SpotUniform`)
    ("MAX_SPOTS", crate::MAX_SPOTS),
    // ENHANCEMENT E23 / E47: `Lamps::pos` / `col`, `smat` / `sinfo` (`gpu/lamps.rs` `LampUniform`)
    ("MAX_LAMPS", crate::MAX_LAMPS),
    ("LAMP_SHADOW_SLOTS", LAMP_SHADOW_SLOTS),
    // ENHANCEMENT E43: `Contacts`' per-car arrays (and two tyre pairs a car, `wheels`) (`gpu/contact.rs` `ContactUniform`)
    ("MAX_CONTACTS", crate::MAX_CONTACTS),
    // ENHANCEMENT E16: the probe's SH coefficients (`probe_sh`, `probe.rs`)
    ("SH_COEFFS", crate::probe::SH_COEFFS),
    // ENHANCEMENT E49: the first of the player's six faces in the twelve-layer cube (`gpu/refl.rs`)
    ("NEAR_OWN_LAYER", NEAR_OWN_LAYER as usize),
    // ENHANCEMENT E49 (REFL-DEPTH): the first of the player's faces' distance layers
    ("NEAR_DIST_LAYER", NEAR_DIST_LAYER as usize),
];

/// The `f32` tables both sides use: ENHANCEMENT ENH-COAT, the GGX alpha each mip of the cube holds and the widths between them
/// (`coat_lod`: `coat.rs` `MIP_ALPHA` / `MIP_SPAN`).
const WGSL_TABLES: &[(&str, &[f32])] = &[("COAT_MIP_ALPHA", &crate::coat::MIP_ALPHA), ("COAT_MIP_SPAN", &crate::coat::MIP_SPAN)];

/// [`WGSL`], [`WGSL_SIZES`] and [`WGSL_TABLES`] as WGSL module-scope constants, one per line (`const REFL_WATER: f32 = 3.0;`,
/// `const MAX_LAMPS: u32 = 32u;`, `const COAT_MIP_ALPHA: array<f32, 5> = array<f32, 5>(0.0, ...);`).
pub(crate) fn wgsl_consts() -> String {
    let mut s = String::from("// the object classes, emitted from `classes.rs`\n");
    for (name, v) in WGSL {
        s += &format!("const {name}: f32 = {v:?};\n");
    }
    for (name, n) in WGSL_SIZES {
        s += &format!("const {name}: u32 = {n}u;\n");
    }
    for (name, n) in binding::NAMES {
        s += &format!("const {name}: u32 = {n}u;\n");
    }
    for (name, t) in WGSL_TABLES {
        let items: Vec<String> = t.iter().map(|v| format!("{v:?}")).collect();
        s += &format!("const {name}: array<f32, {n}> = array<f32, {n}>({});\n", items.join(", "), n = t.len());
    }
    s += &e9_recv_wgsl(&crate::dbg::flags().e9_recv);
    s += &e8_face_wgsl(&crate::dbg::flags().e8_cut);
    s
}

/// TEST GLUE `NFS_E8_CUT` (ENHANCEMENT E49, E8-FACE, `dbg::E8Cut`): the coat lookup's variants as the shader's `E8F_*` constants
/// (unset: the shader's own path, `E8F_HITCACHE` 1 = the hit reused, PERF E8-FACE; a constant condition the shader compiler folds away).
pub(crate) fn e8_face_wgsl(c: &crate::dbg::E8Cut) -> String {
    let b = |v: bool| if v { 1.0f32 } else { 0.0 };
    let steps = c.steps.unwrap_or(3);
    format!("// TEST GLUE `NFS_E8_CUT` (E8-FACE, E8-FUSE)\nconst E8F_HITCACHE: f32 = {:?};\nconst E8F_OVER_NOHIT: f32 = {:?};\nconst E8F_STEPS: i32 = {steps};\nconst E8F_FACESTAT: i32 = {};\n", b(!c.nohitcache), b(c.overnohit), c.facestat)
}

/// TEST GLUE `NFS_E9_RECV` (ENHANCEMENT E9, E9-RECV, `dbg::E9Recv`): the receiver's variant as the shader's `E9R_*` constants (unset:
/// the values that keep the shader's own path; a constant condition the shader compiler folds away).
pub(crate) fn e9_recv_wgsl(r: &crate::dbg::E9Recv) -> String {
    let b = |v: bool| if v { 1.0f32 } else { 0.0 };
    let band = if r.band == 0 { 0.0 } else { 1.0 / r.band as f32 };
    let rows: [(&str, f32); 10] = [
        ("E9R_NORECV", b(r.norecv)),
        ("E9R_LIT_FROM", r.lit_from as f32),
        ("E9R_NOCOVER", b(r.nocover)),
        ("E9R_NOCAR", b(r.nocar)),
        ("E9R_FOLSKIP", b(r.folskip)),
        ("E9R_SOLIDSKIP", b(r.solidskip)),
        ("E9R_ONE_FROM", r.one_from as f32),
        ("E9R_C0FOUR", b(r.c0four)),
        ("E9R_FOL1", b(r.fol1)),
        ("E9R_BAND", band),
    ];
    let mut s = String::from("// TEST GLUE `NFS_E9_RECV`\n");
    for (name, v) in rows {
        s += &format!("const {name}: f32 = {v:?};\n");
    }
    s
}

/// The constants the mesh shader and the E16 probe share (`probe::source` puts it in front of `probe.wgsl`): the real
/// spherical-harmonic basis of bands 0..2 (`Y00`; `Y1m`; `Y2-2`, `Y2-1`, `Y21`; `Y20` of `3 z^2 - 1`; `Y22` of `x^2 - y^2`) and the
/// luma of a colour (Rec. 601, the weights the shader's gates were tuned with).
pub(crate) const SH_LUMA: &str = "
// the real SH basis constants (bands 0..2) and the luma of a colour (Rec. 601), `classes.rs` `SH_LUMA`
const SH_Y00: f32 = 0.282095;
const SH_Y1: f32 = 0.488603;
const SH_Y2: f32 = 1.092548;
const SH_Y20: f32 = 0.315392;
const SH_Y22: f32 = 0.546274;
const LUMA: vec3<f32> = vec3<f32>(0.299, 0.587, 0.114);
";

/// The items' uniforms as the mesh shader and the shadow pass read them (`gpu::ObjectUniform`, `wgsl_structs_match_the_rust_uniforms`):
/// one text for both, put in front of each.
pub(crate) const OBJECT_WGSL: &str = "
struct Object {
    model: mat4x4<f32>,
    env_mix: vec4<f32>,
    light: vec4<f32>,
    lit_a: vec4<f32>,
    // .w ENHANCEMENT E9: what the item does with the sun's shadow, RECV_NONE / RECV_CAR / RECV_TRACK / RECV_DECAL (the class
    // constants are emitted in front of the mesh shader from `classes.rs`)
    lit_d: vec4<f32>,
    lit_dir: vec4<f32>,
    shadow_u: vec4<f32>,
    shadow_v: vec4<f32>,
    shadow_on: vec4<f32>,
    sky_u: vec4<f32>,
    sky_v: vec4<f32>,
    sky_on: vec4<f32>,
    // ENHANCEMENT E8: .x the material's reflection class (REFL_NONE, REFL_PAINT, REFL_GLASS; E17 REFL_WATER, E26 REFL_WET_ROAD /
    // REFL_SKID), .y its strength (not read; E15 / E23 TUNNEL-LIGHTS with either on: the item's light masks as bits, `gpu/light_mask.rs`), .z E16: 1 = the car ambient takes the probe, .w E26: the wetness / E49: 1 = the player's
    // own faces
    refl: vec4<f32>,
    // ENHANCEMENT E12: .x the fade distance in metres (0 = none), .y SOFT_FADE_WHITE = the multiplying pair (fade toward white),
    // SOFT_FADE_BLACK the colour toward black, SOFT_FADE_ALPHA alpha only; E15 / E23: .z RECV_*; ENH-TEMPORAL: .w ROLE_*
    soft: vec4<f32>,
    // ENHANCEMENT E11: .x the HDR boost of a flare layer (0 / 1 = none)
    // ENHANCEMENT E18: .y a spark's gain above white (0 = none), .z the lit particle kind (PART_LIT centre-lit, PART_LIT_WORLD per
    // fragment)
    hdr: vec4<f32>,
    // `view_proj · model`, multiplied out in f64 by the host (PORT-DEVIATION D37)
    mvp: mat4x4<f32>,
};
";

/// ENHANCEMENT E8: the environment cube's face table as WGSL, emitted from `gpu::REFL_FACES` (the layer order +X, -X, +Z, -Z,
/// +Y, -Y): `face_fwd(f)` / `face_up(f)`, a face's view direction and up vector (screen right = `up x fwd`), and `face_of(d)`, the
/// face a direction falls in (its major axis; a tie goes to x, then z). The mesh shader and the coat prefilter read the faces
/// through it (and the E16 probe, `probe::source`).
pub(crate) fn faces_wgsl() -> String {
    let v = |a: [f32; 3]| format!("vec3<f32>({:?}, {:?}, {:?})", a[0], a[1], a[2]);
    let mut s = String::from("\n// the environment faces (`gpu::REFL_FACES`, `classes.rs` `faces_wgsl`)\nfn face_fwd(f: i32) -> vec3<f32> {\n    switch f {\n");
    let last = crate::REFL_FACES.len() - 1;
    for (i, (fwd, _)) in crate::REFL_FACES.iter().enumerate() {
        let case = if i == last { "default".to_string() } else { format!("case {i}") };
        s += &format!("        {case}: {{ return {}; }}\n", v(*fwd));
    }
    s += "    }\n}\nfn face_up(f: i32) -> vec3<f32> {\n    switch f {\n";
    let common = crate::REFL_FACES[0].1;
    for (i, (_, up)) in crate::REFL_FACES.iter().enumerate() {
        if *up != common {
            s += &format!("        case {i}: {{ return {}; }}\n", v(*up));
        }
    }
    s += &format!("        default: {{ return {}; }}\n    }}\n}}\n", v(common));
    s += "fn face_of(d: vec3<f32>) -> i32 {\n    let a = abs(d);\n    if a.x >= a.y && a.x >= a.z {\n        return select(0, 1, d.x < 0.0);\n    }\n    if a.z >= a.y {\n        return select(2, 3, d.z < 0.0);\n    }\n    return select(4, 5, d.y < 0.0);\n}\n";
    s
}

/// The mesh shader's globals group (group 0): each binding's number, for both sides. `shader.wgsl` declares its bindings with the
/// `B_*` names ([`wgsl_consts`] emits them); `Core::make_globals_bg` and the passes' layout entries (`gpu/csm/`, `spot.rs`,
/// `lamps.rs`, `contact.rs`) take the same constants.
pub(crate) mod binding {
    macro_rules! bindings {
        ($($(#[$doc:meta])* $name:ident = $n:literal,)*) => {
            $($(#[$doc])* pub const $name: u32 = $n;)*
            /// The WGSL names (`B_` and the Rust name).
            pub const NAMES: [(&str, u32); [$(stringify!($name)),*].len()] = [$((concat!("B_", stringify!($name)), $name)),*];
        };
    }

    bindings! {
        /// the frame's `Globals`
        GLOBALS = 0,
        /// `night.psh`'s `nght` map
        NIGHT_MAP = 1,
        /// the car shadow projector's texture and the projector / cube sampler
        PROJ_TEX = 2,
        PROJ_SAMPLER = 3,
        /// `HEAD`, the headlight decal
        HEAD_TEX = 4,
        /// ENHANCEMENT E8: the environment cube
        REFL = 5,
        /// ENHANCEMENT E9: the cascades' map, comparison sampler and uniform
        CSM_MAP = 6,
        CSM_SAMPLER = 7,
        CSM = 8,
        /// ENHANCEMENT E12: the soft sprites' depth image
        SOFT = 9,
        /// ENHANCEMENT E15: the headlight pair's map and the spots
        SPOT_MAP = 10,
        SPOTS = 11,
        /// ENHANCEMENT E16: the probe's SH
        PROBE_SH = 16,
        /// ENHANCEMENT E23: the street lamps
        LAMPS = 20,
        /// ENHANCEMENT E43: the contact shadows
        CONTACTS = 24,
        /// ENHANCEMENT E47: the lamps' shadow maps
        LAMP_SHADOW = 25,
        /// TEST GLUE (ENHANCEMENT E23, E23-LOWRES): the reduced-size lamps' light (`gpu/lamp_low.rs`)
        LAMP_LOW = 26,
    }
}

/// PERF (PERF-B): the mesh shader's optional parts, one bit each. A part is the code of one enhancement in `shader.wgsl`, between
/// `//@if NAME` and `//@endif` (`A|B`: either; `!A`: not); a shader built without a part has none of its code, so a GPU compiles
/// and allocates registers only for what the frame can run (`mesh_features`). Every part's code is already gated at run time by a
/// uniform that is 0 while its switch is off (the fill, `gpu/fill.rs`, and the passes that clear their uniform), so cutting it
/// changes nothing drawn; the kept parts' text is the same, line for line.
pub(crate) mod feat {
    /// One list makes the parts: `NAME = bit` gives `pub const NAME: u32 = 1 << bit`, the [`NAMES`] table `shader.wgsl`'s markers
    /// are looked up in, and (tests) [`ALL`].
    macro_rules! parts {
        ($($(#[$doc:meta])* $name:ident = $bit:literal,)*) => {
            $($(#[$doc])* pub const $name: u32 = 1 << $bit;)*
            /// The names `shader.wgsl` uses.
            pub const NAMES: [(&str, u32); [$(stringify!($name)),*].len()] = [$((stringify!($name), $name)),*];
            /// Every part.
            #[cfg(test)]
            pub const ALL: u32 = 0 $(| $name)*;
        };
    }

    parts! {
        /// ENHANCEMENT E9 (with ENH-FE3D / ENH-GARAGE, ENH-DBLSH, SHADOW-REAL): the sun's shadow cascades (`csm.dir.w` 0 without)
        CSM = 0,
        /// ENHANCEMENT E16: the car ambient probe (`globals.refl.z` 0 without)
        PROBE = 1,
        /// ENHANCEMENT E43: the contact shadow (`contacts.params.x` 0 without)
        CONTACT = 2,
        /// ENHANCEMENT E15: the headlight spots (`spots.params.x` 0 without)
        SPOT = 3,
        /// ENHANCEMENT E23: the street lamps (`lamps.params.x` 0 without)
        LAMPS = 4,
        /// ENHANCEMENT E47: the lamps' car shadows (`lamps.col[i].w` 0 without)
        LSHAD = 5,
        /// ENHANCEMENT E8 / ENH-COAT: the paint's clear coat and the glass (`globals.refl.x` 0 without)
        COAT = 6,
        /// ENHANCEMENT E17: water (`globals.water.x` 0 without)
        WATER = 7,
        /// ENHANCEMENT E26: the wet road (`globals.rain.x` 0 without)
        RAIN = 8,
        /// ENHANCEMENT E19: the fog's sun glow (`globals.fogsun.w` 0 without)
        FOGSUN = 9,
        /// ENHANCEMENT E18: particles in HDR (`object.hdr.y` / `.z` 0 without)
        PFX = 10,
        /// ENHANCEMENT E12: soft particles (`object.soft.x` 0 without)
        SOFT = 11,
        /// ENHANCEMENT E11: the sun's HDR boost (`object.hdr.x` 0 without)
        HDRB = 12,
        /// ENHANCEMENT E50: the moonlight through E9's cascades (`csm.moon.x` 0 without)
        MOON = 13,
        /// ENHANCEMENT E51: the cars-only layers of E9's near cascades (`csm.carsh.x` 0 without)
        CARSH = 14,
        /// ENHANCEMENT E49: the clear coat reads the near faces and the covered box (`globals.near.x` 0 without; inside COAT)
        NEAR = 15,
        /// ENHANCEMENT ENH-FE3D / ENH-GARAGE (SHADOW-REFACTOR): the front-end car's focus shadow (`csm.misc.y` `SHADOW_FOCUS`; a race
        /// frame never runs it)
        FOCUS = 16,
        /// ENHANCEMENT E15 / E23 (PERF, TUNNEL-LIGHTS): the per-item light masks' tests in the two loops (`refl.y`,
        /// `gpu/light_mask.rs`); with either switch on (`tl_masks_on`)
        TLMASK = 17,
        /// ENHANCEMENT E23 (E23-LOWRES, level 2; TEST GLUE `NFS_E23_LOWRES=0` off): an opaque track item reads the lamps' light from the reduced-size
        /// light pass (`gpu/lamp_low.rs`) instead of running the loop: a per-item part (`fill::ItemVariant` bit 4), only in the sets of
        /// a frame whose gate is open
        LAMPTEX = 18,
    }
    /// The parts only an item with a reflection class runs (`object.refl.x`: `gpu/fill.rs` `ItemVariant::of`)
    pub const SURFACE: u32 = COAT | WATER | RAIN | NEAR;
    /// The parts only a particle (E18's role), a soft sprite or an HDR-boosted flare runs (`object.hdr`, `.soft.x`)
    pub const EFFECT: u32 = PFX | SOFT | HDRB;
    /// Both: what an item with neither draws without
    #[cfg(test)]
    pub const PER_ITEM: u32 = SURFACE | EFFECT;
    /// What the rear-view mirror's pass never runs (`Core::no_reflections`: no cascades, contact shadows, lamps or spots, and
    /// `globals.ambient.z` 1 skips the coat)
    pub const NOT_IN_MIRROR: u32 = CSM | CONTACT | SPOT | LAMPS | LSHAD | COAT | MOON | CARSH | NEAR | FOCUS | TLMASK | LAMPTEX;
}

/// ENHANCEMENT E9 (E9-FOLVAR, the default; TEST GLUE `NFS_E9_FOLVAR=0` off): the lean receiver's cuts, bits above [`feat`]'s, set (never in a
/// family: [`mesh_features`] has none) only in the sets of the lean item variant (`fill::ItemVariant::LEAN`, `pipelines.rs`
/// `variant_feats`). A bit cuts the full shader's code (`//@if !NAME` in `shader.wgsl`) that the item's uniform and bounds keep from running:
/// without a bit the text is the full shader's, line for line.
pub(crate) mod lean {
    /// the layer light's per-pixel block (E9's car receiver, E16's probe), the projector (blob) block, ENH-DBLSH's decal fade: an
    /// item with no layer light, no projector and no decal role
    pub const LEANL: u32 = 1 << 19;
    /// the covered boxes in `csm_share`: an item whose bounds miss every covered box the frame hands to the shader
    pub const LEANC: u32 = 1 << 20;
    /// the cascades' blend band in `csm_split`: an item whose view depths miss every band
    pub const LEANB: u32 = 1 << 21;
    /// The names `shader.wgsl` uses.
    pub const NAMES: [(&str, u32); 3] = [("LEANL", LEANL), ("LEANC", LEANC), ("LEANB", LEANB)];
    /// Every lean cut.
    pub const ALL: u32 = LEANL | LEANC | LEANB;
}

/// PERF (PERF-B): the parts of the mesh shader a set of switches can run (see [`feat`]); the original's set has none.
pub(crate) fn mesh_features(e: &crate::Enhancements) -> u32 {
    let mut f = 0;
    for (on, bit) in [
        (e.is_on(crate::E9), feat::CSM),
        (e.is_on(crate::E16) && e.is_on(crate::E8), feat::PROBE),
        (e.is_on(crate::E43), feat::CONTACT),
        (e.is_on(crate::E15), feat::SPOT),
        (e.is_on(crate::E23), feat::LAMPS),
        (e.is_on(crate::E23) && e.is_on(crate::E47), feat::LSHAD),
        (e.is_on(crate::E8), feat::COAT),
        (e.is_on(crate::E17), feat::WATER),
        (e.is_on(crate::E26), feat::RAIN),
        (e.is_on(crate::E19), feat::FOGSUN),
        (e.is_on(crate::E18), feat::PFX),
        (e.is_on(crate::E12), feat::SOFT),
        (e.is_on(crate::E11), feat::HDRB),
        (e.is_on(crate::E9) && e.is_on(crate::E50), feat::MOON),
        (e.is_on(crate::E9) && e.is_on(crate::E51), feat::CARSH),
        (e.is_on(crate::E49) && e.is_on(crate::E8), feat::NEAR),
        (e.is_on(crate::E9), feat::FOCUS),
        (tl_masks_on(e), feat::TLMASK),
        (e.level(crate::E23) >= LAMP_LOW_LEVEL && crate::dbg::flags().lamp_low.div > 0, feat::LAMPTEX),
    ] {
        if on {
            f |= bit;
        }
    }
    f
}

/// ENHANCEMENT E23 (E23-LOWRES): the level from which the opaque track items may read the lamps' light from the quarter-size pass
/// (level 2, "normal", the default; level 1 keeps the loop)
pub(crate) const LAMP_LOW_LEVEL: u8 = 2;

/// ENHANCEMENT E23 / E15 (PERF, TUNNEL-LIGHTS): whether the items carry their light masks (`gpu/light_mask.rs`, `feat::TLMASK`): with
/// either switch on (MONACO-LAMPS; TUNNEL-LIGHTS had both, so E15 at 0 took the masks from E23's loop: TEST GLUE `NFS_ML_ATTR` 64).
pub(crate) fn tl_masks_on(e: &crate::Enhancements) -> bool {
    if crate::dbg::flags().ml_attr & ml_attr::TL_BOTH != 0 {
        return e.is_on(crate::E15) && e.is_on(crate::E23);
    }
    e.is_on(crate::E15) || e.is_on(crate::E23)
}

/// Whether a `//@if` condition holds for `feats`: names joined by `|` (any of them), or `!NAME`.
fn cond_holds(cond: &str, feats: u32) -> bool {
    let bit = |n: &str| feat::NAMES.iter().chain(lean::NAMES.iter()).find(|(k, _)| *k == n).unwrap_or_else(|| panic!("shader.wgsl: unknown part `{n}`")).1;
    if let Some(n) = cond.strip_prefix('!') {
        return feats & bit(n.trim()) == 0;
    }
    cond.split('|').any(|n| feats & bit(n.trim()) != 0)
}

/// The mesh shader's source: the class constants, then `shader.wgsl` with the parts in `feats` ([`feat`]) and without the others.
///
/// With `feats` 0 it is the shader of the all-off path (`NFS_ENH=off`): the original's code only. (History, ENH-OFF-PIXEL: inert
/// enhancement code left in the all-off shader changed the Metal compiler's instruction order for the shared expression of
/// `shade()` — one pixel of the alps chase still differed from master's by 1/255, RE/notes/ENHANCEMENTS.md — so the original path
/// must not contain it.) The marker lines themselves are dropped.
pub(crate) fn mesh_shader_source(feats: u32) -> String {
    let src = include_str!("shader.wgsl");
    let mut kept = String::with_capacity(src.len());
    // one entry per open `//@if`: whether its lines are kept (an enclosing cut block cuts the inner ones too)
    let mut stack: Vec<bool> = Vec::new();
    for line in src.split_inclusive('\n') {
        let t = line.trim();
        if let Some(c) = t.strip_prefix("//@if ") {
            let outer = stack.last().copied().unwrap_or(true);
            stack.push(outer && cond_holds(c.trim(), feats));
        } else if t == "//@endif" {
            stack.pop().expect("shader.wgsl: //@endif without //@if");
        } else if stack.last().copied().unwrap_or(true) {
            kept.push_str(line);
        }
    }
    assert!(stack.is_empty(), "shader.wgsl: an //@if is not closed");
    // TEST GLUE `NFS_TL_OLD` / `NFS_TL_ATTR` (TUNNEL-LIGHTS measurement): the lights' loops patched (unset: the text as it is)
    if feats & (feat::SPOT | feat::LAMPS) != 0 {
        let d = crate::dbg::flags();
        kept = tunnel_lights_variant(kept, d.tl_old, d.tl_attr);
    }
    // TEST GLUE `NFS_ML_ATTR` (MONACO-LAMPS measurement): the lights' work patched (unset: the text as it is)
    let ml = crate::dbg::flags().ml_attr;
    if ml != 0 {
        kept = monaco_lamps_variant(kept, ml);
    }
    // TEST GLUE `NFS_E9_FOLVAR` (E9-FOLVAR attribution): parts cut from the cut-out entries (unset: the text as it is)
    let fv = crate::dbg::flags().e9_folvar.cut;
    if fv != 0 {
        kept = folvar_attr_variant(kept, fv);
    }
    // (`ign`: the front-end focus shadow's per-pixel turn, ENH-FE3D; the turns: the Vogel discs, the water's ripple)
    crate::wgsl::compose(&[&wgsl_consts(), crate::wgsl::IGN, crate::wgsl::ANGLES, crate::wgsl::BYTE, crate::wgsl::NDC_UV, crate::wgsl::LINEAR_Z, SH_LUMA, &faces_wgsl(), OBJECT_WGSL, &kept])
}

/// TEST GLUE `NFS_TL_ATTR` bits (TUNNEL-LIGHTS measurement, [`tunnel_lights_variant`]): the street lamps' loop empty, the spots'
/// loop empty, the spots' shadow lookup gone (fully lit).
pub(crate) mod tl_attr {
    pub const NO_LAMPS: u32 = 1;
    pub const NO_SPOTS: u32 = 2;
    pub const NO_SPOT_SHADOW: u32 = 4;
    #[cfg(test)]
    pub const ALL: u32 = 7;
}

/// TEST GLUE `NFS_TL_OLD=1` / `NFS_TL_ATTR=<bits>` (ENHANCEMENT E23 / E15, TUNNEL-LIGHTS measurement, `dbg::Flags`): `shader.wgsl`'s
/// lights' loops patched. `old`: without the per-item mask tests (every light of the frame looked at, the text before
/// TUNNEL-LIGHTS); `attr` ([`tl_attr`]) cuts a part for the attribution of the cost. Panics when the text it patches has moved.
pub(crate) fn tunnel_lights_variant(src: String, old: bool, attr: u32) -> String {
    const LAMPS_TEST: &str = "        if i < TL_LAMP_BITS && (bitcast<u32>(object.refl.y) & (1u << u32(i))) == 0u {\n            continue;\n        }\n";
    const SPOTS_TEST: &str = "        if (bitcast<u32>(object.refl.y) & (1u << u32(i + TL_LAMP_BITS))) == 0u {\n            continue;\n        }\n";
    const SPOT_SHADOW: &str = "        if f32(i) < spots.shadow.x {\n";
    let patch = |src: String, from: &str, to: &str| {
        // (a part the feature set cut is not there: nothing to patch)
        match src.matches(from).count() {
            0 => src,
            1 => src.replacen(from, to, 1),
            _ => panic!("NFS_TL_*: `{from}` is not unique in shader.wgsl"),
        }
    };
    let mut s = src;
    if old {
        s = patch(s, LAMPS_TEST, "");
        s = patch(s, SPOTS_TEST, "");
    }
    if attr & tl_attr::NO_LAMPS != 0 {
        s = patch(s, "    let count = i32(lamps.params.x);\n", "    let count = 0;\n");
    }
    if attr & tl_attr::NO_SPOTS != 0 {
        s = patch(s, "    let count = i32(spots.params.x);\n", "    let count = 0;\n");
    }
    if attr & tl_attr::NO_SPOT_SHADOW != 0 {
        s = patch(s, SPOT_SHADOW, "        if false {\n");
    }
    s
}

/// TEST GLUE `NFS_E9_FOLVAR` attribution bits (ENHANCEMENT E9, E9-FOLVAR, `dbg::E9FolVar`): the parts [`folvar_attr_variant`] cuts
/// from the cut-out entries.
pub(crate) mod folvar {
    pub const LAYER: u32 = 1;
    pub const COVER: u32 = 2;
    pub const BAND: u32 = 4;
    pub const CARSH: u32 = 8;
    pub const CONTACT: u32 = 16;
    pub const BLOB: u32 = 32;
    pub const DECAL: u32 = 64;
    pub const FOGSUN: u32 = 128;
    pub const ALL: u32 = 255;
}

/// TEST GLUE `NFS_E9_FOLVAR=c<part>` (ENHANCEMENT E9, E9-FOLVAR attribution, `dbg::E9FolVar`): `shader.wgsl` patched so the parts in
/// `cut` ([`folvar`]) do not run in the cut-out entries (those that call `e9r_cutout`: `fs_opaque_a2c`, `fs_main`, `fs_layers`); the
/// shader compiler folds the flag (a constant after inlining), so the code is gone from those entries only. A text the feature set
/// cut is not there and is left alone; one that moved panics.
pub(crate) fn folvar_attr_variant(src: String, cut: u32) -> String {
    let patch = |src: String, from: &str, to: &str| match src.matches(from).count() {
        0 => src,
        1 => src.replacen(from, to, 1),
        _ => panic!("NFS_E9_FOLVAR: `{from}` is not unique in shader.wgsl"),
    };
    let mut s = patch(src, "var<private> e9r_entry: f32 = 0.0;\n", "var<private> e9r_entry: f32 = 0.0;\nvar<private> fv_cut: bool = false;\n");
    s = patch(s, "    e9r_entry = max(E9R_FOL1, E9R_FOLSKIP * 2.0);\n", "    e9r_entry = max(E9R_FOL1, E9R_FOLSKIP * 2.0);\n    fv_cut = true;\n");
    let rows: [(u32, &str, &str); 8] = [
        (folvar::LAYER, "        if csm.dir.w > 0.5 || (globals.refl.z > 0.0 && object.refl.z > 0.5) {", "        if !fv_cut && (csm.dir.w > 0.5 || (globals.refl.z > 0.0 && object.refl.z > 0.5)) {"),
        (folvar::COVER, "    if E9R_NOCOVER > 0.5 {", "    if E9R_NOCOVER > 0.5 || fv_cut {"),
        (folvar::BAND, "        if t > 0.0 {", "        if t > 0.0 && !fv_cut {"),
        (folvar::CARSH, "        let carsh = csm.carsh.x > 0.5 && s < a0;", "        let carsh = csm.carsh.x > 0.5 && s < a0 && !fv_cut;"),
        (folvar::CONTACT, "    let contact_rx = contacts.params.x > 0.5 && object.sky_on.w > 0.5;", "    let contact_rx = contacts.params.x > 0.5 && object.sky_on.w > 0.5 && !fv_cut;"),
        (folvar::BLOB, "            if csm.dir.w > 0.5 && csm_mode_is(SHADOW_SUN) {", "            if csm.dir.w > 0.5 && csm_mode_is(SHADOW_SUN) && !fv_cut {"),
        (folvar::DECAL, "    if csm.dir.w > 0.5 && object.lit_d.w > RECV_DECAL - 0.5 {", "    if csm.dir.w > 0.5 && object.lit_d.w > RECV_DECAL - 0.5 && !fv_cut {"),
        (folvar::FOGSUN, "    if globals.fogsun.w > 0.0 && object.sky_on.z <= 0.0 {", "    if globals.fogsun.w > 0.0 && object.sky_on.z <= 0.0 && !fv_cut {"),
    ];
    for (bit, from, to) in rows {
        if cut & bit != 0 {
            s = patch(s, from, to);
        }
    }
    s
}

/// TEST GLUE `NFS_ML_ATTR` bits (MONACO-LAMPS measurement, [`monaco_lamps_variant`]; the picture is wrong with most of them, only the
/// time counts): the street lamps' loop kept but run 0 times (a count the compiler cannot know), E47's lookup kept but never taken,
/// the spots' loop kept but run 0 times, the per-pixel view of the lights' work (R the lamps past the distance test, G E47's
/// lookups, 0.2 each, B the entry: 0 `fs_opaque_solid`, 0.25 `fs_opaque_a2c`, 0.5 `fs_opaque`, 0.75 `fs_main`), E47's maps and E15's
/// map cleared but not drawn (`gpu/lamps.rs`, `gpu/spot.rs`); the light masks only with both E15 and E23 on (before MONACO-LAMPS,
/// `tl_masks_on`); the lamps' loop without its early exit above the cone (before MONACO-LAMPS); with the view, B the lamps past
/// the cone's exit instead of the entry (0.2 each).
pub(crate) mod ml_attr {
    pub const LAMPS_RUN0: u32 = 1;
    pub const LSHAD_NEVER: u32 = 2;
    pub const SPOTS_RUN0: u32 = 4;
    pub const VIEW: u32 = 8;
    pub const NO_LAMP_MAPS: u32 = 16;
    pub const NO_SPOT_MAP: u32 = 32;
    pub const TL_BOTH: u32 = 64;
    pub const NO_CONE_EXIT: u32 = 128;
    pub const VIEW_CONE: u32 = 256;
}

/// TEST GLUE `NFS_ML_ATTR=<bits>` (ENHANCEMENT E23 / E15 / E47, MONACO-LAMPS measurement, `dbg::Flags`): `shader.wgsl`'s lights' work
/// patched ([`ml_attr`]). A text the feature set cut is not there and is left alone; one that moved panics.
pub(crate) fn monaco_lamps_variant(src: String, attr: u32) -> String {
    let patch = |src: String, from: &str, to: &str| match src.matches(from).count() {
        0 => src,
        1 => src.replacen(from, to, 1),
        _ => panic!("NFS_ML_ATTR: `{from}` is not unique in shader.wgsl"),
    };
    let mut s = src;
    if attr & ml_attr::LAMPS_RUN0 != 0 {
        s = patch(s, "    let count = i32(lamps.params.x);\n", "    let count = select(0, i32(lamps.params.x), lamps.params.x > 1.0e9);\n");
    }
    if attr & ml_attr::LSHAD_NEVER != 0 {
        s = patch(s, "        if lamps.col[i].w > 0.5 && w > 0.0 && cone", "        if lamps.col[i].w > 1.0e9 && w > 0.0 && cone");
    }
    if attr & ml_attr::NO_CONE_EXIT != 0 {
        s = patch(s, "        if l.y <= LAMP_CONE_START {\n            continue;\n        }\n", "");
    }
    if attr & ml_attr::SPOTS_RUN0 != 0 {
        s = patch(s, "    let count = i32(spots.params.x);\n", "    let count = select(0, i32(spots.params.x), spots.params.x > 1.0e9);\n");
    }
    if attr & ml_attr::VIEW != 0 {
        s = patch(s, "fn held(c0: vec4<f32>) -> vec4<f32> {\n    var c = c0;\n", "var<private> ml_reach: u32;\nvar<private> ml_look: u32;\nvar<private> ml_kind: u32;\nfn held(c0: vec4<f32>) -> vec4<f32> {\n    var c = vec4<f32>(f32(min(ml_reach, 5u)) * 0.2, f32(min(ml_look, 5u)) * 0.2, f32(ml_kind) * 0.25, c0.a);\n");
        s = patch(s, "        if dist >= radius {\n            continue;\n        }\n", "        if dist >= radius {\n            continue;\n        }\n        ml_reach += 1u;\n");
        s = patch(s, "    let info = lamps.sinfo[k];\n", "    ml_look += 1u;\n    let info = lamps.sinfo[k];\n");
        for (entry, kind) in [("fs_opaque_a2c", 1), ("fs_opaque", 2), ("fs_main", 3)] {
            s = patch(s, &format!("fn {entry}(in: VsOut) -> @location(0) vec4<f32> {{\n"), &format!("fn {entry}(in: VsOut) -> @location(0) vec4<f32> {{\n    ml_kind = {kind}u;\n"));
        }
        if attr & ml_attr::VIEW_CONE != 0 {
            s = patch(s, "f32(ml_kind) * 0.25, c0.a);\n", "f32(min(ml_cone, 5u)) * 0.2, c0.a);\n");
            s = patch(s, "var<private> ml_kind: u32;\n", "var<private> ml_kind: u32;\nvar<private> ml_cone: u32;\n");
            s = patch(s, "        if l.y <= LAMP_CONE_START {\n            continue;\n        }\n", "        if l.y <= LAMP_CONE_START {\n            continue;\n        }\n        ml_cone += 1u;\n");
        }
    }
    s
}

#[cfg(test)]
pub(crate) mod tests {
    /// TEST GLUE `NFS_E9_RECV` (E9-RECV): unset, the emitted constants keep the shader's own path (no cascade lit or one-tap, the
    /// shader's own blend band, no entry cut); the parts parse as documented.
    /// ENHANCEMENT E49 (PERF, E8-FACE): unset, the coat reuses the overlay's REFL-DEPTH hit and the glue's variants are off;
    /// `nohitcache` is the path before it.
    #[test]
    fn the_e8_face_glue_unset_reuses_the_hit() {
        let d = e8_face_wgsl(&crate::dbg::E8Cut::default());
        for want in ["const E8F_HITCACHE: f32 = 1.0;", "const E8F_OVER_NOHIT: f32 = 0.0;", "const E8F_STEPS: i32 = 3;", "const E8F_FACESTAT: i32 = 0;"] {
            assert!(d.contains(want), "{want}");
        }
        let c = crate::dbg::E8Cut::parse("nohitcache, steps1");
        assert!(e8_face_wgsl(&c).contains("const E8F_HITCACHE: f32 = 0.0;") && e8_face_wgsl(&c).contains("const E8F_STEPS: i32 = 1;"));
    }

    #[test]
    fn the_e9_recv_glue_unset_keeps_the_shader_path() {
        let d = e9_recv_wgsl(&crate::dbg::E9Recv::default());
        for want in ["const E9R_NORECV: f32 = 0.0;", "const E9R_LIT_FROM: f32 = 9.0;", "const E9R_ONE_FROM: f32 = 9.0;", "const E9R_FOL1: f32 = 0.0;", "const E9R_FOLSKIP: f32 = 0.0;", "const E9R_SOLIDSKIP: f32 = 0.0;", "const E9R_C0FOUR: f32 = 0.0;", "const E9R_NOCOVER: f32 = 0.0;", "const E9R_NOCAR: f32 = 0.0;"] {
            assert!(d.contains(want), "{want}");
        }
        assert!(d.contains(&format!("const E9R_BAND: f32 = {CASCADE_BLEND:?};")));
        let r = crate::dbg::E9Recv::parse("one2, lit3,band16,noblend,fol1,oldcpu");
        assert_eq!((r.one_from, r.lit_from, r.band, r.fol1, r.oldcpu), (2, 3, 0, true, true));
    }

    use super::*;

    /// The emitted constants are the Rust values exactly (a float literal WGSL reads back to the same bits), each name once,
    /// and every name is used by the shader (an unused one would be a class the two sides no longer share).
    #[test]
    fn the_emitted_constants_are_the_rust_values() {
        let src = wgsl_consts();
        // (the shader with its `struct Object`, whose comments name classes)
        let shader = format!("{}{OBJECT_WGSL}", include_str!("shader.wgsl"));
        let shader = shader.as_str();
        for (name, v) in WGSL {
            let line = src.lines().find(|l| l.starts_with(&format!("const {name}:"))).unwrap_or_else(|| panic!("{name} not emitted"));
            let lit = line.rsplit("= ").next().unwrap().trim_end_matches(';');
            assert_eq!(lit.parse::<f32>().unwrap().to_bits(), v.to_bits(), "{name}");
            assert_eq!(src.matches(&format!("const {name}:")).count(), 1, "{name}");
            assert!(shader.contains(name), "{name} is not used by shader.wgsl");
            assert!(!shader.contains(&format!("const {name}")), "{name} is declared in shader.wgsl itself");
        }
    }

    /// PERF-B: with every part the shader is `shader.wgsl` as it is, only without the marker lines; every part's name is used by
    /// the shader, and each part cuts something.
    #[test]
    fn the_mesh_shader_parts() {
        let src = include_str!("shader.wgsl");
        // (the `//@if !NAME` blocks are what a shader without the part has instead: not nested, cut with every part)
        // (E9-FOLVAR: a lean cut's `!NAME` block holds other parts' blocks and is kept with every part: only the `!` blocks of
        // `feat`'s parts are cut)
        let mut unmarked = String::new();
        let mut stack: Vec<bool> = Vec::new();
        for l in src.split_inclusive('\n') {
            let t = l.trim();
            if let Some(c) = t.strip_prefix("//@if ") {
                let lean_not = c.strip_prefix('!').is_some_and(|n| lean::NAMES.iter().any(|(k, _)| *k == n.trim()));
                stack.push(c.starts_with('!') && !lean_not);
            } else if t == "//@endif" {
                stack.pop();
            } else if !stack.iter().any(|&cut| cut) {
                unmarked.push_str(l);
            }
        }
        assert!(mesh_shader_source(feat::ALL) == crate::wgsl::compose(&[&wgsl_consts(), crate::wgsl::IGN, crate::wgsl::ANGLES, crate::wgsl::BYTE, crate::wgsl::NDC_UV, crate::wgsl::LINEAR_Z, SH_LUMA, &faces_wgsl(), OBJECT_WGSL, &unmarked]), "the full shader is not shader.wgsl");
        let all = mesh_shader_source(feat::ALL);
        for (name, bit) in feat::NAMES {
            assert!(src.contains(&format!("//@if {name}")) || src.contains(&format!("|{name}")), "{name} not used by shader.wgsl");
            // a part makes a difference to the full set or to the original's (PROBE shares its block with CSM, LSHAD sits in LAMPS)
            let without = mesh_shader_source(feat::ALL & !bit);
            assert!(without.len() < all.len() || mesh_shader_source(bit).len() > mesh_shader_source(0).len(), "{name} cuts nothing");
        }
        assert!(mesh_shader_source(0).len() < mesh_shader_source(feat::CSM).len());
        // the original's set has no part
        assert_eq!(mesh_features(&crate::Enhancements::ORIGINAL), 0);
    }

    /// TEST GLUE (TUNNEL-LIGHTS): every `NFS_TL_OLD` / `NFS_TL_ATTR` variant of the full shader patches its text (each patch finds
    /// what it replaces) and validates; the old loops are the plain `for i < count` ones.
    #[test]
    fn the_tunnel_lights_variants_validate() {
        let base = mesh_shader_source(feat::ALL);
        let old = tunnel_lights_variant(base.clone(), true, 0);
        assert_eq!((base.matches("bitcast<u32>(object.refl.y)").count(), old.matches("bitcast<u32>(object.refl.y)").count()), (2, 0));
        assert!(base.contains(&format!("const TL_LAMP_BITS: i32 = {};", crate::gpu::TL_LAMP_BITS)));
        for o in [false, true] {
            for attr in 0..=tl_attr::ALL {
                let s = tunnel_lights_variant(base.clone(), o, attr);
                assert!(attr == 0 && !o || s != base, "{o} {attr} patched nothing");
                let module = naga::front::wgsl::parse_str(&s).unwrap_or_else(|e| panic!("{o} {attr}: {e}"));
                naga::valid::Validator::new(naga::valid::ValidationFlags::all(), naga::valid::Capabilities::all()).validate(&module).unwrap_or_else(|e| panic!("{o} {attr}: {e:?}"));
            }
        }
    }

    /// TEST GLUE (E9-FOLVAR): every attribution patch finds its text in the full shader and the patched shader validates; every lean
    /// set validates, each lean cut cuts something, and a shader without a lean bit is the same text as before (the full one is
    /// shader.wgsl's: `the_parts_are_marked`)
    #[test]
    fn the_folvar_variants_validate() {
        let validate = |s: &str, what: &str| {
            let module = naga::front::wgsl::parse_str(s).unwrap_or_else(|e| panic!("{what}: {e}"));
            naga::valid::Validator::new(naga::valid::ValidationFlags::all(), naga::valid::Capabilities::all()).validate(&module).unwrap_or_else(|e| panic!("{what}: {e:?}"));
        };
        let base = mesh_shader_source(feat::ALL);
        let none = folvar_attr_variant(base.clone(), 0);
        for k in 0..8 {
            assert_ne!(folvar_attr_variant(base.clone(), 1 << k), none, "attribution bit {k} patched nothing");
        }
        validate(&folvar_attr_variant(base.clone(), folvar::ALL), "attribution, all");
        for (name, bit) in lean::NAMES {
            let s = mesh_shader_source(feat::ALL | bit);
            assert!(s.len() < base.len(), "{name} cuts nothing");
            validate(&s, name);
        }
        for f in [feat::ALL & !(feat::CONTACT | feat::CARSH), feat::ALL & !(feat::CONTACT | feat::CARSH | feat::LAMPS | feat::LSHAD | feat::SPOT | feat::TLMASK), feat::CSM, feat::CSM | feat::LAMPS | feat::LAMPTEX] {
            validate(&mesh_shader_source(f | lean::ALL), &format!("{f:#x} lean"));
        }
        assert_eq!(lean::ALL & feat::ALL, 0, "the lean cuts' bits are above the parts'");
    }

    /// TEST GLUE (E23-LOWRES): the sets the glue builds validate: an item's set without the lamps' loop that reads the reduced-size
    /// light (with and without the spots), and the light pass's module (the lamps without the masks)
    #[test]
    fn the_lamp_low_sets_validate() {
        for f in [feat::ALL & !(feat::LAMPS | feat::LSHAD), feat::ALL & !(feat::LAMPS | feat::LSHAD | feat::SPOT | feat::TLMASK), feat::LAMPS | feat::LSHAD | feat::LAMPTEX, feat::LAMPS | feat::LAMPTEX] {
            let s = mesh_shader_source(f);
            assert_eq!(s.contains("lamp_low_fetch(in.clip.xy"), f & feat::LAMPS == 0, "{f:#x}");
            let module = naga::front::wgsl::parse_str(&s).unwrap_or_else(|e| panic!("{f:#x}: {e}"));
            naga::valid::Validator::new(naga::valid::ValidationFlags::all(), naga::valid::Capabilities::all()).validate(&module).unwrap_or_else(|e| panic!("{f:#x}: {e:?}"));
        }
        assert!(!mesh_shader_source(feat::ALL & !feat::LAMPTEX).contains("lamp_low"));
    }

    /// TEST GLUE (MONACO-LAMPS): every shader-text bit of `NFS_ML_ATTR` patches the full shader (and the view the original's) and
    /// validates.
    #[test]
    fn the_monaco_lamps_variants_validate() {
        let base = mesh_shader_source(feat::ALL);
        let shader_bits = [ml_attr::LAMPS_RUN0, ml_attr::LSHAD_NEVER, ml_attr::SPOTS_RUN0, ml_attr::VIEW, ml_attr::NO_CONE_EXIT];
        for attr in (1..512u32).filter(|a| a & (ml_attr::NO_LAMP_MAPS | ml_attr::NO_SPOT_MAP | ml_attr::TL_BOTH) == 0) {
            let s = monaco_lamps_variant(base.clone(), attr);
            assert!(shader_bits.iter().all(|&b| attr & b == 0 || monaco_lamps_variant(base.clone(), b) != base), "{attr} patched nothing");
            let module = naga::front::wgsl::parse_str(&s).unwrap_or_else(|e| panic!("{attr}: {e}"));
            naga::valid::Validator::new(naga::valid::ValidationFlags::all(), naga::valid::Capabilities::all()).validate(&module).unwrap_or_else(|e| panic!("{attr}: {e:?}"));
        }
        let off = monaco_lamps_variant(mesh_shader_source(0), ml_attr::VIEW);
        assert!(off.contains("ml_kind = 1u;"));
        naga::valid::Validator::new(naga::valid::ValidationFlags::all(), naga::valid::Capabilities::all()).validate(&naga::front::wgsl::parse_str(&off).unwrap()).unwrap();
    }

    /// The size in bytes of the mesh shader's struct `name` (every part in: the layout naga gives it, the one the GPU reads).
    pub(crate) fn mesh_struct_size(name: &str) -> u32 {
        let src = mesh_shader_source(feat::ALL);
        let module = naga::front::wgsl::parse_str(&src).expect("the mesh shader parses");
        let (_, ty) = module.types.iter().find(|(_, t)| t.name.as_deref() == Some(name)).unwrap_or_else(|| panic!("no struct {name}"));
        ty.inner.size(module.to_ctx())
    }

    /// The pieces `probe.wgsl` holds word for word (it is validated on its own, `wgsl.rs` `every_source`), so the probe, the coat
    /// prefilter and the mesh shader read one face table and one SH basis.
    #[test]
    fn the_shared_pieces_are_one() {
        let probe = crate::probe::source();
        assert!(probe.contains(SH_LUMA) && probe.contains(&faces_wgsl()), "the probe is composed of the shader's pieces");
        assert!(crate::coat::source().contains(&faces_wgsl()));
        assert!(crate::gpu::shadow_source().contains(OBJECT_WGSL) && mesh_shader_source(0).contains(OBJECT_WGSL));
    }

    /// `face_of` picks face `i` for `REFL_FACES[i]`'s own direction (the table's order is the pick's), and the emitted table is it.
    #[test]
    fn the_face_table_is_refl_faces() {
        let pick = |d: [f32; 3]| {
            let a = d.map(f32::abs);
            if a[0] >= a[1] && a[0] >= a[2] {
                return if d[0] < 0.0 { 1 } else { 0 };
            }
            if a[2] >= a[1] {
                return if d[2] < 0.0 { 3 } else { 2 };
            }
            if d[1] < 0.0 { 5 } else { 4 }
        };
        let src = faces_wgsl();
        for (i, (fwd, up)) in crate::REFL_FACES.iter().enumerate() {
            assert_eq!(pick(*fwd), i, "face {i}");
            assert!(src.contains(&format!("vec3<f32>({:?}, {:?}, {:?})", fwd[0], fwd[1], fwd[2])), "face {i}'s direction");
            assert!(src.contains(&format!("vec3<f32>({:?}, {:?}, {:?})", up[0], up[1], up[2])), "face {i}'s up");
        }
        assert_eq!(crate::REFL_FACES[4].0, [0.0, 1.0, 0.0], "`NEAR_UP_FACE` (shader.wgsl) is the +Y face");
    }

    /// The emitted sizes and tables are the Rust values (each name once), and the coat's spans are the differences of its alphas.
    #[test]
    fn the_emitted_sizes_and_tables() {
        let src = wgsl_consts();
        for (name, n) in WGSL_SIZES {
            assert_eq!(src.matches(&format!("const {name}: u32 = {n}u;")).count(), 1, "{name}");
        }
        for m in 0..crate::coat::MIP_SPAN.len() {
            let d = crate::coat::MIP_ALPHA[m + 1] - crate::coat::MIP_ALPHA[m];
            assert!((d - crate::coat::MIP_SPAN[m]).abs() < 1e-6, "mip {m}: {d} vs {}", crate::coat::MIP_SPAN[m]);
        }
        assert!(src.contains("const COAT_MIP_ALPHA: array<f32, 5> = array<f32, 5>(0.0, 0.03, 0.08, 0.2, 0.45);"));
        // every globals binding is declared by its name, once
        let shader = include_str!("shader.wgsl");
        for (name, n) in binding::NAMES {
            assert_eq!(src.matches(&format!("const {name}: u32 = {n}u;")).count(), 1, "{name}");
            assert_eq!(shader.matches(&format!("@group(0) @binding({name})")).count(), 1, "{name}");
        }
    }

    /// The values the uniform fills and the shader always used (pinned: a change here is a change of both sides).
    #[test]
    fn the_class_values_are_pinned() {
        assert_eq!([REFL_NONE, REFL_PAINT, REFL_GLASS, REFL_WATER, REFL_WET_ROAD, REFL_SKID], [0.0, 1.0, 2.0, 3.0, 4.0, 5.0]);
        assert_eq!([RECV_NONE, RECV_CAR, RECV_TRACK, RECV_DECAL], [0.0, 1.0, 2.0, 3.0]);
        assert_eq!([ROLE_OPAQUE, ROLE_EFFECT, ROLE_SKY], [0.0, 1.0, 2.0]);
        assert_eq!([SOFT_FADE_ALPHA, SOFT_FADE_BLACK, SOFT_FADE_WHITE], [0.0, 1.0, 2.0]);
        assert_eq!([PART_LIT, PART_LIT_WORLD], [2.0, 3.0]);
        assert_eq!([SHADOW_SUN, SHADOW_MOON, SHADOW_FOCUS], [0.0, 2.0, 3.0]);
        assert_eq!(feat::ALL, (1 << 19) - 1, "the parts' bits are 0..18, each once");
        assert_eq!(CASCADE_BLEND_START + CASCADE_BLEND, 1.0);
    }
}
