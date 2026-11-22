//! **PORT-DEVIATION D67** (PLATFORM GLUE): the window's full screen. The original runs full screen in an exclusive display mode
//! (the shipped `nfs5.ini` has `WindowedMode=0`; the window is `WS_POPUP` with the full-screen byte `[win+0x461]`, 0x53BB1D, and
//! `SetMode` 0x467FC0 switches the display). The port is **borderless desktop full screen** (the window covers its display at the
//! desktop's own mode; no mode switch, SDL's full-screen mode NULL), toggled by **Alt+Enter** — on macOS also the system's own
//! control (Cmd+Ctrl+F, the green button), which SDL reports the same way — and remembered in the port's own `display.json`
//! beside `enhancements.json` (never in the original's `.sav`). The first start (no file) is full screen, as the shipped
//! `WindowedMode=0` is. A scripted run (`NFS_NO_FOCUS`) is never full screen and never writes the file: its hidden window keeps
//! the size the goldens are made at.

use crate::*;

/// The port's display settings file (`NFS5_SAVE_DIR` when set, else the port's data dir), beside `enhancements.json`.
pub(crate) fn settings_path() -> std::path::PathBuf {
    nfs_game::config::save_root().join("display.json")
}

/// `display.json`'s full-screen choice: `{"version": 1, "fullscreen": true}`; `None` without a readable file.
pub(crate) fn parse(text: &str) -> Option<bool> {
    let at = text.find("\"fullscreen\"")?;
    let rest = text[at + "\"fullscreen\"".len()..].trim_start().strip_prefix(':')?.trim_start();
    if rest.starts_with("true") {
        Some(true)
    } else if rest.starts_with("false") {
        Some(false)
    } else {
        None
    }
}

/// The file's text for a choice.
pub(crate) fn file_text(fullscreen: bool) -> String {
    format!("{{\n  \"version\": 1,\n  \"fullscreen\": {fullscreen}\n}}\n")
}

/// Whether the window starts full screen: never for a scripted run; else the stored choice, full screen when there is none.
pub(crate) fn start_fullscreen() -> bool {
    if NO_FOCUS.load(std::sync::atomic::Ordering::Relaxed) {
        // TEST GLUE: `NFS_FULLSCREEN_TEST=start,...` starts a scripted window full screen (the first start's path)
        return nfs_game::config::cfg().nfs_fullscreen_test.as_str().is_some_and(|s| s.split(',').any(|t| t.trim() == "start"));
    }
    let stored = std::fs::read_to_string(settings_path()).ok().and_then(|t| parse(&t));
    tracing::info!(stored = ?stored, path = %settings_path().display(), "full screen at start (D67: no choice stored = full screen)");
    stored.unwrap_or(true)
}

/// Remember the choice (best effort: a read-only data dir loses it, not the game). Never for a scripted run.
fn store(fullscreen: bool) {
    if NO_FOCUS.load(std::sync::atomic::Ordering::Relaxed) {
        return;
    }
    let path = settings_path();
    if std::fs::read_to_string(&path).ok().and_then(|t| parse(&t)) == Some(fullscreen) {
        return;
    }
    let r = path.parent().map_or(Ok(()), std::fs::create_dir_all).and_then(|()| std::fs::write(&path, file_text(fullscreen)));
    if let Err(e) = r {
        tracing::warn!(path = %path.display(), error = %e, "display.json not saved");
    }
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

    /// The window went full screen or back (Alt+Enter, or the system's own control): remember it, and give a race at a picked
    /// mode its frame again (`apply_race_mode`).
    pub(crate) fn fullscreen_changed(&mut self, on: bool) {
        let state = self.any_window().map(|w| w.fullscreen_state()).unwrap_or_default();
        tracing::info!(on, state = state.as_str(), "full screen (D67)");
        // entered (the start's watch is done) or left by the player (it asks no more)
        self.fullscreen_start_pending = false;
        store(on);
        if self.vehicle.is_some() {
            self.apply_race_mode();
        }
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
    /// ([`start_fullscreen`]). Logs the window's pixel size at each flip. Nothing
    /// is stored (a scripted run).
    pub(crate) fn fullscreen_test_step(&mut self) {
        let Some(spec) = nfs_game::config::cfg().nfs_fullscreen_test.as_str() else { return };
        let first = TEST.with(|t| t.borrow().is_none());
        if first {
            let mut toggles = Vec::new();
            for tok in spec.split(',').map(str::trim) {
                if let Some((w, h)) = tok.split_once('x').and_then(|(w, h)| Some((w.parse::<u32>().ok()?, h.parse::<u32>().ok()?))) {
                    self.fe.resolution_race = Some(((w, h), None));
                    tracing::info!(w, h, "NFS_FULLSCREEN_TEST: race mode");
                } else if let Ok(s) = tok.parse::<f32>() {
                    toggles.push(s);
                }
            }
            toggles.sort_by(f32::total_cmp);
            TEST.with(|t| *t.borrow_mut() = Some(TestScript { start: std::time::Instant::now(), toggles }));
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
        assert_eq!(parse(&file_text(true)), Some(true));
        assert_eq!(parse(&file_text(false)), Some(false));
        assert_eq!(parse("{\"version\":1,\"fullscreen\" :false}"), Some(false));
        assert_eq!(parse(""), None);
        assert_eq!(parse("{\"fullscreen\": 1}"), None);
    }
}
