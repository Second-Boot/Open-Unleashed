//! Diagnostic: a car `.crp`'s embedded texture file `k` (0-based, `.tpg` `file(k+1)`): every entry's size and format, and the
//! RGBA of entry `e` over a texel rectangle. Usage: `crptex <crp> <k> [e x0 y0 x1 y1]`.
use nfs_formats::refpack;
fn main() {
    let a: Vec<String> = std::env::args().collect();
    let raw = std::fs::read(&a[1]).unwrap();
    let data = refpack::maybe_decompress(&raw).unwrap();
    let crp = nfs_formats::crp::Crp::parse(&data).unwrap();
    let files = crp.embedded_texture_files(&data).unwrap();
    let k: usize = a[2].parse().unwrap();
    let f = files[k];
    let fsh = nfs_formats::fsh::Fsh::parse(f).unwrap();
    for i in 0..fsh.entries.len() {
        if let Ok(img) = fsh.decode(f, i) {
            println!("entry {i} {:?} {}x{} {:?}", fsh.entry_caption(f, i), img.width, img.height, img.source_format);
        }
    }
    if a.len() > 7 {
        let n = |i: usize| a[i].parse::<u32>().unwrap();
        let img = fsh.decode(f, n(3) as usize).unwrap();
        for y in n(5)..=n(7) {
            let row: Vec<String> = (n(4)..=n(6))
                .map(|x| {
                    let o = ((y * img.width + x) * 4) as usize;
                    format!("{:02x}{:02x}{:02x}/{:3}", img.rgba[o], img.rgba[o + 1], img.rgba[o + 2], img.rgba[o + 3])
                })
                .collect();
            println!("y{y:3}: {}", row.join(" "));
        }
    }
}
