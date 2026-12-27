use super::*;

/// 0x441CAD: `atol` of the `[header]` value (0x523B00 → 0x523AD0), default 0, `!= 0`
#[test]
fn noroof_is_the_header_flag() {
    let tpg = |t: &str| Ini::parse(t);
    assert!(tpg_no_roof(&tpg("[header]\r\nnoroof=1\r\nhoodextent=-0.15\r\n")));
    assert!(tpg_no_roof(&tpg("[header]\nnoroof=2\t;comment\n")));
    assert!(!tpg_no_roof(&tpg("[header]\nnoroof=0\n")));
    assert!(!tpg_no_roof(&tpg("[header]\nhoodextent=0.15\n")));
    // a key outside `[header]` is not read
    assert!(!tpg_no_roof(&tpg("[style1]\nnoroof=1\n")));
}

/// Of the installed models only the 550 Spyder is roofless; the 993 is not.
#[test]
fn only_the_550_has_no_roof() {
    let root = nfs_devdata::need_game!();
    let paths = GamePaths { root };
    let mut open = Vec::new();
    for e in std::fs::read_dir(paths.car_model_dir()).unwrap().flatten() {
        let p = e.path();
        if !p.extension().is_some_and(|x| x.eq_ignore_ascii_case("tpg")) {
            continue;
        }
        let text = String::from_utf8_lossy(&std::fs::read(&p).unwrap()).into_owned();
        if tpg_no_roof(&Ini::parse(&text)) {
            open.push(p.file_stem().unwrap().to_string_lossy().to_ascii_lowercase());
        }
    }
    assert_eq!(open, ["550"]);
    assert!(CarAssets::load(&paths, "550").unwrap().no_roof());
    assert!(!CarAssets::load(&paths, "993").unwrap().no_roof());
}
