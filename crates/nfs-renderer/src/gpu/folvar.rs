//! ENHANCEMENT E9 (E9-FOLVAR, PERF, picture identical; the default, TEST GLUE `NFS_E9_FOLVAR=0` off): which items may draw with the lean receiver variant
//! (`fill::ItemVariant::LEAN`): the sets of that variant are compiled without code the item's own uniform and bounds keep from
//! running, so the item's pixels are the full set's (`classes::lean`, `pipelines.rs` `variant_feats`):
//!
//! * `LEANL` (the layer light's per-pixel block, the projector blob's block, ENH-DBLSH's decal fade): no layer light
//!   (`lit_a.w` 0), no projector (`shadow_on.x` 0), not a decal receiver (`lit_d.w` below `RECV_DECAL`);
//! * `LEANC` (the covered boxes in `csm_share`): the item's bounding sphere, widened, misses every covered box the shader can be
//!   handed this frame (a superset of `csm::cover::write`'s: every box within its reach that may cover the view, with more slack;
//!   each box as the world box of its corners): `cover_at` is 0 at every fragment, and `share * (1 - 0)` is `share`;
//! * `LEANB` (the cascades' blend band in `csm_split`): the sphere's view depths, widened, miss the band `[split * START, split)`
//!   of every cascade but the last: `t` is 0 at every fragment and the second lookup never runs;
//! * E43's part (`feat::CONTACT`): the sphere is beyond the reach of every listed car (`contact_keep`'s own test: `|d| > half w +
//!   half l + CONTACT_REACH`): `ao` is 1;
//! * E51's part (`feat::CARSH`): the sphere's view depths are past the cars-only cascades (`car_visibility` returns 1), or the ray
//!   toward the shadow's light from every point of the sphere passes no car caster's sphere (widened by the kernel's and the normal
//!   offset's reach): the cars-only layers hold no depth there, the four taps read lit, `car_visibility` 1 and the `min` keeps
//!   `keep_sun` (at most 1).
//!
//! An item drawn by a vertex-written mesh (no bounds) or in a frame whose shadows are not the sun's takes the variant only when
//! it reads no receiver at all (no track / car role). The widening covers the shading of a pixel's centre outside its triangle
//! (multisampling) and the shader's float rounding.

use glam::{Mat4, Vec3};

use super::*;

/// How much wider than its sphere an item's fragments may fall (m), and per metre of view depth (a pixel's centre outside the
/// triangle at 2560 x 1600 is ~0.0006 m per m of depth; ample room here)
const SLACK: f32 = 0.25;
const SLACK_PER_M: f32 = 0.004;
/// A car caster's reach beyond its sphere for E51's taps (m): the normal offset (a texel or two) and the four corner taps' bilinear
/// footprint in the cars-only cascades (texels of 0.05-0.3 m)
const CAR_REACH: f32 = 2.0;
/// The covered boxes' view slack beyond `cover::COVER_VIEW_SLACK` (m): a superset of the boxes the shader gets
const COVER_SLACK_EXTRA: f32 = 10.0;

/// Why an item did not take the lean variant (the stats' columns).
#[derive(Clone, Copy)]
pub(super) enum Miss {
    Part,
    Layer,
    Bounds,
    Cover,
    Band,
    Contact,
    Carsh,
}

const MISSES: usize = 7;

/// The frame's tests, built once per main-view frame.
pub(super) struct LeanFrame {
    view: Mat4,
    /// (split * START, split) of every cascade but the last
    bands: Vec<(f32, f32)>,
    /// the view depth where the cars-only cascades end (`f32::MAX` = none)
    car_end: f32,
    light: Vec3,
    /// covered boxes' world boxes (and their union)
    cover: Vec<(Vec3, Vec3)>,
    cover_all: (Vec3, Vec3),
    /// contact cars: origin, reach
    contacts: Vec<(Vec3, f32)>,
    /// car casters' spheres, merged per car
    cars: Vec<(Vec3, f32)>,
    lean: u32,
    drop: u32,
    pub(super) stats: [u32; MISSES + 1],
}

impl LeanFrame {
    /// The frame's tests, or `None` when the frame has no sun cascades (no item then has a use for the variant beyond its sets).
    pub(super) fn new(core: &Core, scene: &Scene, n: usize, camera: &Camera, vp: Mat4, csm: &csm::CsmFrame) -> Option<Self> {
        let fv = crate::dbg::flags().e9_folvar;
        let (splits, light, car_cascades) = csm.lean_view()?;
        let bands = splits.iter().take(splits.len().saturating_sub(1)).map(|&s| (s * crate::classes::CASCADE_BLEND_START, s)).collect();
        let car_end = if car_cascades == 0 { 0.0 } else { splits.get(car_cascades - 1).copied().unwrap_or(f32::MAX) };
        let mut cover = Vec::new();
        let mut cover_all = (Vec3::splat(f32::MAX), Vec3::splat(f32::MIN));
        let reach = csm::COVER_REACH;
        for b in scene.cover.iter() {
            if b.centre.distance_squared(camera.position) >= reach * reach || !b.may_cover_view(vp, csm::COVER_VIEW_SLACK + COVER_SLACK_EXTRA) {
                continue;
            }
            let (lo, hi) = match b.corners() {
                Some(cs) => cs.iter().fold((Vec3::splat(f32::MAX), Vec3::splat(f32::MIN)), |(lo, hi), &c| (lo.min(c), hi.max(c))),
                None => (Vec3::splat(f32::MIN), Vec3::splat(f32::MAX)),
            };
            cover_all = (cover_all.0.min(lo), cover_all.1.max(hi));
            cover.push((lo, hi));
        }
        let c = &scene.contacts;
        let contacts = c.cars.iter().take(c.n as usize).map(|k| (k.origin, k.half[0] + k.half[1] + CONTACT_REACH)).collect();
        // the car casters (as `frame_casters` finds them), merged into one sphere per nearby group
        let mut cars: Vec<(Vec3, f32)> = Vec::new();
        if fv.drop & crate::classes::feat::CARSH != 0 {
            for item in scene.items.iter().take(n) {
                if !item.car_lit() || !core.csm_caster(item) {
                    continue;
                }
                let mesh = &core.res.meshes[item.mesh.0 as usize];
                if mesh.bounds.1 <= 0.0 {
                    continue;
                }
                let t = &item.transform;
                let scale = t.x_axis.truncate().length().max(t.y_axis.truncate().length()).max(t.z_axis.truncate().length());
                let (pc, pr) = (t.transform_point3(Vec3::from(mesh.bounds.0)), mesh.bounds.1 * scale);
                match cars.iter_mut().find(|(cc, cr)| cc.distance(pc) <= *cr + pr + 1.0) {
                    Some((cc, cr)) => {
                        // the smallest sphere round both
                        let d = cc.distance(pc);
                        if d + pr > *cr {
                            let r = (d + pr + *cr) * 0.5;
                            if d > 0.0 {
                                *cc += (pc - *cc) * ((r - *cr) / d);
                            }
                            *cr = r;
                        }
                    }
                    None => cars.push((pc, pr)),
                }
            }
        }
        Some(Self { view: camera.view(), bands, car_end, light, cover, cover_all, contacts, cars, lean: fv.lean, drop: fv.drop, stats: [0; MISSES + 1] })
    }

    /// Whether item `o` (its bounding sphere `sphere`, its variant `var`) can draw with the lean variant; counted in the stats.
    pub(super) fn item(&mut self, o: &ObjectUniform, var: fill::ItemVariant, sphere: Option<(Vec3, f32)>) -> bool {
        let r = self.test(o, var, sphere);
        self.stats[r.map_or(MISSES, |m| m as usize)] += 1;
        r.is_none()
    }

    fn test(&self, o: &ObjectUniform, var: fill::ItemVariant, sphere: Option<(Vec3, f32)>) -> Option<Miss> {
        use crate::classes::{feat, lean, RECV_CAR, RECV_DECAL, RECV_NONE, RECV_TRACK};
        if var.0 & 3 != 0 {
            return Some(Miss::Part);
        }
        // (`car_rx` of `shade`'s layer block: a car receiver; the probe's role; the projector; the decal's role)
        let car_rx = o.lit_a[3] > 0.5 && o.lit_d[3] > RECV_NONE + 0.5 && o.lit_d[3] < RECV_CAR + 0.5;
        let others = car_rx || o.refl[2] > 0.5 || o.shadow_on[0] > 0.5 || o.lit_d[3] > RECV_DECAL - 0.5;
        let leanl = self.lean & lean::LEANL != 0;
        if leanl && others {
            return Some(Miss::Layer);
        }
        let track = o.lit_d[3] > RECV_TRACK - 0.5;
        let contact = o.sky_on[3] > 0.5;
        // (what reads the cascades through `csm_split` / `csm_share`: the track role, and with `LEANL` kept the car receiver, the
        // projector and the decal)
        let reads = track || (!leanl && others);
        if !reads && !contact {
            return None;
        }
        let Some((c, r)) = sphere else { return Some(Miss::Bounds) };
        let vd = -(self.view * c.extend(1.0)).z;
        let r = r + SLACK + SLACK_PER_M * (vd.abs() + r);
        let (lo, hi) = (vd - r, vd + r);
        if reads && self.lean & lean::LEANC != 0 && !self.cover.is_empty() {
            let (a, b) = (c - Vec3::splat(r), c + Vec3::splat(r));
            let hits = |(blo, bhi): &(Vec3, Vec3)| a.cmple(*bhi).all() && b.cmpge(*blo).all();
            if hits(&self.cover_all) && self.cover.iter().any(hits) {
                return Some(Miss::Cover);
            }
        }
        if reads && self.lean & lean::LEANB != 0 && self.bands.iter().any(|&(s, e)| hi > s && lo < e) {
            return Some(Miss::Band);
        }
        if contact && self.drop & feat::CONTACT != 0 && self.contacts.iter().any(|&(p, reach)| p.distance(c) <= r + reach) {
            return Some(Miss::Contact);
        }
        if track && self.drop & feat::CARSH != 0 && lo < self.car_end {
            // a car shadows the sphere only if it stands toward the light from it, within the two radii of the ray
            let hit = self.cars.iter().any(|&(p, pr)| {
                let d = p - c;
                let along = d.dot(self.light);
                let reach = r + pr + CAR_REACH;
                along > -reach && (d.length_squared() - along * along) < reach * reach
            });
            if hit {
                return Some(Miss::Carsh);
            }
        }
        None
    }

    /// The stats line (every 120 frames).
    pub(super) fn log(&self) {
        let s = &self.stats;
        tracing::info!(lean = s[MISSES], part = s[0], layer = s[1], bounds = s[2], cover = s[3], band = s[4], contact = s[5], carsh = s[6], bands = ?self.bands, car_end = self.car_end, boxes = self.cover.len(), cars = self.cars.len(), "E9-FOLVAR lean items (TEST GLUE)");
    }
}

/// E43's reach beyond a car's half sizes (`shader.wgsl` `CONTACT_REACH`)
const CONTACT_REACH: f32 = 1.5;
