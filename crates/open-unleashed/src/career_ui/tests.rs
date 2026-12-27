use super::*;

/// **one load path**: start-up (`load_from`) and every front-end entry's reload
/// (`switch_profile`, 0x4D3B52) give the same career from the same `.sav` — the installed parts
/// in the loader's sort (0x4EE853…0x4EE8AE) both times — and a retired `career.json` beside it
/// is folded in once and set aside.
#[test]
fn start_up_and_a_front_end_entry_load_the_same_career() {
    let Ok(paths) = GamePaths::locate() else {
        eprintln!("skipping: original game data not found");
        return;
    };
    let dir = std::env::temp_dir().join(format!("nfs-onepath-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    let tables = CareerTables::load(&paths).unwrap();
    let car_id = tables.catalog.iter().find(|c| !c.sim.is_empty() && !c.paint_sets.is_empty()).unwrap().id;
    let mut c = Career::default();
    let mut owned = nfs_game::career::OwnedCar::construct(&tables, car_id, 0, 11_000);
    owned.parts.reverse();
    c.garage.push(owned.clone());
    c.money = 77_777;
    let stage = tables.missions[0].stage;
    for i in (0..tables.missions.len()).filter(|i| tables.missions[*i].stage == stage) {
        c.record_mission(&tables, i, true);
    }
    let p = Profile::new("Hans", 4);
    nfs_game::save::write_profile(&dir, &p, &nfs_game::save::career_to_sav(&c, &tables, &p)).unwrap();
    // the retired JSON, with the accepted stage the `.sav` of before had no field for
    let mut v = serde_json::to_value(&c).unwrap();
    v["promotions_accepted"] = serde_json::json!([stage]);
    let json = dir.join("career.json");
    std::fs::write(&json, serde_json::to_vec(&v).unwrap()).unwrap();

    let mut ui = CareerUi::load_from(&paths, dir.clone(), Some(&json)).unwrap();
    assert_eq!(ui.profile, p, "player.lst's profile");
    assert!(!json.exists(), "migrated once");
    let started = ui.career.clone();
    assert_eq!(started.money, 77_777);
    assert_ne!(started.garage[0].parts, owned.parts, "the reversed list comes back sorted");
    let last = tables.missions.iter().rposition(|m| m.stage == stage).unwrap();
    assert!(started.prize_taken[last], "the JSON's accepted stage, now `fac+0xC = −1`");
    assert!(ui.switch_profile(&p));
    assert_eq!(ui.career, started, "the front-end entry's reload is the start-up load");
    let again = CareerUi::load_from(&paths, dir.clone(), Some(&json)).unwrap();
    assert_eq!(again.career, started, "a restart too");
    let _ = std::fs::remove_dir_all(&dir);
}

/// `CREATEPLAYERDONE` / `SETNAMETHENBACK` / `REMOVEPLAYER` over their three helpers:
/// 0x4DE5B0 refuses a taken name, `LoadInfo` reads the file back, 0x4DE8A0 deletes it.
#[test]
fn profiles_are_made_loaded_and_removed() {
    let Ok(paths) = GamePaths::locate() else {
        eprintln!("skipping: original game data not found");
        return;
    };
    let dir = std::env::temp_dir().join(format!("nfs-profiles-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    let mut ui = CareerUi::load(&paths).unwrap();
    ui.save_dir = dir.clone();
    ui.career.money = 1;
    assert!(ui.create_profile("Hans", 8));
    assert!(dir.join("8Hans.sav").exists());
    assert_eq!(ui.career.money, 11_000, "the pristine career");
    assert!(!ui.create_profile("Hans", 3), "a taken name, whatever the picture");
    ui.career.money = 5;
    let p = Profile::new("Hans", 8);
    assert!(ui.switch_profile(&p));
    assert_eq!(ui.career.money, 11_000);
    assert_eq!(nfs_game::save::read_player_lst(&dir).as_deref(), Some("8Hans"));
    nfs_game::save::delete_profile(&dir, &p).unwrap();
    assert!(!ui.switch_profile(&p), "806: nothing to load");
    let _ = std::fs::remove_dir_all(&dir);
}

/// N03 / 0x4D3B4A: the first entry skips the profile load, so until the chooser is answered the
/// career is 0x501340's blank (money 11000, nothing owned); the answer's `LoadInfo` brings the
/// profile back.
#[test]
fn the_first_entry_career_is_blank_until_the_chooser_answers() {
    let Ok(paths) = GamePaths::locate() else {
        eprintln!("skipping: original game data not found");
        return;
    };
    let dir = std::env::temp_dir().join(format!("nfs-firstentry-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    let mut ui = CareerUi::load(&paths).unwrap();
    ui.save_dir = dir.clone();
    assert!(ui.create_profile("Hans", 8));
    ui.career.money = 42_000;
    let p = Profile::new("Hans", 8);
    ui.profile = p.clone();
    nfs_game::save::write_profile(&dir, &p, &nfs_game::save::career_to_sav(&ui.career, &ui.tables, &p)).unwrap();
    ui.blank_before_chooser();
    assert_eq!(ui.career.money, 11_000, "0x501340's blank");
    assert!(ui.career.garage.is_empty());
    assert!(ui.switch_profile(&p), "continue");
    assert_eq!(ui.career.money, 42_000, "the profile after the answer");
    let _ = std::fs::remove_dir_all(&dir);
}

/// 0x506AA0 / 0x4FD1A0: `Tournament.EventType` has one row per era reached, the club lists
/// alone once the Evolution is over — and then its index 0 is the classic club list
/// (0x50542B). 0x505570 → 0x5045C0 puts the screen on the first tournament under way.
#[test]
fn event_type_rows_follow_the_era() {
    use nfs_formats::career::Era;
    let Ok(paths) = GamePaths::locate() else {
        eprintln!("skipping: original game data not found");
        return;
    };
    let mut ui = CareerUi::load(&paths).unwrap();
    ui.career = Career::default();
    assert_eq!(ui.event_type_rows(), &[470]);
    ui.career.era = Era::Golden;
    assert_eq!(ui.event_type_rows(), &[470, 471]);
    ui.career.era = Era::Modern;
    assert_eq!(ui.event_type_rows(), &[470, 471, 472]);
    ui.career.evolution_complete = true;
    assert_eq!(ui.event_type_rows(), &[471, 472, 473]);
    let classic_clubs: Vec<i16> = ui.tables.club_tournaments_of(Era::Classic).iter().map(|t| t.id).collect();
    let listed: Vec<i16> = ui.event_type_list(0).iter().map(|t| t.id).collect();
    assert_eq!(listed, classic_clubs);
    ui.career.evolution_complete = false;
    ui.career.era = Era::Classic;
    let era: Vec<i16> = ui.event_type_list(0).iter().map(|t| t.id).collect();
    assert!(era.len() > 1);
    // the second tournament of the era under way: the refresh lands on it
    let second = ui.event_type_list(0)[1].clone();
    let r = nfs_game::career::EventResult { position: 1, prize: 0, bonus: 0, points: [0; 8], earned: [0; 8], times: [0; 8], event: Some(0) };
    ui.career.tournaments.entry(second.id).or_default().events.push(r);
    ui.refresh_tournament(0);
    assert_eq!(ui.current().map(|t| t.id), Some(second.id));
    assert!(!ui.club);
}

/// The picture a player clicks on `createplayer` (`[0x5D8F2C]`, 0x4CF940) is what
/// `CREATEPLAYERDONE` hands 0x4DE5B0 (0x510874): it becomes `[0x5DB748]` (0x4DE82F), so it is
/// both the digit of `<N><name>.sav` and `PlayerInfo`'s picture field, and the profile list
/// reads it back out of the file name. `savegame.md` §2.2, `controls.md` §4.162.
#[test]
fn the_chosen_picture_is_the_file_digit_and_the_saved_field() {
    let Ok(paths) = GamePaths::locate() else {
        eprintln!("skipping: original game data not found");
        return;
    };
    let dir = std::env::temp_dir().join(format!("nfs-picture-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    let mut ui = CareerUi::load(&paths).unwrap();
    ui.save_dir = dir.clone();
    assert!(ui.create_profile("Greta", 5));
    let file = dir.join("5Greta.sav");
    assert!(file.exists());
    let sav = nfs_formats::sav::SaveFile::parse(&std::fs::read(&file).unwrap()).unwrap();
    assert_eq!(sav.player.as_ref().map(|p| p.picture), Some(5));
    // `savegame.md` "Genuine save 2026-09-28": the creation save is the one `SaveInfo` the
    // original makes before `[0x691DC8]` (`player_name`) is ever set to the typed name — the
    // preceding `LoadInfo("XXDefXX", true)` leaves it as the whole template stem, and only the
    // *next* load (this port's `switch_profile`, below) corrects it in memory. `driver_name`
    // is unaffected (0x5012B0 sets it directly) — genuine file and port agree on it already.
    assert_eq!(sav.player.as_ref().map(|p| p.player_name.as_str()), Some(nfs_game::save::TEMPLATE_STEM), "the creation save's player_name quirk");
    assert_eq!(sav.player.as_ref().map(|p| p.driver_name.as_str()), Some("Greta"));
    let listed = nfs_game::save::list_profiles(&dir);
    assert_eq!(listed, vec![Profile::new("Greta", 5)]);
    assert!(ui.switch_profile(&listed[0]));
    assert_eq!(ui.profile.picture, 5);
    // the normal save path is unchanged: once the profile is loaded, a later save carries the
    // real name again, exactly as the original's own next `LoadInfo` does in memory
    ui.save();
    let sav2 = nfs_formats::sav::SaveFile::parse(&std::fs::read(&file).unwrap()).unwrap();
    assert_eq!(sav2.player.as_ref().map(|p| p.player_name.as_str()), Some("Greta"), "every later save is correct");
    let _ = std::fs::remove_dir_all(&dir);
}

/// `Tournament`'s front-end dwords (`savegame.md` §4.3): the selected tournament `[0x691E6C]`
/// is the record's index in the table and comes back as the screen's row; the next event
/// `[0x691E7C]` comes back as the `Tournament.RemainingTracks` row that stands for it; the
/// running pair is −1 unless a tournament event was launched (0x503940 at 0x4D5B4A).
#[test]
fn the_tournament_selection_rides_in_the_save() {
    let Ok(paths) = GamePaths::locate() else {
        eprintln!("skipping: original game data not found");
        return;
    };
    let dir = std::env::temp_dir().join(format!("nfs-tourfe-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    let mut ui = CareerUi::load(&paths).unwrap();
    ui.save_dir = dir.clone();
    ui.career = Career::default();
    assert!(ui.tournaments().len() >= 2, "the classic era lists several tournaments");
    ui.t_idx = 1;
    let t = ui.current().unwrap().clone();
    let table_index = ui.tables.tournaments.iter().position(|x| x.id == t.id).unwrap() as u32;
    ui.side.tournament.next_event = ui.career.remaining_event(&t, 1).unwrap() as u32;
    ui.save();
    let sav = nfs_formats::sav::SaveFile::parse(&std::fs::read(ui.profile.path(&dir)).unwrap()).unwrap();
    let tm = sav.tournament.as_ref().unwrap();
    assert_eq!(tm.selected, table_index);
    assert_eq!(tm.remaining_tracks, ui.side.tournament.next_event);
    assert_eq!((tm.current_event, tm.current_tournament), (-1, -1), "nothing launched");
    // …and back: the screen's row and the remaining-events row
    ui.t_idx = 0;
    let fe = nfs_game::save::side_from_sav(&sav).tournament;
    assert_eq!(ui.apply_tournament_fe(fe), Some(1));
    assert_eq!(ui.t_idx, 1);
    // a pair a file carried (the launch's save, 0x4D52EA after 0x503940) is only globals: no
    // race comes back from it, and the next save writes it again (0x503A50 is the only reset)
    ui.side.tournament.current_event = 2;
    ui.side.tournament.current_tournament = table_index as i32;
    ui.save();
    assert!(ui.pending.is_none(), "not turned back into a race");
    let sav = nfs_formats::sav::SaveFile::parse(&std::fs::read(ui.profile.path(&dir)).unwrap()).unwrap();
    let tm = sav.tournament.as_ref().unwrap();
    assert_eq!((tm.current_event, tm.current_tournament), (2, table_index as i32));
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn first_classic_tournament_flow() {
    let Ok(paths) = GamePaths::locate() else {
        eprintln!("skipping: original game data not found");
        return;
    };
    let mut ui = CareerUi::load(&paths).unwrap();
    // the profile's `.sav` and `player.lst` go to a scratch dir, never the real save dir
    let dir = std::env::temp_dir().join(format!("nfs-career-ui-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    ui.save_dir = dir.clone();
    ui.career = Career::default();
    assert_eq!(ui.career.money, 11_000);
    let list = ui.tournaments();
    assert_eq!(list[0].id, 1, "356 Challenge first");
    assert!(
        list.iter().all(|t| !t.is_hidden()),
        "finales are not listed"
    );
    // no car yet: the car row offers the eligible 356s at the dealer
    ui.row = 1;
    let choices = ui.car_choices();
    assert!(matches!(choices[0], CarChoice::Buy(_, _)));
    let CarChoice::Buy(id, price) = choices
        .iter()
        .find(|c| matches!(c, CarChoice::Buy(_, 11_000)))
        .unwrap()
        .clone()
    else {
        unreachable!()
    };
    assert_eq!(ui.career.year, 1950);
    ui.car_sel = choices
        .iter()
        .position(|c| *c == CarChoice::Buy(id, price))
        .unwrap();
    assert!(ui.activate().is_none(), "buying does not start a race");
    assert_eq!(ui.career.money, 0);
    assert_eq!(ui.career.garage.len(), 1);
    assert!(matches!(
        ui.car_choices()[ui.car_sel],
        CarChoice::Owned(0, _)
    ));
    // parts row: the 356 has engine-group parts on offer
    ui.row = 2;
    let n_parts = ui.part_choices().len();
    assert!(n_parts > 10, "{n_parts} parts for the 356");
    ui.career.money = 100_000;
    let pid = ui.part_choices()[0].id;
    let price = ui.career.part_buy_price(&ui.part_choices()[0].clone());
    // Enter fills the transaction list, Backspace pays for it (the original's parts.lay flow)
    assert!(ui.activate().is_none());
    assert_eq!(ui.basket, vec![pid]);
    assert_eq!(ui.basket_total(), price);
    // a new car carries copies of its stock parts (0x4EE9A0)
    let stock_fitted = ui.career.garage[0].parts.clone();
    assert!(!stock_fitted.is_empty());
    assert!(ui.career.spares.is_empty(), "nothing is bought before the list is accepted");
    assert!(ui.activate().is_none());
    assert!(ui.basket.is_empty(), "Enter again takes it back out");
    assert!(ui.activate().is_none());
    assert_eq!(ui.career.garage[0].parts, stock_fitted);
    ui.back();
    // bought and installed: the part it replaces (0x518510) goes to the inventory
    assert!(ui.career.garage[0].parts.contains(&pid));
    let fitted = ui.career.garage[0].parts.len();
    assert_eq!(fitted + ui.career.spares.len(), stock_fitted.len() + 1);
    assert_eq!(ui.career.money, 100_000 - price);
    assert!(ui.basket.is_empty());
    assert!(ui.message.starts_with("INSTALLED"));
    ui.row = 1;
    let req = ui.activate().expect("event starts");
    // the race gets every installed part, the stock copies with the bought one (0x49CB50)
    assert_eq!(req.parts.len(), fitted);
    assert_eq!(req.opponents.len(), 7);
    assert!(["farmland", "coastal"].contains(&req.track_file.as_str()));
    assert!(
        req.opponents
            .iter()
            .all(|o| (0.3..=1.0).contains(&o.difficulty))
    );
    assert_eq!(req.laps, 1, "point-to-point stage");
    assert!(ui.pending.is_some());
    ui.finish(&[0, 1, 2, 3, 4, 5, 6, 7], &[6400; 8], &[true; 8], &mut nfs_game::opponents::FeRng::new(1));
    assert!(ui.pending.is_none());
    let st = ui.career.state(1);
    assert_eq!(st.events.len(), 1);
    assert_eq!(st.events[0].position, 1);
    assert_eq!(ui.career.garage[0].mileage, 3000);
    assert!(ui.career.money > 0);
    assert!(ui.message.starts_with("RESULT: P1"));
    // **Ported as the original, 2026-09-28** (`savegame.md` "Save timing, ported
    // 2026-09-28"): the original writes the profile only at a race launch, `LOADGAMEBUTTON`
    // or profile creation — a race's own result (`finish`) stays in memory. The disk file
    // still carries what `activate()`'s own launch (0x4D52EA) saved: the fee paid and the
    // parts installed, but no mileage/win/prize from the race just run.
    let load = |ui: &CareerUi| nfs_game::save::load_profile_career(&dir, &ui.profile, &ui.tables).expect("the launch saved the profile").0;
    let on_disk = load(&ui);
    assert_ne!(on_disk, ui.career, "the race's own result is not saved yet");
    assert_eq!(on_disk.garage[0].mileage, 0, "disk still holds the pre-race launch save");
    assert_eq!(on_disk.money, 100_000 - price, "disk still holds the launch-time money, not the prize");
    // `LOADGAMEBUTTON` (0x510AF0) is the plain "save now": it catches the result up
    ui.save();
    let caught_up = load(&ui);
    assert_eq!((caught_up.money, caught_up.garage[0].mileage, caught_up.state(1).events.len()), (ui.career.money, 3000, 1));
    let _ = std::fs::remove_dir_all(&dir);
}

/// `0x4EBDA0` reads a tournament/finale opponent's `.RACENUMBER` straight out of the table
/// (`TournamentOpponent::decal`, `+0x52` — `car-model.md` §5.3, read 2026-09-27): it is not
/// drawn, so `event_request` must carry the table's own value, in table order, not −1.
#[test]
fn tournament_opponent_decal_comes_from_the_table() {
    let Ok(paths) = GamePaths::locate() else {
        eprintln!("skipping: original game data not found");
        return;
    };
    let mut ui = CareerUi::load(&paths).unwrap();
    ui.career = Career::default();
    // tournament 27 (`nfs5.trn` read directly): six of its seven opponents carry a plate
    let t = ui.tables.tournaments.iter().find(|t| t.id == 27).cloned().expect("tournament 27 ships");
    assert!(
        t.opponents.iter().filter(|o| o.decal != -1).count() >= 6,
        "the table itself: {:?}",
        t.opponents.iter().map(|o| o.decal).collect::<Vec<_>>()
    );
    let car = ui.tables.car(t.opponents[0].car_id as u16).unwrap().clone();
    let req = ui.event_request(car, &t, 0, None, false, false).expect("tournament 27's first event");
    assert_eq!(req.opponents.len(), t.opponents.len(), "no opponent record was dropped");
    for (o, table) in req.opponents.iter().zip(t.opponents.iter()) {
        assert_eq!(o.decal, table.decal as i32, "opponent driver {}", table.driver);
    }
    assert!(req.opponents.iter().any(|o| o.decal != -1));
}

/// `0x4EC1A0` builds a mission opponent's car like a used-car-market car (`career.md` §10.5a,
/// `nfs_game::career::used_car_trim`): the decal is a draw, not fixed at −1, and it lands on
/// exactly what `used_car_trim` alone would give the same generator.
#[test]
fn mission_opponent_decal_is_drawn_not_fixed() {
    let Ok(paths) = GamePaths::locate() else {
        eprintln!("skipping: original game data not found");
        return;
    };
    let ui = CareerUi::load(&paths).unwrap();
    // mission "2m07" (`nfs5.fac` read directly) ships three opponents
    let m = ui.tables.missions.iter().find(|m| m.code == "2m07").expect("mission 2m07 ships");
    assert_eq!(m.opponents.len(), 3);
    let mut seed = 3u32;
    let mut rand = move || {
        seed ^= seed << 13;
        seed ^= seed >> 17;
        seed ^= seed << 5;
        seed >> 8
    };
    let mut crt_seed = 5u32;
    let mut crt = move || {
        crt_seed ^= crt_seed << 13;
        crt_seed ^= crt_seed >> 17;
        crt_seed ^= crt_seed << 5;
        crt_seed >> 8
    };
    let mut saw_plate = false;
    let mut expect = seed;
    let mut expect_rand = move || {
        expect ^= expect << 13;
        expect ^= expect >> 17;
        expect ^= expect << 5;
        expect >> 8
    };
    let mut expect_crt_seed = 5u32;
    let mut expect_crt = move || {
        expect_crt_seed ^= expect_crt_seed << 13;
        expect_crt_seed ^= expect_crt_seed >> 17;
        expect_crt_seed ^= expect_crt_seed << 5;
        expect_crt_seed >> 8
    };
    for (per, car_id) in &m.opponents {
        let car = ui.tables.car(*car_id as u16).unwrap();
        let (want_set, want_trim) = nfs_game::career::used_car_trim(car.paint_sets.len(), car.interior_colours.len(), ui.tables.package_count, &mut expect_rand, &mut expect_crt);
        let o = ui.mission_opponent(*per, *car_id, &mut rand, &mut crt).expect("every listed opponent car resolves");
        assert_eq!(o.paint, car.paint_sets.get(want_set as usize).map(|p| p.colours[0]).unwrap());
        assert_eq!(o.decal, want_trim.decal as i32, "same generator, same draw");
        if o.decal != -1 {
            saw_plate = true;
        }
    }
    assert!(saw_plate, "seed 3 over mission 2m07's three opponents never rolled a plate — pick another seed");
}
