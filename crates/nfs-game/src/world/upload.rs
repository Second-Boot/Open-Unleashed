//! A track's upload: its articles, textures, LODs, smackables and the enhancements' own data (`TrackWorld`).

use super::*;

impl TrackWorld {
    pub fn upload(r: &mut Renderer, track: &TrackAssets) -> anyhow::Result<Self> {
        let geometry = track.build_geometry()?;
        let materials = track.materials()?;
        let tex_ids = Self::upload_track_textures(r, track);
        // ENHANCEMENT E41 / ENH-LIVETEX: the originals are always uploaded as master does; with E41 on and a pack present, the pack's images
        // (x2 / x4 by the level) are uploaded NEXT TO them as their twins, and a material shows the twin while E41 is on (the sizes of
        // everything else, the UVs, stay the original's: the shader samples normalized UVs). Off: no pack lookup at all, nothing extra.
        let mut hd_set: Option<HdSet> = None;
        if let Some(pack) = hd_pack_for(r, track) {
            let jobs = track_hd_jobs(track, &tex_ids);
            hd_set = Some(upload_hd_twins(r, pack, &jobs, &track_hd_keys(track), "track"));
        }
        let methods = track.crp.render_methods(&track.crp_data).unwrap_or_default();
        let mut mat_ids: HashMap<u16, MaterialId> = HashMap::new();
        let mut material_for = |r: &mut Renderer, id: u16| {
            *mat_ids.entry(id).or_insert_with(|| {
                let m = materials.get(id as usize);
                let tex = m.and_then(|m| tex_ids.get(&m.texture_name()));
                // blending is the `Rs` block's state 0x0A (2 = on, `thrash.md` §6c) — the material's
                // own block where its `mt` carries one (the `…MatState` materials, 0x44AD3B), else
                // its method's; with it on, an opaque texture draws as if it were off. Every shipped
                // material has a block; the rule by name stays only for a broken file
                let rs = m.and_then(|m| nfs_assets::track::render_states(&methods, m));
                let blend = |m: &nfs_formats::crp::Material| rs.map_or(m.render_method != "Opaque", |rs| rs[1] == 2);
                let alpha = tex.map(|t| t.1).unwrap_or(false) && m.map(blend).unwrap_or(true);
                // the cull, Thrash state 2 (`thrash.md` §6d.2): 1 is the view's own — back faces,
                // the other winding under `MIRROR` (`view_cull`) — and 0 none (the `…MatState`
                // materials' own blocks)
                let cull_back = rs.is_none_or(|rs| rs[3] == 1);
                // the depth bias, Thrash state 0x18 (`thrash.md` §6d.3): −3 on the `S_Normal` /
                // `S_UVAnimate` ground shadows (castle, coastal, farmland, forest, canyon), 0 else
                let depth_bias = rs.map_or(0, |rs| rs[4]);
                // `FakeSort`'s `LayerFalseSort1` / `2` (0x800F / 0x8010): drawn twice, depth writes
                // off and then on, at `SPECIALFX` 3 always and at 2 by the runtime pick; below 2
                // (0x44EC80's jump table, 0 and 1 unconditionally) one draw, texture filter
                // `POINT` instead — `Renderer::set_fakesort_mode` (`FakeSortMode`), gated on
                // `App::fakesort_mode` in `porsche/main.rs` (`thrash.md` §6d.4, read to the
                // instruction 2026-09-27). This flag only says the material *carries* the
                // `FakeSort` method; which of the two arms (or the runtime per-item fold,
                // `DrawItem::fakesort_near` set below) draws it is decided per frame/per item.
                let false_sort = m.and_then(|m| methods.iter().find(|r| r.name == m.render_method).map(|r| r.built_ops(0, m.op_mask).any(|o| o.class == 0x800F))).unwrap_or(false);
                // the material's address modes, states 0x41 / 0x42 (`thrash.md` §7): 0 clamps
                let clamp = m.map_or([false; 2], |m| m.address.map(|a| a == 0));
                r.create_material(MaterialDesc { texture: tex.map(|t| t.0), alpha_blend: alpha, cull_back, depth_test: true, env_texture: None, env_mix: 0.0, env_variant: 0, sky_map: false, blend_pair: 0, clamp, lod_bias: m.map_or(0.0, |m| m.lod_bias), device_states: true, view_cull: true, depth_bias, false_sort, reflect: nfs_renderer::Reflect::NONE })
            })
        };
        // The track's own geometry: the walk 0x47F890 draws each article on its own through its
        // drawer with the LOD the distance picks (`RE/RENDERING.md` "The track draw's culling"), so
        // every placed article keeps its own meshes per LOD and per material, at its own transform.
        // (history: `game-history.md` §9.4)
        // `WSceneBundle`'s own tree contribution (`scene_props`'s doc: `0x46D1D0` over `[0x628168]`)
        // is appended after the crp-article props so every index a `Breakable`/`SmackableSpawn`
        // stored before this point (keyed by `.crp` article, not by position in `props`) stays
        // valid; the caller (`track_tree_order`, below) is told the appended range so it can
        // still put the scene bundle *first* in the tree's own insertion order, matching the
        // original (`0x487abd` runs before any other bundle's `Load`).
        let mut props = track_props(track);
        let scene_start = props.len();
        props.extend(scene_props(track, &geometry));
        let scene_indices: Vec<usize> = (scene_start..props.len()).collect();
        // the vertex-frame characters (0x4772F0's non-smackable branch): started at the load, their
        // pieces never torn down (`people.rs`), so they stay the article's own items in `track_lods`
        let people_specs = track_people(track);
        let person_articles: std::collections::HashSet<usize> = people_specs.iter().map(|p| p.article).collect();
        // a breakable's own article is drawn on its own so that its pieces can replace it
        let breakable_articles: std::collections::HashSet<usize> =
            props.iter().filter_map(|p| p.breakable.as_ref().map(|b| b.article)).filter(|k| !person_articles.contains(k)).collect();
        // the track's smackables (0x4772F0 over the instance bundle), after the mission scene's in
        // `[WTrack+0x34]` and at most 125 in all (0x4888B0, 0x488926): each is a car record whose
        // article is drawn apart, at its body's pose
        let scene_smackables = geometry
            .instances
            .iter()
            .filter(|i| i.source == 1 && geometry.library.iter().any(|a| a.tag == i.tag) && track.animdefs.lookup(i.tag).is_some_and(|d| d.collide_type == "kSmackable"))
            .count();
        let track_smackables: Vec<SmackableSpawn> = track_smackable_articles(track)
            .into_iter()
            .filter_map(|k| geometry.world.iter().find(|a| a.index == k))
            .filter_map(|a| track_smackable_spawn(track, a, &geometry.library))
            .take(MAX_SMACKABLES.saturating_sub(scene_smackables))
            .collect();
        let smackable_articles: std::collections::HashSet<usize> = track_smackables
            .iter()
            .filter_map(|s| match s.owner {
                SmackableOwner::Article(k) => Some(k),
                SmackableOwner::Element(_) => None,
            })
            .collect();
        // The one world article whose `Base` tag carries an `animdefs.txt` `SECTION:Audio`
        // `SoundDef` (`engine-audio.md` §7.3/§7.4, `COVERAGE-2026-09-26.md` §14.38): on every
        // shipped track this is at most one article — autobahn's `"Locomotive"`, `tag=TRAN`. It
        // owns its own `Anqt` track (not an `animdefs.txt SECTION:ANIM`/`PIECE` — `TRAN` has none —
        // so it is *not* one of the two looping dockers this struct's `animated` field doc
        // describes; that doc predates this finding) and is drawn through the same
        // [`AnimatedProp`]/[`TrackWorld::animate`] machinery as those, not through `track_lods`'
        // fixed-transform path, so it is excluded from the static loop below.
        let sound_articles: std::collections::HashSet<usize> = geometry
            .world
            .iter()
            .filter(|a| a.animation.is_some() && track.animdefs.sound_by_fourcc(a.tag).is_some())
            .map(|a| a.index)
            .collect();
        // ENHANCEMENT E26: `road_centres`, the wet road's mesh centres
        // the materials whose method builds `Headlights::LayerUVLight` (as `mark_lit_items` reads them): their meshes'
        // vertices are kept for the decal's per-piece gate
        let uv_methods = nfs_assets::track::uv_light_methods(&track.crp, &track.crp_data);
        let uv_material = |id: u16| materials.get(id as usize).is_some_and(|m| uv_methods.contains(&m.render_method));
        let mut decal_pieces: HashMap<MeshId, DecalPiece> = HashMap::new();
        let (mut track_lods, road_centres) = Self::upload_track_lods(r, &geometry, &materials, &|k| breakable_articles.contains(&k) || smackable_articles.contains(&k), &mut material_for, &uv_material, &mut decal_pieces);
        let mut lists = ItemLists::default();
        let broken = Self::breakables(r, track, &geometry, &props, &person_articles, &mut lists, &mut material_for);
        let (moved, smack_anims) = Self::upload_track_smackables(r, track, &geometry, &track_smackables, &mut lists, &mut material_for);
        // The `sound_articles` object above ("Locomotive"/`tag=TRAN`) only feeds the ambient
        // sound here ([`AnimatedSound`]); its picture is drawn like every other `WAnimBundle` article
        // (`track_lods`, [`TrackWorld::animate_articles`]). A `WAnimBundle` article with no
        // `animdefs.txt` piece plays at 0.1 s a frame, always looping (`WAnimBundle::Load` 0x4777F0,
        // 0x4779DF…0x4779F7: `0x471490(…, flags=[0x5B45A4] = 1, 0.1f, …)`), started at track load
        // (0x477A0E) and sampled on the race clock from phase 0. CONFIRMED; the full trace:
        // `RE/notes/game-history.md` §33.3.
        let animated_sound = Self::animated_sound(track, &geometry, &sound_articles);
        let lib_gpu = Self::upload_library(r, &geometry, &mut material_for, &uv_material, &mut decal_pieces);
        let arts = track.crp.articles(&track.crp_data).unwrap_or_default();
        let mut item_element = vec![None; lists.items.len()];
        let SceneItems { animated, smackables, instance_flares, scene_items } = Self::upload_scene_items(track, &geometry, &lib_gpu, &arts, &mut lists, &mut item_element);
        let ItemLists { mut items, instance_culls, item_cull } = lists;
        let (env_by_id, env_map) = Self::upload_env_textures(r, track);
        let flags: Vec<u32> = materials.iter().map(|m| m.flags).collect();
        let collision = geometry.collision_grid(20.0, &|mat| flags.get(mat as usize).copied().unwrap_or(0));
        // (history: `game-history.md` §9.6)
        let walls = nfs_physics::walls::WallSet::build(track.edges.iter().flat_map(|e| e.segments.iter().map(|s| s.loaded())), 30.0);
        // `WTrack+0x24`, wired: `insertAll(C)` (patches + `kCylinder`/`kBox` props, bundle by
        // bundle, `RE/RENDERING.md` "Bundle order, read 2026-09-28") then `insertAll(A)` (every
        // `.edg` wall in file order, `WallSet::build`'s own input order above).
        let patches = collision.patches();
        let mut tree_order = track_tree_order(&track.crp, &track.crp_data, &arts, &geometry.world, &patches, &props, &scene_indices);
        tree_order.extend((0..walls.walls().len()).map(nfs_physics::track_tree::TreeItem::Wall));
        let tree = nfs_physics::track_tree::TrackTree::build(&patches, &props, walls.walls(), &tree_order);
        let start = track
            .start_forward
            .as_ref()
            .and_then(|s| s.of_kind(&nfs_formats::scn::ElementKind::Trigger).next())
            .map(|e| Vec3::from(e.position))
            .unwrap_or(Vec3::ZERO);
        let ambient = track
            .map
            .section("header")
            .and_then(|h| h.get_f32_list("ambient"))
            .filter(|a| a.len() == 4)
            .map(|a| ((a[1] + a[2] + a[3]) / 3.0).clamp(AMBIENT_MIN, AMBIENT_MAX))
            .unwrap_or(AMBIENT_DEFAULT);
        tracing::info!(items = items.len(), triangles = collision.triangle_count(), walls = walls.len(), "track uploaded");
        if !animated.is_empty() {
            tracing::info!(props = animated.len(), "animated props");
        }
        let map_light = MapLight::from_map(&track.map);
        let SunInfo { sun_direction, data_sun, dusk_lamps, bake_light, sky_blocks_sun } = sun_info(track, &geometry, &materials);
        let map_sections = MapSection::all(&track.map);
        Self::mark_lit_items(track, &materials, &mat_ids, &mut items, &mut track_lods);
        // materials whose render method builds `RCustomLayers::LayerUVAnimate` (0x8001) — water
        // and flags/banners (`RE/drafts/round1/render-core.md` §4.4)
        let uv_animate: HashMap<MaterialId, nfs_assets::track::UvAnimate> = mat_ids
            .iter()
            .filter_map(|(id, mid)| materials.get(*id as usize).and_then(|m| nfs_assets::track::uv_animate(&methods, m)).map(|a| (*mid, a)))
            .collect();
        let sheet_crp = tag_water_and_sheets(track, &materials, &methods, &mat_ids, &mut items, &mut track_lods);
        tag_decals_under_casters(&geometry, &materials, &methods, &mat_ids, &items, &mut track_lods);
        tracing::info!(props = props.len(), breakable = props.iter().filter(|p| p.breakable.is_some()).count(), "track props");
        let projectors = track_projectors(track);
        let projector_texture = projectors.first().and_then(|p| tex_ids.get(&p.texture)).map(|t| t.0);
        let projector_registered = vec![false; projectors.len()];
        let cull_articles = cull_articles(track);
        let population = tree_population_with_scene(track, &cull_articles, &scene_items);
        let fitted = std::sync::Arc::new(crate::fitted_tree::FittedTree::new(population.min, population.max, &population.points));
        let (article_nodes, article_seq) = build_article_nodes(&fitted, &cull_articles);
        let next_seq = article_seq.iter().filter(|&&q| q != u32::MAX).count() as u32;
        let anim_articles = Self::anim_articles(track, &cull_articles, &mut track_lods);
        let people = Self::people(track, &geometry, &people_specs, &track_lods, &cull_articles);
        if !people.is_empty() {
            tracing::info!(people = people.len(), morphing = people.iter().map(|p| p.meshes.len()).sum::<usize>(), "track vertex-frame characters");
        }
        let lbeams = find_lbeams(&geometry, &anim_articles, &sheet_crp, &track_lods);
        let gi = build_gi_state(track, &geometry, &track_lods, &anim_articles, &breakable_articles, &smackable_articles);
        let occluders = track_occluders(track);
        tracing::info!(articles = cull_articles.iter().flatten().count(), drawn = track_lods.len(), lods = track_lods.iter().map(|a| a.lods.len()).sum::<usize>(), occluders = occluders.len(), instances = instance_culls.len(), "track culling");
        let mut world = Self {
            items,
            item_element,
            hidden: std::collections::HashSet::new(),
            env_map,
            collision,
            fitted,
            props,
            patches,
            walls,
            tree,
            start,
            ambient,
            map_light,
            sun_direction,
            data_sun,
            dusk_lamps,
            bake_light,
            sky_blocks_sun,
            map_sections,
            env_by_id,
            smackables: smackables.into_iter().chain(track_smackables).take(MAX_SMACKABLES).collect(),
            moved,
            smack_anims,
            animated,
            animated_sound,
            broken,
            flares: track_flares(track),
            emitters: track_emitters(track),
            projectors,
            projector_texture,
            tex_ids,
            hd: hd_set,
            projector_registered,
            cull_articles,
            article_nodes,
            article_seq,
            track_lods,
            road_centres,
            decal_pieces,
            decal_frame: None,
            head_map: Vec::new(),
            gi,
            occluders,
            instance_culls,
            instance_regs: Vec::new(),
            instance_flares,
            item_cull,
            uv_animate,
            uv_plan: UvPlan::default(),
            anim_articles,
            people,
            lbeams,
            lbeam_hidden: false,
            next_seq,
        };
        world.register_instances();
        Ok(world)
    }

    /// Every track texture in one go: the pixels are written from worker threads, the ids are the
    /// same consecutive ones, in file order. Keyed by name: `(id, has_alpha)`.
    pub(super) fn upload_track_textures(r: &mut Renderer, track: &TrackAssets) -> HashMap<String, (nfs_renderer::TextureId, bool)> {
        let mut tex_ids = HashMap::new();
        // ENHANCEMENT E2: a texture the data ships with ONE level gets a generated chain (alpha-tested
        // coverage kept for the cut-outs); sampled at level 0 only while E2 is off, so master's result
        let single = track.textures.iter().filter(|t| t.mips.len() == 1 && t.width.max(t.height) > 1).count();
        tracing::info!(single_level = single, total = track.textures.len(), "track textures without mips (ENHANCEMENT E2 generates their chains)");
        let items: Vec<(u32, u32, &[Vec<u8>], Option<nfs_renderer::MipAlpha>)> =
            track.textures.iter().map(|t| (t.width, t.height, t.mips.as_slice(), Some(nfs_renderer::MipAlpha::for_texture(t.has_alpha)))).collect();
        for (tex, id) in track.textures.iter().zip(r.upload_textures_gen(&items)) {
            tex_ids.insert(tex.name.clone(), (id, tex.has_alpha));
        }
        tex_ids
    }

    /// Every placed world article's meshes per LOD at its own transform (the walk 0x47F890 draws
    /// each through its drawer), but those `skip` names (the breakables', the smackables'), with
    /// each part's flag word, key word and world sphere centre.
    pub(super) fn upload_track_lods(
        r: &mut Renderer,
        geometry: &nfs_assets::track::TrackGeometry,
        materials: &[nfs_formats::crp::Material],
        skip: &dyn Fn(usize) -> bool,
        material_for: &mut dyn FnMut(&mut Renderer, u16) -> MaterialId,
        uv_material: &dyn Fn(u16) -> bool,
        decal_pieces: &mut HashMap<MeshId, DecalPiece>,
    ) -> (Vec<TrackArticleGpu>, HashMap<MeshId, Vec3>) {
        let mut track_lods: Vec<TrackArticleGpu> = Vec::new();
        let mut road_centres: HashMap<MeshId, Vec3> = HashMap::new();
        for art in &geometry.world {
            if skip(art.index) {
                continue;
            }
            let lods = art
                .lods
                .iter()
                .map(|(lod, meshes)| {
                    // ENHANCEMENT E9: every part takes a car's sun shadow, a part whose material is not drivable ground
                    // (surface type `flags & 0xF` = 0, `collision_grid`) also casts one
                    (*lod, meshes.iter().map(|mm| {
                        let mesh = r.upload_mesh(&mm.mesh);
                        if uv_material(mm.material) {
                            decal_pieces.insert(mesh, DecalPiece::of(&mm.mesh));
                        }
                        let surface = materials.get(mm.material as usize).map(|m| m.flags & 0xF);
                        // ENHANCEMENT E26: surface type 1 (tarmac, the type the original's wet spray tests, `wheel_input`) is the road
                        // the rain wets; its mesh centre (world space) is kept for the slice lookup of its wetness
                        let road = if surface == Some(1) && !mm.mesh.vertices.is_empty() {
                            let (lo, hi) = nfs_math::aabb_of(mm.mesh.vertices.iter().map(|v| Vec3::from(v.position))).unwrap_or(nfs_math::EMPTY_AABB);
                            road_centres.insert(mesh, art.transform.transform_point3((lo + hi) * 0.5));
                            nfs_renderer::CSM_ROAD
                        } else {
                            0
                        };
                        DrawItem { csm: nfs_renderer::CSM_RECEIVE | road | if surface.is_some_and(|f| f != 0) { 0 } else { nfs_renderer::CSM_CAST }, ..DrawItem::new(mesh, material_for(r, mm.material), art.transform) }
                    }).collect())
                })
                .collect();
            let parts = art.lods.iter().map(|(_, meshes)| meshes.iter().map(|mm| (mm.flags, mm.key_hi, art.transform.transform_point3(Vec3::from(mm.centre)))).collect()).collect();
            track_lods.push(TrackArticleGpu { article: art.index, lods, parts });
        }
        (track_lods, road_centres)
    }

    /// Each track smackable's article: an instance item of its own (the walk answers it through
    /// 0x4786A0 with the body's pose, 0x450010 picks the LOD from its own records), every LOD
    /// uploaded, drawn at `pose · home⁻¹ · tr` ([`Self::place_smackable`]).
    #[allow(clippy::type_complexity)]
    pub(super) fn upload_track_smackables(
        r: &mut Renderer,
        track: &TrackAssets,
        geometry: &nfs_assets::track::TrackGeometry,
        track_smackables: &[SmackableSpawn],
        lists: &mut ItemLists,
        material_for: &mut dyn FnMut(&mut Renderer, u16) -> MaterialId,
    ) -> (HashMap<SmackableOwner, (Mat4, Vec<(usize, Mat4)>)>, Vec<SmackAnim>) {
        let ItemLists { items, instance_culls, item_cull } = lists;
        let mut moved: HashMap<SmackableOwner, (Mat4, Vec<(usize, Mat4)>)> = HashMap::new();
        let mut smack_anims: Vec<SmackAnim> = Vec::new();
        let arts = track.crp.articles(&track.crp_data).unwrap_or_default();
        for sp in track_smackables {
            let SmackableOwner::Article(k) = sp.owner else { continue };
            let Some(own) = geometry.world.iter().find(|a| a.index == k) else { continue };
            let slot = arts.get(k).and_then(|a| article_base(track, a)).map(|(centre, radius, lods)| {
                instance_culls.push(InstanceCull { centre, radius, lods, first_item: items.len(), broken: None, article: Some(k) });
                instance_culls.len() - 1
            });
            let first = items.len();
            let drawn = if slot.is_some() { &own.lods[..] } else { &own.lods[..own.lods.len().min(1)] };
            for (lod, meshes) in drawn {
                for mm in meshes {
                    items.push(DrawItem { csm: nfs_renderer::CSM_RECEIVE | nfs_renderer::CSM_CAST, ..DrawItem::new(r.upload_mesh(&mm.mesh), material_for(r, mm.material), own.transform) });
                    item_cull.push(slot.map(|s| (s, *lod)));
                }
            }
            moved.insert(sp.owner, (sp.pose().inverse(), (first..items.len()).map(|i| (i, own.transform)).collect()));
            smack_anims.push(SmackAnim { article: k, slot, home: sp.position, position: sp.position, state: 0, armed: false });
        }
        (moved, smack_anims)
    }

    /// The headlight flags of every item: `headlit` where the material's render method builds
    /// `Headlights::LayerVertexLight`, `uv_lit` where it builds `Headlights::LayerUVLight`.
    pub(super) fn mark_lit_items(
        track: &TrackAssets,
        materials: &[nfs_formats::crp::Material],
        mat_ids: &HashMap<u16, MaterialId>,
        items: &mut [DrawItem],
        track_lods: &mut [TrackArticleGpu],
    ) {
        // the items whose render method builds `Headlights::LayerVertexLight` (0x8002 / 0x8003)
        let lit_methods = nfs_assets::track::vertex_light_methods(&track.crp, &track.crp_data);
        let lit: std::collections::HashSet<MaterialId> = mat_ids
            .iter()
            .filter(|(id, _)| materials.get(**id as usize).is_some_and(|m| lit_methods.contains(&m.render_method)))
            .map(|(_, mid)| *mid)
            .collect();
        // the items whose render method builds `Headlights::LayerUVLight` (0x8004) — the `HEAD`
        // decal of `lighting.md` §5.2, two layers in every night track's `Opaque` method
        let uv_methods = nfs_assets::track::uv_light_methods(&track.crp, &track.crp_data);
        let uv: std::collections::HashSet<MaterialId> = mat_ids
            .iter()
            .filter(|(id, _)| materials.get(**id as usize).is_some_and(|m| uv_methods.contains(&m.render_method)))
            .map(|(_, mid)| *mid)
            .collect();
        for it in all_items_mut(items, track_lods) {
            it.headlit = lit.contains(&it.material);
            it.uv_lit = uv.contains(&it.material);
        }
    }

    /// Every `WAnimBundle` article moves with its own player: its draw items start at
    /// frame 0's matrix, the same the registration used.
    pub(super) fn anim_articles(track: &TrackAssets, cull_articles: &[Option<CullArticle>], track_lods: &mut [TrackArticleGpu]) -> Vec<AnimArticle> {
        let mut anim_articles: Vec<AnimArticle> = Vec::new();
        let arts = track.crp.articles(&track.crp_data).unwrap_or_default();
        for (i, c) in cull_articles.iter().enumerate() {
            let Some(c) = c.as_ref().filter(|c| c.drawer == ArticleDrawer::Anim) else { continue };
            let Some(track_anim) = arts.get(i).and_then(|a| track.crp.article_animation(&track.crp_data, a)) else { continue };
            let Some((centre, radius, _)) = arts.get(i).and_then(|a| article_base(track, a)) else { continue };
            let matrix = anim_matrix(&track_anim, 0.0, WANIM_BUNDLE_DEFAULT_SECONDS_PER_FRAME, WANIM_BUNDLE_DEFAULT_LOOPING);
            let gpu = track_lods.iter().position(|g| g.article == i);
            if let Some(g) = gpu.and_then(|g| track_lods.get_mut(g)) {
                for (_, its) in g.lods.iter_mut() {
                    for it in its.iter_mut() {
                        it.transform = matrix;
                    }
                }
            }
            anim_articles.push(AnimArticle { article: i, track: track_anim, centre, radius, gpu, matrix, registered: c.centre });
        }
        anim_articles
    }

    /// The ambient sound of the one `WAnimBundle` article whose tag carries a `SoundDef` (see
    /// [`Self::upload`]'s `sound_articles`), at the bundle's default rate and loop.
    pub(super) fn animated_sound(track: &TrackAssets, geometry: &nfs_assets::track::TrackGeometry, sound_articles: &std::collections::HashSet<usize>) -> Option<AnimatedSound> {
        let mut animated_sound: Option<AnimatedSound> = None;
        for art in geometry.world.iter().filter(|a| sound_articles.contains(&a.index)) {
            let Some(def) = track.animdefs.sound_by_fourcc(art.tag) else { continue };
            let Some(anim) = art.animation.clone() else { continue };
            if animated_sound.is_none() {
                animated_sound = Some(AnimatedSound {
                    def: *def,
                    label: art.name.clone(),
                    track: anim,
                    seconds_per_frame: WANIM_BUNDLE_DEFAULT_SECONDS_PER_FRAME,
                    looping: WANIM_BUNDLE_DEFAULT_LOOPING,
                    ambience_index: None,
                });
            }
        }
        animated_sound
    }

    /// The library articles' meshes, every LOD, uploaded once per tag.
    pub(super) fn upload_library(
        r: &mut Renderer,
        geometry: &nfs_assets::track::TrackGeometry,
        material_for: &mut dyn FnMut(&mut Renderer, u16) -> MaterialId,
        uv_material: &dyn Fn(u16) -> bool,
        decal_pieces: &mut HashMap<MeshId, DecalPiece>,
    ) -> HashMap<u32, Vec<LodMeshes>> {
        // every LOD of each library article, by tag (the first article with it, as 0x478640 finds
        // the template); every shipped one has a single LOD
        let mut lib_gpu: HashMap<u32, Vec<LodMeshes>> = HashMap::new();
        for art in &geometry.library {
            if lib_gpu.contains_key(&art.tag) {
                continue;
            }
            let lods = art
                .lods
                .iter()
                .map(|(lod, meshes)| {
                    (*lod, meshes.iter().map(|mm| {
                        let mesh = r.upload_mesh(&mm.mesh);
                        if uv_material(mm.material) {
                            decal_pieces.insert(mesh, DecalPiece::of(&mm.mesh));
                        }
                        (mesh, material_for(r, mm.material))
                    }).collect())
                })
                .collect();
            lib_gpu.insert(art.tag, lods);
        }
        lib_gpu
    }

    /// The `WSceneBundle`'s items (0x482EA0): each scene element (and the parked `DFLT` slots) drawn
    /// as its library article at the element's matrix, appended to `lists` with `item_element`
    /// kept parallel to `lists.items`.
    pub(super) fn upload_scene_items(
        track: &TrackAssets,
        geometry: &nfs_assets::track::TrackGeometry,
        lib_gpu: &HashMap<u32, Vec<LodMeshes>>,
        arts: &[nfs_formats::crp::Article],
        lists: &mut ItemLists,
        item_element: &mut Vec<Option<usize>>,
    ) -> SceneItems {
        let ItemLists { items, instance_culls, item_cull } = lists;
        let mut animated: Vec<AnimatedProp> = Vec::new();
        let mut missing_tags = std::collections::HashSet::new();
        let mut smackables: Vec<SmackableSpawn> = Vec::new();
        let mut instance_flares: Vec<(usize, TrackFlare)> = Vec::new();
        // the `WSceneBundle`'s items for the fitted tree's population: (article, world matrix)
        let mut scene_items: Vec<(usize, Mat4)> = Vec::new();
        // A scene with no GEOM element at all keeps the bundle's 64 parked slots live
        // (`[bundle+0x44] = (0x46D9C0() == 0)`, 0x487A51…0x487A5E; 0x482970 then leaves the count
        // `[+0x18]` at 64, 0x482C76, instead of `min(0x46D9C0(), 64)`, 0x482C81…0x482C97): every
        // slot is a `DFLT` item at (0, 9999.0, 0) with the identity matrix (0x482D3A…0x482D87:
        // `0x461C3C00`, 0x5BB2D0), registered and counted in the tree's box and vertex population
        // like a real element. **Reachable**: the five Monaco tracks and the skidpad ship no
        // `_fstart` / `_bstart` scene (and 0x46D330 loads none for a skill test's scene 0 on a
        // circuit), so every race there has no GEOM element (the earlier "every shipped
        // start file has 2–5" counted the thirteen files that exist). Local to the render walk —
        // `geometry.instances` (the ground triangles, `scene_props`' collision props) is untouched.
        let parked = parked_scene_slots(geometry.instances.len());
        for inst in geometry.instances.iter().chain(parked.iter()) {
            // `0x478640`'s search over the bundle's template records: on no match, `0x482EA0`
            // falls back to template index 0 (`0x482ebe`…`0x482ec0`'s `jge`/`xor eax,eax`), never
            // a skip — the first `'tr'∧library` article in `.crp` order (`geometry.library`'s own
            // build order, `TrackGeometry::build_geometry`'s `library.push`, matching `0x482970`'s
            // gate order). On every shipped track that first entry is `DFLT`
            // (`animdefs.txt`: `collideType=kCylinder`) — read 2026-09-28. Unreachable on shipped
            // data (every scene tag on every shipped track names one of the 70 shared articles,
            // swept below and in [`scene_props`]'s own doc), but no longer an invented skip.
            let tag = if lib_gpu.contains_key(&inst.tag) { Some(inst.tag) } else { geometry.library.first().map(|a| a.tag) };
            if let Some((tag, lods)) = tag.and_then(|t| lib_gpu.get(&t).map(|l| (t, l))) {
                let art = geometry.library.iter().find(|a| a.tag == tag);
                // the scene record's matrix (slot 5, 0x4828A0 → 0x539CD0): the element's position
                // and its 3×3 scaled by the per-cent values (0x482EA0, 0x46B020) — and nothing of the
                // library article's own `tr`: the template's record is the identity (0x482BF1), and
                // the draw 0x450380 pushes this matrix (0x450465…0x450477) and draws the article's
                // `vt` as they are, with no `tr` lookup on the way (`RE/RENDERING.md` "The instance
                // and scene items"). (history: `game-history.md` §9.5)
                let world_tr = inst.transform * Mat4::from_scale(inst.scale);
                if let Some(a) = art {
                    scene_items.push((a.index, world_tr));
                }
                // a looping `animdefs.txt` piece makes this prop play its own track (the matched
                // template's own tag, `tag` above — the fourcc-miss fallback's substitution
                // applies here too, not just to the mesh)
                let loop_piece = track
                    .animdefs
                    .by_fourcc(tag)
                    .and_then(|d| d.resting_pieces().find(|p| p.flags.looping).cloned());
                // the scene bundle's slot (0x482EA0): the walk answers it through 0x4786A0 with the
                // library article's `Base` and picks the LOD from its records (0x450010).
                // The sphere goes through the same matrix, the record's (0x4786A0).
                let cull = art.and_then(|a| arts.get(a.index)).and_then(|a| article_base(track, a)).map(|(centre, radius, clods)| {
                    instance_culls.push(InstanceCull { centre, radius, lods: clods, first_item: items.len(), broken: None, article: None });
                    instance_culls.len() - 1
                });
                // with no `Base` the lowest LOD alone, drawn always (port fallback)
                let drawn = if cull.is_some() { &lods[..] } else { &lods[..lods.len().min(1)] };
                for (lod, parts) in drawn {
                    for (mesh, material) in parts {
                        items.push(DrawItem { csm: nfs_renderer::CSM_RECEIVE | nfs_renderer::CSM_CAST, ..DrawItem::new(*mesh, *material, world_tr) });
                        item_element.push((inst.source == 1).then_some(inst.element));
                        item_cull.push(cull.map(|k| (k, *lod)));
                        if let (Some(p), Some(t)) = (loop_piece.as_ref(), art.and_then(|a| a.animation.as_ref())) {
                            animated.push(AnimatedProp {
                                item: items.len() - 1,
                                base: world_tr,
                                track: t.clone(),
                                seconds_per_frame: p.seconds_per_frame(),
                                looping: p.flags.looping,
                            });
                        }
                    }
                }
                // its flares, drawn with the item (0x450380's `ef` loop); an instance the walk has
                // no entry for (no `Base`) has none here
                if let (Some(k), Some(a)) = (cull, art.and_then(|a| arts.get(a.index).map(|c| (a.index, c)))) {
                    instance_flares.extend(article_flares(track, a.0, a.1, Mat4::IDENTITY).into_iter().map(|f| (k, f)));
                }
                if let Some(sp) = art.and_then(|a| smackable_spawn(track, a, inst)) {
                    smackables.push(sp);
                }
                // an `ENDW` (or any other `kBox`/`kCylinder`) scene element's own collision prop is
                // built once, by [`scene_props`] into the tree (`WSceneBundle`'s own contribution,
                // real source, not the wall-set edges this used to invent here before 2026-09-28 —
                // `RE/RENDERING.md` "The tree, wired"'s skill-test paragraph).
            } else if inst.source == 1 {
                // unreachable on shipped data: `geometry.library` is never empty (every track
                // carries the 70 shared articles, so `tag` above is always `Some`)
                missing_tags.insert(inst.tag);
            }
        }
        if !instance_flares.is_empty() {
            tracing::info!(flares = instance_flares.len(), "scene instance flares");
        }
        if !missing_tags.is_empty() {
            tracing::warn!(tags = ?missing_tags.iter().map(|t| String::from_utf8_lossy(&t.to_le_bytes()).into_owned()).collect::<Vec<_>>(), "mission props without a library article");
        }
        SceneItems { animated, smackables, instance_flares, scene_items }
    }

    /// Every `.env` texture uploaded, keyed by its SHPI name as the `.map` sections spell it, and
    /// the sky map (`SKY`, else the first).
    pub(super) fn upload_env_textures(r: &mut Renderer, track: &TrackAssets) -> (HashMap<u32, nfs_renderer::TextureId>, Option<nfs_renderer::TextureId>) {
        // every `.env` entry, keyed by its SHPI name as the `.map` sections spell it
        let mut env_by_id = HashMap::new();
        // key 2 (the track's `.env` / `.map`, 0x440A4F): the 16-bit cache of 0x44D7E0 keeps its 8888 entries as 4444
        // (`Y2T1`, `Y2T2`, `YT1`, `YT2` of coastal, read live: type 6 -> 7, thrash.md §6d.9) and a 565 one as 1555
        let env_mips: Vec<Vec<Vec<u8>>> = track.env_textures.iter().map(|t| t.cache_mips()).collect();
        let env_items: Vec<(u32, u32, &[Vec<u8>])> = track.env_textures.iter().zip(&env_mips).map(|(t, m)| (t.width, t.height, m.as_slice())).collect();
        let env_ids = r.upload_textures(&env_items);
        for (t, id) in track.env_textures.iter().zip(env_ids) {
            let mut name = [b' '; 4];
            for (i, c) in t.name.bytes().take(4).enumerate() {
                name[i] = c;
            }
            env_by_id.insert(u32::from_le_bytes(name), id);
        }
        let env_map = track
            .env_textures
            .iter()
            .position(|t| t.name.trim() == "SKY")
            .or(track.env_textures.first().map(|_| 0))
            .and_then(|i| {
                let mut name = [b' '; 4];
                for (k, c) in track.env_textures[i].name.bytes().take(4).enumerate() {
                    name[k] = c;
                }
                env_by_id.get(&u32::from_le_bytes(name)).copied()
            });
        (env_by_id, env_map)
    }
}
