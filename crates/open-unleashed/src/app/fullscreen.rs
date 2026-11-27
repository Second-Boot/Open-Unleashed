//! **PORT-DEVIATION D67** (PLATFORM GLUE): the window's full screen. The original runs full screen in an exclusive display mode
//! (the shipped `nfs5.ini` has `WindowedMode=0`; the window is `WS_POPUP` with the full-screen byte `[win+0x461]`, 0x53BB1D, and
//! `SetMode` 0x467FC0 switches the display). The port is **borderless desktop full screen** (the window covers its display at the
//! desktop's own mode; no mode switch, SDL's full-screen mode NULL), toggled by **Alt+Enter** — on macOS also the system's own
//! control (Cmd+Ctrl+F, the green button), which SDL reports the same way — and remembered in the port's own `display.json`
//! beside `enhancements.json` (never in the original's `.sav`). The first start (no file) is full screen, as the shipped
//! `WindowedMode=0` is. A scripted run (`NFS_NO_FOCUS`) is never full screen and never writes the file: its hidden window keeps
//! the size the goldens are made at.
//!
//! **PORT-DEVIATION D11**: the same file keeps `Graphics.Resolutions`' pick as a size (`race_mode`, version 2). The original
//! keeps the row index in the profile's `.sav` (0x4B8D70 / 0x4B8E00, `this+0x34` = 1: a `u32` selection), which means nothing
//! on the port's per-display list; a start re-finds the row by its size ([`pick_row`]) and commits it as the original's `.sav`
//! load does (`App::restore_race_mode`). A scripted run neither reads nor writes it.

use crate::*;

/// The port's display settings file (`NFS5_SAVE_DIR` when set, else the port's data dir), beside `enhancements.json`.
pub(crate) fn settings_path() -> std::path::PathBuf {
    nfs_game::config::save_root().join("display.json")
}

/// `display.json`'s contents: the full-screen choice (D67) and the race's mode (D11: `Graphics.Resolutions`' pick, kept as its
/// size). Version 2 is `{"version": 2, "fullscreen": true, "race_mode": "1920x1080x32"}`; version 1 carries `fullscreen` alone
/// and reads the same way (no race mode). A key that is missing or unreadable is no choice.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) struct DisplayFile {
    pub(crate) fullscreen: Option<bool>,
    /// width, height and depth of the picked row (the depth is the row's own column, cosmetic: D11)
    pub(crate) race_mode: Option<(u32, u32, u32)>,
}

/// The text after `"key":` (whitespace allowed around the colon).
fn value_after<'a>(text: &'a str, key: &str) -> Option<&'a str> {
    let quoted = format!("\"{key}\"");
    let at = text.find(&quoted)?;
    Some(text[at + quoted.len()..].trim_start().strip_prefix(':')?.trim_start())
}

/// `"WxH"` or `"WxHxD"` (depth 32 when left out); `None` for a zero or unreadable size.
fn parse_mode(v: &str) -> Option<(u32, u32, u32)> {
    let body = v.strip_prefix('"')?;
    let body = &body[..body.find('"')?];
    let mut it = body.split('x').map(|t| t.trim().parse::<u32>().ok());
    let (w, h) = (it.next()??, it.next()??);
    let d = match it.next() {
        Some(d) => d?,
        None => 32,
    };
    (w > 0 && h > 0 && it.next().is_none()).then_some((w, h, d))
}

/// The whole file, either version.
pub(crate) fn parse_file(text: &str) -> DisplayFile {
    let fullscreen = value_after(text, "fullscreen").and_then(|r| {
        if r.starts_with("true") {
            Some(true)
        } else if r.starts_with("false") {
            Some(false)
        } else {
            None
        }
    });
    DisplayFile { fullscreen, race_mode: value_after(text, "race_mode").and_then(parse_mode) }
}

/// The file's text (version 2; a choice not made is left out).
pub(crate) fn file_text(f: DisplayFile) -> String {
    let mut lines = vec!["  \"version\": 2".to_string()];
    if let Some(on) = f.fullscreen {
        lines.push(format!("  \"fullscreen\": {on}"));
    }
    if let Some((w, h, d)) = f.race_mode {
        lines.push(format!("  \"race_mode\": \"{w}x{h}x{d}\""));
    }
    format!("{{\n{}\n}}\n", lines.join(",\n"))
}

fn read_file() -> DisplayFile {
    std::fs::read_to_string(settings_path()).map(|t| parse_file(&t)).unwrap_or_default()
}

/// TEST GLUE: whether `NFS_FULLSCREEN_TEST` carries the token.
fn test_token(tok: &str) -> bool {
    nfs_game::config::cfg().nfs_fullscreen_test.as_str().is_some_and(|s| s.split(',').any(|t| t.trim() == tok))
}

/// Whether the window starts full screen: never for a scripted run; else the stored choice, full screen when there is none.
pub(crate) fn start_fullscreen() -> bool {
    if NO_FOCUS.load(std::sync::atomic::Ordering::Relaxed) {
        // TEST GLUE: `NFS_FULLSCREEN_TEST=start,...` starts a scripted window full screen (the first start's path)
        return test_token("start");
    }
    let stored = read_file().fullscreen;
    tracing::info!(stored = ?stored, path = %settings_path().display(), "full screen at start (D67: no choice stored = full screen)");
    stored.unwrap_or(true)
}

/// The race's mode the last pick stored (D11). `None` for a scripted run (its race keeps the window's size, the goldens'),
/// unless TEST GLUE `NFS_FULLSCREEN_TEST=stored` has it read the file as a played start does.
pub(crate) fn stored_race_mode() -> Option<(u32, u32, u32)> {
    if NO_FOCUS.load(std::sync::atomic::Ordering::Relaxed) && !test_token("stored") {
        return None;
    }
    read_file().race_mode
}

/// Write one change into the file and keep the other value (best effort: a read-only data dir loses it, not the game). Never
/// for a scripted run.
fn update(change: impl FnOnce(&mut DisplayFile)) {
    if NO_FOCUS.load(std::sync::atomic::Ordering::Relaxed) {
        return;
    }
    let path = settings_path();
    let text = std::fs::read_to_string(&path).ok();
    let old = text.as_deref().map(parse_file).unwrap_or_default();
    let mut new = old;
    change(&mut new);
    if new == old && text.is_some() {
        return;
    }
    let r = path.parent().map_or(Ok(()), std::fs::create_dir_all).and_then(|()| std::fs::write(&path, file_text(new)));
    if let Err(e) = r {
        tracing::warn!(path = %path.display(), error = %e, "display.json not saved");
    }
}

/// Remember the full-screen choice.
fn store(fullscreen: bool) {
    update(|f| f.fullscreen = Some(fullscreen));
}

/// Remember `Graphics.Resolutions`' pick as its size (D11: a row index means nothing on another display or machine).
pub(crate) fn store_race_mode(mode: (u32, u32, u32)) {
    update(|f| f.race_mode = Some(mode));
}

/// The row of `modes` ([`App::resolution_list`], sorted ascending) for a stored size: the row of the same width, height and
/// depth, else of the same width and height. **APPROXIMATION** (the original keeps the row index in the `.sav` and its load
/// only clamps it into the list, 0x4BC480 → 0x4BC240; it has no rule for a size): else the last row no wider and no taller than
/// the stored size, else row 0 — the original's default row (the constructor 0x4B8990 sets 0x4BC240(0), and 0x4BC710 fills
/// the list without a new pick).
pub(crate) fn pick_row(modes: &[(u32, u32, u32)], (w, h, d): (u32, u32, u32)) -> usize {
    modes
        .iter()
        .position(|m| *m == (w, h, d))
        .or_else(|| modes.iter().position(|m| (m.0, m.1) == (w, h)))
        .or_else(|| modes.iter().rposition(|m| m.0 <= w && m.1 <= h))
        .unwrap_or(0)
}

impl App {
    /// The window, during the movies too (the intro holds it while it plays).
    pub(crate) fn any_window(&self) -> Option<&Arc<Window>> {
        self.window.as_ref().or(self.intro.as_ref().map(|r| &r.window))
    }

    /// The window's first focus after a start that asked for full screen: logged with the window's state.
    pub(crate) fn start_when_focused(&mut self) {
        if let Some(w) = self.any_window()
            && self.fullscreen_start_pending
        {
            tracing::info!(state = w.fullscreen_state().as_str(), "full screen at start: first focus (D67)");
        }
    }

    /// The start's full screen until the system has entered it: macOS drops a Space full-screen request made while the window
    /// is still coming on screen, with no event (the request at creation can be lost and one 3 s later taken), so a
    /// window not full screen yet is asked again every 0.5 s for 5 s, each ask logged with SDL's / AppKit's state. The enter
    /// event ([`Self::fullscreen_changed`]) or the player leaving it ends the watch; the start-up movies wait for it
    /// (`IntroRun::hold`).
    pub(crate) fn start_watch_step(&mut self) {
        if !self.fullscreen_start_pending {
            return;
        }
        let t0 = START_AT.with(|s| *s.borrow_mut().get_or_insert_with(std::time::Instant::now));
        let now = t0.elapsed().as_secs_f32();
        let Some(w) = self.any_window().cloned() else { return };
        let due = START_MARK.with(|m| {
            let next = m.get() + 0.5;
            (next <= now).then(|| m.set(next)).map(|()| next)
        });
        let Some(at) = due else { return };
        if w.is_fullscreen() {
            return;
        }
        if at > 5.0 {
            tracing::warn!(state = w.fullscreen_state().as_str(), "full screen at start: not entered in 5 s, left as a window (D67)");
            self.fullscreen_start_pending = false;
            return;
        }
        let ok = w.set_fullscreen(true);
        tracing::info!(at_s = at, ok, state = w.fullscreen_state().as_str(), "full screen at start: not entered yet, asked again (D67)");
    }

    /// **Alt+Enter** (either Alt, either Enter; no Ctrl / Cmd): full screen on <-> off. `true` = the key was this one (taken:
    /// neither the menus nor the race see it).
    pub(crate) fn fullscreen_key(&mut self, ev: &nfs_window::event::KeyEvent) -> bool {
        use nfs_window::keyboard::{KeyCode, PhysicalKey};
        let enter = matches!(ev.physical_key, PhysicalKey::Code(KeyCode::Enter | KeyCode::NumpadEnter));
        if !(enter && ev.modifiers.alt && !ev.modifiers.ctrl && !ev.modifiers.gui) {
            return false;
        }
        if ev.state == ElementState::Pressed && !ev.repeat
            && let Some(w) = self.any_window()
        {
            let on = !w.is_fullscreen();
            let ok = w.set_fullscreen(on);
            tracing::info!(on, ok, state = w.fullscreen_state().as_str(), "full screen key (D67)");
        }
        true
    }

    /// The window went full screen or back (Alt+Enter, or the system's own control): remember it. A race at a picked mode keeps
    /// its frame (D11: the same in a window and in full screen).
    pub(crate) fn fullscreen_changed(&mut self, on: bool) {
        let state = self.any_window().map(|w| w.fullscreen_state()).unwrap_or_default();
        tracing::info!(on, state = state.as_str(), "full screen (D67)");
        // entered (the start's watch is done) or left by the player (it asks no more)
        self.fullscreen_start_pending = false;
        store(on);
    }
}

/// TEST GLUE `NFS_FULLSCREEN_TEST`: the toggle times left (seconds after the first frame) and the clock's start.
struct TestScript {
    start: std::time::Instant,
    toggles: Vec<f32>,
}

thread_local! {
    /// The start's watch: its clock (first frame) and the last mark logged.
    static START_AT: std::cell::RefCell<Option<std::time::Instant>> = const { std::cell::RefCell::new(None) };
    static START_MARK: std::cell::Cell<f32> = const { std::cell::Cell::new(0.0) };
    static TEST: std::cell::RefCell<Option<TestScript>> = const { std::cell::RefCell::new(None) };
}

impl App {
    /// **TEST GLUE** `NFS_FULLSCREEN_TEST=<tok,tok,...>` (a scripted window, `NFS_DEMO=1` to see it): each number is a second
    /// after the first frame at which full screen flips through Alt+Enter's own path ([`Self::fullscreen_key`]); a `WxH` token
    /// is the race's mode as if `Graphics.Resolutions` had picked it (D11); `start` creates the window full screen
    /// ([`start_fullscreen`]); `stored` reads `display.json`'s race mode at start ([`stored_race_mode`]). Logs the window's
    /// pixel size at each flip. Nothing
    /// is stored (a scripted run).
    pub(crate) fn fullscreen_test_step(&mut self) {
        let Some(spec) = nfs_game::config::cfg().nfs_fullscreen_test.as_str() else { return };
        let first = TEST.with(|t| t.borrow().is_none());
        if first {
            let mut toggles = Vec::new();
            for tok in spec.split(',').map(str::trim) {
                if let Some((w, h)) = tok.split_once('x').and_then(|(w, h)| Some((w.parse::<u32>().ok()?, h.parse::<u32>().ok()?))) {
                    self.fe.resolution_race = Some((w, h));
                    tracing::info!(w, h, "NFS_FULLSCREEN_TEST: race mode");
                } else if let Ok(s) = tok.parse::<f32>() {
                    toggles.push(s);
                }
            }
            toggles.sort_by(f32::total_cmp);
            TEST.with(|t| *t.borrow_mut() = Some(TestScript { start: std::time::Instant::now(), toggles }));
            // a command-line race is set up before the first frame: it takes the mode now, as a race set up after a pick does
            if self.vehicle.is_some() && self.fe.resolution_race.is_some() {
                self.apply_race_mode();
            }
        }
        let due = TEST.with(|t| {
            let mut t = t.borrow_mut();
            let s = t.as_mut()?;
            let now = s.start.elapsed().as_secs_f32();
            (s.toggles.first().is_some_and(|&at| at <= now)).then(|| s.toggles.remove(0))
        });
        if due.is_some()
            && let Some(w) = self.any_window()
        {
            let on = !w.is_fullscreen();
            let px = w.inner_size();
            tracing::info!(on, pixels = format!("{}x{}", px.width, px.height).as_str(), "NFS_FULLSCREEN_TEST: full screen flip");
            if !w.set_fullscreen(on) {
                tracing::warn!(on, "full screen refused by SDL");
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_file_round_trips_and_a_bad_one_is_no_choice() {
        for f in [
            DisplayFile { fullscreen: Some(true), race_mode: None },
            DisplayFile { fullscreen: Some(false), race_mode: Some((1920, 1080, 32)) },
            DisplayFile { fullscreen: None, race_mode: Some((800, 600, 16)) },
            DisplayFile::default(),
        ] {
            assert_eq!(parse_file(&file_text(f)), f, "{}", file_text(f));
        }
        assert!(file_text(DisplayFile::default()).contains("\"version\": 2"));
        // version 1 (the full-screen choice alone) still reads
        let v1 = parse_file("{\n  \"version\": 1,\n  \"fullscreen\": false\n}\n");
        assert_eq!(v1, DisplayFile { fullscreen: Some(false), race_mode: None });
        assert_eq!(parse_file("{\"version\":1,\"fullscreen\" :false}").fullscreen, Some(false));
        assert_eq!(parse_file(""), DisplayFile::default());
        assert_eq!(parse_file("{\"fullscreen\": 1}").fullscreen, None);
        // a size without a depth is depth 32; zero, odd or extra parts are no choice
        assert_eq!(parse_file("{\"race_mode\": \"1280x720\"}").race_mode, Some((1280, 720, 32)));
        for bad in ["\"0x480\"", "\"640x\"", "\"640x480x32x1\"", "1280", "\"wide\"", "[1280, 720]"] {
            assert_eq!(parse_file(&format!("{{\"race_mode\": {bad}}}")).race_mode, None, "{bad}");
        }
    }

    #[test]
    fn a_stored_size_picks_its_row_or_the_nearest_smaller_one() {
        let modes = [(640, 480, 32), (800, 600, 16), (800, 600, 32), (1280, 720, 32), (1920, 1080, 32)];
        assert_eq!(pick_row(&modes, (800, 600, 32)), 2);
        assert_eq!(pick_row(&modes, (800, 600, 16)), 1);
        // the same size at another depth: that size's first row
        assert_eq!(pick_row(&modes, (1280, 720, 16)), 3);
        // a size this display does not list: the last row that fits inside it
        assert_eq!(pick_row(&modes, (1600, 900, 32)), 3);
        assert_eq!(pick_row(&modes, (2560, 1440, 32)), 4);
        // nothing fits: row 0, the original's default
        assert_eq!(pick_row(&modes, (320, 240, 32)), 0);
        assert_eq!(pick_row(&[], (640, 480, 32)), 0);
    }
}
