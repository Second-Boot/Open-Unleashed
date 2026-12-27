//! Car asset bundle: model CRP, day/night texture packs, texture-page layout, simulation data.

use crate::{fmt_err, read, read_pack, texture::{decode_pack, TextureImage}, AssetError, GamePaths};
use nfs_formats::bytes::get_u32;
use nfs_formats::{crp::Crp, fsh::Fsh, ini::Ini, refpack, sim::CarSim};
use std::path::{Path, PathBuf};
use std::sync::Arc;
mod page_text;
mod page_blit;
mod damage;
pub use page_text::*;
pub use page_blit::*;
pub use damage::*;

/// The values of a `.tpg` `[tpageN.details] bpp` key — the surface format 0x535950 makes the page in
/// (`TexturePage::bpp`); 1555 is the default (0x613 at 0x442F5F).
pub mod page_bpp {
    pub const ARGB8888: i64 = 32;
    pub const ARGB1555: i64 = 1555;
    pub const ARGB4444: i64 = 4444;
    pub const RGB565: i64 = 565;
}

/// The files `[file<n>.details] global=K` names (K is 1-based), all in `CarModel/`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum GlobalPack {
    Shadow = 1,
    IntGlass,
    Suit,
    Head,
    Cabrio,
}

impl GlobalPack {
    fn from_key(g: i64) -> Option<Self> {
        Some(match g {
            1 => Self::Shadow,
            2 => Self::IntGlass,
            3 => Self::Suit,
            4 => Self::Head,
            5 => Self::Cabrio,
            _ => return None,
        })
    }

    fn file_name(self) -> &'static str {
        match self {
            Self::Shadow => "Shadow.fsh",
            Self::IntGlass => "INTGLASS.FSH",
            Self::Suit => "Suit.fsh",
            Self::Head => "Head.fsh",
            Self::Cabrio => "Cabrio.fsh",
        }
    }

    /// The file name without its extension (`INTGLASS`): the `<file>` of the pack key `carglobal/<file>/<entry>`.
    fn stem(self) -> &'static str {
        let n = self.file_name();
        n.rsplit_once('.').map_or(n, |s| s.0)
    }

    /// The two packs with alpha content (the wheel shadows', the interior glass): their pages keep
    /// the alpha and are blended.
    fn keeps_alpha(self) -> bool {
        matches!(self, Self::Shadow | Self::IntGlass)
    }
}

/// One assembled texture page (`.tpg` `[tpageN.details]`), RGBA8.
#[derive(Debug, Clone)]
pub struct TexturePage {
    pub width: u32,
    pub height: u32,
    pub rgba: Vec<u8>,
    /// `window=1` page (glass).
    pub is_window: bool,
    /// Page fed from a global file with alpha content (`Shadow.fsh`, `INTGLASS.FSH`): keeps alpha, blended.
    pub is_alpha: bool,
    /// The page's `.tpg` `bpp` — 32, 1555 (the default, 0x613 at 0x442F5F), 4444 or 565 — the
    /// surface format 0x535950 makes it in, which decides what is left of a texel's alpha.
    pub bpp: i64,
}

impl TexturePage {
    /// The texels as the original's texture cache holds them: a **32-bit** page (the `.tpg` `bpp = 32` ones - 901's
    /// pages 4, 5 and 8) becomes 4444 on its way to the device, 0x570540's `>> 4` per byte
    /// ([`crate::texture::cache_4444_from_8888`]), and a **565** page (the front end's room models', 27 in
    /// `FEData/Models/*.tpg`) becomes 1555 through 0x5702A0 ([`crate::texture::cache_1555_from_565`]); a 1555 or 4444 page
    /// is already what it will be.
    pub fn cache_rgba(&self) -> std::borrow::Cow<'_, [u8]> {
        match self.bpp {
            page_bpp::ARGB8888 => {
                let mut v = self.rgba.clone();
                crate::texture::cache_4444_from_8888(&mut v);
                std::borrow::Cow::Owned(v)
            }
            page_bpp::RGB565 => {
                let mut v = self.rgba.clone();
                crate::texture::cache_1555_from_565(&mut v);
                std::borrow::Cow::Owned(v)
            }
            _ => std::borrow::Cow::Borrowed(&self.rgba),
        }
    }
}

/// A car's four colours and its stripe package — the car-info `+0x218` exterior, `+0x21C` stripe 1,
/// `+0x220` stripe 2 and `+0x224` interior, and `+0x514` the package — which 0x443DB0 turns into
/// the 18-slot tint table (`RE/notes/car-model.md` §5.0a).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Paint {
    pub exterior: [u8; 3],
    pub stripe1: [u8; 3],
    pub stripe2: [u8; 3],
    pub interior: [u8; 3],
    /// `PackageNum`, 0-based over `packages.ini`'s `package1…` — 0 for any car nobody owns
    /// (0x508E70, `controls.md` §4.137)
    pub package: u32,
}

impl From<[u8; 3]> for Paint {
    /// One colour everywhere — what the port did before the table was read; kept for callers that
    /// have no catalogue record (examples, a car without paint sets).
    fn from(c: [u8; 3]) -> Self {
        Self { exterior: c, stripe1: c, stripe2: c, interior: c, package: 0 }
    }
}

/// The body colour taken for a car record without a paint set, a red.
pub const FALLBACK_PAINT: [u8; 3] = [0xD4, 0x10, 0x10];

/// The exterior colour (colour 0, `rec+0x3EC`) of `car`'s paint set `set`, wrapped round the record's sets;
/// [`FALLBACK_PAINT`] for a record without any.
pub fn exterior_paint(car: &nfs_formats::fedata::CarCatalogEntry, set: usize) -> [u8; 3] {
    car.paint_sets.get(set % car.paint_sets.len().max(1)).map_or(FALLBACK_PAINT, |p| p.colours[0])
}

impl Paint {
    /// A catalogue car in paint set `set` — the catalogue accessor's slots 29…33
    /// (`controls.md` §4.137): the chosen exterior, interior entry 0 (`rec+0x530`) while none was
    /// chosen, stripes 1 / 2 from `rec+0x3F0` / `rec+0x3F4` (paint set 0's, whichever set is
    /// chosen) and package a flat 0 (0x508E70).
    pub fn from_catalogue(entry: &nfs_formats::fedata::CarCatalogEntry, set: usize) -> Self {
        let Some(p) = entry.paint_sets.get(set % entry.paint_sets.len().max(1)) else { return FALLBACK_PAINT.into() };
        let first = &entry.paint_sets[0];
        Self { exterior: p.colours[0], stripe1: first.colours[1], stripe2: first.colours[2], interior: entry.interior_colours.first().copied().unwrap_or(p.colours[0]), package: 0 }
    }

    /// The livery a drawn opponent or market car carries into `FECar::init` 0x4EEBA0 (`0x4F4FA0`,
    /// `car-model.md` §5.4): ExtColour, S1Colour and S2Colour are the words `rec+0x3EC`, `+0x3F0` and
    /// `+0x3F4` of the **one drawn paint set** (0x4F5017…0x4F50F0; a record with no sets leaves all
    /// three `0xFFFF0000`), IntColour the drawn interior row `rec+0x530+16·i` (`0xFFFFFFFF` while the
    /// record lists none) and `package` the drawn `PackageNum`. Unlike [`Paint::from_catalogue`] the
    /// stripes follow the drawn set, not set 0.
    pub fn drawn(entry: &nfs_formats::fedata::CarCatalogEntry, set: usize, interior: usize, package: u32) -> Self {
        let (exterior, stripe1, stripe2) = match entry.paint_sets.get(set) {
            Some(p) => (p.colours[0], p.colours[1], p.colours[2]),
            None => ([0xFF, 0, 0], [0xFF, 0, 0], [0xFF, 0, 0]),
        };
        let interior = entry.interior_colours.get(interior).copied().unwrap_or([0xFF; 3]);
        Self { exterior, stripe1, stripe2, interior, package }
    }

    /// A garage car: paint set `set`'s exterior, interior row `interior`, stripe 1 from paint set
    /// `stripe1`'s colour 1 and stripe 2 from `stripe2`'s colour 2 — the rows the paint shop's
    /// `OwnedCar.*Colour` lists offer (`savegame.md` §4.7a) — and `package` (`OwnedCar.PackageNum`).
    pub fn owned(entry: &nfs_formats::fedata::CarCatalogEntry, set: usize, interior: usize, stripe1: usize, stripe2: usize, package: u32) -> Self {
        let mut p = Self::from_catalogue(entry, set);
        let n = entry.paint_sets.len().max(1);
        if let Some(s) = entry.paint_sets.get(stripe1 % n) {
            p.stripe1 = s.colours[1];
        }
        if let Some(s) = entry.paint_sets.get(stripe2 % n) {
            p.stripe2 = s.colours[2];
        }
        if let Some(c) = entry.interior_colours.get(interior) {
            p.interior = *c;
        }
        p.package = package;
        p
    }

    /// The colours a car wears that are not rows of its lists — `[exterior, interior, stripe 1,
    /// stripe 2]`, the order of `FECar+0x674…+0x680`, each an accessor dword (`b0<<24 | b1<<16 |
    /// b2<<8 | b3`) — laid over the rows' colours. The tint table takes `b1 b2 b3`; `b0`, the
    /// alpha, is 0xFF in every shipped entry and in every colour the editor makes (0x4D8900
    /// packs it at 0x4D8B91, §4.66), and what the race does with another is not traced.
    pub fn with_custom(mut self, custom: [Option<u32>; 4]) -> Self {
        let rgb = |c: u32| [(c >> 16) as u8, (c >> 8) as u8, c as u8];
        let slots = [&mut self.exterior, &mut self.interior, &mut self.stripe1, &mut self.stripe2];
        for (slot, c) in slots.into_iter().zip(custom) {
            if let Some(c) = c {
                *slot = rgb(c);
            }
        }
        self
    }

    /// The paint set of `entry` whose exterior is `colour` (the port keeps the chosen paint as its
    /// exterior colour), or `colour` everywhere when none is.
    pub fn matching(entry: &nfs_formats::fedata::CarCatalogEntry, colour: [u8; 3]) -> Self {
        match entry.paint_sets.iter().position(|p| p.colours[0] == colour) {
            Some(i) => Self::from_catalogue(entry, i),
            None => colour.into(),
        }
    }

    /// The 18-slot table 0x443DB0 fills: `tint[k] = colour[band_k]` with the bands from
    /// `CarModel/packages.ini` as 0x443A60 reads them — `[package<n+1>] band0…band17`, default 0,
    /// `band14` / `band15` default 3 — and the colours exterior, stripe 1, stripe 2, interior.
    /// A package past the file's `count` leaves the table as it was (0x443DD5); the port then
    /// paints every slot the exterior. **Unreachable in shipped content** (settled 2026-09-30):
    /// `packages.ini` says `count=8` and the `package` word of every `nfs5.car` paint set
    /// is 0 (`CarCatalogEntry`'s doc), so 0x443DB0's `param_1 < [0x6115F8]` test always passes and
    /// the fill (0x443DB0…0x443DD1) always runs. What the table holds before its first fill (the
    /// car object's constructor) was not read: the exterior fallback is the port's own and never
    /// taken.
    pub fn tint_table(&self, paths: &GamePaths) -> [[u8; 3]; 18] {
        let colours = [self.exterior, self.stripe1, self.stripe2, self.interior];
        let ini = GamePaths::find_file(&paths.car_model_dir(), "packages.ini").and_then(|p| std::fs::read_to_string(p).ok()).map(|t| Ini::parse(&t));
        let count = ini.as_ref().and_then(|i| i.section("header")).and_then(|h| h.get_i64("count")).unwrap_or(0);
        let Some(ini) = ini.filter(|_| (self.package as i64) < count) else { return [self.exterior; 18] };
        let sec = ini.section(&format!("package{}", self.package + 1));
        std::array::from_fn(|k| {
            let default = if k == 14 || k == 15 { 3 } else { 0 };
            let band = sec.and_then(|s| s.get_i64(&format!("band{k}"))).unwrap_or(default);
            colours[band.clamp(0, 3) as usize]
        })
    }
}

/// Variant selection from a `.tpg` `[styleN]` section: `geometryK=<type id> typeK=<variant>` and
/// `textureK=<texture id> typeK=<variant>`; ids not listed use variant 0. (RE/notes/car-model.md §2.2/§3, MEDIUM)
#[derive(Debug, Clone, Default)]
pub struct CarStyle {
    pub name: String,
    pub geometry: std::collections::HashMap<u32, u32>,
    pub texture: std::collections::HashMap<u32, u32>,
    /// the page builder's context for 0x439C60: whether this is the front end (`[0x65B928] != 0`)
    pub front_end: bool,
    /// the track's night flag `word[0x628A28]`, which a race entry's `night` key must equal
    pub night: bool,
    /// on `skidpad`, whether the game is a Factory Driver mission (`[0x6573E8] == 9`), which an
    /// entry's `testdrive` key must equal there; `None` off `skidpad`
    pub skidpad: Option<bool>,
    /// the `[styleN] stripe` bool (0x443EAA / 0x437C33 via 0x523B00): when set, the page build's tint
    /// slot 6 (`R3DCar+0x34`, the 7th dword of the table at `+0x1C`) is the car's **stripe 1** colour
    /// (`carinfo+0x21C`), whatever the package's bands say. Only `901.tpg` `[style7]` (the Carrera RS)
    /// sets it. The code runs at the end of 0x443DB0, also when its fill is skipped (`jae 0x443E6B`).
    pub stripe: bool,
}

/// Where the driver's view sits and how it is aimed, from the car's `.tpg`
/// (`RE/notes/car-model.md` §3): `drivercampos` / `drivercamrot`, or the body style's own
/// `drivercamposstyle<N>` / `drivercamrotstyle<N>` when it has them (0x441A10 reads both).
///
/// Loading a car copies the pair into the camera globals (0x46427F: `carInfo+0x10E8` →
/// `0x5CF620`, the driver entry of the view-offset table, and `carInfo+0x10F4` → `0x627ECC`), so
/// the position is an offset in the same body frame as the rest of that table
/// (`nfs_game::camera`): +x right, +y up, +z forward, from the car's physics position.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct DriverCam {
    /// the eye point in the car body frame: +x right, +y up, +z forward
    pub position: glam::Vec3,
    /// pitch, yaw and roll in **degrees**, each pre-multiplying the camera matrix in that order
    /// (so `car · Rx · Ry · Rz` on column vectors)
    /// (0x461B48 multiplies by `angle/360` turns and calls the x/y/z rotations 0x5563D0 /
    /// 0x5564A0 / 0x556560). A positive pitch tilts the forward row towards −up, i.e. **down**:
    /// 0x5563D0 leaves the x row alone and does `up' = cos·up + sin·fwd`,
    /// `fwd' = cos·fwd − sin·up` (`0x532800` fills sin then cos). HIGH.
    pub rotation: glam::Vec3,
}

impl DriverCam {
    /// Read it from a `.tpg`, preferring the body style's own keys.
    ///
    /// The file's axes are the body frame's, not the model's: the left-hand-drive cars put the
    /// driver at `x = −0.38`, the right-hand-drive 935 and GT1 at `x = +0.31`, so +x is the car's
    /// right (the model has +x on the *left*, `car-model.md` §7); and the front-engined 928 sits
    /// at `z = −0.53` while the GT1, whose cockpit is far forward, sits at `z = +0.24`, so +z is
    /// forward. HIGH.
    pub fn from_tpg(tpg: &Ini, style: usize) -> Option<Self> {
        let h = tpg.section("header")?;
        let triple = |key: &str| -> Option<glam::Vec3> {
            let v = h.get_f32_list(key)?;
            (v.len() >= 3).then(|| glam::Vec3::new(v[0], v[1], v[2]))
        };
        let pos = triple(&format!("drivercamposstyle{style}")).or_else(|| triple("drivercampos"))?;
        let rot = triple(&format!("drivercamrotstyle{style}")).or_else(|| triple("drivercamrot")).unwrap_or(glam::Vec3::ZERO);
        Some(Self { position: pos, rotation: rot })
    }

    /// A **mirrored** race moves the driver to the other side of the car: `RCar::load` tests
    /// `[0x65742C] > 0` at 0x441E16 and negates the **x** of both triples in place —
    /// `car+0x10E8` at 0x441E2D and `car+0x10F4` at 0x441E41. It happens once, at load, so the
    /// eye point and its aim are mirrored for the whole race.
    ///
    /// The position's x is plainly the driver's side. The *rotation's* x is what `car-model.md`
    /// reads as the pitch, and negating a pitch in a mirror is odd — but that is what the two
    /// `fchs` do, and both fields are treated the same way, so it is carried as read.
    pub fn mirrored(mut self) -> Self {
        self.position.x = -self.position.x;
        self.rotation.x = -self.rotation.x;
        self
    }
}

/// One slot of the style array `car+0x56C` (120 dwords): a geometry slot (`geometry%d`, slots 0…59) or a texture slot
/// (`texture%d`, 60 further on, 0x437BC8 `add esi, 0x3C`).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum StyleSlot {
    Geometry(u32),
    Texture(u32),
}

impl StyleSlot {
    /// The key's own number (the map [`CarStyle::slot_map`] picks is the slot's half of the array).
    fn index(self) -> u32 {
        match self {
            Self::Geometry(i) | Self::Texture(i) => i,
        }
    }
}

/// Pair `k` (1-based) of a `[styleN]` or entry section's `count` list, as 0x437B00 / 0x439C60 read it: `type%d` (default 0)
/// and the slot — `geometry%d` (default **−1**, 0x437B97 `push -1`) when it is not negative (0x437BA3 `jge`), else
/// `texture%d` (default 0). Every value through the ini object's `atol` getter 0x523AD0.
fn style_pair(sec: &nfs_formats::ini::IniSection, k: i64) -> (StyleSlot, u32) {
    let variant = sec.get_atol(&format!("type{k}")).unwrap_or(0) as u32;
    let slot = match sec.get_atol(&format!("geometry{k}")) {
        Some(g) if g >= 0 => StyleSlot::Geometry(g as u32),
        _ => StyleSlot::Texture(sec.get_atol(&format!("texture{k}")).unwrap_or(0) as u32),
    };
    (slot, variant)
}

impl CarStyle {
    /// The half of the style array `slot` is in: the geometry slots or the texture slots.
    fn slot_map(&self, slot: StyleSlot) -> &std::collections::HashMap<u32, u32> {
        match slot {
            StyleSlot::Geometry(_) => &self.geometry,
            StyleSlot::Texture(_) => &self.texture,
        }
    }

    fn slot_map_mut(&mut self, slot: StyleSlot) -> &mut std::collections::HashMap<u32, u32> {
        match slot {
            StyleSlot::Geometry(_) => &mut self.geometry,
            StyleSlot::Texture(_) => &mut self.texture,
        }
    }

    /// Every key of the style and the entry sections goes through the ini object's integer getter
    /// 0x523AD0, the CRT's `atol` on the value ([`nfs_formats::ini::IniSection::get_atol`]), so a
    /// mod's `type1=0 ;comment` reads 0 and `type1=1 ;comment` 1.
    pub fn from_tpg(tpg: &Ini, index: usize) -> Self {
        let mut st = Self::default();
        if let Some(sec) = tpg.section(&format!("style{index}")) {
            st.name = sec.get("name").unwrap_or("").to_string();
            st.stripe = sec.get_i64("stripe").unwrap_or(0) != 0;
            let count = sec.get_atol("count").unwrap_or(0);
            for k in 1..=count {
                // **`geometry` wins, and the two are exclusive.** `applyStyle` 0x437B00 reads
                // `geometry%d` with a default of **−1** (0x437B97 `push -1`) and only when that
                // comes back negative (0x437BA3 `jge`) does it read `texture%d` and offset the
                // slot by **60** (0x437BC8 `add esi, 0x3C`) — so one entry fills one slot of the
                // 120-dword array at `car+0x56C`, never both. No shipped `[styleN]` entry carries
                // both keys, so this is the rule rather than a change in behaviour.
                let (slot, variant) = style_pair(sec, k);
                st.slot_map_mut(slot).insert(slot.index(), variant);
            }
        }
        st
    }
    /// Whether an entry/article section with `geometryK`/`textureK` + `typeK` pairs is enabled —
    /// 0x439C60: enabled by default; with a `count` above 0 it is enabled only when **any** of the
    /// `count` pairs matches, `carinfo[0x56C + 4·slot] == typeK` with the slot `geometryK`, or
    /// `textureK + 0x3C` when `geometryK` is absent (0x439D07…0x439DA0: the first match sets the
    /// flag and leaves the loop); then the `frontend`, `night` and `testdrive` keys below. *(Until 2026-09-25 the pairs had
    /// to match all at once, which a section listing two values of one slot — the 993's `top`,
    /// `geometry1=7 type1=0`, `geometry2=7 type2=1` — never could, and its texels stayed black.)*
    pub fn entry_enabled(&self, sec: &nfs_formats::ini::IniSection) -> bool {
        let count = sec.get_atol("count").unwrap_or(0);
        let pairs = count <= 0
            || (1..=count).any(|k| {
                let (slot, want) = style_pair(sec, k);
                self.slot_map(slot).get(&slot.index()).copied().unwrap_or(0) == want
            });
        if !pairs {
            return false;
        }
        // `frontend` must say whether this is the front end (0x439DD9…0x439DED)
        if let Some(f) = sec.get_atol("frontend")
            && (f != 0) != self.front_end
        {
            return false;
        }
        // in a race, `night` must match the track (0x439DF8…0x439E07)
        if !self.front_end
            && let Some(n) = sec.get_atol("night")
            && (n != 0) != self.night
        {
            return false;
        }
        // `testdrive` (0x439E75…0x439EC1): on `skidpad` it must equal `[0x6573E8] == 9` (a
        // Factory Driver mission); elsewhere `testdrive = 1` rules the entry out (`cmp ebp, 1`),
        // any other value passes. Until 2026-09-25 skidpad's own rule was not carried.
        match (sec.get_atol("testdrive"), self.skidpad) {
            (None, _) => true,
            (Some(t), Some(mission)) => t == i64::from(mission),
            (Some(t), None) => t != 1,
        }
    }
    /// The render overlay `R3DCar` slot 19 lays over the `.tpg` style at model load
    /// (0x43AEA5…0x43AF6B). It is not a separate mechanism — it writes the **same** array, so
    /// these are style slots:
    ///
    /// | slot | `Base+68` | what it selects |
    /// |---|---|---|
    /// | 9 | 0x09 | `DriverBody1…10` |
    /// | 43 | 0x2B | `LeftArm`, `RightArm`, `Legs` — four variants |
    /// | 56 | 0x38 | `LeftHand`, `RightHand` — two |
    ///
    /// ```text
    /// 0x43AEAB  slot9  = 0x5CD5C4[.DRIVER]               ; {2,3,4,5,10,8,9,7,1}
    /// 0x43AED4  car+0x52C & 0x10   -> slot9 = 0, done    ; no driver at all
    /// 0x43AEEA  detail >= 8        -> slot9 = 1, slot43 = 1, slot56 = 1 (0x43AEFB jumps to the shared store 0x43AF6B with eax = 1)
    /// 0x43AF0B  GameType 9, detail >= 4 -> 6, 3, 1       ; a factory-driver mission
    /// 0x43AF2B  GameType 9, else        -> 1, 1, 2
    /// 0x43AF51  otherwise -> slot43 = 2·(detail/4) + 2, slot56 = detail/4 + 1
    /// ```
    ///
    /// `detail` is `.DRIVER`, `rand() & 7` from the race set-up — a pick among the bodies, not a
    /// level of detail. The `>= 8` arm is the player's with the profile picture 8 or 9: the player's
    /// `.DRIVER` is the profile's picture (`DriverSeat`), 8 being the default a profile made without
    /// choosing one keeps. *(Until 2026-12-11 the port read this arm as leaving slot 56 alone, so the
    /// hands of a model whose style sets no slot 56, the 996 among them, were not drawn: GitHub #20.)* *(Until
    /// 2026-09-25 the port read it as a detail level and always took that arm, so every driver was
    /// `DriverBody1`.)* The front-end branch (0x43B003) makes none of these writes.
    /// Slot 19's roof line in a race (`[0x65B928] == 0`, 0x43AE7A…0x43AE9F): `slot41 = 2·slot37`,
    /// one less when the car's `.CABRIODOWN` option `[carinfo+0x50C]` (id 0x24B) is **0**, and
    /// then `slot37 = 0`. With slot 41's pairs (`CabrioDown` 1 / `CabrioUp` 2, …) a 0 picks the
    /// odd article of the family. A car with no roof family ends on 41 = −1 or 0, which no
    /// article carries.
    /// Slot 19's tail, **0x43B0B7…0x43B0DC**, in both branches: every one of the 120 dwords of
    /// `carinfo+0x32C` that is not negative replaces the style's own — the geometry slots 0…59
    /// and the texture slots 60…119, after every write slot 19 made. The port's array holds only
    /// what the parts wrote; the rest is taken as −1 (what the launch leaves there is not read).
    pub fn apply_overlay(&mut self, swaps: &[[i16; 3]]) {
        for &[group, slot, value] in swaps {
            if value < 0 || !(0..60).contains(&slot) {
                continue;
            }
            match group {
                0 => {
                    self.geometry.insert(slot as u32, value as u32);
                }
                1 => {
                    self.texture.insert(slot as u32, value as u32);
                }
                _ => {}
            }
        }
    }

    pub fn apply_race_roof(&mut self, cabrio_down: u32) {
        let family = self.geometry.get(&37).copied().unwrap_or(0);
        let v = (2 * family).wrapping_sub(u32::from(cabrio_down == 0));
        self.geometry.insert(41, v);
        self.geometry.insert(37, 0);
    }

    pub fn apply_driver_detail(&mut self, detail: u32, no_driver: bool, factory_driver: bool) {
        if no_driver {
            self.geometry.insert(9, 0);
            return;
        }
        if detail >= 8 {
            // 0x43AEEA…0x43AEFB, then the shared store 0x43AF6B: slot 56 = eax = 1
            self.geometry.insert(9, 1);
            self.geometry.insert(43, 1);
            self.geometry.insert(56, 1);
            return;
        }
        if factory_driver {
            let (b, l, h) = if detail >= 4 { (6, 3, 1) } else { (1, 1, 2) };
            self.geometry.insert(9, b);
            self.geometry.insert(43, l);
            self.geometry.insert(56, h);
            return;
        }
        const DRIVER_BY_DETAIL: [u32; 9] = [2, 3, 4, 5, 10, 8, 9, 7, 1];
        self.geometry.insert(9, DRIVER_BY_DETAIL[detail.min(8) as usize]);
        self.geometry.insert(43, 2 * (detail / 4) + 2);
        self.geometry.insert(56, detail / 4 + 1);
    }

    /// Whether an article of `Base+68` type id and `+69` variant is shown.
    ///
    /// **Type 0 is not a wildcard.** `applyStyle` 0x437B00 `memset`s the whole 120-dword array at
    /// `car+0x56C` to zero (0x437B1B, `push 0x1E0`) before it reads the `[styleN]` section, so an
    /// unnamed slot — slot 0 included — holds 0, and the loader's test `carinfo[0x56C + 4·type]
    /// == variant` (0x4420B9) fails for a type-0 article whose variant is not 0. This used to
    /// short-circuit `type_id == 0` to *true*, which drew `DecalHood1` — type 0, variant **1** —
    /// on top of `DecalHood`, type 0 variant 0, at the same pivot. Both exist on the 993, the GT2
    /// and the two 993 police cars, no `[styleN]` on any of them sets slot 0, and across all 44
    /// shipped models and every style this correction drops that one article and nothing else.
    pub fn article_enabled(&self, type_id: u8, variant: u8) -> bool {
        self.geometry.get(&(type_id as u32)).copied().unwrap_or(0) == variant as u32
    }
}

/// The `.tpg` `[header]` key `noroof`: `RCar::load` reads it at **0x441CAD** through the ini's
/// flag getter 0x523B00 (`atol` of the value via 0x523AD0, default 0, then `!= 0`) and stores the
/// byte at `R3DCar+0x2BC` (0x441CD3), between `drivercamrot` and `hoodextent`. Of the shipped
/// models only `550.tpg` sets it (`noroof=1`, the 550 Spyder). Its one reader is 0x443EE0, the
/// player's "open car" test of the audio (`nfs_game::camera::car_is_open`).
pub fn tpg_no_roof(tpg: &Ini) -> bool {
    tpg.section("header").and_then(|h| h.get_atol("noroof")).is_some_and(|v| v as i32 != 0)
}

#[derive(Debug)]
pub struct CarAssets {
    /// Model name, e.g. `993` (matches `CarModel/<model>.crp`).
    pub model: String,
    pub crp_data: Vec<u8>,
    pub crp: Crp,
    /// Shared (`Arc`): a model with one pack only uses it for both, and clones of the assets do not copy the pixels.
    pub textures_day: Arc<[TextureImage]>,
    pub textures_night: Arc<[TextureImage]>,
    pub tpg: Ini,
    /// Which **body style** of this model the car is, **0-based** — `nfs5.car +0x1C0`
    /// (`fedata::CarCatalogEntry::variant`). `Car_init` copies it out of the car-info record at
    /// `+0x328` into `car+0x568` (0x410F5C…0x410F62) and `applyStyle` 0x437B00 looks up
    /// `"style%d"` with it **plus one** (0x437B33 `inc esi`). The `drivercamposstyle<N>` keys use
    /// the raw 0-based number instead — `550.tpg` has a `drivercamposstyle0`.
    ///
    /// Zero until somebody sets it, which is the right default: `style1` is what a model with one
    /// style has.
    pub style_index: usize,
    /// The catalogue record's convertible flag `nfs5.car +0x1BF` (see [`Self::with_style`]).
    pub cabrio: bool,
    /// A front-end room model (`FEData/Models`, `RE/notes/frontend-3d.md` §9) rather than a car.
    /// The original builds a room with the car's own class — `FE3DRoom`'s constructor 0x4E9ED0
    /// hands the name to the front end's car object 0x4D1160 (first argument 2), whose model is
    /// 0x437920, `R3DCar` — so its `.tpg` pages (565 and 4444 only) are built the way a car's are
    /// and it is drawn by `R3DCarLOD::draw` 0x43C830 with a car's states: `GREATER 10`, depth
    /// writes, the `Rs` cull, the `Base+70` order. The one thing the flag changes in the port is
    /// the `Rs` block's blending: a room's materials take its blend flag and pair (pair 1,
    /// `SRCALPHA` / `ONE`, for the light pools and cones), where the cars keep the port's rule.
    /// *(Until 2026-09-25 this was an approximation that kept the rooms off the car's states, with
    /// their page formats and draw class not read.)*
    pub front_end_room: bool,
    /// `carinfo+0x32C`, the style overlay a race car's installed parts write: `{group, slot,
    /// value}` from each part's `+0x8E` swaps (0x49C5F7…0x49C635), group 0 a geometry slot and 1 a
    /// texture slot (`slot + 60` in the 120-dword array)
    pub style_overlay: Vec<[i16; 3]>,
    /// `.TINYCAR` (`carinfo+0x518`), which slot 19's tail copies into style slot 58 (0x43B0E5)
    pub tiny: bool,
    /// The car-info strings the page builder writes into `license` / `racedecal` entries —
    /// `None` leaves those entries' texels as they are (`car-model.md` §5.3).
    pub page_text: Option<PageText>,
    /// What slot 19's race branch keys the driver's articles on ([`CarStyle::apply_driver_detail`])
    pub driver: DriverSeat,
    /// The directory the model's files were read from ([`Self::load_in`]); for [`Self::recipe`]
    pub dir: PathBuf,
}

/// ENHANCEMENT ENH-LIVETEX: what it takes to read a [`CarAssets`] again from disk exactly as it was set up: the directory, the model and every
/// plain field a caller wrote after [`CarAssets::load_in`]. A loaded car keeps one (a few hundred bytes, not the decoded textures), so a
/// live change of the HD textures / rounded parts can build the car's twins later.
#[derive(Debug, Clone)]
pub struct CarRecipe {
    dir: PathBuf,
    model: String,
    style_index: usize,
    cabrio: bool,
    front_end_room: bool,
    style_overlay: Vec<[i16; 3]>,
    tiny: bool,
    page_text: Option<PageText>,
    driver: DriverSeat,
}

impl CarRecipe {
    /// The model's name.
    pub fn model(&self) -> &str {
        &self.model
    }

    /// The car's files read again with the fields of the original set-up.
    pub fn load(&self) -> Result<CarAssets, AssetError> {
        let mut a = CarAssets::load_in(&self.dir, &self.model)?;
        a.style_index = self.style_index;
        a.cabrio = self.cabrio;
        a.front_end_room = self.front_end_room;
        a.style_overlay = self.style_overlay.clone();
        a.tiny = self.tiny;
        a.page_text = self.page_text.clone();
        a.driver = self.driver;
        Ok(a)
    }
}

/// The inputs of slot 19's driver writes (0x43AEA5…0x43AF6B): car-info `+0x150` **`.DRIVER`**
/// (registry id 0x23D), which the front end's per-car race set-up 0x4EEDA0 sets to `rand() & 7`
/// (0x4EEDAC…0x4EEDE2) for every car it launches but the player's, which gets the profile's picture
/// `[0x5DB748]` (kind 1, 0x4EEDBD → 0x5024E0; 0…9, 8 with no profile) — the draw is still made;
/// `car+0x52C & 0x10`, a traffic car (0x43AECA),
/// which gets no driver; and `FEGAME_TYPE [0x6573E8] == 9`, a Factory Driver mission (0x43AEFD).
/// And the seat beside it: car-info `+0x520` **`.PASSENGER`** (id 0x24C), which the same branch copies
/// into style slot 59 for every car, traffic included (0x43AEC4…0x43AECC, before the traffic test).
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct DriverSeat {
    pub driver: u32,
    pub no_driver: bool,
    pub factory_driver: bool,
    /// `.PASSENGER` `carinfo+0x520`: only the player's car in a Factory Driver mission gets one, the
    /// mission record's `+0x2A` (0x4EEF39…0x4EEF5A); 0 for every other car (the launch clears the block).
    pub passenger: u32,
}

/// The model `RCar::load` falls back to when a car's `.crp` cannot be read (`"%seden2"` 0x5CDC28).
/// A traffic model with parts on LODs 1…3 only: as a racer its box is LOD 5's (0x445090), which is empty,
/// so the LOD pick 0x439F90 culls it and nothing of the car is drawn — in the original too
/// (`RE/notes/car-model.md` §13.4).
pub const FALLBACK_MODEL: &str = "eden2";

/// What the front end's 3D car widget shows when the car's `<model>.crp` is not in `CarModel`: the
/// car under a dust sheet, `postship` (the name literal 0x5D7BAC, chosen at 0x4C004E when the
/// existence probe 0x4F09C0 answers no). The race has no such probe and falls back to
/// [`FALLBACK_MODEL`] (`RE/notes/car-model.md` §13.6).
pub const FE_MISSING_MODEL: &str = "postship";

impl CarAssets {
    /// The probe 0x4F09C0 runs for the front end's 3D car widget: `%s%s.crp` (0x5DA754) with
    /// `[0x65B300]` (`gamedata\carmodel\`) and the record's model name (`+0x7F`), asked of the file
    /// test 0x59DC30. True when the file is there (a file that is there but does not read is not
    /// caught by it).
    pub fn crp_present(paths: &GamePaths, model: &str) -> bool {
        Self::crp_path(&paths.car_model_dir(), model).is_some()
    }

    /// `<model>.crp` in `dir` (the name's case as the file system has it), `None` when it is not there.
    fn crp_path(dir: &Path, model: &str) -> Option<std::path::PathBuf> {
        GamePaths::find_file(dir, &format!("{model}.crp"))
    }

    /// The model the front end's 3D car widget loads for a car named `model`: the car itself, or
    /// [`FE_MISSING_MODEL`] when its `.crp` is absent (0x4C0029…0x4C0066).
    pub fn fe_widget_model<'a>(paths: &GamePaths, model: &'a str) -> &'a str {
        if Self::crp_present(paths, model) { model } else { FE_MISSING_MODEL }
    }

    /// A car model from `GameData/CarModel`. When its `.crp` cannot be read, the original's
    /// `RCar::load` (0x441A10) loads `eden2` instead: the bundle load 0x440050 returns null, and
    /// 0x442358…0x4423B1 formats `"%seden2"` (0x5CDC28) with `[0x65B300]` (`gamedata\carmodel\`)
    /// and, unless that is the name it was given, calls its own load (vtable slot 1) with it. A
    /// `.crp` that reads but holds a broken table is not caught there (the original would read
    /// past it), so that stays an error.
    pub fn load(paths: &GamePaths, model: &str) -> Result<Self, AssetError> {
        let dir = paths.car_model_dir();
        match Self::load_in(&dir, model) {
            Err(e @ (AssetError::MissingFile { .. } | AssetError::Io { .. })) if !model.eq_ignore_ascii_case(FALLBACK_MODEL) && Self::crp_unreadable(&dir, model) => {
                tracing::warn!(model, error = %e, "car model .crp unreadable; loading eden2 as the original does (0x442358)");
                Self::load_in(&dir, FALLBACK_MODEL)
            }
            r => r,
        }
    }

    /// Whether `<model>.crp` is missing or cannot be read — the case 0x440050 returns null for.
    fn crp_unreadable(dir: &Path, model: &str) -> bool {
        Self::crp_path(dir, model).is_none_or(|p| std::fs::read(p).is_err())
    }

    /// The same model files from any directory. The front end's 3D rooms are `Car`-kind `.crp`s in
    /// `FEData/Models` (`garage`, `dealer2a…c`, `factory`, `victory`, `trackwall`, `track`) that
    /// carry their textures inside the `.crp` and ship **no** `D.fsh` / `L.fsh` beside them, so the
    /// two external packs are optional here (`RE/notes/frontend-3d.md` §1).
    pub fn load_in(dir: &Path, model: &str) -> Result<Self, AssetError> {
        let dir = dir.to_path_buf();
        let dir_kept = dir.clone();
        let file = |suffix: &str| -> Result<PathBuf, AssetError> {
            let n = format!("{model}{suffix}");
            GamePaths::find_file(&dir, &n).ok_or_else(|| AssetError::MissingFile { dir: dir.clone(), name: n })
        };
        let crp_path = file(".crp")?;
        let crp_data = read_pack(&crp_path)?;
        let crp = Crp::parse(&crp_data).map_err(fmt_err(&crp_path))?;
        let pack = |suffix: &str| -> Result<Vec<TextureImage>, AssetError> {
            let p = file(suffix)?;
            let d = read_pack(&p)?;
            decode_pack(&p, &d)
        };
        // 0x43786B formats `%s.tpg` and hands it to the ini object's load 0x5239B0, which leaves
        // the object empty when the file is not there (0x5239F9 `je 0x523A2A`): every key then
        // reads its default, and the model still loads
        let tpg = match file(".tpg") {
            Ok(p) => Ini::parse(&String::from_utf8_lossy(&read(&p)?)),
            Err(_) => {
                tracing::warn!(model, "no .tpg beside the model; its keys read their defaults (0x5239F9)");
                Ini::default()
            }
        };
        // A few traffic cars ship only one texture pack (the Tbus `eas3` has `eas3L.fsh` and no
        // `eas3D.fsh`), so each set falls back to the other rather than failing the whole car.
        let (day, night) = (pack("D.fsh"), pack("L.fsh"));
        let (textures_day, textures_night) = match (day, night) {
            (Ok(d), Ok(n)) => (Arc::from(d), Arc::from(n)),
            (Ok(d), Err(_)) => {
                let d: Arc<[TextureImage]> = Arc::from(d);
                (d.clone(), d)
            }
            (Err(_), Ok(n)) => {
                let n: Arc<[TextureImage]> = Arc::from(n);
                (n.clone(), n)
            }
            // a model whose textures are all embedded in the `.crp` has neither pack
            (Err(_), Err(_)) => (Arc::from(Vec::new()), Arc::from(Vec::new())),
        };
        Ok(Self {
            model: model.to_string(),
            crp_data,
            crp,
            textures_day,
            textures_night,
            tpg,
            style_index: 0,
            cabrio: false,
            front_end_room: false,
            page_text: None,
            style_overlay: Vec::new(),
            tiny: false,
            driver: DriverSeat::default(),
            dir: dir_kept,
        })
    }

    /// ENHANCEMENT ENH-LIVETEX: the recipe to read this car again ([`CarRecipe`]).
    pub fn recipe(&self) -> CarRecipe {
        CarRecipe {
            dir: self.dir.clone(),
            model: self.model.clone(),
            style_index: self.style_index,
            cabrio: self.cabrio,
            front_end_room: self.front_end_room,
            style_overlay: self.style_overlay.clone(),
            tiny: self.tiny,
            page_text: self.page_text.clone(),
            driver: self.driver,
        }
    }

    /// Set the body style from a catalogue entry's `nfs5.car +0x1C0`, clamping a negative one to
    /// style 1 the way an unset `car+0x568` would.
    pub fn with_style(mut self, variant: i16) -> Self {
        self.style_index = variant.max(0) as usize;
        self
    }

    /// Carry the installed parts' geometry swaps (`Part::geometry_swaps`).
    pub fn with_style_overlay(mut self, swaps: Vec<[i16; 3]>) -> Self {
        self.style_overlay = swaps;
        self
    }

    /// Carry the catalogue record's convertible flag `+0x1BF`.
    pub fn with_cabrio(mut self, cabrio: bool) -> Self {
        self.cabrio = cabrio;
        self
    }

    /// The `.tpg` `[header]` `noroof` flag ([`tpg_no_roof`]), `R3DCar+0x2BC`.
    pub fn no_roof(&self) -> bool {
        tpg_no_roof(&self.tpg)
    }

    /// Build the texture pages the car materials index (`RE/notes/car-model.md` §2.2, CONFIRMED):
    /// each embedded `sf#k` SHPI corresponds to `.tpg` `file(k+1)`; `[file(k+1).details] tpage=N`
    /// selects the page (1-based) — a page with `sourcetpage=M` is built again from page M's file —
    /// and entries are blitted at the signed 12-bit `(misc[2], misc[3])` ([`sign12`]), a `mirror=1` file's twice
    /// (the second at `mirroroffsetx/y`), each copy followed by its text (0x444880); `global=K`
    /// files come from `CarModel/{Shadow,INTGLASS,Suit,Head,Cabrio}.fsh`.
    /// Alternates (`[fileN.<entry>]` with `typeK != 0`, `frontend=1`) are skipped (coupe defaults).
    /// Paint: greyscale body texels with alpha in the tint slots get `tint × grey` (§5), `tint` the
    /// 18-slot table `Paint::tint_table` builds as 0x443DB0 does (§5.0a).
    pub fn build_pages(&self, paths: &GamePaths, paint: impl Into<Paint>, style: &CarStyle) -> Result<Vec<TexturePage>, AssetError> {
        Ok(self.build_pages_hd(paths, paint, style, None)?.0)
    }

    /// [`Self::build_pages`] and, with `hd` (ENHANCEMENT E41: the HD pack, only when the switch is on), the HD
    /// twin of every page that got at least one pack image: `scale x` the page's size, built by the same walk in
    /// the same order — each entry the pack has an image for is blitted at `scale x` with the paint-slot rule
    /// ([`tint_texel`]) on the HD texels, every other entry (and the page text, drawn at the original size) is the
    /// finished original page's region enlarged by nearest, so the silhouettes of what has no HD image stay the
    /// original's. What the HD texels do not keep of the original's writer: the colour truncation to 5 / 6 / 4 bits
    /// of the 1555 / 565 / 4444 page formats (the point of HD is the smooth colour), and a 565 page's untinted
    /// palette entries (the original writes nothing there). What they keep: the alpha rule of the page's format
    /// (1555 one bit — alpha > 0 after the policy of `hdpack::AlphaPolicy`; 565 opaque; 4444 and 32 as they are).
    /// The slot is `None` for a page without HD. `None` for `hd` is exactly the original's build.
    pub fn build_pages_hd(&self, paths: &GamePaths, paint: impl Into<Paint>, style: &CarStyle, hd: Option<&crate::hdpack::HdPack>) -> Result<(Vec<TexturePage>, Vec<Option<TexturePage>>), AssetError> {
        let paint: Paint = paint.into();
        let mut tints = paint.tint_table(paths);
        // 0x443E6B…0x443ECA (the tail of 0x443DB0): `style<carinfo+0x568 + 1>` with `stripe` set puts
        // stripe 1 into slot 6 after the fill (the RS's «Carrera» side stripe and wheels)
        if style.stripe {
            tints[6] = paint.stripe1;
        }
        let crp_path = paths.car_model_dir().join(format!("{}.crp", self.model));
        let hdr = self.tpg.section("header");
        let numfiles = hdr.and_then(|h| h.get_i64("numfiles")).unwrap_or(0) as usize;
        let numpages = hdr.and_then(|h| h.get_i64("numtpages")).unwrap_or(0) as usize;
        let mut pages: Vec<TexturePage> = (1..=numpages)
            .map(|n| {
                let d = self.tpg.section(&format!("tpage{n}.details"));
                let w = d.and_then(|d| d.get_i64("width")).unwrap_or(256) as u32;
                let h = d.and_then(|d| d.get_i64("height")).unwrap_or(256) as u32;
                let is_window = d.and_then(|d| d.get_i64("window")).unwrap_or(0) == 1;
                let bpp = d.and_then(|d| d.get_i64("bpp")).unwrap_or(page_bpp::ARGB1555);
                TexturePage { width: w, height: h, rgba: vec![0; (w * h * 4) as usize], is_window, is_alpha: false, bpp }
            })
            .collect();
        // ENHANCEMENT E41: the HD twins, only when a pack is given and holds something for this car or the shared packs
        let mut hd_state = hd
            .filter(|p| p.has_dir(&format!("car/{}", crate::hdpack::safe(&self.model))) || p.has_dir("carglobal"))
            .map(|p| HdPages::new(p, &pages));
        let embedded = self.crp.embedded_texture_files(&self.crp_data).map_err(fmt_err(&crp_path))?;
        let sf_indices: Vec<u16> = self.crp.material_entries.iter().filter(|e| e.is_part(nfs_formats::crp::tags::SF)).map(|e| e.part_index()).collect();
        // each global file is found, read and unpacked once, by the first page that names it
        // (`Some(None)`: looked for, not there)
        let car_dir = paths.car_model_dir();
        let mut globals: [Option<Option<Vec<u8>>>; 5] = Default::default();
        // 0x442EC5…0x442F09: each page's file — the last `[file<n>.details]` naming it as its
        // `tpage` (one byte per page, the file's 0-based number)
        let mut page_file: Vec<Option<usize>> = vec![None; numpages];
        for file_no in 1..=numfiles {
            let t = self.tpg.section(&format!("file{file_no}.details")).and_then(|d| d.get_i64("tpage")).unwrap_or(0);
            if t >= 1 && t as usize <= numpages {
                page_file[t as usize - 1] = Some(file_no);
            }
        }
        // 0x442F22…0x44303D: every page in turn, built by the car's slot +0x28 (0x443F60) from its
        // file; a page whose `sourcetpage` (default itself, 0x442F73) names another takes that
        // page's file (0x442F83…0x442F8E) and is built from it in full — so the second body page
        // (`[tpage2] sourcetpage=1`) is page 1 built again, text and all. `mirrortpage`,
        // `offsetx` and `offsety` are not keys the exe reads (no such strings; every shipped value
        // of the two offsets is 0). *(Until 2026-09-25 the port blitted a `mirror = 1` file's
        // entries into the page its own page's `mirrortpage` named, and nothing else there.)*
        for page_no in 1..=numpages {
            let page_details = self.tpg.section(&format!("tpage{page_no}.details"));
            let src = page_details.and_then(|d| d.get_i64("sourcetpage")).unwrap_or(page_no as i64);
            if src != page_no as i64 && src >= 1 && src as usize <= numpages {
                page_file[page_no - 1] = page_file[src as usize - 1];
            }
            // a page no file names (none shipped within `numtpages`) would read an unset byte
            let Some(file_no) = page_file[page_no - 1] else { continue };
            let Some(det) = self.tpg.section(&format!("file{file_no}.details")) else { continue };
            // 0x443F97…0x443FD2: `mirror` (default 0) and its two offsets
            let mirror = det.get_i64("mirror").unwrap_or(0) != 0;
            let page_fmt = page_details.and_then(|d| d.get_i64("bpp")).unwrap_or(page_bpp::ARGB1555);
            let file_tint = det.get_i64("tint").unwrap_or(1) != 0;
            let (moffx, moffy) = (det.get_i64("mirroroffsetx").unwrap_or(0), det.get_i64("mirroroffsety").unwrap_or(0));
            // ENHANCEMENT E41: which pack the entries' keys name (`hdpack` docs)
            let global_pack = det.get_i64("global").and_then(GlobalPack::from_key);
            // source SHPI bytes
            let data: &[u8] = if let Some(g) = det.get_i64("global") {
                let Some(pack) = GlobalPack::from_key(g) else { continue };
                if pack.keeps_alpha() {
                    pages[page_no - 1].is_alpha = true;
                }
                let slot = &mut globals[pack as usize - 1];
                if slot.is_none() {
                    *slot = Some(match GamePaths::find_file(&car_dir, pack.file_name()) {
                        Some(p) => Some(read_pack(&p)?),
                        None => None,
                    });
                }
                let Some(Some(d)) = &*slot else { continue };
                d
            } else {
                // embedded: sf#k with k = file_no - 1 (or by position when indices are sequential)
                match sf_indices.iter().position(|&i| i as usize + 1 == file_no) {
                    Some(k) => embedded[k],
                    None => continue,
                }
            };
            let fsh = match Fsh::parse(data) {
                Ok(f) => f,
                Err(e) => return Err(AssetError::Format { path: crp_path.clone(), source: e }),
            };
            for (ei, entry) in fsh.entries.iter().enumerate() {
                let ename = entry.name.trim_end().to_string();
                if let Some(sec) = self.tpg.section(&format!("file{file_no}.{ename}"))
                    && !style.entry_enabled(sec)
                {
                    continue;
                }
                let b = &entry.blocks[0];
                let Some(fmt) = nfs_formats::fsh::PixelFormat::from_code(b.format_code()) else { continue };
                // the place: 0x444255…0x44427E (the palette path; the other paths and the text 0x4449FA…0x444A10 alike)
                // take the block's dword `+0xC` as two signed 12-bit fields, `x = (d << 20) sar 20`, `y = (d << 4) sar 20`,
                // so a field of 0xFFF is -1 and the entry lands one texel over the page's edge, clipped. `eas3`'s front
                // (`fro `, 64x48 at y 0xFFFF) and `eas2`'s `top ` / `whe ` (x 0xFFF) are placed so. *(Until 2026-12-09 the
                // port took the fields unsigned: those entries went 4095 texels off the page, which kept its empty corner
                // there, and the alpha test cut the faces mapped onto it: the Tbus without its front, issue #16.)*
                let (x, y) = (sign12(b.misc[2]), sign12(b.misc[3]));
                // The tint flag `bl` is the car object's vtable slot 12 (+0x30), called by the
                // builder at 0x444063 — and a race car is the same `R3DCar` as the front end's:
                // `Car_init` 0x410F1C and the front end's 0x4D1381 both construct it with 0x437920,
                // which runs the `R3DObject` constructor 0x4414C0 (vtable 0x5B37F0, whose slot 12
                // 0x444120 answers 0) and then stores its own vtable **0x5B3620** (0x43797A), whose
                // slot 12 is 0x439EE0. `Car_init` fills the tint table (0x443DB0, 0x410F6F) before
                // it calls the loader (slot 1 0x441A10, 0x410F81) that builds the pages, so a race
                // car's pages are built and painted exactly as the front end's (CONFIRMED).
                // 0x439EE0: `[file<n>.details] tint`, default 1 (0x439F19), replaced by the entry's
                // own `[file<n>.<name>] tint` when that section exists (0x439F69), default the
                // former. *(Until 2026-09-25 the port read slot 12 off the `R3DObject` vtable —
                // "`RCar` tints nothing in a race" — and kept a global file's entries untinted in a
                // race, painting the embedded ones as a labelled stand-in.)*
                //
                // Which path the builder (0x443F60, handed the page's `.tpg` `bpp` — default
                // 0x613 = 1555 at 0x442F5F — by 0x44300C) sends an entry down, by `bl` and its
                // source's depth (`BlitPath`): an 8-bit source through its palette (0x444130), a
                // 32-bit one texel by texel onto a 32-bit page (0x444494) or a 1555 one (0x444602);
                // anything else — a 4444 or 565 page's 32-bit source (the wheel shadows', the
                // front-end rooms'), a 24-bit one, and every untinted entry — straight or through
                // the software blitter (0x4447BA / 0x444843 → 0x53D570), untinted. No shipped
                // source is 16-bit. A 24-bit one (the traffic's `tdri`, the cops' `sire`, the
                // rooms') always takes the blitter — 0x444494 / 0x444602 / 0x4447BA all want a
                // source depth of 32 (0x537F90: 0x7F → 24) — which has no direct 888 → 16-bit
                // converter and so goes through 0x534D40: an 8888 copy made by 0x570A00 (`FF r g b`
                // from the file's `b g r`, alpha always 0xFF), then that copy through the 32-bit
                // converter of the page's format (0x570510 565, 0x570370 1555, 0x570540 4444), and
                // the result copied row by row (the mode's per-depth routine, 0x571847…0x571871).
                // So it is the 32-bit rule on an opaque texel, which is what `blit` does with the
                // decoded image (alpha 255) — CONFIRMED, `car-model.md` §5.4. *(Until 2026-09-25
                // this was an approximation, the second stage unread.)*
                // the entry's own section by its lower-cased name, looked up once for the tint
                // flag here and the page text below
                let lower_sec = self.tpg.section(&format!("file{file_no}.{}", ename.to_lowercase()));
                let bl = lower_sec.and_then(|s| s.get_i64("tint")).map_or(file_tint, |t| t != 0);
                let class = classify_entry(fmt, page_fmt, bl, lower_sec);
                let path = class.path;
                // the palette path reads its palette as 0x444130 does — the block 0x537FB0 finds,
                // taken as 255 raw dwords whatever its format — tints it, not the texels, and never
                // writes its last entry (`palette_path_texels`)
                let (w, h) = (b.width as u32, b.height as u32);
                let src = if path == BlitPath::Palette {
                    let (Some(ix), Some(pal)) = (indexed_texels(&fsh, data, ei), palette_path_palette(data, entry.offset as usize)) else { continue };
                    palette_path_texels(&pal, &ix, &tints)
                } else {
                    let Ok(img) = fsh.decode(data, ei) else { continue };
                    img.rgba
                };
                // 0x44407E: the first copy, offsets (0, 0); then 0x444880 draws the entry's text.
                // With `mirror` set, 0x4440BA blits the entry again into the same page at the
                // mirror offsets (the software blitter 0x444843 ignores them; the builder's own
                // paths, the 32-on-32 copy 0x4447BA among them, add them) and 0x4440CC draws the
                // text again — on the same surface, `ebx`, at the same place: 0x444880 takes
                // (page, entry, file, name) and no offsets.
                let text_page = self.page_text.as_ref().zip(lower_sec);
                let rect = (x, y, b.width as i64, b.height as i64);
                // ENHANCEMENT E41: this entry's pack image, read once for both copies. Not for an entry that carries
                // page text (the plate, the race number: drawn at the original size over the finished texels) nor for
                // a tinted palette entry on a 565 page (the original's writer leaves the page as it was there)
                let hd_img = hd_state.as_ref().and_then(|st| {
                    if (text_page.is_some() && class.has_text) || class.palette_on_565 {
                        return None;
                    }
                    let key = match global_pack {
                        Some(g) => crate::hdpack::key_car_global(g.stem(), &ename),
                        None => crate::hdpack::key_car(&self.model, file_no, &ename),
                    };
                    if !st.pack.has(&key) {
                        return None;
                    }
                    // the policy is taken from the UNTINTED decode (the palette path's `src` is already painted)
                    let orig = fsh.decode(data, ei).ok()?;
                    // a name that occurs again LATER in the same pack (`lit1` 42x11 then 32x16 in `eas8`): the exporter keeps the
                    // last one under the key (`hd_export`, "the last wins"), so an earlier entry takes the pack image only when
                    // it is the same picture as that last one — never another entry's image
                    let want = crate::hdpack::safe(&ename);
                    let last = fsh.entries.iter().enumerate().skip(ei + 1).filter(|(_, e)| crate::hdpack::safe(e.name.trim_end()) == want).map(|(j, _)| j).next_back();
                    // (an entry that does not decode was never exported either)
                    if let Some(later) = last.and_then(|j| fsh.decode(data, j).ok())
                        && ((later.width, later.height) != (orig.width, orig.height) || later.rgba != orig.rgba)
                    {
                        return None;
                    }
                    st.pack.load(&key, &orig.rgba, orig.width, orig.height)
                });
                let copies: &[(i64, i64)] = if mirror { &[(0, 0), (moffx, moffy)] } else { &[(0, 0)] };
                for &(ox, oy) in copies {
                    let soft = path == BlitPath::Blitter && !(page_fmt == page_bpp::ARGB8888 && fmt == nfs_formats::fsh::PixelFormat::Argb8888);
                    let (ox, oy) = if soft { (0, 0) } else { (ox, oy) };
                    let page = &mut pages[page_no - 1];
                    blit(page, &src, w, h, (x + ox, y + oy), path, &tints);
                    if let Some((text, sec)) = text_page {
                        draw_entry_text(page, paths, text, sec, rect, &paint);
                    }
                    if let Some(st) = hd_state.as_mut() {
                        st.place(page_no - 1, &pages[page_no - 1], x + ox, y + oy, w, h, hd_img.as_ref(), path, &tints);
                    }
                }
            }
        }
        let hd_pages = match hd_state {
            Some(st) => st.finish(&pages),
            None => vec![None; pages.len()],
        };
        Ok((pages, hd_pages))
    }

    /// **The `.ais` loader 0x49CA30**: `GameData/Simulation/AICarData/<family>.ais`, the name being the car-info
    /// record's `.AISPECNAME` (`carinfo+0x2A8`, 0x49CA45…0x49CA52 `"%s%s.ais"`) — an FE car's catalogue family
    /// (`nfs5.car` +0x115, e.g. `993T` for the 993 Turbo), `fe.txt`'s `car[i].aispecname` in an `fe = 0` race —
    /// and `default.ais` when that file does not open (0x49CA70…0x49CA7D `"%sdefault.ais"`). *(Until 2026-10-22
    /// the port keyed it on the model name, so a 993 Turbo drove on `993.ais` and a 930 on `default.ais`.)*
    pub fn load_ais(paths: &GamePaths, family: &str) -> Result<nfs_formats::ais::AiCarData, AssetError> {
        let dir = paths.game_data().join("Simulation").join("AICarData");
        for n in [format!("{family}.ais"), "default.ais".into()] {
            if let Some(p) = GamePaths::find_file(&dir, &n) {
                return nfs_formats::ais::AiCarData::parse(&read(&p)?).map_err(fmt_err(&p));
            }
        }
        Err(AssetError::MissingFile { dir, name: format!("{family}.ais") })
    }

    /// Load `GameData/Simulation/CarData/<variant>.sim`.
    /// A car's `.sim`, falling back to **`default.sim`** when the named one is not there.
    ///
    /// That fallback is the original's, not a convenience: 0x49C7B6 formats `"%s%s.sim"` and
    /// opens it, and when the handle comes back null (`test edi, edi; jne` at 0x49C7D4) it
    /// formats `"%sdefault.sim"` (0x49C7E0) and opens that instead. It matters for exactly one
    /// shipped car — the **'96 911 Carrera 4S Coupé (993)**, whose catalogue record names
    /// `993coupeS436` while the file on disk is `993coupe4S36.sim`. A typo in the data, and the
    /// only one of the 87 catalogue cars with a missing `.sim`; without the fallback, picking
    /// that car fails to start a race.
    pub fn load_sim(paths: &GamePaths, variant: &str) -> Result<CarSim, AssetError> {
        let dir = paths.car_data_dir();
        let named = GamePaths::find_file(&dir, &format!("{variant}.sim"));
        let p = match named {
            Some(p) => p,
            None => {
                tracing::warn!(variant, "no such .sim; falling back to default.sim (0x49C7D4)");
                let n = "default.sim".to_string();
                GamePaths::find_file(&dir, &n).ok_or_else(|| AssetError::MissingFile { dir: dir.clone(), name: n })?
            }
        };
        CarSim::parse(&read(&p)?).map_err(fmt_err(&p))
    }
}

/// ENHANCEMENT E41 (the exporter): one source texture of a car's pages — what `build_pages_hd` looks up in the pack.
#[derive(Debug, Clone)]
pub struct CarEntryInfo {
    /// the pack key (`hdpack::key_car` / `key_car_global`)
    pub key: String,
    /// where it lives: `CarModel/<model>.crp#sf<k>` (the embedded pack of `.tpg` file k) or `CarModel/<file>.fsh`
    pub container: String,
    pub entry: String,
    pub width: u32,
    pub height: u32,
    /// the SHPI pixel format (`PixelFormat`'s name)
    pub format: String,
    /// the base level, RGBA8, as decoded (a tinted entry's alpha is its paint-slot selector)
    pub rgba: Vec<u8>,
    /// the paint-slot rule (`tint_texel`) runs on its texels or its palette
    pub tinted: bool,
    /// the entry carries page text (`license` / `racedecal` / `flyer`): drawn at the original size, never replaced
    pub has_text: bool,
    /// the exporter puts it in the pack (no page text, not a tinted palette entry on a 565 page)
    pub hd_eligible: bool,
    /// the 1-based `.tpg` page the entry is blitted onto, and that page's `bpp`
    pub page: usize,
    pub page_bpp: i64,
    /// the page is a window / alpha-blended one
    pub blended_page: bool,
}

impl CarAssets {
    /// Every entry of every `.tpg` file of this car (the embedded `sf` packs and the global packs), in file
    /// order, with the classification the page builder gives it. Not filtered by the style: the superset.
    pub fn car_entries(&self, paths: &GamePaths) -> Result<Vec<CarEntryInfo>, AssetError> {
        let crp_path = paths.car_model_dir().join(format!("{}.crp", self.model));
        let hdr = self.tpg.section("header");
        let numfiles = hdr.and_then(|h| h.get_i64("numfiles")).unwrap_or(0) as usize;
        let embedded = self.crp.embedded_texture_files(&self.crp_data).map_err(fmt_err(&crp_path))?;
        let sf_indices: Vec<u16> = self.crp.material_entries.iter().filter(|e| e.is_part(b"sf")).map(|e| e.part_index()).collect();
        let mut out = Vec::new();
        for file_no in 1..=numfiles {
            let Some(det) = self.tpg.section(&format!("file{file_no}.details")) else { continue };
            let tpage = det.get_i64("tpage").unwrap_or(0);
            let page_d = self.tpg.section(&format!("tpage{tpage}.details"));
            let page_bpp = page_d.and_then(|d| d.get_i64("bpp")).unwrap_or(1555);
            let blended_page = page_d.and_then(|d| d.get_i64("window")).unwrap_or(0) == 1;
            let owned: Vec<u8>;
            let (data, global_pack, container): (&[u8], Option<GlobalPack>, String) = if let Some(g) = det.get_i64("global") {
                let Some(pack) = GlobalPack::from_key(g) else { continue };
                let name = pack.file_name();
                let Some(p) = GamePaths::find_file(&paths.car_model_dir(), name) else { continue };
                owned = refpack::maybe_decompress(&read(&p)?).map_err(fmt_err(&p))?.into_owned();
                (&owned, Some(pack), format!("CarModel/{name}"))
            } else {
                match sf_indices.iter().position(|&i| i as usize + 1 == file_no) {
                    Some(k) => (embedded[k], None, format!("CarModel/{}.crp#sf{k}", self.model)),
                    None => continue,
                }
            };
            let Ok(fsh) = Fsh::parse(data) else { continue };
            let file_tint = det.get_i64("tint").unwrap_or(1) != 0;
            for (ei, entry) in fsh.entries.iter().enumerate() {
                let ename = entry.name.trim_end().to_string();
                let b = &entry.blocks[0];
                let Some(fmt) = nfs_formats::fsh::PixelFormat::from_code(b.format_code()) else { continue };
                let sec = self.tpg.section(&format!("file{file_no}.{}", ename.to_lowercase()));
                let bl = sec.and_then(|s| s.get_i64("tint")).map_or(file_tint, |t| t != 0);
                // the page builder's own classification (`BlitPath::Palette` / `Texel` = tinted)
                let class = classify_entry(fmt, page_bpp, bl, sec);
                let Ok(img) = fsh.decode(data, ei) else { continue };
                let key = match global_pack {
                    Some(g) => crate::hdpack::key_car_global(g.stem(), &ename),
                    None => crate::hdpack::key_car(&self.model, file_no, &ename),
                };
                out.push(CarEntryInfo { key, container: container.clone(), entry: ename, width: img.width, height: img.height, format: format!("{fmt:?}"), rgba: img.rgba, tinted: class.tinted, has_text: class.has_text, hd_eligible: class.hd_eligible(), page: tpage.max(0) as usize, page_bpp, blended_page });
            }
        }
        Ok(out)
    }
}

/// ENHANCEMENT E41: the HD twins of a car's pages while `build_pages_hd` walks the entries (see there).
struct HdPages<'a> {
    pack: &'a crate::hdpack::HdPack,
    scale: u32,
    pages: Vec<TexturePage>,
    used: Vec<bool>,
}

impl<'a> HdPages<'a> {
    fn new(pack: &'a crate::hdpack::HdPack, originals: &[TexturePage]) -> Self {
        let scale = pack.scale();
        let pages = originals
            .iter()
            .map(|p| TexturePage { width: p.width * scale, height: p.height * scale, rgba: vec![0; (p.width * scale * p.height * scale * 4) as usize], is_window: p.is_window, is_alpha: p.is_alpha, bpp: p.bpp })
            .collect();
        Self { pack, scale, pages, used: vec![false; originals.len()] }
    }

    /// After the original's blit (and text) of an entry into `orig` at `(x, y)`, `w x h`: bring the HD page's
    /// rectangle in line. With an image: the HD texels (the paint-slot rule on them, the page format's alpha rule);
    /// without: the original page's texels there, enlarged by nearest.
    #[allow(clippy::too_many_arguments)]
    fn place(&mut self, pi: usize, orig: &TexturePage, x: i64, y: i64, w: u32, h: u32, img: Option<&crate::hdpack::HdImage>, path: BlitPath, tints: &[[u8; 3]; 18]) {
        let s = self.scale as i64;
        let hp = &mut self.pages[pi];
        let Some(img) = img else {
            for row in 0..h as i64 {
                let py = y + row;
                if py < 0 || py >= orig.height as i64 {
                    continue;
                }
                for col in 0..w as i64 {
                    let px = x + col;
                    if px < 0 || px >= orig.width as i64 {
                        continue;
                    }
                    let t = &orig.rgba[((py as u32 * orig.width + px as u32) * 4) as usize..][..4];
                    for dy in 0..s {
                        for dx in 0..s {
                            let o = ((((py * s + dy) as u32) * hp.width + (px * s + dx) as u32) * 4) as usize;
                            hp.rgba[o..o + 4].copy_from_slice(t);
                        }
                    }
                }
            }
            return;
        };
        self.used[pi] = true;
        let tinted = matches!(path, BlitPath::Texel | BlitPath::Palette);
        for row in 0..img.height as i64 {
            let py = y * s + row;
            if py < 0 || py >= hp.height as i64 {
                continue;
            }
            for col in 0..img.width as i64 {
                let px = x * s + col;
                if px < 0 || px >= hp.width as i64 {
                    continue;
                }
                let i = ((row as u32 * img.width + col as u32) * 4) as usize;
                let src = [img.rgba[i], img.rgba[i + 1], img.rgba[i + 2], img.rgba[i + 3]];
                let mut t = if tinted { tint_texel(src, tints) } else { src };
                t[3] = match hp.bpp {
                    565 => 255,
                    1555 => {
                        if t[3] > 0 {
                            255
                        } else {
                            0
                        }
                    }
                    _ => t[3],
                };
                let o = ((py as u32 * hp.width + px as u32) * 4) as usize;
                hp.rgba[o..o + 4].copy_from_slice(&t);
            }
        }
    }

    /// The pages that got an HD image, the others `None`.
    fn finish(self, originals: &[TexturePage]) -> Vec<Option<TexturePage>> {
        let mut out = Vec::with_capacity(self.pages.len());
        for (i, mut p) in self.pages.into_iter().enumerate() {
            // `is_alpha` is set while the walk goes
            p.is_alpha = originals[i].is_alpha;
            out.push(self.used[i].then_some(p));
        }
        out
    }
}

#[cfg(test)]
mod cache_page_tests {
    use super::*;

    /// 0x570540: `>> 4` per byte (truncation), read back as `x · 17`; only a 32-bit page is converted.
    #[test]
    fn a_32_bit_page_reaches_the_device_as_4444() {
        let mut p = TexturePage { width: 1, height: 1, rgba: vec![0x77, 0x6F, 0x10, 0x2C], is_window: false, is_alpha: true, bpp: page_bpp::ARGB8888 };
        assert_eq!(p.cache_rgba().as_ref(), [0x77, 0x66, 0x11, 0x22]);
        for bpp in [page_bpp::ARGB1555, page_bpp::ARGB4444] {
            p.bpp = bpp;
            assert_eq!(p.cache_rgba().as_ref(), [0x77, 0x6F, 0x10, 0x2C], "bpp {bpp}");
        }
        // a 565 page: 0x5702A0's 1555 (green low bit dropped, alpha 1)
        p.bpp = page_bpp::RGB565;
        p.rgba = vec![0x73, 0x6D, 0x10, 255];
        assert_eq!(p.cache_rgba().as_ref(), [0x73, 0x6B, 0x10, 255]);
    }
}

#[cfg(test)]
mod tpg_constant_tests {
    use super::*;

    /// The named `.tpg` values are the literals the page builder used to carry.
    #[test]
    fn page_formats_and_global_packs_keep_their_values() {
        assert_eq!([page_bpp::ARGB8888, page_bpp::ARGB1555, page_bpp::ARGB4444, page_bpp::RGB565], [32, 1555, 4444, 565]);
        for (key, file, alpha) in [(1, "Shadow.fsh", true), (2, "INTGLASS.FSH", true), (3, "Suit.fsh", false), (4, "Head.fsh", false), (5, "Cabrio.fsh", false)] {
            let pack = GlobalPack::from_key(key).unwrap();
            assert_eq!((pack as i64, pack.file_name(), pack.keeps_alpha()), (key, file, alpha));
        }
        assert!([i64::MIN, -1, 0, 6, 7, i64::MAX].into_iter().all(|k| GlobalPack::from_key(k).is_none()));
    }
}

#[cfg(test)]
mod race_page_tests {
    use super::*;

    /// A race car is the front end's `R3DCar` (0x437920 stores vtable 0x5B3620 over the
    /// `R3DObject` one), so its tint flag is 0x439EE0's in both: the 993's driver pages (10 suit,
    /// 11 head — global 8-bit files, no `frontend` / `night` / `testdrive` keys) come out the same.
    #[test]
    fn race_pages_are_painted_as_the_front_ends() {
        let Ok(paths) = GamePaths::locate() else { return };
        let Ok(car) = CarAssets::load(&paths, "993") else { return };
        let mut style = CarStyle::from_tpg(&car.tpg, 1);
        style.front_end = true;
        let fe = car.build_pages(&paths, [200, 0, 0], &style).unwrap();
        style.front_end = false;
        let race = car.build_pages(&paths, [200, 0, 0], &style).unwrap();
        for n in [10, 11] {
            assert!(fe[n - 1].rgba == race[n - 1].rgba, "page {n} differs between the front end and a race");
        }
    }
}

#[cfg(test)]
mod entry_tests {
    use super::*;

    /// 0x439E75…0x439EC1: on `skidpad` `testdrive` must equal "a Factory Driver mission";
    /// elsewhere only `testdrive = 1` rules an entry out.
    #[test]
    fn testdrive_follows_skidpad_and_the_game_type() {
        let ini = nfs_formats::ini::Ini::parse("[a]\ntestdrive=1\n[b]\ntestdrive=0\n[c]\nx=1\n");
        let (a, b, c) = (ini.section("a").unwrap(), ini.section("b").unwrap(), ini.section("c").unwrap());
        let mut st = CarStyle { front_end: false, ..Default::default() };
        // off skidpad
        assert!(!st.entry_enabled(a) && st.entry_enabled(b) && st.entry_enabled(c));
        // skidpad, a mission: the test-drive faces
        st.skidpad = Some(true);
        assert!(st.entry_enabled(a) && !st.entry_enabled(b) && st.entry_enabled(c));
        // skidpad, anything else
        st.skidpad = Some(false);
        assert!(!st.entry_enabled(a) && st.entry_enabled(b));
    }
}

#[cfg(test)]
mod damage_blend_tests;

#[cfg(test)]
mod wheel_channel_tests;

#[cfg(test)]
mod mirror_page_tests;

#[cfg(test)]
mod page_format_tests;

#[cfg(test)]
mod no_roof_tests;
