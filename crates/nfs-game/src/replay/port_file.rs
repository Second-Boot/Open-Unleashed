//! The port's own replay file ([`ReplayFile`]): the launch block, the cars' and the network's records.

use super::*;

/// Magic of the port's own replay file.
pub const FILE_MAGIC: &[u8; 8] = b"NFS5PRPL";
/// 2 carries `ReplaySetup::driver_name` (§16.2 / §18.11's gap) — a clean break: the format is the
/// port's own working file, not a distributed one, and a version-1 file fails [`ReplayFile::parse`]
/// rather than silently reading in an unset name. 3 adds the network race's own section
/// ([`NetSetup`], `replay.md` §18.15) after the stream. 4 adds [`CarRecord::livery`]; version 3 files still load.
pub const FILE_VERSION: u32 = 4;
/// The oldest file [`ReplayFile::parse`] still reads (3: no livery in the car records).
pub(super) const OLDEST_VERSION: u32 = 3;

/// Everything the port needs to set the race up again, plus the stream. The original stores the
/// whole `0x6573E8` registry region instead (§6.1); these are the same knobs the port's race setup
/// actually reads.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct ReplaySetup {
    pub track: String,
    /// Car model (`GameData/CarModel/<model>`) and simulation variant.
    pub car: String,
    pub sim: String,
    /// The `nfs5.car` record id, which is what the original's snapshot carries (`.TYPE` of the car
    /// slot, §16.2); the port resolves the model and sim from it when it reads an original `.rpl`.
    pub car_id: u16,
    /// An original `.rpl`'s slot-0 `.FILENAME` (+0x228) and `.SPECNAME` (+0x268): the model and sim names
    /// the original's own loader takes (a race launched by `fe = 0` carries `.TYPE` 0xB, no catalogue id). The
    /// original's race builds the car from these names, never from a record of `.TYPE`, so they win over the
    /// catalogue's of `car_id` (an add-on car under a donor's id plays as itself).
    pub file_car: Option<(String, String)>,
    /// Body colour.
    pub paint: [u8; 3],
    pub laps: u32,
    pub opponents: u32,
    pub traffic: u32,
    pub cops: bool,
    /// `Game.Damage` — the snapshot's `DAMAGE` word (`[0x657A2C]`, registry id 0x20 at +0x644,
    /// `replay.md` §6); the port's own file keeps it in the byte after `mirror` as "damage off"
    /// so that a file written before 2026-09-26 (that byte 0) still reads as on
    pub damage: bool,
    pub backwards: bool,
    pub mirror: bool,
    /// The seed the traffic/AI RNG was started from (`RAND_SEED`'s role in §11).
    pub seed: u32,
    pub skill: u8,
    /// `.DRIVERNAME` (id 0x13B, car slot `+0x17C`, §16.2): `Replay_begin` 0x413CF0's bulk
    /// `memcpy(0x6573E8, 0x5E9A20, …)` restores the whole recorded car-slot block on playback,
    /// this field among it, before the race is built — so an original `.rpl` shows the recording's
    /// driver, not the profile up now (§18.11's gap, closed here). Empty when the file carries
    /// none (the port's own `.prpl` before this field existed).
    pub driver_name: String,
    /// The race was an input-exchange network race: what the launch settled about the other humans
    /// and the road they share (`replay.md` §18.15). `None` for every other race.
    pub net: Option<NetSetup>,
    /// `RACE_TYPE` (`[0x6573EC]`, registry id 0x10 at +0x04): `Replay_begin` 0x413CF0's bulk
    /// restore hands the recording's back, so a playback of a Quick Knockout (3) runs the lap
    /// knockout, of the cops race (1) the cops race, and so on (0 normal, 1 cops, 2 series,
    /// 3 lap knockout, 4 skill test: `modes.md` section 1, 0x4EB470). `None` for a file written before
    /// the field existed: the playback then runs as a single race (PORT-DEVIATION D22, logged).
    pub race_type: Option<u8>,
    /// `FEGAME_TYPE` (`[0x6573E8]`, id 0x30 at +0x00): the launch's `Game.GameType`, also the
    /// recording's after the same restore (0x4EB4DE...0x4EB4E2 writes it). `None` as above: the
    /// playback then answers the front end's current `Game.GameType`.
    pub fegame_type: Option<u8>,
    /// `.CAMERA` (id 0x148, car slot 0 `+0x208`, four dwords, `Camera.1...4`: 0x4EF02A...0x4EF0F5):
    /// the recording's list, `None` for a file that carries none (the last launch's stays).
    pub camera: Option<Vec<u32>>,
    /// The player's car-info record (slot 0): the installed parts, their wear, the seventeen sliders and the
    /// damage the car starts with (`.PARTINDEX` 0x14B, `.PARTDAMAGE` 0x14C, the sliders, `.DAMAGEZONES` 0x14D) -
    /// what the launch's 0x4EEDA0 wrote and 0x49C4C0 / 0x49CB50 / 0x49D290 build the car from. `None` for a file
    /// that carries none: the playback's car is then a fresh catalogue car (PORT-DEVIATION D22, logged).
    pub player: Option<CarRecord>,
    /// The opponents' car-info records (slots 1...8, the plan the race built them from: the draw or the career's
    /// own list). `None` = the file carries none: the playback draws them again (PORT-DEVIATION D22, logged).
    pub opponent_cars: Option<Vec<CarRecord>>,
    /// `SCENENUMBER` (id 0x1C): the `_ST<N>` skill-test scene, 0 = none. `None` = the file carries none.
    pub scene: Option<i16>,
    /// `DERBY` (id 0x1B): the smash-up cheat the race ran under; `None` = the file carries none.
    pub derby: Option<bool>,
    /// `NOCOLLISION` (id 0x29, +0x24): a positional network race's car-car pass skipped.
    pub nocollision: Option<bool>,
    /// `.TRANSMISSION` (id 0x221, `carinfo+0xC`, +0xC of every car slot): the gearbox word the launch wrote
    /// (`Car.Transmission`'s index, 1 = automatic; 0 for the Factory Driver mission 0x1D's own car) — the word
    /// 0x49D290's manual ×1.05 and the shift logic read, from the block `Replay_begin` restores, **not** the
    /// session's option. `None` = the file carries none: the playback takes the option (PORT-DEVIATION D22, logged).
    pub transmission: Option<bool>,
    /// `.TRANSMISSION` of the opponents' slots (+0xC of slot 1…): the option, while the player's own word is 0 in
    /// Factory Driver mission 0x1D (only the player's 0x4EEDA0 call passes that flag, 0x4EBA4D). `None` = the file
    /// carries none: the opponents take the player's word (what the one word served before GB).
    pub opponent_transmission: Option<bool>,
    /// The Factory Driver mission's words the launch wrote into the block (0x4EC040: `FACTORYDRIVERPASSID1..3`
    /// 0xF4…, `FAILID1..3`, `TIMELIMIT`, `DAMAGELIMIT`, `CONEIMIT`, `TCONEPENALTY`, `CHARACTER`, `MINRANK`;
    /// [`MISSION_WORDS`] at their block offsets, [`mission_words`] makes them): the rules the HUD and the summary
    /// read in the playback — **from the block** `Replay_begin` restores, not from the profile's current mission
    /// 0x51AE80 (which no race code calls, `replay.md` §18.18). `None` = not a mission (or a file from before it).
    pub mission: Option<[i32; 12]>,
    /// The player's own `nfs5.car` record (1648 bytes) when it is not the catalogue's of `car_id` — a
    /// profile's add-on car under a donor's id or an id of its own (`savegame.md` §4.7b). The launch's
    /// 0x4EEDA0 wrote the block's `.SOUNDNAME` 0x140, `.BODYSTYLE` 0x24A, needles 0x251…0x254 and the
    /// rest from **that object's** record, and `Replay_begin` 0x413CF0 restores the whole block, so a
    /// playback of a mod car sounds, looks and reads as the recorded car, not as the donor. `None`
    /// (every catalogue car, and every file written before the field) = the catalogue's record of
    /// `car_id`. A fourth trailing section (tag 3), after the car records' one.
    pub car_record: Option<Vec<u8>>,
    /// `SPEEDUNITS` 0x5D (`[0x657DC0]`, block +0x9D8): 0 km/h, 1 mph — the launch's accessor dump (0x4ED653,
    /// `Display.SpeedUnits` registered with id 0x5D at 0x4E4FFA) wrote it, and `Replay_begin` 0x413CF0's bulk copy
    /// (0x413DB6…0x413DCF) brings the recording's back: it is not among the words the function saves aside and
    /// puts back (0x413D17…0x413D9D, 0x413DD1…0x413E61). The HUD reads the global directly (HSpeed 0x42E593,
    /// HSpeedometer 0x42E741 / 0x42E7D6 / 0x42E857), so a playback shows the recording's units; the next launch's
    /// 0x4B4DA0 clears the block and the dump writes the session's again. `None` = a file that does not carry
    /// it (a `.prpl` from before the field, an `.rpl` the port wrote before its slot fields): the session's.
    /// A fifth trailing section (tag 4), after the record's.
    pub speed_units: Option<u32>,
    /// The fifteen Display globals `0x657DB8…0x657DF0` (ids 0x5B…0x69, [`DISPLAY_WORDS`], in id order:
    /// `SCREENLAYOUT`, `SPEEDOMETER`, `SPEEDUNITS`, `HUDTACHOMETER`, `DAMAGEDISPLAY`, `MAP`, `MAPSCALE`,
    /// `OPPONENTLIST`, `SPLITTIMES`, `DISPLAYCOLORS`, `DRIVERSNAPSHOT`, `TRANSLUCENCY`, `REARVIEWMIRRROR`,
    /// `RECORDTIME`, `GEAR`) as the launch left them in the block: the accessor dump (0x4ED653) writes the
    /// fourteen with an accessor, `DRIVERSNAPSHOT` has none and keeps the option file's. `Replay_begin`
    /// 0x413CF0's bulk copy (0x413DB6…0x413DCF) restores them all and puts none back (its saved-aside words end
    /// at `0x657DB4`). Two have a reader in a playback, both in the HUD's setup 0x424460, which the session
    /// 0x4B67B0 runs after `Replay_begin` (0x4B67CC, 0x4B6878): `SCREENLAYOUT` (0x424478 → `HUD_init` 0x41E170
    /// → 0x41F7A0: the "Config <n+1>" record whose positions and cfg2 options the race HUD uses) and
    /// `TRANSLUCENCY` (0x425298: the trays' box, 0x41E540 / 0x41E590 — the replay bar's box and gloss).
    /// `[2]` is `SPEEDUNITS`, which [`Self::speed_units`] carries too (the writer takes that one). `None` = a
    /// file that does not carry them: the session's. A sixth trailing section (tag 5), after `SPEEDUNITS`'.
    pub display: Option<[u32; DISPLAY_COUNT]>,
    /// `.CABRIODOWN` 0x24B (`carinfo+0x50C`, slot 0 +0x50C) as the launch left it: the global `Car.Roof` through
    /// 0x4F1E40's convertible test (the accessor dump 0x4ED653). Slot 19's roof line (0x43AE8E), the box and `BndP`
    /// filter after it and the open-car test 0x443EE0 read it from the block, which `Replay_begin` 0x413CF0
    /// restores, so a playback's roof is the recording's, not the session's `Car.Roof`. `None` = a file that
    /// does not carry it: the session's. A seventh trailing section (tag 6), with [`Self::passenger`].
    pub cabrio_down: Option<u32>,
    /// `.PASSENGER` 0x24C (`carinfo+0x520`, slot 0 +0x520): the Factory Driver mission's `+0x2A` the launch wrote
    /// (0x4EEF39…0x4EEF5A), slot 19's slot 59 (0x43AEC4). Restored with the block like [`Self::cabrio_down`],
    /// in the same section; `None` = 0.
    pub passenger: Option<u32>,
}

/// The tags of the trailing sections after the car records' (tag 2): the player's own record, the block's `SPEEDUNITS`,
/// the block's Display globals, in that order.
pub(super) const TAG_CAR_RECORD: u8 = 3;
pub(super) const TAG_SPEED_UNITS: u8 = 4;
pub(super) const TAG_DISPLAY: u8 = 5;
pub(super) const TAG_ROOF: u8 = 6;

/// The block offset of the Display globals `0x657DB8…0x657DF0` (ids 0x5B…0x69, `ReplaySetup::display`), less the
/// block base `0x6573E8`.
pub const DISPLAY_WORDS: usize = 0x9D0;
/// How many Display globals the block holds from [`DISPLAY_WORDS`] on (0x5B…0x69).
pub const DISPLAY_COUNT: usize = 15;
/// `SCREENLAYOUT`'s index in `ReplaySetup::display` (id 0x5B, `0x657DB8`).
pub const DISPLAY_SCREENLAYOUT: usize = 0;
/// `SPEEDUNITS`' index in `ReplaySetup::display` (id 0x5D, `0x657DC0`).
pub const DISPLAY_SPEEDUNITS: usize = 2;
/// `TRANSLUCENCY`'s index in `ReplaySetup::display` (id 0x66, `0x657DE4`).
pub const DISPLAY_TRANSLUCENCY: usize = 11;

/// The block offsets of the twelve mission words, in [`mission_words`]'s order: `0x65780C…0x657820` (the pass and
/// fail text ids), `0x657824` time limit, `0x657828` damage limit, `0x65782C` cone limit, `0x657830` cone
/// penalty, `0x657838` narrator, `0x65783C` minimum rank (`skill-tests.md` §3), less the block base `0x6573E8`.
/// `0x657834` between them is the verdict `HMissionSummary::evaluate` writes, never a launch word.
pub const MISSION_WORDS: [usize; 12] = [0x424, 0x428, 0x42C, 0x430, 0x434, 0x438, 0x43C, 0x440, 0x444, 0x448, 0x450, 0x454];

/// What 0x4EC040 sends for a mission record (`skill-tests.md` §3): the ids `+0x58…` / `+0x64…`; the limits as
/// `+0xC2` / `+0xC6` / `+0xCC` / `+0xCE` or −1 when their flag (`+0xC1` / `+0xC4` / `+0xC8` with the kind `+0xCA`)
/// is clear; the narrator `+0x1E`; the minimum rank `+0xD2` or 0.
pub fn mission_words(m: &nfs_formats::career::Mission) -> [i32; 12] {
    use nfs_formats::career::ConeRule;
    let mut w = [0i32; 12];
    for k in 0..3 {
        w[k] = m.success_string_ids[k] as i32;
        w[3 + k] = m.failure_string_ids[k] as i32;
    }
    w[6] = m.time_limit_s.map_or(-1, i32::from);
    w[7] = m.damage_limit_pct.map_or(-1, i32::from);
    w[8] = match m.cone_rule {
        Some(ConeRule::Limit(n)) => i32::from(n),
        _ => -1,
    };
    w[9] = match m.cone_rule {
        Some(ConeRule::PenaltySeconds(n)) => i32::from(n),
        _ => -1,
    };
    w[10] = i32::from(m.narrator);
    w[11] = m.min_rank.map_or(0, i32::from);
    w
}

/// One car's launch record: the fields of the per-slot car-info record (`replay.md` 16.2) the port's race
/// build reads of a car.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct CarRecord {
    /// `.TYPE` 0x21F: the `nfs5.car` record id
    pub car_id: u16,
    /// `.COLOUR` 0x225 (exterior)
    pub paint: [u8; 3],
    /// `.DRIVERNAME` 0x13B
    pub name: String,
    /// `.STARTINGPOS` 0x247 as the port's `grid_pos` (`g - 1`); `None` = the sequential slot
    pub grid: Option<u32>,
    /// `.RACENUMBER` 0x24D (-1 = none)
    pub decal: i32,
    /// `.PERSONALITY` 0x23E
    pub personality: i16,
    /// the event difficulty `d` (`.SKILL* = d x per.mean`, `career.md` 10.6)
    pub difficulty: f32,
    /// `(mean, range)` of the four bend classes slow / medium / fast / default (`.SKILL*` 0x23F-0x242,
    /// `.SKILLRANGE*` 0x243-0x246); `None` = no personality: the AI keeps its defaults
    pub skill: Option<[[f32; 2]; 4]>,
    /// `.PARTINDEX` 0x14B (at most 20 ids); `None` = the car's stock list
    pub parts: Option<Vec<i16>>,
    /// `.PARTDAMAGE` 0x14C, one per listed part (empty = the table's own state)
    pub part_damage: Vec<f32>,
    /// `.DAMAGEZONES` 0x14D
    pub damage: [f32; 10],
    /// the seventeen sliders (`.FRONTDOWNFORCE` ... `.FINALRATIO`); `None` = the constructor's neutral ones
    pub setup: Option<[f32; 17]>,
    /// the colours `FECar::init` got beside the exterior (`.COLOUR`) — S1 / S2 / IntColour / PackageNum of a
    /// drawn opponent (0x4F4FA0, `car-model.md` §5.4); `None` = rebuilt from the exterior colour. Version 4 of the
    /// file; a version-3 record reads as `None`.
    pub livery: Option<Livery>,
}

/// The stripe colours, interior colour and stripe package of a car's `FECar::init` call (`CarRecord::livery`).
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct Livery {
    pub stripe1: [u8; 3],
    pub stripe2: [u8; 3],
    pub interior: [u8; 3],
    pub package: u32,
}

impl CarRecord {
    pub(super) fn write(&self, o: &mut Vec<u8>) {
        o.extend_from_slice(&self.car_id.to_le_bytes());
        o.extend_from_slice(&self.paint);
        o.extend_from_slice(&(self.name.len() as u32).to_le_bytes());
        o.extend_from_slice(self.name.as_bytes());
        match self.grid {
            Some(g) => {
                o.push(1);
                o.extend_from_slice(&g.to_le_bytes());
            }
            None => o.push(0),
        }
        o.extend_from_slice(&self.decal.to_le_bytes());
        o.extend_from_slice(&self.personality.to_le_bytes());
        o.extend_from_slice(&self.difficulty.to_le_bytes());
        match &self.skill {
            Some(s) => {
                o.push(1);
                for pair in s {
                    o.extend_from_slice(&pair[0].to_le_bytes());
                    o.extend_from_slice(&pair[1].to_le_bytes());
                }
            }
            None => o.push(0),
        }
        match &self.parts {
            Some(p) => {
                o.push(1);
                o.extend_from_slice(&(p.len() as u32).to_le_bytes());
                for id in p {
                    o.extend_from_slice(&id.to_le_bytes());
                }
            }
            None => o.push(0),
        }
        o.extend_from_slice(&(self.part_damage.len() as u32).to_le_bytes());
        for d in &self.part_damage {
            o.extend_from_slice(&d.to_le_bytes());
        }
        for d in &self.damage {
            o.extend_from_slice(&d.to_le_bytes());
        }
        match &self.setup {
            Some(s) => {
                o.push(1);
                for v in s {
                    o.extend_from_slice(&v.to_le_bytes());
                }
            }
            None => o.push(0),
        }
        match &self.livery {
            Some(l) => {
                o.push(1);
                o.extend_from_slice(&l.stripe1);
                o.extend_from_slice(&l.stripe2);
                o.extend_from_slice(&l.interior);
                o.extend_from_slice(&l.package.to_le_bytes());
            }
            None => o.push(0),
        }
    }

    /// The inverse of [`CarRecord::write`]; `None` when the file ends inside the record. `version` is the
    /// file's: the livery byte exists from version 4.
    pub(super) fn parse(c: &mut Cursor, version: u32) -> Option<Self> {
        let flag = |c: &mut Cursor| -> Option<bool> { Some(c.u8().ok()? != 0) };
        let car_id = c.u16().ok()?;
        let paint = c.array::<3>().ok()?;
        let n = c.u32().ok()? as usize;
        let name = String::from_utf8_lossy(c.take(n).ok()?).to_string();
        let grid = if flag(c)? { Some(c.u32().ok()?) } else { None };
        let decal = c.i32().ok()?;
        let personality = c.i16().ok()?;
        let difficulty = c.f32().ok()?;
        let skill = if flag(c)? {
            let mut s = [[0f32; 2]; 4];
            for pair in s.iter_mut() {
                *pair = [c.f32().ok()?, c.f32().ok()?];
            }
            Some(s)
        } else {
            None
        };
        let parts = if flag(c)? {
            let n = c.u32().ok()? as usize;
            let mut v = Vec::new();
            for _ in 0..n.min(64) {
                v.push(c.i16().ok()?);
            }
            Some(v)
        } else {
            None
        };
        let n = c.u32().ok()? as usize;
        let mut part_damage = Vec::new();
        for _ in 0..n.min(64) {
            part_damage.push(c.f32().ok()?);
        }
        let mut damage = [0f32; 10];
        for v in damage.iter_mut() {
            *v = c.f32().ok()?;
        }
        let setup = if flag(c)? {
            let mut s = [0f32; 17];
            for v in s.iter_mut() {
                *v = c.f32().ok()?;
            }
            Some(s)
        } else {
            None
        };
        let livery = if version >= 4 && flag(c)? {
            Some(Livery { stripe1: c.array::<3>().ok()?, stripe2: c.array::<3>().ok()?, interior: c.array::<3>().ok()?, package: c.u32().ok()? })
        } else {
            None
        };
        Some(Self { car_id, paint, name, grid, decal, personality, difficulty, skill, parts, part_damage, damage, setup, livery })
    }
}

/// An input-exchange race's setup beyond [`ReplaySetup`]'s single car: the original's snapshot block
/// (`0x6573E8`) holds nine car-info records (`+0xCA4`, stride 0x580) and the launch's per-slot table;
/// the port keeps what its own race build reads of them.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct NetSetup {
    /// this machine's own race index (`[0x65741C]`) — the car [`ReplaySetup`]'s car / paint / name are
    pub local_index: u32,
    /// `.STARTINGPOS` of the local car as the port's `grid_pos` (`g − 1`, `u32::MAX` for `g = 0`)
    pub grid: Option<u32>,
    /// every other human, in room order (the port's seat order)
    pub seats: Vec<NetSeat>,
    /// the traffic cars' records (the host's `.FILENAME`, `.FEMULTIPLAYERCARNAME`, `.COLOUR`)
    pub traffic: Vec<NetTraffic>,
    /// `.CAMERA` of race index 0 (`car[0].camera`, `network.md` §11.12c)
    pub camera0: Option<Vec<u32>>,
    /// the local car's own launch record (its per-slot words at `local_index`), for the original-format `.rpl`'s
    /// nine car-info records (`replay.md` §18.15); empty in a file written before the field existed
    pub own_words: Vec<(u32, Vec<u32>)>,
    /// the host's `fe.txt` options the stream carried that the race reads and the setup has no field for:
    /// `("weather" | "time" | "fog", value)` — `TIME` picks the sky, and the original's snapshot holds all three
    /// (`WEATHER` +0x63C, `FOG` +0x640, `TIME` +0x648)
    pub fe_txt: Vec<(String, u32)>,
}

/// One other human of a network race.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct NetSeat {
    pub race_index: u32,
    /// the room's name for the player (the plate when the record carries no licence)
    pub name: String,
    pub grid: Option<u32>,
    /// its per-slot car record: `(option id, the words after the slot)` (`launchcar::CarSlot`)
    pub words: Vec<(u32, Vec<u32>)>,
}

#[derive(Debug, Clone, Default, PartialEq)]
pub struct NetTraffic {
    pub model: String,
    pub name: Vec<u8>,
    pub colour: u32,
}

impl NetSetup {
    pub(super) fn write(&self, o: &mut Vec<u8>) {
        let u32w = |o: &mut Vec<u8>, v: u32| o.extend_from_slice(&v.to_le_bytes());
        let opt = |o: &mut Vec<u8>, v: Option<u32>| match v {
            Some(v) => {
                o.push(1);
                o.extend_from_slice(&v.to_le_bytes());
            }
            None => o.push(0),
        };
        let text = |o: &mut Vec<u8>, t: &[u8]| {
            o.extend_from_slice(&(t.len() as u32).to_le_bytes());
            o.extend_from_slice(t);
        };
        u32w(o, self.local_index);
        opt(o, self.grid);
        u32w(o, self.seats.len() as u32);
        for s in &self.seats {
            u32w(o, s.race_index);
            text(o, s.name.as_bytes());
            opt(o, s.grid);
            u32w(o, s.words.len() as u32);
            for (id, w) in &s.words {
                u32w(o, *id);
                u32w(o, w.len() as u32);
                for x in w {
                    u32w(o, *x);
                }
            }
        }
        u32w(o, self.traffic.len() as u32);
        for t in &self.traffic {
            text(o, t.model.as_bytes());
            text(o, &t.name);
            u32w(o, t.colour);
        }
        match &self.camera0 {
            Some(c) => {
                o.push(1);
                u32w(o, c.len() as u32);
                for x in c {
                    u32w(o, *x);
                }
            }
            None => o.push(0),
        }
        // a trailing section: the local car's own record (absent in a file written before it existed)
        u32w(o, self.own_words.len() as u32);
        for (id, w) in &self.own_words {
            u32w(o, *id);
            u32w(o, w.len() as u32);
            for x in w {
                u32w(o, *x);
            }
        }
        u32w(o, self.fe_txt.len() as u32);
        for (k, v) in &self.fe_txt {
            text(o, k.as_bytes());
            u32w(o, *v);
        }
    }

    /// The inverse of [`NetSetup::write`]; `None` when the file ends inside it. `own_words` and `fe_txt` are
    /// read only when bytes are left (a file from before them ends after `camera0`).
    pub(super) fn parse(c: &mut Cursor) -> Option<Self> {
        let u32r = |c: &mut Cursor| c.u32().ok();
        let opt = |c: &mut Cursor| -> Option<Option<u32>> { if c.u8().ok()? == 0 { Some(None) } else { Some(Some(c.u32().ok()?)) } };
        let text = |c: &mut Cursor| -> Option<Vec<u8>> {
            let n = c.u32().ok()? as usize;
            Some(c.take(n).ok()?.to_vec())
        };
        // `(option id, words)` records: a count, then per record its id, a word count and the words
        let words = |c: &mut Cursor| -> Option<Vec<(u32, Vec<u32>)>> {
            let m = u32r(c)? as usize;
            let mut words = Vec::new();
            for _ in 0..m {
                let id = u32r(c)?;
                let k = u32r(c)? as usize;
                let mut w = Vec::new();
                for _ in 0..k {
                    w.push(u32r(c)?);
                }
                words.push((id, w));
            }
            Some(words)
        };
        let local_index = u32r(c)?;
        let grid = opt(c)?;
        let n = u32r(c)? as usize;
        let mut seats = Vec::new();
        for _ in 0..n {
            let race_index = u32r(c)?;
            let name = String::from_utf8_lossy(&text(c)?).to_string();
            let grid = opt(c)?;
            let words = words(c)?;
            seats.push(NetSeat { race_index, name, grid, words });
        }
        let t = u32r(c)? as usize;
        let mut traffic = Vec::new();
        for _ in 0..t {
            let model = String::from_utf8_lossy(&text(c)?).to_string();
            let name = text(c)?;
            let colour = u32r(c)?;
            traffic.push(NetTraffic { model, name, colour });
        }
        let camera0 = if c.u8().ok()? == 0 {
            None
        } else {
            let n = u32r(c)? as usize;
            let mut v = Vec::new();
            for _ in 0..n {
                v.push(u32r(c)?);
            }
            Some(v)
        };
        let own_words = if c.remaining() > 0 { words(c)? } else { Vec::new() };
        let mut fe_txt = Vec::new();
        if c.remaining() > 0 {
            let m = u32r(c)? as usize;
            for _ in 0..m {
                let k = String::from_utf8_lossy(&text(c)?).to_string();
                fe_txt.push((k, u32r(c)?));
            }
        }
        Some(Self { local_index, grid, seats, traffic, camera0, own_words, fe_txt })
    }
}

#[derive(Debug, Clone, Default, PartialEq)]
pub struct ReplayFile {
    pub setup: ReplaySetup,
    /// `[0x606A80]`.
    pub final_tick: u64,
    pub stream: Vec<u8>,
}

impl ReplayFile {
    pub fn write(&self) -> Vec<u8> {
        let mut o = Vec::with_capacity(self.stream.len() + 128);
        o.extend_from_slice(FILE_MAGIC);
        o.extend_from_slice(&FILE_VERSION.to_le_bytes());
        let s = &self.setup;
        for t in [&s.track, &s.car, &s.sim, &s.driver_name] {
            o.extend_from_slice(&(t.len() as u32).to_le_bytes());
            o.extend_from_slice(t.as_bytes());
        }
        o.extend_from_slice(&s.paint);
        o.push(s.skill);
        o.extend_from_slice(&s.car_id.to_le_bytes());
        o.extend_from_slice(&s.laps.to_le_bytes());
        o.extend_from_slice(&s.opponents.to_le_bytes());
        o.extend_from_slice(&s.traffic.to_le_bytes());
        o.push(u8::from(s.cops));
        o.push(u8::from(s.backwards));
        o.push(u8::from(s.mirror));
        // "damage off": 0 keeps the files written before the field read as damage on
        o.push(u8::from(!s.damage));
        o.extend_from_slice(&s.seed.to_le_bytes());
        o.extend_from_slice(&self.final_tick.to_le_bytes());
        o.extend_from_slice(&(self.stream.len() as u32).to_le_bytes());
        o.extend_from_slice(&self.stream);
        match &s.net {
            Some(n) => {
                o.push(1);
                n.write(&mut o);
            }
            None => o.push(0),
        }
        // the launch block's words (`RACE_TYPE`, `FEGAME_TYPE`, `.CAMERA`): a trailing section after the
        // network one, so a file written before it still parses (its fields read `None`)
        if s.race_type.is_some() || s.fegame_type.is_some() || s.camera.is_some() {
            o.push(1);
            o.push(s.race_type.unwrap_or(0xFF));
            o.push(s.fegame_type.unwrap_or(0xFF));
            match &s.camera {
                Some(c) => {
                    o.push(c.len().min(4) as u8 + 1);
                    for v in c.iter().take(4) {
                        o.extend_from_slice(&v.to_le_bytes());
                    }
                }
                None => o.push(0),
            }
        }
        // the car-info records and the rest of the block: a second trailing section, marker 2
        if s.player.is_some() || s.opponent_cars.is_some() || s.scene.is_some() || s.derby.is_some() || s.nocollision.is_some() || s.transmission.is_some() || s.opponent_transmission.is_some() || s.mission.is_some() || s.car_record.is_some() || s.speed_units.is_some() || s.display.is_some() || s.cabrio_down.is_some() {
            if s.race_type.is_none() && s.fegame_type.is_none() && s.camera.is_none() {
                // the first trailing section is the reader's way in: an empty one (all three absent)
                o.extend_from_slice(&[1, 0xFF, 0xFF, 0]);
            }
            o.push(2);
            match &s.player {
                Some(c) => {
                    o.push(1);
                    c.write(&mut o);
                }
                None => o.push(0),
            }
            match &s.opponent_cars {
                Some(list) => {
                    o.push(1);
                    o.extend_from_slice(&(list.len() as u32).to_le_bytes());
                    for c in list {
                        c.write(&mut o);
                    }
                }
                None => o.push(0),
            }
            match s.scene {
                Some(n) => {
                    o.push(1);
                    o.extend_from_slice(&n.to_le_bytes());
                }
                None => o.push(0),
            }
            let tri = |v: Option<bool>| v.map_or(0xFF, u8::from);
            o.push(tri(s.derby));
            o.push(tri(s.nocollision));
            // RP: the gearbox word, a third byte of the section (a file without it ends here: `None`)
            o.push(tri(s.transmission));
            // RP: the mission's words (a flag byte, then twelve little-endian words)
            match &s.mission {
                Some(w) => {
                    o.push(1);
                    for v in w {
                        o.extend_from_slice(&v.to_le_bytes());
                    }
                }
                None => o.push(0),
            }
            // GB: the opponents' gearbox word, after the mission's words
            o.push(tri(s.opponent_transmission));
            // the player's own record (tag 3), only for a car the catalogue does not hold as it is
            if let Some(r) = s.car_record.as_ref().filter(|r| r.len() == nfs_formats::fedata::CAR_RECORD_SIZE) {
                o.push(TAG_CAR_RECORD);
                o.extend_from_slice(r);
            }
            // the block's `SPEEDUNITS` (tag 4)
            if let Some(u) = s.speed_units {
                o.push(TAG_SPEED_UNITS);
                o.extend_from_slice(&u.to_le_bytes());
            }
            // the block's fifteen Display globals (tag 5)
            if let Some(w) = &s.display {
                o.push(TAG_DISPLAY);
                for v in w {
                    o.extend_from_slice(&v.to_le_bytes());
                }
            }
            // the block's `.CABRIODOWN` and `.PASSENGER` of slot 0 (tag 6)
            if let Some(r) = s.cabrio_down {
                o.push(TAG_ROOF);
                o.extend_from_slice(&r.to_le_bytes());
                o.extend_from_slice(&s.passenger.unwrap_or(0).to_le_bytes());
            }
        }
        o
    }

    /// The inverse of [`ReplayFile::write`]. `None` for a foreign file (magic / version) or one that ends
    /// inside a required field; the two trailing sections are optional (a file from before them ends there) and
    /// so are a few single bytes inside them (each reads as absent: the fallbacks are the caller's).
    pub fn parse(d: &[u8]) -> Option<Self> {
        if d.len() < 16 || &d[..8] != FILE_MAGIC || !(OLDEST_VERSION..=FILE_VERSION).contains(&bytes::read_u32(d, 8)) {
            return None;
        }
        let version = bytes::read_u32(d, 8);
        let mut c = Cursor::at(d, 12, "replay");
        let c = &mut c;
        let text = |c: &mut Cursor| -> Option<String> {
            let n = c.u32().ok()? as usize;
            Some(String::from_utf8_lossy(c.take(n).ok()?).to_string())
        };
        let flag = |c: &mut Cursor| -> Option<bool> { Some(c.u8().ok()? != 0) };
        let (track, car, sim, driver_name) = (text(c)?, text(c)?, text(c)?, text(c)?);
        let [r, g, b, skill] = c.array::<4>().ok()?;
        let paint = [r, g, b];
        let car_id = c.u16().ok()?;
        let laps = c.u32().ok()?;
        let opponents = c.u32().ok()?;
        let traffic = c.u32().ok()?;
        let [cops, backwards, mirror, no_damage] = c.array::<4>().ok()?;
        let (cops, backwards, mirror, damage) = (cops != 0, backwards != 0, mirror != 0, no_damage == 0);
        let seed = c.u32().ok()?;
        let final_tick = u64::from_le_bytes(c.array::<8>().ok()?);
        let len = c.u32().ok()? as usize;
        let stream = c.take(len).ok()?.to_vec();
        let net = if flag(c)? { Some(NetSetup::parse(c)?) } else { None };
        // a missing optional byte leaves the cursor where it is, and every later byte is missing too
        let some = |b: u8| (b != 0xFF).then_some(b);
        let tri = |b: u8| (b != 0xFF).then_some(b != 0);
        // the launch block's trailing section (tag 1); a file written before it ends here
        let (mut race_type, mut fegame_type, mut camera) = (None, None, None);
        if bytes::get_u8(d, c.pos()) == Some(1) {
            c.skip(1).ok()?;
            race_type = c.u8().ok().and_then(some);
            fegame_type = c.u8().ok().and_then(some);
            // the camera list: its length + 1 (0 = none)
            let n = c.u8().ok()? as usize;
            if n > 0 {
                let mut list = Vec::new();
                for _ in 0..n - 1 {
                    list.push(c.u32().ok()?);
                }
                camera = Some(list);
            }
        }
        // the car records' section (tag 2)
        let (mut player, mut opponent_cars, mut scene, mut derby, mut nocollision, mut transmission) = (None, None, None, None, None, None);
        let mut opponent_transmission = None;
        let mut mission = None;
        if bytes::get_u8(d, c.pos()) == Some(2) {
            c.skip(1).ok()?;
            if flag(c)? {
                player = Some(CarRecord::parse(c, version)?);
            }
            if flag(c)? {
                let n = c.u32().ok()? as usize;
                let mut list = Vec::new();
                for _ in 0..n.min(16) {
                    list.push(CarRecord::parse(c, version)?);
                }
                opponent_cars = Some(list);
            }
            if flag(c)? {
                scene = Some(c.i16().ok()?);
            }
            derby = tri(c.u8().ok()?);
            nocollision = tri(c.u8().ok()?);
            transmission = c.u8().ok().and_then(tri);
            if c.u8().ok() == Some(1) {
                let mut w = [0i32; 12];
                for v in w.iter_mut() {
                    *v = c.i32().ok()?;
                }
                mission = Some(w);
            }
            // the byte after the mission's words (a file from before GB ends there: `None`)
            opponent_transmission = c.u8().ok().and_then(tri);
        }
        // the tagged sections, each optional and in order; every file written before one ends above it
        let tagged = |c: &mut Cursor, tag: u8| -> Option<bool> {
            if bytes::get_u8(d, c.pos()) != Some(tag) {
                return Some(false);
            }
            c.skip(1).ok()?;
            Some(true)
        };
        // the player's own record
        let mut car_record = None;
        if tagged(c, TAG_CAR_RECORD)? {
            car_record = Some(c.take(nfs_formats::fedata::CAR_RECORD_SIZE).ok()?.to_vec());
        }
        // the block's `SPEEDUNITS`
        let mut speed_units = None;
        if tagged(c, TAG_SPEED_UNITS)? {
            speed_units = Some(c.u32().ok()?);
        }
        // the block's Display globals
        let mut display = None;
        if tagged(c, TAG_DISPLAY)? {
            let mut w = [0u32; DISPLAY_COUNT];
            for v in w.iter_mut() {
                *v = c.u32().ok()?;
            }
            display = Some(w);
        }
        // the block's `.CABRIODOWN` / `.PASSENGER`
        let (mut cabrio_down, mut passenger) = (None, None);
        if tagged(c, TAG_ROOF)? {
            cabrio_down = Some(c.u32().ok()?);
            passenger = Some(c.u32().ok()?);
        }
        Some(Self { setup: ReplaySetup { track, car, sim, car_id, paint, laps, opponents, traffic, cops, damage, backwards, mirror, seed, skill, driver_name, net, race_type, fegame_type, camera, player, opponent_cars, scene, derby, nocollision, transmission, opponent_transmission, mission, car_record, speed_units, display, cabrio_down, passenger, ..Default::default() }, final_tick, stream })
    }
}
