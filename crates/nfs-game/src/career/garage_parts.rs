//! The wear of the parts, the repairs and the parts shop (`Career`'s garage work).

use super::*;

impl Career {
    /// Put the damage a race left on the car away with it — the race-over fold 0x493CF0 with its
    /// second argument 0 (`modes.md`, `physics.md` §10, CONFIRMED) and the front end's 0x4EDD40
    /// (from 0x4EDD00 for `[0x690AD4] == 4`), read to the instruction 2026-09-27:
    ///
    /// ```text
    /// race start  0x493CF0(car, 1), 0x41088B:  s = carried − scale·mean(Z0)     (no clamp)
    /// race over   0x493CF0(car, 0), 0x416D31:  s = min(s + scale·mean(Z1), 100); car+0xC48+4i = s
    /// FE          0x4EDD40:  zones = Z1 (record +0x1C4 → FE car +0x6A8);
    ///             part+0x164 = s > 0 ? s : 0 (0x4EDDCF…0x4EDDE8, by the record's part id +0x124);
    ///             body part (0x4F0400) +0x164 = f32(Σ Z1 · 0.1f) (0x4EDD86, 0x4EDD8B, 0x4EDE0B)
    /// ```
    ///
    /// for every part of type 1…10 (0x493D0D…0x493D1A), `scale = 1.5 − 0.005·condition`, `mean`
    /// over the part's own mask (divided only when more than one zone), `carried` the saved
    /// `+0x164` (`.PARTDAMAGE`) and `Z0` the zones the car was launched with (`.DAMAGEZONES`, the
    /// car's own `owned.damage` for a type the launch carries, 0x4EF41B…0x4EF45E). So a part gains
    /// `scale·(mean(Z1) − mean(Z0))` — this race's dents — and racing a dented car again without a
    /// scratch leaves it as it was. (history: `game-history.md` §17.10)
    /// The automatic replay's second fold (0x416D31 again, from
    /// the playback's `Race_finalize(2)`) starts from the same `carried` and `Z0` — `Car_raceInit`
    /// reloads them at every pass — so `zones` is simply the last record's `+0xC98`.
    ///
    /// A part of another type is not folded, and 0x4EDD40 hands it its `car+0xC48` slot all the
    /// same — which holds **0**: the slots' only writers are `Cars_create`'s `rep stosd` over the
    /// whole 0x1254-byte car (0x4111B9, the race load 0x414DB0 → 0x414E68, every launch) and the
    /// fold's own `mov [ebx+0x4E0]` (0x493DAE, types 1…10 only; `.text` scanned for `+0xC48`,
    /// `+0x4E0`, `+0xAD4` and `+0x174`, 2026-09-27). So such a part comes back at 0 (the `else 0`
    /// arm). No shipped part has such a type (`nfs5.prt`: types 1…10 only), so this is for the
    /// rule's sake. (history: `game-history.md` §17.11) 0x4EDD40's inner
    /// loop runs over the installed-part **count** of record slots (`mov edi, edx`, 0x4EDDBC), not
    /// twenty; the race car's slots are filled in the installed order (0x49C5F1), so every
    /// installed part finds its own.
    pub fn record_damage(&mut self, tables: &CareerTables, idx: usize, zones: [f32; 10]) {
        let Some(owned) = self.garage.get(idx) else { return };
        let start = owned.damage;
        let ids = owned.parts.clone();
        let mean = |z: &[f32; 10], mask: &[bool; 10]| {
            let n = mask.iter().filter(|b| **b).count();
            let sum: f32 = z.iter().zip(mask.iter()).filter(|(_, m)| **m).map(|(d, _)| *d).sum();
            if n > 1 { sum / n as f32 } else { sum }
        };
        let mut folded: Vec<(i16, f32)> = Vec::new();
        let mut body = None;
        for id in &ids {
            let Some(p) = tables.parts.iter().find(|p| p.id == *id) else { continue };
            if is_body_part(p) && body.is_none() {
                body = Some(p.id);
            }
            if !(1..=10).contains(&p.kind) {
                // 0x4EDDE2: its `car+0xC48` slot is Cars_create's 0 (0x4111B9), not above 0
                folded.push((p.id, 0.0));
                continue;
            }
            let mask = p.zone_mask.map(|b| b != 0);
            let carried = owned.part_state.iter().find(|(pid, _)| *pid == p.id).map(|(_, s)| *s).unwrap_or(p.state as f32);
            let mut part = nfs_physics::specs::InstalledPart::new(p.kind, mask, p.condition, carried);
            part.unfold(mean(&start, &mask));
            let s = (mean(&zones, &mask) * part.scale + part.state).min(100.0);
            folded.push((p.id, if s > 0.0 { s } else { 0.0 }));
        }
        let body_state = (zones.iter().map(|z| *z as f64).sum::<f64>() * 0.1f32 as f64) as f32;
        let Some(owned) = self.garage.get_mut(idx) else { return };
        owned.damage = zones;
        if let Some(b) = body {
            folded.push((b, body_state));
        }
        for (id, s) in folded {
            match owned.part_state.iter_mut().find(|(pid, _)| *pid == id) {
                Some((_, v)) => *v = s,
                None => owned.part_state.push((id, s)),
            }
        }
        owned.damage_pct = car_damage_pct(tables, owned);
    }

    /// `part+0x164` — how damaged one installed part is, as the percentage the two damage lists
    /// print (`"%d %"` at 0x516EF6). A part the car has never raced keeps the table's own `state`.
    pub fn part_damage(&self, idx: usize, part: &career::Part) -> f32 {
        self.garage
            .get(idx)
            .and_then(|o| o.part_state.iter().find(|(id, _)| *id == part.id).map(|(_, s)| *s))
            .unwrap_or(part.state as f32)
    }

    /// What the `QUICKFIX` screen charges to repair one part category (`RepairCost` 0x518880,
    /// CONFIRMED): per installed part of that category, `aged price × (int)(2 × state) / 100`.
    pub fn repair_cost(&self, tables: &CareerTables, idx: usize, kinds: &[u16]) -> i64 {
        let Some(owned) = self.garage.get(idx) else { return 0 };
        owned
            .parts
            .iter()
            .filter_map(|id| tables.parts.iter().find(|p| p.id == *id))
            .filter(|p| kinds.contains(&p.kind))
            .map(|p| {
                let state = owned.part_state.iter().find(|(id, _)| *id == p.id).map(|(_, s)| *s).unwrap_or(p.state as f32);
                part_aged_price(p, self.year) * (2.0 * state) as i64 / 100
            })
            .sum()
    }

    /// Carry out one ticked `QUICKFIX` box — its fix function, called by 0x50F110 after the money
    /// check (0x50F232, the ticked boxes' costs summed against the money, `jge` goes on; the
    /// caller does that). Read 2026-09-26:
    ///
    /// ```text
    /// 0x4F0490…0x4F0700  QuickFix::Kinds — 0x5189F0 on every installed part (+0x758) of the
    ///                    box's categories (0x4F0620, BODYWORK, walks 6 and then 7)
    /// 0x4F0750           QuickFix::Body (COSMETIC) — ten times: zone k (FECar+0x6A8+4k) = 0,
    ///                    then 0x5189F0 on the first installed part of category 10 named "Body"
    /// 0x4F0830           QuickFix::Overall — 0x5189F0 on every installed part, then 0x4F0750's loop
    /// 0x5189F0(part)     cb(aged · _ftol(2·part+0x164) / −100) through 0x5012E0; part+0x164 = 0
    /// ```
    ///
    /// So each part pays at the damage it has **then** — a part a box before already fixed pays
    /// nothing — and the body zones are cleared only by COSMETIC and OVERALL, all ten of them.
    /// COSMETIC fixes the one `"Body"` part although its cost (0x4EFF20) counts every category-10
    /// part, rims and roof too. Returns what was spent. (history: `game-history.md` §17.12)
    ///
    /// Gap: a car with no `"Body"` part would hand 0x5189F0 a null part (0x4F07E7 `xor esi,
    /// esi`), which reads `[0+0x46]`; every shipped car has one, and the port skips it.
    pub fn repair(&mut self, tables: &CareerTables, idx: usize, fix: QuickFix) -> Result<i64, CareerError> {
        let owned = self.garage.get(idx).ok_or(CareerError::UnknownCar { id: 0 })?;
        let parts: Vec<&Part> = owned.parts.iter().filter_map(|id| tables.parts.iter().find(|p| p.id == *id)).collect();
        let body = parts.iter().find(|p| is_body_part(p)).map(|p| p.id);
        let mut order: Vec<i16> = match fix {
            QuickFix::Kinds(kinds) => kinds.iter().flat_map(|k| parts.iter().filter(move |p| p.kind == *k).map(|p| p.id)).collect(),
            QuickFix::Body => Vec::new(),
            QuickFix::Overall => parts.iter().map(|p| p.id).collect(),
        };
        let zones = matches!(fix, QuickFix::Body | QuickFix::Overall);
        if zones {
            // the ten passes of 0x4F0750's loop each fix the body part; after the first it is at 0
            order.extend(body);
        }
        let mut spent = 0;
        for id in order {
            let Some(p) = tables.parts.iter().find(|p| p.id == id) else { continue };
            let owned = &mut self.garage[idx];
            let state = owned.part_state.iter().find(|(pid, _)| *pid == id).map(|(_, s)| *s).unwrap_or(p.state as f32);
            let cost = part_repair_cost(p, self.year, state);
            match owned.part_state.iter_mut().find(|(pid, _)| *pid == id) {
                Some((_, s)) => *s = 0.0,
                None => owned.part_state.push((id, 0.0)),
            }
            self.add_money(-cost);
            spent += cost;
        }
        let owned = &mut self.garage[idx];
        if zones {
            owned.damage = [0.0; 10];
        }
        owned.damage_pct = car_damage_pct(tables, owned);
        Ok(spent)
    }

    /// The parts shop's first section — **`0x517D10(vec, car, year)`**, which `Parts.AllParts`'s
    /// refresh 0x5153E8 calls with the car `OwnedCars.Car` is on and the chronicle year (0x5032C0).
    /// CONFIRMED, read 2026-09-25:
    ///
    /// ```text
    /// 0x517D58  for each id in the car's compatible list (FECar+0x332 count, +0x334 ids,
    ///           i.e. record +0x32E / +0x330)
    /// 0x517D87    for each nfs5.prt record (0x49C440 count, 0x49C450 base, stride 0x168)
    /// 0x517D93      id matches, and part+0x46 (year) <= year      ; `jg` skips a newer part
    /// 0x517DB3      and not category 10 with type name "Body"     ; strcmp with 0x5DA748
    /// 0x517DF7      -> push
    /// 0x517F05  exchange sort: swap i, j when 0x49C350(v[j], v[i])
    /// ```
    ///
    /// `0x49C350` is the parts' order: category `+0x26`, then price `+0x5C`, then id `+0`, each
    /// ascending and signed ([`part_less`]). (history: `game-history.md` §17.14)
    pub fn parts_for<'a>(&self, tables: &'a CareerTables, car: &CarCatalogEntry) -> Vec<&'a Part> {
        let mut v: Vec<&Part> = Vec::new();
        for id in &car.compatible_parts {
            for p in &tables.parts {
                if p.id == *id && p.year as i16 <= self.year as i16 && !is_body_part(p) {
                    v.push(p);
                }
            }
        }
        for i in 0..v.len() {
            for j in i + 1..v.len() {
                if part_less(v[j], v[i]) {
                    v.swap(i, j);
                }
            }
        }
        v
    }

    /// Installed parts of garage car `idx`.
    pub fn installed_parts<'a>(&self, tables: &'a CareerTables, idx: usize) -> Vec<&'a Part> {
        self.garage.get(idx).map(|c| c.parts.iter().filter_map(|id| tables.parts.iter().find(|p| p.id == *id)).collect()).unwrap_or_default()
    }

    /// What the parts shop charges for `p` — **`0x5181C0(part, year)`**, the aged price
    /// `price + price·Σ PART_AGE_PCT[0..year − part.year] / 100` in the chronicle year
    /// (0x5032C0). CONFIRMED: the shop list shows it for a part to buy (0x51590A) and the
    /// `Parts.ShoppingList(TOTAL)` accessor 0x516480 subtracts it per part to buy (0x516578) while
    /// adding `0x518220` per part to sell. The port used to charge the bare `part+0x5C`.
    pub fn part_buy_price(&self, p: &Part) -> i64 {
        part_aged_price(p, self.year)
    }

    /// Buy and install `part_id` on garage car `idx` — the port's one-row parts flow
    /// (`career_ui`), which the original splits in two: the shop's buy 0x5183C0
    /// ([`Career::buy_spare`], the aged price into the inventory) and `INSTALLPART` 0x518510
    /// ([`Career::install_spare`]), which moves the part it replaces — a stock part included —
    /// into the inventory. (history: `game-history.md` §17.15)
    pub fn buy_part(&mut self, tables: &CareerTables, idx: usize, part_id: i16) -> Result<(), CareerError> {
        let part = tables.parts.iter().find(|p| p.id == part_id).ok_or(CareerError::UnknownPart { id: part_id })?;
        let car = self.garage.get(idx).and_then(|c| c.record(tables)).ok_or(CareerError::UnknownCar { id: 0 })?;
        if part_family(car) != Some(part.family.as_str()) {
            return Err(CareerError::PartMismatch { id: part_id });
        }
        let price = self.part_buy_price(part);
        if self.money < price {
            return Err(CareerError::NoMoney { need: price, have: self.money });
        }
        self.buy_spare(tables, part_id)?;
        let spare = self.spares.len() - 1;
        self.install_spare(tables, idx, spare);
        Ok(())
    }
}
