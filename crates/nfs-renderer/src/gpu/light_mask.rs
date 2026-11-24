//! ENHANCEMENT E23 / E15 (PERF, TUNNEL-LIGHTS): per-item light masks. With both switches on, each item's object uniform carries
//! (packed in `refl.y`, [`pack`]) the street lamps (E23) and the headlight spots (E15) that can light some point of it; the mesh
//! shader's `lamp_light` / `spot_light` skip the others (`feat::TLMASK`), and an item with no spot / no lamp draws with a shader
//! without that loop (`fill::ItemVariant`).
//!
//! The test is conservative and the skipped lights add exactly 0 there, so the picture is the one the full loops make:
//! * a street lamp's term is 0 where the point is at or beyond its radius (`dist >= radius`: `continue`) and where the point is
//!   not below the lamp (the downward cone `smoothstep(LAMP_CONE_START, .., l.y)` is 0 for `l.y <= 0.1`); a lamp of colour 0 (faded
//!   out) adds `0 * w` and never takes a shadow slot (`gpu/lamps.rs` skips it), so it is left out too;
//! * a spot's term is 0 at or beyond the range (`r = 0`) and outside its outer cone (`smoothstep(cos_outer, ..)` 0).
//!
//! An item's points lie in its mesh's bounding sphere (`GpuMesh::bounds`, taken at upload) moved by its transform (radius times
//! the largest axis scale; the vertex stage moves no vertex off `model * position`), with a margin for the fragments' interpolation
//! a little outside a triangle at its edge (multisampling). A mesh whose vertices were ever rewritten (`GpuMesh::writes`: the
//! dynamic meshes) or without bounds keeps every light.

use super::*;
use glam::Vec3;

/// The margin (m) added to an item's bounding sphere: a fragment interpolated at a pixel centre outside its triangle (MSAA) lies a
/// little outside the vertices' hull; float rounding of the tests.
const MARGIN_M: f32 = 0.25;
/// The margin (degrees) added to a spot's outer cone in the sphere-cone test (float rounding of the angles).
const MARGIN_DEG: f32 = 1.0;

/// How many of the packed word's bits are the lamps' ([`pack`]; the shader's `TL_LAMP_BITS`): lamps past them are always looked at.
pub(crate) const LAMP_BITS: usize = 24;
const _: () = assert!(crate::MAX_SPOTS <= 32 - LAMP_BITS);

/// The masks as the object uniform carries them: one 32-bit word in `refl.y` (a lane no shader reads; `f32::from_bits`, read back by
/// `bitcast<u32>`): the first [`LAMP_BITS`] lamps in the low bits, the spots above.
pub(super) fn pack([lamps, spots]: [u32; 2]) -> f32 {
    f32::from_bits(lamps & ((1 << LAMP_BITS) - 1) | spots << LAMP_BITS)
}

/// A frame's lights as the masks test them (fixed arrays: nothing allocated per frame).
pub(super) struct LightCull {
    /// the lamps (position, radius; radius < 0: the lamp lights nothing, left out of every mask) and how many
    lamps: [(Vec3, f32); crate::MAX_LAMPS],
    nl: usize,
    /// the spots (position, unit direction or 0) and how many; the outer cone's half angle (radians, with the margin) and range
    spots: [(Vec3, Vec3); crate::MAX_SPOTS],
    ns: usize,
    half: f32,
    range: f32,
    /// TEST GLUE `NFS_TL_MASK=<bits>`: the masks narrowed (1 the lamps', 2 the spots'); the others hold every light of the frame
    narrow: u32,
}

impl LightCull {
    /// The frame's lights: the lamps of `scene.lamps` and the spots of `scene.spots` in the order their uniforms hold them
    /// (`lamps.rs` `lamp_pass`, `spot.rs` `spot_frame`).
    pub(super) fn new(scene: &Scene) -> Self {
        let l = &scene.lamps;
        let nl = (l.n as usize).min(crate::MAX_LAMPS);
        let mut lamps = [(Vec3::ZERO, 0.0); crate::MAX_LAMPS];
        for (o, s) in lamps.iter_mut().zip(l.lamps.iter().take(nl)) {
            // (a colour-0 lamp adds nothing anywhere: no bit)
            *o = (s.pos, if s.color == [0.0; 3] { -1.0 } else { s.radius.abs() });
        }
        let s = &scene.spots;
        let ns = (s.n as usize).min(crate::MAX_SPOTS);
        let mut spots = [(Vec3::ZERO, Vec3::ZERO); crate::MAX_SPOTS];
        for (o, p) in spots.iter_mut().zip(s.lamps.iter().take(ns)) {
            *o = (p.pos, p.dir.normalize_or_zero());
        }
        Self { lamps, nl, spots, ns, half: (spot::CONE_OUTER_DEG + MARGIN_DEG).to_radians(), range: spot::RANGE, narrow: crate::dbg::flags().tl_mask }
    }

    /// The masks of every light of the frame (an item without usable bounds).
    pub(super) fn all(&self) -> [u32; 2] {
        let bits = |n: usize| if n >= 32 { u32::MAX } else { (1u32 << n) - 1 };
        [bits(self.nl), bits(self.ns)]
    }

    /// The lamps' and the spots' masks of an item whose points lie within `radius` of `centre` (`None`: unknown, every light).
    pub(super) fn masks(&self, sphere: Option<(Vec3, f32)>) -> [u32; 2] {
        let all = self.all();
        let Some((c, r)) = sphere.filter(|_| self.narrow != 0) else { return all };
        let r = r + MARGIN_M;
        let mut lm = 0u32;
        for (i, &(p, reach)) in self.lamps.iter().take(self.nl).enumerate() {
            // out of reach, or the whole sphere at or above the lamp (the downward cone is 0 there)
            if reach <= 0.0 || c.distance(p) - r >= reach || c.y - r >= p.y {
                continue;
            }
            lm |= 1 << i;
        }
        let mut sm = 0u32;
        for (i, &(p, d)) in self.spots.iter().take(self.ns).enumerate() {
            let v = c - p;
            let dv = v.length();
            if dv - r >= self.range {
                continue;
            }
            // the lamp in the sphere (or no direction): kept; else the sphere's cone round `v` meets the spot's outer cone
            if dv > r && d != Vec3::ZERO {
                let off = (v.dot(d) / dv).clamp(-1.0, 1.0).acos();
                let spread = (r / dv).clamp(-1.0, 1.0).asin();
                if off - spread > self.half {
                    continue;
                }
            }
            sm |= 1 << i;
        }
        [if self.narrow & 1 != 0 { lm } else { all[0] }, if self.narrow & 2 != 0 { sm } else { all[1] }]
    }
}

/// TEST GLUE `NFS_TL_STATS=1` (TUNNEL-LIGHTS): the receivers' (`soft.z` a receiver class) mask sizes summed over [`STATS_EVERY`]
/// item writes of the main pass's object uniforms, then logged: (receivers, lamp bits, spot bits, frame lamps, frame spots).
static STATS: std::sync::Mutex<[u64; 6]> = std::sync::Mutex::new([0; 6]);
const STATS_EVERY: u64 = 128;

/// TEST GLUE `NFS_TL_STATS=1`: one object write's masks (`first`: the frame's first item, which counts a frame).
pub(super) fn note_stats(cull: &LightCull, first: bool, role: f32, masks: [u32; 2]) {
    let Ok(mut s) = STATS.lock() else { return };
    if first {
        s[5] += 1;
        if s[5] > STATS_EVERY {
            let n = s[0].max(1) as f64;
            tracing::info!(receivers_per_frame = s[0] / STATS_EVERY, mean_lamps = s[1] as f64 / n, mean_spots = s[2] as f64 / n, frame_lamps = s[3] / STATS_EVERY, frame_spots = s[4] / STATS_EVERY, "TUNNEL-LIGHTS masks");
            *s = [0; 6];
            s[5] = 1;
        }
        s[3] += cull.nl as u64;
        s[4] += cull.ns as u64;
    }
    if role > crate::classes::RECV_NONE + 0.5 {
        s[0] += 1;
        s[1] += u64::from(masks[0].count_ones());
        s[2] += u64::from(masks[1].count_ones());
    }
}

impl Core {
    /// An item's bounding sphere in the world (its mesh's, moved by the transform), `None` for a mesh whose vertices were rewritten
    /// since the upload (its bounds are the upload's) or that has none.
    pub(super) fn item_sphere(&self, item: &crate::DrawItem) -> Option<(Vec3, f32)> {
        let mesh = self.res.meshes.get(item.mesh.0 as usize)?;
        if mesh.writes != 0 || mesh.bounds.1 <= 0.0 {
            return None;
        }
        let t = &item.transform;
        let scale = t.x_axis.truncate().length().max(t.y_axis.truncate().length()).max(t.z_axis.truncate().length());
        Some((t.transform_point3(Vec3::from(mesh.bounds.0)), mesh.bounds.1 * scale))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{SpotLamp, StreetLamp};

    fn cull(lamps: &[(Vec3, f32)], spots: &[(Vec3, Vec3)]) -> LightCull {
        let mut scene = Scene::default();
        for (i, &(p, r)) in lamps.iter().enumerate() {
            // (a negative radius here: a faded lamp, colour 0)
            scene.lamps.lamps[i] = StreetLamp { pos: p, color: if r < 0.0 { [0.0; 3] } else { [1.0; 3] }, radius: r.abs(), baked: i == 0 };
        }
        scene.lamps.n = lamps.len() as u8;
        for &(p, d) in spots {
            scene.spots.push(SpotLamp { pos: p, dir: d, intensity: 1.0 });
        }
        let mut c = LightCull::new(&scene);
        c.narrow = 3;
        c
    }

    /// The masks keep a light exactly where some point of the sphere can be lit: brute force over points of the sphere against the
    /// shader's own zero tests.
    #[test]
    fn a_skipped_light_is_zero_at_every_point_of_the_item() {
        let lamps = [(Vec3::new(0.0, 8.0, 0.0), 20.0), (Vec3::new(40.0, 8.0, 0.0), 20.0), (Vec3::new(0.0, -2.0, 0.0), 30.0), (Vec3::new(-30.0, 6.0, 10.0), -24.0)];
        let spots = [(Vec3::new(0.0, 0.7, -20.0), Vec3::new(0.0, -0.05, 1.0).normalize()), (Vec3::new(10.0, 0.7, 0.0), Vec3::X)];
        let c = cull(&lamps, &spots);
        let cos_outer = spot::CONE_OUTER_DEG.to_radians().cos();
        let mut rng = 12345u32;
        let mut rnd = || {
            rng ^= rng << 13;
            rng ^= rng >> 17;
            rng ^= rng << 5;
            rng as f32 / u32::MAX as f32
        };
        let mut kept_lit = 0;
        for _ in 0..400 {
            let centre = Vec3::new(rnd() * 120.0 - 60.0, rnd() * 20.0 - 6.0, rnd() * 120.0 - 60.0);
            let radius = rnd() * 12.0 + 0.1;
            let [lm, sm] = c.masks(Some((centre, radius)));
            for _ in 0..300 {
                let d = Vec3::new(rnd() * 2.0 - 1.0, rnd() * 2.0 - 1.0, rnd() * 2.0 - 1.0);
                if d.length() > 1.0 {
                    continue;
                }
                let w = centre + d * radius;
                for (i, &(p, rad)) in lamps.iter().enumerate() {
                    let lv = p - w;
                    let dist = lv.length();
                    let lit = dist < rad.abs() && lv.y / dist.max(1e-3) > crate::classes::LAMP_CONE_START;
                    if lit && rad > 0.0 {
                        assert!(lm & 1 << i != 0, "lamp {i} lights {w:?} of the sphere {centre:?} {radius}");
                        kept_lit += 1;
                    }
                }
                for (i, &(p, dir)) in spots.iter().enumerate() {
                    let lv = p - w;
                    let dist = lv.length().max(0.3);
                    let lit = (-lv / dist).dot(dir) > cos_outer && dist < spot::RANGE;
                    if lit {
                        assert!(sm & 1 << i != 0, "spot {i} lights {w:?} of the sphere {centre:?} {radius}");
                    }
                }
            }
        }
        assert!(kept_lit > 0);
        // a lamp far away, above the item or of radius 0 (faded) has no bit; nothing known = every light
        assert_eq!(c.masks(Some((Vec3::new(0.0, 0.0, 200.0), 2.0))), [0, 0]);
        assert_eq!(c.masks(Some((Vec3::new(0.0, 30.0, 0.0), 2.0)))[0], 0);
        assert_eq!(c.masks(None), [0b1111, 0b11]);
        assert_eq!(c.masks(Some((Vec3::new(-30.0, 0.0, 10.0), 2.0)))[0] & 0b1000, 0);
    }

    /// The packed word: the first LAMP_BITS lamps low, the spots above; the bits survive the f32 lane.
    #[test]
    fn the_masks_pack_into_one_word() {
        let w = pack([u32::MAX, 0b1010_0001]).to_bits();
        assert_eq!(w & ((1 << LAMP_BITS) - 1), (1 << LAMP_BITS) - 1);
        assert_eq!(w >> LAMP_BITS, 0b1010_0001);
        assert_eq!(pack([0b101, 0]).to_bits(), 0b101);
    }
}
