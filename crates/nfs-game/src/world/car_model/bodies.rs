//! The model's points and boxes, for the collision body and the front end.

use super::*;

/// The car's collision body points `car+0x8C` (`BndP`, `RE/notes/car-model.md` §12): the records
/// the body style admits, their points **as the loader 0x442080 stores them** — the model's own
/// axes, not turned into the body frame the model is drawn in (0x49AE30 uses them unturned with
/// the physics rows) — then 0x49ABC0's sort by height and quadrant permutation
/// ([`nfs_physics::vehicle::body_points_setup`]), so the first four are the ground probes FL, FR,
/// RL, RR. (history: `game-history.md` §10.1)
///
/// `y` here keeps the model's `y = 0` on the contact plane; the loader then subtracts `car+0x3AC`
/// — half the model box's height, set by 0x445090 before it (0x4420A3 → 0x442775) — which
/// [`car_body`] does, so a racer built from that carries the original's origin, half the model's
/// height above the ground (`Vehicle::set_car_body`).
pub fn car_body_points(car: &CarAssets) -> Vec<Vec3> {
    car_body_points_style(car, &nfs_assets::car::CarStyle::from_tpg(&car.tpg, car.style_index + 1))
}

/// [`car_body_points`] under a given style array `car+0x56C`.
pub fn car_body_points_style(car: &CarAssets, style: &nfs_assets::car::CarStyle) -> Vec<Vec3> {
    let Ok(recs) = car.crp.bound_points(&car.crp_data) else { return Vec::new() };
    // The loader's filter is `carinfo[0x56C + 4·slot] == value` (0x4420B9), i.e. the body style's
    // own array — not "slot 0 only", which is what this used to be and which left every
    // style-selected record out (the spoilers, the GT1 wing).
    let mut pts: Vec<Vec3> = recs
        .iter()
        .filter(|r| style.article_enabled(r.style_slot as u8, r.style_value as u8))
        .flat_map(|r| r.points.iter().map(|p| Vec3::from(*p)))
        .collect();
    nfs_physics::vehicle::body_points_setup(&mut pts);
    pts
}

/// The render model's local box that **0x445090** (`RCarPages::finishLoad`, tail of 0x4425B0,
/// called from `RCar::load` 0x442775) halves into `car+0x3A8 / +0x3AC / +0x3B0` — before the `BndP`
/// loader 0x442080 runs (0x4420A3 → 0x4425B0), so its `y` is what the loader subtracts.
///
/// 0x445090 asks the LOD object `[this+0xB0][4]` (`[this+0xB0][0]` for traffic, `car+0x52C &
/// 0x10`) for its box through vtable `+0x10`, **0x43DE90**; `d = max − min` (0x532330),
/// `car+0x3A8…+0x3B0 = 0.5·d` (0x532360), `× 0.4` for `.TINYCAR` (0x445140…0x44517C, `[0x5B37C8]`).
/// The seven LOD objects are built by 0x4425B0 through slot 17 (0x43ADB0: `+8 = i`, `i = 1…7`,
/// the count from slot 16 0x43ADA0), so `[4]` is **LOD 5** and `[0]` LOD 1. 0x43DE90 starts `min`
/// and `max` at **zero** (0x43DE99…0x43DEDA — the box always holds the model origin) and folds in,
/// for every article the LOD lists — 0x43C1B0: the style admits it (`carinfo[0x56C + 4·Base+68] ==
/// Base+69`, 0x43C2A1) and one of its `Base` LOD records carries this LOD (`word Base+0x6C + 12k`,
/// 0x43C2BC) — every vertex of its `vt#lod` part (count = the part entry's `b`, 16 bytes each),
/// through its `tr#lod` matrix when it has one (0x59F220 `'tr' | lod`, 0x53A330 `v·M`).
///
/// CONFIRMED for the code path; the port's reading of the `vt` part is the one its mesh loader
/// uses. A racer's box is LOD 5 ([`car_body`]); traffic's LOD 1 (`crates/open-unleashed`'s traffic set-up,
/// `nfs_game::traffic::TrafficCar::draw_origin`).
pub fn car_model_box(car: &CarAssets, lod: u16) -> (Vec3, Vec3) {
    car_model_box_style(car, lod, &nfs_assets::car::CarStyle::from_tpg(&car.tpg, car.style_index + 1))
}

/// [`car_model_box`] under a given style array `car+0x56C`.
pub fn car_model_box_style(car: &CarAssets, lod: u16, style: &nfs_assets::car::CarStyle) -> (Vec3, Vec3) {
    let (mut lo, mut hi) = (Vec3::ZERO, Vec3::ZERO);
    let Ok(arts) = car.crp.articles(&car.crp_data) else { return (lo, hi) };
    for a in &arts {
        let Some(base) = a
            .level(b"Base")
            .and_then(|e| car.crp.entry_data(&car.crp_data, e).ok().map(|d| (e, d)))
            .and_then(|(e, d)| nfs_formats::crp::Base::parse(d, e.data_offset()).ok())
        else {
            continue;
        };
        if !style.article_enabled(base.tag[0], base.tag[1]) || !base.lods.iter().any(|r| r.lod == lod) {
            continue;
        }
        let Some(vt) = a.find(b"vt", lod) else { continue };
        let Ok(bytes) = car.crp.entry_data(&car.crp_data, vt) else { continue };
        let count = match vt {
            nfs_formats::crp::CrpEntry::Part { b, .. } => (*b as usize).min(bytes.len() / 16),
            _ => 0,
        };
        let tr = a.find(b"tr", lod).and_then(|e| car.crp.entry_data(&car.crp_data, e).ok()).filter(|b| b.len() >= 64).map(|b| {
            let f = |i: usize| bytes::read_f32(b, i * 4);
            // row-major, translation in row 3, `v' = v·M` — glam's column-major reading of the
            // same sixteen floats is that matrix transposed, which is `M` applied to a column
            Mat4::from_cols_array(&std::array::from_fn(f))
        });
        for k in 0..count {
            let f = |o: usize| nfs_formats::bytes::read_f32(bytes, k * 16 + o);
            let mut p = Vec3::new(f(0), f(4), f(8));
            if let Some(m) = tr {
                p = m.transform_point3(p);
            }
            lo = lo.min(p);
            hi = hi.max(p);
        }
    }
    (lo, hi)
}

/// A racer's collision body as `RCar::load` leaves it, in the original's own frame: the half
/// extents `car+0x3A8…+0x3B0` of 0x445090 ([`car_model_box`], LOD 5, `× 0.4` for `.TINYCAR`) and
/// the `BndP` points of 0x442080 — the style's records, `× 0.4` for `.TINYCAR` (0x442140…), then
/// **`y −= car+0x3AC`** (0x4421BE, `fsub [ecx+0x3AC]`) — through 0x49ABC0's sort and quadrant deal
/// ([`nfs_physics::vehicle::body_points_setup`]; a constant shift leaves both unchanged).
///
/// So the body origin `car+0x330` sits `car+0x3AC` — half the model box's height, the box holding
/// the model's `y = 0` ground plane — above the plane the wheel quad stands on, and the renderer
/// draws the model that far below it (`R3DCar` slot 5 0x43A410, `Vehicle::draw_origin`). Racers
/// only: nothing re-cuts a racer's box afterwards (0x4A1280's `(max − min)/2` of the body points,
/// 0x4A1472…0x4A14A6, runs from 0x4107B6 only for `car+0x52C & 0x80`, a smackable).
///
/// Both read the style array **as the race model's slot 19 leaves it** ([`race_body_style`]):
/// 0x4425B0 calls slot 19 (`call [eax+0x4C]`, 0x44271A) before the box 0x445090 (0x442775), and
/// 0x442080 runs the `BndP` filter (0x4420B9) after 0x4425B0 returns (0x4420A3). `race_roof` is
/// the car's `.CABRIODOWN` (the model upload's [`CarUpload::race_roof`]).
pub fn car_body(car: &CarAssets, tiny: bool, race_roof: u32) -> (Vec<Vec3>, Vec3) {
    let style = race_body_style(car, race_roof);
    let (lo, hi) = car_model_box_style(car, 5, &style);
    let scale = if tiny { 0.4 } else { 1.0 };
    let half = (hi - lo) * 0.5 * scale;
    let mut pts = car_body_points_style(car, &style);
    for p in &mut pts {
        *p *= scale;
        p.y -= half.y;
    }
    (pts, half)
}

/// A **traffic** car's collision body as `RCar::load` leaves it: the same `BndP` points as
/// [`car_body`], but lowered by `car+0x3AC` of **its own** box — 0x445090 takes a traffic car's box
/// (`car+0x52C & 0x10`, 0x4450CC) from `[this+0xB0][0]`, LOD **1** ([`car_model_box`]`(.., 1)`), and
/// the loader's `y −= car+0x3AC` (0x4421BE) reads that, not LOD 5's (the traffic models have no LOD 5
/// at all, so [`car_body`] lowered them by 0). `half` is LOD 1's half box, never `× 0.4`
/// (`.TINYCAR` is off for traffic).
///
/// The style is slot 19's race array too (as [`car_body`]; traffic loads with `.CABRIODOWN` 0).
pub fn traffic_body(car: &CarAssets) -> (Vec<Vec3>, Vec3) {
    let style = race_body_style(car, 0);
    let (lo, hi) = car_model_box_style(car, 1, &style);
    let half = (hi - lo) * 0.5;
    let mut pts = car_body_points_style(car, &style);
    for p in &mut pts {
        p.y -= half.y;
    }
    (pts, half)
}

/// The style array `car+0x56C` a race car's model load leaves for the box 0x445090 and the `BndP`
/// filter 0x4420B9: `applyStyle` 0x437B00's `[styleN]`, then slot 19's race branch (0x43AE7A slot 41
/// from the roof, 0x43AEB2 slot 42 = 0, the driver slots, 0x43B0B7 the parts' overlay, 0x43B0E5
/// slot 58) — [`CarModel::model_style`]. The roof matters: a convertible's raised top (`CabrioUp`,
/// `.CABRIODOWN` 0) lifts the box (the 356A's `car+0x3AC` 0.60459 against the bare style's 0.59060,
/// dumped live, `RE/notes/REFERENCE-2026-12-08-PHYS-SCEN2.md`).
pub fn race_body_style(car: &CarAssets, race_roof: u32) -> nfs_assets::car::CarStyle {
    CarModel::model_style(car, false, Some(race_roof), None)
}
