//! ENHANCEMENT ENH-COAT (E8, the clear coat): the prefiltered mip chain of the environment cube.
//!
//! The six faces of E8's cube hold the scene at mip 0 (the app draws them, a few a frame). The paint's clear coat reads the
//! cube by the coat's roughness: mip `m` holds the radiance convolved with a GGX lobe of width [`MIP_ALPHA`]`[m]`, so a
//! lacquer of any of the menu's levels is one trilinear read. Each mip is made from the one above it (a lobe of the
//! residual width, so the widths add like variances), by a fragment pass per (mip, face) — a render pass, so it runs on every
//! backend (no compute / storage textures; ENHANCEMENT E49 PERF E8-FUSE: the float cube of the near layers takes the same texels from one
//! compute pass where compute is supported, `CoatFilter::record_sets_cs`). Only the faces drawn since the last run are filtered. Cost: ~0.7 M taps a face
//! (see `ENHANCEMENTS.md` E8).

use crate::gfx::{self, Fullscreen};
use crate::wgsl;
use std::collections::HashMap;

/// Mip levels of the cube: 0 the raw faces, 1.. the prefiltered ones.
pub(crate) const MIPS: u32 = 5;
/// The GGX alpha each mip holds (mip 0 is the mirror). The menu's levels are exactly mips 1 / 2 / 3.
pub const MIP_ALPHA: [f32; MIPS as usize] = [0.0, 0.03, 0.08, 0.2, 0.45];
/// The alpha between mip `m` and `m + 1` (`MIP_ALPHA[m + 1] - MIP_ALPHA[m]`, written as the shader's `coat_lod` divides by it:
/// the difference of the two `f32`s is not these values to the bit).
pub(crate) const MIP_SPAN: [f32; MIPS as usize - 1] = [0.03, 0.05, 0.12, 0.25];
/// The coat's GGX alpha at an E8 level (1 новый, 2 обычный, 3 потёртый): the mips 1 / 2 / 3 exactly.
pub(crate) fn level_alpha(level: u8) -> f32 {
    match level {
        0 => 0.0,
        1 => MIP_ALPHA[1],
        2 => MIP_ALPHA[2],
        _ => MIP_ALPHA[3],
    }
}
/// Taps of one texel per filtered mip 1..: a narrow lobe (the sharp mips) reads nearly one place of the smooth source, so it needs
/// fewer taps than the wide ones (ENHANCEMENT: the one count of 32 for every mip before).
const SAMPLES: [f32; FILTERED as usize] = [8.0, 16.0, 32.0, 32.0];
/// The least residual alpha squared between two mips (a lobe of no width would divide by zero in the importance sampling).
const MIN_RESIDUAL_SQ: f32 = 1e-6;

#[repr(C)]
#[derive(Clone, Copy, bytemuck::Pod, bytemuck::Zeroable)]
struct Params {
    a: [f32; 4],
    b: [f32; 4],
}

/// The pass's shader: `coat.wgsl` with the full-screen triangle and a full turn (`wgsl.rs`) and the cube's face table
/// (`classes.rs`).
pub(crate) fn source() -> String {
    wgsl::compose(&[wgsl::FULLSCREEN_VS, wgsl::ANGLES, wgsl::IGN, &crate::classes::faces_wgsl(), include_str!("coat.wgsl")])
}

/// ENHANCEMENT E49 (PERF, E8-FUSE): the prefilter as compute (`CoatFilter::record_sets_cs`): the fragment module's text and
/// entries writing the texel `filter_texel` gives at the pixel centre into a storage view of the mip (`kind`: 0 E8's face, 1 the
/// player's, 2 both from their own sets, 3 both from E8's)
pub(crate) fn cs_source() -> String {
    let cs = r#"
@group(0) @binding(4) var dst: texture_storage_2d_array<rgba16float, write>;

fn cs_texel(gid: vec3<u32>) -> vec4<f32> {
    return vec4<f32>(vec2<f32>(gid.xy) + vec2<f32>(0.5), 0.0, 1.0);
}

@compute @workgroup_size(8, 8, 1)
fn cs_base(@builtin(global_invocation_id) gid: vec3<u32>) {
    if f32(gid.x) >= p.a.y || f32(gid.y) >= p.a.y { return; }
    textureStore(dst, vec2<i32>(gid.xy), i32(p.a.x), filter_texel(src, cs_texel(gid)));
}

@compute @workgroup_size(8, 8, 1)
fn cs_own(@builtin(global_invocation_id) gid: vec3<u32>) {
    if f32(gid.x) >= p.a.y || f32(gid.y) >= p.a.y { return; }
    textureStore(dst, vec2<i32>(gid.xy), i32(p.a.x) + 6, filter_texel(src_own, cs_texel(gid)));
}

@compute @workgroup_size(8, 8, 1)
fn cs_pair(@builtin(global_invocation_id) gid: vec3<u32>) {
    if f32(gid.x) >= p.a.y || f32(gid.y) >= p.a.y { return; }
    textureStore(dst, vec2<i32>(gid.xy), i32(p.a.x), filter_texel(src, cs_texel(gid)));
    textureStore(dst, vec2<i32>(gid.xy), i32(p.a.x) + 6, filter_texel(src_own, cs_texel(gid)));
}

@compute @workgroup_size(8, 8, 1)
fn cs_dup(@builtin(global_invocation_id) gid: vec3<u32>) {
    if f32(gid.x) >= p.a.y || f32(gid.y) >= p.a.y { return; }
    let t = filter_texel(src, cs_texel(gid));
    textureStore(dst, vec2<i32>(gid.xy), i32(p.a.x), t);
    textureStore(dst, vec2<i32>(gid.xy), i32(p.a.x) + 6, t);
}
"#;
    let own = "@group(0) @binding(3) var src_own: texture_2d_array<f32>;\n";
    wgsl::compose(&[wgsl::FULLSCREEN_VS, wgsl::ANGLES, wgsl::IGN, &crate::classes::faces_wgsl(), include_str!("coat.wgsl"), own, cs])
}

/// The cube's faces (a layer set of the array: E8's, or E49's own after them).
const FACES: u32 = 6;
/// The filtered mips: 1 .. [`MIPS`].
const FILTERED: u32 = MIPS - 1;

/// The cube [`CoatFilter::record`] filters: its layer `array` (`format`, `size`²), the faces in `mask`, `tan_inv` and the first layer `base`.
#[derive(Clone, Copy)]
pub(crate) struct CoatCube<'a> {
    pub array: &'a wgpu::Texture,
    pub format: wgpu::TextureFormat,
    pub size: u32,
    pub mask: u8,
    pub tan_inv: f32,
    pub base: u32,
}

/// The player's layer set of [`CoatFilter::record_sets`]: its first layer `base`, the faces filtered from it (`filter`) and the faces
/// that are a copy of E8's filtered face (`copy`).
#[derive(Clone, Copy)]
pub(crate) struct OwnFaces {
    pub base: u32,
    pub filter: u8,
    pub copy: u8,
}

pub(crate) struct CoatFilter {
    module: wgpu::ShaderModule,
    layout: wgpu::BindGroupLayout,
    pipeline_layout: wgpu::PipelineLayout,
    sampler: wgpu::Sampler,
    pipelines: HashMap<wgpu::TextureFormat, wgpu::RenderPipeline>,
    /// one slot of [`Params`] per (mip 1.., face), `stride` apart (a dynamic offset)
    params: wgpu::Buffer,
    stride: u64,
    /// PERF: the cube size and the faces' `1 / tan(half fov)` the slots hold (they depend on nothing else, so both layer sets
    /// read the same slots and they are written once per cube, not per call: two calls of a frame no longer write the buffer
    /// twice before one submit)
    params_for: Option<(u32, u32)>,
    /// PERF: the views and bind groups of the cube's layer sets, made once per cube (the cube is a new texture when its size or
    /// format changes)
    sets: Vec<LayerSet>,
    /// ENHANCEMENT E49 (PERF, E8-FUSE): the two-target pipelines of [`Self::record_sets`] per format: `fs` into the first target (the
    /// second's writes masked off), `fs_second` into the second (the first's masked off)
    pair_pipelines: HashMap<wgpu::TextureFormat, (wgpu::RenderPipeline, wgpu::RenderPipeline)>,
    /// ENHANCEMENT E49 (PERF, E8-FUSE): the compute prefilter's layout, its four pipelines (base, own, pair, dup) and per filtered mip the
    /// bind group (both sets' source mip, the storage view of the mip; made for `cs_for`'s cube)
    cs: Option<(wgpu::BindGroupLayout, [wgpu::ComputePipeline; 4])>,
    cs_bg: Vec<wgpu::BindGroup>,
    cs_for: Option<wgpu::Texture>,
}

/// One layer set's (the six faces from `base`) views of the cube: the source mip of each filtered mip, bound, and the target of
/// each (filtered mip, face).
struct LayerSet {
    array: wgpu::Texture,
    base: u32,
    /// per filtered mip `m` (1..): the bind group reading mip `m - 1`
    src: Vec<wgpu::BindGroup>,
    /// per (filtered mip, face): mip `m` of layer `base + face`
    dst: Vec<wgpu::TextureView>,
}

impl CoatFilter {
    pub(crate) fn new(device: &wgpu::Device) -> Self {
        let module = gfx::wgsl_module(device, "coat prefilter", &source());
        let layout = gfx::bgl(device, "coat prefilter", &[gfx::bgl_float_array(0, true), gfx::bgl_sampler(1, wgpu::SamplerBindingType::Filtering), gfx::bgl_uniform_dynamic(2, std::mem::size_of::<Params>() as u64)]);
        let pipeline_layout = gfx::pipeline_layout(device, "coat prefilter", &[&layout]);
        let sampler = gfx::linear_clamp_sampler(device, Some("coat prefilter"));
        let stride = (device.limits().min_uniform_buffer_offset_alignment as u64).max(std::mem::size_of::<Params>() as u64);
        let params = device.create_buffer(&wgpu::BufferDescriptor { label: Some("coat prefilter params"), size: stride * (FILTERED * FACES) as u64, usage: wgpu::BufferUsages::UNIFORM | wgpu::BufferUsages::COPY_DST, mapped_at_creation: false });
        Self { module, layout, pipeline_layout, sampler, pipelines: HashMap::new(), params, stride, params_for: None, sets: Vec::new(), pair_pipelines: HashMap::new(), cs: None, cs_bg: Vec::new(), cs_for: None }
    }

    /// The slot of (filtered mip `m`, face `f`).
    fn slot(m: u32, f: u32) -> u32 {
        (m - 1) * FACES + f
    }

    /// The slots for a cube of `size`² with faces of `1 / tan(half fov)` = `tan_inv`: per mip its size, the lobe's residual width
    /// (the widths add like variances), the face.
    fn write_params(&mut self, belt: &mut wgpu::util::StagingBelt, encoder: &mut wgpu::CommandEncoder, size: u32, tan_inv: f32) {
        if self.params_for == Some((size, tan_inv.to_bits())) {
            return;
        }
        let mut data = vec![0u8; (self.stride * (FILTERED * FACES) as u64) as usize];
        for m in 1..MIPS {
            let (alpha, prev) = (MIP_ALPHA[m as usize], MIP_ALPHA[m as usize - 1]);
            let residual = (alpha * alpha - prev * prev).max(MIN_RESIDUAL_SQ).sqrt();
            for f in 0..FACES {
                let p = Params { a: [f as f32, (size >> m).max(1) as f32, residual, tan_inv], b: [SAMPLES[m as usize - 1], 0.0, 0.0, 0.0] };
                let o = (Self::slot(m, f) as u64 * self.stride) as usize;
                data[o..o + std::mem::size_of::<Params>()].copy_from_slice(bytemuck::bytes_of(&p));
            }
        }
        gfx::belt_write(belt, encoder, &self.params, &data);
        self.params_for = Some((size, tan_inv.to_bits()));
    }

    /// The views and bind groups of `array`'s layer set from `base` (made the first time; a new cube drops the old one's).
    fn layer_set(&mut self, device: &wgpu::Device, array: &wgpu::Texture, base: u32) -> usize {
        self.sets.retain(|s| s.array == *array);
        if let Some(i) = self.sets.iter().position(|s| s.base == base) {
            return i;
        }
        let src = (1..MIPS)
            .map(|m| {
                let view = array.create_view(&wgpu::TextureViewDescriptor { dimension: Some(wgpu::TextureViewDimension::D2Array), base_mip_level: m - 1, mip_level_count: Some(1), base_array_layer: base, array_layer_count: if base == 0 { None } else { Some(FACES) }, ..Default::default() });
                gfx::bind_group(device, "coat prefilter", &self.layout, &[
                        gfx::bg_view(0, &view),
                        gfx::bg_sampler(1, &self.sampler),
                        wgpu::BindGroupEntry { binding: 2, resource: wgpu::BindingResource::Buffer(wgpu::BufferBinding { buffer: &self.params, offset: 0, size: wgpu::BufferSize::new(std::mem::size_of::<Params>() as u64) }) },
                    ])
            })
            .collect();
        let dst = (1..MIPS)
            .flat_map(|m| (0..FACES).map(move |f| (m, f)))
            .map(|(m, f)| array.create_view(&wgpu::TextureViewDescriptor { dimension: Some(wgpu::TextureViewDimension::D2), base_mip_level: m, mip_level_count: Some(1), base_array_layer: base + f, array_layer_count: Some(1), ..Default::default() }))
            .collect();
        self.sets.push(LayerSet { array: array.clone(), base, src, dst });
        self.sets.len() - 1
    }

    /// ENHANCEMENT E49 (PERF, E8-FUSE): the coat's mips of both layer sets of the twelve-layer cube, one pass per (mip, face) where both
    /// are due: E8's faces in `cube.mask` (from layer 0), the player's in `own_filter` (filtered from layer `own_base`, their own set)
    /// and in `own_copy` (the same as E8's face: a copy of its filtered mips). A face due in both sets is one pass with two
    /// targets and two draws, each the single pass's shader alone (`fs` into the first target from E8's set, `fs_second` into the
    /// second from the player's set, or from E8's for a copy), so the texels are the two passes' / the copies' to the bit; a face due
    /// in one set only is that set's pass as [`Self::record`] draws it, and a copy not fused (its E8 face not filtered now, or a call
    /// that also filters a player's face) is copied after the passes (as the unfused path does). Each mip reads only the mip above it, so the faces' passes of one mip run in any order.
    pub(crate) fn record_sets(&mut self, device: &wgpu::Device, belt: &mut wgpu::util::StagingBelt, encoder: &mut wgpu::CommandEncoder, cube: CoatCube, own: OwnFaces) {
        let OwnFaces { base: own_base, filter: own_filter, copy: own_copy } = own;
        let CoatCube { array, format, size, mask, tan_inv, base } = cube;
        if mask == 0 && own_filter == 0 && own_copy == 0 {
            return;
        }
        self.write_params(belt, encoder, size, tan_inv);
        let (bs, os) = (self.layer_set(device, array, base), self.layer_set(device, array, own_base));
        let (module, pipeline_layout) = (&self.module, &self.pipeline_layout);
        let single = self.pipelines.entry(format).or_insert_with(|| Fullscreen::new("coat prefilter", pipeline_layout, module).build(device, &[gfx::target(format, None)])).clone();
        let (first, second) = self
            .pair_pipelines
            .entry(format)
            .or_insert_with(|| {
                let t = |a: bool| Some(wgpu::ColorTargetState { format, blend: None, write_mask: if a { wgpu::ColorWrites::ALL } else { wgpu::ColorWrites::empty() } });
                (Fullscreen::new("coat prefilter first", pipeline_layout, module).build(device, &[t(true), t(false)]), Fullscreen::new("coat prefilter second", pipeline_layout, module).fs("fs_second").build(device, &[t(false), t(true)]))
            })
            .clone();
        let (bset, oset) = (&self.sets[bs], &self.sets[os]);
        // a copy is fused only when none of the player's faces is filtered in this call: the unfused path copies after filtering them, so their
        // filter read a copied neighbour's mips as they were before the call (a cube's first frame, a refresh: all six faces at once)
        let dup = if own_filter == 0 { own_copy } else { 0 };
        let fused = mask & (own_filter | dup);
        for m in 1..MIPS {
            for f in 0..FACES {
                let bit = 1 << f;
                let slot = Self::slot(m, f);
                let offset = [slot * self.stride as u32];
                if fused & bit != 0 {
                    let ops = wgpu::Operations { load: wgpu::LoadOp::Clear(wgpu::Color::BLACK), store: wgpu::StoreOp::Store };
                    let att = [Some(wgpu::RenderPassColorAttachment { view: &bset.dst[slot as usize], depth_slice: None, resolve_target: None, ops }), Some(wgpu::RenderPassColorAttachment { view: &oset.dst[slot as usize], depth_slice: None, resolve_target: None, ops })];
                    let mut pass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor { label: Some("coat prefilter pair"), color_attachments: &att, depth_stencil_attachment: None, timestamp_writes: None, occlusion_query_set: None, multiview_mask: None });
                    pass.set_pipeline(&first);
                    pass.set_bind_group(0, &bset.src[m as usize - 1], &offset);
                    pass.draw(0..3, 0..1);
                    pass.set_pipeline(&second);
                    pass.set_bind_group(0, if own_filter & bit != 0 { &oset.src[m as usize - 1] } else { &bset.src[m as usize - 1] }, &offset);
                    pass.draw(0..3, 0..1);
                    continue;
                }
                for (set, due) in [(bset, mask), (oset, own_filter)] {
                    if due & bit == 0 {
                        continue;
                    }
                    let mut pass = gfx::color_pass_untimed(encoder, "coat prefilter", &set.dst[slot as usize], wgpu::LoadOp::Clear(wgpu::Color::BLACK));
                    pass.set_pipeline(&single);
                    pass.set_bind_group(0, &set.src[m as usize - 1], &offset);
                    pass.draw(0..3, 0..1);
                }
            }
        }
        // the copies of the player's faces whose E8 face was not filtered in this call (its mips are the ones filtered before)
        for f in 0..FACES {
            if own_copy & !fused & (1 << f) == 0 {
                continue;
            }
            for m in 1..MIPS {
                let s = (size >> m).max(1);
                encoder.copy_texture_to_texture(
                    wgpu::TexelCopyTextureInfo { texture: array, mip_level: m, origin: wgpu::Origin3d { x: 0, y: 0, z: base + f }, aspect: wgpu::TextureAspect::All },
                    wgpu::TexelCopyTextureInfo { texture: array, mip_level: m, origin: wgpu::Origin3d { x: 0, y: 0, z: own_base + f }, aspect: wgpu::TextureAspect::All },
                    wgpu::Extent3d { width: s, height: s, depth_or_array_layers: 1 },
                );
            }
        }
    }

    /// ENHANCEMENT E49 (PERF, E8-FUSE; a float cube made with storage use): [`Self::record_sets`] as one compute pass, a dispatch per
    /// (mip, face) of the faces due (both sets in one where both are, the same rule for the copies), then the copies not fused. Each
    /// texel is `filter_texel` at the pixel centre, as the fragment pass computes it (stills byte-identical); the dispatches of one
    /// pass run in order, a mip after the one it reads. Without compute: the render passes ([`Self::record_sets`]).
    pub(crate) fn record_sets_cs(&mut self, device: &wgpu::Device, belt: &mut wgpu::util::StagingBelt, encoder: &mut wgpu::CommandEncoder, cube: CoatCube, own: OwnFaces) {
        let OwnFaces { base: own_base, filter: own_filter, copy: own_copy } = own;
        let CoatCube { array, size, mask, tan_inv, base, .. } = cube;
        if mask == 0 && own_filter == 0 && own_copy == 0 {
            return;
        }
        self.write_params(belt, encoder, size, tan_inv);
        let cs = self.cs.get_or_insert_with(|| {
            let vis = wgpu::ShaderStages::COMPUTE;
            let tex = |binding| wgpu::BindGroupLayoutEntry { binding, visibility: vis, ty: wgpu::BindingType::Texture { sample_type: wgpu::TextureSampleType::Float { filterable: true }, view_dimension: wgpu::TextureViewDimension::D2Array, multisampled: false }, count: None };
            let layout = gfx::bgl(device, "coat prefilter cs", &[
                tex(0),
                wgpu::BindGroupLayoutEntry { binding: 1, visibility: vis, ty: wgpu::BindingType::Sampler(wgpu::SamplerBindingType::Filtering), count: None },
                wgpu::BindGroupLayoutEntry { binding: 2, visibility: vis, ty: wgpu::BindingType::Buffer { ty: wgpu::BufferBindingType::Uniform, has_dynamic_offset: true, min_binding_size: wgpu::BufferSize::new(std::mem::size_of::<Params>() as u64) }, count: None },
                tex(3),
                wgpu::BindGroupLayoutEntry { binding: 4, visibility: vis, ty: wgpu::BindingType::StorageTexture { access: wgpu::StorageTextureAccess::WriteOnly, format: wgpu::TextureFormat::Rgba16Float, view_dimension: wgpu::TextureViewDimension::D2Array }, count: None },
            ]);
            let pl = gfx::pipeline_layout(device, "coat prefilter cs", &[&layout]);
            let module = gfx::wgsl_module(device, "coat prefilter cs", &cs_source());
            let pipe = |e: &str| device.create_compute_pipeline(&wgpu::ComputePipelineDescriptor { label: Some("coat prefilter cs"), layout: Some(&pl), module: &module, entry_point: Some(e), compilation_options: Default::default(), cache: crate::shader_cache::pipeline_cache(device).as_ref() });
            (layout, [pipe("cs_base"), pipe("cs_own"), pipe("cs_pair"), pipe("cs_dup")])
        });
        if self.cs_for.as_ref() != Some(array) {
            let view = |m: u32, b: u32, n: Option<u32>| array.create_view(&wgpu::TextureViewDescriptor { dimension: Some(wgpu::TextureViewDimension::D2Array), base_mip_level: m, mip_level_count: Some(1), base_array_layer: b, array_layer_count: n, ..Default::default() });
            self.cs_bg = (1..MIPS)
                .map(|m| {
                    let (vb, vo, vd) = (view(m - 1, base, None), view(m - 1, own_base, Some(FACES)), view(m, 0, Some(2 * FACES)));
                    gfx::bind_group(device, "coat prefilter cs", &cs.0, &[
                        gfx::bg_view(0, &vb),
                        gfx::bg_sampler(1, &self.sampler),
                        wgpu::BindGroupEntry { binding: 2, resource: wgpu::BindingResource::Buffer(wgpu::BufferBinding { buffer: &self.params, offset: 0, size: wgpu::BufferSize::new(std::mem::size_of::<Params>() as u64) }) },
                        gfx::bg_view(3, &vo),
                        gfx::bg_view(4, &vd),
                    ])
                })
                .collect();
            self.cs_for = Some(array.clone());
        }
        let dup = if own_filter == 0 { own_copy } else { 0 };
        {
            let mut pass = encoder.begin_compute_pass(&wgpu::ComputePassDescriptor { label: Some("coat prefilter cs"), timestamp_writes: None });
            for m in 1..MIPS {
                let groups = ((size >> m).max(1)).div_ceil(8);
                for f in 0..FACES {
                    let bit = 1 << f;
                    let kind = match (mask & bit != 0, own_filter & bit != 0, dup & bit != 0) {
                        (true, true, _) => 2,
                        (true, false, true) => 3,
                        (true, false, false) => 0,
                        (false, true, _) => 1,
                        _ => continue,
                    };
                    pass.set_pipeline(&cs.1[kind]);
                    pass.set_bind_group(0, &self.cs_bg[m as usize - 1], &[Self::slot(m, f) * self.stride as u32]);
                    pass.dispatch_workgroups(groups, groups, 1);
                }
            }
        }
        for f in 0..FACES {
            if own_copy & !(mask & dup) & (1 << f) == 0 {
                continue;
            }
            for m in 1..MIPS {
                let s = (size >> m).max(1);
                encoder.copy_texture_to_texture(
                    wgpu::TexelCopyTextureInfo { texture: array, mip_level: m, origin: wgpu::Origin3d { x: 0, y: 0, z: base + f }, aspect: wgpu::TextureAspect::All },
                    wgpu::TexelCopyTextureInfo { texture: array, mip_level: m, origin: wgpu::Origin3d { x: 0, y: 0, z: own_base + f }, aspect: wgpu::TextureAspect::All },
                    wgpu::Extent3d { width: s, height: s, depth_or_array_layers: 1 },
                );
            }
        }
    }

    /// Filter mips 1.. of the faces in `mask` (bit `i` = face `i`) of `array` (`format`, `size`², [`MIPS`] mips, six layers),
    /// reading mip 0 and the mips filtered before; `tan_inv` = `1 / tan(half fov)` of a face. ENHANCEMENT E49: `base` = the first
    /// of the six layers (6: the player's faces of the twelve-layer cube; 0 = E8's cube as ever).
    pub(crate) fn record(&mut self, device: &wgpu::Device, belt: &mut wgpu::util::StagingBelt, encoder: &mut wgpu::CommandEncoder, cube: CoatCube) {
        let CoatCube { array, format, size, mask, tan_inv, base } = cube;
        if mask == 0 {
            return;
        }
        self.write_params(belt, encoder, size, tan_inv);
        let set = self.layer_set(device, array, base);
        let (module, pipeline_layout) = (&self.module, &self.pipeline_layout);
        let pipeline = self.pipelines.entry(format).or_insert_with(|| {
            Fullscreen::new("coat prefilter", pipeline_layout, module).build(device, &[gfx::target(format, None)])
        });
        let set = &self.sets[set];
        for m in 1..MIPS {
            for f in 0..FACES {
                if mask & (1 << f) == 0 {
                    continue;
                }
                let slot = Self::slot(m, f);
                let mut pass = gfx::color_pass_untimed(encoder, "coat prefilter", &set.dst[slot as usize], wgpu::LoadOp::Clear(wgpu::Color::BLACK));
                pass.set_pipeline(pipeline);
                pass.set_bind_group(0, &set.src[m as usize - 1], &[slot * self.stride as u32]);
                pass.draw(0..3, 0..1);
            }
        }
    }
}
