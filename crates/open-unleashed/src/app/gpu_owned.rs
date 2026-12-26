//! ISS36-VRAM-LEAK (port-side resource management, not a game rule): the race's GPU resources given back with the race.
//!
//! The original frees what a race loaded when the race is left: the sim shutdown 0x4B68F0 undoes the track load (0x4690F0: the
//! weather 0x458BB0, the sky 0x45DD10), deletes the race's init (0x414F80) and tears the HUD down (0x425330); a restart or the
//! automatic replay is a pass of the session loop that loads the race again. The port's renderer hands out table ids and kept
//! every upload for the whole run (GitHub #36: a card out of video memory after nine quick races).
//!
//! So from [`App::start_race`] on, the renderer records everything made into the race's capture (`nfs_renderer::GpuSet`): the
//! track, the sky, every car model and instance, the HUD, the pools and sprites of `race_stage_pools`, and what a race frame makes
//! lazily (a skid strip's mesh, live twins). [`App::race_gpu_release`] gives the set back where the race is let go - the sim
//! shutdown, and the start of the next pass - and forgets every id the race handed out. What a race frame makes for a longer-lived
//! owner (the loading screen, the race panel's font, the pad atlas, the shared shadow pool, a network picture, a front-end car's live
//! twins, a front-end screen's font) is made under a barrier ([`nfs_renderer::Renderer::capture_barrier`]) and stays.

use crate::*;

impl App {
    /// The race's capture opens: whatever is made from here until [`Self::race_gpu_release`] is the race's. A capture still open
    /// (a restart, the automatic replay: the session loop's next pass) is given back first. ISS36-VRAM-REUSE: `next_pass` - this load
    /// is the same race's next pass (the automatic replay, a restart): the track's and the sky's upload memos are kept for it (the
    /// load takes what is identical back, `race_upload_memo`); a new race gives them back with the rest. The front end's cached car
    /// previews (`fe_car_cache.rs`) are given back here too: the race wants the video memory.
    pub(crate) fn race_gpu_begin(&mut self, r: &mut Renderer, next_pass: bool) {
        // TEST GLUE `NFS_RACE_REUSE=0`: every pass uploads afresh, as before (the reference of the replay-still check)
        let reuse = next_pass && nfs_game::config::cfg().nfs_race_reuse.as_str().map(str::trim) != Some("0");
        let memos = if reuse { (self.draws.track_memo.take(), self.draws.sky_memo.take()) } else { (None, None) };
        self.race_gpu_release(r);
        (self.draws.track_memo, self.draws.sky_memo) = memos;
        let live_dirty = self.enh_live_dirty;
        self.fe.car_cache.clear(r, live_dirty);
        self.draws.race_gpu = Some(r.capture_depth());
        r.capture_begin();
    }

    /// ISS36-VRAM-REUSE: open the upload memo of the race's track (`track`) or sky for this load: the memo of the race's last pass
    /// when it loaded the same track the same way (`slot` holds it from [`Self::race_gpu_begin`]), else a fresh one (an old one is given
    /// back). [`Self::race_upload_memo_end`] closes it.
    pub(crate) fn race_upload_memo_begin(r: &mut Renderer, slot: &mut Option<(String, bool, nfs_renderer::UploadMemo)>, track: &str, backwards: bool) {
        let prev = match slot.take() {
            Some((t, b, m)) if t == track && b == backwards => Some(m),
            Some((_, _, m)) => {
                r.release_set(m.into_set());
                None
            }
            None => None,
        };
        r.memo_begin(prev);
    }

    /// ISS36-VRAM-REUSE: close the memo [`Self::race_upload_memo_begin`] opened and keep it for the race's next pass (`what` names it
    /// in the log: how many of its uploads were taken from the last pass).
    pub(crate) fn race_upload_memo_end(r: &mut Renderer, slot: &mut Option<(String, bool, nfs_renderer::UploadMemo)>, track: &str, backwards: bool, what: &str) {
        let memo = r.memo_end();
        let (reused, fresh) = memo.reuse_counts();
        if reused > 0 {
            tracing::info!(target: "res_probe", what, reused, fresh, "race pass: uploads taken from the last pass (ISS36-VRAM-REUSE)");
        }
        *slot = Some((track.to_string(), backwards, memo));
    }

    /// The race's resources given back: the track, the sky, the cars, the HUD, the race's pools and sprites. Every App field that
    /// holds one of their ids is cleared (the world, the car and the sky by the caller's sim shutdown, or replaced by the next pass);
    /// the slots are then free for the next uploads.
    pub(crate) fn race_gpu_release(&mut self, r: &mut Renderer) {
        let Some(depth) = self.draws.race_gpu.take() else { return };
        while r.capture_depth() > depth + 1 {
            tracing::warn!(depth = r.capture_depth(), race = depth, "a capture left open inside the race's: closed");
            let stray = r.capture_end();
            r.release_set(stray);
        }
        let set = r.capture_end();
        let (textures, meshes, materials) = set.counts();
        // the models' own sets (what they made is in the race's set too; this covers a model's live twins made under a barrier)
        for m in self.car_model.iter_mut().chain(self.road.opponent_models.iter_mut()).chain(self.road.traffic_models.iter_mut()).chain(self.road.police_models.iter_mut()) {
            m.release_gpu(r);
        }
        r.release_set(set);
        self.road.opponent_models.clear();
        self.road.traffic_models.clear();
        self.road.police_models.clear();
        // the HUD is the race's (0x425330 deletes it with the race; the next race loads its own)
        self.hud = None;
        let d = &mut self.draws;
        d.skid_pool.clear();
        d.particle_draw = None;
        d.shadow_draw = None;
        d.glare_draw = None;
        d.glare_star = [None, None];
        d.lamp_pools = Default::default();
        d.flare_sprites.clear();
        d.sun_sprites.clear();
        d.lens_sprites.clear();
        d.track_particle_sprites.clear();
        d.weather_draws = [None, None];
        d.splat_draw = None;
        d.streak_draw = None;
        d.article_draws.clear();
        // ISS36-VRAM-REUSE: the track's and the sky's memos go with the race (kept only by `race_gpu_begin` for its next pass)
        for m in [self.draws.track_memo.take(), self.draws.sky_memo.take()].into_iter().flatten() {
            r.release_set(m.2.into_set());
        }
        if !self.enh_live_dirty {
            r.recycle_released();
        }
        tracing::info!(textures, meshes, materials, "race: GPU resources given back");
        crate::app::glue::res_probe::probe(r, "race released");
    }

    /// The front end's models `models` let go (a room, the 3-D car widgets' cars, the dealership's previous car): their GPU
    /// resources given back and the slots free again. Not while a live pass of the twins is under way (`live_dirty`): a model it
    /// has not reached yet may still release an id it shares, so the slots wait for the pass's own recycle (`enh_live_step`).
    pub(crate) fn fe_models_release(r: &mut Renderer, live_dirty: bool, models: impl IntoIterator<Item = nfs_game::world::CarModel>) {
        let mut any = false;
        for mut m in models {
            m.release_gpu(r);
            any = true;
        }
        if any && !live_dirty {
            r.recycle_released();
        }
    }
}
