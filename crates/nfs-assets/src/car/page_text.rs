//! The texts drawn into a car's pages: the plate, the racing numbers (the original's font blend).

use super::*;

/// What 0x444880 writes into a page (`car-model.md` §5.3): the car-info `.LICENSE` string
/// (`+0x1C0`, at most 8 bytes) and `.RACENUMBER` (`+0x510`).
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct PageText {
    pub license: String,
    pub race_number: i32,
}

/// 0x444880 for one entry: its `[file<n>.<name>]` section's `license`, `racedecal` and `flyer`
/// (each default 0, 0x4448D4…0x4448FF, the bool getter 0x523B00 = `atol(value) != 0`) and the text each draws, centred in the entry's rectangle.
pub(super) fn draw_entry_text(page: &mut TexturePage, paths: &GamePaths, text: &PageText, sec: &nfs_formats::ini::IniSection, rect: (i64, i64, i64, i64), paint: &Paint) {
    let flag = |k: &str| sec.get_atol(k).unwrap_or(0) != 0;
    if flag("license") {
        let s: String = text.license.chars().take(8).collect();
        page_text_draw(page, paths, "license.ffn", &s, rect, [0xFF00_0000, 0, 0xFF00_0000], false);
    }
    if flag("racedecal") {
        let n = text.race_number;
        let s = if n < 10 { format!("0{n}") } else { format!("{n}") };
        // `this+0xAA`, the exterior's HSV value `max(r, g, b)` (0x443CA0 on car-info `+0x218`,
        // 0x443E18)
        let v = paint.exterior.into_iter().max().unwrap_or(0);
        let (fill, edge) = if v >= 0xBE { (0xFF00_0000, 0xFFFF_FFFF) } else { (0xFFFF_FFFF, 0xFF00_0000) };
        page_text_draw(page, paths, "racedecal.ffn", &s, rect, [fill, 0, edge], false);
    }
    if flag("flyer") {
        page_text_draw(page, paths, "license.ffn", "456787", rect, [0xFF00_0000, 0, 0xFF00_0000], true);
    }
}

/// A 12-bit SHPI position field, sign-extended as the page builder (0x444264…0x44427E, 0x4449FA / 0x444A0D) and the
/// damage-decal blend (0x44813E…0x448147) read it.
pub(super) fn sign12(v: u16) -> i64 {
    (((v as i32) << 20) >> 20) as i64
}

/// 0x594A30: `(c1·w1 + c2·w2) / (w1 + w2)` per byte of two ARGB colours, clamped to 0…255.
pub(super) fn font_mix(c1: u32, w1: i32, c2: u32, w2: i32) -> u32 {
    [24u32, 16, 8, 0].into_iter().fold(0, |out, sh| {
        let (a, b) = (((c1 >> sh) & 0xFF) as i32, ((c2 >> sh) & 0xFF) as i32);
        out | ((((a * w1 + b * w2) / (w1 + w2)).clamp(0, 255) as u32) << sh)
    })
}

/// The 16 colours of a font's 4-bit texels (0x594980) from properties 8 / 9 / 0xA (`abc`), then
/// premultiplied by their alpha (0x53CD50: `(c·a + 128) / 255`), which is the palette both the
/// 32-bit and the 1555 writers take (`[desc+0x54]`, 0x53CFFD).
pub(super) fn font_palette(flags: u32, abc: [u32; 3]) -> [u32; 16] {
    let [a, b, c] = abc;
    let mut p = [0u32; 16];
    if flags & 2 != 0 {
        // 0x594B50: fill A, background B (0 when its alpha is 0), edge C
        let b = if b & 0xFF00_0000 != 0 { b } else { 0 };
        p[0] = b;
        p[1] = c;
        for k in 1..=3 {
            p[1 + k] = font_mix(c, 4 - k as i32, b, k as i32);
        }
        for i in 5..=8 {
            p[i] = font_mix(b, 9 - i as i32, a, i as i32 - 4);
        }
        p[9] = a;
        for i in 10..=13 {
            p[i] = font_mix(a, 14 - i as i32, c, i as i32 - 9);
        }
    } else {
        // 0x5949E0 (flag 4's four-colour 0x594C30 is on no car font): A over B, B taking A's
        // RGB when its alpha is 0
        let b = if b & 0xFF00_0000 != 0 { b } else { a & 0x00FF_FFFF };
        for (i, e) in p.iter_mut().enumerate() {
            *e = font_mix(a, i as i32, b, 15 - i as i32);
        }
    }
    p.map(|c| {
        let al = c >> 24;
        let m = |sh: u32| (((c >> sh) & 0xFF) * al + 0x80) / 255;
        al << 24 | m(16) << 16 | m(8) << 8 | m(0)
    })
}

/// One palette colour onto a page texel, by the page's format: 0x53C950 on a 32-bit page,
/// 0x573FAF on a 1555 one (the page kept as 8-bit channels, read and written at 5 bits).
pub(super) fn font_write(page: &mut TexturePage, px: usize, s: u32) {
    let d = &mut page.rgba[px..px + 4];
    if page.bpp == 32 {
        let (sa, da) = (s >> 24, d[3] as u32);
        let out = if sa == 0xFF || da == 0 {
            s
        } else if sa == 0 {
            return;
        } else {
            let k = 0xFF - sa;
            let ch = |dc: u8, sh: u32| ((dc as u32 * k) >> 8) + ((s >> sh) & 0xFF);
            // the channels are OR'd, not clamped (0x53C9A7…0x53C9DF)
            (ch(d[1], 8) << 8) | (ch(d[0], 16) << 16) | ch(d[2], 0) | ((0xFF - (0xFF - da) * k / 255) << 24)
        };
        d.copy_from_slice(&[(out >> 16) as u8, (out >> 8) as u8, out as u8, (out >> 24) as u8]);
        return;
    }
    blend_1555(d, s);
}

/// 0x573FAF: one premultiplied `A R G B` dword onto a 1555 texel (kept as 8-bit channels, read and written at
/// 5 bits; the written texel's alpha bit is always set, `0x8000`, 0x574030).
/// Under `0x1000_0000` (alpha under 16) nothing is written (0x573FBA), from `0xFC00_0000` (alpha 252 and up) the
/// source replaces the texel (0x573FC2), between them the page's channels are scaled by `255 − alpha` in the
/// packed form and the source added (0x573FCA…0x574010).
pub(super) fn blend_1555(d: &mut [u8], s: u32) {
    if s < 0x1000_0000 {
        return;
    }
    let mut e = s;
    if s < 0xFC00_0000 {
        let (r5, g5, b5) = ((d[0] >> 3) as u32, (d[1] >> 3) as u32, (d[2] >> 3) as u32);
        let packed = (r5 << 27).wrapping_add(g5 << 14).wrapping_add(b5);
        let prod = packed as u64 * (0xFF ^ (s >> 24)) as u64;
        let (hi, lo) = ((prod >> 32) as u32, prod as u32);
        e = e.wrapping_add(hi << 16).wrapping_add((lo >> 5) & 0xFF).wrapping_add((lo >> 11) & 0xFF00);
    }
    let x5 = |v: u32| ((v << 3) | (v >> 2)) as u8;
    let (r, g, b) = ((e & 0xF8_0000) >> 19, (e & 0xF800) >> 11, (e >> 3) & 0x1F);
    d.copy_from_slice(&[x5(r), x5(g), x5(b), 0xFF]);
}

/// 0x573F2A: the same on a 565 texel (the 16-bit row routine, mode `+8` of 0x5DED08): the packed form is
/// `r5 << 27 | g6 << 13 | b5` (0x573F54…0x573F65), the texel written back as `r5 g6 b5` (0x573F85…0x573FA5).
pub(super) fn blend_565(d: &mut [u8], s: u32) {
    if s < 0x1000_0000 {
        return;
    }
    let mut e = s;
    if s < 0xFC00_0000 {
        let (r5, g6, b5) = ((d[0] >> 3) as u32, (d[1] >> 2) as u32, (d[2] >> 3) as u32);
        let packed = (r5 << 27).wrapping_add(g6 << 13).wrapping_add(b5);
        let prod = packed as u64 * (0xFF ^ (s >> 24)) as u64;
        let (hi, lo) = ((prod >> 32) as u32, prod as u32);
        e = e.wrapping_add(hi << 16).wrapping_add((lo >> 5) & 0xFF).wrapping_add((lo >> 11) & 0xFF00);
    }
    d.copy_from_slice(&[expand(((e & 0xF8_0000) >> 19) as u8, 5), expand(((e & 0xFC00) >> 10) as u8, 6), expand(((e >> 3) & 0x1F) as u8, 5), 0xFF]);
}

/// 0x540030: the 32-bit row routine — no thresholds: every channel `(c · (255 − a)) >> 8` plus the premultiplied
/// source's (a byte add, 0x540070…0x54008E), alpha forced to 0xFF (0x540069).
pub(super) fn blend_32(d: &mut [u8], s: u32) {
    let k = 0xFF - (s >> 24) as u8 as u32;
    let ch = |dc: u8, sh: u32| (((dc as u32 * k) >> 8) as u8).wrapping_add((s >> sh) as u8);
    d.copy_from_slice(&[ch(d[0], 16), ch(d[1], 8), ch(d[2], 0), 0xFF]);
}

/// 0x53D9C0 into a page: `text` in `font` (a `CarModel` `.ffn`), centred in the entry's `rect`
/// by the box of its glyph quads (0x53ECE0 over 0x53E360) — `flyer` with half the height
/// (0x444BF0) — with the colours `abc` (properties 8 / 9 / 0xA).
///
/// Layout as 0x53DAB0 lays it: the pen starts at the font's `origin`, a glyph missing from the
/// font is tried in the other case (0x53E270) and else skipped without moving the pen, a space
/// is only moved over while the background is clear (0x53DB36), and each quad sits at the pen
/// plus the glyph's offset. Each quad's corner is rounded as `fistp` rounds (to even), and its
/// texels go down two at a time from atlas byte `v·(W/2) + u/2`, high nibble first, `(w+1)/2`
/// bytes a row (0x53CFE0) — an odd `u` or `w` takes a neighbouring nibble along, as there.
pub(super) fn page_text_draw(page: &mut TexturePage, paths: &GamePaths, font_file: &str, text: &str, rect: (i64, i64, i64, i64), abc: [u32; 3], half: bool) {
    let Some(font) = GamePaths::find_file(&paths.car_model_dir(), font_file)
        .and_then(|p| std::fs::read(p).ok())
        .and_then(|d| nfs_formats::fnt::Font::parse(&d).ok())
    else {
        return;
    };
    let mut pen = font.origin[0] as i32;
    let mut quads = Vec::new();
    for ch in text.chars() {
        let c = ch as u32;
        if c == 0x20 && abc[1] & 0xFF00_0000 == 0 {
            pen += font.glyph(' ').map_or(0, |g| g.advance as i32);
            continue;
        }
        // the byte, else its other case (0x53E270 — `ø…þ` included), else skipped
        let Some(g) = font.lookup(ch) else { continue };
        quads.push((pen + g.offset_x as i32, font.origin[1] as i32 + g.offset_y as i32, *g));
        pen += g.advance as i32;
    }
    if quads.is_empty() {
        return;
    }
    let min_x = quads.iter().map(|q| q.0).min().unwrap_or(0);
    // 0x53ECE0 also takes the pen's end (`mesh+0x18`, 0x53EDB3) into the right edge; its low
    // pen mark (`mesh+0x1C`) starts 1000 right of the pen (0x53DAD6) and moves only on a space
    // or a line break, so it never reaches the left edge of these strings
    let max_x = quads.iter().map(|q| q.0 + q.2.width as i32).max().unwrap_or(0).max(pen);
    let min_y = quads.iter().map(|q| q.1).min().unwrap_or(0);
    let max_y = quads.iter().map(|q| q.1 + q.2.height as i32).max().unwrap_or(0);
    let (x0, y0, w, h) = rect;
    let h = if half { (h as i16 >> 1) as i64 } else { h };
    let ox = x0 as f32 + (w as f32 - (max_x - min_x) as f32) * 0.5;
    let oy = y0 as f32 + (h as f32 - (max_y - min_y) as f32) * 0.5;
    let pal = font_palette(font.flags, abc);
    let row_bytes = font.atlas_width as usize / 2;
    for (qx, qy, g) in quads {
        let dx = (ox + qx as f32).round_ties_even() as i64;
        let dy = (oy + qy as f32).round_ties_even() as i64;
        let bytes = (g.width as usize).div_ceil(2);
        for row in 0..g.height as usize {
            let src = (g.y as usize + row) * row_bytes + g.x as usize / 2;
            for bi in 0..bytes {
                let Some(&byte) = font.atlas.get(src + bi) else { break };
                for (k, nib) in [byte >> 4, byte & 0xF].into_iter().enumerate() {
                    let (px, py) = (dx + (bi * 2 + k) as i64, dy + row as i64);
                    if px < 0 || py < 0 || px >= page.width as i64 || py >= page.height as i64 {
                        continue;
                    }
                    let at = (py as usize * page.width as usize + px as usize) * 4;
                    font_write(page, at, pal[nib as usize]);
                }
            }
        }
    }
}

/// The keys of an entry's `[file<n>.<name>]` section that make the page builder draw text over it (the plate, the race number,
/// the flyer): such an entry is never replaced by an HD image.
pub(super) const PAGE_TEXT_KEYS: [&str; 3] = ["license", "racedecal", "flyer"];

/// Whether an entry's section carries page text ([`PAGE_TEXT_KEYS`]).
pub(super) fn section_has_text(sec: Option<&nfs_formats::ini::IniSection>) -> bool {
    sec.is_some_and(|s| PAGE_TEXT_KEYS.iter().any(|k| s.get_atol(k).unwrap_or(0) != 0))
}
