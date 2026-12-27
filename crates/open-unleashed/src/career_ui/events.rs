//! An event of the career: the choice, the launch, the finish (`CareerUi`).

use super::*;

impl CareerUi {
    /// **`PLAYGAME` on the layout front end for `Game.GameType` 4** — `prerace.lay` or
    /// `tournament.lay`, both `canplaygame=2`. The handler 0x50CE90's single-player tail
    /// (0x50D25E…0x50D274) runs the start check **0x4D5730** and races only when it passes:
    ///
    /// * the car is `OwnedCars.Car` (0x4D5A01…0x4D5A1B, the garage selection `garage_idx`), tested
    ///   against the selected tournament `[0x691E6C]` by 0x504A70 → one-button **813** and no race
    ///   (0x4D5A88);
    /// * 0x504B60, another tournament part-way through, unless `[screen+0x174]` already said yes →
    ///   two-button **858** (0x4D5AE8);
    /// * type 4 only (0x4D58FB): when no event of the tournament is done yet
    ///   (`0x503370 − 0x504300 == 0`, 0x4D591F) the fee 0x503430 against the money 0x5012D0 —
    ///   short → one-button **857** (0x4D5967), else `0x5012E0(−fee)` (0x4D5B42); then **0x503940**,
    ///   the current tournament and event `[0x5DB76C]` / `[0x5DB768]` = the selected ones
    ///   `[0x691E6C]` / `[0x691E7C]`.
    ///
    /// Then the launch 0x4ED5D0 builds the race from them ([`Self::event_request`]). The event
    /// is `[0x691E7C]`:
    /// `Tournament.RemainingTracks` row `row`'s undone event (0x504F00, `Career::enter_event`). The
    /// dialogs are raised through `self.dialog`.
    pub fn start_selected_event(&mut self, garage_idx: usize, row: usize) -> Option<StartRequest> {
        let t = self.current()?.clone();
        let owned = self.career.garage.get(garage_idx)?;
        // the race set-up 0x4EEDA0 reads the garage object's own record (model `+0x83`, sim `+0xB5`, …)
        let car = owned.record(&self.tables)?.clone();
        if !self.career.eligible_garage(&t).contains(&garage_idx) {
            self.dialog = Some((813, false));
            return None;
        }
        if !self.reset_confirmed && self.career.partial_elsewhere(&self.tables, t.id) {
            self.dialog = Some((858, true));
            return None;
        }
        let event = match self.career.enter_event(&self.tables, &t, row) {
            Ok(e) => e,
            Err(CareerError::NoMoney { .. }) => {
                self.dialog = Some((857, false));
                return None;
            }
            Err(e) => {
                tracing::info!(error = %e, "tournament event not started");
                return None;
            }
        };
        self.reset_confirmed = false;
        let req = self.event_request(car, &t, event, Some(garage_idx), false, true);
        // **the launch saves the profile after 0x503940** (0x4D5B4A sets the running pair, then
        // the front end's shut-down runs `SaveInfo` at 0x4D52EA), so the file holds the event
        // being raced. *(Until 2026-09-26 the port saved before the event was pending, writing
        // the −1s.)*
        self.save();
        req
    }

    /// **The era finale from the layout front end** — `PLAYGAME` on `VictoryRoom` (whose creator
    /// 0x506B40 wrote `Game.GameType` 10): the start check 0x4D5730 sends type 10 straight to the
    /// launch (0x4D5798 → 0x4D59EA → 0x4D5AA3 → 0x4D58E3) — no car restriction, no part-way
    /// question, no fee. The race is 0x4ED5D0's type-10 set-up of the finale record's event 0
    /// in its loaned prize car (0x4EB710 / 0x4EB923: `0x5048D0(0x504800())`) —
    /// `Career::finale_tournament`. The launch writes no profile field (0x4D58FB: the fee and
    /// 0x503940 are type 4's). A lost finale is not offered again: type 10's race end opens
    /// `[E] tournament` (0x4D4B1A) and `VictoryRoom` is pushed only by the era step's race end
    /// (0x4D47EF, the string's one reference).
    pub fn start_finale(&mut self) -> Option<StartRequest> {
        let t = self.career.finale_tournament(&self.tables)?.clone();
        let car = self.tables.car_or_first(t.prize_car)?.clone();
        let req = self.event_request(car, &t, 0, None, true, true);
        // the launch's `SaveInfo` (0x4D52EA)
        self.save();
        req
    }

    /// A tournament event's race, as 0x4ED5D0 sets it up for game type 4 (and 10 for a finale):
    /// the event's track, laps and direction (0x4FC0B0), the seven opponents of the record at the
    /// event's difficulty (0x4EBDA0), the grid by the standings (0x4ED040) and the traffic. Marks
    /// the event pending, and for a tournament sets `TOURNAMENTLASTRACE` / `TOURNAMENTENDOFERA`
    /// as the launch does (0x4ECAFD…0x4ECB5B).
    pub(super) fn event_request(&mut self, car: CarCatalogEntry, t: &Tournament, event: usize, garage_idx: Option<usize>, finale: bool, layout: bool) -> Option<StartRequest> {
        let ev = &t.events[event];
        let Some(track) = self.tables.track(ev.track_id) else {
            self.message = format!("UNKNOWN TRACK {}", ev.track_id);
            return None;
        };
        let paint = self.paint_for(
            &car,
            garage_idx
                .map(|i| self.career.garage[i].paint_set as usize)
                .unwrap_or(0),
        );
        // a garage car in a saved custom colour wears that, `FECar+0x674` (`OwnedCar::custom`)
        let paint = match garage_idx.and_then(|i| self.career.garage[i].custom[0]) {
            Some(c) => [(c >> 16) as u8, (c >> 8) as u8, c as u8],
            None => paint,
        };
        // **The grid is the standings.** 0x4ED040's mode-4 arm gives racer slot `i` the
        // `STARTINGPOS` `0x503660(tid, i)` — slot 0 the player, slot `i` opponent record
        // `i`. With no event of the attempt done that function returns **8** for the
        // player and `i` for opponent `i` (0x503750, 0x503745), the usual "player last";
        // after that it is each driver's 1-based rank in the table, so the leader starts
        // on pole. `None` for a finale, which is not a tournament of the standings.
        let ranks: Option<[u32; 8]> = (!self.career.state(t.id).events.is_empty() && !finale).then(|| {
            let mut r = [8u32; 8];
            for (pos, row) in self.career.standings(&t).iter().enumerate() {
                if row.0 < 8 {
                    r[row.0] = pos as u32 + 1;
                }
            }
            r
        });
        let opponents: Vec<CareerOpponent> = t
            .opponents
            .iter()
            .enumerate()
            .filter_map(|(slot, o)| {
                let car = self.tables.car_or_first(o.car_id as u16)?.clone();
                if car.sim.is_empty() {
                    return None;
                }
                let skill = self
                    .tables
                    .personalities
                    .iter()
                    .find(|p| p.id == o.driver)
                    .map(|p| p.skill)
                    .unwrap_or([[1.0, 0.0]; 4]);
                // 0x4EBDA0 (0x4EBE50…0x4EBEC1) hands FECar::init the record's dwords byte-swapped
                // (`b0<<24|b1<<16|b2<<8|b3`), i.e. 0xAARRGGBB with the file's byte 0 the alpha
                // (the catalogue's colour dwords have the same shape, `parse_car_catalog` reads
                // bytes 1..3): ExtColour = `+0x34`, IntColour = `+0x44`; S1 = S2 = the sign-extended
                // i16 at `+0x50` as a dword; PackageNum literal 0 (`car-model.md` §5.3 / §5.4).
                let rgb = |d: u32| [(d >> 16) as u8, (d >> 8) as u8, d as u8];
                let word = |c: [u8; 4]| u32::from_be_bytes(c);
                let ext = rgb(word(o.colours[0]));
                let stripe = rgb(o.unknown_50 as i32 as u32);
                // an all-zero entry means "catalogue default" (the shipped table has none)
                let paint = if ext == [0, 0, 0] {
                    car.paint_sets
                        .first()
                        .map(|p| p.colours[0])
                        .unwrap_or([0x20, 0x40, 0xC0])
                } else {
                    ext
                };
                let livery = Some(nfs_assets::car::Paint { exterior: paint, stripe1: stripe, stripe2: stripe, interior: rgb(word(o.colours[4])), package: 0 });
                Some(CareerOpponent {
                    car,
                    paint,
                    name: self.tables.driver_name(o.driver),
                    difficulty: ev.difficulty,
                    skill,
                    grid: ranks.map(|r| r[slot + 1] - 1),
                    personality: o.driver,
                    parts: o.parts.iter().filter_map(|id| self.tables.parts.iter().find(|p| p.id == *id).cloned()).collect(),
                    // `.RACENUMBER` is the table's own field, not a draw (`car-model.md` §5.3,
                    // `nfs_formats::career::TournamentOpponent::decal`, `0x4EBDA0` read 2026-09-27)
                    decal: o.decal as i32,
                    // 0x4EBDA0 builds the colours from the table's own fields, not a draw
                    livery,
                })
            })
            .collect();
        // 0x4ECAFD…0x4ECB5B, before the race: the last race when one event is left undone
        // (0x504300), the end of the era beside it. `[0x691E81]` keeps whatever the last 0x503AD0
        // left in it until the race is filed. A finale (type 10) leaves the pair alone; the way
        // back from it does not read them.
        if !finale {
            let (last_race, end_of_era) = self.career.tournament_flags(&self.tables, t);
            self.race_flags = TournamentRaceFlags { last_race, end_of_era, era_changed: self.race_flags.era_changed };
        }
        self.pending = Some(PendingEvent {
            tournament: t.id,
            event,
            finale,
            garage_idx,
            mission: None,
            layout,
        });
        let parts: Vec<Part> = garage_idx
            .map(|i| {
                self.career
                    .installed_parts(&self.tables, i)
                    .into_iter()
                    .cloned()
                    .collect()
            })
            .unwrap_or_default();
        tracing::info!(
            tournament = t.id,
            event,
            finale,
            track = track.file,
            laps = ev.laps,
            backwards = ev.backwards,
            car = car.model,
            opponents = opponents.len(),
            // the table's own field (`TournamentOpponent::decal`, `+0x52`), not a draw —
            // `car-model.md` §5.3, read 2026-09-27
            decals = ?opponents.iter().map(|o| o.decal).collect::<Vec<_>>(),
            parts = parts.len(),
            "career event start"
        );
        Some(StartRequest {
            track_file: track.file.clone(),
            car,
            paint,
            laps: ev.laps.max(1) as u32,
            backwards: ev.backwards,
            mirror: ev.direction_flag != 0,
            opponents,
            parts,
            mission: None,
            traffic: match &t.custom_traffic {
                Some(ids) => ids.len() as u32,
                None => CAREER_TRAFFIC[(t.traffic_level as usize).min(3)],
            },
            player_grid: ranks.map(|r| r[0] - 1),
            player_livery: None,
            traffic_ids: t
                .custom_traffic
                .as_ref()
                .map(|ids| ids.iter().map(|id| *id as u16).collect()),
            skill: t.difficulty_level.min(2) as u8,
        })
    }

    /// A race left from the pause menu (`[0x657E34]` set). The front end still runs the race end
    /// 0x4EDD00 on its way back (0x4D3EEC, before it tests the flag at 0x4D3EF1), and for a
    /// tournament race (`[0x690AD4] == 4`) that is more than filing nothing: 0x4EDD40 (0x4EDD0E)
    /// puts the race car's damage — folded into its parts by `Race_finalize(1)`'s 0x493CF0,
    /// which the quit runs too (0x41574E) — back on the owned car, 0x4EDF00's abort arm
    /// (0x4EDF11…0x4EDF2D) only resets the current event (0x503A50, 0x503AD0), and 0x4F7DB0 still
    /// ticks the used-car market with the year (0x4EDD1D…0x4EDD2C). *(Until the audit of
    /// 2026-09-26 the port dropped the damage and skipped the market.)* Returns whether the race
    /// was a tournament race.
    pub fn abort(&mut self, zones: Option<[f32; 10]>, fe_rng: &mut nfs_game::opponents::FeRng) -> bool {
        let Some(p) = self.pending.take() else { return false };
        if p.finale {
            // an aborted type 10 goes back to `E` alone (0x4D3FF8): the offer is gone
            self.victory_room = false;
        }
        if p.mission.is_some() || p.finale {
            return false;
        }
        if let (Some(i), Some(z)) = (p.garage_idx, zones) {
            self.career.record_damage(&self.tables, i, z);
        }
        self.market_tick(fe_rng);
        // 0x503AD0 clears the era-changed byte `[0x691E81]` (0x503B01) and files nothing
        self.race_flags.era_changed = false;
        // 0x503A50 at 0x4EDF1A: the running pair back to −1
        (self.side.tournament.current_event, self.side.tournament.current_tournament) = (-1, -1);
        true
    }

    pub fn finish(&mut self, order: &[usize], times: &[i32; 8], clean: &[bool; 8], fe_rng: &mut nfs_game::opponents::FeRng) {
        let Some(p) = self.pending.take() else { return };
        if p.mission.is_some() {
            // missions are settled through `finish_mission`
            self.pending = Some(p);
            return;
        }
        if p.finale {
            // type 10's race end: `[E] tournament` (0x4D4B1A), won or lost — not offered again
            self.victory_room = false;
            self.message = match self.career.record_finale(&self.tables, order) {
                Some((true, car)) => format!(
                    "FINALE WON: {} IS YOURS",
                    self.tables
                        .car(car)
                        .map(|c| c.display_name.to_string())
                        .unwrap_or_default()
                ),
                Some((false, _)) => "FINALE LOST".into(),
                None => String::new(),
            };
            self.t_idx = 0;
            self.car_sel = 0;
            return;
        }
        let Some(t) = self.tables.tournament(p.tournament).cloned() else {
            return;
        };
        let o = self
            .career
            .record_event(&self.tables, &t, p.event, order, times, clean, p.garage_idx);
        // 0x503A50 at 0x4EE076, once the result is filed through the pair: −1 again
        (self.side.tournament.current_event, self.side.tournament.current_tournament) = (-1, -1);
        // used-car offers are refreshed after every career race (0x4EDD2C → 0x4F7DB0)
        self.market_tick(fe_rng);
        let mut msg = format!("RESULT: P{}  PRIZE ${}", o.result.position, o.result.prize);
        if o.result.bonus > 0 {
            msg += &format!("  BONUS ${}", o.result.bonus);
        }
        if let Some(rank) = o.final_rank {
            msg += &format!("   TOURNAMENT: RANK {rank}  ${}", o.tournament_prize);
            if o.reset {
                msg += "   (RANK > 3: TOURNAMENT RESET)";
            }
        }
        if o.era_advanced {
            msg += &format!("   {:?} ERA COMPLETE", t.era()).to_uppercase();
        }
        self.message = msg;
        // 0x505800 reads what 0x503AD0 left in `[0x691E81]`: cleared at 0x503B01, set at 0x503C69
        // when the era moved on
        self.race_flags.era_changed = o.era_advanced;
        // …and 0x4D476F then lands on `[E, VictoryRoom] endofera` (text menu: the finale offer)
        self.victory_room = o.era_advanced;
        // **The selected tournament `[0x691E6C]` moves only when one is completed** (rank ≤ 3 in
        // an era tournament): 0x503C76…0x503CA8 walks the records of the career's era, now the
        // next one when this closed it, and takes the first visible one not completed yet, else
        // the last completed one (0 when the era has none). A reset (rank > 3, 0x503CB3), a club
        // event (0x503D23) and an event that is not the last (0x503CD3) leave it where it was.
        // (Until 2026-09-25 the port moved to the first open tournament after every event.)
        // The layout front end then re-picks the row on its way back all the same: 0x505570 at
        // 0x4D5267 (`refresh_tournament`) — this pick is what the text menu keeps.
        if o.final_rank.is_some() && !o.reset && !t.is_club() {
            let list = self.tournaments();
            let mut pick = 0;
            for (i, x) in list.iter().enumerate() {
                if self.career.availability(&self.tables, x) == Availability::Open {
                    pick = i;
                    break;
                }
                pick = i;
            }
            self.t_idx = pick;
        }
        // the text screen's car row indexes `car_choices`, which the tournament decides; the
        // layout front end's is `OwnedCars.Car`, which the race end does not move
        if !p.layout {
            self.car_sel = 0;
        }
    }
}
