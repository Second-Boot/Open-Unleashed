//! The garage of the text view: the cars, the parts' basket, the repairs (`CareerUi`).

use super::*;

impl CareerUi {
    pub fn car_choices(&self) -> Vec<CarChoice> {
        if self.victory_room {
            return self
                .career
                .finale_tournament(&self.tables)
                .map(|t| vec![CarChoice::Loaned(t.prize_car)])
                .unwrap_or_default();
        }
        let Some(t) = self.current() else {
            return Vec::new();
        };
        let mut v: Vec<CarChoice> = self
            .career
            .eligible_garage(t)
            .into_iter()
            .map(|i| CarChoice::Owned(i, self.career.garage[i].car_id))
            .collect();
        for c in self.career.eligible_catalog(&self.tables, t) {
            v.push(CarChoice::Buy(c.id, self.career.dealer_price(c)));
        }
        v
    }

    /// Repair every category of the selected car (the `QUICKFIX` screen's OVERALL row).
    pub fn repair_all(&mut self) {
        let Some(i) = self.selected_garage() else {
            self.message = "SELECT AN OWNED CAR FIRST".into();
            return;
        };
        let kinds: Vec<u16> = (1..=10).collect();
        let cost = self.career.repair_cost(&self.tables, i, &kinds);
        if cost == 0 {
            self.message = "NOTHING TO REPAIR".into();
            return;
        }
        // 0x50F232: the repair total above the money -> one-button 809
        if self.career.money < cost {
            self.dialog = Some((809, false));
            return;
        }
        match self.career.repair(&self.tables, i, nfs_game::career::QuickFix::Overall) {
            Ok(paid) => {
                self.message = format!("REPAIRED FOR ${paid}");
            }
            Err(e) => self.message = e.to_string().to_uppercase(),
        }
    }

    /// The parts in the basket, in the order they were added.
    pub fn basket_parts(&self) -> Vec<&Part> {
        self.basket
            .iter()
            .filter_map(|id| self.tables.parts.iter().find(|p| p.id == *id))
            .collect()
    }

    /// `Parts.ShoppingList(TOTAL)`.
    pub fn basket_total(&self) -> i64 {
        self.basket_parts().iter().map(|p| self.career.part_buy_price(p)).sum()
    }

    /// Pay for the basket and install everything in it, in order. Stops at the first part that
    /// cannot be bought (no money, not eligible) and leaves the rest in the basket.
    pub fn buy_basket(&mut self) {
        let Some(i) = self.selected_garage() else {
            self.message = "SELECT AN OWNED CAR FIRST".into();
            return;
        };
        if self.basket.is_empty() {
            // an empty transaction list on the parts row means the other thing this shop does
            self.repair_all();
            return;
        }
        // 0x517630: the whole list's `TOTAL` against the money first — above it, one-button 810
        // and nothing is bought (the port used to buy part by part until the money ran out)
        if self.basket_total() > self.career.money {
            self.dialog = Some((810, false));
            return;
        }
        let mut bought = 0;
        let mut spent = 0i64;
        while let Some(id) = self.basket.first().copied() {
            let price = self
                .tables
                .parts
                .iter()
                .find(|p| p.id == id)
                .map(|p| self.career.part_buy_price(p))
                .unwrap_or(0);
            match self.career.buy_part(&self.tables, i, id) {
                Ok(()) => {
                    self.basket.remove(0);
                    bought += 1;
                    spent += price;
                }
                Err(e) => {
                    self.message = e.to_string().to_uppercase();
                    break;
                }
            }
        }
        if bought > 0 {
            self.message = format!(
                "INSTALLED {bought} PART{}  (${spent})",
                if bought == 1 { "" } else { "S" }
            );
        }
    }

    /// Backspace / East button: decline the finale on offer (`victory_room`), or sell the selected garage car.
    pub fn back(&mut self) {
        if self.victory_room {
            // `DECLINE` leaves the screen (0x506B40…0x506CB0); nothing is filed
            self.victory_room = false;
            self.message = "FINALE DECLINED".into();
            return;
        }
        if self.row == 2 {
            self.buy_basket();
            return;
        }
        // used-car market (career.md §10.5): list the car, withdraw it, or accept a standing offer.
        // The original asks for the asking price in an entry box; this port lists at the car's current
        // value (UI choice — the offer rules themselves are the original's).
        if self.row == 1
            && let Some(i) = self.selected_garage()
        {
            let name = self.career.garage[i]
                .record(&self.tables)
                .map(|c| c.display_name.to_string())
                .unwrap_or_default();
            let car = &self.career.garage[i];
            if car.offer.is_some() {
                match self.career.accept_offer(&self.tables, i) {
                    Ok(v) => {
                        self.message = format!("SOLD {name} FOR ${v}");
                        self.car_sel = 0;
                    }
                    Err(e) => self.message = e.to_string().to_uppercase(),
                }
            } else if car.asking_price.is_some() {
                self.career.withdraw_from_sale(i);
                self.message = format!("{name} TAKEN OFF THE MARKET");
            } else {
                let ask = self.career.car_value(&self.tables, i).unwrap_or(0).max(0) as u32;
                match self.career.list_for_sale(i, ask) {
                    Ok(()) => {
                        self.message =
                            format!("{name} LISTED AT ${ask}   (OFFERS COME IN AFTER A RACE)");
                    }
                    // 0x50FCF1: `push 0x2BE` (the "ok" label, 702) / `push 0x3C` (the text, 60)
                    Err(nfs_game::career::CareerError::LastCar) => self.dialog = Some((60, false)),
                    Err(e) => self.message = e.to_string().to_uppercase(),
                }
            }
        }
    }

    /// Garage index of the selected car, if it is an owned car.
    pub(super) fn selected_garage(&self) -> Option<usize> {
        match self.car_choices().get(self.car_sel) {
            Some(CarChoice::Owned(i, _)) => Some(*i),
            _ => None,
        }
    }

    /// Parts on offer for the selected garage car.
    pub fn part_choices(&self) -> Vec<&Part> {
        let Some(i) = self.selected_garage() else {
            return Vec::new();
        };
        let Some(car) = self.career.garage[i].record(&self.tables) else {
            return Vec::new();
        };
        self.career.parts_for(&self.tables, car)
    }
}
