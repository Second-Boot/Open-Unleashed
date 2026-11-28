//! ENHANCEMENT E23 (E23-LOWRES, at level 2, "normal"): the street lamps' light of the main view's opaque track items worked out at
//! quarter size, read by the mesh shader instead of its loop, in a frame whose gate is open. TEST GLUE `NFS_E23_LOWRES=0` (`dbg::LampLow`)
//! turns it off: the loop everywhere, as before.
//!
//! * the gate ([`LampGate`]): the lamps' estimated share of the view (each lit lamp's reach as a disc on the screen, the lower half,
//!   summed), opened after it stays at or over `GATE_ON` for `GATE_OPEN_S`, closed after it stays under `GATE_OFF` for `GATE_CLOSE_S`
//!   (wall time); a closed gate is the loop's frame (no pass, every item its loop variant, `globals.soft.w` 0);
//! * a prepass draws the frame's opaque track receivers (`Core::write_objects` picks them: opaque stage, depth test, not a double
//!   draw, `soft.z` a track item) into a reduced-size target: the world point and the normal per texel (`fs_lamp_gbuf`, the
//!   alpha-tested ones `fs_lamp_gbuf_cut`), with the main view's own clip transform (`vs_main`) and its cull modes;
//! * a full-screen light pass (`fs_lamp_low`) runs `lamp_light` (built without the per-item masks: every lamp of the frame, E47's
//!   lookup inside) at each texel's point with the track's floor; a texel the prepass left empty takes a drawn neighbour's surface;
//! * those items draw with their variant without the lamps' loop and with the `LAMPTEX` part (`fill::ItemVariant` bit 4), which reads
//!   the light back with one bilinear sample (`lamp_low_fetch`); every other receiver keeps its variant without the read.
//!
//! E23 below level 2, E23 off, `NFS_ENH=off` or `NFS_E23_LOWRES=0`: nothing of it exists (no part, no pass, the loop's shaders and
//! frame). The picture differs from the loop's where the gate is open (the light is taken at the reduced size).

use super::*;
use crate::classes::feat;
use crate::gfx;

/// The prepass's world points (xyz, w 1 = a track item drawn) and normals; the light pass's output (`lamp_light`'s rgb + w)
const POS_FORMAT: wgpu::TextureFormat = wgpu::TextureFormat::Rgba32Float;
const NRM_FORMAT: wgpu::TextureFormat = wgpu::TextureFormat::Rgba16Float;
const LIGHT_FORMAT: wgpu::TextureFormat = wgpu::TextureFormat::Rgba16Float;

/// The pass's pipelines and targets.
pub(super) struct LampLowPass {
    /// the mesh shader's parts the pipelines were built from
    feats: u32,
    /// the prepass's pipelines: cull mode (`pipelines::Cull` order) x alpha-tested
    prepass: Vec<wgpu::RenderPipeline>,
    light: wgpu::RenderPipeline,
    gbuf_layout: wgpu::BindGroupLayout,
    targets: Option<Targets>,
}

struct Targets {
    size: (u32, u32),
    pos: wgpu::TextureView,
    nrm: wgpu::TextureView,
    depth: wgpu::TextureView,
    light: wgpu::TextureView,
    gbuf_bg: wgpu::BindGroup,
    /// the main pass's globals bind group with `light` / `pos` bound, and the plain one it was made from
    globals: Option<(wgpu::BindGroup, wgpu::BindGroup)>,
}

impl LampLowPass {
    fn new(device: &wgpu::Device, mesh_layout: &wgpu::PipelineLayout, globals_layout: &wgpu::BindGroupLayout, feats: u32) -> Self {
        let module = gfx::wgsl_module(device, "E23 lamp light shader", &crate::classes::mesh_shader_source(feats));
        let gbuf_layout = gfx::bgl(device, "E23 lamp light gbuf", &[gfx::bgl_float(10, false), gfx::bgl_float(11, false)]);
        let mut prepass = Vec::new();
        for cull in [Some(wgpu::Face::Back), None, Some(wgpu::Face::Front)] {
            for cut in [false, true] {
                prepass.push(device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
                    label: Some("E23 lamp light prepass"),
                    layout: Some(mesh_layout),
                    vertex: wgpu::VertexState {
                        module: &module,
                        entry_point: Some("vs_main"),
                        compilation_options: Default::default(),
                        buffers: &[Some(wgpu::VertexBufferLayout {
                            array_stride: std::mem::size_of::<Vertex>() as u64,
                            step_mode: wgpu::VertexStepMode::Vertex,
                            attributes: &wgpu::vertex_attr_array![0 => Float32x3, 1 => Float32x3, 2 => Float32x2, 3 => Float32x4],
                        })],
                    },
                    fragment: Some(wgpu::FragmentState {
                        module: &module,
                        entry_point: Some(if cut { "fs_lamp_gbuf_cut" } else { "fs_lamp_gbuf" }),
                        compilation_options: Default::default(),
                        targets: &[Some(POS_FORMAT.into()), Some(NRM_FORMAT.into())],
                    }),
                    primitive: wgpu::PrimitiveState { topology: wgpu::PrimitiveTopology::TriangleList, front_face: wgpu::FrontFace::Cw, cull_mode: cull, ..Default::default() },
                    depth_stencil: Some(wgpu::DepthStencilState {
                        format: DEPTH_FORMAT,
                        depth_write_enabled: Some(true),
                        depth_compare: Some(wgpu::CompareFunction::LessEqual),
                        stencil: Default::default(),
                        bias: Default::default(),
                    }),
                    multisample: Default::default(),
                    multiview_mask: None,
                    cache: crate::shader_cache::pipeline_cache(device).as_ref(),
                }));
            }
        }
        let light_layout = gfx::pipeline_layout(device, "E23 lamp light light layout", &[globals_layout, &gbuf_layout]);
        let light = device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
            label: Some("E23 lamp light light"),
            layout: Some(&light_layout),
            vertex: wgpu::VertexState { module: &module, entry_point: Some("vs_lamp_low"), compilation_options: Default::default(), buffers: &[] },
            fragment: Some(wgpu::FragmentState { module: &module, entry_point: Some("fs_lamp_low"), compilation_options: Default::default(), targets: &[Some(LIGHT_FORMAT.into())] }),
            primitive: Default::default(),
            depth_stencil: None,
            multisample: Default::default(),
            multiview_mask: None,
            cache: crate::shader_cache::pipeline_cache(device).as_ref(),
        });
        tracing::info!(parts = format_args!("{feats:#06x}"), "E23 lamp light pipelines built");
        Self { feats, prepass, light, gbuf_layout, targets: None }
    }

    fn targets(&mut self, device: &wgpu::Device, size: (u32, u32)) -> &mut Targets {
        if self.targets.as_ref().is_none_or(|t| t.size != size) {
            let (w, h) = size;
            let view = |label, format, usage| gfx::texture_2d(device, label, w, h, format, usage).create_view(&Default::default());
            let pos = view("E23 lamp light points", POS_FORMAT, gfx::RT_USAGE);
            let nrm = view("E23 lamp light normals", NRM_FORMAT, gfx::RT_USAGE);
            let depth = view("E23 lamp light depth", DEPTH_FORMAT, wgpu::TextureUsages::RENDER_ATTACHMENT);
            let light = view("E23 lamp light light", LIGHT_FORMAT, gfx::RT_USAGE);
            let gbuf_bg = device.create_bind_group(&wgpu::BindGroupDescriptor {
                label: Some("E23 lamp light gbuf"),
                layout: &self.gbuf_layout,
                entries: &[wgpu::BindGroupEntry { binding: 10, resource: wgpu::BindingResource::TextureView(&pos) }, wgpu::BindGroupEntry { binding: 11, resource: wgpu::BindingResource::TextureView(&nrm) }],
            });
            tracing::info!(w, h, "E23 lamp light targets");
            self.targets = Some(Targets { size, pos, nrm, depth, light, gbuf_bg, globals: None });
        }
        self.targets.as_mut().expect("targets made")
    }
}

impl Core {
    /// TEST GLUE (E23-LOWRES): this frame's divisor: the switch's, in the race's main view (not the mirror, an environment face, a
    /// temporal view or a 2-D pass) with the lamps on and the part in the shaders; 0 = no pass this frame.
    pub(super) fn lamp_low_div(&mut self, scene: &Scene, camera: &Camera, aspect: f32, with_sprites: bool, depth_far: f32, temporal: bool, lamps_on: bool, n: usize) -> u32 {
        let glue = crate::dbg::flags().lamp_low;
        let div = glue.div;
        let on = div > 0
            && lamps_on
            && n > 0
            && !with_sprites
            && depth_far == VIEW_FAR
            && !temporal
            && !self.modes.no_reflections
            && !self.env.building
            && crate::classes::mesh_features(&self.enhancements) & feat::LAMPTEX != 0;
        // (the pass's pipelines are built on a thread of their own from the first main-view frame with the glue on; the gate opens
        // only once they are there: no frame waits for them)
        let main = n > 0 && !with_sprites && depth_far == VIEW_FAR && !temporal && !self.modes.no_reflections && !self.env.building;
        let ready = div > 0 && main && crate::classes::mesh_features(&self.enhancements) & feat::LAMPTEX != 0 && self.lamp_low_ready();
        if !on {
            // (a main-view frame without lamps closes the gate at once: nothing to light; the mirror's and the faces' frames leave it)
            if !lamps_on && n > 0 && !with_sprites && depth_far == VIEW_FAR && !temporal && !self.modes.no_reflections && !self.env.building {
                self.lamp_gate = LampGate::default();
            }
            return 0;
        }
        let share = lamp_view_share(scene, camera, aspect);
        let open = glue.no_gate || self.lamp_gate.frame(share, glue.on_pct.map_or(GATE_ON, |p| p as f32 / 100.0), glue.off_pct.map_or(GATE_OFF, |p| p as f32 / 100.0));
        if open != self.lamp_gate_was {
            self.lamp_gate_was = open;
            tracing::info!(open, share, ready, "E23 lamp light gate flips");
        }
        if glue.gate_log {
            use std::sync::atomic::{AtomicU32, Ordering::Relaxed};
            static FRAMES: AtomicU32 = AtomicU32::new(0);
            if FRAMES.fetch_add(1, Relaxed) % 60 == 0 {
                tracing::info!(share, open, lamps = scene.lamps.n, "E23 lamp light gate (TEST GLUE)");
            }
        }
        if open && ready && (self.lamp_low_sets || glue.no_gate) { div } else { 0 }
    }

    /// TEST GLUE (E23-LOWRES): whether the pass's pipelines for this switch set are built; starts their build on a thread of its own
    /// (once per set of parts) when they are not.
    fn lamp_low_ready(&mut self) -> bool {
        let feats = crate::classes::mesh_features(&self.enhancements) & (feat::LAMPS | feat::LSHAD | feat::LAMPTEX);
        if self.lamp_low.as_ref().is_some_and(|p| p.feats == feats) {
            return true;
        }
        if let Some((f, rx)) = &self.lamp_low_build {
            if *f == feats {
                if let Ok(p) = rx.try_recv() {
                    self.lamp_low = Some(p);
                    self.lamp_low_build = None;
                    return true;
                }
                return false;
            }
        }
        let (tx, rx) = std::sync::mpsc::channel();
        let (device, mesh, globals) = (self.device.clone(), self.layouts.mesh.clone(), self.layouts.globals.clone());
        std::thread::spawn(move || {
            let _ = tx.send(LampLowPass::new(&device, &mesh, &globals, feats));
        });
        self.lamp_low_build = Some((feats, rx));
        false
    }

    /// TEST GLUE (E23-LOWRES): the prepass of `items` (the frame's picked opaque track receivers, in order) and the light pass at
    /// 1 / `div` of `size`; returns the main pass's globals bind group with the light bound.
    pub(super) fn lamp_low_pass(&mut self, encoder: &mut wgpu::CommandEncoder, draws: &[ItemDraw], items: &[u32], size: (u32, u32), div: u32) -> wgpu::BindGroup {
        let mut p = self.lamp_low.take().expect("the gate opens only with the pipelines built");
        let low = (size.0.div_ceil(div), size.1.div_ceil(div));
        let (pre, light_pipe) = (&p.prepass, &p.light);
        // (the borrow of the pipelines and of the targets apart)
        let pre: Vec<wgpu::RenderPipeline> = pre.clone();
        let light_pipe = light_pipe.clone();
        let t = p.targets(&self.device, low);
        {
            let clear = wgpu::Operations { load: wgpu::LoadOp::Clear(wgpu::Color::TRANSPARENT), store: wgpu::StoreOp::Store };
            let mut pass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
                label: Some("E23 lamp light prepass"),
                color_attachments: &[Some(wgpu::RenderPassColorAttachment { view: &t.pos, depth_slice: None, resolve_target: None, ops: clear }), Some(wgpu::RenderPassColorAttachment { view: &t.nrm, depth_slice: None, resolve_target: None, ops: clear })],
                depth_stencil_attachment: Some(wgpu::RenderPassDepthStencilAttachment { view: &t.depth, depth_ops: Some(wgpu::Operations { load: wgpu::LoadOp::Clear(1.0), store: wgpu::StoreOp::Discard }), stencil_ops: None }),
                timestamp_writes: crate::prof::rp("E23 lamp light prepass"),
                occlusion_query_set: None,
                multiview_mask: None,
            });
            if !items.is_empty() {
                pass.set_viewport(0.0, 0.0, size.0 as f32 / div as f32, size.1 as f32 / div as f32, 0.0, 1.0);
                pass.set_bind_group(0, &self.globals_bg, &[]);
                pass.set_bind_group(1, &self.object_bg, &[]);
                // (the mesh layout's sky map group is 2, the material's 3: `shader.wgsl`)
                pass.set_bind_group(2, self.sky_bgs[self.res.white.0 as usize].as_ref().expect("white sky bind group"), &[]);
                let (mut cur_pipe, mut cur_mat, mut cur_vb, mut cur_ib, mut cur_mesh) = (usize::MAX, u32::MAX, u32::MAX, u32::MAX, u32::MAX);
                let pipe_of = |d: &ItemDraw| (d.group.cull as usize) * 2 + usize::from(d.group.group != pipelines::Group::Solid);
                let mut i = 0;
                while i < items.len() {
                    let idx = items[i];
                    let d = &draws[idx as usize];
                    let pi = pipe_of(d);
                    let mut n = 1u32;
                    while let Some(&next) = items.get(i + n as usize) {
                        let d2 = &draws[next as usize];
                        if next != idx + n || d2.mesh != d.mesh || pipe_of(d2) != pi || d2.material != d.material {
                            break;
                        }
                        n += 1;
                    }
                    if cur_pipe != pi {
                        pass.set_pipeline(&pre[pi]);
                        cur_pipe = pi;
                    }
                    if cur_mat != d.material {
                        pass.set_bind_group(3, &self.res.materials[(d.material >> 1) as usize].bind_group, &[]);
                        cur_mat = d.material;
                    }
                    let mesh = &self.res.meshes[d.mesh as usize];
                    if self.base_vertex {
                        if cur_vb != mesh.vb_serial {
                            pass.set_vertex_buffer(0, mesh.vertex_buf.slice(..));
                            cur_vb = mesh.vb_serial;
                        }
                        if cur_ib != mesh.ib_serial {
                            pass.set_index_buffer(mesh.index_buf.slice(..), wgpu::IndexFormat::Uint32);
                            cur_ib = mesh.ib_serial;
                        }
                        let first_index = (mesh.index_offset / 4) as u32;
                        pass.draw_indexed(first_index..first_index + mesh.index_count, (mesh.vertex_offset / VERTEX_STRIDE) as i32, idx..idx + n);
                    } else {
                        if cur_mesh != d.mesh {
                            mesh.bind(&mut pass);
                            cur_mesh = d.mesh;
                        }
                        pass.draw_indexed(0..mesh.index_count, 0, idx..idx + n);
                    }
                    i += n as usize;
                }
            }
        }
        {
            let mut pass = gfx::color_pass(encoder, "E23 lamp light light", "E23 lamp light light", &t.light, wgpu::LoadOp::Clear(wgpu::Color::TRANSPARENT));
            gfx::draw_fullscreen(&mut pass, &light_pipe, &[&self.globals_bg, &t.gbuf_bg]);
        }
        let bg = match &t.globals {
            Some((base, bg)) if *base == self.globals_bg => bg.clone(),
            _ => {
                let bg = self.make_globals_bg_with(None, Some(&t.light));
                t.globals = Some((self.globals_bg.clone(), bg.clone()));
                bg
            }
        };
        self.lamp_low = Some(p);
        bg
    }
}

/// The gate's thresholds (the lamps' estimated share of the view, [`lamp_view_share`]) and how long the share must stay past one to
/// open / close it (wall time, the frame time the renderer measures itself, as E21's exposure; `NFS_EYE_DT` fixes it for stills).
/// APPROXIMATION (a perf heuristic, set from the measured scenes: `RE/notes/ENHANCEMENTS.md` E23-LOWRES-GATED).
const GATE_ON: f32 = 3.0;
const GATE_OFF: f32 = 2.0;
const GATE_OPEN_S: f32 = 0.13;
const GATE_CLOSE_S: f32 = 0.5;
/// the longest frame step the gate counts (a hitch does not flip it at once)
const GATE_MAX_DT: f32 = 0.1;

/// The gate's state: open, how long the share has been past the threshold that would flip it, and the last frame's time.
#[derive(Clone, Copy, Debug, Default)]
pub(super) struct LampGate {
    open: bool,
    held: f32,
    last: Option<std::time::Instant>,
}

impl LampGate {
    /// One main-view frame's share; whether the gate is open for it.
    fn frame(&mut self, share: f32, on: f32, off: f32) -> bool {
        let now = std::time::Instant::now();
        let dt = crate::dbg::flags().eye_dt.unwrap_or_else(|| self.last.map_or(0.0, |t| now.duration_since(t).as_secs_f32()));
        self.last = Some(now);
        self.step(share, on, off, dt)
    }

    /// The gate after a frame of `dt` seconds with `share`.
    fn step(&mut self, share: f32, on: f32, off: f32, dt: f32) -> bool {
        let flip = if self.open { share < off } else { share >= on };
        self.held = if flip { self.held + dt.clamp(0.0, GATE_MAX_DT) } else { 0.0 };
        if self.held >= if self.open { GATE_CLOSE_S } else { GATE_OPEN_S } {
            self.open = !self.open;
            self.held = 0.0;
        }
        self.open
    }
}

/// The lamps' estimated share of the view: per lit lamp in front of the camera, the disc its reach makes on the screen (the lower
/// half: the light falls downward), as a share of the screen, summed (1 for a lamp whose reach holds the camera).
fn lamp_view_share(scene: &Scene, camera: &Camera, aspect: f32) -> f32 {
    let fwd = (camera.target - camera.position).normalize_or_zero();
    let t = (camera.fov_y_radians * 0.5).tan();
    let screen = 4.0 * t * t * aspect.max(0.1);
    let l = &scene.lamps;
    let mut share = 0.0;
    for s in l.lamps.iter().take(l.n as usize) {
        let v = s.pos - camera.position;
        let d = v.length();
        if d <= s.radius {
            share += 1.0;
            continue;
        }
        if v.dot(fwd) < -s.radius {
            continue;
        }
        let sn = (s.radius / d).min(0.999);
        let tan2 = sn * sn / (1.0 - sn * sn);
        share += (0.5 * std::f32::consts::PI * tan2 / screen).min(1.0);
    }
    share
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The gate opens after GATE_OPEN_S at or over GATE_ON and closes after GATE_CLOSE_S under GATE_OFF (frames at 60 Hz); a share
    /// between the two keeps it as it is, a dip restarts the count, and one long frame counts at most GATE_MAX_DT.
    #[test]
    fn the_gate_has_hysteresis() {
        let dt = 1.0 / 60.0;
        let mut g = LampGate::default();
        for _ in 0..7 {
            assert!(!g.step(GATE_ON + 1.0, GATE_ON, GATE_OFF, dt));
        }
        assert!(!g.step(0.0, GATE_ON, GATE_OFF, dt), "a dip restarts the count");
        for _ in 0..7 {
            assert!(!g.step(GATE_ON + 1.0, GATE_ON, GATE_OFF, dt));
        }
        let opened = g.step(GATE_ON + 1.0, GATE_ON, GATE_OFF, dt) || g.step(GATE_ON + 1.0, GATE_ON, GATE_OFF, dt);
        assert!(opened, "opens after GATE_OPEN_S");
        for _ in 0..100 {
            assert!(g.step((GATE_ON + GATE_OFF) * 0.5, GATE_ON, GATE_OFF, dt));
        }
        assert!(g.step(0.0, GATE_ON, GATE_OFF, 1.0), "a hitch counts GATE_MAX_DT only");
        for _ in 0..23 {
            assert!(g.step(0.0, GATE_ON, GATE_OFF, dt));
        }
        let closed = !g.step(0.0, GATE_ON, GATE_OFF, dt) || !g.step(0.0, GATE_ON, GATE_OFF, dt);
        assert!(closed, "closes after GATE_CLOSE_S");
    }
}
