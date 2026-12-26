//! CRP containers (`.crp`): car models (`GameData/CarModel`), track geometry (`GameData/Track`)
//! and frontend rooms (`FEData/Models`).
//!
//! Status: container framing, article part runs, vertex/uv/normal/colour streams, primitive
//! records, LOD records and material → texture references are **CONFIRMED** (see
//! `RE/notes/crp-geometry.md`, validated by exporting every article of three files with zero
//! out-of-range indices). Fields whose meaning is unknown are exposed as `unknown_*`.
//!
//! Files on disk are usually RefPack-compressed; run [`crate::refpack::maybe_decompress`] first.
//!
//! ```text
//! +0   4 bytes  magic, stored byte-reversed: "karT" => "Trak", " raC" => "Car " — never read by
//!                the original (ZModeler writes "Car\0")
//! +4   u32 LE   (article_count << 5) | 26   — the header is itself a {tag,a,b,c} container entry:
//!                a>>5 = number of index-addressed children (articles), low bits = flags (CONFIRMED,
//!                loader 0x4876E0 / bundle API 0x59F4D0, see RE/notes/loaders.md)
//! +8   u32 LE   count of the remaining level entries incl. mt/sn/sf (alps 286 = 81 + 204 + 1)
//! +12  u32 LE   child table offset in 16-byte units: 1 in every shipped file (table at +16);
//!                ZModeler 1.07b files carry 0x3B, with 58 unused entries before the table
//! +16  table of 16-byte entries (entry i at file offset 16 + 16*i):
//!        [level entries]   4-char reversed tag: Arti, Desc, RMth, CmAn, SimD, SimT, "Vis ", BndP, Wndo
//!                          Arti: a = 26, b = part count, c = first part entry RELATIVE to this entry
//!                          others: a = (len << 8) | kind, c = data offset RELATIVE to this entry
//!        [materials]       2-char entries 'mt' (+ 'sn' texture file name on tracks, 'sf' embedded SHPI on cars)
//!        [article runs]    per Arti: Base, Name, then 2-char parts sorted by tag then index
//!        [data]            16-byte aligned blobs
//!      2-char part entry: u16 index | char[2] tag (reversed) | u32 a=(len<<8)|kind | u32 b=count | u32 rel_offset
//!      data = file[16 + 16*i + rel_offset .. + (a >> 8)]
//!      LOD: kind = 0x03 | lod<<3 ; vt/uv/df.index = lod ; pr.index = lod<<12 | n
//! ```

use crate::bytes::{get_u32, read_f32, read_i32, read_u32};
use crate::{f32_le, u16_le, u32_le, FormatError};

/// The tags of the table entries (see the layout above): four characters for the level entries,
/// two for the parts; the file stores them reversed and the parser reads them back in order.
pub mod tags {
    // level entries
    pub const TRAK: &[u8; 4] = b"Trak";
    pub const CAR: &[u8; 4] = b"Car ";
    pub const ARTI: &[u8; 4] = b"Arti";
    pub const RMTH: &[u8; 4] = b"RMth";
    pub const ANQT: &[u8; 4] = b"Anqt";
    pub const BASE: &[u8; 4] = b"Base";
    pub const NAME: &[u8; 4] = b"Name";
    pub const BNDP: &[u8; 4] = b"BndP";
    pub const WNDO: &[u8; 4] = b"Wndo";
    // parts: materials
    pub const MT: &[u8; 2] = b"mt";
    pub const SN: &[u8; 2] = b"sn";
    pub const SF: &[u8; 2] = b"sf";
    // parts: articles
    pub const TR: &[u8; 2] = b"tr";
    pub const PR: &[u8; 2] = b"pr";
    pub const DZ: &[u8; 2] = b"dz";
    /// the `pr` record's four vertex streams
    pub const VT: &[u8; 2] = b"vt";
    pub const NM: &[u8; 2] = b"nm";
    pub const UV: &[u8; 2] = b"uv";
    pub const DF: &[u8; 2] = b"df";
    pub const PLANE: &[u8; 2] = b"$n";
    /// a `pr` record's index-array tags, as read back after the reversal (`vI` / `uI` in the file)
    pub const IV: &[u8; 2] = b"Iv";
    pub const IU: &[u8; 2] = b"Iu";
}

/// `StreamDesc::kind`: which of a primitive's four vertex streams a descriptor windows.
pub mod stream_kind {
    pub const VT: u16 = 0;
    pub const NM: u16 = 1;
    pub const UV: u16 = 2;
    pub const DF: u16 = 3;
    /// `$n`, a plane per triangle (cars only, `RE/notes/car-model.md` §4.1)
    pub const PLANE: u16 = 0x246E;
}

/// `StreamDesc::slot` of a descriptor that names no stream.
pub const NO_SLOT: u32 = 0xFFFF_FFFF;

/// `PrimitiveRecord::prim_type` / `Primitive::prim_type`: how the corner list reads.
pub mod prim_type {
    /// triangle strip
    pub const STRIP: u16 = 1;
    /// triangle list
    pub const LIST: u16 = 3;
    /// quad list ("sequential quads", `RE/notes/crp-geometry.md` §4)
    pub const QUADS: u16 = 4;
}

/// `RenderOp::class` codes of the render layers the port reads (the layer factory 0x449B70, jump
/// table 0x449F70; `RE/notes/lighting.md` §4, §5). `LayerState` is the factory 0x53F980's class 8.
pub mod layer_class {
    /// `LayerState` — the `Rs` render-state block
    pub const STATE: u32 = 8;
    /// `RCustomLayers::LayerUVAnimate`
    pub const UV_ANIMATE: u32 = 0x8001;
    /// `Headlights::LayerVertexLight`
    pub const VERTEX_LIGHT: u32 = 0x8002;
    /// `Headlights::LayerVertexLight_Opaque`
    pub const VERTEX_LIGHT_OPAQUE: u32 = 0x8003;
    /// `Headlights::LayerUVLight` (allocator 0x449C6D, constructor 0x453C60)
    pub const UV_LIGHT: u32 = 0x8004;
    /// `RCustomLayers::LayerAmbient`
    pub const AMBIENT: u32 = 0x8007;
    /// `Headlights::LayerVertexLight_Ambient`
    pub const VERTEX_LIGHT_AMBIENT: u32 = 0x8011;
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CrpKind {
    Track,
    Car,
    Other([u8; 4]),
}

/// The `W*Bundle` that consumes an article out of the shared `Arti` pool `WTrack::load` (`0x4879D0`)
/// builds — see [`Crp::bundle_of`]. `WSceneBundle` and `WLineBundle` are not partition members
/// (see that method's doc comment) so are not variants here.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum BundleKind {
    /// `WInstanceBundle::Load` (`0x4781A0`).
    Instance,
    /// `WAnimBundle::Load` (`0x4777F0`).
    Anim,
    /// `WMidGroundBundle::Load` (`0x47CCE0`).
    MidGround,
    /// `WStaticBundle::Load` (`0x483690`), the catch-all.
    Static,
}

/// One 16-byte table entry, with its own table index (needed to resolve relative offsets).
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum CrpEntry {
    Level { entry_index: u32, tag: [u8; 4], a: u32, b: u32, c: u32 },
    Part { entry_index: u32, index: u16, tag: [u8; 2], a: u32, b: u32, c: u32 },
}

impl CrpEntry {
    pub fn tag_str(&self) -> String {
        match self {
            CrpEntry::Level { tag, .. } => tag.iter().map(|&b| b as char).collect(),
            CrpEntry::Part { tag, .. } => tag.iter().map(|&b| b as char).collect(),
        }
    }
    pub fn entry_index(&self) -> u32 {
        match self {
            CrpEntry::Level { entry_index, .. } | CrpEntry::Part { entry_index, .. } => *entry_index,
        }
    }
    fn a(&self) -> u32 {
        match self {
            CrpEntry::Level { a, .. } | CrpEntry::Part { a, .. } => *a,
        }
    }
    fn c(&self) -> u32 {
        match self {
            CrpEntry::Level { c, .. } | CrpEntry::Part { c, .. } => *c,
        }
    }
    /// The entry's second word, `[record + 8]` in the image — for an `Anqt` level the frame count
    /// `WAnimBundle::Load` hands the player (0x4777F0 → 0x471490, `iVar4 + 8`).
    pub fn b(&self) -> u32 {
        match self {
            CrpEntry::Level { b, .. } | CrpEntry::Part { b, .. } => *b,
        }
    }
    /// Byte length of the referenced data (`a >> 8`).
    pub fn data_len(&self) -> usize {
        (self.a() >> 8) as usize
    }
    /// Low byte of `a`: `0x03 | lod << 3` for geometry parts.
    pub fn kind_byte(&self) -> u8 {
        (self.a() & 0xFF) as u8
    }
    /// LOD level for vt/uv/df/nm/pr parts (bits 3..6 of the kind byte).
    pub fn lod(&self) -> u8 {
        (self.kind_byte() >> 3) & 0x0F
    }
    /// Absolute file offset of the referenced data.
    pub fn data_offset(&self) -> usize {
        16 + 16 * self.entry_index() as usize + self.c() as usize
    }
    pub fn part_index(&self) -> u16 {
        match self {
            CrpEntry::Part { index, .. } => *index,
            CrpEntry::Level { .. } => 0,
        }
    }
    pub fn is_part(&self, tag: &[u8; 2]) -> bool {
        matches!(self, CrpEntry::Part { tag: t, .. } if t == tag)
    }
    pub fn is_level(&self, tag: &[u8; 4]) -> bool {
        matches!(self, CrpEntry::Level { tag: t, .. } if t == tag)
    }
}

#[derive(Debug, Clone)]
pub struct Crp {
    pub kind: CrpKind,
    /// `(article_count << 5) | flags`.
    pub header_a: u32,
    /// Number of non-article level entries including material entries.
    pub header_b: u32,
    /// Child table offset in 16-byte units (1).
    pub header_c: u32,
    /// Leading 4-char-tag entries (articles and other top-level records).
    pub level: Vec<CrpEntry>,
    /// `mt` / `sn` / `sf` entries following the level table.
    pub material_entries: Vec<CrpEntry>,
    file_len: usize,
}

/// One `Arti` entry and the run of part entries it references.
#[derive(Debug, Clone)]
pub struct Article {
    pub level_index: usize,
    pub parts: Vec<CrpEntry>,
}

impl Article {
    pub fn find(&self, tag: &[u8; 2], index: u16) -> Option<&CrpEntry> {
        self.parts.iter().find(|p| p.is_part(tag) && p.part_index() == index)
    }
    pub fn level(&self, tag: &[u8; 4]) -> Option<&CrpEntry> {
        self.parts.iter().find(|p| p.is_level(tag))
    }
}

fn parse_entry(data: &[u8], idx: usize) -> Result<CrpEntry, FormatError> {
    let off = 16 + idx * 16;
    let e = data.get(off..off + 16).ok_or(FormatError::Truncated { what: "CRP entry", offset: off, needed: 16 })?;
    let a = u32_le(e, 4, "CRP entry a")?;
    let b = u32_le(e, 8, "CRP entry b")?;
    let c = u32_le(e, 12, "CRP entry c")?;
    // `a & 1` marks an indexed two-character tag (`u16 index | char[2]`), else the tag has four
    // characters: the test every lookup makes before it compares a tag (0x59F530 at `0x59f597`,
    // 0x59F700 at `0x59f76c`, the car loader's walks at `0x441f4c` / `0x4420fc` / `0x44225e`, the
    // car article walk at `0x43c239`). Every shipped file agrees with the printable-tag test the
    // parser used before (`tests/crp_identity.rs`).
    let ent = if a & 1 == 0 {
        CrpEntry::Level { entry_index: idx as u32, tag: [e[3], e[2], e[1], e[0]], a, b, c }
    } else {
        CrpEntry::Part { entry_index: idx as u32, index: u16_le(e, 0, "CRP part index")?, tag: [e[3], e[2]], a, b, c }
    };
    if !ent.is_level(tags::ARTI) {
        let end = ent.data_offset() + ent.data_len();
        if end > data.len() {
            return Err(FormatError::InvalidOffset { what: "CRP entry data", offset: end, len: data.len() });
        }
    }
    Ok(ent)
}

impl Crp {
    /// Read the table the way the original does (`RE/FORMATS.md` §4, `RE/notes/loaders.md`
    /// §2.2–2.3): the header is itself a container entry `{tag, a, b, c}`. Its child table starts `c`
    /// 16-byte units from the header (`Entry_base` 0x59F870, `a & 2` = relative); the first `a >> 5`
    /// children are the indexed block the `Arti` walks read (`Bundle_countIndexed` 0x59F4D0,
    /// `Bundle_findIndexed` 0x59F530, the car article walk 0x43C1B0, the track's 0x4879D0), the next
    /// `b` the tag-searched block (`Art_find` 0x59F700: `RMth`, `BndP`, `Wndo`, `SimD`, `mt`, `sf`, ...).
    /// Nothing else of the header is read. The magic is never compared — the `'Car '` constant at
    /// 0x441564 is the `RCar` object's own type id handed to 0x489160, not a file check — so a
    /// ZModeler-written `"Car\0"` file loads, and its table at `c = 0x3B` (58 unused entries before
    /// it) is found where the original finds it.
    pub fn parse(data: &[u8]) -> Result<Self, FormatError> {
        let magic = data.get(0..16).ok_or(FormatError::Truncated { what: "CRP header", offset: 0, needed: 16 })?;
        let m = [magic[3], magic[2], magic[1], magic[0]];
        let kind = match &m {
            tags::TRAK => CrpKind::Track,
            tags::CAR => CrpKind::Car,
            other => CrpKind::Other(*other),
        };
        let header_a = u32_le(data, 4, "CRP +4")?;
        let header_b = u32_le(data, 8, "CRP +8")?;
        let header_c = u32_le(data, 12, "CRP +12")?;
        // With `a & 2` clear, `c` would be an absolute pointer (0x59F870), which only a fixed-up
        // bundle in memory has; `c = 0` would put the table on the header itself.
        if header_a & 2 == 0 || header_c == 0 {
            return Err(FormatError::UnexpectedValue {
                what: "CRP header",
                offset: 4,
                expected: "a relative child table (a & 2, c >= 1)".into(),
                found: format!("a {header_a:#x} c {header_c:#x}"),
            });
        }
        // entry `i` sits at `16 + 16 * i`, so the table's first child is entry `c - 1`
        let first = header_c as usize - 1;
        let n_indexed = (header_a >> 5) as usize;
        let n_total = n_indexed + header_b as usize;
        if (first + n_total) * 16 + 16 > data.len() {
            return Err(FormatError::Truncated { what: "CRP child table", offset: 16 + 16 * first, needed: 16 * n_total });
        }
        let mut level = Vec::with_capacity(n_indexed + 16);
        let mut material_entries = Vec::new();
        for i in first..first + n_total {
            let e = parse_entry(data, i)?;
            match e {
                CrpEntry::Part { .. } if i >= first + n_indexed => material_entries.push(e),
                _ => level.push(e),
            }
        }
        if level.is_empty() {
            return Err(FormatError::UnexpectedValue {
                what: "CRP",
                offset: 16 + 16 * first,
                expected: "at least one 4-char-tag level entry".into(),
                found: format!("{:02x?}", &data[16 + 16 * first..(32 + 16 * first).min(data.len())]),
            });
        }
        Ok(Self { kind, header_a, header_b, header_c, level, material_entries, file_len: data.len() })
    }

    fn check(&self, data: &[u8]) -> Result<(), FormatError> {
        if data.len() != self.file_len {
            return Err(FormatError::SizeMismatch { what: "CRP data buffer", declared: self.file_len, actual: data.len() });
        }
        Ok(())
    }

    /// Bytes referenced by any entry.
    /// `BndP` — the car's **collision body points** (`RE/notes/car-model.md` §12). Each record is
    /// `{u32 style slot, u32 required value}` followed by one `vec4` per point (`w = 1`), and the
    /// loader 0x442080 keeps a record only when `carInfo[0x56C + slot] == value`, so a car's body is
    /// the union of the records its style selects. The points are in the model frame with `y = 0` at
    /// the wheel contact plane; the original then shifts them by `−carInfo[0x3AC]`.
    pub fn bound_points(&self, data: &[u8]) -> Result<Vec<BoundPoints>, FormatError> {
        self.point_records(data, tags::BNDP)
    }

    /// `Wndo` — the windscreen quad, same record shape as `BndP` and the same style filter
    /// (loader 0x442200). The original draws its first four points with the `INTGLASS` texture in
    /// the cockpit view (0x43A490).
    pub fn window_points(&self, data: &[u8]) -> Result<Vec<BoundPoints>, FormatError> {
        self.point_records(data, tags::WNDO)
    }

    fn point_records(&self, data: &[u8], tag: &[u8; 4]) -> Result<Vec<BoundPoints>, FormatError> {
        let mut out = Vec::new();
        for e in self.level.iter().filter(|e| e.is_level(tag)) {
            let b = self.entry_data(data, e)?;
            if b.len() < 8 {
                continue;
            }
            let u32_at = |o: usize| read_u32(b, o);
            let f_at = |o: usize| read_f32(b, o);
            let n = (b.len() - 8) / 16;
            out.push(BoundPoints {
                style_slot: u32_at(0),
                style_value: u32_at(4),
                points: (0..n).map(|i| [f_at(8 + i * 16), f_at(12 + i * 16), f_at(16 + i * 16)]).collect(),
            });
        }
        Ok(out)
    }

    pub fn entry_data<'a>(&self, data: &'a [u8], e: &CrpEntry) -> Result<&'a [u8], FormatError> {
        let off = e.data_offset();
        data.get(off..off + e.data_len()).ok_or(FormatError::InvalidOffset { what: "CRP entry data", offset: off + e.data_len(), len: data.len() })
    }

    /// Resolve all `Arti` articles and their part runs.
    pub fn articles(&self, data: &[u8]) -> Result<Vec<Article>, FormatError> {
        self.check(data)?;
        let mut out = Vec::new();
        for (i, e) in self.level.iter().enumerate() {
            if let CrpEntry::Level { entry_index, tag, b, c, .. } = e
                && tag == tags::ARTI
            {
                let start = *entry_index as usize + *c as usize;
                let mut parts = Vec::with_capacity(crate::cap_hint(*b as usize, data.len(), 16));
                for j in 0..*b as usize {
                    parts.push(parse_entry(data, start + j)?);
                }
                out.push(Article { level_index: i, parts });
            }
        }
        Ok(out)
    }

    /// NUL-terminated string data of an entry (`Name`, `Desc`, `sn`).
    pub fn entry_string(&self, data: &[u8], e: &CrpEntry) -> Result<String, FormatError> {
        let b = self.entry_data(data, e)?;
        let end = b.iter().position(|&c| c == 0).unwrap_or(b.len());
        Ok(b[..end].iter().map(|&c| c as char).collect())
    }

    /// Every `RMth` level record ([`RenderMethod`]), in file order.
    pub fn render_methods(&self, data: &[u8]) -> Result<Vec<RenderMethod>, FormatError> {
        self.check(data)?;
        self.level.iter().filter(|e| e.is_level(tags::RMTH)).map(|e| RenderMethod::parse(self.entry_data(data, e)?, e.data_offset())).collect()
    }

    /// Materials in table order (`pr.material` indexes this list).
    pub fn materials(&self, data: &[u8]) -> Result<Vec<Material>, FormatError> {
        self.check(data)?;
        self.material_entries.iter().filter(|e| e.is_part(tags::MT)).map(|e| Material::parse(self.entry_data(data, e)?, e.data_offset())).collect()
    }

    /// Name of the external SHPI texture file (`sn` entry), tracks only.
    pub fn texture_file_name(&self, data: &[u8]) -> Result<Option<String>, FormatError> {
        match self.material_entries.iter().find(|e| e.is_part(tags::SN)) {
            Some(e) => Ok(Some(self.entry_string(data, e)?)),
            None => Ok(None),
        }
    }

    /// Embedded SHPI blobs (`sf` entries), cars only.
    pub fn embedded_texture_files<'a>(&self, data: &'a [u8]) -> Result<Vec<&'a [u8]>, FormatError> {
        self.material_entries.iter().filter(|e| e.is_part(tags::SF)).map(|e| self.entry_data(data, e)).collect()
    }

    /// Which `W*Bundle` claims (and, for every variant here, **consumes**) this article when
    /// `WTrack::load`'s single builder (`0x4879D0`, one caller `0x487884`) constructs the six
    /// bundles over the shared `Arti` array, in their fixed order (`RE/RENDERING.md` "Bundle
    /// order, read 2026-09-28"): `WSceneBundle` (`0x482970`) → `WInstanceBundle` (`0x4781A0`) →
    /// `WAnimBundle` (`0x4777F0`) → `WMidGroundBundle` (`0x47CCE0`) → `WStaticBundle` (`0x483690`)
    /// → `WLineBundle` (no-op, not article-sourced — `RE/notes/loaders.md` §2.4). Membership is
    /// order-sensitive: every bundle below zeroes the shared slot it claims before the next one
    /// runs, so each article is claimed by exactly one.
    ///
    /// - **`WInstanceBundle::Load`** (`0x4781A0`): claims (and **consumes** — correcting
    ///   `RE/notes/loaders.md`'s "`WSceneBundle` and `WInstanceBundle` do not [consume]", read
    ///   2026-09-28) every article with a `'tr'#0` part: `call 0x59F220` at `0x47820c` (count
    ///   phase) / `0x478422` (fill phase), `test eax, eax` skips when absent. This is
    ///   unconditional — `Base.flags & 0x8000` (`Base::is_library`) only decides which of
    ///   `WInstanceBundle`'s own *two* internal arrays a survivor is copied into (its generic
    ///   `+0x18`/`+0x1c` pair when clear, its auxiliary `+0x34` table when set); **both** branches
    ///   fall through to the same zeroing write, `0x478598`'s `mov dword ptr [eax], 0` at
    ///   `0x47859e`. So this predicate alone decides consumption; equivalent to
    ///   `art.find(tags::TR, 0).is_some()`.
    /// - **`WAnimBundle::Load`** (`0x4777F0`): of what `WInstanceBundle` left behind (so, in
    ///   practice, never an article with `'tr'#0`), claims one with an `'Anqt'` level part:
    ///   `call 0x59F7C0` at `0x47781b`, compared against the article's own part-run end sentinel
    ///   (`Entry_base` `0x59F870`) at `0x47783e`/`0x477840`. Equivalent to
    ///   `art.level(tags::ANQT).is_some()`. Consumes.
    /// - **`WMidGroundBundle::Load`** (`0x47CCE0`): of what's left (no `'tr'#0`, no `'Anqt'`),
    ///   claims an article whose `Base` record's flags dword (`Base::flags`, `Base+0`) has bit
    ///   `0x2000` or `0x4000` set — `test ch, 0x60` at `0x47cd67` (count) / `0x47ce37` (fill),
    ///   `ch` being the byte at `Base+1` so `0x60` there is `0x6000` in the dword. This **corrects**
    ///   `RE/notes/loaders.md`'s MEDIUM guess of "`+0x44/+0x45/+0x46` type/subtype/flag" — that
    ///   trio is a different, unrelated field (`R3DCarLOD::draw`'s own sort key). Consumes; the bit
    ///   that matched also tags the render-tree ref's flags word (`0x2000` → `0x400000`, `0x4000`
    ///   → `0x20`, `0x47ce72`…`0x47ce8e`) — already documented in RENDERING.md's "The flags"
    ///   paragraph, now traced to this exact test.
    /// - **`WStaticBundle::Load`** (`0x483690`): the catch-all. Claims every remaining non-null
    ///   slot with **no field test at all** — `0x4836ac`: `cmp dword ptr [eax], esi(0)`, nothing
    ///   else gates it. Consumes.
    ///
    /// **Not a partition member: `WSceneBundle`.** Its own claim gate (`'tr'#0` present *and*
    /// `Base.is_library()`, `0x4829dc`/`0x482a0c`) does not consume — so an article can be both
    /// `WSceneBundle`-tagged and `Instance`-consumed at once, which is why `Scene` is not a
    /// variant of [`BundleKind`]. See [`Crp::is_scene_member`] for that gate. Deeper GAP found this
    /// session, not resolved: `WSceneBundle`'s own generic `+0x18`/`+0x1c` pair — what `0x4750B0`'s
    /// tree-fill walk actually reads per bundle — is populated at `0x482c73` from a capped (`≤64`)
    /// table sized by a global count (`0x46d9c0`), not from matched articles at all. So
    /// `WSceneBundle`'s real render-tree contribution isn't expressible as a per-article predicate
    /// with what's read so far; `is_scene_member`'s gate governs its separate `+0x34` auxiliary
    /// transform table only. `WLineBundle` remains out of scope (not article-sourced, zero items).
    pub fn bundle_of(&self, data: &[u8], art: &Article) -> Result<BundleKind, FormatError> {
        if art.find(tags::TR, 0).is_some() {
            return Ok(BundleKind::Instance);
        }
        if art.level(tags::ANQT).is_some() {
            return Ok(BundleKind::Anim);
        }
        let midground = match art.level(tags::BASE) {
            Some(e) => Base::parse(self.entry_data(data, e)?, e.data_offset())?.flags & 0x6000 != 0,
            None => false,
        };
        Ok(if midground { BundleKind::MidGround } else { BundleKind::Static })
    }

    /// `WSceneBundle::Load`'s (`0x482970`) own claim gate: `'tr'#0` present (`call 0x59F220` at
    /// `0x4829dc`, `test eax, eax`) **and** `Base.is_library()` (`Base.flags & 0x8000`, `test
    /// ch, 0x80` at `0x482a0c`). This bundle does not consume, so it is orthogonal to
    /// [`Crp::bundle_of`]'s partition — see that method's doc comment for the gap this predicate
    /// does and does not cover.
    pub fn is_scene_member(&self, data: &[u8], art: &Article) -> Result<bool, FormatError> {
        if art.find(tags::TR, 0).is_none() {
            return Ok(false);
        }
        Ok(match art.level(tags::BASE) {
            Some(e) => Base::parse(self.entry_data(data, e)?, e.data_offset())?.flags & 0x8000 != 0,
            None => false,
        })
    }

    /// An article's `Anim` / `Anqt` animation track, if it has one (`RE/notes/crp-geometry.md` §7).
    /// `Anim`'s first dword is the frame count and `Anqt` is exactly 52 bytes a frame: a unit
    /// quaternion, a position with a trailing 1.0, a scale and two words the sampler does not read.
    pub fn article_animation(&self, data: &[u8], art: &Article) -> Option<AnimTrack> {
        // `WAnimBundle::Load` (0x4777F0) never looks for an `Anim` part: the player's frame count
        // is the `Anqt` record's own second word (`[part + 8]`, 0x4779E0…0x4779F4) and its data the
        // record's offset — an `Anqt` article without an `Anim` part plays like any other
        // (every shipped one has both, and the same count: `animscale` example)
        let anqt = art.level(tags::ANQT)?;
        let count = anqt.b() as usize;
        let (qo, ql) = (anqt.data_offset(), anqt.data_len());
        if count == 0 || ql < count * 52 || qo + ql > data.len() {
            return None;
        }
        let f = |o: usize| read_f32(data, o);
        let frames = (0..count)
            .map(|i| {
                let b = qo + i * 52;
                AnimFrame {
                    rotation: [f(b), f(b + 4), f(b + 8), f(b + 12)],
                    position: [f(b + 16), f(b + 20), f(b + 24)],
                    scale: [f(b + 32), f(b + 36), f(b + 40)],
                }
            })
            .collect();
        Some(AnimTrack { frames })
    }

    /// Decode an article's geometry: the `Base` LOD table and every primitive with its streams
    /// resolved into plain arrays.
    pub fn article_geometry(&self, data: &[u8], art: &Article) -> Result<ArticleGeometry, FormatError> {
        self.article_geometry_frame(data, art, 0)
    }

    /// The geometry at animation frame `frame`: each primitive's `vt` stream taken from the part
    /// `frame·0x10 + ` the stream's own index (0x43E242…0x43E254, 0x43E2A4…0x43E2B4), everything
    /// else as frame 0. `None`-like failure when that frame's `vt` is missing.
    pub fn article_geometry_frame(&self, data: &[u8], art: &Article, frame: u16) -> Result<ArticleGeometry, FormatError> {
        self.article_geometry_with(data, art, frame, false, None, None)
    }

    /// [`Self::article_geometry_frame`] of the primitives of one LOD only: the morph frames are
    /// counted **per LOD**. The model loader probes each part's own `vt` index, `frame·0x10 + lod`,
    /// up from frame 1 until one is missing (0x43C4FB…0x43C52A, `edi` = the part's index, `ebp` the
    /// count), so a frame missing at one LOD does not end the other's: `356_1.crp`'s `DriverBody2`
    /// has `vt` 0x11…0x81 at LOD 1 but no 0x22 at LOD 2 — 8 frames at LOD 1, 1 at LOD 2.
    pub fn article_geometry_frame_lod(&self, data: &[u8], art: &Article, frame: u16, lod: u8) -> Result<ArticleGeometry, FormatError> {
        self.article_geometry_with(data, art, frame, false, Some(lod), None)
    }

    /// The geometry of `art` at LOD `lod` with its `vt` stream taken from **another** article's
    /// morph frame: the part `frame·0x10 + ` the stream's own index of `vt_art` (frame 0: the plain
    /// index), each primitive's window as `art`'s own. The track draw 0x450380 does this for a
    /// placed article whose anim-world entry names a vertex-frame library template (entry `+0xC`):
    /// it blends that template's `vt (i<<4)|lod` and `vt (j<<4)|lod` (0x450575…0x4505EF) into a
    /// buffer of `art`'s own vertex count and draws `art`'s primitives over it (0x44A1D0 with the
    /// `vt` tag, 0x450712). Fails when `vt_art` lacks the part or a window runs past it.
    pub fn article_geometry_vt_of(&self, data: &[u8], art: &Article, vt_art: &Article, frame: u16, lod: u8) -> Result<ArticleGeometry, FormatError> {
        self.article_geometry_with(data, art, frame, false, Some(lod), Some(vt_art))
    }

    /// The geometry with each primitive's `vt` stream taken from the **damage** part
    /// `vt#(0x8000 | lod)` (0x43E4A7…0x43E4C0): the per-vertex crush vectors, in the same windows
    /// and order as the plain geometry's positions. Fails when the article has none.
    pub fn article_geometry_damage(&self, data: &[u8], art: &Article) -> Result<ArticleGeometry, FormatError> {
        self.article_geometry_with(data, art, 0, true, None, None)
    }

    /// The article's `dz#lod` part (0x59F2A0: `"dz"` + the LOD), if it has one.
    pub fn damage_zones(&self, data: &[u8], art: &Article, lod: u8) -> Result<Option<DamageZones>, FormatError> {
        match art.find(tags::DZ, u16::from(lod)) {
            Some(e) => Ok(Some(DamageZones::parse(self.entry_data(data, e)?)?)),
            None => Ok(None),
        }
    }

    fn article_geometry_with(&self, data: &[u8], art: &Article, frame: u16, damage: bool, only_lod: Option<u8>, vt_from: Option<&Article>) -> Result<ArticleGeometry, FormatError> {
        self.check(data)?;
        let name = match art.level(tags::NAME) {
            Some(e) => self.entry_string(data, e)?,
            None => String::new(),
        };
        let base = match art.level(tags::BASE) {
            Some(e) => Some(Base::parse(self.entry_data(data, e)?, e.data_offset())?),
            None => None,
        };
        let mut transforms = Vec::new();
        for e in art.parts.iter().filter(|p| p.is_part(tags::TR)) {
            let b = self.entry_data(data, e)?;
            if b.len() >= 64 {
                let mut m = [0f32; 16];
                for (i, v) in m.iter_mut().enumerate() {
                    *v = f32_le(b, i * 4, "CRP tr matrix")?;
                }
                transforms.push((e.part_index() as u8, m));
            }
        }
        let transform = transforms.first().map(|t| t.1);
        let mut primitives = Vec::new();
        for pr in art.parts.iter().filter(|p| p.is_part(tags::PR) && only_lod.is_none_or(|l| p.lod() == l)) {
            let lod = pr.lod();
            let bytes = self.entry_data(data, pr)?;
            let rec = PrimitiveRecord::parse(bytes, pr.data_offset())?;
            let stream_bytes = |kind: u16| -> Result<Option<&[u8]>, FormatError> {
                let Some(sd) = rec.streams.iter().find(|s| s.kind == kind && s.slot != NO_SLOT) else { return Ok(None) };
                let tag: &[u8; 2] = match kind {
                    stream_kind::VT => tags::VT,
                    stream_kind::NM => tags::NM,
                    stream_kind::UV => tags::UV,
                    stream_kind::DF => tags::DF,
                    _ => return Ok(None),
                };
                let idx = sd.lod;
                let idx = if kind == stream_kind::VT && frame > 0 { frame * 0x10 + idx } else { idx };
                let idx = if kind == stream_kind::VT && damage { 0x8000 | idx } else { idx };
                let part = match vt_from {
                    Some(src) if kind == stream_kind::VT => src.find(tag, idx),
                    _ => art.find(tag, idx).or_else(|| if (frame > 0 || damage) && kind == stream_kind::VT { None } else { art.parts.iter().find(|p| p.is_part(tag) && p.lod() == lod) }),
                }
                .ok_or(FormatError::UnexpectedValue {
                    what: "CRP primitive stream",
                    offset: pr.data_offset(),
                    expected: format!("a '{}' part for lod {lod}", String::from_utf8_lossy(tag)),
                    found: "none".into(),
                })?;
                let pb = self.entry_data(data, part)?;
                let s = sd.byte_offset as usize;
                let e = s + sd.byte_len as usize;
                Ok(Some(pb.get(s..e).ok_or(FormatError::InvalidOffset { what: "CRP stream window", offset: part.data_offset() + e, len: part.data_offset() + pb.len() })?))
            };
            let vt = stream_bytes(stream_kind::VT)?;
            let vt_first = rec.streams.iter().find(|s| s.kind == stream_kind::VT && s.slot != NO_SLOT).map_or(0, |s| s.byte_offset / 16);
            let nm = stream_bytes(stream_kind::NM)?;
            let uv = stream_bytes(stream_kind::UV)?;
            let df = stream_bytes(stream_kind::DF)?;
            let read_vec = |b: Option<&[u8]>, stride: usize, n: usize| -> Vec<[f32; 3]> {
                let Some(b) = b else { return Vec::new() };
                b.chunks_exact(stride)
                    .map(|c| {
                        let mut v = [0f32; 3];
                        for (i, x) in v.iter_mut().enumerate().take(n) {
                            *x = read_f32(c, i * 4);
                        }
                        v
                    })
                    .collect()
            };
            let positions = read_vec(vt, 16, 3);
            let normals = read_vec(nm, 16, 3);
            let uvs: Vec<[f32; 2]> = read_vec(uv, 8, 2).into_iter().map(|v| [v[0], v[1]]).collect();
            let colors: Vec<u32> = df.map(|b| b.chunks_exact(4).map(|c| read_u32(c, 0)).collect()).unwrap_or_default();
            // `$n` (cars): 16 bytes `{n, d}` a triangle; a record without the stream has none
            let planes: Vec<[f32; 4]> = rec
                .streams
                .iter()
                .find(|s| s.kind == stream_kind::PLANE && s.slot != NO_SLOT)
                .and_then(|s| {
                    let part = art.find(tags::PLANE, s.lod)?;
                    let b = self.entry_data(data, part).ok()?;
                    b.get(s.byte_offset as usize..s.byte_offset as usize + s.byte_len as usize)
                })
                .map(|b| b.chunks_exact(16).map(|c| std::array::from_fn(|i| read_f32(c, i * 4))).collect())
                .unwrap_or_default();
            let n = rec.index_count as usize;
            // Any primitive kind may carry indices: `vI`+`uI` (both indexed), `vI` alone (uv and
            // colour run per corner), `uI` alone (the vertices run per corner, the uvs are indexed)
            // or neither (everything sequential). Each array binds the slot its own tag names, at
            // its own offset in the index area (0x44A363…0x44A384: per record 0x44A580 looks the
            // tag up with 0x44A220 and stores `{count, area + offset}` there), so a lone `uI`
            // indexes the uvs only. 132 shipped car primitives are of that shape (the 901's
            // `Handle` at LOD 3, door / hood decals and far lamps of most models); read as a lone
            // `vI` with no corners they ran their uvs per corner past the window (texel 0, 0).
            let ia = rec.index_area_offset;
            let array = |tag: &[u8; 2], what: &'static str| -> Result<Vec<u8>, FormatError> {
                let Some(&(_, o)) = rec.index_arrays.iter().find(|(t, _)| t == tag) else { return Ok(Vec::new()) };
                let s = ia + o as usize;
                Ok(bytes.get(s..s + n).ok_or(FormatError::Truncated { what, offset: pr.data_offset() + s, needed: n })?.to_vec())
            };
            let vertex_indices = array(tags::IV, "CRP vertex indices")?;
            let uv_indices = array(tags::IU, "CRP uv indices")?;
            for (k, &i) in vertex_indices.iter().enumerate() {
                if i as usize >= positions.len() {
                    return Err(FormatError::UnexpectedValue {
                        what: "CRP vertex index",
                        offset: pr.data_offset() + ia + k,
                        expected: format!("< {}", positions.len()),
                        found: i.to_string(),
                    });
                }
            }
            primitives.push(Primitive { lod, prim_type: rec.prim_type, flags: rec.flags, material: rec.material, key_hi: rec.key_hi, sphere: rec.sphere, positions, normals, uvs, colors, vertex_indices, uv_indices, vt_first, planes });
        }
        Ok(ArticleGeometry { name, base, transform, transforms, primitives })
    }
}

/// One frame of an article's `Anqt` rotation track (52 bytes; `RE/notes/crp-geometry.md` §7).
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct AnimFrame {
    /// unit quaternion, x y z w
    pub rotation: [f32; 4],
    pub position: [f32; 3],
    pub scale: [f32; 3],
}

/// An article's animation: `Anim`'s frame count and `Anqt`'s per-frame track.
#[derive(Debug, Clone, PartialEq)]
pub struct AnimTrack {
    pub frames: Vec<AnimFrame>,
}

impl AnimTrack {
    /// The frame pair and blend at `seconds`, by `AnimPlayer::sample` 0x470E90: a looping track
    /// wraps at `frames − 2`, a one-shot holds its last frame.
    pub fn sample(&self, seconds: f32, seconds_per_frame: f32, looping: bool) -> (usize, usize, f32) {
        let n = self.frames.len();
        if n < 2 || seconds_per_frame <= 0.0 {
            return (0, 0, 0.0);
        }
        let f = (seconds.max(0.0) / seconds_per_frame).max(0.0);
        let mut i = f as usize;
        let mut frac = f - i as f32;
        if looping {
            i %= n - 2;
        } else if i >= n - 2 {
            i = n - 1;
            frac = 0.0;
        }
        (i, (i + 1).min(n - 1), frac)
    }
}

/// `Base` record of an article (`RE/notes/crp-geometry.md` §2.2).
#[derive(Debug, Clone, PartialEq)]
pub struct Base {
    /// Bit 15 (0x8000) = library object (instanced by `.scn` GEOM elements, not placed itself).
    /// CONFIRMED: all 70 skidpad library articles have it, world-placed signs on alps (0x601) do not.
    pub flags: u32,
    /// Scene-object tag at +68 (e.g. "CONE", "ARW1", "SIGN", "FNSH"); `.scn` GEOM_ELEMENT ids are
    /// this FourCC read as a little-endian u32. Zero when absent. CONFIRMED.
    pub tag: [u8; 4],
    /// `Base+72` — the article's **translation** channel index, signed; `-1` (0xFF) for none.
    /// `R3DCarLOD::draw` reads it at 0x43C945 and offsets `object + 0x6D0 + 12n`.
    pub move_channel: i8,
    /// `Base+75` — the article's **rotation** channel index, `0` for none. 0x43C98A
    /// (`mov al, byte ptr [edx+7]` over `[part+0x44]`, the `Base` record) picks it, and
    /// 0x43C9B0 fetches `0x443F10(n)` = `object + 0x2DC + 12n`: three floats that are rotations
    /// **in turns** about X, Y and Z (0x43C9C0 / 0x43C9D7 / 0x43C9F8 each multiply by
    /// `[0x5B25CC]` = 360.0 before 0x539BD0's axis-angle build). Channels 6 and 7 are special:
    /// 0x43CA5A rotates about the `.tpg` `dooraxis` by `chan[1]` instead, x negated for 7.
    pub rot_channel: u8,
    /// `Base+77` — the **model animation** the article's vertices follow, 0 for none
    /// (`[[part+0x44] + 9]`, 0x43E195 / 0x43C541). Animation 1 is the convertible's roof, the one
    /// the front end's 0x4D1990 drives; its frames are `vt` parts at `frame·0x10 + stream index`.
    pub anim: u8,
    /// `Base+76` — the frame count those `vt` parts run to.
    pub anim_frames: u8,
    /// `Base+78…+83`, the bytes `R3DCarLOD::draw` 0x43C830 sorts a car's parts by (`[part+0x44]`
    /// is `Base+68`): `+78` meets the call's mask (`& mask & 0xF0`, 0x43C8DF), `+81` set puts a
    /// part in the call with the flag argument (0x43C8C7), `+82` set keeps it out of the other
    /// (0x43C8D4).
    pub draw_bytes: [u8; 6],
    pub lod_count: u32,
    pub bbox_min: [f32; 3],
    pub bbox_max: [f32; 3],
    pub centre: [f32; 3],
    pub radius: f32,
    pub lods: Vec<LodRecord>,
}

impl Base {
    pub fn is_library(&self) -> bool {
        self.flags & 0x8000 != 0
    }
    pub fn tag_u32(&self) -> u32 {
        u32::from_le_bytes(self.tag)
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct LodRecord {
    pub first_pr: u16,
    pub last_pr: u16,
    pub lod: u16,
    /// Switch distance (40/60/400/10000; 0xFFFF sentinel).
    pub distance: u16,
}

impl Base {
    pub fn parse(b: &[u8], off: usize) -> Result<Self, FormatError> {
        if b.len() < 100 {
            return Err(FormatError::Truncated { what: "CRP Base", offset: off, needed: 100 - b.len() });
        }
        let f = |o: usize| f32_le(b, o, "CRP Base");
        let lod_count = u32_le(b, 12, "CRP Base lod_count")?;
        let mut lods = Vec::new();
        for i in 0..lod_count as usize {
            let o = 100 + i * 12;
            if o + 12 > b.len() {
                break;
            }
            lods.push(LodRecord { first_pr: u16_le(b, o + 4, "lod")?, last_pr: u16_le(b, o + 6, "lod")?, lod: u16_le(b, o + 8, "lod")?, distance: u16_le(b, o + 10, "lod")? });
        }
        Ok(Self {
            flags: u32_le(b, 0, "CRP Base flags")?,
            tag: [b[68], b[69], b[70], b[71]],
            move_channel: if b.len() > 72 { b[72] as i8 } else { -1 },
            rot_channel: if b.len() > 75 { b[75] } else { 0 },
            anim: if b.len() > 77 { b[77] } else { 0 },
            anim_frames: if b.len() > 76 { b[76] } else { 0 },
            draw_bytes: [b[78], b[79], b[80], b[81], b[82], b[83]],
            lod_count,
            bbox_min: [f(20)?, f(24)?, f(28)?],
            bbox_max: [f(32)?, f(36)?, f(40)?],
            centre: [f(44)?, f(48)?, f(52)?],
            radius: f(60)?,
            lods,
        })
    }
}

/// Material (`mt`, 76+ bytes).
#[derive(Debug, Clone, PartialEq)]
pub struct Material {
    pub flags: u32,
    pub class: u32,
    /// `+0x0C`: the **op mask** the material hands its render method's builder 0x44BF70 as its
    /// second argument (0x44AB8B → 0x44BBE0), which builds an op only when the op's own mask
    /// (`op+0xC`) is 0 or shares a bit with it (0x44C1B0…0x44C1BC). On the tracks it is 0x30008,
    /// 0x30010, 0x13, 0xB or 0x1000A: bit 8 builds the `df` colours and
    /// `Headlights::LayerVertexLight`, bit 0x10 the method's `Am` op in their place
    /// ([`RenderMethod::built_ops`], `RE/notes/lighting.md` §5.4).
    pub op_mask: u32,
    /// e.g. "Opaque", "Normal", "NormMatState", "FakeSort", "FullAmbient"; cars "CarExtEnv"...
    pub render_method: String,
    /// SHPI entry FourCC in the file named by `sn` (tracks); garbage/empty when untextured.
    pub texture: [u8; 4],
    pub unknown_20: u32,
    /// The `R3DLightLayer` (0x8104) parameters a car material carries — `RE/notes/lighting.md` §6.
    pub light: Option<LayerLight>,
    /// `R3DSpecularTextureLayer`'s **reflection strength** — the first of the four 4-byte
    /// parameters at data offsets 0x18…0x24 (record +284…+296), which 0x445520 buckets at 0.05 and
    /// 0.95 to pick one of the three environment textures (`RE/notes/lighting.md` §3.1). Every
    /// shipped `mt` of every car and track keeps the four equal — 0.0, 0.5 or 1.0, and non-zero
    /// only on `CarExtEnv` and `CarWindow` — so which one the layer reads cannot be told apart and
    /// does not matter.
    pub reflection: f32,
    /// The texture's state block at `+0x30…+0x48` — seven values for Thrash states 5, 7, 0x0C,
    /// 0x0B, 8, 0x41, 0x42, which the loader 0x44D550 copies into the texture (compared at
    /// 0x44AC66, `RE/notes/thrash.md` §7). `+0x40` is state 8, `MIPMAPLODBIAS`, as a float.
    pub lod_bias: f32,
    /// `+0x44` / `+0x48`: states 0x41 / 0x42, `ADDRESSU` / `ADDRESSV` — 0 clamp, 1 wrap, 2 mirror.
    pub address: [u32; 2],
    /// A car material's `Rs` block — the render states `LayerState` hands the driver, Thrash
    /// **6, 0x0A, 0x38, 2, 0x18** and a closing −1, the layout of the state object 0x5379F0
    /// (`RE/notes/thrash.md` §6). It is the extension table's entry at data offset 0 of size 0x18
    /// (`{key, 0, 0x18, 0}` at `+164`), whose data start at `+260`. Over every shipped car it reads
    /// `{1, 2, 0, cull, bias, −1}`: gouraud, **blending on**, the plain alpha pair, the cull mode
    /// (0 none, 1 the view's own — 0x540590, `thrash.md` §6d.2) and a small depth bias. `None` off
    /// a car.
    pub rs: Option<[i32; 6]>,
    /// The record's own keyed data blocks, `(key, bytes)` — what the material builder puts on the
    /// material object's list `[mat+0x10]` (0x44AD3B…0x44ADFF) for 0x44A250 to lay over the
    /// method's slots at every draw, ahead of the method's own blocks. `mt+0x08` counts the texture
    /// entries (low half, 0x2C bytes each from `+0x20`) and these (high half); their `{key, offset,
    /// size, ?}` records follow the texture entries and the data follows the records. A key below
    /// 0x10000 is an index into the method's key table ([`RenderMethod::resolve`]). On the tracks
    /// only the `…MatState` materials carry any: the `Rs` block (`RE/notes/thrash.md` §6c).
    pub blocks: Vec<(u32, Vec<u8>)>,
}

/// `R3DLightLayer`'s parameter block `{f32 p0, f32 p1, u32 slot}` (read at 0x446600, 0x446886 and
/// 0x4465D8): the light block's `slot` scaled by `p0`, plus its `slot + 4` partner by `p1` along
/// the light direction. A car `mt` keeps it as its last three dwords, `+300…+311`, the entry of
/// size 0xC at data offset 0x28 that the record's extension table names at `+248` / `+252`.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct LayerLight {
    pub p0: f32,
    pub p1: f32,
    pub slot: u32,
}

/// 0x445520's buckets: under `[0x5B38B0]` = 0.05 the first environment texture, under
/// `[0x5B38B4]` = 0.95 the second, else the third (`RE/notes/lighting.md` §3.1).
pub fn env_variant(reflection: f32) -> usize {
    if reflection < 0.05 {
        0
    } else if reflection < 0.95 {
        1
    } else {
        2
    }
}

/// Byte offsets inside a material (`mt`) record, as the doc comments of [`Material`]'s fields give
/// them (the fixed part is 76 bytes; a car's record is longer and carries the extension table).
mod mt_off {
    pub const MIN_LEN: usize = 76;
    pub const FLAGS: usize = 0;
    pub const CLASS: usize = 4;
    pub const OP_MASK: usize = 0x0C;
    /// the 16-byte NUL-padded render-method name
    pub const METHOD: usize = 16;
    pub const METHOD_LEN: usize = 16;
    pub const UNKNOWN_20: usize = 32;
    /// the texture FourCC (a car's: the 0-based page index)
    pub const TEXTURE: usize = 40;
    pub const LOD_BIAS: usize = 0x40;
    pub const ADDRESS_U: usize = 0x44;
    pub const ADDRESS_V: usize = 0x48;
    /// a car's extension-table entry for the `Rs` block: data offset (0) and size (0x18) at these, the data
    /// at [`RS_DATA`]
    pub const RS_ID: usize = 168;
    pub const RS_SIZE: usize = 172;
    pub const RS_DATA: usize = 260;
    /// the extension-table entry for `R3DLightLayer`'s block: data offset (0x28) and size (0xC) at these,
    /// the three dwords at [`LIGHT_DATA`]
    pub const LIGHT_ID: usize = 248;
    pub const LIGHT_SIZE: usize = 252;
    pub const LIGHT_DATA: usize = 300;
    /// the reflection strength, first of the four equal parameters
    pub const REFLECTION: usize = 284;
    /// a record holds the light block and the `Rs` block from this length on
    pub const EXT_LEN: usize = 312;
    pub const REFLECTION_END: usize = 288;
}

impl Material {
    pub fn parse(b: &[u8], off: usize) -> Result<Self, FormatError> {
        use mt_off as o;
        if b.len() < o::MIN_LEN {
            return Err(FormatError::Truncated { what: "CRP material", offset: off, needed: o::MIN_LEN - b.len() });
        }
        let name_end = b[o::METHOD..o::METHOD + o::METHOD_LEN].iter().position(|&c| c == 0).unwrap_or(o::METHOD_LEN);
        Ok(Self {
            flags: u32_le(b, o::FLAGS, "mt flags")?,
            class: u32_le(b, o::CLASS, "mt class")?,
            op_mask: u32_le(b, o::OP_MASK, "mt op mask")?,
            render_method: b[o::METHOD..o::METHOD + name_end].iter().map(|&c| c as char).collect(),
            texture: [b[o::TEXTURE], b[o::TEXTURE + 1], b[o::TEXTURE + 2], b[o::TEXTURE + 3]],
            unknown_20: u32_le(b, o::UNKNOWN_20, "mt +32")?,
            light: (b.len() >= o::EXT_LEN && u32_le(b, o::LIGHT_ID, "mt +248")? == 0x28 && u32_le(b, o::LIGHT_SIZE, "mt +252")? == 0xC).then(|| LayerLight {
                p0: read_f32(b, o::LIGHT_DATA),
                p1: read_f32(b, o::LIGHT_DATA + 4),
                slot: read_u32(b, o::LIGHT_DATA + 8),
            }),
            lod_bias: f32::from_bits(u32_le(b, o::LOD_BIAS, "mt lod bias")?),
            address: [u32_le(b, o::ADDRESS_U, "mt address u")?, u32_le(b, o::ADDRESS_V, "mt address v")?],
            reflection: if b.len() >= o::REFLECTION_END { read_f32(b, o::REFLECTION) } else { 0.0 },
            rs: (b.len() >= o::EXT_LEN && u32_le(b, o::RS_ID, "mt +168")? == 0 && u32_le(b, o::RS_SIZE, "mt +172")? == 0x18).then(|| {
                std::array::from_fn(|k| read_i32(b, o::RS_DATA + 4 * k))
            }),
            blocks: Self::parse_blocks(b),
        })
    }

    /// 0x44AD3B…0x44ADFF: `n` = `mt+0x0A`, the records at `0x20 + 0x2C·textures`, the data after
    /// them (`(n + 2) << 4` past the texture entries, plus the record's offset). A record whose data
    /// lies outside the `mt` is skipped.
    fn parse_blocks(b: &[u8]) -> Vec<(u32, Vec<u8>)> {
        let d = |o: usize| get_u32(b, o);
        let Some(counts) = d(8) else { return Vec::new() };
        let (textures, n) = ((counts & 0xFFFF) as usize, (counts >> 16) as usize);
        let table = 0x20 + 0x2C * textures;
        let data0 = table + 16 * n;
        (0..n)
            .filter_map(|k| {
                let o = table + 16 * k;
                let (key, at, size) = (d(o)?, d(o + 4)? as usize, d(o + 8)? as usize);
                Some((key, b.get(data0 + at..data0 + at + size)?.to_vec()))
            })
            .collect()
    }
    pub fn texture_name(&self) -> String {
        self.texture.iter().map(|&c| c as char).collect()
    }
    /// Cars: `+40` is a 0-based texture-page index (`.tpg` `[tpage(N+1).details]`). CONFIRMED.
    pub fn page_index(&self) -> u32 {
        u32::from_le_bytes(self.texture)
    }
}

/// One op of an `RMth` record, sixteen bytes `{key, class, param, mask}` (`RE/notes/thrash.md`
/// §6c). `key` is two characters over a pass number (`0x416D0001` = `"Am"`, pass 1) — what the
/// method's slot table and its data blocks are keyed by; `class` the layer factory's code (0x53F980
/// takes 0…0x13, 0x449B70 0x8001…0x8105); `mask` the bits a material's `op_mask` must share for
/// the op to be built (0 = always, 0x44C1B0).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct RenderOp {
    pub key: u32,
    pub class: u32,
    pub param: u32,
    pub mask: u32,
}

/// A pass of an `RMth` record: its ops `first .. first + count` and the option mask 0x44C185
/// tests against the render flags `[0x6197F8]` (`RE/notes/lighting.md` §5.3).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct RenderPass {
    pub first: u32,
    pub count: u32,
    pub mask: u32,
}

/// An `RMth` level record, the render method a material names (`RE/notes/thrash.md` §6c): the
/// 16-byte name, `u32 passes` (`+0x10`), `u32 ops` (`+0x14`), `u32 blocks` (`+0x18`), the passes
/// from `+0x1C`, the ops after them, then `blocks` records `{key, offset, size, ?}` and the data
/// they point into, `offset` counted from the end of those records. The builder 0x44BF70 hands
/// every block to 0x44A580 (0x44C313…0x44C366), which stores `{size, pointer}` in the slot the
/// block's key owns: the method's own data for that op — the `Am` colour `LayerAmbient` /
/// `Headlights::LayerVertexLight_Ambient` write, the `Rs` render states `LayerState` applies.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RenderMethod {
    pub name: String,
    pub passes: Vec<RenderPass>,
    pub ops: Vec<RenderOp>,
    /// `(key, bytes)` of each data block.
    pub blocks: Vec<(u32, Vec<u8>)>,
}

impl RenderMethod {
    pub fn parse(b: &[u8], off: usize) -> Result<Self, FormatError> {
        let name_end = b.iter().take(16).position(|&c| c == 0).unwrap_or(16.min(b.len()));
        let name = b[..name_end].iter().map(|&c| c as char).collect();
        let (n_passes, n_ops, n_blocks) = (u32_le(b, 0x10, "RMth passes")? as usize, u32_le(b, 0x14, "RMth ops")? as usize, u32_le(b, 0x18, "RMth blocks")? as usize);
        let d = |o: usize| u32_le(b, o, "RMth record");
        let ops0 = 0x1C + 16 * n_passes;
        let recs = ops0 + 16 * n_ops;
        let data0 = recs + 16 * n_blocks;
        if data0 > b.len() {
            return Err(FormatError::Truncated { what: "RMth record", offset: off, needed: data0 - b.len() });
        }
        let passes = (0..n_passes).map(|k| 0x1C + 16 * k).map(|o| Ok(RenderPass { first: d(o)?, count: d(o + 4)?, mask: d(o + 8)? })).collect::<Result<Vec<_>, FormatError>>()?;
        let ops = (0..n_ops).map(|k| ops0 + 16 * k).map(|o| Ok(RenderOp { key: d(o)?, class: d(o + 4)?, param: d(o + 8)?, mask: d(o + 12)? })).collect::<Result<Vec<_>, FormatError>>()?;
        let blocks = (0..n_blocks)
            .map(|k| recs + 16 * k)
            .map(|o| {
                let (key, at, size) = (d(o)?, d(o + 4)? as usize, d(o + 8)? as usize);
                let bytes = b.get(data0 + at..data0 + at + size).ok_or(FormatError::Truncated { what: "RMth block", offset: off + data0 + at, needed: size })?;
                Ok((key, bytes.to_vec()))
            })
            .collect::<Result<Vec<_>, FormatError>>()?;
        Ok(Self { name, passes, ops, blocks })
    }

    /// The ops a material with `op_mask` builds, over the passes whose option mask the render
    /// flags `flags` let through — 0x44BF70's two tests, 0x44C185 and 0x44C1B0.
    pub fn built_ops(&self, flags: u32, op_mask: u32) -> impl Iterator<Item = &RenderOp> + '_ {
        self.passes
            .iter()
            .filter(move |p| p.mask == 0 || p.mask & flags != 0)
            .flat_map(move |p| self.ops.iter().skip(p.first as usize).take(p.count as usize))
            .filter(move |o| o.mask == 0 || o.mask & op_mask != 0)
    }

    /// The method's data block for `key`.
    pub fn block(&self, key: u32) -> Option<&[u8]> {
        self.blocks.iter().find(|(k, _)| *k == key).map(|(_, b)| b.as_slice())
    }

    /// The op key a data block's `key` stands for: 0x44A220 takes a key below 0x10000 as an index
    /// into the method's key table — every op's key, sorted and de-duplicated by the builder
    /// (0x44C003…0x44C14E) — and any other as itself. `None` for an index past the table.
    pub fn resolve(&self, key: u32) -> Option<u32> {
        if key >= 0x10000 {
            return Some(key);
        }
        // the `key`-th smallest distinct op key, found by stepping up the table without building
        // (and sorting) it
        let mut at: Option<u32> = None;
        for _ in 0..=key {
            at = Some(self.ops.iter().map(|o| o.key).filter(|&k| at.is_none_or(|p| k > p)).min()?);
        }
        at
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct StreamDesc {
    pub slot: u32,
    pub byte_offset: u32,
    pub byte_len: u16,
    /// 0 = vt, 1 = nm, 2 = uv, 3 = df, 0x246E = `$n`.
    pub kind: u16,
    pub lod: u16,
    pub fmt: u16,
}

/// Parsed `pr` header (`RE/notes/crp-geometry.md` §4).
#[derive(Debug, Clone, PartialEq)]
pub struct PrimitiveRecord {
    pub prim_type: u16,
    pub flags: u16,
    pub material: u16,
    /// The word `+6`: the high half of the view-list key. The static drawer 0x450DE0 queues a flag-2
    /// part into the ascending list `+4` under `([pr+4] & 0xFFFF0000) + round(d²)` (0x450F37…0x450F44)
    /// — 0x8000 on most parts, 0x8001 / 0x8002 on layered foliage (autobahn, farmland, foothills,
    /// forest, castle: `nfs-game/examples/fringe_w6.rs`), which so draws after every 0x8000 part
    /// (`RE/notes/thrash.md` §6e).
    pub key_hi: u16,
    pub sphere: [f32; 4],
    pub streams: Vec<StreamDesc>,
    /// (tag, byte offset in index area)
    pub index_arrays: Vec<([u8; 2], u32)>,
    pub index_area_offset: usize,
    pub index_count: u32,
}

/// Byte offsets inside a `pr` record: the 48-byte header, then the stream descriptors (16 bytes
/// each), then the index-array descriptors (8 bytes each).
mod pr_off {
    pub const HEADER_LEN: usize = 48;
    pub const N_STREAMS: usize = 40;
    pub const N_INDEX_ARRAYS: usize = 44;
}

impl PrimitiveRecord {
    pub fn parse(b: &[u8], off: usize) -> Result<Self, FormatError> {
        if b.len() < pr_off::HEADER_LEN {
            return Err(FormatError::Truncated { what: "CRP pr", offset: off, needed: pr_off::HEADER_LEN - b.len() });
        }
        let n_streams = u32_le(b, pr_off::N_STREAMS, "pr n_streams")? as usize;
        let n_ia = u32_le(b, pr_off::N_INDEX_ARRAYS, "pr n_index_arrays")? as usize;
        let mut streams = Vec::with_capacity(crate::cap_hint(n_streams, b.len(), 16));
        let mut p = pr_off::HEADER_LEN;
        for _ in 0..n_streams {
            streams.push(StreamDesc {
                slot: u32_le(b, p, "pr stream slot")?,
                byte_offset: u32_le(b, p + 4, "pr stream offset")?,
                byte_len: u16_le(b, p + 8, "pr stream len")?,
                kind: u16_le(b, p + 10, "pr stream kind")?,
                lod: u16_le(b, p + 12, "pr stream lod")?,
                fmt: u16_le(b, p + 14, "pr stream fmt")?,
            });
            p += 16;
        }
        let mut index_arrays = Vec::with_capacity(crate::cap_hint(n_ia, b.len(), 8));
        for _ in 0..n_ia {
            let t = b.get(p + 2..p + 4).ok_or(FormatError::Truncated { what: "pr index array", offset: off + p, needed: 8 })?;
            index_arrays.push(([t[1], t[0]], u32_le(b, p + 4, "pr index array offset")?));
            p += 8;
        }
        // With the usual `vI`+`uI` pair the `uI` offset is the index count (the two arrays are equally
        // long). Some primitives carry **only** `vI`, others **only** `uI`, and then the whole remaining
        // index area is that one array (the other stream running per corner instead of being indexed).
        // the tags are stored reversed in the file, so the arrays read back as `Iv` / `Iu`
        let index_count = match (index_arrays.iter().any(|(t, _)| t == tags::IV), index_arrays.iter().find(|(t, _)| t == tags::IU)) {
            (true, Some((_, o))) => *o,
            _ if index_arrays.len() == 1 => (b.len() - p) as u32,
            _ => 0,
        };
        Ok(Self {
            prim_type: u16_le(b, 0, "pr type")?,
            flags: u16_le(b, 2, "pr flags")?,
            material: u16_le(b, 4, "pr material")?,
            key_hi: u16_le(b, 6, "pr key word")?,
            sphere: [f32_le(b, 8, "pr")?, f32_le(b, 12, "pr")?, f32_le(b, 16, "pr")?, f32_le(b, 20, "pr")?],
            streams,
            index_arrays,
            index_area_offset: p,
            index_count,
        })
    }
}

/// One `BndP` record: the collision body points a style selects.
#[derive(Debug, Clone, PartialEq)]
pub struct BoundPoints {
    /// Index into the car-info style array at `+0x56C`.
    pub style_slot: u32,
    /// The value that slot must hold for these points to be part of the body.
    pub style_value: u32,
    /// Model-frame points, `y = 0` at the wheel contact plane.
    pub points: Vec<[f32; 3]>,
}

/// A primitive with its stream windows resolved. Indices are relative to `positions`/`uvs`.
/// Triangle winding in the file is clockwise seen from +Y (D3D); `colors` has one RGBA u32 per
/// index (per corner), not per vertex.
#[derive(Debug, Clone, PartialEq)]
pub struct Primitive {
    pub lod: u8,
    pub prim_type: u16,
    pub flags: u16,
    pub material: u16,
    /// [`PrimitiveRecord::key_hi`]: the record's word `+6`, the high half of its view-list key.
    pub key_hi: u16,
    /// The record's bounding sphere, centre and radius (`+8`).
    pub sphere: [f32; 4],
    pub positions: Vec<[f32; 3]>,
    pub normals: Vec<[f32; 3]>,
    pub uvs: Vec<[f32; 2]>,
    pub colors: Vec<u32>,
    pub vertex_indices: Vec<u8>,
    pub uv_indices: Vec<u8>,
    /// The first vertex of the primitive's `vt` window in its `vt` part (the window's byte offset
    /// over 16): `positions[i]` is that part's vertex `vt_first + i`, the numbering the `dz`
    /// zone lists use.
    pub vt_first: u32,
    /// The `$n` stream's window: `{n, d}` of each triangle's plane, `n · p = d` with `n` out of the front face, made from
    /// the undamaged `vt` (`RE/notes/car-model.md` §4.1, §4.4); empty without one (tracks).
    pub planes: Vec<[f32; 4]>,
}

/// A car article's `dz#lod` part (`RE/notes/car-model.md` §4.2): `u32 nzones`, then per zone
/// `{u32 zone, u32 count, u32 first}`, then the `vt#lod` vertex indices the zones list —
/// 0x43E390 walks it to move each zone's vertices by its damage.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DamageZones {
    /// `(zone, vertex indices)` in the file's order
    pub zones: Vec<(u32, Vec<u32>)>,
}

impl DamageZones {
    pub fn parse(b: &[u8]) -> Result<Self, FormatError> {
        let u = |o: usize| u32_le(b, o, "CRP dz");
        let n = u(0)? as usize;
        let list = 4 + 12 * n;
        let mut zones = Vec::with_capacity(crate::cap_hint(n, b.len(), 12));
        for k in 0..n {
            let r = 4 + 12 * k;
            let (zone, count, first) = (u(r)?, u(r + 4)? as usize, u(r + 8)? as usize);
            let idx = (first..first + count).map(|i| u(list + 4 * i)).collect::<Result<Vec<u32>, _>>()?;
            zones.push((zone, idx));
        }
        Ok(Self { zones })
    }
}

#[derive(Debug, Clone, PartialEq)]
pub struct ArticleGeometry {
    pub name: String,
    pub base: Option<Base>,
    /// First `tr` matrix (4×4 row-major, translation in row 3) — placement of tracks' placed objects.
    pub transform: Option<[f32; 16]>,
    /// All `tr` parts by index; cars carry one per LOD (`tr#lod`), see RE/notes/car-model.md.
    pub transforms: Vec<(u8, [f32; 16])>,
    pub primitives: Vec<Primitive>,
}

impl ArticleGeometry {
    /// `tr` for a given LOD (exact index, else the first one).
    pub fn transform_for_lod(&self, lod: u8) -> Option<[f32; 16]> {
        self.transforms.iter().find(|(i, _)| *i == lod).or(self.transforms.first()).map(|t| t.1)
    }
}

impl Crp {
    /// Article count declared in the header (`+4 >> 5`).
    pub fn article_count(&self) -> u32 {
        self.header_a >> 5
    }
}

#[cfg(test)]
mod constant_tests {
    use super::*;

    /// The named tags, stream kinds, primitive types and layer classes are the literals the parser
    /// carried before they were named.
    #[test]
    fn named_constants_keep_their_literal_values() {
        let level: [(&[u8; 4], &[u8; 4]); 9] = [
            (tags::TRAK, b"Trak"),
            (tags::CAR, b"Car "),
            (tags::ARTI, b"Arti"),
            (tags::RMTH, b"RMth"),
            (tags::ANQT, b"Anqt"),
            (tags::BASE, b"Base"),
            (tags::NAME, b"Name"),
            (tags::BNDP, b"BndP"),
            (tags::WNDO, b"Wndo"),
        ];
        assert!(level.iter().all(|(a, b)| a == b));
        let part: [(&[u8; 2], &[u8; 2]); 12] = [
            (tags::MT, b"mt"),
            (tags::SN, b"sn"),
            (tags::SF, b"sf"),
            (tags::TR, b"tr"),
            (tags::PR, b"pr"),
            (tags::DZ, b"dz"),
            (tags::VT, b"vt"),
            (tags::NM, b"nm"),
            (tags::UV, b"uv"),
            (tags::DF, b"df"),
            (tags::IV, b"Iv"),
            (tags::IU, b"Iu"),
        ];
        assert!(part.iter().all(|(a, b)| a == b));
        assert_eq!([stream_kind::VT, stream_kind::NM, stream_kind::UV, stream_kind::DF], [0, 1, 2, 3]);
        assert_eq!(NO_SLOT, 0xFFFF_FFFF);
        assert_eq!([prim_type::STRIP, prim_type::LIST, prim_type::QUADS], [1, 3, 4]);
        assert_eq!(
            [layer_class::STATE, layer_class::UV_ANIMATE, layer_class::VERTEX_LIGHT, layer_class::VERTEX_LIGHT_OPAQUE, layer_class::UV_LIGHT, layer_class::AMBIENT, layer_class::VERTEX_LIGHT_AMBIENT],
            [8, 0x8001, 0x8002, 0x8003, 0x8004, 0x8007, 0x8011]
        );
    }
}

#[cfg(test)]
mod header_walk_tests {
    use super::*;

    /// A file shaped as ZModeler 1.07b writes them: magic `"Car\0"`, two unused `Arti`-tagged
    /// entries (with offsets far past the file) before the table, which the header's `c = 3`
    /// skips; one article and one `BndP` record.
    fn zmodeler_like() -> Vec<u8> {
        let mut d = Vec::new();
        let mut put = |w: &[u32]| w.iter().for_each(|v| d.extend_from_slice(&v.to_le_bytes()));
        let tag = |t: &[u8; 4]| u32::from_le_bytes([t[3], t[2], t[1], t[0]]);
        put(&[u32::from_le_bytes(*b"\0raC"), (1 << 5) | 0x1A, 1, 3]);
        put(&[tag(b"Arti"), 0x1A, 0xB4, 0x9E_E80C]); // entry 0: unused
        put(&[tag(b"Arti"), 0x1A, 0x164, 0xF]); // entry 1: unused
        put(&[tag(b"Arti"), 0x1A, 1, 2]); // entry 2: the article, its run at entry 4
        put(&[tag(b"BndP"), (24 << 8) | 0xFA, 1, 32]); // entry 3 → file offset 96
        put(&[tag(b"Name"), (8 << 8) | 0xFA, 0, 40]); // entry 4 → file offset 120
        put(&[2, 7, 1.0f32.to_bits(), 2.0f32.to_bits(), 3.0f32.to_bits(), 1.0f32.to_bits()]);
        d.extend_from_slice(b"body\0\0\0\0");
        d
    }

    #[test]
    fn the_child_table_is_found_where_the_header_puts_it() {
        let d = zmodeler_like();
        let c = Crp::parse(&d).unwrap();
        assert_eq!(c.kind, CrpKind::Other(*b"Car\0"));
        assert_eq!(c.level.iter().map(|e| (e.entry_index(), e.tag_str())).collect::<Vec<_>>(), [(2, "Arti".to_string()), (3, "BndP".to_string())]);
        let arts = c.articles(&d).unwrap();
        assert_eq!(arts.len(), 1);
        assert_eq!(c.entry_string(&d, arts[0].level(tags::NAME).unwrap()).unwrap(), "body");
        let b = c.bound_points(&d).unwrap();
        assert_eq!((b[0].style_slot, b[0].style_value, b[0].points.clone()), (2, 7, vec![[1.0, 2.0, 3.0]]));
        assert!(c.window_points(&d).unwrap().is_empty());
    }

    #[test]
    fn a_header_without_a_relative_table_is_refused() {
        let mut d = zmodeler_like();
        d[4] &= !2;
        assert!(Crp::parse(&d).is_err());
        let mut d = zmodeler_like();
        d[12] = 0;
        assert!(Crp::parse(&d).is_err());
        let mut d = zmodeler_like();
        d[8] = 50; // more children than the file holds
        assert!(Crp::parse(&d).is_err());
    }
}

#[cfg(test)]
mod render_method_tests {
    use super::*;

    /// A two-pass method laid out as monaco1's `Opaque`: pass 1 builds `df` (mask 8) or `Am`
    /// (mask 0x10) and an `Rs`, pass 2 (option mask 8) its own `Rs`; two data blocks follow.
    fn opaque_like() -> Vec<u8> {
        let mut b = b"Opaque\0\0\0\0\0\0\0\0\0\0".to_vec();
        let words: Vec<u32> = [
            vec![2, 4, 2],                                                    // passes, ops, blocks
            vec![0, 3, 0, 1, 3, 1, 8, 3],                                     // the two passes
            vec![0x6466_0001, 6, 2, 8, 0x416D_0001, 0x8011, 1, 0x10],         // `df`, `Am`
            vec![0x5273_0001, 8, 0, 0, 0x5273_0003, 8, 0, 0],                 // the two `Rs`
            vec![0x416D_0001, 0, 4, 0, 0x5273_0003, 4, 24, 0],                // block records
            vec![0xFFFF_FFFF, 0, 2, 0xFFFF_FFFF, 1, 0, 0xFFFF_FFFF],          // their data
        ]
        .concat();
        words.iter().for_each(|v| b.extend_from_slice(&v.to_le_bytes()));
        b
    }

    #[test]
    fn parses_ops_and_blocks() {
        let m = RenderMethod::parse(&opaque_like(), 0).unwrap();
        assert_eq!(m.name, "Opaque");
        assert_eq!(m.passes[1], RenderPass { first: 3, count: 1, mask: 8 });
        assert_eq!(m.ops[1], RenderOp { key: 0x416D_0001, class: 0x8011, param: 1, mask: 0x10 });
        assert_eq!(m.block(0x416D_0001), Some(&[0xFF, 0xFF, 0xFF, 0xFF][..]));
        let rs: Vec<i32> = m.block(0x5273_0003).unwrap().chunks_exact(4).map(|c| read_i32(c, 0)).collect();
        assert_eq!(rs, [0, 2, -1, 1, 0, -1]);
        assert!(m.block(0x5273_0001).is_none());
    }

    #[test]
    fn op_and_pass_masks_select_ops() {
        let m = RenderMethod::parse(&opaque_like(), 0).unwrap();
        let classes = |flags, mask| m.built_ops(flags, mask).map(|o| o.class).collect::<Vec<_>>();
        // bit 8 builds the colour stream, bit 0x10 the `Am` op; pass 2 only under render flag 8
        assert_eq!(classes(1, 0x30008), [6, 8]);
        assert_eq!(classes(1, 0x30010), [0x8011, 8]);
        assert_eq!(classes(9, 0x30010), [0x8011, 8, 8]);
    }
}
