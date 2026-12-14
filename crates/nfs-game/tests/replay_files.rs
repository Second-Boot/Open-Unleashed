//! Refactor guard for the replay / save readers (`review/nfs-game.md` batch 6: D4, E1).
//!
//! The fixtures in `tests/data/` were written by master 059e30ae: the three `.prpl` / `.rpl` pairs by
//! autotest races (`porsche <track> 993 --autotest 8 --opponents 3`, the save dir a copy of
//! `fe_save_pristine`), `8DRIVER.sav` the profile of that save dir. The digests below are what the
//! master readers made of them; a reader change must keep every one. Re-pinned 2026-10-17 for
//! `CarRecord::livery` (file version 4): the `Debug` digests now print `livery: None`, and a written
//! file is version 4; the `.rpl` bytes the port writes are unchanged. Re-pinned 2026-10-22 for `ReplaySetup::file_car` (the `Debug`
//! digests print it; a master-written file has no `.FILENAME`, so it reads `None`); the network file's written bytes are unchanged.
//! Re-pinned 2026-12-04 for `ReplaySetup::car_record` (section 3, the player's own `nfs5.car` record of a
//! mod car): the `Debug` digests print `car_record: None`; every written byte (`.prpl` round trip, the
//! network file, its `.rpl`) is unchanged.
//! Re-pinned 2026-12-05 for `ReplaySetup::speed_units` (section 4, the block's `SPEEDUNITS`): the `Debug` digests
//! print `speed_units: None` (a master-written `.rpl` has no slot fields, so no recorded units); every written byte
//! (`.prpl` round trip, the network file, its `.rpl`) is unchanged.
//! Re-pinned 2026-12-05 for `ReplaySetup::display` (section 5, the block's Display globals `0x657DB8…0x657DF0`): the
//! `Debug` digests print `display: None` (a master-written `.rpl` has no slot fields, so no recorded globals); every
//! written byte (`.prpl` round trip, the network file, its `.rpl`) is unchanged.
//! Re-pinned 2026-12-14 for `ReplaySetup::{cabrio_down, passenger}` (section 6, the block's `.CABRIODOWN` / `.PASSENGER` of
//! the player's slot): the `Debug` digests print `cabrio_down: None, passenger: None` (a master-written `.rpl` has no slot
//! fields); with those two printed fields stripped every old digest came out again, and every written byte (`.prpl` round
//! trip, the network file, its `.rpl`) is unchanged.
use nfs_game::replay::{self, CarRecord, NetSeat, NetSetup, NetTraffic, ReplayFile, ReplaySetup};

/// FNV-1a 64 — a stable digest with no dependency.
fn fnv(b: &[u8]) -> u64 {
    b.iter().fold(0xcbf2_9ce4_8422_2325u64, |h, &x| (h ^ x as u64).wrapping_mul(0x0100_0000_01b3))
}

fn digest<T: std::fmt::Debug>(v: &T) -> u64 {
    fnv(format!("{v:?}").as_bytes())
}

fn data(name: &str) -> Vec<u8> {
    std::fs::read(std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/data").join(name)).unwrap()
}

/// What the port reader gives for every prefix of `d` (and the whole), folded into one digest.
fn prefix_digest(d: &[u8]) -> u64 {
    let mut h = Vec::new();
    for n in 0..=d.len() {
        h.extend_from_slice(&digest(&ReplayFile::parse(&d[..n])).to_le_bytes());
    }
    fnv(&h)
}

const TRACKS: [&str; 3] = ["alps", "coastal", "monaco1"];

/// `(parse, every prefix)` digests of the master-written `.prpl`s.
const PRPL: [(u64, u64); 3] = [(0x5997_a805_e6fb_bea8, 0x4aac_fd48_1e88_526f), (0xa626_824d_baf7_9402, 0x3319_ca90_e6a4_7815), (0xeebc_ba40_a085_206c, 0xeee6_590a_b54b_721f)];
/// `parse_original_rpl` digest of the master-written `.rpl`s, and of the prefixes around the snapshot.
const RPL: [(u64, u64); 3] = [(0x2be0_e086_43a3_23ae, 0xd1bb_fb26_ebba_8ffe), (0x4b23_c013_c9f6_1aa6, 0x7d42_b833_e3a9_fc5e), (0x8005_82ab_d914_d4a8, 0x8bb0_ddab_6108_6c8f)];

#[test]
fn master_written_port_replays_parse_and_reserialise_to_the_same_bytes() {
    let mut all = Vec::new();
    for t in TRACKS {
        let d = data(&format!("replays/{t}.prpl"));
        let f = ReplayFile::parse(&d).unwrap_or_else(|| panic!("{t}.prpl parses"));
        // the fixtures are version 3 (no livery byte): they read with every livery absent, and the
        // version-4 file written from them reads back to the same thing
        assert_eq!(u32::from_le_bytes(d[8..12].try_into().unwrap()), 3);
        let cars = f.setup.player.iter().chain(f.setup.opponent_cars.iter().flatten());
        assert!(cars.into_iter().all(|c| c.livery.is_none()), "{t}.prpl: a version-3 record has no livery");
        assert_eq!(ReplayFile::parse(&f.write()).as_ref(), Some(&f), "{t}.prpl round-trips through version 4");
        let got = (digest(&f), prefix_digest(&d));
        println!("prpl {t}: {got:#x?}");
        all.push(got);
    }
    assert_eq!(all, PRPL);
}

#[test]
fn master_written_original_replays_parse_as_before() {
    let mut all = Vec::new();
    for t in TRACKS {
        let d = data(&format!("replays/{t}.rpl"));
        let whole = replay::parse_original_rpl(&d).unwrap_or_else(|| panic!("{t}.rpl parses"));
        assert_eq!(whole.0.speed_units, None, "{t}.rpl: no slot fields, no recorded units");
        assert_eq!(whole.0.display, None, "{t}.rpl: nor Display globals");
        let mut h = Vec::new();
        for n in (0..replay::SNAPSHOT_LEN + 64).chain([d.len() - 1]) {
            h.extend_from_slice(&digest(&replay::parse_original_rpl(&d[..n])).to_le_bytes());
        }
        let got = (digest(&whole), fnv(&h));
        println!("rpl {t}: {got:#x?}");
        all.push(got);
    }
    assert_eq!(all, RPL);
}

fn net_file() -> ReplayFile {
    let car = |id: u16, skill: bool| CarRecord {
        car_id: id,
        paint: [1, 2, 3],
        name: format!("car{id}"),
        grid: Some(2),
        decal: 5,
        personality: i16::from(skill),
        difficulty: 1.0,
        skill: skill.then_some([[0.5, 0.1], [0.6, 0.2], [0.7, 0.3], [0.8, 0.4]]),
        parts: Some(vec![11, 12, 13]),
        part_damage: vec![1.0, 2.0, 3.0],
        damage: [1.0; 10],
        setup: Some([0.5; 17]),
        livery: None,
    };
    let net = NetSetup {
        local_index: 1,
        grid: Some(u32::MAX),
        seats: vec![
            NetSeat { race_index: 0, name: "HOST".into(), grid: Some(2), words: vec![(0x13D, vec![0x3939_3339, 0]), (0x225, vec![0xFF11_2233])] },
            NetSeat { race_index: 2, name: "THIRD".into(), grid: None, words: vec![] },
        ],
        traffic: vec![NetTraffic { model: "EAS10".into(), name: b"Bus".to_vec(), colour: 0xFF8C_8C90 }],
        camera0: Some(vec![0, 1, 2, 3]),
        own_words: vec![(0x13D, vec![0x3132_3334, 0]), (0x24F, vec![1])],
        fe_txt: vec![("time".into(), 1), ("weather".into(), 0)],
    };
    let setup = ReplaySetup {
        track: "coastal".into(),
        car: "993".into(),
        sim: "993turbo".into(),
        car_id: 154,
        paint: [1, 2, 3],
        laps: 1,
        opponents: 2,
        traffic: 1,
        damage: true,
        seed: 8165,
        skill: 1,
        driver_name: "ANNA".into(),
        net: Some(net),
        race_type: Some(3),
        fegame_type: Some(9),
        camera: Some(vec![1, 0, 2, 7]),
        player: Some(car(154, false)),
        opponent_cars: Some(vec![car(30, true), car(31, false)]),
        scene: Some(3),
        derby: Some(true),
        nocollision: Some(false),
        transmission: Some(false),
        opponent_transmission: Some(true),
        mission: Some([3011, 0, 0, 3012, 3013, 0, 90, -1, -1, 5, 2, 0]),
        ..Default::default()
    };
    ReplayFile { setup, final_tick: 640, stream: (0..200).map(|i| (i % 251 + 1) as u8).collect() }
}

/// A network race's file with every optional section (`NetSetup` with seats / traffic / camera0 /
/// own words / fe.txt, the launch block, the car records, the mission): the bytes master wrote and
/// what the reader makes of every prefix.
const NET: (u64, u64, u64, u64) = (0x4892_63f3_7273_cb45, 0x7c24_48da_184d_7869, 0x936e_708d_316a_5f17, 0x9664_21d7_d00c_1a8c);

#[test]
fn a_network_replay_reads_back_as_master_wrote_it() {
    let f = net_file();
    let d = f.write();
    assert_eq!(ReplayFile::parse(&d).as_ref(), Some(&f));
    let rpl = replay::original_rpl(&f.setup, f.final_tick, &f.stream, replay::Ramp::default(), 4);
    let got = (fnv(&d), prefix_digest(&d), fnv(&rpl), digest(&replay::parse_original_rpl(&rpl)));
    println!("net: {got:#x?}");
    assert_eq!(got, NET);
}

/// `8DRIVER.sav` through the port's career conversion and back: the `Career` / side it reads and the
/// bytes it writes again. *(The written digest moved with PA-SRV2: `Chronicle.Year` is written as the
/// index 0, no longer the career's 1950; the career and side digests did not move. Moved again with
/// the side carries `UserList.NameInput`'s text, and the dead-zone `.Max` a file does not
/// carry starts at 127 (the clamp of 0x80, 0x4BC240) with the selection written; the career digest did not move. Moved again
/// with PA-STOCK: a `.sav` kept its part lists as written, the stock list no longer rebuilt on load; and back with REG-PHYS:
/// a car with no stock list gets its stock parts on load again (PORT-DEVIATION D40), the digests of before PA-STOCK.
/// Moved again with PA-SAVNET: the setup accessors are written as range indices (0x4BC460) and custom well 0 as
/// 0xFF3FBFBF (0x4C3BC7); the career and side digests did not move. Moved again with MOD-CARREC: a loaded car
/// keeps its FE car object (`OwnedCar::saved`) and the side its `loaded` slot — with both left out of the Debug
/// text the career and side digests are the ones before (0x9901…68d3, 0x70f4…cec6) — and a car the session did
/// not touch writes its part lists as read, so this file's car goes back with its empty stock list (removed 0 /
/// installed 1), D40's rebuilt list staying in memory. Moved again with MOD-ASSETS: the career carries the
/// profile's own eligible lists (`Career::saved_eligible`, 0x504A70 reads the loaded table), printed in its Debug
/// text; the side and written digests did not move. Moved again with CD-EMPTY: the side's playlist is an
/// `Option` (a module's list, empty too, against no module), so its Debug text reads `Some(..)`; the career and
/// written digests did not move.)*
const SAV: (u64, u64, u64) = (0x059d_9c5f_e1a1_1c6b, 0xec29_9112_4d45_9b7e, 0x75b4_3aff_9690_03c3);

#[test]
fn a_master_written_save_converts_as_before() {
    // the conversion reads the data's career tables (`nfs5.car` / `.trn` / `.fac` / `.prt` and the strings), so the digests
    // belong to a data set: the same on the retail data and the repack, unknown data fails (`need_data_set!`)
    let (root, _) = nfs_devdata::need_data_set!();
    let t = nfs_game::career::CareerTables::load(&nfs_assets::GamePaths { root }).expect("career tables");
    let d = data("8DRIVER.sav");
    let s = nfs_formats::sav::SaveFile::parse(&d).unwrap();
    let c = nfs_game::save::career_from_sav(&s, &t);
    let side = nfs_game::save::side_from_sav(&s);
    let p = nfs_game::save::Profile::from_stem("8DRIVER").unwrap();
    let back = nfs_game::save::career_to_sav_with(&c, &t, &p, &side).write();
    let got = (digest(&c), digest(&side), fnv(&back));
    println!("sav: {got:#x?}");
    assert_eq!(got, SAV);
}
