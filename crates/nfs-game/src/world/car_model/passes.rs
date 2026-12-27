//! Which parts a view draws: the passes by class and detail, the screen the LOD pick sees.

use super::*;

/// One `R3DCarLOD::draw` 0x43C830 call of the car draw **0x444E00**: the LOD object (`[R3DCar+0xB0]
/// [lod − 1]`), the mask its parts' `Base+78` must meet and the flag argument.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct CarPass {
    pub lod: u8,
    pub mask: u8,
    pub flag: bool,
}

/// The front end's two calls (0x444E86…0x444EBD): mask **0x50** from the LOD of the class
/// `R3DCar+0x2C0`, which the front end's branch of 0x439F90 zeroes every frame (0x439FF1), and mask
/// **0x20** from LOD 1 — no 0x80 call, so no driver.
pub const FRONT_END_PASSES: [CarPass; 2] = [CarPass { lod: 1, mask: 0x50, flag: false }, CarPass { lod: 1, mask: 0x20, flag: false }];

// **The car draw is `nfs5.dll`'s, not the file's.** The Verok patch's runtime patcher jumps the first
// five bytes of 0x444E00 into its own `R3DCar` draw (dll VA 0x100012C0 → 0x10001090, `RE/notes/nfs5-dll.md`
// §2.1) and rewrites the car detail to five tiers (0 … 4, the `Graphics.CarDetail` list 0x5B6D5C), so
// every table below is the dll's own (`.rdata` 0x10005094 … 0x100051A0 and `.data` 0x1000600C), not the
// exe's 0x5CDB1C … 0x5CDBA8 / 0x5CD5B8, which the shipped game never reads for the car.
/// dll `0x10005094[eff]`: the driver call's LOD object, effective class 0…3 only (0x100011E7)
pub(super) const DRIVER_LOD: [u8; 4] = [0, 0, 1, 2];
/// dll `0x100050E0[7·CARDETAIL + class]`: the effective class the body and the driver are drawn from
/// (0x100011C7…0x100011D9); tiers 0 … 2 are the class itself, 3 and 4 draw finer LODs
pub(super) const EFFECTIVE_CLASS: [[u8; 7]; 5] = [
    [0, 1, 2, 3, 4, 5, 6],
    [0, 1, 2, 3, 4, 5, 6],
    [0, 1, 2, 3, 4, 5, 6],
    [0, 1, 1, 2, 3, 4, 5],
    [0, 0, 0, 1, 1, 2, 3],
];
/// dll `0x1000516C[class]`: the wheels' LOD object (0x1000128D) — by the raw class, not the tier
pub(super) const WHEEL_LOD: [u8; 7] = [0, 0, 0, 1, 1, 2, 4];
/// dll `0x10005188[class]`: a traffic car's wheels (0x10001268)
pub(super) const TRAFFIC_WHEEL_LOD: [u8; 7] = [0, 0, 0, 0, 1, 2, 3];
/// dll `0x1000600C[CARDETAIL]` (written into the push operand 0x43A086, dll 0x100013C8): the class a
/// racer or cop starts from
pub(super) const CLASS_BIAS: [i32; 5] = [5, 4, 3, 2, 1];
/// dll `0x100050AC[CARDETAIL]`: the LOD object of the driver view's shell and cabin pass (0x100010EE)
pub(super) const CABIN_LOD: [u8; 5] = [1, 1, 1, 0, 0];
/// dll `0x100050C0[CARDETAIL]`: the hands' LOD object in the driver view (0x10001161), tiers 2 and up
pub(super) const HANDS_LOD: [u8; 5] = [1, 1, 1, 0, 0];

/// The race's calls of the car draw (dll 0x10001090), for LOD class `class`: mask **0x80** (the
/// driver) from `DRIVER_LOD[eff]` while `eff < 4`, **0x50** (the body, its interior, the steering
/// wheel) from LOD `eff`, **0x20** (the wheels) from `WHEEL_LOD[class]`, or for traffic (`car+0x52C & 0x10`)
/// from `TRAFFIC_WHEEL_LOD[class]` — all without the flag, so a part with `Base+82` (the hands) is
/// left out. `eff` is `EFFECTIVE_CLASS[CARDETAIL][class]`.
pub fn race_passes(class: u8, detail: u8, traffic: bool) -> Vec<CarPass> {
    let c = (class as usize).min(6);
    let eff = EFFECTIVE_CLASS[(detail as usize).min(4)][c] as usize;
    let mut v = Vec::with_capacity(3);
    if eff < 4 {
        v.push(CarPass { lod: DRIVER_LOD[eff] + 1, mask: 0x80, flag: false });
    }
    v.push(CarPass { lod: eff as u8 + 1, mask: 0x50, flag: false });
    let w = if traffic { TRAFFIC_WHEEL_LOD[c] } else { WHEEL_LOD[c] };
    v.push(CarPass { lod: w + 1, mask: 0x20, flag: false });
    v
}

/// dll 0x100010DB…0x10001186: the camera's own car in views 0 and 1 (`[0x627F43] & 8`) — mask **0x10**
/// from LOD `CABIN_LOD[CARDETAIL]` with the flag `class > 1` (the stale class the pick left, 0x100010DB…0x100010E6; the file's 0x444F5A pushed 1 and LOD 2), **0x40** with the flag from LOD 1 (the
/// steering wheel), and, at `CARDETAIL` above 1 and with none of the look inputs 0x13 / 0x14 / 0x15
/// held (`[0x5E99B0]`, `[0x5E99B4]`, `[0x5E99AC]`), **0x80** with the flag from `HANDS_LOD[CARDETAIL]`
/// (the hands and a passenger; the file's 0x444F92 test was `CARDETAIL > 0`).
pub fn in_car_passes(class: u8, detail: u8, looking: bool) -> Vec<CarPass> {
    let d = (detail as usize).min(4);
    let mut v = vec![CarPass { lod: CABIN_LOD[d] + 1, mask: 0x10, flag: class > 1 }, CarPass { lod: 1, mask: 0x40, flag: true }];
    if detail > 1 && !looking {
        v.push(CarPass { lod: HANDS_LOD[d] + 1, mask: 0x80, flag: true });
    }
    v
}

/// What the LOD pick needs of a car beside its model: `car+0x52C`'s traffic (0x10) and opponent
/// (8) bits.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CarKind {
    /// the player, a cop
    Racer,
    Opponent,
    Traffic,
}

/// A car's own LOD state, which the original keeps on its `R3DCar`: the class `+0x2C0` and the
/// translation channels' `.y` (`+0x6D0 + 12m`, 0x438210). The traffic and the cops share one
/// model per type, so this lives with each car.
#[derive(Debug, Clone, Copy, Default, PartialEq)]
pub struct CarLodState {
    pub class: u8,
    pub travel: [f32; 4],
}

/// The screen the LOD pick projects on (0x539700 through the view `[[0x628130]+0x10]+0xC`) and its
/// width in pixels `[0x657A48]`.
#[derive(Debug, Clone, Copy)]
pub struct LodView {
    pub view_projection: Mat4,
    pub width: f32,
    pub height: f32,
    /// the render width `[0x657A48]` the reference 640 is taken over (0x43A2D7): the window's
    /// width, whichever view's viewport `width` / `height` are
    pub ref_width: f32,
    /// the 2-D screen's virtual width `nfs5.dll` keeps for the mode (dll 0x10006134, computed at
    /// 0x10003840): 640 up to 4:3, `480 · W / H` wider — what replaces the literal 640 at 0x43A2DD
    /// (the operand is rewritten at dll 0x10003D94)
    pub virtual_width: f32,
}

/// `nfs5.dll`'s virtual 2-D screen `(width, height)` for a mode `w × h` pixels (dll 0x10003840…
/// 0x100038BE, run on every SetMode): with `r = w / h`, `r` above 4/3 (the double at dll 0x10005600)
/// → `(480 · r, 480)`; `r` 4/3 or less → `(640, 640 / r)`. Cells dll 0x10006134 (width) /
/// 0x10006130 (height), read by the LOD pick (0x43A2DF) and the quad draw 0x451710
/// (0x451824 / 0x451834).
pub fn virtual_screen(w: f32, h: f32) -> (f32, f32) {
    let ratio = w / h;
    if 4.0_f32 / 3.0 < ratio { (480.0 * ratio, 480.0) } else { (640.0, 640.0 / ratio) }
}

/// The virtual screen's width (dll 0x10006134): 640 when `w / h` is 4/3 or less, `480 · w / h`
/// above it.
pub fn virtual_width(w: f32, h: f32) -> f32 {
    virtual_screen(w, h).0
}
