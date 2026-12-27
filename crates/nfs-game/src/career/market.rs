//! The dealer's lists, the used-car market and the offers for the player's cars (`Career`'s buying and selling).

use super::*;

impl Career {
    /// Dealer availability — the test 0x4F3E40 puts every record through before it pushes it onto
    /// the dealer's list `[0x691A00]` (0x4F4240…0x4F428C):
    ///
    /// ```text
    /// 0x4F424B  year <  record+0x1F8 (first model year, signed)  -> only with the cheat flag
    /// 0x4F4256  year >  record+0x202 (last model year, signed)   -> only with the cheat flag
    /// 0x4F426B  record+0x204 == 2 or 3, or record+0x1F4 != 0     -> never
    /// ```
    ///
    /// `year` is the chronicle year 0x5032C0. The cheat flag `[0x691A04]` (set only by the
    /// handler 0x50DD70 → 0x4F4440) is not ported. (history: `game-history.md` §17.7)
    pub fn dealer_lists(&self, c: &CarCatalogEntry) -> bool {
        let y = self.year as i16;
        c.year as i16 <= y && y <= c.year_end as i16 && !matches!(c.dealer_flag_204, 2 | 3) && c.kind == 0
    }

    pub fn dealer_price(&self, c: &CarCatalogEntry) -> u32 {
        c.dealer_price(self.year)
    }

    /// **0x501CF0**, the dealership's `BUYCAR`: the price (0x4EE220) against the money, the garage
    /// against 80, then the new car — its trim the rows chosen at the dealer — and the garage
    /// sorted (0x4F0EE0).
    pub fn buy_car(&mut self, tables: &CareerTables, car_id: u16, paint_set: u8, trim: Trim) -> Result<(), CareerError> {
        let car = tables.car(car_id).ok_or(CareerError::UnknownCar { id: car_id })?;
        let price = self.dealer_price(car) as i64;
        if self.money < price {
            return Err(CareerError::NoMoney { need: price, have: self.money });
        }
        if self.garage.len() >= MAX_OWNED_CARS {
            return Err(CareerError::GarageFull);
        }
        // 0x501EDF…0x501F1D: −price held to ±999 999 999, then added
        self.add_money(-price);
        let mut car = OwnedCar::construct(tables, car_id, paint_set, price as u32);
        car.trim = trim;
        self.garage.push(car);
        self.sort_garage(tables);
        Ok(())
    }

    /// **0x4F0EE0** — the garage's order after a purchase (0x501ED3, 0x502161) or a sale
    /// (0x502255): for each `i`, every later `j` that 0x4EF560 puts first swaps with it. 0x4EF560
    /// is 0x4F1D40 on the two FE cars' records (`+4`): era `+0x1B0`, then class `+0x1AC`, then
    /// first year `+0x1F8`, each ascending. A prize car (0x502270) is appended unsorted.
    pub fn sort_garage(&mut self, tables: &CareerTables) {
        let key = |c: &OwnedCar| c.record(tables).map(|e| (e.era_string_id as i32, e.class_string_id as i32, e.year as i16));
        for i in 0..self.garage.len() {
            for j in i + 1..self.garage.len() {
                if key(&self.garage[j]) < key(&self.garage[i]) {
                    self.garage.swap(i, j);
                }
            }
        }
    }

    /// Current value of garage car `idx` (`0x4F8E50`, CONFIRMED — see [`Career::value_of`]).
    pub fn car_value(&self, tables: &CareerTables, idx: usize) -> Option<i64> {
        self.value_of(tables, self.garage.get(idx)?)
    }

    /// The same figure for any car, garage or market — `0x4F8E50`, read 2026-09-23, **all
    /// integer** after the first step:
    ///
    /// ```text
    /// base  = _ftol(price · curve[year − 1950] · 0.01)                ; 0x4F8E60…0x4F8E73, truncates
    /// m     = (pct_m · base) / −100   pct_m by mileage, 0x5B7C08       ; 0x4F8E9A…0x4F8EB1
    /// d     = (pct_d · base) /  100   pct_d by _ftol(damage %), 0x5B7C48 ; 0x4F8EEE…0x4F8F05
    /// w     = (wins · base) / 100                                      ; 0x4F8F14…0x4F8F3B
    /// value = base + m + d + w + Σ 0x518220(installed) − Σ 0x518220(stock)  ; 0x4F8F24…0x4F8FCC
    /// value < base · 0.05f → _ftol(base · 0.05f)                       ; 0x4F8FCE…0x4F8FF1
    /// ```
    ///
    /// Every division is C's, truncating toward zero. **The mileage arm divides by −100** — its
    /// magic is `0xAE147AE1`, the negation of the damage arm's `0x51EB851F` — while the table
    /// holds 0, −10, −15, −25, −30, so mileage *raises* the value by 10…30 %. That is the
    /// original's arithmetic and it is kept. Each table matches `lo <= x <= hi` over integer
    /// bands and a value outside every band adds nothing. The list subtracted, `car+0x75C`, is the
    /// car's **stock** parts (0x4EE9A0 — `controls.md` §4.169.6, which corrects "spares" here),
    /// each at its own `+0x164`; the installed list holds copies of them too, so an undamaged
    /// stock part in its slot cancels out, a damaged one lowers the value and an upgrade adds its
    /// resale over the stock part's. (history: `game-history.md` §17.8)
    pub fn value_of(&self, tables: &CareerTables, owned: &OwnedCar) -> Option<i64> {
        // the object's own record: price `FECar+0x20C`, the curve below it (0x4F8E60…0x4F8E66)
        let car = owned.record(tables)?;
        let installed: i64 = owned
            .parts
            .iter()
            .filter_map(|id| tables.parts.iter().find(|p| p.id == *id))
            .map(|p| part_resale(p, self.year, owned.part_state.iter().find(|(id, _)| *id == p.id).map(|(_, s)| *s).unwrap_or(p.state as f32)))
            .sum();
        let stock: i64 = owned.stock.iter().filter_map(|(id, s)| tables.parts.iter().find(|p| p.id == *id).map(|p| part_resale(p, self.year, *s))).sum();
        let parts = installed - stock;
        Some(car_value_from(car.price, car.value_pct(self.year), owned.mileage, owned.damage_pct, owned.wins, parts))
    }

    /// **The used-car market.** `0x4F80C0`, run by `0x4F7DB0(year)` after every career race and by
    /// the refresh cheat, walks the whole catalogue `[0x6919F0]` and offers each model with a
    /// probability that depends on its age:
    ///
    /// ```text
    /// 0x4F80FE  skip when record+0x1F8 (model year) >= year - 1     ; nothing under two years old
    /// 0x4F8114  skip when record+0x204 is 2 or 3
    /// 0x4F812C  roll = rand() % 60
    /// 0x4F813A  skip when roll < USED_CAR_RARITY[year - model year]  ; `jb`
    /// 0x4F8153  otherwise generate a car and append it to the market [0x691B88]
    /// 0x4F8171  but first, once the market holds 25, drop the first entry that is not the
    ///           player's own listing (car+0x6A0 == 0)
    /// ```
    ///
    /// The comparison is `jb`, so the table entry is the chance of **not** being offered, in
    /// sixtieths: a seven-to-ten-year-old Porsche (70, 80, 80, 70) never reaches the market and
    /// anything sixteen years old or more (5) nearly always does.
    pub fn refresh_market(&mut self, tables: &CareerTables, rand: &mut impl FnMut() -> u32, crt: &mut impl FnMut() -> u32) {
        for record in &tables.catalog {
            // `[0x6919F0]` is not the raw table: 0x4F3E40 builds it from the records whose
            // `+0x1F4` is **0** — the playable cars, as against the 1 and 2 that go to
            // `[0x6919FC]` and `[0x6919F8]` — and only those whose model file is on disk
            // (0x4F40E6's `sprintf` and 0x4F40F0's open). Without that filter the market fills
            // with `Eden2` and `EAS7`, the scenery records.
            if record.kind != 0 || record.sim.is_empty() {
                continue;
            }
            if record.year as i64 >= self.year as i64 - 1 || matches!(record.dealer_flag_204, 2 | 3) {
                continue;
            }
            let age = (self.year as i64 - record.year as i64).clamp(0, USED_CAR_RARITY.len() as i64 - 1) as usize;
            if rand() % 60 < USED_CAR_RARITY[age] {
                continue;
            }
            let car = self.generate_used_car(tables, record, rand, crt);
            // 0x4F8165…0x4F8174: the count is the **whole** list `[0x691B88]` — the market's own
            // cars and the player's listings, which 0x4F91C0 appends to the same vector — against
            // 25 (`cmp ecx, 0x19 / jb`). At 25 or more, 0x4F817A walks for the first entry whose
            // `car+0x6A0` is 0, a car the game put there, and deletes it; with none (the list all
            // listings) nothing goes. This port keeps the listings in the garage under an asking
            // price, so they are counted there, and the market keeps the list's order, so its
            // first car is the first such entry. (history: `game-history.md` §17.9)
            let listed = self.garage.iter().filter(|c| c.asking_price.is_some()).count();
            if self.market.len() + listed >= USED_CAR_MARKET_MAX && !self.market.is_empty() {
                self.market.remove(0);
            }
            self.market.push(car);
        }
    }

    /// `0x4F7E41`: every market car is re-valued before the market is topped up, so a car that
    /// has sat there through a year change is offered at its new price.
    pub fn reprice_market(&mut self, tables: &CareerTables) {
        for i in 0..self.market.len() {
            if let Some(v) = self.value_of(tables, &self.market[i]) {
                self.market[i].asking_price = Some(v.max(0) as u32);
            }
        }
    }

    /// One market car — `0x4F82C0(record)`. Its appearance first ([`used_car_trim`]), then, in
    /// the original's order, the mileage (0x4F849D, `USED_MILEAGE`), the parts (0x4F84E9 →
    /// 0x4F8590), the wins (0x4F84F3, `USED_WINS`), `+0x6A0 = 0` (a car the game put there — the
    /// port keeps such cars in `Career::market` instead) and the asking price its own value comes
    /// to (0x4F856F → 0x4F8E50, into `+0x68C`).
    ///
    /// Between the wins and the price, 0x4F8545…0x4F856C walks the five damage bands of
    /// 0x5B7C48, calling `0x4EF960(car)` and truncating it against each band's low end, and when
    /// it is not below calls 0x4EF960 again and pops the result (`fstp st(0)`): nothing is
    /// stored, so the loop changes nothing and is not ported.
    ///
    /// The parts' tail is the car's **wear** (0x4F8C69…0x4F8DCB, [`wear_used_car`]): dented body
    /// zones and worn parts, so a market car's condition bars and its price show its past. (The
    /// port read 0x4F8590 only as far as the back-fill until 2026-12-10 and sold every market car
    /// as new.)
    pub fn generate_used_car(&self, tables: &CareerTables, record: &CarCatalogEntry, rand: &mut impl FnMut() -> u32, crt: &mut impl FnMut() -> u32) -> OwnedCar {
        let (paint_set, trim) = used_car_trim(record.paint_sets.len(), record.interior_colours.len(), tables.package_count, rand, crt);
        // 0x4F82C0 builds the car through the constructor 0x4EEBA0, so its stock list is there
        // (0x4EE9A0) before 0x4F8590 clears the installed one
        let mut car = OwnedCar::construct(tables, record.id, paint_set, 0);
        car.trim = trim;
        car.mileage = weighted_band(&USED_MILEAGE, rand).max(0) as u32;
        let fitted = self.generate_used_parts(tables, record, &car.stock, rand);
        car.parts = fitted.iter().map(|(id, _)| *id).collect();
        car.part_state = fitted;
        wear_used_car(tables, &mut car, rand);
        car.damage_pct = car_damage_pct(tables, &car);
        car.wins = weighted_band(&USED_WINS, rand).max(0) as u32;
        car.asking_price = Some(self.value_of(tables, &car).unwrap_or(0).max(0) as u32);
        car
    }

    /// `0x4F8590(car)` — which parts a market car comes with. It clears the installed list, takes
    /// the parts that fit the car (`0x517D10`, this port's [`Career::parts_for`]), rolls a
    /// **percentage** from `USED_PART_PCT` and installs `pct × available / 100` of them, truncated
    /// (0x4F869E), drawn without replacement: `pick = rand() % remaining`, then
    /// `index[pick] = index[--remaining]` (0x4F89AC), whether the pick was kept or dropped.
    ///
    /// A pick is dropped when it duplicates one already installed — the same type name
    /// (`part+0x28`) **and** the same category (`part+0x26`) — or when both are engines: the four
    /// string compares at 0x4F877E, 0x4F87EA, 0x4F8856 and 0x4F88C2 reject every pairing of
    /// `"Engine"` and `"Engine (Standard)"`, so a car never leaves the market with two picked.
    ///
    /// Then the **back-fill**, 0x4F89D7…0x4F8C63: for each part of the stock list `car+0x75C`
    /// in order, a copy of it (its own `+0x164` with it, `rep movsd` at 0x4F8B80) is pushed onto
    /// the installed list unless an installed part fills its slot — the same type name and
    /// category (0x4F8A1E…0x4F8A60), or both named `"Engine"` (0x4F8A66…0x4F8ACC), or both
    /// `"Engine (Standard)"` (0x4F8AD2…0x4F8B38). So a stock `"Engine (Standard)"` goes back on
    /// beside a picked `"Engine"` of the same category. Nothing sorts the list afterwards.
    /// Returns the installed list as `{id, part+0x164}`.
    pub(super) fn generate_used_parts(&self, tables: &CareerTables, record: &CarCatalogEntry, stock: &[(i16, f32)], rand: &mut impl FnMut() -> u32) -> Vec<(i16, f32)> {
        let mut out = self.pick_used_parts(tables, record, rand);
        let named = |id: i16| tables.parts.iter().find(|p| p.id == id);
        for (sid, sstate) in stock {
            let Some(s) = named(*sid) else { continue };
            let filled = out.iter().filter_map(|(id, _)| named(*id)).any(|p| {
                (p.kind_name == s.kind_name && p.kind == s.kind)
                    || (s.kind_name == "Engine" && p.kind_name == "Engine")
                    || (s.kind_name == "Engine (Standard)" && p.kind_name == "Engine (Standard)")
            });
            if !filled {
                out.push((*sid, *sstate));
            }
        }
        out
    }

    /// 0x4F8590's random picks (0x4F85F7…0x4F89D4), each a copy of a table record with its
    /// `+0x164`.
    pub(super) fn pick_used_parts(&self, tables: &CareerTables, record: &CarCatalogEntry, rand: &mut impl FnMut() -> u32) -> Vec<(i16, f32)> {
        let avail = self.parts_for(tables, record);
        // 0x4F8648 draws the share before it looks at the count: a car nothing fits still takes
        // the draw, then 0x4F86A7 leaves with nothing picked
        let pct = weighted_band(&USED_PART_PCT, rand).max(0);
        if avail.is_empty() {
            return Vec::new();
        }
        let want = (pct as f64 * avail.len() as f64 * 0.01) as usize;
        let mut index: Vec<usize> = (0..avail.len()).collect();
        let mut remaining = avail.len();
        let mut out: Vec<(i16, f32)> = Vec::new();
        let engine = |n: &str| n == "Engine" || n == "Engine (Standard)";
        for _ in 0..want {
            let pick = if remaining == 0 { 0 } else { rand() as usize % remaining };
            let cand = avail[index[pick]];
            let clash = out.iter().filter_map(|(id, _)| avail.iter().find(|p| p.id == *id)).any(|p| {
                (p.kind_name == cand.kind_name && p.kind == cand.kind) || (engine(&p.kind_name) && engine(&cand.kind_name))
            });
            if !clash {
                out.push((cand.id, cand.state as f32));
            }
            if remaining > 0 {
                remaining -= 1;
                index[pick] = index[remaining];
            }
        }
        out
    }

    /// `0x501F40`: buy market car `idx` at its asking price. The car joins the garage exactly as it
    /// stands, mileage, wins, parts and all.
    pub fn buy_used_car(&mut self, tables: &CareerTables, idx: usize) -> Result<(), CareerError> {
        let car = self.market.get(idx).ok_or(CareerError::UnknownCar { id: 0 })?;
        let price = car.asking_price.unwrap_or(0) as i64;
        if self.money < price {
            return Err(CareerError::NoMoney { need: price, have: self.money });
        }
        if self.garage.len() >= MAX_OWNED_CARS {
            return Err(CareerError::GarageFull);
        }
        let mut car = self.market.remove(idx);
        // 0x501FE5…0x502023: −ask held to ±999 999 999, then added
        self.add_money(-price);
        car.purchase_price = price as u32;
        car.asking_price = None;
        car.offer = None;
        self.garage.push(car);
        self.sort_garage(tables);
        Ok(())
    }

    /// `SELLCAR` / `0x4F91C0(car, ask)`: list garage car `idx` on the used-car market at `ask`
    /// (`car+0x68C`, `+0x691 = 1`); the car stays owned until an offer is accepted. The original
    /// refuses to list a car when fewer than two remain (0x50FCB0).
    pub fn list_for_sale(&mut self, idx: usize, ask: u32) -> Result<(), CareerError> {
        // 0x50FCB0: the owned cars (0x501AC0) **minus the ones already listed** (0x4F93C0, the
        // used-car list filtered on `+0x6A0`) must be at least 2 (`cmp esi, 2 / jge`), else
        // one-button `FEStrings` 60 (0x50FCF6 `push 0x3C`; the 0x2BE beside it is the "ok" label). A listed car stays in the garage, so with two cars one can be listed
        // and not the other. CONFIRMED.
        let listed = self.garage.iter().filter(|c| c.asking_price.is_some()).count();
        if self.garage.len().saturating_sub(listed) < 2 {
            return Err(CareerError::LastCar);
        }
        let car = self.garage.get_mut(idx).ok_or(CareerError::UnknownCar { id: 0 })?;
        car.asking_price = Some(ask);
        car.offer = None;
        Ok(())
    }

    /// `ID_REMOVEFMBUTTON`: take the car off the market.
    pub fn withdraw_from_sale(&mut self, idx: usize) {
        if let Some(c) = self.garage.get_mut(idx) {
            c.asking_price = None;
            c.offer = None;
        }
    }

    /// `0x502190(car)`: accept the standing offer — the money is paid and the car leaves the garage.
    /// The payment is 0x5012E0's inline twin (0x5021DE…0x502226): the **amount** `car+0x694` is
    /// held to ±999 999 999 and then added to `[0x691D90]`; the sum is not clamped.
    /// (history: `game-history.md` §17.13)
    pub fn accept_offer(&mut self, tables: &CareerTables, idx: usize) -> Result<i64, CareerError> {
        let car = self.garage.get(idx).ok_or(CareerError::UnknownCar { id: 0 })?;
        let offer = car.offer.ok_or(CareerError::NoOffer)? as i64;
        self.add_money(offer);
        self.garage.remove(idx);
        self.sort_garage(tables);
        Ok(offer)
    }

    /// **0x4F9720(car)** — the "no" to an offer (807): the offer flag `+0x692` and amount `+0x694`
    /// are cleared; the car stays listed.
    pub fn decline_offer(&mut self, idx: usize) {
        if let Some(c) = self.garage.get_mut(idx) {
            c.offer = None;
        }
    }

    /// The first garage car with a standing offer — what 0x4F9570's list gives the pre-race
    /// screen's tick (0x505FCE), which asks about one at a time.
    pub fn pending_offer(&self) -> Option<usize> {
        self.garage.iter().position(|c| c.offer.is_some())
    }

    /// **0x503E40(id)** — forfeit: the tournament's event records are cleared
    /// (0x503E83…0x503E9B), the same as 0x504BD0 does to a part-way one, so it starts over and
    /// pays its fee again.
    pub fn forfeit(&mut self, id: i16) {
        if let Some(st) = self.tournaments.get_mut(&id) {
            st.events.clear();
            st.entered = false;
        }
    }

    /// `0x4F7E90`, run first by `0x4F7DB0` after every career race: every car on the used-car
    /// list — the player's listings **and** the market's own cars — is scored and may get an
    /// offer. Read 2026-09-23, CONFIRMED:
    ///
    /// ```text
    /// score = _ftol((value − ask)·100.0/value) − _ftol(damage %) + 100
    ///       + mileage_score(age, km) + wins/5                      ; 0x4F7ED8…0x4F7FC1
    /// bracket 0x5B7D88 → (pct, immediate); no bracket → immediate  ; 0x4F7FC3…0x4F7FE5
    /// immediate: offer = clamp(min(ask, value + _ftol((rand%601 − 300)·1e-4f·value)), ≥ 0)
    /// otherwise: rand%100 < pct → the player's car is offered its asking price,
    ///                             a market car is bought by someone else (`+0x690`)
    /// ```
    ///
    /// Nothing is skipped for already holding an offer: an immediate offer is re-drawn after every
    /// race, and a failed roll leaves the old one in place. `0x4F7DB0` then deletes every market
    /// car so bought (0x4F7DE0…0x4F7E3F) before re-pricing the rest. The original draws from the
    /// front end's generator 0x538040 it has just seeded from the clock (0x5A17EB, 0x538110);
    /// `CareerUi::market_tick` hands that stream in.
    pub fn generate_offers(&mut self, tables: &CareerTables, rand: &mut impl FnMut() -> u32) {
        let year = self.year;
        let decide = |this: &Self, car: &OwnedCar, rand: &mut dyn FnMut() -> u32| -> Option<Offer> {
            let ask = car.asking_price? as i64;
            let value = this.value_of(tables, car)?;
            if value <= 0 {
                return None;
            }
            let model_year = car.record(tables).map(|c| c.year).unwrap_or(year);
            let age = year as i64 - model_year as i64;
            let ratio = ((value - ask) as f64 * 100.0 / value as f64) as i64;
            let score = ratio - car.damage_pct as i64 + 100 + mileage_score(age, car.mileage) + (car.wins / 5) as i64;
            let bracket = OFFER_BRACKETS.iter().rev().find(|(lo, hi, _, _)| (*lo..=*hi).contains(&score));
            let (pct, immediate) = bracket.map_or((0, true), |(_, _, p, i)| (*p, *i));
            Some(if immediate {
                let jitter = (((rand() % 601) as f64 - 300.0) * 1e-4f32 as f64 * value as f64) as i64;
                Offer::Now(ask.min(value + jitter).max(0) as u32)
            } else if ((rand() % 100) as i64) < pct {
                Offer::Taken(ask as u32)
            } else {
                Offer::None
            })
        };
        for idx in 0..self.garage.len() {
            match decide(self, &self.garage[idx], rand) {
                Some(Offer::Now(o)) | Some(Offer::Taken(o)) => self.garage[idx].offer = Some(o),
                _ => {}
            }
        }
        let mut gone = Vec::new();
        for idx in 0..self.market.len() {
            if let Some(Offer::Taken(_)) = decide(self, &self.market[idx], rand) {
                gone.push(idx);
            }
        }
        for idx in gone.into_iter().rev() {
            self.market.remove(idx);
        }
    }
}
