//! INI-style text files used throughout the game data: `Track/<t>.map`, `CarModel/<c>.tpg`,
//! `CarModel/<c>.clr`, `FEData/Layouts/*.lay`.
//!
//! Status: CONFIRMED text grammar (`[section]`, `key=value`, CRLF, `;`/`//` comments observed in
//! `.lay`). Duplicate keys inside a section are preserved in order (`.map` repeats `texture1=`).

#[derive(Debug, Clone, Default, PartialEq)]
pub struct IniSection {
    pub name: String,
    pub entries: Vec<(String, String)>,
}

impl IniSection {
    pub fn get(&self, key: &str) -> Option<&str> {
        self.entries.iter().find(|(k, _)| k.eq_ignore_ascii_case(key)).map(|(_, v)| v.as_str())
    }
    pub fn get_all<'a>(&'a self, key: &'a str) -> impl Iterator<Item = &'a str> + 'a {
        self.entries.iter().filter(move |(k, _)| k.eq_ignore_ascii_case(key)).map(|(_, v)| v.as_str())
    }
    pub fn get_f32(&self, key: &str) -> Option<f32> {
        self.get(key)?.trim().parse().ok()
    }
    pub fn get_i64(&self, key: &str) -> Option<i64> {
        self.get(key)?.trim().parse().ok()
    }
    /// A key read the way the original's ini object reads an integer: **0x523AD0** finds the value
    /// (0x5240A0) and hands it to the CRT's `atol` (0x5A1F4A → 0x5A1EBF) — leading white space,
    /// an optional sign, then decimal digits up to the first other character, 0 when there are
    /// none, 32-bit wrap-around. `None` only when the key is absent (the caller's default).
    /// What a mod's `.tpg` writes after a value — `type1=0 ;0 - roof|1 - no roof`, a tab and a
    /// comment — is read as the number in front, where [`IniSection::get_i64`] sees no number.
    pub fn get_atol(&self, key: &str) -> Option<i64> {
        Some(atol(self.get(key)?))
    }
    /// Parse a comma-separated list of floats (e.g. `tint=1.0,0.57,0.57,0.57`).
    pub fn get_f32_list(&self, key: &str) -> Option<Vec<f32>> {
        self.get(key)?.split(',').map(|s| s.trim().parse().ok()).collect()
    }
}

/// The CRT's `atol` (0x5A1EBF): white space (`isspace`: space, `\t`…`\r`) skipped, one `-` / `+`,
/// then the decimal digits up to the first other byte, accumulated in 32 bits with wrap-around.
pub fn atol(s: &str) -> i64 {
    let b = s.as_bytes();
    let mut i = 0;
    while i < b.len() && (b[i] == b' ' || (0x09..=0x0D).contains(&b[i])) {
        i += 1;
    }
    let neg = b.get(i) == Some(&b'-');
    if matches!(b.get(i), Some(b'-' | b'+')) {
        i += 1;
    }
    let mut v: i32 = 0;
    while let Some(d) = b.get(i).filter(|c| c.is_ascii_digit()) {
        v = v.wrapping_mul(10).wrapping_add(i32::from(d - b'0'));
        i += 1;
    }
    i64::from(if neg { v.wrapping_neg() } else { v })
}

#[derive(Clone, Default)]
pub struct Ini {
    pub sections: Vec<IniSection>,
    /// Lower-cased ASCII section name -> index of the first section of that name, built by the
    /// first [`Ini::section`] call (`.tpg` / `.map` files have hundreds of sections and the car
    /// page builder looks several up per texture). `sections` is not edited after parsing.
    index: std::sync::OnceLock<std::collections::HashMap<String, usize>>,
}

// `Debug` and `PartialEq` are what they were before the lookup index existed: the sections alone.
impl std::fmt::Debug for Ini {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Ini").field("sections", &self.sections).finish()
    }
}

impl PartialEq for Ini {
    fn eq(&self, other: &Self) -> bool {
        self.sections == other.sections
    }
}

impl Ini {
    pub fn parse(text: &str) -> Self {
        let mut sections: Vec<IniSection> = Vec::new();
        for raw in text.lines() {
            let line = raw.trim();
            if line.is_empty() || line.starts_with(';') || line.starts_with("//") || line.starts_with('#') {
                continue;
            }
            if let Some(rest) = line.strip_prefix('[') {
                let name = rest.trim_end_matches(']').trim().to_string();
                sections.push(IniSection { name, entries: Vec::new() });
                continue;
            }
            if let Some((k, v)) = line.split_once('=') {
                if sections.is_empty() {
                    sections.push(IniSection::default());
                }
                sections.last_mut().unwrap().entries.push((k.trim().to_string(), v.trim().to_string()));
            }
        }
        Self { sections, index: Default::default() }
    }

    /// The first section called `name`, ignoring ASCII case.
    pub fn section(&self, name: &str) -> Option<&IniSection> {
        let index = self.index.get_or_init(|| {
            let mut m = std::collections::HashMap::with_capacity(self.sections.len());
            for (i, s) in self.sections.iter().enumerate() {
                m.entry(s.name.to_ascii_lowercase()).or_insert(i);
            }
            m
        });
        index.get(&name.to_ascii_lowercase()).map(|&i| &self.sections[i])
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn parses_sections_and_duplicates() {
        let ini = Ini::parse("[header]\r\ncount=2\r\n[section0]\r\ntexture1=1\r\ntexture1=2\r\ntint=1,0.5\r\n");
        assert_eq!(ini.section("header").unwrap().get_i64("count"), Some(2));
        let s = ini.section("section0").unwrap();
        assert_eq!(s.get_all("texture1").collect::<Vec<_>>(), vec!["1", "2"]);
        assert_eq!(s.get_f32_list("tint"), Some(vec![1.0, 0.5]));
    }

    /// The 914/6 GT mod's `.tpg` writes a tab and a comment after its style values.
    #[test]
    fn atol_reads_the_number_in_front_of_a_comment() {
        let ini = Ini::parse("[style2]\r\ncount=2\r\ngeometry1=1\t\t\r\ntype1=0\t\t\t;0 - roof|1 - no roof\r\n[file1.rnum]\r\nracedecal=1\t\t;0 - off|1 - on\r\nx=abc\r\n");
        let s = ini.section("style2").unwrap();
        assert_eq!((s.get_atol("geometry1"), s.get_atol("type1"), s.get_atol("type2")), (Some(1), Some(0), None));
        let r = ini.section("file1.rnum").unwrap();
        assert_eq!((r.get_i64("racedecal"), r.get_atol("racedecal"), r.get_atol("x")), (None, Some(1), Some(0)));
        assert_eq!((atol("  -12x"), atol("+7"), atol(""), atol("4294967297")), (-12, 7, 0, 1));
    }

    #[test]
    fn section_lookup_ignores_ascii_case_and_takes_the_first_of_a_name() {
        let ini = Ini::parse("[File1.Details]\r\ntpage=1\r\n[file1.details]\r\ntpage=2\r\n[Other]\r\nx=1\r\n");
        assert_eq!(ini.section("FILE1.DETAILS").unwrap().get_i64("tpage"), Some(1));
        assert_eq!(ini.section("other").unwrap().get("x"), Some("1"));
        assert!(ini.section("missing").is_none());
        // the linear scan the index replaces
        for name in ["file1.details", "OTHER", "nope", ""] {
            let scan = ini.sections.iter().find(|s| s.name.eq_ignore_ascii_case(name));
            assert_eq!(ini.section(name), scan, "{name:?}");
        }
        assert_eq!(ini, Ini::parse("[File1.Details]\r\ntpage=1\r\n[file1.details]\r\ntpage=2\r\n[Other]\r\nx=1\r\n"));
    }
}
