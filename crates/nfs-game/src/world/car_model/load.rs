//! A car model's build: the articles' meshes, materials, lamps and draw lists.

use super::*;

/// 0x43C1B0's part list of each LOD (`list`: the 12-byte records `{article, lod record, Base+70}`
/// in article order, 0x43C2D5…0x43C2F3 — one per admitted article, the first `Base` LOD record for
/// the LOD), with each LOD's part count and its translation-channel gate.
#[derive(Default)]
pub(super) struct LodLists {
    pub(super) list: [Vec<(usize, i8)>; 7],
    pub(super) parts: [u32; 7],
    pub(super) moves: [[bool; 4]; 7],
}

impl LodLists {
    /// Article `ai`'s `Base` LOD records into the lists.
    pub(super) fn admit(&mut self, car: &CarAssets, style: &nfs_assets::car::CarStyle, ai: usize, a: &nfs_formats::crp::Article) {
        // 0x43C1B0's part list of each LOD: the articles the style admits with a `Base` LOD
        // record for it (0x43C2A1…0x43C2C9) — glares included — and, per part, its
        // translation channel `Base+72` into the LOD's gate `+0x14 + 4m` (0x43C66D…0x43C67C)
        if let Some(d) = a.level(b"Base").and_then(|e| car.crp.entry_data(&car.crp_data, e).ok())
            && d.len() > 0x48
            && style.article_enabled(d[0x44], d[0x45])
        {
            let u32_at = |o: usize| bytes::get_u32(d, o).map_or(0, |v| v as usize);
            for k in u32_at(8)..u32_at(12) {
                let o = 0x64 + 12 * k;
                let Some(l) = bytes::get_u16(d, o + 8) else { break };
                let l = l as usize;
                if (1..=7).contains(&l) {
                    if !self.list[l - 1].iter().any(|&(i, _)| i == ai) {
                        self.list[l - 1].push((ai, d[0x46] as i8));
                    }
                    self.parts[l - 1] += 1;
                    if let Ok(m) = usize::try_from(d[0x48] as i8)
                        && m < 4
                    {
                        self.moves[l - 1][m] = true;
                    }
                }
            }
        }
    }
}

/// The parts [`CarModel::upload_with_env`] collects, in article order: the body's (with each
/// one's rotation channel, info and article) and the wheels' (with each one's article).
#[derive(Default)]
pub(super) struct CarParts {
    pub(super) body: Vec<(MeshId, MaterialId, Mat4)>,
    pub(super) body_channel: Vec<u8>,
    pub(super) body_info: Vec<PartInfo>,
    /// each `body` entry's mesh half height: the largest `|y|` of its vertices (ENHANCEMENT E52, [`wall_seam_stretch`])
    pub(super) body_half: Vec<f32>,
    /// each `body` entry's article index, for its place in the LOD list after the loop
    pub(super) body_art: Vec<usize>,
    /// each `body` entry: an aerial part (article type 0x3A), PORT-DEVIATION D71
    pub(super) body_aerial: Vec<bool>,
    /// each `body` entry: the moving wing (article type 6), PORT-DEVIATION D74
    pub(super) body_wing: Vec<bool>,
    pub(super) wheels: Vec<CarWheelModel>,
    pub(super) wheel_art: Vec<usize>,
}

impl CarParts {
    /// The body parts of `other` after this list's own.
    pub(super) fn append_body(&mut self, other: CarParts) {
        self.body.extend(other.body);
        self.body_channel.extend(other.body_channel);
        self.body_info.extend(other.body_info);
        self.body_half.extend(other.body_half);
        self.body_art.extend(other.body_art);
        self.body_aerial.extend(other.body_aerial);
        self.body_wing.extend(other.body_wing);
    }

    /// The parts' draw order from 0x43C1B0's sorted lists, the unlisted parts dropped: returns the
    /// body's order and how many were dropped.
    pub(super) fn order(&mut self, lod_list: &mut [Vec<(usize, i8)>; 7]) -> (Vec<u32>, usize) {
        // 0x43C1B0's sort of each LOD's list (0x43C31B…0x43C38A): the VC6 `std::sort` — introsort
        // 0x43E710, then 0x43E910 / 0x43EA20 — over the records, `less` = the signed byte at `+8`
        // (`cmp al, cl; jge` in the median 0x43E77D, `cmp [esi+8], cl; jge` in the partition
        // 0x43E7B1, `cmp bl, cl; jge` 0x43E950 / `cmp dl, bl; jge` 0x43E9D3 / 0x43EA49 in the
        // inserts, `cmp dl, [edi-4]; jge` / `cmp dl, bl; jge` in the heap 0x43EA90 / 0x43EBE0).
        // Above 16 parts it is not stable, so equal keys draw in the order it leaves them.
        let mut order_of: std::collections::HashMap<(u8, usize), u32> = std::collections::HashMap::new();
        for (l, list) in lod_list.iter_mut().enumerate() {
            nfs_formats::stl_sort::vc6_sort(list, |a, b| a.1 < b.1);
            for (rank, &(ai, _)) in list.iter().enumerate() {
                order_of.insert((l as u8 + 1, ai), rank as u32);
            }
        }
        // A part with primitives at a LOD but not in that LOD's list (no `Base` record for it, or
        // an article the style does not admit) is not drawn by the original at all: the draw
        // 0x43C830 walks the LOD's list 0x43C1B0 built, and nothing else. Dropped here, as the
        // original does. Census 2026-09-30 (`unlisted` in the log, every one of the 45 shipped
        // `CarModel/*.crp` models loaded): 0 parts — the case never arises on shipped data.
        let listed = |lod: u8, ai: usize| order_of.contains_key(&(lod, ai));
        let keep_body: Vec<bool> = self.body_info.iter().zip(&self.body_art).map(|(info, &ai)| listed(info.lod, ai)).collect();
        let keep_wheel: Vec<bool> = self.wheels.iter().zip(&self.wheel_art).map(|(w, &ai)| listed(w.info.lod, ai)).collect();
        let unlisted = keep_body.iter().chain(&keep_wheel).filter(|k| !**k).count();
        fn keep_only<T>(v: &mut Vec<T>, keep: &[bool]) {
            let mut k = keep.iter();
            v.retain(|_| *k.next().unwrap_or(&true));
        }
        keep_only(&mut self.body, &keep_body);
        keep_only(&mut self.body_channel, &keep_body);
        keep_only(&mut self.body_info, &keep_body);
        keep_only(&mut self.body_half, &keep_body);
        keep_only(&mut self.body_art, &keep_body);
        keep_only(&mut self.body_aerial, &keep_body);
        keep_only(&mut self.body_wing, &keep_body);
        keep_only(&mut self.wheels, &keep_wheel);
        keep_only(&mut self.wheel_art, &keep_wheel);
        let order = |lod: u8, ai: usize| order_of.get(&(lod, ai)).copied().unwrap_or(u32::MAX);
        let body_order: Vec<u32> = self.body_info.iter().zip(&self.body_art).map(|(info, &ai)| order(info.lod, ai)).collect();
        for (w, &ai) in self.wheels.iter_mut().zip(&self.wheel_art) {
            w.order = order(w.info.lod, ai);
        }
        (body_order, unlisted)
    }
}

/// Whether 0x43D800's effect pass keeps article `a` at `lod`: the style admits it and its `Base`
/// LOD record for the LOD has the "has effects" byte `+1` set (0x43D863…0x43D872).
pub(super) fn effect_part(car: &CarAssets, style: &nfs_assets::car::CarStyle, a: &nfs_formats::crp::Article, lod: u8) -> bool {
    a
        .level(b"Base")
        .and_then(|e| car.crp.entry_data(&car.crp_data, e).ok())
        .is_some_and(|d| {
            let u32_at = |o: usize| bytes::get_u32(d, o).map_or(0, |v| v as usize);
            d.len() > 0x45
                && style.article_enabled(d[0x44], d[0x45])
                && (u32_at(8)..u32_at(12))
                    .map(|k| 0x64 + 12 * k)
                    .find(|&o| bytes::get_u16(d, o + 8) == Some(u16::from(lod)))
                    .is_some_and(|o| d.get(o + 1).is_some_and(|&b| b != 0))
        })
}

/// A lamp's normal as the glare pass makes it (0x43CF80…0x43D159): `0x532880(L+0x20, L+0x10)` =
/// `axis2 × axis1` (0x56E8F5, `a × b`), taken through the lamp's matrix with its centre
/// (0x53A330 on `pos + n` minus on `pos`), normalised (0x5328D0) and dotted with the view's forward
/// axis (0x532910), and the dot negated (0x43D159 `fchs`). Returned here with that negation folded
/// in, `axis1 × axis2`, so the draw's `facing · view` is the original's value. The stored `L+0x30`
/// is this same direction on every shipped lamp but not on some mod cars' (ISS36-LAMP-FACING: one
/// copied direction on every lamp, ~140° off), so it is not used. `MODEL_TO_BODY` is a rotation, so
/// the product is the same in the body frame. Not normalised here (the draw normalises after its frame).
pub fn lamp_normal(axis1: Vec3, axis2: Vec3) -> Vec3 {
    -axis2.cross(axis1)
}

/// A glare article's lamps (`particles.md` §4): its `ef` record of type 5 as a [`CarLight`] and,
/// when `L+0x48 & 8`, the mirrored copy (0x43DAC5…0x43DB32); `None` for an article without one.
pub(super) fn glare_lamps(car: &CarAssets, a: &nfs_formats::crp::Article, lod: u8) -> Option<Vec<CarLight>> {
    if let Some(ef) = a.parts.iter().find(|p| p.is_part(b"ef"))
        && let Ok(b) = car.crp.entry_data(&car.crp_data, ef)
        && b.len() >= 88
        && bytes::read_u32(b, 0) == 5
    {
        let f = |o: usize| bytes::read_f32(b, 8 + o);
        let v = |o: usize| Vec3::new(f(o), f(o + 4), f(o + 8));
        let u = |o: usize| bytes::read_u32(b, 8 + o);
        let slot = a
            .level(b"Base")
            .and_then(|e| car.crp.entry_data(&car.crp_data, e).ok())
            .and_then(|d| d.get(0x50).copied())
            .unwrap_or(9);
        let to_body = |p: Vec3| MODEL_TO_BODY.transform_point3(p);
        let dir_body = |d: Vec3| MODEL_TO_BODY.transform_vector3(d);
        // the article's frame for this LOD: 0x59F220 finds the part `"tr"` + `[this+8]` — the
        // LOD itself, no fallback (0x59F238, `or eax, 0x74720000`) — and the pass multiplies
        // it in front of the car's matrix (0x43D915…0x43D929, `0x539B00`: `arg · this`),
        // then, while `Base+0x4B` names a channel, the channel's `Rx·Ry·Rz` in front of
        // that (0x43D943…0x43D9FE). Shipped: the pop-up headlights (channel 17), the cops'
        // sirens (22), a wheel glint (1), the lids' and doors' glints (6, 8, 9) — every
        // glare `tr` has an identity rotation, only a translation.
        let tr = a
            .parts
            .iter()
            .find(|t| t.is_part(b"tr") && t.part_index() == u16::from(lod))
            .and_then(|t| car.crp.entry_data(&car.crp_data, t).ok())
            .filter(|m| m.len() >= 64)
            .map(|m| Mat4::from_cols_array(&std::array::from_fn(|i| bytes::read_f32(m, 4 * i))));
        let base_channel = a
            .level(b"Base")
            .and_then(|e| car.crp.entry_data(&car.crp_data, e).ok())
            .and_then(|d| d.get(0x4B).copied())
            .unwrap_or(0);
        let channel = if tr.is_some() { base_channel } else { 0 };
        let lamp = CarLight {
            position: to_body(v(0)),
            axis1: dir_body(v(0x10)),
            axis2: dir_body(v(0x20)),
            // `L+0x30` is not read by the glare (0x43CDD0 never touches it): the normal is the
            // half-axes' cross product, see [`lamp_normal`]
            facing: lamp_normal(dir_body(v(0x10)), dir_body(v(0x20))),
            colour: [u(0x40), u(0x44)],
            kind: b[8 + 0x4C],
            slot,
            night: b[8 + 0x4F] != 0,
            frame: tr.unwrap_or(Mat4::IDENTITY),
            channel,
        };
        // the mirrored copy only when `L+0x48 & 8` (0x43DAB6…0x43DABA): 804 of the shipped
        // records carry 8 there and 126 carry 0, and those have no copy across x (history:
        // `game-history.md` §10.10).
        let mut lamps = vec![lamp];
        if b[8 + 0x48] & 8 != 0 {
            let flip = |d: Vec3| Vec3::new(-d.x, d.y, d.z);
            lamps.push(CarLight {
                position: flip(lamp.position),
                axis1: -lamp.axis1,
                axis2: flip(lamp.axis2),
                // 0x43CDD0 rebuilds it from the copy's own axes too
                facing: lamp_normal(-lamp.axis1, flip(lamp.axis2)),
                slot: b[8 + 0x4E],
                // 0x43DB5B…0x43DC0D: the `tr` copied with its translation zeroed, transposed
                // (0x53A650), and `T(−t.x, t.y, t.z) · that` (0x539B80, 0x539B00) — in
                // column form `Rᵀ · T`; the channel's value is `L+0x4D`'s (0x43DC36), the
                // gate still the primary's `Base+0x4B` (0x43DC29)
                frame: tr.map_or(Mat4::IDENTITY, |m| {
                    let t = m.w_axis.truncate();
                    Mat4::from_mat3(glam::Mat3::from_mat4(m).transpose()) * Mat4::from_translation(Vec3::new(-t.x, t.y, t.z))
                }),
                channel: if tr.is_some() && base_channel != 0 { b[8 + 0x4D] } else { 0 },
                ..lamp
            });
        }
        return Some(lamps);
    }
    None
}

/// The crush vectors and zones laid out as the meshes are, at LOD `l`: the damage geometry, and the
/// geometry with each vertex's position replaced by its zone (the `dz` lists index the whole
/// `vt#lod`, a primitive's window starting at `vt_first`).
#[allow(clippy::type_complexity)]
pub(super) fn crush_meshes(
    car: &CarAssets,
    a: &nfs_formats::crp::Article,
    g: &nfs_formats::crp::ArticleGeometry,
    dg: &nfs_formats::crp::ArticleGeometry,
    l: u8,
) -> Option<(Vec<nfs_assets::mesh::MaterialMesh>, Vec<nfs_assets::mesh::MaterialMesh>)> {
        let dz = car.crp.damage_zones(&car.crp_data, a, l).ok()??;
        let n = dz.zones.iter().flat_map(|z| z.1.iter()).map(|&i| i as usize + 1).max().unwrap_or(0);
        let mut zone_of = vec![255u8; n];
        for (z, list) in &dz.zones {
            for &i in list {
                zone_of[i as usize] = u8::try_from(*z).unwrap_or(255);
            }
        }
        let mut gz = g.clone();
        for p in gz.primitives.iter_mut().filter(|p| p.lod == l) {
            let first = p.vt_first as usize;
            for (i, q) in p.positions.iter_mut().enumerate() {
                *q = [zone_of.get(first + i).copied().unwrap_or(255) as f32, 0.0, 0.0];
            }
        }
        let mut sk = 0;
        Some((nfs_assets::mesh::car_article_meshes(dg, l, &mut sk), nfs_assets::mesh::car_article_meshes(&gz, l, &mut sk)))
}

/// The materials one car upload creates, by the `.crp` material index: the renderer material each
/// one becomes (rendering state from the material's `Rs` block, the page it names, the env passes
/// its method has), with the layer-light and shadow-map sets collected on the way.
pub(super) struct MaterialCache<'a> {
    pub(super) car: &'a CarAssets,
    pub(super) env: CarEnv,
    pub(super) materials: Vec<nfs_formats::crp::Material>,
    pub(super) page_tex: &'a [(nfs_renderer::TextureId, bool)],
    pub(super) ids: HashMap<u16, MaterialId>,
    pub(super) light: MaterialMap<nfs_formats::crp::LayerLight>,
    pub(super) shadowed: MaterialSet,
    /// ENHANCEMENT ENH-LIVELEAK: a twins-only build ([`LiveWant::twins_only`]) creates no material
    pub(super) twins_only: bool,
}

impl MaterialCache<'_> {
    pub(super) fn get(&mut self, r: &mut Renderer, id: u16) -> MaterialId {
        let Self { car, env, materials, page_tex, ids: mat_ids, light: material_light, shadowed, twins_only } = self;

        if *twins_only {
            // ENHANCEMENT ENH-LIVELEAK: no material of a twins-only build is ever drawn
            return MaterialId::default();
        }
        if let Some(m) = mat_ids.get(&id) {
            return *m;
        }
        let m = materials.get(id as usize);
        let page = m.map(|m| m.page_index() as usize).and_then(|p| page_tex.get(p));
        let blend = m.map(|m| matches!(m.render_method.as_str(), "CarWindow" | "CarWheel")).unwrap_or(false) || page.map(|p| p.1).unwrap_or(false);
        // the specular and sky-map passes belong to `CarExtEnv` and `CarExtEnvNS` (passes of
        // option mask 2, built at CarChrome ≥ Medium) and to `CarWindow` (mask 0, always built)
        // — `rmthpasses`, `lighting.md` §5.3. (history: `game-history.md` §10.4)
        let reflective = m.is_some_and(|m| match m.render_method.as_str() {
            "CarExtEnv" | "CarExtEnvNS" => env.chrome_passes,
            "CarWindow" => true,
            _ => false,
        });
        // `R3DSpecularTextureLayer` and `R3DSkyMapTextureLayer` bucket the material's own
        // reflection strength to pick which of their three textures they take (0x44553F,
        // 0x445B33; `lighting.md` §3.1, §3.2 — the four strength dwords at `mt+284…+296` are equal
        // in every shipped material, so the one `reflection` stands for each layer's own). The
        // passes' combine is their `Rs` block `{1, 2, 0, 1, 0, −1}` (`rmthpasses`): alpha-blended
        // over the pixel by the texel's own alpha — `env_mix` is only the switch
        let variant = nfs_formats::crp::env_variant(m.map(|m| m.reflection).unwrap_or(0.0));
        // the specular texture is the car's own `SPC{bucket+1}` (0x441AB2), not a section map
        let spec = if reflective { env.specular[variant] } else { None };
        // the cull mode is the material's own `Rs` block, Thrash state 2 at `mt+272`: 1 the
        // view's own (the back faces, `thrash.md` §6d.2), 0 none — the port had culled every opaque one and
        // none of the blended, which with depth writes on let a wheel well's outer faces cover
        // the wheel
        let cull = m.and_then(|m| m.rs).map_or(!blend, |rs| rs[3] == 1);
        // A front-end room is drawn by the car's own class (`nfs_assets::car::CarAssets::
        // front_end_room`), so its `Rs` block is what `LayerState` hands the driver: Thrash
        // 0x0A = 2 blends every one of its materials, and 0x38 picks the pair — 0 the plain
        // alpha pair, **1 `SRCALPHA` / `ONE`** for the light pools and light cones on the 4444
        // pages (`Lightcast*`, `SpotLight`, `GarageSpot`'s `ligh` / `spot`), which add their light
        // to what is under them (`RE/notes/frontend-3d.md` §9). The cars keep the port's rule by
        // method and page: every shipped car block is `{1, 2, 0, …}`, the plain pair.
        let (blend, blend_pair) = match m.and_then(|m| m.rs) {
            Some(rs) if car.front_end_room => (rs[1] == 2, rs[2].clamp(0, 3) as u8),
            // The shipped car's own block says 0x0A = 2 on every material (`thrash.md` §6d.4): the
            // draw is alpha-blended over the pixel by the texel's alpha, so the 1555 pages'
            // edge texels (the door handle's and the badges' sprites, whose neighbours are alpha 0
            // with coloured bits) fade out under the bilinear filter instead of leaving a light
            // outline (PA-DETAIL). `device_states` already drops alpha ≤ 10.
            Some(rs) => (blend || rs[1] == 2, 0),
            _ => (blend, 0),
        };
        // Thrash 0x18 from the same block, `rs[4]` (`LayerState` 0x53F780 → 0x540660 hands the
        // driver states 6, 0x0A, 0x38, 2 and 0x18, the last through 0x540500): over the shipped
        // cars −10, −3, −2, −1, 0, 1, 3 and 5 (`nfs-formats/examples/rsblock.rs`) — `b · 2^-15`
        // on the game's screen z `far/(far − near) · (1 − near / Z)` (0x540CE0, `RE/notes/
        // thrash.md` §6d.3): ≈ `b · 2^-15 · Z² / near` of view depth, 0.05 mm a unit at 0.5 m in
        // the driver view (near 0.15), 0.5 m at 50 m. (history: `game-history.md` §10.5)
        let depth_bias = if env.rs_bias { m.and_then(|m| m.rs).map_or(0, |rs| rs[4]) } else { 0 };
        // ENHANCEMENT E8: the material class of the dynamic body reflection ([`e8_reflect`])
        let mut reflect = m.map_or(nfs_renderer::Reflect::NONE, |m| e8_reflect(&m.render_method, m.reflection, m.rs));
        // ENHANCEMENT E16: the cabin keeps the original's scalar ambient (the probe looks at the outside)
        reflect.interior = m.is_some_and(|m| matches!(m.render_method.as_str(), "CarInt" | "CarIntShd"));
        let mid = r.create_material(MaterialDesc { texture: page.map(|p| p.0), alpha_blend: blend, cull_back: cull, depth_test: true, env_texture: spec, env_mix: 1.0, env_variant: variant, sky_map: reflective, blend_pair, clamp: m.map_or([false; 2], |m| m.address.map(|a| a == 0)), lod_bias: m.map_or(0.0, |m| m.lod_bias), device_states: true, view_cull: false, depth_bias, false_sort: false, reflect });
        if let Some(l) = m.and_then(|m| m.light) {
            material_light.insert(mid, l);
        }
        // the methods with a pass of layer class **0x8102**, `R3DShadowMapTextureLayer` (the
        // factory's 0x449FB4 arm → vtable 0x5B3964) that the option word builds (`rmthpasses`
        // over every shipped car and room `.crp`, `lighting.md` §5.3): `CarExt` and `CarIntShd`
        // (pass 1, mask 0), `CarWindow` (pass 3, mask 0) and `CarExtEnv` (pass 3, mask 2 — built
        // at CarChrome ≥ Medium). `CarExtEnvNS` ("no shadow") lists it only in its dead mask-4
        // passes, `CarInt` and `CarWheel` not at all. (history: `game-history.md` §10.6)
        if m.is_some_and(|m| match m.render_method.as_str() {
            "CarExt" | "CarIntShd" | "CarWindow" => true,
            "CarExtEnv" => env.chrome_passes,
            _ => false,
        }) {
            shadowed.insert(mid);
        }
        mat_ids.insert(id, mid);
        mid
    }
}

/// ENHANCEMENT E8: a car material's class for the dynamic body reflection, read from the file's own data — the render
/// method, the reflection strength the original keeps for its sphere-map pass (`mt+284`: 0.5 on the paint, 1.0 on the
/// glass, 0 on `CarExtEnv` pieces that never reflect, such as the bumper insert of page 3) and the `Rs` block. `CarExtEnv` /
/// `CarExtEnvNS` with a strength = paint (class 1), `CarWindow` = glass (class 2); the tyres and wheel faces (`CarWheel`),
/// the interior (`CarInt`, incl. its glass page) and the trim (`CarExt` at bias 0) stay as they are
/// (`RE/notes/ENHANCEMENTS.md` E8 table).
///
/// The decals: a `CarExt` **decal** — a material whose own `Rs` block pulls it toward the eye (Thrash 0x18, `rs[4]`
/// −10 / −3, `thrash.md` §6d.3: the door handles, badges and small marks; 108 materials over the shipped cars) — is a
/// sprite drawn over the body panel under it, at the panel's depth and normal, its alpha-0 texels showing the panel. The
/// paint under it takes the clear coat, so the decal takes it too (class 1): without it the coat stopped at the sprite's
/// rectangle and a body-coloured handle sat in an uncoated, darker and more saturated patch of the original's paint. The
/// coat's ENH-GRILLE rule (`shader.wgsl`) still leaves the decal's near-black texels (rubber, openings) bare.
pub(crate) fn e8_reflect(method: &str, reflection: f32, rs: Option<[i32; 6]>) -> nfs_renderer::Reflect {
    use nfs_renderer::Reflect;
    match method {
        "CarExtEnv" | "CarExtEnvNS" if reflection > 0.0 => Reflect { class: Reflect::PAINT, strength: reflection, interior: false },
        "CarWindow" if reflection > 0.0 => Reflect { class: Reflect::GLASS, strength: reflection, interior: false },
        "CarExt" if rs.is_some_and(|rs| rs[4] < 0) => Reflect { class: Reflect::PAINT, strength: reflection, interior: false },
        _ => Reflect::NONE,
    }
}

#[cfg(test)]
mod e8_tests {
    use super::super::e8_reflect;
    use nfs_renderer::Reflect;

    /// ENHANCEMENT E8: the classes by the file's data — a `CarExt` decal (negative `Rs` bias: the 993's
    /// door handle is `CarExt` bias −10) is coated like the paint under it; `CarExt` trim at bias 0, a `CarExtEnv` piece of
    /// strength 0, the wheels and the cabin are not.
    #[test]
    fn decals_take_the_paints_coat() {
        let rs = |b: i32| Some([1, 2, 0, 1, b, -1]);
        assert_eq!(e8_reflect("CarExtEnv", 0.5, rs(0)).class, Reflect::PAINT);
        assert_eq!(e8_reflect("CarExtEnvNS", 1.0, rs(-3)).class, Reflect::PAINT);
        assert_eq!(e8_reflect("CarWindow", 1.0, rs(0)).class, Reflect::GLASS);
        assert_eq!(e8_reflect("CarExt", 0.0, rs(-10)).class, Reflect::PAINT);
        assert_eq!(e8_reflect("CarExt", 0.0, rs(-3)).class, Reflect::PAINT);
        assert_eq!(e8_reflect("CarExt", 0.0, rs(0)), Reflect::NONE);
        assert_eq!(e8_reflect("CarExt", 0.0, None), Reflect::NONE);
        assert_eq!(e8_reflect("CarExtEnv", 0.0, rs(-3)), Reflect::NONE);
        assert_eq!(e8_reflect("CarWheel", 0.0, rs(0)), Reflect::NONE);
        assert_eq!(e8_reflect("CarInt", 0.0, rs(-3)), Reflect::NONE);
    }
}

/// What the per-article loop of [`CarModel::upload_with_env`] collects.
pub(super) struct CarAccum {
    pub(super) lists: CarParts,
    pub(super) skipped: usize,
    pub(super) min: Vec3,
    pub(super) max: Vec3,
    pub(super) lights: Vec<CarLight>,
    pub(super) morph: [Vec<MorphPart>; ANIMS],
    pub(super) anim_length: [u32; ANIMS],
    pub(super) wheel_radius: f32,
    pub(super) half_track: f32,
    pub(super) deform: Vec<DeformPart>,
    pub(super) lod_lists: LodLists,
    /// ENHANCEMENT E42: the level (0 off), the refined twins of the static parts (original, twin) and of the crushable ones (by
    /// `deform`'s order), and the triangles before / after with the time they took
    pub(super) e42: u8,
    pub(super) round_static: Vec<(MeshId, MeshId)>,
    pub(super) round_deform: Vec<Option<DeformPart>>,
    pub(super) round_stats: (usize, usize, std::time::Duration),
    /// ENHANCEMENT ENH-LIVELEAK: a twins-only build uploads no original mesh; its parts are named by placeholders, counted here
    pub(super) twins_only: bool,
    pub(super) placeholder_n: u32,
}

impl Default for CarAccum {
    fn default() -> Self {
        Self {
            lists: CarParts::default(),
            skipped: 0,
            min: Vec3::splat(f32::MAX),
            max: Vec3::splat(f32::MIN),
            lights: Vec::new(),
            morph: Default::default(),
            anim_length: [0u32; ANIMS],
            wheel_radius: 0.3,
            half_track: 0.7,
            deform: Vec::new(),
            lod_lists: LodLists::default(),
            e42: 0,
            round_static: Vec::new(),
            round_deform: Vec::new(),
            round_stats: (0, 0, std::time::Duration::ZERO),
            twins_only: false,
            placeholder_n: 0,
        }
    }
}

/// One article's geometry, as [`CarAccum::add_article_lod`] reads it for each of its LODs.
pub(super) struct ArticleCtx<'a> {
    pub(super) ai: usize,
    pub(super) a: &'a nfs_formats::crp::Article,
    pub(super) g: nfs_formats::crp::ArticleGeometry,
    pub(super) ty: u8,
    pub(super) is_wheel: bool,
    pub(super) anim: usize,
    pub(super) animated: bool,
    pub(super) damage_geometry: Option<nfs_formats::crp::ArticleGeometry>,
}

impl CarAccum {
    /// One article of the `.crp`: the glare lamps, the style's gate, and the meshes of every LOD it
    /// has primitives in.
    pub(super) fn add_article(&mut self, r: &mut Renderer, mats: &mut MaterialCache, car: &CarAssets, style: &nfs_assets::car::CarStyle, lod: u8, ai: usize, a: &nfs_formats::crp::Article) -> anyhow::Result<()> {
        let Self { lights, lod_lists, .. } = self;
        lod_lists.admit(car, style, ai, a);
        // the glare articles hold no geometry, only an `ef` record (`particles.md` §4): its
        // lamp, the slot `Base[0x50]` that switches it (0x43C427 / 0x43D8C0), and a mirrored copy
        // across x with the slot `L+0x4E` (0x43DAC5…0x43DB32) when `L+0x48 & 8`. One `ef` per article in
        // every shipped model (0x43DDA5…0x43DE48 would walk on through consecutive ones).
        //
        // The effect pass 0x43D800 walks the LOD's part list, which 0x43C1B0 builds from the
        // articles the style admits (`carinfo[0x56C + 4·Base+68] == Base+69`, 0x43C2A1) that have
        // a `Base` LOD record for this LOD — the first `k` in `[Base+8, Base+0xC)` whose `word
        // Base+0x6C + 12k` is it (0x43C2AA…0x43C2C9); the part's `[article+0x48]` is that record
        // (0x43C42A…0x43C431), and the pass skips the part when the record's **byte +1** is 0
        // (0x43D863…0x43D872) before it looks for the `ef` (0x43D88B). Across every shipped
        // model the byte is 1 on each LOD record of an article with an `ef` and 0 on every
        // other, so it is the "has effects" flag; the style test is what drops lamps: glare
        // articles carry types 0, 1, 4, 5, 7, 18, 19, 20 and 27 with their variants, and one
        // of another variant was lit alongside the style's own.
        let effect_part = effect_part(car, style, a, lod);
        if !effect_part && a.parts.iter().any(|p| p.is_part(b"ef")) {
            return Ok(());
        }
        if let Some(lamps) = glare_lamps(car, a, lod) {
            lights.extend(lamps);
            return Ok(());
        }
        let g = car.crp.article_geometry(&car.crp_data, a)?;
        let (ty, variant) = g.base.as_ref().map(|b| (b.tag[0], b.tag[1])).unwrap_or((0, 0));
        if !style.article_enabled(ty, variant) {
            return Ok(());
        }
        let is_wheel = matches!(ty, 0x0D | 0x0E);
        // an animated article's morph frames, read per LOD (`add_article_lod`)
        let anim = g.base.as_ref().map(|b| b.anim as usize).filter(|&n| n > 0 && n < ANIMS).unwrap_or(0);
        let animated = !is_wheel && anim != 0;
        // 0x43E390 crushes the parts whose `Base+78` has bit 3 (0x43E3D8) from their
        // `vt#(0x8000|lod)` vectors by their `dz#lod` zones, into the buffer `*(part+0x40)`
        // points at. *(Settled 2026-09-27: a part that also morphs (the convertibles' roof,
        // `Base+77`) is not excluded there — 0x43E390 only gates on `Base+78 & 8` and a
        // non-null `part+0x40` (0x43E3D8, 0x43E3EF) — so it IS crushed. The two writers of
        // `*(part+0x40)`: the crush, 0x43E390, called from `R3DCar` slot 7's `0x438230(0)`
        // (0x4383CC); the morph blend, 0x43E120 (its own destination load at 0x43E225,
        // `ebp = *(part+0x40)`), called from the SAME slot's `0x438030` (0x4383D3) — right
        // after 0x438230, in the same per-frame update. Both are edge-triggered (0x438230 on a
        // changed zone value, 0x438030 on a queued, changed animation), so on a frame where
        // both trigger the morph runs last and wins; the crush persists on a stationary part
        // between hits and is erased the next time that part's animation changes. Ported: the
        // article now goes in both `deform` and `morph`; `App::update_damage_decals` already
        // calls `update_damage` before `update_animation` / `update_driver`
        // (`CarModel::blend`'s own dedup on `(frame, next, frac)` gives the edge-triggering).)*
        let damage_geometry = if g.base.as_ref().is_some_and(|b| b.draw_bytes[0] & 8 != 0) { car.crp.article_geometry_damage(&car.crp_data, a).ok() } else { None };
        // Every LOD the article has primitives in: the car draw 0x444E00 takes each pass from
        // its own LOD object (`CarPass`). (history: `game-history.md` §10.7)
        let lods: std::collections::BTreeSet<u8> = g.primitives.iter().map(|p| p.lod).filter(|l| (1..=7).contains(l)).collect();
        let ctx = ArticleCtx { ai, a, g, ty, is_wheel, anim, animated, damage_geometry };
        for l in lods {
            self.add_article_lod(r, mats, car, lod, &ctx, l);
        }
        Ok(())
    }

    /// One LOD of one article: its meshes uploaded, the morph / crush data, and the part filed as a
    /// wheel or a body part.
    pub(super) fn add_article_lod(&mut self, r: &mut Renderer, mats: &mut MaterialCache, car: &CarAssets, lod: u8, c: &ArticleCtx, l: u8) {
        let ArticleCtx { ai, a, g, ty, is_wheel, anim, animated, damage_geometry } = c;
        let (ai, ty, is_wheel, anim, animated) = (*ai, *ty, *is_wheel, *anim, *animated);
        let Self { lists, skipped, min, max, morph, anim_length, wheel_radius, half_track, deform, e42, round_static, round_deform, round_stats, twins_only, placeholder_n, .. } = self;
        let (e42, twins_only) = (*e42, *twins_only);

        // 0x43C8F8: the part's `"tr"` + the LOD, **no fallback** — without one the part
        // is drawn in the car's own frame and the whole matrix block, the translation and
        // rotation channels with it, is skipped (0x43C902 → 0x43CAFA). Such parts are
        // modelled in car space: the 356's `DoorWindow` at LOD 4 sits where LOD 1's does
        // through its `tr` (`lodtris` example; 314 articles of the shipped cars, none at
        // LOD 1).
        let tr = g.transforms.iter().find(|(i, _)| *i == l).map(|t| Mat4::from_cols_array(&t.1));
        let local = tr.unwrap_or(Mat4::IDENTITY);
        let info = PartInfo {
            lod: l,
            mask: g.base.as_ref().map_or(0, |b| b.draw_bytes[0]),
            inside: g.base.as_ref().is_some_and(|b| b.draw_bytes[3] != 0),
            inside_only: g.base.as_ref().is_some_and(|b| b.draw_bytes[4] != 0),
            move_channel: if tr.is_some() { g.base.as_ref().map_or(-1, |b| b.move_channel) } else { -1 },
            late: false,
        };
        let part_late = g.base.as_ref().is_some_and(|b| b.flags & 1 != 0);
        let rot_channel = if tr.is_some() { g.base.as_ref().map_or(0, |b| b.rot_channel) } else { 0 };
        // the morph frames of this LOD: 0x43C4FB probes the LOD part's own `vt` index, `frame·0x10 +
        // lod`, from frame 1 until one is missing (0x43C502 `add edi, 0x10`, 0x43C517 / 0x43C523 the
        // lookup, 0x43C52A the loop), and the count is the animation's length when it is the largest
        // (0x43C54B…0x43C56F). Per LOD: a frame missing at one LOD does not end another's — `356_1`'s
        // `DriverBody2` has no `vt` 0x22, so 8 frames at LOD 1 and 1 at LOD 2. *(Until ISS4-ARMS the
        // frames were read for every LOD at once and stopped at the first gap anywhere: that body's lean
        // and look-back, animation 6, had 1 frame of 8 at LOD 1 too.)*
        let roof_frames: Vec<Vec<MeshData>> = if animated {
            (1u16..)
                .map_while(|f| car.crp.article_geometry_frame_lod(&car.crp_data, a, f, l).ok())
                .map(|gf| {
                    let mut sk = 0;
                    nfs_assets::mesh::car_article_meshes(&gf, l, &mut sk).into_iter().map(|m| m.mesh).collect()
                })
                .collect()
        } else {
            Vec::new()
        };
        if !roof_frames.is_empty() {
            anim_length[anim] = anim_length[anim].max(roof_frames.len() as u32 + 1);
        }
        // the crush vectors and zones laid out as the meshes are: the damage geometry, and
        // the geometry with each vertex's position replaced by its zone (the `dz` lists
        // index the whole `vt#lod`, a primitive's window starting at `vt_first`)
        let crush = damage_geometry.as_ref().and_then(|dg| crush_meshes(car, a, &g, dg, l));
        // the `$n` planes the back-face test takes while the part is crushed (0x449390)
        let planes = if crush.is_some() { nfs_assets::mesh::car_article_planes(g, l) } else { Vec::new() };
        let mut parts = Vec::new();
        let mut part_channels: Vec<u8> = Vec::new();
        let mut part_half: Vec<f32> = Vec::new();
        let mut part_info: Vec<PartInfo> = Vec::new();
        for (k, mm) in nfs_assets::mesh::car_article_meshes(&g, l, skipped).into_iter().enumerate() {
            // 0x43C830's two sweeps ([`PartInfo::late`]); a mesh neither sweep takes is not drawn
            let Some(late) = PartInfo::sweep(part_late, mm.flags) else { continue };
            let mut mesh = mm.mesh;
            // the port's own measures (the model box, the tyre radius, the track) come
            // from the reference LOD alone
            if l == lod {
                for v in &mut mesh.vertices {
                    let p = (MODEL_TO_BODY * local).transform_point3(Vec3::from(v.position));
                    if !is_wheel {
                        *min = min.min(p);
                        *max = max.max(p);
                    } else {
                        // the tyre's rolling radius is its extent about the hub, not the distance
                        // to a corner of the wheel's quad: the 993's wheel mesh spans ±0.3148 in
                        // both y and z, and the `.sim` tyre (16\" rim, 205/55) has a radius of
                        // 16·12.7 + 205·0.55 = 315.95 mm
                        let lp = Vec3::from(v.position);
                        *wheel_radius = wheel_radius.max(lp.y.abs()).max(lp.z.abs());
                    }
                }
            }
            // the crush vectors and zones of this mesh, when it is a crushable part (their length is the source mesh's)
            let mut crush_streams: Option<(Vec<[f32; 3]>, Vec<u8>)> = None;
            if let Some((dm, zm)) = &crush
                && let (Some(d), Some(z)) = (dm.get(k), zm.get(k))
                && d.mesh.vertices.len() == mesh.vertices.len()
                && z.mesh.vertices.len() == mesh.vertices.len()
            {
                crush_streams = Some((d.mesh.vertices.iter().map(|v| v.position).collect(), z.mesh.vertices.iter().map(|v| v.position[0] as u8).collect()));
            }
            // ENHANCEMENT E42 «скругление деталей»: a render-only copy of a round part, made AFTER the measurements above
            // (the box, the tyre radius: the simulation reads the original), uploaded as the original's TWIN (ENH-LIVETEX: the
            // original mesh is uploaded as master does and drawn while E42 is off). A wheel's circle is resampled
            // (same UV, same radius), a mirror / lamp / exhaust / steering wheel gets PN triangles on its authored normals
            // (`nfs_assets::round`). The crush vectors / zones follow by the same barycentric recipe. Off (level 0) this block
            // does nothing: master's path.
            let mut refined_twin: Option<(MeshData, Option<(Vec<[f32; 3]>, Vec<u8>)>)> = None;
            let round = nfs_assets::round::params(e42);
            if e42 > 0 && l <= round.max_lod && roof_frames.is_empty() {
                if let Some(kind) = nfs_assets::round::part_kind(&g.name, is_wheel) {
                    let started = std::time::Instant::now();
                    let refined = match kind {
                        nfs_assets::round::Kind::Wheel => nfs_assets::round::refine_wheel(&mesh, round.wheel_min_segments, round.wheel_max_n),
                        nfs_assets::round::Kind::Smooth => nfs_assets::round::refine_pn(&mesh, round.pn_n, round.crease_cos),
                        nfs_assets::round::Kind::Lamp => nfs_assets::round::refine_lamp(&mesh, round.pn_n, round.crease_cos),
                    };
                    round_stats.2 += started.elapsed();
                    if let Some((m, rs)) = refined {
                        round_stats.0 += mesh.indices.len() / 3;
                        round_stats.1 += m.indices.len() / 3;
                        let rc = crush_streams.as_ref().map(|(d, z)| (rs.blend3(d), rs.nearest(z)));
                        refined_twin = Some((m, rc));
                    }
                }
            }
            let material = mats.get(r, mm.material);
            // the render methods build the `$n` op (class 0x8008, key 0x246E0001) for a material with bit 0x20 of `mt+0xC`: every
            // shipped car material with the view's cull, no two-sided one (`plane_cull` example)
            let tests_planes = mats.materials.get(mm.material as usize).is_some_and(|m| m.op_mask & 0x20 != 0);
            // ENHANCEMENT ENH-LIVELEAK: a twins-only build names the original by a placeholder (the model it is for pairs by position)
            let id = if twins_only {
                *placeholder_n += 1;
                MeshId::placeholder(*placeholder_n)
            } else {
                r.upload_mesh(&mesh)
            };
            let mut round_part: Option<DeformPart> = None;
            if let Some((rm, rc)) = refined_twin {
                let rid = r.upload_mesh(&rm);
                if !twins_only {
                    r.set_mesh_twin(id, Some(rid));
                }
                round_static.push((id, rid));
                if let Some((delta, zone)) = rc {
                    let planes = if tests_planes { own_planes(&rm) } else { Vec::new() };
                    round_part = Some(DeformPart { mesh: rid, base: rm.vertices, indices: rm.indices, delta, zone, planes, past_half: false });
                }
            }
            if !roof_frames.is_empty() {
                let mut positions = vec![mm_positions(&mesh)];
                for f in &roof_frames {
                    match f.get(k) {
                        Some(m) if m.vertices.len() == mesh.vertices.len() => positions.push(mm_positions(m)),
                        _ => break,
                    }
                }
                morph[anim].push(MorphPart { mesh: id, scratch: mesh.vertices.clone(), seen: 0, frames: positions });
            }
            if let Some((delta, zone)) = crush_streams {
                let planes = if tests_planes { planes.get(k).filter(|p| p.len() == mesh.vertices.len()).cloned().unwrap_or_default() } else { Vec::new() };
                deform.push(DeformPart { mesh: id, base: mesh.vertices.clone(), indices: mesh.indices.clone(), delta, zone, planes, past_half: false });
                round_deform.push(round_part);
            }
            parts.push((id, material, local));
            part_info.push(PartInfo { late, ..info });
            part_channels.push(rot_channel);
            part_half.push(mesh.vertices.iter().fold(0.0f32, |m, v| m.max(v.position[1].abs())));
        }
        if parts.is_empty() {
            return;
        }
        if is_wheel && tr.is_some() {
            let pivot = MODEL_TO_BODY.transform_point3(local.w_axis.truncate());
            if l == lod {
                *half_track = half_track.max(pivot.x.abs());
            }
            let late = part_info.iter().map(|i| i.late).collect();
            lists.wheels.push(CarWheelModel { pivot, is_front: ty == 0x0D, is_left: local.w_axis.x > 0.0, channel: rot_channel, order: u32::MAX, info, parts, late });
            lists.wheel_art.push(ai);
        } else {
            lists.body_art.extend(std::iter::repeat_n(ai, parts.len()));
            lists.body_aerial.extend(std::iter::repeat_n(ty == 0x3A, parts.len()));
            lists.body_wing.extend(std::iter::repeat_n(ty == 0x06, parts.len()));
            lists.body_info.extend(part_info);
            lists.body.extend(parts);
            lists.body_channel.extend(part_channels);
            lists.body_half.extend(part_half);
        }
    }
}
