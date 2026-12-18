//! **PLATFORM GLUE**: the state machine of the first-start setup screen: what is shown, what the buttons do, what the workers
//! report. No window, no GPU, no files: the tests drive it with inputs and messages.

use nfs_transfer::Progress;
use std::path::PathBuf;

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(crate) enum Lang {
    En,
    Ru,
}

impl Lang {
    /// The system locale: `NFS_LANG`, then the locale variables (`ru_RU.UTF-8`), then the platform's own answer (Android's activity
    /// sets `NFS_LOCALE`, macOS `AppleLocale`, Windows the user's locale name). English when nothing says Russian.
    pub fn detect() -> Self {
        let mut tags: Vec<String> = ["NFS_LANG", "LC_ALL", "LC_MESSAGES", "LANGUAGE", "LANG", "NFS_LOCALE"].iter().filter_map(|k| std::env::var(k).ok()).collect();
        tags.extend(platform_locale());
        Self::from_tags(&tags)
    }

    pub fn from_tags(tags: &[String]) -> Self {
        for t in tags {
            let t = t.trim().to_ascii_lowercase();
            if t.is_empty() || t == "c" || t == "posix" {
                continue;
            }
            return if t.starts_with("ru") { Lang::Ru } else { Lang::En };
        }
        Lang::En
    }
}

#[cfg(target_os = "macos")]
fn platform_locale() -> Option<String> {
    let out = std::process::Command::new("defaults").args(["read", "-g", "AppleLocale"]).output().ok()?;
    String::from_utf8(out.stdout).ok()
}

#[cfg(windows)]
fn platform_locale() -> Option<String> {
    #[link(name = "kernel32")]
    unsafe extern "system" {
        fn GetUserDefaultLocaleName(buf: *mut u16, len: i32) -> i32;
    }
    let mut b = [0u16; 85];
    // SAFETY: a buffer of the documented LOCALE_NAME_MAX_LENGTH
    let n = unsafe { GetUserDefaultLocaleName(b.as_mut_ptr(), 85) };
    (n > 1).then(|| String::from_utf16_lossy(&b[..n as usize - 1]))
}

/// iOS: the first of the player's preferred languages (Settings, Language & Region); an iOS app sees no locale variables
#[cfg(target_os = "ios")]
fn platform_locale() -> Option<String> {
    super::ios::preferred_language()
}

#[cfg(not(any(target_os = "macos", target_os = "ios", windows)))]
fn platform_locale() -> Option<String> {
    None
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(crate) enum Screen {
    Home,
    Receive,
    Import,
    Done,
}

/// What a button does.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(crate) enum Btn {
    PickFile,
    PickFolder,
    Receive,
    Quit,
    Cancel,
    Start,
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(crate) enum Dir {
    Up,
    Down,
    Left,
    Right,
}

#[derive(Clone, Copy, PartialEq, Debug)]
pub(crate) enum Input {
    Nav(Dir),
    Activate,
    Back,
    Tap(f32, f32),
    Hover(f32, f32),
}

/// What the driver (window, threads, the system's picker) has to do.
#[derive(Clone, PartialEq, Debug)]
pub(crate) enum Action {
    PickFile,
    PickFolder,
    StartReceive,
    /// import this path; the second is a folder to delete afterwards (a copy the platform made of a picked folder)
    Import(PathBuf, Option<PathBuf>),
    /// stop the running worker
    CancelWork,
    Quit,
    /// the data is in place: leave the screen and start the game
    Continue,
}

/// Why a worker ended without installing, in a form that is told in either language.
#[derive(Clone, PartialEq, Debug)]
pub(crate) enum Fail {
    NoSpace { need: u64, have: u64 },
    /// not the game's data, or not all of it (the validator's own words)
    Invalid(String),
    Corrupt(String),
    Unsupported(String),
    Timeout,
    /// the player's own cancel: nothing to tell
    Cancelled,
    Other(String),
}

/// What the workers and the platform tell the screen.
#[derive(Clone, Debug)]
pub(crate) enum Msg {
    Listening { port: u16, code: String, addrs: Vec<String>, announced: bool },
    CodeChanged(String),
    SenderConnected(String),
    WrongCode(u32),
    Manifest { already: u64 },
    Progress(Progress),
    /// a transfer ended without installing; the receiver keeps listening
    TransferFailed(Fail),
    Installed { files: usize, bytes: u64, variant: Option<&'static str> },
    /// the worker ended without installing
    Failed(Fail),
    Cancelled,
    /// the system's picker gave a file / a folder (a copy of it on Android) to import
    Picked(PathBuf, Option<PathBuf>),
    PickCancelled,
    /// 1 the folder has no GameData / FEData, 2 the file cannot be opened, 3 no picker here, 4 the copy failed, 5 the picker did not open
    PickFailed(u32),
    /// a picked folder is being copied: per mille done
    #[cfg_attr(not(any(target_os = "android", target_os = "ios")), allow(dead_code))]
    PickProgress(u32),
}

#[derive(Clone, PartialEq, Debug)]
pub(crate) struct Notice {
    pub error: bool,
    pub text: String,
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(crate) enum RxPhase {
    Starting,
    Waiting,
    Connected,
    Transferring,
}

pub(crate) struct Model {
    pub lang: Lang,
    pub screen: Screen,
    pub focus: usize,
    pub pick_file: bool,
    pub pick_dir: bool,
    pub drop: bool,
    pub notice: Option<Notice>,
    pub device: String,
    pub code: String,
    pub port: u16,
    pub addrs: Vec<String>,
    pub announced: bool,
    pub rx: RxPhase,
    pub sender: String,
    pub tries_left: Option<u32>,
    pub progress: Option<Progress>,
    pub resumed_bytes: u64,
    pub picking: bool,
    pub pick_permille: Option<u32>,
    pub installed: Option<(usize, u64, Option<&'static str>)>,
    /// where the data is going (shown on the home screen)
    pub dest: String,
    /// the buttons of the last layout, in focus order
    pub buttons: Vec<(Btn, [f32; 4])>,
    pub actions: Vec<Action>,
    /// how many button presses there have been, and which button (by its place in the list) the last one was: the screen's press feedback
    pub press_seq: u32,
    pub press_idx: usize,
}

impl Model {
    pub fn new(lang: Lang, pick_file: bool, pick_dir: bool, drop: bool, dest: String) -> Self {
        Self {
            lang,
            screen: Screen::Home,
            focus: 0,
            pick_file,
            pick_dir,
            drop,
            notice: None,
            device: String::new(),
            code: String::new(),
            port: 0,
            addrs: Vec::new(),
            announced: false,
            rx: RxPhase::Starting,
            sender: String::new(),
            tries_left: None,
            progress: None,
            resumed_bytes: 0,
            picking: false,
            pick_permille: None,
            installed: None,
            dest,
            buttons: Vec::new(),
            actions: Vec::new(),
            press_seq: 0,
            press_idx: 0,
        }
    }

    /// The buttons a screen has, in focus order (the layout places them).
    pub fn wanted_buttons(&self) -> Vec<Btn> {
        match self.screen {
            Screen::Home => {
                let mut v = Vec::new();
                if self.pick_file {
                    v.push(Btn::PickFile);
                }
                if self.pick_dir {
                    v.push(Btn::PickFolder);
                }
                v.push(Btn::Receive);
                v.push(Btn::Quit);
                v
            }
            Screen::Receive | Screen::Import => vec![Btn::Cancel],
            Screen::Done => vec![Btn::Start],
        }
    }

    fn focus_btn(&self) -> Option<Btn> {
        self.buttons.get(self.focus).map(|b| b.0)
    }

    fn goto(&mut self, s: Screen) {
        self.screen = s;
        self.focus = 0;
        self.buttons.clear();
        self.progress = None;
        self.picking = false;
        self.pick_permille = None;
    }

    pub fn take_actions(&mut self) -> Vec<Action> {
        std::mem::take(&mut self.actions)
    }

    pub fn input(&mut self, i: Input) {
        match i {
            Input::Nav(d) => self.nav(d),
            Input::Activate => {
                if let Some(b) = self.focus_btn() {
                    self.press(b);
                }
            }
            Input::Back => match self.screen {
                Screen::Home => self.press(Btn::Quit),
                Screen::Receive | Screen::Import => self.press(Btn::Cancel),
                Screen::Done => self.press(Btn::Start),
            },
            Input::Tap(x, y) => {
                if let Some(b) = self.hit(x, y) {
                    self.press(b);
                }
            }
            Input::Hover(x, y) => {
                if let Some(i) = self.buttons.iter().position(|(_, r)| inside(r, x, y)) {
                    self.focus = i;
                }
            }
        }
    }

    fn hit(&self, x: f32, y: f32) -> Option<Btn> {
        self.buttons.iter().find(|(_, r)| inside(r, x, y)).map(|b| b.0)
    }

    /// The nearest button in the direction pressed (by the layout's rectangles), else the list's neighbour.
    fn nav(&mut self, d: Dir) {
        let n = self.buttons.len();
        if n < 2 {
            return;
        }
        let c = centre(&self.buttons[self.focus.min(n - 1)].1);
        let mut best: Option<(f32, usize)> = None;
        for (i, (_, r)) in self.buttons.iter().enumerate() {
            if i == self.focus {
                continue;
            }
            let p = centre(r);
            let (dx, dy) = (p.0 - c.0, p.1 - c.1);
            let (along, across) = match d {
                Dir::Up => (-dy, dx.abs()),
                Dir::Down => (dy, dx.abs()),
                Dir::Left => (-dx, dy.abs()),
                Dir::Right => (dx, dy.abs()),
            };
            if along <= 1.0 {
                continue;
            }
            let score = along + across * 2.0;
            if best.is_none_or(|b| score < b.0) {
                best = Some((score, i));
            }
        }
        if let Some((_, i)) = best {
            self.focus = i;
        }
    }

    pub fn press(&mut self, b: Btn) {
        // one picker at a time: the buttons are dimmed while it is open
        if self.picking && matches!(b, Btn::PickFile | Btn::PickFolder | Btn::Receive) {
            return;
        }
        self.press_seq = self.press_seq.wrapping_add(1);
        self.press_idx = self.buttons.iter().position(|x| x.0 == b).unwrap_or(0);
        match b {
            Btn::PickFile => {
                self.notice = None;
                self.picking = true;
                self.actions.push(Action::PickFile);
            }
            Btn::PickFolder => {
                self.notice = None;
                self.picking = true;
                self.actions.push(Action::PickFolder);
            }
            Btn::Receive => {
                self.notice = None;
                self.goto(Screen::Receive);
                self.rx = RxPhase::Starting;
                self.code.clear();
                self.sender.clear();
                self.tries_left = None;
                self.resumed_bytes = 0;
                self.actions.push(Action::StartReceive);
            }
            Btn::Quit => self.actions.push(Action::Quit),
            Btn::Cancel => {
                self.actions.push(Action::CancelWork);
                self.goto(Screen::Home);
            }
            Btn::Start => self.actions.push(Action::Continue),
        }
    }

    /// A drop of a file or folder onto the window (desktop).
    pub fn dropped(&mut self, path: PathBuf) {
        if self.screen == Screen::Home && !self.picking {
            self.start_import(path, None);
        }
    }

    fn start_import(&mut self, path: PathBuf, cleanup: Option<PathBuf>) {
        self.notice = None;
        self.goto(Screen::Import);
        self.actions.push(Action::Import(path, cleanup));
    }

    pub fn message(&mut self, m: Msg) {
        // what a worker still said before it heard of the cancel (an install that was already over does count)
        let of_a_transfer = matches!(
            m,
            Msg::Listening { .. } | Msg::CodeChanged(_) | Msg::SenderConnected(_) | Msg::WrongCode(_) | Msg::Manifest { .. } | Msg::Progress(_) | Msg::TransferFailed(_)
        );
        if self.screen == Screen::Home && of_a_transfer {
            return;
        }
        match m {
            Msg::Listening { port, code, addrs, announced } => {
                self.port = port;
                self.code = code;
                self.addrs = addrs;
                self.announced = announced;
                self.rx = RxPhase::Waiting;
            }
            Msg::CodeChanged(c) => {
                self.code = c;
                self.tries_left = None;
                self.rx = RxPhase::Waiting;
                self.notice = Some(Notice { error: false, text: tr(self.lang, "New code: too many wrong tries.", "Новый код: слишком много неверных попыток.").into() });
            }
            Msg::SenderConnected(name) => {
                self.sender = name;
                self.rx = RxPhase::Connected;
                self.tries_left = None;
                self.notice = None;
            }
            Msg::WrongCode(left) => {
                self.tries_left = Some(left);
                self.notice = Some(Notice {
                    error: true,
                    text: match self.lang {
                        Lang::En => format!("A sender typed a wrong code ({left} tries left)."),
                        Lang::Ru => format!("Отправитель ввёл неверный код (осталось попыток: {left})."),
                    },
                });
            }
            Msg::Manifest { already } => {
                self.rx = RxPhase::Transferring;
                self.resumed_bytes = already;
            }
            Msg::Progress(p) => {
                if self.screen == Screen::Receive {
                    self.rx = RxPhase::Transferring;
                }
                self.progress = Some(p);
            }
            Msg::TransferFailed(f) => {
                self.rx = RxPhase::Waiting;
                self.progress = None;
                self.notice = Some(Notice { error: true, text: explain(self.lang, &f, true) });
            }
            Msg::Installed { files, bytes, variant } => {
                self.goto(Screen::Done);
                self.installed = Some((files, bytes, variant));
            }
            Msg::Failed(f) => {
                self.goto(Screen::Home);
                self.notice = Some(Notice { error: true, text: explain(self.lang, &f, false) });
            }
            Msg::Cancelled => {}
            Msg::Picked(p, cleanup) => {
                if self.screen == Screen::Home {
                    self.start_import(p, cleanup);
                }
            }
            Msg::PickCancelled => {
                self.picking = false;
                self.pick_permille = None;
            }
            Msg::PickFailed(code) => {
                self.picking = false;
                self.pick_permille = None;
                let l = self.lang;
                let text = match code {
                    1 => tr(l, "That folder does not hold the game's GameData and FEData folders. Pick the folder of the game itself.", "В этой папке нет папок GameData и FEData. Выберите папку самой игры."),
                    2 => tr(l, "That file could not be opened. Pick it again, or copy it to the device's storage first.", "Этот файл не удалось открыть. Выберите его ещё раз или сначала скопируйте во внутреннюю память."),
                    3 if !self.drop => tr(l, "There is no file picker on this device: receive the data over the network.", "На этом устройстве нет выбора файлов: примите данные по сети."),
                    5 => tr(l, "The file picker did not open. Try again, drop the file or folder on the window, or receive the data over the network.", "Окно выбора не открылось. Повторите, перетащите файл или папку в окно либо примите данные по сети."),
                    3 => tr(l, "There is no file picker on this system: drop the file or folder on the window, or receive the data over the network.", "В этой системе нет выбора файлов: перетащите файл или папку в окно либо примите данные по сети."),
                    _ => tr(l, "Copying the folder failed. Check the free space and try again.", "Не удалось скопировать папку. Проверьте свободное место и повторите."),
                };
                self.notice = Some(Notice { error: true, text: text.into() });
            }
            Msg::PickProgress(p) => self.pick_permille = Some(p),
        }
    }
}

fn inside(r: &[f32; 4], x: f32, y: f32) -> bool {
    x >= r[0] && x <= r[0] + r[2] && y >= r[1] && y <= r[1] + r[3]
}

fn centre(r: &[f32; 4]) -> (f32, f32) {
    (r[0] + r[2] / 2.0, r[1] + r[3] / 2.0)
}

pub(crate) fn tr(l: Lang, en: &'static str, ru: &'static str) -> &'static str {
    match l {
        Lang::En => en,
        Lang::Ru => ru,
    }
}

pub(crate) fn mb(b: u64) -> String {
    let m = b as f64 / (1024.0 * 1024.0);
    if m >= 1024.0 { format!("{:.2} GB", m / 1024.0) } else if m >= 10.0 { format!("{m:.0} MB") } else { format!("{m:.1} MB") }
}

pub(crate) fn mb_ru(b: u64) -> String {
    mb(b).replace("GB", "ГБ").replace("MB", "МБ").replace('.', ",")
}

pub(crate) fn size(l: Lang, b: u64) -> String {
    match l {
        Lang::En => mb(b),
        Lang::Ru => mb_ru(b),
    }
}

/// A failure in plain words. `receiving`: the receiver keeps listening, so the text ends with what to do next.
pub(crate) fn explain(l: Lang, f: &Fail, receiving: bool) -> String {
    match (f, l) {
        // the disk filled up on the way: how much was missing is not known
        (Fail::NoSpace { need: 0, have }, Lang::En) => format!("The device ran out of space ({} free). Free some space and try again.", mb(*have)),
        (Fail::NoSpace { need: 0, have }, Lang::Ru) => format!("На устройстве закончилось место (свободно {}). Освободите место и повторите.", mb_ru(*have)),
        (Fail::NoSpace { need, have }, Lang::En) => format!("Not enough free space: {} needed, {} free. Free some space on the device and try again.", mb(*need), mb(*have)),
        (Fail::NoSpace { need, have }, Lang::Ru) => format!("Недостаточно свободного места: нужно {}, свободно {}. Освободите место на устройстве и повторите.", mb_ru(*need), mb_ru(*have)),
        (Fail::Invalid(d), Lang::En) => format!("This is not the complete game data: {d}. Pick the folder, ZIP or disc image of the full game."),
        (Fail::Invalid(d), Lang::Ru) => format!("Это не полные данные игры: {d}. Выберите папку, ZIP или образ диска с полной игрой."),
        (Fail::Corrupt(d), Lang::En) => format!("The data is damaged ({d}). Copy it again from the original."),
        (Fail::Corrupt(d), Lang::Ru) => format!("Данные повреждены ({d}). Скопируйте их заново с оригинала."),
        (Fail::Unsupported(d), Lang::En) => format!("This kind of file cannot be read: {d}"),
        (Fail::Unsupported(d), Lang::Ru) => format!("Этот тип файла не читается: {d}"),
        (Fail::Timeout, Lang::En) if receiving => "The connection was lost. Send again: what already arrived is kept and the transfer continues.".into(),
        (Fail::Timeout, Lang::En) => "Timed out. Try again.".into(),
        (Fail::Timeout, Lang::Ru) if receiving => "Соединение потеряно. Отправьте снова: то, что уже пришло, сохранено, передача продолжится.".into(),
        (Fail::Timeout, Lang::Ru) => "Время ожидания вышло. Повторите.".into(),
        (Fail::Other(d), Lang::En) if receiving => format!("The transfer stopped: {d}. Send again, it continues where it stopped."),
        (Fail::Other(d), Lang::Ru) if receiving => format!("Передача прервалась: {d}. Отправьте снова, она продолжится с того же места."),
        (Fail::Cancelled, _) => String::new(),
        (Fail::Other(d), _) => d.clone(),
    }
}

/// `nfs_transfer`'s error as a [`Fail`] (the screen tells it in the player's language).
pub(crate) fn classify(e: &nfs_transfer::Error, free: Option<u64>) -> Fail {
    use nfs_transfer::Error as E;
    match e {
        E::NoSpace => Fail::NoSpace { need: 0, have: free.unwrap_or(0) },
        E::Invalid(d) => Fail::Invalid(d.clone()),
        E::Corrupt { path, why } => Fail::Corrupt(format!("{path}: {why}")),
        E::Unsupported(d) => Fail::Unsupported(d.clone()),
        E::Timeout => Fail::Timeout,
        E::Io(_) | E::PeerCancelled(_) | E::Protocol(_) | E::Rejected(_) | E::Version { .. } | E::HashMismatch { .. } => Fail::Other(e.to_string()),
        E::BadCode { tries_left } => Fail::Other(format!("wrong code ({tries_left} tries left)")),
        E::TooManyTries => Fail::Other(e.to_string()),
        E::Cancelled => Fail::Cancelled,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn home(pick: bool) -> Model {
        let mut m = Model::new(Lang::En, pick, pick, !pick, "/x".into());
        m.buttons = m.wanted_buttons().iter().enumerate().map(|(i, b)| (*b, [0.0, i as f32 * 100.0, 200.0, 80.0])).collect();
        m
    }

    #[test]
    fn the_locale_picks_russian_only_for_ru() {
        let s = |v: &[&str]| v.iter().map(|x| x.to_string()).collect::<Vec<_>>();
        assert_eq!(Lang::from_tags(&s(&["ru_RU.UTF-8"])), Lang::Ru);
        assert_eq!(Lang::from_tags(&s(&["", "C", "ru-RU"])), Lang::Ru);
        assert_eq!(Lang::from_tags(&s(&["en_US.UTF-8", "ru"])), Lang::En);
        assert_eq!(Lang::from_tags(&[]), Lang::En);
    }

    #[test]
    fn the_dpad_moves_between_buttons_and_enter_presses() {
        let mut m = home(true);
        assert_eq!(m.wanted_buttons(), [Btn::PickFile, Btn::PickFolder, Btn::Receive, Btn::Quit]);
        m.input(Input::Nav(Dir::Down));
        m.input(Input::Nav(Dir::Down));
        assert_eq!(m.focus, 2);
        m.input(Input::Nav(Dir::Up));
        assert_eq!(m.focus, 1);
        m.input(Input::Nav(Dir::Left));
        assert_eq!(m.focus, 1, "nothing to the left");
        m.input(Input::Activate);
        assert_eq!(m.take_actions(), [Action::PickFolder]);
    }

    #[test]
    fn a_tap_presses_the_button_under_it_and_back_leaves() {
        let mut m = home(false);
        m.input(Input::Tap(10.0, 10.0));
        assert_eq!(m.screen, Screen::Receive);
        assert_eq!(m.take_actions(), [Action::StartReceive]);
        m.input(Input::Back);
        assert_eq!((m.screen, m.take_actions()), (Screen::Home, vec![Action::CancelWork]));
        m.input(Input::Back);
        assert_eq!(m.take_actions(), [Action::Quit]);
    }

    #[test]
    fn one_picker_at_a_time_and_no_space_frees_the_buttons() {
        let mut m = home(true);
        m.input(Input::Activate);
        m.input(Input::Activate);
        m.press(Btn::PickFolder);
        m.press(Btn::Receive);
        assert_eq!(m.take_actions(), [Action::PickFile]);
        m.message(Msg::Failed(Fail::NoSpace { need: 9, have: 1 }));
        assert!(!m.picking);
        m.press(Btn::PickFile);
        assert_eq!(m.take_actions(), [Action::PickFile]);
        m.message(Msg::PickCancelled);
        assert!(!m.picking);
    }

    #[test]
    fn a_cancelled_worker_says_nothing_more_but_a_finished_install_counts() {
        let mut m = home(false);
        m.press(Btn::Receive);
        m.press(Btn::Cancel);
        m.message(Msg::WrongCode(3));
        m.message(Msg::TransferFailed(Fail::Timeout));
        assert!(m.notice.is_none() && m.progress.is_none());
        m.message(Msg::Installed { files: 1, bytes: 1, variant: None });
        assert_eq!(m.screen, Screen::Done);
    }

    #[test]
    fn a_drop_starts_an_import_and_a_failure_comes_back_with_words() {
        let mut m = home(false);
        m.dropped("/a/b.zip".into());
        assert_eq!(m.screen, Screen::Import);
        assert_eq!(m.take_actions(), [Action::Import("/a/b.zip".into(), None)]);
        m.message(Msg::Failed(Fail::NoSpace { need: 2 << 30, have: 1 << 30 }));
        assert_eq!(m.screen, Screen::Home);
        assert!(m.notice.as_ref().is_some_and(|n| n.error && n.text.contains("2.00 GB") && n.text.contains("1.00 GB")));
    }

    #[test]
    fn the_receive_flow_shows_code_progress_and_the_end() {
        let mut m = home(false);
        m.input(Input::Tap(10.0, 10.0));
        m.message(Msg::Listening { port: 9460, code: "1234".into(), addrs: vec!["10.0.0.5:9460".into()], announced: true });
        assert_eq!((m.rx, m.code.as_str()), (RxPhase::Waiting, "1234"));
        m.message(Msg::WrongCode(3));
        assert_eq!(m.tries_left, Some(3));
        m.message(Msg::SenderConnected("PC".into()));
        assert_eq!(m.rx, RxPhase::Connected);
        m.message(Msg::TransferFailed(Fail::Timeout));
        assert_eq!(m.rx, RxPhase::Waiting);
        assert!(m.notice.as_ref().unwrap().text.contains("kept"));
        m.message(Msg::Installed { files: 3, bytes: 9, variant: None });
        assert_eq!(m.screen, Screen::Done);
    }
}
