use super::*;

/// `[tpage2] sourcetpage=1`: page 2 is page 1 built again from `file1` (0x442F73…0x442F8E),
/// the race number of `[file1.decr] racedecal=1` included (0x444880 after each copy).
#[test]
fn source_page_is_built_again_with_its_text() {
    let Ok(paths) = GamePaths::locate() else { return };
    let Ok(mut car) = CarAssets::load(&paths, "993") else { return };
    let style = CarStyle::from_tpg(&car.tpg, 1);
    let plain = car.build_pages(&paths, [200, 0, 0], &style).unwrap();
    car.page_text = Some(PageText { license: "I8A4RE".into(), race_number: 7 });
    let text = car.build_pages(&paths, [200, 0, 0], &style).unwrap();
    assert!(text[0].rgba == text[1].rgba, "page 2 differs from page 1");
    assert!(text[1].rgba != plain[1].rgba, "no race number on page 2");
}

/// 0x443E6B…0x443ECA: only `901.tpg` `[style7]` carries `stripe`; with it the page build's tint slot 6 is
/// stripe 1 even at package 0 (every band the exterior) — the original's blue «Carrera» side stripe and wheels
/// on a white RS (live gdb 2026-12-13, `REFERENCE-2026-12-13-ISS25.md`).
#[test]
fn the_rs_style_puts_stripe_1_into_tint_slot_6() {
    let Ok(paths) = GamePaths::locate() else { return };
    let Ok(car) = CarAssets::load(&paths, "901") else { return };
    let rs = CarStyle::from_tpg(&car.tpg, 7);
    assert!(rs.stripe && !CarStyle::from_tpg(&car.tpg, 1).stripe);
    let paint = Paint { exterior: [255, 255, 255], stripe1: [0, 0, 255], stripe2: [255, 255, 255], interior: [98, 99, 100], package: 0 };
    let with = car.build_pages(&paths, paint, &rs).unwrap();
    let without = car.build_pages(&paths, paint, &CarStyle { stripe: false, ..rs.clone() }).unwrap();
    let blue = |pages: &[TexturePage]| pages.iter().flat_map(|p| p.rgba.chunks(4)).filter(|t| t[3] != 0 && t[2] > 100 && t[0] < t[2] / 2 && t[1] < t[2] / 2).count();
    assert!(blue(&with) > blue(&without) + 500, "slot 6 not blue: {} vs {}", blue(&with), blue(&without));
}

/// The place fields are signed 12-bit (0x444264…0x44427E): the Tbus `eas3`'s front, `fro ` 64x48 at y 0xFFFF,
/// fills the top-left corner of page 1 (its rows 1…47 on rows 0…46), where the front's faces map.
#[test]
fn an_entry_placed_at_minus_one_lands_on_the_page() {
    let Ok(paths) = GamePaths::locate() else { return };
    let Ok(car) = CarAssets::load(&paths, "eas3") else { return };
    let pages = car.build_pages(&paths, [255, 255, 255], &CarStyle::from_tpg(&car.tpg, 1)).unwrap();
    let p = &pages[0];
    let opaque = (0..46u32).flat_map(|y| (0..64u32).map(move |x| (x, y))).filter(|&(x, y)| p.rgba[((y * p.width + x) * 4 + 3) as usize] != 0).count();
    assert!(opaque > 64 * 46 * 9 / 10, "the front's corner is empty: {opaque} opaque texels");
    assert_eq!(sign12(0xFFFF), -1);
    assert_eq!(sign12(0x0FFF), -1);
    assert_eq!(sign12(0x07FF), 2047);
}
