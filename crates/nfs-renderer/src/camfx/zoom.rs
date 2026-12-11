//! ENHANCEMENT E27 level 3, the radial style: Need for Speed: Underground 2's motion blur (its exe's fcn.005cc470 for the
//! parameters, fcn.005c5c10 for the smear, run twice, the second time at 4x the offsets, then blended over the scene by a
//! weight that grows with the speed). Not the Porsche original's (it has none): an enhancement like the depth-based style.
//! The whole image is smeared toward the camera's motion projected into clip space; it reads no depth and needs no mask:
//! the car, near the zoom's centre, moves little.

use crate::Camera;
use crate::gfx::{self, Fullscreen, PostCtx, RtImage, RtSpec, UniformBuf};
use crate::gpu::HDR_FORMAT;
use crate::wgsl;
use glam::{Vec3, Vec4};

/// fcn.005cc470: the weight is 0 below `[0x7ff7b0]` 25 m/s and reaches its cap at `[0x7ff7b4]` 125 m/s
const SPEED_MIN: f32 = 25.0;
const SPEED_MAX: f32 = 125.0;
/// `[0x7ff7b8]`: the blend weight's cap
const WEIGHT_CAP: f32 = 0.65;
/// `[0x7ff7bc]` x `[0x78a0ec]`: the offsets' scale
const OFFSET_SCALE: f32 = 0.006_25 * 1.2;
/// `[0x7845a0]`: at or below this camera speed (m/s) every offset is 0
const STANDSTILL: f32 = 1e-5;
/// the second smear pass's offsets over the first's
const SECOND_PASS: f32 = 4.0;
/// `[0x784548]`: a weight below one byte step draws nothing
const MIN_WEIGHT: f32 = 1.0 / 255.0;

/// The smear's blend weight and its four offsets (left, top, right, bottom of the sampled rectangle per tap step).
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct Zoom {
    pub a: f32,
    pub offs: [f32; 4],
}

/// fcn.005cc470 for a camera `cam` moving at `vel` (world m/s), `aspect` of the view, `mirror` = the race's mirrored view.
/// U2's nitrous ramp (`[0x870900]`, which raises the weight and the offsets) has no counterpart here: 0. `None` = no pass.
pub(crate) fn zoom_params(cam: &Camera, vel: Vec3, aspect: f32, mirror: bool) -> Option<Zoom> {
    let speed = vel.length();
    let t = ((speed - SPEED_MIN) / (SPEED_MAX - SPEED_MIN)).clamp(0.0, 1.0);
    let a = t.min(WEIGHT_CAP);
    if a < MIN_WEIGHT {
        return None;
    }
    // U2's byte blend factor (`ftol(a * 255)`)
    let a = (a * 255.0).floor() / 255.0;
    if speed <= STANDSTILL {
        return Some(Zoom { a, offs: [0.0; 4] });
    }
    // the camera's axes as the screen shows them: x to the right of the picture (the left-handed world's clip flip, undone by
    // the mirror option), y up, z forward
    let f = (cam.target - cam.position).normalize_or_zero();
    let s = f.cross(cam.up).normalize_or_zero();
    let right = if mirror { s } else { -s };
    let up = s.cross(f);
    let tan_half = (0.5 * cam.fov_y_radians).tan().max(0.01);
    let k = if cam.far > cam.near { cam.far / (cam.far - cam.near) } else { 1.0 };
    let (vr, vu, vf) = (vel.dot(right), vel.dot(up), vel.dot(f));
    // the velocity through the projection, normalised by its 4-D length (fcn.0043d010)
    let v = Vec4::new(vr / (aspect.max(0.1) * tan_half), vu / tan_half, vf * k, vf);
    let len = v.length();
    let (ax, ay, az) = if len > 0.0 { (v.x / len, v.y / len, v.z / len) } else { (1.0, 0.0, 0.0) };
    let o = a * OFFSET_SCALE;
    Some(Zoom { a, offs: [(ax + az) * o, (ay + az) * o, (ax - az) * o, (ay - az) * o] })
}

#[repr(C)]
#[derive(Clone, Copy, bytemuck::Pod, bytemuck::Zeroable)]
struct ZoomUniform {
    o: [f32; 4],
    /// the blend weight (the second pass)
    p: [f32; 4],
}

const ZOOM_WGSL: &str = include_str!("zoom.wgsl");

pub(crate) fn zoom_source() -> String {
    wgsl::compose(&[wgsl::FULLSCREEN_VS_UV, ZOOM_WGSL])
}

pub(crate) struct ZoomBlur {
    first: wgpu::RenderPipeline,
    second: wgpu::RenderPipeline,
    u: [(UniformBuf<ZoomUniform>, wgpu::BindGroup); 2],
    /// the first pass's image
    mid: Option<RtImage>,
}

impl ZoomBlur {
    pub fn new(device: &wgpu::Device, layout: &wgpu::BindGroupLayout) -> Self {
        let u_layout = gfx::bgl(device, "radial blur", &[gfx::bgl_uniform(0, wgpu::ShaderStages::FRAGMENT)]);
        let ub = || {
            let b = UniformBuf::new(device, "radial blur");
            let bg = gfx::buffer_bg(device, "radial blur", &u_layout, &b.buf);
            (b, bg)
        };
        let module = gfx::wgsl_module(device, "radial blur", &zoom_source());
        let pl1 = gfx::pipeline_layout(device, "radial blur", &[layout, &u_layout]);
        let pl2 = gfx::pipeline_layout(device, "radial blur mix", &[layout, &u_layout, layout]);
        let first = Fullscreen::new("radial blur", &pl1, &module).build(device, &[gfx::target(HDR_FORMAT, None)]);
        let second = Fullscreen::new("radial blur mix", &pl2, &module).fs("fs_mix").build(device, &[gfx::target(HDR_FORMAT, None)]);
        Self { first, second, u: [ub(), ub()], mid: None }
    }

    /// Smear `src` (its bind group `src_bg`, `cx.size`) by `z` into `out`.
    pub fn run(&mut self, cx: &mut PostCtx, src_bg: &wgpu::BindGroup, z: &Zoom, out: &wgpu::TextureView) {
        let (w, h) = cx.size;
        let mid = RtImage::ensure(&mut self.mid, cx.device, RtSpec { label: "radial blur image", layout: cx.layout, sampler: cx.sampler, size: (w, h), format: HDR_FORMAT, usage: gfx::RT_USAGE });
        let o2 = z.offs.map(|v| v * SECOND_PASS);
        self.u[0].0.write(cx.belt, cx.encoder, &ZoomUniform { o: z.offs, p: [0.0; 4] });
        self.u[1].0.write(cx.belt, cx.encoder, &ZoomUniform { o: o2, p: [z.a, 0.0, 0.0, 0.0] });
        gfx::fullscreen_pass(cx.encoder, "radial blur", "motion blur", &mid.view, gfx::load_or_clear(false), &self.first, &[src_bg, &self.u[0].1]);
        gfx::fullscreen_pass(cx.encoder, "radial blur mix", "motion blur", out, gfx::load_or_clear(false), &self.second, &[&mid.bg, &self.u[1].1, src_bg]);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn cam() -> Camera {
        Camera { position: Vec3::new(100.0, 2.0, 100.0), target: Vec3::new(100.0, 2.0, 110.0), up: Vec3::Y, fov_y_radians: 0.9, near: 0.5, far: 700.0 }
    }

    #[test]
    fn the_weight_ramps_with_the_speed_and_is_capped() {
        let c = cam();
        assert!(zoom_params(&c, Vec3::Z * 25.0, 1.6, false).is_none());
        let half = zoom_params(&c, Vec3::Z * 75.0, 1.6, false).unwrap();
        assert!((half.a - 127.0 / 255.0).abs() < 1e-6, "{half:?}");
        let fast = zoom_params(&c, Vec3::Z * 200.0, 1.6, false).unwrap();
        assert!((fast.a - 165.0 / 255.0).abs() < 1e-6, "{fast:?}");
        // straight ahead: a symmetric zoom (the rectangle grows on both sides, no shift)
        assert!((fast.offs[0] + fast.offs[2]).abs() < 1e-7 && fast.offs[0] > 0.0, "{fast:?}");
        assert!((fast.offs[1] + fast.offs[3]).abs() < 1e-7, "{fast:?}");
    }
}
