//! `GameData/Render/flare.dat` — the flare definitions a track's kind-2 `ef` parts name
//! (`RE/notes/crp-geometry.md` §8). The loader 0x4522B0 / 0x452120 keeps them in `[0x61BCC0]`,
//! searched by 0x452510 on the id.
//!
//! A record is **0x8C** bytes: `+0` the id (a FourCC dword, compared as stored), `+4` / `+8` the
//! two layers' textures — FourCCs stored byte-reversed, which 0x452120 swaps (`KIPS` → `SPIK`)
//! before looking the texture up, `"null"` for none (0x452132) — `+0x1C` / `+0x20` the layers'
//! colours (ARGB), `+0x34` / `+0x38` their sizes (the draw takes a tenth, 0x451BFA), `+0x4C` the
//! flags, `+0x50` the blink phase, `+0x54` the ticks on and `+0x58` the ticks off.

pub const RECORD: usize = 0x8C;

#[derive(Debug, Clone, PartialEq)]
pub struct FlareDef {
    /// `+0`, the id as the file stores it (the `ef` part's `+0x1C` is compared against it)
    pub id: u32,
    /// the two layers' texture names, already swapped the loader's way; `None` for `"null"`
    pub textures: [Option<String>; 2],
    pub colours: [u32; 2],
    pub sizes: [f32; 2],
    pub flags: u32,
    pub phase: i32,
    pub on: i32,
    pub off: i32,
}

use crate::bytes::{read_f32, read_i32, read_u32};

/// Every whole record of the file, in file order.
pub fn parse(data: &[u8]) -> Vec<FlareDef> {
    data.chunks_exact(RECORD)
        .map(|r| {
            let tex = |o: usize| {
                let v = read_u32(r, o);
                // 0x452132: the stored dword "llun" read little-endian is 0x6E756C6C
                if v == 0x6E75_6C6C {
                    return None;
                }
                let b = v.swap_bytes().to_le_bytes();
                Some(b.iter().map(|&c| c as char).collect::<String>())
            };
            FlareDef {
                id: read_u32(r, 0),
                textures: [tex(4), tex(8)],
                colours: [read_u32(r, 0x1C), read_u32(r, 0x20)],
                sizes: [read_f32(r, 0x34), read_f32(r, 0x38)],
                flags: read_u32(r, 0x4C),
                phase: read_i32(r, 0x50),
                on: read_i32(r, 0x54),
                off: read_i32(r, 0x58),
            }
        })
        .collect()
}

/// A track's `flare.dat` records with the lookups by id kept beside them (what 0x452510 does by a search on the id, here once
/// per race): the FIRST record of an id, and the first record of an id that has a texture on either layer.
#[derive(Debug, Clone, Default)]
pub struct FlareTable {
    defs: Vec<FlareDef>,
    first: std::collections::HashMap<u32, usize>,
    textured: std::collections::HashMap<u32, usize>,
}

impl FlareTable {
    pub fn new(defs: Vec<FlareDef>) -> Self {
        let mut first = std::collections::HashMap::new();
        let mut textured = std::collections::HashMap::new();
        for (k, d) in defs.iter().enumerate() {
            first.entry(d.id).or_insert(k);
            if d.textures.iter().any(|t| t.is_some()) {
                textured.entry(d.id).or_insert(k);
            }
        }
        Self { defs, first, textured }
    }

    /// The records in file order.
    pub fn iter(&self) -> std::slice::Iter<'_, FlareDef> {
        self.defs.iter()
    }

    pub fn is_empty(&self) -> bool {
        self.defs.is_empty()
    }

    /// The first record of `id`.
    pub fn first(&self, id: u32) -> Option<&FlareDef> {
        self.first.get(&id).map(|&k| &self.defs[k])
    }

    /// The first record of `id` that has a texture (0x452260, 0x452100: a record with no texture at all is dropped).
    pub fn textured(&self, id: u32) -> Option<&FlareDef> {
        self.textured.get(&id).map(|&k| &self.defs[k])
    }
}

impl FlareDef {
    /// 0x4519B3…0x4519E7: a flare with an on or off time shows while
    /// `(phase + (flags & 0x10 ? the part's own phase : 0) + gGameTick) mod (on + off) ≤ on`
    /// (an unsigned division, a signed compare).
    pub fn lit(&self, part_phase: u32, tick: u32) -> bool {
        if self.on == 0 && self.off == 0 {
            return true;
        }
        let own = if self.flags & 0x10 != 0 { part_phase } else { 0 };
        let t = (self.phase as u32).wrapping_add(own).wrapping_add(tick);
        let period = (self.on as u32).wrapping_add(self.off as u32);
        if period == 0 {
            return true;
        }
        ((t % period) as i32) <= self.on
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn record_and_blink() {
        let mut r = vec![0u8; RECORD];
        r[0..4].copy_from_slice(b"ypml");
        r[4..8].copy_from_slice(b"RALG");
        r[8..12].copy_from_slice(b"llun");
        r[0x1C..0x20].copy_from_slice(&0xB5FF_FFFFu32.to_le_bytes());
        r[0x34..0x38].copy_from_slice(&8.7f32.to_le_bytes());
        r[0x4C] = 4;
        r[0x54] = 21;
        r[0x58] = 50;
        let d = &parse(&r)[0];
        assert_eq!(d.id, u32::from_le_bytes(*b"ypml"));
        assert_eq!(d.textures, [Some("GLAR".to_string()), None]);
        assert_eq!((d.colours[0], d.sizes[0], d.flags), (0xB5FF_FFFF, 8.7, 4));
        assert!(d.lit(0, 0) && d.lit(0, 21) && !d.lit(0, 22) && !d.lit(0, 70) && d.lit(0, 71));
    }

    /// Characterisation guard: three records of a deterministic byte pattern (negative phase /
    /// on / off, a `"null"` layer, a trailing partial record ignored), the whole output hashed.
    #[test]
    fn parse_output_is_pinned() {
        let mut d = vec![0u8; RECORD * 3 + 5];
        for (i, b) in d.iter_mut().enumerate() {
            *b = (i.wrapping_mul(131) ^ (i >> 3)) as u8;
        }
        d[RECORD + 8..RECORD + 12].copy_from_slice(b"llun");
        d[RECORD + 0x50..RECORD + 0x54].copy_from_slice(&(-7i32).to_le_bytes());
        d[RECORD + 0x58..RECORD + 0x5C].copy_from_slice(&(-1i32).to_le_bytes());
        let defs = parse(&d);
        assert_eq!(defs.len(), 3);
        let h = format!("{defs:?}").bytes().fold(0xcbf2_9ce4_8422_2325u64, |h, b| (h ^ b as u64).wrapping_mul(0x0100_0000_01b3));
        assert_eq!(h, PIN);
    }

    const PIN: u64 = 1909061371421202550;

    /// The table's lookups are what `iter().find` gave: the first record of an id, and the first one of it with a texture.
    #[test]
    fn the_table_finds_what_a_search_on_the_id_finds() {
        let def = |id: u32, a: Option<&str>, on: i32| FlareDef { id, textures: [a.map(str::to_string), None], colours: [0; 2], sizes: [0.0; 2], flags: 0, phase: 0, on, off: 0 };
        let defs = vec![def(1, None, 10), def(1, Some("A"), 20), def(2, Some("B"), 30), def(1, Some("C"), 40)];
        let t = FlareTable::new(defs.clone());
        for id in [1, 2, 3] {
            assert_eq!(t.first(id), defs.iter().find(|d| d.id == id));
            assert_eq!(t.textured(id), defs.iter().find(|d| d.id == id && d.textures.iter().any(|x| x.is_some())));
        }
        assert_eq!((t.first(1).map(|d| d.on), t.textured(1).map(|d| d.on)), (Some(10), Some(20)));
        assert!(FlareTable::default().is_empty() && !t.is_empty() && t.iter().count() == 4);
    }
}
