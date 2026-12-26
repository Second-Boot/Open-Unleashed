//! ENHANCEMENT E23 / E15 (PERF, TUNNEL-LIGHTS): per-item light masks. With either switch on, each item's object
//! uniform carries (packed in `refl.y`, [`pack`]) the street lamps (E23) and the headlight spots (E15) that can light some point of it;
//! the mesh shader's `lamp_light` / `spot_light` skip the others (`feat::TLMASK`), and an item with no spot / no lamp draws with a shader
//! without that loop (`fill::ItemVariant`).
//!
//! The test is conservative and the skipped lights add exactly 0 there, so the picture is the one the full loops make:
//! * a street lamp's term is 0 where the point is at or beyond its radius (`dist >= radius`: `continue`) and where the point is
//!   not below the lamp (the downward cone `smoothstep(LAMP_CONE_START, .., l.y)` is 0 for `l.y <= 0.1`); a lamp of colour 0 (faded
//!   out) adds `0 * w` and never takes a shadow slot (`gpu/lamps.rs` skips it), so it is left out too;
//! * a spot's term is 0 at or beyond the range (`r = 0`) and more than `spot::MASK_HALF_DEG` off its axis (the oval's and the
//!   wide round cone's shapes are 0 there, `shader.wgsl` `spot_shape`); the oval's is also 0 above its cut-off, under its floor and
//!   outside its fan, which the whole item is tested against ([`beyond_oval`], PERF-034: the oval's 80 deg cone alone kept most of the
//!   roadside for a beam that lights the road).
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
    /// the spots have the oval shape (not TEST GLUE `NFS_E15_SHAPE=wide`): [`beyond_oval`] counts
    oval: bool,
}

/// The oval's bounds in `shader.wgsl` `spot_shape`'s own constants (the test below reads them back from the shader): the pitch of the
/// lamp under the car's level, the elevations (radians) past which the light is 0 (cut-off, floor), the tangent sideways where it is 0,
/// and the fan that widens it toward the ground.
const PITCH: f32 = 0.052_359_9;
const CUT_HI: f32 = -0.0035;
const LOW_OUT: f32 = -0.6109;
const H_OUT: f32 = 0.8391;
const FAN: f32 = 3.5;
const FAN_FROM: f32 = 0.0873;
const FAN_TO: f32 = 0.3491;

/// Whether no point of the sphere (`v` from the lamp to its centre, radius `r`) gets light from a lamp shining along `d` (unit) with
/// the oval beam. In the lamp's frame (`along` its axis, `off` sideways, `rise` up) the lit points lie under the plane of the cut-off,
/// over the plane of the floor and between two side planes; the side planes' slope is the fan's at the lowest elevation any point of
/// the sphere has, so it is never too narrow.
fn beyond_oval(v: Vec3, r: f32, d: Vec3) -> bool {
    let Some(side) = Vec3::Y.cross(d).try_normalize() else { return false };
    let (along, off, rise) = (v.dot(d), v.dot(side).abs(), v.dot(d.cross(side)));
    // the sphere lies wholly past the plane `x = k * along` (its distance from it: `(x - k * along) / sqrt(1 + k^2)`)
    let past = |x: f32, k: f32| x - k * along > r * (1.0 + k * k).sqrt();
    if past(rise, (PITCH + CUT_HI).tan()) || past(-rise, -(PITCH + LOW_OUT).tan()) {
        return true;
    }
    let fan = if along > r {
        // the lowest slope of the box round the sphere
        let low = rise - r;
        let el = (low / if low < 0.0 { along - r } else { along + r }).atan() - PITCH;
        let t = ((-el - FAN_FROM) / (FAN_TO - FAN_FROM)).clamp(0.0, 1.0);
        1.0 + (FAN - 1.0) * t * t * (3.0 - 2.0 * t)
    } else {
        FAN
    };
    past(off, H_OUT * fan)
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
        Self { lamps, nl, spots, ns, half: (spot::MASK_HALF_DEG + MARGIN_DEG).to_radians(), range: spot::RANGE, oval: !crate::dbg::flags().e15_wide }
    }

    /// The masks of every light of the frame (an item without usable bounds).
    pub(super) fn all(&self) -> [u32; 2] {
        let bits = |n: usize| if n >= 32 { u32::MAX } else { (1u32 << n) - 1 };
        [bits(self.nl), bits(self.ns)]
    }

    /// The lamps' and the spots' masks of an item whose points lie within `radius` of `centre` (`None`: unknown, every light).
    pub(super) fn masks(&self, sphere: Option<(Vec3, f32)>) -> [u32; 2] {
        let Some((c, r)) = sphere else { return self.all() };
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
                if off - spread > self.half || (self.oval && beyond_oval(v, r, d)) {
                    continue;
                }
            }
            sm |= 1 << i;
        }
        [lm, sm]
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
        LightCull::new(&scene)
    }

    /// The masks keep a light exactly where some point of the sphere can be lit: brute force over points of the sphere against the
    /// shader's own zero tests.
    #[test]
    fn a_skipped_light_is_zero_at_every_point_of_the_item() {
        let lamps = [(Vec3::new(0.0, 8.0, 0.0), 20.0), (Vec3::new(40.0, 8.0, 0.0), 20.0), (Vec3::new(0.0, -2.0, 0.0), 30.0), (Vec3::new(-30.0, 6.0, 10.0), -24.0)];
        let spots = [(Vec3::new(0.0, 0.7, -20.0), Vec3::new(0.0, -0.05, 1.0).normalize()), (Vec3::new(10.0, 0.7, 0.0), Vec3::X)];
        let c = cull(&lamps, &spots);
        // `shader.wgsl` `spot_shape`'s oval, as it is
        let step = |a: f32, b: f32, x: f32| {
            let t = ((x - a) / (b - a)).clamp(0.0, 1.0);
            t * t * (3.0 - 2.0 * t)
        };
        let oval = |v: Vec3, f: Vec3| {
            let along = v.dot(f);
            if along <= 0.0 {
                return 0.0;
            }
            let side = Vec3::Y.cross(f).normalize();
            let el = v.dot(f.cross(side)).atan2(along) - PITCH;
            let th = v.dot(side).abs() / along / (1.0 + (FAN - 1.0) * step(FAN_FROM, FAN_TO, -el));
            step(H_OUT, 0.6249, th) * step(CUT_HI, -0.0175, el) * step(LOW_OUT, -0.4363, el)
        };
        let mut spot_lit = 0;
        let mut rng = 12345u32;
        let mut rnd = || {
            rng ^= rng << 13;
            rng ^= rng >> 17;
            rng ^= rng << 5;
            rng as f32 / u32::MAX as f32
        };
        let mut kept_lit = 0;
        for _ in 0..4000 {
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
                    if oval(-lv, dir) > 0.0 && dist < spot::RANGE {
                        spot_lit += 1;
                        assert!(sm & 1 << i != 0, "spot {i} lights {w:?} of the sphere {centre:?} {radius}");
                    }
                }
            }
        }
        assert!(kept_lit > 0 && spot_lit > 1000);
        // and the planes do leave out what the 80 deg cone keeps: a front over the cut-off, a house beside the road far ahead
        for (c0, r0) in [(Vec3::new(0.0, 12.0, 20.0), 5.0), (Vec3::new(60.0, 3.0, 10.0), 6.0)] {
            assert_eq!(c.masks(Some((c0, r0)))[1] & 1, 0, "{c0:?}");
        }
        // a lamp far away, above the item or of radius 0 (faded) has no bit; nothing known = every light
        assert_eq!(c.masks(Some((Vec3::new(0.0, 0.0, 200.0), 2.0))), [0, 0]);
        assert_eq!(c.masks(Some((Vec3::new(0.0, 30.0, 0.0), 2.0)))[0], 0);
        assert_eq!(c.masks(None), [0b1111, 0b11]);
        assert_eq!(c.masks(Some((Vec3::new(-30.0, 0.0, 10.0), 2.0)))[0] & 0b1000, 0);
    }

    /// The oval's bounds are the shader's constants.
    #[test]
    fn the_oval_bounds_are_the_shaders() {
        let src = include_str!("../shader.wgsl");
        for (name, v) in [("SPOT_PITCH", PITCH), ("SPOT_CUT_HI", CUT_HI), ("SPOT_LOW_OUT", LOW_OUT), ("SPOT_H_OUT", H_OUT), ("SPOT_FAN", FAN), ("SPOT_FAN_FROM", FAN_FROM), ("SPOT_FAN_TO", FAN_TO)] {
            let line = src.lines().find(|l| l.starts_with(&format!("const {name}: f32 = "))).unwrap_or_else(|| panic!("{name}"));
            assert_eq!(line.rsplit("= ").next().unwrap().trim_end_matches(';').parse::<f32>().unwrap(), v, "{name}");
        }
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
