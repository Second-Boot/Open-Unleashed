//! The track's moving articles and textures, frame by frame (`TrackWorld`).

use super::*;

impl TrackWorld {
    /// Advance every looping prop animation to `seconds` since the race started
    /// (`AnimPlayer::sample` 0x470E90: the frame pair and the blend between them, then the frame's
    /// own rotation, offset and scale inside the placement the article was instanced with).
    /// `refresh` is the walk prep's every-eighth-call answer (0x488CC0's `[0x628C4C] & 7 == 0`,
    /// the caller's process-wide counter): the moving refs are re-registered
    /// ([`Self::reregister_articles`]).
    ///
    /// PORT-DEVIATION D8 (PORT-DEVIATIONS.md) [the original draws the last tick, 0x483590 / 0x470E90]: the original passes the race tick's own time; the
    /// port's caller passes a fractional tick between the previous tick and this one for a
    /// display faster than 64 Hz (at `alpha` 1 the same value, [`Self::animate`]'s `seconds` =
    /// tick / 64). Drawing only: nothing here is read by the simulation.
    pub fn animate(&mut self, seconds: f32, refresh: bool) {
        for a in &self.animated {
            let local = anim_matrix(&a.track, seconds, a.seconds_per_frame, a.looping);
            if let Some(item) = self.items.get_mut(a.item) {
                item.transform = a.base * local;
                item.motion_id = nfs_renderer::motion_item(a.item); // ENHANCEMENT E37 (ENH-MOTIONID)
            }
        }
        self.animate_articles(seconds);
        if refresh {
            self.reregister_articles();
        }
    }

    /// The `WAnimBundle` articles (`COVERAGE-2026-09-26.md` §14.79): each one's player
    /// sampled at `seconds` since the race start (slot 5 0x4777B0 → the player's slot 1 0x4715A0
    /// → 0x470E90; the default rate and loop [`WANIM_BUNDLE_DEFAULT_SECONDS_PER_FRAME`]), the
    /// matrix put on every draw item of the article, its sphere `Base`'s through that matrix
    /// (0x477DB0 with `this[1]` set) — the sphere the walk answers this frame.
    pub(super) fn animate_articles(&mut self, seconds: f32) {
        if self.anim_articles.is_empty() {
            return;
        }
        for k in 0..self.anim_articles.len() {
            let a = &self.anim_articles[k];
            let m = anim_matrix(&a.track, seconds, WANIM_BUNDLE_DEFAULT_SECONDS_PER_FRAME, WANIM_BUNDLE_DEFAULT_LOOPING);
            let (centre, radius) = (m.transform_point3(a.centre), m.transform_vector3(Vec3::splat(a.radius)).max_element());
            let (article, gpu) = (a.article, a.gpu);
            if let (Some(gi), Some(g)) = (gpu, gpu.and_then(|g| self.track_lods.get_mut(g))) {
                for (l, (_, items)) in g.lods.iter_mut().enumerate() {
                    for (i, it) in items.iter_mut().enumerate() {
                        it.transform = m;
                        it.motion_id = nfs_renderer::motion_article(gi, l, i); // ENHANCEMENT E37 (ENH-MOTIONID)
                    }
                }
            }
            if let Some(Some(c)) = self.cull_articles.get_mut(article) {
                c.centre = centre;
                c.radius = radius;
            }
            self.anim_articles[k].matrix = m;
        }
    }

    /// 0x488CC0's every-eighth-call re-registration (0x489370 → 0x489530's `+5` path) of every
    /// `WAnimBundle` article: nothing to do while the sphere's centre is exactly the stored one
    /// (0x4895B4…0x4895E5); else the node 0x47BC20 answers, and only a *different* node moves the
    /// ref — to the end of its list (0x489850 / 0x47C6F0), so after every ref registered so far.
    /// 0x488CC0 is the head of **every** walk 0x47FB40 (0x47FB49) — the main view's and the
    /// mirror's — and counts them in one process-wide `[0x628C4C]` (never reset:), so the
    /// caller (`App`) keeps the counter and calls this on the eighth, whichever pass it is.
    pub fn reregister_articles(&mut self) {
        self.reregister_instances();
        for k in 0..self.anim_articles.len() + self.people.len() {
            let a = self.anim_articles.len();
            let article = if k < a { self.anim_articles[k].article } else { self.people[k - a].article };
            let Some(Some(c)) = self.cull_articles.get(article) else { continue };
            let (centre, radius) = (c.centre, c.radius);
            let registered = if k < a { &mut self.anim_articles[k].registered } else { &mut self.people[k - a].registered };
            if centre != *registered {
                *registered = centre;
                let node = self.fitted.node_for_sphere(centre.x, centre.y, centre.z, radius);
                if self.article_nodes.get(article).and_then(|n| n.first()).map(|n| n.id) != Some(node.id) {
                    let (cx, cz, r) = self.fitted.circle(node);
                    self.article_nodes[article] = vec![RegisteredNode { id: node.id, cx, cz, r }];
                    self.article_seq[article] = self.next_seq;
                    self.next_seq += 1;
                }
            }
        }
    }

    /// `RCustomLayers::LayerUVAnimate` (0x448CC0, `RE/drafts/round1/render-core.md` §4.4):
    /// `ticks128` is `TIMER_getTicks()`, the OS multimedia timer's 128 Hz counter — the port's own
    /// 64 Hz race tick doubled, the same reading the police beacon's rotation already uses
    /// (`App::rebuild_scene`, "The 128 Hz TIMER is two of this port's 64 Hz game ticks"). Mode 0
    /// (water) scrolls V by `t − ⌊t⌋`, `t = ticks · rate · 1e-4`; mode 2 (flags/banners) wobbles U
    /// by `sin(th · τ) · 0.06`, `th = ticks · rate · 2e-4` turns. Neither mode's bit 0x200 interlock
    /// (`+0x117E4`, "someone already owns the UVs") applies here — nothing else in the port writes
    /// a track item's UVs. PORT-DEVIATION D33: the original phase-offsets mode 2 by the layer's own UV
    /// source pointer's low 12 bits (0x448E12) so identical articles do not wobble in step; the
    /// port has no such pointer and uses phase 0 for every one — every flag on one material wobbles
    /// in lockstep.
    pub fn animate_uv(&mut self, ticks128: u32) {
        if self.uv_animate.is_empty() {
            return;
        }
        // the offsets are a function of the reading alone and nothing else writes them: the same
        // reading again (several frames within one game tick) rewrites what is already there
        if self.uv_plan.applied == Some(ticks128) {
            return;
        }
        // the items the animation touches, found once (the lists are not changed after the build):
        // the walk over every item of every LOD of the track and a map lookup each was the cost
        let shape = (self.items.len(), self.track_lods.len());
        if self.uv_plan.shape != Some(shape) {
            let mut targets = Vec::new();
            for (k, it) in self.items.iter().enumerate() {
                if let Some(a) = self.uv_animate.get(&it.material) {
                    targets.push((UvTarget::Item(k), a.mode, a.rate));
                }
            }
            for (g, a) in self.track_lods.iter().enumerate() {
                for (l, (_, v)) in a.lods.iter().enumerate() {
                    for (k, it) in v.iter().enumerate() {
                        if let Some(a) = self.uv_animate.get(&it.material) {
                            targets.push((UvTarget::Lod(g, l, k), a.mode, a.rate));
                        }
                    }
                }
            }
            self.uv_plan = UvPlan { shape: Some(shape), targets, applied: None };
        }
        let ticks = ticks128 as f32;
        for &(target, mode, rate) in &self.uv_plan.targets {
            let it = match target {
                UvTarget::Item(k) => &mut self.items[k],
                UvTarget::Lod(g, l, k) => &mut self.track_lods[g].lods[l].1[k],
            };
            it.uv_offset = match mode {
                0 => {
                    let t = ticks * rate as f32 * 1e-4;
                    [0.0, t - t.floor()]
                }
                2 => {
                    let th = ticks * rate as f32 * 2e-4;
                    // det-allow: UV scroll, drawing only (PORT-DEVIATIONS D1: drawing sites keep std)
                    [(th * std::f32::consts::TAU).sin() * 0.06, 0.0]
                }
                // not read (render-core.md §4.4): no shipped material uses another mode
                _ => [0.0, 0.0],
            };
        }
        self.uv_plan.applied = Some(ticks128);
    }
}
