//! Evolution-mode screen: era, money, tournaments, garage / dealer, and the bridge between the
//! career tables (`nfs_game::career`) and a race started by the app.
//!
//! Rules and hypotheses are documented in `nfs_game::career`; this file only presents them.

use nfs_assets::GamePaths;
use nfs_formats::career::{ConeRule, Mission, Part, Tournament};
use nfs_formats::fedata::CarCatalogEntry;
use nfs_game::career::{Availability, Career, CareerError, CareerTables};
use nfs_game::save::Profile;
use nfs_game::text::BitmapFont;
use nfs_renderer::Sprite;
use std::path::{Path, PathBuf};
mod missions;
mod garage;
mod events;
mod text_view;

/// One opponent of a career event, resolved from the tournament record.
#[derive(Debug, Clone)]
pub struct CareerOpponent {
    pub car: CarCatalogEntry,
    pub paint: [u8; 3],
    pub name: String,
    /// Event difficulty (`event+0x2C`) and the driver's (mean, range) skill pairs (`nfs5.per`).
    pub difficulty: f32,
    pub skill: [[f32; 2]; 4],
    /// Explicit grid slot (knockout series: previous finishing order); None = sequential.
    pub grid: Option<u32>,
    /// `nfs5.per` id of the driver, when one was drawn for this slot (knockout, §5.2).
    pub personality: i16,
    /// The opponent record's installed parts (`opp+0x04`, resolved through the parts table), which
    /// 0x4ED880 puts on its FE car's `+0x758` for the race — specs, grip ratio and style overlay.
    pub parts: Vec<Part>,
    /// `.RACENUMBER` 0x24D — `FECar::init` 0x4EEBA0's 7th argument (`car-model.md` §5.3). A
    /// quick-race / knockout opponent draws it at 0x4F4FA0 (0x4F517B `rand()%100 > 80` →
    /// 0x4F518D `rand()%100 − 1`, else −1). A tournament / era-finale opponent is never rebuilt
    /// through that draw: `0x4EBDA0` reads the number straight out of the table's own opponent
    /// record (`TournamentOpponent::decal`, `+0x52`), read 2026-09-27. A Factory Driver mission
    /// opponent's car is built like a used-car-market car (`0x4EC1A0` → `0x4EE3B0` → `0x4EEBA0`,
    /// same day): its decal *is* drawn, the same two-roll shape as the market's own
    /// (`nfs_game::career::used_car_trim`), not left at −1.
    pub decal: i32,
    /// The livery `FECar::init` 0x4EEBA0 was handed — S1 / S2 / IntColour / PackageNum beside the
    /// exterior — when the constructor draws them (`nfs_assets::car::Paint::drawn`, `car-model.md`
    /// §5.4): a quick-race / knockout opponent (0x4F4FA0), a mission opponent (0x4EC1A0) and a
    /// tournament / finale opponent (0x4EBDA0, from the record's own fields).
    /// `None` = the race rebuilds the paint from the exterior colour (`Paint::matching`).
    pub livery: Option<nfs_assets::car::Paint>,
}

/// Everything the app needs to start a career event.
#[derive(Debug, Clone)]
pub struct StartRequest {
    pub track_file: String,
    pub car: CarCatalogEntry,
    pub paint: [u8; 3],
    pub laps: u32,
    /// Event direction flag (`event+0x04`): the race runs the track backwards — reversed slice
    /// table, `_backwards` start scene and draw keys.
    pub backwards: bool,
    /// The event's second direction byte `event+0x05`, 0x4FC0B0's `MIRROR` for types 4 / 5 / 10
    /// / 11 (`modes.md` §2); 0 in every shipped event. A mission has none (type 9's row).
    pub mirror: bool,
    pub opponents: Vec<CareerOpponent>,
    /// Installed parts of the player's car (applied to the `.sim` before the specs are built).
    pub parts: Vec<Part>,
    /// Factory Driver mission (skill test or plain race).
    pub mission: Option<MissionStart>,
    /// `Game.Difficulty` 0..2 — the `SKILL` the AI catch-up band is keyed on
    pub skill: u8,
    /// Number of traffic cars the race is set up with (`traffic.md` §1: the level indexes
    /// `{0, 2, 4, 8}` for tournament events and factory-driver missions).
    pub traffic: u32,
    /// The tournament's own traffic models, `trn+0x382[0..7]`, when its flag `trn+0x380` is set
    /// (club events 46, 47, 55, 59). 0x4FC4C8 then makes the count the number of non-zero ids and
    /// 0x4ED3E7 builds each traffic car from **these** car ids (`0x4F4400(id)`), not from the
    /// track's `trk+0x7C` list. CONFIRMED.
    pub traffic_ids: Option<Vec<u16>>,
    /// The player's 0-based grid slot (`STARTINGPOS − 1`), when the event sets one.
    pub player_grid: Option<u32>,
    /// The player's `FECar::init` livery and race number when the launch builds a fresh car with its
    /// own — a Factory Driver mission (0x51AA50: ExtColour / IntColour = bswap(`+0xA0` / `+0xB0`),
    /// S1 = S2 = `+0xBC`, DecalNum = `+0xBE`); `None` = the catalogue's paint-set match.
    pub player_livery: Option<(nfs_assets::car::Paint, i8)>,
}

/// `[0x5DB438]` / `[0x5DB448]` — traffic level → number of cars for career events (`traffic.md` §1).
pub const CAREER_TRAFFIC: [u32; 4] = [0, 2, 4, 8];

#[derive(Debug, Clone)]
pub struct MissionStart {
    pub index: usize,
    pub mission: Mission,
    /// `_st<N>.scn` suffix for skill tests (None for race missions / circuit lap races).
    pub scene_suffix: Option<String>,
}

impl MissionStart {
    /// **The mission a playback runs** (`Replay_begin` 0x413CF0 restores the recorded block, the twelve launch words
    /// 0x4EC040 wrote into it among them; the HUD and `HMissionSummary` read those words, no race code calls the
    /// profile's current mission 0x51AE80 — `replay.md` §18.18). The port keeps the mission as its `nfs5.fac`
    /// record, so the record whose launch words (`nfs_game::replay::mission_words`) and scene equal the recorded
    /// ones is the mission the block described. `None` when no record matches (another install's file).
    pub fn from_replay_words(paths: &GamePaths, words: &[i32; 12], scene: Option<i16>) -> Option<Self> {
        let data = std::fs::read(paths.fe_data().join("Data").join("nfs5.fac")).ok()?;
        let missions = nfs_formats::career::parse_missions(&data).ok()?;
        let index = missions.iter().position(|m| nfs_game::replay::mission_words(m) == *words && scene.is_none_or(|s| s == m.scene))?;
        let mission = missions[index].clone();
        let scene_suffix = mission.scene_file("");
        Some(Self { index, mission, scene_suffix })
    }
}

/// How a mission run ended, for [`CareerUi::finish_mission`]: the verdict, the time in game ticks,
/// the cones hit and the record's ten damage zones (`+0xC98`).
#[derive(Debug, Clone, Copy)]
pub struct MissionOutcome<'a> {
    pub passed: bool,
    pub time_ticks: u64,
    pub cones: usize,
    pub zones: &'a [f32; 10],
}

#[derive(Debug, Clone)]
pub struct PendingEvent {
    pub tournament: i16,
    pub event: usize,
    /// Era finale in the loaned prize car.
    pub finale: bool,
    /// Garage slot of the player's car (mileage / wins).
    pub garage_idx: Option<usize>,
    /// Factory Driver mission index.
    pub mission: Option<usize>,
    /// Started by the layout front end's `PLAYGAME` (`start_selected_event`), whose garage
    /// selection is `OwnedCars.Car` and must survive the race — the text screen's `car_sel` is an
    /// index into `car_choices` instead and is put back to 0.
    pub layout: bool,
}

/// The three bytes 0x4D3420's type-4 branch reads when it comes back from a tournament race
/// (0x4D4757…0x4D476F, `controls.md` §4.163).
#[derive(Debug, Clone, Copy, Default, PartialEq)]
pub struct TournamentRaceFlags {
    /// `TOURNAMENTLASTRACE` `[0x6577D8]` (option 0xB9), set at the launch (0x4ECAFD…): exactly one
    /// event of the tournament was left undone
    pub last_race: bool,
    /// `TOURNAMENTENDOFERA` `[0x6577DC]` (option 0xBA), set at the launch beside it
    pub end_of_era: bool,
    /// 0x505800 = `[0x691E81]`: 0x503AD0 clears it on every call (0x503B01) and sets it when the
    /// tournament it files closes the era (0x503C69)
    pub era_changed: bool,
}

#[derive(Debug, Clone, PartialEq)]
pub enum CarChoice {
    /// Garage slot index and car id.
    Owned(usize, u16),
    /// Car id and price at the dealer.
    Buy(u16, u32),
    /// Finale car, loaned for the event.
    Loaned(u16),
}

pub struct CareerUi {
    pub tables: CareerTables,
    pub career: Career,
    pub t_idx: usize,
    pub car_sel: usize,
    /// Parts picked in the shop but not paid for yet — the original's `Parts.ShoppingList`, whose
    /// `(TOTAL)` watch shows their price sum (`parts.lay`). Enter adds a part to it, Backspace on
    /// the parts row buys everything in it.
    pub basket: Vec<i16>,
    /// 0 = tournament row, 1 = car row, 2 = parts row.
    pub row: u8,
    pub part_sel: usize,
    /// Tournament mode: list the club events instead of the Evolution tournaments.
    pub club: bool,
    /// Factory Driver screen.
    pub factory: bool,
    pub message: String,
    /// A dialog the start check wants up — `(FEStrings id, two buttons)` (§4.147's raise sites in
    /// 0x4D5730): 813 the car does not meet the restrictions, 858 another tournament is
    /// part-way through, 857 not enough credits for the fee. The app raises it and takes it.
    pub dialog: Option<(u32, bool)>,
    /// `[screen+0x174]` — the player said "yes" to 858 (0x4D2C94), so the check does not ask again
    pub reset_confirmed: bool,
    pub pending: Option<PendingEvent>,
    /// What the front end's way back from a tournament race reads (0x4D3420).
    pub race_flags: TournamentRaceFlags,
    /// **Port text menu only**: its stand-in for the original's screen stack
    /// `[E, VictoryRoom] endofera`, the one place the finale is offered (0x4D476F…0x4D484F, after
    /// the race whose filing moved the era on). Set by that race's end; cleared by `DECLINE`, by
    /// the finale's own race end — type 10 goes to `[E] tournament`, won or lost (0x4D4B1A) —
    /// and by its abort (`E` alone, 0x4D3FF8). Never saved: the original keeps no finale state
    /// in the profile (the finale is 0x504990(0x504800()), `Career::finale_tournament`), so a
    /// profile load never lands on the offer.
    pub victory_room: bool,
    /// The profile the career belongs to: `SaveData/<digit><Name>.sav` (`RE/notes/savegame.md` §2).
    pub profile: Profile,
    pub save_dir: PathBuf,
    /// What the `.sav` carries beside the career — the `Knockout`, `Personalities` and
    /// `CDPlayer` modules and the settings screens' accessors (`savegame.md` §4.5, §4.6, §4.8,
    /// §6) — as the last load left it and the front end keeps it in step.
    pub side: nfs_game::save::SaveSide,
    /// **`[0x691DC8]` holds a name** — the profile name `SaveInfo` 0x4DEDA0 writes under
    /// (0x501270). The buffer is in `.data`'s zero tail (empty at start-up) and only `LoadInfo`
    /// sets it (0x4DEC70 → 0x501280; `PlayerInfo`'s load 0x501816): so before the first entry's
    /// chooser is answered every `SaveInfo` meets the empty name and writes nothing
    /// (0x4DEDB9…0x4DEDF4) — the quit's save (0x4D52EA) included. False from
    /// [`Self::blank_before_chooser`] until a load ([`Self::switch_profile`]) succeeds; the
    /// starts that never meet the chooser keep the profile loaded at start-up.
    pub name_loaded: bool,
}

impl CareerUi {
    /// One line of the career state a load leaves — money, year, era, the garage, each
    /// tournament's done events / completions, the finished era 0x504800, the passed and the
    /// promotion-taken mission records. Diagnostic only (the scripted checks of that change compare the
    /// state after start-up, after a front-end entry and after a restart by it).
    pub fn summary(&self) -> String {
        let c = &self.career;
        let tours: Vec<String> = c.tournaments.iter().filter(|(_, st)| !st.events.is_empty() || st.completions > 0).map(|(id, st)| format!("{id}:{}ev/{}x", st.events.len(), st.completions)).collect();
        let cars: Vec<String> = c.garage.iter().map(|g| format!("{}@{}km", g.car_id, g.mileage)).collect();
        let passed = c.missions.iter().filter(|m| **m != 0).count();
        let taken: Vec<usize> = c.prize_taken.iter().enumerate().filter(|(_, t)| **t).map(|(i, _)| i).collect();
        format!(
            "money={} year={} era={:?} evolution_complete={} completed_era={:?} cars=[{}] tournaments=[{}] missions_passed={passed} prize_taken={taken:?}",
            c.money,
            c.year,
            c.era,
            c.evolution_complete,
            c.completed_era(&self.tables),
            cars.join(" "),
            tours.join(" ")
        )
    }

    /// The career of the profile `player.lst` names, from the save directory
    /// ([`nfs_game::save::save_dir`]), after the one-time migration of the retired JSON. Unit
    /// tests load from an empty scratch directory instead and migrate nothing, so no test reads
    /// or moves anything in the player's own save directory.
    pub fn load(paths: &GamePaths) -> Result<Self, CareerError> {
        #[cfg(not(test))]
        let (dir, json) = (nfs_game::save::save_dir(), Some(Career::legacy_json_path()));
        #[cfg(test)]
        let (dir, json): (PathBuf, Option<PathBuf>) = {
            static N: std::sync::atomic::AtomicUsize = std::sync::atomic::AtomicUsize::new(0);
            let n = N.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
            (std::env::temp_dir().join(format!("nfs-careerui-empty-{}-{n}", std::process::id())), None)
        };
        Self::load_from(paths, dir, json.as_deref())
    }

    /// [`Self::load`] from `dir`, folding the retired JSON at `json` in first when there is one.
    pub fn load_from(paths: &GamePaths, dir: PathBuf, json: Option<&Path>) -> Result<Self, CareerError> {
        let tables = CareerTables::load(paths)?;
        // The profile is the one `player.lst` last selected, as `RebuildUserList` 0x4DEF60 does.
        let profile = nfs_game::config::cfg().nfs5_profile
            .as_str()
            .map(|n| Profile::new(n, nfs_game::save::DEFAULT_PICTURE))
            .or_else(|| nfs_game::save::read_player_lst(&dir).and_then(|s| Profile::from_stem(&s)))
            .or_else(|| nfs_game::save::list_profiles(&dir).into_iter().next())
            .unwrap_or_else(|| Profile::new("DRIVER", nfs_game::save::DEFAULT_PICTURE));
        // the port's JSON career of before 2026-10-01, folded into the profile's `.sav` once
        // (port-only, `save::migrate_legacy_json`)
        if let Some(json) = json {
            nfs_game::save::migrate_legacy_json(json, &dir, &profile, &tables);
        }
        // **One load path**: the career is the profile's `.sav` read through
        // `career_from_sav`, the same `LoadInfo` 0x4DE9B0 every front-end entry repeats
        // (0x4D3B52, `App::reload_career_at_fe_entry`) and the profile chooser's continue makes
        // (`SETNAMETHENBACK` 0x5106D0). Without a file, the blank career 0x501340 leaves (money
        // 11000, nothing owned) over the shipped tables. *(Until 2026-10-01 start-up read the
        // port's JSON, whose installed-part order was not the loader's sort 0x4EE853…0x4EE8AE and
        // whose port-only fields every front-end entry then dropped.)* The original's first entry
        // skips the load (0x4D3B4A) and asks for the profile instead; the profile it then loads is
        // this one when the player keeps `player.lst`'s row. That moment is
        // [`Self::blank_before_chooser`]: the front end's first entry makes the career blank when it
        // opens the chooser (the `FE_ENTRY` branch of the start-up in `app/session.rs`), so a start-up that goes through
        // the chooser has the profile only after the answer, as the original; the `--fe=<screen>`,
        // `--career` and `--mission` starts never meet the chooser and keep the profile loaded here.
        let career = match nfs_game::save::load_profile_career(&dir, &profile, &tables) {
            Some((c, _)) => {
                tracing::info!(path = %profile.path(&dir).display(), era = ?c.era, money = c.money, cars = c.garage.len(), "career loaded from the profile");
                c
            }
            None => Career::default(),
        };
        let ui = Self::new(tables, career, dir, profile);
        tracing::debug!(state = %ui.summary(), "career at start-up");
        Ok(ui)
    }

    fn new(tables: CareerTables, career: Career, dir: PathBuf, profile: Profile) -> Self {
        Self {
            tables,
            career,
            save_dir: dir,
            profile,
            side: nfs_game::save::SaveSide::default(),
            t_idx: 0,
            car_sel: 0,
            row: 0,
            part_sel: 0,
            club: false,
            factory: false,
            basket: Vec::new(),
            message: String::new(),
            dialog: None,
            reset_confirmed: false,
            pending: None,
            race_flags: TournamentRaceFlags::default(),
            victory_room: false,
            name_loaded: true,
        }
    }

    pub fn tournaments(&self) -> Vec<&Tournament> {
        if self.club {
            self.tables.club_tournaments()
        } else {
            self.tables
                .era_tournaments(self.career.era)
                .into_iter()
                .filter(|t| !t.is_hidden())
                .collect()
        }
    }

    /// Which of 0x5053C0's vectors `Tournament.EventType`'s index `ev_type` stands for, as the
    /// jump table at 0x505450 reads it: 0 the career era's list (0x505404, by `[0x691E50]`), 1…3
    /// the classic, golden and modern club lists (0x505447 / 0x505441 / 0x50543B). Once the
    /// Evolution is finished (`[0x691E54]`, `Career::evolution_complete`) the index is taken one
    /// down: 0…2 are the three club lists (0x50542B…0x50543B) and anything else the era list.
    pub fn event_type_kind(&self, ev_type: usize) -> usize {
        if self.career.evolution_complete { ev_type + 1 } else { ev_type }
    }

    /// The vector **0x5053C0** returns for `Tournament.EventType`'s index (`event_type_kind`):
    /// the era's list with the era finale left out (0x504D00 skips `+0xE4 == 2`), or one of the
    /// three club lists.
    pub fn event_type_list(&self, ev_type: usize) -> Vec<&Tournament> {
        use nfs_formats::career::Era;
        match self.event_type_kind(ev_type) {
            1 => self.tables.club_tournaments_of(Era::Classic),
            2 => self.tables.club_tournaments_of(Era::Golden),
            3 => self.tables.club_tournaments_of(Era::Modern),
            _ => self.tables.era_tournaments(self.career.era).into_iter().filter(|t| !t.is_hidden()).collect(),
        }
    }

    /// `Tournament.EventType`'s rows (`FEStrings` ids). The accessor is built (0x4FD13E →
    /// 0x506A70 → 0x4BB6F0) over the table 0x5B81A4 — 470…473, four rows — and every refresh
    /// 0x505570 cuts its count by the era (**0x506AA0**: `setCount` 0x4BC310 of 1, 2, 3 for
    /// 521, 522, 523): the club races of an era are offered from the next era on, the modern
    /// ones not until the Evolution is over. Then 0x4FD1A0 rebuilds it over **0x5B81CC** —
    /// 471, 472, 473, the three club lists alone (short forms 0x5B81DC) — and the era count
    /// is 3 again.
    pub fn event_type_rows(&self) -> &'static [u32] {
        use nfs_formats::career::Era;
        if self.career.evolution_complete {
            return &[471, 472, 473];
        }
        let n = match self.career.era {
            Era::Classic => 1,
            Era::Golden => 2,
            Era::Modern => 3,
        };
        &[470, 471, 472, 473][..n]
    }

    /// **0x505570**'s tournament half: `Tournament.Tournament` onto the row 0x5045C0 picks from
    /// the list `Tournament.EventType` shows (`Career::default_tournament_row`), and the
    /// selected tournament `[0x691E6C]` onto that record (0x5055CD…0x5055F9). A club list makes
    /// the port's club mode, as the combo's own step does.
    pub fn refresh_tournament(&mut self, ev_type: usize) {
        let list = self.event_type_list(ev_type);
        let Some(id) = self.career.default_tournament_row(&list).map(|k| list[k].id) else { return };
        self.club = (1..=3).contains(&self.event_type_kind(ev_type));
        if let Some(i) = self.tournaments().iter().position(|t| t.id == id) {
            self.t_idx = i;
        }
    }

    /// Menu mode: 1 Evolution, 2 Tournament (club events), 3 Factory Driver.
    pub fn set_mode(&mut self, mode: u8) {
        let (club, factory) = (mode == 2, mode == 3);
        if self.club != club || self.factory != factory {
            self.club = club;
            self.factory = factory;
            self.t_idx = 0;
            self.car_sel = 0;
            self.part_sel = 0;
            self.message.clear();
        }
    }

    pub fn narrator_name(&self, n: i16) -> String {
        self.tables.strings.text(18176 + n.clamp(0, 5) as u32)
    }

    pub fn current(&self) -> Option<&Tournament> {
        let list = self.tournaments();
        list.get(self.t_idx.min(list.len().saturating_sub(1)))
            .copied()
    }

    pub fn move_col(&mut self, delta: i32) {
        match self.row {
            0 => {
                let n = self.tournaments().len().max(1);
                self.t_idx = ((self.t_idx as i32 + delta).rem_euclid(n as i32)) as usize;
                self.car_sel = 0;
                self.part_sel = 0;
            }
            1 => {
                let n = self.car_choices().len().max(1);
                self.car_sel = ((self.car_sel as i32 + delta).rem_euclid(n as i32)) as usize;
                self.part_sel = 0;
            }
            _ => {
                let n = self.part_choices().len().max(1);
                self.part_sel = ((self.part_sel as i32 + delta).rem_euclid(n as i32)) as usize;
            }
        }
        self.message.clear();
    }

    pub fn save(&mut self) {
        // 0x4DEDB9…0x4DEDF4: no name in `[0x691DC8]` yet (the first entry's chooser not answered)
        // — nothing is written
        if !self.name_loaded {
            tracing::info!("profile save skipped: no profile loaded yet (0x4DEDB9, the empty name)");
            return;
        }
        // `Tournament`'s front-end dwords (`save::TournamentFe`): the selected tournament
        // `[0x691E6C]` is the record's index in the table, and the running pair `[0x5DB768]` /
        // `[0x5DB76C]` is set only by the tournament launch 0x503940 (0x4D5B4A) — so a mission or a
        // finale leaves the −1s 0x503A50 put there. The next event `[0x691E7C]` is the front
        // end's (`Tournament.RemainingTracks`), which keeps it in `side` as it moves.
        let index_of = |id: i16| self.tables.tournaments.iter().position(|t| t.id == id);
        if let Some(i) = self.current().and_then(|t| index_of(t.id)) {
            self.side.tournament.selected = i as u32;
        }
        // The pair is a pair of globals, not a function of the pending race: 0x503940 sets it at a
        // tournament launch, 0x503A50 puts the −1s back at that race's end (`finish` / `abort`),
        // and nothing else writes it — so a pair a loaded file carried stays until then, and is
        // saved again as it is. Nothing reads it outside a tournament race's end (0x503960 at
        // 0x4EE007, the getters 0x5056D0…0x5057D0 called from 0x4EE040…0x4EE068), so **a saved
        // running event is not turned back into a race**: the original drops the attempt the same
        // way (the fee was paid before that save). *(Until 2026-09-26 the port rewrote the pair
        // from the pending race on every save, so a loaded pair was lost at the next save.)*
        if let Some(r) = self.pending.as_ref().filter(|p| p.mission.is_none() && !p.finale).and_then(|p| Some((p.event as i32, index_of(p.tournament)? as i32))) {
            (self.side.tournament.current_event, self.side.tournament.current_tournament) = r;
        }
        // `SaveInfo` 0x4DEDA0: the career in the original's format, the only save
        // (`RE/notes/savegame.md` §3)
        let sav = nfs_game::save::career_to_sav_with(
            &self.career,
            &self.tables,
            &self.profile,
            &self.side,
        );
        if let Err(e) = nfs_game::save::write_profile(&self.save_dir, &self.profile, &sav) {
            tracing::error!(error = %e, "writing the .sav profile failed");
            self.message = format!("SAVE FAILED: {e}");
        }
    }

    /// The selected tournament `[0x691E6C]` a loaded save carries (0x5029F0), as this screen's row:
    /// the record at that index in the table, when the list on show holds it. Returns the event
    /// row `Tournament.RemainingTracks` is on — the saved next event `[0x691E7C]` among the undone
    /// ones — or `None` when that event is not an undone one of it.
    pub fn apply_tournament_fe(&mut self, fe: nfs_game::save::TournamentFe) -> Option<usize> {
        let id = self.tables.tournaments.get(fe.selected as usize)?.id;
        let row = self.tournaments().iter().position(|t| t.id == id)?;
        self.t_idx = row;
        let t = self.current()?;
        self.career.undone_events(t).iter().position(|e| *e == fe.next_event as usize)
    }

    /// **The career of the first front-end entry before the chooser is answered** (N03, read
    /// 2026-10-02). 0x4D3420 runs 0x501340 first (the blank `PlayerInfo`: money 11000, empty
    /// garage / owned lists, picture 8) and then, at 0x4D3B4A, tests `[0x5D9158]` (1 in the image,
    /// cleared only at 0x4D3E12 / 0x4D3EA7 on this very path): set → the `LoadInfo` of 0x4D3B52
    /// (0x4DF3C0 → 0x4DE9B0) is skipped, 0x4D3B76 saves `XXDefXX` (0x4DE880) and 0x4D3E1D opens
    /// `selectname` over the entry screen. So until the chooser is answered (`SETNAMETHENBACK`
    /// 0x5106D0 → `LoadInfo`, [`Self::switch_profile`]) the live career is the blank one and the
    /// modules / accessor block are the start-up state; the profile of `player.lst` is not read.
    /// The profile identity (`self.profile`, the name a save would go under) is the one the port
    /// picked at start-up and stays: nothing saves before the answer (the three save sites,
    /// ported as the original, 2026-09-28).
    pub fn blank_before_chooser(&mut self) {
        let last_mission = self.career.last_mission;
        self.career = Career::default();
        self.career.last_mission = last_mission;
        self.side = nfs_game::save::SaveSide::default();
        self.victory_room = false;
        self.name_loaded = false;
    }

    /// `LoadInfo` 0x4DE9B0 with `autosave = 0` (`RE/notes/savegame.md` §2.4, §3): read
    /// `SaveData\<stem>.sav` and make it the career; `player.lst` takes the stem (0x4DEC7B).
    /// False when the file is missing or does not parse — the callers' 806.
    ///
    /// The autosave arm never fires from the player screens: it tests `<i><stem>.sav` for a stem
    /// that already carries its digit, which no file matches.
    ///
    /// `[0x69C8F0]` (`Career::last_mission`) is a global no load touches (written only by 0x51AEF0
    /// and 0x51B060): it is carried over the new career.
    pub fn switch_profile(&mut self, p: &Profile) -> bool {
        let Some((career, s)) = nfs_game::save::load_profile_career(&self.save_dir, p, &self.tables) else {
            return false;
        };
        let last_mission = self.career.last_mission;
        self.career = career;
        self.career.last_mission = last_mission;
        self.victory_room = false;
        self.profile = p.clone();
        // the modules `LoadInfo` hands their own loaders — `Knockout` 0x4DDD60, `Personalities`
        // 0x4E2CA0, `CDPlayer` 0x4BE170 — and the accessor block 0x4B7FD0
        self.side = nfs_game::save::side_from_sav(&s);
        // the file kept, so a save writes back what the session has not changed (`LoadedProfile`);
        // the app's accessor pass (`App::apply_saved_profile`) re-takes it against the live state
        nfs_game::save::remember_loaded(&mut self.side, s, &self.career, &self.tables, &self.profile);
        // 0x4DEC70: `[0x691DC8]` = the loaded stem's name
        self.name_loaded = true;
        if nfs_game::save::write_player_lst(&self.save_dir, &p.stem()).is_err() {
            return false;
        }
        true
    }

    /// `0x4DE5B0(name, picture)` (`savegame.md` §2.2): refused when any `<i><name>.sav` exists;
    /// otherwise the pristine career (`XXDefXX`, the defaults 0x4DE880 saved at start-up), the
    /// name, the picture, and `SaveInfo` under `<picture><name>`. The per-profile HUD copies it
    /// also makes are not ported.
    #[cfg(test)]
    pub fn create_profile(&mut self, name: &str, picture: u8) -> bool {
        self.create_profile_from(name, picture, &nfs_game::save::SaveSide::default())
    }

    /// [`Self::create_profile`] with `XXDefXX`'s modules and accessors — the front end's start-up
    /// state 0x4DE880 saved (0x4D3B76) and 0x4DE5B0 loads before it saves the new profile — so the
    /// new file carries those options, not the ones of the profile that was up.
    ///
    /// **`PlayerInfo.player_name` quirk (`savegame.md` "Genuine save 2026-09-28"):** this,
    /// specifically, is the *only* save this quirk touches — `career_to_sav_with`'s general
    /// `player_name: profile.name.clone()` stays right for every later save (`Self::save`),
    /// because in the original only the very first `SaveInfo` under the new stem happens before
    /// `[0x691DC8]` is ever set to the typed name: `CREATEPLAYERDONE` (0x4DE5B0) calls
    /// `LoadInfo("XXDefXX", true)` first, which sets `[0x691DC8]` to the whole template stem
    /// `"XXDefXX"` (§2.2's "except for `XXDefXX`" rule), and nothing between that and the
    /// `SaveInfo(name, picture)` that becomes this file updates it — `0x5012B0` sets only the
    /// *driver* name. Only the immediately following `LoadInfo(stem, true)` (re-reading the file
    /// just written) sets `[0x691DC8]` to the real name in memory, so every save from then on is
    /// correct. Overwritten here, after the general builder, rather than threaded through
    /// `career_to_sav_with` as a parameter, since no other caller needs it and the field is
    /// write-only in both games (neither `career_from_sav` nor the original's own display ever
    /// reads `player_name` back — it always re-derives the shown name from the file stem).
    pub fn create_profile_from(&mut self, name: &str, picture: u8, template: &nfs_game::save::SaveSide) -> bool {
        if (0..=9).any(|d| self.save_dir.join(format!("{d}{name}.sav")).exists()) {
            return false;
        }
        let old = (std::mem::take(&mut self.career), self.profile.clone());
        self.profile = Profile::new(name, picture);
        let mut sav = nfs_game::save::career_to_sav_with(&self.career, &self.tables, &self.profile, template);
        if let Some(p) = sav.player.as_mut() {
            p.player_name = nfs_game::save::TEMPLATE_STEM.to_string();
        }
        if nfs_game::save::write_profile(&self.save_dir, &self.profile, &sav).is_err() {
            (self.career, self.profile) = old;
            return false;
        }
        true
    }

    /// Enter pressed: buy the selected car or part, or start the next event of the selected tournament.
    /// The "yes" to 858 (0x4D2C94…0x4D2CA3): clear the other part-way tournaments (0x504BD0)
    /// and remember the answer, so the start check that runs again does not ask.
    pub fn confirm_reset(&mut self) {
        if let Some(t) = self.current().cloned() {
            self.career.reset_partial_except(&self.tables, t.id);
            self.reset_confirmed = true;
        }
    }

    pub fn activate(&mut self) -> Option<StartRequest> {
        if self.factory {
            return self.activate_mission();
        }
        if self.row == 2 {
            let (Some(_), Some(part)) = (
                self.selected_garage(),
                self.part_choices()
                    .get(self.part_sel)
                    .map(|p| (p.id, self.tables.strings.text(p.name_string_id).to_string())),
            ) else {
                self.message = "SELECT AN OWNED CAR FIRST".into();
                return None;
            };
            // the shop fills a basket and charges for it on confirmation
            if let Some(k) = self.basket.iter().position(|id| *id == part.0) {
                self.basket.remove(k);
                self.message = format!("REMOVED {}", part.1.to_string());
            } else {
                self.basket.push(part.0);
                self.message = format!(
                    "ADDED {}  (TOTAL ${})",
                    part.1.to_string(),
                    self.basket_total()
                );
            }
            return None;
        }
        let choices = self.car_choices();
        let choice = choices
            .get(self.car_sel.min(choices.len().saturating_sub(1)))
            .cloned();
        let t = self.current()?.clone();
        match choice {
            Some(CarChoice::Buy(id, _)) => {
                match self.career.buy_car(&self.tables, id, 0, nfs_game::career::Trim::default()) {
                    Ok(()) => {
                        let name = self
                            .tables
                            .car(id)
                            .map(|c| c.display_name.clone())
                            .unwrap_or_default();
                        self.message = format!("BOUGHT {}", name.to_string());
                        self.car_sel = self
                            .car_choices()
                            .iter()
                            .position(|c| matches!(c, CarChoice::Owned(_, cid) if *cid == id))
                            .unwrap_or(0);
                    }
                    // 0x501D41 / 0x501F86: not enough credits for the car -> one-button 802
                    Err(nfs_game::career::CareerError::NoMoney { .. }) => self.dialog = Some((802, false)),
                    // 0x501D94: eighty cars already -> one-button 61
                    Err(nfs_game::career::CareerError::GarageFull) => self.dialog = Some((61, false)),
                    Err(e) => self.message = e.to_string().to_uppercase(),
                }
                None
            }
            Some(CarChoice::Owned(_, id)) | Some(CarChoice::Loaned(id)) => {
                // a garage car races on its own record (`OwnedCar::record`), the loaned one on the catalogue's
                let car = match choice {
                    Some(CarChoice::Owned(i, _)) => self.career.garage.get(i)?.record(&self.tables)?.clone(),
                    _ => self.tables.car(id)?.clone(),
                };
                if car.sim.is_empty() {
                    self.message = "CAR HAS NO SIMULATION DATA".into();
                    return None;
                }
                let finale = self.victory_room;
                let (t, event, garage_idx) = match finale {
                    true => (self.career.finale_tournament(&self.tables)?.clone(), 0usize, None),
                    false => {
                        // the start check 0x4D5730 in the original's order: the car against the
                        // tournament's restrictions (0x504A70 → 813), another tournament part-way
                        // through (0x504B60 → 858, unless already confirmed), then the fee on the
                        // first event of an attempt (0x503430 against 0x5012D0 → 857)
                        if let Some(CarChoice::Owned(i, _)) = choice
                            && !self.career.eligible_garage(&t).contains(&i)
                        {
                            self.dialog = Some((813, false));
                            return None;
                        }
                        if !self.reset_confirmed && self.career.partial_elsewhere(&self.tables, t.id) {
                            self.dialog = Some((858, true));
                            return None;
                        }
                        let event = match self.career.enter(&self.tables, &t) {
                            Ok(e) => e,
                            Err(nfs_game::career::CareerError::NoMoney { .. }) => {
                                self.dialog = Some((857, false));
                                return None;
                            }
                            Err(nfs_game::career::CareerError::NoEligibleCar { .. }) => {
                                self.dialog = Some((813, false));
                                return None;
                            }
                            Err(e) => {
                                self.message = e.to_string().to_uppercase();
                                return None;
                            }
                        };
                        self.reset_confirmed = false;
                        (
                            t,
                            event,
                            match choice {
                                Some(CarChoice::Owned(i, _)) => Some(i),
                                _ => None,
                            },
                        )
                    }
                };
                let req = self.event_request(car, &t, event, garage_idx, finale, false);
                // the launch's `SaveInfo` (0x4D52EA), after the fee and 0x503940
                self.save();
                req
            }
            None => {
                self.message = "NO CAR AVAILABLE".into();
                None
            }
        }
    }

    /// CLI smoke helper: buy the cheapest eligible car of the selected tournament if the garage
    /// holds none.
    pub fn ensure_car(&mut self) {
        let choices = self.car_choices();
        if choices
            .iter()
            .any(|c| matches!(c, CarChoice::Owned(..) | CarChoice::Loaned(_)))
        {
            return;
        }
        if let Some(CarChoice::Buy(id, _)) = choices
            .iter()
            .filter(|c| matches!(c, CarChoice::Buy(..)))
            .min_by_key(|c| {
                if let CarChoice::Buy(_, p) = c {
                    *p
                } else {
                    u32::MAX
                }
            })
            .cloned()
        {
            let _ = self
                .career
                .buy_car(&self.tables, id, 0, nfs_game::career::Trim::default())
                .map_err(|e| tracing::warn!(error = %e, "ensure_car"));
        }
    }

    fn paint_for(&self, car: &CarCatalogEntry, set: usize) -> [u8; 3] {
        nfs_assets::car::exterior_paint(car, set)
    }

    /// Race over: `order` = finishing order of driver indices (0 = player, 1..=7 = opponents in
    /// tournament order), `times[driver]` = finishing time in ticks (0 = did not finish).
    /// The car comes back from a race with the damage it took (`Career::record_damage`).
    pub fn park(&mut self, zones: [f32; 10]) {
        if let Some(i) = self.pending.as_ref().and_then(|p| p.garage_idx) {
            let before = self.career.garage.get(i).map(|o| (o.damage, o.part_state.clone()));
            self.career.record_damage(&self.tables, i, zones);
            let after = self.career.garage.get(i).map(|o| (o.damage, o.part_state.clone(), o.damage_pct));
            tracing::info!(?before, ?after, "the car parked: 0x493CF0's fold and 0x4EDD40");
        }
    }

    /// `0x4F7DB0(year)`: the used-car market's tick, after a career race (finished or aborted,
    /// 0x4EDD2C) and after SELLCAR's listing (0x50FC9F). It reseeds the front end's shared
    /// generator 0x538040 from `time(0)` (0x4F7DB5 → 0x5A17EB, 0x4F7DBB → 0x538110) — never
    /// from the race result: 0x538110 has only these callers (0x428C2D, 0x44F25B / 0x44F2E0,
    /// 0x4E3182, 0x4F7DBB) — and then draws the offers (0x4F7E90), re-prices (0x4F7E63) and tops the
    /// market up (0x4F80C0) from that one stream, leaving it advanced for the sky / audio draws
    /// that follow. The appearance rolls use the CRT `rand()`, which it does not reseed.
    pub fn market_tick(&mut self, fe_rng: &mut nfs_game::opponents::FeRng) {
        *fe_rng = nfs_game::opponents::FeRng::from_clock();
        let mut rand = || fe_rng.next_u32();
        let mut crt_draw = || nfs_game::layout::glints::crt_rand() as u32;
        self.career.generate_offers(&self.tables, &mut rand);
        self.career.reprice_market(&self.tables);
        self.career.refresh_market(&self.tables, &mut rand, &mut crt_draw);
    }
}

/// Word-wrap `text` to lines of at most `width` characters.
pub fn wrap(text: &str, width: usize) -> Vec<String> {
    let mut lines = Vec::new();
    let mut cur = String::new();
    for word in text.split_whitespace() {
        if !cur.is_empty() && cur.len() + 1 + word.len() > width {
            lines.push(std::mem::take(&mut cur));
        }
        if !cur.is_empty() {
            cur.push(' ');
        }
        cur.push_str(word);
    }
    if !cur.is_empty() {
        lines.push(cur);
    }
    lines
}

#[cfg(test)]
mod tests;
