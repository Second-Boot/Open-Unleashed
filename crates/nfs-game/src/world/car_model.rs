//! The GPU-resident car model: its parts, wheels, driver and light blocks, LOD passes and key animations (a move out of the parent module, no logic changed).

use super::*;

mod live;
pub use live::*;

mod aerial;
mod morph;
use morph::*;
mod load;
mod passes;
mod bodies;
mod draw;
pub use load::*;
pub use passes::*;
pub use bodies::*;

/// GPU-resident car model at one LOD, split into body parts (with their pivots applied) and
/// wheels (kept separate so they can spin/steer). Model space (RE/notes/car-model.md §3) is
/// +Y up, −Z front, +X left; `MODEL_TO_BODY` rotates it into the physics body frame (+Z forward).
///
/// `Clone` is cheap: every field but the GPU ids (`MeshId`/`MaterialId`/`TextureId`, plain indices)
/// is small metadata or a `Vec` of them — no GPU memory is duplicated by cloning alone. Used by
/// [`Self::instantiate`].
#[derive(Clone)]
pub struct CarModel {
    /// The model's scale in its render matrix: 1, or **0.4** for a `.TINYCAR` (`[0x5B37C8]`, the
    /// scale 0x4433D2 builds into the car's matrix through 0x539B30)
    pub scale: f32,
    /// A mirrored race (`[0x65742C]`, the race option `MIRROR`): the car draw 0x4433A1…0x4433F8
    /// builds the model's x scale as `−m·s` with `m = −1` there (0x44339B) — the model flipped
    /// back across the body's x, so under the mirrored view a car still reads the right way round
    /// (plates, the driver's side) — and slot 9 negates the steer channels 1 / 2 `.y` (0x438471).
    pub mirror: bool,
    /// A front-end room model (`CarAssets::front_end_room`): its rotation channels are only the
    /// ones its room writes (0x443F30). Slot 9 (0x438440) runs its race half — which, among
    /// others, sets channel 5 from the steer and copies channels 1…4 into **18…21**
    /// (0x438669…0x438726) — only while the front-end global `[0x65B928]` is clear (0x43845B
    /// `jne 0x438751`), and the draw takes every channel from the model (0x43C98A…0x43C9B0,
    /// 0x443F10(n)). So in a room channels 5 and 18…21 are read like any other, not from the
    /// caller's steer / roll — the track room's `trackwall` turns `Panel1a` / `Panel2a` on 20 / 21.
    pub front_end: bool,
    pub body: Vec<(MeshId, MaterialId, Mat4)>,
    /// Each material's `R3DLightLayer` parameters (`RE/notes/lighting.md` §6) — every shipped car
    /// material has them.
    material_light: MaterialMap<nfs_formats::crp::LayerLight>,
    /// The materials whose render method takes the shadow projector (layer class 0x8102,
    /// `R3DShadowMapTextureLayer`).
    shadowed: MaterialSet,
    /// The meshes each **model animation** morphs (`Base+77`, index 1…7), with every frame's
    /// positions: 1 the convertible's roof, 2 the `SpoilerW` wing, 3 the wipers, 4 / 5 / 6 the
    /// driver's right arm, left arm and body, 7 the aerial (`anims` example over every car).
    morph: [Vec<MorphPart>; ANIMS],
    /// `0x438190(n)`: animation `n`'s length in frames, 0 for a car without it
    anim_length: [u32; ANIMS],
    /// the time each animation was last set to (0x4380D0), so an unchanged one is not re-uploaded
    anim_time: [f32; ANIMS],
    roof_state: i32,
    driver: DriverAnim,
    /// the `{frame, next, frac}` each animation's meshes were last blended to
    blended: [Option<(usize, usize, f32)>; ANIMS],
    /// The **rotation channel** of each `body` entry — the article's `Base+75`, 0 for a part that
    /// never moves (`car-model.md`). `R3DCarLOD::draw` picks it at 0x43C98A and turns
    /// `channel_turns[n]` into `Rx·Ry·Rz` about the part's own origin.
    body_channel: Vec<u8>,
    /// ENHANCEMENT E52 (FE-WALLSEAM): each `body` entry's stretch along its own height (1.0 for none; empty for every model but the
    /// track room's `trackwall`), from [`wall_seam_stretch`]. Applied by the draw only while [`Self::seam_closed`].
    seam_stretch: Vec<f32>,
    /// ENHANCEMENT E52: close the seams between the picture wall's panels (the app sets it each frame from the switch; false = the
    /// original's panels)
    pub seam_closed: bool,
    /// The **draw order** of each `body` entry — its article's place in its LOD's part list after
    /// 0x43C1B0's sort. 0x43C1B0 lists a LOD's parts as `{article, lod, Base+70}` in file order and
    /// `std::sort`s them by the byte at `+8`, signed, `a < b` (0x43C35B → 0x43E710 / 0x43E910 /
    /// 0x43EA20, `cmp bl, cl` / `jge`), and `R3DCarLOD::draw` 0x43C830 walks them in that order
    /// (the `lod_list` of the car's load, sorted by [`nfs_formats::stl_sort::vc6_sort`]). On the
    /// 993 the wheels are 0x0A and the wheel shadows, the `Shadow.fsh` quads over the wheels'
    /// outer faces, 0x0B — drawn after the wheel they darken.
    body_order: Vec<u32>,
    /// Each `body` entry's LOD and pass bytes ([`PartInfo`]): the model holds **every** LOD, and
    /// the car draw 0x444E00 picks per pass which one a part is drawn from ([`CarPass`]).
    body_info: Vec<PartInfo>,
    /// PORT-DEVIATION D71: the LODs (bit `l − 1`) that hold a `.TINYCAR` aerial part (article type 0x3A, `Ant`) and,
    /// per `body` entry, whether it is one. The shipped CRPs carry the aerial only at LODs 2…4; the exe's own three
    /// car-detail tiers (bias 0x5CD5B8 = 3, 3, 2) always draw one of those, the two finer tiers `nfs5.dll` adds (LODs
    /// 0/1) and the coarsest (LODs 5+) do not have it. The port draws the nearest LOD's aerial at those too.
    aerial_lods: u8,
    body_aerial: Vec<bool>,
    /// PORT-DEVIATION D74: per `body` entry, whether it is the moving wing (article type 6, `SpoilerW*`); empty = the race draws
    /// the garage model's (LOD 1) own wing (a front-end room, or a car without the wing at both LODs).
    body_wing: Vec<bool>,
    /// `R3DCarLOD+0x10` of each LOD 1…7 — how many parts 0x43C1B0 listed for it (the admitted
    /// articles with a `Base` LOD record for that LOD); the LOD pick 0x43A0DC…0x43A117 stops at
    /// the first empty one
    lod_parts: [u32; 7],
    /// `R3DCarLOD+0x14 + 4m` of each LOD: whether a part of it rides translation channel `m`
    /// (`Base+72`, 0x43C66D…0x43C67C) — the gate 0x43E670 writes channel `m` behind
    lod_moves: [[bool; 4]; 7],
    /// `.tpg` `movespoilerextent` → `R3DCar+0x74` (0x441D08), in **turns**: −0.04 on the 996 and
    /// the GT3, −0.08 on the two Boxsters, and absent everywhere else.
    move_spoiler_extent: f32,
    /// `.tpg` `headlightextent` → `R3DCar+0x70` (0x441CF7), in **turns**: 0.19 on the 914, −0.18
    /// on the 928, 0.14 on the 944 — the three Porsches with pop-up headlights, and no others.
    headlight_extent: f32,
    spoiler: ChannelEase,
    headlight: ChannelEase,
    /// `.tpg` `dooraxis` → `R3DCar+0x2B0` (0x441C92), default (0, 1, 0): the axis channels 6 and 7
    /// turn about, x negated for 7 (0x43CA5A…0x43CA7D)
    door_axis: Vec3,
    /// `.tpg` `hoodextent` → `+0x68` (0x441CCC), default **0.15** turn; `trunkextent` → `+0x6C`
    /// (0x441CE6), default **−0.15** — the targets of the two lid easers
    hood_extent: f32,
    trunk_extent: f32,
    /// the lid easers at `car+0x64 + 0x80` (hood) and `+ 0x90` (engine lid) that slot 9 writes
    /// into channels 8 and 9 (0x4387CE…0x43891C)
    hood: ChannelEase,
    trunk: ChannelEase,
    /// `object + 0x2DC + 12n` — three floats a channel, **rotations in turns** about x, y and z
    /// (0x43C9C0 / 0x43C9D7 / 0x43C9F8 each multiply by `[0x5B25CC]` = 360.0 before the
    /// axis-angle build 0x539BD0). Only the x column is used so far: channel **16** is
    /// `MoveSpoiler` and **17** the pop-up `HeadLight`.
    pub channel_turns: [f32; 32],
    /// the same channels' `y` and `z` turns — the wheels' steer and camber, the steering wheel's
    /// and the dial needles' `z`, the siren's `y` (slot 9, `car-model.md` "Slot 9")
    channel_yz: [[f32; 2]; 32],
    /// `nfs5.car +0x2F0…+0x2FC` (the options 0x251…0x254 `.TACH0RPM`, `.TACH1000RPM`,
    /// `.SPEEDO0KM`, `.SPEEDO100KM`, sent at 0x4EF331…0x4EF37B into `carinfo+0x524…+0x530`): the
    /// dash needles' rest angle and scale, in turns
    dash: [f32; 4],
    /// the frame clock the race channels run on, ms (`TIMER_getTicks` is 128 Hz)
    clock_ms: u64,
    /// (pivot in body space, is_front, is_left, parts)
    pub wheels: Vec<CarWheelModel>,
    pub bbox_min: Vec3,
    pub bbox_max: Vec3,
    /// `car+0x3A8 / +0x3AC / +0x3B0`: half the box 0x445090 takes from the LOD-5 object
    /// ([`car_model_box`]), which the front end's blob shadow spans (0x43B471…0x43B5A3). Zero
    /// until a caller that has the assets sets it (the front end's loader, `fe_room_models`).
    pub box_half: Vec3,
    pub wheel_radius: f32,
    pub half_track: f32,
    /// The car's lamps: every glare article's `ef` record and its mirrored copy
    /// (`RE/notes/particles.md` §4).
    pub lights: Vec<CarLight>,
    /// The car's texture pages before any damage, the decals of `<model>D.fsh` / `<model>L.fsh` and
    /// the page textures to rewrite when they change (`RE/notes/car-model.md` §11).
    damage_pages: Vec<nfs_assets::car::TexturePage>,
    damage_patches: Vec<nfs_assets::car::DamagePatch>,
    page_textures: Vec<nfs_renderer::TextureId>,
    /// `R3DCar+0x6A8`: the ten zone values ([`zone_damage`]) the car was last brought up to date
    /// with — 0x438230 compares them exactly every frame (0x438240…0x438259)
    damage_shown: [f32; 10],
    /// the model was loaded for the front end (`[0x65B928]`), not for a race
    fe_car: bool,
    /// the meshes 0x43E390 crushes: every part of an article with `Base+78 & 8` and a `dz` part
    deform: Vec<DeformPart>,
    /// ENHANCEMENT ENH-LIVETEX: the E41 HD pages and the E42 refined meshes kept NEXT TO the originals above (the model's own ids are always
    /// the original's, as master's; the renderer shows a twin while its switch is on), and how to load the car again for a live change
    live: LiveTwins,
    source: Option<std::sync::Arc<CarSource>>,
    /// ISS36-VRAM-LEAK (port-side resource management): every texture, mesh and material this model made itself (its upload, its live
    /// twins, an instance's own damage copies - not the template's it shares), given back by [`Self::release_gpu`]. A clone carries a
    /// copy; only one of the copies may be released while the other is still drawn ([`Self::instantiate`] gives its instance its own).
    pub gpu: nfs_renderer::GpuSet,
}

/// One mesh of a crushable part (0x43E390): its undamaged vertices (`vt#lod`), each vertex's crush
/// vector (`vt#(0x8000|lod)`, `w` 0) and its damage zone (the `dz#lod` list it is in; 255 none).
#[derive(Clone)]
struct DeformPart {
    mesh: MeshId,
    base: Vec<Vertex>,
    /// its mesh's triangle list — kept so [`CarModel::instantiate`] can re-upload a pristine copy
    /// of this part for a traffic/cop car instance without reading the (possibly already crushed)
    /// GPU buffer back
    indices: Vec<u32>,
    delta: Vec<[f32; 3]>,
    zone: Vec<u8>,
    /// The `$n` plane of each vertex's triangle (`{n, d}`, the undamaged surface), empty when the material builds no `$n` op
    /// (`mt+0xC` bit 0x20): what the back-face test 0x449390 reads while the part is crushed ([`plane_vertex_color`])
    planes: Vec<[f32; 4]>,
    /// `part+0x50`: a zone's crush went above half (0x43E584); never cleared
    past_half: bool,
}

impl DeformPart {
    /// The part's vertices for the crush `f` of each zone (0x43E5D4…0x43E617). `tests_planes`: the `$n` stream is bound, so
    /// the triangles are culled by their undamaged planes.
    fn crushed(&self, f: &[f32; 10], tests_planes: bool) -> Vec<Vertex> {
        let mut v = self.base.clone();
        let mut moved = false;
        for (k, out) in v.iter_mut().enumerate() {
            let Some(&k_f) = f.get(self.zone[k] as usize) else { continue };
            let d = self.delta[k];
            moved |= k_f > 0.0;
            out.position = [out.position[0] + k_f * d[0], out.position[1] + k_f * d[1], out.position[2] + k_f * d[2]];
        }
        // an undamaged part's planes are its triangles' own, which the winding cull tests already
        if moved && tests_planes {
            for (out, p) in v.iter_mut().zip(&self.planes) {
                if let Some(c) = plane_vertex_color(*p, out.color[3]) {
                    out.color = c;
                }
            }
        }
        v
    }
}

/// The colour of a crushed vertex that carries its triangle's `$n` plane to the shader (`vs_main`, `plane_culled`): a car's `pr`
/// records have no `df`, so the colour is white and its `rgb` is free. `r` = 8 + the unit normal's octahedral x (a colour never
/// passes 1), `g` its y, `b` the plane's `d`; `a` stays. `None` for a plane of zeroes (nothing to test).
fn plane_vertex_color(p: [f32; 4], alpha: f32) -> Option<[f32; 4]> {
    let n = Vec3::new(p[0], p[1], p[2]).try_normalize()?;
    let s = n.x.abs() + n.y.abs() + n.z.abs();
    let (x, y) = (n.x / s, n.y / s);
    let sign = |v: f32| if v < 0.0 { -1.0 } else { 1.0 };
    let (x, y) = if n.z < 0.0 { ((1.0 - y.abs()) * sign(x), (1.0 - x.abs()) * sign(y)) } else { (x, y) };
    Some([8.0 + x, y, p[3], alpha])
}

/// The planes of a mesh's own triangles, one per vertex, as `$n` holds them (`n` out of the front face, `n · p = d`) - for the refined
/// siblings (ENHANCEMENT E42), which have no stream of their own.
fn own_planes(m: &MeshData) -> Vec<[f32; 4]> {
    let mut out = vec![[0.0; 4]; m.vertices.len()];
    for t in m.indices.chunks_exact(3) {
        let p = |k: usize| Vec3::from(m.vertices[t[k] as usize].position);
        // the emitted triangle is counter-clockwise from its front
        let n = (p(1) - p(0)).cross(p(2) - p(0)).normalize_or_zero();
        for &i in t {
            out[i as usize] = [n.x, n.y, n.z, n.dot(p(0))];
        }
    }
    out
}

/// `0x5B35AC` / `0x5B35D4`: the caps 0x4382E0 puts on each zone's damage, × 100 — every zone 1 on
/// a car the camera does not follow, and on the one it does (`carInfo+0x520 == 0x465D80(0)`, with
/// slot 0's view non-zero or `[0x627F43] & 8` — any view) **0** on zones 3, 7 and 8, the sides and
/// the roof.
const ZONE_CAP: [f32; 10] = [1.0; 10];
const OWN_ZONE_CAP: [f32; 10] = [1.0, 1.0, 1.0, 0.0, 1.0, 1.0, 1.0, 0.0, 0.0, 1.0];

/// **0x4382E0(zone)**: the zone's damage `car+0x4E4 + 4·zone` capped at `100 · cap` — `fst` of the
/// cap to a float, then the smaller (0x43831F…0x43837A, `test ah, 1`).
pub fn zone_damage(damage: &[f32; 10], own_car: bool) -> [f32; 10] {
    let caps = if own_car { OWN_ZONE_CAP } else { ZONE_CAP };
    std::array::from_fn(|z| {
        let cap = caps[z] * 100.0;
        if cap < damage[z] { cap } else { damage[z] }
    })
}

/// A lamp's `ef` record (`RE/notes/particles.md` §4), in the body frame.
#[derive(Debug, Clone, Copy)]
pub struct CarLight {
    /// `L+0x00`, the lamp's centre
    pub position: Vec3,
    /// `L+0x10` / `L+0x20`, its two half-axes
    pub axis1: Vec3,
    pub axis2: Vec3,
    /// `L+0x30`, the way it shines
    pub facing: Vec3,
    /// `L+0x40` / `L+0x44`, the two sprites' ARGB colours
    pub colour: [u32; 2],
    /// `L+0x4C`: 0 headlight, 1 brake, 2 reverse, 3 indicator, 4 glint (the 0x5CD73C row)
    pub kind: u8,
    /// the lamp slot `car+0x2D4[slot]` that switches it (0x443660)
    pub slot: u8,
    /// `L+0x4F`: the headlight that also throws the night beam 0x43D4F0
    pub night: bool,
    /// The article's own frame, model space (column form): its `tr` part for the LOD being drawn
    /// (0x59F220 looks up `"tr"` + `[this+8]`, 0x43D8FB…0x43D907), identity when it has none. The
    /// mirrored copy's is that matrix with its rotation transposed and its translation's x
    /// negated (0x43DB5B…0x43DC0D).
    pub frame: Mat4,
    /// The rotation channel turning the lamp inside that frame (0 = none): the article's
    /// `Base+0x4B` for the primary (0x43D943), `L+0x4D` for the mirrored copy (0x43DC36) — both
    /// only when the article has a `tr` and `Base+0x4B` is non-zero (0x43D94A / 0x43DC30).
    pub channel: u8,
}

/// Model animations are numbered 1…7 in the shipped cars; slot 0 is unused.
const ANIMS: usize = 8;

/// A multiplicative hash for the per-item material lookups ([`CarModel::draw_items_block`],
/// [`CarModel::apply_projector`]): a `MaterialId` is a small `u32`, and SipHash on it for every item of
/// every car every frame was the cost. Lookups only — nothing iterates these tables, so the order
/// a hasher gives is never seen.
#[derive(Default, Clone, Copy)]
struct IdHasher(u64);

impl std::hash::Hasher for IdHasher {
    fn finish(&self) -> u64 {
        self.0
    }
    fn write(&mut self, bytes: &[u8]) {
        for &b in bytes {
            self.0 = (self.0.rotate_left(5) ^ b as u64).wrapping_mul(0x9E37_79B9_7F4A_7C15);
        }
    }
    fn write_u32(&mut self, n: u32) {
        self.0 = (n as u64).wrapping_mul(0x9E37_79B9_7F4A_7C15);
    }
}

type IdBuild = std::hash::BuildHasherDefault<IdHasher>;
type MaterialMap<V> = HashMap<MaterialId, V, IdBuild>;
type MaterialSet = std::collections::HashSet<MaterialId, IdBuild>;

/// How a car is posed for one draw: its model-to-world matrix, the wheel spin, the steer and roll
/// channels and the suspension's travel ([`CarModel::draw_items`]).
#[derive(Clone, Copy, Debug)]
pub struct CarPose {
    pub car_to_world: Mat4,
    pub wheel_spin: [f32; 4],
    pub steer: [f32; 2],
    pub roll: [f32; 4],
    pub travel: [f32; 4],
}

impl CarPose {
    /// The car at rest: no spin, steer, roll or travel (the front end's room and showroom cars).
    pub fn still(car_to_world: Mat4) -> Self {
        Self { car_to_world, wheel_spin: [0.0; 4], steer: [0.0; 2], roll: [0.0; 4], travel: [0.0; 4] }
    }
}

/// The two work buffers of one [`CarModel::draw_items_into`]: a pass's items with their
/// `body_order` keys, and the `(key, index)` pairs sorted to put them in the original's order.
#[derive(Default)]
pub struct DrawScratch {
    /// `(sweep, place)` keyed items: [`sweep_key`]
    items: Vec<(u64, DrawItem)>,
    order: Vec<(u64, u32)>,
}

/// A part's key in one `R3DCarLOD::draw` call: its sweep ([`PartInfo::late`], 0x43CD24…0x43CD2E) above its place in the
/// LOD's sorted list, so the second sweep's meshes follow every mesh of the first, each sweep in the list's order.
fn sweep_key(late: bool, place: u32) -> u64 {
    (late as u64) << 32 | place as u64
}

thread_local! {
    /// [`CarModel::draw_items`]' buffers: the draw runs on one thread and does not nest.
    static DRAW_SCRATCH: std::cell::RefCell<DrawScratch> = std::cell::RefCell::new(DrawScratch::default());
}

/// The steering wheel's travel, `±4.5 / 23` of a turn (`.z = ch1.y + ch2.y` within it,
/// 0x43858F…0x4385FB; the frame index is `23·ch5.z + 4.5`, 0x438C4F…0x438C6B).
const STEERING_WHEEL_LIMIT: f32 = 4.5 / 23.0;

/// One of slot 9's eight keyframe players, `R3DCar+0x484 + 0x1C·n` (0x438B66…0x438C3D) — player
/// `n` drives animation `n`: `{count, table, start, duration, frame, next, frac}`.
#[derive(Debug, Clone, Copy, Default)]
pub(super) struct KeyPlayer {
    table: &'static [u32],
    start_ms: u64,
    duration_ms: u64,
    pub(super) frame: u32,
    pub(super) next: u32,
    pub(super) frac: f32,
}

impl KeyPlayer {
    pub(super) fn active(&self) -> bool {
        !self.table.is_empty()
    }

    /// A gesture starting now: frame and next are the table's first two when it has two
    /// (0x438DF1…0x438E18), the fraction 0.
    pub(super) fn start(&mut self, table: &'static [u32], now: u64, duration_ms: u64) {
        self.table = table;
        self.start_ms = now;
        self.duration_ms = duration_ms;
        if table.len() > 1 {
            self.frame = table[0];
            self.next = table[1];
        }
        self.frac = 0.0;
    }

    /// 0x438B73…0x438C30: while the elapsed time is under the duration, `p = elapsed / duration ·
    /// (count − 1)`, the frame `table[fistp(p − 0.5)]`, the next `table[fistp(p + 0.5)]` and the
    /// fraction `p − fistp(p − 0.5)`; past it the player stops, its last frame kept.
    pub(super) fn step(&mut self, now: u64) {
        if !self.active() {
            return;
        }
        let elapsed = now.saturating_sub(self.start_ms);
        if elapsed >= self.duration_ms {
            self.table = &[];
            return;
        }
        let p = elapsed as f32 / self.duration_ms as f32 * (self.table.len() as f32 - 1.0);
        let i = (p - 0.5).round_ties_even().max(0.0) as usize;
        let j = (p + 0.5).round_ties_even().max(0.0) as usize;
        self.frame = self.table[i.min(self.table.len() - 1)];
        self.next = self.table[j.min(self.table.len() - 1)];
        self.frac = p - i as f32;
    }
}

/// The right arm's gear-change gestures, by the steering frame 0…9 (`0x5CD3AC`…`0x5CD4C0`, the
/// ten `{count, table}` pairs 0x438CD1…0x438D42 builds): from the wheel out to the lever's frames
/// 10…15 and back.
pub(super) const GEAR_GESTURES: [&[u32]; 10] = [
    &[0, 10, 11, 12, 14, 15, 14, 12, 11, 10, 0],
    &[1, 10, 11, 12, 14, 15, 14, 12, 11, 10, 1],
    &[2, 11, 12, 14, 15, 14, 12, 11, 2],
    &[3, 11, 12, 14, 15, 14, 12, 11, 3],
    &[4, 12, 14, 15, 14, 12, 4],
    &[5, 12, 14, 15, 14, 12, 5],
    &[6, 13, 15, 13, 6],
    &[7, 13, 15, 13, 7],
    &[8, 13, 15, 13, 8],
    &[9, 13, 15, 13, 9],
];

/// The **horn's**, three frames each (`0x5CD2BC` pressing, `0x5CD334` letting go, 12 bytes apart,
/// 0x438EB0…0x438F85): the right hand to the wheel's hub at 16…18 and the held frame 19. What drives
/// them is `car+0xD86` (0x438E3A), the **horn** button (bit 1 of `[0x5E9664]`, `physics.md` §8); the
/// handbrake `car+0xD85` never reaches the driver (ISS30, `REFERENCE-2026-12-13-ISS30.md`). Until
/// then these were named for the handbrake and the port fed them `car+0xD85`: Space sent the hand to the hub.
pub(super) const HORN_ON: [[u32; 3]; 10] =
    [[0, 16, 19], [1, 16, 19], [2, 16, 19], [3, 16, 19], [4, 16, 19], [5, 17, 19], [6, 17, 19], [7, 18, 19], [8, 18, 19], [9, 18, 19]];
pub(super) const HORN_OFF: [[u32; 3]; 10] =
    [[19, 16, 0], [19, 16, 1], [19, 16, 2], [19, 16, 3], [19, 16, 4], [19, 17, 5], [19, 17, 6], [19, 18, 7], [19, 18, 8], [19, 18, 9]];

/// The body's turn to look back, by the body frame 0…4 (`0x5CD568` into reverse, `0x5CD590` out
/// of it, `{count, table}` pairs, 0x43914F / 0x4391A3): toward frame 7 and back.
pub(super) const REVERSE_ON: [&[u32]; 5] = [&[0, 1, 2, 6, 7], &[1, 2, 6, 7], &[2, 6, 7], &[3, 6, 7], &[4, 6, 7]];
pub(super) const REVERSE_OFF: [&[u32]; 5] = [&[7, 6, 2, 1, 0], &[7, 6, 2, 1], &[7, 6, 2], &[7, 6, 3], &[7, 6, 4]];

/// What slot 9's driver half reads off the car each frame (0x438B2C…0x439352).
#[derive(Debug, Clone, Copy, Default)]
pub struct DriverInputs {
    /// `[0x6197C4]`, the car detail (`CARDETAIL`, 0x44EF80…0x44EFA7): under 1 the driver is posed,
    /// not animated
    pub detail: u8,
    /// channel 5's `.z`: `ch1.y + ch2.y` — the two front wheels' `+0xB4` steering values over 216,
    /// negated in a mirrored race (0x438461…0x4384EB) — clamped to ±4.5/23 (0x4385AF…0x4385EB)
    pub wheel_turns: f32,
    /// `car+0xD84`, the shift timer (ticks)
    pub shift_timer: u32,
    /// `car+0xB50 == 0` and neither pause flag (`[0x606A90]`, `[0x606A98]`) set (0x438CA0…0x438CC2)
    pub racing: bool,
    /// `car+0xD86`: the **horn** button (bit 1 of the packet), not the handbrake (`car+0xD85`)
    pub horn: bool,
    /// `car+0xD82 == 0`
    pub reverse: bool,
    /// `car+0xE04` / `+0xE08`, the filtered longitudinal and lateral accelerations
    pub long_acc: f32,
    pub lat_acc: f32,
}

#[derive(Debug, Clone, Copy, Default)]
struct DriverAnim {
    clock_ms: u64,
    players: [KeyPlayer; ANIMS],
    /// `R3DCar+0x564` / `+0x566`: the horn and reverse states the gestures were last started for
    horn: bool,
    reverse: bool,
}

/// One `{start, duration, from, to}` easer — the 16-byte record the original keeps per channel at
/// `object+0x64 + 16n` (`car-model.md`), with the clock kept as elapsed rather than a start tick.
///
/// The original's clock here is **`GetTickCount`** (the thunk 0x53BFD0, called at 0x43894B, 0x438974,
/// 0x4389ED, 0x438A0D, 0x438A50, 0x438A6E for the wing): `elapsed = GetTickCount() − start`, whole
/// wall-clock milliseconds, no clamp, no pause — so `dt_ms` is the real time since the last frame in
/// whole ms with the fraction carried (`open-unleashed` `fe_step_ms`), which sums to the same
/// `elapsed` a millisecond counter read every frame gives.
#[derive(Debug, Clone, Copy, Default)]
struct ChannelEase {
    from: f32,
    to: f32,
    elapsed: u32,
    duration: u32,
}

impl ChannelEase {
    /// Slot 9's wing easer (0x43892B…0x438AD1, `CarModel::update_animation`): advance, re-arm when
    /// the speed gate holds and the travel is over, and answer animation 2's value.
    fn wing_step(&mut self, dt_ms: u32, speed_mps: f32, len: f32) -> f32 {
        let e = self;
        if e.elapsed < e.duration {
            e.elapsed = e.elapsed.saturating_add(dt_ms);
        }
        let want = if speed_mps > 22.222 {
            Some(len)
        } else if speed_mps < 13.889 {
            Some(0.0)
        } else {
            None
        };
        if let Some(want) = want
            && e.elapsed >= e.duration
        {
            // 0x438970…0x4389CC: the travel's current value becomes the new start
            e.from = e.to;
            e.to = want;
            e.elapsed = 0;
            e.duration = 2000;
        }
        if e.duration == 0 || e.elapsed >= e.duration {
            e.to
        } else {
            e.from + (e.to - e.from) * (e.elapsed as f32 / e.duration as f32)
        }
    }

    /// Slot 6's headlight easer (0x43950E…0x439620): a 1000 ms travel toward the lamp bit; the
    /// ramp's value 0…1.
    fn lamp_step(&mut self, dt_ms: u32, on: bool) -> f32 {
        let e = self;
        let want = if on { 1.0 } else { 0.0 };
        if e.elapsed < e.duration {
            e.elapsed = e.elapsed.saturating_add(dt_ms);
        } else if e.to != want {
            e.from = e.to;
            e.to = want;
            e.elapsed = 0;
            e.duration = 1000;
        }
        let t = if e.duration == 0 { 1.0 } else { (e.elapsed as f32 / e.duration as f32).min(1.0) };
        e.from + (e.to - e.from) * t
    }
}

/// Channel 22 `.y`, the siren's glare (0x43872C…0x43874C): `TIMER_getTicks()` (0x53C2E0 → `[0x6B7C7C]`,
/// the 128 Hz counter of the timer thread, `timing.md` §4 — it runs on through a pause) × `[0x5B273C]` =
/// 1/128, a turn a second; `clock_ms` is the model's real-time clock in ms.
fn siren_turn(clock_ms: u64) -> f32 {
    let clock = (clock_ms * 128 / 1000) as u32;
    (clock as f32 * 0.007_812_5).fract()
}

/// One float key out of a `.tpg` `[header]`, `default` when absent.
fn tpg_f32_or(tpg: &nfs_formats::ini::Ini, key: &str, default: f32) -> f32 {
    tpg.section("header").and_then(|h| h.get_f32_list(key)).and_then(|v| v.first().copied()).unwrap_or(default)
}

/// One float key out of a `.tpg` `[header]`, 0.0 when absent.
fn tpg_f32(tpg: &nfs_formats::ini::Ini, key: &str) -> f32 {
    tpg.section("header").and_then(|h| h.get_f32_list(key)).and_then(|v| v.first().copied()).unwrap_or(0.0)
}

#[derive(Clone)]
pub struct CarWheelModel {
    pub pivot: Vec3,
    pub is_front: bool,
    pub is_left: bool,
    /// The article's `Base+75` rotation channel. Every wheel-typed article of every shipped car is
    /// bound to **1…4** — the wheels that spin — or to **18…21**, the tread that takes the steer
    /// but not the spin, because 0x438669…0x438726 copy channels 1…4 into 18…21 with `.x` cleared
    /// (`cargo run -p nfs-formats --example rotchan`).
    pub channel: u8,
    /// the article's place in its LOD's sorted part list (see `CarModel::body_order`)
    pub order: u32,
    /// the LOD these parts are and the article's pass bytes
    pub info: PartInfo,
    pub parts: Vec<(MeshId, MaterialId, Mat4)>,
    /// each of `parts`: drawn in 0x43C830's second sweep ([`PartInfo::late`])
    pub late: Vec<bool>,
}

/// What the car draw needs of one article's `Base` record to place a part in a pass.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct PartInfo {
    /// the LOD (1…7) the part's primitives belong to
    pub lod: u8,
    /// `Base+78`, the pass bits: `R3DCarLOD::draw` 0x43C830 draws the part in a call whose mask
    /// meets it, `Base+78 & mask & 0xF0` (0x43C8DF…0x43C8E9)
    pub mask: u8,
    /// `Base+81`: the part takes part in a call with the flag argument set (0x43C8C7)
    pub inside: bool,
    /// `Base+82`: the part stays out of a call without it (0x43C8D4) — the driver's hands
    pub inside_only: bool,
    /// `Base+72`, the translation channel, −1 for none (0x43C945)
    pub move_channel: i8,
    /// The mesh is drawn in `R3DCarLOD::draw`'s **second sweep**: 0x43C830 walks the pass's part list twice
    /// (0x43CD24…0x43CD2E), the first time drawing each part's primitives whose `pr` flags bit 0 is clear, the second
    /// time only the parts whose `Base` flags bit 0 is set (`[part+0x4C]`, the `Base` record 0x43C7D0 hands the list
    /// builder at 0x43C41B…0x43C424; tested 0x43C89C…0x43C8A6) and of them the primitives with the bit set
    /// (0x43CB55…0x43CB62). The shipped cars mark their glass so (`Body`, `DoorWindow`, `Roof` …; `latesweep` example):
    /// it is drawn after every opaque part of the pass, so its depth writes hide nothing behind it.
    pub late: bool,
}

impl PartInfo {
    /// Whether 0x43C830 draws this part in `pass` (0x43C8AC…0x43C8E9).
    pub fn in_pass(&self, pass: &CarPass) -> bool {
        self.lod == pass.lod && self.mask & pass.mask & 0xF0 != 0 && if pass.flag { self.inside } else { !self.inside_only }
    }

    /// The sweep of 0x43C830 a mesh of this part is drawn in ([`Self::late`]): `Some(false)` the first, `Some(true)` the second,
    /// `None` never — a primitive with the `pr` bit in a part without the `Base` bit is skipped by both (0x43C8A6 /
    /// 0x43CB62; no shipped car has one). `part_late` is the `Base` flags bit 0, `prim_flags` the mesh's `pr` flags.
    pub fn sweep(part_late: bool, prim_flags: u16) -> Option<bool> {
        match (prim_flags & 1 != 0, part_late) {
            (false, _) => Some(false),
            (true, true) => Some(true),
            (true, false) => None,
        }
    }
}

/// ENHANCEMENT E52 (FE-WALLSEAM): how much longer each part of the track room's picture wall is drawn so that its panels meet.
/// The wall's twelve prism panels (`Panel1a…12a`, rotation channels 20…31) sit at `tr` heights 0.2069…0.2076 apart while a face is
/// 0.2065 high (`examples/wallseam.rs`: gaps 0.0004…0.0011), so the empty strip between two of them shows the dark box behind as a
/// thin seam, more of them the bigger the window. Each panel gets the stretch (along its own height, about its own origin)
/// `1 + e / half`, `e` = half the larger gap to its neighbours plus [`SEAM_HAIR`], so neighbours meet and overlap by a hair; the
/// photo's mapping moves by under half a row of its 16. `body` is the model's parts, `channel` their rotation channels and `half`
/// the largest `|y|` of each mesh; 1.0 for a part that is no panel.
fn wall_seam_stretch(body: &[(MeshId, MaterialId, Mat4)], channel: &[u8], half: &[f32]) -> Vec<f32> {
    let mut out = vec![1.0f32; body.len()];
    // the panels' distinct heights `(ty, half)`, top first
    let mut rows: Vec<(f32, f32)> = Vec::new();
    for (i, part) in body.iter().enumerate() {
        if !(20..=31).contains(&channel.get(i).copied().unwrap_or(0)) {
            continue;
        }
        let (ty, h) = (part.2.w_axis.y, half.get(i).copied().unwrap_or(0.0));
        match rows.iter_mut().find(|r| (r.0 - ty).abs() < 1e-4) {
            Some(r) => r.1 = r.1.max(h),
            None => rows.push((ty, h)),
        }
    }
    rows.sort_by(|a, b| b.0.total_cmp(&a.0));
    for (i, part) in body.iter().enumerate() {
        if !(20..=31).contains(&channel.get(i).copied().unwrap_or(0)) {
            continue;
        }
        let Some(k) = rows.iter().position(|r| (r.0 - part.2.w_axis.y).abs() < 1e-4) else { continue };
        let (ty, h) = rows[k];
        if h <= 0.0 {
            continue;
        }
        // the empty strip to the panel above (its bottom to this top) and below (this bottom to its top)
        let up = if k > 0 { rows[k - 1].0 - rows[k - 1].1 - (ty + h) } else { 0.0 };
        let down = rows.get(k + 1).map_or(0.0, |n| ty - h - (n.0 + n.1));
        let e = up.max(down).max(0.0) / 2.0 + SEAM_HAIR;
        out[i] = 1.0 + e / h;
    }
    out
}

/// ENHANCEMENT E52: how far (model units) a panel reaches past the middle of the gap, so the two neighbours overlap by twice this
/// (0.0004, about a fifth of a pixel of the biggest wall in a 2560-wide window).
const SEAM_HAIR: f32 = 0.0002;

/// What a car's reflection passes draw with, set per race.
#[derive(Debug, Clone, Copy, Default)]
pub struct CarEnv {
    /// `R3DSpecularTextureLayer`'s three textures, `[0x6115CC]+0xDC…+0xE4` — [`car_specular_maps`]:
    /// `SPC1…3` in a race, `FEDU` / `FE  ` / `FESH` in the front end (0x441AF1). (history: `game-history.md` §10.2)
    pub specular: [Option<nfs_renderer::TextureId>; 3],
    /// `[0x6197F8]` has bit 2 — `Graphics.CarChrome` ≥ Medium (0x44EF3A / 0x44EF5D) — so the
    /// `CarExtEnv` / `CarExtEnvNS` passes of mask 2 are built (`lighting.md` §5.3)
    pub chrome_passes: bool,
    /// Give each material its `Rs` block's depth bias (Thrash 0x18, `mt+276`) — set for the race,
    /// whose view's depth scale is read (the view's near and the camera object's far 700,
    /// `thrash.md` §6); the front end's 3D view's planes are not read, so its cars keep 0 there.
    pub rs_bias: bool,
}

/// The load options of [`CarModel::upload_with_env`]; [`Default`] is the plain front-end upload
/// of [`CarModel::upload`].
#[derive(Debug, Clone, Copy, Default)]
pub struct CarUpload {
    /// The specular layer's three textures and whether the option word builds the `CarExtEnv`
    /// passes ([`CarEnv`]).
    pub env: CarEnv,
    /// The track is a night one (the model's style reads it).
    pub night: bool,
    /// In a race, the car's `.CABRIODOWN` option for slot 19's roof line
    /// ([`nfs_assets::car::CarStyle::apply_race_roof`]); `None` in the front end, whose branch
    /// (0x43B003) does not take it.
    pub race_roof: Option<u32>,
    /// The `.tpg` entry test's `testdrive` context — `Some(Factory Driver mission)` on `skidpad`,
    /// `None` elsewhere ([`nfs_assets::car::CarStyle::skidpad`]).
    pub skidpad: Option<bool>,
}

/// A race car's pixel pages are read only for the pages a damage patch lands on
/// ([`CarModel::update_damage`], [`CarModel::instantiate`]); `blit_page` is the front-end rooms' —
/// so in a race the other pages' pixels (on the GPU already) are not kept, in the model or in every
/// instance cloned from it.
fn race_damage_pages(pages: Vec<nfs_assets::car::TexturePage>, damage_patches: &[nfs_assets::car::DamagePatch], race: bool) -> Vec<nfs_assets::car::TexturePage> {
    if race {
        let touched: std::collections::HashSet<usize> = damage_patches.iter().map(|p| p.page).collect();
        pages.into_iter().enumerate().map(|(i, mut p)| {
            if !touched.contains(&i) {
                p.rgba = Vec::new();
            }
            p
        }).collect()
    } else {
        pages
    }
}

pub const MODEL_TO_BODY: Mat4 = Mat4::from_cols(
    glam::Vec4::new(-1.0, 0.0, 0.0, 0.0),
    glam::Vec4::new(0.0, 1.0, 0.0, 0.0),
    glam::Vec4::new(0.0, 0.0, -1.0, 0.0),
    glam::Vec4::new(0.0, 0.0, 0.0, 1.0),
);

impl CarModel {
    pub fn upload(r: &mut Renderer, car: &CarAssets, paths: &nfs_assets::GamePaths, lod: u8, paint: impl Into<nfs_assets::car::Paint>) -> anyhow::Result<Self> {
        Self::upload_with_env(r, car, paths, lod, paint, CarUpload::default())
    }

    /// `opts`: the environment, the night flag, the race roof and the skid-pad context
    /// ([`CarUpload`]).
    pub fn upload_with_env(r: &mut Renderer, car: &CarAssets, paths: &nfs_assets::GamePaths, lod: u8, paint: impl Into<nfs_assets::car::Paint>, opts: CarUpload) -> anyhow::Result<Self> {
        // ENHANCEMENT ENH-LIVETEX: the twins (E41 pages, E42 meshes) the switches ask for are built next to the originals
        static NEXT_SOURCE: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(1);
        let paint: nfs_assets::car::Paint = paint.into();
        let want = LiveWant { e41: r.enhancements().level(nfs_renderer::E41), e42: r.enhancements().level(nfs_renderer::E42), twins_only: false };
        // ISS36-VRAM-LEAK: what the upload makes is the model's own
        r.capture_begin();
        let m = Self::upload_inner(r, car, paths, lod, paint, opts, want);
        let gpu = r.capture_end();
        let mut m = match m {
            Ok(m) => m,
            Err(e) => {
                r.release_set(gpu);
                return Err(e);
            }
        };
        m.gpu = gpu;
        let CarUpload { env, night, race_roof, skidpad } = opts;
        m.source = Some(std::sync::Arc::new(CarSource {
            id: NEXT_SOURCE.fetch_add(1, std::sync::atomic::Ordering::Relaxed),
            recipe: car.recipe(),
            room: car.front_end_room,
            lod,
            paint,
            env,
            night,
            race_roof,
            skidpad,
        }));
        Ok(m)
    }

    /// The model's `[styleN]` with what `R3DCar`'s load writes over it (0x437C09, slot 19's race /
    /// front-end branches 0x43AEA5 / 0x43B003, the overlay 0x43B0B7, `.TINYCAR` 0x43B0E5) and the
    /// `.tpg` entry test's context.
    pub fn model_style(car: &CarAssets, night: bool, race_roof: Option<u32>, skidpad: Option<bool>) -> nfs_assets::car::CarStyle {
        // `[styleN]` is **1-based** and `CarAssets::style_index` is the raw 0-based `nfs5.car
        // +0x1C0`, which is what 0x437B33's `inc esi` turns into the section name.
        let mut style = nfs_assets::car::CarStyle::from_tpg(&car.tpg, car.style_index + 1);
        // …and after the section `applyStyle` writes slot 10 (`car+0x594`) from the race number:
        // 1 when car-info `+0x510` is 0 or more, else 0 (0x437C09…0x437C2B; the front end's
        // 0x4D1800 does the same from the car's `DecalNum`). A car without page text is the
        // front end's or one whose number was not read, and −1 is what both hold.
        style.geometry.insert(10, u32::from(car.page_text.as_ref().is_some_and(|t| t.race_number >= 0)));
        // Slot 19 overlays the driver's variants onto the same array at model load, in its race
        // branch only (0x43AEA5…0x43AF6B; the front end's, 0x43B003, jumps past them), keyed on
        // the car's `.DRIVER` pick (`CarAssets::driver`).
        //
        // The other things that block writes (`car-model.md`): slot 41 is recomputed from the roof option
        // in a race (0x43AE7A), and **slot 42 (`SpoilerDown` / `SpoilerUp`) is zeroed by 0x43AEB2
        // (`mov [esi+0x614], ebx`, ebx = 0), so neither half of the pop-up spoiler is drawn in a race**
        // (the wing itself is the `SpoilerW` morph, animation 2, which the port runs: `update_animation`).
        // (history: `game-history.md` §10.3)
        match race_roof {
            Some(v) => {
                style.apply_race_roof(v);
                style.geometry.insert(42, 0); // 0x43AEB2
                // slot 59 = `.PASSENGER` `carinfo+0x520` (0x43AEC4…0x43AECC, before the traffic test):
                // the `Passenger` article (type 0x3B, variant 1) rides along when it is 1
                style.geometry.insert(59, car.driver.passenger);
                style.apply_driver_detail(car.driver.driver, car.driver.no_driver, car.driver.factory_driver);
            }
            // slot 19's front-end branch, 0x43B003: slot 41 and slot 6 to 0
            None => {
                style.geometry.insert(41, 0);
                style.geometry.insert(6, 0);
            }
        }
        // and both branches end in the overlay, 0x43B0B7…0x43B0DC, and in `slot58 =
        // carinfo+0x518`, the `.TINYCAR` flag (0x43B0E5)
        style.apply_overlay(&car.style_overlay);
        style.geometry.insert(58, u32::from(car.tiny));
        // the entry test's context (0x439C60): the front-end branch is the one without a race roof
        style.front_end = race_roof.is_none();
        style.night = night;
        style.skidpad = skidpad;
        tracing::info!(style = style.name, "car style");
        style
    }

    /// ENHANCEMENT ENH-LIVETEX: master's `upload_with_env` with the twin levels `want` asks for (all 0 / `twins_only` false
    /// with the switches off: master's path); a live sync (`sync_live`) calls it again for the twins alone.
    fn upload_inner(r: &mut Renderer, car: &CarAssets, paths: &nfs_assets::GamePaths, lod: u8, paint: nfs_assets::car::Paint, opts: CarUpload, want: LiveWant) -> anyhow::Result<Self> {
        let CarUpload { env, night, race_roof, skidpad } = opts;
        let style = Self::model_style(car, night, race_roof, skidpad);
        let lamps_up = if race_roof.is_none() || night { 1.0 } else { 0.0 };
        // `R3DCar+0xAA`, the exterior's HSV value `max(r, g, b)` (0x443CA0 from 0x443E18), which
        // picks the damage pack below (0x441FFD, 0x442080)
        let light_paint = paint.exterior.iter().copied().max().unwrap_or(0) > 0x50;
        // ENHANCEMENT E41 / ENH-LIVETEX: «новые текстуры» — a race / garage car (not a front-end room, whose pages are written at pixel
        // positions at run time) with a pack that has the car also gets the pack's pages as HD TWINS next to the
        // original pages: the originals are uploaded as master does, a material shows the twin while E41 is on. The UVs are normalized, so the
        // bigger page needs nothing else; the damage decals follow it (`scale_damage_patches`). Off: master's call, nothing extra.
        let hd_pack = if !car.front_end_room { nfs_assets::hdpack::scale_of_level(want.e41).and_then(|_| nfs_assets::hdpack::HdPack::global(paths)) } else { None };
        let (pages, hd_pages) = car.build_pages_hd(paths, paint, &style, hd_pack)?;
        let hd_present: Vec<bool> = hd_pages.iter().map(|p| p.is_some()).collect();
        // the original pages as the original's texture cache keeps them (8888 → 4444, `TexturePage::cache_rgba`,
        // `thrash.md` §6d.9); the HD twins are the pack's own
        // ENHANCEMENT E2: the page gets a generated mip chain (sampled at level 0 while E2 is
        // off); blended pages average alpha, the rest keep the alpha test's coverage
        // (`GREATER 10`, `thrash.md` §6d.4)
        let page_alpha = |p: &nfs_assets::car::TexturePage| nfs_renderer::MipAlpha::for_texture(!(p.is_window || p.is_alpha));
        // ENHANCEMENT ENH-LIVELEAK: a twins-only build uploads no original page (the model it is for has its own); the ids are placeholders
        let twins_only = want.twins_only;
        let page_tex: Vec<(nfs_renderer::TextureId, bool)> = pages.iter().map(|p| (if twins_only { nfs_renderer::TextureId::default() } else { r.upload_texture_generated(p.width, p.height, &p.cache_rgba(), page_alpha(p)) }, p.is_window || p.is_alpha)).collect();
        // ENHANCEMENT ENH-LIVELEAK: the HD pages are uploaded as one batch (their mip chains are built on worker threads, the ids come back in
        // the order given - the same ids the page-by-page upload took)
        let hd_tex: Vec<Option<nfs_renderer::TextureId>> = {
            let which: Vec<usize> = hd_pages.iter().enumerate().filter(|(_, p)| p.is_some()).map(|(i, _)| i).collect();
            let items: Vec<(u32, u32, &[Vec<u8>], Option<nfs_renderer::MipAlpha>)> = which
                .iter()
                .map(|&i| {
                    let p = hd_pages[i].as_ref().expect("listed");
                    (p.width, p.height, std::slice::from_ref(&p.rgba), Some(page_alpha(p)))
                })
                .collect();
            let ids = r.upload_textures_gen(&items);
            let mut out: Vec<Option<nfs_renderer::TextureId>> = vec![None; hd_pages.len()];
            for (&i, id) in which.iter().zip(ids) {
                if !twins_only {
                    r.set_texture_twin(page_tex[i].0, Some(id));
                }
                out[i] = Some(id);
            }
            out
        };
        // the damage decals, `L` for a paint brighter than 0x50, `D` otherwise
        let damage_patches = nfs_assets::car::damage_patches(paths, &car.model, light_paint).unwrap_or_default();
        // ENHANCEMENT E41: the decals of an HD page are taken to its scale (nothing when no page has an HD twin)
        let hd_patches = match hd_pack {
            Some(pack) if hd_present.iter().any(|&b| b) => Some(nfs_assets::car::scale_damage_patches(damage_patches.clone(), &car.model, light_paint, pack, &hd_present)),
            _ => None,
        };
        if hd_present.iter().any(|&b| b) {
            let hd_kib: usize = hd_pages.iter().flatten().map(|p| p.rgba.len()).sum::<usize>() >> 10;
            let orig_kib: usize = pages.iter().zip(&hd_present).filter(|(_, h)| **h).map(|(p, _)| p.rgba.len()).sum::<usize>() >> 10;
            tracing::info!(model = %car.model, pages = hd_present.iter().filter(|&&b| b).count(), of = hd_present.len(), scale = ?hd_pack.map(|p| p.scale()), hd_kib, original_kib_next_to_it = orig_kib, "car HD pages next to the originals (ENHANCEMENT E41)");
        }
        let page_textures: Vec<nfs_renderer::TextureId> = page_tex.iter().map(|p| p.0).collect();
        let materials = car.crp.materials(&car.crp_data)?;
        let mut mats = MaterialCache { car, env, materials, page_tex: &page_tex, ids: HashMap::new(), light: MaterialMap::default(), shadowed: MaterialSet::default(), twins_only };
        let arts = car.crp.articles(&car.crp_data)?;
        // ENHANCEMENT E42: the level (0 off); ENHANCEMENT ENH-LIVELEAK: a twins-only build
        let mut acc = CarAccum { e42: want.e42, twins_only, ..CarAccum::default() };
        for (ai, a) in arts.iter().enumerate() {
            acc.add_article(r, &mut mats, car, &style, lod, ai, a)?;
        }
        let CarAccum { mut lists, skipped, min, max, lights, morph, anim_length, wheel_radius, half_track, deform, mut lod_lists, e42, round_static, round_deform, round_stats, .. } = acc;
        let MaterialCache { light: material_light, shadowed, .. } = mats;
        let (mut body_order, unlisted) = lists.order(&mut lod_lists.list);
        let (mut morph, mut anim_length) = (morph, anim_length);
        // PORT-DEVIATION D75: a Gulliver car without an aerial of its own wears a related car's, last in the pass (a twins-only
        // build pairs its parts with the model's by position and has no twin for it)
        if car.tiny && race_roof.is_some() && !twins_only && !lists.body_aerial.contains(&true) {
            match aerial::wear(r, car, &style, paths, lod, paint, env) {
                Ok(Some(worn)) => {
                    body_order.resize(lists.body.len() + worn.parts.body.len(), u32::MAX);
                    lists.append_body(worn.parts);
                    morph[7].extend(worn.morph);
                    anim_length[7] = anim_length[7].max(worn.length);
                }
                Ok(None) => {}
                Err(e) => tracing::warn!(model = %car.model, error = %e, "no aerial to borrow (PORT-DEVIATION D75)"),
            }
        }
        let seam_stretch = if car.front_end_room && car.model.eq_ignore_ascii_case("trackwall") { wall_seam_stretch(&lists.body, &lists.body_channel, &lists.body_half) } else { Vec::new() };
        let CarParts { body, body_channel, body_info, body_aerial, mut body_wing, wheels, .. } = lists;
        // PORT-DEVIATION D74: only a race model with the wing at both LODs borrows it
        let wing_at = |lod: u8| body_info.iter().zip(&body_wing).any(|(info, w)| *w && info.lod == lod);
        if car.front_end_room || !(wing_at(1) && wing_at(2)) {
            body_wing.clear();
        }
        let aerial_lods = body_info.iter().zip(&body_aerial).filter(|(_, a)| **a).fold(0u8, |m, (info, _)| m | 1 << (info.lod - 1));
        if e42 > 0 {
            tracing::info!(level = e42, tris_before = round_stats.0, tris_after = round_stats.1, ms = round_stats.2.as_secs_f32() * 1000.0, "round parts refined (ENHANCEMENT E42)");
        }
        tracing::info!(unlisted, "car part order");
        tracing::info!(body_parts = body.len(), wheels = wheels.len(), lights = lights.len(), roof_parts = morph[1].len(), roof_length = anim_length[1], anims = ?anim_length, skipped, pages = pages.len(), wheel_radius, half_track, "car uploaded");
        tracing::info!(patches = damage_patches.len(), night, "damage decals");
        Ok(Self {
            scale: 1.0,
            mirror: false,
            front_end: car.front_end_room,
            body,
            body_channel,
            seam_stretch,
            seam_closed: false,
            body_order,
            body_info,
            aerial_lods,
            body_aerial,
            body_wing,
            lod_parts: lod_lists.parts,
            lod_moves: lod_lists.moves,
            material_light,
            shadowed,
            morph,
            anim_length,
            anim_time: [-1.0; ANIMS],
            roof_state: 0,
            driver: DriverAnim::default(),
            blended: [None; ANIMS],
            channel_turns: std::array::from_fn(|n| if n == 17 { lamps_up * tpg_f32(&car.tpg, "headlightextent") } else { 0.0 }),
            channel_yz: [[0.0; 2]; 32],
            dash: [0.0; 4],
            clock_ms: 0,
            move_spoiler_extent: tpg_f32(&car.tpg, "movespoilerextent"),
            headlight_extent: tpg_f32(&car.tpg, "headlightextent"),
            spoiler: ChannelEase::default(),
            // the car's set-up 0x43AE6B puts the pop-up lamps' easer (`+0x110`) at its end at once, duration 0: up in the front end
            // (0x43B00F…0x43B075), in a race up on a night track, else down (0x43AF71…0x43AFEE, `[0x628A28]`)
            headlight: ChannelEase { from: lamps_up, to: lamps_up, ..Default::default() },
            door_axis: car
                .tpg
                .section("header")
                .and_then(|h| h.get_f32_list("dooraxis"))
                .filter(|v| v.len() >= 3)
                .map(|v| Vec3::new(v[0], v[1], v[2]))
                .unwrap_or(Vec3::Y),
            hood_extent: tpg_f32_or(&car.tpg, "hoodextent", 0.15),
            trunk_extent: tpg_f32_or(&car.tpg, "trunkextent", -0.15),
            hood: ChannelEase::default(),
            trunk: ChannelEase::default(),
            wheels,
            bbox_min: min,
            bbox_max: max,
            box_half: Vec3::ZERO,
            wheel_radius,
            half_track,
            lights,
            // a race car's pixel pages are read only for the pages a damage patch lands on
            // ([`Self::update_damage`], [`Self::instantiate`]); `blit_page` is the front-end rooms'
            // — so the other pages' pixels (on the GPU already) are not kept, in the model or in
            // every instance cloned from it
            damage_pages: race_damage_pages(pages, &damage_patches, race_roof.is_some()),
            damage_patches,
            page_textures,
            damage_shown: [0.0; 10],
            fe_car: race_roof.is_none(),
            deform,
            live: LiveTwins {
                hd_tried: nfs_assets::hdpack::scale_of_level(want.e41).unwrap_or(0),
                hd: hd_patches.map(|patches| {
                    let touched: std::collections::HashSet<usize> = patches.iter().map(|p| p.page).collect();
                    HdCar {
                        pages: hd_pages
                            .into_iter()
                            .enumerate()
                            .map(|(i, p)| {
                                p.map(|mut p| {
                                    if race_roof.is_some() && !touched.contains(&i) {
                                        p.rgba = Vec::new();
                                    }
                                    p
                                })
                            })
                            .collect(),
                        patches,
                        tex: hd_tex,
                    }
                }),
                round_tried: want.e42,
                round_static,
                round_deform,
            },
            source: None,
            gpu: nfs_renderer::GpuSet::default(),
        })
    }

    /// A private copy of this model's damage-mutable GPU resources, for one traffic/cop car
    /// instance of a shared catalogue model (`RE/notes/car-model.md` §13.1's residual gap).
    ///
    /// The original shares one upload per catalogue type too (`R3DCar` slot 7, 0x4383C0), but
    /// recomputes a drawn car's decals/crush from *its own* raw damage and draws it — synchronously,
    /// through the software blitter 0x572B40 — before the next car (0x4383CC/0x4383D3, no
    /// car-kind gate), so two cars of one model always show correctly despite sharing the upload.
    /// This port's renderer instead records a frame's `DrawItem`s and reads each `MeshId`/
    /// `TextureId`/`MaterialId` once at `render()`; without this, two *simultaneously visible*,
    /// differently damaged instances of one shared model would alias to whichever instance called
    /// [`Self::update_damage`] last that frame.
    ///
    /// Cost: a fresh vertex+index buffer per crushable part ([`DeformPart`], `self.deform.len()`
    /// of them — a handful of body panels, not the whole model) and a fresh texture plus a fresh
    /// material per damage-decal page actually referenced by [`nfs_assets::car::DamagePatch`]
    /// (typically one or two pages) — once per car at grid setup, not per frame. Everything else
    /// (LOD/wheel/light geometry, the environment/specular textures, every non-decal material) is
    /// `self.clone()`d as plain ids — cheap, no GPU allocation — and stays shared with the
    /// template this was instantiated from.
    pub fn instantiate(&self, r: &mut Renderer) -> Self {
        // ISS36-VRAM-LEAK: the instance owns only the copies made here; the template's ids it shares stay the template's
        r.capture_begin();
        let mut c = self.instantiate_inner(r);
        c.gpu = r.capture_end();
        c
    }

    fn instantiate_inner(&self, r: &mut Renderer) -> Self {
        let mut c = self.clone();
        // the crushable parts: a fresh buffer holding the pristine (undamaged) positions —
        // `update_damage` overwrites it once this instance takes zone damage. Re-uploaded from
        // `base`/`indices`, not copied GPU-side, so a template already crushed by another
        // instance is not what this instance starts from.
        for (j, p) in c.deform.iter_mut().enumerate() {
            p.mesh = r.upload_mesh(&MeshData { vertices: p.base.clone(), indices: p.indices.clone() });
            // ENHANCEMENT ENH-LIVETEX: its refined sibling, a pristine copy of its own
            if let Some(Some(rd)) = c.live.round_deform.get_mut(j) {
                rd.mesh = r.upload_mesh(&MeshData { vertices: rd.base.clone(), indices: rd.indices.clone() });
                r.set_mesh_twin(p.mesh, Some(rd.mesh));
            }
        }
        // the decal pages any zone can touch: a fresh texture (pristine pixels) plus a fresh
        // material for every existing material that samples it, so its bind group is not shared
        // with the template's or another instance's
        let mut touched: Vec<usize> = c.damage_patches.iter().map(|p| p.page).collect();
        touched.sort_unstable();
        touched.dedup();
        if !touched.is_empty() {
            let mut tex_remap: HashMap<nfs_renderer::TextureId, nfs_renderer::TextureId> = HashMap::new();
            for page_index in touched {
                let (Some(base), Some(&old_tex)) = (c.damage_pages.get(page_index), c.page_textures.get(page_index)) else { continue };
                // ENHANCEMENT E2: as the first upload of the page (the page's kind is not kept; `Test(10)`
                // is the car pages' draw state, a blended page's alpha is only rarely under 11)
                let new_tex = r.upload_texture_generated(base.width, base.height, &base.cache_rgba(), nfs_renderer::MipAlpha::for_texture(true));
                c.page_textures[page_index] = new_tex;
                tex_remap.insert(old_tex, new_tex);
                // ENHANCEMENT ENH-LIVETEX: and the HD twin of the page, pristine too
                if let Some(hd) = c.live.hd.as_mut()
                    && let Some(Some(hp)) = hd.pages.get(page_index)
                    && !hp.rgba.is_empty()
                {
                    let alpha = nfs_renderer::MipAlpha::for_texture(!(hp.is_window || hp.is_alpha));
                    let twin = r.upload_texture_generated(hp.width, hp.height, &hp.rgba, alpha);
                    r.set_texture_twin(new_tex, Some(twin));
                    hd.tex[page_index] = Some(twin);
                }
            }
            let mut mat_remap: HashMap<MaterialId, MaterialId> = HashMap::new();
            let mut remap = |mid: &mut MaterialId, material_light: &mut MaterialMap<nfs_formats::crp::LayerLight>, shadowed: &mut MaterialSet| {
                if let Some(&nid) = mat_remap.get(mid) {
                    *mid = nid;
                    return;
                }
                let Some(&new_tex) = r.material_texture(*mid).as_ref().and_then(|t| tex_remap.get(t)) else { return };
                let nid = r.duplicate_material_texture(*mid, new_tex);
                if let Some(l) = material_light.get(mid).copied() {
                    material_light.insert(nid, l);
                }
                if shadowed.contains(mid) {
                    shadowed.insert(nid);
                }
                mat_remap.insert(*mid, nid);
                *mid = nid;
            };
            for (_, mid, _) in &mut c.body {
                remap(mid, &mut c.material_light, &mut c.shadowed);
            }
            for w in &mut c.wheels {
                for (_, mid, _) in &mut w.parts {
                    remap(mid, &mut c.material_light, &mut c.shadowed);
                }
            }
        }
        // this instance starts with no damage shown yet, matching a just-uploaded model — the
        // next `update_damage` call (before this instance's own `draw_items`) fills it in
        c.damage_shown = [0.0; 10];
        c
    }

    /// ISS36-VRAM-LEAK (port-side resource management, the original deletes its `R3DCar` with the race or the front end's car
    /// widget): give back every GPU resource this model made (see [`Self::gpu`]). Its ids are stale from here: the caller drops it.
    pub fn release_gpu(&mut self, r: &mut Renderer) {
        r.release_set(std::mem::take(&mut self.gpu));
    }

    /// ISS36-VRAM-REUSE (port-side resource management): the load this model came from (instances keep their template's); `None` for
    /// a model not made by [`Self::upload_with_env`].
    pub fn source_id(&self) -> Option<u64> {
        self.source.as_ref().map(|s| s.id)
    }

    /// ISS36-VRAM-REUSE (port-side resource management): everything of this model that its GPU resources were written from since the
    /// upload - the crush and the damage pages (`damage_shown`), the morph animations (`anim_time`, the roof state, the blends), the
    /// live twins (the levels they were built for, the resources made) - so a model whose state still equals a copy taken right after
    /// its upload holds on the GPU exactly what a fresh upload would. The CPU-side rest (lids, channels, easers) is not in it: a
    /// cache hands out that copy, not the model shown.
    pub fn gpu_state(&self) -> CarGpuState {
        CarGpuState {
            damage: self.damage_shown.map(f32::to_bits),
            anim: self.anim_time.map(f32::to_bits),
            blended: self.blended.map(|b| b.map(|(f, n, t)| (f, n, t.to_bits()))),
            roof: self.roof_state,
            live: (self.live.hd_tried, self.live.round_tried),
            gpu: self.gpu.counts(),
        }
    }
}

/// ISS36-VRAM-REUSE: [`CarModel::gpu_state`].
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct CarGpuState {
    damage: [u32; 10],
    anim: [u32; ANIMS],
    blended: [Option<(usize, usize, u32)>; ANIMS],
    roof: i32,
    live: (u32, u8),
    gpu: (usize, usize, usize),
}

impl CarModel {
    /// ENHANCEMENT ENH-LIVETEX: the meshes of every body and wheel part, in order (what a twin pairs by position).
    fn part_meshes(&self) -> Vec<MeshId> {
        self.body.iter().map(|b| b.0).chain(self.wheels.iter().flat_map(|w| w.parts.iter().map(|p| p.0))).collect()
    }
}

/// A render object's light block, `obj+0x2F4` (`RE/notes/lighting.md` §6): seven colour slots —
/// slot 3 is the direction — and the material colour at `+0x74` that scales the directional half.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct LightBlock {
    /// slots 0, 1, 2, (3 unused here), 4, 5, 6 — rgb, the alpha the original carries is 1
    pub colours: [[f32; 3]; 7],
    /// slot 3, the way the light travels, in world space
    pub direction: Vec3,
    /// `+0x74`, rgb
    pub material: [f32; 3],
}

impl LightBlock {
    /// The 3D room's block, 0x4E84C0: with `flag` clear (the room's own models) slots 0–2 are the
    /// rig's ambient and 4–6 its sun colour, `/ 255` and faded, and the direction the rig's sun
    /// direction normalised (0x4E876D…0x4E87D7); with `flag` set (the car, 0x4EA08A / 0x4E8CB2)
    /// they are 0.3 and 0.7 grey, faded, and the direction (0, −0.707, 0.707) (0x4E85FE…). `+0x74`
    /// is white either way (0x4E8513). `fade` is `1 − progress / 512` (0x4E84DE).
    pub fn room(ambient: [f32; 3], sun: [f32; 3], sun_dir: Vec3, fade: f32, flag: bool) -> Self {
        let (a, s, dir) = if flag {
            ([0.3 * fade; 3], [0.7 * fade; 3], Vec3::new(0.0, f32::from_bits(0xbf34fdf4), f32::from_bits(0x3f34fdf4)))
        } else {
            (ambient.map(|c| c * fade / 255.0), sun.map(|c| c * fade / 255.0), sun_dir.normalize_or_zero())
        };
        Self { colours: [a, a, a, [0.0; 3], s, s, s], direction: dir, material: [1.0; 3] }
    }

    /// What `R3DLightLayer` 0x446530 makes of a material's `{p0, p1, slot}`: the slot's colour
    /// × p0, and its `slot + 4` partner × `+0x74` × p1 — nothing directional when `p1 <= 0`
    /// (0x446724). A slot past 2 would read the direction as a colour; none ships.
    pub fn layer_light(&self, l: nfs_formats::crp::LayerLight) -> Option<LayerLight> {
        let s = l.slot as usize;
        if s > 2 {
            return None;
        }
        let a = self.colours[s].map(|c| c * l.p0);
        let d = if l.p1 > 0.0 { [0, 1, 2].map(|k| self.colours[s + 4][k] * self.material[k] * l.p1) } else { [0.0; 3] };
        Some(LayerLight { ambient: a, diffuse: d, direction: self.direction.to_array() })
    }
}

impl CarModel {
    /// `draw_items` lit through each material's `R3DLightLayer` from `block`.
    /// `R3DShadowMapTextureLayer` for this car's items: the projector's planes on every item whose
    /// material carries the layer (0x440920 / 0x440910 set it per car at 0x43A70E).
    pub fn apply_projector(&self, items: &mut [DrawItem], planes: Option<([f32; 4], [f32; 4])>) {
        for it in items {
            it.shadow = if self.shadowed.contains(&it.material) { planes } else { None };
        }
    }

    /// `R3DSkyMapTextureLayer` for this car's items (`TrackWorld::sky_map`); the renderer draws
    /// the pass only on the items whose material has it (`MaterialDesc::sky_map`).
    pub fn apply_sky(&self, items: &mut [DrawItem], sky: Option<nfs_renderer::SkyMap>) {
        for it in items {
            it.sky = sky;
        }
    }

    pub fn draw_items_block(&self, pose: CarPose, passes: &[CarPass], block: &LightBlock) -> Vec<DrawItem> {
        let mut out = self.draw_items(pose, passes);
        for it in &mut out {
            it.layer_light = self.material_light.get(&it.material).and_then(|l| block.layer_light(*l));
        }
        out
    }
}

#[cfg(test)]
mod anim_clock_tests;

#[cfg(test)]
mod lamp_normal_tests;

#[cfg(test)]
mod driver_tests;
