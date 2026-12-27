//! The damage patches of a car's pages and their blend.

use super::*;

/// ENHANCEMENT E41: a car's damage decals for the HD pages — each patch whose page has an HD twin is taken to the twin's
/// scale: its pack image where the pack has one for `model` (`hdpack::key_car_damage`) and the right size, else the
/// original decal enlarged by nearest; its position is scaled. Patches on a page without a twin are returned as they are.
pub fn scale_damage_patches(patches: Vec<DamagePatch>, model: &str, light: bool, pack: &crate::hdpack::HdPack, hd_page: &[bool]) -> Vec<DamagePatch> {
    let s = pack.scale();
    patches
        .into_iter()
        .map(|mut p| {
            if !hd_page.get(p.page).copied().unwrap_or(false) {
                return p;
            }
            let (w, h) = (p.image.width, p.image.height);
            let orig = p.image.mips[0].clone();
            let key = crate::hdpack::key_car_damage(model, light, p.index, &p.image.name);
            let rgba = pack.load(&key, &orig, w, h).map(|i| i.rgba).unwrap_or_else(|| {
                let mut out = vec![0u8; (w * s * h * s * 4) as usize];
                for y in 0..h * s {
                    for x in 0..w * s {
                        let i = (((y / s) * w + x / s) * 4) as usize;
                        let o = ((y * w * s + x) * 4) as usize;
                        out[o..o + 4].copy_from_slice(&orig[i..i + 4]);
                    }
                }
                out
            });
            p.image.width = w * s;
            p.image.height = h * s;
            p.image.mips = vec![rgba];
            p.x *= s as i32;
            p.y *= s as i32;
            p
        })
        .collect()
}

/// One patch of a `<model>D.fsh` / `<model>L.fsh` damage pack (`RE/notes/car-model.md` §11).
#[derive(Debug, Clone)]
pub struct DamagePatch {
    /// The entry's index in the pack (the names repeat: several `0000` of different sizes) — ENHANCEMENT E41's key part
    pub index: usize,
    /// Last digit of the entry name = the damage zone it belongs to (`car+0x4E4 + 4·zone`).
    pub zone: u8,
    /// `misc[0]`: which texture page the patch is drawn onto.
    pub page: usize,
    /// The place on the page, `misc[2]` / `misc[3]` as signed 12-bit fields: 0x448110 reads the record's
    /// `+0xC` dword as `(d << 20) sar 20` and `(d << 4) sar 20` (0x448139…0x448147, 0x448192…0x4481A0), so
    /// a field of 0xFFF is -1 (`550`, `901`, `964`, `eas4`, ... carry such decals, a few texels over an edge).
    pub x: i32,
    pub y: i32,
    /// `misc[1]` as a float. Above zero the original blits the patch opaque once the zone's damage
    /// passes it; no shipped patch does, so in practice every patch takes the blended path.
    pub threshold: f32,
    pub image: TextureImage,
}

/// Read the damage decals beside a car's `.crp`. `light` picks `<model>L.fsh` over `<model>D.fsh`:
/// the loader 0x441FF2…0x442086 opens `%sl.fsh` when `R3DCar+0xAA` is above 0x50 and `%sd.fsh`
/// otherwise (the front end both), and applies `[+0x90 + 4·(0x50 < +0xAA)]` — and `+0xAA` is the
/// **exterior paint's** HSV value, `max(r, g, b)` of car-info `+0x218` (0x443CA0, from 0x443DB0's
/// 0x443E18). So a light car takes the black `L` scratches, a dark one the greyer `D` ones.
/// *(Corrected 2026-09-26: this was the track's night flag, read as a light level.)*
pub fn damage_patches(paths: &GamePaths, model: &str, light: bool) -> Result<Vec<DamagePatch>, AssetError> {
    let suffix = if light { "L" } else { "D" };
    let Some(p) = GamePaths::find_file(&paths.car_model_dir(), &format!("{model}{suffix}.fsh")) else { return Ok(Vec::new()) };
    let data = read_pack(&p)?;
    let fsh = Fsh::parse(&data).map_err(fmt_err(&p))?;
    let mut out = Vec::new();
    for (i, e) in fsh.entries.iter().enumerate() {
        // the four-digit name: the applier keeps the entry when carInfo[0x56C][first two] equals the
        // third digit (0 == 0 for every shipped pack) and uses the fourth as the damage zone
        let n = e.name.trim();
        let digits: Vec<u32> = n.chars().filter_map(|c| c.to_digit(10)).collect();
        if digits.len() != 4 || n.len() != 4 {
            continue;
        }
        let (group, variant, zone) = (digits[0] * 10 + digits[1], digits[2], digits[3] as u8);
        if group != 0 || variant != 0 || zone as usize >= 10 {
            continue;
        }
        let Ok(img) = fsh.decode_mip(&data, i, 0) else { continue };
        let b = &e.blocks[0];
        out.push(DamagePatch {
            index: i,
            zone,
            page: b.misc[0] as usize,
            x: sign12(b.misc[2]) as i32,
            y: sign12(b.misc[3]) as i32,
            // `movsx` of the word (0x447DAC): signed
            threshold: b.misc[1] as i16 as f32,
            image: TextureImage { name: e.name.clone(), width: img.width, height: img.height, mips: vec![img.rgba], has_alpha: true, code: b.code, page: b.misc[0] as usize, x: (b.misc[2] & 0xFFF) as u32, y: (b.misc[3] & 0xFFF) as u32, place: [b.misc[0] as i16 as i32, b.misc[1] as i16 as i32], text: None },
        });
    }
    // 0x447E2C…0x447E61: the records are sorted by page with the VC6 `std::sort` (key `movsx` of
    // `misc[0]`, compared unsigned — `cmp; jae`, 0x44841C), 0x4483D0 / 0x4485A0 — and 0x448010
    // blends each page's decals in that order. The shipped packs hold 23…46 records, above the
    // sort's 16-element cut, so its partitions reorder the decals of a page; where two overlap,
    // the later one blends on top. *(Until 2026-09-27 the port kept the pack's own order.)*
    nfs_formats::stl_sort::vc6_sort(&mut out, |a: &DamagePatch, b: &DamagePatch| page_key(a) < page_key(b));
    Ok(out)
}

/// A decal's sort key in 0x447C50: `misc[0]` sign-extended, then compared as a `u32`.
pub(super) fn page_key(p: &DamagePatch) -> u32 {
    p.image.place[0] as u32
}

/// Blend one damage patch onto a page, as 0x448110 does: skipped while the zone is undamaged, otherwise drawn with
/// a constant alpha on top of the patch's own per-pixel alpha — an **integer**, `fistp(float(damage · 3.5))`
/// (round to nearest even), above 255 taken as 255 (0x44816E…0x44818A, `cmp edx, 0xFF; jbe`) — passed to 0x5400B0.
///
/// **The blend itself, read to the instruction (2026-10-02, CONFIRMED).** The page is a software surface:
/// 0x448010 binds the window 0x5345A0 made (`+0x10` = 0, 0x5358E2, so `[0x5DE630]` = 0 after the bind 0x534480),
/// and 0x5400B0 takes the branch of that byte `== 0` → 0x5401B6 — the CPU blitter 0x571630 — whatever the driver
/// is: the tile-quad path through Thrash (0x572B40) needs a target mode other than 0 and 0xFF and is never taken
/// here. 0x5401B6…0x540268: the source is read as 8888 whatever its format (`[0x5DED24] = 0x7D`, so 0x534B90 asks
/// for the 8-bit → 8888 row routine 0x570750, a plain dword copy out of the 0x2A palette), the level goes to
/// 0x540280's table `lut[c] = (c · level) >> 8` (0x540292…0x54029F) and 0x571630 runs the page depth's row routine
/// of the mode block 0x5DED08 (0x57182B…0x571871: 15 → `+4` 0x53FF30, 16 → `+8` 0x53FF70, 32 → `+0x10` 0x540030).
/// Each one scales **all four bytes** of the source dword by that table (0x53FEF0 — the alpha too, so the texel is
/// premultiplied by `level / 256`, 255 giving 254) and hands it to the blend of the page format: 1555 0x573FAF
/// ([`blend_1555`]), 565 0x573F2A ([`blend_565`]), 32-bit 0x540030 ([`blend_32`]). *(Only a 16-bit target with an
/// 8-bit source takes the other arm, 0x5401D6…0x540240: the palette converted once by 0x5346D0 and scaled with
/// 0x5402B0 — the same `c · level >> 8` per byte — then 0x540300 → 0x573F2A per pixel: 565 again.)* Every
/// shipped damage patch lands on a 1555 page (`nfs-assets/examples/dmgscan.rs`: all 2 571 of the `D` / `L` packs).
/// Not reachable (`examples/dmgbpp.rs`, 2026-10-02: of the 44 shipped cars' 367 pages 64 are 4444, but all 2 571 damage
/// patches land on 1555 (2 485) or 32-bit (86, the glass pages) ones — none on a 4444 page): a **4444** page has depth 16 in 0x5DE890, so the original runs
/// the 565 routine on it and writes 565-packed words into a 4444 surface — a state this 8-bit copy cannot hold; the
/// page takes the old per-channel blend instead.
///
/// **A patch with a threshold above 0** (0x448110 at 0x448135: the zone's damage is above it) goes through
/// 0x53D570 — the target mode 0 again, so the plain table 0x5DECDC row copy of 0x571630 (mode `[0x5DEB1C]`,
/// `[0x5DEB18]` = 0: the first block, `+0x14` 0 / `+0x18` 2 / `+0x1C` 0) after the source's conversion to the page's
/// format: **no alpha blend** — the texel replaces the page's ([`blitter_texel`]: 1555 any non-zero dword opaque, the
/// zero dword stays zero, 0x570370). 86 shipped patches (zone 8, threshold 30 — the glass pages of the GT / Boxster
/// models) take it. *(Until 2026-10-02 the port blended them like the rest, and called them "none shipped".)*
pub fn blend_patch(page: &mut TexturePage, patch: &DamagePatch, damage: f32) {
    let opaque = patch.threshold > 0.0;
    if opaque {
        if damage <= patch.threshold {
            return;
        }
    } else if damage <= 0.0 {
        return;
    }
    let level = ((damage * 3.5).round_ties_even() as i64).min(255) as u32;
    let src = &patch.image.mips[0];
    // clipped to the page on every side: a decal may start a few texels over the top or left edge (`DamagePatch::x`)
    for row in 0..patch.image.height {
        let dy = patch.y as i64 + row as i64;
        if dy < 0 {
            continue;
        }
        if dy >= page.height as i64 {
            break;
        }
        for col in 0..patch.image.width {
            let dx = patch.x as i64 + col as i64;
            if dx < 0 {
                continue;
            }
            if dx >= page.width as i64 {
                break;
            }
            let s = ((row * patch.image.width + col) * 4) as usize;
            let d = ((dy as u32 * page.width + dx as u32) * 4) as usize;
            if opaque {
                let t = blitter_texel(page.bpp, [src[s], src[s + 1], src[s + 2], src[s + 3]]);
                page.rgba[d..d + 4].copy_from_slice(&t);
                continue;
            }
            // 0x53FEF0: the source dword (`A R G B`, the 0x2A palette's order) scaled byte by byte
            let lut = |c: u8| (c as u32 * level) >> 8;
            let px = lut(src[s + 3]) << 24 | lut(src[s]) << 16 | lut(src[s + 1]) << 8 | lut(src[s + 2]);
            match page.bpp {
                page_bpp::ARGB1555 => blend_1555(&mut page.rgba[d..d + 4], px),
                page_bpp::RGB565 => blend_565(&mut page.rgba[d..d + 4], px),
                page_bpp::ARGB8888 => blend_32(&mut page.rgba[d..d + 4], px),
                _ => {
                    // Settled unreachable (STATUS, class D): no shipped page is 4444; the original would write
                    // 565 words into one, so this arm is not run for shipped data.
                    let a = src[s + 3] as f32 / 255.0 * (level as f32 / 255.0);
                    if a <= 0.0 {
                        continue;
                    }
                    for k in 0..3 {
                        let out = page.rgba[d + k] as f32 * (1.0 - a) + src[s + k] as f32 * a;
                        page.rgba[d + k] = out.round().clamp(0.0, 255.0) as u8;
                    }
                }
            }
        }
    }
}
