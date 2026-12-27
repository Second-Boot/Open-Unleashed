//! Front-end screens from `FEData/Layouts/*.lay`.
//!
//! The `.lay` file is the screen's *appearance*: a list of widgets with a class, a position and size in
//! the original 640×480 design space, colours, and for the picture widgets an `.fsh` in `FEData/Art`
//! plus the entry index inside it. What a widget *does* — and, for a few of them, where it is placed —
//! lives in the executable and is not in the file.
//!
//! This module draws the widgets the file fully describes: the screen background, the solid, outlined
//! and gouraud boxes, the glinty lines and rectangles, the pictures, and every text widget — each in
//! its own `fontPathName` font, its own `foreColor` and its own `align`. `NFS5.HEADER` carries no
//! `pos`, but the `pos` attribute is registered with a zero default (0x524735), so the class default
//! *is* the screen origin and the header draws there like any other label. A widget whose `stringID`
//! is 0 draws nothing: that id is the shipped "Hello, World!" placeholder. The widgets whose
//! *content* comes from the executable (`NFS5.3DCAR`, `NFS5.ListBox`, `NFS5.CONTROLLERSETUP`, and
//! an `NFS5.AccessorWatch` whose accessor the port cannot resolve) are counted and skipped rather
//! than guessed at; `unrendered()` reports them. `NFS5.CarLogo` *is* drawn once the caller binds a
//! car to it with [`LayoutScreen::set_car_logo`]: the pack and the entry pair both come from the
//! car's own `nfs5.car` record (+0x147 and +0x1F6).
//!
//! **Alignment** is the original's (`FeLabel::draw` 0x5232AD and `FeText_draw` 0x4DA3D7, CONFIRMED):
//! `align` 0/1/2 anchors the text at the widget box's left edge / midpoint / right edge, and the
//! string is then drawn at `anchor`, `anchor − width/2` or `anchor − width`, with the result rounded
//! to whole pixels. The front end's default font is `Univers8b.ffn` (loaded at FE start-up,
//! 0x4C72B1).
//!
//! The design space is 4:3, so the screen is letterboxed inside the window rather than stretched.

use nfs_assets::GamePaths;
use nfs_assets::texture::decode_pack;
use nfs_formats::ctr::ControlLibrary;
use nfs_formats::lay::Layout;
use nfs_formats::locale::Strings;
use nfs_renderer::{Renderer, Sprite, TextureData, TextureId};
use std::collections::HashMap;
use std::sync::Arc;

use crate::text::BitmapFont;
use class::WidgetClass;

mod bar_oval;
mod bevel;
use bevel::FeRect;
mod class;
mod career_tabs;
mod chronicle;
mod combo;
mod deadzone;
mod dialog_draw;
mod end_of_era_draw;
pub mod fe_depth;
mod geometry;
pub mod glints;
mod input;
mod lists;
mod movie;
pub mod pad;
pub mod loading;
pub mod nav;
mod parts;
use parts::TemplateSpot;
mod build;
mod values;
mod pictures;
mod cursor;
mod controls;
mod pointer;
mod paint;

/// Where a glinty flourish is drawn: the widget `i`, its corner and its size in pixels
/// (`LayoutScreen::glinty_flourish`).
#[derive(Clone, Copy)]
struct GlintySpot {
    i: usize,
    x: f32,
    y: f32,
    w: i32,
    h: i32,
}
mod picker;
mod text_draw;
mod transition;
mod wrap_glint;
mod widgets;
use widgets::WidgetDraw;
pub use geometry::*;
pub use wrap_glint::*;
use movie::{filename_illegal_char, MoviePlayer};
#[cfg(test)]
use movie::movie_advance_frames;

/// The front end's and the HUD's string tables, as the original loads them (`RE/notes/hud.md`
/// "FEStrings.loc"):
///
/// ```text
/// 0x4E04F0 (FE start-up, 0x4D366E)
///   sprintf(buf, "%sFEStrings.loc", [0x65B340] = install.txt line 40, FEData\locale\)  0x4E0532
///   file = 0x59D8E0(buf, 0x4E07B0())       ; 0x4E07B0 is the FEMemory pool [0x5D9B48], not a language
///   push file onto [0x690714]             ; the only table 0x4E06D0 walks
///   lang = 0x4B73F0([0x65B39C])           ; the registry string "Language"
///   lang >= 7 -> 0, lang < 0 -> 6; [0x690710] = lang   (0x4E0586…0x4E0598; read back by 0x4E0750)
///   0x536D80(file, 0, lang) for every table
/// 0x41E170 (HUD start-up): sprintf("%shud.loc", [0x65B310] = line 28, gamedata\dashhud\),
///   0x59D8E0, [0x60C974] = file, 0x536D80(file, 0, 0x4B73F0())       (0x41E1BF…0x41E1FE)
/// ```
///
/// 0x4B73F0 maps the registry value `Language` (HKLM, REG_SZ; written as `"English"` when it is
/// missing, 0x4B7434…0x4B7474) by exact, case-sensitive compare: `English` 0, `French` 1,
/// `German` 2, `Italian` 3, `Spanish` 4, `Swedish` 5, `PortBrzl` 6, anything else 0
/// (0x4B74DD…0x4B76E6). The port has no Windows registry; it reads the value from the install's
/// registry exports (`GamePaths::language`, `game_info/regs/*.reg`), with the original's default.
/// The same index is what the original copies into the `LANGUAGE` option (id 0x32, `[0x657C84]`,
/// 0x4E0750 → 0x4D53A9 / 0x4ED6CB) that the loading screen's `loadtext.fsh` reads.
/// (history: `game-history.md` §21.1)
///
/// **Fallback (the port's, not the original's):** without `FEStrings.loc` the port reads that
/// language's column of `FEStrings.csv` (English first; the original has no CSV reader and would
/// dereference the null table). Without `hud.loc` the HUD reads the CSV's `hud` rows, else the
/// front end's table.
///
/// The front end also needs the table for one geometry rule: a `TEXT` or `LOCALIZEDTEXT` part's
/// `size` is the **extent of the string it draws**, which several templates then position other
/// parts from (`BottomBarButton.ctr`'s own `pos.value` is
/// `(data.align&1)?data.posx-(label.size.width+picture.size.width+data.space):data.posx`).
pub fn load_strings(paths: &GamePaths) -> Strings {
    let raw = paths.language();
    // 0x4E0586: 7 and above fold to 0 (0x4B73F0 answers 0…6, so the fold never acts)
    let lang = if raw >= 7 { 0 } else { raw };
    let table = |dir: std::path::PathBuf, name: &str| {
        let mut t = nfs_formats::loc::LocTable::parse(std::fs::read(GamePaths::find_file(&dir, name)?).ok()?).ok()?;
        t.set_language(lang);
        Some(t)
    };
    // TEST GLUE (ENHANCEMENT E53 open font, `NFS_STRINGS_CSV=<n>`): the front end's and the HUD's strings from
    // `FEStrings.csv`'s language column `n` (0 = English, the column the Russian edition's `.loc` replaced) and its `hud` rows,
    // for stills in another language than the install's; not the original's tables
    if let Some(col) = crate::config::cfg().nfs_strings_csv.as_str().and_then(|v| v.trim().parse::<usize>().ok()) {
        let csv = GamePaths::find_file(&paths.fe_data().join("Locale"), "FEStrings.csv").and_then(|p| std::fs::read(p).ok());
        if let Some(b) = csv {
            let s = Strings::parse(&b, col);
            crate::text::note_strings(&s, true);
            return s;
        }
    }
    let hud = table(paths.game_data().join("DashHud"), "hud.loc");
    if let Some(fe) = table(paths.fe_data().join("Locale"), "FEStrings.loc") {
        let s = Strings::from_loc(&fe, hud.as_ref());
        // ENHANCEMENT E53 (open font): the tables' code page for the open font
        crate::text::note_strings(&s, false);
        return s;
    }
    tracing::warn!("no FEStrings.loc: falling back to FEStrings.csv");
    let csv = GamePaths::find_file(&paths.fe_data().join("Locale"), "FEStrings.csv").and_then(|p| std::fs::read(p).ok());
    let mut s = csv.map(|b| Strings::parse(&b, lang as usize)).unwrap_or_default();
    if let Some(h) = &hud {
        s.hud_by_id = Strings::from_loc(h, None).fe_by_id;
        s.hud_table = true;
    }
    s
}

/// Read `FEData/Controls/*.ctr` — the widget class templates that hold every attribute's default
/// and the pieces each class is made of (`RE/notes/controls.md`).
pub fn load_controls(paths: &GamePaths) -> ControlLibrary {
    let dir = paths.fe_data().join("Controls");
    let Ok(entries) = std::fs::read_dir(&dir) else {
        tracing::debug!(dir = %dir.display(), "no control templates");
        return ControlLibrary::default();
    };
    // `.ctr` is a control template and **`.scr` a screen one** — the directory ships exactly one,
    // `Black Screen 640x480.scr`, which is the template for `REAL.BLACK_640x480`, the id every
    // layout's `[section.0]` carries. It has the same shape as a `.ctr` and the port used to skip
    // it, so the one class that every screen is built on had no template at all here.
    let files = entries.filter_map(|e| e.ok()).filter(|e| e.path().extension().is_some_and(|x| x.eq_ignore_ascii_case("ctr") || x.eq_ignore_ascii_case("scr"))).filter_map(|e| {
        let bytes = std::fs::read(e.path()).ok()?;
        Some(bytes.iter().map(|&b| nfs_formats::locale::cp1252(b)).collect::<String>())
    });
    let lib = ControlLibrary::from_files(files);
    tracing::debug!(classes = lib.len(), "control templates loaded");
    lib
}

/// A widget the player can operate: a button that leads somewhere or runs a callback, or a combo
/// slider that edits the accessor it names.
#[derive(Debug, Clone, PartialEq)]
pub struct Control {
    /// index into `layout.elements`
    pub index: usize,
    pub x: f32,
    pub y: f32,
    pub destination: Option<String>,
    pub callback: Option<String>,
    pub accessor: Option<String>,
    pub string_id: Option<u32>,
    /// `data.offset`, which is **what the button does to the screen stack**, not a position:
    /// `NFS5.GOTOBUTTON`'s bind takes it into `[this+0x144]` (0x4C8F55) and its slot 9 hands the
    /// attribute's own int, `[+0x38]`, to `0x4D2100(destination, offset, 1)` as the second
    /// argument (0x4C94BD…0x4C94CF). `RE/notes/layouts.md`.
    pub offset: i32,
    /// `data.step` — what `NFS5.CARSETTINGBUTTON` adds to its accessor's index when it is pressed.
    /// Its bind takes it into `[this+0x144]` (0x4C1ED7) and its **slot 27**, 0x4C1F20, hands it to
    /// `accessor->slot19(step)`; slot 5 (0x4C1F6C) takes focus and starts 0x529220's 150 ms
    /// repeat, and slot 10 (0x4C1F80) runs slot 27 again on every tick of it. Seventeen of the 34
    /// shipped buttons carry **1** and seventeen **−1** — the left and right arrow of each pair —
    /// so the sign is the whole point. §4.84.
    pub step: i32,
}

/// `NFS5.WORDWRAPACCESSORWATCH`'s own state beyond the accessor watch's (vtable 0x5BAEF4): the
/// text its word-wrap object was built from and the change it is fading out of.
///
/// ```text
/// 0x522EC0  tick: the watch's own tick 0x4BD230 (the label's text from the accessor), then
///           not changing and the label's text != the copy [+0x198]  -> changing [+0x1A0] = 1,
///                                                                        [+0x1A4] = now
///           changing and (now − [+0x1A4] > 0x40, or not animating)  -> rebuild the wrap from the
///           new text (0x523130 / 0x523080), copy it, [+0x184] = [+0x188] = now, changing = 0
/// 0x522DC0  draw: changing -> the colour's alpha times clamp(([+0x1A4] − now)·4 + 0x100, 0, 0xFF)
///           (0x4D87F0) — the old text fades out over 64 ticks
/// ```
///
/// So an animating watch (`data.animating`, `[+0x180]`) whose text changes fades the old text out
/// in half a second and types the new one from its first letter (0x5232E5's budget
/// `([+0x188] − [+0x184]) / 3` starts again from 0); one that does not animate takes the new text on
/// the same tick. The shipped animating ones are `tournament`'s description and the four narrative
/// screens'.
#[derive(Debug, Clone, PartialEq)]
pub struct WrapWatch {
    /// `[+0x198]` — the text the wrap was built from
    pub text: String,
    /// `[+0x1A4]` while `[+0x1A0]` is set — the tick the change was seen
    pub changing: Option<i64>,
    /// `[+0x184]` after a rebuild — the tick the typing starts again from; `None` until the first
    /// change, while the activation's wait (`typewriter`) still rules
    pub restart: Option<i64>,
}

impl WrapWatch {
    /// One tick of 0x522EC0 against the label's current `text` at tick `now`.
    pub fn tick(&mut self, text: &str, now: i64, animating: bool) {
        if self.changing.is_none() && self.text != text {
            self.changing = Some(now);
        }
        if let Some(at) = self.changing
            && (now - at > 0x40 || !animating)
        {
            self.text = text.to_string();
            self.restart = Some(now);
            self.changing = None;
        }
    }

    /// The draw's fade while a change runs (0x522DC4…0x522E10), as a factor on the alpha.
    pub fn fade(&self, now: i64) -> f32 {
        match self.changing {
            Some(at) => ((at - now) * 4 + 0x100).clamp(0, 0xFF) as f32 / 255.0,
            None => 1.0,
        }
    }
}

/// The typing of an animating word-wrap widget — `NFS5.WORDWRAPCONTROL`'s `[+0x14C]`, `[+0x150]`
/// and `[+0x158]`, `NFS5.WORDWRAPACCESSORWATCH`'s `[+0x184]`, `[+0x188]` and `[+0x18C]`; the two
/// classes run the same code on their own offsets:
///
/// ```text
/// 0x5229A0 / 0x522CB4  activate: start = last = now; wait = animating ? 0x97 : 0
/// 0x522A52 / 0x522E14  each draw: 0x4C8820 (the transition's fade) == 0 -> last = now
/// 0x522A6E / 0x522E30  wait != 0: now − start <= wait -> draw nothing
///                                  else start = last = now, wait = 0, and draw nothing
/// 0x522AE2 / 0x522EA4  else the text object 0x523290 gets (start, last): with the flag set it
///                      reveals (last − start) / 3 characters (0x5232FB, a signed divide)
/// 0x52301A             the watch's rebuild on a new text: start = last = now (wait untouched)
/// ```
///
/// So the typing starts from **the tick of the first draw that finds the wait over**, not from
/// tick 152 — a frame that spans several ticks moves it — and it **stops growing while the screen
/// is in a transition**, since `last` is only restamped when the fade is 0.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Typing {
    pub start: i64,
    pub last: i64,
    pub wait: i64,
}

impl Typing {
    /// The activation (0x5229A0 / 0x522CB4) at tick `now`.
    pub fn new(now: i64, animating: bool) -> Self {
        Typing { start: now, last: now, wait: if animating { 0x97 } else { 0 } }
    }

    /// One draw at tick `now`: `None` draws nothing, `Some(n)` reveals `n` characters (the caller
    /// shows the whole text when the widget does not animate).
    pub fn draw(&mut self, now: i64, transitioning: bool) -> Option<usize> {
        if !transitioning {
            self.last = now;
        }
        if self.wait != 0 {
            if now - self.start > self.wait {
                self.start = now;
                self.last = now;
                self.wait = 0;
            }
            return None;
        }
        Some(((self.last - self.start) / 3).max(0) as usize)
    }

    /// The watch's rebuild (0x52301A).
    pub fn restart(&mut self, now: i64) {
        self.start = now;
        self.last = now;
    }
}

/// The design space every `.lay` is authored in.
pub const DESIGN: (f32, f32) = (640.0, 480.0);

/// The 4:3 design letterboxed (pillar-boxed) inside a window of `aspect`: `(fw, x0)`, the design's width and left edge in
/// screen widths (`(1, 0)` at 4:3 and narrower).
#[inline]
pub fn design_pillarbox(aspect: f32) -> (f32, f32) {
    let design_aspect = DESIGN.0 / DESIGN.1;
    if aspect > design_aspect { (design_aspect / aspect, (1.0 - design_aspect / aspect) * 0.5) } else { (1.0, 0.0) }
}

/// Map a design-space rectangle into sprite coordinates, pillar-boxing the 4:3 design inside a window of aspect
/// `aspect`: the position `x` in screen widths, `y` and the size in screen heights.
pub fn design_place(aspect: f32, x: f32, y: f32, w: f32, h: f32) -> ([f32; 2], [f32; 2]) {
    let (fw, x0) = design_pillarbox(aspect);
    ([x0 + x / DESIGN.0 * fw, y / DESIGN.1], [w / DESIGN.1, h / DESIGN.1])
}

/// The inverse of [`design_place`] for a point: the window's `(u, v)` (0..1 across / down) back to design coordinates.
pub fn design_unplace(aspect: f32, u: f32, v: f32) -> (f32, f32) {
    let (fw, x0) = design_pillarbox(aspect);
    ((u - x0) / fw * DESIGN.0, v * DESIGN.1)
}

/// One event of the tournament a `NFS5.TrackSmall2dSpline` watches, as the widget needs it.
///
/// `FETrackSmall2dSpline::update` (0x4FCB40) asks its `Tournament.Tournament` accessor which
/// tournament is selected (0x4FC9A6 registers it, 0x4FC9B9 keeps the object), takes the event
/// count from `trn+0x39C` (0x503370) and, for event `i`, resolves `trn+0x3A0+i*0xA4` — the track
/// id — into the `nfs5.trk` record (0x5033D0 → 0x4FBF30). From that record it takes **`+0x58`**,
/// the small art name, and loads `<TrackArt>/<name>.fsh` (0x4FCC7E, `"%s%s.fsh"`), keeping its
/// entries **0, 1 and 2** (0x4FCCA5, 0x4FCCB4, 0x4FCCC0).
#[derive(Debug, Clone, PartialEq)]
pub struct TrackMapEvent {
    /// the `nfs5.trk` record's `+0x58` — `alpsSpSm` and the like, without the extension
    pub art: String,
    /// the event's `+4`: with it set the widget draws entry **2** (`f`) instead of entry 1 (`s`),
    /// because a point-to-point track driven backwards starts where it normally finishes
    /// (0x4FCDFC…0x4FCE0F). The shipped `nfs5.trn` sets it on 39 of its 130 events.
    pub backwards: bool,
    /// the event's `+5`, handed to the blit as its fifth argument: when set the marker's x is
    /// mirrored across the map, `map.x + map.w − marker.x − marker.w` (0x4FCE9F…0x4FCEC8). No
    /// shipped event sets it.
    pub mirror: bool,
    /// the track's name in caps — `FEStrings[trk+4 + 20]`, which is what 0x4FCFAD…0x4FCFBE looks
    /// up for the list beside the map
    pub name: String,
}

/// A resolved [`TrackMapEvent`]: the art, already uploaded, at the place its own header gives.
struct TrackMapArt {
    /// texture, width, height, x, y
    map: Option<(TextureId, f32, f32, f32, f32)>,
    marker: Option<(TextureId, f32, f32, f32, f32)>,
    name: String,
}

/// The timeline's icon entries by (column, row): (resting, hot).
type ChronicleIcons = std::collections::BTreeMap<(usize, usize), (usize, usize)>;

/// One widget's memoised `pair` evaluations, by expression.
type PairMemo = HashMap<String, Option<(i32, i32)>>;

/// [`LayoutScreen::eval_memo`]'s two tables.
#[derive(Default)]
struct EvalMemo {
    pair: HashMap<(usize, u32), PairMemo>,
    one: HashMap<(usize, u32), HashMap<String, i32>>,
}

pub struct LayoutScreen {
    pub layout: Layout,
    /// [`WidgetClass`] of each `layout.elements[i]`, parsed once at load (parallel to it)
    classes: Vec<WidgetClass>,
    /// whether `layout.elements[i]`'s template has a `[state.hover]` ([`can_hover_at`](Self::can_hover_at),
    /// parallel to `layout.elements`; the control library is fixed after load)
    hoverable: Vec<bool>,
    /// The background screen this one is laid over (`screen=` → [`background_layout`]).
    background: Option<Box<LayoutScreen>>,
    /// `("Extras.fsh", 3)` → texture and the entry's own pixel size
    shapes: HashMap<(String, usize), (TextureId, f32, f32)>,
    /// `fontPathName` (lower-cased) → font, plus the front end's default
    fonts: HashMap<String, BitmapFont>,
    white: TextureId,
    /// how long the cursor has been animating, for the frame of a multi-frame shape (§4.152).
    /// `u32::MAX` marks a screen that is somebody's background and draws no pointer.
    cursor_ms: u32,
    /// `[0x690794]` and `[0x690790]`: the shape the clock belongs to and the millisecond it was
    /// first requested, restamped when the request changes (0x4E1CCD…0x4E1CE9)
    cursor_shape_at: std::cell::Cell<(usize, u32)>,
    /// Set while the front end composes several screens into one frame ([`Self::hold_cursor`]): the pointer is then drawn
    /// once, last, by [`Self::pointer_sprite`], not at the end of each screen's own list.
    cursor_held: std::cell::Cell<bool>,
    /// the stamp the two arms of 0x4E1D3E keep for each other: the button state and the
    /// millisecond it last changed
    cursor_btn_at: std::cell::Cell<(bool, u32)>,
    /// `[0x69CAE8]` itself — whether a mouse button is down (0x5299C0)
    cursor_btn: bool,
    /// where the 3D room's turntable stands, in turns — what `FECar3DControl`'s zone test reads
    /// out of the room through `[[0x65B928]+0xE8]`'s slot 0xB4 (§4.153)
    car_spin: f32,
    /// each `NFS5.3DCAR`'s opening parts — `FECar3DControl`'s slot 9 and its step
    /// (`crate::carparts`, §4.153), by widget index
    car_parts: HashMap<usize, crate::carparts::CarParts>,
    /// the `NFS5.3DCAR` widgets whose car has a roof animation (`set_car_roof`)
    car_roof: std::collections::HashSet<usize>,
    /// `[screen+0x261]`, "covered" — set by the manager's 0x4D2000 while a dialog is up, and by
    /// 0x4D1E70 on every layer but the top; a covered screen's widgets answer `isDisabled` and draw
    /// `[state.disabled]` where their template has it (§4.147)
    covered: bool,
    /// `(combo element, row)` — the open drop-down's hovered row, kept from the last frame the
    /// pointer was actually on the list. The original keeps it in `[this+0x1A8]` with
    /// `[this+0x1A4]` as "there is one", and **`FEComboBox`'s leave handler 0x4C6F00 does not
    /// clear either when the pointer has gone onto the list's own scrollbar** — 0x4C6F21 asks the
    /// scrollbar at `[this+0x1B8]` whether it has the pointer now and returns before the
    /// `mov byte [esi+0x1A4], 0` at 0x4C6F31. So the row stays lit while you reach for the bar.
    combo_hover: std::cell::Cell<Option<(usize, usize)>>,
    /// the open drop-down's depth mask in the frame's `overlay` list — the stencil
    /// `[.0 .. .1)`, the masked draws `[.1 .. .2)` — given its depth when the list is appended,
    /// which is where the original's later pass draws it (`drop_down`)
    overlay_mask: std::cell::Cell<Option<(usize, usize, usize)>>,
    /// widget classes the file does not place, with how many of each were skipped
    unrendered: Vec<(String, usize)>,
    /// element index of an `NFS5.CarLogo` → the `.fsh` pack and the first of its two entries
    logos: HashMap<usize, (String, usize)>,
    /// `NFS5.PANEL` element indices the screen deliberately leaves **closed** — the tabs that are
    /// not the selected one, and the CD player. A closed panel draws nothing (0x4CEBC0 returns at
    /// once when `[panel+0x14C]` is null), so it is not a gap; a panel whose file simply would not
    /// load is not in here and is still counted.
    closed: std::collections::HashSet<usize>,
    /// [`Self::closed`] as the load left it: what a panel opened again starts from (`transition.rs` `reopen`)
    closed_at_load: std::collections::HashSet<usize>,
    /// A tab strip's pending button, `FERadioGroup`'s `[+0x158]`: `(strip, button)` — the strip's
    /// index here and the button's in the strip. Its tick (`tick_panels`) makes it current once
    /// the current button is no longer selected.
    pending_tab: Option<(usize, usize)>,
    /// The transition a panel's owner hands its sub-screen for the draw — `(going out, progress)`
    /// of the screen above, `(false, 0)` on a top-level one (see `widget_state`).
    inherited: std::cell::Cell<(bool, i32)>,
    /// `NFS5.RADIOGROUP` or `NFS5.PANEL` element index → the layout its `filename` names, loaded
    /// and drawn inside it (`RE/notes/controls.md` §4.1). Four screens embed a tab strip this way:
    /// `Controllers` takes `controllertabs`, `Options` `optiontabs`, `graphics` `graphicstabs` and
    /// `showcase` `showcasetabs`. `Radio Group.Ctr` gives the class one attribute of its own,
    /// `filename`, and nothing drawable; a panel is the container those strips switch between.
    groups: HashMap<usize, Box<LayoutScreen>>,
    /// element index of a `NFS5.CheckBox` → whether its `boolAccessor` is true. A box with no
    /// entry is **unticked**, which is what the original's own registration says: a bool accessor
    /// is a two-entry list (0x4B8720 hands 0x4BC1F0 a count of 2) and every `QUICKFIX.*` is built
    /// with a default index of 0 (0x4F2584).
    checks: HashMap<usize, bool>,
    /// element index of a `NFS5.CarSettingSlider` → the accessor's index and its list's length,
    /// which is what puts the knob along the track (0x4D0C0C…0x4D0C68)
    knobs: HashMap<usize, (i32, i32)>,
    /// `NFS5.GouraudIndicatorBar` element index → the 0..100 value its `othersource` resolved to.
    /// A bar with no entry here draws nothing, the way an unresolved `AccessorWatch` shows nothing.
    bars: HashMap<usize, i32>,
    /// element index of an `NFS5.ListBox` → its rows and the accessor's current row
    lists: HashMap<usize, (Vec<ListRow>, Option<usize>)>,
    /// element index of the `Parts.AllParts` list → the row its second section header is on.
    /// The rows above it (after row 0) are section one, the parts to buy (0x5152E0).
    list_splits: HashMap<usize, usize>,
    /// element index of an `NFS5.ColorBox` → its accessor's current colour, `[+0x2C]` — what the
    /// closed box shows as a swatch (0x4C60FA…0x4C618B, §4.171.4)
    swatches: HashMap<usize, [u8; 4]>,
    /// element index of an `NFS5.3DCAR` → the offscreen texture its car was rendered into, drawn
    /// full-screen in the widget's own place in the drawing order
    car_views: HashMap<usize, TextureId>,
    /// the widget class templates (`FEData/Controls/*.ctr`), shared with the background screen
    controls: Arc<ControlLibrary>,
    /// the string table, shared the same way — a text part's `size` is its string's extent
    fe_strings: Arc<Strings>,
    /// element index of a `NFS5.TrackSmall2dSpline` → the events of the tournament it watches
    track_maps: HashMap<usize, Vec<TrackMapArt>>,
    /// element index of a `NFS5.MOVIEBOX` → the `.mad` it is playing
    movies: HashMap<usize, MoviePlayer>,
    /// element index of a `NFS5.KNOCKOUTTRACKLIST` → how many rows it has and which one is current
    ko_strip: HashMap<usize, (usize, usize)>,
    /// element index of a `NFS5.BADGE` → the player's name, the rank line under it and the colour
    /// the name is printed in
    badges: HashMap<usize, (String, String, [f32; 4])>,
    /// milliseconds this screen has been up, for the map widget's own cycle (0x4FCB50)
    clock_ms: u32,
    /// each `NFS5.MOVIECIRCLE`'s overlay (0x4CDC80), made on its first draw
    movie_overlays: std::cell::RefCell<HashMap<usize, crate::movie_overlay::MovieOverlay>>,
    /// the credits roll the movie circle draws on the credits screen (0x4CE0F0)
    credits_roll: std::cell::RefCell<Option<crate::movie_overlay::CreditsRoll>>,
    /// each `NFS5.WORDWRAPACCESSORWATCH`'s text as it last laid it out, and its change fade
    /// (`WrapWatch`, 0x522EC0 / 0x522D60), made on its first draw
    wrap_watch: std::cell::RefCell<HashMap<usize, WrapWatch>>,
    /// each animating word-wrap widget's typing stamps ([`Typing`]), made on its first draw
    typing: std::cell::RefCell<HashMap<usize, Typing>>,
    /// each glinting widget's own timer (`glints`), and whether a draw has stepped it yet
    glints: std::cell::RefCell<HashMap<usize, (glints::Glint, bool)>>,
    /// the ticks `NFS_FE_CLOCK` preloaded the clock with — 0 in a game
    preload_ticks: i64,
    /// Memo of the part-expression evaluations (performance work A8, 2026-10-01): `(element index,
    /// depth)` → expression text → its value. An evaluation is a pure function of the element, the
    /// expression, the template, the strings, the fonts, **`shapes`** (a part's art extent) and
    /// **`watch_text`** (an accessor watch's measured text) — everything else a part expression can
    /// name is the `.lay` / `.ctr` text itself. The two mutable inputs clear the memo whenever they
    /// change ([`eval_memo_clear`](Self::eval_memo_clear)), so a hit returns exactly what the
    /// evaluator would compute now.
    eval_memo: std::cell::RefCell<EvalMemo>,
    /// each `NFS5.AccessorWatch`'s `label.text` as its tick last wrote it (0x4BD32C, 0x526980) —
    /// what the part measures its `size` over (0x4E7160); before the first draw, the template's
    watch_text: std::cell::RefCell<HashMap<usize, String>>,
    /// each widget's last state name the template actually had an entry for ([`drawn_state`](Self::drawn_state)) —
    /// 0x5271F0 (§"drawn_state") copies nothing when the live state has no entry, so the part
    /// list it draws is whatever the last successful match left it as, not the current state
    last_drawn_state: std::cell::RefCell<HashMap<usize, String>>,
    /// `FEEndOfEraCallBackList`'s show, when this is the end-of-era screen (`set_end_of_era`)
    end_of_era: Option<end_of_era_draw::EndOfEraScreen>,
    /// the bottom bar's career era tabs, loaded by its slot 21 0x4D7FD0 (`load_career_tabs`)
    career_tabs: Option<career_tabs::CareerTabs>,
    /// the bottom bar's oval flash `[bar+0x278]` (0x520AD0 / 0x520B80, `load_bar_oval`)
    bar_oval: Option<bar_oval::BarOval>,
    /// `[0x65B940]`, the name-box codes the player has typed (`nfs_game::cheats`) — bit 6 is read
    /// by the credits roll
    pub cheat_bits: u32,
    /// `[0x5D8F2C]`, the driver picture the front end has chosen: 8 in the image, written by
    /// `CREATEPLAYERENTER`'s 0x4CF790(8) and by `NFS5.PLAYERDRIVERPICTURE`'s release 0x4CF940.
    /// The app owns the global and hands it to each screen it opens; the pictures' draw 0x4CF7C0
    /// compares it against their own `data.ournumber` (0x4CF83B, 0x4CF8E1).
    pub driver_picture: i32,
    /// the `weeicons.fsh` entry tagged `GLNT`, when this screen has a `NFS5.HEADER` to sweep it
    /// across — `RE/notes/controls.md` §4.25
    glint: Option<usize>,
    /// the `weeicons.fsh` entry tagged `COLB`, the one sprite `NFS5.ColorBox`'s picker draws
    colb: Option<usize>,
    /// the `weeicons.fsh` entries tagged `arc0`…`arc7`, which `NFS5.CONTROLLERSETUP` looks up by
    /// name (`"arc%d"` 0x51C9DA → 0x4D7B20 over the `"%sweeicons.fsh"` its constructor 0x51BFEE
    /// names) — `RE/notes/controls.md` §4.117
    arcs: Option<[usize; 8]>,
    /// where the pointer is, in design coordinates, when it is over the window at all
    /// (`RE/notes/controls.md` §4.39)
    cursor: Option<(f32, f32)>,
    /// PORT-DEVIATION D54: the pointer is the pad's virtual one, so a closed combo under it wears a mark
    pad_mark: bool,
    /// set by [`claim_pointer`](Self::claim_pointer) while a sibling panel holds the window's hit
    /// (EV3): this screen then sees no pointer, though it keeps the one it was handed
    denied: bool,
    /// diagnostic (`hit_sweep`): the scan keeps only the classes the port used to count (the
    /// hoverable and text-entry ones), the stand-in that `hovered_scan_owner` no longer applies
    narrow_hit: bool,
    /// The pointer the **cursor sprite** is drawn at, when it is not `cursor`. The cursor draw
    /// 0x4E1C90 takes the device's position straight from 0x5372A0(6) (0x4D32D9…0x4D32EF), not
    /// from an event, so the pointer moves while the input dispatch 0x4D2850 is dropping the
    /// move events the widgets' hover comes from (`set_pointer`). `RE/notes/controls.md` §4.171.
    pointer: Option<Option<(f32, f32)>>,
    /// whether the left button is held (`RE/notes/controls.md` §4.40 — type 4 down, type 8 up)
    pressed: bool,
    /// the widget that holds the mouse, if one does — `[window+0x120]`, which a widget takes when
    /// it gains focus and gives back when it loses it (`RE/notes/controls.md` §4.57)
    capture: Option<usize>,
    /// how long the pointer has rested on one widget, and which — the tooltip of §4.52 needs
    /// `[widget+0x12C]`, the tick the hover started
    hover_ms: u32,
    hover_of: Option<usize>,
    /// the first row each list draws — `[this+0x1BC]->slot10()` in the original
    /// (`RE/notes/controls.md` §4.45)
    scroll: HashMap<usize, usize>,
    /// the combo slider whose drop-down list is open, by this screen's own element index
    /// (`RE/notes/controls.md` §4.43 — a combo's list is open exactly while it holds focus)
    open_combo: Option<usize>,
    /// `NFS5.ColorBox`'s latch `[0x65B710]` — raised by 0x4C39F0 when the row chosen in a colour
    /// box's list is the custom row (0x4C6D63…0x4C6D6C), read by 0x4C3A00; the editor draws while
    /// the box holds focus and this is up (0x4C3D0C). §4.171.
    picker_latch: bool,
    /// the colour boxes' bind 0x4C3A10 has run for this screen ([`Layout::bind_colour_boxes`])
    picker_bound: bool,
    /// `NFS5.ColorBox`'s picker state — `RE/notes/controls.md` §4.66
    picker: Picker,
    /// the analogue devices the front end can see, in enumeration order — the port's own stand-in
    /// for the record table at `[0x69C9EC]` (`RE/notes/controls.md` §4.17)
    pads: Vec<FePad>,
    /// which pad the `Controller.AllPads` accessor is on (`[accessor+0x28 + pad*4]` selects the
    /// stored value inside every one of the sixteen dead-zone accessors)
    pad_sel: usize,
    /// the sixteen `FEControllerDeadZoneAccessor` values, `[min, max]` per axis per pad — range
    /// 0…0x80, and **0 / 0x80 out of the factory** (0x51E546, 0x51E550)
    deadzone: Vec<[[i32; 2]; 8]>,
    /// the bar and handle a press grabbed — `[this+0x140]`, which slot 5 sets and slot 9 clears
    dz_grab: Option<(usize, u32)>,
    /// `[this+0x144]` — the handle the pointer is **over**, which slot 8 writes whenever nothing
    /// is held (0x51BD02). The draw paints that one amber and the rest dark red.
    dz_hover: Option<(usize, u32)>,
    /// the pad's handle on a dead-zone bar: the `.Max` pair (true) or the `.Min` pair (D54, PAD-SLIDERS)
    dz_pad_max: bool,
    /// `Camera.Current` — which of the four camera slots is on, for `NFS5.CAMERASELECT` (§4.89)
    camera_current: usize,
    /// `Camera.1 … Camera.4` — the view each of the four camera slots holds (0x4E4D40 registers
    /// them as 0, 1, 2, 3), which `NFS5.CAMERAPICTURE`'s draw 0x4BF870 compares with its own
    /// `data.picturenum`
    camera_list: [i32; 4],
    /// The pieces `NFS5.HUD`'s draw 0x4CB970 lays over the `disp` schematic (OPTS, `hud.md` "the
    /// preview"): `(hud.fsh entry, x, y)` in the box's own pixels — the element's stored fraction
    /// times 240 / 180 — and the size factors `640 / W`, `480 / H` (0x4CBBF0, 0x4CBC09) the pieces'
    /// own sizes are multiplied by. The application decides which pieces the options choose.
    hud_preview: (Vec<(usize, f32, f32)>, f32, f32),
    /// which of an open drop-down's scrollbar regions the pointer is on, and whether it is
    /// held — 1 up arrow, 2 down, 3 knob, 4 trough, the numbers 0x4DB2F0 writes (§4.101)
    combo_scroll: Option<(usize, u32, bool)>,
    /// The input boxes that have taken focus — `[widget+0x10C] & 0x40` (§4.109). A set, not one
    /// index, because that is what the binary does: `FeWidget::setFocused` 0x4C7D70 sets its own
    /// flag and calls 0x4C82A0, which is `setState`, and neither it nor anything on that path
    /// clears a sibling's. Cleared when the screen is rebuilt, as the widgets are.
    focused: std::collections::BTreeSet<usize>,
    /// What has been typed into each input box, before it is committed. The original keeps it in
    /// the **accessor** — `FEStringAccessor`'s own `char*` buffer, sized `maxLen + 1` by
    /// `0x59F020` in its ctor 0x4BC8B0 — and the widget only ever calls `vt[0x30]` to insert,
    /// `vt[0x38]` to erase and `vt[0x0C]` to commit. Keeping it beside the widget here is the same
    /// state in a different place: nothing else in this port reads a half-typed value.
    edits: HashMap<usize, String>,
    /// The widgets carrying the **`selected`** flag, `[widget+0x10C] & 8` (§4.109, §4.111). The
    /// front end sets it by name through the helper 0x50D9A0, not from any pointer state.
    selected_flags: std::collections::BTreeSet<usize>,
    /// The widgets whose `selected` flag has been **cleared** since the screen was built — a tab
    /// the block starts as `state=selected` (the bind's own flag) that another tab's click has
    /// since deselected (0x4CFF30 → the old tab's slot 28, 0x4D0310)
    unselected: std::collections::BTreeSet<usize>,
    /// The widgets the screen has **hidden** — `[widget+0x10C] & 0x20` (§4.112). A hidden widget
    /// draws `[state.hidden]`, whose part list in every shipped template is the non-drawable
    /// `data` alone, so it puts nothing on the screen.
    hidden_flags: std::collections::BTreeSet<usize>,
    /// The widgets the screen has **disabled** — `[widget+0x10C] & 0x10` (§4.113), which
    /// 0x4C831E turns into `[state.disabled]`.
    disabled_flags: std::collections::BTreeSet<usize>,
    /// `NFS5.ChroniclePicture`'s pan: where each widget's picture has been dragged to
    /// (`[widget+0x14C]`, `[+0x150]`), and, while a drag is on, which widget it is, where the
    /// pointer took hold (`[+0x144]`, `[+0x148]`) and the offset it had then (`[+0x154]`,
    /// `[+0x158]`). §4.119.
    picture_pan: std::collections::BTreeMap<usize, (f32, f32)>,
    picture_drag: Option<(usize, f32, f32, f32, f32)>,
    /// The five year-and-variant columns the chronicle's timeline is showing — what 0x507B4F's
    /// walk settles on and writes into `[this+0x160]` and `[this+0x174]` (§4.118, §4.122).
    chronicle_columns: Vec<(u32, usize)>,
    /// The timeline's icon pack, and the entry each (column, row) cell shows in its two states —
    /// `0x507340(year, row, variant, hot)`'s two slots (§4.118, §4.123).
    chronicle_icons: (String, ChronicleIcons),
    /// One caption per timeline column — the `фото`-row (kind 0) entry's own `0x6F` text
    /// attachment (`nfs_formats::fsh::Fsh::entry_caption`), always the **resting** frame's
    /// (0x507340's fourth argument, `hot`, is a hardcoded `0` at the caption's own call site,
    /// 0x507C3B — §4.173), `None` when there is no picture-kind entry for the column or its name
    /// is empty (0x507CB9's `je`).
    chronicle_captions: Vec<Option<String>>,
    /// the six `WeeIcons.fsh` entries the combo scrollbar's two arrows cycle (§4.90, §4.101)
    combo_arrows: Option<[usize; 6]>,
    /// `Parts.AllParts`'s own collapsible-header icon — the ctor **0x515160** builds
    /// `"%sWeeIcons.fsh"` (0x5151C0: string 0x5D976C) and caches four entries by index —
    /// `pls1`(3)→`[this+0xA4]`, `min4`(0xB)→`[this+0xA8]`, `pls2`(4)→`[this+0xAC]`,
    /// `pls3`(5)→`[this+0xB0]` — plus a fifth, `BarD`(0xE)→`[this+0xB4]`, for the list's own
    /// scrollbar (already the generic `NFS5.ListBox` art above). The row draw **0x515620**
    /// picks one of the first four by `(al = [this+0x2C]`/`[this+0x2D]`, this section's own
    /// **open** flag) and a second flag at `[esp+0xcc]`, read to the instruction 2026-09-29: the
    /// row loop, `0x4C64FE`, calls the accessor's own vtable slot 15 (`call [eax+0x3C]` at
    /// `0x4C68F5`) with exactly 8 stack args (`0x515620` itself ends `ret 0x20`); the first-
    /// pushed (`[esp+0xcc]`, the 8th/last arg) is `ebx`, **0** by default (`0x4C672E`) and
    /// overwritten only when this row is the list's **selected-and-focused** row (`0x4C674C`'s
    /// `cmp edi,[this+0x1A8]` gated by the byte at `[this+0x1A4]`) or the row the accessor's own
    /// hover query (its vtable slot 10, called at `0x4C678E`) reports — the same two conditions
    /// this port already computes as `hover_row`/`current` for the row's highlight bar. The flag
    /// is that bar's own presence: `pls1` closed/`min4` open when neither holds, `pls2`
    /// closed/`pls3` open when either does. `[pls1, min4, pls2, pls3]`.
    parts_glyphs: Option<[usize; 4]>,
    /// where this screen is in its transition
    transition: Transition,
    /// drawn over another screen (the bottom bar, 0x4D39D3) — an overlay must not paint its own fill
    overlay: bool,
    /// ISS36-VRAM-LEAK (port-side resource management): the textures this screen made itself (its art, fonts, pictures, movies;
    /// an embedded or background screen has its own), given back when it is dropped (`nfs_renderer::release_later`)
    gpu: nfs_renderer::GpuSet,
}

impl Drop for LayoutScreen {
    fn drop(&mut self) {
        nfs_renderer::release_later(std::mem::take(&mut self.gpu));
    }
}

/// One analogue device as the front end sees it — this port's stand-in for a record of the
/// 0x104-byte table at `[0x69C9EC]`, which 0x51EDEA caches from `0x532E10(i, 6)`.
///
/// `analogue` is `[rec+0] == 4` and the info block's `[+4] & 1`; `axes` is that block's `[+8]`,
/// the **axis bitmask** `0x51F6F0` tests bit by bit; `values` are `[rec+4 + 4n]`, which
/// `0x51F7A0(device, 0x24 + n, &out)` answers. Axis `n` is bit `n`, in the order the sixteen
/// accessors are registered at 0x51E4C0 — `XAxis`, `YAxis`, `ZAxis`, `XRot`, `YRot`, `ZRot`,
/// `SliderA`, `SliderB`, which is `DIJOYSTATE`'s own field order.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct FePad {
    pub analogue: bool,
    pub axes: u8,
    pub values: [i32; 8],
}

/// The bits a `transon` / `transoff` name maps to (`FE_transitionBits` 0x4C88C0 — the name is
/// lower-cased first, and anything unrecognised is 0, "no transition").
pub mod trans {
    pub const SAME: u32 = 1;
    pub const LEFT: u32 = 2;
    pub const RIGHT: u32 = 4;
    pub const TOP: u32 = 8;
    pub const BOTTOM: u32 = 0x10;
    pub const FADE: u32 = 0x20;
}

/// `transon` / `transoff` → bits. CONFIRMED (0x4C88C0).
pub fn transition_bits(name: &str) -> u32 {
    match name.trim().to_lowercase().as_str() {
        "same" => trans::SAME,
        "left" => trans::LEFT,
        "right" => trans::RIGHT,
        "top" => trans::TOP,
        "bottom" => trans::BOTTOM,
        "fade" => trans::FADE,
        _ => 0,
    }
}

/// Progress runs from 0 — the widget in place — to 512, a whole screen away and fully faded
/// ([0x5B6B2C], 0x4C87CD). CONFIRMED.
pub const TRANS_FULL: i32 = 512;
/// The sweep takes half of the timer's ticks-per-second (`[0x5DEB48] / 2`, 0x4E0A36), and that is
/// **128**, not 1000: `TIMER_init` (0x565030) stores its own frequency argument into `[0x5DEB48]`
/// — defaulting to 100 and range-checked to 1…10000 — and `main` calls it as `TIMER_init(0x80)`
/// (`timing.md`, via 0x4A5410). So the fade is **64 ticks of the 128 Hz `TIMER_getTicks`**, which
/// is half a second.
///
/// *This comment used to say "the timer is the 1 kHz `timeSetEvent` set up at 0x564F2D, so half a
/// second". The number below was right and the reasoning was not: 1000/2 ticks at 1 kHz and 128/2
/// ticks at 128 Hz are both 0.5 s, so the error cancelled. Corrected 2026-09-21, because the next
/// person to touch either half would have had the two disagree.* CONFIRMED.
pub const TRANS_MS: u32 = 500;
/// …after three frames of nothing (`this+0x124` starts at 3, 0x4E09A0 / 0x4E09E8). CONFIRMED.
pub const TRANS_DELAY_FRAMES: u32 = 3;

/// Where a screen is in its transition. `In` is the original's state 1 (the progress falls to 0 and
/// the screen settles), `Out` its state 3 (the progress climbs to 512 and the screen is gone),
/// `Idle` its state 2 (0x4E0A3F…0x4E0AB4).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Transition {
    Idle,
    In { frames: u32, ms: u32 },
    Out { frames: u32, ms: u32 },
}

impl Transition {
    /// 0 = in place, 512 = a whole screen away.
    pub fn progress(self) -> i32 {
        let t = |frames: u32, ms: u32| if frames > 0 { 0 } else { (ms as i64 * TRANS_FULL as i64 / TRANS_MS as i64) as i32 };
        match self {
            Transition::Idle => 0,
            Transition::In { frames, ms } => (TRANS_FULL - t(frames, ms)).max(0),
            Transition::Out { frames, ms } => t(frames, ms).min(TRANS_FULL),
        }
    }

    pub fn done(self) -> bool {
        match self {
            Transition::Idle => true,
            Transition::In { .. } => self.progress() == 0,
            Transition::Out { .. } => self.progress() == TRANS_FULL,
        }
    }

    /// One frame of the transition clock: the first [`TRANS_DELAY_FRAMES`] frames only count down,
    /// and the timer starts after them (0x4E09E8…0x4E0A16).
    pub fn advance(self, dt_ms: u32) -> Self {
        let step = |frames: u32, ms: u32| if frames > 0 { (frames - 1, ms) } else { (0, ms + dt_ms) };
        match self {
            Transition::Idle => Transition::Idle,
            Transition::In { frames, ms } => {
                let (frames, ms) = step(frames, ms);
                let next = Transition::In { frames, ms };
                if next.done() { Transition::Idle } else { next }
            }
            Transition::Out { frames, ms } => {
                let (frames, ms) = step(frames, ms);
                Transition::Out { frames, ms }
            }
        }
    }
}

/// The height of one list-box row and the width of its scrollbar, both constants in the original:
/// the accessor base class answers 14 to "how tall is row n" (0x4BC700) and the scrollbar is 16
/// wide (0x4DB030).
pub const LIST_ROW_H: f32 = 14.0;
pub const LIST_SCROLLBAR_W: f32 = 16.0;

/// `"%sshow.fsh"` — the pack `NFS5.ANIMSHOWCASEPICTURE` cycles, four pictures and four labels
/// (0x4BDBC5, §4.127).
pub const SHOWCASE_ANIM: &str = "show.fsh";

/// `CameraPicture.ctr`'s `shp` part — `optart.fsh`, indexed by `data.picturenum` (§4.129).
pub const CAMERA_PICTURES: &str = "optart.fsh";
/// An `NFS5.ListBox` widget and the accessor whose rows fill it.
#[derive(Debug, Clone, PartialEq)]
pub struct ListBoxWidget {
    pub index: usize,
    pub accessor: Option<String>,
}

/// The fade `Parts.AllParts` draws a spare already in the basket with: its text in `0x4D87E0(0x40)`
/// and no bar, even under the pointer (0x515916...0x51594A sets the flag, 0x515ABE -> 0x515B6A).
pub const BASKETED_FADE: u8 = 0x40;

/// One piece of a column-laid-out list row: a string whose x comes from **another widget of the
/// same screen**, found by name, plus the accessor's own offset from it. `Track.Records` draws its
/// four columns that way (0x4FB2A0, anchors `ID_RECORDPLAYERPOS` −10 and +4, `ID_RECORDCARPOS` +4,
/// `ID_RECORDTIMEPOS` +4).
#[derive(Debug, Clone, PartialEq)]
pub struct ListCell {
    /// the `name` of the widget whose x this column sits at
    pub anchor: String,
    /// the offset from the anchor. Its **sign** is the alignment: a negative offset — `-0.0`
    /// included — right-aligns the text there (align 2), any other left-aligns it, so `-0.0` is
    /// "right-aligned at the anchor itself" (the parts basket's `ID_PRICEPOS`, 0x516051)
    pub dx: f32,
    pub text: String,
    /// the level 0x4D87F0 scales the row colour's alpha by — `a · level / 255`, floored (the
    /// `0x80808081` divide by 255 at 0x4D8812…) — 0xFF for the colour as it is (0x4D87F4 returns
    /// it untouched)
    pub fade: u8,
    /// An explicit alignment (0 left, 1 centre, 2 right) where the offset's sign is not what the
    /// row draw passes — `Comms.PlayerList`'s row number is drawn with align 1 at `x − 4`
    /// (0x4BBF7B…0x4BBF91).
    pub align: Option<u8>,
}

/// The height of a parts list's category heading (0x518EA0) and of one of its rows (0x515FD4).
pub const PART_HEADER_H: f32 = 13.0;
pub const PART_ROW_H: f32 = 13.0;

/// A list-box row. The base accessor draws the whole row as one string (0x4BC350); the accessors
/// that override the row draw lay it out in columns instead, and the parts lists put a category
/// heading above the first row of each group.
#[derive(Debug, Clone, PartialEq)]
pub enum ListRow {
    Text(String),
    Columns(Vec<ListCell>),
    /// A parts list's category heading: a black rule above and below and the name centred between
    /// them (`drawPartsHeading` 0x518DE0), 13 px tall. The `bool` is whether the section this
    /// heading opens is expanded — meaningless here (category headings are not collapsible), but
    /// `Parts.AllParts`'s **own** two section headers reuse this variant and do read it, to pick
    /// the `+`/`−` icon (`LayoutScreen::parts_glyphs`'s own doc, ctor 0x515160 / row draw
    /// 0x515620).
    Header(String, bool),
    /// The garage list's own grouping heading — two rules **13 px** apart with the name between
    /// them, drawn by `FEOwnedCarAccessor`'s row painter 0x4F5D54…0x4F5DB3 and costing **14** px
    /// of row height. Its height comes out of slot 26 (0x4F60F0): a row whose era differs from
    /// the one above it is **42** — two headings and the row — one whose class differs is **28**,
    /// and any other row is **14**. `RE/notes/controls.md` §4.144.
    GroupHeading(String),
    /// A colour list's colour row — `FEColourAccessor`'s row draw **0x4B9390** (slot 15 of vtable
    /// 0x5B4E60): over the row's bar, a **20-wide swatch** at `(x + 3, y + 2)`, `h − 4` tall
    /// (`0x4D9280(x + inset, y + 2, 20.0, h − 4, 0x4D87F0(c, alpha))`, the inset the combo's
    /// 3.0 at 0x4C688F), outlined in black at the same alpha (0x4D9200 of 0x4D87E0). No text.
    /// The colour is the accessor's `[this+0x28](row)` — the byte-swapped dword of the car
    /// record's entry, `b0` as alpha — or, past the custom row, a saved custom colour.
    Swatch([u8; 4]),
    /// The row **at** the colour count — `FEStrings` **0x263** (`custom...`) at `(x + 3, y + 2)`,
    /// align 0, in **black** whatever the row's own text colour (0x4B945C…0x4B949F).
    CustomColour(String),
    /// `Comms.PlayerList`'s row (`FEPlayerListAccessor` 0x4BBEB0): columns like [`ListRow::Columns`]
    /// plus the player's car colour as a 15 × 10 swatch with a black outline at `(anchor x + dx,
    /// row y)` — `0x4D9280(x + 4, y, 15, 10, 0x4D87F0(colour, alpha))` then the outline
    /// `0x4D9200` of `0x4D87E0(alpha)` (0x4BC0C8…0x4BC116). The swatch is `(anchor, dx, rgba)`.
    Racer(Vec<ListCell>, Option<(String, f32, [u8; 4])>),
    /// One car of a car accessor's drop-down, drawn whole by the accessor's own row painter —
    /// its headings included, so a heading is extra height on the car's row and never a row of
    /// its own (one accessor index per row, as slot 26 counts them). See [`CarRow`].
    Car(Box<CarRow>),
}

/// Which car painter a [`ListRow::Car`] is: `FEOwnedCarAccessor`'s slot 43 **0x4F5D10** (the
/// garage, with the car's paint swatch) or `FEGenericCarAccessor`'s slot 45 **0x4F3510** (the
/// catalogue). `RE/notes/layouts.md` "The car drop-downs".
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum CarRowKind {
    /// The swatch is `FECar+0x674`, the car's exterior colour, as the accessor dword's RGBA.
    Owned { swatch: [u8; 4] },
    Catalogue,
}

/// A car row's content (`ListRow::Car`).
///
/// Both painters take the drop-down's `(row, font, x, y, w, inset 3.0, text, bar)` (0x4C687D…
/// 0x4C68F5) and lay out, from the top:
///
/// * `banner` — `FEMergedCarListAccessor`'s own band over its first garage row (`FEStrings` 570
///   `OWNED`, 0x4F4AFD…0x4F4BB2) and over its first catalogue row (571 `FACTORY STOCK`,
///   0x4F4C0C…0x4F4CC1), 13 px (slot 26 0x4F4D40 adds 13 to exactly those two rows);
/// * `headings` — the era (on an era change or at row 0) and the class (on a class change too),
///   each two black rules 13 apart, the name centred in black in `Univers7b` and the 0x521400
///   bevel `(x, y + 1, w, 12, fade, 2)`; the painter steps 13 per heading, while the row height
///   costs `heading_h` each — 14 for the garage (0x4F60F0: 42 / 28 / 14), 13 for the catalogue
///   (0x4F39E0: 40 / 27 / 14);
/// * the car's line: the bar `(x, y, w, 14, bar)`, the owned car's 10 × 10 swatch at
///   `(x + inset, y + 2)` outlined black, the first three characters of the display name (the
///   model year, `'59`) in white at `year_x`, a black one-pixel column rule at `sep_x`, and the
///   rest of the name (`display_name + 4`) in the row's text colour at `inset + sep_x`.
#[derive(Debug, Clone, PartialEq)]
pub struct CarRow {
    pub kind: CarRowKind,
    pub banner: Option<String>,
    pub headings: Vec<String>,
    pub year: String,
    pub name: String,
    /// the column rule runs 16 px (into the next row) instead of 14: the garage painter on every
    /// row but its list's last (0x4F6049…0x4F6070)
    pub rule_joins: bool,
    /// the column rule runs 100 px down past the last row: both painters on their list's last
    /// row when their ninth argument is set — 1 from their own slot 15 (0x4F5CD4, 0x4F34D4) and
    /// from the merged list's catalogue half (0x4F4CDB), 0 for its garage half (0x4F4BCD)
    pub rule_tail: bool,
}

impl CarRow {
    /// The band over the heading block (0x4F4B19: `y + 13`).
    pub const BANNER_H: f32 = 13.0;
    /// The painter's step per heading, `[0x5B7734]` = 13.0.
    pub const HEADING_STEP: f32 = 13.0;

    /// What one heading costs in row height: 14 in the garage (0x4F60F0), 13 in the catalogue (0x4F39E0).
    pub fn heading_h(&self) -> f32 {
        match self.kind {
            CarRowKind::Owned { .. } => LIST_ROW_H,
            CarRowKind::Catalogue => Self::HEADING_STEP,
        }
    }

    /// The year's x and the column rule's x, from the row's left edge with the 3.0 inset:
    /// the garage's year at `inset + 12` (`[0x5B240C]`) and rule at 34 (`[0x5B7918]`, 0x4F5FED),
    /// the catalogue's year at `inset` and rule at 22 (`[0x5B265C]`, 0x4F379E).
    pub fn columns(&self, inset: f32) -> (f32, f32) {
        match self.kind {
            CarRowKind::Owned { .. } => (inset + 12.0, 34.0),
            CarRowKind::Catalogue => (inset, 22.0),
        }
    }

    /// The y of the car's own 14 px line within the row: under the banner and the headings.
    pub fn line_y(&self) -> f32 {
        self.banner.as_ref().map_or(0.0, |_| Self::BANNER_H) + self.headings.len() as f32 * Self::HEADING_STEP
    }

    /// Slot 26: 14, plus each heading's cost, plus the merged list's band.
    pub fn height(&self) -> f32 {
        LIST_ROW_H + self.headings.len() as f32 * self.heading_h() + self.banner.as_ref().map_or(0.0, |_| Self::BANNER_H)
    }
}

impl ListRow {
    /// How tall this row is. The base accessor answers 14 for every row (0x4BC700); a parts list's
    /// rows are 13 and its headings another 13 (0x516080).
    pub fn height(&self) -> f32 {
        match self {
            ListRow::Text(_) => LIST_ROW_H,
            ListRow::Columns(_) | ListRow::Racer(..) => LIST_ROW_H,
            ListRow::Header(..) => PART_HEADER_H,
            ListRow::GroupHeading(_) => LIST_ROW_H,
            // `FEColourAccessor` keeps the base slot 26, 0x4BC700
            ListRow::Swatch(_) | ListRow::CustomColour(_) => LIST_ROW_H,
            ListRow::Car(c) => c.height(),
        }
    }
}

impl From<String> for ListRow {
    fn from(s: String) -> Self {
        ListRow::Text(s)
    }
}

/// An `NFS5.3DCAR` widget: which car it shows and where it puts it. `positiontype` 0 means the
/// widget has no car of its own and the screen's 3D room owns it (0x4BFEEC); 1, 2 and 3 place a car
/// of their own at a fixed spot in front of the camera (`RE/notes/frontend-3d.md` §4).
#[derive(Debug, Clone, PartialEq)]
pub struct Car3dWidget {
    pub index: usize,
    pub accessor: Option<String>,
    pub othersource: Option<String>,
    pub position_type: i64,
    /// the widget's `damage` key: draw the car with its damage state
    pub damage: bool,
    /// the widget's transition alpha, 0…255 — `FeWidget::transitionAlpha` 0x4C8840, which the
    /// widget's slot 25 0x4C0A90 lights its own car by
    pub alpha: i32,
}

impl Car3dWidget {
    /// Where `positiontype` puts the car, camera-relative (0x4BFF1F…0x4BFF75: 0x4D1700's x is the last
    /// argument pushed — type 1 pushes 0xC019999A, types 2 and 3 0x4019999A). `positiontype` 0
    /// has none of its own.
    pub fn position(&self) -> Option<[f32; 3]> {
        match self.position_type {
            1 => Some([-2.4, 0.2, 8.1]),
            2 => Some([2.4, 0.2, 8.1]),
            3 => Some([2.4, -1.2, 6.2]),
            _ => None,
        }
    }
}

/// An `NFS5.CarLogo` widget and the car source it names. The original resolves the car in this
/// order (0x4C14E0, CONFIRMED): `othersource` `FactoryDriver` → the `FactoryDriver.Car` accessor,
/// `EndOfEra` → `PrizeCars.Car`, `FactoryDriverPrize` → the factory-drive prize car (0x4F4360),
/// then the widget's own `accessor`, then `CarCompare1` → the compare screen's left car (0x50E6B0).
/// `othersource=Chron` is handled before all of that (0x4C1660) and takes its pack and entry from
/// the chronicle record instead of from `nfs5.car`.
#[derive(Debug, Clone, PartialEq)]
pub struct CarLogoWidget {
    pub index: usize,
    pub accessor: Option<String>,
    pub othersource: Option<String>,
}

/// The front end's default font, loaded at FE start-up (0x4C72B1).
pub const DEFAULT_FONT: &str = "univers8b.ffn";

/// The font `FeComboBox` keeps at `[this+0x184]` and hands both its strings when
/// `data.usesmallfont` is set (0x4C4E8E, 0x4C555E) — the same file as [`DEFAULT_FONT`], named
/// separately because the two are the same only by coincidence.
pub const SMALL_FONT: &str = "univers8b.ffn";
/// `NFS5.ColorBox`'s picker keeps two fonts of its own — `[this+0x294]` and `[this+0x298]`
pub const PICKER_BUTTON_FONT: &str = "universc11b.ffn";
/// The dialogs' two fonts, loaded once for all of them at 0x5121EB / 0x512227 into `[0x69A060]`
/// (the text) and `[0x69A064]` (the buttons) — §4.147.
pub const DIALOG_TEXT_FONT: &str = "univers10b.ffn";
pub const DIALOG_BUTTON_FONT: &str = "universc11m.ffn";
pub const PICKER_TITLE_FONT: &str = "univers7b.ffn";

/// The screen block's `screen=` id → the layout drawn underneath it (`FE_loadBackground` 0x4E1470,
/// CONFIRMED). The original has a second, reduced table — `ID_FULLOVAL` → `screenfulloval` and
/// everything else → `screenveryempty` — behind a memory/option gate (`[0x5D9D38]`, set at 0x4E3584
/// only when the device's texture memory `[0x619790]` is above 4 000 000 **and** the `FELOWENDCARD`
/// option `[0x657E5C]` is **clear**), and swaps `screenoptionoval` for `screenoptionovallite` on a
/// screen with `canplaygame=1` when `FENOUSELESSART` `[0x657E60]` is set or the machine has under
/// 0x2100000 bytes (33 MiB) of **total physical** memory (0x4E35D0 → 0x53C3D0, `GlobalMemoryStatus`'s
/// `dwTotalPhys`). A port with memory to spare always takes the full table below.
pub fn background_layout(screen_id: &str) -> Option<&'static str> {
    Some(match screen_id {
        "ID_SCREEN" => "screenempty",
        "ID_DARKOVAL" => "screendarkoval",
        "ID_FULLOVAL" => "screenfulloval",
        "ID_MOVIEOVAL" => "screenmovieoval",
        "ID_OPTIONOVAL" => "screenoptionoval",
        _ => return None,
    })
}

/// An `0xAARRGGBB` string from a `.ctr` template as `[r, g, b, a]`.
fn parse_color(v: &str) -> Option<[u8; 4]> {
    let v = v.trim();
    let n = u64::from_str_radix(v.strip_prefix("0x").or_else(|| v.strip_prefix("0X"))?, 16).ok()?;
    Some([((n >> 16) & 0xFF) as u8, ((n >> 8) & 0xFF) as u8, (n & 0xFF) as u8, ((n >> 24) & 0xFF) as u8])
}

/// A front-end colour, as the shader wants it: the byte over 255.
///
/// The original writes these bytes into an 8-bit frame buffer with no colour management at all:
/// a `NFS5.GOTOBUTTON`'s `0xFFBC0000` is red **188** on the player's screen. The renderer is a
/// byte pipeline now (no sRGB surface or textures, `RE/RENDERING.md` "Colour space"), so the byte
/// goes through as it is. (Until 2026-09-24 this undid the sRGB encoding of the surface, which
/// fixed flat colours but left blends and gradients in linear light.)
fn tint(c: [u8; 4]) -> [f32; 4] {
    [c[0] as f32 / 255.0, c[1] as f32 / 255.0, c[2] as f32 / 255.0, c[3] as f32 / 255.0]
}

/// An `0xAARRGGBB` colour word as [`tint`] takes it.
use crate::colour::argb_rgba as argb;

/// `NFS5.MOVIECIRCLE`'s flash frames and its two run fonts (0x4CDE99, 0x4CDED3).
const MOVIE_FLASHES: &str = "circles.fsh";
const RUN_FONTS: [&str; 2] = ["univers7b.ffn", "univers11b.ffn"];
/// The credits roll's body `[+0x21C]` and heading `[+0x220]` fonts.
const ROLL_FONTS: [&str; 2] = ["univers11b.ffn", "univers8b.ffn"];

/// The tag the chronicle's picture tiles carry, which the control's own name repeats at 0x5DBBFE.
const CHRONICLE_PICTURE_TAG: &str = "1111";
/// The shape-cache entry a chronicle picture's composed mosaic lives under. Entry 0 of the same
/// pack is the thumbnail's `bi` icon (`set_pack_picture` keeps it under `(file, 0)`): sharing the
/// key made a picture opened after its own thumbnail draw the 64×36 icon instead of the mosaic
/// (found when the thumbnails could first select a file, 0x5089C0).
const CHRONICLE_MOSAIC_ENTRY: usize = usize::MAX;

/// The two fonts `NFS5.BADGE` loads for itself (0x4CF25C, 0x4CF2A0).
const BADGE_NAME_FONT: &str = "univers14b.ffn";
const BADGE_RANK_FONT: &str = "univers10b.ffn";
/// The drop shadow `NFS5.BADGE` lays over the licence card (0x4CF208).
const LICENSE_SHADOW: &str = "LicenseShadow.fsh";

/// The front end draws its own pointer, out of `FEData/Art/Pointer.fsh` — `controls.md` §4.152.
const POINTER: &str = "Pointer.fsh";

/// The ten shapes, as `{firstFrame, lastFrame}` over `Pointer.fsh`'s 34 entries. This is the table
/// at **0x5D9C8C**, read out pair by pair; every pair lands exactly on a tag boundary in the file
/// (`00`…`05`, `watc`, `mags`, `magP`, `pick`, `Lift`×6, `Pan.`×6, `Poin`×6, `grab`×6).
pub const CURSOR_SHAPES: [(usize, usize); 10] =
    [(0, 0), (1, 5), (9, 9), (10, 15), (16, 21), (28, 33), (22, 27), (7, 7), (8, 8), (6, 6)];

/// How the original steps a shape's frames — **0x4E1C90, read 2026-09-21**, which retires the
/// `CURSOR_FRAME_MS` approximation that used to stand here. The clock is `TIMER_getTicks()`
/// (0x53C2E0 → `[0x6B7C7C]`, **128 Hz**; `RE/notes/timing.md`), and there are two rules:
///
/// * **shape 1**, the hovered arrow (0x4E1CFA): `frame = last − ((t − t_shape) / 16 mod
///   (last − first))`. Sixteen ticks is **125 ms**; the count runs **backwards** from `last`; and
///   the span is `last − first`, not `last − first + 1`, so **`first` is never drawn** — shape 1
///   shows 5, 4, 3, 2, 5, 4, … and never 1. That also makes the `jl` at 0x4E1D31, which would
///   clamp to `first`, unreachable.
/// * **every other shape** (0x4E1D3E), gated on 0x5299C0 = `[0x69CAE8]`, which 0x5297E3 sets from
///   whether a mouse button changed to down: while it is **down** the frame ramps *up* from
///   `first` and clamps at `last`; while it is **up** it ramps *down* from `last` and clamps at
///   `first`. Four ticks is **31.25 ms**. Each arm restamps the *other* one's timer with `now`
///   (0x4E1D68, 0x4E1DB3), so the ramp always measures from the moment the button last changed —
///   which is why `grab` closes as it is pressed and opens as it is let go.
///
/// Both divisors are exact in milliseconds: `16 ticks = ms / 125` and `4 ticks = ms × 32 / 1000`,
/// since flooring the tick count before dividing by an integer is the same as dividing the real
/// tick count.
const CURSOR_SLOW_MS: u32 = 125;

/// Whether one row of a combo scrollbar's sliver falls inside 0x4D94A0's clip box — the trough's
/// **interior**, between the two arrows (0x4DB633…0x4DB653; see `combo_scrollbar`). The arrows are
/// `COMBO_ARROW_H` tall at either end of the bar, so the box is `y + h_arrow … y + h − h_arrow`,
/// and a sliver beside a knob at either extreme is clipped away rather than drawn over an arrow.
pub fn combo_sliver_visible(sy: f32, y: f32, h: f32) -> bool {
    sy >= y + COMBO_ARROW_H && sy < y + h - COMBO_ARROW_H
}

/// The height of each of a combo scrollbar's two arrows, from `weeicons.fsh` (§4.90).
pub const COMBO_ARROW_H: f32 = 13.0;

/// The offset applied to **both** of the pointer's coordinates before the cursor is blitted —
/// 0x4E1DF1…0x4E1E42. Only the requested shape **2** is moved, by `[0x5B2460]` = 6.0; there is no
/// per-shape table in the original, and the `jne` arm passes the coordinates through untouched.
pub fn cursor_hot_spot(shape: usize) -> f32 {
    if shape == 2 { -6.0 } else { 0.0 }
}

/// The frame of a cursor shape, 0x4E1C90's two rules — see [`CURSOR_SLOW_MS`] for where each
/// number comes from. `since_shape` and `since_btn` are milliseconds since the shape and the
/// button state last changed, which is what the original's two mutually-restamped timers measure.
pub fn cursor_frame(shape: usize, (first, last): (usize, usize), since_shape: u32, since_btn: u32, btn: bool) -> usize {
    if shape == 1 {
        // 0x4E1CFA: backwards from `last`, modulo `last − first`, so `first` never shows
        let span = last - first;
        if span == 0 { first } else { last - (since_shape / CURSOR_SLOW_MS) as usize % span }
    } else {
        // 0x4E1D3E: up while the button is down, down while it is up, clamped at both ends
        let d = (since_btn as u64 * 32 / 1000) as usize;
        if btn { (first + d).min(last) } else { last.saturating_sub(d).max(first) }
    }
}

/// Classes whose content comes from the executable and which the port does not draw. `NFS5.3DCAR`
/// is not one of them any more: the car it shows belongs to the screen's 3D room
/// (`RE/notes/frontend-3d.md`), which the port renders behind the screen.
fn code_placed(_class: &str) -> bool {
    false
}

/// The source a widget names, for the blank-widget report.
fn source_of(e: &nfs_formats::lay::Element) -> String {
    for k in ["accessor", "othersource", "listaccessor"] {
        if let Some(v) = e.get(k).filter(|v| !v.is_empty()) {
            return format!("{k}={v}");
        }
    }
    e.string_id().map(|id| format!("stringID={id}")).unwrap_or_else(|| "(none)".to_string())
}

/// The `weeicons.fsh` entries a screen looks up by tag ([`LayoutScreen::wanted_icons`]).
struct TaggedIcons {
    glint: Option<usize>,
    combo_arrows: Option<[usize; 6]>,
    colb: Option<usize>,
    parts_glyphs: Option<[usize; 4]>,
    arcs: Option<[usize; 8]>,
}

impl LayoutScreen {
    /// Step widget `i`'s glint to tick `now`. A preloaded clock (`NFS_FE_CLOCK`) has no frames
    /// behind it, so the first step first runs the ticks it skipped, one a tick, the screen at
    /// rest — the diagnostic's stand-in; in a game the first draw is at tick 0…2.
    fn step_glint<T>(&self, i: usize, now: i64, make: impl FnOnce() -> glints::Glint, mut step: impl FnMut(&mut glints::Glint, i64, bool) -> T) -> T {
        let mut all = self.glints.borrow_mut();
        let (g, seen) = all.entry(i).or_insert_with(|| (make(), false));
        if !*seen {
            *seen = true;
            for t in 1..self.preload_ticks.min(now) {
                step(g, t, true);
            }
        }
        step(g, now, false)
    }

    /// The 1×1 white texture this screen uploaded, for callers that want to draw a plain quad.
    pub fn white_texture(&self) -> TextureId {
        self.white
    }

    pub fn has_movies(&self) -> bool {
        !self.movies.is_empty() || self.background.as_ref().is_some_and(|b| b.has_movies())
    }

    /// `TIMER_getTicks()` (0x53C2E0) — the 128 Hz count — from the screen's clock.
    pub fn ticks(&self) -> u32 {
        (self.clock_ms as u64 * 128 / 1000) as u32
    }

    /// Where the 3D room's turntable stands, in turns, for [`Self::car_zone`].
    pub fn set_car_spin(&mut self, turns: f32) {
        self.car_spin = turns;
    }
}

/// The body of [`LayoutScreen::car_zone`], free of the screen so it can be tested on its own.
pub fn car_zone_of(spin: f32, roof: bool, x: f32, y: f32, bx: f32, by: f32, w: f32, h: f32) -> Option<u32> {
    {
        if x < bx || y < by || x >= bx + w || y >= by + h {
            return None;
        }
        // 0x4C0D5D: the top **5/16** of the box is zone 0 whatever the angle — reached only when
        // the car's roof animation has a length, `0x438190(model, 1)` non-zero
        if roof && y <= by + 5.0 * h / 16.0 {
            return Some(0);
        }
        let t = spin.rem_euclid(1.0);
        let third = w / 3.0;
        let left = x < bx + third;
        let right = x > bx + w - third;
        // 0x4C0DD2…0x4C0E89, in the order the compares run
        Some(match t {
            t if t <= 0.1 || t > 0.9 => 4,
            t if t <= 0.4 =>
            // 0x4C0E57: left third 4, middle 2, right 3
            {
                if left {
                    4
                } else if right {
                    3
                } else {
                    2
                }
            }
            t if t <= 0.6 => 3,
            // 0x4C0E0F: left third 3, middle 1, right 4
            _ => {
                if left {
                    3
                } else if right {
                    4
                } else {
                    1
                }
            }
        })
    }
}

impl LayoutScreen {
    /// True once any movie on this screen has played through (0x4E2960).
    pub fn movie_finished(&self) -> bool {
        self.movies.values().any(|m| m.finished)
    }

    pub fn advance_movies(&mut self, r: &mut Renderer, dt_ms: u32, audio_out: Option<&nfs_audio::AudioOutput>, music_level: u8) {
        // ISS36-VRAM-LEAK: what it makes is the screen's own (given back when the screen is dropped)
        self.own(r, |s, r| s.advance_movies_owned(r, dt_ms, audio_out, music_level))
    }
}

/// `FEChronicleMainBoxControl`'s grid, from its slot 8 — **0x508020**:
///
/// ```text
/// 0x50802D  p = the widget's position (0x525310)
/// 0x508042  [this+0x154] = (ev.x - p.x) / 91          ; 0xB40B40B5, add, sar 6
/// 0x508055  [this+0x150] = (ev.y - p.y - 0x26) / 61   ; 0x4325C53F, sar 4
/// 0x50807A  [this+0x14C] = 0 <= col < 5 && 0 <= row < 3
/// ```
///
/// The two magic constants are emulated rather than guessed: 91 and 61 are the only divisors that
/// reproduce them over the whole range. Slot 7 (0x508010) clears the flag when the pointer leaves,
/// and slot 9 (0x5080C0) is the click — **row 0 goes to `chroniclepicture` and row 1 to
/// `chroniclemedia`**, each through `0x5074A0(row, [this+0x160 + 4*col], [this+0x174 + 4*col])`.
/// So the row is the kind and the column the year-and-variant. `RE/notes/controls.md` §4.120.
pub fn chronicle_cell(px: f32, py: f32, x: f32, y: f32) -> Option<(usize, usize)> {
    let (dx, dy) = (px - x, py - y - 0x26 as f32);
    if dx < 0.0 || dy < 0.0 {
        return None;
    }
    let (col, row) = ((dx as i32 / 91) as usize, (dy as i32 / 61) as usize);
    (col < 5 && row < 3).then_some((col, row))
}

/// The chronicle slider's geometry, the numbers `FEHorizontalSlider`'s helper works with
/// (0x4D0B90, 0x4D0CC0, 0x4D0F20): the track (`size=342,21`, the `track` RECT part) and the knob
/// (`weeicons.fsh` 38, its own size), both at the widget's position — the knob's base offset is the
/// template's `knob.pos.value` 0,0 (`[helper+0x114]`, 0x4D08BA).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct ChronicleSliderGeom {
    /// the widget's index in the layout
    pub index: usize,
    pub x: f32,
    pub y: f32,
    pub w: f32,
    pub h: f32,
    pub knob_w: f32,
    pub knob_h: f32,
}

impl ChronicleSliderGeom {
    /// The knob's left edge for accessor index `idx` of `count` — 0x4D0C0C…0x4D0C68:
    /// `idx * (track - knob) / (count - 1)`, integer, `0` for a single entry.
    pub fn knob_left(&self, idx: i32, count: i32) -> f32 {
        let dx = if count > 1 { idx * (self.w - self.knob_w).max(0.0) as i32 / (count - 1) } else { 0 };
        self.x + dx as f32
    }

    /// Whether `(px, py)` is on the knob part's rectangle (0x4E2970: left/top inclusive,
    /// right/bottom exclusive).
    pub fn on_knob(&self, px: f32, py: f32, idx: i32, count: i32) -> bool {
        let kx = self.knob_left(idx, count);
        px >= kx && px < kx + self.knob_w && py >= self.y && py < self.y + self.knob_h
    }

    /// Whether `(px, py)` is on the `track` part's rectangle.
    pub fn on_track(&self, px: f32, py: f32) -> bool {
        px >= self.x && px < self.x + self.w && py >= self.y && py < self.y + self.h
    }

    /// The accessor index a drag has reached — 0x4D0F20: `(mx - anchor) * (count - 1) / (track -
    /// knob) + start`, `idiv` truncating, before the accessor's setter (0x4BC240) clamps it.
    pub fn dragged_index(&self, mx: f32, anchor: i32, start: i32, count: i32) -> i32 {
        let span = (self.w - self.knob_w) as i32;
        if span == 0 {
            return start;
        }
        (mx as i32 - anchor) * (count - 1) / span + start
    }
}

#[cfg(test)]
mod chronicle_slider_tests {
    use super::ChronicleSliderGeom;

    fn geom() -> ChronicleSliderGeom {
        // chronicle.lay: pos 150,350 size 342,21; the knob is `weeicons.fsh` 38, 45 wide, 11 high
        ChronicleSliderGeom { index: 0, x: 150.0, y: 350.0, w: 342.0, h: 21.0, knob_w: 45.0, knob_h: 11.0 }
    }

    #[test]
    fn the_knob_sits_at_index_times_travel_over_count() {
        let g = geom();
        // 0x4D0C0C…0x4D0C68: idx * (342 - 45) / (count - 1), integer
        assert_eq!(g.knob_left(0, 49), 150.0);
        assert_eq!(g.knob_left(48, 49), 150.0 + 297.0);
        assert_eq!(g.knob_left(12, 49), 150.0 + (12 * 297 / 48) as f32);
        assert_eq!(g.knob_left(5, 1), 150.0);
    }

    #[test]
    fn a_drag_is_the_inverse_and_truncates_toward_zero() {
        let g = geom();
        // 0x4D0F20: (x - anchor) * (count - 1) / (track - knob) + start
        assert_eq!(g.dragged_index(232.0, 172, 0, 49), 60 * 48 / 297);
        assert_eq!(g.dragged_index(172.0, 232, 9, 49), (-60 * 48 / 297) + 9);
        assert_eq!(g.dragged_index(200.0, 200, 7, 49), 7);
    }

    #[test]
    fn regions_are_the_knob_and_the_track() {
        let g = geom();
        assert!(g.on_knob(150.0, 350.0, 0, 49));
        assert!(!g.on_knob(195.0, 350.0, 0, 49), "right edge exclusive");
        assert!(!g.on_knob(160.0, 361.0, 0, 49), "below the knob's 11 rows");
        assert!(g.on_track(160.0, 361.0));
        assert!(!g.on_track(160.0, 371.0));
    }
}

impl LayoutScreen {
    /// This screen's `NFS5.CHRONICLESLIDER`, if it has one.
    pub fn chronicle_slider(&self) -> Option<ChronicleSliderGeom> {
        let index = self.layout.elements.iter().position(|e| e.class == "NFS5.CHRONICLESLIDER")?;
        let e = &self.layout.elements[index];
        let (x, y) = self.position_of(e);
        let (w, h) = e.pair("size")?;
        let (knob_w, knob_h) = self
            .shape_parts_at(e, "normal", None)
            .into_iter()
            .find_map(|(_, _, file, i, _)| self.shapes.get(&(file, i)).map(|&(_, dw, dh)| (dw, dh)))?;
        Some(ChronicleSliderGeom { index, x, y, w, h, knob_w, knob_h })
    }

    /// The geometry of one `NFS5.CarSettingSlider` (element `index`): the scrollbar helper its
    /// wrapper forwards slots 5 / 7 / 8 / 9 to (0x4D06C0 / 0x4D0710 / 0x4D0730 / 0x4D06E0 → the
    /// helper's slots 0x14 / 0x1C / 0x20 / 0x24) is the chronicle slider's, so the track is the
    /// `width` x `height` the `.lay` gives and the knob is the template's knob art.
    pub fn car_setting_slider_geom(&self, index: usize) -> Option<ChronicleSliderGeom> {
        let e = self.layout.elements.get(index).filter(|e| e.class == "NFS5.CarSettingSlider")?;
        let (x, y) = self.position_of(e);
        let (w, h) = (e.int("width")? as f32, e.int("height")? as f32);
        let (knob_w, knob_h) = self
            .shape_parts_at(e, "normal", None)
            .into_iter()
            .find_map(|(_, _, file, i, _)| self.shapes.get(&(file, i)).map(|&(_, dw, dh)| (dw, dh)))?;
        Some(ChronicleSliderGeom { index, x, y, w, h, knob_w, knob_h })
    }

    /// Which timeline cell the pointer is on, against this screen's own
    /// `NFS5.ChronicleMainBoxControl` (§4.120).
    pub fn chronicle_cell_at(&self, px: f32, py: f32) -> Option<(usize, usize)> {
        let i = self.layout.elements.iter().position(|e| e.class == "NFS5.ChronicleMainBoxControl")?;
        let (x, y) = self.position_of(&self.layout.elements[i]);
        chronicle_cell(px, py, x, y)
    }
}

/// Whether a widget still reaches the screen after the screen hid it (`[+0x10C] & 0x20`). Only
/// the 3D car does: its car is not painted by the widget's slot 15 but queued every frame by slot
/// 25 (0x4C0A90), which the screen's per-frame pass (0x4E0CA0) calls on every widget with no
/// hidden test, and 0x4C0A90 never reads the bit either. So `usedcars.lay`'s `ID_Used3DCar`, which
/// the screen hides when it opens (0x4F71E2…0x4F726D), still shows the selected used car.
fn draws_when_hidden(class: WidgetClass) -> bool {
    matches!(class, WidgetClass::Car3d)
}

#[cfg(test)]
mod tests;
