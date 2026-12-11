//! ENHANCEMENT E53 (new font and alignment: the open font): with E53 on, the letters of the Univers family (`FEData/Art/Univers*.ffn`,
//! `UniversC*.ffn`, `GameData/DashHud/UniversC12b.ffn`, `unviers9b.ffn`, `unviers9bi.ffn`) are drawn with Roboto (SIL OFL 1.1,
//! in `enhanced/fonts/` with its licence) at the window's pixels instead of the `.ffn` bitmaps. Level 0 never comes here: the `.ffn` glyphs
//! exactly as before. A missing font file leaves the `.ffn` glyphs too (one log line).
//!
//! The layout stays the original's: [`super::BitmapFont`] still measures and places every string with the `.ffn`'s metrics
//! (0x53DAB0, 0x53ECE0); only the quads drawn change ([`super::BitmapFont::place`]). The open font is drawn at the size whose cap
//! height equals the `.ffn`'s (the ink rows of its `H`, or `0` in a digits-only font), on the `.ffn`'s baseline, in the
//! `.ffn`'s weight and width (Roboto's `wght` / `wdth` axes; `C` = condensed, `m` = medium) and slanted 12° for the italic
//! `unviers9bi`.
//!
//! Text decoding: the port carries a string as one [`nfs_formats::locale::cp1252`] char per byte and the `.ffn` lookup takes
//! the byte back (0x573AB0); the open font needs the letter. A byte is read in the code page of its source: the car names of
//! `nfs5.car` ([`register_latin1_names`]) in Windows-1252, every other string in the string tables' code page
//! ([`note_strings`]: Windows-1251 for the Russian edition's `FEStrings.loc` / `hud.loc`, 1252 for `FEStrings.csv`).
//!
//! TEST GLUE: `NFS_E53_FONT=ffn` draws the `.ffn` glyphs with E53 on, as E53 off draws them, `NFS_E53_FONT_DIR` names the
//! folder holding the font file (default: `enhanced/fonts`, found as `enhanced/layouts` is), `NFS_E53_CODEPAGE=1251|1252`
//! overrides the detected code page.

use std::collections::HashMap;
use std::sync::atomic::{AtomicU16, Ordering};
use std::sync::{OnceLock, RwLock};

use ab_glyph::{Font as _, FontVec, Outline, OutlineCurve, OutlinedGlyph, Point, PxScale, Rect, ScaleFont as _, VariableFont as _, point};
use nfs_formats::fnt::Font;

/// The font file in `enhanced/fonts` (Google Fonts' variable Roboto, axes `wdth` 75…100 and `wght` 100…900).
pub const FONT_FILE: &str = "Roboto[wdth,wght].ttf";

/// The slant of the italic `.ffn` (`unviers9bi`): the outline sheared by tan 12°.
const ITALIC_SLANT_DEG: f32 = 12.0;

/// The string tables' code page ([`note_strings`]).
static TABLE_CODEPAGE: AtomicU16 = AtomicU16::new(1252);
/// The strings whose bytes are Windows-1252 whatever the tables' code page: `nfs5.car`'s display names.
static LATIN_NAMES: RwLock<Vec<String>> = RwLock::new(Vec::new());

/// Whether E53 draws the open font (TEST GLUE `NFS_E53_FONT=ffn`: the `.ffn` glyphs).
pub fn enabled() -> bool {
    !matches!(crate::config::cfg().nfs_e53_font.as_str().map(|s| s.trim().to_ascii_lowercase()).as_deref(), Some("ffn"))
}

/// The font file, read once; `None` (and one log line) when it is not there.
fn font_bytes() -> Option<&'static [u8]> {
    static CACHE: OnceLock<Option<Vec<u8>>> = OnceLock::new();
    CACHE
        .get_or_init(|| {
            let dir = match crate::config::cfg().nfs_e53_font_dir.as_str() {
                Some(d) => Some(std::path::PathBuf::from(d)),
                None => {
                    let root = nfs_assets::GamePaths::locate().ok().map(|p| p.root);
                    crate::enhanced::enhanced_subdir(root.as_deref(), "fonts")
                }
            };
            let found = dir.as_ref().and_then(|d| std::fs::read(d.join(FONT_FILE)).ok());
            if found.is_none() {
                tracing::warn!(dir = ?dir, file = FONT_FILE, "E53: the open font is missing, the menus keep the original's letters");
            }
            found
        })
        .as_deref()
}

/// Windows-1251 or -1252 byte → its letter.
pub fn decode(b: u8, codepage: u16) -> char {
    if codepage == 1251 { nfs_formats::locale::cp1251(b) } else { nfs_formats::locale::cp1252(b) }
}

/// The code page of a string table's text: Windows-1251 when its bytes 0xC0…0xFF outnumber its ASCII letters (Cyrillic text,
/// the Russian edition's), else 1252. APPROXIMATION (port-side): the `.loc` carries no code page and the original never decodes
/// its bytes (the `.ffn` holds whatever letter the edition put at each byte); this only picks which letters the open font draws.
pub fn guess_codepage<'a>(texts: impl IntoIterator<Item = &'a str>) -> u16 {
    let (mut high, mut ascii) = (0usize, 0usize);
    for c in texts.into_iter().flat_map(|t| t.chars()) {
        match c as u32 {
            0xC0..=0xFF => high += 1,
            _ if c.is_ascii_alphabetic() => ascii += 1,
            _ => {}
        }
    }
    if high > ascii { 1251 } else { 1252 }
}

/// Tell the open font which code page the loaded string tables are in: `from_csv` (`FEStrings.csv`, Windows-1252 by its own
/// header) or else [`guess_codepage`]. `NFS_E53_CODEPAGE` wins.
pub fn note_strings(s: &nfs_formats::locale::Strings, from_csv: bool) {
    let cp = match crate::config::cfg().nfs_e53_codepage.as_str().and_then(|v| v.trim().parse::<u16>().ok()) {
        Some(cp) => cp,
        None if from_csv => 1252,
        None => guess_codepage(s.fe_by_id.values().map(String::as_str)),
    };
    TABLE_CODEPAGE.store(cp, Ordering::Relaxed);
}

/// Strings that come from `nfs5.car` (Windows-1252 car names, `Coupé`).
pub fn register_latin1_names(names: impl IntoIterator<Item = String>) {
    let mut v = LATIN_NAMES.write().unwrap_or_else(|e| e.into_inner());
    for n in names {
        if n.chars().any(|c| c as u32 >= 0x80) && !v.contains(&n) {
            v.push(n);
        }
    }
}

/// The code page `text`'s bytes are in: 1252 for a registered car name, a part of one (a cut name, `Coupé...`) or a line
/// holding one (`'65 911 Coupé (1/3)`), else the tables'.
pub fn codepage_for(text: &str) -> u16 {
    if text.chars().any(|c| c as u32 >= 0x80) {
        let t = text.trim().trim_end_matches("...").trim_end_matches('\u{2026}');
        if !t.is_empty() && LATIN_NAMES.read().unwrap_or_else(|e| e.into_inner()).iter().any(|n| n.contains(t) || t.contains(n.as_str())) {
            return 1252;
        }
    }
    TABLE_CODEPAGE.load(Ordering::Relaxed)
}

/// PORT-DEVIATION D26 («ё»): the port's own Russian strings carry «ё» / «Ё» as their Windows-1251 bytes 0xB8 / 0xA8
/// (`enhanced::strings`); no `.ffn` has the letter (those bytes are a Latin `¸` / `¨` or nothing), so the `.ffn` lays it out
/// and draws it as «е» / «Е» (0xE5 / 0xC5), and the open font draws «ё» / «Ё» in that slot. `None` for any other char, and in
/// a text not in Windows-1251.
pub fn yo_slot(ch: char, text: &str) -> Option<char> {
    let e = match ch {
        '\u{B8}' => '\u{E5}',
        '\u{A8}' => '\u{C5}',
        _ => return None,
    };
    (codepage_for(text) == 1251).then_some(e)
}

/// The style of a Univers `.ffn` file.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Style {
    pub condensed: bool,
    /// Roboto's `wght`
    pub weight: f32,
    pub italic: bool,
}

/// Whether the `.ffn` file `name` is of the Univers family the open font replaces, and its style.
pub fn style_of(name: &str) -> Option<Style> {
    let n = name.to_ascii_lowercase();
    let stem = n.strip_suffix(".ffn").unwrap_or(&n);
    let rest = stem.strip_prefix("univers").or_else(|| stem.strip_prefix("unviers"))?;
    // `UniversC11m` is the medium cut, every other file bold (`b`); `bi` is the HUD's italic digits
    let italic = rest.ends_with("bi");
    let weight = if rest.ends_with('m') { 500.0 } else { 700.0 };
    Some(Style { condensed: rest.starts_with('c'), weight, italic })
}

/// One letter of the open font rasterised at the window's pixels.
pub struct OpenGlyph {
    /// the coverage box in pixels, its top-left relative to the pen on the baseline (y down)
    pub left: f32,
    pub top: f32,
    pub w: u16,
    pub h: u16,
    /// the natural advance in pixels
    pub adv: f32,
    /// coverage, `w × h`
    pub coverage: Vec<u8>,
    /// the box's top-left in the font's atlas (set by the atlas)
    pub cell: (u16, u16),
}

/// The open font as one `.ffn` draws it.
pub struct OpenFace {
    /// window pixels per `.ffn` texel
    pub px: f32,
    /// the `.ffn`'s baseline below the line's top, in texels
    pub baseline: f32,
    /// the top of the capitals below the line's top, in texels: the `.ffn`'s reference letter's (the open font is fitted to it)
    pub cap_top: f32,
    /// the top of the open font's lower case (its `x`, flat: no overshoot) below the line's top, in texels; `None` in a font
    /// without letters
    pub x_top: Option<f32>,
    pub glyphs: HashMap<char, OpenGlyph>,
}

/// The ink rows of `ch`'s `.ffn` glyph (texels at half intensity or more): `(top, bottom)` relative to the line's top.
pub(crate) fn ffn_ink_rows(font: &Font, ch: char) -> Option<(i32, i32)> {
    let g = font.lookup(ch)?;
    let rows: Vec<i32> = (0..g.height as u32)
        .filter(|&j| (0..g.width as u32).any(|i| font.texel(g.x as u32 + i, g.y as u32 + j) >= 8))
        .map(|j| j as i32)
        .collect();
    Some((g.offset_y as i32 + *rows.first()?, g.offset_y as i32 + *rows.last()? + 1))
}

/// The glyph's outline, sheared by `slant` (x += y · slant, font units, y up), with its box taken from the curves themselves: for
/// an instance of a variable font the box the font answers is the default instance's, and a letter reaching past it would
/// rasterise into a filled block.
fn true_outline(face: &FontVec, id: ab_glyph::GlyphId, slant: f32) -> Option<Outline> {
    let o = face.outline(id)?;
    let sh = |p: Point| point(p.x + p.y * slant, p.y);
    let curves: Vec<OutlineCurve> = o
        .curves
        .iter()
        .map(|c| match *c {
            OutlineCurve::Line(a, b) => OutlineCurve::Line(sh(a), sh(b)),
            OutlineCurve::Quad(a, b, c) => OutlineCurve::Quad(sh(a), sh(b), sh(c)),
            OutlineCurve::Cubic(a, b, c, d) => OutlineCurve::Cubic(sh(a), sh(b), sh(c), sh(d)),
        })
        .collect();
    let pts = curves.iter().flat_map(|c| match *c {
        OutlineCurve::Line(a, b) => vec![a, b],
        OutlineCurve::Quad(a, b, c) => vec![a, b, c],
        OutlineCurve::Cubic(a, b, c, d) => vec![a, b, c, d],
    });
    let (mut x0, mut y0, mut x1, mut y1) = (f32::MAX, f32::MAX, f32::MIN, f32::MIN);
    for p in pts {
        (x0, y0, x1, y1) = (x0.min(p.x), y0.min(p.y), x1.max(p.x), y1.max(p.y));
    }
    if x0 >= x1 || y0 >= y1 {
        return None;
    }
    // ab_glyph's box: `min` = (x_min, y_max), `max` = (x_max, y_min), font units with y up
    Some(Outline { bounds: Rect { min: point(x0, y1), max: point(x1, y0) }, curves })
}

impl OpenFace {
    /// The open face for the `.ffn` `font` loaded from file `name`, at `px` window pixels per texel; `None` when the font is not
    /// a Univers one, `NFS_E53_FONT=ffn` or the font file is missing.
    pub fn build(font: &Font, name: &str, px: f32) -> Option<Self> {
        let style = style_of(name)?;
        if !enabled() {
            return None;
        }
        let mut face = FontVec::try_from_vec(font_bytes()?.to_vec()).ok()?;
        face.set_variation(b"wght", style.weight);
        face.set_variation(b"wdth", if style.condensed { 75.0 } else { 100.0 });
        let slant = if style.italic { ITALIC_SLANT_DEG.to_radians().tan() } else { 0.0 };
        // the reference letter: `H`, or `0` in a font of digits (`unviers9bi`)
        let (refc, (top, bottom)) = ['H', '0'].into_iter().find_map(|c| Some((c, ffn_ink_rows(font, c)?)))?;
        let cap_tex = (bottom - top) as f32;
        let ob = true_outline(&face, face.glyph_id(refc), 0.0)?.bounds;
        let cap_units = (ob.max.y - ob.min.y).abs().max(1.0);
        let factor = cap_tex * px / cap_units;
        // the x-height: the top of the outline of `x` (Latin and Cyrillic lower case share it), in texels above the baseline
        // (`bounds.min.y` is the top, y up); none in a font of digits
        let x_top = (refc == 'H')
            .then(|| true_outline(&face, face.glyph_id('x'), 0.0))
            .flatten()
            .map(|o| bottom as f32 - o.bounds.min.y * factor / px);
        let scale = PxScale::from(factor * face.height_unscaled());
        let scaled = face.as_scaled(scale);
        let mut glyphs = HashMap::new();
        let mut chars: Vec<char> = font.glyphs.iter().filter(|g| g.ch > 0x20 && g.ch <= 0xFF).flat_map(|g| [1251, 1252].map(|cp| decode(g.ch as u8, cp))).collect();
        // «ё» / «Ё», which no `.ffn` has (PORT-DEVIATION D26): drawn in the slot of «е» / «Е» ([`yo_slot`])
        for (yo, e) in [('ё', 'е'), ('Ё', 'Е')] {
            if chars.contains(&e) {
                chars.push(yo);
            }
        }
        for c in chars {
            if c == '\u{FFFD}' || glyphs.contains_key(&c) {
                continue;
            }
            let id = face.glyph_id(c);
            if id.0 == 0 {
                continue;
            }
            let adv = scaled.h_advance(id);
            let glyph = id.with_scale_and_position(scale, point(0.0, 0.0));
            let og = match true_outline(&face, id, slant).map(|o| OutlinedGlyph::new(glyph, o, scaled.scale_factor())) {
                Some(o) => {
                    let b = o.px_bounds();
                    let (w, h) = (b.width().round() as u16, b.height().round() as u16);
                    let mut coverage = vec![0u8; w as usize * h as usize];
                    o.draw(|x, y, v| {
                        if x < w as u32 && y < h as u32 {
                            coverage[y as usize * w as usize + x as usize] = (v.clamp(0.0, 1.0) * 255.0).round() as u8;
                        }
                    });
                    OpenGlyph { left: b.min.x, top: b.min.y, w, h, adv, coverage, cell: (0, 0) }
                }
                None => OpenGlyph { left: 0.0, top: 0.0, w: 0, h: 0, adv, coverage: Vec::new(), cell: (0, 0) },
            };
            glyphs.insert(c, og);
        }
        Some(Self { px, baseline: bottom as f32, cap_top: top as f32, x_top, glyphs })
    }
}

/// Window pixels per front-end texel: the 640x480 design is drawn `height / 480` window pixels a texel (pillarboxed,
/// `layout::design_place`); a scripted still's height is `NFS_SHOT_SIZE`'s (TEST GLUE), else the window's.
pub fn fe_px_per_texel(r: &nfs_renderer::Renderer) -> f32 {
    let shot_h = crate::config::cfg().nfs_shot_size.as_str().and_then(|v| v.split_once('x')).and_then(|(_, h)| h.trim().parse::<u32>().ok());
    shot_h.unwrap_or(r.size().1).max(1) as f32 / 480.0
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn style_of_the_univers_files() {
        assert_eq!(style_of("UniversC12b.ffn"), Some(Style { condensed: true, weight: 700.0, italic: false }));
        assert_eq!(style_of("universc11m.ffn"), Some(Style { condensed: true, weight: 500.0, italic: false }));
        assert_eq!(style_of("unviers9bi.ffn"), Some(Style { condensed: false, weight: 700.0, italic: true }));
        assert_eq!(style_of("Univers45b.FFN"), Some(Style { condensed: false, weight: 700.0, italic: false }));
        assert_eq!(style_of("debug.ffn"), None);
    }

    /// The code-page guess (APPROXIMATION): Cyrillic bytes outnumbering ASCII letters read as Windows-1251.
    #[test]
    fn the_code_page_guess() {
        // «главное меню» as Windows-1251 bytes, carried one cp1252 char per byte
        let ru: String = [0xE3u8, 0xEB, 0xE0, 0xE2, 0xED, 0xEE, 0xE5, 0x20, 0xEC, 0xE5, 0xED, 0xFE].iter().map(|&b| nfs_formats::locale::cp1252(b)).collect();
        assert_eq!(guess_codepage([ru.as_str(), "OK"]), 1251);
        assert_eq!(guess_codepage(["Main Menu", "Coup\u{e9}"]), 1252);
        assert_eq!(ru.chars().map(|c| decode(nfs_formats::locale::to_cp1252(c).unwrap(), 1251)).collect::<String>(), "главное меню");
    }

    /// TEST GLUE: prints a few rasterised letters of `PROBE_FFN` at `PROBE_PX` (with `NFS_E53_FONT_DIR` set).
    #[test]
    #[ignore]
    fn probe_letters() {
        let path = std::env::var("PROBE_FFN").unwrap();
        let font = nfs_formats::fnt::Font::parse(&std::fs::read(&path).unwrap()).unwrap();
        let px: f32 = std::env::var("PROBE_PX").unwrap().parse().unwrap();
        let name = std::path::Path::new(&path).file_name().unwrap().to_str().unwrap();
        let f = super::OpenFace::build(&font, name, px).unwrap();
        for c in ['y', 'k', '0'] {
            let Some(g) = f.glyphs.get(&c) else { continue };
            println!("{c}: {}x{} left {} top {}", g.w, g.h, g.left, g.top);
            for j in 0..g.h as usize {
                println!("{}", (0..g.w as usize).map(|i| match g.coverage[j * g.w as usize + i] { 0 => '.', 1..=100 => '+', _ => '#' }).collect::<String>());
            }
        }
    }
}
