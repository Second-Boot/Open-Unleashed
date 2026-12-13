//! The collision body a car actually carries (`BndP`, `RE/notes/car-model.md` §12) in the physics
//! body frame.
use nfs_assets::{car::CarAssets, GamePaths};

fn points(model: &str) -> Option<Vec<glam::Vec3>> {
    styled(model, 0)
}

/// The same, for one body style — `nfs5.car +0x1C0`, 0-based (`car-model.md`, `applyStyle`
/// 0x437B00).
fn styled(model: &str, variant: i16) -> Option<Vec<glam::Vec3>> {
    let paths = GamePaths::locate().ok()?;
    let car = CarAssets::load(&paths, model).ok()?.with_style(variant);
    Some(nfs_game::world::car_body_points(&car))
}

#[test]
fn every_car_has_the_same_default_body() {
    // The GT1 carries four more: a `slot 42 = 0` record, and its `[style1]` names no slots at
    // all, so slot 42 holds the `memset`'s zero and the record is **on** (0x4420B9). Those four
    // points sit at z 2.0…2.4, y ≈ 0.95, x ±1.0 — the fixed rear wing. Before the style array
    // was wired through, every style-selected record was dropped and every car got 24.
    for (model, want) in [("993", 24), ("356_1", 24), ("Boxster", 24), ("GT1", 28)] {
        let Some(p) = points(model) else {
            eprintln!("skipping: no game data");
            return;
        };
        assert_eq!(p.len(), want, "{model}");
        // sorted by height (0x49ABC0) — the first four then permuted by quadrant — and the four
        // lowest are the wheel contact quad on the body origin's plane
        assert!(p[3..].windows(2).all(|w| w[0].y <= w[1].y), "{model}: not sorted by height");
        assert!(p[..4].iter().all(|q| p[4..].iter().all(|r| q.y <= r.y)), "{model}: the first four are not the lowest");
        // FL, FR, RL, RR by the signs of x and z
        for (i, q) in p[..4].iter().enumerate() {
            assert_eq!((q.x > 0.0, q.z > 0.0), (i % 2 == 1, i < 2), "{model}: probe {i} at {q:?}");
        }
        assert!(p[..4].iter().all(|q| q.y.abs() < 0.01), "{model}: the lowest four are not on y = 0");
        // the quad is symmetric across the car and spans a plausible wheelbase and track
        let (xmin, xmax) = p[..4].iter().fold((f32::MAX, f32::MIN), |(a, b), q| (a.min(q.x), b.max(q.x)));
        let (zmin, zmax) = p[..4].iter().fold((f32::MAX, f32::MIN), |(a, b), q| (a.min(q.z), b.max(q.z)));
        assert!((xmin + xmax).abs() < 0.05, "{model}: wheel quad off centre");
        assert!((1.2..2.2).contains(&(xmax - xmin)), "{model}: track {} m", xmax - xmin);
        assert!((1.8..2.8).contains(&(zmax - zmin)), "{model}: wheelbase {} m", zmax - zmin);
        // the roof is the highest point and sits where a car's roof sits
        assert!((0.8..1.6).contains(&p[p.len() - 1].y), "{model}: highest point at {} m", p[p.len() - 1].y);
    }
}

/// The points are the model's own axes, used unturned as the physics body frame (0x442080,
/// 0x49AE30): both boxes overhang the wheel quad, whichever end they are on.
#[test]
fn the_body_is_oriented_like_the_physics_frame() {
    let Some(p) = points("993") else { return };
    let (zmin, zmax) = p.iter().fold((f32::MAX, f32::MIN), |(a, b), q| (a.min(q.z), b.max(q.z)));
    let (wheel_min, wheel_max) = p[..4].iter().fold((f32::MAX, f32::MIN), |(a, b), q| (a.min(q.z), b.max(q.z)));
    assert!(zmax > wheel_max + 0.2, "no front overhang: {zmax} vs {wheel_max}");
    assert!(zmin < wheel_min - 0.2, "no rear overhang: {zmin} vs {wheel_min}");
    // a 993 is about 4.25 m long and 1.8 m wide
    assert!((3.8..4.6).contains(&(zmax - zmin)), "length {} m", zmax - zmin);
}


/// The 993's two spoiler records are `slot 16` values 1 and 2, and which of them the car carries
/// is the body style's business: `[style1]` (Carrera coupé) names no slot 16, so it holds zero and
/// neither is on; `[style8]` (GT2 Racecar) sets `geometry=16, type=2`, so the tall one is.
#[test]
fn a_993s_spoiler_comes_with_its_body_style() {
    let Some(coupe) = styled("993", 0) else {
        eprintln!("skipping: no game data");
        return;
    };
    let Some(gt2) = styled("993", 7) else { return };
    assert_eq!(coupe.len(), 24, "the Carrera coupé has no spoiler");
    assert_eq!(gt2.len(), 28, "the GT2 racecar does");
    // and the four extra points are above and behind the coupé's rearmost
    let coupe_zmin = coupe.iter().fold(f32::MAX, |a, q| a.min(q.z));
    let extra: Vec<_> = gt2.iter().filter(|q| q.z < coupe_zmin + 0.01 || q.y > 1.05).collect();
    assert!(extra.len() >= 4, "the spoiler points are not where a spoiler is: {extra:?}");
}

/// `car+0x3A8…+0x3B0` of a racer — half the LOD-5 model box, the box holding the origin (0x445090
/// → 0x43DE90) — and the `BndP` points lowered by its `y` (0x4421BE): the wheel quad sits
/// `car+0x3AC` below the body origin.
#[test]
fn a_racers_body_origin_is_half_the_model_box_up() {
    for model in ["993", "356_1", "Boxster", "GT1"] {
        let Ok(paths) = GamePaths::locate() else { return };
        let Ok(car) = CarAssets::load(&paths, model) else { return };
        let car = car.with_style(0);
        let (lo, hi) = nfs_game::world::car_model_box(&car, 5);
        let (pts, half) = nfs_game::world::car_body(&car, false, 0);
        eprintln!("{model}: box {lo:?} … {hi:?}, half {half:?}, wheel quad y {}", pts[0].y);
        assert!(lo.y.abs() < 0.05, "{model}: the model stands on y = 0 ({lo:?})");
        assert!((0.4..0.8).contains(&half.y), "{model}: half height {}", half.y);
        assert!(pts[..4].iter().all(|q| (q.y + half.y).abs() < 0.01), "{model}: wheel quad not at −halfH");
        let (tp, th) = nfs_game::world::car_body(&car, true, 0);
        assert!((th - half * 0.4).length() < 1e-5 && (tp[0].y + th.y).abs() < 0.01, "{model}: tiny");
    }
}

/// A traffic car's `BndP` quad is lowered by its **LOD-1** box's `car+0x3AC` (0x445090 slot `[0]`,
/// 0x4421BE) — the traffic models have no LOD 5, which once lowered them by 0 and stood every
/// traffic car `half.y` too low (the model is drawn `half.y` below the origin).
#[test]
fn traffic_quad_is_lowered_by_the_lod1_half_height() {
    let Ok(paths) = GamePaths::locate() else { return };
    let Ok(car) = CarAssets::load(&paths, "eden1") else { return };
    let (pts, half) = nfs_game::world::traffic_body(&car);
    assert!(half.y > 0.5, "{half:?}");
    assert!(pts[..4].iter().all(|p| (p.y + half.y).abs() < 0.01), "{:?}", &pts[..4]);
}

/// `eden2`, the model `RCar::load` falls back to for a missing `.crp` (0x442358), is a traffic car:
/// parts on LODs 1…3 only. As the player's car its box is LOD 5's (0x445090 takes `[this+0xB0][4]`
/// for a car without `car+0x52C & 0x10`), and with no part on LOD 5 0x43DE90 leaves both corners at
/// their zero start (the part count `+0x10` is 0, 0x43DEDD…0x43DEE2): the half extents are zero, so
/// the LOD pick 0x439F90 measures a screen size under 3 and the car is never drawn (0x43A2E8 →
/// 0x443197), and its origin sits on the contact plane. The original shows the same empty chase view
/// (`RE/notes/car-model.md`, MOD-EDEN2).
#[test]
fn the_eden2_fallback_has_no_racer_box() {
    let Ok(paths) = GamePaths::locate() else { return };
    let Ok(car) = CarAssets::load(&paths, "eden2") else { return };
    let (lo, hi) = nfs_game::world::car_model_box(&car, 5);
    assert_eq!((lo, hi), (glam::Vec3::ZERO, glam::Vec3::ZERO));
    let (_, half) = nfs_game::world::car_body(&car, false, 0);
    assert_eq!(half, glam::Vec3::ZERO);
    let (lo1, hi1) = nfs_game::world::car_model_box(&car, 1);
    assert!((hi1 - lo1).y > 1.0, "eden2 does have a body on LOD 1: {lo1:?} … {hi1:?}");
}

/// The front end's 3D car widget asks the probe 0x4F09C0 whether `carmodel\<model>.crp` is there and
/// loads `postship` (0x5D7BAC, 0x4C004E) when it is not — the `eden2` fallback of `RCar::load` is only
/// the race's (MOD-FE-EDEN2, `RE/notes/car-model.md` §13.6). `postship` is the car under a sheet: a body
/// on LOD 1 for the front end's draw.
#[test]
fn the_front_end_widget_takes_postship_for_a_missing_crp() {
    let Ok(paths) = GamePaths::locate() else { return };
    assert_eq!(CarAssets::fe_widget_model(&paths, "356_1"), if CarAssets::crp_present(&paths, "356_1") { "356_1" } else { "postship" });
    assert_eq!(CarAssets::fe_widget_model(&paths, "no_such_model"), "postship");
    let Ok(car) = CarAssets::load(&paths, "postship") else { return };
    let (lo, hi) = nfs_game::world::car_model_box(&car, 1);
    assert!((hi - lo).y > 0.5, "postship has a body on LOD 1: {lo:?} … {hi:?}");
}

/// CAR-GAP: the car–car box `car+0x3A8…+0x3B0` is no bigger than the car that is drawn. 0x445090
/// keeps only `0.5·(max − min)` of LOD 5's box (0x532330 / 0x532360, the centre is dropped) and
/// 0x496FD0 centres it on `car+0x330`, which the draw puts `car+0x3AC` above the model's ground
/// (0x43A410): on every face the box lies within a few centimetres of the drawn (LOD 1) model's own
/// extent — the mirrors and LOD 1's slightly wider sills even poke out. What is left between two
/// cars at the first contact is the model's rounded plan corners inside the box's square ones
/// (`car-model.md` §12, CAR-GAP: 0.2…0.3 m along a diagonal), the original's shape.
#[test]
fn a_racers_box_is_the_drawn_models_extent() {
    for model in ["993", "356_1", "550", "930", "959", "996", "Boxster", "GT1"] {
        let Ok(paths) = GamePaths::locate() else { return };
        let Ok(car) = CarAssets::load(&paths, model) else { return };
        let car = car.with_style(0);
        let (_, half) = nfs_game::world::car_body(&car, false, 0);
        let (lo, hi) = nfs_game::world::car_model_box(&car, 1);
        // the box centred on the body origin, in the model's frame: x and z about 0, y over [0, 2h]
        let faces = [(half.x, hi.x), (half.x, -lo.x), (half.z, hi.z), (half.z, -lo.z), (2.0 * half.y, hi.y - lo.y)];
        for (i, (b, m)) in faces.into_iter().enumerate() {
            assert!(b - m < 0.06, "{model}: box face {i} at {b:.3} stands {:.3} m outside the drawn model ({m:.3})", b - m);
        }
    }
}
