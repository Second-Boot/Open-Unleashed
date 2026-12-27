use super::*;

/// ISS36-LAMP-FACING: on the shipped cars the lamp normal made from the half-axes (as the glare
/// pass does, [`lamp_normal`]) is close to the stored `L+0x30` for the lamp and its mirrored copy:
/// never more than ~27° off (108 of 1734 more than 5°, `-- --nocapture` lists them), so the
/// sign and the axes' order are right. Some mod cars carry one copied `L+0x30` ~140° off.
#[test]
fn lamp_normal_matches_the_stored_facing_on_shipped_cars() {
    let root = nfs_devdata::need_game!();
    let dir = root.join("GameData").join("CarModel");
    let (mut lamps, mut worst, mut off) = (0, 1.0f32, 0);
    let mut files: Vec<_> = std::fs::read_dir(&dir).unwrap().flatten().map(|e| e.path()).filter(|p| p.extension().is_some_and(|e| e.eq_ignore_ascii_case("crp"))).collect();
    files.sort();
    for p in &files {
        let data = nfs_formats::refpack::decompress_vec(std::fs::read(p).unwrap()).unwrap();
        let crp = nfs_formats::crp::Crp::parse(&data).unwrap();
        for a in crp.articles(&data).unwrap() {
            let Some(ef) = a.parts.iter().find(|e| e.is_part(b"ef")) else { continue };
            let b = crp.entry_data(&data, ef).unwrap();
            if b.len() < 88 || bytes::read_u32(b, 0) != 5 {
                continue;
            }
            let v = |o: usize| MODEL_TO_BODY.transform_vector3(Vec3::new(bytes::read_f32(b, 8 + o), bytes::read_f32(b, 12 + o), bytes::read_f32(b, 16 + o)));
            let (a1, a2, stored) = (v(0x10), v(0x20), v(0x30));
            let flip = |d: Vec3| Vec3::new(-d.x, d.y, d.z);
            let mut pairs = vec![(lamp_normal(a1, a2), stored)];
            if b[8 + 0x48] & 8 != 0 {
                pairs.push((lamp_normal(-a1, flip(a2)), flip(stored)));
            }
            for (n, s) in pairs {
                let d = n.normalize_or_zero().dot(s.normalize_or_zero());
                assert!(d > 0.85, "{}: lamp normal {n} vs stored {s} (dot {d})", p.display());
                if d < 0.996 {
                    eprintln!("{}: dot {d:.3} ({:.0} deg)", p.file_name().unwrap().display(), d.acos().to_degrees());
                    off += 1;
                }
                worst = worst.min(d);
                lamps += 1;
            }
        }
    }
    eprintln!("{lamps} lamps, {off} more than 5 deg off, the lowest dot {worst}");
    assert!(lamps > 500, "only {lamps} lamps checked");
}
