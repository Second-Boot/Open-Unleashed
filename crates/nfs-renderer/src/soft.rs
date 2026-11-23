//! ENHANCEMENT E12 — soft particles: the depth of the opaque part of a 3D pass, handed to the
//! blended particle draws as a readable image (`soft.wgsl` converts it, `shader.wgsl` fades with it).

use crate::gfx::{self, Fullscreen, Keyed};
use crate::wgsl;

pub(crate) const SOFT_FORMAT: wgpu::TextureFormat = wgpu::TextureFormat::R32Float;

/// The converter pipelines (single-sample depth / multisampled depth, one each) and the images they
/// write, one per pass size (kept; a resize or a scale change makes another).
/// The pass's shader: `soft.wgsl` with the full-screen triangle (`wgsl.rs`).
pub(crate) fn source() -> String {
    wgsl::compose(&[wgsl::FULLSCREEN_VS, include_str!("soft.wgsl")])
}

pub(crate) struct SoftDepth {
    pipe_1: wgpu::RenderPipeline,
    pipe_ms: wgpu::RenderPipeline,
    /// ENHANCEMENT E14 (E14-PERF): the multisampled converter that also writes the farthest sample (made at first use)
    pipe_minmax: Option<wgpu::RenderPipeline>,
    module: wgpu::ShaderModule,
    layout_1: wgpu::BindGroupLayout,
    layout_ms: wgpu::BindGroupLayout,
    /// per pass size: the image and the converter's bind group over the depth it last read
    images: std::collections::HashMap<(u32, u32), (wgpu::TextureView, Keyed<(wgpu::TextureView, bool), wgpu::BindGroup>)>,
    /// ENHANCEMENT E14 (E14-PERF): per pass size, the farthest sample's image
    far: std::collections::HashMap<(u32, u32), wgpu::TextureView>,
}

/// More pass sizes than this and the images are dropped (a window being dragged).
const MAX_SIZES: usize = 6;

impl SoftDepth {
    pub(crate) fn new(device: &wgpu::Device) -> Self {
        let module = gfx::wgsl_module(device, "soft depth", &source());
        let layout = |multisampled: bool| {
            gfx::bgl(device, "soft depth", &[gfx::bgl_depth(if multisampled { 0 } else { 1 }, multisampled)])
        };
        let (layout_1, layout_ms) = (layout(false), layout(true));
        let pipe = |label: &str, fs: &str, bgl: &wgpu::BindGroupLayout| {
            let pl = gfx::pipeline_layout(device, label, &[bgl]);
            Fullscreen::new(label, &pl, &module).fs(fs).build(device, &[gfx::target(SOFT_FORMAT, None)])
        };
        let (pipe_1, pipe_ms) = (pipe("soft depth 1", "fs_1", &layout_1), pipe("soft depth ms", "fs_ms", &layout_ms));
        Self { pipe_1, pipe_ms, pipe_minmax: None, module, layout_1, layout_ms, images: Default::default(), far: Default::default() }
    }

    /// Convert `depth` (the pass's depth, `multisampled` or not) into the image of `width × height`
    /// and return that image's view. Records one small full-screen pass into `encoder`.
    pub(crate) fn convert(&mut self, device: &wgpu::Device, encoder: &mut wgpu::CommandEncoder, depth: &wgpu::TextureView, multisampled: bool, width: u32, height: u32) -> wgpu::TextureView {
        if self.images.len() > MAX_SIZES && !self.images.contains_key(&(width, height)) {
            self.images.clear();
            self.far.clear();
        }
        let (view, bg) = self.images.entry((width, height)).or_insert_with(|| (gfx::texture_2d(device, "soft depth", width, height, SOFT_FORMAT, gfx::RT_USAGE).create_view(&Default::default()), Keyed::default()));
        let (pipe, layout, binding) = if multisampled { (&self.pipe_ms, &self.layout_ms, 0) } else { (&self.pipe_1, &self.layout_1, 1) };
        let bg = bg.get((depth.clone(), multisampled), || gfx::bind_group(device, "soft depth", layout, &[gfx::bg_view(binding, depth)]));
        gfx::fullscreen_pass(encoder, "soft depth pass", "soft depth convert", view, wgpu::LoadOp::Clear(wgpu::Color::WHITE), pipe, &[bg]);
        view.clone()
    }

    /// ENHANCEMENT E14 (E14-PERF, the folded apply): as [`Self::convert`] of a multisampled `depth`, the nearest sample into the
    /// same image (the same values: E12's particles read it), and the farthest one into a second image; returns both views.
    pub(crate) fn convert_minmax(&mut self, device: &wgpu::Device, encoder: &mut wgpu::CommandEncoder, depth: &wgpu::TextureView, width: u32, height: u32) -> (wgpu::TextureView, wgpu::TextureView) {
        if self.images.len() > MAX_SIZES && !self.images.contains_key(&(width, height)) {
            self.images.clear();
            self.far.clear();
        }
        let (view, bg) = self.images.entry((width, height)).or_insert_with(|| (gfx::texture_2d(device, "soft depth", width, height, SOFT_FORMAT, gfx::RT_USAGE).create_view(&Default::default()), Keyed::default()));
        let far = self.far.entry((width, height)).or_insert_with(|| gfx::texture_2d(device, "soft depth far", width, height, SOFT_FORMAT, gfx::RT_USAGE).create_view(&Default::default()));
        let layout = &self.layout_ms;
        let bg = bg.get((depth.clone(), true), || gfx::bind_group(device, "soft depth", layout, &[gfx::bg_view(0, depth)]));
        let module = &self.module;
        let pipe = self.pipe_minmax.get_or_insert_with(|| {
            let pl = gfx::pipeline_layout(device, "soft depth minmax", &[layout]);
            Fullscreen::new("soft depth minmax", &pl, module).fs("fs_ms_minmax").build(device, &[gfx::target(SOFT_FORMAT, None), gfx::target(SOFT_FORMAT, None)])
        });
        let white = wgpu::Operations { load: wgpu::LoadOp::Clear(wgpu::Color::WHITE), store: wgpu::StoreOp::Store };
        let att = |v| Some(wgpu::RenderPassColorAttachment { view: v, resolve_target: None, ops: white, depth_slice: None });
        let mut pass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
            label: Some("soft depth minmax pass"),
            color_attachments: &[att(&*view), att(&*far)],
            depth_stencil_attachment: None,
            timestamp_writes: crate::prof::rp("soft depth convert"),
            occlusion_query_set: None,
            multiview_mask: None,
        });
        pass.set_pipeline(pipe);
        pass.set_bind_group(0, &*bg, &[]);
        pass.draw(0..3, 0..1);
        drop(pass);
        (view.clone(), far.clone())
    }
}
