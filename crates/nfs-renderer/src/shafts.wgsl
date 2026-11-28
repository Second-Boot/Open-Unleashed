
// scale: x = full-size pixels per rays texel, yz = the full size, w = the depth of the 1.5 m cut (E13-RESOLVE's folded composite)
// mask (IGPU-CHEAP): x = the least value of `depth_at` a tap counts as sky (the sky's depth 0.99999 when the taps read a depth or
// E13-RESOLVE's shader mask; the depth-test mask's resolved share, `shafts_zmask.wgsl`), y = the least value of the near mask a pixel
// takes no ray from (`fs_comp_zmask`)
struct U { sun: vec2<f32>, strength: f32, near: f32, tint: vec4<f32>, scale: vec4<f32>, mask: vec4<f32> };
@group(0) @binding(2) var<uniform> u: U;
@group(0) @binding(3) var rays: texture_2d<f32>;
@group(0) @binding(4) var rays_s: sampler;

// 1 where the depth is the sky's (nothing drawn), else 0 (`u.mask.x`: 0.99999 over a depth)
fn sky(p: vec2<i32>) -> f32 {
    return select(0.0, 1.0, depth_at(p) >= u.mask.x);
}

const TAPS: i32 = 40;
// how much of the way to the sun a ray covers, the per-tap decay, the radius of the sun's glow
// (screen heights) and the overall gain
const DENSITY: f32 = 0.95;
const DECAY: f32 = 0.975;
const GLOW: f32 = 0.3;
const GAIN: f32 = 0.42;

// PERF: the rays are computed at half size, or at quarter size on large frames (`u.scale.x` = 2 or 4, `shafts.rs
// rays_div`), in this pass, into an image the composite pass adds over the scene
@fragment fn fs(@builtin(position) pos: vec4<f32>) -> @location(0) vec4<f32> {
    let dims = vec2<f32>(depth_dims());
    // the centre of the n x n full-size pixels this rays texel stands for
    let fp = pos.xy * u.scale.x;
    let uv = fp / dims;
    let aspect = dims.x / dims.y;
    let step = (u.sun - uv) * (DENSITY / f32(TAPS));
    // a fixed per-pixel offset hides the banding of 40 taps (static: nothing crawls)
    let jit = ign(pos.xy);
    var p = uv + step * jit;
    var w = 1.0;
    var sum = 0.0;
    for (var i = 0; i < TAPS; i++) {
        let q = vec2<i32>(p * dims);
        if p.x >= 0.0 && p.y >= 0.0 && p.x < 1.0 && p.y < 1.0 {
            let d = length((p - u.sun) * vec2<f32>(aspect, 1.0)) / GLOW;
            sum += sky(q) * w / (1.0 + d * d * 3.0);
        }
        w *= DECAY;
        p += step;
    }
    // the rays fade with the pixel's own distance to the sun (a falloff centred on it)
    let dp = length((uv - u.sun) * vec2<f32>(aspect, 1.0)) / 0.5;
    let l = sum / f32(TAPS) * GAIN * u.strength / (1.0 + dp * dp * 2.0);
    return vec4<f32>(u.tint.rgb * l, 0.0);
}

// the composite: the half- or quarter-size rays, bilinear, over the full-size scene, but not on the cockpit's own panels and
// pillars (closer than 1.5 m to the eye), which take no ray
@fragment fn fs_comp(@builtin(position) pos: vec4<f32>) -> @location(0) vec4<f32> {
    let far = u.tint.w;
    let z = linear_z(depth_at(vec2<i32>(pos.xy)), u.near, far);
    if z < 1.5 {
        return vec4<f32>(0.0);
    }
    let dims = vec2<f32>(depth_dims());
    return vec4<f32>(textureSampleLevel(rays, rays_s, pos.xy / dims, 0.0).rgb, 0.0);
}

// E13-RESOLVE: the composite over the mask (`shafts_mask.wgsl`; in the module of a `Soft` image `depth_at` is the mask's
// value): no ray on the near pixels (the mask's 0.5)
@fragment fn fs_comp_mask(@builtin(position) pos: vec4<f32>) -> @location(0) vec4<f32> {
    let m = depth_at(vec2<i32>(pos.xy));
    if m > 0.25 && m < 0.75 {
        return vec4<f32>(0.0);
    }
    let dims = vec2<f32>(depth_dims());
    return vec4<f32>(textureSampleLevel(rays, rays_s, pos.xy / dims, 0.0).rgb, 0.0);
}

// IGPU-CHEAP: the composite over the depth-test mask's near image (`shafts_zmask.wgsl`; bound as the `Soft` image): no ray where
// the pixel's share of samples nearer than 1.5 m reaches `u.mask.y` (any such sample of the nearest-sample mask, sample 0 of the
// sample-0 mask: the samples the shader mask's rule looked at)
@fragment fn fs_comp_zmask(@builtin(position) pos: vec4<f32>) -> @location(0) vec4<f32> {
    if depth_at(vec2<i32>(pos.xy)) >= u.mask.y {
        return vec4<f32>(0.0);
    }
    let dims = vec2<f32>(depth_dims());
    return vec4<f32>(textureSampleLevel(rays, rays_s, pos.xy / dims, 0.0).rgb, 0.0);
}

// E13-RESOLVE, the folded composite: drawn first in the lens flare's pass (which loads and resolves the multisampled colour
// anyway) as a full-screen triangle at the depth of the 1.5 m cut (`u.scale.w`), under that pass's depth test (less-equal, no
// write): only the samples at least 1.5 m from the eye take the rays, each by its own depth (the cockpit's panels and pillars
// take none), and no depth is read here
@vertex fn vs_fold(@builtin(vertex_index) i: u32) -> @builtin(position) vec4<f32> {
    let p = vec2<f32>(f32((i << 1u) & 2u), f32(i & 2u));
    return vec4<f32>(p * 2.0 - 1.0, u.scale.w, 1.0);
}

// the rays, bilinear, at the full-size pixel (`u.scale.yz` = the full size)
@fragment fn fs_comp_fold(@builtin(position) pos: vec4<f32>) -> @location(0) vec4<f32> {
    return vec4<f32>(textureSampleLevel(rays, rays_s, pos.xy / u.scale.yz, 0.0).rgb, 0.0);
}
