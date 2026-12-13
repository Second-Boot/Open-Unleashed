//! Diagnostic: which way a car's rear-facing texture runs across the car (`RE/notes/car-model.md`
//! §13.7). For every LOD-1 triangle-list triangle whose outward face points mostly at +Z (the
//! model's rear; outward = minus the file's cross product, the winding being clockwise seen from
//! outside), it solves `du/dx` in the x-y plane and counts the sign: `-X` = the texture's u runs
//! toward the car's right (−X), which is how every shipped licence plate and trunk decal reads from
//! behind; `+X` = toward the car's left, i.e. mirrored when seen from behind.
//!
//! ```text
//! cargo run -p nfs-formats --example rear_uv_sense -- License,DecalTrunk <car.crp>...
//! cargo run -p nfs-formats --example rear_uv_sense -- uv:0.2,0.44,0.39,0.47 <car.crp>...   # by the page-0 uv rectangle
//! ```
//! Positions are the file's, before the article's `tr` (a car's `tr` carries no mirror: det +1).
use nfs_formats::{crp::Crp, refpack};

fn main() {
    let a: Vec<String> = std::env::args().skip(1).collect();
    let Some(sel) = a.first() else { return eprintln!("usage: rear_uv_sense <Name,Name|uv:u0,u1,v0,v1> <car.crp>...") };
    let rect: Option<Vec<f32>> = sel.strip_prefix("uv:").map(|r| r.split(',').filter_map(|s| s.parse().ok()).collect());
    let names: Vec<&str> = sel.split(',').collect();
    for path in &a[1..] {
        let Ok(raw) = std::fs::read(path) else { continue };
        let Ok(d) = refpack::maybe_decompress(&raw) else { continue };
        let Ok(c) = Crp::parse(&d) else { continue };
        let Ok(mats) = c.materials(&d) else { continue };
        let mut out = Vec::new();
        for art in c.articles(&d).unwrap_or_default() {
            let Ok(g) = c.article_geometry(&d, &art) else { continue };
            if rect.is_none() && !names.contains(&g.name.as_str()) {
                continue;
            }
            let (mut plus, mut minus) = (0, 0);
            for p in g.primitives.iter().filter(|p| p.lod == 1 && p.prim_type == 3) {
                if rect.is_some() && mats.get(p.material as usize).map(|m| m.page_index()) != Some(0) {
                    continue;
                }
                let n = p.vertex_indices.len();
                for t in (0..n.saturating_sub(2)).step_by(3) {
                    let v: Vec<[f32; 3]> = (0..3).map(|k| p.positions[p.vertex_indices[t + k] as usize]).collect();
                    let uv: Vec<[f32; 2]> = (0..3)
                        .map(|k| {
                            let i = if p.uv_indices.is_empty() { p.vertex_indices[t + k] } else { p.uv_indices[t + k] } as usize;
                            p.uvs.get(i).copied().unwrap_or([0.0; 2])
                        })
                        .collect();
                    if let Some(r) = &rect {
                        let (cu, cv) = ((uv[0][0] + uv[1][0] + uv[2][0]) / 3.0, (uv[0][1] + uv[1][1] + uv[2][1]) / 3.0);
                        if r.len() < 4 || cu < r[0] || cu > r[1] || cv < r[2] || cv > r[3] {
                            continue;
                        }
                    }
                    let e1 = [v[1][0] - v[0][0], v[1][1] - v[0][1], v[1][2] - v[0][2]];
                    let e2 = [v[2][0] - v[0][0], v[2][1] - v[0][1], v[2][2] - v[0][2]];
                    let cr = [e1[1] * e2[2] - e1[2] * e2[1], e1[2] * e2[0] - e1[0] * e2[2], e1[0] * e2[1] - e1[1] * e2[0]];
                    let len = (cr[0] * cr[0] + cr[1] * cr[1] + cr[2] * cr[2]).sqrt();
                    if len == 0.0 || -cr[2] / len < 0.7 {
                        continue;
                    }
                    let det = e1[0] * e2[1] - e1[1] * e2[0];
                    if det.abs() < 1e-9 {
                        continue;
                    }
                    let dudx = ((uv[1][0] - uv[0][0]) * e2[1] - (uv[2][0] - uv[0][0]) * e1[1]) / det;
                    if dudx > 1e-3 {
                        plus += 1;
                    } else if dudx < -1e-3 {
                        minus += 1;
                    }
                }
            }
            if plus + minus > 0 {
                out.push(format!("{} +X:{plus} -X:{minus}", g.name));
            }
        }
        let file = std::path::Path::new(path).file_name().map(|f| f.to_string_lossy().into_owned()).unwrap_or_default();
        println!("{file}: {}", out.join(" | "));
    }
}
