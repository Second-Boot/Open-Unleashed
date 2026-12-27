//! What of the track a view draws: the visible articles, their order, the decals' gates (`TrackWorld`).

use super::*;

impl TrackWorld {
    /// ENHANCEMENT E9 (SHADOWFIX): the sun shadows' casters the view walk left out — scenery within `reach` metres of
    /// `centre` that the walk did not draw this frame (outside the frustum, behind an occluder, past its LOD range) —
    /// as `shadow_only` items at their coarsest LOD, so a tree or a hillside just past the screen edge keeps its shadow
    /// instead of popping it in. Pushed after the frame's real items; the renderer draws them only into the shadow map.
    /// Not the original's (the original has no shadows); drawing only.
    pub fn shadow_casters(&self, draws: &[Option<ArticleDraw>], centre: Vec3, reach: f32, out: &mut Vec<DrawItem>) {
        let near = |c: Vec3, r: f32| (c - centre).length() - r < reach;
        for a in &self.track_lods {
            let Some(Some(c)) = self.cull_articles.get(a.article).map(|c| c.as_ref()) else { continue };
            if draws.get(a.article).copied().flatten().is_some() || !near(c.centre, c.radius) {
                continue;
            }
            let Some(lod) = c.lods.last().map(|l| l.lod) else { continue };
            let Some((_, parts)) = a.lods.iter().find(|(n, _)| *n == lod) else { continue };
            out.extend(parts.iter().filter(|i| i.csm & nfs_renderer::CSM_CAST != 0).map(|i| DrawItem { shadow_only: true, ..*i }));
        }
        let n = self.cull_articles.len();
        for (k, item) in self.items.iter().enumerate() {
            if item.csm & nfs_renderer::CSM_CAST == 0 {
                continue;
            }
            let Some((slot, lod)) = self.item_cull.get(k).copied().flatten() else { continue };
            let Some(ic) = self.instance_culls.get(slot) else { continue };
            if ic.broken.is_some() || draws.get(n + slot).copied().flatten().is_some() || !near(ic.centre, ic.radius) {
                continue;
            }
            if ic.lods.last().is_some_and(|l| l.lod == lod) {
                out.push(DrawItem { shadow_only: true, ..*item });
            }
        }
    }

    /// Draw items with the hidden mission elements filtered out.
    ///
    /// Every one is lit by its vertex colour alone ([`TRACK_LIGHT`]): no track render method
    /// carries an `R3DLightLayer` (0x8104, `RE/notes/lighting.md` §6), the `.map` header reaches
    /// only the car's light block and environment maps (§2), and the class-0 draw copies the `df`
    /// stream into the vertex colour untouched (0x540E1D) — or an `Am` op has written its flat
    /// colour there (§5.4) — for stage 0 to `MODULATE` with the texture (`thrash.md` §5).
    ///
    /// **The order** is the view's lists' (`RE/RENDERING.md` "The view's lists"): 0x450DE0 queues
    /// each `pr` part keyed by `round(d²)` (0x450EDB…0x450FCF) — flag 2 in list `+4`, nearest first
    /// and marked `early`; flag 1 / 4 in `+0xC`, farthest first ([`part_list`]); the instance
    /// drawer's whole item in `+0xC` (0x44FFC0 → 0x466A90). Equal keys keep the queueing order
    /// ([`ArticleDraw::order`], 0x466933 / 0x466AD3, unsigned compare); an item with no `Base` (port
    /// fallback) goes last. The full trace (the walk's
    /// pre-order 0x47F400, the re-registration of moved refs 0x489530):
    /// `RE/notes/game-history.md` §33.2.
    pub fn visible_items(&self, draws: &[Option<ArticleDraw>], eye: Vec3) -> Vec<DrawItem> {
        let TrackLists { mut near, mut far, rest, .. } = self.track_draw_lists(draws, eye);
        near.sort_by_key(|(k, _)| *k);
        far.sort_by_key(|(k, _)| std::cmp::Reverse(*k));
        near.into_iter()
            .map(|(_, i)| DrawItem { early: true, ..i })
            .chain(far.into_iter().map(|(_, i)| i))
            .chain(rest)
            .map(|i| DrawItem { layer_light: Some(TRACK_LIGHT), ..i })
            .collect()
    }

    /// The `+0xC` list's track-side entries, unsorted and un-flattened: the static / mid-ground
    /// drawer's flag-1 / flag-4 parts, the instance drawer's whole items and a breakable's pieces
    /// ([`Self::visible_items`]'s "the view's lists" doc), each still carrying its `round(d²)` /
    /// `round(v)` key. Split out so the race pass ([`App::rebuild_scene`]) can merge these with the
    /// cars' and the skid marks' own `+0xC` entries into **one** farthest-first list before the
    /// flush (`RE/RENDERING.md` "The view's lists"; the original's `0x466660`/`0x467293`) — the
    /// gap `RE/notes/thrash.md` §6d.6 left open: those three kinds shared one distance-sorted list
    /// in the original but drew in separate blocks here until now. `near` (list `+4`, unsorted) and
    /// `rest` (the port's no-`Base` fallback) are returned too, for [`Self::visible_items`]'s own
    /// use and for the mirror's independent walk ([`App::render_mirror`]).
    pub fn track_draw_lists(&self, draws: &[Option<ArticleDraw>], eye: Vec3) -> TrackLists {
        let mut lists = TrackLists::default();
        self.track_draw_lists_into(draws, eye, &mut lists);
        lists
    }

    /// [`Self::track_draw_lists`] into reusable buffers (cleared first): the per-frame callers keep one
    /// [`TrackLists`] so the lists do not allocate again every frame.
    pub fn track_draw_lists_into(&self, draws: &[Option<ArticleDraw>], eye: Vec3, lists: &mut TrackLists) {
        // 0x450EF8…0x450F25: `fistp` of the square distance from the eye to the part's centre
        // (round to nearest even; out of the i32 range the x87 stores the integer indefinite
        // 0x80000000)
        let key = |c: Vec3| {
            let d2 = (c - eye).length_squared().round_ties_even();
            if d2 < 2_147_483_648.0 { d2 as i32 as u32 } else { 0x8000_0000 }
        };
        let TrackLists { near, far, rest, units } = lists;
        near.clear();
        far.clear();
        rest.clear();
        units.clear();
        // the walk's draw of the track geometry: each drawn article at the LOD its drawer picked
        // (0x450DE0 / 0x450010 — the record's `pr` range is the parts of that LOD number); an
        // article the walk has no record of (no `Base`) is drawn at its lowest LOD (port fallback)
        // equal keys draw in the order the node pass queued them: articles by the first visible node
        // they are registered into (tree order), then by their place in the node's ref list
        // ([`ArticleDraw::order`]); the sorts that follow keep queueing order among equal keys
        // (only the articles the loop below can act on are sorted: one the walk did not draw
        // `continue`s there, and a stable sort of the subset keeps the relative order the full
        // stable sort gave it — the sort over every article of the track was most of this call)
        units.extend(self.track_lods.iter().enumerate().filter_map(|(g, a)| {
            let order = draws.get(a.article).copied().flatten().map(|d| d.order);
            let culled = matches!(self.cull_articles.get(a.article).map(|c| c.as_ref()), Some(Some(_)));
            (!culled || order.is_some()).then_some((order, QueueUnit::Lod(g)))
        }));
        // the instance drawer's own items (the `.scn` GEOM instances) and the breakables are refs of the same
        // tree (0x489530's `+5` path, one node each — [`Self::register_instances`] / [`Self::reregister_instances`]),
        // so the node pass queues them at their place among the articles: by the node and the registration
        // number of the ref ([`ArticleDraw::order`]), not after every article (WP-R)
        let n = self.cull_articles.len();
        for (k, (_, e)) in self.items.iter().zip(self.item_element.iter()).enumerate() {
            if e.is_some_and(|e| self.hidden.contains(&e)) || self.broken.iter().any(|b| b.hides(k)) {
                continue;
            }
            match self.item_cull.get(k).copied().flatten() {
                Some((slot, _)) => {
                    if let Some(d) = draws.get(n + slot).copied().flatten() {
                        units.push((Some(d.order), QueueUnit::Item(k)));
                    }
                }
                None => units.push((None, QueueUnit::Item(k))),
            }
        }
        for (bi, b) in self.broken.iter().enumerate() {
            match b.slot {
                Some(k) => {
                    if let Some(d) = draws.get(n + k).copied().flatten() {
                        units.push((Some(d.order), QueueUnit::Broken(bi)));
                    }
                }
                None => units.push((None, QueueUnit::Broken(bi))),
            }
        }
        units.sort_by_key(|(o, _)| *o);
        for &(_, u) in units.iter() {
            match u {
                QueueUnit::Lod(g) => {
                    let a = &self.track_lods[g];
                    match self.cull_articles.get(a.article).map(|c| c.as_ref()) {
                        Some(Some(c)) => {
                            let Some(d) = draws.get(a.article).copied().flatten() else { continue };
                            let Some(lod) = c.lods.get(d.lod).map(|l| l.lod) else { continue };
                            let Some(k) = a.lods.iter().position(|(n, _)| *n == lod) else { continue };
                            let parts = a.parts.get(k).map(|p| p.as_slice()).unwrap_or(&[]);
                            for (i, item) in a.lods[k].1.iter().enumerate() {
                                let (flags, key_hi, centre) = parts.get(i).copied().unwrap_or(DEFAULT_PART);
                                // `FakeSortMode::PerItem`'s fold (0x449AB2, `[0x61975C] < 0x2710`
                                // unsigned): the drawer writes the queued entry's own `+0xC` — this same
                                // view-list key — to the global just before each draw (0x450CE2, `edx =
                                // [item+0xC]`) — see `DrawItem::fakesort_near`'s doc
                                match c.drawer {
                                    ArticleDrawer::Static | ArticleDrawer::MidGround { .. } => match part_list(flags) {
                                        Some(ViewList::Near) => {
                                            // list `+4` only: the part's word `+6` is the key's high half,
                                            // `([pr+4] & 0xFFFF0000) + round(d²)` (0x450F37…0x450F44, 32-bit
                                            // wrap) — 0x8000 on most parts, so a near entry's key is never
                                            // under 0x2710 for the fold; 0x8001 / 0x8002 (layered foliage)
                                            // draw after every 0x8000 part. Read live 2026-10-03 (gdb at
                                            // 0x450F4C / 0x46668D, autobahn: the flush walks the keys
                                            // ascending, the 0x8001 / 0x8002 parts after the rest; `thrash.md` §6e)
                                            let k = ((key_hi as u32) << 16).wrapping_add(key(centre));
                                            near.push((k, DrawItem { fakesort_near: k < FAKESORT_NEAR_KEY, ..*item }));
                                        }
                                        Some(ViewList::Far) => {
                                            let k = key(centre);
                                            far.push((k, DrawItem { fakesort_near: k < FAKESORT_NEAR_KEY, ..*item }));
                                        }
                                        None => {}
                                    },
                                    ArticleDrawer::Instance | ArticleDrawer::Anim => {
                                        let k = d.value as u32;
                                        far.push((k, DrawItem { fakesort_near: k < FAKESORT_NEAR_KEY, ..*item }));
                                    }
                                }
                            }
                        }
                        _ => rest.extend(a.lods.first().map(|(_, v)| v.as_slice()).unwrap_or(&[]).iter().copied()),
                    }
                }
                QueueUnit::Item(k) => {
                    let item = &self.items[k];
                    match self.item_cull.get(k).copied().flatten() {
                        Some((slot, lod)) => {
                            let Some(d) = draws.get(n + slot).copied().flatten() else { continue };
                            if self.instance_culls.get(slot).and_then(|ic| ic.lods.get(d.lod)).is_some_and(|l| l.lod == lod) {
                                // 0x450010 writes `[0x61975C]` from the entry's own `+0xC` before it draws
                                // (0x4500BE) — the same key the entry was queued with
                                let k = d.value as u32;
                                far.push((k, DrawItem { fakesort_near: k < FAKESORT_NEAR_KEY, ..*item }));
                            }
                        }
                        None => rest.push(*item),
                    }
                }
                QueueUnit::Broken(bi) => {
                    let b = &self.broken[bi];
                    // a breakable's pieces are the entries 0x450010 draws when the walk answers the item
                    match b.slot {
                        Some(k) => {
                            if let Some(d) = draws.get(n + k).copied().flatten() {
                                let k = d.value as u32;
                                far.extend(b.pieces.iter().map(|i| (k, DrawItem { fakesort_near: k < FAKESORT_NEAR_KEY, ..*i })));
                            }
                        }
                        None => rest.extend(b.pieces.iter().copied()),
                    }
                }
            }
        }
        self.gate_decals(lists);
    }

    /// The headlight frame of this frame while the `HEAD` decal is on, `None` while it is off (lamp 0 out, no
    /// car): the app sets it from the projector before the track lists are built.
    pub fn set_decal_frame(&mut self, frame: Option<glam::Mat4>) {
        self.decal_frame = frame;
    }

    /// The projector's `nght` bytes (`nfs_assets::track::night_map`), the same the renderer gets.
    pub fn set_head_map(&mut self, map: &[u8]) {
        self.head_map = map.to_vec();
    }

    /// 0x453CA0's gate `[0x61C16C]`, per piece: `LayerVertexLight` (slot 0, 0x453110, and `_Ambient`) clears it on
    /// entry (0x45315E / 0x453617) and sets it when one vertex of the piece gets a positive weight from 0x452910
    /// (0x453294 / 0x453406); `LayerUVLight` then lays the decal over the **whole** piece, or not at all (0x453CCB).
    /// A decal item of the lists gets `uv_piece` when one of its vertices is lit, loses `uv_lit` when none is;
    /// an item whose vertices were not kept keeps the per-vertex stand-in. The piece's box goes through the
    /// frame first: a box the projector cannot reach (rows 1…126, columns −62…62, `|y|` under 8) is skipped
    /// without a vertex being looked at, so only the few pieces in front of the car are walked.
    pub(super) fn gate_decals(&self, lists: &mut TrackLists) {
        let Some(frame) = self.decal_frame else { return };
        if self.head_map.len() < 128 * 128 {
            return;
        }
        let gate = |it: &mut DrawItem| {
            if !it.uv_lit {
                return;
            }
            let Some(piece) = self.decal_pieces.get(&it.mesh) else { return };
            let m = frame * it.transform;
            let lit = piece.reachable(&m) && piece.positions.iter().any(|&p| head_weight_lit(m.transform_point3(p), &self.head_map));
            it.uv_piece = lit;
            it.uv_lit = lit;
        };
        lists.near.iter_mut().for_each(|(_, it)| gate(it));
        lists.far.iter_mut().for_each(|(_, it)| gate(it));
        lists.rest.iter_mut().for_each(gate);
    }
}
