//! PORT-DEVIATION D63 (`RE/notes/PORT-DEVIATIONS.md`): the race panel and the message of the enhancements' key (`0`). **Not the original's** - `nfs5.exe` has
//! neither. Render-side and UI only: nothing here is read by the simulation, a replay or the network.
//!
//! * **The panel** (`` ` `` opens and closes it in a race, a replay or photo mode): a compact box on the left edge with the frame
//!   statistics (the frames drawn, the frames the screen showed where the backend tells, the present mode and the monitor's refresh rate:
//!   `nfs_renderer::present_stats`) and a graph of the last frames' times at the top and the switches of the enhanced game below (`nfs_renderer::ENHANCEMENT_REGISTRY`), `[` / `]` select a row and
//!   `,` / `.` step its level through [`App::enh_step`] - the very path of the tab: the renderer takes it at once and
//!   `enhancements.json` keeps it. Closed at every race start, its state is never saved.
//! * **The message** (`0`, `App::enh_key`; it was F12 until F12 went to the original's `I_HORIZON`): for two seconds, in host time, near the top centre: whether the enhancements are on or off after the press.
//!
//! The keys are physical key codes (they work on any layout). They are read before the game's bindings: `` ` `` is taken even if the
//! player bound it in the controls screen, the other four only while the panel is open (a binding on them works with it closed).
//! A key's release always goes on to the input, so a key held when the panel took its press is not left held. Nothing is counted,
//! timed or drawn while the panel is closed and no message is up (the renderer's draw counters and GPU timestamps are on only
//! while it is open: `nfs_renderer::live_set`).
//!
//! **TEST GLUE** (not the original's): `NFS_RACE_PANEL=<tick>:<op>[,...]` (ops `open`, `close`, `row+`, `row-`, `lvl+`, `lvl-`, `enh`
//! (the enhancements' key), `<token>:<delta>` to step a row by its token, e.g. `E1:+1`) runs the panel's actions at game ticks, and
//! the `NFS_RACE_KEYS` tokens `bq`, `lb`, `rb`, `comma`, `period`, `0` press its keys (`photo.rs`).

use crate::*;
use nfs_game::enhanced;
use nfs_renderer::{ENHANCEMENT_REGISTRY as REGISTRY, EnhancementSwitch};
use std::collections::VecDeque;
use nfs_window::keyboard::KeyCode;

mod draw;
use draw::Style;

/// How long the enhancements key's message stays up.
const TOAST: Duration = Duration::from_secs(2);
/// Frames kept for the statistics (about ten seconds at 60 fps).
const RING: usize = 720;
/// How often the numbers on the panel are renewed.
const REFRESH: Duration = Duration::from_millis(250);

/// One line of the rows' list.
#[derive(Debug, Clone, PartialEq)]
pub(crate) struct PanelRow {
    pub name: String,
    pub level: String,
    /// the row is on but a row it needs is off: it does nothing now (the note says what it needs)
    pub idle: Option<String>,
}

/// The numbers at the top of the panel, renewed four times a second.
#[derive(Debug, Clone, Default)]
struct Numbers {
    /// the frames the game drew in the last second
    fps: Option<f32>,
    /// the frames the screen showed in the last second, where the backend tells (`nfs_renderer::present_stats`)
    shown_fps: Option<f32>,
    /// the present mode in effect
    present_mode: Option<&'static str>,
    /// the refresh rate of the monitor the window is on
    refresh_hz: Option<f32>,
    avg_ms: Option<f32>,
    worst_ms: Option<f32>,
    low1: Option<f32>,
    tps: Option<f32>,
    draws: u32,
    tris: u64,
    gpu_total: Option<f64>,
    gpu_top: Vec<(String, f64)>,
}

#[derive(Debug, Clone, Copy, PartialEq)]
enum Op {
    Open,
    Close,
    Row(i32),
    Level(i32),
    /// the enhancements' key (`enh_toggle_all`)
    Enh,
    Token(&'static str, i32),
}

/// A row changed by the panel whose cost is being watched: the slowest frame in the second after it.
struct Hitch {
    token: &'static str,
    level: u8,
    step_ms: f32,
    since: Instant,
    worst: f32,
    frames: u32,
}

#[derive(Default)]
pub(crate) struct RacePanel {
    pub(crate) open: bool,
    sel: usize,
    /// the first row of the list as last drawn
    scroll: std::cell::Cell<usize>,
    /// the box's right edge as last drawn (pixels): the touch screen's buttons stand against it
    pub(super) right: std::cell::Cell<f32>,
    pub(super) font: Option<BitmapFont>,
    font_tried: bool,
    pub(super) white: Option<TextureId>,
    /// `(when, seconds since the frame before)` of the last frames drawn with the panel open
    marks: VecDeque<(Instant, f32)>,
    last: Option<Instant>,
    tick_mark: Option<(Instant, u64)>,
    tps: Option<f32>,
    shown: Numbers,
    shown_at: Option<Instant>,
    pub(super) toast: Option<(String, Instant)>,
    script: Option<Vec<(u64, Op)>>,
    script_at: usize,
    hitch: Option<Hitch>,
}

/// What the panel does with a key event.
#[derive(Debug, Clone, Copy, PartialEq)]
enum Route {
    /// not the panel's: on to photo mode, the game's bindings and the input
    Pass,
    Toggle,
    Move(i32),
    Step(i32),
    /// taken and ignored (an auto-repeat of a key that acts once)
    Take,
}

/// The panel's key rules. A release is never taken (a key held when the panel took its press must not stay held in the input);
/// `` ` `` always works where the panel is usable, the other four only while it is open; `[` `]` repeat, the rest act once.
fn route(code: KeyCode, pressed: bool, repeat: bool, usable: bool, open: bool) -> Route {
    if !pressed || !usable {
        return Route::Pass;
    }
    match code {
        KeyCode::Backquote if repeat => Route::Take,
        KeyCode::Backquote => Route::Toggle,
        _ if !open => Route::Pass,
        KeyCode::BracketLeft => Route::Move(-1),
        KeyCode::BracketRight => Route::Move(1),
        KeyCode::Comma | KeyCode::Period if repeat => Route::Take,
        KeyCode::Comma => Route::Step(-1),
        KeyCode::Period => Route::Step(1),
        _ => Route::Pass,
    }
}

/// The pixel-space drawing of the panel: whole pixels of the render target, one font.
pub(super) struct Pen<'a> {
    pub(super) font: &'a BitmapFont,
    pub(super) white: TextureId,
    pub(super) w: f32,
    pub(super) h: f32,
}

impl Pen<'_> {
    pub(super) fn quad(&self, out: &mut Vec<Sprite>, x: f32, y: f32, w: f32, h: f32, color: [f32; 4]) {
        out.push(Sprite {
            texture: self.white,
            pos: [x / self.w, y / self.h],
            size: [w / self.h, h / self.h],
            uv_min: [0.0, 0.0],
            uv_max: [1.0, 1.0],
            color,
            rotation: 0.0,
            pivot: [0.0, 0.0],
            tri: None,
            corner_colors: None,
            depth: None,
        });
    }

    /// The width of `s` drawn `size` pixels tall.
    pub(super) fn width(&self, s: &str, size: f32) -> f32 {
        self.font.measure(s).0 * size / self.font.line_px()
    }

    /// `s` with its top-left at `(x, y)`; returns its width.
    pub(super) fn text(&self, out: &mut Vec<Sprite>, s: &str, x: f32, y: f32, size: f32, color: [f32; 4]) -> f32 {
        let scale = size / self.font.line_px();
        let (glyphs, adv) = self.font.place(s);
        for g in &glyphs {
            out.push(Sprite {
                texture: self.font.texture(),
                pos: [(x + g.x * scale).round() / self.w, (y + g.y * scale).round() / self.h],
                size: [(g.w * scale).round().max(1.0) / self.h, (g.h * scale).round().max(1.0) / self.h],
                uv_min: g.uv_min,
                uv_max: g.uv_max,
                color,
                rotation: 0.0,
                pivot: [0.0, 0.0],
                tri: None,
                corner_colors: None,
                depth: None,
            });
        }
        adv * scale
    }

    /// `s` cut from the end until it is no wider than `max`.
    fn fit(&self, s: &str, size: f32, max: f32) -> String {
        let mut t: String = s.to_string();
        while !t.is_empty() && self.width(&t, size) > max {
            t.pop();
        }
        t
    }
}

const WHITE: [f32; 4] = [1.0, 1.0, 1.0, 1.0];
const GREY: [f32; 4] = [0.62, 0.62, 0.62, 1.0];
const ORANGE: [f32; 4] = [0.98, 0.70, 0.0, 1.0];
const GREEN: [f32; 4] = [0.55, 0.9, 0.55, 1.0];
const RED: [f32; 4] = [0.95, 0.25, 0.2, 1.0];

impl App {
    fn ru(&self) -> bool {
        nfs_game::photo::is_russian(&self.fe.strings)
    }

    /// A port string in the install's language, as the game's fonts draw it.
    pub(super) fn panel_str(&self, en: &str, ru: &str) -> String {
        nfs_game::photo::as_game_text(if self.ru() { ru } else { en })
    }

    /// The panel works where there is a race (a replay and photo mode included), never in the front end.
    fn panel_available(&self) -> bool {
        self.vehicle.is_some() && self.intro.is_none() && self.enh_mode != enhanced::Mode::HardOriginal
    }

    /// A race starts: the panel is closed (and its script starts over).
    pub(crate) fn panel_close(&mut self) {
        if self.panel.open {
            nfs_renderer::live_set(false);
        }
        self.panel.open = false;
        self.panel.script_at = 0;
        self.panel.hitch = None;
    }

    pub(crate) fn panel_set_open(&mut self, open: bool) {
        if self.panel.open == open {
            return;
        }
        self.panel.open = open;
        self.panel.marks.clear();
        self.panel.last = None;
        self.panel.tick_mark = None;
        self.panel.tps = None;
        self.panel.shown_at = None;
        self.panel.shown = Numbers::default();
        nfs_renderer::live_set(open);
        tracing::info!(open, "race panel (D63)");
    }

    /// A keyboard event of the window, before the game's bindings and before photo mode: `true` = the panel took it.
    pub(crate) fn panel_key_event(&mut self, ev: &nfs_window::event::KeyEvent) -> bool {
        let nfs_window::keyboard::PhysicalKey::Code(code) = ev.physical_key else { return false };
        self.panel_key_code(code, ev.state == ElementState::Pressed, ev.repeat)
    }

    /// [`Self::panel_key_event`] after the key decode (the scripted `NFS_RACE_KEYS` glue calls this one).
    pub(crate) fn panel_key_code(&mut self, code: KeyCode, pressed: bool, repeat: bool) -> bool {
        let usable = self.panel_available() && !self.replay_save.up;
        match route(code, pressed, repeat, usable, self.panel.open) {
            Route::Pass => return false,
            Route::Toggle => self.panel_set_open(!self.panel.open),
            Route::Move(d) => self.panel_move(d),
            Route::Step(d) => self.panel_step(d),
            Route::Take => {}
        }
        true
    }

    pub(crate) fn panel_move(&mut self, d: i32) {
        let n = REGISTRY.len() as i32;
        self.panel.sel = (self.panel.sel as i32 + d).rem_euclid(n.max(1)) as usize;
    }

    pub(crate) fn panel_step(&mut self, d: i32) {
        let Some(e) = REGISTRY.get(self.panel.sel) else { return };
        self.panel_hitch_log();
        let t0 = Instant::now();
        // a step during the original-look view (the `0` key) moves the player's own set, not the all-off one the view shows: the set is never lost to a stray key
        if let Some(own) = self.enh_stash.take() {
            self.enh_set(own, false);
        }
        self.enh_step(&format!("{}{}", enhanced::ACCESSOR_PREFIX, e.token), d);
        let level = self.enh.level(EnhancementSwitch(self.panel.sel as u8));
        self.panel.hitch = Some(Hitch { token: e.token, level, step_ms: t0.elapsed().as_secs_f32() * 1000.0, since: Instant::now(), worst: 0.0, frames: 0 });
    }

    /// The rows of the list, in the install's language: one function so that more rows (the registry's next ones) need nothing else.
    pub(crate) fn panel_rows(&self) -> Vec<PanelRow> {
        let l = self.ru() as usize;
        let s = self.enh;
        REGISTRY
            .iter()
            .enumerate()
            .map(|(i, e)| {
                let level = e.levels.get(s.shown_level(EnhancementSwitch(i as u8)) as usize).map_or("", |c| c[l]);
                let idle = s.blocked(EnhancementSwitch(i as u8)).map(|b| nfs_game::photo::as_game_text(&enhanced::reason_text(&nfs_renderer::ENHANCEMENT_DEPENDS[b.dep], b.by, l == 1)));
                PanelRow { name: nfs_game::photo::as_game_text(e.name[l]), level: nfs_game::photo::as_game_text(level), idle }
            })
            .collect()
    }

    /// The enhancements key's message: what the press did.
    pub(crate) fn panel_toast(&mut self, on: bool, nothing_to_compare: bool) {
        let t = match (on, nothing_to_compare) {
            (true, _) => self.panel_str("enhancements on", "улучшения вкл"),
            (false, false) => self.panel_str("enhancements off", "улучшения выкл"),
            (false, true) => self.panel_str("enhancements off (every row is off)", "улучшения выкл (все строки выключены)"),
        };
        self.panel.toast = Some((t, Instant::now()));
    }

    /// Once a frame, first thing: the frame time of the panel's statistics and the watch on a changed row.
    pub(crate) fn panel_frame_mark(&mut self) {
        if !self.panel.open {
            return;
        }
        let now = Instant::now();
        if let Some(prev) = self.panel.last {
            let dt = now.duration_since(prev).as_secs_f32();
            self.panel.marks.push_back((now, dt));
            while self.panel.marks.len() > RING {
                self.panel.marks.pop_front();
            }
            if let Some(h) = self.panel.hitch.as_mut() {
                h.worst = h.worst.max(dt);
                h.frames += 1;
            }
        }
        self.panel.last = Some(now);
        if self.panel.hitch.as_ref().is_some_and(|h| h.since.elapsed() >= Duration::from_millis(1500)) {
            self.panel_hitch_log();
        }
    }

    /// Report the watch on the last changed row: the step's own time and the slowest frame after it.
    fn panel_hitch_log(&mut self) {
        if let Some(h) = self.panel.hitch.take() {
            tracing::info!(row = h.token, level = h.level, step_ms = h.step_ms, worst_frame_ms = h.worst * 1000.0, frames = h.frames, "race panel: a row changed (D63)");
        }
    }

    fn panel_numbers(&mut self) {
        let now = Instant::now();
        if self.panel.shown_at.is_some_and(|t| now.duration_since(t) < REFRESH) {
            return;
        }
        self.panel.shown_at = Some(now);
        let p = &self.panel;
        let second: Vec<f32> = p.marks.iter().filter(|(t, _)| now.duration_since(*t) <= Duration::from_secs(1)).map(|(_, d)| *d).collect();
        let mut n = Numbers::default();
        if second.len() >= 2 {
            // frames over the time they took (a plain count of the second reads one high or low as its edge falls: 121 at 120 Hz), the
            // way the frames shown are counted (`nfs_renderer::present_stats`)
            let span: f32 = second.iter().sum();
            n.fps = Some(if span > 0.0 { second.len() as f32 / span } else { second.len() as f32 });
            n.avg_ms = Some(second.iter().sum::<f32>() / second.len() as f32 * 1000.0);
            n.worst_ms = Some(second.iter().cloned().fold(0.0, f32::max) * 1000.0);
        }
        // 1 % low: the mean of the slowest hundredth of the last ~10 s of frames (needs a hundred of them to mean anything)
        if p.marks.len() >= 100 {
            let mut all: Vec<f32> = p.marks.iter().map(|(_, d)| *d).collect();
            all.sort_by(|a, b| b.total_cmp(a));
            let k = (all.len() / 100).max(1);
            let mean = all[..k].iter().sum::<f32>() / k as f32;
            if mean > 0.0 {
                n.low1 = Some(1.0 / mean);
            }
        }
        // game ticks a second over the last second or more
        match self.panel.tick_mark {
            Some((t0, k0)) if now.duration_since(t0) >= Duration::from_secs(1) => {
                self.panel.tps = Some((self.tick.saturating_sub(k0)) as f32 / now.duration_since(t0).as_secs_f32());
                self.panel.tick_mark = Some((now, self.tick));
            }
            None => self.panel.tick_mark = Some((now, self.tick)),
            _ => {}
        }
        n.tps = self.panel.tps;
        let present = nfs_renderer::present_stats();
        n.shown_fps = present.shown_fps;
        n.present_mode = present.mode.map(nfs_renderer::present_mode_name);
        n.refresh_hz = self.window.as_ref().and_then(|w| w.current_monitor()).and_then(|m| m.refresh_rate_millihertz()).map(|mhz| mhz as f32 / 1000.0).filter(|hz| *hz >= 1.0);
        let live = nfs_renderer::live_stats();
        n.draws = live.draws;
        n.tris = live.tris;
        n.gpu_total = live.gpu_total_ms;
        let mut top = live.gpu_passes;
        top.sort_by(|a, b| b.1.total_cmp(&a.1));
        top.truncate(3);
        n.gpu_top = top;
        tracing::debug!(fps = ?n.fps, shown_fps = ?n.shown_fps, shown_from = ?present.source, dropped = present.dropped, reports = ?present.reports, mode = ?n.present_mode, refresh_hz = ?n.refresh_hz, avg_ms = ?n.avg_ms, worst_ms = ?n.worst_ms, low1 = ?n.low1, tps = ?n.tps, gpu_ms = ?n.gpu_total, draws = n.draws, tris = n.tris, top = ?n.gpu_top, "race panel numbers");
        self.panel.shown = n;
    }

    /// Load the panel's font once, when something is to be drawn.
    pub(super) fn panel_font_ready(&mut self) {
        if self.panel.font.is_some() || self.panel.font_tried {
            return;
        }
        let Some(r) = self.renderer.as_mut() else { return };
        self.panel.font_tried = true;
        // ISS36-VRAM-LEAK: loaded once for the whole run, not a race's (`gpu_owned.rs`)
        r.capture_barrier();
        self.panel.white = Some(r.upload_texture(&TextureData::single(1, 1, vec![255, 255, 255, 255])));
        let dir = self.paths.game_data().join("DashHud");
        self.panel.font = GamePaths::find_file(&dir, "UniversC12b.ffn")
            .and_then(|p| std::fs::read(p).ok())
            .and_then(|d| nfs_formats::fnt::Font::parse(&d).ok())
            .map(|f| BitmapFont::upload(r, f));
        r.capture_end();
        if self.panel.font.is_none() {
            tracing::warn!("race panel: UniversC12b.ffn not found, no text");
        }
    }

    fn toast_alive(&self) -> bool {
        self.panel.toast.as_ref().is_some_and(|(_, t)| self.glue.shot_target.is_some() || t.elapsed() < TOAST)
    }

    /// Append the panel and the message to the scene's sprites (after everything else, so photo mode's still cuts them off).
    pub(crate) fn panel_overlay(&mut self) {
        if !self.toast_alive() {
            self.panel.toast = None;
        }
        let open = self.panel.open && self.panel_available();
        if self.panel.open && !open {
            self.panel_close();
        }
        if !open && self.panel.toast.is_none() {
            return;
        }
        self.panel_font_ready();
        if open {
            self.panel_numbers();
        }
        // the window's pixels (a scripted still: its own size)
        let (w, h, _) = self.hud_geometry();
        let (Some(font), Some(white)) = (self.panel.font.as_ref(), self.panel.white) else { return };
        let pen = Pen { font, white, w: w as f32, h: h as f32 };
        let mut out = Vec::new();
        let size = Style::current().text_size(h as f32);
        if let Some((t, _)) = &self.panel.toast {
            let ts = (size * 1.35).round();
            let tw = pen.width(t, ts);
            let (bw, bh) = (tw + ts * 1.2, ts * 1.6);
            let (x, y) = (((w as f32 - bw) / 2.0).round(), (h as f32 * 0.05).round());
            pen.quad(&mut out, x, y, bw, bh, [0.0, 0.0, 0.0, 0.6]);
            pen.text(&mut out, t, (x + ts * 0.6).round(), (y + ts * 0.3).round(), ts, WHITE);
        }
        if open {
            self.panel_draw(&pen, &mut out, size);
        }
        self.scene.sprites.extend(out);
    }

    // ---- TEST GLUE ----

    fn panel_parse_script() -> Vec<(u64, Op)> {
        let Some(spec) = nfs_game::config::cfg().nfs_race_panel.as_str() else { return Vec::new() };
        let mut v: Vec<(u64, Op)> = spec
            .split(',')
            .filter_map(|e| {
                let (t, op) = e.trim().split_once(':')?;
                let t = t.trim().parse::<u64>().ok()?;
                let op = op.trim();
                let op = match op {
                    "open" => Op::Open,
                    "close" => Op::Close,
                    "row+" => Op::Row(1),
                    "row-" => Op::Row(-1),
                    "lvl+" => Op::Level(1),
                    "lvl-" => Op::Level(-1),
                    "enh" => Op::Enh,
                    other => {
                        let (tok, d) = other.split_once(':')?;
                        let tok = REGISTRY.iter().find(|e| e.token.eq_ignore_ascii_case(tok.trim()))?.token;
                        Op::Token(tok, d.trim().parse().ok()?)
                    }
                };
                Some((t, op))
            })
            .collect();
        v.sort_by_key(|(t, _)| *t);
        v
    }

    /// **TEST GLUE** `NFS_RACE_PANEL`: the actions whose tick has come. Called from the scene build and from the scripted run's loop.
    pub(crate) fn panel_script_step(&mut self) {
        if !nfs_game::config::cfg().nfs_race_panel.is_set() || self.vehicle.is_none() {
            return;
        }
        if self.panel.script.is_none() {
            self.panel.script = Some(Self::panel_parse_script());
        }
        while let Some(&(t, op)) = self.panel.script.as_ref().and_then(|s| s.get(self.panel.script_at)) {
            if t > self.tick {
                break;
            }
            self.panel.script_at += 1;
            match op {
                Op::Open => self.panel_set_open(true),
                Op::Close => self.panel_set_open(false),
                Op::Row(d) => self.panel_move(d),
                Op::Level(d) => self.panel_step(d),
                Op::Enh => self.enh_toggle_all(),
                Op::Token(tok, d) => {
                    self.enh_step(&format!("{}{tok}", enhanced::ACCESSOR_PREFIX), d);
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The panel's rows are the registry's, each with a caption and a level caption in both languages.
    #[test]
    fn every_registry_row_has_text() {
        for e in REGISTRY {
            assert!(!e.name[0].is_empty() && !e.name[1].is_empty());
            assert!(e.levels.iter().all(|l| !l[0].is_empty() && !l[1].is_empty()));
        }
    }

    /// Keys: only the five are the panel's; releases and everything else go on; closed, only the backquote is taken.
    #[test]
    fn the_panel_takes_only_its_keys() {
        use KeyCode::*;
        for k in [KeyA, ArrowUp, Space, F12, Escape, KeyK, F11, Digit1, Digit0, Tab, Enter, Slash] {
            for (usable, open) in [(true, true), (true, false), (false, false)] {
                assert_eq!(route(k, true, false, usable, open), Route::Pass, "{k:?}");
            }
        }
        // closed: the backquote only
        assert_eq!(route(Backquote, true, false, true, false), Route::Toggle);
        for k in [BracketLeft, BracketRight, Comma, Period] {
            assert_eq!(route(k, true, false, true, false), Route::Pass);
        }
        // open
        assert_eq!(route(Backquote, true, false, true, true), Route::Toggle);
        assert_eq!(route(BracketLeft, true, false, true, true), Route::Move(-1));
        assert_eq!(route(BracketRight, true, true, true, true), Route::Move(1));
        assert_eq!(route(Comma, true, false, true, true), Route::Step(-1));
        assert_eq!(route(Period, true, false, true, true), Route::Step(1));
        assert_eq!(route(Period, true, true, true, true), Route::Take);
        assert_eq!(route(Backquote, true, true, true, true), Route::Take);
        // a release never: the input must see it
        for k in [Backquote, BracketLeft, BracketRight, Comma, Period] {
            assert_eq!(route(k, false, false, true, true), Route::Pass);
            // and not usable (the front end, a typed name): nothing is taken
            assert_eq!(route(k, true, false, false, true), Route::Pass);
        }
    }
}
