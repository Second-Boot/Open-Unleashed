//! **PLATFORM GLUE**: the setup screen's own small wgpu drawer (coloured quads and glyph quads, one pipeline), so the screen needs no
//! game data and none of the game renderer's start-up (which wants the HD pack, the shader cache and the enhancement state). It
//! draws into the window's surface, or into an offscreen image for `--setup-shot`.

use super::font::{ATLAS, Fonts};
use anyhow::{Context, Result};
use std::sync::Arc;

#[repr(C)]
#[derive(Clone, Copy, bytemuck::Pod, bytemuck::Zeroable)]
pub(crate) struct Vertex {
    pub pos: [f32; 2],
    pub uv: [f32; 2],
    pub color: [f32; 4],
}

const SHADER: &str = r#"
struct U { size: vec2<f32>, pad: vec2<f32> };
@group(0) @binding(0) var<uniform> u: U;
@group(0) @binding(1) var atlas: texture_2d<f32>;
@group(0) @binding(2) var samp: sampler;
struct VOut { @builtin(position) p: vec4<f32>, @location(0) uv: vec2<f32>, @location(1) c: vec4<f32> };
@vertex fn vs(@location(0) pos: vec2<f32>, @location(1) uv: vec2<f32>, @location(2) c: vec4<f32>) -> VOut {
    var o: VOut;
    o.p = vec4<f32>(pos.x / u.size.x * 2.0 - 1.0, 1.0 - pos.y / u.size.y * 2.0, 0.0, 1.0);
    o.uv = uv;
    o.c = c;
    return o;
}
@fragment fn fs(i: VOut) -> @location(0) vec4<f32> {
    let t = textureSampleLevel(atlas, samp, i.uv, 0.0);
    return i.c * t;
}
"#;

pub(crate) struct Gpu {
    device: wgpu::Device,
    queue: wgpu::Queue,
    surface: Option<(wgpu::Surface<'static>, wgpu::SurfaceConfiguration)>,
    /// PLATFORM GLUE (Android): what makes the surface again after the activity's pause destroyed it (the system's file
    /// picker over the app does that): the instance, the window, and the configuration the surface had
    instance: wgpu::Instance,
    window: Option<Arc<nfs_window::Window>>,
    saved: Option<wgpu::SurfaceConfiguration>,
    /// between `suspend` and `resume`: no frames (the native window is gone or going)
    paused: bool,
    format: wgpu::TextureFormat,
    pipeline: wgpu::RenderPipeline,
    bind: wgpu::BindGroup,
    uniform: wgpu::Buffer,
    atlas: wgpu::Texture,
    vbuf: wgpu::Buffer,
    vcap: u64,
    pub size: (u32, u32),
}

fn colour_format(caps: &[wgpu::TextureFormat]) -> wgpu::TextureFormat {
    // the colours are authored in sRGB bytes: a non-sRGB surface shows them as they are
    caps.iter().copied().find(|f| !f.is_srgb()).unwrap_or(caps[0])
}

impl Gpu {
    fn build(instance: &wgpu::Instance, surface: Option<wgpu::Surface<'static>>, size: (u32, u32)) -> Result<Self> {
        let adapter = pollster::block_on(instance.request_adapter(&wgpu::RequestAdapterOptions {
            power_preference: wgpu::PowerPreference::LowPower,
            compatible_surface: surface.as_ref(),
            force_fallback_adapter: false,
            apply_limit_buckets: false,
        }))
        .context("no suitable GPU adapter")?;
        // wgpu's default limits, lowered to what the adapter has: a Raspberry Pi 5 (15 inter-stage variables, textures up to 7680) lies
        // under two of them and would refuse the device. This screen needs far less than either
        let required_limits = wgpu::Limits::default().or_worse_values_from(&adapter.limits());
        let (device, queue) = pollster::block_on(adapter.request_device(&wgpu::DeviceDescriptor { label: Some("setup"), required_limits, ..Default::default() })).context("request device")?;
        let (surface, format) = match surface {
            Some(s) => {
                let caps = s.get_capabilities(&adapter);
                let format = colour_format(&caps.formats);
                let config = wgpu::SurfaceConfiguration {
                    usage: wgpu::TextureUsages::RENDER_ATTACHMENT,
                    format,
                    width: size.0.max(1),
                    height: size.1.max(1),
                    present_mode: wgpu::PresentMode::AutoVsync,
                    alpha_mode: caps.alpha_modes[0],
                    view_formats: vec![],
                    desired_maximum_frame_latency: 2,
                    color_space: wgpu::SurfaceColorSpace::default(),
                };
                s.configure(&device, &config);
                (Some((s, config)), format)
            }
            None => (None, wgpu::TextureFormat::Rgba8Unorm),
        };
        let module = device.create_shader_module(wgpu::ShaderModuleDescriptor { label: Some("setup"), source: wgpu::ShaderSource::Wgsl(SHADER.into()) });
        let vis = wgpu::ShaderStages::VERTEX_FRAGMENT;
        let layout = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("setup"),
            entries: &[
                wgpu::BindGroupLayoutEntry { binding: 0, visibility: vis, ty: wgpu::BindingType::Buffer { ty: wgpu::BufferBindingType::Uniform, has_dynamic_offset: false, min_binding_size: None }, count: None },
                wgpu::BindGroupLayoutEntry { binding: 1, visibility: wgpu::ShaderStages::FRAGMENT, ty: wgpu::BindingType::Texture { sample_type: wgpu::TextureSampleType::Float { filterable: true }, view_dimension: wgpu::TextureViewDimension::D2, multisampled: false }, count: None },
                wgpu::BindGroupLayoutEntry { binding: 2, visibility: wgpu::ShaderStages::FRAGMENT, ty: wgpu::BindingType::Sampler(wgpu::SamplerBindingType::Filtering), count: None },
            ],
        });
        let pl = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor { label: Some("setup"), bind_group_layouts: &[Some(&layout)], immediate_size: 0 });
        let attrs = wgpu::vertex_attr_array![0 => Float32x2, 1 => Float32x2, 2 => Float32x4];
        let pipeline = device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
            label: Some("setup"),
            layout: Some(&pl),
            vertex: wgpu::VertexState {
                module: &module,
                entry_point: Some("vs"),
                compilation_options: Default::default(),
                buffers: &[Some(wgpu::VertexBufferLayout { array_stride: std::mem::size_of::<Vertex>() as u64, step_mode: wgpu::VertexStepMode::Vertex, attributes: &attrs })],
            },
            fragment: Some(wgpu::FragmentState {
                module: &module,
                entry_point: Some("fs"),
                compilation_options: Default::default(),
                targets: &[Some(wgpu::ColorTargetState { format, blend: Some(wgpu::BlendState::ALPHA_BLENDING), write_mask: wgpu::ColorWrites::ALL })],
            }),
            primitive: wgpu::PrimitiveState::default(),
            depth_stencil: None,
            multisample: wgpu::MultisampleState::default(),
            multiview_mask: None,
            cache: None,
        });
        let atlas = device.create_texture(&wgpu::TextureDescriptor {
            label: Some("setup atlas"),
            size: wgpu::Extent3d { width: ATLAS, height: ATLAS, depth_or_array_layers: 1 },
            mip_level_count: 1,
            sample_count: 1,
            dimension: wgpu::TextureDimension::D2,
            format: wgpu::TextureFormat::Rgba8Unorm,
            usage: wgpu::TextureUsages::TEXTURE_BINDING | wgpu::TextureUsages::COPY_DST,
            view_formats: &[],
        });
        let sampler = device.create_sampler(&wgpu::SamplerDescriptor { mag_filter: wgpu::FilterMode::Linear, min_filter: wgpu::FilterMode::Linear, ..Default::default() });
        let uniform = device.create_buffer(&wgpu::BufferDescriptor { label: Some("setup size"), size: 16, usage: wgpu::BufferUsages::UNIFORM | wgpu::BufferUsages::COPY_DST, mapped_at_creation: false });
        let bind = Self::bind_group(&device, &layout, &uniform, &atlas, &sampler);
        let vcap = 1 << 16;
        let vbuf = device.create_buffer(&wgpu::BufferDescriptor { label: Some("setup quads"), size: vcap, usage: wgpu::BufferUsages::VERTEX | wgpu::BufferUsages::COPY_DST, mapped_at_creation: false });
        // a validation error is logged, never a panic: the setup screen has nothing worth ending the app for
        device.on_uncaptured_error(std::sync::Arc::new(|e| tracing::error!(error = %e, "setup screen: GPU error")));
        Ok(Self { device, queue, surface, instance: instance.clone(), window: None, saved: None, paused: false, format, pipeline, bind, uniform, atlas, vbuf, vcap, size })
    }

    fn bind_group(device: &wgpu::Device, layout: &wgpu::BindGroupLayout, uniform: &wgpu::Buffer, atlas: &wgpu::Texture, sampler: &wgpu::Sampler) -> wgpu::BindGroup {
        let view = atlas.create_view(&Default::default());
        device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("setup"),
            layout,
            entries: &[
                wgpu::BindGroupEntry { binding: 0, resource: uniform.as_entire_binding() },
                wgpu::BindGroupEntry { binding: 1, resource: wgpu::BindingResource::TextureView(&view) },
                wgpu::BindGroupEntry { binding: 2, resource: wgpu::BindingResource::Sampler(sampler) },
            ],
        })
    }

    /// A drawer for the window (its surface).
    pub fn for_window(window: Arc<nfs_window::Window>) -> Result<Self> {
        let size = window.inner_size();
        let instance = wgpu::Instance::new(wgpu::InstanceDescriptor { backend_options: wgpu::BackendOptions::default().with_env(), ..wgpu::InstanceDescriptor::new_with_display_handle(Box::new(window.clone())) });
        let surface = instance.create_surface(window.clone()).context("create surface")?;
        let mut g = Self::build(&instance, Some(surface), (size.width, size.height))?;
        g.window = Some(window);
        Ok(g)
    }

    /// A drawer with no window (`--setup-shot`).
    pub fn offscreen(w: u32, h: u32) -> Result<Self> {
        let instance = wgpu::Instance::new(wgpu::InstanceDescriptor { backend_options: wgpu::BackendOptions::default().with_env(), ..wgpu::InstanceDescriptor::new_without_display_handle() });
        Self::build(&instance, None, (w, h))
    }

    pub fn resize(&mut self, w: u32, h: u32) {
        self.size = (w, h);
        if self.paused {
            if let Some(c) = self.saved.as_mut() {
                c.width = w.max(1);
                c.height = h.max(1);
            }
            return;
        }
        if let Some((s, c)) = self.surface.as_mut() {
            c.width = w.max(1);
            c.height = h.max(1);
            s.configure(&self.device, c);
        }
    }

    /// The glyph atlas and the quads' buffer for this frame.
    fn upload(&mut self, fonts: &mut Fonts, verts: &[Vertex]) {
        if fonts.dirty {
            fonts.dirty = false;
            self.queue.write_texture(
                wgpu::TexelCopyTextureInfo { texture: &self.atlas, mip_level: 0, origin: wgpu::Origin3d::ZERO, aspect: wgpu::TextureAspect::All },
                &fonts.pixels,
                wgpu::TexelCopyBufferLayout { offset: 0, bytes_per_row: Some(ATLAS * 4), rows_per_image: Some(ATLAS) },
                wgpu::Extent3d { width: ATLAS, height: ATLAS, depth_or_array_layers: 1 },
            );
        }
        let bytes: &[u8] = bytemuck::cast_slice(verts);
        if bytes.len() as u64 > self.vcap {
            self.vcap = (bytes.len() as u64).next_power_of_two();
            self.vbuf = self.device.create_buffer(&wgpu::BufferDescriptor { label: Some("setup quads"), size: self.vcap, usage: wgpu::BufferUsages::VERTEX | wgpu::BufferUsages::COPY_DST, mapped_at_creation: false });
        }
        self.queue.write_buffer(&self.vbuf, 0, bytes);
        let (w, h) = self.size;
        self.queue.write_buffer(&self.uniform, 0, bytemuck::cast_slice(&[w as f32, h as f32, 0.0, 0.0]));
    }

    fn pass(&self, encoder: &mut wgpu::CommandEncoder, view: &wgpu::TextureView, clear: [f32; 4], count: u32) {
        let c = wgpu::Color { r: f64::from(clear[0]), g: f64::from(clear[1]), b: f64::from(clear[2]), a: 1.0 };
        let mut pass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
            label: Some("setup"),
            color_attachments: &[Some(wgpu::RenderPassColorAttachment { view, depth_slice: None, resolve_target: None, ops: wgpu::Operations { load: wgpu::LoadOp::Clear(c), store: wgpu::StoreOp::Store } })],
            depth_stencil_attachment: None,
            timestamp_writes: None,
            occlusion_query_set: None,
            multiview_mask: None,
        });
        pass.set_pipeline(&self.pipeline);
        pass.set_bind_group(0, &self.bind, &[]);
        pass.set_vertex_buffer(0, self.vbuf.slice(..));
        pass.draw(0..count, 0..1);
    }

    /// PLATFORM GLUE: the app leaves the screen (Android destroys the native window with the activity's pause: the system's
    /// picker over the app, the home key). The surface goes; no frames until [`Self::resume`].
    pub fn suspend(&mut self) {
        self.paused = true;
        if let Some((_, c)) = self.surface.take() {
            self.saved = Some(c);
        }
    }

    /// PLATFORM GLUE: back on the screen: a new surface of the window's new native window, configured as the old one was
    /// (at the window's current size).
    pub fn resume(&mut self) {
        self.paused = false;
        let (Some(window), Some(mut c)) = (self.window.clone(), self.saved.take()) else { return };
        match self.instance.create_surface(window.clone()) {
            Ok(s) => {
                let size = window.inner_size();
                if size.width > 0 && size.height > 0 {
                    c.width = size.width;
                    c.height = size.height;
                    self.size = (size.width, size.height);
                }
                s.configure(&self.device, &c);
                self.surface = Some((s, c));
                tracing::info!("setup screen: surface made again");
            }
            Err(e) => {
                tracing::error!(error = %e, "setup screen: the surface could not be made again");
                self.saved = Some(c);
            }
        }
    }

    /// One frame to the window. A lost / outdated / hidden surface skips the frame (reconfigured at the next).
    pub fn present(&mut self, fonts: &mut Fonts, verts: &[Vertex], clear: [f32; 4]) {
        if self.paused {
            return;
        }
        self.upload(fonts, verts);
        let Some((surface, config)) = self.surface.as_ref() else { return };
        let frame = match surface.get_current_texture() {
            wgpu::CurrentSurfaceTexture::Success(f) | wgpu::CurrentSurfaceTexture::Suboptimal(f) => f,
            wgpu::CurrentSurfaceTexture::Lost | wgpu::CurrentSurfaceTexture::Outdated => {
                // Android: the native window may already be gone (the pause's event still on its way): configuring the dead
                // surface is a validation error, so it waits for the resume's new surface instead
                #[cfg(target_os = "android")]
                {
                    use wgpu::rwh::HasWindowHandle;
                    if self.window.as_ref().is_some_and(|w| w.window_handle().is_err()) {
                        return;
                    }
                }
                surface.configure(&self.device, config);
                return;
            }
            _ => return,
        };
        let view = frame.texture.create_view(&Default::default());
        let mut encoder = self.device.create_command_encoder(&Default::default());
        self.pass(&mut encoder, &view, clear, verts.len() as u32);
        self.queue.submit([encoder.finish()]);
        self.queue.present(frame);
    }

    /// One frame into an RGBA image of the current size (`--setup-shot`).
    pub fn render_rgba(&mut self, fonts: &mut Fonts, verts: &[Vertex], clear: [f32; 4]) -> Vec<u8> {
        self.upload(fonts, verts);
        let (w, h) = self.size;
        let tex = self.device.create_texture(&wgpu::TextureDescriptor {
            label: Some("setup shot"),
            size: wgpu::Extent3d { width: w, height: h, depth_or_array_layers: 1 },
            mip_level_count: 1,
            sample_count: 1,
            dimension: wgpu::TextureDimension::D2,
            format: self.format,
            usage: wgpu::TextureUsages::RENDER_ATTACHMENT | wgpu::TextureUsages::COPY_SRC,
            view_formats: &[],
        });
        let view = tex.create_view(&Default::default());
        let row = (w * 4).next_multiple_of(256);
        let buf = self.device.create_buffer(&wgpu::BufferDescriptor { label: Some("setup shot"), size: u64::from(row) * u64::from(h), usage: wgpu::BufferUsages::COPY_DST | wgpu::BufferUsages::MAP_READ, mapped_at_creation: false });
        let mut encoder = self.device.create_command_encoder(&Default::default());
        self.pass(&mut encoder, &view, clear, verts.len() as u32);
        encoder.copy_texture_to_buffer(
            wgpu::TexelCopyTextureInfo { texture: &tex, mip_level: 0, origin: wgpu::Origin3d::ZERO, aspect: wgpu::TextureAspect::All },
            wgpu::TexelCopyBufferInfo { buffer: &buf, layout: wgpu::TexelCopyBufferLayout { offset: 0, bytes_per_row: Some(row), rows_per_image: Some(h) } },
            wgpu::Extent3d { width: w, height: h, depth_or_array_layers: 1 },
        );
        self.queue.submit([encoder.finish()]);
        buf.slice(..).map_async(wgpu::MapMode::Read, |_| {});
        let _ = self.device.poll(wgpu::PollType::wait_indefinitely());
        let data = buf.slice(..).get_mapped_range().expect("mapped range");
        let mut out = Vec::with_capacity((w * h * 4) as usize);
        for y in 0..h {
            out.extend_from_slice(&data[(y * row) as usize..(y * row + w * 4) as usize]);
        }
        out
    }
}
