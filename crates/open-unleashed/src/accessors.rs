//! The front end's accessor answers — `App::accessor_value`, the match from an accessor's name
//! (`OwnedCars.Car(SHORT)`, `Audio.SfxLevel`, …) to the string a widget shows.
//!
//! Moved out of `main.rs` unchanged on 2026-09-21, byte for byte, as the first step of splitting
//! that file: it is a six-hundred-line lookup with no state of its own, and it is where front-end
//! answers are added and fixed. Every arm keeps the addresses it was written against.
use super::*;

impl App {
    /// Values for the front-end accessors an `NFS5.AccessorWatch` can name. Only the ones the port
    /// actually has state for are answered; anything else returns `None` and the watch is left
    /// blank rather than filled with something invented. The `(MODIFIER)` suffix the layouts use
    /// (`OwnedCars.Car(SHORT)`) selects a shorter form of the same value.
    ///
    /// **Nothing is upper-cased.** The CRT `toupper` 0x5A262C is called only from the four-byte
    /// tag readers at 0x47D8F4 / 0x47DF2C / 0x47E8D7 / 0x47E98D / 0x47EA2B, a character code
    /// at 0x53053F, a keyword lookup 0x531789 and the CRT itself (0x5A32D4), and `_strupr` 0x5AF440
    /// only from 0x46CE1B / 0x46CE4E (path compare) — no front-end text goes through either, so
    /// every answer is the table's bytes as stored (`RE/notes/modes.md` "Case"). The port's
    /// `to_uppercase` here was Unicode upper-casing of cp1251 bytes read as Latin-1: `я` 0xFF came
    /// out `џ`, `Я` 0xDF "SS".
    pub(crate) fn accessor_value(&self, name: &str) -> Option<String> {
        let (base, modifier) = match name.split_once('(') {
            Some((b, m)) => (b.trim(), m.trim_end_matches(')')),
            None => (name, ""),
        };
        // **`CARSETTINGS.CAR` is a forwarder, not an accessor.** `FECarSettingsCarAccessor`'s vtable
        // 0x5B4CE0 has 37 slots and **every one of them** is a thunk: 0x4B8820…0x4B88D0 each call
        // 0x4B88F0 for a delegate and `jmp`/`call` the same slot on it. 0x4B88F0 switches on
        // `Game.GameType`:
        //
        // * **4** (Evolution) → `OwnedCars.Car` (0x4B892E)
        // * **9** (Factory Driver) → `FactoryDriver.Car` (0x4B8958)
        // * anything else → **`zMergedList.Car`** (0x4B896F)
        //
        // The port used to treat it as a synonym of `OwnedCars.Car` throughout, which is right only
        // in a career. `Game.GameType` here is what the port can tell: a pending career event is the
        // Evolution race, a factory-driver mission is 9, and everything else is the single-race 0.
        let base = if base == "CARSETTINGS.CAR" { self.car_settings_delegate() } else { base };
        // one function per accessor family, by the part of the name before the dot. The arms keep
        // their first-match order inside each family, and a name no family arm takes falls
        // through to `other_accessor` — the settings tables, the car-setup and repair rows and the
        // list accessors' own caption. No name a family arm takes is one an `other_accessor` arm
        // takes ahead of it (the settings tables hold no `Tournament`/`Comms`/car/`CDPlayer` name
        // those arms answer), so the order is the single match it was split from.
        match base.split_once('.').map_or(base, |(family, _)| family) {
            "Tournament" => self.tournament_accessor(base, modifier),
            "Factory" => self.factory_accessor(base, modifier),
            "Comms" => self.comms_accessor(base, modifier),
            "Track1" | "LoopedTrack" | "Knockout" | "Record" | "Track" => self.track_accessor(base, modifier),
            "Parts" => self.parts_accessor(base, modifier),
            "OwnedCars" | "OwnedCar" | "DealerCar" | "GenericCar" | "GenericCar2" | "UsedCar" | "zMergedList"
            | "OpponentCar" | "PrizeCars" | "CARSETTINGS" => self.car_accessor(base, modifier),
            "Game" => self.game_accessor(base, modifier),
            "Controller" => self.controller_accessor(name, base, modifier),
            "CDPlayer" => self.cd_player_accessor(base, modifier),
            _ => self.other_accessor(base, modifier),
        }
    }

    /// `Tournament.*`: the tournament screen, the money line and the end-of-era lines.
    fn tournament_accessor(&self, base: &str, modifier: &str) -> Option<String> {
        let career = self.career.as_ref();
        Some(match base {
            // the tournament screen. Each field is one the `nfs5.trn` record already carries, and
            // `(LOCATION)` is what 0x506992 makes it: the accessor looks up
            // `Tournament.RemainingTracks`, calls its vtable +0x70 for an id and hands that to the
            // `FEStrings` lookup 0x4E06D0 — the name of the event the tournament is on.
            //
            // `(DIFFICULTY)` is `FEStrings[450 + n]` (0x506823 adds 0x1C2 to a two-byte field and
            // looks it up), and 450…452 are the three names `Game.Difficutly` uses. The port takes
            // `n` from the record's `+0xE6`, which is the difficulty it already parsed; the getter
            // reads `+0x78` of a run-time object instead, so the two are **MEDIUM**, not confirmed
            // to be the same field.
            // the bare accessor's caption is its own row 0 — slot 4 (0x4BC4E0) hands `[this+0x18]`,
            // which starts at 0 (0x4BC224), to the row-text slot. §4.105.
            "Tournament.RemainingTracks" if modifier.is_empty() => {
                let c = self.career.as_ref()?;
                let t = c.current()?;
                c.tables.track_name(t.events.get(c.career.next_event(t)?)?.track_id).to_string()
            }
            "Tournament.Tournament" => {
                let c = self.career.as_ref()?;
                let t = c.current()?;
                match modifier {
                    // `FEAccessorWatch::tick` 0x4BD230 does not send the bare (no-`()`) case
                    // through this modifier dispatch at all: it compares the widget's own
                    // modifier string against empty **before** calling the accessor, and takes a
                    // *different* vtable slot for each — `+0x10` ("plain text") with none,
                    // `+0x14` (this match, `FETournyAccessor::0x506600`) with one. `tournament.lay`
                    // section 14 (the gold title bar, `pos=320,175`) carries a bare
                    // `accessor=Tournament.Tournament`, so it never reaches 0x506600 in the
                    // original; the `+0x10` slot is `0x4BC4E0` (inherited from the accessor base),
                    // which hands the accessor's own row index `[this+0x18]` (0 — its ctor
                    // 0x4BC224's own initialiser, never written by a shipped layout, so always the
                    // *current* tournament, row 0) to the row-text getter, `FETournyAccessor`'s
                    // own vtable slot 12 (`0x506560`): record `[this+0x18]`, `+0x24` — `title_string_id` —
                    // through `FEStrings` (`0x4E06D0`). So the bare accessor's own answer is
                    // `title_string_id`, not `name_string_id`; only an *explicit* `(SHORT)`
                    // modifier reaches 0x506600's own string-compare chain and its `"SHORT"` arm
                    // (`+0x20` = `name_string_id`). Confirmed by disassembling 0x506600 in full:
                    // its chain is DESCRIPTION/ENTRYFEE/CARRESTRICTION/PRIZEMONEY/DIFFICULTY/
                    // RECORDTIME/TIMESCOMPLETED/LOCATION/SHORT, and the *default* arm (an empty
                    // modifier would fall into, if 0x506600 were ever reached with one) is not
                    // `title_string_id` at all — it is the fixed literal string `"This is a bug"`
                    // (0x5D79A0), a debug guard never hit by any shipped layout. Until this fix the
                    // port conflated `""` with `"SHORT"`, so `tournament.lay`'s title bar read
                    // `356` instead of `356 Турнир` — pass 10, `REFERENCE-2026-09-28.md`.
                    "" => self.fe.strings.get(t.title_string_id)?.to_string(),
                    "SHORT" => self.fe.strings.get(t.name_string_id)?.to_string(),
                    "DESCRIPTION" => self.fe.strings.get(t.description_string_id)?.to_string(),
                    "CARRESTRICTION" => self.fe.strings.get(t.restriction_string_id)?.to_string(),
                    // 0x50666D and 0x506749: both are `sprintf("%s", 0x4DBF80(value))` — the
                    // money formatter's thousands commas and **no currency sign**. Nothing in the
                    // image formats one: there is no `$%d` or `$%s` anywhere in it, and 0x4DBF80's
                    // own format strings are `FEStrings` 1700…1703, `"%d,%03d,%03d"` and their
                    // signed and quoted variants. The `$` this port printed was its own.
                    "ENTRYFEE" => with_thousands(t.entry_fee as i64),
                    "PRIZEMONEY" => with_thousands(*t.prize.first()? as i64),
                    "DIFFICULTY" => self.fe.strings.get(450 + t.difficulty_level.min(2) as u32)?.to_string(),
                    "LOCATION" => {
                        // the event `Tournament.RemainingTracks` is on — `[0x691E7C]`, the row's
                        // undone event (0x504F00); the last event once none is left
                        let done = c.career.remaining_event(t, self.fe.remaining_sel).unwrap_or(t.events.len().saturating_sub(1));
                        let ev = t.events.get(done)?;
                        c.tables.track_name(ev.track_id).to_string()
                    }
                    // the record on the track the tournament is on. 0x506895 asks
                    // `Tournament.RemainingTracks` for the current track id, 0x4FB120 finds that
                    // `nfs5.trk` record and answers `record + 0x1B0` — the **first** record-holder
                    // entry, the fastest — and 0x5068BB takes its `+0x48`, the time, into the
                    // formatter 0x4356E0.
                    "RECORDTIME" => {
                        let done = c.career.remaining_event(t, self.fe.remaining_sel).unwrap_or(t.events.len().saturating_sub(1));
                        let ev = t.events.get(done)?;
                        format_lap_time(c.tables.track(ev.track_id)?.records.first()?.time)
                    }
                    // `"%d"` of `trn+0xD3C` (0x506929), the tournament's own completion counter
                    "TIMESCOMPLETED" => c.career.tournaments.get(&t.id).map_or(0, |s| s.completions).to_string(),
                    _ => return None,
                }
            }
            // the end-of-era lines on `VictoryMessage.lay`. Both read the era's finale tournament
            // record: `ENDERAHEADER` is `FEStrings[[rec+0x24]]` (0x506389) and `ENDERADESCRIP`
            // `FEStrings[[rec+0x28]]` (0x5063DE), and +0x24 and +0x28 are the port's
            // `title_string_id` and `description_string_id`. The record is what
            // `0x504990(0x504800())` returns (`Career::completed_era`, `finale_record`): the
            // finale of the highest **completed** era, not the one the player is now in.
            // *(Until 2026-09-27 the port took the current era's, so after the Classic era's
            // last race `VictoryMessage` offered the Golden era's "935 Trophy".)*
            // the price of the car the dealer screen is on: 0x5062FC takes `DealerCar.Car`, asks it
            // for the record (vtable +0x90), runs it through the age curve 0x4EE220 — which is the
            // port's own `dealer_price` — and prints the result with 0x4DBF80's thousands commas.
            // `0x506250`'s first arm: `"CASH"` is `0x4DBF80(0x5012D0())` — the player's money
            // through the thousands formatter. `NFS5.ACCOUNTTHING` is its only consumer (§4.128).
            "Tournament.Data" if modifier == "CASH" => with_thousands(career?.career.money),
            "Tournament.Data" if modifier == "DEALERCARPRICE" => {
                let c = self.career.as_ref()?;
                let car = self.logo_car(Some("DealerCar.Car"), None)?;
                with_thousands(car.dealer_price(c.career.year) as i64)
            }
            "Tournament.Data" if matches!(modifier, "ENDERAHEADER" | "ENDERADESCRIP") => {
                let c = self.career.as_ref()?;
                let t = c.tables.finale_record(c.career.completed_era(&c.tables))?;
                let id = if modifier == "ENDERAHEADER" { t.title_string_id } else { t.description_string_id };
                self.fe.strings.get(id)?.to_string()
            }
            _ => return self.other_accessor(base, modifier),
        })
    }

    /// The name of the profile that is up, 0x501270 (`[0x691DC8]`). `player_name` is the race's: it follows the profile only at a race start.
    pub(crate) fn profile_name(&self) -> &str {
        self.career.as_ref().map_or(self.player_name.as_str(), |c| c.profile.name.as_str())
    }

    /// `Factory.*`: the factory-drive mission and the team profiles.
    fn factory_accessor(&self, base: &str, modifier: &str) -> Option<String> {
        Some(match base {
            // the factory-drive mission's texts (`missionbrief.lay`, `missionmap.lay`, `levelvictory.lay`)
            "Factory.Data" if matches!(modifier, "NARRNAME" | "MISSONDESC" | "TRACKNAME" | "ENDOFLEVEL") => {
                let c = self.career.as_ref()?;
                factory_text(&self.fe.strings, &c.tables, &c.career, self.profile_name(), modifier)?
            }
            // one of the factory team's profiles (`teamprofile.lay`). Each getter ends in the same
            // `FEStrings` lookup with the profile index scaled by four: `profilename` is
            // `0xDAD + 4n` (0x519F1F), `profiletitle` `0xDAE + 4n` (0x519FBD), `profileage`
            // `0xDAF + 4n` (0x519F6E) and `profiledesc` the next — 3501 "Dieter", 3502 "Porsche
            // Executive", 3503 "45", 3504 his description, then the same four for Billy.
            // CONFIRMED, and `FEStrings.csv` carries exactly 28 of them: seven profiles.
            "Factory.Data" => {
                let base = match modifier {
                    "profilename" => 3501,
                    "profiletitle" => 3502,
                    "profileage" => 3503,
                    "profiledesc" => 3504,
                    _ => return None,
                };
                self.fe.strings.get(base + 4 * self.fe.factory_profile as u32)?.to_string()
            }
            _ => return self.other_accessor(base, modifier),
        })
    }

    /// `Comms.*`: the network screens.
    fn comms_accessor(&self, base: &str, modifier: &str) -> Option<String> {
        let menu = self.fe.menu.as_ref();
        Some(match base {
            // the network screens (`netplay::Lobby`): the names come out of the layouts themselves
            "Comms.IP" => self.net.lobby.as_ref()?.ip.clone(),
            // **`FECommInfoAccessor`'s modified text 0x50BDD0** (vtable 0x5B9604 slot 5; its plain
            // text, slot 4 0x50BDC0, is `""`). Every arm but the two names is a `FEStrings` id
            // through 0x4E06D0, indexed by the front end's option globals (`modes.md` registry):
            //
            // * `TRACKNAME` (0x5D7400): `FEStrings[TRACKLOCALEID0 + 0x28]` (0x50BE2B) — the track
            //   record's `+4` name id (0x4FBFBC compares against it) plus 0x28, the short name
            //   `Track1.Track(SHORT)` answers too
            // * `TRACKDIRECTION`: `0x5B963C[TRACKDIRECTION0]` = 410…413 (`DIRECTION_OPTIONS`)
            // * `TRACKTRAFFIC` (0x5D73D4): `0x5B9628[TRACKTRAFFIC0]` = 403…400 (`TRAFFIC_OPTIONS`)
            // * `TRACKLAPS`: when `0x4FBF70(3, 0)` finds the track a circuit (`trk+0x6E == 1`),
            //   `0x5B9650[TRACKLAPS0]` = 420…427 ("1".."8", the laps list's index = laps − 1);
            //   else **299** `IDS_NA` (0x50BEDF)
            // * `POSITIONALUPDATES`: `0x5B9674[COMMSPOSITIONAL]` = 281 / 282 (`POSITIONAL_OPTIONS`)
            // * anything else: the literal **"NOT FOUND"** (0x5D73BC, 0x50C031)
            //
            // *(Until 2026-09-27 the port drew English "ON"/"OFF", "FORWARD"/"REVERSE", the track's
            // file name and the bare lap count here.)* The host's race reaches a joiner as `0xBC`
            // option records (`network.md` §11.6): 0x4B4B80 writes them into those globals only —
            // never into the `Track1.*` / `Comms.Positional` accessors —, so on a machine that does
            // not host the fields read the records heard (`NetPlay::options`), and the accessors
            // (the menu) keep the machine's own selections (`lobby.md` §14, LOBBY-RACE-LEFT (2)).
            // **APPROXIMATION** (only before the host's first record has come, which the admission's
            // replay 0x48A390 sends at once): the globals hold what this machine's last launch dumped
            // there; the port reads its own menu.
            "Comms.Data" => {
                // once a session is open the lobby screens read from it, not from the browser
                let session = self.net.session.as_ref();
                // an option global as a machine that does not host has heard it (0x48F998 → 0x4B4B80)
                use nfs_net::options::id as opt;
                let heard = |id: u32| session.filter(|n| !n.has_authority()).and_then(|n| n.options.get(&id).copied());
                let id = match modifier {
                    "GAMENAME" => {
                        return Some(match session {
                            Some(n) => n.game_name(),
                            None => self.net.lobby.as_ref()?.game_name(),
                        });
                    }
                    // the room's string `[0x628C74]+0x50` (0x50BF09): this machine's address as
                    // 0x583899…0x5838C6 builds it (`nfs_net::socket::my_ip_string`)
                    "MYIPADDRESS" => {
                        return Some(match session {
                            Some(n) => n.my_address(),
                            None => self.net.lobby.as_ref()?.my_address(),
                        });
                    }
                    // the `0xBE` broadcast of §5.2: 0x50BFFA reads COMMSPOSITIONAL `[0x657408]` (id 0x14) — the global the heard
                    // records (0x4B4B80) and the launch (0x4B4DA0) write, not the `Comms.Positional` accessor: after a host
                    // migration a player keeps showing the mode it last heard until the new host changes its row (0x4BC240) or
                    // launches
                    "POSITIONALUPDATES" => {
                        let on = match (heard(opt::COMMSPOSITIONAL), session) {
                            (Some(v), _) => v != 0,
                            (None, Some(n)) => n.positional,
                            // TEST GLUE: no session (a `--layout joingame` still) — the screen needs one; the accessor
                            (None, None) => {
                                self.net.lobby.as_ref()?;
                                self.net.comms_positional
                            }
                        };
                        POSITIONAL_OPTIONS[usize::from(on)]
                    }
                    "TRACKNAME" => self.net_track_record(heard(opt::TRACKLOCALEID0))?.name_string_id + 0x28,
                    "TRACKDIRECTION" => {
                        let row = match heard(opt::TRACKDIRECTION0) {
                            Some(v) => v as usize & 3,
                            None => menu.map(|m| usize::from(m.backwards) + 2 * usize::from(m.mirror))?,
                        };
                        DIRECTION_OPTIONS[row]
                    }
                    "TRACKTRAFFIC" => TRAFFIC_OPTIONS[heard(opt::TRACKTRAFFIC0).map_or_else(|| menu.map(|m| m.traffic), Some)?.min(3) as usize],
                    "TRACKLAPS" => {
                        // 0x4FBF70(3, 0): the track record (see `net_track_record`), `trk+0x6E == 1` a circuit
                        let t = self.net_track_record(heard(opt::TRACKLOCALEID0))?;
                        if t.circuit {
                            420 + heard(opt::TRACKLAPS0).map_or_else(|| menu.map(|m| m.laps.clamp(1, LAPS_MAX) - 1), Some)?.min(LAPS_MAX - 1)
                        } else {
                            299
                        }
                    }
                    _ => return Some("NOT FOUND".to_string()),
                };
                self.fe.strings.text(id)
            }
            // **not** off/on. 0x50BB03 registers it with 0x4BB680 and the option list 0x5B9674,
            // which is `0x119, 0x11A, 0` — `FEStrings` **281 "input exchange"** and **282
            // "positional"** — and 0x50BB1C then calls the setter (slot 11) with **1**, so the
            // screen opens on "positional". §4.106.
            "Comms.Positional" => {
                // the accessor's own row (slot 10 0x4BC4B0, `[this+0x18]`): this machine's menu, never the room's mode
                // (COMMSPOSITIONAL, which `Comms.Data(POSITIONALUPDATES)` shows) — `Network::comms_positional`
                let on = self.net.comms_positional;
                self.fe.strings.get(POSITIONAL_OPTIONS[usize::from(on)]).unwrap_or_default().to_string()
            }
            // this port has no modem, so the modem screen's fields are blank, which is what a
            // machine without one shows
            "Comms.PhoneNumber" => String::new(),
            // chat is carried by a message the port has not traced, so the box stays empty
            "Comms.ChatInput" => String::new(),
            _ => return self.other_accessor(base, modifier),
        })
    }

    /// The track accessors — `Track1.*`, `LoopedTrack.Track`, `Knockout.*`, `Record.Track`,
    /// `Track.Track` — and the knockout table.
    fn track_accessor(&self, base: &str, modifier: &str) -> Option<String> {
        let menu = self.fe.menu.as_ref();
        Some(match base {
            "Track1.Track" | "LoopedTrack.Track" | "Knockout.Track" | "Record.Track"
            | "Track.Track" => {
                // each accessor's own selection in its own list: `LoopedTrack.Track` over
                // `[0x691D08]`, `Knockout.Track` the selected row's `Track<n>.Track` (0x4B8580),
                // `Record.Track` the looped one in Quick Knockout, the `Track<n>.Track`
                // `Knockout.TrackNumber` links to in a knockout and `Track1.Track` otherwise
                // (0x4FB580, `App::record_track`); a selection past the end reads row 0 (0x4FA690)
                let t = menu
                    .map(|m| match base {
                        "LoopedTrack.Track" => m.looped_track().to_string(),
                        "Record.Track" => self.record_track().unwrap_or_default(),
                        "Knockout.Track" => m.ko_track(m.ko_sel).to_string(),
                        _ => m.track().to_string(),
                    })
                    .unwrap_or_else(|| self.track.name.clone());
                // the list holds the `nfs5.trk` records themselves, so every field is the record's
                let rec = self.fe.track_tables.tracks.iter().find(|r| r.file.eq_ignore_ascii_case(&t));
                match modifier {
                    // the track's own best time, which is what the port's records table holds
                    "RECORDTIME" => {
                        format_ticks(self.records.track(&t)?.entries.first()?.time as u64)
                    }
                    // 0x4FA750: `DIFFICULTY` is the record's `+0x78` word (signed, 0x4FA7C1) as
                    // `FEStrings[0x1C2 + it]` — 450…452, the three names `Game.Difficutly` uses —
                    // and `SHORT` the name id plus 0x28 (0x4FA845) — the 340 block, mixed case
                    "DIFFICULTY" => self.fe.strings.get((0x1C2 + rec?.difficulty as i16 as i32) as u32)?.to_string(),
                    "SHORT" => self.fe.strings.get(rec?.name_string_id + 0x28)?.to_string(),
                    // the row text 0x4FA560: `FEStrings[trk+4]`, the full name, as the table has
                    // it (`App::track_full_name`; until 2026-09-26 both were upper-cased)
                    _ => self.track_full_name(&t),
                }
            }
            // one cell of `locationsetup.lay`'s table. The modifier is `<row>TRACK<FIELD>`:
            // 0x4BA838 takes the leading digit as the row (the same shape the car-compare bars
            // use), 0x4BA786 reads `Game.NumKOOpponents` for how many rows there are, and
            // 0x4BA7CF answers the empty string for a row at or past that count. `TRACKNUMBER` is
            // the row plus one (0x4BA800 formats `ebp + 1` with `"%d"`).
            "Knockout.TrackNumber" => {
                let m = menu?;
                let (row, field) = match modifier.as_bytes().first() {
                    Some(c) if c.is_ascii_digit() => (usize::from(c - b'0'), &modifier[1..]),
                    _ => (m.ko_sel, modifier),
                };
                if row >= m.ko_opponents as usize {
                    return None;
                }
                // row 0 is `Track1` (`FeCatalogues::ko_row`)
                let slot = m.ko_row(row);
                let name = m.ko_track(row).to_string();
                let rec = self.fe.track_tables.tracks.iter().find(|r| r.file.eq_ignore_ascii_case(&name));
                match field {
                    "TRACKNUMBER" => (row + 1).to_string(),
                    // 0x4BA881: the row accessor's slot 0x6C on its selection, 0x4FA5E0 —
                    // `FEStrings[trk+4 + 0x3C]`, the short capitalised name
                    "TRACKNAME" => self.fe.strings.get(rec?.name_string_id + 0x3C)?.to_string(),
                    // **0x4BAA86 gates this on the row's own track being a circuit** —
                    // `push 2; push ebp(row); call 0x4FBF70` (`Mode_isCircuit(2, row)`), and on
                    // `al == 0` it takes the same empty-string arm every other field takes past
                    // the opponent count (`je 0x4baa65`), *before* it ever reads the row's
                    // `Track<n>.Laps`. So a point-to-point round's cell answers nothing — the
                    // widget draws no 4th number — exactly the test `ID_LAPSSELECTOR`'s own
                    // disable gate uses (`App::bind_laps_selector`), just keyed on this row
                    // instead of `Knockout.TrackNumber`'s current selection. *(Until 2026-09-29
                    // this printed the laps count unconditionally, drawing a stray number on
                    // every row of a point-to-point knockout — `КОТ Д'АЗУР ВПР ПУСТО 2`.)*
                    "TRACKLAPS" if self.records.track(&name).is_some_and(|t| t.circuit) => slot.laps.to_string(),
                    "TRACKLAPS" => return None,
                    // **the short, capitalised forms.** 0x4BAA3B adds **0x23** to the traffic
                    // accessor's own string id and 0x4BAA03 adds **0x14** to the direction's —
                    // `FEStrings` 435…438 (`HEAVY`, `MED`, `LIGHT`, `NONE`) and 430…433 (`FWD`,
                    // `BKW`, …), the `…SHORT` rows of the sheet, not the sentence forms the
                    // combo boxes show. §4.136.
                    "TRACKTRAFFIC" => self.fe.strings.get(TRAFFIC_OPTIONS[(slot.traffic as usize).min(3)] + 0x23)?.to_string(),
                    "TRACKDIRECTION" => self.fe.strings.get(DIRECTION_OPTIONS[usize::from(slot.backwards)] + 0x14)?.to_string(),
                    // the same two the track accessor answers, for the row's own track: the
                    // record's `+0x78` as `FEStrings[0x1C2 + it]` (0x4BA8F5) and its best time
                    // (0x4BA913)
                    "DIFFICULTY" | "RECORDTIME" => {
                        if field == "RECORDTIME" {
                            format_ticks(self.records.track(&name)?.entries.first()?.time as u64)
                        } else {
                            self.fe.strings.get((0x1C2 + rec?.difficulty as i16 as i32) as u32)?.to_string()
                        }
                    }
                    _ => return None,
                }
            }
            "Track1.Laps" | "Knockout.Laps" => match menu {
                Some(m) if base == "Knockout.Laps" => m.ko.get(m.ko_sel).map_or(m.laps, |k| k.laps).to_string(),
                Some(m) => m.laps.to_string(),
                None => self.num_laps.to_string(),
            },
            // the screen's own option list, not a bare number: `FEStrings` 403, 402, 401, 400.
            // (`Knockout.Traffic` belongs on this arm too — its body has always tested for it and
            // the pattern has always left it out, so `locationsetup.lay`'s combo read blank. The
            // sweep's caption axis is what showed it; the blank count never could, because the
            // combo draws its own box. §4.93.)
            "Track1.Traffic" | "Knockout.Traffic" => {
                let t = match menu {
                    Some(m) if base == "Knockout.Traffic" => m.ko.get(m.ko_sel).map_or(m.traffic, |k| k.traffic),
                    Some(m) => m.traffic,
                    None => 0,
                };
                self.fe.strings.get(TRAFFIC_OPTIONS[(t as usize).min(3)])?.to_string()
            }
            "Track1.Direction" | "Knockout.Direction" => {
                let b = match menu {
                    Some(m) if base == "Knockout.Direction" => m.ko.get(m.ko_sel).map_or(m.backwards, |k| k.backwards),
                    Some(m) => m.backwards,
                    None => self.backwards,
                };
                self.fe.strings.get(DIRECTION_OPTIONS[usize::from(b)])?.to_string()
            }
            _ => return self.other_accessor(base, modifier),
        })
    }

    /// `Parts.*`: the parts shop and the repair basket.
    fn parts_accessor(&self, base: &str, modifier: &str) -> Option<String> {
        let career = self.career.as_ref();
        Some(match base {
            // The two baskets' totals. `parts.lay` §19 watches `Parts.ShoppingList(TOTAL)` and
            // `advancedrepair.lay` §24 `Parts.RepairShoppingList(TOTAL)`, and both accessors
            // answer the same way: 0x516480 and 0x517500 compare the modifier against the literal
            // **`TOTAL`** (0x5DCE04) and, on a match, print `this->slot6(modifier)` with
            // **`"%d"`** (0x5CD1B0) — a bare number, no currency sign and no thousands commas.
            // Slot 6 is the sum over the basket: 0x516500 for the shop (resale in, aged price
            // out, so a basket of buys prints **negative**) and 0x517580 for the repair screen
            // (each entry's replace cost 0x518900 or fix cost 0x518880 by its `[+4]` byte). An
            // **empty** basket prints **`0`**, not nothing. Any other modifier answers null, which
            // is `CANTFINDSTRING` in the original (§4.10) and nothing here.
            //
            // *(Corrected 2026-09-25: the repair total was taken from the `QUICKFIX.*` ticks —
            // `repair.lay`'s sum 0x50F110 — which `advancedrepair.lay` has nothing to do with; and
            // 0x518900 is the replace cost, 0x518880 the fix cost, not a price.)* §4.160.
            "Parts.ShoppingList" if modifier == "TOTAL" => {
                let c = career?;
                format!("{}", c.career.shop_total(&c.tables, &self.fe.shop.basket))
            }
            "Parts.RepairShoppingList" if modifier == "TOTAL" => {
                let c = career?;
                let idx = garage_sel(c);
                format!("{}", c.career.repair_total(&c.tables, idx, &self.fe.shop.repair))
            }
            // A `Parts.*` accessor with **no** modifier: `FEAccessorWatch::tick` asks vtable +0x10
            // (§4.10), which is the base's 0x4BC4E0 — `this->slot12([this+0x18])`, the text of the
            // accessor's **current row**. The row is 0 out of the constructor and a click on a
            // list row moves it (`self.fe.parts_sel` / `shop.install_sel`); `partsdesc.lay` and
            // `carsetupdesc.lay` are sub-panels of `parts.lay` / `carsetup.lay`, so they read the
            // same accessor and see the clicked row.
            //
            // `Parts.AllParts` slot 12 is 0x515CC0: 0x5152E0 decodes the row; kind 1 (a shop part)
            // and kind 2 (a spare, 0x518B80) answer `"%s %s"` of `record+8` (family) and
            // `0x4E06D0(record+4)` (the localised name) (0x515D2E...0x515D42); a section header
            // (kind 0, the constructor's row) falls to the 2550 text with the car (0x5157A1).
            // For `Parts.InstallList` slot 12 is 0x516B50: the same `"%s %s"` of the vector's
            // record at the current row (0x516B69...0x516B84) - the list 0x5166E0 builds, in
            // 0x49C350's order (`Career::install_list`).
            "Parts.AllParts" if modifier.is_empty() => {
                let c = self.career.as_ref()?;
                if let Some((title, _)) = parts_shop::PartsShop::all_parts_text(c, &self.fe.strings, self.fe.parts_open, self.fe.parts_sel) {
                    return Some(title);
                }
                let (car, _) = self.garage_car()?;
                self.fe.strings.get(2550)?.replacen("%s", &car.display_name.to_string(), 1)
            }
            "Parts.InstallList" if modifier.is_empty() => {
                self.fe.shop.install_text(self.career.as_ref()?, &self.fe.strings)?.0
            }
            // A `Parts.*` accessor **with** a modifier goes to vtable +0x14, and these two classes
            // override it with a function that never looks at the modifier at all: 0x515D60 and
            // 0x516BA0 both take the accessor's current row (slot 0x28) and answer
            // `FEStrings[part->nameStringId + 0x1F4]` - the part's **description**, 500 ids above
            // its name; `DESC` could have been any word.
            //
            // `Parts.AllParts(DESC)` on a part row (kind 1 / 2, 0x515DA2 / 0x515DB9) is that
            // string. While a section header (kind 0) is current 0x5152E0's header arms leave the
            // fourth and fifth out-parameters untouched (0x5152EE, 0x515346), so 0x515DCA reads an
            // uninitialised stack slot; the original's answer there is undefined, this port draws
            // nothing.
            "Parts.AllParts" => {
                parts_shop::PartsShop::all_parts_text(self.career.as_ref()?, &self.fe.strings, self.fe.parts_open, self.fe.parts_sel)?.1?
            }
            "Parts.InstallList" => {
                self.fe.shop.install_text(self.career.as_ref()?, &self.fe.strings)?.1?
            }
            _ => return self.other_accessor(base, modifier),
        })
    }

    /// The car accessors — the garage, dealer, catalogue, used-car, merged, opponent and prize
    /// lists, and the colour rows.
    fn car_accessor(&self, base: &str, modifier: &str) -> Option<String> {
        let menu = self.fe.menu.as_ref();
        let career = self.career.as_ref();
        Some(match base {
            // **`UsedCar.Car` on an empty lot is not an empty answer.** `FEOwnedCarAccessor`'s
            // modified text, slot 5 **0x4F6150**, takes the current car only when the index is inside the list
            // (0x4F6177 `cmp; jae`) and otherwise keeps a null car in `ebp`. Its first arm is
            // `ASKINGPRICE` (0x5DAE60): a null car there answers the shared empty string 0x5E8E50
            // (0x4F61BF…0x4F61C6). **Every other modifier** meets 0x4F61FC first, and a null car
            // answers `FEStrings[0x264]` = 612, `ID_NA`, **"n/a"** (0x4F6200). The plain text — a
            // bare watch, and a combo's caption — is the base's 0x4BC4E0, slot 12 of the current
            // row, which is **0x4F5C30**: an empty vector (0x4F5C3D `test eax, 0xFFFFFFFC`) answers
            // `FEStrings[[this+0x28]]` (0x4F5C48), and `+0x28` is the constructor's second
            // argument (0x4F5A90) — **0x33** for `UsedCar.Car` (0x4F2224), FEStrings 51, "no cars
            // for sale". The port routes `(SHORT)` — a combo's caption, the only widget on that
            // form — through the same slot-12 arm.
            "UsedCar.Car" if career.is_some() && self.used_car().is_none() => match modifier {
                "" | "SHORT" => self.fe.strings.get(51)?.to_string(),
                "ASKINGPRICE" => String::new(),
                _ => self.fe.strings.get(612)?.to_string(),
            },
            // **`OwnedCars.Car` on an empty garage** — the same class, the same slots:
            // slot 12 0x4F5C30 answers `FEStrings[[this+0x28]]` with the ctor's second argument
            // **0x32** (0x4F1EC0) = 50 "no cars owned"; slot 5 0x4F6150 answers `""` for
            // `ASKINGPRICE` (0x4F61C6) and `FEStrings[612]` "n/a" for every other modifier
            // (0x4F6200), `PURCHASEPRICE` and `CURRENTVALUE` among them. (The original's garage
            // sheet of a profile without a car: caption `нет своих машин`, price rows `н/д`.)
            "OwnedCars.Car" if career.is_some_and(|c| c.career.garage.is_empty()) => match modifier {
                "" | "SHORT" => self.fe.strings.get(50)?.to_string(),
                "ASKINGPRICE" => String::new(),
                _ => self.fe.strings.get(612)?.to_string(),
            },
            // `"%s %s"` of the car's era and its class, as `FEStrings[era − 10]` and
            // `FEStrings[class + 13]` (0x4F0AAE…0x4F0AD4): 521 − 10 is "Classic" and 501 + 13 is
            // "3", so a `'50 356` reads "Classic 3".
            b if modifier == "CLASSLISTING" && matches!(b, "OwnedCars.Car" | "DealerCar.Car" | "GenericCar.Car" | "UsedCar.Car" | "zMergedList.Car") => {
                let car = self.logo_car(Some(base), None)?;
                let era = self.fe.strings.get(car.era_string_id.checked_sub(10)?)?;
                let class = self.fe.strings.get(car.class_string_id + 13)?;
                format!("{era} {class}")
            }
            // a car's short form is its family, the same one `zMergedList.Car(SHORT)` gives: the
            // accessor's `SHORT` hands the index to a virtual of its own (0x4BC54D) rather than
            // falling through to the display name.
            b if modifier == "SHORT" && matches!(b, "OwnedCars.Car" | "DealerCar.Car" | "GenericCar.Car") => {
                self.logo_car(Some(base), None)?.family.to_string()
            }
            // the dealer's and the car-select list's own car by its full name — the same car their
            // `SHORT` and `CLASSLISTING` forms above resolve. (Until 2026-09-25 these fell into the
            // garage arm below, so `dealership.lay`'s name line showed the player's own car.)
            "DealerCar.Car" | "GenericCar.Car" => self.logo_car(Some(base), None)?.display_name.to_string(),
            "OwnedCars.Car" => {
                // the garage screens ask the same accessor for the car's money and damage figures
                let c = career?;
                let idx = garage_sel(c);
                match c.career.garage.get(idx).and_then(|o| self.car_field(c, o, modifier)) {
                    Some(v) => v,
                    None => c
                        .career
                        .garage
                        .get(idx)
                        .and_then(|o| o.record(&c.tables))
                        .map(|e| e.display_name.to_string())
                        .unwrap_or_else(|| self.specs.name.to_string()),
                }
            }
            // the car the front end has selected, and (quick race puts the field in every car) the
            // opponents' car, which this port takes from the same list.
            //
            // **Only the name** for the plain and `SHORT` forms; everything else is a field of the
            // *market* record, which is an `OwnedCar` with its own mileage, parts and asking price
            // (`RE/notes/career.md` §10.5). The port generates that market now — `Career::market`,
            // filled by `refresh_market` from 0x4F80C0 — so `UsedCar.Car(MILEAGE)`,
            // `(ASKINGPRICE)`, `(…DAMAGE)` and `(…DAMAGECOST)` all come from the selected market
            // car, the one `usedcar_sel` names.
            "UsedCar.Car" if !matches!(modifier, "" | "SHORT") => {
                let c = career?;
                self.car_field(c, self.used_car()?, modifier)?
            }
            "UsedCar.Car" => {
                let c = career?;
                let e = self.used_car()?.record(&c.tables)?;
                if modifier == "SHORT" { e.family.to_string() } else { e.display_name.to_string() }
            }
            // the same five strings the drop-down lists — `SHORT` is the same jump table
            // (0x4F57A0), so both forms answer alike
            "OpponentCar.Car" => {
                let m = menu?;
                let c = nfs_game::opponents::OpponentChoice::from_index(m.opp_car as u32);
                self.fe.strings.get(c.string_id())?.to_string()
            }
            "PrizeCars.Car" if let Some(car) = self.prize_car() => {
                if modifier == "SHORT" { car.family.to_string() } else { car.display_name.to_string() }
            }
            // the merged index in list A (0x4F4DF0 true): the slot-12 text of the garage car, the
            // same record `OwnedCars.Car` answers (`logo_car`'s garage arm)
            "zMergedList.Car" if menu.is_some_and(|m| m.car_garage) && matches!(modifier, "" | "SHORT") => {
                let car = self.logo_car(Some("zMergedList.Car"), None)?;
                if modifier == "SHORT" { car.family.to_string() } else { car.display_name.to_string() }
            }
            "zMergedList.Car" | "PrizeCars.Car" => match menu {
                _ if !matches!(modifier, "" | "SHORT") => return None,
                // `(SHORT)` asks for the short form, which for a car is its family name
                Some(m) if modifier == "SHORT" => m.car()?.family.to_string(),
                Some(m) => m.car()?.display_name.to_string(),
                None => self.specs.name.to_string(),
            },
            // All seven colour combos count the same way — their row's number from 1, which is what
            // `combo_rows` enumerates (§4.91) — and each reads **its own** row: the garage car keeps
            // four (`FECar+0x674…+0x680`, exterior, interior and the two stripes — the port's
            // `paint_set` and `trim`, which the paint shop's setters 0x4F6F90…0x4F7020 step), the
            // dealership its chosen paint and interior (`[this+0x30]` / `[this+0x34]`, 0x501DB4).
            // *(Until 2026-09-26 this read the quick race's paint for all seven, "one colour per
            // owned car" — an approximation left over from before the port kept the trims.)*
            "OwnedCar.ExtColour" | "OwnedCar.IntColour" | "OwnedCar.S1Colour" | "OwnedCar.S2Colour"
            | "GenericCar.Colour" | "DealerCar.Colour" | "DealerCar.IntColour" => {
                let at = self.combo_rows(base).and_then(|(_, at)| at).unwrap_or_else(|| menu.map_or(0, |m| m.paint_idx));
                format!("{}", at + 1)
            }
            // the compare screen's right-hand car, the one `GenericCar2.Car` steps with `car2_idx`
            // over its own list `cars2` — `[0x6919F4]`, separate from `GenericCar.Car`'s `cars`
            // (`FeCatalogues::cars2`'s field doc)
            "GenericCar2.Car" => match menu {
                _ if !matches!(modifier, "" | "SHORT") => return None,
                Some(m) if modifier == "SHORT" => m.cars2.get(m.car2_idx)?.family.to_string(),
                Some(m) => m.cars2.get(m.car2_idx)?.display_name.to_string(),
                None => return None,
            },
            _ => return self.other_accessor(base, modifier),
        })
    }

    /// `Game.*`: the race options.
    fn game_accessor(&self, base: &str, modifier: &str) -> Option<String> {
        let menu = self.fe.menu.as_ref();
        Some(match base {
            "Game.Damage" => {
                let id = BOOL_OPTIONS[usize::from(menu?.damage)];
                self.fe.strings.get(id).unwrap_or_default().to_string()
            }
            // PORT-DEVIATION D72: the Quick Race police row, `Game.Damage`'s own two row texts
            "Game.Police" => {
                let id = BOOL_OPTIONS[usize::from(menu?.police)];
                self.fe.strings.get(id).unwrap_or_default().to_string()
            }
            "Game.NumOpponents" => menu?.opponents.to_string(),
            "Game.NumKOOpponents" => menu?.ko_opponents.to_string(),
            "Game.Difficutly" => {
                // the current row's text: `FEStrings[0x5D9F08[i]]` (`DIFFICULTY_OPTIONS`)
                self.fe.strings.get(DIFFICULTY_OPTIONS[(menu?.difficulty as usize).min(2)])?.to_string()
            }
            // an integer accessor, not a caption: 0x4E55B0 registers it with 0x4BA310 (range 0…0xC,
            // vtable 0x5B502C), whose text (slot 4 0x4BC4E0 → slot 12 0x4BA440) is
            // `sprintf("%d", min + index)` (0x5CD1B0, 0x4BA461) — "0" for a quick race. No layout
            // draws it. *(Until 2026-09-27: the port's own "QUICK RACE".)*
            "Game.GameType" => self.fe.game_type.to_string(),
            _ => return self.other_accessor(base, modifier),
        })
    }

    /// `Controller.*`: the device lists and the key-binding rows.
    fn controller_accessor(&self, name: &str, base: &str, modifier: &str) -> Option<String> {
        Some(match base {
            "Controller.AllControllers" | "Controller.AllPads" => {
                let pads_only = name == "Controller.AllPads";
                let v = self.controller_list(pads_only);
                let sel = if pads_only { self.fe.pads_sel } else { self.fe.controllers_sel };
                v.get(sel.min(v.len().saturating_sub(1))).map(|n| n.to_string()).unwrap_or_default()
            }
            // the key-binding rows of `GameCtrl.lay` / `fluffctrl.lay`: `"keyboard %s"` over
            // 0x51C050's name for the row's key (`nfs_game::keyname`), and nothing for a binding of
            // kind 0 — what a row shows after 0x51DCC0 took its control for another (0x51C997).
            // The binding is the row's own, 0x51D1D0's default over `fe.txt`'s, rebindable on the
            // screen (`nfs_input::bindings`); all nineteen rows have one (`controller_action`).
            // `(ARC)` is this port's plumbing, not a layout modifier: the
            // row's draw asks it for the arc 0x51C050 picked, which the original's draw reads
            // straight off the binding.
            b if b.starts_with("Controller.") => {
                let action = controller_action(b)?;
                let (text, arc) = match nfs_input::binding_id(action).and_then(|i| self.input.bindings.get(i)) {
                    Some(b) if b.kind == 3 => nfs_game::keyname::keyboard_row(b.key, &self.fe.strings),
                    Some(b) => {
                        // PORT-DEVIATION D44: a connected standard pad's controls by its labels
                        let standard = self.input.pads.get(b.device as usize).is_some_and(|r| r.standard);
                        nfs_game::keyname::pad_row(b.kind, b.device, b.index, b.dir, b.pov, standard, &self.fe.strings)
                    }
                    None => nfs_game::keyname::keyboard_row(nfs_input::key_code_for(action)?, &self.fe.strings),
                };
                match modifier {
                    "ARC" => arc?.to_string(),
                    _ => text,
                }
            }
            _ => return self.other_accessor(base, modifier),
        })
    }

    /// `CDPlayer.*`: the CD player's status, timing and title lines.
    fn cd_player_accessor(&self, base: &str, modifier: &str) -> Option<String> {
        Some(match base {
            // `FECDPlayerAccessor`'s `STATUS` is one of two strings: `FEStrings[0x2857]`
            // "playing..." while something is playing and `[0x2858]` "stopped." otherwise
            // (0x4BF0BA, 0x4BF0CE). The front end plays nothing, so it is the second.
            "CDPlayer.Title" if modifier == "STATUS" => {
                let playing = self.snd.music.as_ref().is_some_and(|m| m.now_playing().is_some());
                self.fe.strings.get(if playing { 10327 } else { 10328 })?.to_string()
            }
            // The timing lines, all ending in `FEStrings[0x2859]` `"%02d:%02d"` over a millisecond
            // count divided by 1000, then `/60` and `%60` (0x4BED1F, 0x4BEF6E, 0x4BF03B).
            //
            // * `SelectedList(TOTALPLAY)` sums `track + 0x20` over the whole playlist (0x4BED16);
            // * `Title(TRACKPLAY)` (0x4BF005) is the **shown title's** song-table `+0x20` - the record
            //   at the accessor's index, not the playlist's first song;
            // * `Title(SONGTIMEREMAIN)` (0x4BEF06): nothing playing (`[0x4AD6F0()+4] == 0`, no song
            //   chosen) -> 00:00, else `[+8]` = `MusicGlobals+0xA0`, the REMAINING ms of the playing
            //   stream; with `CDPlayer.View` set (0x4BEF62 `test eax, eax`) the record's `+0x20` minus it.
            "CDPlayer.SelectedList" | "CDPlayer.Title"
                if matches!(modifier, "TOTALPLAY" | "TRACKPLAY" | "SONGTIMEREMAIN") =>
            {
                let len = |i: usize| self.snd.music_lengths.get(i).copied().unwrap_or(0) as i64;
                // the shown title's record (the accessor's index, 0x4BEF0D)
                let shown = || self.cd_shown().map_or(0, |(_, i, _)| len(i));
                let ms = match modifier {
                    // `[0x65B62C]`, the CD player's own list (`App::cd_playlist`)
                    "TOTALPLAY" => self.snd.audio_settings.playlist.iter().map(|i| len(*i)).sum::<i64>(),
                    "TRACKPLAY" => shown(),
                    _ => {
                        let remaining = self.snd.music.as_ref().and_then(|m| m.counter_remaining_ms());
                        let elapsed_view = self.choice_index(choice::CDPLAYER_VIEW).is_some_and(|(i, _)| i != 0);
                        cd_counter_ms(remaining, shown(), elapsed_view)
                    }
                };
                cd_clock_text(ms)
            }
            // the title line. 0x4BEE70 reads the song table at the accessor's own index — the song
            // `SKIPFWD` / `SKIPBK` step to (0x4BEDC0) — and answers the empty string only when the
            // table itself is empty
            "CDPlayer.Title" if modifier.is_empty() => {
                let (_, _, n) = self.cd_shown()?;
                nfs_audio::music::split_title(n).0.to_string()
            }
            _ => return self.other_accessor(base, modifier),
        })
    }

    /// Every accessor outside the families above: the range and choice settings, the car-setup and
    /// repair rows, a few singles, and a list accessor's own caption.
    /// 0x4FBF70(3, 0)'s track record for `Comms.Data`: with a heard `TRACKLOCALEID0` (a machine that does not host) the record whose
    /// `+4` is that id, the first when none is (0x4FBFBC); otherwise the host's own `Track1.Track` (the menu's track).
    fn net_track_record(&self, heard: Option<u32>) -> Option<&nfs_formats::career::TrackInfo> {
        let tracks = &self.fe.track_tables.tracks;
        match heard {
            Some(id) => tracks.iter().find(|r| r.name_string_id == id).or_else(|| tracks.first()),
            None => {
                let t = self.fe.menu.as_ref()?.track();
                tracks.iter().find(|r| r.file.eq_ignore_ascii_case(t))
            }
        }
    }

    fn other_accessor(&self, base: &str, modifier: &str) -> Option<String> {
        let career = self.career.as_ref();
        Some(match base {
            "Showcase.Text" => self.showcase_text(modifier.parse::<usize>().ok()?)?,
            // a range setting the port has no other state for — the force-feedback volumes and
            // the gamma — shows its number
            // A range setting asked for as a per cent. `FEAccessor::text("PERCENT")` is
            // 0x4BC558…0x4BC5F0: with a list of one entry or none it answers a flat **100**
            // (0x4BC5D8), otherwise `index · 100 / (count − 1)` (0x4BC5A5…0x4BC5C1) **clamped at
            // 100** (0x4BC5C7), printed with a bare `"%d"` — no per-cent sign. An int range's
            // index is the value less its minimum and its count is `max − min + 1` (0x4BA329,
            // 0x4BA34A), so this works out to `(v − min) · 100 / (max − min)`.
            //
            // The sign on screen is the layout's, not the accessor's: `audioreal.lay` carries five
            // `text=%` labels beside its five `(PERCENT)` watches and `advgraphics.lay` one beside
            // its one, so appending a `%` here printed it twice.
            _ if modifier == "PERCENT" && RANGE_ACCESSORS.iter().any(|(n, ..)| *n == base) => {
                let (v, lo, hi) = self.range_value(base)?;
                if hi <= lo {
                    "100".to_string()
                } else {
                    ((v - lo) * 100 / (hi - lo)).min(100).to_string()
                }
            }
            "FF.TotalVolume" | "FF.RoadVolume" | "FF.EngineVolume" | "FF.CollisionVolume"
            | "FF.RoadGripVolume" | "Graphics.GammaCorrection" => self.range_value(base)?.0.to_string(),
            // a multiple-choice setting: the text is the `FEStrings` entry its chosen index names
            _ if CHOICE_ACCESSORS.iter().any(|(n, _, _)| *n == base) || base.starts_with(nfs_game::enhanced::ACCESSOR_PREFIX) => {
                let (i, options) = self.choice_index(base)?;
                self.fe.strings.get(options[i])?.to_string()
            }
            // the car-compare screen's five numbers — `CarCompare.Data(<n>CarCompareCar<m>)`, the
            // same source name its bars read (`fn compare_rating`)
            // 0x50E94C prints it with **`"%02d"`** — a rating under ten reads `05`, not `5`
            "CarCompare.Data" => format!("{:02}", self.compare_rating(modifier)?),
            "Chronicle.Year" => self.chronicle_year().to_string(),
            // the combo's own closed caption is its current row's text — `choice_rows`'
            // real-mode list ([`App::resolution_list`]), not a hardcoded fake row (COVERAGE
            // §14.6.3)
            "Graphics.Resolutions" => {
                let modes = self.resolution_list();
                let sel = self.fe.resolution_sel.min(modes.len().saturating_sub(1));
                modes.get(sel).map_or_else(String::new, |(w, h, d)| format!("{w} x {h} x {d}"))
            }
            // the car-setup screen: the 17 floats the original keeps on the garage car
            // (`FECar+0x6D0`, `RE/notes/layouts.md`); `set_accessor` writes them
            b if nfs_game::career::CAR_SETUP_NAMES.contains(&b) => {
                let c = career?;
                let idx = garage_sel(c);
                let k = nfs_game::career::CAR_SETUP_NAMES
                    .iter()
                    .position(|n| *n == b)?;
                let v = c.career.garage.get(idx)?.setup[k];
                // shown through the accessor's own index and format, not as the raw float —
                // `career::car_setup_text` has the chain (0x4B9C10 → 0x4BC240 → 0x4B9AB0)
                nfs_game::career::car_setup_text(k, v)
            }
            // the repair screen: what each category costs on the selected car (`RepairCost`
            // 0x518880 per installed part, summed by the QUICKFIX screen 0x50F110)
            b if b.starts_with("QUICKFIX.") => {
                let c = career?;
                let idx = garage_sel(c);
                let kinds = quickfix_kinds(&b["QUICKFIX.".len()..])?;
                with_thousands(c.career.repair_cost(&c.tables, idx, kinds))
            }
            // `Audio.Quality` and `Graphics.ViewDistance` are rows of `CHOICE_ACCESSORS`, so the
            // choice arm above answers them (the option's `FEStrings` row). The arms of their own
            // that stood here — the quality as a bare number, the view distance as its index into
            // `0x5CE90C` = {0.5, .67, .83, 1} — came after it and were never reached.
            // the options screens: the levels the port actually mixes with (`fe.txt`, 0..127)
            "Audio.MusicLevel" => self.snd.audio_settings.music_level.to_string(),
            "Audio.SfxLevel" => self.snd.audio_settings.sfx_level.to_string(),
            "Audio.EngineLevel" => self.snd.audio_settings.engine_level.to_string(),
            "Audio.SpeechLevel" => self.snd.audio_settings.speech_level.to_string(),
            "Audio.AmbientLevel" => self.snd.audio_settings.ambient_level.to_string(),
            // Not a `.lay`-carried accessor name — no shipped block names it. `layout/
            // widgets.rs`'s `draw_default` calls it directly for `NFS5.WORDWRAPCONTROL`,
            // standing in for `FEWordWrapControl::bind`'s own unconditional `%s`
            // substitution (0x522860 → 0x501270 → `[0x691DC8]`), the same global
            // `used_cars`'s doc and `mission_text_lines` already read.
            "Player.Name" => self.profile_name().to_string(),
            // A list accessor with no arm of its own still answers: 0x4BC4E0, the caption getter,
            // is nothing but `rowText([this+0x18])`, so the caption is the row the list is on, and
            // the empty string when the list is empty — which is what a `Comms.*` list shows
            // before a session has filled it. §4.106.
            _ => {
                let (rows, cur) = self.list_rows(base)?;
                match rows.get(cur.unwrap_or(0)) {
                    Some(ListRow::Text(t)) => t.clone(),
                    _ => String::new(),
                }
            }
        })
    }
}

/// The action a `Controller.*` binding row stands for (`GameCtrl.lay`, `fluffctrl.lay`).
/// The name of `Controller.AllControllers`' keyboard row. **PLATFORM GLUE** (PORT-DEVIATION D44,
/// PAD-MODERN): the original shows DirectInput's own instance name of the
/// system keyboard (`tszInstanceName`, copied to the descriptor's `+0x14` and read by 0x51F060),
/// which is Windows' text in the system's language — "Keyboard" on an English system — and in no
/// game file. `FEStrings[0xD0]`, the key rows' `"keyboard %s"`, is no device name: the Russian
/// block has «клавиша %s» ("key %s"). So the row is «Клавиатура» when the loaded `FEStrings` block
/// is the Russian one — its `[0xD0]` in Windows-1251 Cyrillic (the language index is 0 for this
/// install's Russian block too, `regfile::language_index`) — and "Keyboard" otherwise.
pub(crate) fn keyboard_device_name(strings: &nfs_formats::locale::Strings) -> String {
    // the word before `%s`, as the bytes the block holds: Cyrillic letters are 0xC0…0xFF in 1251
    let word: Vec<u8> = strings.get(0xD0).unwrap_or_default().chars().take_while(|&c| c != '%' && c != ' ').filter_map(nfs_formats::locale::to_cp1252).collect();
    if !word.is_empty() && word.iter().all(|&b| b >= 0xC0) {
        "Клавиатура".chars().filter_map(nfs_formats::locale::typed_char).collect()
    } else {
        "Keyboard".to_string()
    }
}

impl App {
    /// `Controller.AllControllers` (`pads_only` false) or `Controller.AllPads` (true) as 0x511809
    /// fills them: every device DirectInput enumerates (0x532BDE `EnumDevices` with type 0, so the
    /// mouse, the keyboard and the game devices, in that order) but those 0x51F0C0 skips — class
    /// **2**, `DIDEVTYPE_MOUSE` (0x532CBD keeps `dwDevType & 0xFF` as the record's class) — and the
    /// pads' list only the class-4 ones 0x51F080 passes. So `AllControllers` leads with the
    /// **keyboard** and row `r ≥ 1` is pad `r − 1`; `AllPads` is the pads alone. *(Until
    /// 2026-10-25, PAD-XBOX, the port's `AllControllers` had no keyboard row, so with a pad
    /// attached `DEFAULTCONTROLS` could never put the keyboard's defaults back.)*
    pub(crate) fn controller_list(&self, pads_only: bool) -> Vec<String> {
        let pads = self.gamepads.devices().into_iter().filter(|(_, is_pad)| !pads_only || *is_pad).map(|(n, _)| n);
        if pads_only { pads.collect() } else { std::iter::once(keyboard_device_name(&self.fe.strings)).chain(pads).collect() }
    }

    /// **0x51F230(row)**: the pad behind `Controller.AllControllers`' row — `None` for the keyboard
    /// row 0 and for a row past the list, which 0x51F230 answers with device 0 (not analogue, so
    /// 0x51D1D0 binds the keys).
    pub(crate) fn controllers_row_pad(&self, row: usize) -> Option<usize> {
        row.checked_sub(1).filter(|&p| p < self.gamepads.devices().len())
    }
}

pub(crate) fn controller_action(accessor: &str) -> Option<nfs_input::Action> {
    use nfs_input::Action;
    Some(match accessor.strip_prefix("Controller.")? {
        "Accel" => Action::Throttle,
        "Brake" => Action::Brake,
        "SteerLeft" => Action::SteerLeft,
        "SteerRight" => Action::SteerRight,
        "HandBrake" => Action::Handbrake,
        "ShiftUp" => Action::ShiftUp,
        "ShiftDown" => Action::ShiftDown,
        "ResetCar" => Action::Reset,
        "CameraView" => Action::CameraNext,
        "LookBehind" => Action::RearView,
        "Horn" => Action::Horn,
        // the other eight rows' option ids (0x51E1D5, 0x51E259…0x51E361): `C1_LIGHTSON`,
        // `I_PAUSE`, `C1_SIGNALLEFT`, `C1_SIGNALRIGHT`, `C1_SIREN`, `I_LOOKLEFT`, `I_LOOKRIGHT`,
        // `I_LOOKFORWARD`
        "Lights" => Action::Lights,
        "Pause" => Action::Pause,
        "LeftTurnSignal" => Action::SignalLeft,
        "RightTurnSignal" => Action::SignalRight,
        "Hazards" => Action::Hazards,
        "LookLeft" => Action::LookLeft,
        "LookRight" => Action::LookRight,
        "LookForward" => Action::LookForward,
        _ => return None,
    })
}

/// `Factory.Data`'s mission texts, 0x519D20. `NARRNAME`, `MISSONDESC` and `TRACKNAME` are of the mission the career is on (0x51AE80: the
/// first one not passed, else the first record): the narrator `FEStrings[2500 + (i16)[mission+0x1E]]` (0x519DCA), the briefing
/// `FEStrings[[mission+0]]` (0x519D67). `ENDOFLEVEL`, the promotion line, is `FEStrings[[record+0xC]]` (0x519E31) of the mission the last
/// race filed, `[0x69C8F0]` (0x51AF70): by then the current one is the next stage's. The briefing and the promotion line are formats
/// `sprintf`ed with the profile's name, 0x501270 (0x519D69…0x519D7E, 0x519E34…0x519E49; GitHub #40).
fn factory_text(strings: &nfs_formats::locale::Strings, tables: &nfs_game::career::CareerTables, career: &nfs_game::career::Career, name: &str, modifier: &str) -> Option<String> {
    let current = career.current_mission(tables).unwrap_or(0);
    let m = tables.missions.get(if modifier == "ENDOFLEVEL" { career.last_mission.unwrap_or(current) } else { current })?;
    Some(match modifier {
        "NARRNAME" => strings.get(2500 + m.narrator.max(0) as u32)?.to_string(),
        "MISSONDESC" => strings.get(m.intro_string_id)?.replacen("%s", name, 1),
        "ENDOFLEVEL" => strings.get(m.promotion_string_id)?.replacen("%s", name, 1),
        _ => tables.track_name(m.track_id).to_string(),
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    /// GitHub #40: no mission text shows its `%s`, the briefing is the current mission's, the promotion line the last raced one's
    #[test]
    fn the_mission_texts_carry_the_profiles_name() {
        let Ok(paths) = GamePaths::locate() else {
            eprintln!("skipping: original game data not found");
            return;
        };
        let mut ui = CareerUi::load(&paths).unwrap();
        let (t, c) = (&ui.tables, &mut ui.career);
        let raw = |id: u32| t.strings.get(id).unwrap_or_default().to_string();
        let (mut named, mut promoted) = (0, 0);
        c.missions = vec![0; t.missions.len()];
        for (i, m) in t.missions.iter().enumerate() {
            let brief = factory_text(&t.strings, t, c, "Sunny", "MISSONDESC").unwrap();
            assert_eq!(brief, raw(m.intro_string_id).replacen("%s", "Sunny", 1), "briefing {i}");
            assert!(!brief.contains("%s"), "briefing {i}");
            named += usize::from(brief.contains("Sunny"));
            if c.record_mission(t, i, true).is_some() {
                let line = factory_text(&t.strings, t, c, "Sunny", "ENDOFLEVEL").unwrap();
                assert_eq!(line, raw(m.promotion_string_id).replacen("%s", "Sunny", 1), "promotion after {i}");
                assert!(!line.is_empty() && !line.contains("%s"), "promotion after {i}");
                promoted += 1;
            }
        }
        assert!(named > 10, "{named} briefings name the player");
        assert_eq!(promoted, 3);
    }

    /// PAD-MODERN (D44): the keyboard row is «Клавиатура» over the Russian block (its `[0xD0]`
    /// «клавиша %s» in Windows-1251), "Keyboard" over any other.
    #[test]
    fn the_keyboard_row_follows_the_strings_language() {
        let with = |t: &str| {
            let mut s = nfs_formats::locale::Strings::default();
            s.by_id.insert(0xD0, t.chars().filter_map(nfs_formats::locale::typed_char).collect());
            s
        };
        let ru = keyboard_device_name(&with("клавиша %s"));
        let bytes: Vec<u8> = ru.chars().filter_map(nfs_formats::locale::to_cp1252).collect();
        assert_eq!(bytes, [0xCA, 0xEB, 0xE0, 0xE2, 0xE8, 0xE0, 0xF2, 0xF3, 0xF0, 0xE0], "«Клавиатура» in 1251");
        assert_eq!(keyboard_device_name(&with("keyboard %s")), "Keyboard");
        assert_eq!(keyboard_device_name(&with("Tastatur %s")), "Keyboard");
        assert_eq!(keyboard_device_name(&nfs_formats::locale::Strings::default()), "Keyboard");
    }
}

/// The counter's millisecond value (0x4BEF06…0x4BEF6C): nothing playing (`remaining` `None`) is 0, else the
/// stream's remaining ms, or in the `CDPlayer.View` "elapsed" view the shown record's `+0x20` length minus
/// it (a signed subtraction, 0x4BEF6C `sub edi, eax`).
pub(crate) fn cd_counter_ms(remaining: Option<i32>, record_len: i64, elapsed_view: bool) -> i64 {
    match remaining {
        None => 0,
        Some(r) if elapsed_view => record_len - r as i64,
        Some(r) => r as i64,
    }
}

/// `FEStrings[0x2859]` `"%02d:%02d"` over `ms / 1000` (truncating, 0x4BEF6E) as minutes and seconds.
pub(crate) fn cd_clock_text(ms: i64) -> String {
    let secs = ms / 1000;
    format!("{:02}:{:02}", secs / 60, secs % 60)
}

#[cfg(test)]
mod cd_counter_tests {
    use super::*;

    #[test]
    fn the_counter_shows_remaining_or_elapsed_from_the_shown_titles_record() {
        // live original, Activator (record +0x20 147868, stream 148243 ms): remaining view
        assert_eq!(cd_clock_text(cd_counter_ms(Some(96664), 147868, false)), "01:36");
        // elapsed view: length - remaining; 28328 elapsed of a 141885 stream at record 141528
        assert_eq!(cd_clock_text(cd_counter_ms(Some(113557), 141528, true)), "00:27");
        // nothing playing: 00:00 in both views
        assert_eq!(cd_clock_text(cd_counter_ms(None, 147868, false)), "00:00");
        assert_eq!(cd_clock_text(cd_counter_ms(None, 147868, true)), "00:00");
        // the record's length can be shorter than the stream: the first instants are slightly negative
        assert_eq!(cd_clock_text(cd_counter_ms(Some(148243), 147868, true)), "00:00");
    }

    #[test]
    fn track_time_is_the_titles_record_length() {
        assert_eq!(cd_clock_text(147868), "02:27");
        assert_eq!(cd_clock_text(141528), "02:21");
        assert_eq!(cd_clock_text(0), "00:00");
    }
}
