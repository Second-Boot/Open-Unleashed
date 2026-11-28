//! ENHANCEMENT E8: the dynamic environment map of the player's car.
//!
//! The race's main scene is drawn without the player's car from the car's position into the six faces of an
//! environment map, one face a frame in turn (all six at the start), and the paint and glass of every car in the main view take
//! it through a Schlick-Fresnel clear coat (`shader.wgsl` `shade`, `Scene::refl`) on top of the original's
//! sphere-map highlight, which stays. Nothing here feeds the simulation: it reads the world and draws.
//!
//! What a face holds: the sky (ring, layers, sun) and the track's geometry as the main walk lists it
//! (`World::article_draws_into` / `track_draw_lists_into`, the same lists the rear-view mirror builds for its
//! own eye), under the main view's light, fog and clear colour — no cars, skid marks, particles or weather
//! (an opponent is not in the player's reflection; the clear coat of an opponent's own paint reads the same
//! map: the surroundings, not the other cars).
//!
//! ENHANCEMENT E49 (reflections of nearby objects): a face also takes the main view's street / tunnel lamps (E23, without E47's
//! shadow maps) and headlight spots (E15, without their shadow map) on its surfaces, and the track's lamp flares (the walk's
//! `flare_items`, as the main view draws them) so the lamps glint; the track is drawn only to [`NEAR_DRAW`] (the faces' frustum
//! cull already per face). The cube has twelve layers: after a face is drawn and kept for every car's coat, the near cars
//! (within [`NEAR_CARS`], the mirror pass's own draw of them: the player's car is not queued, lamps and blob shadows are) are
//! drawn over the same face for the player's own coat (`DrawItem::near_env`), so the opponents keep a reflection without cars
//! and none reflects itself. The renderer reads the cube from the shading point through the covered box (`gpu::near_proxy`),
//! and (REFL-DEPTH, a float cube) the player's coat finds the reflected point in each face's own distances, so a face drawn a few
//! frames ago is read where the car's motion since then moved its picture (`gpu/refl.rs` `refl_dist`, `shader.wgsl` `near_hit`).

use crate::*;

/// ENHANCEMENT E49: how far the environment faces draw the track (m; E8's faces reach `max(draw distance x 0.5, 100)`). The
/// far scenery in a reflection is a few texels of a 256 px face behind the sky and the fog; the horizon mountains are the sky's.
/// APPROXIMATION: by eye (NFSU2's faces stop at 64 m).
const NEAR_DRAW: f32 = 100.0;
/// ENHANCEMENT E49: the cars within this distance of the cube's eye are drawn into the player's faces (m). APPROXIMATION: by eye.
const NEAR_CARS: f32 = 50.0;

/// ENHANCEMENT ENH-COAT: the cube's face size at every level of E8 (px; the lacquer's roughness picks a mip of it).
const FACE_SIZE: u32 = 256;
/// ENHANCEMENT E8: the faces drawn a frame once the cube is complete: one (RENDER-AUDIT §8 item 2, owner-approved 2026-11-15:
/// even frame pacing and half the faces' cost; the cube is renewed in 6 frames, the reflections lag up to 6 frames instead of
/// 3 with the two a frame before).
const FACES_PER_FRAME: u32 = 1;

/// The levels of E8 (the clear coat's: 1 new, 2 normal, 3 worn; `ENHANCEMENTS.md`): the faces' size and how many are drawn per
/// frame ([`FACE_SIZE`], [`FACES_PER_FRAME`] at every level).
pub(super) fn level_params(level: u8) -> Option<(u32, u32)> {
    match level {
        0 => None,
        // (TEST GLUE E8-FACE `NFS_E8_CUT=size<px>`: another face size)
        _ => Some((e8_cut().size.unwrap_or(FACE_SIZE), refl_faces_override().unwrap_or(FACES_PER_FRAME))),
    }
}

/// **TEST GLUE** (REFL-RATE, not in the original) `NFS_REFL_FACES=<1..6>`: the faces drawn a frame once the cube is complete, in
/// place of [`FACES_PER_FRAME`] (for measuring the cube's cadence against its cost). Unset = [`FACES_PER_FRAME`].
fn refl_faces_override() -> Option<u32> {
    static N: std::sync::OnceLock<Option<u32>> = std::sync::OnceLock::new();
    *N.get_or_init(|| nfs_game::config::cfg().nfs_refl_faces.as_str().and_then(|v| v.trim().parse::<u32>().ok()).map(|n| n.clamp(1, 6)))
}

/// **TEST GLUE** (REFL-EVERY, not in the original) `NFS_REFL_EVERY=<n>`: once the cube is complete, its faces are drawn only on
/// every `n`-th frame (the others draw none; E49's depth lookup moves the faces' pictures between). Unset or 1 = every frame.
fn refl_every() -> u32 {
    static N: std::sync::OnceLock<u32> = std::sync::OnceLock::new();
    *N.get_or_init(|| nfs_game::config::cfg().nfs_refl_every.as_str().and_then(|v| v.trim().parse::<u32>().ok()).map_or(1, |n| n.clamp(1, 60)))
}

/// **TEST GLUE** (REFL-RATE, not in the original) `NFS_REFL_ORDER=motion`: the next face is the one the car's motion since it was
/// drawn has put most out of date ([`motion_score`]) instead of the round robin. Unset = the round robin.
fn refl_order_motion() -> bool {
    static ON: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    *ON.get_or_init(|| nfs_game::config::cfg().nfs_refl_order.as_str().is_some_and(|v| v.trim() == "motion"))
}

/// **TEST GLUE** (REFL-RATE): how out of date face `face` drawn from `drawn` is at `eye`, `age` frames later: the eye's displacement
/// across the face's view (the content slides) in full, along it (the content zooms) at half, the downward face's at half (the road
/// under the car is reflected only by the lower panels, which the coat's `down` term dims), and 5 cm a frame of age so a standing car
/// still renews every face (the sky, the lamps). APPROXIMATION: the weights are by reasoning, not measured.
fn motion_score(face: usize, drawn: Vec3, eye: Vec3, age: u32) -> f32 {
    let dir = Vec3::from(nfs_renderer::REFL_FACES[face].0);
    let d = eye - drawn;
    let along = d.dot(dir);
    let across = (d - dir * along).length();
    let w = if face == 5 { 0.5 } else { 1.0 };
    (across + 0.5 * along.abs()) * w + 0.05 * age as f32
}

/// **TEST GLUE** (REFL-VIEW, not in the original) `NFS_REFL_ORDER=view`: the next face is the one the player's visible coat reflects
/// most into, weighted by how out of date it is ([`view_weights`] x [`motion_score`]), and a face [`VIEW_MAX_AGE`] frames old is
/// drawn first whatever its weight (every face still renews: the other cars' coats and E16's probe read them all). Unset = the
/// round robin. `view:<n>` sets the floor to `n` frames (6..60).
fn refl_order_view() -> Option<u32> {
    static ON: std::sync::OnceLock<Option<u32>> = std::sync::OnceLock::new();
    *ON.get_or_init(|| {
        let v = nfs_game::config::cfg().nfs_refl_order.as_str()?.trim().to_string();
        let rest = v.strip_prefix("view")?;
        if rest.is_empty() { Some(VIEW_MAX_AGE) } else { rest.strip_prefix(':')?.parse::<u32>().ok().map(|n| n.clamp(6, 60)) }
    })
}

/// TEST GLUE (REFL-VIEW `NFS_REFL_ORDER=view`): the most frames a face waits by default (it is drawn the frame it reaches this age).
const VIEW_MAX_AGE: u32 = 11;
/// TEST GLUE (REFL-VIEW): the weight share a face the coat does not reflect into still has (so a face the car's motion has put far
/// out of date is not left to the floor alone). APPROXIMATION: by reasoning.
const VIEW_MIN_SHARE: f32 = 0.02;
/// TEST GLUE (REFL-VIEW): the clear coat's reflectance at normal incidence for the estimate's Schlick weight (a lacquer's 4 %).
const VIEW_F0: f32 = 0.04;
/// TEST GLUE (REFL-VIEW): the sample points of the estimate's body (a Fibonacci sphere).
const VIEW_SAMPLES: usize = 96;

/// TEST GLUE (REFL-VIEW `NFS_REFL_ORDER=view`): per face (`REFL_FACES` order), the share of the player's visible clear coat that
/// reflects into it, seen from `cam`. The body is the car's box `half` (body frame: x right, y up, z forward, turned by `rot` about
/// `pos`) taken as an ellipsoid, its lower third left out (the sills and the floor); each of [`VIEW_SAMPLES`] points facing the
/// camera reflects the view ray about its normal into the face of the ray's major axis, weighted by its projected area over the
/// distance² (its pixels) and the coat's Schlick Fresnel (what it shows of the cube). APPROXIMATION: an ellipsoid for the body,
/// no screen cull, no occlusion; by reasoning, measured only through the stepping it gives (`ENHANCEMENTS.md` E8 REFL-VIEW).
fn view_weights(cam: Vec3, pos: Vec3, rot: Quat, half: Vec3) -> [f32; 6] {
    let mut w = [0.0f32; 6];
    let h = half.max(Vec3::splat(0.1));
    let golden = std::f32::consts::PI * (3.0 - 5f32.sqrt());
    for i in 0..VIEW_SAMPLES {
        let y = 1.0 - 2.0 * (i as f32 + 0.5) / VIEW_SAMPLES as f32;
        if y < -0.33 {
            continue;
        }
        let r = (1.0 - y * y).max(0.0).sqrt();
        let u = Vec3::new(r * (golden * i as f32).cos(), y, r * (golden * i as f32).sin());
        // the ellipsoid's point and normal (gradient), and its area element per solid angle: abc |u / h|
        let g = u / h;
        let area = h.x * h.y * h.z * g.length();
        let n = rot * g.normalize();
        let p = pos + rot * (u * h);
        let to = p - cam;
        let d2 = to.length_squared().max(0.01);
        let v = to / d2.sqrt();
        let c = -v.dot(n);
        if c <= 0.0 {
            continue;
        }
        let fresnel = VIEW_F0 + (1.0 - VIEW_F0) * (1.0 - c).powi(5);
        let refl = v + n * (2.0 * c);
        let a = refl.abs();
        let face = if a.x >= a.y && a.x >= a.z { if refl.x >= 0.0 { 0 } else { 1 } } else if a.z >= a.y { if refl.z >= 0.0 { 2 } else { 3 } } else if refl.y >= 0.0 { 4 } else { 5 };
        w[face] += area * c / d2 * fresnel;
    }
    let sum: f32 = w.iter().sum();
    if sum > 0.0 {
        for x in &mut w {
            *x /= sum;
        }
    }
    w
}

/// **TEST GLUE** (REFL-VIEW, not in the original) `NFS_REFL_VIEW=0`: the player's layers of the faces are drawn every frame, as
/// before REFL-VIEW, also while the player's coat is not on screen (for A/B). Unset = they are left out then.
fn refl_view_skip() -> bool {
    static ON: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    *ON.get_or_init(|| !nfs_game::config::cfg().nfs_refl_view.as_str().is_some_and(|v| v.trim() == "0"))
}

/// **TEST GLUE** (E8-FACE, not in the original) `NFS_E8_CUT=<comma-separated parts>`: the environment faces' parts cut (attribution:
/// the picture is wrong with them, only the time counts) or cheapened (variants: a picture change). Unset = the plain faces exactly.
/// App side (the renderer reads its own parts of the same variable, `nfs_renderer` `dbg::E8Cut`): `freeze` no face once the cube is
/// complete (the faces, their prefilter, E16's projection and E49's distances all stop); `nolamps` the faces without E23's lamps and
/// E15's spots; `noflares` without the lamp flares; `nocars` no near cars over the player's faces; `notrack` the sky alone (no track
/// geometry); `nolookup` the main view does not take the cube (`Scene::refl` 0: no coat, no E16 ambient); `reach<m>` the faces draw
/// the track to `m` metres in place of [`NEAR_DRAW`]; `size<px>` the faces `px` square in place of [`FACE_SIZE`]; `cars<m>` the near
/// cars within `m` metres in place of [`NEAR_CARS`]; `carlod<k>` the near cars' models picked for a face `k` times smaller (coarser);
/// E8-FUSE: `ydown<k>` the downward face (-Y) of a complete cube at its round-robin turns: `ydown0` never drawn again, `ydown2` drawn
/// at every other turn (a turn it skips draws no face that frame; the other faces keep their cadence).
#[derive(Debug, Clone, Copy, Default, PartialEq)]
struct E8Cut {
    freeze: bool,
    nolamps: bool,
    noflares: bool,
    nocars: bool,
    notrack: bool,
    nolookup: bool,
    reach: Option<f32>,
    size: Option<u32>,
    cars: Option<f32>,
    carlod: Option<f32>,
    ydown: Option<u32>,
}

/// TEST GLUE (E8-FACE): `NFS_E8_CUT` read once ([`E8Cut`]).
fn e8_cut() -> &'static E8Cut {
    static C: std::sync::OnceLock<E8Cut> = std::sync::OnceLock::new();
    C.get_or_init(|| {
        let mut c = E8Cut::default();
        for p in nfs_game::config::cfg().nfs_e8_cut.as_str().unwrap_or("").split(',').map(str::trim) {
            match p {
                "freeze" => c.freeze = true,
                "nolamps" => c.nolamps = true,
                "noflares" => c.noflares = true,
                "nocars" => c.nocars = true,
                "notrack" => c.notrack = true,
                "nolookup" => c.nolookup = true,
                _ => {
                    if let Some(v) = p.strip_prefix("reach").and_then(|v| v.parse::<f32>().ok()) {
                        c.reach = Some(v.max(1.0));
                    } else if let Some(v) = p.strip_prefix("size").and_then(|v| v.parse::<u32>().ok()) {
                        c.size = Some(v.clamp(16, 1024));
                    } else if let Some(v) = p.strip_prefix("carlod").and_then(|v| v.parse::<f32>().ok()) {
                        c.carlod = Some(v.max(1.0));
                    } else if let Some(v) = p.strip_prefix("ydown").and_then(|v| v.parse::<u32>().ok()) {
                        c.ydown = Some(v);
                    } else if let Some(v) = p.strip_prefix("cars").and_then(|v| v.parse::<f32>().ok()) {
                        c.cars = Some(v.max(1.0));
                    }
                }
            }
        }
        c
    })
}

impl App {
    /// Draws this frame's faces of the environment map and says whether the main scene takes it
    /// (`Scene::refl`). Called after the mirror pass, before the main view is rendered.
    pub(crate) fn render_reflections(&mut self) {
        // TEST GLUE (CPU-FRAME) `NFS_CPU_FRAME=2`: the timers of `NFS_CPU_FRAME=1`, and every bench frame (`--perf-bench`, which draws a
        // frozen scene) also builds the scene again, as a window frame does (`draw_frame`), so its CPU time is measured per frame
        static REBUILD: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
        if *REBUILD.get_or_init(|| std::env::var("NFS_CPU_FRAME").is_ok_and(|v| v.trim() == "2")) && nfs_renderer::cpu_on() {
            self.rebuild_scene();
        }
        // TEST GLUE (CPU-FRAME, `NFS_CPU_FRAME=1`): the environment faces' CPU time (the walk and the renderer's)
        let _cpu = nfs_renderer::cpu_span("app: env faces (E8)");
        self.scene.refl = 0.0;
        // ENHANCEMENT ENH-FE3D: the front end's scene takes the weight its own map was made for (`fe_enh.rs`)
        if self.vehicle.is_none() {
            self.scene.refl = self.fe.enh_refl;
            return;
        }
        let Some((size, per_frame)) = level_params(self.enh.level(nfs_renderer::E8)) else {
            self.refl.refl_done = 0;
            return;
        };
        let (Some(pose), true, true) = (self.dyn_pose, self.vehicle.is_some(), self.world.is_some()) else { return };
        if self.renderer.is_none() {
            return;
        }
        let eye = pose.local_pos + Vec3::Y * 0.3;
        // ENHANCEMENT E49: the near objects (the renderer makes the cube again with its twelve layers when this changes)
        let near = self.enh.is_on(nfs_renderer::E49);
        // a new size, or a car that jumped (a new race, a reset): every face again
        if size != self.refl.refl_size || eye.distance(self.refl.refl_eye) > 300.0 || near != self.refl.refl_near {
            self.refl.refl_done = 0;
            self.refl.refl_size = size;
            self.refl.refl_near = near;
        }
        self.refl.refl_eye = eye;
        // ENHANCEMENT E49 (REFL-VIEW): the player's layers (the near cars over each face, the faces' distances) are read only by the
        // player's own coat. A frame whose main pass drew none of it (the bumper view, the driver view's cabin when no part of it
        // reads the cube, the car out of view while the camera follows another) draws only the faces every car reads, in the same
        // round robin; the frame that shows the coat again first draws all six faces with their player layers (a camera cut), so
        // no stale player layer is ever read
        let own = !near || !refl_view_skip() || self.refl.own_seen;
        if own != self.refl.own_last {
            self.refl.own_last = own;
            tracing::info!(tick = self.tick, view = self.camera_view(), own, "E49: the player's cube layers are drawn (own) or paused (the coat is not on screen)");
        }
        if !own || self.refl.refl_done != 0x3F {
            self.refl.own_fresh = false;
        }
        let refresh = near && own && !self.refl.own_fresh && self.refl.refl_done == 0x3F;
        let mut n = if self.refl.refl_done == 0x3F && !refresh { per_frame } else { 6 };
        // the round robin's next face after this frame as if only the usual faces were drawn (the cadence goes on after a refresh)
        let next_after = (self.refl.refl_next + per_frame) % 6;
        // TEST GLUE (REFL-EVERY `NFS_REFL_EVERY=<n>`): a complete cube's faces only on every n-th frame
        if self.refl.refl_done == 0x3F && !refresh {
            let every = refl_every();
            if every > 1 && self.refl.refl_frame % every != 0 {
                n = 0;
            }
            self.refl.refl_frame = self.refl.refl_frame.wrapping_add(1);
        } else {
            self.refl.refl_frame = 0;
        }
        // TEST GLUE (E8-FACE `NFS_E8_CUT=freeze`): a complete cube is not drawn again
        if self.refl.refl_done == 0x3F && !refresh && e8_cut().freeze {
            n = 0;
        }
        let motion = refl_order_motion() && self.refl.refl_done == 0x3F && !refresh;
        // TEST GLUE (REFL-VIEW `NFS_REFL_ORDER=view`): the faces the visible coat reflects into (none seen: all equal)
        let view = refl_order_view().filter(|_| self.refl.refl_done == 0x3F && !refresh).map(|max_age| {
            let half = self.vehicle.as_ref().map_or(Vec3::ONE, |v| v.half_extents);
            (if self.refl.own_seen { view_weights(self.camera.position, pose.local_pos, pose.local_rot, half) } else { [1.0 / 6.0; 6] }, max_age)
        });
        if let Some((w, _)) = view.filter(|_| self.tick % 32 == 0) {
            tracing::info!(tick = self.tick, ?w, age = ?self.refl.refl_age, "NFS_REFL_ORDER=view: the faces' weights");
        }
        for a in &mut self.refl.refl_age {
            *a = a.saturating_add(1);
        }
        for _ in 0..n {
            let face = if let Some((w, max_age)) = view {
                // TEST GLUE (REFL-VIEW `NFS_REFL_ORDER=view`): a face at the age floor first (the oldest), else weight x staleness
                let r = &self.refl;
                let oldest = (0..6).max_by_key(|&f| (r.refl_age[f], std::cmp::Reverse(f))).unwrap_or(0);
                if r.refl_age[oldest] >= max_age {
                    oldest as u32
                } else {
                    let score = |f: usize| (w[f] + VIEW_MIN_SHARE) * motion_score(f, r.refl_eyes[f], eye, r.refl_age[f]);
                    (0..6).max_by(|&a, &b| score(a).total_cmp(&score(b))).unwrap_or(0) as u32
                }
            } else if motion {
                // TEST GLUE (REFL-RATE `NFS_REFL_ORDER=motion`): the face most out of date
                let r = &self.refl;
                (0..6).max_by(|&a, &b| motion_score(a, r.refl_eyes[a], eye, r.refl_age[a]).total_cmp(&motion_score(b, r.refl_eyes[b], eye, r.refl_age[b]))).unwrap_or(0) as u32
            } else {
                let face = self.refl.refl_next % 6;
                self.refl.refl_next = (face + 1) % 6;
                face
            };
            // (TEST GLUE E8-FUSE `NFS_E8_CUT=ydown<k>`: the downward face of a complete cube at some of its turns left out)
            if let Some(k) = e8_cut().ydown.filter(|_| face == 5 && self.refl.refl_done == 0x3F && !refresh) {
                static TURNS: std::sync::atomic::AtomicU32 = std::sync::atomic::AtomicU32::new(0);
                let t = TURNS.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
                if t == 0 {
                    tracing::info!(k, "the downward face at some turns left out (TEST GLUE ydown)");
                }
                if k == 0 || t % k != 0 {
                    continue;
                }
            }
            self.render_refl_face(eye, face, size, near.then_some(pose), own);
            self.refl.refl_done |= 1 << face;
            self.refl.refl_eyes[face as usize] = eye;
            self.refl.refl_age[face as usize] = 0;
        }
        if refresh {
            self.refl.refl_next = next_after;
            tracing::info!(tick = self.tick, view = self.camera_view(), "E49: the player's cube layers redrawn, all six faces");
        }
        // all six faces drawn with their player layers (the cube's start or a refresh): from here on they are kept at the faces' turns
        if own && n == 6 {
            self.refl.own_fresh = true;
        }
        // (TEST GLUE E8-FACE `NFS_E8_CUT=nolookup`: the faces drawn, the main view not taking them)
        self.scene.refl = if e8_cut().nolookup { 0.0 } else { 1.0 };
        // ENHANCEMENT E49: a night track (the original's night flag) shows the live sky in the sphere-map overlay (NEAR-REFL3),
        // every other track the live sky's hue at the painted sky's strength (NEAR-REFL4)
        self.scene.near_sky = if self.track.is_night() { nfs_renderer::NearSky::Night } else { nfs_renderer::NearSky::Hue };
    }

    /// One face: the sky and the track from `eye` along `REFL_FACES[face]`. ENHANCEMENT E49 (`near`: the player's pose): with the
    /// lamps, the flares and, over it for the player's layer, the near cars (`own`; without, REFL-VIEW: the player's layer is not drawn).
    fn render_refl_face(&mut self, eye: Vec3, face: u32, size: u32, near: Option<crate::app::car_lights::DynPose>, own: bool) {
        let (dir, up) = nfs_renderer::REFL_FACES[face as usize];
        let (forward, up) = (Vec3::from(dir), Vec3::from(up));
        let tan = nfs_renderer::REFL_TAN_HALF;
        let cam = Camera { position: eye, target: eye + forward, up, fov_y_radians: 2.0 * tan.atan(), near: 0.3, far: self.camera.far };
        let right = forward.cross(up).normalize_or_zero();
        let reach = self.enh_reach();
        let cut = *e8_cut();
        // (TEST GLUE E8-FACE `NFS_E8_CUT=reach<m>`: another reach)
        let draw = if near.is_some() { cut.reach.unwrap_or(NEAR_DRAW) } else { (self.draw_distance * reach * 0.5).max(100.0) };
        let cull = nfs_game::world::CullView { eye, forward, right, up: right.cross(forward).normalize_or_zero(), tan_h: tan, tan_v: tan, near: cam.near, draw, reach };
        // the frame's options as the main pass read them (`RenderOptions`)
        let opts = self.dyn_pose.map_or_else(|| crate::app::render_scene::RenderOptions::read(self), |p| p.opts);
        let mut items = std::mem::take(&mut self.scratch.mirror_items);
        items.clear();
        // the sky first (no depth test), the track after it, as the main scene lays them out
        if let Some(s) = self.sky.as_ref().filter(|_| !opts.sky_off) {
            let view = nfs_game::sky::SkyView { eye, forward, up, main: true };
            let sun = self.sun_items(&cam, 1.0, SUN_VIEW_MAIN);
            items.extend(s.draw_items(&view, false));
            items.extend(sun);
            items.extend(s.draw_items(&view, true));
        }
        // (TEST GLUE E8-FACE `NFS_E8_CUT=notrack`: the sky alone)
        if let Some(world) = self.world.as_ref().filter(|_| !cut.notrack) {
            let sc = &mut self.scratch;
            let mut draws = std::mem::take(&mut sc.mirror_draws);
            draws.clear();
            world.article_draws_into(&cull, &mut draws);
            world.track_draw_lists_into(&draws, eye, &mut sc.mirror_lists);
            nfs_renderer::sort_order(&sc.mirror_lists.near, false, &mut sc.order);
            sc.mirror_merged.clear();
            let near = &sc.mirror_lists.near;
            sc.mirror_merged.extend(sc.order.iter().map(|&(_, i)| nfs_renderer::DrawItem { early: true, layer_light: Some(nfs_game::world::TRACK_LIGHT), ..near[i as usize].1 }));
            sc.blended.clear();
            sc.blended.extend(sc.mirror_lists.far.iter().map(|&(k, i)| (k, nfs_renderer::DrawItem { layer_light: Some(nfs_game::world::TRACK_LIGHT), ..i })));
            nfs_renderer::farthest_first_into(&sc.blended, &mut sc.order, &mut sc.mirror_merged);
            sc.mirror_merged.extend(sc.mirror_lists.rest.iter().map(|&i| nfs_renderer::DrawItem { layer_light: Some(nfs_game::world::TRACK_LIGHT), ..i }));
            items.extend_from_slice(&sc.mirror_merged);
            sc.mirror_draws = draws;
        }
        // ENHANCEMENT E49: the track's lit flares (the lamp heads) of this face's walk, laid out toward the face's eye
        // (TEST GLUE E8-FACE `NFS_E8_CUT=noflares`: none)
        if near.is_some() && !cut.noflares {
            let mut flares = std::mem::take(&mut self.scratch.effects);
            flares.clear();
            let saved = std::mem::replace(&mut self.camera, cam);
            self.flare_items(&mut flares, forward, right, right.cross(forward).normalize_or_zero(), &self.scratch.mirror_draws);
            self.camera = saved;
            items.extend_from_slice(&flares);
            flares.clear();
            self.scratch.effects = flares;
        }
        // the main scene's light, fog and clear colour, in the true (un-mirrored) world; no reflection in it
        let mut scene = self.scene.clone_header(items);
        scene.mirror = false;
        scene.refl = 0.0;
        scene.ao = false;
        scene.eye = false;
        // ENHANCEMENTS E27 / E29: nor motion blur or shake
        scene.motion = None;
        // ENHANCEMENT E9: the environment faces are drawn without sun shadows (a shadow pass per face would cost six)
        scene.shadows = nfs_renderer::ShadowLights::NONE;
        // ENHANCEMENT E17: no water reflection inside the environment faces (it would reflect the previous map)
        scene.water = None;
        // (TEST GLUE E8-FACE `NFS_E8_CUT=nolamps`: as without E49)
        if near.is_some() && !cut.nolamps {
            // ENHANCEMENT E49: the main view's lamps and headlight spots light the face (no spot shadow map: a pass per face)
            scene.spots.shadowed = 0;
        } else {
            // ENHANCEMENT E15: nor with the headlight spots
            scene.spots = nfs_renderer::Spots::default();
            scene.lamps = nfs_renderer::Lamps::default();
        }
        // ENHANCEMENT E43: nor the cars' contact shadows
        scene.contacts = nfs_renderer::Contacts::default();
        scene.haze = None;
        scene.lbeam = None;
        scene.drops = None;
        scene.lens_probe = None;
        // ENHANCEMENT ENH-COAT: the faces are float images now (the float scene's format): no light shafts / depth of field in them
        scene.shafts = None;
        scene.dof = None;
        let clear = scene.clear_color;
        match near {
            Some(_) if !own => {
                if let Some(r) = self.renderer.as_mut() {
                    r.render_refl_face_base(&scene, &cam, nfs_renderer::EnvFace { face, size, clear, depth_far: nfs_renderer::VIEW_FAR });
                }
            }
            Some(pose) => {
                // (TEST GLUE E8-FACE `NFS_E8_CUT=nocars`: no near car)
                let cars = if cut.nocars { Vec::new() } else { self.near_car_items(&cam, &cull, pose, size) };
                let cars = scene.clone_header(cars);
                if let Some(r) = self.renderer.as_mut() {
                    r.render_refl_face_near(&scene, &cars, &cam, nfs_renderer::EnvFace { face, size, clear, depth_far: nfs_renderer::VIEW_FAR });
                }
            }
            None => {
                if let Some(r) = self.renderer.as_mut() {
                    r.render_refl_face(&scene, &cam, nfs_renderer::EnvFace { face, size, clear, depth_far: nfs_renderer::VIEW_FAR });
                }
            }
        }
        self.scratch.mirror_items = scene.items;
    }

    /// ENHANCEMENT E49: the near cars of one environment face: the mirror pass's own draw of the cars (`dyn_items` with
    /// `PassKind::EnvFace`: the player's car is not queued, no effect drive, no spots, no contact shadows), culled by the face's frustum to
    /// [`NEAR_CARS`] and picked for the face's size, farthest first. The cars' level-of-detail state the pick writes is put back
    /// (the main view's pick of the next frame starts from its own).
    fn near_car_items(&mut self, cam: &Camera, cull: &nfs_game::world::CullView, pose: crate::app::car_lights::DynPose, size: u32) -> Vec<nfs_renderer::DrawItem> {
        // no car in reach (the cars' own spheres are tested by the walk): nothing to draw, and the walk over every car is not run
        // (TEST GLUE E8-FACE `NFS_E8_CUT=cars<m>` / `carlod<k>`: another reach, coarser models)
        let near_cars = e8_cut().cars.unwrap_or(NEAR_CARS);
        let lod = size as f32 / e8_cut().carlod.unwrap_or(1.0);
        let reach = (near_cars + 8.0).powi(2);
        let near = |p: Vec3| p.distance_squared(cam.position) < reach;
        let any = self.road.opponents.iter().any(|o| near(o.vehicle.position))
            || self.road.traffic.as_ref().is_some_and(|t| t.cars.iter().any(|c| c.active && near(c.position)))
            || self.road.police.as_ref().is_some_and(|p| p.cars.iter().any(|c| c.active && near(c.position)));
        if !any {
            return Vec::new();
        }
        let render_w = self.renderer.as_ref().map_or(640.0, |r| r.size().0.max(1) as f32);
        let p = crate::app::car_lights::DynPose { pass: crate::app::car_lights::PassKind::EnvFace, cull: Some(nfs_game::world::CullView { draw: near_cars, reach: 1.0, ..*cull }), lod: (lod, lod), ref_width: render_w, ..pose };
        let lods = (self.road.opponent_lods.clone(), self.road.traffic_lods.clone(), self.road.police_lods.clone());
        let saved_cam = std::mem::replace(&mut self.camera, *cam);
        let mut pools = self.pool_used;
        let mut queue = Vec::new();
        self.dyn_items(&p, &mut pools, &mut queue);
        self.camera = saved_cam;
        (self.road.opponent_lods, self.road.traffic_lods, self.road.police_lods) = lods;
        let mut order = Vec::new();
        let mut out = Vec::with_capacity(queue.len());
        nfs_renderer::farthest_first_into(&queue, &mut order, &mut out);
        out
    }
}
