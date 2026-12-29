//! The switches' storage and start-up choice: mode, `NFS_ENH` / GPU class, `enhancements.json`, the A/B key, the layouts dir.
use super::*;

/// How the switches were chosen at start.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Mode {
    /// the player's own (`enhancements.json`, or an `NFS_ENH` list / `all`)
    Normal,
    /// `NFS_ENH=off`: the original, with none of the front-end additions (see the module docs)
    HardOriginal,
}

static MODE: std::sync::OnceLock<Mode> = std::sync::OnceLock::new();

/// Pin the mode for the run (the game's start-up, once). Until then — a library user, the engine's
/// own tests — the front-end additions are absent, i.e. the original.
pub fn init(mode: Mode) {
    let _ = MODE.set(mode);
}

/// Whether the front-end additions (the entry button, the screen, the strings) exist in this run.
pub fn enabled() -> bool {
    MODE.get() == Some(&Mode::Normal)
}

/// The switches at start and how they were chosen: `NFS_ENH` over the stored file over the default
/// (every entry at its default level).
pub fn load() -> (Enhancements, Mode) {
    let env = std::env::var("NFS_ENH").ok();
    let file = read_file();
    let r = load_with(env.as_deref(), file.as_deref());
    // ENH-LITE: neither a list in the environment nor a stored file = the first run (or a player who never
    // touched the panel): the set is still the full defaults here, the GPU class is not known yet; the
    // renderer's start-up decides ([`auto_pending`], `app::session`). Nothing is written.
    let env_chosen = env.as_deref().is_some_and(|v| !v.trim().is_empty());
    if !env_chosen && file.is_none() {
        AUTO_PENDING.store(true, std::sync::atomic::Ordering::Relaxed);
    }
    // ENH-VIEW: the original-look view kept from the last run, only for the player's own stored set (an `NFS_ENH` list is a
    // scripted / command-line choice: it neither reads nor writes the view)
    STORED_VIEW.store(!env_chosen && file.as_deref().is_some_and(parse_view), std::sync::atomic::Ordering::Relaxed);
    ENV_CHOSEN.store(env_chosen, std::sync::atomic::Ordering::Relaxed);
    r
}

static STORED_VIEW: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);
static ENV_CHOSEN: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);

/// ENH-VIEW: `enhancements.json` said the last run ended in the original-look view (the `0` key / the panel's «графика» row):
/// this one starts in it, the stored levels kept for the way back. Always `false` when `NFS_ENH` chose the set.
pub fn stored_view() -> bool {
    STORED_VIEW.load(std::sync::atomic::Ordering::Relaxed)
}

/// ENH-VIEW: `NFS_ENH` chose this run's set — the view is then not written either.
pub fn env_chosen() -> bool {
    ENV_CHOSEN.load(std::sync::atomic::Ordering::Relaxed)
}

/// ENH-VIEW: the file's `"view"`: `"original"` = the original-look view was on; anything else (or none: every older file) = off.
pub fn parse_view(text: &str) -> bool {
    serde_json::from_str::<serde_json::Value>(text).ok().and_then(|v| v.get("view").and_then(|w| w.as_str()).map(|w| w == VIEW_ORIGINAL)).unwrap_or(false)
}

/// ENH-VIEW: the stored word of the original-look view.
pub const VIEW_ORIGINAL: &str = "original";

static AUTO_PENDING: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);

/// ENH-LITE: whether this run's set is the "no choice made yet" default, to be matched to the GPU
/// (a weak one gets the light preset, `Enhancements::lite`) once the adapter is known; taken once.
pub fn auto_pending() -> bool {
    AUTO_PENDING.swap(false, std::sync::atomic::Ordering::Relaxed)
}

/// ENH-LITE: the set for a first run on an adapter of this class — the full defaults, or the light
/// preset for a weak GPU. `NFS_GPU_CLASS=weak|strong` forces the class (test glue: the Mac is strong).
pub fn auto_set(class: nfs_renderer::GpuClass) -> (Enhancements, nfs_renderer::GpuClass) {
    let class = match std::env::var("NFS_GPU_CLASS").ok().as_deref().map(str::to_ascii_lowercase).as_deref() {
        Some("weak") | Some("light") | Some("lite") => nfs_renderer::GpuClass::Weak,
        Some("strong") | Some("full") => nfs_renderer::GpuClass::Strong,
        _ => class,
    };
    let mut set = if class == nfs_renderer::GpuClass::Weak { Enhancements::lite() } else { Enhancements::all() };
    // PLATFORM GLUE: a phone's screen has far more pixels than its GPU has time for: an iPhone 16 at 2556x1179 runs the full set at
    // 37 fps, 46-50 with MetalFX's temporal scaler (67-50 %), 60 with its spatial one at 59 % (E34's level 6), the light set at 60
    if cfg!(target_os = "ios") && class != nfs_renderer::GpuClass::Weak {
        set.set_level(nfs_renderer::E38, nfs_renderer::UP_METALFX);
        set.set_level(nfs_renderer::E34, 6);
    }
    // PLATFORM GLUE (Android): the realme 8 Pro's Adreno 618 (a weak GPU: the light set) draws a race at 2290x1080 in ~190 ms with the
    // light set, ~125 ms with none (the main pass, fill-rate bound); at the 50 % render scale (E3's level 1) the light set takes ~67 ms
    // (packaging/android/README.md, "Measured")
    if cfg!(target_os = "android") {
        set.set_level(nfs_renderer::E3, 1);
    }
    (set, class)
}

pub(crate) fn load_with(env: Option<&str>, file: Option<&str>) -> (Enhancements, Mode) {
    if let Some(v) = env {
        let mut unknown = Vec::new();
        match Enhancements::parse_override(v, &mut unknown) {
            Some(e) => {
                for u in &unknown {
                    tracing::warn!(token = %u, "NFS_ENH: no such enhancement");
                }
                let hard = v.trim().eq_ignore_ascii_case("off") || v.trim().eq_ignore_ascii_case("none");
                return (e, if hard { Mode::HardOriginal } else { Mode::Normal });
            }
            None => tracing::warn!(value = %v, "NFS_ENH: empty value ignored"),
        }
    }
    (file.map(parse_file).unwrap_or_else(Enhancements::all), Mode::Normal)
}

/// `enhancements.json` — in `NFS5_SAVE_DIR` when that is set (a scripted run owns its directory
/// and must not read the player's file), else the port's data dir
/// (`nfs_assets::platform::data_dir`). Never inside the `.sav`.
pub fn settings_path() -> PathBuf {
    let dir = crate::config::save_root();
    dir.join("enhancements.json")
}

fn read_file() -> Option<String> {
    std::fs::read_to_string(settings_path()).ok()
}

/// The set a stored file gives; unreadable → the default (every entry at its default level). The
/// file is `{"version": 2, "levels": {"E1": 2, …}}`; the first format `{"version": 1, "switches":
/// {"E1": true, …}}` reads too (`true` = the entry's default level, `false` = off), and so does a
/// boolean in `levels`. A token the file does not name is at its default.
pub fn parse_file(text: &str) -> Enhancements {
    let Ok(v) = serde_json::from_str::<serde_json::Value>(text) else { return Enhancements::all() };
    let Some(map) = v.get("levels").or_else(|| v.get("switches")).and_then(|s| s.as_object()) else { return Enhancements::all() };
    let stored = |v: &serde_json::Value| match v {
        serde_json::Value::Bool(b) => Some(EnhancementStored::Bool(*b)),
        serde_json::Value::Number(n) => n.as_u64().map(|l| EnhancementStored::Level(l.min(u8::MAX as u64) as u8)),
        _ => None,
    };
    // ENHANCEMENT E34 (temporal levels, file version 3): the old spatial levels 1..3 (quality / balanced / performance) are now 5..7 - the
    // temporal ones took 1..4 - so a file written before keeps its meaning
    let version = v.get("version").and_then(|n| n.as_u64()).unwrap_or(1);
    let mut set = Enhancements::from_stored_in(
        ENHANCEMENT_REGISTRY,
        map.iter().filter_map(|(k, v)| {
            let s = stored(v)?;
            Some((k.as_str(), match s {
                EnhancementStored::Level(l @ 1..=3) if k == "E34" && version < 3 => EnhancementStored::Level(l + 4),
                // ENHANCEMENT ENH-COAT (file version 5): E8's levels are the lacquer's now (1 new, 2 normal, 3 worn); the old ones were the
                // faces' size - 1 low (128 px) and 2 high (256 px). Low becomes normal, high becomes new (a sharper coat, the old high's
                // detail)
                EnhancementStored::Level(1) if k == "E8" && version < 5 => EnhancementStored::Level(2),
                EnhancementStored::Level(2) if k == "E8" && version < 5 => EnhancementStored::Level(1),
                // ENHANCEMENT E41 (file version 7): the textures are off / on now; every older level above 0 (x2, x4, the first «новые») is on
                EnhancementStored::Level(l @ 2..) if k == "E41" && version < 7 => EnhancementStored::Level(l.min(1)),
                s => s,
            }))
        }),
    );
    // ENHANCEMENT ENH-UPSCALER (file version 4): the upscaler choice E38 and FSR's sharpness E39 are new. A file of an older version has
    // E34 (MetalFX) or E37 (FSR) above 0 = that backend was on: the choice becomes it, with the stored level kept as the backend's
    // mode / scale and E39 at its default (E37 always sharpened by 0.3); with neither on the choice stays off.
    if version < 4 {
        set.infer_upscaler(false);
    }
    set
}

/// The stored form: `{"version": 7, "levels": {"E1": 2, …}}` (3: E34's levels renumbered; 4: the upscaler choice E38, see `parse_file`;
/// 5: E8's levels are the clear coat's; 6: E41's levels were original / x2 / x4; 7: E41 is off / on).
pub fn file_text(e: &Enhancements) -> String {
    file_text_view(e, false)
}

/// [`file_text`] with ENH-VIEW's `"view": "original"` when the original-look view is on (an extra key: an older build reads the
/// levels and ignores it, so no version step).
pub fn file_text_view(e: &Enhancements, original_view: bool) -> String {
    let levels: serde_json::Map<String, serde_json::Value> = e.pairs_in(ENHANCEMENT_REGISTRY).into_iter().map(|(k, l)| (k.to_string(), l.into())).collect();
    let v = if original_view {
        serde_json::json!({ "version": 7, "view": VIEW_ORIGINAL, "levels": levels })
    } else {
        serde_json::json!({ "version": 7, "levels": levels })
    };
    serde_json::to_string_pretty(&v).unwrap_or_default() + "\n"
}

/// Save on change: the player's own levels and (ENH-VIEW) whether the original-look view is on. Best effort: a read-only data
/// dir loses the setting, not the game.
pub fn save(e: &Enhancements, original_view: bool) {
    let path = settings_path();
    if let Err(err) = save_to(&path, e, original_view) {
        tracing::warn!(path = %path.display(), error = %err, "enhancements.json not saved");
    }
}

/// [`save`] at a given path (the directory is created).
pub fn save_to(path: &std::path::Path, e: &Enhancements, original_view: bool) -> std::io::Result<()> {
    if let Some(dir) = path.parent() {
        std::fs::create_dir_all(dir)?;
    }
    std::fs::write(path, file_text_view(e, original_view))
}

/// The A/B key (`0`, the window handler's `App::enh_key`): the player's set <-> every switch off (or, with the player's own set already all
/// off, every default). Returns the set to show and the player's set to bring back by the next press (`None`
/// = this press is the way back). **The A/B is a view, never stored**: before ENH-SAVE the key saved whatever
/// it showed, so two presses (off, then "all") overwrote the player's levels with the registry defaults —
/// «everything is reset» (2026-10-04).
pub fn ab_toggle(current: Enhancements, stash: Option<Enhancements>) -> (Enhancements, Option<Enhancements>) {
    match stash {
        Some(player) => (player, None),
        None => (if current.any_on() { Enhancements::ORIGINAL } else { Enhancements::all() }, Some(current)),
    }
}

/// Where the port-own layouts live: `$NFS5_REMASTER_DIR`, `enhanced/layouts` in the game root
/// (the packaged data, `packaging/stage_data.sh`), beside the executable / in a macOS bundle's Resources,
/// then — a build run from the repository — its own `enhanced/layouts`. `remaster/` (the folder's
/// earlier name) is accepted after `enhanced/` at every place.
pub fn layouts_dir(paths: &GamePaths) -> Option<PathBuf> {
    enhanced_subdir(Some(&paths.root), "layouts")
}

/// `enhanced/<sub>` (also ENHANCEMENT E53's open font, `enhanced/fonts`), searched in [`layouts_dir`]'s order; `root` is the game
/// root when the caller has one.
pub fn enhanced_subdir(root: Option<&std::path::Path>, sub: &str) -> Option<PathBuf> {
    let mut c: Vec<PathBuf> = Vec::new();
    if let Some(d) = std::env::var_os("NFS5_REMASTER_DIR") {
        c.push(PathBuf::from(d).join(sub));
    }
    let exe_dir = std::env::current_exe().ok().and_then(|e| e.parent().map(|d| d.to_path_buf()));
    for folder in nfs_assets::hdpack::ENHANCED_FOLDERS {
        if let Some(root) = root {
            c.push(root.join(folder).join(sub));
        }
        if let Some(d) = &exe_dir {
            c.push(d.join(folder).join(sub));
            c.push(d.join("../Resources").join(folder).join(sub));
        }
        // a build run from the repository (`target/<profile>/`): its own folder two levels up
        if let Some(d) = &exe_dir {
            c.push(d.join("../..").join(folder).join(sub));
        }
        // a debug build only: the repository by its compile-time path (a release binary must not carry the build machine's path)
        #[cfg(debug_assertions)]
        c.push(PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../..").join(folder).join(sub));
    }
    c.into_iter().find(|d| d.is_dir())
}


/// PLATFORM GLUE (GitHub #39): how a touch screen steers ([`VRow::TouchSteer`]); the order is the row's and the stored number's.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum TouchSteer {
    /// a stick that appears under the thumb
    #[default]
    Floating,
    /// a stick with a place of its own
    Fixed,
    /// two buttons
    Buttons,
    /// the accelerometer
    Tilt,
}

impl TouchSteer {
    pub const ALL: [TouchSteer; 4] = [TouchSteer::Floating, TouchSteer::Fixed, TouchSteer::Buttons, TouchSteer::Tilt];

    pub fn from_index(i: usize) -> Option<Self> {
        Self::ALL.get(i).copied()
    }

    /// `delta` ways on in the row's order, round its ends.
    pub fn step(self, delta: i32) -> Self {
        Self::ALL[(self as i32 + delta).rem_euclid(Self::ALL.len() as i32) as usize]
    }
}

/// PLATFORM GLUE (GitHub #52): where the race display stands beside the touch pad ([`VRow::TouchHud`]); the order is the row's and the
/// stored number's.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum TouchHud {
    /// the dials and the map at the top, clear of the pad
    #[default]
    Raised,
    /// the original's places
    Original,
}

impl TouchHud {
    pub const ALL: [TouchHud; 2] = [TouchHud::Raised, TouchHud::Original];

    pub fn from_index(i: usize) -> Option<Self> {
        Self::ALL.get(i).copied()
    }

    /// `delta` ways on in the row's order, round its ends.
    pub fn step(self, delta: i32) -> Self {
        Self::ALL[(self as i32 + delta).rem_euclid(Self::ALL.len() as i32) as usize]
    }
}

/// The touch screen's stored choices, `touch.json` beside `enhancements.json` (a file of its own: writing it must not make the
/// graphics' set look chosen on a first run). None, unreadable or unknown: the defaults, each value for itself.
pub fn touch_choices() -> (TouchSteer, TouchHud) {
    std::fs::read_to_string(settings_path().with_file_name("touch.json")).map_or_else(|_| Default::default(), |t| parse_touch(&t))
}

pub fn parse_touch(text: &str) -> (TouchSteer, TouchHud) {
    let v = serde_json::from_str::<serde_json::Value>(text).unwrap_or_default();
    let n = |key: &str| v.get(key).and_then(|s| s.as_u64()).map(|s| s as usize);
    (n("steer").and_then(TouchSteer::from_index).unwrap_or_default(), n("hud").and_then(TouchHud::from_index).unwrap_or_default())
}

/// The text of `touch.json`.
pub fn touch_text(steer: TouchSteer, hud: TouchHud) -> String {
    format!("{{\n  \"version\": 1,\n  \"steer\": {},\n  \"hud\": {}\n}}\n", steer as u8, hud as u8)
}

/// Store the player's choices; best effort like [`save`].
pub fn save_touch(steer: TouchSteer, hud: TouchHud) {
    let path = settings_path().with_file_name("touch.json");
    let dir = path.parent().map_or(Ok(()), std::fs::create_dir_all);
    if let Err(err) = dir.and_then(|()| std::fs::write(&path, touch_text(steer, hud))) {
        tracing::warn!(path = %path.display(), error = %err, "touch.json not saved");
    }
}
