// ENHANCEMENT E27 (E27-KEEP): the moving objects' own motion («per-pixel motion») or the player's car mask («by mask»), drawn after the main
// passes into a small target the motion blur reads (`camfx/motion.rs`). Not the original's.
// `struct Object` is the mesh shader's (`classes.rs` `OBJECT_WGSL`, put in front of this file), `dtex` / `dload` the frame's depth.
struct U {
    // the static world's reprojection (this frame's clip to the previous camera's clip)
    stat: mat4x4<f32>,
    // `far / (near - far)`, near, the target's width, height
    p: vec4<f32>,
    // x 1 = the car mask (write 1), 0 = the objects' motion
    m: vec4<f32>,
};
@group(0) @binding(0) var<uniform> u: U;
@group(0) @binding(1) var<storage, read> movers: array<mat4x4<f32>>;
// per item (the object buffer's instance), its mover's slot
@group(0) @binding(2) var<storage, read> slot: array<u32>;
@group(2) @binding(0) var<storage, read> objects: array<Object>;
// (the blur's tuned values, ENHANCEMENT E27; not the original's)
// how much farther than the frame's depth a fragment may lie and still be the surface the frame shows: a share of the distance
// and metres (the depth read is sample 0 of a multisampled pixel, the fragment's the pixel centre's)
const BEHIND: vec2<f32> = vec2<f32>(0.01, 0.03);

struct VsIn {
    @location(0) position: vec3<f32>,
};
struct VsOut {
    @builtin(position) clip: vec4<f32>,
    @location(0) @interpolate(flat) obj: u32,
};

fn lin(z: f32) -> f32 {
    return proj_dist(z, u.p.x, u.p.y);
}

@vertex
fn vs_main(in: VsIn, @builtin(instance_index) inst: u32) -> VsOut {
    let o = objects[inst];
    var out: VsOut;
    // the main pass's own clip position and depth bias (`shader.wgsl` `vs_main`), so the fragment lands on the depth it wrote
    out.clip = o.mvp * vec4<f32>(in.position, 1.0);
    let dz = o.lit_dir.w;
    if dz != 0.0 && out.clip.w > 0.0 && out.clip.z >= 0.0 && out.clip.z <= out.clip.w {
        out.clip.z = clamp(out.clip.z + dz * out.clip.w, 0.0, out.clip.w);
    }
    out.obj = inst;
    return out;
}

@fragment
fn fs(in: VsOut) -> @location(0) vec4<f32> {
    let dims = vec2<i32>(u.p.zw);
    let px = vec2<i32>(in.clip.xy);
    let zs = lin(dload(px, dims));
    if lin(in.clip.z) > zs * (1.0 + BEHIND.x) + BEHIND.y {
        discard;
    }
    if u.m.x > 0.5 {
        return vec4<f32>(1.0, 0.0, 0.0, 0.0);
    }
    let mv = movers[slot[in.obj]];
    let ndc = vec4<f32>(in.clip.x / u.p.z * 2.0 - 1.0, 1.0 - in.clip.y / u.p.w * 2.0, in.clip.z, 1.0);
    // where the point was by the object's motion and by the camera's alone: the difference is the object's own share
    let a = mv * ndc;
    let b = u.stat * ndc;
    if a.w < 0.0001 || b.w < 0.0001 {
        return vec4<f32>(0.0);
    }
    let d = b.xy / b.w - a.xy / a.w;
    return vec4<f32>(vec2<f32>(d.x, -d.y) * 0.5, 0.0, 0.0);
}
