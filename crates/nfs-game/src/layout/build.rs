//! A screen's load: its file, fonts, shapes, icons and the layouts it embeds (`LayoutScreen`).

use super::*;

impl LayoutScreen {
    /// ENHANCEMENT E53: rebuild the screen's fonts whose atlas was made with E53 at the other setting ([`BitmapFont::refresh`]),
    /// so turning the switch takes effect on the screen showing. Every screen keeps fonts of its own, so this goes through the
    /// background screen and every embedded layout too (open or closed: the `NFS5.PANEL` / radio-group screens, among them the
    /// options' tabs and the enhancement panel's page), or a switch made from the panel left those in the old letters until
    /// they were loaded again (ENH-FONT-LIVE).
    pub fn refresh_fonts(&mut self, r: &mut Renderer) {
        // ISS36-VRAM-LEAK: what it makes is the screen's own (given back when the screen is dropped)
        self.own(r, |s, r| s.refresh_fonts_owned(r))
    }

    pub(super) fn refresh_fonts_owned(&mut self, r: &mut Renderer) {
        for f in self.fonts.values_mut() {
            f.refresh(r);
        }
        if let Some(b) = self.background.as_mut() {
            b.refresh_fonts(r);
        }
        for g in self.groups.values_mut() {
            g.refresh_fonts(r);
        }
        if let Some(e) = self.end_of_era.as_mut() {
            e.refresh_fonts(r);
        }
        if let Some(t) = self.career_tabs.as_mut() {
            t.refresh_fonts(r);
        }
    }

    /// TEST GLUE (ENH-FONT-LIVE): the screen's fonts with its background's and its embedded layouts': how many there are and
    /// how many draw E53's open font.
    #[cfg(test)]
    pub(crate) fn open_font_count(&self) -> (usize, usize) {
        let mut n = (self.fonts.len(), self.fonts.values().filter(|f| f.open_px().is_some()).count());
        for s in self.background.iter().chain(self.groups.values()) {
            let (a, b) = s.open_font_count();
            n = (n.0 + a, n.1 + b);
        }
        n
    }

    /// Load `FEData/Layouts/<name>.lay`, the background screen it names, and every `.fsh` entry
    /// they reference.
    pub fn load(r: &mut Renderer, paths: &GamePaths, name: &str) -> anyhow::Result<Self> {
        Self::owned_load(r, |r| Self::load_owned(r, paths, name))
    }

    /// ISS36-VRAM-LEAK: a screen loaded by `load` with what the load made as its own (under a barrier: a screen loaded while a race's
    /// capture is open is not the race's).
    pub(super) fn owned_load(r: &mut Renderer, f: impl FnOnce(&mut Renderer) -> anyhow::Result<Self>) -> anyhow::Result<Self> {
        r.capture_barrier();
        r.capture_begin();
        let out = f(r);
        let made = r.capture_end();
        r.capture_end();
        match out {
            Ok(mut s) => {
                s.gpu.append(made);
                Ok(s)
            }
            Err(e) => {
                r.release_set(made);
                Err(e)
            }
        }
    }

    /// ISS36-VRAM-LEAK: run `f`, and what it makes is this screen's own (under a barrier, as [`Self::owned_load`]).
    pub(super) fn own<T>(&mut self, r: &mut Renderer, f: impl FnOnce(&mut Self, &mut Renderer) -> T) -> T {
        r.capture_barrier();
        r.capture_begin();
        let out = f(self, r);
        let made = r.capture_end();
        r.capture_end();
        self.gpu.append(made);
        out
    }

    pub(super) fn load_owned(r: &mut Renderer, paths: &GamePaths, name: &str) -> anyhow::Result<Self> {
        let controls = Arc::new(load_controls(paths));
        let fe_strings = Arc::new(crate::enhanced::port_strings(load_strings(paths)));
        let mut screen = Self::load_one(r, paths, name, controls.clone(), fe_strings.clone())?;
        if let Some(bg) = screen.layout.screen().and_then(|s| s.get("screen")).and_then(background_layout) {
            match Self::load_one(r, paths, bg, controls, fe_strings) {
                Ok(mut b) => {
                    // a background screen never draws the pointer — the screen in front of it does
                    b.cursor_ms = u32::MAX;
                    screen.background = Some(Box::new(b));
                }
                Err(e) => tracing::debug!(background = bg, error = %e, "background screen unavailable"),
            }
        }
        Self::load_children(r, paths, &mut screen, 0);
        Ok(screen)
    }

    /// The layouts a screen's widgets embed, loaded into [`groups`](Self::groups).
    ///
    /// Two classes carry a `filename`. `NFS5.RADIOGROUP` has nothing else — `Radio Group.Ctr`
    /// gives it that one attribute and no drawable part — and `NFS5.PANEL` is the container the
    /// tabbed screens are built from; `Panel.ctr`'s own comment says so ("A lot of the work for
    /// this is done through code. It will load up and display the lay file given").
    ///
    /// The original's panel: **0x4CEA40** reads `data.filename` into `[panel+0x148]`; **0x4CEA90**
    /// calls the layout loader 0x4E1200 with it, keeps the screen in `[panel+0x14C]`, parents it
    /// (`[loaded+0xD0] = panel`) and forces its `moveable` attribute to 1; **0x4CEBC0**, the
    /// per-frame tick, does *nothing at all* when `[panel+0x14C]` is null and otherwise runs the
    /// loaded screen's own tick and carries the parent's transition into it; **0x4CECE0** keeps it
    /// at the panel's position — it moves the panel by the delta (0x525310 / 0x4C8760) and then
    /// hands the panel's new position to the loaded screen (0x525330 and its vtable +0x3C).
    ///
    /// That last one is why the sub-layout is drawn **offset by the panel's `pos`**, and the files
    /// agree: `usedcarparts.lay` is a 448×183 screen whose widgets run 0..444 in x and 0..179 in y,
    /// and `usedcars.lay` §19 places it at (96, 182) with `size=440+8,175+8` — the same box.
    ///
    /// Two levels deep in the shipped data: `Options.lay` embeds `controllers`, which embeds
    /// `controllertabs` and six more. The depth cap is this port's own guard, not a rule of the
    /// original.
    /// Open or close the `NFS5.PANEL` named `name`, here or in any panel this screen holds —
    /// a panel's slot 27 load (0x4CEA90, `[panel+0x14C]` from the layout loader) the first time it
    /// opens, then 0x4CEC60 (show) or 0x4CEC50 (hide). Answers whether the panel was found.
    pub fn set_panel(&mut self, r: &mut Renderer, paths: &GamePaths, name: &str, open: bool) -> bool {
        // ISS36-VRAM-LEAK: what it makes is the screen's own (given back when the screen is dropped)
        self.own(r, |s, r| s.set_panel_owned(r, paths, name, open))
    }

    pub(super) fn set_panel_owned(&mut self, r: &mut Renderer, paths: &GamePaths, name: &str, open: bool) -> bool {
        let found = self.layout.elements.iter().position(|e| e.class == "NFS5.PANEL" && e.get("name").is_some_and(|n| n.eq_ignore_ascii_case(name)));
        if let Some(i) = found {
            if !open {
                self.closed.insert(i);
                return true;
            }
            self.closed.remove(&i);
            if !self.groups.contains_key(&i)
                && let Some(file) = self.layout.elements[i].get("filename").map(str::to_string)
            {
                match Self::load_one(r, paths, &file, self.controls.clone(), self.fe_strings.clone()) {
                    Ok(mut g) => {
                        g.set_overlay(true);
                        Self::load_children(r, paths, &mut g, 1);
                        g.hud_preview = self.hud_preview.clone();
                        self.inherit_deadzone(&mut g);
                        self.groups.insert(i, Box::new(g));
                    }
                    Err(e) => {
                        tracing::debug!(file, error = %e, "panel layout unavailable");
                        self.closed.insert(i);
                    }
                }
            }
            return true;
        }
        let mut keys: Vec<usize> = self.groups.keys().copied().collect();
        keys.sort_unstable();
        keys.into_iter().any(|k| self.groups.get_mut(&k).is_some_and(|g| g.set_panel(r, paths, name, open)))
    }

    /// ENHANCEMENT framework (`crate::enhanced`): replace the content of the `NFS5.PANEL` named
    /// `name` (here or in a panel this screen holds) with the layout `file` — the «Улучшения» panel's
    /// page button. The panel keeps its place and its open / closed state. Answers whether found.
    pub fn swap_panel(&mut self, r: &mut Renderer, paths: &GamePaths, name: &str, file: &str) -> bool {
        // ISS36-VRAM-LEAK: what it makes is the screen's own (given back when the screen is dropped)
        self.own(r, |s, r| s.swap_panel_owned(r, paths, name, file))
    }

    pub(super) fn swap_panel_owned(&mut self, r: &mut Renderer, paths: &GamePaths, name: &str, file: &str) -> bool {
        let found = self.layout.elements.iter().position(|e| e.class == "NFS5.PANEL" && e.get("name").is_some_and(|n| n.eq_ignore_ascii_case(name)));
        if let Some(i) = found {
            if let Ok(mut g) = Self::load_one(r, paths, file, self.controls.clone(), self.fe_strings.clone()) {
                g.set_overlay(true);
                Self::load_children(r, paths, &mut g, 1);
                g.hud_preview = self.hud_preview.clone();
                self.inherit_deadzone(&mut g);
                self.groups.insert(i, Box::new(g));
                // the new group read the pointer's absolute pair for itself; hand it over again
                let at = self.cursor;
                self.place_cursor(at);
            }
            return true;
        }
        let mut keys: Vec<usize> = self.groups.keys().copied().collect();
        keys.sort_unstable();
        keys.into_iter().any(|k| self.groups.get_mut(&k).is_some_and(|g| g.swap_panel(r, paths, name, file)))
    }

    pub(super) fn load_children(r: &mut Renderer, paths: &GamePaths, screen: &mut Self, depth: usize) {
        if depth >= 4 {
            return;
        }
        let embedded = |class: &str| class == "NFS5.RADIOGROUP" || class == "NFS5.PANEL";
        let want: Vec<(usize, String, String)> = screen
            .layout
            .elements
            .iter()
            .enumerate()
            .filter(|(_, e)| embedded(&e.class))
            .filter_map(|(i, e)| e.get("filename").filter(|f| !f.is_empty()).map(|f| (i, e.class.clone(), f.to_string())))
            .collect();

        // the tab strips first: a strip's buttons are what say which panel of *this* screen is open
        for (i, class, file) in want.iter().filter(|(_, c, _)| c == "NFS5.RADIOGROUP") {
            let _ = class;
            match Self::load_one(r, paths, file, screen.controls.clone(), screen.fe_strings.clone()) {
                Ok(mut g) => {
                    g.set_overlay(true);
                    Self::load_children(r, paths, &mut g, depth + 1);
                    g.hud_preview = screen.hud_preview.clone();
                    screen.groups.insert(*i, Box::new(g));
                }
                Err(e) => tracing::debug!(file, error = %e, "tab strip unavailable"),
            }
        }

        // every `panel=` a tab button carries, here or in a strip this screen embeds, and whether
        // that button is the selected one
        let mut claimed: HashMap<String, bool> = HashMap::new();
        let mut note = |es: &[nfs_formats::lay::Element]| {
            for e in es {
                if let Some(name) = e.get("panel").filter(|n| !n.is_empty()) {
                    let sel = e.get("state") == Some("selected");
                    let slot = claimed.entry(name.to_ascii_uppercase()).or_insert(false);
                    *slot |= sel;
                }
            }
        };
        note(&screen.layout.elements);
        for g in screen.groups.values() {
            note(&g.layout.elements);
        }

        for (i, class, file) in want.iter().filter(|(_, c, _)| c == "NFS5.PANEL") {
            let _ = class;
            let name = screen.layout.elements[*i].get("name").unwrap_or("").to_ascii_uppercase();
            // a panel a tab button owns is up only while that button is the selected one
            // (0x4D02E0: selecting a tab calls its panel's load, vtable +0x6C = 0x4CEA90, and then
            // shows it, 0x4CEC60). Exactly one button per shipped strip carries `state=selected`.
            if claimed.get(&name) == Some(&false) {
                screen.closed.insert(*i);
                continue;
            }
            // and the one panel the *screen* hides on entry: `Audio.lay`'s CD player, hidden at
            // 0x511A85 (`0x4CEC50` on the `ID_PLAYLISTPANEL` it looks up at 0x511A45). Its own
            // `audioreal.lay` carries the `SHOWPLAYLISTPANEL` callback that raises it.
            if name == "ID_PLAYLISTPANEL" {
                screen.closed.insert(*i);
                continue;
            }
            match Self::load_one(r, paths, file, screen.controls.clone(), screen.fe_strings.clone()) {
                Ok(mut g) => {
                    g.set_overlay(true);
                    Self::load_children(r, paths, &mut g, depth + 1);
                    g.hud_preview = screen.hud_preview.clone();
                    screen.groups.insert(*i, Box::new(g));
                }
                // A panel whose file will not load draws **nothing, correctly**: 0x4CEA90 hands
                // the name to the loader 0x4E1200 and keeps what comes back in `[panel+0x14C]`,
                // and 0x4CEBC0 returns at once when that is null. `Controllers.lay` §6 is the
                // shipped case — `filename=predefkeys` and no `predefkeys.lay` in the install,
                // and no tab button names that panel either, so nothing ever selects it.
                Err(e) => {
                    tracing::debug!(file, error = %e, "panel layout unavailable");
                    screen.closed.insert(*i);
                }
            }
        }
        screen.closed_at_load = screen.closed.clone();
        // a group is loaded after its parent read `NFS_FE_CURSOR`, and it read the same absolute
        // pair for itself — push the parent's pointer down again, now that the offsets are known
        let at = screen.cursor;
        screen.place_cursor(at);
    }

    /// The screen attributes (section 0: `screen`, `room`, `callbacklist`, `musicfile`, …) of the
    /// layout `name`, without building it. 0x4E0F90 makes the screen object when 0x4D5DF0 puts it
    /// on a layer's `+4`, and 0x4D1BD0 reads these from it at once (slots 0x84…0x94); the widgets
    /// are built only at the swap (slot 0x74, 0x4E0920 → 0x4E0840 → 0x5284A0).
    pub fn screen_attrs(paths: &GamePaths, name: &str) -> Option<nfs_formats::lay::Element> {
        let text = Self::layout_text(paths, name).ok()?;
        Layout::parse(&text).screen().cloned()
    }

    pub(super) fn load_one(r: &mut Renderer, paths: &GamePaths, name: &str, controls: Arc<ControlLibrary>, fe_strings: Arc<Strings>) -> anyhow::Result<Self> {
        // ISS36-VRAM-LEAK: every screen (an embedded one, a background) owns what its own load made
        Self::owned_load(r, |r| {
            let text = Self::layout_text(paths, name)?;
            let layout = Layout::parse(&text);
            Self::build_one(r, paths, name, layout, controls, fe_strings)
        })
    }

    /// The text of the layout file `name` as the loader reads it (0x4E1200), with the port's own
    /// additions spliced in when they are enabled, and `location.lay`'s police row (PORT-DEVIATION
    /// D72) in every run.
    pub(super) fn layout_text(paths: &GamePaths, name: &str) -> anyhow::Result<String> {
        let dir = paths.fe_data().join("Layouts");
        // 0x4E1281…0x4E12EF: the loader searches the name for `.lay` and appends it only when it
        // is not already there. Both spellings ship — `filename=audio` and `filename=gearratio.lay`.
        let file = if name.to_ascii_lowercase().contains(".lay") { name.to_string() } else { format!("{name}.lay") };
        // ENHANCEMENT framework (`crate::enhanced`): the port-own «Улучшения»
        // panel is read from the second directory, and the graphics tab gets its third sub-tab.
        // Both only when the front-end additions exist in this run (`enhanced::enabled`); without
        // them this is the original's loader, unchanged.
        let own = crate::enhanced::enabled().then(|| crate::enhanced::is_screen(name)).unwrap_or(false);
        let path = if own {
            let rd = crate::enhanced::layouts_dir(paths).ok_or_else(|| anyhow::anyhow!("no enhanced/layouts directory"))?;
            // every page of the screen is the one file
            let own_file = format!("{}.lay", crate::enhanced::SCREEN);
            GamePaths::find_file(&rd, &own_file).ok_or_else(|| anyhow::anyhow!("no layout {own_file} in {}", rd.display()))?
        } else {
            GamePaths::find_file(&dir, &file).ok_or_else(|| anyhow::anyhow!("no layout {file} in {}", dir.display()))?
        };
        let bytes = std::fs::read(&path)?;
        let mut text: String = bytes.iter().map(|&b| nfs_formats::locale::cp1252(b)).collect();
        if crate::enhanced::enabled() {
            if own {
                text = crate::enhanced::with_rows(&text, &crate::enhanced::generated_rows(crate::enhanced::page_of(name).unwrap_or(0)));
            } else if let Some(entry) = crate::enhanced::splice_file(name).and_then(|f| crate::enhanced::layouts_dir(paths).and_then(|d| std::fs::read_to_string(d.join(f)).ok())) {
                // the third graphics sub-tab: its button into `GraphicsTabs.lay`, its panel into `graphics.lay`
                text.push('\n');
                text.push_str(&entry);
            }
        }
        // PORT-DEVIATION D72: the Quick Race police row, in every run (also `NFS_ENH=off`): its own file, not an enhancement
        if crate::enhanced::is_location(name)
            && let Some(entry) = crate::enhanced::layouts_dir(paths).and_then(|d| std::fs::read_to_string(d.join("location_entry.lay")).ok())
        {
            text.push('\n');
            text.push_str(&entry);
        }
        Ok(text)
    }

    pub(super) fn build_one(r: &mut Renderer, paths: &GamePaths, name: &str, layout: Layout, controls: Arc<ControlLibrary>, fe_strings: Arc<Strings>) -> anyhow::Result<Self> {
        let white = r.upload_texture(&TextureData::single(1, 1, vec![255, 255, 255, 255]));
        let art = paths.fe_data().join("Art");
        let mut wanted = Self::wanted_art(&layout, &controls);
        let TaggedIcons { glint, combo_arrows, colb, parts_glyphs, arcs } = Self::wanted_icons(&layout, &art, &mut wanted);
        let shapes = Self::upload_shapes(r, &art, wanted);

        let fonts = Self::upload_fonts(r, &art, &layout, &controls);

        let unrendered = Self::count_unrendered(&layout);
        tracing::info!(name, elements = layout.elements.len(), art = shapes.len(), fonts = fonts.len(), skipped = unrendered.len(), "layout loaded");
        let classes: Vec<WidgetClass> = layout.elements.iter().map(|e| WidgetClass::from_class(&e.class)).collect();
        let hoverable: Vec<bool> = layout.elements.iter().map(|e| controls.get(&e.class).is_some_and(|c| c.has_state("hover"))).collect();
        let screen = Self { gpu: nfs_renderer::GpuSet::default(), layout, background: None, shapes, fonts, white, cursor_ms: 0, cursor_shape_at: std::cell::Cell::new((usize::MAX, 0)), cursor_held: std::cell::Cell::new(false), cursor_btn_at: std::cell::Cell::new((false, 0)), cursor_btn: false, car_spin: 0.0, car_parts: HashMap::new(), car_roof: Default::default(), covered: false, combo_hover: std::cell::Cell::new(None), overlay_mask: std::cell::Cell::new(None), unrendered, logos: HashMap::new(), checks: HashMap::new(), knobs: HashMap::new(), closed: std::collections::HashSet::new(), closed_at_load: std::collections::HashSet::new(), groups: HashMap::new(), bars: HashMap::new(), lists: HashMap::new(), list_splits: HashMap::new(), swatches: HashMap::new(), car_views: HashMap::new(), track_maps: HashMap::new(), movies: HashMap::new(), ko_strip: HashMap::new(), badges: HashMap::new(),
            // `NFS_FE_CLOCK` preloads the screen clock in milliseconds, so a still can be taken
            // part way through an animation the front end would otherwise only show in motion
            clock_ms: crate::config::cfg().nfs_fe_clock.as_str().and_then(|v| v.parse().ok()).unwrap_or(0), glint, colb, arcs, parts_glyphs,
            movie_overlays: Default::default(),
            credits_roll: Default::default(),
            wrap_watch: Default::default(),
            typing: Default::default(),
            pending_tab: None,
            inherited: std::cell::Cell::new((false, 0)),
            glints: Default::default(),
            preload_ticks: crate::config::cfg().nfs_fe_clock.as_str().and_then(|v| v.parse::<u64>().ok()).map_or(0, |ms| (ms * 128 / 1000) as i64),
            watch_text: Default::default(), eval_memo: Default::default(),
            last_drawn_state: Default::default(),
            end_of_era: None,
            career_tabs: None,
            bar_oval: None,
            cheat_bits: 0,
            driver_picture: crate::save::DEFAULT_PICTURE as i32,
            // `NFS_FE_CURSOR=x,y` parks the pointer for a still, the way `NFS_FE_CLOCK` parks the
            // clock — a screenshot has no pointer of its own
            cursor: crate::config::cfg().nfs_fe_cursor.as_str().and_then(|v| {
                let (a, b) = v.split_once(',')?;
                Some((a.trim().parse().ok()?, b.trim().parse().ok()?))
            }),
            denied: false,
            narrow_hit: false,
            pad_mark: false,
            pointer: None,
            pressed: false,
            capture: None,
            open_combo: None,
            picker_latch: false,
            picker_bound: false,
            picker: Picker::default(),
            pads: Vec::new(),
            pad_sel: 0,
            deadzone: Vec::new(),
            dz_grab: None,
            dz_hover: None,
            dz_pad_max: false,
            camera_current: 0,
            camera_list: [0, 1, 2, 3],
            hud_preview: (Vec::new(), 1.0, 1.0),
            combo_scroll: None,
            focused: Default::default(),
            edits: HashMap::new(),
            selected_flags: Default::default(),
            unselected: Default::default(),
            hidden_flags: Default::default(),
            disabled_flags: Default::default(),
            picture_pan: Default::default(),
            picture_drag: None,
            chronicle_columns: Vec::new(),
            chronicle_icons: (String::new(), Default::default()),
            chronicle_captions: Vec::new(),
            combo_arrows,
            scroll: HashMap::new(),
            hover_ms: 0,
            hover_of: None,
            classes,
            hoverable,
            controls, fe_strings, transition: Transition::Idle, overlay: false };
        screen.activate_glints();
        Ok(screen)
    }

    /// The art a screen's widgets draw: each widget's own `shapePathName` / `shapeIndex` (and the
    /// runs of `NFS5.AnimatingPicture` / `NFS5.BOTTOMBARBUTTON`, both of `NFS5.CheckBox`'s entries)
    /// and every `SHAPE` part its class template draws — the second is where
    /// `NFS5.CARSETTINGBUTTON` and its like keep all of their art. In the order they are uploaded.
    pub(super) fn wanted_art(layout: &Layout, controls: &ControlLibrary) -> Vec<(String, usize)> {
        // the widget's own `shapePathName`/`shapeIndex`, and every `SHAPE` part its class template
        // draws — the second is where `NFS5.CARSETTINGBUTTON` and its like keep all of their art
        let mut wanted: Vec<(String, usize)> = Vec::new();
        for e in &layout.elements {
            // `NFS5.AnimatingPicture` cycles a whole run of frames rather than drawing one
            // (§4.53), so its pack has to give up all of them
            if e.class == "NFS5.AnimatingPicture"
                && let Some(file) = e.get("shapePathName").filter(|f| !f.is_empty())
            {
                let a = e.int("start_frame").unwrap_or(0).max(0) as usize;
                let b = e.int("end_frame").unwrap_or(0).max(0) as usize;
                for n in a.min(b)..=a.max(b) {
                    wanted.push((file.to_string(), n));
                }
            }
            // and a bottom-bar button has three runs of its own (§4.53)
            if e.class == "NFS5.BOTTOMBARBUTTON"
                && let Some(file) = e.get("shapePathName").filter(|f| !f.is_empty())
            {
                for (s, t) in [("startframe", "endframe"), ("hoverstartframe", "hoverendframe"), ("hovermousedownstartframe", "hovermousedownendframe")] {
                    let a = e.int(s).unwrap_or(0).max(0) as usize;
                    let b = e.int(t).unwrap_or(0).max(0) as usize;
                    for n in a.min(b)..=a.max(b) {
                        wanted.push((file.to_string(), n));
                    }
                }
            }
            if let Some((file, index)) = e.shape() {
                wanted.push((file.to_string(), index));
            }
            // a `NFS5.CheckBox` keeps both of its entries: the template's part names only the
            // ticked one (`data.onIndex`) and the code swaps in `data.offIndex` (0x4C3730)
            if e.class == "NFS5.CheckBox"
                && let Some(file) = e.get("shapePathName").filter(|v| !v.is_empty())
            {
                for key in ["onIndex", "offIndex"] {
                    if let Some(n) = e.int(key).filter(|n| *n >= 0) {
                        wanted.push((file.to_string(), n as usize));
                    }
                }
            }
            let Some(c) = controls.get(&e.class) else { continue };
            // **every** part of the class, not only the ones its current state draws: a
            // template's geometry can measure a part that is not on screen —
            // `Graphic Tab Button.ctr` centres its caption over `selectedbg.size.width`, which
            // only `[state.selected]` lists, so without the art of every state the four unopened
            // tabs could not place their own captions
            // (in the parts' name order: `parts` is a `HashMap`, whose order changes from run to run, and with it the
            // `TextureId`s the uploads hand out — `NFS_WIDGET_DUMP` compares of two runs differed on them)
            let mut parts: Vec<(&String, &nfs_formats::ctr::Part)> = c.parts.iter().collect();
            parts.sort_by(|a, b| a.0.cmp(b.0));
            for (_, p) in parts {
                if p.kind() != nfs_formats::ctr::PartKind::Shape {
                    continue;
                }
                // the same resolution `shape_parts` applies: the part attribute's screen key
                // against the `.lay` block, else the template's own value
                let attr = |key: &str| -> Option<&str> {
                    if let Some(k) = p.screen_key(key)
                        && let Some(v) = e.get(&k).filter(|v| !v.is_empty())
                    {
                        return Some(v);
                    }
                    p.value(key)
                };
                // the same `%<part>.<key>%` indirection the draw resolves: without it the
                // loader asked the art packs for a file literally called
                // `"%picnonsel.shapePathName%"` and quietly got nothing
                let file = match attr("shapePathName").filter(|v| !v.is_empty()) {
                    Some(v) => match v.strip_prefix('%').and_then(|v| v.strip_suffix('%')) {
                        Some(inner) => match inner.split_once('.') {
                            Some(("data", k)) => match e.get(k).filter(|v| !v.is_empty()) {
                                Some(v) => v,
                                None => continue,
                            },
                            Some((part, k)) => match c.part(part).and_then(|q| q.value(k)).filter(|v| !v.is_empty()) {
                                Some(v) => v,
                                None => continue,
                            },
                            None => continue,
                        },
                        None => v,
                    },
                    None => continue,
                };
                let index = match attr("shapeIndex") {
                    Some(v) => match v.trim().strip_prefix("data.") {
                        Some(k) => match e.int(k) {
                            Some(n) if n >= 0 => n as usize,
                            _ => continue,
                        },
                        None => match v.trim().parse::<i64>() {
                            Ok(n) if n >= 0 => n as usize,
                            _ => continue,
                        },
                    },
                    None => 0,
                };
                wanted.push((file.to_string(), index));
            }
        }
        wanted
    }

    /// The `weeicons.fsh` entries the code looks up by tag (the glint, the
    /// colour box's `COLB`, the parts list's collapse icons, the controller setup's arcs; the combo,
    /// list and chat boxes' scrollbar arrows), the movie circle's flashes and the pointer, appended to `wanted`.
    pub(super) fn wanted_icons(layout: &Layout, art: &std::path::Path, wanted: &mut Vec<(String, usize)>) -> TaggedIcons {
        // A `NFS5.HEADER` sweeps a glint across the screen (§4.25). Its activate builds
        // `"%sweeicons.fsh"` from the art directory and looks the entry up **by its tag**,
        // `"GLNT"` (0x4CADC0), so the port does the same rather than carry the index.
        // The bottom bar's buttons (0x4C95E4…0x4C95FE) and the word-wrap text object (0x5230E1…
        // 0x523105, the typewriter's leading letter) look up the same entry.
        let glint = layout.elements.iter().any(|e| matches!(e.class.as_str(), "NFS5.HEADER" | "NFS5.CarLogo" | "NFS5.BOTTOMBARBUTTON") || e.class.to_ascii_lowercase().contains("wordwrap")).then(|| {
            let p = GamePaths::find_file(art, "weeicons.fsh")?;
            let d = std::fs::read(p).ok()?;
            let pack = nfs_formats::fsh::Fsh::parse(&d).ok()?;
            let n = pack.entries.iter().position(|e| e.name.trim_end_matches('\0').eq_ignore_ascii_case("GLNT"))?;
            wanted.push(("weeicons.fsh".to_string(), n));
            Some(n)
        }).flatten();
        // The combo's drop-down grows a scrollbar of its own, and it is **not** the list box's
        // `NFS5.VerticalSlider`: 0x4DADB0 builds a class of its own (vtable 0x5B6A64) and looks
        // `WeeIcons.fsh` up **by tag** for six arrows — `ARup`/`ARov`/`ARin` into
        // `[this+0x13C…0x144]` and `A2up`/`A2ov`/`A2in` into `[+0x148…0x150]` (0x4DAE22…0x4DAE91).
        // This port draws the resting pair. §4.90.
        let combo_arrows = layout
            .elements
            .iter()
            // a list box's and the chat box's bars are the same class (0x4C516A, 0x4C2C85 → 0x4DADB0; ISS26-SCROLL-TRACK)
            .any(|e| ["NFS5.ComboBoxSlider", "NFS5.ColorBox", "NFS5.ListBox", "NFS5.CHATDISPLAYBOX"].iter().any(|c| e.class.eq_ignore_ascii_case(c)))
            .then(|| {
                let p = GamePaths::find_file(art, "weeicons.fsh")?;
                let d = std::fs::read(p).ok()?;
                let pack = nfs_formats::fsh::Fsh::parse(&d).ok()?;
                let at = |tag: &str| pack.entries.iter().position(|e| e.name.trim_end_matches('\0').eq_ignore_ascii_case(tag));
                let six = [at("ARup")?, at("ARov")?, at("ARin")?, at("A2up")?, at("A2ov")?, at("A2in")?];
                for n in six {
                    wanted.push(("weeicons.fsh".to_string(), n));
                }
                Some(six)
            })
            .flatten();
        // `NFS5.ColorBox`'s picker draws one sprite, the `weeicons.fsh` entry tagged **`COLB`**
        // that its factory looks up at 0x4C390C — the same by-tag lookup as the glint's
        // (`RE/notes/controls.md` §4.47, §4.48)
        let colb = layout.elements.iter().any(|e| e.class == "NFS5.ColorBox").then(|| {
            let p = GamePaths::find_file(art, "weeicons.fsh")?;
            let d = std::fs::read(p).ok()?;
            let pack = nfs_formats::fsh::Fsh::parse(&d).ok()?;
            let n = pack.entries.iter().position(|e| e.name.trim_end_matches('\0').eq_ignore_ascii_case("COLB"))?;
            wanted.push(("weeicons.fsh".to_string(), n));
            Some(n)
        }).flatten();
        // `Parts.AllParts`'s two section headers (`КУПИТЬ ЗАПЧАСТИ ДЛЯ …`/`ПРОДАТЬ ЗАПЧАСТИ`) draw
        // a `+`/`−` collapse icon from the same `weeicons.fsh` the ctor **0x515160** caches by
        // index (`pls1`=3, `min4`=0xB, `pls2`=4, `pls3`=5 — see the field doc above)
        let parts_glyphs = layout.elements.iter().any(|e| e.get("accessor").is_some_and(|a| a.starts_with("Parts.AllParts"))).then(|| {
            let p = GamePaths::find_file(art, "weeicons.fsh")?;
            let d = std::fs::read(p).ok()?;
            let pack = nfs_formats::fsh::Fsh::parse(&d).ok()?;
            let at = |tag: &str| pack.entries.iter().position(|e| e.name.trim_end_matches('\0').eq_ignore_ascii_case(tag));
            let four = [at("pls1")?, at("min4")?, at("pls2")?, at("pls3")?];
            for n in four {
                wanted.push(("weeicons.fsh".to_string(), n));
            }
            Some(four)
        }).flatten();
        let arcs = layout.elements.iter().any(|e| e.class == "NFS5.CONTROLLERSETUP").then(|| {
            let p = GamePaths::find_file(art, "weeicons.fsh")?;
            let d = std::fs::read(p).ok()?;
            let pack = nfs_formats::fsh::Fsh::parse(&d).ok()?;
            let mut arcs = [0; 8];
            for (k, a) in arcs.iter_mut().enumerate() {
                let tag = format!("arc{k}");
                *a = pack.entries.iter().position(|e| e.name.trim_end_matches('\0').eq_ignore_ascii_case(&tag))?;
                wanted.push(("weeicons.fsh".to_string(), *a));
            }
            Some(arcs)
        }).flatten();
        // The pointer belongs to no widget — the front end draws it itself out of
        // `FEData/Art/Pointer.fsh` every frame (§4.152), so its 34 entries have to be asked for
        // here or nothing would ever load them.
        // `NFS5.MOVIECIRCLE`'s flashes are the five entries of `circles.fsh` its constructor loads
        // (0x52069C…0x5206D5)
        if layout.elements.iter().any(|e| e.class == "NFS5.MOVIECIRCLE") {
            for i in 0..5 {
                wanted.push((MOVIE_FLASHES.to_string(), i));
            }
        }
        for i in 0..34 {
            wanted.push((POINTER.to_string(), i));
        }
        TaggedIcons { glint, combo_arrows, colb, parts_glyphs, arcs }
    }

    /// Each wanted art entry uploaded once, in order: `(texture, width, height)` by `(file, index)`.
    pub(super) fn upload_shapes(r: &mut Renderer, art: &std::path::Path, wanted: Vec<(String, usize)>) -> HashMap<(String, usize), (TextureId, f32, f32)> {
        let mut shapes: HashMap<(String, usize), (TextureId, f32, f32)> = HashMap::new();
        let mut packs: HashMap<String, Vec<nfs_assets::texture::TextureImage>> = HashMap::new();
        for (file, index) in wanted {
            let file = file.as_str();
            let key = (file.to_string(), index);
            if shapes.contains_key(&key) {
                continue;
            }
            let entry = packs.entry(file.to_string()).or_insert_with(|| {
                GamePaths::find_file(art, file)
                    .and_then(|p| std::fs::read(&p).ok().map(|d| (p, d)))
                    .and_then(|(p, d)| decode_pack(&p, &d).ok())
                    .unwrap_or_default()
            });
            let Some(img) = entry.get(index) else {
                tracing::debug!(file, index, "layout art entry missing");
                continue;
            };
            let Some(level0) = img.mips.first() else { continue };
            let id = r.upload_texture(&TextureData::single(img.width, img.height, level0.clone()));
            shapes.insert(key, (id, img.width as f32, img.height as f32));
        }
        shapes
    }

    /// Every `fontPathName` the file names, every one its widgets' class templates name, plus the FE
    /// default, the dialogs' two and the ones some classes build themselves — uploaded by name.
    pub(super) fn upload_fonts(r: &mut Renderer, art: &std::path::Path, layout: &Layout, controls: &ControlLibrary) -> HashMap<String, BitmapFont> {
        let mut fonts: HashMap<String, BitmapFont> = HashMap::new();
        // the FE default, and the dialogs' two fonts: a dialog can come up over any screen
        let mut want: Vec<String> = vec![DEFAULT_FONT.to_string(), DIALOG_TEXT_FONT.to_string(), DIALOG_BUTTON_FONT.to_string()];
        // `NFS5.BADGE` builds its own two fonts rather than taking one from the file: 0x4CF25C
        // loads `Univers14b.ffn` for the player's name and 0x4CF2A0 `Univers10b.ffn` for the rank
        // and `NFS5.MOVIECIRCLE`'s overlay two for its runs, `Univers7b.ffn` and `Univers11b.ffn`
        // (0x4CDE99, 0x4CDED3)
        // (`NFS5.ANIMSHOWCASEPICTURE`'s runs load the same pair, 0x4BDD48 / 0x4BDD5E)
        if layout.elements.iter().any(|e| e.class == "NFS5.ANIMSHOWCASEPICTURE") {
            want.push(RUN_FONTS[0].to_string());
            want.push(RUN_FONTS[1].to_string());
        }
        if layout.elements.iter().any(|e| e.class == "NFS5.MOVIECIRCLE") {
            want.push(RUN_FONTS[0].to_string());
            want.push(RUN_FONTS[1].to_string());
            // …and the roll's two, `Univers11B` and `Univers8B` (0x4CDF01, 0x4CDF0E)
            want.push(ROLL_FONTS[0].to_string());
            want.push(ROLL_FONTS[1].to_string());
        }
        if layout.elements.iter().any(|e| e.class == "NFS5.BADGE") {
            want.push(BADGE_NAME_FONT.to_string());
            want.push(BADGE_RANK_FONT.to_string());
        }
        // The timeline's caption is smaller than its year header — `Univers7b.ffn` against the
        // year's own `Univers8b.ffn` — read off `FEChronicleMainBoxControl`'s bind, 0x507F10:
        // `[this+0x158]` ("Univers8b") and `[this+0x15c]` ("Univers7b") are two distinct fonts,
        // not one reused (§4.173). Nothing in the `.lay`/`.ctr` files names the caption's font, so
        // without this rule it is never loaded and the caption never draws.
        if layout.elements.iter().any(|e| e.class == "NFS5.ChronicleMainBoxControl") {
            want.push(PICKER_TITLE_FONT.to_string());
        }
        // and `NFS5.ColorBox`'s picker builds two of its own: 0x4C3A3A loads `Universc11b.ffn`
        // into `[this+0x294]` for the buttons and 0x4C3A76 `Univers7b.ffn` into `[+0x298]` for the
        // title (`RE/notes/controls.md` §4.48)
        if layout.elements.iter().any(|e| e.class == "NFS5.ColorBox") {
            want.push(PICKER_BUTTON_FONT.to_string());
            want.push(PICKER_TITLE_FONT.to_string());
        }
        for e in &layout.elements {
            if let Some(f) = e.get("fontPathName").filter(|f| !f.is_empty()) {
                want.push(f.to_lowercase());
            }
            if let Some(c) = controls.get(&e.class) {
                for part in c.parts.values() {
                    if let Some(f) = part.value("fontPathName").filter(|f| !f.is_empty()) {
                        want.push(f.to_lowercase());
                    }
                }
                if let Some(f) = c.default_of("fontpath").filter(|f| !f.is_empty()) {
                    want.push(f.to_lowercase());
                }
            }
        }
        want.sort();
        want.dedup();
        for name in want {
            let Some(path) = GamePaths::find_file(art, &name) else {
                tracing::debug!(name, "layout font missing");
                continue;
            };
            match std::fs::read(&path).ok().and_then(|d| nfs_formats::fnt::Font::parse(&d).ok()) {
                Some(f) => {
                    let font = BitmapFont::upload_named(r, f, &name);
                    fonts.insert(name, font);
                }
                None => tracing::debug!(name, "layout font unreadable"),
            }
        }

        fonts
    }

    /// The code-placed classes this port does not draw, counted (for the log).
    pub(super) fn count_unrendered(layout: &Layout) -> Vec<(String, usize)> {
        let mut counts: HashMap<String, usize> = HashMap::new();
        for e in &layout.elements {
            if code_placed(&e.class) {
                *counts.entry(e.class.clone()).or_default() += 1;
            }
        }
        let mut unrendered: Vec<(String, usize)> = counts.into_iter().collect();
        unrendered.sort();
        unrendered
    }

    /// The activates that draw from `rand` — `NFS5.HEADER` (0x4CAE0D), `NFS5.CarLogo`
    /// (0x4C1409), `NFS5.GLINTYLINE` (0x5223F0 → 0x51F9A0), `NFS5.AnimatingPicture`'s bind
    /// (0x4BD8C7) and `NFS5.BOTTOMBARBUTTON`'s own sweep bind (0x4C9616, `widgets.rs`'s
    /// `draw_bar_or_graphic_tab`) — each stamping the screen's open, tick 0 of its clock. They are
    /// made in the widgets' own order: slot 21 is the **`INUSE`** handler — `FEControl`'s slot 12
    /// 0x4C7760 registers 0x4C7B50 (`call [vtbl+0x54]`) under `"INUSE"` through the message-map
    /// insert 0x526000 (0x4C7916…0x4C792A), and the screen's slot 38 0x4E0C60 broadcasts `INUSE`
    /// to its children in the child vector's order (read 2026-09-27) — which for the bottom bar's
    /// own four buttons is *this* screen (the bar loads and binds them, `bar_oval.rs`'s marker,
    /// before the front end's first layout). The flourish objects draw nothing when they are built
    /// and are made on their first draw (`glinty_flourish`).
    pub(super) fn activate_glints(&self) {
        let mut g = self.glints.borrow_mut();
        for (i, e) in self.layout.elements.iter().enumerate() {
            let made = match e.class.as_str() {
                "NFS5.HEADER" => glints::Glint::Sweep(glints::Sweep::new(0, false)),
                "NFS5.CarLogo" | "NFS5.BOTTOMBARBUTTON" => glints::Glint::Sweep(glints::Sweep::new(0, true)),
                "NFS5.GLINTYLINE" => {
                    // 0x51F960 parks the widget's box: with `horizontal` set the bar runs top…bottom
                    // and the sweep left…right, and the other way round without it
                    let horizontal = self.attr_num(e, "horizontal").unwrap_or(1.0) != 0.0;
                    let (w, h) = self.box_of(e, 0);
                    let (short, long) = if horizontal { (h, w) } else { (w, h) };
                    glints::Glint::Line(glints::Line::new(0, short as i32, long as i64))
                }
                "NFS5.AnimatingPicture" => {
                    let lo = e.int("mindelay").unwrap_or(0);
                    let hi = e.int("maxdelay").unwrap_or(0);
                    glints::Glint::Anim(glints::Anim::new(0, lo, hi))
                }
                _ => continue,
            };
            g.insert(i, (made, false));
        }
    }
}
