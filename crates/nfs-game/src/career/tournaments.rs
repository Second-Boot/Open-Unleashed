//! The tournaments' course: the event entered, its result, the standings, the prizes (`Career`).

use super::*;

impl Career {
    /// **0x504B60** — is a tournament other than `except` part-way through: some of its events
    /// raced and not all (the count of event records with their done byte clear is `> 0` and
    /// `< events`, 0x504B8B…0x504BA8). The start check 0x4D5AB1 asks it before letting the player
    /// into another one (`FEStrings` 858).
    pub fn partial_elsewhere(&self, tables: &CareerTables, except: i16) -> bool {
        self.tournaments.iter().any(|(&id, st)| {
            id != except
                && tables.tournament(id).is_some_and(|t| !st.events.is_empty() && st.events.len() < t.events.len())
        })
    }

    /// **0x504BD0** — the "yes" to 858: every part-way tournament but `except` has its event
    /// records cleared (0x504C77…0x504C96), so it starts again from the first event and its fee.
    pub fn reset_partial_except(&mut self, tables: &CareerTables, except: i16) {
        for (&id, st) in self.tournaments.iter_mut() {
            if id != except && tables.tournament(id).is_some_and(|t| !st.events.is_empty() && st.events.len() < t.events.len()) {
                st.events.clear();
                st.entered = false;
            }
        }
    }

    /// Index of the next event to race in `t` — the first undone one, where 0x503AD0 and the
    /// tournament setter 0x504D00 leave `[0x691E7C]` — or `None` when all are done.
    pub fn next_event(&self, t: &Tournament) -> Option<usize> {
        self.undone_events(t).first().copied()
    }

    /// The event records of `t` whose done byte `+0x30` is clear, in file order — the rows of
    /// `Tournament.RemainingTracks` (0x505170) and what its setter 0x504F00 counts through.
    pub fn undone_events(&self, t: &Tournament) -> Vec<usize> {
        let done = self.state(t.id).done_events();
        (0..t.events.len()).filter(|i| !done.contains(i)).collect()
    }

    /// **0x5045C0** — the row of `list` (the vector `Tournament.EventType` picks, 0x5053C0) the
    /// front end puts `Tournament.Tournament` on each time 0x505570 refreshes it. CONFIRMED,
    /// read to the instruction 2026-09-27:
    /// * the first tournament **under way**: its undone events (done byte `+0x30` of each of the
    ///   `+0x39C` records at `+0x3A0 + i·0xA4`, 0x5046B3…0x5046D1) more than none and fewer than
    ///   all (`jle` / `jl`, 0x5046D3…0x5046DB);
    /// * else the first **never completed** one, `trn+0xD3C == 0` (0x50475F);
    /// * else row 0 (the defaults set at 0x50460D / 0x504613 before either walk).
    ///
    /// An id the table does not hold is looked up as record 0 (the walks fall through to
    /// `[0x691E58]`, 0x50467D / 0x50475D); every id of the six vectors is the table's own, so
    /// the port does not model that. An empty list is `None` — the original reads
    /// `list.begin[0]` anyway (0x5045E4), past an empty vector.
    pub fn default_tournament_row(&self, list: &[&Tournament]) -> Option<usize> {
        if list.is_empty() {
            return None;
        }
        let under_way = list.iter().position(|t| {
            let undone = self.undone_events(t).len();
            undone > 0 && undone < t.events.len()
        });
        Some(under_way.or_else(|| list.iter().position(|t| self.state(t.id).completions == 0)).unwrap_or(0))
    }

    /// **0x504F00(k)**: the index of the `k`-th undone event (0x504F43…0x504FFD) — the event
    /// `Tournament.RemainingTracks` row `k` stands for. A row past the end keeps the last one
    /// (the port's rows never go past it: 0x4FA575 wraps them).
    pub fn remaining_event(&self, t: &Tournament, row: usize) -> Option<usize> {
        let u = self.undone_events(t);
        u.get(row.min(u.len().saturating_sub(1))).copied()
    }

    /// Enter `t` and return the event index to race: the first undone one.
    pub fn enter(&mut self, tables: &CareerTables, t: &Tournament) -> Result<usize, CareerError> {
        self.enter_event(tables, t, 0)
    }

    /// Enter `t` for the event on `Tournament.RemainingTracks` row `row` ([`Self::remaining_event`])
    /// and return its index. The fee is paid when no event of the tournament is done yet —
    /// `0x503370(tid) − 0x504300(tid) == 0` at 0x4D591F — so once per attempt (0x4D58FB).
    pub fn enter_event(&mut self, tables: &CareerTables, t: &Tournament, row: usize) -> Result<usize, CareerError> {
        // club events are not gated by career progress — the list accessor 0x504D00 filters them by
        // the selected club era alone (H28, CONFIRMED) — while an Evolution tournament belongs to
        // the era the player is up to. **A completed tournament is raced again**: the type-4 start
        // check 0x4D59F3…0x4D5B3F tests the car restriction (0x504A70 → 813), the part-way
        // tournaments (0x504B60 → 858) and the fee (0x503430 → 857), and nothing else — the
        // filing cleared its events (0x503E40), so the fee is due again, and a second completion
        // counts `+0xD3C` (`TIMESCOMPLETED`) without the year step (`== 1`, 0x503BBC). (history: `game-history.md` §17.16)
        // The hidden finales are not
        // listed (0x504D00), so never selected.
        let era_ok = t.is_club() || t.era() == self.era;
        if self.availability(tables, t) == Availability::Locked || !era_ok {
            return Err(CareerError::NotAvailable { id: t.id });
        }
        if self.eligible_garage(t).is_empty() {
            return Err(CareerError::NoEligibleCar { id: t.id });
        }
        let event = self.remaining_event(t, row).ok_or(CareerError::NoEvents { id: t.id })?;
        if self.state(t.id).events.is_empty() {
            let fee = t.entry_fee as i64;
            if self.money < fee {
                return Err(CareerError::NoMoney { need: fee, have: self.money });
            }
            // 0x4D5B3F…0x4D5B42: 0x5012E0(−fee)
            self.add_money(-fee);
        }
        self.tournaments.entry(t.id).or_default().entered = true;
        Ok(event)
    }

    /// Record event `event` of `t`. `order` = finishing order of driver indices (0 = player,
    /// 1..=7 = tournament opponents in table order); `times[driver]` = finishing time in ticks
    /// (0 = did not finish). `clean[driver]` = the car took no new body damage in the race
    /// ([`clean_race`]) — the event bonus is paid only then. `garage_idx` = the player's car
    /// (mileage / wins).
    /// `0x503960` for every racer of one event: points `9 − pos`, prize by position, and the
    /// bonus for a clean top three. Returns the record the event is stored as.
    pub(super) fn event_result(t: &Tournament, event: usize, order: &[usize], times: &[i32; 8], clean: &[bool; 8]) -> EventResult {
        let ev = &t.events[event];
        let mut points = [0u8; 8];
        let mut earned = [0u32; 8];
        let mut position = 8u8;
        for (pos0, &driver) in order.iter().enumerate() {
            let pos = (pos0 + 1).min(8) as u8;
            if driver < 8 {
                points[driver] = 9 - pos;
                // `0x503960(i, time, pos, ok)`: the bonus arm runs only when `ok`, i.e. the
                // result record's byte `+0x1EC` (`car+0xCC0`) is clear (0x5039D3 `test al, al /
                // je`). The fractions are `_ftol(bonus · 1 / 0.5 / 0.25)` (0x5039E9, 0x503A1E,
                // `[0x5B23F0] = 0.5`, `[0x5B2468] = 0.25`), which truncates like `/ 2` and `/ 4`.
                let bonus = if !clean[driver] {
                    0
                } else {
                    match pos {
                        1 => ev.bonus,
                        2 => ev.bonus / 2,
                        3 => ev.bonus / 4,
                        _ => 0,
                    }
                };
                earned[driver] = ev.prize[pos as usize - 1] + bonus;
            }
            if driver == 0 {
                position = pos;
            }
        }
        let prize = ev.prize[position as usize - 1];
        let bonus = earned[0] - prize;
        EventResult { position, prize, bonus, points, earned, times: *times, event: Some(event as u8) }
    }

    /// The two race options the front end sets for a tournament event (0x4ECAFD…0x4ECB5B), as
    /// `(TOURNAMENTLASTRACE, TOURNAMENTENDOFERA)` — options 0xB9 `[0x6577D8]` and 0xBA
    /// `[0x6577DC]`. CONFIRMED:
    /// * last race: exactly one event of the tournament is still undone (`0x504300(tid) == 1`);
    /// * end of era: the last race, **and** only one visible tournament of the current era is
    ///   still uncompleted (`0x5047B0(era) == 1`), **and** this one is not a `+0xE2` club event
    ///   (`0x504B00`), **and** it has never been completed (`+0xD3C == 0`, `0x503A70`).
    pub fn tournament_flags(&self, tables: &CareerTables, t: &Tournament) -> (bool, bool) {
        let st = self.state(t.id);
        let last = t.events.len().saturating_sub(st.events.len()) == 1;
        let open_in_era = tables
            .era_tournaments(self.era)
            .iter()
            .filter(|x| !x.is_hidden() && !self.state(x.id).completed)
            .count();
        let end_of_era = last && open_in_era == 1 && !t.knockout && st.completions == 0;
        (last, end_of_era)
    }

    /// The standings as they will stand once this event is recorded — what `HTournamentStandings`
    /// shows at the end of the race, before the front end files the result.
    pub fn standings_after(&self, t: &Tournament, event: usize, order: &[usize], times: &[i32; 8], clean: &[bool; 8]) -> Vec<(usize, u32, u32, i32)> {
        let mut events = self.state(t.id).events.clone();
        events.push(Self::event_result(t, event, order, times, clean));
        standings_of(&events, t.time_ranked())
    }

    /// The rows `HTournamentStandings` lists: [`standings_after`](Self::standings_after) cut to the
    /// `racers` in the race (drivers `0..racers`), and on the tournament's last race each row's
    /// winnings raised by the tournament prize of its place. The standings' slot 2 **0x431B80**,
    /// which the race end calls right after the tally 0x427660 (0x426C3F…0x426C4C), sorts the
    /// racers (0x502880) and then, when `TOURNAMENTLASTRACE [0x6577D8]`, adds
    /// `TOURNBONUSPRIZEMONEY[k]` (`[0x657760 + 4k]`, options 0xCE…, the front end's `0x503480(t, k +
    /// 1)` = `t.prize[k]`) to the earnings `[0x657740 + 4·driver]` of the driver in place `k`
    /// (0x431BF9…0x431C16) — the column the WINNINGS cells print (0x431DF4). The order is the
    /// one before the prize.
    pub fn standings_page(&self, f: &EventFinish, racers: usize, last: bool) -> Vec<(usize, u32, u32, i32)> {
        let t = f.t;
        let mut rows: Vec<_> = self.standings_after(t, f.event, f.order, f.times, f.clean).into_iter().filter(|(d, ..)| *d < racers.max(1)).collect();
        if last {
            for (k, row) in rows.iter_mut().enumerate() {
                row.2 += t.prize.get(k).copied().unwrap_or(0);
            }
        }
        rows
    }

    /// What **`HWinnings`** (ctor 0x436860, draw 0x436990) lists for the player once this event is
    /// in: the race options it reads, as the front end sets them at launch (0x4EC93F…0x4ECAC5) and
    /// the race end then updates (0x427660, 0x431B80). See [`Winnings`].
    pub fn winnings_after(&self, f: &EventFinish, racers: usize, last: bool) -> Winnings {
        let EventFinish { t, event, order, times, clean } = *f;
        let st = self.state(t.id);
        // each result in its own event record's slot, this race's in `event`'s
        let mut slots: Vec<(usize, EventResult)> = st.done_events().into_iter().zip(st.events.iter().cloned()).filter(|(k, _)| *k != event).collect();
        slots.push((event, Self::event_result(t, event, order, times, clean)));
        slots.sort_by_key(|(k, _)| *k);
        let page = self.standings_page(f, racers, last);
        let row = page.iter().position(|(d, ..)| *d == 0).unwrap_or(0);
        Winnings {
            // `[esp+0x14]` starts at 1 and steps only on a listed row (0x4369A2, 0x436B9F)
            events: slots.iter().filter(|(k, e)| *k < 10 && (e.prize > 0 || e.bonus > 0)).enumerate().map(|(n, (_, e))| (n + 1, e.prize, e.bonus)).collect(),
            tournament_bonus: last.then(|| t.prize.get(row).copied().unwrap_or(0)),
            total: page.get(row).map_or(0, |r| r.2),
            completed: st.events.len() + 1,
        }
    }

    pub fn record_event(&mut self, tables: &CareerTables, t: &Tournament, event: usize, order: &[usize], times: &[i32; 8], clean: &[bool; 8], garage_idx: Option<usize>) -> EventOutcome {
        let result = Self::event_result(t, event, order, times, clean);
        let (prize, bonus) = (result.prize, result.bonus);
        // 0x4EE040…0x4EE051: the event prize and the bonus, each its own 0x5012E0 call — the
        // amount is clamped, never the balance *(corrected 2026-09-26: the port clamped the sum)*
        self.add_money(prize as i64);
        self.add_money(bonus as i64);
        if let Some(car) = garage_idx.and_then(|i| self.garage.get_mut(i)) {
            car.mileage += 3000;
            // **The original counts a win for the player's car whoever won.** 0x4EDFE6's loop runs
            // over every racer's result record and, after `0x503960`, tests *that racer's*
            // position — `cmp [esi], 1` at 0x4EE011, `esi` walking the records by 0x258 — and on a
            // match increments the **player's** car, `[0x690ADC]+0x69C` (0x4EE01B). One racer is
            // always first, so every career race adds one win to the car the player drove. Kept:
            // it feeds the car's value (`w = base · wins / 100`) and the used-car offers.
            if !order.is_empty() {
                car.wins += 1;
            }
        }
        let mut outcome = EventOutcome { result: result.clone(), final_rank: None, tournament_prize: 0, reset: false, era_advanced: false };
        let st = self.tournaments.entry(t.id).or_default();
        st.entered = true;
        st.events.push(result);
        if st.events.len() < t.events.len() {
            return outcome;
        }
        // last event: standings, tournament prize (any rank), completion or reset (0x503AD0)
        let standings = standings_of(&st.events, t.time_ranked());
        let rank = standings.iter().position(|(d, ..)| *d == 0).unwrap_or(7) as u8 + 1;
        let tprize = t.prize[rank as usize - 1];
        outcome.final_rank = Some(rank);
        outcome.tournament_prize = tprize;
        // 0x4EE06E: 0x5012E0(tournament prize) — the amount clamped, then added (`st` still
        // borrows the tournaments, so the clamp is spelt out)
        self.money += (tprize as i64).clamp(-999_999_999, 999_999_999);
        if t.is_club() {
            st.completed = true;
            st.completions += 1;
            st.events.clear();
            st.entered = false;
            return outcome;
        }
        if rank > 3 {
            st.events.clear();
            st.entered = false;
            outcome.reset = true;
            return outcome;
        }
        let first = !st.completed;
        st.completed = true;
        st.completions += 1;
        st.events.clear();
        st.entered = false;
        // 0x503BBC…0x503BE8: look the current year up **by equality** in the table at 0x5B8670 and,
        // unless it is the last entry (0x503BCD `cmp eax, 0x5B86B0`), step to the next one. A year
        // that is not in the table — only reachable from a save written elsewhere — stays put.
        if first
            && let Some(i) = YEAR_TABLE.iter().position(|y| *y == self.year)
            && let Some(next) = YEAR_TABLE.get(i + 1)
        {
            self.year = *next;
        }
        let era = t.era();
        let era_done = tables.era_tournaments(era).iter().filter(|x| !x.is_hidden()).all(|x| self.state(x.id).completed);
        if era_done && era == self.era {
            if era == Era::Modern {
                self.evolution_complete = true;
            }
            if let Some(next) = era.next() {
                self.era = next;
            }
            outcome.era_advanced = true;
        }
        outcome
    }

    /// The finale record the launch and the award use: **0x504990(0x504800())** — the hidden
    /// record of the highest completed era ([`completed_era`](Self::completed_era),
    /// [`CareerTables::finale_record`]). The type-10 launch (0x4D5798 → 0x4D59EA → 0x4D5AA3 →
    /// 0x4D58E3 → 0x4D5B53) writes no profile field — the fee path 0x4D58FB, 0x503940 and the
    /// `[0x691E6C]` / `[0x691E7C]` / `[0x5DB768]` / `[0x5DB76C]` dwords are type 4's — so this is
    /// all the original knows about the finale being raced: `Game.GameType` 10 and 0x504800.
    pub fn finale_tournament<'a>(&self, tables: &'a CareerTables) -> Option<&'a Tournament> {
        tables.finale_record(self.completed_era(tables))
    }

    /// Finale race over: **0x4EE17D** — game type 10 and the player's place 1 → `PrizeCars.Car`'s
    /// car, `0x4F4360(0x5048D0(0x504800()))`, appended by 0x502270 (price 0, first paint set);
    /// nothing else is filed, won or lost — no money, no km / win (the type-4 arm 0x4EDFE6), no
    /// tournament state, no era flag. Returns (won, prize car id). (history: `game-history.md` §17.17)
    pub fn record_finale(&mut self, tables: &CareerTables, order: &[usize]) -> Option<(bool, u16)> {
        // the car object is made from 0x4F4360's record, the first one for an unknown id (an
        // empty catalogue, which the game never has, keeps the id)
        let id = self.finale_tournament(tables)?.prize_car;
        let prize = tables.car_or_first(id).map_or(id, |c| c.id);
        let won = order.first() == Some(&0);
        if won {
            self.garage.push(OwnedCar::construct(tables, prize, 0, 0));
        }
        Some((won, prize))
    }
}
