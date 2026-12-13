//! The original save-game layout: profiles, `player.lst` and the `.sav` container
//! (`RE/notes/savegame.md`, CONFIRMED unless noted).
//!
//! **Where the files go.** The original keeps everything in `<gamedir>\SaveData\`, created at
//! start-up by 0x4B6AA0, and uses no other location. This port treats the installation as
//! read-only reference material, so the same directory tree lives under
//! `PorscheUnleashed/SaveData/` under the per-OS data dir ([`nfs_assets::platform::data_dir`]) (override with `NFS5_SAVE_DIR`).
//! Everything *inside* it — file names, `player.lst`, `nfs5.trk`, the `.sav` byte layout — is the
//! original's.
//!
//! **A profile is a file** (§2): the stem is `<picture-digit><Name>`, the digit being the driver
//! picture 0..9 (`[0x5DB748]`, the same value that is stored inside `PlayerInfo`, *not* a format
//! version). `XXDefXX.sav` is the new-career template and is hidden from the list; the list is
//! sorted with the original's comparator `strcmp(a+1, b+1)`, i.e. by name, ignoring the digit, and
//! a name may not be reused with a different digit.
//!
//! **What the port writes.** [`career_to_sav`] fills `PlayerInfo`, `Tournament` and `Missions` —
//! the three modules that carry the career (§9.4) — from the port's own career state, embedding
//! the same record images the original does (`nfs5.trn`, `nfs5.fac`, the FE car object built on
//! the `nfs5.car` record), plus an `accessor` block holding the values the port actually has
//! (§6.2a gives the class, and so the payload shape, of all 223 statically registered names). A subset is
//! legal: the original looks every name up in its own registry and anything absent keeps its
//! default (§9.6).
//!
//! **The `.sav` is the only career save** (2026-10-01): start-up and every front-end entry
//! read the career from it ([`load_profile_career`]), as the original's `LoadInfo` does. The port's
//! own JSON career of before (`career.json`) is folded in once by [`migrate_legacy_json`] and
//! renamed; nothing writes it any more.

use crate::career::{Career, CareerTables, EventResult, OwnedCar, TournamentState};
use nfs_formats::bytes;
use nfs_formats::career::{Era, MISSION_RECORD_SIZE, PART_RECORD_SIZE, TOURNAMENT_RECORD_SIZE};
use nfs_formats::fedata::CAR_RECORD_SIZE;
use nfs_formats::sav::{AccessorBlock, AccessorValue, KnockoutState, PlayerInfo, SaveFile, SavedCar, SavedPart, TournamentModule, UsedCarMarket, FE_CAR_IMAGE};
use std::path::{Path, PathBuf};

/// `[0x5D8F2C]` / `[0x5DB748]` default driver picture.
pub const DEFAULT_PICTURE: u8 = 8;
/// The template profile the original writes at start-up and clones for a new career (§2.3).
pub const TEMPLATE_STEM: &str = "XXDefXX";

/// `SaveData\`, relocated out of the read-only installation (see the module docs).
pub fn save_dir() -> PathBuf {
    if let Some(d) = crate::config::save_root_override() {
        return d;
    }
    nfs_assets::platform::data_dir().join("SaveData")
}

/// One profile: the file `SaveData\<picture><name>.sav`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Profile {
    /// Driver picture 0..9 — the leading digit of the file name.
    pub picture: u8,
    pub name: String,
}

impl Profile {
    pub fn new(name: impl Into<String>, picture: u8) -> Self {
        Self { picture: picture.min(9), name: name.into() }
    }
    /// `sprintf("%d%s", pictureIdx, name)` (0x4DEDA0).
    pub fn stem(&self) -> String {
        format!("{}{}", self.picture, self.name)
    }
    pub fn path(&self, dir: &Path) -> PathBuf {
        dir.join(format!("{}.sav", self.stem()))
    }
    /// The reverse of the `%d%s`: `LoadInfo` takes the name as `stem + 1` (0x4DEC26).
    pub fn from_stem(stem: &str) -> Option<Self> {
        let mut c = stem.chars();
        let d = c.next()?.to_digit(10)? as u8;
        Some(Self { picture: d, name: c.as_str().to_string() })
    }
}

/// `RebuildUserList` 0x4DEF60: every `*.sav` except the template, sorted by `strcmp(a+1, b+1)`.
///
/// The length test (0x4DF08B…0x4DF093, `strlen >= 0x64` skips) is on the **whole file name**:
/// the enumerator 0x59E270 builds `"%s%s"` of the root and the `"%s*.sav"` pattern, and 0x59FEB0
/// puts each `FindFirstFileA` / `FindNextFileA` result's `cFileName` (the find data's `+0x2C`,
/// `[esp+0x58]` there) into the set 0x59FFE0 walks — name and `.sav` together, no directory. So
/// a stem of 96 characters is already left out. (history: `game-history.md` §18.1)
pub fn list_profiles(dir: &Path) -> Vec<Profile> {
    let mut out = Vec::new();
    let Ok(rd) = std::fs::read_dir(dir) else { return out };
    for e in rd.flatten() {
        let name = e.file_name().to_string_lossy().to_string();
        let Some(stem) = name.split('.').next() else { continue };
        if !name.to_lowercase().ends_with(".sav") || name.len() >= 0x64 || stem == TEMPLATE_STEM {
            continue;
        }
        if let Some(p) = Profile::from_stem(stem) {
            out.push(p);
        }
    }
    // 0x4DF370 compares the stems from their second character, so the digit never orders the list.
    out.sort_by(|a, b| a.name.as_bytes().cmp(b.name.as_bytes()));
    out
}

/// `IsProfileNameTaken` 0x4DE510: a name is taken if any of the ten digits already uses it, and
/// the empty name is rejected.
pub fn name_taken(dir: &Path, name: &str) -> bool {
    name.is_empty() || (0..=9).any(|d| dir.join(format!("{d}{name}.sav")).exists())
}

/// `player.lst` (0x4DEC7B / 0x4DEF70): the raw stem of the profile to auto-select, no terminator,
/// ignored when longer than 100 bytes.
pub fn read_player_lst(dir: &Path) -> Option<String> {
    let d = std::fs::read(dir.join("player.lst")).ok()?;
    (d.len() <= 0x64).then(|| d.iter().map(|&b| b as char).collect())
}

pub fn write_player_lst(dir: &Path, stem: &str) -> std::io::Result<()> {
    std::fs::create_dir_all(dir)?;
    std::fs::write(dir.join("player.lst"), stem.as_bytes())
}

/// `DeleteProfile` 0x4DE8A0: the `.sav` plus the two per-profile HUD copies, which carry the name
/// **without** the digit (`inc esi` at 0x4DE8F8).
pub fn delete_profile(dir: &Path, p: &Profile) -> std::io::Result<()> {
    let _ = std::fs::remove_file(dir.join(format!("{}1.hud", p.name)));
    let _ = std::fs::remove_file(dir.join(format!("{}2.hud", p.name)));
    std::fs::remove_file(p.path(dir))
}

// ---------------------------------------------------------------------------------------------
// FE car object
// ---------------------------------------------------------------------------------------------

/// Offsets inside the FE car object (`FECar::init` 0x4EEBA0 / 0x4EEC55, CONFIRMED).
///
/// `savegame.md` §4.7 says the image "begins with the 1648-byte `nfs5.car` record"; reading the
/// constructor shows it is off by four — `car+0x00` is a per-object instance dword and the
/// `rep movsd` of 0x19C dwords lands the record at `car+0x04`.
///
/// *(Corrected 2026-09-26.)* The instance dword is not "the lowest value no other car uses": the
/// loop at 0x4EEBFE…0x4EEC1F walks the count of `[0x69188C]` but compares the **new car's own**
/// `[ebp+0]` (`mov esi, [ebp]` at 0x4EEC0E, `ebp` = this) with the candidate, so it comes out 1
/// when other cars exist and the fresh object's first dword is 0, and 0 otherwise — the heap's
/// contents decide. The loader copies the saved dword back verbatim.
///
/// *(Settled 2026-09-27.)* `career.md` §10.9 "The instance dword, settled as far as it goes"
/// traces every touch of the registry `[0x69188C]` — its creator 0x4EE2AA, its destructor
/// 0x4EE2F0, the car destructor's pointer removal 0x4EE56B…0x4EE5B4 and the constructor's own
/// loop 0x4EEBF0…0x4EEC21 — and finds `car+0x00` read nowhere else. Independently re-walked here
/// (`fecar_init.txt`/`fecar_save.txt`/`fecar_load.txt`, `$S/save3/`): Save 0x4EE8D0 and Load
/// 0x4EE6A0 both move it as part of the flat 0x1D6-dword `rep movsd`, never singling it out, and
/// no accessor vtable (`FEOwnedCarAccessor` 0x5B7868 included) reads `+0x00`. So the field is
/// dead once written: nothing, on either side, ever reads it back for a decision. The port no
/// longer writes the car's index (that was invented, and unreachable besides); it writes what the
/// rule above gives for the case it cannot avoid making concrete — the port's own buffer is
/// `vec![0u8; FE_CAR_IMAGE]`, so the "fresh object's first dword is 0" half of the rule always
/// holds, and no other `SavedCar` exists yet at the point each is built, so `0`.
pub mod car {
    /// `car+0x04`, 0x670 bytes: the `nfs5.car` record.
    pub const RECORD: usize = 0x04;
    /// The six values `FECar::init` takes after the record. Which front-end accessor owns which
    /// slot is HIGH, not CONFIRMED: the six `OwnedCar.*` accessors are constructed in the order
    /// ExtColour, IntColour, S1Colour, S2Colour, PackageNum, DecalNum (0x4F1EF7…0x4F2004) into
    /// consecutive object slots, and the six getters sit in the matching consecutive vtable slots
    /// +0x74…+0x88 of `FEOwnedCarAccessor` (vtable 0x5B7868) reading +0x674…+0x688 in order.
    pub const EXT_COLOUR: usize = 0x674;
    pub const INT_COLOUR: usize = 0x678;
    pub const S1_COLOUR: usize = 0x67C;
    pub const S2_COLOUR: usize = 0x680;
    pub const PACKAGE_NUM: usize = 0x684;
    pub const DECAL_NUM: usize = 0x688;
    /// Career fields (`career.md` §8/§10, CONFIRMED).
    pub const ASKING_PRICE: usize = 0x68C;
    pub const GONE: usize = 0x690;
    pub const LISTED: usize = 0x691;
    pub const OFFER_PENDING: usize = 0x692;
    pub const OFFER: usize = 0x694;
    pub const MILEAGE: usize = 0x698;
    pub const WINS: usize = 0x69C;
    /// 1 = the player's car, 0 = a used-car-market car.
    pub const OWNED: usize = 0x6A0;
    pub const PURCHASE_PRICE: usize = 0x6A4;
    /// The ten body-damage zones the car was parked with (f32): the park 0x4EDD40 stores the
    /// race's result record `+0x1C4…` here (0x4EDD74…0x4EDD89, `[FECar + 0x4E4 + 0x1C4 + 4k]`),
    /// the launch hands them to the race as option 0x14D (0x4EF420…0x4EF459, zero for game types
    /// 0…3 and 9), and Save 0x4EE8D0 / Load 0x4EE6A0 move them with the rest of the flat 0x758-byte
    /// image (`rep movsd`, 0x1D6 dwords, 0x4EE8E4 / 0x4EE76A). Ends where `SETUP` begins.
    pub const ZONE_DAMAGE: usize = 0x6A8;
    /// The 17 setup floats and the backup the setup screen restores from (`career.md` §12); the two
    /// blocks end exactly at the 0x758-byte image.
    pub const SETUP: usize = 0x6D0;
    pub const SETUP_BACKUP: usize = 0x714;
}

/// Build the FE car image the save stores for one garage car (`players = true`) or one car the
/// used-car market generated (`false`).
///
/// A car loaded from a `.sav` ([`OwnedCar::saved`]) is written over **its own image as it was
/// read** — Save 0x4EE8D0 writes the object back with the flat copy its loader made (0x4EE8E4 /
/// 0x4EE76A), so the instance dword, the record at `+4` (an add-on car's edited one included) and
/// the padding bytes between the career fields come back as they were — and only the groups of
/// fields the career changed since the load are rewritten (`savegame.md` §4.7b). A car the port
/// built gets the catalogue's record, as `FECar::init` 0x4EEBA0 copied it.
fn car_image(tables: &CareerTables, c: &OwnedCar, players: bool) -> SavedCar {
    let base = c.saved.as_ref().map(|s| s.base.as_ref());
    // whether a group of fields must be written: always for a port-built car, else only when the
    // career changed it since the load
    let changed = |same: &dyn Fn(&OwnedCar) -> bool| base.is_none_or(|b| !same(b));
    let mut car = match &c.saved {
        Some(s) => s.car.clone(),
        None => {
            // car+0x00, the instance dword: nothing reads it back (see the module doc above), so
            // it is left at the buffer's own zero rather than an invented per-car index.
            let mut image = vec![0u8; FE_CAR_IMAGE];
            if let Some(i) = tables.catalog.iter().position(|e| e.id == c.car_id) {
                let base = i * CAR_RECORD_SIZE;
                if let Some(rec) = tables.raw.car.get(base..base + CAR_RECORD_SIZE) {
                    image[car::RECORD..car::RECORD + CAR_RECORD_SIZE].copy_from_slice(rec);
                }
            }
            SavedCar::new(image)
        }
    };
    // The six appearance dwords (`savegame.md` §4.7a): the colours the paint shop's rows hold —
    // interior `rec+0x530 + 16·i`, stripes `rec+0x3F0` / `rec+0x3F4 + 16·i`, each packed
    // big-endian as the getters read them — the package index and the race number, all off the
    // object's own record. A bought car's rows are what the dealership had (0x501CF0: the
    // interior chosen there, paint set 0's stripes, package 0x508E70's 0).
    // (history: `game-history.md` §18.2)
    if changed(&|b| b.paint_set == c.paint_set && b.trim == c.trim && b.custom == c.custom) {
        let be = |o: usize| bytes::get_u32_be(&car.image, car::RECORD + o).unwrap_or(0);
        let t = c.trim;
        let (s1, s2, int) = (be(0x3F0 + 16 * t.stripe1 as usize), be(0x3F4 + 16 * t.stripe2 as usize), be(0x530 + 16 * t.interior as usize));
        // a colour that is not a row — a saved custom colour chosen in the paint shop — is written as
        // the dword itself, which is all the original ever keeps there (§4.7a, `OwnedCar::custom`)
        let [cx, ci, c1, c2] = c.custom;
        if let Some(p) = c.record(tables).and_then(|e| e.paint_sets.get(c.paint_set as usize)) {
            car.set_field_u32(car::EXT_COLOUR, cx.unwrap_or(p.packed[0]));
            car.set_field_u32(car::INT_COLOUR, ci.unwrap_or(int));
            car.set_field_u32(car::S1_COLOUR, c1.unwrap_or(s1));
            car.set_field_u32(car::S2_COLOUR, c2.unwrap_or(s2));
            car.set_field_u32(car::PACKAGE_NUM, t.package as u32);
            car.set_field_u32(car::DECAL_NUM, t.decal as i32 as u32);
        }
    }
    if changed(&|b| b.asking_price == c.asking_price) {
        car.set_field_u32(car::ASKING_PRICE, c.asking_price.unwrap_or(0));
        // a market car carries its price at `+0x68C` (0x4F8577) but is not "listed": that byte is
        // the player's own for-sale flag, and the constructor leaves it 0 (0x4EEC55…)
        car.set_field_u8(car::LISTED, u8::from(players && c.asking_price.is_some()));
    }
    if changed(&|b| b.offer == c.offer) {
        car.set_field_u8(car::OFFER_PENDING, u8::from(c.offer.is_some()));
        car.set_field_u32(car::OFFER, c.offer.unwrap_or(0));
    }
    if changed(&|b| b.mileage == c.mileage) {
        car.set_field_u32(car::MILEAGE, c.mileage);
    }
    if changed(&|b| b.wins == c.wins) {
        car.set_field_u32(car::WINS, c.wins);
    }
    // 0x4F853E: a car the market generated has `+0x6A0 = 0`; the market's writer 0x4F7A10 stores
    // only those
    car.set_field_u8(car::OWNED, u8::from(players));
    if changed(&|b| b.purchase_price == c.purchase_price) {
        car.set_field_u32(car::PURCHASE_PRICE, c.purchase_price);
    }
    // the zones the car was parked with (`car::ZONE_DAMAGE`); until 2026-10-01 the port left them
    // 0, so every front-end entry's reload (0x4D3B52) undented the garage car — EV1 audit
    if changed(&|b| b.damage.map(f32::to_bits) == c.damage.map(f32::to_bits)) {
        for (i, z) in c.damage.iter().enumerate() {
            car.set_field_u32(car::ZONE_DAMAGE + i * 4, z.to_bits());
        }
    }
    // the setup and the copy the screen's "cancel" restores from (0x4EF4C0/0x4EF4E0)
    if changed(&|b| b.setup.map(f32::to_bits) == c.setup.map(f32::to_bits) && b.setup_backup.map(f32::to_bits) == c.setup_backup.map(f32::to_bits)) {
        for (i, v) in c.setup.iter().enumerate() {
            car.set_field_u32(car::SETUP + i * 4, v.to_bits());
            car.set_field_u32(car::SETUP_BACKUP + i * 4, c.setup_backup[i].to_bits());
        }
    }
    // Only the part id and the float at part+0x164 survive a save/load (§4.7). That float is the
    // damage the part carries, so the port writes what the car has accumulated and falls back to
    // the `nfs5.prt` record for a part that has never been raced. The stock list `car+0x75C` goes
    // first (0x4EE8D0), each copy with its own `+0x164`. A loaded car whose lists the career has
    // not touched writes them as read, the installed one in the loader's sort (below; PORT-DEVIATION
    // D40's rebuilt stock list lives in the port's state only).
    let bits = |v: &[(i16, f32)]| v.iter().map(|(id, s)| (*id, s.to_bits())).collect::<Vec<_>>();
    if changed(&|b| b.parts == c.parts && bits(&b.stock) == bits(&c.stock) && bits(&b.part_state) == bits(&c.part_state)) {
        car.removed = c.stock.iter().map(|(id, state)| SavedPart { id: *id as i32, state: *state }).collect();
        car.installed = c
            .parts
            .iter()
            .map(|id| {
                let state = c.part_state.iter().find(|(pid, _)| pid == id).map(|(_, s)| *s).unwrap_or_else(|| {
                    tables
                        .parts
                        .iter()
                        .position(|p| p.id == *id)
                        .and_then(|i| bytes::get_f32(&tables.raw.prt, i * PART_RECORD_SIZE + 0x164))
                        .unwrap_or(0.0)
                });
                SavedPart { id: *id as i32, state }
            })
            .collect();
    } else {
        // the lists as read, except the installed one in the loader's order: 0x4EE853…0x4EE8AE
        // exchange-sorts the object's `+0x758` at the load and Save 0x4EE8D0 writes the object back,
        // so the original's next file holds the sorted list (PA-SAVNET-KO-LATE: a garage car whose
        // file order differs, as the seed of a launch save, comes back sorted)
        sort_installed(tables, &mut car.installed, |p| p.id);
    }
    car
}

/// [`owned_from_image`] with the image kept ([`OwnedCar::saved`]): the car the port works on carries
/// its own record from here on, as the original's object does after Load 0x4EE6A0. `adjust` is the
/// module loader's own touch on the car before it counts as loaded (0x4F7750's price for a market car).
fn loaded_car(tables: &CareerTables, image: &SavedCar, adjust: impl FnOnce(&mut OwnedCar)) -> OwnedCar {
    let record = image.image.get(car::RECORD..car::RECORD + CAR_RECORD_SIZE).and_then(|r| nfs_formats::fedata::parse_car_catalog(r).ok()).and_then(|mut v| v.pop());
    let mut o = owned_from_image(tables, image, record.as_ref());
    adjust(&mut o);
    if let Some(record) = record {
        // ENHANCEMENT E53 (open font): a record's names are Windows-1252, as the catalogue's are
        crate::text::register_latin1_names(std::iter::once(record.display_name.clone()));
        if tables.car(o.car_id).is_none_or(|e| e.display_name != record.display_name || e.model != record.model || e.sim != record.sim) {
            tracing::info!(id = o.car_id, name = %record.display_name, model = %record.model, sim = %record.sim, sound = %record.sound_set, "a saved car carries its own nfs5.car record (an add-on car or an edited one)");
        }
        let base = Box::new(o.clone());
        o.saved = Some(std::sync::Arc::new(crate::career::SavedCarState { car: image.clone(), record, base }));
    }
    o
}

/// **0x4EE853…0x4EE8AE**, the end of the FE car's loader: the installed list `+0x758` exchange-sorted — for i, for j > i, swap
/// when 0x49C350(v[j], v[i]) ([`crate::career::part_less`]); a part id `nfs5.prt` lacks is never swapped. `id` is an entry's
/// part id.
fn sort_installed<T>(tables: &CareerTables, v: &mut [T], id: impl Fn(&T) -> i32) {
    let rec = |e: &T| {
        let id = id(e);
        tables.parts.iter().find(|p| i32::from(p.id) == id)
    };
    for i in 0..v.len() {
        for j in i + 1..v.len() {
            if let (Some(a), Some(b)) = (rec(&v[j]), rec(&v[i]))
                && crate::career::part_less(a, b)
            {
                v.swap(i, j);
            }
        }
    }
}

fn owned_from_image(tables: &CareerTables, car: &SavedCar, record: Option<&nfs_formats::fedata::CarCatalogEntry>) -> OwnedCar {
    let car_id = u16::from_le_bytes([car.image.get(car::RECORD).copied().unwrap_or(0), car.image.get(car::RECORD + 1).copied().unwrap_or(0)]);
    // the rows back from the colours they hold; a colour no row holds — a custom one — is kept as
    // the colour with row 0 under it (`OwnedCar::custom`), a zero dword as row 0
    let rec = car.image.get(car::RECORD..car::RECORD + CAR_RECORD_SIZE).unwrap_or(&[]);
    let mut custom = [None; 4];
    let mut row = |slot: usize, base: usize, count_at: usize, v: u32| -> u8 {
        let n = bytes::get_u16(rec, count_at).map_or(0, usize::from).min(40);
        let at = (0..n).position(|i| bytes::get_u32_be(rec, base + 16 * i) == Some(v));
        if at.is_none() && v != 0 {
            custom[slot] = Some(v);
        }
        at.unwrap_or(0) as u8
    };
    let paint_set = row(0, 0x3EC, 0x3E6, car.field_u32(car::EXT_COLOUR));
    let trim = crate::career::Trim {
        interior: row(1, 0x530, 0x528, car.field_u32(car::INT_COLOUR)),
        stripe1: row(2, 0x3F0, 0x3E6, car.field_u32(car::S1_COLOUR)),
        stripe2: row(3, 0x3F4, 0x3E6, car.field_u32(car::S2_COLOUR)),
        // the list has eight rows; anything else is an older port save's paint-set dword (0 / 205)
        package: Some(car.field_u32(car::PACKAGE_NUM)).filter(|p| *p < 8).unwrap_or(0) as u8,
        decal: (car.field_u32(car::DECAL_NUM) as i32).clamp(-1, 99) as i8,
    };
    // 0x4EE6A0 clears both lists and pushes the first n1 saved parts onto `+0x75C`, the rest onto
    // `+0x758` (0x4EE7F2 / 0x4EE817), each a fresh copy of the table record (0x49C470) with the
    // saved `+0x164`; an id the table lacks fails the load (0x4EE7BA), here it is dropped
    let known = |p: &&SavedPart| tables.parts.iter().any(|t| t.id as i32 == p.id);
    let mut owned = OwnedCar {
        car_id,
        paint_set,
        trim,
        custom,
        parts: car.installed.iter().filter(known).map(|p| p.id as i16).collect(),
        stock: car.removed.iter().filter(known).map(|p| (p.id as i16, p.state)).collect(),
        mileage: car.field_u32(car::MILEAGE),
        wins: car.field_u32(car::WINS),
        // the damage figure is rebuilt from the parts' states below (0x4EF960)
        damage_pct: 0.0,
        // the parked zones, `car::ZONE_DAMAGE` (0x4EE6A0's flat copy)
        damage: std::array::from_fn(|i| f32::from_bits(car.field_u32(car::ZONE_DAMAGE + i * 4))),
        part_state: car.installed.iter().filter(known).map(|p| (p.id as i16, p.state)).collect(),
        setup: std::array::from_fn(|i| f32::from_bits(car.field_u32(car::SETUP + i * 4))),
        setup_backup: std::array::from_fn(|i| f32::from_bits(car.field_u32(car::SETUP_BACKUP + i * 4))),
        purchase_price: car.field_u32(car::PURCHASE_PRICE),
        asking_price: (car.field_u8(car::LISTED) != 0).then(|| car.field_u32(car::ASKING_PRICE)),
        offer: (car.field_u8(car::OFFER_PENDING) != 0).then(|| car.field_u32(car::OFFER)),
        saved: None,
    };
    // the loader's sort of the installed list, whatever order the file had it in
    sort_installed(tables, &mut owned.parts, |id| i32::from(*id));
    // PORT-DEVIATION D40 (RE/notes/PORT-DEVIATIONS.md): a car whose stock list `+0x75C` is empty is
    // given its stock parts (`OwnedCar::adopt_implicit_stock`, which leaves a car with a stock list
    // alone). 0x4EE6A0 loads both lists as written, but the original never writes such a car: its
    // only writers of `+0x75C` are the constructors (0x4EE404 / 0x4EE63C), 0x4EE9A0 (the record's
    // stock, run unconditionally by `FECar::init` 0x4EEBA0 at 0x4EED28) and this loader (0x4EE7F2);
    // nothing erases from it. So an empty list for a record with stock parts is a `.sav` the port
    // wrote before 2026-09-25 (only the bought parts installed), or such a file re-saved by the
    // original (the server profile's `'50 356`, removed 0 / installed 1). Kept as written, that car
    // races with no stock parts in `car+0x768` (0x4EEDA0 `.PARTINDEX` → 0x49C4C0), so the part-damage
    // getters 0x493980 / 0x493BC0 / 0x493A10 read 0 however damaged it is: no tyre-grip loss, no
    // suspension pull (REG-PHYS). *(PA-STOCK had dropped the rebuild here, 53c25b82.)*
    // (the stock list of the image's own record, 0x4EE9A0 reading `FECar+0x3C0`)
    match record {
        Some(r) => owned.adopt_implicit_stock_from(tables, &r.stock_parts),
        None => owned.adopt_implicit_stock(tables),
    }
    owned.damage_pct = crate::career::car_damage_pct(tables, &owned);
    owned
}

// ---------------------------------------------------------------------------------------------
// Tournament / Missions images
// ---------------------------------------------------------------------------------------------

/// Event-record offsets inside an `nfs5.trn` tournament (`career.md` §2, CONFIRMED).
mod trn {
    /// the record's eligible-car list, words (0x504A70 reads it from the table 0x5029F0 loaded), and its count word
    pub use nfs_formats::career::{TRN_ELIGIBLE as ELIGIBLE, TRN_ELIGIBLE_COUNT as ELIGIBLE_COUNT, TRN_ELIGIBLE_MAX as ELIGIBLE_MAX};
    pub const EVENTS: usize = 0x3A0;
    pub const EVENT: usize = 0xA4;
    pub const DONE: usize = 0x30;
    pub const POINTS: usize = 0x32;
    pub const TIMES: usize = 0x44;
    pub const BONUS: usize = 0x64;
    pub const PRIZE: usize = 0x84;
    pub const COMPLETED: usize = 0xD3C;

    /// Copy the fields the career writes ([`super::tournament_table`]) of one record from `src`
    /// into `dst`: the completion count and, for each of the fifteen event slots between
    /// [`EVENTS`] and [`COMPLETED`], the done byte, points, times, bonus and prize.
    pub fn copy_runtime(dst: &mut [u8], src: &[u8]) {
        dst[COMPLETED..COMPLETED + 2].copy_from_slice(&src[COMPLETED..COMPLETED + 2]);
        let mut ev = EVENTS;
        while ev + EVENT <= COMPLETED {
            for (at, len) in [(DONE, 1), (POINTS, 16), (TIMES, 32), (BONUS, 32), (PRIZE, 32)] {
                dst[ev + at..ev + at + len].copy_from_slice(&src[ev + at..ev + at + len]);
            }
            ev += EVENT;
        }
    }
}

fn put_u32(buf: &mut [u8], at: usize, v: u32) {
    buf[at..at + 4].copy_from_slice(&v.to_le_bytes());
}
fn put_i16(buf: &mut [u8], at: usize, v: i16) {
    buf[at..at + 2].copy_from_slice(&v.to_le_bytes());
}
/// A little-endian `u32` at `at`, 0 past the end of `buf` (a short table reads as zeros).
fn get_u32(buf: &[u8], at: usize) -> u32 {
    bytes::get_u32(buf, at).unwrap_or(0)
}
/// A little-endian `i16` at `at`, 0 past the end of `buf`.
fn get_i16(buf: &[u8], at: usize) -> i16 {
    bytes::get_i16(buf, at).unwrap_or(0)
}

/// The `nfs5.trn` image with the port's tournament state patched into the runtime fields.
fn tournament_table(tables: &CareerTables, c: &Career) -> Vec<u8> {
    let mut t = tables.raw.trn.clone();
    for (i, tour) in tables.tournaments.iter().enumerate() {
        let base = i * TOURNAMENT_RECORD_SIZE;
        if base + TOURNAMENT_RECORD_SIZE > t.len() {
            break;
        }
        let Some(st) = c.tournaments.get(&tour.id) else { continue };
        put_i16(&mut t, base + trn::COMPLETED, st.completions.min(i16::MAX as u32) as i16);
        for (e, r) in st.done_events().into_iter().zip(&st.events) {
            let ev = base + trn::EVENTS + e * trn::EVENT;
            if ev + trn::EVENT > t.len() {
                break;
            }
            t[ev + trn::DONE] = 1;
            for d in 0..8 {
                put_i16(&mut t, ev + trn::POINTS + d * 2, r.points[d] as i16);
                put_u32(&mut t, ev + trn::TIMES + d * 4, r.times[d] as u32);
                // The original keeps bonus and prize apart; the port tracks their sum per driver
                // and both halves only for the player, so the player's row is exact and the
                // opponents' whole earnings are recorded as prize money.
                let (bonus, prize) = if d == 0 { (r.bonus, r.prize) } else { (0, r.earned[d]) };
                put_u32(&mut t, ev + trn::BONUS + d * 4, bonus);
                put_u32(&mut t, ev + trn::PRIZE + d * 4, prize);
            }
        }
    }
    t
}

fn tournaments_from_table(tables: &CareerTables, table: &[u8]) -> std::collections::BTreeMap<i16, TournamentState> {
    let mut out = std::collections::BTreeMap::new();
    for (i, tour) in tables.tournaments.iter().enumerate() {
        let base = i * TOURNAMENT_RECORD_SIZE;
        if base + TOURNAMENT_RECORD_SIZE > table.len() {
            break;
        }
        let completions = get_i16(table, base + trn::COMPLETED).max(0) as u32;
        let completed = completions != 0;
        let mut events = Vec::new();
        for e in 0..tour.events.len() {
            let ev = base + trn::EVENTS + e * trn::EVENT;
            if ev + trn::EVENT > table.len() {
                break;
            }
            // every record whose done byte is set, wherever it is: the events are raced in any
            // order (0x504F00), so an undone one may sit before a done one
            if table[ev + trn::DONE] == 0 {
                continue;
            }
            let mut r = EventResult { position: 1, prize: get_u32(table, ev + trn::PRIZE), bonus: get_u32(table, ev + trn::BONUS), points: [0; 8], earned: [0; 8], times: [0; 8], event: Some(e as u8) };
            for d in 0..8 {
                r.points[d] = get_i16(table, ev + trn::POINTS + d * 2).clamp(0, 9) as u8;
                r.times[d] = get_u32(table, ev + trn::TIMES + d * 4) as i32;
                r.earned[d] = get_u32(table, ev + trn::PRIZE + d * 4) + get_u32(table, ev + trn::BONUS + d * 4);
            }
            // Position is not stored; it is `9 − points` for the player (0x503960).
            r.position = (9u8).saturating_sub(r.points[0]).max(1);
            events.push(r);
        }
        if completed || !events.is_empty() {
            out.insert(tour.id, TournamentState { entered: !events.is_empty(), events, completed, completions });
        }
    }
    out
}

/// Each saved tournament record's eligible-car list by tournament id (`word [rec]`): the list
/// `+0x30`, `+0xDA` words long, which 0x504A70 walks from the table 0x5029F0 loaded. The count is
/// held to the 85 words before `+0xDA` (a larger one would walk into the record's own fields).
fn eligible_from_table(table: &[u8]) -> std::collections::BTreeMap<i16, Vec<i16>> {
    use trn::{ELIGIBLE, ELIGIBLE_COUNT, ELIGIBLE_MAX};
    let mut out = std::collections::BTreeMap::new();
    for r in table.chunks_exact(TOURNAMENT_RECORD_SIZE) {
        let n = get_i16(r, ELIGIBLE_COUNT).clamp(0, ELIGIBLE_MAX as i16) as usize;
        // the first record of an id is the one 0x504A8E's scan stops at
        out.entry(get_i16(r, 0)).or_insert_with(|| (0..n).map(|i| get_i16(r, ELIGIBLE + 2 * i)).collect());
    }
    out
}

/// `fac+0xC`, the record's promotion text id; −1 once its prize was taken (0x51AF80).
const FAC_PROMOTION: usize = 0x0C;
/// `fac+0xE8`, the result of the record's last attempt (0x51AF45).
const FAC_RESULT: usize = 0xE8;
/// `fac+0xEA / +0xEC / +0xEE`, the last attempt's time, average damage and smackables (0x51AF2B).
const FAC_STATS: usize = 0xEA;

/// The `nfs5.fac` image with the per-mission result marker at `fac+0xE8` and the taken-promotion
/// mark `fac+0xC = −1` (0x51AF80, [`Career::prize_taken`]) patched in.
fn mission_table(tables: &CareerTables, c: &Career) -> Vec<u8> {
    let mut f = tables.raw.fac.clone();
    for (i, r) in c.missions.iter().enumerate() {
        let at = i * MISSION_RECORD_SIZE + FAC_RESULT;
        if at + 2 <= f.len() {
            put_i16(&mut f, at, *r);
        }
    }
    for (i, st) in c.mission_stats.iter().enumerate() {
        for (k, v) in st.iter().enumerate() {
            let at = i * MISSION_RECORD_SIZE + FAC_STATS + 2 * k;
            if at + 2 <= f.len() {
                put_i16(&mut f, at, *v);
            }
        }
    }
    for (i, _) in c.prize_taken.iter().enumerate().filter(|(_, t)| **t) {
        let at = i * MISSION_RECORD_SIZE + FAC_PROMOTION;
        if at + 4 <= f.len() {
            put_u32(&mut f, at, u32::MAX);
        }
    }
    f
}

// ---------------------------------------------------------------------------------------------
// Career <-> .sav
// ---------------------------------------------------------------------------------------------

/// The money clamp of 0x5012E0.
pub const MONEY_LIMIT: i64 = 999_999_999;

/// What the port knows about a knockout series in progress, for the `Knockout` module (§4.6 /
/// `modes.md` §5.2). `None` writes the module with the series switched off.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct KnockoutProgress {
    pub active: bool,
    pub race_index: u32,
    pub opponents: u32,
    /// index 0 is the player
    pub alive: Vec<bool>,
    /// 1-based grid places for the next race, index 0 the player
    pub start_pos: Vec<u32>,
    /// the personality ids drawn for opponents 1..n
    pub personalities: Vec<i16>,
    /// `+0x60`, where each car finished the last race — what a loaded block held; empty writes the
    /// −1s of a series that has run no race
    pub last_pos: Vec<i32>,
}

impl KnockoutProgress {
    /// The block as `Knockout`'s loader 0x4DDD60 leaves it: a `rep movsd` of 0x21 dwords into
    /// `[0x690410]`, nothing checked — every one of the sixteen `alive` bytes, the eight
    /// personality dwords and both nine-dword position rows, whatever the counts say.
    pub fn from_state(k: &KnockoutState) -> Self {
        Self {
            active: k.active,
            race_index: k.race_index as u32,
            opponents: k.opponents as u32,
            alive: k.alive.iter().map(|a| *a != 0).collect(),
            start_pos: k.start_pos.iter().map(|p| *p as u32).collect(),
            personalities: k.personalities.iter().map(|p| *p as i16).collect(),
            last_pos: k.last_pos.to_vec(),
        }
    }

    /// The block back, as the module writes it (the inverse of [`Self::from_state`]).
    pub fn to_state(&self) -> KnockoutState {
        let mut k = KnockoutState { active: self.active, race_index: self.race_index as i32, opponents: self.opponents as i32, ..Default::default() };
        for (i, a) in self.alive.iter().take(16).enumerate() {
            k.alive[i] = u8::from(*a);
        }
        for (i, p) in self.personalities.iter().take(8).enumerate() {
            k.personalities[i] = *p as i32;
        }
        k.start_pos = [-1; 9];
        for (i, p) in self.start_pos.iter().take(9).enumerate() {
            k.start_pos[i] = *p as i32;
        }
        k.last_pos = [-1; 9];
        for (i, p) in self.last_pos.iter().take(9).enumerate() {
            k.last_pos[i] = *p;
        }
        k
    }
}

/// One of `OpponentCar.Car`'s seven embedded FE cars (`FEOpponentCarAccessor + 0x24 + i·0x760`,
/// `modes.md` §1.1a): the record 0x4F4FA0 drew and the six values it handed `FECar::init`
/// 0x4EEBA0 — one paint set `k` for the exterior and both stripes, an interior row, a package and
/// a decal. The accessor's Save 0x4F56C0 writes its selection (0x4BC460) and then each car through
/// 0x4EE8D0; its Load 0x4F56F0 reads them back through 0x4EE6A0, and nothing redraws them until
/// the next 0x4F4FA0 (its refresh slot 0x4BC4F0 → 0x4F57A0 only answers row text) — so a knockout
/// series loaded half-way races the cars it was started with.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct OpponentCarSave {
    pub car_id: u16,
    pub paint_set: usize,
    pub interior: usize,
    pub package: u32,
    pub decal: i32,
}

/// The FE car image of one [`OpponentCarSave`]: the `nfs5.car` record at `+4` and the six
/// appearance dwords as 0x4F500C…0x4F51B6 fill them — each colour `0xFFFF0000` unless the record
/// has paint sets (`rec+0x3E6`) / interiors (`rec+0x528`), then `rec+0x3EC` / `+0x3F0` / `+0x3F4
/// + 16k` and `rec+0x530 + 16i`.
///
/// *(Corrected 2026-09-27.)* This module said the seven were "built by the plain constructor
/// 0x4EE5C0, not `FECar::init`'s instance search" — wrong, read against 0x4F4FA0 itself
/// (`f4fa0.txt`/`f4fa0_b.txt`/`f4fa0_c.txt`, `$S/save3/`): both of its draw branches end in `call
/// 0x4eeba0` (0x4F51B6 and 0x4F548C) on the same `ebp+0x24 + i·0x760` stride the seven cars sit
/// at, i.e. every drawn car goes through `FECar::init` proper, not the bare sub-object
/// constructor. So the rest of what `FECar::init` does applies to them too:
/// * the instance dword `+0x00` — settled module-wide (`car`'s own doc above): nothing reads it
///   back anywhere, so it is left at the buffer's zero, same as every other saved car;
/// * `+0x6A0` (`car::OWNED`) — 0x4EEC7F sets it to **1** unconditionally, and nothing in 0x4F4FA0
///   (unlike the used-car generator's explicit `+0x6A0 = 0`, `career_to_sav`'s `car_image`) ever
///   clears it back, so a drawn opponent car's image carries `OWNED = 1`;
/// * `+0x758`/`+0x75C` — 0x4EEA77 calls `fit_stock` 0x4EE9A0 unconditionally at the end of
///   `FECar::init`, the same call `OwnedCar::construct` makes, so a drawn opponent car carries the
///   record's stock parts, sorted, exactly as a garage or market car would.
pub fn opponent_car_image(tables: &CareerTables, o: &OpponentCarSave) -> SavedCar {
    let mut image = vec![0u8; FE_CAR_IMAGE];
    if let Some(i) = tables.catalog.iter().position(|e| e.id == o.car_id)
        && let Some(rec) = tables.raw.car.get(i * CAR_RECORD_SIZE..(i + 1) * CAR_RECORD_SIZE)
    {
        image[car::RECORD..car::RECORD + CAR_RECORD_SIZE].copy_from_slice(rec);
    }
    let rec = |o: usize| bytes::get_u32_be(&image, car::RECORD + o).unwrap_or(0);
    let count = |o: usize| bytes::get_i16(&image, car::RECORD + o).unwrap_or(0);
    let none = 0xFFFF_0000u32;
    let (mut ext, mut s1, mut s2, mut int) = (none, none, none, none);
    if count(0x3E6) > 0 {
        let k = 16 * o.paint_set;
        (ext, s1, s2) = (rec(0x3EC + k), rec(0x3F0 + k), rec(0x3F4 + k));
    }
    if count(0x528) > 0 {
        int = rec(0x530 + 16 * o.interior);
    }
    let mut c = SavedCar::new(image);
    c.set_field_u32(car::EXT_COLOUR, ext);
    c.set_field_u32(car::INT_COLOUR, int);
    c.set_field_u32(car::S1_COLOUR, s1);
    c.set_field_u32(car::S2_COLOUR, s2);
    c.set_field_u32(car::PACKAGE_NUM, o.package);
    c.set_field_u32(car::DECAL_NUM, o.decal as u32);
    c.set_field_u8(car::OWNED, 1);
    // 0x4EED2D…0x4EED8D (the end of `FECar::init`): the neutral set-up — 50, 50, 50, 0, 0, 0, 1, 30, 30, zeros —
    // at `+0x6D0`, copied to the backup at `+0x714`; the original's own `OpponentCar.Car` images carry it
    // (`REFERENCE-2026-10-31-PA-SAVNET2.md`)
    for (i, v) in crate::career::CAR_SETUP_DEFAULT.iter().enumerate() {
        c.set_field_u32(car::SETUP + i * 4, v.to_bits());
        c.set_field_u32(car::SETUP_BACKUP + i * 4, v.to_bits());
    }
    // fit_stock only depends on `car_id`; an id absent from the catalogue leaves every list empty
    // (`OwnedCar::fit_stock`'s own early return), matching a blank `image` above.
    let stocked = OwnedCar::construct(tables, o.car_id, 0, 0);
    c.removed = stocked.stock.iter().map(|(id, state)| SavedPart { id: *id as i32, state: *state }).collect();
    c.installed = stocked
        .parts
        .iter()
        .map(|id| {
            let state = stocked.part_state.iter().find(|(pid, _)| pid == id).map(|(_, s)| *s).unwrap_or(0.0);
            SavedPart { id: *id as i32, state }
        })
        .collect();
    c
}

/// [`opponent_car_image`] read back: the record id, the paint set and interior rows whose colours
/// the image holds (row 0 when none matches), the package and the decal.
pub fn opponent_car_of(car: &SavedCar) -> OpponentCarSave {
    let rec = car.image.get(car::RECORD..car::RECORD + CAR_RECORD_SIZE).unwrap_or(&[]);
    let row = |base: usize, count_at: usize, v: u32| -> usize {
        let n = bytes::get_i16(rec, count_at).map_or(0, |c| c.max(0) as usize).min(40);
        (0..n).position(|i| bytes::get_u32_be(rec, base + 16 * i) == Some(v)).unwrap_or(0)
    };
    OpponentCarSave {
        car_id: car.car_id(),
        paint_set: row(0x3EC, 0x3E6, car.field_u32(car::EXT_COLOUR)),
        interior: row(0x530, 0x528, car.field_u32(car::INT_COLOUR)),
        package: car.field_u32(car::PACKAGE_NUM),
        decal: car.field_u32(car::DECAL_NUM) as i32,
    }
}

/// Build the original's save game from the port's career state.
pub fn career_to_sav(c: &Career, tables: &CareerTables, profile: &Profile) -> SaveFile {
    career_to_sav_with(c, tables, profile, &SaveSide::default())
}

/// What a `.sav` carries beside the career: the modules and accessors that belong to the front
/// end rather than to `PlayerInfo` / `Tournament` / `Missions`.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct SaveSide {
    /// `Knockout`, the 0x84-byte block `[0x690410]` (§4.6). `None` writes it switched off.
    pub knockout: Option<KnockoutProgress>,
    /// `Personalities`, the vector `[0x6907D8]` (§4.5). It is the result of the **last**
    /// `0x4E3160` draw — the draw clears it (0x4E3176) and pushes the ids it picks (0x4E32B5) —
    /// and nothing but the draw's two callers (0x4DE011 knockout, 0x4EBC63 quick race) and this
    /// module read it. `None` writes the running knockout series' ids, as the port did before.
    pub personalities: Option<Vec<u16>>,
    /// `CDPlayer`, the selected music tracks `[0x65B62C]` (§4.8). `None` = the file carries no
    /// `CDPlayer` module: 0x4BE170 never runs and the start-up list (0x4BE3D0) stays. An empty
    /// list is a list: the race then plays no music (0x4AE61C).
    pub playlist: Option<Vec<u32>>,
    /// The front-end settings, for the accessor block.
    pub settings: SavedSettings,
    /// `Tournament`'s four front-end dwords (§4.3).
    pub tournament: TournamentFe,
    /// `OpponentCar.Car` (`FEOpponentCarAccessor`, §6.1): its selection and its seven cars
    /// (`opponent_car_image` / `opponent_car_of`). `None` leaves the accessor out of the block.
    pub opponent_cars: Option<(u32, Vec<SavedCar>)>,
    /// `OwnedCars.Car`'s selection (`FEOwnedCarAccessor`, §6.1): its Save 0x4F5B30 writes the
    /// count (`(end − begin) / 4` of the vector `[this+0x2C]()`) and then the index `vtbl[+0x28]()`;
    /// its Load 0x4F5B70 hands the count to `setCount` (slot 24, 0x4BC310) and the index to
    /// 0x4F0A30 → `SetSelection` 0x4BC240, clamped into the garage. (history: `game-history.md` §18.3)
    pub owned_car_selection: u32,
    /// `UserList.NameInput`'s text as the profile was loaded (`FEStringAccessor`, a plain C string,
    /// §6.1) and saved again: the accessor is the profile chooser's name box and nothing writes the
    /// profile's own name into it on a save. The original's fresh profiles (`XXDefXX`, a created
    /// `0TEST`) carry `""` however the name was typed (the server's files); a profile
    /// whose file carried a name keeps it.
    pub name_input: String,
    /// The profile as `LoadInfo` read it and what a save would have written right after
    /// ([`remember_loaded`]): a save then writes back, byte for byte, every part of the file the
    /// session has not changed (`savegame.md` §4.7b). `None` for a career the port started itself.
    pub loaded: Option<std::sync::Arc<LoadedProfile>>,
}

/// A loaded `.sav` and the port's own rendering of it at load time.
///
/// The original's `LoadInfo` 0x4DE9B0 hands every module to a loader that puts the bytes back into
/// its globals (`PlayerInfo` 0x501610, `Tournament` 0x5029F0's whole-table copy, the accessors'
/// Loads 0x4B7FD0, …) and `SaveInfo` 0x4DEDA0 writes those globals out again, so a profile loaded
/// and saved with nothing done in between comes out as it went in. The port models only part of
/// that state (its accessor block is a subset, the tournament table is rebuilt from `nfs5.trn` and
/// the career's results), so it keeps the file and writes, piece by piece — a module, a tournament
/// record, a header field, an accessor — the loaded bytes wherever its own rendering of the piece
/// is still what it was at load time, and its own rendering where the session changed it.
#[derive(Debug, Clone, PartialEq)]
pub struct LoadedProfile {
    pub file: SaveFile,
    pub baseline: SaveFile,
}

/// Remember `file` as the profile just loaded into `career` / `side` (see [`LoadedProfile`]): the
/// baseline is what [`career_to_sav_with`] writes for that state.
pub fn remember_loaded(side: &mut SaveSide, file: SaveFile, career: &Career, tables: &CareerTables, profile: &Profile) {
    side.loaded = None;
    let baseline = career_to_sav_with(career, tables, profile, side);
    side.loaded = Some(std::sync::Arc::new(LoadedProfile { file, baseline }));
}

/// The patch of [`LoadedProfile`]: `out` keeps a piece only where it differs from the baseline.
fn keep_unchanged(out: &mut SaveFile, l: &LoadedProfile) {
    let (f, b) = (&l.file, &l.baseline);
    fn pick<T: Clone + PartialEq>(o: &mut T, b: &T, f: &T) {
        if o == b {
            *o = f.clone();
        }
    }
    pick(&mut out.missions, &b.missions, &f.missions);
    pick(&mut out.parts_market, &b.parts_market, &f.parts_market);
    pick(&mut out.personalities, &b.personalities, &f.personalities);
    pick(&mut out.knockout, &b.knockout, &f.knockout);
    pick(&mut out.cd_player, &b.cd_player, &f.cd_player);
    pick(&mut out.track_records, &b.track_records, &f.track_records);
    // a module the file lacks (a port seed of before the market) stays out while nothing fills it
    pick(&mut out.used_cars, &b.used_cars, &f.used_cars);
    if let (Some(o), Some(b), Some(f)) = (out.tournament.as_mut(), b.tournament.as_ref(), f.tournament.as_ref()) {
        pick(&mut o.year, &b.year, &f.year);
        pick(&mut o.remaining_tracks, &b.remaining_tracks, &f.remaining_tracks);
        pick(&mut o.selected, &b.selected, &f.selected);
        pick(&mut o.era_type, &b.era_type, &f.era_type);
        pick(&mut o.current_event, &b.current_event, &f.current_event);
        pick(&mut o.current_tournament, &b.current_tournament, &f.current_tournament);
        pick(&mut o.club_mode, &b.club_mode, &f.club_mode);
        // record by record: 0x5029F0 copies the table back whole, a mod's edited records with it
        if o.table.len() == b.table.len() && o.table.len() == f.table.len() {
            for ((oc, bc), fc) in o.table.chunks_mut(TOURNAMENT_RECORD_SIZE).zip(b.table.chunks(TOURNAMENT_RECORD_SIZE)).zip(f.table.chunks(TOURNAMENT_RECORD_SIZE)) {
                if oc == bc {
                    oc.copy_from_slice(fc);
                } else {
                    // a record the career changed: the original's table is the loaded one with its
                    // runtime fields moved on, so the record's own fields (a mod's eligible list,
                    // opponents, prize car) stay as loaded and only the results are the port's
                    let mut rec = fc.to_vec();
                    trn::copy_runtime(&mut rec, oc);
                    oc.copy_from_slice(&rec);
                }
            }
        } else {
            pick(&mut o.table, &b.table, &f.table);
        }
    }
    if let (Some(o), Some(b), Some(f)) = (out.player.as_mut(), b.player.as_ref(), f.player.as_ref()) {
        // the cars carry their own loaded images (`car_image`); the rest field by field
        pick(&mut o.money, &b.money, &f.money);
        pick(&mut o.picture, &b.picture, &f.picture);
        // not `player_name`: `LoadInfo` overwrites `[0x691DC8]` with the loaded stem's name after the
        // modules (0x4DEC70 → 0x501280), so the next save writes the profile's name whatever the file held
        // `[0x691DE8]`, set once at the profile's creation (0x5012B0 at 0x4DE68D) and loaded back
        pick(&mut o.driver_name, &b.driver_name, &f.driver_name);
        pick(&mut o.seen_evolution_intro, &b.seen_evolution_intro, &f.seen_evolution_intro);
        pick(&mut o.seen_factory_welcome, &b.seen_factory_welcome, &f.seen_factory_welcome);
        pick(&mut o.seen_first_mission, &b.seen_first_mission, &f.seen_first_mission);
        pick(&mut o.colours, &b.colours, &f.colours);
    }
    if let (Some(o), Some(b), Some(f)) = (out.used_cars.as_mut(), b.used_cars.as_ref(), f.used_cars.as_ref()) {
        pick(&mut o.year, &b.year, &f.year);
    }
    // the accessor block in the file's order: each entry the port writes as it did at load time
    // keeps the file's payload, a changed one takes the port's, one the port does not write stays
    // as loaded, and one only the port writes goes at the end
    if let (Some(o), Some(f)) = (out.accessors.as_mut(), f.accessors.as_ref()) {
        let b = b.accessors.as_ref();
        let mut entries: Vec<(String, AccessorValue)> = Vec::with_capacity(f.entries.len() + o.entries.len());
        for (name, fv) in &f.entries {
            let v = match o.entries.iter().find(|(n, _)| n == name) {
                Some((_, ov)) if b.and_then(|b| b.entries.iter().find(|(n, _)| n == name)).is_none_or(|(_, bv)| bv != ov) => ov.clone(),
                _ => fv.clone(),
            };
            entries.push((name.clone(), v));
        }
        for (name, ov) in &o.entries {
            if !f.entries.iter().any(|(n, _)| n == name) {
                entries.push((name.clone(), ov.clone()));
            }
        }
        o.entries = entries;
    }
}

/// The four dwords of the `Tournament` module (§4.3) that belong to the front end, not to the
/// `nfs5.trn` table:
///
/// * `[0x691E6C]`, the **selected tournament** — a record index into the table: 0x503310 reads the
///   id at `table + index·0xD40`; the list setters 0x504D00 (0x504DCC) and 0x5055C0 (0x5055EB) and
///   the race end 0x503AD0 (0x503CA8 / 0x503CCB) write it;
/// * `[0x691E7C]`, the **next event** — an event index inside that record: what
///   `Tournament.RemainingTracks`' setter 0x504F00 picks, its getter 0x503330; 0x504D00 puts it on
///   the first undone event and 0x503A50 back to 0;
/// * `[0x5DB768]` / `[0x5DB76C]`, the **running event and tournament** — 0x503940, called once, at
///   0x4D5B4A on the tournament launch after the fee, copies the two above; 0x503A50 (the race end,
///   0x4EDF1A / 0x4EE076) sets both to −1; 0x503960 files the result through them.
///
/// The loader 0x5029F0 stores all four back verbatim.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct TournamentFe {
    pub selected: u32,
    pub next_event: u32,
    pub current_event: i32,
    pub current_tournament: i32,
}

impl Default for TournamentFe {
    /// what 0x503A50 leaves, with the first record selected
    fn default() -> Self {
        Self { selected: 0, next_event: 0, current_event: -1, current_tournament: -1 }
    }
}

/// The front-end settings the port keeps, for the accessor block (`savegame.md` §6).
#[derive(Debug, Clone, PartialEq)]
pub struct SavedSettings {
    /// `Audio.MusicLevel` / `SfxLevel` / `EngineLevel` / `SpeechLevel` / `AmbientLevel`, 0..127
    pub music: u8,
    pub sfx: u8,
    pub engine: u8,
    pub speech: u8,
    pub ambient: u8,
    /// `Audio.Quality`
    pub audio_quality: u8,
    /// `Graphics.ViewDistance` as the original's index into {0.5, 0.67, 0.83, 1.0}
    pub view_distance: u8,
    /// `Track1.Laps` / `Game.NumOpponents` / `Track1.Traffic`
    pub laps: u32,
    pub opponents: u32,
    pub traffic: u32,
    /// `Game.NumKOOpponents` — a **separate** accessor from `Game.NumOpponents`, registered at
    /// 0x4E556C with the same default of 4 but a minimum of 1 (`RE/notes/layouts.md`)
    pub ko_opponents: u32,
    /// the sixteen `FEControllerDeadZoneAccessor`s for **pad 0**, `[min, max]` per axis in the
    /// order they are registered at 0x51E4C0 — `XAxis`, `YAxis`, `ZAxis`, `XRot`, `YRot`, `ZRot`,
    /// `SliderA`, `SliderB` (`RE/notes/controls.md` §4.17)
    pub deadzone: [[u32; 2]; 8],
    /// The `Controller.*` bindings the port has, `(accessor, six fields)` — each an
    /// `FEControllerInputAccessor` (0x51D060: `u32[6]` from `this+0x14`, no selection). The
    /// original keeps the player's rebound controls here, in the profile (`savegame.md` §6.2).
    /// One slot per row: the factory 0x51E030 builds **nineteen** (0x51E04E…0x51E36D), every one
    /// in the accessor map and so every one saved by 0x4B80E0. *(Twelve slots until 2026-09-26,
    /// which left out the eight rows the port bound later — Lights, Pause, the turn signals,
    /// Hazards and the three looks.)*
    pub controls: [Option<(&'static str, [u32; 6])>; CONTROL_ROWS],
    /// Every other option accessor the port keeps, `(name, index)`: the dword each one's generic
    /// Save 0x4BC460 writes is `[this+0x18]`, the **list index** — for an `FEIntAccessor` the value
    /// less its minimum (0x4BA342 hands `SetSelection` `default − min`, the getter 0x4BA370 adds
    /// `[this+0x24]` = min back). A name the fixed fields above already carry is not written twice.
    pub options: Vec<(String, u32)>,
    /// `Comms.IPList` (`FECharVectAccessor`, ctor 0x50B8BE with `+0x34 = 0`, so Save 0x4B8D70 writes
    /// `u32 n`, `n` strings, `u32 selection`, `savegame.md` §6.1): the addresses the peer-to-peer
    /// screen has collected, newest first (0x4B8B70 inserts at 0), and the selected row. `None`
    /// leaves the accessor out of the block.
    pub ip_list: Option<(Vec<String>, u32)>,
}

/// `Track1.Laps` is a list accessor over the rows "1".."8" (`FEStrings` 420…427, 0x4F9A76) and
/// the launch adds one to its index (0x4FC1BC), so the dword is `laps − 1`.
pub fn laps_to_index(laps: u32) -> u32 {
    laps.saturating_sub(1)
}
pub fn laps_from_index(i: u32) -> u32 {
    i + 1
}
/// `Game.NumKOOpponents` is `0x4BA310("Game.NumKOOpponents", 0, 4, 1, 7, …)` (0x4E556A…): minimum
/// **1**, so the dword is `count − 1`; `Game.NumOpponents` (0x4E5537…) has minimum 0 and stores the
/// count itself.
pub const KO_OPPONENTS_MIN: u32 = 1;

/// `SetSelection` 0x4BC240, which every dword accessor's Load 0x4BC480 ends in: the index is cut to
/// `count - 1` when above it (`jl` at 0x4BC269) and then to 0 when negative (`jge` at 0x4BC275) —
/// both signed compares.
pub fn clamp_index(d: u32, count: u32) -> u32 {
    let (v, last) = (d as i32, count.max(1) as i32 - 1);
    v.min(last).max(0) as u32
}

/// The `FEControllerInputAccessor`s the factory 0x51E030 registers (`controls.md` §4.170).
pub const CONTROL_ROWS: usize = 19;

/// The eight axes in the order 0x51E4C0 registers their two accessors, which is `DIJOYSTATE`'s own
/// field order and therefore the order of the axis bitmask's bits.
pub const DEADZONE_AXES: [&str; 8] = ["XAxis", "YAxis", "ZAxis", "XRot", "YRot", "ZRot", "SliderA", "SliderB"];

impl Default for SavedSettings {
    fn default() -> Self {
        // `Game.NumOpponents` and `Game.NumKOOpponents` are both registered with a default of
        // **4** (0x4E5539, 0x4E556C), and every dead-zone accessor with 0 for a `.Min` and 0x80
        // for a `.Max` (0x51E546, 0x51E550) — which `SetSelection` 0x4BC240 clamps to the range's
        // last index, 127 (the range 0…0x80 holds 0x80 rows, 0x51BE3D; the server's fresh profiles
        // carry 127 in the selection and in all sixteen values)
        Self {
            music: 127,
            sfx: 127,
            engine: 127,
            speech: 127,
            ambient: 127,
            // `Audio.Quality` starts at 0x44E580's probe (0x4E4BD3 → slot 11): 0 for a clock of
            // 450 MHz or more with 64 MB of RAM or more, i.e. every machine the port runs on
            // (the server's fresh `XXDefXX` / `0TEST` carry 0)
            audio_quality: 0,
            view_distance: 3,
            laps: 2,
            opponents: 4,
            traffic: 0,
            ko_opponents: 4,
            deadzone: [[0, 127]; 8],
            controls: [None; CONTROL_ROWS],
            options: Vec::new(),
            ip_list: None,
        }
    }
}

/// The `Controller.*` bindings a save carries, by accessor name.
pub fn saved_controls(s: &SaveFile) -> Vec<(String, [u32; 6])> {
    s.accessors
        .as_ref()
        .map(|a| {
            a.entries
                .iter()
                .filter_map(|(n, v)| match v {
                    AccessorValue::ControllerInput(f) if n.starts_with("Controller.") => Some((n.clone(), *f)),
                    _ => None,
                })
                .collect()
        })
        .unwrap_or_default()
}

pub fn career_to_sav_with(c: &Career, tables: &CareerTables, profile: &Profile, side: &SaveSide) -> SaveFile {
    let (knockout, settings) = (side.knockout.as_ref(), &side.settings);
    let player = PlayerInfo {
        cars: c.garage.iter().map(|car| car_image(tables, car, true)).collect(),
        money: c.money.clamp(-MONEY_LIMIT, MONEY_LIMIT) as i32,
        picture: profile.picture as u32,
        player_name: profile.name.clone(),
        driver_name: profile.name.clone(),
        // The original clears all three on a new career (0x5013F9…); the port gates the first
        // (`careerfirst`, `Career::seen_evolution_intro`) and carries the other two and the eight
        // custom colours as loaded — *until 2026-09-26 written as zeros and dropped on load*
        seen_evolution_intro: u8::from(c.seen_evolution_intro),
        seen_factory_welcome: u8::from(c.seen_factory_welcome),
        seen_first_mission: u8::from(c.seen_first_mission),
        colours: c.custom_colours,
    };
    let tournament = TournamentModule {
        year: c.year as u32,
        // the front end's four (`TournamentFe`) — *until 2026-09-26 written as 0 / 0 / −1 / −1*
        remaining_tracks: side.tournament.next_event,
        selected: side.tournament.selected,
        era_type: c.era.string_id(),
        current_event: side.tournament.current_event,
        current_tournament: side.tournament.current_tournament,
        club_mode: u32::from(c.evolution_complete),
        table: tournament_table(tables, c),
    };
    // The accessors the port has real values for, each in the shape its class implies (§6.1/§6.2a).
    let mut entries = vec![
        // the chronicle range's index (0x508A24, `controls.md` §4.121), not the career's year: 0 is what
        // the original's fresh profiles carry; the chronicle screen sets it itself on entry (0x506E98)
        ("Chronicle.Year".into(), AccessorValue::Dword(0)),
        // `Game.GameType` is left out: it holds whatever mode the front end was in when the
        // original saved (0 quick race, 1 quick knockout, 2 knockout, 4 Evolution, 9 factory
        // driver — `controls.md` §SETTYPE*; 0x4D52EA saves after any race), which the career
        // does not know. (history: `game-history.md` §18.4)
        ("OwnedCars.Car".into(), AccessorValue::OwnedCarSel { cars: c.garage.len() as u32, selection: side.owned_car_selection }),
        ("UserList.NameInput".into(), AccessorValue::Text(side.name_input.clone())),
        ("Tournament.Data".into(), AccessorValue::Empty),
        ("Factory.Data".into(), AccessorValue::Empty),
        // the settings screens: every one of these is an `FEIntAccessor` or an
        // `FELocalizedTextAccessor`, so the payload is the plain dword of §6.1
        ("Audio.MusicLevel".into(), AccessorValue::Dword(settings.music as u32)),
        ("Audio.SfxLevel".into(), AccessorValue::Dword(settings.sfx as u32)),
        ("Audio.EngineLevel".into(), AccessorValue::Dword(settings.engine as u32)),
        ("Audio.SpeechLevel".into(), AccessorValue::Dword(settings.speech as u32)),
        ("Audio.AmbientLevel".into(), AccessorValue::Dword(settings.ambient as u32)),
        ("Audio.Quality".into(), AccessorValue::Dword(settings.audio_quality as u32)),
        ("Graphics.ViewDistance".into(), AccessorValue::Dword(settings.view_distance as u32)),
        // each the accessor's index, not the port's count (history: `game-history.md` §18.5)
        ("Track1.Laps".into(), AccessorValue::Dword(laps_to_index(settings.laps))),
        ("Game.NumOpponents".into(), AccessorValue::Dword(settings.opponents)),
        ("Track1.Traffic".into(), AccessorValue::Dword(settings.traffic)),
        ("Game.NumKOOpponents".into(), AccessorValue::Dword(settings.ko_opponents.saturating_sub(KO_OPPONENTS_MIN))),
    ];
    // The sixteen dead-zone accessors. Each holds **one value per pad** — `u32[16]` at
    // `this+0x28`, written with the selection in front (0x51BEC0 / 0x51BEF0, `savegame.md` §6.1) —
    // so this port's edited pad goes in slot 0 and the rest keep the factory's own default, which
    // is what an untouched pad has.
    for (n, axis) in DEADZONE_AXES.iter().enumerate() {
        for (k, suffix) in ["Min", "Max"].iter().enumerate() {
            let mut values = [if k == 0 { 0 } else { 127 }; 16];
            values[0] = settings.deadzone[n][k];
            // the selection is the current pad's value (slot 2 0x51BE70 swaps it in, 0x51BF20 sets it)
            entries.push((format!("{axis}.{suffix}"), AccessorValue::DeadZone { selection: values[0], values }));
        }
    }
    for (name, fields) in settings.controls.iter().flatten() {
        entries.push(((*name).into(), AccessorValue::ControllerInput(*fields)));
    }
    for (name, index) in &settings.options {
        if !entries.iter().any(|(n, _)| n == name) {
            entries.push((name.clone(), AccessorValue::Dword(*index)));
        }
    }
    if let Some((items, selection)) = &settings.ip_list {
        entries.push(("Comms.IPList".into(), AccessorValue::CharVect { items: Some(items.clone()), selection: *selection }));
    }
    if let Some((selection, cars)) = &side.opponent_cars {
        entries.push(("OpponentCar.Car".into(), AccessorValue::OpponentCars { selection: *selection, cars: cars.clone() }));
    }
    // the selected car's setup, which the screen mirrors into the seventeen `FEFloatRangeAccessor`s
    // (`layouts.md` "The car-setup accessors"). Their payload dword is the accessor's **index**
    // `[this+0x18]` (0x4BC460), not the float: the setter 0x4B9C10 turns the float into
    // `(v - min) / step` and 0x4BC240 clamps it. *(Until PA-SAVNET the float's bits rode in the dword;
    // the original loads that as an index and writes the range's count back: a port-written seed came
    // out of the original's launch save as BrakeBias 40 / FDownForce 100 / FTirePressure 20 / ShockRate
    // 80, where the original's own `8DRIVER.sav` holds the stock car's 20 / 50 / 5 / 30, and `0TEST.sav`
    // — setup screen never shown — all zeros.)* APPROXIMATION: the original's accessors hold these
    // only once a screen has put the car's setup into them (0x4F10xx); the port writes the first
    // garage car's on every save, as it always did.
    if let Some(car) = c.garage.first() {
        for (i, (name, v)) in crate::career::CAR_SETUP_NAMES.iter().zip(car.setup.iter()).enumerate() {
            entries.push(((*name).into(), AccessorValue::Dword(crate::career::car_setup_index(i, *v).0 as u32)));
        }
    }
    let accessors = AccessorBlock { entries };
    let mut out = SaveFile {
        missions: Some(mission_table(tables, c)),
        // §4.2: the player's parts inventory `[0x69A0EC]`, each part its whole `nfs5.prt` record by
        // value (0x517A30) — the table's bytes with the spare's own damage at `+0x164`
        parts_market: Some(spare_records(tables, c)),
        tournament: Some(tournament),
        player: Some(player),
        track_records: true,
        // §4.4, 0x4F7A10: the market's year, then every car of `[0x691B88]` whose `+0x6A0` is 0 —
        // always written, as the module is always registered. The year is `[0x691B58]`, which
        // 0x4F7DC7 sets to the chronicle year each time the market is refreshed after a race.
        // Every change of the chronicle year (0x502A08, 0x503BE8 inside 0x4EDF00) comes before
        // the next refresh or read, so outside the unported year cheats the two are equal and the
        // career's year is the dword (`career.md`, "The market year, settled").
        used_cars: Some(UsedCarMarket {
            year: c.year as u32,
            cars: c.market.iter().map(|car| car_image(tables, car, false)).collect(),
        }),
        // §4.6: the raw `[0x690410]` block, and §4.5's list of personality ids in play
        knockout: Some(knockout.map(|k| k.to_state()).unwrap_or_default().write()),
        personalities: Some(side.personalities.clone().unwrap_or_else(|| knockout.map(|k| k.personalities.iter().map(|p| *p as u16).collect()).unwrap_or_default())),
        // §4.8: the selected music tracks
        cd_player: Some(side.playlist.clone().unwrap_or_default()),
        accessors: Some(accessors),
        order: Vec::new(),
    };
    if let Some(l) = &side.loaded {
        keep_unchanged(&mut out, l);
    }
    out
}

/// The inventory as `PartsMarket` writes it (0x517A30): a 0x168-byte record per spare, copied from
/// the table and carrying the spare's damage. A spare whose id is not in the table is left out.
fn spare_records(tables: &CareerTables, c: &Career) -> Vec<Vec<u8>> {
    c.spares
        .iter()
        .filter_map(|s| {
            let i = tables.parts.iter().position(|p| p.id == s.id)?;
            let mut r = tables.raw.prt.get(i * PART_RECORD_SIZE..(i + 1) * PART_RECORD_SIZE)?.to_vec();
            r[0x164..0x168].copy_from_slice(&s.state.to_le_bytes());
            Some(r)
        })
        .collect()
}

/// Read the career back the way `LoadInfo` 0x4DE9B0 hands the modules to their loaders:
/// `PlayerInfo` 0x501610, `UsedCarMarket` 0x4F7750, `Tournament` 0x5029F0, `PartsMarket` 0x517810,
/// `Missions` 0x51A760 and the accessor block 0x4B7FD0. Every field of [`Career`] has its home
/// here (2026-10-01, the last port-only ones were either found — the taken promotion is
/// `fac+0xC` — or removed as no field of the original); `TournamentState::entered` and
/// `OwnedCar::damage_pct` are derived.
pub fn career_from_sav(s: &SaveFile, tables: &CareerTables) -> Career {
    let mut c = Career::default();
    if let Some(p) = &s.player {
        c.money = p.money as i64;
        c.garage = p.cars.iter().map(|car| loaded_car(tables, car, |_| {})).collect();
        // `[0x691DD5]`, `[0x691D94]` and `[0x691DF5]`, the three bytes right after the two names
        // (0x501859, 0x501868, 0x501877), then the eight colours `[0x691D98]` (0x501888)
        c.seen_evolution_intro = p.seen_evolution_intro != 0;
        c.seen_factory_welcome = p.seen_factory_welcome != 0;
        c.seen_first_mission = p.seen_first_mission != 0;
        c.custom_colours = p.colours;
    }
    // 0x4F7750: the market is cleared and rebuilt from the module, each car through the same
    // loader 0x4EE6A0; its price is `+0x68C` whether or not the listed byte is set
    if let Some(m) = &s.used_cars {
        c.market = m
            .cars
            .iter()
            .map(|car| {
                loaded_car(tables, car, |o| {
                    o.asking_price = Some(car.field_u32(car::ASKING_PRICE));
                    o.offer = None;
                })
            })
            .collect();
    }
    if let Some(t) = &s.tournament {
        c.year = t.year as u16;
        c.era = match t.era_type {
            522 => Era::Golden,
            523 => Era::Modern,
            _ => Era::Classic,
        };
        c.evolution_complete = t.club_mode != 0;
        c.tournaments = tournaments_from_table(tables, &t.table);
        c.saved_eligible = eligible_from_table(&t.table);
    }
    // *(Until PA-SRV2 the career's year was overwritten here from `Chronicle.Year`.* That accessor is not
    // the calendar: it is the chronicle screen's own range 1948…cursor and what it saves is the
    // **index** into it — `0` in every fresh profile the original made (`XXDefXX`, `0TEST`), `48` in
    // an `8DRIVER.sav` whose owner browsed the chronicle to 1996 — so an original-written profile
    // loaded as the year 48, and a car's current price came out 11 000 where the original's own
    // garage said 11 123. The year is the `Tournament` module's, above (0x5029F0).*)
    // 0x517810 reads the records back by value; the id and the damage are all the port keeps
    if let Some(recs) = &s.parts_market {
        c.spares = recs
            .iter()
            .filter(|r| r.len() >= PART_RECORD_SIZE)
            .map(|r| crate::shop::SparePart { id: get_i16(r, 0), state: bytes::read_f32(r, 0x164) })
            .collect();
    }
    // 0x51A760 copies the whole table back over `[0x69C8E8]`: the results `+0xE8` and the
    // promotion marks `+0xC` with it
    if let Some(m) = &s.missions {
        let n = m.len() / MISSION_RECORD_SIZE;
        c.missions = (0..n).map(|i| get_i16(m, i * MISSION_RECORD_SIZE + FAC_RESULT)).collect();
        c.prize_taken = (0..n).map(|i| get_u32(m, i * MISSION_RECORD_SIZE + FAC_PROMOTION) == u32::MAX).collect();
        // …and the last attempt's three words (0x51AF2B…0x51AF3E), kept so a re-save writes the bytes back
        c.mission_stats = (0..n).map(|i| std::array::from_fn(|k| get_i16(m, i * MISSION_RECORD_SIZE + FAC_STATS + 2 * k))).collect();
    }
    c
}

/// `SaveData\<stem>.sav` parsed, or `None` when it is missing or does not parse (`LoadInfo`'s
/// false, 0x4DE9B0).
pub fn read_profile(dir: &Path, profile: &Profile) -> Option<SaveFile> {
    std::fs::read(profile.path(dir)).ok().and_then(|d| SaveFile::parse(&d).ok())
}

/// **The one career load** — start-up and every front-end entry (0x4D3B52) alike: the profile's
/// `.sav` through [`career_from_sav`]. `None` when there is no file to load.
pub fn load_profile_career(dir: &Path, profile: &Profile, tables: &CareerTables) -> Option<(Career, SaveFile)> {
    let s = read_profile(dir, profile)?;
    Some((career_from_sav(&s, tables), s))
}

/// What [`migrate_legacy_json`] did.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Migration {
    /// No `career.json`: nothing to do (every start after the first).
    None,
    /// The profile's `.sav` was kept; `marks` promotion marks (`fac+0xC = −1`) were folded into it.
    Folded { marks: usize },
    /// The JSON belongs to another career than the profile's `.sav` (their Factory Driver results
    /// differ): the `.sav` was kept as it is.
    Mismatch,
    /// The profile had no `.sav`: one was written from the JSON career.
    Created,
    /// The JSON did not parse; it was set aside unread.
    Unreadable,
}

/// **Port-only, one-time migration** of the retired JSON career (`career.json`, the port's live
/// save until 2026-10-01) into the profile's `.sav`, which is now the only career save:
///
/// * the JSON was written at the same three save sites as the `.sav` (the launch 0x4D52EA,
///   `LOADGAMEBUTTON`, the profile creation) and by every profile load, so where the profile has
///   a `.sav` it is never older than the JSON; the only JSON content it lacks is the accepted
///   promotion stages, folded in as `fac+0xC = −1` on each stage's last record
///   ([`Career::fold_accepted_stages`]) — only when both carry the same Factory Driver results, the
///   sign that they are the same career. The `.sav` is patched in place (its `Missions` blob
///   alone) and rewritten; every other byte stays;
/// * a profile without a `.sav` (a port career older than the `.sav` writer) gets one built from
///   the JSON ([`career_to_sav`]), the career upgraded first ([`Career::upgrade`]);
/// * the dropped fields — a tournament's `final_rank` / `prize` / `failed_attempts` and the older
///   `eras_completed` / `finale` — are no field of the original and are not carried.
///
/// The JSON is then renamed to `career.json.migrated` (kept for the user, never read again), so
/// this runs once.
pub fn migrate_legacy_json(json: &Path, dir: &Path, profile: &Profile, tables: &CareerTables) -> Migration {
    if !json.exists() {
        return Migration::None;
    }
    let set_aside = || {
        let mut to = json.as_os_str().to_owned();
        to.push(".migrated");
        if let Err(e) = std::fs::rename(json, &to) {
            tracing::warn!(error = %e, path = %json.display(), "career.json could not be set aside");
        }
    };
    let (mut legacy, stages) = match Career::read_legacy_json(json) {
        Ok(v) => v,
        Err(e) => {
            tracing::warn!(error = %e, "career.json unreadable; set aside without migrating");
            set_aside();
            return Migration::Unreadable;
        }
    };
    let out = match read_profile(dir, profile) {
        Some(mut s) => {
            let mut c = career_from_sav(&s, tables);
            let same = {
                let n = tables.missions.len();
                let pad = |v: &[i16]| (0..n).map(|i| v.get(i).copied().unwrap_or(0)).collect::<Vec<_>>();
                pad(&legacy.missions) == pad(&c.missions)
            };
            if !same {
                Migration::Mismatch
            } else if c.fold_accepted_stages(tables, &stages) {
                let marks = c.prize_taken.iter().filter(|t| **t).count();
                s.missions = Some(mission_table(tables, &c));
                if let Err(e) = write_profile(dir, profile, &s) {
                    tracing::warn!(error = %e, "migration: writing the .sav failed");
                }
                Migration::Folded { marks }
            } else {
                Migration::Folded { marks: 0 }
            }
        }
        None => {
            legacy.upgrade(tables);
            legacy.fold_accepted_stages(tables, &stages);
            if let Err(e) = write_profile(dir, profile, &career_to_sav(&legacy, tables, profile)) {
                tracing::warn!(error = %e, "migration: writing the .sav failed");
            }
            Migration::Created
        }
    };
    tracing::info!(json = %json.display(), profile = %profile.stem(), result = ?out, "career.json migrated into the profile's .sav (one-time)");
    set_aside();
    out
}

/// Read back the modules and accessors that are not the career's (`LoadInfo` 0x4DE9B0 hands each
/// module blob to its loader, then the accessor block to 0x4B7FD0):
///
/// * `Knockout` 0x4DDD60 — `rep movsd` of 0x21 dwords into `[0x690410]`, nothing checked;
/// * `Personalities` 0x4E2CA0 — clears `[0x6907D8]`, reads a count (signed, `jle` at 0x4E2CF0)
///   and pushes that many `u16`s;
/// * `CDPlayer` 0x4BE170 — clears `[0x65B62C]`, reads a count (signed, `jle` at 0x4BE1CD) and
///   pushes that many dwords;
/// * every dword accessor — 0x4BC480 stores the dword at `[this+0x18]` and calls
///   `vtbl[+0x2C]` = 0x4BC240, which clamps it to `0 … count − 1` (0x4BC25E…0x4BC277, signed)
///   before it selects. [`SavedSettings::options`] keeps them all, raw; the clamp is the
///   caller's, which knows each list's length.
///
/// A module the file does not carry leaves its field at the default here, as the original leaves
/// the global alone.
pub fn side_from_sav(s: &SaveFile) -> SaveSide {
    let mut side = SaveSide {
        knockout: s.knockout.as_ref().map(|b| KnockoutProgress::from_state(&KnockoutState::parse(b))),
        personalities: s.personalities.clone(),
        playlist: s.cd_player.clone(),
        settings: SavedSettings::default(),
        // 0x5029F0 stores the four back as they are
        tournament: s.tournament.as_ref().map_or_else(TournamentFe::default, |t| TournamentFe { selected: t.selected, next_event: t.remaining_tracks, current_event: t.current_event, current_tournament: t.current_tournament }),
        opponent_cars: None,
        owned_car_selection: 0,
        name_input: String::new(),
        loaded: None,
    };
    let mut opponent_cars = None;
    let st = &mut side.settings;
    for (name, v) in s.accessors.iter().flat_map(|a| a.entries.iter()) {
        match (name.as_str(), v) {
            (_, AccessorValue::Dword(d)) => {
                let d = *d;
                match name.as_str() {
                    "Audio.MusicLevel" => st.music = clamp_index(d, 128) as u8,
                    "Audio.SfxLevel" => st.sfx = clamp_index(d, 128) as u8,
                    "Audio.EngineLevel" => st.engine = clamp_index(d, 128) as u8,
                    "Audio.SpeechLevel" => st.speech = clamp_index(d, 128) as u8,
                    "Audio.AmbientLevel" => st.ambient = clamp_index(d, 128) as u8,
                    "Audio.Quality" => st.audio_quality = clamp_index(d, 4) as u8,
                    "Graphics.ViewDistance" => st.view_distance = clamp_index(d, 4) as u8,
                    "Track1.Laps" => st.laps = laps_from_index(clamp_index(d, 8)),
                    "Game.NumOpponents" => st.opponents = clamp_index(d, 8),
                    "Track1.Traffic" => st.traffic = clamp_index(d, 4),
                    "Game.NumKOOpponents" => st.ko_opponents = clamp_index(d, 7) + KO_OPPONENTS_MIN,
                    _ => {}
                }
                st.options.push((name.clone(), d));
            }
            // 0x4B8E00 with `+0x34 == 0`: the strings and the selection as saved
            (_, AccessorValue::CharVect { items: Some(items), selection }) if name == "Comms.IPList" => st.ip_list = Some((items.clone(), *selection)),
            // 0x4F56F0: the selection through 0x4BC480, then seven cars through 0x4EE6A0
            (_, AccessorValue::OpponentCars { selection, cars }) => opponent_cars = Some((*selection, cars.clone())),
            // 0x4F5B70: the index as saved; the clamp into the garage is the caller's (0x4BC240
            // against the live count, `vtbl[+0x24]`)
            (n, AccessorValue::OwnedCarSel { selection, .. }) if n == "OwnedCars.Car" => side.owned_car_selection = *selection,
            (n, AccessorValue::Text(t)) if n == "UserList.NameInput" => side.name_input = t.clone(),
            (_, AccessorValue::DeadZone { values, .. }) => {
                if let Some((axis, k)) = name.split_once('.').and_then(|(a, m)| Some((DEADZONE_AXES.iter().position(|x| *x == a)?, ["Min", "Max"].iter().position(|x| *x == m)?))) {
                    st.deadzone[axis][k] = values[0];
                }
            }
            _ => {}
        }
    }
    side.opponent_cars = opponent_cars;
    side
}

/// Write `<dir>/<stem>.sav` and `player.lst`, as `SaveInfo` + `LoadInfo`'s tail do.
///
/// `SaveInfo` 0x4DEDA0 first compares the name with the text buffer `[0x5E8E50]` and writes
/// nothing when they match (0x4DEDB9…0x4DEDF4) — the same "empty name" sentinel the name check
/// 0x4DE510 uses (`savegame.md` §2.2, MEDIUM that the buffer is empty then). So an empty name
/// makes no file here either.
pub fn write_profile(dir: &Path, profile: &Profile, save: &SaveFile) -> std::io::Result<()> {
    if profile.name.is_empty() {
        return Err(std::io::Error::new(std::io::ErrorKind::InvalidInput, "SaveInfo refuses the empty name (0x4DEDB9)"));
    }
    std::fs::create_dir_all(dir)?;
    // the `TrackRecords` module's side effect (0x4FAD80): `nfs5.trk` is written with every profile save
    if let Err(e) = crate::records::Records::flush_staged() {
        tracing::warn!(error = %e, "records save failed");
    }
    std::fs::write(profile.path(dir), save.write())?;
    write_player_lst(dir, &profile.stem())
}

#[cfg(test)]
mod tests {
    use super::*;

    /// 0x504A70 walks the saved table: list `+0x30`, count `+0xDA`, the first record of an id wins,
    /// a count past the list's 85 words is held to them.
    #[test]
    fn the_saved_eligibility_is_read_from_the_tournament_table() {
        let mut t = vec![0u8; 3 * TOURNAMENT_RECORD_SIZE];
        let put = |t: &mut [u8], at: usize, v: i16| t[at..at + 2].copy_from_slice(&v.to_le_bytes());
        put(&mut t, 0, 5);
        put(&mut t, 0xDA, 2);
        put(&mut t, 0x30, 128);
        put(&mut t, 0x32, 224);
        let r = TOURNAMENT_RECORD_SIZE;
        put(&mut t, r, 5);
        put(&mut t, r + 0xDA, 1);
        put(&mut t, r + 0x30, 1);
        put(&mut t, 2 * r, 9);
        put(&mut t, 2 * r + 0xDA, 500);
        let e = eligible_from_table(&t);
        assert_eq!(e[&5], vec![128, 224]);
        assert_eq!(e[&9].len(), 85);
    }

    /// §4.2: the parts inventory goes out as whole `nfs5.prt` records carrying each spare's own
    /// damage (0x517A30) and comes back from them (0x517810).
    #[test]
    fn the_parts_inventory_round_trips_as_part_records() {
        let mut prt = vec![0u8; 2 * PART_RECORD_SIZE];
        prt[0..2].copy_from_slice(&7i16.to_le_bytes());
        prt[PART_RECORD_SIZE..PART_RECORD_SIZE + 2].copy_from_slice(&9i16.to_le_bytes());
        prt[PART_RECORD_SIZE + 0x5C..PART_RECORD_SIZE + 0x60].copy_from_slice(&1234u32.to_le_bytes());
        let parts = nfs_formats::career::parse_parts(&prt).unwrap();
        let tables = CareerTables { raw: crate::career::RawTables { prt, ..Default::default() }, tracks: vec![], tournaments: vec![], parts, personalities: vec![], missions: vec![], strings: Default::default(), catalog: vec![], package_count: 0 };
        let mut c = Career::default();
        c.spares = vec![crate::shop::SparePart { id: 9, state: 12.5 }, crate::shop::SparePart { id: 7, state: 0.0 }, crate::shop::SparePart { id: 99, state: 1.0 }];
        let recs = spare_records(&tables, &c);
        assert_eq!(recs.len(), 2, "an id the table lacks is left out");
        assert_eq!(&recs[0][0x5C..0x60], &1234u32.to_le_bytes(), "the record goes by value");
        let s = SaveFile { parts_market: Some(recs), ..SaveFile::default() };
        let back = career_from_sav(&SaveFile::parse(&s.write()).unwrap(), &tables);
        assert_eq!(back.spares, c.spares[..2]);
    }

    /// A drawn opponent car is built by `FECar::init`, whose tail (0x4EED2D…0x4EED8D) writes the neutral
    /// set-up at `+0x6D0` and its backup at `+0x714` — the original's own `OpponentCar.Car` images carry it.
    #[test]
    fn an_opponent_car_image_carries_the_neutral_setup() {
        let tables = CareerTables { raw: Default::default(), tracks: vec![], tournaments: vec![], parts: vec![], personalities: vec![], missions: vec![], strings: Default::default(), catalog: vec![], package_count: 0 };
        let c = opponent_car_image(&tables, &OpponentCarSave::default());
        for (i, v) in crate::career::CAR_SETUP_DEFAULT.iter().enumerate() {
            assert_eq!(c.field_u32(car::SETUP + i * 4), v.to_bits(), "setup {i}");
            assert_eq!(c.field_u32(car::SETUP_BACKUP + i * 4), v.to_bits(), "backup {i}");
        }
    }

    /// PA-SRV2: `Chronicle.Year` is the chronicle screen's range index (0 in the original's fresh
    /// profiles, 48 in an `8DRIVER.sav` browsed to 1996), never the career's calendar year — the
    /// year is the `Tournament` module's, so a profile the original wrote keeps 1950.
    #[test]
    fn the_chronicle_index_is_not_the_career_year() {
        let tables = CareerTables { raw: Default::default(), tracks: vec![], tournaments: vec![], parts: vec![], personalities: vec![], missions: vec![], strings: Default::default(), catalog: vec![], package_count: 0 };
        let mut c = Career::default();
        c.year = 1953;
        let mut s = career_to_sav(&c, &tables, &Profile::new("Hans", 3));
        let a = s.accessors.as_mut().unwrap();
        assert!(a.entries.iter().any(|(n, v)| n == "Chronicle.Year" && *v == AccessorValue::Dword(0)), "written as the index a fresh profile carries");
        for (n, v) in a.entries.iter_mut() {
            if n == "Chronicle.Year" {
                *v = AccessorValue::Dword(48);
            }
        }
        assert_eq!(career_from_sav(&SaveFile::parse(&s.write()).unwrap(), &tables).year, 1953);
    }

    /// every front-end entry after the first re-applies the profile's accessor block
    /// (0x4D3B52 → `LoadInfo` 0x4DE9B0 → `LoadAccessors` 0x4B7FD0); the levels the launch's save
    /// (0x4D52EA) wrote are what that pass hands back, each one under its own accessor.
    #[test]
    fn the_levels_the_launch_saves_are_what_the_front_end_entry_applies() {
        let tables = CareerTables { raw: Default::default(), tracks: vec![], tournaments: vec![], parts: vec![], personalities: vec![], missions: vec![], strings: Default::default(), catalog: vec![], package_count: 0 };
        let mut side = SaveSide::default();
        (side.settings.music, side.settings.sfx, side.settings.engine, side.settings.speech, side.settings.ambient) = (64, 30, 100, 5, 0);
        let s = career_to_sav_with(&Career::default(), &tables, &Profile::new("Hans", 3), &side);
        let back = side_from_sav(&SaveFile::parse(&s.write()).unwrap()).settings;
        assert_eq!((back.music, back.sfx, back.engine, back.speech, back.ambient), (64, 30, 100, 5, 0));
    }

    /// A rebound control survives the `.sav`: six dwords under its `Controller.*` name, read back
    /// by name (0x51D060 / 0x51D080).
    #[test]
    fn controls_round_trip_through_the_accessor_block() {
        let fields = [3, 0, 0x1E, 0, 0, b'A' as u32];
        let s = SaveFile {
            accessors: Some(AccessorBlock { entries: vec![("Controller.SteerLeft".into(), AccessorValue::ControllerInput(fields)), ("Chronicle.Year".into(), AccessorValue::Dword(1950))] }),
            ..SaveFile::default()
        };
        let back = SaveFile::parse(&s.write()).unwrap();
        assert_eq!(saved_controls(&back), vec![("Controller.SteerLeft".to_string(), fields)]);
    }

    /// `Comms.IPList` rides in the option block as `u32 n`, the strings, `u32 selection` (0x4B8D70)
    /// and comes back through `side_from_sav`.
    #[test]
    fn the_ip_list_round_trips_through_the_accessor_block() {
        let s = SaveFile {
            accessors: Some(AccessorBlock { entries: vec![("Comms.IPList".into(), AccessorValue::CharVect { items: Some(vec!["10.0.0.7".into(), "192.168.0.5:1200".into()]), selection: 1 })] }),
            ..SaveFile::default()
        };
        let back = side_from_sav(&SaveFile::parse(&s.write()).unwrap());
        assert_eq!(back.settings.ip_list, Some((vec!["10.0.0.7".to_string(), "192.168.0.5:1200".to_string()], 1)));
    }

    #[test]
    fn profile_stems_follow_the_original_naming() {
        let p = Profile::new("Hans", 3);
        assert_eq!(p.stem(), "3Hans");
        assert_eq!(p.path(Path::new("/s")), Path::new("/s/3Hans.sav"));
        assert_eq!(Profile::from_stem("3Hans"), Some(p));
        assert_eq!(Profile::from_stem("XXDefXX"), None, "the template has no digit");
    }

    #[test]
    fn the_list_is_sorted_by_name_not_by_digit() {
        let dir = std::env::temp_dir().join(format!("nfs5-profiles-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        for stem in ["9Anna", "0Zoe", "4Mike", "XXDefXX"] {
            std::fs::write(dir.join(format!("{stem}.sav")), []).unwrap();
        }
        let names: Vec<String> = list_profiles(&dir).iter().map(|p| p.name.clone()).collect();
        assert_eq!(names, ["Anna", "Mike", "Zoe"], "the template is hidden and the digit does not order");
        assert!(name_taken(&dir, "Anna"), "the name is taken whatever the digit");
        // 0x4DF090 tests `cFileName`, `.sav` included: 95 + 4 = 99 is listed, 96 + 4 = 100 is not
        let (ok, long) = (format!("1{}", "a".repeat(94)), format!("2{}", "b".repeat(95)));
        std::fs::write(dir.join(format!("{ok}.sav")), []).unwrap();
        std::fs::write(dir.join(format!("{long}.sav")), []).unwrap();
        let listed = list_profiles(&dir);
        assert!(listed.iter().any(|p| p.stem() == ok));
        assert!(!listed.iter().any(|p| p.stem() == long));
        std::fs::remove_file(dir.join(format!("{ok}.sav"))).unwrap();
        std::fs::remove_file(dir.join(format!("{long}.sav"))).unwrap();
        assert!(!name_taken(&dir, "Otto"));
        assert!(name_taken(&dir, ""), "the empty name is rejected");
        assert!(write_profile(&dir, &Profile::new("", 0), &SaveFile::default()).is_err(), "SaveInfo writes no nameless profile");
        assert!(!dir.join("0.sav").exists());
        write_player_lst(&dir, "4Mike").unwrap();
        assert_eq!(read_player_lst(&dir).as_deref(), Some("4Mike"));
        delete_profile(&dir, &Profile::new("Mike", 4)).unwrap();
        assert_eq!(list_profiles(&dir).len(), 2);
        let _ = std::fs::remove_dir_all(&dir);
    }
}
