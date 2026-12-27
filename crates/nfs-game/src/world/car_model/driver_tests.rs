use super::*;

/// `plane_culled` of `shader.wgsl`, for the round trip of [`plane_vertex_color`]
fn plane_of_color(c: [f32; 4]) -> [f32; 4] {
    let (x, y) = (c[0] - 8.0, c[1]);
    let z = 1.0 - x.abs() - y.abs();
    let sign = |v: f32| if v < 0.0 { -1.0 } else { 1.0 };
    let n = if z < 0.0 { Vec3::new((1.0 - y.abs()) * sign(x), (1.0 - x.abs()) * sign(y), z) } else { Vec3::new(x, y, z) }.normalize();
    [n.x, n.y, n.z, c[2]]
}

#[test]
fn a_plane_survives_the_vertex_colour() {
    for x in -4..=4 {
        for y in -4..=4 {
            for z in -4..=4 {
                let Some(n) = Vec3::new(x as f32, y as f32, z as f32).try_normalize() else { continue };
                let c = plane_vertex_color([n.x, n.y, n.z, -0.37], 0.5).unwrap();
                assert!(c[0] >= 7.0 && c[3] == 0.5, "{c:?}");
                let q = plane_of_color(c);
                assert!(n.distance(Vec3::new(q[0], q[1], q[2])) < 1e-5 && q[3] == -0.37, "{n} {q:?}");
            }
        }
    }
    assert_eq!(plane_vertex_color([0.0; 4], 1.0), None);
}

/// The planes go with the crushed vertices only while the `$n` stream is bound; an undamaged part keeps its vertices as they are.
#[test]
fn a_crushed_part_carries_its_planes() {
    let v = Vertex { position: [1.0, 2.0, 3.0], color: [1.0; 4], normal: [0.0, 0.0, 1.0], uv: [0.0; 2] };
    let part = DeformPart { mesh: Default::default(), base: vec![v; 3], indices: vec![0, 1, 2], delta: vec![[0.0, 0.0, 0.5]; 3], zone: vec![4; 3], planes: vec![[0.0, 0.0, 1.0, 3.0]; 3], past_half: false };
    let mut f = [0.0; 10];
    assert!(part.crushed(&f, true).iter().all(|o| o.color == [1.0; 4] && o.position == v.position));
    f[4] = 1.0;
    assert!(part.crushed(&f, false).iter().all(|o| o.color == [1.0; 4] && o.position == [1.0, 2.0, 3.5]));
    assert!(part.crushed(&f, true).iter().all(|o| plane_of_color(o.color) == [0.0, 0.0, 1.0, 3.0] && o.position == [1.0, 2.0, 3.5]));
}

/// `$n` on the shipped cars, laid out as the drawn meshes: `n . p = d` at each vertex, and the plane faces the way the triangle does.
#[test]
fn the_planes_are_the_undamaged_triangles_own() {
    let root = nfs_devdata::need_game!();
    let (mut tris, mut flat, mut wrong, mut off) = (0u32, 0u32, 0u32, 0u32);
    for car in ["356_1.crp", "901.crp", "993.crp"] {
        let dir = std::fs::read_dir(root.join("GameData").join("CarModel")).unwrap().flatten();
        let p = dir.map(|e| e.path()).find(|p| p.file_name().is_some_and(|n| n.eq_ignore_ascii_case(car))).unwrap();
        let data = nfs_formats::refpack::decompress_vec(std::fs::read(p).unwrap()).unwrap();
        let crp = nfs_formats::crp::Crp::parse(&data).unwrap();
        for a in crp.articles(&data).unwrap() {
            let g = crp.article_geometry(&data, &a).unwrap();
            for lod in 1..=4 {
                let meshes = nfs_assets::mesh::car_article_meshes(&g, lod, &mut 0);
                let planes = nfs_assets::mesh::car_article_planes(&g, lod);
                assert_eq!(meshes.len(), planes.len());
                for (m, pl) in meshes.iter().zip(&planes) {
                    assert_eq!(m.mesh.vertices.len(), pl.len());
                    let own = own_planes(&m.mesh);
                    for (t, (pl, own)) in m.mesh.vertices.chunks_exact(3).zip(pl.chunks_exact(3).zip(own.chunks_exact(3))) {
                        let n = Vec3::new(pl[0][0], pl[0][1], pl[0][2]);
                        if n == Vec3::ZERO {
                            flat += 1;
                            continue;
                        }
                        let e = t.iter().map(|v| (n.dot(Vec3::from(v.position)) - pl[0][3]).abs()).fold(0.0, f32::max);
                        off += u32::from(e > 2e-3);
                        tris += 1;
                        wrong += u32::from(n.dot(Vec3::new(own[0][0], own[0][1], own[0][2])) < 0.0);
                    }
                }
            }
        }
    }
    eprintln!("{tris} triangles, {flat} without a plane, {wrong} facing the other way, {off} off their vertices");
    // (28 slivers of 34 927 have a plane beside their vertices in the file)
    assert!(tris > 20_000 && wrong == 0 && off * 1000 < tris, "{tris} triangles, {wrong} facing the other way, {off} off their vertices");
}

/// 0x43C830's two sweeps: a `pr` without bit 0 is drawn in the first whatever the part, one with it only in the second
/// and only in a part whose `Base` flags have bit 0; the second sweep's keys follow every key of the first.
#[test]
fn the_second_sweep_draws_the_flagged_primitives_last() {
    assert_eq!(PartInfo::sweep(false, 0x200), Some(false));
    assert_eq!(PartInfo::sweep(true, 0x200), Some(false));
    assert_eq!(PartInfo::sweep(true, 0x201), Some(true));
    assert_eq!(PartInfo::sweep(false, 0x201), None);
    assert!(sweep_key(false, u32::MAX) < sweep_key(true, 0));
    assert!(sweep_key(true, 3) < sweep_key(true, 4));
}

/// The car draw's calls (the dll's 0x10001090): the driver from the dll's `0x10005094` below
/// effective class 4, the body from LOD `eff` (`0x100050E0[7·detail + class]`), the wheels from
/// `0x1000516C[class]` (or the traffic's `0x10005188`), none with the flag.
#[test]
fn race_passes_follow_the_tables() {
    let p = |lod, mask| CarPass { lod, mask, flag: false };
    assert_eq!(race_passes(2, 2, false), vec![p(2, 0x80), p(3, 0x50), p(1, 0x20)]);
    assert_eq!(race_passes(3, 0, false), vec![p(3, 0x80), p(4, 0x50), p(2, 0x20)]);
    assert_eq!(race_passes(5, 1, false), vec![p(6, 0x50), p(3, 0x20)]);
    assert_eq!(race_passes(3, 2, true), vec![p(3, 0x80), p(4, 0x50), p(1, 0x20)]);
    // the finer tiers draw a lower LOD for the same class: effective class 2 at tier 3, 1 at tier 4
    assert_eq!(race_passes(3, 3, false), vec![p(2, 0x80), p(3, 0x50), p(2, 0x20)]);
    assert_eq!(race_passes(3, 4, false), vec![p(1, 0x80), p(2, 0x50), p(2, 0x20)]);
    // the driver view: the cabin pass from LOD 2 (tiers 0 … 2) with the flag at class 2 and up,
    // the steering wheel, the hands from tier 2 up
    let f = |lod, mask| CarPass { lod, mask, flag: true };
    let c = |lod, flag| CarPass { lod, mask: 0x10, flag };
    assert_eq!(in_car_passes(0, 0, false), vec![c(2, false), f(1, 0x40)]);
    assert_eq!(in_car_passes(0, 1, false), vec![c(2, false), f(1, 0x40)]);
    assert_eq!(in_car_passes(3, 2, false), vec![c(2, true), f(1, 0x40), f(2, 0x80)]);
    assert_eq!(in_car_passes(3, 2, true), vec![c(2, true), f(1, 0x40)]);
    assert_eq!(in_car_passes(1, 4, false), vec![c(1, false), f(1, 0x40), f(1, 0x80)]);
}

/// `nfs5.dll`'s virtual 2-D screen (dll 0x10003840): (640, 480) at 4:3, (480 · r, 480) above,
/// (640, 640 / r) below.
#[test]
fn virtual_screen_follows_the_aspect() {
    assert_eq!(virtual_screen(640.0, 480.0), (640.0, 480.0));
    assert_eq!(virtual_screen(1024.0, 768.0), (640.0, 480.0));
    let (w, h) = virtual_screen(1280.0, 800.0);
    assert!((w - 768.0).abs() < 1e-3 && h == 480.0);
    let (w, h) = virtual_screen(1280.0, 1024.0);
    assert!(w == 640.0 && (h - 512.0).abs() < 1e-3);
}

/// `nfs5.dll`'s virtual 2-D width (dll 0x10003840): 640 up to 4:3, `480 · w / h` above.
#[test]
fn virtual_width_follows_the_aspect() {
    assert_eq!(virtual_width(640.0, 480.0), 640.0);
    assert_eq!(virtual_width(1024.0, 768.0), 640.0);
    assert_eq!(virtual_width(800.0, 800.0), 640.0);
    assert!((virtual_width(1280.0, 800.0) - 768.0).abs() < 1e-3);
    assert!((virtual_width(1920.0, 1080.0) - 853.3333).abs() < 1e-2);
}

/// 0x43C8AC…0x43C8E9: the LOD, `Base+78 & mask & 0xF0`, and the two flag bytes — the hands
/// (`Base+81` and `+82`) only ever in a flagged call.
#[test]
fn a_part_meets_a_pass_by_its_bytes() {
    let hand = PartInfo { lod: 1, mask: 0x81, inside: true, inside_only: true, move_channel: -1, late: false };
    let driver = PartInfo { inside: false, inside_only: false, ..hand };
    let body = PartInfo { lod: 3, mask: 0x1A, inside: true, inside_only: false, move_channel: -1, late: false };
    assert!(!hand.in_pass(&CarPass { lod: 1, mask: 0x80, flag: false }));
    assert!(hand.in_pass(&CarPass { lod: 1, mask: 0x80, flag: true }));
    assert!(driver.in_pass(&CarPass { lod: 1, mask: 0x80, flag: false }));
    assert!(!driver.in_pass(&CarPass { lod: 1, mask: 0x80, flag: true }));
    assert!(body.in_pass(&CarPass { lod: 3, mask: 0x50, flag: false }));
    assert!(!body.in_pass(&CarPass { lod: 3, mask: 0x20, flag: false }));
    assert!(!body.in_pass(&CarPass { lod: 2, mask: 0x50, flag: false }));
}

/// 0x445B10's coordinates: `1 / size` on the lateral axis, `aspect / size` on the forward one,
/// and the offsets `0.5 + 0.1 · lat / 6`, `0.5 + fwd / 6` of the car against its slice centre.
#[test]
fn sky_planes_follow_the_layer() {
    let at = |pl: [f32; 4], p: Vec3| pl[0] * p.x + pl[1] * p.y + pl[2] * p.z + pl[3];
    let c = Vec3::new(100.0, 5.0, -40.0);
    let (lat, fwd) = (Vec3::X, Vec3::Z);
    let (u, v) = sky_planes(c, c, lat, fwd, 6.0, 0.5);
    assert!((at(u, c) - 0.5).abs() < 1e-5 && (at(v, c) - 0.5).abs() < 1e-5);
    assert!((at(u, c + Vec3::new(3.0, 7.0, 0.0)) - 1.0).abs() < 1e-5);
    assert!((at(v, c + Vec3::new(0.0, 0.0, 6.0)) - 1.0).abs() < 1e-5);
    let o = c + Vec3::new(6.0, 0.0, 6.0);
    let (u, v) = sky_planes(o, c, lat, fwd, 6.0, 0.5);
    assert!((at(u, o) - 0.6).abs() < 1e-5);
    assert!((at(v, o) - 1.5).abs() < 1e-5);
}

/// 0x470E90 for a one-shot piece: 31 frames at `playbackrate=5` run 1.28 ticks a frame and stop
/// once frame 29 is reached; the drift grows as `ticks · rate`.
#[test]
fn piece_sampler_runs_out_and_drifts() {
    use nfs_formats::crp::{AnimFrame, AnimTrack};
    let frames = (0..31).map(|k| AnimFrame { rotation: [0.0, 0.0, 0.0, 1.0], position: [0.0, k as f32, 0.0], scale: [1.0; 3] }).collect();
    let track = AnimTrack { frames };
    let flags = nfs_formats::animdefs::PieceFlags::default();
    let (m, playing) = sample_piece(&track, 0.1 / 5.0, flags, 0.0, Vec3::X, 0);
    assert!(playing && m.w_axis.truncate().length() < 1e-6);
    // 16 ticks = 12.5 frames: y halfway between 12 and 13, x drift 16 · 1.28
    let (m, playing) = sample_piece(&track, 0.1 / 5.0, flags, 0.0, Vec3::X, 16);
    assert!(playing);
    assert!((m.w_axis.y - 12.5).abs() < 1e-4 && (m.w_axis.x - 16.0 * 1.28).abs() < 1e-3, "{m:?}");
    // 29 frames = 37.12 ticks: the last frame, held, and the player done
    let (m, playing) = sample_piece(&track, 0.1 / 5.0, flags, 0.0, Vec3::ZERO, 38);
    assert!(!playing && (m.w_axis.y - 30.0).abs() < 1e-6);
    assert!(sample_piece(&track, 0.1 / 5.0, flags, 0.0, Vec3::ZERO, 37).1);
}

/// `AnimatedSound::eval_pair` (`engine-audio.md` §7.4's `p1`/`p2`, the autobahn train's own
/// ambient-sound path source): a straight-line 5-frame stand-in track, the real
/// `WANIM_BUNDLE_DEFAULT_*` rate/loop rule — `p2` is one 0x20-tick (0.5 s) sample ahead of `p1`.
#[test]
fn animated_sound_samples_p1_and_p2_a_half_second_apart() {
    let frames = (0..5).map(|k| nfs_formats::crp::AnimFrame { rotation: [0.0, 0.0, 0.0, 1.0], position: [k as f32 * 10.0, 0.0, 0.0], scale: [1.0; 3] }).collect();
    let sound = AnimatedSound {
        def: nfs_formats::animdefs::SoundDef { patch_id: 833, range: 300.0, fade_in: 17.0, trigger: 0, fade_out: 0, min_repeat: 0, random_repeat: 0, volume: 100 },
        label: "Locomotive".to_string(),
        track: nfs_formats::crp::AnimTrack { frames },
        seconds_per_frame: WANIM_BUNDLE_DEFAULT_SECONDS_PER_FRAME,
        looping: WANIM_BUNDLE_DEFAULT_LOOPING,
        ambience_index: None,
    };
    // tick 0: p1 at t=0 (frame 0, x=0), p2 at t=0x20/64=0.5 s = 5 frames in, wraps `% (5-2)=%3`
    let (p1, p2) = sound.eval_pair(0);
    assert_eq!(p1, [0.0, 0.0, 0.0]);
    assert_ne!(p1, p2, "p2 is a genuinely later sample, not a repeat of p1");
    // a full tick later, both samples have advanced
    let (p1b, _p2b) = sound.eval_pair(64);
    assert_ne!(p1, p1b);
}

/// 0x438B73…0x438C30: a player walks its table over the duration — frame, next and the
/// fraction between — and stops, keeping its last frame, once the duration is out.
#[test]
fn key_player_walks_its_table() {
    let mut p = KeyPlayer::default();
    p.start(GEAR_GESTURES[0], 1000, 500);
    assert_eq!((p.frame, p.next, p.frac), (0, 10, 0.0));
    // half way: p = 0.5 · 10 = 5 → table[fistp(4.5)] = table[4], table[fistp(5.5)] = table[6]
    p.step(1250);
    assert_eq!((p.frame, p.next), (GEAR_GESTURES[0][4], GEAR_GESTURES[0][6]));
    assert!((p.frac - 1.0).abs() < 1e-6);
    p.step(1499);
    assert!(p.active());
    p.step(1500);
    assert!(!p.active());
    assert_eq!(p.frame, GEAR_GESTURES[0][9]);
}

/// ISS30: the hand's 16…19 gesture (0x438E3A…0x438FEA) is the **horn's**: the driver half reads
/// `car+0xD86`, the horn button, never the handbrake `car+0xD85` (the live original, gdb: Space
/// leaves `R3DCar+0x564` 0 and the arm at its steering frame; H sets both and plays `[4, 16, 19]`
/// over 125 ms, then holds 19). Pressing steps through 16 to the held frame and stops on it.
#[test]
fn the_horn_gesture_ends_on_the_held_hub_frame() {
    let mut p = KeyPlayer::default();
    p.start(&HORN_ON[4], 1000, 125);
    p.step(1000);
    assert_eq!((p.frame, p.next), (4, 4));
    p.step(1062);
    assert_eq!((p.frame, p.next), (4, 16));
    p.step(1100);
    assert_eq!((p.frame, p.next), (16, 19));
    p.step(1125);
    assert!(!p.active());
    // (the keys stay as the last running frame left them; the arm then holds 19.0, 0x439016)
    assert_eq!((p.frame, p.next), (16, 19));
    // letting go goes back to the steering frame
    p.start(&HORN_OFF[4], 2000, 125);
    p.step(2100);
    assert_eq!((p.frame, p.next), (16, 4));
}

/// Every gesture starts and ends on its steering frame, and the horn and reverse tables
/// meet in the held frame (19 / 7) — the tables as the image has them.
#[test]
fn gesture_tables_round_trip() {
    for (i, g) in GEAR_GESTURES.iter().enumerate() {
        assert_eq!((g[0], *g.last().unwrap()), (i as u32, i as u32));
    }
    for i in 0..10 {
        assert_eq!(HORN_ON[i][0], i as u32);
        assert_eq!(HORN_ON[i][2], 19);
        assert_eq!(HORN_OFF[i][0], 19);
        assert_eq!(HORN_OFF[i][2], i as u32);
    }
    for i in 0..5 {
        assert_eq!(*REVERSE_ON[i].last().unwrap(), 7);
        assert_eq!(REVERSE_OFF[i][0], 7);
    }
}
