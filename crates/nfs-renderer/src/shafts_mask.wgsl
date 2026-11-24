
// ENHANCEMENT E13 (E13-RESOLVE): the full-size mask of a multisampled depth, which the rays and the composite then read in its
// place (bound as the `Soft` image; composed after `shafts.wgsl` over `DepthKind::Multi`): 1.0 = sky (passes `sky`'s test),
// MASK_NEAR = nearer than 1.5 m to the eye (the composite's cut; not sky), 0.0 = the rest. `fs_mask` from sample 0 (as
// `DepthKind::Multi` reads the depth), `fs_mask_min` from the nearest sample (as `soft.wgsl`'s conversion `fs_ms`).
const MASK_NEAR: f32 = 0.5;

fn mask_of(d: f32) -> f32 {
    if d >= 0.99999 {
        return 1.0;
    }
    return select(0.0, MASK_NEAR, linear_z(d, u.near, u.tint.w) < 1.5);
}

@fragment fn fs_mask(@builtin(position) pos: vec4<f32>) -> @location(0) vec4<f32> {
    return vec4<f32>(mask_of(depth_at(vec2<i32>(pos.xy))), 0.0, 0.0, 0.0);
}

@fragment fn fs_mask_min(@builtin(position) pos: vec4<f32>) -> @location(0) vec4<f32> {
    let p = vec2<i32>(pos.xy);
    var d = 1.0;
    let n = i32(textureNumSamples(depth_ms));
    for (var s = 0; s < n; s++) {
        d = min(d, textureLoad(depth_ms, p, s));
    }
    return vec4<f32>(mask_of(d), 0.0, 0.0, 0.0);
}
