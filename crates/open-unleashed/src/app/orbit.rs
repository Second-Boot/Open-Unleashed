//! ENHANCEMENT E55: the chase cameras turned round the car with the pad's right stick (ISS8-ORBIT, GitHub #8 item 1).
//!
//! **Not in the original.** Its only turn of a race view is the look-around 0x4611C0 of the bumper and driver views 0 / 1 (the
//! look-left / right bits 0x14 / 0x15); the chase and heli updates 0x461E80 / 0x4623D0 (views 2…7) read the look-back bit 0x13
//! alone, so the right stick, which the modern pad layout binds to look left / right (PORT-DEVIATION D44), does nothing there.
//!
//! **Render-only.** The slot builds `self.camera` as always (`camera_pass`); after the frame's slice and draw distance are taken
//! from it, this turns the drawn camera round its aim point (the car, `aim_lift` above `car+0x330`), and the slot's camera is put
//! back before anything else reads it: at the frame's end (`draw_frame`) and at the start of the next scene build. So the slot's
//! own state (its offset, its eye `+0x24`, the roll-over latch's forward row), the sound's listener (a second slot of its own,
//! `audio_listener_pass`), the horn's pan, the sparks' distance, the simulation, a recording, a replay and the network see the
//! camera of the original. The frame's culling and every drawn pass do use the turned camera (what the picture needs); E5 / E4
//! showed the culling feeds no simulation (race goldens identical with a wider view).
//!
//! **The rule for the stick.** An axis of the right stick is the orbit's only while no action but look left / right / forward
//! (inert in views 2…7) reads it through its binding ([`nfs_input::InputState::axis_taken`]): a player who bound the gas or
//! the camera key to it keeps that, and the orbit leaves the axis alone.

use crate::*;
use glam::Vec2;

/// The stick's dead zone, of its travel (radial); the rest of the travel is rescaled to 0…1.
pub(crate) const DEAD_ZONE: f32 = 0.2;
/// The turn at full travel of the X axis: half a turn, the car seen from the front.
pub(crate) const MAX_YAW: f32 = std::f32::consts::PI;
/// The tilt at full travel of the Y axis: up (the stick pushed up) and down, radians.
pub(crate) const MAX_PITCH_UP: f32 = 25.0 * std::f32::consts::PI / 180.0;
pub(crate) const MAX_PITCH_DOWN: f32 = 8.0 * std::f32::consts::PI / 180.0;
/// The time constants (s) of the camera's glide toward the stick's angle while it is held, and back behind the car once it is
/// let go (about 0.5 s to within 5 %).
pub(crate) const FOLLOW_TAU: f32 = 0.06;
pub(crate) const RETURN_TAU: f32 = 0.17;
/// The turned eye stops this far (m) short of a track wall it would pass, and never comes nearer the aim point than
/// [`MIN_REACH`] (m) for it.
pub(crate) const WALL_MARGIN: f32 = 0.3;
pub(crate) const MIN_REACH: f32 = 1.5;
/// A frame time above this (a hitch, a load) counts as this much.
const MAX_DT: f32 = 0.1;
/// Below this (radians) a returning turn is over.
const REST: f32 = 1.0e-4;
/// The actions whose binding may share the right stick with the orbit: none of them is read in views 2…7.
const INERT: [Action; 3] = [Action::LookLeft, Action::LookRight, Action::LookForward];
/// The standard pad record's right stick axes (`gamepad::pad_record`: `lRx`, `lRy`).
const RS_X: u32 = 3;
const RS_Y: u32 = 4;

/// What the orbit keeps between frames.
#[derive(Default)]
pub(crate) struct OrbitState {
    /// the turn now (yaw about the world's up, pitch, radians)
    yaw: f32,
    pitch: f32,
    /// the clock of the last step (the sim clock, s)
    t: Option<f64>,
    /// the slot's own camera while the drawn one is turned
    slot_camera: Option<Camera>,
}

/// A stick (−1…1 a side, SDL's sense: Y grows downward) with the radial dead zone taken off and the rest rescaled to 0…1.
pub(crate) fn dead_zone(x: f32, y: f32) -> (f32, f32) {
    let len = x.hypot(y);
    if len <= DEAD_ZONE {
        return (0.0, 0.0);
    }
    let k = ((len - DEAD_ZONE) / (1.0 - DEAD_ZONE)).min(1.0) / len;
    (x * k, y * k)
}

/// The turn the stick asks for (after [`dead_zone`]): X right a positive yaw (the view turns right, as the stick's look right
/// does in the bumper / driver views: the eye swings round to the car's left), Y up raises the eye.
pub(crate) fn target_angles((x, y): (f32, f32)) -> (f32, f32) {
    let yaw = x.clamp(-1.0, 1.0) * MAX_YAW;
    let up = -y.clamp(-1.0, 1.0);
    (yaw, if up >= 0.0 { up * MAX_PITCH_UP } else { up * MAX_PITCH_DOWN })
}

/// One step of the glide: toward the target at [`FOLLOW_TAU`] while the stick is held, back to 0 at [`RETURN_TAU`] when it is
/// not; a returning turn below [`REST`] ends at exactly 0.
pub(crate) fn step((yaw, pitch): (f32, f32), target: (f32, f32), held: bool, dt: f32) -> (f32, f32) {
    let tau = if held { FOLLOW_TAU } else { RETURN_TAU };
    let k = 1.0 - (-dt.clamp(0.0, MAX_DT) / tau).exp();
    let (target_yaw, target_pitch) = if held { target } else { (0.0, 0.0) };
    let (y, p) = (yaw + (target_yaw - yaw) * k, pitch + (target_pitch - pitch) * k);
    if !held && y.abs() < REST && p.abs() < REST { (0.0, 0.0) } else { (y, p) }
}

/// `cam` turned round its aim point: tilted by `pitch` (positive raises the eye) about the horizontal axis across the view,
/// then by `yaw` about the world's up. The aim point, the up and the lens stay.
pub(crate) fn orbit_camera(cam: &Camera, yaw: f32, pitch: f32) -> Camera {
    let pivot = cam.target;
    let mut off = cam.position - pivot;
    let across = off.cross(Vec3::Y).normalize_or_zero();
    if across != Vec3::ZERO {
        off = Quat::from_axis_angle(across, pitch) * off;
    }
    // a positive angle about +Y moves the eye toward `forward × up`; the world is left-handed and `Camera::view_projection` flips
    // clip x, so on the screen that is the left: the eye swings left round the car and the view turns right
    off = Quat::from_rotation_y(yaw) * off;
    Camera { position: pivot + off, ..*cam }
}

/// The fraction (0…1] of the way from `pivot` to `eye` at which the segment first crosses one of `walls` (in plan, `x` / `z`;
/// a wall is a line of the track's collision edges, the ones the cars hit), the walls the slot's own eye segment
/// `pivot → slot_eye` crosses aside (the original's camera may stand behind one: the turn does not jump in for it); 1 without
/// a crossing.
pub(crate) fn wall_reach<'a>(pivot: Vec3, eye: Vec3, slot_eye: Vec3, walls: impl IntoIterator<Item = &'a nfs_physics::walls::Wall>) -> f32 {
    let cross = |a: Vec2, b: Vec2, w: &nfs_physics::walls::Wall| -> Option<f32> {
        let (r, d) = (b - a, w.b - w.a);
        let denom = r.x * d.y - r.y * d.x;
        if denom.abs() < 1e-8 {
            return None;
        }
        let s = a - w.a;
        let t = (s.y * d.x - s.x * d.y) / denom;
        let u = (s.y * r.x - s.x * r.y) / denom;
        ((0.0..=1.0).contains(&t) && (0.0..=1.0).contains(&u)).then_some(t)
    };
    let xz = |v: Vec3| Vec2::new(v.x, v.z);
    let (p, e, o) = (xz(pivot), xz(eye), xz(slot_eye));
    walls.into_iter().filter(|w| cross(p, o, w).is_none()).filter_map(|w| cross(p, e, w)).fold(1.0, f32::min)
}

/// `eye` (turned round `pivot`) brought in to `reach` of the way there, less [`WALL_MARGIN`], not nearer than [`MIN_REACH`]
/// (nor farther than it was).
pub(crate) fn pulled_in(pivot: Vec3, eye: Vec3, reach: f32) -> Vec3 {
    if reach >= 1.0 {
        return eye;
    }
    let off = eye - pivot;
    let len = off.length();
    if len <= MIN_REACH {
        return eye;
    }
    let want = (reach * len - WALL_MARGIN).clamp(MIN_REACH, len);
    pivot + off * (want / len)
}

/// **TEST GLUE** `NFS_ORBIT_STICK=<x>,<y>[,<until tick>]`: the right stick held at `x`, `y` (−1…1, Y down positive as SDL's)
/// up to the tick given (for ever without one), then let go — a scripted run has no pad. Read by the orbit only.
fn glue_stick(tick: u64) -> Option<(f32, f32)> {
    let v = nfs_game::config::cfg().nfs_orbit_stick.as_str()?;
    let n: Vec<f32> = v.split(',').filter_map(|s| s.trim().parse().ok()).collect();
    match n.as_slice() {
        [x, y] => Some((*x, *y)),
        [x, y, until] => Some(if (tick as f32) < *until { (*x, *y) } else { (0.0, 0.0) }),
        _ => None,
    }
}

impl App {
    /// The right stick as the orbit reads it (−1…1 an axis, SDL's sense), each axis 0 while an action other than looking
    /// around reads it through its binding; `None` without a standard pad (or the test glue).
    fn orbit_stick(&self) -> Option<(f32, f32)> {
        let (device, (x, y)) = match glue_stick(self.tick) {
            Some(s) => (0, s),
            None => {
                let (d, r) = self.input.standard_pad()?;
                let unit = |v: i32| ((v - 0x8000) as f32 / 32767.0).clamp(-1.0, 1.0);
                (d, (unit(r.axes[RS_X as usize]), unit(r.axes[RS_Y as usize])))
            }
        };
        let free = |axis: u32, v: f32| if self.input.axis_taken(device, axis, &INERT) { 0.0 } else { v };
        Some((free(RS_X, x), free(RS_Y, y)))
    }

    /// ENHANCEMENT E55: the frame's turn of the drawn camera, after the slot built it and the frame's slice and draw distance
    /// were taken from it (`rebuild_scene`). `view` is the slot's view, `rear_view` the look-back. Level 0 (and anywhere the
    /// orbit does not apply) returns before touching anything but its own state.
    pub(crate) fn orbit_frame(&mut self, view: u16, rear_view: bool, alpha: f32) {
        let applies = self.enh.is_on(nfs_renderer::E55)
            && self.vehicle.is_some()
            && !self.paused
            && !self.photo.active
            && !self.playback_running()
            && !rear_view
            && self.cam.flip_side.is_none()
            && nfs_game::camera::view::is_chase(view)
            && nfs_game::camera::view::is_chase(self.camera_view());
        if !applies {
            self.orbit = orbit::OrbitState::default();
            return;
        }
        let t = (self.tick as f64 + alpha as f64) / 64.0;
        let dt = self.orbit.t.map_or(0.0, |p| (t - p).max(0.0) as f32);
        self.orbit.t = Some(t);
        let stick = dead_zone_of(self.orbit_stick());
        let held = stick != (0.0, 0.0);
        let (yaw, pitch) = step((self.orbit.yaw, self.orbit.pitch), target_angles(stick), held, dt);
        (self.orbit.yaw, self.orbit.pitch) = (yaw, pitch);
        if yaw == 0.0 && pitch == 0.0 {
            return;
        }
        // the `MIRROR` race option draws the world mirrored: the turn's sense too, so the stick's right stays the screen's right
        let turned = orbit_camera(&self.camera, if self.mirror { -yaw } else { yaw }, pitch);
        // a track wall between the car and the turned eye: the eye comes in in front of it (a read of the world, nothing kept)
        let eye = match self.world.as_ref() {
            Some(w) => {
                let (p, e) = (turned.target, turned.position);
                let walls = w.walls.walls();
                let near = w.tree.query_segment((p.x, p.z), (e.x, e.z)).filter_map(|i| match i {
                    nfs_physics::track_tree::TreeItem::Wall(k) => walls.get(k),
                    _ => None,
                });
                pulled_in(p, e, wall_reach(p, e, self.camera.position, near))
            }
            None => turned.position,
        };
        tracing::trace!(tick = self.tick, yaw, pitch, "camera turned (ENHANCEMENT E55)");
        self.orbit.slot_camera = Some(self.camera);
        self.camera = Camera { position: eye, ..turned };
    }

    /// ENHANCEMENT E55: the slot's own camera back in `self.camera` (the frame's end, the next scene build's start).
    pub(crate) fn orbit_restore(&mut self) {
        if let Some(c) = self.orbit.slot_camera.take() {
            self.camera = Camera { position: c.position, target: c.target, up: c.up, ..self.camera };
        }
    }
}

fn dead_zone_of(s: Option<(f32, f32)>) -> (f32, f32) {
    s.map_or((0.0, 0.0), |(x, y)| dead_zone(x, y))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_dead_zone_is_radial_and_rescales() {
        assert_eq!(dead_zone(0.0, 0.0), (0.0, 0.0));
        assert_eq!(dead_zone(0.19, 0.0), (0.0, 0.0));
        assert_eq!(dead_zone(0.12, -0.12), (0.0, 0.0), "0.17 off centre");
        let (x, y) = dead_zone(1.0, 0.0);
        assert!((x - 1.0).abs() < 1e-6 && y == 0.0, "full travel stays full");
        let (x, _) = dead_zone(0.6, 0.0);
        assert!((x - 0.5).abs() < 1e-6, "half of the live travel: {x}");
        // a diagonal keeps its direction and never exceeds 1
        let (x, y) = dead_zone(1.0, 1.0);
        assert!((x - y).abs() < 1e-6 && x.hypot(y) <= 1.0 + 1e-6);
    }

    #[test]
    fn the_targets_stay_within_the_limits() {
        assert_eq!(target_angles((0.0, 0.0)), (0.0, 0.0));
        let (yaw, _) = target_angles((1.0, 0.0));
        assert!((yaw - MAX_YAW).abs() < 1e-6);
        let (yaw, _) = target_angles((-3.0, 0.0));
        assert!((yaw + MAX_YAW).abs() < 1e-6, "clamped");
        // up (SDL's −Y) raises by at most 25°, down lowers by at most 8°
        assert!((target_angles((0.0, -1.0)).1 - MAX_PITCH_UP).abs() < 1e-6);
        assert!((target_angles((0.0, 1.0)).1 + MAX_PITCH_DOWN).abs() < 1e-6);
        assert!((target_angles((0.0, 5.0)).1 + MAX_PITCH_DOWN).abs() < 1e-6);
    }

    #[test]
    fn the_camera_follows_the_stick_and_eases_back_when_let_go() {
        let dt = 1.0 / 60.0;
        let target = target_angles((1.0, -1.0));
        let mut a = (0.0, 0.0);
        for _ in 0..30 {
            a = step(a, target, true, dt);
        }
        assert!((a.0 - target.0).abs() < 0.01 * MAX_YAW && (a.1 - target.1).abs() < 0.01, "held half a second: {a:?}");
        // let go: still on the way after a tenth of a second, back within 5 % after half a second, exactly 0 soon after
        let mut b = a;
        for _ in 0..6 {
            b = step(b, target, false, dt);
        }
        assert!(b.0 > 0.3 * target.0 && b.0 < target.0, "a glide, not a snap: {b:?}");
        for _ in 6..30 {
            b = step(b, target, false, dt);
        }
        assert!(b.0 < 0.06 * target.0, "half a second: {b:?}");
        for _ in 30..240 {
            b = step(b, target, false, dt);
        }
        assert_eq!(b, (0.0, 0.0));
        // a frame-rate independent glide: 120 fps for a second ends where 30 fps does
        let (mut f, mut s) = ((0.0, 0.0), (0.0, 0.0));
        for _ in 0..120 {
            f = step(f, target, true, 1.0 / 120.0);
        }
        for _ in 0..30 {
            s = step(s, target, true, 1.0 / 30.0);
        }
        assert!((f.0 - s.0).abs() < 1e-3 && (f.1 - s.1).abs() < 1e-3);
        // a long hitch counts as 0.1 s, never overshoots
        let h = step((0.0, 0.0), target, true, 5.0);
        assert!(h.0 > 0.0 && h.0 <= target.0);
    }

    #[test]
    fn a_wall_brings_the_turned_eye_in() {
        let wall = |a: (f32, f32), b: (f32, f32)| nfs_physics::walls::Wall { a: Vec2::new(a.0, a.1), b: Vec2::new(b.0, b.1), y_mid: 0.0, y_lo: 0.0, y_hi: 0.0, ya: 0.0, yb: 0.0, class: 0 };
        let pivot = Vec3::new(0.0, 1.3, 0.0);
        let slot_eye = Vec3::new(0.0, 2.0, -5.0);
        // a wall across x = 3 between the car and an eye turned to x = 5: crossed at 3/5 of the way
        let side = [wall((3.0, -10.0), (3.0, 10.0))];
        let eye = Vec3::new(5.0, 2.0, 0.0);
        let r = wall_reach(pivot, eye, slot_eye, &side);
        assert!((r - 0.6).abs() < 1e-5, "{r}");
        let e = pulled_in(pivot, eye, r);
        assert!(((e - pivot).length() - ((eye - pivot).length() * 0.6 - WALL_MARGIN)).abs() < 1e-4);
        assert!(e.x < 3.0, "in front of the wall");
        // no wall, or one the slot's own eye is behind too: the eye stays
        assert_eq!(wall_reach(pivot, eye, slot_eye, &[]), 1.0);
        let behind = [wall((-10.0, -3.0), (10.0, -3.0)), wall((-10.0, 3.0), (10.0, 3.0))];
        assert_eq!(wall_reach(pivot, Vec3::new(1.0, 2.0, -5.0), slot_eye, &behind[..1]), 1.0, "the slot's eye crosses it too");
        assert_eq!(pulled_in(pivot, eye, 1.0), eye);
        // a wall right at the car: not nearer than the minimum
        let close = [wall((0.5, -10.0), (0.5, 10.0))];
        let r = wall_reach(pivot, eye, slot_eye, &close);
        assert!(((pulled_in(pivot, eye, r) - pivot).length() - MIN_REACH).abs() < 1e-4);
    }

    #[test]
    fn the_orbit_turns_round_the_aim_point() {
        let cam = Camera { position: Vec3::new(0.0, 2.0, -5.0), target: Vec3::new(0.0, 1.3, 0.0), up: Vec3::Y, ..Camera::default() };
        let same = orbit_camera(&cam, 0.0, 0.0);
        assert!((same.position - cam.position).length() < 1e-6);
        let r = (cam.position - cam.target).length();
        for (yaw, pitch) in [(0.5, 0.0), (MAX_YAW, 0.0), (-1.0, MAX_PITCH_UP), (2.0, -MAX_PITCH_DOWN)] {
            let o = orbit_camera(&cam, yaw, pitch);
            assert_eq!(o.target, cam.target, "the aim point stays");
            assert_eq!(o.up, cam.up);
            assert!(((o.position - o.target).length() - r).abs() < 1e-4, "the distance stays");
        }
        // half a turn: the eye ahead of the car at the same height
        let o = orbit_camera(&cam, MAX_YAW, 0.0);
        assert!((o.position - Vec3::new(0.0, 2.0, 5.0)).length() < 1e-4, "{:?}", o.position);
        // a small positive yaw moves the eye toward `forward × up` (the screen's left: the world is left-handed, the clip x flipped)
        let f = (cam.target - cam.position).normalize();
        let side = f.cross(cam.up).normalize();
        assert!((orbit_camera(&cam, 0.1, 0.0).position - cam.position).dot(side) > 0.0);
        // pitch up raises the eye, down lowers it
        assert!(orbit_camera(&cam, 0.0, MAX_PITCH_UP).position.y > cam.position.y);
        assert!(orbit_camera(&cam, 0.0, -MAX_PITCH_DOWN).position.y < cam.position.y);
    }
}
