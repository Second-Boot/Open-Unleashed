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
    /// IGPU-CHEAP: x = the least value a tap counts as sky, y = the least value of the near mask that takes no ray ([`mask_levels`])
    mask: [f32; 4],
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

/// ENHANCEMENT E13 (PERF, IGPU-CHEAP): [`QUARTER_FROM_PIXELS`] on a weak GPU (`GpuClass::Weak`: an integrated one, not Apple
/// Silicon): 1920 x 1080. On the Intel Ice Lake iGPU measured the half-size rays of a 1920 x 1080 frame cost 3.7-4.0 ms (40 taps of
/// a full-size mask per texel), about a quarter of that at quarter size; a quarter-size texel then spans 1/270 of the frame's
/// height (1/360 at the strong GPUs' 2560 x 1440). This changes the picture slightly (the rays' grid is coarser; the taps still
/// read the full-size mask) and only on those GPUs; smaller frames keep the half size.
pub(crate) const QUARTER_FROM_PIXELS_WEAK: u64 = 1920 * 1080;

/// The rays image's scale for a 3D frame of `size`: [`PostTarget::QUARTER`] from [`QUARTER_FROM_PIXELS`] on
/// ([`QUARTER_FROM_PIXELS_WEAK`] on a `weak` GPU), else [`PostTarget::HALF`].
pub(crate) fn rays_div(size: (u32, u32), weak: bool) -> u32 {
    let from = if weak { QUARTER_FROM_PIXELS_WEAK } else { QUARTER_FROM_PIXELS };
    if size.0 as u64 * size.1 as u64 >= from { PostTarget::QUARTER } else { PostTarget::HALF }
}

/// The sky's depth: a tap on a depth (or on E13-RESOLVE's shader mask, 1.0 = sky) at or above it is sky (`shafts.wgsl` `sky`).
const SKY_DEPTH: f32 = 0.99999;

/// IGPU-CHEAP: the uniform's `mask` levels (x: the least value a tap counts as sky, y: the least value of the near mask that takes
/// no ray) for the taps' image: `None` = a depth or E13-RESOLVE's shader mask (the sky's depth; the near rule is the composite's
/// own), `Some((mode, samples))` = the depth-test mask of a depth of `samples` ([`ShaftsPass::make_zmask`]; resolved, a mask holds
/// the share of the pixel's samples that passed): `Nearest` = sky where every sample is sky (so the nearest one is), near where any
/// sample is near; `Sample0` = sample 0 alone was written (1 / samples where it passed).
fn mask_levels(z: Option<(Mask, u32)>) -> [f32; 4] {
    let Some((mode, samples)) = z else { return [SKY_DEPTH, 2.0, 0.0, 0.0] };
    let half = 0.5 / samples.max(1) as f32;
    match mode {
        Mask::Nearest => [1.0 - half, half, 0.0, 0.0],
        Mask::Sample0 => [half, half, 0.0, 0.0],
    }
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

/// What [`ShaftsPass`]'s bind groups are made of: the pipelines' key, the image the rays read, the one the composite reads (the
/// same but for the depth-test mask's two, IGPU-CHEAP), the rays image.
type ShaftsBgKey = ((DepthKind, u32), wgpu::TextureView, wgpu::TextureView, wgpu::TextureView);

/// IGPU-CHEAP: the depth-test mask's images for a size and a sample count: the two multisampled `R8Unorm` images the pass draws
/// (sky, near; never stored) and the single-sample images they resolve into.
struct ZMaskImages {
    size: (u32, u32),
    samples: u32,
    ms: [wgpu::TextureView; 2],
    resolved: [wgpu::TextureView; 2],
}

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
    /// IGPU-CHEAP, the depth-test mask ([`ShaftsPass::make_zmask`]): its layout (the uniform), its bind group, its two pipelines
    /// (sky, near) per mode and sample count, its images, the composite over its near image per sample count of its target
    z_bgl: wgpu::BindGroupLayout,
    z_bg: Option<wgpu::BindGroup>,
    z_pipes: Variants<(Mask, u32, bool), (wgpu::RenderPipeline, Option<wgpu::RenderPipeline>)>,
    z_images: Option<ZMaskImages>,
    z_comp: Variants<u32, wgpu::RenderPipeline>,
    /// a weak GPU ([`rays_div`])
    weak: bool,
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
const ZMASK_WGSL: &str = include_str!("shafts_zmask.wgsl");

/// IGPU-CHEAP: the depth-test mask's shader (`shafts_zmask.wgsl` after the pass's own; no depth binding is read).
pub(crate) fn zmask_source() -> String {
    wgsl::compose_scene_depth(DepthKind::Single, &[WGSL, ZMASK_WGSL])
}

/// E13-RESOLVE: the mask pass's shader (`shafts_mask.wgsl` after the pass's own, over the multisampled depth).
pub(crate) fn mask_source() -> String {
    wgsl::compose_scene_depth(DepthKind::Multi, &[WGSL, MASK_WGSL])
}

impl ShaftsPass {
    /// `weak`: the GPU is a weak one (`GpuClass::Weak`, [`rays_div`]).
    pub(crate) fn new(device: &wgpu::Device, format: wgpu::TextureFormat, weak: bool) -> Self {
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
            z_bgl: gfx::bgl(device, "shafts zmask", &[gfx::bgl_uniform(2, wgpu::ShaderStages::VERTEX_FRAGMENT)]),
            z_bg: None,
            z_pipes: Variants::default(),
            z_images: None,
            z_comp: Variants::default(),
            weak,
        }
    }

    /// IGPU-CHEAP: the depth-test mask's pipelines (sky, near when `near`) for `mode` and a depth of `samples`: the full-screen
    /// triangle at the sky's depth under less-equal writing the sky image, at the cut's depth under greater writing the near image
    /// (without `near` the pass has the sky image alone); the depth is never written, nothing is blended.
    fn zmask_pipelines(device: &wgpu::Device, bgl: &wgpu::BindGroupLayout, mode: Mask, samples: u32, near: bool) -> (wgpu::RenderPipeline, Option<wgpu::RenderPipeline>) {
        let module = gfx::wgsl_module(device, "shafts zmask", &zmask_source());
        let pl = gfx::pipeline_layout(device, "shafts zmask", &[bgl]);
        let fs = match (mode == Mask::Sample0, near) {
            (true, true) => "fs_zmask0",
            (false, true) => "fs_zmask",
            (true, false) => "fs_zsky0",
            (false, false) => "fs_zsky",
        };
        let writes = |on: bool| Some(wgpu::ColorTargetState { format: MASK_FORMAT, blend: None, write_mask: if on { wgpu::ColorWrites::ALL } else { wgpu::ColorWrites::empty() } });
        let (sky_of_two, near_of_two, alone) = ([writes(true), writes(false)], [writes(false), writes(true)], [writes(true)]);
        let make = |label, vs, compare, sky: bool| {
            let targets = match (near, sky) {
                (true, true) => &sky_of_two[..],
                (true, false) => &near_of_two[..],
                (false, _) => &alone[..],
            };
            device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
                label: Some(label),
                layout: Some(&pl),
                vertex: wgpu::VertexState { module: &module, entry_point: Some(vs), compilation_options: Default::default(), buffers: &[] },
                fragment: Some(wgpu::FragmentState { module: &module, entry_point: Some(fs), compilation_options: Default::default(), targets }),
                primitive: wgpu::PrimitiveState::default(),
                depth_stencil: Some(wgpu::DepthStencilState { format: crate::gpu::DEPTH_FORMAT, depth_write_enabled: Some(false), depth_compare: Some(compare), stencil: Default::default(), bias: Default::default() }),
                multisample: wgpu::MultisampleState { count: samples, mask: !0, alpha_to_coverage_enabled: false },
                multiview_mask: None,
                cache: crate::shader_cache::pipeline_cache(device).as_ref(),
            })
        };
        (make("shafts zmask sky", "vs_zsky", wgpu::CompareFunction::LessEqual, true), near.then(|| make("shafts zmask near", "vs_znear", wgpu::CompareFunction::Greater, false)))
    }

    /// ENHANCEMENT E13 (PERF, IGPU-CHEAP, picture identical): the mask of the multisampled `depth` ([`Mask`] `mode`) made by the
    /// depth test: one pass with `depth` as its depth attachment (loaded, stored as it was, never written) and two multisampled
    /// `R8Unorm` images resolved into the full-size sky / near masks (returned), two full-screen triangles, at the sky's depth and
    /// at the cut's (`shafts_zmask.wgsl`). The depth is never sampled: E13-RESOLVE's mask pass read every pixel's samples through
    /// the texture unit (2.5 ms at 1920 x 1080 4x on an Intel Ice Lake iGPU) for the same bits: the taps' sky test
    /// `depth >= 0.99999` is the test of a fragment at 0.99999 under less-equal, sample by sample; the near cut `linear_z(d) < 1.5`
    /// is `d < cut_depth` (the folded composite's rule). The uniform (the cut's depth) must already hold this frame's values.
    /// `near` = the near image is wanted: not when the composite is folded into the lens flare's pass (`Fold::Flare`), which cuts
    /// the near samples by its own depth test (then the sky image is returned twice).
    fn make_zmask(&mut self, encoder: &mut wgpu::CommandEncoder, depth: &wgpu::TextureView, size: (u32, u32), mode: Mask, near: bool) -> (wgpu::TextureView, wgpu::TextureView) {
        let samples = depth.texture().sample_count();
        let device = &self.device;
        let bgl = &self.z_bgl;
        let (sky_pipe, near_pipe) = self.z_pipes.get((mode, samples, near), || Self::zmask_pipelines(device, bgl, mode, samples, near));
        if self.z_images.as_ref().is_none_or(|i| i.size != size || i.samples != samples) {
            let ms = |label| {
                let desc = wgpu::TextureDescriptor {
                    label: Some(label),
                    size: wgpu::Extent3d { width: size.0, height: size.1, depth_or_array_layers: 1 },
                    mip_level_count: 1,
                    sample_count: samples,
                    dimension: wgpu::TextureDimension::D2,
                    format: MASK_FORMAT,
                    usage: wgpu::TextureUsages::RENDER_ATTACHMENT,
                    view_formats: &[],
                };
                device.create_texture(&desc).create_view(&Default::default())
            };
            let one = |label| gfx::texture_2d(device, label, size.0, size.1, MASK_FORMAT, gfx::RT_USAGE).create_view(&Default::default());
            self.z_images = Some(ZMaskImages { size, samples, ms: [ms("shafts zmask sky (ms)"), ms("shafts zmask near (ms)")], resolved: [one("shafts zmask sky"), one("shafts zmask near")] });
        }
        let im = self.z_images.as_ref().expect("zmask images");
        let ubuf = &self.ubuf.buf;
        let bg = self.z_bg.get_or_insert_with(|| gfx::bind_group(device, "shafts zmask", bgl, &[gfx::bg_buf(2, ubuf)]));
        let att = |i: usize| Some(wgpu::RenderPassColorAttachment { view: &im.ms[i], depth_slice: None, resolve_target: Some(&im.resolved[i]), ops: wgpu::Operations { load: wgpu::LoadOp::Clear(wgpu::Color::BLACK), store: wgpu::StoreOp::Discard } });
        let atts = [att(0), att(1)];
        let mut pass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
            label: Some("shafts zmask pass"),
            color_attachments: &atts[..1 + usize::from(near)],
            depth_stencil_attachment: Some(wgpu::RenderPassDepthStencilAttachment { view: depth, depth_ops: Some(wgpu::Operations { load: wgpu::LoadOp::Load, store: wgpu::StoreOp::Store }), stencil_ops: None }),
            timestamp_writes: crate::prof::rp("light shafts mask (depth test)"),
            occlusion_query_set: None,
            multiview_mask: None,
        });
        pass.set_bind_group(0, &*bg, &[]);
        pass.set_pipeline(sky_pipe);
        pass.draw(0..3, 0..1);
        if let Some(p) = near_pipe {
            pass.set_pipeline(p);
            pass.draw(0..3, 0..1);
        }
        drop(pass);
        (im.resolved[0].clone(), im.resolved[usize::from(near)].clone())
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
            cache: crate::shader_cache::pipeline_cache(device).as_ref(),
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
        // ENHANCEMENT E13 (PERF, IGPU-CHEAP): quarter-size rays from 1920 x 1080 on a weak GPU; TEST GLUE `NFS_IGC=half` / `quarter`:
        // the strong GPUs' rule on a weak one / the weak GPUs' rule on any
        let igc = crate::dbg::flags().igc;
        let div = rays_div(size, (self.weak && !igc.half) || igc.quarter);
        // PERF (E13-RESOLVE, picture identical): over a multisampled depth the rays' 40 taps per texel and the composite read a
        // full-size `R8Unorm` mask made in one pass from it ([`Mask`]), not the depth itself (sample 0 of four interleaved 32-bit
        // samples per tap: ~1.2 ms more at 4K). TEST GLUE `NFS_E13_PART=nomask` / `old`: the taps on the depth
        let mode = (kind == DepthKind::Multi && !part.old && !part.nomask).then_some(if nearest { Mask::Nearest } else { Mask::Sample0 });
        // PERF (IGPU-CHEAP, picture identical): on a weak GPU the mask made by the depth test ([`Self::make_zmask`]), not by a shader
        // reading the depth's samples. Only there: on the Apple GPU (a tile-based one, the multisampled depth loaded into the tiles
        // for the test) it was 0.07-0.25 ms slower at 2560 x 1600 than the shader's read of sample 0. TEST GLUE `NFS_IGC=smask` /
        // `zmask`: E13-RESOLVE's shader mask on a weak GPU too / the depth-test mask on any GPU
        let zmode = mode.filter(|_| (self.weak && !igc.smask) || igc.zmask);
        let mask = mask_levels(zmode.map(|m| (m, depth.texture().sample_count())));
        let scale = [div as f32, size.0 as f32, size.1 as f32, cut_depth(planes[0], planes[1])];
        self.ubuf.write(belt, encoder, &Uniform { sun: s.uv, strength: s.strength, near: planes[0], tint: [s.tint[0], s.tint[1], s.tint[2], planes[1]], scale, mask });
        // what the rays and the composite read: the depth; the shader mask (both); the depth-test mask's sky / near images
        let (images, zt) = match (mode, zmode) {
            (_, Some(m)) => (Some(self.make_zmask(encoder, depth, size, m, fold != Fold::Flare)), true),
            (Some(m), None) => {
                let v = self.make_mask(encoder, depth, size, m);
                (Some((v.clone(), v)), false)
            }
            (None, _) => (None, false),
        };
        // the pipelines read a mask as a `Soft` image
        let (kind, rays_depth, comp_depth) = match &images {
            Some((r, c)) => (DepthKind::Soft, r, c),
            None => (kind, depth, depth),
        };
        let key = (kind, samples);
        let (device, format) = (&self.device, self.format);
        let pipes = self.pipes.get(key, || Self::build(device, format, kind, samples));
        let comp_pipe = |label, fs| {
            let module = gfx::wgsl_module(device, label, &source(DepthKind::Soft));
            let pl = gfx::pipeline_layout(device, label, &[&pipes.comp_bgl]);
            gfx::Fullscreen::new(label, &pl, &module).fs(fs).samples(samples).build(device, &[Some(wgpu::ColorTargetState { format, blend: Some(gfx::blend::ADD), write_mask: wgpu::ColorWrites::COLOR })])
        };
        let comp = match (&images, zt) {
            (Some(_), true) => self.z_comp.get(samples, || comp_pipe("shafts composite (zmask)", "fs_comp_zmask")),
            (Some(_), false) => self.mask_comp.get(samples, || comp_pipe("shafts composite (mask)", "fs_comp_mask")),
            (None, _) => &pipes.comp,
        };
        // the image is remade when the size or the scale changes (`PostTarget` keys on the size, which decides the scale)
        let rays_view = &PostTarget::ensure(&mut self.image, device, "shafts rays", size, div, gfx::RAYS_FORMAT).view;
        let (ubuf_res, sampler) = (&self.ubuf.buf, &self.sampler);
        let make = || {
            let ubuf = gfx::bg_buf(2, ubuf_res);
            let bg1 = gfx::bind_group(device, "shafts rays", &pipes.rays_bgl, &[gfx::bg_view(kind.binding(), rays_depth), ubuf.clone()]);
            let bg2 = gfx::bind_group(device, "shafts composite", &pipes.comp_bgl, &[gfx::bg_view(kind.binding(), comp_depth), ubuf, gfx::bg_view(3, rays_view), gfx::bg_sampler(4, sampler)]);
            (bg1, bg2)
        };
        let (bg1, bg2) = self.bgs.get(((kind, samples), rays_depth.clone(), comp_depth.clone(), rays_view.clone()), make);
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
        assert_eq!(rays_div((1280, 720), false), PostTarget::HALF);
        assert_eq!(rays_div((1920, 1080), false), PostTarget::HALF);
        assert_eq!(rays_div((1920, 1200), false), PostTarget::HALF);
        assert_eq!(rays_div((2560, 1440), false), PostTarget::QUARTER);
        assert_eq!(rays_div((3440, 1440), false), PostTarget::QUARTER);
        assert_eq!(rays_div((3840, 2160), false), PostTarget::QUARTER);
        // E3's render scale at 75 % of 2560 x 1440: below the rule again
        assert_eq!(rays_div((1920, 1080), false), PostTarget::HALF);
        // IGPU-CHEAP: a weak GPU from 1920 x 1080 on
        assert_eq!(rays_div((1600, 900), true), PostTarget::HALF);
        assert_eq!(rays_div((1920, 1080), true), PostTarget::QUARTER);
        assert_eq!(rays_div((2560, 1600), true), PostTarget::QUARTER);
    }

    /// IGPU-CHEAP: the depth-test mask's levels split the resolved shares where the shader mask's rules do: sky = every sample
    /// (nearest) or sample 0 (1 / n); near = any sample (nearest) or sample 0; over a depth the sky's depth.
    #[test]
    fn the_zmask_levels_split_the_shares() {
        assert_eq!(mask_levels(None)[0], SKY_DEPTH);
        for n in [2u32, 4, 8] {
            let share = |k: u32| k as f32 / n as f32;
            let [sky, near, ..] = mask_levels(Some((Mask::Nearest, n)));
            assert!(share(n) >= sky && share(n - 1) < sky, "{n}");
            assert!(share(1) >= near && 0.0 < near, "{n}");
            let [sky0, near0, ..] = mask_levels(Some((Mask::Sample0, n)));
            assert!(share(1) >= sky0 && 0.0 < sky0 && share(1) >= near0 && 0.0 < near0, "{n}");
            // an 8-bit resolve of one sample in n rounds either way: still above the level
            assert!((share(1) * 255.0).floor() / 255.0 >= sky0, "{n}");
        }
    }
}
