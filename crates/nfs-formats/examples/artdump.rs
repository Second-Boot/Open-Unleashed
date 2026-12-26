//! Diagnostic: every article of a car `.crp` with its part tag, `Base` bytes, centre / box, the
//! `tr` of LOD 1 and, per primitive of LOD 1, its material (render method, texture page, `Rs`).
//! Usage: `artdump <crp> [name filter]`.
use nfs_formats::refpack;
fn main() {
    let a: Vec<String> = std::env::args().collect();
    let raw = std::fs::read(&a[1]).unwrap();
    let data = refpack::maybe_decompress(&raw).unwrap();
    let crp = nfs_formats::crp::Crp::parse(&data).unwrap();
    let mats = crp.materials(&data).unwrap_or_default();
    let filt = a.get(2).cloned().unwrap_or_default();
    for (i, art) in crp.articles(&data).unwrap_or_default().iter().enumerate() {
        let Ok(g) = crp.article_geometry(&data, art) else { continue };
        if !filt.is_empty() && !g.name.contains(&filt) {
            continue;
        }
        let Some(b) = &g.base else { println!("{i:3} {:?} (no base)", g.name); continue };
        println!(
            "{i:3} {:?} tag {:?} flags {:#x} mv {} rot {} anim {} draw {:02x?} ctr {:?} min {:?} max {:?}",
            g.name,
            String::from_utf8_lossy(&b.tag),
            b.flags,
            b.move_channel,
            b.rot_channel,
            b.anim,
            b.draw_bytes,
            b.centre,
            b.bbox_min,
            b.bbox_max
        );
        if let Some(d) = art.level(b"Base").and_then(|e| crp.entry_data(&data, e).ok()) {
            println!("      Base+68..+84 {:02x?}", &d[0x44.min(d.len())..0x54.min(d.len())]);
        }
        if let Some(t) = g.transform_for_lod(1) {
            println!("      tr {:?}", t);
        }
        if std::env::var("ARTDUMP_PRIMS").is_ok() {
            for p in g.primitives.iter().filter(|p| p.lod == 1) {
                let mut lo = [f32::MAX; 3];
                let mut hi = [f32::MIN; 3];
                for v in &p.positions {
                    for k in 0..3 {
                        lo[k] = lo[k].min(v[k]);
                        hi[k] = hi[k].max(v[k]);
                    }
                }
                let (mut ulo, mut uhi) = ([f32::MAX; 2], [f32::MIN; 2]);
                for t in &p.uvs {
                    for k in 0..2 {
                        ulo[k] = ulo[k].min(t[k]);
                        uhi[k] = uhi[k].max(t[k]);
                    }
                }
                println!(
                    "      prim type {} flags {:#x} mat {} nv {} ni {} pos {:?}..{:?} uv {:?}..{:?}",
                    p.prim_type,
                    p.flags,
                    p.material,
                    p.positions.len(),
                    p.vertex_indices.len(),
                    lo,
                    hi,
                    ulo,
                    uhi
                );
            }
        }
        let mut seen = std::collections::BTreeSet::new();
        for p in g.primitives.iter().filter(|p| p.lod == 1) {
            if !seen.insert(p.material) {
                continue;
            }
            if let Some(m) = mats.get(p.material as usize) {
                println!(
                    "      mat {} {} tex {:?} page {} cls {:#x} flags {:#x} opm {:#x} refl {} rs {:?}",
                    p.material,
                    m.render_method,
                    m.texture_name(),
                    m.page_index(),
                    m.class,
                    m.flags,
                    m.op_mask,
                    m.reflection,
                    m.rs
                );
            }
        }
    }
}
