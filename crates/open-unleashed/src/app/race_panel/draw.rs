//! The race panel's picture: the statistics, the graph of the frame times, the switches' rows.

use super::*;

type Line = (String, [f32; 4]);

/// The time at the graph's top: a slower frame's bar stops there (its time is in the numbers above). The marks at 60 and 30 fps divide
/// the height in three equal parts.
const GRAPH_MAX_MS: f32 = 50.0;
const GRAPH_60_MS: f32 = 1000.0 / 60.0;
const GRAPH_30_MS: f32 = 1000.0 / 30.0;
/// The bars a graph about 240 pixels wide or wider shows at least (a narrower one: one a pixel).
const GRAPH_BARS: f32 = 240.0;

/// How the panel fits the screen it is on.
pub(super) struct Style {
    /// the screen's height in lines of text (11 px at 480 lines, 17 at 800, 25 at 1200), and the tallest text
    lines: f32,
    text_max: f32,
    /// where the box ends, a share of the screen's height
    bottom: f32,
    /// the graph's height in lines of text
    pub(super) graph_lines: f32,
    /// PLATFORM GLUE (GitHub #39): a phone is small in the hand: larger letters, the first numbers only, broken at their gaps, no keys
    touch: bool,
}

impl Style {
    pub(super) const DESKTOP: Style = Style { lines: 48.0, text_max: 40.0, bottom: 0.92, graph_lines: 4.0, touch: false };
    /// (it ends above what steers)
    const TOUCH: Style = Style { lines: 31.0, text_max: 60.0, bottom: crate::app::touch::PANEL_BOTTOM, graph_lines: 2.0, touch: true };

    pub(super) fn current() -> &'static Style {
        if crate::app::touch::enabled() { &Self::TOUCH } else { &Self::DESKTOP }
    }

    /// The text's height on a screen `h` pixels high.
    pub(super) fn text_size(&self, h: f32) -> f32 {
        (h / self.lines).round().clamp(TEXT_MIN, self.text_max)
    }
}

/// The smallest text, and how far it may shrink for a long line.
const TEXT_MIN: f32 = 11.0;
const TEXT_SHRUNK: f32 = 8.0;
/// The box is at most this share of the window wide, the margins included.
const WIDTH: f32 = 0.34;
/// A phone: the statistics that are shown, the width they break at, and how many lines that may take (the rows need the room).
const TOUCH_STATS: usize = 3;
const TOUCH_WRAP: f32 = 0.32;
const TOUCH_LINES: usize = 4;
/// The cut-out's inset has a margin of its own: the box needs this much of it.
const CUTOUT_SHARE: f32 = 0.8;
/// Between the parts of a line of statistics; a phone breaks the line there.
const GAP: &str = "   ";

const SHADE: [f32; 4] = [0.0, 0.0, 0.0, 0.62];
const SELECTED: [f32; 4] = [0.98, 0.55, 0.0, 0.35];

/// A frame's bar in the graph: its share of the graph's height and its colour. A frame as long as a mark, give or take a millisecond of
/// pacing jitter, still counts as meeting it.
fn graph_bar(ms: f32) -> (f32, [f32; 4]) {
    let colour = if ms <= GRAPH_60_MS + 1.0 {
        GREEN
    } else if ms <= GRAPH_30_MS + 1.0 {
        ORANGE
    } else {
        RED
    };
    ((ms / GRAPH_MAX_MS).clamp(0.0, 1.0), colour)
}

fn ms(v: Option<f32>) -> String {
    v.map_or("-".to_string(), |v| format!("{v:.1}"))
}

/// A refresh rate: whole hertz, or two decimals when it is not whole (59.94).
fn hz(v: Option<f32>, unit: &str) -> String {
    match v {
        None => "-".to_string(),
        Some(v) if (v - v.round()).abs() >= 0.05 => format!("{v:.2} {unit}"),
        Some(v) => format!("{v:.0} {unit}"),
    }
}

fn count(n: u64) -> String {
    if n >= 1_000_000 {
        format!("{:.2}M", n as f64 / 1.0e6)
    } else if n >= 10_000 {
        format!("{:.1}k", n as f64 / 1.0e3)
    } else {
        n.to_string()
    }
}

fn whole(v: Option<f32>) -> String {
    v.map_or("-".to_string(), |v| format!("{v:.0}"))
}

/// The lines broken at their gaps where they would pass `limit`.
fn wrap(pen: &Pen, lines: &[Line], size: f32, limit: f32) -> Vec<Line> {
    let mut out = Vec::new();
    for (t, c) in lines {
        let mut line = String::new();
        for part in t.split(GAP).map(str::trim).filter(|p| !p.is_empty()) {
            let joined = if line.is_empty() { part.to_string() } else { format!("{line}{GAP}{part}") };
            if !line.is_empty() && pen.width(&joined, size) > limit {
                out.push((std::mem::replace(&mut line, part.to_string()), *c));
            } else {
                line = joined;
            }
        }
        out.push((line, *c));
    }
    out
}

/// The first of `visible` rows out of `n` that keeps the selected one in view, moved as little as possible from `scroll`.
fn first_row(scroll: usize, sel: usize, visible: usize, n: usize) -> usize {
    let first = scroll.min(n.saturating_sub(visible));
    if sel < first {
        sel
    } else if sel >= first + visible {
        sel + 1 - visible
    } else {
        first
    }
}

impl App {
    /// The lines of statistics.
    fn panel_stats(&self, (w, h): (u32, u32)) -> Vec<Line> {
        let n = &self.panel.shown;
        let s = |en: &str, ru: &str| self.panel_str(en, ru);
        let line = |parts: &[String]| parts.join(GAP);
        // the frames drawn and the frames the screen showed (`-` where the backend cannot tell), the present mode, the monitor's rate
        let frames = line(&[
            format!("FPS {} {} / {} {}", whole(n.fps), s("drawn", "нарисовано"), whole(n.shown_fps), s("shown", "показано")),
            n.present_mode.unwrap_or("-").to_string(),
            hz(n.refresh_hz, &s("Hz", "Гц")),
        ]);
        let times = line(&[
            format!("{} {} / {} ms", s("frame", "кадр"), ms(n.avg_ms), ms(n.worst_ms)),
            format!("{} {}", s("1% low", "1% худшие"), whole(n.low1)),
            format!("{} {}", s("tick/s", "тик/с"), ms(n.tps)),
        ]);
        let gpu = line(&[
            format!("GPU {} ms", n.gpu_total.map_or("-".to_string(), |v| format!("{v:.2}"))),
            format!("{} {}", s("draws", "вызовов"), if nfs_renderer::timestamps_supported() || n.draws > 0 { n.draws.to_string() } else { "-".into() }),
            format!("{} {}", s("tris", "треуг."), if n.tris > 0 { count(n.tris) } else { "-".into() }),
        ]);
        let mut stats = vec![(frames, WHITE), (times, WHITE), (gpu, WHITE)];
        stats.extend(n.gpu_top.iter().map(|(label, v)| (format!("  {label}  {v:.2} ms"), GREY)));
        // an upscaler sets the internal size itself and the render scale row is not in effect: not this panel's number
        let inner = if self.enh.temporal_upscaler() {
            "-".to_string()
        } else {
            let scale = nfs_renderer::render_scale(self.enh.level(nfs_renderer::E3));
            format!("{}x{}", (w as f32 * scale).round() as u32, (h as f32 * scale).round() as u32)
        };
        stats.push((line(&[format!("3D {inner}"), format!("{} {w}x{h}", s("window", "окно"))]), GREY));
        stats.push((nfs_renderer::ADAPTER_LABEL.get().cloned().unwrap_or_else(|| "-".into()), GREY));
        let speed = self.vehicle.as_ref().map_or("-".into(), |v| ((v.speed() * 3.6).round() as i32).to_string());
        let lap = self.race.as_ref().map_or("-".into(), |r| format!("{}/{}", r.laps + 1, self.num_laps.max(1)));
        stats.push((line(&[format!("{} {}", s("tick", "тик"), self.tick), format!("{speed} {}", s("km/h", "км/ч")), format!("{} {lap}", s("lap", "круг"))]), WHITE));
        let car = self.player_car_id.map_or("-".into(), |c| c.to_string());
        stats.push((line(&[format!("{} {}", s("track", "трасса"), self.track.name), format!("{} {car}", s("car", "машина"))]), WHITE));
        stats
    }

    /// The panel itself, `size0` = the text's height before a long line shrinks it.
    pub(super) fn panel_draw(&self, pen: &Pen, out: &mut Vec<Sprite>, size0: f32) {
        let style = Style::current();
        let rows = self.panel_rows();
        let mut stats = self.panel_stats((pen.w as u32, pen.h as u32));
        let (mut keys, mut view) = (String::new(), None);
        // the graph stands under the lines of frame numbers
        let mut graph_after = 1;
        if style.touch {
            stats.truncate(TOUCH_STATS);
            stats = wrap(pen, &stats, size0, pen.w * TOUCH_WRAP - size0);
            stats.truncate(TOUCH_LINES);
            graph_after = stats.len() - 1;
        } else {
            keys = self.panel_str("` close  [ ] row  , . change", "` закрыть  [ ] строка  , . изменить");
            view = self.enh_stash.is_some().then(|| self.panel_str("0 view: the original's look", "0: вид оригинала"));
        }

        // the text shrinks until the widest line fits the box
        let pad = (size0 * 0.5).round();
        let max_w = (pen.w * WIDTH - 2.0 * pad).max(100.0);
        let widest = |size: f32| {
            let lines = stats.iter().map(|(t, _)| pen.width(t, size));
            let rows = rows.iter().map(|r| pen.width(&format!("{}  < {} >", r.name, r.level), size));
            lines.chain(rows).fold(pen.width(&keys, size), f32::max)
        };
        let want = widest(size0);
        let size = if want > max_w { (size0 * max_w / want).floor().max(TEXT_SHRUNK) } else { size0 };
        let content_w = widest(size).min(max_w);
        let line = (size * 1.25).round();
        let box_w = (content_w + 2.0 * pad).round();
        // the height: the statistics, a gap, the rows that fit, the key line
        let top = (size * 0.5).round();
        let avail = (pen.h * style.bottom - top - 2.0 * pad).max(line * 6.0);
        let graph_h = (line * style.graph_lines).round();
        let fixed = line * (stats.len() as f32 + 2.5 + view.is_some() as u32 as f32) + graph_h;
        let visible = (((avail - fixed) / line).floor() as usize).clamp(3, rows.len().max(3)).min(rows.len());
        let sel = self.panel.sel.min(rows.len().saturating_sub(1));
        let first = first_row(self.panel.scroll.get(), sel, visible, rows.len());
        self.panel.scroll.set(first);
        let box_h = (fixed + line * visible as f32 + 2.0 * pad).round();
        let cutout = if style.touch { (self.touch_cutout(pen.w as u32).0 * CUTOUT_SHARE).round() } else { 0.0 };
        let (x0, y0) = (top.max(cutout), top);
        self.panel.right.set(x0 + box_w);

        pen.quad(out, x0, y0, box_w, box_h, SHADE);
        let (tx, mut ty) = (x0 + pad, y0 + pad);
        for (i, (t, c)) in stats.iter().enumerate() {
            pen.text(out, &pen.fit(t, size, content_w), tx, ty, size, *c);
            ty += line;
            if i == graph_after {
                self.panel_graph(pen, out, tx, ty + (line * 0.25).round(), content_w, graph_h, (size * 0.8).round());
                ty += (line * 0.5).round() + graph_h;
            }
        }
        ty += line * 0.5;
        if let Some(v) = &view {
            pen.text(out, v, tx, ty - line * 0.5, size, GREEN);
            ty += line;
        }
        for (i, r) in rows.iter().enumerate().skip(first).take(visible) {
            if i == sel {
                pen.quad(out, x0 + 2.0, ty - 1.0, box_w - 4.0, line, SELECTED);
            }
            panel_row(pen, out, r, i == sel, (tx, ty), size, content_w);
            ty += line;
        }
        // the key line; scroll marks and the selected row's note share it
        let tail = rows.get(sel).and_then(|r| r.idle.as_ref()).map_or(keys, |t| format!("* {t}"));
        pen.text(out, &pen.fit(&tail, size, content_w - size * 1.5), tx, ty + line * 0.25, size, GREY);
        let more = format!("{}{}", if first > 0 { "^" } else { "" }, if first + visible < rows.len() { "v" } else { "" });
        if !more.is_empty() {
            pen.text(out, &more, tx + content_w - pen.width(&more, size), ty + line * 0.25, size, GREY);
        }
    }

    /// The graph of the last frames' times, renewed every frame: one bar a frame, the newest on the right, with marks at 60 and 30 fps.
    fn panel_graph(&self, pen: &Pen, out: &mut Vec<Sprite>, x: f32, y: f32, w: f32, h: f32, size: f32) {
        let w = w.floor().max(1.0);
        let bar_w = (w / GRAPH_BARS).floor().max(1.0);
        let bars = (w / bar_w) as usize;
        pen.quad(out, x, y, w, h, [0.0, 0.0, 0.0, 0.45]);
        let bottom = y + h;
        for (k, (_, dt)) in self.panel.marks.iter().rev().take(bars).enumerate() {
            let (share, colour) = graph_bar(dt * 1000.0);
            let bar_h = (share * h).round().max(1.0);
            pen.quad(out, x + w - (k + 1) as f32 * bar_w, bottom - bar_h, bar_w, bar_h, colour);
        }
        for (mark, label) in [(GRAPH_60_MS, "16.7"), (GRAPH_30_MS, "33.3"), (GRAPH_MAX_MS, "50 ms")] {
            let my = (bottom - mark / GRAPH_MAX_MS * h).round();
            pen.quad(out, x, my, w, 1.0, [1.0, 1.0, 1.0, 0.4]);
            // (a low graph has no room for the middle mark's label)
            if mark != GRAPH_30_MS || Style::current().graph_lines >= Style::DESKTOP.graph_lines {
                pen.text(out, label, x + 2.0, my + 1.0, size, WHITE);
            }
        }
    }
}

/// A switch's row in `w` pixels: the name on the left, the level on the right.
fn panel_row(pen: &Pen, out: &mut Vec<Sprite>, r: &PanelRow, selected: bool, (x, y): (f32, f32), size: f32, w: f32) {
    let idle = r.idle.is_some();
    let colour = if selected { ORANGE } else if idle { GREY } else { WHITE };
    let level = if selected && !idle { format!("< {} >", r.level) } else { r.level.clone() };
    let lw = pen.width(&level, size);
    let name = pen.fit(&format!("{}{}", r.name, if idle { "*" } else { "" }), size, (w - lw - size).max(size));
    pen.text(out, &name, x, y, size, colour);
    pen.text(out, &level, x + w - lw, y, size, colour);
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The monitor's rate: whole hertz, two decimals for a fractional one, `-` when SDL does not say.
    #[test]
    fn refresh_rates_are_written_as_hertz() {
        assert_eq!(hz(Some(60.0), "Hz"), "60 Hz");
        assert_eq!(hz(Some(120.001), "Hz"), "120 Hz");
        assert_eq!(hz(Some(59.94), "Hz"), "59.94 Hz");
        assert_eq!(hz(None, "Hz"), "-");
    }

    /// A frame's bar: the height grows with the time and stops at the top; the colour says which mark the frame met, with a millisecond's
    /// grace for pacing jitter.
    #[test]
    fn a_bar_tells_the_frame_time() {
        assert_eq!(graph_bar(0.0), (0.0, GREEN));
        assert_eq!(graph_bar(25.0).0, 0.5);
        assert_eq!(graph_bar(500.0), (1.0, RED));
        assert_eq!(graph_bar(GRAPH_60_MS + 0.5).1, GREEN);
        assert_eq!(graph_bar(GRAPH_60_MS + 1.5).1, ORANGE);
        assert_eq!(graph_bar(GRAPH_30_MS + 0.5).1, ORANGE);
        assert_eq!(graph_bar(GRAPH_30_MS + 1.5).1, RED);
    }

    #[test]
    fn counts_read_short() {
        assert_eq!(count(999), "999");
        assert_eq!(count(12_345), "12.3k");
        assert_eq!(count(1_234_567), "1.23M");
        assert_eq!(ms(None), "-");
        assert_eq!(ms(Some(16.666)), "16.7");
    }

    /// The list stands still while the selection moves inside it.
    #[test]
    fn the_list_scrolls_only_at_its_ends() {
        assert_eq!([first_row(0, 3, 10, 50), first_row(0, 10, 10, 50), first_row(5, 8, 10, 50), first_row(5, 4, 10, 50), first_row(45, 49, 10, 50)], [0, 1, 5, 4, 40]);
        assert_eq!(first_row(3, 0, 10, 4), 0);
    }
}
