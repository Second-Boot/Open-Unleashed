//! PORT-DEVIATION D75: a `.TINYCAR` (Gulliver) car whose `.crp` holds no aerial (`Ant`) wears a related car's. The GT1 and the
//! police cars of the shipped data and the repack's bonus 959 / 928 have none at any LOD. The part, its texture and its bend (animation 7) are the
//! donor's own; only its height is moved, to the wearer's body at the same place. Every car has one.
use super::*;

/// The car whose aerial `model` wears: the same body where there is one, else the nearest shape; the 993 for a car unknown here.
fn donor(model: &str) -> &'static str {
    let m = model.to_ascii_lowercase();
    match m.as_str() {
        "928" => "944",
        "f901" => "901",
        "f996" => "996",
        "fboxster" => "boxster",
        _ if m.starts_with("cop356") => "356a",
        _ if m.starts_with("cop930") => "930",
        _ => "993",
    }
}

/// The GT1's own article of the type is empty.
fn is_aerial(g: &nfs_formats::crp::ArticleGeometry) -> bool {
    !g.primitives.is_empty() && g.base.as_ref().is_some_and(|b| b.tag[0] == 0x3A)
}

/// The height of the body's top over `(x, z)`, model space: the body-pass parts of the finest race LOD the car has, the wings
/// left out (an aerial stands on the body).
fn body_top(car: &CarAssets, style: &nfs_assets::car::CarStyle, x: f32, z: f32) -> Option<f32> {
    let arts = car.crp.articles(&car.crp_data).ok()?;
    let mut top: Option<f32> = None;
    for a in &arts {
        let Ok(g) = car.crp.article_geometry(&car.crp_data, a) else { continue };
        let Some(b) = g.base.as_ref() else { continue };
        let name = g.name.to_ascii_lowercase();
        if !style.article_enabled(b.tag[0], b.tag[1]) || b.draw_bytes[0] & 0x10 == 0 || matches!(b.tag[0], 0x0D | 0x0E | 0x3A) || name.contains("spoil") || name.contains("wing") {
            continue;
        }
        let Some(lod) = (2..=5u8).find(|l| g.primitives.iter().any(|p| p.lod == *l)) else { continue };
        let tr = g.transforms.iter().find(|(i, _)| *i == lod).map_or(Mat4::IDENTITY, |t| Mat4::from_cols_array(&t.1));
        let mut skipped = 0;
        for mm in nfs_assets::mesh::car_article_meshes(&g, lod, &mut skipped) {
            let at = |i: u32| tr.transform_point3(Vec3::from(mm.mesh.vertices[i as usize].position));
            for t in mm.mesh.indices.chunks_exact(3) {
                if let Some(y) = height_in(at(t[0]), at(t[1]), at(t[2]), x, z) {
                    top = Some(top.map_or(y, |o: f32| o.max(y)));
                }
            }
        }
    }
    top
}

/// The height of the triangle over `(x, z)`, `None` outside it or on edge.
fn height_in(a: Vec3, b: Vec3, c: Vec3, x: f32, z: f32) -> Option<f32> {
    let d = (b.z - c.z) * (a.x - c.x) + (c.x - b.x) * (a.z - c.z);
    if d.abs() < 1e-9 {
        return None;
    }
    let u = ((b.z - c.z) * (x - c.x) + (c.x - b.x) * (z - c.z)) / d;
    let v = ((c.z - a.z) * (x - c.x) + (a.x - c.x) * (z - c.z)) / d;
    let w = 1.0 - u - v;
    (u >= 0.0 && v >= 0.0 && w >= 0.0).then_some(a.y * u + b.y * v + c.y * w)
}

/// What the donor's aerial adds to a model: its parts, and the animation 7 of theirs.
pub(super) struct Worn {
    pub(super) parts: CarParts,
    pub(super) morph: Vec<MorphPart>,
    pub(super) length: u32,
}

/// The donor's aerial for `car`, `None` when the donor cannot be read.
pub(super) fn wear(r: &mut Renderer, car: &CarAssets, style: &nfs_assets::car::CarStyle, paths: &nfs_assets::GamePaths, lod: u8, paint: nfs_assets::car::Paint, env: CarEnv) -> anyhow::Result<Option<Worn>> {
    let name = donor(&car.model);
    if name.eq_ignore_ascii_case(&car.model) {
        return Ok(None);
    }
    let mut from = CarAssets::load(paths, name)?;
    from.tiny = true;
    let from_style = CarModel::model_style(&from, style.night, Some(0), None);
    let materials = from.crp.materials(&from.crp_data)?;
    let arts = from.crp.articles(&from.crp_data)?;
    let Some((ai, a, g)) = arts.iter().enumerate().find_map(|(ai, a)| from.crp.article_geometry(&from.crp_data, a).ok().filter(is_aerial).map(|g| (ai, a, g))) else { return Ok(None) };
    // its foot: the lowest vertex of any LOD (the parts have no transform of their own)
    let mut skipped = 0;
    let points: Vec<Vec3> = (1..=7u8).flat_map(|l| nfs_assets::mesh::car_article_meshes(&g, l, &mut skipped)).flat_map(|m| m.mesh.vertices.into_iter().map(|v| Vec3::from(v.position))).collect();
    let Some(foot) = points.iter().copied().min_by(|a, b| a.y.total_cmp(&b.y)) else { return Ok(None) };
    // moved with the body under it; a wearer narrower or shorter there takes it a little further in
    let stands = body_top(&from, &from_style, foot.x, foot.z).unwrap_or(foot.y);
    let shift = (0..12).map(|i| 1.0 - i as f32 * 0.04).find_map(|k| body_top(car, style, foot.x * k, foot.z * k).map(|y| Vec3::new(foot.x * (k - 1.0), y - stands, foot.z * (k - 1.0)))).unwrap_or(Vec3::ZERO);
    tracing::info!(model = %car.model, donor = name, ?shift, "aerial of a related car (PORT-DEVIATION D75)");

    // only the pages the aerial reads are uploaded
    let used: Vec<usize> = g.primitives.iter().filter_map(|p| materials.get(p.material as usize)).map(|m| m.page_index() as usize).collect();
    let (pages, _) = from.build_pages_hd(paths, paint, &from_style, None)?;
    let page_tex: Vec<(nfs_renderer::TextureId, bool)> = pages
        .iter()
        .enumerate()
        .map(|(i, p)| {
            let soft = p.is_window || p.is_alpha;
            (if used.contains(&i) { r.upload_texture_generated(p.width, p.height, &p.cache_rgba(), nfs_renderer::MipAlpha::for_texture(!soft)) } else { nfs_renderer::TextureId::default() }, soft)
        })
        .collect();
    let mut mats = MaterialCache { car: &from, env, materials, page_tex: &page_tex, ids: HashMap::new(), light: MaterialMap::default(), shadowed: MaterialSet::default(), twins_only: false };
    let mut acc = CarAccum::default();
    acc.add_article(r, &mut mats, &from, &from_style, lod, ai, a)?;
    let CarAccum { mut lists, mut morph, anim_length, .. } = acc;
    for (_, _, local) in &mut lists.body {
        *local = Mat4::from_translation(shift) * *local;
    }
    Ok(Some(Worn { parts: lists, morph: std::mem::take(&mut morph[7]), length: anim_length[7] }))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_triangle_gives_its_height_inside_only() {
        let (a, b, c) = (Vec3::new(0.0, 1.0, 0.0), Vec3::new(2.0, 3.0, 0.0), Vec3::new(0.0, 1.0, 2.0));
        assert!((height_in(a, b, c, 0.5, 0.5).expect("inside") - 1.5).abs() < 1e-6);
        assert_eq!(height_in(a, b, c, 2.0, 2.0), None);
    }

    /// Every car a player can race has an aerial: its own, or a donor that has one.
    #[test]
    fn every_car_without_an_aerial_has_a_donor_with_one() {
        let Some(root) = nfs_devdata::dev_game_root() else { return };
        let dir = root.join("GameData/CarModel");
        let has = |m: &str| {
            let c = CarAssets::load_in(&dir, m).expect("model");
            c.crp.articles(&c.crp_data).expect("articles").iter().any(|a| c.crp.article_geometry(&c.crp_data, a).is_ok_and(|g| is_aerial(&g)))
        };
        for m in ["gt1", "f901", "f996", "fboxster", "cop356", "cop356_german", "cop930", "cop993", "959", "928"] {
            if dir.join(format!("{m}.crp")).exists() {
                assert!(!has(m) && has(donor(m)), "{m} -> {}", donor(m));
            }
        }
    }
}
