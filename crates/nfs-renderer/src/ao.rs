//! ENHANCEMENT E14 — corner shading: a weak screen-space ambient occlusion (GTAO, `ao.wgsl`) over the
//! opaque part of the race's main 3D pass. It reads the pass's depth (E12's `R32Float` conversion,
//! the nearest MSAA sample), rebuilds the normals from it (no normal pre-pass), and multiplies the
//! opaque colour before the blended stage is drawn. Four passes: the occlusion, its horizontal and
//! vertical blur (half size) and the multiply, which does the depth-aware upsample itself.
//! PERF (E14-PERF, the same picture): the multiply is no pass of its own but the first draw of the pass that draws the
//! blended stage (`fold_draw`), which loads the multisampled colour anyway: one load and store of the multisampled colour
//! less (0.6-0.8 ms of the 1.8-3.1 at 2560x1600 on an M1 Pro). Its per-sample test reads the farthest sample from an image
//! the depth conversion writes beside the nearest (`SoftDepth::convert_minmax`), as the pass's depth is that pass's attachment.

use crate::gfx::{self, Fullscreen, Keyed, PostTarget, UniformBuf, Variants};
use crate::wgsl;

const AO_FORMAT: wgpu::TextureFormat = wgpu::TextureFormat::R8Unorm;

/// Radius in metres, the largest darkening (0..1), slices, steps per side of a level
/// (`ENHANCEMENTS.md` E14). The fade starts at 25 m and ends at 45 m.
pub(crate) fn level_params(level: u8) -> Option<[f32; 4]> {
    match level {
        0 => None,
        // weak: the track's vertex colours already carry occlusion, so only a light touch
        1 => Some([1.0, 0.30, 2.0, 6.0]),
        _ => Some([1.4, 0.55, 3.0, 8.0]),
    }
}
const FADE: [f32; 2] = [25.0, 45.0];
/// The occlusion's power (`ao.wgsl` `p.n.z`).
const POWER: f32 = 1.5;

#[repr(C)]
#[derive(Clone, Copy, bytemuck::Pod, bytemuck::Zeroable)]
struct Params {
    cam: [f32; 4],
    ao: [f32; 4],
    n: [f32; 4],
    size: [f32; 4],
    /// the half-resolution images' width, height (PERF: the occlusion and its blur run at half size)
    half: [f32; 4],
}

/// The half-resolution ping-pong pair (the raw occlusion, the blur's two steps); the apply pass reads `a` and upsamples it itself.
#[derive(Default)]
struct Images {
    a: Option<PostTarget>,
    b: Option<PostTarget>,
}

/// What the four passes' bind groups are made of: the converted depth, the occlusion image (its identity), the multisampled depth
/// (or, folded, the farthest sample's image: E14-PERF).
type BgKey = (wgpu::TextureView, wgpu::TextureView, Option<wgpu::TextureView>);

/// The four passes' bind groups, in order: the occlusion, the two blurs, the apply.
type Bgs = [wgpu::BindGroup; 4];

/// The pass's shader: `ao.wgsl` with the full-screen triangle (`wgsl.rs`).
pub(crate) fn source() -> String {
    wgsl::compose(&[wgsl::FULLSCREEN_VS, wgsl::LINEAR_Z, wgsl::PI, include_str!("ao.wgsl")])
}

/// What the occlusion is made for: the frame's `camera` (`aspect`) and what it is multiplied over: the opaque `colour` (`format`, `samples`), the converted depth image `soft`, the pass's
/// multisampled depth when `samples > 1`, and the frame's `size`.
#[derive(Clone, Copy)]
pub(crate) struct AoTarget<'a> {
    pub camera: &'a crate::Camera,
    pub aspect: f32,
    pub colour: &'a wgpu::TextureView,
    pub format: wgpu::TextureFormat,
    pub samples: u32,
    pub soft: &'a wgpu::TextureView,
    pub depth_ms: Option<&'a wgpu::TextureView>,
    pub size: (u32, u32),
    /// E14-PERF, the folded apply: the farthest sample's image (`SoftDepth::convert_minmax`) when `samples > 1`; `fold` = the
    /// multiply is not recorded here but handed out by [`Ssao::fold_draw`] for the split pass's blended half to draw first
    pub far: Option<&'a wgpu::TextureView>,
    pub fold: bool,
}

pub(crate) struct Ssao {
    module: wgpu::ShaderModule,
    buf: UniformBuf<Params>,
    layout_ao: wgpu::BindGroupLayout,
    layout_blur: wgpu::BindGroupLayout,
    layout_ms: wgpu::BindGroupLayout,
    pipe_ao: wgpu::RenderPipeline,
    pipe_blur: wgpu::RenderPipeline,
    pipe_blur_v: wgpu::RenderPipeline,
    /// the apply pipelines, per (colour format, samples)
    apply: Variants<(wgpu::TextureFormat, u32), wgpu::RenderPipeline>,
    images: Images,
    /// the passes' bind groups, kept while the images they bind hold
    bgs: Keyed<BgKey, Bgs>,
    /// E14-PERF, the folded apply: its layout (the farthest sample's image in place of the multisampled depth), its pipelines per
    /// (colour format, samples) (with the pass's depth attachment, never tested nor written), and this frame's draw
    layout_fold: wgpu::BindGroupLayout,
    fold_pipes: Variants<(wgpu::TextureFormat, u32, bool), wgpu::RenderPipeline>,
    fold: Option<(wgpu::RenderPipeline, wgpu::BindGroup)>,
}


impl Ssao {
    pub(crate) fn new(device: &wgpu::Device) -> Self {
        let module = gfx::wgsl_module(device, "ao", &source());
        let uniform = gfx::bgl_uniform(0, wgpu::ShaderStages::FRAGMENT);
        let layout_ao = gfx::bgl(device, "ao", &[uniform, gfx::bgl_float(1, false)]);
        let layout_blur = gfx::bgl(device, "ao blur", &[uniform, gfx::bgl_float(1, false), gfx::bgl_float(2, false)]);
        let ms_depth = gfx::bgl_depth(3, true);
        let layout_ms = gfx::bgl(device, "ao apply ms", &[uniform, gfx::bgl_float(1, false), gfx::bgl_float(2, false), ms_depth]);
        // (the uniform also in the vertex stage: the bounded draw's depth is the fade's end)
        let layout_fold = gfx::bgl(device, "ao apply fold", &[gfx::bgl_uniform(0, wgpu::ShaderStages::VERTEX_FRAGMENT), gfx::bgl_float(1, false), gfx::bgl_float(2, false), gfx::bgl_float(4, false)]);
        let buf = UniformBuf::new(device, "ao params");
        let pipe_ao = Self::pipeline(device, &module, &layout_ao, "fs_ao", AO_FORMAT, 1, None);
        let pipe_blur = Self::pipeline(device, &module, &layout_blur, "fs_blur", AO_FORMAT, 1, None);
        let pipe_blur_v = Self::pipeline(device, &module, &layout_blur, "fs_blur_v", AO_FORMAT, 1, None);
        Self { module, buf, layout_ao, layout_blur, layout_ms, pipe_ao, pipe_blur, pipe_blur_v, apply: Variants::default(), images: Images::default(), bgs: Keyed::default(), layout_fold, fold_pipes: Variants::default(), fold: None }
    }

    fn pipeline(device: &wgpu::Device, module: &wgpu::ShaderModule, bgl: &wgpu::BindGroupLayout, fs: &str, format: wgpu::TextureFormat, samples: u32, blend: Option<wgpu::BlendState>) -> wgpu::RenderPipeline {
        let pl = gfx::pipeline_layout(device, fs, &[bgl]);
        Fullscreen::new(fs, &pl, module).fs(fs).samples(samples).build(device, &[gfx::target(format, blend)])
    }

    /// E14-PERF, the folded apply: the multiply as one full-screen draw inside the pass that draws the blended stage, before its
    /// first item: the same multiplier per pixel over every sample (blend `src * dst`, alpha kept) as the pass of its own, without
    /// that pass's load and store of the multisampled colour. The pass's depth attachment is declared, never tested nor written.
    /// `bounded`: the triangle lies at the fade's end (`vs_fold`) and passes the depth test only where a sample is nearer, so the
    /// samples the multiply leaves alone anyway (the sky, everything beyond the fade) are not shaded at all.
    fn fold_pipeline(device: &wgpu::Device, module: &wgpu::ShaderModule, bgl: &wgpu::BindGroupLayout, fs: &str, format: wgpu::TextureFormat, samples: u32, bounded: bool) -> wgpu::RenderPipeline {
        let pl = gfx::pipeline_layout(device, fs, &[bgl]);
        device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
            label: Some("ao apply fold"),
            layout: Some(&pl),
            vertex: wgpu::VertexState { module, entry_point: Some(if bounded { "vs_fold" } else { "vs" }), compilation_options: Default::default(), buffers: &[] },
            fragment: Some(wgpu::FragmentState { module, entry_point: Some(fs), compilation_options: Default::default(), targets: &[gfx::target(format, Some(gfx::blend::MULTIPLY_KEEP_ALPHA))] }),
            primitive: wgpu::PrimitiveState::default(),
            depth_stencil: Some(wgpu::DepthStencilState { format: crate::gpu::DEPTH_FORMAT, depth_write_enabled: Some(false), depth_compare: Some(if bounded { wgpu::CompareFunction::Greater } else { wgpu::CompareFunction::Always }), stencil: Default::default(), bias: Default::default() }),
            multisample: wgpu::MultisampleState { count: samples, mask: !0, alpha_to_coverage_enabled: false },
            multiview_mask: None,
            cache: None,
        })
    }

    /// E14-PERF, the folded apply: this frame's multiply draw (pipeline, bind group 0), set by [`Self::run`] with `fold`; taken once.
    pub(crate) fn fold_draw(&mut self) -> Option<(wgpu::RenderPipeline, wgpu::BindGroup)> {
        self.fold.take()
    }

    /// Record the occlusion passes and the multiply over `colour` (`format`, `samples`; the
    /// multisampled colour of the pass when MSAA is on). `soft` is the converted depth image
    /// (`SoftDepth::convert`), `depth_ms` the pass's multisampled depth when `samples > 1`.
    /// TEST GLUE `part` (`NFS_E14_PART`, E14-PERF): `Split` records nothing, `Ao` the occlusion pass alone, `Blur` also its blur.
    pub(crate) fn run(&mut self, device: &wgpu::Device, belt: &mut wgpu::util::StagingBelt, encoder: &mut wgpu::CommandEncoder, level: u8, over: &AoTarget, part: crate::dbg::AoPart) {
        use crate::dbg::AoPart;
        self.fold = None;
        if part == AoPart::Split {
            return;
        }
        let AoTarget { camera, aspect, colour, format, samples, soft, depth_ms, size, far, fold } = *over;
        let Some([radius, strength, slices, steps]) = level_params(level) else { return };
        let half = |slot: &mut Option<PostTarget>, label| PostTarget::ensure(slot, device, label, size, PostTarget::HALF, AO_FORMAT).view.clone();
        let (a, b) = (half(&mut self.images.a, "ao half a"), half(&mut self.images.b, "ao half b"));
        let tan_y = (0.5 * camera.fov_y_radians).tan();
        let params = Params {
            cam: [tan_y * aspect, tan_y, camera.near, camera.far],
            ao: [radius, strength, FADE[0], FADE[1]],
            n: [slices, steps, POWER, 0.0],
            size: [size.0 as f32, size.1 as f32, 1.0 / size.0 as f32, 1.0 / size.1 as f32],
            half: [size.0.div_ceil(2) as f32, size.1.div_ceil(2) as f32, 0.0, 0.0],
        };
        self.buf.write(belt, encoder, &params);
        let ms = samples > 1;
        let (module, layout_ms, layout_blur) = (&self.module, &self.layout_ms, &self.layout_blur);
        let pipe = self.apply.get((format, samples), || Self::pipeline(device, module, if ms { layout_ms } else { layout_blur }, if ms { "fs_apply_ms" } else { "fs_apply_1" }, format, samples, Some(gfx::blend::MULTIPLY_KEEP_ALPHA)));
        let depth_ms = if fold { far.filter(|_| ms) } else { depth_ms.filter(|_| ms) };
        let (buf, layout_ao, layout_fold) = (&self.buf.buf, &self.layout_ao, &self.layout_fold);
        let bgs = self.bgs.get((soft.clone(), a.clone(), depth_ms.cloned()), || {
            let bind = |layout: &wgpu::BindGroupLayout, extra: &[wgpu::BindGroupEntry]| {
                let mut e = vec![gfx::bg_buf(0, buf), gfx::bg_view(1, soft)];
                e.extend_from_slice(extra);
                gfx::bind_group(device, "ao", layout, &e)
            };
            [
                bind(layout_ao, &[]),
                bind(layout_blur, &[gfx::bg_view(2, &a)]),
                bind(layout_blur, &[gfx::bg_view(2, &b)]),
                match depth_ms {
                    Some(d) if fold => bind(layout_fold, &[gfx::bg_view(2, &a), gfx::bg_view(4, d)]),
                    Some(d) => bind(layout_ms, &[gfx::bg_view(2, &a), gfx::bg_view(3, d)]),
                    None => bind(layout_blur, &[gfx::bg_view(2, &a)]),
                },
            ]
        });
        let white = wgpu::LoadOp::Clear(wgpu::Color::WHITE);
        // PERF: the occlusion and its two blur steps at half size, then the apply, which upsamples (depth-aware) to full size itself
        gfx::fullscreen_pass(encoder, "ao pass (half)", "ao pass (half)", &a, white, &self.pipe_ao, &[&bgs[0]]);
        if part == AoPart::Ao {
            return;
        }
        gfx::fullscreen_pass(encoder, "ao blur h (half)", "ao blur h (half)", &b, white, &self.pipe_blur, &[&bgs[1]]);
        gfx::fullscreen_pass(encoder, "ao blur v (half)", "ao blur v (half)", &a, white, &self.pipe_blur_v, &[&bgs[2]]);
        if part == AoPart::Blur {
            return;
        }
        if fold {
            // E14-PERF: the multiply is drawn by the blended half's pass ([`Self::fold_draw`])
            let bg = bgs[3].clone();
            let bounded = ms && part.bounded();
            let pipe = self.fold_pipes.get((format, samples, bounded), || Self::fold_pipeline(device, module, if ms { layout_fold } else { layout_blur }, if ms { "fs_apply_fold" } else { "fs_apply_1" }, format, samples, bounded)).clone();
            self.fold = Some((pipe, bg));
            return;
        }
        // multiply: result = source * destination, the destination's alpha kept
        gfx::fullscreen_pass(encoder, "ao apply pass", "ao apply pass", colour, wgpu::LoadOp::Load, pipe, &[&bgs[3]]);
    }
}
