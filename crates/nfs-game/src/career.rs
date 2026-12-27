//! Evolution-mode career: eras, tournaments, prize money, garage, persistence.
//!
//! Data tables and rules follow `RE/notes/career.md` (§10 = verified rules, CONFIRMED unless noted):
//!
//! * Starting money `$11 000` (`mov [0x691D90], 11000`).
//! * Event: prize by position, bonus × 1 / ½ / ¼ for positions 1 / 2 / 3, points `9 − position`
//!   (0x503960); standings: points desc, money earned desc, total time asc (0x502880), club events
//!   with the time flag: time asc.
//! * Entry fee at the start of the first event of each attempt (0x4D58FB); tournament prize
//!   `trn.prize[rank]` after the last event for any rank; rank > 3 resets the tournament (0x503AD0).
//! * Era advances when every visible tournament of the era is completed (rank ≤ 3); the chronicle
//!   year steps through the year table on each first completion.
//! * Era finale: one-off event (5 laps) in the loaned prize car `trn+0x10C` of 0x504990(0x504800());
//!   1st place awards it (0x4EE17D). No finale state is kept: the offer is the front end's stack.
//! * Dealer price by age curve (0x4EE220); car value by year curve, mileage, damage, wins, parts
//!   (0x4F8E50, HIGH); selling pays the value (the original's offer loop is simplified — MEDIUM).
//! * Career races add 3000 km and one win to the owned car.
//!
//! The save file is the profile's `.sav` (`crate::save`), as in the original; the port's own JSON
//! career of before 2026-10-01 is read once by the migration `crate::save::migrate_legacy_json`.

use nfs_assets::GamePaths;
use nfs_formats::career::{self, Era, Mission, Part, Personality, Tournament, TournamentKind, TrackInfo};
use nfs_formats::fedata::CarCatalogEntry;
use nfs_formats::locale::Strings;
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
mod market;
mod garage_parts;
mod tournaments;

pub const STARTING_MONEY: i64 = 11_000;
/// 2 (2026-09-25): a car carries its stock parts explicitly — `OwnedCar::stock` and the copies
/// installed in `parts` (0x4EE9A0). A version-1 career is brought up by [`Career::upgrade`].
pub const SAVE_VERSION: u32 = 2;

#[derive(Debug, thiserror::Error)]
pub enum CareerError {
    #[error("{file}: {source}")]
    Table { file: &'static str, #[source] source: nfs_formats::FormatError },
    #[error("cannot read {path}: {source}")]
    Io { path: PathBuf, #[source] source: std::io::Error },
    #[error("save file {path}: {source}")]
    Json { path: PathBuf, #[source] source: serde_json::Error },
    #[error("save version {found} is newer than supported {supported}")]
    SaveVersion { found: u32, supported: u32 },
    #[error("tournament {id} is not available in the current era")]
    NotAvailable { id: i16 },
    #[error("not enough money: need ${need}, have ${have}")]
    NoMoney { need: i64, have: i64 },
    #[error("no eligible car in the garage for tournament {id}")]
    NoEligibleCar { id: i16 },
    #[error("unknown car id {id}")]
    UnknownCar { id: u16 },
    #[error("tournament {id} has no remaining events")]
    NoEvents { id: i16 },
    #[error("unknown part id {id}")]
    UnknownPart { id: i16 },
    #[error("part {id} does not fit this car")]
    PartMismatch { id: i16 },
    #[error("the last car cannot be sold")]
    LastCar,
    #[error("no more than {MAX_OWNED_CARS} cars can be owned")]
    GarageFull,
    #[error("no offer has been made for this car")]
    NoOffer,
}

/// All static career tables from `FEData`.
pub struct CareerTables {
    pub tracks: Vec<TrackInfo>,
    pub tournaments: Vec<Tournament>,
    pub parts: Vec<career::Part>,
    pub personalities: Vec<Personality>,
    pub missions: Vec<career::Mission>,
    pub strings: Strings,
    pub catalog: Vec<CarCatalogEntry>,
    /// `[0x6115F8]`, the number of paint packages: `GameData/CarModel/packages.ini`'s `[header]
    /// count` (0x443A87, default 1 when the key is missing; 8 in the shipped file). The used-car
    /// generator draws a market car's `PackageNum` below it (0x4F8429). Without the file the
    /// original leaves the `.bss` 0 and would divide by it; the port then gives every car package 0.
    pub package_count: u32,
    /// Raw record images of the tables the original's save game embeds verbatim
    /// (`RE/notes/savegame.md` §4): `nfs5.car`, `nfs5.trn`, `nfs5.fac`, `nfs5.prt`.
    pub raw: RawTables,
}

/// The shipped tables as bytes, kept because the `.sav` stores memory images of them.
#[derive(Debug, Clone, Default)]
pub struct RawTables {
    pub car: Vec<u8>,
    pub trn: Vec<u8>,
    pub fac: Vec<u8>,
    pub prt: Vec<u8>,
}

impl CareerTables {
    pub fn load(paths: &GamePaths) -> Result<Self, CareerError> {
        let dir = paths.fe_data().join("Data");
        let read = |name: &'static str| -> Result<Vec<u8>, CareerError> {
            let path = dir.join(name);
            std::fs::read(&path).map_err(|source| CareerError::Io { path, source })
        };
        let tbl = |file: &'static str| move |source| CareerError::Table { file, source };
        // the same table the front end reads: `FEStrings.loc` in the current language
        let strings = crate::layout::load_strings(paths);
        let raw = RawTables { car: read("nfs5.car")?, trn: read("nfs5.trn")?, fac: read("nfs5.fac")?, prt: read("nfs5.prt")? };
        Ok(Self {
            tracks: career::parse_track_table(&read("nfs5.trk")?).map_err(tbl("nfs5.trk"))?,
            tournaments: career::parse_tournaments(&raw.trn).map_err(tbl("nfs5.trn"))?,
            parts: career::parse_parts(&raw.prt).map_err(tbl("nfs5.prt"))?,
            personalities: career::parse_personalities(&read("nfs5.per")?).map_err(tbl("nfs5.per"))?,
            missions: career::parse_missions(&raw.fac).map_err(tbl("nfs5.fac"))?,
            catalog: {
                let c = nfs_formats::fedata::parse_car_catalog(&raw.car).map_err(tbl("nfs5.car"))?;
                // ENHANCEMENT E53 (open font): the car names are Windows-1252 whatever the string tables are
                crate::text::register_latin1_names(c.iter().map(|e| e.display_name.clone()));
                c
            },
            package_count: package_count(&paths.car_model_dir()),
            strings,
            raw,
        })
    }

    pub fn track(&self, id: i16) -> Option<&TrackInfo> {
        self.tracks.iter().find(|t| t.id as i16 == id)
    }
    pub fn tournament(&self, id: i16) -> Option<&Tournament> {
        self.tournaments.iter().find(|t| t.id == id)
    }
    pub fn car(&self, id: u16) -> Option<&CarCatalogEntry> {
        self.catalog.iter().find(|c| c.id == id)
    }
    /// **0x4F4360**, the catalogue lookup every car object made from an id goes through — the
    /// prize cars (0x4EB931, 0x4EE1A0, `PrizeCars.Car` 0x50255F…), a Factory Driver mission's car
    /// and prize (0x51AA93, 0x51A416…), the tournament opponents (0x4EBE17, 0x4EC1EE): a linear
    /// scan on the record's first word that, for an id the catalogue lacks, answers **the first
    /// record** (0x4F438E `mov eax, [esi]`). `None` only for an empty catalogue.
    pub fn car_or_first(&self, id: u16) -> Option<&CarCatalogEntry> {
        self.car(id).or_else(|| self.catalog.first())
    }
    /// Driver name for an `nfs5.per` id (tournament opponent records use ids 31..37).
    pub fn driver_name(&self, per_id: i16) -> String {
        self.personalities.iter().find(|p| p.id == per_id).map(|p| self.strings.text(p.name_string_id)).unwrap_or_else(|| format!("Driver {per_id}"))
    }
    pub fn tournament_title(&self, t: &Tournament) -> String {
        self.strings.text(t.title_string_id)
    }
    pub fn track_name(&self, id: i16) -> String {
        self.track(id).map(|t| self.strings.text(t.name_string_id)).unwrap_or_else(|| format!("track {id}"))
    }
    /// **0x504990(era)** — the era's finale record: the first record with `+4 == era` and
    /// `+0xE4 == 2`, or, when none is (an era id 0x504800 did not find, below), the table's
    /// **first record** (0x5049C6 returns the base), tournament 1.
    pub fn finale_record(&self, era: Option<Era>) -> Option<&Tournament> {
        era.and_then(|e| self.tournaments.iter().find(|t| t.kind == TournamentKind::Era(e) && t.is_hidden())).or_else(|| self.tournaments.first())
    }
    /// Era tournaments (Evolution mode) of `era`, visible ones first, hidden finale last.
    pub fn era_tournaments(&self, era: Era) -> Vec<&Tournament> {
        let mut v: Vec<&Tournament> = self.tournaments.iter().filter(|t| t.kind == TournamentKind::Era(era)).collect();
        v.sort_by_key(|t| (t.is_hidden(), t.id));
        v
    }

    /// Club events (Tournament mode), ordered by era then id.
    ///
    /// The original's list accessor `Tournament.Tournament` (0x504D00) filters the 35 `nfs5.trn`
    /// records by `rec+0x04 == 524 + Tournament.EventType` — the club era string ids — and
    /// `rec+0xE4 != 2` (the hidden era finales). **There is no career-progress condition**: the
    /// era the player is up to only reaches the accessor in Evolution mode, where it selects
    /// `[0x691E50]` instead. So every club era is listed from the start. CONFIRMED (H28).
    /// The club tournaments of **one** era — the three lists the jump table at 0x505450 picks
    /// between for `Tournament.EventType` 1, 2 and 3 (`controls.md` §4.105).
    pub fn club_tournaments_of(&self, era: Era) -> Vec<&Tournament> {
        self.club_tournaments().into_iter().filter(|t| t.era() == era).collect()
    }

    pub fn club_tournaments(&self) -> Vec<&Tournament> {
        let mut v: Vec<&Tournament> = self.tournaments.iter().filter(|t| matches!(t.kind, TournamentKind::Club(_)) && !t.is_hidden()).collect();
        v.sort_by_key(|t| (t.era(), t.id));
        v
    }
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct OwnedCar {
    pub car_id: u16,
    /// The exterior: the paint set whose colour 0 is `FECar+0x674` (`OwnedCar.ExtColour`).
    pub paint_set: u8,
    /// The other four appearance dwords the paint shop edits (`savegame.md` §4.7a).
    #[serde(default)]
    pub trim: Trim,
    /// A colour the car wears that is **not a row of its list** — `FECar+0x674` (exterior),
    /// `+0x678` (interior), `+0x67C` (stripe 1), `+0x680` (stripe 2), in that order — as the
    /// accessor dword it was chosen as (`b0<<24 | b1<<16 | b2<<8 | b3`, `b0` the alpha). The
    /// original keeps the colour itself in those four slots: the paint shop's tick 0x511220 hands
    /// each `OwnedCar.*Colour` accessor's `[+0x2C]` to `FEOwnedCarAccessor`'s setters 37…40
    /// (0x511472…0x5114EC) every frame, and a saved custom colour's row puts that RGBA in `[+0x2C]`
    /// (0x4B92ED…0x4B930C). The port keeps a list row where the colour is one
    /// (`paint_set`, `trim`) and the colour here where it is not; `None` means the row.
    #[serde(default)]
    pub custom: [Option<u32>; 4],
    /// `car+0x758`, the **installed** parts as `nfs5.prt` ids (one per category and type name,
    /// 0x518510). A new car's are copies of its stock parts ([`OwnedCar::fit_stock`], 0x4EE9A0).
    #[serde(default)]
    pub parts: Vec<i16>,
    /// `car+0x75C`, the car's **stock** parts — `{id, part+0x164}` of the copies 0x4EE9A0 makes of
    /// the record's `+0x3BC` / `+0x3BE` list in every FE car's constructor (0x4EEBA0 at 0x4EED28).
    /// Nothing but the save's loader writes it afterwards (`controls.md` §4.169.6). The car's
    /// value subtracts it (0x4F8E50), a market car back-fills its empty slots from it (0x4F8590)
    /// and `carsetup.lay` refuses to close while one of its slots is empty (0x4F0220, dialog 650).
    #[serde(default)]
    pub stock: Vec<(i16, f32)>,
    /// `car+0x698`: km driven in career races (+3000 per race).
    #[serde(default)]
    pub mileage: u32,
    /// `car+0x69C`: career wins.
    #[serde(default)]
    pub wins: u32,
    /// Body damage in per cent — the mean of `damage`, the figure the value formula and the
    /// garage screens use.
    #[serde(default)]
    pub damage_pct: f64,
    /// The ten body zones as the race left them (`car+0x4E4…`), 0..100 each.
    #[serde(default)]
    pub damage: [f32; 10],
    /// Per installed part, the damage it carries from earlier races — the float the original keeps
    /// at `part+0x164` and writes into the save (`savegame.md` §4.7). A part-damage getter adds it
    /// to the live zone damage (`physics.md` §10).
    #[serde(default)]
    pub part_state: Vec<(i16, f32)>,
    /// The car's setup (`carsetup.lay`), in `CAR_SETUP_NAMES` order — the 17 floats the original
    /// keeps at `FECar+0x6D0` with a backup at `+0x714` (`layouts.md`). The screen edits them
    /// ([`Self::step_setup`], [`Self::set_setup_index`]) and they reach the physics through the race
    /// set-up (0x4EF179 → 0x4A5400 → 0x49D290, `CarSpecs::apply_setup`).
    #[serde(default = "default_setup")]
    pub setup: [f32; 17],
    /// `FECar+0x714`, the copy `SAVESETTINGS` takes (0x4EF4E0) and `LOADSETTINGS` restores
    /// (0x4EF4C0); a new car's is the constructor's defaults, as its `setup` is.
    #[serde(default = "default_setup")]
    pub setup_backup: [f32; 17],
    /// `car+0x6A4`: what was paid (0 for prize cars).
    #[serde(default)]
    pub purchase_price: u32,
    /// `car+0x68C` / `+0x691`: asking price while the car is listed on the used-car market.
    #[serde(default)]
    pub asking_price: Option<u32>,
    /// `car+0x694` with `+0x692 = 1`: the standing offer for a listed car.
    #[serde(default)]
    pub offer: Option<u32>,
    /// The FE car object a `.sav` held for this car, kept whole (`savegame.md` §4.7b). `None` for a
    /// car the port built itself — its record is then the catalogue's by id, the same bytes
    /// `FECar::init` 0x4EEBA0 copies at construction.
    #[serde(skip)]
    pub saved: Option<std::sync::Arc<SavedCarState>>,
}

/// **A car as Load 0x4EE6A0 left it** (`savegame.md` §4.7b). The loader `rep movsd`s the whole
/// 0x758-byte image back (0x4EE76A), so the object carries **its own `nfs5.car` record** at `+4` —
/// not a reference to the catalogue — and everything after reads that copy through 0x529FD0 (`lea
/// eax, [ecx+4]`): the garage name (0x4F5C30, `car+6`), the race set-up 0x4EEDA0 (model `car+0x83`,
/// sim `+0xB5`, family `+0x119`, sound set `+0x17D`, variant `+0x1C4`, needles `+0x2F4…`), the dials
/// (0x4EBA82 → `+0x300…`), the value 0x4F8E50 (`+0x20C`, the curve), the stock parts 0x4EE9A0
/// (`+0x3C0`), the parts shop (0x517D10, `+0x332`), the paint lists (0x4F0C60…). An add-on car of
/// the original's mods is exactly such a record, edited in the profile under a donor's id; this
/// keeps it, and [`OwnedCar::record`] hands it out wherever the original reads the object's copy.
#[derive(Debug, Clone, PartialEq)]
pub struct SavedCarState {
    /// The car as it was read: the image (instance dword, record, career fields and the padding
    /// bytes between them) and both part lists in file order.
    pub car: nfs_formats::sav::SavedCar,
    /// The record at `car+4`, parsed.
    pub record: CarCatalogEntry,
    /// What the port read out of `car` (`save::owned_from_image`), so a save writes only the
    /// fields the career has changed since and leaves every other byte as loaded — the original
    /// writes its object back with the same flat copy (Save 0x4EE8D0, 0x4EE8E4).
    pub base: Box<OwnedCar>,
}

/// A garage car's interior, stripes and package, as list indices into its `nfs5.car` record — the
/// rows `OwnedCar.IntColour` (`rec+0x530 + 16·i`), `.S1Colour` (`rec+0x3F0 + 16·i`), `.S2Colour`
/// (`rec+0x3F4 + 16·i`) offer and the `OwnedCar.PackageNum` index (0 "none" … 7). The original
/// keeps the chosen colours themselves in `FECar+0x678…+0x684`; the port keeps the rows and the
/// save writes the colours (`save::car_image`). Row 0 everywhere is what a bought car starts with
/// (0x501CF0 with no interior chosen: interior 0, paint set 0's stripes, package 0).
#[derive(Debug, Clone, Copy, Serialize, Deserialize, PartialEq, Eq)]
pub struct Trim {
    pub interior: u8,
    pub stripe1: u8,
    pub stripe2: u8,
    pub package: u8,
    /// `FECar+0x688`, `OwnedCar.DecalNum` — the race number, −1 for none (a new car's, 0x502710;
    /// the accessor's range is −1…99, 0x4F1FF3…0x4F1FF7)
    #[serde(default = "no_decal")]
    pub decal: i8,
}

fn no_decal() -> i8 {
    -1
}

impl Default for Trim {
    fn default() -> Self {
        Self { interior: 0, stripe1: 0, stripe2: 0, package: 0, decal: -1 }
    }
}

impl OwnedCar {
    /// Put setting `i` on index `index` of its list — the accessor's index setter 0x4BC240 clamps it
    /// to `0 ..= count − 1`, and the commit 0x4F14B0 stores [`car_setup_value`] of the result on the
    /// car. The port holds the screen's working value in `setup` itself: nothing reads `setup`
    /// between an edit and the commit (the screen's destructor 0x4F1A00, `SAVESETTINGS` 0x4F1A30 and
    /// `TESTDRIVECHECK` 0x4F1A90 all commit, and `LOADSETTINGS` / `DEFAULTSETTINGS` overwrite it).
    pub fn set_setup_index(&mut self, i: usize, index: i32) {
        let (_, count) = car_setup_index(i, self.setup[i]);
        self.setup[i] = car_setup_value(i, index.clamp(0, (count - 1).max(0)));
    }

    /// One press of a `CARSETTINGBUTTON` (`step` ±1) or a pad Left / Right: the combo adds the
    /// widget's step to the accessor's current index (0x4C6CFF…0x4C6D10), clamped by 0x4BC240 — no wrap.
    pub fn step_setup(&mut self, i: usize, delta: i32) {
        let (cur, _) = car_setup_index(i, self.setup[i]);
        self.set_setup_index(i, cur.saturating_add(delta));
    }

    /// **0x4F14B0**, the commit: each of the 17 accessors' value (0x4B9C40, [`car_setup_value`]) is
    /// stored on the car. The accessors were loaded from the car by 0x4F1080 ([`car_setup_index`]),
    /// so a value never edited comes back on the step grid too (a loaded 50.3 becomes 50).
    pub fn commit_setup(&mut self) {
        for i in 0..self.setup.len() {
            self.setup[i] = car_setup_value(i, car_setup_index(i, self.setup[i]).0);
        }
    }

    /// `SAVESETTINGS` (0x4F1A30): the sliders are committed (0x4F14B0), then `FECar` 0x4EF4E0
    /// copies the 17 floats over the backup `+0x714`.
    pub fn save_setup(&mut self) {
        self.commit_setup();
        self.setup_backup = self.setup;
    }

    /// `LOADSETTINGS` (0x4F1A50): 0x4EF4C0 copies the backup over the 17 floats, the screen re-reads them (0x4F1080).
    pub fn load_setup(&mut self) {
        self.setup = self.setup_backup;
    }

    /// `DEFAULTSETTINGS` (0x4F1A70): 0x4EF500 writes the constructor's defaults, the screen re-reads them.
    pub fn default_setup(&mut self) {
        self.setup = CAR_SETUP_DEFAULT;
    }

    pub fn new(car_id: u16, paint_set: u8, purchase_price: u32) -> Self {
        Self { car_id, paint_set, trim: Trim::default(), custom: [None; 4], parts: Vec::new(), stock: Vec::new(), mileage: 0, wins: 0, damage_pct: 0.0, damage: [0.0; 10], part_state: Vec::new(), setup: CAR_SETUP_DEFAULT, setup_backup: CAR_SETUP_DEFAULT, purchase_price, asking_price: None, offer: None, saved: None }
    }

    /// **The car's own `nfs5.car` record** — what 0x529FD0 (`lea eax, [ecx+4]`) hands every reader of
    /// an FE car object: the copy a loaded car carries ([`SavedCarState`], Load 0x4EE6A0), else the
    /// catalogue's record of `car_id` (the bytes `FECar::init` 0x4EEBA0 copied when the car was
    /// made). `None` only for a port-built car whose id the catalogue lacks.
    pub fn record<'a>(&'a self, tables: &'a CareerTables) -> Option<&'a CarCatalogEntry> {
        self.saved.as_ref().map(|s| &s.record).or_else(|| tables.car(self.car_id))
    }

    /// The four colours as `FECar+0x674…+0x680` hold them — exterior, interior, stripe 1,
    /// stripe 2 — each an accessor dword (`b0<<24 | b1<<16 | b2<<8 | b3`): [`OwnedCar::custom`]
    /// where one was chosen, else the list row's, `rec+0x3EC` / `+0x530` / `+0x3F0` /
    /// `+0x3F4 + 16·row` (`savegame.md` §4.7a). An interior carries alpha 0xFF, as all 443 shipped entries
    /// do (the catalogue keeps its interiors as RGB). 0 for a row the record lacks.
    pub fn colour_words(&self, e: &CarCatalogEntry) -> [u32; 4] {
        let set = |row: u8, k: usize| e.paint_sets.get(row as usize).map_or(0, |p| p.packed[k]);
        let int = e.interior_colours.get(self.trim.interior as usize).map_or(0, |c| 0xFF00_0000 | (c[0] as u32) << 16 | (c[1] as u32) << 8 | c[2] as u32);
        let rows = [set(self.paint_set, 0), int, set(self.trim.stripe1, 1), set(self.trim.stripe2, 2)];
        std::array::from_fn(|k| self.custom[k].unwrap_or(rows[k]))
    }

    /// **0x4EEBA0**, the FE car constructor, which ends in 0x4EE9A0 (0x4EED28): a car with its
    /// stock parts fitted ([`OwnedCar::fit_stock`]). Every car the career makes goes through it —
    /// the dealership's (0x501CF0), a prize car (0x502270), a market car (0x4F82C0).
    pub fn construct(tables: &CareerTables, car_id: u16, paint_set: u8, purchase_price: u32) -> Self {
        let mut car = Self::new(car_id, paint_set, purchase_price);
        car.fit_stock(tables);
        car
    }

    /// **0x4EE9A0** — the stock parts, read 2026-09-25 (`controls.md` §4.169.6), CONFIRMED:
    ///
    /// ```text
    /// 0x4EE9A0  free +0x758's and +0x75C's parts
    /// 0x4EEA37  for i < FECar+0x3C0 (the record's +0x3BC): +0x75C.push(copy of 0x49C470(+0x3C2[i]))
    /// 0x4EEAB9  for each part of +0x75C: +0x758.push(a fresh copy of it)
    /// 0x4EEB32  exchange-sort +0x758: for i, for j > i, swap when 0x49C350(v[j], v[i])
    /// ```
    ///
    /// Each copy carries the table record's `+0x164` (0.0 throughout the shipped `nfs5.prt`).
    pub fn fit_stock(&mut self, tables: &CareerTables) {
        self.stock.clear();
        self.parts.clear();
        self.part_state.clear();
        // `FECar+0x3C0` / `+0x3C2`: the object's own record (0x4EEA37)
        let Some(stock_ids) = self.record(tables).map(|r| r.stock_parts.clone()) else { return };
        let stock: Vec<&Part> = stock_ids.iter().filter_map(|id| tables.parts.iter().find(|p| p.id == *id)).collect();
        self.stock = stock.iter().map(|p| (p.id, p.state as f32)).collect();
        let mut fitted = stock;
        for i in 0..fitted.len() {
            for j in i + 1..fitted.len() {
                if part_less(fitted[j], fitted[i]) {
                    fitted.swap(i, j);
                }
            }
        }
        self.parts = fitted.iter().map(|p| p.id).collect();
        self.part_state = fitted.iter().map(|p| (p.id, p.state as f32)).collect();
    }

    /// Bring a car from a version-1 port career up to [`SAVE_VERSION`] 2. **Port-only** — the
    /// original always writes a car's stock list (`savegame.md` §4.7), so it never actually loads
    /// this exact state; there is no literal trace for it. So the stock list is rebuilt from the
    /// record as 0x4EE9A0 would, and every stock part whose slot no installed part fills (the same
    /// type name and category — 0x4F0220's test, read to the instruction 2026-09-27: it marks each
    /// `+0x75C` entry found by that test among `+0x758`, no more) is put back on the car.
    ///
    /// *(Settled 2026-09-27, order.)* Appended at the end, in the record's own stock order — not
    /// the replaced slot's position. Two CONFIRMED reads of the *live* object settle which of the
    /// three the original's own code does whenever it adds a missing stock part to an
    /// already-populated `+0x758` (the closest a real game gets to this port-only case):
    /// * **0x518510**, installing a part from the spares inventory: the part it displaces (found by
    ///   the same name+category test) is erased from **its own index** in `+0x758` — shifting every
    ///   later element down — and the part going in is **pushed onto the end** (0x518638…0x518708),
    ///   never written back into the vacated slot.
    /// * **0x4F8590**'s back-fill (0x4F89D7…0x4F8C63) for a market car whose random picks left a
    ///   slot empty: for each `+0x75C` entry in turn, unmatched → a fresh copy is **pushed onto the
    ///   end** of `+0x758` (0x4F8B59…0x4F8C48), in the stock list's own order; matched → nothing.
    ///   No sort follows either push.
    ///
    /// So "appended at the end, in stock order, no re-sort" is not the port's own choice — it is
    /// the original's rule for this operation, read off the one case it actually runs. (The
    /// exchange-sort at `+0x758`'s **construction** and at **load**, `owned_from_image`'s own
    /// comment, is a different moment and already ported; this function runs after that sort, on
    /// an already-sorted `parts`, matching 0x4F8590's own precondition.) A car that already has a
    /// stock list is left alone.
    pub fn adopt_implicit_stock(&mut self, tables: &CareerTables) {
        // the object's own record, as 0x4EE9A0 reads it (`FECar+0x3C0`)
        let Some(stock_ids) = self.record(tables).map(|r| r.stock_parts.clone()) else { return };
        self.adopt_implicit_stock_from(tables, &stock_ids);
    }

    /// [`Self::adopt_implicit_stock`] with the record's stock list `+0x3BC` given.
    pub fn adopt_implicit_stock_from(&mut self, tables: &CareerTables, stock_ids: &[i16]) {
        if !self.stock.is_empty() {
            return;
        }
        let stock: Vec<&Part> = stock_ids.iter().filter_map(|id| tables.parts.iter().find(|p| p.id == *id)).collect();
        let installed: Vec<&Part> = self.parts.iter().filter_map(|id| tables.parts.iter().find(|p| p.id == *id)).collect();
        let open: Vec<&Part> = stock.iter().copied().filter(|s| !installed.iter().any(|p| p.kind_name == s.kind_name && p.kind == s.kind)).collect();
        for p in open {
            self.parts.push(p.id);
            if !self.part_state.iter().any(|(id, _)| *id == p.id) {
                self.part_state.push((p.id, p.state as f32));
            }
        }
        self.stock = stock.iter().map(|p| (p.id, p.state as f32)).collect();
    }
}

/// `0x4E3160(count, era)` — the knockout series' driver draw (`modes.md` §5.2 / read 2026-09-17,
/// CONFIRMED). The pool is every `nfs5.per` record whose `era` matches the selection (or all of them
/// when it is −1), and each opponent takes one **without replacement**, so no two share a driver.
/// The original draws with the CRT `rand()` seeded from the clock, not the game's LCG, so any source
/// reproduces it equally well.
pub fn pick_personalities(personalities: &[Personality], era: Option<u32>, count: usize, mut rand: impl FnMut(usize) -> usize) -> Vec<i16> {
    let mut pool: Vec<usize> = personalities.iter().enumerate().filter(|(_, p)| era.is_none_or(|e| p.era == e)).map(|(i, _)| i).collect();
    let mut out = Vec::new();
    for _ in 0..count {
        if pool.is_empty() {
            break;
        }
        let k = rand(pool.len());
        out.push(personalities[pool[k]].id);
        pool.remove(k);
    }
    out
}

/// **`Knockout_start` 0x4DDF30** on the block `[0x690410]` (`modes.md` §5.3), run by the launch
/// 0x4D52D9 when `Game.GameType` is 2 and no series is running. `n` is `Game.NumKOOpponents`'
/// value (read twice through `vt[0x6C]`, 0x4DDF7A / 0x4DDF8A) and `drawn` the ids its `0x4E3160(n,
/// Game.Difficutly)` draw returned (0x4DE011). CONFIRMED:
///
/// * `active = 1`, `race_index = 0`, `opponents = n` (0x4DDF68…0x4DDF83);
/// * the first **nine** `alive` bytes cleared (a dword, a dword and a byte, 0x4DDF91…0x4DDFA0) —
///   the other seven are left as they were;
/// * `start_pos[i] = −1 − i` and `last_pos[i] = −1` for `i` in 0…8 (0x4DDFA8 loop);
/// * the player `start_pos[0] = n + 1`, `alive[0] = 1`; opponent `i` in 1…n `alive[i] = 1`,
///   `start_pos[i] = i` (0x4DDFBA…0x4DDFE2);
/// * `personalities[j] = drawn[j]` for `j` in 0…n−1, sign-extended words (0x4DE025…0x4DE035).
///   Slots past `n` keep what they held. A draw shorter than `n` (a pool smaller than the series)
///   would read past the vector in the original; the port writes 0 there.
pub fn knockout_start(k: &mut nfs_formats::sav::KnockoutState, n: i32, drawn: &[i16]) {
    k.active = true;
    k.race_index = 0;
    k.opponents = n;
    for a in k.alive.iter_mut().take(9) {
        *a = 0;
    }
    for i in 0..9 {
        k.start_pos[i] = -1 - i as i32;
        k.last_pos[i] = -1;
    }
    k.start_pos[0] = n + 1;
    k.alive[0] = 1;
    for i in 1..=n.min(8) {
        k.alive[i as usize] = 1;
        k.start_pos[i as usize] = i;
    }
    for j in 0..n.clamp(0, 8) as usize {
        k.personalities[j] = drawn.get(j).copied().unwrap_or(0) as i32;
    }
}

/// **`Knockout_afterRace` 0x4DE060(pos)**, run by the race end 0x4EDF00 for a type-2 race that was
/// not aborted. `pos[k]` is the `k`-th racer's 1-based place — racers in slot order, the player
/// first, then the opponents still in the series in series order — padded with 99 to nine
/// (0x690AB0). `live_count` is `Game.NumKOOpponents`' value **now**: both loops ask the accessor
/// (`vt[0x6C]`, 0x4DE0A2 / 0x4DE0CC and 0x4DE0DD / 0x4DE111) rather than the block's `opponents`.
/// CONFIRMED, instruction by instruction:
///
/// ```text
/// remaining = opponents − race_index ; active = 1 ; start_pos[i] = −1 − i  (i in 0…8)
/// if pos[0] > remaining: active = 0 ; return                ; signed `jg`, 0x4DE090
/// k = 0 ; for car in 0…live_count: if alive[car]: last_pos[car] = pos[k++]
/// for car in 0…live_count: if alive[car] and last_pos[car] <= remaining: start_pos[car] = last_pos[car]
///                          else alive[car] = 0
/// race_index += 1 ; if race_index >= opponents: active = 0
/// ```
pub fn knockout_after_race(k: &mut nfs_formats::sav::KnockoutState, pos: &[i32], live_count: i32) {
    let remaining = k.opponents.wrapping_sub(k.race_index);
    k.active = true;
    for i in 0..9 {
        k.start_pos[i] = -1 - i as i32;
    }
    let at = |i: usize| pos.get(i).copied().unwrap_or(99);
    if at(0) > remaining {
        k.active = false;
        return;
    }
    let last = live_count.clamp(-1, 8);
    let mut n = 0;
    for car in 0..=last.max(0) as usize {
        if last < 0 {
            break;
        }
        if k.alive[car] != 0 {
            k.last_pos[car] = at(n);
            n += 1;
        }
    }
    for car in 0..=last.max(0) as usize {
        if last < 0 {
            break;
        }
        if k.alive[car] != 0 && k.last_pos[car] <= remaining {
            k.start_pos[car] = k.last_pos[car];
        } else {
            k.alive[car] = 0;
        }
    }
    k.race_index += 1;
    if k.race_index >= k.opponents {
        k.active = false;
    }
}

/// Chronicle years (`0x5B8670`): the year steps to the next entry on each first tournament completion.
pub const YEAR_TABLE: [u16; 17] = [1950, 1956, 1960, 1965, 1969, 1970, 1973, 1975, 1978, 1982, 1988, 1989, 1993, 1996, 1997, 1999, 2000];

/// Part family key (`nfs5.prt +8`) for a catalogue car, from its family text and model year.
/// MEDIUM: the original resolves it through the car-info record; the mapping below reproduces the
/// families present in `nfs5.prt` (`356`, `356A`, `356B`, `550A`, `911`, `911 (930)`, `911 (964)`,
/// `911 (993)`, `911 (996)`, `914`, `935`, `944`, `Boxster`, `GT1`).
pub fn part_family(car: &CarCatalogEntry) -> Option<&'static str> {
    part_family_of(car.family.as_str(), car.year)
}

/// [`part_family`] on the two fields it reads. The arms are ORDER-SENSITIVE (the generic `911` +
/// year arms come before `911 Turbo`, so a Turbo of 1989 or later is a `911 (964)` and never a
/// `911 (930)`), pinned by `part_family_ladder_is_order_sensitive`.
fn part_family_of(f: &str, y: u16) -> Option<&'static str> {
    Some(match () {
        _ if f.starts_with("356 B") => "356B",
        _ if f.starts_with("356 A") => "356A",
        _ if f.starts_with("356") => "356",
        _ if f.starts_with("550") => "550A",
        _ if f.starts_with("914") => "914",
        _ if f.starts_with("935") => "935",
        _ if f.starts_with("944") => "944",
        _ if f.starts_with("Boxster") => "Boxster",
        _ if f == "911 GT1" => "GT1",
        _ if f.starts_with("911") && y >= 1999 => "911 (996)",
        _ if f.starts_with("911") && y >= 1994 => "911 (993)",
        _ if f.starts_with("911") && y >= 1989 => "911 (964)",
        _ if f.starts_with("911 Turbo") && y >= 1975 => "911 (930)",
        _ if f.starts_with("911") => "911",
        _ => return None,
    })
}

/// The car-setup values in the order the setup screen looks them up (0x4F1097…0x4F1311) and the
/// order they sit in at `FECar+0x6D0`. CONFIRMED.
///
/// The eight `GearN` are **not** eight gears. Race setup 0x4EF272…0x4EF32F pushes them into the
/// named registry parameters, and the names say what they are: `Gear0` is `.REVERSERATIO`,
/// `Gear1 … Gear6` are `.FIRST … .SIXTHRATIO`, and **`Gear7` is `.FINALRATIO`** — the final drive,
/// which is why its range is the full ±0.5 again. The neutral slot has no slider.
/// `RE/notes/physics.md` §3a has the whole path and what each one does to the block.
pub const CAR_SETUP_NAMES: [&str; 17] = [
    "FDownForce",
    "RDownForce",
    "BrakeBias",
    "RideHeight",
    "Suspension",
    "SteeringToe",
    "ShockRate",
    "FTirePressure",
    "RTirePressure",
    "Gear0",
    "Gear1",
    "Gear2",
    "Gear3",
    "Gear4",
    "Gear5",
    "Gear6",
    "Gear7",
];

/// How each of those 17 is **registered** as a front-end accessor, and so how it is shown and
/// stepped: minimum, maximum, step and decimal places, from the seventeen
/// `FEFloatRangeAccessor(name, min, max, step, decimals)` calls at 0x4F29CC…0x4F2D49. CONFIRMED,
/// in the order of [`CAR_SETUP_NAMES`].
///
/// | accessor | min | max | step | dec | registered at |
/// |---|---|---|---|---|---|
/// | `FDownForce` | 0 | 100 | 1 | 0 | 0x4F29CC |
/// | `RDownForce` | 0 | 100 | 1 | 0 | 0x4F2A01 |
/// | `BrakeBias` | 30 | 70 | 1 | 2 | 0x4F2A39 |
/// | `RideHeight` | −20 | 20 | 1 | 2 | 0x4F2A71 |
/// | `Suspension` | −30 | 30 | 1 | 2 | 0x4F2AA9 |
/// | `SteeringToe` | −5 | 5 | 0.1 | 2 | 0x4F2AE1 |
/// | `ShockRate` | 0.7 | 1.5 | 0.01 | 2 | 0x4F2B19 |
/// | `FTirePressure` | 25 | 45 | 1 | 0 | 0x4F2B51 |
/// | `RTirePressure` | 25 | 45 | 1 | 0 | 0x4F2B89 |
/// | `Gear0` | −0.5 | 0.5 | 0.05 | 2 | 0x4F2BC1 |
/// | `Gear1` | −0.5 | 0.5 | 0.05 | 2 | 0x4F2BF9 |
/// | `Gear2` | −0.45 | 0.45 | 0.05 | 2 | 0x4F2C31 |
/// | `Gear3` | −0.4 | 0.405 | 0.05 | 2 | 0x4F2C69 |
/// | `Gear4` | −0.35 | 0.35 | 0.05 | 2 | 0x4F2CA1 |
/// | `Gear5` | −0.3 | 0.3 | 0.05 | 2 | 0x4F2CD9 |
/// | `Gear6` | −0.25 | 0.25 | 0.05 | 2 | 0x4F2D11 |
/// | `Gear7` | −0.5 | 0.5 | 0.05 | 2 | 0x4F2D49 |
///
/// `Gear3`'s maximum really is 0.405 in the image (0x3ECF5C29), where every other gear's pair is
/// symmetric — left as read.
pub const CAR_SETUP_RANGE: [(f32, f32, f32, usize); 17] = [
    (0.0, 100.0, 1.0, 0),
    (0.0, 100.0, 1.0, 0),
    (30.0, 70.0, 1.0, 2),
    (-20.0, 20.0, 1.0, 2),
    (-30.0, 30.0, 1.0, 2),
    (-5.0, 5.0, 0.1, 2),
    (0.7, 1.5, 0.01, 2),
    (25.0, 45.0, 1.0, 0),
    (25.0, 45.0, 1.0, 0),
    (-0.5, 0.5, 0.05, 2),
    (-0.5, 0.5, 0.05, 2),
    (-0.45, 0.45, 0.05, 2),
    (-0.4, 0.405, 0.05, 2),
    (-0.35, 0.35, 0.05, 2),
    (-0.3, 0.3, 0.05, 2),
    (-0.25, 0.25, 0.05, 2),
    (-0.5, 0.5, 0.05, 2),
];

/// What the car-setup screen **shows** for one of the 17, from the stored float.
///
/// The value is not shown as it is stored: it goes through the accessor's index, which quantises
/// it to the registered step.
///
/// * `FEFloatRangeAccessor::setValue` **0x4B9C10** — `index = (int)((v − min) / step)`, with
///   `fistp` rounding to nearest;
/// * the index setter **0x4BC240** clamps it to `0 ..= count − 1`, and the ctor **0x4B9A40** built
///   `count = (int)((max − min) / step + 0.5)` — so the registered maximum is one step out of
///   reach, which is the original's own arithmetic and is left as read;
/// * `FEFloatRangeAccessor::text` **0x4B9AB0** — `v = index · step + min`, then a zero snap
///   (`−1e−4 < v < 1e−7` becomes `0.0`, 0x4B9AE3…0x4B9AFF against [0x5B4FB0] and [0x5B4FB4]),
///   then `sprintf` with `"%1.0f"`, `"%1.1f"`, `"%1.2f"` or `"%1.3f"` by the registered decimals
///   (the jump table at 0x4B9C00).
///
/// So a default car reads `50.00` for its brake bias and `0.00` for every gear, not `50` and `0`.
pub fn car_setup_text(i: usize, v: f32) -> String {
    let (min, _, step, dec) = CAR_SETUP_RANGE[i];
    let (index, _) = car_setup_index(i, v);
    let out = index as f32 * step + min;
    let out = if out > -1e-4 && out < 1e-7 { 0.0 } else { out };
    format!("{out:.dec$}")
}

/// The accessor's index for one of the 17, and how many entries its list has — the pair the
/// slider's knob is placed from. `count` is the ctor's `(int)((max − min) / step + 0.5)`
/// (0x4B9A40) and `index` is 0x4B9C10's rounding, clamped to `0 ..= count − 1` by 0x4BC240.
pub fn car_setup_index(i: usize, v: f32) -> (i32, i32) {
    let (min, max, step, _) = CAR_SETUP_RANGE[i];
    let count = ((max - min) / step + 0.5) as i32;
    let index = ((v - min) / step).round() as i32;
    (index.clamp(0, (count - 1).max(0)), count)
}

/// The value the set-up accessor reports for index `index` of setting `i`: 0x4B9C40 —
/// `index · step + min` (the x87 product and sum stored once to a float) and the same zero snap
/// as the text (`−1e−4 < v < 1e−7` → 0). This is what 0x4F14B0 copies onto the car for each of the
/// 17 (`FECar+0x6D0 …`). CONFIRMED (RE/notes/layouts.md, "How a set-up value is edited").
pub fn car_setup_value(i: usize, index: i32) -> f32 {
    let (min, _, step, _) = CAR_SETUP_RANGE[i];
    let v = (f64::from(index) * f64::from(step) + f64::from(min)) as f32;
    if v > -1e-4 && v < 1e-7 { 0.0 } else { v }
}

/// What `FECar`'s constructor writes into that block (0x4EED2D…0x4EED80). CONFIRMED.
pub const CAR_SETUP_DEFAULT: [f32; 17] =
    [50.0, 50.0, 50.0, 0.0, 0.0, 0.0, 1.0, 30.0, 30.0, 0.0, 0.0, 0.0, 0.0, 0.0, 0.0, 0.0, 0.0];

fn default_setup() -> [f32; 17] {
    CAR_SETUP_DEFAULT
}

/// The installed-part list `car+0x768` the part-damage getters walk (`nfs_physics::specs::
/// InstalledPart`, `physics.md` §10): one entry per part on the car, in list order, each with
/// its **own** zone mask `part+0x48[10]`, its condition `+0x60` and the damage it carries,
/// `+0x164` — the owned car's saved state when it has one, else the table's (`Car_raceInit`
/// 0x41085F copies `carInfo+0x78 … +0xC4` into each part's `+0x164`; the save keeps the same
/// field). An empty list stays empty: 0x49C4C0 rebuilds `car+0x768` as twenty **zeroed** 0x168-byte
/// records and copies a table record only for each non-zero `.PARTINDEX` id (`loaders.md` §1.3), and a
/// zeroed record has type `+0x26` = 0, which none of the getters' kinds 1…10 matches — so a car
/// with no parts (a traffic car: 16 of the 109 `nfs5.car` records — Eden 1…5 and EAS1…11 — carry no
/// stock list; an owned car always keeps its body part, which the install list does not offer to
/// remove, 0x516751) contributes nothing to the wear sums. (history: `game-history.md` §17.1)
/// (history: `game-history.md` §17.2)
pub fn installed_parts(parts: &[&Part], owned: Option<&OwnedCar>) -> Vec<nfs_physics::specs::InstalledPart> {
    parts
        .iter()
        .map(|p| {
            let state = owned.and_then(|o| o.part_state.iter().find(|(id, _)| *id == p.id).map(|(_, s)| *s)).unwrap_or(p.state as f32);
            nfs_physics::specs::InstalledPart::new(p.kind, p.zone_mask.map(|b| b != 0), p.condition, state)
        })
        .collect()
}

/// The installed-part list a **layout race** (`Game.GameType` 0, 1, 2, 3 — the single race, the
/// Quick Knockout, the series' round, the network race) starts with for a garage car: the ids of
/// `feCar+0x758` go out as `.PARTINDEX` for every game type (0x4EF3F3: `aiStack_e0[k] = **part`
/// precedes the type test), but `.PARTDAMAGE` is each part's `+0x164` only for a type **other**
/// than 0, 1, 2, 3, 9 (`param_5` tests at 0x4EF3E6…0x4EF40C in 0x4EEDA0) — so `Car_raceInit`'s copy
/// into `part+0x164` (0x41085F…0x410886) brings **0** for every part and the owned car's saved wear
/// stays in the garage. `.DAMAGEZONES` is 0 for the same types (0x4EF420…0x4EF445).
pub fn layout_race_parts(parts: &[&Part]) -> Vec<nfs_physics::specs::InstalledPart> {
    parts.iter().map(|p| nfs_physics::specs::InstalledPart::new(p.kind, p.zone_mask.map(|b| b != 0), p.condition, 0.0)).collect()
}

/// **A freshly built `FECar` raced as it is** — what 0x49CB50 folds into the `carSpecs` block of
/// every car of a race that has no garage record behind it: a catalogue car of the single player's
/// launches (career prize car, test drive, QuickRace / Knockout / series round, the command line),
/// every AI opponent, a cop, a traffic car. CONFIRMED (`RE/notes/loaders.md` §1.3, network.md
/// §11.12b):
///
/// * `FECar::init` 0x4EEBA0 ends **unconditionally** in 0x4EE9A0 (call at 0x4EED28), which fills
///   the installed list `+0x758` with a copy of every part on the record's stock list `+0x75C`
///   (the `nfs5.car` record's `+0x3C0` count, `+0x3C2[i]` ids); 0x4EEDA0 streams those ids as
///   `.PARTINDEX` (0x14B, for every kind) and 0x49C4C0 rebuilds `car+0x768` from them, so
///   0x49CB50's parts loop (0x49CC4C…0x49D1E8) walks the **stock** parts — [`CarSpecs::apply_parts`];
/// * the same constructor writes the neutral sliders (0x4EED2D…0x4EED8D: 50, 50, 50, 0, 0, 0, 1.0,
///   30, 30, zeros — [`CAR_SETUP_DEFAULT`]) which 0x4EEDA0 streams for **every** kind (0x4EF179…
///   0x4EF32F carry no kind test), and 0x49CB50 folds them (0x49D290…0x49D62C) — [`CarSpecs::apply_setup`],
///   which is not the identity: a `.sim` whose `+0x11C` is 0.8 comes out with 0.8·(1+2)/3 and
///   `grip ×(0.8+9)·0.1`;
/// * `automatic` is `.TRANSMISSION` 0x221 → `carinfo+0xC`: 0x4EEDA0 writes the gearbox option for
///   every car whose `param_7` is 0, and all its callers (0x4ED174 cop, 0x4ED460 traffic, 0x4EBCBF /
///   0x4EBF06 / 0x4EC3FF opponent, 0x4EBA4D player) pass 0 in that slot.
///
/// The order is 0x49CB50's: parts, then sliders. [`CarSpecs::parts`] gets the stock list at its
/// carried state (the table's own).
pub fn fold_fresh_car(specs: &mut nfs_physics::specs::CarSpecs, stock_ids: &[i16], table: &[Part], family: &str, automatic: bool) {
    fold_fresh_car_with(specs, stock_ids, table, family, &CAR_SETUP_DEFAULT, automatic);
}

/// [`fold_fresh_car`] with the slot's own seventeen sliders instead of the neutral ones (0x49CB50
/// reads them from the slot's record whatever it holds).
pub fn fold_fresh_car_with(specs: &mut nfs_physics::specs::CarSpecs, stock_ids: &[i16], table: &[Part], family: &str, setup: &[f32; 17], automatic: bool) {
    let stock: Vec<&Part> = stock_ids.iter().filter_map(|id| table.iter().find(|p| p.id == *id)).collect();
    specs.apply_parts(&stock, family);
    specs.parts = nfs_physics::specs::stock_parts(stock_ids, table);
    specs.apply_setup(setup, automatic);
}

/// [`installed_parts`] for an owned car: its parts looked up in the table.
pub fn installed_parts_for(tables: &CareerTables, owned: &OwnedCar) -> Vec<nfs_physics::specs::InstalledPart> {
    let parts: Vec<&Part> = owned.parts.iter().filter_map(|id| tables.parts.iter().find(|p| p.id == *id)).collect();
    installed_parts(&parts, Some(owned))
}

/// Where the purchased parts used to be applied. They are applied to the **`carSpecs` block**
/// now, by `CarSpecs::apply_parts` (`RE/notes/loaders.md` §1.3) — which is where 0x49CB50 does it,
/// and which is the only place the `+0xC0` / `+0xC4` factors of the brake, spring, shock, sway-bar,
/// aero and tyre arms can be applied at all: their targets are block fields with no `.sim`
/// counterpart.
/// The player's money in a tournament as **`HWinnings`** (draw 0x436990) prints it, from the race
/// options it reads:
/// * per event slot `k` (0…9), `TOURNAMENTRACEWINNINGS[k]` `[0x657784 + 4k]`
///   (options 0xDF…) and `TOURNAMENTRACESAFEBONUSES[k]` `[0x6577AC + 4k]` (0xE9…): the front end
///   copies the player's prize `+0x84` and bonus `+0x64` of each stored event record
///   (0x504080 / 0x5040F0 with driver 0, 0x4EC93F…0x4ECAA9), and the race end writes this race's
///   into slot `TOURNRACEINDEX [0x657780]` (0x42775F…0x42778B — the bonus 0 unless the car stayed
///   clean). A slot is listed when either is above 0 (0x4369B3…0x4369BD); an empty one is
///   **skipped** (`jle 0x436BA8`, past the counter's `inc` at 0x436B9F), so the rows are numbered
///   1, 2, … as they are listed — the label counter `[esp+0x14]` — not by the slot;
/// * `TOURNBONUSPRIZEMONEY[row]` `[0x657760 + 4·row]` on the last race (`[0x6577D8]`), `row` the
///   player's standings row handed over by 0x436E90 (0x431E1A…0x431E27);
/// * `TOURNPLAYEREARNINGS1 [0x657740]`, the player's total: the front end's sum of prize + bonus
///   over the events done (0x5035E0), this race's added by 0x427660 and the tournament prize by
///   0x431B80;
/// * `TOURNAMENTNUMRACESCOMPLETED [0x6577D4]` (0xF3): the front end's count of events done
///   (0x503370 − 0x504300, 0x4ECAAE…0x4ECAC5), raised by one at the race end (0x427660).
/// One event's finish as the tally 0x503960 reads it: the tournament and event, the finishing order, each driver's
/// time and whether the driver's race was clean ([`Career::standings_page`], [`Career::winnings_after`]).
#[derive(Debug, Clone, Copy)]
pub struct EventFinish<'a> {
    pub t: &'a Tournament,
    pub event: usize,
    pub order: &'a [usize],
    pub times: &'a [i32; 8],
    pub clean: &'a [bool; 8],
}

#[derive(Debug, Clone, Default, PartialEq)]
pub struct Winnings {
    /// `(event number, prize, safe bonus)`
    pub events: Vec<(usize, u32, u32)>,
    pub tournament_bonus: Option<u32>,
    pub total: u32,
    pub completed: usize,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct EventResult {
    /// Player's finishing position, 1-based.
    pub position: u8,
    pub prize: u32,
    pub bonus: u32,
    /// Points per driver: index 0 = player, 1..=7 = tournament opponents in table order.
    pub points: [u8; 8],
    /// Prize + bonus per driver (standings tie-break).
    #[serde(default)]
    pub earned: [u32; 8],
    /// Finishing time per driver in 64 Hz ticks (0 = did not finish).
    #[serde(default)]
    pub times: [i32; 8],
    /// The event record this result fills (`trn + 0x3A0 + event·0xA4`). The events need not be
    /// raced in file order — `Tournament.RemainingTracks`' setter 0x504F00 picks any undone one —
    /// so the slot is kept with the result. `None` (a save written before 2026-09-25) is the
    /// result's position in [`TournamentState::events`].
    #[serde(default)]
    pub event: Option<u8>,
}

impl TournamentState {
    /// The event records this attempt has done, by index — the records whose done byte `+0x30`
    /// is set.
    pub fn done_events(&self) -> Vec<usize> {
        self.events.iter().enumerate().map(|(k, r)| r.event.map_or(k, usize::from)).collect()
    }
}

#[derive(Debug, Clone, Default, Serialize, Deserialize, PartialEq)]
pub struct TournamentState {
    /// Fee paid for the current attempt.
    pub entered: bool,
    pub events: Vec<EventResult>,
    /// Completed (rank ≤ 3) at least once.
    pub completed: bool,
    /// How many times, which is what `trn+0xD3C` counts and what
    /// `Tournament.Tournament(TIMESCOMPLETED)` prints (0x506929).
    #[serde(default)]
    pub completions: u32,
    // (history: `game-history.md` §17.3)
}

/// What one of `repair.lay`'s ten `QUICKFIX` boxes repairs — the fix function 0x50F110 calls for
/// its slot (0x50F27D…0x50F354). See [`Career::repair`].
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum QuickFix {
    /// 0x4F0490, 0x4F04E0, 0x4F0530, 0x4F0580, 0x4F05D0, 0x4F0620, 0x4F06B0, 0x4F0700: the
    /// installed parts of these categories
    Kinds(&'static [u16]),
    /// 0x4F0750, `QUICKFIX.COSMETIC`: the ten body zones and the `"Body"` part
    Body,
    /// 0x4F0830, `QUICKFIX.OVERALL`: every installed part, then the same as `Body`
    Overall,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct Career {
    pub version: u32,
    pub era: Era,
    /// Chronicle year (`0x5DB764`).
    #[serde(default = "default_year")]
    pub year: u16,
    pub money: i64,
    pub garage: Vec<OwnedCar>,
    pub tournaments: BTreeMap<i16, TournamentState>,
    // (history: `game-history.md` §17.4)
    /// Evolution finished (Modern era completed, `0x691E54`).
    #[serde(default)]
    pub evolution_complete: bool,
    /// Factory Driver: result per mission (`fac+0xE8`, 1 = passed), indexed like `nfs5.fac`.
    #[serde(default)]
    pub missions: Vec<i16>,
    /// Per `nfs5.fac` record: its promotion was taken — the record's `+0xC` (the promotion text id,
    /// 3191 / 3342 / 3495 in the shipped table) overwritten with −1 by **0x51AF80**, which
    /// `ACCEPTPRIZECAR` 0x51A6D0 calls on the record the last mission race filed (`[0x69C8F0]`,
    /// [`Self::last_mission`]). The `Missions` module saves and loads the whole table
    /// (0x51A870 / 0x51A760), so the mark rides in the `.sav`. (history: `game-history.md` §17.5)
    #[serde(default)]
    pub prize_taken: Vec<bool>,
    /// Per `nfs5.fac` record: the last attempt's `+0xEA` time (race time `car+0xCD8`, 64 Hz ticks
    /// truncated to 16 bits), `+0xEC` average damage (the ten zone floats summed through 0x5A0F98
    /// and divided by ten) and `+0xEE` smackables hit (`car+0xB60`), stored by 0x51AEF0
    /// (0x51AF2B…0x51AF3E) and zeroed by 0x51B060. The `Missions` module saves and loads the table
    /// with them, **no code reads them** (every `+0xEA / +0xEC / +0xEE` word access of the image was
    /// scanned, 2026-10-02: only 0x51AEF0 / 0x51B060 write them), so they exist for the `.sav`'s
    /// bytes alone. Empty / short = the shipped table's zeros.
    #[serde(default)]
    pub mission_stats: Vec<[i16; 3]>,
    /// **`[0x69C8F0]`** — the `nfs5.fac` record the last mission race filed: 0x51AEF0 (from the
    /// race end 0x4EDF00 at 0x4EE16F) points it at the first record whose `+0xE8` is 0, record 0
    /// when none is (0x51AF09…0x51AF26), and stores the result there. Read only by the promotion
    /// test 0x51AF90, the prize car 0x51B050 and its consumer 0x51AF80. A global, not saved and
    /// never cleared: 0 (no record) until the process races its first mission.
    #[serde(skip)]
    pub last_mission: Option<usize>,
    /// The eligible-car list of each tournament record **as the profile carries it**, by
    /// tournament id: `Tournament`'s loader 0x5029F0 copies the saved table back whole into
    /// `[0x691E68]` and points `[0x691E58]` at it (0x502AC0), and the check 0x504A70 reads the
    /// list `+0x30` (count `+0xDA`) of the record there. A mod profile edits these lists (the 928
    /// mod names its own ids 224…239 in every record it touches). Empty for a career not loaded
    /// from a file, which reads the shipped `nfs5.trn` lists, as the blank career does.
    #[serde(skip)]
    pub saved_eligible: BTreeMap<i16, Vec<i16>>,
    /// The used-car market — the vector at `[0x691B88]`, which the original saves as its
    /// `UsedCarMarket` module (`savegame.md` §4.4). The player's own listings stay in the garage
    /// with an `asking_price`; these are the cars the game generates.
    #[serde(default)]
    pub market: Vec<OwnedCar>,
    /// The player's parts inventory — the vector at **`[0x69A0EC]`**, one `nfs5.prt` record per
    /// part copied **by value** (0x5183C0 `rep movsd`s the 0x168 bytes), so each carries its own
    /// damage `part+0x164`. The parts shop buys into it and sells out of it, `INSTALLPART` moves a
    /// part from it onto a car and `UNINSTALLPART` back (`shop.rs`). The original saves it as the
    /// `PartsMarket` module (0x517A30, `savegame.md` §4.2).
    #[serde(default)]
    pub spares: Vec<crate::shop::SparePart>,
    /// `[0x691DD5]` — the Evolution intro (`careerfirst`) has been shown. `SETTYPECAREERMODE`
    /// 0x510B50 reads it (0x5015B0) to open `tournament` or, the first time, `careerfirst`, and
    /// sets it (0x5015C0) as it opens the latter; the profile's `PlayerInfo` saves it.
    #[serde(default)]
    pub seen_evolution_intro: bool,
    /// `[0x691D94]` — the Factory Driver welcome (`factwelcome`) has been shown: the Factory Driver
    /// screen's constructor 0x5198A0 reads it (0x5015D0 at 0x5198F4) and, when clear, sets it
    /// (0x5015E0 at 0x5198FD) and opens that screen instead of `missionbrief`. `PlayerInfo`'s byte
    /// after `[0x691DD5]` (0x501868).
    #[serde(default)]
    pub seen_factory_welcome: bool,
    /// `[0x691DF5]` — the first-mission text (`factfirst`) has been shown: the same constructor,
    /// when the current mission's record reads 0xBC7 (0x519912), tests it (0x5015F0 at 0x51991A)
    /// and sets it (0x501600 at 0x519923). The byte after `[0x691D94]` (0x501877).
    #[serde(default)]
    pub seen_first_mission: bool,
    /// `[0x691D98]`, the eight custom paint colours of the colour editor, `0xAARRGGBB`, 0 = slot
    /// unused — getter 0x5019B0, setter 0x5019C0, count 0x5019D0; `PlayerInfo`'s last 32 bytes
    /// (`rep movsd` of 8 at 0x501888). Zeroed by the new-career reset (0x501405).
    #[serde(default)]
    pub custom_colours: [u32; 8],
}

fn default_year() -> u16 {
    1950
}

impl Default for Career {
    fn default() -> Self {
        Self { version: SAVE_VERSION, era: Era::Classic, year: 1950, money: STARTING_MONEY, garage: Vec::new(), tournaments: BTreeMap::new(), evolution_complete: false, missions: Vec::new(), prize_taken: Vec::new(), mission_stats: Vec::new(), last_mission: None, saved_eligible: BTreeMap::new(), market: Vec::new(), spares: Vec::new(), seen_evolution_intro: false, seen_factory_welcome: false, seen_first_mission: false, custom_colours: [0; 8] }
    }
}

/// Availability of one tournament for the current career state.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Availability {
    Open,
    /// Era finale record: never listed as a tournament.
    Locked,
    Completed,
}

/// Result of a recorded event, for the UI.
#[derive(Debug, Clone, PartialEq)]
pub struct EventOutcome {
    pub result: EventResult,
    /// Set when this event finished the tournament.
    pub final_rank: Option<u8>,
    pub tournament_prize: u32,
    /// Rank > 3: the tournament was reset.
    pub reset: bool,
    pub era_advanced: bool,
}

impl Career {
    /// Where the port's retired JSON career (`career.json`) lived until 2026-10-01: beside the
    /// profiles when `NFS5_SAVE_DIR` is set, else in the port's data directory. Read once by the
    /// migration ([`crate::save::migrate_legacy_json`]) and never written again — the career is
    /// the profile's `.sav`, as in the original.
    pub fn legacy_json_path() -> PathBuf {
        if crate::config::save_root_override().is_some() {
            return crate::save::save_dir().join("career.json");
        }
        crate::config::save_root().join("career.json")
    }

    /// Read a retired port JSON career: the career itself and the one key the `.sav` stores in
    /// another shape, the accepted promotion stages (`promotions_accepted`, now
    /// [`Self::prize_taken`]). Keys of fields that are gone (`final_rank`, `prize`,
    /// `failed_attempts`, `eras_completed`, `finale`) are ignored.
    pub fn read_legacy_json(path: &Path) -> Result<(Self, Vec<i16>), CareerError> {
        #[derive(Deserialize)]
        struct Promotions {
            #[serde(default)]
            promotions_accepted: Vec<i16>,
        }
        let data = std::fs::read(path).map_err(|source| CareerError::Io { path: path.to_path_buf(), source })?;
        let c: Career = serde_json::from_slice(&data).map_err(|source| CareerError::Json { path: path.to_path_buf(), source })?;
        if c.version > SAVE_VERSION {
            return Err(CareerError::SaveVersion { found: c.version, supported: SAVE_VERSION });
        }
        let p: Promotions = serde_json::from_slice(&data).map_err(|source| CareerError::Json { path: path.to_path_buf(), source })?;
        Ok((c, p.promotions_accepted))
    }

    /// An accepted stage of the retired JSON as the record mark the original keeps
    /// ([`Self::prize_taken`]): the record whose race finished the stage — 0x51AE80 / 0x51AEF0
    /// race the records in table order (the first whose `+0xE8` is 0), so that is the stage's
    /// last record. Port-only (migration). True when a mark was added.
    pub fn fold_accepted_stages(&mut self, tables: &CareerTables, stages: &[i16]) -> bool {
        let mut changed = false;
        for &stage in stages {
            let Some(r) = tables.missions.iter().rposition(|m| m.stage == stage) else { continue };
            if self.prize_taken.len() < tables.missions.len() {
                self.prize_taken.resize(tables.missions.len(), false);
            }
            changed |= !self.prize_taken[r];
            self.prize_taken[r] = true;
        }
        changed
    }

    /// Bring a career loaded from an older port save up to [`SAVE_VERSION`]: a version-1 career's
    /// cars, garage and market, get their stock lists ([`OwnedCar::adopt_implicit_stock`]).
    /// Port-only bookkeeping; the original's own saves carry both lists.
    pub fn upgrade(&mut self, tables: &CareerTables) {
        if self.version < 2 {
            for car in self.garage.iter_mut().chain(self.market.iter_mut()) {
                car.adopt_implicit_stock(tables);
                car.damage_pct = car_damage_pct(tables, car);
            }
        }
        self.version = SAVE_VERSION;
    }

    pub fn state(&self, id: i16) -> TournamentState {
        self.tournaments.get(&id).cloned().unwrap_or_default()
    }

    /// **0x504800** — the highest **completed** era: each of 0x209 / 0x20A / 0x20B in turn is
    /// taken when every record of it that is not hidden (`+0xE4 != 2`) has `+0xD3C != 0`
    /// (0x504824…0x5048C2), each era tested on its own, a later one overriding. What the
    /// end-of-era screens key on — the finale's lines (0x50637E / 0x5063D3), its map pack
    /// (0x506439), `PrizeCars.Car` (0x502550…), the show's music and movie (0x4FD4F0) — so
    /// after the Classic era's last tournament they name the **Classic** finale, while
    /// `[0x691E50]` (`era`) has already moved on. `None` when no era is complete: the original
    /// then answers the stack word its `push ecx` left (0x504800, `[esp+0x10]` at 0x50484A) —
    /// not an era id in practice, so 0x504990 falls to its first record ([`CareerTables::finale_record`]).
    /// (history: `game-history.md` §17.6)
    pub fn completed_era(&self, tables: &CareerTables) -> Option<Era> {
        let done = |e: Era| tables.tournaments.iter().filter(|t| t.kind == TournamentKind::Era(e) && !t.is_hidden()).all(|t| self.state(t.id).completed);
        [Era::Modern, Era::Golden, Era::Classic].into_iter().find(|e| done(*e))
    }

    pub fn availability(&self, _tables: &CareerTables, t: &Tournament) -> Availability {
        if t.is_hidden() {
            return Availability::Locked;
        }
        if self.state(t.id).completed {
            return Availability::Completed;
        }
        Availability::Open
    }

    /// Owned cars eligible for `t` (garage indices).
    /// **0x501AD0** — `OwnedCars.Car`'s list `[0x691DFC]` (its vector getter 0x501AC0): the
    /// garage `[0x691DF8]` in order, except that when `Game.GameType` is 4 (the Evolution,
    /// 0x501B80) a car whose record's first model year `+0x1F8` (signed word, 0x501B91) is later
    /// than the chronicle year 0x5032C0 is left out (`cmp esi, eax / jg`, 0x501B9D) — a Factory
    /// Driver prize car does not show in 1950. Garage indices. The list is rebuilt by 0x4F3E40
    /// (0x4F42E4: SETTYPE*, the profile load, the race end) and by the garage's own changes
    /// (0x501F22 buy, 0x502170 used buy, 0x50225D sale, 0x5022EB award, …); the port derives it
    /// when read, from the same two inputs.
    pub fn owned_list(&self, tables: &CareerTables, evolution: bool) -> Vec<usize> {
        self.garage
            .iter()
            .enumerate()
            .filter(|(_, o)| !evolution || o.record(tables).is_none_or(|c| c.year as i16 as i32 <= i32::from(self.year)))
            .map(|(i, _)| i)
            .collect()
    }

    /// The ids tournament `t` admits — **0x504A70**: the list `+0x30` (count `+0xDA`) of the
    /// tournament's record in the live table `[0x691E58]`, the profile's own once one is loaded
    /// ([`Career::saved_eligible`]), else the shipped `nfs5.trn`'s.
    pub fn eligible_ids<'a>(&'a self, t: &'a Tournament) -> &'a [i16] {
        self.saved_eligible.get(&t.id).map_or(&t.eligible_cars, |v| v)
    }

    /// The garage cars 0x504A70 lets into `t`: the car object's record's id (`word [rec]`,
    /// 0x4D5A21) found in the list — a mod car under a donor's id enters what the donor enters,
    /// one under an id of its own what the profile's table names it in.
    pub fn eligible_garage(&self, t: &Tournament) -> Vec<usize> {
        let ids = self.eligible_ids(t);
        self.garage.iter().enumerate().filter(|(_, c)| ids.contains(&(c.car_id as i16))).map(|(i, _)| i).collect()
    }

    /// Catalogue cars eligible for `t` that the dealer lists this year (0x4F4240).
    pub fn eligible_catalog<'a>(&self, tables: &'a CareerTables, t: &Tournament) -> Vec<&'a CarCatalogEntry> {
        self.eligible_ids(t).iter().filter_map(|id| tables.car(*id as u16)).filter(|c| !c.sim.is_empty() && self.dealer_lists(c)).collect()
    }

    // ---- Factory Driver (`RE/notes/skill-tests.md` §12) ----

    /// Index of the current mission: the first record without a pass.
    pub fn current_mission(&self, tables: &CareerTables) -> Option<usize> {
        (0..tables.missions.len()).find(|i| self.missions.get(*i).copied().unwrap_or(0) != 1)
    }

    /// Store the result of mission `idx` (a failed mission stays current) — **0x51AEF0**, from the
    /// race end 0x4EDF00 (0x4EE16F): the record becomes `[0x69C8F0]` ([`Self::last_mission`]) and
    /// takes the result `[0x657834]` at `+0xE8` (0x51AF45). Returns the record's stage when the
    /// promotion test 0x51AF90 now answers yes ([`Self::promotion_due`]).
    pub fn record_mission(&mut self, tables: &CareerTables, idx: usize, passed: bool) -> Option<i16> {
        if self.missions.len() < tables.missions.len() {
            self.missions.resize(tables.missions.len(), 0);
        }
        self.missions[idx] = passed as i16;
        self.last_mission = Some(idx);
        self.promotion_due(tables).map(|m| m.stage)
    }

    /// **0x51AEF0**'s three stores into the record it filed (0x51AF2B…0x51AF3E): `+0xEA` time,
    /// `+0xEC` average damage, `+0xEE` smackables. Nothing reads them back (see
    /// [`Self::mission_stats`]); they ride in the `.sav`'s `Missions` image.
    pub fn set_mission_stats(&mut self, tables: &CareerTables, idx: usize, stats: [i16; 3]) {
        if self.mission_stats.len() < tables.missions.len() {
            self.mission_stats.resize(tables.missions.len(), [0; 3]);
        }
        if let Some(s) = self.mission_stats.get_mut(idx) {
            *s = stats;
        }
    }

    /// The race-end values 0x4EE12A…0x4EE16F hand 0x51AEF0 as `(+0xEA, +0xEC, +0xEE)`: the time's low
    /// 16 bits, the damage zones accumulated one by one through the float-to-int conversion 0x5A0F98
    /// (`acc = ftol(acc + zone)`, truncating) and divided by ten with the signed `imul 0x66666667`
    /// quotient (truncating toward zero), and the smackable count's low 16 bits.
    pub fn mission_stats_of(time_ticks: u64, zones: &[f32; 10], smackables: usize) -> [i16; 3] {
        let mut acc: i32 = 0;
        for z in zones {
            acc = (acc as f32 + z) as i32;
        }
        [time_ticks as u16 as i16, (acc / 10) as i16, smackables as u16 as i16]
    }

    /// **0x51AF90** — the promotion test the front end's way back from a type-9 race makes
    /// (0x4D4CA6): with `R = [0x69C8F0]`, the record the race filed (none → no, 0x51AF9B), find
    /// the first record whose `+0xE8` is 0 (0x51AFBC…0x51AFCB); when there is one and its stage
    /// `+8` equals R's (0x51AFF4) — the stage is not finished — no; otherwise (a stage just
    /// finished, or every record passed) yes unless R's `+0xC` is −1 (0x51AFCD / 0x51AFFA), the mark
    /// 0x51AF80 leaves once R's prize was taken. So the offer belongs to the race that finished the
    /// stage and to no later one; the record answers with its own promotion text `+0xC` and prize
    /// car `+0x10` (0x51B050). (history: `game-history.md` §17.18)
    pub fn promotion_due<'a>(&self, tables: &'a CareerTables) -> Option<&'a Mission> {
        let r = self.last_mission?;
        let rec = tables.missions.get(r)?;
        let undone = (0..tables.missions.len()).find(|i| self.missions.get(*i).copied().unwrap_or(0) == 0);
        if undone.is_some_and(|u| tables.missions[u].stage == rec.stage) {
            return None;
        }
        (!self.prize_taken.get(r).copied().unwrap_or(false)).then_some(rec)
    }

    /// **`ACCEPTPRIZECAR` 0x51A6D0**: R's prize car (0x51B050 = `R+0x10`) joins the garage through
    /// AddOwnedCar 0x502270 (purchase price 0), then 0x51AF80 sets `R+0xC` to −1. The handler tests
    /// nothing — only the `factoryvictory` screen, which the promotion test opens, carries it; the
    /// port's text menu calls it after [`Self::promotion_due`]. `None` when no mission was raced
    /// in this process (`[0x69C8F0]` still 0).
    pub fn accept_promotion(&mut self, tables: &CareerTables) -> Option<u16> {
        let r = self.last_mission?;
        let id = tables.missions.get(r)?.prize_car as u16;
        let car = tables.car_or_first(id).map_or(id, |c| c.id);
        self.garage.push(OwnedCar::construct(tables, car, 0, 0));
        if self.prize_taken.len() < tables.missions.len() {
            self.prize_taken.resize(tables.missions.len(), false);
        }
        self.prize_taken[r] = true;
        Some(car)
    }

    /// Points standings for `t`: `(driver index, points, money, time)` sorted best first.
    pub fn standings(&self, t: &Tournament) -> Vec<(usize, u32, u32, i32)> {
        standings_of(&self.state(t.id).events, t.time_ranked())
    }
}

/// Mileage score of a listed car — `0x4F7E90`'s four tables, picked by the model's age
/// (≤ 10, ≤ 20, ≤ 30, older: 0x5B7C88, 0x5B7CB8, 0x5B7CE8, 0x5B7D18). Each is `(lo, hi, score)`
/// matched `lo <= km <= hi`; **a mileage in none of the bands scores 0** — the tables jump from
/// 5000 to 10000 / 15000 / 20000 km for the three older ages. CONFIRMED.
fn mileage_score(age: i64, km: u32) -> i64 {
    const TABLES: [[(i64, i64, i64); 4]; 4] = [
        [(0, 500, 3), (501, 2000, 2), (2001, 5000, 1), (5001, 1_000_000, -1)],
        [(0, 500, 4), (501, 2000, 3), (2001, 5000, 2), (10000, 1_000_000, -1)],
        [(0, 500, 8), (501, 2000, 6), (2001, 5000, 4), (15000, 1_000_000, -1)],
        [(0, 500, 15), (501, 2000, 10), (2001, 5000, 5), (20000, 1_000_000, -1)],
    ];
    let t = match age {
        a if a <= 10 => &TABLES[0],
        a if a <= 20 => &TABLES[1],
        a if a <= 30 => &TABLES[2],
        _ => &TABLES[3],
    };
    let km = km as i64;
    t.iter().rev().find(|(lo, hi, _)| (*lo..=*hi).contains(&km)).map_or(0, |(_, _, v)| *v)
}

/// `0x5B7D88`: `(lo, hi, pct, immediate)`. The 90…95 and 95…99 bands overlap at 95 and the
/// loop keeps the **last** match. CONFIRMED.
const OFFER_BRACKETS: [(i64, i64, i64, bool); 7] = [
    (0, 83, 20, true),
    (84, 89, 40, true),
    (90, 95, 60, true),
    (95, 99, 80, true),
    (100, 104, 80, false),
    (105, 109, 90, false),
    (110, 1_000_000, 100, false),
];

/// What `0x4F7E90` decided for one car.
enum Offer {
    None,
    /// an offer made at once (the flag-1 brackets)
    Now(u32),
    /// the roll succeeded: the player's car is offered its asking price, a market car is sold
    Taken(u32),
}

/// Aged value of an installed part (`0x518220`): price × (1 + Σ yearly increments) × condition.
/// The yearly increment table `0x5BA4A4` was not transcribed — 0 % per year is used (MEDIUM).
/// Per-year appreciation of a part, in per cent — the 62-entry table at **0x5BA4A4** in the
/// shipped `nfs5.exe`, summed over the part's age (0x518880 / 0x518900). CONFIRMED (data).
pub const PART_AGE_PCT: [u32; 62] = [
    1, 2, 2, 2, 2, 3, 4, 5, 4, 5, 6, 7, 8, 12, 4, 5, 4, 2, 3, 2, 3, 4, 3, 5, 6, 7, 2, 4, 5, 8, 9, 2, 5, 4, 6, 3, 7, 4, 7, 6, 6, 4, 7,
    3, 6, 8, 3, 4, 5, 2, 4, 3, 4, 2, 5, 2, 1, 3, 7, 5, 4, 3,
];

/// `price + price·Σ PART_AGE_PCT[0..age] / 100` — what a part is worth before its condition is
/// taken off (0x518900, first half). CONFIRMED.
/// How many cars the player may own: both purchases — the dealer's at 0x501D8C and the used-car
/// lot's at 0x501FD0 — test the owned list's byte length against **0x140** (80 pointers) after
/// the money check and refuse with `FEStrings` 61, "you cannot purchase more than 80 cars".
/// CONFIRMED.
pub const MAX_OWNED_CARS: usize = 80;

/// How many cars the used-car market holds before the oldest generated one is dropped —
/// `0x4F8171` compares the list length against **0x19**.
pub const USED_CAR_MARKET_MAX: usize = 25;

/// `0x5B7A10`, indexed by a model's age in years (0…60). See [`Career::refresh_market`]: the entry
/// is the chance in sixtieths of the model **not** being offered.
pub const USED_CAR_RARITY: [u32; 61] = [
    5, 10, 15, 20, 25, 35, 50, 70, 80, 80, 70, 50, 40, 30, 20, 10, 5, 5, 5, 5, 5, 5, 5, 5, 5, 5, 5, 5, 5, 5,
    5, 5, 5, 5, 5, 5, 5, 5, 5, 5, 5, 5, 5, 5, 5, 5, 5, 5, 5, 5, 5, 5, 5, 4, 4, 4, 3, 3, 3, 2, 2,
];

/// One of the used-car generator's weighted draws: `(roll_lo, roll_hi, min, max)`. `rand() % 100`
/// picks the band and the value is `min + rand() % (max - min)` — **`max` exclusive** — or exactly
/// `min` when the two are equal (0x4F866C's `sub`/`jne`). The original's loop does not stop at the
/// first match; the bands do not overlap, so the last one to match is the only one.
pub type Band = (i32, i32, i32, i32);

/// `0x5B7B08`: what share of the parts that fit go on a market car.
pub const USED_PART_PCT: [Band; 4] = [(0, 5, 0, 0), (6, 45, 1, 10), (46, 75, 11, 20), (76, 100, 21, 50)];
/// `0x5B7B88`: how worn a market car's body zone or part is, in per cent.
pub const USED_WEAR: [Band; 4] = [(0, 5, 0, 0), (6, 20, 1, 20), (21, 80, 20, 40), (81, 100, 40, 100)];
/// `0x5B7B48`: the odometer.
pub const USED_MILEAGE: [Band; 4] = [(0, 5, 0, 0), (6, 20, 2000, 15000), (21, 80, 15000, 25000), (81, 100, 25000, 100000)];
/// `0x5B7BC8`: the win count.
pub const USED_WINS: [Band; 4] = [(0, 5, 0, 0), (6, 20, 1, 2), (21, 80, 3, 10), (81, 100, 11, 50)];

/// A market car's appearance — what `0x4F82C0` hands `FECar::init` 0x4EEBA0 as `(ExtColour,
/// IntColour, S1Colour, S2Colour, PackageNum, DecalNum)` (0x4F8483…0x4F8490; `savegame.md` §4.7a),
/// returned as the port's rows: the paint set and the [`Trim`].
///
/// ```text
/// 0x4F82EA  k = rand % rec+0x3E6                  ; one paint set gives all three body colours:
///           ext = rec[0x3EC + 16k], s1 = rec[0x3F0 + 16k], s2 = rec[0x3F4 + 16k]
/// 0x4F83B8  j = rand % rec+0x528                  ; the interior, drawn on its own:
///           int = rec[0x530 + 16j]
/// 0x4F840D  crt_rand() % 100 > 50  →  PackageNum = crt_rand() % [0x6115F8], else 0
/// 0x4F8440  crt_rand() % 100 > 80  →  DecalNum   = crt_rand() % 100 − 1,    else −1
/// ```
///
/// So the stripes are **the exterior's own set's** — the rows `k`, `k` — not paint set 0's as a
/// car bought from the dealer has (0x501CF0); the package is 0…7 about one time in two (49 in
/// 100) and a race number −1…98 about one time in five (19 in 100). A record with no paint sets
/// or no interiors would keep `0xFFFF0000` / `0xFFFFFFFF` colours (0x4F82CA, 0x4F82DC), which rows
/// cannot say; every `nfs5.car` record has at least one of each, so the port gives row 0.
///
/// **Two generators** (0x4F82EA / 0x4F83B8 call 0x538040, 0x4F840D / 0x4F8429 / 0x4F8440 / 0x4F8452
/// call 0x5A17C9 — read to the instruction): `k` and `j` come from the front end's 0x538040
/// (`rand`, `opponents::FeRng`), the four rolls from the CRT's `rand()` 0x5A17C9 (`crt`, the C
/// runtime's shared state, `layout::glints::crt_rand`).
pub fn used_car_trim(paint_sets: usize, interiors: usize, package_count: u32, rand: &mut impl FnMut() -> u32, crt: &mut impl FnMut() -> u32) -> (u8, Trim) {
    let set = if paint_sets > 0 { (rand() as usize % paint_sets) as u8 } else { 0 };
    let interior = if interiors > 0 { (rand() as usize % interiors) as u8 } else { 0 };
    // 0x4F8429 divides by `[0x6115F8]` unguarded; a missing `packages.ini` leaves it 0
    let package = if crt() % 100 > 50 { crt().checked_rem(package_count).unwrap_or(0) as u8 } else { 0 };
    let decal = if crt() % 100 > 80 { (crt() % 100) as i8 - 1 } else { -1 };
    (set, Trim { interior, stripe1: set, stripe2: set, package, decal })
}

/// `packages.ini`'s `[header] count` in `dir` — 0x443A60's read of `[0x6115F8]` (see
/// [`CareerTables::package_count`]): the key's value, 1 when the section lacks it, 0 when there is
/// no file or no `[header]` (0x443A5C / 0x443A76 jump past the store).
pub fn package_count(dir: &Path) -> u32 {
    let Some(text) = GamePaths::find_file(dir, "packages.ini").and_then(|p| std::fs::read_to_string(p).ok()) else { return 0 };
    let ini = nfs_formats::ini::Ini::parse(&text);
    // 0x523AD0: `atoi` of the value, or the default 1 the caller pushes (0x443A7C)
    ini.section("header").map_or(0, |h| h.get("count").map_or(1, |v| v.trim().parse::<i64>().unwrap_or(0).max(0) as u32))
}

/// The tail of **0x4F8590**, 0x4F8C69…0x4F8DCB: a market car's wear, drawn after its parts.
///
/// ```text
/// 0x4F8C7F…0x4F8CE9  ten times: zone k (FECar+0x6A8+4k) = band(0x5B7B88); sum += zone (f32)
/// 0x4F8CEF…0x4F8D06  body = sum · 0.1f (0x5B49B4)
/// 0x4F8D10…0x4F8DC5  each installed part in order: category 10 named "Body" (0x5DA748)
///                    takes `body` with no draw; any other takes band(0x5B7B88) (0x4F8DAF)
/// ```
///
/// A band draw is [`weighted_band`]'s: `rand() % 100` picks the band, and a second `rand()`
/// the value inside it.
pub fn wear_used_car(tables: &CareerTables, car: &mut OwnedCar, rand: &mut impl FnMut() -> u32) {
    let mut sum = 0.0f32;
    for z in car.damage.iter_mut() {
        *z = weighted_band(&USED_WEAR, rand) as f32;
        sum += *z;
    }
    let body = (sum as f64 * 0.1f32 as f64) as f32;
    for (id, state) in car.part_state.iter_mut() {
        let is_body = tables.parts.iter().find(|p| p.id == *id).is_some_and(is_body_part);
        *state = if is_body { body } else { weighted_band(&USED_WEAR, rand) as f32 };
    }
}

pub fn weighted_band(bands: &[Band], rand: &mut impl FnMut() -> u32) -> i32 {
    let roll = (rand() % 100) as i32;
    let mut out = 0;
    for &(lo, hi, min, max) in bands {
        if roll >= lo && roll <= hi {
            out = if max == min { min } else { min + (rand() % (max - min) as u32) as i32 };
        }
    }
    out
}

pub fn part_aged_price(p: &Part, year: u16) -> i64 {
    let age = (year as i64 - p.year as i64).max(0) as usize;
    let sum: u32 = PART_AGE_PCT.iter().take(age).sum();
    let price = p.price as i64;
    price + price * sum as i64 / 100
}

/// What it costs to repair one installed part (`0x518880`, CONFIRMED): the aged price times the
/// part's damage doubled, over a hundred. `0x5188BC` multiplies `part+0x164` by the 2.0 at
/// 0x5BA4A0 and truncates it (`0x5A0F98`), `0x5188E2` multiplies that into the aged price and
/// 0x5188ED divides by a hundred.
///
/// The damage screens sum it over the installed parts of one category — `0x4EFBC0` does category 1
/// — and `OVERALLDAMAGECOST` over all of them (0x4EFF80). Each is printed through 0x4DBF80's
/// thousands commas.
pub fn part_repair_cost(p: &Part, year: u16, state: f32) -> i64 {
    part_aged_price(p, year) * (2.0 * state) as i64 / 100
}

/// What an installed part adds to its car's value — **`0x518220`**, the function `0x4F8E50` calls for
/// every part on the car (0x4F8F6D). CONFIRMED, read 2026-09-23:
///
/// ```text
/// aged  = price + price·Σ PART_AGE_PCT[0..age] / 100            ; 0x51822C…0x51827F, age = year − part+0x46
/// c     = min(_ftol(2.0·state + 20.0), 100), negatives → 0       ; 0x51825C…0x5182A0
/// value = (100 − c)·aged / 100                                   ; 0x5182A2…0x5182BA
/// ```
///
/// `state` is `part+0x164`, the damage the part carries, so an undamaged part is worth **80 %** of
/// its aged price and one at 40 damage nothing. The port used to call this through `0x518900`'s
/// formula (`price·sum/100 − (100 − c)·aged/100 + price`), the complementary share — 20 % for an
/// undamaged part, rising with damage. `0x518900` is a different function — the advanced repair
/// screen's **replace** cost, `aged − this` (0x5171C5, 0x5175F8; [`crate::shop::part_replace_cost`]).
/// (history: `game-history.md` §17.19)
pub(crate) fn part_resale(p: &Part, year: u16, state: f32) -> i64 {
    part_resale_from(part_aged_price(p, year), state)
}

/// **0x49C350** — the order every parts list keeps: category `+0x26` (signed word, `jge`), then
/// the base price `+0x5C` (`setl`), then the id `+0` (signed word, `setl`). CONFIRMED.
pub fn part_less(a: &Part, b: &Part) -> bool {
    let (ka, kb) = (a.kind as i16, b.kind as i16);
    if ka != kb {
        return ka < kb;
    }
    if a.price != b.price {
        return (a.price as i32) < (b.price as i32);
    }
    a.id < b.id
}

/// A part that is the car's **body** — category 10 with the type name `"Body"` (the string at
/// 0x5DA748). The shop never lists one (0x517DB3, 0x518BE9) and the repair screen's accept knows
/// it by it (0x4F0400).
pub fn is_body_part(p: &Part) -> bool {
    p.kind == 10 && p.kind_name == "Body"
}

/// [`part_resale`] given the aged price.
fn part_resale_from(aged: i64, state: f32) -> i64 {
    let c = ((2.0f32 * state + 20.0) as i64).clamp(0, 100);
    (100 - c) * aged / 100
}

/// A car's damage figure — **`0x4EF960`**, read 2026-09-23, CONFIRMED. It is not the body zones'
/// mean: it averages the damage `part+0x164` of the **installed** parts (`car+0x758`) by part type,
///
/// ```text
/// M_k   = mean of part+0x164 over installed parts with type (+0x26) k, 0 when there is none
///         (0x4EF580 for k = 1, 2, 3, 7; the same loop inlined for 4, 5, 6, 8, 9, 10)
/// value = (M1 + M2 + M3 + M4 + M5 + (M6 + M7)·0.5 + M8 + M9 + M10) · (1/9)f   ; 0x4EFB82…0x4EFBB1
/// ```
///
/// Each `M_k` is stored as an `f32`; the sum runs on the x87. A new car's installed list holds
/// copies of its stock parts — the FE car constructor 0x4EEBA0 clears `+0x758` (0x4EEC86…) and
/// then 0x4EE9A0 fills it (0x4EED28, `controls.md` §4.169.6; this said "empty" until 2026-09-25)
/// — whose `+0x164` is the table's 0.0, so a new car reads **0 %** however dented its body is;
/// the port's `owned.parts` holds those copies too since 2026-09-25 ([`OwnedCar::fit_stock`]).
/// The value is what `0x4F8E50` and `0x4F7E90` truncate into their damage bands.
/// The result is the x87 value (53-bit, MSVC's precision control) that the callers hand straight
/// to `_ftol` — an `f64` here, never rounded to `f32` on the way. (history: `game-history.md` §17.20)
pub fn car_damage_pct(tables: &CareerTables, owned: &OwnedCar) -> f64 {
    let parts: Vec<(u16, f32)> = owned
        .parts
        .iter()
        .filter_map(|id| tables.parts.iter().find(|p| p.id == *id))
        .map(|p| (p.kind, owned.part_state.iter().find(|(id, _)| *id == p.id).map(|(_, s)| *s).unwrap_or(p.state as f32)))
        .collect();
    damage_pct_from(&parts)
}

/// [`car_damage_pct`] over `(part type, part+0x164)` pairs.
fn damage_pct_from(parts: &[(u16, f32)]) -> f64 {
    let mean = |kind: u16| -> f64 {
        let v: Vec<f64> = parts.iter().filter(|(k, _)| *k == kind).map(|(_, s)| *s as f64).collect();
        let sum: f64 = v.iter().sum();
        (if v.len() > 1 { sum / v.len() as f64 } else { sum }) as f32 as f64
    };
    let total = mean(1) + mean(2) + mean(3) + mean(4) + mean(5) + (mean(6) + mean(7)) * 0.5 + mean(8) + mean(9) + mean(10);
    total * (1.0f32 / 9.0) as f64
}

/// `0x4F8E50`'s arithmetic, given the installed parts' total (see [`Career::value_of`]).
pub fn car_value_from(price: u32, curve_pct: f32, mileage: u32, damage_pct: f64, wins: u32, parts: i64) -> i64 {
    const MILEAGE: [(i64, i64, i64); 5] = [(0, 5000, 0), (5001, 10000, -10), (10001, 15000, -15), (15001, 20000, -25), (20001, 1_000_000, -30)];
    const DAMAGE: [(i64, i64, i64); 5] = [(0, 5, -1), (6, 10, -6), (11, 15, -11), (16, 25, -16), (26, 100, -26)];
    let base = (price as f64 * curve_pct as f64 * 0.01) as i64;
    let mileage = mileage as i64;
    let m = MILEAGE.iter().find(|(lo, hi, _)| (*lo..=*hi).contains(&mileage)).map_or(0, |(_, _, p)| p * base / -100);
    let dmg = damage_pct as i64;
    let d = DAMAGE.iter().find(|(lo, hi, _)| (*lo..=*hi).contains(&dmg)).map_or(0, |(_, _, p)| p * base / 100);
    let w = wins as i64 * base / 100;
    let value = base + m + d + w + parts;
    let floor = base as f64 * 0.05f32 as f64;
    if (value as f64) < floor { floor as i64 } else { value }
}

/// The body-damage total the tournament bonus is judged on: the ten zones `car+0x4E4..` summed
/// into an integer **truncating after every add** — `fild [acc] / fadd [zone] / call _ftol`, at
/// 0x426AEF…0x426B08 for the start and 0x4276E0…0x4276FB for the finish. The x87 runs at MSVC's
/// 53-bit precision, so the add is an `f64` one. CONFIRMED.
pub fn damage_sum(zones: &[f32; 10]) -> i32 {
    zones.iter().fold(0i32, |acc, z| (acc as f64 + *z as f64) as i32)
}

/// Whether a car raced **clean** — no new body damage between the start and the finish.
///
/// `0x426A80(0)`, the HUD's race-start arm, stores [`damage_sum`] of every racer at
/// `[0x60C9C8 + i·4]` and clears each result record's `+0x1EC` byte (0x426AD6, 0x426B0F). In a
/// tournament race (`[0x6573E8] == 4`, 0x426C36) the finish arm calls 0x427660, which sums the
/// finishing zones — `car+0xC98`, which 0x416AC0 copies from `car+0x4E4` — and when that total is
/// **greater** than the start total sets `car+0xCC0 = 1` (0x4276FD `jle` skip, 0x427708). The flag
/// reaches the result record as `+0x1EC`, and `0x503960` pays the event bonus only when it is
/// clear. A car carrying garage damage into the race is judged against that, not against zero.
/// CONFIRMED.
pub fn clean_race(start: i32, finish: &[f32; 10]) -> bool {
    damage_sum(finish) <= start
}

/// Standings `0x503660` / sort `0x502880`: points desc, money earned desc, total time asc; time-ranked
/// club events: time asc, money asc. CONFIRMED — the sort is a bubble pass over 16-byte rows
/// `{points, Σtime, Σmoney, idx}` that swaps only on a strict compare (0x50290F…0x50291E for points,
/// 0x5028C4…0x5028D0 for time), so it is stable, and it has **no special case for a zero time**:
/// every racer arrives with one, because 0x416AC0 projects a time for any car still racing.
fn standings_of(events: &[EventResult], time_ranked: bool) -> Vec<(usize, u32, u32, i32)> {
    let mut rows: Vec<(usize, u32, u32, i32)> = (0..8).map(|d| (d, 0u32, 0u32, 0i32)).collect();
    for e in events {
        for d in 0..8 {
            rows[d].1 += e.points[d] as u32;
            rows[d].2 += e.earned[d];
            // the totals are signed dwords (the sort's `jl` / `jg`, 0x5028C6 / 0x50290F)
            rows[d].3 = rows[d].3.wrapping_add(e.times[d]);
        }
    }
    if time_ranked {
        rows.sort_by(|a, b| a.3.cmp(&b.3).then(a.2.cmp(&b.2)));
    } else {
        rows.sort_by(|a, b| b.1.cmp(&a.1).then(b.2.cmp(&a.2)).then(a.3.cmp(&b.3)));
    }
    rows
}

#[cfg(test)]
mod tests;
