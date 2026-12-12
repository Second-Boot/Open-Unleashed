//! ENHANCEMENTS E27 motion blur, E28 lens dirt, E29 camera shake — the camera effects of the
//! enhanced game (`RE/notes/ENHANCEMENTS.md`). **None of them is in the original**
//! and all three are render-only: they read the finished image (and, for the blur, the depth the
//! frame drew) and write another image; nothing reaches the simulation, the camera the game uses,
//! the network or a replay.
//!
//! * **E27** — a camera-motion blur on the float scene (E7), before the bloom: every pixel is
//!   reprojected with the previous frame's view-projection (`prev VP * inverse(VP)`, built in f64 on
//!   the CPU, applied to the pixel's depth) gives the camera's motion of the pixel. E27's styles (its levels, in the order of
//!   their frame cost) differ in how the player's car, which moves with the camera, stays sharp ([`motion`]): «per-pixel
//!   motion» adds each moving object's own motion (drawn after the main passes) and blurs every pixel by its own streak with a
//!   reconstruction filter (McGuire et al. 2012: tile maximum, neighbour maximum, a depth-aware gather), so the car's pixels
//!   have no motion at all; «by mask» averages the image along the camera's motion and leaves out the player's car by an exact
//!   mask drawn the same way (a pixel on it is not blurred, a tap on it is not taken); «radial» is a screen-space smear by the
//!   camera's speed ([`ZoomBlur`]). Everything nearer than 1.5-3.5 m fades out (the cockpit, the hood). The streak is capped
//!   (a fraction of the screen height, one strength for both streak styles) and a tap nearer than the pixel does not bleed over
//!   it.
//! * **E28** — a procedural dirt texture ([`generate_dirt`], made at first use, no asset) that
//!   multiplies the bloom's last add (`bloom.rs`): where nothing is bright the bloom is black, so the
//!   dirt shows only around a bright light.
//! * **E29** — a real camera shake: the app moves the RENDER camera (a small position offset and
//!   rotation of the view) and the renderer simply draws from it; there is no renderer code for it.
//!   (Until ENH-SHAKE2 it was an image-space offset / roll / zoom in the tone-map pass.)

use crate::Camera;
use crate::gfx::{self, DepthBinding, DepthSrc, Fullscreen, PostCtx, UniformBuf, Variants};
use crate::wgsl;
use crate::gpu::HDR_FORMAT;

/// ENHANCEMENT E27: what the blur needs of the previous frame, set by the app for the race's main view.
#[derive(Clone, Copy, Debug)]
pub struct MotionPrev {
    /// the main view's camera of the previous frame (the renderer builds the same projection from it)
    pub camera: Camera,
    /// the fraction of a frame's screen motion the streak covers (the exposure over the frame time, 0..1)
    pub shutter: f32,
    /// the render camera's world velocity (m/s) over the last frame span: the radial style's speed and direction
    pub vel: glam::Vec3,
    /// ENHANCEMENT E27 (per-pixel motion): the sim clock (s) of this frame and of the previous camera's frame: the moving objects' own
    /// motion is taken over the same span as the camera's ([`motion::ObjMotion`])
    pub time: f64,
    pub prev_time: f64,
}

/// The streak styles' longest streak as a fraction of the screen height: one strength for «by mask» and «per-pixel motion»
/// (E27-KEEP 2026-12-12: the former «medium»; the former «light» was 0.015). The radial style has none ([`zoom_params`]).
pub(crate) const BLUR_MAX_LEN: f32 = 0.03;

/// How strongly the dirt lights where the bloom is: `bloom * (1 + DIRT_GAIN * dirt)`.
pub(crate) const DIRT_GAIN: f32 = 70.0;

mod dirt;
pub(crate) mod motion;
mod zoom;
pub(crate) use zoom::{ZoomBlur, zoom_params};
pub(crate) use dirt::{DIRT_SIZE, generate_dirt};

/// The dirt texture on the GPU, which the bloom's last add (in the tone map, ENHANCEMENT E10's `bloom::TONE_WGSL`) samples.
pub(crate) struct Dirt {
    /// (the view keeps the texture alive)
    pub view: wgpu::TextureView,
}

impl Dirt {
    /// PERF: the mask's generation (tens of ms of CPU) on a thread of its own, started before the dirt is first needed;
    /// [`Self::new`] takes its result.
    pub fn generate() -> std::thread::JoinHandle<Vec<f32>> {
        std::thread::spawn(|| generate_dirt(DIRT_SIZE.0, DIRT_SIZE.1))
    }

    /// The texture of `mask` ([`generate_dirt`]'s, `DIRT_SIZE`).
    pub fn new(device: &wgpu::Device, queue: &wgpu::Queue, mask: &[f32]) -> Self {
        let (w, h) = DIRT_SIZE;
        // ENH-SUNEDGE: half floats, not bytes. The bloom's last add multiplies the mask by DIRT_GAIN x INTENSITY
        // (17.5) x the wide glow, which round the HDR sun is several times white: one byte step (1/255) of a
        // smudge's or blob's soft tail was a visible hard contour there (on an EDR screen nothing clips it).
        // `R16Float` is filterable on every backend (core WebGPU).
        let texture = gfx::texture_2d(device, "lens dirt", w, h, wgpu::TextureFormat::R16Float, wgpu::TextureUsages::TEXTURE_BINDING | wgpu::TextureUsages::COPY_DST);
        queue.write_texture(
            wgpu::TexelCopyTextureInfo { texture: &texture, mip_level: 0, origin: wgpu::Origin3d::ZERO, aspect: wgpu::TextureAspect::All },
            &mask.iter().flat_map(|&v| crate::gpu::f32_to_f16(v).to_le_bytes()).collect::<Vec<u8>>(),
            wgpu::TexelCopyBufferLayout { offset: 0, bytes_per_row: Some(w * 2), rows_per_image: Some(h) },
            wgpu::Extent3d { width: w, height: h, depth_or_array_layers: 1 },
        );
        let view = texture.create_view(&Default::default());
        Self { view }
    }
}

// ---------------------------------------------------------------------------------------------
// E27: the motion blur pass

pub(crate) use crate::camera::reprojection;

#[repr(C)]
#[derive(Clone, Copy, bytemuck::Pod, bytemuck::Zeroable)]
struct BlurUniform {
    reproj: [[f32; 4]; 4],
    /// shutter, longest streak (screen heights), `far / (near - far)`, near
    p: [f32; 4],
    /// aspect, width, height, the velocity method's tile (pixels)
    q: [f32; 4],
}

/// ENHANCEMENT E27 «by mask» and «per-pixel motion»: what every pass of the two streak styles shares (their uniform [`BlurUniform`]).
const BLUR_COMMON: &str = r#"
struct U { reproj: mat4x4<f32>, p: vec4<f32>, q: vec4<f32> };
// (the blur's tuned values, ENHANCEMENT E27; not the original's)
// the cockpit / hood's depth ramp (m: nearer moves with the camera)
const COCKPIT_DEPTH: vec2<f32> = vec2<f32>(1.5, 3.5);
// the least clip w of a reprojected pixel, the least move (uv) worth a streak
const MIN_W: f32 = 0.0001;
const MIN_MOVE: f32 = 0.00001;
// «by mask»: the distance the key image holds on the player's car (`key.wgsl`)
const KEY_CAR: f32 = -1.0;
// the distance in front of the camera of a depth-buffer value (the projection's own inverse)
fn lin(z: f32) -> f32 {
    return proj_dist(z, u.p.z, u.p.w);
}
"#;
const BLUR_WGSL: &str = include_str!("blur.wgsl");
const KEY_WGSL: &str = include_str!("key.wgsl");
const VEL_WGSL: &str = include_str!("vel.wgsl");
const VEL_TILE_WGSL: &str = include_str!("vel_tile.wgsl");
const VEL_GATHER_WGSL: &str = include_str!("vel_gather.wgsl");
/// The velocity image's format: the streak (pixels) and the pixel's distance (m).
const VEL_FORMAT: wgpu::TextureFormat = wgpu::TextureFormat::Rgba16Float;
/// The tiles' format: the longest streak of the tile (pixels).
const TILE_FORMAT: wgpu::TextureFormat = wgpu::TextureFormat::Rg16Float;
/// «by mask»: the key image's format: the pixel's distance (m) in full float (the blur divides two of them, as from the depth itself).
const KEY_FORMAT: wgpu::TextureFormat = wgpu::TextureFormat::R32Float;

/// The streak styles' passes that read the frame's depth (plain or `multisampled`): the parts in front of `body`.
fn depth_source(multisampled: bool, body: &str) -> String {
    wgsl::compose(&[wgsl::FULLSCREEN_VS_UV, wgsl::dtex(multisampled), wgsl::DLOAD, wgsl::PROJ_DIST, wgsl::NDC_OF_UV, BLUR_COMMON, body])
}

/// The «by mask» style's shaders over a plain or a `multisampled` depth: the key pass's, the blur's.
pub(crate) fn key_source(multisampled: bool) -> String {
    depth_source(multisampled, KEY_WGSL)
}
pub(crate) fn blur_source(multisampled: bool) -> String {
    depth_source(multisampled, BLUR_WGSL)
}

/// ENHANCEMENT E27 «per-pixel motion»: the velocity pass's shader (over a plain or a `multisampled` depth), the tiles', the gather's.
pub(crate) fn vel_source(multisampled: bool) -> String {
    depth_source(multisampled, VEL_WGSL)
}
pub(crate) fn vel_tile_source() -> String {
    wgsl::compose(&[wgsl::FULLSCREEN_VS_UV, wgsl::PROJ_DIST, BLUR_COMMON, VEL_TILE_WGSL])
}
pub(crate) fn vel_gather_source() -> String {
    wgsl::compose(&[wgsl::FULLSCREEN_VS_UV, wgsl::PROJ_DIST, wgsl::IGN, BLUR_COMMON, VEL_GATHER_WGSL])
}


/// ENHANCEMENT E27 «per-pixel motion»: the tile of the reconstruction filter (pixels): the longest streak's radius at this chain height (half
/// the streak, which is centred on its pixel), so the 3 x 3 neighbour tiles hold every streak that reaches a pixel.
pub(crate) fn vel_tile(height: u32) -> u32 {
    ((BLUR_MAX_LEN * height as f32 * 0.5).ceil() as u32).max(1)
}


/// ENHANCEMENT E27 «per-pixel motion»: the images of one chain size and the bind groups that read them, made together when the size
/// changes (the velocity image, the rows' maxima, the tiles, the neighbour maxima).
struct VelImages {
    size: (u32, u32),
    /// (the bind groups keep the views, and the views their textures, alive)
    vel: wgpu::TextureView,
    mid: wgpu::TextureView,
    tiles: wgpu::TextureView,
    nbr: wgpu::TextureView,
    /// the tile passes' inputs: the velocity image (`fs_x`), the rows' maxima (`fs_y`), the tiles (`fs_n`)
    tile_bgs: [wgpu::BindGroup; 3],
    gather_bg: wgpu::BindGroup,
}

impl VelImages {
    fn new(device: &wgpu::Device, size: (u32, u32), u_buf: &wgpu::Buffer, tile_layout: &wgpu::BindGroupLayout, gather_layout: &wgpu::BindGroupLayout) -> Self {
        let (width, height) = size;
        let tile = vel_tile(height);
        let img = |label, w: u32, h: u32, format| gfx::texture_2d(device, label, w.max(1), h.max(1), format, gfx::RT_USAGE).create_view(&Default::default());
        let (tw, th) = (width.div_ceil(tile), height.div_ceil(tile));
        let vel = img("motion blur velocity", width, height, VEL_FORMAT);
        let mid = img("motion blur tile rows", tw, height, TILE_FORMAT);
        let tiles = img("motion blur tiles", tw, th, TILE_FORMAT);
        let nbr = img("motion blur tile neighbours", tw, th, TILE_FORMAT);
        let tile_bg = |label, v: &wgpu::TextureView| gfx::bind_group(device, label, tile_layout, &[gfx::bg_buf(0, u_buf), gfx::bg_view(1, v)]);
        let tile_bgs = [tile_bg("motion blur tile rows", &vel), tile_bg("motion blur tiles", &mid), tile_bg("motion blur tile neighbours", &tiles)];
        let gather_bg = gfx::bind_group(device, "motion blur gather", gather_layout, &[gfx::bg_buf(0, u_buf), gfx::bg_view(1, &vel), gfx::bg_view(2, &nbr)]);
        Self { size, vel, mid, tiles, nbr, tile_bgs, gather_bg }
    }
}

pub(crate) struct MotionBlur {
    /// «by mask»: the key pass's and the blur's pipelines per depth kind (`true` = multisampled), built at their first use; the key
    /// image and the blur's group that reads it
    key_pipes: Variants<bool, wgpu::RenderPipeline>,
    pipes: Variants<bool, wgpu::RenderPipeline>,
    key_img: Option<gfx::PostTarget>,
    key_bg: gfx::Keyed<wgpu::TextureView, wgpu::BindGroup>,
    image_layout: wgpu::BindGroupLayout,
    depth: DepthBinding,
    /// the uniform and the object image (both methods' group of their own)
    u_layout: wgpu::BindGroupLayout,
    u_buf: UniformBuf<BlurUniform>,
    u_bg: gfx::Keyed<wgpu::TextureView, wgpu::BindGroup>,
    /// «per-pixel motion»: the velocity pass per depth kind, the tiles' and the gather's pipelines and layouts, their images
    vel_pipes: Variants<bool, wgpu::RenderPipeline>,
    tile_layout: wgpu::BindGroupLayout,
    gather_layout: wgpu::BindGroupLayout,
    /// the tile passes (`fs_x` over the rows, `fs_y` over the columns of the first's image, `fs_n` the 3 x 3 neighbours)
    tile_pipes: Option<[wgpu::RenderPipeline; 3]>,
    gather_pipe: Option<wgpu::RenderPipeline>,
    vel_imgs: Option<VelImages>,
}

impl MotionBlur {
    pub fn new(device: &wgpu::Device, layout: &wgpu::BindGroupLayout) -> Self {
        let f = wgpu::ShaderStages::FRAGMENT;
        let tex = |b| gfx::bgl_float(b, false);
        let u_layout = gfx::bgl(device, "motion blur", &[gfx::bgl_uniform(0, f), tex(1)]);
        let tile_layout = gfx::bgl(device, "motion blur tiles", &[gfx::bgl_uniform(0, f), tex(1)]);
        let gather_layout = gfx::bgl(device, "motion blur gather", &[gfx::bgl_uniform(0, f), tex(1), tex(2)]);
        let u_buf = UniformBuf::new(device, "motion blur");
        Self {
            key_pipes: Variants::default(),
            pipes: Variants::default(),
            key_img: None,
            key_bg: gfx::Keyed::default(),
            image_layout: layout.clone(),
            depth: DepthBinding::new(device, "motion blur depth"),
            u_layout,
            u_buf,
            u_bg: gfx::Keyed::default(),
            vel_pipes: Variants::default(),
            tile_layout,
            gather_layout,
            tile_pipes: None,
            gather_pipe: None,
            vel_imgs: None,
        }
    }

    /// Blur `src` (`cx.size`, its bind group `src_bg`) by the motion since `prev`, reading `cx.depth` and the main view's object image
    /// `obj` (`gpu/blur_obj.rs`), into `out` (the chain's image of `cx.size`; the bloom and the tone map take it from here).
    /// ENHANCEMENT E27: `mask` = «by mask» (the camera's motion with the player's car masked out), else «per-pixel motion» (every
    /// pixel by its own motion: the velocity buffer and the reconstruction filter).
    #[allow(clippy::too_many_arguments)]
    pub fn run(&mut self, cx: &mut PostCtx, src_bg: &wgpu::BindGroup, prev: &MotionPrev, mask: bool, obj: &wgpu::TextureView, out: &wgpu::TextureView) {
        let PostCtx { device, depth: DepthSrc { view: depth, multisampled }, size: (width, height), camera: cur, aspect, mirror, .. } = *cx;
        let (near, far) = (cur.near, cur.far);
        let tile = vel_tile(height);
        let u = BlurUniform {
            reproj: reprojection(cur, &prev.camera, aspect, mirror).to_cols_array_2d(),
            p: [prev.shutter, BLUR_MAX_LEN, far / (near - far), near],
            q: [aspect, width as f32, height as f32, tile as f32],
        };
        self.u_buf.write(cx.belt, cx.encoder, &u);
        let (u_layout, u_buf) = (&self.u_layout, &self.u_buf.buf);
        let u_bg = self.u_bg.get(obj.clone(), || gfx::bind_group(device, "motion blur", u_layout, &[gfx::bg_buf(0, u_buf), gfx::bg_view(1, obj)])).clone();
        let depth_layout = self.depth.layout(multisampled).clone();
        let depth_bg = self.depth.bind(device, DepthSrc { view: depth, multisampled }).clone();
        if mask {
            // «by mask»: 1 the key image (each pixel's distance, the car's marked), 2 the blur along the camera's motion
            let key = gfx::PostTarget::ensure(&mut self.key_img, device, "motion blur key", (width, height), 1, KEY_FORMAT).view.clone();
            let key_pipe = self.key_pipes.get(multisampled, || {
                let module = gfx::wgsl_module(device, "motion blur key", &key_source(multisampled));
                let pl = gfx::pipeline_layout(device, "motion blur key", &[u_layout, &depth_layout]);
                Fullscreen::new("motion blur key", &pl, &module).fs("fs_key").build(device, &[gfx::target(KEY_FORMAT, None)])
            });
            gfx::fullscreen_pass(cx.encoder, "motion blur key", "motion blur", &key, gfx::load_or_clear(false), key_pipe, &[&u_bg, &depth_bg]);
            let (image_layout, key_layout) = (&self.image_layout, &self.tile_layout);
            let key_bg = self.key_bg.get(key.clone(), || gfx::bind_group(device, "motion blur key", key_layout, &[gfx::bg_buf(0, u_buf), gfx::bg_view(1, &key)])).clone();
            let pipe = self.pipes.get(multisampled, || {
                let module = gfx::wgsl_module(device, "motion blur", &blur_source(multisampled));
                let pl = gfx::pipeline_layout(device, "motion blur", &[image_layout, &depth_layout, key_layout]);
                Fullscreen::new("motion blur", &pl, &module).build(device, &[gfx::target(HDR_FORMAT, None)])
            });
            gfx::fullscreen_pass(cx.encoder, "motion blur", "motion blur", out, gfx::load_or_clear(false), pipe, &[src_bg, &depth_bg, &key_bg]);
            return;
        }
        // «per-pixel motion»: 1 the velocity image, 2 the tiles and their neighbour maxima, 3 the gather
        let (tile_layout, gather_layout, image_layout) = (&self.tile_layout, &self.gather_layout, &self.image_layout);
        if self.vel_imgs.as_ref().is_none_or(|v| v.size != (width, height)) {
            self.vel_imgs = Some(VelImages::new(device, (width, height), u_buf, tile_layout, gather_layout));
        }
        let imgs = self.vel_imgs.as_ref().expect("velocity images");
        let vel_pipe = self.vel_pipes.get(multisampled, || {
            let module = gfx::wgsl_module(device, "motion blur velocity", &vel_source(multisampled));
            let pl = gfx::pipeline_layout(device, "motion blur velocity", &[u_layout, &depth_layout]);
            Fullscreen::new("motion blur velocity", &pl, &module).build(device, &[gfx::target(VEL_FORMAT, None)])
        });
        gfx::fullscreen_pass(cx.encoder, "motion blur velocity", "motion blur velocity", &imgs.vel, gfx::load_or_clear(false), vel_pipe, &[&u_bg, &depth_bg]);
        // (the tile maximum in two passes of K taps each rather than one of K x K: one fragment per tile is too few to keep the GPU
        // busy, PERF 2026-12-12)
        let tile_pipes = self.tile_pipes.get_or_insert_with(|| {
            let module = gfx::wgsl_module(device, "motion blur tiles", &vel_tile_source());
            let pl = gfx::pipeline_layout(device, "motion blur tiles", &[tile_layout]);
            ["fs_x", "fs_y", "fs_n"].map(|fs| Fullscreen::new("motion blur tiles", &pl, &module).fs(fs).build(device, &[gfx::target(TILE_FORMAT, None)]))
        });
        for ((pipe, bg), (dst, label)) in tile_pipes.iter().zip(&imgs.tile_bgs).zip([(&imgs.mid, "motion blur tile rows"), (&imgs.tiles, "motion blur tiles"), (&imgs.nbr, "motion blur tile neighbours")]) {
            gfx::fullscreen_pass(cx.encoder, label, "motion blur tiles", dst, gfx::load_or_clear(false), pipe, &[bg]);
        }
        let gather_pipe = self.gather_pipe.get_or_insert_with(|| {
            let module = gfx::wgsl_module(device, "motion blur gather", &vel_gather_source());
            let pl = gfx::pipeline_layout(device, "motion blur gather", &[image_layout, gather_layout]);
            Fullscreen::new("motion blur gather", &pl, &module).build(device, &[gfx::target(HDR_FORMAT, None)])
        });
        gfx::fullscreen_pass(cx.encoder, "motion blur gather", "motion blur gather", out, gfx::load_or_clear(false), gather_pipe, &[src_bg, &imgs.gather_bg]);
    }
}


#[cfg(test)]
mod tests {
    use super::*;
    use crate::camera::camera_still;
    use glam::{Mat4, Vec3};

    #[test]
    fn reprojecting_a_still_camera_is_the_identity() {
        let c = Camera { position: Vec3::new(1234.5, 3.0, -5678.9), target: Vec3::new(1234.5, 3.0, -5600.0), up: Vec3::Y, fov_y_radians: 0.9, near: 0.5, far: 700.0 };
        let m = reprojection(&c, &c, 1.6, false);
        for (a, b) in m.to_cols_array().iter().zip(Mat4::IDENTITY.to_cols_array()) {
            assert!((a - b).abs() < 1e-4, "{m:?}");
        }
        // a camera that has not moved is still (the blur is skipped), one that moved a centimetre is not
        assert!(camera_still(&c, &c, 1.6, false));
        let moved = Camera { position: c.position + Vec3::new(0.01, 0.0, 0.0), ..c };
        assert!(!camera_still(&moved, &c, 1.6, false));
    }

    #[test]
    fn a_point_straight_ahead_moves_with_the_camera() {
        // the camera moved 1 m forward: a point 11 m ahead is now 10 m ahead, so on the screen centre it stays,
        // and its depth (ndc z) maps to the previous frame's value
        let prev = Camera { position: Vec3::new(1000.0, 1.0, 1000.0), target: Vec3::new(1000.0, 1.0, 1010.0), up: Vec3::Y, fov_y_radians: 0.9, near: 0.5, far: 700.0 };
        let cur = Camera { position: Vec3::new(1000.0, 1.0, 1001.0), target: Vec3::new(1000.0, 1.0, 1011.0), ..prev };
        let m = reprojection(&cur, &prev, 1.6, false);
        let z_ndc = |d: f32| (cur.far / (cur.near - cur.far)) * (cur.near - d) / d;
        let q = m * glam::Vec4::new(0.0, 0.0, z_ndc(10.0), 1.0);
        assert!(q.x.abs() < 1e-4 && q.y.abs() < 1e-4, "{q:?}");
        assert!((q.z / q.w - z_ndc(11.0)).abs() < 1e-4, "{}", q.z / q.w);
        // an off-centre point streams outward as the camera advances: its previous position is nearer the centre
        let q = m * glam::Vec4::new(0.5, 0.0, z_ndc(10.0), 1.0);
        assert!(q.x / q.w < 0.5 && q.x / q.w > 0.0, "{q:?}");
    }

    /// ENHANCEMENT E27 «per-pixel motion»: the tile is the longest streak's radius (half its length) at the chain's height, at least
    /// a pixel; the streak styles have one strength, the former «medium» (0.03 of the screen height).
    #[test]
    fn the_tile_holds_the_longest_streak_radius() {
        assert_eq!(BLUR_MAX_LEN, 0.03);
        assert_eq!(vel_tile(1080), (0.03f32 * 1080.0 * 0.5).ceil() as u32);
        assert_eq!(vel_tile(1080), 17);
        assert_eq!(vel_tile(1), 1);
        // the uniform every pass of the two streak styles reads (`U` of BLUR_COMMON): a matrix and two vectors
        assert_eq!(std::mem::size_of::<BlurUniform>(), 64 + 2 * 16);
    }
}
