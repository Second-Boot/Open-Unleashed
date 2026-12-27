//! The developer text menu's career pages (`CareerUi`).

use super::*;

impl CareerUi {
    pub fn sprites(&self, f: &BitmapFont, active: Option<u8>) -> Vec<Sprite> {
        if self.factory {
            let mut out = Vec::new();
            self.factory_sprites(f, active, &mut out);
            return out;
        }
        let grey = [0.85, 0.85, 0.85, 1.0];
        let dim = [0.55, 0.55, 0.55, 1.0];
        let sel = |r: u8| {
            if active == Some(r) {
                [1.0, 0.75, 0.1, 1.0]
            } else {
                grey
            }
        };
        let mut out = f.sprites(
            &format!(
                "{}   {}   ${}   GARAGE {}",
                self.tables.strings.text(self.career.era.string_id()),
                self.career.year,
                self.career.money,
                self.career.garage.len()
            ),
            [0.08, 0.20],
            0.04,
            [0.9, 0.9, 1.0, 1.0],
        );
        if self.victory_room
            && let Some(t) = self.career.finale_tournament(&self.tables)
        {
            let car = self
                .tables
                .car_or_first(t.prize_car)
                .map(|c| c.display_name.to_string())
                .unwrap_or_default();
            out.extend(f.sprites(
                &format!(
                    "ERA FINALE  < {} >",
                    self.tables.tournament_title(t).to_string()
                ),
                [0.08, 0.30],
                0.045,
                sel(0),
            ));
            out.extend(f.sprites(
                &format!(
                    "WIN IT IN THE LOANED {car} AND KEEP THE CAR   ({} LAPS)",
                    t.events.first().map(|e| e.laps).unwrap_or(5)
                ),
                [0.12, 0.36],
                0.03,
                dim,
            ));
            out.extend(f.sprites(
                &format!("CAR  < {car} >  (LOANED)"),
                [0.08, 0.54],
                0.045,
                sel(1),
            ));
            out.extend(f.sprites("ENTER RACE   BACKSPACE DECLINE", [0.08, 0.60], 0.035, dim));
            if !self.message.is_empty() {
                out.extend(f.sprites(&self.message, [0.08, 0.66], 0.035, [0.4, 1.0, 0.5, 1.0]));
            }
            return out;
        }
        let list = self.tournaments();
        let Some(t) = self.current() else {
            out.extend(f.sprites("NO TOURNAMENTS", [0.08, 0.30], 0.045, grey));
            return out;
        };
        let st = self.career.state(t.id);
        let status = match self.career.availability(&self.tables, t) {
            // `Tournament.Tournament(TIMESCOMPLETED)`, `trn+0xD3C` (0x506929): the original keeps
            // no final rank (0x503AD0 / 0x503E40)
            Availability::Completed => format!("DONE  {}X", st.completions),
            Availability::Locked => "LOCKED".to_string(),
            Availability::Open if st.entered => {
                format!("EVENT {}/{}", st.events.len() + 1, t.events.len())
            }
            Availability::Open => format!("FEE ${}  {} EVENTS", t.entry_fee, t.events.len()),
        };
        let era_tag = if self.club {
            format!(
                "{} ",
                self.tables
                    .strings
                    .text(t.era().string_id())
                    .replace(" ERA", "")
            )
        } else {
            String::new()
        };
        out.extend(f.sprites(
            &format!(
                "{} {}/{}  < {}{} >",
                if self.club {
                    "CLUB EVENT"
                } else {
                    "TOURNAMENT"
                },
                self.t_idx + 1,
                list.len(),
                era_tag,
                self.tables.tournament_title(t).to_string()
            ),
            [0.08, 0.30],
            0.045,
            sel(0),
        ));
        out.extend(
            f.sprites(
                &format!(
                    "{}   {}",
                    status,
                    self.tables
                        .strings
                        .text(t.restriction_string_id)
                        .to_string()
                ),
                [0.12, 0.36],
                0.03,
                dim,
            ),
        );
        if let Some(e) = self.career.next_event(t).and_then(|i| t.events.get(i)) {
            out.extend(f.sprites(
                &format!(
                    "NEXT: {}   1ST ${}  BONUS ${}",
                    self.tables.track_name(e.track_id).to_string(),
                    e.prize[0],
                    e.bonus
                ),
                [0.12, 0.41],
                0.03,
                dim,
            ));
        }
        if st.entered && !st.completed {
            let standings = self.career.standings(t);
            let pts: Vec<String> = standings
                .iter()
                .take(4)
                .map(|(d, p, ..)| {
                    format!(
                        "{} {}",
                        if *d == 0 {
                            "YOU".to_string()
                        } else {
                            t.opponents
                                .get(d - 1)
                                .map(|o| self.tables.driver_name(o.driver).to_string())
                                .unwrap_or_default()
                        },
                        p
                    )
                })
                .collect();
            out.extend(f.sprites(
                &format!("POINTS: {}", pts.join("  ")),
                [0.12, 0.46],
                0.03,
                dim,
            ));
        }
        let choices = self.car_choices();
        let car_line = match choices.get(self.car_sel.min(choices.len().saturating_sub(1))) {
            Some(CarChoice::Owned(i, _)) => {
                let name = self.career.garage[*i]
                    .record(&self.tables)
                    .map(|c| c.display_name.to_string())
                    .unwrap_or_default();
                let value = self.career.car_value(&self.tables, *i).unwrap_or(0);
                let car = &self.career.garage[*i];
                match (car.offer, car.asking_price) {
                    (Some(o), _) => format!("CAR  < {name} >  OFFER ${o}  (BACKSPACE = ACCEPT)"),
                    (None, Some(a)) => {
                        format!("CAR  < {name} >  LISTED AT ${a}  (BACKSPACE = WITHDRAW)")
                    }
                    (None, None) => {
                        format!("CAR  < {name} >  (GARAGE, VALUE ${value}, BACKSPACE = SELL)")
                    }
                }
            }
            Some(CarChoice::Buy(id, price)) => format!(
                "BUY  < {} >  ${}",
                self.tables
                    .car(*id)
                    .map(|c| c.display_name.to_string())
                    .unwrap_or_default(),
                price
            ),
            Some(CarChoice::Loaned(id)) => format!(
                "CAR  < {} >  (LOANED FOR THE FINALE)",
                self.tables
                    .car(*id)
                    .map(|c| c.display_name.to_string())
                    .unwrap_or_default()
            ),
            None => "NO ELIGIBLE CAR".to_string(),
        };
        out.extend(f.sprites(&car_line, [0.08, 0.54], 0.045, sel(1)));
        let parts = self.part_choices();
        let part_line = match (
            self.selected_garage(),
            parts.get(self.part_sel.min(parts.len().saturating_sub(1))),
        ) {
            (Some(i), Some(p)) => {
                let installed = self.career.garage[i].parts.contains(&p.id);
                let mark = if installed {
                    "  (INSTALLED)".to_string()
                } else if self.basket.contains(&p.id) {
                    "  (IN LIST)".to_string()
                } else {
                    String::new()
                };
                let total = if !self.basket.is_empty() {
                    format!(
                        "   LIST {} = ${}  (BACKSPACE = BUY)",
                        self.basket.len(),
                        self.basket_total()
                    )
                } else {
                    let kinds: Vec<u16> = (1..=10).collect();
                    match self.career.repair_cost(&self.tables, i, &kinds) {
                        0 => String::new(),
                        c => format!("   REPAIR ${c}  (BACKSPACE)"),
                    }
                };
                format!(
                    "PART {}/{}  < {}: {} >  ${}{}{}",
                    self.part_sel + 1,
                    parts.len(),
                    p.kind_name.to_string(),
                    self.tables.strings.text(p.name_string_id).to_string(),
                    self.career.part_buy_price(p),
                    mark,
                    total
                )
            }
            (Some(_), None) => "PART  -  NONE FOR THIS CAR".to_string(),
            (None, _) => "PART  -  (OWNED CARS ONLY)".to_string(),
        };
        out.extend(f.sprites(&part_line, [0.08, 0.60], 0.035, sel(2)));
        if !self.message.is_empty() {
            out.extend(f.sprites(&self.message, [0.08, 0.66], 0.035, [0.4, 1.0, 0.5, 1.0]));
        }
        out
    }
}
