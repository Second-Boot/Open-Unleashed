//! The front end's car and part lists: garage / dealer / used-car rows, the era-class ordering and the list helpers.

use crate::*;

impl App {
    /// `Showcase.Text(<n>)` — entry **`n / 2 - 1`** of the selected car's own
    /// `FEData/Locale/<key>.loc`, the file its catalogue record names at +0x4D
    /// (`nfs_formats::loc`). The showcase screens (`chassis.lay`, `general.lay`,
    /// `glancestats.lay`) are nothing but these.
    ///
    /// The halving is not a guess. Every car `.loc` holds 45 entries, while `chassis.lay` asks for
    /// `Showcase.Text` up to 90, and every index any screen uses is even. `general.lay` settles it
    /// by pairing each watch with a label: `FEStrings` 12702 "weight" sits beside
    /// `Showcase.Text(24)`, 12700 "length" beside (26), 12708 "width" beside (28), 12707 "height"
    /// beside (30) and 12706 "wheel base" beside (32) — and the '96 993 Carrera's own entries 11 to
    /// 15 are "1390Kg", "4260 mm", "1735 mm", "1315 mm", "2272 mm", in that order. Five rows, five
    /// matches. CONFIRMED.
    ///
    /// **Which car, fixed 2026-09-29 (pass 10 CONFIRMED PORT DEFECT).** `general.lay`'s and
    /// `chassis.lay`'s watches carry a bare `accessor=Showcase.Text(n)` — `FEShowcaseTextAccessor`
    /// (vtable `0x5B8D64`), a class of its own, not `zMergedList.Car`'s. Its string getter
    /// (`0x508E80`, called by `FEAccessorWatch::tick`'s modified-text path, `controls.md` §4.10)
    /// parses the index and hands it to **`0x508CB0`**: `mov eax,[0x699D58]; …; call 0x536DA0` —
    /// the index into whatever `.loc` file object sits at the **global** `[0x699D58]`, not a
    /// live per-frame car lookup. What loads that global is **`0x508B70`**, which every
    /// `SHOWCASE.*`-family click handler calls in the same breath as `0x50E6A0` (the `[0x699FE0]`
    /// setter `fn compare_cars`'s own `CarCompare1` already reads): it frees the previous `.loc`
    /// object, builds `<car+0xE3>.fsh` for the picture pack (falling back to `993tCo96.fsh` at
    /// `0x59DC30` if the car's own pack is missing on disk — the exact numbers this doc comment
    /// used to cite before the bug was found), builds `<car+0x4D>.loc` and loads *that* into
    /// `[0x699D58]`, then sets its language (`0x4B73F0`, `0x508C78`). The two shipped triggers —
    /// `dealership.lay`'s `показ`/`carcompare` buttons (`callback=SHOWCASE.DEALERCAR`) and
    /// `QuickRace.lay`/`knockout.lay`/`quickknockout.lay`'s (`callback=CARCOMPARE.MERGEDCAR`) —
    /// are the two the shipped layouts use, tracked as `self.fe.compare_left` ([`CompareLeft`], which also
    /// holds the other eight names of the same registration run: a mod's garage can carry a button with
    /// `SHOWCASE.OWNEDCAR`, 0x50DA80, ISS26); the
    /// registration table at `0x50C257…` (each block pushes the name, inserts it with 0x50E000 and
    /// stores the handler into the returned slot: `SHOWCASE.DEALERCAR` 0x50C2AC → **0x50DB20**,
    /// which hands `DealerCar.Car`'s record (accessor slot 36) to 0x508B70 and the accessor to
    /// 0x50E6A0; `CARCOMPARE.MERGEDCAR` 0x50C49B → **0x50DCC0**, `zMergedList.Car` to 0x50E6A0
    /// only — corrected 2026-12-04, the 2026-09-29 reading paired each name with the handler
    /// stored before it) confirms these are the only two names any shipped `.lay` invokes. The
    /// five `SHOWCASE.*` handlers 0x50DA30…0x50DBA2 are 0x508B70's only callers, so a car's `.loc`
    /// and showcase pack are read for the dealership's car alone: no shipped screen reaches them
    /// for a garage (mod) car. So `Showcase.Text`'s own car is the same one `self.fe.compare_left` already
    /// picks, and the fix is to read it through the same routing `compare_cars`/`CarCompare1`
    /// already implements, not `zMergedList.Car` unconditionally.
    pub(crate) fn showcase_text(&self, index: usize) -> Option<String> {
        let index = (index / 2).checked_sub(1)?;
        let key = self.logo_car(Some("CarCompare1"), None)?.locale_key.clone();
        if key.is_empty() {
            return None;
        }
        let dir = self.paths.fe_data().join("Locale");
        let path = GamePaths::find_file(&dir, &format!("{key}.loc"))?;
        let d = std::fs::read(path).ok()?;
        // the language is 0x4B73F0's, set on the file at 0x508C78 (`App::language`); block 0 of
        // the car files is English in this install
        let lang = usize::from(self.language);
        nfs_formats::loc::LocFile::parse(&d, lang).ok()?.get(index).map(str::to_string)
    }

    /// A range accessor's value: what the player has changed this session, else `fe.txt`, else the
    /// default the original registers. Returns the value with its minimum and maximum.
    pub(crate) fn range_value(&self, name: &str) -> Option<(i32, i32, i32)> {
        let (_, key, default, lo, hi) = RANGE_ACCESSORS.iter().find(|(n, ..)| *n == name)?;
        // the five audio levels are live state the mixers read every tick, so they come from there
        let a = &self.snd.audio_settings;
        let v = match name {
            "Audio.MusicLevel" => a.music_level as i32,
            "Audio.SfxLevel" => a.sfx_level as i32,
            "Audio.EngineLevel" => a.engine_level as i32,
            "Audio.SpeechLevel" => a.speech_level as i32,
            "Audio.AmbientLevel" => a.ambient_level as i32,
            _ => match self.choices.get(*key) {
                Some(v) => *v as i32,
                None => self.registry.u32(key, *default as u32) as i32,
            },
        };
        Some((v.clamp(*lo, *hi), *lo, *hi))
    }

    /// The index a multiple-choice accessor is on: what the player has changed this session, else
    /// the `fe.txt` value, else the slot's own static initialiser — zero in the shipped image for
    /// every one of these (their storage in `.bss` at 0x657D5C…0x657DC4 is all zero) **except**
    /// four `Graphics.*` accessors `choice_index` gives their own non-zero fallback: the original
    /// never leaves `LensFlare`/`SkyRendering`/`CarChrome`/`CarDetail` at their list's own index 0
    /// on a real, freshly-created profile (`REFERENCE-2026-09-28.md` "Pass 13" §3, settled against
    /// a genuine original save, `choice_index`'s own doc comment has the addresses).
    /// The rows a combo slider's drop-down would list: every option of the choice accessor it
    /// edits, and the one it is on. An accessor that is not one of [`CHOICE_ACCESSORS`] — a
    /// numeric range, say — has no enumerable options here, and that combo simply does not open.
    /// The rows a combo drops down when its accessor is **not** one of the multiple-choice ones.
    ///
    /// `FeComboBox` does not keep a list of its own: 0x4C66E8's loop walks the accessor, asking it
    /// for each entry in turn, so the drop-down is exactly the accessor's own enumeration with the
    /// current index marked. For an **int range** that enumeration is `max - min + 1` entries
    /// whose index is the value less the minimum — 0x4BA329 builds precisely that many and
    /// 0x4BA34A / 0x4BA362 index them that way (§4.81) — and for a list accessor it is the list.
    ///
    /// So each family here is enumerated from the very source this port already answers the
    /// combo's **caption** from, which is what makes it a reading rather than a guess: the car
    /// combos from the car table the caption's `(*m.car()?)` indexes, the track combos from
    /// `m.tracks`, the paint combos from the selected car's paint sets, and the four counted
    /// settings from the clamps their own steppers carry. §4.91.
    /// Every car on the used-car lot — `UsedCar.Car`'s list. The vector at `[0x691B88]` holds both
    /// the cars the game generates (0x4F80C0) and the player's own listings (`0x4F91C0` appends
    /// them with `car+0x6A0 = 1`), but the accessor does not read it: its list thunk, registered
    /// at 0x4F221D, is **0x4F9010**, which rebuilds `[0x691B8C]` from the cars of `[0x691B88]`
    /// whose `+0x6A0` is **0** (0x4F905E…0x4F9068) — the generated cars alone, in list order. So
    /// the lot, its drop-down and `BUYCAR` (0x501F40 buys `UsedCar.Car`'s current car, 0x501F6B)
    /// never see a listing. That is [`Career::market`], whose order is the list's.
    /// *(Corrected 2026-09-26: the port chained the player's listings after the market.)*
    pub(crate) fn used_cars(&self) -> Vec<&nfs_game::career::OwnedCar> {
        let Some(c) = self.career.as_ref() else { return Vec::new() };
        c.career.market.iter().collect()
    }

    /// Race slot `slot`'s car-info `.LICENSE` (`+0x1C0`) and `.RACENUMBER` (`+0x510`), which the
    /// page builder writes into the plate and the race-number patch (0x444880, `car-model.md`
    /// §5.3). The front end's per-car race set-up 0x4EEDA0 streams its fourth argument — the
    /// driver's name — as both `.DRIVERNAME` 0x13B (0x4EEDEE) and `.LICENSE` 0x13C (0x4EEE7B, the
    /// same `ebp`), so a race car's plate reads its driver: the player's is the profile name
    /// (0x501270 `[0x691DC8]`, 0x4EBA2E; the driver name 0x5012A0 in a network session), an
    /// opponent's its own. `fe.txt`'s `car[n].license` (I8A4RE) is only what the record holds
    /// before that.
    ///
    /// **`.RACENUMBER` 0x24D, read 2026-09-27 (correcting the previous note, which missed it):
    /// it *is* streamed** — 0x4EF15D…0x4EF165 pushes `[ebx+0x688]` under key `0x24D`. `ebx` is
    /// the `FECar` 0x4EEDA0 was called on, and `+0x688` is `FECar::init` 0x4EEBA0's own **7th**
    /// stack argument (`[ebp+0x674…0x688]` ← its 2nd…7th stack arguments in that field order,
    /// 0x4EEBBF…0x4EEBE8). At its one traced construction site for a race opponent — 0x4F51B6,
    /// inside the `FEOpponentCarAccessor` refill 0x4F4FA0 the draw-order table above already
    /// names (`quick_opponents` calls it before the opponents' own 0x4EEDA0, "the package / decal
    /// pair") — that 7th argument is `esi`, the same **decal** draw as the table's `0x4F517B
    /// rand()%100 > 80 → 0x4F518D rand()%100 − 1`: **−1** four times in five, else `0…98`. So a
    /// procedurally-built opponent's plate is almost always blank (`0-1`) and occasionally shows a
    /// random one- or two-digit number, independent of `fe.txt`. The player's own `FECar` is never
    /// rebuilt through this constructor (it is the persistent garage car), so nothing here touches
    /// it; `fe.txt`'s `car[n].racenumber` — 0 in a slot without the key — is what reaches it,
    /// unchanged, matching this port.
    ///
    /// *(Corrected 2026-09-27: this said the decal draw itself was unported, guarding against
    /// disturbing `quick_opponents`' shared C-`rand` stream. Read again at the instruction
    /// (0x4F5153…0x4F519C): `nfs_game::opponents::fill` has drawn it since 1149de15, on the same
    /// `CRand` as the package roll and in the same order — package test/draw first (0x4F5153,
    /// 0x4F516B), decal test/draw second (0x4F517B, 0x4F518D) — so the stream, and the race
    /// goldens that pin it, were never missing this draw. What was actually missing was wiring
    /// the already-drawn `OpponentPick`/`CareerOpponent::decal` to this function for opponent
    /// slots; `decal` below is that wiring — `None` keeps the player's `fe.txt` path unchanged.)*
    /// *(Until 2026-09-25 the plate was `car[n].license` for every car.)*
    pub(crate) fn page_text(&self, slot: usize, driver: &str, decal: Option<i32>) -> nfs_assets::car::PageText {
        nfs_assets::car::PageText {
            license: driver.to_string(),
            race_number: decal.unwrap_or_else(|| self.registry.get(&format!("car[{slot}].racenumber")).and_then(|v| v.parse().ok()).unwrap_or(0)),
        }
    }

    /// The garage's selected car and its catalogue record — what every `OwnedCar.*` accessor reads.
    pub(crate) fn garage_car(&self) -> Option<(&nfs_formats::fedata::CarCatalogEntry, &nfs_game::career::OwnedCar)> {
        let c = self.career.as_ref()?;
        let o = c.career.garage.get(garage_sel(c))?;
        Some((o.record(&c.tables)?, o))
    }

    /// The garage car `OwnedCars.Car` stands on (0x4F5A20), for the screens that edit it.
    pub(crate) fn garage_car_mut(&mut self) -> Option<&mut nfs_game::career::OwnedCar> {
        let c = self.career.as_mut()?;
        let sel = garage_sel(c);
        c.career.garage.get_mut(sel)
    }

    /// `DealerCar.Car`'s list `[0x691A00]`, filled by 0x4F4000…0x4F4294: every catalogue record the
    /// dealer offers this year (`Career::dealer_lists`), then 0x4F0F50's exchange sort — for each
    /// `i`, every later `j` that 0x4F1D40 puts first swaps with it — on era `+0x1B0`, then class
    /// `+0x1AC`, then first year `+0x1F8`, each ascending. Outside a career, `None`.
    /// No model test (the original's append 0x4F4281 has none, and the dealer never offers the `+0x204 == 2`
    /// bonus cars, the only records a shipped data set lacks the model of — PORT-DEVIATION D68).
    pub(crate) fn dealer_cars(&self) -> Option<Vec<&nfs_formats::fedata::CarCatalogEntry>> {
        let c = self.career.as_ref()?;
        let mut v: Vec<&nfs_formats::fedata::CarCatalogEntry> = c.tables.catalog.iter().filter(|e| c.career.dealer_lists(e)).collect();
        era_class_year_sort(&mut v, |e| era_class_year_key(e));
        Some(v)
    }

    /// The dealership's selected car, when a career has a dealer list.
    pub(crate) fn dealer_car(&self) -> Option<&nfs_formats::fedata::CarCatalogEntry> {
        let v = self.dealer_cars()?;
        v.get(self.fe.dealer.car.min(v.len().saturating_sub(1))).copied()
    }

    /// The car the used-car screens are on — `UsedCar.Car`'s current row.
    pub(crate) fn used_car(&self) -> Option<&nfs_game::career::OwnedCar> {
        let all = self.used_cars();
        all.get(self.fe.usedcar_sel.min(all.len().saturating_sub(1))).copied()
    }

    /// The catalogue records behind the player's garage, in save order — `OwnedCars.Car`'s own
    /// list. Its accessor (`FEOwnedCarAccessor`, vtable 0x5B7868) counts
    /// `(end − begin) / 4` of the vector its `[this+0x2C]` thunk hands back (0x4F5CBD) and reads
    /// row `i` as `begin[i] + 6` (0x4F5C5F) — the FE car object's `+4` record plus its `+2` name.
    fn garage_cars(&self) -> Vec<(usize, &nfs_formats::fedata::CarCatalogEntry)> {
        let Some(c) = self.career.as_ref() else { return Vec::new() };
        self.owned_list().into_iter().filter_map(|i| Some((i, c.career.garage.get(i)?.record(&c.tables)?))).collect()
    }

    /// `OwnedCars.Car`'s list — **0x501AD0**'s `[0x691DFC]` (`Career::owned_list`): the garage,
    /// less the cars from a later model year than the chronicle's when `Game.GameType` is 4.
    pub(crate) fn owned_list(&self) -> Vec<usize> {
        self.career.as_ref().map(|c| c.career.owned_list(&c.tables, self.fe.game_type == game_type::TOURNAMENT)).unwrap_or_default()
    }

    /// Keep the garage selection where `OwnedCars.Car`'s accessor keeps it. 0x4F5980 (slot 0x90)
    /// reads `begin[index]` of the list `[0x691DFC]` with the accessor's **own** index (slot 0x28):
    /// the index stays when 0x501AD0 rebuilds the list (the chronicle year or the game type
    /// changed) and names whatever now sits there. Read to the instruction 2026-10-22: the
    /// "`list[0]` past the end" arm (0x4F59B3…0x4F59BA) only computes `list[0] + 4` (0x529FD0 is
    /// `lea eax, [ecx+4]`) and drops it — execution falls into 0x4F59BF and reads `begin[index]`
    /// anyway. 0x501AD0 empties the vector by moving its end back (0x501B0E) and refills it in
    /// place, so a position at or past the new count holds the **stale pointer** the buffer had
    /// there: the car an earlier list put in that slot. The port keeps a garage index (`car_sel`),
    /// the list it last saw (`fe.owned_seen`) and a shadow of the buffer (`fe.owned_slots`):
    /// the old position of `car_sel` is looked up and read from the shadow after the refill.
    /// APPROXIMATION: the buffer's capacity is taken as the longest list seen (the original
    /// reallocates when the new count outgrows it, and a slot past the new count then holds
    /// uninitialised memory); a selection no list or slot placed goes to the first car.
    pub(crate) fn fe_owned_select(&mut self) {
        let list = self.owned_list();
        let seen = self.fe.owned_seen.replace(list.clone());
        let before = std::mem::take(&mut self.fe.owned_slots);
        let mut slots = before.clone();
        if list.len() > slots.len() {
            slots = list.clone();
        } else {
            slots[..list.len()].copy_from_slice(&list);
        }
        self.fe.owned_slots = slots;
        let slots = &self.fe.owned_slots;
        let Some(c) = self.career.as_mut() else { return };
        let Some(first) = list.first().copied() else { return };
        if let Some(prev) = seen.filter(|p| *p != list)
            && let Some(at) = prev.iter().position(|i| *i == c.car_sel).or_else(|| before.iter().position(|i| *i == c.car_sel))
        {
            c.car_sel = list.get(at).or_else(|| slots.get(at)).copied().unwrap_or(first);
            return;
        }
        if !list.contains(&c.car_sel) && !slots[list.len()..].contains(&c.car_sel) {
            c.car_sel = first;
        }
    }

    /// The garage's drop-down rows — `FEOwnedCarAccessor`, §4.144 and `layouts.md` "The car
    /// drop-downs": one [`ListRow::Car`] per garage car, carrying the era heading **and** the class
    /// heading at an era change (and at row 0), the class heading alone at a class change — the
    /// row painter 0x4F5D10 draws them in the car's own row (0x4F5D48 compares `object+0x1B4`, the
    /// era; 0x4F5E33 `+0x1B0`, the class), and slot 26 0x4F60F0 makes the row 42 / 28 / 14. The
    /// swatch is the car's exterior, `FECar+0x674` (0x4F5F57): its saved custom colour or its
    /// paint set's colour 0 (`OwnedCar::custom`, `App::colour_state`). `tail` is the painter's
    /// ninth argument (the column rule runs on past the last row): 1 from the accessor's own slot
    /// 15 (0x4F5CD4), 0 from the merged list (0x4F4BCD). Returns the row of garage car `select`.
    pub(crate) fn garage_rows(&self, rows: &mut Vec<ListRow>, select: usize, tail: bool) -> Option<usize> {
        let c = self.career.as_ref()?;
        let cars = self.garage_cars();
        let mut at = None;
        let mut prev: Option<(u32, u32)> = None;
        for (n, (i, e)) in cars.iter().enumerate() {
            let swatch = c.career.garage.get(*i).map_or([0, 0, 0, 0], |o| {
                colour_rgba(o.custom[0].or_else(|| e.paint_sets.get(o.paint_set as usize).map(|p| p.packed[0])).unwrap_or(0))
            });
            if *i == select {
                at = Some(rows.len());
            }
            let last = n + 1 == cars.len();
            rows.push(self.car_list_row(e, &mut prev, CarRowKind::Owned { swatch }, !last, last && tail));
        }
        at
    }

    /// The used-car lot's drop-down rows (ISS15-USEDCARS) — `UsedCar.Car` is the **same class** as
    /// `OwnedCars.Car`: both are built by 0x4F5A60, which writes the vtable **0x5B7868** (0x4F5A9F;
    /// `OwnedCars.Car` at 0x4F1EC9, `UsedCar.Car` at 0x4F222D — they differ only in the list thunk,
    /// 0x501AC0 / 0x4F9010, the empty-list string 0x32 / 0x33 and the base's flag), so the drop-down
    /// draws through the same slot 15 **0x4F5CD0** → slot 43 painter **0x4F5D10** (tail 1, 0x4F5CD4)
    /// with the same row heights (slot 26 0x4F60F0): era / class headings, the exterior swatch
    /// (`FECar+0x674`, the market car's paint set `k`, `career.md` §10.5a), the year and the name, as
    /// [`App::garage_rows`] draws the garage. The port listed the family alone (`(SHORT)`, the
    /// caption's form), so a 1950s lot read "356" on every row.
    pub(crate) fn used_rows(&self) -> Option<(Vec<ListRow>, Option<usize>)> {
        let c = self.career.as_ref()?;
        let cars: Vec<(&nfs_game::career::OwnedCar, &nfs_formats::fedata::CarCatalogEntry)> =
            self.used_cars().into_iter().filter_map(|o| Some((o, o.record(&c.tables)?))).collect();
        let mut rows = Vec::new();
        let mut prev: Option<(u32, u32)> = None;
        for (n, (o, e)) in cars.iter().enumerate() {
            let swatch = colour_rgba(o.custom[0].or_else(|| e.paint_sets.get(o.paint_set as usize).map(|p| p.packed[0])).unwrap_or(0));
            let last = n + 1 == cars.len();
            rows.push(self.car_list_row(e, &mut prev, CarRowKind::Owned { swatch }, !last, last));
        }
        let cur = self.fe.usedcar_sel.min(rows.len().saturating_sub(1));
        Some((rows, Some(cur)))
    }

    /// A catalogue's drop-down rows — `FEGenericCarAccessor` (`GenericCar.Car`, `GenericCar2.Car`,
    /// `DealerCar.Car`, and the merged list's second half): one [`ListRow::Car`] per car, the
    /// same era-then-class headings (painter **0x4F3510**: 0x4F3548 compares `record+0x1B0`, the
    /// era, 0x4F3639 `+0x1AC`, the class — the fields `era_class_year_key` sorts these lists by,
    /// so a boundary is always a real one), costing **13** each (slot 26 **0x4F39E0**: 40 / 27 /
    /// 14), no swatch, the year and the name in two columns. `tail` as for `garage_rows`: 1 from
    /// the accessor's own slot 15 (0x4F34D4) and from the merged list (0x4F4CDB).
    pub(crate) fn catalog_rows<'a>(&self, cars: impl ExactSizeIterator<Item = &'a nfs_formats::fedata::CarCatalogEntry>, select: Option<usize>, tail: bool) -> (Vec<ListRow>, Option<usize>) {
        let count = cars.len();
        let mut rows = Vec::new();
        let mut at = None;
        let mut prev: Option<(u32, u32)> = None;
        for (i, e) in cars.enumerate() {
            if Some(i) == select {
                at = Some(rows.len());
            }
            let last = i + 1 == count;
            rows.push(self.car_list_row(e, &mut prev, CarRowKind::Catalogue, false, last && tail));
        }
        (rows, at)
    }

    /// One car's row of either painter: its headings against the car above (`prev`, the
    /// `(era, class)` string ids), the year — the display name's first three characters, `'59`
    /// (the 3-byte copy at 0x4F5FAA…0x4F5FC4 / 0x4F3754…0x4F377A) — and the name from its fifth
    /// (`+4`, 0x4F6022 / 0x4F37DD). The `(SHORT)` modifier plays no part: it is the caption's.
    fn car_list_row(&self, e: &nfs_formats::fedata::CarCatalogEntry, prev: &mut Option<(u32, u32)>, kind: CarRowKind, rule_joins: bool, rule_tail: bool) -> ListRow {
        let key = (e.era_string_id, e.class_string_id);
        let s = |id: u32| self.fe.strings.get(id).unwrap_or_default().to_string();
        let headings = match *prev {
            Some(p) if p.0 == key.0 && p.1 == key.1 => vec![],
            Some(p) if p.0 == key.0 => vec![s(key.1)],
            _ => vec![s(key.0), s(key.1)],
        };
        *prev = Some(key);
        ListRow::Car(Box::new(CarRow {
            kind,
            banner: None,
            headings,
            year: e.display_name.chars().take(3).collect(),
            name: e.display_name.chars().skip(4).collect(),
            rule_joins,
            rule_tail,
        }))
    }
}

/// The dealership's current car, paint set and interior rows (`DealerCar.Car`, `.Colour`,
/// `.IntColour`). A change of car puts both colour rows back to 0 (0x4F30A4…0x4F3110).
#[derive(Debug, Clone, Copy, Default)]
pub(crate) struct DealerSel {
    pub(crate) car: usize,
    pub(crate) paint: usize,
    pub(crate) interior: usize,
}

impl DealerSel {
    /// `DealerCar.Car`'s slot 11, **0x4F3060**(`row`), on this state (`count` the list's size): a row
    /// past `count − 1` or below 0 becomes 0 (0x4F306D…0x4F3074), the car is set (0x4F0A30 → 0x4BC240),
    /// and when the row is **not** the current one and the accessor has been set before (`[+0x38]`,
    /// written 1 at 0x4F3110 by every earlier call, so in the port's flows always) both colour
    /// accessors take slot 11(0) (0x4F30B2…0x4F3108): paint and interior row 0. The same row again
    /// touches nothing (0x4F3094 clears `[+0x38]` first, so 0x4F30A9 skips the colours).
    pub(crate) fn slot11(&mut self, row: i64, count: usize) {
        let row = if row < 0 || row > count as i64 - 1 { 0 } else { row as usize };
        if row != self.car {
            *self = DealerSel { car: row, paint: 0, interior: 0 };
        }
    }
}

/// **0x4F0F50**'s comparator key: `(era_string_id, class_string_id, year)` at `+0x1B0`/`+0x1AC`/
/// `+0x1F8`, `year` the signed 16-bit word the comparator's own `cmp ax, word ptr […]` /
/// `setl` reads (0x4F1D75…0x4F1D86) — not the full record, so a tie on all three fields never
/// compares (0x4F1D8E `xor al, al`, matching [`era_class_year_sort`]'s `!(a<b) && !(b<a)` no-swap).
pub(crate) fn era_class_year_key(c: &nfs_formats::fedata::CarCatalogEntry) -> (u32, u32, i16) {
    (c.era_string_id, c.class_string_id, c.year as i16)
}

/// **The original's own exchange sort, byte for byte.** `0x4F0F50` (outer index `i` 0..n, inner
/// index `j` i+1..n) calls comparator **0x4F1D40** as `cmp(v[j], v[i])` and swaps `v[i]`/`v[j]`
/// the instant it answers true — not a min-tracking selection sort, and not stable: several `j`s
/// can each overwrite `v[i]` in turn, so a run of equal-keyed records lands in whatever order this
/// exact instruction-for-instruction walk produces, not their original file order (`Vec::sort*`,
/// stable or not, is not proven to reproduce it and is not used here). `dealer_cars` (`career.md`
/// §10.9 "Dealer / garage order", matched) and the `GenericCar.Car`/`GenericCar2.Car` catalogue
/// lists (`0x4F3E40`'s six lists, all six sorted with this same call at 0x4F42A1…0x4F42DC) all go
/// through this one routine. Generic over the element so the same walk serves both an owned
/// `Vec<CarCatalogEntry>` (the catalogue lists) and a `Vec<&CarCatalogEntry>` (`dealer_cars`).
pub(crate) fn era_class_year_sort<T>(v: &mut [T], key: impl Fn(&T) -> (u32, u32, i16)) {
    for i in 0..v.len() {
        for j in i + 1..v.len() {
            if key(&v[j]) < key(&v[i]) {
                v.swap(i, j);
            }
        }
    }
}

/// The accessor index `row` visually belongs to, in a `combo_rows` list that may carry
/// `Header`/`GroupHeading` rows (`garage_rows`, `catalog_rows`, §4.144) ahead of the row they
/// head — the original's own accessor never indexes those separately: one heading is *extra
/// height on the same car's row* (its row painter draws the heading, then the row, in the one
/// call `slot26`'s taller answer made room for — 0x4F5D48…0x4F5DB3, 0x4F3548…0x4F3655), not a
/// second selectable entry. So `combo_rows`'s own row numbering (needed for the on-screen hit
/// test and scroll math, which does treat every pushed `ListRow` as its own band) is not the
/// accessor's index, and `combo_select`'s `set_accessor(name, delta)` needs the *car* delta, not
/// the *row* delta, whenever headings are present — a click landing inside a heading band belongs
/// to the row right after it (the same visual block), so `row` is snapped forward to the next
/// non-heading row before it is counted. A no-op (returns `row` unchanged) on any list with no
/// headings. The car lists (`garage_rows`, `catalog_rows`) no longer push heading rows at all —
/// their headings are part of each `ListRow::Car`, the way the painters draw them — so on those
/// it is the identity too; it stays for any list that still carries `Header`/`GroupHeading` rows.
pub(crate) fn selectable_index(rows: &[ListRow], row: usize) -> i32 {
    if rows.is_empty() {
        return 0;
    }
    let is_heading = |r: &ListRow| matches!(r, ListRow::Header(..) | ListRow::GroupHeading(_));
    let snapped = (row..rows.len()).find(|&i| !is_heading(&rows[i])).unwrap_or(rows.len() - 1);
    rows[..=snapped].iter().filter(|r| !is_heading(r)).count() as i32 - 1
}

/// **`GenericCar.Car`'s own dealer-availability admit rule — the `[0x6919EC]` `+0x204` question left
/// open earlier, resolved by a fresh disassembly of 0x4F4087…0x4F41B7 (`0x4F3E40`'s per-record kind-0
/// arm) and cross-checked against the shipped `nfs5.car` data and a live original capture.**
///
/// The arm taken is `Game.GameType == 4` (career/Evolution, `edi`/`[esp+0x18]` compared against the
/// same `4` the append step reuses as its pointer stride) vs. every other value:
///
/// * `GameType == 4` (0x4F4093…0x4F40A5): only `flag == 2` is excluded — `flag ∈ {0, 1, 3}` all
///   reach the append at 0x4F40A7. Matches `career.md` §10.5's dealer list, which is the *other*
///   `+0x204` reader and excludes `{2, 3}` — the two are deliberately different: the dealer also
///   drops the three "Factory Driver" duplicates (`flag == 3`: `FBoxster`/`F901`/`F996`, the shipped
///   file's own literal duplicate `display_name` of an existing racing car), but Evolution's own
///   catalogue keeps them (they *are* what a Factory Driver mission is set up to race).
/// * any other `GameType` (0x4F4166…0x4F41B7, QuickRace/Knockout/QuickKnockout and — unreached by any
///   shipped `.lay` in this port — Multiplayer): `flag == 0` or `flag == 2` admit unconditionally
///   (0x4F4170/0x4F4176); `flag == 1` — the *majority*, 69 of 87 kind-0 records — only when
///   `GameType == 3` (Multiplayer) or the `[0x691A04]` cheat byte is set (0x4F4182/0x4F4178); `flag
///   == 3` never (0x4F4187…0x4F418B, checked even after the cheat bypass). `[0x691A04]`'s only
///   *setter* in the whole image is a single `mov byte,1; ret` micro-function at **0x4F4440**, whose
///   one caller is **0x50DD70**, `modes.md`'s own `CHEATALLCARS` — "the three callbacks no shipped
///   `.lay` names" — so on any reachable QuickRace/Knockout/QuickKnockout screen the byte is always
///   0 and `flag == 1` records are always excluded. Not ported: no cheat-code entry point exists in
///   this port for `CHEATALLCARS` to hang off.
///
/// **Confirmed against the live original, not just the disassembly**: era/class/year-sorting the
/// `GameType == 0` (QuickRace) survivors of `nfs5.car` (flag ∈ {0, 2} only, 11 + 4 of 87 records)
/// lands row 0 on **`'59 356 A 1600 Super Convertible D`** — matching
/// `REFERENCE-2026-09-28.md`'s "Pass 10" `QuickRace(a)` capture of the *original*'s default car,
/// read there as `356 A Convertible`. `b5f1896e`'s earlier fix instead matched the *unfiltered*
/// kind-0 sort's row 0, `'50 356 1100 Cabriolet` (`flag == 1`, year 1950) — a different, wrong car
/// that superficially reads the same at a glance ("356", the earliest era) but is not what the
/// original's own screenshot names. This supersedes that reading; `b5f1896e`'s fix to the *sort
/// itself* (era/class/year, exchange, not `Vec::sort_by_key(year)`) and to `reset_track_rows`
/// resetting `car_idx` on every `SETTYPE*` both still stand, unchanged.
///
/// `all_cars` stands for the `[0x691A04]` byte: TEST GLUE `NFS_ALL_CARS=1` sets it (the original's only
/// setter is the `CHEATALLCARS` cheat, which this port has no code entry for), so the quick race, the
/// knockouts and the rest list every flag-1 car too; flag 3 stays out (0x4F4187, read after the bypass)
/// and the career arm does not read the byte.
fn dealer_flag_admitted(flag: u16, game_type: u8, all_cars: bool) -> bool {
    if game_type == game_type::TOURNAMENT {
        flag != 2
    } else {
        match flag {
            0 | 2 => true,
            1 => game_type == game_type::NETWORK || all_cars, // Multiplayer, or the `[0x691A04]` byte (0x4F4182 / 0x4F4178)
            _ => false,
        }
    }
}

/// The garage index `OwnedCars.Car` stands on (0x4F5A20): the career's selection clamped to the garage, 0 for an empty
/// one (whose `garage.get` then answers nothing).
pub(crate) fn garage_sel(c: &CareerUi) -> usize {
    c.car_sel.min(c.career.garage.len().saturating_sub(1))
}

/// **The car's model is on disk**: `"<GameData/CarModel/><record+0x7F>.crp"` exists — 0x4F3E40's own
/// test, `sprintf("%s%s.crp", [0x65B300], record+0x7F)` (format 0x5DA754) then the file probe 0x59DC30, at
/// 0x4F40D1…0x4F40FA (career arm) and 0x4F41B7…0x4F41E6 (every other arm). The original lets a record
/// into the opponent candidates `[0x6919F0]` (and, outside the career, `GenericCar2.Car`'s `[0x6919F4]`)
/// only when it passes, and **0x4F4450** — "the car is in `[0x6919F0]`" — is what `PLAYGAME` (0x4D5730)
/// tests the picked car with at 0x4D5808 before a quick race / knockout starts: a car without its model
/// raises **825** ("You selected the %s. You will need to download this car to Race.", 0x4D5828) and the
/// race does not start. The sim is not tested: a missing `.sim` falls back to `default.sim` (0x49C7D4).
pub(crate) fn model_on_disk(model_dir: &std::path::Path, c: &nfs_formats::fedata::CarCatalogEntry) -> bool {
    nfs_assets::GamePaths::find_file(model_dir, &format!("{}.crp", c.model)).is_some()
}

/// `GenericCar.Car`'s own list, `[0x6919EC]` — kind-0 records the current `Game.GameType` admits
/// ([`dealer_flag_admitted`]), 0x4F0F50-sorted. Shared by [`FeCatalogues::set_cars`] and the initial
/// `FeCatalogues` construction, which needs the filtered/sorted vector before a `FeCatalogues` exists yet (to
/// resolve `NFS_FE_CAR`'s starting index).
///
/// PORT-DEVIATION D68: a record whose model is not on disk ([`model_on_disk`]) is left out. The original
/// appends to `[0x6919EC]` before its model test (0x4F418D…0x4F41B3, the test follows at 0x4F41B7) and
/// lists such a car — on the retail disc the four bonus cars (`+0x204 == 2`: 959, 928 GTS, GT2, GT3, whose
/// `.crp` EA left for a download) — then refuses the start with 825 (0x4D5808 → 0x4D5864). The port moves
/// that same 0x4F4450 test into the list. On data that has every model (the repack) the list is unchanged.
pub(crate) fn generic_car_list(catalog: &[nfs_formats::fedata::CarCatalogEntry], game_type: u8, model_dir: &std::path::Path) -> Vec<nfs_formats::fedata::CarCatalogEntry> {
    let all_cars = nfs_game::config::cfg().nfs_all_cars.is_on();
    let mut v: Vec<_> = catalog
        .iter()
        .filter(|c| c.kind == 0 && dealer_flag_admitted(c.dealer_flag_204, game_type, all_cars) && model_on_disk(model_dir, c))
        .cloned()
        .collect();
    era_class_year_sort(&mut v, era_class_year_key);
    v
}

/// `GenericCar2.Car`'s own list `[0x6919F4]` for the chronicle `year`: kind-0 records released by `year`
/// (0x4F4126…0x4F4156, `chronicle_year >= record+0x1F8`), 0x4F0F50-sorted. PORT-DEVIATION D68: only those
/// whose model is on disk ([`model_on_disk`]). The original's career arm appends here past the model test
/// (0x4F40FA jumps over the `[0x6919F0]` append only), its other arm only after it (0x4F41E6).
pub(crate) fn generic_car2_list(catalog: &[nfs_formats::fedata::CarCatalogEntry], year: i32, model_dir: &std::path::Path) -> Vec<nfs_formats::fedata::CarCatalogEntry> {
    let mut v: Vec<_> = catalog.iter().filter(|c| c.kind == 0 && c.year as i32 <= year && model_on_disk(model_dir, c)).cloned().collect();
    era_class_year_sort(&mut v, era_class_year_key);
    v
}

/// **0x4F0F50/0x4F1D40 against the shipped `nfs5.car`**, pinning the exchange sort's exact,
/// non-stable output — not merely "row 0 matches" (`b5f1896e`'s own weaker check). Computed
/// independently in Python from the same file (era/class/year at `+0x1B0`/`+0x1AC`/`+0x1F8`, the
/// same instruction-for-instruction exchange walk) and cross-checked against `career.md` §10.9's
/// already-`matched` dealer-list comparator citation. Rows 10…14 (the big 1956 356 A cluster) are
/// the load-bearing ones: a plain `Vec::sort_by_key` on the same three-tuple key would leave that
/// cluster in file order, which is not what this walk produces.
#[cfg(test)]
mod catalogue_order_tests {
    use super::{era_class_year_key, era_class_year_sort};
    use nfs_assets::GamePaths;

    #[test]
    fn the_exchange_sort_matches_the_original_instruction_for_instruction() {
        let Ok(paths) = GamePaths::locate() else { return };
        let Ok(bytes) = std::fs::read(paths.fe_data().join("Data").join("nfs5.car")) else { return };
        let Ok(catalog) = nfs_formats::fedata::parse_car_catalog(&bytes) else { return };
        let mut cars: Vec<_> = catalog.into_iter().filter(|c| c.kind == 0).collect();
        era_class_year_sort(&mut cars, era_class_year_key);
        assert_eq!(cars.len(), 87, "the shipped file has 87 kind-0 racing records");
        let want = [
            "'50 356 1100 Cabriolet",
            "'50 356 1100 Coupé Ferdinand",
            "'51 356 1300 Cabriolet",
            "'51 356 1300 Coupé",
            "'52 356 1500 Cabriolet",
            "'52 356 1500 Coupé",
            "'53 356 1500 Super Cabriolet",
            "'53 356 1500 Super Coupé",
            "'54 356 1300 Super Cabriolet",
            "'54 356 1300 Super Coupé",
            "'56 356 A 1300 Super Cabriolet",
            "'56 356 A 1300 Super Coupé",
            "'56 356 A 1600 Cabriolet",
            "'56 356 A 1600 Coupé",
            "'56 356 A 1600 Super Cabriolet",
        ];
        let got: Vec<&str> = cars.iter().take(want.len()).map(|c| c.display_name.as_str()).collect();
        assert_eq!(got, want);
    }
}

/// `FEGenericCarAccessor`'s own slot 26 (0x4F39E0, `catalog_rows`'s doc) and the row-space vs.
/// car-index bug it would otherwise carry into `combo_select` (`selectable_index`'s doc).
#[cfg(test)]
mod catalog_heading_tests {
    use super::{selectable_index, ListRow};

    fn heading(s: &str) -> ListRow {
        ListRow::Header(s.to_string(), false)
    }
    fn text(s: &str) -> ListRow {
        ListRow::Text(s.to_string())
    }

    /// Two era/class groups: `[Head(A), Head(A), car0, car1, Head(B), Head(B), car2, car3, car4]`
    /// — the exact shape `catalog_rows` builds for two 40 px group starts.
    fn two_groups() -> Vec<ListRow> {
        vec![
            heading("era A"), heading("class A"), text("car0"), text("car1"),
            heading("era B"), heading("class B"), text("car2"), text("car3"), text("car4"),
        ]
    }

    #[test]
    fn a_flat_list_has_no_headings_to_skip() {
        let rows = vec![text("a"), text("b"), text("c")];
        for i in 0..rows.len() {
            assert_eq!(selectable_index(&rows, i), i as i32, "row {i} is its own car index with no headings");
        }
    }

    #[test]
    fn every_row_in_a_group_resolves_to_its_own_car() {
        let rows = two_groups();
        // car0's own row (index 2) and both headings ahead of it (0, 1) all belong to car 0 —
        // a click on the heading band is a click on the row right after it (§4.144's one visual
        // block, one accessor index).
        assert_eq!(selectable_index(&rows, 0), 0, "era A heading -> car0");
        assert_eq!(selectable_index(&rows, 1), 0, "class A heading -> car0");
        assert_eq!(selectable_index(&rows, 2), 0, "car0's own row");
        assert_eq!(selectable_index(&rows, 3), 1, "car1, no heading of its own");
        assert_eq!(selectable_index(&rows, 4), 2, "era B heading -> car2");
        assert_eq!(selectable_index(&rows, 5), 2, "class B heading -> car2");
        assert_eq!(selectable_index(&rows, 6), 2, "car2's own row");
        assert_eq!(selectable_index(&rows, 7), 3, "car3");
        assert_eq!(selectable_index(&rows, 8), 4, "car4");
    }

    /// The bug `selectable_index` exists to fix: without it, `combo_select`'s plain `row − cur`
    /// would feed `set_accessor` a delta of 5 (rows 7 − 2) for a car0 -> car3 click, three more
    /// than the real car-index delta of 3 (3 − 0) — wrapping a 5-car garage back onto car0 instead
    /// of landing on car3.
    #[test]
    fn the_row_delta_would_have_overshot_the_car_delta() {
        let rows = two_groups();
        let (from_row, to_row) = (2, 7); // car0's row -> car3's row
        let row_delta = to_row as i32 - from_row as i32;
        let car_delta = selectable_index(&rows, to_row) - selectable_index(&rows, from_row);
        assert_eq!(row_delta, 5);
        assert_eq!(car_delta, 3, "the real step is three cars, not five rows");
        assert_ne!(row_delta, car_delta);
    }
}

/// The `[0x6919EC]` `+0x204` dealer-availability admit rule ([`dealer_flag_admitted`]/
/// [`generic_car_list`]).
#[cfg(test)]
mod dealer_flag_tests {
    use super::{dealer_flag_admitted, generic_car_list};
    use nfs_assets::GamePaths;

    /// The two arms read off 0x4F4087…0x4F41B7, flag by flag: career (`GameType == 4`) admits
    /// everything but the bonus cars (flag 2); QuickRace/Knockout/QuickKnockout (any other
    /// `GameType` the port reaches) admit only flag 0/2 — flag 1 (the majority) needs Multiplayer
    /// (`GameType == 3`, unreached by any shipped `.lay` here) and flag 3 (the Factory Driver
    /// duplicates) never passes this arm at all.
    #[test]
    fn the_two_arms_by_flag() {
        assert_eq!([0, 1, 2, 3].map(|f| dealer_flag_admitted(f, 4, false)), [true, true, false, true], "career");
        assert_eq!([0, 1, 2, 3].map(|f| dealer_flag_admitted(f, 0, false)), [true, false, true, false], "quick race");
        assert_eq!([0, 1, 2, 3].map(|f| dealer_flag_admitted(f, 1, false)), [true, false, true, false], "quick knockout");
        assert_eq!([0, 1, 2, 3].map(|f| dealer_flag_admitted(f, 2, false)), [true, false, true, false], "knockout");
        assert_eq!([0, 1, 2, 3].map(|f| dealer_flag_admitted(f, 3, false)), [true, true, true, false], "multiplayer");
        // the `[0x691A04]` byte (TEST GLUE `NFS_ALL_CARS`): flag 1 joins every arm but the career's, flag 3 never
        for t in 0..=3 {
            assert_eq!([0, 1, 2, 3].map(|f| dealer_flag_admitted(f, t, true)), [true, true, true, false], "all cars, type {t}");
        }
        assert_eq!([0, 1, 2, 3].map(|f| dealer_flag_admitted(f, 4, true)), [true, true, false, true], "all cars, career");
    }

    /// Against the shipped `nfs5.car`: QuickRace's filtered, sorted catalogue's row 0 is `'59 356 A
    /// 1600 Super Convertible D` — matching `REFERENCE-2026-09-28.md`'s "Pass 10" `QuickRace(a)`
    /// capture of the *original*'s own default car (read there as `356 A Convertible`), not
    /// `b5f1896e`'s unfiltered `'50 356 1100 Cabriolet`. Also pins the much smaller row count (15
    /// of 87 kind-0 records: 11 flag-0 + 4 flag-2) — the over-inclusion the "many duplicates" user
    /// report was seeing in the drop-down.
    #[test]
    fn quickrace_catalogue_against_the_shipped_file() {
        let Ok(paths) = GamePaths::locate() else { return };
        let Ok(bytes) = std::fs::read(paths.fe_data().join("Data").join("nfs5.car")) else { return };
        let Ok(catalog) = nfs_formats::fedata::parse_car_catalog(&bytes) else { return };
        let dir = paths.car_model_dir();
        let cars = generic_car_list(&catalog, 0, &dir);
        // the retail disc lacks the four bonus cars' models (PORT-DEVIATION D68): 11 there
        let bonus_models = catalog.iter().filter(|c| c.kind == 0 && c.dealer_flag_204 == 2 && super::model_on_disk(&dir, c)).count();
        assert_eq!(cars.len(), 11 + bonus_models);
        assert_eq!(cars[0].display_name, "'59 356 A 1600 Super Convertible D");
        // the three shipped display-name duplicates (a flag-0/1 racing car and its flag-3 Factory
        // Driver twin) never both show through this arm — at most one of each pair survives
        for name in ["'73 911 Carrera RS 2.7 Coupe", "'97 Boxster", "'00 911 Turbo (996)"] {
            assert!(cars.iter().filter(|c| c.display_name == name).count() <= 1, "{name}");
        }
    }

    /// PORT-DEVIATION D68: a model directory holding every kind-0 `.crp` but the bonus cars' (the retail
    /// disc's case) — `GenericCar.Car` and `GenericCar2.Car` lose exactly those four records, and a
    /// directory with all of them keeps every list as it was. The names are matched ignoring case
    /// (`GT2` → `gt2.crp` on the repack).
    #[test]
    fn a_car_without_its_model_is_not_listed() {
        let Ok(paths) = GamePaths::locate() else { return };
        let Ok(bytes) = std::fs::read(paths.fe_data().join("Data").join("nfs5.car")) else { return };
        let Ok(catalog) = nfs_formats::fedata::parse_car_catalog(&bytes) else { return };
        let dir = std::env::temp_dir().join(format!("ou-d68-models-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        for c in catalog.iter().filter(|c| c.kind == 0) {
            std::fs::write(dir.join(format!("{}.crp", c.model.to_ascii_lowercase())), b"").unwrap();
        }
        let full = generic_car_list(&catalog, 0, &dir);
        let full2 = super::generic_car2_list(&catalog, 2100, &dir);
        assert_eq!(full.len(), 15);
        assert_eq!(full2.len(), 87);
        for c in catalog.iter().filter(|c| c.kind == 0 && c.dealer_flag_204 == 2) {
            std::fs::remove_file(dir.join(format!("{}.crp", c.model.to_ascii_lowercase()))).unwrap();
        }
        let cut = generic_car_list(&catalog, 0, &dir);
        let cut2 = super::generic_car2_list(&catalog, 2100, &dir);
        let _ = std::fs::remove_dir_all(&dir);
        let names = |v: &[nfs_formats::fedata::CarCatalogEntry]| v.iter().map(|c| c.display_name.clone()).collect::<Vec<_>>();
        let keep = |v: &[nfs_formats::fedata::CarCatalogEntry]| v.iter().filter(|c| c.dealer_flag_204 != 2).map(|c| c.display_name.clone()).collect::<Vec<_>>();
        assert_eq!(names(&cut), keep(&full), "the bonus cars leave, the order of the rest stays");
        assert_eq!(cut.len(), 11);
        // the same records; 0x4F0F50's exchange sort is not stable, so a shorter input may order the
        // equal-key ones differently, as the original's own sort after its filter does
        let (mut a, mut b) = (names(&cut2), keep(&full2));
        a.sort();
        b.sort();
        assert_eq!(a, b);
        assert_eq!(cut2.len(), 83);
    }
}

#[cfg(test)]
mod dealer_sel_tests {
    use super::DealerSel;

    /// 0x4F3060: a new row puts both colour rows back to 0; the same row keeps them; a row out of
    /// range is 0; the list's head (0x4F3E40) is slot 11(0).
    #[test]
    fn slot_11_resets_the_colours_only_on_a_new_car() {
        let mut d = DealerSel { car: 3, paint: 2, interior: 1 };
        d.slot11(3, 10);
        assert_eq!((d.car, d.paint, d.interior), (3, 2, 1));
        d.slot11(4, 10);
        assert_eq!((d.car, d.paint, d.interior), (4, 0, 0));
        d.paint = 5;
        d.slot11(10, 10);
        assert_eq!((d.car, d.paint), (0, 0));
        d.car = 2;
        d.paint = 1;
        d.slot11(-1, 10);
        assert_eq!((d.car, d.paint), (0, 0));
        d.paint = 1;
        d.slot11(0, 0);
        assert_eq!((d.car, d.paint), (0, 1), "already on row 0: nothing moves");
    }
}
