//! Diagnostic: which car materials build the `$n` op (`RMth` class 0x8008, key 0x246E0001) that feeds the
//! back-face test 0x449390: per file, counts by (render method, `$n` op built, `Rs` cull).
//! `plane_cull <car.crp>…`
use std::collections::BTreeMap;

fn main() {
    let mut all: BTreeMap<(String, bool, i32), usize> = BTreeMap::new();
    for p in std::env::args().skip(1) {
        let raw = std::fs::read(&p).unwrap();
        let data = nfs_formats::refpack::maybe_decompress(&raw).unwrap();
        let crp = nfs_formats::crp::Crp::parse(&data).unwrap();
        let methods = crp.render_methods(&data).unwrap();
        for m in crp.materials(&data).unwrap() {
            let planes = methods.iter().find(|r| r.name == m.render_method).is_some_and(|r| r.built_ops(u32::MAX, m.op_mask).any(|o| o.key == 0x246E_0001));
            *all.entry((m.render_method.clone(), planes, m.rs.map_or(-1, |r| r[3]))).or_default() += 1;
        }
        // the articles that also morph (`Base+77`) or crush (`Base+78 & 8`), by whether their materials build the op
        if std::env::var_os("ARTS").is_some() {
            let mats = crp.materials(&data).unwrap();
            for a in crp.articles(&data).unwrap() {
                let Ok(g) = crp.article_geometry(&data, &a) else { continue };
                let Some(b) = g.base.as_ref() else { continue };
                let on = g.primitives.iter().filter(|p| mats[p.material as usize].op_mask & 0x20 != 0).count();
                if b.anim > 0 {
                    println!("{} {:<18} anim {} crush {} prims {} with $n {on}", p.rsplit('/').next().unwrap(), g.name, b.anim, b.draw_bytes[0] & 8 != 0, g.primitives.len());
                }
            }
        }
        if std::env::var_os("OPS").is_some() {
            for r in &methods {
                println!("{}", r.name);
                for o in &r.ops {
                    println!("  key {:08X} class {:04X} param {:X} mask {:X}", o.key, o.class, o.param, o.mask);
                }
            }
        }
    }
    for ((m, planes, cull), n) in all {
        println!("{m:<14} $n={planes:<5} cull={cull:<2} {n}");
    }
}
