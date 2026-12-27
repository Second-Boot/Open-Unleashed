use super::*;

fn page(bpp: i64, px: [u8; 4]) -> TexturePage {
    TexturePage { width: 1, height: 1, rgba: px.to_vec(), is_window: false, is_alpha: false, bpp }
}

fn patch(threshold: f32, px: [u8; 4]) -> DamagePatch {
    DamagePatch {
        index: 0,
        zone: 0,
        page: 0,
        x: 0,
        y: 0,
        threshold,
        image: TextureImage { name: String::new(), width: 1, height: 1, mips: vec![px.to_vec()], has_alpha: true, code: 0, page: 0, x: 0, y: 0, place: [0, 0], text: None },
    }
}

/// 0x573FAF's three arms on a 1555 page, damage 60 (level 210 → `lut` of 200 is 164, of 255 is 209).
#[test]
fn blend_1555_arms() {
    // alpha 4 · 210 >> 8 = 3 < 16: nothing is written
    let mut p = page(1555, [8, 16, 24, 0]);
    blend_patch(&mut p, &patch(0.0, [255, 255, 255, 4]), 60.0);
    assert_eq!(p.rgba, [8, 16, 24, 0]);
    // alpha 255 · 210 >> 8 = 209 (0xD1): between the thresholds, scaled by 255 − 209 = 46
    let mut p = page(1555, [255, 255, 255, 255]);
    blend_patch(&mut p, &patch(0.0, [0, 0, 0, 255]), 60.0);
    // 31 · 46 = 1426 → the packed products: each channel 1426 >> 5 = 44 → 0x2C → 5 bits after the add of 0
    let x5 = |v: u32| ((v << 3) | (v >> 2)) as u8;
    assert_eq!(p.rgba, [x5(1426 >> 8), x5(1426 >> 8), x5(1426 >> 8), 0xFF]);
}

/// A threshold patch replaces the texel (0x53D570's row copy), alpha 0 and all; the zero dword stays zero.
#[test]
fn threshold_patch_is_a_copy() {
    let mut p = page(1555, [255, 255, 255, 255]);
    blend_patch(&mut p, &patch(30.0, [0x80, 0, 0, 0]), 40.0);
    assert_eq!(p.rgba, [0x84, 0, 0, 0xFF]);
    let mut p = page(1555, [255, 255, 255, 255]);
    blend_patch(&mut p, &patch(30.0, [0, 0, 0, 0]), 40.0);
    assert_eq!(p.rgba, [0; 4]);
    // below the threshold nothing happens
    let mut p = page(1555, [1, 2, 3, 4]);
    blend_patch(&mut p, &patch(30.0, [9, 9, 9, 9]), 30.0);
    assert_eq!(p.rgba, [1, 2, 3, 4]);
}

/// 0x540030: no thresholds, the byte add, alpha forced.
#[test]
fn blend_32_formula() {
    let mut d = [100u8, 200, 50, 7];
    blend_32(&mut d, 0x00_00_00_00);
    assert_eq!(d, [((100 * 255) >> 8) as u8, ((200 * 255) >> 8) as u8, ((50 * 255) >> 8) as u8, 0xFF]);
}
