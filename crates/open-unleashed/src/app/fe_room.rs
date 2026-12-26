//! The front end's 3D rooms (garage, dealer, track rooms): loading, cars, paints and their draw items.

use crate::*;

impl App {
    /// The room on show — the room object `[fe+0xE8]`, which is the one the screen names in its
    /// `room=` (`RE/notes/frontend-3d.md` §1) except while the last screen's room is still going
    /// out.
    pub(crate) fn fe_room_of(&self) -> Option<&'static nfs_game::room::Room> {
        self.fe.room_obj.map(|(r, _)| r)
    }

    /// The room the **bottom layer's** screen names in its `room=` (its slot 0x8C).
    ///
    /// **Not the top screen's (read 2026-10-02).** Both places that compare or make the
    /// room take the screen from the **first** element of the layer vector `[fe+0xD8]`, the
    /// bottom layer — the tick 0x4D2570 at 0x4D26E7…0x4D26F8 (`[[[fe+0xD8]]]`: the layer record's
    /// pending screen `[+4]`, else its screen `[+0]`) and 0x4D1BD0 (run on every open, 0x4D23DA) at
    /// 0x4D1BDA…0x4D1BEB, which sends the room / background / callback list out (slot 0x7C) only
    /// when *that* screen names another one — while the input dispatch 0x4D2850 and the
    /// pop at 0x4D26A3 take the **last** element as the top. So a layer pushed over a screen
    /// (`offset > 0`: `settings` over `garage` / `QuickRace`, `repair`, `selectname`, …) never
    /// changes the room: the covered screen's room stays lit behind the overlay (the running
    /// original shows the garage's walls, floor and car behind `settings`' oval, COVERAGE 14.93),
    /// where the port used to swap in the top screen's `ID_NONE` (`FEEmpty3DRoom`, "just the car").
    ///
    /// The **pending** screen's when one waits on that layer's `+4` (FE-OUTTRANS): the old room
    /// goes out alongside the screen going out, and the one made when it is down is the next
    /// screen's (0x4D2816 reads the same pending-else-current screen).
    pub(crate) fn fe_screen_room(&self) -> Option<&'static nfs_game::room::Room> {
        nfs_game::room::room(&self.fe_base_attr("room").unwrap_or_default())
    }

    /// The **bottom layer's** screen — the first element of the layer vector `[fe+0xD8]`
    /// (`[[[fe+0xD8]]]`, pending else current: 0x4D2570 0x4D26E7…0x4D26F8, 0x4D1BD0
    /// 0x4D1BDA…0x4D1BEB) — which names the front end's background `[fe+0xE4]` (slot 0x84), callback
    /// list `[fe+0xE0]` (slot 0x88), room `[fe+0xE8]` (slot 0x8C) and music (slot 0x94) objects.
    /// The port keeps the covered layers in `layout_under` (bottom first)
    /// and the top one in `layout_preview`, so with no layer under it the screen on show is the
    /// bottom one.
    pub(crate) fn fe_base_layout(&self) -> Option<&nfs_game::layout::LayoutScreen> {
        self.fe.layout_under.first().map(|(_, u)| u).or(self.fe.layout_preview.as_ref())
    }

    /// The room object's part of the front end's tick 0x4D2570: advance its transition (+0x80,
    /// 0x4D2738); once it is down (0x4E0E10) delete it (0x4D275D); and with none, make the one
    /// the screen on show names, open it and start it in (0x4D280E…0x4D283E) — on the same tick.
    pub(crate) fn fe_room_tick(&mut self, dt_ms: u32) {
        if let Some((_, t)) = self.fe.room_obj.as_mut() {
            *t = t.advance(dt_ms);
            if matches!(t, nfs_game::layout::Transition::Out { .. }) && t.done() {
                self.fe.room_obj = None;
            }
        }
        // 0x4D279A: not while the front end is closing (`[fe+0xF0]`, FE-EXITOUT)
        if self.fe.room_obj.is_none() && !self.fe.closing {
            self.fe_room_create();
        }
    }

    /// 0x4E7870 with the screen's `room=`, then the room's open and its in (slot 0x78, 0x4E09A0).
    pub(crate) fn fe_room_create(&mut self) {
        self.fe.room_obj = self.fe_screen_room().map(|r| (r, nfs_game::layout::Transition::In { frames: nfs_game::layout::TRANS_DELAY_FRAMES, ms: 0 }));
    }

    /// Load the room's models and the car that stands in it, keeping whatever is already loaded.
    pub(crate) fn load_fe_room(&mut self) {
        let Some(room) = self.fe_room_of() else {
            self.fe_room_models_release();
            return;
        };
        // the car the screen's own `NFS5.3DCAR` names — with `positiontype` 0 the room owns it
        // the cars the screen's `NFS5.3DCAR` widgets name. `positiontype` 0 hands the car to the
        // room; 1, 2 and 3 put one of their own at a fixed spot (`RE/notes/frontend-3d.md` §4). A
        // source the port cannot resolve falls back to the car the front end has selected, as the
        // accessor answers elsewhere.
        // the model **and its body style** — `nfs5.car +0x1C0`, which is what picks the `[styleN]`
        // section (`car-model.md`, `applyStyle` 0x437B00)
        let fallback = self.fe.menu.as_ref().and_then(|m| m.car()).map(|c| (c.model.clone(), c.variant));
        let mut widgets = self
            .fe.layout_preview
            .as_ref()
            .map(|l| l.car_3d())
            .unwrap_or_default();
        // **The covered layers' room-car widgets (read 2026-09-30).** Every layer's screen
        // ticks (0x4D2570's first loop calls `[screen]->slot 0x80` for each of `[fe+0xD8]`, no
        // cover test) and a `positiontype` 0 `NFS5.3DCAR`'s tick 0x4C0520 → 0x4BFFD0 → 0x4BFEE0
        // hands its car to **the room on show** (`[[0x65B928] + 0xE8]->slot41(car)`, 0x4BFEEC…
        // 0x4BFF0A, the base 0x4E7950 `[room+0x26C] = car`), whichever screen owns the widget: so a
        // screen with no such widget of its own that covers one — every shipped overlay: `settings`
        // over `garage` / `QuickRace` / `factorydriver`, `victorymessage` over `VictoryRoom`,
        // `testdriveoval` over `dealership`, all with `room=ID_NONE`, `FEEmpty3DRoom` "just the
        // car" (0x4E96E0) — shows the covered screen's car in its own room. Layers tick bottom
        // first, so the last widget to write wins: the topmost covered layer that has one.
        // (Not `slot 0xA0` as an earlier note said: 0x4D3040's loop reaches each widget's slot 26,
        // which for `FECar3DControl` (vtable 0x5B5878) is the base stub 0x5258A0 `ret 4`. The car of
        // a `positiontype` ≠ 0 widget is queued by slot 25 0x4C0A90 in 0x4D31CD's loop over the same
        // layers — only `carcompare` and `usedcardamage` have such widgets and nothing is ever
        // pushed over either, so covered views of that kind are not carried: APPROXIMATION, no
        // shipped case.)
        // (formerly approximation, MEDIUM — closed by 329adc1a, confirmed on the Wine original: the covered garage car shows behind the oval) was not read: that a covered screen's tick 0x80 reaches its
        // widgets' tick 0x4C0520 with no cover test, and that `FEEmpty3DRoom`'s slot 41 stores the car.
        // A dx7 capture of `settings` over `garage` decides it (a faint car behind the oval or none).
        if !widgets.iter().any(|w| w.position().is_none())
            && let Some(covered) = self
                .fe
                .layout_under
                .iter()
                .rev()
                .map(|(_, u)| u.car_3d().into_iter().filter(|w| w.position().is_none()).collect::<Vec<_>>())
                .find(|v| !v.is_empty())
        {
            widgets.extend(covered);
        }
        let mut wanted: Vec<(usize, String, i16, Vec<[i16; 3]>, Paint, Option<i8>)> = Vec::new();
        for w in &widgets {
            // An empty used-car lot has no car for the box either: the widget's model query 0x4BFFD0 clears `[+0x1AC]`
            // (0x4BFFF9) and slot 25 (0x4C0A90) queues nothing. On the running original (2026-12-15) the box is empty.
            let base = w.accessor.as_deref().map(|a| a.split('(').next().unwrap_or(a).trim());
            if base == Some("UsedCar.Car") && self.used_car().is_none() {
                // nor the picture of the last car that stood in it, once the lot is bought out
                if let Some(l) = self.fe.layout_preview.as_mut() {
                    l.set_car_view(w.index, None);
                }
                continue;
            }
            let model = self
                .logo_car(w.accessor.as_deref(), w.othersource.as_deref())
                .map(|c| (c.model.clone(), c.variant, self.fe_car_swaps(w.accessor.as_deref(), c), self.fe_car_paint(w.accessor.as_deref(), c), self.fe_car_decal(w.accessor.as_deref())))
                .or_else(|| {
                    // **An empty garage stands no car in its room** (PA-SRV2): `OwnedCars.Car` is
                    // resolved here, it just has no car — a profile with an empty garage (a fresh
                    // one), on the running original's `garage` screen, shows the bare room, the
                    // "no cars of your own" caption and the buttons grey; only a source this port
                    // cannot resolve takes the front end's selected car (below).
                    let empty_garage = w.accessor.as_deref().is_some_and(|a| a.split('(').next().unwrap_or(a).trim() == "OwnedCars.Car")
                        && self.career.as_ref().is_some_and(|c| c.career.garage.is_empty());
                    if empty_garage {
                        return None;
                    }
                    fallback.clone().map(|(m, v)| (m, v, Vec::new(), self.paint.into(), None))
                });
            if let Some((model, variant, swaps, paint, decal)) = model {
                wanted.push((
                    if w.position_type == 0 {
                        usize::MAX
                    } else {
                        w.index
                    },
                    model,
                    variant,
                    swaps,
                    paint,
                    decal,
                ));
            }
        }
        // a real room with no `NFS5.3DCAR` on the screen still stands the selected car in it; an
        // empty room (`ID_NONE`) without one shows nothing
        // (not the track room: `FETrackSelect3DRoom` never touches the room's car `[+0x26C]`)
        if wanted.is_empty()
            && widgets.is_empty()
            && !room.models.is_empty()
            && room.id != "ID_TRACK"
            && let Some((model, variant)) = fallback
        {
            wanted.push((usize::MAX, model, variant, Vec::new(), self.paint.into(), None));
        }
        if self
            .fe.room
            .iter()
            .map(|(n, _)| n.as_str())
            .ne(room.models.iter().copied())
        {
            self.fe_room_models_release();
            let dir = self.paths.fe_data().join("Models");
            for name in room.models {
                let Some(r) = self.renderer.as_mut() else {
                    return;
                };
                let loaded = nfs_assets::car::CarAssets::load_in(&dir, name)
                    .map(|mut a| {
                        a.front_end_room = true;
                        a
                    })
                    .map_err(anyhow::Error::from)
                    .and_then(|a| CarModel::upload(r, &a, &self.paths, 1, [0xC0, 0xC0, 0xC0]));
                match loaded {
                    Ok(m) => self.fe.room.push((name.to_string(), m)),
                    Err(e) => {
                        tracing::warn!(room = room.id, model = name, error = %e, "front-end room model unavailable")
                    }
                }
            }
            tracing::info!(
                room = room.id,
                models = self.fe.room.len(),
                "front-end room loaded"
            );
        }
        // **The key is the model file, the body style and the paint — not the file alone.** 87
        // playable cars share **21** model files: a family is one `.crp` and its cars differ by
        // the `[styleN]` section `nfs5.car +0x1C0` picks (`applyStyle` 0x437B00) — `356A` is one
        // file for twelve cars and twelve styles, `964` one for eight. Keyed on the file alone,
        // stepping through a family never reloaded, so the showroom kept the first car's body
        // and paint while the name under it changed. Found in play, 2026-09-21.
        let key: Vec<(usize, String, i16, Paint, Vec<[i16; 3]>, Option<i8>)> = wanted.iter().map(|(i, n, v, sw, p, dn)| (*i, n.clone(), *v, *p, sw.clone(), *dn)).collect();
        // `RCar::load` in the front end (`[0x65B928]` set) hands the specular layer `FEDU` / `FE  ` /
        // `FESH` (0x441AF1…0x441B3E → 0x440940); the `CarExtEnv` passes are built as in a race by
        // `Graphics.CarChrome` (0x44F020 → `[0x6197F8]`, `lighting.md` §5.3). The front end's
        // `R3DCar` slot 15 leaves `+0x190` clear (0x43AD8E), so the pass is not gated off, and binds
        // no sky map (0x43AD64…0x43AD87) — the items carry none.
        let chrome = self.choice_index(choice::GRAPHICS_CAR_CHROME).is_some_and(|(i, _)| i >= 1);
        let env_stale = self.fe.cars_env.is_none_or(|e| e.chrome_passes != chrome);
        if env_stale && let Some(r) = self.renderer.as_mut() {
            let specular = match self.fe.cars_env {
                Some(e) => e.specular,
                None => nfs_game::world::car_specular_maps(r, &self.paths, true),
            };
            self.fe.cars_env = Some(nfs_game::world::CarEnv { specular, chrome_passes: chrome, rs_bias: true });
        }
        let car_env = self.fe.cars_env.unwrap_or_default();
        if env_stale || self.fe.cars_key != key || self.fe.cars.len() != key.len() {
            let cars_t0 = std::time::Instant::now();
            // The dealership keeps the car it is leaving: its tick builds a second car `[+0x2F8]`
            // from the name and paint of the car shown until then, which it copies from the
            // accessor at the end of every tick (0x4E9624…0x4E967F), and draws it where the row
            // slides away from (`nfs_game::room::DealerRow`)
            let old_prev = self.fe.dealer_prev.take();
            let (prev, dropped) = match (room.id == "ID_DEALER", self.fe.cars.iter().position(|c| c.0 == usize::MAX)) {
                (true, Some(k)) => (Some(self.fe.cars.swap_remove(k).4), old_prev),
                (true, None) => (old_prev, None),
                (false, _) => (None, old_prev),
            };
            self.fe.dealer_prev = prev;
            // ISS36-VRAM-LEAK (port-side resource management): the cars the widgets showed until now are let go with their GPU
            // resources, but for the one the dealership keeps. ISS36-VRAM-REUSE: the last few go into the cache instead, as their
            // upload left them (`fe_car_cache.rs`)
            let gone: Vec<CarModel> = self.fe.cars.drain(..).map(|c| c.4).chain(dropped).collect();
            if let Some(r) = self.renderer.as_mut() {
                self.fe.car_cache.let_go(r, self.enh_live_dirty, gone);
            }
            self.fe.cars_key = key;
            let license = self.career.as_ref().map(|c| c.profile.name.clone()).unwrap_or_default();
            for (slot, model, variant, swaps, paint, decal) in wanted {
                let Some(r) = self.renderer.as_mut() else {
                    return;
                };
                // ISS36-VRAM-REUSE: everything the upload below is made from (the plate's name, the reflection passes, the twins' levels)
                let cache_key = crate::app::fe_car_cache::FeCarKey {
                    model: model.clone(),
                    variant,
                    swaps: swaps.clone(),
                    paint,
                    decal,
                    license: license.clone(),
                    env: (car_env.chrome_passes, car_env.specular),
                    e41: r.enhancements().level(nfs_renderer::E41),
                    e42: r.enhancements().level(nfs_renderer::E42),
                };
                if let Some(m) = self.fe.car_cache.take(r, self.enh_live_dirty, &cache_key) {
                    if slot == usize::MAX {
                        self.fe.room_car_half = Some(m.box_half);
                    }
                    tracing::debug!(model, "front-end car taken from the cache (ISS36-VRAM-REUSE)");
                    self.fe.cars.push((slot, model, variant, paint.exterior, m));
                    continue;
                }
                // **A model with no `.crp` is the car under a sheet** (MOD-FE-EDEN2, read 2026-12-06): the 3D car
                // widget's refresh 0x4BFFD0 asks the probe 0x4F09C0 (is `carmodel\<model>.crp` there?) and
                // takes `postship` (0x5D7BAC, 0x4C004E) instead of the accessor's name when it says no,
                // before 0x4D1160 loads anything - so `RCar::load`'s `eden2` fallback (0x442358) never comes
                // up in the front end. The key keeps the car's own name.
                let loaded = nfs_assets::car::CarAssets::load(&self.paths, nfs_assets::car::CarAssets::fe_widget_model(&self.paths, &model))
                    .map(|c| {
                        let mut c = c.with_style(variant).with_style_overlay(swaps);
                        // a garage car's race number, which the front end sets on the car info
                        // from `DecalNum` (0x4D1800, filtered to a style-10 "on" test elsewhere —
                        // `fe_car_decal`'s `>= 0`, matching `applyStyle`'s own `>= 0` gate,
                        // `car-model.md` §"What shows the number"). The licence, read 2026-09-27:
                        // every FE 3D car's own constructor (0x4D1160, the widget's call building
                        // the object at `[+0x2F8]`) unconditionally copies **the current profile's
                        // name** — `call 0x501270` (the same function the race launch's plate
                        // reads, `car-model.md` §5.3) — into car-info `+0x1C0` `.LICENSE` right
                        // after allocating it (0x4D11F8…0x4D1241, a `strcpy`-shaped `repne scasb` +
                        // `rep movsd/movsb` pair), before any per-car field is touched — so a
                        // garage (or dealer/showroom) car's plate always reads the player's own
                        // name, not the car's, and does so whatever `DecalNum` is (`.LICENSE` and
                        // `.RACENUMBER` are set by two unrelated calls). The port had tied the
                        // whole `PageText` — license included — to `decal` being `Some` (i.e.
                        // `DecalNum >= 0`), so a shipped car (`DecalNum` −1 as always) drew no
                        // plate text at all; `page_text` is now built whatever `decal` is, only
                        // its `race_number` following that filtered value (`-1` when it is `None`,
                        // same as a shipped car's own `DecalNum`). *(Until now: no licence text,
                        // and no race-number text either, on any shipped garage/dealer car.)*
                        c.page_text = Some(nfs_assets::car::PageText {
                            license: license.clone(),
                            race_number: decal.unwrap_or(-1) as i32,
                        });
                        c
                    })
                    .map_err(anyhow::Error::from)
                    .and_then(|a| {
                        // the car's half box, 0x445090's `car+0x3A8…+0x3B0` (a front-end car is a
                        // racer's kind: LOD 5), for the garage's shadow projector and every other
                        // front-end car's blob shadow (0x43B471)
                        let (lo, hi) = nfs_game::world::car_model_box(&a, 5);
                        if slot == usize::MAX {
                            self.fe.room_car_half = Some((hi - lo) * 0.5);
                        }
                        let upload = |r: &mut Renderer| CarModel::upload_with_env(r, &a, &self.paths, 1, paint, nfs_game::world::CarUpload { env: car_env, ..Default::default() });
                        r.take_upload_failures();
                        let mut up = upload(r);
                        // PORT-DEVIATION D73 (ISS36-ARENA-OOM, port-side robustness): video memory ran out during the upload (a mesh
                        // left out): the cached cars (`fe_car_cache.rs`) are given back and the car is loaded once more
                        if r.take_upload_failures() > 0
                            && let Ok(m) = up.as_mut()
                        {
                            tracing::warn!(model, cached = self.fe.car_cache.held().0, "front-end car: video memory ran out during its upload; the cached cars are given back and the car loaded again (PORT-DEVIATION D73)");
                            m.release_gpu(r);
                            self.fe.car_cache.clear(r, self.enh_live_dirty);
                            up = upload(r);
                        }
                        up.map(|mut m| {
                            m.box_half = (hi - lo) * 0.5;
                            m
                        })
                    });
                match loaded {
                    Ok(m) => {
                        self.fe.car_cache.uploaded(cache_key, &m);
                        self.fe.cars.push((slot, model, variant, paint.exterior, m))
                    }
                    Err(e) => tracing::warn!(model, error = %e, "front-end car model unavailable"),
                }
            }
            // TEST GLUE (`NFS_RES_PROBE`): what the GPU side holds with the front end's new cars
            if let Some(r) = self.renderer.as_mut() {
                crate::app::glue::res_probe::probe(r, "fe cars");
                let c = &self.fe.car_cache;
                let (cars, mib) = c.held();
                if nfs_game::config::cfg().nfs_res_probe.is_on() {
                    tracing::info!(target: "res_probe", ms = cars_t0.elapsed().as_millis() as u64, cached = cars, cached_mib = mib, hits = c.hits, uploads = c.uploads, stored = c.stored, released = c.released, "FECARCACHE");
                }
            }
        }
    }

    /// ISS36-VRAM-LEAK: the room's own models (`load_fe_room`) let go with their GPU resources.
    fn fe_room_models_release(&mut self) {
        let gone: Vec<CarModel> = self.fe.room.drain(..).map(|(_, m)| m).collect();
        if let Some(r) = self.renderer.as_mut() {
            Self::fe_models_release(r, self.enh_live_dirty, gone);
        }
    }

    /// The 3D car widget's style overlay (0x4C0340…0x4C0486): the 120 dwords start at −1, then a
    /// car the accessor's slot 0x8C answers — a garage record — has its installed parts' swaps
    /// written in (`+0x758`, 0x4C0420…0x4C0486), and otherwise the catalogue record its slot 0x90
    /// answers has its **stock** parts' (`+0x3BC` / `+0x3BE`, 0x4C036A…0x4C0405, each through the
    /// part lookup 0x49C470).
    /// A garage car's four colours and package — what `FEOwnedCarAccessor`'s slots +0x74…+0x84
    /// answer from `FECar+0x674…+0x684`, the 3D car widget's colour pulls (0x4C014F…0x4C0299).
    pub(crate) fn paint_of(entry: &nfs_formats::fedata::CarCatalogEntry, o: &nfs_game::career::OwnedCar) -> Paint {
        let t = o.trim;
        Paint::owned(entry, o.paint_set as usize, t.interior as usize, t.stripe1 as usize, t.stripe2 as usize, t.package as u32).with_custom(o.custom)
    }

    /// The catalogue car in `GenericCar.Colour`'s saved custom colour, when one is chosen: slot 29
    /// answers the colour accessor's `[+0x2C]` (0x4F388F), slots 30…32 the record's interior 0 and
    /// paint set 0's stripes, 33 package 0 (§4.137).
    pub(crate) fn menu_custom_paint(m: &FeCatalogues, car: &nfs_formats::fedata::CarCatalogEntry) -> Option<Paint> {
        let c = m.paint_custom?;
        Some(Paint::from_catalogue(car, 0).with_custom([Some(c), None, None, None]))
    }

    /// The paint the 3D car widget puts on `car`: a garage or market car's own (`OwnedCars.Car`,
    /// `UsedCar.Car`), otherwise the catalogue accessor's — the chosen exterior, interior 0, set
    /// 0's stripes, package 0.
    /// The race number the 3D car widget hands 0x4D1800 — slot +0x88 of its accessor: a garage
    /// car's `DecalNum`; the catalogue's is −1 (0x502710), which shows nothing, so `None`.
    /// `UsedCar.Car` is an `FEOwnedCarAccessor` too (`savegame.md` §6.2a), so `usedcardamage.lay`'s
    /// 3D car shows the market car's own number — the one 0x4F8440 drew.
    pub(crate) fn fe_car_decal(&self, accessor: Option<&str>) -> Option<i8> {
        let base = accessor.map(|a| a.split_once('(').map_or(a, |(b, _)| b));
        // `CarCompare.Data` slot 34 (0x50E750) forwards to `[0x699FE0]`'s (`compare_left_accessor`)
        let base = if base == Some("CarCompare.Data") { Some(self.compare_left_accessor()) } else { base };
        match base {
            Some("OwnedCars.Car") => self.garage_car().map(|(_, o)| o.trim.decal),
            // `zMergedList.Car`'s garage half — the same owned record (`car_garage`, above)
            Some("zMergedList.Car") if self.fe.menu.as_ref().is_some_and(|m| m.car_garage) => {
                self.garage_car().map(|(_, o)| o.trim.decal)
            }
            Some("UsedCar.Car") => self.used_car().map(|o| o.trim.decal),
            // `FEFactoryDriverCarAccessor` slot 34 (0x519B50) reads `FECar+0x688`, the DecalNum
            // 0x51AA60 → 0x4EE3B0 → 0x4EEBA0 stored from the mission's `+0xBE`
            Some("FactoryDriver.Car") => self.mission_fe_livery().map(|(_, d)| d),
            _ => None,
        }
        .filter(|n| *n >= 0)
    }

    /// The livery of the factory-drive screen's FE car (`[0x69C8C8]`, 0x51AA60): the current
    /// mission's `+0xA0 / +0xB0 / +0xBC / +0xBE` block, whatever the last race left in `self.paint`.
    fn mission_fe_livery(&self) -> Option<(Paint, i8)> {
        let c = self.career.as_ref()?;
        let m = c.tables.missions.get(c.career.current_mission(&c.tables)?)?;
        Some(crate::career_ui::CareerUi::mission_livery_of(m))
    }

    /// The car accessor `CarCompare.Data` stands for. `FECarCompareDataAccessor` (vtable built at
    /// 0x50E6C0) forwards the car tail — slots 27…36 at 0x50E6E0…0x50E770, `jmp [eax+0x6C…0x90]`
    /// — to the accessor in `[0x699FE0]`, which only the setter 0x50E6A0 writes: the opening
    /// button's callback hands it the accessor **object** itself — `SHOWCASE.DEALERCAR` 0x50DB20
    /// `DealerCar.Car`, `CARCOMPARE.MERGEDCAR` 0x50DCC0 `zMergedList.Car` (`USEDCAR` 0x50DC40
    /// `UsedCar.Car`, no shipped button). So the left car's paint, decal and parts are that
    /// accessor's own.
    fn compare_left_accessor(&self) -> &'static str {
        self.fe.compare_left.accessor()
    }

    fn fe_car_paint(&self, accessor: Option<&str>, car: &nfs_formats::fedata::CarCatalogEntry) -> Paint {
        let base = accessor.map(|a| a.split_once('(').map_or(a, |(b, _)| b));
        if base == Some("CarCompare.Data") {
            return self.fe_car_paint(Some(self.compare_left_accessor()), car);
        }
        // `GenericCar2.Car` is built (0x4F2114…0x4F2128, ctor 0x4F2EE0) with **no** colour
        // accessor names (`[this+0x30]` / `[this+0x34]` = 0), so slot 29 0x4F3840 answers
        // `record+0x3EC` and slot 30 `record+0x530`: paint set 0's exterior and stripes, interior
        // 0, package 0 (0x508E70) — the compare screen's right car always wears its record's
        // first paint set (the 356 1100's light green on the pristine profile).
        if base == Some("GenericCar2.Car") && !car.paint_sets.is_empty() {
            return Paint::from_catalogue(car, 0);
        }
        // `FEFactoryDriverCarAccessor` slots 29…33 (0x519B00…0x519B40): `FECar+0x674…0x684` read
        // straight, the mission's own colours (controls.md §4.149)
        if base == Some("FactoryDriver.Car")
            && let Some((p, _)) = self.mission_fe_livery()
        {
            return p;
        }
        if base == Some("OwnedCars.Car")
            && let Some((_, o)) = self.garage_car()
            && !car.paint_sets.is_empty()
        {
            return Self::paint_of(car, o);
        }
        // `zMergedList.Car`'s garage half wears the owned car's own paint too — 0x4F49F0 routes
        // the tail's car-object slots to list A while `car_garage` (0x4F4DF0) holds, and A's own
        // tail (`FEOwnedCarAccessor`'s slots 29…34, §4.145) reads the FE car's own `+0x674…+0x688`,
        // the same fields `paint_of` builds from.
        if base == Some("zMergedList.Car")
            && self.fe.menu.as_ref().is_some_and(|m| m.car_garage)
            && let Some((_, o)) = self.garage_car()
            && !car.paint_sets.is_empty()
        {
            return Self::paint_of(car, o);
        }
        // the used-car lot's car answers the same slots from the market car (`FEOwnedCarAccessor`,
        // `savegame.md` §6.2a): the paint set, stripes, interior and package 0x4F82C0 drew
        if base == Some("UsedCar.Car")
            && let Some(o) = self.used_car()
            && !car.paint_sets.is_empty()
        {
            return Self::paint_of(car, o);
        }
        // the dealership's car wears the rows chosen on it: slot 29 the paint set's exterior,
        // slot 30 the interior, 31 / 32 paint set 0's stripes, 33 package 0 (§4.137)
        if base == Some("DealerCar.Car")
            && self.dealer_cars().is_some()
            && !car.paint_sets.is_empty()
        {
            let d = self.fe.dealer;
            return Paint::owned(car, d.paint, d.interior, 0, 0, 0);
        }
        // the catalogue car's slot 29 is `GenericCar.Colour`'s current colour (0x4F388F) —
        // *always*, not only a saved custom one: `controls.md` §4.171.6 reads it to the
        // instruction — "so `GenericCar.Car` wears `GenericCar.Colour`'s `[+0x2C]` whatever it
        // is" — and that value is a *row* (`m.paint_idx`) whenever it is not a saved custom dword
        // (`m.paint_custom`). Before this fix the un-started preview fell all the way to
        // `self.paint`, which the front end only ever sets when a race actually **starts**
        // (`start_from_layout`'s `self.paint = car.paint_sets.get(m.paint_idx…)`) or a career/
        // replay loads one — so browsing QuickRace showed whichever colour a *previous* race left
        // in `self.paint` (a fresh `App`'s own struct default, red) instead of the selected row,
        // the same mismatch [`default_paint_row`]'s doc fixes for the `цвет` swatch itself.
        if matches!(base, Some("zMergedList.Car" | "GenericCar.Car")) {
            let m = self.fe.menu.as_ref();
            if let Some(p) = m.and_then(|m| Self::menu_custom_paint(m, car)) {
                return p;
            }
            if let Some(m) = m
                && !car.paint_sets.is_empty()
            {
                return Paint::from_catalogue(car, m.paint_idx % car.paint_sets.len());
            }
        }
        Paint::matching(car, self.paint)
    }

    fn fe_car_swaps(&self, accessor: Option<&str>, car: &nfs_formats::fedata::CarCatalogEntry) -> Vec<[i16; 3]> {
        let Some(cu) = self.career.as_ref() else { return Vec::new() };
        let base = accessor.map(|a| a.split_once('(').map_or(a, |(b, _)| b));
        // `CarCompare.Data` slot 35 (0x50E760, the car object) forwards to `[0x699FE0]`'s
        let base = if base == Some("CarCompare.Data") { Some(self.compare_left_accessor()) } else { base };
        let ids: Vec<i16> = match base {
            Some("OwnedCars.Car") => cu.career.garage.get(cu.car_sel).map(|o| o.parts.clone()).unwrap_or_default(),
            // `zMergedList.Car`'s garage half — the owned record's own installed parts, not the
            // catalogue's stock ones (`car_garage`, above)
            Some("zMergedList.Car") if self.fe.menu.as_ref().is_some_and(|m| m.car_garage) => {
                cu.career.garage.get(cu.car_sel).map(|o| o.parts.clone()).unwrap_or_default()
            }
            Some("UsedCar.Car") => self.used_car().map(|o| o.parts.clone()).unwrap_or_default(),
            _ => car.stock_parts.clone(),
        };
        // 0x4D1318…0x4D133E copy the array over `carinfo+0x32C` with index 10 forced to −1
        ids.iter()
            .filter_map(|id| cu.tables.parts.iter().find(|p| p.id == *id))
            .flat_map(|p| p.geometry_swaps.iter().copied())
            .filter(|s| !(s[0] == 0 && s[1] == 10))
            .collect()
    }

    /// The car a `NFS5.3DCAR` widget shows: the one loaded for its own slot, or — for the widget
    /// with no `positiontype` of its own — the room's car (`usize::MAX`).
    fn fe_car_slot_of(&self, widget: usize) -> Option<usize> {
        let l = self.fe.layout_preview.as_ref()?;
        let w = l.car_3d().into_iter().find(|w| w.index == widget)?;
        let slot = if w.position().is_some() { widget } else { usize::MAX };
        self.fe.cars.iter().position(|c| c.0 == slot)
    }

    /// A click's part events: the lids go to the car's own easers (0x439A00…0x439BD0), the sounds
    /// through 0x4AADB0.
    pub(crate) fn fe_car_part_events(&mut self, widget: usize, events: &[nfs_game::carparts::PartEvent]) {
        use nfs_game::carparts::PartEvent;
        for e in events {
            match *e {
                PartEvent::Hood(open) => {
                    if let Some(k) = self.fe_car_slot_of(widget) {
                        self.fe.cars[k].4.set_lid(true, open);
                    }
                }
                PartEvent::Trunk(open) => {
                    if let Some(k) = self.fe_car_slot_of(widget) {
                        self.fe.cars[k].4.set_lid(false, open);
                    }
                }
                PartEvent::Sfx(n) => self.fe_sound(n as usize),
                // the roof click's `Car.Roof` write, index 1 "down" / 0 "up" (0x4C0F9E / 0x4C0FA7)
                PartEvent::Roof(down) => {
                    self.choices.insert("Car.Roof".to_string(), usize::from(down));
                }
            }
        }
    }

    /// One frame of the parts: the step (0x4C0696…0x4C07CF), then each widget's doors onto its
    /// car's channels 6 and 7 and the lids' easers onto 8 and 9.
    fn fe_car_parts_step(&mut self) {
        // the widget's tick first looks at `Car.Roof` (0x4C05E7…0x4C063F) — and the roof zone is
        // there only when the car's roof animation has a length (0x438190 at 0x4C0D10)
        let roof_down = self.choice_index(choice::CAR_ROOF).is_some_and(|(i, _)| i == 1);
        let widgets: Vec<usize> = self.fe.layout_preview.as_ref().map(|l| l.car_3d().iter().map(|w| w.index).collect()).unwrap_or_default();
        for w in widgets {
            let has_roof = self.fe_car_slot_of(w).is_some_and(|k| self.fe.cars[k].4.anim_length(1) > 0);
            let ev = match self.fe.layout_preview.as_mut() {
                Some(l) => {
                    l.set_car_roof(w, has_roof);
                    l.sync_car_roof(w, roof_down)
                }
                None => Vec::new(),
            };
            self.fe_car_part_events(w, &ev);
        }
        let Some(l) = self.fe.layout_preview.as_mut() else { return };
        // the step's closing sounds, 0x31 / 0x33 / 0x35 (0x4C0778…0x4C07A6)
        let closing = l.step_car_parts();
        for e in closing {
            if let nfs_game::carparts::PartEvent::Sfx(n) = e {
                self.fe_sound(n as usize);
            }
        }
        let Some(l) = self.fe.layout_preview.as_mut() else { return };
        let widgets: Vec<usize> = l.car_3d().iter().map(|w| w.index).collect();
        // `data.damage` (0x4BFCEE → `[+0x1AD]`): every tick the widget hands the car its ten zone
        // damages — the owned car's `FECar+0x6A8` floats when the key is set and the accessor has
        // a car, 0 otherwise (0x4C0662…0x4C068B, through 0x4D1A00 into `car+0x4E4 + 4z`)
        let damages: Vec<(usize, [f32; 10])> = l.car_3d().iter().map(|w| (w.index, if w.damage { self.fe_car_damage(w.accessor.as_deref()) } else { [0.0; 10] })).collect();
        // `CARDETAIL` `[0x6197C4]` gates the crush 0x43E390 in the front end too
        let detail = self.choice_index(choice::GRAPHICS_CAR_DETAIL).map_or(0, |(i, _)| i as u8);
        for (w, d) in damages {
            if let Some(k) = self.fe_car_slot_of(w)
                && let Some(r) = self.renderer.as_mut()
            {
                self.fe.cars[k].4.update_damage(r, &d, false, detail);
            }
        }
        // the lids' easers are slot 9's `GetTickCount` ones (0x439A00…0x439BD0): the frame's real ms with
        // the fraction carried (`anim_ms`, `draw_frame`); it was the frame time rounded, which drifted at
        // high frame rates (8.33 ms → 8 at 120 Hz)
        let dt = self.anim_ms;
        for w in widgets {
            let doors = self.fe.layout_preview.as_ref().map(|l| l.car_doors(w)).unwrap_or((0.0, 0.0));
            let roof = self.fe.layout_preview.as_ref().map(|l| l.car_roof_state(w)).unwrap_or(0);
            if let Some(k) = self.fe_car_slot_of(w) {
                let car = &mut self.fe.cars[k].4;
                car.set_channel(6, doors.0);
                car.set_channel(7, doors.1);
                // 0x4C07E8: after the step, the roof animation follows zone 0's state
                if let Some(r) = self.renderer.as_mut() {
                    car.set_roof(r, roof);
                }
                // 0x438751: channel 16 follows the roof in the front end
                car.follow_roof();
            }
        }
        for c in self.fe.cars.iter_mut() {
            c.4.update_lids(dt);
        }
    }

    /// The room's meshes and the car turning in it, plus the camera and lighting the room's own rig
    /// gives them (`RE/notes/frontend-3d.md` §2, §3).
    pub(crate) fn fe_room_items(&mut self) {
        let Some(room) = self.fe_room_of() else {
            self.fe.enh_refl = 0.0;
            return;
        };
        // ENHANCEMENT ENH-FE3D: this frame's room pieces / car place start empty (`fe_enh.rs`)
        self.fe.enh_room.clear();
        self.fe.enh_car_pos = None;
        // the front end's eye (set again below with the rig's angle): the lamps' glares (the effect
        // pass 0x43D800, `fe_lamp_items`) face this camera
        self.camera.position = Vec3::ZERO;
        self.camera.target = Vec3::Z;
        self.camera.up = Vec3::Y;
        self.fe_load_lamp_sprites();
        // the light block's fade (0x4E84DE): 0x4E0D90(1) on the room — the larger of the room's
        // own progress and 0x4D6300's, which is the **first (bottom) layer's** screen (`[[[fe+0xD8]]]`, the same
        // vector head 0x4D2570 reads for the background): a layer opening over the garage (`settings`) leaves the
        // room lit (measured on the running original)
        let screen_p = self
            .fe
            .layout_under
            .first()
            .map(|(_, u)| u)
            .or(self.fe.layout_preview.as_ref())
            .map_or(0, |l| l.transition().progress());
        let room_p = self.fe.room_obj.map_or(0, |(_, t)| t.progress());
        let fade = screen_p.max(room_p) as f32 / nfs_game::layout::TRANS_FULL as f32;
        // **The room moves toward the camera when a door is zoomed into**, not with the screen:
        // `[room+0x2E8]` is written only by its slot 0xB8 (0x4E7800), which only the room car's
        // widget calls, each tick, with its zoom (0x4C05E1)
        let zoom = self
            .fe.layout_preview
            .as_ref()
            .map(|l| l.car_3d().iter().filter(|w| w.position().is_none()).map(|w| l.car_zoom(w.index).0).fold(0.0f32, f32::max))
            .unwrap_or(0.0);
        let p = room.zoomed_pos(zoom);
        let pos = Vec3::new(p[0], p[1], p[2]);
        // `YRot`, then `XRot`, then `ZRot`: 0x4D1600 builds the y matrix fresh (0x532600) and
        // 0x4D1620 / 0x4D1690 multiply the x and z ones on its right (0x532470), which on the
        // original's row vectors turns about y first. *(Until 2026-09-26 this composed them the
        // other way round; every shipped rig but `ID_NONE`'s −0.01 has `XRot` 0, and no shipped
        // `ID_NONE` screen shows the room's car, so no picture changed.)*
        let turn = |t: f32| {
            let rot = Quat::from_rotation_z(room.rot[2] * std::f32::consts::TAU)
                * Quat::from_rotation_x(room.rot[0] * std::f32::consts::TAU)
                * Quat::from_rotation_y((t + room.rot[1]) * std::f32::consts::TAU);
            Mat4::from_rotation_translation(rot, pos)
        };
        // the parts a click opened (`nfs_game::carparts`): the step, then the doors onto channels
        // 6/7 and the lids' easers onto 8/9 of the car each `NFS5.3DCAR` shows
        self.fe_car_parts_step();
        let spin = room.spin_turns(self.fe.ms);
        let mut items = Vec::new();
        let room_m = turn(room.models_turn.unwrap_or(spin));
        // **The light block** 0x4E84C0 fills for each model (`RE/notes/lighting.md` §6): the
        // room's own models (0x4EA07A, flag 0) take the rig's ambient and sun, the car
        // (0x4EA08A, flag 1) a fixed 0.3 / 0.7 grey from (0, −0.707, 0.707); both faded by
        // `1 − progress / 512`. The direction goes in **as the original has it**, in the room's world
        // (the camera at the origin looking down +z, which is this port's camera too): it was carried
        // through `MODEL_TO_BODY` (x and z negated) until PA-SRV2 matched the running original's
        // dealership, garage and Factory Driver room frame for frame — the flip put the car's sun
        // behind the car (0.3 ambient only, a car at a third of the original's brightness).
        let light_fade = 1.0 - fade;
        let sun_dir = Vec3::from(room.sun_dir);
        let room_light = nfs_game::world::LightBlock::room(room.ambient, room.sun, sun_dir, light_fade, false);
        let car_light = nfs_game::world::LightBlock::room(room.ambient, room.sun, sun_dir, light_fade, true);
        // the cars' blob shadow (0x43B820's front-end quad, `fe_blob_shadow`), built once
        if self.fe.blob_shadow.is_none()
            && let Some(r) = self.renderer.as_mut()
            && let Some(path) = nfs_assets::GamePaths::find_file(&self.paths.render_dir(), "common.fsh")
            && let Ok(data) = std::fs::read(&path)
            && let Ok(images) = nfs_assets::texture::decode_pack(&path, &data)
            && let Some(img) = images.iter().find(|t| t.name.trim() == "SHAD")
        {
            let tex = r.upload_texture_mips(img.width, img.height, &img.cache_mips());
            let mut quad = nfs_renderer::MeshData::default();
            // the corner order of 0x43B471…0x43B5A3 with the uvs of 0x5CD5F0
            for (x, z, u, v) in [(-1.0f32, -1.0f32, 0.0f32, 0.0f32), (1.0, -1.0, 1.0, 0.0), (1.0, 1.0, 1.0, 1.0), (-1.0, 1.0, 0.0, 1.0)] {
                quad.vertices.push(nfs_renderer::Vertex { position: [x, 0.0, z], normal: [0.0, 1.0, 0.0], uv: [u, v], color: [1.0; 4] });
            }
            quad.indices = vec![0, 1, 2, 0, 2, 3];
            let mesh = r.upload_mesh(&quad);
            let material = r.create_material(nfs_renderer::MaterialDesc { alpha_blend: true, cull_back: false, depth_test: true, ..nfs_renderer::MaterialDesc::textured(tex) });
            self.fe.blob_shadow = Some((mesh, material));
        }
        // **The dealership** is its own draw, `FEDealership3DRoom` slot 15 0x4E8C70 after its tick
        // 0x4E93B0 (`nfs_game::room::DealerRow`): a row of sections, one per car, which the camera
        // slides along as the car changes, with its reflection drawn first on a machine that is not a low-end card
        let dealer = match room.id {
            "ID_DEALER" => self.fe_dealer_items(&spin, zoom, &room_light, &car_light),
            "ID_TRACK" => self.fe_track_items(&room_light),
            _ => None,
        };
        let dealer_drawn = dealer.is_some();
        if room.id != "ID_DEALER" {
            self.fe.dealer_row = None;
        }
        if room.id != "ID_TRACK" {
            self.fe.track_room = None;
        }
        // `FEVictory3DRoom`'s tick 0x4EB3E0: its movie rendered into the room model's page 5
        // (`nfs_game::room::VictoryMovie`, [`nfs_game::room::VICTORY_MOVIE`] whatever the era). The
        // room object owns it (freed by its destructor 0x4EB390), so it goes with the room.
        if room.id != "ID_VICTORY" {
            self.fe.victory_movie = None;
        } else if !self.fe.room.is_empty() {
            let now = self.fe.ms;
            if self.fe.victory_movie.is_none()
                && let Some(path) = nfs_assets::GamePaths::find_file(&self.paths.fe_data().join("Movies"), nfs_game::room::VICTORY_MOVIE)
                && let Ok(data) = std::fs::read(&path)
                && let Some(m) = nfs_game::room::VictoryMovie::open(nfs_formats::mad::MadTables::standard(), data)
            {
                tracing::debug!(w = m.width, h = m.height, "victory room movie opened");
                // the first frame, which 0x4E1EB0 decoded, is blitted on the first render
                if let Some(r) = self.renderer.as_mut() {
                    self.fe.room[0].1.blit_page(r, 5, &m.rgba(), m.width, m.height, (0, 0));
                }
                self.fe.victory_movie = Some((m, now));
            }
            if let Some((m, last)) = self.fe.victory_movie.as_mut() {
                let stepped = m.tick(now.saturating_sub(*last) as f32);
                *last = now;
                if stepped && let Some(r) = self.renderer.as_mut() {
                    self.fe.room[0].1.blit_page(r, 5, &m.rgba(), m.width, m.height, (0, 0));
                }
            }
        }
        if dealer.is_none() {
            // the room's own tick: the garage's and the factory's fans (`room_channels`)
            let now = (self.fe.ms * 128 / 1000) as u32;
            for (_, model) in self.fe.room.iter_mut() {
                for (n, v) in nfs_game::room::room_channels(room.id, now) {
                    model.set_channel_vec(n, v);
                }
            }
            // **The garage's car shadow** — `FEGarage3DRoom`'s draw 0x4E9CE0, before its base draw:
            // with a car (`[+0x26C]`, 0x4E9CFF) it clears the car's blob-shadow flag
            // `[R3DCar+0x700]` (0x4E9D15) and hands the room model's projector slot `+0x2DC` the
            // `FESH` map of the shared bundle `[0x613E04]` = `Render/common.fsh` (0x4E9E2D, 0x44D320
            // with 0x48534546: 64×64, black under an alpha of 0…187 — not `carcmn.fsh`'s `FESH`,
            // the specular map; 0x440910) and the planes it stores at
            // `[0x690A30…0x690A54]` (0x440920 with 0x690A18): columns 0 and 2 of
            //
            //   T(−car.x, 0, −car.z) · R_y(−360·YRot) · S(1/(2·car+0x3A8), 1, 1/(2·car+0x3B0)) · T(½, 0, ½)
            //
            // on row vectors (0x539B80, 0x539BD0 → 0x5326C0 about y, 0x539B30, 0x539AD0 = this ·
            // arg). The car stands at the room's own place (both through 0x4D1700, 0x4EA058 /
            // 0x4EA06A) and the room model is drawn `(−1, 1, −1)`-flipped and turned by the same
            // `YRot` (0x443490), so that is the point in the room model's flipped frame — the
            // port's body frame — scaled by the car's box: the texture under the car, turning with
            // it. Without a car the slot gets none (0x4E9E67). The model's materials whose method
            // carries `R3DShadowMapTextureLayer` receive it (`CarIntShd` in `garage.crp`).
            //
            // The place and `YRot` are the **previous frame's**: 0x4E9FF0, called after, is what
            // moves the car (0x4EA06A) and turns the room (0x4EA0CF). **MEASURED 2026-10-02 (SRV-B,
            // `RE/notes/REFERENCE-2026-10-02-SRVB.md` §4): no observable effect** — the room's first draw has no car (`[+0x26C]` 0, and
            // the shadow arm needs one), the car's place stays `(0, -1.1, 4.8)` with `[+0x2E8]` 0 in all
            // 3 426 frames watched, so "previous" = current but for `YRot` (~0.003 rad a frame). The note it
            // replaces: on the room's first draw the original's previous place is the constructor's
            // (0x4E9B30 / 0x4EA240: `(0, -1.1, 4.8)`, `YRot` 0 from 0x4E76C0), this port takes the
            // current one. Taking the constructor's turn instead was tried and reverted: a still
            // builds the room once, so that single draw is the picture and the shadow left the car.
            if room.id == "ID_GARAGE"
                && self.fe.garage_shadow_tex.is_none()
                && let Some(r) = self.renderer.as_mut()
                && let Some(path) = nfs_assets::GamePaths::find_file(&self.paths.render_dir(), "common.fsh")
                && let Ok(data) = std::fs::read(&path)
                && let Ok(images) = nfs_assets::texture::decode_pack(&path, &data)
                && let Some(img) = images.iter().find(|t| t.name.trim() == "FESH")
            {
                self.fe.garage_shadow_tex = Some(r.upload_texture_mips(img.width, img.height, &img.cache_mips()));
            }
            let shadow = (room.id == "ID_GARAGE")
                .then(|| {
                    let half = self.fe.room_car_half?;
                    self.fe.cars.iter().find(|c| c.0 == usize::MAX)?;
                    let tex = self.fe.garage_shadow_tex?;
                    let inv = self.fe.garage_shadow_prev.unwrap_or(room_m).inverse();
                    let r0 = inv.row(0) / (2.0 * half.x);
                    let r2 = inv.row(2) / (2.0 * half.z);
                    Some((tex, ([r0.x, r0.y, r0.z, r0.w + 0.5], [r2.x, r2.y, r2.z, r2.w + 0.5])))
                })
                .flatten();
            self.fe.garage_shadow_prev = (room.id == "ID_GARAGE").then_some(room_m);
            if let (Some((tex, _)), Some(r)) = (shadow, self.renderer.as_mut()) {
                r.set_projector_texture(Some(tex));
            }
            let enh_fe = (self.fe_enh_on(nfs_renderer::E9), self.fe_enh_on(nfs_renderer::E8));
            for (_, model) in &self.fe.room {
                let mut its = model.draw_items_block(nfs_game::world::CarPose::still(room_m), &nfs_game::world::FRONT_END_PASSES, &room_light);
                model.apply_projector(&mut its, shadow.map(|s| s.1));
                let mut its = in_submission_order(its);
                // ENHANCEMENT ENH-FE3D: the room's pieces receive the car's shadow and feed the environment faces
                crate::app::fe_enh::tag_room_piece(&mut its, &mut self.fe.enh_room, enh_fe.0, enh_fe.1);
                items.extend(its);
                self.fe_lamp_items(model, room_m, ROOM_LAMPS, &mut items);
            }
        }
        let widgets = self
            .fe.layout_preview
            .as_ref()
            .map(|l| l.car_3d())
            .unwrap_or_default();
        // the room's own car goes in with the room; a widget with a `positiontype` of its own is
        // drawn into an offscreen view instead, so it lands in that widget's place in the screen's
        // drawing order rather than behind all of it
        let mut views: Vec<(usize, Vec<nfs_renderer::DrawItem>)> = Vec::new();
        // the zone damages the lamp function 0x439360 reads (`car+0x4E4 + 4z`): what each widget
        // hands its car every tick (`data.damage`, `fe_car_part_events`' caller); the room's own
        // car is the widget without a `positiontype`
        let car_zone_damage = |slot: usize| -> [f32; 10] {
            widgets
                .iter()
                .find(|w| if slot == usize::MAX { w.position().is_none() } else { w.index == slot })
                .filter(|w| w.damage)
                .map_or([0.0; 10], |w| self.fe_car_damage(w.accessor.as_deref()))
        };
        // the garage's draw clears the room car's blob-shadow flag (0x4E9D15) and projects `FESH`
        // instead; every other front-end car keeps the flag its constructor set (0x4D138A)
        let blob = self.fe.blob_shadow;
        for (slot, _, _, _, car) in &self.fe.cars {
            let widget = widgets.iter().find(|w| w.index == *slot);
            match widget.and_then(|w| w.position().map(|p| (p, w.alpha))) {
                Some((p, alpha)) => {
                    // the table at 0x4BFF1F…0x4BFF75 as the binary has it (`Car3dWidget::position`):
                    // 0x4D1700's first argument, the last one pushed, is the x (`[car+0x330]`), +x
                    // is to the screen's right as in the port's camera, and type 1 (`carcompare`'s
                    // left half, `pos=175`) stands at x = −2.4 while type 3 (`usedcardamage`'s
                    // box on the right, `pos=288`) stands at +2.4. *(Until 2026-10-18 the table had
                    // types 1 and 2 swapped and the port negated x to compensate, which put type 3
                    // on the left, under the damage panel.)* Type 3's widget `ID_Used3DCar` is hidden by
                    // 0x4F71E2…0x4F726D and 0x4F7384 in every state, but its car is drawn all the same: slot
                    // 25 (0x4C0A90) queues it with no hidden test (`draws_when_hidden`).
                    let position_type = widget.map_or(0, |w| w.position_type);
                    let m = Mat4::from_rotation_translation(boxed_car_rotation(self.fe.ms, position_type), Vec3::new(p[0], p[1], p[2]));
                    // **The widget lights its own car**, not the room: `FECar3DControl` slot 25
                    // **0x4C0A90**, which the frame calls on every widget of every layer's screen
                    // (0x4D31CF → the screen's slot 39 0x4E0CA0) after the car was queued and
                    // before the flush 0x4D31FE, fills the car's block only when the car is there
                    // (`[+0x1AC]`, 0x4C002F) and `positiontype` is not 0 (`[+0x1A4]`): slots 0–2
                    // `0.4 · a`, 4–6 `0.9 · a`, direction (0, −0.707, 0.707), `+0x74` white, with
                    // `a` the widget's transition alpha 0x4C8840 `× 1/255` (0x4C0AE2) — brighter
                    // than the room's 0.3 / 0.7 and faded by the widget, not by the room.
                    let a = alpha as f32 * f32::from_bits(0x3b80_8081);
                    let (amb, sun) = ([a * f32::from_bits(0x3ecc_cccd); 3], [a * f32::from_bits(0x3f66_6666); 3]);
                    let own_light = nfs_game::world::LightBlock {
                        colours: [amb, amb, amb, [0.0; 3], sun, sun, sun],
                        direction: Vec3::new(0.0, f32::from_bits(0xbf34_fdf4), f32::from_bits(0x3f34_fdf4)),
                        material: [1.0; 3],
                    };
                    let mut its = fe_car_draw(car, m, &nfs_game::world::FRONT_END_PASSES, &own_light, blob, false);
                    self.fe_lamp_items(car, m, Self::fe_lamp_slots(&car_zone_damage(*slot)), &mut its);
                    views.push((*slot, its));
                }
                None if dealer_drawn => {}
                None => {
                    let blob = blob.filter(|_| room.id != "ID_GARAGE");
                    items.extend(fe_car_draw(car, turn(spin), &nfs_game::world::FRONT_END_PASSES, &car_light, blob, false));
                    self.fe_lamp_items(car, turn(spin), Self::fe_lamp_slots(&car_zone_damage(*slot)), &mut items);
                }
            }
        }
        if let Some(d) = dealer {
            items.extend(d);
        }
        self.scene.items = items;
        self.scene.headlight = None;
        self.scene.ambient = room.ambient.iter().sum::<f32>() / (3.0 * 255.0);
        self.scene.sun_direction =
            -Vec3::new(room.sun_dir[0], room.sun_dir[1], room.sun_dir[2]).normalize();
        // the camera sits at the origin looking down +z — the rooms are placed in front of it —
        // with the rig's own vertical angle
        self.camera.position = Vec3::ZERO;
        self.camera.target = Vec3::Z;
        self.camera.up = Vec3::Y;
        // `V.A.` (`+0x290`) is the FE view's **horizontal** half-angle: 0x4E84A0 →
        // 0x4D6240 stores it in the view `[0x65B928]+0xFC`'s `+0x130`, which 0x466F30 doubles into
        // 0x5391B0 (`m00 = cot h`, `m11 = cot h · A`); that view is built full-screen (0x4D3728:
        // viewport 0…1 × 0…1), so `A` is the mode's `W / H` under `nfs5.dll` (0x466FE7 / 0x466FF4)
        // and the vertical tangent `tan h / r` — `camera::fov_y_window`. Measured on the server's
        // dealership frame (static background, 1024 × 768): the exit sign and the ceiling lights
        // sit 1.33× farther from the centre than the port's old "vertical 2 × V.A." drew them.
        // The dll's cell replaces the literal 37.5 the dealer, factory and garage constructors
        // store (0x4E8B7F, 0x4E9900, 0x4E9BAA → dll 0x10003C30 / 0x10003C50 / 0x10003C70); the
        // victory's 32 and the track's 25 are not patched. `ID_NONE` sets none (its base 0x4E76C0
        // keeps the view's current angle, 0x4E7762) and the port's stand-in is the garage's.
        let h = if room.view_angle == nfs_game::camera::DEFAULT_HALF_ANGLE {
            nfs_game::camera::mode_half_angle()
        } else {
            room.view_angle
        };
        self.camera.fov_y_radians = nfs_game::camera::fov_y_window(h);
        self.camera.near = FE_NEAR;
        self.camera.far = FE_FAR;
        // ENHANCEMENT ENH-FE3D: the room scene's and the car views' share of the enhanced game (`fe_enh.rs`)
        let room_car = self.fe.cars.iter().any(|c| c.0 == usize::MAX);
        let car_at = if dealer_drawn { self.fe.enh_car_pos } else { room_car.then_some(pos) };
        // the key light turns with the room's own models where they turn with the car (the garage, the factory, the
        // victory room); the dealership's sections and the track room stand still
        let room_turn = if dealer_drawn || self.fe.room.is_empty() { Quat::IDENTITY } else { room_m.to_scale_rotation_translation().1 };
        let fx = self.fe_enh_prepare(car_at, room_turn, self.scene.ambient, self.scene.sun_direction);
        self.scene.ao = fx.ao;
        self.scene.shadows.sun = fx.shadow;
        if views.is_empty() {
            return;
        }
        let (w, h) = self
            .renderer
            .as_ref()
            .map(|r| r.size())
            .unwrap_or((1280, 800));
        let (mut camera, ambient, sun) = (self.camera, self.scene.ambient, self.scene.sun_direction);
        // The boxed cars (`positiontype` 1…3) stand where 0x4BFF1F…0x4BFF75 puts them for a 4:3
        // screen, and the widget draws its view into the 4:3 middle of the window
        // (`draw_3d_car`). So the view is rendered 4:3, with the 4:3 camera: rendered at the
        // window's shape it carried the original's horizontal angle over the whole width, and
        // the pillar box then squeezed the car sideways (`usedcardamage.lay`'s car on a 32:9
        // screen came out at less than half its width).
        let (w, h) = box_view_size(w, h);
        camera.fov_y_radians = nfs_game::camera::fov_y_window_at(BOX_VIEW_HALF_ANGLE, 4.0 / 3.0);
        let mut rendered: Vec<(usize, nfs_renderer::TextureId)> = Vec::new();
        // ISS36-VRAM-REUSE (port-side resource management): a widget of a new screen takes an offscreen view no screen shows any more
        // (each `carcompare` / `usedcardamage` visit made a window-sized target of its own and never gave it back)
        let shown: Vec<nfs_renderer::TextureId> = [self.fe.layout_preview.as_ref(), self.fe.layout_bottom.as_ref()].into_iter().flatten().chain(self.fe.layout_under.iter().map(|(_, l)| l)).flat_map(|l| l.car_view_ids()).collect();
        let mut spare: Vec<nfs_renderer::TextureId> = self.fe.car_view_pool.iter().copied().filter(|t| !shown.contains(t)).collect();
        for (slot, items) in views {
            let reuse = self.fe.layout_preview.as_ref().and_then(|l| l.car_view(slot)).or_else(|| spare.pop());
            let scene = Scene {
                items,
                ambient,
                sun_direction: sun,
                // ENHANCEMENT ENH-FE3D
                refl: fx.refl,
                ao: fx.ao,
                ..Scene::default()
            };
            let Some(r) = self.renderer.as_mut() else {
                return;
            };
            let tex = r.render_offscreen(&scene, &camera, nfs_renderer::OffscreenSpec { width: w, height: h, reuse, clear_colour: None, depth_far: None });
            // a target of another size replaced `reuse` (the renderer let it go)
            if let Some(old) = reuse.filter(|&o| o != tex) {
                self.fe.car_view_pool.retain(|&t| t != old);
            }
            if !self.fe.car_view_pool.contains(&tex) {
                self.fe.car_view_pool.push(tex);
            }
            rendered.push((slot, tex));
        }
        if let Some(l) = self.fe.layout_preview.as_mut() {
            for (slot, tex) in rendered {
                l.set_car_view(slot, Some(tex));
            }
        }
    }

    /// `DealerCar.Car`'s current row and row count — the accessor's slots 10 (current car index)
    /// and 9 (car count), which the dealership's tick (0x4E940C) and draw (0x4E8CCF) read. These
    /// are the accessor's own **list** count/index, not the combo drop-down's row count — since
    /// `catalog_rows` (`combo_rows`'s `DealerCar.Car` arm) now inserts era/class heading rows
    /// (slot 26, `catalog_rows`'s own doc), `combo_rows`'s `rows.len()`/`at` no longer equal
    /// slots 9/10 and must not be used for this; computed directly from `dealer_cars()` instead.
    fn dealer_index_count(&self) -> (i32, i32) {
        let Some(v) = self.dealer_cars() else { return (0, 1) };
        let count = v.len().max(1) as i32;
        (self.fe.dealer.car.min(v.len().saturating_sub(1)) as i32, count)
    }

    /// `FEDealership3DRoom`: the tick **0x4E93B0** and the draw **0x4E8C70**, in the order the
    /// original makes its draws — each one is flushed at once through the object list
    /// (0x467290 after every 0x4D15E0 / 0x4D15F0), so the list below is the drawing order.
    ///
    /// * **The sections.** `DealerRow::layout` places the car; the sections `cur − 1 … cur + 1`
    ///   (wider on the side a slide comes from) stand `XOff`, `YOff` apart, each pinned at half a
    ///   turn (0x4E8D24…0x4E8D7F) — `dealer2a` for the first car, `dealer2c` from the last on,
    ///   `dealer2b` between. Every section's **channel 1** is `(0, spin, 0)` (0x4E8DD4…0x4E8E4B):
    ///   its `Platform` and `Platformtop` are bound to channel 1, so the turntable turns under the
    ///   car. The channel's axis-angle build 0x5326C0 about y gives the matrix 0x532600 gives the
    ///   car's own `YRot`, `[c 0 −s; 0 1 0; s 0 c]`, so the platform turns exactly as the car does
    ///   and the port hands both the same value.
    /// * **The early pass** (0x4E90A7…0x4E9231), skipped only on a low-end card (0x4E35C0) — never
    ///   in this port: each section with `[R3DCar+0x2C8] = 1`, the car and the car being left with
    ///   3, through 0x4D15F0, whose `+0x471 = 1` makes the car draw 0x444E00 take a single call of
    ///   LOD `[+0x2C8] + 1` with mask **0x30** (0x444F2B) — and sends the model draw 0x4432B0 to
    ///   slot 3 **0x443490** (0x4432DD…0x4432F9, `[car+0xC+0x465]` = `+0x471`), which mirrors the
    ///   model through its own floor (`reflected`). This pass is the showroom's **reflection**: the
    ///   low LODs upside down under the turntable and the floor, whose 4444 pages the ordinary pass
    ///   then lays over it. *(Until 2026-10-18 the port drew it unmirrored in place, so a door,
    ///   bonnet or boot lid opened by the ordinary pass left LOD 4's closed body showing under it.)*
    /// * **The ordinary pass** (0x4E9236…0x4E93A1): the sections, the car at the row's `(X, Y, Z)`,
    ///   and while sliding the car being left at `(X + d·XOff, Y, Z + d·YOff)` with the current
    ///   car's door channels 6 and 7 copied onto it (0x4E930D…0x4E9380).
    ///
    /// The x of every place is mirrored into this port's camera, as the `positiontype` cars' is.
    fn fe_dealer_items(&mut self, spin: &f32, zoom: f32, room_light: &nfs_game::world::LightBlock, car_light: &nfs_game::world::LightBlock) -> Option<Vec<nfs_renderer::DrawItem>> {
        use nfs_game::room::DealerRow;
        use nfs_game::world::{CarPass, FRONT_END_PASSES};
        let room = self.fe_room_of()?;
        if self.fe.room.len() != 3 {
            return None;
        }
        let (index, count) = self.dealer_index_count();
        let now = (self.fe.ms * 128 / 1000) as u32;
        let row = self.fe.dealer_row.get_or_insert(DealerRow::new(index));
        let started = row.tick(now, index);
        let layout = row.layout(room.pos, zoom);
        let cur = row.cur;
        let sliding = row.sliding;
        let spin = *spin;
        // 0x4E9580…0x4E9596: the car being left takes the current car's roof state
        if started
            && let Some(roof) = self.fe.cars.iter().find(|c| c.0 == usize::MAX).map(|c| c.4.roof_state())
            && let (Some(prev), Some(r)) = (self.fe.dealer_prev.as_mut(), self.renderer.as_mut())
        {
            prev.set_roof(r, roof);
        }
        for (_, m) in self.fe.room.iter_mut() {
            m.set_channel_vec(1, [0.0, spin, 0.0]);
        }
        let place = |p: [f32; 3], t: f32| {
            let rot = Quat::from_rotation_y((t + room.rot[1]) * std::f32::consts::TAU) * Quat::from_rotation_x(room.rot[0] * std::f32::consts::TAU);
            Mat4::from_rotation_translation(rot, Vec3::new(-p[0], p[1], p[2]))
        };
        let sections = layout.sections(cur, count);
        let prev_at = layout.previous_car().filter(|_| sliding);
        let early_room = [CarPass { lod: 2, mask: 0x30, flag: false }];
        let early_car = [CarPass { lod: 4, mask: 0x30, flag: false }];
        let mut items = Vec::new();
        let enh_fe = (self.fe_enh_on(nfs_renderer::E9), self.fe_enh_on(nfs_renderer::E8));
        self.fe.enh_car_pos = Some(Vec3::new(-layout.pos[0], layout.pos[1], layout.pos[2]));
        let car = self.fe.cars.iter().find(|c| c.0 == usize::MAX).map(|c| &c.4);
        let blob = self.fe.blob_shadow;
        // the first pass is the **reflection**: 0x4D15F0 queues with `+0x471 = 1`, which sends the
        // draw 0x4432B0 to slot 3 0x443490 (0x4432DD…0x4432F9) — every model mirrored through its
        // own floor (`reflected`), under the turntable and the floor the second pass lays over
        // it (their pages are 4444, `dealer2a.tpg`). The car's slot 2 draws its blob shadow
        // first in both passes (0x437AE2), unmirrored.
        for (reflect, passes_room, passes_car) in [(true, &early_room[..], &early_car[..]), (false, &FRONT_END_PASSES[..], &FRONT_END_PASSES[..])] {
            for (k, p) in &sections {
                let m = &self.fe.room[*k].1;
                let at = place(*p, 0.5);
                let its = m.draw_items_block(nfs_game::world::CarPose::still(if reflect { reflected(at) } else { at }), passes_room, room_light);
                let mut its = in_submission_order(its);
                for it in &mut its {
                    it.mirrored = reflect;
                }
                // ENHANCEMENT ENH-FE3D: the sections take the car's shadow; the ordinary pass's feed the environment faces
                crate::app::fe_enh::tag_room_piece(&mut its, &mut self.fe.enh_room, enh_fe.0, enh_fe.1 && passes_room.len() == FRONT_END_PASSES.len());
                items.extend(its);
                // the effect pass of the ordinary draw (the reflection pass is the model alone)
                if !reflect {
                    self.fe_lamp_items(m, at, ROOM_LAMPS, &mut items);
                }
            }
            if let Some(car) = car {
                items.extend(fe_car_draw(car, place(layout.pos, spin), passes_car, car_light, blob, reflect));
                if !reflect {
                    self.fe_lamp_items(car, place(layout.pos, spin), Self::fe_lamp_slots(&[0.0; 10]), &mut items);
                }
                if let (Some(at), Some(prev)) = (prev_at, self.fe.dealer_prev.as_mut()) {
                    if passes_car == &FRONT_END_PASSES[..] {
                        prev.set_channel_vec(6, car.channel_vec(6));
                        prev.set_channel_vec(7, car.channel_vec(7));
                    }
                    items.extend(fe_car_draw(prev, place(at, spin), passes_car, car_light, blob, reflect));
                }
            }
        }
        Some(items)
    }

    /// 0x4FC0B0's track and direction for the game type the front end holds — what the track
    /// room's tick asks (0x4EA9C4…0x4EAA04): the tournament's remaining event for 4 / 5 (its
    /// `evt+0x3A4` / `+0x3A5`), for 2 the running series' round `Track<raceIndex+1>` (0x4DDF00 set,
    /// 0x4FC20E) or else the knockout table's selected row (`Knockout.Track`) forward and
    /// unmirrored (0x4FC3CD), for 1 `LoopedTrack.Track` with `Track1.Direction`, for 0 / 3
    /// `Track1.Track` with `Track1.Direction`, for the test drives 6…8 `Track1.Track` forward
    /// (0x4FC691), and nothing above 11. *(Until 2026-09-26 the not-running knockout and the test
    /// drives took the row's / `Track1.Direction`'s direction.)* The mission arm (9, 0x4FC50F…0x4FC5A0): the current mission 0x51AE80 (the
    /// first without a pass, the table's first record with none), the `nfs5.trk` record whose id
    /// is its `+0x20` — the first record `[[0x691D00]]` when none is — reversed when `+0x28 == 2`,
    /// never mirrored. The finale arms (10 / 11, 0x4FC5BF…0x4FC690): the finale's event 0x504990
    /// (`0x504800()`), `evt+0x3A4` / `+0x3A5`, its track id 0x504930 looked up the same way.
    /// *(Until 2026-09-26 these took `Track1.Track`, an approximation — no track room shows during
    /// them, so nothing on screen changes.)*
    fn fe_room_track(&mut self) -> Option<(nfs_formats::career::TrackInfo, bool, bool)> {
        if matches!(self.fe.game_type, game_type::TOURNAMENT | game_type::TOURNAMENT_TEST_DRIVE)
            && let Some(c) = self.career.as_ref()
        {
            let t = c.current()?;
            let ev = t.events.get(c.career.remaining_event(t, self.fe.remaining_sel)?)?;
            return Some((c.tables.track(ev.track_id)?.clone(), ev.backwards, ev.direction_flag != 0));
        }
        if matches!(self.fe.game_type, game_type::MISSION | game_type::FINALE | game_type::FINALE_TEST_DRIVE)
            && let Some(c) = self.career.as_ref()
        {
            // a track id no record carries falls to the first record (0x4FC555 / 0x4FC66C)
            let by_id = |id: i16| c.tables.track(id).or_else(|| c.tables.tracks.first()).cloned();
            if self.fe.game_type == game_type::MISSION {
                let m = c.career.current_mission(&c.tables).or((!c.tables.missions.is_empty()).then_some(0)).and_then(|i| c.tables.missions.get(i))?;
                return Some((by_id(m.track_id)?, m.backwards, false));
            }
            let t = c.career.finale_tournament(&c.tables)?;
            let done = c.career.tournaments.get(&t.id).map_or(0, |s| s.events.len());
            let ev = t.events.get(done.min(t.events.len().saturating_sub(1)))?;
            return Some((by_id(ev.track_id)?, ev.backwards, ev.direction_flag != 0));
        }
        let m = self.fe.menu.as_ref()?;
        let (file, rev, mir) = match self.fe.game_type {
            // a running series: its round `Track<raceIndex+1>` with that row's direction
            // (0x4FC20E…0x4FC3C3); none running: `Knockout.Track`'s linked row (slot 0x78, then
            // 0x4FA690, 0x4FC3CD…0x4FC411) and nothing else — `rev` / `mir` keep the zeros
            // 0x4FC0E3 / 0x4FC0E6 wrote, so the wall shows the selected row forward and unmirrored
            game_type::KNOCKOUT => match self.ko.knockout.as_ref().filter(|k| k.state.active) {
                Some(k) => {
                    let r = m.ko_row(k.state.race_index.max(0) as usize);
                    (m.tracks.get(r.track_idx)?.clone(), r.backwards, r.mirror)
                }
                None => (m.ko_track(m.ko_sel).to_string(), false, false),
            },
            game_type::QUICK_KNOCKOUT => (m.looped_track().to_string(), m.backwards, m.mirror),
            // 0 and 3 (0x4FC108 / 0x4FC148): `Track1.Track` with `Track1.Direction`
            0 | 3 => (m.track().to_string(), m.backwards, m.mirror),
            // the test drives 6…8 (0x4FC691): `Track1.Track` alone — forward, unmirrored
            6..=8 => (m.track().to_string(), false, false),
            // above 11 the jump table is skipped (`ja 0x4FC6C6`) and the answer is null
            _ => return None,
        };
        let paths = &self.paths;
        let table = self.fe.trk_table.get_or_insert_with(|| {
            std::fs::read(paths.fe_data().join("Data").join("nfs5.trk")).ok().and_then(|d| nfs_formats::career::parse_track_table(&d).ok()).unwrap_or_default()
        });
        Some((table.iter().find(|t| t.file.eq_ignore_ascii_case(&file))?.clone(), rev, mir))
    }

    /// `FETrackSelect3DRoom` — its tick **0x4EA9B0** and draw **0x4EA660** (`nfs_game::room::
    /// TrackRoom`): the floor `track` once, then `trackwall` four times at `YRot`, `+0.25`, `+0.5`
    /// and `+0.75`, each at the fly-in's place and `XRot` (0x4EA7D3…0x4EA94F), both lit by the room
    /// block (0x4E84C0 with 0, 0x4EA74E / 0x4EA75E). No car: the class never reads `[+0x26C]`.
    ///
    /// The pictures: each blit the tick asks for writes frame `k` of `TrackArt/<art>.fsh` (the
    /// `nfs5.trk` row's `+0x44`, 0x4EACD5…0x4EACFF) into the page at (0, 0) — flipped left to right
    /// around the blit on a mirrored track (0x563320) — and on frame 0 the finish flag (entry 6) on
    /// a reversed track or the start flag (entry 5) otherwise at `track_marker_at` (0x4EADA5…
    /// 0x4EAE34). Both go through the software blitter into the 565 page, so the flag's alpha is
    /// dropped (0x56D4C0 → 0x571630 converts it to format 0x7D, 8888, and the page's row writer
    /// keeps `r g b`) — MEDIUM, the converter's table was not followed to the end.
    ///
    /// The fly-in starts when the room's transition is settled (0x4E0E20, `[+0x12C] == 2`) — the
    /// room object's own (`fe_room_tick`). *(Until 2026-09-26 the port took the screen's, an
    /// approximation.)* The x of the place is mirrored into this port's camera,
    /// and so is the turn about y, as for the other rooms; `XRot` is applied after `YRot`, as
    /// 0x4D1620 multiplies it on the right of the matrix 0x4D1600 made (0x532470).
    fn fe_track_items(&mut self, room_light: &nfs_game::world::LightBlock) -> Option<Vec<nfs_renderer::DrawItem>> {
        use nfs_game::room::{track_marker_at, TrackRoom};
        use nfs_game::world::FRONT_END_PASSES;
        if self.fe.room.len() != 2 {
            return None;
        }
        let now = (self.fe.ms * 128 / 1000) as u32;
        // 0x4E0E20 on the room itself: its own transition at rest
        let settled = self.fe.room_obj.is_some_and(|(_, t)| matches!(t, nfs_game::layout::Transition::Idle));
        let track = self.fe_room_track();
        let back = self.fe.track_turn_back;
        let tr = self.fe.track_room.get_or_insert_with(|| TrackRoom::new(now));
        let (blits, turn) = match &track {
            Some((info, rev, mir)) => tr.tick(now, info.id as usize, *rev, *mir, back),
            None => (Vec::new(), 0.001),
        };
        tr.fly(now, settled);
        let (pos, xrot, yrot) = (tr.pos, tr.xrot, tr.yrot);
        if let Some((info, rev, mir)) = track.filter(|_| !blits.is_empty()) {
            if self.fe.track_art.as_ref().is_none_or(|(a, _)| !a.eq_ignore_ascii_case(&info.art)) {
                let dir = self.paths.fe_data().join("TrackArt");
                let want = format!("{}.fsh", info.art);
                let file = std::fs::read_dir(&dir)
                    .ok()
                    .and_then(|d| d.flatten().map(|e| e.path()).find(|p| p.file_name().and_then(|n| n.to_str()).is_some_and(|n| n.eq_ignore_ascii_case(&want))));
                let entries = file
                    .and_then(|p| std::fs::read(p).ok())
                    .and_then(|data| {
                        let f = nfs_formats::fsh::Fsh::parse(&data).ok()?;
                        Some((0..f.entries.len()).filter_map(|i| Some((f.decode(&data, i).ok()?, f.entries[i].blocks.first()?.misc))).collect::<Vec<_>>())
                    })
                    .unwrap_or_default();
                self.fe.track_art = Some((info.art.clone(), entries));
            }
            // 0x563320 around each blit on a mirrored track: the art flipped left to right
            let flip = |img: &nfs_formats::fsh::DecodedImage| -> Vec<u8> {
                let (w, h) = (img.width as usize, img.height as usize);
                let mut out = img.rgba.clone();
                if mir {
                    for y in 0..h {
                        for x in 0..w {
                            out[(y * w + x) * 4..][..4].copy_from_slice(&img.rgba[(y * w + (w - 1 - x)) * 4..][..4]);
                        }
                    }
                }
                out
            };
            let art = self.fe.track_art.as_ref().map(|(_, e)| e.as_slice()).unwrap_or(&[]);
            if let Some(r) = self.renderer.as_mut() {
                let wall = &mut self.fe.room[1].1;
                for b in &blits {
                    let Some((img, misc)) = art.get(b.frame) else { continue };
                    wall.blit_page(r, b.page, &flip(img), img.width, img.height, (0, 0));
                    if b.frame == 0
                        && let Some((mark, mm)) = art.get(if rev { 6 } else { 5 })
                    {
                        let (x, y) = track_marker_at(misc[0] as i16, img.width as u16, mm[0] as i16, mm[1] as i16, mark.width as u16, mir);
                        wall.blit_page(r, b.page, &flip(mark), mark.width, mark.height, (x, y));
                    }
                }
            }
        }
        // the panels, channels 20…31 (0x4EAF75…0x4EB0A4)
        for n in 20..=31u8 {
            self.fe.room[1].1.set_channel_vec(n, [turn, 0.0, 0.0]);
        }
        // ENHANCEMENT E52 (FE-WALLSEAM): the panels meet; off (also F12 / `NFS_ENH=off`) = the original's panels
        self.fe.room[1].1.seam_closed = self.renderer.as_ref().is_some_and(|r| r.enhancements().is_on(nfs_renderer::E52));
        use std::f32::consts::TAU;
        let place = |y: f32| Mat4::from_translation(Vec3::new(-pos[0], pos[1], pos[2])) * Mat4::from_rotation_x(xrot * TAU) * Mat4::from_rotation_y(-y * TAU);
        let mut items = self.fe.room[0].1.draw_items_block(nfs_game::world::CarPose::still(place(yrot)), &FRONT_END_PASSES, room_light);
        for k in 0..4 {
            items.extend(self.fe.room[1].1.draw_items_block(nfs_game::world::CarPose::still(place(yrot + k as f32 * 0.25)), &FRONT_END_PASSES, room_light));
        }
        Some(items)
    }

    /// The front end's own sprites: the previewed `.lay` screen over its background, the bottom bar
    /// and the port's key hint, or the text menu when no layout is loaded.
    pub(crate) fn fe_sprites(&self) -> Vec<Sprite> {
        match &self.fe.layout_preview {
            Some(l) => {
                let aspect = self.renderer.as_ref().map(|r| r.aspect()).unwrap_or(1.6);
                let controls = l.controls();
                // `state_for`'s `selected` parameter stands in for `[widget+0x10C] & 8`
                // (controls.md §4.109/§4.111), which the original sets only on the chronicle's
                // five model-group buttons (0x5077D0) — never from a keyboard cursor, since the
                // FE is pointer-only (§4.38). The port's own Up/Down stepping needs some index to
                // paint, but painting it before it has ever been used invents a highlight no
                // original screen shows at rest (2026-09-28: `selectname.lay`'s `создать игрока`
                // showed permanently selected/gold this way). `layout_nav_used` gates it to
                // "after the first Up/Down on this screen" — `layout_sel` itself still names
                // whichever control Enter would activate.
                let sel = controls
                    .get(self.fe.layout_sel.min(controls.len().saturating_sub(1)))
                    .map(|c| c.index)
                    .filter(|_| self.fe.layout_nav_used);
                let mut v = l.letterbox_bars(aspect);
                // 0x4DA890 before the frame's 2D: the kit's depth back to 0.99998 over a cleared
                // depth buffer, the alpha test as the last frame's room left it — every depth mask
                // of the frame (the background, the screens, the bar, a dialog) steps from here
                nfs_game::layout::fe_depth::begin_frame();
                // 0x4D2F30, the front end's draw: the one background `[fe+0xE4]` (the bottom
                // layer's `data.screen`, 0x4D30E7; see the draw below), the bottom bar's career era tabs (slot 41,
                // 0x4D30F2), then the screens bottom first — the covered ones under the one on
                // show. (the earlier premise below is WITHDRAWN (ed2b895d): 0x4D3040 reaches widget slot 26 = the stub 0x5258A0, nothing is drawn there; the covered car is the room-car feed above. Former text:) a covered screen's own 3D car
                // views are not rendered (the port renders the top screen's only). The original runs
                // **every** layer's screen's slot 0xA0 each frame (0x4D3040…0x4D3079, a loop over the
                // layer vector `[fe+0xD8]` with no cover test), so a car view under an overlay still
                // draws; the shipped overlay pairs with one are settings over QuickRace, VictoryMessage
                // over VictoryRoom and testdriveoval over dealership. Needs the covered screens'
                // widgets carried into `load_fe_room` / the view loop (their `fe.cars` slots collide
                // by widget index across layers) and an overlay flow to check it by eye.
                // 0x4C8760 / 0x4C8840: a widget whose screen is up takes the state of the first
                // layer's screen (0x4D63C0) and the larger progress of the two (0x4D6300) — the
                // bottom bar and the screens of the layers above the first
                let front = self.fe.layout_under.first().map_or(l, |(_, u)| u).transition();
                for (_, u) in self.fe.layout_under.iter().skip(1) {
                    u.take_front_transition(front);
                }
                if !self.fe.layout_under.is_empty() {
                    l.take_front_transition(front);
                }
                if let Some(b) = &self.fe.layout_bottom {
                    b.take_front_transition(front);
                }
                // the background object `[fe+0xE4]` is made from the **bottom** layer's `data.screen`
                // (0x4D2570 0x4D27B0…0x4D27D8 reads slot 0x84 of `[[[fe+0xD8]]]`; 0x4D1BD0 swaps it
                // only when that name differs), so an overlay keeps the covered screen's
                let base = self.fe.layout_under.first().map_or(l, |(_, u)| u);
                base.background_take_front_transition(front);
                v.extend(base.background_sprites(aspect, &self.fe.strings, &|a| self.accessor_value(a)));
                v.extend(self.fe_career_tabs(aspect));
                // the first layer's screen (0x4D30F8…0x4D3114), then the bottom bar (slot 0x3C,
                // 0x4D3166, the bar made at 0x4D39D3), then the layers 1… (0x4D323E skips index
                // 0, 0x4D3250) — so a layer raised over the first covers the bar
                // the pointer is drawn once, last (0x4E1C90 at 0x4D32EF): every screen of the frame holds its own back
                let drawn: Vec<&nfs_game::layout::LayoutScreen> =
                    self.fe.layout_under.iter().map(|(_, u)| u).chain(std::iter::once(l)).chain(self.fe.layout_bottom.iter()).collect();
                for u in &drawn {
                    u.hold_cursor(true);
                }
                let screen = |v: &mut Vec<Sprite>, u: &nfs_game::layout::LayoutScreen, sel: Option<usize>| {
                    v.extend(u.sprites_own(aspect, &self.fe.strings, sel, &|a| self.accessor_value(a)));
                };
                match self.fe.layout_under.first() {
                    Some((_, u)) => screen(&mut v, u, None),
                    None => screen(&mut v, l, sel),
                }
                if let Some(b) = &self.fe.layout_bottom {
                    // the bar's slot 15 0x4D83B0: its oval flash (0x520B80), then its own parts
                    // (0x528760)
                    v.extend(b.bar_oval_sprites(aspect));
                    v.extend(
                        b.sprites(aspect, &self.fe.strings, None, &|a| self.accessor_value(a)),
                    );
                }
                if !self.fe.layout_under.is_empty() {
                    for (_, u) in self.fe.layout_under.iter().skip(1) {
                        screen(&mut v, u, None);
                    }
                    screen(&mut v, l, sel);
                }
                // a dialog over everything (§4.147)
                if let Some((d, _)) = &self.fe.dialog {
                    v.extend(l.dialog_sprites(d, aspect, &self.fe.strings, self.fe.mouse_down));
                }
                // PORT-DEVIATION D64: the pad's keys beside the bottom bar's buttons while a standard pad is connected
                v.extend(self.fe_pad_glyphs(aspect));
                // last of the frame, over the layers, the bar and the dialog: one pointer in the highest shape any screen
                // asked for (0x4E1E50 → 0x4E1C90 at 0x4D32EF), at the front screen's pointer
                let shape = drawn.iter().filter_map(|u| u.cursor_request()).max();
                for u in &drawn {
                    u.hold_cursor(false);
                }
                if let Some(shape) = shape {
                    l.pointer_sprite(&mut v, aspect, shape);
                }
                // the port's own key-hint line, a diagnostic the original has no counterpart
                // to: drawn only under `NFS_FE_HINTS` (decided 2026-09-27 — until
                // then it was always on, and the credits roll drew over it in the oval)
                if let Some(f) = self.fe.menu.as_ref().and_then(|m| m.font.as_ref()).filter(|_| nfs_game::config::cfg().nfs_fe_hints.is_set()) {
                    let name = self.fe.layout_name.clone().unwrap_or_default();
                    let hint = if l.can_play() {
                        "UP/DOWN SELECT   LEFT/RIGHT CHANGE   ENTER RACE   B BACK   ESC EXIT"
                    } else {
                        "UP/DOWN SELECT   LEFT/RIGHT CHANGE   ENTER FOLLOW   B BACK   ESC EXIT"
                    };
                    // above the bottom bar, not on it: the bar's four buttons occupy the bottom
                    // 24 of the 480 design rows (`bottombar.lay` section 7), and since the draw
                    // order was corrected (§4.67) they are actually drawn there. This line is the
                    // port's own key hint, not the original's.
                    v.extend(f.sprites(
                        &format!("{name}   {hint}"),
                        [0.02, 0.915],
                        0.025,
                        [0.6, 0.6, 0.6, 0.9],
                    ));
                }
                v
            }
            None => {
                let mut v = self.fe.menu.as_ref().map(|m| m.sprites(self.career.as_ref())).unwrap_or_default();
                // no screen on show: 0x4D63C0 answers 2 (up) and 0x4D6300 0
                if let Some(b) = &self.fe.layout_bottom {
                    b.take_front_transition(nfs_game::layout::Transition::Idle);
                }
                // a dialog over the port's own text menu, painted by the bottom bar's screen —
                // the dialog belongs to no screen of its own (§4.147)
                if let (Some((d, _)), Some(b)) = (&self.fe.dialog, &self.fe.layout_bottom) {
                    let aspect = self.renderer.as_ref().map(|r| r.aspect()).unwrap_or(1.6);
                    v.extend(b.dialog_sprites(d, aspect, &self.fe.strings, self.fe.mouse_down));
                }
                v
            }
        }
    }

    /// The bottom bar's career era tabs, **0x4D83F0** (`RE/notes/career.md` §12): drawn only
    /// with a current screen `[[0x65B928]+0xE0]` (0x4D841B), `Game.GameType` 4 (0x4D8454) and the
    /// screen's slot 0xAC false (0x4D8461 — [`slot_ac`]). The era is `[0x691E50]` (0x5032D0) as
    /// 0…2, the year `[0x5DB764]` (0x5032C0); with no career loaded neither global was set
    /// by one, so no era is lit and no tab drawn. The front screen's progress is 0x4D6300's
    /// `0x4E0D90(0)` on the bottom layer's screen.
    fn fe_career_tabs(&self, aspect: f32) -> Vec<Sprite> {
        // slot 0xAC of `[[0x65B928]+0xE0]` (0x4D8461) — the callback list, the bottom layer's
        let (Some(l), Some(b)) = (self.fe_base_layout(), self.fe.layout_bottom.as_ref()) else { return Vec::new() };
        if self.fe.game_type != game_type::TOURNAMENT || slot_ac(&callback_list_of(l)) {
            return Vec::new();
        }
        let era = self.career.as_ref().map(|c| match c.career.era {
            nfs_formats::career::Era::Classic => 0,
            nfs_formats::career::Era::Golden => 1,
            nfs_formats::career::Era::Modern => 2,
        });
        let year = self.career.as_ref().map_or(0, |c| i32::from(c.career.year));
        let front = self.fe.layout_under.first().map_or(l, |(_, u)| u).transition().progress();
        b.career_tabs_sprites(aspect, &self.fe.strings, front, era, year)
    }

    /// The zone damages of the car a 3D widget's accessor holds (`FECar+0x6A8`, ten floats, the
    /// owned car's own) — the garage's selected car for `OwnedCars.Car`, the lot's for
    /// `UsedCar.Car`; nothing for a source without one.
    fn fe_car_damage(&self, accessor: Option<&str>) -> [f32; 10] {
        let Some(c) = self.career.as_ref() else { return [0.0; 10] };
        match accessor.map(|a| a.split('(').next().unwrap_or(a).trim()) {
            Some("OwnedCars.Car") => c.career.garage.get(c.car_sel).map(|o| o.damage).unwrap_or([0.0; 10]),
            Some("UsedCar.Car") => c.career.market.get(self.fe.usedcar_sel).map(|o| o.damage).unwrap_or([0.0; 10]),
            _ => [0.0; 10],
        }
    }
}

/// A front-end **room** model's lamp slots: every one lit at 1.0 (0x4D1397…0x4D13AA).
const ROOM_LAMPS: [(bool, f32); 14] = [(true, 1.0); 14];

/// The front end's 3D view planes: the view `[0x65B928]+0xFC` is built by 0x4D3728 → 0x4672F0 with
/// the camera object's `+4` / `+8` (`[0x628130]`, set by its constructor 0x4677E0 to 0.15 / 700.0,
/// 0x4677F5 / 0x4677FC), which 0x4672F0 stores at the view's `+0x18` / `+0x24` (0x4673B0…0x4673C4);
/// 0x466F30 hands those to the projection 0x5391B0 (0x466FDD…0x46700C) and 0x467230 folds
/// `cam[+0xC] = far·near/(far − near)` from them. Only the race's main view has its near rewritten
/// (0x464F80), so the rooms keep these. They scale state 0x18's depth bias (the cars' `Rs` blocks, the
/// blob shadow's `−20000·cam[+0xC]/d²`).
pub(crate) const FE_NEAR: f32 = 0.15;
pub(crate) const FE_FAR: f32 = 700.0;

/// Every item of a front-end 3D view in the order the original flushes them: the front end queues
/// each room model and car on the view's `+0xC` list and draws it farthest first (0x466660), and
/// the dealership flushes every draw at once (0x467290 after each 0x4D15E0 / 0x4D15F0). A room's
/// list key is its box centre `car+0x330` — the room's place raised by half its box (0x4D1700,
/// `+0x334 = y + car+0x3AC`), several metres up — against the car's, half a car's height up at
/// the same place (0x4430A0 → 0x4436C0, `round(d²)` from the eye at 0x4431F8), so with every
/// shipped rig (`y` −1.1 / −1.2 under the eye) the room is drawn before its car. The port's
/// stages would draw the room's blended materials after every opaque part instead; `early`
/// keeps the submission order, which is what lets the car's blob shadow lie on the floor under
/// the car (it has no depth writes, so a floor drawn after it would cover it).
fn in_submission_order(mut items: Vec<nfs_renderer::DrawItem>) -> Vec<nfs_renderer::DrawItem> {
    for it in &mut items {
        it.early = true;
    }
    items
}

/// The model matrix `R3DCar` slot 3 **0x443490** builds for the front end's reflection pass
/// (`car+0x471` set, 0x4432E5 → `call [edx+0xC]`): after the model flip `S(−1, 1, −1)`
/// (0x443506) and the car's rotation `car+0x364` (0x443534, no translation: 0x5BB2B0) it pushes
/// **`S(1, −1, 1)`** (0x443564) and only then the translation `car+0x330 − up·car+0x3AC`
/// (0x4435A0) — the model mirrored through the horizontal plane at its own origin, the floor it
/// stands on. `place` is the port's ordinary `T · R` for the same car.
fn reflected(place: Mat4) -> Mat4 {
    let t = Mat4::from_translation(place.w_axis.truncate());
    t * Mat4::from_scale(Vec3::new(1.0, -1.0, 1.0)) * t.inverse() * place
}

/// One front-end car through `R3DCar` slot 2 **0x437AB0**: the blob shadow 0x43B820 first (when
/// the car has one — `[R3DCar+0x700]`, set for every front-end car by 0x4D138A and cleared only by
/// the garage's draw, 0x4E9D15), then the model 0x4432B0 — reflected (slot 3, 0x443490) when the
/// draw was queued with `+0x471` (0x4D15F0, the dealership's first pass).
fn fe_car_draw(
    car: &CarModel,
    place: Mat4,
    passes: &[nfs_game::world::CarPass],
    light: &nfs_game::world::LightBlock,
    blob: Option<(nfs_renderer::MeshId, nfs_renderer::MaterialId)>,
    reflect: bool,
) -> Vec<nfs_renderer::DrawItem> {
    let mut out: Vec<nfs_renderer::DrawItem> = blob.and_then(|b| fe_blob_shadow(b, place, car.box_half)).into_iter().collect();
    let m = if reflect { reflected(place) } else { place };
    out.extend(car.draw_items_block(nfs_game::world::CarPose::still(m), passes, light).into_iter().map(|mut it| {
        it.mirrored = reflect;
        it
    }));
    in_submission_order(out)
}

/// **0x43B820 in the front end** (`[0x65B928]` set): slot 22 0x43B220's front-end branch
/// (0x43B471…0x43B5A3) lays the corners `(∓ex, −ey, ∓ez)` — `car+0x3A8 / +0x3AC / +0x3B0`, the
/// order −−, +−, ++, −+ — through the car's basis `car+0x364` and its origin `car+0x330` (0x532A80)
/// into the table 0x611570, `w` 1; whatever the distance, one quad (0x43B92B → 0x43B94C, 0x43B984
/// → 0x43BB00) over those four with the uvs 0x5CD5F0 `(0,0) (1,0) (1,1) (0,1)`, white vertices
/// (`[ebp−0x2C…−0x20]` = −1), `Render/common.fsh`'s `SHAD` (0x44D320 on `[0x613E04]`, 0x43B967),
/// through the primitive helper 0x59F070 (blended, no light of its own — `TRACK_LIGHT`, as the
/// race's), depth writes off around it (0x43B8D7 / 0x43BB27) and the depth bias
/// `fistp(−20000 · cam[+0xC] / d²)` (0x43B89E…0x43B8BD, `d²` from the eye to `car+0x330`). The
/// origin is the place raised by `ey` (0x4D1700), so the corners lie on the model's ground:
/// `place · (±ex, 0, ±ez)`. The quad is the unit one `(±1, 0, ±1)` scaled by the box.
fn fe_blob_shadow(blob: (nfs_renderer::MeshId, nfs_renderer::MaterialId), place: Mat4, half: Vec3) -> Option<nfs_renderer::DrawItem> {
    if half == Vec3::ZERO {
        return None;
    }
    // the front end's eye is the origin (`fe_room_items` puts the camera there)
    let origin = place.transform_point3(Vec3::new(0.0, half.y, 0.0));
    let d2 = origin.length_squared().max(1e-6);
    let k = FE_FAR * FE_NEAR / (FE_FAR - FE_NEAR);
    // `fld [cam+0xC]; fmul −20000; fdiv d²` on the x87 stack, `fstp` to a float, `fistp`
    let bias = ((-20000.0 * k as f64 / d2 as f64) as f32).round_ties_even() as i32;
    Some(nfs_renderer::DrawItem {
        layer_light: Some(nfs_game::world::TRACK_LIGHT),
        // the flush 0x466660's `GREATER 10` (Thrash 0x24 ← 10 at 0x466703 / 0x46666D), which 0x43B820
        // does not change: the front end flushes through the same function (0x467290 → 0x466660)
        alpha_test: true,
        alpha_ref: 10,
        early: true,
        depth_bias: bias,
        ..nfs_renderer::DrawItem::new(blob.0, blob.1, place * Mat4::from_scale(Vec3::new(half.x, 1.0, half.z)))
    })
}

/// The half-angle of the view the boxed cars are drawn in. The front end's frame makes its
/// second 3D view `[0x65B928]+0x104` current (0x4D3195 → 0x467230) before the widgets' per-frame
/// pass, so a `NFS5.3DCAR` widget's car (0x4C0ACC → 0x4D15E0) goes into that view, not into the
/// room's `+0xFC`. The view is built with 45 (0x4673D5), set to 45 again at the front end's
/// start (0x4D3925…0x4D3936), and no room touches it: 0x4D6240 writes only `+0xFC`'s angle, and
/// `nfs5.dll` patches 37.5 sites, not this one. Drawn with the room's 37.5 the used-car screen's
/// car stood low and to the right and came out wider than its box.
const BOX_VIEW_HALF_ANGLE: f32 = 45.0;

/// The size a boxed car's view is rendered at: the 4:3 part of a `w × h` window, as tall as the
/// window (or as wide, on a window narrower than 4:3). 4:3 is the port's choice, not a value read from
/// the exe: the original's screens are 4:3, and the widgets' boxes are laid out for that.
fn box_view_size(w: u32, h: u32) -> (u32, u32) {
    if w * 3 >= h * 4 {
        (((h as f32) * 4.0 / 3.0).round() as u32, h)
    } else {
        (w, ((w as f32) * 3.0 / 4.0).round() as u32)
    }
}

#[cfg(test)]
mod box_view_tests {
    use super::box_view_size;

    #[test]
    fn the_box_view_is_the_4_3_part_of_the_window() {
        assert_eq!(box_view_size(7680, 2160), (2880, 2160));
        assert_eq!(box_view_size(1920, 1080), (1440, 1080));
        assert_eq!(box_view_size(1024, 768), (1024, 768));
        assert_eq!(box_view_size(1280, 1024), (1280, 960));
    }
}

/// The turn `FECar3DControl`'s tick gives a boxed car (`positiontype` 1…3, 0x4C086C…0x4C08BD):
/// the clock over twenty seconds' worth of its rate as the yaw (0x4D1600 → 0x532600, about y),
/// the other way round for type 2 (0x4C0896 `fchs`), then a fixed −0.02 turn about x on top
/// (0x4D1620 → 0x5325A0). The car's own rotation, not the room's spin. The sense is the running original's
/// (car compare, 2026-12-15): the left car goes front → nose left → rear, clockwise from above, the right one mirrored.
fn boxed_car_rotation(ms: u64, position_type: i64) -> Quat {
    let turns = (ms % 20_000) as f32 / 20_000.0;
    let yaw = if position_type == 2 { -turns } else { turns };
    Quat::from_rotation_x(-0.02 * std::f32::consts::TAU) * Quat::from_rotation_y(yaw * std::f32::consts::TAU)
}

#[cfg(test)]
mod box_view_angle_tests {
    use super::BOX_VIEW_HALF_ANGLE;

    /// Where a point of the boxed view lands on the 640 × 480 design screen.
    fn design_xy(p: [f32; 3]) -> (f32, f32) {
        let ty = (nfs_game::camera::fov_y_window_at(BOX_VIEW_HALF_ANGLE, 4.0 / 3.0) * 0.5).tan();
        let tx = ty * 4.0 / 3.0;
        (320.0 + 320.0 * p[0] / p[2] / tx, 240.0 - 240.0 * p[1] / p[2] / ty)
    }

    #[test]
    fn the_used_car_sits_in_its_box() {
        // `usedcardamage.lay`'s `ID_Used3DCar` (positiontype 3) in its panel: x 327…595, y 188…357
        let (x, y) = design_xy([2.4, -1.2, 6.2]);
        assert!((327.0..595.0).contains(&x) && (188.0..357.0).contains(&y), "{x} {y}");
        // a 4.4 m car side on still fits across the box
        let (l, _) = design_xy([2.4 - 2.2, -1.2, 6.2]);
        let (r, _) = design_xy([2.4 + 2.2, -1.2, 6.2]);
        assert!(l > 327.0 && r < 595.0, "{l} {r}");
    }
}

#[cfg(test)]
mod boxed_car_rotation_tests {
    use super::boxed_car_rotation;
    use glam::{Quat, Vec3};

    #[test]
    fn one_turn_every_twenty_seconds_with_the_tilt() {
        let tilt = Quat::from_rotation_x(-0.02 * std::f32::consts::TAU);
        assert!(boxed_car_rotation(0, 3).abs_diff_eq(tilt, 1e-6));
        assert!(boxed_car_rotation(20_000, 3).abs_diff_eq(tilt, 1e-6));
        // a quarter turn in five seconds, type 2 the mirror of types 1 and 3
        let a = boxed_car_rotation(5_000, 3) * Vec3::Z;
        let b = boxed_car_rotation(5_000, 2) * Vec3::Z;
        assert!((a.x + b.x).abs() < 1e-5 && a.x.abs() > 0.9, "{a} {b}");
        // the left car of the compare screen: nose to the viewer (−z), then to the left (−x)
        let nose = |ms| boxed_car_rotation(ms, 1) * Vec3::Z;
        assert!(nose(10_000).z < -0.9 && nose(15_000).x < -0.9, "{} {}", nose(10_000), nose(15_000));
    }
}
