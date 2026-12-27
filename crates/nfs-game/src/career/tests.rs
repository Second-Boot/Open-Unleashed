use super::*;
use nfs_formats::career::TournamentEvent;

fn tournament(id: i16, events: usize, hidden: bool) -> Tournament {
    Tournament {
        id,
        kind: TournamentKind::Era(Era::Classic),
        start_year: 1950,
        unlock_tracks: vec![],
        name_string_id: 0,
        title_string_id: 0,
        description_string_id: 0,
        restriction_string_id: 0,
        eligible_cars: vec![76],
        entry_fee: 500,
        traffic_level: 0,
        knockout: false,
        visibility: if hidden { 2 } else { 0 },
        difficulty_level: 0,
        flags: [0; 4],
        prize: [5000, 4000, 3000, 2000, 1000, 0, 0, 0],
        prize_car: 168,
        unknown_110: 0,
        custom_traffic: None,
        opponents: vec![],
        events: (0..events).map(|_| TournamentEvent { track_id: 8, laps: 1, backwards: false, direction_flag: 0, prize: [1000, 800, 600, 400, 200, 0, 0, 0], bonus: 400, difficulty: 0.5 }).collect(),
    }
}

/// 0x504A70 reads the profile's table once one is loaded, the shipped list otherwise.
#[test]
fn eligibility_reads_the_saved_table_first() {
    let t = tournament(3, 1, false);
    let mut c = Career::default();
    assert_eq!(c.eligible_ids(&t), &[76]);
    c.saved_eligible.insert(3, vec![76, 224]);
    assert_eq!(c.eligible_ids(&t), &[76, 224]);
}

/// 0x4F4360: an id the catalogue lacks answers its first record (0x4F438E).
#[test]
fn an_unknown_car_id_answers_the_first_record() {
    let mut tables = CareerTables { raw: Default::default(), tracks: vec![], tournaments: vec![], parts: vec![], personalities: vec![], missions: vec![], strings: Default::default(), catalog: vec![], package_count: 0 };
    assert!(tables.car_or_first(5).is_none());
    let mut raw = vec![0u8; 2 * nfs_formats::fedata::CAR_RECORD_SIZE];
    raw[0..2].copy_from_slice(&10u16.to_le_bytes());
    raw[nfs_formats::fedata::CAR_RECORD_SIZE..][..2].copy_from_slice(&20u16.to_le_bytes());
    tables.catalog = nfs_formats::fedata::parse_car_catalog(&raw).unwrap();
    assert_eq!(tables.car_or_first(20).map(|c| c.id), Some(20));
    assert_eq!(tables.car_or_first(999).map(|c| c.id), Some(10));
}

/// A visible record of `era` nobody has completed: 0x504800 takes an era with no visible
/// record as completed (its flag starts at 1), so a test of the finale needs the later eras.
fn open_in(id: i16, era: Era) -> Tournament {
    Tournament { kind: TournamentKind::Era(era), ..tournament(id, 1, false) }
}

fn tables(ts: Vec<Tournament>) -> CareerTables {
    CareerTables { raw: Default::default(), tracks: vec![], tournaments: ts, parts: vec![], personalities: vec![], missions: vec![], strings: Strings::default(), catalog: vec![], package_count: 0 }
}

/// 0x4ECAFD…0x4ECB5B: the last race is the one undone event; the end of the era also needs it
/// to be the era's only open tournament, never completed before.
#[test]
fn last_race_and_end_of_era_flags() {
    let a = tournament(1, 2, false);
    let b = tournament(2, 2, false);
    let tables = tables(vec![a.clone(), b.clone()]);
    let mut c = Career::default();
    let r = EventResult { position: 1, prize: 0, bonus: 0, points: [0; 8], earned: [0; 8], times: [0; 8], event: None };
    assert_eq!(c.tournament_flags(&tables, &a), (false, false), "two events to go");
    c.tournaments.entry(1).or_default().events.push(r.clone());
    assert_eq!(c.tournament_flags(&tables, &a), (true, false), "b is still open");
    c.tournaments.entry(2).or_default().completed = true;
    assert_eq!(c.tournament_flags(&tables, &a), (true, true), "a is the era's last");
    c.tournaments.entry(1).or_default().completions = 1;
    assert_eq!(c.tournament_flags(&tables, &a), (true, false), "won before: not the era's end");
}

/// `HTournamentStandings` shows the table with this event in it, before the front end files
/// the result — and building it changes nothing.
#[test]
fn standings_after_the_race_include_it_without_recording_it() {
    let t = tournament(1, 2, false);
    let c = Career::default();
    let st = c.standings_after(&t, 0, &[2, 0, 1, 3, 4, 5, 6, 7], &[6400; 8], &[true; 8]);
    assert_eq!(st[0].0, 2, "the winner leads");
    assert_eq!((st[1].0, st[1].1, st[1].2), (0, 7, 800 + 200));
    assert!(c.state(1).events.is_empty(), "nothing recorded");
}

/// `HWinnings` (0x436990): one row pair per event with money in it, the tournament prize of the
/// player's place only on the last race, and the total with this race and that prize in it;
/// the standings' WINNINGS column carries the same prize (0x431B80).
#[test]
fn winnings_panel_lists_the_events_and_the_last_race_prize() {
    let t = tournament(1, 2, false);
    let mut c = Career::default();
    let order = [2, 0, 1, 3, 4, 5, 6, 7];
    let w = c.winnings_after(&EventFinish { t: &t, event: 0, order: &order, times: &[6400; 8], clean: &[true; 8] }, 8, false);
    assert_eq!(w, Winnings { events: vec![(1, 800, 200)], tournament_bonus: None, total: 1000, completed: 1 });
    let r = Career::event_result(&t, 0, &order, &[6400; 8], &[true; 8]);
    c.tournaments.entry(1).or_default().events.push(r);
    let mut dirty = [true; 8];
    dirty[0] = false;
    let w = c.winnings_after(&EventFinish { t: &t, event: 1, order: &[0, 1, 2, 3, 4, 5, 6, 7], times: &[6400; 8], clean: &dirty }, 8, true);
    let page = c.standings_page(&EventFinish { t: &t, event: 1, order: &[0, 1, 2, 3, 4, 5, 6, 7], times: &[6400; 8], clean: &dirty }, 8, true);
    let row = page.iter().position(|(d, ..)| *d == 0).unwrap();
    assert_eq!(w.events, vec![(1, 800, 200), (2, 1000, 0)], "a dirty win keeps no bonus");
    assert_eq!(w.tournament_bonus, Some(t.prize[row]));
    assert_eq!(w.total, 800 + 200 + 1000 + t.prize[row]);
    assert_eq!(page[row].2, w.total);
    assert_eq!(w.completed, 2);
    // a slot with nothing in it is skipped and the next row takes its number (0x436BA8)
    let mut c = Career::default();
    let last = [1, 2, 3, 4, 5, 6, 7, 0];
    c.tournaments.entry(1).or_default().events.push(Career::event_result(&t, 0, &last, &[6400; 8], &[true; 8]));
    let w = c.winnings_after(&EventFinish { t: &t, event: 1, order: &order, times: &[6400; 8], clean: &[true; 8] }, 8, true);
    assert_eq!(w.events, vec![(1, 800, 200)], "an 8th place with no prize lists no row");
}

/// 0x431B80: on the last race each place's earnings take the tournament prize of that place,
/// after the sort; the racers only, and nothing on an earlier race.
#[test]
fn standings_page_adds_the_tournament_prize_on_the_last_race() {
    let t = tournament(1, 2, false);
    let c = Career::default();
    let order = [2, 0, 1];
    let before = c.standings_page(&EventFinish { t: &t, event: 0, order: &order, times: &[6400; 8], clean: &[true; 8] }, 3, false);
    assert_eq!(before.len(), 3, "drivers 0..3 only");
    let after = c.standings_page(&EventFinish { t: &t, event: 0, order: &order, times: &[6400; 8], clean: &[true; 8] }, 3, true);
    for (k, (a, b)) in before.iter().zip(&after).enumerate() {
        assert_eq!(a.0, b.0, "same order");
        assert_eq!(b.2, a.2 + t.prize[k]);
    }
}

/// 0x5045C0: the first tournament under way, else the first never completed, else row 0.
#[test]
fn default_tournament_row_order() {
    let (a, b, x) = (tournament(1, 2, false), tournament(2, 3, false), tournament(3, 2, false));
    let list = [&a, &b, &x];
    let mut c = Career::default();
    assert_eq!(c.default_tournament_row(&[]), None);
    assert_eq!(c.default_tournament_row(&list), Some(0), "none under way, none completed: the first");
    c.tournaments.entry(1).or_default().completions = 1;
    assert_eq!(c.default_tournament_row(&list), Some(1), "the first never completed");
    let r = EventResult { position: 1, prize: 0, bonus: 0, points: [0; 8], earned: [0; 8], times: [0; 8], event: Some(0) };
    c.tournaments.entry(3).or_default().events.push(r.clone());
    assert_eq!(c.default_tournament_row(&list), Some(2), "one of two done: under way beats never completed");
    c.tournaments.entry(3).or_default().events.push(EventResult { event: Some(1), ..r });
    assert_eq!(c.default_tournament_row(&list), Some(1), "all done is not under way");
    for id in [2, 3] {
        c.tournaments.entry(id).or_default().completions = 1;
    }
    c.tournaments.entry(3).or_default().events.clear();
    assert_eq!(c.default_tournament_row(&list), Some(0), "every one completed: row 0");
}

/// 0x501FD0: an eighty-first car is refused after the money check, and nothing is spent.
#[test]
fn no_more_than_eighty_cars() {
    let Ok(paths) = nfs_assets::GamePaths::locate() else {
        eprintln!("skipping: no game data");
        return;
    };
    let Ok(tables) = CareerTables::load(&paths) else { return };
    let mut c = Career::default();
    for _ in 0..MAX_OWNED_CARS {
        c.garage.push(OwnedCar::new(76, 0, 0));
    }
    let mut lot = OwnedCar::new(76, 0, 0);
    lot.asking_price = Some(1_000);
    c.market.push(lot);
    let money = c.money;
    assert!(matches!(c.buy_used_car(&tables, 0), Err(CareerError::GarageFull)));
    assert_eq!((c.money, c.garage.len(), c.market.len()), (money, 80, 1));
    c.money = 0;
    assert!(matches!(c.buy_used_car(&tables, 0), Err(CareerError::NoMoney { .. })), "money is checked first");
}

fn stock_part(id: i16, kind: u16, kind_name: &str, price: u32) -> Part {
    Part {
        id,
        name_string_id: 5000 + id as u32,
        family: "356".into(),
        unknown_24: 0,
        kind,
        kind_name: kind_name.into(),
        year: 1950,
        zone_mask: [1; 10],
        mass_delta: 0.0,
        top_speed_pct: 0.0,
        price,
        condition: 0.0,
        geometry_swaps: vec![],
        value_c0: 0.0,
        boost: 0.0,
        grip_class: 0,
        forward_gears: 0,
        gearbox_param: 0,
        gear_ratios: [0.0; 8],
        torque_curve: [0.0; 21],
        state: 0,
    }
}

/// A layout race brings no part wear (`.PARTDAMAGE` 0 for `Game.GameType` 0…3, 0x4EF3E6…), the
/// career's own `installed_parts` carries the owned car's saved state.
#[test]
fn a_layout_race_starts_every_garage_part_at_zero_wear() {
    let mut p = stock_part(52, 1, "Engine", 100);
    p.state = 5;
    let mut owned = OwnedCar::construct(&stock_tables(vec![p.clone()], &[52], &[]), 76, 0, 0);
    owned.part_state = vec![(52, 7.5)];
    let parts = [&p];
    assert_eq!(installed_parts(&parts, Some(&owned))[0].carried, 7.5);
    let l = layout_race_parts(&parts);
    assert_eq!((l.len(), l[0].kind, l[0].carried, l[0].state), (1, 1, 0.0, 0.0));
}

/// A one-car catalogue (id 76, price 10 000, the value curve flat at 100 %) whose record lists
/// `stock` at `+0x3BC` / `+0x3BE` and `compatible` at `+0x32E` / `+0x330`.
fn stock_tables(parts: Vec<Part>, stock: &[i16], compatible: &[i16]) -> CareerTables {
    let mut rec = vec![0u8; nfs_formats::fedata::CAR_RECORD_SIZE];
    rec[0..2].copy_from_slice(&76u16.to_le_bytes());
    rec[0x3BC..0x3BE].copy_from_slice(&(stock.len() as i16).to_le_bytes());
    for (k, id) in stock.iter().enumerate() {
        rec[0x3BE + 2 * k..0x3C0 + 2 * k].copy_from_slice(&id.to_le_bytes());
    }
    rec[0x32E..0x330].copy_from_slice(&(compatible.len() as i16).to_le_bytes());
    for (k, id) in compatible.iter().enumerate() {
        rec[0x330 + 2 * k..0x332 + 2 * k].copy_from_slice(&id.to_le_bytes());
    }
    let mut catalog = nfs_formats::fedata::parse_car_catalog(&rec).unwrap();
    catalog[0].price = 10_000;
    catalog[0].value_curve = [100.0; 51];
    let mut t = tables(vec![]);
    t.parts = parts;
    t.catalog = catalog;
    t
}

fn stock_parts() -> Vec<Part> {
    vec![
        stock_part(1, 9, "", 50),
        stock_part(2, 4, "Springs", 100),
        stock_part(3, 1, "Engine (Standard)", 0),
        stock_part(4, 2, "Brakes", 80),
        stock_part(5, 10, "Body", 3000),
        stock_part(12, 4, "Springs", 300),
        stock_part(13, 1, "Engine", 900),
    ]
}

/// 0x4EE9A0 in the constructor: `+0x75C` is the record's stock list in its order, and `+0x758`
/// copies of it sorted by 0x49C350 (category, then price, then id).
#[test]
fn a_new_car_carries_its_stock_list_and_copies_of_it() {
    let t = stock_tables(stock_parts(), &[1, 2, 3, 4, 5], &[]);
    let car = OwnedCar::construct(&t, 76, 0, 0);
    assert_eq!(car.stock, vec![(1, 0.0), (2, 0.0), (3, 0.0), (4, 0.0), (5, 0.0)]);
    assert_eq!(car.parts, vec![3, 4, 2, 1, 5]);
    assert_eq!(car.part_state.len(), 5);
    assert_eq!(car_damage_pct(&t, &car), 0.0);
    // the dealership builds the car the same way
    let mut c = Career::default();
    c.money = 1_000_000;
    c.buy_car(&t, 76, 0, Trim::default()).unwrap();
    assert_eq!(c.garage[0].stock, car.stock);
    assert_eq!(c.garage[0].parts, car.parts);
}

/// 0x4F8E50: `Σ 0x518220(+0x758) − Σ 0x518220(+0x75C)` — the stock parts cancel while they are
/// undamaged in their slots; an upgrade adds its resale over the stock part's, a damaged stock
/// part takes value off.
#[test]
fn the_value_subtracts_the_stock_list() {
    let t = stock_tables(stock_parts(), &[1, 2, 3, 4, 5], &[]);
    let c = Career::default();
    let mut car = OwnedCar::construct(&t, 76, 0, 0);
    // base 10 000, damage 0 costs 1 %
    let bare = car_value_from(10_000, 100.0, 0, 0.0, 0, 0);
    assert_eq!(c.value_of(&t, &car), Some(bare));
    // sport springs (300) in place of the stock ones (100): 80 % of each
    car.parts.retain(|id| *id != 2);
    car.part_state.retain(|(id, _)| *id != 2);
    car.parts.push(12);
    car.part_state.push((12, 0.0));
    assert_eq!(c.value_of(&t, &car), Some(bare + 240 - 80));
    // the stock brakes (80) at 10 damage: 60 % instead of 80 %
    let mut worn = OwnedCar::construct(&t, 76, 0, 0);
    worn.part_state.iter_mut().find(|(id, _)| *id == 4).unwrap().1 = 10.0;
    worn.damage_pct = car_damage_pct(&t, &worn);
    let d = worn.damage_pct;
    assert_eq!(c.value_of(&t, &worn), Some(car_value_from(10_000, 100.0, 0, d, 0, 48 - 64)));
}

/// 0x4F8590's back-fill: every stock slot no pick fills gets a copy of its stock part, and a
/// stock `"Engine (Standard)"` is filled only by another `"Engine (Standard)"`.
#[test]
fn a_market_car_back_fills_its_empty_stock_slots() {
    let t = stock_tables(stock_parts(), &[1, 2, 3, 4, 5], &[12, 13]);
    let c = Career::default();
    let stock = vec![(1, 0.0), (2, 0.0), (3, 0.0), (4, 0.0), (5, 0.0)];
    // the share roll 90 → band 76..100, then 21 + 29 % 29 = 21 → 21 % of 2 picks = 0
    let (mut r, _) = script(&[90, 29]);
    assert_eq!(c.generate_used_parts(&t, &t.catalog[0], &stock, &mut r), stock);
    // five fitting (sorted 13, 13, 12, 12, 12) at 21 + 28 = 49 %: two picks, each `rand() % n`
    // = 0 — the first 13, then the 12 moved into slot 0
    let t = stock_tables(stock_parts(), &[1, 2, 3, 4, 5], &[12, 13, 12, 13, 12]);
    let (mut r, _) = script(&[90, 28, 0, 0]);
    let got = c.generate_used_parts(&t, &t.catalog[0], &stock, &mut r);
    // picks: the engine (13, the first of the sorted list) and the springs (12) — the stock
    // springs' slot is filled, the stock engine standard's is not
    let ids: Vec<i16> = got.iter().map(|(id, _)| *id).collect();
    assert_eq!(ids, vec![13, 12, 1, 3, 4, 5]);
}

/// Older port careers kept the stock parts implicit: `upgrade` rebuilds the list and puts the
/// stock part back in every empty slot, once.
#[test]
fn a_version_1_career_gets_its_stock_parts() {
    let t = stock_tables(stock_parts(), &[1, 2, 3, 4, 5], &[]);
    let mut c = Career::default();
    c.version = 1;
    let mut old = OwnedCar::new(76, 0, 0);
    old.parts = vec![12];
    old.part_state = vec![(12, 3.0)];
    c.garage.push(old);
    c.upgrade(&t);
    assert_eq!(c.version, SAVE_VERSION);
    assert_eq!(c.garage[0].stock.len(), 5);
    assert_eq!(c.garage[0].parts, vec![12, 1, 3, 4, 5]);
    assert_eq!(c.garage[0].part_state[0], (12, 3.0));
    let again = c.clone();
    c.upgrade(&t);
    assert_eq!(c, again);
}

/// `0x4EF960`: a mean per part type, types 6 and 7 sharing one slot, over nine.
#[test]
fn a_cars_damage_figure_is_its_parts_by_type() {
    assert_eq!(damage_pct_from(&[]), 0.0, "stock parts only: nothing on the list, 0 %");
    // one type-1 part at 45 → 45 / 9
    assert!((damage_pct_from(&[(1, 45.0)]) - 5.0).abs() < 1e-5);
    // two type-2 parts average; a type-6 part counts half
    assert!((damage_pct_from(&[(2, 10.0), (2, 30.0), (6, 36.0)]) - (20.0 + 18.0) / 9.0).abs() < 1e-5);
    // types outside 1..10 are not counted
    assert_eq!(damage_pct_from(&[(11, 90.0), (0, 90.0)]), 0.0);
}

/// `0x518220`: an undamaged part keeps 80 % of its aged price, damage takes it away, and 40
/// damage leaves nothing.
#[test]
fn a_parts_share_of_the_car_value_falls_with_its_damage() {
    assert_eq!(part_resale_from(1000, 0.0), 800);
    assert_eq!(part_resale_from(1000, 10.0), 600);
    assert_eq!(part_resale_from(1000, 40.0), 0);
    assert_eq!(part_resale_from(1000, 90.0), 0);
    // `_ftol` truncates: 2·4.9 + 20 = 29.8 → 29
    assert_eq!(part_resale_from(999, 4.9), 709);
}

/// `0x4F8E50`: truncation everywhere, and mileage **adds** value — the mileage arm divides by
/// −100 (`0xAE147AE1`) against a table of negative percentages.
#[test]
fn car_value_is_the_originals_integer_arithmetic() {
    // base = _ftol(11000 · 93.5 · 0.01) = 10285 (not 10285.0 rounded — the same here)
    assert_eq!(car_value_from(11_000, 93.5, 0, 0.0, 0, 0), 10285 - 102);
    // 7000 km: −10 / −100 → +1028, damage 0 → −102 (the 0..5 band still costs 1 %)
    assert_eq!(car_value_from(11_000, 93.5, 7000, 0.0, 0, 0), 10285 + 1028 - 102);
    // damage 5.9 % truncates to 5, the −1 band — not the −6 one
    assert_eq!(car_value_from(11_000, 93.5, 0, 5.9, 0, 0), 10285 - 102);
    assert_eq!(car_value_from(11_000, 93.5, 0, 6.0, 0, 0), 10285 - 617);
    // three wins: +3 %, truncated
    assert_eq!(car_value_from(11_000, 93.5, 0, 0.0, 3, 0), 10285 - 102 + 308);
    // the floor: 5 % of base, truncated, when the sum falls under it
    assert_eq!(car_value_from(11_000, 93.5, 0, 0.0, 0, -20_000), 514);
}

/// The tournament bonus goes only to a car that raced clean (0x426A80 / 0x427660 / 0x503960):
/// a winner that picked up new damage keeps its prize and points but not its bonus, and the
/// damage it carried in from the garage does not count against it.
#[test]
fn a_damaged_car_forfeits_the_event_bonus() {
    // truncation after every add, not once at the end: 0.6 × 10 is 6.0 but sums to 0
    assert_eq!(damage_sum(&[0.6; 10]), 0);
    assert_eq!(damage_sum(&[1.5; 10]), 10);
    let carried = [10.0; 10];
    let start = damage_sum(&carried);
    assert!(clean_race(start, &carried), "garage damage alone is clean");
    let mut dented = carried;
    dented[1] += 1.0;
    assert!(!clean_race(start, &dented));

    let t = tournament(1, 2, false);
    let tables = tables(vec![t.clone()]);
    let mut c = Career::default();
    c.garage.push(OwnedCar::new(76, 0, 11_000));
    c.enter(&tables, &t).unwrap();
    let before = c.money;
    let mut clean = [true; 8];
    clean[0] = false;
    clean[2] = false;
    let o = c.record_event(&tables, &t, 0, &[0, 1, 2, 3, 4, 5, 6, 7], &[6400; 8], &clean, Some(0));
    assert_eq!((o.result.position, o.result.prize, o.result.bonus), (1, 1000, 0));
    assert_eq!(o.result.points[0], 8, "points do not depend on it");
    assert_eq!(o.result.earned[1], 800 + 200, "second place was clean");
    assert_eq!(o.result.earned[2], 600, "third place was not");
    assert_eq!(c.money, before + 1000);
}

/// 0x503E40 clears a forfeited tournament's records; 0x4F9720 drops an offer and keeps the
/// listing; the pre-race screen asks about the first car holding one.
#[test]
fn forfeit_and_offers() {
    let r = EventResult { position: 1, prize: 0, bonus: 0, points: [0; 8], earned: [0; 8], times: [0; 8], event: None };
    let mut c = Career::default();
    c.tournaments.entry(4).or_default().events.push(r);
    c.forfeit(4);
    assert!(c.state(4).events.is_empty());
    c.garage.push(OwnedCar { car_id: 76, paint_set: 0, trim: Trim::default(), custom: [None; 4], parts: vec![], stock: vec![], mileage: 0, wins: 0, damage_pct: 0.0, damage: [0.0; 10], part_state: Vec::new(), setup: CAR_SETUP_DEFAULT, setup_backup: CAR_SETUP_DEFAULT, purchase_price: 0, asking_price: Some(9_000), offer: Some(8_000), saved: None });
    assert_eq!(c.pending_offer(), Some(0));
    c.decline_offer(0);
    assert_eq!(c.pending_offer(), None);
    assert_eq!(c.garage[0].asking_price, Some(9_000));
}

/// 0x504B60 / 0x504BD0: a tournament with some but not all events raced is "part-way"; the
/// selected one never counts, and the reset clears only the others.
#[test]
fn part_way_tournaments_and_their_reset() {
    let t = tables(vec![tournament(1, 3, false), tournament(2, 3, false), tournament(3, 2, false)]);
    let r = EventResult { position: 1, prize: 0, bonus: 0, points: [0; 8], earned: [0; 8], times: [0; 8], event: None };
    let mut c = Career::default();
    c.tournaments.entry(1).or_default().events.push(r.clone());
    c.tournaments.entry(3).or_default().events = vec![r.clone(), r.clone()]; // finished
    assert!(c.partial_elsewhere(&t, 2));
    assert!(!c.partial_elsewhere(&t, 1));
    c.reset_partial_except(&t, 2);
    assert!(c.state(1).events.is_empty());
    assert_eq!(c.state(3).events.len(), 2);
    assert!(!c.partial_elsewhere(&t, 2));
}

#[test]
fn points_prizes_and_standings() {
    let t = tournament(1, 2, false);
    let tables = tables(vec![t.clone(), tournament(31, 1, true), open_in(40, Era::Golden), open_in(41, Era::Modern)]);
    let mut c = Career::default();
    c.garage.push(OwnedCar::new(76, 0, 11_000));
    assert_eq!(c.enter(&tables, &t).unwrap(), 0);
    assert_eq!(c.money, STARTING_MONEY - 500);
    let times = [6400, 6500, 6600, 6700, 6800, 6900, 7000, 7100];
    let o = c.record_event(&tables, &t, 0, &[0, 1, 2, 3, 4, 5, 6, 7], &times, &[true; 8], Some(0));
    assert_eq!((o.result.position, o.result.prize, o.result.bonus), (1, 1000, 400));
    assert_eq!(o.result.points, [8, 7, 6, 5, 4, 3, 2, 1]);
    assert_eq!(o.result.earned[1], 800 + 200);
    assert_eq!(c.garage[0].mileage, 3000);
    assert_eq!(c.garage[0].wins, 1);
    assert_eq!(c.enter(&tables, &t).unwrap(), 1, "fee not paid again");
    assert_eq!(c.money, STARTING_MONEY - 500 + 1400);
    let o = c.record_event(&tables, &t, 1, &[1, 0, 2, 3, 4, 5, 6, 7], &times, &[true; 8], Some(0));
    assert_eq!((o.result.position, o.result.prize, o.result.bonus), (2, 800, 200));
    // second place, and the car still gains a win: 0x4EE011 tests each racer's position and
    // credits the player's car for whoever was first
    assert_eq!((c.garage[0].mileage, c.garage[0].wins), (6000, 2));
    // player 8+7 = 15 pts / $2400, driver 1 = 7+8 = 15 pts / $2400 → tie on money, player's time
    // 6400+6400 < driver 1's 6500+6500 → player ranks first
    assert_eq!(o.final_rank, Some(1));
    assert_eq!(o.tournament_prize, 5000);
    let st = c.state(1);
    assert!(st.completed && st.events.is_empty());
    assert_eq!(c.money, STARTING_MONEY - 500 + 1400 + 1000 + 5000);
    // the only visible Classic tournament is done: era advances, year steps, and the finale
    // the end-of-era screens offer is the Classic one (0x504990(0x504800()))
    assert!(o.era_advanced);
    assert_eq!(c.era, Era::Golden);
    assert_eq!(c.year, 1956);
    assert_eq!(c.finale_tournament(&tables).map(|f| f.id), Some(31));
    assert!(c.enter(&tables, &t).is_err(), "a past era's tournament is not listed");
}

/// 0x4D59F3…0x4D5B3F: no completed test in the type-4 start check — a completed tournament
/// is entered again for its fee, and its second completion counts without the year step.
#[test]
fn completed_tournament_raced_again() {
    let t = tournament(1, 1, false);
    let other = tournament(2, 1, false);
    let tables = tables(vec![t.clone(), other, tournament(31, 1, true)]);
    let mut c = Career::default();
    c.garage.push(OwnedCar::new(76, 0, 11_000));
    let order = [0, 1, 2, 3, 4, 5, 6, 7];
    c.enter(&tables, &t).unwrap();
    c.record_event(&tables, &t, 0, &order, &[0; 8], &[true; 8], Some(0));
    assert_eq!((c.state(1).completions, c.year, c.era), (1, 1956, Era::Classic));
    let money = c.money;
    assert_eq!(c.enter(&tables, &t).unwrap(), 0, "a completed tournament is entered again");
    assert_eq!(c.money, money - 500, "for its fee");
    c.record_event(&tables, &t, 0, &order, &[0; 8], &[true; 8], Some(0));
    assert_eq!((c.state(1).completions, c.year), (2, 1956), "no second year step");
}

/// 0x504F00: `Tournament.RemainingTracks` row k is the k-th undone event, so the events can be
/// raced out of file order; the fee is paid while no event is done (0x4D591F), and the flags
/// and the winnings panel follow the records, not the order they were run in.
#[test]
fn events_raced_out_of_order() {
    let t = tournament(1, 3, false);
    let tables = tables(vec![t.clone(), tournament(2, 1, false)]);
    let mut c = Career::default();
    c.garage.push(OwnedCar::new(76, 0, 11_000));
    assert_eq!(c.undone_events(&t), vec![0, 1, 2]);
    assert_eq!(c.enter_event(&tables, &t, 2).unwrap(), 2, "row 2 is event 2");
    assert_eq!(c.money, STARTING_MONEY - 500);
    let times = [6400; 8];
    c.record_event(&tables, &t, 2, &[0, 1, 2, 3, 4, 5, 6, 7], &times, &[true; 8], Some(0));
    assert_eq!(c.undone_events(&t), vec![0, 1]);
    assert_eq!(c.next_event(&t), Some(0));
    assert_eq!(c.remaining_event(&t, 1), Some(1));
    assert_eq!(c.remaining_event(&t, 5), Some(1), "past the end: the last row");
    let money = c.money;
    assert_eq!(c.enter_event(&tables, &t, 1).unwrap(), 1);
    assert_eq!(c.money, money, "no fee once an event is done");
    let w = c.winnings_after(&EventFinish { t: &t, event: 1, order: &[0, 1, 2, 3, 4, 5, 6, 7], times: &times, clean: &[true; 8] }, 8, false);
    // each result sits in its own record's slot (1 and 2 here); slot 0 is empty, so it is
    // skipped and the rows are numbered as listed (0x436BA8)
    assert_eq!(w.events, vec![(1, 1000, 400), (2, 1000, 400)], "listed in slot order, numbered 1, 2");
    c.record_event(&tables, &t, 1, &[0, 1, 2, 3, 4, 5, 6, 7], &times, &[true; 8], Some(0));
    assert_eq!(c.state(1).done_events(), vec![2, 1]);
    assert!(c.tournament_flags(&tables, &t).0, "event 0 is the last undone one");
    assert_eq!(c.enter(&tables, &t).unwrap(), 0);
    let o = c.record_event(&tables, &t, 0, &[0, 1, 2, 3, 4, 5, 6, 7], &times, &[true; 8], Some(0));
    assert_eq!(o.final_rank, Some(1));
}

#[test]
fn rank_above_three_resets_the_tournament() {
    let t = tournament(1, 1, false);
    let tables = tables(vec![t.clone()]);
    let mut c = Career::default();
    c.garage.push(OwnedCar::new(76, 0, 11_000));
    c.enter(&tables, &t).unwrap();
    let o = c.record_event(&tables, &t, 0, &[1, 2, 3, 4, 0, 5, 6, 7], &[0; 8], &[true; 8], Some(0));
    assert!(o.reset && o.final_rank == Some(5));
    assert_eq!(o.tournament_prize, 1000, "tournament prize paid for any rank");
    let st = c.state(1);
    assert!(!st.completed && st.events.is_empty() && st.completions == 0);
    assert_eq!(c.era, Era::Classic);
    // re-entering pays the fee again
    let m = c.money;
    c.enter(&tables, &t).unwrap();
    assert_eq!(c.money, m - 500);
}

#[test]
fn finale_awards_the_prize_car() {
    let t = tournament(1, 1, false);
    let finale = Tournament { prize_car: 169, ..tournament(31, 1, true) };
    let tables = tables(vec![t.clone(), finale, open_in(40, Era::Golden), open_in(41, Era::Modern)]);
    let mut c = Career::default();
    c.tournaments.entry(1).or_default().completed = true;
    // lost: nothing filed, and the award is still 0x504800's the next time
    assert_eq!(c.record_finale(&tables, &[1, 0, 2]), Some((false, 169)));
    assert!(c.garage.is_empty());
    assert_eq!(c.record_finale(&tables, &[0, 1, 2]), Some((true, 169)));
    assert_eq!(c.garage.len(), 1);
    assert_eq!(c.garage[0].car_id, 169);
}

#[test]
fn used_car_market_offers() {
    let tables = tables(vec![]);
    let mut c = Career::default();
    c.garage.push(OwnedCar::new(76, 0, 11_000));
    c.garage.push(OwnedCar::new(76, 0, 11_000));
    // no catalogue in this fixture → no value, so no offers can be made
    let mut rng = || 0u32;
    c.list_for_sale(0, 9_000).unwrap();
    c.generate_offers(&tables, &mut rng);
    assert_eq!(c.garage[0].offer, None, "unknown car has no value");
    // the last car may not be listed
    let mut one = Career::default();
    one.garage.push(OwnedCar::new(76, 0, 11_000));
    assert!(matches!(one.list_for_sale(0, 1), Err(CareerError::LastCar)));
    // with car 0 listed, the second of two cars cannot be listed too (0x50FCB0 subtracts the
    // listings)
    assert!(matches!(c.list_for_sale(1, 9_000), Err(CareerError::LastCar)));
    // accepting an offer pays and removes the car
    c.garage[0].offer = Some(12_345);
    let money = c.money;
    assert_eq!(c.accept_offer(&tables, 0).unwrap(), 12_345);
    assert_eq!(c.money, money + 12_345);
    assert_eq!(c.garage.len(), 1);
    assert!(matches!(c.accept_offer(&tables, 0), Err(CareerError::NoOffer)));
    // 0x5021FF…0x502226 clamps the amount, not the balance
    let mut rich = Career { money: 999_999_000, ..Career::default() };
    rich.garage.push(OwnedCar::new(76, 0, 11_000));
    rich.garage[0].offer = Some(5_000);
    rich.accept_offer(&tables, 0).unwrap();
    assert_eq!(rich.money, 1_000_004_000);
}

/// 0x501AD0: in the Evolution (`Game.GameType` 4) `OwnedCars.Car` leaves out a car whose
/// first model year is later than the chronicle year (`jg`, so the year itself is kept);
/// in any other mode it is the whole garage.
#[test]
fn owned_list_hides_later_model_years_in_the_evolution() {
    let mut t = stock_tables(stock_parts(), &[], &[]);
    t.catalog[0].year = 1950;
    let mut boxster = t.catalog[0].clone();
    boxster.id = 77;
    boxster.year = 1996;
    t.catalog.push(boxster);
    let mut c = Career { year: 1950, ..Career::default() };
    c.garage.push(OwnedCar::new(77, 0, 0));
    c.garage.push(OwnedCar::new(76, 0, 0));
    assert_eq!(c.owned_list(&t, true), vec![1]);
    assert_eq!(c.owned_list(&t, false), vec![0, 1]);
    c.year = 1996;
    assert_eq!(c.owned_list(&t, true), vec![0, 1], "the model year itself is listed");
}

/// 0x4F8165…0x4F8174: the top-up's cap of 25 counts the whole used-car list, the player's
/// listings as well as the generated cars, and drops the first generated car to make room.
#[test]
fn the_market_cap_counts_the_players_listings() {
    let mut t = stock_tables(stock_parts(), &[], &[]);
    t.catalog[0].year = 1950;
    t.catalog[0].sim = "356_1".into();
    let mut c = Career { year: 1975, ..Career::default() };
    // every draw 30: the rarity roll 30 % 60 = 30 is not below the age-25 entry 5, so the
    // one catalogue car is generated on every refresh
    let mut r = || 30u32;
    let fill = |c: &mut Career| {
        c.market.clear();
        for i in 0..24 {
            let mut car = OwnedCar::new(76, 0, 0);
            car.mileage = i;
            c.market.push(car);
        }
    };
    fill(&mut c);
    c.refresh_market(&t, &mut r, &mut || 0);
    assert_eq!(c.market.len(), 25, "24 on the list: the new car is appended");
    assert_eq!(c.market[0].mileage, 0);
    // one listing makes the list 25 long: the first generated car goes, the new one comes
    fill(&mut c);
    c.garage.push(OwnedCar::new(76, 0, 0));
    c.garage.push(OwnedCar::new(76, 0, 0));
    c.list_for_sale(0, 5_000).unwrap();
    c.refresh_market(&t, &mut r, &mut || 0);
    assert_eq!(c.market.len(), 24);
    assert_eq!(c.market[0].mileage, 1);
    // a list of 25 listings has no generated car to drop (0x4F818B runs off the end): the
    // new one is appended all the same
    c.market.clear();
    for _ in 0..25 {
        c.garage.push(OwnedCar::new(76, 0, 0));
    }
    for i in 1..25 {
        c.list_for_sale(i, 5_000).unwrap();
    }
    assert_eq!(c.garage.iter().filter(|g| g.asking_price.is_some()).count(), 25);
    c.refresh_market(&t, &mut r, &mut || 0);
    assert_eq!(c.market.len(), 1);
}

/// 0x50F27D…0x50F354: a category box fixes its parts and leaves the zones; COSMETIC (0x4F0750)
/// clears the ten zones and fixes the `"Body"` part alone; OVERALL (0x4F0830) fixes every
/// part and clears the zones. Each part pays `aged · _ftol(2·state) / 100` at the damage it
/// has then (0x5189F0).
#[test]
fn each_quickfix_box_repairs_what_its_fix_function_does() {
    let mut parts = stock_parts();
    parts.push(stock_part(20, 10, "Rims", 500));
    let t = stock_tables(parts, &[1, 2, 3, 4, 5], &[]);
    let mut c = Career { money: 100_000, ..Career::default() };
    let mut car = OwnedCar::construct(&t, 76, 0, 0);
    car.parts.push(20);
    car.part_state.push((20, 30.0));
    for (id, s) in [(4, 10.0), (5, 20.0)] {
        car.part_state.iter_mut().find(|(p, _)| *p == id).unwrap().1 = s;
    }
    car.damage = [7.0; 10];
    c.garage.push(car);
    let state = |c: &Career, id: i16| c.garage[0].part_state.iter().find(|(p, _)| *p == id).unwrap().1;
    // brakes (category 2, $80 at 10): 80 · 20 / 100 = 16; the zones stay
    assert_eq!(c.repair(&t, 0, QuickFix::Kinds(&[2])).unwrap(), 16);
    assert_eq!((state(&c, 4), c.garage[0].damage), (0.0, [7.0; 10]));
    // COSMETIC: the body ($3000 at 20 → 1200) and the zones, not the rims
    assert_eq!(c.repair(&t, 0, QuickFix::Body).unwrap(), 1_200);
    assert_eq!((state(&c, 5), state(&c, 20), c.garage[0].damage), (0.0, 30.0, [0.0; 10]));
    // OVERALL: what is left — the rims, $500 at 30 → 300
    assert_eq!(c.repair(&t, 0, QuickFix::Overall).unwrap(), 300);
    assert_eq!(state(&c, 20), 0.0);
    assert_eq!(c.money, 100_000 - 16 - 1_200 - 300);
}

/// 0x4EE040…0x4EE051: the prize and the bonus each go through 0x5012E0, which clamps the
/// amount and adds it — a balance past 999 999 999 is not cut back.
#[test]
fn race_money_clamps_each_amount_not_the_balance() {
    let t = tournament(1, 2, false);
    let tables = tables(vec![t.clone()]);
    let mut c = Career { money: 999_999_000, ..Career::default() };
    let o = c.record_event(&tables, &t, 0, &[0, 1, 2, 3, 4, 5, 6, 7], &[6400; 8], &[true; 8], None);
    assert!(o.result.prize > 0);
    assert_eq!(c.money, 999_999_000 + (o.result.prize + o.result.bonus) as i64);
}

/// 0x4F4240…0x4F428C: first year ≤ year ≤ last year, never a bonus / factory record or a
/// non-playable one.
#[test]
fn the_dealer_lists_a_car_in_its_production_years() {
    let mut e = stock_tables(stock_parts(), &[], &[]).catalog.remove(0);
    (e.year, e.year_end) = (1956, 1959);
    let at = |y: u16| Career { year: y, ..Career::default() };
    assert!(!at(1955).dealer_lists(&e));
    assert!(at(1956).dealer_lists(&e));
    assert!(at(1959).dealer_lists(&e));
    assert!(!at(1960).dealer_lists(&e));
    e.dealer_flag_204 = 2;
    assert!(!at(1957).dealer_lists(&e));
    (e.dealer_flag_204, e.kind) = (1, 2);
    assert!(!at(1957).dealer_lists(&e));
    // a last year before the first lists nothing, not even the first year
    (e.kind, e.year_end) = (0, 1950);
    assert!(!at(1956).dealer_lists(&e));
    // the price: `+0x208` up to the first year, then `_ftol(P · [+0x20C + 4·age]) / 100`
    // (0x4EE220), both steps truncating. The shipped '50 356 (id 76): $11 000, +0x20C/+0x210
    // 100/100, and its 1950-based value curve from +0x214 100, 95, 93 — which the dealer
    // indexes by age, so age 1 reads +0x210, age 2 the curve's 1950 entry, age 3 its 1951
    e.price = 11_000;
    e.year = 1950;
    e.age_curve_head = [100.0, 100.0];
    e.value_curve[..3].copy_from_slice(&[100.0, 95.0, 93.0]);
    assert_eq!(e.dealer_price(1950), 11_000);
    assert_eq!(e.dealer_price(1951), 11_000);
    assert_eq!(e.dealer_price(1952), 11_000);
    assert_eq!(e.dealer_price(1953), 10_450);
    assert_eq!(e.dealer_price(1954), 10_230);
}

/// A scripted `rand`: each call hands out the next value, and the test checks none is left.
fn script(v: &[u32]) -> (impl FnMut() -> u32 + '_, std::rc::Rc<std::cell::Cell<usize>>) {
    let at = std::rc::Rc::new(std::cell::Cell::new(0));
    let n = at.clone();
    (move || { let i = n.get(); n.set(i + 1); v[i] }, at)
}

/// 0x4F82EA…0x4F8460: one paint set gives the exterior and both stripes, the interior is its
/// own draw, then the package roll (> 50) and the decal roll (> 80), each with its second draw.
#[test]
fn used_car_trim_draws_like_0x4f82c0() {
    // set 5 % 3, interior 7 % 2 from the front end's generator; package roll 51 → 13 % 8,
    // decal roll 81 → 42 % 100 − 1 from the CRT's
    let (mut fe, fe_used) = script(&[5, 7]);
    let (mut crt, crt_used) = script(&[51, 13, 81, 42]);
    let (set, t) = used_car_trim(3, 2, 8, &mut fe, &mut crt);
    assert_eq!(set, 2);
    assert_eq!(t, Trim { interior: 1, stripe1: 2, stripe2: 2, package: 5, decal: 41 });
    assert_eq!((fe_used.get(), crt_used.get()), (2, 4));
    // 50 and 80 fail the rolls (`jle`): package 0, decal −1, and no second draws
    let (mut fe, _) = script(&[0, 0]);
    let (mut crt, used) = script(&[50, 80]);
    assert_eq!(used_car_trim(3, 2, 8, &mut fe, &mut crt).1, Trim { interior: 0, stripe1: 0, stripe2: 0, package: 0, decal: -1 });
    assert_eq!(used.get(), 2);
    // the decal's own draw spans −1…98
    let (mut fe, _) = script(&[0, 0]);
    let (mut crt, _) = script(&[151, 7, 181, 199]);
    let t = used_car_trim(1, 1, 8, &mut fe, &mut crt).1;
    assert_eq!((t.package, t.decal), (7, 98));
    let (mut fe, _) = script(&[0, 0]);
    let (mut crt, _) = script(&[0, 181, 100]);
    assert_eq!(used_car_trim(1, 1, 8, &mut fe, &mut crt).1.decal, -1);
    // no packages.ini: the draw is still taken, the package stays 0
    let (mut fe, _) = script(&[0, 0]);
    let (mut crt, used) = script(&[99, 5, 0]);
    assert_eq!(used_car_trim(1, 1, 0, &mut fe, &mut crt).1.package, 0);
    assert_eq!(used.get(), 3);
}

/// 0x4F82C0's draws after the appearance: the mileage band, then the parts' share (taken even
/// when nothing fits, 0x4F8648), then the wins band (0x4F84F3) — so a car's parts come
/// between its mileage and its wins in the stream.
#[test]
fn used_car_draws_mileage_parts_then_wins() {
    let c = Career { year: 1975, ..Career::default() };
    let tables = tables(vec![]);
    let rec = nfs_formats::fedata::parse_car_catalog(&vec![0u8; nfs_formats::fedata::CAR_RECORD_SIZE]).unwrap().remove(0);
    // no paint sets / interiors: the appearance takes the two CRT rolls only (both failing);
    // mileage 10 → band 6…20, 1000 % 13000; share 0 → band 0…5, no second draw; the ten
    // body zones' wear, each 0 → band 0…5, no second draw; wins 90 → band 81…100, 7 % 39 —
    // all the front end's generator
    let mut seq = vec![10, 1000, 0];
    seq.extend([0; 10]);
    seq.extend([90, 7]);
    let (mut r, used) = script(&seq);
    let (mut crt, crt_used) = script(&[0, 0]);
    let car = c.generate_used_car(&tables, &rec, &mut r, &mut crt);
    assert_eq!((used.get(), crt_used.get()), (15, 2));
    assert_eq!((car.mileage, car.wins), (3000, 18));
    assert!(car.parts.is_empty());
    assert_eq!(car.trim, Trim::default());
}

/// 0x4F8C69…0x4F8DCB: ten zone draws, the "Body" part takes a tenth of their sum with no draw
/// of its own, every other part its own draw, in the installed order.
#[test]
fn a_market_car_is_worn_like_0x4f8590s_tail() {
    let mut t = tables(vec![]);
    t.parts = vec![stock_part(1, 1, "Engine", 100), stock_part(2, 10, "Body", 100), stock_part(3, 2, "Brakes", 100)];
    let mut car = OwnedCar::new(76, 0, 0);
    car.part_state = vec![(1, 0.0), (2, 0.0), (3, 0.0)];
    // zones: roll 10 → band 6…20, 1 + 4 % 19 = 5; roll 50 → band 21…80, 20 + 7 % 20 = 27;
    // roll 0 → 0 (no second draw); then the engine roll 90 → 40 + 30 % 60 = 70 and the
    // brakes roll 3 → 0
    let mut seq = vec![10, 4, 50, 7];
    seq.extend([0; 8]);
    seq.extend([90, 30, 3]);
    let (mut r, used) = script(&seq);
    wear_used_car(&t, &mut car, &mut r);
    assert_eq!(used.get(), seq.len());
    assert_eq!(car.damage, [5.0, 27.0, 0.0, 0.0, 0.0, 0.0, 0.0, 0.0, 0.0, 0.0]);
    assert_eq!(car.part_state, vec![(1, 70.0), (2, 3.2), (3, 0.0)]);
}

/// 0x443A60: `[header] count`, 1 when the key is missing, 0 without the file or the section.
#[test]
fn package_count_reads_the_header() {
    let dir = std::env::temp_dir().join(format!("nfs-packages-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    assert_eq!(package_count(&dir), 0);
    std::fs::write(dir.join("packages.ini"), "[header]\r\ncount=8\r\n\r\n[package1]\r\n").unwrap();
    assert_eq!(package_count(&dir), 8);
    std::fs::write(dir.join("packages.ini"), "[header]\r\n[package1]\r\n").unwrap();
    assert_eq!(package_count(&dir), 1);
    std::fs::write(dir.join("packages.ini"), "[package1]\r\n").unwrap();
    assert_eq!(package_count(&dir), 0);
    let _ = std::fs::remove_dir_all(dir);
}

#[test]
fn mileage_score_brackets() {
    // age ≤ 10: +3 / +2 / +1, and −1 above 5000 km (0x5B7C88 tables)
    assert_eq!(mileage_score(5, 400), 3);
    assert_eq!(mileage_score(5, 1_500), 2);
    assert_eq!(mileage_score(5, 4_000), 1);
    assert_eq!(mileage_score(5, 9_000), -1);
    // older cars tolerate more mileage and score higher when barely used
    assert_eq!(mileage_score(35, 400), 15);
    // …but the older tables jump from 5000 to 10000 / 15000 / 20000 km, and a mileage in the
    // gap is in no band: 0 (0x5B7CB8, 0x5B7D18)
    assert_eq!(mileage_score(35, 18_000), 0);
    assert_eq!(mileage_score(15, 7_000), 0);
    assert_eq!(mileage_score(15, 10_000), -1);
    assert_eq!(mileage_score(35, 20_000), -1);
    assert_eq!(mileage_score(35, 25_000), -1);
}

/// The retired JSON (`career.json`, written until 2026-10-01) reads back with its accepted
/// stages; the keys of the fields that are gone are ignored.
#[test]
fn a_legacy_json_career_reads_back() {
    let mut c = Career::default();
    c.garage.push(OwnedCar { car_id: 76, paint_set: 2, trim: Trim::default(), custom: [None; 4], parts: vec![13], stock: vec![], mileage: 3000, wins: 1, damage_pct: 0.0, damage: [0.0; 10], part_state: Vec::new(), setup: CAR_SETUP_DEFAULT, setup_backup: CAR_SETUP_DEFAULT, purchase_price: 11_000, asking_price: Some(9_000), offer: None, saved: None });
    c.tournaments.insert(9, TournamentState { entered: true, ..Default::default() });
    let mut v = serde_json::to_value(&c).unwrap();
    v["promotions_accepted"] = serde_json::json!([1, 2]);
    v["eras_completed"] = serde_json::json!([]);
    v["finale"] = serde_json::Value::Null;
    v["tournaments"]["9"]["final_rank"] = serde_json::json!(2);
    v["tournaments"]["9"]["prize"] = serde_json::json!(5000);
    v["tournaments"]["9"]["failed_attempts"] = serde_json::json!(1);
    let dir = std::env::temp_dir().join(format!("nfs-career-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let path = dir.join("career.json");
    std::fs::write(&path, serde_json::to_vec(&v).unwrap()).unwrap();
    let (back, stages) = Career::read_legacy_json(&path).unwrap();
    assert_eq!(back, c);
    assert_eq!(stages, vec![1, 2]);
    let _ = std::fs::remove_dir_all(dir);
}

#[test]
fn a_knockout_series_runs_as_the_block_says() {
    let mut k = nfs_formats::sav::KnockoutState::default();
    k.alive[12] = 7; // past the nine bytes the start clears
    knockout_start(&mut k, 3, &[11, 12, 13]);
    assert!(k.active);
    assert_eq!((k.race_index, k.opponents), (0, 3));
    assert_eq!(&k.alive[..5], &[1, 1, 1, 1, 0]);
    assert_eq!(k.alive[12], 7);
    assert_eq!(k.start_pos, [4, 1, 2, 3, -5, -6, -7, -8, -9]);
    assert_eq!(k.last_pos, [-1; 9]);
    assert_eq!(&k.personalities[..4], &[11, 12, 13, 0]);
    // race 1: the player 2nd, opponents 1, 3, 4 — opponent 3 (last) is out
    knockout_after_race(&mut k, &[2, 1, 4, 3, 99, 99, 99, 99, 99], 3);
    assert!(k.active);
    assert_eq!(k.race_index, 1);
    assert_eq!(&k.alive[..4], &[1, 1, 0, 1]);
    assert_eq!(&k.last_pos[..4], &[2, 1, 4, 3]);
    assert_eq!(k.start_pos, [2, 1, -3, 3, -5, -6, -7, -8, -9]);
    // race 2: three cars, the player last — out, the series over, nothing else touched
    knockout_after_race(&mut k, &[3, 1, 2, 99, 99, 99, 99, 99, 99], 3);
    assert!(!k.active);
    assert_eq!(k.race_index, 1);
    assert_eq!(k.start_pos, [-1, -2, -3, -4, -5, -6, -7, -8, -9]);
    assert_eq!(&k.last_pos[..4], &[2, 1, 4, 3]);
}

#[test]
fn the_knockout_final_ends_the_series() {
    let mut k = nfs_formats::sav::KnockoutState::default();
    knockout_start(&mut k, 1, &[5]);
    knockout_after_race(&mut k, &[1, 2, 99, 99, 99, 99, 99, 99, 99], 1);
    assert!(!k.active, "race_index reached the opponent count (0x4DE12E)");
    assert_eq!(k.race_index, 1);
    assert_eq!(&k.alive[..2], &[1, 0]);
    assert_eq!(k.start_pos[0], 1);
}

#[test]
fn the_knockout_draw_is_without_replacement_and_era_filtered() {
    let per = |id: i16, era: u32| Personality { id, name_string_id: 0, era, skill: [[1.0, 0.0]; 4] };
    let table = vec![per(1, 0), per(2, 0), per(3, 1), per(4, 1), per(5, 2)];
    // era 1 has two drivers; asking for three yields both and stops
    let ids = pick_personalities(&table, Some(1), 3, |_| 0);
    assert_eq!(ids, [3, 4]);
    // no repeats whatever the draw says
    let mut n = 0;
    let ids = pick_personalities(&table, None, 5, |len| {
        n += 1;
        (n - 1) % len
    });
    let mut sorted = ids.clone();
    sorted.sort();
    sorted.dedup();
    assert_eq!(sorted.len(), ids.len(), "{ids:?}");
    assert_eq!(ids.len(), 5);
    // era = None takes the whole table
    assert_eq!(pick_personalities(&table, None, 1, |_| 4), [5]);
}


/// The damage a race leaves, what it costs to put right, and what the part is worth meanwhile
/// (`RE/notes/physics.md` §10, `PartValue` 0x518900 / `RepairCost` 0x518880).
#[test]
fn damage_wears_the_parts_and_repair_clears_it() {
    let Ok(paths) = nfs_assets::GamePaths::locate() else {
        eprintln!("skipping: no game data");
        return;
    };
    let Ok(tables) = CareerTables::load(&paths) else { return };
    let mut c = Career::default();
    c.money = 200_000;
    let car = tables.catalog.iter().find(|c| c.price > 0).unwrap().clone();
    c.buy_car(&tables, car.id, 0, Trim::default()).unwrap();
    let part = tables.parts.iter().find(|p| p.family == part_family(&car).unwrap_or_default() && p.kind == 1).cloned();
    let Some(part) = part else { return };
    c.buy_part(&tables, 0, part.id).unwrap();
    assert_eq!(c.repair_cost(&tables, 0, &[1]), 0, "a fresh part needs nothing");

    // the car comes back with its rear zones beaten in
    let mut zones = [0.0f32; 10];
    for z in zones.iter_mut() {
        *z = 60.0;
    }
    c.record_damage(&tables, 0, zones);
    let state = c.garage[0].part_state.iter().find(|(id, _)| *id == part.id).map(|(_, s)| *s).unwrap();
    assert!((state - (1.5 - 0.005 * part.condition) * 60.0).abs() < 0.01, "{state}");
    // the car's damage figure is 0x4EF960's — its installed parts' means by type (the stock
    // copies 0x4EE9A0 fitted take their share too), not the zones' mean of 60
    let by_kind: Vec<(u16, f32)> = c.garage[0]
        .parts
        .iter()
        .filter_map(|id| tables.parts.iter().find(|p| p.id == *id))
        .map(|p| (p.kind, c.part_damage(0, p)))
        .collect();
    assert!((c.garage[0].damage_pct - damage_pct_from(&by_kind)).abs() < 1e-4, "{}", c.garage[0].damage_pct);
    assert!(c.garage[0].damage_pct > 0.0);

    // and that is the number the two damage lists print (0x516EF6's `"%d %"`), where a part the
    // car never raced falls back to the table's own state
    assert!((c.part_damage(0, &part) - state).abs() < 0.01);
    let fresh = tables.parts.iter().find(|p| p.id != part.id && p.kind == part.kind && !c.garage[0].parts.contains(&p.id));
    if let Some(f) = fresh {
        assert_eq!(c.part_damage(0, f), f.state as f32);
    }

    // the race's part list carries each type-1 part with its own mask, condition and state
    let engine: Vec<&Part> = c.garage[0].parts.iter().filter_map(|id| tables.parts.iter().find(|p| p.id == *id)).filter(|p| p.kind == 1).collect();
    let list = installed_parts_for(&tables, &c.garage[0]);
    let listed: Vec<_> = list.iter().filter(|p| p.kind == 1).collect();
    assert_eq!(listed.len(), engine.len());
    for (l, p) in listed.iter().zip(engine.iter()) {
        assert_eq!(l.mask, p.zone_mask.map(|b| b != 0));
        assert!((l.state - c.part_damage(0, p)).abs() < 0.01);
        assert!((l.scale - (1.5 - 0.005 * p.condition)).abs() < 1e-6);
    }
    // and the engine getter 0x4938A0 over it: `(zone1 + Σ scale·mean(own mask) + state) / (1 + n)`
    let mut specs = crate::police::test_specs();
    specs.parts = list.clone();
    let mut v = nfs_physics::vehicle::Vehicle::new(glam::Vec3::ZERO, glam::Mat3::IDENTITY, &specs, 0.8, 0.3);
    v.damage = std::array::from_fn(|i| 10.0 * i as f32);
    let mean = |m: &[u8; 10]| {
        let z: Vec<f32> = (0..10).filter(|i| m[*i] != 0).map(|i| 10.0 * i as f32).collect();
        if z.len() > 1 { z.iter().sum::<f32>() / z.len() as f32 } else { z.iter().sum() }
    };
    let sum: f32 = engine.iter().map(|p| (1.5 - 0.005 * p.condition) * mean(&p.zone_mask) + c.part_damage(0, p)).sum();
    let expect = (v.damage[1] + sum) / (1 + engine.len()) as f32;
    assert!((v.engine_wear(&specs) - expect).abs() < 1e-3, "{} vs {expect}", v.engine_wear(&specs));

    // repairing costs the aged price times twice the damage, and clears both
    let cost = c.repair_cost(&tables, 0, &[1]);
    let expect: i64 = engine.iter().map(|p| part_aged_price(p, c.year) * (2.0 * c.part_damage(0, p)) as i64 / 100).sum();
    assert_eq!(cost, expect);
    assert!(cost > 0);
    let money = c.money;
    assert_eq!(c.repair(&tables, 0, QuickFix::Kinds(&[1])).unwrap(), cost);
    assert_eq!(c.money, money - cost);
    assert_eq!(c.repair_cost(&tables, 0, &[1]), 0);
    assert!(installed_parts_for(&tables, &c.garage[0]).iter().filter(|p| p.kind == 1).all(|p| p.state == 0.0));

    // the engine repair left the zones at 60: the race's start unfolds them (0x41088B), so a
    // race to 100 adds only the 40 more (0x416D31), and racing on at 100 adds nothing
    let scale = 1.5 - 0.005 * part.condition;
    let mask = part.zone_mask.map(|b| b != 0);
    let m = |z: f32| if mask.iter().filter(|b| **b).count() > 0 { z } else { 0.0 };
    c.record_damage(&tables, 0, [100.0; 10]);
    let once = c.part_damage(0, &part);
    assert!((once - (m(100.0) * scale + (m(60.0) * -scale + 0.0)).clamp(0.0, 100.0)).abs() < 0.01, "{once}");
    c.record_damage(&tables, 0, [100.0; 10]);
    assert_eq!(c.part_damage(0, &part), once, "the carried zones are not counted twice");
    // the body part is the zones' sum · 0.1 (0x4EDE0B)
    if let Some(b) = c.garage[0].parts.iter().filter_map(|id| tables.parts.iter().find(|p| p.id == *id)).find(|p| is_body_part(p)) {
        assert_eq!(c.part_damage(0, b), 100.0);
    }
    // 0x493CF0 clamps each part's damage at 100 (0x493D89…0x493D9C), the front end at 0 (0x4EDDCF)
    c.garage[0].damage = [0.0; 10];
    for (id, s) in c.garage[0].part_state.iter_mut() {
        if *id == part.id {
            *s = 90.0;
        }
    }
    c.record_damage(&tables, 0, [100.0; 10]);
    assert_eq!(c.part_damage(0, &part), if m(1.0) > 0.0 { 100.0 } else { 90.0 });
    c.record_damage(&tables, 0, [0.0; 10]);
    assert_eq!(c.part_damage(0, &part), if m(1.0) > 0.0 { 0.0 } else { 90.0 }, "below 0 the front end holds it at 0");
}

/// Refactor guard (M4): the 14 `nfs5.prt` families over the years, including the order quirks
/// of the ladder — a `911 Turbo` from 1989 on is a 964, a Turbo of 1975..=1988 a 930, an
/// earlier or later plain 911 by the year bands, `911 GT1` before the `911` arms.
#[test]
fn part_family_ladder_is_order_sensitive() {
    let cases: &[(&str, u16, Option<&str>)] = &[
        ("356", 1950, Some("356")),
        ("356 A", 1955, Some("356A")),
        ("356 B", 1960, Some("356B")),
        ("356 Carrera", 1962, Some("356")),
        ("550 Spyder", 1954, Some("550A")),
        ("914", 1970, Some("914")),
        ("914/6", 1971, Some("914")),
        ("935", 1978, Some("935")),
        ("944", 1985, Some("944")),
        ("944 Turbo", 1987, Some("944")),
        ("Boxster", 1997, Some("Boxster")),
        ("Boxster S", 2000, Some("Boxster")),
        ("911 GT1", 1998, Some("GT1")),
        ("911 GT1", 1990, Some("GT1")),
        ("911", 1964, Some("911")),
        ("911", 1988, Some("911")),
        ("911", 1989, Some("911 (964)")),
        ("911", 1993, Some("911 (964)")),
        ("911", 1994, Some("911 (993)")),
        ("911", 1998, Some("911 (993)")),
        ("911", 1999, Some("911 (996)")),
        ("911", 2003, Some("911 (996)")),
        ("911 Turbo", 1974, Some("911")),
        ("911 Turbo", 1975, Some("911 (930)")),
        ("911 Turbo", 1988, Some("911 (930)")),
        ("911 Turbo", 1989, Some("911 (964)")),
        ("911 Turbo", 1995, Some("911 (993)")),
        ("911 Turbo", 2000, Some("911 (996)")),
        ("911 Carrera RS", 1973, Some("911")),
        ("Cayenne", 2003, None),
        ("", 1990, None),
        ("GT2", 1996, None),
    ];
    for &(family, year, want) in cases {
        assert_eq!(part_family_of(family, year), want, "{family} {year}");
    }
}

fn setup_car() -> OwnedCar {
    OwnedCar { car_id: 76, paint_set: 0, trim: Trim::default(), custom: [None; 4], parts: vec![], stock: vec![], mileage: 0, wins: 0, damage_pct: 0.0, damage: [0.0; 10], part_state: Vec::new(), setup: CAR_SETUP_DEFAULT, setup_backup: CAR_SETUP_DEFAULT, purchase_price: 0, asking_price: None, offer: None, saved: None }
}

#[test]
fn a_set_up_arrow_moves_one_index_and_stores_index_times_step_plus_min() {
    let mut c = setup_car();
    // BrakeBias 30..70 step 1: 50 is index 20
    c.step_setup(2, 1);
    assert_eq!(c.setup[2], 51.0);
    c.step_setup(2, -1);
    c.step_setup(2, -1);
    assert_eq!(c.setup[2], 49.0);
    // SteeringToe -5..5 step 0.1: a stock 0 is index 50; one step is 0.1
    c.step_setup(5, 1);
    assert!((c.setup[5] - 0.1).abs() < 1e-5, "{}", c.setup[5]);
    // a zero is snapped, never -0.00 (0x4B9C40)
    c.step_setup(5, -1);
    assert_eq!(c.setup[5], 0.0);
    assert!(c.setup[5].is_sign_positive());
}

#[test]
fn the_set_up_clamps_at_both_ends_and_the_registered_maximum_is_one_step_out_of_reach() {
    let mut c = setup_car();
    for _ in 0..200 {
        c.step_setup(0, 1);
    }
    // FDownForce 0..100 step 1: count 100, so the last index is 99
    assert_eq!(c.setup[0], 99.0);
    for _ in 0..200 {
        c.step_setup(0, -1);
    }
    assert_eq!(c.setup[0], 0.0);
    c.set_setup_index(2, 10_000);
    assert_eq!(c.setup[2], 69.0);
    c.set_setup_index(2, -5);
    assert_eq!(c.setup[2], 30.0);
    assert_eq!(c.setup[1], 50.0, "the other settings are untouched");
}

#[test]
fn save_load_and_defaults_copy_the_block_as_0x4ef4e0_0x4ef4c0_0x4ef500_do() {
    let mut c = setup_car();
    c.step_setup(2, 5);
    c.step_setup(6, -3);
    let edited = c.setup;
    // cancel without saving: the backup (the defaults) comes back
    c.load_setup();
    assert_eq!(c.setup, CAR_SETUP_DEFAULT);
    c.setup = edited;
    c.save_setup();
    assert_eq!(c.setup_backup, edited);
    c.step_setup(2, 1);
    assert_ne!(c.setup, c.setup_backup);
    c.load_setup();
    assert_eq!(c.setup, edited);
    c.default_setup();
    assert_eq!(c.setup, CAR_SETUP_DEFAULT);
    assert_eq!(c.setup_backup, edited, "defaults do not touch the backup");
}

#[test]
fn the_commit_puts_every_value_on_its_step_grid() {
    let mut c = setup_car();
    c.setup[0] = 50.3;
    c.commit_setup();
    assert_eq!(c.setup[0], 50.0);
    assert_eq!(c.setup[1..], CAR_SETUP_DEFAULT[1..], "grid values stay");
}

#[test]
fn an_edited_value_reads_back_as_the_same_index() {
    for i in 0..17 {
        let (_, count) = car_setup_index(i, CAR_SETUP_DEFAULT[i]);
        for idx in [0, 1, count / 2, count - 1] {
            let v = car_setup_value(i, idx);
            assert_eq!(car_setup_index(i, v).0, idx, "setting {i} index {idx}");
        }
    }
}
