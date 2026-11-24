//! ENHANCEMENT E13 — light shafts (god rays): a screen-space radial blur of the sky mask toward the
//! sun's screen position (GPU Gems 3 ch. 13), added into the float scene before the tone map.
//!
//! The mask is the 3D pass's depth: a pixel at the far value is sky (the sky stage draws without a
//! depth test or write). Along the ray from a pixel to the sun every tap that lands on sky adds
//! light by how close it is to the sun, so a ray appears only where the sky is open between the
//! pixel and the sun — through the trees, past a cliff, at a tunnel mouth — and a hill that hides
//! the sun lets none through. The pass is additive over the whole frame, sky included: the sky takes
//! light only in proportion to what stands between it and the sun, so the beams show in the air.

use crate::gfx::{self, Keyed, OverScene, PostTarget, RaysLabels, RaysPipes, UniformBuf, Variants};
use crate::wgsl::{self, DepthKind};

/// The sun's screen position and strength for the pass (`Scene::shafts`).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Shafts {
    /// the sun's point in the pass's image, 0..1, y down (it may lie outside: the sun off the screen)
    pub uv: [f32; 2],
    /// 0..1: the app's fade (the sun's distance beyond the screen edge)
    pub strength: f32,
    /// the light's colour (display-referred values, 0..1)
    pub tint: [f32; 3],
}

#[repr(C)]
#[derive(Clone, Copy, bytemuck::Pod, bytemuck::Zeroable)]
struct Uniform {
    sun: [f32; 2],
    strength: f32,
    near: f32,
    /// rgb = tint, w = the pass's far plane
    tint: [f32; 4],
    /// x = the rays image's scale ([`rays_div`]: full-size pixels per rays texel in each direction), yz = the full size, w = the
    /// depth of the 1.5 m cut ([`cut_depth`]; the folded composite's, E13-RESOLVE)
    scale: [f32; 4],
}

const WGSL: &str = include_str!("shafts.wgsl");

/// The pass's shader for a depth `kind`.
pub(crate) fn source(kind: DepthKind) -> String {
    wgsl::compose_scene_depth(kind, &[WGSL])
}

type Pipes = RaysPipes;

const LABELS_HALF: RaysLabels = RaysLabels { rays_pass: "light shafts (rays, half size)", rays_prof: "light shafts rays (half)", comp_pass: "light shafts (composite)", comp_prof: "light shafts composite" };
const LABELS_QUARTER: RaysLabels = RaysLabels { rays_pass: "light shafts (rays, quarter size)", rays_prof: "light shafts rays (quarter)", comp_pass: "light shafts (composite)", comp_prof: "light shafts composite" };

/// ENHANCEMENT E13 (PERF, E13-QUARTER): the 3D frame's pixel count from which the rays are computed at quarter size
/// ([`PostTarget::QUARTER`], a sixteenth of the pixels) instead of half size: 2560 x 1440. The rays pass's cost is per rays
/// texel (40 depth loads each), so the rule is by pixel count, not by height: an ultrawide 3440 x 1440 or a 2560 x 1600
/// window counts as large, and E3's render scale (the 3D frame's own size) moves a frame below it. At and above it a
/// quarter-size texel spans at most ~1/360 of the frame's height (no coarser than a half-size texel of a 1280 x 720 frame);
/// below it (1920 x 1080 and smaller windows) the half size is kept, so small windows never lose detail.
pub(crate) const QUARTER_FROM_PIXELS: u64 = 2560 * 1440;

/// The rays image's scale for a 3D frame of `size`: [`PostTarget::QUARTER`] from [`QUARTER_FROM_PIXELS`] on, else
/// [`PostTarget::HALF`].
pub(crate) fn rays_div(size: (u32, u32)) -> u32 {
    if size.0 as u64 * size.1 as u64 >= QUARTER_FROM_PIXELS { PostTarget::QUARTER } else { PostTarget::HALF }
}

/// The composite's cut-off: the pixels (samples, folded) nearer to the eye than this (m) take no ray: the cockpit's panels and
/// pillars (`fs_comp`'s `z < 1.5`).
const CUT_M: f32 = 1.5;

/// E13-RESOLVE: the depth image value of a point [`CUT_M`] from the eye for the planes `near` / `far`: the inverse of WGSL's
/// `linear_z` (`near * far / (far - d * (far - near))`), so `linear_z(d) < CUT_M` exactly when `d < cut_depth(..)` (the function
/// rises with `d`): the folded composite's triangle at this depth under a less-equal test lights the samples the old test did.
fn cut_depth(near: f32, far: f32) -> f32 {
    far * (1.0 - near / CUT_M) / (far - near)
}

/// What [`ShaftsPass`]'s bind groups are made of: the pipelines' key, the depth, the rays image.
type ShaftsBgKey = ((DepthKind, u32), wgpu::TextureView, wgpu::TextureView);

/// The pipelines (one per sample count of the target, built when first needed), the half-size image and the uniform.
pub(crate) struct ShaftsPass {
    device: wgpu::Device,
    format: wgpu::TextureFormat,
    ubuf: UniformBuf<Uniform>,
    sampler: wgpu::Sampler,
    pipes: Variants<(DepthKind, u32), Pipes>,
    /// the rays' and the composite's bind groups, kept while the pipelines, the depth and the rays image hold
    bgs: Keyed<ShaftsBgKey, (wgpu::BindGroup, wgpu::BindGroup)>,
    /// the rays image of the last full size (half or quarter size, [`rays_div`])
    image: Option<PostTarget>,
    /// E13-RESOLVE, the folded composite: its layout (the uniform, the rays image and its sampler; no depth), its pipelines per
    /// sample count of the lens flare's pass, its bind group (kept while the rays image holds)
    fold_bgl: wgpu::BindGroupLayout,
    fold_pipes: Variants<u32, wgpu::RenderPipeline>,
    fold_bg: Keyed<wgpu::TextureView, wgpu::BindGroup>,
    /// E13-RESOLVE, the mask of a multisampled depth ([`MASK_FORMAT`], full size, [`Mask`]): its pipelines per mode and their layout
    /// (built when first needed), the image of the last size, the mask pass's bind group (kept while the depth and the image hold),
    /// the composite over it per sample count of its target (the rays' and the composite's bind groups over it: `bgs`)
    mask_pipes: Variants<Mask, wgpu::RenderPipeline>,
    mask_bgl: Option<wgpu::BindGroupLayout>,
    mask: Option<PostTarget>,
    mask_bg: Keyed<(wgpu::TextureView, wgpu::TextureView), wgpu::BindGroup>,
    mask_comp: Variants<u32, wgpu::RenderPipeline>,
}

/// E13-RESOLVE: the mask's format (`shafts_mask.wgsl`): 1.0 where the depth is the sky's, 0.5 where it is nearer than 1.5 m to the
/// eye (the composite's cut), else 0. Read by the rays and the composite as a [`DepthKind::Soft`] image: 1.0 passes the rays'
/// `>= 0.99999` sky test and nothing else does, so each tap gets the same sky bit as from the depth itself, from a quarter of the
/// bytes of an `R32Float` image and a sixteenth of the 4x multisampled depth's.
const MASK_FORMAT: wgpu::TextureFormat = wgpu::TextureFormat::R8Unorm;

/// E13-RESOLVE: which depth the mask is made from (the one the pass read before, so the picture is the same).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub(crate) enum Mask {
    /// sample 0 of the multisampled depth (`DepthKind::Multi`: the lens flare after the shafts on a multisampled frame, or a
    /// frame without the split pass)
    Sample0,
    /// the nearest sample, as the second depth conversion took it (`soft.wgsl` `fs_ms`); that conversion is then not run
    Nearest,
}

const MASK_WGSL: &str = include_str!("shafts_mask.wgsl");

/// E13-RESOLVE: the mask pass's shader (`shafts_mask.wgsl` after the pass's own, over the multisampled depth).
pub(crate) fn mask_source() -> String {
    wgsl::compose_scene_depth(DepthKind::Multi, &[WGSL, MASK_WGSL])
}

impl ShaftsPass {
    pub(crate) fn new(device: &wgpu::Device, format: wgpu::TextureFormat) -> Self {
        let ubuf = UniformBuf::new(device, "shafts");
        let sampler = gfx::linear_clamp_sampler(device, None);
        let fold_bgl = gfx::bgl(device, "shafts composite fold", &[gfx::bgl_uniform(2, wgpu::ShaderStages::VERTEX_FRAGMENT), gfx::bgl_float(3, true), gfx::bgl_sampler(4, wgpu::SamplerBindingType::Filtering)]);
        Self {
            device: device.clone(),
            format,
            ubuf,
            sampler,
            pipes: Variants::default(),
            bgs: Keyed::default(),
            image: None,
            fold_bgl,
            fold_pipes: Variants::default(),
            fold_bg: Keyed::default(),
            mask_pipes: Variants::default(),
            mask_bgl: None,
            mask: None,
            mask_bg: Keyed::default(),
            mask_comp: Variants::default(),
        }
    }

    /// E13-RESOLVE: the mask of the multisampled `depth` ([`Mask`] `mode`) into the full-size mask image (returned), one pass; the
    /// uniform (the planes) must already hold this frame's values.
    fn make_mask(&mut self, encoder: &mut wgpu::CommandEncoder, depth: &wgpu::TextureView, size: (u32, u32), mode: Mask) -> wgpu::TextureView {
        let device = &self.device;
        let bgl = self.mask_bgl.get_or_insert_with(|| gfx::bgl(device, "shafts mask", &[DepthKind::Multi.layout_entry(), gfx::bgl_uniform(2, wgpu::ShaderStages::FRAGMENT)]));
        let pipe = self.mask_pipes.get(mode, || {
            let module = gfx::wgsl_module(device, "shafts mask", &mask_source());
            let pl = gfx::pipeline_layout(device, "shafts mask", &[&*bgl]);
            gfx::Fullscreen::new("shafts mask", &pl, &module).fs(if mode == Mask::Nearest { "fs_mask_min" } else { "fs_mask" }).build(device, &[gfx::target(MASK_FORMAT, None)])
        });
        let view = PostTarget::ensure(&mut self.mask, device, "shafts mask", size, 1, MASK_FORMAT).view.clone();
        let ubuf = &self.ubuf.buf;
        let bg = self.mask_bg.get((depth.clone(), view.clone()), || gfx::bind_group(device, "shafts mask", bgl, &[gfx::bg_view(DepthKind::Multi.binding(), depth), gfx::bg_buf(2, ubuf)]));
        gfx::fullscreen_pass(encoder, "shafts mask pass", "light shafts mask", &view, wgpu::LoadOp::Clear(wgpu::Color::BLACK), pipe, &[bg]);
        view
    }

    /// E13-RESOLVE, the folded composite's pipeline for a pass of `samples` with the frame's depth attachment: `vs_fold` /
    /// `fs_comp_fold`, additive colour ([`gfx::blend::ADD`], colour channels only, as the composite of its own), the depth
    /// tested less-equal against the cut's depth, never written. (The module's depth binding is unused by these entry points.)
    fn fold_pipeline(device: &wgpu::Device, format: wgpu::TextureFormat, bgl: &wgpu::BindGroupLayout, samples: u32) -> wgpu::RenderPipeline {
        let module = gfx::wgsl_module(device, "shafts fold", &source(DepthKind::Single));
        let pl = gfx::pipeline_layout(device, "shafts composite fold", &[bgl]);
        device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
            label: Some("shafts composite fold"),
            layout: Some(&pl),
            vertex: wgpu::VertexState { module: &module, entry_point: Some("vs_fold"), compilation_options: Default::default(), buffers: &[] },
            fragment: Some(wgpu::FragmentState { module: &module, entry_point: Some("fs_comp_fold"), compilation_options: Default::default(), targets: &[Some(wgpu::ColorTargetState { format, blend: Some(gfx::blend::ADD), write_mask: wgpu::ColorWrites::COLOR })] }),
            primitive: wgpu::PrimitiveState::default(),
            depth_stencil: Some(wgpu::DepthStencilState { format: crate::gpu::DEPTH_FORMAT, depth_write_enabled: Some(false), depth_compare: Some(wgpu::CompareFunction::LessEqual), stencil: Default::default(), bias: Default::default() }),
            multisample: wgpu::MultisampleState { count: samples, mask: !0, alpha_to_coverage_enabled: false },
            multiview_mask: None,
            cache: None,
        })
    }

    /// `kind`: what the depth is ([`DepthKind`]); `samples`: the colour's sample count (1 when the scene is already resolved).
    fn build(device: &wgpu::Device, format: wgpu::TextureFormat, kind: DepthKind, samples: u32) -> Pipes {
        let module = gfx::wgsl_module(device, "shafts", &source(kind));
        let depth = kind.layout_entry();
        let uniform = gfx::bgl_uniform(2, wgpu::ShaderStages::FRAGMENT);
        let rays_tex = gfx::bgl_float(3, true);
        let rays_samp = gfx::bgl_sampler(4, wgpu::SamplerBindingType::Filtering);
        let rays_bgl = gfx::bgl(device, "shafts rays", &[depth, uniform]);
        let comp_bgl = gfx::bgl(device, "shafts composite", &[depth, uniform, rays_tex, rays_samp]);
        RaysPipes::build(device, &module, "shafts", rays_bgl, comp_bgl, format, samples)
    }

    /// Record the pass into `encoder`: the rays at half or quarter size ([`rays_div`]), then added over `at.colour` (loaded; `at.resolve` when it is
    /// multisampled; `at.keep` = store the multisampled samples for a later pass), reading `at.depth`.
    /// E13-RESOLVE: with a `fold` only the rays are recorded; the composite is returned (pipeline, bind group 0) for the pass named
    /// there ([`Fold`]) to draw first. `nearest`: `at.depth` is the multisampled depth standing for the second depth conversion
    /// (not run): the mask takes its nearest sample ([`Mask::Nearest`]).
    pub(crate) fn draw(&mut self, belt: &mut wgpu::util::StagingBelt, encoder: &mut wgpu::CommandEncoder, s: &Shafts, planes: [f32; 2], at: &OverScene, fold: Fold, nearest: bool) -> Option<(wgpu::RenderPipeline, wgpu::BindGroup)> {
        let OverScene { depth, kind, .. } = *at;
        let samples = at.samples.max(1);
        let part = crate::dbg::flags().e13_part;
        let size = (depth.texture().width(), depth.texture().height());
        let div = rays_div(size);
        let scale = [div as f32, size.0 as f32, size.1 as f32, cut_depth(planes[0], planes[1])];
        self.ubuf.write(belt, encoder, &Uniform { sun: s.uv, strength: s.strength, near: planes[0], tint: [s.tint[0], s.tint[1], s.tint[2], planes[1]], scale });
        // PERF (E13-RESOLVE, picture identical): over a multisampled depth the rays' 40 taps per texel and the composite read a
        // full-size `R8Unorm` mask made in one pass from it ([`Mask`]), not the depth itself (sample 0 of four interleaved 32-bit
        // samples per tap: ~1.2 ms more at 4K). TEST GLUE `NFS_E13_PART=nomask` / `old`: the taps on the depth
        let mode = (kind == DepthKind::Multi && !part.old && !part.nomask).then_some(if nearest { Mask::Nearest } else { Mask::Sample0 });
        let mask = mode.map(|m| self.make_mask(encoder, depth, size, m));
        // the pipelines read the mask as a `Soft` image
        let (kind, depth) = match &mask {
            Some(m) => (DepthKind::Soft, m),
            None => (kind, depth),
        };
        let key = (kind, samples);
        let (device, format) = (&self.device, self.format);
        let pipes = self.pipes.get(key, || Self::build(device, format, kind, samples));
        let comp = match mask {
            Some(_) => self.mask_comp.get(samples, || {
                let module = gfx::wgsl_module(device, "shafts composite (mask)", &source(DepthKind::Soft));
                let pl = gfx::pipeline_layout(device, "shafts composite (mask)", &[&pipes.comp_bgl]);
                gfx::Fullscreen::new("shafts composite (mask)", &pl, &module).fs("fs_comp_mask").samples(samples).build(device, &[Some(wgpu::ColorTargetState { format, blend: Some(gfx::blend::ADD), write_mask: wgpu::ColorWrites::COLOR })])
            }),
            None => &pipes.comp,
        };
        // the image is remade when the size or the scale changes (`PostTarget` keys on the size, which decides the scale)
        let rays_view = &PostTarget::ensure(&mut self.image, device, "shafts rays", size, div, gfx::RAYS_FORMAT).view;
        let (ubuf_res, sampler) = (&self.ubuf.buf, &self.sampler);
        let make = || {
            let depth_entry = gfx::bg_view(kind.binding(), depth);
            let ubuf = gfx::bg_buf(2, ubuf_res);
            let bg1 = gfx::bind_group(device, "shafts rays", &pipes.rays_bgl, &[depth_entry.clone(), ubuf.clone()]);
            let bg2 = gfx::bind_group(device, "shafts composite", &pipes.comp_bgl, &[depth_entry, ubuf, gfx::bg_view(3, rays_view), gfx::bg_sampler(4, sampler)]);
            (bg1, bg2)
        };
        let (bg1, bg2) = self.bgs.get(((kind, samples), depth.clone(), rays_view.clone()), make);
        let names = if div == PostTarget::QUARTER { LABELS_QUARTER } else { LABELS_HALF };
        // TEST GLUE (`NFS_E13_PART`, the attribution's cuts): the rays pass only clearing its image, the composite pass without its
        // draw or not recorded at all
        if part.norays {
            drop(gfx::color_pass(encoder, names.rays_pass, names.rays_prof, rays_view, wgpu::LoadOp::Clear(wgpu::Color::BLACK)));
        } else {
            gfx::fullscreen_pass(encoder, names.rays_pass, names.rays_prof, rays_view, wgpu::LoadOp::Clear(wgpu::Color::BLACK), &pipes.rays, &[bg1]);
        }
        match fold {
            Fold::None => {
                if !part.nopass {
                    let mut pass = gfx::color_pass_resolve(encoder, names.comp_pass, names.comp_prof, at.colour, at.resolve, wgpu::LoadOp::Load, at.store());
                    if !part.nocomp {
                        gfx::draw_fullscreen(&mut pass, comp, &[bg2]);
                    }
                }
                None
            }
            // the composite's own shader: the beam's pass has the same colour target and no depth attachment
            Fold::Beam => Some((comp.clone(), bg2.clone())),
            Fold::Flare => {
                let fold_bgl = &self.fold_bgl;
                let pipe = self.fold_pipes.get(samples, || Self::fold_pipeline(device, format, fold_bgl, samples)).clone();
                let bg = self.fold_bg.get(rays_view.clone(), || gfx::bind_group(device, "shafts composite fold", fold_bgl, &[gfx::bg_buf(2, ubuf_res), gfx::bg_view(3, rays_view), gfx::bg_sampler(4, sampler)])).clone();
                Some((pipe, bg))
            }
        }
    }
}

/// ENHANCEMENT E13 (PERF, E13-RESOLVE): where the light shafts' composite is drawn.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Fold {
    /// in a pass of its own over the scene colour (TEST GLUE `NFS_E13_PART=old`)
    None,
    /// as the first draw of the lighthouse beam's pass (E44), which comes right after it over the same colour: the composite's
    /// own pipeline and shader (it reads the depth as a texture; that pass has no depth attachment), the two adds in the same order
    Beam,
    /// as the first draw of the lens flare's pass on a multisampled frame (`vs_fold` / `fs_comp_fold`; the cockpit's cut by that
    /// pass's depth test)
    Flare,
}

#[cfg(test)]
mod tests {
    use super::*;

    /// E13-RESOLVE: the folded composite's cut lies where the old composite's `linear_z(d) < 1.5` flips.
    #[test]
    fn the_cut_depth_is_the_inverse_of_linear_z() {
        let linear_z = |d: f32, near: f32, far: f32| near * far / (far - d * (far - near)).max(0.0001);
        for (near, far) in [(0.25f32, 1000.0f32), (0.5, 3000.0), (0.1, 200.0)] {
            let d = cut_depth(near, far);
            assert!((linear_z(d, near, far) - CUT_M).abs() < 1e-3, "{near} {far}");
            assert!(linear_z(d * 0.999, near, far) < CUT_M && linear_z((d * 1.001).min(1.0), near, far) > CUT_M);
        }
    }

    #[test]
    fn the_rays_go_to_quarter_size_only_on_large_frames() {
        assert_eq!(rays_div((1280, 720)), PostTarget::HALF);
        assert_eq!(rays_div((1920, 1080)), PostTarget::HALF);
        assert_eq!(rays_div((1920, 1200)), PostTarget::HALF);
        assert_eq!(rays_div((2560, 1440)), PostTarget::QUARTER);
        assert_eq!(rays_div((3440, 1440)), PostTarget::QUARTER);
        assert_eq!(rays_div((3840, 2160)), PostTarget::QUARTER);
        // E3's render scale at 75 % of 2560 x 1440: below the rule again
        assert_eq!(rays_div((1920, 1080)), PostTarget::HALF);
    }
}
