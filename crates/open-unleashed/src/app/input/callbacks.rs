//! The callbacks of a layout screen's buttons, in the order `App::layout_key_sel` asks them: each group answers whether the button was its.

use super::*;

impl App {
    /// The network screens' buttons, the account's and the parts shop's five.
    pub(super) fn layout_comms_button(&mut self, c: &nfs_game::layout::Control, event_loop: &LoopCtl) -> bool {
        let Some(l) = self.fe.layout_preview.as_ref() else { return false };
        // the network screens' own callbacks. What the original's handlers behind
        // `ID_COMMSSERVERSCREEN` and friends do has not been read; these do what the
        // protocol of `network.md` §7 allows and nothing more.
        // (`READY` and `EJECTPLAYER` belong to the lobby screens, where the browsing lobby
        // is gone and the session is what is open)
        // `accountlogin.lay`'s three (`FEMainScreen`, registered 0x510034 / 0x50C5B1 / 0x510045)
        if let Some(cb) = c.callback.as_deref()
            && matches!(cb, "SIGNON" | "CLEARACCOUNTINFO" | "REGISTERUSER")
            && self.fe.layout_name.as_deref().is_some_and(|n| n.eq_ignore_ascii_case("accountlogin"))
        {
            self.account_callback(cb, event_loop);
            return true;
        }
        if (self.net.lobby.is_some() || self.net.session.is_some())
            && let Some(cb) = c.callback.as_deref()
            && matches!(
                cb,
                "CREATE" | "JOIN" | "CONNECT" | "DIAL" | "ENTER" | "EJECTPLAYER" | "READY"
            )
        {
            // a button the screen's tick has disabled (0x50D880) takes no press
            if !l.widget_disabled(c.index) {
                self.network_callback(cb, event_loop);
            }
            return true;
        }
        // `parts.lay`'s and `advancedrepair.lay`'s five each, unless the button is off
        if let Some(cb) = c.callback.as_deref()
            && parts_shop::CALLBACKS.contains(&cb)
            && self.on_parts_shop()
        {
            if !l.widget_disabled(c.index) {
                self.parts_shop_callback(cb);
            }
            return true;
        }
        false
    }

    /// The garage's: the quick repair (`repair.lay`) and the car set-up (`carsetup.lay`).
    pub(super) fn layout_garage_button(&mut self, c: &nfs_game::layout::Control) -> bool {
        // `repair.lay`: `GOTOQUICKFIX` (0x50F080) clears the ten `QUICKFIX.*` ticks and goes on
        // to its destination; `QUICKFIX` (0x50F110) sums the ticked categories' costs
        // (0x4EFBC0…0x4EFF80) and raises one-button 809 (0x329) when that is more than the
        // money (0x5012D0), else repairs each ticked category (0x4F0490…0x4F0830) and clears
        // the ticks (0x50F359…0x50F3D8)
        if c.callback.as_deref() == Some("GOTOQUICKFIX") {
            self.fe.repair_ticks.clear();
        }
        if c.callback.as_deref() == Some("QUICKFIX")
            && self.career.is_some()
        {
            // the slots' order, +0x284…+0x2A8 (0x50EEC0…0x50F03E)
            let ticked: Vec<(&str, &'static [u16])> = QUICKFIX_NAMES
                .iter()
                .filter(|n| self.fe.repair_ticks.contains(**n))
                .filter_map(|n| Some((*n, quickfix_kinds(n)?)))
                .collect();
            let short = self.career.as_ref().is_some_and(|cu| {
                let sel = garage_sel(cu);
                let total: i64 = ticked.iter().map(|(_, k)| cu.career.repair_cost(&cu.tables, sel, k)).sum();
                cu.career.money < total
            });
            if short {
                self.fe_raise_dialog(nfs_game::dialog::DialogKind::One, 809, [0, 0], DialogFor::Notice);
            } else if let Some(cu) = self.career.as_mut() {
                let sel = garage_sel(cu);
                // each box's fix function (0x50F27D…0x50F354): COSMETIC is 0x4F0750 (the ten
                // zones and the body part), OVERALL 0x4F0830, the rest their categories
                for (name, kinds) in &ticked {
                    let fix = match *name {
                        "COSMETIC" => nfs_game::career::QuickFix::Body,
                        "OVERALL" => nfs_game::career::QuickFix::Overall,
                        _ => nfs_game::career::QuickFix::Kinds(kinds),
                    };
                    let _ = cu.career.repair(&cu.tables, sel, fix);
                }
                self.fe.repair_ticks.clear();
            }
            self.bind_checks();
            self.bind_repair_bars();
            self.bind_indicator_bars();
            return true;
        }
        // `carsetup.lay`'s three (0x4F1A30 / 0x4F1A50 / 0x4F1A70) on the garage car
        // (`OwnedCars.Car`, 0x4F18D0): `SAVESETTINGS` commits the sliders (0x4F14B0) and copies the setup over the backup (0x4EF4E0),
        // `LOADSETTINGS` the backup over the setup (0x4EF4C0) and `DEFAULTSETTINGS` puts the
        // constructor's defaults back (0x4EF500); the last two re-read the sliders
        // (0x4F1080). Leaving the screen commits too (its destructor 0x4F1A00 calls
        // 0x4F14B0), so an edit stays unless LOADSETTINGS took it back — `LOAD` is the cancel.
        if let Some(cb @ ("SAVESETTINGS" | "LOADSETTINGS" | "DEFAULTSETTINGS")) = c.callback.as_deref()
            && let Some(cu) = self.career.as_mut()
        {
            let sel = garage_sel(cu);
            if let Some(o) = cu.career.garage.get_mut(sel) {
                match cb {
                    "SAVESETTINGS" => o.save_setup(),
                    "LOADSETTINGS" => o.load_setup(),
                    _ => o.default_setup(),
                }
            }
            self.bind_indicator_bars();
            return true;
        }
        false
    }

    /// The race's kind: the knockout's draw, `Game.GameType` and `Comms.GameMode`.
    pub(super) fn layout_game_type_button(&mut self, c: &nfs_game::layout::Control) -> bool {
        let Some(l) = self.fe.layout_preview.as_ref() else { return false };
        // `locationsetup.lay`'s `MAKERANDOMKNOCKOUT` (0x50D570)
        if c.callback.as_deref() == Some("MAKERANDOMKNOCKOUT")
            && let Some(m) = self.fe.menu.as_mut()
        {
            m.fit_ko();
            // CRT `rand`'s state is the process's (seed 1 until the first race's `srand(time)`,
            // 0x418100); the port seeds from the clock — the same unobservability, the draws are the original's
            let seed = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|d| d.as_nanos() as u32).unwrap_or(1);
            m.randomize_knockout(&mut nfs_game::movie_overlay::CRand::new(seed));
            self.bind_lists();
            return true;
        }
        // `singleplayer.lay`'s three game types reset the track rows and the car row
        // (0x510C30 / 0x510CA0 / 0x510D10) and then go on to their `destination`
        if matches!(c.callback.as_deref(), Some("SETTYPEQUICKRACE" | "SETTYPEKNOCKOUT" | "SETTYPEQUICKKNOCKOUT")) {
            let default_colour = default_paint_colour(&self.fe_car_catalog());
            if let Some(m) = self.fe.menu.as_mut() {
                m.reset_track_rows(default_colour);
            }
            // the car row's reset is `zMergedList.Car` slot 0x2C(0) (0x510C75…0x510C92; 0x510CE5, 0x510D55), and
            // 0x4F49F0 hands a row inside list A to `OwnedCars.Car`'s own SetSelection (0x4F4A09…0x4F4A0F): with
            // a garage that is **garage car 0**, not the one picked before (measured on the
            // running original with a 25-car save)
            if let Some(&first) = self.owned_list().first()
                && let Some(c) = self.career.as_mut()
            {
                c.car_sel = first;
            }
        }
        // each `SETTYPE*` first writes `Game.GameType` through the accessor's slot 0x2C —
        // `FEMainScreen`'s slots 0xEC / 0xF0 / 0xF4 / 0xF8 / 0xFC / 0x100 (vtable 0x5B9D64)
        // are 0x510C30 / 0x510D10 / 0x510CA0 / 0x510B10 / 0x510B50 / 0x510BC0; what the race
        // leaves the front end on keys on it (`after_race_screens`). The career and factory
        // pair then navigate themselves (their `GameSetup.lay` buttons have no
        // `destination`) — below.
        if let Some(t) = match c.callback.as_deref() {
            Some("SETTYPEQUICKRACE") => Some(0),
            Some("SETTYPEQUICKKNOCKOUT") => Some(1),
            Some("SETTYPEKNOCKOUT") => Some(2),
            Some("SETTYPEMULTIPLAYER") => Some(3),
            Some("SETTYPECAREERMODE") => Some(game_type::TOURNAMENT),
            Some("SETTYPEFACTORYDRIVER") => Some(game_type::MISSION),
            _ => None,
        } {
            self.fe.game_type = t;
            // 0x4F3E40's head (`car_lists_head`, spelled out for the borrow): both lots back to row 0
            App::car_lists_head_of(&mut self.fe.dealer, &mut self.fe.usedcar_sel);
            // every one of the six then runs 0x4F3E40, whose 0x4FBC10 (0x4F3EA8) rebuilds
            // the track lists for the new type (0x510B3D, 0x510B7D, 0x510BEE, 0x510C5D,
            // 0x510CCD, 0x510D3D) — `rebuild_track_lists`, spelled out for the borrow. Same
            // 0x4F3E40 call also rebuilds `GenericCar.Car`'s own `[0x6919EC]` list on its
            // new `+0x204` dealer-availability admit rule ([`dealer_flag_admitted`]) — this
            // spelled-out block had not been carrying that along (`cars2` past it too, a
            // pre-existing, separate gap left as found: only `set_track_lists` was called
            // here, not `set_cars2`, so `GenericCar2.Car`'s own list still lags a `SETTYPE*`
            // that does not also change the chronicle year)
            let year = self.career.as_ref().map_or(nfs_game::track_list::START_YEAR, |cu| cu.career.year as i32);
            let catalog = self.career.as_ref().map(|cu| cu.tables.catalog.clone()).unwrap_or_else(|| self.fe_car_catalog());
            let model_dir = self.paths.car_model_dir();
            if let Some(m) = self.fe.menu.as_mut().or(self.fe.menu_template.as_mut()) {
                m.set_track_lists(&self.fe.track_tables, year, t);
                m.set_cars(&catalog, t, &model_dir);
            }
        }
        // `SETTYPECAREERMODE` 0x510B50, after the type and 0x4F3E40: `0x5015B0` — the
        // profile's `[0x691DD5]`, the Evolution intro seen — opens `tournament` through
        // `0x4D2100("tournament", 0, 1)` (0x510B8B), else `0x4D2100("careerfirst", 0, 0)`
        // (0x510BA0) and sets the byte (`jmp 0x5015C0`). `SETTYPEFACTORYDRIVER` 0x510BC0:
        // `0x51B020` — every mission done (the career's `current_mission` none) — pushes
        // `factdone` (`0x4D2100("factdone", 1, 1)`, 0x510C04), else replaces with
        // `factorydriver` (`("factorydriver", 0, 1)`, 0x510C14). The third argument is
        // 0x4D5DF0's "add to the history" (0x4D5E48), so `careerfirst` is not recorded.
        // (0x4F3E40's own lists — the dealer's, the used lot's — are read from the career per use, not stored)
        if c.callback.as_deref() == Some("SETTYPECAREERMODE") {
            let seen = self.career.as_ref().is_some_and(|cu| cu.career.seen_evolution_intro);
            if seen {
                self.fe_open("tournament", 0, true);
            } else {
                self.fe_open("careerfirst", 0, false);
                if let Some(cu) = self.career.as_mut() {
                    cu.career.seen_evolution_intro = true;
                }
            }
            return true;
        }
        if c.callback.as_deref() == Some("SETTYPEFACTORYDRIVER") {
            let done = self.career.as_ref().is_some_and(|cu| cu.career.current_mission(&cu.tables).is_none());
            if done {
                self.fe_open("factdone", 1, true);
            } else {
                self.fe_open("factorydriver", 0, true);
            }
            return true;
        }
        // `protocol.lay`'s four (`FEMainScreen`, registered 0x50FFDF…0x510012): each writes
        // `Comms.GameMode` through slot 0x2C — `SETMODENET` 0 (0x510D80), `SETMODELAN` 1
        // (0x510E00), `SETMODEMODEM` 2 (0x510E30), `SETMODEIP` 3 (0x510E60) — and the
        // button's destination follows. The rebuild after a network race reads it
        // (`after_race_screens`). `SETMODENET` also raises its one-button dialog 78
        // "Checking for updates..." (0x512F70 into `[+0x29C]`, `[+0x296]` = 1) while EA's
        // update thread 0x4A56E0 → 0x4A5750 runs (`update_check_tick`); not carried: the
        // profile save's `Comms.GameMode` dword, which the port's save does not write.
        if let Some(mode) = match c.callback.as_deref() {
            Some("SETMODENET") => Some(0),
            Some("SETMODELAN") => Some(1),
            Some("SETMODEMODEM") => Some(2),
            Some("SETMODEIP") => Some(3),
            _ => None,
        } {
            self.fe.comms_game_mode = mode;
            if mode == 0 {
                // (`update_check_tick`; set by fields: `l` borrows the screen)
                let ticks = crate::app::net::lobby::UPDATE_THREAD_TICKS;
                if self.fe.update_check.is_none() {
                    self.fe.update_check = Some((ticks, true));
                }
                if !self.fe.dialog.as_ref().is_some_and(|(d, p)| *p == DialogFor::UpdateCheck && !d.gone()) {
                    let text = self.fe.strings.get(78).unwrap_or_default().to_string();
                    let mut d = nfs_game::dialog::Dialog::new(nfs_game::dialog::DialogKind::One, text, [0, 0]);
                    d.raise(l.ticks());
                    self.fe.dialog = Some((d, DialogFor::UpdateCheck));
                }
            }
        }
        false
    }

    /// What a screen's button does to that screen: the records, the backs, the options, the profile's save, the arrows.
    pub(super) fn layout_screen_button(&mut self, c: &nfs_game::layout::Control, event_loop: &LoopCtl) -> bool {
        // the location screens' arrows (registered at 0x50C5C7…0x50C63E): each "…INC" is its
        // accessor's slot 0x54, one row on, and each "…DEC" slot 0x50, one row back, both
        // wrapping (0x4BC690 / 0x4BC660); they also set `[0x690A84]` to 0 / 1, the turn
        // direction of the track room's wall (0x4EA9B0, `frontend-3d.md`), which the port's
        // static `trackwall` room does not turn
        // `trackrecords.lay`'s `RESETRECORDS` (0x4FB500): the shipped table over the save,
        // read back
        if c.callback.as_deref() == Some("RESETRECORDS") {
            self.records = Records::reset(&self.paths, &self.records_path);
            self.bind_lists();
            return true;
        }
        // `FactoryVictory.lay`'s `ACCEPTPRIZECAR` (0x51A6D0): the pending prize car
        // (0x51B050) joins the garage through AddOwnedCar 0x502270 — no sort — the pending
        // one is cleared (0x51AF80: `+0xC = −1`), and 0x4D23F0(0) goes back
        if c.callback.as_deref() == Some("ACCEPTPRIZECAR") {
            if let Some(cu) = self.career.as_mut() {
                if let Some(car) = cu.career.accept_promotion(&cu.tables) {
                    tracing::info!(car, "factory prize car accepted");
                }
            }
            self.fe_back(0, event_loop);
            return true;
        }
        // The plain "back" callbacks. `DECLINE` (0x506CB0), `GOBACKNOVALIDATION` (0x506CB0)
        // and `FACTORYDRIVERDONECONFIRM` (0x50CBF0) are 0x4D23F0(0) — the top layer's back,
        // 0x4D5FB0. `GOBACKMINUSONE` (name pushed at 0x50C23E, handler 0x50E5D0 stored at
        // 0x50C260) is `jmp [vt+0xB8]`, and slot 0xB8 is **0x50CC00** in all 31 screen
        // callback-list vtables — 0x4D23F0(−1), as `FDMSGGOBACK`: the top layer's history
        // emptied and the layer closed (0x4D24B0…0x4D2539, sound 4). *(Corrected
        // 2026-09-27: this said slot 0xB4 — 0x50E5A0 is `GOBACK`'s handler, stored at
        // 0x50C229 — so `missionbrief` reached from `factwelcome`, and `missionmap` from
        // `missionbrief`, went back one screen instead of closing the layer.)*
        // These buttons have no `destination`, and on a screen that may start a race they
        // used to fall through to it.
        match c.callback.as_deref() {
            Some("DECLINE" | "GOBACKNOVALIDATION" | "FACTORYDRIVERDONECONFIRM") => {
                self.fe_back(0, event_loop);
                return true;
            }
            Some("GOBACKMINUSONE" | "FDMSGGOBACK") => {
                self.fe_back(-1, event_loop);
                return true;
            }
            _ => {}
        }
        // `OPTIONS` (0x50E5C0 → slot 54, 0x50D310) is the bottom bar's; no shipped screen
        // carries it, but it resolves on every controller, so a button that did would
        // open `options` too rather than fall into the race start below
        if c.callback.as_deref() == Some("OPTIONS") {
            self.fe_options();
            return true;
        }
        // the main menu's (`GameSetup.lay`, `ID_MAINSCREEN`) `LOADGAMEBUTTON`, registered
        // at 0x510023 with the direct handler 0x510AF0: `SaveInfo(name [0x691DC8], picture
        // [0x5DB748])` (0x4DEDA0), which writes nothing for the empty name (0x4DEDB9…
        // 0x4DEDF4). Its `destination=selectname` (offset 1) then goes on below. §4.161.
        if c.callback.as_deref() == Some("LOADGAMEBUTTON")
            && let Some(cu) = self.career.as_mut()
            && !cu.profile.name.is_empty()
        {
            cu.save();
        }
        // `teamprofile.lay`'s arrows (0x519A10 / 0x519A40): `Factory.ProfileNum` one row on
        // or back of its six, wrapping
        if let Some(d) = match c.callback.as_deref() {
            Some("PROFILEINC") => Some(1),
            Some("PROFILEDEC") => Some(-1),
            _ => None,
        } {
            self.fe.factory_profile = ((self.fe.factory_profile as i32 + d).rem_euclid(6)) as usize;
            self.bind_player_pictures();
            return true;
        }
        let arrow = match c.callback.as_deref() {
            Some("TRACK1INC") => Some(("Track1.Track", 1)),
            Some("TRACK1DEC") => Some(("Track1.Track", -1)),
            Some("KNOCKOUTTRACKINC") => Some(("Knockout.Track", 1)),
            Some("KNOCKOUTTRACKDEC") => Some(("Knockout.Track", -1)),
            Some("TOURNREMAININC") => Some(("Tournament.RemainingTracks", 1)),
            Some("TOURNREMAINDEC") => Some(("Tournament.RemainingTracks", -1)),
            Some("LOOPEDINC") => Some(("LoopedTrack.Track", 1)),
            Some("LOOPEDDEC") => Some(("LoopedTrack.Track", -1)),
            _ => None,
        };
        if let Some((acc, delta)) = arrow {
            self.fe.track_turn_back = delta < 0;
            self.set_accessor(acc, delta);
            // was a hand-picked `bind_lists`+`bind_car_logos` pair; every other
            // `set_accessor` site runs the full `bind_after_accessor()` (the audit of the
            // `NFS5.CARSETTINGBUTTON` gap)
            self.bind_after_accessor();
            return true;
        }
        false
    }

    /// Buying and selling cars, the decal's number, the compare screen's left car.
    pub(super) fn layout_market_button(&mut self, c: &nfs_game::layout::Control) -> bool {
        // the garage's `SELLCAR` (0x50FCB0): fewer than two cars left once the listed ones
        // are taken off (0x501AC0 less 0x4F93C0) raises one-button 60; else the price
        // dialog 800. `DONTSELLCAR` (0x50FD30) takes the selected car off the market
        // (0x4F9340: ask, listed, sold, offer and its amount all cleared)
        if self.career.is_some() && matches!(c.callback.as_deref(), Some("SELLCAR" | "DONTSELLCAR")) {
            if c.callback.as_deref() == Some("DONTSELLCAR") {
                if let Some(cu) = self.career.as_mut() {
                    let sel = garage_sel(cu);
                    cu.career.withdraw_from_sale(sel);
                }
                self.bind_lists();
                return true;
            }
            // 0x50FCB5: the count is `OwnedCars.Car`'s list 0x501AC0 (`owned_list`), the
            // listings 0x4F93C0 all of them, compared signed (`sub esi, ecx / cmp esi, 2`)
            let owned = self.owned_list().len() as i64;
            let can = self.career.as_ref().is_some_and(|cu| {
                let listed = cu.career.garage.iter().filter(|o| o.asking_price.is_some()).count() as i64;
                owned - listed >= 2
            });
            if can {
                let now = self.fe.layout_preview.as_ref().map(|l| l.ticks()).unwrap_or(0);
                let text = self.fe.strings.get(800).unwrap_or_default().to_string();
                let mut d = nfs_game::dialog::Dialog::input(text, true, 8);
                d.raise(now);
                self.fe.dialog = Some((d, DialogFor::SellPrice));
            } else {
                self.fe_raise_dialog(nfs_game::dialog::DialogKind::One, 60, [702, 0], DialogFor::Notice);
            }
            return true;
        }
        // the paint shop's `CHANGEDECAL` (0x5111B0): the input dialog 251, digits only, two
        // of them (0x514240 with 1, 2), raised over the screen
        if c.callback.as_deref() == Some("CHANGEDECAL") && self.career.is_some() {
            let now = self.fe.layout_preview.as_ref().map(|l| l.ticks()).unwrap_or(0);
            let text = self.fe.strings.get(251).unwrap_or_default().to_string();
            let mut d = nfs_game::dialog::Dialog::input(text, true, 2);
            d.raise(now);
            self.fe.dialog = Some((d, DialogFor::Decal));
            return true;
        }
        // the two showcase callbacks set the accessor the next screen's left car reads
        // (0x50E6A0) and let the button's `destination` go on
        if let Some(which) = c.callback.as_deref().and_then(CompareLeft::of_callback) {
            self.fe.compare_left = which;
        }
        // `dealership.lay`'s three (`ID_DEALERCBL`, 0x50EC10): `DEALERCARDEC` / `INC` run
        // `DealerCar.Car`'s slots 0x50 / 0x54 (0x50ED20 / 0x50ED50) — one row back or on,
        // wrapping — and `BUYCAR` is **0x501CF0**: dialog 802 when the price (0x4EE220) is
        // more than the money, 61 when the garage holds 80, else a new FECar from the
        // accessor's slots +0x74…+0x88 (exterior, interior, stripes, package 0, decal −1)
        // with the price at `+0x6A4`, the money going with it
        let on_dealer = self.fe.layout_name.as_deref().is_some_and(|n| n.eq_ignore_ascii_case("dealership")) && self.career.is_some();
        if on_dealer
            && let Some(cb @ ("DEALERCARDEC" | "DEALERCARINC")) = c.callback.as_deref()
        {
            self.set_accessor("DealerCar.Car", if cb == "DEALERCARDEC" { -1 } else { 1 });
            // was a hand-picked `bind_car_logos`+`bind_indicator_bars` pair; same fix as
            // the track arrows above and `NFS5.CARSETTINGBUTTON`
            self.bind_after_accessor();
            return true;
        }
        if on_dealer && c.callback.as_deref() == Some("BUYCAR") {
            let d = self.fe.dealer;
            let pick = self.dealer_car().map(|e| e.id);
            if let (Some(id), Some(cu)) = (pick, self.career.as_mut()) {
                let trim = nfs_game::career::Trim { interior: d.interior as u8, ..Default::default() };
                match cu.career.buy_car(&cu.tables, id, d.paint as u8, trim) {
                    Ok(()) => {
                        // `buy_car` sorted the garage (0x4F0EE0); sound 0xB (0x501ED8)
                        self.fe_sound(0xB);
                        self.bind_lists();
                    }
                    Err(nfs_game::career::CareerError::NoMoney { .. }) => {
                        self.fe_raise_dialog(nfs_game::dialog::DialogKind::One, 802, [0, 0], DialogFor::Notice)
                    }
                    Err(nfs_game::career::CareerError::GarageFull) => {
                        self.fe_raise_dialog(nfs_game::dialog::DialogKind::One, 61, [0, 0], DialogFor::Notice)
                    }
                    Err(e) => tracing::info!("dealer: {e}"),
                }
            }
            return true;
        }
        // `usedcars.lay`'s `ID_BUYCARBUTTON` — `callback=BUYCAR`, which for the used-car
        // lot is 0x501F40: the money goes and the car moves across as it stands, mileage,
        // parts and all. `UsedCar.Car` lists only the generated cars (0x4F9010), so the
        // selection is an index into `Career::market`.
        if c.callback.as_deref() == Some("BUYCAR")
            && self.fe.layout_name.as_deref().map(|n| n.eq_ignore_ascii_case("usedcars")).unwrap_or(false)
        {
            let n = self.career.as_ref().map_or(0, |c| c.career.market.len());
            let idx = self.fe.usedcar_sel;
            if idx < n
                && let Some(cu) = self.career.as_mut()
            {
                match cu.career.buy_used_car(&cu.tables, idx) {
                    Ok(()) => {
                        // 0x502161 sorts the garage (in `buy_used_car`), then sound 0xB (0x502166)
                        self.fe_sound(0xB);
                        self.fe.usedcar_sel = 0;
                        self.bind_lists();
                        self.bind_indicator_bars();
                        self.bind_usedcars_panels();
                    }
                    // 0x501F86 / 0x501FD8: one-button 802 (money) or 61 (eighty cars)
                    Err(nfs_game::career::CareerError::NoMoney { .. }) => {
                        self.fe_raise_dialog(nfs_game::dialog::DialogKind::One, 802, [0, 0], DialogFor::Notice)
                    }
                    Err(nfs_game::career::CareerError::GarageFull) => {
                        self.fe_raise_dialog(nfs_game::dialog::DialogKind::One, 61, [0, 0], DialogFor::Notice)
                    }
                    Err(e) => tracing::info!("used car: {e}"),
                }
            }
            return true;
        }
        false
    }

    /// What starts a race or a replay, or asks before it.
    pub(super) fn layout_start_button(&mut self, c: &nfs_game::layout::Control, event_loop: &LoopCtl) -> bool {
        let Some(l) = self.fe.layout_preview.as_ref() else { return false };
        // The bottom bar's PLAYGAME button, or any screen that says it can start a game.
        //
        // **The gate is this port's, and it is an approximation — §4.85.** `PLAYGAME`
        // resolves through the controller's callback table to **slot 53**, 0x50CE90
        // (0x50C1F2 stores 0x50E5B0, which is `jmp [vtbl+0xD4]`), and that handler asks
        // nothing: it opens with its own re-entry latch `[this+0x278]` and goes straight
        // into the network-session checks. `canplaygame`'s getter, slot 36 at 0x4E0BF0,
        // has no direct callers at all — in the original the **bottom bar** shows and
        // hides the button per screen, so on a screen that cannot race there is no
        // button to press. This port keeps the button and declines instead, which is the
        // same outcome by a different route, and it is what stops the RACE button
        // starting a race from `credits.lay` and `createplayer.lay`. The thirteen screens
        // with a non-zero `canplaygame` are exactly the race-launching ones.
        //
        // (An earlier reading paired `PLAYGAME` with 0x50E540 and hung this on slot 47's
        // "ask then act". That registration is **`QUIT`**, and its `[this+0x270]` is the
        // exit-confirm dialog, `FEStrings` 811.)
        // `FORFEITTOURNY` (0x506130) raises 824; it has no destination, so without this
        // it fell into the start below and raced instead of forfeiting
        if c.callback.as_deref() == Some("FORFEITTOURNY") {
            self.fe_raise_dialog(nfs_game::dialog::DialogKind::Two, 824, [700, 701], DialogFor::Forfeit);
            return true;
        }
        // `KILLREPLAY` (0x50D3A0) raises the prebuilt 808 with the default ok / cancel
        // (0x50C690 passes 0, 0); `STARTREPLAY` is not ported — both used to fall into the
        // race start below
        if c.callback.as_deref() == Some("KILLREPLAY") {
            if !self.replay_names().is_empty() {
                self.fe_raise_dialog(nfs_game::dialog::DialogKind::Two, 808, [0, 0], DialogFor::KillReplay);
            }
            return true;
        }
        let can_play = l.can_play();
        if let Some(cb) = c.callback.clone()
            && (self.player_callback(&cb, event_loop) || self.cd_callback(&cb))
        {
            return true;
        }
        if c.callback.as_deref() == Some("STARTREPLAY") {
            self.start_replay(event_loop);
            return true;
        }
        // `DEFAULTCONTROLS` 0x511F50: 0x51D1D0 on the device `Controller.AllControllers`
        // is on (its slot 0x28, mapped to a device by 0x51F230) — `nfs_input::bindings`.
        // Row 0 is the keyboard (`controller_list`), so it puts the keys back.
        if c.callback.as_deref() == Some("DEFAULTCONTROLS") {
            let pad = self.controllers_row_pad(self.fe.controllers_sel);
            self.input.default_controls(pad, |n| accessors::controller_action(n).and_then(nfs_input::binding_id));
            tracing::info!(row = self.fe.controllers_sel, ?pad, "DEFAULTCONTROLS: the rows' defaults (0x51D1D0)");
            return true;
        }
        // 0x50D330 / 0x50D350 / 0x50D370 arm the `Game.GameType` override `[0x5DC1C0]`
        // with 7 / 6 / 8 and run PLAYGAME
        if let Some(t) = match c.callback.as_deref() {
            Some("TESTDRIVEUSED") => Some(7),
            Some("TESTDRIVENEW") => Some(6),
            Some("TESTDRIVECARSETUP") => Some(8),
            // `TESTDRIVE` by screen: `VictoryRoom.lay`'s 0x506C70 sets `Game.GameType` 11
            // and starts; `prerace.lay`'s 0x5060D0 sets 5 when the garage holds a car
            // (0x501AC0) and starts, putting 4 back when the start fails (0x506122). The
            // dealership's goes through its `destination` (vtable +0xE0 = 0x516950).
            Some("TESTDRIVE") => match self.fe.layout_name.as_deref() {
                Some(n) if n.eq_ignore_ascii_case("VictoryRoom") => Some(11),
                Some(n) if n.eq_ignore_ascii_case("prerace") => self.career.as_ref().filter(|c| !c.career.garage.is_empty()).map(|_| 5),
                _ => None,
            },
            _ => None,
        } {
            self.start_test_drive(t, event_loop);
            return true;
        }
        // `carsetup.lay`'s `TESTDRIVECHECK` (0x4F1A90): unless 0x502420 says no
        // (`fe_carsetup_blocked`), 0x4F14B0, then `0x4D2100("testdrivecarsetup", 1, 1)` —
        // pushed over the setup screen. 0x4F14B0 commits the sliders to the car.
        if c.callback.as_deref() == Some("TESTDRIVECHECK") {
            if !self.fe_carsetup_blocked() {
                self.carsetup_commit();
                self.fe_open("testdrivecarsetup", 1, true);
            }
            return true;
        }
        // `GOBACK` — the callback-list's slot 0xB4, the same handler `fe_bottom_click`
        // runs for the bottom bar's own `GOBACK` (`fe_back_callback`, with its per-screen
        // overrides for `ID_VICTORYSCREEN`/`ID_FDVICTORYSCREEN` (no back at all),
        // `ID_CARSETUP` (gated) and the comms screens (session torn down first)). Read
        // fresh (`dasm.py 0x4c9470 +0x70`): `NFS5.GOTOBUTTON`'s release (0x4C9470) runs
        // `data.callback` through 0x50D6D0 **whenever the callback string is non-empty**,
        // and *separately* — not an `else` — 0x4D2100(`data.destination`, offset, 1)
        // **whenever the destination string is non-empty**; each is skipped independently
        // when its own string is empty. Fourteen shipped `NFS5.GOTOBUTTON`s carry
        // `callback=GOBACK` with an **empty** `destination` — `accountlogin.lay`,
        // `bottombar.lay` (already the bar's own path), `levelvictory.lay` (paired with
        // `destination=levelbadge` — see below), `loadreplay.lay`, `missionmap.lay`,
        // `partsdesc.lay`, `protocol.lay`, `testdriveoval.lay`, `repair.lay`,
        // `teamprofile.lay`, `settings.lay`, `singleplayer.lay`, `testdrivecarsetup.lay`,
        // `testdrivesquare.lay` — and the port's click handler used to fall straight
        // through to `let Some(dest) = c.destination else { return }` and do nothing:
        // every one of these screens' own "готово"/"назад" button was a dead click
        // (USER REPORT 2026-09-30(e) — QuickRace's `settings`, `protocol`'s network mode
        // picker, and the rest of this list). This does not `return`: `levelvictory.lay`'s
        // one `GOBACK` button also carries `destination=levelbadge`, and the original runs
        // both — here the override makes `GOBACK` itself a no-op, so only the destination
        // open below actually shows anything, matching the original exactly.
        if c.callback.as_deref() == Some("GOBACK") {
            self.fe_back_callback(event_loop);
        }
        if (c.callback.as_deref() == Some("PLAYGAME") || c.destination.is_none()) && can_play {
            // the start check 0x4D5730 by `Game.GameType` (4 the selected tournament's
            // event, 9 the mission, 10 the finale) is `start_from_layout`'s own
            self.fe_start_game(event_loop);
            return true;
        }
        false
    }
}
