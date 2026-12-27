//! The race's audio update of the odd 32 Hz tick (`0x4A8120`), moved out of the simulation file unchanged. It is a **sim file** for the
//! build fingerprint: the loop producers of the even tick (`tick_loop_producers`) draw the game's shared random stream whether or not a sound device is up.

use crate::*;
use nfs_game::track_id::TrackId;

mod player;
mod slot_cars;

impl App {
    /// The point the player's audio measures from: `car+0x330` of the car the camera follows (a
    /// network replay's viewed car, as [`Self::car_pos`] takes it, else the player's own) — the
    /// physics position, not the draw origin.
    pub(super) fn audio_car_position(&self, v: &Vehicle) -> Vec3 {
        Self::viewed_seat_of(self.replay_net.as_ref(), self.replay_view)
            .and_then(|k| self.road.opponents.get(k))
            .map_or(v.position, |o| o.vehicle.position)
    }

    /// **The odd tick's audio update** (`0x4A8120`, see the comment above its call in [`Self::simulate`]):
    /// the speech service, the thunder, the audio slots and the cars in them, the queues' drain, the
    /// ambience, the car effects, the music, the tunnel reverb, the player's engine and SFX. Moved out
    /// of `simulate` unchanged; `view` is the camera view id, taken by `simulate` before the car was borrowed. The loop
    /// producers run on the even tick ([`Self::tick_loop_producers`]).
    pub(super) fn simulate_audio(&mut self, view: u16) {
        if self.vehicle.is_none() || self.world.is_none() {
            return;
        }
        // the speech service 0x4B0A20 is the audio update's first call (0x4A813A) — on the odd
        // tick, after race over (0x4150D9) has asked whether the announcer is busy. *(Until
        // 2026-09-26 the port ran it on every tick.)* A playback at double speed says nothing
        // (0x4B0915: `[0x5E99F4] >= 2` and `[0x606864] == 3`).
        let double = self.replay.speed == nfs_game::replay::Speed::Double
            && self.replay.stream.as_ref().is_some_and(|r| matches!(r.mode, nfs_game::replay::Mode::Playing | nfs_game::replay::Mode::Exhausted));
        if let (Some(a), Some(sp)) = (&self.snd.audio, &self.snd.speech) {
            sp.set_level(self.snd.audio_settings.speech_level);
            sp.update(a, double);
        }
        // the speech service 0x4B0A20 is also the pump of the streamed-patch loads: it installs one finished bank and
        // issues the queued reads (`Ambience::bank_pump`), so a bank the ambience requested at update `u` can play from
        // update `u + 2` on
        if let Some(amb) = self.snd.ambience.as_mut() {
            amb.bank_pump();
        }
        // the thunder's countdown 0x4A8380 is the update's second call (0x4A813F): a strike's call
        // 0x4A8340 (the sky's `ThunderCall`, drawn in the strike) sets it going, and at the end of
        // it the patch plays on the ambience's `track.viv` banks
        if let Some(call) = self.sky.as_mut().and_then(|s| s.take_thunder())
            && let Some(amb) = self.snd.ambience.as_mut()
        {
            amb.thunder.call(call.lead, call.pan, call.draw);
        }
        if let (Some(a), Some(amb)) = (&self.snd.audio, self.snd.ambience.as_mut()) {
            amb.thunder_update(a);
        }
        // `0x443EE0`: the player's car is open (`noroof` or `.CABRIODOWN`), not a camera test
        let open_car = self.player_car_open();
        // `Voice_play`'s strip filter (0x4A9FA8…0x4AA03B, `nfs_audio::mixer::voice_play_filter`):
        // 3000 Hz on every updated voice of the SFX / AI / ambience banks in the cockpit —
        // `[0x627F43] & 8` (view ≤ 1), `0x443EE0` answering 0 (the player's car closed) and the
        // view word not 0 / 0xF — open (0xFFFF) elsewhere, nothing at `AUDIOQUALITY` ≥ 2.
        // *(Until 2026-12-14 the port read `0x443EE0` as "not the driver view" and filtered the
        // 550 Spyder's and a roof-down cabriolet's driver view too.)*
        {
            let cockpit = nfs_game::camera::cockpit_filtered(view, view <= 1, open_car);
            let filter = nfs_audio::mixer::voice_play_filter(false, self.snd.audio_settings.audio_quality, cockpit);
            if let Some(s) = self.snd.sfx.as_mut() {
                s.filter = filter;
            }
            if let Some(ai) = self.snd.ai_engines.as_mut() {
                ai.filter = filter;
            }
            if let Some(amb) = self.snd.ambience.as_mut() {
                amb.filter = filter;
            }
        }
        let mirror = self.mirror;
        // **The audio car slots** (0x4A7DC0, `nfs_audio::slots`): only the nearest
        // `{4, 2, 1}[AUDIOQUALITY]` cars inside 300 m of the listener are heard — their engines,
        // horns and sirens all run on the slot's voices (engine `slot + 6`, 0x4A7080) — and a car
        // keeps its slot while it stays among them. The port had given every opponent and every
        // traffic car its own engine voices, and each cop a siren by its index in the police list.
        // The walk is the car list's own order (`0x5E8B34`: the human, the opponents, the cops,
        // then the traffic — `Race_setCars` 0x4ECF00, `modes.md` §1), which only breaks exact ties
        // *(until 2026-09-26 the port walked the traffic before the cops)*
        let cam = self.camera.position;
        let count = nfs_audio::slots::slot_count(self.snd.audio_settings.audio_quality);
        let mut cars: Vec<(AudioCar, f32)> = Vec::new();
        for (i, o) in self.road.opponents.iter().enumerate() {
            cars.push((AudioCar::Opponent(i), (o.vehicle.position - cam).length()));
        }
        if let Some(pol) = &self.road.police {
            for (i, c) in pol.cars.iter().enumerate().filter(|(_, c)| c.active) {
                cars.push((AudioCar::Police(i), (c.position - cam).length()));
            }
        }
        if let Some(tr) = &self.road.traffic {
            for (i, c) in tr.cars.iter().enumerate().filter(|(_, c)| c.active) {
                cars.push((AudioCar::Traffic(i), (c.position - cam).length()));
            }
        }
        // who held which slot through the last update: the even tick's `Honk` / `HonkPattern` calls
        // (0x4013D0) found their cars in that table, before 0x4A7DC0 re-deals it below
        let held_before: Vec<(usize, AudioCar)> = self.snd.slots.held().collect();
        let released = self.snd.slots.update(count, cars.iter().copied());
        if let Some(a) = &self.snd.audio {
            for (slot, _) in &released {
                if let Some(ai) = self.snd.ai_engines.as_mut() {
                    // voices stopped and the honk timer zeroed (0x4A801B / 0x4A80E7)
                    ai.release(a, *slot);
                }
                if let Some(s) = self.snd.sfx.as_mut() {
                    s.siren(a, *slot, false, 0.0, nfs_audio::ai_engine::Heard::still(0), 0);
                    // 0x4A7FF8 / 0x4A80BD: the slot's loop voice `slot + 0x22` too
                    s.stop_ai_loop(a, *slot);
                }
            }
        }
        // the crowding factor over the slot table's cars (0x4A8199)
        let held: Vec<(usize, AudioCar)> = self.snd.slots.held().collect();
        let crowding = crowding_factor(held.iter().filter_map(|(_, k)| cars.iter().find(|c| c.0 == *k).map(|c| c.1)));
        self.snd.crowding = crowding;
        // 0x4A8236…0x4A823D: the slot cars' pass 0x4A7080 — engines, horns, sirens — runs only
        // while AmbientLevel `[0x5D1750] > 0`; at 0 none of them is started or updated (the slot
        // table itself, 0x4A7DC0 above, is kept regardless)
        let slot_cars_on = self.snd.audio_settings.ambient_level > 0;
        if slot_cars_on {
            self.audio_slot_cars(view, &held, &held_before);
        }
        let (Some(v), Some(w)) = (self.vehicle.as_ref(), self.world.as_ref()) else { return };
        for q in self.snd.ai_sfx.values_mut() {
            q.clear();
        }
        // track ambience: a quarter of the elements per update (0x4AEF30)
        if let (Some(a), Some(amb)) = (&self.snd.audio, self.snd.ambience.as_mut()) {
            let cam = self.camera.position;
            let fwd = (self.camera.target - cam).normalize_or_zero();
            let side = Vec3::Y.cross(fwd).normalize_or_zero() * if mirror { -1.0 } else { 1.0 };
            // panBase: the angle of the player car's forward `car+0x3D0` on the same axes
            // (0x4A7A4E…0x4A7AAC)
            let pan_base = nfs_audio::mixer::pan_angle(v.forward().dot(side), v.forward().dot(fwd));
            amb.update(a, self.tick, cam.into(), side.into(), fwd.into(), pan_base);
            // The autobahn train's ambient emitter (`engine-audio.md` §7.4's second, unconditional
            // loop — not phased like the `.scn` elements above): `sound.ambience_index` is only
            // `Some` on the one track that has it. `p1`/`p2` come from the object's own path
            // (`AnimatedSound::eval_pair`, `0x4AEF30`'s `EvalPos(tick)`/`EvalPos(tick+0x20)`).
            if let Some(sound) = self.world.as_ref().and_then(|w| w.animated_sound.as_ref())
                && let Some(idx) = sound.ambience_index
            {
                let (p1, p2) = sound.eval_pair(self.tick);
                amb.sync_animated(idx, p1, p2);
            }
            amb.update_animated(a, self.tick, cam.into(), side.into(), fwd.into(), pan_base);
        }
        // **0x443640** (`GameTick` 0x4150ED, the odd tick, right before the update below): the
        // walk of every `R3DObject` on `[0x6115F0]` calling its **slot 8** — for an `R3DCar`,
        // 0x438420: `0x43EF80([this+0x704], 1)` unless the front end is up (`[0x65B928]`), with
        // neither the draw nor slot 7's camera gate (0x4383D8…0x43840C) in front of it. So every
        // car's effects are driven at 32 Hz whether it is drawn or not, the camera's own car in
        // the bumper and driver views too; the draw's drive (slot 7, `draw_cars`) comes on top.
        // *(Read 2026-09-30 (DDD); until then the port drove a car's effects only when it drew
        // it.)* The list's order (traffic, cops, opponents, each last slot first, the player
        // last — `particles.md` "The order between cars") is kept, though the drive consumes no
        // random numbers and so no order shows. MEDIUM: the traffic the port simulates are its
        // active cars; an inactive slot's `R3DCar` is driven too in the original, from a sim car
        // the port does not keep (0x43EF80 lights nothing at zero slip and zero speed).
        // the drive's `wet`, the sky's field 5 at the eye's slice (`weather_strengths`, spelled
        // out: `v` holds `self` here)
        let wet = self.track_wet_at(self.cam_slice.unwrap_or(0) as i32).unwrap_or(0.0) > 0.1;
        let eye = self.camera.position;
        if let Some(fx) = self.car_effects.as_mut() {
            let n_opp = self.road.opponents.len();
            let n_pol = self.road.police.as_ref().map_or(0, |p| p.cars.len());
            use nfs_game::car_effects::CarInput;
            if let Some(tr) = &self.road.traffic {
                for (i, b) in tr.cars.iter().zip(tr.bodies.iter()).enumerate().rev().filter(|(_, (c, _))| c.active).map(|(i, (_, b))| (i, b)) {
                    fx.drive(1 + n_opp + n_pol + i, &CarInput::from_vehicle(b), eye, wet, true);
                }
            }
            if let Some(pol) = &self.road.police {
                for (i, c) in pol.cars.iter().enumerate().rev() {
                    fx.drive(1 + n_opp + i, &CarInput::from_vehicle(&c.body), eye, wet, true);
                }
            }
            for (i, o) in self.road.opponents.iter().enumerate().rev() {
                fx.drive(1 + i, &CarInput::from_vehicle(&o.vehicle), eye, wet, true);
            }
            fx.drive(0, &CarInput::from_vehicle(v), eye, wet, true);
        }
        // the cars' effects, 0x43F660 (`GameTick` 0x4150F2, the odd tick, before the trigger
        // sweep): each car driven since the last one runs its eleven systems once, and the draw
        // set is emptied (`nfs_game::car_effects`)
        if let (Some(fx), Some(p)) = (self.car_effects.as_mut(), self.track_particles.as_mut()) {
            fx.update(p.rng_mut(), self.draw_distance);
        }
        // the trigger sweep 0x470BB0 (`GameTick` 0x4150F7, the odd tick, after the audio update):
        // each type-4 trigger is tested against the first car of `[0x5E8B34]`, the human — `hit`
        // 0x4706C0, the heading 0x470AD0, the direction of travel 0x4709C0 and the speed window
        // 0x470B60, `CTriggerElem::test`'s parts — and on a pass (every tick: `+0x9C`, the
        // fire-once flag, is 0 in every shipped trigger, 0x470D2E…0x470D3D; `+0xE0`'s chime is
        // for types 0/1 only) its `+0xD8` element gets `0x4AC0E0(1)` when it is a Type-1
        // `CAudioElem` with a PatchID (0x470D5F…0x470DB3) — the ambience plays it on its next visit
        if !self.snd.audio_triggers.is_empty() {
            let probe = nfs_game::skill::TriggerCar {
                position: v.position,
                wheels: std::array::from_fn(|i| v.wheels[i].world_pos - Vec3::Y * v.ride_height),
                forward: v.forward(),
                velocity: v.velocity,
                speed: v.horizontal_speed(),
            };
            for t in self.snd.audio_triggers.iter().filter(|t| t.test(&probe)) {
                let flagged = self.snd.ambience.as_mut().map(|amb| amb.fire(t.link));
                tracing::debug!(element = t.link, ?flagged, "type-4 audio trigger fired (0x470BB0 -> 0x4AC0E0)");
            }
        }
        // end-of-stream advance through the playlist (0x4ADD6D)
        if let (Some(a), Some(m)) = (&self.snd.audio, self.snd.music.as_mut()) {
            // the shuffled advance's `0x538040() + GetTickCount()` (0x4ADDA0…0x4ADDA7): the shared
            // generator `fe_rng` and the wall clock's milliseconds — PORT-DEVIATION D20 for the time
            // since Windows started (as `I_MUSIC`'s pick); drawn only when a song ended with the
            // shuffle on
            let rng = &mut self.fe_rng;
            let ms = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_or(0, |d| d.as_millis() as u32);
            m.update(a, &mut || rng.next_u32().wrapping_add(ms));
        }
        // tunnel reverb (`engine-audio.md` §4.7): the enclosure test every audio update, then the
        // level that snaps to 100 under a road deck and decays 100 → 68 → 36 → 8 on the way out
        if let Some(a) = &self.snd.audio {
            let in_tunnel = w.in_tunnel(v.position);
            // the two parameters are the buses `[0x6B4A0C]` / `[0x6B4A0D]` every voice's send is
            // taken from (0x565CD0 → 0x589D70)
            if let Some(p) = self.snd.reverb.update(in_tunnel, false, false) {
                a.set_env(p.p20, p.p80);
            }
        }
        self.audio_player_engine(view, open_car);
        self.audio_player_sfx(view, open_car);
    }

    /// **The loop producers of `Car_postImpact` 0x410280** (Sc32 priority 0x32, so the **even** tick, after the collision pass):
    /// every car's `Car_bodyScrapeSfx` 0x40FFF0 → `Car_squealSfx` 0x40FBC0, in slot order — the player, the opponents, the
    /// cops, the traffic. 0x40FFF0's one caller is 0x410280, so its roof-scrape draw (0x4100F8) falls in the even tick; the
    /// odd tick's audio update 0x4A8120 only drains the queues. *(Until 2026-12-08 the port produced them inside the audio
    /// update: a car on its roof drew one tick late, live in PHYS-SCEN2 `roll`, `RE/notes/REFERENCE-2026-12-08-PHYS-SCEN2.md`;
    /// and the player's own producer ran only with a sound device.)* Not modelled: the interleave with each car's other
    /// post-impact work (the traffic's crash countdown and reset), which only an order of draws in one tick could show.
    pub(super) fn tick_loop_producers(&mut self, exch_humans_now: Vec<HumanCar>) {
        let Some(v) = self.vehicle.as_ref() else { return };
        let Some(w) = self.world.as_ref() else { return };
        // 0x40FBC8…0x40FC0D: `[0x606AE0]` (the track is `autobahn`, 0x414DFF…0x414E11) and
        // nothing overhead (0x473330 at `car+0x330`, the lowest patch more than 3.5 m up)
        let autobahn = self.track.name.eq_ignore_ascii_case(TrackId::Autobahn.name());
        let wet = |p: Vec3| autobahn && w.overhead_flags(p) == 0;
        // the player's own, with its `.sim` class (`carInfo+0x1C0`)
        let player_class = self.specs.class.min(2);
        // the player's loop producers **0x40FFF0 → 0x40FBC0** (`Car_postImpact` 0x410280), the
        // opponents' own ([`SfxQueue::produce_loops`]): upright (`car+0x3A0 > 0.2`) the squeal
        // pair on the front / rear channels, gated on `car+0x424 < 0.1` and `car+0x3A0 > 0.5`;
        // on its side or roof the CarBody × surface scrape on the **rear** channel only, or its
        // stop — the front channel gets no entry, so a front squeal left playing is not
        // stopped there. The entries are walked last-first (0x4A7AF8…0x4A7C97) into 0x4A93C0
        // on voices 0x12 / 0x14. *(Until 2026-09-27 the port hard-stopped the front loop at
        // every scrape tick and released both channels whenever the car was not upright.)*
        // (an exchange race, or its `--resim`, produces it below, in registration order)
        if !self.net.session.as_ref().is_some_and(|n| n.exchanging()) && self.resim.is_none() {
            self.snd.player_loops.produce_loops(&racer_loop_input(v, player_class, wet(v.position), true), nfs_game::rng::rand16);
        }
        // Every non-player car's loop producer `Car_bodyScrapeSfx` 0x40FFF0 → `Car_squealSfx`
        // 0x40FBC0 (from `Car_postImpact` 0x410280, every full car), then the drain 0x4A73DE of
        // each slot car's queue inside 0x4A7080 (`CollisionSfx::drain_ai`), then 0x498220's clear of
        // every car's count. The squeal needs the wheel slips only `Car_simulate` 0x49FD30 writes —
        // an opponent's; a traffic car or a cop runs 0x408360 instead (`traffic.md` §21.5), so its
        // are 0 and it only ever produces the roof scrape, whose draw is the game's LCG
        // `[0x5D1028] · [0x5D102C]` (0x4100F8…0x41011E) — `nfs_game::rng::rand16`, the stream the
        // AI draws from, as the player's. *(Until 2026-09-26 both took the collision bank's own
        // generator, an approximation.)*
        // not gated on the sound device: the draws belong to the game stream
        let q = &mut self.snd.ai_sfx;
        // **Input exchange:** every human car's producer runs in registration order — the local car
        // among the seats, where the port runs it after them (below) — so that the draws on the shared
        // stream fall to the same car on every machine (`Car_postImpact` 0x410280 walks the cars in
        // slot order, `network.md` §11.18)
        let racer_order: Vec<HumanCar> = if exch_humans_now.is_empty() { (0..self.road.opponents.len()).map(HumanCar::Seat).collect() } else { exch_humans_now };
        for h in racer_order {
            let HumanCar::Seat(i) = h else {
                self.snd.player_loops.produce_loops(&racer_loop_input(v, player_class, wet(v.position), true), nfs_game::rng::rand16);
                continue;
            };
            let o = &self.road.opponents[i];
            let input = racer_loop_input(&o.vehicle, o.specs.class.min(2), wet(o.vehicle.position), false);
            q.entry(AudioCar::Opponent(i)).or_default().produce_loops(&input, nfs_game::rng::rand16);
        }
        if let Some(pol) = &self.road.police {
            for (i, c) in pol.cars.iter().enumerate().filter(|(_, c)| c.active) {
                let input = ai_loop_input(&c.body, c.speed_estimate(), c.racer_distance, wet(c.body.position));
                q.entry(AudioCar::Police(i)).or_default().produce_loops(&input, nfs_game::rng::rand16);
            }
        }
        if let Some(tr) = &self.road.traffic {
            for (i, (c, b)) in tr.cars.iter().zip(tr.bodies.iter()).enumerate().filter(|(_, (c, _))| c.active) {
                let input = ai_loop_input(b, c.speed_estimate(), c.racer_distance, wet(b.position));
                q.entry(AudioCar::Traffic(i)).or_default().produce_loops(&input, nfs_game::rng::rand16);
            }
        }
    }
}

/// `Car_squealSfx` 0x40FBC0's inputs for a racer driven by `Car_simulate` 0x49FD30 (the player or an opponent): `car+0x3A0`,
/// `car+0x424`, `car+0x35C` as `Car_ground` stored it (0x4100AF reads the field, 0x49BEA9…0x49BF02 wrote it), the wheel slips,
/// `car+0x78 = 0` (0x417190 for a racer, `car+0x52C & 1`, 0x4171A5) and `car+0x464` (0x40FC1B, 0x4100BB), the body's surface
/// nibble. `wet` is `[0x606AE0]` && 0x473330 == 0 (0x40FBC8…0x40FC0D).
fn racer_loop_input(b: &Vehicle, tyre_class: usize, wet: bool, human: bool) -> nfs_audio::sfx::LoopInput {
    nfs_audio::sfx::LoopInput {
        cos_tilt: b.cos_tilt,
        body_height: b.body_height,
        speed_est: b.speed_est,
        front_slip: b.wheels[0].slip + b.wheels[1].slip,
        rear_slip: b.wheels[2].slip + b.wheels[3].slip,
        racer_distance: 0.0,
        tyre_class,
        surface_nibble: b.surface_nibble(),
        wet,
        human,
    }
}

/// The same for a cop or a traffic car, driven by 0x408360 (`traffic.md` §21.5): no wheel slips, tyre class 0, its own speed
/// estimate and `car+0x78`, the distance 0x417190 measured to the nearest racer.
fn ai_loop_input(b: &Vehicle, speed_est: f32, racer_distance: f32, wet: bool) -> nfs_audio::sfx::LoopInput {
    nfs_audio::sfx::LoopInput {
        cos_tilt: b.cos_tilt,
        body_height: b.body_height,
        speed_est,
        front_slip: 0.0,
        rear_slip: 0.0,
        racer_distance,
        tyre_class: 0,
        surface_nibble: b.surface_nibble(),
        wet,
        human: false,
    }
}
