//! **PLATFORM GLUE** (not the original's): the first-start setup screen. The engine ships without the original's data; when
//! `GamePaths::locate` finds none (or with `--setup`), this screen takes the player through getting it onto the device:
//!
//! * **Choose file / folder**: Android's / iOS's system picker (ZIP, ISO, or a game folder; `android.rs`, `ios.rs`), on a desktop a drop of a ZIP / ISO /
//!   folder on the window;
//! * **Receive over the network**: the device name, a one-time code and the address, announced on the network; the PC sender is
//!   `send_to_device` (`transfer_cli.rs`). Progress, errors and cancel are on the screen.
//!
//! Both go through `nfs-transfer` (validate, staging folder, rename: `RE/notes/mobile-data-import.md`). The screen is drawn with a
//! small drawer of its own (`gpu.rs`, `font.rs`, `view.rs`: panels, the project's embedded fonts and emblem), not Android views, and takes
//! touch, keyboard and pads (the same `nfs-input` front-end keys the game's menus use), so one screen serves the phone, the TV and
//! the desktops. After the install `run` returns and the game starts in the same process: the window of the screen is closed first.
//!
//! Developing it on a desktop: `--setup` shows it with data present too; `--setup-shot <state> --screenshot out.png` draws one state
//! off screen (`home`, `home-picker`, `error`, `receive`, `receive-many`, `receive-starting`, `receiving`, `import`, `import-starting`, `done`; `NFS_SETUP_T=<seconds>` is the time since the
//! screen began, default 1.2); `--setup-shot flow-receive|flow-import --screenshot <dir>` writes the numbered frames of a whole scripted flow at fixed time steps
//! (`NFS_SETUP_FPS`, default 30; `NFS_SHOT_SIZE`, default 1280x720); `NFS_SETUP_AUTO=receive|import:<path>` presses
//! the button itself; `NFS_LANG=ru` picks the language.

mod anim;
mod font;
mod gpu;
mod model;
mod space;
mod view;
mod worker;
#[cfg(test)]
mod tests;
#[cfg(test)]
mod tests_fit;
#[cfg(test)]
mod tests_motion;

#[cfg(target_os = "android")]
mod android;
#[cfg(any(target_os = "ios", all(target_os = "macos", test)))]
mod dnssd;
#[cfg(target_os = "ios")]
mod ios;
#[cfg(not(any(target_os = "android", target_os = "ios")))]
mod desktop;

use crate::cli::Cli;
use anyhow::Result;
use model::{Action, Btn, Dir, Input, Lang, Model, Msg};
use nfs_input::gamepad::Gamepads;
use nfs_input::{InputState, MenuNav};
use nfs_window::event::{ElementState, MouseButton, TouchPhase, WindowEvent};
use nfs_window::keyboard::{KeyCode, PhysicalKey};
use nfs_window::{ActiveEventLoop, ApplicationHandler, EventLoop, EventLoopOptions, Window, WindowId};
use std::path::PathBuf;
use std::sync::Arc;
use std::sync::mpsc::{Receiver, Sender, channel};

/// Whether the screen runs before the game: asked for, or no game data anywhere on a run that can show a window.
pub(crate) fn wanted(cli: &Cli) -> bool {
    if cli.setup || cli.setup_shot.is_some() {
        return true;
    }
    // a scripted or headless run has nobody to answer: it fails as before
    !cli.scripted && !cli.headless_resim() && nfs_assets::GamePaths::locate().is_err()
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(crate) enum Outcome {
    /// the data is in place: start the game
    Installed,
    /// the player left
    Quit,
}

/// What a platform can pick with: (a file picker, a folder picker, drag and drop).
fn capabilities() -> (bool, bool, bool) {
    #[cfg(target_os = "android")]
    {
        let (f, d) = android::pickers();
        (f, d, false)
    }
    #[cfg(target_os = "ios")]
    {
        let (f, d) = ios::pickers();
        (f, d, false)
    }
    #[cfg(not(any(target_os = "android", target_os = "ios")))]
    {
        (desktop::available(), desktop::available(), true)
    }
}

/// A path SDL gives: the file system's own bytes on unix (a Linux name need not be UTF-8), UTF-8 on Windows.
fn path_of(s: &std::ffi::CStr) -> PathBuf {
    #[cfg(unix)]
    {
        use std::os::unix::ffi::OsStrExt;
        PathBuf::from(std::ffi::OsStr::from_bytes(s.to_bytes()))
    }
    #[cfg(not(unix))]
    PathBuf::from(s.to_string_lossy().into_owned())
}

fn new_model() -> Model {
    let (f, d, drop) = capabilities();
    let mut m = Model::new(Lang::detect(), f, d, drop, space::install_dir().display().to_string());
    m.device = worker::device_name();
    m
}

/// Runs the screen to its end.
pub(crate) fn run(cli: &Cli) -> Result<Outcome> {
    if let Some(state) = cli.setup_shot.as_deref() {
        let out = cli.screenshot.as_deref().ok_or_else(|| anyhow::anyhow!("--setup-shot needs --screenshot <file.png>"))?;
        shot(state, out)?;
        return Ok(Outcome::Quit);
    }
    let scripted = cli.scripted || std::env::var_os("NFS_NO_FOCUS").is_some();
    let event_loop = EventLoop::new(EventLoopOptions { background: scripted, own_touch: crate::app::touch::enabled() }).map_err(|e| anyhow::anyhow!("SDL video: {e}"))?;
    let mut app = SetupApp {
        model: new_model(),
        fonts: font::Fonts::new(),
        anim: anim::Anim::new(anim::Anim::scale_from_env()),
        start: std::time::Instant::now(),
        done_seen: None,
        gpu: None,
        window: None,
        rx: channel().1,
        worker: None,
        gamepads: Gamepads::new(),
        pad_input: InputState::default(),
        outcome: Outcome::Quit,
        cursor: (0.0, 0.0),
        touch: None,
        scripted,
        auto: std::env::var("NFS_SETUP_AUTO").ok(),
    };
    event_loop.run_app(&mut app).map_err(|e| anyhow::anyhow!("setup screen: {e}"))?;
    if let Some(w) = app.worker.as_mut() {
        w.join();
    }
    let outcome = app.outcome;
    // the picked file / folder's access, once its import is over
    #[cfg(target_os = "ios")]
    ios::stop_access();
    // the window and the drawer go before the game makes its own
    drop(app);
    Ok(outcome)
}

struct SetupApp {
    model: Model,
    fonts: font::Fonts,
    anim: anim::Anim,
    start: std::time::Instant,
    /// when the done screen was first drawn
    done_seen: Option<f32>,
    gpu: Option<gpu::Gpu>,
    window: Option<Arc<Window>>,
    rx: Receiver<Msg>,
    worker: Option<worker::Worker>,
    gamepads: Gamepads,
    pad_input: InputState,
    outcome: Outcome,
    cursor: (f32, f32),
    /// the finger down: its id and where it began
    touch: Option<(u64, f32, f32)>,
    scripted: bool,
    /// TEST GLUE `NFS_SETUP_AUTO`: `receive` or `import:<path>`, done at the first frame
    auto: Option<String>,
}

fn key_input(code: KeyCode) -> Option<Input> {
    Some(match code {
        KeyCode::ArrowUp | KeyCode::KeyW => Input::Nav(Dir::Up),
        KeyCode::ArrowDown | KeyCode::KeyS => Input::Nav(Dir::Down),
        KeyCode::ArrowLeft | KeyCode::KeyA => Input::Nav(Dir::Left),
        KeyCode::ArrowRight | KeyCode::KeyD => Input::Nav(Dir::Right),
        // Enter, the keypad's, Space, and SDL's SELECT (a TV remote's centre key, Android's DPAD_CENTER)
        KeyCode::Enter | KeyCode::NumpadEnter | KeyCode::Space | KeyCode::Select => Input::Activate,
        // Escape is Android's back too (`nfs-window` maps the key)
        KeyCode::Escape | KeyCode::Backspace => Input::Back,
        _ => return None,
    })
}

impl SetupApp {
    fn start_worker(&mut self, make: impl FnOnce(Sender<Msg>) -> worker::Worker) {
        self.stop_worker();
        // a new channel: nothing a stopped worker still says reaches the screen
        let (tx, rx) = channel();
        self.rx = rx;
        self.worker = Some(make(tx));
    }

    fn stop_worker(&mut self) {
        if let Some(mut w) = self.worker.take() {
            w.join();
        }
    }

    fn act(&mut self, el: &ActiveEventLoop, a: Action) {
        match a {
            Action::PickFile | Action::PickFolder => {
                #[cfg(target_os = "android")]
                android::pick(a == Action::PickFolder);
                #[cfg(target_os = "ios")]
                {
                    use wgpu::rwh::{HasWindowHandle, RawWindowHandle};
                    let view = match self.window.as_ref().and_then(|w| w.window_handle().ok()).map(|h| h.as_raw()) {
                        Some(RawWindowHandle::UiKit(h)) => h.ui_view.as_ptr().cast(),
                        _ => std::ptr::null_mut(),
                    };
                    ios::pick(view, a == Action::PickFolder);
                }
                #[cfg(not(any(target_os = "android", target_os = "ios")))]
                desktop::pick(a == Action::PickFolder);
            }
            Action::StartReceive => {
                let dest = space::install_dir();
                let name = worker::device_name();
                self.model.device = name.clone();
                self.start_worker(|tx| worker::start_receive(dest, name, tx));
            }
            Action::Import(path, cleanup) => {
                let dest = space::install_dir();
                self.start_worker(|tx| worker::start_import(path, cleanup, dest, tx));
            }
            // not waited for here (an announcement or a scan may take its seconds): `frame` takes it away when it has ended
            Action::CancelWork => {
                if let Some(w) = &self.worker {
                    w.cancel.cancel();
                }
            }
            Action::Quit => {
                self.stop_worker();
                self.outcome = Outcome::Quit;
                el.exit();
            }
            Action::Continue => {
                // the screen fades out first; the frame that sees the fade finished leaves
                if self.anim.on() && self.anim.fade_t0.is_none() {
                    self.anim.fade_t0 = Some(self.start.elapsed().as_secs_f32());
                } else if !self.anim.on() {
                    self.finish(el);
                }
            }
        }
    }

    fn finish(&mut self, el: &ActiveEventLoop) {
        self.stop_worker();
        #[cfg(target_os = "ios")]
        ios::exclude_from_backup(&space::install_dir());
        self.outcome = Outcome::Installed;
        el.exit();
    }

    fn frame(&mut self, el: &ActiveEventLoop) {
        // the first frame of a scripted run presses its button
        if let Some(a) = self.auto.take() {
            if a == "receive" {
                self.model.press(Btn::Receive);
            } else if let Some(p) = a.strip_prefix("import:") {
                self.model.dropped(PathBuf::from(p));
            }
        }
        if self.worker.as_ref().is_some_and(worker::Worker::stopped) {
            self.stop_worker();
        }
        while let Ok(m) = self.rx.try_recv() {
            if let Msg::Listening { port, code, .. } = &m {
                tracing::info!(port, "setup: listening for a sender");
                // TEST GLUE: a scripted run has no one to read the code off the screen
                if std::env::var_os("NFS_SETUP_AUTO").is_some() {
                    println!("SETUP LISTENING port={port} code={code}");
                }
            }
            self.model.message(m);
        }
        #[cfg(target_os = "android")]
        for m in android::take_results() {
            self.model.message(m);
        }
        #[cfg(target_os = "ios")]
        for m in ios::take_results() {
            self.model.message(m);
        }
        #[cfg(not(any(target_os = "android", target_os = "ios")))]
        for m in desktop::take_results() {
            // a machine with no dialog (a Linux desktop without a portal or zenity): the buttons go, the drop and the network stay
            if matches!(m, Msg::PickFailed(3)) {
                self.model.pick_file = false;
                self.model.pick_dir = false;
            }
            self.model.message(m);
        }
        // the pads: the front end's keys of `nfs-input` (d-pad, A, B, Start, View)
        self.gamepads.poll(&mut self.pad_input);
        for k in std::mem::take(&mut self.pad_input.pad_menu) {
            match k {
                MenuNav::Up => self.model.input(Input::Nav(Dir::Up)),
                MenuNav::Down => self.model.input(Input::Nav(Dir::Down)),
                MenuNav::Left => self.model.input(Input::Nav(Dir::Left)),
                MenuNav::Right => self.model.input(Input::Nav(Dir::Right)),
                MenuNav::Select | MenuNav::Start => self.model.input(Input::Activate),
                MenuNav::Back | MenuNav::View => self.model.input(Input::Back),
                _ => {}
            }
        }
        self.pad_input.pad_menu_repeat.clear();
        for a in self.model.take_actions() {
            self.act(el, a);
            if el.exiting() {
                return;
            }
        }
        let (Some(gpu), Some(window)) = (self.gpu.as_mut(), self.window.as_ref()) else { return };
        let s = window.inner_size();
        if (s.width, s.height) != gpu.size && s.width > 0 && s.height > 0 {
            gpu.resize(s.width, s.height);
        }
        let t = self.start.elapsed().as_secs_f32();
        let frame = view::build(&mut self.model, &mut self.fonts, &mut self.anim, gpu.size.0 as f32, gpu.size.1 as f32, t);
        gpu.present(&mut self.fonts, &frame.verts, view::CLEAR);
        // the done screen leaves by itself after its beat: a fade into the game, then the game
        if self.model.screen == model::Screen::Done {
            let seen = *self.done_seen.get_or_insert(t);
            if self.anim.fade_t0.is_none() && t - seen >= view::done_fade_at() {
                if self.anim.on() {
                    self.anim.fade_t0 = Some(t);
                } else {
                    self.finish(el);
                    return;
                }
            }
        } else {
            self.done_seen = None;
        }
        if let Some(t0) = self.anim.fade_t0
            && t - t0 >= anim::FADE_OUT
        {
            self.finish(el);
            return;
        }
        if self.scripted {
            // a hidden window does not pace the frames
            std::thread::sleep(std::time::Duration::from_millis(16));
        }
        // redraw continuously only while something moves or work is running: otherwise the screen idles (the events wake it)
        let working = self.worker.is_some() || self.model.picking || self.model.screen == model::Screen::Done;
        if self.anim.busy() || working || self.scripted {
            window.request_redraw();
        }
    }
}

impl ApplicationHandler for SetupApp {
    fn resumed(&mut self, el: &ActiveEventLoop) {
        self.gamepads.events_from_loop();
        if self.window.is_some() {
            return;
        }
        let attrs = Window::default_attributes()
            .with_title(crate::brand::TITLE)
            .with_window_icon(crate::brand::window_icon())
            .with_inner_size(nfs_window::dpi::LogicalSize::new(1280, 720))
            .with_active(!self.scripted)
            .with_visible(!self.scripted);
        let window = match el.create_window(attrs) {
            Ok(w) => Arc::new(w),
            Err(e) => {
                tracing::error!(error = %e, "setup screen: no window");
                el.exit();
                return;
            }
        };
        match gpu::Gpu::for_window(window.clone()) {
            Ok(g) => self.gpu = Some(g),
            Err(e) => {
                tracing::error!(error = format!("{e:#}"), "setup screen: no GPU");
                el.exit();
                return;
            }
        }
        window.request_redraw();
        self.window = Some(window);
    }

    /// PLATFORM GLUE: the app leaves the screen (Android: the system's picker over it, the home key; iOS: the home gesture): the surface goes with the
    /// native window
    fn suspended(&mut self, _el: &ActiveEventLoop) {
        if let Some(g) = self.gpu.as_mut() {
            g.suspend();
        }
    }

    /// PLATFORM GLUE: back on the screen: a new surface, and a frame
    fn foreground(&mut self, _el: &ActiveEventLoop) {
        if let Some(g) = self.gpu.as_mut() {
            g.resume();
        }
        if let Some(w) = &self.window {
            w.request_redraw();
        }
    }

    fn sdl_event(&mut self, _el: &ActiveEventLoop, event: &nfs_window::sdl3_sys::events::SDL_Event) {
        use nfs_window::sdl3_sys::events::{SDL_EVENT_DROP_FILE, SDL_EventType};
        self.gamepads.feed(event);
        // a pad's button is read in the next frame: wake an idle screen
        if let Some(w) = &self.window {
            w.request_redraw();
        }
        // SAFETY: the type field is valid in every member; the drop member's string is SDL's, valid for the event
        unsafe {
            if SDL_EventType(event.r#type) == SDL_EVENT_DROP_FILE && !event.drop.data.is_null() {
                self.model.dropped(path_of(std::ffi::CStr::from_ptr(event.drop.data)));
            }
        }
    }

    fn window_event(&mut self, el: &ActiveEventLoop, _id: WindowId, event: WindowEvent) {
        match event {
            WindowEvent::CloseRequested => {
                self.stop_worker();
                self.outcome = Outcome::Quit;
                el.exit();
            }
            WindowEvent::Resized(s) => {
                if let Some(g) = self.gpu.as_mut() {
                    g.resize(s.width, s.height);
                }
            }
            WindowEvent::RedrawRequested => self.frame(el),
            WindowEvent::KeyboardInput { event } if event.state == ElementState::Pressed => {
                if let PhysicalKey::Code(c) = event.physical_key
                    && let Some(i) = key_input(c)
                {
                    self.model.input(i);
                }
            }
            WindowEvent::CursorMoved { position } => {
                self.cursor = (position.x as f32, position.y as f32);
                self.model.input(Input::Hover(self.cursor.0, self.cursor.1));
            }
            WindowEvent::MouseInput { state: ElementState::Released, button: MouseButton::Left } => {
                self.model.input(Input::Tap(self.cursor.0, self.cursor.1));
            }
            WindowEvent::Touch(t) => {
                let (x, y) = (t.location.x as f32, t.location.y as f32);
                match t.phase {
                    TouchPhase::Started => {
                        self.touch = Some((t.id, x, y));
                        self.model.input(Input::Hover(x, y));
                    }
                    TouchPhase::Ended => {
                        if let Some((id, sx, sy)) = self.touch.take()
                            && id == t.id
                            && (x - sx).hypot(y - sy) < 60.0
                        {
                            self.model.input(Input::Tap(x, y));
                        }
                    }
                    TouchPhase::Cancelled => self.touch = None,
                    TouchPhase::Moved => {}
                }
            }
            _ => {}
        }
        if let Some(w) = &self.window {
            w.request_redraw();
        }
    }

    fn exiting(&mut self, _el: &ActiveEventLoop) {
        self.stop_worker();
    }
}

/// A model in the state a still shows.
fn shot_model(state: &str) -> Result<Model> {
    use nfs_transfer::{Phase, Progress};
    let mut m = new_model();
    m.dest = "/storage/emulated/0/Android/data/app/files/game".into();
    m.device = "Living room TV".into();
    let progress = |phase, done: u64, cur: &str| Progress { phase, files_done: 612, files_total: 1593, bytes_done: done, bytes_total: 504 << 20, current: Some(cur.into()), bytes_per_sec: 18.4 * 1048576.0 };
    match state {
        "home" => {}
        "home-picker" => {
            m.pick_file = true;
            m.pick_dir = true;
            m.drop = false;
        }
        "error" => {
            m.pick_file = true;
            m.pick_dir = true;
            m.drop = false;
            m.message(Msg::Failed(model::Fail::NoSpace { need: 1030 << 20, have: 640 << 20 }));
        }
        "receive-starting" => m.screen = model::Screen::Receive,
        "receive-many" => {
            m.screen = model::Screen::Receive;
            let addrs = (0..8).map(|i| format!("192.168.{}.142:9460", 42 + 20 * i)).collect();
            m.message(Msg::Listening { port: 9460, code: "4817".into(), addrs, announced: true });
        }
        "receive" | "receiving" | "receive-error" => {
            m.screen = model::Screen::Receive;
            m.message(Msg::Listening { port: 9460, code: "4817".into(), addrs: vec!["192.168.1.34:9460".into(), "10.8.0.2:9460".into()], announced: true });
            if state == "receiving" {
                m.message(Msg::SenderConnected("Workshop-Desktop-PC-2.local".into()));
                m.message(Msg::Manifest { already: 0 });
                m.message(Msg::Progress(progress(Phase::Copying, 212 << 20, "GameData/Track/Alps/ALPS_TEX.FSH")));
            }
            if state == "receive-error" {
                m.message(Msg::TransferFailed(model::Fail::Timeout));
            }
        }
        "import-starting" => m.screen = model::Screen::Import,
        "import" => {
            m.screen = model::Screen::Import;
            m.message(Msg::Progress(progress(Phase::Copying, 161 << 20, "FEData/Data/Art/MainMenu.fsh")));
        }
        "done" => m.message(Msg::Installed { files: 1593, bytes: 504 << 20, variant: Some("retail disc (USA 2000)") }),
        other => anyhow::bail!("--setup-shot: unknown state {other:?} (home, home-picker, error, receive, receive-many, receive-starting, receiving, receive-error, import, import-starting, done, flow-receive, flow-import)"),
    }
    Ok(m)
}

fn shot_size(default: (u32, u32)) -> (u32, u32) {
    std::env::var("NFS_SHOT_SIZE").ok().and_then(|s| s.split_once('x').and_then(|(a, b)| Some((a.parse::<u32>().ok()?, b.parse::<u32>().ok()?)))).unwrap_or(default)
}

/// `--setup-shot <state> --screenshot <png>`: one state of the screen off screen (1920 x 1080, `NFS_SHOT_SIZE=WxH` changes it), as it is
/// `NFS_SETUP_T` seconds (default 1.2) after the screen began: the frames before it are built at 60 Hz so the eased values are where
/// they would be. `flow-receive` / `flow-import` write a whole scripted run instead (`--screenshot` is then a folder).
fn shot(state: &str, out: &str) -> Result<()> {
    if let Some(kind) = state.strip_prefix("flow-") {
        return flow(kind, out);
    }
    let (w, h) = shot_size((1920, 1080));
    let mut m = shot_model(state)?;
    let secs: f32 = std::env::var("NFS_SETUP_T").ok().and_then(|s| s.parse().ok()).unwrap_or(1.2);
    let mut fonts = font::Fonts::new();
    let mut an = anim::Anim::new(anim::Anim::scale_from_env());
    let mut g = gpu::Gpu::offscreen(w, h)?;
    // the first build places the buttons the focus ring needs
    let steps = (secs * 60.0).round() as u32;
    let mut frame = view::build(&mut m, &mut fonts, &mut an, w as f32, h as f32, 0.0);
    for i in 1..=steps {
        frame = view::build(&mut m, &mut fonts, &mut an, w as f32, h as f32, i as f32 / 60.0);
    }
    let rgba = g.render_rgba(&mut fonts, &frame.verts, view::CLEAR);
    image::save_buffer(out, &rgba, w, h, image::ColorType::Rgba8)?;
    println!("setup screen \"{state}\" ({w}x{h}, t = {secs} s) written to {out}");
    Ok(())
}

/// TEST GLUE: a scripted run of the screen, one PNG per frame at a fixed rate (`NFS_SETUP_FPS`), for the videos: the model is fed the
/// messages a real run would give, at fixed times.
fn flow(kind: &str, dir: &str) -> Result<()> {
    use nfs_transfer::{Phase, Progress};
    use model::Dir;
    let (w, h) = shot_size((1280, 720));
    let fps: f32 = std::env::var("NFS_SETUP_FPS").ok().and_then(|s| s.parse().ok()).unwrap_or(30.0);
    std::fs::create_dir_all(dir)?;
    let mut m = Model::new(Lang::detect(), kind == "import", kind == "import", true, "/storage/emulated/0/Android/data/app/files/game".into());
    m.device = "Living room TV".into();
    let total: u64 = 504 << 20;
    let names = ["GameData/Track/Alps/ALPS_TEX.FSH", "GameData/Cars/993/car.viv", "FEData/Data/Art/MainMenu.fsh", "GameData/Sound/engine.bnk", "GameData/Track/Coastal/COAST.CRP"];
    let prog = move |phase, frac: f64, i: usize| Progress { phase, files_done: (frac * 1593.0) as usize, files_total: 1593, bytes_done: (frac * total as f64) as u64, bytes_total: total, current: Some(names[i % names.len()].into()), bytes_per_sec: 126.0 * 1048576.0 };
    let none = |phase| Progress { phase, files_done: 0, files_total: 0, bytes_done: 0, bytes_total: 0, current: None, bytes_per_sec: 0.0 };
    let mut fonts = font::Fonts::new();
    let mut an = anim::Anim::new(1.0);
    let mut g = gpu::Gpu::offscreen(w, h)?;
    let end = if kind == "import" { 11.5 } else { 13.0 };
    let frames = (end * fps) as u32;
    let mut step = 0u32;
    // the scripted moments, in seconds: (time, what happens)
    let mut fired = std::collections::HashSet::new();
    for i in 0..frames {
        let t = i as f32 / fps;
        let mut at = |key: u32, when: f32, f: &mut dyn FnMut()| {
            if t >= when && fired.insert(key) {
                f();
            }
        };
        if kind == "receive" {
            at(1, 0.7, &mut || m.input(Input::Nav(Dir::Down)));
            at(2, 1.1, &mut || m.input(Input::Nav(Dir::Up)));
            at(3, 1.6, &mut || m.input(Input::Activate));
            at(4, 2.7, &mut || m.message(Msg::Listening { port: 9460, code: "4817".into(), addrs: vec!["192.168.1.34:9460".into(), "10.8.0.2:9460".into()], announced: true }));
            at(5, 4.4, &mut || m.message(Msg::SenderConnected("Workshop-Desktop-PC-2.local".into())));
            at(6, 5.0, &mut || m.message(Msg::Progress(none(Phase::Preparing))));
            at(7, 5.9, &mut || m.message(Msg::Manifest { already: 0 }));
            if (6.3..10.3).contains(&t) {
                let f = ((t - 6.3) / 4.0) as f64;
                m.message(Msg::Progress(prog(Phase::Copying, f, (f * 40.0) as usize)));
            }
            at(8, 10.3, &mut || m.message(Msg::Progress(prog(Phase::Installing, 1.0, 0))));
            at(9, 11.0, &mut || m.message(Msg::Installed { files: 1593, bytes: total, variant: Some("retail disc (USA 2000)") }));
        } else {
            at(1, 0.6, &mut || m.input(Input::Activate));
            at(2, 2.4, &mut || m.message(Msg::PickProgress(0)));
            if (2.4..3.4).contains(&t) {
                m.message(Msg::PickProgress(((t - 2.4) * 1000.0) as u32));
            }
            at(3, 3.5, &mut || m.message(Msg::Picked(PathBuf::from("/tmp/game"), None)));
            at(4, 4.3, &mut || m.message(Msg::Progress(none(Phase::Preparing))));
            if (5.0..8.4).contains(&t) {
                let f = ((t - 5.0) / 3.4) as f64;
                m.message(Msg::Progress(prog(Phase::Copying, f, (f * 40.0) as usize)));
            }
            at(5, 8.4, &mut || m.message(Msg::Progress(prog(Phase::Installing, 1.0, 0))));
            at(6, 9.0, &mut || m.message(Msg::Installed { files: 1593, bytes: total, variant: Some("retail disc (USA 2000)") }));
        }
        m.take_actions();
        let frame = view::build(&mut m, &mut fonts, &mut an, w as f32, h as f32, t);
        // the done screen's own timeline: the beat, the fade into the game
        if m.screen == model::Screen::Done && an.fade_t0.is_none() && an.age() >= view::done_fade_at() {
            an.fade_t0 = Some(t);
        }
        let rgba = g.render_rgba(&mut fonts, &frame.verts, view::CLEAR);
        image::save_buffer(format!("{dir}/f{step:04}.png"), &rgba, w, h, image::ColorType::Rgba8)?;
        step += 1;
    }
    println!("setup flow \"{kind}\" ({w}x{h}, {fps} fps, {frames} frames) written to {dir}");
    Ok(())
}
