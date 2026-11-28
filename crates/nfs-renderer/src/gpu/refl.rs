//! ENHANCEMENT E8 / E16 / ENH-COAT: the reflection cube — its faces drawn or uploaded, its prefiltered mips, the car-ambient
//! probe's strength.

use crate::gfx;
use super::*;
use crate::dbg::NearDebug;

/// ENHANCEMENT E8: `tan` of half the environment faces' field of view — 48 degrees, so 96 degrees across:
/// a face is a little wider than the 90 degrees that tile the sphere, and the shader reads only the middle
/// 90 of it, so bilinear filtering never reaches a face's edge.
pub const REFL_TAN_HALF: f32 = 1.110_612_5;

/// ENHANCEMENT E8: the environment faces' view directions and up vectors, the order of the array's
/// layers: +X, -X, +Z, -Z, +Y, -Y (`shader.wgsl` `refl_face` holds the same table).
pub const REFL_FACES: [([f32; 3], [f32; 3]); 6] = [
    ([1.0, 0.0, 0.0], [0.0, 1.0, 0.0]),
    ([-1.0, 0.0, 0.0], [0.0, 1.0, 0.0]),
    ([0.0, 0.0, 1.0], [0.0, 1.0, 0.0]),
    ([0.0, 0.0, -1.0], [0.0, 1.0, 0.0]),
    ([0.0, 1.0, 0.0], [0.0, 0.0, 1.0]),
    ([0.0, -1.0, 0.0], [0.0, 0.0, -1.0]),
];

/// ENHANCEMENT E49: the two passes of one environment face with the near cars ([`Core::refl_near_pass`]).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum NearPass {
    /// the face's own scene, its depth stored
    Keep,
    /// the near cars over it: the colour and the depth loaded, not cleared
    Over,
}

/// ENHANCEMENT E49: how far along a covered stretch, either way from the slice the cube's eye is in, the proxy box reaches (m).
/// APPROXIMATION: by eye. The box is the slice's straight frame; a curved tube leaves it, but where the box's far end is hit the
/// ray runs nearly along the tube and the parallax it corrects is small.
pub const NEAR_BOX_HALF_LEN: f32 = 40.0;

/// ENHANCEMENT E49: the floor of the proxy box under the road's centre line (m below it): the road the car stands on.
pub const NEAR_BOX_FLOOR: f32 = -0.1;

/// ENHANCEMENT E49: the parallax proxy of the environment cube at `eye`: the covered box (ENHANCEMENT E9 ENH-TUNPOOL's, one per road
/// slice) that covers the eye most, lengthened to [`NEAR_BOX_HALF_LEN`], and its weight there (0..1, the run's 6 m ramps at a portal
/// blend the boxed lookup into the plain one). `None` in the open.
pub fn near_proxy(boxes: &[crate::CoverBox], eye: glam::Vec3) -> Option<(crate::CoverBox, f32)> {
    let (b, w) = boxes.iter().map(|b| (b, b.weight(eye))).max_by(|a, b| a.1.total_cmp(&b.1))?;
    (w > 0.0).then_some((crate::CoverBox { half_len: NEAR_BOX_HALF_LEN, ..*b }, w))
}

/// ENHANCEMENT E8: the player's car's environment — six faces in one array texture, plus the target a
/// face is drawn into.
pub(super) struct ReflCube {
    pub(super) size: u32,
    /// the cube's texel format: `Rgba16Float` with the float scene (the sun and the bright lamps keep their radiance above 1
    /// for the clear coat to reflect), else the surface's
    pub(super) format: wgpu::TextureFormat,
    pub(super) array: wgpu::Texture,
    /// all mips (the shader's) and mip 0 alone (the probe's)
    pub(super) array_view: wgpu::TextureView,
    pub(super) base_view: wgpu::TextureView,
    /// ENHANCEMENT ENH-COAT: faces drawn since their prefiltered mips were made
    pub(super) stale: u8,
    pub(super) face: wgpu::Texture,
    pub(super) face_view: wgpu::TextureView,
    /// bit `i` set once face `i` has been drawn; the shader takes the map only when all six are
    pub(super) faces_done: u8,
    /// ENHANCEMENT E49: the cube holds twelve layers — 0..5 the faces without cars (every car's coat, the probe), 6..11 the same
    /// faces with the near cars drawn over them (the player's own coat) — and each face's eye; 6 layers (E8's cube) without
    pub(super) near: bool,
    /// ENHANCEMENT E49: as `stale` / `faces_done`, for layers 6..11
    pub(super) stale_own: u8,
    pub(super) faces_done_own: u8,
    /// ENHANCEMENT E49: the faces drawn with no car near (the player's layer is the face itself: its mips are copied)
    pub(super) own_same: u8,
    /// ENHANCEMENT E49: the eye each face was drawn from, and the newest
    pub(super) eyes: [glam::Vec3; 6],
    pub(super) eye: glam::Vec3,
    /// ENHANCEMENT E49 (REFL-DEPTH; a float cube, TEST GLUE `NFS_REFL_DEPTH=0` = without): six more layers, `DIST + face`, hold the player's
    /// faces' distances (mip 0, `.r`), written after each face's passes ([`Core::refl_dist`])
    pub(super) dist: bool,
    /// ENHANCEMENT E16: a face was drawn into the full cube since the probe last projected it (`Core::refl_probe`: once a frame)
    pub(super) probe_due: bool,
    /// TEST GLUE (E8-FACE `NFS_E8_CUT=noprefilter`): the complete cube's mips were filtered once
    pub(super) filtered_once: bool,
    /// ENHANCEMENT E49 (PERF, E8-FUSE): made with storage use, its mips filtered by the compute pass (`CoatFilter::record_sets_cs`)
    pub(super) storage: bool,
}

/// The cube's faces (`REFL_FACES`), and ENHANCEMENT E49's first own layer (the player's faces follow E8's six).
const FACES: u32 = REFL_FACES.len() as u32;
const OWN: u32 = crate::classes::NEAR_OWN_LAYER;
/// ENHANCEMENT E49 (REFL-DEPTH): the first distance layer
const DIST: u32 = crate::classes::NEAR_DIST_LAYER;
/// The smallest and the largest side of an environment face (texels).
const REFL_MIN_SIZE: u32 = 16;
const REFL_MAX_SIZE: u32 = 1024;

/// TEST GLUE (`NFS_NEAR_DEBUG`): the shader's levels (`globals.near.w`, `classes.rs`)
const NEAR_DEBUG_SHARP: u8 = crate::classes::NEAR_DEBUG_SHARP as u8;
const NEAR_DEBUG_OVERLAY: u8 = crate::classes::NEAR_DEBUG_OVERLAY as u8;
/// A face texel's top value in bytes (an 8-bit cube's upload)
const BYTE: f32 = 255.0;

impl Core {
    /// ENHANCEMENT E8: draw one face of the player's car's environment — `scene` seen through `camera`
    /// (the car's position, the face's direction, `REFL_TAN_HALF`) into a `size`² target, then copy it
    /// into layer `face` of the array. The array is made (or made again when `size` changes) here; the
    /// map is used once all six faces have been drawn. Recorded into the frame's encoder in call order, so
    /// the main frame that follows samples the finished face. MSAA is not used (1 sample, `size`² is
    /// small and the faces are filtered when read).
    ///
    /// ENHANCEMENT E49 (`near` = the near cars' scene): the cube has twelve layers. The face's pass keeps its depth and is copied
    /// into layer `face` (every car's coat, E16's probe); then `near` is drawn over the same colour and depth (no clear) and the
    /// result copied into layer `OWN + face` (6 + face: the player's own coat; with no car near it is the same face); the face's eye is kept
    /// for the parallax-corrected lookup. `None` = E8's face exactly as before.
    ///
    /// ENHANCEMENT E49 (REFL-VIEW, `own` false): only layer `face` is drawn (as a face with no car near: its pass, its geometry mask,
    /// its eye); the near cars, the distances and layer `OWN + face` are left out and keep what they held (the player's coat is not
    /// on screen this frame, the app redraws them before it is again).
    pub(crate) fn render_refl_face(&mut self, job: &crate::front::ReflFaceJob) {
        let crate::front::ReflFaceJob { ref scene, ref camera, face, size, clear, depth_far, ref near, own } = *job;
        let near = near.as_ref();
        // TEST GLUE (E8-FACE `NFS_E8_CUT=stats`): what the faces draw
        if crate::dbg::flags().e8_cut.stats {
            use std::sync::atomic::{AtomicU32, Ordering::Relaxed};
            static FACES_SEEN: AtomicU32 = AtomicU32::new(0);
            if FACES_SEEN.fetch_add(1, Relaxed) % 120 == 0 {
                tracing::info!(face, items = scene.items.len(), cars = near.map_or(0, |c| c.items.len()), lamps = scene.lamps.n, spots = scene.spots.n, "E8-FACE face stats (TEST GLUE)");
            }
        }
        // the player's layers of this face are drawn (E49 and `own`)
        let own = near.is_some() && own;
        let t0 = self.diag.gpu_time.start();
        let size = size.clamp(REFL_MIN_SIZE, REFL_MAX_SIZE);
        let face = face.min(FACES - 1);
        // ENHANCEMENT ENH-COAT: the faces are drawn in the float scene's format when the main view is float (the clear coat
        // reflects the sun above white); `cur_hdr` makes `encode_frame` build for it, like the mirror's pass
        let float = self.enh_hdr(scene);
        self.ensure_refl_cube(size, float.is_some(), near.is_some());
        let (tex, view) = {
            let c = self.env.cube.as_ref().expect("refl cube");
            (c.face.clone(), c.face_view.clone())
        };
        let depth = self.depth_for(size, size);
        let was_mirror = std::mem::replace(&mut self.modes.no_reflections, false);
        crate::prof::ctx(" [env face]");
        self.cur_hdr = float;
        self.env.building = true;
        self.env.near_pass = near.map(|_| NearPass::Keep);
        let face_frame = |scene| FrameDesc { scene, clear, with_sprites: false, camera, view: &view, target: &tex, can_copy: false, depth: &depth, aspect: 1.0, depth_far, ms: None };
        self.encode_frame(face_frame(scene));
        let copy_into = |encoder: &mut wgpu::CommandEncoder, array: &wgpu::Texture, layer: u32| {
            kit::copy_layer(encoder, &tex, 0, array, layer, 0, size);
        };
        // ENHANCEMENT E49: the near cars over the face: its pass first copies the face into its layer (`refl_pre_copy`, in the same
        // command buffer); with no car near the player's layer is the face itself (its mips are copied, not filtered again)
        let cars_drawn = own && near.is_some_and(|cars| !cars.items.is_empty());
        // TEST GLUE (E8-FUSE `NFS_E8_CUT=stats`): per face, how often it is drawn with the player's layer and with near cars over it
        if crate::dbg::flags().e8_cut.stats {
            use std::sync::atomic::{AtomicU32, Ordering::Relaxed};
            static DRAWN: [AtomicU32; 6] = [const { AtomicU32::new(0) }; 6];
            static OWN_N: [AtomicU32; 6] = [const { AtomicU32::new(0) }; 6];
            static CARS: [AtomicU32; 6] = [const { AtomicU32::new(0) }; 6];
            static ITEMS: [AtomicU32; 6] = [const { AtomicU32::new(0) }; 6];
            let f = face.min(FACES - 1) as usize;
            let n = DRAWN[f].fetch_add(1, Relaxed) + 1;
            OWN_N[f].fetch_add(own as u32, Relaxed);
            CARS[f].fetch_add(cars_drawn as u32, Relaxed);
            ITEMS[f].fetch_add(if cars_drawn { near.map_or(0, |c| c.items.len() as u32) } else { 0 }, Relaxed);
            if f == 5 && n % 10 == 0 {
                let g = |a: &[AtomicU32; 6]| a.iter().map(|x| x.load(Relaxed)).collect::<Vec<_>>();
                tracing::info!(drawn = ?g(&DRAWN), own = ?g(&OWN_N), with_cars = ?g(&CARS), car_items = ?g(&ITEMS), "E49 faces by index +X -X +Z -Z +Y -Y, counts (TEST GLUE)");
            }
        }
        if let Some(cars) = near.filter(|_| cars_drawn) {
            crate::prof::ctx(" [env face cars]");
            self.env.near_pass = Some(NearPass::Over);
            self.env.pre_copy = Some(face);
            self.encode_frame(face_frame(cars));
        }
        self.env.near_pass = None;
        self.env.building = false;
        self.cur_hdr = None;
        crate::prof::ctx("");
        self.modes.no_reflections = was_mirror;
        // the face's copies follow its passes in the frame's encoder
        let mut encoder = self.frame_cmds.take(&self.device);
        let cut = crate::dbg::flags().e8_cut;
        let dist = own && self.env.cube.as_ref().is_some_and(|c| c.dist) && !cut.nodist;
        // ENHANCEMENT E49 (PERF, E8-FUSE): a face of the float cube with its geometry mask ends in one pass that writes the masked face
        // into its layers and its distances (`face_resolve`), in place of the mask's pass, the distances' pass and one or two copies;
        // the same texels. TEST GLUE `NFS_E8_CUT=nofuse`: the passes below, as before
        let fused = near.is_some() && !cut.nomask && !cut.nf_resolve && self.env.cube.as_ref().is_some_and(|c| c.format == HDR_FORMAT);
        if fused {
            self.face_resolve(&mut encoder, &depth, face, own, cars_drawn, dist, camera.near, camera.far);
        } else {
            // ENHANCEMENT E49 (NEAR-REFL2): the face's alpha marks what was drawn (1) and where the sky is (0), before its copies
            // (TEST GLUE E8-FACE `NFS_E8_CUT=nomask`: not written)
            if near.is_some() && !cut.nomask {
                let format = self.env.cube.as_ref().expect("refl cube").format;
                self.near_mask(&mut encoder, &view, &depth, format);
            }
            // ENHANCEMENT E49 (REFL-DEPTH): the face's distances (after the near cars: the player's layer's own picture) into its layer
            // (TEST GLUE E8-FACE `NFS_E8_CUT=nodist`: not written)
            if dist {
                self.refl_dist(&mut encoder, &depth, face, camera.near, camera.far);
            }
        }
        let c = self.env.cube.as_mut().expect("refl cube");
        if !fused {
            if own && !cars_drawn {
                copy_into(&mut encoder, &c.array, face);
            }
            copy_into(&mut encoder, &c.array, if own { OWN + face } else { face });
        }
        if own {
            c.faces_done_own |= 1 << face;
            c.stale_own |= 1 << face;
            if cars_drawn {
                c.own_same &= !(1 << face);
            } else {
                c.own_same |= 1 << face;
            }
        }
        if near.is_some() {
            c.eyes[face as usize] = camera.position;
            c.eye = camera.position;
        }
        c.faces_done |= 1 << face;
        c.stale |= 1 << face;
        // ENHANCEMENT E16: the car ambient's SH is projected once a frame, after the frame's faces (`Self::refl_probe`)
        c.probe_due |= c.faces_done == ALL_FACES;
        // PERF (CPU-FRAME, picture identical): the face's passes are finished on a finisher thread while the next face or the main
        // view is recorded (`FrameCmds::hand_off`: the same submit, the same order)
        self.frame_cmds.hand_off(&self.device, &mut encoder, "frame");
        self.frame_cmds.park(encoder);
        // `NFS_GPU_TIME`: a face's cost is added to the main frame's average (steady state: one frame = main + its faces); the
        // diagnostic submits the face on its own to time it
        if let Some(t0) = t0 {
            self.submit_frame();
            let _ = self.device.poll(wgpu::PollType::wait_indefinitely());
            self.diag.gpu_time.add(t0);
        }
    }

    /// ENHANCEMENT E49 (NEAR-REFL2): write the face's geometry mask into its alpha — 1 where the face's passes drew something with
    /// depth (the track, the roadside objects, the near cars), 0 where the depth is still the clear (the sky, which is drawn
    /// without depth, and the far horizon) — so the coat prefilter's mips carry the share of geometry in each lobe and the
    /// paint's sphere-map overlay knows where its sky is covered. One small full-screen pass, only the alpha written.
    fn near_mask(&mut self, encoder: &mut wgpu::CommandEncoder, view: &wgpu::TextureView, depth: &wgpu::TextureView, format: wgpu::TextureFormat) {
        if self.env.near_mask.as_ref().is_none_or(|m| m.0 != format) {
            let module = gfx::wgsl_module(&self.device, "near mask", &near_mask_source());
            let layout = gfx::bgl(&self.device, "near mask", &[gfx::bgl_depth(0, false)]);
            let pl = gfx::pipeline_layout(&self.device, "near mask", &[&layout]);
            let target = Some(wgpu::ColorTargetState { format, blend: None, write_mask: wgpu::ColorWrites::ALPHA });
            let pipe = gfx::Fullscreen::new("near mask", &pl, &module).build(&self.device, &[target]);
            self.env.near_mask = Some((format, pipe, layout));
        }
        let (_, pipe, layout) = self.env.near_mask.as_ref().expect("near mask");
        let bg = gfx::view_bg(&self.device, "near mask", layout, depth);
        let mut pass = gfx::color_pass(encoder, "near mask pass", "E49 face geometry mask", view, wgpu::LoadOp::Load);
        pass.set_pipeline(pipe);
        pass.set_bind_group(0, &bg, &[]);
        pass.draw(0..3, 0..1);
    }

    /// ENHANCEMENT E49 (PERF, E8-FUSE): end face `face` of the float cube in one pass: the face (`ReflCube::face`, as its passes left it)
    /// with its geometry mask in the alpha (`near_mask`'s rule) into layer `OWN + face` (`own`) or `face`, also into layer `face` when
    /// `own` and no near car was drawn (`two`), and its distances into `DIST + face` (`dist`, `refl_dist`'s rule). The texels are the
    /// ones the mask pass, the distances' pass and the copies wrote (the colour is loaded and stored unchanged, the float cube's
    /// `Rgba16Float` holds it exactly); one pass instead of two and one or two copies.
    #[allow(clippy::too_many_arguments)]
    fn face_resolve(&mut self, encoder: &mut wgpu::CommandEncoder, depth: &wgpu::TextureView, face: u32, own: bool, cars_drawn: bool, dist: bool, near: f32, far: f32) {
        let two = own && !cars_drawn;
        let format = self.env.cube.as_ref().expect("refl cube").format;
        let key: state::ResolveKey = (format, near.to_bits(), far.to_bits(), two, dist);
        let layout = self.env.resolve_layout.get_or_insert_with(|| gfx::bgl(&self.device, "face resolve", &[gfx::bgl_depth(0, false), gfx::bgl_float(1, false)])).clone();
        if !self.env.resolve_pass.iter().any(|(k, _)| *k == key) {
            let module = gfx::wgsl_module(&self.device, "face resolve", &face_resolve_source(near, far, two, dist));
            let pl = gfx::pipeline_layout(&self.device, "face resolve", &[&layout]);
            let n = 1 + two as usize + dist as usize;
            let targets = vec![gfx::target(format, None); n];
            let pipe = gfx::Fullscreen::new("face resolve", &pl, &module).build(&self.device, &targets);
            self.env.resolve_pass.push((key, pipe));
        }
        let c = self.env.cube.as_ref().expect("refl cube");
        let layer = |l: u32| c.array.create_view(&wgpu::TextureViewDescriptor { dimension: Some(wgpu::TextureViewDimension::D2), base_mip_level: 0, mip_level_count: Some(1), base_array_layer: l, array_layer_count: Some(1), ..Default::default() });
        let mut views = vec![layer(if own { OWN + face } else { face })];
        if two {
            views.push(layer(face));
        }
        if dist {
            views.push(layer(DIST + face));
        }
        let bg = gfx::bind_group(&self.device, "face resolve", &layout, &[gfx::bg_view(0, depth), gfx::bg_view(1, &c.face_view)]);
        let attachments: Vec<_> = views.iter().map(|v| Some(wgpu::RenderPassColorAttachment { view: v, depth_slice: None, resolve_target: None, ops: wgpu::Operations { load: wgpu::LoadOp::Load, store: wgpu::StoreOp::Store } })).collect();
        let pipe = &self.env.resolve_pass.iter().find(|(k, _)| *k == key).expect("face resolve").1;
        let mut pass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor { label: Some("face resolve pass"), color_attachments: &attachments, depth_stencil_attachment: None, timestamp_writes: crate::prof::rp("E49 face resolve"), occlusion_query_set: None, multiview_mask: None });
        pass.set_pipeline(pipe);
        pass.set_bind_group(0, &bg, &[]);
        pass.draw(0..3, 0..1);
    }

    /// ENHANCEMENT E49 (REFL-DEPTH): write face `face`'s distances into layer `DIST + face`, mip 0:
    /// `.r` = the view depth along the face's axis (m) from the face's depth (the face camera's projection, `Camera::projection`:
    /// `d = far (z - near) / ((far - near) z)`), 0 where the depth is still the clear (the sky, drawn without depth, and anything
    /// past the far plane). One small full-screen pass into the array's layer.
    fn refl_dist(&mut self, encoder: &mut wgpu::CommandEncoder, depth: &wgpu::TextureView, face: u32, near: f32, far: f32) {
        let format = self.env.cube.as_ref().expect("refl cube").format;
        if self.env.dist_pass.as_ref().is_none_or(|m| m.0 != format || m.1 != near.to_bits() || m.2 != far.to_bits()) {
            let module = gfx::wgsl_module(&self.device, "refl dist", &refl_dist_source(near, far));
            let layout = gfx::bgl(&self.device, "refl dist", &[gfx::bgl_depth(0, false)]);
            let pl = gfx::pipeline_layout(&self.device, "refl dist", &[&layout]);
            let target = Some(wgpu::ColorTargetState { format, blend: None, write_mask: wgpu::ColorWrites::ALL });
            let pipe = gfx::Fullscreen::new("refl dist", &pl, &module).build(&self.device, &[target]);
            self.env.dist_pass = Some((format, near.to_bits(), far.to_bits(), pipe, layout));
        }
        let c = self.env.cube.as_ref().expect("refl cube");
        let layer = c.array.create_view(&wgpu::TextureViewDescriptor { dimension: Some(wgpu::TextureViewDimension::D2), base_mip_level: 0, mip_level_count: Some(1), base_array_layer: DIST + face, array_layer_count: Some(1), ..Default::default() });
        let (_, _, _, pipe, layout) = self.env.dist_pass.as_ref().expect("refl dist");
        let bg = gfx::view_bg(&self.device, "refl dist", layout, depth);
        let mut pass = gfx::color_pass(encoder, "refl dist pass", "E49 face distances", &layer, wgpu::LoadOp::Load);
        pass.set_pipeline(pipe);
        pass.set_bind_group(0, &bg, &[]);
        pass.draw(0..3, 0..1);
    }

    /// ENHANCEMENT E8: make the environment cube `size`² (made again when the size or the format changed; the probe starts
    /// over). ENHANCEMENT ENH-COAT: `float` = `Rgba16Float` texels (the float scene), and a chain of [`crate::coat::MIPS`] mips
    /// the clear coat's roughness picks from. ENHANCEMENT E49: `near` = twelve layers, eighteen with a float cube (the distances,
    /// REFL-DEPTH; made again when it changes).
    pub(super) fn ensure_refl_cube(&mut self, size: u32, float: bool, near: bool) {
        let format = if float { HDR_FORMAT } else { self.config.format };
        // ENHANCEMENT E49 (REFL-DEPTH): the distance layers need the player's layers and float texels (metres); TEST GLUE
        // `NFS_REFL_DEPTH=0` leaves them out (the plain lookup, for A/B)
        let dist = near && float && crate::dbg::flags().refl_depth;
        // ENHANCEMENT E49 (PERF, E8-FUSE): the float cube of the near layers takes its mips from a compute pass (TEST GLUE
        // `NFS_E8_CUT=nfcs` / `nfpair` / `nofuse`: render passes as before, no storage use)
        let storage = near && float && self.compute_supported && !crate::dbg::flags().e8_cut.nf_cs;
        if self.env.cube.as_ref().is_none_or(|c| c.size != size || c.format != format || c.near != near || c.dist != dist) {
            let array = self.device.create_texture(&wgpu::TextureDescriptor {
                label: Some("refl faces"),
                size: wgpu::Extent3d { width: size, height: size, depth_or_array_layers: gfx::array_layers(if dist { 3 * FACES } else if near { 2 * FACES } else { FACES }, size, size) },
                mip_level_count: crate::coat::MIPS,
                sample_count: 1,
                dimension: wgpu::TextureDimension::D2,
                format,
                // ENHANCEMENT E49: the player's layers take copies of the filtered mips of the others
                usage: wgpu::TextureUsages::TEXTURE_BINDING | wgpu::TextureUsages::COPY_DST | wgpu::TextureUsages::RENDER_ATTACHMENT | if near { wgpu::TextureUsages::COPY_SRC } else { wgpu::TextureUsages::empty() }
                    // ENHANCEMENT E49 (PERF, E8-FUSE): the compute prefilter writes the mips
                    | if storage { wgpu::TextureUsages::STORAGE_BINDING } else { wgpu::TextureUsages::empty() },
                view_formats: &[],
            });
            let array_view = array.create_view(&wgpu::TextureViewDescriptor { dimension: Some(wgpu::TextureViewDimension::D2Array), ..Default::default() });
            let base_view = array.create_view(&wgpu::TextureViewDescriptor { dimension: Some(wgpu::TextureViewDimension::D2Array), base_mip_level: 0, mip_level_count: Some(1), ..Default::default() });
            // (ENHANCEMENT E49, PERF E8-FUSE: read by the face's resolve pass)
            let tex = gfx::texture_2d(&self.device, "refl face", size, size, format, wgpu::TextureUsages::RENDER_ATTACHMENT | wgpu::TextureUsages::COPY_SRC | wgpu::TextureUsages::TEXTURE_BINDING);
            let face_view = tex.create_view(&Default::default());
            tracing::info!(size, storage, "environment cube made (storage use: the compute prefilter)");
            self.env.cube = Some(ReflCube { size, format, array, array_view, base_view, stale: 0, face: tex, face_view, faces_done: 0, near, stale_own: 0, faces_done_own: 0, own_same: 0, eyes: [glam::Vec3::ZERO; 6], eye: glam::Vec3::ZERO, dist, probe_due: false, filtered_once: false, storage });
            if self.env.coat.is_none() {
                self.env.coat = Some(crate::coat::CoatFilter::new(&self.device));
            }
            if let Some(p) = self.env.probe.as_mut() {
                p.reset();
            }
            self.rebuild_globals_bg();
        }
    }

    /// ENHANCEMENT E16: project the cube's six faces into the car ambient's SH, once a frame when a face of the full cube was
    /// drawn since the last projection (RENDER-AUDIT §8 item 2: it ran after every face, twice a frame; its blend per update is
    /// the two updates' together, [`crate::probe::BLEND_FRAME`], so the ambient follows the surroundings as fast as before).
    /// Recorded into `encoder` ahead of the frame that reads the uniform (with the coat prefilter, [`Self::refl_prefilter`]).
    fn refl_probe(&mut self, encoder: &mut wgpu::CommandEncoder) {
        let Some(c) = self.env.cube.as_mut().filter(|c| c.probe_due) else { return };
        c.probe_due = false;
        // (TEST GLUE E8-FACE `NFS_E8_CUT=noprobe`: once projected, not again)
        if crate::dbg::flags().e8_cut.noprobe && self.env.probe.as_ref().is_some_and(|p| p.ready()) {
            return;
        }
        if !(self.enhancements.is_on(crate::E16) && self.enhancements.is_on(crate::E8) && self.compute_supported) {
            return;
        }
        let built = self.env.probe.is_some();
        let p = self.env.probe.get_or_insert_with(|| crate::probe::Probe::new(&self.device));
        p.update(&self.device, &mut self.belt, encoder, &c.base_view, c.size, crate::probe::BLEND_FRAME);
        if !built {
            self.rebuild_globals_bg();
        }
    }

    /// ENHANCEMENT ENH-COAT: the prefiltered mips of the faces drawn since the last run, once all six are in (the filter of
    /// one face reads its neighbours' mip 0). Recorded into `encoder` ahead of the frame that reads the mips; E16's probe of
    /// the frame's faces first ([`Self::refl_probe`]).
    /// ENHANCEMENT E16 / E49 (PERF, E8-FUSE): the probe after the mips (it reads mip 0 alone, the filter writes the mips below it, so
    /// the order changes nothing): its compute pass and its uniform's copy then sit next to the frame's own uploads (one compute and
    /// one copy stretch fewer between the render passes). TEST GLUE `NFS_E8_CUT=nofuse`: the probe first, as before.
    pub(super) fn refl_prefilter(&mut self, encoder: &mut wgpu::CommandEncoder) {
        if crate::dbg::flags().e8_cut.nf_probe {
            self.refl_probe(encoder);
            self.refl_prefilter_mips(encoder);
        } else {
            self.refl_prefilter_mips(encoder);
            self.refl_probe(encoder);
        }
    }

    /// ENHANCEMENT ENH-COAT: [`Self::refl_prefilter`]'s mips.
    fn refl_prefilter_mips(&mut self, encoder: &mut wgpu::CommandEncoder) {
        let (Some(c), Some(coat)) = (self.env.cube.as_mut(), self.env.coat.as_mut()) else { return };
        // (TEST GLUE E8-FACE `NFS_E8_CUT=pfevery2`: a complete cube's mips only every other call, the stale faces kept for the next)
        if crate::dbg::flags().e8_cut.pfevery2 && c.filtered_once {
            use std::sync::atomic::{AtomicU32, Ordering::Relaxed};
            static CALLS: AtomicU32 = AtomicU32::new(0);
            if CALLS.fetch_add(1, Relaxed) % 2 == 1 {
                return;
            }
        }
        // (TEST GLUE E8-FACE `NFS_E8_CUT=noprefilter`: once filtered complete, the mips are not filtered again)
        if crate::dbg::flags().e8_cut.noprefilter && c.faces_done == ALL_FACES && (!c.near || c.faces_done_own == ALL_FACES) && c.filtered_once {
            c.stale = 0;
            c.stale_own = 0;
            return;
        }
        // ENHANCEMENT E49: the player's layers 6..11 like the others, once all six of them are in
        let own = c.near && c.stale_own != 0 && c.faces_done_own == ALL_FACES;
        if (c.stale == 0 || c.faces_done != ALL_FACES) && !own {
            return;
        }
        // ENHANCEMENT E49 (PERF, E8-FUSE): both layer sets in one pass per (mip, face) where both are due (`CoatFilter::record_sets`, the
        // same texels as the passes and copies below); TEST GLUE `NFS_E8_CUT=nofuse`: as before
        if c.near && !crate::dbg::flags().e8_cut.nf_pair {
            let base = if c.stale != 0 && c.faces_done == ALL_FACES { c.stale } else { 0 };
            let (filter, copy) = if own { (c.stale_own & !c.own_same, c.stale_own & c.own_same) } else { (0, 0) };
            let cc = crate::coat::CoatCube { array: &c.array, format: c.format, size: c.size, mask: base, tan_inv: 1.0 / REFL_TAN_HALF, base: 0 };
            // ENHANCEMENT E49 (PERF, E8-FUSE): the float cube's mips in one compute pass (made with storage use, `ensure_refl_cube`);
            // TEST GLUE `NFS_E8_CUT=nfcs`: render passes, both layer sets in one pass per (mip, face)
            if c.format == HDR_FORMAT && c.storage {
                coat.record_sets_cs(&self.device, &mut self.belt, encoder, cc, OWN, filter, copy);
            } else {
                coat.record_sets(&self.device, &mut self.belt, encoder, cc, OWN, filter, copy);
            }
            if base != 0 {
                c.stale = 0;
            }
            if own {
                c.stale_own = 0;
            }
            c.filtered_once = c.faces_done == ALL_FACES && (!c.near || c.faces_done_own == ALL_FACES);
            return;
        }
        if c.stale != 0 && c.faces_done == ALL_FACES {
            coat.record(&self.device, &mut self.belt, encoder, crate::coat::CoatCube { array: &c.array, format: c.format, size: c.size, mask: c.stale, tan_inv: 1.0 / REFL_TAN_HALF, base: 0 });
            c.stale = 0;
        }
        if own {
            // a face with no car near is the same in both layers: its filtered mips are copied (after their filter above)
            coat.record(&self.device, &mut self.belt, encoder, crate::coat::CoatCube { array: &c.array, format: c.format, size: c.size, mask: c.stale_own & !c.own_same, tan_inv: 1.0 / REFL_TAN_HALF, base: OWN });
            for f in 0..FACES {
                if c.stale_own & c.own_same & (1 << f) == 0 {
                    continue;
                }
                for m in 1..crate::coat::MIPS {
                    let s = (c.size >> m).max(1);
                    kit::copy_layer(encoder, &c.array, f, &c.array, OWN + f, m, s);
                }
            }
            c.stale_own = 0;
        }
        c.filtered_once = c.faces_done == ALL_FACES && (!c.near || c.faces_done_own == ALL_FACES);
    }

    /// ENHANCEMENT E49: the near lookup's globals of `scene`'s frame (`fill::NearFrame`): the cube is the twelve-layer one with all its
    /// faces, E49 and E8 on, a view that takes the map (not the mirror, not a face being drawn); `None` = off (the globals' zeros).
    pub(super) fn near_frame(&self, scene: &Scene) -> Option<fill::NearFrame> {
        let c = self.env.cube.as_ref()?;
        // (TEST GLUE E8-FACE `NFS_E8_CUT=nonear`: off)
        let on = !crate::dbg::flags().e8_cut.nonear && self.enhancements.is_on(crate::E49) && self.enhancements.is_on(crate::E8) && c.near && c.faces_done == ALL_FACES && scene.refl > 0.0 && !self.modes.no_reflections && !self.env.building;
        // TEST GLUE: `NFS_NEAR_DEBUG=1` shows the reflection alone on the paint; `=2` also without the box (the plain lookup); `=3` / `=4`
        // the same as a mirror (mip 0); `=5` (NEAR-REFL2) the sphere-map overlay's geometry weights alone (the shader's `env_over`)
        let debug = crate::dbg::flags().near_debug;
        let proxy = if debug.plain() { None } else { near_proxy(&scene.cover, c.eye) };
        on.then_some(fill::NearFrame { own: c.faces_done_own == ALL_FACES, eyes: c.eyes, eye: c.eye, proxy, sky: scene.near_sky, debug: match debug { NearDebug::Overlay => NEAR_DEBUG_OVERLAY, NearDebug::Sharp | NearDebug::SharpPlain => NEAR_DEBUG_SHARP, NearDebug::Refl | NearDebug::ReflPlain => 1, NearDebug::Off => 0 }, dist: c.dist && c.faces_done_own == ALL_FACES && !debug.plain() })
    }

    /// ENHANCEMENT ENH-FE3D: fill all six faces of the environment cube from the CPU — `faces` are six `size x size`
    /// RGBA8 images in `REFL_FACES` order — for a front-end view that has no room round the car (a studio the app
    /// paints). The map is used at once; the car ambient's probe (E16) is projected from it like from drawn faces.
    pub(crate) fn upload_refl_faces(&mut self, size: u32, faces: &[Vec<f32>]) {
        let size = size.clamp(REFL_MIN_SIZE, REFL_MAX_SIZE);
        if faces.len() != 6 || faces.iter().any(|f| f.len() != (size * size * 4) as usize) {
            return;
        }
        // ENHANCEMENT ENH-COAT: float texels (radiance above 1: a studio's soft box), or the surface's 8 bits
        let float = self.hdr_ok && self.enhancements.is_on(crate::E7);
        self.ensure_refl_cube(size, float, false);
        let bgra = is_bgra(self.config.format);
        let c = self.env.cube.as_mut().expect("refl cube");
        for (face, px) in faces.iter().enumerate() {
            let mut data: Vec<u8> = Vec::new();
            if float {
                data.reserve(px.len() * 2);
                for v in px {
                    data.extend_from_slice(&f32_to_f16(*v).to_le_bytes());
                }
            } else {
                data.extend(px.iter().map(|v| (v.clamp(0.0, 1.0) * BYTE + 0.5) as u8));
                if bgra {
                    for t in data.as_chunks_mut::<4>().0 {
                        t.swap(0, 2);
                    }
                }
            }
            let texel = if float { 8 } else { 4 };
            self.queue.write_texture(
                kit::layer_copy(&c.array, 0, face as u32),
                &data,
                wgpu::TexelCopyBufferLayout { offset: 0, bytes_per_row: Some(size * texel), rows_per_image: Some(size) },
                kit::extent(size, size),
            );
        }
        c.faces_done = ALL_FACES;
        c.stale = ALL_FACES;
        if self.enhancements.is_on(crate::E16) && self.enhancements.is_on(crate::E8) && self.compute_supported {
            let built = self.env.probe.is_some();
            let p = self.env.probe.get_or_insert_with(|| crate::probe::Probe::new(&self.device));
            let (array_view, size) = (c.base_view.clone(), c.size);
            let mut encoder = self.frame_cmds.take(&self.device);
            p.update(&self.device, &mut self.belt, &mut encoder, &array_view, size, crate::probe::BLEND);
            self.frame_cmds.park(encoder);
            if !built {
                self.rebuild_globals_bg();
            }
        }
    }

    /// ENHANCEMENT E16: the weight the car shader gives the probe's irradiance this frame (0 = the original's
    /// scalar ambient): E16 and E8 on, all six faces drawn, the probe projected at least once, a scene that
    /// takes the environment map (`Scene::refl`).
    pub(super) fn probe_strength(&self, scene: &Scene) -> f32 {
        let ready = self.enhancements.is_on(crate::E16) && self.enhancements.is_on(crate::E8) && scene.refl > 0.0 && self.env.probe.as_ref().is_some_and(|p| p.ready());
        if !ready { 0.0 } else if self.enhancements.level(crate::E16) >= crate::Enhancements::E16_STRONGER { crate::probe::STRENGTH_STRONG } else { crate::probe::STRENGTH }
    }
}

/// ENHANCEMENT E49 (REFL-DEPTH): the distances of an environment face (`Core::refl_dist`): the face's depth, single-sampled, read texel
/// by texel and made the view depth along the face's axis with the face camera's `near` / `far`; 0 where it is still the clear.
pub(crate) fn refl_dist_source(near: f32, far: f32) -> String {
    let body = r#"
@group(0) @binding(0) var depth: texture_depth_2d;

@fragment
fn fs(@builtin(position) pos: vec4<f32>) -> @location(0) vec4<f32> {
    let d = textureLoad(depth, vec2<i32>(pos.xy), 0);
    let z = FACE_NEAR * FACE_FAR / (FACE_FAR - d * (FACE_FAR - FACE_NEAR));
    return vec4<f32>(select(0.0, z, d < 1.0), 0.0, 0.0, 1.0);
}
"#;
    let consts = format!("const FACE_NEAR: f32 = {near:?};\nconst FACE_FAR: f32 = {far:?};\n");
    crate::wgsl::compose(&[crate::wgsl::FULLSCREEN_VS, &consts, body])
}

/// ENHANCEMENT E49 (PERF, E8-FUSE): the pass that ends an environment face (`Core::face_resolve`): the face's colour loaded unchanged with
/// the geometry mask in its alpha (`near_mask_source`'s rule) into the first target, again into the second (`two`), and the distances
/// (`refl_dist_source`'s rule, the same expression) into the last (`dist`).
pub(crate) fn face_resolve_source(near: f32, far: f32, two: bool, dist: bool) -> String {
    let mut out = String::from("struct Out {\n    @location(0) a: vec4<f32>,\n");
    let mut set = String::from("    o.a = m;\n");
    let mut loc = 1;
    if two {
        out += &format!("    @location({loc}) b: vec4<f32>,\n");
        set += "    o.b = m;\n";
        loc += 1;
    }
    if dist {
        out += &format!("    @location({loc}) d: vec4<f32>,\n");
        set += "    let z = FACE_NEAR * FACE_FAR / (FACE_FAR - d * (FACE_FAR - FACE_NEAR));\n    o.d = vec4<f32>(select(0.0, z, d < 1.0), 0.0, 0.0, 1.0);\n";
    }
    out += "}\n";
    let body = format!(
        r#"
@group(0) @binding(0) var depth: texture_depth_2d;
@group(0) @binding(1) var face: texture_2d<f32>;

{out}
@fragment
fn fs(@builtin(position) pos: vec4<f32>) -> Out {{
    let px = vec2<i32>(pos.xy);
    let d = textureLoad(depth, px, 0);
    let c = textureLoad(face, px, 0);
    let m = vec4<f32>(c.rgb, select(0.0, 1.0, d < 1.0));
    var o: Out;
{set}    return o;
}}
"#
    );
    let consts = format!("const FACE_NEAR: f32 = {near:?};\nconst FACE_FAR: f32 = {far:?};\n");
    crate::wgsl::compose(&[crate::wgsl::FULLSCREEN_VS, &consts, &body])
}

/// ENHANCEMENT E49 (NEAR-REFL2): the geometry mask of an environment face (`Core::near_mask`): the face's depth, single-sampled,
/// read texel by texel; anything nearer than the clear (1.0) is geometry.
pub(crate) fn near_mask_source() -> String {
    crate::wgsl::compose(&[
        crate::wgsl::FULLSCREEN_VS,
        r#"
@group(0) @binding(0) var depth: texture_depth_2d;

@fragment
fn fs(@builtin(position) pos: vec4<f32>) -> @location(0) vec4<f32> {
    let d = textureLoad(depth, vec2<i32>(pos.xy), 0);
    return vec4<f32>(0.0, 0.0, 0.0, select(0.0, 1.0, d < 1.0));
}
"#,
    ])
}
