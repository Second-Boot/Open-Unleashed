// ENHANCEMENT E27 «per-pixel motion» (E27-KEEP), pass 2 of 3: the longest streak of each tile of `u.q.w` x `u.q.w` pixels (McGuire et al. 2012,
// "TileMax"), in two halves: `fs_x` the longest of each row's `u.q.w` pixels, `fs_y` the longest of `u.q.w` of those rows; then
// `fs_n` the longest of the 3 x 3 tiles round each tile ("NeighborMax"). Not the original's.
@group(0) @binding(0) var<uniform> u: U;
@group(0) @binding(1) var t_vel: texture_2d<f32>;
// the longest of `k` texels of `t_vel` from `base` along `step`
fn longest(base: vec2<i32>, step: vec2<i32>) -> vec4<f32> {
    let k = i32(u.q.w);
    let vd = vec2<i32>(textureDimensions(t_vel));
    var best = vec2<f32>(0.0);
    var bl = 0.0;
    for (var i = 0; i < k; i = i + 1) {
        let p = base + step * i;
        if any(p >= vd) {
            break;
        }
        let v = textureLoad(t_vel, p, 0).xy;
        let l = dot(v, v);
        if l > bl {
            bl = l;
            best = v;
        }
    }
    return vec4<f32>(best, 0.0, 0.0);
}
@fragment fn fs_x(in: VsOut) -> @location(0) vec4<f32> {
    let p = vec2<i32>(in.pos.xy);
    return longest(vec2<i32>(p.x * i32(u.q.w), p.y), vec2<i32>(1, 0));
}
@fragment fn fs_y(in: VsOut) -> @location(0) vec4<f32> {
    let p = vec2<i32>(in.pos.xy);
    return longest(vec2<i32>(p.x, p.y * i32(u.q.w)), vec2<i32>(0, 1));
}
// (PERF REVIEW-032: a pass over the small tile image, where the gather read the 3 x 3 tiles for every pixel; the same maximum, the
// first of equal lengths in the same order)
@fragment fn fs_n(in: VsOut) -> @location(0) vec4<f32> {
    let td = vec2<i32>(textureDimensions(t_vel));
    let tp = vec2<i32>(in.pos.xy);
    var vn = vec2<f32>(0.0);
    var nl = 0.0;
    for (var dy = -1; dy <= 1; dy = dy + 1) {
        for (var dx = -1; dx <= 1; dx = dx + 1) {
            let v = textureLoad(t_vel, clamp(tp + vec2<i32>(dx, dy), vec2<i32>(0), td - vec2<i32>(1)), 0).xy;
            let l = dot(v, v);
            if l > nl {
                nl = l;
                vn = v;
            }
        }
    }
    return vec4<f32>(vn, 0.0, 0.0);
}
