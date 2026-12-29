//! ISS4B-HUDDRAG: the race HUD's trays moved with the left button — the pump's pass over the trays
//! (0x425EF0 → 0x4344F0, [`crate::hud::drag`]) and the save 0x41EA50 → 0x41FED0 into the profile's
//! `<Name>1.hud` / `<Name>2.hud` (`RE/notes/hud.md` §2.4).

use super::*;
use crate::hud::drag;

/// **TEST GLUE** `NFS_HUD_DRAG`: the tick, the press point, the release point and the step reached ([`App::run_drag_script`]).
pub(crate) type DragScript = (u64, (f32, f32), (f32, f32), u8);

/// **TEST GLUE** `NFS_HUD_DRAG=tick:x1,y1>x2,y2`: at game tick `tick` the left button goes down at
/// `(x1, y1)` (window pixels, logical), the pointer moves to `(x2, y2)` over twelve frames and the button
/// comes up there.
pub(crate) fn parse_drag_script(s: &str) -> Option<DragScript> {
    let (t, rest) = s.split_once(':')?;
    let (a, b) = rest.split_once('>')?;
    let pt = |p: &str| -> Option<(f32, f32)> {
        let (x, y) = p.split_once(',')?;
        Some((x.trim().parse().ok()?, y.trim().parse().ok()?))
    };
    Some((t.trim().parse().ok()?, pt(a)?, pt(b)?, 0))
}

const DRAG_STEPS: u8 = 12;

impl App {
    /// The left button in a race as the HUD's trays see it: the window handlers 0x435180 (`WM_LBUTTONDOWN`,
    /// event 2) / 0x435200 (`WM_LBUTTONUP`, event 1) put the event and the pointer into the one mailbox
    /// (`[0x610A6C]`, a later event of the same frame replacing an earlier one), while `[0x5CD1E4]` (the
    /// race loop, 0x427C50 / 0x427C60).
    pub(crate) fn hud_tray_button(&mut self, down: bool) {
        if self.hud.is_none() || self.race.is_none() {
            return;
        }
        // PLATFORM GLUE (GitHub #39): a thumb beside a touch pad's button moves and stores nothing, wherever the gauges stand
        if self.touch_pad_in_use() {
            return;
        }
        if let Some((x, y)) = self.fe.cursor {
            self.hud_state.tray_event = Some((if down { drag::EVENT_PRESS } else { drag::EVENT_RELEASE }, x, y));
        }
    }

    /// **The pump's pass over the trays**, once per `RaceFrame` before the dialogs and the replay bar
    /// (0x415520 → 0x425EF0: 0x435410 takes the mailbox — no event: the pointer's place now,
    /// 0x5372A0(6) — and 0x425F26…0x425F66 hands `(x, y, event)` to slot 9 0x4344F0 of every `+4` element).
    /// A release that 0x4344F0 answers with the save runs [`Self::hud_layout_save`] (0x434565 → 0x41EA50).
    /// The HUD only: nothing here reaches the simulation.
    pub(crate) fn hud_tray_pump(&mut self) {
        let event = self.hud_state.tray_event.take();
        if self.hud.is_none() || self.race.is_none() {
            self.hud_state.tray_grabs.clear();
            return;
        }
        let Some((cx, cy)) = event.map(|(_, x, y)| (x, y)).or(self.fe.cursor) else { return };
        let (ox, oy) = Hud::origin();
        let (sw, sh) = Hud::screen();
        let at = ((cx + ox).floor() as i32, (cy + oy).floor() as i32);
        let live_race = !self.playback_running();
        let mut grabs = std::mem::take(&mut self.hud_state.tray_grabs);
        let save = drag::pump(&mut grabs, at, event.map_or(drag::EVENT_NONE, |e| e.0), live_race, (sw as i32, sh as i32));
        self.hud_state.tray_grabs = grabs;
        if save {
            self.hud_layout_save();
        }
    }

    /// **0x41EA50** from the drag (0x434565): first **0x41FED0** — the record in use `[0x60C95C]` (the
    /// layout's at the screen's size; made as 0x41EBF0 makes it when missing, with 0x41EFF0's anchored
    /// places) takes every element its options show ([`hud_cfg::position_saved`]) at its place now, as
    /// `float(px / W)`, `float(py / H)` — nothing when the HUD is hidden (F5, `[0x60C970]` clear, 0x41FED0's
    /// first test) — then both tables are written to the profile's files. The record carries what the
    /// race's keys changed in it too: MAP (F7 0x41E6E0 / 0x41E690), MAPSCALE (keypad 0x41E620 / 0x41E5E0),
    /// REARVIEWMIRRROR (F6 0x41E730 / 0x41E750) and the box byte (F8, cfg1 `+0x17`) — the original's keys
    /// write the record itself.
    pub(crate) fn hud_layout_save(&mut self) {
        self.hud_cfg_ensure();
        let layout = self.hud_layout();
        let (sw, sh) = Hud::screen();
        let (w, h) = (sw as u32, sh as u32);
        let (ox, oy) = Hud::origin();
        let drawn = drag::drawn_trays();
        let rects = Hud::element_rects(layout);
        // the places now (the pixel globals): a moved tray's, else the record's / the derivation
        let px: [(i32, i32); 13] = std::array::from_fn(|k| {
            let (x, y, ew, eh, passes) = rects[k];
            let eh = drawn.iter().find(|d| d.key == (x, y, ew)).map_or(eh, |d| d.rect.3 as f32);
            let (ax, ay) = Hud::anchor_passes(x, y, ew, eh, passes);
            ((ax + ox) as i32, (ay + oy) as i32)
        });
        let keys = &self.hud_state.hud_keys;
        let (map, mapscale, rearview, boxes, live) = (keys.map, keys.mapscale, keys.rearview, keys.boxes, keys.live);
        let mut cache = self.hud_state.hud_cfg.borrow_mut();
        let who = cache.who.clone();
        let Some(cfg) = cache.cfg.as_mut() else { return };
        if cfg.count() == 0 {
            return;
        }
        // 0x41EBF0 → 0x41EFF0 when missing: the copy's places anchored for this size (`HudCfg::create`)
        let i = cfg.record(layout, w, h);
        cfg.set_opt(i, hud_cfg::MAP, map as u32);
        cfg.set_opt(i, hud_cfg::MAPSCALE, mapscale as u32);
        cfg.set_opt(i, hud_cfg::REARVIEWMIRROR, u32::from(rearview));
        cfg.cfg1[i * hud_cfg::CFG1_REC + hud_cfg::CFG1_ALPHA] = if boxes { hud_cfg::BOX_ALPHA } else { 0 };
        if live {
            let opts = cfg.opts(i);
            for (k, &(x, y)) in px.iter().enumerate() {
                if hud_cfg::position_saved(k, &opts) {
                    cfg.set_position(i, k, hud_cfg::store_frac(x, y, w, h));
                }
            }
        }
        cache.from_profile = true;
        match who {
            Some((dir, name)) => {
                if let Some(cfg) = cache.cfg.as_ref()
                    && let Err(e) = hud_cfg::save(cfg, &dir, &name)
                {
                    tracing::warn!(error = %e, "could not write the profile's HUD option files");
                } else {
                    tracing::info!(profile = name.as_str(), layout, w, h, "HUD layout saved (0x41EA50)");
                }
            }
            // APPROXIMATION: with no profile the original writes `SaveData\XXhud1XX.hud` / `XXhud2XX.hud`
            // (0x41EA50's fallback, 0x59DC30 finding no `<DRIVERNAME>1.hud`); the port reads the shipped
            // tables for a race without a profile, so the place lasts for the session only
            None => tracing::info!(layout, w, h, "HUD layout kept for the session (no profile to write it to)"),
        }
    }

    /// **TEST GLUE** `NFS_HUD_DRAG`: one step of the scripted drag per frame, through the same mailbox
    /// a real button fills.
    pub(crate) fn run_drag_script(&mut self) {
        let Some((t, a, b, phase)) = self.hud_state.drag_script else { return };
        if self.tick < t || self.hud.is_none() || self.race.is_none() {
            return;
        }
        let (ox, oy) = Hud::origin();
        let at = |p: (f32, f32)| (p.0 - ox, p.1 - oy);
        match phase {
            0 => {
                self.fe.cursor = Some(at(a));
                self.hud_tray_button(true);
                tracing::info!(tick = self.tick, x = a.0, y = a.1, "diagnostic: NFS_HUD_DRAG press");
            }
            p if p <= DRAG_STEPS => {
                let f = p as f32 / DRAG_STEPS as f32;
                self.fe.cursor = Some(at((a.0 + (b.0 - a.0) * f, a.1 + (b.1 - a.1) * f)));
            }
            p if p == DRAG_STEPS + 1 => {
                self.fe.cursor = Some(at(b));
                self.hud_tray_button(false);
                tracing::info!(tick = self.tick, x = b.0, y = b.1, "diagnostic: NFS_HUD_DRAG release");
            }
            _ => {
                self.hud_state.drag_script = None;
                return;
            }
        }
        self.hud_state.drag_script = Some((t, a, b, phase + 1));
    }
}

#[cfg(test)]
mod tests {
    use super::parse_drag_script;

    #[test]
    fn the_drag_script_parses() {
        assert_eq!(parse_drag_script("600:430,40>100,300"), Some((600, (430.0, 40.0), (100.0, 300.0), 0)));
        assert_eq!(parse_drag_script("600:430,40"), None);
    }
}
