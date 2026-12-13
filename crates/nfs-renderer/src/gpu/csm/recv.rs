//! ENHANCEMENT E9 (E9-RECV, picture identical): which casters of a cascade can change a pixel. A cascade's box is the square round
//! the sphere of its view slice, so in light space it holds far more than the slice itself (the corners behind and beside the
//! camera); a caster whose silhouette lies wholly outside the region the cascade is READ from writes texels nothing samples.
//!
//! The readers of cascade `c`: the receivers whose view depth picks it (`shader.wgsl` `csm_cascade`, from cascade `c - 1`'s end) or
//! blends into it (`csm_split`, from [`crate::classes::CASCADE_BLEND_START`] of cascade `c - 1`'s end) up to its own end; every
//! such fragment lies in the view frustum between those depths. In light space (an orthographic projection) that region is the
//! convex hull of the slice's eight corners; widened by [`VIEW_SLACK`] (a particle's light reads the map at its centre, which may be
//! off the screen while its sprite is on it: the covered boxes' `COVER_VIEW_SLACK`) and by [`TAP_TEXELS`] of the cascade's texels
//! (the normal offset, the kernel's taps and their bilinear footprint). E51's car-sun compute reads the map round each measured car
//! (`gpu/carsun.rs`: rings to [`carsun::RINGS`]' last, the body's grid), wherever the car is: those discs are readers too. A caster's
//! sphere projects to a disc of its radius; it is kept when the disc touches the widened hull or a car's disc.
//!
//! Removing a caster no reader samples changes no compare any shader makes, so the map reads the same everywhere it is read.

use super::super::carsun;
use super::*;

/// How far outside the view volume (m) a reader may sample the map (a particle's centre off the screen, see the module doc).
pub(super) const VIEW_SLACK: f32 = 30.0;
/// How many of a cascade's texels round a receiver its lookup may read: the normal offset (up to 2.2), the corners' 1 and the
/// bilinear compare's footprint, with room for the moon's disc (ENHANCEMENT E50: `MOON_SOFT` texels round the point, culled since
/// E50-PERF) and the focus kernel (not culled).
pub(super) const TAP_TEXELS: f32 = 8.0;
/// Room round a measured car (m) beyond its body's reach and its outer ring: the ring's height and the tap spacing.
const CAR_SLACK: f32 = carsun::RING_HEIGHT + 2.0 * carsun::TAP_SPACING + 1.0;

/// One cascade's readers in its light space (x, y on the light's axes).
pub(super) struct Readers {
    /// the widened view slice's hull, counter-clockwise, and the width it is widened by (m)
    hull: Vec<[f32; 2]>,
    margin: f32,
    /// the measured cars: light-space centre and reach (m)
    cars: Vec<([f32; 2], f32)>,
}

impl Readers {
    /// The readers of each cascade of the frame: `camera` / `aspect` the view the cascades were fitted to, `axes` the light's.
    pub(super) fn of(cascades: &[Cascade], camera: &Camera, aspect: f32, axes: (Vec3, Vec3), cars: &[([f32; 3], f32)]) -> Vec<Readers> {
        let (ax, ay) = axes;
        let f = (camera.target - camera.position).normalize();
        let s = f.cross(camera.up).normalize();
        let u = s.cross(f);
        let ty = (camera.fov_y_radians * 0.5).tan();
        let tx = ty * aspect;
        let at = |z: f32| -> [[f32; 2]; 4] {
            let c = camera.position + f * z;
            [(1.0, 1.0), (-1.0, 1.0), (1.0, -1.0), (-1.0, -1.0)].map(|(a, b)| {
                let p = c + s * (a * tx * z) + u * (b * ty * z);
                [ax.dot(p), ay.dot(p)]
            })
        };
        let cars: Vec<([f32; 2], f32)> = cars.iter().map(|&(p, r)| { let p = Vec3::from(p); ([ax.dot(p), ay.dot(p)], r + carsun::RINGS[carsun::RINGS.len() - 1] + CAR_SLACK) }).collect();
        let mut prev_end = 0.0f32;
        cascades
            .iter()
            .map(|c| {
                // read from the blend band of the previous cascade on (the first from the eye), up to its own end
                let near = prev_end * crate::classes::CASCADE_BLEND_START;
                prev_end = c.split;
                let far = c.split.min(camera.far);
                let mut pts: Vec<[f32; 2]> = at(near).into_iter().chain(at(far)).collect();
                Readers { hull: hull(&mut pts), margin: VIEW_SLACK + TAP_TEXELS * c.texel, cars: cars.clone() }
            })
            .collect()
    }

    /// Whether a caster at light-space `(x, y)` with radius `r` can be read in this cascade.
    pub(super) fn reads(&self, x: f32, y: f32, r: f32) -> bool {
        let reach = r + self.margin;
        if self.cars.iter().any(|&([cx, cy], cr)| (cx - x).powi(2) + (cy - y).powi(2) <= (cr + reach).powi(2)) {
            return true;
        }
        dist_to_hull(&self.hull, x, y) <= reach
    }
}

/// The convex hull of `pts` (Andrew's monotone chain), counter-clockwise; `pts` is sorted in place.
fn hull(pts: &mut [[f32; 2]]) -> Vec<[f32; 2]> {
    pts.sort_by(|a, b| a[0].total_cmp(&b[0]).then(a[1].total_cmp(&b[1])));
    let cross = |o: [f32; 2], a: [f32; 2], b: [f32; 2]| (a[0] - o[0]) * (b[1] - o[1]) - (a[1] - o[1]) * (b[0] - o[0]);
    let mut h: Vec<[f32; 2]> = Vec::with_capacity(2 * pts.len());
    for pass in 0..2 {
        let start = h.len();
        let it: Box<dyn Iterator<Item = &[f32; 2]>> = if pass == 0 { Box::new(pts.iter()) } else { Box::new(pts.iter().rev()) };
        for &p in it {
            while h.len() >= start + 2 && cross(h[h.len() - 2], h[h.len() - 1], p) <= 0.0 {
                h.pop();
            }
            h.push(p);
        }
        h.pop();
    }
    h
}

/// The distance from `(x, y)` to a convex counter-clockwise polygon (0 inside); a degenerate hull (a point, a segment) works too.
fn dist_to_hull(h: &[[f32; 2]], x: f32, y: f32) -> f32 {
    if h.is_empty() {
        return f32::INFINITY;
    }
    let n = h.len();
    let mut inside = n >= 3;
    let mut best = f32::INFINITY;
    for i in 0..n {
        let (a, b) = (h[i], h[(i + 1) % n]);
        let (ex, ey) = (b[0] - a[0], b[1] - a[1]);
        let (px, py) = (x - a[0], y - a[1]);
        if ex * py - ey * px < 0.0 {
            inside = false;
        }
        let len2 = ex * ex + ey * ey;
        let t = if len2 > 0.0 { ((px * ex + py * ey) / len2).clamp(0.0, 1.0) } else { 0.0 };
        best = best.min(((px - t * ex).powi(2) + (py - t * ey).powi(2)).sqrt());
    }
    if inside { 0.0 } else { best }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn hull_and_distance() {
        let mut pts = vec![[0.0, 0.0], [2.0, 0.0], [2.0, 2.0], [0.0, 2.0], [1.0, 1.0], [1.0, 0.0]];
        let h = hull(&mut pts);
        assert_eq!(h.len(), 4);
        assert_eq!(dist_to_hull(&h, 1.0, 1.0), 0.0);
        assert!((dist_to_hull(&h, 5.0, 1.0) - 3.0).abs() < 1e-5);
        assert!((dist_to_hull(&h, 3.0, 3.0) - 2f32.sqrt()).abs() < 1e-5);
    }

    /// Every point of the view slice a receiver of the cascade can stand at is read by it: sampled points of the frustum between the
    /// slice's depths, and casters just outside the margin are not.
    #[test]
    fn the_slice_is_read_and_far_corners_are_not() {
        let cam = Camera { position: Vec3::new(10.0, 2.0, -5.0), target: Vec3::new(40.0, 0.0, 30.0), up: Vec3::Y, fov_y_radians: 50f32.to_radians(), near: 0.3, far: 700.0 };
        let dir = Vec3::new(0.3, -0.8, 0.4).normalize();
        let cs = fit(&cam, 1.6, dir, &[25.0, 80.0, 220.0, 520.0], 2048, 120.0);
        let (ax, ay) = light_axes(dir);
        let rd = Readers::of(&cs, &cam, 1.6, (ax, ay), &[]);
        let f = (cam.target - cam.position).normalize();
        let s = f.cross(cam.up).normalize();
        let u = s.cross(f);
        let ty = (cam.fov_y_radians * 0.5).tan();
        let mut prev = 0.0;
        for (c, r) in cs.iter().zip(&rd) {
            for i in 0..=8 {
                let z = prev * crate::classes::CASCADE_BLEND_START + (c.split - prev * crate::classes::CASCADE_BLEND_START) * i as f32 / 8.0;
                for (a, b) in [(1.0, 1.0), (-1.0, 0.5), (0.0, -1.0), (0.3, 0.2)] {
                    let p = cam.position + f * z + s * (a * ty * 1.6 * z) + u * (b * ty * z);
                    assert!(r.reads(ax.dot(p), ay.dot(p), 0.0), "cascade end {} depth {z}", c.split);
                }
            }
            prev = c.split;
        }
        // a caster 100 m ahead and 400 m to the side is inside the far cascade's box (the square round its slice's sphere) but read
        // by none
        let p = cam.position + f * 100.0 + s * 400.0;
        let k = Caster { idx: 0, centre: p, radius: 1.0, car: false, shape: MeshShape::default() };
        assert!(cs[3].reaches((ax, ay, dir), &k));
        assert!(!rd[3].reads(ax.dot(p), ay.dot(p), 1.0));
        // unless a measured car stands there
        let rc = Readers::of(&cs, &cam, 1.6, (ax, ay), &[(p.to_array(), 3.0)]);
        assert!(rc[3].reads(ax.dot(p), ay.dot(p), 1.0));
    }
}
