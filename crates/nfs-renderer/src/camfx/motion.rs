//! ENHANCEMENT E27 (E27-KEEP): what the motion blur's streak styles («by mask», «per-pixel motion») know of the objects, beyond the camera's own
//! motion. **Not in the original, render-only**: this reads the frame's draw items and writes a small image the blur reads.
//!
//! * **Per-pixel motion** («per-pixel motion», the velocity buffer): the blur takes every pixel's motion on the screen as the camera's
//!   (from the pixel's depth, `reprojection`, as before) plus the own motion of the object drawn there. The objects that moved
//!   between the two frame times the blur spans ([`ObjMotion`]: the items with an identity, `DrawItem::motion_id`, whose transform
//!   changed) are drawn again after the main passes into the object pass's image (`gpu/blur_obj.rs`), which holds, per pixel, the difference their motion
//!   makes (uv; 0 = the camera's motion alone, the clear value): what Unreal's velocity pass does for its movable primitives, the
//!   static world's motion being rebuilt from the depth. The player's car moves with the camera: its own motion cancels the
//!   camera's and it stays sharp by itself.
//! * **Car mask** («by mask»): the player's own car (the items the app marks `near_env`) is drawn into the same target as 1, and
//!   the camera-motion blur leaves those pixels sharp and takes no tap from them.
//!
//! Both draws test their fragment against the frame's own depth (sample 0 of a multisampled one, as the blur reads it) in the
//! shader, with a small tolerance: a hidden fragment (behind the wall, the other car's interior behind its body) writes nothing.
//! Only items that write depth are drawn (an additive lamp glow or a window has no depth of its own to stand on).


use crate::Camera;
use crate::camera::{dmat, f32_cols, vp64};
use crate::temporal::PAIR_REACH;
use glam::{DMat4, DQuat};

/// A part that turns faster than this (radians a second) is a spinning wheel: its motion is its hub's translation only. A wheel at
/// 10 km/h turns 8 rad/s; a streak along a chord of a rim turned by a large angle is no picture of a spin (the original draws its
/// own blurred wheel texture at speed); a car body's yaw, pitch and roll stay well below this even in a crash.
const SPIN_RATE: f64 = 8.0;
/// Two frame times this close are the same.
const SAME_TIME: f64 = 1e-6;

/// One item that moved on its own: its index in the frame's items and its reprojection (clip of this frame to clip of the
/// previous frame time, the object's motion and the camera's).
#[derive(Clone, Copy, Debug)]
pub(crate) struct Mover {
    pub item: u32,
    pub reproj: [f32; 16],
}

/// The id'd items' transforms of one drawn frame time, sorted by id.
struct Frame {
    time: f64,
    ids: Vec<(u32, [f32; 16])>,
}

/// The id'd items' transforms of the last two distinct frame times drawn, and this frame's movers.
#[derive(Default)]
pub(crate) struct ObjMotion {
    last: Option<Frame>,
    before: Option<Frame>,
    /// (the list a new frame time is gathered into: the dropped frame's, so a frame allocates nothing)
    spare: Vec<(u32, [f32; 16])>,
    pub movers: Vec<Mover>,
}

impl ObjMotion {
    /// Forget everything (the blur is off, a cut).
    pub fn clear(&mut self) {
        self.last = None;
        self.before = None;
        self.movers.clear();
    }

    /// This frame's movers among `items` (their transforms at `time`), against the transforms at `prev_time` (the time of the
    /// blur's previous camera `prev`, the frame drawn before this one). `false` when that time was not drawn here (the style's
    /// first frame, the frame after a cut or after frames without the object pass): the objects' own motion is unknown and the
    /// blur must not run, or every object would streak by the camera's motion alone, the car the camera follows included.
    /// (REVIEW-032: the nearest earlier frame stood in before, its motion scaled to the span; after a cut its transforms are
    /// the ones before the jump, the car's pair failed the reach test and the car streaked like the road for that frame.)
    #[allow(clippy::too_many_arguments)]
    pub fn update(&mut self, items: &[crate::DrawItem], time: f64, prev_time: f64, cur: &Camera, prev: &Camera, aspect: f32, mirror: bool) -> bool {
        self.movers.clear();
        let mut list = std::mem::take(&mut self.spare);
        list.clear();
        list.extend(items.iter().filter(|it| it.motion_id != 0).map(|it| (it.motion_id, it.transform.to_cols_array())));
        list.sort_by_key(|p| p.0);
        list.dedup_by_key(|p| p.0);
        // (a frame time that went backwards: a replay seek, a restart)
        if self.last.as_ref().is_some_and(|f| f.time > time + SAME_TIME) {
            self.clear();
        }
        match self.last.as_mut() {
            // the same frame time again (the scene rebuilt, a still drawn again): its transforms replaced
            Some(f) if (f.time - time).abs() <= SAME_TIME => self.spare = std::mem::replace(&mut f.ids, list),
            _ => {
                let dropped = std::mem::replace(&mut self.before, self.last.take());
                self.spare = dropped.map(|f| f.ids).unwrap_or_default();
                self.last = Some(Frame { time, ids: list });
            }
        }
        let span = time - prev_time;
        let Some(before) = self.before.as_ref().filter(|f| span > SAME_TIME && (f.time - prev_time).abs() <= SAME_TIME) else { return false };
        let cur_vp = vp64(cur, aspect, mirror);
        let inv_cur = cur_vp.inverse();
        let prev_vp = vp64(prev, aspect, mirror);
        for (i, it) in items.iter().enumerate() {
            if it.motion_id == 0 {
                continue;
            }
            let Ok(k) = before.ids.binary_search_by_key(&it.motion_id, |p| p.0) else { continue };
            let pm = before.ids[k].1;
            let cm = it.transform.to_cols_array();
            if pm == cm {
                continue;
            }
            let Some(m) = object_motion(&dmat(&pm), &dmat(&cm), span) else { continue };
            self.movers.push(Mover { item: i as u32, reproj: f32_cols(prev_vp * m * inv_cur) });
        }
        true
    }
}

/// The world motion `M_prev * M_cur^-1` of an object whose transform went from `prev` to `cur` in `span` seconds; a part turning
/// faster than [`SPIN_RATE`] keeps its translation only (`T(t_prev - t_cur)`), one that jumped further than [`PAIR_REACH`] is `None`.
pub(crate) fn object_motion(prev: &DMat4, cur: &DMat4, span: f64) -> Option<DMat4> {
    let (tp, tc) = (prev.w_axis.truncate(), cur.w_axis.truncate());
    if tp.distance(tc) > f64::from(PAIR_REACH) {
        return None;
    }
    let rot = |m: &DMat4| DQuat::from_mat3(&glam::DMat3::from_cols(m.x_axis.truncate().normalize_or_zero(), m.y_axis.truncate().normalize_or_zero(), m.z_axis.truncate().normalize_or_zero()));
    let turn = (rot(prev) * rot(cur).inverse()).normalize();
    let angle = 2.0 * turn.w.abs().min(1.0).acos();
    if angle / span.max(SAME_TIME) > SPIN_RATE {
        return Some(DMat4::from_translation(tp - tc));
    }
    Some(*prev * cur.inverse())
}

/// The uv move (`cur - prev`, y down, the blur's convention) of the clip point `ndc` (`(x, y, depth, 1)`) under the reprojection
/// `r`; `None` behind the previous eye. (The shaders' arithmetic, for the tests.)
#[cfg(test)]
pub(crate) fn uv_move(r: &glam::Mat4, ndc: glam::Vec4) -> Option<glam::Vec2> {
    let q = *r * ndc;
    (q.w > 1e-4).then(|| glam::Vec2::new(ndc.x - q.x / q.w, -(ndc.y - q.y / q.w)) * 0.5)
}

#[cfg(test)]
mod tests {
    use super::*;
    use glam::{DVec3, Mat4, Quat, Vec3, Vec4};

    fn cam(pos: Vec3, fwd: Vec3) -> Camera {
        Camera { position: pos, target: pos + fwd * 10.0, up: Vec3::Y, fov_y_radians: 0.9, near: 0.5, far: 700.0 }
    }

    fn item(id: u32, m: Mat4) -> crate::DrawItem {
        crate::DrawItem { motion_id: id, ..crate::DrawItem::new(crate::MeshId::default(), crate::MaterialId::default(), m) }
    }

    /// A car the chase camera follows: its own motion cancels the camera's, so its pixels do not move on the screen; the road
    /// under it moves by the camera's motion.
    #[test]
    fn a_car_the_camera_follows_stands_still_on_the_screen() {
        let (p0, p1) = (Vec3::new(3000.0, 10.0, -4000.0), Vec3::new(3000.0, 10.0, -3999.0));
        let fwd = Vec3::Z;
        let (c0, c1) = (cam(p0 - fwd * 6.0 + Vec3::Y * 2.0, fwd), cam(p1 - fwd * 6.0 + Vec3::Y * 2.0, fwd));
        let mut om = ObjMotion::default();
        om.update(&[item(7, Mat4::from_translation(p0))], 1.0, 0.0, &c0, &c0, 1.6, false);
        assert!(om.update(&[item(7, Mat4::from_translation(p1))], 1.0 + 1.0 / 60.0, 1.0, &c1, &c0, 1.6, false));
        assert_eq!(om.movers.len(), 1);
        let m = om.movers[0];
        assert_eq!(m.item, 0);
        let r = Mat4::from_cols_array(&m.reproj);
        // a point of the car (1 m to its side) on this frame's screen
        let vp = vp64(&c1, 1.6, false);
        let w = (p1 + Vec3::X).as_dvec3().extend(1.0);
        let c = vp * w;
        let ndc = Vec4::new((c.x / c.w) as f32, (c.y / c.w) as f32, (c.z / c.w) as f32, 1.0);
        let own = uv_move(&r, ndc).expect("in front");
        assert!(own.length() < 1e-4, "{own:?}");
        // the camera's motion alone moves the same pixel
        let cam_only = uv_move(&crate::camera::reprojection(&c1, &c0, 1.6, false), ndc).expect("in front");
        assert!(cam_only.length() > 1e-3, "{cam_only:?}");
    }

    /// A wheel turning fast keeps only its hub's translation; a body turning slowly keeps its turn.
    #[test]
    fn a_spinning_wheel_keeps_its_hub_motion_only() {
        let span = 1.0 / 60.0;
        let prev = DMat4::from_rotation_translation(DQuat::from_rotation_x(0.0), DVec3::new(10.0, 0.3, 5.0));
        // 2 rad in a frame: 120 rad/s, a wheel at ~140 km/h
        let cur = DMat4::from_rotation_translation(DQuat::from_rotation_x(2.0), DVec3::new(10.0, 0.3, 5.9));
        let m = object_motion(&prev, &cur, span).expect("near");
        let p = DVec3::new(10.0, 0.6, 5.9);
        assert!((m.transform_point3(p) - (p - DVec3::new(0.0, 0.0, 0.9))).length() < 1e-9);
        // a car body yawing 1 rad/s: the turn is kept (a point 2 m ahead moves sideways)
        let cur = DMat4::from_rotation_translation(DQuat::from_rotation_y(span), DVec3::new(10.0, 0.3, 5.9));
        let m = object_motion(&prev, &cur, span).expect("near");
        let ahead = cur.transform_point3(DVec3::new(0.0, 0.0, 2.0));
        let back = m.transform_point3(ahead);
        assert!((back - prev.transform_point3(DVec3::new(0.0, 0.0, 2.0))).length() < 1e-9);
        // a jump of 20 m is a respawn
        let far = DMat4::from_translation(DVec3::new(30.0, 0.3, 5.0));
        assert!(object_motion(&prev, &far, span).is_none());
    }

    /// The same frame time again keeps the previous one; an object that did not move is no mover; a previous time that was not
    /// drawn here (the first frame, the frame after a cut) has no object motion and says so, so the blur skips that frame.
    #[test]
    fn the_history_follows_the_frame_times() {
        let c = cam(Vec3::new(0.0, 2.0, -6.0), Vec3::Z);
        let at = |z: f32| Mat4::from_rotation_translation(Quat::IDENTITY, Vec3::new(0.0, 0.0, z));
        let mut om = ObjMotion::default();
        // the first frame: nothing drawn before it
        assert!(!om.update(&[item(1, at(0.0)), item(2, at(5.0))], 1.0, 0.5, &c, &c, 1.6, false));
        assert!(om.movers.is_empty());
        assert!(om.update(&[item(1, at(1.0)), item(2, at(5.0))], 2.0, 1.0, &c, &c, 1.6, false));
        assert_eq!(om.movers.len(), 1);
        assert_eq!(om.movers[0].item, 0);
        // the scene rebuilt at the same time: the same movers
        assert!(om.update(&[item(1, at(1.0)), item(2, at(5.0))], 2.0, 1.0, &c, &c, 1.6, false));
        assert_eq!(om.movers.len(), 1);
        // the blur's previous time 2.5 was never drawn here (a cut frame drew no object pass): no object motion, no blur
        assert!(!om.update(&[item(1, at(2.0)), item(2, at(5.0))], 3.0, 2.5, &c, &c, 1.6, false));
        assert!(om.movers.is_empty());
        // the next frame pairs with 3.0 again
        assert!(om.update(&[item(1, at(3.0)), item(2, at(5.0))], 3.5, 3.0, &c, &c, 1.6, false));
        assert_eq!(om.movers.len(), 1);
        // the clock went backwards: no history, no movers
        assert!(!om.update(&[item(1, at(0.0))], 0.5, 0.4, &c, &c, 1.6, false));
        assert!(om.movers.is_empty());
    }
}
