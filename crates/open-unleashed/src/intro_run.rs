//! The start-up movies on screen: 0x4DD600's `earts-av.mad` and 0x4DD4A0's `inPC-av.mad`, each
//! through the player 0x4DC850 (`nfs_game::intro`, `RE/notes/mad.md` §11–§12), before the loading
//! mosaic. The window and renderer are the application's; they are handed back when both movies
//! are over.

use nfs_assets::GamePaths;
use nfs_formats::mad::{MadDecoder, MadHeader, MadTables};
use nfs_game::intro::{IntroPlayer, Kind, Tick, placement};
use nfs_renderer::{Camera, Renderer, Scene, Sprite, TextureData, TextureId};
use std::collections::VecDeque;
use std::path::PathBuf;
use std::sync::Arc;
use std::time::Instant;
use nfs_window::window::Window;

/// The two movies in the order 0x4DD600 plays them: `"%searts-av.mad"` (0x5D99BC) and, in
/// 0x4DD4A0, `"%sinPC-av.mad"` (0x5D998C), over the movie directory `[0x65B32C]`. A missing one is
/// passed over (0x59DC30 at 0x4DD65F / 0x4DD507).
const MOVIES: [&str; 2] = ["earts-av.mad", "inPC-av.mad"];

/// Before each movie, three blank flips (0x4DD6A2…0x4DD6C4 / 0x4DD54B…0x4DD56D).
const BLANK_FLIPS: u32 = 3;

struct Movie {
    data: Vec<u8>,
    video: Vec<std::ops::Range<usize>>,
    dec: MadDecoder,
    player: IntroPlayer<Vec<u8>>,
    voice: Option<nfs_audio::VoiceId>,
    size: (i32, i32),
    started: bool,
}

pub struct IntroRun {
    pub window: Arc<Window>,
    pub renderer: Renderer,
    files: VecDeque<PathBuf>,
    tables: Option<MadTables>,
    movie: Option<Movie>,
    blank: u32,
    tex: Option<(TextureId, (i32, i32))>,
    /// the keyboard ring 0x55FF60 reads, one entry a key: `true` for Esc (0x1B)
    keys: VecDeque<bool>,
    /// the mouse device's four buttons, 0x5372A0(6) `+0x10…+0x13`
    buttons: [bool; 4],
    t0: Instant,
    /// 0x4DC140's tail: after the movie the call waits until no mouse button is down (and the key
    /// ring is empty) — the front end's idle re-roll; the start-up's 0x4DD600 has no such wait
    wait_release: bool,
    /// **PLATFORM GLUE** (D67): a start that asked for full screen shows black until the window has entered it (or 5 s),
    /// so the first movie is not frozen by the system's full-screen transition
    pub hold: Option<Instant>,
    /// TEST GLUE (`NFS_INTRO_LOG`): the redraw times written at the end
    log: Option<IntroLog>,
    /// TEST GLUE (`NFS_INTRO_LOG`): each movie's dropped pictures
    dropped: Vec<u32>,
}

/// **TEST GLUE** `NFS_INTRO_LOG=<csv>[:<ms>]`: one row a redraw of the start-up movies (milliseconds since the run began when the
/// redraw's picture was done, whether the D67 wait held it, whether a new movie picture was shown, the movies over before it), written
/// when the movies are over;
/// `<ms>`: a scripted `NFS_PLAY_INTRO` run holds Esc only from that age on (`App::intro_event`), so the movies play that long.
struct IntroLog {
    path: PathBuf,
    t0: Instant,
    rows: Vec<(f64, bool, bool, usize)>,
    /// when the last redraw's picture was done (ms)
    drawn: f64,
}

impl IntroLog {
    fn from_env() -> Option<Self> {
        let v = nfs_game::config::cfg().nfs_intro_log.as_str()?;
        let path = v.split(':').next().filter(|p| !p.is_empty())?;
        Some(Self { path: PathBuf::from(path), t0: Instant::now(), rows: Vec::new(), drawn: 0.0 })
    }

    fn write(&self, dropped: &[u32]) {
        let mut out = format!("# dropped {dropped:?}\nms,hold,shown,movie\n");
        for (ms, hold, shown, movie) in &self.rows {
            out.push_str(&format!("{ms:.3},{},{},{movie}\n", u8::from(*hold), u8::from(*shown)));
        }
        if let Err(e) = std::fs::write(&self.path, out) {
            tracing::warn!(error = %e, "NFS_INTRO_LOG not written");
        }
    }
}

/// **TEST GLUE** (`NFS_INTRO_LOG`'s `<ms>`): how long a scripted run lets the movies play before it holds Esc (0: at once).
pub fn scripted_skip_after_ms() -> u128 {
    nfs_game::config::cfg().nfs_intro_log.as_str().and_then(|v| v.split(':').nth(1)?.parse().ok()).unwrap_or(0)
}

impl IntroRun {
    pub fn new(window: Arc<Window>, renderer: Renderer, paths: &GamePaths) -> Self {
        let dir = paths.fe_data().join("Movies");
        let files = MOVIES.iter().filter_map(|n| GamePaths::find_file(&dir, n)).collect();
        let tables = Some(MadTables::standard());
        window.request_redraw();
        Self { window, renderer, files, tables, movie: None, blank: 0, tex: None, keys: VecDeque::new(), buttons: [false; 4], t0: Instant::now(), wait_release: false, hold: None, log: IntroLog::from_env(), dropped: Vec::new() }
    }

    /// **0x4DC140** — `FEMainScreen`'s idle re-roll (0x510210): 0x4DD4A0's `inPC-av.mad` alone (a
    /// missing file is passed over, 0x59DC30), then the wait until no mouse button is down.
    pub fn new_idle(window: Arc<Window>, renderer: Renderer, paths: &GamePaths) -> Self {
        let mut run = Self::new(window, renderer, paths);
        run.files.retain(|p| p.file_name().is_some_and(|n| n.to_string_lossy().eq_ignore_ascii_case("inPC-av.mad")));
        run.wait_release = true;
        run
    }

    /// One redraw's picture to the window. **TEST GLUE** (`NFS_INTRO_LOG` with `NFS_OFFSCREEN_FRAMES`, PORT-DEVIATION D63's way): a
    /// scripted window is hidden and its surface gives no image, so the redraw is drawn into an image (read back: the GPU's work is
    /// done when it returns), its time logged, and the loop then waits for the next 60 Hz slot as a vsync'd window would.
    fn draw(&mut self, scene: &Scene, camera: &Camera) -> anyhow::Result<()> {
        let Some(l) = self.log.as_mut() else { return self.renderer.render(scene, camera) };
        if !nfs_game::config::cfg().nfs_offscreen_frames.is_set() {
            let r = self.renderer.render(scene, camera);
            l.drawn = l.t0.elapsed().as_secs_f64() * 1000.0;
            return r;
        }
        let (w, h) = self.renderer.size();
        let r = self.renderer.render_to_image(scene, camera, w, h).map(|_| ());
        l.drawn = l.t0.elapsed().as_secs_f64() * 1000.0;
        const SLOT_MS: f64 = 1000.0 / 60.0;
        let next = ((l.drawn / SLOT_MS).floor() + 1.0) * SLOT_MS;
        std::thread::sleep(std::time::Duration::from_secs_f64((next - l.drawn) / 1000.0));
        r
    }

    /// TEST GLUE (`NFS_INTRO_LOG`): milliseconds since the run began (`u128::MAX` without the log).
    pub fn age_ms(&self) -> u128 {
        self.log.as_ref().map_or(u128::MAX, |l| l.t0.elapsed().as_millis())
    }

    pub fn key(&mut self, esc: bool) {
        self.keys.push_back(esc);
    }

    pub fn button(&mut self, i: usize, down: bool) {
        if let Some(b) = self.buttons.get_mut(i) {
            *b = down;
        }
    }

    fn open(&mut self, path: &PathBuf) -> Option<Movie> {
        let tables = self.tables.clone()?;
        let data = std::fs::read(path).ok()?;
        let mut video = Vec::new();
        let mut kinds = Vec::new();
        let mut at = 0usize;
        for c in nfs_formats::mad::chunks(&data) {
            if let Some(k) = Kind::of(&c.tag) {
                kinds.push(k);
                video.push(at..at + c.data.len());
            }
            at += c.data.len();
        }
        let first = video.first()?.clone();
        let h = MadHeader::parse(&data[first]).ok()?;
        let dec = MadDecoder::new(tables, &h);
        let player = IntroPlayer::new(kinds, h.period);
        Some(Movie { data, video, dec, player, voice: None, size: (h.width as i32, h.height as i32), started: false })
    }

    /// One redraw. `true` once both movies are over.
    pub fn frame(&mut self, audio: Option<&nfs_audio::AudioOutput>, camera: &Camera) -> bool {
        if let Some(since) = self.hold {
            if self.window.is_fullscreen() || since.elapsed().as_secs_f32() > 5.0 {
                tracing::info!(waited_ms = since.elapsed().as_millis() as u64, fullscreen = self.window.is_fullscreen(), "start-up movies: full screen wait over (D67)");
                self.hold = None;
                self.t0 = Instant::now();
            } else {
                let scene = Scene { clear_color: [0.0, 0.0, 0.0, 1.0], ..Scene::default() };
                if let Err(e) = self.draw(&scene, camera) {
                    tracing::error!(error = %e, "start-up movie render failed");
                }
                if let Some(l) = self.log.as_mut() {
                    l.rows.push((l.drawn, true, false, 0));
                }
                self.window.request_redraw();
                return false;
            }
        }
        if self.movie.is_none() && self.blank == 0 {
            let Some(path) = self.files.pop_front() else {
                // 0x4DC140 (0x4DC146…0x4DC16E): the loop runs while any of the mouse's four buttons is down
                // or the key ring still gave a key; the ring is drained here, a button decides
                self.keys.clear();
                if self.wait_release && self.buttons.iter().any(|b| *b) {
                    self.window.request_redraw();
                    return false;
                }
                if let Some(l) = self.log.take() {
                    l.write(&self.dropped);
                }
                return true;
            };
            self.movie = self.open(&path);
            if self.movie.is_none() {
                // "a missing one is passed over" (0x59DC30 at 0x4DD65F / 0x4DD507, the doc comment
                // above `MOVIES`) — an unreadable file drops out of the queue and the next redraw
                // tries the next one. Returning early here without the `request_redraw` below used
                // to leave the window on a blank frame forever the moment either movie could not be
                // decoded (a missing, corrupt or short movie file) — the same
                // stalled-loading-still class 548aa02b fixed for the front end past the intro.
                tracing::warn!(?path, "start-up movie unreadable, skipped");
            } else {
                self.blank = BLANK_FLIPS;
                self.tex = None;
            }
        }
        let mut new_picture = false;
        if self.blank > 0 {
            self.blank -= 1;
        } else if let Some(m) = self.movie.as_mut() {
            let Movie { data, video, dec, player, voice, started, .. } = m;
            let mut decode = |c: usize| {
                let r = video[c].clone();
                dec.decode_frame(nfs_formats::mad::with_run_on(data, r.start, r.len())).rgba
            };
            if !*started {
                *started = true;
                player.preload(&mut decode);
                // the sound starts once the ring is full, then the clock (0x4DCB8F…0x4DCC19); the
                // library plays it at its own level — 0x567550 takes none; a stream voice, started
                // at priority 0x65 (0x5612A0) and so never stolen
                // PORT-DEVIATION (host-side timing): a muted run's offline mixer (no device) never advances a voice's
                // position, so a movie synced to its sound would hold its first frame forever; without a device the
                // movie plays on the wall clock, as the player already does for a movie without sound
                *voice = audio.filter(|a| a.has_device()).and_then(|a| {
                    let pcm = nfs_formats::schl::decode_all(&nfs_formats::mad::audio_track(data)).ok()?;
                    let clip = nfs_audio::mixer::Clip { rate: pcm.rate, channels: pcm.channels, samples: pcm.samples, loop_range: None, gain: 1.0, bend_cents: 0, fx_send: pcm.fx_send, priority: nfs_audio::mixer::STREAM_PRIORITY, pan: pcm.pan, pan_scale: pcm.pan_scale, records: Vec::new(), layers: Vec::new(), tables: Vec::new() };
                    Some(a.play_word(Arc::new(clip), 1.0, nfs_audio::resample::PITCH_UNIT, 0x40, 0, false))
                });
                player.start(self.t0.elapsed().as_millis() as i32, voice.is_some());
            }
            // 0x566910's position (the frames mixed) less 0x56AFA0's latency (mixed and not yet
            // heard, `AudioOutput::latency_ms`) — 0x4DCC9E and the four other sync sites.
            // *(Until 2026-09-26 the port took the latency as 0.)*
            let pos = voice.and_then(|v| audio.and_then(|a| Some(a.position_ms(v)? - a.latency_ms())));
            let tick = Tick { now: self.t0.elapsed().as_millis() as i32, audio_pos: pos.unwrap_or(0), audio_done: pos.is_none() };
            let (keys, buttons) = (&mut self.keys, self.buttons);
            let mut skip = || keys.pop_front().unwrap_or(false) | buttons.iter().any(|b| *b);
            let shown = player.step(tick, &mut decode, &mut skip);
            let size = m.size;
            if let Some(rgba) = shown {
                new_picture = true;
                let td = TextureData::single(size.0 as u32, size.1 as u32, rgba);
                match self.tex {
                    Some((id, _)) => self.renderer.update_texture(id, &td),
                    None => self.tex = Some((self.renderer.upload_texture(&td), size)),
                }
            }
            if m.player.done() {
                // 0x4DD40E: the sound stopped, the stream closed
                if let (Some(a), Some(v)) = (audio, m.voice) {
                    a.stop(v);
                }
                tracing::info!(dropped = m.player.dropped, "start-up movie over");
                self.dropped.push(m.player.dropped);
                self.movie = None;
            }
        }
        let mut sprites = Vec::new();
        if let Some((tex, (w, h))) = self.tex.filter(|_| self.movie.is_some()) {
            let (x, y, w, h) = placement(w, h);
            sprites.push(design_sprite(self.renderer.aspect(), tex, x as f32, y as f32, w as f32, h as f32));
        }
        let scene = Scene { sprites, clear_color: [0.0, 0.0, 0.0, 1.0], ..Scene::default() };
        if let Err(e) = self.draw(&scene, camera) {
            tracing::error!(error = %e, "start-up movie render failed");
        }
        if let Some(l) = self.log.as_mut() {
            l.rows.push((l.drawn, false, new_picture, self.dropped.len()));
        }
        self.window.request_redraw();
        false
    }
}

/// The 640×480 mode letterboxed into the window, as the loading screen places its mosaic.
fn design_sprite(aspect: f32, texture: TextureId, x: f32, y: f32, w: f32, h: f32) -> Sprite {
    let design = 640.0 / 480.0;
    let (fw, x0) = if aspect > design { (design / aspect, (1.0 - design / aspect) * 0.5) } else { (1.0, 0.0) };
    Sprite {
        texture,
        pos: [x0 + x / 640.0 * fw, y / 480.0],
        size: [w / 480.0, h / 480.0],
        uv_min: [0.0, 0.0],
        uv_max: [1.0, 1.0],
        color: [1.0; 4],
        rotation: 0.0,
        pivot: [0.5, 0.5],
        tri: None, corner_colors: None,
        depth: None,
    }
}
