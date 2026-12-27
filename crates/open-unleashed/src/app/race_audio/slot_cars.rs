//! The cars in the audio slots.

use super::*;

impl App {
    /// The slot cars' pass 0x4A7080: their engines, horns, sirens and queued sounds.
    pub(super) fn audio_slot_cars(&mut self, view: u16, held: &[(usize, AudioCar)], held_before: &[(usize, AudioCar)]) {
        let (cam, mirror) = (self.camera.position, self.mirror);
        if let (Some(a), Some(ai)) = (&self.snd.audio, self.snd.ai_engines.as_mut()) {
            // `MIRROR` negates the pan angle before the atan2 that produces it (0x4A704D, 0x4A78C1
            // and the other four sites of `modes.md` §2.1), so flip the right vector with the world
            let pan_of = listener_pan_of(cam, self.camera.target, mirror);
            let st = &self.snd.audio_settings;
            let scene = nfs_audio::ai_engine::AiScene {
                detail: st.audio_quality,
                crowding: self.snd.crowding,
                spline_cam: view == nfs_game::camera::view::SPLINE,
                levels: nfs_audio::ai_engine::Levels { sfx: st.sfx_level, engine: st.engine_level, ambient: st.ambient_level },
            };
            // a car's distance, the cosine of its heading to the listener and its pan
            let heard = |rel: Vec3, forward: Vec3| {
                let d = rel.length();
                (d, if d > 0.1 { (rel / d).dot(forward) } else { 0.0 }, pan_of(rel))
            };
            for &(slot, key) in held {
                match key {
                    // AI engine loops (`engine-audio.md` §5): two crossfaded samples plus a road loop
                    AudioCar::Opponent(i) => {
                        let Some(o) = self.road.opponents.get(i) else { continue };
                        let set = self.road.opponent_sets.get(i).cloned().unwrap_or_default();
                        if set.is_empty() {
                            continue;
                        }
                        let rel = o.vehicle.position - cam;
                        let (d, cos, pan) = heard(rel, o.vehicle.forward());
                        let frac = nfs_audio::ai_engine::ai_rpm_frac(o.vehicle.rpm, o.specs.redline);
                        ai.update(
                            a,
                            slot,
                            &set,
                            nfs_audio::ai_engine::AiCarInput { rpm_frac: frac, distance: d, cos, speed16: nfs_audio::ai_engine::ai_speed_16(o.vehicle.v_long()) },
                            nfs_audio::ai_engine::Heard::still(pan),
                            scene,
                        );
                        // **A remote human's horn**. The cars in the audio slots are every car but the
                        // listener's own (0x4A7DC0, `0x5E8B34[]` less `[0x655F50]`), so another player's car is
                        // one of them and is voiced by 0x4A7080 like the rest; its `car+0x52C & 4` clear-arm
                        // (the honk timers of 0x4A750A…0x4A75BF, "every car but a human") is skipped for a human
                        // car, whose horn byte `car+0xD86` is read straight (0x4A7560…0x4A75AB): set → the same
                        // `Voice_play(slot + 0x27, 0xA + …)` as the AI honk, at the siren's distance law, every
                        // update; clear with the slot's flag `+0x655D80` up → the voice stops. `car+0xD86` is the
                        // block's `+0x3B` bit 1 (0x4992BF), the local pad's horn before the first block
                        // (0x499330), 0 for the AI arm (0x499279) — or, in an input-exchange race, the latched
                        // sample's bit 1 (`b0`, 0x48EC1C).
                        if let Some(n) = self.net.session.as_ref() {
                            let horn = if n.exchanging() {
                                n.seat_race_index(i).is_some_and(|r| n.latched(r as usize)[0] & 2 != 0)
                            } else {
                                n.owned_seats().contains(&i) && n.seat_arm(i).horn(self.net_launch.pad_buttons & 2 != 0)
                            };
                            if horn && self.tick % 32 == 1 {
                                tracing::debug!(target: "netplay", seat = i, slot, tick = self.tick, distance = d, "a remote human's horn is voiced (0x4A7080's human arm)");
                            }
                            ai.honk(a, slot, horn, d, nfs_audio::ai_engine::Heard::still(pan), self.snd.audio_settings.ambient_level);
                        }
                    }
                    // traffic uses the same cheap path. Its engine speed is real: `0x408360`
                    // computes `car+0xDB4 = carSpecs[0x60 + 4·gear] · car+0x35C` at 0x4084AD with
                    // the gear from `Traffic_pickGear` 0x408130 (`nfs_audio::ai_engine::ai_gear`):
                    // 1 under 2 m/s, 0 while reversing out of trouble (`car+0x104C == −1`), else
                    // the gear the speed calls for. *(Until 2026-09-26 this took `car+0x104C == −1`
                    // for the idle state — it is +1 from every spawn — so a moving traffic car or
                    // cop sat in the reverse slot, whose negative ratio pinned its loops at the
                    // bottom of their pitch; and it multiplied `car+0xEC0` for `car+0x35C`.)*
                    // The road loop's speed is `|car+0xD60|` = `|v · car+0x37C|` (0x4A7392…0x4A73B3,
                    // 0x408F20), not `car+0xEC0`.
                    AudioCar::Traffic(i) => {
                        let (Some(tr), Some(specs)) = (&self.road.traffic, &self.road.traffic_specs) else { continue };
                        let specs = tr.car_specs.get(i).unwrap_or(specs);
                        let Some(c) = tr.cars.get(i) else { continue };
                        let set = self.road.traffic_sets.get(i).cloned().unwrap_or_default();
                        if set.is_empty() {
                            continue;
                        }
                        let rel = c.position - cam;
                        let (d, cos, pan) = heard(rel, c.orientation.row(2) * c.dir);
                        let v = c.speed_estimate();
                        let gear = nfs_audio::ai_engine::ai_gear(v, c.gear.sense < 0.0, &specs.mps_per_rpm, specs.gear_slots, specs.redline);
                        let rpm = specs.ratio_slot(gear) * v;
                        let frac = nfs_audio::ai_engine::ai_rpm_frac(rpm, specs.redline);
                        ai.update(
                            a,
                            slot,
                            &set,
                            nfs_audio::ai_engine::AiCarInput { rpm_frac: frac, distance: d, cos, speed16: nfs_audio::ai_engine::ai_speed_16(c.velocity.dot(c.orientation.row(2))) },
                            nfs_audio::ai_engine::Heard::still(pan),
                            scene,
                        );
                        // The horn (`traffic.md` §12.3, `nfs_audio::ai_engine::HonkTimer`): the even
                        // tick's `0x4013D0` programs the slot's honk timers — HONK_HORN (mask 8) ⇒
                        // `Honk(car, 1)` 0x4A6D90, else with the horn byte `car+0xD86` set ⇒
                        // `Honk(car, 0)`; CRAZY_HORN (mask 0x1000) ⇒ `HonkPattern` 0x4A6DE0 with the
                        // pattern of `(gGameTick >> 3) & 3` — and 0x4A750A…0x4A75BF steps them here.
                        // Both actions are muted in the cops race: `[0x6573EC] != 1` gates HONK_HORN
                        // (0x4013EC) and CRAZY_HORN (0x401421). Traffic runs personality row 0,
                        // whose collision script is `HONK_HORN(2) END HONK_HORN(2) END` — so a car
                        // the player runs into leans on the horn. A car that got its slot in this
                        // update had none when the calls were made (they find no slot and do
                        // nothing). *(Until 2026-09-26 CRAZY_HORN sounded as a plain held honk.)*
                        // After the triggers, the oncoming car's random `HonkPattern(car, 2, 0x20, 8)`
                        // (0x401237; `TrafficCar::honk_tick` = the even tick it was drawn on).
                        let t = ai.honk_timer(slot);
                        if held_before.contains(&(slot, key)) {
                            let cops = self.road.cops_race;
                            if !cops && c.script.query(nfs_formats::scripts::mask::HONK_HORN).is_some() {
                                t.honk(true);
                            } else if t.horn {
                                t.honk(false);
                            }
                            if !cops && c.script.query(nfs_formats::scripts::mask::CRAZY_HORN).is_some() {
                                // the even tick's gGameTick, the one before this odd tick
                                t.pattern(nfs_audio::ai_engine::CRAZY_HORN_PATTERNS[((self.tick - 1) >> 3) as usize & 3]);
                            }
                            if c.honk_tick == Some(self.tick - 1) {
                                t.pattern(nfs_audio::ai_engine::ONCOMING_HONK_PATTERN);
                            }
                        }
                        let step = t.step();
                        if step != nfs_audio::ai_engine::HonkStep::Idle {
                            tracing::debug!(slot, car = i, ?step, timer = t.timer, "traffic honk timer");
                        }
                        ai.honk(a, slot, step == nfs_audio::ai_engine::HonkStep::Play, d, nfs_audio::ai_engine::Heard::still(pan), self.snd.audio_settings.ambient_level);
                    }
                    // a cop is an AI car like the traffic (`AIHigh_Cop`): 0x4A7080 treats every slot
                    // car alike (bank = its catalogue sound set, voice `slot + 6`), and its engine
                    // speed is 0x408360's `carSpecs[0x60 + 4·gear] · car+0x35C` with 0x408130's gear
                    // (`ai_gear`, as the traffic above), off its own `.sim`
                    AudioCar::Police(i) => {
                        let Some(c) = self.road.police.as_ref().and_then(|p| p.cars.get(i)) else { continue };
                        let (Some(set), Some(specs)) = (self.road.police_sets.get(i), self.road.police_specs.get(i)) else { continue };
                        if set.is_empty() {
                            continue;
                        }
                        let rel = c.position - cam;
                        let (d, cos, pan) = heard(rel, c.orientation.row(2) * c.dir);
                        let v = c.speed_estimate();
                        let gear = nfs_audio::ai_engine::ai_gear(v, c.gear.sense < 0.0, &specs.mps_per_rpm, specs.gear_slots, specs.redline);
                        let rpm = specs.ratio_slot(gear) * v;
                        let frac = nfs_audio::ai_engine::ai_rpm_frac(rpm, specs.redline);
                        tracing::debug!(slot, cop = i, gear, rpm, frac, "cop engine");
                        ai.update(
                            a,
                            slot,
                            set,
                            nfs_audio::ai_engine::AiCarInput { rpm_frac: frac, distance: d, cos, speed16: nfs_audio::ai_engine::ai_speed_16(c.velocity.dot(c.orientation.row(2))) },
                            nfs_audio::ai_engine::Heard::still(pan),
                            scene,
                        );
                    }
                }
            }
        }
        // the police sirens (`sfx.md` §6): a cop with its lights on sounds SND_coll 6 / 8 by its
        // audio slot's parity, full on top of the listener and silent from 70 m
        if let (Some(a), Some(s), Some(pol)) = (&self.snd.audio, self.snd.sfx.as_mut(), self.road.police.as_ref()) {
            let pan_of = listener_pan_of(cam, self.camera.target, mirror);
            for &(slot, key) in held {
                let AudioCar::Police(i) = key else { continue };
                let Some(c) = pol.cars.get(i) else { continue };
                let rel = c.position - cam;
                let d = rel.length();
                let pan = pan_of(rel);
                s.siren(a, slot, c.active && c.lights, d, nfs_audio::ai_engine::Heard::still(pan), self.snd.audio_settings.ambient_level);
            }
        }
        if let (Some(a), Some(s)) = (&self.snd.audio, self.snd.sfx.as_mut()) {
            let (target, view_0c) = (self.camera.target, view == nfs_game::camera::view::TV);
            for &(slot, key) in held {
                let pos = match key {
                    AudioCar::Opponent(i) => self.road.opponents.get(i).map(|o| o.vehicle.position),
                    AudioCar::Traffic(i) => self.road.traffic.as_ref().and_then(|tr| tr.cars.get(i)).map(|c| c.position),
                    AudioCar::Police(i) => self.road.police.as_ref().and_then(|p| p.cars.get(i)).map(|c| c.position),
                };
                let (Some(pos), Some(q)) = (pos, self.snd.ai_sfx.get(&key)) else { continue };
                if !q.entries().is_empty() {
                    tracing::debug!(slot, car = ?key, entries = q.entries().len(), "ai sfx queue");
                }
                s.drain_ai(a, slot, q, (pos - cam).length(), view_0c, listener_pan(cam, target, mirror, pos));
            }
        }
    }
}
