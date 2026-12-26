//! Regression tests against the original game data. Skipped (with a message) when the
//! installation is not present (see docs/en/game-data.md); the values are pinned per known data set
//! (`nfs_devdata::DataSet`: the retail data, the repack), and data that is neither fails.
use nfs_formats::{
    bigf::Bigf,
    crp::Crp,
    fsh::Fsh,
    ini::Ini,
    refpack,
    sav::{AccessorValue, SaveFile},
    scn::{ElementKind, Scene},
    sim::CarSim,
};
use std::path::PathBuf;
use nfs_devdata::{dev_game_root as game_root, need_data_set};

#[test]
fn refpack_roundtrip_sizes() {
    let r = need_data_set!().0;
    for (f, expect) in [("GameData/Track/alps.crp", 6_168_576usize), ("GameData/Track/skidpad.crp", 2_596_864), ("GameData/CarModel/356_1.crp", 2_686_976)] {
        let d = std::fs::read(r.join(f)).unwrap();
        assert!(refpack::is_refpack(&d));
        assert_eq!(refpack::decompress(&d).unwrap().len(), expect, "{f}");
    }
}

#[test]
fn bigf_camera_viv() {
    let r = need_data_set!().0;
    let d = std::fs::read(r.join("GameData/Track/Data/camera.viv")).unwrap();
    let b = Bigf::parse(&d).unwrap();
    assert_eq!(b.entries.len(), 21);
    assert_eq!(b.entries[0].name, "TR00.rho");
    assert_eq!(b.get(&d, "tr00.rho").unwrap().len(), 2048);
}

#[test]
fn fsh_car_and_track() {
    let r = need_data_set!().0;
    let d = std::fs::read(r.join("GameData/CarModel/356_1D.fsh")).unwrap();
    let f = Fsh::parse(&d).unwrap();
    assert_eq!(f.entries.len(), 43);
    let img = f.decode(&d, 0).unwrap();
    assert_eq!((img.width, img.height), (58, 64));
    let t = refpack::decompress(&std::fs::read(r.join("GameData/Track/alps.fsh")).unwrap()).unwrap();
    let f = Fsh::parse(&t).unwrap();
    assert_eq!(f.entries.len(), 169);
    assert_eq!(f.entries[0].name, "cl10");
    let img = f.decode(&t, 0).unwrap();
    assert_eq!((img.width, img.height), (256, 256));
}

/// `FullOval.fsh`'s 45 `0x7B`/`0x29` tiles are the shared `screenfulloval`/`ScreenFullOval.lay`
/// background used by 23 shipped `ID_FULLOVAL` screens (`RE/notes/layouts.md` "carcompare, read
/// 2026-09-29"). The `0x29` palette-to-RGBA conversion is CONFIRMED against the original's
/// converter `0x570820` (`RE/notes/car-model.md` ~589): RGB565 bit-replication
/// (`r << 3 | r >> 2` etc.), alpha 255 unless the raw `u16` is the fixed colour-key `0x0000`.
#[test]
fn fsh_fulloval_0x29_palette_matches_0x570820() {
    let r = need_data_set!().0;
    let d = std::fs::read(r.join("FEData/Art/FullOval.fsh")).unwrap();
    let f = Fsh::parse(&d).unwrap();
    assert_eq!(f.entries[0].name, "fbr0");
    let img0 = f.decode(&d, 0).unwrap();
    // Entry 0 is a flat 32x32 tile, every pixel palette index 0, raw word 0x0001.
    assert_eq!(&img0.rgba[0..4], &[0, 0, 8, 255]);
    assert_eq!(f.entries[40].name, "fb40");
    let img40 = f.decode(&d, 40).unwrap();
    // Entry 40's first pixel is palette index 63, raw word 0x63f0.
    assert_eq!(&img40.rgba[0..4], &[99, 125, 132, 255]);
}

#[test]
fn crp_articles() {
    let r = need_data_set!().0;
    let d = refpack::decompress(&std::fs::read(r.join("GameData/CarModel/356_1.crp")).unwrap()).unwrap();
    let c = Crp::parse(&d).unwrap();
    assert_eq!(c.level.len(), 127);
    let arts = c.articles(&d).unwrap();
    assert_eq!(arts.len(), 115);
    assert_eq!(arts[0].parts.len(), 45);
}

/// Every corner of every shipped car primitive names a vertex and a uv inside its stream windows. A
/// `pr` with a lone `uI` array runs its vertices per corner and indexes its uvs (each index array
/// binds the slot of its own tag, 0x44A363…0x44A384): the 901's `Handle` at LOD 3 is one, six corners
/// over four uvs. Read as a lone `vI` it had no corners of its own and its uvs ran per corner past the
/// window (the dark wedge on the Carrera RS 2.7's door handle at LOD 3).
#[test]
fn car_primitive_corners_stay_in_their_windows() {
    let (r, set) = need_data_set!();
    let (mut lone_uv, mut prims) = (0, 0);
    for e in std::fs::read_dir(r.join("GameData/CarModel")).unwrap().flatten() {
        let p = e.path();
        if p.extension().and_then(|x| x.to_str()).map(|x| x.eq_ignore_ascii_case("crp")) != Some(true) {
            continue;
        }
        let raw = std::fs::read(&p).unwrap();
        let d = refpack::maybe_decompress(&raw).unwrap();
        let c = Crp::parse(&d).unwrap();
        for a in c.articles(&d).unwrap() {
            let g = c.article_geometry(&d, &a).unwrap();
            for q in &g.primitives {
                prims += 1;
                let corners = if q.vertex_indices.is_empty() { q.uv_indices.len().max(q.positions.len()) } else { q.vertex_indices.len() };
                if q.vertex_indices.is_empty() && !q.uv_indices.is_empty() {
                    lone_uv += 1;
                    assert_eq!(q.uv_indices.len(), q.positions.len(), "{} {}: a lone uI runs one corner per vertex", p.display(), g.name);
                }
                for k in 0..corners {
                    let v = if q.vertex_indices.is_empty() { k } else { q.vertex_indices[k] as usize };
                    let u = if q.uv_indices.is_empty() { k } else { q.uv_indices[k] as usize };
                    assert!(v < q.positions.len(), "{} {} lod {}: vertex {v} of {}", p.display(), g.name, q.lod, q.positions.len());
                    if !q.uvs.is_empty() {
                        assert!(u < q.uvs.len(), "{} {} lod {}: uv {u} of {}", p.display(), g.name, q.lod, q.uvs.len());
                    }
                }
            }
        }
    }
    // the repack's four bonus cars (928, 959, GT2, GT3) carry three more
    assert_eq!(lone_uv, set.pick(nfs_devdata::per_set!(retail: 129, repack: 132)), "lone-uI primitives over {prims}");
}

/// Every shipped car material carries `R3DLightLayer`'s block (`lighting.md` §6): the exterior on
/// slot 0, the interior on slot 1, and slot 2 only on env-mapped or window materials.
#[test]
fn car_materials_carry_their_light_layer() {
    let r = need_data_set!().0;
    let mut n = 0;
    for e in std::fs::read_dir(r.join("GameData/CarModel")).unwrap().flatten() {
        let p = e.path();
        if p.extension().and_then(|x| x.to_str()).map(|x| x.eq_ignore_ascii_case("crp")) != Some(true) {
            continue;
        }
        let raw = std::fs::read(&p).unwrap();
        let d = refpack::maybe_decompress(&raw).unwrap();
        let c = Crp::parse(&d).unwrap();
        for m in c.materials(&d).unwrap() {
            let l = m.light.unwrap_or_else(|| panic!("{}: {} has no light block", p.display(), m.render_method));
            match m.render_method.as_str() {
                "CarExt" => assert_eq!(l.slot, 0),
                "CarInt" | "CarIntShd" => assert_eq!(l.slot, 1),
                _ => assert!(l.slot <= 2, "{} slot {}", m.render_method, l.slot),
            }
            n += 1;
        }
    }
    assert!(n > 1000, "{n} materials");
}

#[test]
fn sim_993() {
    let r = need_data_set!().0;
    let s = CarSim::parse(&std::fs::read(r.join("GameData/Simulation/CarData/993coupe36.sim")).unwrap()).unwrap();
    assert_eq!(s.name, "1994 993 Carrera 3.6L");
    assert_eq!(s.mass_kg, 1370.0);
    assert_eq!(s.gear_count, 6);
    assert_eq!(s.gear_ratios, [3.818, 2.15, 1.56, 1.242, 1.024, 0.82]);
    assert_eq!(s.final_drive, 3.444);
    assert_eq!(s.redline_rpm, 6700.0);
}

#[test]
fn scn_all_track_files_parse() {
    let r = need_data_set!().0;
    let mut n = 0;
    for e in std::fs::read_dir(r.join("GameData/Track")).unwrap().flatten() {
        let p = e.path();
        if p.extension().map(|x| x.eq_ignore_ascii_case("scn")).unwrap_or(false) {
            let txt = String::from_utf8_lossy(&std::fs::read(&p).unwrap()).to_string();
            let s = Scene::parse(&txt).unwrap_or_else(|e| panic!("{}: {e}", p.display()));
            assert!(!s.elements.is_empty(), "{}", p.display());
            n += s.elements.len();
        }
    }
    assert_eq!(n, 4513, "parsed {n} elements (1645 triggers + 1538 audio + 716 cameras + 614 geom)");
    let txt = std::fs::read_to_string(r.join("GameData/Track/alps_fstart.scn")).unwrap();
    let s = Scene::parse(&txt).unwrap();
    let t = s.of_kind(&ElementKind::Trigger).next().unwrap();
    assert_eq!(t.position, [-143.124_57, 0.340156, 235.736_01]);
}

#[test]
fn map_ini() {
    let r = need_data_set!().0;
    let ini = Ini::parse(&std::fs::read_to_string(r.join("GameData/Track/alps.map")).unwrap());
    assert_eq!(ini.section("header").unwrap().get_i64("count"), Some(39));
    assert_eq!(ini.section("section1").unwrap().get_i64("startslice"), Some(414));
}

#[test]
fn car_catalog() {
    let (r, set) = need_data_set!();
    let cars = nfs_formats::fedata::parse_car_catalog(&std::fs::read(r.join("FEData/Data/nfs5.car")).unwrap()).unwrap();
    assert_eq!(cars.len(), 109);
    assert_eq!(cars[0].display_name, "'50 356 1100 Cabriolet");
    assert_eq!(cars[0].model, "356_1");
    assert_eq!(cars[0].sim, "356cabrio11");
    assert_eq!(cars[0].sound_set, "sd1b");
    assert_eq!(cars[0].year, 1950);
    assert_eq!(cars[0].paint_sets.len(), 19);
    // the car-compare ratings: acceleration, top speed, braking, handling, overall (+0x324 …)
    assert_eq!(cars[0].compare, [30, 40, 56, 30, 41]);
    // the widget that draws them has stops `c0`, `c50` and `c100`, so the scale is 0..100 — and
    // every record in the file keeps to it, traffic and cops included (they are a flat 50)
    for c in &cars {
        assert!(c.compare.iter().all(|v| (0..=100).contains(v)), "{} {:?}", c.display_name, c.compare);
    }
    assert_eq!(cars[0].paint_sets[0].colours[1], [0xFF, 0x00, 0x00]);
    // every model referenced exists on disk — but the retail data's catalogue names four models it does
    // not ship (the 959, the 928 and the two GT 911s, whose `.crp` only the repack's bonus cars add)
    let mut missing_models: Vec<&str> = cars.iter().filter(|c| !std::fs::read_dir(r.join("GameData/CarModel")).unwrap().flatten().any(|e| e.file_name().to_string_lossy().eq_ignore_ascii_case(&format!("{}.crp", c.model)))).map(|c| c.model.as_str()).collect();
    missing_models.dedup();
    assert_eq!(missing_models, set.pick(nfs_devdata::per_set!(retail: vec!["959", "928", "GT2", "GT3"], repack: vec![])), "catalogue models without a .crp");
    // .sim variants may be missing on disk: the loader falls back to default.sim (RE/notes/loaders.md)
    let empty = cars.iter().filter(|c| c.sim.is_empty()).count();
    eprintln!("catalogue entries without a sim name: {empty}");
    let missing: Vec<&str> = cars.iter().filter(|c| !c.sim.is_empty()).filter(|c| !std::fs::read_dir(r.join("GameData/Simulation/CarData")).unwrap().flatten().any(|e| e.file_name().to_string_lossy().eq_ignore_ascii_case(&format!("{}.sim", c.sim)))).map(|c| c.sim.as_str()).collect();
    assert!(missing.len() <= 5, "missing sims: {missing:?}");
    eprintln!("catalogue sims without a file (default.sim fallback): {missing:?}");
}

#[test]
fn fntf_fonts() {
    let (r, set) = need_data_set!();
    let f = nfs_formats::fnt::Font::parse(&std::fs::read(r.join("GameData/DashHud/UniversC12b.ffn")).unwrap()).unwrap();
    assert_eq!((f.atlas_width, f.atlas_height), set.pick(nfs_devdata::per_set!(retail: (128, 108), repack: (240, 85))));
    let g = f.glyph('0').unwrap();
    assert_eq!((g.width, g.height, g.x, g.y), set.pick(nfs_devdata::per_set!(retail: (7, 12, 116, 37), repack: (8, 13, 166, 44))));
    // the '0' glyph has ink in its interior rows (the repack's has none in its last row; the
    // retail glyph's last row is the bottom of the ring)
    assert!(f.texel(g.x as u32, g.y as u32 + 5) > 9);
    let last = (0..g.width as u32).map(|dx| f.texel(g.x as u32 + dx, g.y as u32 + g.height as u32 - 1) as u32).sum::<u32>();
    assert_eq!(last, set.pick(nfs_devdata::per_set!(retail: 48, repack: 0)));
    let d = nfs_formats::fnt::Font::parse(&std::fs::read(r.join("GameData/DashHud/debug.ffn")).unwrap()).unwrap();
    assert_eq!((d.atlas_width, d.atlas_height, d.glyphs.len()), set.pick(nfs_devdata::per_set!(retail: (128, 43, 96), repack: (256, 60, 224))));
    // the front end's 17 pt font differs per set: the German 3.0 disc ships its own (`nfs_devdata::DE30_DIFFERS`), the
    // build the 14 / 20 / 24 pt fonts are (flags 9), with the umlauts and ß but of 0x80…0x9F only ‘ ’
    let u = nfs_formats::fnt::Font::parse(&std::fs::read(r.join("FEData/Art/Univers17b.ffn")).unwrap()).unwrap();
    assert_eq!((u.atlas_width, u.atlas_height, u.line_height, u.flags, u.glyphs.len()), set.pick(nfs_devdata::per_set!(retail: (256, 242, 55, 0, 224), repack: (240, 141, 21, 1, 159), de30: (256, 193, 49, 9, 193))));
    if set == nfs_devdata::DataSet::De30 {
        let has = |c: char| u.glyph_code(nfs_formats::locale::to_cp1252(c).unwrap() as u16).is_some();
        assert!("ÄÖÜäöüß‘’".chars().all(has) && !"–“”…€".chars().any(has));
    }
}

/// Every character of every shipped `FEStrings.csv` string (all seven languages) against every
/// front-end and HUD font, through the text draw's own lookup (`Font::lookup`: the Windows-1252
/// byte, then the other case, 0x53E270). The characters left over are the ones the original
/// skips — no quad, no advance (0x53DBE9 / 0x53DBFD) — whenever a string holding them is drawn in
/// that font. The repack's expected lists were worked out from the raw bytes of the file and the fonts'
/// key tables alone (`RE/notes/hud.md` "Glyph lookup", 2026-09-26).
#[test]
fn festrings_glyphs_the_fonts_lack() {
    let (r, set) = need_data_set!();
    let csv = std::fs::read(r.join("FEData/Locale/FEStrings.csv")).unwrap();
    let mut used = std::collections::BTreeSet::new();
    for lang in 0..7 {
        let s = nfs_formats::locale::Strings::parse(&csv, lang);
        for t in s.by_id.values().chain(s.fe_by_id.values()).chain(s.hud_by_id.values()) {
            used.extend(t.chars().filter(|&c| c > ' '));
        }
    }
    // every character the table holds is one Windows-1252 byte, so none is lost on the way in
    assert!(used.iter().all(|&c| nfs_formats::locale::to_cp1252(c).is_some()));
    // the accented letters decode to themselves (`Côte d'Azur`, 0xF4)
    assert!(used.contains(&'ô') && used.contains(&'\u{2019}'));
    // (font, what it lacks on the retail data, on the repack, on the German 3.0 data when not the retail list); the retail lists were recorded through the same
    // lookup 2026-12-14 (its fonts carry `!` and no Cyrillic remap)
    let fonts = [
        ("FEData/Art/Univers10b.ffn", "", "!", None),
        ("FEData/Art/Univers11b.ffn", "", "!", None),
        ("FEData/Art/Univers14b.ffn", "", "!", None),
        // the German 3.0 disc's own 17 pt font (`nfs_devdata::DE30_DIFFERS`): 193 glyphs, the Latin-1 half (umlauts, ß)
        // and of 0x80…0x9F only ‘ ’, where the retail one has all 224; the original skips the four the strings use
        ("FEData/Art/Univers17b.ffn", "", "…‘’“”–¡ª°º¿", Some("–“”…")),
        ("FEData/Art/Univers20b.ffn", "", "!", None),
        ("FEData/Art/Univers24b.ffn", "¡ª°º¿ÁÂÃÄÅÇÉÊÍÑÓÕÖÙÜßàáâãäåçèéêìíîñòóôõöùúûü–‘’“”…", "!…‘’“”–¡ª°º¿", None),
        ("FEData/Art/Univers45b.FFN", "¡ª°º¿ÁÂÃÄÅÇÉÊÍÑÓÕÖÙÜßàáâãäåçèéêìíîñòóôõöùúûü–‘’“”…", "!…‘’“”–¡ª°º¿", None), // (it lacks `_` too, which no string holds)
        ("FEData/Art/Univers7b.ffn", "", "!", None),
        ("FEData/Art/Univers8b.ffn", "–“”…", "!…“”–", None),
        ("FEData/Art/UniversC11b.ffn", "", "!", None),
        ("FEData/Art/UniversC11m.ffn", "", "!", None),
        ("FEData/Art/UniversC12b.ffn", "¡ª°º¿ÁÂÃÄÅÇÉÊÍÑÓÕÖÙÜßàáâãäåçèéêìíîñòóôõöùúûü–‘’“”…", "!…‘’“”–¡ª°º¿", None),
        ("GameData/DashHud/UniversC12b.ffn", "#&*+;ª‘“”", "!…‘’“”–¡ª°º¿", None),
        ("GameData/DashHud/debug.ffn", "¡ª°º¿ÁÂÃÄÅÇÉÊÍÑÓÕÖÙÜßàáâãäåçèéêìíîñòóôõöùúûü–‘’“”…", "", None),
        ("GameData/DashHud/instrument.ffn", "¡ª°º¿ÁÂÃÄÅÇÉÊÍÑÓÕÖÙÜßàáâãäåçèéêìíîñòóôõöùúûü–‘’“”…", "", None),
        ("GameData/DashHud/profiler.ffn", "¡ª°º¿ÁÂÃÄÅÇÉÊÍÑÓÕÖÙÜßàáâãäåçèéêìíîñòóôõöùúûü–‘’“”…", "", None),
        ("GameData/DashHud/unviers9b.ffn", "", "!", None),
        // the italic HUD font holds digits and a few signs; the HUD falls back for anything else
        // (it lacks `|` too, which only the tag column holds)
        ("GameData/DashHud/unviers9bi.ffn", "#&*+;ABCDEFGHIJKLMOPQSTUVWXYZabcdefghijklmopqstuvwxyzªÁÂÃÄÅÇÉÊÍÑÓÕÖÙßàáâãäåçèéêìíîñòóôõöùúû‘“”", "#&*+;ABCDEFGHIJKLMOPQSTUVWXYZabcdefghijklmopqstuvwxyz‘“”ªÁÂÃÄÅÇÉÊÍÑÓÕÖÚßàáâãäåçèéêìíîñòóôõöùúû", None),
    ];
    for (file, retail, repack, de30) in fonts {
        let expect = set.pick(nfs_devdata::PerSet { retail, repack, de30 });
        let f = nfs_formats::fnt::Font::parse(&std::fs::read(r.join(file)).unwrap()).unwrap();
        let lacking: String = used.iter().filter(|&&c| f.lookup(c).is_none()).collect();
        // the table's own order is by byte; compare as sets of bytes
        let bytes = |s: &str| s.chars().map(|c| nfs_formats::locale::to_cp1252(c).unwrap()).collect::<std::collections::BTreeSet<u8>>();
        assert_eq!(bytes(&lacking), bytes(expect), "{file}: lacks {lacking:?}");
        eprintln!("{file}: no glyph for {lacking:?}");
    }
}

#[test]
fn career_tables() {
    use nfs_formats::career::*;
    let r = need_data_set!().0;
    let d = r.join("FEData/Data");
    let tracks = parse_track_table(&std::fs::read(d.join("nfs5.trk")).unwrap()).unwrap();
    assert_eq!(tracks.len(), 15);
    let coastal = tracks.iter().find(|t| t.file == "coastal").unwrap();
    assert_eq!((coastal.id, coastal.lock_mode, coastal.circuit), (8, 0, false));
    assert!((300..320).contains(&coastal.name_string_id));
    assert_eq!(coastal.records.len(), 8);
    assert_eq!(coastal.records[0].time, 10496);
    assert!(coastal.records.windows(2).all(|w| w[0].time <= w[1].time));
    assert!(tracks.iter().filter(|t| t.circuit).count() >= 6);

    let trn = parse_tournaments(&std::fs::read(d.join("nfs5.trn")).unwrap()).unwrap();
    assert_eq!(trn.len(), 35);
    let first = trn.iter().find(|t| t.id == 1).unwrap();
    assert_eq!(first.kind, TournamentKind::Era(Era::Classic));
    assert_eq!((first.start_year, first.name_string_id, first.title_string_id), (1950, 2000, 2018));
    assert_eq!(first.opponents.len(), 7);
    assert!(!first.events.is_empty() && first.events.iter().all(|e| tracks.iter().any(|t| t.id as i16 == e.track_id)));
    assert!(first.events.iter().all(|e| (0.3..=1.0).contains(&e.difficulty)));
    assert_eq!(trn.iter().filter(|t| t.is_hidden()).count(), 3);
    assert!(trn.iter().all(|t| t.opponents.iter().all(|o| o.car_id > 0)));
    // `.RACENUMBER`, `+0x52` — `0x4EBDA0` reads a tournament opponent's plate straight from here
    // (`car-model.md` §5.3, read 2026-09-27), not from a draw: −1 on most tournaments, but tournament
    // 27's own record carries an authored plate on six of its seven opponents.
    assert!(trn.iter().flat_map(|t| &t.opponents).any(|o| o.decal == -1));
    let t27 = trn.iter().find(|t| t.id == 27).unwrap();
    assert_eq!(t27.opponents.iter().map(|o| o.decal).collect::<Vec<_>>(), vec![6, 12, 35, 45, 77, 19, -1]);

    let parts = parse_parts(&std::fs::read(d.join("nfs5.prt")).unwrap()).unwrap();
    assert_eq!(parts.len(), 683);
    assert!(parts.iter().any(|p| p.name_string_id == 5016 && p.kind == 3));
    assert!(parts.iter().filter(|p| (0.0..=100.0).contains(&p.condition)).count() >= 682, "one record (#347) stores -65");
    let mut ids: Vec<i16> = parts.iter().map(|p| p.id).collect();
    ids.sort();
    ids.dedup();
    assert_eq!(ids.len(), parts.len(), "part ids are unique");

    let per = parse_personalities(&std::fs::read(d.join("nfs5.per")).unwrap()).unwrap();
    assert_eq!(per.len(), 35);
    assert!(per.iter().all(|p| p.skill.iter().all(|s| (0.0..=1.5).contains(&s[0]))));

    let fac = parse_missions(&std::fs::read(d.join("nfs5.fac")).unwrap()).unwrap();
    assert_eq!(fac.len(), 34);
    assert!(fac.iter().all(|m| (1..=3).contains(&m.stage)));
    let m0 = &fac[0];
    assert_eq!((m0.code.as_str(), m0.track_id, m0.scene, m0.car_id, m0.time_limit_s, m0.narrator), ("0M01", 32, 1, 161, Some(27), 5));
    assert_eq!(m0.cone_rule, Some(nfs_formats::career::ConeRule::PenaltySeconds(1)));
    assert_eq!(m0.scene_file("skidpad").as_deref(), Some("skidpad_st1.scn"));
    let race = fac.iter().find(|m| m.code == "2m05").unwrap();
    assert!(race.is_race() && race.min_rank == Some(1) && race.opponents[0].0 == 24);
    let delivery = fac.iter().find(|m| m.code == "1m06").unwrap();
    assert!(delivery.backwards && delivery.police && delivery.damage_limit_pct == Some(5) && delivery.traffic_level == 4 / 2);

    let strings = nfs_formats::locale::Strings::parse(&std::fs::read(r.join("FEData/Locale/FEStrings.csv")).unwrap(), 0);
    assert_eq!(strings.get(521), Some("CLASSIC ERA"));
    assert_eq!(strings.get(2018), Some("356 Challenge"));
    assert_eq!(strings.get(0), Some("Hello, World!"));
    assert!(trn.iter().all(|t| strings.get(t.title_string_id).is_some()));
}

/// `RE/notes/savegame.md` §7: the shipped `nfs5.trk` seeds `SaveData\nfs5.trk`, the fixup fills
/// every zero-time slot with `"n/a"` / 359 999, and insertion is a strict `<` with a shift.
#[test]
fn track_record_file_fixup_and_insert() {
    let r = need_data_set!().0;
    let d = std::fs::read(r.join("FEData/Data/nfs5.trk")).unwrap();
    assert_eq!(d.len(), 15 * 1192);
    let mut f = nfs_formats::career::TrackRecordFile::load(&d).unwrap();
    assert_eq!(f.count(), 15);

    // Coastal (id 8) ships with the fastest time 10496 held by Alberta.
    let coastal = f.index_of(8).expect("track 8");
    let e = f.entries(coastal);
    assert_eq!((e[0].driver.as_str(), e[0].time), ("Alberta", 10_496));
    assert_eq!(e[7].time, 18_432);

    // skidpad ships with all-zero entries, so every slot becomes the sentinel.
    let skid = (0..f.count()).find(|i| f.entries(*i)[0].time == nfs_formats::career::NO_RECORD_TIME).expect("an empty track");
    assert!(f.entries(skid).iter().all(|e| e.driver == "n/a" && e.time == nfs_formats::career::NO_RECORD_TIME));

    assert_eq!(f.insert(8, "Player", "911 GT1", 10_496), Some(1), "an equal time goes behind the holder");
    assert_eq!(f.insert(8, "Player", "911 GT1", 10_000), Some(0));
    let e = f.entries(coastal);
    assert_eq!(e[0].time, 10_000);
    assert_eq!((e[1].driver.as_str(), e[1].time), ("Alberta", 10_496));
    assert_eq!(e[2].driver, "Player");
    assert_eq!(e[7].time, 15_000, "the two slowest holders were pushed off");
    assert_eq!(f.insert(8, "Player", "911 GT1", 999_999), None);
    assert_eq!(f.raw.len(), d.len(), "the array keeps its size");
}

/// `GameData/Track/animdefs.txt` — the shipped object definitions (`RE/notes/crp-geometry.md` §7).
#[test]
fn animdefs_parses_the_shipped_file() {
    let Some(root) = game_root() else {
        eprintln!("skipping: no game data");
        return;
    };
    let p = root.join("GameData").join("Track").join("animdefs.txt");
    let Ok(bytes) = std::fs::read(&p) else {
        eprintln!("skipping: no animdefs.txt");
        return;
    };
    let text: String = bytes.iter().map(|&b| nfs_formats::locale::cp1252(b)).collect();
    let defs = nfs_formats::animdefs::AnimDefs::parse(&text);
    // 64 `SECTION:ANIM` blocks, all kept in file order; three tags appear twice (`WELD`, `GATE`,
    // `FTRK`) and 0x47ED90's linear search finds the **first** of each
    assert_eq!(defs.len(), 64);
    assert_eq!(defs.get("WELD").map(|d| d.collide_type.as_str()), Some("kCylinder"));
    // a tag with no definition falls back to the file's first, `ENDW` (0x47EDCC)
    assert_eq!(defs.lookup(u32::from_le_bytes(*b"RHEL")).map(|d| d.tag.as_str()), Some("ENDW"));
    assert!(defs.lookup(0).is_none());

    // the cone the skill tests count (`skill-tests.md` §5.3)
    let cone = defs.get("CONE").expect("CONE");
    assert_eq!(cone.collide_type, "kSmackable");
    assert_eq!(cone.audio_type, "kAudPylon");
    assert_eq!(cone.mass, 20.0);

    // the barrier boxes the port already puts in the wall set
    assert_eq!(defs.get("ENDW").map(|d| d.collide_type.as_str()), Some("kBox"));

    // the one shipped `SECTION:Audio` (`COVERAGE-2026-09-26.md` §14.13.1/§14.38): the Autobahn
    // train's ambient sound, `tag=TRAN` with no `ANIM` definition of its own
    assert_eq!(defs.sounds().count(), 1);
    assert!(defs.get("TRAN").is_none(), "TRAN has an Audio section but no ANIM of its own");
    let tran = defs.sound_by_tag("TRAN").expect("the shipped TRAN SoundDef");
    assert_eq!(tran.patch_id, 833);
    assert_eq!(tran.range, 300.0);
    assert_eq!(tran.fade_in, 17.0);
    assert_eq!(tran.trigger, 0);
    assert_eq!(tran.fade_out, 0);
    assert_eq!(tran.min_repeat, 0);
    assert_eq!(tran.random_repeat, 0);
    assert_eq!(tran.volume, 100);

    // the animated props: a docker loops at the default rate, the sign has two speed groups
    let doc = defs.get("DOC2").expect("DOC2");
    let p = doc.resting_pieces().next().expect("a resting piece");
    assert!(p.flags.looping);
    assert_eq!(p.playback_rate, 1.0);
    assert_eq!(doc.ticks_per_vert_frame, Some(3));

    let rates: Vec<f32> = defs.iter().flat_map(|d| d.pieces.iter().map(|(_, p)| p.playback_rate)).collect();
    assert!(rates.contains(&3.0) && rates.contains(&5.0) && rates.contains(&8.0));
    assert!(rates.iter().all(|r| *r > 0.0), "every piece has a usable rate");

    // every piece names the article whose track it plays
    let pieces: Vec<_> = defs.iter().flat_map(|d| d.pieces.iter().map(|(_, p)| p)).collect();
    assert!(pieces.len() >= 20);
    assert!(pieces.iter().all(|p| p.quat_group.is_some() || p.vert_group.is_some()));
}

/// The animated articles of a track: `Anim` gives the frame count, `Anqt` exactly 52 bytes a frame,
/// and every rotation is a unit quaternion (`RE/notes/crp-geometry.md` §7).
#[test]
fn track_animation_tracks_decode() {
    let Some(root) = game_root() else {
        eprintln!("skipping: no game data");
        return;
    };
    let p = root.join("GameData").join("Track").join("alps.crp");
    let Ok(raw) = std::fs::read(&p) else {
        eprintln!("skipping: no alps.crp");
        return;
    };
    let data = nfs_formats::refpack::maybe_decompress(&raw).unwrap().into_owned();
    let crp = nfs_formats::crp::Crp::parse(&data).unwrap();
    let arts = crp.articles(&data).unwrap();

    let mut animated = 0;
    let mut heli = None;
    for a in &arts {
        let Some(track) = crp.article_animation(&data, a) else { continue };
        animated += 1;
        assert!(track.frames.len() >= 2);
        for f in &track.frames {
            let q = f.rotation;
            let n = (q[0] * q[0] + q[1] * q[1] + q[2] * q[2] + q[3] * q[3]).sqrt();
            assert!((n - 1.0).abs() < 1e-3, "a frame's rotation is a unit quaternion, got {n}");
        }
        let g = crp.article_geometry(&data, a).unwrap();
        if g.name == "RESCUEHELI" {
            heli = Some(track);
        }
    }
    assert_eq!(animated, 32, "alps has 32 animated articles");

    // the rescue helicopter's own track, and how the sampler walks it at the default ten frames a
    // second (`animdefs.txt` seeds `playbackrate` with 1.0)
    let heli = heli.expect("RESCUEHELI");
    assert_eq!(heli.frames.len(), 101);
    assert_eq!(heli.sample(0.0, 0.1, true), (0, 1, 0.0));
    assert_eq!(heli.sample(0.15, 0.1, true), (1, 2, 0.5));
    // looping wraps at frames − 2, so the last two frames are the seam
    assert_eq!(heli.sample(99.0 * 0.1, 0.1, true).0, 0);
    // a one-shot holds the last frame instead
    assert_eq!(heli.sample(99.0 * 0.1, 0.1, false), (100, 100, 0.0));
}

/// Every shipped `Track/Sky/*.txt` parses, and the two block shapes both appear.
#[test]
fn sky_definitions() {
    let Some(r) = game_root() else { return };
    let dir = r.join("GameData/Track/Sky");
    let mut files: Vec<_> = std::fs::read_dir(&dir)
        .unwrap()
        .filter_map(|e| e.ok())
        .map(|e| e.path())
        .filter(|p| p.extension().map(|x| x.eq_ignore_ascii_case("txt")).unwrap_or(false))
        .collect();
    files.sort();
    assert!(files.len() >= 15, "{} sky files", files.len());
    let (mut basic, mut multi) = (0, 0);
    for p in &files {
        let text = String::from_utf8_lossy(&std::fs::read(p).unwrap()).into_owned();
        let f = nfs_formats::sky::SkyFile::parse(&text).unwrap_or_else(|e| panic!("{}: {e}", p.display()));
        assert!(!f.blocks.is_empty(), "{}", p.display());
        for b in &f.blocks {
            match b.kind {
                nfs_formats::sky::SkyKind::Basic { .. } => basic += 1,
                nfs_formats::sky::SkyKind::Multi { .. } => multi += 1,
                _ => {}
            }
            assert_eq!(b.regions[0].layers.len(), b.kind.layers());
            // a region always names at least the base layer
            assert!(b.regions[0].layers[0].map.is_some(), "{} has no base sky map", p.display());
        }
    }
    assert!(basic > 0 && multi > 0, "basic {basic}, multi {multi}");
    // coastal is the sunset track and asks for `sm1b`, not the `st1a` everything else uses
    let coastal = String::from_utf8_lossy(&std::fs::read(dir.join("Coastal.txt")).unwrap()).into_owned();
    let f = nfs_formats::sky::SkyFile::parse(&coastal).unwrap();
    assert_eq!(f.for_capability("HIGH").unwrap().regions[0].layers[0].map.as_deref(), Some("sm1b"));
    // `SKYRENDERING` 0 ("off") asks for `low` blocks, which no track file has; 1 `medium`, 2 `high`
    // (0x45FCA5, the words at 0x5CF3A0); `farmland` spells its `medium` in lower case
    for name in ["Coastal.txt", "Farmland.txt", "Canyon.txt"] {
        let t = String::from_utf8_lossy(&std::fs::read(dir.join(name)).unwrap()).into_owned();
        let f = nfs_formats::sky::SkyFile::parse(&t).unwrap();
        assert!(f.for_level(0).is_empty(), "{name}");
        assert_eq!(f.for_level(1).iter().map(|b| b.capability.to_ascii_lowercase()).collect::<Vec<_>>(), ["medium"], "{name}");
        assert_eq!(f.for_level(2).iter().map(|b| b.capability.to_ascii_lowercase()).collect::<Vec<_>>(), ["high"], "{name}");
    }
    let d = String::from_utf8_lossy(&std::fs::read(dir.join("default.txt")).unwrap()).into_owned();
    let f = nfs_formats::sky::SkyFile::parse(&d).unwrap();
    assert_eq!(f.for_level(0).len(), 2);
    // its one `HIGH` block is `ADDITIVE`, which builds no level
    assert!(f.for_level(2).is_empty());
    // SHADOW-OVERCAST: only Industrial's layers cover the sun ("Does this layer block the sun" YES in both blocks; every other file NO)
    let covering: Vec<String> = files
        .iter()
        .filter(|p| nfs_formats::sky::SkyFile::parse(&String::from_utf8_lossy(&std::fs::read(p).unwrap())).unwrap().blocks_the_sun())
        .map(|p| p.file_name().unwrap().to_string_lossy().to_ascii_lowercase())
        .collect();
    assert_eq!(covering, ["industrial.txt"]);
}

/// `BndP` gives every car the same body: a wheel-contact quad on the ground, two end boxes and a
/// roof quad, plus whatever its style adds (`RE/notes/car-model.md` §12).
#[test]
fn car_body_points() {
    let Some(r) = game_root() else { return };
    let dir = r.join("GameData/CarModel");
    // expected wheel-quad span from the model itself; the `.sim` agrees for the road cars but not
    // for the GT1, whose simulation block carries 2400 mm against the model's 2658
    for (model, sim, quad_mm, sim_agrees) in [("993", "993coupe36", 2304.0, true), ("Boxster", "Boxster25", 2434.0, true), ("GT1", "GT1race", 2658.0, false)] {
        let Ok(raw) = std::fs::read(dir.join(format!("{model}.crp"))) else { continue };
        let data = nfs_formats::refpack::maybe_decompress(&raw).unwrap().into_owned();
        let crp = nfs_formats::crp::Crp::parse(&data).unwrap();
        let recs = crp.bound_points(&data).unwrap();
        let default: Vec<[f32; 3]> = recs.iter().filter(|r| r.style_slot == 0).flat_map(|r| r.points.iter().copied()).collect();
        assert_eq!(default.len(), 24, "{model}: default body point count");
        // the four lowest points are the wheel contact set, on the ground plane
        let mut by_y = default.clone();
        by_y.sort_by(|a, b| a[1].total_cmp(&b[1]));
        let ground = &by_y[..4];
        assert!(ground.iter().all(|p| p[1].abs() < 0.01), "{model}: the lowest four are not on y = 0");
        let (zmin, zmax) = ground.iter().fold((f32::MAX, f32::MIN), |(a, b), p| (a.min(p[2]), b.max(p[2])));
        let span = (zmax - zmin) * 1000.0;
        assert!((span - quad_mm).abs() < 20.0, "{model}: wheel quad spans {span} mm, expected {quad_mm}");
        // and it is a quad, symmetric about the centreline
        let (xmin, xmax) = ground.iter().fold((f32::MAX, f32::MIN), |(a, b), p| (a.min(p[0]), b.max(p[0])));
        assert!((xmin + xmax).abs() < 0.05, "{model}: wheel quad is not centred ({xmin}..{xmax})");
        // the road cars' `.sim` wheelbase matches the model's wheel quad to a few centimetres
        let sim_path = r.join("GameData/Simulation/CarData").join(format!("{sim}.sim"));
        if let Ok(d) = std::fs::read(&sim_path) {
            let s = nfs_formats::sim::CarSim::parse(&d).unwrap();
            let close = (s.wheelbase_mm - span).abs() < 60.0;
            assert_eq!(close, sim_agrees, "{sim}: sim {} mm against a {span} mm wheel quad", s.wheelbase_mm);
        }
    }
}

/// The sky colour records of `Track/Sky/<Track>.bin` read as the sky each track actually has.
#[test]
fn sky_background_colours() {
    let Some(r) = game_root() else { return };
    let dir = r.join("GameData/Track/Sky");
    let want: [(&str, [u8; 3]); 6] = [
        ("Monaco1.bin", [0, 0, 0]),          // the night circuits
        ("Coastal.bin", [254, 210, 196]),    // sunset
        ("Forest.bin", [119, 187, 254]),     // plain sky blue
        ("Castle.bin", [254, 194, 125]),     // late afternoon
        ("Industrial.bin", [93, 63, 21]),    // night, sodium-lit
        ("alps.bin", [128, 128, 144]),       // overcast, and the one track with a gradient
    ];
    for (file, rgb) in want {
        let Ok(d) = std::fs::read(dir.join(file)) else { continue };
        let s = nfs_formats::sky::SkyBin::parse(&d).unwrap_or_else(|e| panic!("{file}: {e}"));
        assert_eq!(s.version, if file.starts_with("Monaco.") { 7 } else { 9 }, "{file}");
        let bg = s.background().unwrap_or_else(|| panic!("{file}: no colour record"));
        let got = [(bg[0] * 254.0).round() as u8, (bg[1] * 254.0).round() as u8, (bg[2] * 254.0).round() as u8];
        assert_eq!(got, rgb, "{file}");
    }
    // alps is the only shipped track whose sky colour is a gradient, and its two weather regions differ
    let d = std::fs::read(dir.join("alps.bin")).unwrap();
    let s = nfs_formats::sky::SkyBin::parse(&d).unwrap();
    let c = s.colours[0].unwrap();
    assert!(c.gradient[0] && c.gradient[1]);
    assert_ne!(c.rgb[0][0], c.rgb[0][1], "alps sky is a ramp");
}

/// The sun 0x461090 places from the sky configuration (`RE/notes/lighting.md` §6): overhead where
/// the offset is zero (autobahn), off to one side on coastal.
#[test]
fn sky_bin_sun() {
    let Some(r) = game_root() else { return };
    let dir = r.join("GameData/Track/Sky");
    let sun = |f: &str| nfs_formats::sky::SkyBin::parse(&std::fs::read(dir.join(f)).unwrap()).unwrap().sun_position();
    let a = sun("Autobahn.bin");
    // (0, 76.724·0.576, 0): only the dome's height, scaled
    assert!(a[0].abs() < 1e-4 && a[2].abs() < 1e-4 && (a[1] - 76.724 * 0.5760).abs() < 0.05, "{a:?}");
    let c = sun("Coastal.bin");
    // a = −289.1, b = −204.1, turned by 0.6224 turn, raised 44.39 − 0.0002·(a² + b²), × 0.236
    let (a0, b0, t, g) = (-289.116f32, -204.082f32, 0.6224f32 * std::f32::consts::TAU, 0.2360f32);
    let want = [(t.cos() * a0 + t.sin() * b0) * g, (44.388 - 0.0002 * (a0 * a0 + b0 * b0)) * g, (t.cos() * b0 - t.sin() * a0) * g];
    for k in 0..3 {
        assert!((c[k] - want[k]).abs() < 0.2, "{c:?} vs {want:?}"); // the constants above are rounded
    }
}

/// The rest of `Track/Sky/<Track>.bin`: the ring geometry, the sixteen horizon quads and the three
/// per-slice keyframe tracks (`RE/RENDERING.md`, sky `.bin`).
#[test]
fn sky_bin_rings_and_tracks() {
    let Some(r) = game_root() else { return };
    let dir = r.join("GameData/Track/Sky");
    let Ok(d) = std::fs::read(dir.join("Coastal.bin")) else { return };
    let s = nfs_formats::sky::SkyBin::parse(&d).unwrap();
    // region A's ring: 1500 m across, 44.4 m up, turned 0.6224 of a turn (224°)
    assert!((s.rings[0].radius - 1500.0).abs() < 0.5, "{:?}", s.rings[0]);
    assert!((s.rings[0].height - 44.4).abs() < 0.5, "{:?}", s.rings[0]);
    assert!((s.rings[0].angle_turns - 0.6224).abs() < 1e-3, "{:?}", s.rings[0]);
    // the `horz` texture is a 4 × 2 grid, and Coastal mirrors the second half of the ring
    assert_eq!((s.tile_cols, s.tile_rows), (4, 2));
    assert_eq!(s.segments[0].tile, 0);
    assert_eq!(s.segments[7].tile, 7);
    assert_eq!((s.segments[8].tile, s.segments[8].mirror), (7, 1));
    // tile 5 of a 4 × 2 grid is column 1 of row 1
    let uv = s.segment_uv(5);
    assert!((uv[0] - 0.25).abs() < 1e-6 && (uv[1] - 0.5).abs() < 1e-6, "{uv:?}");
    assert!((uv[2] - 0.505).abs() < 1e-3 && (uv[3] - 0.99).abs() < 1e-3, "{uv:?}");
    // a mirrored quad swaps its two u's
    let uv8 = s.segment_uv(8);
    assert!(uv8[0] > uv8[1], "{uv8:?}");
    // the three tracks stop at the first negative slice
    assert_eq!(s.track_a.len(), 13);
    assert_eq!(s.track_b.len(), 17);
    assert_eq!(s.track_c.len(), 13);
    assert_eq!(s.track_a[0].0, 0);
    assert_eq!(s.track_a[1], (100, 1.0));
    // and the sampler interpolates between them
    let lap = 1500;
    assert!((s.sample_track_a(100, lap).unwrap() - 1.0).abs() < 1e-6);
    let mid = s.sample_track_a(50, lap).unwrap();
    assert!((0.0..=1.0).contains(&mid) && mid > 0.4 && mid < 0.6, "{mid}");

    // Monaco's horizon is one row of four tiles, hand-placed, and its ring is rotated 0.223
    let Ok(d) = std::fs::read(dir.join("Monaco1.bin")) else { return };
    let m = nfs_formats::sky::SkyBin::parse(&d).unwrap();
    assert_eq!((m.tile_cols, m.tile_rows), (4, 1));
    assert_eq!(m.colour_rotation, 5);
    assert_eq!(m.segment_colour(0), [5, 6]);
    assert_eq!(m.segment_colour(11), [0, 1]);
    assert!((m.rings[0].angle_turns - 0.223).abs() < 1e-3);
    // region B is the same default everywhere it was never authored
    assert!((m.rings[1].radius - 1000.0).abs() < 0.5 && (m.rings[1].height + 75.0).abs() < 0.5);
}

/// The sky colour record is chosen by the `SKYRENDERING` option, stepping down past the records the
/// track left disabled (`0x459950`).
#[test]
fn the_sky_colour_record_steps_down_to_an_enabled_one() {
    let Some(r) = game_root() else { return };
    let dir = r.join("GameData/Track/Sky");
    // monaco enables record 0 only, so every detail level lands on it
    let Ok(d) = std::fs::read(dir.join("Monaco1.bin")) else { return };
    let m = nfs_formats::sky::SkyBin::parse(&d).unwrap();
    for detail in 0..4 {
        assert_eq!(m.colour_index(detail), 0, "detail {detail}");
    }
    // coastal enables 0, 1 and 2 but not 3, so 3 falls back to 2 and the rest are themselves
    let Ok(d) = std::fs::read(dir.join("Coastal.bin")) else { return };
    let c = nfs_formats::sky::SkyBin::parse(&d).unwrap();
    assert_eq!((c.colour_index(0), c.colour_index(1), c.colour_index(2), c.colour_index(3)), (0, 1, 2, 2));
    // and the two records really are different skies
    assert_ne!(c.background_for(0), c.background_for(1));
}

/// A car's own `.loc`: the strings the showcase screens read (`nfs_formats::loc`).
#[test]
fn car_locale_files() {
    let r = need_data_set!().0;
    let dir = r.join("FEData/Locale");
    let mut files: Vec<PathBuf> = std::fs::read_dir(&dir)
        .unwrap()
        .flatten()
        .map(|e| e.path())
        .filter(|p| p.extension().is_some_and(|e| e.eq_ignore_ascii_case("loc")))
        // `festrings.loc` and `hud.loc` are the game's own string tables, not a car's — the same
        // container, keyed by string id (`festrings_loc_and_hud_loc`). Their headers' offsets 1…6
        // do not lead to a `LOCL` block in this install. *(Corrected 2026-09-27: this said they
        // were a different arrangement.)*
        .filter(|p| !["festrings.loc", "hud.loc"].iter().any(|n| p.file_name().is_some_and(|f| f.eq_ignore_ascii_case(n))))
        .collect();
    files.sort();
    assert_eq!(files.len(), 97);
    let d = std::fs::read(dir.join("1948356.loc")).unwrap();
    let l = nfs_formats::loc::LocFile::parse(&d, 0).unwrap();
    assert_eq!(l.entries.len(), 44);
    assert_eq!(l.get(1), Some("American"));
    assert_eq!(l.get(2), Some("4 cylinder \"Boxer\""));
    assert_eq!(l.get(3), Some("1131cc"));
    assert_eq!(l.get(7), Some("84 mph"));
    assert_eq!(l.get(11), Some("3860 mm"));
    // an entry the car has nothing for is empty, not missing
    assert_eq!(l.get(8), None);
    // every shipped file parses, in every one of the seven languages the header declares. A few
    // are stubs — `1953356Cabrio13S.loc` is 172 bytes, seven blocks of nothing — so an empty list
    // is a valid answer; what is checked is that every one of the 99 files decodes.
    let mut filled = 0;
    for f in &files {
        let d = std::fs::read(f).unwrap();
        for lang in 0..7 {
            let l = nfs_formats::loc::LocFile::parse(&d, lang).unwrap_or_else(|e| panic!("{}: {e}", f.display()));
            if lang == 0 && !l.entries.is_empty() {
                filled += 1;
            }
        }
    }
    assert!(filled >= 90, "only {filled} of {} .loc files carry strings", files.len());
}

/// `FEStrings.loc` and `hud.loc` through the game's own lookup (`nfs_formats::loc::LocTable`,
/// 0x536DA0): the index, the bsearch and block 0. On the retail data block 0 is English
/// (Windows-1252) and the header's seven offsets each lead to a `LOCL`; on the repack it is Russian
/// Windows-1251 and the header's six other offsets do not lead to a `LOCL` (the blocks are in the
/// file, at other offsets: whoever put the Russian block in did not rewrite the header).
#[test]
fn festrings_loc_and_hud_loc() {
    use nfs_formats::loc::LocTable;
    let (r, set) = need_data_set!();
    // the text as its block's bytes: Windows-1252 for the retail strings, Windows-1251 for the repack's
    let bytes = |s: &str| -> Vec<u8> {
        s.chars()
            .map(|c| match c {
                'А'..='я' => (c as u32 - 'А' as u32 + 0xC0) as u8,
                c => nfs_formats::locale::to_cp1252(c).unwrap(),
            })
            .collect()
    };
    let fe = LocTable::parse(std::fs::read(r.join("FEData/Locale/FEStrings.loc")).unwrap()).unwrap();
    assert_eq!((fe.language_count(), fe.language()), (7, 0));
    assert_eq!(fe.index().len(), 2846);
    // 539 is listed twice (indices 183, 184); the bsearch lands on the second
    assert_eq!(fe.ids().len(), 2845);
    let fe_strings = [
        (539, "Class 3 / Modern", "Класс 3 / Модерн"),
        (0, "Hello, World!", "Здравствуй, Мир!"),
        (612, "n/a", "н/д"),
        (521, "CLASSIC ERA", "КЛАССИКА"),
        (300, "Normandie", "Нормандия"),
        // the translation keeps the source's trailing blanks
        (2550, "PARTS AVAILABLE FOR %s", "КУПИТЬ ЗАПЧАСТИ ДЛЯ %s    "),
        (18161, "Test Driver", "Испытатель"),
    ];
    for (id, retail, repack) in fe_strings {
        assert_eq!(fe.get(id), Some(&bytes(set.pick(nfs_devdata::per_set!(retail: retail, repack: repack)))[..]), "FEStrings {id}");
    }
    assert_eq!(fe.get(3), None);
    let d = std::fs::read(r.join("FEData/Locale/FEStrings.loc")).unwrap();
    let tag = |o: u32| &d[o as usize..o as usize + 4];
    assert_eq!(tag(fe.block_offset(0).unwrap()), b"LOCL");
    let other_locl = (1..7).filter(|&l| tag(fe.block_offset(l).unwrap()) == b"LOCL").count();
    assert_eq!(other_locl, set.pick(nfs_devdata::per_set!(retail: 6, repack: 0)));

    let hud = LocTable::parse(std::fs::read(r.join("GameData/DashHud/hud.loc")).unwrap()).unwrap();
    assert_eq!(hud.index().len(), 252);
    // the four ids both tables use (18161, 18164): the HUD's own meaning
    let hud_strings = [
        (10, "gear", "передача"),
        (12, "damage", "повреждения"),
        (18161, "WINNINGS", "ПРИЗ  "),
        (18164, "Observe previous car", "Осмотреть предыдущую машину"),
    ];
    for (id, retail, repack) in hud_strings {
        assert_eq!(hud.get(id), Some(&bytes(set.pick(nfs_devdata::per_set!(retail: retail, repack: repack)))[..]), "hud {id}");
    }
    // the bytes 0x80…0xBF block 0 holds, by count. Retail: the typographic quotes and dashes (0x91…0x94)
    // and `…` 0x85. Repack: none in the front end's, `…` 0x85 twice in the HUD's ("настройки…",
    // "выход…"); everything else is ASCII or a Cyrillic letter 0xC0…0xFF
    let high = |t: &LocTable| -> std::collections::BTreeMap<u8, usize> {
        let mut m = std::collections::BTreeMap::new();
        for b in t.ids().iter().filter_map(|&id| t.get(id.into())).flat_map(|s| s.iter().copied().filter(|b| (0x80..0xC0).contains(b))) {
            *m.entry(b).or_insert(0) += 1;
        }
        m
    };
    let map = |v: &[(u8, usize)]| v.iter().copied().collect::<std::collections::BTreeMap<u8, usize>>();
    assert_eq!(high(&fe), map(set.pick(nfs_devdata::per_set!(retail: &[(0x85, 4), (0x91, 1), (0x92, 113), (0x93, 2), (0x94, 2)], repack: &[]))));
    assert_eq!(high(&hud), map(set.pick(nfs_devdata::per_set!(retail: &[(0x85, 3), (0x92, 77)], repack: &[(0x85, 2)]))));
}

/// The `.mad` container walks to the last byte of every shipped movie, and every video chunk's
/// bitstream is consumed to its payload length (`RE/notes/mad.md` §10).
#[test]
fn mad_frames_consume_their_payload() {
    let root = need_data_set!().0;
    let dir = root.join("FEData").join("Movies");
    let mut files = 0;
    for e in std::fs::read_dir(&dir).expect("Movies") {
        let p = e.expect("entry").path();
        if !p.extension().is_some_and(|x| x.eq_ignore_ascii_case("mad")) {
            continue;
        }
        let d = std::fs::read(&p).expect("mad");
        // the chunk walk covers the file exactly
        let covered: usize = nfs_formats::mad::chunks(&d).map(|c| c.data.len()).sum();
        assert_eq!(covered, d.len(), "{p:?}: chunks cover {covered} of {}", d.len());

        let tables = nfs_formats::mad::MadTables::standard();
        let video: Vec<_> = nfs_formats::mad::chunks(&d).filter(|c| c.is_video()).take(120).map(|c| c.data.to_vec()).collect();
        let h = nfs_formats::mad::MadHeader::parse(&video[0]).expect("header");
        let mut dec = nfs_formats::mad::MadDecoder::new(tables, &h);
        let mut tight = 0usize;
        for c in &video {
            let payload = c.len() - nfs_formats::mad::MAD_HEADER_SIZE;
            let used = dec.decode_chunk(c).expect("decode");
            // the reader keeps its 32-bit window full, so `8·pos − avail` is the bit count with
            // `avail` 16…32 — up to four bytes ahead. A frame read at the wrong length lands well
            // outside that.
            assert!(used >= payload && used <= payload + 16, "{p:?}: consumed {used} of {payload}");
            tight += usize::from(used <= payload + 4);
        }
        // 3346 of the 3357 frames across the twelve movies land inside that bound; the threshold
        // guards against a regression rather than claiming perfection (`RE/notes/mad.md` §10)
        assert!(tight * 20 >= video.len() * 19, "{p:?}: only {tight} of {} frames landed exactly", video.len());
        files += 1;
    }
    assert!(files >= 10, "expected the twelve shipped movies, found {files}");
}

/// A frame whose bitstream stops before its last macroblock reads the macroblock out of the bytes that follow the chunk in
/// the file, as the original's buffer-wide bit reader does (`RE/notes/mad.md` §10). The digests are FNV-1a 64 of the
/// surfaces dumped from the running original (gdb at 0x4DD0EC, the frame's macroblock loop over): ch6 chunks 122 / 148 /
/// 999 and ch4 chunk 386 — each ends 14 to 16 bytes short; decoded without the run-on, 128 to 256 of their ~14 000
/// dwords differ.
#[test]
fn a_short_mad_frame_reads_its_last_macroblock_from_the_next_chunk() {
    let root = need_data_set!().0;
    let fnv = |s: &[u32]| s.iter().flat_map(|d| d.to_le_bytes()).fold(0xcbf2_9ce4_8422_2325u64, |h, b| (h ^ b as u64).wrapping_mul(0x0100_0000_01b3));
    for (name, n, digest) in [("ch6", 122usize, 0x5e7b_9bc3_800b_6e85u64), ("ch6", 148, 0x2da3_068a_9dc3_1b56), ("ch6", 999, 0x6156_c73a_2fd6_db02), ("ch4", 386, 0x4114_5de2_84e5_c7d0)] {
        let Ok(d) = std::fs::read(root.join("FEData").join("Movies").join(format!("{name}.mad"))) else { continue };
        let chunks: Vec<(usize, usize)> = {
            let mut at = 0;
            nfs_formats::mad::chunks(&d)
                .filter_map(|c| {
                    let r = c.is_video().then_some((at, c.data.len()));
                    at += c.data.len();
                    r
                })
                .collect()
        };
        let h = nfs_formats::mad::MadHeader::parse(&d[chunks[0].0..chunks[0].0 + chunks[0].1]).unwrap();
        let mut dec = nfs_formats::mad::MadDecoder::new(nfs_formats::mad::MadTables::standard(), &h);
        for &(off, len) in &chunks[..=n] {
            dec.decode_chunk(nfs_formats::mad::with_run_on(&d, off, len)).unwrap();
        }
        assert_eq!(fnv(dec.surface()), digest, "{name} chunk {n}");
    }
}

/// Track B's field 5 (`+0x18`, 0x45D000 → 0x45A560 / 0x45A8E0): 0 on every shipped track but
/// Autobahn, whose keys run 1.0 at slice 0…171, 0 from 172, 0.495 from 180.
#[test]
fn sky_bin_track_b_field_5() {
    let Some(r) = game_root() else { return };
    let dir = r.join("GameData/Track/Sky");
    let Ok(d) = std::fs::read(dir.join("Autobahn.bin")) else { return };
    let s = nfs_formats::sky::SkyBin::parse(&d).unwrap();
    assert!(s.track_b.windows(2).all(|w| w[0].0 < w[1].0), "keys ascend");
    let lap = 3000;
    assert_eq!(s.sample_track_b(5, 0, lap), 1.0);
    assert_eq!(s.sample_track_b(5, 171, lap), 1.0);
    assert_eq!(s.sample_track_b(5, 172, lap), 0.0);
    assert!((s.sample_track_b(5, 180, lap) - 0.495).abs() < 1e-6);
    // between 172 (0) and 179 (0), then 179 → 180 rises
    assert_eq!(s.sample_track_b(5, 175, lap), 0.0);
    for name in ["Coastal.bin", "alps.bin", "Monaco1.bin", "Forest.bin", "Canyon.bin"] {
        let Ok(d) = std::fs::read(dir.join(name)) else { continue };
        let s = nfs_formats::sky::SkyBin::parse(&d).unwrap();
        for slice in (0..3000).step_by(37) {
            assert_eq!(s.sample_track_b(5, slice, 3000), 0.0, "{name} {slice}");
        }
    }
}

/// The start-up movies' sound (`RE/notes/mad.md` §12): the `SC**` chunks of a `.mad` are one
/// `SCHl` stream — 2 channels at 22050 Hz, EA-XA — and decode to the header's 0x85 total.
#[test]
fn mad_audio_track_decodes() {
    let root = need_data_set!().0;
    let dir = root.join("FEData").join("Movies");
    for (name, frames) in [("EArts-av.mad", 0x01_031E), ("inPC-av.mad", 0x2E_F824)] {
        let Ok(d) = std::fs::read(dir.join(name)) else { continue };
        let track = nfs_formats::mad::audio_track(&d);
        let pcm = nfs_formats::schl::decode_all(&track).expect("SCHl");
        assert_eq!((pcm.channels, pcm.rate), (2, 22050), "{name}");
        assert_eq!(pcm.samples.len() / 2, frames, "{name}");
    }
}

/// The chapter movies' sound decodes to its whole length on every known set. The German 3.0 disc's `ch1`…`ch5`
/// (`nfs_devdata::DE30_DIFFERS`) are the retail movies with another sound track: the same chunks and lengths, the
/// video decoding to the same surfaces, only the `SC**` sound differs (2 × 22050 Hz EA-XA as the retail's); `ch6` has
/// no sound on any set.
#[test]
fn chapter_movies_sound_decodes() {
    let (root, set) = need_data_set!();
    let dir = root.join("FEData").join("Movies");
    let fnv = |s: &[i16]| s.iter().flat_map(|d| d.to_le_bytes()).fold(0xcbf2_9ce4_8422_2325u64, |h, b| (h ^ b as u64).wrapping_mul(0x0100_0000_01b3));
    let mut got = Vec::new();
    for (name, frames) in [("ch1", 3_305_259), ("ch2", 3_299_258), ("ch3", 3_219_488), ("ch4", 3_247_230), ("ch5", 3_307_500)] {
        let d = std::fs::read(dir.join(format!("{name}.mad"))).expect("chapter movie");
        let pcm = nfs_formats::schl::decode_all(&nfs_formats::mad::audio_track(&d)).expect("SCHl");
        assert_eq!((pcm.channels, pcm.rate, pcm.samples.len() / 2), (2, 22050, frames), "{name}");
        got.push(fnv(&pcm.samples));
    }
    // FNV-1a 64 of the decoded samples; the repack has the retail movies
    const ENGLISH: [u64; 5] = [0x3da6_eed7_062b_1a67, 0xe098_8fbf_db0a_cf5d, 0x8653_8965_bd16_65c5, 0x87fa_8d90_9cb5_0d8d, 0x28df_a902_ccb6_17eb];
    const GERMAN: [u64; 5] = [0x0408_d107_35bb_1964, 0x844e_6287_7068_a75b, 0x49e6_4540_7911_0c25, 0x37df_2968_3b47_be4a, 0xa667_5478_d060_fa64];
    assert_eq!(got, set.pick(nfs_devdata::per_set!(retail: ENGLISH, repack: ENGLISH, de30: GERMAN)), "{got:#018x?}");
}

/// `Crp::bundle_of`'s order-sensitive partition (`RE/RENDERING.md` "Bundle order"), measured on
/// alps (1752 articles): `WInstanceBundle` consumes every `'tr'#0` article first (181), then
/// `WAnimBundle` only ever sees the 3 of alps' 32 `Anqt`-bearing articles that have *no* `'tr'#0`
/// (the other 29 were already swept up by Instance — order-sensitivity is real, not a rounding
/// error: `track_animation_tracks_decode` above independently counts "alps has 32 animated
/// articles" via `Anim`+`Anqt`, and 32 − 29 = 3 matches). `WMidGroundBundle` then takes 151 by the
/// `Base.flags & 0x6000` test, and `WStaticBundle`'s catch-all takes the remaining 1417.
///
/// `RE/notes/loaders.md`'s "1569 of alps' 1752 articles" figure for the `WStaticBundle` catch-all
/// does **not** hold — corrected here: that note (and the STATUS/RENDERING.md rows built on it)
/// assumed `WInstanceBundle` does not consume, so didn't account for it removing 181 `'tr'#0`
/// articles (which also cost `WAnimBundle` 29 of its 32 candidates) before `WMidGroundBundle` and
/// `WStaticBundle` ever see the pool. The four counts below are the actual split, read to the
/// instruction (`0x47820c`/`0x478422`/`0x47859e` for Instance's consuming `'tr'#0` gate,
/// `0x47781b`/`0x47783e` for Anim's `'Anqt'` gate, `0x47cd67`/`0x47ce37` for MidGround's
/// `Base.flags & 0x6000` gate, `0x4836ac` for Static's unconditional catch-all).
#[test]
fn bundle_of_counts() {
    let r = need_data_set!().0;
    let p = r.join("GameData").join("Track").join("alps.crp");
    let Ok(raw) = std::fs::read(&p) else {
        eprintln!("skipping: no alps.crp");
        return;
    };
    let data = nfs_formats::refpack::maybe_decompress(&raw).unwrap().into_owned();
    let crp = nfs_formats::crp::Crp::parse(&data).unwrap();
    let arts = crp.articles(&data).unwrap();
    assert_eq!(arts.len(), 1752, "alps' Arti count (RE/notes/loaders.md §2.3/§2.4)");

    let mut counts = std::collections::HashMap::<&str, u32>::new();
    for a in &arts {
        use nfs_formats::crp::BundleKind::*;
        let k = match crp.bundle_of(&data, a).unwrap() {
            Instance => "instance",
            Anim => "anim",
            MidGround => "midground",
            Static => "static",
        };
        *counts.entry(k).or_default() += 1;
    }
    assert_eq!(counts[&"instance"], 181);
    assert_eq!(counts[&"anim"], 3);
    assert_eq!(counts[&"midground"], 151);
    assert_eq!(counts[&"static"], 1417);
    // membership is a true partition of the shared pool: every article lands in exactly one bundle.
    assert_eq!(counts.values().sum::<u32>() as usize, arts.len());

    // WSceneBundle's own (non-consuming) gate: `'tr'#0` and `Base.is_library()`. Every one of
    // these 70 is also `Instance`-consumed (the two are not mutually exclusive — see
    // `Crp::bundle_of`'s doc comment).
    let scene_members = arts.iter().filter(|a| crp.is_scene_member(&data, a).unwrap()).count();
    assert_eq!(scene_members, 70);
}

/// `RE/reference/2026-09-28/native_TEST.sav`: a **genuine** `.sav` written by the original
/// `nfs5.exe` itself (`создать игрока` -> `createplayer.lay` -> `TEST`, picture 0; the game wrote
/// `SaveData/0TEST.sav`, savegame.md §2.1). Never observed on this machine until 2026-09-28 (§9's
/// "Genuinely UNKNOWN" note); this test is the byte-for-byte proof the format notes were right,
/// and pins the three accessor-classification bugs the read found (`savegame.md` "Genuine save
/// 2026-09-28").
#[test]
fn native_test_sav_round_trips_byte_for_byte() {
    let path = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../RE/reference/2026-09-28/native_TEST.sav");
    let Ok(data) = std::fs::read(&path) else {
        eprintln!("skipping: {} not present", path.display());
        return;
    };
    assert_eq!(data.len(), 147_726, "the genuine file's own size — corrects an earlier, stale 148798 in the notes");

    let save = SaveFile::parse(&data).expect("a genuine .sav must parse to the end without error");
    assert_eq!(
        save.order,
        ["Missions", "PartsMarket", "Tournament", "PlayerInfo", "TrackRecords", "UsedCarMarket", "Personalities", "Knockout", "CDPlayer", "accessor"],
        "on-disk module order, SaveInfo's own §3.1 traversal"
    );

    let player = save.player.as_ref().expect("PlayerInfo");
    assert_eq!(player.cars.len(), 0, "a brand-new profile owns no car yet (bought later, at the dealership)");
    assert_eq!(player.money, 11_000, "the fresh-career amount, 0x50140A");
    assert_eq!(player.picture, 0, "the picture the create screen had selected");
    // §5.1/§2.2: CREATEPLAYERDONE (0x4DE5B0) loads "XXDefXX" (whose LoadInfo sets playerName to the
    // *whole* stem, "XXDefXX" itself, §2.2's "except for XXDefXX") and never updates [0x691DC8]
    // before the SaveInfo that becomes this very file — so the freshly-created file's own
    // `player_name` field is the stale template name, not "TEST". Confirmed by this real file;
    // the display name everywhere else is always the file stem (`stem + 1`), never this field, so
    // it is harmless — and the port's own `career_from_sav` never reads `player_name` either.
    assert_eq!(player.player_name, "XXDefXX", "harmless leftover from the XXDefXX template load, not a bug — see savegame.md");
    assert_eq!(player.driver_name, "TEST");
    assert_eq!(player.seen_evolution_intro, 0);
    assert_eq!(player.seen_factory_welcome, 0);
    assert_eq!(player.seen_first_mission, 0);
    assert_eq!(player.colours, [0; 8]);

    let t = save.tournament.as_ref().expect("Tournament");
    assert_eq!((t.year, t.era_type, t.current_event, t.current_tournament, t.club_mode), (1950, 521, -1, -1, 0));
    assert_eq!(t.table.len(), 35 * 0xD40, "the whole nfs5.trn image");

    assert!(save.track_records, "the TrackRecords module name is present, contributing no bytes");
    let used = save.used_cars.as_ref().expect("UsedCarMarket");
    assert_eq!((used.year, used.cars.len()), (1950, 0));
    assert!(save.personalities.as_ref().unwrap().is_empty());
    assert_eq!(save.knockout.as_ref().unwrap().len(), 0x84);
    assert_eq!(save.knockout.as_ref().unwrap(), &vec![0u8; 0x84], "an unstarted knockout series");

    // The accessor block: three real classification bugs surfaced only by these genuine bytes
    // (2026-09-28), each fixed in `sav::ACCESSORS` — this test is their regression guard.
    let acc = save.accessors.as_ref().expect("accessor block");
    let get = |name: &str| acc.entries.iter().find(|(n, _)| n == name).map(|(_, v)| v.clone());
    // 1) `CDPlayer.Title` was missing from the 220-name table entirely (ctor 0x4BED90 ->
    //    0x4BC1F0, FEPositionableAccessor, plain dword) — the table is 223 names now.
    assert_eq!(get("CDPlayer.Title"), Some(AccessorValue::Dword(0)));
    // 2) `DealerCar.Colour` and `GenericCar.Colour` were classed as the dword-only
    //    FEGenericCarAccessor; they are actually FEColourAccessor (ctor 0x4B91F0, vtable
    //    0x5B4E60, Save/Load 0x4B9520/0x4B9550) — 8 bytes (selection + rgba), not 4. Getting
    //    this wrong desyncs every accessor after it.
    assert_eq!(get("DealerCar.Colour"), Some(AccessorValue::Colour { selection: 0, rgba: 0xFFF3FFCC }));
    assert_eq!(get("GenericCar.Colour"), Some(AccessorValue::Colour { selection: 0, rgba: 0xFFF3FFCC }));
    assert_eq!(get("DealerCar.Car"), Some(AccessorValue::Dword(0)), "DealerCar.Car really is FEGenericCarAccessor/dword");
    // 3) `Parts.RepairShoppingList` (FEPartsDamageRepairShoppingList, ctor 0x516FE0) and
    //    `Parts.ShoppingList` (FEPartsShoppingBasket, ctor 0x515DF0) were missing entirely —
    //    both a plain dword (vtables 0x5BA434/0x5BA2E0, Save/Load 0x4BC460/0x4BC480).
    assert_eq!(get("Parts.RepairShoppingList"), Some(AccessorValue::Dword(0)));
    assert_eq!(get("Parts.ShoppingList"), Some(AccessorValue::Dword(0)));
    // the per-widget dynamic accessor this save happens to carry
    assert_eq!(get("ID_USERSELECTBOX.Sliderbar"), Some(AccessorValue::Dword(0)));
    assert_eq!(acc.entries.len(), 224, "223 static + 1 dynamic slider");

    // The whole point: with the three fixes above, parsing this genuine file and writing it back
    // reproduces it byte for byte — no header, no checksum, nothing left unaccounted for.
    let out = save.write();
    assert_eq!(out.len(), data.len());
    assert_eq!(out, data, "SaveFile::write() must reproduce the genuine file exactly");
}

/// The movie decoder's tables built from the MPEG-1 standard (`MadTables::standard`: Table B.14, the
/// default intra matrix, the zig-zag, the AAN scale factors) are byte for byte the ones 0x56CB00
/// builds out of `nfs5.exe`'s own records (`RE/notes/mad.md` §5).
#[test]
fn madtables_standard_match_the_image() {
    let root = need_data_set!().0;
    let Ok(exe) = std::fs::read(root.join("nfs5.exe")) else {
        eprintln!("skipping: nfs5.exe not found");
        return;
    };
    let image = nfs_formats::mad::MadTables::from_exe(&exe).expect("tables");
    let std = nfs_formats::mad::MadTables::standard();
    assert_eq!(std.quant, image.quant, "quantiser matrix");
    assert_eq!(std.prescale, image.prescale, "AAN prescale");
    assert_eq!(std.scan, image.scan, "zig-zag");
    for (i, (a, b)) in std.flat.iter().zip(&image.flat).enumerate() {
        assert_eq!(a, b, "lookup entry {i}: {a:#010x} vs {b:#010x}");
    }
    assert_eq!(std.to_bytes(), image.to_bytes());
}

