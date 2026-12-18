//! **PLATFORM GLUE**: draws the setup screen in the project's identity (`branding.html`): dark brown ground and panels, bone text,
//! red accents, the emblem and wordmark in the header, the skewed tick scale as a separator, Plex Mono labels. Large text
//! (readable from a sofa), laid out from the window's size for a phone, a TV and a desktop window alike. Fills `Model::buttons`
//! with the rectangles the input hit-tests.
//!
//! Motion (`anim.rs`): a screen's elements enter one after another and the old screen fades out under them; the focus ring glides
//! between buttons; a press dims its button; waiting shows shimmering skeletons of the exact size of what will replace them and the
//! tick scale running; the progress fill and the numbers are smoothed. **Nothing jumps**: every element has a fixed rectangle in its
//! screen (a slot that is a placeholder, then content), a slot whose size follows data (the addresses, a banner) eases its height and
//! the elements below it are anchored to the window's bottom or to nothing that moves, numbers are set in the mono face in columns of
//! fixed width, and text of changing length is cross-faded in place, never re-centred.

use super::anim::{Anim, DONE_HOLD, DONE_SWEEP, ENTER, ease_in_out, ease_out};
use super::font::{Face, Fonts};
use super::gpu::Vertex;
use super::model::{Btn, Lang, Model, RxPhase, Screen, size, tr};
use nfs_transfer::Phase;

type Rgba = [f32; 4];

fn hex(c: u32) -> Rgba {
    [((c >> 16) & 255) as f32 / 255.0, ((c >> 8) & 255) as f32 / 255.0, (c & 255) as f32 / 255.0, 1.0]
}

fn alpha(c: Rgba, a: f32) -> Rgba {
    [c[0], c[1], c[2], a]
}

fn mix(a: Rgba, b: Rgba, k: f32) -> Rgba {
    let k = k.clamp(0.0, 1.0);
    [a[0] + (b[0] - a[0]) * k, a[1] + (b[1] - a[1]) * k, a[2] + (b[2] - a[2]) * k, a[3] + (b[3] - a[3]) * k]
}

// the palette of the identity page
const BG: u32 = 0x141009;
const PANEL: u32 = 0x1a1510;
const INK: u32 = 0x0b0906;
const BONE: u32 = 0xede3cc;
const RED: u32 = 0xe23b2b;
const RED_DOWN: u32 = 0xc92e20;
const GOLD: u32 = 0xc79a3b;
const WHITE: u32 = 0xffffff;

pub(crate) const CLEAR: [f32; 4] = [0x14 as f32 / 255.0, 0x10 as f32 / 255.0, 0x09 as f32 / 255.0, 1.0];

fn bone72() -> Rgba {
    alpha(hex(BONE), 0.72)
}
fn bone50() -> Rgba {
    alpha(hex(BONE), 0.5)
}
fn line() -> Rgba {
    alpha(hex(BONE), 0.14)
}

/// Heading / label text is set in capitals.
fn up(s: &str) -> String {
    s.to_uppercase()
}

/// A text run that was drawn: what the layout tests look at.
#[derive(Clone, Debug)]
#[cfg_attr(not(test), allow(dead_code))]
pub(crate) struct Run {
    pub tag: &'static str,
    pub text: String,
    pub x: f32,
    pub y: f32,
}

/// One built frame.
#[cfg_attr(not(test), allow(dead_code))]
pub(crate) struct Frame {
    pub verts: Vec<Vertex>,
    /// every text run of the body (before the enter offsets)
    pub runs: Vec<Run>,
    /// every panel of the body (before the enter offsets)
    pub rects: Vec<[f32; 4]>,
}

#[derive(Clone, Copy)]
enum ScaleMode {
    /// the identity's scale: the last 17 % red
    Plain,
    /// ticks up to this share (0 .. 1) red
    Fill(f32),
    /// a red highlight running along (phase 0 .. 1)
    Sweep(f32),
}

/// How the emblem's speed lines move.
#[derive(Clone, Copy, PartialEq)]
enum Live {
    Off,
    On,
    Streak,
}

struct Canvas<'a> {
    fonts: &'a mut Fonts,
    a: &'a mut Anim,
    v: Vec<Vertex>,
    u: f32,
    runs: Vec<Run>,
    rects: Vec<[f32; 4]>,
    tag: &'static str,
}

impl Canvas<'_> {
    fn rect(&mut self, x: f32, y: f32, w: f32, h: f32, c: Rgba) {
        let uv = Fonts::solid_uv();
        let q = |px: f32, py: f32| Vertex { pos: [px, py], uv, color: c };
        let (a, b, cc, d) = (q(x, y), q(x + w, y), q(x + w, y + h), q(x, y + h));
        self.v.extend([a, b, cc, a, cc, d]);
    }

    /// A rectangle whose colour goes from `c0` at its left edge to `c1` at its right.
    fn hgrad(&mut self, x0: f32, x1: f32, y: f32, h: f32, c0: Rgba, c1: Rgba) {
        let uv = Fonts::solid_uv();
        let q = |px: f32, py: f32, c: Rgba| Vertex { pos: [px, py], uv, color: c };
        let (a, b, cc, d) = (q(x0, y, c0), q(x1, y, c1), q(x1, y + h, c1), q(x0, y + h, c0));
        self.v.extend([a, b, cc, a, cc, d]);
    }

    /// A quadrilateral of points (a, b, c, d) in order.
    fn quad(&mut self, p: [[f32; 2]; 4], c: Rgba) {
        let uv = Fonts::solid_uv();
        let q = |p: [f32; 2]| Vertex { pos: p, uv, color: c };
        let (a, b, cc, d) = (q(p[0]), q(p[1]), q(p[2]), q(p[3]));
        self.v.extend([a, b, cc, a, cc, d]);
    }

    /// A parallelogram leaning like the identity's `skewX(-22deg)`: its top shifted right, its bottom left, by `0.2 h` each
    /// (the box `x..x+w` is the middle of its height).
    fn slant(&mut self, x: f32, y: f32, w: f32, h: f32, c: Rgba) {
        let s = 0.2 * h;
        self.quad([[x + s, y], [x + w + s, y], [x + w - s, y + h], [x - s, y + h]], c);
    }

    fn frame(&mut self, x: f32, y: f32, w: f32, h: f32, t: f32, c: Rgba) {
        self.rect(x, y, w, t, c);
        self.rect(x, y + h - t, w, t, c);
        self.rect(x, y + t, t, h - 2.0 * t, c);
        self.rect(x + w - t, y + t, t, h - 2.0 * t, c);
    }

    /// Everything drawn by `f` gets its alpha multiplied and is moved down by `dy`.
    fn group(&mut self, alpha: f32, dy: f32, f: impl FnOnce(&mut Self)) {
        let s = self.v.len();
        f(self);
        if alpha < 0.999 || dy != 0.0 {
            for q in &mut self.v[s..] {
                q.color[3] *= alpha;
                q.pos[1] += dy;
            }
        }
    }

    /// The element number `idx` of the screen entering: it fades in and rises into its place after the ones before it.
    fn entering(&mut self, idx: usize, f: impl FnOnce(&mut Self)) {
        let a = self.a.enter(idx);
        let dy = (1.0 - a) * 16.0 * self.u;
        if a > 0.003 {
            self.group(a, dy, f);
        }
    }

    /// A panel: the page's `--bg2` with its hairline.
    fn panel(&mut self, x: f32, y: f32, w: f32, h: f32) {
        self.rects.push([x, y, w, h]);
        self.rect(x, y, w, h, hex(PANEL));
        self.frame(x, y, w, h, (1.5 * self.u).max(1.0), line());
    }

    fn tag(&mut self, t: &'static str) {
        self.tag = t;
    }

    /// The emblem, `size` pixels square, with its speed lines drawn live.
    fn emblem(&mut self, x: f32, y: f32, size: f32, live: Live) {
        let (u0, v0, u1, v1) = Fonts::emblem_uv();
        let white = [1.0; 4];
        let q = |p: [f32; 2], uv: [f32; 2]| Vertex { pos: p, uv, color: white };
        let (a, b, c, d) = (q([x, y], [u0, v0]), q([x + size, y], [u1, v0]), q([x + size, y + size], [u1, v1]), q([x, y + size], [u0, v1]));
        self.v.extend([a, b, c, a, c, d]);
        // the three lines left of the car (`.emblem-live .sl`: slide 4 px left while fading to .45, 1.7 s, 0.28 s apart)
        const LINES: [[[f32; 2]; 4]; 3] = [
            [[63.0, 100.0], [38.0, 100.0], [42.0, 107.0], [63.0, 107.0]],
            [[52.0, 115.0], [38.0, 115.0], [42.0, 122.0], [52.0, 122.0]],
            [[46.0, 129.0], [36.0, 129.0], [40.0, 136.0], [46.0, 136.0]],
        ];
        let k = size / 250.0;
        for (i, l) in LINES.iter().enumerate() {
            let (dx, al) = match live {
                Live::Off => (0.0, 1.0),
                Live::On => {
                    let ph = self.a.cycle(1.7);
                    let p = (ph - i as f32 * 0.28 / 1.7).rem_euclid(1.0);
                    let tri = 1.0 - (2.0 * p - 1.0).abs();
                    (-4.0 * ease_in_out(tri), 1.0 - 0.55 * ease_in_out(tri))
                }
                Live::Streak => {
                    let ph = self.a.cycle(0.42);
                    let p = (ph - i as f32 * 0.12).rem_euclid(1.0);
                    (-16.0 * p, 1.0 - 0.8 * p)
                }
            };
            let pts = [0, 1, 2, 3].map(|j| [x + (l[j][0] + dx) * k, y + l[j][1] * k]);
            self.quad(pts, alpha(hex(RED), al));
        }
    }

    /// The identity's scale: end bars and thin skewed ticks.
    fn scale(&mut self, x: f32, y: f32, w: f32, h: f32, mode: ScaleMode, pitch: f32) {
        let u = self.u;
        let bar = (2.0 * u).max(1.5);
        let tick = (2.0 * u).max(1.5);
        let inner = w - 2.0 * h * 0.2 - 2.0 * bar;
        let n = ((inner / pitch) as usize).max(1);
        let red_from = n - (n as f32 * 0.17) as usize;
        self.slant(x + 0.2 * h + bar / 2.0, y, bar, h, bone50());
        self.slant(x + w - 0.2 * h - bar / 2.0, y, bar, h, bone50());
        for i in 0..n {
            let p = (i as f32 + 0.5) / n as f32;
            let base = alpha(hex(BONE), 0.45);
            let c = match mode {
                ScaleMode::Plain => {
                    if i >= red_from {
                        hex(RED)
                    } else {
                        base
                    }
                }
                ScaleMode::Fill(f) => {
                    if p <= f {
                        hex(RED)
                    } else {
                        base
                    }
                }
                ScaleMode::Sweep(ph) => {
                    let centre = -0.15 + 1.3 * ph;
                    let k = (1.0 - (p - centre).abs() / 0.16).clamp(0.0, 1.0);
                    mix(alpha(hex(BONE), 0.28), hex(RED), k)
                }
            };
            self.slant(x + 0.2 * h + bar + pitch * (i as f32 + 0.5) + (inner - n as f32 * pitch) / 2.0, y, tick, h, c);
        }
    }

    fn px(&self, size: f32) -> u16 {
        (size * self.u).round().clamp(8.0, 400.0) as u16
    }

    /// One line, its top at `y`; returns the line's height.
    fn text(&mut self, x: f32, y: f32, size: f32, face: Face, c: Rgba, s: &str) -> f32 {
        let face = face.for_text(s);
        let px = self.px(size);
        let (asc, lh) = self.fonts.line(px, face);
        let base = (y + asc).round();
        self.runs.push(Run { tag: std::mem::take(&mut self.tag), text: s.to_string(), x, y });
        let mut pen = x;
        for ch in s.chars() {
            let g = self.fonts.glyph(ch, px, face);
            if g.w > 0 && g.h > 0 {
                let (gx, gy) = ((pen + g.xmin).round(), (base - g.ymin - g.h as f32).round());
                let a = super::font::ATLAS as f32;
                let (u0, v0, u1, v1) = (g.x as f32 / a, g.y as f32 / a, (g.x + g.w) as f32 / a, (g.y + g.h) as f32 / a);
                let q = |p: [f32; 2], uv: [f32; 2]| Vertex { pos: p, uv, color: c };
                let (w, h) = (g.w as f32, g.h as f32);
                let (t0, t1, t2, t3) = (q([gx, gy], [u0, v0]), q([gx + w, gy], [u1, v0]), q([gx + w, gy + h], [u1, v1]), q([gx, gy + h], [u0, v1]));
                self.v.extend([t0, t1, t2, t0, t2, t3]);
            }
            pen += g.advance;
        }
        lh
    }

    fn width(&self, size: f32, face: Face, s: &str) -> f32 {
        self.fonts.width(s, self.px(size), face.for_text(s))
    }

    fn lh(&self, size: f32, face: Face) -> f32 {
        self.fonts.line(self.px(size), face).1
    }

    /// The width of one character of the mono face at `size`.
    fn mono_adv(&self, size: f32) -> f32 {
        self.fonts.advance('0', self.px(size), Face::Mono)
    }

    fn fit(&self, s: &str, size: f32, face: Face, w: f32) -> String {
        self.fonts.fit_middle(s, self.px(size), face.for_text(s), w)
    }

    /// Wrapped lines from `y`, only the lines that end above `bottom`; returns the height used.
    #[allow(clippy::too_many_arguments)]
    fn para_in(&mut self, x: f32, y: f32, w: f32, size: f32, face: Face, c: Rgba, s: &str, bottom: f32) -> f32 {
        let face = face.for_text(s);
        let px = self.px(size);
        let lines = self.fonts.wrap(s, px, face, w);
        let mut yy = y;
        for l in &lines {
            let lh = self.fonts.line(px, face).1;
            if yy + lh <= bottom + 0.5 {
                self.text(x, yy, size, face, c, l);
            }
            yy += lh * 1.08;
        }
        yy - y
    }

    fn para(&mut self, x: f32, y: f32, w: f32, size: f32, face: Face, c: Rgba, s: &str) -> f32 {
        self.para_in(x, y, w, size, face, c, s, f32::MAX)
    }

    fn para_height(&self, w: f32, size: f32, face: Face, s: &str) -> f32 {
        let face = face.for_text(s);
        let px = self.px(size);
        let (_, lh) = self.fonts.line(px, face);
        self.fonts.wrap(s, px, face, w).len() as f32 * lh * 1.08
    }

    /// A text that changes: the old one fades out as the new one fades in, both in the same place (left aligned, one line).
    #[allow(clippy::too_many_arguments)]
    fn swapped(&mut self, key: (&'static str, u8), x: f32, y: f32, size: f32, face: Face, c: Rgba, s: &str, max_w: f32) {
        let (prev, cur, v) = self.a.swap(key, s);
        if v < 0.999 && !prev.is_empty() {
            let p = self.fit(&prev, size, face, max_w);
            self.group(1.0 - v, 0.0, |c2| {
                c2.text(x, y, size, face, c, &p);
            });
        }
        let t = self.fit(&cur, size, face, max_w);
        self.group(v, 0.0, |c2| {
            c2.text(x, y, size, face, c, &t);
        });
    }

    /// A shimmering block standing where text of `size` and `w` pixels will be (its top at the line's top `y`).
    fn skeleton_text(&mut self, x: f32, y: f32, w: f32, size: f32, face: Face) {
        let px = self.px(size);
        let (asc, _) = self.fonts.line(px, face);
        let h = 0.72 * px as f32;
        self.skeleton(x, y + asc - h, w, h);
    }

    /// A shimmering block: a quiet bone tint with a soft highlight running across it.
    fn skeleton(&mut self, x: f32, y: f32, w: f32, h: f32) {
        self.rect(x, y, w, h, alpha(hex(BONE), 0.07));
        let ph = self.a.cycle(1.5);
        let bw = (w * 0.5).max(50.0 * self.u);
        let centre = x - bw / 2.0 + (w + bw) * ph;
        let peak = 0.17;
        let at = |px: f32| -> f32 { peak * (1.0 - ((px - centre).abs() / (bw / 2.0))).clamp(0.0, 1.0) };
        let cut = |a: f32, b: f32, this: &mut Self| {
            let (l, r) = (a.max(x), b.min(x + w));
            if r > l {
                this.hgrad(l, r, y, h, alpha(hex(BONE), at(l)), alpha(hex(BONE), at(r)));
            }
        };
        cut(centre - bw / 2.0, centre, self);
        cut(centre, centre + bw / 2.0, self);
    }

    /// A bar of the progress: determinate (`Some`) or running (`None`).
    fn bar(&mut self, x: f32, y: f32, w: f32, h: f32, det: f32, frac: f32) {
        let u = self.u;
        self.rect(x, y, w, h, hex(INK));
        self.frame(x, y, w, h, (1.5 * u).max(1.0), line());
        if det > 0.01 {
            self.group(det, 0.0, |c| {
                c.rect(x, y, w * frac.clamp(0.0, 1.0), h, hex(RED));
                for i in 1..20 {
                    let tx = x + w * i as f32 / 20.0;
                    let tall = if i % 5 == 0 { 1.0 } else { 0.35 };
                    c.rect(tx - 1.0, y + h * (1.0 - tall), (2.0 * u).max(1.5), h * tall, alpha(hex(BG), 0.55));
                }
            });
        }
        if det < 0.99 {
            let ph = self.a.cycle(1.6);
            self.group(1.0 - det, 0.0, |c| c.scale(x + 4.0 * u, y + 3.0 * u, w - 8.0 * u, h - 6.0 * u, ScaleMode::Sweep(ph), (9.0 * u).max(5.0)));
        }
    }
}

/// Decimal comma for Russian.
fn dec(l: Lang, s: String) -> String {
    if l == Lang::Ru { s.replace('.', ",") } else { s }
}

/// "212 / 504 MB": both numbers in the unit of the total (at most 16 characters).
fn received_text(l: Lang, done: u64, total: u64) -> String {
    let (mb, gb) = (1048576.0f64, 1073741824.0f64);
    let t = total as f64;
    let (d, t, unit) = if t >= gb { (done as f64 / gb, t / gb, tr(l, "GB", "ГБ")) } else { (done as f64 / mb, t / mb, tr(l, "MB", "МБ")) };
    let (d, t) = (d.min(t).min(999.0), t.min(999.0));
    let body = if unit.starts_with('G') || unit.starts_with('Г') {
        if t >= 100.0 { format!("{d:.0} / {t:.0}") } else { format!("{d:.2} / {t:.2}") }
    } else {
        format!("{d:.0} / {t:.0}")
    };
    dec(l, format!("{body} {unit}"))
}

/// "18 MB/s" (at most 10 characters).
fn speed_text(l: Lang, bytes_per_sec: f64) -> String {
    let m = bytes_per_sec / 1048576.0;
    let body = if m >= 1024.0 {
        format!("{:.2} {}", (m / 1024.0).min(99.99), tr(l, "GB", "ГБ"))
    } else if m >= 10.0 {
        format!("{m:.0} {}", tr(l, "MB", "МБ"))
    } else {
        format!("{m:.1} {}", tr(l, "MB", "МБ"))
    };
    dec(l, format!("{body}/{}", tr(l, "s", "с")))
}

fn clock(secs: f64) -> String {
    let s = secs.round().max(0.0).min(359_999.0) as u64;
    if s >= 3600 { format!("{}:{:02}:{:02}", s / 3600, (s / 60) % 60, s % 60) } else { format!("{}:{:02}", s / 60, s % 60) }
}

/// Lays the screen out for a `w` x `h` pixel window at time `t`, returns its quads (header, the screen that is leaving, the body, the
/// fade into the game).
pub(crate) fn build(m: &mut Model, fonts: &mut Fonts, anim: &mut Anim, w: f32, h: f32, t: f32) -> Frame {
    anim.begin(t, m.screen);
    let u = (h / 1080.0).min(w / 1300.0).max(0.45);
    let mut c = Canvas { fonts, a: anim, v: Vec::with_capacity(16384), u, runs: Vec::new(), rects: Vec::new(), tag: "" };
    let l = m.lang;
    let margin = (48.0 * u).max(16.0);
    let cw = (w - 2.0 * margin).min(1560.0 * u);
    let x0 = (w - cw) / 2.0;
    let mut y = (30.0 * u).max(10.0);
    let age = c.a.age();
    // header: the emblem and the wordmark, the scale under it
    let emb = 88.0 * u;
    let done_sweep = if m.screen == Screen::Done { Some(((age - 0.15) / DONE_SWEEP).clamp(0.0, 1.0)) } else { None };
    let live = match m.screen {
        Screen::Home if !m.picking => Live::Off,
        Screen::Done if done_sweep.is_some_and(|s| s < 1.0) => Live::Streak,
        _ => Live::On,
    };
    c.emblem(x0, y, emb, live);
    let wm = crate::brand::TITLE;
    let (wsize, ksize) = (50.0, 26.0);
    let wlh = c.lh(wsize, Face::Wordmark);
    c.text(x0 + emb + 18.0 * u, y + (emb - wlh) / 2.0, wsize, Face::Wordmark, hex(BONE), wm);
    let sub = up(match m.screen {
        Screen::Home => tr(l, "Game data setup", "Установка данных игры"),
        Screen::Receive => tr(l, "Receive over the network", "Приём по сети"),
        Screen::Import => tr(l, "Importing the game data", "Импорт данных игры"),
        Screen::Done => tr(l, "Game data installed", "Данные игры установлены"),
    });
    let used_left = emb + 18.0 * u + c.width(wsize, Face::Wordmark, wm) + 30.0 * u;
    // a kicker too wide for the room beside the wordmark is set smaller
    let mut ks = ksize;
    while ks > 14.0 && c.width(ks, Face::Label, &sub) > cw - used_left {
        ks -= 1.0;
    }
    let (kw, klh) = (c.width(ks, Face::Label, &sub), c.lh(ks, Face::Label));
    let kick_y = y + (emb - klh) / 2.0;
    let scale_y = y + emb + 18.0 * u;
    let mode = match done_sweep {
        Some(s) => ScaleMode::Fill(ease_in_out(s)),
        None => ScaleMode::Plain,
    };
    c.scale(x0, scale_y, cw, 14.0 * u, mode, (17.0 * u).max(7.0));
    y = scale_y + 14.0 * u + 36.0 * u;
    c.runs.clear();
    let head = std::mem::take(&mut c.v);

    // body
    c.entering(0, |c| {
        c.text(x0 + cw - kw, kick_y, ks, Face::Label, hex(RED), &sub);
    });
    let wanted = m.wanted_buttons();
    let mut rects: Vec<[f32; 4]> = vec![[0.0; 4]; wanted.len()];
    let avail = h - y - margin / 2.0;
    match m.screen {
        Screen::Home => home(&mut c, m, &wanted, &mut rects, x0, y, cw, avail),
        Screen::Receive => receive(&mut c, m, &wanted, &mut rects, x0, y, cw, avail),
        Screen::Import => import(&mut c, m, &wanted, &mut rects, x0, y, cw, avail),
        Screen::Done => done(&mut c, m, &wanted, &mut rects, x0, y, cw, avail),
    }
    // the buttons: the first action is solid red, the rest outlined; the focused one has a bone ring that glides between them
    m.focus = m.focus.min(wanted.len().saturating_sub(1));
    c.a.note_press(m.press_seq, m.press_idx);
    let press = c.a.press_amount();
    let press_idx = c.a.press_idx;
    let disabled = m.picking;
    let primary = wanted.iter().position(|b| !matches!(b, Btn::Quit | Btn::Cancel));
    for (i, (b, r)) in wanted.iter().zip(&rects).enumerate() {
        let focused = i == m.focus && !disabled;
        let is_primary = primary == Some(i) && !disabled;
        let pr = if i == press_idx { press } else { 0.0 };
        c.entering(2 + i, |c| {
            if is_primary {
                c.rect(r[0], r[1], r[2], r[3], hex(if focused { RED_DOWN } else { RED }));
            } else {
                c.rect(r[0], r[1], r[2], r[3], if focused { alpha(hex(BONE), 0.12) } else { hex(PANEL) });
                c.frame(r[0], r[1], r[2], r[3], (2.0 * u).max(1.5), if disabled { line() } else { alpha(hex(BONE), 0.28) });
            }
            let label = up(button_label(l, *b));
            // the label is as large as fits the button
            let mut size = if r[3] > 90.0 * u { 34.0 } else { 30.0 };
            while size > 14.0 && c.width(size, Face::Label, &label) > r[2] - 36.0 * u {
                size -= 1.0;
            }
            let tw = c.width(size, Face::Label, &label);
            let lh = c.lh(size, Face::Label);
            let tc = if disabled {
                bone50()
            } else if is_primary {
                hex(WHITE)
            } else {
                hex(BONE)
            };
            // a press sinks the label a little and darkens the button
            c.text(r[0] + (r[2] - tw) / 2.0, r[1] + (r[3] - lh) / 2.0 + 3.0 * u * pr, size, Face::Label, tc, &label);
            if pr > 0.0 {
                c.rect(r[0], r[1], r[2], r[3], alpha(hex(INK), 0.4 * pr));
            }
        });
    }
    // the ring
    if !wanted.is_empty() && !disabled {
        let r = rects[m.focus.min(rects.len() - 1)];
        let (gap, th) = (5.0 * u, (4.0 * u).max(2.5));
        let target = [r[0] - gap - th, r[1] - gap - th, r[2] + 2.0 * (gap + th), r[3] + 2.0 * (gap + th)];
        let cur = match c.a.ring {
            None => target,
            Some(p) => {
                let k = if c.a.on() { 1.0 - (-24.0 * c.a.dt).exp() } else { 1.0 };
                let n = [0, 1, 2, 3].map(|j| p[j] + (target[j] - p[j]) * k);
                if (0..4).any(|j| (n[j] - target[j]).abs() > 0.5) {
                    c.a.mark_moving();
                }
                n
            }
        };
        c.a.ring = Some(cur);
        let sink = 3.0 * u * if m.focus == press_idx { press } else { 0.0 };
        c.entering(2, |c| c.frame(cur[0] + sink, cur[1] + sink, cur[2] - 2.0 * sink, cur[3] - 2.0 * sink, th, hex(BONE)));
    }
    m.buttons = wanted.iter().copied().zip(rects).collect();
    let body = std::mem::take(&mut c.v);
    let (runs, panels) = (std::mem::take(&mut c.runs), std::mem::take(&mut c.rects));

    // compose: header, what is leaving, the body, the fade into the game
    let mut verts = head;
    if let Some(al) = c.a.leaving_alpha() {
        let dy = -8.0 * u * (1.0 - al);
        verts.extend(c.a.leaving.iter().map(|q| Vertex { pos: [q.pos[0], q.pos[1] + dy], uv: q.uv, color: [q.color[0], q.color[1], q.color[2], q.color[3] * al] }));
    }
    c.a.last_body = body.clone();
    verts.extend(body);
    if let Some(f) = c.a.fade_amount() {
        let mut ov = Canvas { fonts: c.fonts, a: c.a, v: Vec::new(), u, runs: Vec::new(), rects: Vec::new(), tag: "" };
        ov.rect(0.0, 0.0, w, h, alpha(hex(BG), f));
        verts.extend(ov.v);
    }
    Frame { verts, runs, rects: panels }
}

fn button_label(l: Lang, b: Btn) -> &'static str {
    match b {
        Btn::PickFile => tr(l, "Choose file (ZIP or ISO)", "Выбрать файл (ZIP или ISO)"),
        Btn::PickFolder => tr(l, "Choose game folder", "Выбрать папку с игрой"),
        Btn::Receive => tr(l, "Receive over the network", "Принять по сети"),
        Btn::Quit => tr(l, "Quit", "Выйти"),
        Btn::Cancel => tr(l, "Cancel", "Отмена"),
        Btn::Start => tr(l, "Start the game", "Запустить игру"),
    }
}

/// A banner: red bar for an error, gold for information.
fn banner(c: &mut Canvas, x: f32, y: f32, w: f32, h: f32, error: bool) {
    c.panel(x, y, w, h);
    c.rect(x + 1.0, y + 1.0, w - 2.0, h - 2.0, alpha(hex(if error { RED } else { GOLD }), 0.12));
    c.rect(x, y, 8.0 * c.u, h, hex(if error { RED } else { GOLD }));
}

/// The height of the banner that shows a pick in progress.
fn pick_h(c: &Canvas) -> f32 {
    let u = c.u;
    2.0 * 22.0 * u + c.lh(30.0, Face::Body) + 12.0 * u + 14.0 * u
}

/// The slot for the notice and (home) the pick in progress: its height eases to the content's, its place never changes, and text is
/// drawn only where it fits inside, so nothing leaves the banner mid-way.
fn info_slot(c: &mut Canvas, m: &Model, x: f32, y: f32, w: f32, max_h: f32, allow_pick: bool) {
    let u = c.u;
    let pad = 22.0 * u;
    let note = m.notice.as_ref();
    let ntext = c.a.held(("notice_t", 0), note.map(|n| n.text.as_str()));
    let nerr = c.a.held(("notice_e", 0), note.map(|n| if n.error { "1" } else { "0" })) == "1";
    let nv = c.a.vis(("notice", 0), note.is_some());
    let picking = allow_pick && m.picking;
    let pv = c.a.vis(("pick", 0), picking);
    let nh = c.para_height(w - 2.0 * pad - 8.0 * u, 32.0, Face::Body, &ntext) + 2.0 * pad;
    let target = if note.is_some() {
        nh
    } else if picking {
        pick_h(c)
    } else {
        0.0
    };
    let hh = c.a.smooth(("info_h", 0), target, 14.0).min(max_h.max(0.0));
    if hh < 2.0 {
        return;
    }
    c.group(nv.max(pv), 0.0, |c| banner(c, x, y, w, hh, nerr && nv > 0.01));
    if nv > 0.01 {
        c.group(nv, 0.0, |c| {
            c.para_in(x + pad + 8.0 * u, y + pad, w - 2.0 * pad - 8.0 * u, 32.0, Face::Body, hex(BONE), &ntext, y + hh - pad * 0.5);
        });
    }
    if pv > 0.01 {
        let lh = c.lh(30.0, Face::Body);
        let (tx, ty) = (x + pad + 8.0 * u, y + pad);
        let cell = 5.0 * c.mono_adv(26.0);
        let label = if m.pick_permille.is_some() { tr(m.lang, "Copying the folder...", "Копирование папки...") } else { tr(m.lang, "Waiting for the file picker...", "Ожидание выбора файла...") };
        let bar_y = ty + lh + 12.0 * u;
        c.group(pv, 0.0, |c| {
            if ty + lh <= y + hh {
                c.swapped(("picklbl", 0), tx, ty, 30.0, Face::Body, hex(BONE), label, w - 2.0 * pad - 8.0 * u - cell);
                if let Some(p) = m.pick_permille {
                    c.tag("pickpct");
                    c.text(x + w - pad - cell, ty + 2.0 * u, 26.0, Face::Mono, hex(BONE), &format!("{} %", p / 10));
                }
            }
            if bar_y + 14.0 * u <= y + hh {
                let det = c.a.vis(("pickdet", 0), m.pick_permille.is_some());
                let frac = c.a.smooth(("pickfrac", 0), m.pick_permille.unwrap_or(0) as f32 / 1000.0, 10.0);
                c.bar(tx, bar_y, w - 2.0 * pad - 8.0 * u, 14.0 * u, det, frac);
            }
        });
    }
}

#[allow(clippy::too_many_arguments)]
fn home(c: &mut Canvas, m: &Model, wanted: &[Btn], rects: &mut [[f32; 4]], x0: f32, y0: f32, cw: f32, avail: f32) {
    let l = m.lang;
    let u = c.u;
    let wide = cw > 1100.0 * u && avail < 900.0 * u || cw > 1.5 * avail;
    let (lw, rx, rw) = if wide { (cw * 0.5, x0 + cw * 0.54, cw * 0.46) } else { (cw, x0, cw) };
    // the help text
    let pad = 26.0 * u;
    // a device with no picker and no drop (an Android TV box): only the network way is offered, so only it is told
    let help = if m.pick_file || m.pick_dir || m.drop {
        tr(
            l,
            "OpenUnleashed does not include the game's data. Bring your own copy of Need for Speed: Porsche Unleashed: pick a ZIP, an ISO image or the game folder on this device, or send it from a computer over the network.",
            "OpenUnleashed не содержит данных игры. Нужна ваша собственная копия Need for Speed: Porsche Unleashed: выберите ZIP, образ ISO или папку с игрой на этом устройстве либо отправьте её с компьютера по сети.",
        )
    } else {
        tr(
            l,
            "OpenUnleashed does not include the game's data. Bring your own copy of Need for Speed: Porsche Unleashed: send it from a computer over the network.",
            "OpenUnleashed не содержит данных игры. Нужна ваша собственная копия Need for Speed: Porsche Unleashed: отправьте её с компьютера по сети.",
        )
    };
    let how = tr(
        l,
        "On the computer: run send_to_device from the OpenUnleashed archive, then press \"Receive over the network\" here and type the code.",
        "На компьютере: запустите send_to_device из архива OpenUnleashed, затем нажмите «Принять по сети» здесь и введите код.",
    );
    let drop = tr(l, "On a computer you can also drag a ZIP, an ISO image or the game folder onto this window.", "На компьютере можно также перетащить в это окно ZIP, образ ISO или папку с игрой.");
    let kick = up(tr(l, "No game data found", "Данные игры не найдены"));
    let klh = c.lh(24.0, Face::Label);
    let mut text = format!("{help}\n\n{how}");
    if m.drop {
        text.push_str("\n\n");
        text.push_str(drop);
    }
    let tw = lw - 2.0 * pad;
    let ph = klh + 14.0 * u + c.para_height(tw, 30.0, Face::Body, &text) + 2.0 * pad;
    c.entering(1, |c| {
        c.panel(x0, y0, lw, ph);
        c.text(x0 + pad, y0 + pad, 24.0, Face::Label, hex(RED), &kick);
        c.para(x0 + pad, y0 + pad + klh + 14.0 * u, tw, 30.0, Face::Body, hex(BONE), &text);
    });
    // the buttons keep their places: at the top of the right column (wide) or against the bottom (narrow)
    let n = wanted.len().max(1) as f32;
    let dest_h = 34.0 * u;
    let bh = (104.0 * u).min((avail - 40.0 * u) / n - 20.0 * u).max(60.0 * u);
    let total = n * bh + (n - 1.0) * 20.0 * u;
    let yb0 = if wide { y0 } else { (y0 + avail - dest_h - 16.0 * u - total).max(y0 + ph + 20.0 * u) };
    for (i, r) in rects.iter_mut().enumerate() {
        *r = [rx, yb0 + i as f32 * (bh + 20.0 * u), rw, bh];
    }
    // the banner slot under the help text
    let slot_y = y0 + ph + 20.0 * u;
    let slot_max = if wide { y0 + avail - dest_h - 12.0 * u - slot_y } else { yb0 - 16.0 * u - slot_y };
    c.entering(2, |c| info_slot(c, m, x0, slot_y, lw, slot_max, true));
    // the destination
    let dest = format!("{} {}", tr(l, "Installs to:", "Установка в:"), m.dest);
    // across the whole content width (both columns), whole: a smaller size before any cut (an Android app folder is long)
    let size = [22.0, 20.0, 18.0, 16.0].into_iter().find(|&sz| c.fonts.width(&dest, c.px(sz), Face::Mono.for_text(&dest)) <= cw).unwrap_or(16.0);
    let dest = c.fit(&dest, size, Face::Mono, cw);
    let dest_y = y0 + avail - dest_h;
    c.entering(2, |c| {
        c.text(x0, dest_y, size, Face::Mono, bone50(), &dest);
    });
}

fn status_line(m: &Model) -> String {
    let l = m.lang;
    match m.rx {
        RxPhase::Starting => tr(l, "Starting...", "Запуск...").to_string(),
        RxPhase::Waiting => tr(l, "Waiting for a sender...", "Ожидание отправителя...").to_string(),
        // the sender's name goes on the line below, in the body face: a computer's network name is long
        // ("MacBook-Pro-of-....local") and the spaced label face would have to cut it
        RxPhase::Connected => tr(l, "Sender connected:", "Отправитель подключён:").to_string(),
        RxPhase::Transferring => tr(l, "Receiving from:", "Приём от:").to_string(),
    }
}

fn phase_title(l: Lang, p: Phase) -> &'static str {
    match p {
        Phase::Preparing => tr(l, "Checking what is already here", "Проверка уже полученного"),
        Phase::Copying => tr(l, "Copying files", "Копирование файлов"),
        Phase::Verifying => tr(l, "Checking the data", "Проверка данных"),
        Phase::Installing => tr(l, "Installing", "Установка"),
    }
}

/// Row tops of the progress panel, relative to its top, and its height. Fixed: the same for every state.
struct Rows {
    pad: f32,
    title: f32,
    bar: f32,
    bar_h: f32,
    stats: f32,
    file: f32,
    resumed: f32,
    height: f32,
}

/// The sizes of the three stat cells' texts.
const STAT_LABEL: f32 = 20.0;
const STAT_VALUE: f32 = 26.0;

fn rows(c: &Canvas) -> Rows {
    let u = c.u;
    let pad = 26.0 * u;
    let (tl, fl) = (c.lh(34.0, Face::Head), c.lh(24.0, Face::Mono));
    let title = pad;
    let bar = title + tl + 12.0 * u;
    let bar_h = 30.0 * u;
    let stats = bar + bar_h + 16.0 * u;
    let stats_h = c.lh(STAT_LABEL, Face::Label) + 6.0 * u + c.lh(STAT_VALUE, Face::Mono);
    let file = stats + stats_h + 12.0 * u;
    let resumed = file + fl + 4.0 * u;
    Rows { pad, title, bar, bar_h, stats, file, resumed, height: resumed + fl + pad }
}

/// The height of the progress panel (the same in every state).
fn progress_h(c: &Canvas) -> f32 {
    rows(c).height
}

/// The content of the progress panel at `(x, y)`, `w` wide: placeholders until the numbers exist, then the numbers.
fn progress_content(c: &mut Canvas, m: &Model, x: f32, y: f32, w: f32, title_none: &str) {
    let l = m.lang;
    let u = c.u;
    let r = rows(c);
    let inner = w - 2.0 * r.pad;
    let p = m.progress.as_ref();
    let x = x + r.pad;
    // the title: one size for every title of the language so a change of phase does not change the type
    let titles = [phase_title(l, Phase::Preparing), phase_title(l, Phase::Copying), phase_title(l, Phase::Verifying), phase_title(l, Phase::Installing), title_none];
    let pct_cell = 5.0 * c.mono_adv(28.0);
    let tinner = inner - pct_cell - 16.0 * u;
    let mut tsize = 34.0;
    while tsize > 18.0 && titles.iter().any(|t| c.width(tsize, Face::Head, &up(t)) > tinner) {
        tsize -= 1.0;
    }
    let title = up(p.map_or(title_none, |p| phase_title(l, p.phase)));
    c.swapped(("title", 0), x, y + r.title, tsize, Face::Head, hex(BONE), &title, tinner);
    // the bar: the fill known only when the total is
    let known = p.is_some_and(|p| p.bytes_total > 0 && matches!(p.phase, Phase::Copying | Phase::Verifying));
    let det = c.a.vis(("det", 0), known);
    let frac = c.a.smooth(("frac", 0), p.map_or(0.0, |p| p.fraction() as f32), 10.0);
    c.bar(x, y + r.bar, inner, r.bar_h, det, frac);
    // three stat cells side by side, each with a red label above and its value below, left aligned: a cell's width is that of its widest
    // value, so nothing moves when the numbers change. The percent has its own cell at the end of the title row.
    let have = p.is_some_and(|p| p.bytes_total > 0);
    let nums = c.a.vis(("nums", 0), have);
    let raw = p.map_or(0.0, |p| p.bytes_per_sec as f32);
    let rate = c.a.average_rate(raw);
    let n2 = c.a.vis(("rate", 0), have && rate > 1.0);
    // 16 + 10 + 8 characters and two gaps of two: as large as fits, one size for every state
    let mut vs = STAT_VALUE;
    while vs > 14.0 && 38.0 * c.mono_adv(vs) > inner {
        vs -= 1.0;
    }
    let adv = c.mono_adv(vs);
    let cells: [(&'static str, f32, usize, f32, &str); 3] = [
        ("recv", 0.0, 16, nums, tr(l, "Received", "Получено")),
        ("speed", 18.0, 10, n2, tr(l, "Speed", "Скорость")),
        ("left", 30.0, 8, n2, tr(l, "Left", "Осталось")),
    ];
    let lbl_h = c.lh(STAT_LABEL, Face::Label);
    let vy = y + r.stats + lbl_h + 6.0 * u;
    let sh = 0.72 * c.px(vs) as f32;
    let (asc, _) = c.fonts.line(c.px(vs), Face::Mono);
    let (left_b, done_b, total_b, fr) = p.map_or((0, 0, 0, 0.0), |p| (p.bytes_total.saturating_sub(p.bytes_done), p.bytes_done, p.bytes_total, p.fraction()));
    let values = [received_text(l, done_b, total_b), speed_text(l, rate as f64), clock(left_b as f64 / rate.max(1.0) as f64)];
    for (i, (tag, col, chars, vis, label)) in cells.iter().enumerate() {
        let cx = x + col * adv;
        c.text(cx, y + r.stats, STAT_LABEL, Face::Label, hex(RED), &up(label));
        if *vis < 0.99 {
            c.group(1.0 - vis, 0.0, |c| c.skeleton(cx, vy + asc - sh, *chars as f32 * adv, sh));
        }
        if *vis > 0.01 {
            let v = &values[i];
            c.group(*vis, 0.0, |c| {
                c.tag(tag);
                c.text(cx, vy, vs, Face::Mono, hex(BONE), v);
            });
        }
    }
    let shown = if fr >= 1.0 { 1.0 } else { frac.clamp(0.0, 0.999) };
    let pct = (shown * 100.0).floor() as u32;
    let px_ = x + inner - pct_cell;
    let pasc = c.fonts.line(c.px(28.0), Face::Mono).0;
    let psh = 0.72 * c.px(28.0) as f32;
    let (tl, _) = (c.lh(34.0, Face::Head), 0);
    let py = y + r.title + (tl - c.lh(28.0, Face::Mono)) / 2.0;
    if nums < 0.99 {
        c.group(1.0 - nums, 0.0, |c| c.skeleton(px_, py + pasc - psh, 4.0 * c.mono_adv(28.0), psh));
    }
    if nums > 0.01 {
        c.group(nums, 0.0, |c| {
            c.tag("pct");
            c.text(px_, py, 28.0, Face::Mono, hex(BONE), &format!("{pct} %"));
        });
    }
    // the file being copied
    let fadv = c.mono_adv(24.0);
    let cur = p.and_then(|p| p.current.as_deref());
    let fv = c.a.vis(("file", 0), cur.is_some());
    if fv < 0.99 {
        let fh = 0.72 * c.px(24.0) as f32;
        let (asc, _) = c.fonts.line(c.px(24.0), Face::Mono);
        c.group(1.0 - fv, 0.0, |c| c.skeleton(x, y + r.file + asc - fh, (inner * 0.7).min(36.0 * fadv), fh));
    }
    if let Some(f) = cur {
        let s = c.fit(f, 24.0, Face::Mono, inner);
        c.group(fv, 0.0, |c| {
            c.tag("file");
            c.text(x, y + r.file, 24.0, Face::Mono, bone50(), &s);
        });
    }
    // what a resumed transfer already had
    let res = if m.resumed_bytes > 0 && m.screen == Screen::Receive {
        Some(match l {
            Lang::En => format!("Continuing: {} were already here", size(l, m.resumed_bytes)),
            Lang::Ru => format!("Продолжение: {} уже было получено", size(l, m.resumed_bytes)),
        })
    } else {
        None
    };
    let held = c.a.held(("resumed", 0), res.as_deref());
    let rv = c.a.vis(("resumed", 0), res.is_some());
    if rv > 0.01 {
        let s = c.fit(&held, 24.0, Face::Mono, inner);
        c.group(rv, 0.0, |c| {
            c.text(x, y + r.resumed, 24.0, Face::Mono, bone72(), &s);
        });
    }
    let _ = u;
}

#[allow(clippy::too_many_arguments)]
fn receive(c: &mut Canvas, m: &Model, wanted: &[Btn], rects: &mut [[f32; 4]], x0: f32, y0: f32, cw: f32, avail: f32) {
    let l = m.lang;
    let u = c.u;
    let pad = 26.0 * u;
    let wide = cw > 1.5 * avail;
    let (lw, rx, rw) = if wide { (cw * 0.5, x0 + cw * 0.54, cw * 0.46) } else { (cw, x0, cw) };
    let bh = 104.0 * u;
    let btn_y = y0 + avail - bh;
    let btn_w = if wide { rw } else { (rw * 0.5).max(300.0 * u) };
    for r in rects.iter_mut().take(wanted.len()) {
        *r = [rx, btn_y, btn_w, bh];
    }
    // left: device, code, addresses
    let dev = if m.device.is_empty() { String::new() } else { m.device.clone() };
    let (ls, ds, cs, as_) = (22.0, 44.0, 120.0, 38.0);
    let (lh_l, lh_d, lh_c, lh_a) = (c.lh(ls, Face::Label), c.lh(ds, Face::Head), c.lh(cs, Face::Head), c.lh(as_, Face::Mono) * 1.08);
    // the panel's height never depends on the number of addresses: side by side with the status it takes the whole column, above it
    // three lines; a second column where the width allows; only what still does not fit shows as "+N"
    let fixed_h = lh_l * 3.0 + lh_d + 24.0 * u + lh_c + 24.0 * u + 8.0 * u + 2.0 * pad;
    let rows = if wide { (((avail - fixed_h) / lh_a) as usize).max(3) } else { 3 };
    let panel_h = if wide { avail.max(fixed_h + 3.0 * lh_a) } else { fixed_h + 3.0 * lh_a };
    // "255.255.255.255:65535" and a gap
    let col_w = c.fonts.advance('0', c.px(as_), Face::Mono) * 23.0;
    let cols = if 2.0 * col_w <= lw - 2.0 * pad { 2 } else { 1 };
    let shown = rows * cols;
    let top = y0;
    c.entering(1, |c| {
        c.panel(x0, top, lw, panel_h);
        let mut yy = top + pad;
        c.text(x0 + pad, yy, ls, Face::Label, hex(RED), &up(tr(l, "Device", "Устройство")));
        yy += lh_l;
        // the device name (a placeholder the width of a typical name until it is known)
        let dv = c.a.vis(("dev", 0), !dev.is_empty());
        if dv < 0.99 {
            let wd = c.width(ds, Face::Head, &up("Living room TV"));
            c.group(1.0 - dv, 0.0, |c| c.skeleton_text(x0 + pad, yy, wd.min(lw - 2.0 * pad), ds, Face::Head));
        }
        if dv > 0.01 {
            let name = c.fit(&up(&dev), ds, Face::Head, lw - 2.0 * pad);
            c.group(dv, 0.0, |c| {
                c.text(x0 + pad, yy, ds, Face::Head, hex(BONE), &name);
            });
        }
        yy += lh_d + 24.0 * u;
        c.text(x0 + pad, yy, ls, Face::Label, hex(RED), &up(tr(l, "Code", "Код")));
        yy += lh_l;
        // the code in cells of a fixed width, the digits arriving one after another
        let cpx = c.px(cs);
        let cell = ('0'..='9').map(|d| c.fonts.advance(d, cpx, Face::Head)).fold(0.0, f32::max);
        let gap = 0.2 * cell;
        let digits: Vec<char> = if m.code.is_empty() { Vec::new() } else { m.code.chars().collect() };
        let cells = digits.len().max(4);
        let since = c.a.since(("code", 0), !digits.is_empty());
        for i in 0..cells {
            let cx = x0 + pad + i as f32 * (cell + gap);
            if i < 4 {
                let sk = c.a.vis(("code_skel", i as u8), digits.is_empty());
                if sk > 0.01 {
                    c.group(sk, 0.0, |c| c.skeleton_text(cx, yy, cell, cs, Face::Head));
                }
            }
            if let Some(d) = digits.get(i) {
                let k = ease_out((since - i as f32 * 0.09) / 0.22);
                let lift = (1.0 - k) * 14.0 * u;
                let adv = c.fonts.advance(*d, cpx, Face::Head);
                c.tag("digit");
                c.group(k, lift, |c| {
                    c.text(cx + (cell - adv) / 2.0, yy, cs, Face::Head, hex(GOLD), &d.to_string());
                });
            }
        }
        yy += lh_c + 24.0 * u;
        c.text(x0 + pad, yy, ls, Face::Label, hex(RED), &up(tr(l, "Address", "Адрес")));
        if m.addrs.len() > shown {
            c.tag("more");
            c.text(x0 + lw - pad - 4.0 * c.fonts.advance('0', c.px(ls), Face::Label), yy, ls, Face::Label, hex(RED), &format!("+{}", m.addrs.len() - shown));
        }
        yy += lh_l + 8.0 * u;
        // the addresses: lines appear as they come, in the lines reserved for them
        let bottom = top + panel_h - pad;
        let sk = c.a.vis(("addr_skel", 0), m.addrs.is_empty());
        if sk > 0.01 {
            let wa = c.fonts.advance('0', c.px(as_), Face::Mono) * 20.0;
            c.group(sk, 0.0, |c| c.skeleton_text(x0 + pad, yy, wa.min(lw - 2.0 * pad), as_, Face::Mono));
        }
        for (i, a) in m.addrs.iter().take(shown).enumerate() {
            let since = c.a.since(("addr", i as u8), true);
            let k = ease_out((since - i as f32 * 0.07) / 0.2);
            let (lx, ly) = (x0 + pad + (i / rows) as f32 * col_w, yy + (i % rows) as f32 * lh_a);
            if ly + lh_a / 1.08 <= bottom + 0.5 {
                let s = c.fit(a, as_, Face::Mono, lw - 2.0 * pad);
                c.group(k, (1.0 - k) * 10.0 * u, |c| {
                    c.tag("addr");
                    c.text(lx, ly, as_, Face::Mono, hex(BONE), &s);
                });
            }
        }
    });
    // right (wide) / below: status, then the slot of the hint / the progress, then the notice
    let y1 = if wide { y0 } else { top + panel_h + 20.0 * u };
    let st = status_line(m);
    let sub_known = m.rx == RxPhase::Waiting;
    let sub = if sub_known && m.announced {
        match l {
            Lang::En => format!("Visible on the network as \"{}\".", dev),
            Lang::Ru => format!("Видно в сети как «{}».", dev),
        }
    } else if sub_known {
        tr(l, "Not visible on the network: type the address.", "Не видно в сети: введите адрес вручную.").to_string()
    } else if matches!(m.rx, RxPhase::Connected | RxPhase::Transferring) {
        m.sender.clone()
    } else {
        String::new()
    };
    let (sl, bl) = (c.lh(30.0, Face::Label), c.lh(28.0, Face::Body));
    let sh = pad + sl + 10.0 * u + bl + pad;
    c.entering(2, |c| {
        c.panel(rx, y1, rw, sh);
        c.swapped(("status", 0), rx + pad, y1 + pad, 30.0, Face::Label, hex(BONE), &st, rw - 2.0 * pad);
        let sub_y = y1 + pad + sl + 10.0 * u;
        let sk = c.a.vis(("sub_skel", 0), m.rx == RxPhase::Starting);
        if sk > 0.01 {
            // the line that will say how the device shows on the network, as wide as that line is
            let name = if dev.is_empty() { "Living room TV".to_string() } else { dev.clone() };
            let probe = match l {
                Lang::En => format!("Visible on the network as \"{name}\"."),
                Lang::Ru => format!("Видно в сети как «{name}»."),
            };
            let wsk = c.width(28.0, Face::Body, &probe).min(rw - 2.0 * pad);
            c.group(sk, 0.0, |c| c.skeleton_text(rx + pad, sub_y, wsk, 28.0, Face::Body));
        }
        c.swapped(("sub", 0), rx + pad, sub_y, 28.0, Face::Body, bone72(), &sub, rw - 2.0 * pad);
    });
    // the slot: the hint while waiting, the progress once a sender is there; the same rectangle, a cross-fade
    let how = tr(
        l,
        "On the computer run send_to_device, pick this device and type the code. If the device is not listed, type the address.",
        "На компьютере запустите send_to_device, выберите это устройство и введите код. Если устройства нет в списке, введите адрес.",
    );
    let y2 = y1 + sh + 20.0 * u;
    let hint_h = c.para_height(rw - 2.0 * pad, 28.0, Face::Body, how) + 2.0 * pad;
    let slot_h = hint_h.max(progress_h(c));
    c.entering(3, |c| {
        c.panel(rx, y2, rw, slot_h);
        let show_progress = m.progress.is_some() || matches!(m.rx, RxPhase::Connected | RxPhase::Transferring);
        let hv = c.a.vis(("hint", 0), !show_progress);
        let pv = c.a.vis(("prog", 0), show_progress);
        if hv > 0.01 {
            c.group(hv, 0.0, |c| {
                c.para(rx + pad, y2 + pad, rw - 2.0 * pad, 28.0, Face::Body, bone72(), how);
            });
        }
        if pv > 0.01 {
            c.group(pv, 0.0, |c| progress_content(c, m, rx, y2, rw, tr(l, "Checking what is already here", "Проверка уже полученного")));
        }
    });
    let y3 = y2 + slot_h + 20.0 * u;
    let slot_max = btn_y - 16.0 * u - y3;
    c.entering(4, |c| info_slot(c, m, rx, y3, rw, slot_max, false));
}

#[allow(clippy::too_many_arguments)]
fn import(c: &mut Canvas, m: &Model, wanted: &[Btn], rects: &mut [[f32; 4]], x0: f32, y0: f32, cw: f32, avail: f32) {
    let u = c.u;
    let ph = progress_h(c);
    c.entering(1, |c| {
        c.panel(x0, y0, cw, ph);
        progress_content(c, m, x0, y0, cw, tr(m.lang, "Reading the files...", "Чтение файлов..."));
    });
    let bh = 104.0 * u;
    for r in rects.iter_mut().take(wanted.len()) {
        *r = [x0, y0 + avail - bh, (cw * 0.4).max(300.0 * u).min(cw), bh];
    }
}

#[allow(clippy::too_many_arguments)]
fn done(c: &mut Canvas, m: &Model, wanted: &[Btn], rects: &mut [[f32; 4]], x0: f32, y0: f32, cw: f32, avail: f32) {
    let l = m.lang;
    let u = c.u;
    let pad = 30.0 * u;
    let (files, bytes, variant) = m.installed.unwrap_or((0, 0, None));
    let mut lines = vec![match l {
        Lang::En => format!("{files} files, {}", size(l, bytes)),
        Lang::Ru => format!("Файлов: {files}, {}", size(l, bytes)),
    }];
    if let Some(v) = variant {
        lines.push(match l {
            Lang::En => format!("Edition: {v}"),
            Lang::Ru => format!("Издание: {v}"),
        });
    }
    lines.push(tr(l, "The game starts by itself in a moment.", "Игра запустится сама через мгновение.").to_string());
    let h = 150.0 * u + lines.len() as f32 * 48.0 * u + 70.0 * u;
    c.entering(1, |c| {
        c.panel(x0, y0, cw, h);
        c.rect(x0, y0, 10.0 * u, h, hex(GOLD));
        let mut yy = y0 + pad;
        yy += c.text(x0 + pad + 10.0 * u, yy, 56.0, Face::Head, hex(BONE), &up(tr(l, "Ready", "Готово"))) + 14.0 * u;
        for ln in &lines {
            yy += c.text(x0 + pad + 10.0 * u, yy, 32.0, Face::Body, bone72(), ln) * 1.2;
        }
        // the game loading: a running scale where the game's start will be, lit when the beat of the finish is over
        let lx = x0 + pad + 10.0 * u;
        let lw = cw - 2.0 * pad - 10.0 * u;
        let lbl_h = c.lh(22.0, Face::Label);
        let (ly, ph) = (y0 + h - pad - 14.0 * u - lbl_h - 10.0 * u, c.a.cycle(1.6));
        c.text(lx, ly, 22.0, Face::Label, hex(RED), &up(tr(l, "Starting the game", "Запуск игры")));
        c.scale(lx, ly + lbl_h + 10.0 * u, lw, 14.0 * u, ScaleMode::Sweep(ph), (17.0 * u).max(7.0));
    });
    let bh = 104.0 * u;
    for r in rects.iter_mut().take(wanted.len()) {
        *r = [x0, y0 + avail - bh, (cw * 0.4).max(320.0 * u).min(cw), bh];
    }
}

/// Seconds after the done screen's start at which the fade into the game begins by itself.
pub(crate) fn done_fade_at() -> f32 {
    ENTER + DONE_HOLD
}
