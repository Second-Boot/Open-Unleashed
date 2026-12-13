//! ENHANCEMENT E27 (E27-KEEP): the main view's object pass of the motion blur — the moving objects' own motion («per-pixel motion»)
//! or the player's car mask («by mask») drawn into a small image after the main passes, which the blur in the post chain reads
//! (`camfx/motion.rs` explains both, `camfx/obj.wgsl` draws them). Not in the original, render-only: a frame without E27's
//! streaks (off, radial, `NFS_ENH=off`) records nothing here.

use super::*;
use super::frame::DrawStage;
use crate::camfx::motion::ObjMotion;
use crate::gfx::{self, DepthBinding, DepthSrc, UniformBuf, Variants};

/// The image's format: the objects' own motion (uv), or the mask in `.x`.
pub(super) const OBJ_FORMAT: wgpu::TextureFormat = wgpu::TextureFormat::Rg16Float;
/// The movers' buffer is made for this many at first and doubled when a frame has more.
const MOVERS_FIRST: usize = 256;

#[repr(C)]
#[derive(Clone, Copy, bytemuck::Pod, bytemuck::Zeroable)]
struct ObjUniform {
    /// the static world's reprojection (`reprojection(cur, prev)`)
    stat: [[f32; 4]; 4],
    /// `far / (near - far)`, near, the image's width, height
    p: [f32; 4],
    /// x: 1 = the car mask
    m: [f32; 4],
}

/// A mover's reprojection as the shader's `movers` array holds it (`mat4x4<f32>`, column-major).
type GpuMover = [f32; 16];

/// The pass's state: the objects' history, the pipelines, the buffers, the image.
pub(super) struct BlurObj {
    pub motion: ObjMotion,
    pipes: Variants<bool, wgpu::RenderPipeline>,
    u_layout: wgpu::BindGroupLayout,
    u_buf: UniformBuf<ObjUniform>,
    movers_buf: wgpu::Buffer,
    movers_cap: usize,
    slot_buf: wgpu::Buffer,
    u_bg: wgpu::BindGroup,
    depth: DepthBinding,
    /// the image (the 3-D image's size), cleared to 0 every frame the pass runs
    pub target: Option<gfx::PostTarget>,
    /// the image holds this frame's objects: the blur reads it only then (a frame that drew no object pass blurs by the camera alone)
    pub fresh: bool,
    /// some object of this frame moved on its own (per-pixel motion): the blur runs even while the camera stands still
    pub moving: bool,
    slots: Vec<u32>,
    gpu_movers: Vec<GpuMover>,
    items: Vec<u32>,
}

fn movers_buffer(device: &wgpu::Device, cap: usize) -> wgpu::Buffer {
    device.create_buffer(&wgpu::BufferDescriptor { label: Some("motion blur movers"), size: (cap * std::mem::size_of::<GpuMover>()) as u64, usage: wgpu::BufferUsages::STORAGE | wgpu::BufferUsages::COPY_DST, mapped_at_creation: false })
}

impl BlurObj {
    fn new(device: &wgpu::Device) -> Self {
        let storage = |binding, min: u64| wgpu::BindGroupLayoutEntry {
            binding,
            visibility: wgpu::ShaderStages::FRAGMENT,
            ty: wgpu::BindingType::Buffer { ty: wgpu::BufferBindingType::Storage { read_only: true }, has_dynamic_offset: false, min_binding_size: wgpu::BufferSize::new(min) },
            count: None,
        };
        let u_layout = gfx::bgl(device, "motion blur objects", &[gfx::bgl_uniform(0, wgpu::ShaderStages::FRAGMENT), storage(1, std::mem::size_of::<GpuMover>() as u64), storage(2, 4)]);
        let u_buf = UniformBuf::new(device, "motion blur objects");
        let movers_buf = movers_buffer(device, MOVERS_FIRST);
        let slot_buf = device.create_buffer(&wgpu::BufferDescriptor { label: Some("motion blur mover slots"), size: 4 * MAX_OBJECTS, usage: wgpu::BufferUsages::STORAGE | wgpu::BufferUsages::COPY_DST, mapped_at_creation: false });
        let u_bg = gfx::bind_group(device, "motion blur objects", &u_layout, &[gfx::bg_buf(0, &u_buf.buf), gfx::bg_buf(1, &movers_buf), gfx::bg_buf(2, &slot_buf)]);
        Self {
            motion: ObjMotion::default(),
            pipes: Variants::default(),
            u_layout,
            u_buf,
            movers_buf,
            movers_cap: MOVERS_FIRST,
            slot_buf,
            u_bg,
            depth: DepthBinding::new(device, "motion blur objects depth"),
            target: None,
            fresh: false,
            moving: false,
            slots: Vec::new(),
            gpu_movers: Vec::new(),
            items: Vec::new(),
        }
    }
}

/// The object pass's shader over a plain or a `multisampled` depth.
pub(crate) fn blur_obj_source(multisampled: bool) -> String {
    crate::wgsl::compose(&[crate::wgsl::dtex(multisampled), crate::wgsl::DLOAD, crate::wgsl::PROJ_DIST, crate::classes::OBJECT_WGSL, include_str!("../camfx/obj.wgsl")])
}

/// Whether a draw writes depth (the object pass draws only those: a glow or a window stands on no depth of its own).
fn writes_depth(k: &pipelines::PipelineKey) -> bool {
    use pipelines::Group;
    k.depth_test && matches!(k.group, Group::Opaque | Group::AlphaToCoverage | Group::Solid | Group::Blend { zwrite: true, .. } | Group::Layered { zwrite: true })
}

impl Core {
    /// ENHANCEMENT E27: this frame's streak style of the main view, `Some(true)` by mask, `Some(false)` per-pixel motion, `None` = no
    /// object pass (E27 off or radial, no previous frame, not the race's main view in the float scene).
    pub(super) fn blur_obj_method(&self, scene: &Scene, with_sprites: bool, depth_far: f32) -> Option<bool> {
        let level = self.enhancements.level(crate::E27);
        (matches!(level, crate::Enhancements::E27_MASK | crate::Enhancements::E27_PIXEL)
            && scene.motion.is_some()
            && self.cur_hdr.is_some()
            && !with_sprites
            && depth_far == VIEW_FAR
            && !self.modes.no_reflections
            && !self.env.building)
            .then_some(level == crate::Enhancements::E27_MASK)
    }

    /// ENHANCEMENT E27: the object pass of the main view (`mask` from [`Self::blur_obj_method`]), after its 3-D passes: the moving
    /// objects' own motion (per-pixel motion) or the player's car (by mask) among the drawn items (`buckets`, `draws`) into the pass's image, each
    /// fragment tested against `depth` (the frame's, multisampled or not) in the shader.
    #[allow(clippy::too_many_arguments)]
    pub(super) fn blur_obj_pass(&mut self, encoder: &mut wgpu::CommandEncoder, scene: &Scene, n: usize, buckets: &[Vec<u32>; 4], draws: &[ItemDraw], camera: &Camera, aspect: f32, depth: DepthSrc, size: (u32, u32), mask: bool) {
        let Some(prev) = scene.motion else { return };
        let mut ob = self.post.obj.take().unwrap_or_else(|| BlurObj::new(&self.device));
        // the movers (per-pixel motion): their reprojections and each item's slot
        ob.items.clear();
        ob.gpu_movers.clear();
        if mask {
            ob.motion.clear();
        } else {
            // (REVIEW-032) the objects' motion since the blur's previous frame is unknown (the style's first frame, the frame after
            // a cut): no image, so the chain blurs nothing this frame rather than every object by the camera's motion alone
            if !ob.motion.update(&scene.items[..n], prev.time, prev.prev_time, camera, &prev.camera, aspect, scene.mirror) {
                ob.fresh = false;
                self.post.obj = Some(ob);
                return;
            }
            ob.slots.clear();
            ob.slots.resize(n, u32::MAX);
            for (k, m) in ob.motion.movers.iter().enumerate() {
                ob.slots[m.item as usize] = k as u32;
                ob.gpu_movers.push(m.reproj);
            }
        }
        for b in [DrawStage::Opaque, DrawStage::Blended] {
            for &i in &buckets[b as usize] {
                let wanted = if mask { scene.items[i as usize].near_env } else { ob.slots.get(i as usize).is_some_and(|&s| s != u32::MAX) };
                if wanted && writes_depth(&draws[i as usize].group) {
                    ob.items.push(i);
                }
            }
        }
        ob.items.sort_unstable();
        ob.moving = !mask && !ob.items.is_empty();
        let device = &self.device;
        if ob.gpu_movers.len() > ob.movers_cap {
            ob.movers_cap = ob.gpu_movers.len().next_power_of_two();
            ob.movers_buf = movers_buffer(device, ob.movers_cap);
            ob.u_bg = gfx::bind_group(device, "motion blur objects", &ob.u_layout, &[gfx::bg_buf(0, &ob.u_buf.buf), gfx::bg_buf(1, &ob.movers_buf), gfx::bg_buf(2, &ob.slot_buf)]);
        }
        if !ob.gpu_movers.is_empty() {
            gfx::belt_write(&mut self.belt, encoder, &ob.movers_buf, bytemuck::cast_slice(&ob.gpu_movers));
            gfx::belt_write(&mut self.belt, encoder, &ob.slot_buf, bytemuck::cast_slice(&ob.slots));
        }
        let (near, far) = (camera.near, camera.far);
        let u = ObjUniform {
            stat: crate::camfx::reprojection(camera, &prev.camera, aspect, scene.mirror).to_cols_array_2d(),
            p: [far / (near - far), near, size.0 as f32, size.1 as f32],
            m: [if mask { 1.0 } else { 0.0 }, 0.0, 0.0, 0.0],
        };
        ob.u_buf.write(&mut self.belt, encoder, &u);
        let view = gfx::PostTarget::ensure(&mut ob.target, device, "motion blur objects", size, 1, OBJ_FORMAT).view.clone();
        let depth_layout = ob.depth.layout(depth.multisampled).clone();
        let depth_bg = ob.depth.bind(device, depth).clone();
        let (u_layout, object_layout) = (&ob.u_layout, &self.layouts.object);
        let pipe = ob.pipes.get(depth.multisampled, || {
            let module = gfx::wgsl_module(device, "motion blur objects", &blur_obj_source(depth.multisampled));
            let pl = gfx::pipeline_layout(device, "motion blur objects", &[u_layout, &depth_layout, object_layout]);
            device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
                label: Some("motion blur objects"),
                layout: Some(&pl),
                vertex: wgpu::VertexState {
                    module: &module,
                    entry_point: Some("vs_main"),
                    compilation_options: Default::default(),
                    buffers: &[Some(wgpu::VertexBufferLayout { array_stride: VERTEX_STRIDE, step_mode: wgpu::VertexStepMode::Vertex, attributes: &wgpu::vertex_attr_array![0 => Float32x3, 1 => Float32x3, 2 => Float32x2, 3 => Float32x4] })],
                },
                fragment: Some(wgpu::FragmentState { module: &module, entry_point: Some("fs"), compilation_options: Default::default(), targets: &[gfx::target(OBJ_FORMAT, None)] }),
                // (both faces: the shader's depth test keeps only the surface the frame shows)
                primitive: wgpu::PrimitiveState { topology: wgpu::PrimitiveTopology::TriangleList, front_face: wgpu::FrontFace::Cw, cull_mode: None, ..Default::default() },
                depth_stencil: None,
                multisample: wgpu::MultisampleState::default(),
                multiview_mask: None,
                cache: crate::shader_cache::pipeline_cache(device).as_ref(),
            })
        });
        {
            let mut pass = gfx::color_pass(encoder, "motion blur objects", "motion blur objects", &view, wgpu::LoadOp::Clear(wgpu::Color::TRANSPARENT));
            if !ob.items.is_empty() {
                pass.set_pipeline(pipe);
                pass.set_bind_group(0, &ob.u_bg, &[]);
                pass.set_bind_group(1, &depth_bg, &[]);
                pass.set_bind_group(2, &self.object_bg, &[]);
                let mut bound = BoundMesh::default();
                for &idx in &ob.items {
                    let id = draws[idx as usize].mesh;
                    bound.draw(&mut pass, id, &self.res.meshes[id as usize], self.base_vertex, idx..idx + 1);
                }
            }
        }
        ob.fresh = true;
        self.post.obj = Some(ob);
    }
}
