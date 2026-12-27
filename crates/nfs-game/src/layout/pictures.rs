//! The pictures a screen takes while it is up: pack pictures, movies, badges, the chronicle's, the cars' logos (`LayoutScreen`).

use super::*;

impl LayoutScreen {
    /// Every widget of `class` and the `number` it carries, in element order.
    pub fn numbered_widgets(&self, class: &str) -> Vec<(usize, i64)> {
        self.layout
            .elements
            .iter()
            .enumerate()
            .filter(|(_, e)| e.class == class)
            .map(|(index, e)| (index, e.int("number").unwrap_or(0)))
            .chain(self.group_spans().into_iter().flat_map(|(base, g)| g.numbered_widgets(class).into_iter().map(move |(i, n)| (i + base, n))))
            .collect()
    }

    /// Draw one entry of a `.fsh` pack from `dir` at the widget's box.
    ///
    /// This is how the classes that are only a **place** get their picture. Two of them say so in
    /// their own template: `ChroniclePictureIcon.ctr`'s header is "Simply used for the x,y and to
    /// grab input events", and `ShowcasePicture.ctr` has no drawable part either. What goes there
    /// is picked from code, and in both cases the `.lay` block's `number` is the entry:
    ///
    /// * the chronicle packs open with two 41×25 entries, `bi` and `ci`, which is exactly the
    ///   icon widget's `size=41,25`;
    /// * a showcase pack holds eight, and `general.lay` and `glancestats.lay` between them give
    ///   `number` 0…7 to widgets whose `size` matches entry `number`'s dimensions on all eight
    ///   (128×90, 127×90, 128×91, 127×91, twice). CONFIRMED by that match.
    pub fn set_pack_picture(&mut self, r: &mut Renderer, paths: &GamePaths, dir: &str, index: usize, file: &str, entry: usize) {
        // ISS36-VRAM-LEAK: what it makes is the screen's own (given back when the screen is dropped)
        self.own(r, |s, r| s.set_pack_picture_owned(r, paths, dir, index, file, entry))
    }

    pub(super) fn set_pack_picture_owned(&mut self, r: &mut Renderer, paths: &GamePaths, dir: &str, index: usize, file: &str, entry: usize) {
        if let Some((k, j)) = self.route(index) {
            if let Some(g) = self.groups.get_mut(&k) {
                g.set_pack_picture(r, paths, dir, j, file, entry);
            }
            return;
        }
        if file.is_empty() {
            self.logos.remove(&index);
            return;
        }
        let key = (file.to_string(), entry);
        if !self.shapes.contains_key(&key) {
            let dir = paths.fe_data().join(dir);
            let entries = GamePaths::find_file(&dir, file)
                .and_then(|p| std::fs::read(&p).ok().map(|d| (p, d)))
                .and_then(|(p, d)| decode_pack(&p, &d).ok())
                .unwrap_or_default();
            let Some(img) = entries.get(entry) else {
                self.logos.remove(&index);
                return;
            };
            let Some(px) = img.mips.first() else { return };
            let id = r.upload_texture(&TextureData::single(img.width, img.height, px.clone()));
            self.eval_memo_clear();
            self.shapes.insert(key.clone(), (id, img.width as f32, img.height as f32));
        }
        self.logos.insert(index, key);
    }

    /// Load one entry of a pack into the shape cache, without binding it to a widget — the
    /// timeline's icons are ten cells inside a single widget, not ten widgets (§4.123).
    pub fn load_pack_entry(&mut self, r: &mut Renderer, paths: &GamePaths, dir: &str, file: &str, entry: usize) {
        // ISS36-VRAM-LEAK: what it makes is the screen's own (given back when the screen is dropped)
        self.own(r, |s, r| s.load_pack_entry_owned(r, paths, dir, file, entry))
    }

    pub(super) fn load_pack_entry_owned(&mut self, r: &mut Renderer, paths: &GamePaths, dir: &str, file: &str, entry: usize) {
        let key = (file.to_string(), entry);
        if self.shapes.contains_key(&key) {
            return;
        }
        let dir = paths.fe_data().join(dir);
        let entries = GamePaths::find_file(&dir, file)
            .and_then(|p| std::fs::read(&p).ok().map(|d| (p, d)))
            .and_then(|(p, d)| decode_pack(&p, &d).ok())
            .unwrap_or_default();
        let Some(img) = entries.get(entry) else { return };
        let Some(px) = img.mips.first() else { return };
        let id = r.upload_texture(&TextureData::single(img.width, img.height, px.clone()));
        self.eval_memo_clear();
        self.shapes.insert(key, (id, img.width as f32, img.height as f32));
    }

    /// Bind a `NFS5.MOVIEBOX` to a `.mad` and start it playing.
    ///
    /// The whole file is kept, its video chunks indexed, and one texture allocated to decode into.
    /// [`LayoutScreen::advance_movies`] steps it; the period is the header's own (see
    /// [`MoviePlayer`]). `audio` is the widget's own `data.audio` (default 1, `MovieBox.ctr` /
    /// `MovieCircle.ctr`) — whether the tick may skip frames to catch up after a stall, and
    /// (`mad.md` §14) whether it has its own `SC**` track at all; that track is decoded here but
    /// only started by the first [`LayoutScreen::advance_movies`] call that has a sound device.
    pub fn set_movie(&mut self, r: &mut Renderer, paths: &GamePaths, index: usize, dir: &str, file: &str, audio: bool) {
        // ISS36-VRAM-LEAK: what it makes is the screen's own (given back when the screen is dropped)
        self.own(r, |s, r| s.set_movie_owned(r, paths, index, dir, file, audio))
    }

    pub(super) fn set_movie_owned(&mut self, r: &mut Renderer, paths: &GamePaths, index: usize, dir: &str, file: &str, audio: bool) {
        if let Some((k, j)) = self.route(index) {
            if let Some(g) = self.groups.get_mut(&k) {
                g.set_movie(r, paths, j, dir, file, audio);
            }
            return;
        }
        if self.movies.contains_key(&index) {
            return;
        }
        if let Some(m) = MoviePlayer::open(r, paths, dir, file, audio) {
            self.movies.insert(index, m);
        }
    }

    /// True when this screen — or the one behind it — has a movie playing.
    /// Whether anything on this screen — its background and embedded panels included — changes
    /// what it shows **without** changing its sprite list: a playing movie, a movie circle's
    /// overlay, the credits roll, the end-of-era show, a 3D car's offscreen view. The front end's
    /// idle redraw (`app/idle.rs`) never skips a frame while one is live.
    pub fn has_live_textures(&self) -> bool {
        !self.movies.is_empty()
            || !self.movie_overlays.borrow().is_empty()
            || self.credits_roll.borrow().is_some()
            || self.end_of_era.is_some()
            || !self.car_views.is_empty()
            || self.background.as_ref().is_some_and(|b| b.has_live_textures())
            || self.groups.values().any(|g| g.has_live_textures())
    }

    pub(super) fn advance_movies_owned(&mut self, r: &mut Renderer, dt_ms: u32, audio_out: Option<&nfs_audio::AudioOutput>, music_level: u8) {
        for m in self.movies.values_mut() {
            m.advance(r, dt_ms, audio_out, music_level);
        }
        // the end-of-era movie runs from the moment the show starts it (0x4FF76F) — its audio
        // track (`mad.md` §14) was decoded at `set_end_of_era` time but only starts here, on the
        // first tick this is true, the same as any movie's own not-yet-started case
        // (`MoviePlayer::advance`) — the video and the audio start together, matching the video's
        // own gate rather than the widget movies' (ticked from the same frame as `open`)
        if let Some(e) = self.end_of_era.as_mut()
            && e.show.borrow().movie_started().is_some()
            && let Some(m) = e.movie.as_mut()
        {
            m.advance(r, dt_ms, audio_out, music_level);
        }
        if let Some(b) = self.background.as_mut() {
            b.advance_movies(r, dt_ms, audio_out, music_level);
        }
    }

    /// Bind a `NFS5.KNOCKOUTTRACKLIST`: how many rows the knockout has and which one is current.
    pub fn set_ko_strip(&mut self, index: usize, rows: usize, current: usize) {
        if let Some((k, j)) = self.route(index) {
            if let Some(g) = self.groups.get_mut(&k) {
                g.set_ko_strip(j, rows, current);
            }
            return;
        }
        self.ko_strip.insert(index, (rows, current));
    }

    /// Bind the events a `NFS5.TrackSmall2dSpline` shows. Each one's `<art>.fsh` is loaded and its
    /// entries 0 (the map) and 1/2 (the start and finish markers) are uploaded at the position the
    /// entry header itself carries — see [`nfs_assets::texture::TextureImage::place`].
    pub fn set_track_map(&mut self, r: &mut Renderer, paths: &GamePaths, index: usize, events: &[TrackMapEvent]) {
        // ISS36-VRAM-LEAK: what it makes is the screen's own (given back when the screen is dropped)
        self.own(r, |s, r| s.set_track_map_owned(r, paths, index, events))
    }

    pub(super) fn set_track_map_owned(&mut self, r: &mut Renderer, paths: &GamePaths, index: usize, events: &[TrackMapEvent]) {
        if let Some((k, j)) = self.route(index) {
            if let Some(g) = self.groups.get_mut(&k) {
                g.set_track_map(r, paths, j, events);
            }
            return;
        }
        let dir = paths.fe_data().join("TrackArt");
        let mut out = Vec::with_capacity(events.len());
        for ev in events {
            let entries = GamePaths::find_file(&dir, &format!("{}.fsh", ev.art))
                .and_then(|p| std::fs::read(&p).ok().map(|d| (p, d)))
                .and_then(|(p, d)| decode_pack(&p, &d).ok())
                .unwrap_or_default();
            let mut upload = |k: usize| -> Option<(TextureId, f32, f32, f32, f32)> {
                let img = entries.get(k)?;
                let px = img.mips.first()?;
                let key = (ev.art.clone(), k);
                let &mut (tex, w, h) = self.shapes.entry(key).or_insert_with(|| {
                    let id = r.upload_texture(&TextureData::single(img.width, img.height, px.clone()));
                    (id, img.width as f32, img.height as f32)
                });
                Some((tex, w, h, img.place[0] as f32, img.place[1] as f32))
            };
            let map = upload(0);
            let mut marker = upload(if ev.backwards { 2 } else { 1 });
            if ev.mirror
                && let (Some(m), Some(k)) = (map, marker.as_mut())
            {
                k.3 = m.3 + m.1 - k.3 - k.1;
            }
            out.push(TrackMapArt { map, marker, name: ev.name.clone() });
        }
        self.track_maps.insert(index, out);
    }

    /// Bind a `NFS5.BADGE` — the Factory Driver licence card.
    ///
    /// `pack` is the card (`license`, `license2`, `license3`, `license4` by stage, 0x4CF1C8), `name`
    /// the player's name (0x501270 returns the global the front end keeps it in), `rank` the line
    /// under it and `colour` the colour the name is printed in. The drop shadow is loaded here too.
    pub fn set_badge(&mut self, r: &mut Renderer, paths: &GamePaths, index: usize, pack: &str, name: &str, rank: &str, colour: [f32; 4]) {
        // ISS36-VRAM-LEAK: what it makes is the screen's own (given back when the screen is dropped)
        self.own(r, |s, r| s.set_badge_owned(r, paths, index, pack, name, rank, colour))
    }

    pub(super) fn set_badge_owned(&mut self, r: &mut Renderer, paths: &GamePaths, index: usize, pack: &str, name: &str, rank: &str, colour: [f32; 4]) {
        if let Some((k, j)) = self.route(index) {
            if let Some(g) = self.groups.get_mut(&k) {
                g.set_badge(r, paths, j, pack, name, rank, colour);
            }
            return;
        }
        self.set_pack_picture(r, paths, "Art", index, pack, 0);
        for entry in [0usize, 1] {
            if self.shapes.contains_key(&(LICENSE_SHADOW.to_string(), entry)) {
                continue;
            }
            let dir = paths.fe_data().join("Art");
            let Some(img) = GamePaths::find_file(&dir, LICENSE_SHADOW)
                .and_then(|p| std::fs::read(&p).ok().map(|d| (p, d)))
                .and_then(|(p, d)| decode_pack(&p, &d).ok())
                .and_then(|v| v.into_iter().nth(entry))
            else {
                continue;
            };
            let Some(px) = img.mips.first() else { continue };
            let id = r.upload_texture(&TextureData::single(img.width, img.height, px.clone()));
            self.eval_memo_clear();
            self.shapes.insert((LICENSE_SHADOW.to_string(), entry), (id, img.width as f32, img.height as f32));
        }
        self.badges.insert(index, (name.to_string(), rank.to_string(), colour));
    }

    /// Point a `NFS5.CarLogo` at a **chronicle** picture instead of a car logo.
    ///
    /// The chronicle's own art is not in `FEData/Art` and is not a logo pair: `0x50757F` builds the
    /// name with `"%s%c%c%02d%d%c.fsh"` — the directory, `'M'` for a picture (`'p'` is the other
    /// kind), the model-group letter from the table at **`0x5B8B18` = `"CBADE"`** indexed by the
    /// group at `[0x5DBA44]`, the year mod 100, a 1-based index within the year, and a variant
    /// `'a' + n`. `.mad` is the same name for the movie. So one whole image, drawn on its own.
    pub fn set_chronicle_picture(&mut self, r: &mut Renderer, paths: &GamePaths, index: usize, file: &str) {
        // ISS36-VRAM-LEAK: what it makes is the screen's own (given back when the screen is dropped)
        self.own(r, |s, r| s.set_chronicle_picture_owned(r, paths, index, file))
    }

    pub(super) fn set_chronicle_picture_owned(&mut self, r: &mut Renderer, paths: &GamePaths, index: usize, file: &str) {
        if let Some((k, j)) = self.route(index) {
            if let Some(g) = self.groups.get_mut(&k) {
                g.set_chronicle_picture(r, paths, j, file);
            }
            return;
        }
        if file.is_empty() {
            self.logos.remove(&index);
            return;
        }
        if self.logos.get(&index).is_some_and(|(f, b)| f == file && *b == CHRONICLE_MOSAIC_ENTRY) {
            return;
        }
        if !self.shapes.contains_key(&(file.to_string(), CHRONICLE_MOSAIC_ENTRY)) {
            let dir = paths.fe_data().join("Chron");
            let entries = GamePaths::find_file(&dir, file)
                .and_then(|p| std::fs::read(&p).ok().map(|d| (p, d)))
                .and_then(|(p, d)| decode_pack(&p, &d).ok())
                .unwrap_or_default();
            // The picture is a **grid**, and `FEChroniclePicture::draw` (0x508310) measures it:
            // it scans the pack from entry **2** — 0 and 1 are the `bi` and `ci` icons — counting
            // the leading run of entries tagged `1111` as the number of columns (0x5083EF…0x508443),
            // summing those widths for the picture's width and the height of every row's first
            // entry for its height, and then blits entry `2 + row*cols + col` at the running
            // column x and row y (0x50856A…0x50861E). A pack's second row is tagged `Laye`, not
            // `1111`, which is why only the first row is matched by name. The widget on both
            // `chroniclepicture.lay` and `chroniclemedia.lay` is `size=458,286`, which is the
            // picture in 140 of the 183 packs; the other 43 are bigger — `MA601a.fsh` is **five**
            // rows, 4 × (128+128+128+74) by (148+138+148+138+78) = 458×650 (history: `game-history.md` §34.1) — and the draw shows a
            // box-sized window of them that the player drags (`chronicle_pan`).
            //
            // The measure's own row height is the height of entry `2 + r·cols + 1` for r ≥ 1 (the
            // first `Laye` entry resets the column without adding, 0x50844D…0x50847F) and the
            // draw advances by the row's **last** tile (0x5085FE); every shipped row is one
            // height, so all three agree.
            let tiles: Vec<&nfs_assets::texture::TextureImage> = entries.iter().skip(2).collect();
            let cols = tiles.iter().take_while(|t| t.name.trim() == CHRONICLE_PICTURE_TAG).count();
            if cols == 0 || tiles.is_empty() {
                tracing::debug!(file, entries = entries.len(), "chronicle picture has no `1111` tiles");
                self.logos.remove(&index);
                return;
            }
            let rows = tiles.len() / cols;
            let w: u32 = tiles[..cols].iter().map(|t| t.width).sum();
            let h: u32 = (0..rows).map(|r| tiles[r * cols].height).sum();
            if w == 0 || h == 0 {
                self.logos.remove(&index);
                return;
            }
            let mut rgba = vec![0u8; (w * h * 4) as usize];
            let mut y0 = 0u32;
            for r in 0..rows {
                let mut x0 = 0u32;
                for c in 0..cols {
                    let t = tiles[r * cols + c];
                    if let Some(px) = t.mips.first() {
                        for y in 0..t.height.min(h.saturating_sub(y0)) {
                            let src = (y * t.width * 4) as usize;
                            let dst = (((y + y0) * w + x0) * 4) as usize;
                            let n = (t.width.min(w.saturating_sub(x0)) * 4) as usize;
                            if src + n <= px.len() && dst + n <= rgba.len() {
                                rgba[dst..dst + n].copy_from_slice(&px[src..src + n]);
                            }
                        }
                    }
                    x0 += t.width;
                }
                y0 += tiles[r * cols].height;
            }
            let id = r.upload_texture(&TextureData::single(w, h, rgba));
            self.eval_memo_clear();
            self.shapes.insert((file.to_string(), CHRONICLE_MOSAIC_ENTRY), (id, w as f32, h as f32));
        }
        self.logos.insert(index, (file.to_string(), CHRONICLE_MOSAIC_ENTRY));
    }

    /// Point a `NFS5.CarLogo` at a car's logo: `pack` is the car record's +0x147 (`finallogos1`)
    /// and `pair` its +0x1F6. The widget draws entries `2*pair` and `2*pair + 1` of
    /// `FEData/Art/<pack>.fsh` (`NFS5.CarLogo::update` 0x4C1A63 — the index is the pair doubled,
    /// and the pair past the end of the pack draws nothing, 0x4C1AF6). CONFIRMED.
    pub fn set_car_logo(&mut self, r: &mut Renderer, paths: &GamePaths, index: usize, pack: &str, pair: i16) {
        // ISS36-VRAM-LEAK: what it makes is the screen's own (given back when the screen is dropped)
        self.own(r, |s, r| s.set_car_logo_owned(r, paths, index, pack, pair))
    }

    pub(super) fn set_car_logo_owned(&mut self, r: &mut Renderer, paths: &GamePaths, index: usize, pack: &str, pair: i16) {
        if let Some((k, j)) = self.route(index) {
            if let Some(g) = self.groups.get_mut(&k) {
                g.set_car_logo(r, paths, j, pack, pair);
            }
            return;
        }
        if pack.is_empty() || pair < 0 {
            self.logos.remove(&index);
            return;
        }
        let file = format!("{pack}.fsh");
        let base = pair as usize * 2;
        if self.logos.get(&index).is_some_and(|(f, b)| f == &file && *b == base) {
            return;
        }
        if !self.shapes.contains_key(&(file.clone(), base)) {
            let art = paths.fe_data().join("Art");
            let images = GamePaths::find_file(&art, &file)
                .and_then(|p| std::fs::read(&p).ok().map(|d| (p, d)))
                .and_then(|(p, d)| decode_pack(&p, &d).ok())
                .unwrap_or_default();
            for entry in [base, base + 1] {
                let Some(img) = images.get(entry) else {
                    tracing::debug!(file, entry, "car logo entry missing");
                    continue;
                };
                let Some(level0) = img.mips.first() else { continue };
                let id = r.upload_texture(&TextureData::single(img.width, img.height, level0.clone()));
                self.eval_memo_clear();
                self.shapes.insert((file.clone(), entry), (id, img.width as f32, img.height as f32));
            }
        }
        // the original draws nothing unless both entries of the pair resolved (0x4C1B76)
        if self.shapes.contains_key(&(file.clone(), base)) && self.shapes.contains_key(&(file.clone(), base + 1)) {
            self.logos.insert(index, (file, base));
        } else {
            self.logos.remove(&index);
        }
    }
}
