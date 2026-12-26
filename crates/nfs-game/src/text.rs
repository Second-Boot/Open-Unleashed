//! HUD text from the original `FNTF` bitmap fonts, emitted as one sprite per glyph.

use nfs_formats::fnt::Font;
use nfs_renderer::{Renderer, Sprite, TextureData, TextureId};

pub mod open_font;
pub use open_font::{note_strings, register_latin1_names};

pub struct BitmapFont {
    font: Font,
    /// Where each glyph sits in the texture ([`GlyphAtlas`]; its pixels are handed to the renderer at upload).
    atlas: GlyphAtlas,
    texture: TextureId,
    /// Window aspect the screen-space `sprites` lays a line out for (4:3 until told otherwise).
    aspect: f32,
    /// ENHANCEMENT E53 ([`open_font`]): the open font the letters are drawn with, its glyphs in the same atlas below the
    /// `.ffn`'s cells; `None` (E53 off, not a Univers font, no font file) = the `.ffn` glyphs.
    open: Option<open_font::OpenFace>,
    /// ENHANCEMENT E53: the `.ffn` file's name and the scale it is drawn at (`None`: the front end's, taken again at each
    /// rebuild) for a font [`Self::refresh`] can rebuild; `None` for an unnamed upload
    named: Option<(String, Option<f32>)>,
    /// ENHANCEMENT E53: whether the atlas was built with E53 on
    built_e53: bool,
}

/// The texture the glyph sprites sample (FONT-UNDERMARK, `RE/notes/layouts.md` §2.1): the font's atlas re-laid with every
/// glyph in a cell of its own, ringed by one texel that repeats the glyph's edge — what drawing each glyph as a texture of its
/// own with `CLAMP` addressing would sample. Inside the cell the texels are the `.ffn`'s, unchanged.
///
/// The `.ffn` atlases pack the glyphs edge to edge (in `Univers8b.ffn` 96 of the 192 glyphs have the next row's glyph on the
/// texel row right under their cell), and the original draws a glyph quad with the cell's exact texel rectangle — 0x53DD20
/// takes `rec+4` / `rec+6` plus the font's UV offsets `+0xD0` / `+0xD4` (states 0x12 / 0x13, both 0 from creation, 0x53C6C0 →
/// 0x53E890; no caller sets them again) and `+ width` / `+ height` — under `LINEAR` filtering. That reads nothing outside the
/// cell only because the front end is a 640x480 mode (0x4D3440 → 0x467FC0(640, 480)) drawn texel for pixel, the pixel centres
/// on the texel centres (dx7z's −0.5, 0x6000D580); the display enlarges the finished frame. The port draws the 640x480 design
/// straight at the window's size (PORT-DEVIATION D14), so a glyph quad is magnified, and with the `.ffn`'s own atlas the
/// bilinear footprint of its outer pixels reached up to half a texel into the neighbouring cell: the neighbour's edge showed
/// as a broken line under or beside the letter. (The original's frames under the `dx7` driver, a 640x480 frame stretched, have
/// none; the third-party `opengl3` wrapper, which rasterises the mode at the window's size, shows the same marks.) Bilinear
/// magnification and the sprite sampler's single-level minification never reach further than one texel outside the
/// rectangle, so one texel of ring is enough; at 640x480 every sample falls on a texel centre and the frame is the same as
/// from the `.ffn`'s own atlas (checked byte for byte on the quick-race lists).
struct GlyphAtlas {
    width: u16,
    height: u16,
    /// The glyph's top-left in this atlas, by key (the keys of a font are unique); a zero-sized glyph has none.
    cells: std::collections::HashMap<u16, (u16, u16)>,
    rgba: Vec<u8>,
}

impl GlyphAtlas {
    /// The atlas's width: wide enough for any shipped glyph's cell (the widest `.ffn` atlas is 240).
    const WIDTH: u16 = 256;

    fn build(font: &Font) -> Self {
        // shelf packing in record order, each cell `w + 2` by `h + 2`
        let width = font.glyphs.iter().map(|g| g.width as u16 + 2).max().unwrap_or(0).max(Self::WIDTH);
        let mut cells = std::collections::HashMap::new();
        let (mut x, mut y, mut shelf) = (0u16, 0u16, 0u16);
        for g in font.glyphs.iter().filter(|g| g.width > 0 && g.height > 0) {
            let (cw, ch) = (g.width as u16 + 2, g.height as u16 + 2);
            if x + cw > width {
                x = 0;
                y += shelf;
                shelf = 0;
            }
            cells.insert(g.ch, (x + 1, y + 1));
            x += cw;
            shelf = shelf.max(ch);
        }
        let height = (y + shelf).max(1);
        let mut rgba = vec![0u8; width as usize * height as usize * 4];
        let (aw, ah) = (font.atlas_width as i32, font.atlas_height as i32);
        for g in font.glyphs.iter().filter(|g| g.width > 0 && g.height > 0) {
            let (cx, cy) = cells[&g.ch];
            let (w, h) = (g.width as i32, g.height as i32);
            for j in -1..=h {
                for i in -1..=w {
                    // the cell's own texel, its edge repeated into the ring (and never past the atlas); white with alpha =
                    // intensity × 17, as `Font::atlas_rgba`
                    let sx = (g.x as i32 + i.clamp(0, w - 1)).clamp(0, aw - 1);
                    let sy = (g.y as i32 + j.clamp(0, h - 1)).clamp(0, ah - 1);
                    let a = font.texel(sx as u32, sy as u32) * 17;
                    let o = (((cy as i32 + j) as usize) * width as usize + (cx as i32 + i) as usize) * 4;
                    rgba[o..o + 4].copy_from_slice(&[255, 255, 255, a]);
                }
            }
        }
        Self { width, height, cells, rgba }
    }

    /// ENHANCEMENT E53 (open font): the open font's glyphs packed below the `.ffn` cells (one clear texel between
    /// them), their cells written back into `face`. The atlas grows; the `.ffn` cells keep their texels.
    fn append_open(&mut self, face: &mut open_font::OpenFace) {
        let area: usize = face.glyphs.values().map(|g| (g.w as usize + 1) * (g.h as usize + 1)).sum();
        let width = ((area as f32 * 1.3).sqrt().ceil() as u32).next_power_of_two().clamp(self.width as u32, 4096) as u16;
        let mut keys: Vec<char> = face.glyphs.keys().copied().filter(|c| face.glyphs[c].w > 0).collect();
        keys.sort_by_key(|c| (std::cmp::Reverse(face.glyphs[c].h), *c as u32));
        let (mut x, mut y, mut shelf) = (0u16, self.height + 1, 0u16);
        for c in &keys {
            let g = face.glyphs.get_mut(c).expect("a key of the map");
            if x + g.w + 1 > width {
                x = 0;
                y += shelf + 1;
                shelf = 0;
            }
            g.cell = (x + 1, y);
            x += g.w + 1;
            shelf = shelf.max(g.h);
        }
        let height = y + shelf + 1;
        let mut rgba = vec![0u8; width as usize * height as usize * 4];
        for row in 0..self.height as usize {
            let src = &self.rgba[row * self.width as usize * 4..(row + 1) * self.width as usize * 4];
            rgba[row * width as usize * 4..row * width as usize * 4 + src.len()].copy_from_slice(src);
        }
        for g in face.glyphs.values() {
            for j in 0..g.h as usize {
                for i in 0..g.w as usize {
                    let o = ((g.cell.1 as usize + j) * width as usize + g.cell.0 as usize + i) * 4;
                    rgba[o..o + 4].copy_from_slice(&[255, 255, 255, g.coverage[j * g.w as usize + i]]);
                }
            }
        }
        self.width = width;
        self.height = height;
        self.rgba = rgba;
    }
}

/// ENHANCEMENT E53: whether the renderer's switch is on (any level).
fn e53_on(r: &Renderer) -> bool {
    r.enhancements().level(nfs_renderer::E53) > 0
}

/// ENHANCEMENT E53: the open face of the `.ffn` `font` (file `name`) at `px` window pixels a texel (`None`: the front end's,
/// [`open_font::fe_px_per_texel`]); `None` with E53 off (`e53`) or where [`open_font::OpenFace::build`] gives none.
fn open_face(r: &Renderer, font: &Font, name: &str, px: Option<f32>, e53: bool) -> Option<open_font::OpenFace> {
    if !e53 {
        return None;
    }
    open_font::OpenFace::build(font, name, px.unwrap_or_else(|| open_font::fe_px_per_texel(r)))
}

/// The font's atlas ([`GlyphAtlas::build`]) with the open face's glyphs below the `.ffn` cells (their cells written back into
/// `open`), uploaded as a glyph atlas: ENHANCEMENT E53's level 2 leaves it out of the pictures it samples bicubically.
fn upload_atlas(r: &mut Renderer, font: &Font, open: &mut Option<open_font::OpenFace>) -> (GlyphAtlas, TextureId) {
    let mut atlas = GlyphAtlas::build(font);
    if let Some(face) = open.as_mut() {
        atlas.append_open(face);
    }
    let texture = r.upload_glyph_atlas(&TextureData::single(atlas.width as u32, atlas.height as u32, std::mem::take(&mut atlas.rgba)));
    (atlas, texture)
}

impl BitmapFont {
    pub fn upload(r: &mut Renderer, font: Font) -> Self {
        Self::upload_open(r, font, None)
    }

    /// [`Self::upload`] of the `.ffn` file `name` drawn in the front end (ENHANCEMENT E53: with E53 on, a Univers font's
    /// letters are drawn with the open font at the front end's pixel scale, [`open_font`]).
    pub fn upload_named(r: &mut Renderer, font: Font, name: &str) -> Self {
        Self::upload_e53(r, font, name, None)
    }

    /// [`Self::upload_named`] at `px` window pixels per texel (the race HUD's scale).
    pub fn upload_named_px(r: &mut Renderer, font: Font, name: &str, px: f32) -> Self {
        Self::upload_e53(r, font, name, Some(px))
    }

    fn upload_e53(r: &mut Renderer, font: Font, name: &str, px: Option<f32>) -> Self {
        let e53 = e53_on(r);
        let open = open_face(r, &font, name, px, e53);
        let mut f = Self::upload_open(r, font, open);
        f.named = Some((name.to_string(), px));
        f.built_e53 = e53;
        f
    }

    /// ENHANCEMENT E53: when the switch was turned on or off since this font's atlas was built, build it again (and give the
    /// old texture back), so a screen already showing takes the change at once. Returns whether it did; the caller drops any
    /// glyph runs it kept ([`Self::place`]'s UVs are the old atlas's).
    pub fn refresh(&mut self, r: &mut Renderer) -> bool {
        self.refresh_px(r, None)
    }

    /// [`Self::refresh`] for a font drawn at `px` window pixels per texel now (ENHANCEMENT E57, the HUD's size): the open font is
    /// rasterised again when that changed too.
    pub fn refresh_px(&mut self, r: &mut Renderer, px: Option<f32>) -> bool {
        let e53 = e53_on(r);
        let Some((name, built)) = self.named.clone() else { return false };
        let px = px.or(built);
        if e53 == self.built_e53 && (!e53 || px == built) {
            return false;
        }
        self.named = Some((name.clone(), px));
        let mut open = open_face(r, &self.font, &name, px, e53);
        let (atlas, texture) = upload_atlas(r, &self.font, &mut open);
        r.release_texture(self.texture);
        (self.atlas, self.texture, self.open, self.built_e53) = (atlas, texture, open, e53);
        true
    }

    fn upload_open(r: &mut Renderer, font: Font, mut open: Option<open_font::OpenFace>) -> Self {
        let (atlas, texture) = upload_atlas(r, &font, &mut open);
        Self { font, atlas, texture, aspect: 4.0 / 3.0, open, named: None, built_e53: false }
    }

    /// Tell the font what shape the window is, so a screen-space line keeps the original's spacing.
    pub fn set_aspect(&mut self, aspect: f32) {
        self.aspect = aspect.max(0.1);
    }

    /// The glyph atlas ([`GlyphAtlas`]) the UVs of [`Self::place`] are in.
    pub fn texture(&self) -> TextureId {
        self.texture
    }

    /// Whether the text draw finds a glyph for `ch` — its Windows-1252 byte, else that byte in the
    /// other case ([`Font::lookup`], 0x53DBCC…0x53DBFD).
    pub fn has_glyph(&self, ch: char) -> bool {
        self.font.lookup(ch).is_some()
    }

    /// ENHANCEMENT E53: window pixels per texel the open font was rasterised at; `None` with E53 off (no open face).
    pub fn open_px(&self) -> Option<f32> {
        self.open.as_ref().map(|f| f.px)
    }

    /// ENHANCEMENT E53 (alignment): the optical band of a one-line label, the rows the eye takes as the text's line, in texels
    /// from the line's top, for the open font and for the original's `.ffn`: from the baseline up to the x-height for a label
    /// all in lower case without ascenders (`опции`, `войти`, `options`), up to the cap height when it has a capital, a figure,
    /// a tall sign or a lower-case letter with an ascender (`b d f h k l t ß`, `б ф`) ([`OpticalHeight`]). Descenders (`р у ц
    /// g`), accents, the breve of `й`, the dots of `ё` / `i` and the overshoot of round letters never count: the band is the
    /// font's metrics, not the ink of the text. `None` with E53 off (no open face), for more than one line and for a text of
    /// no letter, figure or tall sign.
    pub fn optical_band(&self, text: &str) -> Option<OpticalBand> {
        let face = self.open.as_ref()?;
        if text.contains('\n') {
            return None;
        }
        let h = self.optical_height(text)?;
        self.band_of(face, h, open_font::codepage_for(text))
    }

    /// ENHANCEMENT E53 (alignment): the optical band of the font itself, for the rows of a list: the cap height to the
    /// baseline (`H`, `0` in the digits-only `unviers9bi`), the same for every row, so the list keeps its even pitch (a band
    /// per text would move each row by its own letters). `None` with E53 off.
    pub fn row_band(&self) -> Option<OpticalBand> {
        let face = self.open.as_ref()?;
        self.band_of(face, OpticalHeight::Cap, 1252)
    }

    fn band_of(&self, face: &open_font::OpenFace, h: OpticalHeight, cp: u16) -> Option<OpticalBand> {
        let base = face.baseline;
        match h {
            // the open font is fitted to the `.ffn`'s cap height on its baseline: one band for both
            OpticalHeight::Cap => Some(OpticalBand { open: (face.cap_top, base), orig: (face.cap_top, base) }),
            OpticalHeight::X => {
                // the `.ffn`'s x-height: its `х` (byte 0xF5 in a Windows-1251 table) or its `x`, both flat-topped
                let probe = if cp == 1251 { '\u{F5}' } else { 'x' };
                let (t, _) = open_font::ffn_ink_rows(&self.font, probe).or_else(|| open_font::ffn_ink_rows(&self.font, 'x'))?;
                Some(OpticalBand { open: (face.x_top?, base), orig: (t as f32, base) })
            }
        }
    }

    /// The height a label reads at ([`Self::optical_band`]), by the letters the font draws: the decoded letter of the `.ffn`
    /// glyph each char finds (its other case when the `.ffn` lacks it, as [`layout_open`] draws it).
    fn optical_height(&self, text: &str) -> Option<OpticalHeight> {
        let cp = open_font::codepage_for(text);
        let mut lower = false;
        for ch in text.chars() {
            let Some((g, c)) = ffn_letter(&self.font, ch, text, cp) else { continue };
            if g.ch <= 0x20 {
                continue;
            }
            match optical_height_of(c) {
                Some(OpticalHeight::Cap) => return Some(OpticalHeight::Cap),
                Some(OpticalHeight::X) => lower = true,
                None => {}
            }
        }
        lower.then_some(OpticalHeight::X)
    }

    /// ENHANCEMENT E53 (alignment): the pen top that puts a label of band `band` ([`Self::optical_band`], [`Self::row_band`])
    /// optically in the middle of the box rows `top .. top + h`, in the caller's units (`k` of them a texel), on the window's
    /// pixel grid; `None`: keep the original's pen `y`.
    ///
    /// The original's own placement is kept where it already reads centred: the `.ffn`'s band at the pen `y` off the box's
    /// middle by at most [`OPTICAL_TOLERANCE_PX`] window pixels or half a texel, whichever is more (the original's pens are
    /// whole texels: half a texel is the closest it can centre a band) — then the open font's band takes the `.ffn` band's
    /// middle (the same rows for a capital label: `None`). Anything further off is centred.
    pub fn optical_top(&self, band: OpticalBand, y: f32, (top, h): (f32, f32), k: f32) -> Option<f32> {
        let px = self.open_px()?;
        if h <= 0.0 || k <= 0.0 {
            return None;
        }
        let ppu = px / k;
        let mid = |(a, b): (f32, f32)| (a + b) * 0.5 * k;
        let centre = top + h * 0.5;
        let off = y + mid(band.orig) - centre;
        let target = if off.abs() <= (OPTICAL_TOLERANCE_PX / ppu).max(0.5 * k) + 1e-3 {
            // the original's centre kept: move only by the difference of the two fonts' bands, when it is a pixel's worth
            let d = mid(band.orig) - mid(band.open);
            if (d * ppu).abs() < 0.5 {
                return None;
            }
            y + d
        } else {
            centre - mid(band.open)
        };
        Some((target * ppu).round() / ppu)
    }

    /// The font's line height in texels.
    pub fn line_px(&self) -> f32 {
        self.font.line_height.max(1) as f32
    }

    /// Lay `text` out in font texels with the line's top-left at the origin; also returns the
    /// total advance, which is what a right- or centre-aligned draw subtracts.
    ///
    /// Placement is the original's (`FONT_buildmesh` 0x53DC53…0x53DCD4, CONFIRMED): the glyph quad
    /// sits at the pen plus the record's signed `(offset_x, offset_y)` and the pen then moves on by
    /// `advance`. Nothing is inferred from the glyph heights.
    pub fn place(&self, text: &str) -> (Vec<PlacedGlyph>, f32) {
        self.place_aligned(text, 1)
    }

    /// [`Self::place`] for a text drawn with the alignment `align` (0 left, 1 centred, 2 right). With E53's open font the
    /// line's first run of letters or figures starts at its pen in a left-aligned text and its last run ends at its slot's
    /// end in a right-aligned one, so a column of texts keeps one edge; elsewhere a run is centred in its slot. The `.ffn`
    /// layout (E53 off) does not depend on it.
    pub fn place_aligned(&self, text: &str, align: i64) -> (Vec<PlacedGlyph>, f32) {
        self.place_with(text, align, false)
    }

    /// [`Self::place_aligned`] for a line of wrapped text (a description, a briefing, a tooltip): with E53's open font a run
    /// of figures followed by more of the line (`640x480,`) is laid out like a word, at its own width with the usual word gap
    /// after it, and the rest of the line moves up behind it, instead of the run sitting in the `.ffn`'s wider slot. The
    /// `.ffn` layout (E53 off) is [`Self::place_aligned`]'s.
    pub fn place_wrapped(&self, text: &str, align: i64) -> (Vec<PlacedGlyph>, f32) {
        self.place_with(text, align, true)
    }

    fn place_with(&self, text: &str, align: i64, flow: bool) -> (Vec<PlacedGlyph>, f32) {
        let (glyphs, pen, _) = self.layout(text);
        // ENHANCEMENT E53 (open font): the same layout, the letters drawn with the open font
        match &self.open {
            Some(face) => (layout_open(&self.font, &self.atlas, face, text, align, flow), pen),
            None => (glyphs, pen),
        }
    }

    /// The `.ffn` glyph `g`'s quad with its pen at `(x, y)`.
    fn ffn_quad(&self, g: &nfs_formats::fnt::Glyph, x: f32, y: f32) -> PlacedGlyph {
        ffn_quad(&self.atlas, g, x, y)
    }

    /// The loop of 0x53DAB0 (CONFIRMED), in font texels from a pen at 0: returns the quads, the
    /// pen's end and the low pen mark.
    ///
    /// * Each char is read as its Windows-1252 byte (0x573AB0, [`Font::lookup`]); a NUL ends the
    ///   string (0x53DB47).
    /// * A byte ≤ 0x20 makes no quad (0x53DB2B…0x53DBC7): the space takes the glyph path only
    ///   while the text's background colour, property 9 (`+0x60`), has a non-zero alpha
    ///   (0x53DB36), and it is `0x00FFFFFF` from creation (0x53C7D1) — the setter 0x53E5C0 is
    ///   called with 9 only by the car-texture text 0x4449xx — so for the front end and the HUD
    ///   a space only moves the pen. Such a byte first pulls the low pen mark down to the pen
    ///   (0x53DB4D…0x53DB5D); then `'\n'` puts the pen back at the line's start and down by
    ///   [`Font::line_step`] (0x53DB60…0x53DB77); anything else (the tab too: the tab stops
    ///   `+0x40` stay null, 0x53C78D is 0x53EEA0's one caller) moves it by the space record's
    ///   `advance`, 0 without one (0x53DB09…0x53DB19, 0x53DBB8).
    /// * Any other byte is the glyph, else the glyph of its other case (0x53E270), else nothing:
    ///   no quad and **no advance** (0x53DBE9 / 0x53DBFD). A found glyph always makes a quad,
    ///   zero-sized or not (0x53DC53…0x53DCBC), then advances the pen (0x53DCD4). Kerning
    ///   (0x53DC28, property 7) is off: its table's installer 0x53EF20 has no caller.
    ///
    /// The low mark starts 1000 right of the pen (0x53DAD6).
    fn layout(&self, text: &str) -> (Vec<PlacedGlyph>, f32, f32) {
        let space = self.font.glyph_code(0x20).map_or(0.0, |g| g.advance as f32);
        let (mut x, mut y, mut mark) = (0.0f32, 0.0f32, 1000.0f32);
        let mut out = Vec::new();
        for ch in text.chars() {
            let code = nfs_formats::locale::to_cp1252(ch);
            match code {
                Some(0) => break,
                Some(c) if c <= 0x20 => {
                    mark = mark.min(x);
                    if c == b'\n' {
                        x = 0.0;
                        y += self.font.line_step as f32;
                    } else {
                        x += space;
                    }
                    continue;
                }
                _ => {}
            }
            // PORT-DEVIATION D26: a port string's «ё» in the slot of «е»
            let Some(g) = self.font.lookup(open_font::yo_slot(ch, text).unwrap_or(ch)) else { continue };
            out.push(self.ffn_quad(g, x, y));
            x += g.advance as f32;
        }
        (out, x, mark)
    }

    /// The string's measure as 0x536970 → 0x53ECE0 gives it: the box of its glyph quads, the
    /// width reaching to the pen's end when that is further right (0x53EDB3) and to the low pen
    /// mark when that is further left (0x53EDC8 — a leading space or line break), the height the
    /// quads' own span — not the font's line height. `(0, 0)` for a string with no glyph
    /// (0x53ED4C).
    pub fn measure(&self, text: &str) -> (f32, f32) {
        let (_, _, w, h) = self.measure_box(text);
        (w, h)
    }

    /// All four of 0x536970's outputs (0x53EE4B…0x53EE89): `(minX, minY, maxX − minX, maxY −
    /// minY)`, zeros for a string with no glyph.
    pub fn measure_box(&self, text: &str) -> (f32, f32, f32, f32) {
        let (glyphs, pen, mark) = self.layout(text);
        if glyphs.is_empty() {
            return (0.0, 0.0, 0.0, 0.0);
        }
        let min_x = glyphs.iter().map(|g| g.x).fold(f32::MAX, f32::min).min(mark);
        let max_x = glyphs.iter().map(|g| g.x + g.w).fold(f32::MIN, f32::max).max(pen);
        let min_y = glyphs.iter().map(|g| g.y).fold(f32::MAX, f32::min);
        let max_y = glyphs.iter().map(|g| g.y + g.h).fold(f32::MIN, f32::max);
        (min_x, min_y, max_x - min_x, max_y - min_y)
    }

    /// Sprites for `text` with its top-left at `pos` (screen units 0..1); `height` = line height in
    /// screen units. Used by the HUD, whose sprites are square in screen units.
    /// Lay a line out at `pos` in **screen** units with glyphs `height` tall (also in screen units,
    /// i.e. a fraction of the window's height).
    ///
    /// A glyph's advance is in the same units as its height, so turning it into a horizontal screen
    /// fraction divides by the window's aspect — `set_aspect` is what tells the font which window it
    /// is drawing into. Without it a wide window spreads a line out (the port used to carry a fixed
    /// 0.85 here, right only at 4:3). The front end's screens and the HUD do not come through this
    /// path: they place each glyph in the original's 640×480 space themselves.
    pub fn sprites(&self, text: &str, pos: [f32; 2], height: f32, color: [f32; 4]) -> Vec<Sprite> {
        let scale = height / self.line_px();
        let advance = scale / self.aspect;
        let (glyphs, _) = self.place(text);
        glyphs
            .iter()
            .map(|g| Sprite {
                texture: self.texture,
                pos: [pos[0] + g.x * advance, pos[1] + g.y * scale],
                size: [g.w * scale, g.h * scale],
                uv_min: g.uv_min,
                uv_max: g.uv_max,
                color,
                rotation: 0.0,
                pivot: [0.0, 0.0],
                tri: None, corner_colors: None,
                depth: None,
            })
            .collect()
    }
}

/// ENHANCEMENT E53 (alignment): how far from the box's middle (window pixels) the original's label may sit and still read
/// centred ([`BitmapFont::optical_top`]).
pub const OPTICAL_TOLERANCE_PX: f32 = 1.0;

/// The height a label reads at with E53's alignment ([`BitmapFont::optical_band`]).
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum OpticalHeight {
    /// baseline to the top of the capitals (`H`, `Н`)
    Cap,
    /// baseline to the top of the lower case (`x`, `о`)
    X,
}

/// A label's optical band ([`BitmapFont::optical_band`]): `(top, baseline)` in texels from the line's top, of the open font and of
/// the original's `.ffn`.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct OpticalBand {
    pub open: (f32, f32),
    pub orig: (f32, f32),
}

/// The height one letter makes a label read at: capitals, figures, the tall signs `! ? % & # @ $` and the lower-case letters
/// with an ascender (`b d f h k l t ß`, Cyrillic `б ф`) the cap height; other lower-case letters (`i j ё й` too: dots and
/// accents do not count) the x-height; other signs nothing.
fn optical_height_of(c: char) -> Option<OpticalHeight> {
    if c.is_uppercase() || c.is_ascii_digit() || "!?%&#@$".contains(c) || "bdfhklt\u{DF}\u{431}\u{444}".contains(c) {
        Some(OpticalHeight::Cap)
    } else if c.is_lowercase() {
        Some(OpticalHeight::X)
    } else {
        None
    }
}

/// ENHANCEMENT E53: the `.ffn` glyph `ch` of `text` (code page `cp`) is drawn with, and the letter its byte stands for (the
/// other case's, when the `.ffn` lacks this one); «ё» in the `.ffn` slot of «е», standing for «ё» (PORT-DEVIATION D26,
/// [`open_font::yo_slot`]). `None` when the `.ffn` has no glyph for it.
fn ffn_letter<'f>(font: &'f Font, ch: char, text: &str, cp: u16) -> Option<(&'f nfs_formats::fnt::Glyph, char)> {
    let yo = open_font::yo_slot(ch, text);
    let g = font.lookup(yo.unwrap_or(ch))?;
    let letter = if yo.is_some() { open_font::decode(ch as u8, 1251) } else { open_font::decode(g.ch as u8, cp) };
    Some((g, letter))
}

/// The `.ffn` glyph `g`'s quad with its pen at `(x, y)`, from its cell in `atlas`.
fn ffn_quad(atlas: &GlyphAtlas, g: &nfs_formats::fnt::Glyph, x: f32, y: f32) -> PlacedGlyph {
    let (aw, ah) = (atlas.width as f32, atlas.height as f32);
    // the glyph's texel rectangle (0x53DD20), in its own cell; a zero-sized glyph has none, and its quad covers nothing
    let (gx, gy) = atlas.cells.get(&g.ch).copied().unwrap_or((0, 0));
    PlacedGlyph {
        x: x + g.offset_x as f32,
        y: y + g.offset_y as f32,
        w: g.width as f32,
        h: g.height as f32,
        uv_min: [gx as f32 / aw, gy as f32 / ah],
        uv_max: [(gx + g.width as u16) as f32 / aw, (gy + g.height as u16) as f32 / ah],
    }
}

/// How far ENHANCEMENT E53 stretches or squeezes a word of the open font toward the `.ffn`'s width before it spreads the rest
/// over the gaps: ±10 %.
const OPEN_FIT: f32 = 0.10;

/// ENHANCEMENT E53 ([`open_font`]): `text`'s quads with the open font. The walk is [`BitmapFont::layout`]'s (the same chars make
/// a quad, at the same pens); only how each glyph sits in the `.ffn`'s space changes:
/// * a run of letters between spaces and figures is fitted into the `.ffn` pens' span from its first letter to its last one's
///   advance: the letters are first stretched or squeezed horizontally by up to [`OPEN_FIT`] toward that width; room left over
///   becomes even tracking (half of each letter's share before it, half after, so a word gap is never narrower than a letter
///   gap), an overlap is taken from the gaps between the letters only (a single letter is centred);
/// * a run of figures — digits, `: . , / % + -` beside a digit, or a word of no letters (`-----`) — is fitted the same way but
///   kept whole (the open font's own tabular digits, no gaps added) and centred in its `.ffn` span: `114`, `0%`, `02:36.25`
///   are never spread;
/// * a space keeps its `.ffn` advance (its pen is the `.ffn`'s, so every word starts where the original's does);
/// * on the `.ffn`'s baseline, each glyph's left edge on the window's pixel grid. A letter the open font lacks keeps its `.ffn`
///   quad;
/// * `flow` (a line of wrapped text, [`BitmapFont::place_wrapped`]): a run of figures with more of the line after it starts at
///   its pen and the room its `.ffn` slot leaves over is taken out of the line (everything after it moves up by it), so it
///   reads like a word with the usual gap after it; a centred or right-aligned line is then moved back by half or all of
///   what was taken out.
fn layout_open(font: &Font, atlas: &GlyphAtlas, face: &open_font::OpenFace, text: &str, align: i64, flow: bool) -> Vec<PlacedGlyph> {
    #[derive(Clone, Copy, PartialEq)]
    enum Kind {
        Space,
        Figure,
        Letter,
    }
    #[derive(Clone, Copy)]
    enum Quad<'a> {
        None,
        Open(&'a open_font::OpenGlyph),
        Ffn(&'a nfs_formats::fnt::Glyph),
    }
    #[derive(Clone, Copy)]
    struct El<'a> {
        ch: char,
        pen: f32,
        ffn_adv: f32,
        open_adv: f32,
        kind: Kind,
        quad: Quad<'a>,
    }
    let cp = open_font::codepage_for(text);
    let s = face.px;
    let snap = |v: f32| (v * s).round() / s;
    let (aw, ah) = (atlas.width as f32, atlas.height as f32);
    let space = font.glyph_code(0x20).map_or(0.0, |g| g.advance as f32);
    let mut out = Vec::new();
    // one glyph at pen `pen`, its open outline scaled `k` horizontally
    // `carry`: the pixel error of the run's previous letter (snapped - exact), taken into this one's rounding, so two neighbours
    // are off by the same amount and the gap between them keeps the font's own up to one rounding, not two (a letter pair
    // rounded alone each way read «Ro boto»); capped at one pixel so a long run does not drift off its slot
    let emit = |e: &El, pen: f32, k: f32, y: f32, carry: &mut f32, out: &mut Vec<PlacedGlyph>| match e.quad {
        Quad::Open(g) if g.w > 0 => out.push(PlacedGlyph {
            x: {
                let exact = (pen + g.left * k / s) * s;
                let at = (exact + *carry).round();
                *carry = (at - exact).clamp(-1.0, 1.0);
                at / s
            },
            y: y + snap(face.baseline + g.top / s),
            w: g.w as f32 * k / s,
            h: g.h as f32 / s,
            uv_min: [g.cell.0 as f32 / aw, g.cell.1 as f32 / ah],
            uv_max: [(g.cell.0 + g.w) as f32 / aw, (g.cell.1 + g.h) as f32 / ah],
        }),
        Quad::Ffn(g) => out.push(ffn_quad(atlas, g, snap(pen), y)),
        _ => {}
    };
    let flush = |line: &mut Vec<El>, y: f32, out: &mut Vec<PlacedGlyph>| {
        // the figures: digits; every char of a word without letters; `: . , / % + -` beside a digit
        let n = line.len();
        let word_has_letter = |i: usize| {
            let (mut a, mut b) = (i, i);
            while a > 0 && line[a - 1].kind != Kind::Space {
                a -= 1;
            }
            while b + 1 < n && line[b + 1].kind != Kind::Space {
                b += 1;
            }
            line[a..=b].iter().any(|e| e.ch.is_alphabetic())
        };
        let figure: Vec<bool> = (0..n)
            .map(|i| {
                let e = &line[i];
                let digit = |j: Option<usize>| j.and_then(|j| line.get(j)).is_some_and(|e| e.ch.is_ascii_digit());
                e.kind == Kind::Letter
                    && (e.ch.is_ascii_digit()
                        || !word_has_letter(i)
                        || (":.,/%+-".contains(e.ch) && (digit(i.checked_sub(1)) || digit(Some(i + 1))))
                        || (e.ch == 'x' && digit(i.checked_sub(1)) && digit(Some(i + 1))))
            })
            .collect();
        for (e, f) in line.iter_mut().zip(&figure) {
            if *f {
                e.kind = Kind::Figure;
            }
        }
        // the line's first and last runs, which a left / right alignment anchors
        let first_run = line.iter().position(|e| e.kind != Kind::Space);
        let last_run = line.iter().rposition(|e| e.kind != Kind::Space);
        // `flow`: what the figure runs so far gave back (<= 0), added to every later pen; the line's first quad
        let (mut shift, start) = (0.0f32, out.len());
        let mut i = 0;
        while i < n {
            match line[i].kind {
                Kind::Space => i += 1,
                kind => {
                    let mut j = i;
                    while j + 1 < n && line[j + 1].kind == kind {
                        j += 1;
                    }
                    let run = &line[i..=j];
                    let span = run[run.len() - 1].pen + run[run.len() - 1].ffn_adv - run[0].pen;
                    let natural: f32 = run.iter().map(|e| e.open_adv).sum();
                    let k = if natural > 0.0 { (span / natural).clamp(1.0 - OPEN_FIT, 1.0 + OPEN_FIT) } else { 1.0 };
                    let rest = span - natural * k;
                    // figures (and a single letter): the run kept whole, centred. Letters with room to spare: the rest as even
                    // tracking, half of each letter's share before it and half after, so the gap to the next word (the `.ffn`
                    // space plus the shares either side) is never narrower than a gap between letters (the wide-tracked small
                    // fonts' «CLASSIC ERA», «total time», «to» would otherwise run together or split). Letters too wide even
                    // squeezed: the overlap taken from the gaps between them only, the run ending at its slot's end, so the word
                    // gap keeps at least the `.ffn` space.
                    let n_run = run.len() as f32;
                    // a left-aligned line's first run from its pen, the room after it; a right-aligned line's last run up
                    // to its slot's end, the room before it
                    let left = align == 0 && first_run == Some(i);
                    let right = align == 2 && last_run == Some(j) && !left;
                    let flowed = flow && kind == Kind::Figure && rest > 0.0 && last_run.is_some_and(|l| l > j);
                    let (mut pen, extra) = if flowed {
                        (run[0].pen, 0.0)
                    } else if rest >= 0.0 && left {
                        (run[0].pen, if kind == Kind::Figure || run.len() == 1 { 0.0 } else { rest / n_run })
                    } else if rest >= 0.0 && right {
                        if kind == Kind::Figure || run.len() == 1 { (run[0].pen + rest, 0.0) } else { (run[0].pen + rest / n_run, rest / n_run) }
                    } else if kind == Kind::Figure || run.len() == 1 {
                        (run[0].pen + rest * 0.5, 0.0)
                    } else if rest >= 0.0 {
                        (run[0].pen + rest / n_run * 0.5, rest / n_run)
                    } else {
                        (run[0].pen, rest / (n_run - 1.0))
                    };
                    pen += shift;
                    let mut carry = 0.0f32;
                    for e in run {
                        emit(e, pen, k, y, &mut carry, out);
                        pen += e.open_adv * k + extra;
                    }
                    if flowed {
                        shift -= rest;
                    }
                    i = j + 1;
                }
            }
        }
        // a centred / right-aligned flowed line back to the middle / end of its slot
        let back = snap(match align {
            1 => -shift * 0.5,
            2 => -shift,
            _ => 0.0,
        });
        if back != 0.0 {
            for g in &mut out[start..] {
                g.x += back;
            }
        }
        line.clear();
    };
    let mut line: Vec<El> = Vec::new();
    let (mut x, mut y) = (0.0f32, 0.0f32);
    for ch in text.chars() {
        match nfs_formats::locale::to_cp1252(ch) {
            Some(0) => break,
            Some(c) if c <= 0x20 => {
                if c == b'\n' {
                    flush(&mut line, y, &mut out);
                    x = 0.0;
                    y += font.line_step as f32;
                } else {
                    line.push(El { ch: ' ', pen: x, ffn_adv: space, open_adv: space, kind: Kind::Space, quad: Quad::None });
                    x += space;
                }
                continue;
            }
            _ => {}
        }
        let Some((g, letter)) = ffn_letter(font, ch, text, cp) else { continue };
        let (quad, open_adv) = match face.glyphs.get(&letter) {
            Some(og) => (Quad::Open(og), og.adv / s),
            None => (Quad::Ffn(g), g.advance as f32),
        };
        line.push(El { ch: letter, pen: x, ffn_adv: g.advance as f32, open_adv, kind: Kind::Letter, quad });
        x += g.advance as f32;
    }
    flush(&mut line, y, &mut out);
    out
}

/// One glyph box in font texels, relative to the text's top-left.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct PlacedGlyph {
    pub x: f32,
    pub y: f32,
    pub w: f32,
    pub h: f32,
    pub uv_min: [f32; 2],
    pub uv_max: [f32; 2],
}

#[cfg(test)]
mod tests {
    use super::*;
    use nfs_formats::fnt::Glyph;

    /// FONT-UNDERMARK: two glyphs stacked edge to edge in a 2x4 atlas, as the shipped atlases pack them — the re-laid atlas keeps
    /// each glyph's texels, repeats its own edge into the ring and holds nothing of the neighbour round it.
    #[test]
    fn the_glyph_atlas_rings_each_glyph_with_its_own_edge() {
        let g = |ch, y| Glyph { ch, width: 2, height: 2, x: 0, y, advance: 2, offset_x: 0, offset_y: 0 };
        // rows (4 bpp, high nibble first): 'A' = 1 2 / 3 4, 'B' right under it = 15 15 / 15 15
        let atlas = vec![0x12, 0x34, 0xFF, 0xFF];
        let font = Font { glyphs: vec![g(0x41, 0), g(0x42, 2), Glyph { width: 0, ..g(0x20, 0) }], atlas_width: 2, atlas_height: 4, atlas, line_height: 2, flags: 0, origin: [0, 0], line_step: 0 };
        let c = GlyphAtlas::build(&font);
        assert_eq!((c.width, c.height), (GlyphAtlas::WIDTH, 4));
        assert_eq!((c.cells[&0x41], c.cells[&0x42]), ((1, 1), (5, 1)));
        assert!(!c.cells.contains_key(&0x20)); // zero-sized: no cell
        let alpha = |x: usize, y: usize| c.rgba[(y * c.width as usize + x) * 4 + 3] / 17;
        // 'A''s 4x4 cell: its texels in the middle, each edge texel repeated outward; 'B' (15) nowhere in it
        let a: Vec<Vec<u8>> = (0..4).map(|y| (0..4).map(|x| alpha(x, y)).collect()).collect();
        assert_eq!(a, vec![vec![1, 1, 2, 2], vec![1, 1, 2, 2], vec![3, 3, 4, 4], vec![3, 3, 4, 4]]);
        assert!((0..4).all(|y| (4..8).all(|x| alpha(x, y) == 15)));
    }

    /// ENHANCEMENT E53-ROBOTO-GAP: two letters of a run are rounded to the pixel grid together (the rounding error of the one before
    /// is taken into the next), so the gap between them is the font's own up to one rounding. Rounded alone, a letter just under
    /// a half pixel and its neighbour just over it were a whole pixel further apart than the font has them: «Roboto» in the
    /// Russian help read «Ro boto». Latin or Cyrillic alike (the walk looks at positions, not letters).
    #[test]
    fn neighbouring_letters_are_rounded_together() {
        let g = |ch: u8| Glyph { ch: ch as u16, width: 2, height: 2, x: 0, y: 0, advance: 10, offset_x: 0, offset_y: 0 };
        let font = Font { glyphs: vec![g(b'a'), g(b'b'), g(b'o')], atlas_width: 2, atlas_height: 2, atlas: vec![0xFF, 0xFF], line_height: 2, flags: 0, origin: [0, 0], line_step: 0 };
        let atlas = GlyphAtlas::build(&font);
        // one window pixel a texel, every advance 10: the run keeps its pens (no stretch, no tracking); the outlines start
        // at 0.49 / 0.51 / 0.49 pixels from their pens
        let og = |left: f32| open_font::OpenGlyph { left, top: -4.0, w: 8, h: 4, adv: 10.0, coverage: vec![255; 32], cell: (0, 0) };
        let glyphs = [('a', og(0.49)), ('b', og(0.51)), ('o', og(0.49))].into_iter().collect();
        let face = open_font::OpenFace { px: 1.0, baseline: 2.0, cap_top: 0.0, x_top: Some(1.0), glyphs };
        let q = layout_open(&font, &atlas, &face, "abo", 1, false);
        let xs: Vec<f32> = q.iter().map(|p| p.x).collect();
        // exact 0.49, 10.51, 20.49: alone 0, 11, 20 (gaps 11 and 9, the font's 10.02 and 9.98); together 0, 10, 20
        assert_eq!(xs, vec![0.0, 10.0, 20.0]);
    }

    /// ENHANCEMENT E53: a run of letters fills the `.ffn` pens' span (stretched by at most 10 %, the rest spread), a space keeps
    /// the `.ffn` pen, figures stay together, centred in their span — and the measure is the `.ffn`'s.
    #[test]
    fn the_open_font_keeps_the_ffn_layout() {
        let g = |ch: u8, advance: i8| Glyph { ch: ch as u16, width: 2, height: 2, x: 0, y: 0, advance, offset_x: 0, offset_y: 0 };
        let font = Font {
            glyphs: vec![g(b' ', 3), g(b'%', 6), g(b'1', 6), g(b'4', 6), g(b'a', 6), g(b'b', 6)],
            atlas_width: 2,
            atlas_height: 2,
            atlas: vec![0xFF, 0xFF],
            line_height: 2,
            flags: 0,
            origin: [0, 0],
            line_step: 0,
        };
        let atlas = GlyphAtlas::build(&font);
        // 2 window pixels a texel; natural advances (pixels): a, b 10, '1' 6, '4' and '%' 10
        let og = |adv: f32| open_font::OpenGlyph { left: 0.0, top: -4.0, w: adv as u16, h: 4, adv, coverage: vec![255; adv as usize * 4], cell: (0, 0) };
        let glyphs = [('a', 10.0), ('b', 10.0), ('1', 6.0), ('4', 10.0), ('%', 10.0)].into_iter().map(|(c, a)| (c, og(a))).collect();
        let face = open_font::OpenFace { px: 2.0, baseline: 2.0, cap_top: 0.0, x_top: Some(1.0), glyphs };
        let q = layout_open(&font, &atlas, &face, "ab 14", 1, false);
        let xs: Vec<(f32, f32)> = q.iter().map(|p| (p.x, p.w)).collect();
        // "ab": span 12 texels, natural 10 → stretched 1.1 (11), the last texel as tracking, half a share each side of each
        // letter: a at 0.25, b at 6.25 (on the pixel grid 0.5 / 6.5)
        // "14" from pen 15: span 12, natural 8 → stretched 1.1 (8.8), kept whole and centred (pen 16.6, on the grid 16.5 / 20)
        assert_eq!(xs.len(), 4);
        assert_eq!(&xs[..2], &[(0.5, 5.5), (6.5, 5.5)]);
        assert_eq!((xs[2].0, xs[3].0), (16.5, 20.0));
        assert!((xs[2].1 - 3.3).abs() < 1e-5 && (xs[3].1 - 5.5).abs() < 1e-5);
        // "ab ab": the gap between the words (end of b → start of the next a) is wider than the gap between a and b
        let q = layout_open(&font, &atlas, &face, "ab ab", 1, false);
        let (letter_gap, word_gap) = (q[1].x - (q[0].x + q[0].w), q[2].x - (q[1].x + q[1].w));
        assert!(word_gap >= letter_gap + 3.0, "{letter_gap} {word_gap}");
        // "4%": the percent sign beside a digit is a figure too: the pair kept together (no gap), centred
        let q = layout_open(&font, &atlas, &face, "4%", 1, false);
        assert_eq!(q.iter().map(|p| p.x).collect::<Vec<_>>(), vec![0.5, 6.0]);
        // a single letter is centred in its advance (0.25, on the pixel grid 0.5), stretched toward it by at most 10 %
        let q = layout_open(&font, &atlas, &face, "a", 1, false);
        assert_eq!((q[0].x, q[0].w), (0.5, 5.5));
        // left-aligned: the first run from its pen ("ab": 0, then b after a and its share), the room after it; right-aligned:
        // the last run ("14") ending at its slot's end (pen 15 + span 12 = 27, the 8.8 wide run from 18.2, on the grid 18 / 21.5)
        let q = layout_open(&font, &atlas, &face, "ab 14", 0, false);
        assert_eq!((q[0].x, q[1].x), (0.0, 6.0));
        let q = layout_open(&font, &atlas, &face, "ab 14", 2, false);
        assert_eq!((q[2].x, q[3].x), (18.0, 21.5));
        // wrapped text: "14" (8.8 wide in its 12 slot) followed by a word gives its 3.2 of room back, "ab" moves up by it
        // (a at pen 15 + 0.25 − 3.2 = 12.05, on the grid 12); the slot layout leaves "ab" at 15.5; centred, the line moves back
        // by half of it (1.6, on the grid 1.5)
        assert_eq!(layout_open(&font, &atlas, &face, "14 ab", 0, false)[2].x, 15.5);
        let q = layout_open(&font, &atlas, &face, "14 ab", 0, true);
        assert_eq!((q[0].x, q[2].x), (0.0, 12.0));
        let q = layout_open(&font, &atlas, &face, "14 ab", 1, true);
        assert_eq!((q[0].x, q[2].x), (1.5, 13.5));
        // a figure run ending the line keeps its slot
        assert_eq!(layout_open(&font, &atlas, &face, "ab 14", 2, true)[2].x, 18.0);
        // E53's optical height: lower case without ascenders reads at the x-height whatever its tails, dots and accents; a
        // capital, a figure or an ascender at the cap height; signs alone at none
        let oh = |t: &str| {
            let hs: Vec<_> = t.chars().filter_map(optical_height_of).collect();
            if hs.contains(&OpticalHeight::Cap) { Some(OpticalHeight::Cap) } else { hs.first().copied() }
        };
        for t in ["опции", "войти", "все стереть", "регистрация", "по умолчанию", "ёжик", "mini", "gray"] {
            assert_eq!(oh(t), Some(OpticalHeight::X), "{t}");
        }
        for t in ["Опции", "100 %", "options", "back", "ребус", "фара", "OK"] {
            assert_eq!(oh(t), Some(OpticalHeight::Cap), "{t}");
        }
        assert_eq!(oh("- ..."), None);
    }
}
