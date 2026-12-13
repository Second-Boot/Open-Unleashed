// ENHANCEMENT E27 «per-pixel motion» (E27-KEEP), pass 3 of 3: the reconstruction filter (McGuire, Hennessy, Bukowski, Osman 2012, "A
// Reconstruction Filter for Plausible Motion Blur"): the taps lie along the longest streak of the 3 x 3 tiles round the pixel
// ("NeighborMax"), each weighted by whether IT reaches the pixel (a tap in front blurs over the pixel by its own streak) or the
// pixel reaches it (a tap behind is seen through the pixel's own streak), with a soft depth compare between them. A sharp pixel
// (the player's car, whose motion cancels the camera's) takes nothing of a streaking neighbour, nor gives itself to one. Not the
// original's.
@group(0) @binding(0) var t: texture_2d<f32>;
// (binding 1, the image group's sampler, is not read: the taps fall on texel centres, PERF REVIEW-032)
@group(1) @binding(0) var<uniform> u: U;
@group(1) @binding(1) var t_vel: texture_2d<f32>;
@group(1) @binding(2) var t_tile: texture_2d<f32>;
// how soft the depth compare is: a share of the nearer distance, at least this many metres
const SOFT_Z: vec2<f32> = vec2<f32>(0.015, 0.1);
// the taps along the streak (odd: the one at the pixel's own place is skipped, the pixel itself counts)
const GATHER_TAPS: i32 = 15;
// the least streak radius (pixels) worth a blur, and the pixel's own least radius in its weight
const MIN_RADIUS: f32 = 0.5;
// 1 when `a` is in front of (or level with) `b`, 0 when it is behind by more than the soft extent
fn front(a: f32, b: f32) -> f32 {
    return clamp(1.0 - (a - b) / max(SOFT_Z.y, SOFT_Z.x * min(a, b)), 0.0, 1.0);
}
// a streak of radius `r` covering a point `d` pixels away: the cone (fades along it) and the cylinder (its full extent)
fn cone(d: f32, r: f32) -> f32 {
    return clamp(1.0 - d / max(r, 0.0001), 0.0, 1.0);
}
fn cylinder(d: f32, r: f32) -> f32 {
    return 1.0 - smoothstep(0.95 * r, 1.05 * r, d);
}
@fragment fn fs(in: VsOut) -> @location(0) vec4<f32> {
    let c = textureLoad(t, vec2<i32>(in.pos.xy), 0);
    let dims = u.q.yz;
    let px = vec2<i32>(in.pos.xy);
    // the neighbour maximum: the longest streak of the 3 x 3 tiles round the pixel's tile (`vel_tile.wgsl` `fs_n`)
    let vn = textureLoad(t_tile, px / i32(u.q.w), 0).xy;
    let nl = dot(vn, vn);
    // (radii: half of a streak, which is centred on its pixel)
    if sqrt(nl) * 0.5 < MIN_RADIUS {
        return c;
    }
    let x = textureLoad(t_vel, px, 0);
    let rx = length(x.xy) * 0.5;
    let zx = x.z;
    var wsum = 1.0 / max(rx, MIN_RADIUS);
    var sum = c.rgb * wsum;
    // a fixed per-pixel offset of the taps (interleaved gradient noise) trades the taps' banding for a fine grain
    let j = ign(in.pos.xy) - 0.5;
    let ip = vec2<i32>(dims) - vec2<i32>(1);
    for (var i = 0; i < GATHER_TAPS; i = i + 1) {
        if i == GATHER_TAPS / 2 {
            continue;
        }
        let tt = mix(-1.0, 1.0, (f32(i) + j + 1.0) / f32(GATHER_TAPS + 1));
        let off = vn * 0.5 * tt;
        let yp = clamp(vec2<i32>(in.pos.xy + off), vec2<i32>(0), ip);
        let y = textureLoad(t_vel, yp, 0);
        let ry = length(y.xy) * 0.5;
        let d = length(off);
        let f = front(y.z, zx);
        let b = front(zx, y.z);
        let a = f * cone(d, ry) + b * cone(d, rx) + cylinder(d, ry) * cylinder(d, rx) * 2.0;
        sum = sum + textureLoad(t, yp, 0).rgb * a;
        wsum = wsum + a;
    }
    return vec4<f32>(sum / wsum, c.a);
}
