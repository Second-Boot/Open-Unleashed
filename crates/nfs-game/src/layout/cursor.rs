//! The front end's cursor and the car under it (`LayoutScreen`).

use super::*;

impl LayoutScreen {
    /// Step every `NFS5.MOVIEBOX` on this screen by `dt_ms`, decoding and uploading the frames its
    /// own period calls for. A movie that has run out starts again, which is what a front-end loop
    /// does.
    /// Step the cursor's animation clock and take the button state 0x5299C0 reads out of
    /// `[0x69CAE8]`. The rates are the original's, off `TIMER_getTicks()` — see
    /// [`CURSOR_SLOW_MS`]; the clock used to carry a rate of this port's own.
    ///
    /// The period is a whole number of both animations' cycles so the wrap is invisible: 125 ms a
    /// frame over at most five frames, and 31.25 ms a frame over at most six, divide into
    /// 1000 × 125 ms.
    pub fn advance_cursor(&mut self, dt_ms: u32, mouse_down: bool) {
        if self.cursor_ms != u32::MAX {
            self.cursor_ms = self.cursor_ms.wrapping_add(dt_ms) % (CURSOR_SLOW_MS * 1000);
        }
        self.cursor_btn = mouse_down;
    }

    /// Which cursor shape this screen asks for, and the frame of it to draw.
    ///
    /// **A shape is requested, not set**: 0x4E1E50 is `[0x690720] = max([0x690720], n)` and
    /// 0x4D2F3D clears the slot at the top of the next frame, so the highest number anyone asked
    /// for during a frame is the one drawn (§4.152). The two requesters the notes have read are
    /// `FEControl`'s slot 24 — 0x4C7F40, `push 1`, dispatched from the per-tick slot 16 at
    /// 0x4C7FDF while a widget is hovered — and `FECar3DControl`'s slot 15, `push 7`, the
    /// magnifier over a hovered 3D car (`frontend-3d.md` §5).
    pub(super) fn cursor_shape(&self, hovered: Option<usize>) -> usize {
        let mut want = 0usize;
        if let Some(h) = hovered {
            want = want.max(1);
            // `FEChroniclePicture::draw` asks for shape **4** while it is hovered (0x4C7C90) and
            // its picture is bigger than its box on either axis (0x50851C…0x508531)
            if self.layout.elements.get(h).is_some_and(|e| e.class == "NFS5.ChroniclePicture")
                && let Some((_, _, pw, ph)) = self.chronicle_pan(h)
                && let Some(e) = self.layout.elements.get(h)
                && {
                    let (bw, bh) = self.box_of(e, 0);
                    pw - bw > 0.0 || ph - bh > 0.0
                }
            {
                want = want.max(4);
            }
            if let Some(e) = self.layout.elements.get(h)
                && e.class.eq_ignore_ascii_case("NFS5.3DCAR")
            {
                // A **focused** 3D car is the magnifier, shape 7 — 0x4C09F7 tests 0x4C7DD0,
                // bit 0x40 of `[widget+0x10C]` (§4.109), and only then pushes 7. The car holds
                // focus while zoomed in on an open door (slot 9, 0x4C1002). A merely *hovered*
                // one — 0x4C7C90, bit 0x04 — asks per zone.
                let parts = self.car_parts.get(&h);
                if parts.is_some_and(|p| p.zoomed) {
                    return 7;
                }
                want = want.max(match self.car_zone(h, e) {
                    Some(0) => 6,
                    // zones 1 and 2 read `byte[this+0x1AE + (zone != 1)]` at 0x4C0A41: a door
                    // clicked open is `magP`, a closed one `grab`
                    Some(z @ (1 | 2)) => {
                        if parts.is_some_and(|p| p.door_flag[usize::from(z != 1)]) { 8 } else { 5 }
                    }
                    Some(_) => 3,
                    // hovered but off the box — the plain hovered arrow slot 24 already asked for
                    None => 1,
                });
            }
        }
        want
    }

    /// Which of the five zones of a `NFS5.3DCAR` the pointer is in — `FECar3DControl`'s
    /// **0x4C0D10**, `RE/notes/controls.md` §4.153. `None` when the pointer is not on it.
    ///
    /// The zone is the turntable angle's fraction crossed with the horizontal third of the
    /// widget's box, and the answers are the ones 0x4C0DCD…0x4C0E89 write into `edi`.
    pub(super) fn car_zone(&self, index: usize, e: &nfs_formats::lay::Element) -> Option<u32> {
        let (x, y) = self.cursor?;
        let (bx, by) = self.position_of(e);
        let (w, h) = self.box_of(e, 0);
        let roof = self.car_roof.contains(&index);
        car_zone_of(self.car_spin, roof, x, y, bx, by, w, h)
    }

    /// Whether the car a `NFS5.3DCAR` shows has a roof animation — `0x438190(model, 1)` non-zero,
    /// the test 0x4C0D10 makes before its roof zone.
    pub fn set_car_roof(&mut self, index: usize, roof: bool) {
        if roof {
            self.car_roof.insert(index);
        } else {
            self.car_roof.remove(&index);
        }
    }

    /// A click released on a `NFS5.3DCAR` — slot 9, 0x4C0EB0: the zone under the pointer
    /// (0x4C0D10 on the event's own x, y) and the parts state machine of `crate::carparts`.
    /// Returns what the car and the sound layer are asked to do.
    pub fn car_click(&mut self, index: usize) -> Vec<crate::carparts::PartEvent> {
        let mut out = Vec::new();
        let Some(e) = self.layout.elements.get(index) else { return out };
        if !e.class.eq_ignore_ascii_case("NFS5.3DCAR") {
            return out;
        }
        let zone = self.car_zone(index, e);
        let now = self.ticks();
        let parts = self.car_parts.entry(index).or_default();
        let focused = parts.zoomed;
        if let Some(z) = zone {
            parts.click(z, now, focused, &mut out);
        }
        out
    }

    /// The parts' per-frame step (0x4C0696…0x4C07CF) for every 3D car on the screen.
    pub fn step_car_parts(&mut self) -> Vec<crate::carparts::PartEvent> {
        let now = self.ticks();
        let mut out = Vec::new();
        for p in self.car_parts.values_mut() {
            p.step(now, &mut out);
        }
        out
    }

    /// The widget's `Car.Roof` check each tick (0x4C05E7…0x4C063F; the bind 0x4BFE71 on the first).
    pub fn sync_car_roof(&mut self, index: usize, down: bool) -> Vec<crate::carparts::PartEvent> {
        let now = self.ticks();
        let mut out = Vec::new();
        self.car_parts.entry(index).or_default().sync_roof(down, now, &mut out);
        out
    }

    /// The room zoom a 3D car's tick hands on (`CarParts::zoom`), and whether it is zoomed in —
    /// while it is, the tick covers the screens every frame (0x4C052F → 0x4D2000).
    pub fn car_zoom(&self, index: usize) -> (f32, bool) {
        let now = self.ticks();
        self.car_parts.get(&index).map(|p| (p.zoom(now), p.zoomed)).unwrap_or((0.0, false))
    }

    /// Zone 0's state, 0…255 — what 0x4C07E8 hands 0x4D1990(1, ·) after every step.
    pub fn car_roof_state(&self, index: usize) -> i32 {
        self.car_parts.get(&index).map(|p| p.state[0]).unwrap_or(0)
    }

    /// Channels 6 and 7 of the car a `NFS5.3DCAR` widget shows — its two doors, in turns.
    pub fn car_doors(&self, index: usize) -> (f32, f32) {
        self.car_parts.get(&index).map(|p| p.doors()).unwrap_or((0.0, 0.0))
    }

    /// **TEST GLUE** (`NFS_FE_ANIM_LOG`, `app/frame.rs`): the next chunk of each movie on the screen and its
    /// background, and the cursor's animation clock, for the per-frame phase log.
    pub fn anim_probe(&self) -> (Vec<usize>, u32) {
        let mut movies: Vec<(usize, usize)> = self.movies.iter().map(|(k, m)| (*k, m.next_chunk())).collect();
        movies.sort_unstable();
        let mut out: Vec<usize> = movies.into_iter().map(|(_, n)| n).collect();
        if let Some(b) = self.background.as_ref() {
            out.extend(b.anim_probe().0);
        }
        (out, self.cursor_ms)
    }

    /// The cursor itself, drawn over everything. Nothing else in the screen may come after it.
    pub(super) fn cursor_sprite(&self, out: &mut Vec<Sprite>, aspect: f32, hovered: Option<usize>) {
        if self.cursor_held.get() {
            return;
        }
        self.pointer_sprite(out, aspect, self.cursor_shape(hovered));
    }

    /// The front end draws **one** pointer a frame: the widgets of every screen drawn ask for a shape (0x4E1E50 keeps the
    /// highest request of the frame; 0x4C0990 asks per zone of the car) and 0x4E1C90 draws it at 0x4D32EF, the last thing
    /// of the frame 0x4D2F30 — after every layer, the bottom bar (0x4D3166), the dialogs (0x512310 at 0x4D32B9) and the
    /// room's slot 0xA8 (0x4D32CA). While held, this screen leaves its pointer to that one draw (otherwise the
    /// unhovered bottom bar draws its arrow over the garage car's glove and the quit dialog covers the pointer).
    /// Held too: every panel the screen embeds (`embedded` draws a panel's whole list, its pointer included) and the
    /// background screen.
    pub fn hold_cursor(&self, on: bool) {
        self.cursor_held.set(on);
        for g in self.groups.values() {
            g.hold_cursor(on);
        }
        if let Some(b) = self.background.as_ref() {
            b.hold_cursor(on);
        }
    }

    /// This screen's request for the frame's pointer shape (0x4E1E50), with those of the open panels it embeds (their
    /// widgets ask too), `None` for a background screen.
    pub fn cursor_request(&self) -> Option<usize> {
        if self.cursor_ms == u32::MAX {
            return None;
        }
        let own = if self.end_of_era.is_some() { self.cursor_shape(None) } else { self.cursor_shape(self.hovered()) };
        let panels = self.groups.iter().filter(|(k, _)| !self.closed.contains(k)).filter_map(|(_, g)| g.cursor_request());
        Some(panels.fold(own, usize::max))
    }

    /// The pointer in `shape` at this screen's pointer position — 0x4E1C90.
    pub fn pointer_sprite(&self, out: &mut Vec<Sprite>, aspect: f32, shape: usize) {
        // `u32::MAX` marks a screen that is somebody's background; only the screen in front draws
        if self.cursor_ms == u32::MAX {
            return;
        }
        let Some((cx, cy)) = self.pointer.unwrap_or(self.cursor) else { return };
        let Some(&(first, last)) = CURSOR_SHAPES.get(shape) else { return };
        // the two stamps of 0x4E1C90, restamped here because this is the only place that knows
        // which shape won the frame's request and what the button is doing
        if self.cursor_shape_at.get().0 != shape {
            self.cursor_shape_at.set((shape, self.cursor_ms));
        }
        if self.cursor_btn_at.get().0 != self.cursor_btn {
            self.cursor_btn_at.set((self.cursor_btn, self.cursor_ms));
        }
        let frame = cursor_frame(
            shape,
            (first, last),
            self.cursor_ms.wrapping_sub(self.cursor_shape_at.get().1),
            self.cursor_ms.wrapping_sub(self.cursor_btn_at.get().1),
            self.cursor_btn,
        );
        let Some(&(tex, w, h)) = self.shapes.get(&(POINTER.to_string(), frame)) else { return };
        // **The hot spot, settled 2026-09-21 (0x4E1DF1…0x4E1E42).** The drawing function has no
        // per-shape table: it compares the requested shape against **2** and, only then, subtracts
        // `[0x5B2460]` = 6.0 from **both** coordinates before the blit — the two `fld [esp+0x54]`
        // at 0x4E1E03 and 0x4E1E11 read slots four bytes apart because a push sits between them,
        // and the `jne` arm at 0x4E1E2C passes the same two through untouched in the same order.
        // So every other shape really is drawn with its top-left corner on the pointer, and this
        // retires §4.152's last approximation. The port used to offset `x` alone.
        let o = cursor_hot_spot(shape);
        let (pos, size) = self.place(aspect, cx + o, cy + o, w, h);
        out.push(Sprite { texture: tex, pos, size, uv_min: [0.0, 0.0], uv_max: [1.0, 1.0], color: [1.0, 1.0, 1.0, 1.0], rotation: 0.0, pivot: [0.5, 0.5], tri: None, corner_colors: None, depth: None });
    }
}
