//! Diagnostic: the two sweeps of `R3DCarLOD::draw` 0x43C830 over car / room `.crp` files. Sweep 0 draws a part's primitives
//! whose `pr` flags bit 0 is clear; sweep 1 (0x43C896…0x43C8A6, 0x43CB55…0x43CB62) only the parts whose `Base` flags bit 0
//! is set, and of them the primitives with the bit. Per file: primitives drawn late, primitives never drawn (the bit
//! without the part's), and the articles that have late primitives.
//! Usage: `latesweep <crp>…`.
use nfs_formats::refpack;
fn main() {
    for p in std::env::args().skip(1) {
        let Ok(raw) = std::fs::read(&p) else { continue };
        let Ok(data) = refpack::maybe_decompress(&raw) else { continue };
        let Ok(crp) = nfs_formats::crp::Crp::parse(&data) else { continue };
        let (mut early, mut late, mut never) = (0usize, 0usize, 0usize);
        let mut names = std::collections::BTreeSet::new();
        for a in crp.articles(&data).unwrap_or_default() {
            let Ok(g) = crp.article_geometry(&data, &a) else { continue };
            let part_late = g.base.as_ref().is_some_and(|b| b.flags & 1 != 0);
            for pr in &g.primitives {
                match (pr.flags & 1 != 0, part_late) {
                    (false, _) => early += 1,
                    (true, true) => {
                        late += 1;
                        names.insert(g.name.trim().to_string());
                    }
                    (true, false) => never += 1,
                }
            }
        }
        let f = std::path::Path::new(&p).file_name().map(|s| s.to_string_lossy().into_owned()).unwrap_or_default();
        println!("{f}: early {early} late {late} never {never} late parts {names:?}");
    }
}
