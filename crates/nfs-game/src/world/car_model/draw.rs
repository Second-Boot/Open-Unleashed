//! A frame of a car: the damage, the animated channels and the draw items (`CarModel`).

use super::*;

impl CarModel {
    /// **0x438230(0)**, which `R3DCar` slot 7 runs every frame (0x4383CC): when any of the ten
    /// [`zone_damage`] values differs from the last ones kept at `+0x6A8` (an exact `fcomp`,
    /// 0x438240…0x438259), keep the new ones (0x4382A4…0x4382B7) and recompose the texture pages
    /// the damage decals touch from the car's **raw** zone damage `car+0x4E4` (0x4451E0 → 0x448010,
    /// `RE/notes/car-model.md` §11). `own_car`: the car the camera follows, whose side and roof
    /// zones are capped at 0 here — their changes alone do not trigger it. (history: `game-history.md` §10.8)
    ///
    /// Before the pages, **0x43E390** crushes the body for every LOD (0x438273…0x4382A2): at
    /// `CARDETAIL` (`detail`) above 0 (0x43E3E2), each part with `Base+78 & 8`, per `dz` zone whose
    /// value changed (0x438390): `f = value · 0.02`, 1 above 1 (0x43E54D…0x43E571), and each of the
    /// zone's vertices `vt + f · vt#(0x8000|lod)` (0x53C5D0, 0x43E5D4…0x43E617). (history: `game-history.md` §10.9)
    /// The byte `part+0x50` it sets
    /// above `f = 0.5` (0x43E584) is [`DeformPart::past_half`], read by the part draw 0x43C830 (0x43CBC9): whether the
    /// back-face test takes the undamaged planes ([`plane_vertex_color`]).
    pub fn update_damage(&mut self, r: &mut Renderer, damage: &[f32; 10], own_car: bool, detail: u8) {
        let now = zone_damage(damage, own_car);
        if now == self.damage_shown {
            return;
        }
        let changed: [bool; 10] = std::array::from_fn(|z| now[z] != self.damage_shown[z]);
        self.damage_shown = now;
        if detail > 0 {
            let f: [f32; 10] = std::array::from_fn(|z| {
                let f = now[z] * 0.02;
                if f <= 1.0 { f } else { 1.0 }
            });
            // the `$n` stream stays bound in a race whatever the damage (0x43CBD1…0x43CBD8); the front end drops it (`{0x246E0001, 0,
            // 0}`, 0x43CBF3…0x43CC04) for a part once crushed past half, and a `.TINYCAR` has none (0x43CBDA…0x43CBF1)
            let (front_end, tiny) = (self.fe_car, self.scale != 1.0);
            // ENHANCEMENT ENH-LIVETEX: the refined siblings crush the same way (their own vertices, the blended crush vectors)
            for p in self.deform.iter_mut().chain(self.live.round_deform.iter_mut().flatten()) {
                let touched = |z: &u8| changed.get(*z as usize).copied().unwrap_or(false);
                if !p.zone.iter().any(touched) {
                    continue;
                }
                p.past_half |= p.zone.iter().any(|z| touched(z) && f[*z as usize] > 0.5);
                let v = p.crushed(&f, !tiny && !(front_end && p.past_half));
                r.update_mesh_vertices(p.mesh, &v);
            }
        }
        // ENHANCEMENT ENH-LIVETEX: the HD twins of the touched pages, recomposed from the HD base page and the HD-scale decals
        if let Some(hd) = &self.live.hd {
            let touched: std::collections::BTreeSet<usize> = hd.patches.iter().map(|p| p.page).collect();
            for page_index in touched {
                let (Some(Some(base)), Some(Some(tex))) = (hd.pages.get(page_index), hd.tex.get(page_index)) else { continue };
                if base.rgba.is_empty() {
                    continue;
                }
                let mut page = base.clone();
                for patch in hd.patches.iter().filter(|p| p.page == page_index) {
                    nfs_assets::car::blend_patch(&mut page, patch, damage[patch.zone as usize]);
                }
                r.update_texture(*tex, &TextureData::single(page.width, page.height, page.rgba));
            }
        }
        if self.damage_patches.is_empty() {
            return;
        }
        let touched: Vec<usize> = {
            let mut v: Vec<usize> = self.damage_patches.iter().map(|p| p.page).collect();
            v.sort_unstable();
            v.dedup();
            v
        };
        for page_index in touched {
            let Some(base) = self.damage_pages.get(page_index) else { continue };
            let Some(&tex) = self.page_textures.get(page_index) else { continue };
            let mut page = base.clone();
            for patch in self.damage_patches.iter().filter(|p| p.page == page_index) {
                nfs_assets::car::blend_patch(&mut page, patch, damage[patch.zone as usize]);
            }
            r.update_texture(tex, &TextureData::single(page.width, page.height, page.cache_rgba().into_owned()));
        }
    }

    /// Slot 9's race branch for the parts this port animates (0x43891E…0x438B27, the race only —
    /// `[0x65B928]` set skips it) and slot 6's headlight easer.
    ///
    /// **The pop-up wing is animation 2**, the `SpoilerW` morph — not channel 16, which this said
    /// until 2026-09-22 (channel 16 is written only in the front end, from the roof: see
    /// [`Self::follow_roof`]). Above `[0x5B3698]` = 22.222 m/s (**80 km/h**) of `car+0xEC4`, and
    /// only once the easer at `car+0x64 + 0x170` has run its course (0x438950), it restarts from
    /// where it is toward animation 2's length (`[car+0x59C]`, 0x43895E) over **2000 ms**; below
    /// `[0x5B3694]` = 13.889 (**50**) the same toward 0 (0x4389D1…0x438A57). It re-arms whenever
    /// the gate holds and the last travel is over, even toward the value it already has — so a
    /// retract can wait out an idle travel. The value (0x438A5E…0x438AD1: `from + (to − from)·t`,
    /// `to` once `t` passes 1) goes to 0x4380D0(2, ·).
    ///
    /// **The aerial is animation 7**, and only a `.TINYCAR` moves it (0x438ADE…0x438B27):
    /// `min(0.067 · car+0xEC4, 1)` (`[0x5B3690]`), 0 in reverse (`car+0xD82 == 0`).
    ///
    /// **The headlights**, channel 17, are slot 6's easer at 0x43950E…0x439620: a **1000 ms**
    /// travel to the car's headlight bit `bl = [[this+0xF4]+0xD87] & 1` (0x4394CC…0x4394D2).
    /// `Car_init` 0x410C74 starts `car+0xD87` as `word[0x628A28] ? 3 : 0` and the lights key
    /// toggles it (`^= 3`, 0x49941D), so a day race's lamps rise when the player switches them on.
    pub fn update_animation(&mut self, r: &mut Renderer, dt_ms: u32, speed_mps: f32, headlights_on: bool, tiny: bool, reverse: bool) {
        // the wing's easer: advance, then (0x43892B) re-arm when the gate holds and it is done
        let len = self.anim_length[2] as f32;
        let v = self.spoiler.wing_step(dt_ms, speed_mps, len);
        self.set_anim(r, 2, v);
        if tiny {
            let t = if reverse { 0.0 } else { (speed_mps * 0.067).min(1.0) };
            self.set_anim(r, 7, t);
        }
        if self.headlight_extent != 0.0 {
            let v = self.headlight.lamp_step(dt_ms, headlights_on);
            let x = self.headlight_extent;
            self.set_channel(17, v * x);
        }
    }

    /// Slot 9's driver half (0x438B2C…0x439352, the race only): the right arm (animation 4), the
    /// left arm (5) and the body (6), `CarModel`'s eight keyframe players, and `R3DCar+0x564` /
    /// `+0x566`. `RE/notes/car-model.md` "Slot 9" has the whole of it.
    ///
    /// The players' clock is `rdtsc` (0x438B92, 0x438DC4, 0x438F13, 0x438FA9, 0x439172, 0x4391C6 under
    /// `[0x5DEB24]`), the durations ms × the measured rate `[0x5CE908]` (nfs5.dll rescales the
    /// constants, 0x438DE1 / 0x5B3684 / 0x5B3688, so the product stays ms): wall-clock time, running
    /// through a pause. `dt_ms` is the frame's real time in whole ms (`car-model.md` "Slot 9's clock").
    pub fn update_driver(&mut self, r: &mut Renderer, dt_ms: u32, d: &DriverInputs) {
        // under detail 1 the driver is posed and nothing else runs (0x438B2C…0x438B5A)
        if d.detail < 1 {
            self.set_anim(r, 4, 4.5);
            self.set_anim(r, 5, 4.5);
            self.set_anim(r, 6, 5.0);
            return;
        }
        self.driver.clock_ms += dt_ms as u64;
        let now = self.driver.clock_ms;
        for p in &mut self.driver.players {
            p.step(now);
        }
        // the steering frame: 23·ch5.z + 4.5 (0x438C4F…0x438C6B), 0…9 as a table index
        // (0x438CC8…0x438D7E: under 0 → 0, over 9 → 9, else fistp(f − 0.5))
        let f = d.wheel_turns.clamp(-STEERING_WHEEL_LIMIT, STEERING_WHEEL_LIMIT) * 23.0 + 4.5;
        let index = |f: f32| -> usize {
            if f < 0.0 {
                0
            } else if f > 9.0 {
                9
            } else {
                (f - 0.5).round_ties_even().max(0.0) as usize
            }
        };
        self.set_anim(r, 5, f);
        // a gesture already running is copied into the arm's record (0x438C7A → 0x439035);
        // otherwise the gear change may start one (0x438C92…0x438E18), then the horn's (`car+0xD86`)
        // (0x438E3A…0x438FEA), and on the frame one starts the arm is not written (0x438FF4)
        let arm = self.driver.players[4];
        if arm.active() {
            self.set_anim_keys(r, 4, arm.frame, arm.next, arm.frac);
        } else {
            if d.shift_timer > 0 && d.racing {
                let ms = (d.shift_timer as i64 * 2000 / 32) as u64;
                self.driver.players[4].start(GEAR_GESTURES[index(f)], now, ms);
            }
            if !self.driver.players[4].active() && d.horn != self.driver.horn {
                self.driver.horn = d.horn;
                let i = index(f);
                let t: &'static [u32] = if d.horn { &HORN_ON[i] } else { &HORN_OFF[i] };
                self.driver.players[4].start(t, now, 125);
            }
            if !self.driver.players[4].active() {
                self.set_anim(r, 4, if self.driver.horn { 19.0 } else { f });
            }
        }
        // the body: 2 − 0.1·car+0xE08, the lateral acceleration's dead band 0.1 (0x439091…0x4390D5)
        let lat = if d.lat_acc.abs() < 0.1 { 0.0 } else { -d.lat_acc };
        let b = 0.1 * lat + 2.0;
        let body = self.driver.players[6];
        if body.active() {
            // 0x4390DA → 0x4392F1
            self.set_anim_keys(r, 6, body.frame, body.next, body.frac);
            return;
        }
        if d.reverse != self.driver.reverse {
            self.driver.reverse = d.reverse;
            let i = if b < 0.0 {
                0
            } else if b > 4.0 {
                4
            } else {
                (b + 0.5) as usize
            };
            let t = if d.reverse { REVERSE_ON[i] } else { REVERSE_OFF[i] };
            self.driver.players[6].start(t, now, 250);
        }
        if self.driver.players[6].active() {
            // 0x439216: started this frame, not written
        } else if self.driver.reverse {
            // looking back over the shoulder (0x43922E…0x439241)
            self.set_anim(r, 6, 7.0);
        } else if d.long_acc <= -0.1 {
            // braking: the body frame toward frame 5 by 0.1·|car+0xE04| (0x43924D…0x4392D9)
            let frame = (b - 0.5).round_ties_even().max(0.0) as u32;
            self.set_anim_keys(r, 6, frame, 5, -0.1 * d.long_acc);
        } else {
            self.set_anim(r, 6, b);
        }
    }

    /// Slot 9's front-end branch for channel **16**, `MoveSpoiler` (0x438751…0x4387CC): it
    /// follows the **roof**, animation 1 (`car+0x57C` frame + `+0x584` fraction = its time `v`,
    /// `+0x588` its length `L`): `v · extent` over the first frame, the full `movespoilerextent`
    /// until the last, `(L − v) · extent` over it. So the 996's and the Boxster's rear lid turns
    /// out of the way while the roof folds, and back.
    pub fn follow_roof(&mut self) {
        if self.move_spoiler_extent == 0.0 || self.anim_length[1] == 0 {
            return;
        }
        let v = self.anim_time[1].max(0.0);
        let l = self.anim_length[1] as f32;
        let e = self.move_spoiler_extent;
        let t = if (0.0..1.0).contains(&v) {
            v * e
        } else if v < l - 1.0 {
            e
        } else {
            (l - v) * e
        };
        self.set_channel(16, t);
    }

    /// The rotation a channel's three floats compose to: `Rx·Ry·Rz`, each angle in **turns**
    /// (0x43C9C0 / 0x43C9D7 / 0x43C9F8, all `× 360` into the axis-angle build 0x539BD0, and
    /// accumulated in that order by the two 0x539AD0 multiplies at 0x43CA26 / 0x43CA38).
    ///
    /// The port only ever fills the x term, so the y and z rotations are identity here; they are
    /// written this way round so a later channel that uses them lands in the right order.
    pub(super) fn channel_matrix(&self, n: u8) -> Mat4 {
        let t = self.channel_turns.get(n as usize).copied().unwrap_or(0.0);
        let [y, z] = self.channel_yz.get(n as usize).copied().unwrap_or([0.0; 2]);
        if t == 0.0 && y == 0.0 && z == 0.0 {
            return Mat4::IDENTITY;
        }
        // **Channels 6 and 7 are the doors** (0x43CA5A): they turn about the `.tpg` `dooraxis`,
        // normalised (0x5328D0), with its x negated for 7, by the channel's *y* in turns — through
        // 0x5326C0, the same axis-angle build 0x539BD0 uses for the others, so the same
        // convention. The door value is kept in `channel_turns` like the rest.
        if n == 6 || n == 7 {
            let mut a = self.door_axis;
            if n == 7 {
                a.x = -a.x;
            }
            return Mat4::from_axis_angle(a.normalize_or(Vec3::Y), t * std::f32::consts::TAU);
        }
        // Rx·Ry·Rz, in that order (0x43CA26 / 0x43CA38); the y and z senses follow the x one,
        // MEDIUM until the needles and the steering wheel have been seen turning the right way
        use std::f32::consts::TAU;
        Mat4::from_rotation_x(t * TAU) * Mat4::from_rotation_y(y * TAU) * Mat4::from_rotation_z(z * TAU)
    }

    /// A lamp's two frames in the body frame (lamp's body-frame data → car body), as the effect
    /// pass 0x43D800 builds them per `ef` record: the **glare's** `Rch · tr` in front of the car's
    /// matrix (0x43D8D1…0x43DA46; `Rch` = `Rx·Ry·Rz` of the channel's three turns, 0x43D952…
    /// 0x43D9FE) — the sprite, the reflection and the beam's rings go through it — and the
    /// **beam's** own, the same with the x term left out (0x43DA03 resets to identity and
    /// multiplies only `Ry·Rz`, 0x43DA0F…0x43DA46), through which 0x43D4F0 carries only the
    /// forward `(0, 0, −1)` (0x43D5A3…0x43D5F4): a pop-up headlight's glare tips with the lamp,
    /// its beam still points down the road. The three floats compose straight, with no door
    /// case (unlike the body's 0x43CA5A); the order and senses are `channel_matrix`'s.
    pub fn lamp_frames(&self, l: &CarLight) -> (Mat4, Mat4) {
        use std::f32::consts::TAU;
        let n = l.channel as usize;
        let (x, [y, z]) = if n == 0 {
            (0.0, [0.0; 2])
        } else {
            (self.channel_turns.get(n).copied().unwrap_or(0.0), self.channel_yz.get(n).copied().unwrap_or([0.0; 2]))
        };
        let yz = Mat4::from_rotation_y(y * TAU) * Mat4::from_rotation_z(z * TAU);
        let body = |m: Mat4| MODEL_TO_BODY * l.frame * m * MODEL_TO_BODY;
        (body(Mat4::from_rotation_x(x * TAU) * yz), body(yz))
    }

    /// Whether the car has pop-up headlights: `headlightextent`, `R3DCar+0x70`, non-zero only on
    /// the 914, 928 and 944. 0x439627 tests it: only then do the headlight slots take the ramp's
    /// value over it (0x43963B…0x43969E); with 0 they are 1.0 or 0 at once (0x43972D…0x43973E).
    pub fn has_headlight_extent(&self) -> bool {
        self.headlight_extent != 0.0
    }

    /// The dash needles' calibration from the car's `nfs5.car` record (see `dash`).
    pub fn set_dash(&mut self, tach0: f32, tach1000: f32, speedo0: f32, speedo100: f32) {
        self.dash = [tach0, tach1000, speedo0, speedo100];
    }

    /// Slot 9's race channels (0x438461…0x43874C) other than the wheels' own draw: the steering
    /// wheel, the two needles, the non-spinning wheel parts and the siren.
    ///
    /// `steer` is each front wheel's `+0xB4` over 216 (turns, negated in a mirrored race); `rpm`
    /// is `car+0xDB4`, `speed` `car+0xEC4`; `dt_ms` advances the clock 0x53C2E0 stands for.
    pub fn update_race_channels(&mut self, dt_ms: u32, steer: [f32; 2], spin: [f32; 4], roll: [f32; 4], rpm: f32, speed: f32) {
        self.clock_ms += dt_ms as u64;
        let yz = &mut self.channel_yz;
        // 1, 2 `.y` = the fronts' steer; 1…4 `.x` = −the wheel's turn (`+0x88`); `.z` is the
        // wheel's `+0x70` (`Wheel::render_angle`, 0x4384F3…0x43852F), in turns
        for (k, s) in steer.iter().enumerate() {
            yz[1 + k][0] = *s;
        }
        for k in 0..4 {
            self.channel_turns[1 + k] = -spin[k];
            yz[1 + k][1] = roll[k];
        }
        // 11 `.z`: `.TACH0RPM + .TACH1000RPM · rpm · 0.001` (0x43853C…0x438561); 12 `.z`:
        // `.SPEEDO0KM + .SPEEDO100KM · car+0xEC4 · 0.144` (0x43856C…0x438593)
        let [t0, t1, s0, s1] = self.dash;
        yz[11][1] = t0 + t1 * rpm * 0.001;
        yz[12][1] = s0 + s1 * speed * 0.144;
        // 5 `.z`: the steering wheel, `ch1.y + ch2.y` within ±4.5/23 (0x43858F…0x4385FB)
        yz[5][1] = (steer[0] + steer[1]).clamp(-STEERING_WHEEL_LIMIT, STEERING_WHEEL_LIMIT);
        // 18…21: channels 1…4 with `.x` = 0 — the tread and the shadow turn but do not spin
        // (0x438669…0x438726)
        for k in 0..4 {
            yz[18 + k] = yz[1 + k];
            self.channel_turns[18 + k] = 0.0;
        }
        // 22 `.y`: 0x53C2E0() · 1/128 — the cop's siren glare, a turn a second (0x43872C…0x43874C)
        yz[22][0] = siren_turn(self.clock_ms);
    }

    /// Channel 22 alone — the one slot 9 channel that reads no car state, only the clock — for the
    /// models every car of a type shares (traffic, the cops): their sirens turn as one, which is
    /// what the original's per-car copies do too.
    pub fn update_clock_channels(&mut self, dt_ms: u32) {
        self.clock_ms += dt_ms as u64;
        self.channel_yz[22][0] = siren_turn(self.clock_ms);
    }

    /// The lids' two easers, 0x439A00 / 0x439AA0 (hood) and 0x439B30 / 0x439BD0 (engine lid):
    /// a travel already running is left alone (0x439A1E); otherwise it restarts from where it
    /// ended toward the extent (`open`) or 0, over **1000 ms** (0x439A81).
    pub fn set_lid(&mut self, hood: bool, open: bool) {
        let (e, target) = if hood {
            (&mut self.hood, if open { self.hood_extent } else { 0.0 })
        } else {
            (&mut self.trunk, if open { self.trunk_extent } else { 0.0 })
        };
        if e.elapsed < e.duration {
            return;
        }
        e.from = e.to;
        e.to = target;
        e.elapsed = 0;
        e.duration = 1000;
    }

    /// Advance the lid easers and write channels 8 and 9 (slot 9, 0x4387CE…0x43891C): the easer's
    /// `from + (to − from)·t`, and `to` once it has run its course. Front-end cars only; the race
    /// never opens a lid.
    pub fn update_lids(&mut self, dt_ms: u32) {
        for (n, e) in [(8u8, self.hood), (9u8, self.trunk)] {
            let v = if e.duration == 0 || e.elapsed >= e.duration {
                e.to
            } else {
                e.from + (e.to - e.from) * (e.elapsed as f32 / e.duration as f32)
            };
            self.set_channel(n, v);
        }
        for e in [&mut self.hood, &mut self.trunk] {
            if e.elapsed < e.duration {
                e.elapsed = e.elapsed.saturating_add(dt_ms);
            }
        }
    }

    /// Set one animation channel, in turns. Channel **16** is `MoveSpoiler`, **17** the pop-up
    /// `HeadLight`; both are `Base+75` bindings confirmed against every shipped model.
    pub fn set_channel(&mut self, n: u8, turns: f32) {
        if let Some(slot) = self.channel_turns.get_mut(n as usize) {
            *slot = turns;
        }
    }

    /// Set all three turns of one channel — `R3DCar` 0x443F30(n, &v), which copies the vector
    /// into `object + 0x2DC + 12n` whole.
    pub fn set_channel_vec(&mut self, n: u8, v: [f32; 3]) {
        if let (Some(x), Some(yz)) = (self.channel_turns.get_mut(n as usize), self.channel_yz.get_mut(n as usize)) {
            *x = v[0];
            *yz = [v[1], v[2]];
        }
    }

    /// Write `src` (RGBA, `w` × `h`) into texture page `page` (0-based, `tpage<page+1>` — the
    /// order of the model's page array `[R3DCar+0x78]`, 0x34 bytes an entry, 0x442F1B) at `(x, y)`
    /// the way the software blitter stores a texel in the page's format
    /// ([`nfs_assets::car::blitter_texel`]), clipped to the page, and upload it — what 0x534480
    /// (the page as the destination), a blit and 0x443C80 (the page's refresh, 0x447AF0) do. The
    /// page stays written: a later blit lands over it, as on the original's surface.
    pub fn blit_page(&mut self, r: &mut Renderer, page: usize, src: &[u8], w: u32, h: u32, (x, y): (i64, i64)) {
        let (Some(p), Some(&tex)) = (self.damage_pages.get_mut(page), self.page_textures.get(page)) else { return };
        for row in 0..h as i64 {
            let py = y + row;
            if py < 0 || py >= p.height as i64 {
                continue;
            }
            for col in 0..w as i64 {
                let px = x + col;
                if px < 0 || px >= p.width as i64 {
                    continue;
                }
                let Some(s) = src.get(((row as u32 * w + col as u32) * 4) as usize..).and_then(|s| s.get(..4)) else { continue };
                let t = nfs_assets::car::blitter_texel(p.bpp, [s[0], s[1], s[2], s[3]]);
                let k = ((py as u32 * p.width + px as u32) * 4) as usize;
                p.rgba[k..k + 4].copy_from_slice(&t);
            }
        }
        r.update_texture(tex, &TextureData::single(p.width, p.height, p.cache_rgba().into_owned()));
    }

    /// A channel's three turns — 0x443F10(n).
    pub fn channel_vec(&self, n: u8) -> [f32; 3] {
        let x = self.channel_turns.get(n as usize).copied().unwrap_or(0.0);
        let [y, z] = self.channel_yz.get(n as usize).copied().unwrap_or([0.0; 2]);
        [x, y, z]
    }

    /// Draw items for a car at `car_to_world` (body frame → world). `wheel_spin` in turns,
    /// `steer` in turns for the front wheels, positive to the right — take it from
    /// `Vehicle::wheel_steer_turns`, not from the raw `Wheel::steer`. `roll` is each wheel's
    /// `+0x70` (`Wheel::render_angle`), which slot 9 copies into channels 1…4's and 18…21's `.z`
    /// **as turns** (0x4384F3…0x43852F, 0x438669…0x438726) — a few degrees of tilt with the
    /// suspension's travel. `travel` is the car's four
    /// translation channels' `.y` ([`CarLodState::travel`]) and `passes` the car draw's calls
    /// ([`race_passes`], [`in_car_passes`], [`FRONT_END_PASSES`]).
    ///
    /// Each pass is one `R3DCarLOD::draw` 0x43C830: the parts of its LOD whose `Base+78` meets its
    /// mask ([`PartInfo::in_pass`]) in `Base+70` order (0x43C1B0's sort of that LOD's list), and
    /// the passes one after the other as 0x444E00 makes them — the driver, then the body, then the
    /// wheels.
    pub fn draw_items(&self, pose: CarPose, passes: &[CarPass]) -> Vec<DrawItem> {
        let mut out = Vec::with_capacity(self.body.len() / 4 + 4 * 8);
        DRAW_SCRATCH.with(|s| self.draw_items_into(&mut out, &mut s.borrow_mut(), pose, passes));
        out
    }

    /// PORT-DEVIATION D71: the LOD whose aerial a pass at `lod` draws when `lod` itself has none (the nearest
    /// one holding it, the finer on a tie); `None` when `lod` has its own or the model has no aerial (not a `.TINYCAR`).
    pub(super) fn aerial_from(&self, lod: u8) -> Option<u8> {
        if self.aerial_lods == 0 || !(1..=7).contains(&lod) || self.aerial_lods & 1 << (lod - 1) != 0 {
            return None;
        }
        (1..=7u8).filter(|l| self.aerial_lods & 1 << (l - 1) != 0).min_by_key(|l| (l.abs_diff(lod), *l))
    }

    /// [`Self::draw_items`] appending to `out` with the caller's scratch buffers, so a frame's cars
    /// allocate nothing per car beyond `out` itself.
    pub fn draw_items_into(&self, out: &mut Vec<DrawItem>, scratch: &mut DrawScratch, pose: CarPose, passes: &[CarPass]) {
        let CarPose { car_to_world, wheel_spin, steer, roll, travel } = pose;
        // 0x4433D2 / 0x4433BC: `(−m·s, s, −s)` — `MODEL_TO_BODY` scaled, its x turned back in a
        // mirrored race; and the steer channels negated there (0x438471)
        let car_to_world = car_to_world * Mat4::from_scale(Vec3::new(if self.mirror { -self.scale } else { self.scale }, self.scale, self.scale));
        let steer = if self.mirror { [-steer[0], -steer[1]] } else { steer };
        // the translation channel `Base+72` (0x43C945…0x43C982): `T(object + 0x6D0 + 12m)` into the
        // part's matrix after its `tr` and before its rotation — the only float of it written is
        // `.y` (0x43E6E1…0x43E6F1), so a lift along the model's (and the body's) up
        let lift = |m: i8| usize::try_from(m).ok().and_then(|m| travel.get(m).copied()).map_or(Mat4::IDENTITY, |y| Mat4::from_translation(Vec3::new(0.0, y, 0.0)));
        // (the same products every part makes, taken once: `(car_to_world · MODEL_TO_BODY) · m` is how
        // the expression below associates, and the inverse is of a constant)
        let to_body = car_to_world * MODEL_TO_BODY;
        let body_to_model = MODEL_TO_BODY.inverse();
        let DrawScratch { items, order } = scratch;
        for pass in passes {
            items.clear();
            // PORT-DEVIATION D71: a pass whose LOD has no aerial borrows the nearest LOD's that has one
            let aerial_from = self.aerial_from(pass.lod);
            for (i, (mesh, material, local)) in self.body.iter().enumerate() {
                let borrowed = aerial_from.is_some() && self.body_aerial.get(i).copied().unwrap_or(false);
                // PORT-DEVIATION D74: the garage model (LOD 1) in a race takes the moving wing of LOD 2, made with its skirt
                let wing = pass.lod == 1 && self.body_wing.get(i).copied().unwrap_or(false);
                let pass_lod = if wing {
                    CarPass { lod: 2, ..*pass }
                } else if borrowed {
                    CarPass { lod: aerial_from.unwrap_or(pass.lod), ..*pass }
                } else {
                    *pass
                };
                let Some(info) = self.body_info.get(i).filter(|info| info.in_pass(&pass_lod)) else { continue };
                // A part bound to a rotation channel turns about **its own origin**: 0x43CA19…
                // 0x43CA38 compose Rx·Ry·Rz and 0x43CA43 multiplies that into the part's transform,
                // so the rotation is on the right of the part's own matrix.
                let local = &(*local * lift(info.move_channel));
                let m = match self.body_channel.get(i).copied().unwrap_or(0) {
                    0 => *local,
                    // a front-end room: slot 9's race half does not run (0x43845B), so 5 and
                    // 18…21 are the model's own channels like the rest (see `front_end`)
                    n if self.front_end => *local * self.channel_matrix(n),
                    // 18…21 are channels 1…4 with `.x` cleared (0x438669…0x438726) — the wheel shadow
                    // and the parts that turn with the steer but do not spin. Taking them from the
                    // caller's `steer` instead of this model's own channels is what lets the traffic
                    // and the cops have them: those share one upload per car type.
                    // `.z` of 18…21 is the wheel's `+0x70` too (0x438669…0x438726 copy all three, `.x` then cleared)
                    n @ 18..=21 => *local * Mat4::from_rotation_y(if n <= 19 { steer[(n - 18) as usize] } else { 0.0 } * std::f32::consts::TAU) * Mat4::from_rotation_z(roll[(n - 18) as usize] * std::f32::consts::TAU),
                    // 5, the steering wheel: `.z = ch1.y + ch2.y` within ±4.5/23 (0x43858F…0x4385FB).
                    // Off the caller's `steer` for the same reason as 18…21 — the traffic and the cops
                    // share one model per car type and would otherwise hold the wheel straight.
                    5 => *local * Mat4::from_rotation_z((steer[0] + steer[1]).clamp(-STEERING_WHEEL_LIMIT, STEERING_WHEEL_LIMIT) * std::f32::consts::TAU),
                    n => *local * self.channel_matrix(n),
                };
                // ENHANCEMENT E52: the panel stretched along its own height AFTER its turn, in the view's vertical (at each of its three
                // rest poses the face's ends are at `±half` of that axis); level 0 never takes this branch
                let m = match self.seam_stretch.get(i).copied() {
                    Some(s) if self.seam_closed && s != 1.0 => *local * Mat4::from_scale(Vec3::new(1.0, s, 1.0)) * (local.inverse() * m),
                    _ => m,
                };
                let order = if borrowed { u32::MAX } else { self.body_order.get(i).copied().unwrap_or(u32::MAX) };
                items.push((sweep_key(info.late, order), DrawItem::new(*mesh, *material, to_body * m)));
            }
            for w in self.wheels.iter().filter(|w| w.info.in_pass(pass)) {
                let idx = match (w.is_front, w.is_left) {
                    (true, true) => 0,
                    (true, false) => 1,
                    (false, true) => 2,
                    (false, false) => 3,
                };
                // The original draws its wheels through channels 1…4 like every other moving part:
                // `.x = −(wheel+0x88)` (0x438600…0x438660), in **model** space, which is the body
                // frame turned half a turn about y — so `+turn` about the body's x. This read
                // `−turn` until 2026-09-22 and rolled the wheels backwards.
                // a wheel article on channels 18…21 takes the steer but **not** the spin: `.x` of those
                // channels is cleared at 0x438669…0x438726
                let spin = if (18..=21).contains(&w.channel) {
                    Mat4::IDENTITY
                } else {
                    Mat4::from_rotation_x(wheel_spin[idx] * std::f32::consts::TAU)
                };
                // **Positive steer is a right turn** (the right arrow gives +1, and the car yaws right
                // on it), and in the body frame +X is right and +Z forward — so the wheel turns by
                // `+steer`: `from_rotation_y(θ)` carries forward (0,0,1) to (sin θ, 0, cos θ), toward
                // +X. This said `-steer` until 2026-09-21 and drew the front wheels turned the wrong
                // way while the car steered correctly — found in play.
                // `.y` is the wheel's own `+0xB4` over 216 (channels 1 and 2, 0x438461…0x4384EB); a
                // turn about y is the same in both frames
                let st = if w.is_front { Mat4::from_rotation_y(steer[if w.is_left { 0 } else { 1 }] * std::f32::consts::TAU) } else { Mat4::IDENTITY };
                // `.z`, the wheel's `+0x70` in turns (0x4384F3…0x43852F; 18…21 copy it, 0x438669…0x438726):
                // `Rx·Ry·Rz` is the channel's composition (0x43CA26 / 0x43CA38) in the engine's row
                // convention — x first, z last — so in the column products used here the roll is the
                // outermost, after the steer: the camber about the model's z
                let rz = Mat4::from_rotation_z(roll[idx] * std::f32::consts::TAU);
                for (k, (mesh, material, local)) in w.parts.iter().enumerate() {
                    // local has translation = pivot (every wheel `tr` is a pure translation); rotate
                    // about the pivot in model space, the lift before it: `tr · T · R`
                    let pivot = local.w_axis.truncate();
                    let m = lift(w.info.move_channel) * Mat4::from_translation(pivot) * MODEL_TO_BODY * rz * st * spin * body_to_model * Mat4::from_translation(-pivot) * *local;
                    items.push((sweep_key(w.late.get(k).copied().unwrap_or(false), w.order), DrawItem::new(*mesh, *material, to_body * m)));
                }
            }
            // the parts in the order 0x43C1B0's sort left the LOD's list (`body_order`, read
            // 2026-09-27: the VC6 `std::sort` of the whole list at load, reproduced by `vc6_sort`),
            // which 0x43C830 walks skipping the parts not in the pass (0x43C8AC…0x43C8E9) — so
            // the pass's parts keep their places in the sorted whole list. One article's meshes
            // share a place and keep their own order (the stable sort). The whole walk is made twice
            // (0x43CD24…0x43CD2E): the meshes of the second sweep ([`PartInfo::late`], the glass) come after
            // every mesh of the first.
            // (sorted as `(key, index)` pairs, the index breaking ties: a stable order, without moving the
            // fat items)
            order.clear();
            order.extend(items.iter().enumerate().map(|(i, (k, _))| (*k, i as u32)));
            order.sort_unstable();
            // a mirrored race: the x turned back above flips the parts' winding once more, and the car draw flips the view's cull
            // around them (0x443385 → 0x467F90 `3 − cull`, back at 0x44347F), so the body culls its back faces as in a plain race
            // (ISS48-MIRROR-CULL, GitHub #48: the port drew both faces, the cabin showed the body's inside and the windows went dark)
            out.extend(order.iter().map(|&(_, i)| DrawItem { mirrored: self.mirror, ..items[i as usize].1 }));
        }
    }

    /// The class count the LOD pick scales by (0x43A0DC…0x43A117): the 1-based number of the first
    /// LOD whose part list is empty (`R3DCarLOD` slot 6, 0x43ADF0, `+0x10`), 7 when none is.
    pub(super) fn lod_span(&self) -> i32 {
        self.lod_parts.iter().position(|&n| n == 0).map_or(7, |k| k as i32 + 1)
    }

    /// `R3DCar` slot 13, **0x439F90**, in a race past its camera test (0x43A060…0x43A3B0): the LOD
    /// class `+0x2C0`, or `None` when the car covers 3 pixels or less and is not drawn (0x43A2E8,
    /// the caller 0x443192).
    ///
    /// The class starts from `CLASS_BIAS[CARDETAIL]` = 5, 4, 3, 2, 1 (the dll's table, written into
    /// the push operand 0x43A086; the file's 0x5CD5B8 was 3, 3, 2, 2) and 1 more on a machine under
    /// 40 MB (`GlobalMemoryStatus` 0x53C3D0 — never here). **The dll cuts the replay test out** (its jump at 0x43A08A
    /// goes to 0x43A099, past the file's `cmp [0x657424], 2` / `jl`): `CARDETAIL` above 0 takes 1 off in
    /// a race and a replay alike, an opponent (`car+0x52C & 8`) at `CARDETAIL` 0 adds 1, and a traffic car
    /// (`& 0x10`) starts from 0. The car's box — `car+0x3A8` as `(x, y, z)`, `(−2x, y, z)` and
    /// `(x, y, −z)` about the draw origin, through the car's rows (0x43A18D…0x43A206) — is projected
    /// (0x539700), and `size` = the bit-trick roots of the two edges' squared screen lengths from
    /// the first point, × the virtual width (640 at 4:3, `virtual_width`) / screen width (0x43A26A…0x43A2E5). Then `t = max(1 − rsqrt₁₂₀ · √size,
    /// 0) · (N − bias − 1)` with the bit-trick `rsqrt(120)` (0x5F400000 − bits/2) and `N`
    /// [`Self::lod_span`]; `t · (t + 1) / 2` for all but traffic; the class is `bias + fistp(t −
    /// 0.5)`, within `0 … 7 − (CARDETAIL > 1 ? 2 : 1)` (0x43A305…0x43A3B0).
    pub fn lod_class(&self, view: &LodView, origin: Vec3, rotation: glam::Quat, half: Vec3, detail: u8, kind: CarKind) -> Option<u8> {
        let cd = detail as i32;
        let mut bias = CLASS_BIAS[(cd as usize).min(4)];
        if cd > 0 {
            bias -= 1;
        } else if kind == CarKind::Opponent {
            bias += 1;
        }
        if kind == CarKind::Traffic {
            bias = 0;
        }
        let span = self.lod_span() - bias;
        let screen = |p: Vec3| {
            let c = view.view_projection * (origin + rotation * p).extend(1.0);
            glam::Vec2::new(c.x / c.w * view.width * 0.5, c.y / c.w * view.height * 0.5)
        };
        let s0 = screen(Vec3::new(half.x, half.y, half.z));
        let s1 = screen(Vec3::new(-2.0 * half.x, half.y, half.z));
        let s2 = screen(Vec3::new(half.x, half.y, -half.z));
        let d1 = (s1 - s0).length_squared();
        let d2 = (s2 - s0).length_squared();
        // x87: the two roots summed and scaled on the stack, `fst` to a float for the root below
        let size = (bit_root(d1) as f64 + bit_root(d2) as f64) * (view.virtual_width as f64 / view.ref_width as f64);
        if size <= 3.0 {
            return None;
        }
        let rsqrt_120 = f32::from_bits(0x5F40_0000 - (120f32.to_bits() >> 1));
        let mut t = 1.0 - rsqrt_120 as f64 * bit_root(size as f32) as f64;
        if t < 0.0 {
            t = 0.0;
        }
        t *= (span - 1) as f64;
        if kind != CarKind::Traffic {
            t *= (t + 1.0) * 0.5;
        }
        let k = ((t - 0.5) as f32).round_ties_even() as i32;
        let max = 7 - if cd > 1 { 2 } else { 1 };
        let class = bias + k;
        Some(if class >= max { max } else { class.max(0) } as u8)
    }

    /// The translation channels after a class: 0x43E670 over the LOD objects `0 … class − 1`
    /// (0x43A3B6…0x43A3F8; the driver view jumps there with the class it had), each writing channel
    /// `m`'s `.y` from wheel `[0x5B36F0 + 4m]`'s `+0x68` — `(0, 1, 2, 3)`, or `(1, 0, 3, 2)` in a
    /// mirrored race (`[0x65742C]`, 0x43E6B1…0x43E6C2) — while its gate says one of the LOD's parts
    /// rides it. **The dll walks at least LOD 0**: its jump at 0x43A3B6 (dll 0x10001070) loads the class
    /// as 1 when it is 0 before the loop's entry test (0x43A3C4) while the loop's own bound re-reads
    /// the real class (0x43A3EC), so a car at class 0 walks LOD 0 once — the file's loop walked none.
    pub fn update_travel(&self, state: &mut CarLodState, compression: [f32; 4], mirror: bool) {
        let map = if mirror { [1, 0, 3, 2] } else { [0, 1, 2, 3] };
        for moves in self.lod_moves.iter().take((state.class as usize).max(1)) {
            for m in 0..4 {
                if moves[m] {
                    state.travel[m] = compression[map[m]];
                }
            }
        }
    }
}
