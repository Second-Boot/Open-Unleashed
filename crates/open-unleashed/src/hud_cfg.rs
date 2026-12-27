//! The race HUD's option files — the profile's `<Name>1.hud` (cfg1) and `<Name>2.hud` (cfg2).
//!
//! `HUD_init` 0x41E170 → 0x41F7A0 reads `<SaveData\><Name>1.hud` and `<Name>2.hud` (the profile
//! name `[0x691DC8]`, 0x501270), each falling back to `XXhud1XX.hud` / `XXhud2XX.hud` (a copy of the
//! shipped `FEData/Data/nfs5-1.hud` / `nfs5-2.hud`, byte for byte on the server's install) — two
//! record tables of equal count: cfg1 records are `0x1E0` bytes and start with the layout's name
//! (`"Config 1"` … `"Config 4"`, the table 0x5CCB38), cfg2 records `0x68` bytes: `+0x28` / `+0x2C` the
//! record's resolution and `+0x30 …` the fourteen **Display options** (SPEEDOMETER, SPEEDUNITS,
//! HUDTACHOMETER, DAMAGEDISPLAY, MAP, MAPSCALE, OPPONENTLIST, SPLITTIMES, DISPLAYCOLORS,
//! DRIVERSNAPSHOT, TRANSLUCENCY, REARVIEWMIRRROR, RECORDTIME, GEAR). The record in use is the first
//! one whose cfg1 name is the chosen `Display.ScreenLayout`'s and whose resolution is the race's
//! (0x41F7A0, `[0x60C95C]`); none: 0x41EBF0 appends a copy of the layout's own 640×480 record
//! (`[0x60C958]` = the layout index) with the resolution written into `+0x28` / `+0x2C` (cfg1: the
//! name written again) and rewrites both files. The Display screen fills its fourteen widgets from
//! that record on entry (0x4CB6A0 → 0x421030 … 0x4211B0) and writes them back through 0x4CB860
//! (setters 0x420E10 … 0x421010) and 0x41EA50 (both files, `[0x60C964]` / `[0x60C968]`) when the
//! HUD widget is told its screen is no longer in use (`NOTINUSE`, slot 22 0x4CB820, gated by the flag
//! `[this+0x218]` the `INUSE` slot 21 0x4CB650 sets) and **when the layout combo changes** (0x4CB9A0: the old
//! layout's options are stored, HUD_init runs for the new one and the widgets are refilled from its
//! record). Between those moments the options live in the widgets' accessors only ([`HudCfg::staged`]).
//!
//! This module is the tables and their rules; `app/fe_choices.rs` decides when to read and write them.

use std::path::{Path, PathBuf};

/// cfg1 record size (0x41F7A0's `/ 0x1E0`).
pub const CFG1_REC: usize = 0x1E0;
/// cfg2 record size (0x41EA50's `* 0x68`).
pub const CFG2_REC: usize = 0x68;
/// Offset of the fourteen option words in a cfg2 record (`+0x30`).
pub const OPT_OFF: usize = 0x30;
/// Number of Display options in a record.
pub const OPT_COUNT: usize = 14;
/// The fourteen Display options' slots (`cfg2 +0x30 + 4·slot`), in the record's order (the module doc).
/// SPEEDOMETER (`+0x30`).
pub const SPEEDOMETER: usize = 0;
/// HUDTACHOMETER (`+0x38`).
pub const HUDTACHOMETER: usize = 2;
/// DAMAGEDISPLAY (`+0x3C`).
pub const DAMAGEDISPLAY: usize = 3;
/// MAP (`+0x40`).
pub const MAP: usize = 4;
/// MAPSCALE (`+0x44`).
pub const MAPSCALE: usize = 5;
/// OPPONENTLIST (`+0x48`).
pub const OPPONENTLIST: usize = 6;
/// SPLITTIMES (`+0x4C`).
pub const SPLITTIMES: usize = 7;
/// DRIVERSNAPSHOT (`+0x54`).
pub const DRIVERSNAPSHOT: usize = 9;
/// TRANSLUCENCY's slot among the fourteen (`cfg2 +0x58`).
pub const TRANSLUCENCY: usize = 10;
/// REARVIEWMIRRROR (`+0x5C`).
pub const REARVIEWMIRROR: usize = 11;
/// GEAR (`+0x64`).
pub const GEAR: usize = 13;
/// The record's resolution in a cfg2 record: the width at `+0x28`, the height at `+0x2C` (0x41F7A0's match, 0x41EBF0's copy).
pub const RES_W_OFF: usize = 0x28;
pub const RES_H_OFF: usize = 0x2C;
/// The byte of a cfg1 record 0x420F30 writes: the top byte of the dword at `+0x14`.
pub const CFG1_ALPHA: usize = 0x17;
/// The value of that byte for the trays' box (TRANSLUCENCY 0): `[0x5CCB34]` = 0x80 (0x420F5F…0x420F99), else 0.
pub const BOX_ALPHA: u8 = 0x80;

/// A layout's name in cfg1 (0x5CCB38: "Config 1" … "Config 4").
pub fn layout_name(layout: usize) -> String {
    format!("Config {}", layout.min(3) + 1)
}

/// The cfg2 options the Display screen's thirteen accessors carry, in the order of the widgets
/// `[this+0x144 … 0x174]` (0x4CB3E0) and of the setters 0x4CB860 calls (0x420E10 … 0x421010): every
/// option but DRIVERSNAPSHOT (index 9), which no accessor holds and 0x4CB860 never writes.
pub const ACCESSOR_OPTS: [usize; 13] = [0, 1, 2, 3, 4, 5, 6, 7, 8, 10, 11, 12, 13];

/// Where an element's stored position lives: an offset in the cfg1 (`0x1E0`) or the cfg2 (`0x68`) record.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PosField {
    Cfg1(usize),
    Cfg2(usize),
}

/// The thirteen elements' position fields in [`HudCfg::stored_positions`] order: gear, speed, time,
/// tach_digital, tach, speedometer, position, track_map, leader, rearview, multi_time, text_damage,
/// graphic_damage. The fields 0x41FED0 writes from the in-race pixel globals (`[0x60C828]…[0x60C88C]`,
/// the per-element setters 0x420660…0x4207E0 their slot 12 calls).
pub const POSITION_FIELDS: [PosField; 13] = [
    PosField::Cfg1(0x188),
    PosField::Cfg1(0x190),
    PosField::Cfg1(0x198),
    PosField::Cfg2(0x20),
    PosField::Cfg1(0x1B8),
    PosField::Cfg1(0x1C0),
    PosField::Cfg1(0x1A8),
    PosField::Cfg1(0x1C8),
    PosField::Cfg1(0x1D0),
    PosField::Cfg1(0x1D8),
    PosField::Cfg2(0x0C),
    PosField::Cfg1(0x1A0),
    PosField::Cfg1(0x1B0),
];

/// The elements' places in the [`POSITION_FIELDS`] order that the code names.
pub mod tray {
    pub const GEAR: usize = 0;
    pub const SPEED: usize = 1;
    pub const TACH_DIGITAL: usize = 3;
    pub const TACH: usize = 4;
    pub const SPEEDOMETER: usize = 5;
    pub const POSITION: usize = 6;
    pub const TRACK_MAP: usize = 7;
    pub const LEADER: usize = 8;
}

/// **0x41FED0's gates** (the store 0x41EA50 runs first, read 2026-12-05): element `k`
/// ([`POSITION_FIELDS`] order) has its pixel position written back into the record only when the
/// record's own options show it — GEAR == 1 (`+0x64`, 0x41FEF6 and again 0x4202E4), SPEEDOMETER == 1
/// (`+0x30`, 0x41FF56: the digital speed), HTime always (0x41FFAB: only the "HUD live" byte the whole
/// function is gated on), DAMAGEDISPLAY 2 or 3 (`+0x3C`, 0x420015) for `HTextDamage` and == 1
/// (0x4200F3) for `HGraphicDamage`, OPPONENTLIST != 0 (`+0x48`, 0x420087), HUDTACHOMETER == 2 (`+0x38`,
/// 0x420153) for `HTach` and == 1 (0x420401) for `HTachDigital`, SPEEDOMETER == 2 (0x4201B3) for
/// `HSpeedometer`, MAP != 0 (`+0x40`, 0x420216), DRIVERSNAPSHOT != 0 (`+0x54`, 0x420278), REARVIEW != 0
/// (`+0x5C`, 0x420344), SPLITTIMES != 0 (`+0x4C`, 0x4203A6) for `HMultiTime`.
pub fn position_saved(k: usize, o: &[u32; OPT_COUNT]) -> bool {
    match k {
        0 => o[GEAR] == 1,
        1 => o[SPEEDOMETER] == 1,
        2 => true,
        3 => o[HUDTACHOMETER] == 1,
        4 => o[HUDTACHOMETER] == 2,
        5 => o[SPEEDOMETER] == 2,
        6 => o[OPPONENTLIST] != 0,
        7 => o[MAP] != 0,
        8 => o[DRIVERSNAPSHOT] != 0,
        9 => o[REARVIEWMIRROR] != 0,
        10 => o[SPLITTIMES] != 0,
        11 => matches!(o[DAMAGEDISPLAY], 2 | 3),
        12 => o[DAMAGEDISPLAY] == 1,
        _ => false,
    }
}

/// Two `f32`s (an element's `x`, `y` fraction) written at `o` of a table.
fn put_pair(t: &mut [u8], o: usize, (fx, fy): (f32, f32)) {
    t[o..o + 4].copy_from_slice(&fx.to_le_bytes());
    t[o + 4..o + 8].copy_from_slice(&fy.to_le_bytes());
}

/// **0x41E480**, the rule 0x41EFF0 applies to every element's 640×480 position for another screen
/// `sw × sh` (`hud.md` §2.2): above `W = 640` only (0x41E49C), an element left of the centre line that
/// crosses it is re-centred, `W/2 − w/2` (signed halves, 0x41E4B6…0x41E4C6), one right of it moves with
/// the right edge, `W + x − 640` (0x41E4EC / 0x41E4FD), one below the middle with the bottom,
/// `H + y − 480` (0x41E504; only reached inside that branch), and the far edges are clamped at every
/// resolution (0x41E50B…0x41E521).
pub fn anchor_rule(sw: i32, sh: i32, x: i32, y: i32, w: i32, h: i32) -> (i32, i32) {
    let (mut ax, mut ay) = (x, y);
    if sw > 640 {
        if ax < 320 {
            if ax + w > 320 {
                ax = sw / 2 - w / 2;
            }
        } else if ax > 320 {
            ax = sw + ax - 640;
        }
        if ay > 240 {
            ay = sh + ay - 480;
        }
    }
    if ax + w > sw {
        ax = sw - w;
    }
    if ay + h > sh {
        ay = sh - h;
    }
    (ax, ay)
}

/// 0x41FED0's conversion of one pixel position: `fild` the pixel, `fild` the size, `fdivr` at the
/// x87's 53-bit precision (`CW` 0x027F), `fstp` to an `f32` (0x41FEFB…0x41FF40).
pub fn store_frac(px: i32, py: i32, w: u32, h: u32) -> (f32, f32) {
    ((px as f64 / w as f64) as f32, (py as f64 / h as f64) as f32)
}

/// The two tables as loaded (or as the shipped files are).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct HudCfg {
    pub cfg1: Vec<u8>,
    pub cfg2: Vec<u8>,
    /// The Display screen's accessor values changed since they were last filled from a record
    /// (`INUSE` 0x4CB650, the layout change 0x4CB9A0): what the original holds in the accessors
    /// alone until 0x4CB860 stores them.
    pub staged: [Option<u32>; OPT_COUNT],
    /// `[this+0x218]` of the HUD widget: set by `INUSE` (0x4CB656), cleared by `NOTINUSE` (0x4CB84D).
    pub armed: bool,
}

impl HudCfg {
    pub fn new(cfg1: Vec<u8>, cfg2: Vec<u8>) -> Self {
        Self { cfg1, cfg2, staged: [None; OPT_COUNT], armed: false }
    }

    /// The widget's `INUSE` (slot 21 0x4CB650): the flag armed, every accessor refilled from the
    /// current record (0x4CB6F4…0x4CB814) — nothing staged.
    pub fn in_use(&mut self) {
        self.armed = true;
        self.staged = [None; OPT_COUNT];
    }

    /// An accessor's value: what it holds (staged), else the record's option.
    pub fn accessor_value(&self, layout: usize, w: u32, h: u32, slot: usize) -> Option<u32> {
        self.staged[slot].or_else(|| self.opts_for(layout, w, h).map(|o| o[slot]))
    }

    /// 0x4CB860 on the record of `(layout, w, h)` (made first when missing, 0x41EBF0): the thirteen
    /// accessors' values into the options, the staged ones among them; the accessors are now the
    /// record's.
    pub fn commit(&mut self, layout: usize, w: u32, h: u32) {
        let i = self.record(layout, w, h);
        for slot in ACCESSOR_OPTS {
            if let Some(v) = self.staged[slot] {
                self.set_opt(i, slot, v);
            }
        }
        // 0x420F30 (Translucency's setter, the tenth of 0x4CB860's thirteen, 0x4CB923): besides
        // `cfg2[+0x58] = value` it rewrites the top byte of the cfg1 record's dword `[+0x14]`
        // (0x420F5F…0x420F99 / 0x420FAD…0x420FC6): `[0x5CCB34]` = 0x80 for 0, cleared otherwise.
        // The byte is what 0x41E5C0 reads for the trays' box (hud.md §6), and it goes into
        // `<Name>1.hud` with the record.
        let alpha = if self.opts(i)[TRANSLUCENCY] == 0 { BOX_ALPHA } else { 0 };
        self.cfg1[i * CFG1_REC + CFG1_ALPHA] = alpha;
        self.staged = [None; OPT_COUNT];
    }

    /// Records in both tables (the original takes cfg1's count for both, 0x41F7A0).
    pub fn count(&self) -> usize {
        (self.cfg1.len() / CFG1_REC).min(self.cfg2.len() / CFG2_REC)
    }

    fn name_of(&self, i: usize) -> &[u8] {
        let r = &self.cfg1[i * CFG1_REC..(i + 1) * CFG1_REC];
        let n = r.iter().position(|b| *b == 0).unwrap_or(r.len());
        &r[..n]
    }

    fn word(&self, i: usize, off: usize) -> u32 {
        let o = i * CFG2_REC + off;
        nfs_formats::bytes::read_u32(&self.cfg2, o)
    }

    /// 0x41F7A0's search: the first record named `layout`'s whose resolution is `(w, h)`.
    pub fn find(&self, layout: usize, w: u32, h: u32) -> Option<usize> {
        let name = layout_name(layout);
        (0..self.count()).find(|&i| self.name_of(i) == name.as_bytes() && self.word(i, RES_W_OFF) == w && self.word(i, RES_H_OFF) == h)
    }

    /// 0x41EBF0: no record for `(layout, w, h)` — append a copy of record `layout` (the layout's own
    /// 640×480 one) to both tables, the name written into the cfg1 copy and the resolution into
    /// cfg2's `+0x28` / `+0x2C`, and re-anchor the copy's places for `w × h` through 0x41EFF0
    /// ([`HudCfg::anchor_record`]). Returns the new record's index.
    ///
    /// **N01a (read to the instruction, HUD-FU 2026-10-02):** 0x41EFF0 runs only here, when a record
    /// is made; a record that already exists is read by 0x41F7A0 and **used as stored**. The port
    /// does the same: [`HudCfg::stored_positions`] hands the stored fractions of an existing record
    /// to `Hud::set_stored` (hud/geometry.rs), and only a size with no record is derived at draw time.
    /// The shipped `nfs5-2.hud`'s "Config 2" @ 1600×1200 is the one record that is not the
    /// derivation (HTach `y` +10, HLeader `x` +5, `hud.md` §2.2), so it is drawn where the file has it.
    /// ISS14-HUDFS: up to this fix the copy kept the layout's 640×480 fractions (written when the port read
    /// no position from the file); since N01a reads them as stored, a race whose HUD size matched such a
    /// record (full screen at the picked mode) drew every element at `x/640 · W`, `y/480 · H`.
    pub fn create(&mut self, layout: usize, w: u32, h: u32) -> usize {
        let n = self.count();
        let src = layout.min(n.saturating_sub(1));
        // both tables stay whole records and of one count
        self.cfg1.truncate(n * CFG1_REC);
        self.cfg2.truncate(n * CFG2_REC);
        let mut r1 = self.cfg1[src * CFG1_REC..(src + 1) * CFG1_REC].to_vec();
        let name = layout_name(layout);
        r1[..name.len()].copy_from_slice(name.as_bytes());
        r1[name.len()] = 0;
        let mut r2 = self.cfg2[src * CFG2_REC..(src + 1) * CFG2_REC].to_vec();
        r2[RES_W_OFF..RES_W_OFF + 4].copy_from_slice(&w.to_le_bytes());
        r2[RES_H_OFF..RES_H_OFF + 4].copy_from_slice(&h.to_le_bytes());
        self.cfg1.extend_from_slice(&r1);
        self.cfg2.extend_from_slice(&r2);
        self.anchor_record(n, w, h);
        n
    }

    /// **0x41EFF0** on record `i` for the screen `w × h` (`[0x60C900]` × `[0x60C81C]`, which HUD_init
    /// 0x41E170 set to the record's own size before 0x41EBF0 ran): fourteen unrolled blocks, each
    /// `x640 = ftol(fx · 640)`, `y480 = ftol(fy · 480)` (`fmul [0x5B2A8C]` / `[0x5B2A88]`, `_ftol`
    /// 0x5A0F98 truncates), [`anchor_rule`] (0x41E480) with the element's **size from the record**,
    /// and back as `float(nx / W)`, `float(ny / H)` (`fild` / `fdivr` / `fstp`). The order and the
    /// size fields (0x41EFF9…0x41F798): HGear `+0x188` (size `+0x94`), HSpeed `+0x190` (`+0x9C`),
    /// HTime `+0x198` (`+0xA4`), HTextDamage `+0x1A0` (`+0xAC`), HPosition `+0x1A8` (`+0xB4`),
    /// HGraphicDamage `+0x1B0` (`+0xBC`), HTach `+0x1B8` (`+0xC4`), HSpeedometer `+0x1C0` (`+0xD4`),
    /// HTrackMap `+0x1C8` (`+0xE4`), HLeader `+0x1D0` (`+0xF4`), **HGear again** (block 11,
    /// 0x41F54D…0x41F626: the original's copy-paste bug, `hud.md` §2.2), HRearview `+0x1D8` (`+0xFC`),
    /// then the cfg2 record (`esi` switched at 0x41F69E): HMultiTime `+0x0C` (size cfg2 `+0x00`),
    /// HTachDigital `+0x20` (cfg2 `+0x14`).
    pub fn anchor_record(&mut self, i: usize, w: u32, h: u32) {
        const CFG1_BLOCKS: [(usize, usize); 12] = [
            (0x188, 0x94),
            (0x190, 0x9C),
            (0x198, 0xA4),
            (0x1A0, 0xAC),
            (0x1A8, 0xB4),
            (0x1B0, 0xBC),
            (0x1B8, 0xC4),
            (0x1C0, 0xD4),
            (0x1C8, 0xE4),
            (0x1D0, 0xF4),
            (0x188, 0x94),
            (0x1D8, 0xFC),
        ];
        const CFG2_BLOCKS: [(usize, usize); 2] = [(0x0C, 0x00), (0x20, 0x14)];
        let block = |t: &mut [u8], base: usize, (pos, size): (usize, usize)| {
            let rd = |o: usize| nfs_formats::bytes::read_u32(t, base + o);
            let (fx, fy) = (f32::from_bits(rd(pos)), f32::from_bits(rd(pos + 4)));
            let (ew, eh) = (rd(size) as i32, rd(size + 4) as i32);
            let (x, y) = ((fx as f64 * 640.0) as i32, (fy as f64 * 480.0) as i32);
            let (ax, ay) = anchor_rule(w as i32, h as i32, x, y, ew, eh);
            put_pair(t, base + pos, store_frac(ax, ay, w, h));
        };
        for b in CFG1_BLOCKS {
            block(&mut self.cfg1, i * CFG1_REC, b);
        }
        for b in CFG2_BLOCKS {
            block(&mut self.cfg2, i * CFG2_REC, b);
        }
    }

    /// PORT-DEVIATION D70 (ISS14-HUDFS, no analogue in the original): a record that a port build before
    /// the fix made ([`HudCfg::create`] without 0x41EFF0) holds its source's 640×480 places unchanged at
    /// another size. A record at a size other than 640×480 whose thirteen places are bit for bit those of
    /// the record it was copied from (record `layout`, 0x41EBF0's source) is re-anchored as 0x41EBF0
    /// would have left it. A record the original made is anchored already, so it equals an unmoved copy
    /// only where anchoring is the identity (then nothing changes); a record whose places were saved
    /// since (a drag, 0x41FED0) no longer matches and is kept. Returns whether anything changed.
    pub fn repair_unanchored(&mut self) -> bool {
        let bits = |p: [(f32, f32); 13]| p.map(|(x, y)| (x.to_bits(), y.to_bits()));
        let mut changed = false;
        for i in 0..self.count() {
            let (w, h) = (self.word(i, RES_W_OFF), self.word(i, RES_H_OFF));
            if (w, h) == (640, 480) || w == 0 || h == 0 {
                continue;
            }
            let Some(layout) = (0..4).find(|&l| self.name_of(i) == layout_name(l).as_bytes()) else { continue };
            let src = layout.min(self.count() - 1);
            if src == i || bits(self.stored_positions(i)) != bits(self.stored_positions(src)) {
                continue;
            }
            let before = (self.cfg1.clone(), self.cfg2.clone());
            self.anchor_record(i, w, h);
            if self.cfg1 != before.0 || self.cfg2 != before.1 {
                tracing::info!(record = i, layout, w, h, "HUD record made without 0x41EFF0 re-anchored (ISS14-HUDFS repair)");
                changed = true;
            }
        }
        changed
    }

    /// The record's stored element positions (cfg1 `+0x188…+0x1D8` and cfg2 `+0xC/+0x10`,
    /// `+0x20/+0x24`, the f32 fractions 0x41FB40 multiplies by `W` / `H`), keyed by the element's
    /// 640×480 design position in `SCREEN_LAYOUTS` order: `[gear, speed, time, tach_digital, tach,
    /// speedometer, position, track_map, leader, rearview, multi_time, text_damage, graphic_damage]`.
    pub fn stored_positions(&self, i: usize) -> [(f32, f32); 13] {
        POSITION_FIELDS.map(|f| {
            let (table, o) = match f {
                PosField::Cfg1(off) => (&self.cfg1, i * CFG1_REC + off),
                PosField::Cfg2(off) => (&self.cfg2, i * CFG2_REC + off),
            };
            (nfs_formats::bytes::read_f32(table, o), nfs_formats::bytes::read_f32(table, o + 4))
        })
    }

    /// Write element `k`'s stored position ([`HudCfg::stored_positions`] order) into record `i`: the field
    /// [`POSITION_FIELDS`] names, two `f32`s.
    pub fn set_position(&mut self, i: usize, k: usize, p: (f32, f32)) {
        match POSITION_FIELDS[k] {
            PosField::Cfg1(off) => put_pair(&mut self.cfg1, i * CFG1_REC + off, p),
            PosField::Cfg2(off) => put_pair(&mut self.cfg2, i * CFG2_REC + off, p),
        }
    }

    /// The record's fourteen options.
    pub fn opts(&self, i: usize) -> [u32; OPT_COUNT] {
        std::array::from_fn(|k| self.word(i, OPT_OFF + 4 * k))
    }

    /// 0x4CB860's setter for option `slot`.
    pub fn set_opt(&mut self, i: usize, slot: usize, v: u32) {
        let o = i * CFG2_REC + OPT_OFF + 4 * slot;
        self.cfg2[o..o + 4].copy_from_slice(&v.to_le_bytes());
    }

    /// The options of `(layout, w, h)`, or — the record not made yet — of the layout's own record
    /// (what 0x41EBF0's copy starts with).
    pub fn opts_for(&self, layout: usize, w: u32, h: u32) -> Option<[u32; OPT_COUNT]> {
        let n = self.count();
        if n == 0 {
            return None;
        }
        Some(self.opts(self.find(layout, w, h).unwrap_or(layout.min(n - 1))))
    }

    /// 0x41E170's HUD_init for `(layout, w, h)`: the record's index, made when missing.
    pub fn record(&mut self, layout: usize, w: u32, h: u32) -> usize {
        match self.find(layout, w, h) {
            Some(i) => i,
            None => self.create(layout, w, h),
        }
    }
}

/// `<dir><name>1.hud` / `<dir><name>2.hud` (0x41F7A0's `%s%s%s`).
pub fn profile_paths(dir: &Path, name: &str) -> (PathBuf, PathBuf) {
    (dir.join(format!("{name}1.hud")), dir.join(format!("{name}2.hud")))
}

/// Load the tables: each file of the profile when it exists, else the shipped one (the `XXhud?XX`
/// fallback). Returns whether the profile's cfg2 file existed — the master of the options once the
/// Display screen has been applied.
pub fn load(profile: Option<(&Path, &str)>, shipped_dir: &Path) -> Option<(HudCfg, bool)> {
    let read = |own: Option<PathBuf>, shipped: &str| -> Option<(Vec<u8>, bool)> {
        if let Some(p) = own
            && let Ok(d) = std::fs::read(&p)
            && !d.is_empty()
        {
            return Some((d, true));
        }
        std::fs::read(shipped_dir.join(shipped)).ok().map(|d| (d, false))
    };
    let (p1, p2) = match profile {
        Some((dir, name)) => {
            let (a, b) = profile_paths(dir, name);
            (Some(a), Some(b))
        }
        None => (None, None),
    };
    let (cfg1, _) = read(p1, "nfs5-1.hud")?;
    let (cfg2, from_profile) = read(p2, "nfs5-2.hud")?;
    let mut cfg = HudCfg::new(cfg1, cfg2);
    // ISS14-HUDFS: records an earlier port build made without 0x41EFF0 are re-anchored (in memory; the
    // next store writes them)
    cfg.repair_unanchored();
    Some((cfg, from_profile))
}

/// 0x41EA50: write both tables to the profile's files.
pub fn save(cfg: &HudCfg, dir: &Path, name: &str) -> std::io::Result<()> {
    std::fs::create_dir_all(dir)?;
    let (p1, p2) = profile_paths(dir, name);
    std::fs::write(p1, &cfg.cfg1[..cfg.count() * CFG1_REC])?;
    std::fs::write(p2, &cfg.cfg2[..cfg.count() * CFG2_REC])
}

#[cfg(test)]
mod tests {
    use super::*;

    fn shipped() -> HudCfg {
        let mut cfg1 = Vec::new();
        let mut cfg2 = Vec::new();
        for (i, o) in [[2u32, 0, 2, 1, 1, 0, 1, 1, 0, 0, 0, 1, 1, 1], [2, 0, 2, 3, 3, 0, 1, 1, 0, 0, 0, 1, 1, 1], [2, 0, 2, 2, 1, 0, 2, 1, 1, 0, 1, 0, 1, 1], [1, 0, 1, 0, 1, 0, 0, 1, 1, 0, 1, 0, 1, 0]].iter().enumerate() {
            let mut r1 = vec![0u8; CFG1_REC];
            let n = layout_name(i);
            r1[..n.len()].copy_from_slice(n.as_bytes());
            cfg1.extend(r1);
            let mut r2 = vec![0u8; CFG2_REC];
            r2[0x28..0x2C].copy_from_slice(&640u32.to_le_bytes());
            r2[0x2C..0x30].copy_from_slice(&480u32.to_le_bytes());
            for (k, v) in o.iter().enumerate() {
                r2[OPT_OFF + 4 * k..OPT_OFF + 4 * k + 4].copy_from_slice(&v.to_le_bytes());
            }
            cfg2.extend(r2);
        }
        HudCfg::new(cfg1, cfg2)
    }

    #[test]
    fn layouts_keep_their_own_options() {
        let mut c = shipped();
        // the shipped Config 2 has the damage display on its third choice and the map rotating
        assert_eq!(c.opts_for(1, 640, 480).unwrap()[3], 3);
        let i = c.record(0, 640, 480);
        c.set_opt(i, 5, 4);
        assert_eq!(c.opts_for(0, 640, 480).unwrap()[5], 4, "Config 1's MAPSCALE");
        assert_eq!(c.opts_for(1, 640, 480).unwrap()[5], 0, "Config 2 keeps its own");
    }

    #[test]
    fn a_new_resolution_copies_the_layouts_record() {
        let mut c = shipped();
        let i = c.record(2, 640, 480);
        c.set_opt(i, 7, 0);
        assert_eq!(c.count(), 4);
        // 0x41EBF0: a copy of record `layout` with the resolution; the user's change is in it
        let j = c.record(2, 800, 600);
        assert_eq!((c.count(), j), (5, 4));
        assert_eq!(c.opts(j)[7], 0);
        assert_eq!(c.find(2, 800, 600), Some(4));
        // later edits at 800×600 do not reach the 640×480 record
        c.set_opt(j, 7, 1);
        assert_eq!(c.opts_for(2, 640, 480).unwrap()[7], 0);
        assert_eq!(c.opts_for(2, 800, 600).unwrap()[7], 1);
        assert_eq!(c.cfg1.len() / CFG1_REC, c.cfg2.len() / CFG2_REC);
    }

    /// 0x4CB650 / 0x4CB860 / 0x4CB820 / 0x4CB9A0: the accessors hold the values until they are
    /// stored, and a store reaches the record that was current when it ran.
    #[test]
    fn accessor_values_are_stored_at_the_commit_only() {
        let mut c = shipped();
        c.in_use();
        c.staged[5] = Some(4);
        assert_eq!(c.accessor_value(0, 640, 480, 5), Some(4), "the accessor");
        assert_eq!(c.opts_for(0, 640, 480).unwrap()[5], 0, "the record is untouched until 0x4CB860");
        c.commit(0, 640, 480);
        assert_eq!(c.opts_for(0, 640, 480).unwrap()[5], 4);
        assert_eq!(c.staged, [None; OPT_COUNT]);
        // the layout change: the old layout's record takes the values, the new one's own are read
        c.staged[7] = Some(0);
        c.commit(1, 640, 480);
        assert_eq!(c.opts_for(1, 640, 480).unwrap()[7], 0);
        assert_eq!(c.accessor_value(2, 640, 480, 7), Some(1), "Config 3's own");
        // DRIVERSNAPSHOT has no accessor: a stray stage never reaches the record
        c.staged[9] = Some(1);
        c.commit(0, 640, 480);
        assert_eq!(c.opts_for(0, 640, 480).unwrap()[9], 0);
    }

    /// 0x420F30: a commit rewrites the alpha byte of the record's cfg1 `[+0x14]` from TRANSLUCENCY.
    #[test]
    fn translucency_sets_the_cfg1_alpha_byte() {
        let mut c = shipped();
        let i = c.record(0, 640, 480);
        c.cfg1[i * CFG1_REC + 0x14..i * CFG1_REC + 0x18].copy_from_slice(&0x7F11_2233u32.to_le_bytes());
        c.in_use();
        c.commit(0, 640, 480);
        // Config 1 has TRANSLUCENCY 0: the byte becomes [0x5CCB34] = 0x80, the rest stays
        assert_eq!(&c.cfg1[i * CFG1_REC + 0x14..i * CFG1_REC + 0x18], &0x8011_2233u32.to_le_bytes());
        c.staged[TRANSLUCENCY] = Some(1);
        c.commit(0, 640, 480);
        assert_eq!(&c.cfg1[i * CFG1_REC + 0x14..i * CFG1_REC + 0x18], &0x0011_2233u32.to_le_bytes());
    }

    #[test]
    fn files_round_trip() {
        let dir = std::env::temp_dir().join(format!("hud_cfg_test_{}", std::process::id()));
        let mut c = shipped();
        let i = c.record(1, 800, 600);
        c.set_opt(i, 0, 1);
        save(&c, &dir, "DRIVER").unwrap();
        let (back, from_profile) = load(Some((&dir, "DRIVER")), &dir).unwrap();
        assert!(from_profile);
        assert_eq!(back, c);
        std::fs::remove_dir_all(&dir).ok();
    }

    /// ISS4B-HUDDRAG: 0x41FED0 stores a dragged place as `float(px / W)` into the element's field, 0x41EA50
    /// writes both files, and the next race reads the same fraction back (0x41F7A0 / 0x41FB40).
    #[test]
    fn a_dragged_place_round_trips_through_the_files() {
        let dir = std::env::temp_dir().join(format!("hud_cfg_drag_test_{}", std::process::id()));
        let mut c = shipped();
        let i = c.record(0, 800, 600);
        // HTime to (100, 300), HTachDigital (cfg2) to (12, 34) at 800×600
        c.set_position(i, 2, store_frac(100, 300, 800, 600));
        c.set_position(i, 3, store_frac(12, 34, 800, 600));
        save(&c, &dir, "DRIVER").unwrap();
        let (back, _) = load(Some((&dir, "DRIVER")), &dir).unwrap();
        let j = back.find(0, 800, 600).unwrap();
        let p = back.stored_positions(j);
        assert_eq!(p[2], (0.125, 0.5));
        assert_eq!(p[3], ((12.0f64 / 800.0) as f32, (34.0f64 / 600.0) as f32));
        // 0x41FB40 reads it back to the pixel
        assert_eq!(((p[2].0 as f64 * 800.0) as i32, (p[2].1 as f64 * 600.0) as i32), (100, 300));
        // the other records are untouched
        assert_eq!(back.stored_positions(0), c.stored_positions(0));
        std::fs::remove_dir_all(&dir).ok();
    }

    /// 0x41FED0's gates on the shipped Config 1 options (2,0,2,1,1,0,1,1,0,0,0,1,1,1): the analog
    /// speedometer and tach, the graphic damage, the map, the opponent list, the mirror, the split times,
    /// the gear and the time are stored; the digital speed / tach, the text damage and the leader are not.
    #[test]
    fn only_the_shown_elements_are_stored() {
        let o = [2, 0, 2, 1, 1, 0, 1, 1, 0, 0, 0, 1, 1, 1];
        let saved: Vec<usize> = (0..13).filter(|&k| position_saved(k, &o)).collect();
        assert_eq!(saved, vec![0, 2, 4, 5, 6, 7, 9, 10, 12]);
    }

    /// N01a: an existing record's positions are read from the fields 0x41FB40 reads (cfg1 `+0x188…`,
    /// cfg2 `+0x0C` / `+0x20`) and a missing one has none.
    #[test]
    fn stored_positions_are_the_records_fields() {
        let mut c = shipped();
        let i = c.record(1, 1600, 1200);
        let put = |c: &mut HudCfg, off: usize, x: f32, y: f32| {
            let o = i * CFG1_REC + off;
            c.cfg1[o..o + 4].copy_from_slice(&x.to_le_bytes());
            c.cfg1[o + 4..o + 8].copy_from_slice(&y.to_le_bytes());
        };
        put(&mut c, 0x1B8, 0.92, 0.8608333);
        put(&mut c, 0x1D0, 0.08125, 0.0);
        let o = i * CFG2_REC + 0x20;
        c.cfg2[o..o + 4].copy_from_slice(&0.8375f32.to_le_bytes());
        let p = c.stored_positions(i);
        assert_eq!(p[4], (0.92, 0.8608333), "HTach");
        assert_eq!(p[8], (0.08125, 0.0), "HLeader");
        assert_eq!(p[3].0, 0.8375, "HTachDigital x");
        assert_eq!(c.find(1, 1600, 1200), Some(i));
        assert_eq!(c.find(1, 1280, 720), None);
    }

    /// 0x41EBF0 → 0x41EFF0 on the shipped tables: a "Config 2" made at 1600×1200 from record 1 is the shipped
    /// record 4 bit for bit, except the two fields the notes record as nudged after it was made (HTach `y`,
    /// HLeader `x`, `hud.md` §2.2) — HGear's double pass included. Skipped without the game data.
    #[test]
    fn a_new_record_is_anchored_as_the_shipped_one() {
        let Some(dir) = nfs_devdata::dev_game_root().map(|r| r.join("FEData/Data")) else { return };
        let Some((mut c, _)) = load(None, &dir) else { return };
        assert_eq!(c.count(), 5);
        let shipped = c.stored_positions(4);
        // drop the shipped 1600×1200 record so a new one is made
        c.cfg1.truncate(4 * CFG1_REC);
        c.cfg2.truncate(4 * CFG2_REC);
        let i = c.record(1, 1600, 1200);
        assert_eq!(i, 4);
        let made = c.stored_positions(i);
        for k in 0..13 {
            let mut want = shipped[k];
            if k == 4 {
                want.1 = made[k].1; // HTach y: shipped 1033, anchored 1023
                assert_eq!(((made[k].1 as f64) * 1200.0) as i32, 1023);
            }
            if k == 8 {
                want.0 = made[k].0; // HLeader x: shipped 129, anchored 125
                assert_eq!(((made[k].0 as f64) * 1600.0) as i32, 125);
            }
            assert_eq!(made[k], want, "element {k}");
        }
    }

    /// ISS14-HUDFS: a record made at 3440×1440 (the player's full-screen mode) holds the anchored places,
    /// not the 640×480 fractions — the opponent list (502, 1, 138 wide) at the right edge, `W + x − 640`;
    /// and a record an earlier build left unanchored is repaired at load, an anchored one left alone.
    #[test]
    fn a_wide_record_is_anchored_and_an_unanchored_one_repaired() {
        let mut c = shipped();
        // Config 1's HPosition (+0x1A8, size +0xB4) and HRearview (+0x1D8, size +0xFC), as nfs5-1.hud has them
        let put = |c: &mut HudCfg, off: usize, (a, b): (u32, u32)| {
            c.cfg1[off..off + 4].copy_from_slice(&a.to_le_bytes());
            c.cfg1[off + 4..off + 8].copy_from_slice(&b.to_le_bytes());
        };
        put(&mut c, 0x1A8, ((502.0f32 / 640.0).to_bits(), (1.0f32 / 480.0).to_bits()));
        put(&mut c, 0xB4, (138, 15));
        put(&mut c, 0x1D8, ((185.0f32 / 640.0).to_bits(), 0));
        put(&mut c, 0xFC, (240, 84));
        let px = |c: &HudCfg, i: usize, k: usize| {
            let p = c.stored_positions(i)[k];
            ((p.0 as f64 * 3440.0) as i32, (p.1 as f64 * 1440.0) as i32)
        };
        let i = c.record(0, 3440, 1440);
        assert_eq!(px(&c, i, 6), (3302, 1), "HPosition at the right edge");
        assert_eq!(px(&c, i, 9), (1600, 0), "HRearview re-centred, 3440/2 - 240/2");
        // an unanchored copy, as an earlier build wrote it: repaired to the same places
        let good = c.clone();
        let mut bad = c.clone();
        let src = bad.cfg1[..CFG1_REC].to_vec();
        bad.cfg1[i * CFG1_REC + 0x80..(i + 1) * CFG1_REC].copy_from_slice(&src[0x80..]);
        assert_ne!(px(&bad, i, 6), (3302, 1));
        assert!(bad.repair_unanchored());
        assert_eq!(bad.cfg1, good.cfg1);
        assert_eq!(bad.cfg2, good.cfg2);
        // anchored records (and the 640×480 ones) are left alone
        assert!(!bad.repair_unanchored());
        let mut s = shipped();
        assert!(!s.repair_unanchored());
    }
}
