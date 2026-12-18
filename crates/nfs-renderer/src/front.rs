//! The renderer the game talks to: a front over the GPU core ([`crate::gpu::Core`]).
//!
//! **The command list.** Every change the game makes to the renderer while it runs — vertex and
//! texture rewrites, the state setters, an offscreen pass (the rear-view mirror, the front end's
//! 3-D widgets), a new material or dynamic mesh, a resize — is recorded here, in call order, into
//! one [`CmdList`], and the core executes the list at the start of the frame's encode
//! ([`Core::apply`](crate::gpu::Core::apply)). Nothing but the list and the frame's [`Scene`] reaches
//! the GPU side, so a frame is one self-contained hand-off: with the render thread on
//! ([`Renderer::enable_render_thread`]) the core lives on that thread, the list and a copy of the
//! scene go over to it, and the main thread simulates and builds the next frame while the thread
//! encodes, submits and presents this one (at most one frame in flight — the next hand-off waits for
//! the thread to finish the last). With it off the core runs the same list on the calling thread.
//!
//! What the callers read back — the ids they are handed, [`Renderer::mesh_writes`],
//! [`Renderer::material_texture`], the size — is answered from a small mirror of the core's tables
//! kept here, so no query waits for the thread. The bulk loaders (`upload_mesh`, `upload_texture*`)
//! and the read-backs (`render_to_image`) are the one thing that does: they need
//! the core in hand, so they first take it back (waiting for the frame in flight) and run the list.

use crate::gpu::{Core, MaterialId, MeshId, OffscreenSpec, TextureId};
use crate::owned::{Capture, GpuSet, InputHash, Kind, MemoKind, MemoState, Slots, UploadMemo};
use crate::{Camera, MipAlpha, FakeSortMode, LensRead, MaterialDesc, MeshData, Scene, TextureData, Vertex};
use anyhow::Result;
use std::collections::HashMap;
use std::sync::Arc;
use std::sync::mpsc::{Receiver, Sender, channel};
use nfs_window::Window;

/// One recorded mutation. Byte payloads live in [`CmdList::bytes`].
pub(crate) enum Cmd {
    /// `bytes[start..start + len]` into mesh `mesh`'s vertex range (validated on the front). `merged` earlier writes of the same
    /// mesh and length were overwritten in place by this one (`Renderer::push_write`); `merged_alpha_one`: all of their vertices had alpha 1
    WriteMesh { mesh: u32, start: usize, len: usize, merged: u32, merged_alpha_one: bool },
    /// one mip level of a texture, `height` tight rows of `4 · width` bytes at `bytes[start..]`
    UpdateTextureLevel { texture: u32, level: u32, width: u32, height: u32, start: usize, len: usize },
    HeadlightMap(Vec<u8>),
    Projector(Option<TextureId>),
    HeadlightTexture(Option<TextureId>),
    MirrorView(bool),
    Trilinear(bool),
    FakeSort(FakeSortMode),
    Gamma(f32),
    /// ENHANCEMENT E37: a camera cut the renderer cannot see (a view change, a replay jump, photo mode, a pause): the temporal
    /// history (FSR's, the vectors' previous frame) is dropped at the next frame
    TemporalCut,
    /// the enhanced game's switches ([`crate::Enhancements`])
    Enhancements(crate::Enhancements),
    /// PERF (PERF-D): queue the race's pipeline sets on the builder thread
    PrewarmPipelines,
    /// PERF (FE-PREWARM): queue the front end's first 3-D frame's whole pipeline sets on the builder thread
    PrewarmFrontEnd,
    /// PERF (PERF-D): the frames wait for the exact pipeline sets (a still) instead of drawing a stand-in
    ExactPipelines(bool),
    /// ENHANCEMENT ENH-AUTO: the first run's measurement runs (no prewarm of other light states)
    AutoProbe(bool),
    /// PORT-DEVIATION D11: the race's video mode (a window or full screen; `Renderer::set_mode_frame`)
    ModeFrame(Option<(u32, u32)>),
    /// ENHANCEMENT ENH-LIVETEX: a texture's HD twin (E41), a mesh's refined twin (E42), a replaced twin's memory back
    TextureTwin(TextureId, Option<TextureId>),
    MeshTwin(MeshId, Option<MeshId>),
    ReleaseTexture(TextureId),
    /// ENHANCEMENT ENH-LIVELEAK
    ReleaseMesh(MeshId),
    /// ENHANCEMENT ENH-LIVELEAK
    RecycleReleased,
    /// ISS36-VRAM-LEAK: a material nothing draws any more (its bind groups let go of its textures)
    ReleaseMaterial(MaterialId),
    Resize(u32, u32),
    /// PLATFORM GLUE (Android): a new surface of the window after the background
    #[cfg(target_os = "android")]
    NewSurface,
    LensProbe(bool),
    /// a new material at the slot the front handed out (ISS36-VRAM-LEAK: a released one's, or the next)
    CreateMaterial(MaterialDesc, MaterialId),
    DuplicateMaterial { id: MaterialId, texture: TextureId, at: MaterialId },
    /// a dynamic mesh at the slot the front handed out (ISS36-VRAM-REUSE: a released one's, or the next)
    DynamicMesh(Box<MeshData>, MeshId),
    Offscreen(Box<OffscreenJob>),
    /// ENHANCEMENT E8: one environment face of the player's car
    ReflFace(Box<ReflFaceJob>),
    /// ENHANCEMENT ENH-FE3D: the six faces from the CPU (a front-end studio): size, six RGBA8 images
    ReflUpload(u32, Vec<Vec<f32>>),
}

/// ENHANCEMENT E8: one environment face to draw ([`Renderer::render_refl_face`]): `face` (0..6, `gpu::REFL_FACES`), its `size`², the
/// clear colour and `depth_far`, the far plane of the pass's screen z.
#[derive(Clone, Copy, Debug)]
pub struct EnvFace {
    pub face: u32,
    pub size: u32,
    pub clear: [f64; 4],
    pub depth_far: f32,
}

pub(crate) struct ReflFaceJob {
    pub scene: Scene,
    pub camera: Camera,
    pub face: u32,
    pub size: u32,
    pub clear: [f64; 4],
    pub depth_far: f32,
    /// ENHANCEMENT E49: the face of the twelve-layer cube, with the near cars' scene drawn over it for the player's layer (`Some`);
    /// `None` = E8's face as it was
    pub near: Option<Scene>,
    /// ENHANCEMENT E49 (REFL-VIEW): with `near`, the player's layers of the face are drawn too (the near cars, the distances, layer
    /// `6 + face`); `false` = only the face every car's coat reads (layer `face`, its eye kept), the player's layers left as they were.
    /// ENHANCEMENT E8 (REFL-SLOWCUBE): without `near`, `true` = a race's face of E8's cube alone that keeps its distances and eye
    /// for the player's coat (`render_refl_face_depth`)
    pub own: bool,
}

pub(crate) struct OffscreenJob {
    pub scene: Scene,
    pub camera: Camera,
    pub width: u32,
    pub height: u32,
    pub reuse: Option<TextureId>,
    pub clear: Option<[f64; 4]>,
    pub depth_far: Option<f32>,
    /// the texture id the front handed out for it
    pub id: TextureId,
}

/// A frame's mutations, in call order.
#[derive(Default)]
pub(crate) struct CmdList {
    pub cmds: Vec<Cmd>,
    pub bytes: Vec<u8>,
    /// index in `cmds` after the last offscreen pass: a queued texture level is only overwritten in
    /// place by a later write of the same level past this point (the pass in between must see the
    /// first)
    barrier: usize,
    /// index in `cmds` after the last command that is neither a vertex nor a texture-level write: a queued vertex write is only
    /// overwritten in place by a later write of the same mesh and length past this point (`Renderer::push_write`)
    mesh_barrier: usize,
}

impl CmdList {
    /// Both barriers back to the start (the list was just applied).
    fn reset_barriers(&mut self) {
        self.barrier = 0;
        self.mesh_barrier = 0;
    }
}

struct Job {
    core: Box<Core>,
    list: CmdList,
    scene: Scene,
    camera: Camera,
}

struct Done {
    core: Box<Core>,
    list: CmdList,
    scene: Scene,
    result: Result<()>,
    /// the lens-flare read-backs the core had finished by the end of the frame
    lens: Vec<LensRead>,
}

/// The render thread: owns the core while a frame is in flight.
struct Worker {
    tx: Option<Sender<Job>>,
    rx: Receiver<Done>,
    handle: Option<std::thread::JoinHandle<()>>,
    in_flight: bool,
}

#[derive(Clone, Copy)]
struct MeshMirror {
    vertex_len: u64,
    writes: u32,
    /// ISS36-VRAM-REUSE: the index bytes ([`Renderer::set_bytes`])
    index_len: u64,
}

pub struct Renderer {
    /// `None` while a frame is in flight on the render thread
    core: Option<Box<Core>>,
    worker: Option<Worker>,
    list: CmdList,
    /// a list and a scene the thread handed back, reused for the next frame
    spare_list: Option<CmdList>,
    spare_scene: Option<Scene>,
    /// the error of the last frame the thread drew, reported by the next [`Self::render`]
    pending_err: Option<anyhow::Error>,
    /// lens-flare read-backs the render thread handed back, not yet taken
    lens_done: Vec<LensRead>,
    // the mirror of the core's tables
    size: (u32, u32),
    meshes: Vec<MeshMirror>,
    n_textures: u32,
    white: TextureId,
    material_tex: Vec<TextureId>,
    /// ENHANCEMENT E8 / E49 (REFL-VIEW): per material, whether its draw reads the environment cube (a clear-coat class, or the
    /// sphere-map pass that E49's overlay replaces on the player's car)
    material_env: Vec<bool>,
    offscreen: HashMap<u32, (u32, u32)>,
    /// the last [`Self::set_gamma`] value, so an unchanged one records nothing
    gamma: f32,
    /// the last [`Self::set_enhancements`] value, so an unchanged one records nothing
    enhancements: crate::Enhancements,
    /// ENHANCEMENT E33: the display does extended-range output (probed once at the start, on the main thread)
    edr_ok: bool,
    /// ENH-LITE: the adapter's class, read once at the start
    gpu_class: crate::GpuClass,
    /// the last [`Self::set_exact_pipelines`] value
    exact_pipelines: bool,
    /// TOOLING (server re-simulation, `Self::headless`): no device, no window, nothing is drawn or recorded. The ids and counts a
    /// caller reads back (meshes, textures, materials, the surface's size) are handed out exactly as with a device.
    headless: bool,
    /// ISS36-VRAM-LEAK (`crate::owned`): the slots' generations, the open captures, and the material slots released (waiting for
    /// [`Self::recycle_released`]) and free to hand out again
    owned: Owned,
}

/// ISS36-VRAM-LEAK: the front's half of the ownership bookkeeping (`crate::owned`).
#[derive(Default)]
struct Owned {
    tex: Slots,
    mesh: Slots,
    mat: Slots,
    captures: Vec<Capture>,
    pending_mat: Vec<u32>,
    free_mat: Vec<u32>,
    /// ISS36-VRAM-REUSE: the mesh slots released (waiting for [`Renderer::recycle_released`]) and free to hand out again - static and
    /// dynamic meshes alike; the front hands every mesh slot out, the core puts the mesh there (`Core::add_mesh`)
    pending_mesh: Vec<u32>,
    free_mesh: Vec<u32>,
    /// ISS36-VRAM-REUSE: the twins the core holds (E41 texture -> HD texture, E42 mesh -> refined mesh) and the other way round, so a
    /// release here follows the core's (a base's twin goes with it) and a twin another base took over is kept
    tex_twin: HashMap<u32, u32>,
    tex_twin_of: HashMap<u32, u32>,
    mesh_twin: HashMap<u32, u32>,
    mesh_twin_of: HashMap<u32, u32>,
    /// ISS36-VRAM-REUSE: the textures rewritten since their upload (`update_texture`): an upload memo does not answer with one
    written_tex: std::collections::HashSet<u32>,
    /// ISS36-VRAM-REUSE: each texture slot's bytes, about ([`Renderer::set_bytes`])
    tex_bytes: Vec<u64>,
    /// TEST GLUE (`NFS_RES_CHECK`): the released slots a scene was already reported drawing (kind, slot)
    warned: std::collections::HashSet<(u8, u32)>,
}

impl Renderer {
    pub fn new(window: Arc<Window>) -> Result<Self> {
        let core = Core::new(window)?;
        let size = core.size();
        let meshes = core.mesh_infos().into_iter().map(|(vertex_len, writes)| MeshMirror { vertex_len, writes, index_len: 0 }).collect();
        Ok(Self {
            n_textures: core.texture_count(),
            white: core.white(),
            material_tex: core.material_textures(),
            material_env: core.material_env_reads(),
            offscreen: core.offscreen_sizes(),
            gamma: 1.0,
            enhancements: crate::Enhancements::ORIGINAL,
            edr_ok: core.edr_available(),
            gpu_class: core.gpu_class(),
            exact_pipelines: false,
            meshes,
            size,
            core: Some(Box::new(core)),
            worker: None,
            list: CmdList::default(),
            spare_list: None,
            spare_scene: None,
            pending_err: None,
            lens_done: Vec::new(),
            headless: false,
            owned: Owned::default(),
        })
    }

    /// ENHANCEMENT E33: the display does extended-range (EDR / HDR) output; always false off macOS.
    pub fn edr_available(&self) -> bool {
        self.edr_ok
    }

    /// **TOOLING (server re-simulation, `open-unleashed --resim`; not the original's):** a renderer with no GPU device, no window and no
    /// surface, `size` pixels large. Every upload only does the bookkeeping the device-backed renderer mirrors (ids, vertex lengths,
    /// the materials' textures, the offscreen sizes: the first texture is the 1x1 white one `Core::new` makes), every draw and every
    /// recorded state change is dropped, and [`Self::render`] succeeds without drawing. What the simulation reads from a renderer is
    /// only these counts and the size, so a race built on this one plays the same ticks as on a device.
    pub fn headless(size: (u32, u32)) -> Self {
        Self {
            core: None,
            worker: None,
            list: CmdList::default(),
            spare_list: None,
            spare_scene: None,
            pending_err: None,
            lens_done: Vec::new(),
            size,
            meshes: Vec::new(),
            n_textures: 1,
            white: TextureId(0),
            material_tex: Vec::new(),
            material_env: Vec::new(),
            offscreen: HashMap::new(),
            gamma: 1.0,
            enhancements: crate::Enhancements::ORIGINAL,
            edr_ok: false,
            gpu_class: crate::GpuClass::Strong,
            exact_pipelines: false,
            headless: true,
            owned: Owned::default(),
        }
    }

    /// Whether this renderer is the device-less one of [`Self::headless`].
    pub fn is_headless(&self) -> bool {
        self.headless
    }

    /// Record a state change for the next frame (dropped by a headless renderer, which has no frame).
    fn rec(&mut self, c: Cmd) {
        if !self.headless {
            self.list.cmds.push(c);
            self.list.mesh_barrier = self.list.cmds.len();
        }
    }

    /// Move the encode / submit / present of every frame to a render thread of its own. From here
    /// [`Self::render`] hands the frame over and returns; the pixels drawn for a scene are the same.
    pub fn enable_render_thread(&mut self) {
        if self.worker.is_some() || self.headless {
            return;
        }
        let (tx, jobs) = channel::<Job>();
        let (done_tx, rx) = channel::<Done>();
        let handle = std::thread::Builder::new()
            .name("nfs-render".into())
            .spawn(move || {
                while let Ok(Job { mut core, mut list, scene, camera }) = jobs.recv() {
                    core.frame_begin();
                    core.apply(&mut list);
                    let result = core.render(&scene, &camera);
                    let lens = core.take_lens();
                    if done_tx.send(Done { core, list, scene, result, lens }).is_err() {
                        break;
                    }
                }
            })
            .expect("render thread");
        self.worker = Some(Worker { tx: Some(tx), rx, handle: Some(handle), in_flight: false });
    }

    pub fn render_thread(&self) -> bool {
        self.worker.is_some()
    }

    /// Wait for the frame in flight, if any, and take the core back.
    fn wait_home(&mut self) {
        let Some(w) = self.worker.as_mut().filter(|w| w.in_flight) else { return };
        let d = w.rx.recv().expect("render thread died");
        w.in_flight = false;
        self.core = Some(d.core);
        self.spare_list = Some(d.list);
        self.spare_scene = Some(d.scene);
        self.lens_done.extend(d.lens);
        if let Err(e) = d.result {
            self.pending_err = Some(e);
        }
    }

    /// The core in hand with everything recorded so far executed.
    fn home(&mut self) -> &mut Core {
        self.wait_home();
        let core = self.core.as_mut().expect("core home");
        // TEST GLUE (CPU-FRAME, `NFS_CPU_FRAME=1`): the command list's execution (the mirror's and the environment faces' passes)
        let cpu = crate::prof::cpu_span("renderer: command list (mirror / env faces)");
        core.apply(&mut self.list);
        drop(cpu);
        self.list.reset_barriers();
        core
    }

    /// Draw a frame: the recorded commands, then the scene, into the window's next image, presented.
    /// With the render thread on, this hands the frame over (after the previous one is done) and
    /// returns; a failure of a frame is reported by the next call.
    pub fn render(&mut self, scene: &Scene, camera: &Camera) -> Result<()> {
        if self.headless {
            return Ok(());
        }
        self.check_scene(scene, "frame");
        if self.worker.is_none() {
            let core = self.core.as_mut().expect("core home");
            core.frame_begin();
            core.apply(&mut self.list);
            self.list.reset_barriers();
            let res = core.render(scene, camera);
            self.release_dropped();
            return res;
        }
        self.wait_home();
        if let Some(e) = self.pending_err.take() {
            return Err(e);
        }
        let core = self.core.take().expect("core home");
        let list = std::mem::replace(&mut self.list, self.spare_list.take().unwrap_or_default());
        self.list.reset_barriers();
        let mut copy = self.spare_scene.take().unwrap_or_default();
        scene.copy_into(&mut copy);
        let w = self.worker.as_mut().expect("worker");
        w.in_flight = true;
        w.tx.as_ref().expect("sender").send(Job { core, list, scene: copy, camera: *camera }).expect("render thread died");
        self.release_dropped();
        Ok(())
    }

    /// ISS36-VRAM-LEAK: the sets of owners dropped since the last frame ([`crate::release_later`]) given back, after the frame
    /// that may still show them was handed over (the releases land at the start of the next frame's encode).
    fn release_dropped(&mut self) {
        for set in crate::owned::take_later() {
            self.release_set(set);
        }
    }

    pub fn resize(&mut self, width: u32, height: u32) {
        if width == 0 || height == 0 {
            return;
        }
        self.size = (width, height);
        self.rec(Cmd::Resize(width, height));
    }

    /// PLATFORM GLUE (Android): the app is back from the background, where its native surface was destroyed: the next frame draws to a
    /// new one.
    #[cfg(target_os = "android")]
    pub fn recreate_surface(&mut self) {
        self.rec(Cmd::NewSurface);
    }

    /// The surface's pixel size.
    pub fn size(&self) -> (u32, u32) {
        (self.size.0.max(1), self.size.1.max(1))
    }

    pub fn aspect(&self) -> f32 {
        self.size.0 as f32 / self.size.1.max(1) as f32
    }

    /// A mesh whose vertices are rewritten every frame — [`Self::write_mesh_vertices`]. The index
    /// buffer and the index count are fixed at upload; only the vertex data moves.
    /// ISS36-VRAM-REUSE: a released mesh's slot after a recycle, as a static mesh's (until then the table grew by every pool of every
    /// race: ~270 rows a race load).
    pub fn upload_dynamic_mesh(&mut self, mesh: &MeshData) -> MeshId {
        let memo = self.memo_hash(MemoKind::DynamicMesh, |h| hash_mesh(h, mesh));
        if let Some(ids) = memo.and_then(|k| self.memo_take(MemoKind::DynamicMesh, k)) {
            return MeshId(ids[0]);
        }
        // the core's vertex buffer: the bytes rounded up to 4, none for no vertices (`create_buffer_init` makes an empty buffer
        // then; the mirror said 4, so a write the core's buffer cannot take passed here)
        let vertex_len = (std::mem::size_of_val(mesh.vertices.as_slice()) as u64).next_multiple_of(4);
        let id = self.mesh_slot(vertex_len, std::mem::size_of_val(mesh.indices.as_slice()) as u64);
        self.rec(Cmd::DynamicMesh(Box::new(mesh.clone()), id));
        self.hand(Kind::Mesh, id.0);
        if let Some(k) = memo {
            self.memo_put(MemoKind::DynamicMesh, k, &[id.0]);
        }
        id
    }

    /// ISS36-VRAM-REUSE: a mesh slot - a released one's when one is free, else the next - with its mirror entry.
    fn mesh_slot(&mut self, vertex_len: u64, index_len: u64) -> MeshId {
        let m = MeshMirror { vertex_len, writes: 0, index_len };
        match self.owned.free_mesh.pop() {
            Some(i) => {
                self.meshes[i as usize] = m;
                MeshId(i)
            }
            None => {
                self.meshes.push(m);
                MeshId(self.meshes.len() as u32 - 1)
            }
        }
    }

    fn push_write(&mut self, id: MeshId, bytes: &[u8]) {
        if bytes.is_empty() {
            return;
        }
        let m = &mut self.meshes[id.0 as usize];
        m.writes = m.writes.wrapping_add(1);
        if self.headless {
            return;
        }
        // MEM-FOOT (picture identical): a queued write of the same mesh and length since the last other command is overwritten in
        // place - the later write covers the same vertex range and nothing draws in between, so the buffer ends up as the two writes
        // left it - and the core still counts both writes and ANDs both alphas (`Core::defer_mesh_write`). Without it the ticks a
        // scripted race does not draw (`--autotest`) queued every car's morph rewrites: 5.5 GB of vertex bytes in a 106 s race,
        // copied once more by the core when the still was drawn
        let barrier = self.list.mesh_barrier;
        let same = self.list.cmds[barrier..].iter_mut().find_map(|c| match c {
            Cmd::WriteMesh { mesh, start, len, merged, merged_alpha_one } if *mesh == id.0 && *len == bytes.len() => Some((*start, merged, merged_alpha_one)),
            _ => None,
        });
        match same {
            Some((start, merged, merged_alpha_one)) => {
                let old = &mut self.list.bytes[start..start + bytes.len()];
                *merged_alpha_one &= crate::solid::vertex_bytes_alpha_one(old);
                *merged = merged.wrapping_add(1);
                old.copy_from_slice(bytes);
            }
            None => {
                let start = self.list.bytes.len();
                self.list.bytes.extend_from_slice(bytes);
                self.list.cmds.push(Cmd::WriteMesh { mesh: id.0, start, len: bytes.len(), merged: 0, merged_alpha_one: true });
            }
        }
    }

    /// Rewrite a dynamic mesh's vertices. The slice must be no longer than the one it was uploaded
    /// with; anything else is ignored.
    pub fn write_mesh_vertices(&mut self, id: MeshId, vertices: &[Vertex]) {
        let Some(m) = self.meshes.get(id.0 as usize) else { return };
        let bytes: &[u8] = bytemuck::cast_slice(vertices);
        if bytes.len() as u64 > m.vertex_len {
            return;
        }
        self.push_write(id, bytes);
    }

    /// New vertices for a mesh already uploaded, the same count — the morphing parts of a car
    /// (its roof) rewrite theirs when the animation moves.
    pub fn update_mesh_vertices(&mut self, id: MeshId, vertices: &[Vertex]) {
        if let Some(m) = self.meshes.get(id.0 as usize)
            && std::mem::size_of_val(vertices) as u64 == m.vertex_len
        {
            self.push_write(id, bytemuck::cast_slice(vertices));
        }
    }

    /// The number of vertex writes mesh `id` has had since its upload (0 for an unknown mesh): equal
    /// before and after a stretch of time means nobody wrote its vertices in between.
    pub fn mesh_writes(&self, id: MeshId) -> u32 {
        self.meshes.get(id.0 as usize).map_or(0, |m| m.writes)
    }

    pub fn upload_mesh(&mut self, mesh: &MeshData) -> MeshId {
        let memo = self.memo_hash(MemoKind::Mesh, |h| hash_mesh(h, mesh));
        if let Some(ids) = memo.and_then(|k| self.memo_take(MemoKind::Mesh, k)) {
            return MeshId(ids[0]);
        }
        // `Core::upload_mesh` records the vertex bytes as they are (no rounding, unlike a dynamic mesh)
        let vertex_len = std::mem::size_of_val(mesh.vertices.as_slice()) as u64;
        // ENHANCEMENT ENH-LIVELEAK / ISS36-VRAM-REUSE: a recycled slot of a released mesh, handed out here
        let id = self.mesh_slot(vertex_len, std::mem::size_of_val(mesh.indices.as_slice()) as u64);
        if !self.headless {
            let core = self.home();
            let got = core.upload_mesh(mesh, id);
            debug_assert_eq!(got, id);
            let made = core.mesh_vertex_len(id);
            if made != vertex_len {
                // PORT-DEVIATION D73: the core could not make the mesh's buffers (an empty mesh in its place): no write is let through
                debug_assert_eq!(made, 0, "mesh {} vertex range", id.0);
                self.meshes[id.0 as usize] = MeshMirror { vertex_len: 0, writes: 0, index_len: 0 };
            }
        }
        self.hand(Kind::Mesh, id.0);
        if let Some(k) = memo {
            self.memo_put(MemoKind::Mesh, k, &[id.0]);
        }
        id
    }

    pub fn upload_texture(&mut self, tex: &TextureData) -> TextureId {
        self.upload_texture_mips(tex.width, tex.height, &tex.mips)
    }

    /// ENHANCEMENT E53: [`Self::upload_texture`] of a bitmap font's glyph atlas (alpha = coverage): an ordinary texture, which
    /// E53's level 2 («+ sharp pictures») leaves out of the pictures it samples bicubically (the letters are the open font's,
    /// drawn at the window's pixels; a `.ffn` glyph keeps the original's sample).
    pub fn upload_glyph_atlas(&mut self, tex: &TextureData) -> TextureId {
        let memo = self.memo_hash(MemoKind::Texture(TEX_GLYPHS), |h| hash_levels(h, tex.width, tex.height, &tex.mips, None));
        if let Some(ids) = memo.and_then(|k| self.memo_take(MemoKind::Texture(TEX_GLYPHS), k)) {
            return TextureId(ids[0]);
        }
        let id = if self.headless {
            self.next_texture_id()
        } else {
            let core = self.home();
            let id = core.upload_glyph_atlas(tex);
            self.n_textures = core.texture_count();
            self.hand(Kind::Texture, id.0);
            id
        };
        if let Some(k) = memo {
            self.memo_put(MemoKind::Texture(TEX_GLYPHS), k, &[id.0]);
        }
        self.note_tex_bytes(id.0, level_bytes(&tex.mips, None));
        id
    }

    /// ISS36-VRAM-REUSE: texture `i`'s bytes on the GPU, about (the levels given; a generated chain a third more), for
    /// [`Self::set_bytes`].
    fn note_tex_bytes(&mut self, i: u32, bytes: u64) {
        let i = i as usize;
        if self.owned.tex_bytes.len() <= i {
            self.owned.tex_bytes.resize(i + 1, 0);
        }
        self.owned.tex_bytes[i] = bytes;
    }

    /// ISS36-VRAM-REUSE (port-side resource management): about how many bytes of video memory the resources of `set` that are still
    /// its own take (textures by their levels, meshes by their vertex and index bytes; materials nothing): what a bounded cache of
    /// uploaded models weighs its entries by.
    pub fn set_bytes(&self, set: &GpuSet) -> u64 {
        let o = &self.owned;
        let tex: u64 = set.textures.iter().filter(|&&(i, g)| o.tex.current(i, g)).map(|&(i, _)| o.tex_bytes.get(i as usize).copied().unwrap_or(0)).sum();
        let mesh: u64 = set.meshes.iter().filter(|&&(i, g)| o.mesh.current(i, g)).map(|&(i, _)| self.meshes.get(i as usize).map_or(0, |m| m.vertex_len + m.index_len)).sum();
        tex + mesh
    }

    /// The next free texture id (a headless renderer's uploads: one id each, in call order, as `Core` hands them).
    fn next_texture_id(&mut self) -> TextureId {
        self.n_textures += 1;
        let id = TextureId(self.n_textures - 1);
        self.hand(Kind::Texture, id.0);
        id
    }

    /// ISS36-VRAM-LEAK: slot `i` of `kind` was handed out: a new generation, noted in the open captures. ISS36-VRAM-REUSE: a recycled
    /// slot inherits no twin and no "written" mark (the core's `add_texture` / `add_mesh` clear its twin as well).
    fn hand(&mut self, kind: Kind, i: u32) {
        let o = &mut self.owned;
        let g = match kind {
            Kind::Texture => {
                o.written_tex.remove(&i);
                if let Some(t) = o.tex_twin.remove(&i) {
                    o.tex_twin_of.remove(&t);
                }
                o.tex.handed(i)
            }
            Kind::Mesh => {
                if let Some(t) = o.mesh_twin.remove(&i) {
                    o.mesh_twin_of.remove(&t);
                }
                o.mesh.handed(i)
            }
            Kind::Material => o.mat.handed(i),
        };
        crate::owned::note(&mut o.captures, kind, i, g);
    }

    /// ISS36-VRAM-REUSE: with an upload memo the innermost capture, the hash of an upload's inputs (`f` feeds them), else `None`.
    fn memo_hash(&self, kind: MemoKind, f: impl FnOnce(&mut InputHash)) -> Option<u128> {
        if !matches!(self.owned.captures.last(), Some(Capture::Memo(_))) {
            return None;
        }
        let tag = match kind {
            MemoKind::Texture(t) => 0x100 | t as u64,
            MemoKind::Mesh => 1,
            MemoKind::DynamicMesh => 2,
            MemoKind::Material => 3,
        };
        let mut h = InputHash::new(tag);
        f(&mut h);
        Some(h.finish())
    }

    /// ISS36-VRAM-REUSE: the resources the open memo's previous pass made for an upload of the same kind and inputs, when they are
    /// still the ones it made (not released, never written since).
    fn memo_take(&mut self, kind: MemoKind, hash: u128) -> Option<Vec<u32>> {
        let Owned { captures, tex, mesh, mat, written_tex, .. } = &mut self.owned;
        let meshes = &self.meshes;
        let Some(Capture::Memo(m)) = captures.last_mut() else { return None };
        m.take(kind, hash, |e| {
            e.ids.iter().all(|&(i, g)| match e.kind.kind() {
                Kind::Texture => tex.current(i, g) && !written_tex.contains(&i),
                Kind::Mesh => mesh.current(i, g) && meshes.get(i as usize).is_some_and(|m| m.writes == 0),
                Kind::Material => mat.current(i, g),
            })
        })
    }

    /// ISS36-VRAM-REUSE: an upload made afresh under the open memo, written down with its slots' generations.
    fn memo_put(&mut self, kind: MemoKind, hash: u128, ids: &[u32]) {
        let Owned { captures, tex, mesh, mat, .. } = &mut self.owned;
        let slots = match kind.kind() {
            Kind::Texture => &*tex,
            Kind::Mesh => &*mesh,
            Kind::Material => &*mat,
        };
        let ids = ids.iter().map(|&i| (i, slots.generation(i))).collect();
        if let Some(Capture::Memo(m)) = captures.last_mut() {
            m.put(kind, hash, ids);
        }
    }

    /// ISS36-VRAM-REUSE: open an upload memo (`crate::UploadMemo`): the uploads from here until [`Self::memo_end`] are written down by
    /// their inputs (and belong to no capture opened before: the memo owns them), and those whose inputs equal an upload of `prev` (the
    /// same load's earlier pass) get `prev`'s resource back while it is still the one it made. Nothing nested in it is answered from it.
    pub fn memo_begin(&mut self, prev: Option<UploadMemo>) {
        self.owned.captures.push(Capture::Memo(Box::new(MemoState::new(prev.unwrap_or_default()))));
    }

    /// ISS36-VRAM-REUSE: close the innermost memo: this pass's memo (what was taken from the previous one and what was made afresh);
    /// whatever of the previous pass's memo nothing took is given back now.
    pub fn memo_end(&mut self) -> UploadMemo {
        match self.owned.captures.pop() {
            Some(Capture::Memo(m)) => {
                let (memo, left) = m.finish();
                self.release_set(left);
                memo
            }
            other => {
                tracing::warn!("memo_end without an open memo");
                if let Some(c) = other {
                    self.owned.captures.push(c);
                }
                UploadMemo::default()
            }
        }
    }

    /// [`Self::upload_texture`] over borrowed levels, so a caller that keeps its pixels does not
    /// clone a whole mip chain just to hand it over.
    pub fn upload_texture_mips(&mut self, width: u32, height: u32, mips: &[Vec<u8>]) -> TextureId {
        let memo = self.memo_hash(MemoKind::Texture(TEX_LEVELS), |h| hash_levels(h, width, height, mips, None));
        if let Some(ids) = memo.and_then(|k| self.memo_take(MemoKind::Texture(TEX_LEVELS), k)) {
            return TextureId(ids[0]);
        }
        let id = if self.headless {
            self.next_texture_id()
        } else {
            let core = self.home();
            let id = core.upload_texture_mips(width, height, mips);
            self.n_textures = core.texture_count();
            self.hand(Kind::Texture, id.0);
            id
        };
        if let Some(k) = memo {
            self.memo_put(MemoKind::Texture(TEX_LEVELS), k, &[id.0]);
        }
        self.note_tex_bytes(id.0, level_bytes(mips, None));
        id
    }

    /// ENHANCEMENT E2: [`Self::upload_texture_mips`] for a single level (`rgba`, `width x height`)
    /// that gets a generated mip chain beneath it (`MipAlpha` says how alpha is filtered). While
    /// E2 is off the texture is sampled at level 0 only, as the original's. For the cars' pages and
    /// the sprites, never the track's own textures.
    pub fn upload_texture_generated(&mut self, width: u32, height: u32, rgba: &[u8], alpha: MipAlpha) -> TextureId {
        let memo = self.memo_hash(MemoKind::Texture(TEX_GENERATED), |h| hash_levels(h, width, height, std::slice::from_ref(&rgba), Some(alpha)));
        if let Some(ids) = memo.and_then(|k| self.memo_take(MemoKind::Texture(TEX_GENERATED), k)) {
            return TextureId(ids[0]);
        }
        let id = if self.headless {
            self.next_texture_id()
        } else {
            let core = self.home();
            let id = core.upload_texture_generated(width, height, rgba, alpha);
            self.n_textures = core.texture_count();
            self.hand(Kind::Texture, id.0);
            id
        };
        if let Some(k) = memo {
            self.memo_put(MemoKind::Texture(TEX_GENERATED), k, &[id.0]);
        }
        self.note_tex_bytes(id.0, level_bytes(std::slice::from_ref(&rgba), Some(alpha)));
        id
    }

    /// Several textures at once, the ids in the order given (the next free ones, as the same number
    /// of [`Self::upload_texture_mips`] calls would hand them).
    pub fn upload_textures(&mut self, items: &[(u32, u32, &[Vec<u8>])]) -> Vec<TextureId> {
        let kind = MemoKind::Texture(TEX_BATCH);
        let memo = self.memo_hash(kind, |h| items.iter().for_each(|&(w, ht, m)| hash_levels(h, w, ht, m, None)));
        if let Some(ids) = memo.and_then(|k| self.memo_take(kind, k)) {
            return ids.into_iter().map(TextureId).collect();
        }
        let ids = if self.headless {
            items.iter().map(|_| self.next_texture_id()).collect()
        } else {
            let core = self.home();
            let ids = core.upload_textures(items);
            self.n_textures = core.texture_count();
            for id in &ids {
                self.hand(Kind::Texture, id.0);
            }
            ids
        };
        self.memo_put_ids(kind, memo, &ids);
        for (id, &(_, _, m)) in ids.iter().zip(items) {
            self.note_tex_bytes(id.0, level_bytes(m, None));
        }
        ids
    }

    /// ISS36-VRAM-REUSE: [`Self::memo_put`] of a batch's textures, when a memo is open (`memo` is the batch's hash).
    fn memo_put_ids(&mut self, kind: MemoKind, memo: Option<u128>, ids: &[TextureId]) {
        if let Some(k) = memo {
            let ids: Vec<u32> = ids.iter().map(|t| t.0).collect();
            self.memo_put(kind, k, &ids);
        }
    }

    /// [`Self::upload_textures`] where an item may carry a `MipAlpha`: a single-level texture then
    /// gets a generated chain (ENHANCEMENT E2, the track's single-level textures).
    pub fn upload_textures_gen(&mut self, items: &[(u32, u32, &[Vec<u8>], Option<MipAlpha>)]) -> Vec<TextureId> {
        let kind = MemoKind::Texture(TEX_BATCH_GEN);
        let memo = self.memo_hash(kind, |h| items.iter().for_each(|&(w, ht, m, a)| hash_levels(h, w, ht, m, a)));
        if let Some(ids) = memo.and_then(|k| self.memo_take(kind, k)) {
            return ids.into_iter().map(TextureId).collect();
        }
        let ids = if self.headless {
            items.iter().map(|_| self.next_texture_id()).collect()
        } else {
            let core = self.home();
            let ids = core.upload_textures_gen(items);
            self.n_textures = core.texture_count();
            for id in &ids {
                self.hand(Kind::Texture, id.0);
            }
            ids
        };
        self.memo_put_ids(kind, memo, &ids);
        for (id, &(_, _, m, a)) in ids.iter().zip(items) {
            self.note_tex_bytes(id.0, level_bytes(m, a));
        }
        ids
    }

    /// ENHANCEMENT E41: whether the device takes BC7 textures ([`Self::upload_textures_bc7`]).
    pub fn supports_bc7(&mut self) -> bool {
        // (a headless renderer has no device: no BC7)
        !self.headless && self.home().supports_bc7()
    }

    /// ENHANCEMENT E41: BC7 textures of the HD pack, uploaded as they are (`(width, height, levels)`, the base level a multiple of 4
    /// each, `levels[0]` first, 16 bytes per 4x4 block); the ids in the order given. Only when [`Self::supports_bc7`].
    pub fn upload_textures_bc7(&mut self, items: &[(u32, u32, &[Vec<u8>])]) -> Vec<TextureId> {
        let kind = MemoKind::Texture(TEX_BC7);
        let memo = self.memo_hash(kind, |h| items.iter().for_each(|&(w, ht, m)| hash_levels(h, w, ht, m, None)));
        if let Some(ids) = memo.and_then(|k| self.memo_take(kind, k)) {
            return ids.into_iter().map(TextureId).collect();
        }
        let ids = if self.headless {
            items.iter().map(|_| self.next_texture_id()).collect()
        } else {
            let core = self.home();
            let ids = core.upload_textures_bc7(items);
            self.n_textures = core.texture_count();
            for id in &ids {
                self.hand(Kind::Texture, id.0);
            }
            ids
        };
        self.memo_put_ids(kind, memo, &ids);
        for (id, &(_, _, m)) in ids.iter().zip(items) {
            self.note_tex_bytes(id.0, level_bytes(m, None));
        }
        ids
    }

    /// Overwrite an existing texture's pixels, keeping its id and every bind group that points at
    /// it. The new data must have the same dimensions and mip count as the original. Used for the
    /// car's texture pages, which are recomposed when the damage decals change
    /// (`RE/notes/car-model.md` §11).
    pub fn update_texture(&mut self, id: TextureId, tex: &TextureData) {
        if id.0 >= self.n_textures {
            return;
        }
        // ISS36-VRAM-REUSE: no longer what its upload made (an upload memo does not hand it out again; headless alike)
        self.owned.written_tex.insert(id.0);
        if self.headless {
            return;
        }
        let (mut w, mut h) = (tex.width, tex.height);
        for (level, data) in tex.mips.iter().enumerate() {
            let row = 4 * w as usize;
            let len = row * h as usize;
            if data.len() >= len {
                // a queued write of the same whole level is overwritten in place (the last wins, as the
                // later `write_texture` would), so frames that are not rendered do not pile writes up
                let barrier = self.list.barrier;
                let same = self.list.cmds[barrier..].iter().find_map(|c| match c {
                    Cmd::UpdateTextureLevel { texture, level: l, width, height, start, .. } if *texture == id.0 && *l == level as u32 && *width == w && *height == h => Some(*start),
                    _ => None,
                });
                match same {
                    Some(start) => self.list.bytes[start..start + len].copy_from_slice(&data[..len]),
                    None => {
                        let start = self.list.bytes.len();
                        self.list.bytes.extend_from_slice(&data[..len]);
                        self.list.cmds.push(Cmd::UpdateTextureLevel { texture: id.0, level: level as u32, width: w, height: h, start, len });
                    }
                }
            }
            w = (w / 2).max(1);
            h = (h / 2).max(1);
        }
    }

    pub fn create_material(&mut self, desc: MaterialDesc) -> MaterialId {
        // ISS36-VRAM-REUSE: the description's every field (its `Debug` form: the floats printed exactly)
        let memo = self.memo_hash(MemoKind::Material, |h| h.bytes(format!("{desc:?}").as_bytes()));
        if let Some(ids) = memo.and_then(|k| self.memo_take(MemoKind::Material, k)) {
            return MaterialId(ids[0]);
        }
        let id = self.alloc_material(desc.texture.unwrap_or(self.white), desc.reads_env());
        self.rec(Cmd::CreateMaterial(desc, id));
        if let Some(k) = memo {
            self.memo_put(MemoKind::Material, k, &[id.0]);
        }
        id
    }

    /// ISS36-VRAM-LEAK: a material slot - a released one's when one is free, else the next - with its mirror entries.
    fn alloc_material(&mut self, texture: TextureId, env: bool) -> MaterialId {
        let id = match self.owned.free_mat.pop() {
            Some(i) => {
                self.material_tex[i as usize] = texture;
                self.material_env[i as usize] = env;
                MaterialId(i)
            }
            None => {
                self.material_tex.push(texture);
                self.material_env.push(env);
                MaterialId(self.material_tex.len() as u32 - 1)
            }
        };
        self.hand(Kind::Material, id.0);
        id
    }

    /// The diffuse texture `id` samples, if it exists — used to find which materials of a shared
    /// model reference a damage-decal page when giving a traffic/cop car instance its own copy of
    /// it (`RE/notes/car-model.md` §13.1).
    pub fn material_texture(&self, id: MaterialId) -> Option<TextureId> {
        self.material_tex.get(id.0 as usize).copied()
    }

    /// ENHANCEMENT E8 / E49 (REFL-VIEW): a draw with material `id` reads the environment cube — a clear-coat class (paint, glass)
    /// or the sphere-map pass (on the player's car E49's overlay reads the cube there, `shader.wgsl` NEAR-REFL2)
    pub fn material_reads_env(&self, id: MaterialId) -> bool {
        self.material_env.get(id.0 as usize).copied().unwrap_or(false)
    }

    /// A new material identical to `id` but sampling `texture` in its place — same blend/cull/lod
    /// state and specular map, a fresh bind group. Used to give one traffic/cop car instance its
    /// own decal-page material when `nfs_game::world::CarModel::instantiate` clones the shared
    /// model's damage resources so two differently-damaged instances in one frame no longer alias
    /// (`RE/notes/car-model.md` §13.1).
    pub fn duplicate_material_texture(&mut self, id: MaterialId, texture: TextureId) -> MaterialId {
        if self.material_tex.get(id.0 as usize).is_none() {
            return id;
        }
        let memo = self.memo_hash(MemoKind::Material, |h| {
            h.u64(u64::MAX);
            h.u64(id.0 as u64);
            h.u64(texture.0 as u64);
        });
        if let Some(ids) = memo.and_then(|k| self.memo_take(MemoKind::Material, k)) {
            return MaterialId(ids[0]);
        }
        let at = self.alloc_material(texture, self.material_reads_env(id));
        self.rec(Cmd::DuplicateMaterial { id, texture, at });
        if let Some(k) = memo {
            self.memo_put(MemoKind::Material, k, &[at.0]);
        }
        at
    }

    /// `night.psh`'s `nght` bitmap, 128 × 128 bytes, for the headlight projector.
    pub fn set_headlight_map(&mut self, map: &[u8]) {
        if map.len() == 128 * 128 {
            self.rec(Cmd::HeadlightMap(map.to_vec()));
        }
    }

    /// The car shadow projector's texture, `[0x6115CC]+0x18C` (`RE/notes/crp-geometry.md` §8);
    /// `None` for none.
    pub fn set_projector_texture(&mut self, tex: Option<TextureId>) {
        self.rec(Cmd::Projector(tex));
    }

    /// `HEAD` of `Render/common.fsh`, what `Headlights::LayerUVLight` projects (0x452645 fetches it
    /// by that four-character code); `None` for none.
    pub fn set_headlight_texture(&mut self, tex: Option<TextureId>) {
        self.rec(Cmd::HeadlightTexture(tex));
    }

    /// The view about to be drawn is the rear-view mirror's: `[0x6115CC]+0x190` is set from the
    /// view's type (`[[0x628130]+0x10]+0x2C == 1`, 0x43AD39…0x43AD4E; 0x4691D0 makes the mirror's
    /// view with type 1), and the specular and sky-map layers then bind no texture and skip their
    /// passes (0x445578, 0x445B69).
    /// The same flag keeps out the draws only the main view makes (`DrawItem::main_view_only`).
    pub fn set_mirror_view(&mut self, on: bool) {
        self.rec(Cmd::MirrorView(on));
    }

    /// `[0x69DD1D]`, the mip filter's promotion (0x535B40 / 0x535A60, `RE/notes/thrash.md` §4):
    /// set, every texture with mips is sampled trilinear; clear, `POINT` between the levels.
    /// 0x44ED10 sets it only at `SPECIALFX` 3 on a card that took `setstate(0x0B, 3)`
    /// (`[0x6197A6]`, taken as accepted); the front end's 0x44F020 clears it.
    pub fn set_trilinear(&mut self, on: bool) {
        self.rec(Cmd::Trilinear(on));
    }

    /// Let the window surface be copied from, which the lens flare's frame read-back needs
    /// ([`crate::LensProbe`]); off, the surface is a render attachment alone.
    pub fn set_lens_probe(&mut self, on: bool) {
        self.rec(Cmd::LensProbe(on));
    }

    /// The lens-flare read-backs finished since the last call (a frame or two after the frame whose
    /// [`crate::Scene::lens_probe`] asked for them); never waits for the render thread.
    pub fn lens_results(&mut self) -> Vec<LensRead> {
        let mut out = std::mem::take(&mut self.lens_done);
        if let Some(core) = self.core.as_mut() {
            out.extend(core.take_lens());
        }
        out
    }

    /// `LayerFalseSort1`/`2`'s per-frame pick (`main.rs`'s `App::fakesort_mode`, [`FakeSortMode`]).
    pub fn set_fakesort_mode(&mut self, mode: FakeSortMode) {
        self.rec(Cmd::FakeSort(mode));
    }

    /// State 0x2E, the display gamma (`Core::set_gamma`); only a change is recorded.
    pub fn set_gamma(&mut self, g: f32) {
        if self.gamma != g {
            self.gamma = g;
            self.rec(Cmd::Gamma(g));
        }
    }

    /// ENHANCEMENT E37: the camera cut at the next frame - the app calls it for what the renderer cannot see in the camera's
    /// numbers: a view change (chase to bumper), photo mode in / out, a replay jump, a new race, a pause. Without a temporal
    /// upscaler on it does nothing.
    pub fn temporal_cut(&mut self) {
        self.rec(Cmd::TemporalCut);
    }

    /// ENHANCEMENT ENH-LIVETEX (E41): `twin` is `base`'s HD texture. Materials that sample `base` show the twin while E41 is above 0 and `base`
    /// itself otherwise, so the enhancement switch flips the textures without a reload. `None` clears it. Recorded in call order.
    pub fn set_texture_twin(&mut self, base: TextureId, twin: Option<TextureId>) {
        set_twin(&mut self.owned.tex_twin, &mut self.owned.tex_twin_of, base.0, twin.map(|t| t.0));
        self.rec(Cmd::TextureTwin(base, twin));
    }

    /// ENHANCEMENT ENH-LIVETEX (E42): `twin` is the refined copy of `base`'s mesh; a draw of `base` uses it while E42 is above 0.
    pub fn set_mesh_twin(&mut self, base: MeshId, twin: Option<MeshId>) {
        set_twin(&mut self.owned.mesh_twin, &mut self.owned.mesh_twin_of, base.0, twin.map(|t| t.0));
        self.rec(Cmd::MeshTwin(base, twin));
    }

    /// ENHANCEMENT ENH-LIVETEX: give back the video memory of a texture nothing shows any more (a replaced HD twin); the id stays valid
    /// (a 1 x 1 image). Never for a texture a material still samples as its own.
    pub fn release_texture(&mut self, id: TextureId) {
        // ISS36-VRAM-LEAK: the slot's generation moves on, so an owner's set made before does not release it again
        self.owned.tex.release(id.0);
        self.release_texture_twin(id.0);
        self.unlink_texture_twin(id.0);
        self.rec(Cmd::ReleaseTexture(id));
    }

    /// Texture `i` is released while it is still a base's HD twin (made for another owner than its base: a track's twins built
    /// during a race, the base kept in the track's upload memo): the base lets go of it on both sides, so neither shows a released
    /// slot nor, once the slot is handed out again, takes the new owner's texture for its twin or releases it with itself.
    fn unlink_texture_twin(&mut self, i: u32) {
        let o = &mut self.owned;
        let Some(b) = o.tex_twin_of.remove(&i) else { return };
        if o.tex_twin.get(&b) == Some(&i) {
            o.tex_twin.remove(&b);
            self.rec(Cmd::TextureTwin(TextureId(b), None));
        }
    }

    /// ISS36-VRAM-REUSE: texture `i` is being released: its HD twin goes with it in the core (`Core::release_texture`), so here too -
    /// unless another base has taken the twin over since, whose twin the core must keep: `i`'s entry is cleared there first.
    fn release_texture_twin(&mut self, i: u32) {
        let o = &mut self.owned;
        let Some(t) = o.tex_twin.remove(&i) else { return };
        if o.tex_twin_of.get(&t) == Some(&i) {
            o.tex_twin_of.remove(&t);
            o.tex.release(t);
            self.release_texture_twin(t);
        } else {
            self.rec(Cmd::TextureTwin(TextureId(i), None));
        }
    }

    /// ISS36-VRAM-REUSE: mesh `i` is being released: its slot waits for the next recycle, and its refined twin goes with it as in the
    /// core (`Core::release_mesh`) - unless another base has taken the twin over since.
    fn release_mesh_slot(&mut self, i: u32) {
        let o = &mut self.owned;
        if !o.mesh.release(i) {
            return;
        }
        o.pending_mesh.push(i);
        // a mesh released while it is still a base's refined twin: the base lets go of it (as `unlink_texture_twin`)
        if let Some(b) = o.mesh_twin_of.remove(&i)
            && o.mesh_twin.get(&b) == Some(&i)
        {
            o.mesh_twin.remove(&b);
            self.rec(Cmd::MeshTwin(MeshId(b), None));
        }
        let o = &mut self.owned;
        let Some(t) = o.mesh_twin.remove(&i) else { return };
        if o.mesh_twin_of.get(&t) == Some(&i) {
            o.mesh_twin_of.remove(&t);
            self.release_mesh_slot(t);
        } else {
            self.rec(Cmd::MeshTwin(MeshId(i), None));
        }
    }

    /// ENHANCEMENT ENH-LIVELEAK: give back the memory of a mesh nothing draws any more (a replaced refined twin; the caller clears its
    /// twin entry first): a static mesh's arena ranges are used again by a later upload that fits; the id stays valid (an empty mesh).
    pub fn release_mesh(&mut self, id: MeshId) {
        self.release_mesh_slot(id.0);
        self.rec(Cmd::ReleaseMesh(id));
    }

    /// ENHANCEMENT ENH-LIVELEAK: the texture / mesh slots released so far may be taken by later uploads (the end of a live pass, when no
    /// model holds a released id any more).
    pub fn recycle_released(&mut self) {
        // TEST GLUE (`NFS_RES_CHECK`): nothing is handed out again, so a stale id draws a released stub and is reported
        if crate::owned::check_mode() {
            return;
        }
        let o = &mut self.owned;
        o.free_mat.append(&mut o.pending_mat);
        o.free_mesh.append(&mut o.pending_mesh);
        self.rec(Cmd::RecycleReleased);
    }

    /// ISS36-VRAM-LEAK: open a capture: every texture, mesh and material handed out from here until [`Self::capture_end`] is
    /// written down in its [`GpuSet`] (and in the captures beneath it, down to the nearest [`Self::capture_barrier`]).
    pub fn capture_begin(&mut self) {
        self.owned.captures.push(Capture::Set(GpuSet::default()));
    }

    /// ISS36-VRAM-LEAK: open a barrier: what is handed out until its [`Self::capture_end`] belongs to no capture opened before it (a
    /// resource of a longer-lived owner made while a race's capture is open).
    pub fn capture_barrier(&mut self) {
        self.owned.captures.push(Capture::Barrier);
    }

    /// ISS36-VRAM-LEAK: close the innermost capture (or barrier) and hand its set over (empty for a barrier).
    pub fn capture_end(&mut self) -> GpuSet {
        match self.owned.captures.pop() {
            Some(Capture::Set(s)) => s,
            Some(Capture::Barrier) => GpuSet::default(),
            Some(Capture::Memo(m)) => {
                tracing::warn!("capture_end on an upload memo: the memo's resources are handed over as a set");
                let (memo, left) = m.finish();
                self.release_set(left);
                memo.into_set()
            }
            None => {
                tracing::warn!("capture_end without an open capture");
                GpuSet::default()
            }
        }
    }

    /// ISS36-VRAM-LEAK: the open captures and barriers (the probe's log).
    pub fn capture_depth(&self) -> usize {
        self.owned.captures.len()
    }

    /// ISS36-VRAM-LEAK: give back every resource of `set` that is still the one it was made for (an entry whose slot was released
    /// since by another path is skipped). The ids stay valid as stubs (a 1 x 1 white image, an empty mesh, a white material) until
    /// [`Self::recycle_released`] lets later uploads take the slots: the caller drops every id of the set first.
    pub fn release_set(&mut self, set: GpuSet) {
        let GpuSet { textures, meshes, materials } = set;
        // the materials first: their bind groups hold the textures' images
        for (i, g) in materials {
            if self.owned.mat.current(i, g) {
                self.owned.mat.release(i);
                self.owned.pending_mat.push(i);
                self.material_tex[i as usize] = self.white;
                self.material_env[i as usize] = false;
                self.rec(Cmd::ReleaseMaterial(MaterialId(i)));
            }
        }
        for (i, g) in textures {
            if self.owned.tex.current(i, g) {
                self.owned.tex.release(i);
                self.release_texture_twin(i);
                self.unlink_texture_twin(i);
                self.rec(Cmd::ReleaseTexture(TextureId(i)));
            }
        }
        for (i, g) in meshes {
            if self.owned.mesh.current(i, g) {
                self.release_mesh_slot(i);
                self.rec(Cmd::ReleaseMesh(MeshId(i)));
            }
        }
    }

    /// TEST GLUE (`NFS_RES_CHECK`): warn (once per slot) about a draw of a released mesh, material or texture in `scene`.
    fn check_scene(&mut self, scene: &Scene, what: &str) {
        if !crate::owned::check_mode() {
            return;
        }
        let o = &mut self.owned;
        for it in &scene.items {
            if o.mesh.is_released(it.mesh.0) && o.warned.insert((0, it.mesh.0)) {
                tracing::warn!(target: "res_check", mesh = it.mesh.0, what, "a released mesh is drawn");
            }
            if o.mat.is_released(it.material.0) && o.warned.insert((1, it.material.0)) {
                tracing::warn!(target: "res_check", material = it.material.0, what, "a released material is drawn");
            }
            if let Some(t) = self.material_tex.get(it.material.0 as usize)
                && o.tex.is_released(t.0)
                && o.warned.insert((2, t.0))
            {
                tracing::warn!(target: "res_check", texture = t.0, material = it.material.0, what, "a material samples a released texture");
            }
        }
        for s in &scene.sprites {
            if o.tex.is_released(s.texture.0) && o.warned.insert((2, s.texture.0)) {
                tracing::warn!(target: "res_check", texture = s.texture.0, what, "a released texture is drawn (sprite)");
            }
        }
    }

    /// PORT-DEVIATION D73 (ISS36-ARENA-OOM): how many mesh uploads since the last call got no buffers (the device out of video
    /// memory, or lost) and are not drawn; the count starts again at 0. A dynamic mesh's upload is counted when the frame that
    /// carries it is encoded; a static mesh's at once, so a caller can ask right after a model's upload.
    pub fn take_upload_failures(&mut self) -> u32 {
        crate::gpu::UPLOAD_FAILURES.swap(0, std::sync::atomic::Ordering::Relaxed)
    }

    /// ENHANCEMENT ENH-LIVELEAK: the GPU side's resident resources, with everything recorded so far executed (the live-build log, the
    /// leak checks).
    pub fn resource_stats(&mut self) -> crate::gpu::ResourceStats {
        if self.headless {
            return Default::default();
        }
        self.home().resource_stats()
    }

    /// The enhanced game's switches ([`crate::Enhancements`]), carried to the GPU side through the
    /// command list — so with the render thread (D5) they take effect in call order, at the start
    /// of the next frame handed over; only a change is recorded. The core starts with
    /// [`crate::Enhancements::ORIGINAL`].
    /// PERF (PERF-D): a race is loading: the mesh pipeline sets its views will draw with (the main view, the rear-view mirror,
    /// the environment faces, for the switches set now and the light states a race meets) are built on a thread of their own
    /// meanwhile, so the race does not stop to build one. Nothing drawn changes.
    pub fn prewarm_pipelines(&mut self) {
        self.rec(Cmd::PrewarmPipelines);
    }

    /// PERF (FE-PREWARM): the start-up movies begin: the whole mesh pipeline sets the front end's first 3-D frame waits for (its
    /// main view and, with E8, the environment faces, for the switches set now) are built on the builder thread meanwhile, so
    /// that frame takes them instead of compiling them itself. Nothing drawn changes.
    pub fn prewarm_front_end(&mut self) {
        self.rec(Cmd::PrewarmFrontEnd);
    }

    /// PERF (PERF-D): with `on`, a frame whose pipeline set is not built yet waits for it instead of drawing with a stand-in
    /// (a still, which is one frame: its pixels are then those of the set its lights want, as a live frame's are from the
    /// next frame on).
    pub fn set_exact_pipelines(&mut self, on: bool) {
        self.exact_pipelines = on;
        self.rec(Cmd::ExactPipelines(on));
    }

    /// **PORT-DEVIATION D11** (`Graphics.Resolutions`, in a window and in full screen alike): the race's 3D image is drawn at
    /// the picked mode's height (`size.1`; the width follows the window's shape) and scaled to the window, the HUD and the
    /// front end at the window's own pixels. The original switched the display to the mode (`SetMode` 0x467FC0 at 0x41562E);
    /// the port never switches the display's mode nor resizes the window. `None`, or a mode as tall as the window or taller:
    /// the 3D image at the window's size (the original path). The scaling is the one ENHANCEMENT E3's render scale uses (bilinear).
    pub fn set_mode_frame(&mut self, size: Option<(u32, u32)>) {
        self.rec(Cmd::ModeFrame(size));
    }

    pub fn set_enhancements(&mut self, e: crate::Enhancements) {
        if self.enhancements != e {
            self.enhancements = e;
            self.rec(Cmd::Enhancements(e));
        }
    }

    /// ENH-LITE: how strong the GPU is (integrated / software = weak).
    pub fn gpu_class(&self) -> crate::GpuClass {
        self.gpu_class
    }

    /// The switches last set.
    pub fn enhancements(&self) -> crate::Enhancements {
        self.enhancements
    }

    /// Render a scene's meshes into an offscreen texture that the sprite pass can then draw, so a
    /// 3D view can sit **inside** the 2D screen in the right drawing order — what the front end's
    /// `NFS5.3DCAR` widgets need (`RE/notes/frontend-3d.md` §4). The clear is transparent, so only
    /// the geometry shows, unless `clear` gives an opaque colour (the in-race rear-view mirror).
    /// Passing the id of a texture this returned earlier reuses it.
    /// `depth_far` is the far plane of the pass's own screen z — the scale of the state 0x18 depth
    /// bias: `None` for the main view's 700, the rear view's 65000 (0x4691D0). The pass is recorded
    /// in the command list and runs, in its place in the order, when the frame is encoded.
    pub fn render_offscreen(&mut self, scene: &Scene, camera: &Camera, spec: OffscreenSpec) -> TextureId {
        self.check_scene(scene, "offscreen");
        let OffscreenSpec { width, height, reuse, clear_colour, depth_far } = spec;
        let (width, height) = (width.max(1), height.max(1));
        let id = match reuse.filter(|t| self.offscreen.get(&t.0).is_some_and(|(w, h)| *w == width && *h == height)) {
            Some(t) => t,
            None => {
                let id = TextureId(self.n_textures);
                self.n_textures += 1;
                self.offscreen.insert(id.0, (width, height));
                // ISS36-VRAM-LEAK: the old target of another size goes (`Core::render_offscreen` retires it in the same place)
                if let Some(old) = reuse {
                    self.offscreen.remove(&old.0);
                }
                id
            }
        };
        self.rec(Cmd::Offscreen(Box::new(OffscreenJob { scene: scene.clone_without_sprites(), camera: *camera, width, height, reuse, clear: clear_colour, depth_far, id })));
        self.list.barrier = self.list.cmds.len();
        id
    }

    /// ENHANCEMENT E8: draw face `face` (0..6: +X, -X, +Z, -Z, +Y, -Y, `gpu::REFL_FACES`) of the
    /// player's car's environment map from `camera` into a `size`² image and put it in the map. Recorded
    /// like an offscreen pass; the main view uses the map once all six faces have been drawn and
    /// `Scene::refl` is set.
    pub fn render_refl_face(&mut self, scene: &Scene, camera: &Camera, f: EnvFace) {
        let EnvFace { face, size, clear, depth_far } = f;
        self.rec(Cmd::ReflFace(Box::new(ReflFaceJob { scene: scene.clone_without_sprites(), camera: *camera, face, size, clear, depth_far, near: None, own: false })));
        self.list.barrier = self.list.cmds.len();
    }

    /// ENHANCEMENT E8 (REFL-SLOWCUBE): [`Self::render_refl_face`] of a race with E49 off: the face's distances and eye are kept as
    /// well, so the player's coat reads the faces toward the reflected point (REFL-DEPTH) and the one face a frame does not step.
    pub fn render_refl_face_depth(&mut self, scene: &Scene, camera: &Camera, f: EnvFace) {
        let EnvFace { face, size, clear, depth_far } = f;
        self.rec(Cmd::ReflFace(Box::new(ReflFaceJob { scene: scene.clone_without_sprites(), camera: *camera, face, size, clear, depth_far, near: None, own: true })));
        self.list.barrier = self.list.cmds.len();
    }

    /// ENHANCEMENT E49: [`Self::render_refl_face`] into the twelve-layer cube: `scene` (the surroundings) into layer `face` (every
    /// car's coat), then `cars` (the near cars) drawn over the same colour and depth into layer `6 + face` (the player's own coat).
    /// The face's eye is kept for the parallax-corrected lookup.
    pub fn render_refl_face_near(&mut self, scene: &Scene, cars: &Scene, camera: &Camera, f: EnvFace) {
        let EnvFace { face, size, clear, depth_far } = f;
        self.rec(Cmd::ReflFace(Box::new(ReflFaceJob { scene: scene.clone_without_sprites(), camera: *camera, face, size, clear, depth_far, near: Some(cars.clone_without_sprites()), own: true })));
        self.list.barrier = self.list.cmds.len();
    }

    /// ENHANCEMENT E49 (REFL-VIEW): [`Self::render_refl_face_near`] without the player's layers: `scene` into layer `face` (every
    /// car's coat, E16's probe) and its eye kept; the near cars, the face's distances and layer `6 + face` are not drawn (a frame in
    /// which the player's own coat is not on screen). The player's layers keep what they held.
    pub fn render_refl_face_base(&mut self, scene: &Scene, camera: &Camera, f: EnvFace) {
        let EnvFace { face, size, clear, depth_far } = f;
        self.rec(Cmd::ReflFace(Box::new(ReflFaceJob { scene: scene.clone_without_sprites(), camera: *camera, face, size, clear, depth_far, near: Some(Scene::default()), own: false })));
        self.list.barrier = self.list.cmds.len();
    }

    /// ENHANCEMENT ENH-FE3D: set the environment map from six CPU-made `size x size` RGBA f32 faces (display values, may exceed 1) (`REFL_FACES` order).
    pub fn upload_refl_faces(&mut self, size: u32, faces: Vec<Vec<f32>>) {
        self.rec(Cmd::ReflUpload(size, faces));
        self.list.barrier = self.list.cmds.len();
    }

    pub fn render_to_image(&mut self, scene: &Scene, camera: &Camera, width: u32, height: u32) -> Result<Vec<u8>> {
        if self.headless {
            anyhow::bail!("a headless renderer draws nothing");
        }
        self.home().render_to_image(scene, camera, width, height)
    }

    /// PORT-DEVIATION D46 (photo mode): a still of the scene (`Core::render_still`) at about `width x height`, the
    /// size it really got and RGBA8 rows.
    pub fn render_still(&mut self, scene: &Scene, camera: &Camera, width: u32, height: u32) -> Result<(u32, u32, Vec<u8>)> {
        if self.headless {
            anyhow::bail!("a headless renderer draws nothing");
        }
        self.check_scene(scene, "still");
        let res = self.home().render_still(scene, camera, width, height);
        self.release_dropped();
        res
    }

    /// TEST GLUE (`--perf-bench`): see `Core::bench_begin` (`false` on a headless renderer).
    pub fn bench_begin(&mut self) -> bool {
        !self.headless && self.home().bench_begin()
    }

    /// ENHANCEMENT ENH-AUTO: see `Core::auto_marks` (`false` on a headless renderer).
    pub fn auto_marks(&mut self, on: bool) -> bool {
        !self.headless && self.home().auto_marks(on)
    }

    /// PERF (PERF-D): whether frames wait for their exact pipeline set ([`Self::set_exact_pipelines`]).
    pub fn exact_pipelines(&self) -> bool {
        self.exact_pipelines
    }

    /// TEST GLUE (`--perf-bench`): see `Core::bench_end`.
    pub fn bench_end(&mut self) {
        self.home().bench_end();
    }

    /// TEST GLUE (`--perf-bench`): see `Core::bench_frame_start`.
    pub fn bench_frame_start(&mut self) -> std::time::Instant {
        self.home().bench_frame_start()
    }

    /// TEST GLUE (`--perf-bench`): see `Core::bench_frame`.
    pub fn bench_frame(&mut self, scene: &Scene, camera: &Camera, width: u32, height: u32) {
        if !self.headless {
            self.home().bench_frame(scene, camera, width, height);
        }
    }

    /// TEST GLUE (`--perf-bench`): see `Core::bench_frame_pipelined`.
    pub fn bench_frame_pipelined(&mut self, inflight: &mut std::collections::VecDeque<wgpu::SubmissionIndex>, depth: usize) {
        self.home().bench_frame_pipelined(inflight, depth);
    }

    /// ENHANCEMENT ENH-AUTO: with `on`, the first run's measurement runs: a candidate's frames queue only their own pipeline
    /// sets, not those of the light states one light away (`prewarm_family`: built for a race that will not run with them).
    pub fn set_auto_probe(&mut self, on: bool) {
        self.rec(Cmd::AutoProbe(on));
    }

    /// ENHANCEMENT ENH-AUTO: see `Core::auto_pipe_stats` (the default headless).
    pub fn auto_pipe_stats(&mut self) -> crate::AutoPipeStats {
        if self.headless {
            return Default::default();
        }
        self.home().auto_pipe_stats()
    }

    /// TEST GLUE (`--perf-bench`): see `Core::bench_pipelines_pending` (0 headless).
    pub fn bench_pipelines_pending(&mut self) -> usize {
        if self.headless {
            return 0;
        }
        self.home().bench_pipelines_pending()
    }

    /// TEST GLUE (`--perf-bench`): see `Core::bench_wait_idle`.
    pub fn bench_wait_idle(&mut self) {
        self.home().bench_wait_idle();
    }

    /// TEST GLUE (`--perf-bench`): see `Core::bench_frame_finish`.
    pub fn bench_frame_finish(&mut self, t0: std::time::Instant) -> crate::BenchSample {
        self.home().bench_frame_finish(t0)
    }
}

impl Drop for Renderer {
    fn drop(&mut self) {
        self.wait_home();
        if let Some(mut w) = self.worker.take() {
            drop(w.tx.take());
            if let Some(h) = w.handle.take() {
                let _ = h.join();
            }
        }
        // PLATFORM GLUE (shader cache): the pipeline cache's last write
        crate::shader_cache::close();
    }
}

/// ISS36-VRAM-REUSE: the texture uploads an upload memo tells apart (`MemoKind::Texture`).
const TEX_LEVELS: u8 = 0;
const TEX_GLYPHS: u8 = 1;
const TEX_GENERATED: u8 = 2;
const TEX_BATCH: u8 = 3;
const TEX_BATCH_GEN: u8 = 4;
const TEX_BC7: u8 = 5;

/// ISS36-VRAM-REUSE: a texture's inputs into an upload's hash: the size, the levels' bytes, the generated chain's alpha rule.
fn hash_levels<L: AsRef<[u8]>>(h: &mut InputHash, width: u32, height: u32, levels: &[L], alpha: Option<MipAlpha>) {
    h.u64(((width as u64) << 32) | height as u64);
    h.u64(match alpha {
        None => 0,
        Some(MipAlpha::Blend) => 1,
        Some(MipAlpha::Test(r)) => 2 + r as u64,
    });
    h.u64(levels.len() as u64);
    for l in levels {
        h.bytes(l.as_ref());
    }
}

/// ISS36-VRAM-REUSE: a mesh's inputs into an upload's hash: its vertex and index bytes.
fn hash_mesh(h: &mut InputHash, mesh: &MeshData) {
    h.bytes(bytemuck::cast_slice(&mesh.vertices));
    h.bytes(bytemuck::cast_slice(&mesh.indices));
}

/// ISS36-VRAM-REUSE: `base`'s twin set (or cleared) in a twin mirror and its reverse.
fn set_twin(fwd: &mut HashMap<u32, u32>, rev: &mut HashMap<u32, u32>, base: u32, twin: Option<u32>) {
    if let Some(old) = fwd.remove(&base)
        && rev.get(&old) == Some(&base)
    {
        rev.remove(&old);
    }
    if let Some(t) = twin {
        fwd.insert(base, t);
        rev.insert(t, base);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::TextureData;

    fn tri(z: f32) -> MeshData {
        let v = Vertex { position: [0.0, 0.0, z], ..bytemuck::Zeroable::zeroed() };
        MeshData { vertices: vec![v; 3], indices: vec![0, 1, 2] }
    }

    #[test]
    fn dynamic_meshes_take_released_slots_and_the_table_stays_flat() {
        let mut r = Renderer::headless((64, 64));
        let mut sizes = Vec::new();
        for pass in 0..6 {
            r.capture_begin();
            let pool: Vec<MeshId> = (0..20).map(|_| r.upload_dynamic_mesh(&tri(pass as f32))).collect();
            let solid = r.upload_mesh(&tri(1.0));
            assert!(!pool.contains(&solid));
            let set = r.capture_end();
            assert_eq!(set.counts(), (0, 21, 0));
            r.release_set(set);
            r.recycle_released();
            sizes.push(r.meshes.len());
        }
        assert!(sizes.iter().all(|&n| n == 21), "the mesh table grew: {sizes:?}");
    }

    #[test]
    fn a_released_mesh_slot_waits_for_the_recycle() {
        let mut r = Renderer::headless((64, 64));
        r.capture_begin();
        let a = r.upload_dynamic_mesh(&tri(0.0));
        let set = r.capture_end();
        r.release_set(set);
        let b = r.upload_dynamic_mesh(&tri(0.0));
        assert_ne!(a, b, "not before the recycle");
        r.recycle_released();
        let c = r.upload_mesh(&tri(0.0));
        assert_eq!(a, c, "a static mesh takes the dynamic mesh's slot after it");
    }

    #[test]
    fn a_refined_twin_goes_with_its_base_and_its_slot_is_recycled() {
        let mut r = Renderer::headless((64, 64));
        r.capture_begin();
        let base = r.upload_mesh(&tri(0.0));
        let set = r.capture_end();
        r.capture_barrier();
        let twin = r.upload_mesh(&tri(1.0));
        r.capture_end();
        r.set_mesh_twin(base, Some(twin));
        r.release_set(set);
        r.recycle_released();
        let mut got = vec![r.upload_mesh(&tri(2.0)), r.upload_mesh(&tri(3.0))];
        got.sort_by_key(|m| m.0);
        assert_eq!(got, vec![base, twin]);
    }

    /// A twin released by its own owner while its base lives on (a track's twins built in a race, the base kept in the track's memo):
    /// the base lets go of it, so the base's later release does not take the slot's next owner with it.
    #[test]
    fn a_twin_released_before_its_base_is_unlinked() {
        let mut r = Renderer::headless((64, 64));
        r.capture_begin();
        let base = r.upload_mesh(&tri(0.0));
        let base_set = r.capture_end();
        r.capture_begin();
        let twin = r.upload_mesh(&tri(1.0));
        let twin_set = r.capture_end();
        r.set_mesh_twin(base, Some(twin));
        r.release_set(twin_set);
        r.recycle_released();
        r.capture_begin();
        let next = r.upload_mesh(&tri(2.0));
        r.capture_end();
        assert_eq!(next, twin, "the twin's slot is handed out again");
        r.release_set(base_set);
        assert!(r.owned.mesh.is_released(base.0));
        assert!(!r.owned.mesh.is_released(next.0), "the slot's new owner keeps its mesh");
    }

    #[test]
    fn a_memo_answers_the_same_load_and_not_a_written_or_other_upload() {
        let mut r = Renderer::headless((64, 64));
        let px = vec![vec![7u8; 16]];
        r.memo_begin(None);
        let t = r.upload_texture_mips(2, 2, &px);
        let u = r.upload_texture_mips(2, 2, &[vec![9u8; 16]]);
        let m = r.upload_mesh(&tri(0.0));
        let d = r.upload_dynamic_mesh(&tri(0.0));
        let memo = r.memo_end();
        assert_eq!(memo.reuse_counts(), (0, 4));
        // the race: `u` rewritten, `d`'s vertices written
        r.update_texture(u, &TextureData::single(2, 2, vec![1u8; 16]));
        r.write_mesh_vertices(d, &tri(5.0).vertices);
        r.memo_begin(Some(memo));
        assert_eq!(r.upload_texture_mips(2, 2, &px), t);
        let u2 = r.upload_texture_mips(2, 2, &[vec![9u8; 16]]);
        assert_ne!(u2, u, "a texture written since is not handed out again");
        assert_eq!(r.upload_mesh(&tri(0.0)), m);
        assert_ne!(r.upload_mesh(&tri(0.5)), m, "other inputs");
        assert_ne!(r.upload_dynamic_mesh(&tri(0.0)), d, "a mesh written since");
        let memo = r.memo_end();
        assert_eq!(memo.reuse_counts(), (2, 3));
        assert!(r.owned.tex.is_released(u.0), "what nothing took is given back");
        assert!(r.owned.mesh.is_released(d.0));
        assert!(!r.owned.tex.is_released(t.0));
        let set = memo.into_set();
        assert_eq!(set.counts(), (2, 3, 0));
        r.release_set(set);
        assert!(r.owned.tex.is_released(t.0) && r.owned.mesh.is_released(m.0));
    }

    #[test]
    fn a_memo_keeps_its_uploads_out_of_the_captures_beneath() {
        let mut r = Renderer::headless((64, 64));
        r.capture_begin();
        r.memo_begin(None);
        r.upload_mesh(&tri(0.0));
        let memo = r.memo_end();
        r.upload_mesh(&tri(1.0));
        let set = r.capture_end();
        assert_eq!(set.counts(), (0, 1, 0));
        assert_eq!(memo.into_set().counts(), (0, 1, 0));
    }
}

/// ISS36-VRAM-REUSE: about how many bytes a texture of `levels` takes on the GPU: the levels given, and a third more for a chain
/// generated beneath a single level (ENHANCEMENT E2).
fn level_bytes<L: AsRef<[u8]>>(levels: &[L], alpha: Option<MipAlpha>) -> u64 {
    let b: u64 = levels.iter().map(|l| l.as_ref().len() as u64).sum();
    if alpha.is_some() && levels.len() == 1 { b + b / 3 } else { b }
}
