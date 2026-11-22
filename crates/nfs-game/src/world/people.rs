//! The track's vertex-morph characters — the sweepers, welders, hammer man, wavers, fishermen and
//! the docker (`RE/notes/crp-geometry.md` §7.2): placed `WInstanceBundle` articles whose tag names a
//! library template with vertex frames. The anim world starts them at the track load and the
//! instance drawer morphs their vertices on the game tick for the rest of the race.
//!
//! * **Start.** `WInstanceBundle::Load` 0x4781A0 → 0x475E80 → **0x4772F0** per item: a definition
//!   (0x47ED90) that is not `kSmackable` (0x4773EE) takes the branch 0x477636…0x4776B6 — the
//!   library template of the item's tag (0x478640, which searches **only** the bundle's library
//!   table `[+0x3C]`: the `tr ∧ Base & 0x8000` articles, 0x47845C…0x47847D), its `Anim` part
//!   (0x477665) with a non-zero second word (vertex frames, 0x477695), and no lead yet (`rec+0x1C`,
//!   0x47769F) → **0x476380(item, zero velocity 0x5BB2B0)**.
//! * **0x476380** builds the pieces of the speed group (at rest the first, 0x4763D3…0x47642A): per
//!   piece the `BaseGroup` article (0x478640 / 0x478670, else the record's entry 0 — the item's own
//!   article, 0x476471), the `QuatGroup` template (0x47647B…0x4764A2, kept at entry `+8` and
//!   `+0xC`); a template whose `Anim` words are both 0 ends it (0x476501…0x47651F). When the
//!   template has vertex frames (`Anim[1] > 0`, 0x476525) the player plays the **base article's**
//!   own `Anim` count and `Anqt` (0x476535…0x476576) at `0.1 / playbackRate` s a frame (0x476576),
//!   the piece's flags, heading `atan2` of the zero velocity (0x4765DB); the vertex flag is the
//!   player's byte `+4` (0x471490 at 0x47150A). The first piece's twin is the lead `rec+0x1C`
//!   (0x4766E8).
//! * **They never stop.** The update 0x476810 tears a record down when its lead has run out
//!   (0x47684C → 0x476710), and the race start's reset 0x476170 does it for every record with a lead
//!   (0x47619B); 0x476710 deletes only the players whose byte `+4` is 0 (0x476741), and 0x476170
//!   deletes the lead only then (0x4761AD). A vertex-frame piece keeps its entry and the lead for
//!   the race: the slot-8 answer 0x4767D0 is 0 for every car (`suspension-collision.md` §9).
//! * **Pose.** The item's record matrix is the identity for an article whose `Anim` first word is
//!   not 0 (0x47854F…0x478588), so the draw's matrix 0x4769E0 (lead sample × record) is the `Anqt`
//!   sample itself — the article's own `Anqt` carries its placement.
//! * **Morph.** 0x450010 draws each entry through 0x450380 with the entry's base article, the
//!   template `+0xC` and the definition's `ticksPerVertFrame` (`def+0x88`, 0x4501A3…0x4501B3): with
//!   `n = template Anim[1]` (0x45050C), `q = gGameTick / tpvf` (an unsigned `div`, 0x450528;
//!   `gGameTick` is `[[0x628938]+4]`), the fraction `gGameTick / tpvf − q` (x87 `fild` / `fidiv` /
//!   `fisub`, stored as an `f32`, 0x450532…0x45054B), `i = q mod n`, `j = (q + 1) mod n`
//!   (0x45053E…0x450552); the template's `vt (i<<4)|lod` and `vt (j<<4)|lod` (0x450575…0x4505EF)
//!   blended per vertex into a stack buffer of the base article's own vertex count (0x450560 →
//!   0x43C760): `x = f·b.x + (1 − f)·a.x`, `y = (1 − f)·a.y + f·b.y`, `z` the same, the fourth
//!   dword copied from frame `i` (0x450609…0x450670, `[0x5B24A8]` = 1.0); that buffer is the `vt`
//!   the base article's primitives are drawn over (0x44A1D0 with tag `vt`, 0x450712). The vertex
//!   frames loop forever, on the absolute game tick (0 at the track load: `0x4B67B0` writes
//!   `gGameTick = 0` before the load, `COVERAGE-2026-09-26.md` §14.79's (b)`).

use super::*;

/// One vertex-frame piece of a placed article, as 0x476380 resolves it at the track load.
#[derive(Debug, Clone)]
pub struct PersonPiece {
    /// the drawn article (entry `+4`): the `BaseGroup` template, else the record's own article
    pub base: usize,
    /// the `QuatGroup` library template (entry `+0xC`) whose vertex frames the draw blends
    pub template: usize,
    /// the template's `Anim[1]`, its vertex-frame count
    pub vert_frames: u32,
    /// `0.1 / playbackRate` (0x476576)
    pub seconds_per_frame: f32,
    pub flags: nfs_formats::animdefs::PieceFlags,
}

/// A placed article 0x4772F0's non-smackable branch starts at the track load (0x476380 with the
/// zero velocity), with its pieces.
#[derive(Debug, Clone)]
pub struct PersonSpec {
    /// the `.crp` article (the instance record's own)
    pub article: usize,
    /// the library template of the article's own tag that 0x4772F0 checks (0x477636…0x47769A)
    pub library: usize,
    /// the definition's `ticksPerVertFrame` (`def+0x88`)
    pub ticks_per_vert_frame: u32,
    pub pieces: Vec<PersonPiece>,
}

/// The instance bundle's library table `[+0x3C]` that 0x478640 searches: the articles with a `tr`
/// (0x478422) and `Base & 0x8000` (0x47845C), in `.crp` order.
pub(super) fn library_templates(track: &TrackAssets, arts: &[nfs_formats::crp::Article]) -> Vec<usize> {
    arts.iter().enumerate().filter(|(_, a)| track.crp.is_scene_member(&track.crp_data, a).unwrap_or(false)).map(|(k, _)| k).collect()
}

/// 0x478640 → 0x478670: the first library template whose tag (`[+0x3C]` record `+0x30`, the
/// article's `Base+0x44`) is `tag`; `None` for −1 (0x478660), which 0x478670 answers with a null
/// article (0x478678).
pub(super) fn library_by_tag(tags: &[(u32, Option<[u32; 2]>)], library: &[usize], tag: u32) -> Option<usize> {
    library.iter().copied().find(|&k| tags.get(k).is_some_and(|t| t.0 == tag))
}

/// Every placed article 0x4772F0 starts as a vertex-frame character (the module doc), in `.crp`
/// order: an item of the instance bundle (a `tr`, not a library template, `Base` byte 0 without
/// 0x40 — 0x477377), whose definition (0x47ED90, `ENDW` for an unknown tag) is not `kSmackable`,
/// whose tag names a library template with an `Anim` part whose second word is not 0, and whose
/// 0x476380 at rest resolves its first piece. A piece whose drawn article is not the record's own
/// (a `BaseGroup` set) is not taken: no shipped definition of such a character sets one (they are
/// all commented out), and the port draws the character with its own article's items.
pub fn track_people(track: &TrackAssets) -> Vec<PersonSpec> {
    let Ok(arts) = track.crp.articles(&track.crp_data) else { return Vec::new() };
    let tags = article_tags(track, &arts);
    let library = library_templates(track, &arts);
    let mut out = Vec::new();
    for (k, a) in arts.iter().enumerate() {
        let Ok(g) = track.crp.article_geometry(&track.crp_data, a) else { continue };
        let Some(b) = g.base.as_ref() else { continue };
        if g.transform.is_none() || b.is_library() || b.flags & 0x40 != 0 {
            continue;
        }
        let Some(def) = track.animdefs.lookup(b.tag_u32()) else { continue };
        if def.collide_type == "kSmackable" {
            continue;
        }
        // 0x47764A…0x47769A: the template of the item's own tag, its `Anim[1] > 0`
        let Some(lib) = library_by_tag(&tags, &library, b.tag_u32()) else { continue };
        if !tags[lib].1.is_some_and(|w| w[1] > 0) {
            continue;
        }
        // 0x4763BC: a definition without pieces starts nothing
        if def.pieces.is_empty() {
            continue;
        }
        let group = nfs_formats::animdefs::band_group(&def.bands, &def.band_pieces, 0.0);
        let mut pieces = Vec::new();
        let mut entry0 = k;
        for (i, (_, piece)) in def.pieces.iter().enumerate().skip(group.start).take(group.len()) {
            let base = library_by_tag(&tags, &library, group_tag(&piece.base_group)).unwrap_or(entry0);
            if i == group.start {
                entry0 = base;
            }
            // 0x476501…0x47651F: a template without `Anim`, or with both words 0, ends the pieces
            let Some(template) = library_by_tag(&tags, &library, group_tag(&piece.quat_group)) else { break };
            let Some(w) = tags[template].1.filter(|w| *w != [0, 0]) else { break };
            if w[1] == 0 || base != k {
                break;
            }
            pieces.push(PersonPiece { base, template, vert_frames: w[1], seconds_per_frame: piece.seconds_per_frame(), flags: piece.flags });
        }
        if pieces.is_empty() {
            continue;
        }
        out.push(PersonSpec { article: k, library: lib, ticks_per_vert_frame: def.ticks_per_vert_frame.unwrap_or(8), pieces });
    }
    out
}

/// One morphing draw item of a character: its mesh (an item of its [`TrackArticleGpu`]), the
/// vertices as uploaded (colours, normals, UVs of the base article) and the template's positions
/// per vertex frame, laid out as the item's mesh.
pub(super) struct PersonMesh {
    pub(super) mesh: MeshId,
    pub(super) scratch: Vec<Vertex>,
    pub(super) frames: Vec<Vec<[f32; 3]>>,
}

/// A character the port animates ([`TrackWorld::animate_people`]).
pub(super) struct TrackPerson {
    pub(super) article: usize,
    /// its [`TrackWorld::track_lods`] entry
    pub(super) gpu: Option<usize>,
    /// the base article's own `Anqt` (the lead's track)
    pub(super) track: Option<nfs_formats::crp::AnimTrack>,
    pub(super) seconds_per_frame: f32,
    pub(super) flags: nfs_formats::animdefs::PieceFlags,
    /// the player's heading: `atan2` of the zero velocity in the record's frame (0x4765DB)
    pub(super) heading: f32,
    /// the record's matrix (0x478554…0x478588: the identity for an `Anim` article, else its `tr`)
    pub(super) instance: Mat4,
    /// `Base`'s sphere in the article's own frame (0x4786A0)
    pub(super) centre: Vec3,
    pub(super) radius: f32,
    pub(super) ticks_per_vert_frame: u32,
    pub(super) vert_frames: u32,
    pub(super) meshes: Vec<PersonMesh>,
    /// the game tick the meshes were last written for
    pub(super) shown: Option<u32>,
    /// the sphere centre the ref was last registered / compared with (as [`AnimArticle::registered`])
    pub(super) registered: Vec3,
}

/// 0x450380's blend weights on game tick `tick`: the frame pair `(i, j)` and the fraction `f`.
/// `q = tick / tpvf` is the unsigned quotient (0x450528); the fraction is the x87's `tick / tpvf −
/// q` (`fild` of the tick as a 64-bit integer, `fidiv`, `fisub` of `q`, 0x450532…0x450548) rounded
/// to an `f32` (0x45054B); the 64-bit double holds the exact quotient's first 53 bits, ample for an
/// `f32` result.
pub fn vert_frame_blend(tick: u32, ticks_per_vert_frame: u32, frames: u32) -> (usize, usize, f32) {
    let tpvf = ticks_per_vert_frame.max(1);
    let n = frames.max(1);
    let q = tick / tpvf;
    let f = (f64::from(tick) / f64::from(tpvf) - f64::from(q)) as f32;
    ((q % n) as usize, (q.wrapping_add(1) % n) as usize, f)
}

/// 0x450609…0x450670 for one vertex: `x = f·b.x + (1 − f)·a.x`, `y = (1 − f)·a.y + f·b.y`, `z`
/// as `y`; `1 − f` is `fld 1.0` / `fsub f` (0x450609…0x45060F). Extended precision rounded to an
/// `f32` at each `fstp`: each product of two `f32`s is exact in an `f64`.
pub fn vert_frame_lerp(a: [f32; 3], b: [f32; 3], f: f32) -> [f32; 3] {
    let (f, g) = (f64::from(f), 1.0 - f64::from(f));
    [
        (f * f64::from(b[0]) + g * f64::from(a[0])) as f32,
        (g * f64::from(a[1]) + f * f64::from(b[1])) as f32,
        (g * f64::from(a[2]) + f * f64::from(b[2])) as f32,
    ]
}

impl TrackWorld {
    /// The characters of [`track_people`]: kept in [`Self::track_lods`] (instance items of the
    /// `.crp`), each with its lead's track and, per LOD item, the template's vertex frames read
    /// into the base article's primitive layout ([`nfs_formats::crp::Crp::article_geometry_vt_of`]).
    pub(super) fn people(track: &TrackAssets, geometry: &nfs_assets::track::TrackGeometry, specs: &[PersonSpec], track_lods: &[TrackArticleGpu], cull_articles: &[Option<CullArticle>]) -> Vec<TrackPerson> {
        let arts = track.crp.articles(&track.crp_data).unwrap_or_default();
        let mut out = Vec::new();
        for spec in specs {
            let Some(piece) = spec.pieces.first() else { continue };
            let (Some(own), Some(art), Some(tpl)) = (geometry.world.iter().find(|a| a.index == spec.article), arts.get(piece.base), arts.get(piece.template)) else { continue };
            let gpu = track_lods.iter().position(|g| g.article == spec.article);
            // 0x47854F…0x478588: an `Anim` article's record holds the identity, any other its `tr`
            let anim0 = art.level(b"Anim").and_then(|e| track.crp.entry_data(&track.crp_data, e).ok()).filter(|d| d.len() >= 4).map(|d| bytes::read_u32(d, 0));
            let instance = if anim0.is_some_and(|w| w != 0) { Mat4::IDENTITY } else { own.transform };
            let Some((centre, radius, _)) = article_base(track, art) else { continue };
            let mut meshes = Vec::new();
            if let Some(g) = gpu.and_then(|g| track_lods.get(g)) {
                for ((lod, items), (_, src)) in g.lods.iter().zip(&own.lods) {
                    // the template's frames over this LOD's primitives; a frame the template lacks,
                    // or one whose layout differs, leaves the LOD unmorphed (no shipped one)
                    let frames: Option<Vec<Vec<nfs_assets::mesh::MaterialMesh>>> = (0..piece.vert_frames)
                        .map(|f| {
                            let gf = track.crp.article_geometry_vt_of(&track.crp_data, art, tpl, f as u16, *lod).ok()?;
                            let mut skipped = 0;
                            Some(nfs_assets::mesh::article_parts(&gf, *lod, &mut skipped))
                        })
                        .collect();
                    let Some(frames) = frames.filter(|fr| fr.iter().all(|m| m.len() == src.len())) else {
                        tracing::warn!(article = spec.article, lod, "vertex-frame character: the template's frames do not fit the article's LOD; drawn unmorphed");
                        continue;
                    };
                    for (i, (it, mm)) in items.iter().zip(src).enumerate() {
                        let per: Vec<Vec<[f32; 3]>> = frames.iter().map(|fr| fr[i].mesh.vertices.iter().map(|v| v.position).collect()).collect();
                        if per.iter().any(|p| p.len() != mm.mesh.vertices.len()) {
                            continue;
                        }
                        meshes.push(PersonMesh { mesh: it.mesh, scratch: mm.mesh.vertices.clone(), frames: per });
                    }
                }
            }
            // 0x476588…0x4765E0: the zero velocity in the record's frame, its `atan2(x, z)`
            // PORT-DEVIATION D1 (RE/notes/PORT-DEVIATIONS.md): portable atan2, not std; original 0x532860 (atan2 → turns, x87).
            let heading = nfs_math::portable::atan2f(0.0, 0.0);
            out.push(TrackPerson {
                article: spec.article,
                gpu,
                track: own.animation.clone(),
                seconds_per_frame: piece.seconds_per_frame,
                flags: piece.flags,
                heading,
                instance,
                centre,
                radius,
                ticks_per_vert_frame: spec.ticks_per_vert_frame,
                vert_frames: piece.vert_frames,
                meshes,
                shown: None,
                registered: cull_articles.get(spec.article).and_then(|c| c.as_ref()).map_or(Vec3::ZERO, |c| c.centre),
            });
        }
        out
    }

    /// The characters on game tick `tick` (64 Hz, the race clock — the original's `gGameTick`): the
    /// lead's sample (0x4769E0: `Anqt` at `tick` game ticks since the load, the record's matrix
    /// after it) on every item of the article and its `Base` sphere through it (0x4786A0, slot 5
    /// 0x4780C0), and each morphing item's vertices blended by 0x450380 (the module doc). Drawing
    /// only: nothing here is read by the simulation.
    pub fn animate_people(&mut self, r: &mut Renderer, tick: u32) {
        for k in 0..self.people.len() {
            let p = &mut self.people[k];
            if p.shown == Some(tick) {
                continue;
            }
            p.shown = Some(tick);
            let m = match p.track.as_ref() {
                Some(t) => p.instance * sample_piece(t, p.seconds_per_frame, p.flags, p.heading, Vec3::ZERO, tick).0,
                None => p.instance,
            };
            let (i, j, f) = vert_frame_blend(tick, p.ticks_per_vert_frame, p.vert_frames);
            for pm in &mut p.meshes {
                let (Some(a), Some(b)) = (pm.frames.get(i), pm.frames.get(j)) else { continue };
                for (v, (pa, pb)) in pm.scratch.iter_mut().zip(a.iter().zip(b)) {
                    v.position = vert_frame_lerp(*pa, *pb, f);
                }
                r.update_mesh_vertices(pm.mesh, &pm.scratch);
            }
            let (article, gpu) = (p.article, p.gpu);
            let (centre, radius) = (m.transform_point3(p.centre), m.transform_vector3(Vec3::splat(p.radius)).max_element());
            if let (Some(gi), Some(g)) = (gpu, gpu.and_then(|g| self.track_lods.get_mut(g))) {
                for (l, (_, items)) in g.lods.iter_mut().enumerate() {
                    for (n, it) in items.iter_mut().enumerate() {
                        if it.transform != m {
                            it.transform = m;
                            it.motion_id = nfs_renderer::motion_article(gi, l, n); // ENHANCEMENT E37 (ENH-MOTIONID)
                        }
                    }
                }
            }
            if let Some(Some(c)) = self.cull_articles.get_mut(article) {
                c.centre = centre;
                c.radius = radius;
            }
        }
    }
}

#[cfg(test)]
mod people_tests {
    use super::*;

    /// 0x450528…0x450552: eight ticks a frame, the pair wraps at the template's count, the
    /// fraction steps by an eighth.
    #[test]
    fn the_frame_pair_follows_the_game_tick() {
        assert_eq!(vert_frame_blend(0, 8, 11), (0, 1, 0.0));
        assert_eq!(vert_frame_blend(12, 8, 11), (1, 2, 0.5));
        // q = 87 → i = 87 mod 11 = 10, j = 88 mod 11 = 0
        assert_eq!(vert_frame_blend(87 * 8 + 2, 8, 11), (10, 0, 0.25));
        // DOC3: three ticks a frame
        let (i, j, f) = vert_frame_blend(7, 3, 21);
        assert_eq!((i, j), (2, 3));
        assert!((f - 1.0 / 3.0).abs() < 1e-7);
    }

    /// 0x450609…0x450670: the two frames' positions blended by the fraction.
    #[test]
    fn the_blend_is_the_lerp_of_the_two_frames() {
        assert_eq!(vert_frame_lerp([0.0, 2.0, 4.0], [8.0, 6.0, 0.0], 0.25), [2.0, 3.0, 3.0]);
        assert_eq!(vert_frame_lerp([1.0, 1.0, 1.0], [5.0, 5.0, 5.0], 0.0), [1.0, 1.0, 1.0]);
    }

    /// The shipped characters (`RE/notes/crp-geometry.md` §7.2's table): coastal's two fishermen,
    /// farmland's two sweepers, forest's wavers, industrial's hammer man, three welders and the
    /// docker; none on alps.
    #[test]
    fn the_shipped_characters_are_found() {
        let Ok(paths) = nfs_assets::GamePaths::locate() else { return };
        let names = |track: &str| -> Vec<(String, String, u32, u32)> {
            let t = TrackAssets::load(&paths, track).expect("track");
            let arts = t.crp.articles(&t.crp_data).unwrap();
            track_people(&t)
                .iter()
                .map(|p| {
                    let name = |k: usize| t.crp.article_geometry(&t.crp_data, &arts[k]).unwrap().name;
                    (name(p.article), name(p.library), p.pieces[0].vert_frames, p.ticks_per_vert_frame)
                })
                .collect()
        };
        let s = |a: &str, b: &str, n: u32, t: u32| (a.to_string(), b.to_string(), n, t);
        assert_eq!(names("coastal"), vec![s("FishermanPointing", "FishermanPointing", 41, 8), s("FishermanPulling", "FishermanPulling", 16, 8)]);
        assert_eq!(names("farmland"), vec![s("Sweeper", "Sweeper", 31, 8), s("Sweeper01", "Sweeper", 31, 8)]);
        assert_eq!(names("forest"), vec![s("WaverWoman", "WaverWoman", 46, 8), s("WaverMan", "WaverMan", 46, 8)]);
        assert_eq!(
            names("industrial"),
            vec![
                s("HAMMERMAN", "HammerMan", 11, 8),
                s("STEELMILLWELDER", "SteelMillWelder", 11, 8),
                s("STEELMILLWELDER01", "SteelMillWelder", 11, 8),
                s("STEELMILLWELDER02", "SteelMillWelder", 11, 8),
                s("DockerCarryBox", "DockerCarryBox", 21, 3),
            ]
        );
        assert!(names("alps").is_empty());
    }

    /// 0x4767D0: the `kCylinder` characters (industrial's hammer man and welders, forest's wavers)
    /// have their lead from the load, so every car drives through them (answer 0) whatever its
    /// speed — not the solid / breaking cylinder a first hit made of them before.
    #[test]
    fn the_cylinder_characters_are_drive_through() {
        let Ok(paths) = nfs_assets::GamePaths::locate() else { return };
        for (track, want) in [("industrial", 4), ("forest", 2)] {
            let t = TrackAssets::load(&paths, track).expect("track");
            let people: std::collections::HashSet<usize> = track_people(&t).iter().map(|p| p.article).collect();
            let props = track_props(&t);
            let theirs: Vec<_> = props.iter().filter(|p| people.contains(&p.article)).collect();
            assert_eq!(theirs.len(), want, "{track}");
            for p in theirs {
                assert_eq!(p.breakable.as_ref().and_then(|b| b.started.get()), Some((0, Vec3::ZERO)), "{track}");
                for v in [Vec3::ZERO, Vec3::new(0.0, 0.0, 40.0)] {
                    assert_eq!(p.answer(500, v), 0, "{track}");
                }
            }
            // every other prop is untouched at the load
            assert!(props.iter().filter(|p| !people.contains(&p.article)).all(|p| p.breakable.as_ref().is_none_or(|b| b.started.get().is_none())));
        }
    }
}
