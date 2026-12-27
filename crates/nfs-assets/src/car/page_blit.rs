//! The pictures laid into a car's pages: the entry's class, its palette and tints, the blit.

use super::*;

/// What the page builder decides about one entry, from its source format, its page's `bpp`, its tint flag `bl` and its section: the
/// single place the page builder (`build_pages_hd`), the exporter's entry list (`car_entries`) and the HD eligibility share.
#[derive(Debug, Clone, Copy)]
pub(super) struct EntryClass {
    /// the path the builder sends the entry down
    pub(super) path: BlitPath,
    /// the paint-slot rule runs on it (a palette or texel path)
    pub(super) tinted: bool,
    /// its section carries page text
    pub(super) has_text: bool,
    /// a tinted palette entry on a 565 page: the original writes nothing there, so an HD image has nothing to replace
    pub(super) palette_on_565: bool,
}

impl EntryClass {
    /// Whether the exporter puts the entry in the pack: no page text, and not a tinted palette entry on a 565 page.
    pub(super) fn hd_eligible(&self) -> bool {
        !self.has_text && !self.palette_on_565
    }
}

pub(super) fn classify_entry(fmt: nfs_formats::fsh::PixelFormat, page_fmt: i64, bl: bool, sec: Option<&nfs_formats::ini::IniSection>) -> EntryClass {
    let path = match fmt {
        nfs_formats::fsh::PixelFormat::Indexed8 if bl => BlitPath::Palette,
        nfs_formats::fsh::PixelFormat::Argb8888 if bl && (page_fmt == page_bpp::ARGB8888 || page_fmt == page_bpp::ARGB1555) => BlitPath::Texel,
        _ => BlitPath::Blitter,
    };
    EntryClass { path, tinted: path != BlitPath::Blitter, has_text: section_has_text(sec), palette_on_565: page_fmt == page_bpp::RGB565 && path == BlitPath::Palette }
}

/// Which of the page builder's paths an entry takes (`RE/notes/car-model.md` §5.4).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum BlitPath {
    /// 0x444130: an 8-bit source with the tint flag set — its palette tinted, then written by the
    /// page's format (32 0x444400, 1555 0x444329, 4444 0x444255; a 565 page gets nothing).
    Palette,
    /// 0x444494 (32-bit page) / 0x444602 (1555 page): a 32-bit source tinted texel by texel.
    Texel,
    /// Everything else, untinted: a straight copy of a 32-bit source onto a 32-bit page
    /// (0x4447BA), else the software blitter 0x444843 → 0x53D570 → 0x571630, whose converter for
    /// a 32-bit or palette source comes from the table 0x5DE3FC (0x534B90); a 24-bit source is
    /// first made an opaque 8888 copy (0x534D40 → 0x570A00) and takes the 32-bit converter from it.
    Blitter,
}

/// The raw palette indices of an 8-bit SHPI entry's base level (inline or RefPack-packed).
pub(super) fn indexed_texels(fsh: &Fsh, data: &[u8], idx: usize) -> Option<Vec<u8>> {
    let b = &fsh.entries.get(idx)?.blocks[0];
    let n = b.width as usize * b.height as usize;
    let off = b.offset + 16;
    let px = if b.is_compressed() {
        refpack::decompress(data.get(off..b.offset + fsh.image_block_len(data.len(), idx))?).ok()?
    } else {
        data.get(off..off + n)?.to_vec()
    };
    (px.len() >= n).then(|| px[..n].to_vec())
}

/// What 0x444130's palette entry 255 holds when a texel of index 255 reaches the page — see
/// `palette_path_texels`. A zero dword — **measured 2026-10-02 (SRV-B, `RE/notes/REFERENCE-2026-10-02-SRVB.md` §3):** the entry is
/// deterministic stack content (identical over two runs: 0x9 / 0xA, 0x005CD714, 0x00523ADD by copy) whose
/// **alpha byte is always 0**, so on the 1555 pages every index-255 texel takes it is transparent, as here.
pub(super) const PALETTE_ENTRY_255: [u8; 4] = [0, 0, 0, 0];

/// 0x444130's palette path, texel by texel: the palette is copied to a stack buffer through the
/// tint rule (`tint_texel`) and the texels written through the copy. The copy loop runs **255**
/// times (0x444181 `mov [ebp−8], 0xFF` … 0x44422A), so entry 255 is never written. The buffer is
/// `_alloca(0x41C)` (0x444159 `mov eax, 0x41C; call 0x5A1E90` — the CRT stack probe, which moves
/// `esp` and only reads the pages it touches) rounded up to 32 bytes (0x444163…0x444169); nothing
/// clears it, so entry 255 is whatever dword lies there: 0x4C…0x30 bytes below the stack pointer
/// of the builder's call (0x44407E / 0x4440BA), at a place set by that pointer's 32-byte phase.
/// For the first copy (0x44407E) the eight places hold, from the top: 0x00444163 (the probe's
/// return, 0x44415E), 0x7B (its saved `ecx`, the source's SHPI code left by 0x537F90), then what
/// 0x439EE0's last 0x523B00 (the entry section's `tint`) left — the key `"tint"` 0x5CD714, the
/// `.tpg` object `[car+4]`, 0x523ADD, the saved `edi` (the file number) and `esi` (`car+4`), the
/// key again — or, for an entry with no section of its own, what the section lookup 0x523E20 and
/// `sprintf` left (the name buffer's address, 0x439F62, …). For the mirror copy (0x4440BA) the
/// place lies in 0x444880's frame, whose `"file%d.%c%c%c%c"` name text sits there. Which of them
/// it is the exe does not fix (MSVC 6 frames, no stack alignment; the thread's first `esp` is the
/// system's) — UNKNOWN. Every index-255 texel of the shipped data takes a **1555** page
/// (`examples/pagesrc.rs`: the drivers' `Suit.fsh` / `Head.fsh` entries, the `f901` `flag` / `eng`,
/// the `eas8` `hood`), whose writer 0x444329 keeps bit 15 = `alpha > 0`. The candidates of the
/// first copy with the alpha byte zero — all but the two `.tpg` pointers — leave the texel
/// transparent there, so the port takes a zero dword (settled: the alpha byte of that texel is always 0 on the original, closed by SRV-B in
/// REFERENCE-2026-10-02-SRVB.md; the colour bits differ by
/// candidate and only reach the screen through the filter).
pub(super) fn palette_path_texels(palette: &[[u8; 4]; 255], indices: &[u8], tints: &[[u8; 3]; 18]) -> Vec<u8> {
    let pal: Vec<[u8; 4]> = palette.iter().map(|&c| tint_texel(c, tints)).collect();
    let mut out = Vec::with_capacity(indices.len() * 4);
    for &ix in indices {
        out.extend_from_slice(&pal.get(ix as usize).copied().unwrap_or(PALETTE_ENTRY_255));
    }
    out
}

/// 0x537FB0: the palette block of the SHPI entry at `entry` — the chain walked from the image
/// block by each block's 24-bit size field (`dword >> 8`, 0 = the last block) to the first block
/// whose code is one of 0x22, 0x23, 0x24, 0x29, 0x2A, 0x2C, 0x2D, 0x2E; `None` (a null pointer)
/// when there is none.
pub(super) fn clut_block(data: &[u8], entry: usize) -> Option<usize> {
    let mut at = entry;
    loop {
        let d = get_u32(data, at)?;
        if matches!(d & 0xFF, 0x22 | 0x24 | 0x23 | 0x29 | 0x2A | 0x2C | 0x2D | 0x2E) {
            return Some(at);
        }
        if d & 0xFFFF_FF00 == 0 {
            return None;
        }
        at = at.checked_add_signed(((d as i32) >> 8) as isize)?;
    }
}

/// The palette 0x444130 tints: 0x537FB0's block (`clut_block`), read from `block + 0x10` as
/// **255 little-endian dwords** `B G R A` (0x44417B `add edi, 0x10`, 0x44418F `[edi+3]`,
/// 0x4441B7 `[edi]`, 0x44421D `add edi, 4`) whatever the block's own format — the builder never
/// calls the converter 0x5346D0 the blitter uses. For a 0x2A palette (`B G R A` per colour) that
/// is the palette itself. The `eas8` `hood` / `grad` and `gt3` `det2` entries carry a **0x24**
/// block instead (three bytes a colour, 256 of them): read as dwords, colour `k` is bytes
/// `4k…4k+3` of it — channels of neighbouring colours, the fourth byte (another colour's) standing
/// for the alpha that picks the paint slot — and past colour 191 the dwords run on into the next
/// entry's header and texels (`hood` into `rea`, `det2` into `dec`; `examples/pagesrc.rs`), all
/// inside the same SHPI. A dword past the end of the file here would be whatever follows the SHPI
/// in the loaded `.crp`; the port takes the zero dword there (no shipped palette-path entry reads
/// that far). `None` when there is no palette block at all — 0x444130 would read through a null
/// pointer; no shipped entry does.
pub(super) fn palette_path_palette(data: &[u8], entry: usize) -> Option<[[u8; 4]; 255]> {
    let base = clut_block(data, entry)? + 0x10;
    let mut pal = [[0u8; 4]; 255];
    for (k, c) in pal.iter_mut().enumerate() {
        if let Some(d) = data.get(base + 4 * k..base + 4 * k + 4) {
            *c = [d[2], d[1], d[0], d[3]];
        }
    }
    Some(pal)
}

/// The paint-slot rule of 0x444130 (palette) and 0x444494 / 0x444602 (texels):
/// `slot = 20 − ((a+1)·20 >> 8)`; slots 0 / 10 / 20 are kept as they are, the others become
/// `tint[slot − 1 − (slot > 10)] × grey >> 8` (grey = the red byte) with alpha `a > 0 ? FF : 0` —
/// 0xFF on every tinted slot (0x4441AA…0x4441FC, 0x444576).
pub(super) fn tint_texel(s: [u8; 4], tints: &[[u8; 3]; 18]) -> [u8; 4] {
    let slot = 20 - (((s[3] as u32 + 1) * 20) >> 8);
    if slot == 0 || slot == 10 || slot == 20 {
        // copied unchanged, alpha and all: a wheel face's corners outside the tyre keep their 0
        // and the blended `CarWheel` pass leaves them out. *(Until 2026-09-25 the port forced 255
        // on every page but the window and alpha ones, its own rule, which drew the corners of
        // the spinning face square as black wedges past the tyre.)*
        return s;
    }
    let paint = tints[(slot - 1 - u32::from(slot > 10)) as usize];
    let grey = s[0] as u32;
    [((paint[0] as u32 * grey) >> 8) as u8, ((paint[1] as u32 * grey) >> 8) as u8, ((paint[2] as u32 * grey) >> 8) as u8, 255]
}

/// A channel cut to its high `bits` and brought back to eight bits by repeating them — what the
/// sampler reads out of the D3D 4444 / 1555 / 565 texture dx7z makes of the page (its format
/// classifier 0x60003710 knows 1555, 565, 4444, 888 and 8888). For 4 bits this is `x·17`, exactly
/// `x/15`; for 5 and 6 bits the byte nearest `x/31`, `x/63` up to rounding (PORT-DEVIATION D29: the
/// hardware's expansion is in no code).
pub(super) fn expand(v: u8, bits: u32) -> u8 {
    let x = (v >> (8 - bits)) as u32;
    ((x << (8 - bits)) | (x >> (2 * bits - 8))) as u8
}

/// What a page of format `bpp` keeps of one texel the **blitter** writes into it — `blit`'s
/// `BlitPath::Blitter` arm, for a caller outside this module that writes a page at run time (the
/// track room's picture panels, 0x4EAD74 → 0x53D570, and their marker, 0x56D4C0 → 0x571630): 4444
/// every channel to its high nibble, 565 `r >> 3`, `g >> 2`, `b >> 3` with the alpha dropped, 1555
/// five bits and the alpha bit "the source dword is not 0", 32 kept.
pub fn blitter_texel(bpp: i64, t: [u8; 4]) -> [u8; 4] {
    match bpp {
        page_bpp::ARGB4444 => t.map(|c| expand(c, 4)),
        page_bpp::RGB565 => [expand(t[0], 5), expand(t[1], 6), expand(t[2], 5), 255],
        page_bpp::ARGB1555 => [expand(t[0], 5), expand(t[1], 5), expand(t[2], 5), if t != [0; 4] { 255 } else { 0 }],
        _ => t,
    }
}

/// Copy `src` into the page at (x, y), applying the paint-slot rule (RE/notes/car-model.md §5):
/// `tint_texel` on the `Texel` path (the `Palette` path's texels come already tinted through their
/// palette, `palette_path_texels`; the blitter tints nothing). Then the texel is stored as the original's writer for that
/// path stores it in the page's format, and read back at eight bits (`expand`) — §5.4:
///
/// * **4444** — every channel truncated to its high nibble, alpha too: the blitter's 32 → 4444
///   converter 0x570540 (`byte >> 4`, no rounding, no dither) and the palette path's 0x444255.
/// * **565** — `r >> 3`, `g >> 2`, `b >> 3`, alpha dropped (0x570510 → 0x572F30); the palette
///   path has no 565 writer (0x44424F leaves), so a tinted 8-bit source leaves the page as it was.
/// * **1555** — `r`, `g`, `b` truncated to five bits; the alpha bit is `alpha > 0` on the builder's
///   own paths (0x4446DD…0x4446F3, 0x444730…0x444740, 0x444383…0x44438E) and "the source dword is
///   not 0" through the blitter (0x570370 → 0x572F5B: an all-zero texel stays 0, any other gets
///   0x8000, so a coloured texel with alpha 0 turns opaque there).
/// * **32** — kept as it is.
pub(super) fn blit(page: &mut TexturePage, src: &[u8], w: u32, h: u32, (x, y): (i64, i64), path: BlitPath, tints: &[[u8; 3]; 18]) {
    for row in 0..h as i64 {
        let py = y + row;
        if py < 0 || py >= page.height as i64 {
            continue;
        }
        for col in 0..w as i64 {
            let px = x + col;
            if px < 0 || px >= page.width as i64 {
                continue;
            }
            let s = &src[((row as u32 * w + col as u32) * 4) as usize..][..4];
            let d = &mut page.rgba[((py as u32 * page.width + px as u32) * 4) as usize..][..4];
            // the `Texel` path tints here; the `Palette` path's texels come tinted through their
            // palette (`palette_path_texels`); the blitter tints nothing
            let t: [u8; 4] = if path == BlitPath::Texel { tint_texel([s[0], s[1], s[2], s[3]], tints) } else { [s[0], s[1], s[2], s[3]] };
            // what the page's surface keeps of the texel (see above). *(Until 2026-09-25 a 4444
            // page kept all eight bits of every channel and a 565 / 1555 one all eight of colour,
            // and the 1555 alpha bit was `alpha > 0` on every path.)*
            match page.bpp {
                page_bpp::ARGB4444 => d.copy_from_slice(&t.map(|c| expand(c, 4))),
                page_bpp::RGB565 if path == BlitPath::Palette => {}
                page_bpp::RGB565 => d.copy_from_slice(&[expand(t[0], 5), expand(t[1], 6), expand(t[2], 5), 255]),
                page_bpp::ARGB1555 => {
                    let bit = if path == BlitPath::Blitter { t != [0; 4] } else { t[3] > 0 };
                    d.copy_from_slice(&[expand(t[0], 5), expand(t[1], 5), expand(t[2], 5), if bit { 255 } else { 0 }]);
                }
                _ => d.copy_from_slice(&t),
            }
        }
    }
}
