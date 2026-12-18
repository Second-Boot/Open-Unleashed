//! **PLATFORM GLUE**: the setup screen's text and emblem. The project's fonts (`assets/setup/`, SIL OFL 1.1): Archivo for Latin
//! (regular, 800 italic, 900 italic), Montserrat (regular, 900 italic) for the Cyrillic that Archivo lacks, IBM Plex Mono (regular,
//! medium) for labels and data; all cut down to Latin + Cyrillic. `fontdue` rasterises them into one RGBA glyph atlas, which also
//! holds the emblem (a PNG made by `packaging/brand/render_icons.py`); measuring and wrapping for the layout. No game data is
//! needed (there is none yet when this runs).

use std::collections::HashMap;

const ARCHIVO: &[u8] = include_bytes!("../../assets/setup/Archivo-Regular.subset.ttf");
const ARCHIVO_XB: &[u8] = include_bytes!("../../assets/setup/Archivo-ExtraBoldItalic.subset.ttf");
const ARCHIVO_BLACK: &[u8] = include_bytes!("../../assets/setup/Archivo-BlackItalic.subset.ttf");
const MONTSERRAT: &[u8] = include_bytes!("../../assets/setup/Montserrat-Regular.subset.ttf");
const MONTSERRAT_BLACK: &[u8] = include_bytes!("../../assets/setup/Montserrat-BlackItalic.subset.ttf");
const PLEX: &[u8] = include_bytes!("../../assets/setup/PlexMono-Regular.subset.ttf");
const PLEX_MEDIUM: &[u8] = include_bytes!("../../assets/setup/PlexMono-Medium.subset.ttf");
const EMBLEM_PNG: &[u8] = include_bytes!("../../assets/setup/emblem.png");

pub(crate) const ATLAS: u32 = 2048;
/// The emblem's side in the atlas; it sits in the atlas's bottom-left corner, below the glyphs' area.
pub(crate) const EMBLEM: u32 = 192;
const GLYPH_ROWS: u32 = ATLAS - EMBLEM - 1;

/// The text styles of the identity page (`branding.html`).
#[derive(Clone, Copy, PartialEq, Eq, Hash, Debug)]
pub(crate) enum Face {
    /// Archivo regular: running text
    Body,
    /// Archivo 900 italic (headings; the caller upper-cases)
    Head,
    /// the same two for a run that contains Cyrillic: Montserrat throughout, Latin words included, so one paragraph has one weight
    BodyRu,
    HeadRu,
    /// Archivo 800 italic: the wordmark
    Wordmark,
    /// IBM Plex Mono regular: data (addresses, sizes)
    Mono,
    /// IBM Plex Mono medium, wide tracking: labels, buttons, kickers (the caller upper-cases)
    Label,
}

impl Face {
    /// The face to draw `s` in: a run with Cyrillic in it is set in Montserrat as a whole (Archivo has no Cyrillic, and a Latin word
    /// in Archivo next to Cyrillic in Montserrat looks heavier).
    pub fn for_text(self, s: &str) -> Face {
        let cyr = s.chars().any(|c| ('\u{400}'..='\u{4FF}').contains(&c));
        match (self, cyr) {
            (Face::Body, true) => Face::BodyRu,
            (Face::Head, true) => Face::HeadRu,
            (f, _) => f,
        }
    }

    /// Letter spacing in em (the page's `letter-spacing`).
    fn tracking(self) -> f32 {
        match self {
            Face::Body | Face::BodyRu => 0.0,
            Face::Head | Face::HeadRu => -0.01,
            Face::Wordmark => 0.01,
            Face::Mono => 0.0,
            Face::Label => 0.1,
        }
    }
}

#[derive(Clone, Copy)]
pub(crate) struct Glyph {
    /// atlas texel box
    pub x: u32,
    pub y: u32,
    pub w: u32,
    pub h: u32,
    /// pen-relative offset of the box's left edge, and of its bottom edge above the baseline
    pub xmin: f32,
    pub ymin: f32,
    /// the pen's step, letter spacing included
    pub advance: f32,
}

pub(crate) struct Fonts {
    archivo: fontdue::Font,
    archivo_xb: fontdue::Font,
    archivo_black: fontdue::Font,
    montserrat: fontdue::Font,
    montserrat_black: fontdue::Font,
    plex: fontdue::Font,
    plex_medium: fontdue::Font,
    glyphs: HashMap<(char, u16, Face), Glyph>,
    /// RGBA8: white with the coverage in alpha for glyphs and the solid block, the emblem's own colours
    pub pixels: Vec<u8>,
    cx: u32,
    cy: u32,
    row: u32,
    /// the atlas changed since the last upload
    pub dirty: bool,
}

impl Fonts {
    pub fn new() -> Self {
        let load = |b: &[u8]| fontdue::Font::from_bytes(b, fontdue::FontSettings::default()).expect("the embedded font parses");
        let mut f = Self {
            archivo: load(ARCHIVO),
            archivo_xb: load(ARCHIVO_XB),
            archivo_black: load(ARCHIVO_BLACK),
            montserrat: load(MONTSERRAT),
            montserrat_black: load(MONTSERRAT_BLACK),
            plex: load(PLEX),
            plex_medium: load(PLEX_MEDIUM),
            glyphs: HashMap::new(),
            pixels: vec![0; (ATLAS * ATLAS * 4) as usize],
            cx: 4,
            cy: 0,
            row: 0,
            dirty: true,
        };
        // a solid block at the corner: the quads of plain rectangles sample it
        for y in 0..2 {
            for x in 0..2 {
                f.put(x, y, [255; 4]);
            }
        }
        // the emblem in the bottom-left corner
        let img = image::load_from_memory(EMBLEM_PNG).expect("the embedded emblem decodes").to_rgba8();
        assert_eq!((img.width(), img.height()), (EMBLEM, EMBLEM));
        for (x, y, p) in img.enumerate_pixels() {
            f.put(x, ATLAS - EMBLEM + y, p.0);
        }
        f
    }

    fn put(&mut self, x: u32, y: u32, p: [u8; 4]) {
        let i = ((y * ATLAS + x) * 4) as usize;
        self.pixels[i..i + 4].copy_from_slice(&p);
    }

    /// The pixel at atlas texel `(x, y)`.
    #[cfg(test)]
    pub fn texel(&self, x: u32, y: u32) -> [u8; 4] {
        let i = ((y * ATLAS + x) * 4) as usize;
        [self.pixels[i], self.pixels[i + 1], self.pixels[i + 2], self.pixels[i + 3]]
    }

    /// The uv of the solid block's centre.
    pub fn solid_uv() -> [f32; 2] {
        [1.0 / ATLAS as f32, 1.0 / ATLAS as f32]
    }

    /// The emblem's uv box `(u0, v0, u1, v1)`.
    pub fn emblem_uv() -> (f32, f32, f32, f32) {
        let a = ATLAS as f32;
        (0.0, (ATLAS - EMBLEM) as f32 / a, EMBLEM as f32 / a, 1.0)
    }

    /// The font of `face` and its Cyrillic fallback (Archivo has no Cyrillic: Montserrat stands in, glyph by glyph).
    fn fonts(&self, face: Face) -> (&fontdue::Font, Option<&fontdue::Font>) {
        match face {
            Face::Body => (&self.archivo, Some(&self.montserrat)),
            Face::Head => (&self.archivo_black, Some(&self.montserrat_black)),
            Face::BodyRu => (&self.montserrat, Some(&self.archivo)),
            Face::HeadRu => (&self.montserrat_black, Some(&self.archivo_black)),
            Face::Wordmark => (&self.archivo_xb, Some(&self.montserrat_black)),
            Face::Mono => (&self.plex, None),
            Face::Label => (&self.plex_medium, None),
        }
    }

    fn font_for(&self, face: Face, c: char) -> &fontdue::Font {
        let (main, fallback) = self.fonts(face);
        match fallback {
            Some(fb) if main.lookup_glyph_index(c) == 0 => fb,
            _ => main,
        }
    }

    fn reset(&mut self) {
        self.glyphs.clear();
        // everything above the emblem, except the solid block
        for y in 0..GLYPH_ROWS {
            for x in 0..ATLAS {
                if y < 2 && x < 2 {
                    continue;
                }
                self.put(x, y, [0; 4]);
            }
        }
        (self.cx, self.cy, self.row) = (4, 0, 0);
    }

    /// The glyph of `c` at `px` pixels (rasterised on first use; a full atlas is cleared and refilled by the frame's own glyphs).
    pub fn glyph(&mut self, c: char, px: u16, face: Face) -> Glyph {
        if let Some(g) = self.glyphs.get(&(c, px, face)) {
            return *g;
        }
        let (m, bitmap) = self.font_for(face, c).rasterize(c, px as f32);
        let (w, h) = (m.width as u32, m.height as u32);
        if self.cx + w + 1 > ATLAS {
            self.cx = 0;
            self.cy += self.row + 1;
            self.row = 0;
        }
        if self.cy + h + 1 > GLYPH_ROWS {
            self.reset();
        }
        let (x, y) = (self.cx, self.cy);
        for r in 0..h {
            for q in 0..w {
                self.put(x + q, y + r, [255, 255, 255, bitmap[(r * w + q) as usize]]);
            }
        }
        self.cx += w + 1;
        self.row = self.row.max(h);
        self.dirty = true;
        let g = Glyph { x, y, w, h, xmin: m.xmin as f32, ymin: m.ymin as f32, advance: m.advance_width + face.tracking() * px as f32 };
        self.glyphs.insert((c, px, face), g);
        g
    }

    pub fn advance(&self, c: char, px: u16, face: Face) -> f32 {
        self.font_for(face, c).metrics(c, px as f32).advance_width + face.tracking() * px as f32
    }

    /// The width of one line of `text`.
    pub fn width(&self, text: &str, px: u16, face: Face) -> f32 {
        text.chars().map(|c| self.advance(c, px, face)).sum()
    }

    /// Distance from the line's top to its baseline, and the line's height (the larger of the font's and its fallback's).
    pub fn line(&self, px: u16, face: Face) -> (f32, f32) {
        let (main, fallback) = self.fonts(face);
        let one = |f: &fontdue::Font| match f.horizontal_line_metrics(px as f32) {
            Some(m) => (m.ascent, m.new_line_size),
            None => (px as f32 * 0.9, px as f32 * 1.3),
        };
        let a = one(main);
        match fallback {
            Some(fb) => {
                let b = one(fb);
                (a.0.max(b.0), a.1.max(b.1))
            }
            None => a,
        }
    }

    /// `text` broken into lines of at most `max_w` pixels (at spaces; a word longer than a line is cut). `\n` breaks too.
    pub fn wrap(&self, text: &str, px: u16, face: Face, max_w: f32) -> Vec<String> {
        let mut out = Vec::new();
        for para in text.split('\n') {
            let mut line = String::new();
            for word in para.split(' ') {
                let trial = if line.is_empty() { word.to_string() } else { format!("{line} {word}") };
                if self.width(&trial, px, face) <= max_w || line.is_empty() && word.is_empty() {
                    line = trial;
                    continue;
                }
                if !line.is_empty() {
                    out.push(std::mem::take(&mut line));
                }
                // a word that alone is too wide (a path, an address): cut by characters
                let mut piece = String::new();
                for c in word.chars() {
                    if self.width(&format!("{piece}{c}"), px, face) > max_w && !piece.is_empty() {
                        out.push(std::mem::take(&mut piece));
                    }
                    piece.push(c);
                }
                line = piece;
            }
            out.push(line);
        }
        out
    }

    /// `text` cut with an ellipsis in the middle to fit `max_w` (file names, paths).
    pub fn fit_middle(&self, text: &str, px: u16, face: Face, max_w: f32) -> String {
        if self.width(text, px, face) <= max_w {
            return text.to_string();
        }
        let chars: Vec<char> = text.chars().collect();
        let (mut head, mut tail) = (chars.len() / 2, chars.len() / 2);
        while head + tail > 0 {
            let s: String = chars[..head].iter().chain(['\u{2026}'].iter()).chain(chars[chars.len() - tail..].iter()).collect();
            if self.width(&s, px, face) <= max_w {
                return s;
            }
            if head >= tail { head -= 1 } else { tail -= 1 }
        }
        "\u{2026}".into()
    }
}
