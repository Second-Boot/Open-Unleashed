//! Diagnostic: 0x43C1B0's sorted part list of one LOD of a car `.crp` — the articles with a `Base` LOD record for it, in file
//! order, `vc6_sort`ed by the signed `Base+70` byte (`RE/notes/car-model.md`), as `R3DCarLOD::draw` 0x43C830 walks them.
//! Usage: `lodorder <crp> [lod]` (default 1).
use nfs_formats::refpack;
fn main() {
    let a: Vec<String> = std::env::args().collect();
    let lod: u16 = a.get(2).and_then(|s| s.parse().ok()).unwrap_or(1);
    let raw = std::fs::read(&a[1]).unwrap();
    let data = refpack::maybe_decompress(&raw).unwrap();
    let crp = nfs_formats::crp::Crp::parse(&data).unwrap();
    let arts = crp.articles(&data).unwrap_or_default();
    let mut list: Vec<(usize, i8)> = Vec::new();
    for (ai, art) in arts.iter().enumerate() {
        let Some(d) = art.level(b"Base").and_then(|e| crp.entry_data(&data, e).ok()) else { continue };
        if d.len() <= 0x48 {
            continue;
        }
        let u = |o: usize| u32::from_le_bytes(d[o..o + 4].try_into().unwrap()) as usize;
        for k in u(8)..u(12) {
            let o = 0x64 + 12 * k;
            if o + 10 > d.len() {
                break;
            }
            if u16::from_le_bytes([d[o + 8], d[o + 9]]) == lod && !list.iter().any(|&(i, _)| i == ai) {
                list.push((ai, d[0x46] as i8));
            }
        }
    }
    nfs_formats::stl_sort::vc6_sort(&mut list, |x, y| x.1 < y.1);
    for (rank, (ai, key)) in list.iter().enumerate() {
        let name = crp.article_geometry(&data, &arts[*ai]).map(|g| g.name).unwrap_or_default();
        println!("{rank:3} art {ai:3} key {key:3} {name}");
    }
}
