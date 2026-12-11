//! Add-on cars of the original's mods and the profile round trip (`RE/notes/savegame.md` §4.7b).
//!
//! A mod car is a whole 1648-byte `nfs5.car` record in the profile's `.sav`, edited under a donor's
//! id (or an id the catalogue lacks): Load 0x4EE6A0 copies the FE car object whole and every reader
//! takes the object's own record (0x529FD0). The port keeps it (`OwnedCar::saved`) and writes the
//! profile back byte for byte where the session changed nothing (`save::LoadedProfile`).
use nfs_assets::GamePaths;
use nfs_formats::fedata::CAR_RECORD_SIZE;
use nfs_formats::sav::SaveFile;
use nfs_game::career::{Career, CareerTables};
use nfs_game::save::{car, career_from_sav, career_to_sav_with, remember_loaded, side_from_sav, Profile};

fn tables() -> Option<CareerTables> {
    let paths = GamePaths::locate().ok()?;
    CareerTables::load(&paths).ok()
}

/// The race goldens' pristine profile (`tests/data/8DRIVER.sav`).
fn pristine() -> Vec<u8> {
    std::fs::read(std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/data/8DRIVER.sav")).unwrap()
}

/// `LoadInfo` then `SaveInfo` with nothing done in between: the career and side state the port
/// reads, the file remembered, the file the port writes.
fn load(data: &[u8], t: &CareerTables, stem: &str) -> (Career, nfs_game::save::SaveSide, Profile) {
    let s = SaveFile::parse(data).unwrap();
    let c = career_from_sav(&s, t);
    let mut side = side_from_sav(&s);
    let p = Profile::from_stem(stem).unwrap();
    remember_loaded(&mut side, s, &c, t, &p);
    (c, side, p)
}

fn round_trip(data: &[u8], t: &CareerTables, stem: &str) -> Vec<u8> {
    let (c, side, p) = load(data, t, stem);
    career_to_sav_with(&c, t, &p, &side).write()
}

/// Write `s` into the record of the first garage car at record offset `at` (a NUL-terminated field).
fn put_str(rec: &mut [u8], at: usize, len: usize, s: &str) {
    rec[at..at + len].fill(0);
    rec[at..at + s.len()].copy_from_slice(s.as_bytes());
}

/// The pristine profile with its garage car turned into an add-on car, as a modder makes one: the
/// record's name, `.loc` key, model, sim, showcase, logo, sound set and price edited, the id `id`.
fn modded(t: &CareerTables, id: u16) -> Vec<u8> {
    let mut s = SaveFile::parse(&pristine()).unwrap();
    let p = s.player.as_mut().unwrap();
    let rec = &mut p.cars[0].image[car::RECORD..car::RECORD + CAR_RECORD_SIZE];
    rec[0..2].copy_from_slice(&id.to_le_bytes());
    put_str(rec, 0x02, 50, "'70 914/6 GT");
    put_str(rec, 0x4D, 50, "1970914-6gt");
    put_str(rec, 0x7F, 50, "914-6GT");
    put_str(rec, 0xB1, 50, "914-6GT");
    put_str(rec, 0xE3, 50, "914-6GT-1");
    put_str(rec, 0x179, 57, "sd914gt");
    rec[0x208..0x20C].copy_from_slice(&23_456u32.to_le_bytes());
    assert!(t.car(id).is_none_or(|e| e.display_name != "'70 914/6 GT"));
    s.write()
}

/// A stock profile comes back byte for byte: the pristine seed (a port-written file of before the
/// market module, its car with the stock list empty — PORT-DEVIATION D40 rebuilds that list in
/// memory only) is written as it was read.
#[test]
fn a_stock_profile_round_trips_byte_for_byte() {
    let Some(t) = tables() else {
        eprintln!("skipping: no game data");
        return;
    };
    let data = pristine();
    assert!(round_trip(&data, &t, "8DRIVER") == data, "8DRIVER.sav re-saved unchanged");
}

/// The garage car is the record the profile carries, not the catalogue's of its id: the name, the
/// model, the sim, the sound set and the price (0x4F5C30 `car+6`, 0x4EEDA0 `+0x83` / `+0xB5` /
/// `+0x17D`, 0x4F8E50 `+0x20C`); the profile round-trips, and a career change (a race's 3000 km)
/// writes the record back as it was.
#[test]
fn an_add_on_car_keeps_its_own_record() {
    let Some(t) = tables() else {
        eprintln!("skipping: no game data");
        return;
    };
    let donor = SaveFile::parse(&pristine()).unwrap().player.unwrap().cars[0].car_id();
    let data = modded(&t, donor);
    let (mut c, side, p) = load(&data, &t, "8DRIVER");
    let o = &c.garage[0];
    assert_eq!(o.car_id, donor, "the record keeps the donor's id");
    let r = o.record(&t).unwrap();
    assert_eq!((r.display_name.as_str(), r.model.as_str(), r.sim.as_str(), r.sound_set.as_str(), r.price), ("'70 914/6 GT", "914-6GT", "914-6GT", "sd914gt", 23_456));
    assert_ne!(t.car(donor).unwrap().display_name, r.display_name, "the catalogue's donor is another car");
    assert!(c.value_of(&t, o).unwrap() >= 23_456 * 5 / 100, "the value starts from the record's price");
    assert!(career_to_sav_with(&c, &t, &p, &side).write() == data, "the mod profile re-saved unchanged");

    c.garage[0].mileage += 3000;
    let out = career_to_sav_with(&c, &t, &p, &side);
    let back = &out.player.as_ref().unwrap().cars[0];
    let before = &SaveFile::parse(&data).unwrap().player.unwrap().cars[0];
    assert_eq!(back.image[car::RECORD..car::RECORD + CAR_RECORD_SIZE], before.image[car::RECORD..car::RECORD + CAR_RECORD_SIZE], "the record is written back as loaded");
    assert_eq!(back.field_u32(car::MILEAGE), before.field_u32(car::MILEAGE) + 3000);
    assert_eq!(career_from_sav(&out, &t).garage[0].record(&t).unwrap().display_name, "'70 914/6 GT");
}

/// An id the catalogue lacks (the 928 mod's 224…239) loads, sorts, prices, lists and saves on its
/// own record: no zeroed record, no panic; a port-built car of such an id has no record and is
/// left out of whatever needs one.
#[test]
fn an_unknown_car_id_neither_zeroes_nor_panics() {
    let Some(t) = tables() else {
        eprintln!("skipping: no game data");
        return;
    };
    let id = (200..u16::MAX).find(|i| t.car(*i).is_none()).unwrap();
    let data = modded(&t, id);
    let (mut c, side, p) = load(&data, &t, "8DRIVER");
    let o = &c.garage[0];
    assert_eq!(o.car_id, id);
    assert_eq!(o.record(&t).unwrap().model, "914-6GT");
    assert!(!o.stock.is_empty(), "the stock list comes from the record's own +0x3BC (0x4EE9A0)");
    assert!(c.value_of(&t, o).is_some());
    assert_eq!(c.owned_list(&t, true), vec![0]);
    c.sort_garage(&t);
    assert!(career_to_sav_with(&c, &t, &p, &side).write() == data, "re-saved unchanged");

    // a port-built car of that id: no record anywhere, nothing breaks
    c.garage.push(nfs_game::career::OwnedCar::construct(&t, id, 0, 0));
    assert!(c.garage[1].record(&t).is_none());
    assert!(c.value_of(&t, &c.garage[1]).is_none());
    c.sort_garage(&t);
    let out = career_to_sav_with(&c, &t, &p, &side);
    assert_eq!(out.player.as_ref().unwrap().cars.len(), 2);
    assert_eq!(career_from_sav(&out, &t).garage.iter().filter(|o| o.record(&t).is_some_and(|r| r.model == "914-6GT")).count(), 1);
}

/// **TEST GLUE**: real mod profiles (`NFS_MOD_SAVES`, `:`-separated `.sav` paths — the original's
/// add-on car saves are not ours to ship) load with their own records and re-save byte for byte.
#[test]
fn real_mod_profiles_round_trip() {
    let (Some(t), Ok(list)) = (tables(), std::env::var("NFS_MOD_SAVES")) else {
        eprintln!("skipping: no game data or no NFS_MOD_SAVES");
        return;
    };
    for path in list.split(':').filter(|p| !p.is_empty()) {
        let data = std::fs::read(path).unwrap();
        let stem = std::path::Path::new(path).file_stem().unwrap().to_string_lossy().to_string();
        let (c, _, _) = load(&data, &t, &stem);
        for o in &c.garage {
            let r = o.record(&t).unwrap();
            eprintln!("{stem}: garage car id {} name {:?} model {:?} sim {:?} sound {:?}", o.car_id, r.display_name, r.model, r.sim, r.sound_set);
        }
        assert!(round_trip(&data, &t, &stem) == data, "{path} re-saved unchanged");
    }
}
