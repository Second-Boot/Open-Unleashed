//! The original's `.rpl`: its registry snapshot, the cars' fields, the writer and the reader.

use super::*;

/// The size of the setup snapshot a `.rpl` starts with (`0x6573E8`, 0xF89 dwords).
pub const SNAPSHOT_LEN: usize = 0x3E24;
/// `0x3E24 + 4 + 0x19000` — every `.rpl` the original writes is exactly this long.
pub const RPL_LEN: usize = SNAPSHOT_LEN + 4 + STREAM_LEN;

// What lets [`parse_original_rpl`] index a file of `SNAPSHOT_LEN + 4` bytes unchecked: the nine car-info
// records end at the snapshot's end, every car field lies inside a record, and so do the mission's words.
const _: () = {
    assert!(snapshot::CARS + 9 * snapshot::CAR_STRIDE == SNAPSHOT_LEN);
    assert!(snapshot::CAR_FIELDS[snapshot::CAR_FIELDS.len() - 1].0 + 4 <= snapshot::CAR_STRIDE);
    assert!(snapshot::CAR_DRIVERNAME + snapshot::CAR_DRIVERNAME_LEN <= snapshot::CAR_STRIDE);
    assert!(MISSION_WORDS[MISSION_WORDS.len() - 1] + 4 <= snapshot::CARS);
};
/// Offsets of the snapshot fields the port can fill, from `replay.md` §16.1 (CONFIRMED).
pub mod snapshot {
    pub const FEGAME_TYPE: usize = 0x0000;
    pub const RACE_TYPE: usize = 0x0004;
    pub const NUM_LAPS: usize = 0x0008;
    pub const SKILL: usize = 0x000C;
    pub const NOCOLLISION: usize = 0x0024;
    /// `DERBY` (id 0x1B, +0x18)
    pub const DERBY: usize = 0x0018;
    /// `SCENENUMBER` (id 0x1C, +0x898)
    pub const SCENENUMBER: usize = 0x0898;
    pub const COPS: usize = 0x002C;
    pub const TRAFFIC_DENSITY: usize = 0x0030;
    pub const LOCAL_CAR: usize = 0x0034;
    pub const CATCHUP_LOGIC: usize = 0x0038;
    pub const REPLAY: usize = 0x003C;
    pub const MIRROR: usize = 0x0044;
    pub const REVERSE: usize = 0x0048;
    pub const MEASUREMENT: usize = 0x004C;
    /// A NUL-terminated name; the next registered variable, `FE_PLAYER_FILENAME`, is at +0x9C
    /// (§16.1), so the field is 0x40 bytes.
    pub const TRACK_NAME: usize = 0x005C;
    pub const FE_PLAYER_FILENAME: usize = 0x009C;
    pub const LINEAR_TRACK: usize = 0x00AC;
    pub const WEATHER: usize = 0x063C;
    pub const FOG: usize = 0x0640;
    pub const DAMAGE: usize = 0x0644;
    pub const TIME: usize = 0x0648;
    pub const RAND_SEED: usize = 0x064C;
    pub const NUMCARS: usize = 0x0C98;
    pub const NUMPLAYERRACECARS: usize = 0x0C9C;
    pub const NUMOPPONENTRACECARS: usize = 0x0CA0;
    /// The nine car slots, stride 0x580 (§16.2).
    pub const CARS: usize = 0x0CA4;
    pub const CAR_STRIDE: usize = 0x580;
    pub const CAR_TYPE: usize = 0x0000;
    pub const CAR_CLASS: usize = 0x0008;
    pub const CAR_TRANSMISSION: usize = 0x000C;
    pub const CAR_COLOUR: usize = 0x0010;
    pub const CAR_RAMPS: usize = 0x0014;
    pub const CAR_RAMPG: usize = 0x0018;
    pub const CAR_RAMPB: usize = 0x001C;
    /// `.DRIVERNAME` (id 0x13B, §16.2): a NUL-terminated name; the next registered field,
    /// `.LICENSE` at +0x1C0, bounds it to 0x44 bytes.
    pub const CAR_DRIVERNAME: usize = 0x017C;
    /// `.CAMERA` (id 0x148, replay.md 16.2): four dwords up to `.COLORCONFIG` at +0x218
    pub const CAR_CAMERA: usize = 0x0208;
    pub const CAR_CAMERA_LEN: usize = 4;
    /// `.CABRIODOWN` (id 0x24B, §16.2) and `.PASSENGER` (id 0x24C): one dword each
    pub const CAR_CABRIODOWN: usize = 0x050C;
    pub const CAR_PASSENGER: usize = 0x0520;
    pub const CAR_DRIVERNAME_LEN: usize = 0x44;
    /// `[0x65741C]` — this machine's own race index, at `LOCAL_CAR` (+0x34, above) — and the launch's two network
    /// words `COMM_MODE` (`[0x657404]`, +0x1C) and `COMMSPOSITIONAL` (`[0x657408]`, +0x20)
    pub const COMM_MODE: usize = 0x001C;
    pub const COMMSPOSITIONAL: usize = 0x0020;
    /// `FEGAME_TYPE` of a network race
    pub const GAME_TYPE_NETWORK: u32 = 3;
    /// The per-slot car-info record's registered fields, `(offset, option id)` (`replay.md` §16.2): what
    /// 0x4B4B80 writes a launch record's words into (`slot·0x580 + 0x65808C + offset`).
    pub const CAR_FIELDS: &[(usize, u32)] = &[
    (0x0000, 0x21f),
    (0x0008, 0x220),
    (0x000C, 0x221),
    (0x0010, 0x225),
    (0x0014, 0x222),
    (0x0018, 0x223),
    (0x001C, 0x224),
    (0x0020, 0x23b),
    (0x0024, 0x23a),
    (0x0028, 0x14b),
    (0x0078, 0x14c),
    (0x00C8, 0x14d),
    (0x00F0, 0x227),
    (0x00F4, 0x22e),
    (0x00FC, 0x228),
    (0x0100, 0x229),
    (0x0104, 0x22a),
    (0x0108, 0x22b),
    (0x010C, 0x22c),
    (0x0110, 0x22d),
    (0x0114, 0x22f),
    (0x0118, 0x230),
    (0x011C, 0x231),
    (0x0120, 0x232),
    (0x0124, 0x234),
    (0x0128, 0x235),
    (0x0130, 0x233),
    (0x0134, 0x236),
    (0x013C, 0x237),
    (0x0140, 0x238),
    (0x0144, 0x239),
    (0x0148, 0x23c),
    (0x014C, 0x23e),
    (0x0150, 0x23d),
    (0x0154, 0x23f),
    (0x0158, 0x240),
    (0x015C, 0x241),
    (0x0160, 0x242),
    (0x0164, 0x243),
    (0x0168, 0x244),
    (0x016C, 0x245),
    (0x0170, 0x246),
    (0x0174, 0x247),
    (0x017C, 0x13b),
    (0x01C0, 0x13c),
    (0x0200, 0x248),
    (0x0204, 0x249),
    (0x0208, 0x148),
    (0x0218, 0x149),
    (0x0228, 0x13d),
    (0x0268, 0x13e),
    (0x02A8, 0x13f),
    (0x02E8, 0x140),
    (0x0328, 0x24a),
    (0x032C, 0x14a),
    (0x050C, 0x24b),
    (0x0510, 0x24d),
    (0x0514, 0x24e),
    (0x0518, 0x24f),
    (0x051C, 0x250),
    (0x0520, 0x24c),
    (0x0524, 0x251),
    (0x0528, 0x252),
    (0x052C, 0x253),
    (0x0530, 0x254),
    (0x0534, 0x141),
    (0x0574, 0x226),
    (0x0578, 0x255),
    ];
    /// The field an option id lands in: its offset and the bytes up to the next registered field (the record ends at
    /// `CAR_STRIDE`) — the most a record's words can fill.
    pub fn car_field(id: u32) -> Option<(usize, usize)> {
        let k = CAR_FIELDS.iter().position(|f| f.1 == id)?;
        let next = CAR_FIELDS.get(k + 1).map_or(CAR_STRIDE, |f| f.0);
        Some((CAR_FIELDS[k].0, next - CAR_FIELDS[k].0))
    }
}


/// The seventeen car-setup sliders' ids in `FECar +0x6D0` order (0x4EF188...0x4EF32F), what `CarSpecs::apply_setup` takes
/// its array in (`nfs_net::launchcar::SETUP_IDS`).
pub(super) const SETUP_IDS: [u32; 17] = [0x22F, 0x230, 0x231, 0x232, 0x234, 0x235, 0x236, 0x237, 0x238, 0x22E, 0x228, 0x229, 0x22A, 0x22B, 0x22C, 0x22D, 0x227];

/// A [`CarRecord`] into car slot `slot` of the snapshot: `.TYPE`, `.COLOUR`, `.DRIVERNAME`, `.STARTINGPOS`,
/// `.RACENUMBER`, `.PERSONALITY`, the eight `.SKILL*` floats (`d x mean`, `range`), `.PARTINDEX`, `.PARTDAMAGE`,
/// `.DAMAGEZONES` and the sliders (`trunc(v x 65536)`, 0x4A5400).
pub(super) fn put_car_record(out: &mut [u8], slot: usize, c: &CarRecord, n_cars: u32) {
    use snapshot as f;
    if slot >= 9 {
        return;
    }
    let base = f::CARS + slot * f::CAR_STRIDE;
    let put = |o: &mut [u8], at: usize, v: u32| o[base + at..base + at + 4].copy_from_slice(&v.to_le_bytes());
    put(out, f::CAR_TYPE, c.car_id as u32);
    // `.CLASS` +0x8 is the racer's kind (`fe.txt`: `car[0].class=human`, `car[1..7].class=ai`; 1 and 2 in a live `fe = 0`
    // file): `Race_setCars` 0x4ECF00 builds no racer for a slot of class 0, and the original's playback of a file
    // without it died on its empty racer list (0x42448D reads `0x5E8E2C[0]`)
    put(out, f::CAR_CLASS, if slot == 0 { 1 } else { 2 });
    // `.SUSPENSIONSTIFFNESS` 0x233 (+0x130): 1.0 in both slots of a live `fe = 0` file
    put(out, 0x130, 65536);
    put(out, f::CAR_COLOUR, (c.paint[0] as u32) << 16 | (c.paint[1] as u32) << 8 | c.paint[2] as u32);
    let dn = c.name.as_bytes();
    let n = dn.len().min(f::CAR_DRIVERNAME_LEN - 1);
    out[base + f::CAR_DRIVERNAME..base + f::CAR_DRIVERNAME + n].copy_from_slice(&dn[..n]);
    // `.STARTINGPOS` 1 = pole: `grid + 1`, or the sequential slot 0x4ECF00 gives (`n_cars - slot`)
    put(out, 0x174, c.grid.map_or(n_cars.saturating_sub(slot as u32), |g| g + 1));
    put(out, 0x510, c.decal as u32);
    put(out, 0x14C, c.personality as i32 as u32);
    if let Some(sk) = &c.skill {
        for (k, pair) in sk.iter().enumerate() {
            put(out, 0x154 + 4 * k, (c.difficulty * pair[0]).to_bits());
            put(out, 0x164 + 4 * k, pair[1].to_bits());
        }
    }
    if let Some(parts) = &c.parts {
        for (k, id) in parts.iter().take(20).enumerate() {
            put(out, 0x28 + 4 * k, *id as i32 as u32);
        }
    }
    for (k, d) in c.part_damage.iter().take(20).enumerate() {
        put(out, 0x78 + 4 * k, d.to_bits());
    }
    for (k, d) in c.damage.iter().enumerate() {
        put(out, 0xC8 + 4 * k, d.to_bits());
    }
    // a record with no sliders is the `FECar` constructor's (0x4EED2D: 50 / 50 / 50, three zeroes, 1.0, 30 / 30 psi and
    // eight zeroes); the original reads the file's words as they stand, and a zero tyre pressure or shock rate gave a
    // racer whose position went NaN on the first tick
    let setup = c.setup.unwrap_or(NEUTRAL_SETUP);
    for (id, v) in SETUP_IDS.iter().zip(setup) {
        if let Some((off, _)) = f::car_field(*id) {
            put(out, off, (v * 65536.0) as i32 as u32);
        }
    }
}

/// The `FECar` constructor's slider block (0x4EED2D), in [`SETUP_IDS`] order.
pub(super) const NEUTRAL_SETUP: [f32; 17] = [50.0, 50.0, 50.0, 0.0, 0.0, 0.0, 1.0, 30.0, 30.0, 0.0, 0.0, 0.0, 0.0, 0.0, 0.0, 0.0, 0.0];

/// `.FILENAME` 0x13D (+0x228) and `.SPECNAME` 0x13E (+0x268) of slot `slot`: the model directory and the sim the
/// original's loader builds the racer from (a record without them left the racer a model-less default).
pub(super) fn put_car_names(out: &mut [u8], slot: usize, names: Option<(String, String)>) {
    use snapshot as f;
    let Some((model, sim)) = names.filter(|(m, s)| !m.is_empty() && !s.is_empty()) else { return };
    let base = f::CARS + slot * f::CAR_STRIDE;
    for (at, text) in [(0x228usize, &model), (0x268, &sim)] {
        let n = text.len().min(0x3F);
        out[base + at..base + at + n].copy_from_slice(&text.as_bytes()[..n]);
    }
}

/// The block offset of the dial words: the eleven options 0x6A…0x74 at `0x657DF4…0x657E1C`, in id order
/// (`SPEEDOSTYLEKMH`, `SPEEDOSTYLEMPH`, `NEEDLESTYLE`, `NEEDLEPIVOT`, `TACHSTYLE`, `TACHSTARTANGLE`,
/// `TACHDEGREESPERUNIT`, `TACHTOTALUNITS`, `SPEEDOSTARTANGLE`, `SPEEDODEGREESPERUNIT`, `SPEEDOTOTALUNITS`), less the
/// block base `0x6573E8`. None of them is among the option words `Replay_begin` 0x413CF0 puts back after its bulk
/// restore (`0x657C84…0x657D5C`, `0x657A48…0x657A50`, `0x657D5C…0x657D9C`, `0x657DB4`), so a playback has the
/// recording's.
pub const DIAL_WORDS: usize = 0xA0C;
/// `SPEEDUNITS` 0x5D (`[0x657DC0]`): 0 km/h, 1 mph — which speedometer group 0x4EB710 copied into the dial words
/// (0x4EBA8C) and which face the HUD draws; restored by the bulk copy like them.
pub const SPEEDUNITS: usize = DISPLAY_WORDS + 4 * DISPLAY_SPEEDUNITS;

/// The race car's own identity in an original `.rpl`: what the launch wrote into the player's car-info slot from
/// the car object's record (0x4EEDA0: `.FILENAME` 0x13D `car+0x83`, `.SPECNAME` 0x13E `car+0xB5`, `.AISPECNAME`
/// 0x13F `car+0x119`, `.SOUNDNAME` 0x140 `car+0x17D`, `.BODYSTYLE` 0x24A `movsx word [car+0x1C4]`, the needles
/// 0x251…0x254 `car+0x2F4…`; the FE car object keeps its 4-byte head before the record) and the dial words 0x4EB710
/// copied from the same record (`0x529FD0(car) + 0x300…0x322`, 0x4EBA82…0x4EBB6B). `Replay_begin` 0x413CF0 copies
/// the whole recorded block back over `0x6573E8`, and the race builds the car from these fields alone: no race-side
/// code reads `nfs5.car` (`[0x6919E8]` is read only by 0x4F3A40…0x4F4360 and 0x4FD4F0) or a car object's record
/// (every caller of 0x529FD0 lies in the front end), so a playback runs the recorded car — an add-on car as itself.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct RplCar {
    /// `.FILENAME` (+0x228) and `.SPECNAME` (+0x268): the model and the sim.
    pub model: String,
    pub sim: String,
    /// `.AISPECNAME` (+0x2A8): the record's family key (`+0x115`).
    pub ai_spec: String,
    /// `.SOUNDNAME` (+0x2E8): the engine sound set (`+0x179`).
    pub sound: String,
    /// `.BODYSTYLE` (+0x328): the record's variant (`+0x1C0`).
    pub body_style: i16,
    /// `.TACH0RPM … .SPEEDO100KM` (+0x524…+0x530): the needles' raw float dwords (`+0x2F0…`).
    pub dash: [u32; 4],
    /// `SPEEDUNITS` and the eleven dial words at [`DIAL_WORDS`].
    pub speed_units: u32,
    pub dials: [i32; 11],
}

impl RplCar {
    /// What the launch writes for `rec` (0x4EEDA0's names and needles, 0x4EB710's dial words for the
    /// `Display.SpeedUnits` group `mph`). 0x4EB710 writes the style word of one group only (0x6A for km/h,
    /// 0x6B for mph); the other keeps what the session had, here 0.
    pub fn from_record(rec: &nfs_formats::fedata::CarCatalogEntry, mph: bool) -> Self {
        let speedo = if mph { rec.dial_mph } else { rec.dial_kmh };
        let t = rec.dial_tach;
        let mut dials = [0i32; 11];
        dials[usize::from(mph)] = i32::from(speedo.style);
        // 0x6C / 0x6D from the tach group's +0x31C / +0x322 (0x4EBB4B, 0x4EBB5B); 0x6E…0x71 its style +0x318,
        // start +0x31E, degrees +0x320, units +0x31A; 0x72…0x74 the speedo group's start, degrees, units
        dials[2] = i32::from(t.needle_style);
        dials[3] = i32::from(t.needle_pivot);
        dials[4] = i32::from(t.style);
        dials[5] = i32::from(t.start_deg);
        dials[6] = i32::from(t.deg_per_unit_x1000);
        dials[7] = i32::from(t.total_units);
        dials[8] = i32::from(speedo.start_deg);
        dials[9] = i32::from(speedo.deg_per_unit_x1000);
        dials[10] = i32::from(speedo.total_units);
        Self {
            model: rec.model.clone(),
            sim: rec.sim.clone(),
            ai_spec: rec.sim_family.clone(),
            sound: rec.sound_set.clone(),
            body_style: rec.variant,
            dash: rec.dash.map(f32::to_bits),
            speed_units: u32::from(mph),
            dials,
        }
    }

    /// The race car `rec` stands for once these fields replace its own: model, sim, family, sound set, body style,
    /// needles, and the dial group of the recorded `SPEEDUNITS` plus the tach (the HUD's needle is the tach's
    /// `NEEDLESTYLE` / `NEEDLEPIVOT`, `hud.md` §3.1). An empty name keeps `rec`'s.
    pub fn apply(&self, rec: &mut nfs_formats::fedata::CarCatalogEntry) {
        for (dst, src) in [(&mut rec.model, &self.model), (&mut rec.sim, &self.sim), (&mut rec.sim_family, &self.ai_spec), (&mut rec.sound_set, &self.sound)] {
            if !src.is_empty() {
                dst.clone_from(src);
            }
        }
        rec.variant = self.body_style;
        rec.dash = self.dash.map(f32::from_bits);
        let d = self.dials;
        let w = |k: usize| d[k] as i16;
        let mph = self.speed_units != 0;
        let speedo = if mph { &mut rec.dial_mph } else { &mut rec.dial_kmh };
        speedo.style = w(usize::from(mph));
        speedo.start_deg = w(8);
        speedo.deg_per_unit_x1000 = w(9);
        speedo.total_units = w(10);
        rec.dial_tach = nfs_formats::fedata::DialSpec { style: w(4), total_units: w(7), needle_style: w(2), start_deg: w(5), deg_per_unit_x1000: w(6), needle_pivot: w(3) };
    }
}

/// `rc` into car slot `slot` and the block's dial words (what 0x4EEDA0 and 0x4EB710 write for the player's car).
pub(super) fn put_rpl_car(out: &mut [u8], slot: usize, rc: &RplCar) {
    use snapshot as f;
    if slot >= 9 {
        return;
    }
    let base = f::CARS + slot * f::CAR_STRIDE;
    for (at, text) in [(0x228usize, &rc.model), (0x268, &rc.sim), (0x2A8, &rc.ai_spec), (0x2E8, &rc.sound)] {
        let n = text.len().min(0x3F);
        out[base + at..base + at + 0x40].fill(0);
        out[base + at..base + at + n].copy_from_slice(&text.as_bytes()[..n]);
    }
    let put = |o: &mut [u8], at: usize, v: u32| o[at..at + 4].copy_from_slice(&v.to_le_bytes());
    put(out, base + 0x328, rc.body_style as i32 as u32);
    for (k, v) in rc.dash.iter().enumerate() {
        put(out, base + 0x524 + 4 * k, *v);
    }
    put(out, SPEEDUNITS, rc.speed_units);
    for (k, v) in rc.dials.iter().enumerate() {
        put(out, DIAL_WORDS + 4 * k, *v as u32);
    }
}

/// The recorded race car of an original-format `.rpl` (see [`RplCar`]): the player's slot (`LOCAL_CAR`, slot 0 for a
/// race on one machine). `None` when the slot carries no `.SOUNDNAME` — 0x4EEDA0 writes one for every launch, so
/// such a file was written by the port before it wrote these fields, and only its `.FILENAME` / `.SPECNAME` stand
/// (`ReplaySetup::file_car`).
pub fn rpl_car(data: &[u8]) -> Option<RplCar> {
    use snapshot as f;
    if data.len() < SNAPSHOT_LEN {
        return None;
    }
    let slot = (bytes::read_u32(data, f::LOCAL_CAR) as usize).min(8);
    let base = f::CARS + slot * f::CAR_STRIDE;
    let text = |at: usize| {
        let b = &data[base + at..base + at + 0x40];
        b[..b.iter().position(|x| *x == 0).unwrap_or(0x40)].iter().map(|&c| c as char).collect::<String>()
    };
    let sound = text(0x2E8);
    if sound.is_empty() {
        return None;
    }
    let u = |at: usize| bytes::read_u32(data, at);
    Some(RplCar {
        model: text(0x228),
        sim: text(0x268),
        ai_spec: text(0x2A8),
        sound,
        body_style: u(base + 0x328) as i32 as i16,
        dash: std::array::from_fn(|k| u(base + 0x524 + 4 * k)),
        speed_units: u(SPEEDUNITS),
        dials: std::array::from_fn(|k| u(DIAL_WORDS + 4 * k) as i32),
    })
}

/// The inverse of [`put_car_record`] for slot `slot` of a snapshot; `None` when the slot holds no car (`.TYPE` 0).
pub(super) fn get_car_record(data: &[u8], slot: usize) -> Option<CarRecord> {
    use snapshot as f;
    let base = f::CARS + slot * f::CAR_STRIDE;
    let u32at = |at: usize| bytes::read_u32(data, base + at);
    let f32at = |at: usize| bytes::read_f32(data, base + at);
    let car_id = u32at(f::CAR_TYPE) as u16;
    if car_id == 0 {
        return None;
    }
    let colour = u32at(f::CAR_COLOUR);
    let dn = &data[base + f::CAR_DRIVERNAME..base + f::CAR_DRIVERNAME + f::CAR_DRIVERNAME_LEN];
    let name: String = dn[..dn.iter().position(|b| *b == 0).unwrap_or(dn.len())].iter().map(|&b| b as char).collect();
    let pos = u32at(0x174);
    let personality = u32at(0x14C) as i32 as i16;
    let skill = (personality != 0).then(|| std::array::from_fn(|k| [f32at(0x154 + 4 * k), f32at(0x164 + 4 * k)]));
    let ids: Vec<i16> = (0..20).map(|k| u32at(0x28 + 4 * k) as i32 as i16).filter(|id| *id != 0).collect();
    let part_damage: Vec<f32> = if ids.is_empty() { Vec::new() } else { (0..ids.len()).map(|k| f32at(0x78 + 4 * k)).collect() };
    let words: Vec<u32> = SETUP_IDS.iter().map(|id| f::car_field(*id).map_or(0, |(off, _)| u32at(off))).collect();
    let setup = words.iter().any(|w| *w != 0).then(|| std::array::from_fn(|k| words[k] as i32 as f32 / 65536.0));
    Some(CarRecord {
        car_id,
        paint: [(colour >> 16) as u8, (colour >> 8) as u8, colour as u8],
        name,
        grid: (pos != 0).then(|| pos - 1),
        decal: u32at(0x510) as i32,
        personality,
        difficulty: 1.0,
        skill,
        parts: (!ids.is_empty()).then_some(ids),
        part_damage,
        damage: std::array::from_fn(|k| f32at(0xC8 + 4 * k)),
        setup,
        livery: None,
    })
}

/// Write launch records — `(option id, the words after the slot)` — into car slot `slot` of the snapshot `out` the way
/// 0x4B4B80 fills the per-slot table: each id at its field, the words little-endian, cut at the field's end.
pub(super) fn put_car_words(out: &mut [u8], slot: usize, words: &[(u32, Vec<u32>)]) {
    use snapshot as f;
    if slot >= 9 {
        return;
    }
    for (id, w) in words {
        let Some((off, cap)) = f::car_field(*id) else { continue };
        let at = f::CARS + slot * f::CAR_STRIDE + off;
        for (k, x) in w.iter().enumerate() {
            if k * 4 + 4 > cap {
                break;
            }
            out[at + k * 4..at + k * 4 + 4].copy_from_slice(&x.to_le_bytes());
        }
    }
}

/// A `.rpl` in the original's own format: the setup snapshot, the final game tick and the stream
/// (§6.1). The port fills the registry variables it has values for (§16.1) and leaves the rest
/// zero; the original reads whatever a variable holds, so the fields it needs for the race setup
/// are exactly the ones named here.
///
/// **Never round-tripped through the original** — there is no copy of the game to load it into on
/// this machine, so this is written from the documented layout, not from an observed file. The
/// port's own [`ReplayFile`] stays the format it reads back itself.
///
/// `ramp` is the three `.RAMP*` flags car-info slot 0 holds at the save (the last sample's), and
/// `num_cars` is `NUMCARS` as `Race_setCars` 0x4ECF00 sets it: cops + players + opponents +
/// traffic, the traffic already cut to fit nine (0x4ED382…0x4ED399) — the caller knows the counts.
pub fn original_rpl(setup: &ReplaySetup, final_tick: u64, stream: &[u8], ramp: Ramp, num_cars: u32) -> Vec<u8> {
    original_rpl_named(setup, final_tick, stream, ramp, num_cars, &|_| None)
}

/// [`original_rpl`] with the catalogue's `(model, sim)` of a car id, for the `.FILENAME` / `.SPECNAME` the original's
/// loader builds each racer from (`names` of the player's `car_id` is not asked: the setup carries it).
pub fn original_rpl_named(setup: &ReplaySetup, final_tick: u64, stream: &[u8], ramp: Ramp, num_cars: u32, names: &dyn Fn(u16) -> Option<(String, String)>) -> Vec<u8> {
    original_rpl_car(setup, final_tick, stream, ramp, num_cars, names, None)
}

/// [`original_rpl_named`] with the race car's own fields `car` (its record's names, needles and dial words, what
/// 0x4EEDA0 / 0x4EB710 wrote for it) in the player's slot of a race on one machine (a network race's slot holds its
/// own launch records).
pub fn original_rpl_car(
    setup: &ReplaySetup,
    final_tick: u64,
    stream: &[u8],
    ramp: Ramp,
    num_cars: u32,
    names: &dyn Fn(u16) -> Option<(String, String)>,
    car: Option<&RplCar>,
) -> Vec<u8> {
    use snapshot as f;
    let mut out = vec![0u8; RPL_LEN];
    let put = |o: &mut Vec<u8>, at: usize, v: u32| o[at..at + 4].copy_from_slice(&v.to_le_bytes());
    // `RACE_TYPE` / `FEGAME_TYPE` as the launch's 0x4EB470 wrote them (0x4EB54C, 0x4EB4E2); a setup that
    // carries none keeps the port's earlier file: both 0
    put(&mut out, f::RACE_TYPE, u32::from(setup.race_type.unwrap_or(0)));
    put(&mut out, f::FEGAME_TYPE, u32::from(setup.fegame_type.unwrap_or(0)));
    put(&mut out, f::NUM_LAPS, setup.laps);
    put(&mut out, f::SKILL, setup.skill as u32);
    put(&mut out, f::COPS, u32::from(setup.cops));
    put(&mut out, f::DAMAGE, u32::from(setup.damage));
    put(&mut out, f::TRAFFIC_DENSITY, setup.traffic);
    put(&mut out, f::MIRROR, u32::from(setup.mirror));
    put(&mut out, f::REVERSE, u32::from(setup.backwards));
    put(&mut out, f::RAND_SEED, setup.seed);
    // `Replay_save` patches this to 2 so that loading the file lands straight in playback (§6.2)
    put(&mut out, f::REPLAY, 2);
    put(&mut out, f::NUMCARS, num_cars);
    put(&mut out, f::NUMPLAYERRACECARS, 1);
    put(&mut out, f::NUMOPPONENTRACECARS, setup.opponents);
    let name = setup.track.as_bytes();
    // at most 0x3F characters and the NUL inside the 0x40-byte field; the port wrote up to 0x4F,
    // over the start of `FE_PLAYER_FILENAME` (until the audit of 2026-09-26)
    let n = name.len().min(f::FE_PLAYER_FILENAME - f::TRACK_NAME - 1);
    out[f::TRACK_NAME..f::TRACK_NAME + n].copy_from_slice(&name[..n]);
    // slot 0 is the human's car — a network race's is its own race index; the port drives everything else off
    // its own setup
    let me = setup.net.as_ref().map_or(0, |n| (n.local_index as usize).min(8));
    let base = f::CARS + me * f::CAR_STRIDE;
    // `.CAMERA` of the car slot, written first: a network race's own launch record (below) is the
    // same field and wins
    if let Some(c) = &setup.camera {
        for (k, v) in c.iter().take(f::CAR_CAMERA_LEN).enumerate() {
            put(&mut out, base + f::CAR_CAMERA + k * 4, *v);
        }
    }
    // the car slot's `.CABRIODOWN` / `.PASSENGER` (the launch's own words for the player's car)
    if let Some(r) = setup.cabrio_down {
        put(&mut out, base + f::CAR_CABRIODOWN, r);
        put(&mut out, base + f::CAR_PASSENGER, setup.passenger.unwrap_or(0));
    }
    // the block's other launch words and the car-info records: `DERBY`, `NOCOLLISION`, `SCENENUMBER`, the
    // player's record in slot 0 and the opponents' in slots 1...
    put(&mut out, f::DERBY, u32::from(setup.derby.unwrap_or(false)));
    put(&mut out, f::NOCOLLISION, u32::from(setup.nocollision.unwrap_or(false)));
    put(&mut out, f::SCENENUMBER, setup.scene.unwrap_or(0) as i32 as u32);
    // the Display globals the launch's accessor dump (0x4ED653) left in the block; `SPEEDUNITS` among them is
    // written again from the car's fields below when the setup has them
    if let Some(w) = &setup.display {
        for (k, v) in w.iter().enumerate() {
            put(&mut out, DISPLAY_WORDS + 4 * k, *v);
        }
    }
    if setup.net.is_none() {
        // `.TRANSMISSION` +0xC of every racer slot (the launch sends the one gearbox option to each car, 0x4EEDA0)
        // (GB: slot 0 the player's word, slots 1... the opponents' — they differ in mission 0x1D)
        if let Some(a) = setup.transmission {
            for slot in 0..=(setup.opponents as usize).min(8) {
                let w = if slot == 0 { a } else { setup.opponent_transmission.unwrap_or(a) };
                put(&mut out, f::CARS + slot * f::CAR_STRIDE + f::CAR_TRANSMISSION, u32::from(w));
            }
        }
        // the mission's words at their block offsets (0x4EC040's options 0xF4…0xFF)
        if let Some(w) = &setup.mission {
            for (at, v) in MISSION_WORDS.iter().zip(w) {
                put(&mut out, *at, *v as u32);
            }
        }
        if let Some(c) = &setup.player {
            put_car_record(&mut out, 0, c, num_cars);
            put_car_names(&mut out, 0, Some((setup.car.clone(), setup.sim.clone())));
        }
        for (k, c) in setup.opponent_cars.iter().flatten().enumerate() {
            put_car_record(&mut out, k + 1, c, num_cars);
            put_car_names(&mut out, k + 1, names(c.car_id));
        }
        if let Some(rc) = car {
            put_rpl_car(&mut out, 0, rc);
        }
    }
    if let Some(net) = &setup.net {
        // **A network race's snapshot** (`replay.md` §18.15): `FEGAME_TYPE` 3, the launch's `COMM_MODE` 4 and
        // `COMMSPOSITIONAL` 0 (an input-exchange race), `[0x65741C]` the recorded machine's own race index, the
        // humans as the players — and **one car-info record per human**, each the launch record 0x4B4B80 wrote
        // into its slot, then the host's traffic cars' after them (`.TYPE` 0xB, `.CLASS` 4)
        put(&mut out, f::FEGAME_TYPE, f::GAME_TYPE_NETWORK);
        put(&mut out, f::COMM_MODE, 4);
        put(&mut out, f::COMMSPOSITIONAL, 0);
        put(&mut out, f::LOCAL_CAR, net.local_index);
        put(&mut out, f::NUMPLAYERRACECARS, 1 + net.seats.len() as u32);
        put(&mut out, f::NUMOPPONENTRACECARS, 0);
        for (k, v) in &net.fe_txt {
            match k.as_str() {
                "weather" => put(&mut out, f::WEATHER, *v),
                "fog" => put(&mut out, f::FOG, *v),
                "time" => put(&mut out, f::TIME, *v),
                _ => {}
            }
        }
        put_car_words(&mut out, me, &net.own_words);
        for s in &net.seats {
            put_car_words(&mut out, s.race_index as usize, &s.words);
        }
        let players = 1 + net.seats.len();
        for (k, t) in net.traffic.iter().enumerate() {
            let text = |b: &[u8]| -> Vec<u32> { b.chunks(4).map(|c| u32::from_le_bytes(std::array::from_fn(|i| c.get(i).copied().unwrap_or(0)))).collect() };
            put_car_words(
                &mut out,
                players + k,
                &[(0x13D, text(t.model.as_bytes())), (0x141, text(&t.name)), (0x225, vec![t.colour]), (0x21F, vec![0xB]), (0x220, vec![4])],
            );
        }
    }
    if setup.net.as_ref().is_none_or(|n| n.own_words.is_empty()) {
        put(&mut out, base + f::CAR_TYPE, setup.car_id as u32);
    }
    // the three flags as the car-info holds them — the port wrote `.RAMPS = 1` and nothing else
    // (until the audit of 2026-09-26)
    put(&mut out, base + f::CAR_RAMPS, u32::from(ramp.steer));
    put(&mut out, base + f::CAR_RAMPG, u32::from(ramp.gas));
    put(&mut out, base + f::CAR_RAMPB, u32::from(ramp.brake));
    // `.DRIVERNAME` (+0x17C, §16.2): `Replay_begin`'s bulk restore hands it back on playback, so
    // an original `.rpl` this port writes carries the recording driver's name too (§18.11)
    let dn = setup.driver_name.as_bytes();
    let n = dn.len().min(f::CAR_DRIVERNAME_LEN - 1);
    out[base + f::CAR_DRIVERNAME..base + f::CAR_DRIVERNAME + n].copy_from_slice(&dn[..n]);
    out[SNAPSHOT_LEN..SNAPSHOT_LEN + 4].copy_from_slice(&(final_tick as u32).to_le_bytes());
    let n = stream.len().min(STREAM_LEN);
    out[SNAPSHOT_LEN + 4..SNAPSHOT_LEN + 4 + n].copy_from_slice(&stream[..n]);
    out
}

/// Read back what the port understands of an original `.rpl`: the setup fields of §16.1, the final
/// tick and the stream. The file has no header to check, so the only validation is its length —
/// which is what the original does too (§6.3 reads whatever size the file has).
pub fn parse_original_rpl(data: &[u8]) -> Option<(ReplaySetup, u64, Vec<u8>)> {
    use snapshot as f;
    if data.len() < SNAPSHOT_LEN + 4 {
        return None;
    }
    // every read below lies inside the snapshot and the final tick after it (the asserts at `SNAPSHOT_LEN`)
    let u32at = |at: usize| bytes::read_u32(data, at);
    // the launch's own fields of the player's slot ([`rpl_car`]): `SPEEDUNITS` and the Display words are read only with them
    let recorded_car = rpl_car(data);
    let local_base = f::CARS + (u32at(f::LOCAL_CAR) as usize).min(8) * f::CAR_STRIDE;
    let end = data[f::TRACK_NAME..f::FE_PLAYER_FILENAME].iter().position(|b| *b == 0).unwrap_or(0);
    let track: String = data[f::TRACK_NAME..f::TRACK_NAME + end].iter().map(|&b| b as char).collect();
    // `.DRIVERNAME` (+0x17C, §16.2), restored by `Replay_begin`'s bulk `memcpy` on playback —
    // the same field the standings / summary / plate read (§18.11's gap, closed here)
    let dn_start = f::CARS + f::CAR_DRIVERNAME;
    let dn_end = data[dn_start..dn_start + f::CAR_DRIVERNAME_LEN].iter().position(|b| *b == 0).unwrap_or(0);
    let driver_name: String = data[dn_start..dn_start + dn_end].iter().map(|&b| b as char).collect();
    let setup = ReplaySetup {
        track,
        car: String::new(),
        sim: String::new(),
        car_id: u32at(f::CARS + f::CAR_TYPE) as u16,
        file_car: {
            let name = |at: usize| {
                let b = &data[f::CARS + at..f::CARS + at + 0x40];
                b[..b.iter().position(|x| *x == 0).unwrap_or(0x40)].iter().map(|&c| c as char).collect::<String>()
            };
            Some((name(0x228), name(0x268))).filter(|(m, _)| !m.is_empty())
        },
        paint: [0, 0, 0],
        laps: u32at(f::NUM_LAPS),
        opponents: u32at(f::NUMOPPONENTRACECARS),
        traffic: u32at(f::TRAFFIC_DENSITY),
        cops: u32at(f::COPS) != 0,
        damage: u32at(f::DAMAGE) != 0,
        backwards: u32at(f::REVERSE) != 0,
        mirror: u32at(f::MIRROR) != 0,
        seed: u32at(f::RAND_SEED),
        skill: u32at(f::SKILL) as u8,
        driver_name,
        net: None,
        // the three words of the launch block `Replay_begin` restores: read as they stand (the file has
        // no way to say "absent": a port-written file from before them holds 0 / 0 / zeros)
        race_type: Some(u32at(f::RACE_TYPE) as u8),
        fegame_type: Some(u32at(f::FEGAME_TYPE) as u8),
        camera: Some((0..f::CAR_CAMERA_LEN).map(|k| u32at(f::CARS + f::CAR_CAMERA + k * 4)).collect()),
        // the car-info records: slot 0 the player's, slots 1... the opponents'; a file the port wrote before
        // them holds zeros there (no `.TYPE`): `None`
        player: get_car_record(data, 0).filter(|c| c.parts.is_some()),
        opponent_cars: {
            let n = (u32at(f::NUMOPPONENTRACECARS) as usize).min(8);
            let list: Vec<CarRecord> = (1..=n).map_while(|k| get_car_record(data, k)).collect();
            (n > 0 && list.len() == n).then_some(list)
        },
        scene: Some(u32at(f::SCENENUMBER) as i32 as i16),
        derby: Some(u32at(f::DERBY) != 0),
        nocollision: Some(u32at(f::NOCOLLISION) != 0),
        // slot 0's gearbox word (an `.rpl` with no car-info record is older than the field: none)
        // the mission's words, only for a Factory Driver launch (`FEGAME_TYPE` 9)
        mission: (u32at(f::FEGAME_TYPE) == 9).then(|| std::array::from_fn(|k| u32at(MISSION_WORDS[k]) as i32)),
        transmission: get_car_record(data, 0).filter(|c| c.parts.is_some()).map(|_| u32at(f::CARS + f::CAR_TRANSMISSION) == 1),
        // slot 1's word, when the file has an opponent's record
        opponent_transmission: get_car_record(data, 1).filter(|c| c.parts.is_some()).map(|_| u32at(f::CARS + f::CAR_STRIDE + f::CAR_TRANSMISSION) == 1),
        // the original's block holds the record's fields, not the record: [`rpl_car`] reads them (`.FILENAME`,
        // `.SPECNAME`, `.AISPECNAME`, `.SOUNDNAME`, `.BODYSTYLE`, the needles, the dial words), which is all the
        // original's playback builds the car from
        car_record: None,
        // `SPEEDUNITS`, restored with the block: read when the slot carries the launch's fields (an `.rpl` the port
        // wrote before them holds 0 there, not a recorded value)
        speed_units: recorded_car.as_ref().map(|rc| rc.speed_units),
        // the fifteen Display globals, restored with the block (0x413DB6…0x413DCF): read under the same test (a
        // launch's file always has the slot's fields; an `.rpl` the port wrote before them holds zeros, and one it
        // wrote before the Display words, 2026-12-05, reads as layout 1 with the box: what zeros stand for)
        display: recorded_car.as_ref().map(|_| std::array::from_fn(|k| u32at(DISPLAY_WORDS + 4 * k))),
        // the player's slot's `.CABRIODOWN` / `.PASSENGER`, restored with the block: read under the same test (an `.rpl` the
        // port wrote before them holds 0 there, which is what a launch without `Car.Roof` down or a passenger leaves)
        cabrio_down: recorded_car.as_ref().map(|_| u32at(local_base + f::CAR_CABRIODOWN)),
        passenger: recorded_car.as_ref().map(|_| u32at(local_base + f::CAR_PASSENGER)),
    };
    let final_tick = u32at(SNAPSHOT_LEN) as u64;
    let stream = data[SNAPSHOT_LEN + 4..].to_vec();
    Some((setup, final_tick, stream))
}
